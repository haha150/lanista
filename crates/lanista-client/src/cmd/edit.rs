use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use anyhow::{Context, Result, bail};

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::ResultMessage;
use crate::rest::Upload;
use crate::root::Ctx;
use crate::utils::{decode, os_error, print_result, read_file, read_word, write_private_file};
use crate::{editor, outln};

pub fn register(root: &mut Command) {
    let edit = Command::new("edit", "Edit the range configuration in an editor")
        .long("Edit the range configuration either in a built-in editor or an external editor specified by --editor")
        .args(Args::None)
        .flags([
            Flag::str("editor", "external editor to use (e.g., vim, nano, code)").short('e'),
            Flag::str("temp-file-path", "temporary file path for external editor")
                .short('t')
                .default(default_file()),
            Flag::str(
                "file",
                "path to a file to read in for editing (default: get config from server)",
            )
            .short('f'),
            Flag::bool(
                "force",
                "force the configuration to be updated, even with testing enabled",
            ),
        ])
        .run(run);
    root.at(&["range", "config"]).add(edit);
}

fn default_file() -> &'static str {
    if !cfg!(windows) {
        return "/tmp/lanista-config.yml";
    }
    let dir = std::env::temp_dir().join("lanista-config.yml");
    dir.to_string_lossy().into_owned().leak() // once in every run
}

fn run(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let old = match m.str("file") {
        "" => config_in(&ctx.get("/range/config")?)?,
        path => String::from_utf8_lossy(&read_file(path)?).into_owned(),
    };
    let file = m.str("temp-file-path");
    let Some(new) = edit(&old, m.str("editor"), file.as_ref())? else {
        return Ok(());
    };
    let answer = ctx.save_config(&new, m.bool("force"));
    if let Err(e) = &answer
        && !ctx.json
    {
        let command: Vec<_> = std::env::args_os()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        bail!(
            "{e:#}\nLoad your edits with:\n{} --file {file}",
            command.join(" ")
        );
    }
    print_result(&answer?)
}

impl Ctx {
    /// Saves the config of the range. The server checks it.
    pub fn save_config(&mut self, config: &str, force: bool) -> Result<Vec<u8>> {
        let file = Upload {
            field: "file",
            name: "file",
            data: config.as_bytes(),
        };
        let force = if force { "true" } else { "false" };
        let path = self.path("/range/config");
        let answer = self
            .client()?
            .upload("PUT", &path, &file, &[("force", force)]);
        self.finish(answer)
    }
}

/// The config in an answer of the server.
pub fn config_in(body: &[u8]) -> Result<String> {
    Ok(decode::<ResultMessage>(body)?.result)
}

/// Lets the user change a config: with this editor, the one in LANISTA_EDITOR, or the built-in one. The file has the
/// result afterwards, in case it can't be saved. None: the user quit without saving.
pub fn edit(config: &str, editor: &str, file: &Path) -> Result<Option<String>> {
    let editor = match editor {
        "" => std::env::var("LANISTA_EDITOR").unwrap_or_default(),
        editor => editor.to_owned(),
    };
    if editor.is_empty() {
        let new = editor::run(config)?;
        if let Some(new) = &new {
            write_private_file(file, new.as_bytes())?;
        }
        return Ok(new);
    }
    write_private_file(file, config.as_bytes()).context("failed to write temp file")?;
    match Process::new(program(&editor)).arg(file).status() {
        Ok(status) if status.success() => {}
        Ok(status) => bail!(
            "editor process failed: {}",
            status.to_string().replace("status:", "status")
        ),
        Err(e) => bail!("editor process failed: {editor}: {}", os_error(&e)),
    }
    if forks(&editor) {
        outln!("Forking editor detected - Press Enter when you have finished editing the file.");
        read_word();
    }
    let new = read_file(file).context("failed to read temp file")?;
    Ok(Some(String::from_utf8_lossy(&new).into_owned()))
}

/// These return at once, while the file is still open in their window.
fn forks(editor: &str) -> bool {
    let name = Path::new(editor).file_stem().unwrap_or_default();
    name.eq_ignore_ascii_case("code") || name.eq_ignore_ascii_case("cursor")
}

/// Windows itself finds only .exe files by their name, but `code` is code.cmd.
fn program(editor: &str) -> PathBuf {
    let get = |name| std::env::var_os(name).unwrap_or_default();
    let found = cfg!(windows).then(|| {
        let endings = get("PATHEXT").to_string_lossy().into_owned();
        find_program(editor, &get("PATH"), &endings)
    });
    found.flatten().unwrap_or_else(|| editor.into())
}

fn find_program(editor: &str, path: &OsStr, endings: &str) -> Option<PathBuf> {
    let endings = if endings.is_empty() {
        ".com;.exe;.bat;.cmd"
    } else {
        endings
    };
    let has_ending = Path::new(editor).extension().is_some();
    // An editor with a directory is not searched for
    let directories: Vec<PathBuf> = if Path::new(editor).components().count() > 1 {
        vec![PathBuf::new()]
    } else {
        std::env::split_paths(path).collect()
    };
    directories.iter().find_map(|directory| {
        has_ending
            .then_some("")
            .into_iter()
            .chain(endings.split(';').filter(|ending| !ending.is_empty()))
            .map(|ending| directory.join(format!("{editor}{ending}")))
            .find(|file| file.is_file())
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn editors_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        for name in ["code", "code.cmd", "vim.exe"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let path = std::env::join_paths([&empty, dir.path()]).unwrap();
        let find = |editor: &str| find_program(editor, &path, ".EXE;.exe;.cmd");
        assert_eq!(find("code"), Some(dir.path().join("code.cmd")));
        assert_eq!(find("code.cmd"), Some(dir.path().join("code.cmd")));
        assert_eq!(find("vim"), Some(dir.path().join("vim.exe")));
        assert_eq!(find("none"), None);
        let full = dir.path().join("code");
        assert_eq!(
            find(full.to_str().unwrap()),
            Some(dir.path().join("code.cmd"))
        );
        assert!(forks("code") && forks("Code.cmd") && forks("/usr/bin/cursor"));
        assert!(!forks("vim") && !forks("vscode"));
    }

    #[test]
    fn external_editors() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("editor");
        let write = |content: &str| {
            std::fs::write(&script, content).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(&script, mode).unwrap();
        };
        let file = dir.path().join("config.yml");
        let run = || edit("a: 1\r\n", script.to_str().unwrap(), &file);
        assert!(
            run()
                .unwrap_err()
                .to_string()
                .ends_with("editor: no such file or directory")
        );
        write("#!/bin/sh\necho 'b: 2' >> \"$1\"\n");
        assert_eq!(run().unwrap().as_deref(), Some("a: 1\r\nb: 2\n"));
        write("#!/bin/sh\nexit 3\n");
        assert_eq!(
            run().unwrap_err().to_string(),
            "editor process failed: exit status 3"
        );
    }
}
