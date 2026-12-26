//! The network of a range on the host.
//!
//! On a cluster, ranges use the software-defined networks of Proxmox: a VNet `r7` for range 7 and `lannat` for the
//! way to the internet, with VXLAN between the nodes; see `sdn.rs`. On a single server they are the bridges
//! `vmbr1007` and `vmbr1000` in `/etc/network/interfaces`.

use crate::app::App;
use crate::files::apply_block;
use crate::programs::run;
use crate::sdn::NAT_VNET;
use anyhow::{Context, bail};
use std::fs;
use std::time::Duration;

const INTERFACES: &str = "/etc/network/interfaces";
/// The way to the internet of a single server.
const OLD_NAT: &str = "vmbr1000";

/// Makes or removes the network of a range, on a cluster or on a single server. Needs root.
pub fn manage_range_network(
    app: &App,
    range_id: &str,
    range_number: i64,
    present: bool,
) -> anyhow::Result<()> {
    if app.use_sdn() {
        crate::sdn::manage_range_vnet(app, range_id, range_number, present)
    } else {
        manage_bridge(app, range_number, present)
    }
}

fn manage_bridge(app: &App, number: i64, present: bool) -> anyhow::Result<()> {
    let name = format!("vmbr1{number:03}");
    // "USER" and not "RANGE", because existing files have it
    let marker = format!("# LANISTA MANAGED INTERFACE FOR USER {number} {{mark}}");
    let route = format!("10.{number}.0.0/16 via 192.0.2.{}", 100 + number);
    let block = format!(
        "auto {name}
iface {name} inet manual
    bridge-ports none
    bridge-stp off
    bridge-fd 0
    bridge-vlan-aware yes
    bridge-vids 2-4094
    post-up ip route add {route}
    post-down ip route del {route}"
    );
    let path = app.host_path(INTERFACES);
    let old = fs::read_to_string(&path).with_context(|| format!("failed to read {INTERFACES}"))?;
    let new = apply_block(&old, &marker, present.then_some(block.as_str()));
    // The interface can also be missing when the file is right, after an ifup that failed
    if old.trim() == new.trim() && interface_exists(app, &name) == present {
        return Ok(());
    }
    fs::write(&path, new).with_context(|| format!("failed to write changes to {INTERFACES}"))?;
    if present {
        switch_interface(app, "/usr/sbin/ifup", &name, true)
    } else {
        if let Err(e) = switch_interface(app, "/usr/sbin/ifdown", &name, false) {
            tracing::warn!("{e:#}"); // it has no VMs any more, and is gone after a reboot
        }
        Ok(())
    }
}

/// Replaces the bridges of a single server with the networks of a cluster, which exist already. `numbers` are those of
/// the ranges.
pub fn switch_to_cluster(app: &App, numbers: &[i64]) -> anyhow::Result<()> {
    let path = app.host_path(INTERFACES);
    let old = fs::read_to_string(&path).with_context(|| format!("failed to read {INTERFACES}"))?;
    // While the file still has them, so that their routes and firewall rules go too. The ranges first
    for number in numbers {
        let name = format!("vmbr1{number:03}");
        if interface_exists(app, &name) {
            switch_interface(app, "/usr/sbin/ifdown", &name, false)?;
        }
    }
    if interface_exists(app, OLD_NAT) {
        switch_interface(app, "/usr/sbin/ifdown", OLD_NAT, false)?;
    }
    let mut new = without_interface(&old, OLD_NAT);
    for number in numbers {
        let marker = format!("# LANISTA MANAGED INTERFACE FOR USER {number} {{mark}}");
        new = apply_block(&new, &marker, None);
    }
    let include = "source /etc/network/interfaces.d/*"; // where Proxmox writes the networks of the cluster
    if !new.lines().any(|line| line.trim() == include) {
        new = format!("{}\n\n{include}\n", new.trim_end());
    }
    let out = &app.config().proxmox_interface;
    let rule = format!("POSTROUTING -s '192.0.2.254/24' -o {out} -j MASQUERADE");
    let block = format!(
        "iface {NAT_VNET}
    address 192.0.2.254
    netmask 255.255.255.0
    post-up echo 1 > /proc/sys/net/ipv4/ip_forward
    post-up   iptables -t nat -A {rule}
    post-down iptables -t nat -D {rule}"
    );
    new = apply_block(&new, "# LANISTA NAT INTERFACE {mark}", Some(&block));
    if new != old {
        fs::write(path.with_extension("before-cluster"), &old)?;
        fs::write(&path, new).with_context(|| format!("failed to write {INTERFACES}"))?;
    }
    // It is up already, but without its address
    run(app
        .command("/usr/sbin/ifup")
        .args(["--force", NAT_VNET])
        .env("ADDRFAM", "inet"))
    .map_err(|e| anyhow::anyhow!("ifup {NAT_VNET}: {e}: {}", e.output.trim()))?;

    // The addresses for VMs while they are built
    let settings = app.host_path(&format!("/etc/dnsmasq.d/dnsmasq-{out}.conf"));
    if let Ok(text) = fs::read_to_string(&settings) {
        fs::write(&settings, text.replace(OLD_NAT, NAT_VNET))?;
    }
    run(app
        .command("/usr/bin/systemctl")
        .args(["restart", "dnsmasq"]))
    .context("dnsmasq")?;
    Ok(())
}

/// Removes an interface from the text of `/etc/network/interfaces`.
fn without_interface(text: &str, name: &str) -> String {
    let mut inside = false;
    let mut kept = String::new();
    for line in text.lines() {
        let words: Vec<_> = line.split_whitespace().collect();
        let indented = line.starts_with([' ', '\t']);
        inside = match words[..] {
            ["iface", n, ..] => n == name,
            _ => inside && indented,
        };
        if !inside && words != ["auto", name] {
            kept += line;
            kept.push('\n');
        }
    }
    kept
}

fn interface_exists(app: &App, name: &str) -> bool {
    app.host_path("/sys/class/net").join(name).exists()
}

const RETRY_DELAY: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });

/// Runs ifup or ifdown until the interface is there, or gone. ifupdown2 does nothing but fail while another ifup or
/// ifdown runs, which can also be one of the administrator or of Proxmox.
fn switch_interface(app: &App, program: &str, name: &str, want: bool) -> anyhow::Result<()> {
    let mut problem = String::new();
    for attempt in 0..10 {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        problem = match run(app.command(program).arg(name).env("ADDRFAM", "inet")) {
            Ok(_) => String::new(),
            Err(e) => format!("{e}: {}", e.output.trim()),
        };
        if interface_exists(app, name) == want {
            return Ok(());
        }
    }
    bail!("{program} {name} did not work: {problem}")
}

/// `/etc/network/interfaces`, with `ifup` and `ifdown` that work.
#[cfg(test)]
pub fn pretend_host(t: &crate::app::testing::TestApp) {
    let devices = t.host_path("/sys/class/net");
    fs::create_dir_all(&devices).unwrap();
    fs::create_dir_all(t.host_path("/etc/network/if-up.d")).unwrap();
    fs::write(t.host_path(INTERFACES), "auto lo\n").unwrap();
    t.program("ifup", &format!("mkdir {}/$1", devices.display()));
    t.program("ifdown", &format!("rmdir {}/$1", devices.display()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn bridges_come_and_go() {
        let t = testing::app("");
        pretend_host(&t);
        let read = || fs::read_to_string(t.host_path(INTERFACES)).unwrap();
        manage_range_network(&t, "JD", 7, true).unwrap();
        let text = read();
        assert!(
            text.starts_with(
                "auto lo\n# LANISTA MANAGED INTERFACE FOR USER 7 BEGIN\nauto vmbr1007\n"
            ),
            "{text}"
        );
        assert!(text.contains("    post-up ip route add 10.7.0.0/16 via 192.0.2.107\n"));
        assert!(interface_exists(&t, "vmbr1007"));
        // The file is right, the interface is missing
        fs::remove_dir(t.host_path("/sys/class/net/vmbr1007")).unwrap();
        manage_range_network(&t, "JD", 7, true).unwrap();
        assert!(interface_exists(&t, "vmbr1007") && read() == text);
        manage_range_network(&t, "JD", 7, false).unwrap();
        assert!(!interface_exists(&t, "vmbr1007"));
        assert_eq!(read(), "auto lo\n");
    }

    /// A second ifup while another one runs only prints an error, so it has to be repeated.
    #[test]
    fn repeats_ifup() {
        let t = testing::app("");
        pretend_host(&t);
        let (tries, devices) = (
            t.dir.path().join("tries"),
            t.host_path("/sys/class/net").display().to_string(),
        );
        let tries = tries.display();
        t.program(
            "ifup",
            &format!(
                "echo x >> {tries}\n[ $(wc -l < {tries}) -ge 3 ] || {{ echo 'Another instance is running.'; exit 89; }}\nmkdir {devices}/$1"
            ),
        );
        switch_interface(&t, "/usr/sbin/ifup", "vmbr1007", true).unwrap();
        t.program("ifup", "echo no; exit 1");
        let e = switch_interface(&t, "/usr/sbin/ifup", "vmbr1008", true).unwrap_err();
        assert_eq!(
            e.to_string(),
            "/usr/sbin/ifup vmbr1008 did not work: exit status 1: no"
        );
    }
}
