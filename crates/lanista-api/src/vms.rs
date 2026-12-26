//! VMs.

use crate::app::App;
use crate::cluster;
use crate::http::{Answer, Ctx, fail, failed, ok};
use crate::models::{Range, RangeVm, Table};
use crate::{antisandbox, proxmox, range_config};
use http::{Method, StatusCode};
use lanista_core::proxmox::{Interface, Resource, Vm};
use lanista_core::{DbResult, Proxmox};
use serde::Deserialize;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Does the same work for many things at the same time, but not more than `max` at once. The results have the order of
/// `items`.
pub(crate) fn at_once<T: Sync, R: Send>(
    items: &[T],
    max: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let worker = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else {
                return done;
            };
            done.push((i, work(item)));
        }
    };
    let mut results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..max.min(items.len()))
            .map(|_| scope.spawn(worker))
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    results.sort_unstable_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, r)| r).collect()
}

/// Turns a VM off and deletes it.
pub fn destroy(proxmox: &Proxmox, vmid: i64) -> anyhow::Result<()> {
    destroy_within(proxmox, vmid, Duration::from_secs(5 * 60))
}

fn destroy_within(proxmox: &Proxmox, vmid: i64, max: Duration) -> anyhow::Result<()> {
    let end = Instant::now() + max;
    let mut vm = proxmox::find_vm(proxmox, vmid)?;
    // Proxmox refuses to touch a VM while it is being cloned, for example after a deploy was stopped
    while !vm.lock.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_secs(2));
        vm = proxmox::find_vm(proxmox, vmid)?;
    }
    if vm.is_running() {
        tracing::debug!("Stopping VM {vmid} before destruction...");
        vm.run(Method::POST, "/status/stop", None, Duration::from_secs(30))?;
    }
    tracing::debug!("Destroying VM {vmid}...");
    Ok(vm.delete(Duration::from_secs(5 * 60))?)
}

/// Writes the VMs that Proxmox has for a range into the database, with their addresses, and their number into `range`.
pub fn update_range_vm_data(ctx: &Ctx, range: &mut Range) -> anyhow::Result<()> {
    if range.range_id() == "ROOT" {
        return Ok(()); // it is not in the database, and must not get there
    }
    let proxmox = proxmox::client_for_user(ctx)?;
    let resources = proxmox::vms_for_pool(ctx, range.range_id())?;
    // Without its name, no VM is the router
    let router = range_config::router_vm_name(&ctx.app, range).unwrap_or_default();
    let new: &Range = range;
    let hidden = antisandbox::hidden_ids(&ctx.app.db, new)?;
    // Proxmox forgets the names of VMs on a node that is off
    let cluster = ctx.app.use_sdn();
    let off = match cluster {
        true => cluster::offline_nodes(&proxmox),
        false => Default::default(),
    };
    let names = match off.is_empty() {
        true => Default::default(),
        false => cluster::known_names(&ctx.app, new),
    };
    let vms = at_once(&resources, 16, |r| {
        let offline = off.contains(&r.node);
        let mut r = r.clone();
        if r.name.is_empty() {
            r.name = match names.get(&r.vmid) {
                Some(name) => name.clone(),
                None => format!("VM {}", r.vmid),
            };
        }
        let r = &r;
        let ip = (!offline)
            .then(|| address_in_range(&proxmox, r, new.range_number()))
            .flatten()
            // The config knows it when the VM uses force_ip, or has no guest agent any more
            .unwrap_or_else(|| {
                let hidden = hidden.contains(&r.vmid);
                range_config::ip_for_vm(&ctx.app, new, &r.name, hidden)
            });
        let mut vm = RangeVm::create();
        vm.set("proxmoxID", r.vmid)
            .set("range", new.id())
            .set("name", r.name.as_str())
            .set("ip", ip)
            .set("poweredOn", r.status == "running" && !offline)
            .set("isRouter", r.name == router)
            .set("cpu", r.maxcpu)
            .set("ram", r.maxmem / 1024 / 1024 / 1024)
            .set("node", if cluster { r.node.as_str() } else { "" })
            .set("offline", offline);
        vm
    });
    let count = replace_range_vms(&ctx.app, range.id(), vms)?;
    tracing::debug!("Updated range {} with {count} VMs", range.range_id());
    range.set("numberOfVMs", count); // the caller has the record from before
    Ok(())
}

/// The first address of a VM that belongs to its range, if the guest agent says one.
fn address_in_range(proxmox: &Proxmox, vm: &Resource, range_number: i64) -> Option<String> {
    #[derive(Deserialize)]
    struct Answer {
        result: Vec<Interface>,
    }
    let path = format!(
        "/nodes/{}/qemu/{}/agent/network-get-interfaces",
        vm.node, vm.vmid
    );
    let interfaces = match proxmox.get::<Answer>(&path) {
        Ok(answer) => answer.result,
        Err(e) => {
            tracing::debug!(
                "Could not get agent network interfaces for VM {}: {e}",
                vm.name
            );
            return None;
        }
    };
    let network = format!("10.{range_number}.0.0/16");
    interfaces
        .iter()
        .flat_map(|i| &i.ip_addresses)
        .find(|a| crate::remote::range_owns_address(&network, &a.ip_address))
        .and_then(|a| a.ip_address.parse::<IpAddr>().ok())
        .map(|a| a.to_canonical().to_string())
}

/// Swaps the stored VMs of a range in one transaction. Requests at the same time would otherwise add every VM more than
/// once, or read the list while it is empty.
fn replace_range_vms(app: &App, range_record: &str, vms: Vec<RangeVm>) -> DbResult<i64> {
    app.db.transaction(|db| {
        db.sql()
            .execute("DELETE FROM vms WHERE `range` = ?", [range_record])?;
        let mut count = 0;
        for mut vm in vms {
            match db.save(&mut vm) {
                Ok(()) => count += 1,
                Err(e) => tracing::error!("Unable to add VM {} to database: {e}", vm.name()),
            }
        }
        // Only update the VM count here. Polling endpoints call this while deploys are running; saving the whole range
        // record can overwrite a concurrent state transition such as DEPLOYING -> SUCCESS with a stale value.
        db.sql().execute(
            "UPDATE ranges SET numberOfVMs = ? WHERE id = ?",
            (count, range_record),
        )?;
        Ok(count)
    })
}

const UNKNOWN: &str = "N/A";

#[derive(Clone, Debug, PartialEq)]
pub struct VmDetails {
    pub os_version: String,
    pub license_status: String,
    pub last_update: String,
}

/// What the guest agents of the VMs of a range know, by VM ID. A VM that is off or has no agent gets `N/A`.
pub fn fetch_details(ctx: &Ctx, range_id: &str) -> HashMap<i64, VmDetails> {
    let vms = proxmox::client_for_user(ctx)
        .map_err(anyhow::Error::from)
        .and_then(|p| Ok((p, proxmox::vms_for_pool(ctx, range_id)?)));
    let (proxmox, vms) = match vms {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!("no details of the VMs of {range_id}: {e:#}");
            return HashMap::new();
        }
    };
    at_once(&vms, 8, |r| (r.vmid, details(&proxmox, r)))
        .into_iter()
        .collect()
}

fn details(proxmox: &Proxmox, resource: &Resource) -> VmDetails {
    let mut details = VmDetails {
        os_version: UNKNOWN.into(),
        license_status: UNKNOWN.into(),
        last_update: UNKNOWN.into(),
    };
    if resource.status != "running" {
        return details;
    }
    let Ok(vm) = proxmox.vm(&resource.node, resource.vmid) else {
        return details;
    };
    let Ok(os) = vm.os_info() else {
        return details;
    };
    if os.id.eq_ignore_ascii_case("mswindows") || os.name.to_lowercase().contains("windows") {
        let ask = |command: &[&str]| ask_windows(&vm, command);
        let powershell = |command| ask(&["powershell", "-Command", command]);
        if let Some(text) = powershell("(Get-CimInstance Win32_OperatingSystem).Caption") {
            details.os_version = text;
        }
        let license = [
            "cscript",
            "/nologo",
            r"C:\Windows\system32\slmgr.vbs",
            "/dlv",
        ];
        if let Some(text) = ask(&license).and_then(|t| license_status(&t)) {
            details.license_status = text;
        }
        if let Some(text) = powershell(
            "(Get-HotFix | Sort-Object InstalledOn -Descending | Select-Object -First 1).InstalledOn.ToString('yyyy-MM-dd')",
        ) {
            details.last_update = text;
        }
    } else if !os.pretty_name.is_empty() {
        details.os_version = os.pretty_name;
    } else {
        details.os_version = format!("{} {}", os.name, os.version).trim().into();
    }
    details
}

fn ask_windows(vm: &Vm, command: &[&str]) -> Option<String> {
    let result = vm.exec(command, Duration::from_secs(15)).ok()?;
    let text = result.out_data.trim();
    (result.exit_code == 0 && !text.is_empty()).then(|| text.to_owned())
}

/// Makes one line of what `slmgr.vbs /dlv` says: `Licensed (42 days, 1 rearms)`.
fn license_status(output: &str) -> Option<String> {
    let value = |name: &str| {
        let mut line = output.lines().filter_map(|l| l.trim().strip_prefix(name));
        line.next_back().map(str::trim).filter(|v| !v.is_empty())
    };
    let status = value("License Status:")?;
    // "60204 minute(s) (42 day(s))"
    let days = value("Timebased activation expiration:")
        .and_then(|v| v.split_once(" day"))
        .and_then(|(before, _)| before.rsplit_once('('))
        .map(|(_, days)| format!("{} days", days.trim()));
    let rearms = value("Remaining Windows rearm count:").map(|n| format!("{n} rearms"));
    let more: Vec<_> = days.into_iter().chain(rearms).collect();
    Some(if more.is_empty() {
        status.into()
    } else {
        format!("{status} ({})", more.join(", "))
    })
}

pub fn destroy_vm(ctx: &Ctx) -> Answer {
    let vmid = ctx
        .param("vmID")
        .parse::<i64>()
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "Invalid VMID: must be a number"))?;
    // Proxmox checks whether the user may do it
    let proxmox = proxmox::client_for_user(ctx).map_err(failed("Unable to get proxmox client"))?;
    destroy_within(&proxmox, vmid, Duration::from_secs(90))
        .map_err(failed("Unable to destroy VM"))?;
    ok(format!("VM {vmid} destroyed successfully"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn many_at_once_in_order() {
        let running = AtomicUsize::new(0);
        let items: Vec<_> = (0..20).collect();
        let done = at_once(&items, 4, |i| {
            assert!(running.fetch_add(1, Ordering::SeqCst) < 4);
            std::thread::sleep(Duration::from_millis(2));
            running.fetch_sub(1, Ordering::SeqCst);
            i * 2
        });
        assert_eq!(done, (0..20).map(|i| i * 2).collect::<Vec<_>>());
        assert!(at_once(&[] as &[i32], 4, |i| *i).is_empty());
    }

    #[test]
    fn range_vms_are_replaced_at_once() {
        let t = testing::app("");
        let mut range = t.range("ALI", 2);
        let list = || -> Vec<RangeVm> {
            let vm = |(i, name): (i64, &str)| {
                let mut vm = RangeVm::create();
                vm.set("name", name)
                    .set("proxmoxID", 101 + i)
                    .set("range", range.id());
                vm
            };
            (0..)
                .zip(["ALI-router", "ALI-web01", "ALI-web02"])
                .map(vm)
                .collect()
        };
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    assert_eq!(replace_range_vms(&t, range.id(), list()).unwrap(), 3);
                    assert_eq!(RangeVm::all(&t.db).unwrap().len(), 3);
                });
            }
        });
        // A deployment that ends in the meantime keeps its state
        range.set("rangeState", "SUCCESS");
        t.db.save(&mut range).unwrap();
        replace_range_vms(&t, range.id(), Vec::new()).unwrap();
        let after = Range::by_id(&t.db, range.id()).unwrap().unwrap();
        assert_eq!((after.number_of_vms(), after.range_state()), (0, "SUCCESS"));
    }

    #[test]
    fn windows_licenses() {
        let text = "Name: Windows\r\nLicense Status: Licensed\r\n\
            Timebased activation expiration: 60204 minute(s) (42 day(s))\r\nRemaining Windows rearm count: 1\r\n";
        assert_eq!(
            license_status(text).as_deref(),
            Some("Licensed (42 days, 1 rearms)")
        );
        assert_eq!(
            license_status("License Status: Notification").as_deref(),
            Some("Notification")
        );
        assert_eq!(license_status("Error"), None);
    }
}
