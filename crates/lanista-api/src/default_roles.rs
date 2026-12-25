//! Roles that every server has.

use crate::ansible::{GalaxyArtifact, galaxy_install_command, galaxy_role_install_skipped};
use crate::ansible_inventory::is_role;
use crate::app::App;
use crate::roles::role_name_from_archive;
use crate::sources::global_roles_path;
use anyhow::{Context, bail};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use std::fs;
use std::io::{Read, Seek};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use wait_timeout::ChildExt;

/// Installed for everyone on every server, in the format of `ansible-galaxy role install`: name[,version], or
/// address,version,name. `default_roles` in config.yml adds to them. Give each a fixed version, so that a new release of a
/// role cannot break new servers.
const BUILTIN: &[&str] = &[
    "geerlingguy.docker,8.0.1",
    "haha150.ludus_tailscale,1.0.0",
    // "haha150-hermes.windows_activate,v1.0.2",
];

const MAX_TIME: Duration = Duration::from_secs(300);

/// The name a role gets once installed.
fn role_name(spec: &str) -> String {
    let parts: Vec<&str> = spec.split(',').map(str::trim).collect();
    match parts[..] {
        [_, _, name, ..] => name.into(),
        [address, ..] if address.contains('/') => {
            let file = address
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default();
            role_name_from_archive(file.strip_suffix(".git").unwrap_or(file))
        }
        _ => parts[0].into(),
    }
}

/// Installs the roles that this server never had. `state` keeps what was installed, so a role that an admin removed stays
/// away. A role that fails is tried again at the next start.
fn install_missing(
    specs: &[String],
    roles: &Path,
    state: &Path,
    mut install: impl FnMut(&str) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut done: Vec<String> = match fs::read(state) {
        Ok(text) => serde_json::from_slice(&text).with_context(|| state.display().to_string())?,
        Err(_) => Vec::new(),
    };
    for spec in specs {
        let name = role_name(spec);
        if name.is_empty() || done.contains(&name) {
            continue;
        }
        if !is_role(&roles.join(&name)) {
            if let Err(e) = install(spec) {
                tracing::error!(
                    "default roles: could not install {name}, will try again at the next start: {e:#}"
                );
                continue;
            }
            tracing::info!("default roles: installed {name}");
        }
        done.push(name);
        let mut open = fs::OpenOptions::new();
        let file = open
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(state)?;
        serde_json::to_writer(file, &done)?;
    }
    Ok(())
}

fn install(app: &App, spec: &str) -> anyhow::Result<()> {
    let home = tempfile::Builder::new().prefix("lanista-roles").tempdir()?;
    let mut output = tempfile::tempfile()?;
    let (roles, home) = (global_roles_path(app), home.path().display().to_string());
    let base = ["role".into(), "install".into()];
    let roles = roles.display().to_string();
    let target = [spec.to_owned()];
    let role = GalaxyArtifact::Role;
    let mut command = galaxy_install_command(app, role, &base, &target, false, &roles, &home);
    command
        .stdout(output.try_clone()?)
        .stderr(output.try_clone()?)
        .process_group(0);
    let mut child = command.spawn()?;
    let status = child.wait_timeout(MAX_TIME)?;
    if status.is_none() {
        let _ = killpg(Pid::from_raw(child.id().cast_signed()), Signal::SIGKILL);
        child.wait()?;
    }
    let mut text = Vec::new();
    output.rewind()?;
    output.read_to_end(&mut text)?;
    let text = String::from_utf8_lossy(&text);
    match status {
        Some(s) if s.success() && !galaxy_role_install_skipped(&text) => Ok(()),
        Some(s) => bail!("{s}: {}", text.trim()),
        None => bail!(
            "not finished after {} seconds: {}",
            MAX_TIME.as_secs(),
            text.trim()
        ),
    }
}

/// Installs the missing ones in the background: a server without internet access starts without them.
pub fn install_at_start(app: &Arc<App>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut specs: Vec<String> = BUILTIN.iter().map(|s| (*s).into()).collect();
        specs.extend(app.config().default_roles.iter().cloned());
        let state = app.path("install/default-roles.json");
        let done = install_missing(&specs, &global_roles_path(&app), &state, |s| {
            install(&app, s)
        });
        if let Err(e) = done {
            tracing::error!("default roles: {e:#}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_names() {
        for (spec, name) in [
            ("geerlingguy.docker,8.0.1", "geerlingguy.docker"),
            ("geerlingguy.docker", "geerlingguy.docker"),
            (
                "git+https://example.com/me/my_role.git,abc123,me.my_role",
                "me.my_role",
            ),
            ("git+https://example.com/me/my_role.git,main", "my_role"),
            ("https://example.com/me/my_role.tar.gz", "my_role"),
        ] {
            assert_eq!(role_name(spec), name);
        }
        assert!(
            BUILTIN.iter().all(|s| s.contains(',')),
            "a role has no fixed version"
        );
    }

    #[test]
    fn installs_what_was_never_there() {
        let dir = tempfile::tempdir().unwrap();
        let (roles, state) = (dir.path().join("roles"), dir.path().join("state.json"));
        let start = |offline: bool, specs: &[&str]| {
            let specs: Vec<String> = specs.iter().map(|s| (*s).into()).collect();
            let mut tried = Vec::new();
            let install = |spec: &str| {
                tried.push(spec.to_owned());
                anyhow::ensure!(!offline || spec != "a.b,1", "no internet");
                fs::create_dir_all(roles.join(role_name(spec)).join("meta"))?;
                Ok(fs::write(
                    roles.join(role_name(spec)).join("meta/main.yml"),
                    "",
                )?)
            };
            install_missing(&specs, &roles, &state, install).unwrap();
            tried
        };
        assert_eq!(start(true, &["a.b,1", "c.d,1"]), ["a.b,1", "c.d,1"]);
        assert_eq!(start(false, &["a.b,1", "c.d,1"]), ["a.b,1"]);
        fs::remove_dir_all(roles.join("c.d")).unwrap();
        assert_eq!(start(false, &["a.b,1", "c.d,1", "e.f"]), ["e.f"]);
        fs::write(&state, "broken").unwrap();
        assert!(install_missing(&["x.y".into()], &roles, &state, |_| panic!()).is_err());
    }
}
