//! `/opt/lanista/config.yml`. Every setting can also come from an environment variable with its name in capitals.

use anyhow::{Context, bail};
use serde_yaml::{Mapping, Value};
use std::path::Path;
use std::time::Duration;

/// Reads a setting the way people write it: `8080` and `"8080"` are the same number, `yes` is not a boolean.
trait Setting: Sized {
    fn read(value: &Value) -> Option<Self>;
}

impl Setting for String {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Null => Some(String::new()),
            Value::String(s) => Some(s.clone()),
            Value::Bool(b) => Some(if *b { "1" } else { "0" }.into()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }
}

impl Setting for bool {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Null => Some(false),
            Value::Bool(b) => Some(*b),
            Value::Number(n) => Some(n.as_i64() != Some(0)),
            Value::String(s) => match s.as_str() {
                "1" | "t" | "T" | "true" | "TRUE" | "True" => Some(true),
                "" | "0" | "f" | "F" | "false" | "FALSE" | "False" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Setting for i64 {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Null => Some(0),
            Value::Bool(b) => Some((*b).into()),
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Value::String(s) if s.is_empty() => Some(0),
            Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }
}

impl Setting for Duration {
    /// `4h`, `1h30m`; a plain number is nanoseconds, as in Go.
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::String(s) => parse_duration(s),
            other => i64::read(other)
                .and_then(|n| u64::try_from(n).ok())
                .map(Duration::from_nanos),
        }
    }
}

impl<T: Setting> Setting for Vec<T> {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Null => Some(Vec::new()),
            Value::Sequence(items) => items.iter().map(T::read).collect(),
            Value::String(s) => s
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| T::read(&Value::String(s.into())))
                .collect(),
            one => T::read(one).map(|v| vec![v]),
        }
    }
}

impl<T: Setting> Setting for Option<T> {
    fn read(value: &Value) -> Option<Self> {
        if value.is_null() {
            Some(None)
        } else {
            T::read(value).map(Some)
        }
    }
}

/// A service people can sign in with. Which fields a known service needs is in `lanista_api::sso`.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct SsoProvider {
    /// `google`, `microsoft`, `github`, `gitlab`, or `oidc` (`oidc2`, `oidc3`) for all others.
    pub name: String,
    #[serde(alias = "clientId")]
    pub client_id: String,
    #[serde(alias = "clientSecret")]
    pub client_secret: String,
    #[serde(alias = "authURL")]
    pub auth_url: String,
    #[serde(alias = "tokenURL")]
    pub token_url: String,
    #[serde(alias = "userInfoURL")]
    pub user_info_url: String,
    #[serde(alias = "displayName")]
    pub display_name: String,
    pub pkce: Option<bool>,
    /// `issuers` for OIDC, `idTokenEmailClaim` for Microsoft.
    pub extra: Option<serde_json::Map<String, serde_json::Value>>,
}

impl Setting for SsoProvider {
    fn read(value: &Value) -> Option<Self> {
        value
            .is_mapping()
            .then(|| serde_yaml::from_value(value.clone()).ok())?
    }
}

/// Reads a time span as Go writes it: `300ms`, `1.5h`, `2h45m`. `None` when it is wrong or negative.
pub fn parse_duration(text: &str) -> Option<Duration> {
    if text == "0" || text.is_empty() {
        return Some(Duration::ZERO);
    }
    let mut rest = text.strip_prefix('+').unwrap_or(text);
    let mut seconds = 0.0;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let number: f64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let unit = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        seconds += number
            * match &rest[..unit] {
                "ns" => 1e-9,
                "us" | "µs" => 1e-6,
                "ms" => 1e-3,
                "s" => 1.0,
                "m" => 60.0,
                "h" => 3600.0,
                _ => return None,
            };
        rest = &rest[unit..];
    }
    Duration::try_from_secs_f64(seconds).ok()
}

macro_rules! config {
    ($($(#[$doc:meta])* $name:ident: $type:ty = $default:expr,)*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Config { $($(#[$doc])* pub $name: $type,)* }

        impl Default for Config {
            fn default() -> Self {
                Self { $($name: $default,)* }
            }
        }

        impl Config {
            fn read(settings: &Mapping, env: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
                let mut config = Self::default();
                $(
                    let name = stringify!($name);
                    let from_env = env(&name.to_uppercase()).filter(|v| !v.is_empty()).map(Value::String);
                    if let Some(value) = from_env.as_ref().or_else(|| settings.get(name)) {
                        config.$name = <$type as Setting>::read(value)
                            .with_context(|| format!("{name} has a wrong value"))?;
                    }
                )*
                Ok(config)
            }
        }
    };
}

config! {
    proxmox_node: String = String::new(),
    proxmox_interface: String = String::new(),
    proxmox_invalid_cert: bool = true,
    proxmox_url: String = "https://127.0.0.1:8006".into(),
    /// The node name, when it is not set.
    proxmox_hostname: String = String::new(),
    proxmox_local_ip: String = String::new(),
    proxmox_public_ip: String = "127.0.0.1".into(),
    proxmox_gateway: String = String::new(),
    proxmox_netmask: String = String::new(),
    proxmox_vm_storage_pool: String = "local".into(),
    proxmox_vm_storage_format: String = "qcow2".into(),
    proxmox_iso_storage_pool: String = "local".into(),
    lanista_nat_interface: String = "vmbr1000".into(),
    prevent_user_ansible_add: bool = false,
    sso_require_existing_user: bool = true,
    /// Sign-in services.
    sso_providers: Vec<SsoProvider> = Vec::new(),
    create_default_range: bool = true,
    /// Not used: Lanista has no license system.
    license_key: String = String::new(),
    expose_admin_port: bool = false,
    /// The host drops what the router of a range sends with an address of another machine.
    check_router_addresses: bool = false,
    register_default_source: bool = false,
    sync_sources_on_startup: bool = true,
    default_roles: Vec<String> = Vec::new(),
    /// For the playbooks: what the routers ask for names outside of their range.
    router_dns_servers: Vec<String> = Vec::new(),
    check_for_updates: bool = true,
    /// The web proxy to the internet: `http://proxy.example.com:3128`. Empty: a direct way.
    http_proxy: String = String::new(),
    /// Names and addresses that are reached without it, besides Lanista's own.
    no_proxy: Vec<String> = Vec::new(),
    /// Where the daily backups go. Empty: none.
    backup_directory: String = String::new(),
    /// How many of them stay.
    backup_keep: i64 = 7,
    /// Admins get an alert when a disk is this full. 0: never.
    disk_warning_percent: i64 = 90,
    port: i64 = DEFAULT_PORT,
    admin_port: i64 = DEFAULT_ADMIN_PORT,
    /// Where people reach the optional Git server.
    git_port: i64 = DEFAULT_GIT_PORT,
    reserved_range_numbers: Vec<i64> = Vec::new(),
    data_directory: String = "/opt/lanista/db".into(),
    database_encryption_key: String = "hZD6RwYxrcQ7CS4lRxjdKI7thWp3jg48".into(),
    wireguard_port: i64 = 51820,
    /// How many log history entries to keep per range and user.
    max_log_history: i64 = 100,
    /// Zero: never shut down.
    inactivity_shutdown_timeout: Duration = Duration::ZERO,
    /// Forward UDP 51000 + range number on the host to each range router.
    inbound_wireguard_portforward: bool = false,
    /// Not set: ask Proxmox how many nodes there are.
    cluster_mode: Option<bool> = None,
    sdn_zone: String = "lanista".into(),
    /// Added to the range number to get the VXLAN tag.
    vxlan_tag_base: i64 = 0,
    // Quotas for users without their own or a group's; 0 is unlimited
    default_quota_ram: i64 = 0,
    default_quota_cpu: i64 = 0,
    default_quota_vms: i64 = 0,
    default_quota_ranges: i64 = 0,
}

pub const DEFAULT_PORT: i64 = 8080;
pub const DEFAULT_ADMIN_PORT: i64 = 8081;
pub const DEFAULT_GIT_PORT: i64 = 8082;

impl Config {
    /// Reads and checks the file, with the environment variables of this process.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Self::parse(&text, |name| std::env::var(name).ok())
            .with_context(|| path.display().to_string())
    }

    /// Reads and checks the text of a config.yml. `env` returns environment variables.
    pub fn parse(text: &str, env: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let settings = match serde_yaml::from_str(text)? {
            Value::Mapping(m) => m,
            Value::Null => Mapping::new(),
            _ => bail!("the file must contain `name: value` lines"),
        };
        // The names may be written in any case
        let settings = settings
            .into_iter()
            .map(|(k, v)| {
                (
                    k.as_str()
                        .map_or(k.clone(), |s| Value::String(s.to_lowercase())),
                    v,
                )
            })
            .collect();
        let mut config = Self::read(&settings, env)?;
        if config.proxmox_hostname.is_empty() {
            config.proxmox_hostname = config.proxmox_node.clone();
        }
        if config.database_encryption_key.len() != 32 {
            bail!("Database encryption key must be 32 characters long");
        }
        config.check_ports()?;
        if !config.http_proxy.is_empty() {
            crate::web_proxy::check(&config.http_proxy)?;
        }
        Ok(config)
    }

    /// Fills in ports that are not set and checks them.
    pub fn check_ports(&mut self) -> anyhow::Result<()> {
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        if self.admin_port == 0 {
            self.admin_port = DEFAULT_ADMIN_PORT;
        }
        if self.git_port == 0 {
            self.git_port = DEFAULT_GIT_PORT;
        }
        for (name, port) in [
            ("port", self.port),
            ("admin_port", self.admin_port),
            ("git_port", self.git_port),
        ] {
            if !(1..=65535).contains(&port) {
                bail!("{name} must be between 1 and 65535, got {port}");
            }
        }
        if self.port == self.admin_port {
            bail!(
                "port and admin_port must differ (got {} for both)",
                self.port
            );
        }
        if [self.port, self.admin_port].contains(&self.git_port) {
            bail!("git_port must differ from port and admin_port");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write() {
        let text = "proxmox_node: pve\nport: \"9000\"\nExpose_Admin_Port: true\nreserved_range_numbers: [5, 6]\n\
                    default_roles:\n  - a.b\ninactivity_shutdown_timeout: 1h30m\nsomething_else: 1\n";
        let c = Config::parse(text, |n| (n == "WIREGUARD_PORT").then(|| "5000".into())).unwrap();
        assert_eq!((c.port, c.admin_port, c.wireguard_port), (9000, 8081, 5000));
        assert_eq!(c.proxmox_hostname, "pve");
        assert_eq!(c.reserved_range_numbers, [5, 6]);
        assert_eq!(c.inactivity_shutdown_timeout, Duration::from_secs(5400));
        assert!(c.expose_admin_port && c.create_default_range && c.cluster_mode.is_none());
    }

    #[test]
    fn sign_in_services() {
        let text = "sso_providers:\n  - name: github\n    client_id: a\n    client_secret: b\n";
        let c = Config::parse(text, |_| None).unwrap();
        assert_eq!(c.sso_providers[0].client_secret, "b");
        assert!(Config::parse("sso_providers: github", |_| None).is_err());
    }

    #[test]
    fn refuses_mistakes() {
        for bad in [
            "port: 8081",
            "port: 70000",
            "port: x",
            "database_encryption_key: short",
            "- a",
            "port: [1",
        ] {
            assert!(Config::parse(bad, |_| None).is_err(), "{bad}");
        }
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("1.5h"), Some(Duration::from_secs(5400)));
        assert_eq!(parse_duration("300ms"), Some(Duration::from_millis(300)));
        for bad in ["5", "h", "-1h", "1x"] {
            assert_eq!(parse_duration(bad), None, "{bad}");
        }
    }
}
