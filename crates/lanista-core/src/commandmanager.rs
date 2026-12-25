//! Long commands of the server that a user can stop: the builds of templates.
//!
//! Only running commands are kept. The output goes to the log file of the command and nowhere else.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};

use anyhow::{Context as _, bail};
use nix::sys::signal::{Signal, killpg};
use nix::sys::wait::{Id, WaitPidFlag, waitid};
use nix::unistd::Pid;
use parking_lot::Mutex;

/// What the caller wants to know about a command later, such as the name of the template.
pub type Metadata = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct CommandInfo {
    pub pid: u32,
    pub metadata: Metadata,
}

/// All running commands, by the ID that the caller chose. One for the whole server.
#[derive(Default)]
pub struct CommandManager {
    running: Mutex<BTreeMap<String, Running>>,
}

struct Running {
    child: Child,
    info: CommandInfo,
}

impl CommandManager {
    /// Runs a command to its end, and appends what it prints to `log`. An error when it fails or is killed.
    pub fn run_and_wait(
        &self,
        id: &str,
        mut command: Command,
        log: &Path,
        metadata: Metadata,
    ) -> anyhow::Result<()> {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o644)
            .open(log)
            .with_context(|| format!("failed to open logfile {}", log.display()))?;
        // An own process group, so that everything the command starts can be stopped with it
        command
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .process_group(0);

        let pid = {
            let mut running = self.running.lock();
            if running.contains_key(id) {
                bail!("command with ID {id} is already running");
            }
            let child = command.spawn()?;
            let pid = child.id();
            let info = CommandInfo { pid, metadata };
            running.insert(id.to_owned(), Running { child, info });
            pid
        };

        // Leaves the ended process in the system's list. Its number is only given to another process after `wait`
        // below, which holds the lock, so `kill` can never hit a stranger.
        let ended = waitid(
            Id::Pid(Pid::from_raw(pid.cast_signed())),
            WaitPidFlag::WEXITED | WaitPidFlag::WNOWAIT,
        );
        let mut running = self.running.lock();
        let mut command = running.remove(id).context("the command got lost")?;
        ended.context("error waiting for the command")?;
        check(command.child.wait()?)
    }

    /// The running commands by their IDs.
    pub fn all(&self) -> BTreeMap<String, CommandInfo> {
        let running = self.running.lock();
        running
            .iter()
            .map(|(id, command)| (id.clone(), command.info.clone()))
            .collect()
    }

    /// Kills a command and what it started; `run_and_wait` then returns an error. Nothing happens when it has ended.
    ///
    /// The others get SIGTERM, because Ansible does not end on SIGINT, and before the command itself is gone.
    pub fn kill(&self, id: &str) -> anyhow::Result<()> {
        if let Some(command) = self.running.lock().get_mut(id) {
            let group = Pid::from_raw(command.info.pid.cast_signed());
            // An error means that there is nobody left to end
            let _ = killpg(group, Signal::SIGTERM);
            command.child.kill().context("failed to kill process")?;
        }
        Ok(())
    }
}

/// Users see this error, with the words it always had.
fn check(status: ExitStatus) -> anyhow::Result<()> {
    if status.success() {
        return Ok(());
    }
    match (status.code(), status.signal()) {
        (Some(code), _) => bail!("exit status {code}"),
        // Which of the two signals of `kill` was first is chance
        (_, Some(libc::SIGKILL | libc::SIGTERM)) => bail!("signal: killed"),
        _ => bail!("{status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::{Duration, Instant};

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/bash");
        command.args(["-c", script]);
        command
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn output_is_appended_to_the_log() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("build.log");
        std::fs::write(&log, "before\n").unwrap();
        let manager = CommandManager::default();
        let mut command = shell("echo out; echo err >&2; pwd; cat");
        command.current_dir(directory.path());
        manager
            .run_and_wait("a", command, &log, Metadata::new())
            .unwrap();
        let want = format!("before\nout\nerr\n{}\n", directory.path().display());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), want);
        assert!(manager.all().is_empty());
    }

    #[test]
    fn errors() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("log");
        let manager = CommandManager::default();
        let run = |command, log: &Path| {
            let result = manager.run_and_wait("a", command, log, Metadata::new());
            result.unwrap_err().to_string()
        };
        assert_eq!(run(shell("exit 3"), &log), "exit status 3");
        assert!(run(shell("true"), directory.path()).starts_with("failed to open logfile"));
        run(Command::new("/does/not/exist"), &log);
        assert!(manager.all().is_empty());
        manager.kill("a").unwrap();
    }

    #[test]
    fn kill_ends_the_command_and_its_children() {
        let directory = tempfile::tempdir().unwrap();
        let (log, child) = (directory.path().join("log"), directory.path().join("pid"));
        let manager = CommandManager::default();
        let metadata = Metadata::from([("template_name".into(), "debian".into())]);
        // The child is one of a child, which has ended: only the group still knows it
        let script = format!(
            "(sleep 60 & echo $! >{0}.new; mv {0}.new {0}); sleep 60; true",
            child.display()
        );
        thread::scope(|scope| {
            let build =
                scope.spawn(|| manager.run_and_wait("a", shell(&script), &log, metadata.clone()));
            wait_until("the child starts", || child.exists());
            assert_eq!(manager.all()["a"].metadata, metadata);
            let twice = manager.run_and_wait("a", shell("true"), &log, Metadata::new());
            assert!(twice.unwrap_err().to_string().contains("already running"));

            manager.kill("a").unwrap();
            let error = build.join().unwrap().unwrap_err();
            assert_eq!(error.to_string(), "signal: killed");
        });
        assert!(manager.all().is_empty());
        let child = std::fs::read_to_string(&child).unwrap();
        // It may stay as a zombie for a moment
        let stat = format!("/proc/{}/stat", child.trim());
        wait_until("the child ends", || {
            std::fs::read_to_string(&stat).map_or(true, |stat| stat.contains(") Z "))
        });
    }
}
