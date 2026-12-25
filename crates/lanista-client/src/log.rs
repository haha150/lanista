//! Messages of the command-line tool, on stderr: a level, and with --verbose also the time and the source line.

use std::borrow::Cow;
use std::io::{IsTerminal, Write};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use regex::Regex;

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub const RED: &str = "\x1b[31m";
pub const GREEN: &str = "\x1b[32m";
pub const ORANGE: &str = "\x1b[33m";
pub const PURPLE: &str = "\x1b[35m";

pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
}

pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

fn line(level: &str, color: Option<&str>, place: Option<&str>, message: &str) -> String {
    let level = format!("{:<8}", format!("[{level}]"));
    let mut out = match color {
        Some(color) => format!("{color}{level}\x1b[0m"),
        None => level,
    };
    if let Some(place) = place {
        let now = chrono::Local::now().format("%Y/%m/%d %H:%M:%S");
        out += &format!("{now} {place} ");
    }
    out + message.strip_suffix('\n').unwrap_or(message) + "\n"
}

pub fn write(level: &str, color: &str, file: &str, line_number: u32, message: &str) {
    let color = std::io::stderr().is_terminal().then_some(color);
    let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let place = verbose().then(|| format!("{file}:{line_number}"));
    stderr(&line(level, color, place.as_deref(), message));
}

pub fn stderr(text: &str) {
    let mut err = std::io::stderr();
    let text = if err.is_terminal() {
        harmless(text)
    } else {
        text.into()
    };
    let _ = err.write_all(text.as_bytes());
}

/// Text for a terminal. Much of it comes from the server and from VMs, so only colors and line breaks stay of what
/// controls a terminal: anything else could move the cursor, change the clipboard or hide what was printed.
fn harmless(text: &str) -> Cow<'_, str> {
    static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x) ( \x1b\[[0-9;:]*m | \r\n | [\n\t] )       # stays
            | \x1b\[[0-9;:?<=>]*[\x20-/]*[@-~]              # other sequences
            | \x1b[\]PX^_][^\x07\x1b]*(?:\x07|\x1b\\)?     # those with a text
            | \p{Cc}",
        )
        .expect("fixed pattern")
    });
    CONTROL.replace_all(text, "$1")
}

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => { $crate::log::write("INFO", $crate::log::GREEN, file!(), line!(), &format!($($arg)*)) };
}
#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => { $crate::log::write("WARN", $crate::log::ORANGE, file!(), line!(), &format!($($arg)*)) };
}
#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => { $crate::log::write("ERROR", $crate::log::RED, file!(), line!(), &format!($($arg)*)) };
}
/// Only with --verbose.
#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {
        if $crate::log::verbose() {
            $crate::log::write("DEBUG", $crate::log::PURPLE, file!(), line!(), &format!($($arg)*))
        }
    };
}

/// Like `print!`, for all output of commands. `print!` would panic when the reader is gone (`lanista range logs | head`).
#[macro_export]
macro_rules! out {
    ($($arg:tt)*) => { $crate::log::stdout(format!($($arg)*).as_bytes()) };
}
/// Like `println!`; see [`out!`].
#[macro_export]
macro_rules! outln {
    () => { $crate::log::stdout(b"\n") };
    ($($arg:tt)*) => { $crate::log::stdout((format!($($arg)*) + "\n").as_bytes()) };
}

/// How far something is, and questions: on stderr as it is, so that the output of the command stays clean.
#[macro_export]
macro_rules! progress {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = std::io::stderr().write_all(format!($($arg)*).as_bytes());
    }};
}

/// A file or another program gets the bytes unchanged, a terminal only what is harmless.
pub fn stdout(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    let text;
    let bytes = if out.is_terminal() {
        text = harmless(&String::from_utf8_lossy(bytes)).into_owned();
        text.as_bytes()
    } else {
        bytes
    };
    if let Err(e) = out.write_all(bytes).and_then(|()| out.flush())
        && e.kind() == std::io::ErrorKind::BrokenPipe
    {
        std::process::exit(141); // what a shell reports for a program that SIGPIPE ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_get_only_colors_and_line_breaks() {
        for (text, want) in [
            (
                "\x1b[31;1mred\x1b[0m\ta\r\nb\n é ✅",
                "\x1b[31;1mred\x1b[0m\ta\r\nb\n é ✅",
            ),
            ("a\x1b[2J\x1b[1;1H\x1b[?25lb", "ab"),
            ("a\x1b]52;c;eA==\x07b\x1b]0;title\x1b\\c", "abc"),
            ("a\rb\x08c\x07\u{9b}2Jd\x1b", "abc2Jd"),
            ("a\x1bPq\x1b\\b\x1b[38;5;1", "ab[38;5;1"),
        ] {
            assert_eq!(harmless(text), want, "{text:?}");
        }
    }

    #[test]
    fn lines() {
        assert_eq!(line("INFO", None, None, "a 1"), "[INFO]  a 1\n");
        assert_eq!(line("WARN", None, None, "5%\n"), "[WARN]  5%\n");
        assert_eq!(
            line("FATAL", Some(RED), None, "end"),
            "\x1b[31m[FATAL] \x1b[0mend\n"
        );
        let verbose = line("DEBUG", None, Some("x.rs:7"), "x");
        let re =
            regex::Regex::new(r"^\[DEBUG\] \d{4}/\d\d/\d\d \d\d:\d\d:\d\d x\.rs:7 x\n$").unwrap();
        assert!(re.is_match(&verbose), "{verbose}");
        let shown = std::cell::Cell::new(false);
        crate::debug!("{:?}", shown.set(true));
        assert!(!shown.get(), "without --verbose");
    }
}
