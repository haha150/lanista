//! The logs of former deployments and template builds.

use crate::app::App;
use crate::dto::{LogHistoryDetailResponse, LogHistoryEntry};
use crate::http::{Answer, Ctx, fail, failed, json};
use crate::models::{LogEntry, Table, Template};
use anyhow::Context;
use axum::http::StatusCode;
use chrono::{DateTime, Local, Utc};
use lanista_core::db::{Db, DbResult};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What the database takes. Of a longer log the end is kept: it says what went wrong.
const MAX_LOG: usize = 20 << 20;

/// What a log belongs to.
#[derive(Clone, Copy, Debug)]
pub struct LogOf<'a> {
    pub user_id: &'a str,
    /// Empty for templates.
    pub range_id: &'a str,
    /// Empty for ranges.
    pub template: &'a str,
}

/// What runs now: the key is the range, or the user and the name of the template.
#[derive(Default)]
struct Running(Mutex<HashMap<(String, String), (String, PathBuf)>>);

impl Running {
    fn id(&self, key: (&str, &str)) -> Option<String> {
        let key = (key.0.to_owned(), key.1.to_owned());
        self.0.lock().get(&key).map(|(id, _)| id.clone())
    }

    fn file(&self, log_id: &str) -> Option<PathBuf> {
        let running = self.0.lock();
        let (_, path) = running.values().find(|(id, _)| id == log_id)?;
        Some(path.clone())
    }
}

fn new_entry(
    app: &App,
    of: LogOf<'_>,
    status: &str,
    start: DateTime<Utc>,
) -> anyhow::Result<LogEntry> {
    let mut entry = LogEntry::create();
    entry.set("user", of.user_id).set("range", of.range_id);
    if !of.template.is_empty()
        && let Some(template) = Template::find(&app.db, "name", of.template)?
    {
        entry.set("template", template.id());
    }
    entry.set("status", status).set_time("start", start);
    Ok(entry)
}

/// Notes that something has started. Returns the ID of the entry; empty when that did not work.
pub fn start(app: &App, of: LogOf<'_>, log_file: &Path, start: DateTime<Utc>) -> String {
    let saved = new_entry(app, of, "running", start).and_then(|mut entry| {
        app.db.save(&mut entry)?;
        Ok(entry)
    });
    let entry = match saved {
        Ok(entry) => entry,
        Err(e) => {
            tracing::error!("cannot note the start in the log history: {e:#}");
            return String::new();
        }
    };
    let key = if of.range_id.is_empty() {
        (of.user_id.to_owned(), of.template.to_owned())
    } else {
        (of.range_id.to_owned(), String::new())
    };
    let running = app.state::<Running>();
    let value = (entry.id().to_owned(), log_file.to_owned());
    running.0.lock().insert(key, value);
    entry.id().to_owned()
}

/// Notes the end. `status` is `success`, `failure` or `aborted`. An abort and the end of what was aborted both come
/// here, at the same time: the first one saves the log, the other one can only make an `aborted` of the status.
pub fn finish(app: &App, log_id: &str, status: &str, log_file: &Path, end: DateTime<Utc>) {
    if log_id.is_empty() {
        return;
    }
    let done = app.db.transaction(|db| {
        let mut entry = LogEntry::by_id(db, log_id)?.context("the entry is gone")?;
        if entry.status() == "running" {
            entry.set("status", status).set_time("end", end);
            match std::fs::read(log_file) {
                Ok(log) => add_file(&mut entry, log_file.file_stem(), log),
                Err(e) => tracing::error!("cannot read the log {}: {e}", log_file.display()),
            }
        } else if status == "aborted" && entry.status() != "aborted" {
            entry.set("status", status);
        } else {
            return Ok(None);
        }
        db.save(&mut entry)?;
        anyhow::Ok(Some(entry))
    });
    match done {
        Ok(Some(entry)) => {
            prune(app, entry.user(), entry.range());
            // The database has it now. The log of a range stays, it is shown until the next deployment
            if entry.range().is_empty()
                && let Err(e) = std::fs::remove_file(log_file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::error!("cannot remove {}: {e}", log_file.display());
            }
        }
        Ok(None) => {}
        Err(e) => {
            tracing::error!("cannot note the end in the log history, {log_id}: {e:#}");
            return;
        }
    }
    let running = app.state::<Running>();
    running.0.lock().retain(|_, (id, _)| id != log_id);
}

/// Waits until no log of a range is being written any more, also by the other service.
pub fn wait_for_end(app: &App, range: &str, max: std::time::Duration) -> anyhow::Result<()> {
    let end = std::time::Instant::now() + max;
    let running = "range = ? AND status = 'running'";
    while !LogEntry::select(&app.db, running, &[&range])?.is_empty()
        && std::time::Instant::now() < end
    {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

fn add_file(entry: &mut LogEntry, name: Option<&std::ffi::OsStr>, mut log: Vec<u8>) {
    if log.is_empty() {
        return;
    }
    log.drain(..log.len().saturating_sub(MAX_LOG));
    let name = name.unwrap_or_default().to_string_lossy();
    let now = Local::now().format("%Y-%m-%dT%H-%M-%S");
    entry.set_file("log", &format!("{name}-{now}.log"), log);
}

/// To abort something, call this before its processes end: afterwards there may be nothing running to note it for.
pub fn finish_range(app: &App, range_id: &str, status: &str, log_file: &Path, end: DateTime<Utc>) {
    if let Some(id) = app.state::<Running>().id((range_id, "")) {
        finish(app, &id, status, log_file, end);
    }
}

/// See `finish_range`.
pub fn finish_template(
    app: &App,
    user_id: &str,
    template: &str,
    status: &str,
    log_file: &Path,
    end: DateTime<Utc>,
) {
    if let Some(id) = app.state::<Running>().id((user_id, template)) {
        finish(app, &id, status, log_file, end);
    }
}

/// Notes something that has already ended.
pub fn save(app: &App, of: LogOf<'_>, status: &str, log_file: &Path, start: DateTime<Utc>) {
    let work = || -> anyhow::Result<()> {
        let log = std::fs::read(log_file)?;
        if log.is_empty() {
            return Ok(());
        }
        let mut entry = new_entry(app, of, status, start)?;
        entry.set_time("end", Utc::now());
        add_file(&mut entry, log_file.file_name(), log);
        app.db.save(&mut entry)?;
        prune(app, of.user_id, of.range_id);
        Ok(())
    };
    if let Err(e) = work() {
        tracing::error!("cannot save {} in the history: {e:#}", log_file.display());
    }
}

/// The entries of a range, or of the templates of a user; the newest first.
fn entries(db: &Db, user_id: &str, range_id: &str) -> DbResult<Vec<LogEntry>> {
    if range_id.is_empty() {
        let condition = "user = ? AND range = '' ORDER BY created DESC, rowid DESC";
        LogEntry::select(db, condition, &[&user_id])
    } else {
        let condition = "range = ? ORDER BY created DESC, rowid DESC";
        LogEntry::select(db, condition, &[&range_id])
    }
}

/// Deletes the oldest entries when there are too many.
fn prune(app: &App, user_id: &str, range_id: &str) {
    let max = usize::try_from(app.config().max_log_history).unwrap_or(0);
    let max = if max > 0 { max } else { 10 };
    let done = entries(&app.db, user_id, range_id)
        .and_then(|all| all.iter().skip(max).try_for_each(|e| app.db.delete(e)));
    if let Err(e) = done {
        tracing::error!("cannot delete old entries of the log history: {e}");
    }
}

/// The file of a template build that is running: the latest one of the user, by name, or by the ID of the entry.
pub fn latest_running_template_log(app: &App, user_id: &str) -> Option<PathBuf> {
    let all = entries(&app.db, user_id, "").ok()?;
    let latest = all.iter().find(|e| e.status() == "running")?;
    app.state::<Running>().file(latest.id())
}

pub fn running_template_log(app: &App, user_id: &str, template: &str) -> Option<PathBuf> {
    let running = app.state::<Running>();
    running.file(&running.id((user_id, template))?)
}

pub fn running_template_log_by_id(app: &App, user_id: &str, log_id: &str) -> Option<PathBuf> {
    let entry = LogEntry::by_id(&app.db, log_id).ok()??;
    let is_it = entry.user() == user_id && entry.range().is_empty() && entry.status() == "running";
    is_it.then(|| app.state::<Running>().file(log_id))?
}

/// Ends entries that say `running` since before the server started.
pub fn reconcile_at_start(app: &App) -> anyhow::Result<()> {
    let running =
        LogEntry::select(&app.db, "status = 'running'", &[]).context("query running log rows")?;
    for mut entry in running {
        entry.set("status", "aborted").set_time("end", Utc::now());
        match app.db.save(&mut entry) {
            Ok(()) => tracing::warn!("log {} was running when the server stopped", entry.id()),
            Err(e) => tracing::error!("cannot end the log {}: {e}", entry.id()),
        }
    }
    Ok(())
}

fn list(ctx: &Ctx, user_id: &str, range_id: &str) -> Answer {
    let entries =
        entries(&ctx.app.db, user_id, range_id).map_err(failed("Error querying log history"))?;
    let mut names = HashMap::new();
    if range_id.is_empty() {
        let all = Template::all(&ctx.app.db).map_err(failed("Error querying log history"))?;
        names.extend(all.iter().map(|t| (t.id().to_owned(), t.name().to_owned())));
    }
    let list: Vec<_> = entries
        .iter()
        .map(|e| LogHistoryEntry {
            id: e.id().into(),
            template: names.get(e.template()).cloned().unwrap_or_default(),
            status: e.status().into(),
            start: e.start().into(),
            end: e.end().into(),
            created: e.created().into(),
        })
        .collect();
    json(StatusCode::OK, &list)
}

fn entry(ctx: &Ctx) -> Result<LogEntry, crate::http::ApiError> {
    LogEntry::by_id(&ctx.app.db, ctx.param("logID"))
        .ok()
        .flatten()
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "Log entry not found"))
}

fn detail(ctx: &Ctx, entry: &LogEntry) -> Answer {
    let app = &ctx.app;
    let running =
        || (entry.status() == "running").then(|| app.state::<Running>().file(entry.id()))?;
    let Some(path) = app.db.file_path(entry, "log").or_else(running) else {
        return Err(if entry.range().is_empty() {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Error reading log file: log file is missing from record",
            )
        } else {
            fail(
                StatusCode::NOT_FOUND,
                "Log file not found (range deploy possibly aborted before log file created)",
            )
        });
    };
    let log = std::fs::read(path).map_err(failed("Error reading log file"))?;
    let answer = LogHistoryDetailResponse {
        id: entry.id().into(),
        status: entry.status().into(),
        start: entry.start().into(),
        end: entry.end().into(),
        created: entry.created().into(),
        result: String::from_utf8_lossy(&log).into_owned(),
    };
    json(StatusCode::OK, &answer)
}

pub fn get_range_log_history(ctx: &Ctx) -> Answer {
    list(ctx, "", ctx.range()?.id())
}

pub fn get_range_log_history_by_id(ctx: &Ctx) -> Answer {
    let entry = entry(ctx)?;
    if entry.range() != ctx.range()?.id() {
        let message = "Log entry does not belong to this range";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    detail(ctx, &entry)
}

pub fn get_template_log_history(ctx: &Ctx) -> Answer {
    list(ctx, ctx.user()?.id(), "")
}

pub fn get_template_log_history_by_id(ctx: &Ctx) -> Answer {
    let entry = entry(ctx)?;
    if entry.user() != ctx.user()?.id() {
        let message = "Log entry does not belong to this user";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    detail(ctx, &entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::models::Range;
    use serde_json::{Value, json};

    /// An abort and the end of the build come at the same time, in any order.
    #[test]
    fn ends_once() {
        let t = testing::app("max_log_history: 10");
        let (user, _) = t.user("LH", 2, false);
        let of = LogOf {
            user_id: user.id(),
            range_id: "",
            template: "debian",
        };
        for round in 0..20 {
            let log = t.app.path(format!("build-{round}.log"));
            std::fs::write(&log, "output").unwrap();
            let id = start(&t.app, of, &log, Utc::now());
            let barrier = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                for n in 0..8 {
                    let status = if n == 3 { "aborted" } else { "failure" };
                    let (barrier, id, log, app) = (&barrier, &id, &log, &t.app);
                    s.spawn(move || {
                        barrier.wait();
                        finish(app, id, status, log, Utc::now());
                    });
                }
            });
            let entry = LogEntry::by_id(&t.app.db, &id).unwrap().unwrap();
            assert_eq!(entry.status(), "aborted");
            let file = t.app.db.file_path(&entry, "log").unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "output");
            let files = std::fs::read_dir(file.parent().unwrap()).unwrap();
            assert_eq!(files.count(), 1);
            assert!(!log.exists());
            assert_eq!(running_template_log(&t.app, user.id(), "debian"), None);
        }
        // The oldest ones are deleted
        assert_eq!(entries(&t.app.db, user.id(), "").unwrap().len(), 10);
    }

    #[test]
    fn a_late_failure_changes_nothing() {
        let t = testing::app("");
        let (user, key) = t.user("LH", 2, false);
        let (_, other) = t.user("OT", 3, false);
        let range = Range::find(&t.app.db, "rangeID", "LH").unwrap().unwrap();
        let of = LogOf {
            user_id: user.id(),
            range_id: range.id(),
            template: "",
        };
        let log = t.app.path("ansible.log");
        std::fs::write(&log, "one").unwrap();
        let id = start(&t.app, of, &log, Utc::now());
        let get = |path: &str, key: &str| -> (u16, Value) {
            let (status, body) = t.call("GET", path, key, json!(null));
            (status.as_u16(), body)
        };
        let path = format!("/range/logs/history/{id}?rangeID=LH");
        let (status, body) = get(&path, &key);
        assert_eq!(
            (status, &body["result"], &body["status"]),
            (200, &json!("one"), &json!("running"))
        );
        assert_eq!(body["end"], "0001-01-01T00:00:00Z");

        finish_range(&t.app, range.id(), "aborted", &log, Utc::now());
        std::fs::write(&log, "two").unwrap();
        finish(&t.app, &id, "failure", &log, Utc::now());
        let (_, body) = get(&path, &key);
        assert_eq!(
            (&body["result"], &body["status"]),
            (&json!("one"), &json!("aborted"))
        );
        assert!(log.exists());
        let (status, body) = get("/range/logs/history?rangeID=LH", &key);
        assert_eq!((status, body.as_array().unwrap().len()), (200, 1));
        assert_eq!(get(&format!("/templates/logs/history/{id}"), &other).0, 403);
        assert_eq!(get("/range/logs/history/nothing?rangeID=LH", &key).0, 404);
    }

    #[test]
    fn ends_what_ran_before_the_start() {
        let t = testing::app("");
        let (user, _) = t.user("LH", 2, false);
        let of = LogOf {
            user_id: user.id(),
            range_id: "",
            template: "",
        };
        let id = start(&t.app, of, Path::new("/nowhere"), Utc::now());
        reconcile_at_start(&t.app).unwrap();
        let entry = LogEntry::by_id(&t.app.db, &id).unwrap().unwrap();
        assert_eq!(entry.status(), "aborted");
        assert!(entry.end().is_some());
    }
}
