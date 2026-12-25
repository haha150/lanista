//! `check_router_addresses: true` in config.yml: the host checks which addresses the routers of ranges use.
//!
//! All routers are in one network, 192.0.2.0/24 on the NAT bridge, and the owner of a range is root on its router. The
//! rules are on the host, at the port of the bridge that a VM is connected to, so nothing inside the VM changes them.
//! They are in a table of their own, `bridge lanista_addresses` of nftables.

use crate::app::App;
use crate::models::{Range, Table};
use anyhow::{Context, ensure};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use std::{fs, io};

const TABLE: &str = "lanista_addresses";
/// What dnsmasq gives to new routers and to template builds, see dnsmasq.conf of the installer.
const POOL: &str = "192.0.2.50-192.0.2.100";

/// What a VM may use, decided by its Proxmox pool: users cannot move a VM to another one.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// The addresses of the range with this number.
    Range(i64),
    /// Users can start templates, and template builds run here: an address of dnsmasq.
    Template,
    /// Made by an admin, such as Guacamole.
    Free,
}

/// A network card on the NAT bridge.
struct Port {
    /// The names of its interface: with the Proxmox firewall it is another one.
    names: [String; 2],
    mac: String,
    kind: Kind,
}

#[derive(Default)]
struct Applied(Mutex<Option<String>>);

/// Only the root service owns the host firewall.
pub fn register_job(app: &Arc<App>) {
    if !app.is_root {
        return;
    }
    if let Err(e) = apply(app) {
        tracing::error!("Address check of routers: {e:#}");
    }
    let for_job = app.clone();
    app.scheduler
        .register("lanista-address-check", Duration::from_secs(5), move || {
            apply(&for_job).context("Address check of routers")
        });
}

fn apply(app: &App) -> anyhow::Result<()> {
    let state = app.state::<Applied>();
    let mut applied = state.0.lock();
    // In a cluster the network is another one, and VMs run on other nodes
    let on = app.config().check_router_addresses && !app.use_sdn();
    let wanted = if on { rules(app)? } else { String::new() };
    let same = applied.as_ref() == Some(&wanted);
    if same && !on {
        return Ok(());
    }
    let exists = app
        .command("/usr/sbin/nft")
        .args(["list", "table", "bridge", TABLE])
        .output()
        .is_ok_and(|output| output.status.success());
    // It is gone when somebody has emptied the firewall
    if !(same && exists) && (on || exists) {
        // One transaction: there is no moment without rules
        let text = format!("table bridge {TABLE}\ndelete table bridge {TABLE}\n{wanted}");
        load(app, &text)?;
        if on != applied.as_ref().is_some_and(|text| !text.is_empty()) {
            let state = if on { "on" } else { "off" };
            tracing::info!("Address check of routers is {state}");
        }
    }
    *applied = Some(wanted);
    Ok(())
}

fn load(app: &App, text: &str) -> anyhow::Result<()> {
    let mut child = app
        .command("/usr/sbin/nft")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("nft (package nftables)")?;
    let sent = child
        .stdin
        .take()
        .context("no stdin")?
        .write_all(text.as_bytes());
    let output = child.wait_with_output()?;
    let error = String::from_utf8_lossy(&output.stderr);
    ensure!(output.status.success(), "nft: {}", error.trim());
    Ok(sent?)
}

fn rules(app: &App) -> anyhow::Result<String> {
    let bridge = app.config().lanista_nat_interface.clone();
    let numbers: BTreeMap<String, i64> = Range::all(&app.db)?
        .iter()
        .map(|range| (range.range_id().to_owned(), range.range_number()))
        .collect();
    let users = fs::read_to_string(app.host_path("/etc/pve/user.cfg")).context("user.cfg")?;
    let pools = pools(&users);
    let mut ports = Vec::new();
    for (directory, prefix) in [("qemu-server", "tap"), ("lxc", "veth")] {
        let directory = app.host_path("/etc/pve").join(directory);
        for (id, config) in guests(&directory)? {
            let kind = match pools.get(&id).map(String::as_str) {
                None | Some("ADMIN") => Kind::Free,
                Some(pool) => numbers.get(pool).map_or(
                    if pool == "SHARED" {
                        Kind::Template
                    } else {
                        Kind::Free
                    },
                    |number| Kind::Range(*number),
                ),
            };
            ports.extend(cards(&config, &bridge).map(|(n, mac)| Port {
                names: [format!("{prefix}{id}i{n}"), format!("fwpr{id}p{n}")],
                mac,
                kind,
            }));
        }
    }
    let leases = match fs::read_to_string(app.host_path("/var/lib/misc/dnsmasq.leases")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        leases => leases.context("dnsmasq.leases")?,
    };
    Ok(table(&bridge, &ports, &leases))
}

/// The pool of each VM, from the Proxmox file: `pool:NAME:comment:100,101:storages:`
fn pools(users: &str) -> BTreeMap<u32, String> {
    let mut pools = BTreeMap::new();
    for line in users.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if let ["pool", name, _, ids, ..] = fields[..] {
            for id in ids.split(',').filter_map(|id| id.parse().ok()) {
                pools.insert(id, name.to_owned());
            }
        }
    }
    pools
}

/// The VMs or containers of this host with their configs.
fn guests(directory: &Path) -> anyhow::Result<Vec<(u32, String)>> {
    let mut guests = Vec::new();
    let entries = match fs::read_dir(directory) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(guests),
        entries => entries.with_context(|| directory.display().to_string())?,
    };
    for entry in entries {
        let path = entry?.path();
        let id = path.file_stem().and_then(|id| id.to_str()?.parse().ok());
        let (Some(id), Some("conf")) = (id, path.extension().and_then(|e| e.to_str())) else {
            continue;
        };
        match fs::read_to_string(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {} // deleted just now
            config => guests.push((id, config.with_context(|| path.display().to_string())?)),
        }
    }
    guests.sort_by_key(|(id, _)| *id);
    Ok(guests)
}

/// The network cards on this bridge: number and MAC address. VM: `net0: virtio=MAC,bridge=vmbr1000,tag=1`,
/// container: `net0: name=eth0,bridge=vmbr1000,hwaddr=MAC`. What follows a `[` belongs to a snapshot.
fn cards<'a>(config: &'a str, bridge: &'a str) -> impl Iterator<Item = (u32, String)> + 'a {
    config
        .lines()
        .take_while(|line| !line.starts_with('['))
        .filter_map(move |line| {
            let (name, values) = line.split_once(": ")?;
            let number = name.strip_prefix("net")?.parse().ok()?;
            let values = || values.split(',').filter_map(|value| value.split_once('='));
            let on_bridge = values().any(|value| value == ("bridge", bridge));
            let mac = values().map(|(_, value)| value).find(|v| is_mac(v))?;
            on_bridge.then(|| (number, mac.to_lowercase()))
        })
}

fn is_mac(text: &str) -> bool {
    let mut parts = text.split(':');
    text.len() == 17 && parts.all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The table for `nft -f`. A card that is on the bridge but not known yet gets nothing through until the next run.
fn table(bridge: &str, ports: &[Port], leases: &str) -> String {
    // `expiry MAC IP name client`
    let leases: Vec<(String, &str)> = leases
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().skip(1);
            let (mac, address) = (words.next()?, words.next()?);
            let valid = is_mac(mac) && address.parse::<std::net::Ipv4Addr>().is_ok();
            valid.then(|| (mac.to_lowercase(), address))
        })
        .collect();
    let mut text = format!("table bridge {TABLE} {{\n");
    let mut verdicts = String::new();
    for port in ports {
        let own = match port.kind {
            Kind::Free => None,
            Kind::Range(n) => Some(format!("192.0.2.{}, 10.{n}.0.0/16, ", 100 + n)),
            Kind::Template => Some(String::new()),
        };
        let chain = &port.names[0];
        let verdict = own
            .as_ref()
            .map_or("accept".into(), |_| format!("jump {chain}"));
        for name in &port.names {
            let _ = writeln!(verdicts, "    iifname \"{name}\" {verdict}");
        }
        let Some(own) = own else { continue };
        let mac = &port.mac;
        let _ = writeln!(text, "  chain {chain} {{\n    ether saddr != {mac} drop");
        let _ = writeln!(text, "    arp saddr ether != {mac} drop");
        // No other machine's address, and no answers to its questions for one
        let others: Vec<&str> = leases.iter().filter(|l| l.0 != *mac).map(|l| l.1).collect();
        if !others.is_empty() {
            let others = others.join(", ");
            let _ = writeln!(text, "    ip saddr {{ {others} }} drop");
            let _ = writeln!(text, "    arp saddr ip {{ {others} }} drop");
        }
        text.push_str("    udp sport 67 drop\n");
        for what in ["ip saddr", "arp saddr ip"] {
            let _ = writeln!(text, "    {what} {{ {own}{POOL}, 0.0.0.0 }} accept");
        }
        text.push_str("    drop\n  }\n");
    }
    let _ = writeln!(
        text,
        "  chain prerouting {{
    type filter hook prerouting priority filter; policy accept;
    meta ibrname != \"{bridge}\" accept
{verdicts}    iifname \"tap*\" drop
    iifname \"fwpr*\" drop
    iifname \"veth*\" drop
  }}
}}"
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};

    fn host(config: &str) -> TestApp {
        let t = testing::root_app(config);
        t.range("JD", 2);
        for (path, content) in [
            (
                "/etc/pve/user.cfg",
                "user:root@pam:1:0::::::\npool:ADMIN:a:101:::\npool:JD:b:115,116:::\npool:SHARED::100:::\n",
            ),
            (
                "/etc/pve/qemu-server/100.conf",
                "name: t\nnet0: virtio=9A:27:77:FA:59:F9,bridge=vmbr1000\n",
            ),
            (
                "/etc/pve/qemu-server/101.conf",
                "net0: virtio=BC:24:11:1E:C7:30,bridge=vmbr1000,tag=1\n",
            ),
            (
                "/etc/pve/qemu-server/115.conf",
                "#net9: virtio=AA:AA:AA:AA:AA:AA,bridge=vmbr1000\nnet0: virtio=BC:24:11:00:00:15,bridge=vmbr1000,tag=1\nnet1: virtio=BC:24:11:00:00:16,bridge=vmbr1002,tag=10\n\n[snap]\nnet3: virtio=BC:24:11:00:00:17,bridge=vmbr1000\n",
            ),
            (
                "/etc/pve/qemu-server/116.conf",
                "net0: virtio=BC:24:11:00:00:18,bridge=vmbr1002,tag=10\n",
            ),
            (
                "/etc/pve/lxc/120.conf",
                "net0: name=eth0,bridge=vmbr1000,hwaddr=BC:24:11:00:00:20,type=veth\n",
            ),
            (
                "/var/lib/misc/dnsmasq.leases",
                "1798 bc:24:11:00:00:15 192.0.2.60 r *\n1798 9a:27:77:fa:59:f9 192.0.2.61 t *\nbad\n",
            ),
        ] {
            let path = t.host_path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        // Keeps the rules like the kernel does
        t.program(
            "nft",
            r#"d="${0%/*}"; case "$1" in list) [ -e "$d/rules" ];; -f) cat > "$d/new"; echo load >> "$d/calls"
grep -q "^  chain" "$d/new" && mv "$d/new" "$d/rules" || rm -f "$d/rules";; esac"#,
        );
        t
    }

    #[test]
    fn each_machine_gets_its_own_rules() {
        let t = host("check_router_addresses: true");
        let text = rules(&t).unwrap();
        let chain = |name: &str| {
            let start = text.find(&format!("chain {name} {{")).unwrap();
            text[start..].split("  }\n").next().unwrap().to_owned()
        };
        let router = chain("tap115i0");
        assert!(router.contains("ether saddr != bc:24:11:00:00:15 drop"));
        assert!(router.contains("ip saddr { 192.0.2.61 } drop"));
        assert!(!router.contains("192.0.2.60"));
        assert!(router.contains(
            "ip saddr { 192.0.2.102, 10.2.0.0/16, 192.0.2.50-192.0.2.100, 0.0.0.0 } accept"
        ));
        assert!(
            chain("tap100i0").contains("    ip saddr { 192.0.2.50-192.0.2.100, 0.0.0.0 } accept")
        );
        assert!(
            text.contains("iifname \"tap101i0\" accept")
                && text.contains("iifname \"veth120i0\" accept")
        );
        assert!(text.contains("iifname \"fwpr115p0\" jump tap115i0"));
        assert!(
            !text.contains("tap115i1") && !text.contains("tap115i3") && !text.contains("tap116")
        );
        assert!(text.contains("meta ibrname != \"vmbr1000\" accept"));
    }

    #[test]
    fn on_and_off() {
        let t = host("check_router_addresses: true");
        let calls =
            || fs::read_to_string(t.path("programs/calls")).map_or(0, |c| c.lines().count());
        let loaded = || t.path("programs/rules").exists();
        apply(&t).unwrap();
        apply(&t).unwrap();
        assert!(loaded() && calls() == 1);
        // Somebody empties the firewall
        fs::remove_file(t.path("programs/rules")).unwrap();
        apply(&t).unwrap();
        assert!(loaded() && calls() == 2);
        // A new VM
        fs::remove_file(t.host_path("/etc/pve/lxc/120.conf")).unwrap();
        apply(&t).unwrap();
        assert_eq!(calls(), 3);
        // A file that cannot be read leaves the rules as they are
        fs::remove_file(t.host_path("/etc/pve/user.cfg")).unwrap();
        assert!(apply(&t).is_err() && loaded());

        let t = host("");
        apply(&t).unwrap();
        assert!(!t.path("programs/calls").exists());
        fs::write(t.path("programs/rules"), "from the last run").unwrap();
        *t.state::<Applied>().0.lock() = None;
        apply(&t).unwrap();
        assert!(!t.path("programs/rules").exists());
    }
}
