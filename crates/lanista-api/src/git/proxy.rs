//! The port of the Git server, where Lanista passes requests on to Forgejo and says who the user is.
//!
//! - A browser gets in like into Guacamole, see `web_proxy`.
//! - Git uses the user's Lanista API key as the password.
//! - Everything else, such as a token that somebody made in Forgejo, is for Forgejo to check.

use super::{Saved, Service, State, service};
use crate::app::App;
use crate::http::{ApiError, Ctx, Response};
use crate::models::User;
use crate::web_proxy::{SESSION_LIFE, pass_on, signed_in};
use crate::{middleware, server};
use axum::response::IntoResponse;
use axum_server::tls_rustls::RustlsConfig;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::header::{
    ACCEPT, AUTHORIZATION, CACHE_CONTROL, COOKIE, HeaderName, LOCATION, SET_COOKIE,
};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Where a ticket becomes a session. Forgejo has no names that start with a dash.
pub(super) const ENTER: &str = "/-lanista";
const COOKIE_NAME: &str = "lanista_git";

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
    /// With the name in Forgejo, or as somebody that Forgejo has to check.
    PassOn(Option<String>),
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
    // The tokens of Forgejo have no dot
    password.contains('.').then(|| password.to_owned())
}

/// Blocking: it reads the database.
fn decide(ctx: &Ctx, service: &Service, saved: &Saved) -> Result<Decision, ApiError> {
    let name = |user: &User| saved.accounts.get(user.id()).cloned();
    if ctx.path == ENTER {
        let to = own_path(ctx.query("to"));
        let Some(session) = service.sessions.redeem(ctx.query("ticket")) else {
            return Ok(Decision::Answer(sign_in(saved, to)));
        };
        let cookie = format!(
            "{COOKIE_NAME}={session}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
            SESSION_LIFE.as_secs()
        );
        return Ok(Decision::Answer(redirect(to).header(SET_COOKIE, &cookie)));
    }
    if let Some(key) = api_key(&ctx.headers) {
        let user = middleware::user_of_key(&ctx.app, &key)?;
        return Ok(match name(&user) {
            Some(name) => Decision::PassOn(Some(name)),
            None => Decision::Answer(Response::bytes(
                StatusCode::FORBIDDEN,
                "text/plain; charset=utf-8",
                "Your account on the Git server is not ready yet. Try again in a minute.\n",
            )),
        });
    }
    if ctx.headers.contains_key(AUTHORIZATION) {
        return Ok(Decision::PassOn(None));
    }
    if let Some(name) = signed_in(ctx, &service.sessions, COOKIE_NAME)?
        .as_ref()
        .and_then(name)
    {
        if ctx.path == "/user/logout" {
            let gone = format!("{COOKIE_NAME}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax");
            let home = format!("{}/ui/", saved.home);
            return Ok(Decision::Answer(redirect(&home).header(SET_COOKIE, &gone)));
        }
        return Ok(Decision::PassOn(Some(name)));
    }
    if ctx.method == Method::GET && ctx.header(ACCEPT).contains("text/html") {
        return Ok(Decision::Answer(sign_in(saved, &ctx.path)));
    }
    Ok(Decision::PassOn(None))
}

/// The web UI has the user's token, so it can get a ticket.
fn sign_in(saved: &Saved, to: &str) -> Response {
    let to = utf8_percent_encode(own_path(to), NON_ALPHANUMERIC);
    redirect(&format!("{}/ui/#/git?to={to}", saved.home))
}

/// Forgejo must not see our cookie: it would be in its hands who is signed in to Lanista.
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
        let decision =
            decision.and_then(|saved| Ok((decide(&ctx, &service, &saved)?, saved.auth_header)));
        (ctx.take_request(), service.address(), decision)
    });
    let Ok((request, address, decision)) = done.await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let (who, header) = match decision {
        Ok((Decision::PassOn(who), header)) => (who, header),
        Ok((Decision::Answer(response), _)) => return plain(response),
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
    };
    let Ok(header) = HeaderName::try_from(header) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let mut request = request.unwrap_or_default();
    hide_session(request.headers_mut());
    if who.is_some() {
        request.headers_mut().remove(AUTHORIZATION);
    }
    pass_on(
        "The Git server",
        &address,
        remote.ip(),
        (header, who),
        true,
        request,
    )
    .await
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
    let mut open: Option<axum_server::Handle> = None;
    loop {
        let (for_check, is_open) = (app.clone(), open.is_some());
        let wanted = tokio::task::spawn_blocking(move || {
            let saved = service(&for_check).saved(&for_check);
            // An update must not close it: people would see that before Forgejo is back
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
