//! Backups of Lanista itself: its database, settings, ranges, roles, templates and keys. Not the VMs, which Proxmox can
//! back up.
//!
//! A backup is a tar archive that gpg encrypts with a password, so it can be opened without Lanista too:
//! `gpg -d FILE | tar -xz`. `lanista-server --backup` makes one, and the service that runs as root does it every day when
//! `backup_directory` is set. `restore` puts one back.

pub mod restore;

use crate::app::App;
use crate::dto::BackupsResponse;
use crate::http::{Answer, Ctx, fail, failed, json, ok};
use crate::models::{Table, TailnetRecord};
use anyhow::{Context, bail, ensure};
use chrono::{DateTime, SecondsFormat, Utc};
use http::StatusCode;
use parking_lot::Mutex;
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

/// The password of the daily backups. Not in config.yml: Ansible gets that file, with the roles of users.
pub const PASSWORD_FILE: &str = "/etc/lanista/backup-password";
const WIREGUARD: &str = "/etc/wireguard";
const TAILNETS: &str = "/var/lib/lanista-tailnets";
const HOUR: Duration = Duration::from_secs(60 * 60);

/// What is in a backup of the folder of Lanista, with the same names. The rest comes with the program or is made again.
pub const PARTS: [&str; 11] = [
    "ranges",
    "users",
    "blueprints",
    "sources",
    "resources/global-roles",
    "resources/global-collections",
    "resources/.ansible-subscription",
    "install/root-api-key",
    "install/guacamole.json",
    "install/git.json",
    "install/default-roles.json",
];

/// Those of root come with the installation, and must fit its version.
const EXCLUDED: [&str; 6] = [
    "users/root",
    "users/*/packer/packer_cache/*",
    "users/*/packer/tmp/*",
    "users/*/.ansible/tmp/*",
    "ranges/*/rdp.zip",
    "ranges/*/.tmp-range-config.yml",
];

/// Describes a backup, in the backup.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub version: String,
    pub created: String,
    pub server: String,
    pub public_ip: String,
    /// The VMs and templates in the pools of Proxmox: how Lanista knows whose they are.
    pub vms: Vec<KnownVm>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownVm {
    pub id: i64,
    pub name: String,
    pub pool: String,
    pub template: bool,
}

/// How the last backup went. The root service writes it, both read it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// In seconds since 1970; 0: never.
    time: i64,
    file: String,
    size: u64,
    /// The backups are on the same disk as Lanista, and get lost with it.
    same_disk: bool,
    /// Why the newest attempt failed.
    error: String,
}

pub struct Backup {
    pub file: PathBuf,
    pub size: u64,
    /// What is not in it, and why.
    pub warning: Option<String>,
}

/// Names of this server's backups. Servers can share a folder.
fn prefix(app: &App) -> String {
    let node = &app.config().proxmox_node;
    format!(
        "lanista-backup-{}-",
        if node.is_empty() { "server" } else { node }
    )
}

/// A temporary folder that nobody else can look into.
pub fn private_folder(prefix: &str, inside: &Path) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(prefix)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(inside)
}

/// Makes a backup in a folder that exists. Lanista can keep running.
pub fn create(app: &App, directory: &Path, password: &str) -> anyhow::Result<Backup> {
    // Not made here: when a disk or network share is missing, the backup would land on the disk of this server
    ensure!(
        directory.is_dir(),
        "there is no folder {}",
        directory.display()
    );
    let stage = private_folder(".backup-", &app.path(""))?;
    let now = Utc::now();
    let (vms, warning) = match known_vms(app) {
        Ok(vms) => (vms, None),
        Err(e) => {
            let text = format!(
                "Proxmox does not answer, so it is not saved which VMs belong to which range: {e:#}"
            );
            (Vec::new(), Some(text))
        }
    };
    let config = app.config();
    let manifest = Manifest {
        version: app.version.clone(),
        created: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        server: config.proxmox_node.clone(),
        public_ip: config.proxmox_public_ip.clone(),
        vms,
    };
    fs::write(
        stage.path().join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    // A copy of one moment, although the services keep writing
    let copy = stage.path().join("data.db");
    app.db
        .sql()
        .execute("VACUUM INTO ?", [copy.to_string_lossy()])
        .context("cannot copy the database")?;
    copy_tailnets(app, &stage.path().join("tailnets"))?;

    let mut tar = Command::new("tar");
    tar.args(["-cz", "--anchored", "--wildcards"]);
    tar.args(EXCLUDED.map(|name| format!("--exclude={name}")));
    tar.args(
        ["manifest.json", "data.db", "tailnets"]
            .map(|name| in_folder(stage.path(), name))
            .concat(),
    );
    let data = PathBuf::from(&config.data_directory);
    let here = PARTS.iter().map(|name| (app.path(""), *name));
    let others = [(app.path(""), "config.yml"), (data, "storage")];
    for (folder, name) in others.into_iter().chain(here) {
        if folder.join(name).exists() {
            tar.args(in_folder(&folder, name));
        }
    }
    let keys = app.host_path(WIREGUARD);
    for name in wireguard_files(&keys)? {
        let folder = keys.parent().context("a path without a folder")?;
        tar.args(in_folder(folder, &format!("wireguard/{name}")));
    }

    let name = format!("{}{}.tar.gz.gpg", prefix(app), now.format("%Y%m%d-%H%M%S"));
    let file = directory.join(name);
    let partial = file.with_extension("partial");
    let done = encrypt(tar, password, &partial)
        .and_then(|()| Ok(fs::File::open(&partial)?.sync_all()?))
        .and_then(|()| Ok(fs::rename(&partial, &file)?));
    if let Err(e) = done {
        let _ = fs::remove_file(&partial);
        return Err(e.context(format!("cannot write {}", file.display())));
    }
    let size = file.metadata()?.len();
    Ok(Backup {
        file,
        size,
        warning,
    })
}

fn in_folder(folder: &Path, name: &str) -> [String; 3] {
    ["-C".into(), folder.display().to_string(), name.into()]
}

fn known_vms(app: &App) -> anyhow::Result<Vec<KnownVm>> {
    let all = app.root_proxmox()?.resources("vm")?;
    let ours = all.into_iter().filter(|vm| !vm.pool.is_empty());
    Ok(ours
        .map(|vm| KnownVm {
            id: vm.vmid,
            name: vm.name,
            pool: vm.pool,
            template: vm.template,
        })
        .collect())
}

/// The keys of the server and of the users. There can be files of somebody else too.
fn wireguard_files(directory: &Path) -> anyhow::Result<Vec<String>> {
    let ours =
        Regex::new(r"^(wg0\.conf|server-(private|public)-key|.+-client-(private|public)-key)$")?;
    let mut names = Vec::new();
    if directory.is_dir() {
        for entry in fs::read_dir(directory)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if ours.is_match(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    Ok(names)
}

/// The keys and devices of the tailnets.
fn copy_tailnets(app: &App, to: &Path) -> anyhow::Result<()> {
    fs::create_dir(to)?;
    for tailnet in TailnetRecord::all(&app.db)? {
        let from = app.host_path(TAILNETS).join(tailnet.name());
        let to = to.join(tailnet.name());
        fs::create_dir(&to)?;
        let copy = || -> anyhow::Result<()> {
            fs::copy(from.join("noise.key"), to.join("noise.key"))?;
            let (database, copy) = (from.join("db.sqlite"), to.join("db.sqlite"));
            if from.join("db.sqlite-shm").exists() {
                // Its server runs. Reading makes no new files, which would belong to root
                Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?
                    .execute("VACUUM INTO ?", [copy.to_string_lossy()])?;
            } else {
                fs::copy(&database, &copy)?;
            }
            Ok(())
        };
        copy().with_context(|| format!("cannot copy tailnet {}", tailnet.name()))?;
    }
    Ok(())
}

/// A folder for gpg, which wants one for itself, with the password.
struct Gpg(tempfile::TempDir);

impl Gpg {
    fn new(password: &str) -> anyhow::Result<Self> {
        ensure!(!password.is_empty(), "the password is empty");
        ensure!(
            !password.contains(['\n', '\r', '\0']),
            "the password must be one line"
        );
        let home = private_folder("lanista-gpg-", &std::env::temp_dir())?;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(home.path().join("password"))?
            .write_all(password.as_bytes())?;
        Ok(Self(home))
    }

    fn command(&self) -> Command {
        let mut command = Command::new("gpg");
        command.args(["--batch", "--quiet", "--no-tty", "--homedir"]);
        command.arg(self.0.path());
        command.args([
            "--no-symkey-cache",
            "--pinentry-mode",
            "loopback",
            "--passphrase-file",
        ]);
        command.arg(self.0.path().join("password"));
        command
    }
}

impl Drop for Gpg {
    fn drop(&mut self) {
        let mut stop = Command::new("gpgconf");
        stop.arg("--homedir").arg(self.0.path());
        stop.args(["--kill", "gpg-agent"]);
        let _ = stop.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// The last lines a program wrote, for an error.
fn told(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines: Vec<_> = text.trim().lines().collect();
    lines[lines.len().saturating_sub(3)..].join("; ")
}

/// Runs `from | to`.
fn pipe(from: &mut Command, to: &mut Command) -> anyhow::Result<[std::process::Output; 2]> {
    let name = |command: &Command| command.get_program().to_string_lossy().into_owned();
    let mut first = from
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| name(from))?;
    let output = first.stdout.take().context("no output")?;
    let second = to
        .stdin(output)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| name(to));
    let second = match second {
        Ok(child) => child,
        Err(e) => {
            let _ = first.kill();
            let _ = first.wait();
            return Err(e);
        }
    };
    // Both at once: one that writes many warnings would otherwise wait for a reader forever
    let first = std::thread::spawn(move || first.wait_with_output());
    let second = second.wait_with_output()?;
    let first = first.join().ok().context("a thread stopped")??;
    Ok([first, second])
}

fn encrypt(mut tar: Command, password: &str, to: &Path) -> anyhow::Result<()> {
    let gpg = Gpg::new(password)?;
    // Only for root, also while it is written
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(to)?;
    let mut encrypt = gpg.command();
    encrypt.args([
        "--yes",
        "--symmetric",
        "--cipher-algo",
        "AES256",
        "--compress-algo",
        "none",
    ]);
    encrypt.args([
        "--s2k-digest-algo",
        "SHA512",
        "--s2k-count",
        "65011712",
        "--output",
    ]);
    encrypt.arg(to);
    let [tar, gpg] = pipe(&mut tar, &mut encrypt)?;
    ensure!(gpg.status.success(), "gpg: {}", told(&gpg.stderr));
    // 1: a file changed while it was read, such as the log of a deployment
    ensure!(
        matches!(tar.status.code(), Some(0 | 1)),
        "tar: {}",
        told(&tar.stderr)
    );
    Ok(())
}

/// Unpacks a backup into an empty folder and returns its description. Nothing in it counts before gpg has checked it all.
pub fn open(file: &Path, password: &str, to: &Path) -> anyhow::Result<Manifest> {
    ensure!(file.is_file(), "there is no file {}", file.display());
    let gpg = Gpg::new(password)?;
    let mut decrypt = gpg.command();
    decrypt.arg("--decrypt").arg(file);
    let mut tar = Command::new("tar");
    tar.args(["-xzp", "-C"]).arg(to);
    let [gpg, tar] = pipe(&mut decrypt, &mut tar)?;
    // When tar stops first, gpg cannot write any more
    if gpg.status.code() == Some(2) && !tar.status.success() && told(&gpg.stderr).contains("write")
    {
        bail!("tar: {}", told(&tar.stderr));
    }
    ensure!(
        gpg.status.success(),
        "the password is wrong, or the file is damaged ({})",
        told(&gpg.stderr)
    );
    ensure!(tar.status.success(), "tar: {}", told(&tar.stderr));
    let manifest = fs::read(to.join("manifest.json")).context("this is no backup of Lanista")?;
    Ok(serde_json::from_slice(&manifest)?)
}

/// The password of the daily backups, if there is one.
pub fn daily_password(app: &App) -> anyhow::Result<Option<String>> {
    match fs::read_to_string(app.host_path(PASSWORD_FILE)) {
        Ok(text) => Ok(Some(text.trim_end_matches(['\n', '\r']).to_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context(PASSWORD_FILE),
    }
}

pub fn set_daily_password(app: &App, password: &str) -> anyhow::Result<()> {
    let path = app.host_path(PASSWORD_FILE);
    let folder = path.parent().context("a path without a folder")?;
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?; // mode 0600
    writeln!(file, "{password}")?;
    file.persist(&path).context(PASSWORD_FILE)?;
    Ok(())
}

/// Turns the daily backups on, or off with an empty folder.
pub fn set_directory(app: &App, directory: &str) -> anyhow::Result<()> {
    let path = app.path("config.yml");
    let text = fs::read_to_string(&path)?;
    let value = serde_yaml::to_string(directory)?;
    // In place: the file keeps its owner and mode
    fs::write(
        &path,
        crate::cluster::set_line(&text, "backup_directory", value.trim()),
    )?;
    Ok(())
}

fn state_file(app: &App) -> PathBuf {
    app.path("install/backup.json")
}

fn read_state(app: &App) -> State {
    let text = fs::read(state_file(app)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn write_state(app: &App, state: &State) -> anyhow::Result<()> {
    let path = state_file(app);
    let mut file = tempfile::NamedTempFile::new_in(app.path("install"))?;
    file.write_all(&serde_json::to_vec_pretty(state)?)?;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))?;
    file.persist(path)?;
    Ok(())
}

/// Makes the backup of the day, removes old ones, and writes down how it went.
pub fn run_daily(app: &App) -> anyhow::Result<Backup> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock();
    let config = app.config();
    let directory = Path::new(&config.backup_directory);
    let run = || {
        ensure!(
            !config.backup_directory.is_empty(),
            "daily backups are off. Turn them on with: sudo lanista-server --backup-daily FOLDER"
        );
        let password = daily_password(app)?
            .with_context(|| format!("there is no password in {PASSWORD_FILE}"))?;
        create(app, directory, &password)
    };
    let mut state = read_state(app);
    let made = run();
    match &made {
        Ok(backup) => {
            if let Err(e) = remove_old(app, directory, config.backup_keep) {
                tracing::error!("cannot remove old backups: {e:#}");
            }
            let disk = |path: &Path| path.metadata().map(|m| m.dev()).ok();
            state = State {
                time: Utc::now().timestamp(),
                file: backup.file.display().to_string(),
                size: backup.size,
                same_disk: disk(directory) == disk(&app.path("")),
                error: backup.warning.clone().unwrap_or_default(),
            };
        }
        Err(e) => state.error = format!("{e:#}"),
    }
    write_state(app, &state)?;
    made
}

/// Keeps the newest backups of this server.
fn remove_old(app: &App, directory: &Path, keep: i64) -> anyhow::Result<()> {
    let ours = Regex::new(&format!(
        r"^{}\d{{8}}-\d{{6}}\.tar\.gz\.(gpg|partial)$",
        regex::escape(&prefix(app))
    ))?;
    let mut complete = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !ours.is_match(&name) {
            continue;
        }
        if name.ends_with(".gpg") {
            complete.push(entry.path());
        } else if !crate::files::changed_within(&entry.path(), 24 * HOUR) {
            fs::remove_file(entry.path())?; // the server stopped while it wrote this one
        }
    }
    complete.sort();
    let keep = usize::try_from(keep).unwrap_or(1).max(1);
    for old in &complete[..complete.len().saturating_sub(keep)] {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// Looks every hour, so that a backup that failed is tried again soon.
pub fn register_job(app: &Arc<App>) {
    if !app.is_root {
        return;
    }
    let job = app.clone();
    app.scheduler.register("lanista-backup", HOUR, move || {
        if is_due(&job, Utc::now()) {
            run_daily(&job).context("the daily backup failed")?;
        }
        Ok(())
    });
}

fn is_due(app: &App, now: DateTime<Utc>) -> bool {
    let age = now.timestamp() - read_state(app).time;
    // A little less than a day, or it would be an hour later every day
    let recent = (0..(23 * 60 + 30) * 60).contains(&age);
    !app.config().backup_directory.is_empty() && !recent
}

fn is_late(state: &State) -> bool {
    Utc::now().timestamp() - state.time > 2 * 24 * 60 * 60
}

/// What is wrong with the daily backups, for the alerts.
pub fn problem(app: &App) -> Option<String> {
    if app.config().backup_directory.is_empty() {
        return None;
    }
    let state = read_state(app);
    if !state.error.is_empty() {
        return Some(format!(
            "The daily backup of Lanista failed: {}",
            state.error
        ));
    }
    is_late(&state).then(|| "There was no backup of Lanista for more than two days".into())
}

fn admins_only(ctx: &Ctx) -> Result<(), crate::http::ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "You are not an admin and cannot use backups",
    ))
}

/// `GET /backups`: whether there are daily backups, and how the last one went.
pub fn get_backups(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let config = ctx.app.config();
    let state = read_state(&ctx.app);
    let daily = !config.backup_directory.is_empty();
    let late = is_late(&state);
    let time = DateTime::from_timestamp(state.time, 0).filter(|_| state.time > 0);
    json(
        StatusCode::OK,
        &BackupsResponse {
            daily,
            directory: config.backup_directory.clone(),
            keep: config.backup_keep,
            last_time: time.map_or(String::new(), |t| {
                t.to_rfc3339_opts(SecondsFormat::Secs, true)
            }),
            last_file: state.file,
            last_size: i64::try_from(state.size).unwrap_or(i64::MAX),
            same_disk: state.same_disk,
            late: daily && late,
            error: if daily { state.error } else { String::new() },
        },
    )
}

/// `POST /backups`: makes one now, as the daily ones.
pub fn create_backup(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    if ctx.app.config().backup_directory.is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            "Choose a folder and a password first. On the server: sudo lanista-server --backup-daily FOLDER",
        ));
    }
    let backup = run_daily(&ctx.app).map_err(|e| failed("The backup failed")(format!("{e:#}")))?;
    ok(format!("Made {}", backup.file.display()))
}

#[cfg(test)]
mod tests;
