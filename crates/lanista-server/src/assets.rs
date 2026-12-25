//! The Ansible and Packer files that this program contains.

use std::path::Path;

use anyhow::{Context, Result};
use flate2::read::GzDecoder;

use crate::file;

static FILES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/files.tar.gz"));

/// Writes the folders `ansible` and `packer` into `target`, without the example configuration.
pub fn extract(target: &Path) -> Result<()> {
    let mut archive = tar::Archive::new(GzDecoder::new(FILES));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = target.join(entry.path()?);
        if entry.header().entry_type().is_dir() {
            file::make_dir(&path, 0o755)?;
        } else if path
            .file_name()
            .is_none_or(|name| name != "config.yml.example")
        {
            file::make_dir(path.parent().unwrap_or(target), 0o755)?;
            let mut content = Vec::new();
            std::io::copy(&mut entry, &mut content).with_context(|| path.display().to_string())?;
            file::write(&path, content, 0o644)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use walkdir::WalkDir;

    #[test]
    fn everything_is_there() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lanista-server");
        let dir = tempfile::tempdir().unwrap();
        extract(dir.path()).unwrap();
        let mut count = 0;
        for part in ["ansible", "packer"] {
            for entry in WalkDir::new(source.join(part)) {
                let entry = entry.unwrap();
                let copy = dir.path().join(entry.path().strip_prefix(&source).unwrap());
                if entry.file_name() == "config.yml.example" {
                    assert!(!copy.exists());
                } else if entry.file_type().is_file() {
                    assert_eq!(
                        std::fs::read(entry.path()).unwrap(),
                        std::fs::read(&copy).unwrap(),
                        "{copy:?}"
                    );
                    assert_eq!(
                        copy.metadata().unwrap().permissions().mode() & 0o111,
                        0,
                        "{copy:?}"
                    );
                    count += 1;
                }
            }
        }
        let extracted = WalkDir::new(dir.path())
            .into_iter()
            .filter(|e| e.as_ref().unwrap().file_type().is_file());
        assert_eq!(extracted.count(), count);
        assert!(count > 200);
    }
}
