//! Software-defined networks of Proxmox clusters. See `network.rs` for how ranges use them.

use crate::app::App;
use crate::files::apply_block_to_file;
use crate::http::{Answer, Ctx, fail, failed, json, ok};
use crate::models::{Range, Table};
use crate::programs::run;
use anyhow::{Context, bail, ensure};
use http::StatusCode;
use lanista_core::Proxmox;
use lanista_core::proxmox::{Node, PveError, Vm};
use std::fs;
use std::os::unix::fs::PermissionsExt;

/// The network that connects the ranges with the internet, and its VXLAN tag: the highest there is.
const NAT_VNET: &str = "lannat";
const NAT_TAG: i64 = 16_777_215;

const NO_CLUSTER: &str = "Not in cluster mode. Using vmbr network management - no SDN";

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
pub fn select_optimal_node(proxmox: &Proxmox) -> anyhow::Result<String> {
    let nodes = proxmox.nodes().context("failed to get nodes")?;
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
fn apply(proxmox: &Proxmox) -> anyhow::Result<()> {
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
fn change_route(app: &App, number: i64, present: bool) -> anyhow::Result<()> {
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
    let (path, who) = (
        format!("/sdn/zones/{zone}/{NAT_VNET}"),
        ("groups", "lanista_users"),
    );
    proxmox
        .update_acl(&path, "PVESDNUser", who, false)
        .context("unable to set permissions for group")
}

fn zone_exists(proxmox: &Proxmox, name: &str) -> anyhow::Result<bool> {
    let zones = proxmox.sdn_zones().context("failed to list SDN zones")?;
    Ok(zones.iter().any(|z| z.zone == name))
}

pub fn get_sdn_migration_status(ctx: &Ctx) -> Answer {
    if !ctx.user()?.is_admin() {
        let message = "You must be an admin to use this endpoint";
        return Err(crate::http::fail(StatusCode::FORBIDDEN, message));
    }
    let app = &ctx.app;
    let proxmox = app
        .root_proxmox()
        .map_err(failed("Failed to get Proxmox client"))?;
    let nat_interface = app.config().lanista_nat_interface.clone();
    if !app.use_sdn() {
        let status = crate::dto::SDNStatus {
            lanista_nat_interface: nat_interface,
            message: format!("{NO_CLUSTER} migration needed."),
            ..Default::default()
        };
        return json(StatusCode::OK, &status);
    }
    let zone = zone(app);
    let zone_exists = zone_exists(&proxmox, &zone).unwrap_or(false);
    let vnet_exists = |name: &str| proxmox.sdn_vnet_exists(name).unwrap_or(false);
    let nat_exists = vnet_exists(&nat_interface);
    let ranges = Range::all(&app.db).map_err(failed("Failed to get ranges"))?;
    let needs_migration = !nat_exists
        && ranges
            .iter()
            .any(|r| !vnet_exists(&format!("r{}", r.range_number())));
    let message = if zone_exists {
        format!(
            "SDN migration status: {needs_migration}, NAT VNet exists: {nat_exists}, Zone exists: {zone_exists}"
        )
    } else {
        format!(
            "Cluster mode requires a pre-configured SDN zone. Create zone '{zone}' in Proxmox with correct VXLAN peer IPs before running migration."
        )
    };
    let status = crate::dto::SDNStatus {
        sdn_zone_exists: zone_exists,
        natv_net_exists: nat_exists,
        needs_migration,
        cluster_mode: true,
        requires_manual_zone: !zone_exists,
        current_sdn_zone: zone,
        lanista_nat_interface: nat_interface,
        message,
    };
    json(StatusCode::OK, &status)
}

/// Only admins, and only in the service that runs as root.
fn check_caller(ctx: &Ctx, what: &str) -> Result<(), crate::http::ApiError> {
    if !ctx.app.is_root {
        let port = ctx.app.config().admin_port;
        let message = format!("{what} must be run via lanista-admin on 127.0.0.1:{port}");
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot change the networks of the cluster",
        ));
    }
    Ok(())
}

/// Moves ranges from bridges to software-defined networks, after a server became a cluster.
pub fn migrate_to_sdn(ctx: &Ctx) -> Answer {
    check_caller(ctx, "Migration")?;
    let app = &ctx.app;
    let proxmox = app
        .root_proxmox()
        .map_err(failed("Failed to get Proxmox client"))?;
    if !app.use_sdn() {
        return ok(format!("{NO_CLUSTER} migration needed."));
    }
    let zone = zone(app);
    if !zone_exists(&proxmox, &zone).map_err(failed("Failed to check SDN zone"))? {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            format!(
                "Cluster mode requires a pre-configured SDN zone. Create zone '{zone}' in Proxmox with correct VXLAN peer IPs, then retry"
            ),
        ));
    }
    setup_nat_vnet(app).map_err(failed("Failed to create NAT VNet"))?;
    let mut errors = Vec::new();
    for range in Range::all(&app.db).map_err(failed("Failed to get ranges"))? {
        let (id, number) = (range.range_id(), range.range_number());
        if let Err(e) = manage_range_vnet(app, id, number, true) {
            errors.push(format!("Range {id}: {e:#}"));
        } else if let Err(e) = move_vms(&proxmox, id, number) {
            errors.push(format!("Range {id} VMs: {e:#}"));
        }
    }
    apply(&proxmox).map_err(failed("Failed to apply SDN changes"))?;
    if !errors.is_empty() {
        let message = format!(
            "Migration completed with errors: {}. Manual cleanup of old bridge interfaces may be required.",
            errors.join("; ")
        );
        return Err(fail(StatusCode::PARTIAL_CONTENT, message));
    }
    ok("Migration to SDN VNets completed successfully.")
}

/// Connects the VMs of a range to its new network.
fn move_vms(proxmox: &Proxmox, range_id: &str, number: i64) -> anyhow::Result<()> {
    let pool = proxmox
        .pool(range_id, "qemu")
        .context("failed to get pool")?;
    let mut failed = Vec::new();
    for member in pool.members.iter().filter(|m| m.r#type == "qemu") {
        let moved = proxmox.vm(&member.node, member.vmid).and_then(|vm| {
            let changes = new_interfaces(&vm, number);
            if changes.is_empty() {
                return Ok(());
            }
            vm.configure(changes.into())
        });
        if let Err(e) = moved {
            failed.push(format!("{} ({}): {e}", member.name, member.vmid));
        }
    }
    if !failed.is_empty() {
        bail!("{}", failed.join(", "));
    }
    Ok(())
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

/// Makes the networks of a new cluster, without moving ranges.
pub fn setup_sdn_infrastructure(ctx: &Ctx) -> Answer {
    check_caller(ctx, "SDN setup")?;
    let app = &ctx.app;
    if !app.use_sdn() {
        return ok(format!("{NO_CLUSTER} setup needed."));
    }
    check_zone(app).map_err(failed("Failed to setup SDN zone"))?;
    setup_nat_vnet(app).map_err(failed("Failed to setup NAT VNet"))?;
    ok("SDN infrastructure setup completed successfully")
}

/// The administrator makes the zone, because only they know the addresses of the nodes.
fn check_zone(app: &App) -> anyhow::Result<()> {
    let zone = zone(app);
    let exists = zone_exists(&root(app)?, &zone).context("failed to check SDN zone")?;
    ensure!(
        exists,
        "cluster mode requires a pre-configured SDN zone. Create zone '{zone}' in Proxmox with correct VXLAN peer IPs, then retry"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend;
    use serde_json::{Value, json};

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

    #[test]
    fn migration() {
        let pve = pretend::start(|what, _| match what {
            "GET /cluster/sdn/zones" => Ok(json!([{"zone": "lanista"}])),
            "PUT /cluster/sdn/" => Ok(UPID.into()),
            "GET /pools/?poolid=AD&type=qemu" => Ok(json!([{"members": [
                {"type": "qemu", "vmid": 101, "node": "pve", "name": "router"}]}])),
            "GET /pools/?poolid=ROOT&type=qemu" => Ok(json!([{"members": []}])),
            "GET /nodes/pve/qemu/101/status/current" => Ok(json!({"status": "running"})),
            "GET /nodes/pve/qemu/101/config" => Ok(json!({"net0": "virtio=AA,bridge=vmbr1000",
                "net1": "virtio=BB,bridge=vmbr1003,tag=10", "net2": "virtio=CC,bridge=vmbr0", "netx": "bridge=vmbr1000"})),
            "POST /nodes/pve/qemu/101/config" => Ok(UPID.into()),
            other if other.starts_with("GET /cluster/sdn/vnets/") => {
                Err("sdn vnet does not exist".into())
            }
            other if other.starts_with("GET") => Err(format!("unexpected {other}")),
            _ => Ok(json!(null)),
        });
        let t = pve.root_app("");
        crate::network::pretend_host(&t);
        t.program("ip", "");
        let (_, admin) = t.user("AD", 3, true);
        let post = |key: &str| t.call("POST", "/migrate/sdn", key, Value::Null);
        assert!(
            post(&admin).1["result"]
                .as_str()
                .unwrap()
                .starts_with("Not in cluster")
        );
        t.set_use_sdn(true);
        let (_, status) = t.call("GET", "/migrate/sdn/status", &admin, Value::Null);
        assert_eq!(status["needs_migration"], true);
        assert_eq!(status["nat_vnet_exists"], false);
        let (status, answer) = post(&admin);
        assert_eq!(
            (status.as_u16(), answer),
            (
                200,
                json!({"result": "Migration to SDN VNets completed successfully."})
            )
        );
        let changes = pve.changes();
        let vm: Vec<_> = changes.iter().filter(|c| c.contains("qemu/101")).collect();
        assert_eq!(vm.len(), 1);
        assert!(
            vm[0].ends_with(
                r#"{"net0":"virtio=AA,bridge=lannat","net1":"virtio=BB,bridge=r3,tag=10"}"#
            ),
            "{vm:?}"
        );
        let (_, jd) = t.user("JD", 4, false);
        assert_eq!(post(&jd).0, 403);
    }
}
