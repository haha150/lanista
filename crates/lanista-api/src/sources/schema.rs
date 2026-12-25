//! The files that describe sources, blueprints, roles and collections: `source.yml`, `blueprint.yml`,
//! `requirements.yml`, `galaxy.yml`.

use super::storage::clean;
use crate::community;
use crate::range_config;
use anyhow::{Context, anyhow, bail, ensure};
use regex::Regex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

/// The highest `manifest_version` of `blueprint.yml` and `source.yml` that we understand. There is only 1 so far.
pub const MANIFEST_VERSION: i64 = 1;

/// An ID may have two slashes, so that authors can sort blueprints into directories (`windows/dc`).
pub static BLUEPRINT_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z][A-Za-z0-9_\-]*(\/[A-Za-z0-9_\-]+){0,2}$").expect("a pattern")
});

/// Reads the first document. Texts stay as they are written: `version: 1.10` is `1.10`, not `1.1`.
fn read<T: DeserializeOwned + Default>(yaml: &[u8]) -> serde_yaml::Result<T> {
    if yaml.trim_ascii().is_empty() {
        return Ok(T::default());
    }
    match serde_yaml::Deserializer::from_slice(yaml).next() {
        Some(document) => Option::<T>::deserialize(document).map(Option::unwrap_or_default),
        None => Ok(T::default()),
    }
}

fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Option::deserialize(deserializer).map(Option::unwrap_or_default)
}

fn texts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let items = Option::<Vec<Option<String>>>::deserialize(deserializer)?;
    Ok(items.into_iter().flatten().flatten().collect())
}

/// `null` is an empty list.
fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Option::deserialize(d).map(Option::unwrap_or_default)
}

/// What a `blueprint.yml` says. Authors, license and homepage are those of the source.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BlueprintManifest {
    pub manifest_version: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub description: String,
    #[serde(deserialize_with = "text")]
    pub version: String,
    #[serde(deserialize_with = "texts")]
    pub tags: Vec<String>,
    #[serde(deserialize_with = "text")]
    pub thumbnail_path: String,
    #[serde(deserialize_with = "text")]
    pub config: String,
    #[serde(deserialize_with = "text")]
    pub min_lanista_version: String,
}

impl BlueprintManifest {
    pub fn parse(yaml: &[u8]) -> anyhow::Result<Self> {
        let m: Self = read(&community::convert_blueprint_manifest(yaml))
            .context("blueprint.yml is not valid YAML")?;
        check_manifest_version(m.manifest_version)?;
        ensure!(!m.id.is_empty(), "id is required");
        ensure!(
            BLUEPRINT_ID.is_match(&m.id),
            "id must match {}",
            BLUEPRINT_ID.as_str()
        );
        ensure!(!m.name.is_empty(), "name is required");
        ensure!(!m.version.is_empty(), "version is required");
        ensure!(
            version(&m.version).is_some(),
            "version must be valid semver, got {:?}",
            m.version
        );
        ensure!(
            !m.config.is_empty(),
            "config is required (path to range-config.yml)"
        );
        check_relative_path("config", &m.config)?;
        if !m.thumbnail_path.is_empty() {
            check_relative_path("thumbnail_path", &m.thumbnail_path)?;
        }
        Ok(m)
    }

    pub fn to_yaml(&self) -> String {
        let mut fields = vec![
            ("manifest_version", Yaml::Number(MANIFEST_VERSION)),
            ("id", Yaml::text(&self.id)),
            ("name", Yaml::text(&self.name)),
            ("description", Yaml::text(&self.description)),
            ("version", Yaml::text(&self.version)),
        ];
        if !self.tags.is_empty() {
            let tags = self.tags.iter().map(|t| Yaml::text(t)).collect();
            fields.push(("tags", Yaml::List(tags)));
        }
        push_text(&mut fields, "thumbnail_path", &self.thumbnail_path);
        fields.push(("config", Yaml::text(&self.config)));
        push_text(
            &mut fields,
            "min_lanista_version",
            &self.min_lanista_version,
        );
        Yaml::Map(fields).write()
    }
}

fn check_manifest_version(version: Option<i64>) -> anyhow::Result<()> {
    let version = version.unwrap_or(MANIFEST_VERSION);
    ensure!(
        version <= MANIFEST_VERSION,
        "manifest_version {version} is not supported by this Lanista (supports up to {MANIFEST_VERSION})"
    );
    Ok(())
}

/// A path from a manifest must stay in the directory of the manifest.
pub fn check_relative_path(label: &str, path: &str) -> anyhow::Result<()> {
    ensure!(
        !path.starts_with('/'),
        "{label} path must be relative, got {path:?}"
    );
    let cleaned = clean(path);
    ensure!(
        cleaned != "." && cleaned != ".." && !cleaned.starts_with("../"),
        "{label} path must resolve inside the bundle dir, got {path:?}"
    );
    Ok(())
}

/// What the `source.yml` of a source says. Everything is optional.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SourceManifest {
    pub manifest_version: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub description: String,
    #[serde(deserialize_with = "texts")]
    pub authors: Vec<String>,
    #[serde(deserialize_with = "text")]
    pub homepage: String,
    #[serde(deserialize_with = "text")]
    pub license: String,
}

impl SourceManifest {
    pub fn parse(yaml: &[u8]) -> anyhow::Result<Self> {
        let m: Self = read(yaml).context("source.yml is not valid YAML")?;
        check_manifest_version(m.manifest_version)?;
        Ok(m)
    }
}

/// The `galaxy_info.description` in the `meta/main.yml` of a role; empty when there is none.
pub fn role_description(yaml: &[u8]) -> String {
    let meta = range_config::parse(yaml).unwrap_or_default();
    let description = meta["galaxy_info"]["description"].as_str();
    description.unwrap_or("").trim().to_owned()
}

/// The version in the `meta/version.yml` of a role; empty when there is none.
pub fn role_version(yaml: &[u8]) -> String {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct File {
        #[serde(deserialize_with = "text")]
        version: String,
    }
    let version = read::<File>(yaml).unwrap_or_default().version;
    version.trim().to_owned()
}

/// What the `galaxy.yml` of a collection says.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Collection {
    #[serde(deserialize_with = "text")]
    pub namespace: String,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub version: String,
    #[serde(deserialize_with = "text")]
    pub description: String,
}

impl Collection {
    pub fn parse(yaml: &[u8]) -> anyhow::Result<Self> {
        read(yaml).context("galaxy.yml is not valid YAML")
    }

    /// The collection in a directory. Its names become directories, so they have to look like names.
    pub fn read(directory: &Path) -> anyhow::Result<Self> {
        let yaml = std::fs::read(directory.join("galaxy.yml")).context("reading galaxy.yml")?;
        let collection = Self::parse(&yaml)?;
        ensure!(
            !collection.namespace.is_empty() && !collection.name.is_empty(),
            "galaxy.yml must define both namespace and name"
        );
        for part in [&collection.namespace, &collection.name] {
            ensure!(
                is_collection_part(part),
                "galaxy.yml: {part:?} is not a valid name"
            );
        }
        Ok(collection)
    }

    /// `namespace.name`: its identity, whatever the directory is called.
    pub fn fqcn(&self) -> String {
        format!("{}.{}", self.namespace, self.name)
    }
}

pub fn is_collection_part(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    !text.is_empty() && !text.starts_with('-') && text.chars().all(allowed)
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct RequiredRole {
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub src: String,
    #[serde(deserialize_with = "text")]
    pub version: String,
    #[serde(deserialize_with = "text")]
    pub scm: String,
}

/// `source` and `type` are set when the collection is not from Galaxy.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct RequiredCollection {
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub version: String,
    #[serde(deserialize_with = "text")]
    pub source: String,
    #[serde(deserialize_with = "text")]
    pub r#type: String,
}

/// `- name` or `- name: name`
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum SubscriptionRole {
    Name(String),
    Object {
        #[serde(default)]
        name: String,
    },
}

/// A `requirements.yml` for ansible-galaxy, with a list of our own that ansible-galaxy does not know.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Requirements {
    #[serde(deserialize_with = "list")]
    pub roles: Vec<RequiredRole>,
    #[serde(deserialize_with = "list")]
    pub collections: Vec<RequiredCollection>,
    #[serde(deserialize_with = "list")]
    subscription_roles: Vec<SubscriptionRole>,
}

impl Requirements {
    pub fn parse(yaml: &[u8]) -> anyhow::Result<Self> {
        read(yaml).context("requirements.yml is not valid YAML")
    }

    pub fn role_names(&self) -> Vec<String> {
        names(self.roles.iter().map(|r| &r.name))
    }

    pub fn collection_names(&self) -> Vec<String> {
        names(self.collections.iter().map(|c| &c.name))
    }

    pub fn subscription_role_names(&self) -> Vec<String> {
        names(self.subscription_roles.iter().map(|r| match r {
            SubscriptionRole::Name(name) | SubscriptionRole::Object { name } => name,
        }))
    }

    /// Without the subscription roles: ansible-galaxy refuses a list that it does not know.
    pub fn to_yaml(&self) -> String {
        let mut document = Vec::new();
        if !self.roles.is_empty() {
            let role = |r: &RequiredRole| {
                let mut fields = vec![("name", Yaml::text(&r.name))];
                push_text(&mut fields, "src", &r.src);
                push_text(&mut fields, "version", &r.version);
                push_text(&mut fields, "scm", &r.scm);
                Yaml::Map(fields)
            };
            let roles = self.roles.iter().map(role).collect();
            document.push(("roles", Yaml::List(roles)));
        }
        if !self.collections.is_empty() {
            let collection = |c: &RequiredCollection| {
                let mut fields = vec![("name", Yaml::text(&c.name))];
                push_text(&mut fields, "version", &c.version);
                push_text(&mut fields, "source", &c.source);
                push_text(&mut fields, "type", &c.r#type);
                Yaml::Map(fields)
            };
            let collections = self.collections.iter().map(collection).collect();
            document.push(("collections", Yaml::List(collections)));
        }
        Yaml::Map(document).write()
    }
}

fn names<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
    names.filter(|n| !n.is_empty()).cloned().collect()
}

/// The templates and roles that the VMs of a range config use, sorted.
pub fn infer_from_range_config(config: &[u8]) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let config = range_config::parse(&community::convert_range_config(config.to_vec()))
        .context("config.yml is not valid YAML")?;
    let vms = match config.get("lanista") {
        None | Some(Value::Null) => &[],
        Some(Value::Array(vms)) => vms.as_slice(),
        Some(_) => bail!("config.yml is not valid YAML: lanista is not a list"),
    };
    let name = |value: &Value| match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let (mut templates, mut roles) = (BTreeSet::new(), BTreeSet::new());
    for vm in vms {
        templates.extend(name(&vm["template"]));
        for role in vm["roles"].as_array().into_iter().flatten() {
            roles.extend(name(role).or_else(|| name(&role["name"])));
        }
    }
    let sorted = |set: BTreeSet<String>| set.into_iter().filter(|n| !n.is_empty()).collect();
    Ok((sorted(templates), sorted(roles)))
}

/// Reads a version as Galaxy and Go modules write them: also `v1.2.3`, `1.2` and `1`.
pub fn version(text: &str) -> Option<semver::Version> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let numbers = text.split('.').count();
    let short = numbers < 3 && text.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let full = if short {
        format!("{text}{}", ".0".repeat(3 - numbers))
    } else {
        text.to_owned()
    };
    semver::Version::parse(&full).ok()
}

/// Does an installed version fit what a `requirements.yml` asks for? There may be one operator. When a version cannot
/// be compared, only the same text fits: a wrong hint about an upgrade is better than none.
pub fn satisfies(installed: &str, wanted: &str) -> bool {
    let (installed, wanted) = (installed.trim(), wanted.trim());
    let (operator, wanted) = [">=", "<=", "==", "!=", ">", "<"]
        .iter()
        .find_map(|o| wanted.strip_prefix(o).map(|rest| (*o, rest.trim())))
        .unwrap_or(("==", wanted));
    if installed.is_empty() || wanted.is_empty() {
        return false;
    }
    let (Some(a), Some(b)) = (version(installed), version(wanted)) else {
        return operator == "==" && installed == wanted;
    };
    let order = a.cmp_precedence(&b);
    match operator {
        "==" => order.is_eq(),
        "!=" => order.is_ne(),
        ">" => order.is_gt(),
        ">=" => order.is_ge(),
        "<" => order.is_lt(),
        _ => order.is_le(),
    }
}

/// `namespace.name` in two parts.
pub fn split_fqcn(fqcn: &str) -> anyhow::Result<(&str, &str)> {
    fqcn.trim()
        .split_once('.')
        .filter(|(namespace, name)| is_collection_part(namespace) && is_collection_part(name))
        .ok_or_else(|| {
            anyhow!("collection {fqcn:?} must be a fully-qualified name in the form namespace.name")
        })
}

/// YAML that people read. It looks as that of Go does: four spaces, and quotes only where they are needed.
enum Yaml {
    Number(i64),
    Text(String),
    List(Vec<Yaml>),
    Map(Vec<(&'static str, Yaml)>),
}

fn push_text(fields: &mut Vec<(&'static str, Yaml)>, name: &'static str, text: &str) {
    if !text.is_empty() {
        fields.push((name, Yaml::text(text)));
    }
}

impl Yaml {
    fn text(text: &str) -> Self {
        Self::Text(text.to_owned())
    }

    fn write(&self) -> String {
        match self {
            Self::Map(fields) if fields.is_empty() => "{}\n".into(),
            _ => {
                let mut out = String::new();
                self.write_to(&mut out, 0);
                out
            }
        }
    }

    /// Writes the lines of a list or map; the first one without its indentation.
    fn write_to(&self, out: &mut String, indent: usize) {
        let space = " ".repeat(indent);
        match self {
            Self::Number(n) => *out += &format!("{n}\n"),
            Self::Text(text) => write_text(out, text, indent),
            Self::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    *out += if i > 0 { &space } else { "" };
                    *out += "- ";
                    item.write_to(out, indent + 2);
                }
            }
            Self::Map(fields) => {
                for (i, (name, value)) in fields.iter().enumerate() {
                    *out += if i > 0 { &space } else { "" };
                    *out += name;
                    *out += ":";
                    if let Self::List(_) | Self::Map(_) = value {
                        // Go indents to the next multiple of four
                        let indent = (indent / 4 + 1) * 4;
                        *out += "\n";
                        *out += &" ".repeat(indent);
                        value.write_to(out, indent);
                    } else {
                        *out += " ";
                        value.write_to(out, indent);
                    }
                }
            }
        }
    }
}

fn write_text(out: &mut String, text: &str, indent: usize) {
    let odd = |c: char| {
        (c.is_control() && !"\n\t".contains(c)) || "\u{85}\u{2028}\u{2029}\u{feff}".contains(c)
    };
    let quoted = text.contains(odd)
        || text.starts_with('\t')
        || text.ends_with(' ')
        || [" \n", "\n\t"].iter().any(|s| text.contains(s));
    if text.contains('\n') && !quoted {
        *out += "|";
        if text.starts_with([' ', '\n']) {
            *out += "4";
        }
        *out += match text.strip_suffix('\n') {
            None => "-",
            Some(rest) if rest.is_empty() || rest.ends_with('\n') => "+",
            Some(_) => "",
        };
        *out += "\n";
        let space = " ".repeat((indent / 4 + 1) * 4);
        for line in text.split_inclusive('\n') {
            *out += if line == "\n" { "" } else { &space };
            *out += line;
        }
        *out += if text.ends_with('\n') { "" } else { "\n" };
    } else if quoted && (text.contains(odd) || text.contains('\n'))
        || text.contains('\t')
        || means_something_else(text)
    {
        *out += "\"";
        for c in text.chars() {
            match c {
                '"' | '\\' => out.extend(['\\', c]),
                '\n' => *out += "\\n",
                '\t' => *out += "\\t",
                '\r' => *out += "\\r",
                c if odd(c) && c <= '\u{ff}' => *out += &format!("\\x{:02X}", u32::from(c)),
                c if odd(c) => *out += &format!("\\u{:04X}", u32::from(c)),
                c => out.push(c),
            }
        }
        *out += "\"\n";
    } else if needs_quotes(text) {
        *out += &format!("'{}'\n", text.replace('\'', "''"));
    } else {
        *out += &format!("{text}\n");
    }
}

/// Is this a number, a date, a boolean or nothing when it has no quotes?
fn means_something_else(text: &str) -> bool {
    static NOT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:|~|<<|null|Null|NULL|true|True|TRUE|false|False|FALSE|yes|Yes|YES|no|No|NO|on|On|ON|off|Off|OFF|[yYnN]",
            r"|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN)",
            r"|[-+]?(?:[0-9][0-9_]*(?:\.[0-9_]*)?|\.[0-9]+)(?:[eE][-+]?[0-9]+)?",
            r"|[-+]?0(?:[xX][0-9a-fA-F_]+|[bB][01_]+|[oO][0-7_]+)",
            r"|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+(?:\.[0-9_]*)?",
            r"|[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}(?:[Tt ][0-9]{1,2}:[0-9]{1,2}:[0-9]{1,2}(?:\.[0-9]+)?(?:Z|[-+][0-9:]+)?)?)$"
        ))
        .expect("a pattern")
    });
    NOT_TEXT.is_match(text)
}

/// Would YAML read something of this text as syntax?
fn needs_quotes(text: &str) -> bool {
    text.starts_with(|c| "#,[]{}&*!|>'\"%@` ".contains(c))
        || text.starts_with("---")
        || text.starts_with("...")
        || text.ends_with([' ', ':'])
        || ["-", "?"].contains(&text)
        || ["- ", "? ", ": "].iter().any(|s| text.starts_with(s))
        || text.contains(": ")
        || text.contains(" #")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str =
        "manifest_version: 1\nid: windows/dc\nname: DC\nversion: 1.10\nconfig: range-config.yml\n";

    fn error(yaml: &str) -> String {
        format!(
            "{:#}",
            BlueprintManifest::parse(yaml.as_bytes()).unwrap_err()
        )
    }

    #[test]
    fn manifests() {
        let m = BlueprintManifest::parse(MANIFEST.as_bytes()).unwrap();
        assert_eq!((&*m.id, &*m.version), ("windows/dc", "1.10"));
        let with = |from: &str, to: &str| error(&MANIFEST.replace(from, to));
        assert!(with("manifest_version: 1", "manifest_version: 2").contains("up to 1"));
        assert!(with("id: windows/dc", "id: ../dc").starts_with("id must match"));
        assert!(with("id: windows/dc", "id: a/b/c/d").starts_with("id must match"));
        assert_eq!(with("name: DC", "name:"), "name is required");
        assert!(with("1.10", "one").contains("semver, got \"one\""));
        for config in ["/etc/passwd", "../a.yml", "a/../../b", ".", "''"] {
            assert!(
                with("range-config.yml", config).starts_with("config"),
                "{config}"
            );
        }
        assert!(error("a: [").starts_with("blueprint.yml is not valid YAML"));
    }

    #[test]
    fn requirements() {
        let yaml =
            b"roles:\n- name: a.b\n  version: 1.10\n- src: https://example.com/x.git\n  scm: git\n\
            collections:\n- {name: c.d, version: '>=1.0'}\nsubscription_roles: [x, {name: y}]\n";
        let r = Requirements::parse(yaml).unwrap();
        assert_eq!(r.role_names(), ["a.b"]);
        assert_eq!(r.subscription_role_names(), ["x", "y"]);
        assert_eq!(
            r.to_yaml(),
            "roles:\n    - name: a.b\n      version: \"1.10\"\n    - name: \"\"\n      src: https://example.com/x.git\n      \
             scm: git\ncollections:\n    - name: c.d\n      version: '>=1.0'\n"
        );
        assert_eq!(
            Requirements::parse(b"# nothing\n").unwrap(),
            Requirements::default()
        );
        assert_eq!(Requirements::default().to_yaml(), "{}\n");
    }

    #[test]
    fn collections_have_plain_names() {
        let dir = tempfile::tempdir().unwrap();
        for (name, good) in [
            ("telemetry", true),
            ("../../x", false),
            ("a/b", false),
            ("..", false),
        ] {
            let yaml = format!("namespace: lanista\nname: {name}\nversion: 1.0\n");
            std::fs::write(dir.path().join("galaxy.yml"), yaml).unwrap();
            assert_eq!(Collection::read(dir.path()).is_ok(), good, "{name}");
        }
    }

    #[test]
    fn inferred() {
        let yaml = b"lanista:\n- template: b\n  roles: [z, {name: x.y, depends_on: []}, 5]\n- template: a\n- {}\n";
        let (templates, roles) = infer_from_range_config(yaml).unwrap();
        assert_eq!(templates, ["a", "b"]);
        assert_eq!(roles, ["5", "x.y", "z"]);
        assert!(infer_from_range_config(b"lanista: x").is_err());
        assert_eq!(infer_from_range_config(b"").unwrap(), (vec![], vec![]));
    }

    #[test]
    fn versions() {
        for (installed, wanted, fits) in [
            ("1.2.3", "1.2.3", true),
            ("v1.2", "1.2.0", true),
            ("1.2.3+build", "1.2.3", true),
            ("1.2.3", ">=1.3", false),
            ("2.0.0", ">= 1.3", true),
            ("2.0.0", "!=2.0.0", false),
            ("main", "main", true),
            ("main", ">=1", false),
            ("", "1.0.0", false),
        ] {
            assert_eq!(satisfies(installed, wanted), fits, "{installed} {wanted}");
        }
    }

    /// Writes what `to_yaml` makes of the texts in a JSON file, to compare it with what Go makes.
    #[test]
    #[ignore = "a tool: YAML_TEXTS and YAML_OUT are files"]
    fn write_yaml() {
        let read = std::fs::read(std::env::var("YAML_TEXTS").unwrap()).unwrap();
        let texts: Vec<String> = serde_json::from_slice(&read).unwrap();
        let yaml = |t: &String| {
            let manifest = BlueprintManifest {
                description: t.clone(),
                tags: vec![t.clone()],
                ..Default::default()
            };
            manifest.to_yaml()
        };
        let out: Vec<String> = texts.iter().map(yaml).collect();
        std::fs::write(
            std::env::var("YAML_OUT").unwrap(),
            serde_json::to_vec(&out).unwrap(),
        )
        .unwrap();
    }
}
