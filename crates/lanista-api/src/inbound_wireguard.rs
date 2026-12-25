//! WireGuard into ranges.

use crate::app::App;
use crate::files;
use crate::http::{Answer, ApiError, Ctx, fail, json};
use http::StatusCode;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

mod forwarding;
pub use forwarding::apply_port_forwards;

#[cfg(test)]
mod tests;

fn client_dir(id: &str) -> PathBuf {
    Path::new(id).join("inbound-wireguard")
}

fn read_client(app: &App, id: &str, n: i64) -> io::Result<String> {
    let path = client_dir(id).join(format!("client-{n}.conf"));
    let content = files::read_below(&app.path("ranges"), &path, 64 << 10)?;
    Ok(String::from_utf8_lossy(&content).into_owned())
}

// Only these public fields belong in GET, never the full config.
fn parse_client(n: i64, text: &str) -> io::Result<Value> {
    let mut section = String::new();
    let (mut address, mut endpoint, mut allowed, mut public) = ("", "", "", "");
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line.trim_matches(['[', ']']).to_ascii_lowercase();
        } else if let Some((key, value)) = line.split_once('=') {
            match (section.as_str(), key.trim().to_ascii_lowercase().as_str()) {
                ("interface", "address") => address = value.trim(),
                ("peer", "endpoint") => endpoint = value.trim(),
                ("peer", "allowedips") => allowed = value.trim(),
                ("peer", "publickey") => public = value.trim(),
                _ => {}
            }
        }
    }
    if address.is_empty() || public.is_empty() {
        return Err(io::Error::other(format!(
            "client-{n}.conf is not a WireGuard client config (missing Address or peer PublicKey)"
        )));
    }
    Ok(
        json!({"client": n, "address": address, "endpoint": endpoint,
        "allowedIPs": allowed, "serverPublicKey": public}),
    )
}

/// The clients of a range, sorted by number. None when there is no directory.
fn list_clients(app: &App, id: &str) -> io::Result<Vec<Value>> {
    let dir = match files::open_below(&app.path("ranges"), &client_dir(id)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        dir => dir?,
    };
    let mut numbers = Vec::new();
    // The directory that was opened, even if somebody puts a link in its place now
    for entry in fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(digits) = name
            .to_str()
            .and_then(|s| s.strip_prefix("client-")?.strip_suffix(".conf"))
        else {
            continue;
        };
        if (1..=3).contains(&digits.len())
            && !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !entry.file_type()?.is_dir()
            && let Ok(n) = digits.parse::<i64>()
        {
            numbers.push(n);
        }
    }
    numbers.sort_unstable();
    numbers
        .into_iter()
        .map(|n| parse_client(n, &read_client(app, id, n)?))
        .collect()
}

fn not_enabled(id: &str) -> ApiError {
    fail(
        StatusCode::NOT_FOUND,
        format!(
            "No inbound WireGuard clients for range {id}. Set router.inbound_wireguard.enabled: true in the range config and deploy (lanista range deploy -t network)"
        ),
    )
}

pub fn get_inbound_wireguard(ctx: &Ctx) -> Answer {
    let range = ctx.accessible_range(ctx.range()?.range_id())?;
    let id = range.range_id();
    let clients = list_clients(&ctx.app, id)?;
    if clients.is_empty() {
        return Err(not_enabled(id));
    }
    json(
        StatusCode::OK,
        &json!({"result":{"rangeID":id,"clients":clients}}),
    )
}

pub fn get_inbound_wireguard_config(ctx: &Ctx) -> Answer {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Request {
        client: i64,
    }
    let range = ctx.accessible_range(ctx.range()?.range_id())?;
    let id = range.range_id();
    let request: Request = ctx.valid_json()?;
    let n = if request.client == 0 {
        1
    } else {
        request.client
    };
    if !(1..=250).contains(&n) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            format!("client must be between 1 and 250, got {n}"),
        ));
    }
    let content = match read_client(&ctx.app, id, n) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let count = list_clients(&ctx.app, id).map_or(0, |clients| clients.len());
            if count == 0 {
                return Err(not_enabled(id));
            }
            return Err(fail(
                StatusCode::NOT_FOUND,
                format!(
                    "Range {id} has {count} inbound WireGuard client(s); client {n} does not exist (raise router.inbound_wireguard.clients and deploy)"
                ),
            ));
        }
        Err(e) => return Err(e.into()),
    };
    json(
        StatusCode::OK,
        &json!({"result":{"rangeID":id,"client":n,"wireGuardConfig":content}}),
    )
}
