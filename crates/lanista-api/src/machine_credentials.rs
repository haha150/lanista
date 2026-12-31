//! The credentials of the VMs of a range.

use crate::http::{Answer, Ctx, Response, fail};
use crate::range_auth::{self, AuthMaterialPaths};
use anyhow::ensure;
use chrono::{Datelike, Timelike, Utc};
use http::{StatusCode, header};
use russh::keys::ssh_key::{PrivateKey, PublicKey};
use std::fs::File;
use std::io::{Cursor, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

const MAX_SIZE: u64 = 64 * 1024;

/// Reads a file of a range. Never through a link.
pub fn read_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_SIZE,
        "invalid credential file {}",
        path.display()
    );
    let mut bytes = Vec::new();
    file.take(MAX_SIZE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SIZE,
        "invalid credential file {}",
        path.display()
    );
    Ok(bytes)
}

pub fn get_machine_credentials(ctx: &Ctx) -> Answer {
    let range = ctx.range()?;
    let id = range.range_id();
    if id == "ROOT" {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "The ROOT user has no range machine credentials",
        ));
    }
    let paths = range_auth::paths(&ctx.app, id)
        .map_err(|e| fail(StatusCode::BAD_REQUEST, e.to_string()))?;
    let bytes = archive(&paths, id).map_err(|e| {
        if e.downcast_ref::<std::io::Error>()
            .is_some_and(|err| err.kind() == ErrorKind::NotFound)
        {
            return fail(
                StatusCode::NOT_FOUND,
                format!("Range {id} has no machine credentials. Set defaults.use_cert_auth: true and deploy the range first."),
            );
        }
        tracing::error!("machine credentials for range {id} are unusable: {e:#}");
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("The machine credentials of range {id} are invalid; an administrator must restore them from backup."),
        )
    })?;
    Ok(Response::bytes(StatusCode::OK, "application/zip", bytes)
        .download(&format!("{}-machine-credentials.zip", filename_id(id)))
        .header(header::CACHE_CONTROL, "no-store"))
}

fn filename_id(id: &str) -> String {
    id.replace(
        |c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'),
        "_",
    )
}

fn archive(paths: &AuthMaterialPaths, id: &str) -> anyhow::Result<Vec<u8>> {
    let _guard = range_auth::lock();
    range_auth::validate(paths)?;
    let private = read_file(&paths.ssh_key)?;
    let public = read_file(&paths.ssh_public_key)?;
    // The files may have changed since validation. Check the bytes going into the ZIP.
    let key = PrivateKey::from_openssh(&private)?;
    ensure!(
        key.key_data().ed25519().is_some(),
        "SSH private key must be Ed25519"
    );
    let other = PublicKey::from_openssh(std::str::from_utf8(&public)?.trim())?;
    ensure!(
        key.public_key().key_data() == other.key_data(),
        "SSH public and private keys do not match"
    );

    let now = Utc::now();
    let modified = DateTime::from_date_and_time(
        now.year() as u16,
        now.month() as u8,
        now.day() as u8,
        now.hour() as u8,
        now.minute() as u8,
        now.second() as u8,
    )
    .unwrap_or_default();
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(modified);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, mode) in [
        ("README.txt", readme(id).into_bytes(), 0o644),
        ("ssh/lanista_ed25519", private, 0o600),
        ("ssh/lanista_ed25519.pub", public, 0o644),
    ] {
        zip.start_file(name, options.unix_permissions(mode))?;
        zip.write_all(&data)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn readme(id: &str) -> String {
    format!(
        "Lanista machine credentials for range {id}
==========================================

This archive grants administrative access to every VM in the range that was
provisioned with defaults.use_cert_auth: true. Keep it private.

  ssh/lanista_ed25519      range SSH private key (Ed25519)
  ssh/lanista_ed25519.pub  matching public key, installed on the VMs

Log in (Linux, macOS, Windows with OpenSSH; PowerShell is the Windows shell):

  chmod 600 ssh/lanista_ed25519
  ssh -i ssh/lanista_ed25519 -o IdentitiesOnly=yes <user>@<vm-ip>

<user> is defaults.cert_auth_linux_user, cert_auth_macos_user or
cert_auth_windows_user from the range config, or the template's provisioning
account (for example debian or localuser) when those are unset. Non-root Linux
and macOS accounts have passwordless sudo; Windows accounts are Administrators.

Template passwords were replaced by random passwords. They are stored only on
the Lanista server (ranges/<rangeID>/machine-credentials/passwords) and are not
part of this archive. Downloading this archive does not rotate any credential.
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use crate::http::Content;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use zip::ZipArchive;

    fn material(t: &TestApp, id: &str) -> AuthMaterialPaths {
        fs::create_dir_all(t.path(format!("ranges/{id}"))).unwrap();
        range_auth::ensure(t, id).unwrap();
        range_auth::paths(t, id).unwrap()
    }

    #[test]
    fn download_only_contains_readme_and_existing_pair() {
        let t = testing::app("");
        let paths = material(&t, "TEST2");
        let passwords = paths.machine_credentials_dir.join("passwords/hash/vm1");
        fs::create_dir_all(&passwords).unwrap();
        let marker = b"not-for-download";
        fs::write(passwords.join("debian.password"), marker).unwrap();
        let private = fs::read(&paths.ssh_key).unwrap();
        let public = fs::read(&paths.ssh_public_key).unwrap();
        let mut ctx = Ctx::new(
            t.app.clone(),
            ([127, 0, 0, 1], 1).into(),
            Default::default(),
        );
        ctx.range = Some(t.range("TEST2", 2));
        let response = get_machine_credentials(&ctx).unwrap();
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers[header::CONTENT_TYPE], "application/zip");
        assert_eq!(
            response.headers[header::CONTENT_DISPOSITION],
            "attachment; filename=TEST2-machine-credentials.zip"
        );
        let Content::Bytes(bytes) = response.content else {
            panic!("expected a ZIP in memory");
        };
        assert!(!bytes.windows(marker.len()).any(|w| w == marker));
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(zip.len(), 3);
        for (name, expected, mode) in [
            ("README.txt", readme("TEST2").into_bytes(), 0o644),
            ("ssh/lanista_ed25519", private, 0o600),
            ("ssh/lanista_ed25519.pub", public, 0o644),
        ] {
            let mut file = zip.by_name(name).unwrap();
            assert_eq!(file.unix_mode().unwrap() & 0o777, mode);
            assert_eq!(file.compression(), CompressionMethod::Deflated);
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            assert!(data == expected, "{name}");
            assert!(!data.windows(marker.len()).any(|w| w == marker));
        }
    }

    #[test]
    fn route_never_creates_or_repairs_keys() {
        let t = testing::app("");
        let (_, key) = t.user("TEST2", 2, false);
        let get = || {
            t.call(
                "GET",
                "/range/machine-credentials",
                &key,
                serde_json::Value::Null,
            )
        };
        fs::create_dir_all(t.path("ranges/TEST2")).unwrap();
        let (status, body) = get();
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            body["error"],
            "Range TEST2 has no machine credentials. Set defaults.use_cert_auth: true and deploy the range first."
        );
        assert!(!t.path("ranges/TEST2/machine-credentials").exists());
        let paths = material(&t, "TEST2");
        assert_eq!(get().0, StatusCode::OK);
        fs::set_permissions(&paths.ssh_key, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(get().0, StatusCode::INTERNAL_SERVER_ERROR);
        fs::set_permissions(&paths.ssh_key, fs::Permissions::from_mode(0o600)).unwrap();
        let other = material(&t, "OTHER");
        fs::copy(other.ssh_public_key, &paths.ssh_public_key).unwrap();
        assert!(archive(&paths, "TEST2").is_err());
    }

    #[test]
    fn route_denies_another_users_range() {
        let t = testing::app("");
        let (_, key) = t.user("OTHER", 3, false);
        t.range("TEST2", 2);
        material(&t, "TEST2");
        let (status, _) = t.call(
            "GET",
            "/range/machine-credentials?rangeID=TEST2",
            &key,
            serde_json::Value::Null,
        );
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[test]
    fn filename_has_no_path_components() {
        assert_eq!(filename_id("TEAM/../x y"), "TEAM____x_y");
    }

    #[test]
    fn rejects_links_and_paths_outside_ranges() {
        let t = testing::app("");
        let mut paths = material(&t, "TEST2");
        let range = t.path("ranges/TEST2");
        for path in [&paths.ssh_key, &paths.ssh_key_dir, &range] {
            let moved = path.with_extension("real");
            fs::rename(path, &moved).unwrap();
            symlink(&moved, path).unwrap();
            assert!(archive(&paths, "TEST2").is_err());
            fs::remove_file(path).unwrap();
            fs::rename(moved, path).unwrap();
        }
        paths.machine_credentials_dir = paths.ranges_dir.join("../elsewhere/machine-credentials");
        assert!(archive(&paths, "TEST2").is_err());
    }

    #[test]
    fn reads_only_regular_files_up_to_the_limit_without_following_links() {
        let t = testing::app("");
        let file = t.path("target");
        fs::write(&file, vec![0; MAX_SIZE as usize]).unwrap();
        assert_eq!(read_file(&file).unwrap().len() as u64, MAX_SIZE);
        symlink(&file, t.path("link")).unwrap();
        assert!(read_file(&t.path("link")).is_err());
        assert!(read_file(&t.path("")).is_err());
        fs::write(&file, vec![0; MAX_SIZE as usize + 1]).unwrap();
        assert!(read_file(&file).is_err());
    }
}
