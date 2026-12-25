use std::collections::BTreeMap;

use anyhow::{Context, Result};
use chrono::{Local, TimeZone};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cli::{Args, Command, Flag, Matches};
use crate::root::Ctx;
use crate::utils::{decode, with_param};
use crate::{error, info, out};

pub fn register(root: &mut Command) {
    let vms = |usage| Flag::str("vmids", usage).short('n');
    root.add(
        Command::new("snapshots", "Manage snapshots for VMs")
            .aliases(&["snapshot"])
            .sub(
                Command::new("list", "List snapshots for VMs")
                    .args(Args::None)
                    .flag(vms("VM names or IDs, separated by commas, to list snapshots for (default: all VMs in the range)"))
                    .run(list),
            )
            .sub(
                Command::new("create [snapshot name]", "Create a snapshot for VMs")
                    .aliases(&["take"])
                    .args(Args::Exact(1))
                    .flags([
                        vms("VM names or IDs, separated by commas, to create snapshots for (default: all VMs in the range)"),
                        Flag::str("description", "Description of the snapshot").short('d'),
                        Flag::bool("noRAM", "Don't include RAM in the snapshot"),
                    ])
                    .run(create),
            )
            .sub(
                Command::new("revert [snapshot name]", "revert VM(s) to a snapshot")
                    .aliases(&["rollback"])
                    .args(Args::Exact(1))
                    .flag(vms("VM names or IDs, separated by commas, to rollback snapshots for (default: all VMs in the range)"))
                    .run(revert),
            )
            .sub(
                Command::new("rm [snapshot name]", "rm a snapshot")
                    .aliases(&["delete", "remove"])
                    .args(Args::Exact(1))
                    .flag(vms("VM names or IDs, separated by commas, to remove snapshots from (default: all VMs in the range)"))
                    .run(remove),
            ),
    );
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Snapshot {
    name: String,
    #[serde(rename = "includesRAM")]
    includes_ram: bool,
    description: String,
    snaptime: i64,
    parent: String,
    vmid: i64,
    vmname: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Failure {
    vmid: i64,
    error: String,
}

fn list(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Answer {
        snapshots: Vec<Snapshot>,
        errors: Vec<Failure>,
    }
    let ids: Vec<String> = ctx
        .resolve_vms(m.str("vmids"))?
        .iter()
        .map(i64::to_string)
        .collect();
    let path = with_param(&ctx.path("/snapshots/list"), "vmids", ids.join(","));
    let answer = ctx.client()?.get(&path);
    let answer: Answer =
        decode(&ctx.finish(answer)?).context("Failed to unmarshal snapshot data")?;
    for failure in answer.errors {
        error!("{}", failure.error);
    }
    out!("{}", trees(answer.snapshots));
    Ok(())
}

/// The snapshots of each VM as a tree, in which each one is below the one it was made from.
fn trees(snapshots: Vec<Snapshot>) -> String {
    let mut vms: BTreeMap<i64, Vec<Snapshot>> = BTreeMap::new();
    for snapshot in snapshots {
        vms.entry(snapshot.vmid).or_default().push(snapshot);
    }
    let mut out = String::new();
    for (id, snapshots) in vms {
        out += &format!("\nVM {id} ({})\n", snapshots[0].vmname);
        // One whose parent is not in the list is at the top too, so that nothing is hidden
        let is_top = |s: &&Snapshot| {
            s.parent.is_empty() || snapshots.iter().all(|other| other.name != s.parent)
        };
        let top: Vec<&Snapshot> = snapshots.iter().filter(is_top).collect();
        branch(&mut out, &top, &snapshots, "");
    }
    out
}

fn branch(out: &mut String, level: &[&Snapshot], all: &[Snapshot], indent: &str) {
    for (at, snapshot) in level.iter().enumerate() {
        let is_last = at + 1 == level.len();
        let time = match Local.timestamp_opt(snapshot.snaptime, 0).single() {
            Some(time) if snapshot.snaptime > 0 => time.format("%Y-%m-%d %H:%M:%S").to_string(),
            _ => String::new(),
        };
        let text = if snapshot.description.is_empty() {
            String::new()
        } else {
            format!(" ({})", snapshot.description)
        };
        let ram = if snapshot.includes_ram {
            " [includes RAM]"
        } else {
            ""
        };
        *out += &format!(
            "{indent}{} {} {time}{text}{ram}\n",
            if is_last { "└──" } else { "├──" },
            snapshot.name
        );
        let children: Vec<&Snapshot> = all.iter().filter(|s| s.parent == snapshot.name).collect();
        branch(
            out,
            &children,
            all,
            &format!("{indent}{}", if is_last { "    " } else { "│   " }),
        );
    }
}

/// Sends a request for several VMs, and tells what became of each.
fn change(
    ctx: &mut Ctx,
    path: &str,
    body: &Value,
    good: impl Fn(i64) -> String,
    bad: impl Fn(i64) -> String,
) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Done {
        success: Vec<i64>,
        errors: Vec<Failure>,
    }
    let done: Done = decode(&ctx.post(path, body)?).context("Failed to unmarshal snapshot data")?;
    for failure in done.errors {
        error!("{}: {}", bad(failure.vmid), failure.error);
    }
    for id in done.success {
        info!("{}", good(id));
    }
    Ok(())
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let name = &m.args[0];
    let body = json!({
        "name": name, "description": m.str("description"), "vmids": ctx.resolve_vms(m.str("vmids"))?,
        "includeRAM": !m.bool("noRAM"),
    });
    change(
        ctx,
        "/snapshots/create",
        &body,
        |id| format!("Successfully created snapshot '{name}' for VM {id}"),
        |id| format!("Error creating snapshot for VM {id}"),
    )
}

fn revert(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let name = &m.args[0];
    let body = json!({"name": name, "vmids": ctx.resolve_vms(m.str("vmids"))?});
    change(
        ctx,
        "/snapshots/rollback",
        &body,
        |id| format!("Successfully rolled back VM {id} to snapshot '{name}'"),
        |id| format!("Error rolling back VM {id} to snapshot '{name}'"),
    )
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let name = &m.args[0];
    let body = json!({"name": name, "vmids": ctx.resolve_vms(m.str("vmids"))?});
    change(
        ctx,
        "/snapshots/remove",
        &body,
        |id| format!("Successfully removed snapshot '{name}' from VM {id}"),
        |id| format!("Error removing snapshot '{name}' from VM {id}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_trees() {
        let snapshot = |vmid, name: &str, parent: &str| Snapshot {
            name: name.into(),
            parent: parent.into(),
            vmid,
            vmname: format!("R-{vmid}"),
            description: if name == "a" {
                "first".into()
            } else {
                String::new()
            },
            includes_ram: name == "c",
            ..Snapshot::default()
        };
        let all = vec![
            snapshot(105, "x", "gone"),
            snapshot(104, "b", "a"),
            snapshot(104, "a", ""),
            snapshot(104, "c", "b"),
            snapshot(104, "d", "a"),
        ];
        let want = "\nVM 104 (R-104)\n└── a  (first)\n    ├── b \n    │   └── c  [includes RAM]\n    └── d \n\nVM 105 (R-105)\n└── x \n";
        assert_eq!(trees(all), want);
        assert_eq!(trees(vec![]), "");
    }
}
