//! Reads range configs, and YAML in general as it always was read here: `yes` and `on` are true, `010` is 8, dates are
//! texts, and of two equal keys the last one counts. That is how Ansible reads the same files, more or less. The YAML
//! libraries for serde follow the newer YAML 1.2, where `yes` is a text.

use crate::app::App;
use crate::models::Range;
use anyhow::{Context, bail, ensure};
use base64::Engine;
use regex::{NoExpand, Regex};
use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;

/// The part of a range config that the server itself works with.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RangeConfig {
    pub lanista: Vec<Vm>,
    pub router: Option<Router>,
    pub defaults: Defaults,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Vm {
    #[serde(deserialize_with = "text")]
    pub vm_name: String,
    #[serde(deserialize_with = "text")]
    pub hostname: String,
    #[serde(deserialize_with = "text")]
    pub template: String,
    pub vlan: i64,
    pub ip_last_octet: i64,
    pub cpus: i64,
    pub ram_gb: f64,
    pub domain: Domain,
    /// Names, or objects with `name` and `depends_on`.
    pub roles: Value,
    pub force_ip: bool,
    /// Deleting the VMs of the range leaves this one.
    pub keep: bool,
    #[serde(deserialize_with = "text")]
    pub target_node: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Domain {
    #[serde(deserialize_with = "text")]
    pub fqdn: String,
    #[serde(deserialize_with = "text")]
    pub role: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Router {
    #[serde(deserialize_with = "text")]
    pub vm_name: String,
    #[serde(deserialize_with = "text")]
    pub target_node: String,
    pub roles: Value,
    #[serde(deserialize_with = "text")]
    pub template: String,
    pub ram_gb: f64,
    pub cpus: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Defaults {
    #[serde(deserialize_with = "text")]
    pub target_node: String,
}

impl RangeConfig {
    pub fn parse(yaml: &[u8]) -> anyhow::Result<Self> {
        from_yaml(yaml)
    }

    /// The config of a range as it is now.
    pub fn of(app: &App, range_id: &str) -> anyhow::Result<Self> {
        let path = path(app, range_id);
        let yaml =
            std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        Self::parse(&yaml)
    }
}

/// Reads a text field: a number or a boolean becomes a text too.
pub fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(s) => Ok(s),
        Value::Null => Ok(String::new()),
        v @ (Value::Number(_) | Value::Bool(_)) => Ok(v.to_string()),
        _ => Err(serde::de::Error::custom("expected a text")),
    }
}

/// The file with the config of a range.
pub fn path(app: &App, range_id: &str) -> PathBuf {
    app.path(format!("ranges/{range_id}/range-config.yml"))
}

/// Replaces `{{ range_id }}`.
pub fn insert_range_id(text: &str, range_id: &str) -> String {
    static TEMPLATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{\{\s*range_id\s*\}\}").expect("pattern"));
    TEMPLATE.replace_all(text, NoExpand(range_id)).into_owned()
}

/// The address of a VM in the config of a range; `null` when it is not there or not `fixed`, which `force_ip` says too.
pub fn ip_for_vm(app: &App, range: &Range, vm_name: &str, fixed: bool) -> String {
    let config = RangeConfig::of(app, range.range_id()).unwrap_or_default();
    let vm = config.lanista.iter().find(|vm| {
        (fixed || vm.force_ip) && insert_range_id(&vm.vm_name, range.range_id()) == vm_name
    });
    vm.map_or("null".into(), |vm| {
        format!(
            "10.{}.{}.{}",
            range.range_number(),
            vm.vlan,
            vm.ip_last_octet
        )
    })
}

pub fn router_vm_name(app: &App, range: &Range) -> anyhow::Result<String> {
    let id = range.range_id();
    let config = std::fs::read(path(app, id))
        .ok()
        .and_then(|yaml| parse(&yaml).ok());
    let name = config
        .as_ref()
        .and_then(|c| c["router"]["vm_name"].as_str());
    Ok(name.map_or_else(
        || default_router_vm_name(id),
        |name| insert_range_id(name, id),
    ))
}

pub fn default_router_vm_name(range_id: &str) -> String {
    format!("{range_id}-router-debian13-x64")
}

/// Reads YAML into a type. Missing fields need `#[serde(default)]`; `null` counts as missing.
pub fn from_yaml<T: DeserializeOwned>(yaml: &[u8]) -> anyhow::Result<T> {
    let mut value = parse(yaml).context("error converting YAML to JSON")?;
    if value.is_null() {
        value = Value::Object(Map::new());
    }
    crate::http::drop_nulls(&mut value);
    serde_json::from_value(value).context("error unmarshaling JSON")
}

/// Reads the first document of a YAML text.
pub fn parse(yaml: &[u8]) -> anyhow::Result<Value> {
    let text = std::str::from_utf8(yaml).context("yaml: invalid UTF-8")?;
    Reader {
        events: Parser::new_from_str(text.trim_start_matches('\u{feff}')),
        anchors: HashMap::new(),
        size: 0,
    }
    .document()
}

/// Deeper nesting is an attack, not a config. serde_json has the same limit.
const MAX_DEPTH: usize = 120;
/// Aliases of aliases can make a small file huge.
const MAX_VALUES: usize = 500_000;

struct Reader<'a> {
    events: Parser<'a, saphyr_parser::StrInput<'a>>,
    /// The value of an anchor, and how many values are in it.
    anchors: HashMap<usize, (Value, usize)>,
    size: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> anyhow::Result<Event<'a>> {
        match self.events.next_event() {
            Some(Ok((event, _))) => Ok(event),
            Some(Err(e)) => bail!("yaml: line {}: {}", e.marker().line(), e.info()),
            None => Ok(Event::StreamEnd),
        }
    }

    fn document(mut self) -> anyhow::Result<Value> {
        loop {
            match self.next()? {
                Event::Nothing | Event::StreamStart | Event::DocumentStart(_) => {}
                Event::StreamEnd | Event::DocumentEnd => return Ok(Value::Null),
                first => return self.value(first, 0),
            }
        }
    }

    fn value(&mut self, event: Event<'a>, depth: usize) -> anyhow::Result<Value> {
        ensure!(depth < MAX_DEPTH, "yaml: the values are nested too deeply");
        let before = self.size;
        self.size += 1;
        let (value, anchor) = match event {
            Event::Scalar(text, style, anchor, tag) => {
                // Aliases of a long text need as much memory as many values
                self.size += text.len() / 64;
                (scalar(&text, style, tag.as_deref())?, anchor)
            }
            Event::SequenceStart(anchor, _) => {
                let mut items = Vec::new();
                loop {
                    match self.next()? {
                        Event::SequenceEnd => break (items.into(), anchor),
                        item => items.push(self.value(item, depth + 1)?),
                    }
                }
            }
            Event::MappingStart(anchor, _) => (self.mapping(depth)?, anchor),
            Event::Alias(anchor) => {
                let (value, size) = self
                    .anchors
                    .get(&anchor)
                    .context("yaml: an anchor contains itself")?;
                self.size += size;
                (value.clone(), 0)
            }
            _ => bail!("yaml: did not find expected node content"),
        };
        ensure!(
            self.size < MAX_VALUES,
            "yaml: document contains excessive aliasing"
        );
        if anchor != 0 {
            self.anchors
                .insert(anchor, (value.clone(), self.size - before));
        }
        Ok(value)
    }

    fn mapping(&mut self, depth: usize) -> anyhow::Result<Value> {
        let mut map = Map::new();
        // What a mapping says itself counts more, wherever the `<<` stands: Ansible does it like this
        let mut merged = Map::new();
        loop {
            let key = match self.next()? {
                Event::MappingEnd => {
                    merged.extend(map);
                    return Ok(merged.into());
                }
                Event::Scalar(text, ScalarStyle::Plain, _, None) if text == "<<" => {
                    let from = self.next()?;
                    merge(&mut merged, self.value(from, depth + 1)?)?;
                    continue;
                }
                key => match self.value(key, depth + 1)? {
                    Value::String(s) => s,
                    v @ (Value::Number(_) | Value::Bool(_)) => v.to_string(),
                    other => bail!("unsupported map key: {other}"),
                },
            };
            let value = self.next()?;
            let value = self.value(value, depth + 1)?;
            map.insert(key, value);
        }
    }
}

/// `<<: *defaults`
fn merge(map: &mut Map<String, Value>, from: Value) -> anyhow::Result<()> {
    let sources = match from {
        Value::Array(items) => items,
        one => vec![one],
    };
    // The first one counts most
    for source in sources.into_iter().rev() {
        let Value::Object(fields) = source else {
            bail!("yaml: map merge requires map or sequence of maps as the value")
        };
        map.extend(fields);
    }
    Ok(())
}

fn scalar(text: &str, style: ScalarStyle, tag: Option<&Tag>) -> anyhow::Result<Value> {
    let tag = tag
        .filter(|t| t.is_yaml_core_schema())
        .map(|t| t.suffix.as_str())
        .or(tag.map(|_| "str"));
    let value = match tag {
        None if style != ScalarStyle::Plain => return Ok(text.into()),
        Some("binary") => {
            let data = base64::engine::general_purpose::STANDARD
                .decode(text.split_whitespace().collect::<String>())
                .context("yaml: !!binary value contains invalid base64 data")?;
            return Ok(String::from_utf8_lossy(&data).into());
        }
        None => plain(text)?,
        Some("bool" | "int" | "float" | "null") => plain(text)?,
        Some(_) => return Ok(text.into()),
    };
    let fits = match tag {
        Some("bool") => value.is_boolean(),
        Some("int") => value.is_i64() || value.is_u64(),
        Some("float") => value.is_number(),
        Some("null") => value.is_null(),
        _ => true,
    };
    ensure!(
        fits,
        "yaml: cannot decode `{text}` as a !!{}",
        tag.unwrap_or("")
    );
    Ok(value)
}

/// What a value without quotes means.
fn plain(text: &str) -> anyhow::Result<Value> {
    static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?$").expect("pattern")
    });
    let value = match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "y" | "Y" | "yes" | "Yes" | "YES" | "true" | "True" | "TRUE" | "on" | "On" | "ON" => {
            true.into()
        }
        "n" | "N" | "no" | "No" | "NO" | "false" | "False" | "FALSE" | "off" | "Off" | "OFF" => {
            false.into()
        }
        ".nan" | ".NaN" | ".NAN" | ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF"
        | "-.inf" | "-.Inf" | "-.INF" => bail!("json: unsupported value: {text}"),
        _ if text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) => {
            let digits = if text.starts_with('.') {
                text.into()
            } else {
                text.replace('_', "")
            };
            if let Some(n) = integer(&digits) {
                n
            } else if FLOAT.is_match(&digits) {
                float(digits.parse()?).unwrap_or_else(|| text.into())
            } else {
                text.into()
            }
        }
        _ => text.into(),
    };
    Ok(value)
}

/// An integer as programs write it: `0x1f`, `0b101`, and with a zero in front it is octal.
fn integer(text: &str) -> Option<Value> {
    let (sign, rest) = match text.as_bytes().first()? {
        b'-' => ("-", &text[1..]),
        b'+' => ("+", &text[1..]),
        _ => ("", text),
    };
    let (digits, base) = match rest.as_bytes() {
        [b'0', b'x' | b'X', ..] => (&rest[2..], 16),
        [b'0', b'b' | b'B', ..] => (&rest[2..], 2),
        [b'0', b'o' | b'O', ..] => (&rest[2..], 8),
        [b'0', _, ..] => (&rest[1..], 8),
        _ => (rest, 10),
    };
    if !digits.starts_with(|c: char| c.is_ascii_hexdigit()) {
        return None;
    }
    i64::from_str_radix(&format!("{sign}{digits}"), base)
        .map(Value::from)
        .or_else(|_| {
            u64::from_str_radix(if sign.is_empty() { digits } else { "" }, base).map(Value::from)
        })
        .ok()
}

/// A whole number stays one, however it is written: `2.0` is a fine number of CPUs.
#[allow(clippy::cast_possible_truncation)]
fn float(number: f64) -> Option<Value> {
    if number.fract() == 0.0 && number.abs() < 9e15 {
        return Some((number as i64).into());
    }
    serde_json::Number::from_f64(number).map(Value::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_like_ansible() {
        for config in [
            "x: &x {a: 1, b: 2}\nz: {a: 5, <<: *x}",
            "x: &x {a: 1, b: 2}\nz: {<<: *x, a: 5}",
        ] {
            let z = parse(config.as_bytes()).unwrap()["z"].clone();
            assert_eq!(z, serde_json::json!({"a": 5, "b": 2}), "{config}");
        }
    }

    #[test]
    fn limits_aliases_of_long_texts() {
        let config = format!("a: &a {}\nb: [{}]", "x".repeat(1 << 20), "*a,".repeat(1000));
        assert!(parse(config.as_bytes()).is_err());
    }
    use crate::app::testing;
    use serde_json::json;

    fn yaml(text: &str) -> Value {
        parse(text.as_bytes()).unwrap_or_else(|e| format!("error: {e:#}").into())
    }

    /// The expected values come from the Go server.
    #[test]
    fn values() {
        for (text, value) in [
            ("yes", json!(true)),
            ("On", json!(true)),
            ("y", json!(true)),
            ("off", json!(false)),
            ("'yes'", json!("yes")),
            ("!!str yes", json!("yes")),
            ("tRUE", json!("tRUE")),
            ("~", json!(null)),
            ("", json!(null)),
            ("\"\"", json!("")),
            ("8", json!(8)),
            ("+8", json!(8)),
            ("-8", json!(-8)),
            ("1_000", json!(1000)),
            ("010", json!(8)),
            ("0o10", json!(8)),
            ("0x1F", json!(31)),
            ("0b11", json!(3)),
            ("089", json!(89)),
            ("00123456789", json!(123_456_789)),
            (
                "18446744073709551615",
                json!(18_446_744_073_709_551_615_u64),
            ),
            ("2.0", json!(2)),
            ("1.5", json!(1.5)),
            (".5", json!(0.5)),
            ("1e3", json!(1000)),
            ("1.2.3", json!("1.2.3")),
            ("10.0.0.0/8", json!("10.0.0.0/8")),
            ("12:30", json!("12:30")),
            ("2024-01-31", json!("2024-01-31")),
            ("2024-01-31 10:00:00", json!("2024-01-31 10:00:00")),
            ("-", json!([null])),
            ("0x", json!("0x")),
            ("+", json!("+")),
            ("!vault abc", json!("abc")),
            ("!!float 3", json!(3)),
            ("!!binary aGk=", json!("hi")),
        ] {
            assert_eq!(yaml(text), value, "{text}");
        }
        for bad in [
            "!!int x",
            ".inf",
            "a: b: c",
            "[1, 2",
            "a: *b",
            "&a [*a]",
            "? [1]\n: 2",
            "\u{0}",
            "<<: 1",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}: {}", yaml(bad));
        }
    }

    #[test]
    fn structures() {
        assert_eq!(yaml("a: 1\nb: 2\na: 3"), json!({"a": 3, "b": 2}));
        assert_eq!(
            yaml("on: 1\n5: 2\n1.5: 3"),
            json!({"true": 1, "5": 2, "1.5": 3})
        );
        assert_eq!(
            yaml("x: &x {a: 1, b: 1}\nz:\n  <<: *x\n  b: 2"),
            json!({"x": {"a": 1, "b": 1}, "z": {"a": 1, "b": 2}})
        );
        assert_eq!(
            yaml("<<: [{a: 1}, {a: 2, b: 2}]\nc: 3"),
            json!({"a": 1, "b": 2, "c": 3})
        );
        assert_eq!(yaml("a: 1\n---\nb: 2"), json!({"a": 1}));
        assert_eq!(yaml("# only a comment\n--- |\n  a\n  b\n"), json!("a\nb\n"));
        assert_eq!(yaml("{\"a\": [1, \"\\u00e4\"]}"), json!({"a": [1, "ä"]}));
        assert_eq!(yaml("a: 1\r\nb: x\r\n"), json!({"a": 1, "b": "x"}));
        assert!(parse(&b"\xff\xfe"[..]).is_err());
    }

    #[test]
    fn attacks() {
        assert!(parse("[".repeat(50_000).as_bytes()).is_err());
        let mut bomb = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..12 {
            let aliases = vec![format!("*a{}", i - 1); 10].join(", ");
            bomb += &format!("a{i}: &a{i} [{aliases}]\n");
        }
        assert!(yaml(&bomb).as_str().unwrap().contains("excessive aliasing"));
    }

    #[test]
    fn configs() {
        let config = "lanista:\n  - vm_name: \"{{ range_id }}-a\"\n    hostname: 123\n    ram_gb: 1.5\n    cpus: 2.0\n    \
                      force_ip: yes\n    vlan: 10\n    ip_last_octet: 0x0b\n    domain:\nrouter:\n  vm_name: '{{range_id}}-r'\n";
        let parsed = RangeConfig::parse(config.as_bytes()).unwrap();
        let vm = &parsed.lanista[0];
        assert_eq!((vm.hostname.as_str(), vm.ram_gb, vm.cpus), ("123", 1.5, 2));
        assert!(RangeConfig::parse(b"").unwrap().lanista.is_empty());
        assert!(RangeConfig::parse(b"lanista: 5").is_err());

        let t = testing::app("");
        let range = t.range("JD", 7);
        assert_eq!(
            router_vm_name(&t, &range).unwrap(),
            "JD-router-debian13-x64"
        );
        assert_eq!(ip_for_vm(&t, &range, "JD-a", false), "null");
        assert_eq!(ip_for_vm(&t, &range, "JD-a", true), "null");
        std::fs::create_dir_all(t.path("ranges/JD")).unwrap();
        std::fs::write(path(&t, "JD"), config).unwrap();
        assert_eq!(router_vm_name(&t, &range).unwrap(), "JD-r");
        assert_eq!(ip_for_vm(&t, &range, "JD-a", false), "10.7.10.11");
        assert_eq!(ip_for_vm(&t, &range, "JD-b", false), "null");
    }

    /// All configs that people start from.
    #[test]
    fn examples() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for dir in ["test/fixtures/ranges", "lanista-server/ansible/user-files"] {
            for file in crate::files::find_files(&root.join(dir), &[".yml"]).unwrap() {
                let yaml = std::fs::read(&file).unwrap();
                parse(&yaml).unwrap_or_else(|e| panic!("{}: {e:#}", file.display()));
            }
        }
    }
}
