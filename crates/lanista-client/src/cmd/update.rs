use std::path::Path;

use anyhow::{Context, Result, anyhow};

use crate::cli::{Command, Flag, Matches};
use crate::release::{self, Source};
use crate::root::{self, Ctx};
use crate::{info, utils};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("update", "Update the Lanista client").aliases(&["upgrade"]).sub(
            Command::new("client", "Update this Lanista client from the GitHub releases")
                .long(
                    "Downloads the client for this platform from the Lanista GitHub releases, verifies it\n\
                     against the release checksums, and replaces this binary. Set LANISTA_REPO to use a\n\
                     different fork, and GITHUB_TOKEN if that is private.",
                )
                .flags([
                    Flag::bool("force", "reinstall even if already at that version"),
                    Flag::str("version", "install this release tag instead of the latest"),
                ])
                .run(run),
        ),
    );
}

fn run(_: &mut Ctx, m: &Matches) -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| anyhow!("cannot find this binary: {}", utils::os_error(&e)))?;
    let exe = exe.canonicalize().unwrap_or(exe);
    info!("Current version: {}", root::version());
    match update(
        &Source::from_env(),
        m.str("version"),
        root::version(),
        &exe,
        m.bool("force"),
    ) {
        Ok(Some(tag)) => info!("Updated {} to {tag}", exe.display()),
        Ok(None) => info!("Already at the latest version."),
        Err(e) if is_forbidden(&e) => {
            return Err(anyhow!(
                "{e}: you may need to run this with sudo/admin rights to write {}",
                exe.display()
            ));
        }
        Err(e) => return Err(anyhow!("Update failed: {e}")),
    }
    Ok(())
}

fn is_forbidden(error: &anyhow::Error) -> bool {
    let io = error
        .chain()
        .find_map(|e| e.downcast_ref::<std::io::Error>());
    io.is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

/// The file of a release for this platform, as install.sh and `make release` name it.
fn asset_name(os: &str, arch: &str) -> String {
    let os = if os == "macos" { "macOS" } else { os };
    let arch = match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        other => other,
    };
    format!(
        "lanista-client_{os}-{arch}{}",
        if os == "windows" { ".exe" } else { "" }
    )
}

/// Downloads, verifies and installs the client. None: it has that version already.
fn update(
    from: &Source,
    tag: &str,
    current: &str,
    target: &Path,
    force: bool,
) -> Result<Option<String>> {
    let release = from.find(tag)?;
    let number = |version: &str| version.trim_start_matches('v').to_owned();
    if !force && number(&release.tag_name) == number(release::short(current)) {
        return Ok(None);
    }
    let dir = target.parent().context("no directory")?;
    let mut new = tempfile::Builder::new()
        .prefix(".lanista-update-")
        .tempfile_in(dir)?;
    release.fetch(
        &asset_name(std::env::consts::OS, std::env::consts::ARCH),
        &mut new,
    )?;
    #[cfg(unix)]
    std::fs::set_permissions(
        new.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )?;
    let new = new.into_temp_path(); // closes the file
    if cfg!(windows) {
        // A program that runs cannot be overwritten, but renamed
        let _ = std::fs::rename(target, format!("{}.old", target.display()));
    }
    new.persist(target).map_err(|e| e.error)?;
    Ok(Some(release.tag_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::tests::github;

    #[test]
    fn asset_names() {
        assert_eq!(asset_name("linux", "x86_64"), "lanista-client_linux-amd64");
        assert_eq!(asset_name("macos", "aarch64"), "lanista-client_macOS-arm64");
        assert_eq!(
            asset_name("windows", "x86_64"),
            "lanista-client_windows-amd64.exe"
        );
        assert_eq!(
            asset_name("windows", "x86"),
            "lanista-client_windows-386.exe"
        );
    }

    #[test]
    fn updates() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("lanista");
        std::fs::write(&target, "old").unwrap();
        let name = asset_name(std::env::consts::OS, std::env::consts::ARCH);
        let (source, content) = github(&name, b"new");
        assert_eq!(
            update(&source, "", "0.3.0+abc", &target, false).unwrap(),
            None
        );

        *content.lock().unwrap() = b"tampered".to_vec();
        let error = update(&source, "", "0.2.0", &target, false)
            .unwrap_err()
            .to_string();
        assert!(error.contains("checksum mismatch"), "{error}");
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        *content.lock().unwrap() = b"new".to_vec();
        assert_eq!(
            update(&source, "", "v0.3.0", &target, true)
                .unwrap()
                .as_deref(),
            Some("v0.3.0")
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&target.metadata().unwrap().permissions())
                & 0o777,
            0o755
        );
    }
}
