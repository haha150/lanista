//! Starting other programs.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::logging::log;

/// What [`run`] returns for a command without output.
pub const NO_OUTPUT: &str = "Command processed (no output).";

/// A command that also finds programs when it is started by something with a short `PATH`, such as cron.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    let path = std::env::var("PATH").unwrap_or_default();
    command.env(
        "PATH",
        format!("{path}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"),
    );
    command.envs(lanista_core::web_proxy::environment());
    command
}

/// Runs a script in bash, or sh when there is no bash. Its output and errors come back together, in order.
fn shell(script: &str) -> io::Result<(ExitStatus, String)> {
    let shell = ["/bin/bash", "/bin/sh"]
        .into_iter()
        .find(|shell| Path::new(shell).exists())
        .ok_or_else(|| io::Error::other("could not find /bin/bash or /bin/sh"))?;
    let (mut output, writer) = io::pipe()?;
    let mut command = command(shell);
    command
        .stdin(Stdio::piped())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut child = command.spawn()?;
    drop(command); // it holds the other end of the pipe, which would never close
    if let Some(mut stdin) = child.stdin.take() {
        // A script that ends early does not read everything
        let _ = stdin.write_all(script.as_bytes());
    }
    let mut text = Vec::new();
    output.read_to_end(&mut text)?;
    Ok((child.wait()?, String::from_utf8_lossy(&text).into_owned()))
}

/// Runs a script and returns its output, whether it worked or not.
pub fn run(script: &str) -> String {
    match shell(script) {
        Ok((_, output)) if output.is_empty() => NO_OUTPUT.to_owned(),
        Ok((_, output)) => output,
        Err(err) => err.to_string(),
    }
}

/// Runs a script that has to work.
pub fn must_run(script: &str) -> Result<String> {
    let (status, output) = shell(script).with_context(|| format!("Fail error running {script}"))?;
    if !status.success() {
        // The Go version did not show this, which made failed updates hard to understand
        if !output.trim().is_empty() {
            log!("{}", output.trim_end());
        }
        bail!("Fail error running {script}: {status}");
    }
    Ok(output)
}

/// Runs a script and returns its output when it worked.
pub fn output_of(script: &str) -> Result<String> {
    let (status, output) = shell(script)?;
    if !status.success() {
        bail!("Error running command: {status}");
    }
    Ok(output)
}

/// Runs a program and returns what it writes to standard output.
pub fn stdout_of(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(Stdio::null())
        .output()
        .with_context(|| name.clone())?;
    if !output.status.success() {
        bail!(
            "{name}: {} (stderr: {})",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Runs a program that has to work, for its effect.
pub fn check(command: &mut Command) -> Result<()> {
    let output = command.stdin(Stdio::null()).output()?;
    if !output.status.success() {
        let text = [output.stdout, output.stderr].concat();
        bail!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&text).trim()
        );
    }
    Ok(())
}

/// [`stdout_of`] for a program that may hang: it is stopped after the time limit.
pub fn stdout_within(limit: Duration, program: &str, args: &[&str]) -> Result<String> {
    // `timeout` also stops the programs that the program started, which would keep the pipe open
    let seconds = limit.as_secs_f64().to_string();
    stdout_of(
        command("timeout")
            .args(["-k", "1", &seconds, program])
            .args(args),
    )
    .context(program.to_owned())
}

/// Whether a program with this name can be started.
pub fn is_installed(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .any(|file| {
            file.metadata()
                .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        })
}

/// Whether a template is being built or a range is being deployed. Lanista is the only one that uses these programs on
/// a dedicated server.
pub fn is_building() -> bool {
    command("pgrep")
        .arg("ansible|packer")
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts() {
        assert_eq!(run("echo a; echo b >&2; echo c; exit 3"), "a\nb\nc\n");
        assert_eq!(run("true"), NO_OUTPUT);
        assert_eq!(must_run("printf x").unwrap(), "x");
        assert!(
            must_run("exit 3")
                .unwrap_err()
                .to_string()
                .starts_with("Fail error running exit 3")
        );
        assert_eq!(output_of("echo 5 | tr 5 6").unwrap(), "6\n");
        assert!(output_of("exit 1").is_err());
        assert_eq!(
            run(&format!("exit 0\n{}", "# not read\n".repeat(50_000))),
            NO_OUTPUT
        );
    }

    #[test]
    fn programs() {
        assert_eq!(
            stdout_of(command("sh").args(["-c", "echo out; echo err >&2"])).unwrap(),
            "out\n"
        );
        let err = stdout_of(command("sh").args(["-c", "echo why >&2; exit 2"]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("why"), "{err}");
        assert!(stdout_of(&mut command("no-such-program")).is_err());
        assert!(is_installed("sh") && !is_installed("no-such-program"));
        let start = std::time::Instant::now();
        assert!(
            stdout_within(Duration::from_millis(200), "sh", &["-c", "sleep 20 | cat"]).is_err()
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
