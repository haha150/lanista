//! Software-defined networks of Proxmox clusters. See `network.rs` for how ranges use them.

use crate::app::App;
use crate::cluster::{self, Member};
use crate::files::apply_block_to_file;
use crate::models::Range;
use crate::programs::run;
use anyhow::{Context, bail, ensure};
use lanista_core::Proxmox;
use lanista_core::proxmox::{Node, PveError, Vm};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;

/// The network that connects the ranges with the internet, and its VXLAN tag: the highest there is.
pub(crate) const NAT_VNET: &str = "lannat";
const NAT_TAG: i64 = 16_777_215;

/// The zone the networks of ranges are in.
pub(crate) fn zone(app: &App) -> String {
    let zone = app.config().sdn_zone.clone();
    if zone.is_empty() {
        "lanista".into()
    } else {
        zone
    }
}

fn root(app: &App) -> anyhow::Result<Proxmox> {
    app.root_proxmox().context("failed to get proxmox client")
}

pub fn is_cluster(app: &App) -> anyhow::Result<bool> {
    if let Some(yes) = app.config().cluster_mode {
        return Ok(yes);
    }
    let nodes = root(app)?.resources("node");
    Ok(nodes.context("failed to get cluster resources")?.len() > 1)
}

/// The node with the most free resources.
pub fn select_optimal_node(app: &App) -> anyhow::Result<String> {
    let (proxmox, config) = (root(app)?, app.config());
    let mut nodes = proxmox.nodes().context("failed to get nodes")?;
    match cluster::nodes_with_storage(&proxmox, &config.proxmox_vm_storage_pool)? {
        // Only the node with the templates has their disks
        None => return Ok(config.proxmox_node.clone()),
        Some(usable) => nodes.retain(|n| usable.contains(&n.node)),
    }
    ensure!(!nodes.is_empty(), "no nodes found in cluster");
    Ok(best_node(&nodes)
        .context("no suitable node found")?
        .node
        .clone())
}

fn best_node(nodes: &[Node]) -> Option<&Node> {
    if let [one] = nodes {
        return Some(one);
    }
    // How busy a node is. Memory counts more, because VMs need more of it
    let load = |n: &Node| {
        let memory = if n.maxmem > 0 {
            n.mem as f64 / n.maxmem as f64
        } else {
            0.0
        };
        memory * 0.8 + n.cpu * 0.2
    };
    let online = nodes.iter().filter(|n| n.status == "online");
    online.min_by(|a, b| load(a).total_cmp(&load(b)))
}

/// Puts changes into effect.
pub(crate) fn apply(proxmox: &Proxmox) -> anyhow::Result<()> {
    proxmox.sdn_apply().map_err(|e| {
        let what = match e {
            PveError::Task { .. } | PveError::Timeout => "SDN apply task failed",
            _ => "failed to apply SDN changes",
        };
        anyhow::Error::from(e).context(what)
    })
}

/// Makes or removes the network of a range.
pub(crate) fn manage_range_vnet(
    app: &App,
    range_id: &str,
    range_number: i64,
    present: bool,
) -> anyhow::Result<()> {
    let (proxmox, name) = (root(app)?, format!("r{range_number}"));
    if present {
        if proxmox.sdn_vnet_exists(&name).unwrap_or(false) {
            return Ok(());
        }
        // The tag must be different for every range. The base is for clusters that have other networks too
        let tag = app.config().vxlan_tag_base + range_number;
        proxmox
            .create_sdn_vnet(&name, &zone(app), tag, true)
            .with_context(|| format!("failed to create VNet {name}"))?;
    } else {
        match proxmox.delete_sdn_vnet(&name) {
            Err(e) if e.is_not_found() => return Ok(()),
            deleted => deleted.with_context(|| format!("failed to delete VNet {name}"))?,
        }
    }
    apply(&proxmox)?;
    if let Err(e) = change_route(app, range_number, present) {
        tracing::warn!("The route of range {range_id}: {e:#}");
    }
    Ok(())
}

/// The way from the host to the VMs of a range goes through its router.
pub(crate) fn change_route(app: &App, number: i64, present: bool) -> anyhow::Result<()> {
    let path = app.host_path("/etc/network/if-up.d/sdn-routes");
    if !path.is_file() {
        // Without the first line it is an "exec format error"
        fs::write(&path, "#!/bin/sh\n")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    let (network, router) = (
        format!("10.{number}.0.0/16"),
        format!("192.0.2.{}", 100 + number),
    );
    let block = format!(
        "
if [ \"$IFACE\" = \"r{number}\" ]; then
\tip route replace {network} via {router} dev {NAT_VNET}
fi
\t"
    );
    let marker = format!("# LANISTA MANAGED BLOCK FOR RANGE {number} {{mark}}");
    apply_block_to_file(&path, &marker, present.then_some(block.as_str()))
        .context("failed to apply block in file")?;
    if present {
        let arguments = [
            "route", "replace", &network, "via", &router, "dev", NAT_VNET,
        ];
        run(app.command("/usr/sbin/ip").args(arguments)).context("failed to add route")?;
    }
    Ok(())
}

/// Makes the network that connects the ranges with the internet, on clusters.
pub fn setup_nat_vnet(app: &App) -> anyhow::Result<()> {
    if !app.use_sdn() {
        return Ok(());
    }
    let (proxmox, zone) = (root(app)?, zone(app));
    if proxmox.sdn_vnet_exists(NAT_VNET).unwrap_or(false) {
        return Ok(());
    }
    proxmox
        .create_sdn_vnet(NAT_VNET, &zone, NAT_TAG, true)
        .context("failed to create NAT VNet")?;
    apply(&proxmox)?;
    allow_nat_vnet(&proxmox, &zone)
}

/// The network zone of Lanista, compared with the nodes. Its `peers` are the addresses it connects.
#[derive(Debug, PartialEq)]
pub(crate) enum ZoneState {
    Fine,
    Missing,
    WrongType,
    /// It has the addresses of nodes, but not of the right ones.
    Outdated,
    /// It has other addresses, for example of a network only for VMs, and this many are missing.
    Foreign(usize),
}

impl ZoneState {
    pub fn problem(&self, zone: &str) -> Option<String> {
        Some(match self {
            Self::Fine => return None,
            Self::Missing => format!("The zone '{zone}' does not exist"),
            Self::WrongType => format!("The zone '{zone}' exists, but is not of the type VXLAN"),
            Self::Outdated => format!("The zone '{zone}' does not have the addresses of all nodes"),
            Self::Foreign(n) => {
                format!(
                    "The zone '{zone}' uses other addresses than the cluster, and {n} are missing"
                )
            }
        })
    }
}

fn addresses(nodes: &[Member]) -> BTreeSet<&str> {
    nodes
        .iter()
        .map(|n| n.ip.as_str())
        .filter(|ip| !ip.is_empty())
        .collect()
}

pub(crate) fn zone_state(
    proxmox: &Proxmox,
    name: &str,
    nodes: &[Member],
) -> anyhow::Result<ZoneState> {
    let zones = proxmox.sdn_zones().context("failed to list SDN zones")?;
    let Some(zone) = zones.iter().find(|z| z.zone == name) else {
        return Ok(ZoneState::Missing);
    };
    if zone.r#type != "vxlan" {
        return Ok(ZoneState::WrongType);
    }
    let separators = [',', ';', ' '];
    let peers: BTreeSet<_> = zone
        .peers
        .split(separators)
        .filter(|p| !p.is_empty())
        .collect();
    let ours = addresses(nodes);
    Ok(if peers == ours {
        ZoneState::Fine
    } else if peers.is_empty() || !peers.is_disjoint(&ours) {
        ZoneState::Outdated
    } else {
        match nodes.len().saturating_sub(peers.len()) {
            0 => ZoneState::Fine,
            missing => ZoneState::Foreign(missing),
        }
    })
}

/// Makes the zone, or gives it the addresses of the nodes. Returns what it did; `apply` puts it into effect.
pub(crate) fn update_zone(
    app: &App,
    proxmox: &Proxmox,
    nodes: &[Member],
) -> anyhow::Result<Option<String>> {
    let name = zone(app);
    let peers = addresses(nodes).into_iter().collect::<Vec<_>>().join(",");
    let state = zone_state(proxmox, &name, nodes)?;
    if matches!(state, ZoneState::Missing | ZoneState::Outdated) {
        ensure!(
            addresses(nodes).len() == nodes.len(),
            "Proxmox does not know the addresses of all nodes"
        );
    }
    match state {
        ZoneState::Fine => Ok(None),
        ZoneState::Missing => {
            proxmox
                .create_vxlan_zone(&name, &peers)
                .with_context(|| format!("failed to create the zone '{name}'"))?;
            Ok(Some(format!("Made the network zone '{name}' for {peers}")))
        }
        ZoneState::Outdated => {
            proxmox
                .set_zone_peers(&name, &peers)
                .with_context(|| format!("failed to change the zone '{name}'"))?;
            Ok(Some(format!(
                "The network zone '{name}' now connects {peers}"
            )))
        }
        ZoneState::WrongType | ZoneState::Foreign(_) => {
            bail!("{}", state.problem(&name).unwrap_or_default())
        }
    }
}

/// The nodes that do not have the networks as they should be: a node that was off when they changed does not notice
/// it later. `apply` helps.
pub(crate) fn outdated_nodes(app: &App, proxmox: &Proxmox) -> anyhow::Result<Vec<String>> {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Network {
        status: String,
    }
    let zone = zone(app);
    let mut outdated = Vec::new();
    for node in proxmox
        .nodes()?
        .into_iter()
        .filter(|n| n.status == "online")
    {
        let path = format!("/nodes/{}/sdn/zones/{zone}/content", node.node);
        let networks: Vec<Network> = proxmox
            .get(&path)
            .with_context(|| format!("cannot read the networks of {}", node.node))?;
        if networks.iter().any(|n| n.status != "available") {
            outdated.push(node.node);
        }
    }
    outdated.sort();
    Ok(outdated)
}

/// Before a deployment.
pub fn refresh_networks(app: &App) {
    let refresh = || {
        let proxmox = root(app)?;
        let nodes = outdated_nodes(app, &proxmox)?;
        if nodes.is_empty() {
            return Ok(());
        }
        tracing::info!("Updating the networks of {}", nodes.join(", "));
        apply(&proxmox)
    };
    if app.use_sdn()
        && let Err(e) = refresh()
    {
        tracing::warn!("Networks of the cluster: {e:#}"); // the deployment says it when one is missing
    }
}

/// Makes the networks that are missing. Returns their names; `apply` puts them into effect.
pub(crate) fn create_networks(
    app: &App,
    proxmox: &Proxmox,
    numbers: &[i64],
) -> anyhow::Result<Vec<String>> {
    let zone = zone(app);
    let existing = proxmox.sdn_vnets().context("failed to list the networks")?;
    let base = app.config().vxlan_tag_base;
    let wanted = numbers
        .iter()
        .map(|n| (format!("r{n}"), base + n))
        .chain([(NAT_VNET.to_owned(), NAT_TAG)]);
    let mut new = Vec::new();
    for (name, tag) in wanted {
        if existing.iter().any(|v| v.vnet == name) {
            continue;
        }
        proxmox
            .create_sdn_vnet(&name, &zone, tag, true)
            .with_context(|| format!("failed to create the network {name}"))?;
        if name == NAT_VNET {
            allow_nat_vnet(proxmox, &zone)?;
        }
        new.push(name);
    }
    Ok(new)
}

fn allow_nat_vnet(proxmox: &Proxmox, zone: &str) -> anyhow::Result<()> {
    let path = format!("/sdn/zones/{zone}/{NAT_VNET}");
    proxmox
        .update_acl(&path, "PVESDNUser", ("groups", "lanista_users"), false)
        .context("unable to set permissions for group")
}

/// Connects the VMs and templates that use the bridges of a single server to the new networks. Returns how many, and
/// the names of those that are on.
pub(crate) fn move_vms(
    proxmox: &Proxmox,
    ranges: &[Range],
) -> anyhow::Result<(usize, Vec<String>)> {
    let (mut moved, mut on, mut failed) = (0, Vec::new(), Vec::new());
    for member in proxmox
        .resources("vm")?
        .iter()
        .filter(|m| m.r#type == "qemu")
    {
        let range = ranges.iter().find(|r| r.range_id() == member.pool);
        let number = range.map_or(0, |r| r.range_number());
        let result = proxmox.vm(&member.node, member.vmid).and_then(|vm| {
            let changes = new_interfaces(&vm, number);
            if changes.is_empty() {
                return Ok(());
            }
            vm.configure(changes.into())?;
            moved += 1;
            if vm.is_running() {
                on.push(member.name.clone());
            }
            Ok(())
        });
        if let Err(e) = result {
            failed.push(format!("{} ({}): {e}", member.name, member.vmid));
        }
    }
    ensure!(failed.is_empty(), "cannot move {}", failed.join(", "));
    Ok((moved, on))
}

/// The network interfaces of a VM that use an old bridge, with the new one.
fn new_interfaces(vm: &Vm, number: i64) -> serde_json::Map<String, serde_json::Value> {
    let is_interface = |name: &str| {
        name.strip_prefix("net")
            .is_some_and(|n| n.parse::<u8>().is_ok())
    };
    let (range_bridge, range_vnet) = (
        format!("bridge=vmbr{}", 1000 + number),
        format!("bridge=r{number}"),
    );
    let nat_vnet = format!("bridge={NAT_VNET}");
    let mut changes = serde_json::Map::new();
    for name in vm.config.keys().filter(|n| is_interface(n)) {
        let old = vm.setting(name);
        let options = old.split(',').map(|option| match option {
            "bridge=vmbr1000" => &nat_vnet,
            o if o == range_bridge => &range_vnet,
            o => o,
        });
        let new = options.collect::<Vec<_>>().join(",");
        if new != old {
            changes.insert(name.clone(), new.into());
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend;
    use serde_json::json;

    const UPID: &str = "UPID:pve:0000:0000:0000:reloadnetworkall::root@pam:";

    #[test]
    fn chooses_the_node() {
        let node = |name: &str, status: &str, cpu, mem| Node {
            node: name.into(),
            status: status.into(),
            cpu,
            mem,
            maxmem: 100,
            ..Default::default()
        };
        let mut nodes = vec![
            node("a", "online", 0.0, 60),
            node("b", "online", 0.9, 30),
            node("c", "offline", 0.0, 0),
        ];
        assert_eq!(best_node(&nodes).unwrap().node, "b");
        nodes.drain(..2);
        assert_eq!(best_node(&nodes).unwrap().node, "c");
        nodes.push(node("d", "offline", 0.0, 0));
        assert!(best_node(&nodes).is_none());
    }

    #[test]
    fn a_range_gets_a_network() {
        let pve = pretend::start(|what, _| match what {
            "GET /cluster/sdn/vnets/r7" => Err("sdn vnet 'r7' does not exist".into()),
            "DELETE /cluster/sdn/vnets/r8" => Err("sdn vnet 'r8' does not exist".into()),
            "PUT /cluster/sdn/" => Ok(UPID.into()),
            _ => Ok(json!(null)),
        });
        let t = pve.app("vxlan_tag_base: 100\n");
        crate::network::pretend_host(&t);
        t.program(
            "ip",
            &format!("echo \"$@\" >> {}/log", t.dir.path().display()),
        );
        t.set_use_sdn(true);
        let manage = |n, present| crate::network::manage_range_network(&t, "JD", n, present);
        manage(7, true).unwrap();
        manage(7, false).unwrap();
        manage(8, false).unwrap();
        let changes = pve.changes();
        assert!(changes[0].contains(r#""tag":107"#) && changes[0].contains(r#""zone":"lanista""#));
        assert_eq!(changes[1], "PUT /cluster/sdn/");
        assert_eq!(changes[2], "DELETE /cluster/sdn/vnets/r7");
        assert_eq!(changes.len(), 5);
        let log = fs::read_to_string(t.dir.path().join("log")).unwrap();
        assert_eq!(
            log,
            "route replace 10.7.0.0/16 via 192.0.2.107 dev lannat\n"
        );
        let routes = fs::read_to_string(t.host_path("/etc/network/if-up.d/sdn-routes")).unwrap();
        assert_eq!(routes, "#!/bin/sh\n");
    }
}
