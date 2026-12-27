//! The calls of the API, from its description.

use std::cmp::Reverse;
use std::fmt::Write as _;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};

/// For servers that cannot say what they offer. The one of the server fits its version.
const OWN: &str = include_str!("../../../../docs/static/api/lanista.openapi.yaml");

/// A call that never works here, or not by default.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Changes nothing.
    Read,
    Change,
    /// Something is gone afterwards.
    Delete,
    /// Its answer is not text, or it needs a file or a WebSocket.
    Unusable,
}

pub struct Operation {
    pub id: String,
    /// In upper case.
    pub method: String,
    pub path: String,
    pub tag: String,
    pub summary: String,
    pub kind: Kind,
    /// Shows or resets a password or key of a Lanista user.
    pub secret: bool,
    description: String,
    pub parameters: Vec<Parameter>,
    /// The content type and schema of the body.
    pub body: Option<(String, Value)>,
    answer: Value,
}

pub struct Parameter {
    pub name: String,
    pub in_path: bool,
    pub required: bool,
    schema: Value,
    description: String,
}

pub struct Spec {
    pub operations: Vec<Operation>,
}

const SECRETS: [&str; 9] = [
    "GET /user/apikey",
    "GET /user/credentials",
    "POST /user/credentials",
    "GET /user/wireguard",
    "POST /range/wireguard",
    "POST /user", // the answer has the API key of the new user
    "POST /tailnets/{name}/join",
    "GET /invites", // the links give accounts to whoever has them
    "POST /invites",
];
/// Calls that change nothing, although their method says so.
const READING: [&str; 2] = ["POST /range/plan", "POST /ansible/role/vars"];
/// Something is lost, like with DELETE.
const LOSING: [&str; 6] = [
    "PUT /testing/stop", // goes back to the snapshots
    "POST /snapshots/rollback",
    "POST /snapshots/remove",
    "POST /range/antisandbox/disable",
    "PUT /range/expiry",   // deletes the VMs, only later
    "POST /cluster/setup", // may restart Lanista
];
const UNUSABLE: [&str; 15] = [
    "GET /openapi", // these tools are made from it
    "GET /vm/console/ticket",
    "GET /vm/console/view",
    "POST /range/connect",
    "PUT /templates/isos/{name}",
    "POST /templates/isos/{name}/complete",
    "PUT /templates",
    "PUT /ansible/role/fromtar",
    "POST /blueprints/import",
    "POST /user/provision-oauth2",
    "POST /signups/{userID}/approve", // a person decides who gets in; strangers choose the names in the list
    "POST /signup/check",             // for people who have no account yet
    "POST /signup",
    "POST /signup/status",
    "POST /ansible/subscription-roles",
];

impl Spec {
    pub fn own() -> Self {
        Self::parse(OWN.as_bytes()).expect("the description in this program")
    }

    pub fn parse(yaml: &[u8]) -> Result<Self> {
        let all: Value =
            serde_yaml::from_slice(yaml).context("cannot read the description of the API")?;
        let paths = all["paths"].as_object().context("no paths")?;
        let mut operations = vec![];
        for (path, item) in paths {
            for (method, o) in item.as_object().into_iter().flatten() {
                if ["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                    operations.push(operation(&all, &method.to_uppercase(), path, item, o));
                }
            }
        }
        anyhow::ensure!(!operations.is_empty(), "no calls");
        Ok(Spec { operations })
    }

    /// By its ID, or as "GET /range".
    pub fn find(&self, name: &str) -> Option<&Operation> {
        let name = name.trim();
        self.operations
            .iter()
            .find(|o| o.id.eq_ignore_ascii_case(name) || name.eq_ignore_ascii_case(&o.call()))
    }

    /// The calls that fit most of the words, the best first. All of them without words.
    pub fn search(&self, query: &str) -> Vec<&Operation> {
        let query = query.to_lowercase();
        let words: Vec<&str> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 1)
            // "ranges" also finds "range"
            .map(|w| w.strip_suffix('s').filter(|w| w.len() > 2).unwrap_or(w))
            .collect();
        if words.is_empty() {
            return self.operations.iter().collect();
        }
        let score = |o: &Operation| -> usize {
            let title = format!("{} {} {}", o.id, o.path, o.summary).to_lowercase();
            let rest = format!("{} {}", o.tag, o.description).to_lowercase();
            let points =
                |w: &&str| 3 * usize::from(title.contains(w)) + usize::from(rest.contains(w));
            words.iter().map(points).sum()
        };
        let mut found: Vec<_> = self.operations.iter().map(|o| (score(o), o)).collect();
        let best = found.iter().map(|(s, _)| *s).max().unwrap_or(0);
        found.retain(|(s, _)| *s > 0 && 2 * s >= best);
        found.sort_by_key(|(s, _)| Reverse(*s));
        found.into_iter().map(|(_, o)| o).collect()
    }
}

fn operation(all: &Value, method: &str, path: &str, item: &Value, o: &Value) -> Operation {
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    let call = format!("{method} {path}");
    let is = |list: &[&str]| list.contains(&call.as_str());
    let kind = match method {
        _ if is(&UNUSABLE) || answers_with_a_file(o) => Kind::Unusable,
        // Makes a new key
        "GET" if path == "/user/apikey" => Kind::Change,
        "GET" => Kind::Read,
        _ if is(&READING) => Kind::Read,
        "DELETE" => Kind::Delete,
        _ if is(&LOSING) => Kind::Delete,
        _ => Kind::Change,
    };
    let shared = item["parameters"].as_array().into_iter().flatten();
    let parameters = o["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(shared);
    let parameters = parameters.map(|p| {
        let p = resolve(all, p, 0);
        Parameter {
            name: text(&p["name"]),
            in_path: p["in"] == "path",
            required: p["required"] == true || p["in"] == "path",
            schema: p["schema"].clone(),
            description: text(&p["description"]),
        }
    });
    let body = resolve(all, &o["requestBody"], 0);
    let body = body["content"].as_object().and_then(|content| {
        let (kind, content) = content.iter().next()?;
        Some((kind.clone(), content["schema"].clone()))
    });
    let responses = o["responses"].as_object().into_iter().flatten();
    let good = responses.clone().find(|(code, _)| code.starts_with('2'));
    let answer = good.map_or(Value::Null, |(_, r)| {
        resolve(all, &r["content"]["application/json"]["schema"], 0)
    });
    Operation {
        id: text(&o["operationId"]),
        method: method.into(),
        path: path.into(),
        tag: o["tags"][0].as_str().unwrap_or_default().into(),
        summary: text(&o["summary"]),
        kind,
        secret: is(&SECRETS),
        description: text(&o["description"]),
        parameters: parameters.collect(),
        body,
        answer,
    }
}

fn answers_with_a_file(o: &Value) -> bool {
    let responses = o["responses"].as_object().into_iter().flatten();
    responses
        .filter_map(|(_, r)| r["content"].as_object())
        .flat_map(Map::keys)
        .any(|kind| ["application/zip", "application/gzip"].contains(&kind.as_str()))
}

/// Puts what a `$ref` names in its place, and leaves out what an assistant has no use for.
fn resolve(all: &Value, value: &Value, depth: usize) -> Value {
    if depth > 12 {
        return json!({}); // something that contains itself
    }
    match value {
        Value::Object(map) => {
            if let Some(name) = map.get("$ref").and_then(Value::as_str) {
                let target = name.strip_prefix('#').and_then(|p| all.pointer(p));
                return resolve(all, target.unwrap_or(&Value::Null), depth + 1);
            }
            // Some parameters have a schema in their schema
            if let (Some(inner), true) = (map.get("schema"), map.contains_key("type")) {
                return resolve(all, inner, depth + 1);
            }
            let kept = map
                .iter()
                .filter(|(k, _)| !["headers", "readOnly", "examples", "xml"].contains(&k.as_str()));
            kept.map(|(k, v)| (k.clone(), resolve(all, v, depth + 1)))
                .collect()
        }
        Value::Array(list) => list.iter().map(|v| resolve(all, v, depth + 1)).collect(),
        other => other.clone(),
    }
}

/// A schema in one line: `{name: string, ports?: string (22 or 80,443)}`.
fn short(schema: &Value, answer: bool) -> String {
    let mut out = match schema["type"].as_str() {
        _ if schema["properties"].is_object() => {
            let required = schema["required"].as_array();
            let fields = schema["properties"].as_object().into_iter().flatten();
            let field = |(name, s): (&String, &Value)| {
                let needed = answer || required.is_some_and(|r| r.iter().any(|r| r == name));
                let mark = if needed { "" } else { "?" };
                format!("{name}{mark}: {}", short(s, answer))
            };
            format!("{{{}}}", fields.map(field).collect::<Vec<_>>().join(", "))
        }
        Some("array") => format!("[{}]", short(&schema["items"], answer)),
        Some(name) => name.to_owned(),
        None => "any".into(),
    };
    if let Some(values) = schema["enum"].as_array() {
        let values: Vec<String> = values.iter().map(ToString::to_string).collect();
        out = values.join("|");
    }
    let mut notes = vec![];
    if let Some(text) = schema["description"].as_str() {
        notes.push(text.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    let example = &schema["example"];
    if !answer && !example.is_null() && example != "" {
        notes.push(format!("example: {example}"));
    }
    notes.retain(|n| !n.is_empty());
    if !notes.is_empty() {
        let _ = write!(out, " ({})", notes.join("; "));
    }
    out
}

impl Operation {
    pub fn call(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    /// For a list.
    pub fn line(&self) -> String {
        format!("{}: {} [{}]", self.id, self.summary, self.call())
    }

    pub fn describe(&self) -> String {
        let mut out = format!("{} [{}]\n{}\n", self.id, self.call(), self.summary);
        if !self.description.is_empty() && self.description != self.summary {
            let _ = writeln!(out, "{}", self.description);
        }
        if !self.parameters.is_empty() {
            out += "\nparameters:\n";
        }
        for p in &self.parameters {
            let mark = if p.required { ", required" } else { "" };
            let text = p
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(
                out,
                "- {} ({}{mark}): {text}",
                p.name,
                short(&p.schema, false)
            );
        }
        if let Some((kind, schema)) = &self.body {
            let _ = writeln!(out, "\nbody: {}", short(schema, false));
            if kind.starts_with("multipart/") {
                out += "Give the content of the file as text.\n";
            }
        }
        if !self.answer.is_null() {
            let _ = writeln!(out, "\nanswer: {}", short(&self.answer, true));
        }
        out
    }
}
