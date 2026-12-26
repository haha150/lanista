//! The installation, in up to three steps with a reboot after the first two. Files in /opt/lanista/install say how far it is.

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;
use std::thread;

use anyhow::{Context, Result, bail};
use lanista_core::Config;

use crate::logging::log;
use crate::process::command;
use crate::{INSTALL_PATH, config, dependency_updates, file, form, update};

/// Prepares the next step. False when everything is installed already.
pub fn next_step(
    dir: &Path,
    existing_proxmox: bool,
    interactive: bool,
    in_cluster: bool,
) -> Result<bool> {
    let root = Path::new(INSTALL_PATH);
    if dir != root {
        if file::is_file(&root.join("lanista-server")) {
            log!("Please run the installed copy of lanista-server in {INSTALL_PATH}");
            let _ = fs::remove_file(dir.join("lanista-server"));
            let _ = fs::remove_file(dir.join("config.yml"));
            bail!("This binary will now delete itself. It has been copied to {INSTALL_PATH}");
        }
        first_run(dir, root)?;
    }

    let done = |step: u8| file::is_file(&root.join(format!("install/.stage-{step}-complete")));
    if done(3) {
        log!("Lanista install complete!");
        return Ok(false);
    } else if done(2) {
        log!("Step 2 complete, running step 3. There will be no reboot after this step.");
    } else if done(1) {
        log!("Step 1 complete, running step 2. The machine will reboot at the end of this step.");
    } else {
        if interactive {
            form::ask_everything(root, existing_proxmox, in_cluster)?;
        }
        config::complete(&root.join("config.yml"), in_cluster)?;
        if !existing_proxmox {
            // So the next steps know that Proxmox came with Lanista
            file::write(&root.join("install/.installed-on-debian"), "", 0o644)?;
        }
    }
    Ok(true)
}

/// Copies this program and its files to the install folder.
fn first_run(dir: &Path, root: &Path) -> Result<()> {
    file::make_dir(root, 0o755)?;
    update::replace_files(root, &Config::default())?;
    file::make_dir(&root.join("install"), 0o700)?;
    update::install_this_program(root)?;
    // It was generated, or somebody put it there
    let config = dir.join("config.yml");
    if file::is_file(&config) {
        file::replace(&config, &root.join("config.yml"), 0o600)?;
    }
    Ok(())
}

/// Runs the Ansible playbook of the next step.
pub fn run_playbook(existing_proxmox: bool) -> Result<()> {
    let root = Path::new(INSTALL_PATH);
    // In a console the playbook can restart the service that shows it
    let extra_vars = format!("{{\"in_tty\":{}}}", dependency_updates::in_console());
    log!("Running Lanista install playbook");
    let log_path = root.join("install/install.log");
    let playbook = if existing_proxmox {
        "existing-proxmox.yml"
    } else {
        "main.yml"
    };
    let mut ansible = command("ansible-playbook");
    ansible
        .args(["--extra-vars", &extra_vars])
        .args(["--extra-vars", &format!("@{INSTALL_PATH}/config.yml")])
        .args(["--inventory", "127.0.0.1,", "--connection", "local"])
        .arg(root.join("ansible/proxmox-install").join(playbook));
    if let Err(err) = run_logged(&mut ansible, &log_path) {
        log!("Lanista install failed while running the Ansible playbook: {err:#}");
        log!("See full playbook output in {}", log_path.display());
        bail!(
            "The most common cause of this error is a time sync issue. Please check your time settings and try again."
        );
    }
    Ok(())
}

/// Runs a program and also writes its output to a file.
fn run_logged(command: &mut std::process::Command, log_path: &Path) -> Result<()> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(log_path)
        .with_context(|| log_path.display().to_string())?;
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| command.get_program().to_string_lossy().into_owned())?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    thread::scope(|scope| {
        scope.spawn(|| stdout.map(|from| copy_lines(from, &log, io::stdout())));
        scope.spawn(|| stderr.map(|from| copy_lines(from, &log, io::stderr())));
    });
    let status = child.wait()?;
    if !status.success() {
        let what = match status.code() {
            Some(1) => "general error",
            Some(2) => "one or more host failed",
            Some(3) => "one or more host unreachable",
            Some(4) => "parser error",
            Some(5) => "bad or incomplete options",
            Some(99) => "user interrupted execution",
            _ => "unexpected error",
        };
        bail!("ansible-playbook error: {what} ({status})");
    }
    Ok(())
}

/// Whole lines, so those of two pipes do not mix. The terminal may be gone; the program must go on.
fn copy_lines(from: impl Read, mut log: &fs::File, mut terminal: impl Write) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        let _ = terminal.write_all(&line).and_then(|()| terminal.flush());
        let _ = log.write_all(&line);
        line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logged_program() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("install.log");
        run_logged(command("sh").args(["-c", "echo one; printf two"]), &path).unwrap();
        run_logged(command("sh").args(["-c", "echo three >&2"]), &path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwothree\n");
        let err = run_logged(command("sh").args(["-c", "exit 2"]), &path)
            .unwrap_err()
            .to_string();
        assert!(err.contains("one or more host failed"), "{err}");
        assert!(run_logged(&mut command("no-such-program"), &path).is_err());
    }
}
