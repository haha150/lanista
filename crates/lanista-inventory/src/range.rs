//! What Lanista tells about the range: environment variables, and the VMs of the range config.

use std::net::{IpAddr, Ipv4Addr};

use serde_yaml::{Mapping, Value};

use crate::options::is_true;

/// 192.0.2.0/24, the network that connects the routers with the server.
const ROUTERS: [u8; 3] = [192, 0, 2];

/// Read once for each run, not for each VM.
#[derive(Default)]
pub struct Range {
    pub id: String,
    pub number: String,
    pub user_is_admin: bool,
    pub return_all_ranges: bool,
    pub vms: Vec<ConfigVm>,
}

/// A VM of the range config. An OS counts as chosen with `true` or with a mapping of its settings; only deploying needs those.
#[derive(Debug, Default, PartialEq)]
pub struct ConfigVm {
    pub name: String,
    pub vlan: i64,
    pub ip_last_octet: i64,
    pub force_ip: bool,
    pub windows: bool,
    pub linux: bool,
    pub macos: bool,
}

impl Range {
    pub fn from_env(env: impl Fn(&str) -> String) -> Self {
        let mut range = Self {
            id: env("LANISTA_RANGE_ID"),
            number: env("LANISTA_RANGE_NUMBER"),
            user_is_admin: is_true(&env("LANISTA_USER_IS_ADMIN")),
            return_all_ranges: is_true(&env("LANISTA_RETURN_ALL_RANGES")),
            vms: Vec::new(),
        };
        let path = env("LANISTA_RANGE_CONFIG");
        if !path.is_empty() && !range.id.is_empty() && !range.number.is_empty() {
            // Without a readable config the inventory still has everything that Proxmox knows.
            range.vms = std::fs::read(path)
                .ok()
                .and_then(|text| parse_config(&text))
                .unwrap_or_default();
        }
        range
    }

    /// Whether only the VMs of one range are wanted.
    pub fn is_filtered(&self) -> bool {
        !self.id.is_empty() && !self.return_all_ranges
    }

    /// Whether a VM can have this address in this range: one of the range, or one behind the routers (192.0.2.0/24). What
    /// a guest says about itself must not lead Ansible to a machine elsewhere.
    pub fn has_address(&self, address: Ipv4Addr) -> bool {
        let octets = address.octets();
        self.number.is_empty()
            || octets[..3] == ROUTERS
            || (octets[0] == 10 && octets[1].to_string() == self.number)
    }

    /// The entry of the range config for a VM on Proxmox.
    pub fn find_vm(&self, name: &str) -> Option<&ConfigVm> {
        if self.id.is_empty() {
            return None;
        }
        self.vms
            .iter()
            .find(|vm| fill_range_id(&vm.name, &self.id) == name)
    }

    /// The OS that the range config gives a VM.
    pub fn configured_os(&self, name: &str) -> Option<&'static str> {
        match self.find_vm(name)? {
            vm if vm.windows => Some("windows"),
            vm if vm.linux => Some("linux"),
            vm if vm.macos => Some("macos"),
            _ => None,
        }
    }

    /// Chooses the address for Ansible from those the guest reports: the one of the range config, one that WireGuard clients have
    /// (192.0.2.0/24), or the first that is not local and not Docker's (172.16.0.0/12). `force_ip` uses the configured one unseen,
    /// and so does `is_hidden`: a VM with anti-sandbox has no guest agent.
    pub fn choose_address(
        &self,
        name: &str,
        addresses: &[String],
        is_hidden: bool,
    ) -> Option<String> {
        let vm = self.find_vm(name).filter(|_| !self.number.is_empty());
        let configured =
            vm.map(|vm| format!("10.{}.{}.{}", self.number, vm.vlan, vm.ip_last_octet));

        let mut usable = Vec::new();
        for text in addresses {
            let Some(address) = ipv4(text) else {
                continue;
            };
            if Some(text) == configured.as_ref() {
                return configured;
            }
            let is_docker = address.octets()[0] == 172 && address.octets()[1] & 0xf0 == 16;
            if !address.is_loopback() && !address.is_link_local() && !is_docker {
                usable.push((text, address));
            }
        }
        let wireguard = usable
            .iter()
            .find(|(_, address)| address.octets()[..3] == ROUTERS);
        match wireguard.or(usable.first()) {
            Some((text, _)) => Some((*text).clone()),
            None => configured.filter(|_| is_hidden || vm.is_some_and(|vm| vm.force_ip)),
        }
    }
}

pub fn ipv4(text: &str) -> Option<Ipv4Addr> {
    match text.parse().ok()? {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(address) => address.to_ipv4_mapped(),
    }
}

/// Replaces `{{ range_id }}`, in any case and with any spaces.
fn fill_range_id(name: &str, range_id: &str) -> String {
    const WORD: &str = "range_id";
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}');
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(start) = rest.find("{{") {
        let inner = rest[start + 2..].trim_start_matches(is_space);
        let end = inner
            .get(..WORD.len())
            .filter(|word| word.eq_ignore_ascii_case(WORD))
            .and_then(|_| {
                inner[WORD.len()..]
                    .trim_start_matches(is_space)
                    .strip_prefix("}}")
            });
        if let Some(after) = end {
            out.push_str(&rest[..start]);
            out.push_str(range_id);
            rest = after;
        } else {
            // The second brace may begin a placeholder of its own: `{{{ range_id }}`.
            out.push_str(&rest[..=start]);
            rest = &rest[start + 1..];
        }
    }
    out + rest
}

/// The VMs of a range config, or nothing if any value has the wrong type.
fn parse_config(text: &[u8]) -> Option<Vec<ConfigVm>> {
    use serde::Deserialize as _;
    let Some(document) = serde_yaml::Deserializer::from_slice(text).next() else {
        return Some(Vec::new());
    };
    let mut config = Value::deserialize(document).ok()?;
    config.apply_merge().ok()?;
    let entries = match untagged(&config) {
        Value::Null => return Some(Vec::new()),
        Value::Mapping(config) => match config.get("lanista").map(untagged) {
            None | Some(Value::Null) => return Some(Vec::new()),
            Some(Value::Sequence(entries)) => entries,
            Some(_) => return None,
        },
        _ => return None,
    };
    entries
        .iter()
        .map(untagged)
        .filter(|entry| !entry.is_null())
        .map(config_vm)
        .collect()
}

fn config_vm(entry: &Value) -> Option<ConfigVm> {
    let entry = entry.as_mapping()?;
    Some(ConfigVm {
        name: text(entry, "vm_name")?,
        vlan: integer(entry, "vlan")?,
        ip_last_octet: integer(entry, "ip_last_octet")?,
        force_ip: boolean(entry, "force_ip")?,
        windows: chosen_os(entry, "windows")?,
        linux: chosen_os(entry, "linux")?,
        macos: boolean(entry, "macos")?,
    })
}

fn untagged(value: &Value) -> &Value {
    match value {
        Value::Tagged(tagged) => untagged(&tagged.value),
        value => value,
    }
}

fn get<'a>(entry: &'a Mapping, key: &str) -> &'a Value {
    entry.get(key).map_or(&Value::Null, untagged)
}

fn text(entry: &Mapping, key: &str) -> Option<String> {
    match get(entry, key) {
        Value::Null => Some(String::new()),
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn integer(entry: &Mapping, key: &str) -> Option<i64> {
    match get(entry, key) {
        Value::Null => Some(0),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "10.0 is 10, as in the Go program"
        )]
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|number| number as i64)),
        _ => None,
    }
}

/// Also takes the words of YAML 1.1, which Ansible uses.
fn boolean(entry: &Mapping, key: &str) -> Option<bool> {
    match get(entry, key) {
        Value::Null => Some(false),
        Value::Bool(value) => Some(*value),
        Value::String(word) => match word.as_str() {
            "y" | "Y" | "yes" | "Yes" | "YES" | "on" | "On" | "ON" => Some(true),
            "n" | "N" | "no" | "No" | "NO" | "off" | "Off" | "OFF" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn chosen_os(entry: &Mapping, key: &str) -> Option<bool> {
    match get(entry, key) {
        Value::Mapping(_) => Some(true),
        _ => boolean(entry, key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(vm: ConfigVm) -> Range {
        Range {
            id: "TEST7".into(),
            number: "7".into(),
            vms: vec![vm],
            ..Range::default()
        }
    }

    fn choose(range: &Range, name: &str, addresses: &[&str]) -> Option<String> {
        let addresses: Vec<_> = addresses.iter().map(ToString::to_string).collect();
        range.choose_address(name, &addresses, false)
    }

    #[test]
    fn first_usable_address() {
        let none = Range::default();
        let got = choose(
            &none,
            "anyvm",
            &[
                "127.0.0.1",
                "172.20.0.5",
                "169.254.1.1",
                "fe80::1",
                "10.5.10.20",
                "8.8.8.8",
            ],
        );
        assert_eq!(got.as_deref(), Some("10.5.10.20"));
        assert_eq!(
            choose(&none, "anyvm", &["not-an-ip", "010.0.0.1", "10.0.0.1"]).as_deref(),
            Some("10.0.0.1")
        );
        assert_eq!(
            choose(&none, "anyvm", &["172.32.0.1"]).as_deref(),
            Some("172.32.0.1")
        );
        assert_eq!(
            choose(&none, "anyvm", &["::ffff:10.0.0.1"]).as_deref(),
            Some("::ffff:10.0.0.1")
        );
    }

    #[test]
    fn wireguard_address_is_preferred() {
        assert_eq!(
            choose(&Range::default(), "anyvm", &["10.5.10.20", "192.0.2.7"]).as_deref(),
            Some("192.0.2.7")
        );
    }

    #[test]
    fn configured_address_wins() {
        let range = range(ConfigVm {
            name: "{{ range_id }}-web".into(),
            vlan: 10,
            ip_last_octet: 5,
            ..ConfigVm::default()
        });
        assert_eq!(
            choose(
                &range,
                "TEST7-web",
                &["172.20.0.5", "192.0.2.7", "10.7.10.5"]
            )
            .as_deref(),
            Some("10.7.10.5")
        );
    }

    #[test]
    fn force_ip_only_without_a_usable_address() {
        let vm = |force_ip| ConfigVm {
            name: "TEST7-db".into(),
            vlan: 20,
            ip_last_octet: 9,
            force_ip,
            ..ConfigVm::default()
        };
        let local = ["127.0.0.1", "172.20.0.5", "fe80::abcd"];
        assert_eq!(
            choose(&range(vm(true)), "TEST7-db", &local).as_deref(),
            Some("10.7.20.9")
        );
        assert_eq!(
            choose(&range(vm(true)), "TEST7-db", &["10.1.1.1"]).as_deref(),
            Some("10.1.1.1")
        );
        assert_eq!(choose(&range(vm(false)), "TEST7-db", &local), None);
        let hidden = range(vm(false)).choose_address("TEST7-db", &[], true);
        assert_eq!(hidden.as_deref(), Some("10.7.20.9"));
    }

    #[test]
    fn addresses_of_a_range() {
        let range = range(ConfigVm::default());
        let has = |text: &str| range.has_address(ipv4(text).unwrap());
        assert!(has("10.7.1.2") && has("192.0.2.107") && has("::ffff:10.7.1.2"));
        assert!(!has("10.70.1.2") && !has("10.8.1.2") && !has("8.8.8.8") && !has("192.0.3.1"));
        assert!(Range::default().has_address(ipv4("8.8.8.8").unwrap()));
    }

    #[test]
    fn range_id_in_any_case() {
        for (name, want) in [
            ("{{RANGE_ID}}-web", "R1-web"),
            ("{{ range_id }}-{{\trange_id}}", "R1-R1"),
            ("{{{ range_id }}}", "{R1}"),
            ("{{ range_id }-web", "{{ range_id }-web"),
            ("{{ range_ids }}", "{{ range_ids }}"),
            ("{{ é", "{{ é"),
            ("plain", "plain"),
        ] {
            assert_eq!(fill_range_id(name, "R1"), want);
        }
    }

    #[test]
    fn configured_os() {
        let named = |name: &str| ConfigVm {
            name: format!("{{{{ range_id }}}}-{name}"),
            ..ConfigVm::default()
        };
        let range = Range {
            id: "R1".into(),
            vms: vec![
                ConfigVm {
                    windows: true,
                    ..named("win")
                },
                ConfigVm {
                    linux: true,
                    ..named("lin")
                },
                ConfigVm {
                    macos: true,
                    ..named("mac")
                },
                named("none"),
            ],
            ..Range::default()
        };
        assert_eq!(range.configured_os("R1-win"), Some("windows"));
        assert_eq!(range.configured_os("R1-lin"), Some("linux"));
        assert_eq!(range.configured_os("R1-mac"), Some("macos"));
        assert_eq!(range.configured_os("R1-none"), None);
        assert_eq!(range.configured_os("R1-missing"), None);
        assert_eq!(Range::default().configured_os("anything"), None);
    }

    const CONFIG: &str = r#"lanista:
  - vm_name: "{{ range_id }}-web"
    vlan: 10
    ip_last_octet: 5
    linux:
      packages:
        - curl
  - vm_name: "{{ range_id }}-dc"
    vlan: 10
    ip_last_octet: 6
    windows:
      sysprep: false
    force_ip: true
  - vm_name: "{{ range_id }}-mac"
    vlan: 20
    ip_last_octet: 7
    macos: true
"#;

    fn from_env(variables: &[(&str, &str)]) -> Range {
        Range::from_env(|name| {
            variables
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
                .unwrap_or_default()
        })
    }

    #[test]
    fn environment_without_config() {
        let range = from_env(&[
            ("LANISTA_RANGE_ID", "R1"),
            ("LANISTA_RANGE_NUMBER", "11"),
            ("LANISTA_USER_IS_ADMIN", "true"),
        ]);
        assert_eq!((range.id.as_str(), range.number.as_str()), ("R1", "11"));
        assert!(range.user_is_admin && !range.return_all_ranges && range.vms.is_empty());
    }

    #[test]
    fn environment_with_config() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(&file, CONFIG).unwrap();
        let path = file.path().to_str().unwrap();
        let range = from_env(&[
            ("LANISTA_RANGE_ID", "R2"),
            ("LANISTA_RANGE_NUMBER", "22"),
            ("LANISTA_RANGE_CONFIG", path),
        ]);
        assert_eq!(range.vms.len(), 3);
        assert!(range.vms[0].linux && range.vms[0].vlan == 10 && range.vms[0].ip_last_octet == 5);
        assert!(range.vms[1].windows && range.vms[1].force_ip);
        assert!(range.vms[2].macos);
        assert!(range.find_vm("R2-dc").unwrap().windows);
        assert!(range.find_vm("does-not-exist").is_none());

        let range = from_env(&[
            ("LANISTA_RANGE_NUMBER", "1"),
            ("LANISTA_RANGE_CONFIG", path),
        ]);
        assert!(range.vms.is_empty(), "the config needs a range ID");
    }

    #[test]
    fn config_types() {
        let one = |line: &str| {
            parse_config(format!("lanista:\n  - vm_name: a\n    {line}\n").as_bytes())
                .map(|mut vms| vms.remove(0))
        };
        assert!(one("windows: yes").unwrap().windows);
        assert!(!one("windows: false").unwrap().windows);
        assert!(!one("windows:").unwrap().windows);
        assert!(one("linux: {}").unwrap().linux);
        assert_eq!(one("vlan: 10.0").unwrap().vlan, 10);
        for wrong in [
            "vlan: x",
            "vlan: '10'",
            "windows: []",
            "linux: 1",
            "macos: {}",
            "force_ip: maybe",
        ] {
            assert_eq!(one(wrong), None, "{wrong}");
        }
        assert_eq!(parse_config(b""), Some(vec![]));
        assert_eq!(parse_config(b"other: 1"), Some(vec![]));
        assert_eq!(parse_config(b"lanista:\n  -\n"), Some(vec![]));
        assert_eq!(parse_config(b"[1]"), None);
        assert_eq!(parse_config(b"a: b: c"), None);
        let merged =
            parse_config(b"x: &x {vlan: 5}\nlanista:\n  - <<: *x\n    vm_name: 12\n").unwrap();
        assert_eq!((merged[0].name.as_str(), merged[0].vlan), ("12", 5));
    }
}
