//! Ranges.

use crate::access::vms_for_range;
use crate::app::App;
use crate::cluster;
use crate::deploy_targets::{self, Targets};
use crate::http::{Answer, ApiError, Caller, Ctx, Response, fail, failed, json, ok, result};
use crate::middleware::admin_endpoint_error;
use crate::models::{Range, Table, User};
use crate::range_access::{self, RouterPoweredOff};
use crate::range_config_write::write_range_config;
use crate::testing_mode::is_template;
use crate::{
    ansible, antisandbox, blueprints, default_range, dto, expiry, files, logs, network, processes,
    provisioning, proxmox, quotas, range_config, records, schedule, vms,
};
use anyhow::{Context, ensure};
use chrono::Utc;
use http::StatusCode;
use lanista_core::record::format_time;
use lanista_core::{DbError, DbResult, Proxmox};
use parking_lot::{Condvar, Mutex};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub(crate) const DEPLOYING: &str = "DEPLOYING";
pub(crate) const DESTROYING: &str = "DESTROYING";
const ERROR: &str = "ERROR";
const ABORTED: &str = "ABORTED";

const TAGS: &[&str] = &[
    "all",
    "access-control",
    "additional-tools",
    "allow-share-access",
    "assign-ip",
    "bootstrap-auth",
    "links",
    "tailscale",
    "custom-choco",
    "custom-groups",
    "dcs",
    "debug",
    "dns-rewrites",
    "domain-join",
    "install-office",
    "install-visual-studio",
    "linux-packages",
    "network",
    "share",
    "sysprep",
    "user-defined-roles",
    "vm-deploy",
    "windows",
];

/// What may be a range ID: the name of a pool in Proxmox, without the slashes of pools in pools, because it is also the
/// name of a directory.
static POOL_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_\-]*$").expect("a correct pattern"));

fn conflict(message: impl Into<String>) -> ApiError {
    fail(StatusCode::CONFLICT, message)
}

fn bad_request(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

/// Reads yes or no as Go does; an empty text is no.
fn parse_bool(text: &str, message: &str) -> Result<bool, ApiError> {
    match text {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Ok(true),
        "" | "0" | "f" | "F" | "false" | "FALSE" | "False" => Ok(false),
        _ => Err(bad_request(message)),
    }
}

/// Changes the record of a range as it is now in the database: ours may be older than what others have written.
fn update(app: &App, range: &Range, change: impl FnOnce(&mut Range)) -> DbResult<()> {
    app.db.transaction(|db| {
        let mut now = Range::by_id(db, range.id())?.ok_or_else(|| {
            DbError::Other(format!(
                "range {} does not exist any more",
                range.range_id()
            ))
        })?;
        change(&mut now);
        db.save(&mut now)
    })
}

fn set_state(app: &App, range: &Range, state: &str) -> DbResult<()> {
    update(app, range, |r| {
        r.set("rangeState", state);
    })
}

/// The ranges that this service is deploying now, by the ID of their record.
#[derive(Default)]
struct Deployments {
    running: Mutex<Vec<String>>,
    ended: Condvar,
}

/// Exists as long as a deployment. When it ends without having written a new state, because it did not start or
/// because of a mistake in the code, that is an error.
struct Deployment {
    app: Arc<App>,
    range: String,
    started: String,
}

impl Deployment {
    fn new(app: &Arc<App>, range: &Range) -> Self {
        let deployments = app.state::<Deployments>();
        deployments.running.lock().push(range.id().into());
        Self {
            app: app.clone(),
            range: range.id().into(),
            started: range.get_str("lastDeployment").into(),
        }
    }
}

impl Drop for Deployment {
    fn drop(&mut self) {
        // The time tells whether it is still ours, and not one that somebody else has started since
        let changed = self.app.db.sql().execute(
            "UPDATE ranges SET rangeState = ? WHERE id = ? AND rangeState = ? AND lastDeployment = ?",
            [ERROR, &self.range, DEPLOYING, &self.started],
        );
        if let Err(e) = changed {
            tracing::error!("cannot write the state of a range: {e}");
        }
        let deployments = self.app.state::<Deployments>();
        let mut running = deployments.running.lock();
        if let Some(i) = running.iter().position(|r| *r == self.range) {
            running.swap_remove(i);
        }
        deployments.ended.notify_all();
    }
}

impl Deployments {
    #[cfg(test)]
    fn has(&self, range: &Range) -> bool {
        self.running.lock().iter().any(|r| r == range.id())
    }

    fn wait_for_end(&self, range: &Range, max: Duration) {
        let mut running = self.running.lock();
        self.ended.wait_while_for(
            &mut running,
            |running| running.iter().any(|r| r == range.id()),
            max,
        );
    }
}

/// Stops a running deployment. Was there one?
pub fn stop_deploy(app: &App, range: &Range) -> anyhow::Result<bool> {
    let deployments = app.state::<Deployments>();
    // Only the database knows about a deployment of the other service
    let deploying = || -> DbResult<bool> {
        let now = Range::by_id(&app.db, range.id())?;
        Ok(now.is_some_and(|r| r.range_state() == DEPLOYING))
    };
    let mut pids = processes::of_range(app, range.range_id())?;
    // It may have started only now, and Ansible does not run yet
    let end = Instant::now() + Duration::from_secs(5);
    while pids.is_empty() && deploying()? && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
        pids = processes::of_range(app, range.range_id())?;
    }
    if pids.is_empty() {
        return Ok(false);
    }
    // Before its processes end, so that the deployment counts as aborted and not as failed. Ansible also runs for other
    // things, and those do not change the state
    let mut was_deploying = false;
    update(app, range, |r| {
        was_deploying = r.range_state() == DEPLOYING;
        if was_deploying {
            r.set("rangeState", ABORTED);
        }
    })?;
    let seconds = Duration::from_secs;
    processes::terminate_range(app, range.range_id(), seconds(10), seconds(5))?;
    // It still writes its log and state; what comes next must not be overwritten by that
    deployments.wait_for_end(range, seconds(10));
    if was_deploying {
        crate::log_history::wait_for_end(app, range.id(), seconds(10))?;
    }
    Ok(true)
}

/// Corrects ranges that say they are being deployed since before the server started.
pub fn reconcile_at_start(app: &App) -> anyhow::Result<()> {
    let stuck = Range::select(
        &app.db,
        "rangeState IN (?, ?) ORDER BY updated DESC",
        &[&DEPLOYING, &DESTROYING],
    )
    .context("query in-flight ranges")?;
    for mut range in stuck {
        let old = range.range_state().to_owned();
        // Some VMs may be left: with ERROR, the user sees that they have to destroy the range again
        let new = if old == DEPLOYING { ABORTED } else { ERROR };
        range.set("rangeState", new);
        match app.db.save(&mut range) {
            Ok(()) => tracing::warn!("Reconciled range {}: {old} -> {new}", range.range_id()),
            Err(e) => tracing::error!("Failed to reconcile range {}: {e}", range.range_id()),
        }
    }
    Ok(())
}

pub fn deploy_range(ctx: &Ctx) -> Answer {
    let body: dto::DeployRangeRequest = ctx
        .json()
        .map_err(|e| bad_request(format!("Invalid request: {e}")))?;
    let tags = if body.tags.is_empty() {
        "all"
    } else {
        body.tags.as_str()
    };
    if let Some(tag) = tags.split(',').find(|t| !TAGS.contains(t)) {
        return Err(bad_request(format!(
            "The tag '{tag}' does not exist on the Lanista server"
        )));
    }
    // Ansible reads what follows an @ from a file, and runs what is in a template
    if body
        .limit
        .split([',', ':'])
        .any(|p| p.trim().starts_with('@'))
        || is_template(&body.limit)
    {
        return Err(bad_request("limit: use the names of VMs or groups"));
    }
    let mut range = ctx.range()?;
    let check = |range: &Range| {
        let message = match range.range_state() {
            _ if body.force => return Ok(()),
            DEPLOYING => {
                "The range has an active deployment running. Try `range abort` to stop the deployment or run with --force if you really want to try a deploy"
            }
            DESTROYING => {
                "The range is currently being destroyed. Wait for it to finish or run with --force if you really want to try a deploy"
            }
            _ if range.testing_enabled() => {
                "Testing enabled; deploy requires internet access to succeed; run with --force if you really want to try a deploy with testing enabled"
            }
            _ if antisandbox::is_working(&ctx.app.db, range)? => {
                "Anti-sandbox is changing a VM of this range. Wait until `antisandbox status` says that it is finished"
            }
            // The new VMs would be deleted right after the deploy
            _ if range.expires_at().is_some_and(|t| t <= Utc::now()) => {
                "The end date of this range is reached, and Lanista deletes its VMs. Remove the date first with `range expire off`, or set a new one"
            }
            _ => return Ok(()),
        };
        Err(conflict(message))
    };
    check(&range)?;

    let (app, user) = (&ctx.app, ctx.user()?);
    let defaults = ansible::merged_defaults(
        &app.path("ansible/server-config.yml"),
        &range_config::path(app, range.range_id()),
    );
    ansible::cert_auth_enabled(&defaults)
        .map_err(|e| fail(StatusCode::FORBIDDEN, format!("{e:#}")))?;

    let caller = ctx.caller()?.with_range(&range);
    let installed = ansible::InstalledNames::new(&caller);
    for role in body.only_roles.iter().filter(|r| !r.is_empty()) {
        if !installed.has_role(role)? {
            return Err(bad_request(format!(
                "The role '{role}' does not exist on the Lanista server for user {}",
                user.user_id()
            )));
        }
    }
    let targets = deploy_targets(ctx, &caller, &range, &body, tags)?;
    cluster::check_vms_reachable(ctx, &range)?;
    cluster::check_targets(ctx, &range)?;
    match quotas::check_deploy(app, user, range.range_id()) {
        Err(e) => {
            return Err(bad_request(format!("Cannot check the quota: {e:#}")));
        }
        Ok(v) if !v.is_empty() => {
            return Err(fail(StatusCode::FORBIDDEN, quotas::format_violations(&v)));
        }
        Ok(_) => {}
    }

    // Checked again, because two requests at the same time must not both start one
    app.db.transaction(|db| -> Result<(), ApiError> {
        range = Range::by_id(db, range.id())?
            .ok_or_else(|| fail(StatusCode::NOT_FOUND, "The range does not exist any more"))?;
        check(&range)?;
        range
            .set("rangeState", DEPLOYING)
            .set("lastDeployment", format_time(Utc::now()));
        db.save(&mut range).map_err(failed("Error saving range"))
    })?;

    // This can take hours; the user asks for the state with another request
    let deployment = Deployment::new(app, &range);
    let (caller, tags) = (caller.with_range(&range), tags.to_owned());
    std::thread::Builder::new()
        .name("deploy".into())
        .spawn(move || {
            let _deployment = deployment;
            crate::sdn::refresh_networks(&caller.app);
            // The state and the log of the range have the result
            let _ = ansible::run_range_management(
                &caller,
                &tags,
                body.force,
                &body.only_roles,
                targets,
            );
        })
        .map_err(failed("Cannot start the deployment"))?;
    ok("Range deploy started")
}

/// Finds the VMs that a deploy is for, and refuses names that do not exist: Ansible only warns about those.
fn deploy_targets(
    ctx: &Ctx,
    caller: &Caller,
    range: &Range,
    body: &dto::DeployRangeRequest,
    tags: &str,
) -> Result<Targets, ApiError> {
    if body.limit.trim().is_empty() && body.exclude.is_empty() {
        return Ok(Targets::default());
    }
    let (app, id) = (&ctx.app, range.range_id());
    let config = if range_config::path(app, id).exists() {
        range_config::RangeConfig::of(app, id).map_err(|e| bad_request(format!("{e:#}")))?
    } else {
        range_config::RangeConfig::default()
    };
    let name = |vm: &range_config::Vm| range_config::insert_range_id(&vm.vm_name, id);
    let vms: Vec<_> = config.lanista.iter().map(name).collect();
    let router = range_config::router_vm_name(app, range)?;
    let targets = deploy_targets::resolve(&body.limit, &body.exclude, &vms, &router, id)
        .map_err(bad_request)?;
    if !targets.unknown.is_empty() {
        let output = inventory_command(ctx, range, false)?
            .arg("--list")
            .output()
            .map_err(failed("Cannot read the inventory"))?;
        let inventory: serde_json::Map<String, Value> =
            serde_json::from_slice(&output.stdout).map_err(failed("Cannot read the inventory"))?;
        let is_known = |name: &str| {
            let meta = inventory.get("_meta");
            inventory.contains_key(name) || meta.is_some_and(|m| m["hostvars"].get(name).is_some())
        };
        let mut unknown = targets.unknown.clone();
        unknown.retain(|name| !is_known(name));
        if !unknown.is_empty() {
            return Err(bad_request(format!(
                "limit: no such VM or group in this range: {}",
                unknown.join(", ")
            )));
        }
    }

    // Without its domain, a VM would fail in the middle of the deploy
    let needs_domain = |tag| ["all", "dcs", "domain-join"].contains(&tag);
    if targets.limit.is_empty() && tags.split(',').any(needs_domain) {
        let is_excluded = |vm: &range_config::Vm| targets.excluded.contains(&name(vm));
        let is_main = |vm: &range_config::Vm| vm.domain.role == "primary-dc";
        let needed = config.lanista.iter().filter(|dc| {
            let has_members = config
                .lanista
                .iter()
                .any(|vm| vm.domain.fqdn == dc.domain.fqdn && !is_main(vm) && !is_excluded(vm));
            is_main(dc) && is_excluded(dc) && has_members
        });
        let needed: Vec<_> = needed.map(name).collect();
        if !needed.is_empty() {
            let proxmox = caller.proxmox()?;
            let vms = proxmox::read_vms_for_pool(&proxmox, id)
                .map_err(failed("failed to get VMs for range"))?;
            // The state in the list of the pool can be some seconds old
            let is_on = |name: &str| {
                let vm = vms.iter().find(|vm| vm.name == name);
                vm.and_then(|vm| proxmox.vm(&vm.node, vm.vmid).ok())
                    .is_some_and(|vm| vm.status == "running")
            };
            if let Some(dc) = needed.iter().find(|dc| !is_on(dc)) {
                return Err(bad_request(format!(
                    "{dc} cannot be left out: other VMs need it for their domain, and it is not running"
                )));
            }
        }
    }
    Ok(targets)
}

pub fn abort_ansible(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    // The processes are found by the range, so admins can abort what somebody else has started
    if stop_deploy(&ctx.app, &range)? {
        return ok("Ansible process aborted");
    }
    Err(fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("no ansible process found for range {}", range.range_id()),
    ))
}

/// Deletes the VMs, the network, the files and the record of a range.
pub fn delete_range_resources(caller: &Caller, range: &Range, force: bool) -> Result<(), ApiError> {
    let (app, id) = (&caller.app, range.range_id());
    let work = || -> anyhow::Result<()> {
        ensure!(!id.is_empty(), "the range has no ID"); // its directory would be that of all ranges
        let proxmox = caller.proxmox()?;
        // Ask Proxmox which VMs there are: the count in the database can be out of date
        let vms = match proxmox::read_vms_for_pool(&proxmox, id) {
            Err(e) if pool_is_gone(&e, id) => Vec::new(),
            vms => vms.context("failed to get VMs for range")?,
        };
        ensure!(
            vms.is_empty() || force,
            "range {id} still has {} VMs",
            vms.len()
        );
        for vm in &vms {
            vms::destroy(&proxmox, vm.vmid)
                .with_context(|| format!("failed to destroy VM {}", vm.vmid))?;
        }
        if !vms.is_empty() {
            proxmox::wait_for_pool_empty(&proxmox, id, Duration::from_secs(5 * 60))
                .with_context(|| format!("failed waiting for pool {id} to become empty"))?;
        }
        proxmox::remove_pool(app, id).context("failed to remove pool")?;
        network::manage_range_network(app, id, range.range_number(), false)
            .context("failed to manage range network")?;
        remove_dir(&app.path(format!("ranges/{id}")))
            .context("failed to remove range directory")?;
        app.db
            .delete(range)
            .context("failed to delete range from database")
    };
    work().map_err(Into::into)
}

pub(crate) fn pool_is_gone(e: &anyhow::Error, id: &str) -> bool {
    format!("{e:#}").contains(&format!("pool '{id}' does not exist"))
}

fn remove_dir(path: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

pub fn delete_range(ctx: &Ctx) -> Answer {
    if !ctx.app.is_root {
        return Err(admin_endpoint_error(&ctx.app, "lanista range rm"));
    }
    let force = parse_bool(ctx.query("force"), "Invalid force parameter")?;
    proxmox::client_for_user(ctx)?;
    let mut range = ctx.range()?;
    let _lock = provisioning::lock();
    if force {
        stop_deploy(&ctx.app, &range).map_err(failed("failed to stop the running deploy"))?;
    } else {
        let message = match range.range_state() {
            DEPLOYING => "The range is being deployed. Stop it with `range abort`, or use --force",
            DESTROYING => "The VMs of the range are being destroyed. Wait for it, or use --force",
            _ => "",
        };
        if !message.is_empty() {
            return Err(conflict(message));
        }
    }
    match vms::update_range_vm_data(ctx, &mut range) {
        // Without a pool there are no VMs: an earlier try got that far
        Err(e) if pool_is_gone(&e, range.range_id()) => {}
        Err(e) => return Err(e.into()),
        Ok(()) if range.number_of_vms() > 0 && !force => {
            return Err(conflict("Range has VMs. Use --force to delete anyway"));
        }
        Ok(()) => {}
    }
    // Nobody may deploy it in the meantime
    set_state(&ctx.app, &range, DESTROYING)?;
    if let Err(e) = delete_range_resources(&ctx.caller()?, &range, force) {
        if let Err(e) = set_state(&ctx.app, &range, ERROR) {
            tracing::error!("cannot write the state of {}: {e}", range.range_id());
        }
        return Err(e);
    }
    ok(format!("Range {} deleted", range.range_id()))
}

pub fn delete_range_vms(ctx: &Ctx) -> Answer {
    let (app, id) = (&ctx.app, ctx.param("rangeID"));
    let range = Range::find(&app.db, "rangeID", id)?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("Range {id} not found")))?;
    // The range comes from the path, so the middleware has not checked it
    if !ctx.caller_is_admin() && !ctx.has_range_access(range.range_number()) {
        let user = ctx.user()?.user_id();
        let message = format!("User {user} does not have access to range {id}");
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    let proxmox = proxmox::client_for_user(ctx)?;
    let all = parse_bool(ctx.query("all"), "Invalid all parameter")?;
    let kept = if all {
        Vec::new()
    } else {
        kept_vms(app, &proxmox, &range)?
    };
    if !kept.is_empty() && range.testing_enabled() {
        return Err(conflict(format!(
            "The range is in testing mode and has VMs to keep: {}. Stop testing first, or use --all to delete them too",
            kept.join(", ")
        )));
    }
    // A running deploy would make new VMs while the old ones are deleted
    stop_deploy(app, &range).map_err(failed("failed to stop the running deploy"))?;
    set_state(app, &range, DESTROYING)?;
    destroy_vms_and_finish(app, &proxmox, &range, &kept)?;
    if kept.is_empty() {
        return ok("Range VMs Destroyed");
    }
    ok(format!("Range VMs Destroyed. Kept: {}", kept.join(", ")))
}

/// The VMs with `keep: true` that exist, and the router, without which they have no network.
fn kept_vms(app: &App, proxmox: &Proxmox, range: &Range) -> Result<Vec<String>, ApiError> {
    let id = range.range_id();
    if !range_config::path(app, id).exists() {
        return Ok(Vec::new());
    }
    let config = range_config::RangeConfig::of(app, id).map_err(|e| {
        conflict(format!(
            "Cannot read which VMs to keep: {e:#}. Correct the range config, or use --all to delete all VMs"
        ))
    })?;
    let wanted: Vec<_> = config
        .lanista
        .iter()
        .filter(|vm| vm.keep)
        .map(|vm| range_config::insert_range_id(&vm.vm_name, id))
        .collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let vms =
        proxmox::read_vms_for_pool(proxmox, id).map_err(failed("failed to get VMs for range"))?;
    let mut kept: Vec<_> = vms
        .iter()
        .map(|vm| vm.name.clone())
        .filter(|name| wanted.contains(name))
        .collect();
    let router = range_config::router_vm_name(app, range)?;
    if !kept.is_empty() && vms.iter().any(|vm| vm.name == router) && !kept.contains(&router) {
        kept.push(router);
    }
    Ok(kept)
}

/// Deletes the VMs of a range that has the state DESTROYING already, except for those in `kept`, and writes how it went
/// into the state.
pub fn destroy_vms_and_finish(
    app: &App,
    proxmox: &Proxmox,
    range: &Range,
    kept: &[String],
) -> Result<(), ApiError> {
    let work = AssertUnwindSafe(|| destroy_vms(proxmox, range, kept));
    let done = catch_unwind(work).unwrap_or_else(|_| {
        Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal server error, see the log of the server",
        ))
    });
    if let Err(e) = done {
        // Testing mode stays on for the VMs that are left
        set_state(app, range, ERROR)?;
        return Err(e);
    }
    update(app, range, |r| {
        if r.testing_enabled() {
            r.set("testingEnabled", false)
                .set("allowedDomains", json!([]))
                .set("allowedIPs", json!([]));
        }
        r.set("rangeState", "DESTROYED");
    })?;
    Ok(())
}

fn destroy_vms(proxmox: &Proxmox, range: &Range, kept: &[String]) -> Result<(), ApiError> {
    let mut vms = proxmox::read_vms_for_pool(proxmox, range.range_id())
        .map_err(failed("failed to get VMs for range"))?;
    vms.retain(|vm| !kept.contains(&vm.name));
    let mut errors = Vec::new();
    for vm in &vms {
        if let Err(e) = vms::destroy(proxmox, vm.vmid) {
            tracing::error!("Error destroying VM {}: {e:#}", vm.vmid);
            errors.push(format!("{} ({}): {e:#}", vm.name, vm.vmid));
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    Err(fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!(
            "{} of {} VMs were not destroyed:\n{}",
            errors.len(),
            vms.len(),
            errors.join("\n")
        ),
    ))
}

/// Answers with the text of a file.
fn send_text(path: &Path) -> Answer {
    let text = fs::read(path).map_err(|e| {
        let reason = match e.kind() {
            std::io::ErrorKind::NotFound => "no such file or directory".into(),
            std::io::ErrorKind::PermissionDenied => "permission denied".into(),
            _ => e.to_string(),
        };
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("open {}: {reason}", path.display()),
        )
    })?;
    ok(String::from_utf8_lossy(&text))
}

pub fn get_config(ctx: &Ctx) -> Answer {
    send_text(&range_config::path(&ctx.app, ctx.range()?.range_id()))
}

pub fn get_config_example(ctx: &Ctx) -> Answer {
    send_text(&example_config(&ctx.app))
}

fn example_config(app: &App) -> std::path::PathBuf {
    app.path("ansible/user-files/range-config.example.yml")
}

pub fn get_etc_hosts(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    send_text(
        &ctx.app
            .path(format!("ranges/{}/etc-hosts", range.range_id())),
    )
}

pub fn get_rdp(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    let playbook = ansible::Playbook {
        tags: "generate-rdp".into(),
        ..Default::default()
    };
    ansible::run_playbook(&ctx.caller()?, playbook)
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e.output))?;
    let file = ctx.app.path(format!("ranges/{}/rdp.zip", range.range_id()));
    Ok(Response::file(&file, "application/zip")?.download("rdp.zip"))
}

pub fn get_logs(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    let log = ctx
        .app
        .path(format!("ranges/{}/ansible.log", range.range_id()));
    if !log.exists() {
        return json(StatusCode::OK, &json!({"result": "", "cursor": 0})); // never deployed
    }
    logs::send(ctx, &log)
}

pub fn get_ssh_config(_: &Ctx) -> Answer {
    Err(fail(StatusCode::NOT_IMPLEMENTED, "Not implemented"))
}

/// A range with its VMs, for the answers. Asks Proxmox first.
fn describe(ctx: &Ctx, range: &mut Range) -> anyhow::Result<dto::ListRangeResponse> {
    vms::update_range_vm_data(ctx, range)?;
    let details = if ctx.query("details") == "true" {
        vms::fetch_details(ctx, range.range_id())
    } else {
        Default::default()
    };
    let vms = vms_for_range(&ctx.app, range)?.into_iter().map(|vm| {
        let mut item = dto::ListRangeResponseVMsItem {
            proxmox_id: vm.proxmox_id(),
            range_number: range.range_number(),
            name: vm.name().into(),
            powered_on: vm.powered_on(),
            node: vm.node().into(),
            offline: vm.offline(),
            ip: vm.ip().into(),
            is_router: vm.is_router(),
            cpu: vm.cpu(),
            ram: vm.ram(),
            ..Default::default()
        };
        if let Some(d) = details.get(&vm.proxmox_id()).cloned() {
            item.os_version = d.os_version;
            item.license_status = d.license_status;
            item.last_update = d.last_update;
        }
        item
    });
    Ok(dto::ListRangeResponse {
        vms: vms.collect(),
        range_state: range.range_state().into(),
        range_number: range.range_number(),
        description: range.description().into(),
        purpose: range.purpose().into(),
        thumbnail_url: records::range_thumbnail_url(range),
        last_deployment: range.last_deployment().into(),
        testing_enabled: range.testing_enabled(),
        range_id: range.range_id().into(),
        name: range.name().into(),
        number_of_vms: range.number_of_vms(),
        allowed_ips: range.get_list("allowedIPs"),
        allowed_domains: range.get_list("allowedDomains"),
        schedule: schedule::of_range(range),
        expiry: expiry::of_range(range),
    })
}

pub fn list_range(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    proxmox::client_for_user(ctx)?;
    json(StatusCode::OK, &describe(ctx, &mut range)?)
}

pub fn list_all_ranges(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let mut ranges = if user.is_admin() {
        Range::all(&ctx.app.db)?
    } else {
        Range::related(&ctx.app.db, user, "ranges")?
    };
    proxmox::client_for_user(ctx)?;
    ranges.sort_by_key(Range::range_number);
    let mut answer = Vec::new();
    for range in &mut ranges {
        match describe(ctx, range) {
            Ok(r) => answer.push(r),
            Err(e) => tracing::error!(
                "Error updating VM data for range {}: {e:#}",
                range.range_id()
            ),
        }
    }
    json(StatusCode::OK, &answer)
}

pub fn put_config(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    let form = ctx.form(32 << 20)?;
    let force = parse_bool(form.value("force"), "Invalid boolean value")?;
    if range.testing_enabled() && !force {
        return Err(conflict(
            "Testing is enabled; to prevent conflicts, the config cannot be updated while testing is enabled. Use --force to override.",
        ));
    }
    let upload = form
        .file("file")
        .ok_or_else(|| bad_request("Error retrieving file from request: http: no such file"))?;
    let config = fs::read(upload.file.path()).map_err(failed("Unable to read file contents"))?;
    write_range_config(&ctx.caller()?, &range, &config, force)?;

    // Only a warning: the user may make room before they deploy
    const DONE: &str = "Your range config has been successfully updated.";
    match quotas::check_deploy(&ctx.app, ctx.user()?, range.range_id()) {
        Ok(v) if !v.is_empty() => ok(format!(
            "{DONE}\nWarning: deploying this config would exceed your quota: {}\nYou may need to free resources from other ranges before deploying.",
            quotas::format_violations(&v)
        )),
        checked => {
            if let Err(e) = checked {
                tracing::debug!("Quota check warning failed: {e:#}");
            }
            ok(DONE)
        }
    }
}

/// Asks for the inventory of a range, as the user.
fn inventory_command(ctx: &Ctx, range: &Range, all_ranges: bool) -> Result<Command, ApiError> {
    let (app, user) = (&ctx.app, ctx.user()?);
    let secret = app
        .decrypt(user.proxmox_token_secret())
        .map_err(failed("Could not decrypt proxmox token secret"))?;
    let config = app.config();
    let mut command = app.command("ansible-inventory");
    command
        .arg("-i")
        .arg(app.path("ansible/range-management/dynamic-inventory"))
        .env(
            "ANSIBLE_HOME",
            app.path(format!("users/{}/.ansible", user.proxmox_username())),
        )
        .env("PROXMOX_NODE", &config.proxmox_node)
        .env(
            "PROXMOX_INVALID_CERT",
            config.proxmox_invalid_cert.to_string(),
        )
        .env("PROXMOX_URL", &config.proxmox_url)
        .env("PROXMOX_HOSTNAME", &config.proxmox_hostname)
        .env(
            "PROXMOX_USERNAME",
            format!("{}@{}", user.proxmox_username(), user.proxmox_realm()),
        )
        .env("PROXMOX_TOKEN", user.proxmox_token_id())
        .env("PROXMOX_SECRET", secret)
        .env(
            "LANISTA_RANGE_CONFIG",
            range_config::path(app, range.range_id()),
        )
        .env("LANISTA_RANGE_NUMBER", range.range_number().to_string())
        .env("LANISTA_RANGE_ID", range.range_id())
        .env("LANISTA_RETURN_ALL_RANGES", all_ranges.to_string())
        .env("LANISTA_USER_IS_ADMIN", user.is_admin().to_string());
    Ok(command)
}

pub fn get_ansible_inventory_for_range(ctx: &Ctx) -> Answer {
    let mut command = inventory_command(ctx, &ctx.range()?, ctx.query("allranges") == "true")?;
    command.args(["--list", "-y"]);
    let run = || -> std::io::Result<(bool, String)> {
        // One pipe for both, so that warnings stand where they belong
        let (mut reader, writer) = std::io::pipe()?;
        command.stdout(writer.try_clone()?).stderr(writer);
        let mut child = command.spawn()?;
        drop(command); // has the other end of the pipe
        let mut output = Vec::new();
        reader.read_to_end(&mut output)?;
        let output = String::from_utf8_lossy(&output).into_owned();
        Ok((child.wait()?.success(), output))
    };
    match run().map_err(failed("Unable to get the ansible inventory"))? {
        (true, output) => ok(output),
        (false, output) => Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Unable to get the ansible inventory: {output}"),
        )),
    }
}

pub fn get_ansible_tags_for_deployment(ctx: &Ctx) -> Answer {
    let playbook = ctx.app.path("ansible/range-management/lanista.yml");
    let text = fs::read_to_string(playbook).unwrap_or_default();
    json(
        StatusCode::OK,
        &dto::ListRangeTagsResponse {
            tags: tags_in(&text),
        },
    )
}

/// The tags in the lines `tags: [a, b]`, without the special ones.
fn tags_in(playbook: &str) -> Vec<String> {
    let lines = playbook.lines().filter(|l| l.contains("tags:"));
    let tags: BTreeSet<&str> = lines
        .filter_map(|l| l.split(':').nth(1))
        .flat_map(|l| l.split(','))
        .map(|t| t.trim_matches(|c: char| c.is_whitespace() || "[]".contains(c)))
        .filter(|t| !t.is_empty() && !t.contains("always") && !t.contains("never"))
        .collect();
    tags.into_iter().map(str::to_owned).collect()
}

pub fn create_range(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    if !app.is_root {
        return Err(admin_endpoint_error(app, "lanista range create"));
    }
    let mut request: dto::CreateRangeRequest = ctx
        .json()
        .map_err(|e| bad_request(format!("Invalid request body: {e}")))?;
    let caller = ctx.caller()?;
    // Otherwise anyone could create ranges past their quota by leaving out the user, or use up somebody else's
    if !ctx.caller_is_admin() {
        let me = caller.user.user_id();
        if request.user_id.is_empty() {
            request.user_id = vec![me.into()];
        }
        if request.user_id != [me] {
            return Err(fail(
                StatusCode::FORBIDDEN,
                "Only admins can create ranges for other users",
            ));
        }
    }
    // Before anything is made: the user may not be allowed to use it
    let blueprint = match request.blueprint_id.as_str() {
        "" => None,
        id => Some(blueprints::config_for_apply(
            ctx,
            &caller.user,
            &blueprints::normalize_id(id),
        )?),
    };
    let user_error = |id: &str, error: String| dto::CreateRangeResponseErrorItem {
        user_id: id.into(),
        error,
    };
    let user_errors = |errors| {
        let body = dto::CreateRangeResponseError { errors };
        ApiError::with_body(
            StatusCode::INTERNAL_SERVER_ERROR,
            "cannot give the range to all users",
            &body,
        )
    };
    let _lock = provisioning::lock();
    let mut users = Vec::new();
    for id in &request.user_id {
        let user = User::find(&app.db, "userID", id)?.ok_or_else(|| {
            let text = "Error finding user: sql: no rows in result set";
            user_errors(vec![user_error(id, text.into())])
        })?;
        users.push(user);
    }
    for user in &users {
        match quotas::check_range(app, user) {
            Err(e) => tracing::error!(
                "Error checking range quota for user {}: {e:#}",
                user.user_id()
            ),
            Ok(v) if !v.is_empty() => {
                let message = format!("User {}: {}", user.user_id(), quotas::format_violations(&v));
                return Err(fail(StatusCode::FORBIDDEN, message));
            }
            Ok(_) => {}
        }
    }
    let id = request.range_id.as_str();
    if id.is_empty() {
        return Err(bad_request("Range ID is required"));
    }
    if !POOL_NAME.is_match(id) {
        return Err(conflict(
            "Range ID name must be a valid proxmox pool name (e.g. 'DEMO', 'my-range' or 'New_Range'). Use only letters, numbers, hyphens, and underscores. Must start with a letter.",
        ));
    }
    if Range::find(&app.db, "rangeID", id)?.is_some() {
        return Err(conflict(format!("Range ID {id} already in use")));
    }
    let number = if request.range_number > 0 {
        let number = request.range_number;
        if number > default_range::MAX_RANGE_NUMBER {
            return Err(bad_request(format!(
                "The range number must be between 1 and {}",
                default_range::MAX_RANGE_NUMBER
            )));
        }
        if app.config().reserved_range_numbers.contains(&number) {
            return Err(conflict(format!(
                "Range number {number} is a reserved range number. Edit the reserved_range_numbers array in /opt/lanista/config.yml to use this range number."
            )));
        }
        if Range::find(&app.db, "rangeNumber", number)?.is_some() {
            return Err(conflict(format!("Range number {number} already in use")));
        }
        number
    } else {
        default_range::next_range_number(app)?
    };
    if proxmox::pool_exists(app, id) {
        return Err(conflict(format!("Pool with the name {id} already exists")));
    }

    let mut range = Range::create();
    range
        .set("name", request.name.as_str())
        .set("rangeID", id)
        .set("description", request.description.as_str())
        .set("purpose", request.purpose.as_str())
        .set("rangeNumber", number)
        .set("numberOfVMs", 0)
        .set("rangeState", "NEVER DEPLOYED");
    make_range(app, &mut range)?;

    // Always give access to the lanista_admins group
    proxmox::grant_group_access(app, "lanista_admins", &range)
        .map_err(failed("Unable to give group access to pool"))?;
    let mut errors = Vec::new();
    for user in &users {
        let id = user.user_id();
        if let Err(e) = change_ranges_of(app, user, &range, true) {
            errors.push(user_error(id, format!("Unable to save user: {e}")));
        }
        if let Err(e) =
            proxmox::grant_user_access(app, user.proxmox_username(), user.proxmox_realm(), &range)
        {
            let text = format!("Unable to give user access to pool: {e:#}");
            errors.push(user_error(id, text));
        }
    }
    if !errors.is_empty() {
        return Err(user_errors(errors));
    }

    let Some(config) = blueprint else {
        return result(
            StatusCode::CREATED,
            format!("Range {id} created successfully"),
        );
    };
    let blueprint = &request.blueprint_id;
    let applied = write_range_config(&caller.with_range(&range), &range, &config, false);
    // This service is root, and the other one must be able to change the new files
    files::set_range_dir_permissions(&app.path(format!("ranges/{id}")));
    // The range is complete without it, so it stays
    applied.map_err(|e| {
        fail(StatusCode::INTERNAL_SERVER_ERROR, format!(
            "Range {id} was created but applying blueprint {blueprint:?} failed: {e}. Run 'lanista blueprint apply {blueprint} --target-range {id}' to retry."
        ))
    })?;
    result(
        StatusCode::CREATED,
        format!("Range {id} created and blueprint {blueprint} applied"),
    )
}

/// Makes the pool, the network, the files and the record of a new range, or nothing.
fn make_range(app: &App, range: &mut Range) -> Result<(), ApiError> {
    let (id, number) = (range.range_id().to_owned(), range.range_number());
    let undo = |what: &str, done: anyhow::Result<()>| {
        if let Err(e) = done {
            tracing::error!("cannot remove the {what} of range {id} again: {e:#}");
        }
    };
    proxmox::create_pool(app, &id)
        .map_err(|e| conflict(format!("Unable to create resource pool: {e:#}")))?;
    if let Err(e) = network::manage_range_network(app, &id, number, true) {
        undo("pool", proxmox::remove_pool(app, &id));
        undo(
            "network",
            network::manage_range_network(app, &id, number, false),
        );
        return Err(conflict(format!("Unable to create range network: {e:#}")));
    }
    let directory = app.path(format!("ranges/{id}"));
    let config = directory.join("range-config.yml");
    let files = fs::create_dir_all(&directory).and_then(|()| fs::copy(example_config(app), config));
    if let Err(e) = files {
        tracing::error!("cannot write the first config of range {id}: {e}");
    }
    files::set_range_dir_permissions(&directory);
    if let Err(e) = app.db.save(range) {
        undo("pool", proxmox::remove_pool(app, &id));
        undo(
            "network",
            network::manage_range_network(app, &id, number, false),
        );
        undo("directory", remove_dir(&directory).map_err(Into::into));
        return Err(conflict(if e.to_string().contains("unique") {
            format!("Range ID {id} or range number {number} is already in use")
        } else {
            format!("Unable to save range: {e}")
        }));
    }
    Ok(())
}

fn change_ranges_of(app: &App, user: &User, range: &Range, add: bool) -> DbResult<()> {
    app.db.transaction(|db| {
        let mut user = User::by_id(db, user.id())?
            .ok_or_else(|| DbError::Other("the user does not exist any more".into()))?;
        if add {
            user.add_to("ranges", range.id());
        } else {
            user.remove_from("ranges", range.id());
        }
        db.save(&mut user)
    })
}

fn change_access(ctx: &Ctx, grant: bool) -> Answer {
    if !ctx.user()?.is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You must be an admin to use this endpoint",
        ));
    }
    let app = &ctx.app;
    let (range_id, user_id) = (ctx.param("rangeID"), ctx.param("userID"));
    let range = find_range(app, range_id)?;
    let user = User::find(&app.db, "userID", user_id)?;
    let has_access = match &user {
        Some(u) => crate::access::accessible_range_numbers(app, u)?.contains(&range.range_number()),
        None => false,
    };
    if has_access == grant {
        let has = if grant {
            "already has"
        } else {
            "does not have"
        };
        let message = format!("User {user_id} {has} access to range {range_id}");
        return Err(conflict(message));
    }
    let user =
        user.ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("User {user_id} not found")))?;

    let had_directly = user.get_list("ranges").iter().any(|r| r == range.id());
    change_ranges_of(app, &user, &range, grant).map_err(failed("Unable to save user"))?;
    let work = || -> Result<(), ApiError> {
        range_access::run_access_control_playbook(&ctx.caller()?, &range).map_err(|e| {
            if e.chain().any(|c| c.is::<RouterPoweredOff>()) {
                conflict(RouterPoweredOff.to_string())
            } else {
                failed("Error running access control playbook")(format!("{e:#}"))
            }
        })?;
        let (name, realm) = (user.proxmox_username(), user.proxmox_realm());
        if grant {
            proxmox::grant_user_access(app, name, realm, &range)
                .map_err(failed("Unable to give user access to pool"))
        } else {
            proxmox::revoke_user_access(app, name, realm, &range)
                .map_err(failed("Unable to remove user access from pool"))
        }
    };
    if let Err(e) = work() {
        if let Err(e) = change_ranges_of(app, &user, &range, had_directly) {
            tracing::error!("cannot undo the change of the ranges of {user_id}: {e}");
        }
        return Err(e);
    }
    if grant {
        let message = format!("Range {range_id} assigned to user {user_id} successfully");
        return result(StatusCode::CREATED, message);
    }
    let groups: Vec<_> = crate::access::groups_of(app, &user)?
        .into_iter()
        .filter(|g| g.get_list("ranges").iter().any(|r| r == range.id()))
        .map(|g| g.name().to_owned())
        .collect();
    if !groups.is_empty() {
        ok(format!(
            "The direct access of user {user_id} to range {range_id} is revoked, but these groups still give access: {}",
            groups.join(", ")
        ))
    } else {
        ok(format!(
            "Range {range_id} access revoked from user {user_id} successfully"
        ))
    }
}

fn find_range(app: &App, id: &str) -> Result<Range, ApiError> {
    Range::find(&app.db, "rangeID", id)?.ok_or_else(|| {
        fail(
            StatusCode::NOT_FOUND,
            format!("Range {id} not found: not in database"),
        )
    })
}

pub fn assign_range_to_user(ctx: &Ctx) -> Answer {
    change_access(ctx, true)
}

pub fn revoke_range_from_user(ctx: &Ctx) -> Answer {
    parse_bool(ctx.query("force"), "Invalid force parameter")?; // the tools send it; it changes nothing
    change_access(ctx, false)
}

pub fn list_range_users(ctx: &Ctx) -> Answer {
    let id = ctx.param("rangeID");
    let (range, user) = (find_range(&ctx.app, id)?, ctx.user()?);
    if !user.is_admin() && !ctx.has_range_access(range.range_number()) {
        return Err(fail(
            StatusCode::FORBIDDEN,
            format!(
                "You ({}) do not have access to range {id} and cannot list users with access to it",
                user.user_id()
            ),
        ));
    }
    let users = range_access::range_users(&ctx.app, range.range_number())?;
    json(StatusCode::OK, &users)
}

pub fn list_user_accessible_ranges(ctx: &Ctx) -> Answer {
    let ranges = range_access::accessible_ranges(&ctx.app, ctx.user()?)
        .map_err(failed("Error getting accessible ranges"))?;
    json(StatusCode::OK, &ranges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::proxmox::pretend;

    fn state(app: &App, range: &Range) -> String {
        let range = Range::by_id(&app.db, range.id()).unwrap().unwrap();
        range.range_state().into()
    }

    /// Calls a handler that the routes give to the service of root.
    fn direct(
        t: &testing::TestApp,
        user: &str,
        params: &[(&str, &str)],
        handler: fn(&Ctx) -> Answer,
    ) -> Result<(), ApiError> {
        let user = User::find(&t.db, "userID", user).unwrap().unwrap();
        let mut request = http::Request::new(axum::body::Body::empty());
        if let Some((_, all)) = params.iter().find(|(name, _)| *name == "all") {
            *request.uri_mut() = format!("/?all={all}").parse().unwrap();
        }
        let mut ctx = Ctx::new(t.app.clone(), ([127, 0, 0, 1], 1).into(), request);
        for (name, value) in params {
            ctx.params.insert((*name).into(), (*value).into());
        }
        ctx.auth = Some(user.clone());
        ctx.user = Some(user);
        t.run(move || handler(&ctx)).map(drop)
    }

    #[test]
    fn names_of_pools() {
        for (name, good) in [
            ("DEMO", true),
            ("my-range/a", false),
            ("a/b/c/d", false),
            ("1a", false),
            ("a/../b", false),
            ("", false),
            ("a b", false),
            ("a\n", false),
        ] {
            assert_eq!(POOL_NAME.is_match(name), good, "{name:?}");
        }
    }

    #[test]
    fn tags_of_the_playbook() {
        let text =
            "- hosts: all\n  tags: [dcs, always]\n  tags: windows\n  tags: [never, dcs, network]\n";
        assert_eq!(tags_in(text), ["dcs", "network", "windows"]);
        assert!(tags_in("").is_empty());

        // Every one can be deployed, but for those of other addresses
        let file = "../../lanista-server/ansible/range-management/lanista.yml";
        let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
        let mut tags = tags_in(&text);
        assert!(tags.len() > 20, "{tags:?}");
        tags.retain(|t| !TAGS.contains(&t.as_str()));
        assert_eq!(tags, ["generate-rdp", "user-management"]);
    }

    #[test]
    fn a_deployment_that_breaks_is_an_error() {
        let t = testing::app("");
        let mut range = t.range("ALI", 2);
        range
            .set("rangeState", DEPLOYING)
            .set("lastDeployment", format_time(Utc::now()));
        t.db.save(&mut range).unwrap();
        let deployment = Deployment::new(&t, &range);
        let deployments = t.state::<Deployments>();
        assert!(deployments.has(&range));
        let thread = std::thread::spawn(move || {
            let _deployment = deployment;
            panic!("a mistake (this test wants it)");
        });
        deployments.wait_for_end(&range, Duration::from_secs(9));
        assert!(thread.join().is_err() && !deployments.has(&range));
        assert_eq!(state(&t, &range), ERROR);

        // The end of an old one says nothing about a new one, and an abort stays an abort
        for (new_state, time) in [(DEPLOYING, "2030-01-01 00:00:00.000Z"), (ABORTED, "")] {
            set_state(&t, &range, DEPLOYING).unwrap();
            let deployment = Deployment::new(&t, &range);
            update(&t, &range, |r| {
                r.set("rangeState", new_state);
                if !time.is_empty() {
                    r.set("lastDeployment", time);
                }
            })
            .unwrap();
            drop(deployment);
            assert_eq!(state(&t, &range), new_state);
        }
    }

    #[test]
    fn who_may_not_deploy() {
        let t = testing::app("");
        let (_, key) = t.user("ALI", 2, false);
        let mut range = Range::find(&t.db, "rangeID", "ALI").unwrap().unwrap();
        let mut deploy = |state: &str, testing: bool, body| {
            range
                .set("rangeState", state)
                .set("testingEnabled", testing);
            t.db.save(&mut range).unwrap();
            let (status, answer) = t.call("POST", "/range/deploy", &key, body);
            (
                status.as_u16(),
                answer["error"].as_str().unwrap_or("").to_owned(),
            )
        };
        assert_eq!(deploy("SUCCESS", false, json!({"tags": "dcs,x"})).0, 400);
        assert_eq!(deploy("SUCCESS", false, json!({"tags": 5})).0, 400);
        for limit in ["@/etc/passwd", "a, @x", "a:@x", "{{ x }}"] {
            assert_eq!(deploy("SUCCESS", false, json!({"limit": limit})).0, 400);
        }
        assert_eq!(deploy(DEPLOYING, false, json!({})).0, 409);
        assert_eq!(deploy(DESTROYING, false, json!(null)).0, 409);
        assert!(
            deploy("SUCCESS", true, json!({}))
                .1
                .starts_with("Testing enabled")
        );
        let mut late = Range::find(&t.db, "rangeID", "ALI").unwrap().unwrap();
        late.set_time("expiresAt", Utc::now());
        t.db.save(&mut late).unwrap();
        let (status, why) = deploy("SUCCESS", false, json!({}));
        assert!(status == 409 && why.contains("range expire off"), "{why}");
    }

    #[test]
    fn abort() {
        let t = testing::app("");
        let (_, key) = t.user("ALI", 2, false);
        // The ID must be one that no other test uses: processes are found by it
        let mut range = Range::find(&t.db, "rangeID", "ALI").unwrap().unwrap();
        range
            .set("rangeID", "ABORTTEST")
            .set("rangeState", DEPLOYING);
        t.db.save(&mut range).unwrap();
        let abort = || t.call("POST", "/range/abort?rangeID=ABORTTEST", &key, json!(null));
        let (status, answer) = abort();
        assert_eq!(status, 500);
        assert_eq!(
            answer["error"],
            "no ansible process found for range ABORTTEST"
        );
        assert_eq!(state(&t, &range), DEPLOYING);
        let mut process = std::process::Command::new("sleep")
            .arg("60")
            .env("LANISTA_RANGE_ID", "ABORTTEST")
            .spawn()
            .unwrap();
        // A dead process counts until somebody asks for its result
        let waiting = std::thread::spawn(move || process.wait().unwrap());
        assert_eq!(abort().1["result"], "Ansible process aborted");
        assert!(!waiting.join().unwrap().success());
        assert_eq!(state(&t, &range), ABORTED);
    }

    #[test]
    fn ranges_that_were_being_changed_at_a_crash() {
        let t = testing::app("");
        for (i, (old, new)) in [
            (DEPLOYING, ABORTED),
            (DESTROYING, ERROR),
            ("SUCCESS", "SUCCESS"),
        ]
        .into_iter()
        .enumerate()
        {
            let range = t.range(&format!("R{i}"), i as i64 + 2);
            set_state(&t, &range, old).unwrap();
            reconcile_at_start(&t).unwrap();
            assert_eq!(state(&t, &range), new);
        }
    }

    #[test]
    fn destroying_vms() {
        let pve = pretend::start(|what, _| {
            Ok(match what {
                "GET /pools/?poolid=ALI&type=qemu" => {
                    json!([{"members": [{"type": "qemu", "vmid": 101, "name": "web", "node": "pve"},
                        {"type": "qemu", "vmid": 102, "name": "db", "node": "pve"}]}])
                }
                "GET /cluster/resources?type=vm" => {
                    json!([{"type": "qemu", "vmid": 101, "node": "pve"}, {"type": "qemu", "vmid": 102, "node": "pve"}])
                }
                "GET /nodes/pve/qemu/101/status/current" => json!({"status": "running"}),
                "DELETE /nodes/pve/qemu/102" => return Err("it is protected".into()),
                w if w.starts_with("GET") => json!({}),
                _ => json!("UPID:pve:0:0:0:qmstop:101:u:"),
            })
        });
        let t = pve.app("");
        t.user("AD", 3, true);
        t.user("BOB", 4, false);
        let mut range = t.range("ALI", 2);
        range
            .set("rangeState", "SUCCESS")
            .set("testingEnabled", true);
        t.db.save(&mut range).unwrap();
        let call = |user: &str| direct(&t, user, &[("rangeID", "ALI")], delete_range_vms);
        assert_eq!(call("BOB").unwrap_err().status, 403);
        assert_eq!(state(&t, &range), "SUCCESS");
        assert_eq!(
            call("AD").unwrap_err().message,
            "1 of 2 VMs were not destroyed:\ndb (102): 500 it is protected"
        );
        let after = Range::by_id(&t.db, range.id()).unwrap().unwrap();
        assert!(after.testing_enabled() && after.range_state() == ERROR);
        assert_eq!(
            pve.changes(),
            [
                "POST /nodes/pve/qemu/101/status/stop",
                "DELETE /nodes/pve/qemu/101",
                "DELETE /nodes/pve/qemu/102"
            ]
        );
    }

    #[test]
    fn keeps_vms() {
        let pve = pretend::start(|what, _| {
            let vm = |id: i64, name: &str| json!({"type": "qemu", "vmid": id, "name": name, "node": "pve"});
            let all = [
                vm(101, "ALI-web"),
                vm(102, "ALI-logs"),
                vm(103, "ALI-router"),
            ];
            Ok(match what {
                "GET /pools/?poolid=ALI&type=qemu" => json!([{"members": all}]),
                "GET /cluster/resources?type=vm" => json!(all),
                w if w.starts_with("GET /nodes") => json!({"status": "stopped"}),
                w if w.starts_with("GET") => json!({}),
                _ => json!("UPID:pve:0:0:0:x:101:u:"),
            })
        });
        let t = pve.app("");
        t.user("AD", 3, true);
        let mut range = t.range("ALI", 2);
        fs::create_dir_all(t.path("ranges/ALI")).unwrap();
        let config = |text: &str| fs::write(t.path("ranges/ALI/range-config.yml"), text).unwrap();
        let call = |all: &str| {
            let done = direct(
                &t,
                "AD",
                &[("rangeID", "ALI"), ("all", all)],
                delete_range_vms,
            );
            (done.map(|_| ()).map_err(|e| e.message), pve.changes())
        };
        // Without a VM to keep that exists, the router goes too
        config("lanista: [{vm_name: '{{ range_id }}-web'}, {vm_name: gone, keep: true}]");
        assert_eq!(call("").1.len(), 3);

        config(
            "router: {vm_name: '{{ range_id }}-router'}\n\
             lanista: [{vm_name: '{{ range_id }}-web'}, {vm_name: '{{ range_id }}-logs', keep: true}]",
        );
        let before = pve.changes().len();
        assert_eq!(call("").1[before..], ["DELETE /nodes/pve/qemu/101"]);
        range.set("testingEnabled", true);
        t.db.save(&mut range).unwrap();
        let (error, changes) = call("");
        assert!(error.unwrap_err().contains("ALI-logs, ALI-router"));
        assert_eq!(changes.len(), before + 1);

        // Nobody knows which to keep: delete none
        config("lanista: [");
        assert!(call("").0.unwrap_err().starts_with("Cannot read"));
        assert_eq!(call("true").1.len(), before + 4);
    }

    #[test]
    fn logs_of_a_range_that_was_never_deployed() {
        let t = testing::app("");
        let (_, key) = t.user("ALI", 2, false);
        let (status, answer) = t.call("GET", "/range/logs", &key, json!(null));
        assert_eq!(
            (status.as_u16(), answer),
            (200, json!({"result": "", "cursor": 0}))
        );
        let (status, _) = t.call("GET", "/range/config", &key, json!(null));
        assert_eq!(status, 500);
    }

    #[test]
    fn making_and_deleting_a_range() {
        let pve = pretend::start(|what, _| {
            Ok(match what {
                "GET /pools" => json!([{"poolid": "USED"}]),
                "GET /pools/?poolid=NEW&type=qemu" => {
                    return Err("pool 'NEW' does not exist".into());
                }
                w if w.starts_with("GET /pools/") => json!([{"members": []}]),
                w if w.starts_with("GET") => json!(null),
                _ => json!("UPID:pve:0:0:0:x:0:u:"),
            })
        });
        let t = pve.root_app("reserved_range_numbers: [9]\n");
        t.app.set_use_sdn(true);
        let (_, admin) = t.user("AD", 3, true);
        let (_, ali) = t.user("ALI", 2, false);
        fs::create_dir_all(t.path("ansible/user-files")).unwrap();
        fs::write(example_config(&t), "lanista: []\n").unwrap();
        let create = |key: &str, body| {
            let (status, answer) = t.call("POST", "/ranges/create", key, body);
            (status.as_u16(), answer.to_string())
        };
        let new = |id: &str, number: i64| json!({"name": "n", "rangeID": id, "rangeNumber": number, "userID": ["ALI"]});
        for (body, status) in [
            (json!({"name": "n"}), 400),
            (new("a/../b", 5), 409),
            (new("ALI", 5), 409),
            (new("NEW", 9), 409),
            (new("NEW", 2), 409),
            (new("USED", 5), 409),
            (
                json!({"name": "n", "rangeID": "NEW", "userID": ["NOBODY"]}),
                500,
            ),
        ] {
            let (got, text) = create(&admin, body.clone());
            assert_eq!(got, status, "{body}: {text}");
        }
        assert_eq!(
            create(
                &ali,
                json!({"name": "n", "rangeID": "NEW", "userID": ["AD"]})
            )
            .0,
            403
        );
        assert!(pve.changes().is_empty());
        let (status, text) = create(&admin, new("NEW", 5));
        assert_eq!(status, 201, "{text}");
        assert!(t.path("ranges/NEW/range-config.yml").exists());
        let user = User::find(&t.db, "userID", "ALI").unwrap().unwrap();
        assert_eq!(user.ranges().len(), 2);

        let (status, answer) = t.call("DELETE", "/range?rangeID=NEW", &ali, json!(null));
        assert_eq!(answer, json!({"result": "Range NEW deleted"}), "{status}");
        assert!(!t.path("ranges/NEW").exists());
        assert!(Range::find(&t.db, "rangeID", "NEW").unwrap().is_none());
    }

    #[test]
    fn deleting_a_user_with_their_range() {
        let locked = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let pve = pretend::start({
            let locked = locked.clone();
            let gone = std::sync::atomic::AtomicBool::new(false);
            move |what, _| {
                use std::sync::atomic::Ordering::Relaxed;
                let vm = json!({"type": "qemu", "vmid": 101, "name": "web", "node": "pve"});
                Ok(match what {
                    "DELETE /nodes/pve/qemu/101" if locked.load(Relaxed) => {
                        return Err("it is protected".into());
                    }
                    "DELETE /nodes/pve/qemu/101" => {
                        gone.store(true, Relaxed);
                        json!("UPID:pve:0:0:0:x:101:u:")
                    }
                    "GET /cluster/resources?type=vm" => json!([vm]),
                    w if w.starts_with("GET /pools/") => {
                        json!([{"members": if gone.load(Relaxed) { json!([]) } else { json!([vm]) }}])
                    }
                    w if w.starts_with("GET /nodes") => json!({"status": "stopped"}),
                    w if w.starts_with("GET /access/users/") => json!({}),
                    w if w.starts_with("GET") => json!(null),
                    _ => json!("UPID:pve:0:0:0:x:0:u:"),
                })
            }
        });
        let t = pve.root_app("");
        t.app.set_use_sdn(true);
        t.program("ansible-playbook", "exit 0");
        t.program("userdel", "exit 0");
        let (_, admin) = t.user("AD", 3, true);
        t.user("JD", 2, false);
        fs::create_dir_all(t.path("ranges/JD")).unwrap();
        fs::create_dir(t.path("install")).unwrap();
        let delete = || {
            let (status, answer) =
                t.call("DELETE", "/user/JD?deleteRange=true", &admin, json!(null));
            (status.as_u16(), answer.to_string())
        };
        // The range goes first: when that fails, the user is complete and the admin can try again
        let (status, text) = delete();
        assert!(status == 500 && text.contains("it is protected"), "{text}");
        assert!(User::find(&t.db, "userID", "JD").unwrap().is_some());
        assert!(t.path("ranges/JD").exists());
        locked.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(delete(), (200, r#"{"result":"User deleted"}"#.into()));
        assert!(User::find(&t.db, "userID", "JD").unwrap().is_none());
        assert!(Range::find(&t.db, "rangeID", "JD").unwrap().is_none());
        assert!(!t.path("ranges/JD").exists());
    }

    #[test]
    fn deployments() {
        let pve = pretend::start(|what, _| {
            Ok(match what {
                w if w.contains("resources") => json!([]),
                w if w.starts_with("GET /pools") => json!([{"members": []}]),
                _ => json!({}),
            })
        });
        let t = pve.app("");
        let (_, key) = t.user("DEPLOYTEST", 2, false);
        let range = Range::find(&t.db, "rangeID", "DEPLOYTEST")
            .unwrap()
            .unwrap();
        fs::create_dir_all(t.path("ranges/DEPLOYTEST")).unwrap();
        let deploy = |script: &str| {
            t.program("ansible-playbook", script);
            t.call("POST", "/range/deploy", &key, json!({"tags": "dcs"}))
        };
        let deployments = t.state::<Deployments>();
        let history = || {
            let sql =
                "SELECT group_concat(status, ' ') FROM (SELECT status FROM logs ORDER BY rowid)";
            let row = t.db.sql().query_row(sql, [], |r| r.get::<_, String>(0));
            row.unwrap()
        };
        for (script, want) in [("echo fine", "SUCCESS"), ("echo oh; exit 2", ERROR)] {
            let (status, answer) = deploy(script);
            assert_eq!(
                answer,
                json!({"result": "Range deploy started"}),
                "{status}"
            );
            deployments.wait_for_end(&range, Duration::from_secs(20));
            assert_eq!(state(&t, &range), want);
        }
        // Without a choice all roles run: the playbook must not even hear of an empty list
        t.program("ansible-playbook", "echo \"$@\"");
        let body = json!({"tags": "", "only_roles": [""]});
        assert_eq!(t.call("POST", "/range/deploy", &key, body).0, 200);
        deployments.wait_for_end(&range, Duration::from_secs(20));
        let log = fs::read_to_string(t.path("ranges/DEPLOYTEST/ansible.log")).unwrap();
        assert!(
            log.contains("range_id") && !log.contains("only_roles"),
            "{log}"
        );
        // Names are completed, and wrong ones are refused before anything starts
        let config = "lanista:\n- {vm_name: '{{ range_id }}-web'}\n- {vm_name: '{{ range_id }}-dc', domain: {fqdn: a.b, role: primary-dc}}\n- {vm_name: '{{ range_id }}-pc', domain: {fqdn: a.b, role: member}}\n";
        fs::write(range_config::path(&t, "DEPLOYTEST"), config).unwrap();
        t.program(
            "ansible-inventory",
            "echo '{\"_meta\": {\"hostvars\": {\"old\": {}}}, \"windows\": {}}'",
        );
        for (body, want) in [
            (json!({"limit": "web"}), "--limit DEPLOYTEST-web,localhost"),
            (
                json!({"limit": "windows,old"}),
                "--limit windows,old,localhost",
            ),
            (
                json!({"exclude": ["web"]}),
                "--limit all,!DEPLOYTEST-web,localhost",
            ),
            (
                json!({"limit": "!web"}),
                "\"lanista_excluded_vms\":[\"DEPLOYTEST-web\"]",
            ),
            (
                json!({"exclude": ["dc"], "tags": "network"}),
                "!DEPLOYTEST-dc",
            ),
        ] {
            assert_eq!(t.call("POST", "/range/deploy", &key, body).0, 200);
            deployments.wait_for_end(&range, Duration::from_secs(20));
            let log = fs::read_to_string(t.path("ranges/DEPLOYTEST/ansible.log")).unwrap();
            assert!(log.contains(want), "{want}: {log}");
        }
        for (body, want) in [
            (
                json!({"limit": "web,wbe"}),
                "no such VM or group in this range: wbe",
            ),
            (
                json!({"exclude": ["wbe"]}),
                "no such VM in the range config: wbe",
            ),
            (
                json!({"exclude": ["router-debian13-x64"]}),
                "The router cannot be left out",
            ),
            (
                json!({"exclude": ["dc"]}),
                "DEPLOYTEST-dc cannot be left out",
            ),
        ] {
            let (status, answer) = t.call("POST", "/range/deploy", &key, body);
            let text = answer["error"].as_str().unwrap_or_default();
            assert!(
                status == 400 && text.contains(want),
                "{want}: {status} {answer}"
            );
        }
        assert_eq!(deploy("exec sleep 60").0, 200);
        assert_eq!(state(&t, &range), DEPLOYING);
        // Not with deploy(): the program may be about to start, and must not be written to then
        let (status, _) = t.call("POST", "/range/deploy", &key, json!({"tags": "dcs"}));
        assert_eq!(status, 409);
        // At once, so that Ansible may not run yet
        let (_, answer) = t.call("POST", "/range/abort", &key, json!(null));
        assert_eq!(answer["result"], "Ansible process aborted");
        assert!(!deployments.has(&range));
        assert_eq!(state(&t, &range), ABORTED);
        assert_eq!(
            history(),
            format!("success failure success{} aborted", " success".repeat(5))
        );
    }

    /// Access of users and of groups, with a router that is on, off or missing.
    #[test]
    fn access_changes_the_router() {
        let router = range_config::default_router_vm_name("R");
        let resources = json!([{"type": "qemu", "vmid": 101, "name": router, "node": "pve"}]);
        let pve = pretend::start(move |what, _| {
            Ok(match what {
                "GET /cluster/resources?type=vm" => resources.clone(),
                "GET /pools/?poolid=R&type=qemu" => json!([{"members": resources}]),
                w if w.starts_with("GET /access/users/") => json!({"groups": []}),
                _ => json!({}),
            })
        });
        let t = pve.app("");
        let (_, admin) = t.user("AD", 3, true);
        t.user("JD", 2, false);
        t.range("R", 5);
        fs::create_dir_all(t.path("ranges/R")).unwrap();
        let off = format!(
            "echo 'fatal: [{}]: UNREACHABLE!'; exit 4",
            range_config::default_router_vm_name("R")
        );
        let call = |method: &str, path: &str, body| {
            let (status, answer) = t.call(method, path, &admin, body);
            (status.as_u16(), answer)
        };
        let has_access = || {
            let user = User::find(&t.db, "userID", "JD").unwrap().unwrap();
            let numbers = crate::access::accessible_range_numbers(&t.app, &user).unwrap();
            numbers.contains(&5)
        };
        let revoke = || {
            let done = direct(
                &t,
                "AD",
                &[("userID", "JD"), ("rangeID", "R")],
                revoke_range_from_user,
            );
            done.map_or_else(|e| e.status.as_u16(), |()| 200)
        };
        let null = || json!(null);

        t.program("ansible-playbook", &off);
        let (status, answer) = call("POST", "/ranges/assign/JD/R", null());
        assert_eq!(status, 409, "{answer}");
        assert!(!has_access() && pve.changes().is_empty());
        t.program("ansible-playbook", "exit 0");
        assert_eq!(call("POST", "/ranges/assign/JD/R", null()).0, 201);
        assert!(has_access() && !pve.changes().is_empty());
        assert_eq!(call("POST", "/ranges/assign/JD/R", null()).0, 409);
        t.program("ansible-playbook", &off);
        assert_eq!(revoke(), 409);
        assert!(has_access());
        t.program("ansible-playbook", "exit 0");
        assert_eq!(revoke(), 200);
        assert_eq!(revoke(), 409);
        assert!(!has_access());

        // The same with a group
        assert_eq!(call("POST", "/groups", json!({"name": "red"})).0, 201);
        let ranges = json!({"rangeIDs": ["R"]});
        let users = json!({"userIDs": ["JD"]});
        let (_, answer) = call("POST", "/groups/red/users", users.clone());
        assert_eq!(answer, json!({"success": ["JD"]}));
        t.program("ansible-playbook", &off);
        let (_, answer) = call("POST", "/groups/red/ranges", ranges.clone());
        assert_eq!(answer["errors"][0]["item"], "R", "{answer}");
        assert!(!has_access());
        t.program("ansible-playbook", "exit 0");
        let (_, answer) = call("POST", "/groups/red/ranges", ranges.clone());
        assert_eq!(answer, json!({"success": ["R"]}));
        assert!(has_access());
        t.program("ansible-playbook", &off);
        let (_, answer) = call("DELETE", "/groups/red/users", users.clone());
        assert_eq!(answer["errors"][0]["item"], "JD", "{answer}");
        assert!(has_access());
        t.program("ansible-playbook", "exit 0");
        let (_, answer) = call("DELETE", "/groups/red/users", users);
        assert_eq!(answer, json!({"success": ["JD"]}));
        assert!(!has_access());
        // A router that was never made gets its rules when it is deployed
        t.program(
            "ansible-playbook",
            "echo 'Target router is not up. The range has not been deployed yet'; exit 2",
        );
        assert_eq!(call("DELETE", "/groups/red/ranges", ranges).0, 200);
    }
}
