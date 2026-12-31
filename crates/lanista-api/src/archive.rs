//! Unpacks archives that people send: only plain files and directories, only below the target, and only so much.

use anyhow::Context;
use flate2::read::MultiGzDecoder;
use std::cell::Cell;
use std::ffi::OsStr;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use tar::EntryType;

#[derive(Clone, Copy, Debug, Default)]
pub struct ExtractOptions {
    /// The most bytes to unpack; 0 is no limit.
    pub max_bytes: u64,
    /// Leaves out a directory that everything is in.
    pub strip_single_root: bool,
    /// Refuses links and devices. Without this they are left out.
    pub reject_dangerous_entries: bool,
}

/// The archive is at fault, not the server.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct BadArchive(pub String);

fn bad(message: impl Into<String>) -> anyhow::Error {
    BadArchive(message.into()).into()
}

/// More than any source has. Each file costs an inode, also when it is empty.
const MAX_ENTRIES: usize = 200_000;
/// For everything between the contents of two files: headers, long names, attributes.
const MAX_METADATA: u64 = 4 << 20;

pub fn extract_tar(archive: &Path, to: &Path, options: ExtractOptions) -> anyhow::Result<()> {
    let open = || File::open(archive).context("failed to open tar file");
    extract_tar_with(open, to, options)
}

pub fn extract_tar_gz(archive: &Path, to: &Path, options: ExtractOptions) -> anyhow::Result<()> {
    let open = || -> anyhow::Result<_> {
        let mut file = File::open(archive)?;
        let mut magic = Vec::new();
        file.by_ref().take(2).read_to_end(&mut magic)?;
        if magic != [0x1f, 0x8b] {
            return Err(bad("gzip: invalid header"));
        }
        file.rewind()?;
        Ok(MultiGzDecoder::new(io::BufReader::new(file)))
    };
    extract_tar_with(open, to, options)
}

/// Unpacks a `.tar.gz`, `.tgz` or `.zip`. `name` is the name the sender gave it.
pub fn extract_named(
    archive: &Path,
    name: &str,
    to: &Path,
    options: ExtractOptions,
) -> anyhow::Result<()> {
    let lower = name.to_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_tar_gz(archive, to, options)
    } else if lower.ends_with(".zip") {
        extract_zip(archive, to, options)
    } else {
        let ending = lower.rfind('.').map_or("", |dot| &lower[dot..]);
        Err(bad(format!(
            "unsupported archive type {ending:?} (expected .tar.gz, .tgz, or .zip)"
        )))
    }
}

fn too_big(options: ExtractOptions) -> anyhow::Error {
    let max = options.max_bytes;
    bad(format!("archive exceeds {max}-byte decompressed limit"))
}

/// What may still be read from the unpacked stream. The tar library reads long names into memory by itself, so the
/// limit has to be below it.
struct Limited<R> {
    inner: R,
    left: Rc<Cell<u64>>,
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.left.get();
        if left == 0 {
            return Err(io::Error::other("too much data"));
        }
        let max = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buffer[..max])?;
        self.left.set(left - n as u64);
        Ok(n)
    }
}

/// Calls `work` with each entry of a tar file.
fn each_entry<R: Read>(
    reader: R,
    options: ExtractOptions,
    mut work: impl FnMut(&mut dyn Read, &str, EntryType) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let left = Rc::new(Cell::new(0));
    let mut total = match options.max_bytes {
        0 => u64::MAX,
        max => max,
    };
    let mut archive = tar::Archive::new(Limited {
        inner: reader,
        left: left.clone(),
    });
    let mut entries = archive.entries()?;
    for count in 0.. {
        let allowed = total.min(MAX_METADATA);
        left.set(allowed);
        let next = entries.next();
        if left.get() == 0 && allowed == total {
            return Err(too_big(options));
        }
        let Some(entry) = next else { return Ok(()) };
        let mut entry = entry.map_err(|e| bad(format!("malformed tar: {e}")))?;
        total -= allowed - left.get();
        if count >= MAX_ENTRIES {
            return Err(bad(format!("archive has more than {MAX_ENTRIES} entries")));
        }

        let name = String::from_utf8(entry.path_bytes().into_owned())
            .map_err(|_| bad("archive has a file name that is not UTF-8"))?;
        // A few bytes can stand for terabytes of zeros
        let mut sparse = entry.header().entry_type() == EntryType::GNUSparse;
        if let Ok(Some(extensions)) = entry.pax_extensions() {
            sparse |= extensions
                .flatten()
                .any(|x| x.key_bytes().starts_with(b"GNU.sparse."));
        }
        if sparse {
            return Err(bad(format!(
                "archive contains sparse file {name:?} (unsupported)"
            )));
        }
        // Old tar programs mark directories only with the slash
        let kind = match entry.header().entry_type() {
            EntryType::Regular if name.ends_with('/') => EntryType::Directory,
            kind => kind,
        };
        left.set(total);
        let result = work(&mut entry, &name, kind)
            // What was not used counts too, and must not be taken for metadata
            .and_then(|()| {
                io::copy(&mut entry, &mut io::sink())
                    .map(drop)
                    .map_err(|e| bad(format!("malformed tar: {e}")))
            });
        total = left.get();
        if total == 0 {
            return Err(too_big(options));
        }
        result?;
    }
    Ok(())
}

fn extract_tar_with<R: Read>(
    open: impl Fn() -> anyhow::Result<R>,
    to: &Path,
    options: ExtractOptions,
) -> anyhow::Result<()> {
    let mut root = SingleRoot::default();
    if options.strip_single_root {
        each_entry(open()?, options, |_, name, kind| {
            // Pure metadata does not count
            if !kind.is_pax_global_extensions() {
                root.add(name, kind.is_dir());
            }
            Ok(())
        })?;
    }
    let target = Target::new(to)?;
    each_entry(open()?, options, |content, name, kind| {
        match kind {
            EntryType::Regular | EntryType::Directory => {}
            EntryType::Symlink
            | EntryType::Link
            | EntryType::Char
            | EntryType::Block
            | EntryType::Fifo
                if options.reject_dangerous_entries =>
            {
                let kind = char::from(kind.as_byte());
                return Err(bad(format!(
                    "archive contains dangerous entry type ({kind}) for {name:?}"
                )));
            }
            _ => return Ok(()),
        }
        target.add(root.strip(name), kind.is_dir(), content)
    })
}

pub fn extract_zip(archive: &Path, to: &Path, options: ExtractOptions) -> anyhow::Result<()> {
    let broken = |e: zip::result::ZipError| bad(format!("zip: {e}"));
    let mut zip = zip::ZipArchive::new(File::open(archive)?).map_err(broken)?;
    if zip.len() > MAX_ENTRIES {
        return Err(bad(format!("archive has more than {MAX_ENTRIES} entries")));
    }
    let mut root = SingleRoot::default();
    if options.strip_single_root {
        for name in zip.file_names() {
            let name = name.map_err(broken)?;
            root.add(&name, name.ends_with('/'));
        }
    }
    let target = Target::new(to)?;
    let left = Rc::new(Cell::new(match options.max_bytes {
        0 => u64::MAX,
        max => max + 1,
    }));
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(broken)?;
        let name = file.name().map_err(broken)?.into_owned();
        let kind = file.unix_mode().unwrap_or(0) & libc::S_IFMT;
        if ![0, libc::S_IFREG, libc::S_IFDIR].contains(&kind) {
            if !options.reject_dangerous_entries {
                continue;
            }
            let kind = if kind == libc::S_IFLNK {
                "symlink"
            } else {
                "special file"
            };
            return Err(bad(format!(
                "archive contains {kind} {name:?} (unsupported)"
            )));
        }
        let directory = file.is_dir();
        let mut content = Limited {
            inner: file,
            left: left.clone(),
        };
        let added = target.add(root.strip(&name), directory, &mut content);
        if left.get() == 0 {
            return Err(too_big(options));
        }
        added?;
    }
    Ok(())
}

/// The directory that everything in an archive is in, as `tar czf out.tgz ./dir` makes it.
#[derive(Default)]
struct SingleRoot {
    name: Option<String>,
    /// There are several, or it is not a directory.
    none: bool,
}

impl SingleRoot {
    fn add(&mut self, entry: &str, directory: bool) {
        let entry = entry.strip_prefix("./").unwrap_or(entry);
        if entry.is_empty() || entry == "." {
            return;
        }
        let (first, inside) = entry
            .split_once('/')
            .map_or((entry, directory), |(first, _)| (first, true));
        let same = self.name.as_deref().is_none_or(|name| name == first);
        self.none |= !inside || !same || ["", ".", ".."].contains(&first);
        self.name.get_or_insert_with(|| first.to_owned());
    }

    fn strip<'a>(&self, entry: &'a str) -> &'a str {
        let entry = entry.strip_prefix("./").unwrap_or(entry);
        match &self.name {
            Some(root) if !self.none => match entry.strip_prefix(root.as_str()) {
                Some("") => "",
                Some(rest) => rest.strip_prefix('/').unwrap_or(entry),
                None => entry,
            },
            _ => entry,
        }
    }
}

/// The directory that files are put into.
struct Target {
    directory: PathBuf,
}

impl Target {
    fn new(directory: &Path) -> anyhow::Result<Self> {
        make_directories(directory).context("failed to create directory")?;
        // Links above the target are the business of the server
        let directory = directory
            .canonicalize()
            .context("failed to resolve destination directory")?;
        Ok(Self { directory })
    }

    fn add(&self, name: &str, directory: bool, content: &mut dyn Read) -> anyhow::Result<()> {
        let relative = safe_relative(name)?;
        let Some(file_name) = relative.file_name() else {
            return Ok(());
        };
        // Notes of macOS about the real file
        if file_name.as_bytes().starts_with(b"._") {
            return Ok(());
        }
        let parent = relative.parent().unwrap_or(Path::new(""));
        if directory {
            return self.make_directory(&relative);
        }
        self.make_directory(parent)?;
        let path = self.directory.join(&relative);
        // Never write through a link that is there already
        match path.symlink_metadata() {
            Ok(old) if old.is_dir() => {
                return Err(bad(format!(
                    "archive entry {name:?} is a file and a directory"
                )));
            }
            Ok(_) => std::fs::remove_file(&path).context("failed to replace file")?,
            Err(_) => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&path)
            .with_context(|| format!("failed to create file {name:?}"))?;
        copy(content, &mut file)
    }

    /// Makes a directory below the target, one level after the other, so that none of them is a link.
    fn make_directory(&self, relative: &Path) -> anyhow::Result<()> {
        let mut path = self.directory.clone();
        for part in relative {
            path.push(part);
            match path.symlink_metadata() {
                Ok(old) if old.is_dir() => {}
                Ok(_) => {
                    return Err(bad(format!(
                        "archive entry {:?} escapes destination",
                        relative.display()
                    )));
                }
                Err(_) => DirBuilder::new()
                    .mode(0o755)
                    .create(&path)
                    .context("failed to create directory")?,
            }
        }
        Ok(())
    }
}

/// Like `io::copy`, but tells a bad archive from a full disk.
fn copy(from: &mut dyn Read, to: &mut File) -> anyhow::Result<()> {
    let mut buffer = [0; 1 << 16];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => io::Write::write_all(to, &buffer[..n]).context("failed to write file")?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(bad(format!("malformed archive: {e}"))),
        }
    }
}

fn make_directories(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o755).create(path)
}

/// The path of an entry without `.` and `..`; empty for the target itself. An error when it leaves the target.
fn safe_relative(name: &str) -> anyhow::Result<PathBuf> {
    let mut path = PathBuf::new();
    for part in Path::new(OsStr::new(name)).components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            Component::ParentDir if path.pop() => {}
            _ => return Err(bad(format!("archive contains unsafe path {name:?}"))),
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use tempfile::TempDir;

    const STRICT: ExtractOptions = ExtractOptions {
        max_bytes: 1 << 20,
        strip_single_root: false,
        reject_dangerous_entries: true,
    };
    const LOOSE: ExtractOptions = ExtractOptions {
        max_bytes: 0,
        strip_single_root: false,
        reject_dangerous_entries: false,
    };

    /// Writes the name into the header as it is; the library itself refuses bad ones.
    fn entry(
        tar: &mut tar::Builder<Vec<u8>>,
        kind: EntryType,
        name: &str,
        link: &str,
        text: &[u8],
    ) {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.as_old_mut().linkname[..link.len()].copy_from_slice(link.as_bytes());
        header.set_entry_type(kind);
        header.set_mode(0o4777);
        header.set_size(text.len() as u64);
        header.set_cksum();
        tar.append(&header, text).unwrap();
    }

    fn tar(entries: &[(EntryType, &str, &str, &str)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for (kind, name, link, text) in entries {
            entry(&mut tar, *kind, name, link, text.as_bytes());
        }
        tar.into_inner().unwrap()
    }

    fn files(entries: &[(&str, &str)]) -> Vec<u8> {
        let entries: Vec<_> = entries
            .iter()
            .map(|(name, text)| (EntryType::Regular, *name, "", *text))
            .collect();
        tar(&entries)
    }

    fn gz(content: &[u8]) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(content).unwrap();
        gz.finish().unwrap()
    }

    struct Place(TempDir);

    impl Place {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn unpack(&self, tar: &[u8], options: ExtractOptions) -> Result<(), String> {
            self.unpack_as("a.tar", tar, options)
        }

        fn unpack_as(
            &self,
            name: &str,
            content: &[u8],
            options: ExtractOptions,
        ) -> Result<(), String> {
            let archive = self.0.path().join(name);
            std::fs::write(&archive, content).unwrap();
            let to = self.0.path().join("out");
            let result = if name == "a.tar" {
                extract_tar(&archive, &to, options)
            } else {
                extract_named(&archive, name, &to, options)
            };
            result.map_err(|e| {
                assert!(e.is::<BadArchive>(), "{e:#}");
                e.to_string()
            })
        }

        fn list(&self) -> Vec<String> {
            let root = self.0.path().join("out");
            crate::files::find_files(&root, &[""])
                .unwrap()
                .iter()
                .map(|f| f.strip_prefix(&root).unwrap().display().to_string())
                .collect()
        }

        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.path().join("out").join(name)).unwrap()
        }
    }

    #[test]
    fn unpacks_files_and_directories() {
        let p = Place::new();
        let archive = tar(&[
            (EntryType::Directory, "./", "", ""),
            (EntryType::Directory, "./empty/", "", ""),
            (EntryType::Regular, "old-style/", "", ""),
            (EntryType::Regular, "a/./b/../c.txt", "", "hello"),
            (EntryType::Regular, "a/._c.txt", "", "macOS"),
            (EntryType::Regular, "..x/y", "", "fine"),
        ]);
        p.unpack(&archive, STRICT).unwrap();
        assert_eq!(p.list(), ["..x/y", "a/c.txt"]);
        assert_eq!(p.read("a/c.txt"), "hello");
        let out = p.0.path().join("out");
        assert!(out.join("empty").is_dir() && out.join("old-style").is_dir());
        let mode = |f: &str| out.join(f).metadata().unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("a/c.txt") & !0o644, 0, "never executable or setuid");
        assert_eq!(mode("a") & !0o755, 0);
    }

    #[test]
    fn refuses_paths_out_of_the_target() {
        for name in ["/etc/x", "../x", "a/../../x", "..", "a/b/../../../x"] {
            let p = Place::new();
            let e = p.unpack(&files(&[(name, "x")]), LOOSE).unwrap_err();
            assert!(e.contains("unsafe path"), "{name}: {e}");
            assert!(p.list().is_empty() && !p.0.path().join("x").exists());
        }
    }

    #[test]
    fn links_and_devices_are_never_made() {
        for kind in [
            EntryType::Symlink,
            EntryType::Link,
            EntryType::Char,
            EntryType::Block,
            EntryType::Fifo,
        ] {
            let archive = tar(&[
                (kind, "x", "/etc/passwd", ""),
                (EntryType::Regular, "y", "", ""),
            ]);
            let e = Place::new().unpack(&archive, STRICT).unwrap_err();
            assert!(e.contains("dangerous entry type"), "{e}");
            let p = Place::new();
            p.unpack(&archive, LOOSE).unwrap();
            assert_eq!(p.list(), ["y"]);
        }
        // One link after the other, then a file through them; and a link that a file replaces
        let p = Place::new();
        let archive = tar(&[
            (EntryType::Symlink, "one", ".", ""),
            (EntryType::Symlink, "one/two", "..", ""),
            (EntryType::Regular, "one/two/x", "", "inside"),
            (EntryType::Symlink, "z", "../z", ""),
            (EntryType::Regular, "z", "", "inside"),
        ]);
        p.unpack(&archive, LOOSE).unwrap();
        assert_eq!(p.list(), ["one/two/x", "z"]);
        assert!(!p.0.path().join("x").exists() && !p.0.path().join("z").exists());
    }

    #[test]
    fn does_not_follow_links_that_are_there_already() {
        let p = Place::new();
        let out = p.0.path().join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::create_dir(p.0.path().join("other")).unwrap();
        std::fs::write(p.0.path().join("secret"), "old").unwrap();
        symlink("../secret", out.join("file")).unwrap();
        symlink("../other", out.join("dir")).unwrap();
        p.unpack(&files(&[("file", "new")]), LOOSE).unwrap();
        assert_eq!(p.read("file"), "new");
        assert_eq!(
            std::fs::read_to_string(p.0.path().join("secret")).unwrap(),
            "old"
        );
        for name in ["dir/x", "dir/a/x"] {
            assert!(p.unpack(&files(&[(name, "x")]), LOOSE).is_err());
        }
        assert_eq!(
            std::fs::read_dir(p.0.path().join("other")).unwrap().count(),
            0
        );
    }

    #[test]
    fn a_file_is_not_a_directory() {
        for entries in [[("a", ""), ("a/b", "")], [("a/b", ""), ("a", "")]] {
            assert!(Place::new().unpack(&files(&entries), STRICT).is_err());
        }
        let p = Place::new();
        p.unpack(&files(&[("a", "1"), ("a", "2")]), STRICT).unwrap();
        assert_eq!(p.read("a"), "2", "the last one counts");
    }

    #[test]
    fn stops_at_the_limit() {
        let limit = |max_bytes| ExtractOptions {
            max_bytes,
            ..STRICT
        };
        let big = "x".repeat(100_000);
        for archive in [
            files(&[("a", &big)]),
            files(&[("a", &big[..50_000]), ("b", &big[..50_000])]),
            // Also what is not unpacked
            tar(&[(EntryType::Symlink, "a", "b", &big)]),
        ] {
            let options = ExtractOptions {
                reject_dangerous_entries: false,
                ..limit(60_000)
            };
            for (name, content) in [("a.tar", archive.clone()), ("a.tgz", gz(&archive))] {
                let e = Place::new().unpack_as(name, &content, options).unwrap_err();
                assert_eq!(e, "archive exceeds 60000-byte decompressed limit");
            }
        }
        Place::new()
            .unpack(&files(&[("a", &big)]), limit(200_000))
            .unwrap();
    }

    #[test]
    fn refuses_a_gzip_bomb() {
        let mut bomb = GzEncoder::new(Vec::new(), Compression::fast());
        let mut header = tar::Header::new_gnu();
        header.set_path("zeros").unwrap();
        header.set_size(1 << 40);
        header.set_cksum();
        bomb.write_all(header.as_bytes()).unwrap();
        for _ in 0..64 {
            bomb.write_all(&vec![0; 1 << 20]).unwrap();
        }
        let p = Place::new();
        let e = p
            .unpack_as("a.tar.gz", &bomb.finish().unwrap(), STRICT)
            .unwrap_err();
        assert!(e.contains("decompressed limit"), "{e}");
        assert!(p.0.path().join("out/zeros").metadata().unwrap().len() <= 1 << 20);
    }

    #[test]
    fn refuses_huge_names_and_sparse_files() {
        // A long name is read into memory, whatever the limit for files is
        let name = vec![b'x'; 8 << 20];
        let mut long = tar::Builder::new(Vec::new());
        entry(
            &mut long,
            EntryType::GNULongName,
            "././@LongLink",
            "",
            &name,
        );
        entry(&mut long, EntryType::Regular, "a", "", b"");
        let e = Place::new()
            .unpack(&long.into_inner().unwrap(), LOOSE)
            .unwrap_err();
        assert!(e.contains("malformed tar"), "{e}");

        let long = format!("{}/{}", "d".repeat(200), "f".repeat(200));
        let mut good = tar::Builder::new(Vec::new());
        entry(
            &mut good,
            EntryType::GNULongName,
            "././@LongLink",
            "",
            long.as_bytes(),
        );
        entry(&mut good, EntryType::Regular, "a", "", b"");
        let p = Place::new();
        p.unpack(&good.into_inner().unwrap(), STRICT).unwrap();
        assert_eq!(p.list(), [long]);

        let mut header = tar::Header::new_gnu();
        header.set_path("holes").unwrap();
        header.set_entry_type(EntryType::GNUSparse);
        header.set_size(0);
        header.as_gnu_mut().unwrap().set_real_size(1 << 40);
        header.set_cksum();
        let mut sparse = tar::Builder::new(Vec::new());
        sparse.append(&header, io::empty()).unwrap();
        let e = Place::new()
            .unpack(&sparse.into_inner().unwrap(), LOOSE)
            .unwrap_err();
        assert!(e.contains("sparse"), "{e}");
        let mut pax = tar::Builder::new(Vec::new());
        pax.append_pax_extensions([("GNU.sparse.realsize", b"1099511627776".as_slice())])
            .unwrap();
        entry(&mut pax, EntryType::Regular, "holes", "", b"");
        let e = Place::new()
            .unpack(&pax.into_inner().unwrap(), LOOSE)
            .unwrap_err();
        assert!(e.contains("sparse"), "{e}");
    }

    #[test]
    fn a_name_that_the_disk_cannot_hold_is_an_error() {
        let mut long = tar::Builder::new(Vec::new());
        entry(
            &mut long,
            EntryType::GNULongName,
            "././@LongLink",
            "",
            &[b'x'; 5000],
        );
        entry(&mut long, EntryType::Regular, "a", "", b"");
        let p = Place::new();
        let archive = p.0.path().join("a.tar");
        std::fs::write(&archive, long.into_inner().unwrap()).unwrap();
        assert!(extract_tar(&archive, &p.0.path().join("out"), STRICT).is_err());
    }

    #[test]
    fn refuses_very_many_files() {
        let mut one = tar::Header::new_gnu();
        one.set_path("same").unwrap();
        one.set_entry_type(EntryType::Directory);
        one.set_size(0);
        one.set_cksum();
        let archive = gz(&one.as_bytes().repeat(MAX_ENTRIES + 1));
        let options = ExtractOptions {
            max_bytes: 1 << 30,
            ..STRICT
        };
        let e = Place::new()
            .unpack_as("a.tgz", &archive, options)
            .unwrap_err();
        assert!(e.contains("entries"), "{e}");
    }

    #[test]
    fn broken_archives() {
        assert!(
            Place::new()
                .unpack(&[7; 2000], STRICT)
                .unwrap_err()
                .contains("malformed")
        );
        let good = files(&[("a", &"x".repeat(2000))]);
        assert!(Place::new().unpack(&good[..1000], STRICT).is_err());
        let cut = gz(&good);
        assert!(
            Place::new()
                .unpack_as("a.tgz", &cut[..cut.len() / 2], STRICT)
                .is_err()
        );
        assert_eq!(
            Place::new().unpack_as("a.tgz", b"no", STRICT).unwrap_err(),
            "gzip: invalid header"
        );
        assert!(
            Place::new()
                .unpack_as("a.zip", b"no", STRICT)
                .unwrap_err()
                .starts_with("zip: ")
        );
        assert_eq!(
            Place::new().unpack_as("a.rar", b"no", STRICT).unwrap_err(),
            "unsupported archive type \".rar\" (expected .tar.gz, .tgz, or .zip)"
        );
    }

    #[test]
    fn leaves_out_the_single_root() {
        let strip = ExtractOptions {
            strip_single_root: true,
            ..STRICT
        };
        for (names, want) in [
            (vec!["./repo/a", "repo/b/c"], vec!["a", "b/c"]),
            (vec!["repo/a", "other"], vec!["other", "repo/a"]),
            (vec!["repo/a", "repo2/a"], vec!["repo/a", "repo2/a"]),
            // Not a directory: Go lost this file
            (vec!["blueprint.yml"], vec!["blueprint.yml"]),
        ] {
            let entries: Vec<_> = names.iter().map(|n| (*n, "x")).collect();
            let p = Place::new();
            p.unpack_as("a.tgz", &gz(&files(&entries)), strip).unwrap();
            assert_eq!(p.list(), want);

            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            for (name, text) in entries {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            let p = Place::new();
            p.unpack_as("A.ZIP", zip.finish().unwrap().get_ref(), strip)
                .unwrap();
            assert_eq!(p.list(), want);
        }
        let p = Place::new();
        assert!(
            p.unpack(&files(&[("../a", ""), ("../b", "")]), strip)
                .is_err()
        );
    }

    #[test]
    fn zips_have_the_same_rules() {
        let options = zip::write::SimpleFileOptions::default();
        let zip = |name: &str, text: &[u8]| {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            zip.start_file(name, options).unwrap();
            zip.write_all(text).unwrap();
            zip.finish().unwrap().into_inner()
        };
        let e = Place::new()
            .unpack_as("a.zip", &zip("../x", b""), STRICT)
            .unwrap_err();
        assert!(e.contains("unsafe path"), "{e}");
        let bomb = zip("a", &vec![0; 3 << 20]);
        let e = Place::new().unpack_as("a.zip", &bomb, STRICT).unwrap_err();
        assert!(e.contains("decompressed limit"), "{e}");

        let mut link = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        link.add_symlink("x", "/etc/passwd", options).unwrap();
        let link = link.finish().unwrap().into_inner();
        let e = Place::new().unpack_as("a.zip", &link, STRICT).unwrap_err();
        assert!(e.contains("symlink"), "{e}");
        let p = Place::new();
        p.unpack_as("a.zip", &link, LOOSE).unwrap();
        assert!(p.list().is_empty());
    }
}
