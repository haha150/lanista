//! `lanista-server --upgrade` downloads the newest release and runs its `--update`. If that fails or the new version does
//! not answer, the saved version is put back.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Error, Result, anyhow, bail};
use lanista_core::config::Config;
use lanista_core::release::{self, Source};
use nix::fcntl::{Flock, FlockArg};
use nix::libc::O_NOFOLLOW;
use nix::sys::signal::{SigSet, Signal};
use walkdir::WalkDir;

use crate::logging::{log, say};
use crate::process::{self, command, stdout_of};
use crate::{INSTALL_PATH, VERSION, config, file};

/// Tells `--update` that the installed version is saved already.
const SAVED_VERSION_ENV: &str = "LANISTA_VERSION_SAVED";

/// How many saved versions stay in `previous-versions`.
pub const KEEP: usize = 3;

/// The services of an installed server. Tests use pretend ones.
pub trait Services {
    fn stop(&self) -> Result<()>;
    fn start(&self) -> Result<()>;
    /// Whether everything works. With a version, the installed program has to be that one.
    fn healthy(&self, version: Option<&str>) -> Result<()>;
}

/// An installed server.
pub struct Install<S> {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub services: S,
}

impl Install<Systemd> {
    pub fn here(config: &Config) -> Self {
        Self {
            root: INSTALL_PATH.into(),
            data_dir: config::data_dir(config),
            services: Systemd {
                ports: [config.port, config.admin_port],
            },
        }
    }
}

impl<S: Services> Install<S> {
    /// What an update can change: where it is, and what it is called in the saved version.
    fn parts(&self) -> [(PathBuf, &'static str); 5] {
        [
            (self.root.join("ansible"), "ansible"),
            (self.root.join("packer"), "packer"),
            (self.root.join("config.yml"), "config.yml"),
            (self.root.join("lanista-server"), "lanista-server"),
            (self.data_dir.clone(), "database"),
        ]
    }

    /// Copies the installed version, with its database, to `previous-versions`. The services must be stopped.
    pub fn save(&self) -> Result<PathBuf> {
        let all = self.root.join("previous-versions");
        file::make_dir(&all, 0o755)?;
        remove_old_versions(&self.root, KEEP - 1)?; // first, they take space
        self.check_space(&all)?;
        let dir = all.join(chrono::Utc::now().format("%Y%m%d-%H%M%S%.3f").to_string());
        // The database and config hold secrets
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .with_context(|| dir.display().to_string())?;
        for (from, name) in self.parts() {
            if from.exists() {
                copy_all(&from, &dir.join(name))?;
            }
        }
        nix::unistd::sync(); // it has to survive a power cut during the update
        Ok(dir)
    }

    /// Makes sure a copy fits, with 1 GB to spare for the new version.
    fn check_space(&self, dir: &Path) -> Result<()> {
        let mut need: u64 = 1 << 30;
        for (from, _) in self.parts() {
            for entry in WalkDir::new(&from) {
                match entry {
                    Ok(entry) if entry.file_type().is_file() => {
                        need += entry.metadata().map_or(0, |info| info.len())
                    }
                    Ok(_) => {}
                    Err(err)
                        if err
                            .io_error()
                            .is_some_and(|err| err.kind() == io::ErrorKind::NotFound) => {}
                    Err(err) => return Err(err.into()),
                }
            }
        }
        let disk = nix::sys::statvfs::statvfs(dir)?;
        let free = disk.blocks_available() * disk.fragment_size();
        if free < need {
            bail!(
                "not enough disk space in {} to save the installed version: {} MB free, {} MB needed",
                dir.display(),
                free >> 20,
                need >> 20
            );
        }
        Ok(())
    }

    /// Puts a saved version back. The services must be stopped.
    fn restore(&self, dir: &Path) -> Result<()> {
        for (to, name) in self.parts() {
            let from = dir.join(name);
            if !from.exists() {
                continue;
            }
            if from.is_dir() {
                // Only what is in it: the folder can be a mounted disk
                file::make_dir(&to, 0o755)?;
                for entry in fs::read_dir(&to)? {
                    file::remove(&entry?.path())?;
                }
                copy_all(&from.join("."), &to)?;
            } else {
                let fresh = file::with_suffix(&to, ".restore"); // a running program can be replaced, but not written to
                file::remove(&fresh)?;
                copy_all(&from, &fresh)?;
                fs::rename(&fresh, &to)?;
            }
        }
        nix::unistd::sync();
        Ok(())
    }

    /// Installs the new version with `run`. The returned error says which version runs afterwards.
    pub fn upgrade(
        &self,
        version: &str,
        run: impl FnOnce(&Path) -> Result<()>,
        say: impl Fn(&str),
    ) -> Result<()> {
        let unchanged = |what: &str, err: Error| match self.services.start() {
            Ok(()) => anyhow!("{what}, nothing was changed: {err:#}"),
            Err(start) => anyhow!("{what}, nothing was changed: {err:#}\n{start:#}"),
        };
        self.services
            .stop()
            .map_err(|err| unchanged("could not stop Lanista", err))?;
        let saved = self
            .save()
            .map_err(|err| unchanged("could not save the installed version", err))?;
        say(&format!(
            "Saved the installed version and its database in {}",
            saved.display()
        ));

        let result = run(&saved).and_then(|()| {
            say(&format!("Waiting for {version} to answer"));
            self.services.healthy(Some(version))
        });
        let Err(err) = result else { return Ok(()) };

        say(&format!("{version} does not work here: {err:#}"));
        say("Going back to the installed version");
        let services = &self.services;
        let back = services
            .stop()
            .and_then(|()| self.restore(&saved))
            .and_then(|()| services.start())
            .and_then(|()| services.healthy(None));
        match back {
            Ok(()) => {
                bail!("{version} was not installed ({err:#}). The version from before runs again")
            }
            Err(back) => bail!(
                "{version} failed ({err:#}) and going back failed too ({back:#}). The saved version is in {}",
                saved.display()
            ),
        }
    }
}

/// Removes all but the newest saved versions. Other files in that folder stay.
pub fn remove_old_versions(root: &Path, keep: usize) -> Result<()> {
    let all = root.join("previous-versions");
    let mut saved = Vec::new();
    for entry in fs::read_dir(&all).into_iter().flatten() {
        let name = entry?.file_name().to_string_lossy().into_owned();
        // 20261222-180000.000
        let time = name.strip_suffix("-before-restore").unwrap_or(&name);
        if chrono::NaiveDateTime::parse_from_str(time, "%Y%m%d-%H%M%S%.3f").is_ok() {
            saved.push(name);
        }
    }
    saved.sort();
    for old in &saved[..saved.len().saturating_sub(keep)] {
        file::remove(&all.join(old))?;
    }
    Ok(())
}

/// Copies with owners, permissions and links.
fn copy_all(from: &Path, to: &Path) -> Result<()> {
    process::check(command("cp").args(["-a", "--"]).arg(from).arg(to))
        .with_context(|| format!("copy {}", from.display()))
}

/// One upgrade or restore at a time.
pub fn lock(root: &Path) -> Result<Flock<File>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(root.join("install/.upgrade.lock"))?;
    Flock::lock(lock, FlockArg::LockExclusiveNonblock)
        .map_err(|_| anyhow!("another upgrade or restore is running"))
}

pub fn upgrade(tag: &str, check_only: bool) -> Result<()> {
    let root = Path::new(INSTALL_PATH);
    if !file::is_file(&root.join("install/.stage-3-complete")) {
        bail!("Lanista is not installed on this server, or its installation is not finished");
    }
    let installed = release::short(&VERSION);
    let release = Source::default()
        .find(tag)
        .context("could not look up the release")?;
    let found = &release.tag_name;
    say!(
        "Installed: {installed}   {}: {found}",
        if tag.is_empty() { "Latest" } else { "Chosen" }
    );
    if !tag.is_empty() && release::newer(installed, found) {
        bail!(
            "{found} is older than the installed version: its database can't be used by an older one"
        );
    }
    if !release::newer(found, installed) {
        say!("Nothing to do.");
        return Ok(());
    }
    if check_only {
        say!(
            "{found} is available: {}\nInstall it with: sudo lanista-server --upgrade",
            release.page
        );
        return Ok(());
    }

    let _lock = lock(root)?;
    check_not_busy()?;
    let temporary = tempfile::Builder::new()
        .prefix(".upgrade-")
        .tempdir_in(root)?;
    let program = temporary.path().join("lanista-server");
    say!("Downloading {found}");
    let mut download = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o700)
        .open(&program)?;
    release
        .fetch("lanista-server", &mut download)
        .context("download failed, nothing was changed")?;
    drop(download);
    say!("Downloaded, the checksum is correct");
    check_not_busy()?; // somebody may have started something during the download

    // From here on it has to finish, also when the SSH connection is lost. Programs that we start inherit this.
    SigSet::from_iter([Signal::SIGHUP, Signal::SIGINT, Signal::SIGTERM]).thread_block()?;
    let log_path = root.join("install/upgrade.log");
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(&log_path)?;
    let tell = |text: &str| tee(&log, format!("{text}\n").as_bytes());
    let now = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    tell(&format!("{now}: from {installed} to {found}"));
    let config = config::load(&root.join("config.yml"))?;
    let run = |saved: &Path| run_update(&program, saved, &log).context("its --update failed");
    if let Err(err) = Install::here(&config).upgrade(found, run, tell) {
        tell(&format!("{err:#}"));
        bail!("see {}", log_path.display());
    }
    tell(&format!("Lanista is now {found}"));
    Ok(())
}

/// Writes to the terminal and the log, and never fails: a lost terminal must not stop an upgrade.
fn tee(mut log: &File, text: &[u8]) {
    let mut terminal = io::stdout();
    let _ = terminal.write_all(text).and_then(|()| terminal.flush());
    let _ = log.write_all(text);
}

/// Runs `--update` of the new program and shows its output while it runs.
fn run_update(program: &Path, saved: &Path, log: &File) -> Result<()> {
    let (mut output, writer) = io::pipe()?;
    let mut update = command(program);
    update.arg("--update").env(SAVED_VERSION_ENV, saved);
    update
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut child = update.spawn()?;
    drop(update); // it holds the other end of the pipe, which would never close
    let mut buffer = [0; 8192];
    while let Ok(read @ 1..) = output.read(&mut buffer) {
        tee(log, &buffer[..read]);
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("{status}");
    }
    Ok(())
}

pub fn check_not_busy() -> Result<()> {
    if process::is_building() {
        bail!(
            "a template is being built or a range is being deployed. Nothing was changed; try again when that is done"
        );
    }
    Ok(())
}

/// The real services.
pub struct Systemd {
    /// Of `lanista` and `lanista-admin`
    ports: [i64; 2],
}

fn systemctl(args: &[&str]) -> Result<()> {
    process::check(command("systemctl").args(args))
        .with_context(|| format!("systemctl {}", args.join(" ")))
}

impl Services for Systemd {
    fn stop(&self) -> Result<()> {
        systemctl(&["stop", "lanista", "lanista-admin"])
    }

    fn start(&self) -> Result<()> {
        // A version that kept crashing may have used up its starts
        let _ = systemctl(&["reset-failed", "lanista", "lanista-admin"]);
        systemctl(&["start", "lanista"])?;
        sleep(Duration::from_secs(2)); // the first one prepares the database
        systemctl(&["start", "lanista-admin"])
    }

    /// Waits until both services answer several times in a row, so a service that keeps crashing does not pass.
    fn healthy(&self, version: Option<&str>) -> Result<()> {
        if let Some(version) = version {
            let program = Path::new(INSTALL_PATH).join("lanista-server");
            let got = stdout_of(command(program).arg("--version"))
                .context("the installed program does not run")?;
            let got = release::short(&got);
            if got != release::short(version) {
                bail!("the installed program is {got}");
            }
        }
        let client = ureq::Agent::config_builder()
            .tls_config(lanista_core::tls::ureq_config(true)) // it is our own certificate
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .proxy(None)
            .build()
            .new_agent();
        let check = || {
            for (name, port) in ["lanista", "lanista-admin"].iter().zip(self.ports) {
                let url = format!("https://127.0.0.1:{port}/api/health");
                let answer = client
                    .get(&url)
                    .call()
                    .with_context(|| format!("{name} does not answer"))?;
                if answer.status() != 200 {
                    bail!("{name} answers {}", answer.status());
                }
            }
            Ok(())
        };
        wait_healthy(check, 5, Duration::from_secs(2), Duration::from_secs(90))
    }
}

/// Needs `check` to succeed `times` in a row before the time is up.
fn wait_healthy(
    mut check: impl FnMut() -> Result<()>,
    times: u32,
    pause: Duration,
    limit: Duration,
) -> Result<()> {
    let start = Instant::now();
    let mut in_a_row = 0;
    loop {
        match check() {
            Ok(()) => {
                in_a_row += 1;
                if in_a_row == times {
                    return Ok(());
                }
            }
            Err(err) if start.elapsed() > limit => return Err(err),
            Err(_) => in_a_row = 0,
        }
        sleep(pause);
    }
}

/// Whether `--upgrade` runs this `--update`: it has saved the installed version, and puts it back after an error.
pub fn goes_back() -> bool {
    std::env::var_os(SAVED_VERSION_ENV).is_some_and(|dir| !dir.is_empty())
}

/// Saves the installed version when `--update` was started by hand or by install.sh.
pub fn save_before_update(config: &Config) -> Result<()> {
    if goes_back() || !file::is_file(&Path::new(INSTALL_PATH).join("lanista-server")) {
        return Ok(()); // or a new install
    }
    let install = Install::here(config);
    match install.save() {
        Ok(saved) => log!(
            "Saved the installed version and its database in {}",
            saved.display()
        ),
        Err(err) => {
            let _ = install.services.start();
            bail!("Could not save the installed version, nothing was changed: {err:#}");
        }
    }
    Ok(())
}

/// Makes `lanista-server` work without its folder.
pub fn link_server_command() {
    let link = Path::new("/usr/local/bin/lanista-server");
    if link.symlink_metadata().is_ok() {
        return;
    }
    if let Err(err) =
        std::os::unix::fs::symlink(Path::new(INSTALL_PATH).join("lanista-server"), link)
    {
        log!("Could not create {}: {err}", link.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    #[derive(Default)]
    struct Pretend {
        events: RefCell<Vec<&'static str>>,
        new_version_error: Option<&'static str>,
    }

    impl Pretend {
        fn events(&self) -> String {
            self.events.borrow().join(" ")
        }
    }

    impl Services for Pretend {
        fn stop(&self) -> Result<()> {
            self.events.borrow_mut().push("stop");
            Ok(())
        }
        fn start(&self) -> Result<()> {
            self.events.borrow_mut().push("start");
            Ok(())
        }
        fn healthy(&self, version: Option<&str>) -> Result<()> {
            match self.new_version_error {
                Some(err) if version.is_some() => bail!(err),
                _ => Ok(()),
            }
        }
    }

    fn write(path: PathBuf, content: &str) {
        file::make_dir(path.parent().unwrap(), 0o755).unwrap();
        file::write(&path, content, 0o640).unwrap();
    }

    fn content(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    fn fake_install(services: Pretend) -> (TempDir, Install<Pretend>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let install = Install {
            data_dir: root.join("elsewhere/db"),
            root,
            services,
        };
        write(install.root.join("ansible/play.yml"), "old play");
        write(install.root.join("packer/a/b.hcl"), "old template");
        write(install.root.join("config.yml"), "old config");
        write(install.root.join("lanista-server"), "old program");
        write(install.data_dir.join("data.db"), "old data");
        (dir, install)
    }

    /// What `--update` does to an install.
    fn new_version(install: &Install<Pretend>) {
        fs::remove_dir_all(install.root.join("ansible")).unwrap();
        write(install.root.join("ansible/new.yml"), "new play");
        write(install.root.join("lanista-server"), "new program");
        write(install.data_dir.join("data.db"), "migrated data");
        write(
            install.data_dir.join("data.db-wal"),
            "left by the new version",
        );
    }

    fn check_old(install: &Install<Pretend>) {
        for (path, want) in [
            (install.root.join("ansible/play.yml"), "old play"),
            (install.root.join("ansible/new.yml"), ""),
            (install.root.join("packer/a/b.hcl"), "old template"),
            (install.root.join("config.yml"), "old config"),
            (install.root.join("lanista-server"), "old program"),
            (install.data_dir.join("data.db"), "old data"),
            (install.data_dir.join("data.db-wal"), ""),
        ] {
            assert_eq!(content(path.clone()), want, "{path:?}");
        }
    }

    #[test]
    fn only_the_newest_versions_stay() {
        let dir = tempfile::tempdir().unwrap();
        let all = dir.path().join("previous-versions");
        let names = [
            "20261220-100000.000",
            "20261221-100000.000",
            "20261222-100000.000-before-restore",
            "20261223-100000.000",
            "my notes",
        ];
        for name in names {
            fs::create_dir_all(all.join(name)).unwrap();
        }
        remove_old_versions(dir.path(), 2).unwrap();
        let left: Vec<_> = names.iter().filter(|n| all.join(n).exists()).collect();
        assert_eq!(left, [&names[2], &names[3], &names[4]]);
        remove_old_versions(&dir.path().join("none"), 2).unwrap();
    }

    #[test]
    fn keeps_the_old_version() {
        let (_dir, install) = fake_install(Pretend::default());
        let mut saved = PathBuf::new();
        let run = |dir: &Path| {
            saved = dir.to_owned();
            new_version(&install);
            Ok(())
        };
        install.upgrade("v2.0.0", run, |_| {}).unwrap();
        assert_eq!(content(install.root.join("lanista-server")), "new program");
        assert_eq!(content(saved.join("database/data.db")), "old data");
        assert_eq!(content(saved.join("lanista-server")), "old program");
        assert_eq!(
            fs::metadata(&saved).unwrap().permissions().mode() & 0o777,
            0o700,
            "others can read the database"
        );
        let name = saved.file_name().unwrap().to_str().unwrap();
        assert!(
            name.len() == 19 && &name[8..9] == "-" && &name[15..16] == ".",
            "{name}"
        );
        assert_eq!(install.services.events(), "stop"); // --update starts the services itself
    }

    #[test]
    fn goes_back() {
        for (update, health) in [(Some("exit status 1"), None), (None, Some("no answer"))] {
            let (_dir, install) = fake_install(Pretend {
                new_version_error: health,
                ..Pretend::default()
            });
            let run = |_: &Path| {
                new_version(&install);
                update.map_or(Ok(()), |err| Err(anyhow!(err)))
            };
            let err = install
                .upgrade("v2.0.0", run, |_| {})
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("runs again") && err.contains(update.or(health).unwrap()),
                "{err}"
            );
            check_old(&install);
            assert_eq!(install.services.events(), "stop stop start");
        }
    }

    #[test]
    fn stops_when_it_cannot_save() {
        let (_dir, install) = fake_install(Pretend::default());
        write(install.root.join("previous-versions"), "a file in the way");
        let err = install
            .upgrade("v2.0.0", |_| panic!("installed without a copy"), |_| {})
            .unwrap_err()
            .to_string();
        assert!(err.contains("nothing was changed"), "{err}");
        check_old(&install);
        assert_eq!(install.services.events(), "stop start");
    }

    #[test]
    fn waits_until_healthy() {
        let pause = Duration::from_millis(1);
        let mut n = 0;
        let crashing = || {
            n += 1; // answers twice, then crashes, again and again
            if n % 3 == 0 {
                Err(anyhow!("down"))
            } else {
                Ok(())
            }
        };
        assert!(wait_healthy(crashing, 3, pause, Duration::from_millis(50)).is_err());
        let mut n = 0;
        let slow = || {
            n += 1;
            if n < 5 {
                Err(anyhow!("starting"))
            } else {
                Ok(())
            }
        };
        wait_healthy(slow, 3, pause, Duration::from_secs(1)).unwrap();
    }
}
