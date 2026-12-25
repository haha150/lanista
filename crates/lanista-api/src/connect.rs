//! How to reach the VMs of a range.

use crate::access::vms_for_range;
use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, json};
use crate::models::{Range, RangeVm};
use crate::range_config::{self, insert_range_id};
use crate::{ansible, community, tailnets, vms};
use http::StatusCode;
use http::header::CACHE_CONTROL;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::Path;
use std::sync::LazyLock;

type Defaults = Map<String, Value>;

#[derive(Clone, Debug, Default, Serialize)]
pub struct ConnectInfo {
    #[serde(rename = "rangeID")]
    pub range_id: String,
    pub network: String,
    /// The tailnet the range is on, when the caller may use it.
    pub tailnet: String,
    #[serde(rename = "usesKeys")]
    pub uses_keys: bool,
    pub machines: Vec<ConnectMachine>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ConnectMachine {
    pub name: String,
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    pub ip: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    /// `windows`, `linux`, `macos`, or empty when it is not in the range config.
    pub os: String,
    pub logins: Vec<ConnectLogin>,
    /// `user@address`, for Linux and macOS, and for Windows when the range uses SSH keys.
    pub ssh: String,
    /// For the first login of Windows that has a password.
    #[serde(rename = "rdpFile")]
    pub rdp_file: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ConnectLogin {
    pub user: String,
    /// Empty: use the SSH key of the range.
    pub password: String,
}

/// From the database and the range config, without asking Proxmox. Also returns the config.
pub fn info_from_db(app: &App, range: &Range) -> anyhow::Result<(ConnectInfo, Vec<u8>)> {
    let path = range_config::path(app, range.range_id());
    let config = match community::read_range_config(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
        config => config?,
    };
    let defaults = ansible::merged_defaults(&app.path("ansible/server-config.yml"), &path);
    let group_vars = app.path("ansible/range-management/group_vars");
    let vms = vms_for_range(app, range)?;
    Ok((info(range, &config, &defaults, &vms, &group_vars), config))
}

/// For the range of the request, with the present state of the VMs.
pub fn load(ctx: &Ctx) -> Result<ConnectInfo, ApiError> {
    let mut range = ctx.range()?;
    vms::update_range_vm_data(ctx, &mut range)?;
    let (mut info, config) = info_from_db(&ctx.app, &range)?;
    let name = tailnets::name_in_config(&config);
    if !name.is_empty()
        && let Ok(Some(tailnet)) = tailnets::find(&ctx.app, &name)
        && tailnets::can_use(ctx, &tailnet)
    {
        info.tailnet = name;
    }
    Ok(info)
}

pub fn get_connect_info(ctx: &Ctx) -> Answer {
    let answer = json(StatusCode::OK, &load(ctx)?)?;
    Ok(answer.header(CACHE_CONTROL, "no-store")) // it has passwords
}

fn info(
    range: &Range,
    config: &[u8],
    defaults: &Defaults,
    vms: &[RangeVm],
    group_vars: &Path,
) -> ConnectInfo {
    let number = range.range_number();
    // Read without fixed types, so that a mistake in one VM does not hide the logins of the others
    let config = range_config::parse(config).unwrap_or_else(|e| {
        tracing::warn!(
            "cannot read the logins of range {}: {e:#}",
            range.range_id()
        );
        Value::Null
    });
    let of_config = config["lanista"].as_array().map_or(&[][..], |v| v);
    let uses_keys = defaults.get("use_cert_auth") == Some(&Value::Bool(true));
    let machine = |vm: &RangeVm| {
        let mut m = ConnectMachine {
            name: vm.name().into(),
            proxmox_id: vm.proxmox_id(),
            powered_on: vm.powered_on(),
            ..Default::default()
        };
        // "null" while the VM is off
        if vm.ip().parse::<IpAddr>().is_ok() {
            m.ip = vm.ip().into();
        }
        let is_it = |c: &&Value| insert_range_id(&text(&c["vm_name"]), range.range_id()) == m.name;
        if let Some(c) = of_config.iter().find(is_it) {
            let octet = c["ip_last_octet"].as_i64().unwrap_or(0);
            if m.ip.is_empty() && octet > 0 {
                let vlan = c["vlan"].as_i64().unwrap_or(0);
                m.ip = format!("10.{number}.{vlan}.{octet}");
            }
            m.os = system(c).into();
            // Nobody knows the logins of a VM that Lanista does not set up
            if c["unmanaged"] != true {
                m.logins = logins(c, &m.name, defaults, uses_keys, group_vars);
            }
        }
        for login in m.logins.iter().filter(|_| !m.ip.is_empty()) {
            if m.os == "windows" && !login.password.is_empty() {
                if m.rdp_file.is_empty() {
                    m.rdp_file = rdp_file(&m.ip, &login.user);
                }
            } else if m.ssh.is_empty() && is_ssh_user(&login.user) {
                m.ssh = format!("{}@{}", login.user, m.ip);
            }
        }
        m
    };
    let mut machines: Vec<_> = vms
        .iter()
        .filter(|vm| !vm.is_router())
        .map(machine)
        .collect();
    machines.sort_by(|a, b| a.name.cmp(&b.name));
    ConnectInfo {
        range_id: range.range_id().into(),
        network: format!("10.{number}.0.0/16"),
        tailnet: String::new(),
        uses_keys,
        machines,
    }
}

/// A text of the config. Passwords like 12345 are numbers in YAML.
fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn system(vm: &Value) -> &'static str {
    let is = |name: &str| !vm[name].is_null() && vm[name] != false;
    ["windows", "macos", "linux"]
        .into_iter()
        .find(|s| is(s))
        .unwrap_or("")
}

/// The accounts Lanista sets up, the most useful first.
fn logins(
    vm: &Value,
    vm_name: &str,
    defaults: &Defaults,
    uses_keys: bool,
    group_vars: &Path,
) -> Vec<ConnectLogin> {
    let default = |key: &str| defaults.get(key).map(text).unwrap_or_default();
    let system = system(vm);
    if system.is_empty() {
        return Vec::new();
    }
    let mut local = template_login(system, &text(&vm["template"]), group_vars);
    if uses_keys {
        // The passwords of templates are replaced by random ones
        local.password.clear();
        let user = default(&format!("cert_auth_{system}_user"));
        if !user.is_empty() {
            local.user = user;
        }
    }
    if system != "windows" {
        return vec![local];
    }

    let mut logins: Vec<ConnectLogin> = Vec::new();
    let mut add = |domain: &str, mut user: String, password: String| {
        if user.is_empty() || password.is_empty() {
            return;
        }
        if !domain.is_empty() && !user.contains(['\\', '@']) {
            user = format!("{domain}\\{user}");
        }
        let lower = user.to_lowercase();
        if !logins.iter().any(|l| l.user.to_lowercase() == lower) {
            logins.push(ConnectLogin { user, password });
        }
    };
    let fqdn = text(&vm["domain"]["fqdn"]);
    let domain = fqdn.split('.').next().unwrap_or_default();
    let is_controller = !fqdn.is_empty() && text(&vm["domain"]["role"]).ends_with("-dc");
    // A domain controller has no local accounts, and only lets administrators in
    if !is_controller {
        let windows = &vm["windows"];
        add(vm_name, local.user.clone(), local.password.clone());
        add(
            domain,
            text(&windows["autologon_user"]),
            text(&windows["autologon_password"]),
        );
        if !domain.is_empty() {
            let password = default("ad_domain_user_password");
            add(domain, default("ad_domain_user"), password);
        }
    }
    if !domain.is_empty() {
        let password = default("ad_domain_admin_password");
        add(domain, default("ad_domain_admin"), password);
    }
    if uses_keys {
        logins.push(local);
    }
    logins
}

/// ssh takes a user that starts with a dash for an option.
fn is_ssh_user(user: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    !user.is_empty() && !user.starts_with(['.', '-']) && user.chars().all(allowed)
}

/// The account a template is built with, from the file Ansible uses for it.
fn template_login(system: &str, template: &str, group_vars: &Path) -> ConnectLogin {
    static LOGIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)^lanista_template_(user|password): *["']?([^"'\s]+)"#).expect("pattern")
    });
    const DISTROS: [&str; 6] = ["rhel", "centos", "almalinux", "rocky", "kali", "debian"];
    let template = template.to_lowercase();
    let file = match system {
        "linux" => DISTROS
            .into_iter()
            .find(|d| template.contains(d))
            .unwrap_or("ubuntu"),
        other => other,
    };
    let mut login = ConnectLogin {
        user: "localuser".into(),
        password: "password".into(),
    };
    let vars = std::fs::read_to_string(group_vars.join(format!("{file}.yml"))).unwrap_or_default();
    for (_, [what, value]) in LOGIN.captures_iter(&vars).map(|c| c.extract()) {
        if what == "user" {
            login.user = value.into();
        } else {
            login.password = value.into();
        }
    }
    login
}

/// The content of an `.rdp` file.
fn rdp_file(address: &str, user: &str) -> String {
    // A line break in the name could add settings
    let user: String = user.chars().filter(|c| *c >= ' ').collect();
    [
        &format!("full address:s:{address}"),
        &format!("username:s:{user}"),
        "prompt for credentials on client:i:1",
        "authentication level:i:2",
        "redirectclipboard:i:1",
        "drivestoredirect:s:",
        "redirectprinters:i:0",
        "dynamic resolution:i:1",
        "",
    ]
    .join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Table;
    use serde_json::json;
    use std::collections::HashMap;

    const CONFIG: &str = r#"
lanista:
  - {vm_name: "{{ range_id }}-dc01", template: win2022-server-x64-standard-template, vlan: 10, ip_last_octet: 11, windows: {sysprep: true}, domain: {fqdn: corp.local, role: primary-dc}}
  - {vm_name: "{{ range_id }}-ws01", template: win11-template, vlan: 10, ip_last_octet: 21, windows: {autologon_user: bob, autologon_password: 12345}, domain: {fqdn: corp.local, role: member}}
  - {vm_name: "{{ range_id }}-web", template: debian-12-x64-server-template, vlan: 20, ip_last_octet: 5, linux: true}
  - {vm_name: "{{ range_id }}-kali", template: kali-x64-desktop-template, vlan: 99, ip_last_octet: 1, linux: {packages: [curl]}}
  - {vm_name: "{{ range_id }}-box", template: appliance, vlan: 99, ip_last_octet: 2, unmanaged: true, linux: true}
"#;

    fn machines(defaults: Value) -> HashMap<String, ConnectMachine> {
        let mut range = Range::create();
        range.set("rangeID", "R2").set("rangeNumber", 2);
        let vms = [
            ("R2-router", "10.2.10.254"),
            ("R2-dc01", "10.2.10.11"),
            ("R2-ws01", "null"),
            ("R2-web", "10.2.20.5"),
            ("R2-kali", "10.2.99.1"),
            ("R2-box", "10.2.99.2"),
            ("manual", "10.2.10.50"),
        ]
        .map(|(name, ip)| {
            let mut vm = RangeVm::create();
            vm.set("name", name)
                .set("ip", ip)
                .set("isRouter", name == "R2-router")
                .set("poweredOn", ip != "null");
            vm
        });
        let group_vars = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../lanista-server/ansible/range-management/group_vars");
        let defaults = defaults.as_object().unwrap();
        let info = info(&range, CONFIG.as_bytes(), defaults, &vms, &group_vars);
        assert_eq!(
            (info.network.as_str(), info.machines.len()),
            ("10.2.0.0/16", 6)
        );
        assert!(info.machines.is_sorted_by_key(|m| m.name.clone()));
        info.machines
            .into_iter()
            .map(|m| (m.name.clone(), m))
            .collect()
    }

    #[test]
    fn with_passwords() {
        let m = machines(
            json!({"ad_domain_user": "domainuser", "ad_domain_user_password": "pw1",
            "ad_domain_admin": "domainadmin", "ad_domain_admin_password": "pw2"}),
        );
        for (name, want) in [
            ("R2-dc01", r"corp\domainadmin:pw2"),
            (
                "R2-ws01",
                r"R2-ws01\localuser:password corp\bob:12345 corp\domainuser:pw1 corp\domainadmin:pw2",
            ),
            ("R2-web", "debian:debian"),
            ("R2-kali", "kali:kali"),
            ("R2-box", ""), // unmanaged
            ("manual", ""), // not in the config
        ] {
            let logins: Vec<_> = m[name]
                .logins
                .iter()
                .map(|l| format!("{}:{}", l.user, l.password))
                .collect();
            assert_eq!(logins.join(" "), want, "{name}");
        }
        assert_eq!(
            (m["R2-web"].ssh.as_str(), m["R2-web"].rdp_file.as_str()),
            ("debian@10.2.20.5", "")
        );
        // A VM that is off has its address from the config
        let ws = &m["R2-ws01"];
        assert_eq!((ws.ip.as_str(), ws.ssh.as_str()), ("10.2.10.21", ""));
        assert!(!ws.powered_on && m["R2-web"].powered_on);
        let start = "full address:s:10.2.10.21\r\nusername:s:R2-ws01\\localuser\r\n";
        assert!(ws.rdp_file.starts_with(start));
    }

    #[test]
    fn with_keys() {
        let m = machines(json!({"use_cert_auth": true, "cert_auth_linux_user": "ops",
            "ad_domain_admin": "domainadmin", "ad_domain_admin_password": "pw2"}));
        assert_eq!(m["R2-web"].ssh, "ops@10.2.20.5");
        assert_eq!(m["R2-web"].logins[0].password, "");
        assert_eq!(m["R2-dc01"].ssh, "localuser@10.2.10.11");
        assert!(m["R2-dc01"].rdp_file.contains(r"corp\domainadmin"));
    }

    #[test]
    fn unsafe_names() {
        for bad in ["-oProxyCommand=x", "a b", "a;b", "", "a\n"] {
            assert!(!is_ssh_user(bad), "{bad:?}");
        }
        assert!(is_ssh_user("a.b-c_1"));
        assert!(!rdp_file("10.2.1.1", "bob\r\nalternate shell:s:evil").contains("\nalternate"));
    }
}
