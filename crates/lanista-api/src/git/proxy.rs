//! The port of the Git server, where Lanista passes requests on to GitLab.
//!
//! - A browser comes with a ticket, see `web_proxy`. Lanista then signs in to GitLab for it. GitLab's session only counts together
//!   with ours, so somebody who loses access to Lanista is out at once.
//! - Git uses the user's Lanista API key as the password. Lanista replaces it with a token of the same person.
//! - Everything else, such as a token that somebody made in GitLab, is for GitLab to check.

use super::{Account, Saved, Service, State, service};
use crate::app::App;
use crate::http::{ApiError, Ctx, Response, fail};
use crate::models::User;
use crate::web_proxy::{SESSION_LIFE, pass_on, signed_in, user_of};
use crate::{middleware, server};
use anyhow::ensure;
use axum::response::IntoResponse;
use axum_server::tls_rustls::RustlsConfig;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::header::{ACCEPT, AUTHORIZATION, CACHE_CONTROL, COOKIE, HOST, LOCATION, SET_COOKIE};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use lanista_core::crypto::sign_token;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Where a ticket becomes a session. GitLab has no names that start with a dash.
pub(super) const ENTER: &str = "/-lanista";
const COOKIE_NAME: &str = "lanista_git";
/// GitLab's own page for signing in. Nobody has a password there.
const SIGN_IN_PAGE: &str = "/users/sign_in";

/// A path on this server, or the start page: a browser would go to another server with two slashes.
pub(super) fn own_path(path: &str) -> &str {
    let bytes = path.as_bytes();
    let own = bytes.first() == Some(&b'/')
        && !matches!(bytes.get(1), Some(b'/' | b'\\'))
        && !path.contains(|c: char| c.is_ascii_control());
    if own { path } else { "/" }
}

enum Decision {
    Answer(Response),
    /// With GitLab's session in the browser's cookies.
    Browser,
    /// With this `Authorization`.
    As(String),
    /// Lanista does not know who it is.
    Unknown,
}

fn redirect(to: &str) -> Response {
    Response::empty(StatusCode::SEE_OTHER)
        .header(LOCATION, to)
        .header(CACHE_CONTROL, "no-store")
}

/// The Lanista API key that Git sent as the password: `ID.secret`, with the user's ID or name before it.
fn api_key(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, value) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let text = String::from_utf8(STANDARD.decode(value.trim()).ok()?).ok()?;
    let (_, password) = text.split_once(':')?;
    // GitLab's tokens can have a dot too, but they start with a word and a dash, and our user IDs have none
    let (id, _) = password.split_once('.')?;
    (!id.contains('-')).then(|| password.to_owned())
}

/// Signs in to GitLab as this user, and returns the cookies of the session. The browser never sees the signed token,
/// and GitLab does not see whose session the browser had before: it would connect the two accounts.
fn session_in_gitlab(
    service: &Service,
    saved: &Saved,
    user: &User,
    account: &Account,
) -> anyhow::Result<Vec<HeaderValue>> {
    let claims = json!({"sub": user.id(), "name": user.name(), "email": super::email(&account.name),
        "iat": chrono::Utc::now().timestamp()});
    let claims = claims.as_object().cloned().unwrap_or_default();
    let token = sign_token(claims, &saved.jwt_secret, 60);
    let host = saved.url.trim_start_matches("https://");
    let request = http::Request::get(format!(
        "http://{}/users/auth/jwt/callback?jwt={token}",
        service.address()
    ))
    .header(HOST, host.trim_end_matches('/'))
    .header("x-forwarded-proto", "https")
    .body(())?;
    let answer = super::sync::agent().run(request)?;
    let (status, to) = (answer.status(), answer.headers().get(LOCATION));
    let to = to.and_then(|v| v.to_str().ok()).unwrap_or("");
    ensure!(
        status.is_redirection() && !to.contains(SIGN_IN_PAGE),
        "GitLab does not sign {} in: {status} {to}",
        account.name
    );
    let cookies = answer.headers().get_all(SET_COOKIE);
    Ok(cookies.iter().cloned().collect())
}

/// Blocking: it reads the database.
fn decide(ctx: &Ctx, service: &Service, saved: &Saved) -> Result<Decision, ApiError> {
    let account = |user: &User| {
        let account = saved.accounts.get(user.id());
        account.filter(|a| !a.token.is_empty())
    };
    let not_ready = || {
        Decision::Answer(Response::bytes(
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            "Your account on the Git server is not ready yet. Try again in a minute.\n",
        ))
    };
    if ctx.path == ENTER {
        let to = own_path(ctx.query("to"));
        let session = service.sessions.redeem(ctx.query("ticket"));
        let user = match &session {
            Some(session) => user_of(&ctx.app, &service.sessions, session)?,
            None => None,
        };
        let (Some(session), Some(user)) = (session, user) else {
            return Ok(Decision::Answer(sign_in(saved, to)));
        };
        let Some(account) = account(&user) else {
            return Ok(not_ready());
        };
        let cookies = session_in_gitlab(service, saved, &user, account).map_err(|e| {
            tracing::error!("Git server: {e:#}");
            let message = "The Git server did not let you in. Try again in a minute.";
            fail(StatusCode::BAD_GATEWAY, message)
        })?;
        let cookie = format!(
            "{COOKIE_NAME}={session}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
            SESSION_LIFE.as_secs()
        );
        let mut answer = redirect(to).header(SET_COOKIE, &cookie);
        for cookie in cookies {
            answer.headers.append(SET_COOKIE, cookie);
        }
        return Ok(Decision::Answer(answer));
    }
    if let Some(key) = api_key(&ctx.headers) {
        let user = middleware::user_of_key(&ctx.app, &key)?;
        return Ok(account(&user).map_or_else(not_ready, |a| Decision::As(a.authorization())));
    }
    if ctx.headers.contains_key(AUTHORIZATION) {
        return Ok(Decision::Unknown);
    }
    let page = ctx.method == Method::GET && ctx.header(ACCEPT).contains("text/html");
    if signed_in(ctx, &service.sessions, COOKIE_NAME)?.is_some() {
        if ctx.path == "/users/sign_out" {
            let gone = format!("{COOKIE_NAME}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax");
            let home = format!("{}/ui/", saved.home);
            return Ok(Decision::Answer(redirect(&home).header(SET_COOKIE, &gone)));
        }
        if page && ctx.path == SIGN_IN_PAGE {
            return Ok(Decision::Answer(sign_in(saved, "/")));
        }
        return Ok(Decision::Browser);
    }
    if page {
        return Ok(Decision::Answer(sign_in(saved, &ctx.path)));
    }
    Ok(Decision::Unknown)
}

/// The web UI has the user's token, so it can get a ticket.
fn sign_in(saved: &Saved, to: &str) -> Response {
    let to = utf8_percent_encode(own_path(to), NON_ALPHANUMERIC);
    redirect(&format!("{}/ui/#/git?to={to}", saved.home))
}

/// GitLab must not see our cookies: it would be in its hands who is signed in to Lanista.
fn hide_session(headers: &mut HeaderMap) {
    let all: Vec<String> = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|c| c.to_str().ok())
        .flat_map(|c| c.split(';'))
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.starts_with("lanista_"))
        .collect();
    headers.remove(COOKIE);
    if !all.is_empty()
        && let Ok(cookies) = HeaderValue::from_str(&all.join("; "))
    {
        headers.insert(COOKIE, cookies);
    }
}

pub(super) async fn answer(
    app: Arc<App>,
    remote: SocketAddr,
    request: axum::extract::Request,
) -> axum::response::Response {
    let ctx = Ctx::new(app, remote, request);
    let done = tokio::task::spawn_blocking(move || {
        let service = service(&ctx.app);
        let decision = service.saved(&ctx.app).map_err(ApiError::from);
        let decision = decision.and_then(|saved| {
            let again = sign_in(&saved, &ctx.path);
            Ok((decide(&ctx, &service, &saved)?, again))
        });
        (ctx.take_request(), service.address(), decision)
    });
    let Ok((request, address, decision)) = done.await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut request = request.unwrap_or_default();
    let mut again = None;
    match decision {
        Ok((Decision::Answer(response), _)) => return plain(response),
        Ok((Decision::Browser, sign_in)) => {
            hide_session(request.headers_mut());
            again = Some(sign_in);
        }
        Ok((Decision::As(authorization), _)) => {
            let Ok(authorization) = HeaderValue::from_str(&authorization) else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            };
            request.headers_mut().remove(COOKIE);
            request.headers_mut().insert(AUTHORIZATION, authorization);
        }
        Ok((Decision::Unknown, _)) => drop(request.headers_mut().remove(COOKIE)),
        Err(e) => {
            // Git asks for a password again only with this
            let refused = e.status == StatusCode::UNAUTHORIZED;
            let mut response = plain(e.into_response());
            if refused {
                let ask = HeaderValue::from_static("Basic realm=\"Lanista\"");
                response.headers_mut().insert("www-authenticate", ask);
            }
            return response;
        }
    }
    let response = pass_on("The Git server", &address, remote.ip(), None, true, request).await;
    // GitLab's session can end before ours
    let to = response.headers().get(LOCATION);
    let ended = to.is_some_and(|to| to.as_bytes().ends_with(SIGN_IN_PAGE.as_bytes()));
    match again {
        Some(sign_in) if ended => plain(sign_in),
        _ => response,
    }
}

fn plain(response: Response) -> axum::response::Response {
    response
        .into_axum()
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Opens the port while there is a Git server.
pub async fn listen(app: Arc<App>, address: SocketAddr, tls: RustlsConfig) {
    // Only HTTP/1.1: with HTTP/2, one in twenty large pushes of git 2.39 with curl 7.88 (Debian 12) stopped forever
    let mut settings = rustls::ServerConfig::clone(&tls.get_inner());
    settings.alpn_protocols = vec![b"http/1.1".to_vec()];
    let tls = RustlsConfig::from_config(Arc::new(settings));
    let mut open: Option<axum_server::Handle<SocketAddr>> = None;
    loop {
        let (for_check, is_open) = (app.clone(), open.is_some());
        let wanted = tokio::task::spawn_blocking(move || {
            let saved = service(&for_check).saved(&for_check);
            // An update must not close it: people would see that before GitLab is back
            saved.is_ok_and(|s| {
                s.state == State::Running || (is_open && s.state == State::Deploying)
            })
        });
        match (wanted.await.unwrap_or(false), &open) {
            (true, None) => {
                let handle = axum_server::Handle::new();
                let port = server::listen_with(address, tls.clone(), handle.clone(), {
                    let app = app.clone();
                    move |remote, request| answer(app.clone(), remote, request)
                });
                tokio::spawn(async move {
                    if let Err(e) = port.await {
                        tracing::error!("Git server: port {} does not open: {e}", address.port());
                    }
                });
                open = Some(handle);
            }
            (false, Some(handle)) => {
                handle.graceful_shutdown(Some(Duration::from_secs(1)));
                open = None;
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
