//! One Git server for the whole server: GitLab in the VM ADMIN-git. It is optional.
//!
//! `sync` gives it Lanista's users and groups, `proxy` lets browsers and Git in, on a port of its own: pages that
//! users make must not have the same origin as the web UI.

mod proxy;
mod sync;
mod versions;

pub use proxy::listen;

use crate::ansible::{Playbook, run_playbook};
use crate::app::App;
use crate::http::{Answer, ApiError, Caller, Ctx, fail, json, ok, result};
use crate::models::User;
use crate::web_proxy::{Sessions, secret};
use anyhow::{Context, anyhow, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, SecondsFormat, Utc};
use http::StatusCode;
use http::header::CACHE_CONTROL;
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use versions::{Image, OWN, Registry, choose, fits, numbers};

/// What a Git server has when its version is not saved: Lanista v1.7 did not do that.
const FIRST: &str = "19.6.4";
const ADDRESS: &str = "192.0.2.5:80";
const SYNC_EVERY: Duration = Duration::from_secs(60);
/// How often to think about it. Docker Hub is asked once a day, and after an hour again when it did not answer.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
const FILE: &str = "install/git.json";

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

/// What survives a restart of Lanista. No `Debug`: it contains secrets.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    state: State,
    error: String,
    /// Where people find it, with a slash at the end.
    url: String,
    /// Where people find Lanista, without one.
    home: String,
    /// What Lanista signs with when it tells GitLab who a user is.
    jwt_secret: String,
    /// Of GitLab's administrator.
    token: String,
    /// By record ID. A new user with an old name must not get the repositories of the old one.
    accounts: BTreeMap<String, Account>,
    groups: BTreeMap<String, Team>,
    /// The last GitLab that was deployed without an error.
    installed: Image,
    /// Set before a deployment, and removed when it is done. After an error or a crash it stays: this version may have
    /// changed the database, so nothing older can be installed any more.
    starting: Option<Image>,
    /// The newest patch at Docker Hub, and when we looked, in seconds since 1970.
    newest: String,
    looked: i64,
}

impl Saved {
    /// What the data belongs to.
    fn image(&self) -> &Image {
        self.starting.as_ref().unwrap_or(&self.installed)
    }

    /// A newer version than the installed one, when `lanista git update` has one. `check` is check_for_updates.
    fn newer(&self, check: bool) -> Option<&str> {
        let found = Some(&*self.newest).filter(|v| check && fits(v));
        let newest = [Some(&*OWN.version), found].into_iter().flatten();
        let newest = newest.max_by_key(|v| numbers(v))?;
        let there = numbers(&self.installed.version)?;
        (self.state != State::Absent && numbers(newest) > Some(there)).then_some(newest)
    }
}

/// A user in GitLab.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Account {
    id: i64,
    name: String,
    /// For git, when somebody uses the API key of Lanista.
    token: String,
    token_id: i64,
}

impl Account {
    fn authorization(&self) -> String {
        let text = format!("{}:{}", self.name, self.token);
        format!("Basic {}", STANDARD.encode(text))
    }
}

/// A group in GitLab.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Team {
    id: i64,
    name: String,
}

/// GitLab wants one. Nothing is ever sent there.
fn email(name: &str) -> String {
    format!("{name}@lanista.invalid")
}

/// The answer of `GET /git`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    state: State,
    /// Installed, or being installed. Without a Git server: what a deployment would install.
    version: String,
    /// Only for admins, and only when there is one.
    #[serde(skip_serializing_if = "String::is_empty")]
    new_version: String,
    error: String,
    url: String,
    /// Of the user who asks. Empty before the first sync.
    account: String,
    last_sync: String,
    accounts: usize,
    groups: usize,
}

#[derive(Default)]
struct Service {
    now: Mutex<Now>,
    /// Locked during a sync, so that there is one at a time.
    syncing: Mutex<()>,
    sessions: Sessions,
    /// Where GitLab is, for tests.
    address: OnceLock<String>,
    registry: OnceLock<Registry>,
}

#[derive(Default)]
struct Now {
    saved: Saved,
    loaded: bool,
    /// A playbook runs.
    busy: bool,
    last_sync: Option<DateTime<Utc>>,
    sync_error: String,
}

impl Now {
    fn load(&mut self, app: &App) -> anyhow::Result<()> {
        if self.loaded {
            return Ok(());
        }
        let mut saved: Saved = match std::fs::read(app.path(FILE)) {
            Ok(data) => {
                serde_json::from_slice(&data).context("cannot read the Git server's settings")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(e).context("cannot read the Git server's settings"),
        };
        if saved.state == State::Deploying {
            saved.state = State::Failed;
            saved.error = "Lanista was restarted during the deployment. Deploy again.".into();
        }
        if saved.state != State::Absent && saved.image().version.is_empty() {
            saved.installed.version = FIRST.into();
        }
        (self.saved, self.loaded) = (saved, true);
        Ok(())
    }

    /// Replaces the file in one step: a half-written one would lose who has which account.
    fn save(&self, app: &App) -> anyhow::Result<()> {
        let new = app.path(format!("{FILE}.new"));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        options
            .open(&new)?
            .write_all(&serde_json::to_vec_pretty(&self.saved)?)?;
        Ok(std::fs::rename(new, app.path(FILE))?)
    }
}

/// Settings for git, so that a source can be a repository on our own Git server. Lanista then reads it directly and as the
/// owner of the source. Empty for other addresses.
pub fn settings_for(app: &App, owner: &str, url: &str) -> Vec<(String, String)> {
    let mut now = Now::default(); // from the file: this can be the other service
    if let Err(e) = now.load(app) {
        tracing::error!("Git server: {e:#}");
    }
    let saved = now.saved;
    let ours = !saved.url.is_empty() && url.starts_with(&saved.url);
    let (true, Some(account)) = (ours, saved.accounts.get(owner)) else {
        return Vec::new();
    };
    let direct = format!("http://{}/", service(app).address());
    vec![
        (format!("url.{direct}.insteadOf"), saved.url),
        (
            format!("http.{direct}.extraHeader"),
            format!("Authorization: {}", account.authorization()),
        ),
        // The password is only for the Git server
        (format!("http.{direct}.followRedirects"), "false".into()),
        (format!("http.{direct}.proxy"), String::new()),
    ]
}

fn service(app: &App) -> Arc<Service> {
    app.state()
}

impl Service {
    fn address(&self) -> String {
        self.address
            .get()
            .map_or_else(|| ADDRESS.into(), Clone::clone)
    }

    fn saved(&self, app: &App) -> anyhow::Result<Saved> {
        let mut now = self.now.lock();
        now.load(app)?;
        Ok(now.saved.clone())
    }

    /// Changes what is saved, or nothing when that fails.
    fn change(&self, app: &App, change: impl FnOnce(&mut Saved)) -> anyhow::Result<()> {
        let mut now = self.now.lock();
        now.load(app)?;
        let before = now.saved.clone();
        change(&mut now.saved);
        now.save(app).inspect_err(|_| now.saved = before)
    }

    fn status(&self, app: &App, user: &User) -> anyhow::Result<Status> {
        let mut now = self.now.lock();
        now.load(app)?;
        let saved = &now.saved;
        let (state, error) = match saved.state {
            State::Running if !now.sync_error.is_empty() => (State::Unreachable, &now.sync_error),
            state => (state, &saved.error),
        };
        let version = &saved.image().version;
        let newer = saved.newer(app.config().check_for_updates);
        let newer = newer.filter(|v| user.is_admin() && numbers(v) > numbers(version));
        Ok(Status {
            state,
            version: if version.is_empty() {
                OWN.version.clone()
            } else {
                version.clone()
            },
            new_version: newer.unwrap_or_default().into(),
            error: error.clone(),
            url: saved.url.clone(),
            account: saved
                .accounts
                .get(user.id())
                .map_or(String::new(), |a| a.name.clone()),
            last_sync: now.last_sync.map_or(String::new(), |t| {
                t.to_rfc3339_opts(SecondsFormat::Secs, true)
            }),
            accounts: saved.accounts.len(),
            groups: saved.groups.len(),
        })
    }

    fn registry(&self) -> &Registry {
        self.registry.get_or_init(Registry::default)
    }

    /// Asks Docker Hub, at most once a day. An error is no problem: there is another try in an hour.
    fn look_for_update(&self, app: &App, now: DateTime<Utc>) -> anyhow::Result<()> {
        let saved = self.saved(app)?;
        let fresh = (0..24 * 60 * 60).contains(&(now.timestamp() - saved.looked));
        if saved.state == State::Absent
            || !app.config().check_for_updates
            || (fits(&saved.newest) && fresh)
        {
            return Ok(());
        }
        match self.registry().newest() {
            Ok(newest) => self.found(app, newest, now),
            Err(e) => {
                tracing::debug!("Could not look for a new GitLab: {e:#}");
                Ok(())
            }
        }
    }

    fn found(&self, app: &App, newest: String, now: DateTime<Utc>) -> anyhow::Result<()> {
        self.change(app, |saved| {
            (saved.newest, saved.looked) = (newest, now.timestamp());
        })
    }

    /// Marks a playbook as running, until `end`.
    fn begin(&self, app: &App, change: impl FnOnce(&mut Saved)) -> Result<Saved, ApiError> {
        {
            let mut now = self.now.lock();
            now.load(app)?;
            if now.busy {
                let message = "The Git server is being deployed, updated or removed right now";
                return Err(fail(StatusCode::CONFLICT, message));
            }
            now.busy = true;
        }
        let changed = self.change(app, change).and_then(|()| self.saved(app));
        changed.map_err(|e| {
            self.now.lock().busy = false;
            e.into()
        })
    }

    /// `error` is empty when all went well.
    fn end(&self, app: &App, state: State, error: String) {
        let done = self.change(app, |saved| {
            if state == State::Absent {
                *saved = Saved::default(); // the accounts went with the VM
            }
            (saved.state, saved.error) = (state, error);
        });
        if let Err(e) = done {
            tracing::error!("Git server: {e:#}");
        }
        let mut now = self.now.lock();
        now.busy = false;
        now.sync_error.clear();
        if state == State::Absent {
            now.last_sync = None;
        }
    }
}

fn admins_only(ctx: &Ctx) -> Result<(), ApiError> {
    if ctx.user()?.is_admin() {
        return Ok(());
    }
    let message = "only admins can manage the Git server";
    Err(fail(StatusCode::FORBIDDEN, message))
}

fn running(ctx: &Ctx) -> Result<Arc<Service>, ApiError> {
    let service = service(&ctx.app);
    if service.saved(&ctx.app)?.state == State::Running {
        return Ok(service);
    }
    Err(fail(StatusCode::CONFLICT, "The Git server is not running"))
}

fn bad_gateway(e: anyhow::Error) -> ApiError {
    fail(StatusCode::BAD_GATEWAY, format!("{e:#}"))
}

/// Returns the new token of GitLab's administrator, or nothing when the old one still works. The playbook gets secrets, so
/// what is logged here must not contain them. A panic is an error too: otherwise the service would be busy until the next restart.
/// `started` becomes true when the playbook got as far as starting the image, also when it fails after that.
fn play(caller: &Caller, saved: &Saved, tags: &str, started: &mut bool) -> anyhow::Result<String> {
    let app = &caller.app;
    let mut token = tempfile::NamedTempFile::new()?;
    let start = tempfile::NamedTempFile::new()?;
    let image = saved.image();
    let extra_vars: Map<String, Value> = Map::from_iter(
        [
            ("git_version", &*image.version),
            ("git_digest", &image.digest),
            (
                "git_started_file",
                start.path().to_str().context("temporary directory")?,
            ),
            ("git_jwt_secret", &saved.jwt_secret),
            ("git_url", &saved.url),
            ("git_token", &saved.token),
            (
                "git_token_file",
                token.path().to_str().context("temporary directory")?,
            ),
        ]
        .map(|(name, value)| (name.to_owned(), value.into())),
    );
    // Everybody can see the arguments of a process, so the variables go through a file that only we can read
    let mut private = tempfile::NamedTempFile::new()?;
    serde_json::to_writer(&mut private, &extra_vars)?;
    private.flush()?;
    let playbook = Playbook {
        playbooks: vec![app.path("ansible/range-management/git.yml")],
        extra_vars_files: vec![private.path().to_owned()],
        tags: tags.into(),
        log_file: Some(app.path("install/git.log")),
        ..Playbook::default()
    };
    let done = catch_unwind(AssertUnwindSafe(|| run_playbook(caller, playbook)));
    // When it cannot be read, it is safer to think that the database has changed
    *started = std::fs::read(start.path()).map_or(true, |text| !text.is_empty());
    let mut error = match done {
        Ok(Ok(_)) => {
            // By its name: Ansible replaces the file
            let text = std::fs::read_to_string(token.path())?;
            token.as_file_mut().set_len(0)?;
            return Ok(text.trim().to_owned());
        }
        Ok(Err(e)) => e.message,
        Err(_) => "panic".into(),
    };
    for secret in [&saved.jwt_secret, &saved.token] {
        if !secret.is_empty() {
            error = error.replace(secret.as_str(), "***");
        }
    }
    tracing::error!("Git server playbook: {error}");
    Err(anyhow!("Ansible failed. The log says why."))
}

/// `GET /git`: does it run, and where
pub fn get_git(ctx: &Ctx) -> Answer {
    let status = service(&ctx.app).status(&ctx.app, ctx.user()?)?;
    json(StatusCode::OK, &status)
}

/// `GET /git/logs`: the log of the last deployment
pub fn get_git_logs(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    match std::fs::read(ctx.app.path("install/git.log")) {
        Ok(log) => ok(String::from_utf8_lossy(&log)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ok(""),
        Err(e) => Err(e.into()),
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Deploy {
    /// How the admin reaches Lanista: the Git server gets the same name.
    home: String,
    /// Another address for the Git server, behind a proxy for example.
    url: String,
    /// Installs the newest patch of GitLab. Which one that is, only the server decides.
    update: bool,
}

/// `https://name` or `https://name:port`, without anything else.
fn origin(address: &str) -> anyhow::Result<url::Url> {
    let url = url::Url::parse(address.trim_end_matches('/'))
        .with_context(|| format!("{address:?} is not an address"))?;
    let plain = url.scheme() == "https"
        && url.has_host()
        && url.path() == "/"
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    ensure!(
        plain,
        "{address:?} must be like https://lanista.example.com"
    );
    Ok(url)
}

/// Returns `url` and `home` as they are saved. What is missing stays as it was.
fn addresses(body: &Deploy, saved: &Saved, port: i64) -> anyhow::Result<(String, String)> {
    let home = match (body.home.as_str(), saved.home.as_str()) {
        ("", "") => anyhow::bail!("home is missing: the address of Lanista"),
        ("", old) => origin(old)?,
        (new, _) => origin(new)?,
    };
    let url = if !body.url.is_empty() {
        origin(&body.url)?
    } else if !saved.url.is_empty() {
        origin(&saved.url)?
    } else {
        let mut url = home.clone();
        let port = u16::try_from(port).context("git_port")?;
        let done = url.set_port(Some(port));
        done.map_err(|()| anyhow!("the address has no port"))?;
        url
    };
    let home = home.as_str().trim_end_matches('/').to_owned();
    Ok((url.into(), home))
}

/// `POST /git/deploy`: creates, updates or repairs the VM
pub fn deploy_git(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    ctx.range()?; // Ansible runs with the VMs of the admin's range
    let invalid = |message: String| fail(StatusCode::BAD_REQUEST, message);
    let body: Deploy = ctx
        .json()
        .map_err(|e| invalid(format!("invalid body: {}", e.message)))?;
    let caller = ctx.caller()?;
    let service = service(&ctx.app);
    let before = service.saved(&ctx.app)?;
    let conflict = |message: String| fail(StatusCode::CONFLICT, message);
    if body.update && before.state == State::Absent {
        return Err(conflict(
            "There is no Git server yet. Deploy it first".into(),
        ));
    }
    let (url, home) = addresses(&body, &before, ctx.app.config().git_port)
        .map_err(|e| invalid(format!("{e:#}")))?;
    let mut found = None;
    if body.update {
        let newest = service.registry().find().map_err(|e| {
            bad_gateway(e.context("Cannot find out what the newest GitLab is. Nothing was changed"))
        })?;
        service.found(&ctx.app, newest.version.clone(), Utc::now())?;
        found = Some(newest);
    }
    let image = choose(&before, found).map_err(|e| conflict(format!("{e:#}")))?;
    if body.update && before.state == State::Running && image.version == before.image().version {
        let message = "There is no newer patch: the Git server has GitLab";
        return ok(format!("{message} {}", image.version));
    }
    let version = image.version.clone();
    let mut unfinished = None;
    let saved = service.begin(&ctx.app, |saved| {
        unfinished = saved.starting.replace(image);
        (saved.state, saved.error) = (State::Deploying, String::new());
        (saved.url, saved.home) = (url, home);
        if saved.jwt_secret.is_empty() {
            saved.jwt_secret = secret() + &secret();
        }
    })?;
    std::thread::spawn(move || {
        let app = &caller.app;
        let mut started = false;
        let done = play(&caller, &saved, "", &mut started).and_then(|token| {
            service.change(app, |saved| {
                if !token.is_empty() {
                    saved.token = token;
                }
                saved.installed = saved.starting.take().unwrap_or_default();
            })
        });
        if let Err(e) = done {
            let mut error =
                format!("{e:#} The repositories are still there. Deploy again to repair it.");
            if before.image().version.is_empty() {
                error = format!("{e:#} Deploy again to repair it.");
            }
            if !started {
                error = format!("{error} GitLab {version} was not started yet.");
                let back = service.change(app, |saved| saved.starting = unfinished);
                if let Err(e) = back {
                    tracing::error!("Git server: {e:#}");
                }
            }
            return service.end(app, State::Failed, error);
        }
        service.end(app, State::Running, String::new());
        if let Err(e) = service.sync(app) {
            tracing::error!("Git server: {e:#}");
        }
    });
    result(StatusCode::ACCEPTED, "Git server deploy started")
}

/// `DELETE /git/deploy`: removes the VM with all repositories
pub fn remove_git(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    ctx.range()?;
    let caller = ctx.caller()?;
    let service = service(&ctx.app);
    let saved = service.begin(&ctx.app, |_| {})?;
    if let Err(e) = play(&caller, &saved, "remove", &mut false) {
        service.end(&ctx.app, State::Failed, e.to_string());
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }
    service.end(&ctx.app, State::Absent, String::new());
    service.sessions.clear();
    ok("Git server removed")
}

/// `POST /git/sync`: brings accounts and groups up to date now
pub fn sync_git(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let service = running(ctx)?;
    service.sync(&ctx.app).map_err(bad_gateway)?;
    json(StatusCode::OK, &service.status(&ctx.app, ctx.user()?)?)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Open {
    /// The page, for example `/red-team/tools`.
    path: String,
}

/// `POST /git/open`: an address that signs the user in
pub fn open_git(ctx: &Ctx) -> Answer {
    let body: Open = ctx.json()?;
    let service = running(ctx)?;
    let user = ctx.user()?;
    let mut saved = service.saved(&ctx.app)?;
    if saved
        .accounts
        .get(user.id())
        .is_none_or(|a| a.token.is_empty())
    {
        service.sync(&ctx.app).map_err(bad_gateway)?; // a new user
        saved = service.saved(&ctx.app)?;
    }
    let path = utf8_percent_encode(proxy::own_path(&body.path), NON_ALPHANUMERIC);
    let ticket = service.sessions.ticket(user);
    let url = format!(
        "{}{}?ticket={ticket}&to={path}",
        saved.url,
        &proxy::ENTER[1..]
    );
    Ok(json(StatusCode::OK, &json!({"url": url}))?.header(CACHE_CONTROL, "no-store"))
}

/// The installed version and the newer one, for the alerts.
pub fn update(app: &App) -> Option<(String, String)> {
    let saved = service(app).saved(app).ok()?;
    let newer = saved.newer(app.config().check_for_updates)?;
    Some((saved.installed.version.clone(), newer.to_owned()))
}

pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let for_updates = app.clone();
    app.scheduler
        .register("gitlab-update-check", LOOK_EVERY, move || {
            service(&for_updates).look_for_update(&for_updates, Utc::now())
        });
    let for_job = app.clone();
    app.scheduler
        .register("lanista-git-sync", SYNC_EVERY, move || {
            let service = service(&for_job);
            if service.saved(&for_job)?.state == State::Running {
                service.sync(&for_job)?;
            }
            Ok(())
        });
}

#[cfg(test)]
mod tests;
