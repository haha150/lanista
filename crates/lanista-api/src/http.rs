//! Requests and answers. Handlers are plain blocking functions `fn(&Ctx) -> Answer` that run in their own thread; the
//! few that need a WebSocket or pass a request on return `Response::takeover`.

use crate::app::App;
use crate::models::{Range, User};
use axum::body::{Body, Bytes};
use futures_util::TryStreamExt;
use futures_util::future::BoxFuture;
use http::header::{
    CONTENT_DISPOSITION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, LOCATION,
};
use http::{Method, StatusCode};
use lanista_core::DbError;
use lanista_core::proxmox::{Proxmox, PveError, Resource};
use parking_lot::Mutex;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tokio_util::io::{ReaderStream, StreamReader, SyncIoBridge};

pub type Answer = Result<Response, ApiError>;
pub type Handler = fn(&Ctx) -> Answer;
type Takeover =
    Box<dyn FnOnce(axum::extract::Request) -> BoxFuture<'static, axum::response::Response> + Send>;

pub struct Response {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub(crate) content: Content,
}

pub(crate) enum Content {
    Bytes(Vec<u8>),
    File(std::fs::File),
    Reader(Box<dyn Read + Send>),
    Takeover(Takeover),
}

impl Response {
    pub fn bytes(
        status: StatusCode,
        content_type: &'static str,
        content: impl Into<Vec<u8>>,
    ) -> Self {
        let headers =
            HeaderMap::from_iter([(CONTENT_TYPE, HeaderValue::from_static(content_type))]);
        Self {
            status,
            headers,
            content: Content::Bytes(content.into()),
        }
    }

    pub fn json(status: StatusCode, value: &impl Serialize) -> Self {
        match serde_json::to_vec(value) {
            Ok(content) => Self::bytes(status, "application/json", content),
            Err(e) => ApiError::from(anyhow::Error::from(e)).into_response(),
        }
    }

    pub fn empty(status: StatusCode) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            content: Content::Bytes(Vec::new()),
        }
    }

    pub fn redirect(status: StatusCode, to: &str) -> Self {
        Self::empty(status).header(LOCATION, to)
    }

    /// Sends a file without reading all of it into the memory.
    pub fn file(path: &Path, content_type: &'static str) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        let length = file.metadata()?.len();
        let mut response = Self::bytes(StatusCode::OK, content_type, Vec::new());
        response
            .headers
            .insert(http::header::CONTENT_LENGTH, length.into());
        response.content = Content::File(file);
        Ok(response)
    }

    /// Sends what `reader` gives, while it is being made.
    pub fn stream(content_type: &'static str, reader: impl Read + Send + 'static) -> Self {
        let mut response = Self::bytes(StatusCode::OK, content_type, Vec::new());
        response.content = Content::Reader(Box::new(reader));
        response
    }

    /// Hands the whole request to an async function: for WebSockets, and to pass it on to another server. Only when
    /// nothing has read the body.
    pub fn takeover<F, T>(work: F) -> Self
    where
        F: FnOnce(axum::extract::Request) -> T + Send + 'static,
        T: Future<Output = axum::response::Response> + Send + 'static,
    {
        let content = Content::Takeover(Box::new(move |request| Box::pin(work(request))));
        Self {
            status: StatusCode::OK,
            headers: HeaderMap::new(),
            content,
        }
    }

    /// Sets a header. A value that is not allowed in a header is left out.
    #[must_use]
    pub fn header(mut self, name: HeaderName, value: &str) -> Self {
        match HeaderValue::from_str(value) {
            Ok(v) => drop(self.headers.insert(name, v)),
            Err(_) => tracing::error!("not a header value: {value:?}"),
        }
        self
    }

    /// Makes browsers save the answer as a file.
    #[must_use]
    pub fn download(self, name: &str) -> Self {
        self.header(CONTENT_DISPOSITION, &format!("attachment; filename={name}"))
    }

    pub(crate) fn into_axum(self) -> Result<axum::response::Response, Takeover> {
        let body = match self.content {
            Content::Bytes(b) => Body::from(b),
            Content::File(f) => Body::from_stream(ReaderStream::with_capacity(
                tokio::fs::File::from_std(f),
                1 << 16,
            )),
            Content::Reader(mut r) => {
                let (writer, reader) = tokio::io::duplex(1 << 16);
                tokio::task::spawn_blocking(move || {
                    // An error means that nobody reads any more
                    let _ = std::io::copy(&mut r, &mut SyncIoBridge::new(writer));
                });
                Body::from_stream(ReaderStream::new(reader))
            }
            Content::Takeover(t) => return Err(t),
        };
        let mut response = axum::response::Response::new(body);
        *response.status_mut() = self.status;
        *response.headers_mut() = self.headers;
        Ok(response)
    }
}

/// `{"result": message}`
pub fn result(status: StatusCode, message: impl Into<String>) -> Answer {
    json(status, &json!({"result": message.into()}))
}

/// `{"result": message}` with status 200
pub fn ok(message: impl Into<String>) -> Answer {
    result(StatusCode::OK, message)
}

pub fn json(status: StatusCode, value: &impl Serialize) -> Answer {
    Ok(Response::json(status, value))
}

/// Why a request fails, and what the answer says.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
    body: Value,
}

/// An error with this status and the body `{"error": message}`: `return Err(fail(StatusCode::NOT_FOUND, "…"))`.
pub fn fail(status: StatusCode, message: impl Into<String>) -> ApiError {
    let message = message.into();
    ApiError {
        status,
        body: json!({"error": message}),
        message,
    }
}

/// For `map_err`: a server error (500) with some words before the error.
pub fn failed<E: std::fmt::Display>(what: &str) -> impl FnOnce(E) -> ApiError {
    move |e| fail(StatusCode::INTERNAL_SERVER_ERROR, format!("{what}: {e:#}"))
}

impl ApiError {
    /// An error in the form of PocketBase, for the addresses that came from there.
    pub fn pocketbase(status: StatusCode, message: &str, data: Value) -> Self {
        let body = json!({"data": data, "message": message, "status": status.as_u16()});
        Self {
            status,
            message: message.into(),
            body,
        }
    }

    /// An error with any JSON body.
    pub fn with_body(
        status: StatusCode,
        message: impl Into<String>,
        body: &impl Serialize,
    ) -> Self {
        Self {
            status,
            message: message.into(),
            body: serde_json::to_value(body).unwrap_or_default(),
        }
    }

    pub fn into_response(self) -> Response {
        Response::bytes(self.status, "application/json", self.body.to_string())
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

/// An error nobody expected: the caller gets it with status 500, and the log too.
impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        match e.downcast::<ApiError>() {
            Ok(e) => e,
            Err(e) => {
                tracing::error!("{e:#}");
                fail(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
            }
        }
    }
}

macro_rules! unexpected {
    ($($type:ty),*) => { $(impl From<$type> for ApiError { fn from(e: $type) -> Self { anyhow::Error::from(e).into() } })* };
}
unexpected!(
    DbError,
    PveError,
    std::io::Error,
    serde_json::Error,
    serde_yaml::Error
);

/// A file from a form. It is deleted when this is dropped.
pub struct Upload {
    pub field: String,
    /// The name the sender gave it, without directories.
    pub name: String,
    pub size: u64,
    pub file: tempfile::NamedTempFile,
}

#[derive(Default)]
pub struct Form {
    values: Vec<(String, String)>,
    pub files: Vec<Upload>,
}

impl Form {
    /// The value of a field; empty when it is missing.
    pub fn value(&self, field: &str) -> &str {
        self.values
            .iter()
            .find(|(f, _)| f == field)
            .map_or("", |(_, v)| v)
    }

    pub fn has(&self, field: &str) -> bool {
        self.values.iter().any(|(f, _)| f == field)
    }

    pub fn is(&self, field: &str) -> bool {
        matches!(
            self.value(field),
            "1" | "t" | "T" | "true" | "TRUE" | "True"
        )
    }

    pub fn file(&self, field: &str) -> Option<&Upload> {
        self.files.iter().find(|f| f.field == field)
    }
}

/// A request, with who asks and for which range.
pub struct Ctx {
    pub app: Arc<App>,
    pub method: Method,
    pub path: String,
    pub headers: HeaderMap,
    pub remote: SocketAddr,
    query: Vec<(String, String)>,
    /// The address as it is in `routes::ROUTES`; empty for others.
    pub(crate) route: &'static str,
    /// Whom and what the body names, for the activity log.
    pub(crate) about: Mutex<Vec<String>>,
    pub(crate) params: HashMap<String, String>,
    request: Mutex<Option<axum::extract::Request>>,
    /// Who sent the request.
    pub auth: Option<User>,
    /// For whom: the sender, or whom an admin names in `?userID=`.
    pub(crate) user: Option<User>,
    pub(crate) range: Option<Range>,
    pub(crate) accessible: OnceLock<Vec<i64>>,
    /// Filled by `proxmox::client_for_user`.
    pub(crate) proxmox: OnceLock<Proxmox>,
    /// The VMs of pools, by pool name; filled by `proxmox::vms_for_pool`.
    pub(crate) pools: Mutex<HashMap<String, Arc<Vec<Resource>>>>,
}

/// Enough for all JSON bodies; uploads give their own limit.
const MAX_JSON: u64 = 32 << 20;

impl Ctx {
    pub(crate) fn new(app: Arc<App>, remote: SocketAddr, request: axum::extract::Request) -> Self {
        let query = request.uri().query().unwrap_or("").as_bytes();
        // The path is compared and split before it is decoded, see `routes::find`
        Self {
            app,
            method: request.method().clone(),
            path: request.uri().path().to_owned(),
            headers: request.headers().clone(),
            remote,
            query: url::form_urlencoded::parse(query).into_owned().collect(),
            route: "",
            about: Mutex::default(),
            params: HashMap::new(),
            request: Mutex::new(Some(request)),
            auth: None,
            user: None,
            range: None,
            accessible: OnceLock::new(),
            proxmox: OnceLock::new(),
            pools: Mutex::default(),
        }
    }

    pub(crate) fn take_request(&self) -> Option<axum::extract::Request> {
        self.request.lock().take()
    }

    /// A part of the address, for example `rangeID` in `/range/{rangeID}/vms`.
    pub fn param(&self, name: &str) -> &str {
        debug_assert!(
            self.params.contains_key(name),
            "no {name} in the route of {}",
            self.path
        );
        self.params.get(name).map_or("", String::as_str)
    }

    /// A parameter after the `?`; empty when it is missing.
    pub fn query(&self, name: &str) -> &str {
        self.query
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v)
    }

    pub fn has_query(&self, name: &str) -> bool {
        self.query.iter().any(|(n, _)| n == name)
    }

    /// A header as text; empty when it is missing.
    pub fn header(&self, name: impl http::header::AsHeaderName) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }

    /// The user this request is for. The middleware lets nobody through without one.
    pub fn user(&self) -> Result<&User, ApiError> {
        self.user.as_ref().ok_or_else(|| {
            fail(
                StatusCode::UNAUTHORIZED,
                "User not found in request context",
            )
        })
    }

    /// Is the sender an admin, also when they act for somebody else?
    pub fn caller_is_admin(&self) -> bool {
        self.auth.as_ref().is_some_and(User::is_admin)
    }

    /// The range this request is for: `?rangeID=`, or the default range of the user.
    pub fn range(&self) -> Result<Range, ApiError> {
        if let Some(r) = &self.range {
            return Ok(r.clone());
        }
        let user = self.user()?;
        Err(fail(
            StatusCode::NOT_FOUND,
            format!(
                "Range {} not found for user {}.\nSet a new default range with `lanista range default set <rangeID>` or specify a rangeID in the request with `-r <rangeID>`",
                user.default_range_id(),
                user.user_id()
            ),
        ))
    }

    /// The body, as it arrives. Works once.
    pub fn body(&self) -> impl Read + Send + 'static {
        let body = self
            .take_request()
            .map_or_else(Body::empty, |r| r.into_body());
        SyncIoBridge::new(StreamReader::new(
            body.into_data_stream().map_err(std::io::Error::other),
        ))
    }

    /// The whole body. Too much is an error with status 413.
    pub fn body_bytes(&self, max: u64) -> Result<Vec<u8>, ApiError> {
        let mut content = Vec::new();
        let read = self.body().take(max + 1).read_to_end(&mut content);
        read.map_err(|e| {
            fail(
                StatusCode::BAD_REQUEST,
                format!("cannot read the request: {e}"),
            )
        })?;
        if content.len() as u64 > max {
            return Err(fail(
                StatusCode::PAYLOAD_TOO_LARGE,
                "The request is too large",
            ));
        }
        Ok(content)
    }

    /// Reads a JSON body. An empty body, missing fields and `null` give the default values. The error is only the
    /// text: `ctx.json().map_err(|e| fail(StatusCode::BAD_REQUEST, format!("Invalid request: {e}")))?`.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        let body = self.body_bytes(MAX_JSON)?;
        let bad = |e: serde_json::Error| fail(StatusCode::BAD_REQUEST, e.to_string());
        let mut value = if body.trim_ascii().is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&body).map_err(bad)?
        };
        drop_nulls(&mut value);
        *self.about.lock() = crate::activity::names(&value);
        serde_json::from_value(value).map_err(bad)
    }

    /// Reads a form, with its files into temporary files. The values after the `?` count too. `max` is for all of it.
    pub fn form(&self, max: u64) -> Result<Form, ApiError> {
        let bad = |e: &dyn std::fmt::Display| {
            fail(
                StatusCode::BAD_REQUEST,
                format!("cannot read the form: {e}"),
            )
        };
        let mut form = Form::default();
        let content_type = self.header(CONTENT_TYPE).to_owned();
        if let Ok(boundary) = multer::parse_boundary(&content_type) {
            let body = self
                .take_request()
                .map_or_else(Body::empty, |r| r.into_body());
            let limits = multer::SizeLimit::new().whole_stream(max);
            let constraints = multer::Constraints::new().size_limit(limits);
            let mut parts =
                multer::Multipart::with_constraints(body.into_data_stream(), boundary, constraints);
            let wait = tokio::runtime::Handle::current();
            while let Some(mut part) = wait.block_on(parts.next_field()).map_err(|e| bad(&e))? {
                let field = part.name().unwrap_or("").to_owned();
                let Some(name) = part
                    .file_name()
                    .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n).to_owned())
                else {
                    form.values
                        .push((field, wait.block_on(part.text()).map_err(|e| bad(&e))?));
                    continue;
                };
                let (mut file, mut size) = (tempfile::NamedTempFile::new()?, 0);
                while let Some(chunk) = wait.block_on(part.chunk()).map_err(|e| bad(&e))? {
                    file.write_all(&chunk)?;
                    size += chunk.len() as u64;
                }
                form.files.push(Upload {
                    field,
                    name,
                    size,
                    file,
                });
            }
        } else if content_type.starts_with("application/x-www-form-urlencoded") {
            let body = self.body_bytes(MAX_JSON)?;
            form.values
                .extend(url::form_urlencoded::parse(&body).into_owned());
        }
        form.values.extend(self.query.iter().cloned());
        Ok(form)
    }
}

/// Go ignores `null` in a request, whatever the type of the field.
pub(crate) fn drop_nulls(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, v| !v.is_null());
            fields.values_mut().for_each(drop_nulls);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

/// For tests, and for answers that are read completely anyway.
pub async fn read_all(body: Body) -> anyhow::Result<Bytes> {
    Ok(axum::body::to_bytes(body, usize::MAX).await?)
}

/// For whom something is done. Work that goes on after the answer keeps one of these instead of the request.
#[derive(Clone)]
pub struct Caller {
    pub app: Arc<App>,
    pub user: User,
    /// Is the sender of the request an admin?
    pub is_admin: bool,
    /// Change it to work on another range than the request says.
    pub range: Option<Range>,
}

impl Caller {
    pub fn range(&self) -> anyhow::Result<&Range> {
        self.range
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("there is no range"))
    }

    pub fn with_range(&self, range: &Range) -> Self {
        Self {
            range: Some(range.clone()),
            ..self.clone()
        }
    }

    /// Proxmox with the rights of the user.
    pub fn proxmox(&self) -> anyhow::Result<Proxmox> {
        self.app.proxmox_for(&self.user)
    }
}

impl Ctx {
    pub fn caller(&self) -> Result<Caller, ApiError> {
        Ok(Caller {
            app: self.app.clone(),
            user: self.user()?.clone(),
            is_admin: self.caller_is_admin(),
            range: self.range.clone(),
        })
    }
}
