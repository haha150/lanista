//! A server for the Model Context Protocol (https://modelcontextprotocol.io) on standard input and output.
//!
//! Two forms of the protocol are in use. Up to 2025-11-25 a client starts with `initialize`. From 2026-07-28 there is
//! no start: every request names its version in `_meta`, and results have some more fields. Both work here, because
//! nothing is remembered between requests.

mod guide;
mod spec;
mod tools;

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use serde_json::{Value, json};

use crate::root::{Ctx, full_version};
use tools::Tools;

/// The newest one first.
const WITH_START: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const WITHOUT_START: &str = "2026-07-28";

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
/// The tools stay the same while the program runs.
const TTL_MS: u32 = 3_600_000;

pub struct Options {
    pub read_only: bool,
    pub allow_secrets: bool,
}

pub fn run(ctx: &Ctx, options: Options) -> Result<()> {
    let server = Server {
        tools: Tools::new(ctx, options),
        out: Mutex::new(Box::new(std::io::stdout())),
        cancelled: Mutex::default(),
        closing: AtomicBool::new(false),
    };
    server.serve(std::io::stdin().lock());
    Ok(())
}

struct Server {
    tools: Tools,
    out: Mutex<Box<dyn Write + Send>>,
    /// The IDs of requests that the client gave up.
    cancelled: Mutex<HashSet<String>>,
    /// The client is gone.
    closing: AtomicBool,
}

struct Failure {
    code: i32,
    message: String,
    data: Option<Value>,
}

fn failure(code: i32, message: impl Into<String>) -> Failure {
    Failure {
        code,
        message: message.into(),
        data: None,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a tool that takes long needs to know and to say.
pub(crate) struct Call<'a> {
    server: &'a Server,
    id: String,
    progress_token: Option<Value>,
}

impl Call<'_> {
    pub fn is_over(&self) -> bool {
        self.server.closing.load(Ordering::Relaxed)
            || lock(&self.server.cancelled).contains(&self.id)
    }

    pub fn progress(&self, seconds: u64, message: &str) {
        if let Some(token) = &self.progress_token {
            self.server.send(
                &json!({"jsonrpc": "2.0", "method": "notifications/progress",
                "params": {"progressToken": token, "progress": seconds, "message": message}}),
            );
        }
    }
}

impl Server {
    /// Answers until the input ends. Calls run at the same time, so that a long one does not hold up the others.
    fn serve(&self, input: impl BufRead) {
        std::thread::scope(|threads| {
            for line in input.lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let message: Value = match serde_json::from_str(&line) {
                    Ok(message) => message,
                    Err(e) => {
                        self.answer(&Value::Null, Err(failure(-32700, format!("not JSON: {e}"))));
                        continue;
                    }
                };
                let Some(method) = message["method"].as_str().map(str::to_owned) else {
                    // The answer to a request of ours would have none, but we send no requests
                    self.answer(&Value::Null, Err(failure(-32600, "not a request")));
                    continue;
                };
                if message["id"].is_null() {
                    if method == "notifications/cancelled" {
                        let id = message["params"]["requestId"].to_string();
                        lock(&self.cancelled).insert(id);
                    }
                    continue;
                }
                threads.spawn(move || self.request(&method, &message));
            }
            self.closing.store(true, Ordering::Relaxed);
        });
    }

    fn request(&self, method: &str, message: &Value) {
        let id = &message["id"];
        let result = self.result(method, &message["params"], id);
        // A client that gave up does not want an answer
        if !lock(&self.cancelled).remove(&id.to_string()) {
            self.answer(id, result);
        }
    }

    fn answer(&self, id: &Value, result: Result<Value, Failure>) {
        self.send(&match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(e) => {
                let mut error = json!({"code": e.code, "message": e.message});
                if let Some(data) = e.data {
                    error["data"] = data;
                }
                json!({"jsonrpc": "2.0", "id": id, "error": error})
            }
        });
    }

    /// One line per message: serde_json writes line breaks in texts as \n.
    fn send(&self, message: &Value) {
        let mut out = lock(&self.out);
        if writeln!(out, "{message}")
            .and_then(|()| out.flush())
            .is_err()
        {
            self.closing.store(true, Ordering::Relaxed);
        }
    }

    fn result(&self, method: &str, params: &Value, id: &Value) -> Result<Value, Failure> {
        let meta = &params["_meta"];
        let mut new = false;
        if let Some(version) = meta[VERSION].as_str() {
            new = version == WITHOUT_START;
            if !new && !WITH_START.contains(&version) {
                let mut e = failure(-32022, "Unsupported protocol version");
                e.data = Some(json!({"supported": supported(), "requested": version}));
                return Err(e);
            }
            if new && !meta[CAPABILITIES].is_object() {
                return Err(failure(-32602, format!("_meta has no {CAPABILITIES}")));
            }
        }
        let about = json!({"name": "lanista", "title": "Lanista", "version": full_version()});
        let mut result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = WITH_START.iter().find(|v| **v == asked);
                return Ok(json!({"protocolVersion": version.unwrap_or(&WITH_START[0]),
                    "capabilities": {"tools": {}}, "serverInfo": about, "instructions": self.tools.instructions()}));
            }
            "ping" => return Ok(json!({})),
            "server/discover" => {
                new = true;
                json!({"supportedVersions": supported(), "capabilities": {"tools": {}},
                    "_meta": {"io.modelcontextprotocol/serverInfo": about},
                    "instructions": self.tools.instructions(), "ttlMs": TTL_MS, "cacheScope": "private"})
            }
            "tools/list" => {
                let mut list = json!({"tools": self.tools.list()});
                if new {
                    list["ttlMs"] = TTL_MS.into();
                    list["cacheScope"] = "private".into();
                }
                list
            }
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let call = Call {
                    server: self,
                    id: id.to_string(),
                    progress_token: Some(&meta["progressToken"])
                        .filter(|t| !t.is_null())
                        .cloned(),
                };
                let answer = self.tools.call(name, &params["arguments"], &call);
                let answer =
                    answer.ok_or_else(|| failure(-32602, format!("Unknown tool: {name}")))?;
                let (text, is_error) = match answer {
                    Ok(text) => (text, false),
                    Err(e) => (format!("{e:#}"), true),
                };
                json!({"content": [{"type": "text", "text": text}], "isError": is_error})
            }
            _ => return Err(failure(-32601, format!("Method not found: {method}"))),
        };
        if new {
            result["resultType"] = "complete".into();
        }
        Ok(result)
    }
}

fn supported() -> Vec<&'static str> {
    [&[WITHOUT_START], &WITH_START[..]].concat()
}

#[cfg(test)]
mod tests;
