//! Checks of the computer before anything happens.

use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

use crate::logging::log;
use crate::process::{command, is_installed, run, stdout_of};
use crate::{INSTALL_PATH, file, user};

pub fn root() -> Result<()> {
    if !user::is_root() {
        bail!("Lanista must be run as root.");
    }
    Ok(())
}

/// Only Debian 12 and 13.
pub fn debian() -> Result<()> {
    let Ok(release) = fs::read_to_string("/etc/os-release") else {
        bail!(
            "Could not read /etc/os-release to check for Debian 12 or 13. Lanista only supports Debian 12 or 13."
        );
    };
    if ![
        "Debian GNU/Linux 12 (bookworm)",
        "Debian GNU/Linux 13 (trixie)",
    ]
    .iter()
    .any(|name| release.contains(name))
    {
        bail!(
            "/etc/os-release did not indicate this is Debian 12 or 13. Lanista only supports Debian 12 or 13."
        );
    }
    Ok(())
}

/// The processor must be able to run VMs.
pub fn virtualization() -> Result<()> {
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    if !info.contains("vmx") && !info.contains("svm") {
        bail!(
            "This machine is not capable of virtualization.
Lanista requires a host with vmx or svm enabled on the CPU.
This is usually a bare metal machine or a nested VM with virtualization support enabled.
For Proxmox, see: https://pve.proxmox.com/wiki/Nested_Virtualization"
        );
    }
    Ok(())
}

/// Whether Proxmox 8 or 9 was here before Lanista.
pub fn existing_proxmox() -> Result<bool> {
    if !file::is_file(Path::new("/usr/bin/pveversion"))
        || file::is_file(&Path::new(INSTALL_PATH).join("install/.installed-on-debian"))
    {
        return Ok(false);
    }
    supported_proxmox(&run("pveversion"))
}

fn supported_proxmox(version: &str) -> Result<bool> {
    if version.contains("pve-manager/7") {
        bail!(
            "This is a Proxmox host but not proxmox 8 or 9.
Upgrade to Proxmox 8 or 9 before using Lanista.
See: https://pve.proxmox.com/wiki/Upgrade_from_7_to_8
"
        );
    }
    if !["pve-manager/8", "pve-manager/9"]
        .iter()
        .any(|supported| version.contains(supported))
    {
        bail!(
            "This is a Proxmox host and is not a supported version. Only Proxmox 8 or 9 are supported by Lanista."
        );
    }
    Ok(true)
}

/// Whether this Proxmox has more than one node.
pub fn in_cluster() -> bool {
    if !is_installed("pvesh") {
        return false;
    }
    // Not the folders in /etc/pve/nodes: nodes that were removed or got another name leave theirs behind
    let status =
        stdout_of(command("pvesh").args(["get", "/cluster/status", "--output-format=json"]))
            .and_then(|json| count_nodes(&json));
    match status {
        Ok(nodes) => nodes > 1,
        Err(err) => {
            log!("Could not ask Proxmox about the cluster: {err:#}");
            false
        }
    }
}

fn count_nodes(json: &str) -> Result<usize> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json)?;
    Ok(entries.iter().filter(|e| e["type"] == "node").count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nodes() {
        let one = r#"[{"type":"node","name":"pve","online":1}]"#;
        assert_eq!(count_nodes(one).unwrap(), 1);
        let two = r#"[{"type":"cluster","name":"c","nodes":2},{"type":"node","name":"a"},{"type":"node","name":"b"}]"#;
        assert_eq!(count_nodes(two).unwrap(), 2);
        assert!(count_nodes("400 bad").is_err());
    }

    #[test]
    fn proxmox_versions() {
        assert!(
            supported_proxmox("pve-manager/8.4.1/2a5fa54a8503f96d (running kernel: 6.8.12-9-pve)")
                .unwrap()
        );
        assert!(supported_proxmox("pve-manager/9.1.4/5ac30304265fbd8e").unwrap());
        for old in [
            "pve-manager/7.4-3/9002ab8a",
            "pve-manager/10.0",
            "bash: pveversion: command not found",
        ] {
            assert!(supported_proxmox(old).is_err(), "{old}");
        }
    }
}
