use anyhow::Result;
use serde::Deserialize;

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::ResultMessage;
use crate::root::{Ctx, Exit};
use crate::table::{Align, Table};
use crate::utils::{decode, read_word};
use crate::{out, outln};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("cluster", "Use Lanista on a Proxmox cluster")
            .long(
                "Use Lanista on a Proxmox cluster.\n\n\
                 Lanista is installed on one node, and puts VMs on all of them. Make the cluster and the shared\n\
                 storage in Proxmox; Lanista sets up the networks.",
            )
            .sub(
                Command::new("status", "Show the nodes, and which VM runs where")
                    .aliases(&["list"])
                    .args(Args::None)
                    .run(status),
            )
            .sub(
                Command::new("check", "Check that the cluster has what Lanista needs (admin only)")
                    .long(
                        "Check that the cluster has what Lanista needs, and say what to do where something is missing.\n\n\
                         Ends with an error when something is missing (admin only).",
                    )
                    .args(Args::None)
                    .run(check),
            )
            .sub(
                Command::new("setup", "Set up the networks of the cluster (admin only)")
                    .long(
                        "Set up the networks of the cluster (admin only).\n\n\
                         Run it after you added a node to the cluster or removed one, and after the server of Lanista\n\
                         became part of a cluster. Then it also changes the network of the server, moves all VMs to the\n\
                         new networks and restarts Lanista. It can be repeated at any time.",
                    )
                    .args(Args::None)
                    .flag(Flag::bool("no-prompt", "skip the confirmation prompt"))
                    .run(setup),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cluster {
    cluster: bool,
    nodes: Vec<Node>,
    vms: Vec<Vm>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Node {
    name: String,
    online: bool,
    lanista: bool,
    cpus: i64,
    #[serde(rename = "cpuPercent")]
    cpu_percent: i64,
    ram: i64,
    #[serde(rename = "ramUsed")]
    ram_used: i64,
    vms: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Vm {
    #[serde(rename = "proxmoxID")]
    proxmox_id: i64,
    name: String,
    pool: String,
    node: String,
    #[serde(rename = "poweredOn")]
    powered_on: bool,
    offline: bool,
}

fn status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let body = ctx.client()?.get("/cluster")?;
    let Some(body) = ctx.show(body) else {
        return Ok(());
    };
    let cluster: Cluster = decode(&body)?;
    let mut table = Table::new([
        "Node", "State", "VMs", "CPUs", "CPU used", "RAM", "RAM used",
    ]);
    for n in cluster.nodes {
        let name = if n.lanista {
            format!("{} (Lanista)", n.name)
        } else {
            n.name
        };
        let mut row = vec![name, "off".into(), n.vms.to_string()];
        if n.online {
            row[1] = "online".into();
            row.extend([
                n.cpus.to_string(),
                format!("{}%", n.cpu_percent),
                format!("{} GB", n.ram),
                format!("{} GB", n.ram_used),
            ]);
        } else {
            row.extend(["-".to_owned(), "-".into(), "-".into(), "-".into()]);
        }
        table.row(row);
    }
    table.print();
    if !cluster.cluster {
        outln!("\nLanista does not run as a cluster.");
    }
    if cluster.vms.is_empty() {
        return Ok(());
    }
    outln!();
    let aligns = [
        Align::Left,
        Align::Center,
        Align::Left,
        Align::Left,
        Align::Center,
    ];
    let mut table = Table::new(["Node", "Proxmox ID", "VM Name", "Range", "Power"])
        .aligns(&aligns)
        .no_wrap();
    for vm in cluster.vms {
        let power = power(vm.powered_on, vm.offline);
        table.row(vec![
            vm.node,
            vm.proxmox_id.to_string(),
            vm.name,
            vm.pool,
            power.into(),
        ]);
    }
    table.print();
    Ok(())
}

/// How the tables of VMs show whether a VM is on.
pub fn power(on: bool, offline: bool) -> &'static str {
    match (offline, on) {
        (true, _) => "Node off",
        (_, true) => "On",
        _ => "Off",
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Check {
    ok: bool,
    items: Vec<Item>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Item {
    name: String,
    ok: bool,
    message: String,
    fix: String,
}

fn check(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let body = ctx.client()?.get("/cluster/check")?;
    let result: Check = decode(&body)?;
    if ctx.show(body).is_some() {
        for item in &result.items {
            let mark = if item.ok { "✅" } else { "❌" };
            outln!("{mark} {}: {}", item.name, item.message);
            if !item.fix.is_empty() {
                outln!("   → {}", item.fix);
            }
        }
    }
    if result.ok {
        return Ok(());
    }
    Err(Exit(1).into())
}

fn setup(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if !m.bool("no-prompt") {
        outln!(
            "This sets up the networks of the cluster. If Lanista still uses the networks of a single server,"
        );
        outln!(
            "all VMs lose their connection for about a minute, and Lanista restarts: no template should be building."
        );
        out!("Press ENTER to continue or Ctrl+C to abort: ");
        read_word();
    }
    let answer = ctx.client()?.send_empty("POST", "/cluster/setup");
    let body = ctx.finish(answer)?;
    if let Some(body) = ctx.show(body) {
        let done: ResultMessage = decode(&body)?;
        outln!("{}", done.result);
    }
    Ok(())
}
