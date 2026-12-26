//! Sets the clock of VMs that went back to a snapshot with memory. Such a VM goes on at the time of the snapshot, and
//! without the internet, as in testing mode, it does not find out: certificates and Kerberos then fail.

use lanista_core::proxmox::{PveResult, Vm};
use std::time::{Duration, Instant};

/// The guest agent may need a moment after the rollback.
const PATIENCE: Duration = Duration::from_secs(20);
const MAX: Duration = Duration::from_secs(60);

/// Goes back to a snapshot. A VM that is on afterwards gets the right time; when that fails, the rollback still counts.
pub fn rollback(vm: &Vm, snapshot: &str, max: Duration) -> PveResult<()> {
    vm.rollback(snapshot, max)?;
    set_after_rollback(vm, snapshot);
    Ok(())
}

/// For a VM that went back to this snapshot just now.
pub fn set_after_rollback(vm: &Vm, snapshot: &str) {
    if !has_agent(&vm.setting("agent")) {
        return;
    }
    let with_memory = vm
        .snapshots()
        .is_ok_and(|all| all.iter().any(|s| s.name == snapshot && s.vmstate));
    if !with_memory || !vm.is_on().unwrap_or(false) {
        return; // it starts, and reads the time from Proxmox
    }
    if let Err(e) = set(vm) {
        tracing::warn!("cannot set the clock of VM {} ({}): {e}", vm.id, vm.name);
    }
}

fn has_agent(setting: &str) -> bool {
    setting
        .split(',')
        .any(|part| matches!(part.trim(), "1" | "enabled=1"))
}

fn set(vm: &Vm) -> PveResult<()> {
    let start = Instant::now();
    let system = loop {
        match vm.os_info() {
            Ok(system) => break system,
            Err(e) if (e.is_agent_timeout() || e.is_agent_off()) && start.elapsed() < PATIENCE => {}
            Err(e) => return Err(e),
        }
        std::thread::sleep(Duration::from_secs(1));
    };
    let script = script(&system.id, chrono::Utc::now().timestamp());
    let command: Vec<&str> = script.iter().map(String::as_str).collect();
    let result = vm.exec(&command, MAX)?;
    if result.exit_code != 0 {
        tracing::warn!(
            "cannot set the clock of VM {} ({}): {}",
            vm.id,
            vm.name,
            result.err_data.trim()
        );
    }
    Ok(())
}

fn script(system: &str, now: i64) -> Vec<String> {
    let words = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect();
    if system == "mswindows" {
        // PowerShell can take many seconds to start, so that time is added
        let set = format!(
            "$ErrorActionPreference='Stop'; \
             $late=(Get-Date)-(Get-Process -Id $PID).StartTime; \
             $zero=[DateTime]::SpecifyKind([DateTime]'1970-01-01','Utc'); \
             Set-Date -Date $zero.AddSeconds({now}).Add($late).ToLocalTime() | Out-Null"
        );
        return words(&[
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &set,
        ]);
    }
    let set = format!("date -u -s @{now} && {{ hwclock --systohc || true; }}");
    words(&["/bin/sh", "-c", &set])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend;
    use serde_json::json;

    #[test]
    fn only_running_vms_with_memory_in_the_snapshot() {
        for (agent, vmstate, status, want) in [
            ("enabled=1,fstrim_cloned_disks=1", 1, "running", true),
            ("1", 1, "running", true),
            ("0", 1, "running", false),
            ("1", 0, "running", false),
            ("1", 1, "stopped", false),
        ] {
            let pve = pretend::start(move |what, _| {
                Ok(match what {
                    "GET /cluster/resources?type=vm" => {
                        json!([{"type": "qemu", "vmid": 101, "name": "web", "node": "pve"}])
                    }
                    "GET /nodes/pve/qemu/101/status/current" => {
                        json!({"vmid": 101, "name": "web", "status": status})
                    }
                    "GET /nodes/pve/qemu/101/config" => json!({"agent": agent}),
                    "GET /nodes/pve/qemu/101/snapshot" => {
                        json!([{"name": "clean", "vmstate": vmstate}, {"name": "current"}])
                    }
                    "GET /nodes/pve/qemu/101/agent/get-osinfo" => {
                        json!({"result": {"id": "debian"}})
                    }
                    "POST /nodes/pve/qemu/101/agent/exec" => json!({"pid": 7}),
                    w if w.contains("exec-status") => json!({"exited": 1, "exitcode": 0}),
                    w if w.starts_with("GET") => json!({}),
                    _ => json!("UPID:pve:0:0:0:x:101:u:"),
                })
            });
            let t = pve.app("");
            let vm = crate::proxmox::find_vm(&t.root_proxmox().unwrap(), 101).unwrap();
            rollback(&vm, "clean", Duration::from_secs(5)).unwrap();
            let changes = pve.changes();
            assert_eq!(
                changes.len(),
                1 + usize::from(want),
                "{agent} {vmstate} {status}"
            );
            if want {
                assert!(changes[1].contains("date -u -s @"), "{changes:?}");
            }
        }
    }
}
