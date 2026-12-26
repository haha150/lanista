//! `lanista-server --backup`, `--backup-daily` and `--restore`: the questions, the services and the files. What is in a
//! backup, and how Linux and Proxmox follow a restored one, is in `lanista_api::backup`.

use std::collections::HashSet;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use lanista_api::App;
use lanista_api::backup::{self, Manifest, restore};
use lanista_core::Db;
use lanista_core::release;
use nix::sys::signal::{SigSet, Signal};
use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};

use crate::logging::say;
use crate::process::{check, command, stdout_of};
use crate::upgrade::{self, Install, Services};
use crate::{INSTALL_PATH, VERSION, config, file, permissions};

/// For scripts, which can't answer questions.
const PASSWORD_ENV: &str = "LANISTA_BACKUP_PASSWORD";

fn open_app() -> Result<Arc<App>> {
    let root = Path::new(INSTALL_PATH);
    check_installed(root)?;
    App::open(root, &VERSION)
}

fn check_installed(root: &Path) -> Result<()> {
    ensure!(
        file::is_file(&root.join("install/.stage-3-complete")),
        "Lanista is not installed on this server, or its installation is not finished"
    );
    Ok(())
}

/// Asks for something that does not appear on the screen.
fn ask_secret(question: &str) -> Result<String> {
    let input = io::stdin();
    ensure!(
        input.is_terminal(),
        "no password: set {PASSWORD_ENV} to use this without a terminal"
    );
    print!("{question}: ");
    io::stdout().flush()?;
    let before = tcgetattr(&input)?;
    let mut silent = before.clone();
    silent.local_flags.remove(LocalFlags::ECHO);
    tcsetattr(&input, SetArg::TCSANOW, &silent)?;
    let mut line = String::new();
    let read = input.lock().read_line(&mut line);
    tcsetattr(&input, SetArg::TCSANOW, &before)?;
    say!("");
    read?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

fn password_from_environment() -> Option<String> {
    std::env::var(PASSWORD_ENV).ok().filter(|p| !p.is_empty())
}

fn new_password() -> Result<String> {
    if let Some(password) = password_from_environment() {
        return Ok(password);
    }
    say!(
        "Without this password, nobody can read the backup, also not you. Keep it somewhere else too."
    );
    let password = ask_secret("Password for the backup")?;
    ensure!(!password.is_empty(), "the password is empty");
    ensure!(
        ask_secret("Once more")? == password,
        "the passwords are not the same"
    );
    Ok(password)
}

fn absolute(directory: &str) -> Result<PathBuf> {
    std::path::absolute(directory).with_context(|| directory.to_owned())
}

fn tell(made: &backup::Backup) {
    say!(
        "Made {} ({:.1} MB)",
        made.file.display(),
        made.size as f64 / 1e6
    );
    if let Some(warning) = &made.warning {
        say!("Warning: {warning}");
    }
}

/// `--backup FOLDER`
pub fn once(directory: &str) -> Result<()> {
    let app = open_app()?;
    let directory = absolute(directory)?;
    ensure!(
        directory.is_dir(),
        "there is no folder {}",
        directory.display()
    );
    let password = match backup::daily_password(&app)? {
        Some(password) if password_from_environment().is_none() => {
            say!("Using the password of the daily backups");
            password
        }
        _ => new_password()?,
    };
    tell(&backup::create(&app, &directory, &password)?);
    Ok(())
}

/// `--backup-daily FOLDER`, or `off`
pub fn daily(directory: &str) -> Result<()> {
    let app = open_app()?;
    if directory == "off" {
        backup::set_directory(&app, "")?;
        say!("There are no daily backups any more. The existing ones stay.");
        return Ok(());
    }
    let directory = absolute(directory)?;
    // Before anything is saved, so that a folder that does not work changes nothing
    ensure!(
        directory.is_dir(),
        "there is no folder {}",
        directory.display()
    );
    tempfile::tempfile_in(&directory)
        .with_context(|| format!("cannot write to {}", directory.display()))?;
    let password = new_password()?;
    backup::set_daily_password(&app, &password)?;
    backup::set_directory(&app, &directory.display().to_string())?;
    let app = open_app()?; // with the new setting
    tell(&backup::run_daily(&app)?);
    say!(
        "From now on there is one every day, and the newest {} stay.",
        app.config().backup_keep
    );
    if disk_of(&directory) == disk_of(Path::new(INSTALL_PATH)) {
        say!(
            "Warning: this folder is on the same disk as Lanista. When the disk breaks, the backups are gone too."
        );
    }
    Ok(())
}

fn disk_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    path.metadata().ok().map(|info| info.dev())
}

/// `--restore FILE`
pub fn restore(from: &str, no_prompt: bool) -> Result<()> {
    let root = Path::new(INSTALL_PATH);
    let _lock = upgrade::lock(root)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _context = runtime.enter(); // some of the API needs it
    check_installed(root)?;
    let from = absolute(from)?;
    ensure!(file::is_file(&from), "there is no file {}", from.display());
    let password = match password_from_environment() {
        Some(password) => password,
        None => ask_secret("Password of the backup")?,
    };
    let stage = backup::private_folder(".restore-", root)?;
    say!("Unpacking {}", from.display());
    let manifest = backup::open(&from, &password, stage.path())?;
    ensure!(
        !release::newer(&manifest.version, &VERSION),
        "the backup is from Lanista {}, which is newer than this one ({}). First run: sudo lanista-server --upgrade",
        release::short(&manifest.version),
        release::short(&VERSION)
    );
    let restored = Db::open(stage.path()).context("the database in the backup")?;
    // Not from the installed database: it can be the broken thing
    let list = stdout_of(command("pveum").args([
        "user",
        "list",
        "--full",
        "1",
        "--output-format",
        "json",
    ]))?;
    let accounts = restore::accounts(&list)?;
    let strangers: Vec<_> = restore::names(&restored)?
        .into_iter()
        .filter(|name| !accounts.contains(name))
        .filter(|name| matches!(nix::unistd::User::from_name(name), Ok(Some(_))))
        .collect();
    if !strangers.is_empty() {
        bail!(
            "these users exist on this server and are not from Lanista, but the backup has users with the same names: {}. \
             A restore would change their passwords. Nothing was changed; rename or remove them first",
            strangers.join(", ")
        );
    }
    let count = |table: &str| restored.count(table, "1", &[]);
    say!(
        "\nBackup of {} from {}, Lanista {}: {} users, {} ranges",
        manifest.server,
        manifest.created,
        release::short(&manifest.version),
        count("users")? - 1, // without root
        count("ranges")?
    );
    drop(restored);
    say!(
        "It replaces the users, ranges, settings, roles and templates of the Lanista on this server.\n\
         VMs stay as they are. Lanista stops for a few minutes."
    );
    if !no_prompt {
        ensure!(
            io::stdin().is_terminal(),
            "add --no-prompt to use this without a terminal"
        );
        print!("Type yes to go on: ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer)?;
        if answer.trim() != "yes" {
            bail!("nothing was changed");
        }
    }
    upgrade::check_not_busy()?;
    let settings = config::load(&root.join("config.yml"))?;
    let installed = std::fs::read_to_string(root.join("config.yml"))?;
    let merged = restore::merge_config(
        &std::fs::read_to_string(stage.path().join("config.yml"))?,
        &installed,
    )?;
    lanista_core::Config::parse(&merged, |_| None).context("the restored config.yml")?;
    file::write(&stage.path().join("config.yml"), merged, 0o640)?;

    // From here on it has to finish, also when the SSH connection is lost
    SigSet::from_iter([Signal::SIGHUP, Signal::SIGINT, Signal::SIGTERM]).thread_block()?;
    let services = Install::here(&settings).services;
    say!("Stopping Lanista");
    services.stop()?;
    let name = format!(
        "{}-before-restore",
        chrono::Utc::now().format("%Y%m%d-%H%M%S%.3f")
    );
    upgrade::remove_old_versions(root, upgrade::KEEP - 1)?;
    let saved = root.join("previous-versions").join(name);
    file::make_dir(&root.join("previous-versions"), 0o755)?;
    file::make_dir(&saved, 0o700)?;
    let mut swap = Swap::default();
    let data = config::data_dir(&settings);
    if let Err(err) = replace_files(&mut swap, root, &data, stage.path(), &saved) {
        swap.undo();
        services.start()?;
        return Err(err.context("nothing was changed"));
    }
    say!(
        "Replaced the files. The ones from before are in {}",
        saved.display()
    );

    let notes = finish(root, &manifest, &accounts, stage.path(), &saved, &password);
    // Also after an error: what is there now is the restored Lanista
    let services = Install::here(&config::load(&root.join("config.yml"))?).services; // other ports
    let started = services.start().and_then(|()| services.healthy(None));
    let repeat = "Solve this and run the same restore again; that is safe";
    let notes = notes
        .with_context(|| format!("The files are restored, but not everything else. {repeat}"))?;
    started.with_context(|| format!("Lanista does not work after the restore. {repeat}"))?;
    say!("\nLanista is restored and runs.");
    for note in &notes {
        say!("- {note}");
    }
    Ok(())
}

/// What was moved, to move it back after an error.
#[derive(Default)]
struct Swap(Vec<(PathBuf, PathBuf)>);

impl Swap {
    fn take(&mut self, from: &Path, to: &Path) -> Result<()> {
        if from.symlink_metadata().is_err() {
            return Ok(()); // there is none
        }
        restore::move_to(from, to)?;
        self.0.push((from.into(), to.into()));
        Ok(())
    }

    /// Puts `new` in the place of `old`, which goes to `saved`.
    fn replace(&mut self, old: &Path, new: &Path, saved: &Path) -> Result<()> {
        self.take(old, saved)?;
        self.take(new, old)
    }

    fn undo(self) {
        for (from, to) in self.0.into_iter().rev() {
            if let Err(err) = restore::move_to(&to, &from) {
                say!("{err:#}");
            }
        }
    }
}

fn replace_files(
    swap: &mut Swap,
    root: &Path,
    data: &Path,
    stage: &Path,
    saved: &Path,
) -> Result<()> {
    for name in ["data.db", "data.db-wal", "data.db-shm", "storage"] {
        swap.replace(
            &data.join(name),
            &stage.join(name),
            &saved.join("database").join(name),
        )?;
    }
    for name in ["config.yml"].iter().chain(&backup::PARTS) {
        if *name == "users" {
            // Without the folder of root: it fits the installed version, and is not in the backup
            for folder in [root, stage] {
                for entry in std::fs::read_dir(folder.join(name)).into_iter().flatten() {
                    let user = entry?.file_name();
                    if user == "root" {
                        continue;
                    }
                    let path = Path::new(name).join(&user);
                    if folder == root {
                        swap.take(&root.join(&path), &saved.join(&path))?;
                    } else {
                        swap.take(&stage.join(&path), &root.join(&path))?;
                    }
                }
            }
            continue;
        }
        swap.replace(&root.join(name), &stage.join(name), &saved.join(name))?;
    }
    for entry in std::fs::read_dir(stage.join("wireguard"))
        .into_iter()
        .flatten()
    {
        let name = entry?.file_name();
        swap.replace(
            &Path::new("/etc/wireguard").join(&name),
            &stage.join("wireguard").join(&name),
            &saved.join("wireguard").join(&name),
        )?;
    }
    Ok(())
}

/// Everything after the files.
fn finish(
    root: &Path,
    manifest: &Manifest,
    accounts: &HashSet<String>,
    stage: &Path,
    saved: &Path,
    password: &str,
) -> Result<Vec<String>> {
    let config = config::load(&root.join("config.yml"))?;
    permissions::set(root, &config)?;
    let app = App::open(root, &VERSION)?;
    restore::give_files(&app)?;
    check(command("systemctl").args(["restart", "wg-quick@wg0"])).context("WireGuard")?;
    restore::replace_tailnets(&app, &stage.join("tailnets"), &saved.join("tailnets"))?;
    say!("Making the users, networks and rights fit. This takes a few seconds for each user");
    let mut notes = restore::apply(&app, manifest, accounts)?;
    let folder = &app.config().backup_directory;
    if !folder.is_empty() {
        if backup::daily_password(&app)?.is_none() {
            backup::set_daily_password(&app, password)?;
        }
        if !Path::new(folder).is_dir() {
            notes.push(format!(
                "The daily backups went to {folder}, which is not there. Choose another folder with: sudo lanista-server --backup-daily FOLDER"
            ));
        }
    }
    drop(app);
    // This program is root, and may have made files next to the database
    permissions::set(root, &config)?;
    Ok(notes)
}
