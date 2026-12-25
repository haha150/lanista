//! Makes the config of a golden range out of that of the saved one.

use super::GoldenVm;
use crate::blueprints::with_range_id_placeholder;
use crate::plan::RANGE_ID_PLACEHOLDER;
use crate::range_config::{insert_range_id, parse};
use anyhow::{Context, bail, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::LazyLock;

pub struct Golden {
    pub yaml: String,
    pub vms: Vec<GoldenVm>,
    pub warnings: Vec<String>,
}

/// The same config with the copies as templates.
pub fn build(source: &[u8], name: &str, range_id: &str) -> anyhow::Result<Golden> {
    // Also when the names are written out: a copy must not have the name of a VM of the saved range
    let mut config = parse(&with_range_id_placeholder(source, range_id))?;
    ensure!(
        config["defaults"]["use_cert_auth"] != true,
        "ranges with defaults.use_cert_auth cannot be saved: their VMs only accept the source range's key"
    );
    let list = config
        .get_mut("lanista")
        .and_then(Value::as_array_mut)
        .filter(|l| !l.is_empty())
        .context("the range config has no VMs")?;
    let (mut vms, mut warnings) = (Vec::<GoldenVm>::new(), Vec::new());
    for item in list {
        let vm = item
            .as_object_mut()
            .context("invalid VM entry in the range config")?;
        let vm_name = vm
            .get("vm_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let short = RANGE_ID_PLACEHOLDER.replace_all(&vm_name, "");
        let short = short.trim_matches(['-', '.', ' ']);
        let mut template = format!("golden-{name}-{}", short.to_lowercase());
        if template.len() > 63 {
            template.truncate(template.floor_char_boundary(63));
            template.truncate(template.trim_end_matches(['-', '.']).len());
        }
        if short.is_empty() || vms.iter().any(|v| v.template == template) {
            bail!("cannot derive a unique template name for VM {vm_name:?}");
        }
        vm.insert("template".into(), template.as_str().into());
        // The saved machine has its name already, and members of a domain must keep it
        if let Some(Value::String(hostname)) = vm.get_mut("hostname") {
            *hostname = insert_range_id(hostname, range_id);
        }
        if let Some(Value::Object(windows)) = vm.get_mut("windows") {
            windows.remove("sysprep"); // it would undo the saved setup
        }
        if let (Some(Value::Object(domain)), true) = (vm.get("domain"), warnings.is_empty()) {
            let fqdn = domain.get("fqdn").and_then(Value::as_str).unwrap_or("");
            warnings.push(format!(
                "the range contains the domain {fqdn}: copies get new IP addresses, so check DNS and domain logons after the first deploy"
            ));
        }
        vms.push(GoldenVm {
            vm: insert_range_id(&vm_name, range_id),
            template,
        });
    }
    let mut yaml = format!(
        "# yaml-language-server: $schema=https://raw.githubusercontent.com/haha150/lanista/main/docs/static/schemas/range-config.json\n\
         # Golden range {name:?}, saved from {range_id}.\n"
    );
    write_block(&mut yaml, &config, 0);
    Ok(Golden {
        yaml,
        vms,
        warnings,
    })
}

/// Writes a list or map. The YAML libraries leave out quotes that Ansible needs: it reads `12:30` as 750.
fn write_block(out: &mut String, value: &Value, indent: usize) {
    let pad = " ".repeat(indent);
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                let _ = write!(out, "{pad}{}:", scalar(&json!(key)));
                if is_block(value) {
                    out.push('\n');
                    write_block(out, value, indent + 2);
                } else {
                    let _ = writeln!(out, " {}", scalar(value));
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                let start = out.len();
                if is_block(item) {
                    write_block(out, item, indent + 2);
                    // The first line of the item gets the dash
                    out.replace_range(start..start + indent + 2, &format!("{pad}- "));
                } else {
                    let _ = writeln!(out, "{pad}- {}", scalar(item));
                }
            }
        }
        _ => {}
    }
}

fn is_block(value: &Value) -> bool {
    match value {
        Value::Object(fields) => !fields.is_empty(),
        Value::Array(items) => !items.is_empty(),
        _ => false,
    }
}

fn scalar(value: &Value) -> String {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("^[A-Za-z_/]([A-Za-z0-9_./ -]*[A-Za-z0-9_./-])?$").expect("a correct pattern")
    });
    match value {
        // `yes` and `null` look plain, but are not texts
        Value::String(s) if PLAIN.is_match(s) && parse(s.as_bytes()).is_ok_and(|v| v == *s) => {
            s.clone()
        }
        // JSON is YAML too
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_become_templates() {
        let golden = build(super::super::tests::SOURCE.as_bytes(), "corp", "RA").unwrap();
        let vms = serde_json::to_value(&golden.vms).unwrap();
        assert_eq!(
            vms,
            json!([{"vm": "RA-DC01", "template": "golden-corp-dc01"}, {"vm": "RA-web", "template": "golden-corp-web"}])
        );
        let config = parse(golden.yaml.as_bytes()).unwrap();
        let dc = &config["lanista"][0];
        // The copy gets a new VM name, but must keep the name Windows has
        assert_eq!(dc["vm_name"], "{{ range_id }}-DC01");
        assert_eq!(dc["hostname"], "RA-DC01");
        assert_eq!(dc["template"], "golden-corp-dc01");
        assert_eq!(dc["windows"], json!({}));
        assert_eq!(config["lanista"][1]["linux"], true);
        assert_eq!(golden.warnings.len(), 1);
        assert!(
            golden
                .yaml
                .contains("# Golden range \"corp\", saved from RA.\n")
        );
        for (what, bad) in [
            (
                "cert auth",
                "defaults: {use_cert_auth: yes}\nlanista: [{vm_name: a}]",
            ),
            ("no VMs", "lanista: []"),
            ("not a VM", "lanista: [a]"),
            ("no config", ""),
            (
                "duplicates",
                r#"lanista: [{vm_name: "{{ range_id }}-a"}, {vm_name: "a"}]"#,
            ),
        ] {
            assert!(build(bad.as_bytes(), "x", "RA").is_err(), "{what} accepted");
        }
        let long = format!(
            "lanista: [{{vm_name: {}-{}}}]",
            "a".repeat(53),
            "b".repeat(9)
        );
        let long = build(long.as_bytes(), "x", "RA").unwrap();
        assert_eq!(long.vms[0].template, format!("golden-x-{}", "a".repeat(53)));
    }

    #[test]
    fn copies_get_their_own_names() {
        let source = b"lanista:\n  - {vm_name: ALI-web01, hostname: ALI-web01, template: x}\n";
        let golden = build(source, "lab", "ALI").unwrap();
        assert_eq!(
            serde_json::to_value(&golden.vms).unwrap(),
            json!([{"vm": "ALI-web01", "template": "golden-lab-web01"}])
        );
        let vm = &parse(golden.yaml.as_bytes()).unwrap()["lanista"][0];
        assert_eq!(vm["vm_name"], "{{ range_id }}-web01");
        assert_eq!(vm["hostname"], "ALI-web01");
    }

    #[test]
    fn written_values_stay_the_same() {
        let value = json!({
            "a b": [1, 1.5, true, null, "yes", "12:30", "2024-01-31", "010", "1e3", "null", "", " x", "x ", "- a", "a: b", "a #b"],
            "yes": {"empty": {}, "none": [], "deep": [[1, [2]], [{"x": [{"y": 1, "z": "two\nlines \"q\" \\ ä"}]}]]},
            "plain": "Some text/with-a.dot", "{{ range_id }}": "{{ range_id }}-x",
        });
        let mut yaml = String::new();
        write_block(&mut yaml, &value, 0);
        assert_eq!(parse(yaml.as_bytes()).unwrap(), value, "{yaml}");
        assert!(yaml.contains("plain: Some text/with-a.dot\n"));
        assert!(yaml.contains("- \"12:30\"\n") && yaml.contains("- \"2024-01-31\"\n"));
    }
}
