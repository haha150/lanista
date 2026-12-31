//! The SQLite database.

use crate::record::{Record, format_time};
use crate::schema::{Collection, Kind};
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, ToSql, params, params_from_iter};
use serde_json::{Map, Number, Value};
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("{0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A value breaks a rule of its field, or is already taken.
    #[error("{field}: {message}")]
    Invalid { field: String, message: String },
    #[error("{0}")]
    File(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

pub type DbResult<T> = Result<T, DbError>;

/// The database. Cheap to clone; all clones use the same connection, one after the other. The two services of a server
/// (root and lanista) each have their own `Db` on the same file.
#[derive(Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

struct Inner {
    /// Reentrant, so that code inside `transaction` can call functions that use the database themselves.
    connection: ReentrantMutex<Connection>,
    depth: ReentrantMutex<Cell<usize>>,
    files: PathBuf,
}

impl Db {
    /// Opens `data.db` in `directory`, and makes the file and the tables when they are not there.
    pub fn open(directory: &Path) -> DbResult<Self> {
        fs::create_dir_all(directory)?;
        // Everybody with an account on the host could read the keys and logs in it
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        let connection = Connection::open(directory.join("data.db"))?;
        Self::enable_wal(&connection)?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "journal_size_limit", 200_000_000)?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self {
            inner: Arc::new(Inner {
                connection: ReentrantMutex::new(connection),
                depth: ReentrantMutex::new(Cell::new(0)),
                files: directory.join("storage"),
            }),
        };
        db.migrate()?;
        Ok(db)
    }

    fn enable_wal(connection: &Connection) -> DbResult<()> {
        // Two services upgrading a shared lock can get SQLITE_BUSY without SQLite
        // calling the busy handler. Retry only the mode switch, never a migration.
        let timeout = Duration::from_secs(10);
        let deadline = Instant::now() + timeout;
        connection.busy_timeout(Duration::ZERO)?;
        loop {
            let error = match connection
                .query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
            {
                Ok(mode) if mode == "wal" => break,
                Ok(mode) => {
                    return Err(DbError::Other(format!(
                        "expected WAL journal mode, got {mode}"
                    )));
                }
                Err(error) => error,
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            if error.sqlite_error_code() != Some(rusqlite::ErrorCode::DatabaseBusy)
                || remaining.is_zero()
            {
                return Err(error.into());
            }
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
        connection.busy_timeout(timeout)?;
        Ok(())
    }

    /// Changes to the tables since the first release. Every step runs once, in this order; never change an old one.
    const STEPS: &[(&str, &str)] = &[
        (
            "rust_0001_settings",
            "CREATE TABLE IF NOT EXISTS lanista_settings (name TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);",
        ),
        (
            "rust_0002_antisandbox",
            "CREATE TABLE IF NOT EXISTS `antisandbox` (`created` TEXT DEFAULT '' NOT NULL, `error` TEXT DEFAULT '' NOT NULL, `hardware` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `notes` JSON DEFAULT NULL, `profile` TEXT DEFAULT '' NOT NULL, `range` TEXT DEFAULT '' NOT NULL, `remaining` JSON DEFAULT NULL, `seed` NUMERIC DEFAULT 0 NOT NULL, `state` TEXT DEFAULT '' NOT NULL, `step` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `vm` TEXT DEFAULT '' NOT NULL, `vmid` NUMERIC DEFAULT 0 NOT NULL);
             CREATE UNIQUE INDEX IF NOT EXISTS `idx_antisandbox_vmid` ON `antisandbox` (`vmid`);",
        ),
        (
            "rust_0003_vm_nodes",
            "ALTER TABLE `vms` ADD COLUMN `node` TEXT DEFAULT '' NOT NULL;
             ALTER TABLE `vms` ADD COLUMN `offline` BOOLEAN DEFAULT FALSE NOT NULL;",
        ),
        (
            "rust_0004_activity",
            "CREATE TABLE lanista_activity (id INTEGER PRIMARY KEY, time TEXT NOT NULL, user TEXT NOT NULL, for_user TEXT NOT NULL, action TEXT NOT NULL, range TEXT NOT NULL, details TEXT NOT NULL);
             CREATE INDEX idx_lanista_activity_time ON lanista_activity (time);",
        ),
        (
            "rust_0005_schedule_and_expiry",
            "ALTER TABLE `ranges` ADD COLUMN `schedule` JSON DEFAULT NULL;
             ALTER TABLE `ranges` ADD COLUMN `scheduleDone` TEXT DEFAULT '' NOT NULL;
             ALTER TABLE `ranges` ADD COLUMN `expiresAt` TEXT DEFAULT '' NOT NULL;
             ALTER TABLE `ranges` ADD COLUMN `expiryError` TEXT DEFAULT '' NOT NULL;",
        ),
        (
            "rust_0006_invites",
            "CREATE TABLE lanista_invites (id TEXT PRIMARY KEY NOT NULL, secret TEXT NOT NULL, name TEXT NOT NULL, grp TEXT NOT NULL, max_uses INTEGER NOT NULL, used INTEGER NOT NULL, expires TEXT NOT NULL, approve INTEGER NOT NULL, limits TEXT NOT NULL, created_by TEXT NOT NULL, created TEXT NOT NULL);
             CREATE TABLE lanista_signups (id TEXT PRIMARY KEY NOT NULL, secret TEXT NOT NULL, user_id TEXT NOT NULL, name TEXT NOT NULL, password TEXT NOT NULL, state TEXT NOT NULL, error TEXT NOT NULL, invite TEXT NOT NULL, invite_name TEXT NOT NULL, grp TEXT NOT NULL, limits TEXT NOT NULL, created TEXT NOT NULL, changed TEXT NOT NULL);",
        ),
    ];

    fn migrate(&self) -> DbResult<()> {
        // Both services start at the same time: the second one waits here and then finds everything done
        self.transaction(|db| {
            let sql = db.sql();
            let has = |table: &str| -> DbResult<bool> {
                Ok(sql.query_row("SELECT count(*) FROM sqlite_master WHERE name = ?", [table], |r| r.get::<_, i64>(0))?
                    > 0)
            };
            if !has("users")? {
                sql.execute_batch(include_str!("schema.sql"))?;
            }
            if !has("_migrations")? {
                sql.execute_batch(
                    "CREATE TABLE _migrations (file VARCHAR(255) PRIMARY KEY NOT NULL, applied INTEGER NOT NULL);",
                )?;
            }
            for (name, step) in Self::STEPS {
                let done: Option<i64> =
                    sql.query_row("SELECT 1 FROM _migrations WHERE file = ?", [name], |r| r.get(0)).optional()?;
                if done.is_none() {
                    sql.execute_batch(step)?;
                    sql.execute("INSERT INTO _migrations (file, applied) VALUES (?, unixepoch() * 1000000)", [name])?;
                }
            }
            Ok(())
        })
    }

    /// The connection, for SQL that the functions below do not cover. Do not keep it while waiting for something else.
    pub fn sql(&self) -> ReentrantMutexGuard<'_, Connection> {
        self.inner.connection.lock()
    }

    /// Runs `work` completely or not at all. Inside, use the same `Db`; a transaction in a transaction is one.
    /// Everybody else waits: no calls to Proxmox or Ansible in here, unless nobody may interfere with them.
    pub fn transaction<T, E: From<DbError>>(
        &self,
        work: impl FnOnce(&Db) -> Result<T, E>,
    ) -> Result<T, E> {
        let sql = self.sql();
        let depth = self.inner.depth.lock();
        if depth.get() > 0 {
            return work(self);
        }
        sql.execute_batch("BEGIN IMMEDIATE")
            .map_err(DbError::from)?;
        depth.set(1);
        // A panic must not leave the transaction open
        struct Open<'a>(&'a Connection, &'a Cell<usize>, bool);
        impl Drop for Open<'_> {
            fn drop(&mut self) {
                self.1.set(0);
                if !self.2 && self.0.execute_batch("ROLLBACK").is_err() {
                    tracing::error!("could not roll back a database transaction");
                }
            }
        }
        let mut open = Open(&sql, &depth, false);
        let result = work(self)?;
        sql.execute_batch("COMMIT").map_err(DbError::from)?;
        open.2 = true;
        Ok(result)
    }

    pub fn find_by_id(&self, collection: &str, id: &str) -> DbResult<Option<Record>> {
        self.find_first(collection, "id", id)
    }

    /// The first record whose `field` is `value`.
    pub fn find_first(
        &self,
        collection: &str,
        field: &str,
        value: impl ToSql,
    ) -> DbResult<Option<Record>> {
        if Collection::named(collection).field(field).is_none() {
            return Err(DbError::Other(format!("{collection} has no field {field}")));
        }
        Ok(self
            .find_where(collection, &format!("`{field}` = ? LIMIT 1"), &[&value])?
            .pop())
    }

    /// The records that fit an SQL condition, which may be followed by `ORDER BY` and `LIMIT`. Put values into `values`,
    /// never into the text. A list field contains an ID: `EXISTS (SELECT 1 FROM json_each(members) WHERE value = ?)`.
    pub fn find_where(
        &self,
        collection: &str,
        condition: &str,
        values: &[&dyn ToSql],
    ) -> DbResult<Vec<Record>> {
        let collection = Collection::named(collection);
        let sql = self.sql();
        let mut statement = sql.prepare_cached(&format!(
            "SELECT * FROM `{}` WHERE {condition}",
            collection.name
        ))?;
        let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let mut rows = statement.query(values)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let mut fields = Map::new();
            for (i, name) in names.iter().enumerate() {
                if let Some(field) = collection.field(name) {
                    fields.insert(
                        name.clone(),
                        field.normalize(read(&field.kind, row.get_ref(i)?)),
                    );
                }
            }
            out.push(Record::from_row(collection, fields));
        }
        Ok(out)
    }

    pub fn find_all(&self, collection: &str) -> DbResult<Vec<Record>> {
        self.find_where(collection, "1 ORDER BY rowid", &[])
    }

    /// The records a relation field points to, in the order of the field.
    pub fn related(&self, record: &Record, field: &str) -> DbResult<Vec<Record>> {
        let Some(Kind::Relation { collection, .. }) =
            record.collection.field(field).map(|f| &f.kind)
        else {
            return Err(DbError::Other(format!(
                "{}.{field} is not a relation",
                record.collection_name()
            )));
        };
        let mut out = Vec::new();
        for id in record.get_list(field) {
            out.extend(self.find_by_id(collection, &id)?);
        }
        Ok(out)
    }

    /// Checks and writes a record: all fields of a new one, only the changed ones of an old one.
    pub fn save(&self, record: &mut Record) -> DbResult<()> {
        let now = format_time(chrono::Utc::now());
        let new = record.is_new();
        if new && record.id().is_empty() {
            record.set(
                "id",
                crate::crypto::random_from(15, "abcdefghijklmnopqrstuvwxyz0123456789"),
            );
        }
        if new
            && record.collection.field("tokenKey").is_some()
            && record.get_str("tokenKey").is_empty()
        {
            record.set("tokenKey", crate::crypto::random_string(50));
        }
        // A new password or e-mail address ends all sessions of a user, see `signin::new_token`
        if !new
            && record.collection.field("tokenKey").is_some()
            && !record.changed("tokenKey")
            && (record.changed("password") || record.changed("email"))
        {
            record.set("tokenKey", crate::crypto::random_string(50));
        }
        for f in &record.collection.fields {
            if let Kind::AutoDate { on_update } = f.kind
                && (on_update || record.get_str(&f.name).is_empty())
            {
                record.fields.insert(f.name.clone(), now.clone().into());
            }
        }
        let changed: Vec<_> = record
            .collection
            .fields
            .iter()
            .filter(|f| new || record.changed(&f.name))
            .collect();
        if changed.is_empty() {
            return Ok(()); // saved twice in the same millisecond, or `updated` would be different
        }
        for f in &changed {
            let invalid = |message: String| DbError::Invalid {
                field: f.name.clone(),
                message,
            };
            f.check(record.get(&f.name)).map_err(invalid)?;
            if let (Some(upload), Kind::File { max, mime_types }) =
                (record.uploads.get(&f.name), &f.kind)
            {
                check_upload(&upload.content, *max, mime_types).map_err(invalid)?;
            }
        }
        let names: Vec<_> = changed.iter().map(|f| format!("`{}`", f.name)).collect();
        let mut values: Vec<rusqlite::types::Value> = changed
            .iter()
            .map(|f| write(&f.kind, record.get(&f.name)))
            .collect();
        let table = record.collection_name();
        let done = if new {
            let marks = vec!["?"; names.len()].join(", ");
            let text = format!(
                "INSERT INTO `{table}` ({}) VALUES ({marks})",
                names.join(", ")
            );
            self.sql().execute(&text, params_from_iter(values))
        } else {
            values.push(record.stored_id().into());
            let text = format!(
                "UPDATE `{table}` SET {} WHERE id = ?",
                names.join(" = ?, ") + " = ?"
            );
            self.sql().execute(&text, params_from_iter(values))
        };
        match done {
            Ok(0) => {
                return Err(DbError::Other(format!(
                    "{table} {} does not exist any more",
                    record.id()
                )));
            }
            Ok(_) => {}
            Err(e) => return Err(unique_error(e)),
        }
        self.write_files(record)?;
        record.stored = Some(record.fields.clone());
        Ok(())
    }

    fn write_files(&self, record: &mut Record) -> DbResult<()> {
        let directory = self.record_directory(record);
        for f in &record.collection.fields {
            if !matches!(f.kind, Kind::File { .. }) || !record.changed(&f.name) {
                continue;
            }
            if let Some(upload) = record.uploads.remove(&f.name) {
                fs::create_dir_all(&directory)?;
                fs::write(directory.join(&upload.name), &upload.content)?;
            }
            let old = record
                .stored
                .as_ref()
                .and_then(|s| s.get(&f.name))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !old.is_empty() {
                remove_if_there(fs::remove_file(directory.join(old)))?;
            }
        }
        Ok(())
    }

    fn record_directory(&self, record: &Record) -> PathBuf {
        self.inner
            .files
            .join(record.collection_id())
            .join(record.id())
    }

    /// Where the file of a file field is; `None` when the field is empty.
    pub fn file_path(&self, record: &Record, field: &str) -> Option<PathBuf> {
        let name = record.get_str(field);
        (!name.is_empty() && !name.contains('/') && name != "..")
            .then(|| self.record_directory(record).join(name))
    }

    /// Deletes a record, the records that belong to it, and its ID from the lists of others.
    pub fn delete(&self, record: &Record) -> DbResult<()> {
        self.transaction(|db| {
            for c in Collection::all() {
                for f in &c.fields {
                    let Kind::Relation {
                        collection,
                        many,
                        cascade,
                    } = &f.kind
                    else {
                        continue;
                    };
                    if collection != record.collection_name() {
                        continue;
                    }
                    let condition = if *many {
                        format!(
                            "EXISTS (SELECT 1 FROM json_each(`{}`.`{}`) WHERE value = ?)",
                            c.name, f.name
                        )
                    } else {
                        format!("`{}` = ?", f.name)
                    };
                    for mut other in db.find_where(&c.name, &condition, &[&record.id()])? {
                        other.remove_from(&f.name, record.id());
                        let gone = other.get_list(&f.name).is_empty();
                        if gone && *cascade {
                            db.delete(&other)?;
                        } else if gone && f.required {
                            return Err(DbError::Other(format!(
                                "{} {} is still used by {} {}",
                                record.collection_name(),
                                record.id(),
                                c.name,
                                other.id()
                            )));
                        } else {
                            db.save(&mut other)?;
                        }
                    }
                }
            }
            if record.collection_name() == "users" {
                db.sql().execute(
                    "DELETE FROM _externalAuths WHERE recordRef = ?",
                    [record.id()],
                )?;
            }
            let text = format!("DELETE FROM `{}` WHERE id = ?", record.collection_name());
            db.sql().execute(&text, [record.id()])?;
            Ok::<_, DbError>(())
        })?;
        Ok(remove_if_there(fs::remove_dir_all(
            self.record_directory(record),
        ))?)
    }

    pub fn count(&self, collection: &str, condition: &str, values: &[&dyn ToSql]) -> DbResult<i64> {
        let table = &Collection::named(collection).name;
        Ok(self.sql().query_row(
            &format!("SELECT count(*) FROM `{table}` WHERE {condition}"),
            values,
            |r| r.get(0),
        )?)
    }

    /// A value the server keeps for itself, for example the secret that signs sign-in tokens.
    pub fn setting(&self, name: &str) -> DbResult<Option<String>> {
        let sql = self.sql();
        Ok(sql
            .query_row(
                "SELECT value FROM lanista_settings WHERE name = ?",
                [name],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_setting(&self, name: &str, value: &str) -> DbResult<()> {
        self.sql().execute(
            "INSERT INTO lanista_settings (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = ?2",
            params![name, value],
        )?;
        Ok(())
    }
}

impl Record {
    fn stored_id(&self) -> String {
        self.stored
            .as_ref()
            .and_then(|s| s.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    }
}

fn remove_if_there(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn check_upload(content: &[u8], max: usize, mime_types: &[String]) -> Result<(), String> {
    if content.len() > max {
        return Err(format!(
            "Failed to upload the file - the maximum allowed file size is {max} bytes."
        ));
    }
    if !mime_types.is_empty() && !mime_types.iter().any(|t| t == picture_type(content)) {
        return Err(format!(
            "The file must have one of the types {}.",
            mime_types.join(", ")
        ));
    }
    Ok(())
}

/// The type of a picture by its content; empty when it is none.
pub fn picture_type(content: &[u8]) -> &'static str {
    let text = String::from_utf8_lossy(&content[..content.len().min(1024)]);
    match content {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ if text.contains("<svg") => "image/svg+xml",
        _ => "",
    }
}

fn unique_error(e: rusqlite::Error) -> DbError {
    let text = e.to_string();
    match text.split_once("UNIQUE constraint failed: ") {
        Some((_, columns)) => {
            let first = columns.split([',', ' ']).next().unwrap_or(columns);
            let field = first.rsplit('.').next().unwrap_or(first).to_owned();
            DbError::Invalid {
                field,
                message: "Value must be unique.".into(),
            }
        }
        None => e.into(),
    }
}

fn read(kind: &Kind, value: ValueRef<'_>) -> Value {
    match (kind, value) {
        (_, ValueRef::Null) => Value::Null,
        (Kind::Bool, ValueRef::Integer(i)) => (i != 0).into(),
        (_, ValueRef::Integer(i)) => i.into(),
        (_, ValueRef::Real(f)) => Number::from_f64(f).map_or(Value::Null, Value::Number),
        (Kind::Json { .. } | Kind::Relation { many: true, .. }, ValueRef::Text(t)) => {
            serde_json::from_slice(t).unwrap_or_else(|_| String::from_utf8_lossy(t).into())
        }
        (_, ValueRef::Text(t) | ValueRef::Blob(t)) => String::from_utf8_lossy(t).into(),
    }
}

fn write(kind: &Kind, value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match (kind, value) {
        (Kind::Json { .. }, Value::Null) => Sql::Null,
        (Kind::Json { .. } | Kind::Relation { many: true, .. }, v) => Sql::Text(v.to_string()),
        (_, Value::Bool(b)) => Sql::Integer((*b).into()),
        (_, Value::Number(n)) => n
            .as_i64()
            .map(Sql::Integer)
            .or_else(|| n.as_f64().map(Sql::Real))
            .unwrap_or(Sql::Null),
        (_, Value::String(s)) => Sql::Text(s.clone()),
        (_, Value::Null) => Sql::Text(String::new()),
        (_, other) => Sql::Text(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path()).unwrap();
        (dir, db)
    }

    fn user(db: &Db, id: &str, number: i64) -> Record {
        let mut u = Record::new("users");
        u.set("userID", id)
            .set("userNumber", number)
            .set("email", format!("{id}@example.com"));
        u.set(
            "password",
            crate::crypto::hash_password("correct horse").unwrap(),
        );
        db.save(&mut u).unwrap();
        u
    }

    fn range(db: &Db, id: &str, number: i64) -> Record {
        let mut r = Record::new("ranges");
        r.set("rangeID", id)
            .set("rangeNumber", number)
            .set("name", id);
        db.save(&mut r).unwrap();
        r
    }

    /// What a server with v1.7.0 has gets the columns of later versions, and loses nothing.
    #[test]
    fn a_database_of_an_older_version() {
        let dir = tempfile::tempdir().unwrap();
        let old = Connection::open(dir.path().join("data.db")).unwrap();
        old.execute_batch(include_str!("schema.sql")).unwrap();
        old.execute_batch(
            "CREATE TABLE _migrations (file VARCHAR(255) PRIMARY KEY NOT NULL, applied INTEGER NOT NULL);",
        )
        .unwrap();
        for (name, step) in &Db::STEPS[..4] {
            old.execute_batch(step).unwrap();
            let sql = "INSERT INTO _migrations (file, applied) VALUES (?, 1)";
            old.execute(sql, [name]).unwrap();
        }
        old.execute_batch(
            "INSERT INTO ranges (id, rangeID, name, rangeNumber, rangeState, inactivityShutdownTimeout)
             VALUES ('abcdefghijklmno', 'JD', 'mine', 2, 'SUCCESS', '4h');",
        )
        .unwrap();
        drop(old);
        for _ in 0..2 {
            let db = Db::open(dir.path()).unwrap();
            let mut range = db.find_first("ranges", "rangeID", "JD").unwrap().unwrap();
            assert_eq!(range.get_str("inactivityShutdownTimeout"), "4h");
            assert_eq!(range.get_str("rangeState"), "SUCCESS");
            assert!(range.get("schedule").is_null() && range.get_str("expiryError").is_empty());
            assert_eq!(range.get_time("expiresAt"), None, "nothing is deleted");
            range.set("description", "x");
            db.save(&mut range).unwrap();
        }
    }

    #[test]
    fn an_empty_json_field_is_null() {
        let (_dir, db) = db();
        range(&db, "R", 2);
        let query = "SELECT count(*) FROM ranges WHERE allowedDomains IS NULL";
        let empty: i64 = db.sql().query_row(query, [], |r| r.get(0)).unwrap();
        assert_eq!(empty, 1, "as PocketBase stored it");
    }

    #[test]
    fn saves_and_finds() {
        let (dir, db) = db();
        let mut u = user(&db, "JD", 2);
        assert_eq!(u.id().len(), 15);
        u.set("isAdmin", true);
        db.save(&mut u).unwrap();
        drop(db);
        let db = Db::open(dir.path()).unwrap();
        let found = db.find_first("users", "userID", "JD").unwrap().unwrap();
        assert!(found.get_bool("isAdmin"));
        assert_eq!(found.get_int("userNumber"), 2);
        assert!(found.get_time("created").is_some());
        assert!(db.find_first("users", "userID", "XX").unwrap().is_none());
        assert!(db.find_first("users", "nonsense", "XX").is_err());
    }

    #[test]
    fn refuses_wrong_and_double_values() {
        let (_dir, db) = db();
        user(&db, "JD", 2);
        let mut twice = Record::new("users");
        twice
            .set("userID", "JE")
            .set("userNumber", 3)
            .set("password", "12345678");
        assert!(
            matches!(db.save(&mut twice), Err(DbError::Invalid { field, .. }) if field == "email")
        );
        twice.set("email", "JD@example.com");
        assert_eq!(
            db.save(&mut twice).unwrap_err().to_string(),
            "email: Value must be unique."
        );
    }

    #[test]
    fn a_new_password_ends_sessions() {
        let (_dir, db) = db();
        let mut u = user(&db, "JD", 2);
        let key = u.get_str("tokenKey").to_owned();
        u.set("name", "x");
        db.save(&mut u).unwrap();
        assert_eq!(u.get_str("tokenKey"), key);
        u.set("password", "another-hash");
        db.save(&mut u).unwrap();
        assert_ne!(u.get_str("tokenKey"), key);
    }

    #[test]
    fn only_changed_fields_are_written() {
        let (_dir, db) = db();
        let mut a = range(&db, "R1", 2);
        let mut b = db.find_by_id("ranges", a.id()).unwrap().unwrap();
        a.set("rangeState", "SUCCESS");
        db.save(&mut a).unwrap();
        b.set("description", "x");
        db.save(&mut b).unwrap();
        assert_eq!(
            db.find_by_id("ranges", a.id())
                .unwrap()
                .unwrap()
                .get_str("rangeState"),
            "SUCCESS"
        );
    }

    #[test]
    fn delete_follows_relations() {
        let (_dir, db) = db();
        let (r, mut u) = (range(&db, "R1", 2), user(&db, "JD", 2));
        u.add_to("ranges", r.id());
        db.save(&mut u).unwrap();
        let mut vm = Record::new("vms");
        vm.set("proxmoxID", 100)
            .set("range", r.id())
            .set("name", "vm");
        db.save(&mut vm).unwrap();
        db.delete(&r).unwrap();
        assert_eq!(db.count("vms", "1", &[]).unwrap(), 0);
        assert!(
            db.find_by_id("users", u.id())
                .unwrap()
                .unwrap()
                .get_list("ranges")
                .is_empty()
        );

        let mut b = Record::new("blueprints");
        b.set("blueprintID", "b")
            .set("name", "b")
            .set("owner", u.id());
        db.save(&mut b).unwrap();
        assert!(db.delete(&u).is_err(), "a blueprint needs its owner");
        assert!(db.find_by_id("users", u.id()).unwrap().is_some());
    }

    #[test]
    fn transactions_are_all_or_nothing() {
        let (_dir, db) = db();
        let result: DbResult<()> = db.transaction(|db| {
            range(db, "R1", 2);
            db.transaction(|db| {
                range(db, "R2", 3);
                Ok::<_, DbError>(())
            })?;
            Err(DbError::Other("no".into()))
        });
        assert!(result.is_err());
        assert_eq!(db.count("ranges", "1", &[]).unwrap(), 0);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            db.transaction(|db| -> DbResult<()> {
                range(db, "R1", 2);
                panic!("oops")
            })
        }));
        assert!(panicked.is_err());
        assert_eq!(db.count("ranges", "1", &[]).unwrap(), 0);
        range(&db, "R3", 4);
    }

    #[test]
    fn files_live_and_die_with_the_record() {
        let (_dir, db) = db();
        let mut r = range(&db, "R1", 2);
        r.set_file("thumbnail", "a.png", b"not a picture".to_vec());
        assert!(db.save(&mut r).is_err());
        r.set_file("thumbnail", "a.png", b"\x89PNG....".to_vec());
        db.save(&mut r).unwrap();
        let first = db.file_path(&r, "thumbnail").unwrap();
        assert!(first.exists());
        r.set_file("thumbnail", "b.png", b"\x89PNG....".to_vec());
        db.save(&mut r).unwrap();
        let second = db.file_path(&r, "thumbnail").unwrap();
        assert!(!first.exists() && second.exists());
        db.delete(&r).unwrap();
        assert!(!second.exists());
    }

    #[test]
    fn two_services_open_a_new_database_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    start.wait();
                    let db = Db::open(dir.path()).unwrap();
                    let sql = db.sql();
                    let mode: String = sql
                        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                        .unwrap();
                    assert_eq!(mode, "wal");
                    let count = sql
                        .query_row("SELECT count(*) FROM _migrations", [], |r| {
                            r.get::<_, i64>(0)
                        })
                        .unwrap();
                    assert_eq!(count, Db::STEPS.len() as i64);
                });
            }
        });
    }
}
