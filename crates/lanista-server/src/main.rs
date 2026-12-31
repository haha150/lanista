//! Lanista - Automated test range deployments made simple.
//!
//! The server: it installs itself, updates itself, and runs the API.

mod args;
mod assets;
mod backup;
mod cert;
mod checks;
mod client_command;
mod config;
mod datastore;
mod dependency_updates;
mod file;
mod form;
mod install;
mod logging;
mod permissions;
mod process;
mod serve;
mod tui;
mod update;
mod upgrade;
mod user;

use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};
use nix::sys::stat::{Mode, umask};

use args::Options;
use logging::{log, say};

pub use lanista_api::app::INSTALL_PATH;

/// The version without the commit.
pub const VERSION_STRING: &str = match option_env!("LANISTA_VERSION") {
    Some(version) => version,
    None => "dev",
};

const COMMIT: &str = match option_env!("LANISTA_COMMIT") {
    Some(commit) => commit,
    None => "unknown",
};

/// `version+commit`. Older versions read this, from `--version`, to see whether an upgrade worked.
pub static VERSION: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!("{VERSION_STRING}+{COMMIT}"));

fn main() -> ExitCode {
    // The main service must be able to read what root makes, also when the person at the terminal has another umask
    umask(Mode::from_bits_truncate(0o022));
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(err) => {
            log!("{err}\n{}", args::help().trim_end());
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            log!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: &Options) -> Result<()> {
    if options.help {
        say!("{}", args::help().trim_end());
        return Ok(());
    }
    if options.version {
        say!("{}", *VERSION);
        return Ok(());
    }
    if options.upgrade {
        checks::root()?;
        use_web_proxy(&Path::new(INSTALL_PATH).join("config.yml"))?;
        return upgrade::upgrade(&options.upgrade_to, options.upgrade_check).context("ERROR");
    }
    anyhow::ensure!(
        !options.upgrade_check && options.upgrade_to.is_empty(),
        "ERROR: --check and --to only work together with --upgrade"
    );
    for (value, act) in [
        (
            &options.backup,
            &backup::once as &dyn Fn(&str) -> Result<()>,
        ),
        (&options.backup_daily, &backup::daily),
        (&options.restore, &|file| {
            backup::restore(file, options.no_prompt)
        }),
    ] {
        if !value.is_empty() {
            checks::root()?;
            use_web_proxy(&Path::new(INSTALL_PATH).join("config.yml"))?;
            return act(value).context("ERROR");
        }
    }
    let program = std::env::current_exe().context("Error getting executable path")?;
    let dir = program.parent().unwrap_or(Path::new("/"));
    if options.set_permissions {
        checks::root()?;
        let root = Path::new(INSTALL_PATH);
        return permissions::set(root, &config::load(&root.join("config.yml"))?);
    }
    if options.update {
        checks::root()?;
        use_web_proxy(&Path::new(INSTALL_PATH).join("config.yml"))?;
        return update::update(dir, options.no_dep_update);
    }

    let debug = options.debug
        || std::env::var("LANISTA_DEBUG").is_ok_and(|value| value == "1" || value == "true");
    logging::init(debug);
    tracing::debug!("Debug mode enabled via flag or environment variable");
    checks::debian()?;
    checks::virtualization()?;

    let root = Path::new(INSTALL_PATH);
    let installing = file::is_file(Path::new("/etc/systemd/system/lanista-install.service"));
    if file::is_file(&root.join("install/.stage-3-complete")) && !installing {
        use_web_proxy(&root.join("config.yml"))?;
        return serve::serve();
    }
    let terminal = std::io::stdout().is_terminal();
    install(
        options,
        dir,
        is_interactive(options.no_prompt, installing, terminal),
    )
}

fn install(options: &Options, dir: &Path, interactive: bool) -> Result<()> {
    let in_cluster = checks::in_cluster();
    let config = dir.join("config.yml");
    if !interactive && !file::is_file(&config) {
        log!(
            "No config.yml found. Generating a config at {}. Please check that it contains the correct values.",
            config.display()
        );
        config::generate_file(&config, options.node_name.as_deref(), in_cluster)?;
    }
    log!("Lanista server {}", *VERSION);
    checks::root()?;

    let existing_proxmox = checks::existing_proxmox()?;
    if !install::next_step(dir, existing_proxmox, interactive, in_cluster)? {
        return Ok(());
    }
    use_web_proxy(&Path::new(INSTALL_PATH).join("config.yml"))?;
    dependency_updates::install_ansible()?;
    dependency_updates::install_newer_ansible();
    dependency_updates::install_requirements(Path::new(INSTALL_PATH))?;
    // It also starts the services, which make the first user
    install::run_playbook(existing_proxmox)
}

fn use_web_proxy(config: &Path) -> Result<()> {
    if file::is_file(config) {
        lanista_core::web_proxy::activate(&config::load(config)?)?;
    }
    Ok(())
}

/// Whether to ask questions. The service that goes on with the installation after a restart has nobody to ask; the
/// answers were saved before it was made.
fn is_interactive(no_prompt: bool, installing: bool, terminal: bool) -> bool {
    !no_prompt && (terminal || !installing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions() {
        assert!(is_interactive(false, false, true) && is_interactive(false, true, true));
        assert!(
            is_interactive(false, false, false),
            "which says that it needs a terminal"
        );
        assert!(!is_interactive(false, true, false) && !is_interactive(true, false, true));
    }
}
