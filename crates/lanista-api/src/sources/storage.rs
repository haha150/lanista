//! The files of sources: a git checkout, or an unpacked archive.

use crate::ansible::run_command;
use crate::app::App;
use crate::archive::{self, ExtractOptions};
use anyhow::{Context, ensure};
use regex::Regex;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

/// The largest archive that people can send.
pub const MAX_ARCHIVE: u64 = 50 << 20;

/// For archives of people we do not know.
pub const EXTRACT: ExtractOptions = ExtractOptions {
    max_bytes: 10 * MAX_ARCHIVE,
    strip_single_root: true,
    reject_dangerous_entries: true,
};

/// Where the files of a source are, by the ID of its record.
pub fn checkout_dir(app: &App, source_record_id: &str) -> PathBuf {
    app.path("sources").join(source_record_id)
}

/// A relative path without `.`, double slashes, and `..` where possible.
pub fn clean(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if out.last().is_some_and(|p| *p != "..") => drop(out.pop()),
            part => out.push(part),
        }
    }
    if out.is_empty() {
        ".".into()
    } else {
        out.join("/")
    }
}

/// `path` below `root`, for a path that came from outside. `None` when it is not a plain relative path, or when a link
/// leads out of `root`, or when there is nothing. The root itself does not count.
pub fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let mut parts = path.components().peekable();
    parts.peek()?;
    if !parts.all(|p| matches!(p, Component::Normal(_))) {
        return None;
    }
    let full = root.join(path);
    let (real, root) = (full.canonicalize().ok()?, root.canonicalize().ok()?);
    (real != root && real.starts_with(root)).then_some(full)
}

/// An address that git can fetch over the network. Not a local path, and nothing that git takes for an option.
pub fn check_git_url(url: &str) -> anyhow::Result<()> {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:https?|ssh|git|git\+ssh|ssh\+git)://[^\s\-]|(?:[A-Za-z0-9_.][A-Za-z0-9_.\-]*@)?[A-Za-z0-9][A-Za-z0-9.\-]*:/?[^:/])[^\x00-\x20]*$")
            .expect("a pattern")
    });
    // `://` and `::` are other protocols, such as `file://` and `ext::`
    ensure!(
        URL.is_match(url),
        "{url:?} is not a git address: use https://…, ssh://… or git@host:path"
    );
    Ok(())
}

pub fn check_git_ref(name: &str) -> anyhow::Result<()> {
    let odd = |c: char| c.is_whitespace() || c.is_control() || ":+^~?*[\\".contains(c);
    ensure!(
        !name.starts_with('-') && !name.contains(odd),
        "{name:?} is not the name of a git branch, tag or commit"
    );
    Ok(())
}

/// git with the settings of the user of the service: keys and credentials of an operator work. It never asks
/// anything, and nothing in a repository can make it run a program.
fn git(app: &App, directory: Option<&Path>, more: &[(String, String)]) -> Command {
    const SETTINGS: &[(&str, &str)] = &[
        // The other service may own the files
        ("safe.directory", "*"),
        ("core.hooksPath", "/dev/null"),
        ("core.fsmonitor", "false"),
    ];
    let mut command = app.command("git");
    if let Some(directory) = directory {
        command.arg("-C").arg(directory);
    }
    // By the environment, because `-c` does not reach the programs that git starts itself
    let more = more.iter().map(|(key, value)| (&**key, &**value));
    let settings: Vec<(&str, &str)> = SETTINGS.iter().copied().chain(more).collect();
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (i, (key, value)) in settings.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{i}"), key);
        command.env(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
    command.env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    command
}

fn run_git(mut command: Command, arguments: &[&str]) -> anyhow::Result<()> {
    command.args(arguments);
    let (status, output) = run_command(command, None).context(
        "git is required for git sources but cannot be started; install git or upload an archive instead",
    )?;
    let what = arguments[0];
    ensure!(
        status.success(),
        "git {what} failed: {}: {status}",
        output.trim()
    );
    Ok(())
}

/// The output of a git command in a directory; `None` when it fails.
pub fn git_output(app: &App, directory: &Path, arguments: &[&str]) -> Option<String> {
    let output = git(app, Some(directory), &[])
        .args(arguments)
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_owned())
}

/// Clones a repository, or brings the clone to the newest state of `name`: a branch, tag or commit, empty for the
/// default branch. `settings` are more settings for git.
pub fn clone_or_update(
    app: &App,
    to: &Path,
    url: &str,
    name: &str,
    settings: &[(String, String)],
) -> anyhow::Result<()> {
    check_git_url(url)?;
    check_git_ref(name)?;
    let name = if name.is_empty() { "HEAD" } else { name };
    if !to.join(".git").exists() {
        fs::create_dir_all(to.parent().context("no parent directory")?)?;
        let target = to.to_str().context("the path is not UTF-8")?;
        let is_commit = name.len() >= 40 && name.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_commit {
            let mut arguments = vec!["clone", "--depth", "1", "--recurse-submodules"];
            if name != "HEAD" {
                arguments.extend(["--branch", name]);
            }
            arguments.extend(["--", url, target]);
            return run_git(git(app, None, settings), &arguments);
        }
        // `clone` does not take a commit
        let first = || {
            run_git(git(app, None, settings), &["init", "--quiet", "--", target])?;
            run_git(
                git(app, Some(to), settings),
                &["remote", "add", "--", "origin", url],
            )?;
            update(app, to, name, settings)
        };
        return first().inspect_err(|_| drop(fs::remove_dir_all(to)));
    }
    update(app, to, name, settings)
}

fn update(
    app: &App,
    directory: &Path,
    name: &str,
    settings: &[(String, String)],
) -> anyhow::Result<()> {
    for arguments in [
        ["fetch", "--depth", "1", "origin", name].as_slice(),
        // Not by name: a shallow clone knows no other branches than its first one
        &["checkout", "--force", "--detach", "FETCH_HEAD"],
        &["submodule", "sync", "--recursive"],
        &["submodule", "update", "--init", "--recursive"],
    ] {
        run_git(git(app, Some(directory), settings), arguments)?;
    }
    Ok(())
}

/// Removes what git keeps in a directory: its settings can name programs that git then runs.
fn remove_repositories(directory: &Path) -> anyhow::Result<()> {
    let mut entries = walkdir::WalkDir::new(directory).into_iter();
    while let Some(entry) = entries.next() {
        let entry = entry?;
        if entry.file_name() != ".git" {
            continue;
        }
        if entry.file_type().is_dir() {
            entries.skip_current_dir();
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Puts the content of an archive in the place of a source. When something is wrong with it, the old files stay.
pub fn replace_with_archive(to: &Path, archive: &Path, name: &str) -> anyhow::Result<()> {
    let beside = |ending: &str| {
        let mut path = to.as_os_str().to_owned();
        path.push(ending);
        PathBuf::from(path)
    };
    let (new, old) = (beside(".incoming"), beside(".old"));
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&old);
    let swap = || -> anyhow::Result<()> {
        archive::extract_named(archive, name, &new, EXTRACT)?;
        remove_repositories(&new)?;
        let had_one = to.exists();
        if had_one {
            fs::rename(to, &old)?;
        }
        fs::rename(&new, to).inspect_err(|_| {
            if had_one {
                let _ = fs::rename(&old, to);
            }
        })?;
        let _ = fs::remove_dir_all(&old);
        Ok(())
    };
    swap().inspect_err(|_| drop(fs::remove_dir_all(&new)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use std::os::unix::fs::symlink;

    #[test]
    fn uploads_have_no_repositories() {
        let t = tempfile::tempdir().unwrap();
        for file in [
            "a/.git/config",
            "a/b/.git/hooks/x",
            "a/b/task.yml",
            "c/.git",
            ".gitignore",
        ] {
            let file = t.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        remove_repositories(t.path()).unwrap();
        let left = |f: &str| t.path().join(f).exists();
        assert!(!left("a/.git") && !left("a/b/.git") && !left("c/.git"));
        assert!(left("a/b/task.yml") && left(".gitignore"));
    }

    #[test]
    fn paths() {
        for (path, want) in [
            ("a/./b//c", "a/b/c"),
            ("a/../b", "b"),
            ("../a", "../a"),
            ("a/..", "."),
            ("", "."),
        ] {
            assert_eq!(clean(path), want);
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/file"), "").unwrap();
        fs::write(dir.path().join("secret"), "").unwrap();
        symlink("../secret", root.join("out")).unwrap();
        symlink("sub/file", root.join("in")).unwrap();
        for (path, good) in [
            ("sub/file", true),
            ("in", true),
            ("out", false),
            ("", false),
            ("..", false),
            ("../root/sub", false),
            ("/etc/passwd", false),
            ("missing", false),
        ] {
            assert_eq!(inside(&root, Path::new(path)).is_some(), good, "{path}");
        }
    }

    #[test]
    fn git_addresses() {
        for url in [
            "https://github.com/a/b.git",
            "https://name@git.example.com:8443/a/b",
            "ssh://git@example.com/a/b",
            "git@example.com:a/b.git",
            "example.com:a/b.git",
        ] {
            assert!(check_git_url(url).is_ok(), "{url}");
        }
        for url in [
            "",
            "/srv/git/x",
            "../x",
            "file:///srv/git/x",
            "ext::sh -c id",
            "--upload-pack=id",
            "https://-x/y",
            "-x:y",
            "https://a b",
            "https://a\n",
        ] {
            assert!(check_git_url(url).is_err(), "{url}");
        }
        for name in [
            "",
            "main",
            "v1.0",
            "feature/x",
            "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3",
        ] {
            assert!(check_git_ref(name).is_ok(), "{name}");
        }
        for name in ["--upload-pack=id", "a:b", "a b", "+a", "a\n"] {
            assert!(check_git_ref(name).is_err(), "{name}");
        }
    }

    /// git, where `https://git.test/` is a directory.
    fn with_git(t: &TestApp) -> PathBuf {
        let repositories = t.path("repositories");
        fs::create_dir(&repositories).unwrap();
        let config = t.path("gitconfig");
        let text = format!(
            "[url \"{}/\"]\n insteadOf = https://git.test/\n[user]\n name = x\n email = x@example.com\n\
             [init]\n defaultBranch = main\n[protocol \"file\"]\n allow = always\n[uploadpack]\n allowAnySHA1InWant = true\n",
            repositories.display()
        );
        fs::write(&config, text).unwrap();
        let script = format!(
            "export GIT_CONFIG_GLOBAL={}\nexec /usr/bin/git \"$@\"",
            config.display()
        );
        t.program("git", &script);
        repositories
    }

    fn sh(t: &TestApp, directory: &Path, script: &str) -> String {
        let mut command = Command::new("sh");
        let path = format!("{}:/usr/bin:/bin", t.path("programs").display());
        command
            .args(["-ec", script])
            .current_dir(directory)
            .env("PATH", path);
        let (status, output) = run_command(command, None).unwrap();
        assert!(status.success(), "{output}");
        output
    }

    #[test]
    fn git_checkouts() {
        let t = testing::app("");
        let repositories = with_git(&t);
        let commit = "git add . && git commit -qm x";
        let first = sh(
            &t,
            &repositories,
            &format!(
                "git init -q sub && cd sub && echo sub > s && {commit} && cd .. && git init -q r && cd r && echo 1 > f && \
                 git submodule --quiet add https://git.test/sub sub && {commit} && git rev-parse HEAD && \
                 git checkout -q -b other && echo other > f && {commit} && git checkout -q main && echo 2 > f && {commit}"
            ),
        );
        let first = first.lines().last().unwrap().to_owned();
        let to = t.path("sources/x");
        let url = "https://git.test/r";
        let read = |name: &str| fs::read_to_string(to.join(name)).unwrap();
        clone_or_update(&t, &to, url, "", &[]).unwrap();
        assert_eq!((read("f"), read("sub/s")), ("2\n".into(), "sub\n".into()));
        // Changes on both sides: the new state wins
        fs::write(to.join("f"), "local").unwrap();
        sh(
            &t,
            &repositories.join("r"),
            &format!("echo 3 > f && {commit}"),
        );
        clone_or_update(&t, &to, url, "HEAD", &[]).unwrap();
        assert_eq!(read("f"), "3\n");
        clone_or_update(&t, &to, url, "other", &[]).unwrap();
        assert_eq!(read("f"), "other\n");
        clone_or_update(&t, &to, url, &first, &[]).unwrap();
        assert_eq!(read("f"), "1\n");
        let error = clone_or_update(&t, &to, url, "missing", &[]).unwrap_err();
        assert!(
            error.to_string().starts_with("git fetch failed: "),
            "{error}"
        );
        // From the beginning with a commit, and with one that does not exist
        let to = t.path("sources/y");
        clone_or_update(&t, &to, url, &first, &[]).unwrap();
        assert_eq!(fs::read_to_string(to.join("f")).unwrap(), "1\n");
        assert_eq!(fs::read_to_string(to.join("sub/s")).unwrap(), "sub\n");
        let to = t.path("sources/z");
        assert!(clone_or_update(&t, &to, url, &"0".repeat(40), &[]).is_err());
        assert!(!to.exists());
        assert!(clone_or_update(&t, &to, "/srv/x", "", &[]).is_err());
    }

    #[test]
    fn a_bad_archive_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (to, archive) = (dir.path().join("to"), dir.path().join("a.tgz"));
        let pack = |file: &str, content: &str| {
            let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
                fs::File::create(&archive).unwrap(),
                Default::default(),
            ));
            for name in [file, "root/other"] {
                let mut header = tar::Header::new_gnu();
                header.set_size(content.len() as u64);
                header.set_mode(0o644);
                tar.append_data(&mut header, name, content.as_bytes())
                    .unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
        };
        pack("root/f", "1");
        replace_with_archive(&to, &archive, "a.tgz").unwrap();
        pack("root/g", "2");
        replace_with_archive(&to, &archive, "a.tgz").unwrap();
        assert!(!to.join("f").exists() && to.join("g").exists());
        fs::write(&archive, "nothing").unwrap();
        assert!(replace_with_archive(&to, &archive, "a.tgz").is_err());
        assert!(to.join("g").exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
