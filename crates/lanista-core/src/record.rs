//! One row of a table, with the field rules of the table at hand. Fields are JSON values, as the API shows them.

use crate::schema::{Collection, Kind};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3fZ";

/// The time format of the database, for example `2026-12-24 09:05:00.000Z`.
pub fn format_time(time: DateTime<Utc>) -> String {
    time.format(TIME_FORMAT).to_string()
}

/// Reads a time of the database, or RFC 3339. `None` for an empty or wrong one.
pub fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.fZ")
        .map(|t| t.and_utc())
        .or_else(|_| DateTime::parse_from_rfc3339(text).map(|t| t.to_utc()))
        .ok()
}

/// A file that is written when the record is saved.
#[derive(Clone, Debug)]
pub(crate) struct Upload {
    pub name: String,
    pub content: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Record {
    pub(crate) collection: &'static Collection,
    pub(crate) fields: Map<String, Value>,
    /// The fields as they are in the database: a save only writes what changed, so that two requests that change
    /// different fields of a record do not undo each other.
    pub(crate) stored: Option<Map<String, Value>>,
    pub(crate) uploads: BTreeMap<String, Upload>,
    expand: Map<String, Value>,
}

impl PartialEq for Record {
    fn eq(&self, other: &Self) -> bool {
        self.collection.name == other.collection.name && self.id() == other.id()
    }
}

impl Record {
    /// A new, empty record. Panics when there is no such table: the names are written in the code.
    pub fn new(collection: &str) -> Self {
        let collection = Collection::named(collection);
        let fields = collection
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.empty()))
            .collect();
        Self {
            collection,
            fields,
            stored: None,
            uploads: BTreeMap::new(),
            expand: Map::new(),
        }
    }

    pub(crate) fn from_row(collection: &'static Collection, fields: Map<String, Value>) -> Self {
        Self {
            collection,
            stored: Some(fields.clone()),
            fields,
            uploads: BTreeMap::new(),
            expand: Map::new(),
        }
    }

    pub fn collection_name(&self) -> &'static str {
        &self.collection.name
    }

    pub fn collection_id(&self) -> &'static str {
        &self.collection.id
    }

    pub fn id(&self) -> &str {
        self.get_str("id")
    }

    /// True until the first save.
    pub fn is_new(&self) -> bool {
        self.stored.is_none()
    }

    /// The value of a field; null for a field that does not exist.
    pub fn get(&self, field: &str) -> &Value {
        self.fields.get(field).unwrap_or(&Value::Null)
    }

    pub fn get_str(&self, field: &str) -> &str {
        self.get(field).as_str().unwrap_or("")
    }

    pub fn get_bool(&self, field: &str) -> bool {
        self.get(field).as_bool().unwrap_or(false)
    }

    pub fn get_int(&self, field: &str) -> i64 {
        let v = self.get(field);
        v.as_i64()
            .or_else(|| v.as_f64().map(|f| f as i64))
            .unwrap_or(0)
    }

    pub fn get_time(&self, field: &str) -> Option<DateTime<Utc>> {
        parse_time(self.get_str(field))
    }

    /// The texts of a list, for relations with several records and JSON lists. A single text is a list of one.
    pub fn get_list(&self, field: &str) -> Vec<String> {
        match self.get(field) {
            Value::Array(items) => items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            Value::String(s) if !s.is_empty() => vec![s.clone()],
            _ => Vec::new(),
        }
    }

    /// Reads a JSON field as `T`; the default when it is empty.
    pub fn get_json<T: serde::de::DeserializeOwned + Default>(
        &self,
        field: &str,
    ) -> serde_json::Result<T> {
        match self.get(field) {
            Value::Null => Ok(T::default()),
            v => serde_json::from_value(v.clone()),
        }
    }

    /// Changes a field. Unknown names are a mistake in the code: they fail in tests and are logged otherwise.
    pub fn set(&mut self, field: &str, value: impl Into<Value>) -> &mut Self {
        let Some(rule) = self.collection.field(field) else {
            debug_assert!(false, "{} has no field {field}", self.collection.name);
            tracing::error!("{} has no field {field}", self.collection.name);
            return self;
        };
        self.fields
            .insert(field.to_owned(), rule.normalize(value.into()));
        self
    }

    pub fn set_time(&mut self, field: &str, time: DateTime<Utc>) -> &mut Self {
        self.set(field, format_time(time))
    }

    /// Changes a JSON field to any value that can be written as JSON.
    pub fn set_json(&mut self, field: &str, value: &impl serde::Serialize) -> &mut Self {
        match serde_json::to_value(value) {
            Ok(v) => self.set(field, v),
            Err(e) => {
                tracing::error!("{}.{field}: {e}", self.collection.name);
                self
            }
        }
    }

    /// Adds an entry to a list, when it is not there yet.
    pub fn add_to(&mut self, field: &str, entry: &str) -> &mut Self {
        let mut list = self.get_list(field);
        if !list.iter().any(|x| x == entry) {
            list.push(entry.to_owned());
        }
        self.set(field, list)
    }

    pub fn remove_from(&mut self, field: &str, entry: &str) -> &mut Self {
        let mut list = self.get_list(field);
        list.retain(|x| x != entry);
        self.set(field, list)
    }

    /// Sets a file field. The file gets its final name and is written when the record is saved.
    pub fn set_file(&mut self, field: &str, name: &str, content: Vec<u8>) -> &mut Self {
        let name = stored_file_name(name);
        self.set(field, name.clone());
        self.uploads
            .insert(field.to_owned(), Upload { name, content });
        self
    }

    /// Has a field changed since it was read?
    pub fn changed(&self, field: &str) -> bool {
        self.stored
            .as_ref()
            .and_then(|s| s.get(field))
            .unwrap_or(&Value::Null)
            != self.get(field)
    }

    /// Puts related records into the `expand` part of the JSON.
    pub fn set_expand(&mut self, field: &str, records: &[Record]) {
        let many = self
            .collection
            .field(field)
            .is_some_and(|f| matches!(f.kind, Kind::Relation { many: true, .. }));
        let value = match records {
            [] => return,
            [one] if !many => one.to_json(),
            all => all.iter().map(Record::to_json).collect(),
        };
        self.expand.insert(field.to_owned(), value);
    }

    /// The record as the API shows it: without secret fields, and the e-mail address only when it is public.
    pub fn to_json(&self) -> Value {
        self.export(false)
    }

    /// Like `to_json`, with the e-mail address: for the user themselves and for admins.
    pub fn to_json_with_email(&self) -> Value {
        self.export(true)
    }

    fn export(&self, email: bool) -> Value {
        let mut out = Map::new();
        out.insert("collectionId".into(), self.collection.id.clone().into());
        out.insert("collectionName".into(), self.collection.name.clone().into());
        for f in &self.collection.fields {
            if f.hidden || (f.name == "email" && !email && !self.get_bool("emailVisibility")) {
                continue;
            }
            out.insert(f.name.clone(), self.get(&f.name).clone());
        }
        if !self.expand.is_empty() {
            out.insert("expand".into(), self.expand.clone().into());
        }
        Value::Object(out)
    }
}

impl serde::Serialize for Record {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(s)
    }
}

/// `My Picture.PNG` becomes `my_picture_x7f3k2m9qa.png`: safe in a path, and different for every upload, so that
/// browsers may keep it.
fn stored_file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let clean = |text: &str, max: usize| -> String {
        let mut out = String::new();
        for c in text.chars().take(max) {
            match c {
                'a'..='z' | '0'..='9' => out.push(c),
                'A'..='Z' => out.push(c.to_ascii_lowercase()),
                _ if !out.ends_with('_') => out.push('_'),
                _ => {}
            }
        }
        out.trim_matches('_').to_owned()
    };
    let stem = match clean(stem, 100) {
        s if s.len() < 3 => s + &crate::crypto::random_string(10).to_lowercase(),
        s => s,
    };
    let random = crate::crypto::random_from(10, "abcdefghijklmnopqrstuvwxyz0123456789");
    match clean(ext, 20) {
        e if e.is_empty() => format!("{stem}_{random}"),
        e => format!("{stem}_{random}.{e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let t = parse_time("2026-12-24 09:05:00.120Z").unwrap();
        assert_eq!(format_time(t), "2026-12-24 09:05:00.120Z");
        assert_eq!(parse_time("2026-12-24T10:05:00.120+01:00"), Some(t));
        assert_eq!(parse_time(""), None);
    }

    #[test]
    fn secrets_are_not_shown() {
        let mut u = Record::new("users");
        u.set("userID", "JD")
            .set("email", "a@example.com")
            .set("hashedAPIKey", "x")
            .set("password", "y");
        let json = u.to_json();
        assert_eq!(json["userID"], "JD");
        for hidden in [
            "hashedAPIKey",
            "password",
            "tokenKey",
            "proxmoxTokenSecret",
            "proxmoxPassword",
            "email",
        ] {
            assert!(json.get(hidden).is_none(), "{hidden}");
        }
        assert_eq!(u.to_json_with_email()["email"], "a@example.com");
    }

    #[test]
    fn lists() {
        let mut g = Record::new("groups");
        g.add_to("members", "a")
            .add_to("members", "b")
            .add_to("members", "a")
            .remove_from("members", "b");
        assert_eq!(g.get_list("members"), ["a"]);
    }

    #[test]
    fn file_names_are_safe() {
        for bad in ["../../etc/passwd", "a b.PNG", "..", "ä.png"] {
            let n = stored_file_name(bad);
            assert!(
                !n.contains(['/', ' ']) && !n.starts_with('.'),
                "{bad} -> {n}"
            );
        }
        assert!(stored_file_name("My Picture.PNG").starts_with("my_picture_"));
        assert!(stored_file_name("My Picture.PNG").ends_with(".png"));
    }
}
