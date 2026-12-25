//! Apache Guacamole for the whole server: remote desktop and SSH in the browser with file transfer, shared sessions
//! and recordings. It is optional and runs in the VM ADMIN-guacamole.
//!
//! `sync` fills it with machines and users, `proxy` lets browsers in.

mod proxy;
mod sync;

pub use proxy::serve;
pub use sync::range_ssh_key;

use crate::ansible::{Playbook, run_playbook};
use crate::app::App;
use crate::connect::ConnectLogin;
use crate::http::{Answer, ApiError, Caller, Ctx, fail, json, ok, result};
use crate::{connect, remote};
use anyhow::{Context, anyhow};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, SecondsFormat, Utc};
use http::StatusCode;
use http::header::CACHE_CONTROL;
use lanista_core::crypto;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const VERSION: &str = "1.6.0";
const ADDRESS: &str = "192.0.2.4";
/// The user of Lanista in Guacamole. User IDs have no dash, so nobody can have this name.
const ADMIN: &str = "lanista-sync";
const SYNC_EVERY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    #[default]
    Absent,
    Deploying,
    Running,
    /// Only in answers: it should run, but the last sync failed.
    Unreachable,
    Failed,
}

/// These apply to all machines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    file_transfer: bool,
    clipboard: bool,
    sharing: bool,
    recording: bool,
    recording_days: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            file_transfer: true,
            clipboard: true,
            sharing: true,
            recording: false,
            recording_days: 30,
        }
    }
}

/// What survives a restart of Lanista. No `Debug`: it contains secrets.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    state: State,
    error: String,
    /// The name of the header that tells Guacamole who the user is: only Lanista can reach Guacamole, and only
    /// Lanista knows the name.
    #[serde(rename = "authHeader")]
    auth_header: String,
    #[serde(rename = "dbPassword")]
    db_password: String,
    settings: Settings,
}

/// The answer of `GET /guacamole`.
#[derive(Serialize)]
struct Status {
    state: State,
    version: &'static str,
    error: String,
    #[serde(rename = "lastSync")]
    last_sync: String,
    connections: usize,
    settings: Settings,
}

#[derive(Default)]
struct Service {
    now: Mutex<Now>,
    /// Locked during a sync, so that there is one at a time.
    api: Mutex<Option<sync::Api>>,
    sessions: proxy::Sessions,
    /// Where Guacamole is, for tests.
    address: OnceLock<String>,
}

#[derive(Default)]
struct Now {
    saved: Saved,
    loaded: bool,
    /// A playbook runs.
    busy: bool,
    last_sync: Option<DateTime<Utc>>,
    sync_error: String,
    connections: usize,
}

impl Now {
    fn load(&mut self, app: &App) -> anyhow::Result<()> {
        if self.loaded {
            return Ok(());
        }
        let mut saved = read_saved(app)?;
        if saved.state == State::Deploying {
            saved.state = State::Failed;
            saved.error = "Lanista was restarted during the deployment. Deploy again.".into();
        }
        (self.saved, self.loaded) = (saved, true);
        Ok(())
    }

    /// Replaces the file in one step: a half-written one would lose the database password.
    fn save(&self, app: &App) -> anyhow::Result<()> {
        let path = app.path("install/guacamole.json");
        let new = app.path("install/guacamole.json.new");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        options
            .open(&new)?
            .write_all(&serde_json::to_vec_pretty(&self.saved)?)?;
        Ok(std::fs::rename(new, path)?)
    }
}

fn read_saved(app: &App) -> anyhow::Result<Saved> {
    match std::fs::read(app.path("install/guacamole.json")) {
        Ok(data) => serde_json::from_slice(&data).context("cannot read the Guacamole settings"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(e) => Err(e).context("cannot read the Guacamole settings"),
    }
}

fn service(app: &App) -> Arc<Service> {
    app.state()
}

impl Service {
    fn address(&self) -> String {
        let address = self.address.get();
        address.map_or_else(|| format!("{ADDRESS}:8080"), Clone::clone)
    }

    fn saved(&self, app: &App) -> anyhow::Result<Saved> {
        let mut now = self.now.lock();
        now.load(app)?;
        Ok(now.saved.clone())
    }

    fn status(&self, app: &App) -> anyhow::Result<Status> {
        let mut now = self.now.lock();
        now.load(app)?;
        let (mut state, mut error) = (now.saved.state, &now.saved.error);
        if state == State::Running && !now.sync_error.is_empty() {
            (state, error) = (State::Unreachable, &now.sync_error);
        }
        let last_sync = now.last_sync;
        Ok(Status {
            state,
            version: VERSION,
            error: error.clone(),
            last_sync: last_sync.map_or(String::new(), |t| {
                t.to_rfc3339_opts(SecondsFormat::Secs, true)
            }),
            connections: now.connections,
            settings: now.saved.settings.clone(),
        })
    }

    /// Marks a playbook as running, until `end`. `change` edits what is saved with it.
    fn begin(&self, app: &App, change: impl FnOnce(&mut Saved)) -> Result<Saved, ApiError> {
        let mut now = self.now.lock();
        now.load(app)?;
        if now.busy {
            let message = "Guacamole is being deployed, updated or removed right now";
            return Err(fail(StatusCode::CONFLICT, message));
        }
        let before = now.saved.clone();
        change(&mut now.saved);
        if let Err(e) = now.save(app) {
            now.saved = before;
            return Err(e.into());
        }
        now.busy = true;
        Ok(now.saved.clone())
    }

    /// `error` is empty when all went well.
    fn end(&self, app: &App, state: State, error: String) {
        let mut now = self.now.lock();
        now.busy = false;
        now.saved.state = state;
        now.saved.error = error;
        if state == State::Absent {
            (now.last_sync, now.connections) = (None, 0);
            now.saved.auth_header.clear();
            now.saved.db_password.clear();
        }
        now.sync_error.clear();
        if let Err(e) = now.save(app) {
            tracing::error!("Guacamole: {e:#}");
        }
    }
}

fn admins_only(ctx: &Ctx) -> Result<(), ApiError> {
    if ctx.user()?.is_admin() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "only admins can manage Guacamole",
    ))
}

/// The settings and secrets of a Guacamole that runs.
fn running(ctx: &Ctx) -> Result<Arc<Service>, ApiError> {
    let service = service(&ctx.app);
    if service.saved(&ctx.app)?.state == State::Running {
        return Ok(service);
    }
    Err(fail(StatusCode::CONFLICT, "Guacamole is not running"))
}

fn bad_gateway(e: anyhow::Error) -> ApiError {
    fail(StatusCode::BAD_GATEWAY, format!("{e:#}"))
}

/// The playbook gets secrets, so what is logged here must not contain them. A panic is an error too: otherwise
/// Guacamole would be busy until the next restart.
fn play(caller: &Caller, saved: &Saved, tags: &str) -> anyhow::Result<()> {
    let app = &caller.app;
    let extra_vars: Map<String, Value> = Map::from_iter(
        [
            ("guacamole_version", Value::from(VERSION)),
            (
                "guacamole_auth_header",
                Value::from(saved.auth_header.as_str()),
            ),
            (
                "guacamole_db_password",
                Value::from(saved.db_password.as_str()),
            ),
            ("guacamole_admin", Value::from(ADMIN)),
            (
                "guacamole_recording_days",
                Value::from(saved.settings.recording_days),
            ),
        ]
        .map(|(name, value)| (name.to_owned(), value)),
    );
    // Everybody can see the arguments of a process, so the variables go through a file that only we can read
    let mut private = tempfile::NamedTempFile::new()?;
    serde_json::to_writer(&mut private, &extra_vars)?;
    std::io::Write::flush(&mut private)?;
    let playbook = Playbook {
        playbooks: vec![app.path("ansible/range-management/guacamole.yml")],
        extra_vars_files: vec![private.path().to_owned()],
        tags: tags.into(),
        log_file: Some(app.path("install/guacamole.log")),
        ..Playbook::default()
    };
    let mut error = match catch_unwind(AssertUnwindSafe(|| run_playbook(caller, playbook))) {
        Ok(Ok(_)) => return Ok(()),
        Ok(Err(e)) => e.message,
        Err(_) => "panic".into(),
    };
    for secret in [&saved.auth_header, &saved.db_password] {
        if !secret.is_empty() {
            error = error.replace(secret.as_str(), "***");
        }
    }
    tracing::error!("Guacamole playbook: {error}");
    Err(anyhow!("Ansible failed. The log says why."))
}

/// `GET /guacamole`: state and settings
pub fn get_guacamole(ctx: &Ctx) -> Answer {
    json(StatusCode::OK, &service(&ctx.app).status(&ctx.app)?)
}

/// `GET /guacamole/logs`: the log of the last deployment
pub fn get_guacamole_logs(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    match std::fs::read(ctx.app.path("install/guacamole.log")) {
        Ok(log) => ok(String::from_utf8_lossy(&log)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ok(""),
        Err(e) => Err(e.into()),
    }
}

/// `POST /guacamole/deploy`: creates, updates or repairs the VM
pub fn deploy_guacamole(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    ctx.range()?; // Ansible runs with the VMs of the admin's range
    let caller = ctx.caller()?;
    let service = service(&ctx.app);
    let saved = service.begin(&ctx.app, |saved| {
        (saved.state, saved.error) = (State::Deploying, String::new());
        if saved.auth_header.is_empty() {
            saved.auth_header = format!("X-Lanista-{}", secret());
            saved.db_password = secret();
        }
    })?;
    std::thread::spawn(move || {
        let app = &caller.app;
        if let Err(e) = play(&caller, &saved, "") {
            return service.end(app, State::Failed, e.to_string());
        }
        *service.api.lock() = None; // the database can be a new one
        service.end(app, State::Running, String::new());
        if let Err(e) = service.sync(app) {
            tracing::error!("Guacamole: {e:#}");
        }
    });
    result(StatusCode::ACCEPTED, "Guacamole deploy started")
}

/// 130 random bits in letters and digits that are the same in every program and as a header.
fn secret() -> String {
    crypto::random_from(26, "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567")
}

/// `DELETE /guacamole/deploy`: removes the VM and its recordings
pub fn remove_guacamole(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    ctx.range()?;
    let caller = ctx.caller()?;
    let service = service(&ctx.app);
    let saved = service.begin(&ctx.app, |_| {})?;
    if let Err(e) = play(&caller, &saved, "remove") {
        service.end(&ctx.app, State::Failed, e.to_string());
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }
    service.end(&ctx.app, State::Absent, String::new());
    service.sessions.clear();
    ok("Guacamole removed")
}

/// Settings that are missing stay as they are.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SettingsChange {
    file_transfer: Option<bool>,
    clipboard: Option<bool>,
    sharing: Option<bool>,
    recording: Option<bool>,
    recording_days: Option<i64>,
}

fn invalid_body(e: ApiError) -> ApiError {
    fail(
        StatusCode::BAD_REQUEST,
        format!("invalid body: {}", e.message),
    )
}

/// `PUT /guacamole/settings`
pub fn put_guacamole_settings(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let change: SettingsChange = ctx.json().map_err(invalid_body)?;
    let days = change.recording_days;
    if days.is_some_and(|d| !(1..=3650).contains(&d)) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "recordingDays must be between 1 and 3650",
        ));
    }
    let caller = ctx.caller()?;
    let service = service(&ctx.app);
    let saved = service.begin(&ctx.app, |saved| {
        let s = &mut saved.settings;
        for (to, from) in [
            (&mut s.file_transfer, change.file_transfer),
            (&mut s.clipboard, change.clipboard),
            (&mut s.sharing, change.sharing),
            (&mut s.recording, change.recording),
        ] {
            *to = from.unwrap_or(*to);
        }
        s.recording_days = days.unwrap_or(s.recording_days);
    })?;
    if saved.state == State::Running && days.is_some() {
        // The VM deletes old recordings itself, so it has to know for how long to keep them
        let (service, saved) = (service.clone(), saved.clone());
        std::thread::spawn(move || {
            let error = play(&caller, &saved, "settings").err().map_or(
                "",
                |_| "The number of days to keep recordings was not set. Deploy again.",
            );
            service.end(&caller.app, State::Running, error.into());
        });
    } else {
        service.end(&ctx.app, saved.state, saved.error);
    }
    if saved.state == State::Running {
        service.sync(&ctx.app).map_err(|e| {
            bad_gateway(e.context("The settings are saved, but Guacamole did not take them yet"))
        })?;
    }
    json(StatusCode::OK, &saved.settings)
}

/// `POST /guacamole/sync`: brings machines and permissions up to date now
pub fn sync_guacamole(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let service = running(ctx)?;
    service.sync(&ctx.app).map_err(bad_gateway)?;
    let status = service.status(&ctx.app)?;
    json(
        StatusCode::OK,
        &json!({"connections": status.connections, "lastSync": status.last_sync}),
    )
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Open {
    #[serde(rename = "proxmoxID")]
    proxmox_id: i64,
    user: String,
}

/// `POST /guacamole/open`: an address that opens a machine, or the list of machines without one
pub fn open_guacamole(ctx: &Ctx) -> Answer {
    let body: Open = ctx.json().map_err(invalid_body)?;
    let service = running(ctx)?;
    let conflict = |message: String| fail(StatusCode::CONFLICT, message);
    let mut wanted = None;
    if body.proxmox_id != 0 {
        let info = connect::load(ctx)?;
        let mut machines = info.machines.iter();
        let machine = machines
            .find(|m| m.proxmox_id == body.proxmox_id)
            .ok_or_else(|| {
                conflict(format!(
                    "Range {} has no machine {}",
                    info.range_id, body.proxmox_id
                ))
            })?;
        let name = &machine.name;
        if !machine.powered_on || !remote::range_owns_address(&info.network, &machine.ip) {
            return Err(conflict(format!(
                "{name} is powered off or has no address yet"
            )));
        }
        let fits = |l: &&ConnectLogin| {
            body.user.is_empty() || l.user.to_lowercase() == body.user.to_lowercase()
        };
        let login = machine
            .logins
            .iter()
            .find(fits)
            .ok_or_else(|| conflict(format!("Lanista knows no such login for {name}")))?;
        let connection = sync::connection_name(machine, login);
        wanted = Some((info.range_id.clone(), connection, name.clone()));
    }
    service.sync(&ctx.app).map_err(bad_gateway)?;
    let mut hash = "#/".to_owned();
    if let Some((range_id, connection, machine)) = wanted {
        let id = service
            .connection_id(range_id, connection)
            .ok_or_else(|| conflict(format!("{machine} is not in Guacamole")))?;
        hash += "client/";
        hash += &URL_SAFE_NO_PAD.encode(format!("{id}\0c\0postgresql"));
    }
    let ticket = service.sessions.ticket(ctx.user()?);
    let url = format!("/guacamole/?ticket={ticket}{hash}");
    Ok(json(StatusCode::OK, &json!({"url": url}))?.header(CACHE_CONTROL, "no-store"))
}

pub fn register_job(app: &Arc<App>) {
    let for_job = app.clone();
    if app.is_root {
        if let Err(e) = apply_snat(app) {
            tracing::error!("Guacamole network rule: {e:#}");
        }
        let every = Duration::from_secs(5);
        app.scheduler
            .register("lanista-guacamole-rule", every, move || {
                apply_snat(&for_job).context("Guacamole network rule")
            });
        return;
    }
    app.scheduler
        .register("lanista-guacamole-sync", SYNC_EVERY, move || {
            let service = service(&for_job);
            if service.saved(&for_job)?.state == State::Running {
                service.sync(&for_job)?;
            }
            Ok(())
        });
}

/// Makes connections from the VM of Guacamole look like they come from this host, which every router lets in. The
/// routers need no rule of their own, and only remote desktop and SSH get through. Without Guacamole there is no rule:
/// another machine could take its address. For the root service.
fn apply_snat(app: &App) -> anyhow::Result<()> {
    // From the file: the other service changes it
    let wanted = matches!(read_saved(app)?.state, State::Running | State::Deploying);
    let source = format!("{ADDRESS}/32");
    let iptables = |action: &str| {
        app.command("/usr/sbin/iptables")
            .args(["-w", "-t", "nat", action, "POSTROUTING"])
            .args(["-s", &source, "-d", "10.0.0.0/8", "-p", "tcp"])
            .args(["-m", "multiport", "--dports", "22,3389"])
            .args(["-j", "SNAT", "--to-source", "192.0.2.254"])
            .output()
    };
    if iptables("-C")?.status.success() == wanted {
        return Ok(());
    }
    // At the front: before the rule that hides VMs behind the host's address
    let done = iptables(if wanted { "-I" } else { "-D" })?;
    let output = [done.stdout, done.stderr].concat();
    let output = String::from_utf8_lossy(&output);
    anyhow::ensure!(done.status.success(), "{}: {}", done.status, output.trim());
    Ok(())
}

#[cfg(test)]
mod tests;
