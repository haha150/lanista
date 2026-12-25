//! Guacamole at `/guacamole/` of this server.
//!
//! Guacamole trusts a header with the user's name, which only this proxy sets. A browser gets in with a one-time
//! ticket from `POST /guacamole/open`, which it exchanges for a cookie: the web UI's own token cannot be sent when a
//! browser opens a page.

use super::{State, secret, service};
use crate::http::{Answer, ApiError, Ctx, Response, fail};
use crate::models::{Table, User};
use axum::body::Body;
use axum::response::IntoResponse;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::header::{
    CACHE_CONTROL, CONNECTION, CONTENT_SECURITY_POLICY, COOKIE, HOST, HeaderMap, HeaderName,
    HeaderValue, REFERRER_POLICY, SET_COOKIE, TE, UPGRADE,
};
use http::{Method, StatusCode};
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::{TokioExecutor, TokioIo};
use parking_lot::Mutex;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const COOKIE_NAME: &str = "lanista_guacamole";
const TICKET_LIFE: Duration = Duration::from_secs(60);
const SESSION_LIFE: Duration = Duration::from_secs(12 * 60 * 60);

/// Whose it is (a record ID and the `tokenKey` of then), and until when.
type Pass = (String, Instant);

#[derive(Default)]
pub(super) struct Sessions(Mutex<Passes>);

#[derive(Default)]
struct Passes {
    tickets: HashMap<String, Pass>,
    sessions: HashMap<String, Pass>,
}

fn add(to: &mut HashMap<String, Pass>, user_id: &str, life: Duration) -> String {
    let now = Instant::now();
    to.retain(|_, (_, expires)| now < *expires);
    let key = secret();
    to.insert(key.clone(), (user_id.into(), now + life));
    key
}

impl Sessions {
    pub fn ticket(&self, user: &User) -> String {
        let whose = format!("{} {}", user.id(), user.token_key());
        add(&mut self.0.lock().tickets, &whose, TICKET_LIFE)
    }

    /// Exchanges a ticket for a session. A ticket works once.
    fn redeem(&self, ticket: &str) -> Option<String> {
        let mut passes = self.0.lock();
        let (user_id, expires) = passes.tickets.remove(ticket)?;
        (Instant::now() < expires).then(|| add(&mut passes.sessions, &user_id, SESSION_LIFE))
    }

    fn user(&self, session: &str) -> Option<String> {
        let passes = self.0.lock();
        let (user_id, expires) = passes.sessions.get(session)?;
        (Instant::now() < *expires).then(|| user_id.clone())
    }

    pub fn clear(&self) {
        *self.0.lock() = Passes::default();
    }
}

/// Every visit starts with a new Guacamole token. The old one can belong to somebody who used this browser before, and
/// Guacamole ignores the key of a share link in the request that makes a token. A shared session opens at once.
const ENTER_SCRIPT: &str = r##"(async () => {
  let hash = location.hash;
  const api = "/guacamole/api/", post = (data) => fetch(api + "tokens", {method: "POST", body: new URLSearchParams(data)}).then((r) => r.json());
  try {
    localStorage.removeItem("GUAC_AUTH_TOKEN");
    const token = (await post({})).authToken;
    if (!token) throw 0;
    localStorage.setItem("GUAC_AUTH_TOKEN", JSON.stringify(token));
    const key = new URLSearchParams(hash.split("?")[1]).get("key");
    if (key) {
      await post({token, key});
      const shared = await fetch(api + "session/data/postgresql-shared/connectionGroups/ROOT/tree", {headers: {"Guacamole-Token": token}}).then((r) => r.json());
      const id = shared.childConnections?.at(-1)?.identifier;
      if (id) hash = "#/client/" + btoa(id + "\0c\0postgresql-shared").replace(/[+/=]/g, (c) => ({"+": "-", "/": "_", "=": ""})[c]);
    }
  } catch {}
  location.replace("/guacamole/?in" + hash);
})()"##;
const LOGIN_SCRIPT: &str = r##"sessionStorage.setItem("guacamole-hash",location.hash);location.replace("/ui/#/guacamole");"##;

fn page(script: &str) -> Response {
    let hash = STANDARD.encode(Sha256::digest(script));
    let policy = format!("default-src 'none'; connect-src 'self'; script-src 'sha256-{hash}'");
    let html = format!("<!doctype html><title>Lanista</title><script>{script}</script>");
    Response::bytes(StatusCode::OK, "text/html; charset=utf-8", html)
        .header(CONTENT_SECURITY_POLICY, &policy)
        .header(CACHE_CONTROL, "no-store")
        .header(REFERRER_POLICY, "no-referrer")
}

/// The user of the session in the cookie. A deleted user is out at once.
fn signed_in(ctx: &Ctx) -> Result<Option<User>, ApiError> {
    let cookies = ctx.headers.get_all(COOKIE).iter(); // HTTP/2 sends one header for each
    let session = cookies
        .filter_map(|c| c.to_str().ok())
        .flat_map(|c| c.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE_NAME);
    let Some(id) = session.and_then(|(_, key)| service(&ctx.app).sessions.user(key)) else {
        return Ok(None);
    };
    // A new password ends all sessions
    let (id, key) = id.split_once(' ').unwrap_or_default();
    Ok(User::by_id(&ctx.app.db, id)?.filter(|u| u.token_key() == key))
}

/// Answers `/guacamole/...`: passes requests on to the VM with Guacamole, for users who are signed in.
pub fn serve(ctx: &Ctx) -> Answer {
    if !ctx.path.starts_with("/guacamole/") {
        let message = "The requested resource wasn't found.";
        return Err(ApiError::pocketbase(
            StatusCode::NOT_FOUND,
            message,
            json!({}),
        ));
    }
    let service = service(&ctx.app);
    let at_root = ctx.method == Method::GET && ctx.path == "/guacamole/";
    if at_root && !ctx.query("ticket").is_empty() {
        let Some(session) = service.sessions.redeem(ctx.query("ticket")) else {
            return Ok(page(LOGIN_SCRIPT));
        };
        let cookie = format!(
            "{COOKIE_NAME}={session}; Path=/guacamole/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
            SESSION_LIFE.as_secs()
        );
        return Ok(page(ENTER_SCRIPT).header(SET_COOKIE, &cookie));
    }
    let Some(user) = signed_in(ctx)? else {
        if at_root {
            return Ok(page(LOGIN_SCRIPT));
        }
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "Open Guacamole from Lanista first",
        ));
    };
    if at_root && !ctx.has_query("in") {
        return Ok(page(ENTER_SCRIPT));
    }
    let saved = service.saved(&ctx.app)?;
    let header = HeaderName::try_from(&saved.auth_header);
    let (State::Running, Ok(header)) = (saved.state, header) else {
        return Err(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "Guacamole is not running",
        ));
    };
    let who = (header, user_name(&user));
    let (address, remote) = (service.address(), ctx.remote.ip());
    Ok(Response::takeover(async move |request| {
        pass_on(&address, remote, who, request).await
    }))
}

/// A user's name in Guacamole, which ignores case. The number keeps "Bob" and "bob" apart.
pub(super) fn user_name(user: &User) -> String {
    format!("{}-{}", user.user_id().to_lowercase(), user.user_number())
}

/// Without a time limit for the answer: a session without a WebSocket is one that takes hours.
static CLIENT: LazyLock<Client<HttpConnector, Body>> = LazyLock::new(|| {
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(Duration::from_secs(30)));
    connector.set_nodelay(true);
    Client::builder(TokioExecutor::new()).build(connector)
});

/// Takes out what is only for one connection, and returns the protocol it should change to, for example `websocket`.
fn take_connection_headers(headers: &mut HeaderMap) -> Option<HeaderValue> {
    let names: Vec<String> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|name| name.trim().to_lowercase())
        .collect();
    let upgrade = headers.remove(UPGRADE);
    for name in names.iter().map(String::as_str).chain([
        "connection",
        "proxy-connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
    ]) {
        headers.remove(name);
    }
    upgrade.filter(|_| names.iter().any(|n| n == "upgrade"))
}

fn set_upgrade(headers: &mut HeaderMap, protocol: HeaderValue) {
    headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(UPGRADE, protocol);
}

/// `who` is the header and the name that Guacamole believes.
async fn pass_on(
    address: &str,
    remote: IpAddr,
    who: (HeaderName, String),
    mut request: axum::extract::Request,
) -> axum::response::Response {
    let browser = hyper::upgrade::on(&mut request);
    let (mut parts, body) = request.into_parts();
    let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
    let Ok(uri) = format!("http://{address}{path}").parse() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let host = parts.uri.authority().map(|a| a.as_str().parse()); // HTTP/2 has no Host header
    let headers = &mut parts.headers;
    let host = headers.remove(HOST).or(host.and_then(Result::ok));
    let trailers = headers
        .get_all(TE)
        .iter()
        .any(|v| v.to_str().is_ok_and(|v| v.contains("trailers")));
    let protocol = take_connection_headers(headers);
    // Guacamole has no use for what Lanista knows about the browser
    for name in [
        "cookie",
        "authorization",
        "x-api-key",
        "forwarded",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-proto",
    ] {
        headers.remove(name);
    }
    if trailers {
        headers.insert(TE, HeaderValue::from_static("trailers"));
    }
    if let Some(protocol) = &protocol {
        set_upgrade(headers, protocol.clone());
    }
    // For the history of sessions
    if let Ok(ip) = remote.to_canonical().to_string().parse() {
        headers.insert("x-forwarded-for", ip);
    }
    if let Some(host) = host {
        headers.insert("x-forwarded-host", host);
    }
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    // The last one, so that it replaces whatever the browser sent
    let Ok(name) = HeaderValue::try_from(who.1) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    headers.insert(who.0, name);
    (parts.uri, parts.version) = (uri, http::Version::HTTP_11);

    let mut answer = match CLIENT.request(http::Request::from_parts(parts, body)).await {
        Ok(answer) => answer,
        Err(e) => return no_answer(&e),
    };
    let guacamole = hyper::upgrade::on(&mut answer);
    let agreed = take_connection_headers(answer.headers_mut());
    if answer.status() != StatusCode::SWITCHING_PROTOCOLS {
        return answer.map(Body::new);
    }
    let (Some(protocol), Some(agreed)) = (protocol, agreed) else {
        return no_answer(&"it changes the protocol without being asked");
    };
    if !protocol.as_bytes().eq_ignore_ascii_case(agreed.as_bytes()) {
        return no_answer(&"it changes to another protocol");
    }
    set_upgrade(answer.headers_mut(), agreed);
    tokio::spawn(async move {
        match tokio::try_join!(browser, guacamole) {
            Ok((browser, guacamole)) => {
                let (mut a, mut b) = (TokioIo::new(browser), TokioIo::new(guacamole));
                // An error only means that one side is gone
                let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
            }
            Err(e) => tracing::debug!("Guacamole proxy: {e}"),
        }
    });
    answer.map(|_| Body::empty())
}

fn no_answer(why: &dyn std::fmt::Display) -> axum::response::Response {
    tracing::debug!("Guacamole proxy: {why}");
    let text = "Guacamole does not answer. An admin can see why in Lanista.\n";
    (StatusCode::BAD_GATEWAY, text).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn tickets() {
        let t = testing::app("");
        let (user, _) = t.user("U1", 2, false);
        let whose = format!("{} {}", user.id(), user.token_key());
        let s = Sessions::default();
        let ticket = s.ticket(&user);
        assert_eq!(s.user(&ticket), None, "a ticket is not a session");
        let session = s.redeem(&ticket).unwrap();
        assert_eq!(s.user(&session).as_deref(), Some(whose.as_str()));
        assert_eq!(s.redeem(&ticket), None, "a ticket works once");
        let late = s.ticket(&user);
        let now = Instant::now();
        s.0.lock().tickets.get_mut(&late).unwrap().1 = now;
        assert_eq!(s.redeem(&late), None);
        s.0.lock().sessions.get_mut(&session).unwrap().1 = now;
        assert_eq!(s.user(&session), None);
        let session = s.redeem(&s.ticket(&user)).unwrap();
        assert_eq!(s.0.lock().sessions.len(), 1, "old ones are deleted");
        s.clear();
        assert_eq!(s.user(&session), None);
    }

    #[test]
    fn names() {
        let t = testing::app("");
        assert_eq!(user_name(&t.user("Bob", 2, false).0), "bob-2");
        assert_eq!(user_name(&t.user("bob", 3, false).0), "bob-3");
    }
}
