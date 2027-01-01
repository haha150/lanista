//! The parts of the Proxmox API that Lanista uses. All calls block.
//!
//! Proxmox puts its error messages into the reason phrase of the HTTP status line, which most HTTP clients throw away:
//! that is why this uses hyper itself.

use http::header::{ACCEPT, AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, COOKIE};
use http::{Method, Request, StatusCode};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::Bytes;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use parking_lot::Mutex;
use regex::Regex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum PveError {
    #[error("{0}")]
    Api(ApiError),
    /// A task in Proxmox ended with an error.
    #[error("task {upid} ({what}) failed: {status}")]
    Task {
        upid: String,
        what: String,
        status: String,
    },
    #[error("the operation has timed out")]
    Timeout,
    /// No connection, or an answer that is not understood.
    #[error("{0}")]
    Other(String),
}

impl PveError {
    /// The guest agent did not answer in time. It may still do what it was asked to.
    pub fn is_agent_timeout(&self) -> bool {
        self.to_string().contains("got timeout")
    }

    /// Somebody else has made a VM with this ID in the meantime.
    pub fn is_id_taken(&self, id: i64) -> bool {
        let text = self.to_string();
        [" already exists", ": config file already exists"]
            .iter()
            .any(|end| text.contains(&format!("VM {id}{end}")))
    }

    /// Proxmox did not reach the guest agent, so the VM did not get the question.
    pub fn is_agent_off(&self) -> bool {
        self.to_string().contains("guest agent is not running")
    }
}

pub type PveResult<T> = Result<T, PveError>;

/// An answer of Proxmox other than success.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    /// What Proxmox says: the first line comes from the status line, the rest from the body.
    pub reason: String,
    pub message: String,
    /// What is wrong with single parameters.
    pub errors: BTreeMap<String, String>,
    detail: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            StatusCode::BAD_REQUEST if !self.detail.is_empty() => {
                return write!(
                    f,
                    "bad request: {} {} - {}",
                    self.status.as_u16(),
                    self.reason,
                    self.detail
                );
            }
            StatusCode::BAD_REQUEST => write!(f, "bad request: ")?,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                write!(f, "not authorized to access endpoint: ")?
            }
            _ => {}
        }
        write!(f, "{} {}", self.status.as_u16(), self.reason)?;
        let more = self
            .message
            .strip_prefix(&self.reason)
            .unwrap_or(&self.message)
            .trim();
        if more.is_empty() {
            Ok(())
        } else {
            write!(f, ": {more}")
        }
    }
}

impl PveError {
    /// Does it say that the thing asked for does not exist? Proxmox answers 500 or 400 then, so only the text tells.
    pub fn is_not_found(&self) -> bool {
        static YES: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\bdoes not exists?\b|\bno such \S|\bnot found\b|\bunable to find configuration file\b")
                .expect("pattern")
        });
        static NO: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?i)\bno such (standard )?option\b|\bno such timezone\b|^invalid\b|\b(command|executable) not found\b|\bno such (file or directory|process|device)\b|\bunable to activate storage\b",
            )
            .expect("pattern")
        });
        let says = |text: &str| YES.is_match(text) && !NO.is_match(text.trim());
        match self {
            PveError::Api(e) => match e.status {
                StatusCode::NOT_FOUND => true,
                StatusCode::INTERNAL_SERVER_ERROR => says(&e.message) || says(&e.reason),
                StatusCode::BAD_REQUEST => e.errors.values().any(|m| says(m)),
                _ => false,
            },
            _ => false,
        }
    }
}

enum Auth {
    Token {
        id: String,
        secret: String,
    },
    Password {
        user: String,
        password: String,
        session: Mutex<Option<Session>>,
    },
}

#[derive(Clone, Deserialize)]
struct Session {
    ticket: String,
    #[serde(rename = "CSRFPreventionToken")]
    csrf: String,
}

/// A connection to Proxmox as one user. Cheap to clone.
#[derive(Clone)]
pub struct Proxmox {
    inner: Arc<Inner>,
}

struct Inner {
    /// For example `https://127.0.0.1:8006/api2/json`.
    base: String,
    insecure: bool,
    auth: Auth,
    http: Client<hyper_rustls::HttpsConnector<HttpConnector>, Body>,
}

/// The connections live here, so that the functions work in any thread that may block.
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("proxmox")
        .enable_all()
        .build()
        .expect("threads for the connections to Proxmox")
});

type Body = UnsyncBoxBody<Bytes, std::io::Error>;

/// Files of several GB, also to slow disks.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(4 * 3600);

/// Longer than anything Proxmox does before it answers; long work is a task.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

impl Proxmox {
    /// `url` is the address of Proxmox without a path. `insecure` accepts any certificate.
    pub fn with_token(url: &str, insecure: bool, id: &str, secret: &str) -> Self {
        Self::new(
            url,
            insecure,
            Auth::Token {
                id: id.into(),
                secret: secret.into(),
            },
        )
    }

    /// Signs in with a password (`user` with its realm: `jd@pam`) at the first request.
    pub fn with_password(url: &str, insecure: bool, user: &str, password: &str) -> Self {
        let auth = Auth::Password {
            user: user.into(),
            password: password.into(),
            session: Mutex::new(None),
        };
        Self::new(url, insecure, auth)
    }

    fn new(url: &str, insecure: bool, auth: Auth) -> Self {
        let mut tcp = HttpConnector::new();
        tcp.enforce_http(false);
        tcp.set_connect_timeout(Some(Duration::from_secs(30)));
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(crate::tls::client_config(insecure))
            .https_or_http()
            .enable_http1()
            .wrap_connector(tcp);
        let http = Client::builder(TokioExecutor::new()).build(https);
        let base = format!("{}/api2/json", url.trim_end_matches('/'));
        Self {
            inner: Arc::new(Inner {
                base,
                insecure,
                auth,
                http,
            }),
        }
    }

    /// The address with the path, and the headers that prove who we are: for WebSockets.
    pub fn address(&self, path: &str) -> PveResult<(String, Vec<(&'static str, String)>)> {
        let headers = match &self.inner.auth {
            Auth::Token { id, secret } => {
                vec![(AUTHORIZATION.as_str(), format!("PVEAPIToken={id}={secret}"))]
            }
            Auth::Password { .. } => {
                let s = self.session()?;
                vec![
                    (COOKIE.as_str(), format!("PVEAuthCookie={}", s.ticket)),
                    ("csrfpreventiontoken", s.csrf),
                ]
            }
        };
        Ok((format!("{}{path}", self.inner.base), headers))
    }

    /// Whether any certificate is accepted.
    pub fn insecure(&self) -> bool {
        self.inner.insecure
    }

    fn session(&self) -> PveResult<Session> {
        let Auth::Password {
            user,
            password,
            session,
        } = &self.inner.auth
        else {
            return Err(PveError::Other("an API token has no session".into()));
        };
        let mut session = session.lock();
        if session.is_none() {
            let url = format!("{}/access/ticket", self.inner.base);
            let data = json!({"username": user, "password": password});
            *session = Some(self.send(Method::POST, &url, &[], Some(&data))?);
        }
        session
            .clone()
            .ok_or_else(|| PveError::Other("no session".into()))
    }

    fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        data: Option<&Value>,
    ) -> PveResult<T> {
        let (url, headers) = self.address(path)?;
        self.send(method, &url, &headers, data)
    }

    fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        url: &str,
        headers: &[(&'static str, String)],
        data: Option<&Value>,
    ) -> PveResult<T> {
        let mut headers = headers.to_vec();
        if data.is_some() {
            headers.push((CONTENT_TYPE.as_str(), "application/json".into()));
        }
        let body = Full::new(Bytes::from(data.map(Value::to_string).unwrap_or_default()));
        let body = body.map_err(|e| match e {}).boxed_unsync();
        self.send_body(method, url, &headers, body, REQUEST_TIMEOUT)
    }

    fn send_body<T: DeserializeOwned>(
        &self,
        method: Method,
        url: &str,
        headers: &[(&'static str, String)],
        body: Body,
        max: Duration,
    ) -> PveResult<T> {
        let other = |e: &dyn std::fmt::Display| PveError::Other(e.to_string());
        let mut request = Request::builder()
            .method(&method)
            .uri(url)
            .header(ACCEPT, "application/json");
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let request = request.body(body).map_err(|e| other(&e))?;
        let answer = RUNTIME.block_on(async {
            tokio::time::timeout(max, async {
                let answer = self.inner.http.request(request).await.map_err(|e| {
                    // The reason is hidden in the source of the error
                    let mut text = format!("{method} {url}: {e}");
                    let mut source = std::error::Error::source(&e);
                    while let Some(s) = source {
                        text += &format!(": {s}");
                        source = s.source();
                    }
                    PveError::Other(text)
                })?;
                let (parts, body) = answer.into_parts();
                let body = body.collect().await.map_err(|e| other(&e))?.to_bytes();
                Ok((parts, body))
            })
            .await
            .map_err(|_| PveError::Timeout)?
        });
        let (parts, body) = answer?;
        tracing::trace!(
            "{method} {url}: {} {}",
            parts.status,
            String::from_utf8_lossy(&body)
        );
        if !parts.status.is_success() {
            let reason = parts.extensions.get::<hyper::ext::ReasonPhrase>();
            let reason = reason.map(|r| String::from_utf8_lossy(r.as_bytes()).trim().to_owned());
            return Err(PveError::Api(api_error(parts.status, reason, &body)));
        }
        let mut body: Value = serde_json::from_slice(&body).map_err(|e| other(&e))?;
        let data = body
            .as_object_mut()
            .and_then(|b| b.remove("data"))
            .unwrap_or(body);
        serde_json::from_value(data).map_err(|e| other(&e))
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> PveResult<T> {
        self.request(Method::GET, path, None)
    }

    pub fn post<T: DeserializeOwned>(&self, path: &str, data: Value) -> PveResult<T> {
        self.request(Method::POST, path, Some(&data))
    }

    /// Sends a file as a form, without reading all of it into the memory. Proxmox wants the fields `content`,
    /// `checksum-algorithm` and `checksum` in this order. `name` must need no escaping.
    pub fn upload<T: DeserializeOwned>(
        &self,
        path: &str,
        fields: &[(&str, &str)],
        name: &str,
        file: std::fs::File,
    ) -> PveResult<T> {
        use futures_util::{StreamExt, TryStreamExt, stream};
        let boundary = crate::crypto::random_string(40);
        let mut start = String::new();
        for (field, value) in fields {
            start += &format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n"
            );
        }
        start += &format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"filename\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        );
        let end = format!("\r\n--{boundary}--\r\n");
        let size = file
            .metadata()
            .map_err(|e| PveError::Other(e.to_string()))?
            .len();
        let (url, mut headers) = self.address(path)?;
        // Proxmox does not take a form of unknown length
        let length = start.len() as u64 + size + end.len() as u64;
        headers.push((CONTENT_LENGTH.as_str(), length.to_string()));
        let content_type = format!("multipart/form-data; boundary={boundary}");
        headers.push((CONTENT_TYPE.as_str(), content_type));
        let part = |text: String| stream::once(async { Ok(Bytes::from(text)) });
        let file =
            tokio_util::io::ReaderStream::with_capacity(tokio::fs::File::from_std(file), 1 << 18);
        let body = part(start).chain(file).chain(part(end));
        let body = StreamBody::new(body.map_ok(hyper::body::Frame::data)).boxed_unsync();
        self.send_body(Method::POST, &url, &headers, body, UPLOAD_TIMEOUT)
    }

    pub fn put<T: DeserializeOwned>(&self, path: &str, data: Value) -> PveResult<T> {
        self.request(Method::PUT, path, Some(&data))
    }

    pub fn delete<T: DeserializeOwned>(&self, path: &str) -> PveResult<T> {
        self.request(Method::DELETE, path, None)
    }

    /// Waits for a task, given its ID (UPID).
    pub fn wait(&self, upid: &str, interval: Duration, max: Duration) -> PveResult<()> {
        #[derive(Deserialize)]
        struct Status {
            #[serde(default)]
            status: String,
            #[serde(default)]
            exitstatus: String,
        }
        let parts: Vec<&str> = upid.split(':').collect();
        let [_, node, _, _, _, kind, id, ..] = parts[..] else {
            return Err(PveError::Other(format!("not a task: {upid:?}")));
        };
        let end = Instant::now() + max;
        loop {
            let status = match self.get::<Status>(&format!("/nodes/{node}/tasks/{upid}/status")) {
                Ok(s) if s.status == "stopped" => Some(s.exitstatus),
                Ok(_) => None,
                // Proxmox forgets the status after a while, but not the history
                Err(e) if e.to_string().to_lowercase().contains("no such task") => {
                    let list: Vec<Map<String, Value>> = self.get(&format!(
                        "/nodes/{node}/tasks?source=all&limit=500&typefilter={kind}"
                    ))?;
                    let text = |t: &Map<String, Value>, k: &str| {
                        t.get(k).and_then(Value::as_str).map(str::to_owned)
                    };
                    let found = list
                        .iter()
                        .find(|t| text(t, "upid").as_deref() == Some(upid));
                    match found
                        .and_then(|t| text(t, "status"))
                        .filter(|s| !s.is_empty() && s != "running")
                    {
                        Some(s) => Some(s),
                        None => return Err(e),
                    }
                }
                Err(e) => return Err(e),
            };
            match status {
                Some(s) if s == "OK" || s.starts_with("WARNINGS:") => return Ok(()),
                Some(s) => {
                    let what = if id.is_empty() {
                        kind.to_owned()
                    } else {
                        format!("{kind} {id}")
                    };
                    return Err(PveError::Task {
                        upid: upid.into(),
                        what: format!("{what} on {node}"),
                        status: if s.is_empty() {
                            "unknown exit status".into()
                        } else {
                            s
                        },
                    });
                }
                None if Instant::now() + interval > end => return Err(PveError::Timeout),
                None => std::thread::sleep(interval),
            }
        }
    }

    /// What the cluster has; `kind` is `vm`, `node`, `storage` or empty for everything.
    pub fn resources(&self, kind: &str) -> PveResult<Vec<Resource>> {
        let query = if kind.is_empty() {
            String::new()
        } else {
            format!("?type={kind}")
        };
        self.get(&format!("/cluster/resources{query}"))
    }

    pub fn nodes(&self) -> PveResult<Vec<Node>> {
        self.get("/nodes")
    }

    pub fn next_id(&self) -> PveResult<i64> {
        let id: Value = self.get("/cluster/nextid")?;
        id.as_i64()
            .or_else(|| id.as_str().and_then(|s| s.parse().ok()))
            .ok_or_else(|| PveError::Other(format!("not a VM ID: {id}")))
    }

    /// Reads the status and the configuration of a VM.
    pub fn vm(&self, node: &str, id: i64) -> PveResult<Vm> {
        let mut vm: Vm = self.get(&format!("/nodes/{node}/qemu/{id}/status/current"))?;
        vm.config = self.get(&format!("/nodes/{node}/qemu/{id}/config"))?;
        vm.node = node.into();
        vm.id = id;
        vm.client = Some(self.clone());
        Ok(vm)
    }

    pub fn pools(&self) -> PveResult<Vec<Pool>> {
        self.get("/pools")
    }

    /// A pool with its members; `kind` limits them, for example to `qemu`.
    pub fn pool(&self, id: &str, kind: &str) -> PveResult<Pool> {
        let kind = if kind.is_empty() {
            String::new()
        } else {
            format!("&type={kind}")
        };
        let pools: Vec<Pool> = self.get(&format!("/pools/?poolid={}{kind}", encode(id)))?;
        pools
            .into_iter()
            .next()
            .ok_or_else(|| PveError::Other("pool not found".into()))
    }

    pub fn create_pool(&self, id: &str, comment: &str) -> PveResult<()> {
        self.post::<Value>("/pools", json!({"poolid": id, "comment": comment}))
            .map(drop)
    }

    pub fn delete_pool(&self, id: &str) -> PveResult<()> {
        self.delete::<Value>(&format!("/pools?poolid={}", encode(id)))
            .map(drop)
    }

    pub fn create_group(&self, id: &str, comment: &str) -> PveResult<()> {
        self.post::<Value>("/access/groups", json!({"groupid": id, "comment": comment}))
            .map(drop)
    }

    pub fn group_exists(&self, id: &str) -> PveResult<bool> {
        match self.get::<Value>(&format!("/access/groups/{}", encode(id))) {
            Ok(_) => Ok(true),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn delete_group(&self, id: &str) -> PveResult<()> {
        self.delete::<Value>(&format!("/access/groups/{}", encode(id)))
            .map(drop)
    }

    /// A user, with the realm: `jd@pam`.
    pub fn user(&self, id: &str) -> PveResult<User> {
        self.get(&format!("/access/users/{}", encode(id)))
    }

    /// Writes all fields of a user.
    pub fn update_user(&self, id: &str, user: &User) -> PveResult<()> {
        let data = serde_json::to_value(user).map_err(|e| PveError::Other(e.to_string()))?;
        self.put::<Value>(&format!("/access/users/{}", encode(id)), data)
            .map(drop)
    }

    pub fn delete_user(&self, id: &str) -> PveResult<()> {
        self.delete::<Value>(&format!("/access/users/{}", encode(id)))
            .map(drop)
    }

    /// Makes an API token with all rights of the user. Returns its full ID and its secret.
    pub fn create_token(
        &self,
        user: &str,
        token: &str,
        comment: &str,
    ) -> PveResult<(String, String)> {
        #[derive(Deserialize)]
        struct New {
            #[serde(rename = "full-tokenid")]
            id: String,
            value: String,
        }
        let data = json!({"tokenid": token, "comment": comment, "privsep": 0});
        let new: New = self.post(
            &format!("/access/users/{}/token/{token}", encode(user)),
            data,
        )?;
        Ok((new.id, new.value))
    }

    /// Gives (or takes away) roles on a path. `who` is `("users", "jd@pam")` or `("groups", "red")`.
    pub fn update_acl(
        &self,
        path: &str,
        roles: &str,
        who: (&str, &str),
        delete: bool,
    ) -> PveResult<()> {
        let mut data = json!({"path": path, "roles": roles, "propagate": 1, who.0: who.1});
        if delete {
            data["delete"] = 1.into();
        }
        self.put::<Value>("/access/acl", data).map(drop)
    }

    pub fn sdn_zones(&self) -> PveResult<Vec<SdnZone>> {
        self.get("/cluster/sdn/zones")
    }

    /// `peers` are the addresses of the nodes, with commas.
    pub fn create_vxlan_zone(&self, name: &str, peers: &str) -> PveResult<()> {
        let data = json!({"zone": name, "type": "vxlan", "peers": peers});
        self.post::<Value>("/cluster/sdn/zones", data).map(drop)
    }

    pub fn set_zone_peers(&self, name: &str, peers: &str) -> PveResult<()> {
        self.put::<Value>(
            &format!("/cluster/sdn/zones/{name}"),
            json!({"peers": peers}),
        )
        .map(drop)
    }

    pub fn delete_sdn_zone(&self, name: &str) -> PveResult<()> {
        self.delete::<Value>(&format!("/cluster/sdn/zones/{name}"))
            .map(drop)
    }

    pub fn sdn_vnets(&self) -> PveResult<Vec<SdnVnet>> {
        self.get("/cluster/sdn/vnets")
    }

    pub fn sdn_vnet_exists(&self, name: &str) -> PveResult<bool> {
        match self.get::<Value>(&format!("/cluster/sdn/vnets/{name}")) {
            Ok(_) => Ok(true),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `tag` 0 means none.
    pub fn create_sdn_vnet(
        &self,
        name: &str,
        zone: &str,
        tag: i64,
        vlan_aware: bool,
    ) -> PveResult<()> {
        let mut data = json!({"vnet": name, "zone": zone});
        if tag > 0 {
            data["tag"] = tag.into();
        }
        if vlan_aware {
            data["vlanaware"] = 1.into();
        }
        self.post::<Value>("/cluster/sdn/vnets", data).map(drop)
    }

    pub fn delete_sdn_vnet(&self, name: &str) -> PveResult<()> {
        self.delete::<Value>(&format!("/cluster/sdn/vnets/{name}"))
            .map(drop)
    }

    /// Puts the changes to zones and networks into effect, and waits for it.
    pub fn sdn_apply(&self) -> PveResult<()> {
        let upid: String = self.request(Method::PUT, "/cluster/sdn/", None)?;
        self.wait(&upid, Duration::from_secs(2), Duration::from_secs(60))
    }
}

fn api_error(status: StatusCode, reason: Option<String>, body: &[u8]) -> ApiError {
    let reason = reason.unwrap_or_else(|| status.canonical_reason().unwrap_or("").to_owned());
    let text = String::from_utf8_lossy(body);
    let mut detail: String = text.chars().take(512).collect();
    if detail.len() < text.len() {
        detail += " [truncated]";
    }
    // The API passes requests on to the other nodes of a cluster, and answers 595 when one does not answer
    let message = if status.as_u16() == 595 {
        "the Proxmox node is off or cannot be reached".to_owned()
    } else {
        reason.clone()
    };
    let mut error = ApiError {
        status,
        message,
        reason,
        errors: BTreeMap::new(),
        detail,
    };
    if let Ok(Value::Object(body)) = serde_json::from_slice(body) {
        if let Some(m) = body
            .get("message")
            .and_then(Value::as_str)
            .filter(|m| !m.trim().is_empty())
        {
            error.message = m.trim().into();
        }
        if let Some(errors) = body.get("errors") {
            error.detail = errors.to_string();
            for (k, v) in errors.as_object().into_iter().flatten() {
                error.errors.insert(
                    k.clone(),
                    v.as_str().map_or(v.to_string(), |s| s.trim().into()),
                );
            }
        }
    }
    error
}

fn encode(text: &str) -> String {
    // `@` is common in user names and safe in a path
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace("%40", "@")
        .replace('+', "%20")
}

/// Proxmox writes numbers as numbers or as text, and yes as 1, "1" or true.
fn number<'de, D: Deserializer<'de>, T: TryFrom<i64> + Default>(d: D) -> Result<T, D::Error> {
    let n = match Value::deserialize(d)? {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Value::String(s) => s.trim().parse::<f64>().map_or(0, |f| f as i64),
        Value::Bool(b) => b.into(),
        _ => 0,
    };
    Ok(T::try_from(n).unwrap_or_default())
}

fn yes<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    number::<D, i64>(d).map(|n| n != 0)
}

/// A VM, node or storage in the cluster.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Resource {
    pub id: String,
    /// `qemu`, `lxc`, `node`, `storage`, `sdn`.
    pub r#type: String,
    #[serde(deserialize_with = "number")]
    pub vmid: i64,
    pub name: String,
    pub node: String,
    pub pool: String,
    pub status: String,
    pub storage: String,
    pub content: String,
    pub plugintype: String,
    pub tags: String,
    #[serde(deserialize_with = "yes")]
    pub template: bool,
    #[serde(deserialize_with = "yes")]
    pub shared: bool,
    pub cpu: f64,
    #[serde(deserialize_with = "number")]
    pub maxcpu: i64,
    #[serde(deserialize_with = "number")]
    pub mem: i64,
    #[serde(deserialize_with = "number")]
    pub maxmem: i64,
    #[serde(deserialize_with = "number")]
    pub disk: i64,
    #[serde(deserialize_with = "number")]
    pub maxdisk: i64,
    #[serde(deserialize_with = "number")]
    pub uptime: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Node {
    pub node: String,
    pub status: String,
    pub cpu: f64,
    #[serde(deserialize_with = "number")]
    pub maxcpu: i64,
    #[serde(deserialize_with = "number")]
    pub mem: i64,
    #[serde(deserialize_with = "number")]
    pub maxmem: i64,
    #[serde(deserialize_with = "number")]
    pub disk: i64,
    #[serde(deserialize_with = "number")]
    pub maxdisk: i64,
    #[serde(deserialize_with = "number")]
    pub uptime: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Pool {
    pub poolid: String,
    pub comment: String,
    pub members: Vec<Resource>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct User {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
    #[serde(deserialize_with = "number")]
    pub enable: i64,
    #[serde(deserialize_with = "number", skip_serializing_if = "is_zero")]
    pub expire: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub firstname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lastname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keys: String,
    /// Always written, so that the last group can be taken away.
    #[serde(deserialize_with = "groups", serialize_with = "with_commas")]
    pub groups: Vec<String>,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn groups<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Value::String(s) => s
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    })
}

fn with_commas<S: serde::Serializer>(list: &[String], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&list.join(","))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SdnZone {
    pub zone: String,
    pub r#type: String,
    pub peers: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SdnVnet {
    pub vnet: String,
    pub zone: String,
    #[serde(deserialize_with = "number")]
    pub tag: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    /// `current` is the present state, not a snapshot.
    pub name: String,
    pub description: String,
    pub parent: String,
    #[serde(deserialize_with = "number")]
    pub snaptime: i64,
    #[serde(deserialize_with = "yes")]
    pub vmstate: bool,
}

/// What the guest agent says about the system.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct OsInfo {
    /// `mswindows` for Windows.
    pub id: String,
    pub name: String,
    pub pretty_name: String,
    pub version: String,
    pub version_id: String,
    pub kernel_release: String,
    pub kernel_version: String,
    pub machine: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Interface {
    pub name: String,
    pub hardware_address: String,
    pub ip_addresses: Vec<IpAddress>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct IpAddress {
    /// `ipv4` or `ipv6`.
    pub ip_address_type: String,
    pub ip_address: String,
    pub prefix: i64,
}

/// The result of a command in a VM.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ExecResult {
    #[serde(deserialize_with = "yes")]
    exited: bool,
    #[serde(rename = "exitcode")]
    pub exit_code: i64,
    pub out_data: String,
    pub err_data: String,
    pub signal: i64,
}

/// A VM as it was when it was read.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Vm {
    #[serde(skip)]
    client: Option<Proxmox>,
    #[serde(skip)]
    pub id: i64,
    #[serde(skip)]
    pub node: String,
    pub name: String,
    /// `running` or `stopped`.
    pub status: String,
    pub qmpstatus: String,
    pub lock: String,
    pub tags: String,
    #[serde(deserialize_with = "yes")]
    pub template: bool,
    #[serde(deserialize_with = "number")]
    pub uptime: i64,
    /// Every setting of the VM as Proxmox has it: `net0`, `scsi0`, `description`, `agent`…
    #[serde(skip)]
    pub config: Map<String, Value>,
}

impl Vm {
    fn client(&self) -> PveResult<&Proxmox> {
        self.client
            .as_ref()
            .ok_or_else(|| PveError::Other("this VM was not read from Proxmox".into()))
    }

    /// The address of the VM in the API, with something after it: `path("/status/start")`.
    pub fn path(&self, rest: &str) -> String {
        format!("/nodes/{}/qemu/{}{rest}", self.node, self.id)
    }

    /// On, and not paused.
    pub fn is_running(&self) -> bool {
        self.status == "running" && (self.qmpstatus.is_empty() || self.qmpstatus == "running")
    }

    /// Asks Proxmox again whether it is on.
    pub fn is_on(&self) -> PveResult<bool> {
        let now: Vm = self.client()?.get(&self.path("/status/current"))?;
        Ok(now.status == "running")
    }

    /// A setting as text; empty when it is not set.
    pub fn setting(&self, name: &str) -> String {
        match self.config.get(name) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }
    }

    /// Runs a call that starts a task, and waits for it.
    pub fn run(
        &self,
        method: Method,
        rest: &str,
        data: Option<Value>,
        max: Duration,
    ) -> PveResult<()> {
        let client = self.client()?;
        let upid: String = client.request(method, &self.path(rest), data.as_ref())?;
        client.wait(&upid, Duration::from_secs(1), max)
    }

    /// Changes settings.
    pub fn configure(&self, settings: Value) -> PveResult<()> {
        self.run(
            Method::POST,
            "/config",
            Some(settings),
            Duration::from_secs(120),
        )
    }

    /// `action` is `start`, `stop`, `shutdown`, `reboot`, `reset`, `suspend` or `resume`.
    pub fn power(&self, action: &str, options: Value, max: Duration) -> PveResult<()> {
        self.run(
            Method::POST,
            &format!("/status/{action}"),
            Some(options),
            max,
        )
    }

    pub fn delete(&self, max: Duration) -> PveResult<()> {
        self.run(Method::DELETE, "", None, max)
    }

    /// Clones the VM. `options` may have `name`, `pool`, `description`, `full`, `target`… Returns the new VM ID.
    pub fn clone_vm(&self, mut options: Value, max: Duration) -> PveResult<i64> {
        let mut tries = 15;
        loop {
            let id = self.client()?.next_id()?;
            options["newid"] = id.into();
            tries -= 1;
            match self.run(Method::POST, "/clone", Some(options.clone()), max) {
                Ok(()) => return Ok(id),
                // A deploy has taken the free ID first
                Err(e) if tries > 0 && e.is_id_taken(id) => {
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(e) => return Err(e),
            }
        }
    }

    pub fn snapshots(&self) -> PveResult<Vec<Snapshot>> {
        self.client()?.get(&self.path("/snapshot"))
    }

    /// `ram` also keeps what the VM has in its memory.
    pub fn take_snapshot(
        &self,
        name: &str,
        description: &str,
        ram: bool,
        max: Duration,
    ) -> PveResult<()> {
        let data = json!({"snapname": name, "description": description, "vmstate": i32::from(ram)});
        self.run(Method::POST, "/snapshot", Some(data), max)
    }

    pub fn rollback(&self, snapshot: &str, max: Duration) -> PveResult<()> {
        self.run(
            Method::POST,
            &format!("/snapshot/{snapshot}/rollback"),
            None,
            max,
        )
    }

    pub fn delete_snapshot(&self, snapshot: &str, max: Duration) -> PveResult<()> {
        self.run(Method::DELETE, &format!("/snapshot/{snapshot}"), None, max)
    }

    pub fn os_info(&self) -> PveResult<OsInfo> {
        self.agent("get-osinfo")
    }

    /// The network interfaces, without `lo`.
    pub fn interfaces(&self) -> PveResult<Vec<Interface>> {
        let mut all: Vec<Interface> = self.agent("network-get-interfaces")?;
        all.retain(|i| i.name != "lo");
        Ok(all)
    }

    fn agent<T: DeserializeOwned>(&self, question: &str) -> PveResult<T> {
        #[derive(Deserialize)]
        struct Answer<T> {
            result: T,
        }
        self.client()?
            .get::<Answer<T>>(&self.path(&format!("/agent/{question}")))
            .map(|a| a.result)
    }

    /// Writes a small file in the VM through the guest agent.
    pub fn write_file(&self, path: &str, content: &str) -> PveResult<()> {
        let data = json!({"file": path, "content": content});
        self.client()?
            .post::<Value>(&self.path("/agent/file-write"), data)
            .map(drop)
    }

    /// Runs a program in the VM through the guest agent, and waits for its end.
    pub fn exec(&self, command: &[&str], max: Duration) -> PveResult<ExecResult> {
        #[derive(Deserialize)]
        struct Started {
            pid: i64,
        }
        let client = self.client()?;
        let data = json!({"command": command, "input-data": ""});
        let started: Started = client.post(&self.path("/agent/exec"), data)?;
        let end = Instant::now() + max;
        let mut answered = Instant::now();
        loop {
            let path = self.path(&format!("/agent/exec-status?pid={}", started.pid));
            match client.get::<ExecResult>(&path) {
                Ok(result) if result.exited => return Ok(result),
                Ok(_) => answered = Instant::now(),
                // A busy VM does not always answer in the few seconds that Proxmox waits
                Err(e)
                    if (e.is_agent_timeout() || e.is_agent_off())
                        && answered.elapsed() < Duration::from_secs(60) => {}
                Err(e) => return Err(e),
            }
            if Instant::now() > end {
                return Err(PveError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// Gives the same answers in this order, and returns the requests.
    fn server(answers: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            answers
                .into_iter()
                .map(|answer| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut request, mut length) = (String::new(), 0);
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap();
                        }
                        if line == "\r\n" {
                            break;
                        }
                        request += &line;
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    stream.write_all(answer.as_bytes()).unwrap();
                    request + &String::from_utf8(body).unwrap()
                })
                .collect()
        });
        (url, thread)
    }

    fn answer(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    const UPID: &str = "UPID:pve:0000:0000:0000:qmstop:101:root@pam:";

    #[test]
    fn errors_have_the_text_of_the_status_line() {
        let (url, thread) = server(vec![
            answer("500 pool 'X' does not exist", r#"{"data":null}"#),
            answer(
                "400 Parameter verification failed.",
                r#"{"data":null,"errors":{"vmid":"bad"}}"#,
            ),
            answer("401 No ticket", ""),
            answer("500 unable to open file - No such file or directory", ""),
        ]);
        let p = Proxmox::with_token(&url, true, "root@pam!t", "secret");
        let e = p.pool("X", "qemu").unwrap_err();
        assert_eq!(e.to_string(), "500 pool 'X' does not exist");
        assert!(e.is_not_found());
        let e = p.nodes().unwrap_err();
        assert_eq!(
            e.to_string(),
            r#"bad request: 400 Parameter verification failed. - {"vmid":"bad"}"#
        );
        assert_eq!(
            p.nodes().unwrap_err().to_string(),
            "not authorized to access endpoint: 401 No ticket"
        );
        assert!(!p.nodes().unwrap_err().is_not_found());
        let requests = thread.join().unwrap();
        assert!(requests[0].starts_with("GET /api2/json/pools/?poolid=X&type=qemu "));
        assert!(requests[0].contains("authorization: PVEAPIToken=root@pam!t=secret"));
    }

    #[test]
    fn waits_for_tasks() {
        let vm = r#"{"data":{"name":"a","status":"running","vmid":"101","template":""}}"#;
        let (url, thread) = server(vec![
            answer("200 OK", vm),
            answer("200 OK", r#"{"data":{"net0":"virtio=AA","cores":2}}"#),
            answer("200 OK", &format!(r#"{{"data":"{UPID}"}}"#)),
            answer("200 OK", r#"{"data":{"status":"running"}}"#),
            answer(
                "200 OK",
                r#"{"data":{"status":"stopped","exitstatus":"got timeout"}}"#,
            ),
        ]);
        let p = Proxmox::with_token(&url, true, "t", "s");
        let vm = p.vm("pve", 101).unwrap();
        assert!(vm.is_running() && !vm.template);
        assert_eq!(
            (vm.setting("net0"), vm.setting("cores"), vm.setting("x")),
            ("virtio=AA".into(), "2".into(), "".into())
        );
        let e = vm
            .power("stop", json!({}), Duration::from_secs(9))
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            format!("task {UPID} (qmstop 101 on pve) failed: got timeout")
        );
        assert!(
            thread.join().unwrap()[2]
                .starts_with("POST /api2/json/nodes/pve/qemu/101/status/stop ")
        );
    }

    #[test]
    fn a_clone_takes_another_id_when_it_must() {
        let task = format!(r#"{{"data":"{UPID}"}}"#);
        let ended = |status: &str| {
            let body = format!(r#"{{"data":{{"status":"stopped","exitstatus":"{status}"}}}}"#);
            answer("200 OK", &body)
        };
        let (url, thread) = server(vec![
            answer("200 OK", r#"{"data":{"name":"a"}}"#),
            answer("200 OK", r#"{"data":{}}"#),
            answer("200 OK", r#"{"data":"100"}"#),
            answer(
                "500 unable to create VM 100: config file already exists",
                "",
            ),
            answer("200 OK", r#"{"data":"101"}"#),
            answer("200 OK", &task),
            ended("VM 101 already exists on node 'pve'"),
            answer("200 OK", r#"{"data":"102"}"#),
            answer("200 OK", &task),
            ended("OK"),
            answer("200 OK", r#"{"data":"103"}"#),
            answer("200 OK", &task),
            ended("disk full"),
        ]);
        let p = Proxmox::with_token(&url, true, "t", "s");
        let vm = p.vm("pve", 9).unwrap();
        let clone = || vm.clone_vm(json!({"name": "b"}), Duration::from_secs(9));
        assert_eq!(clone().unwrap(), 102);
        assert!(clone().unwrap_err().to_string().contains("disk full"));
        let requests = thread.join().unwrap();
        assert!(requests[8].contains(r#""newid":102"#), "{}", requests[8]);
    }

    #[test]
    fn a_busy_vm_may_miss_a_question() {
        let vm = r#"{"data":{"name":"a","status":"running","vmid":"101"}}"#;
        let (url, thread) = server(vec![
            answer("200 OK", vm),
            answer("200 OK", r#"{"data":{}}"#),
            answer("200 OK", r#"{"data":{"pid":5}}"#),
            answer(
                "500 VM 101 qga command 'guest-exec-status' failed - got timeout",
                "",
            ),
            answer(
                "200 OK",
                r#"{"data":{"exited":1,"exitcode":0,"out-data":"hi"}}"#,
            ),
            answer("200 OK", r#"{"data":{"pid":6}}"#),
            answer("500 QEMU guest agent is not running", ""),
            answer("500 VM 101 is not running", ""),
        ]);
        let p = Proxmox::with_token(&url, true, "t", "s");
        let vm = p.vm("pve", 101).unwrap();
        vm.exec(&["x"], Duration::from_secs(9)).unwrap();
        let e = vm.exec(&["x"], Duration::from_secs(9)).unwrap_err();
        assert!(e.to_string().contains("VM 101 is not running"));
        thread.join().unwrap();
    }

    #[test]
    fn uploads_files() {
        let (url, thread) = server(vec![answer("200 OK", r#"{"data":"UPID"}"#)]);
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&b"iso".repeat(200_000)).unwrap();
        std::io::Seek::rewind(&mut file).unwrap();
        let p = Proxmox::with_token(&url, true, "t", "s");
        let fields = [("content", "iso"), ("checksum", "1")];
        let upid: String = p.upload("/upload", &fields, "a.iso", file).unwrap();
        assert_eq!(upid, "UPID");
        let request = thread.join().unwrap().remove(0);
        assert!(!request.to_lowercase().contains("transfer-encoding"));
        assert!(request.contains("name=\"content\"\r\n\r\niso\r\n"));
        assert!(request.contains("name=\"filename\"; filename=\"a.iso\"\r\n"));
        assert!(request.contains(&"iso".repeat(200_000)) && request.ends_with("--\r\n"));
    }

    #[test]
    fn signs_in_with_a_password_once() {
        let ok = || answer("200 OK", r#"{"data":[]}"#);
        let ticket = answer(
            "200 OK",
            r#"{"data":{"ticket":"T","CSRFPreventionToken":"C"}}"#,
        );
        let (url, thread) = server(vec![ticket, ok(), ok()]);
        let p = Proxmox::with_password(&url, true, "jd@pam", "pw");
        p.nodes().unwrap();
        p.nodes().unwrap();
        let requests = thread.join().unwrap();
        assert!(requests[0].contains(r#""username":"jd@pam""#));
        assert!(requests[2].contains("cookie: PVEAuthCookie=T"));
    }

    #[test]
    fn users_are_written_as_they_were_read() {
        let text = r#"{"enable":1,"groups":["a","b"],"comment":"c","tokens":{}}"#;
        let mut u: User = serde_json::from_str(text).unwrap();
        u.groups.clear();
        assert_eq!(
            serde_json::to_value(&u).unwrap(),
            json!({"enable": 1, "groups": "", "comment": "c"})
        );
    }
}
