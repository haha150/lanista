//! Packs lanista-server/ansible and lanista-server/packer into one compressed file, which the program contains.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use flate2::{Compression, write::GzEncoder};

const INVENTORY: &str = "ansible/range-management/dynamic-inventory";
const ADDONS: &str = "ansible/addons/requirements.yml";

fn main() -> io::Result<()> {
    // Relative to this package: with an absolute path, working copies that share a target folder pack each other's files
    let files = Path::new("../../lanista-server");
    for name in ["ansible", "packer"] {
        println!("cargo::rerun-if-changed={}", files.join(name).display());
    }
    if !files.join(INVENTORY).is_file() {
        // git does not have this program, so without a check a server that can't deploy anything could be built
        println!(
            "cargo::rerun-if-changed={}",
            files.join(INVENTORY).display()
        );
        println!(
            "cargo::error=lanista-server/{INVENTORY} is missing. Build it first: make build-inventory"
        );
        return Ok(());
    }

    if !files.join(ADDONS).is_file() {
        println!("cargo::rerun-if-changed={}", files.join(ADDONS).display());
        println!("cargo::error=lanista-server/{ADDONS} is missing. Get it first: make addons");
        return Ok(());
    }

    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or(io::ErrorKind::NotFound)?)
        .join("files.tar.gz");
    // The best level takes seconds more in an unoptimized build script, and only matters for a release
    let release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    let level = if release {
        Compression::best()
    } else {
        Compression::fast()
    };
    let mut archive = tar::Builder::new(GzEncoder::new(File::create(out)?, level));
    for name in ["ansible", "packer"] {
        add(&mut archive, files, Path::new(name))?;
    }
    archive.into_inner()?.finish()?;
    Ok(())
}

/// Adds a folder in a fixed order and without times or owners, so the same files give the same program.
fn add(archive: &mut tar::Builder<impl io::Write>, root: &Path, dir: &Path) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(root.join(dir))?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = dir.join(entry.file_name());
        let mut header = tar::Header::new_gnu();
        if entry.file_type()?.is_dir() {
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            header.set_mode(0o755);
            archive.append_data(&mut header, &path, io::empty())?;
            add(archive, root, &path)?;
        } else {
            let content = fs::read(entry.path())?;
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            archive.append_data(&mut header, &path, content.as_slice())?;
        }
    }
    Ok(())
}
