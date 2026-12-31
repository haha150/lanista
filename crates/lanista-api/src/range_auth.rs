//! The SSH keys of ranges, with which the host signs in to their VMs.

use crate::app::App;
use anyhow::{Context, bail, ensure};
use nix::unistd::{Uid, User};
use parking_lot::{Mutex, MutexGuard};
use regex::Regex;
use russh::keys::ssh_key::{LineEnding, PrivateKey, PublicKey};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

/// What the ID of a range may look like. Proxmox has the same rule for pools, and it is a directory too.
pub static RANGE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z][A-Za-z0-9_\-]*(/[A-Za-z0-9_\-]+){0,2}$").expect("a correct pattern")
});

pub struct AuthMaterialPaths {
    /// The directory of all ranges.
    pub ranges_dir: PathBuf,
    pub machine_credentials_dir: PathBuf,
    pub ssh_key_dir: PathBuf,
    pub ssh_key: PathBuf,
    pub ssh_public_key: PathBuf,
}

impl AuthMaterialPaths {
    fn new(ranges_dir: PathBuf, machine_credentials_dir: PathBuf) -> Self {
        let ssh_key_dir = machine_credentials_dir.join("ssh");
        Self {
            ranges_dir,
            ssh_key: ssh_key_dir.join("lanista_ed25519"),
            ssh_public_key: ssh_key_dir.join("lanista_ed25519.pub"),
            ssh_key_dir,
            machine_credentials_dir,
        }
    }

    fn range_dir(&self) -> anyhow::Result<&Path> {
        self.machine_credentials_dir
            .parent()
            .context("machine credentials are outside the ranges directory")
    }

    /// Says that there were keys before, so that lost ones are not replaced: the VMs would not accept new ones.
    fn marker(&self) -> anyhow::Result<PathBuf> {
        Ok(self.range_dir()?.join(".machine-credentials-initialized"))
    }
}

/// Hold this while making or replacing the files. `ensure` takes it itself.
pub fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock()
}

/// The directory of a range that has complete, valid keys. Makes and changes nothing.
pub fn machine_credentials_dir(app: &App, range_id: &str) -> anyhow::Result<PathBuf> {
    let paths = paths(app, range_id)?;
    validate(&paths)?;
    Ok(paths.machine_credentials_dir)
}

pub fn paths(app: &App, range_id: &str) -> anyhow::Result<AuthMaterialPaths> {
    ensure!(
        RANGE_ID.is_match(range_id),
        "invalid range ID \"{range_id}\""
    );
    let ranges = app.path("ranges");
    let credentials = ranges.join(range_id).join("machine-credentials");
    Ok(AuthMaterialPaths::new(ranges, credentials))
}

/// Makes the files when there never were any. They appear completely or not at all. Existing ones are never replaced:
/// a failed deployment must not change the keys of the VMs.
pub fn ensure(app: &App, range_id: &str) -> anyhow::Result<()> {
    let paths = paths(app, range_id)?;
    let _guard = lock();
    if is_there(&paths.machine_credentials_dir)? {
        validate(&paths)?;
        set_owner(&paths)?;
        return mark_initialized(&paths);
    }
    validate_parents(&paths)?;
    ensure!(
        !is_there(&paths.marker()?)?,
        "previously provisioned machine credentials are missing; restore the original material"
    );
    let staging = tempfile::Builder::new()
        .prefix(".machine-credentials-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(paths.range_dir()?)?;
    let staged = AuthMaterialPaths::new(paths.ranges_dir.clone(), staging.path().into());
    generate(&staged)?;
    validate(&staged)?;
    set_owner(&staged)?;
    if let Err(e) = fs::rename(staging.path(), &paths.machine_credentials_dir) {
        // The other service may have been faster. Never replace its keys
        validate(&paths)
            .map_err(|_| anyhow::Error::from(e).context("failed to publish machine credentials"))?;
    }
    mark_initialized(&paths)
}

/// Is something with this name there, also a link that leads nowhere?
fn is_there(path: &Path) -> std::io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        other => other.map(|_| true),
    }
}

/// Writes a new file, to the disk and not only into its cache.
fn write_new(path: &Path, content: &[u8], mode: u32) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    let mut file = options.write(true).create_new(true).mode(mode).open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

fn mark_initialized(paths: &AuthMaterialPaths) -> anyhow::Result<()> {
    match write_new(&paths.marker()?, b"", 0o600) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(()),
        other => other?,
    }
    Ok(File::open(paths.range_dir()?)?.sync_all()?)
}

fn generate(paths: &AuthMaterialPaths) -> anyhow::Result<()> {
    DirBuilder::new().mode(0o700).create(&paths.ssh_key_dir)?;
    let pair = russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&rand::random());
    let mut key = PrivateKey::from(pair);
    let public = key.public_key().to_openssh()?;
    key.set_comment("lanista");
    let private = key.to_openssh(LineEnding::LF)?;
    write_new(&paths.ssh_key, private.as_bytes(), 0o600)?;
    let public = format!("{}\n", public.trim());
    write_new(&paths.ssh_public_key, public.as_bytes(), 0o644)?;
    Ok(())
}

/// Refuses links: the user of the main service can write in the directory of a range, and root uses the files.
fn validate_parents(paths: &AuthMaterialPaths) -> anyhow::Result<()> {
    let outside = "machine credentials are outside the ranges directory";
    let relative = paths.range_dir()?.strip_prefix(&paths.ranges_dir);
    let relative = relative.context(outside)?;
    let mut parts = relative.components();
    ensure!(parts.all(|c| matches!(c, Component::Normal(_))), outside);
    let check = |d: &Path| -> anyhow::Result<()> {
        let info = fs::symlink_metadata(d).with_context(|| d.display().to_string())?;
        ensure!(
            info.is_dir(),
            "credential parent {} is not a directory",
            d.display()
        );
        Ok(())
    };
    let mut directory = paths.ranges_dir.clone();
    check(&directory)?;
    for part in relative {
        directory.push(part);
        check(&directory)?;
    }
    Ok(())
}

pub fn validate(paths: &AuthMaterialPaths) -> anyhow::Result<()> {
    validate_parents(paths)?;
    let info = |path: &Path| fs::symlink_metadata(path).with_context(|| path.display().to_string());
    for path in [&paths.machine_credentials_dir, &paths.ssh_key_dir] {
        let info = info(path)?;
        ensure!(
            info.is_dir() && info.permissions().mode() & 0o077 == 0,
            "credential directory {} must be a private directory (0700)",
            path.display()
        );
    }
    for path in [&paths.ssh_key, &paths.ssh_public_key] {
        let info = info(path)?;
        let mode = info.permissions().mode();
        ensure!(
            info.is_file() && info.len() <= 64 * 1024 && mode & 0o022 == 0,
            "invalid credential file {}",
            path.display()
        );
        ensure!(
            path != &paths.ssh_key || mode & 0o077 == 0,
            "private key {} must not be accessible by group or other users",
            path.display()
        );
    }
    let private = PrivateKey::from_openssh(fs::read(&paths.ssh_key)?)
        .map_err(|e| anyhow::anyhow!("invalid SSH private key: {e}"))?;
    ensure!(
        private.key_data().ed25519().is_some(),
        "SSH private key must be Ed25519"
    );
    let public = fs::read_to_string(&paths.ssh_public_key).unwrap_or_default();
    match PublicKey::from_openssh(public.trim()) {
        Ok(p) if p.key_data() == private.public_key().key_data() => Ok(()),
        _ => bail!("SSH public and private keys do not match"),
    }
}

/// Both services use the files, and only their owner may read them.
fn set_owner(paths: &AuthMaterialPaths) -> anyhow::Result<()> {
    if !Uid::effective().is_root() {
        return Ok(());
    }
    let error = "failed to make machine credentials readable by lanista";
    let user = User::from_name(crate::files::SERVICE_USER)?.context(error)?;
    for path in [
        &paths.machine_credentials_dir,
        &paths.ssh_key_dir,
        &paths.ssh_key,
        &paths.ssh_public_key,
    ] {
        std::os::unix::fs::lchown(path, Some(user.uid.as_raw()), None).context(error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn names(directory: &Path) -> Vec<String> {
        let entries = fs::read_dir(directory).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn range_ids_are_checked() {
        let t = testing::app("");
        for id in ["TEST2", "TEAM/TEST2"] {
            let wanted = t.path(format!("ranges/{id}/machine-credentials"));
            assert_eq!(paths(&t, id).unwrap().machine_credentials_dir, wanted);
        }
        for id in ["", ".", "../TEST2", "TEST2/a/b/c", "TEST2/../a", "A\n"] {
            assert!(paths(&t, id).is_err(), "{id}");
        }
    }

    #[test]
    fn keys_are_made_once() {
        let t = testing::app("");
        let range = t.path("ranges/TEAM/TEST2");
        assert!(ensure(&t, "TEAM/TEST2").is_err());
        fs::create_dir_all(&range).unwrap();
        ensure(&t, "TEAM/TEST2").unwrap();
        assert_eq!(
            names(&range),
            [".machine-credentials-initialized", "machine-credentials"]
        );
        let p = paths(&t, "TEAM/TEST2").unwrap();
        assert_eq!(names(&p.machine_credentials_dir), ["ssh"]);
        let marker = p.marker().unwrap();
        for path in [
            &p.machine_credentials_dir,
            &p.ssh_key_dir,
            &p.ssh_key,
            &marker,
        ] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{path:?}");
        }
        let read = || {
            (
                fs::read(&p.ssh_key).unwrap(),
                fs::read(&p.ssh_public_key).unwrap(),
            )
        };
        let before = read();
        assert!(before.1.starts_with(b"ssh-ed25519 ") && before.1.ends_with(b"\n"));
        let other = p.machine_credentials_dir.join("other");
        fs::write(&other, "stays").unwrap();
        ensure(&t, "TEAM/TEST2").unwrap();
        assert!(before == read() && fs::read(other).unwrap() == b"stays");
        let found = machine_credentials_dir(&t, "TEAM/TEST2").unwrap();
        assert_eq!(found, p.machine_credentials_dir);
    }

    #[test]
    fn broken_keys_are_never_replaced() {
        let t = testing::app("");
        fs::create_dir_all(t.path("ranges/TEST2")).unwrap();
        let p = paths(&t, "TEST2").unwrap();
        assert!(machine_credentials_dir(&t, "TEST2").is_err());
        assert!(!p.machine_credentials_dir.exists());
        ensure(&t, "TEST2").unwrap();
        for (path, other) in [
            (&p.ssh_key, &p.ssh_public_key),
            (&p.ssh_public_key, &p.ssh_key),
        ] {
            let (original, others) = (fs::read(path).unwrap(), fs::read(other).unwrap());
            fs::write(path, "corrupt").unwrap();
            assert!(ensure(&t, "TEST2").is_err());
            assert_eq!(fs::read(path).unwrap(), b"corrupt");
            fs::remove_file(path).unwrap();
            assert!(ensure(&t, "TEST2").is_err());
            assert!(!path.exists() && fs::read(other).unwrap() == others);
            fs::write(path, original).unwrap();
            chmod(path, 0o600);
            ensure(&t, "TEST2").unwrap();
        }
        chmod(&p.ssh_key, 0o644);
        assert!(validate(&p).is_err(), "others can read the key");
        let outside = t.path("key");
        fs::rename(&p.ssh_key, &outside).unwrap();
        chmod(&outside, 0o600);
        std::os::unix::fs::symlink(&outside, &p.ssh_key).unwrap();
        assert!(validate(&p).is_err(), "a link out of the range");
        fs::remove_dir_all(&p.machine_credentials_dir).unwrap();
        assert!(ensure(&t, "TEST2").is_err(), "lost keys");
        assert!(!p.machine_credentials_dir.exists());
    }

    #[test]
    fn the_range_may_not_be_a_link() {
        let t = testing::app("");
        fs::create_dir_all(t.path("elsewhere")).unwrap();
        fs::create_dir_all(t.path("ranges")).unwrap();
        std::os::unix::fs::symlink(t.path("elsewhere"), t.path("ranges/TEST2")).unwrap();
        assert!(ensure(&t, "TEST2").is_err());
        assert!(names(&t.path("elsewhere")).is_empty());
    }
}
