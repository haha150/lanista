//! Windows versions that Microsoft offers only as an ESD file, not as an ISO.
//!
//! A template declares `windows_esd_url`, `windows_esd_sha256` and `windows_esd_edition`. Unless the user brings an ISO
//! (`iso_file` or `iso_url`), the server downloads that file at the first build, makes an ISO of it, puts it into the ISO
//! storage, and passes it to the template as `iso_file`. Later builds find it there.

use crate::app::App;
use crate::isos::{IsoStorage, file_sha256};
use crate::packer_builds::{Build, user_path};
use crate::packer_file::PackerFile;
use crate::template_vars::Vars;
use anyhow::{Context, ensure};
use parking_lot::Mutex;
use regex::Regex;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::LazyLock;

const SCRIPT: &str = include_str!("../../../lanista-api/lanista_esd_to_iso.sh");

#[derive(Debug)]
pub struct WindowsEsd {
    url: String,
    sha256: String,
    edition: String,
}

impl WindowsEsd {
    /// The same for the same content, so it is made once and never taken for another version.
    fn iso_name(&self) -> String {
        format!(
            "windows-{}-{}.iso",
            self.edition.to_lowercase(),
            &self.sha256[..12]
        )
    }
}

/// What a template asks for. `vars` are the variables of the user, which count more than the defaults.
pub fn wanted(file: &PackerFile, vars: &Vars) -> anyhow::Result<Option<WindowsEsd>> {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https?://[A-Za-z0-9.-]+/[A-Za-z0-9._/-]+\.esd$").expect("pattern")
    });
    let own_iso = ["iso_file", "iso_url"]
        .iter()
        .any(|v| vars.get(*v).is_some_and(|v| !v.is_empty()));
    if own_iso || !file.declares("windows_esd_url") {
        return Ok(None);
    }
    let value = |name: &str| {
        vars.get(name)
            .cloned()
            .unwrap_or_else(|| file.default_of(name))
    };
    let sha256 = value("windows_esd_sha256");
    let windows = WindowsEsd {
        url: value("windows_esd_url"),
        sha256: sha256.strip_prefix("sha256:").unwrap_or(&sha256).into(),
        edition: value("windows_esd_edition"),
    };
    let is_hash =
        |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let is_edition =
        |s: &str| (2..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphabetic());
    ensure!(
        URL.is_match(&windows.url) && is_hash(&windows.sha256) && is_edition(&windows.edition),
        "windows_esd_url, windows_esd_sha256 or windows_esd_edition of this template is not valid"
    );
    Ok(Some(windows))
}

/// Two builds must not make the same ISO at once.
#[derive(Default)]
struct Making(Mutex<()>);

/// Returns the ISO in the ISO storage. Makes it first when it is not there.
pub fn ensure_iso(
    app: &App,
    build: &Build,
    windows: &WindowsEsd,
    log: &Path,
) -> anyhow::Result<String> {
    let making = app.state::<Making>();
    let _one_at_a_time = making.0.lock();
    let storage = IsoStorage::open(app)?;
    let name = windows.iso_name();
    let volume = storage.volume(&name);
    if storage.list()?.iter().any(|f| f.volid == volume) {
        return Ok(volume);
    }
    let directory = user_path(app, &build.user, "packer/tmp/windows-iso");
    if directory.exists() {
        fs::remove_dir_all(&directory)?; // of an attempt that was interrupted
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)?;
    let make = || {
        let (script, iso) = (directory.join("esd_to_iso.sh"), directory.join(&name));
        fs::write(&script, SCRIPT)?;
        let mut command = app.command("/bin/bash");
        command
            .arg(&script)
            .args([&windows.url, &windows.sha256, &windows.edition])
            .arg(&iso);
        command.current_dir(&directory);
        build
            .command(app, command, log)
            .context("making the Windows ISO failed")?;
        let sum = file_sha256(&iso)?;
        storage
            .upload(&iso, &name, &sum)
            .context("storing the Windows ISO failed")
    };
    let made = make();
    let _ = fs::remove_dir_all(&directory); // about 12 GB
    made.map(|()| volume)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_windows_10_templates_need_it() {
        let ours = crate::templates::shipped();
        assert!(ours.len() >= 10, "only {} templates found", ours.len());
        for path in ours {
            let file = PackerFile::read(&path).unwrap();
            let found = wanted(&file, &Vars::new()).unwrap();
            let name = path.file_name().unwrap().to_str().unwrap();
            assert_eq!(found.is_some(), name.starts_with("win10-"), "{name}");
            let Some(windows) = found else { continue };
            assert!(crate::isos::check_name(&windows.iso_name()).is_ok());
            if name.contains("-pro.") {
                let iso = format!("windows-professional-{}.iso", &windows.sha256[..12]);
                assert_eq!(windows.iso_name(), iso);
            }
            let with =
                |name: &str, value: &str| wanted(&file, &Vars::from([(name.into(), value.into())]));
            assert!(with("iso_file", "x").unwrap().is_none());
            assert!(with("iso_url", "x").unwrap().is_none());
            for (name, value) in [
                ("windows_esd_url", "http://x.example/a';reboot;'.esd"),
                ("windows_esd_edition", "Pro$(reboot)"),
                ("windows_esd_sha256", ""),
            ] {
                assert!(with(name, value).is_err(), "{value}");
            }
        }
    }
}
