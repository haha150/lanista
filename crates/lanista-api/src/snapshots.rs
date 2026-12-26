//! Snapshots.

use crate::access::vms_for_range;
use crate::dto::{
    GetSnapshotsResponse, GetSnapshotsResponseErrorsItem as Failure,
    GetSnapshotsResponseSnapshotsItem as Snapshot, SnapshotsTakeRequest,
};
use crate::http::{Answer, ApiError, Ctx, fail, failed, json};
use crate::{clock, proxmox, vms};
use http::StatusCode;
use lanista_core::Proxmox;
use lanista_core::proxmox::{PveResult, Vm};
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;
use std::time::Duration;

/// Saving the memory of a large VM is the slowest action.
const MAX: Duration = Duration::from_secs(10 * 60);
/// How many VMs at once: snapshots are a load for the storage.
const AT_ONCE: usize = 4;

/// The rule of Proxmox. The name becomes part of an API path, so it is checked here too.
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_-]{1,39}$").expect("a correct pattern"));

struct Target {
    id: i64,
    /// Only known when it is the whole range.
    name: String,
}

impl Target {
    fn failure(&self, error: String) -> Failure {
        Failure {
            vmid: self.id,
            vmname: self.name.clone(),
            error,
        }
    }
}

/// The given VMs, or every VM of the range when none are given.
fn targets(ctx: &Ctx, ids: &[i64]) -> Result<Vec<Target>, ApiError> {
    let mut range = ctx.range()?;
    if !ids.is_empty() {
        let target = |id: &i64| Target {
            id: *id,
            name: String::new(),
        };
        return Ok(ids.iter().map(target).collect());
    }
    if let Err(e) = vms::update_range_vm_data(ctx, &mut range) {
        tracing::warn!("cannot read the VMs of range {}: {e:#}", range.range_id());
    }
    let vms = vms_for_range(&ctx.app, &range).map_err(failed("Unable to get VMs for range"))?;
    let known = vms.iter().filter(|vm| vm.proxmox_id() != 0);
    Ok(known
        .map(|vm| Target {
            id: vm.proxmox_id(),
            name: vm.name().into(),
        })
        .collect())
}

pub fn get_snapshots(ctx: &Ctx) -> Answer {
    let proxmox = proxmox::client_for_user(ctx)?;
    let mut answer = GetSnapshotsResponse::default();
    let mut ids = Vec::new();
    let list = ctx.query("vmids");
    for id in list.split(',').filter(|_| !list.is_empty()) {
        match id.parse::<i64>() {
            Ok(id) => ids.push(id),
            Err(_) => answer.errors.push(Failure {
                error: format!("Invalid VM ID: {id}"),
                ..Default::default()
            }),
        }
    }
    if ids.is_empty() && !list.is_empty() {
        return json(StatusCode::OK, &answer); // nothing valid: that does not mean the whole range
    }
    let read = |target: &Target| -> Result<Vec<Snapshot>, Failure> {
        let vm = proxmox::find_vm(&proxmox, target.id)
            .map_err(|e| target.failure(format!("Error getting VM info: {e:#}")))?;
        let snapshots = vm
            .snapshots()
            .map_err(|e| target.failure(format!("Error getting snapshots: {e}")))?;
        let item = |s: lanista_core::proxmox::Snapshot| Snapshot {
            name: s.name,
            includes_ram: s.vmstate,
            description: s.description,
            snaptime: s.snaptime,
            parent: s.parent,
            vmid: target.id,
            vmname: vm.name.clone(),
        };
        Ok(snapshots.into_iter().map(item).collect())
    };
    for result in vms::at_once(&targets(ctx, &ids)?, AT_ONCE, read) {
        match result {
            Ok(snapshots) => answer.snapshots.extend(snapshots),
            Err(e) => answer.errors.push(e),
        }
    }
    json(StatusCode::OK, &answer)
}

/// Takes, rolls back or removes a snapshot. Goes on with the other VMs when one of them fails.
fn change(
    ctx: &Ctx,
    action: impl Fn(&Vm, &SnapshotsTakeRequest) -> PveResult<()> + Sync,
) -> Answer {
    #[derive(Default, Serialize)]
    struct Answer {
        #[serde(skip_serializing_if = "Vec::is_empty")]
        success: Vec<i64>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        errors: Vec<Failure>,
    }
    let bad_request = |message: String| fail(StatusCode::BAD_REQUEST, message);
    let body: SnapshotsTakeRequest = ctx
        .json()
        .map_err(|e| bad_request(format!("Invalid request: {e}")))?;
    if !NAME.is_match(&body.name) {
        return Err(bad_request(
            "A snapshot name starts with a letter, has 2 to 40 characters, and only uses letters, digits, '_' and '-'".into(),
        ));
    }
    let proxmox: Proxmox = proxmox::client_for_user(ctx)?;
    let targets = targets(ctx, &body.vmids)?;
    let work = |target: &Target| -> anyhow::Result<()> {
        let vm = proxmox::find_vm(&proxmox, target.id)?;
        Ok(action(&vm, &body)?)
    };
    let mut answer = Answer::default();
    for (target, result) in targets.iter().zip(vms::at_once(&targets, AT_ONCE, work)) {
        match result {
            Ok(()) => answer.success.push(target.id),
            Err(e) => answer.errors.push(target.failure(format!("{e:#}"))),
        }
    }
    json(StatusCode::OK, &answer)
}

pub fn create_snapshot(ctx: &Ctx) -> Answer {
    change(ctx, |vm, body| {
        vm.take_snapshot(&body.name, &body.description, body.include_ram, MAX)
    })
}

pub fn rollback_snapshot(ctx: &Ctx) -> Answer {
    change(ctx, |vm, body| clock::rollback(vm, &body.name, MAX))
}

pub fn remove_snapshot(ctx: &Ctx) -> Answer {
    change(ctx, |vm, body| vm.delete_snapshot(&body.name, MAX))
}

#[cfg(test)]
mod tests {
    use crate::proxmox::pretend;
    use serde_json::json;

    #[test]
    fn snapshots_of_a_range() {
        let vms = json!([{"type": "qemu", "vmid": 101, "name": "web", "node": "pve"},
            {"type": "qemu", "vmid": 102, "name": "db", "node": "pve"}]);
        let pve = pretend::start(move |what, _| {
            Ok(match what {
                "GET /cluster/resources?type=vm" => vms.clone(),
                "GET /pools/?poolid=ALI&type=qemu" => json!([{"members": vms}]),
                "GET /nodes/pve/qemu/101/status/current" => json!({"vmid": 101, "name": "web"}),
                "GET /nodes/pve/qemu/101/snapshot" => {
                    json!([{"name": "clean", "vmstate": 1, "snaptime": 5}, {"name": "current"}])
                }
                "GET /nodes/pve/qemu/102/snapshot" => return Err("busy".into()),
                w if w.starts_with("GET") => json!({}),
                w if w.contains("/102/") => json!("UPID:pve:0:0:0:x:102:FAILED_no_space:"),
                _ => json!("UPID:pve:0:0:0:x:101:u:"),
            })
        });
        let t = pve.app("");
        let (_, key) = t.user("ALI", 2, false);
        let call = |method: &str, path: &str, body| t.call(method, path, &key, body).1;

        let list = call("GET", "/snapshots/list", json!(null));
        assert_eq!(
            list["snapshots"][0],
            json!({"name": "clean", "includesRAM": true, "snaptime": 5, "vmid": 101, "vmname": "web"})
        );
        assert_eq!(list["snapshots"].as_array().unwrap().len(), 2);
        assert_eq!(list["errors"][0]["vmname"], "db");
        assert_eq!(
            call("GET", "/snapshots/list?vmids=x", json!(null)),
            json!({"errors": [{"vmid": 0, "error": "Invalid VM ID: x"}]})
        );

        for name in ["", "a", "1a", "a/../b", "a b", &"a".repeat(41)] {
            let (status, _) = t.call("POST", "/snapshots/rollback", &key, json!({"name": name}));
            assert_eq!(status, 400, "{name}");
        }
        assert!(pve.changes().is_empty());

        assert_eq!(
            call(
                "POST",
                "/snapshots/create",
                json!({"name": "s1", "includeRAM": true})
            ),
            json!({"success": [101], "errors": [{"vmid": 102, "vmname": "db",
                "error": "task UPID:pve:0:0:0:x:102:FAILED_no_space: (x 102 on pve) failed: no space"}]})
        );
        let mut changes = pve.changes();
        changes.sort();
        assert_eq!(
            changes[0],
            r#"POST /nodes/pve/qemu/101/snapshot {"description":"","snapname":"s1","vmstate":1}"#
        );
        let one = json!({"name": "before_test-2", "vmids": [101]});
        for path in ["rollback", "remove"] {
            let answer = call("POST", &format!("/snapshots/{path}"), one.clone());
            assert_eq!(answer, json!({"success": [101]}));
        }
        assert_eq!(
            pve.changes()[2..],
            [
                "POST /nodes/pve/qemu/101/snapshot/before_test-2/rollback",
                "DELETE /nodes/pve/qemu/101/snapshot/before_test-2"
            ]
        );
        for path in ["rollback", "remove"] {
            let body = json!({"name": "s1", "vmids": [102]});
            let answer = call("POST", &format!("/snapshots/{path}"), body);
            let error = answer["errors"][0]["error"].as_str().unwrap();
            assert!(error.ends_with("failed: no space"), "{path}: {answer}");
            assert!(answer.get("success").is_none(), "{path}: {answer}");
        }
    }
}
