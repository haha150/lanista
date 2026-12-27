//! What happens to every request before its handler: who is it, which range, and does the other service have to do it?

use crate::app::App;
use crate::http::{ApiError, Ctx, Response, fail};
use crate::models::{Range, Table, User};
use crate::routes::API;
use axum::body::Body;
use axum::response::IntoResponse;
use http::{Method, StatusCode};
use lanista_core::crypto;
use std::sync::LazyLock;
use std::time::Duration;

/// Returns an answer when the handler must not run.
pub fn before(ctx: &mut Ctx) -> Result<Option<Response>, ApiError> {
    if ctx.path == "/" {
        return Ok(Some(Response::redirect(
            StatusCode::TEMPORARY_REDIRECT,
            "/ui",
        )));
    }
    if ctx.path.starts_with("/_") || ctx.path.starts_with("/admin") {
        return Err(fail(StatusCode::NOT_FOUND, "not found"));
    }
    ctx.auth = authenticate(ctx)?;
    look_up_user_and_range(ctx)?;
    update_last_active(ctx)?;
    if let Some(response) = choose_service(ctx)? {
        return Ok(Some(response));
    }
    if ctx.auth.is_none() && ctx.path.starts_with(API) && !is_open(ctx) {
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "Authentication failed. Provide a valid API key in the X-API-KEY header or a valid JWT token in the Authorization header.",
        ));
    }
    Ok(None)
}

fn authenticate(ctx: &Ctx) -> Result<Option<User>, ApiError> {
    let key = ctx.header("X-API-KEY");
    if key.is_empty() {
        return crate::signin::user_from_token(ctx);
    }
    user_of_key(&ctx.app, key).map(Some)
}

/// Whose API key it is.
pub fn user_of_key(app: &App, key: &str) -> Result<User, ApiError> {
    let refuse = |message: String| Err(fail(StatusCode::UNAUTHORIZED, message));
    let [user_id, _] = key.split('.').collect::<Vec<_>>()[..] else {
        return refuse("Malformed API Key provided".into());
    };
    let Some(user) = User::find(&app.db, "userID", user_id)? else {
        return refuse("Invalid API key".into());
    };
    if !crypto::check_hash(key, user.hashed_api_key()) {
        return refuse("Invalid API key".into());
    }
    Ok(user)
}

/// `?userID=` lets an admin act for somebody else, `?rangeID=` names a range other than the default one.
fn look_up_user_and_range(ctx: &mut Ctx) -> Result<(), ApiError> {
    let Some(auth) = ctx.auth.clone() else {
        return Ok(());
    };
    let (user_id, range_id) = (
        ctx.query("userID").to_owned(),
        ctx.query("rangeID").to_owned(),
    );
    let is_root_key = auth.user_id() == "ROOT";
    ctx.user = if user_id.is_empty() || user_id == auth.user_id() {
        Some(auth)
    } else if auth.is_admin() {
        let user = User::find(&ctx.app.db, "userID", &user_id)?;
        Some(user.ok_or_else(|| {
            fail(
                StatusCode::BAD_REQUEST,
                format!("User {user_id} from query parameter not found"),
            )
        })?)
    } else {
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "You are not an admin and cannot impersonate other users",
        ));
    };
    ctx.range = if !range_id.is_empty() {
        Some(ctx.accessible_range(&range_id)?)
    } else {
        let default = ctx.user()?.default_range_id();
        if default.is_empty() && is_root_key {
            if !ctx.path.starts_with(&format!("{API}/user")) {
                return Err(fail(
                    StatusCode::FORBIDDEN,
                    "The ROOT key can only be used for user actions",
                ));
            }
            let mut root = Range::create();
            root.set("rangeID", "ROOT")
                .set("name", "ROOT")
                .set("rangeNumber", 1);
            Some(root)
        } else {
            // Access may have been taken away since it became the default. No error here: the user must still
            // be able to choose another one, and `Ctx::range` says so where a range is needed
            let admin = ctx.user()?.is_admin();
            Range::find(&ctx.app.db, "rangeID", default)?
                .filter(|r| admin || ctx.has_range_access(r.range_number()))
        }
    };
    // For the automatic shutdown. Not at every request: the web UI asks all the time
    if let Some(range) = ctx.range.as_ref().filter(|r| !is_root_key && !r.is_new()) {
        let now = chrono::Utc::now();
        if range
            .last_active()
            .is_none_or(|t| (now - t).num_seconds() > 30)
        {
            let now = lanista_core::record::format_time(now);
            let sql = ctx.app.db.sql();
            if let Err(e) = sql.execute(
                "UPDATE ranges SET lastActive = ? WHERE id = ?",
                [now.as_str(), range.id()],
            ) {
                tracing::debug!("Error updating range lastActive: {e}");
            }
        }
    }
    Ok(())
}

fn update_last_active(ctx: &mut Ctx) -> Result<(), ApiError> {
    if ctx.app.is_root {
        return Ok(()); // the other service passed the request on, and has done it
    }
    if let Some(user) = &mut ctx.user {
        user.set_time("lastActive", chrono::Utc::now());
        ctx.app
            .db
            .save(user)
            .map_err(crate::http::failed("Error saving user"))?;
    }
    Ok(())
}

/// Does this request need root?
fn needs_root(ctx: &Ctx) -> bool {
    let Some(path) = ctx.path.strip_prefix(API) else {
        return false;
    };
    ["/user", "/ranges/create", "/diagnostics", "/cluster/setup"]
        .iter()
        .any(|p| path.starts_with(p))
        || (path.starts_with("/range")
            && ctx.method == Method::DELETE
            && !["/range/schedule", "/range/expiry"].contains(&path))
        || (path == "/backups" && ctx.method == Method::POST)
        || crate::tailnets::needs_root(ctx)
}

fn choose_service(ctx: &Ctx) -> Result<Option<Response>, ApiError> {
    if ctx.path == "/api/health" || ctx.app.is_root == needs_root(ctx) {
        return Ok(None);
    }
    let config = ctx.app.config();
    if ctx.app.is_root {
        return Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "The :{} endpoint can only be used for users, making and deleting ranges, backups, and the setup of a cluster. Use the :{} endpoint for all other actions.",
                config.admin_port, config.port
            ),
        ));
    }
    if ctx
        .path
        .starts_with(&format!("{API}/user/provision-oauth2"))
    {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "This endpoint is only available on the admin API",
        ));
    }
    let to = format!("https://127.0.0.1:{}", config.admin_port);
    let remote = ctx.remote;
    Ok(Some(Response::takeover(move |request| {
        pass_on(to, remote, request)
    })))
}

/// The message for handlers that only work in the service that runs as root.
pub fn admin_endpoint_error(app: &App, command: &str) -> ApiError {
    let port = app.config().admin_port;
    fail(
        StatusCode::FORBIDDEN,
        format!(
            "You must use the lanista-admin server on 127.0.0.1:{port} to use this endpoint.\n\
             Use SSH to tunnel to this port with the command: ssh -L {port}:127.0.0.1:{port} root@<lanista IP>\n\
             In a different terminal re-run the {command} command with --url https://127.0.0.1:{port}"
        ),
    )
}

/// People with an invite link do not have an account yet.
fn is_signup(ctx: &Ctx) -> bool {
    let path = ctx.path.strip_prefix(API).unwrap_or_default();
    ["/signup", "/signup/check", "/signup/status"].contains(&path)
}

/// The addresses that do not need a sign-in: the console has a ticket, a sign-up an invite, and the main service adds
/// SSO users.
fn is_open(ctx: &Ctx) -> bool {
    ctx.path.starts_with(&format!("{API}/vm/console/view"))
        || (ctx.method == Method::POST && is_signup(ctx))
        || (ctx.app.is_root
            && ctx.path == format!("{API}/user/provision-oauth2")
            && ctx.remote.ip().is_loopback())
}

type Client = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    Body,
>;

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    let https = hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(lanista_core::tls::client_config(true)) // our own certificate
        .https_only()
        .enable_http1()
        .build();
    hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .pool_idle_timeout(Duration::from_secs(30))
        .build(https)
});

/// Sends a request to another server (`to` has no path) and returns its answer.
pub async fn pass_on(
    to: String,
    remote: std::net::SocketAddr,
    request: axum::extract::Request,
) -> axum::response::Response {
    let (mut parts, body) = request.into_parts();
    let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
    let Ok(uri) = format!("{to}{path}").parse() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    parts.uri = uri;
    parts.version = http::Version::HTTP_11;
    for name in [
        "connection",
        "keep-alive",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        parts.headers.remove(name);
    }
    if let Ok(ip) = remote.ip().to_string().parse() {
        parts.headers.insert("x-forwarded-for", ip);
    }
    match CLIENT.request(http::Request::from_parts(parts, body)).await {
        Ok(answer) => {
            let mut answer = answer.map(Body::new);
            // These are about the connection between the two servers
            for name in ["connection", "keep-alive", "transfer-encoding"] {
                answer.headers_mut().remove(name);
            }
            answer
        }
        Err(e) => {
            tracing::error!("{to} does not answer: {e}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::testing;
    use axum::body::Body;
    use serde_json::{Value, json};

    fn error(answer: (http::StatusCode, Value)) -> (u16, String) {
        (
            answer.0.as_u16(),
            answer.1["error"].as_str().unwrap_or("").to_owned(),
        )
    }

    #[test]
    fn default_range_needs_access_too() {
        let t = testing::app("proxmox_node: pve\n");
        let (mut jd, key) = t.user("JD", 2, false);
        t.range("OTHER", 4);
        let get = |path: &str| error(t.call("GET", path, &key, Value::Null));
        assert!(!get("/range/config").1.contains("not found for user"));
        jd.set("defaultRangeID", "OTHER");
        t.db.save(&mut jd).unwrap();
        let (status, message) = get("/range/config");
        assert_eq!(status, 404);
        assert!(
            message.contains("Range OTHER not found for user JD"),
            "{message}"
        );
        assert_eq!(get("/none").1, "not found"); // other requests still work
    }

    #[test]
    fn who_may_ask() {
        let t = testing::app("proxmox_node: pve\n");
        let (jd, key) = t.user("JD", 2, false);
        let (_, admin) = t.user("AD", 3, true);
        t.range("OTHER", 4);
        let get = |path: &str, key: &str| error(t.call("GET", path, key, Value::Null));
        assert_eq!(get("/none", "").0, 401);
        assert_eq!(get("/none", "JD").1, "Malformed API Key provided");
        assert_eq!(get("/none", "XX.1").1, "Invalid API key");
        assert_eq!(get("/none", "JD.1").1, "Invalid API key");
        assert_eq!(get("/none", &key), (404, "not found".into()));
        assert_eq!(get("/none?userID=AD", &key).0, 401);
        assert_eq!(get("/none?userID=JD", &admin).0, 404);
        assert_eq!(get("/none?userID=XX", &admin).0, 400);
        assert_eq!(
            get("/none?rangeID=XX", &key).1,
            "Range XX not found: not in database"
        );
        assert_eq!(
            get("/none?rangeID=OTHER", &key).1,
            "User JD does not have access to range OTHER"
        );
        assert_eq!(get("/none?rangeID=OTHER", &admin).1, "not found");
        let jd = crate::models::Table::by_id(&t.db, jd.id()).unwrap();
        assert!(jd.is_some_and(|u: crate::models::User| u.last_active().is_some()));
    }

    #[test]
    fn tokens() {
        let t = testing::app("");
        let (mut jd, _) = t.user("JD", 2, false);
        let token = crate::signin::new_token(&t, &jd).unwrap();
        let status = |token: &str| {
            let request = http::Request::get("/api/v2/none")
                .header("Authorization", token)
                .body(Body::empty());
            t.send(request.unwrap()).0.as_u16()
        };
        assert_eq!(status(&token), 404);
        assert_eq!(status(&format!("Bearer {token}")), 404);
        assert_eq!(status(&token[..token.len() - 4]), 401);
        jd.set("tokenKey", "another-key-another-key-another-key");
        t.db.save(&mut jd).unwrap();
        assert_eq!(status(&token), 401);
    }

    #[test]
    fn root_does_only_what_needs_root() {
        let t = testing::root_app("admin_port: 9001\n");
        let (_, key) = t.user("JD", 2, true);
        let (status, message) = error(t.call("GET", "/none", &key, json!(null)));
        assert!(
            status == 500 && message.starts_with("The :9001 endpoint can only be used"),
            "{message}"
        );
        // Nobody listens there
        let t = testing::app("admin_port: 1\n");
        let (_, key) = t.user("JD", 2, true);
        assert_eq!(t.call("GET", "/user", &key, json!(null)).0, 502);
    }
}
