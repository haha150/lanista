//! Tells users about the end of a deployment, through the services of their choice.
//!
//! The addresses in `notify.urls` are those of shoutrrr (https://containrrr.dev/shoutrrr), which the Go version used.

mod services;
mod smtp;

use crate::app::App;
use crate::range_config;
use anyhow::Context;
use chrono::{Local, SecondsFormat};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);

/// What a web hook gets as JSON.
#[derive(Clone, Debug, Default, Serialize)]
struct Payload {
    #[serde(skip_serializing_if = "String::is_empty")]
    host: String,
    range_id: String,
    test: bool,
    /// In nanoseconds.
    duration: u64,
    date: String,
    subject: String,
    success: bool,
    message: String,
}

impl Payload {
    fn new(host: &str, range_id: &str, success: bool, output: &str, took: Duration) -> Self {
        let date = Local::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        let (subject, mut message) = if success {
            (
                format!("Deployment succeeded for range {range_id} on host {host}"),
                format!("Successfully deployed range: {range_id}\n"),
            )
        } else {
            (
                format!("Error while deploying range {range_id} on host {host}"),
                format!("Error while deploying range: {range_id}\n"),
            )
        };
        let errors = if success {
            Vec::new()
        } else {
            fatal_errors(output)
        };
        if !errors.is_empty() {
            message += "Fatal errors:\n";
            for (i, error) in errors.iter().enumerate() {
                message += &format!("Error {}:\n{error}\n\n", i + 1);
            }
        }
        if !host.is_empty() {
            message += &format!("Host: {host}\n");
        }
        message += &format!("Duration: {}\n\nDate: {date}", duration_text(took));
        Self {
            host: host.into(),
            range_id: range_id.into(),
            test: false,
            duration: u64::try_from(took.as_nanos()).unwrap_or(u64::MAX),
            date,
            subject,
            success,
            message,
        }
    }
}

/// `1h2m3s`
fn duration_text(duration: Duration) -> String {
    let seconds = duration.as_secs_f64().round() as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds}s"),
        (0, _) => format!("{minutes}m{seconds}s"),
        _ => format!("{hours}h{minutes}m{seconds}s"),
    }
}

/// The lines about fatal errors in the output of Ansible, without those that are ignored.
fn fatal_errors(output: &str) -> Vec<String> {
    static FATAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("^(fatal:|failed:|ERROR! )").expect("a valid pattern"));
    // This task always fails when the server needs a restart, and is repeated then
    const TASK: &str = "TASK [Promote this server to Additional DC 2]";
    const RESTART: &str = "Unhandled exception while executing module: Verification of prerequisites for Domain Controller promotion failed. Role change is in progress or this computer needs to be restarted";
    let lines: Vec<_> = output.lines().collect();
    let is_real = |i: usize, line: &str| {
        let is_ignored = lines.get(i + 1).is_some_and(|l| l.ends_with("...ignoring"));
        let before = &lines[i.saturating_sub(2)..i];
        let is_expected = line.contains(RESTART) && before.iter().any(|l| l.contains(TASK));
        FATAL.is_match(line) && !is_ignored && !is_expected
    };
    let errors = lines.iter().enumerate().filter(|(i, l)| is_real(*i, l));
    errors
        .map(|(_, l)| l.replace("\\r\\n", "\n").replace("\\n", "\n"))
        .collect()
}

/// The addresses of a range config.
fn addresses(config: &[u8]) -> anyhow::Result<Vec<String>> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Notify {
        urls: Vec<String>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Config {
        notify: Notify,
    }
    let config: Config = range_config::from_yaml(config)?;
    Ok(config.notify.urls)
}

/// Sends the result of a deployment to the services that the range config names. Does not wait for them.
pub fn deployment_finished(app: &App, range_id: &str, success: bool, output: &str, took: Duration) {
    let config = std::fs::read(range_config::path(app, range_id))
        .context("cannot read the range config")
        .and_then(|config| addresses(&config));
    let addresses = match config {
        Ok(addresses) if addresses.is_empty() => return,
        Ok(addresses) => addresses,
        Err(e) => {
            tracing::error!("no notifications for {range_id}: {e:#}");
            return;
        }
    };
    let payload = Payload::new(&app.config().proxmox_node, range_id, success, output, took);
    std::thread::spawn(move || send_all(&addresses, &payload));
}

fn send_all(addresses: &[String], payload: &Payload) {
    std::thread::scope(|scope| {
        for address in addresses {
            scope.spawn(move || {
                if let Err(e) = send(address, payload) {
                    // Without the address: there are passwords in it
                    let service = address.split(':').next().unwrap_or_default();
                    tracing::error!("cannot send a notification with {service}: {e:#}");
                }
            });
        }
    });
}

fn send(address: &str, payload: &Payload) -> anyhow::Result<()> {
    if address.starts_with("smtp:") {
        return smtp::send(&services::Address::parse(address)?, payload);
    }
    for request in services::requests(address, payload)? {
        request.send()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn finds_errors() {
        let output = "TASK [a] ***\nfatal: [x]: FAILED! => one\\r\\ntwo\nok: [y]\nfatal: [z]: no\n...ignoring\n\
            TASK [Promote this server to Additional DC 2] ***\nfatal: [d]: Unhandled exception while executing module: \
            Verification of prerequisites for Domain Controller promotion failed. Role change is in progress or this \
            computer needs to be restarted\nfailed: [q] => last";
        let expected = ["fatal: [x]: FAILED! => one\ntwo", "failed: [q] => last"];
        assert_eq!(fatal_errors(output), expected);
    }

    #[test]
    fn payload() {
        let took = Duration::from_millis(3_723_400);
        let payload = Payload::new("pve", "R1", false, "fatal: x", took);
        assert_eq!(
            payload.subject,
            "Error while deploying range R1 on host pve"
        );
        let expected = format!(
            "Error while deploying range: R1\nFatal errors:\nError 1:\nfatal: x\n\nHost: pve\nDuration: 1h2m3s\n\nDate: {}",
            payload.date
        );
        assert_eq!(payload.message, expected);
        assert_eq!(payload.duration, 3_723_400_000_000);
        assert_eq!(duration_text(Duration::ZERO), "0s");
        assert_eq!(duration_text(Duration::from_secs(120)), "2m0s");
        let urls = addresses(b"notify:\n  urls: [a, b]\nx: 1").unwrap();
        assert_eq!(urls, ["a", "b"]);
        assert!(addresses(b"lanista: []").unwrap().is_empty());
    }

    #[test]
    fn web_hook() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/hook?a=b", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head += &line;
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
                .unwrap();
            (head, body)
        });
        let payload = Payload::new("pve", "R1", true, "", Duration::ZERO);
        send(&url, &payload).unwrap();
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("POST /hook?a=b HTTP/1.1\r\n"), "{head}");
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body, serde_json::to_value(&payload).unwrap());
    }
}
