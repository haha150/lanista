//! Turns VMs on and off.

use crate::access::vms_for_range;
use crate::http::{Answer, Ctx, fail, failed, ok};
use crate::{dto, proxmox, vms};
use anyhow::{Context, anyhow, bail};
use http::{Method, StatusCode};
use lanista_core::Proxmox;
use lanista_core::proxmox::{PveError, Vm};
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;

// Windows can take minutes to shut down. A request can also get lost, for example while a VM is starting, so it is
// repeated every minute.
const SHUTDOWN_ATTEMPTS: usize = 3;
const SHUTDOWN_SECONDS: u64 = 60;
const LOCKED_ATTEMPTS: usize = 6;

struct Action {
    /// In the Proxmox API.
    path: &'static str,
    verb: &'static str,
    past: &'static str,
    /// For VMs that are off.
    needs_off: bool,
    /// Asks the system in the VM, which can take its time.
    clean: bool,
}

const fn action(
    path: &'static str,
    verb: &'static str,
    past: &'static str,
    needs_off: bool,
    clean: bool,
) -> Action {
    Action {
        path,
        verb,
        past,
        needs_off,
        clean,
    }
}

const ON: Action = action("start", "power on", "Powered on", true, false);
const OFF: Action = action("stop", "power off", "Powered off", false, false);
const SHUTDOWN: Action = action("shutdown", "shut down", "Shut down", false, true);
const RESTART: Action = action("reboot", "restart", "Restarted", false, true);
const RESET: Action = action("reset", "restart", "Restarted", false, false);

/// Runs `start`, `shutdown`, `reboot`, `reset` or `stop` on VMs at the same time. Returns how many needed it, and
/// what failed.
pub fn act_on_vms(proxmox: &Proxmox, vmids: &[i64], action: &str) -> (usize, Vec<String>) {
    let all = [&ON, &OFF, &SHUTDOWN, &RESTART, &RESET];
    match all.into_iter().find(|a| a.path == action) {
        Some(action) => act(proxmox, vmids, action),
        None => (0, vec![format!("invalid action: {action}")]),
    }
}

/// Shuts VMs down. One that does not react is powered off: this is for freeing resources when nobody waits for it.
pub fn turn_off(proxmox: &Proxmox, vmids: &[i64]) -> Result<(), Vec<String>> {
    if act_on_vms(proxmox, vmids, "shutdown").1.is_empty() {
        return Ok(());
    }
    match act_on_vms(proxmox, vmids, "stop").1 {
        errors if errors.is_empty() => Ok(()),
        errors => Err(errors),
    }
}

fn act(proxmox: &Proxmox, vmids: &[i64], action: &Action) -> (usize, Vec<String>) {
    let resources = match proxmox.resources("vm") {
        Ok(r) => r,
        Err(e) => return (0, vec![format!("failed to list VMs in the cluster: {e}")]),
    };
    let nodes: HashMap<i64, String> = resources
        .into_iter()
        .filter(|r| r.r#type == "qemu")
        .map(|r| (r.vmid, r.node))
        .collect();
    let work = |id: &i64| -> anyhow::Result<bool> {
        let node = nodes
            .get(id)
            .with_context(|| format!("VMID {id} not found in the cluster"))?;
        let vm = proxmox
            .vm(node, *id)
            .with_context(|| format!("failed to get VM object for VMID {id}"))?;
        act_on_vm(&vm, action).with_context(|| format!("{} ({id})", vm.name))
    };
    let (mut done, mut errors) = (0, Vec::new());
    for result in vms::at_once(vmids, vmids.len(), work) {
        match result {
            Ok(needed) => done += usize::from(needed),
            Err(e) => errors.push(format!("{e:#}")),
        }
    }
    errors.sort();
    (done, errors)
}

/// Did the VM need the action?
fn act_on_vm(vm: &Vm, action: &Action) -> anyhow::Result<bool> {
    if vm.is_running() == action.needs_off {
        return Ok(false);
    }
    let options = action.clean.then(|| json!({"timeout": SHUTDOWN_SECONDS}));
    let mut attempts = if action.clean { SHUTDOWN_ATTEMPTS } else { 1 };
    let mut locked = 0;
    let error = loop {
        let path = format!("/status/{}", action.path);
        let max = Duration::from_secs(3 * 60);
        attempts = attempts.saturating_sub(1);
        match vm.run(Method::POST, &path, options.clone(), max) {
            Ok(()) => return Ok(true),
            Err(PveError::Task { status, .. })
                if status.contains("got timeout") && attempts > 0 => {}
            // Proxmox still works on the VM, for example after going back to a snapshot. It waited ten seconds already
            Err(PveError::Task { status, .. })
                if status.contains("can't lock file") && locked < LOCKED_ATTEMPTS =>
            {
                locked += 1;
            }
            Err(PveError::Task { status, .. }) => break anyhow!(status),
            Err(e @ PveError::Timeout) => break e.into(),
            Err(e) => return Err(e.into()), // it was not even asked
        }
    };
    if action.clean {
        bail!(
            "it did not shut down ({error}). It keeps running; power it off or use a forced restart if it hangs"
        );
    }
    Err(error)
}

fn summary(action: &Action, done: usize, total: usize) -> String {
    let vms = |n| match n {
        1 => "1 VM".to_owned(),
        n => format!("{n} VMs"),
    };
    let state = if action.needs_off { "on" } else { "off" };
    match (done, total - done) {
        (0, 0) => "There are no VMs in this range".into(),
        (0, skipped) => format!("{} already {state}", vms(skipped)),
        (done, 0) => format!("{} {}", action.past, vms(done)),
        (done, skipped) => format!(
            "{} {}, {} already {state}",
            action.past,
            vms(done),
            vms(skipped)
        ),
    }
}

fn handle(ctx: &Ctx, action: &Action, forced: &Action) -> Answer {
    let body: dto::PowerOffRangeRequest = ctx
        .json()
        .map_err(|e| fail(StatusCode::BAD_REQUEST, format!("Invalid request: {e}")))?;
    let action = if body.force { forced } else { action };
    let proxmox = proxmox::client_for_user(ctx)?;
    let mut range = ctx.range()?;
    vms::update_range_vm_data(ctx, &mut range)?;
    let all = vms_for_range(&ctx.app, &range).map_err(failed("Unable to get VMs for range"))?;

    let conflict = |message| Err(fail(StatusCode::CONFLICT, message));
    let mut vmids = Vec::new();
    match body.machines.as_slice() {
        [] => {
            return conflict("you must specify a VM, comma separated list of VMs, or 'all'".into());
        }
        [name] if name == "all" => vmids.extend(all.iter().map(|vm| vm.proxmox_id())),
        names => {
            let mut missing = Vec::new();
            for name in names.iter().map(|n| n.trim()) {
                // The ID first, then the name; "web01" is enough for "ALI-web01"
                let number = name.parse::<i64>().ok();
                let long = format!("{}-{name}", range.range_id());
                let found = all
                    .iter()
                    .find(|vm| Some(vm.proxmox_id()) == number)
                    .or_else(|| all.iter().find(|vm| vm.name() == name))
                    .or_else(|| all.iter().find(|vm| vm.name() == long));
                match found.map(|vm| vm.proxmox_id()) {
                    Some(id) if !vmids.contains(&id) => vmids.push(id),
                    Some(_) => {} // named twice
                    None => missing.push(name),
                }
            }
            if !missing.is_empty() {
                missing.sort_unstable();
                return conflict(format!(
                    "Unable to find VM(s) in your range by name: {}",
                    missing.join(", ")
                ));
            }
        }
    }

    let (done, errors) = act(&proxmox, &vmids, action);
    if errors.is_empty() {
        return ok(summary(action, done, vmids.len()));
    }
    Err(fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!(
            "Unable to {} {} of {} VMs:\n{}",
            action.verb,
            errors.len(),
            vmids.len(),
            errors.join("\n")
        ),
    ))
}

pub fn shut_down_range(ctx: &Ctx) -> Answer {
    handle(ctx, &SHUTDOWN, &SHUTDOWN)
}

/// Like the reset button with `force`.
pub fn restart_range(ctx: &Ctx) -> Answer {
    handle(ctx, &RESTART, &RESET)
}

pub fn power_off_range(ctx: &Ctx) -> Answer {
    handle(ctx, &OFF, &OFF)
}

pub fn power_on_range(ctx: &Ctx) -> Answer {
    handle(ctx, &ON, &ON)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend::{self, Pretend};
    use serde_json::Value;

    /// `web` is on and `db` is off. Tasks end with `result`.
    fn proxmox(result: &'static str) -> Pretend {
        pretend::start(move |what, _| {
            Ok(match what {
                "GET /cluster/resources?type=vm" => {
                    json!([{"type": "qemu", "vmid": 101, "node": "pve"}, {"type": "qemu", "vmid": 102, "node": "pve"}])
                }
                "GET /pools/?poolid=ALI&type=qemu" => json!([{"members": [
                    {"type": "qemu", "vmid": 101, "name": "ALI-web", "node": "pve", "status": "running"},
                    {"type": "qemu", "vmid": 102, "name": "ALI-db", "node": "pve", "status": "stopped"}]}]),
                "GET /nodes/pve/qemu/101/status/current" => {
                    json!({"vmid": 101, "name": "ALI-web", "status": "running"})
                }
                "GET /nodes/pve/qemu/102/status/current" => {
                    json!({"vmid": 102, "name": "ALI-db", "status": "stopped"})
                }
                w if w.starts_with("POST") => json!(format!("UPID:pve:0:0:0:x:101:{result}:")),
                _ => json!({}),
            })
        })
    }

    #[test]
    fn actions() {
        for (action, want, tries) in [
            ("start", "102/status/start", 1),
            ("stop", "101/status/stop", 1),
            ("shutdown", r#"101/status/shutdown {"timeout":60}"#, 3),
            ("reboot", r#"101/status/reboot {"timeout":60}"#, 3),
            ("reset", "101/status/reset", 1),
        ] {
            let want = format!("POST /nodes/pve/qemu/{want}");
            let pve = proxmox("u");
            let client = pve.app("").root_proxmox().unwrap();
            assert_eq!(act_on_vms(&client, &[101, 102], action), (1, vec![]));
            assert_eq!(pve.changes(), [want.as_str()]);

            let pve = proxmox("FAILED_powerdown_failed_-_got_timeout");
            let client = pve.app("").root_proxmox().unwrap();
            let (done, errors) = act_on_vms(&client, &[101, 102, 7], action);
            assert_eq!((done, errors.len()), (0, 2));
            assert!(
                errors[0].contains("powerdown failed - got timeout"),
                "{errors:?}"
            );
            assert_eq!(errors[1], "VMID 7 not found in the cluster");
            assert_eq!(pve.changes(), vec![want.as_str(); tries]);
        }
        let client = proxmox("u").app("").root_proxmox().unwrap();
        assert_eq!(act_on_vms(&client, &[101], "../x").1.len(), 1);
    }

    #[test]
    fn summaries() {
        for (want, got) in [
            (
                "Shut down 2 VMs, 1 VM already off",
                summary(&SHUTDOWN, 2, 3),
            ),
            ("Powered on 1 VM", summary(&ON, 1, 1)),
            ("2 VMs already off", summary(&RESTART, 0, 2)),
            ("There are no VMs in this range", summary(&OFF, 0, 0)),
        ] {
            assert_eq!(got, want);
        }
    }

    #[test]
    fn names_of_machines() {
        let pve = proxmox("u");
        let t = pve.app("");
        let (_, key) = t.user("ALI", 2, false);
        let put = |what: &str, body: Value| {
            let (status, answer) = t.call("PUT", &format!("/range/{what}"), &key, body);
            let text = answer["result"].as_str().or(answer["error"].as_str());
            (status.as_u16(), text.unwrap_or_default().to_owned())
        };
        let off = |machines: &[&str]| put("poweroff", json!({"machines": machines}));
        assert_eq!(off(&[]).0, 409);
        assert_eq!(
            off(&["web", "y", " x"]).1,
            "Unable to find VM(s) in your range by name: x, y"
        );
        assert_eq!(put("poweroff", json!({"machines": 1})).0, 400);
        assert!(pve.changes().is_empty());
        for names in [&["web"][..], &["ALI-web", "101", "web "]] {
            assert_eq!(off(names), (200, "Powered off 1 VM".into()));
        }
        assert_eq!(off(&["all"]).1, "Powered off 1 VM, 1 VM already off");
        put("restart", json!({"machines": ["web"], "force": true}));
        assert!(pve.changes().last().unwrap().ends_with("101/status/reset"));
    }
}
