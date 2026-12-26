//! Keeps the `lanista` command on this server at the version of the server.

use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};
use lanista_core::release::{self, Source};

use crate::logging::{log, say};
use crate::process::command;
use crate::{VERSION, file};

/// Where install.sh puts it.
const PATH: &str = "/usr/local/bin/lanista";
const ASSET: &str = "lanista-client_linux-amd64";

/// An older one still works for most things, so an error does not stop the update.
pub fn update() {
    let version = release::short(&VERSION);
    match replace(Path::new(PATH), version, &Source::default()) {
        Ok(true) => say!("The lanista command on this server is now {version} too"),
        Ok(false) => {}
        Err(err) => log!(
            "The lanista command on this server was not updated: {err:#}\nTry it again with: sudo lanista update client"
        ),
    }
}

/// Only replaces an older one, and does not install it where there is none.
fn replace(path: &Path, version: &str, from: &Source) -> Result<bool> {
    let Some(installed) = file::is_file(path).then(|| installed(path)).flatten() else {
        return Ok(false);
    };
    if !release::newer(version, &installed) {
        return Ok(false);
    }
    let release = from.find(&format!("v{}", version.trim_start_matches('v')))?;
    let new = tempfile::NamedTempFile::new()?;
    release.fetch(ASSET, &mut File::create(new.path())?)?;
    file::replace(new.path(), path, 0o755)?;
    Ok(true)
}

/// The version of a client; None for a program that is not one.
fn installed(path: &Path) -> Option<String> {
    // Without an API key it says its version, and then that it cannot ask a server
    let output = command(path)
        .arg("version")
        .env("LANISTA_API_KEY", "")
        .env("HOME", "/nonexistent")
        .output()
        .context("the lanista command")
        .ok()?;
    let text = [output.stdout, output.stderr].concat();
    version_in(&String::from_utf8_lossy(&text))
}

fn version_in(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("Lanista client ")?;
    let version = rest.split_whitespace().next()?;
    Some(release::short(version).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn versions() {
        let text = "[INFO]  Lanista client v0.12.0+abc1234\n[FATAL] No API key.";
        assert_eq!(version_in(text).as_deref(), Some("v0.12.0"));
        assert_eq!(version_in("something else"), None);
    }

    #[test]
    fn leaves_others_alone() {
        let nowhere = Source {
            api_base: "http://127.0.0.1:9".into(),
            repo: "a/b".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lanista");
        let done = |script: &str| {
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            replace(&path, "1.3.0", &nowhere)
        };
        assert!(!done("echo hello").unwrap());
        assert!(!done("echo Lanista client v1.3.0").unwrap());
        assert!(
            done("echo Lanista client v1.2.0").is_err(),
            "it looks for the release"
        );
        assert!(!replace(&dir.path().join("none"), "1.3.0", &nowhere).unwrap());
    }
}
