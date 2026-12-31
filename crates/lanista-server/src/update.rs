//! `lanista-server --update` puts this version in the place of the installed one.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use lanista_core::Config;
use rusqlite::{Connection, OpenFlags};

use crate::logging::{log, say};
use crate::process::{is_building, must_run};
use crate::{
    INSTALL_PATH, VERSION, assets, client_command, config, dependency_updates, file, permissions,
    upgrade,
};

/// `dir` is the folder of this program.
pub fn update(dir: &Path, skip_dependencies: bool) -> Result<()> {
    if is_building() {
        bail!(
            "Ansible or Packer processes are running on this host.
Refusing to update to prevent interruption of template builds
or range deployments."
        );
    }
    let root = Path::new(INSTALL_PATH);
    if dir == root {
        bail!(
            "You are attempting to run update from the install location.
Refusing to continue as the install process removes this binary.
Move the updated binary to a different location and run it with --update to complete the update."
        );
    }
    // Before the services stop: a mistake in the file must not leave a server that is off
    let config = config::load(&root.join("config.yml"))?;
    check_database(&config::data_dir(&config))?;

    must_run("systemctl stop lanista")?;
    must_run("systemctl stop lanista-admin")?;
    replace_files(root, &config)?;

    // A power cut from here on must not leave the server with half-written files: the new files are on the disk before
    // the new program takes the place of the old one in one step
    nix::unistd::sync();
    install_this_program(root)?;
    upgrade::link_server_command();
    permissions::set(root, &config)?;

    let dependencies = || {
        if skip_dependencies {
            return Ok(());
        }
        dependency_updates::update_programs()?;
        dependency_updates::install_newer_ansible();
        dependency_updates::update_packer_plugins(root)?;
        dependency_updates::update_roles(root)
    };
    let start = || {
        nix::unistd::sync(); // the plugins and roles too
        must_run("systemctl start lanista")?;
        sleep(Duration::from_secs(2)); // the first one prepares the database
        must_run("systemctl start lanista-admin")?;
        Ok(())
    };
    finish(dependencies(), upgrade::goes_back(), start)?;
    client_command::update();
    say!("Lanista updated to {}", *VERSION);
    Ok(())
}

/// Starts the services after the last step that can fail for reasons outside of this server, such as a website that is
/// down. When `--upgrade` puts the old version with its database back, nobody may have worked with the new one before.
fn finish(
    dependencies: Result<()>,
    goes_back: bool,
    start: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if dependencies.is_err() && goes_back {
        return dependencies;
    }
    start()?;
    dependencies
}

/// Refuses the database of the Go version.
fn check_database(folder: &Path) -> Result<()> {
    let path = folder.join("data.db");
    if !file::is_file(&path) {
        return Ok(());
    }
    let is_ours = || -> rusqlite::Result<bool> {
        let database = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        database.busy_timeout(Duration::from_secs(10))?;
        database.query_row(
            "SELECT count(*) > 0 FROM _migrations WHERE file = 'rust_0001_settings'",
            [],
            |row| row.get(0),
        )
    };
    let ours = is_ours().with_context(|| format!("cannot read {}", path.display()));
    if !ours? {
        bail!(
            "The installed Lanista is version 0.11 or older. It can't be updated to this version, and nothing was changed.
Install this version from scratch, on a clean server: https://github.com/haha150/lanista#install"
        );
    }
    Ok(())
}

pub fn install_this_program(root: &Path) -> Result<()> {
    let this = std::env::current_exe().context("Error getting executable path")?;
    file::replace(&this, &root.join("lanista-server"), 0o711)
}

/// Saves the installed version, then replaces the folders `ansible` and `packer` with the files of this program.
pub fn replace_files(root: &Path, config: &Config) -> Result<()> {
    if !root.exists() {
        bail!("{} does not exist, cannot extract files.", root.display());
    }
    upgrade::save_before_update(config)?;
    for part in ["ansible", "packer"] {
        file::remove(&root.join(part))?; // files that the new version does not have must go
    }

    log!("Extracting lanista to {}...", root.display());
    assets::extract(root)?;
    let inventory = root.join("ansible/range-management/dynamic-inventory");
    std::fs::set_permissions(&inventory, std::fs::Permissions::from_mode(0o755))
        .context("Error making dynamic-inventory executable")?;
    log!("Lanista files extracted successfully");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn services_start_unless_the_old_version_comes_back() {
        for (works, goes_back, want) in [
            (true, true, true),
            (true, false, true),
            (false, false, true),
            (false, true, false),
        ] {
            let started = Cell::new(false);
            let dependencies = if works {
                Ok(())
            } else {
                Err(anyhow::anyhow!("no internet"))
            };
            let result = finish(dependencies, goes_back, || {
                started.set(true);
                Ok(())
            });
            assert_eq!((result.is_ok(), started.get()), (works, want));
        }
    }

    #[test]
    fn database_of_the_go_version() {
        let dir = tempfile::tempdir().unwrap();
        check_database(dir.path()).unwrap(); // not there yet
        let go = Connection::open(dir.path().join("data.db")).unwrap();
        go.execute_batch(
            "CREATE TABLE users (id TEXT); CREATE TABLE _migrations (file TEXT, applied INTEGER);",
        )
        .unwrap();
        let err = check_database(dir.path()).unwrap_err().to_string();
        assert!(err.contains("from scratch"), "{err}");

        let dir = tempfile::tempdir().unwrap();
        let open = lanista_core::db::Db::open(dir.path()).unwrap();
        check_database(dir.path()).unwrap(); // also while the services use it
        drop(open);
        check_database(dir.path()).unwrap();
    }
}
