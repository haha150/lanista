//! Runs short programs of the system.

use std::process::{Command, ExitStatus, Output};

/// A program that did not start, or ended with an error.
#[derive(Debug)]
pub struct Failed {
    /// `None` when it did not start or was killed.
    pub code: Option<i32>,
    /// `exit status 1`
    reason: String,
    /// What it printed, on both channels.
    pub output: String,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for Failed {}

/// Runs a program to its end and returns what it printed on the standard output.
pub fn run(command: &mut Command) -> Result<String, Failed> {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().map_err(|e| Failed {
        code: None,
        reason: format!("{}: {e}", command.get_program().to_string_lossy()),
        output: String::new(),
    })?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    check(status).map_err(|e| Failed {
        output: text(&stdout) + &text(&stderr),
        ..e
    })?;
    Ok(text(&stdout))
}

pub fn check(status: ExitStatus) -> Result<(), Failed> {
    if status.success() {
        return Ok(());
    }
    Err(Failed {
        code: status.code(),
        reason: status
            .code()
            .map_or(status.to_string(), |c| format!("exit status {c}")),
        output: String::new(),
    })
}
