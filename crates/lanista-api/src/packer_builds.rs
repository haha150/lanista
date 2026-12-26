//! Runs Packer in the background: who builds what, the queue, and stopping it.

use crate::app::App;
use crate::community::nat_interface_var;
use crate::log_history::{self, LogOf};
use crate::models::User;
use crate::packer_file::PackerFile;
use crate::template_vars::{VarFile, Vars, declared};
use crate::windows_esd;
use anyhow::{Context, ensure};
use chrono::{DateTime, Utc};
use lanista_core::commandmanager::{CommandManager, Metadata};
use parking_lot::Mutex;
use std::fs;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Between the starts of two builds, so that Proxmox does not get all of them at once.
const STAGGER: Duration = Duration::from_secs(3);

/// How long an abort waits for Packer to delete its VMs, which takes about 4 seconds. After that the user gets an answer.
const ABORT_WAIT: Duration = Duration::from_secs(12);

const COMPLETE: &str = "\n\n=>================\n=> Build complete!\n=>================\n\n";

/// All builds that are waiting or running. A template is built once at a time, whoever asks.
#[derive(Default)]
pub struct Builds(Mutex<Vec<Arc<Build>>>);

pub struct Build {
    /// Also the ID of its commands in the `CommandManager`.
    id: String,
    pub template: String,
    file: PathBuf,
    pub user: User,
    vars: Vars,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    aborted: bool,
    /// Set while the build runs.
    log: Option<Log>,
}

struct Log {
    id: String,
    file: PathBuf,
    start: DateTime<Utc>,
}

impl Builds {
    /// The builds that run now, not those that wait.
    pub fn running(&self) -> Vec<Arc<Build>> {
        let mut builds = self.0.lock().clone();
        builds.retain(|b| b.state.lock().log.is_some());
        builds
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.lock().is_empty()
    }

    fn remove(&self, build: &Arc<Build>) {
        self.0.lock().retain(|b| !Arc::ptr_eq(b, build));
    }
}

/// A directory of a user below `users/`.
pub fn user_path(app: &App, user: &User, rest: &str) -> PathBuf {
    app.path("users").join(user.proxmox_username()).join(rest)
}

/// Puts templates into the queue, with their Packer files, and starts at most `parallel` of them at a time.
/// Templates that somebody builds already are left out.
pub fn start(
    app: &Arc<App>,
    user: &User,
    templates: &[(String, PathBuf)],
    parallel: usize,
    vars: &Vars,
) {
    let state = app.state::<Builds>();
    let mut queue = Vec::new();
    {
        let mut builds = state.0.lock();
        for (template, file) in templates {
            if builds.iter().any(|b| b.template == *template) {
                continue;
            }
            let build = Arc::new(Build {
                id: uuid::Uuid::new_v4().to_string(),
                template: template.clone(),
                file: file.clone(),
                user: user.clone(),
                vars: vars.clone(),
                state: Mutex::default(),
            });
            builds.push(build.clone());
            queue.push(build);
        }
    }
    let workers = parallel.clamp(1, queue.len().max(1));
    let queue = Arc::new(Mutex::new(queue.into_iter()));
    for number in 0..u32::try_from(workers).unwrap_or(1) {
        let (app, queue) = (app.clone(), queue.clone());
        std::thread::spawn(move || {
            std::thread::sleep(STAGGER * number);
            loop {
                // A statement of its own, so that the others can go on
                let next = queue.lock().next();
                let Some(build) = next else { break };
                if catch_unwind(AssertUnwindSafe(|| build.run(&app))).is_err() {
                    tracing::error!("panic while building {}", build.template);
                    build.finish(&app, "failure");
                }
                app.state::<Builds>().remove(&build);
            }
        });
    }
}

/// Stops the builds of a user and empties their queue. `None` when nothing was running, or else what the user has to know
/// about VMs that are left.
pub fn abort(app: &Arc<App>, user: &User) -> Option<Vec<String>> {
    let mut builds = Vec::new();
    app.state::<Builds>().0.lock().retain(|b| {
        let mine = b.user.id() == user.id();
        if mine {
            builds.push(b.clone());
        }
        !mine
    });
    // Before any process ends: its thread must know that this was not a failure, and must not start the next build
    builds.retain(|build| build.finish(app, "aborted"));
    if builds.is_empty() {
        return None;
    }
    let mut waiting: Vec<_> = builds.iter().map(|b| b.template.clone()).collect();
    let (sender, ended) = mpsc::channel();
    for build in builds {
        let (app, sender) = (app.clone(), sender.clone());
        app.state::<CommandManager>().stop(&build.id);
        // Packer deletes its VM now, which can take a while. Or the build is between two commands, and starts the next one
        // just now.
        std::thread::spawn(move || {
            let mut quiet = 0;
            while quiet < 10 {
                std::thread::sleep(Duration::from_millis(100));
                if !app.state::<CommandManager>().stop(&build.id) {
                    quiet += 1;
                }
            }
            let left = build.left_vm(&app);
            if let Some(text) = &left {
                append(&user_path(&app, &build.user, "packer.log"), text);
            }
            let _ = sender.send((build.template.clone(), left));
        });
    }
    drop(sender);
    let end = Instant::now() + ABORT_WAIT;
    let mut warnings = Vec::new();
    while let Ok((template, left)) =
        ended.recv_timeout(end.saturating_duration_since(Instant::now()))
    {
        waiting.retain(|t| *t != template);
        warnings.extend(left);
    }
    warnings.extend(waiting.iter().map(|template| {
        format!("Packer is still deleting the VM {template}. Check in Proxmox in a few minutes that it is gone.")
    }));
    Some(warnings)
}

impl Build {
    fn run(&self, app: &App) {
        let log = {
            let mut state = self.state.lock();
            if state.aborted {
                return;
            }
            let start = Utc::now();
            let file = log_path(app, &self.user, &self.template, start);
            let id = log_history::start(app, self.log_of(), &file, start);
            state.log = Some(Log {
                id,
                file: file.clone(),
                start,
            });
            file
        };
        let status = match self.build(app, &log) {
            Ok(()) => "success",
            Err(e) => {
                tracing::error!("building {} failed: {e:#}", self.template);
                if !self.is_aborted() {
                    append(&log, &format!("Error: {e:#}\n"));
                    if let Some(text) = self.left_vm(app) {
                        append(&log, &format!("{text}\n"));
                    }
                }
                "failure"
            }
        };
        if !self.finish(app, status) {
            // Aborted: the log is in the history, and the last words of Packer may have made the file again
            let _ = fs::remove_file(&log);
        }
    }

    /// Saves the log and notes the end, once. Returns whether the build was running. After "aborted" it does not start.
    fn finish(&self, app: &App, status: &str) -> bool {
        let mut state = self.state.lock();
        state.aborted |= status == "aborted";
        let Some(log) = state.log.take() else {
            return false;
        };
        // What `lanista templates logs` shows when nothing runs
        let latest = user_path(app, &self.user, "packer.log");
        if let Err(e) = fs::read(&log.file).and_then(|text| fs::write(latest, text)) {
            tracing::error!(
                "cannot update the latest Packer log for {}: {e}",
                self.template
            );
        }
        if log.id.is_empty() {
            log_history::save(app, self.log_of(), status, &log.file, log.start);
        } else {
            log_history::finish(app, &log.id, status, &log.file, Utc::now());
        }
        true
    }

    /// After a build that did not succeed: a warning when Packer has not deleted its VM.
    fn left_vm(&self, app: &App) -> Option<String> {
        let vms = app
            .proxmox_for(&self.user)
            .and_then(|proxmox| Ok(proxmox.resources("vm")?));
        let text = match vms {
            Ok(vms) => {
                let vm = vms
                    .iter()
                    .find(|vm| vm.name == self.template && !vm.template)?;
                format!(
                    "Warning: the build left the VM {} ({}) in Proxmox. Delete it there.",
                    vm.name, vm.vmid
                )
            }
            Err(e) => format!(
                "Warning: cannot check whether the build left the VM {} in Proxmox: {e:#}",
                self.template
            ),
        };
        tracing::warn!("{text}");
        Some(text)
    }

    fn log_of(&self) -> LogOf<'_> {
        LogOf {
            user_id: self.user.id(),
            range_id: "",
            template: &self.template,
        }
    }

    pub fn is_aborted(&self) -> bool {
        self.state.lock().aborted
    }

    /// Runs a command that `abort` can end.
    pub fn command(&self, app: &App, command: Command, log: &Path) -> anyhow::Result<()> {
        ensure!(!self.is_aborted(), "the build was aborted");
        let metadata = Metadata::from([
            ("command_type".into(), "packer_build".into()),
            ("template_name".into(), self.template.clone()),
            (
                "proxmox_username".into(),
                self.user.proxmox_username().into(),
            ),
        ]);
        app.state::<CommandManager>()
            .run_and_wait(&self.id, command, log, metadata)
    }

    fn build(&self, app: &App, log: &Path) -> anyhow::Result<()> {
        fs::create_dir_all(user_path(app, &self.user, "packer/tmp"))?;
        // Of variables for several templates, each gets those that it declares
        let mut vars = self.vars.clone();
        if !vars.is_empty() {
            let declared = declared(&self.file)?;
            vars.retain(|name, _| declared.contains_key(name));
        }
        if let Some(windows) = windows_esd::wanted(&PackerFile::read(&self.file)?, &vars)? {
            let iso = windows_esd::ensure_iso(app, self, &windows, log)?;
            vars.insert("iso_file".into(), iso);
        }
        let directory = user_path(app, &self.user, "packer/tmp/vars");
        let var_file = if vars.is_empty() {
            None
        } else {
            let file = VarFile::write(&directory, &vars);
            Some(file.context("unable to write template variables")?)
        };
        let command = packer(app, &self.user, &self.file, log, var_file.as_ref())?;
        self.command(app, command, log)?;
        append(log, COMPLETE);
        Ok(())
    }
}

fn packer(
    app: &App,
    user: &User,
    file: &Path,
    log: &Path,
    vars: Option<&VarFile>,
) -> anyhow::Result<Command> {
    let config = app.config();
    let name = user.proxmox_username();
    let token = app.decrypt(user.proxmox_token_secret());
    let directory = user_path(app, user, "packer");
    let mut command = app.command("packer");
    if let Some(parent) = file.parent() {
        command.current_dir(parent);
    }
    // The token is in the environment, because everybody can see arguments
    command
        .env("PACKER_PLUGIN_PATH", app.path("resources/packer/plugins"))
        .env("PROXMOX_USERNAME", user.proxmox_token_id())
        .env(
            "PROXMOX_TOKEN",
            token.context("unable to decrypt proxmox token secret")?,
        )
        .env("PACKER_CONFIG_DIR", &directory)
        .env("PACKER_CACHE_DIR", directory.join("packer_cache"))
        .env(
            "ANSIBLE_ROLES_PATH",
            crate::ansible::roles_search_path(app, name),
        )
        .env(
            "ANSIBLE_COLLECTIONS_PATH",
            crate::ansible::collections_search_path(app, name),
        )
        .env("PKR_VAR_proxmox_password", "")
        .env("PKR_VAR_proxmox_username", "")
        .env("CHECKPOINT_DISABLE", "1")
        .env("PACKER_LOG", "1")
        .env("PACKER_LOG_PATH", log)
        .env("TMPDIR", directory.join("tmp"))
        .args(["build", "-on-error=cleanup"]);
    let ansible_home = user_path(app, user, ".ansible");
    for (name, value) in [
        ("proxmox_url", format!("{}/api2/json", config.proxmox_url)),
        ("proxmox_host", config.proxmox_node.clone()),
        (
            "proxmox_skip_tls_verify",
            config.proxmox_invalid_cert.to_string(),
        ),
        ("proxmox_pool", "SHARED".into()),
        (
            "proxmox_storage_pool",
            config.proxmox_vm_storage_pool.clone(),
        ),
        (
            "proxmox_storage_format",
            config.proxmox_vm_storage_format.clone(),
        ),
        ("iso_storage_pool", config.proxmox_iso_storage_pool.clone()),
        ("ansible_home", ansible_home.display().to_string()),
        (
            &nat_interface_var(file),
            config.lanista_nat_interface.clone(),
        ),
    ] {
        command.arg("-var").arg(format!("{name}={value}"));
    }
    if let Some(vars) = vars {
        command.arg(format!("-var-file={}", vars.path().display()));
    }
    command.arg(file);
    Ok(command)
}

fn append(log: &Path, text: &str) {
    let file = fs::OpenOptions::new().append(true).create(true).open(log);
    if let Err(e) = file.and_then(|mut f| f.write_all(text.as_bytes())) {
        tracing::error!("cannot write to {}: {e}", log.display());
    }
}

fn log_path(app: &App, user: &User, template: &str, start: DateTime<Utc>) -> PathBuf {
    let directory = user_path(app, user, "packer/log-history");
    if let Err(e) = fs::create_dir_all(&directory) {
        tracing::error!("cannot make {}: {e}", directory.display());
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let mut name = String::new();
    for c in template.chars() {
        match c {
            c if allowed(c) => name.push(c),
            _ if name.ends_with('_') => {}
            _ => name.push('_'),
        }
    }
    let name = match name.trim_matches(['.', '_', '-']) {
        "" => "template",
        name => name,
    };
    directory.join(format!(
        "{name}-{}.log",
        start.format("%Y-%m-%dT%H-%M-%S%.9fZ")
    ))
}
