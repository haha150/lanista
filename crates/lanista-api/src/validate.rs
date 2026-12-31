//! Checks range configs against the schema and against what is on the server.

use crate::ansible::InstalledNames;
use crate::app::App;
use crate::http::Caller;
use crate::models::{Range, Table, TailnetRecord};
use crate::range_config::{self, RangeConfig, insert_range_id};
use crate::{tailnets, templates};
use anyhow::{Context, anyhow, bail, ensure};
use jsonschema::error::{TypeKind, ValidationErrorKind};
use jsonschema::{Draft, ValidationError, Validator};
use regex::Regex;
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::LazyLock;

/// Names go into commands and paths, so there must be nothing in them that means something to a shell.
static VM_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9.-]{0,62}$").expect("a valid pattern"));

static HOST_NAME: LazyLock<Regex> = LazyLock::new(|| {
    let label = r"([a-zA-Z0-9]|[a-zA-Z0-9][a-zA-Z0-9\-]{0,61}[a-zA-Z0-9])";
    Regex::new(&format!(r"^{label}(\.{label})*$")).expect("a valid pattern")
});

/// What the crate makes of `\s` in a pattern.
const SPACE: &str = "[ \t\n\r\u{000b}\u{000c}\u{00a0}\u{feff}\u{2003}\u{2029}]";

/// The schema of range configs.
pub fn schema(app: &App) -> anyhow::Result<Validator> {
    let path = app.path("ansible/user-files/range-config.jsonschema");
    compile(&std::fs::read(path).context("can't read schema")?)
}

fn compile(schema: &[u8]) -> anyhow::Result<Validator> {
    let schema = range_config::parse(schema).context("can't parse schema")?;
    // The file says 2019-09, but it was always read as draft 7, and everybody's configs passed that
    jsonschema::options()
        .with_draft(Draft::Draft7)
        .with_format("hostname", |name: &str| {
            name.len() < 256 && HOST_NAME.is_match(name)
        })
        .should_validate_formats(true)
        .build(&schema)
        .map_err(|e| anyhow!("can't validate YAML: {e}"))
}

/// Checks YAML or JSON against a schema, and says everything that is wrong.
pub fn check_schema(schema: &Validator, config: &[u8]) -> anyhow::Result<()> {
    ensure!(
        !config.is_empty(),
        "can't parse input: input must not be empty"
    );
    ensure!(
        std::str::from_utf8(config).is_ok(),
        "can't parse input: input must be valid UTF-8"
    );
    let config = serde_json::from_slice(config)
        .or_else(|_| range_config::parse(config))
        .map_err(|e| anyhow!("can't parse input: invalid YAML: {e:#}"))?;
    let mut problems = Vec::new();
    let errors: Vec<_> = schema.iter_errors(&config).collect();
    describe_all(&errors, &mut problems);
    ensure!(problems.is_empty(), "invalid YAML: {}", problems.join("; "));
    Ok(())
}

/// Where a value has the wrong type, nothing else about it matters.
fn describe_all(errors: &[ValidationError<'_>], to: &mut Vec<String>) {
    let is_type = |e: &ValidationError<'_>| matches!(e.kind(), ValidationErrorKind::Type { .. });
    for error in errors {
        let has_wrong_type =
            |e: &ValidationError<'_>| is_type(e) && e.instance_path() == error.instance_path();
        if is_type(error) || !errors.iter().any(has_wrong_type) {
            describe(error, to);
        }
    }
}

/// Writes an error as `field: reason`.
fn describe(error: &ValidationError<'_>, to: &mut Vec<String>) {
    use ValidationErrorKind as Kind;
    let path = error.instance_path().as_str();
    let field = if path.is_empty() {
        "(root)".to_owned()
    } else {
        path[1..]
            .replace('/', ".")
            .replace("~1", "/")
            .replace("~0", "~")
    };
    let mut branches: &[Vec<ValidationError<'static>>] = &[];
    let reason = match error.kind() {
        Kind::Required { property } => {
            format!("{} is required", property.as_str().unwrap_or_default())
        }
        Kind::Type { kind } => {
            let expected = match kind {
                TypeKind::Single(kind) => kind.to_string(),
                TypeKind::Multiple(kinds) => {
                    let kinds: Vec<_> = kinds.iter().map(|k| k.to_string()).collect();
                    format!("[{}]", kinds.join(","))
                }
            };
            let given = type_of(error.instance());
            format!("Invalid type. Expected: {expected}, given: {given}")
        }
        Kind::AdditionalProperties { unexpected } => {
            to.extend(
                unexpected
                    .iter()
                    .map(|p| format!("{field}: Additional property {p} is not allowed")),
            );
            return;
        }
        Kind::AnyOf { context } => {
            branches = context;
            "Must validate at least one schema (anyOf)".into()
        }
        Kind::OneOfNotValid { context } => {
            branches = context;
            "Must validate one and only one schema (oneOf)".into()
        }
        Kind::OneOfMultipleValid { .. } => "Must validate one and only one schema (oneOf)".into(),
        Kind::Not { .. } => "Must not validate the schema (not)".into(),
        Kind::Constant { expected_value } => format!("{field} does not match: {expected_value}"),
        Kind::Enum { options } => {
            let options = options.as_array().into_iter().flatten();
            let options: Vec<_> = options.map(Value::to_string).collect();
            let options = options.join(", ");
            format!("{field} must be one of the following: {options}")
        }
        Kind::UniqueItems => "array items must be unique".into(),
        Kind::MinItems { limit } => format!("Array must have at least {limit} items"),
        Kind::MaxItems { limit } => format!("Array must have at most {limit} items"),
        Kind::MinLength { limit } => {
            format!("String length must be greater than or equal to {limit}")
        }
        Kind::MaxLength { limit } => format!("String length must be less than or equal to {limit}"),
        Kind::Pattern { pattern } => {
            // The crate replaces this
            let pattern = pattern.replace(SPACE, r"\s");
            format!("Does not match pattern '{pattern}'")
        }
        Kind::Format { format } => format!("Does not match format '{format}'"),
        Kind::Minimum { limit } => format!("Must be greater than or equal to {limit}"),
        Kind::Maximum { limit } => format!("Must be less than or equal to {limit}"),
        _ => error.to_string(),
    };
    to.push(format!("{field}: {reason}"));
    // Also what is wrong in the alternative that was probably meant: not one that wants another type
    let other_type = |branch: &&Vec<ValidationError<'_>>| {
        branch.iter().any(|e| {
            matches!(e.kind(), Kind::Type { .. }) && e.instance_path() == error.instance_path()
        })
    };
    if let Some(errors) = branches.iter().min_by_key(other_type) {
        describe_all(errors, to);
    }
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Checks what the schema cannot say, for the range of the caller: names, addresses, and that templates, roles, nodes
/// and the tailnet exist. So a user hears of a problem now, and not in the middle of a deployment.
pub fn check_range(caller: &Caller, config: &[u8]) -> anyhow::Result<()> {
    let range = caller.range()?;
    let id = range.range_id();
    let parsed = RangeConfig::parse(config)?;
    let nodes = Nodes {
        app: &caller.app,
        known: OnceCell::new(),
    };
    let installed = InstalledNames::new(caller);
    let has_role = |role: &str| installed.has_role(role);
    let check_roles = |roles: &Value| check_roles(roles, caller.user.user_id(), &has_role);
    if let Some(router) = &parsed.router {
        if !router.vm_name.is_empty() {
            check_name("router.vm_name", &insert_range_id(&router.vm_name, id))?;
        }
        nodes
            .check(&router.target_node)
            .context("router target_node error")?;
        check_roles(&router.roles)?;
    }
    check_tailnet(&caller.app, range, config)?;
    let templates = templates::names(caller, true)?;
    let mut seen = Seen::default();
    for vm in &parsed.lanista {
        seen.check(vm, id)?;
        ensure!(
            templates.contains(&vm.template),
            "template not found or not built on this server: {} for VM: {}",
            vm.template,
            vm.vm_name
        );
        nodes
            .check(&vm.target_node)
            .with_context(|| format!("VM '{}' target_node error", vm.vm_name))?;
        check_roles(&vm.roles)?;
    }
    Ok(())
}

fn check_name(field: &str, name: &str) -> anyhow::Result<()> {
    ensure!(
        VM_NAME.is_match(name),
        "{field} {name:?} is invalid: must be 1-63 chars of letters, digits, '.' or '-' and start with a letter or digit"
    );
    Ok(())
}

/// What must be there only once.
#[derive(Default)]
struct Seen {
    addresses: HashSet<(i64, i64)>,
    names: HashSet<String>,
    host_names: HashSet<String>,
    /// Domain and NETBIOS name.
    computers: HashSet<(String, String)>,
}

impl Seen {
    fn check(&mut self, vm: &range_config::Vm, range_id: &str) -> anyhow::Result<()> {
        check_name("vm_name", &insert_range_id(&vm.vm_name, range_id))?;
        let host_name = insert_range_id(&vm.hostname, range_id);
        if !host_name.is_empty() {
            check_name("hostname", &host_name)?;
        }
        ensure!(
            self.addresses.insert((vm.vlan, vm.ip_last_octet)),
            "duplicate vlan and ip_last_octet combination found: vlan: {}, ip_last_octet: {} for VM: {}",
            vm.vlan,
            vm.ip_last_octet,
            vm.vm_name
        );
        ensure!(
            self.names.insert(vm.vm_name.clone()),
            "duplicate VM name found: {}",
            vm.vm_name
        );
        ensure!(
            self.host_names.insert(vm.hostname.clone()),
            "duplicate hostname name found: {}",
            vm.hostname
        );
        // https://learn.microsoft.com/en-us/troubleshoot/windows-server/active-directory/naming-conventions-for-computer-domain-site-ou
        if !vm.domain.fqdn.is_empty() {
            let computer = host_name.chars().take(15).collect();
            ensure!(
                self.computers.insert((vm.domain.fqdn.clone(), computer)),
                "duplicate Windows hostname name found: {}\nWindows hostnames are truncated to 15 characters so the \
                 first 15 characters must be unique",
                vm.hostname
            );
        }
        Ok(())
    }
}

/// The nodes of the cluster, asked for once.
struct Nodes<'a> {
    app: &'a App,
    known: OnceCell<Vec<String>>,
}

impl Nodes<'_> {
    /// No node is fine: we choose one then.
    fn check(&self, node: &str) -> anyhow::Result<()> {
        if node.is_empty() {
            return Ok(());
        }
        if self.known.get().is_none() {
            let proxmox = self
                .app
                .root_proxmox()
                .context("failed to get proxmox client")?;
            let nodes = proxmox.nodes().context("failed to get cluster nodes")?;
            self.known
                .get_or_init(|| nodes.into_iter().map(|n| n.node).collect());
        }
        let exists = self
            .known
            .get()
            .is_some_and(|k| k.iter().any(|n| n == node));
        ensure!(exists, "target_node '{node}' does not exist in the cluster");
        Ok(())
    }
}

/// Checks that the roles are installed, also those that others depend on.
fn check_roles(
    roles: &Value,
    user_id: &str,
    has_role: &dyn Fn(&str) -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    for role in roles.as_array().into_iter().flatten() {
        let Some(name) = role.as_str().or_else(|| role["name"].as_str()) else {
            continue;
        };
        let others = role["depends_on"].as_array().into_iter().flatten();
        for name in std::iter::once(name).chain(others.filter_map(|d| d["role"].as_str())) {
            let exists = has_role(name).context("error checking if role exists on the server")?;
            ensure!(
                exists,
                "the role '{name}' does not exist on the Lanista server for user {user_id}"
            );
        }
    }
    Ok(())
}

fn check_tailnet(app: &App, range: &Range, config: &[u8]) -> anyhow::Result<()> {
    let name = tailnets::name_in_config(config);
    if name.is_empty() {
        return Ok(());
    }
    let tailnet = TailnetRecord::find(&app.db, "name", &name)?;
    if !tailnet.is_some_and(|t| t.shared() || t.ranges().iter().any(|r| r == range.id())) {
        bail!(
            "router.tailscale.tailnet: {name} does not exist or range {} may not use it (see `lanista tailnet list`)",
            range.range_id()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::Path;

    fn range_schema() -> Validator {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("lanista-server/ansible/user-files/range-config.jsonschema");
        compile(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn fixtures() {
        let schema = range_schema();
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ranges");
        let mut count = 0;
        for file in std::fs::read_dir(directory).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let result = check_schema(&schema, &std::fs::read(&path).unwrap());
            assert_eq!(
                result.is_err(),
                name.starts_with("invalid-"),
                "{name}: {result:?}"
            );
            count += 1;
        }
        assert!(count >= 10);
    }

    #[test]
    fn messages() {
        let schema = range_schema();
        let check = |change: &dyn Fn(&mut Value)| {
            let mut config = json!({"lanista": [{
                "vm_name": "a", "hostname": "a", "template": "t", "vlan": 10, "ip_last_octet": 5, "ram_gb": 2,
                "cpus": 2, "linux": true
            }]});
            change(&mut config);
            check_schema(&schema, config.to_string().as_bytes())
                .map_or_else(|e| e.to_string(), |()| String::new())
        };
        assert_eq!(check(&|_| {}), "");
        let vm = |field: &'static str, value: Value| {
            check(&move |c| c["lanista"][0][field] = value.clone())
        };
        for (error, expected) in [
            (
                vm("vlan", json!("x")),
                "lanista.0.vlan: Invalid type. Expected: integer, given: string",
            ),
            (
                vm("vlan", json!(999)),
                "lanista.0.vlan: Must be less than or equal to 255",
            ),
            (
                vm("oops", json!(1)),
                "lanista.0: Additional property oops is not allowed",
            ),
            (
                vm("domain", json!({"fqdn": "a b", "role": "member"})),
                "lanista.0.domain.fqdn: Does not match format 'hostname'",
            ),
            (
                vm("linux", json!({"oops": 1})),
                "lanista.0.linux: Additional property oops is not allowed",
            ),
            (
                vm("windows", json!({"sysprep": true})),
                "one and only one schema (oneOf)",
            ),
            (
                check(&|c| c["oops"] = json!(1)),
                "(root): Additional property oops is not allowed",
            ),
            (
                check(&|c| {
                    c["lanista"][0].as_object_mut().unwrap().remove("template");
                }),
                "lanista.0: template is required",
            ),
        ] {
            assert!(error.contains(expected), "{error}\n{expected}");
        }
        let empty = check_schema(&schema, b"").unwrap_err().to_string();
        assert_eq!(empty, "can't parse input: input must not be empty");
        assert!(check_schema(&schema, b"a: [").is_err());
    }

    #[test]
    fn duplicates() {
        let vm = |name: &str, host: &str, octet: i64| range_config::Vm {
            vm_name: name.into(),
            hostname: host.into(),
            ip_last_octet: octet,
            domain: range_config::Domain {
                fqdn: "x.local".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut seen = Seen::default();
        seen.check(&vm("{{ range_id }}-a", "computer-number-1", 1), "R")
            .unwrap();
        seen.check(&vm("b", "other", 2), "R").unwrap();
        for (vm, expected) in [
            (vm("c", "c", 1), "duplicate vlan"),
            (vm("b", "d", 3), "duplicate VM name"),
            (vm("e", "other", 4), "duplicate hostname"),
            (vm("f", "computer-number-2", 5), "duplicate Windows"),
            (vm("g;id", "g", 6), "vm_name \"g;id\" is invalid"),
            (vm("h", "$(id)", 7), "hostname \"$(id)\" is invalid"),
        ] {
            let error = seen.check(&vm, "R").unwrap_err().to_string();
            assert!(error.starts_with(expected), "{error}");
        }
    }

    #[test]
    fn roles() {
        let has = |role: &str| Ok(role == "good");
        let check = |roles: Value| check_roles(&roles, "U", &has).map_err(|e| e.to_string());
        assert!(check(json!(["good", {"name": "good", "depends_on": [{"role": "good"}]}])).is_ok());
        assert!(check(Value::Null).is_ok());
        assert_eq!(
            check(json!([{"name": "good", "depends_on": [{"role": "bad"}]}])).unwrap_err(),
            "the role 'bad' does not exist on the Lanista server for user U"
        );
    }
}
