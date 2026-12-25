//! Helpers for files and their owners.

use anyhow::Context;
use nix::fcntl::{OFlag, openat};
use nix::sys::stat::Mode;
use nix::unistd::{Gid, Group, Uid, User};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use walkdir::WalkDir;

/// The user the main service runs as.
pub const SERVICE_USER: &str = "lanista";

/// Is there a file (not a directory) that we can see?
pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// All files below `root` whose path ends with one of `endings`, sorted.
pub fn find_files(root: &Path, endings: &[&str]) -> anyhow::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in WalkDir::new(root).sort_by_file_name() {
        let entry = match entry {
            // Deleted while we look, for example a temporary file of a Packer build
            Err(e) if e.depth() > 0 && is_missing(&e) => continue,
            entry => entry?,
        };
        let path = entry.path();
        if !entry.file_type().is_dir()
            && path
                .to_str()
                .is_some_and(|p| endings.iter().any(|e| p.ends_with(e)))
        {
            found.push(path.to_owned());
        }
    }
    Ok(found)
}

fn is_missing(e: &walkdir::Error) -> bool {
    e.io_error()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Was the file changed within this time?
pub fn changed_within(path: &Path, time: Duration) -> bool {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
    modified.is_some_and(|m| m.elapsed().map_or(true, |age| age <= time))
}

/// Makes the file if there is none, and gives it the time of now.
pub fn touch(path: &Path) -> std::io::Result<()> {
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.set_modified(std::time::SystemTime::now())
}

/// Opens a file or directory below `base`, and never goes through a link on the way: for directories that programs of
/// users can write to.
pub fn open_below(base: &Path, relative: &Path) -> io::Result<fs::File> {
    let flags = OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK;
    let mut at = fs::File::open(base)?;
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        at = openat(&at, name, flags, Mode::empty())?.into();
    }
    Ok(at)
}

/// Reads a plain file of at most `max` bytes with `open_below`.
pub fn read_below(base: &Path, relative: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = open_below(base, relative)?;
    let mut content = Vec::new();
    if file.metadata()?.is_file() {
        file.take(max + 1).read_to_end(&mut content)?;
        if content.len() as u64 <= max {
            return Ok(content);
        }
    }
    let message = format!(
        "{} is not a plain file, or too large",
        base.join(relative).display()
    );
    Err(io::Error::other(message))
}

fn ids(user: &str) -> anyhow::Result<(Uid, Gid)> {
    let user = User::from_name(user)?.with_context(|| format!("there is no user {user}"))?;
    Ok((user.uid, user.gid))
}

/// Makes a command of the root service run as the user of the main service. Everything that reads a range config, the
/// notes of a VM or the roles of a user needs this: Ansible runs code that is in them.
pub fn run_as_service_user(command: &mut std::process::Command) -> anyhow::Result<()> {
    if !nix::unistd::geteuid().is_root() {
        return Ok(());
    }
    let user = User::from_name(SERVICE_USER)?
        .with_context(|| format!("there is no user {SERVICE_USER}"))?;
    let group = Group::from_name(SERVICE_USER)?
        .with_context(|| format!("there is no group {SERVICE_USER}"))?;
    // This also drops the other groups of root
    command
        .uid(user.uid.as_raw())
        .gid(group.gid.as_raw())
        .env("HOME", &user.dir)
        .env("USER", SERVICE_USER)
        .env("LOGNAME", SERVICE_USER)
        // Its own files are otherwise in a folder of root
        .env("ANSIBLE_LOCAL_TEMP", "/tmp");
    Ok(())
}

/// Gives a file to a user and their group.
pub fn chown(path: &Path, user: &str) -> anyhow::Result<()> {
    let (uid, gid) = ids(user)?;
    nix::unistd::chown(path, Some(uid), Some(gid))
        .with_context(|| format!("cannot chown {}", path.display()))
}

/// Gives a directory with everything in it to a user and their group. Links are changed, not what they point to.
pub fn chown_all(path: &Path, user: &str) -> anyhow::Result<()> {
    let (uid, gid) = ids(user)?;
    chown_tree(path, uid, gid)
}

fn chown_tree(path: &Path, uid: Uid, gid: Gid) -> anyhow::Result<()> {
    for entry in WalkDir::new(path) {
        let entry = entry?;
        std::os::unix::fs::lchown(entry.path(), Some(uid.as_raw()), Some(gid.as_raw()))
            .with_context(|| format!("failed to chown {}", entry.path().display()))?;
    }
    Ok(())
}

/// The owner and mode of a range directory: both services write there. Problems go to the log.
pub fn set_range_dir_permissions(path: &Path) {
    let set = || -> anyhow::Result<()> {
        let (uid, _) = ids(SERVICE_USER)?;
        let group = Group::from_name(SERVICE_USER)?.context("there is no group lanista")?;
        chown_tree(path, uid, group.gid)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o770))?;
        Ok(())
    };
    if let Err(e) = set() {
        tracing::error!(
            "Failed to set the permissions of range directory {}: {e:#}",
            path.display()
        );
    }
}

/// Changes a block of lines between two marks, like `blockinfile` of Ansible. `marker` contains `{mark}`. Without
/// `block`, the block is taken out. Returns the new text.
pub fn apply_block(text: &str, marker: &str, block: Option<&str>) -> String {
    let (begin, end) = (
        marker.replacen("{mark}", "BEGIN", 1),
        marker.replacen("{mark}", "END", 1),
    );
    let mut lines: Vec<&str> = Vec::new();
    let mut found = false;
    let mut old = text.split('\n');
    while let Some(line) = old.next() {
        if line.trim() != begin {
            lines.push(line);
            continue;
        }
        found = true;
        lines.extend(block.iter().flat_map(|b| [begin.as_str(), b, end.as_str()]));
        old.by_ref().find(|l| l.trim() == end);
    }
    if let (Some(block), false) = (block, found) {
        if lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.extend([begin.as_str(), block, end.as_str()]);
    }
    let mut new = lines.join("\n");
    if text.ends_with('\n') && !new.is_empty() && !new.ends_with('\n') {
        new.push('\n');
    }
    new
}

/// `apply_block` for a file. Returns whether something changed.
pub fn apply_block_to_file(
    path: &Path,
    marker: &str,
    block: Option<&str>,
) -> std::io::Result<bool> {
    let text = fs::read_to_string(path)?;
    let new = apply_block(&text, marker, block);
    let changed = text.trim() != new.trim();
    if changed {
        fs::write(path, new)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks() {
        let mark = "# {mark} LANISTA";
        let one = apply_block("a\nb\n", mark, Some("x\ny"));
        assert_eq!(one, "a\nb\n# BEGIN LANISTA\nx\ny\n# END LANISTA\n");
        let two = apply_block(&format!("{one}c\n"), mark, Some("z"));
        assert_eq!(two, "a\nb\n# BEGIN LANISTA\nz\n# END LANISTA\nc\n");
        assert_eq!(apply_block(&two, mark, None), "a\nb\nc\n");
        assert_eq!(apply_block("a\n", mark, None), "a\n");
    }

    #[test]
    fn links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        fs::create_dir_all(base.join("a/b")).unwrap();
        fs::write(base.join("a/b/file"), "text").unwrap();
        fs::write(dir.path().join("outside"), "secret").unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside"), base.join("link")).unwrap();
        std::os::unix::fs::symlink(base.join("a"), base.join("c")).unwrap();
        nix::unistd::mkfifo(&base.join("pipe"), Mode::S_IRWXU).unwrap();
        let read = |path: &str| read_below(&base, Path::new(path), 4);
        assert_eq!(read("a/b/file").unwrap(), b"text");
        assert!(read_below(&base, Path::new("a/b/file"), 3).is_err());
        assert_eq!(read("a/x").unwrap_err().kind(), io::ErrorKind::NotFound);
        for bad in [
            "link",
            "c/b/file",
            "../outside",
            "/etc/hostname",
            "a",
            "pipe",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_and_touches() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.yml", "a.yaml", "c.txt"] {
            touch(&dir.path().join(name)).unwrap();
        }
        let found = find_files(dir.path(), &[".yml", ".yaml"]).unwrap();
        assert_eq!(found, [dir.path().join("a.yaml"), dir.path().join("b.yml")]);
        assert!(changed_within(&found[0], Duration::from_secs(60)));
        assert!(!changed_within(
            &dir.path().join("none"),
            Duration::from_secs(60)
        ));
    }
}
