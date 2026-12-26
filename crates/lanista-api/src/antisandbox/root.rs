//! The part that needs root: Proxmox lets nobody else set the arguments of QEMU and a few other settings.

use super::{WORKING, hardware, identity};
use crate::app::App;
use crate::models::{HiddenVm, Range, Table};
use anyhow::{Context, ensure};
use std::sync::Arc;
use std::time::Duration;

/// In `hardware` of a record: what the main service asks for, and the answer. Anything else is an error.
pub const WANTED: &str = "wanted";
pub const DONE: &str = "done";

pub fn register_job(app: &Arc<App>) {
    if !app.is_root {
        return;
    }
    let for_job = app.clone();
    app.scheduler
        .register("lanista-antisandbox", Duration::from_secs(2), move || {
            run(&for_job).context("Anti-sandbox")
        });
}

pub(super) fn run(app: &App) -> anyhow::Result<()> {
    for mut record in HiddenVm::select(&app.db, "hardware = ?", &[&WANTED])? {
        let answer = match set_arguments(app, &record) {
            Ok(()) => DONE.to_owned(),
            Err(e) => format!("{e:#}"),
        };
        record.set("hardware", answer);
        app.db.save(&mut record)?;
    }
    Ok(())
}

/// The record says only which VM and which profile. That it is a VM of a range is checked here again.
fn set_arguments(app: &App, record: &HiddenVm) -> anyhow::Result<()> {
    let profile = identity::find(record.profile()).context("unknown profile")?;
    ensure!(record.state() == WORKING, "nobody works on this VM");
    let range = Range::by_id(&app.db, record.range())?.context("the range is gone")?;
    let proxmox = app.root_proxmox()?;
    let id = record.vmid();
    let all = proxmox.resources("vm")?;
    let vm = all
        .iter()
        .find(|vm| vm.vmid == id)
        .context("the VM is gone")?;
    ensure!(
        vm.pool == range.range_id() && vm.r#type == "qemu" && !vm.template,
        "it is not a VM of this range"
    );
    let vm = proxmox.vm(&vm.node, id)?;
    ensure!(!vm.is_running(), "the VM is on");
    ensure!(
        vm.setting("args").is_empty(),
        "it has QEMU arguments of its own (args)"
    );
    // Of the node of the VM, which can be another one than this server
    let node: serde_json::Value = proxmox.get(&format!("/nodes/{}/status", vm.node))?;
    let arguments = profile.arguments(
        record.seed(),
        vm.setting("bios") == "ovmf",
        node["cpuinfo"]["vendor"] == "AuthenticAMD",
        hardware::disk_size(&vm.config),
    );
    let path = vm.path("/config");
    // The generation ID is a device that only VMs have
    let mut command = app.command("/usr/bin/pvesh");
    command.args(["set", &path, "--args", &arguments, "--vmgenid", "0"]);
    let others = ["ivshmem", "spice_enhancements"].map(|name| (name, vm.config.contains_key(name)));
    let others: Vec<_> = others.iter().filter(|o| o.1).map(|o| o.0).collect();
    if !others.is_empty() {
        command.args(["--delete", &others.join(",")]);
    }
    let output = command.output().context("pvesh")?;
    let error = String::from_utf8_lossy(&output.stderr);
    ensure!(output.status.success(), "pvesh: {}", error.trim());
    Ok(())
}
