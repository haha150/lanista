//! Making, reading and writing config.yml.

use std::fmt::Write as _;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use lanista_core::crypto::random_string;
use lanista_core::{Config, web_proxy};
use serde::Deserialize;
use serde_yaml::{Mapping, Value};

use crate::logging::log;
use crate::process::{must_run, run};
use crate::{INSTALL_PATH, file};

/// Reads a config.yml. The environment does not count: that of a person who starts an update is not that of the services.
pub fn load(path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Error opening config: {}", path.display()))?;
    Config::parse(&text, |_| None)
        .with_context(|| format!("Error decoding config: {}", path.display()))
}

/// The folder of the database.
pub fn data_dir(config: &Config) -> PathBuf {
    match config.data_directory.as_str() {
        "" => Path::new(INSTALL_PATH).join("db"),
        dir => dir.into(),
    }
}

/// The settings of the network that this server is in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Network {
    interface: String,
    address: Ipv4Addr,
    netmask: Ipv4Addr,
    gateway: String,
}

/// The first interface with an IPv4 address that is not a loopback one.
fn find_network() -> Result<Option<Network>> {
    let mut names = Vec::new();
    let mut addresses = Vec::new();
    for item in nix::ifaddrs::getifaddrs()? {
        // An address can have a label like eth0:1, which is not the name of an interface
        let name = item
            .interface_name
            .split(':')
            .next()
            .unwrap_or_default()
            .to_owned();
        if !names.contains(&name) {
            names.push(name.clone());
        }
        let ip = |address: Option<nix::sys::socket::SockaddrStorage>| {
            Some(address?.as_sockaddr_in()?.ip())
        };
        if let (Some(address), Some(netmask)) = (ip(item.address), ip(item.netmask))
            && !address.is_loopback()
        {
            addresses.push((name, address, netmask));
        }
    }
    addresses.sort_by_key(|(name, ..)| names.iter().position(|other| other == name));
    let Some((interface, address, netmask)) = addresses.into_iter().next() else {
        return Ok(None);
    };
    let gateway = must_run("ip route show | grep default | grep -Po '(?<=via )[^ ]*'")?
        .trim_matches('\n')
        .to_owned();
    Ok(Some(Network {
        interface,
        address,
        netmask,
        gateway,
    }))
}

/// The name of this node: the host name on Proxmox, else the given one or `lanista`.
fn node_name(given: Option<&str>) -> Result<String> {
    if !file::is_file(Path::new("/usr/bin/pveversion")) {
        let name = given.unwrap_or("lanista");
        check_node_name(name)?;
        return Ok(name.to_owned());
    }
    if given.is_some() {
        bail!(
            "Cannot specify a node name when running on Proxmox. Remove the node name from the command line."
        );
    }
    let name = nix::unistd::gethostname()?.to_string_lossy().into_owned();
    // The output of pvesh depends on the language, and what the install script exports does not get here
    let interfaces = run(&format!(
        "LANGUAGE=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANG=en_US.UTF-8 LC_CTYPE=en_US.UTF-8 \
         pvesh get /nodes/{name}/network --output-format json"
    ));
    if has_nat_interface(&interfaces) {
        bail!(
            "The 'vmbr1000' interface was found on this server already. Specify a nonexistent vmbr value for \
             'lanista_nat_interface' in /opt/lanista/config.yml"
        );
    }
    Ok(name)
}

/// What a host name may be. Only numbers would be read as an IP address.
fn check_node_name(name: &str) -> Result<()> {
    let letters = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !letters
        || name.is_empty()
        || name.len() > 63
        || name.starts_with('-')
        || name.ends_with('-')
    {
        bail!("{name:?} can't be a node name: use letters, digits and dashes");
    }
    if name.chars().all(|c| c.is_ascii_digit()) {
        bail!(
            "{name} can't be a node name: it needs a letter, or it would be read as an IP address"
        );
    }
    Ok(())
}

fn has_nat_interface(json: &str) -> bool {
    #[derive(Deserialize)]
    struct Interface {
        #[serde(default)]
        iface: String,
    }
    match serde_json::from_str::<Vec<Interface>>(json.trim()) {
        Ok(interfaces) => interfaces
            .iter()
            .any(|interface| interface.iface.eq_ignore_ascii_case("vmbr1000")),
        Err(err) => {
            log!("Error unmarshaling JSON while getting networks: {err}");
            false
        }
    }
}

/// A configuration for this server. Without a network, its settings are empty.
pub fn generate(given_name: Option<&str>, in_cluster: bool) -> Result<Config> {
    let name = node_name(given_name)?;
    Ok(fill(find_network()?, name, in_cluster))
}

/// So that the services, which do not have the environment of this terminal, use its proxy too.
fn proxy_of_the_terminal() -> String {
    web_proxy::from_environment(|name| std::env::var(name).ok()).unwrap_or_default()
}

fn fill(network: Option<Network>, node: String, in_cluster: bool) -> Config {
    let mut config = Config {
        proxmox_node: node,
        lanista_nat_interface: if in_cluster { "lannat" } else { "vmbr1000" }.into(),
        data_directory: format!("{INSTALL_PATH}/db"),
        database_encryption_key: random_string(32),
        cluster_mode: Some(in_cluster),
        http_proxy: proxy_of_the_terminal(),
        ..Config::default()
    };
    if let Some(network) = network {
        config.proxmox_interface = network.interface;
        config.proxmox_local_ip = network.address.to_string();
        config.proxmox_public_ip = network.address.to_string();
        config.proxmox_gateway = network.gateway;
        config.proxmox_netmask = network.netmask.to_string();
    }
    config
}

/// Adds the network settings that a config.yml from an administrator does not have. They depend on whether this is a
/// cluster, so there is no fixed default.
pub fn complete(path: &Path, in_cluster: bool) -> Result<()> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let mut new = with_network(&text, in_cluster);
    let proxy = proxy_of_the_terminal();
    if !proxy.is_empty() && !new.lines().any(|line| line.starts_with("http_proxy:")) {
        new += &format!("http_proxy: {proxy}\n");
    }
    if new != text {
        // In place: the file keeps its owner and mode
        std::fs::write(path, new).with_context(|| path.display().to_string())?;
    }
    Ok(())
}

fn with_network(text: &str, in_cluster: bool) -> String {
    let nat = if in_cluster { "lannat" } else { "vmbr1000" };
    let mut new = text.to_owned();
    for (name, value) in [
        ("lanista_nat_interface", nat),
        ("cluster_mode", if in_cluster { "true" } else { "false" }),
    ] {
        if !text
            .lines()
            .any(|line| line.starts_with(&format!("{name}:")))
        {
            if !new.ends_with('\n') {
                new.push('\n');
            }
            new += &format!("{name}: {value}\n");
        }
    }
    new
}

/// Writes the configuration for an installation without questions, with some explanations.
pub fn generate_file(path: &Path, given_name: Option<&str>, in_cluster: bool) -> Result<()> {
    let config = generate(given_name, in_cluster)?;
    if config.proxmox_interface.is_empty() {
        bail!(
            "This server has no network interface with an IPv4 address, so there is no config to generate."
        );
    }
    file::write(path, template(&config), 0o600)
}

fn template(config: &Config) -> String {
    let mut text = format!(
        "---
proxmox_node: {}
proxmox_interface: {}
proxmox_local_ip: {}
proxmox_public_ip: {}
proxmox_gateway: {}
proxmox_netmask: {}
proxmox_vm_storage_pool: local
proxmox_vm_storage_format: qcow2
proxmox_iso_storage_pool: local
lanista_nat_interface: {}
prevent_user_ansible_add: false
sso_require_existing_user: true
create_default_range: true
expose_admin_port: false
# register_default_source: false  # Set true to add the community template source on startup
# sync_sources_on_startup: true    # Set false to skip re-syncing registered sources on each startup
# default_roles: [geerlingguy.ntp]  # More Ansible roles to install for everyone
port: {}
admin_port: {}
data_directory: {}
database_encryption_key: {}
wireguard_port: {}
max_log_history: {}
",
        config.proxmox_node,
        config.proxmox_interface,
        config.proxmox_local_ip,
        config.proxmox_public_ip,
        config.proxmox_gateway,
        config.proxmox_netmask,
        config.lanista_nat_interface,
        config.port,
        config.admin_port,
        config.data_directory,
        config.database_encryption_key,
        config.wireguard_port,
        config.max_log_history,
    );
    if config.cluster_mode == Some(true) {
        let (zone, base) = (&config.sdn_zone, config.vxlan_tag_base);
        let _ = write!(
            text,
            "cluster_mode: true\nsdn_zone: {zone}\nvxlan_tag_base: {base}\n"
        );
    }
    if !config.http_proxy.is_empty() {
        let _ = writeln!(text, "http_proxy: {}", config.http_proxy);
    }
    text.push_str(
        "register_default_source: false
sync_sources_on_startup: true
check_for_updates: true # asks GitHub once a day for the newest version number, and Docker Hub when there is a Git server
",
    );
    text
}

/// Writes every setting, after the questions of the installer.
pub fn save(config: &Config, path: &Path) -> Result<()> {
    file::write(path, serde_yaml::to_string(&settings(config)?)?, 0o600)
}

fn settings(config: &Config) -> Result<Mapping> {
    // Every field is named here, so a new setting that is forgotten does not compile
    let Config {
        proxmox_node,
        proxmox_interface,
        proxmox_invalid_cert,
        proxmox_url,
        proxmox_hostname,
        proxmox_local_ip,
        proxmox_public_ip,
        proxmox_gateway,
        proxmox_netmask,
        proxmox_vm_storage_pool,
        proxmox_vm_storage_format,
        proxmox_iso_storage_pool,
        lanista_nat_interface,
        prevent_user_ansible_add,
        sso_require_existing_user,
        sso_providers,
        create_default_range,
        license_key,
        expose_admin_port,
        check_router_addresses,
        register_default_source,
        sync_sources_on_startup,
        default_roles,
        router_dns_servers,
        check_for_updates,
        http_proxy,
        no_proxy,
        backup_directory,
        backup_keep,
        disk_warning_percent,
        port,
        admin_port,
        git_port,
        reserved_range_numbers,
        data_directory,
        database_encryption_key,
        wireguard_port,
        max_log_history,
        inactivity_shutdown_timeout,
        inbound_wireguard_portforward,
        cluster_mode,
        sdn_zone,
        vxlan_tag_base,
        default_quota_ram,
        default_quota_cpu,
        default_quota_vms,
        default_quota_ranges,
    } = config;
    let inactivity_shutdown_timeout = match inactivity_shutdown_timeout {
        time if time.subsec_nanos() == 0 => format!("{}s", time.as_secs()),
        time => format!("{}ns", time.as_nanos()),
    };
    let mut settings = Mapping::new();
    macro_rules! add {
        ($($name:ident)*) => {
            $(settings.insert(stringify!($name).into(), Value::from($name.clone()));)*
        };
    }
    add!(proxmox_node proxmox_interface proxmox_invalid_cert proxmox_url proxmox_hostname proxmox_local_ip
        proxmox_public_ip proxmox_gateway proxmox_netmask proxmox_vm_storage_pool proxmox_vm_storage_format
        proxmox_iso_storage_pool lanista_nat_interface prevent_user_ansible_add sso_require_existing_user
        create_default_range license_key expose_admin_port check_router_addresses register_default_source sync_sources_on_startup
        default_roles router_dns_servers check_for_updates http_proxy no_proxy backup_directory backup_keep disk_warning_percent port admin_port git_port reserved_range_numbers data_directory
        database_encryption_key wireguard_port max_log_history inactivity_shutdown_timeout
        inbound_wireguard_portforward);
    if !sso_providers.is_empty() {
        settings.insert("sso_providers".into(), serde_yaml::to_value(sso_providers)?);
    }
    if let Some(cluster_mode) = cluster_mode {
        add!(cluster_mode); // not set means: look it up
    }
    add!(sdn_zone vxlan_tag_base default_quota_ram default_quota_cpu default_quota_vms default_quota_ranges);
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn adds_the_network() {
        let own = "proxmox_node: a\n# cluster_mode: x\nlanista_nat_interface: mine";
        assert_eq!(
            with_network(own, true),
            format!("{own}\ncluster_mode: true\n")
        );
        assert_eq!(
            with_network("a: 1\n", false),
            "a: 1\nlanista_nat_interface: vmbr1000\ncluster_mode: false\n"
        );
    }

    #[test]
    fn provisioning_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        for (content, sso, range) in [
            ("proxmox_node: test\n", true, true),
            ("sso_require_existing_user: false\n", false, true),
            ("create_default_range: false\n", true, false),
            (
                "sso_require_existing_user: false\ncreate_default_range: false\n",
                false,
                false,
            ),
        ] {
            std::fs::write(&path, content).unwrap();
            let config = load(&path).unwrap();
            assert_eq!(
                (
                    config.sso_require_existing_user,
                    config.create_default_range
                ),
                (sso, range),
                "{content}"
            );
            // Writing an older config again keeps the defaults and the choices
            save(&config, &path).unwrap();
            assert_eq!(load(&path).unwrap(), config, "{content}");
        }
    }

    fn network() -> Network {
        Network {
            interface: "ens18".into(),
            address: Ipv4Addr::new(192, 0, 2, 5),
            netmask: Ipv4Addr::new(255, 255, 255, 0),
            gateway: "192.0.2.1".into(),
        }
    }

    #[test]
    fn save_preserves_sso_providers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let config = Config::parse(
            "sso_providers:\n  - name: github\n    clientId: demo\n    clientSecret: example\n  - name: oidc\n    pkce: false\n    extra: {issuers: [https://issuer.example]}\n",
            |_| None,
        )
        .unwrap();
        save(&config, &path).unwrap();
        assert_eq!(load(&path).unwrap().sso_providers, config.sso_providers);
    }

    #[test]
    fn save_keeps_everything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let mut config = fill(Some(network()), "1e5".into(), true);
        config.proxmox_hostname = "true".into(); // texts that look like something else
        config.default_roles = vec!["a.b".into()];
        config.reserved_range_numbers = vec![5, 6];
        for time in [Duration::from_secs(5400), Duration::from_millis(1500)] {
            config.inactivity_shutdown_timeout = time;
            save(&config, &path).unwrap();
            assert_eq!(load(&path).unwrap(), config);
        }
    }

    #[test]
    fn generated_file() {
        for in_cluster in [false, true] {
            let config = fill(Some(network()), "lab1".into(), in_cluster);
            let mut read = Config::parse(&template(&config), |_| None).unwrap();
            assert_eq!(read.proxmox_hostname, "lab1");
            read.proxmox_hostname.clear();
            read.cluster_mode = read.cluster_mode.or(Some(false));
            assert_eq!(read, config);
            assert_eq!(
                read.lanista_nat_interface,
                if in_cluster { "lannat" } else { "vmbr1000" }
            );
            assert_eq!(read.database_encryption_key.len(), 32);
        }
    }

    #[test]
    fn node_names() {
        for good in ["lanista", "lab1", "1a", "PVE-2"] {
            check_node_name(good).unwrap();
        }
        for bad in [
            "",
            "123",
            "a b",
            "a.b",
            "-a",
            "a-",
            "a\nport: 1",
            &"a".repeat(64),
        ] {
            assert!(check_node_name(bad).is_err(), "{bad}");
        }
        assert!(has_nat_interface(
            r#"[{"iface":"eno1","type":"eth"},{"iface":"vmbr1000"}]"#
        ));
        assert!(!has_nat_interface(r#"[{"iface":"vmbr0"}]"#) && !has_nat_interface("400 bad"));
    }
}
