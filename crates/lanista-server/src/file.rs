//! Files.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Whether this is a file that we may look at.
pub fn is_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(info) => !info.is_dir(),
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                crate::logging::log!("{}: {err}", path.display());
            }
            false
        }
    }
}

/// Makes a folder and the ones above it.
pub fn make_dir(path: &Path, mode: u32) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(mode)
        .create(path)
        .with_context(|| path.display().to_string())
}

/// Writes a file. The mode counts only when the file is new.
pub fn write(path: &Path, content: impl AsRef<[u8]>, mode: u32) -> Result<()> {
    let write = || {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(mode)
            .open(path)?;
        io::Write::write_all(&mut file, content.as_ref())
    };
    write().with_context(|| path.display().to_string())
}

/// The path with something added to its name.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Copies a file over another one. At any moment, also after a power cut, `to` is the complete old file or the complete new
/// one. `to` may be a running program.
pub fn replace(from: &Path, to: &Path, mode: u32) -> Result<()> {
    let mut source = File::open(from).with_context(|| from.display().to_string())?;
    let fresh = with_suffix(to, ".new");
    let mut copy = || {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(mode)
            .open(&fresh)?;
        io::copy(&mut source, &mut file)?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()?;
        drop(file);
        fs::rename(&fresh, to)
    };
    copy().map_err(|err| {
        let _ = fs::remove_file(&fresh);
        anyhow::Error::from(err).context(to.display().to_string())
    })
}

/// Removes a folder with everything in it, or a file, or nothing when it is not there.
pub fn remove(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(info) if info.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) => Err(err),
    };
    match removed {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            Err(anyhow::Error::from(err).context(path.display().to_string()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn replace_file() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        fs::write(&from, "new").unwrap();
        fs::write(&to, "old").unwrap();
        let mut old = File::open(&to).unwrap(); // like a running program
        replace(&from, &to, 0o711).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "new");
        let mut text = String::new();
        old.read_to_string(&mut text).unwrap();
        assert_eq!(text, "old", "the open file changed");
        assert_eq!(
            fs::metadata(&to).unwrap().permissions().mode() & 0o777,
            0o711
        );

        assert!(replace(&dir.path().join("missing"), &to, 0o711).is_err());
        assert_eq!(
            fs::read_to_string(&to).unwrap(),
            "new",
            "a failed copy changed the file"
        );
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            2,
            "left something behind"
        );
    }

    #[test]
    fn remove_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        remove(&path).unwrap();
        fs::write(&path, "").unwrap();
        remove(&path).unwrap();
        make_dir(&path.join("a/b"), 0o755).unwrap();
        remove(&path).unwrap();
        assert!(!path.exists() && !is_file(&path));
    }
}
