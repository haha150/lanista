//! Lanista on a Proxmox cluster: what the nodes do, what is missing, and the setup. The networks are in `sdn.rs`.

use crate::app::App;
use crate::dto::{
    ClusterCheckItem, ClusterNode, ClusterResponse, ClusterVm, GetClusterCheckResponse,
};
use crate::http::{Answer, ApiError, Ctx, fail, failed, json, ok};
use crate::models::{Range, Table};
use crate::programs::run;
use crate::range_config::{self, RangeConfig, insert_range_id};
use crate::{network, proxmox, sdn};
use anyhow::Context;
use http::StatusCode;
use lanista_core::Proxmox;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;

/// A node as `/cluster/status` has it: with its address.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Member {
    r#type: String,
    pub name: String,
    pub ip: String,
    online: i64,
}

pub fn members(proxmox: &Proxmox) -> anyhow::Result<Vec<Member>> {
    let all: Vec<Member> = proxmox
        .get("/cluster/status")
        .context("cannot ask Proxmox about the cluster")?;
    let mut nodes: Vec<_> = all.into_iter().filter(|m| m.r#type == "node").collect();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(nodes)
}

/// The nodes that are off or cannot be reached. Proxmox still lists their VMs, some without a name.
pub fn offline_nodes(proxmox: &Proxmox) -> HashSet<String> {
    let nodes = proxmox.nodes().unwrap_or_default();
    let offline = nodes.into_iter().filter(|n| n.status == "offline");
    offline.map(|n| n.node).collect()
}

/// The nodes that can have disks in a storage pool. `None`: it is not shared, so every node has its own.
pub fn nodes_with_storage(proxmox: &Proxmox, pool: &str) -> anyhow::Result<Option<Vec<String>>> {
    let all = proxmox.resources("storage")?;
    let found: Vec<_> = all.into_iter().filter(|s| s.storage == pool).collect();
    if !found.iter().any(|s| s.shared) {
        return Ok(None);
    }
    let available = found.into_iter().filter(|s| s.status == "available");
    Ok(Some(available.map(|s| s.node).collect()))
}

/// Why nobody can work with the VMs of a range now: some are on a node that is off. A deployment would also make them
/// a second time, because Proxmox does not know their names then.
pub fn check_vms_reachable(ctx: &Ctx, range: &Range) -> Result<(), ApiError> {
    if !ctx.app.use_sdn() {
        return Ok(());
    }
    let proxmox = proxmox::client_for_user(ctx)?;
    let offline = offline_nodes(&proxmox);
    if offline.is_empty() {
        return Ok(());
    }
    let vms = proxmox::read_vms_for_pool(&proxmox, range.range_id())?;
    let names = known_names(&ctx.app, range);
    let mut affected: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for vm in vms.iter().filter(|vm| offline.contains(&vm.node)) {
        let name = names.get(&vm.vmid).cloned();
        let name = name.unwrap_or_else(|| format!("VM {}", vm.vmid));
        affected.entry(&vm.node).or_default().push(name);
    }
    if affected.is_empty() {
        return Ok(());
    }
    let parts: Vec<_> = affected
        .iter()
        .map(|(node, vms)| format!("{} on {node}", vms.join(", ")))
        .collect();
    let message = format!(
        "Some VMs of this range are on a node that is off or cannot be reached: {}. Turn the node on and try again",
        parts.join("; ")
    );
    Err(fail(StatusCode::CONFLICT, message))
}

/// The names of the VMs of a range at the last look, by VM ID.
pub fn known_names(app: &App, range: &Range) -> BTreeMap<i64, String> {
    let vms = crate::access::vms_for_range(app, range).unwrap_or_default();
    vms.iter()
        .map(|vm| (vm.proxmox_id(), vm.name().to_owned()))
        .collect()
}

/// Whether the nodes that the config of a range asks for can take new VMs now.
pub fn check_targets(ctx: &Ctx, range: &Range) -> Result<(), ApiError> {
    let app = &ctx.app;
    let Ok(config) = RangeConfig::of(app, range.range_id()) else {
        return Ok(()); // the deployment says what is wrong
    };
    if !app.use_sdn() {
        return Ok(());
    }
    let existing: HashSet<String> = known_names(app, range).into_values().collect();
    let mut wanted: Vec<(String, &str)> = config
        .lanista
        .iter()
        .map(|vm| {
            (
                insert_range_id(&vm.vm_name, range.range_id()),
                vm.target_node.as_str(),
            )
        })
        .collect();
    if let Some(router) = &config.router {
        let name = range_config::router_vm_name(app, range).unwrap_or_default();
        wanted.push((name, &router.target_node));
    }
    let default = config.defaults.target_node.as_str();
    let targets: BTreeSet<&str> = wanted
        .iter()
        .filter(|(name, _)| !existing.contains(name))
        .map(|(_, node)| if node.is_empty() { default } else { node })
        .filter(|node| !node.is_empty())
        .collect();
    if targets.is_empty() {
        return Ok(());
    }
    let (proxmox, settings) = (app.root_proxmox()?, app.config());
    let conflict = |message| Err(fail(StatusCode::CONFLICT, message));
    let offline = offline_nodes(&proxmox);
    if let Some(node) = targets.iter().find(|n| offline.contains(**n)) {
        return conflict(format!(
            "The config wants VMs on {node}, which is off or cannot be reached. Turn it on, or change target_node"
        ));
    }
    let pool = &settings.proxmox_vm_storage_pool;
    let home = &settings.proxmox_node;
    let usable = nodes_with_storage(&proxmox, pool)?.unwrap_or_else(|| vec![home.clone()]);
    if let Some(node) = targets.iter().find(|n| !usable.iter().any(|u| u == **n)) {
        return conflict(format!(
            "The config wants VMs on {node}, but the storage '{pool}' is not there or not shared. See `lanista cluster check`"
        ));
    }
    Ok(())
}

/// The nodes, and the VMs that the caller may see.
pub fn get_cluster(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let root = app
        .root_proxmox()
        .map_err(failed("Failed to get Proxmox client"))?;
    let mut nodes = root.nodes().map_err(failed("Failed to get the nodes"))?;
    nodes.sort_by(|a, b| a.node.cmp(&b.node));
    let offline: HashSet<_> = nodes
        .iter()
        .filter(|n| n.status != "online")
        .map(|n| n.node.clone())
        .collect();
    let all = root
        .resources("vm")
        .map_err(failed("Failed to get the VMs"))?;
    let count = |node: &str| {
        let vms = all.iter().filter(|vm| vm.node == node && !vm.template);
        i64::try_from(vms.count()).unwrap_or_default()
    };
    let home = &app.config().proxmox_node;
    let nodes = nodes.iter().map(|n| ClusterNode {
        name: n.node.clone(),
        online: n.status == "online",
        lanista: n.node == *home,
        cpus: n.maxcpu,
        cpu_percent: (n.cpu * 100.0).round() as i64,
        ram: n.maxmem >> 30,
        ram_used: n.mem >> 30,
        vms: count(&n.node),
    });
    let mine = proxmox::client_for_user(ctx)?
        .resources("vm")
        .map_err(failed("Failed to get the VMs"))?;
    let mut mine: Vec<_> = mine
        .into_iter()
        .filter(|vm| vm.r#type == "qemu" && !vm.template && !vm.pool.is_empty())
        .collect();
    mine.sort_by_key(|vm| (vm.node.clone(), vm.vmid));
    let vms = mine.into_iter().map(|vm| ClusterVm {
        proxmox_id: vm.vmid,
        powered_on: vm.status == "running" && !offline.contains(&vm.node),
        offline: offline.contains(&vm.node),
        name: vm.name,
        pool: vm.pool,
        node: vm.node,
    });
    let answer = ClusterResponse {
        cluster: app.use_sdn(),
        nodes: nodes.collect(),
        vms: vms.collect(),
    };
    json(StatusCode::OK, &answer)
}

/// What a cluster needs, and what to do where it is not so.
pub fn check_cluster(ctx: &Ctx) -> Answer {
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You must be an admin to check the cluster",
        ));
    }
    let proxmox = ctx
        .app
        .root_proxmox()
        .map_err(failed("Failed to get Proxmox client"))?;
    let items = checks(&ctx.app, &proxmox).map_err(failed("Failed to check the cluster"))?;
    let answer = GetClusterCheckResponse {
        ok: items.iter().all(|i| i.ok),
        items,
    };
    json(StatusCode::OK, &answer)
}

const RUN_SETUP: &str = "Run `lanista cluster setup`";

fn checks(app: &App, proxmox: &Proxmox) -> anyhow::Result<Vec<ClusterCheckItem>> {
    let item = |name: &str, problem: Option<(String, String)>, fine: String| {
        let ok = problem.is_none();
        let (message, fix) = problem.unwrap_or((fine, String::new()));
        ClusterCheckItem {
            name: name.into(),
            ok,
            message,
            fix,
        }
    };
    let nodes = members(proxmox)?;
    if nodes.len() < 2 {
        let message = "This Proxmox has one node, so there is nothing to set up".to_owned();
        return Ok(vec![item("Nodes", None, message)]);
    }
    let mut items = Vec::new();
    let off: Vec<_> = nodes.iter().filter(|n| n.online != 1).collect();
    let names = |list: &[&Member]| {
        let names: Vec<_> = list.iter().map(|n| n.name.as_str()).collect();
        names.join(", ")
    };
    items.push(item(
        "Nodes",
        (!off.is_empty()).then(|| {
            let message = format!("Off or not reachable: {}", names(&off));
            let fix = "Turn them on. VMs on them do not work, and new VMs go to the other nodes";
            (message, fix.into())
        }),
        format!("{} nodes, all online", nodes.len()),
    ));

    let settings = app.config();
    let switched = app.use_sdn() && settings.lanista_nat_interface == sdn::NAT_VNET;
    items.push(item(
        "Lanista",
        (!switched).then(|| {
            let message = "Lanista still uses the networks of a single server".to_owned();
            (message, RUN_SETUP.into())
        }),
        "Uses the networks of the cluster".into(),
    ));

    let zone = sdn::zone(app);
    let state = sdn::zone_state(proxmox, &zone, &nodes)?;
    items.push(item(
        "Network zone",
        state.problem(&zone).map(|message| {
            let fix = match state {
                sdn::ZoneState::Foreign(_) => {
                    "Add the missing addresses in Proxmox: Datacenter → SDN → Zones"
                }
                sdn::ZoneState::WrongType => {
                    "Set another name as `sdn_zone` in /opt/lanista/config.yml, restart Lanista and run `lanista cluster setup`"
                }
                _ => RUN_SETUP,
            };
            (message, fix.into())
        }),
        format!("'{zone}' connects all nodes"),
    ));

    if switched {
        let existing = proxmox.sdn_vnets()?;
        let ranges = Range::all(&app.db)?;
        let wanted = ranges.iter().map(|r| format!("r{}", r.range_number()));
        let missing: Vec<_> = wanted
            .filter(|n| n != "r0")
            .chain([sdn::NAT_VNET.to_owned()])
            .filter(|name| !existing.iter().any(|v| v.vnet == *name))
            .collect();
        items.push(item(
            "Range networks",
            (!missing.is_empty()).then(|| {
                let message = format!("Missing: {}", missing.join(", "));
                (message, RUN_SETUP.into())
            }),
            "Every range has its network".into(),
        ));
        if state != sdn::ZoneState::Missing {
            let old = sdn::outdated_nodes(app, proxmox)?;
            items.push(item(
                "Networks of the nodes",
                (!old.is_empty()).then(|| {
                    let message = format!("Not up to date on {}", old.join(", "));
                    (message, RUN_SETUP.into())
                }),
                "Up to date".into(),
            ));
        }
    }

    let pool = &settings.proxmox_vm_storage_pool;
    let with_storage = nodes_with_storage(proxmox, pool)?;
    let problem = match &with_storage {
        None => Some((
            format!("The storage for VMs, '{pool}', is not shared: all VMs stay on {}", settings.proxmox_node),
            "Add a storage that all nodes share (NFS, Ceph, …), set it as `proxmox_vm_storage_pool` in /opt/lanista/config.yml, restart Lanista and run `lanista cluster setup`".to_owned(),
        )),
        Some(on) => {
            let without: Vec<_> = nodes
                .iter()
                .filter(|n| n.online == 1 && !on.contains(&n.name))
                .collect();
            (!without.is_empty()).then(|| {
                let message = format!("The storage '{pool}' is not available on {}", names(&without));
                let fix = "In Proxmox, Datacenter → Storage: allow these nodes, and check that they reach it";
                (message, fix.into())
            })
        }
    };
    items.push(item("Storage", problem, format!("All nodes have '{pool}'")));
    let ranges = match switched {
        true => Range::all(&app.db)?,
        false => Vec::new(), // `lanista cluster setup` comes first
    };
    let missing = missing_permissions(app, proxmox, &ranges)?;
    items.push(item(
        "Permissions",
        missing.first().map(|m| {
            let message = format!("The users of Lanista may not use {}", m.path);
            (message, RUN_SETUP.into())
        }),
        "The users of Lanista may use the storage and their networks".into(),
    ));

    if with_storage.is_some() {
        let shared: HashSet<String> = proxmox
            .resources("storage")?
            .into_iter()
            .filter(|s| s.shared)
            .map(|s| s.storage)
            .collect();
        let bound = local_templates(proxmox, &shared)?;
        items.push(item(
            "Templates",
            (!bound.is_empty()).then(|| {
                let message = format!("Not on shared storage: {}", bound.join(", "));
                let fix = format!(
                    "Only their own node can use them. Move their disks to '{pool}' in Proxmox: the template → Hardware → Disk Action → Move Storage"
                );
                (message, fix)
            }),
            "All are on shared storage".into(),
        ));
    }
    Ok(items)
}

struct Permission {
    path: String,
    role: &'static str,
    /// `users` or `groups`, and the name.
    who: (&'static str, String),
}

/// What the users of Lanista may not do yet: use its storage, for example after another one was set in config.yml, and
/// (with `ranges`) the networks of ranges from before the cluster. Who may use a range may use its network.
fn missing_permissions(
    app: &App,
    proxmox: &Proxmox,
    ranges: &[Range],
) -> anyhow::Result<Vec<Permission>> {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Acl {
        path: String,
        roleid: String,
        ugid: String,
        r#type: String,
    }
    let settings = app.config();
    let existing: Vec<Acl> = proxmox.get("/access/acl")?;
    let mut wanted = Vec::new();
    for pool in [
        &settings.proxmox_vm_storage_pool,
        &settings.proxmox_iso_storage_pool,
    ] {
        for (role, group) in [
            ("DatastoreUser", "lanista_users"),
            ("PVEDatastoreAdmin", "lanista_admins"),
        ] {
            wanted.push(Permission {
                path: format!("/storage/{pool}"),
                role,
                who: ("groups", group.into()),
            });
        }
    }
    let zone = sdn::zone(app);
    for range in ranges.iter().filter(|r| r.range_number() > 0) {
        let pool = format!("/pool/{}", range.range_id());
        for acl in existing
            .iter()
            .filter(|a| a.path == pool && a.roleid == "PVESDNAdmin")
        {
            let kind = match acl.r#type.as_str() {
                "user" => "users",
                "group" => "groups",
                _ => continue,
            };
            wanted.push(Permission {
                path: format!("/sdn/zones/{zone}/r{}", range.range_number()),
                role: "PVESDNUser",
                who: (kind, acl.ugid.clone()),
            });
        }
    }
    wanted.retain(|w| {
        !existing
            .iter()
            .any(|a| a.path == w.path && a.roleid == w.role && a.ugid == w.who.1)
    });
    Ok(wanted)
}

/// The templates of Lanista that have a disk on a storage that is not shared.
fn local_templates(proxmox: &Proxmox, shared: &HashSet<String>) -> anyhow::Result<Vec<String>> {
    let offline = offline_nodes(proxmox);
    let mut bound = Vec::new();
    for t in proxmox.resources("vm")? {
        if !t.template || t.pool.is_empty() || offline.contains(&t.node) {
            continue;
        }
        let path = format!("/nodes/{}/qemu/{}/config", t.node, t.vmid);
        let config: serde_json::Map<String, Value> = proxmox.get(&path)?;
        let is_disk = |key: &str| {
            let name = key.trim_end_matches(|c: char| c.is_ascii_digit());
            name != key && ["scsi", "sata", "virtio", "ide", "efidisk", "tpmstate"].contains(&name)
        };
        let local = config.iter().any(|(key, value)| {
            let value = value.as_str().unwrap_or_default();
            is_disk(key)
                && !value.contains("media=cdrom")
                && value
                    .split_once(':')
                    .is_some_and(|(storage, _)| !shared.contains(storage))
        });
        if local {
            bound.push(t.name);
        }
    }
    bound.sort();
    Ok(bound)
}

/// Sets up the networks of the cluster, or updates them when a node came or went. A server that was alone before is
/// changed over to them. Everything can be repeated.
pub fn set_up_cluster(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    if !app.is_root {
        let message = format!(
            "The setup of the cluster must be run via lanista-admin on 127.0.0.1:{}",
            app.config().admin_port
        );
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot change the networks of the cluster",
        ));
    }
    let proxmox = app
        .root_proxmox()
        .map_err(failed("Failed to get Proxmox client"))?;
    let nodes = members(&proxmox).map_err(failed("Failed to get the nodes"))?;
    if nodes.len() < 2 {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "This Proxmox has one node. Make a cluster first (in Proxmox: Datacenter → Cluster), then run this again",
        ));
    }
    let ranges = Range::all(&app.db).map_err(failed("Failed to get ranges"))?;
    let busy = |r: &&Range| ["DEPLOYING", "DESTROYING"].contains(&r.range_state());
    if let Some(range) = ranges.iter().find(busy) {
        let message = format!("The range {} is busy. Wait for it first", range.range_id());
        return Err(fail(StatusCode::CONFLICT, message));
    }
    let done = set_up(app, &proxmox, &nodes, &ranges).map_err(failed("The setup stopped"))?;
    ok(done.join("\n"))
}

fn set_up(
    app: &App,
    proxmox: &Proxmox,
    nodes: &[Member],
    ranges: &[Range],
) -> anyhow::Result<Vec<String>> {
    let mut done = Vec::new();
    let numbers: Vec<i64> = ranges
        .iter()
        .map(|r| r.range_number())
        .filter(|n| *n > 0)
        .collect();
    done.extend(sdn::update_zone(app, proxmox, nodes)?);
    let new = sdn::create_networks(app, proxmox, &numbers)?;
    if !new.is_empty() {
        done.push(format!("Made the networks {}", new.join(", ")));
    }
    let changed = !done.is_empty();
    // A new zone is on no node yet
    let old = match changed {
        true => Vec::new(),
        false => sdn::outdated_nodes(app, proxmox)?,
    };
    if !old.is_empty() {
        done.push(format!("Updated the networks of {}", old.join(", ")));
    }
    if changed || !old.is_empty() {
        sdn::apply(proxmox)?;
    }
    let missing = missing_permissions(app, proxmox, ranges)?;
    for m in &missing {
        proxmox
            .update_acl(&m.path, m.role, (m.who.0, &m.who.1), false)
            .context("cannot give the users of Lanista their permissions")?;
    }
    if !missing.is_empty() {
        let mut paths: Vec<_> = missing.iter().map(|m| m.path.as_str()).collect();
        paths.dedup();
        done.push(format!(
            "Gave the users of Lanista permission for {}",
            paths.join(", ")
        ));
    }
    let switch = !app.use_sdn() || app.config().lanista_nat_interface != sdn::NAT_VNET;
    if switch {
        network::switch_to_cluster(app, &numbers).context("the network of this server")?;
        done.push(format!(
            "Changed the network of this server from vmbr1000 to {}",
            sdn::NAT_VNET
        ));
    }
    for number in &numbers {
        sdn::change_route(app, *number, true)?;
    }
    if switch {
        let (moved, on) = sdn::move_vms(proxmox, ranges)?;
        if moved > 0 {
            done.push(format!(
                "Moved {moved} VMs and templates to the new networks"
            ));
        }
        if !on.is_empty() {
            done.push(format!(
                "Restart these VMs, their network packets are too big until then: {}",
                on.join(", ")
            ));
        }
        update_config(app)?;
        app.set_use_sdn(true);
        // A moment later, so that this answer still arrives
        run(app.command("/usr/bin/systemd-run").args([
            "--on-active=2",
            "--collect",
            "/usr/bin/systemctl",
            "restart",
            "lanista",
            "lanista-admin",
        ]))
        .context("cannot restart Lanista")?;
        done.push("Lanista restarts now".into());
    }
    if done.is_empty() {
        done.push("Everything is set up already".into());
    }
    Ok(done)
}

/// Writes into config.yml that this is a cluster.
fn update_config(app: &App) -> anyhow::Result<()> {
    let path = app.path("config.yml");
    let mut text = fs::read_to_string(&path).context("cannot read config.yml")?;
    for (name, value) in [
        ("cluster_mode", "true"),
        ("lanista_nat_interface", sdn::NAT_VNET),
    ] {
        text = set_line(&text, name, value);
    }
    // In place: the file keeps its owner and mode
    fs::write(&path, text).context("cannot write config.yml")
}

pub fn set_line(text: &str, name: &str, value: &str) -> String {
    let new = format!("{name}: {value}");
    let is_setting = |line: &str| {
        line.strip_prefix(name)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    };
    let mut lines: Vec<&str> = text
        .lines()
        .map(|line| if is_setting(line) { &*new } else { line })
        .collect();
    if !lines.contains(&&*new) {
        lines.push(&new);
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend::{self, Pretend};
    use serde_json::json;

    const UPID: &str = "UPID:pve:0000:0000:0000:reloadnetworkall::root@pam:";

    /// Two nodes, one VM of range AD on each, and a template on the disk of `a`.
    fn pretend(zones: Value, vnets: Value, b_online: bool) -> Pretend {
        pretend::start(move |what, _| {
            match what {
            "GET /cluster/status" => Ok(json!([{"type": "cluster", "name": "c"},
                {"type": "node", "name": "a", "ip": "192.0.2.1", "online": 1},
                {"type": "node", "name": "b", "ip": "192.0.2.2", "online": i32::from(b_online)}])),
            "GET /nodes" => Ok(
                json!([{"node": "a", "status": "online", "maxmem": 2_i64 << 30},
                {"node": "b", "status": if b_online { "online" } else { "offline" }}]),
            ),
            "GET /cluster/sdn/zones" => Ok(zones.clone()),
            "GET /cluster/sdn/vnets" => Ok(vnets.clone()),
            "GET /cluster/resources?type=storage" => Ok(json!([
                {"storage": "nfs", "node": "a", "shared": 1, "status": "available"},
                {"storage": "nfs", "node": "b", "shared": 1, "status": "available"},
                {"storage": "local", "node": "a", "status": "available"}])),
            "GET /cluster/resources?type=vm" => Ok(json!([
                {"type": "qemu", "vmid": 101, "node": "a", "name": "AD-r", "pool": "AD", "status": "running"},
                {"type": "qemu", "vmid": 102, "node": "b", "pool": "AD", "status": "unknown"},
                {"type": "qemu", "vmid": 100, "node": "a", "name": "tmpl", "pool": "SHARED", "template": 1}])),
            "GET /pools/?poolid=AD&type=qemu" => Ok(json!([{"members": [
                {"type": "qemu", "vmid": 101, "node": "a", "name": "AD-r", "status": "running"},
                {"type": "qemu", "vmid": 102, "node": "b", "status": "running"}]}])),
            "GET /pools/?poolid=JD&type=qemu" => Ok(json!([{"members": []}])),
            "GET /nodes/a/qemu/101/config" => Ok(json!({"net0": "virtio=AA,bridge=vmbr1000",
                "net1": "virtio=BB,bridge=vmbr1003,tag=10", "net2": "virtio=CC,bridge=vmbr0"})),
            "GET /nodes/a/qemu/100/config" => Ok(json!({"scsi0": "local:base-100-disk-0,size=60G",
                "ide2": "local:iso/x.iso,media=cdrom", "scsihw": "virtio-scsi-pci"})),
            "GET /nodes/b/qemu/102/config" => Ok(json!({})),
            path if path.starts_with("GET /nodes/") && path.ends_with("/status/current") => {
                Ok(json!({"status": "running", "name": "x"}))
            }
            "PUT /cluster/sdn/" => Ok(UPID.into()),
            "GET /access/acl" => Ok(["nfs", "local"]
                .iter()
                .filter(|pool| b_online || **pool != "nfs")
                .flat_map(|pool| {
                    let acl = |role: &str, group: &str| json!({"path": format!("/storage/{pool}"), "roleid": role, "ugid": group, "type": "group"});
                    [acl("DatastoreUser", "lanista_users"), acl("PVEDatastoreAdmin", "lanista_admins")]
                })
                .chain([
                    json!({"path": "/pool/AD", "roleid": "PVESDNAdmin", "ugid": "ad@pam", "type": "user"}),
                    json!({"path": "/pool/AD", "roleid": "PVEPoolUser", "ugid": "ad@pam", "type": "user"}),
                    json!({"path": "/sdn/zones/lanista/r3", "roleid": "PVESDNUser", "ugid": if zones == json!([]) { "" } else { "ad@pam" }, "type": "user"}),
                ])
                .collect()),
            path if path.ends_with("/sdn/zones/lanista/content") => {
                let old = path.contains("/a/") && vnets.as_array().is_some_and(|v| v.len() == 1);
                Ok(json!([{"vnet": "r1", "status": if old { "pending" } else { "available" }}]))
            }
            path if path.starts_with("POST /nodes/") => Ok(UPID.into()),
            path if path.starts_with("GET") => Err(format!("unexpected {path}")),
            _ => Ok(json!(null)),
        }
        })
    }

    const CONFIG: &str = "proxmox_node: a\nproxmox_interface: eno1\nproxmox_vm_storage_pool: nfs\n";

    #[test]
    fn a_single_server_becomes_a_cluster() {
        let pve = pretend(json!([]), json!([]), true);
        let t = pve.root_app(CONFIG);
        network::pretend_host(&t);
        let interfaces = t.host_path("/etc/network/interfaces");
        fs::write(
            &interfaces,
            "auto lo\niface lo inet loopback\n\nauto vmbr1000\niface vmbr1000 inet static\n    address 192.0.2.254/24\n\nauto eno1\niface eno1 inet dhcp\n",
        )
        .unwrap();
        for name in ["vmbr1000", "vmbr1003"] {
            fs::create_dir(t.host_path("/sys/class/net").join(name)).unwrap();
        }
        fs::create_dir_all(t.host_path("/etc/dnsmasq.d")).unwrap();
        let dnsmasq = t.host_path("/etc/dnsmasq.d/dnsmasq-eno1.conf");
        fs::write(&dnsmasq, "interface=vmbr1000\n").unwrap();
        let log = t.dir.path().join("log");
        for name in ["ip", "ifup", "systemctl", "systemd-run"] {
            t.program(name, &format!("echo {name} \"$@\" >> {}", log.display()));
        }
        fs::write(
            t.path("config.yml"),
            "cluster_mode: false\n# mine\nlanista_nat_interface: vmbr1000\n",
        )
        .unwrap();
        let (_, admin) = t.user("AD", 3, true);
        let (_, jd) = t.user("JD", 4, false);
        let (status, answer) = t.call("POST", "/cluster/setup", &jd, Value::Null);
        assert_eq!(status.as_u16(), 403, "{answer}");
        let (status, answer) = t.call("POST", "/cluster/setup", &admin, Value::Null);
        assert_eq!(status.as_u16(), 200, "{answer}");
        let answer = answer["result"].as_str().unwrap();
        assert!(
            answer.contains("Made the network zone 'lanista' for 192.0.2.1,192.0.2.2"),
            "{answer}"
        );
        assert!(
            answer.contains("Moved 1 VMs") && answer.contains("until then: AD-r"),
            "{answer}"
        );

        let changes = pve.changes();
        assert!(
            changes[0].contains(r#""peers":"192.0.2.1,192.0.2.2""#),
            "{changes:?}"
        );
        let permission: Vec<_> = changes
            .iter()
            .filter(|c| c.contains("access/acl") && c.contains("/r3"))
            .collect();
        assert_eq!(permission.len(), 1, "{changes:?}");
        assert!(permission[0].contains(r#""users":"ad@pam""#));
        let moved: Vec<_> = changes.iter().filter(|c| c.contains("/qemu/")).collect();
        assert_eq!(moved.len(), 1);
        assert!(
            moved[0].ends_with(
                r#"{"net0":"virtio=AA,bridge=lannat","net1":"virtio=BB,bridge=r3,tag=10"}"#
            ),
            "{moved:?}"
        );
        let text = fs::read_to_string(&interfaces).unwrap();
        assert!(
            !text.contains("vmbr1000") && text.contains("iface eno1 inet dhcp"),
            "{text}"
        );
        assert!(
            text.contains(
                "source /etc/network/interfaces.d/*\n# LANISTA NAT INTERFACE BEGIN\niface lannat"
            ),
            "{text}"
        );
        assert_eq!(fs::read_to_string(&dnsmasq).unwrap(), "interface=lannat\n");
        assert_eq!(
            fs::read_to_string(t.path("config.yml")).unwrap(),
            "cluster_mode: true\n# mine\nlanista_nat_interface: lannat\n"
        );
        let log = fs::read_to_string(log).unwrap();
        assert!(
            log.contains("ip route replace 10.3.0.0/16 via 192.0.2.103 dev lannat"),
            "{log}"
        );
        assert!(log.contains("restart lanista lanista-admin"), "{log}");
    }

    #[test]
    fn what_is_missing() {
        let zone = |peers: &str| json!([{"zone": "lanista", "type": "vxlan", "peers": peers}]);
        let bad = |zones: Value, vnets: Value, online: bool, config: &str, sdn: bool| {
            let t = pretend(zones, vnets, online).app(config);
            t.set_use_sdn(sdn);
            let (_, admin) = t.user("AD", 3, true);
            let (_, answer) = t.call("GET", "/cluster/check", &admin, Value::Null);
            let items = answer["items"]
                .as_array()
                .unwrap_or_else(|| panic!("{answer}"));
            let bad = items.iter().filter(|i| i["ok"] == false);
            assert_eq!(answer["ok"], bad.clone().count() == 0);
            bad.map(|i| i["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        let ready = format!("{CONFIG}lanista_nat_interface: lannat\n");
        let all = json!([{"vnet": "r1"}, {"vnet": "r3"}, {"vnet": "lannat"}]);
        let peers = "192.0.2.1,192.0.2.2";
        assert_eq!(
            bad(zone(peers), all.clone(), true, &ready, true),
            ["Templates"]
        );
        assert_eq!(
            bad(zone(peers), all.clone(), false, &ready, true),
            ["Nodes", "Permissions", "Templates"]
        );
        let few = json!([{"vnet": "lannat"}]);
        assert_eq!(
            bad(zone("192.0.2.1"), few, true, &ready, true),
            [
                "Network zone",
                "Range networks",
                "Networks of the nodes",
                "Templates"
            ]
        );
        let local = ready.replace("nfs", "local");
        assert_eq!(
            bad(zone("10.0.0.1,10.0.0.2"), all, true, &local, true),
            ["Storage"]
        );
        assert_eq!(
            bad(json!([]), json!([]), true, CONFIG, false),
            ["Lanista", "Network zone", "Templates"]
        );
    }

    #[test]
    fn a_node_is_off() {
        let pve = pretend(json!([]), json!([]), false);
        let t = pve.app(CONFIG);
        t.set_use_sdn(true);
        let (_, admin) = t.user("AD", 3, true);
        let (_, range) = t.call("GET", "/range", &admin, Value::Null);
        assert_eq!(range["VMs"][1]["name"], "VM 102", "{range}");
        assert_eq!(range["VMs"][1]["poweredOn"], false);
        assert_eq!(range["VMs"][1]["offline"], true);
        let (status, answer) = t.call("PUT", "/testing/start", &admin, json!({}));
        assert_eq!(status.as_u16(), 409);
        assert!(
            answer["error"].as_str().unwrap().contains("VM 102 on b"),
            "{answer}"
        );
        // New VMs for the node, in a range without VMs
        let (_, key) = t.user("JD", 4, true);
        fs::create_dir_all(t.path("ranges/JD")).unwrap();
        let write = |node: &str| {
            let text = format!("lanista:\n- vm_name: x\n  target_node: {node}\n");
            fs::write(range_config::path(&t, "JD"), text).unwrap();
        };
        write("b");
        let (status, answer) = t.call("POST", "/range/deploy?rangeID=JD", &key, json!({}));
        assert_eq!(status.as_u16(), 409, "{answer}");
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("wants VMs on b, which is off"),
            "{answer}"
        );
        write("a");
        let answer = t
            .call("POST", "/range/deploy?rangeID=JD", &key, json!({}))
            .1;
        assert!(!answer.to_string().contains("wants VMs"), "{answer}");
        let (_, cluster) = t.call("GET", "/cluster", &admin, Value::Null);
        assert_eq!(cluster["nodes"][1]["online"], false, "{cluster}");
        assert_eq!(cluster["vms"][1]["offline"], true);
    }

    #[test]
    fn settings() {
        assert_eq!(set_line("a: 1\nab: 2\n", "a", "3"), "a: 3\nab: 2\n");
        assert_eq!(set_line("ab: 2", "a", "3"), "ab: 2\na: 3\n");
    }
}
