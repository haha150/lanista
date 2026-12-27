//! What the services with a web page of their own share, which are Guacamole and the Git server. A browser gets in with a one-time ticket, which it exchanges for a
//! cookie: the web UI's own token cannot be sent when a browser opens a page.

use crate::app::App;
use crate::http::{ApiError, Ctx};
use crate::models::{Table, User};
use axum::body::Body;
use axum::response::IntoResponse;
use http::StatusCode;
use http::header::{
    AUTHORIZATION, CONNECTION, COOKIE, HOST, HeaderMap, HeaderName, HeaderValue, TE, UPGRADE,
};
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::{TokioExecutor, TokioIo};
use lanista_core::crypto;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const TICKET_LIFE: Duration = Duration::from_secs(60);
pub const SESSION_LIFE: Duration = Duration::from_secs(12 * 60 * 60);

/// 130 random bits in letters and digits that are the same in every program and as a header.
pub fn secret() -> String {
    crypto::random_from(26, "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567")
}

/// Whose it is (a record ID and the `tokenKey` of then), and until when.
type Pass = (String, Instant);

#[derive(Default)]
pub struct Sessions(Mutex<Passes>);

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
    pub fn redeem(&self, ticket: &str) -> Option<String> {
        let mut passes = self.0.lock();
        let (user_id, expires) = passes.tickets.remove(ticket)?;
        (Instant::now() < expires).then(|| add(&mut passes.sessions, &user_id, SESSION_LIFE))
    }

    pub fn user(&self, session: &str) -> Option<String> {
        let passes = self.0.lock();
        let (user_id, expires) = passes.sessions.get(session)?;
        (Instant::now() < *expires).then(|| user_id.clone())
    }

    pub fn clear(&self) {
        *self.0.lock() = Passes::default();
    }
}

/// The user of the session in the cookie `name`. A deleted user is out at once.
pub fn signed_in(ctx: &Ctx, sessions: &Sessions, name: &str) -> Result<Option<User>, ApiError> {
    let cookies = ctx.headers.get_all(COOKIE).iter(); // HTTP/2 sends one header for each
    let session = cookies
        .filter_map(|c| c.to_str().ok())
        .flat_map(|c| c.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(n, _)| *n == name);
    session.map_or(Ok(None), |(_, key)| user_of(&ctx.app, sessions, key))
}

pub fn user_of(app: &App, sessions: &Sessions, session: &str) -> Result<Option<User>, ApiError> {
    let Some(id) = sessions.user(session) else {
        return Ok(None);
    };
    // A new password ends all sessions
    let (id, key) = id.split_once(' ').unwrap_or_default();
    Ok(User::by_id(&app.db, id)?.filter(|u| u.token_key() == key))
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

/// Sends a request to a service in a VM. `who` is the header and the name that the service believes, if it works like that. With `keep` it also gets cookies, passwords and the
/// name that the browser used, which only a service with an origin of its own may have.
pub async fn pass_on(
    service: &'static str,
    address: &str,
    remote: IpAddr,
    who: Option<(HeaderName, String)>,
    keep: bool,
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
    // The service has no use for what Lanista knows about the browser
    for name in [
        "x-api-key",
        "forwarded",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-proto",
    ] {
        headers.remove(name);
    }
    if !keep {
        headers.remove(COOKIE);
        headers.remove(AUTHORIZATION);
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
        if keep {
            headers.insert(HOST, host.clone());
        }
        headers.insert("x-forwarded-host", host);
    }
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    // The last one, so that it replaces whatever the browser sent
    if let Some((header, name)) = who {
        let Ok(name) = HeaderValue::try_from(name) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        headers.insert(header, name);
    }
    (parts.uri, parts.version) = (uri, http::Version::HTTP_11);

    let mut answer = match CLIENT.request(http::Request::from_parts(parts, body)).await {
        Ok(answer) => answer,
        Err(e) => return no_answer(service, &e),
    };
    let other = hyper::upgrade::on(&mut answer);
    let agreed = take_connection_headers(answer.headers_mut());
    if answer.status() != StatusCode::SWITCHING_PROTOCOLS {
        return answer.map(Body::new);
    }
    let (Some(protocol), Some(agreed)) = (protocol, agreed) else {
        return no_answer(service, &"it changes the protocol without being asked");
    };
    if !protocol.as_bytes().eq_ignore_ascii_case(agreed.as_bytes()) {
        return no_answer(service, &"it changes to another protocol");
    }
    set_upgrade(answer.headers_mut(), agreed);
    tokio::spawn(async move {
        match tokio::try_join!(browser, other) {
            Ok((browser, other)) => {
                let (mut a, mut b) = (TokioIo::new(browser), TokioIo::new(other));
                // An error only means that one side is gone
                let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
            }
            Err(e) => tracing::debug!("{service} proxy: {e}"),
        }
    });
    answer.map(|_| Body::empty())
}

fn no_answer(service: &str, why: &dyn std::fmt::Display) -> axum::response::Response {
    tracing::debug!("{service} proxy: {why}");
    let text = format!("{service} does not answer. An admin can see why in Lanista.\n");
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
}
