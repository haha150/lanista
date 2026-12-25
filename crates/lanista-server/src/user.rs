//! Users of this server, and who owns files.

use std::path::Path;

use anyhow::{Context, Result};
use nix::unistd::{Group, User};
use walkdir::WalkDir;

pub fn is_root() -> bool {
    nix::unistd::geteuid().is_root()
}

/// Gives a file or folder to a user and a group. A link is changed itself, not what it points to.
pub fn own(path: &Path, user: &str, group: &str) -> Result<()> {
    give(WalkDir::new(path).max_depth(0), user, group)
}

/// Gives a folder with everything in it to a user and a group. It has files that others wrote, and a link in it must not
/// give away a file of the system.
pub fn own_all(path: &Path, user: &str, group: &str) -> Result<()> {
    give(WalkDir::new(path), user, group)
}

fn give(files: WalkDir, user: &str, group: &str) -> Result<()> {
    let uid = User::from_name(user)?
        .with_context(|| format!("there is no user {user}"))?
        .uid;
    let gid = Group::from_name(group)?
        .with_context(|| format!("there is no group {group}"))?
        .gid;
    for entry in files {
        let entry = entry?;
        std::os::unix::fs::lchown(entry.path(), Some(uid.as_raw()), Some(gid.as_raw()))
            .with_context(|| entry.path().display().to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn users() {
        assert!(own(Path::new("/nonexistent"), "root", "root").is_err());
        assert!(own(Path::new("/tmp"), "no-such-user", "root").is_err());
        assert!(own(Path::new("/tmp"), "root", "no-such-group").is_err());
    }
}
