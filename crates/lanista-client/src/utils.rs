//! Helpers that several commands use.

use std::fmt::Display;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use crate::ansible_log::{Handled, is_failure};
use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, FixedOffset, Local, TimeZone};
use regex::Regex;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::cli::Matches;
use crate::models::{LogDetail, LogEntry, ResultMessage};
use crate::rest::Rejected;
use crate::root::Ctx;
use crate::table::Table;
use crate::{error, info, out, outln, warn};

/// Reads an answer of the server. Fields that are missing or null get their default, as in Go.
pub fn decode<T: DeserializeOwned + Default>(body: &[u8]) -> Result<T> {
    fn without_nulls(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                fields.retain(|_, field| !field.is_null());
                fields.values_mut().for_each(without_nulls);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(without_nulls),
            _ => {}
        }
    }
    let mut value: serde_json::Value = serde_json::from_slice(body)?;
    if value.is_null() {
        return Ok(T::default());
    }
    without_nulls(&mut value);
    Ok(serde_json::from_value(value)?)
}

/// Shows the message in an answer like {"result": "..."}.
pub fn print_result(body: &[u8]) -> Result<()> {
    info!("{}", decode::<ResultMessage>(body)?.result);
    Ok(())
}

/// Whether an answer lists things that failed: {"success": [...], "errors": [...]}.
pub fn has_errors(body: &[u8]) -> bool {
    let value: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    value
        .get("errors")
        .and_then(|errors| errors.as_array())
        .is_some_and(|errors| !errors.is_empty())
}

/// Percent-encodes everything that has a meaning in an address.
pub fn escape(text: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"-_.~$&+=:@".contains(&b);
    text.bytes()
        .map(|b| {
            if keep(b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Adds a parameter to an address.
pub fn with_param(url: &str, name: &str, value: impl Display) -> String {
    let value = escape(&value.to_string())
        .replace('&', "%26")
        .replace('+', "%2B")
        .replace('=', "%3D");
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}{name}={value}")
}

/// An error of the file system in the form "open x: no such file or directory".
pub fn file_error(action: &str, path: &Path, error: &std::io::Error) -> anyhow::Error {
    anyhow!("{action} {}: {}", path.display(), os_error(error))
}

pub fn os_error(error: &std::io::Error) -> String {
    let text = error.to_string();
    let text = text.split(" (os error").next().unwrap_or(&text);
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    let path = path.as_ref();
    std::fs::read(path)
        .map_err(|e| file_error(if path.is_dir() { "read" } else { "open" }, path, &e))
}

/// Writes a file that only its owner may read, also when it existed before.
pub fn write_private_file(path: impl AsRef<Path>, content: &[u8]) -> Result<()> {
    let path = path.as_ref();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| {
            #[cfg(unix)]
            make_private(&file, path)?;
            if file.metadata()?.is_file() {
                file.set_len(0)?;
            }
            file.write_all(content)
        })
        .map_err(|e| file_error("open", path, &e))
}

/// Not every place can do that, such as a USB stick; and /dev/stdout stays as it is.
#[cfg(unix)]
fn make_private(file: &std::fs::File, path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let info = file.metadata()?;
    if info.is_file()
        && info.permissions().mode() & 0o077 != 0
        && let Err(e) = file.set_permissions(PermissionsExt::from_mode(0o600))
    {
        warn!(
            "Others may be able to read {}: {}",
            path.display(),
            os_error(&e)
        );
    }
    Ok(())
}

/// The first word the user types on a line. Empty when there is none.
pub fn read_word() -> String {
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Shows a warning that ends with a question, and stops the command unless the answer is y.
pub fn confirm(question: &str) -> Result<()> {
    warn!("{question}");
    if read_word().eq_ignore_ascii_case("y") {
        return Ok(());
    }
    bail!("Bailing!")
}

/// A time in an answer of the server. The zero value stands for "never", as in Go.
#[derive(Clone, Debug, PartialEq)]
pub struct Time(pub DateTime<FixedOffset>);

impl Default for Time {
    fn default() -> Self {
        let zero = chrono::Utc
            .with_ymd_and_hms(1, 1, 1, 0, 0, 0)
            .single()
            .unwrap_or_default();
        Time(zero.fixed_offset())
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        DateTime::parse_from_rfc3339(&text).map(Time).map_err(|_| {
            serde::de::Error::custom(format!(
                "{text:?} is not a time like 2006-01-02T15:04:05Z07:00"
            ))
        })
    }
}

impl Time {
    pub fn is_zero(&self) -> bool {
        *self == Time::default()
    }

    /// In the time zone of this computer, or "never".
    pub fn local(&self, format: &str) -> String {
        if self.is_zero() {
            return "never".into();
        }
        self.0.with_timezone(&Local).format(format).to_string()
    }
}

/// Splits "a, b" into its parts, without the spaces around them. Empty parts stay.
pub fn split_ids(ids: &str) -> Vec<String> {
    ids.split(',').map(|id| id.trim().to_owned()).collect()
}

/// Splits "a, b" into its parts, without spaces around them and empty parts.
pub fn parse_names(names: &str) -> Vec<String> {
    let mut parts = split_ids(names);
    parts.retain(|part| !part.is_empty());
    parts
}

/// The parts of all arguments, each "a" or "a,b", without empty and repeated ones.
pub fn parse_ids(args: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = vec![];
    for id in args.iter().flat_map(|arg| split_ids(arg)) {
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

pub fn join_or_dash(items: &[String]) -> String {
    let items: Vec<&str> = items
        .iter()
        .map(String::as_str)
        .filter(|item| !item.is_empty())
        .collect();
    if items.is_empty() {
        "-".to_owned()
    } else {
        items.join(", ")
    }
}

/// Reports what a request did for each of several items. `errors` are pairs of an item and the reason.
pub fn print_bulk_result(
    action: &str,
    item_type: &str,
    success: &[String],
    errors: &[(String, String)],
) {
    if !success.is_empty() {
        info!(
            "Successfully {action} {} {item_type}: [{}]",
            success.len(),
            success.join(" ")
        );
    }
    if !errors.is_empty() {
        warn!("Failed to process {} {item_type}:", errors.len());
        for (item, reason) in errors {
            warn!("  {item}: {reason}");
        }
    }
}

/// A path without "." and "..", so that it ends with the name of the directory.
fn full_path(path: &Path) -> Result<PathBuf> {
    let ends_with_name = matches!(path.components().next_back(), Some(Component::Normal(_)));
    let full = if ends_with_name {
        Ok(path.components().collect())
    } else {
        path.canonicalize()
    };
    full.map_err(|e| file_error("stat", path, &e))
}

/// The last part of a path, as a name to send to the server.
pub fn base_name(path: &str) -> String {
    let full = full_path(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path));
    full.file_name()
        .map_or(path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// Packs a directory as a tar file whose entries start with the directory's name. For a file: its directory.
pub fn tar_directory(path: &Path) -> Result<Vec<u8>> {
    let info = std::fs::metadata(path).map_err(|e| file_error("stat", path, &e))?;
    let dir = match path.parent() {
        Some(parent) if !info.is_dir() && parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) if !info.is_dir() => parent,
        _ => path,
    };
    let dir = full_path(dir)?;
    let base = PathBuf::from(
        dir.file_name()
            .context("cannot pack the whole file system")?,
    );
    let mut tar = tar::Builder::new(vec![]);
    tar.follow_symlinks(false);
    for entry in walkdir::WalkDir::new(&dir).min_depth(1).sort_by_file_name() {
        let entry = entry?;
        let kind = entry.file_type();
        if kind.is_dir() || kind.is_file() || kind.is_symlink() {
            tar.append_path_with_name(entry.path(), base.join(entry.path().strip_prefix(&dir)?))?;
        }
    }
    Ok(tar.into_inner()?)
}

static UNREACHABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"fatal: ([^:]+): UNREACHABLE!").expect("fixed pattern"));
static MISSING_ROLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:ERROR! t|\[ERROR\]: T)he role '([\w._-]+)'").expect("fixed pattern")
});

/// The errors in an Ansible log that neither Ansible nor the playbook dealt with.
pub fn fatal_errors(log: &str) -> Vec<&str> {
    // Promoting a second domain controller fails before the restart that it needs, without "...ignoring"
    const KNOWN: &str = "Unhandled exception while executing module: Verification of prerequisites for Domain Controller promotion failed. Role change is in progress or this computer needs to be restarted";
    let lines: Vec<&str> = log.lines().collect();
    let handled = Handled::new(log);
    let mut found = vec![];
    for (at, line) in lines
        .iter()
        .enumerate()
        .filter(|(_, line)| is_failure(line))
    {
        let ignored = lines
            .get(at + 1)
            .is_some_and(|next| next.ends_with("...ignoring"));
        let task = if at >= 2 { lines[at - 2] } else { "" };
        let expected = line.contains(KNOWN)
            && at + 1 < lines.len()
            && (task.contains("TASK [Promote this server to Additional DC 2]")
                || (at >= 1
                    && lines[at - 1].contains("TASK [Promote this server to Additional DC 2]")));
        if !ignored && !expected && !handled.has(at, line) {
            found.push(*line);
        }
    }
    found
}

pub fn print_fatal_errors(log: &str) {
    for (number, line) in fatal_errors(log).iter().enumerate() {
        let text = line.replace("\\r\\n", "\n").replace("\\n", "\n");
        outln!(
            "\n******************************************** ERROR {} ********************************************",
            number + 1
        );
        outln!("{text}");
        if text.contains("hashes do not match")
            && text.contains("Consider passing the actual checksums through with")
        {
            out!(
                "\nSome chocolatey packages pull from external sources and do not update their checksums frequently."
            );
            outln!(
                "\nConsider setting `chocolatey_ignore_checksums: true` in your range configuration for this VM to ignore checksums and bypass this error."
            );
        }
        outln!("{}", "*".repeat(97));
        explain_unreachable(line);
    }
}

fn explain_unreachable(line: &str) {
    if !line.contains("Failed to create temporary directory. In some cases, you may have been able to authenticate and did not have permissions on the target directory.") {
        return;
    }
    match UNREACHABLE.captures(line) {
        Some(found) => error!(
            "{} may be unreachable or powered off! Power it on or reboot it and try the command again.",
            &found[1]
        ),
        None => error!(
            "The VM may be unreachable or powered off. Power it on or reboot it and try the command again."
        ),
    }
}

/// The lines of a template's log that are worth reading; all of them with `verbose`.
fn template_log(log: &str, verbose: bool, now: &str) -> String {
    let mut out = String::new();
    for line in log.lines() {
        if ["WinRM host", "SSH address"].iter().any(|what| {
            line.contains(&format!(
                "Error getting {what}: 500 QEMU guest agent is not running"
            ))
        }) {
            out += &format!("{now} Waiting for the VM to boot and complete initial setup...\n");
            continue;
        }
        if MISSING_ROLE.is_match(line) && line.contains("was not found in") {
            if verbose {
                out += &format!("{line}\n");
            }
            out += "\n******************************** ERROR - Missing Role *******************************************\n";
            out += &match MISSING_ROLE.captures(line) {
                Some(role) => format!(
                    "The role '{0}' was not found in the inventory\nRun the command: lanista ansible role add {0}\n\
                     to add the missing role (assuming it's hosted on Ansible Galaxy)\n",
                    &role[1]
                ),
                None => format!("A role was not found in the inventory\nRaw line: {line}\n"),
            };
            out += &format!("{}\n\n", "*".repeat(97));
            continue;
        }
        let useful = ["=>", "beginning download of", "finished downloading"]
            .iter()
            .any(|part| line.contains(part));
        // Kali's build fails like this once and goes on
        let harmless = line.contains(r#"proxmox-iso.kali: fatal: [default]: FAILED! => {"changed": false, "msg": "python3-apt must be installed and visible from /usr/bin/python3."}"#);
        if verbose || (useful && !harmless) {
            out += &format!("{line}\n");
        }
    }
    out
}

pub fn print_template_log(log: &str, verbose: bool) {
    out!(
        "{}",
        template_log(
            log,
            verbose,
            &Local::now().format("%Y/%m/%d %H:%M:%S").to_string()
        )
    );
}

/// What a task printed, each time that it ran.
fn task_output(log: &str, task: &str) -> Vec<String> {
    let wanted = format!("task [{}]", task.to_lowercase());
    let (mut runs, mut collecting) = (vec![], false);
    for line in log.split('\n') {
        if line.to_lowercase().contains(&wanted) {
            collecting = true;
            runs.push(line.to_owned());
        } else if line.starts_with("TASK [") || line.starts_with("PLAY [") {
            collecting = false;
        } else if let Some(run) = runs
            .last_mut()
            .filter(|_| collecting && !line.trim().is_empty())
        {
            *run += &format!("\n{line}");
        }
    }
    runs
}

pub fn print_task_output(log: &str, task: &str) {
    let runs = task_output(log, task);
    if !runs.is_empty() {
        outln!("{}", runs.join("\n\n---\n\n"));
    }
}

/// Handles --history and --id of the commands that show logs. False: neither was given.
pub fn show_log_history(ctx: &mut Ctx, m: &Matches, path: &str) -> Result<bool> {
    const FORMAT: &str = "%Y-%m-%d %H:%M:%S";
    let end = |time: &Time| {
        if time.is_zero() {
            "Still running...".to_owned()
        } else {
            time.0.format(FORMAT).to_string()
        }
    };
    let id = m.str("id");
    if !id.is_empty() {
        let log: LogDetail = decode(&ctx.get(&format!("{path}/{}", escape(id)))?)?;
        let start = log.start.0.format(FORMAT);
        out!(
            "Log ID: {} | Status: {} | {start} - {}\n\n{}",
            log.id,
            log.status,
            end(&log.end),
            log.result
        );
        return Ok(true);
    }
    if !m.bool("history") {
        return Ok(false);
    }
    let entries: Vec<LogEntry> = decode(&ctx.get(path)?)?;
    if entries.is_empty() {
        outln!("No log history entries found");
        return Ok(true);
    }
    let templates = entries.iter().any(|entry| !entry.template.is_empty());
    let mut header = vec!["ID", "Status", "Start", "End"];
    if templates {
        header.insert(1, "Template");
    }
    let mut table = Table::new(header);
    for entry in entries {
        let mut row = vec![
            entry.id,
            entry.status,
            entry.start.0.format(FORMAT).to_string(),
            end(&entry.end),
        ];
        if templates {
            row.insert(
                1,
                if entry.template.is_empty() {
                    "-".to_owned()
                } else {
                    entry.template
                },
            );
        }
        table.row(row);
    }
    table.print();
    Ok(true)
}

/// Whether the server answered, but not with what was asked for. The reason has been printed.
pub fn is_rejected(error: &anyhow::Error) -> bool {
    error.is::<Rejected>()
}

/// Reads all of a file in pieces of this size.
pub fn read_piece(file: &mut impl Read, size: u64) -> std::io::Result<Vec<u8>> {
    let mut piece = vec![];
    file.take(size).read_to_end(&mut piece)?;
    Ok(piece)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Range;

    #[test]
    fn finds_errors_in_answers() {
        for (body, want) in [
            (
                r#"{"success":[100],"errors":[{"vmid":101,"error":"locked"}]}"#,
                true,
            ),
            (r#"{"success":[100],"errors":[]}"#, false),
            (r#"{"result":"ok"}"#, false),
            (r#"[{"errors":"a list"}]"#, false),
            ("not json", false),
        ] {
            assert_eq!(has_errors(body.as_bytes()), want, "{body}");
        }
    }

    #[test]
    fn null_is_nothing() {
        let range: Range =
            decode(br#"{"rangeID":"R","VMs":null,"name":null,"allowedIPs":["1.1.1.1"],"new":1}"#)
                .unwrap();
        assert_eq!(
            (
                range.range_id.as_str(),
                range.vms.len(),
                range.allowed_ips.len()
            ),
            ("R", 0, 1)
        );
        assert!(range.last_deployment.is_zero());
        assert_eq!(decode::<Vec<Range>>(b"null").unwrap().len(), 0);
        assert!(decode::<Range>(b"<html>").is_err());
        assert!(decode::<Range>(br#"{"lastDeployment":"yesterday"}"#).is_err());
    }

    #[test]
    fn addresses() {
        assert_eq!(with_param("/x", "tail", 5), "/x?tail=5");
        assert_eq!(
            with_param("/x?tail=5", "id", "a&b=c+d e"),
            "/x?tail=5&id=a%26b%3Dc%2Bd%20e"
        );
        assert_eq!(escape("a/b ü?.iso"), "a%2Fb%20%C3%BC%3F.iso");
    }

    #[test]
    fn ids() {
        assert_eq!(parse_ids(&["a, b".into(), "b,,c".into()]), ["a", "b", "c"]);
        assert_eq!(parse_names(" a, b,,a"), ["a", "b", "a"]);
        assert_eq!(split_ids("a, b,,a"), ["a", "b", "", "a"]);
        assert_eq!(join_or_dash(&["".into()]), "-");
        assert_eq!(join_or_dash(&["a".into(), "".into(), "b".into()]), "a, b");
    }

    #[test]
    fn packs_directories() {
        let dir = tempfile::tempdir().unwrap();
        let role = dir.path().join("my.role");
        std::fs::create_dir_all(role.join("tasks")).unwrap();
        std::fs::write(role.join("tasks/main.yml"), "x").unwrap();
        std::fs::write(role.join("README"), "y").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("README", role.join("link")).unwrap();
        let slash = format!("{}/", role.display());
        let dots = role.join("tasks").join("..");
        for path in [&role, Path::new(&slash), &dots, &role.join("README")] {
            let packed = tar_directory(path).unwrap();
            let mut tar = tar::Archive::new(&packed[..]);
            let names: Vec<String> = (tar.entries().unwrap())
                .map(|e| {
                    e.unwrap()
                        .path()
                        .unwrap()
                        .to_string_lossy()
                        .trim_end_matches('/')
                        .to_owned()
                })
                .filter(|name| !name.ends_with("link"))
                .collect();
            assert_eq!(
                names,
                ["my.role/README", "my.role/tasks", "my.role/tasks/main.yml"],
                "{}",
                path.display()
            );
        }
        assert_eq!(base_name(&slash), "my.role");
        assert_eq!(base_name(&dots.to_string_lossy()), "my.role");
        assert!(
            tar_directory(&dir.path().join("none"))
                .unwrap_err()
                .to_string()
                .ends_with("none: no such file or directory")
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        let mode = || path.metadata().unwrap().permissions().mode() & 0o777;
        write_private_file(&path, b"a longer text").unwrap();
        assert_eq!(mode(), 0o600);
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o644)).unwrap();
        write_private_file(&path, b"new").unwrap();
        assert_eq!(
            (mode(), read_file(&path).unwrap()),
            (0o600, b"new".to_vec())
        );
        write_private_file("/dev/null", b"x").unwrap();
    }

    #[test]
    fn errors_in_logs() {
        let log = "TASK [a]\nfatal: [x]: FAILED!\n...ignoring\nTASK [b]\nfailed: [y] => no\nok\nERROR! end";
        assert_eq!(fatal_errors(log), ["failed: [y] => no", "ERROR! end"]);
        let known = "TASK [Promote this server to Additional DC 2]\n\nfatal: [d]: Unhandled exception while executing module: Verification of prerequisites for Domain Controller promotion failed. Role change is in progress or this computer needs to be restarted\nTASK [c]";
        assert!(fatal_errors(known).is_empty());
    }

    #[test]
    fn template_logs() {
        let log = "noise\na => b\nx Error getting SSH address: 500 QEMU guest agent is not running\nERROR! the role 'my.role' was not found in /x";
        let out = template_log(log, false, "NOW");
        assert!(out.starts_with("a => b\nNOW Waiting for the VM"), "{out}");
        assert!(
            out.contains("lanista ansible role add my.role\n") && !out.contains("noise"),
            "{out}"
        );
        assert!(template_log(log, true, "NOW").starts_with("noise\n"));
        let new = "x: [ERROR]: The role 'my.role' was not found in: /x";
        assert!(template_log(new, false, "NOW").contains("lanista ansible role add my.role\n"));
    }

    #[test]
    fn output_of_a_task() {
        let log = "TASK [One]\nok: a\n\nTASK [Two]\nok: b\nTASK [one] ***\nchanged\nPLAY [x]\nlast";
        assert_eq!(
            task_output(log, "ONE"),
            ["TASK [One]\nok: a", "TASK [one] ***\nchanged"]
        );
        assert!(task_output(log, "three").is_empty());
    }
}
