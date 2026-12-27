//! Requests to the Lanista server.

use std::fmt::Write as _;
use std::io::{IsTerminal, Read, Write as _};
use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use ureq::http;
use ureq::tls::{RootCerts, TlsConfig};
use url::Url;

use crate::{debug, error, log, root, utils};

/// The server answered with an error, which has been printed.
#[derive(Debug)]
pub struct Rejected;

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Request failed")
    }
}

impl std::error::Error for Rejected {}

pub enum Body<'a> {
    None,
    /// With its content type.
    Data(&'a str, Vec<u8>),
    /// The content type has the line between the parts in it.
    Form(String, Vec<u8>),
}

impl Body<'_> {
    fn parts(&self) -> Option<(&str, &[u8])> {
        match self {
            Body::None => None,
            Body::Data(kind, data) => Some((kind, data)),
            Body::Form(kind, data) => Some((kind, data)),
        }
    }
}

/// An answer, whatever its status.
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).trim().to_owned()
    }

    fn status_line(&self) -> String {
        let name = http::StatusCode::from_u16(self.status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or_default();
        format!("{} {name}", self.status)
    }

    /// The body of a good answer. For others, prints what went wrong.
    pub fn check(self) -> Result<Vec<u8>> {
        match self.status {
            200..=299 => return Ok(self.body),
            400 | 403 | 404 | 409 | 413 => print_error(&self.text())?,
            401 => {
                error!("Error with request. Check your API key with --verbose");
                print_error(&self.text())?;
            }
            500 | 502 => {
                error!("Error from server!");
                print_error(&self.text())?;
            }
            _ => {
                error!("The server answered {}", self.status_line());
                print_error(&self.text())?;
            }
        }
        Err(Rejected.into())
    }
}

/// What to tell the user about an answer that is an error: {"error": "..."} or, for records, {"message": "..."}.
fn error_text(body: &str) -> Result<String> {
    if body == "Client sent an HTTP request to an HTTPS server." {
        return Ok(
            "Your Lanista server is using HTTPS. Make sure your URL includes 'https://'".to_owned(),
        );
    }
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(value @ (serde_json::Value::Object(_) | serde_json::Value::Null)) => {
            let field = |name: &str| {
                value
                    .get(name)
                    .and_then(|text| text.as_str())
                    .unwrap_or_default()
            };
            Ok(match field("message") {
                "" => field("error").to_owned(),
                "Something went wrong while processing your request." => {
                    "Check the logs of the Lanista server for crash details".to_owned()
                }
                message => message.to_owned(),
            })
        }
        _ => bail!(
            "{body}\nCheck the IP/hostname and port in the URL provided to lanista to ensure it is correct."
        ),
    }
}

fn print_error(body: &str) -> Result<()> {
    error!("{}", error_text(body)?);
    Ok(())
}

/// What the server said in this run.
pub static SERVER_VERSION: OnceLock<String> = OnceLock::new();

pub struct Client {
    base: String,
    api_key: String,
    /// Of a sign-in with a password, instead of the key.
    token: String,
    proxy: String,
    verify: bool,
    timeout: Option<Duration>,
}

impl Client {
    pub fn new(url: &str, api_key: &str, proxy: &str, verify: bool) -> Result<Self> {
        if api_key.is_empty() {
            bail!("No API key provided to InitClient");
        }
        let mut client = Self::without_key(url, proxy, verify);
        client.api_key = api_key.to_owned();
        Ok(client)
    }

    /// For the few calls that need no sign-in.
    pub fn without_key(url: &str, proxy: &str, verify: bool) -> Self {
        debug!("Endpoint URL:  {url}");
        if !proxy.is_empty() {
            debug!("Endpoint Proxy:  {}", without_password(proxy));
        }
        if !verify {
            debug!("Endpoint SSL Verify:  {verify}");
        }
        Client {
            base: url.trim_end_matches('/').to_owned(),
            api_key: String::new(),
            token: String::new(),
            proxy: proxy.to_owned(),
            verify,
            timeout: None,
        }
    }

    pub fn with_token(mut self, token: &str) -> Self {
        self.token = token.to_owned();
        self
    }

    /// Requests that take longer fail.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sends one request and returns whatever the server answers. The path starts with /api/, or is one below /api/v2.
    pub fn send(&self, method: &str, path: &str, body: &Body) -> Result<Reply> {
        let mut data = vec![];
        let mut reply = self.open(method, path, body)?;
        reply
            .body
            .read_to_end(&mut data)
            .with_context(|| format!("{} {path}", title(method)))?;
        let reply = Reply {
            status: reply.status,
            body: data,
        };
        if log::verbose() {
            log_response(&reply);
        }
        Ok(reply)
    }

    fn open(&self, method: &str, path: &str, body: &Body) -> Result<OpenReply> {
        let path = if path.starts_with("/api/") {
            path.to_owned()
        } else {
            format!("/api/v2{path}")
        };
        let address = format!("{}{path}", self.base);
        let url = parse_url(&address)
            .map_err(|text| anyhow!(text.replace("{method}", &title(method))))?;
        let mut request = http::Request::builder()
            .method(method)
            .uri(url.as_str())
            .header("Accept", "application/json")
            .header(
                "User-Agent",
                format!("lanista-client/{}", root::full_version()),
            );
        if !self.api_key.is_empty() {
            request = request.header("X-API-KEY", &self.api_key);
        }
        if !self.token.is_empty() {
            request = request.header("Authorization", &self.token);
        }
        if let Some((kind, _)) = body.parts() {
            request = request.header("Content-Type", kind);
        }
        if log::verbose() {
            log_request(&request, &url, body);
        }
        let started = Instant::now();
        let agent = agent(&url, &self.proxy, self.verify, self.timeout)?;
        let sent = match body.parts() {
            None if method == "GET" => request
                .body(())
                .map_err(ureq::Error::from)
                .and_then(|r| agent.run(r)),
            data => request
                .body(data.map_or(vec![], |(_, data)| data.to_vec()))
                .map_err(ureq::Error::from)
                .and_then(|r| agent.run(r)),
        };
        let answer = sent.map_err(|e| {
            anyhow!(
                "{} \"{url}\": {}",
                title(method),
                network_error(&e, &url, &self.proxy)
            )
        })?;
        debug!("The server answered after {:?}", started.elapsed());
        let (parts, body) = answer.into_parts();
        if let Some(version) = parts.headers.get("x-lanista-version") {
            let _ = SERVER_VERSION.set(version.to_str().unwrap_or_default().to_owned());
        }
        Ok(OpenReply {
            status: parts.status.as_u16(),
            body: Box::new(body.into_reader()),
        })
    }

    fn request(&self, method: &str, path: &str, body: &Body) -> Result<Vec<u8>> {
        let spinner = Spinner::start();
        let reply = self.send(method, path, body);
        drop(spinner);
        reply?.check()
    }

    pub fn get(&self, path: &str) -> Result<Vec<u8>> {
        self.request("GET", path, &Body::None)
    }

    pub fn delete(&self, path: &str) -> Result<Vec<u8>> {
        self.request("DELETE", path, &Body::None)
    }

    pub fn delete_with(&self, path: &str, body: &impl Serialize) -> Result<Vec<u8>> {
        self.request("DELETE", path, &json(body)?)
    }

    pub fn post(&self, path: &str, body: &impl Serialize) -> Result<Vec<u8>> {
        self.request("POST", path, &json(body)?)
    }

    /// A POST or PUT for calls that take nothing.
    pub fn send_empty(&self, method: &str, path: &str) -> Result<Vec<u8>> {
        self.request(method, path, &Body::None)
    }

    pub fn put(&self, path: &str, body: &impl Serialize) -> Result<Vec<u8>> {
        self.request("PUT", path, &json(body)?)
    }

    pub fn patch(&self, path: &str, body: &impl Serialize) -> Result<Vec<u8>> {
        self.request("PATCH", path, &json(body)?)
    }

    /// Uploads a file as a form, with other fields.
    pub fn upload(
        &self,
        method: &str,
        path: &str,
        file: &Upload,
        fields: &[(&str, &str)],
    ) -> Result<Vec<u8>> {
        let (kind, data) = multipart(Some(file), fields, &boundary());
        self.request(method, path, &Body::Data(&kind, data))
    }

    /// Downloads to a file. An existing one is only replaced once everything has arrived.
    pub fn download(&self, path: &str, to: impl AsRef<Path>) -> Result<()> {
        let to = to.as_ref();
        let _spinner = Spinner::start();
        let dir = to
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        let mut file = tempfile::Builder::new()
            .prefix(&format!("{name}.part-"))
            .tempfile_in(dir)
            .map_err(|e| {
                anyhow!(
                    "open {}: {}",
                    to.display(),
                    utils::os_error(
                        e.get_ref()
                            .and_then(|e| e.source())
                            .and_then(|e| e.downcast_ref())
                            .unwrap_or(&e)
                    )
                )
            })?;
        let mut reply = self.open("GET", path, &Body::None)?;
        if !(200..300).contains(&reply.status) {
            let mut body = vec![];
            reply.body.read_to_end(&mut body)?;
            drop(_spinner);
            Reply {
                status: reply.status,
                body,
            }
            .check()?;
            return Ok(());
        }
        std::io::copy(&mut reply.body, &mut file)?;
        file.persist(to)
            .map_err(|e| utils::file_error("rename", to, &e.error))?;
        Ok(())
    }

    /// The internal ID of a record, found by a field that users know, such as its rangeID.
    pub fn record_id(&self, collection: &str, field: &str, value: &str) -> Result<String> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Found {
            items: Vec<Record>,
        }
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Record {
            id: String,
        }
        let filter = format!("{field} = \"{}\"", value.replace('"', "\\\""));
        let path = utils::with_param(
            &format!("/api/collections/{collection}/records?perPage=1"),
            "filter",
            filter,
        );
        let body = self.get(&path).map_err(|e| {
            if !e.is::<Rejected>() {
                return e;
            }
            anyhow!(
                "error looking up {collection} record by {field}={}",
                crate::cli::quote(value)
            )
        })?;
        let found: Found =
            utils::decode(&body).with_context(|| format!("decode {collection} lookup response"))?;
        let record = found.items.into_iter().next();
        record
            .map(|r| r.id)
            .ok_or_else(|| anyhow!("{collection} {} not found", crate::cli::quote(value)))
    }
}

struct OpenReply {
    status: u16,
    body: Box<dyn Read>,
}

/// A file to upload.
pub struct Upload<'a> {
    /// The name of the form field.
    pub field: &'a str,
    pub name: &'a str,
    pub data: &'a [u8],
}

fn json(body: &impl Serialize) -> Result<Body<'static>> {
    Ok(Body::Data("application/json", serde_json::to_vec(body)?))
}

fn title(method: &str) -> String {
    method[..1].to_owned() + &method[1..].to_lowercase()
}

fn parse_url(address: &str) -> Result<Url, String> {
    match Url::parse(address) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => Ok(url),
        Ok(url) if address.starts_with(&format!("{}://", url.scheme())) => Err(format!(
            "{{method}} \"{address}\": unsupported protocol scheme \"{}\"",
            url.scheme()
        )),
        Err(url::ParseError::RelativeUrlWithoutBase)
            if !address.split('/').next().unwrap_or_default().contains(':') =>
        {
            Err(format!(
                "{{method}} \"{address}\": unsupported protocol scheme \"\""
            ))
        }
        Ok(_) | Err(url::ParseError::RelativeUrlWithoutBase) => Err(format!(
            "parse \"{address}\": first path segment in URL cannot contain colon"
        )),
        Err(e) => Err(format!("parse \"{address}\": {e}")),
    }
}

/// A form and its content type.
fn multipart(file: Option<&Upload>, fields: &[(&str, &str)], boundary: &str) -> (String, Vec<u8>) {
    let quote = |text: &str| {
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    let mut form = String::new();
    for (name, value) in fields {
        let _ = write!(
            form,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{value}\r\n",
            quote(name)
        );
    }
    let mut data = form.into_bytes();
    if let Some(file) = file {
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n",
            quote(file.field),
            quote(file.name)
        );
        data.extend([head.as_bytes(), file.data, b"\r\n"].concat());
    }
    data.extend(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), data)
}

/// A form with some fields, and a file if there is one.
pub fn form(file: Option<&Upload>, fields: &[(&str, &str)]) -> Body<'static> {
    let (kind, data) = multipart(file, fields, &boundary());
    Body::Form(kind, data)
}

/// A line that does not occur in the uploaded file.
fn boundary() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..3).fold("lanista-".to_owned(), |text, n| {
        format!("{text}{:016x}", RandomState::new().hash_one(n))
    })
}

/// "Deprecated" because it cannot do post-quantum key exchange. The other library needs a C compiler and more to build.
#[allow(deprecated)]
fn ring() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Prepares a connection. The certificate is only checked with `verify`, by the rules and certificates of the system.
pub fn agent(
    url: &Url,
    proxy: &str,
    verify: bool,
    timeout: Option<Duration>,
) -> Result<ureq::Agent> {
    let proxy = if proxy.is_empty() {
        proxy_from_environment(url, |name| std::env::var(name).ok())
    } else {
        Some(proxy.to_owned())
    };
    let proxy = proxy
        .map(|p| ureq::Proxy::new(&p).map_err(|_| anyhow!("invalid proxy URL {p:?}")))
        .transpose()?;
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(ring()))
        .root_certs(RootCerts::PlatformVerifier)
        .disable_verification(!verify)
        .build();
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .allow_non_standard_methods(true) // a DELETE with a body
        .proxy(proxy)
        .tls_config(tls)
        .timeout_global(timeout)
        .build();
    Ok(config.new_agent())
}

/// The proxy that HTTPS_PROXY or HTTP_PROXY name for this address, unless NO_PROXY excludes it.
fn proxy_from_environment(url: &Url, env: impl Fn(&str) -> Option<String>) -> Option<String> {
    let get = |name: &str| {
        let value = env(name).filter(|value| !value.is_empty());
        value.or_else(|| env(&name.to_lowercase()).filter(|value| !value.is_empty()))
    };
    let proxy = get(if url.scheme() == "https" {
        "HTTPS_PROXY"
    } else {
        "HTTP_PROXY"
    })?;
    let host = url.host_str()?.trim_matches(['[', ']']).to_lowercase();
    let address: Option<IpAddr> = host.parse().ok();
    if host == "localhost" || address.is_some_and(|ip| ip.is_loopback()) {
        return None;
    }
    let port = url.port_or_known_default().unwrap_or_default().to_string();
    let excluded = get("NO_PROXY")
        .unwrap_or_default()
        .to_lowercase()
        .split(',')
        .map(str::trim)
        .any(|rule| {
            let (name, rule_port) = match rule.rsplit_once(':') {
                Some((name, port)) if !name.contains(':') => (name, Some(port)),
                _ => (rule, None),
            };
            if name.is_empty() || rule_port.is_some_and(|p| p != port) {
                return false;
            }
            if name == "*" {
                return true;
            }
            if let (Some(ip), Some((net, bits))) = (address, name.split_once('/')) {
                return net
                    .parse()
                    .is_ok_and(|net| in_network(ip, net, bits.parse().unwrap_or(128)));
            }
            let name = name.strip_prefix('*').unwrap_or(name);
            host == name
                || host
                    .strip_suffix(name.trim_start_matches('.'))
                    .is_some_and(|rest| rest.ends_with('.'))
        });
    (!excluded).then_some(proxy)
}

fn in_network(ip: IpAddr, net: IpAddr, bits: u32) -> bool {
    match (ip, net) {
        (IpAddr::V4(ip), IpAddr::V4(net)) => {
            let mask = u32::MAX.checked_shl(32 - bits.min(32)).unwrap_or(0);
            ip.to_bits() & mask == net.to_bits() & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(net)) => {
            let mask = u128::MAX.checked_shl(128 - bits.min(128)).unwrap_or(0);
            ip.to_bits() & mask == net.to_bits() & mask
        }
        _ => false,
    }
}

/// Why no answer came.
pub fn network_error(error: &ureq::Error, url: &Url, proxy: &str) -> String {
    let target = Url::parse(proxy).ok().unwrap_or_else(|| url.clone());
    let host = target.host_str().unwrap_or_default().to_owned();
    let port = target.port_or_known_default().unwrap_or(0);
    let address = || {
        let name = host.trim_matches(['[', ']']);
        let found = (name, port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut all| all.next());
        found.map_or(format!("{host}:{port}"), |address| address.to_string())
    };
    let prefix = if proxy.is_empty() {
        ""
    } else {
        "proxyconnect tcp: "
    };
    match error {
        ureq::Error::HostNotFound => format!("{prefix}dial tcp: lookup {host}: no such host"),
        ureq::Error::Timeout(_) => {
            "context deadline exceeded (Client.Timeout exceeded while awaiting headers)".to_owned()
        }
        ureq::Error::Rustls(e) => tls_error(e),
        ureq::Error::Io(e) => match e.get_ref().and_then(|e| e.downcast_ref()) {
            Some(tls) => tls_error(tls),
            None if e.kind() == std::io::ErrorKind::UnexpectedEof => "EOF".to_owned(),
            None if e.kind() == std::io::ErrorKind::ConnectionReset => {
                format!("{prefix}read tcp {}: {}", address(), utils::os_error(e))
            }
            None if e.raw_os_error().is_some() => {
                format!(
                    "{prefix}dial tcp {}: connect: {}",
                    address(),
                    utils::os_error(e)
                )
            }
            None => e.to_string(),
        },
        other => other.to_string(),
    }
}

fn tls_error(error: &rustls::Error) -> String {
    match error {
        rustls::Error::InvalidMessage(_) => {
            "http: server gave HTTP response to HTTPS client".to_owned()
        }
        rustls::Error::InvalidCertificate(why) => {
            use rustls::CertificateError::{Expired, NotValidForName, UnknownIssuer};
            let why = match why {
                UnknownIssuer => "certificate signed by unknown authority".to_owned(),
                // What the checks say about most certificates that somebody signed with their own key
                other if other.to_string().contains("CaUsedAsEndEntity") => {
                    "certificate signed by unknown authority".to_owned()
                }
                Expired => "certificate has expired or is not yet valid".to_owned(),
                NotValidForName => "certificate is not valid for this name".to_owned(),
                other => other.to_string(),
            };
            format!("tls: failed to verify certificate: x509: {why}")
        }
        other => format!("tls: {other}"),
    }
}

/// The API key with only as much as is needed to recognize it.
fn masked(key: &str) -> String {
    let Some((user, secret)) = key.split_once('.').filter(|_| key.len() > 4) else {
        return "API Key not set".to_owned();
    };
    if secret.contains('.') || !secret.is_ascii() || secret.len() < 10 {
        return format!("{user}.***Less than 10 characters?***");
    }
    format!(
        "{user}.{}***REDACTED***{}",
        &secret[..3],
        &secret[secret.len() - 3..]
    )
}

/// An address without the password in it.
pub fn without_password(address: &str) -> String {
    match Url::parse(address) {
        Ok(mut url) if url.password().is_some() => {
            let _ = url.set_password(Some("REDACTED"));
            url.into()
        }
        _ => address.to_owned(),
    }
}

/// Hides passwords, keys and what contains them, by the names of the fields.
fn hide_secrets(value: &mut serde_json::Value) {
    const SECRET: [&str; 11] = [
        "pass",
        "secret",
        "token",
        "key",
        "ticket",
        "credential",
        "wireguardconfig",
        "rdpfile",
        "command", // `tailscale up` with its key
        "invite",  // whoever has it can get an account
        "link",
    ];
    match value {
        serde_json::Value::Object(fields) => {
            for (name, field) in fields {
                let name = name.to_lowercase();
                match field {
                    serde_json::Value::String(text) if SECRET.iter().any(|s| name.contains(s)) => {
                        if !text.is_empty() {
                            *text = "***REDACTED***".to_owned();
                        }
                    }
                    field => hide_secrets(field),
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(hide_secrets),
        _ => {}
    }
}

fn readable(kind: &str, body: &[u8]) -> String {
    if kind.starts_with("multipart/") || kind == "application/octet-stream" {
        return format!("***** {} BYTES *****", body.len());
    }
    if body.is_empty() {
        return "***** NO CONTENT *****".to_owned();
    }
    let pretty = serde_json::from_slice::<serde_json::Value>(body).and_then(|mut value| {
        hide_secrets(&mut value);
        serde_json::to_string_pretty(&value)
    });
    pretty.unwrap_or_else(|_| String::from_utf8_lossy(body).into_owned())
}

fn log_request(request: &http::request::Builder, url: &Url, body: &Body) {
    let mut text = "=".repeat(78) + "\n~~~ REQUEST ~~~\n";
    let query = url
        .query()
        .map_or(String::new(), |query| format!("?{query}"));
    let method = request.method_ref().map_or("", |method| method.as_str());
    let _ = write!(
        text,
        "{method}  {}{query}\nHOST   : {}\nHEADERS:\n",
        url.path(),
        url.authority()
    );
    for (name, value) in request.headers_ref().into_iter().flatten() {
        let value = String::from_utf8_lossy(value.as_bytes());
        let value = if name == "x-api-key" {
            masked(&value)
        } else if name == "authorization" {
            "***REDACTED***".to_owned()
        } else {
            value.into_owned()
        };
        let _ = writeln!(text, "\t{name}: {value}");
    }
    let (kind, data) = body.parts().unwrap_or_default();
    let body = readable(kind, data);
    log::stderr(&format!("{text}BODY   :\n{body}\n{}\n", "-".repeat(78)));
}

fn log_response(reply: &Reply) {
    let body = readable("", &reply.body);
    log::stderr(&format!(
        "~~~ RESPONSE ~~~\nSTATUS       : {}\nBODY         :\n{body}\n{}\n",
        reply.status_line(),
        "=".repeat(78)
    ));
}

/// Shows that something happens, while waiting for the server. Only in a terminal.
pub struct Spinner {
    stop: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Spinner {
    pub fn start() -> Self {
        if !std::io::stdout().is_terminal() {
            return Spinner { stop: None };
        }
        let (stop, stopped) = channel();
        let thread = std::thread::spawn(move || {
            for sign in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle() {
                let mut out = std::io::stdout().lock();
                let _ = write!(out, "\r\x1b[K\r{sign} Waiting for server...")
                    .and_then(|()| out.flush());
                drop(out);
                if stopped.recv_timeout(Duration::from_millis(100))
                    != Err(RecvTimeoutError::Timeout)
                {
                    break;
                }
            }
            let mut out = std::io::stdout().lock();
            let _ = write!(out, "\r\x1b[K").and_then(|()| out.flush());
        });
        Spinner {
            stop: Some((stop, thread)),
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        if let Some((stop, thread)) = self.stop.take() {
            drop(stop);
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use serde_json::json;

    fn client(url: &str) -> Client {
        Client::new(url, "JD.secret", "", false).unwrap()
    }

    #[test]
    fn requests() {
        let url = testing::serve(|r| {
            assert!(
                r.headers
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case("x-api-key: JD.secret")),
                "{:?}",
                r.headers
            );
            (
                200,
                format!(
                    "{} {} {}",
                    r.method,
                    r.path,
                    String::from_utf8_lossy(&r.body)
                )
                .into_bytes(),
            )
        });
        let client = client(&format!("{url}/"));
        let text = |body: Result<Vec<u8>>| String::from_utf8(body.unwrap()).unwrap();
        assert_eq!(text(client.get("/range?a=b")), "GET /api/v2/range?a=b ");
        assert_eq!(
            text(client.delete_with("/api/x", &[1])),
            "DELETE /api/x [1]"
        );
        assert_eq!(text(client.post("/x y", &"a")), "POST /api/v2/x%20y \"a\"");
        assert_eq!(text(client.send_empty("POST", "/x")), "POST /api/v2/x ");
        assert_eq!(text(client.delete("/x")), "DELETE /api/v2/x ");
        let file = Upload {
            field: "file",
            name: "a\"b",
            data: b"\0data",
        };
        let form = text(client.upload("PUT", "/x", &file, &[("force", "true")]));
        assert!(form.starts_with("PUT /api/v2/x --lanista-"), "{form}");
        for part in [
            "name=\"force\"\r\n\r\ntrue\r\n",
            "name=\"file\"; filename=\"a\\\"b\"\r\n",
            "\r\n\r\n\0data\r\n--lanista-",
        ] {
            assert!(form.contains(part), "{form}");
        }
    }

    #[test]
    fn downloads() {
        let url = testing::serve(|r| {
            if r.path.ends_with("good") {
                (200, b"zip".to_vec())
            } else {
                (404, br#"{"error":"no"}"#.to_vec())
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.zip");
        client(&url).download("/good", &path).unwrap();
        assert!(
            client(&url)
                .download("/bad", &path)
                .unwrap_err()
                .is::<Rejected>()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"zip");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let error = client(&url)
            .download("/good", dir.path().join("none/x"))
            .unwrap_err()
            .to_string();
        assert!(error.ends_with("no such file or directory"), "{error}");
    }

    #[test]
    fn record_ids() {
        let url = testing::serve(|r| {
            assert!(
                r.path.starts_with(
                    "/api/collections/ranges/records?perPage=1&filter=rangeID%20%3D%20%22"
                ),
                "{}",
                r.path
            );
            (
                200,
                if r.path.contains("R1") {
                    br#"{"items":[{"id":"abc"}]}"#.to_vec()
                } else {
                    br#"{"items":[]}"#.to_vec()
                },
            )
        });
        assert_eq!(
            client(&url).record_id("ranges", "rangeID", "R1").unwrap(),
            "abc"
        );
        assert_eq!(
            client(&url)
                .record_id("ranges", "rangeID", "R2")
                .unwrap_err()
                .to_string(),
            "ranges \"R2\" not found"
        );
    }

    #[test]
    fn errors_of_the_server() {
        for (body, want) in [
            (r#"{"error":"no range"}"#, "no range"),
            (
                r#"{"data":{},"message":"Not allowed.","status":403}"#,
                "Not allowed.",
            ),
            (r#"{"code":400,"message":"Bad."}"#, "Bad."),
            ("{}", ""),
            (
                "Client sent an HTTP request to an HTTPS server.",
                "Your Lanista server is using HTTPS. Make sure your URL includes 'https://'",
            ),
        ] {
            assert_eq!(error_text(body).unwrap(), want);
        }
        assert!(
            error_text("<html>")
                .unwrap_err()
                .to_string()
                .starts_with("<html>\nCheck the IP/hostname")
        );
        for status in [301, 400, 401, 404, 429, 500, 503] {
            let reply = Reply {
                status,
                body: b"{}".to_vec(),
            };
            assert!(reply.check().unwrap_err().is::<Rejected>());
        }
    }

    #[test]
    fn network_errors() {
        let error = client("http://127.0.0.1:1")
            .get("/x")
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            "Get \"http://127.0.0.1:1/api/v2/x\": dial tcp 127.0.0.1:1: connect: connection refused"
        );
        for (url, want) in [
            (
                "127.0.0.1:1",
                "parse \"127.0.0.1:1/api/v2/x\": first path segment in URL cannot contain colon",
            ),
            (
                "foo",
                "Get \"foo/api/v2/x\": unsupported protocol scheme \"\"",
            ),
            (
                "ftp://foo",
                "Get \"ftp://foo/api/v2/x\": unsupported protocol scheme \"ftp\"",
            ),
        ] {
            assert_eq!(client(url).get("/x").unwrap_err().to_string(), want);
        }
        let plain = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("https://{}", plain.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut stream = plain.accept().unwrap().0;
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        });
        let error = client(&address).get("/x").unwrap_err().to_string();
        assert!(
            error.ends_with("http: server gave HTTP response to HTTPS client"),
            "{error}"
        );
    }

    #[test]
    fn proxies() {
        let find = |url: &str, no_proxy: &str| {
            let env = |name: &str| match name {
                "https_proxy" => Some("http://p:1".to_owned()),
                "NO_PROXY" => Some(no_proxy.to_owned()),
                _ => None,
            };
            proxy_from_environment(&Url::parse(url).unwrap(), env).is_some()
        };
        assert!(find("https://lab.example:8080", ""));
        assert!(find(
            "https://lab.example:8080",
            "other.example, lab.example:443, ab.example,10.0.0.0/8"
        ));
        for no_proxy in [
            "*",
            "example",
            ".example",
            "lab.example:8080",
            "x, LAB.example",
            "*.example",
        ] {
            assert!(!find("https://lab.example:8080", no_proxy), "{no_proxy}");
        }
        assert!(
            !find("http://lab.example", "")
                && !find("https://localhost", "")
                && !find("https://127.0.0.2", "")
        );
        assert!(
            !find("https://10.1.2.3", "10.0.0.0/8")
                && find("https://11.1.2.3", "10.0.0.0/8,11.1.2.4")
        );
        assert!(!find("https://[fd00::1]", "fd00::/8"));
    }

    #[test]
    fn shows_no_secrets() {
        let body = json!({"result": {"apiKey": "x1", "wireGuardConfig": "x2", "userID": "JD", "isAdmin": true},
            "logins": [{"user": "debian", "password": "x3"}], "vars": {"product_key": "x4", "disk": "20G"}});
        let text = readable("application/json", body.to_string().as_bytes());
        assert!(!text.contains("x1") && !text.contains("x2"), "{text}");
        assert!(!text.contains("x3") && !text.contains("x4"), "{text}");
        for shown in ["JD", "true", "debian", "20G", "apiKey"] {
            assert!(text.contains(shown), "{text}");
        }
        assert_eq!(
            without_password("http://me:x5@proxy:3128/"),
            "http://me:REDACTED@proxy:3128/"
        );
        assert_eq!(without_password("http://proxy:3128"), "http://proxy:3128");
    }

    #[test]
    fn masks_api_keys() {
        assert_eq!(masked("JD.abcdefghijk"), "JD.abc***REDACTED***ijk");
        assert_eq!(masked("JD.short"), "JD.***Less than 10 characters?***");
        assert_eq!(masked("x"), "API Key not set");
    }
}
