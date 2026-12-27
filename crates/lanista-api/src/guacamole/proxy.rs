//! Guacamole at `/guacamole/` of this server.
//!
//! `web_proxy` says how people get in, with a ticket from `POST /guacamole/open`.

use super::{State, service};
use crate::http::{Answer, ApiError, Ctx, Response, fail};
use crate::models::User;
use crate::web_proxy::{SESSION_LIFE, pass_on, signed_in};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, HeaderName, REFERRER_POLICY, SET_COOKIE,
};
use http::{Method, StatusCode};
use serde_json::json;
use sha2::{Digest, Sha256};

const COOKIE_NAME: &str = "lanista_guacamole";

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
    let Some(user) = signed_in(ctx, &service.sessions, COOKIE_NAME)? else {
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
    let who = Some((header, user_name(&user)));
    let (address, remote) = (service.address(), ctx.remote.ip());
    Ok(Response::takeover(async move |request| {
        pass_on("Guacamole", &address, remote, who, false, request).await
    }))
}

/// A user's name in Guacamole, which ignores case. The number keeps "Bob" and "bob" apart.
pub(super) fn user_name(user: &User) -> String {
    format!("{}-{}", user.user_id().to_lowercase(), user.user_number())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn names() {
        let t = testing::app("");
        assert_eq!(user_name(&t.user("Bob", 2, false).0), "bob-2");
        assert_eq!(user_name(&t.user("bob", 3, false).0), "bob-3");
    }
}
