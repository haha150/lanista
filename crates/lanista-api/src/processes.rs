//! Processes that the server starts and stops.

use crate::app::App;
use anyhow::{Context, bail, ensure};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Runs a shell command and writes its output to a file.
pub fn run(app: &App, command: &str, directory: &Path, log: &Path) -> anyhow::Result<()> {
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o660)
        .open(log)
        .with_context(|| format!("error opening file {}", log.display()))?;
    let mut note = |text: &str| {
        let now = chrono::Local::now().format("%Y/%m/%d %H:%M:%S");
        writeln!(log, "{now} {}", text.trim_end_matches('\n'))
    };
    note(command)?;
    let shell = if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else {
        "/bin/sh"
    };
    // As input, not as an argument: the process list does not show it
    let (reader, writer) = std::io::pipe()?;
    let mut shell = app.command(shell);
    shell
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut child = shell.spawn()?;
    drop(shell); // closes our end of the pipe
    if let Some(mut stdin) = child.stdin.take() {
        // An error means that the shell ended early; its status says why
        let _ = stdin.write_all(command.as_bytes());
    }
    let output = std::io::read_to_string(reader).unwrap_or_default();
    note(if output.is_empty() {
        "Command processed (no output)."
    } else {
        &output
    })?;
    let status = child.wait()?;
    if !status.success() {
        note(&status.to_string())?;
        bail!("{status}");
    }
    Ok(())
}

/// The processes that work on a range: all that have `LANISTA_RANGE_ID` with its ID in their environment. `ansible`
/// sets it, and children inherit it, so this finds Ansible, its workers and their modules, also those whose parent is
/// gone. Processes of other users cannot be read and are left out.
pub fn of_range(_app: &App, range_id: &str) -> anyhow::Result<Vec<i32>> {
    let own = std::process::id().cast_signed();
    let wanted = format!("LANISTA_RANGE_ID={range_id}");
    let ids = std::fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| *pid != own);
    Ok(ids
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|e| e.split(|b| *b == 0).any(|v| v == wanted.as_bytes()))
        })
        .collect())
}

/// Ends the processes of a range: friendly first, by force after `grace`. An error when some are still there
/// `kill_wait` later. Looks again each time, so that processes that start in the meantime end too.
pub fn terminate_range(
    app: &App,
    range_id: &str,
    grace: Duration,
    kill_wait: Duration,
) -> anyhow::Result<()> {
    let start = Instant::now();
    loop {
        let pids = of_range(app, range_id)?;
        if pids.is_empty() {
            return Ok(());
        }
        let waited = start.elapsed();
        ensure!(
            waited <= grace + kill_wait,
            "ansible processes for range {range_id} still running after SIGKILL: {pids:?}"
        );
        let signal = if waited > grace {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        };
        for pid in pids {
            // An error means that it has just ended
            let _ = kill(Pid::from_raw(pid), signal);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use std::process::Command;

    /// An aborted range must not leave processes behind, even ones that ignore SIGTERM and whose parent is gone, and
    /// must not touch those of a range whose ID only starts the same.
    #[test]
    fn terminates_only_the_range() {
        let t = testing::app("");
        let id = format!("ABORT{}", std::process::id());
        let spawn = Command::new("sh")
            .args(["-c", r#"trap "" TERM; sleep 60 >/dev/null 2>&1 & echo $!"#])
            .env("LANISTA_RANGE_ID", &id)
            .output()
            .unwrap();
        let orphan: i32 = String::from_utf8(spawn.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut other = Command::new("sleep")
            .arg("60")
            .env("LANISTA_RANGE_ID", format!("{id}X"))
            .spawn()
            .unwrap();
        assert_eq!(of_range(&t, &id).unwrap(), [orphan]);
        let (grace, wait) = (Duration::from_millis(200), Duration::from_secs(2));
        terminate_range(&t, &id, grace, wait).unwrap();
        assert_eq!(
            of_range(&t, &format!("{id}X")).unwrap(),
            [other.id().cast_signed()]
        );
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn runs_and_logs() {
        let t = testing::app("");
        t.program("bash", "exec /bin/sh");
        let log = t.path("log");
        run(&t, "pwd; echo problem >&2", Path::new("/tmp"), &log).unwrap();
        run(&t, "exit 3", Path::new("/tmp"), &log).unwrap_err();
        let text = std::fs::read_to_string(log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].ends_with(" pwd; echo problem >&2"), "{text}");
        assert!(
            lines[1].ends_with(" /tmp") && lines[2] == "problem",
            "{text}"
        );
        assert!(text.contains(" Command processed (no output).\n"));
        assert!(text.contains("exit status: 3"));
    }
}
