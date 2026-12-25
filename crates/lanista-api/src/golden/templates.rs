//! Copies VMs in Proxmox and turns the copies into templates in the pool that all users share.

use crate::app::App;
use anyhow::{anyhow, bail, ensure};
use http::Method;
use lanista_core::Proxmox;
use lanista_core::proxmox::{PveError, Resource};
use serde_json::json;
use std::time::Duration;

const POOL: &str = "SHARED";
const MINUTE: Duration = Duration::from_secs(60);

pub struct CopyVm {
    pub id: i64,
    pub template: String,
}

/// All VMs and templates, without containers.
pub fn all(proxmox: &Proxmox) -> anyhow::Result<Vec<Resource>> {
    let mut all = proxmox.resources("vm")?;
    all.retain(|r| r.r#type == "qemu");
    Ok(all)
}

/// Copies all VMs. When one fails, the copies that were made are deleted.
pub fn save(app: &App, copies: &[CopyVm], description: &str) -> anyhow::Result<()> {
    let proxmox = app.root_proxmox()?;
    for (i, copy) in copies.iter().enumerate() {
        if let Err(e) = save_one(&proxmox, copy, description) {
            let mut message = format!("{e:#}");
            // The one that failed may be there in part
            for copy in &copies[..=i] {
                if let Err(e) = delete(app, &copy.template) {
                    message += &format!("; cleanup: {e:#}");
                }
            }
            bail!(message);
        }
    }
    Ok(())
}

fn save_one(proxmox: &Proxmox, copy: &CopyVm, description: &str) -> anyhow::Result<()> {
    let vms = all(proxmox)?;
    let source = vms
        .iter()
        .find(|r| r.vmid == copy.id)
        .ok_or_else(|| anyhow!("VM {} not found", copy.id))?;
    ensure!(
        source.status == "stopped",
        "{} is not powered off",
        source.name
    );
    let options =
        json!({"full": 1, "name": copy.template, "pool": POOL, "description": description});
    let id = proxmox
        .vm(&source.node, copy.id)?
        .clone_vm(options, 120 * MINUTE)
        .map_err(|e| task_error(&format!("copying {} failed", source.name), e))?;
    proxmox
        .vm(&source.node, id)?
        .run(Method::POST, "/template", None, 10 * MINUTE)
        .map_err(|e| {
            task_error(
                &format!("converting {} to a template failed", copy.template),
                e,
            )
        })?;
    // Proxmox updates its list of VMs every ten seconds or so, and deployments look for templates there
    for _ in 0..60 {
        if all(proxmox)?.iter().any(|r| r.vmid == id && r.template) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    bail!("proxmox does not list {} as a template", copy.template)
}

/// Not an error when there is no such template.
pub fn delete(app: &App, template: &str) -> anyhow::Result<()> {
    let proxmox = app.root_proxmox()?;
    let vms = all(&proxmox)?;
    let Some(vm) = vms.iter().find(|r| r.name == template && r.pool == POOL) else {
        return Ok(());
    };
    match proxmox.vm(&vm.node, vm.vmid)?.delete(10 * MINUTE) {
        Err(e @ PveError::Task { .. }) => {
            let e = task_error(&format!("deleting {template} failed"), e);
            bail!("{e} (are ranges still using it?)")
        }
        other => Ok(other?),
    }
}

/// Says what was done when a task failed; other errors say enough.
fn task_error(what: &str, e: PveError) -> anyhow::Error {
    match e {
        PveError::Task { status, .. } => anyhow!("{what}: {status}"),
        e => e.into(),
    }
}
