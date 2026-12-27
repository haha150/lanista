//! Takes requests from the network to the handlers.

use crate::app::App;
use crate::http::{Ctx, Response, fail};
use crate::{activity, git, middleware, routes, startup};
use axum::body::{Body, HttpBody};
use axum::extract::{ConnectInfo, Request};
use axum::response::IntoResponse;
use axum_server::accept::Accept;
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use futures_util::StreamExt;
use futures_util::future::{Ready, ready};
use http::header::{self, HeaderMap, HeaderValue};
use http::{Method, StatusCode};
use std::io;
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Sleep;

/// How long an upload or an answer may be stuck because the other side does not send or read anything. There is no limit
/// for the whole request: that would cut long uploads and log streams.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10);

/// Answers one request.
pub async fn handle(
    app: Arc<App>,
    remote: SocketAddr,
    request: Request,
) -> axum::response::Response {
    let start = Instant::now();
    let (method, path) = (request.method().clone(), request.uri().path().to_owned());
    let has_origin = request.headers().contains_key(header::ORIGIN);
    let mut response = if method == Method::OPTIONS {
        preflight(request.headers())
    } else if let Some(to) = clean_address(request.uri()) {
        Response::redirect(StatusCode::TEMPORARY_REDIRECT, &to)
            .into_axum()
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    } else {
        answer(app, remote, limit_time(request)).await
    };
    add_headers(response.headers_mut(), has_origin);
    // Without what follows the `?`: it can contain tickets
    tracing::debug!(
        "Request: {method} {path} {} in {:?}",
        response.status().as_u16(),
        start.elapsed()
    );
    response
}

async fn answer(app: Arc<App>, remote: SocketAddr, request: Request) -> axum::response::Response {
    let request = match read_sign_in(request).await {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    let ctx = Ctx::new(app, remote, request);
    let done = tokio::task::spawn_blocking(move || {
        let mut ctx = ctx;
        // A mistake in one handler must not stop the others
        let response = catch_unwind(AssertUnwindSafe(|| run(&mut ctx))).unwrap_or_else(|_| {
            tracing::error!("panic in {} {}", ctx.method, ctx.path);
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal server error, see the log of the server",
            )
            .into_response()
        });
        (ctx.take_request(), response)
    });
    let Ok((request, response)) = done.await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let headers = response.headers.clone();
    match response.into_axum() {
        Ok(response) => response,
        Err(takeover) => {
            let mut response = takeover(request.unwrap_or_default()).await;
            response.headers_mut().extend(headers);
            response
        }
    }
}

/// Reads the body of a sign-in at once. Each handler has a thread, and somebody without an account must not keep them
/// waiting for a body.
async fn read_sign_in(request: Request) -> Result<Request, axum::response::Response> {
    let path = request.uri().path();
    let is_sign_in = path.starts_with("/api/collections/")
        && path
            .rsplit('/')
            .next()
            .is_some_and(|p| p.starts_with("auth-"));
    if !is_sign_in {
        return Ok(request);
    }
    let (parts, body) = request.into_parts();
    let body = tokio::time::timeout(SIGN_IN_TIMEOUT, axum::body::to_bytes(body, 64 << 10)).await;
    match body {
        Ok(Ok(body)) => Ok(Request::from_parts(parts, body.into())),
        Ok(Err(_)) => Err(StatusCode::BAD_REQUEST.into_response()),
        Err(_) => Err(StatusCode::REQUEST_TIMEOUT.into_response()),
    }
}

fn run(ctx: &mut Ctx) -> Response {
    let answer = middleware::before(ctx).and_then(|done| match done {
        Some(response) => Ok(response),
        None => {
            let answer = routes::find(ctx)(ctx);
            activity::note(ctx, answer.as_ref().map_or_else(|e| e.status, |r| r.status));
            answer
        }
    });
    let mut response = answer.unwrap_or_else(|e| e.into_response());
    // So that a client can tell that it is older. Only for those who signed in
    if ctx.auth.is_some()
        && let Ok(version) = HeaderValue::from_str(&ctx.app.version)
    {
        response.headers.insert("x-lanista-version", version);
    }
    response
}

/// What browsers ask before a request to another server than the one the page came from.
fn preflight(request: &HeaderMap) -> axum::response::Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if request.contains_key(header::ORIGIN) {
        let headers = response.headers_mut();
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET,HEAD,PUT,PATCH,POST,DELETE"),
        );
        if let Some(wanted) = request.get(header::ACCESS_CONTROL_REQUEST_HEADERS) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, wanted.clone());
        }
        for name in [
            "Access-Control-Request-Method",
            "Access-Control-Request-Headers",
        ] {
            headers.append(header::VARY, HeaderValue::from_static(name));
        }
    }
    response
}

/// Pages from anywhere may use the API: they need an API key or a token, which browsers do not add by themselves.
fn add_headers(headers: &mut HeaderMap, has_origin: bool) {
    let any = HeaderValue::from_static("*");
    if has_origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
    }
    // An answer that came from the other service has it already
    if !headers.get_all(header::VARY).iter().any(|v| v == "Origin") {
        headers.append(header::VARY, HeaderValue::from_static("Origin"));
    }
    for (name, value) in [
        ("x-xss-protection", "1; mode=block"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "SAMEORIGIN"),
        ("cross-origin-opener-policy", "same-origin"),
    ] {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
}

/// Where a request with `//`, `/./` or `/../` in its path should go. An address in the settings of a client that ends
/// with a slash makes such paths.
fn clean_address(address: &http::Uri) -> Option<String> {
    let path = address.path();
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            p => parts.push(p),
        }
    }
    let mut clean = format!("/{}", parts.join("/"));
    if path.ends_with('/') && !parts.is_empty() {
        clean.push('/');
    }
    if clean == path {
        return None;
    }
    if let Some(query) = address.query() {
        clean = format!("{clean}?{query}");
    }
    Some(clean)
}

/// Ends the body of a request with an error when nothing arrives any more.
fn limit_time(request: Request) -> Request {
    if request.body().is_end_stream() {
        return request; // it stays an empty one when it is passed on
    }
    request.map(|body| {
        let parts = futures_util::stream::unfold(body.into_data_stream(), |mut body| async {
            let next = tokio::time::timeout(TIMEOUT, body.next()).await;
            let part = next.unwrap_or_else(|late| Some(Err(axum::Error::new(late))))?;
            Some((part, body))
        });
        Body::from_stream(parts)
    })
}

/// The service for axum. The connection must give its address (`into_make_service_with_connect_info`).
pub fn router(app: Arc<App>) -> axum::Router {
    router_with(move |remote, request| handle(app.clone(), remote, request))
}

fn router_with<F>(
    handler: impl Fn(SocketAddr, Request) -> F + Clone + Send + Sync + 'static,
) -> axum::Router
where
    F: Future<Output = axum::response::Response> + Send + 'static,
{
    axum::Router::new().fallback(
        move |ConnectInfo(remote): ConnectInfo<SocketAddr>, request: Request| {
            handler(remote, request)
        },
    )
}

/// Starts the work in the background and answers requests with HTTPS at `address` until `handle.graceful_shutdown` is
/// called.
pub async fn serve(
    app: Arc<App>,
    address: SocketAddr,
    certificate: &Path,
    key: &Path,
    handle: axum_server::Handle,
) -> anyhow::Result<()> {
    // Our choice of cryptography; an error only means that it was made before
    let _ = Arc::unwrap_or_clone(lanista_core::tls::provider()).install_default();
    let tls = RustlsConfig::from_pem_file(certificate, key).await?;
    startup::begin(&app);
    if !app.is_root
        && let Ok(port) = u16::try_from(app.config().git_port)
    {
        let address = SocketAddr::new(address.ip(), port);
        tokio::spawn(git::listen(app.clone(), address, tls.clone()));
    }
    listen(app, address, tls, handle).await?;
    Ok(())
}

async fn listen(
    app: Arc<App>,
    address: SocketAddr,
    tls: RustlsConfig,
    handle: axum_server::Handle,
) -> io::Result<()> {
    listen_with(address, tls, handle, move |remote, request| {
        self::handle(app.clone(), remote, request)
    })
    .await
}

/// Answers requests with HTTPS at `address`, with any handler.
pub async fn listen_with<F>(
    address: SocketAddr,
    tls: RustlsConfig,
    handle: axum_server::Handle,
    handler: impl Fn(SocketAddr, Request) -> F + Clone + Send + Sync + 'static,
) -> io::Result<()>
where
    F: Future<Output = axum::response::Response> + Send + 'static,
{
    let service = router_with(handler).into_make_service_with_connect_info::<SocketAddr>();
    let mut server = axum_server::bind(address)
        .acceptor(RustlsAcceptor::new(tls).acceptor(Acceptor))
        .handle(handle);
    server
        .http_builder()
        .http1()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(Duration::from_secs(60)); // so that connections without requests end
    server.serve(service).await
}

#[derive(Clone)]
struct Acceptor;

impl<S> Accept<TcpStream, S> for Acceptor {
    type Stream = Connection<TcpStream>;
    type Service = S;
    type Future = Ready<io::Result<(Self::Stream, S)>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let _ = stream.set_nodelay(true); // only makes it faster
        ready(Ok((Connection::new(stream, TIMEOUT), service)))
    }
}

/// A connection that ends when the other side reads nothing for too long, so that nobody can fill the server with
/// answers that they do not take.
struct Connection<S> {
    stream: S,
    timeout: Duration,
    stuck: Option<Pin<Box<Sleep>>>,
}

impl<S> Connection<S> {
    fn new(stream: S, timeout: Duration) -> Self {
        Self {
            stream,
            timeout,
            stuck: None,
        }
    }

    fn check<T>(
        &mut self,
        context: &mut Context<'_>,
        result: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if result.is_ready() {
            self.stuck = None;
            return result;
        }
        let timeout = self.timeout;
        let stuck = self
            .stuck
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(timeout)));
        ready!(stuck.as_mut().poll(context));
        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Connection<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Connection<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(context, data);
        self.check(context, result)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write_vectored(context, data);
        self.check(context, result)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use http_body_util::BodyExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn clean_addresses() {
        for fine in ["/", "/api/v2/range", "/ui/", "/a?b=//", "/a.b/..c"] {
            assert_eq!(clean_address(&fine.parse().unwrap()), None, "{fine}");
        }
        for (from, to) in [
            ("//api/v2//range?a=1", "/api/v2/range?a=1"),
            ("//example.com/", "/example.com/"),
            ("/a/../../b/./c", "/b/c"),
            ("/..", "/"),
        ] {
            // An address that starts with // is only possible as a path of a request
            let uri = http::Uri::builder().path_and_query(from).build().unwrap();
            assert_eq!(clean_address(&uri).as_deref(), Some(to), "{from}");
        }
    }

    #[tokio::test]
    async fn cross_origin() {
        let t = tokio::task::spawn_blocking(|| testing::app(""))
            .await
            .unwrap();
        let ask = |method: &str, origin: bool| {
            let mut r = http::Request::builder()
                .method(method)
                .uri("/api/v2/version");
            if origin {
                r = r.header("Origin", "https://example.com");
                r = r.header("Access-Control-Request-Headers", "x-api-key");
            }
            handle(
                t.app.clone(),
                ([127, 0, 0, 1], 1).into(),
                r.body(Body::empty()).unwrap(),
            )
        };
        let r = ask("OPTIONS", true).await;
        assert_eq!(r.status(), 204);
        assert_eq!(r.headers()["access-control-allow-origin"], "*");
        assert_eq!(r.headers()["access-control-allow-headers"], "x-api-key");
        assert_eq!(r.headers().get_all("vary").iter().count(), 3);
        let r = ask("GET", false).await;
        assert!(r.headers().get("access-control-allow-origin").is_none());
        assert_eq!(r.headers()["x-frame-options"], "SAMEORIGIN");
        assert!(!r.into_body().collect().await.unwrap().to_bytes().is_empty());
        tokio::task::spawn_blocking(|| drop(t)).await.unwrap();
    }

    #[tokio::test]
    async fn nobody_reads() {
        let (one, mut other) = tokio::io::duplex(10);
        let mut connection = Connection::new(one, Duration::from_millis(100));
        connection.write_all(b"0123456789").await.unwrap();
        let error = connection.write_all(b"more").await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        // Somebody who reads slowly keeps the connection
        let mut buffer = [0; 5];
        other.read_exact(&mut buffer).await.unwrap();
        connection.write_all(b"more").await.unwrap();
    }

    #[test]
    fn over_the_network() {
        let t = testing::app("");
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let (cert, key) = (made.cert.pem(), made.signing_key.serialize_pem());
        let app = t.app.clone();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = axum_server::Handle::new();
        let address = runtime.block_on(async {
            let _ = Arc::unwrap_or_clone(lanista_core::tls::provider()).install_default();
            let tls = RustlsConfig::from_pem(cert.into(), key.into())
                .await
                .unwrap();
            tokio::spawn(listen(app, ([127, 0, 0, 1], 0).into(), tls, handle.clone()));
            handle.listening().await.unwrap()
        });
        let agent = ureq::Agent::config_builder()
            .tls_config(lanista_core::tls::ureq_config(true))
            .http_status_as_error(false)
            .build()
            .new_agent();
        let url = format!("https://localhost:{}", address.port());
        let text = |r: http::Response<ureq::Body>| r.into_body().read_to_string().unwrap();
        let health = agent.get(format!("{url}/api/health")).call().unwrap();
        assert!(text(health).contains("healthy"));
        // Two slashes: the client follows the redirect
        let health = agent.get(format!("{url}//api/health")).call().unwrap();
        assert!(text(health).contains("healthy"));
        let head = agent.head(format!("{url}/api/health")).call().unwrap();
        assert_eq!((head.status().as_u16(), text(head).as_str()), (200, ""));
        for gone in ["/_/", "/admin", "/console_test"] {
            let r = agent.get(format!("{url}{gone}")).call().unwrap();
            assert_eq!(r.status(), 404, "{gone}");
        }
        handle.graceful_shutdown(Some(Duration::from_secs(1)));
    }
}
