//! Anti-sandbox: makes Windows VMs look like real PCs, for software that behaves differently in a VM.
//!
//! The VM gets the hardware of a PC (`hardware`, `identity`), and scripts remove what belongs to a VM from Windows. At the
//! end not even the guest agent is left, so such a VM has a tag in Proxmox: its address comes from the range config, and
//! deploys leave it alone. A snapshot from before is the way back.

mod hardware;
mod identity;
mod root;
#[cfg(test)]
mod tests;
mod work;

use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, fail, failed, json, result};
use crate::models::{HiddenVm, Range, Table};
use crate::proxmox;
use crate::ranges::{DEPLOYING, DESTROYING};
use crate::{range_config, vms};
use http::StatusCode;
use lanista_core::proxmox::Resource;
use lanista_core::{Db, DbResult, Proxmox};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

pub use root::register_job;

/// The tag of these VMs in Proxmox. A rollback to a snapshot from before removes it too.
pub const TAG: &str = "antisandbox";
const SNAPSHOT: &str = "lanista_before_antisandbox";
const WORKING: &str = "working";
const ON: &str = "on";
const ERROR: &str = "error";
/// Windows starts several times: more VMs at once are a load for the host.
const AT_ONCE: usize = 3;

pub fn is_hidden(tags: &str) -> bool {
    tags.split([';', ',', ' ']).any(|tag| tag == TAG)
}

/// The VMs of a range with their tags, which the list of a pool does not have.
fn vms_of(proxmox: &Proxmox, range: &Range) -> anyhow::Result<Vec<Resource>> {
    let mut vms = proxmox.resources("vm")?;
    vms.retain(|vm| vm.pool == range.range_id() && vm.r#type == "qemu" && !vm.template);
    Ok(vms)
}

/// The IDs of the VMs of a range that Lanista has hidden. Some may be back in an old state.
pub fn hidden_ids(db: &Db, range: &Range) -> DbResult<Vec<i64>> {
    let records = HiddenVm::select(db, "range = ? AND state = ?", &[&range.id(), &ON])?;
    Ok(records.iter().map(HiddenVm::vmid).collect())
}

/// The names of the hidden VMs of a range.
pub fn hidden_vms(app: &App, range: &Range) -> anyhow::Result<Vec<String>> {
    if hidden_ids(&app.db, range)?.is_empty() {
        return Ok(Vec::new());
    }
    // Somebody may have gone back to a snapshot from before
    let vms = vms_of(&app.root_proxmox()?, range)?;
    let hidden = vms.into_iter().filter(|vm| is_hidden(&vm.tags));
    Ok(hidden.map(|vm| vm.name).collect())
}

/// Is a VM of the range being changed now?
pub fn is_working(db: &Db, range: &Range) -> DbResult<bool> {
    let working = HiddenVm::select(db, "range = ? AND state = ?", &[&range.id(), &WORKING])?;
    Ok(!working.is_empty())
}

/// What was interrupted by a restart of the service does not go on.
pub fn reconcile_at_start(app: &App) -> anyhow::Result<()> {
    for mut vm in HiddenVm::select(&app.db, "state = ?", &[&WORKING])? {
        vm.set("state", ERROR).set("hardware", "").set(
            "error",
            "Lanista was restarted while it worked on this VM. Turn anti-sandbox off to go back to the state from before.",
        );
        app.db.save(&mut vm)?;
    }
    Ok(())
}

#[derive(Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Enable {
    /// Names or IDs.
    machines: Vec<String>,
    profile: String,
    /// Who Windows is registered to.
    owner: String,
    organization: String,
    drop_files: bool,
    browser_data: bool,
}

impl Default for Enable {
    fn default() -> Self {
        Self {
            machines: Vec::new(),
            profile: identity::PROFILES[0].name.into(),
            owner: String::new(),
            organization: String::new(),
            drop_files: false,
            browser_data: false,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Disable {
    machines: Vec<String>,
}

/// A VM of the range with what is known about it here.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Machine {
    name: String,
    #[serde(rename = "proxmoxID")]
    id: i64,
    /// `off`, `working`, `on` or `error`.
    state: String,
    step: String,
    error: String,
    profile: String,
    /// What software in the VM can still notice.
    remaining: Value,
    /// What did not work, but was not important enough to stop.
    notes: Value,
}

fn machines(app: &App, range: &Range, vms: &[Resource]) -> anyhow::Result<Vec<Machine>> {
    let records = HiddenVm::select(&app.db, "range = ?", &[&range.id()])?;
    let router = range_config::router_vm_name(app, range).unwrap_or_default();
    // The VM is gone, or somebody went back to a snapshot from before
    let (records, old): (Vec<_>, Vec<_>) = records.into_iter().partition(|record| {
        let vm = vms.iter().find(|vm| vm.vmid == record.vmid());
        vm.is_some_and(|vm| vm.name == record.vm() && (record.state() != ON || is_hidden(&vm.tags)))
    });
    for record in old.iter().filter(|r| r.state() != WORKING) {
        app.db.delete(record)?;
    }
    let mut machines: Vec<_> = vms
        .iter()
        .filter(|vm| vm.name != router)
        .map(|vm| {
            let record = records.iter().find(|r| r.vmid() == vm.vmid);
            let list = |value: Option<&Value>| value.filter(|v| v.is_array()).cloned();
            Machine {
                name: vm.name.clone(),
                id: vm.vmid,
                state: match record {
                    Some(record) => record.state().into(),
                    None if is_hidden(&vm.tags) => ON.into(),
                    None => "off".into(),
                },
                step: record.map(|r| r.step().into()).unwrap_or_default(),
                error: record.map(|r| r.error().into()).unwrap_or_default(),
                profile: record.map(|r| r.profile().into()).unwrap_or_default(),
                remaining: list(record.map(HiddenVm::remaining)).unwrap_or_else(|| json!([])),
                notes: list(record.map(HiddenVm::notes)).unwrap_or_else(|| json!([])),
            }
        })
        .collect();
    machines.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(machines)
}

fn read(ctx: &Ctx, range: &Range) -> Result<Vec<Machine>, ApiError> {
    let vms = vms_of(&proxmox::client_for_user(ctx)?, range)
        .map_err(failed("Unable to read the VMs of the range"))?;
    machines(&ctx.app, range, &vms).map_err(failed("Unable to read the state of the VMs"))
}

pub fn get_antisandbox(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    json(
        StatusCode::OK,
        &json!({"machines": read(ctx, &range)?, "profiles": identity::PROFILES}),
    )
}

fn conflict(message: impl Into<String>) -> ApiError {
    fail(StatusCode::CONFLICT, message)
}

fn check_range(app: &App, range: &Range) -> Result<(), ApiError> {
    if range.testing_enabled() {
        return Err(conflict(
            "The range is in testing mode: its end would undo the change. Stop testing first",
        ));
    }
    if [DEPLOYING, DESTROYING].contains(&range.range_state()) {
        return Err(conflict("Wait until the deploy of the range is finished"));
    }
    if is_working(&app.db, range)? {
        return Err(conflict(
            "Other VMs of this range are being changed: wait until they are finished",
        ));
    }
    Ok(())
}

/// The wanted VMs. Every name must fit.
fn choose(all: Vec<Machine>, wanted: &[String]) -> Result<Vec<Machine>, ApiError> {
    let bad_request = |message: String| fail(StatusCode::BAD_REQUEST, message);
    if wanted.is_empty() {
        return Err(bad_request("machines: name at least one VM".into()));
    }
    let fits = |vm: &Machine, name: &String| {
        vm.name.eq_ignore_ascii_case(name) || vm.id.to_string() == *name
    };
    if let Some(name) = wanted
        .iter()
        .find(|name| !all.iter().any(|vm| fits(vm, name)))
    {
        return Err(bad_request(format!(
            "{name} is not a VM of this range (the router cannot be changed)"
        )));
    }
    let chosen = all
        .into_iter()
        .filter(|vm| wanted.iter().any(|name| fits(vm, name)));
    Ok(chosen.collect())
}

pub fn enable_antisandbox(ctx: &Ctx) -> Answer {
    let bad_request = |message: String| fail(StatusCode::BAD_REQUEST, message);
    let range = ctx.range()?;
    let body: Enable = ctx.valid_json()?;
    let Some(profile) = identity::find(&body.profile) else {
        let known: Vec<_> = identity::PROFILES.iter().map(|p| p.name).collect();
        return Err(bad_request(format!(
            "profile: use one of {}",
            known.join(", ")
        )));
    };
    for (name, text) in [("owner", &body.owner), ("organization", &body.organization)] {
        if text.chars().count() > 60 || text.chars().any(char::is_control) {
            return Err(bad_request(format!("{name}: use at most 60 characters")));
        }
    }
    check_range(&ctx.app, &range)?;
    let chosen = choose(read(ctx, &range)?, &body.machines)?;
    if let Some(vm) = chosen.iter().find(|vm| vm.state == ON) {
        return Err(conflict(format!("{} is hidden already", vm.name)));
    }
    if let Some(vm) = chosen
        .iter()
        .find(|vm| vm.state == ERROR && !vm.step.is_empty())
    {
        return Err(conflict(format!(
            "{} is not in its old state yet: turn anti-sandbox off for it first",
            vm.name
        )));
    }
    let proxmox = proxmox::client_for_user(ctx)?;
    for vm in &chosen {
        work::check(&proxmox, vm.id, profile, 1)
            .map_err(|e| bad_request(format!("{}: {e:#}", vm.name)))?;
    }
    // Two requests at the same time must not both start
    let records = ctx
        .app
        .db
        .transaction(|db| -> Result<Vec<HiddenVm>, ApiError> {
            let range = Range::by_id(db, range.id())?
                .ok_or_else(|| fail(StatusCode::NOT_FOUND, "The range does not exist any more"))?;
            check_range(&ctx.app, &range)?;
            let mut records = Vec::new();
            for vm in &chosen {
                if let Some(old) = HiddenVm::select(db, "vmid = ?", &[&vm.id])?.first() {
                    db.delete(old)?;
                }
                let mut record = HiddenVm::create();
                record
                    .set("range", range.id())
                    .set("vmid", vm.id)
                    .set("vm", vm.name.as_str())
                    .set("state", WORKING)
                    .set("step", "waiting")
                    .set("profile", body.profile.as_str())
                    .set("seed", rand::rng().random_range(1..i64::from(i32::MAX)));
                db.save(&mut record).map_err(failed("Unable to save"))?;
                records.push(record);
            }
            Ok(records)
        })?;
    let names: Vec<_> = chosen.iter().map(|vm| vm.name.clone()).collect();
    let app: Arc<App> = ctx.app.clone();
    std::thread::Builder::new()
        .name("antisandbox".into())
        .spawn(move || {
            vms::at_once(&records, AT_ONCE, |record| {
                work::hide(&app, &proxmox, record, &body)
            });
        })
        .map_err(failed("Unable to start"))?;
    result(
        StatusCode::ACCEPTED,
        format!("Hiding {}. This takes a few minutes", names.join(", ")),
    )
}

pub fn disable_antisandbox(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    let body: Disable = ctx.valid_json()?;
    check_range(&ctx.app, &range)?;
    let chosen = choose(read(ctx, &range)?, &body.machines)?;
    if let Some(vm) = chosen.iter().find(|vm| vm.state == "off") {
        return Err(conflict(format!("{} is not hidden", vm.name)));
    }
    let proxmox = proxmox::client_for_user(ctx)?;
    let results = vms::at_once(&chosen, AT_ONCE, |vm| work::back(&proxmox, vm.id, true));
    let mut errors = Vec::new();
    for (vm, result) in chosen.iter().zip(results) {
        match result {
            Err(e) => errors.push(format!("{}: {e:#}", vm.name)),
            Ok(()) => {
                for record in HiddenVm::select(&ctx.app.db, "vmid = ?", &[&vm.id])? {
                    ctx.app.db.delete(&record)?;
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, errors.join("\n")));
    }
    let names: Vec<_> = chosen.iter().map(|vm| vm.name.as_str()).collect();
    result(
        StatusCode::OK,
        format!(
            "Back in the state from before anti-sandbox: {}",
            names.join(", ")
        ),
    )
}
