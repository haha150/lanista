//! Who owns what in the install folder. Root runs the program, the files in `ansible` and `packer`, and what config.yml
//! says, so the user of the main service can read these but not change or replace them. Other users of this server can
//! read no secrets.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use anyhow::{Context, Result};
use lanista_core::Config;

use crate::{cert, config, file, user};

/// The user, and the group, of the main service.
pub const SERVICE: &str = "lanista";

/// Makes the folders that the services need and gives everything its owner. The services must not be running.
pub fn set(root: &Path, config: &Config) -> Result<()> {
    set_for(root, config, "root", SERVICE)
}

fn set_for(root: &Path, config: &Config, admin: &str, service: &str) -> Result<()> {
    // First the folder itself: from here on nobody else can put something in the place of what is in it
    let own = |path: &Path, owner: &str, group: &str, mode: u32| -> Result<()> {
        user::own(path, owner, group)?;
        fs::set_permissions(path, Permissions::from_mode(mode))
            .with_context(|| path.display().to_string())
    };
    own(root, admin, admin, 0o755)?;
    own(&root.join("lanista-server"), admin, admin, 0o711)?;

    // Both services make folders in these. The sticky bit keeps the main one from replacing those of root. Not for
    // `install`: with this bit, Linux does not let root write to the logs in it that belong to the main service
    for name in ["resources", "users"] {
        let dir = root.join(name);
        file::make_dir(&dir, 0o755)?;
        own(&dir, admin, service, 0o1775)?;
    }
    let dir = root.join("install");
    file::make_dir(&dir, 0o700)?;
    own(&dir, service, service, 0o700)?;

    // The main service reads the roles in it. add-user.yml copies them, as root, for new users
    let dir = root.join("users/root");
    file::make_dir(&dir, 0o750)?;
    user::own_all(&dir, admin, service)?;
    own(&dir, admin, service, 0o750)?;
    // Programs that root runs too
    for name in ["resources/packer", "resources/headscale"] {
        let dir = root.join(name);
        if dir.is_dir() {
            user::own_all(&dir, admin, admin)?;
        }
    }

    for name in ["blueprints", "ranges", "sources"] {
        let dir = root.join(name);
        file::make_dir(&dir, 0o755)?;
        user::own(&dir, service, service)?;
    }
    // Ansible puts its modules here when the main service starts it
    let dir = root.join("ansible/tmp");
    file::make_dir(&dir, 0o700)?;
    own(&dir, service, service, 0o700)?;

    let data = config::data_dir(config);
    file::make_dir(&data.join("storage"), 0o755)?;
    user::own_all(&data, service, service)?;
    own(&data, service, service, 0o700)?;

    // The main service may not be able to read the certificate of Proxmox, and it can't make one in this folder
    let own_cert = cert::own(root)?;
    own(&own_cert.cert, admin, service, 0o644)?;
    own(&own_cert.key, admin, service, 0o640)?;
    own(&root.join("config.yml"), admin, service, 0o640)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nix::unistd::{Group, Uid, User};

    #[test]
    fn secrets_and_programs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let config = Config {
            data_directory: root.join("db").display().to_string(),
            ..Config::default()
        };
        file::make_dir(&root.join("ansible"), 0o755).unwrap();
        for (path, mode) in [
            ("config.yml", 0o644),
            ("lanista-server", 0o755),
            ("db/data.db", 0o644),
        ] {
            file::make_dir(root.join(path).parent().unwrap(), 0o755).unwrap();
            file::write(&root.join(path), "x", mode).unwrap();
        }
        // The names of the user of this test: only root can give files away
        let me = User::from_uid(Uid::effective()).unwrap().unwrap();
        let group = Group::from_gid(me.gid).unwrap().unwrap().name;
        if me.name != group {
            return;
        }
        for _ in 0..2 {
            set_for(root, &config, &me.name, &me.name).unwrap();
        }
        for (path, mode) in [
            ("", 0o755),
            ("lanista-server", 0o711),
            ("config.yml", 0o640),
            ("key.pem", 0o640),
            ("cert.pem", 0o644),
            ("db", 0o700),
            ("install", 0o700),
            ("users", 0o1775),
            ("users/root", 0o750),
            ("resources", 0o1775),
            ("ansible/tmp", 0o700),
        ] {
            let found = root.join(path).metadata().unwrap().permissions().mode() & 0o7777;
            assert_eq!(found, mode, "{path}: {found:o}");
        }
        for path in ["db/storage", "blueprints", "ranges", "sources"] {
            assert!(root.join(path).is_dir(), "{path}");
        }
    }
}
