//! The tables and the rules of their fields. PocketBase kept these in its `_collections` table; now they are part of the
//! program (`schema.json`), and `schema.sql` creates the tables on a new server.

use regex::Regex;
use serde::Deserialize;
use serde_json::{Number, Value};
use std::sync::LazyLock;

#[derive(Debug)]
pub struct Collection {
    pub name: String,
    pub id: String,
    pub fields: Vec<Field>,
}

#[derive(Debug)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    pub required: bool,
    pub hidden: bool,
}

#[derive(Debug)]
pub enum Kind {
    Email,
    Text {
        min: usize,
        max: usize,
        pattern: Option<Regex>,
    },
    Number {
        whole: bool,
    },
    Bool,
    Date,
    AutoDate {
        on_update: bool,
    },
    Json {
        max: usize,
    },
    Select {
        values: Vec<String>,
    },
    File {
        max: usize,
        mime_types: Vec<String>,
    },
    Relation {
        collection: String,
        many: bool,
        cascade: bool,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct RawField {
    name: String,
    r#type: String,
    pattern: String,
    min: f64,
    max: f64,
    required: bool,
    hidden: bool,
    only_int: bool,
    values: Vec<String>,
    max_select: usize,
    cascade_delete: bool,
    max_size: usize,
    mime_types: Vec<String>,
    on_update: bool,
    collection: String,
}

#[derive(Deserialize)]
struct RawCollection {
    name: String,
    id: String,
    fields: Vec<RawField>,
}

static COLLECTIONS: LazyLock<Vec<Collection>> = LazyLock::new(|| {
    let raw: Vec<RawCollection> =
        serde_json::from_str(include_str!("schema.json")).expect("schema.json");
    raw.into_iter()
        .map(|c| Collection {
            name: c.name,
            id: c.id,
            fields: c.fields.into_iter().map(Field::from).collect(),
        })
        .collect()
});

/// As in the Go version: the domain needs a dot, no quotes.
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    let word = r"[\p{L}\p{N}!#$%&'*+/=?^_`{|}~-]+";
    let label = r"[\p{L}\p{N}](?:[\p{L}\p{N}_-]*[\p{L}\p{N}])?";
    Regex::new(&format!(
        r"^{word}(?:\.{word})*@(?:{label}\.)+\p{{L}}[\p{{L}}\p{{N}}-]*\p{{L}}$"
    ))
    .expect("a constant")
});

impl From<RawField> for Field {
    fn from(f: RawField) -> Self {
        let text = |max: usize| Kind::Text {
            min: f.min as usize,
            max: if f.max > 0.0 { f.max as usize } else { max },
            pattern: (!f.pattern.is_empty())
                .then(|| Regex::new(&f.pattern).expect("pattern in schema.json")),
        };
        let or = |size: usize, default: usize| if size > 0 { size } else { default };
        let kind = match f.r#type.as_str() {
            "text" => text(1_000_000),
            "password" => text(255),
            "email" => Kind::Email,
            "number" => Kind::Number { whole: f.only_int },
            "bool" => Kind::Bool,
            "date" => Kind::Date,
            "autodate" => Kind::AutoDate {
                on_update: f.on_update,
            },
            "json" => Kind::Json {
                max: or(f.max_size, 1 << 20),
            },
            "select" => Kind::Select { values: f.values },
            "file" => Kind::File {
                max: or(f.max_size, 5 << 20),
                mime_types: f.mime_types,
            },
            "relation" => Kind::Relation {
                collection: f.collection,
                many: f.max_select > 1,
                cascade: f.cascade_delete,
            },
            other => panic!("schema.json: unknown type {other}"),
        };
        Field {
            name: f.name,
            kind,
            required: f.required,
            hidden: f.hidden,
        }
    }
}

impl Collection {
    pub fn all() -> &'static [Collection] {
        &COLLECTIONS
    }

    pub fn find(name: &str) -> Option<&'static Collection> {
        COLLECTIONS.iter().find(|c| c.name == name || c.id == name)
    }

    pub(crate) fn named(name: &str) -> &'static Collection {
        Self::find(name).unwrap_or_else(|| panic!("no table {name}"))
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

impl Field {
    /// The value of a field that was never set.
    pub fn empty(&self) -> Value {
        match self.kind {
            Kind::Number { .. } => 0.into(),
            Kind::Bool => false.into(),
            Kind::Json { .. } => Value::Null,
            Kind::Relation { many: true, .. } => Value::Array(Vec::new()),
            _ => "".into(),
        }
    }

    /// Brings a value into the form the field is stored in.
    pub(crate) fn normalize(&self, value: Value) -> Value {
        match (&self.kind, value) {
            (Kind::Json { .. }, v) => v,
            (_, Value::Null) => self.empty(),
            (Kind::Number { .. }, Value::Number(n)) => match n.as_f64() {
                Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => (f as i64).into(),
                _ => Value::Number(n),
            },
            (Kind::Number { .. }, Value::String(s)) => s
                .trim()
                .parse::<f64>()
                .ok()
                .and_then(Number::from_f64)
                .map_or(0.into(), |n| self.normalize(n.into())),
            (Kind::Bool, Value::String(s)) => matches!(s.as_str(), "true" | "1" | "t").into(),
            (Kind::Bool, Value::Number(n)) => (n.as_i64() != Some(0)).into(),
            (Kind::Date | Kind::AutoDate { .. }, Value::String(s)) => crate::record::parse_time(&s)
                .map_or("".into(), |t| crate::record::format_time(t).into()),
            (Kind::Relation { many: true, .. }, Value::String(s)) => {
                Value::Array(if s.is_empty() { vec![] } else { vec![s.into()] })
            }
            (Kind::Relation { many: true, .. }, Value::Array(items)) => {
                let mut out: Vec<Value> = Vec::new();
                for i in items {
                    if i.as_str().is_some_and(|s| !s.is_empty()) && !out.contains(&i) {
                        out.push(i);
                    }
                }
                Value::Array(out)
            }
            (
                Kind::Relation { .. } | Kind::File { .. } | Kind::Select { .. },
                Value::Array(items),
            ) => items.into_iter().next_back().unwrap_or("".into()),
            (Kind::Text { .. }, Value::Number(n)) => n.to_string().into(),
            (_, v) => v,
        }
    }

    /// The first rule a value breaks.
    pub(crate) fn check(&self, value: &Value) -> Result<(), String> {
        let empty = value == &self.empty() || matches!(value, Value::Array(a) if a.is_empty());
        if empty {
            return if self.required {
                Err("cannot be blank.".into())
            } else {
                Ok(())
            };
        }
        match (&self.kind, value) {
            (Kind::Text { min, max, pattern }, Value::String(s)) => {
                let length = s.chars().count();
                if length < *min {
                    return Err(format!("Must be at least {min} character(s)."));
                }
                if length > *max {
                    return Err(format!("Must be no more than {max} character(s)."));
                }
                if pattern.as_ref().is_some_and(|p| !p.is_match(s)) {
                    return Err("Invalid value format.".into());
                }
                Ok(())
            }
            (Kind::Email, Value::String(s)) if s.len() <= 255 && EMAIL.is_match(s) => Ok(()),
            (Kind::Email, _) => Err("must be a valid email address.".into()),
            (Kind::Number { whole }, Value::Number(n)) => {
                if *whole && n.as_i64().is_none() {
                    Err("Decimal numbers are not allowed.".into())
                } else {
                    Ok(())
                }
            }
            (Kind::Select { values }, Value::String(s)) if values.contains(s) => Ok(()),
            (Kind::Select { .. }, _) => Err(format!("Invalid value {value}.")),
            (Kind::Json { max }, v) => {
                if v.to_string().len() > *max {
                    Err(format!("The maximum allowed JSON size is {max} bytes"))
                } else {
                    Ok(())
                }
            }
            (Kind::Bool, Value::Bool(_)) | (Kind::Relation { many: true, .. }, Value::Array(_)) => {
                Ok(())
            }
            (
                Kind::Date
                | Kind::AutoDate { .. }
                | Kind::File { .. }
                | Kind::Relation { many: false, .. },
                Value::String(_),
            ) => Ok(()),
            _ => Err("Invalid value.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_relation_has_its_table_and_every_field_its_column() {
        let sql = include_str!("schema.sql");
        let steps = include_str!("db.rs"); // later changes
        for c in Collection::all() {
            let table = sql
                .lines()
                .find(|l| l.starts_with(&format!("CREATE TABLE `{}`", c.name)))
                .expect(&c.name);
            for f in &c.fields {
                let added = format!("ALTER TABLE `{}` ADD COLUMN `{}` ", c.name, f.name);
                assert!(
                    table.contains(&format!("`{}` ", f.name))
                        || table.contains(&format!("\"{}\" ", f.name))
                        || steps.contains(&added),
                    "{}.{}",
                    c.name,
                    f.name
                );
                if let Kind::Relation { collection, .. } = &f.kind {
                    assert!(
                        Collection::find(collection).is_some(),
                        "{}.{}",
                        c.name,
                        f.name
                    );
                }
            }
        }
    }

    #[test]
    fn rules() {
        let users = Collection::named("users");
        let check = |f: &str, v: Value| users.field(f).unwrap().check(&v);
        assert!(check("userID", "JD".into()).is_ok());
        assert_eq!(check("userID", "".into()), Err("cannot be blank.".into()));
        assert!(check("userID", "a-b".into()).is_err());
        assert!(check("quotaRAM", serde_json::json!(1.5)).is_err());
        for good in [
            "a@b.example",
            "first.last+tag@lab-1.example.com",
            "ü@bücher.example",
        ] {
            assert!(check("email", good.into()).is_ok(), "{good}");
        }
        for bad in [
            "a",
            "a@b",
            "a@@b.example",
            "a b@c.example",
            "a@b.example\n",
            "a.@b.example",
        ] {
            assert!(check("email", bad.into()).is_err(), "{bad:?}");
        }
        let status = Collection::named("logs").field("status").unwrap();
        assert!(status.check(&"running".into()).is_ok());
        assert!(status.check(&"walking".into()).is_err());
    }
}
