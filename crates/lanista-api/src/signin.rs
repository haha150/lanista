//! Sign-in with a password, with SSO and with a token.

use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, json};
use crate::models::{Table, User};
use crate::users::USER_ID;
use http::StatusCode;
use lanista_core::{DbResult, crypto};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// How long a sign-in lasts.
pub const TOKEN_SECONDS: i64 = 432_000;

/// The secret of this server that signs tokens together with the `tokenKey` of the user, so that changing that key
/// ends all sessions of the user.
fn token_secret(app: &App, user: &User) -> DbResult<String> {
    app.db.transaction(|db| {
        let secret = match db.setting("token_secret")? {
            Some(s) => s,
            None => {
                let new = crypto::random_string(50);
                db.set_setting("token_secret", &new)?;
                new
            }
        };
        Ok(format!("{}{secret}", user.token_key()))
    })
}

/// A token for a user who has signed in.
pub fn new_token(app: &App, user: &User) -> DbResult<String> {
    let claims = [
        ("type", Value::from("auth")),
        ("id", user.id().into()),
        ("collectionId", user.collection_id().into()),
        ("refreshable", true.into()),
    ];
    let claims = claims.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    Ok(crypto::sign_token(
        claims,
        &token_secret(app, user)?,
        TOKEN_SECONDS,
    ))
}

fn sent_token(ctx: &Ctx) -> &str {
    let header = ctx.header(http::header::AUTHORIZATION);
    match header.split_at_checked(7) {
        Some((word, token)) if word.eq_ignore_ascii_case("bearer ") => token,
        _ => header,
    }
}

/// Who sent the token in the Authorization header. `None` without a (valid) one.
pub fn user_from_token(ctx: &Ctx) -> Result<Option<User>, ApiError> {
    let token = sent_token(ctx);
    let Some(claims) = crypto::read_token_unchecked(token) else {
        return Ok(None);
    };
    let id = claims.get("id").and_then(Value::as_str).unwrap_or("");
    let Some(user) = User::by_id(&ctx.app.db, id)? else {
        return Ok(None);
    };
    let valid = crypto::check_token(token, &token_secret(&ctx.app, &user)?);
    Ok(valid
        .filter(|c| c.get("type").is_some_and(|t| t == "auth"))
        .map(|_| user))
}

/// Is this good enough for a new password?
pub fn check_new_password(password: &str) -> anyhow::Result<()> {
    // The database stores no longer ones
    anyhow::ensure!(
        (8..=71).contains(&password.len()),
        "The password must have 8 to 71 characters"
    );
    anyhow::ensure!(
        !password.contains(char::is_control),
        "The password cannot contain line breaks or other control characters"
    );
    Ok(())
}

const MAX_FAILURES: u32 = 10;
const PAUSE: Duration = Duration::from_secs(5 * 60);

/// Slows down guessing. It counts per account and not per address: the address comes from a header the client can set.
/// API keys keep working while an account is paused.
#[derive(Default)]
struct Limiter(Mutex<HashMap<String, (u32, Instant)>>);

impl Limiter {
    /// May somebody try a password now? The try counts at once, so that many at the same time count too.
    fn try_now(&self, account: &str, now: Instant) -> bool {
        let mut tries = self.0.lock();
        tries.retain(|_, (_, last)| now.saturating_duration_since(*last) < PAUSE);
        let (count, last) = tries.entry(account.to_owned()).or_insert((0, now));
        if *count >= MAX_FAILURES {
            return false;
        }
        (*count, *last) = (*count + 1, now);
        true
    }

    fn succeeded(&self, account: &str) {
        self.0.lock().remove(account);
    }
}

fn refused(message: &str, data: Value) -> ApiError {
    ApiError::pocketbase(StatusCode::BAD_REQUEST, message, data)
}

/// `POST /api/collections/users/auth-with-password`
pub fn with_password(ctx: &Ctx) -> Answer {
    let body: Map<String, Value> = ctx.json().map_err(|_| {
        refused(
            "An error occurred while loading the submitted data.",
            json!({}),
        )
    })?;
    let text = |field: &str| body.get(field).and_then(Value::as_str).unwrap_or("");
    let missing: Map<_, _> = ["identity", "password"]
        .into_iter()
        .filter(|f| text(f).is_empty())
        .map(|f| {
            let problem = json!({"code": "validation_required", "message": "Cannot be blank."});
            (f.to_owned(), problem)
        })
        .collect();
    if !missing.is_empty() {
        return Err(refused(
            "An error occurred while validating the submitted data.",
            missing.into(),
        ));
    }

    // Unknown names take as long as wrong passwords, so that nobody can find out who has an account
    static NOBODY: LazyLock<String> =
        LazyLock::new(|| crypto::hash_password(&crypto::random_string(30)).unwrap_or_default());
    LazyLock::force(&NOBODY);
    let wrong = || refused("Failed to authenticate.", json!({}));
    let Some(user) = find_user(&ctx.app, text("identity"))? else {
        crypto::check_hash(text("password"), &NOBODY);
        return Err(wrong()); // only accounts are counted, so made-up names cannot fill the memory
    };
    let limiter = ctx.app.state::<Limiter>();
    if !limiter.try_now(user.id(), Instant::now()) {
        let minutes = PAUSE.as_secs() / 60;
        return Err(ApiError::pocketbase(
            StatusCode::TOO_MANY_REQUESTS,
            &format!(
                "Too many wrong passwords. Try again in {minutes} minutes, or use your API key."
            ),
            json!({}),
        ));
    }
    if !crypto::check_hash(text("password"), user.password()) {
        return Err(wrong());
    }
    limiter.succeeded(user.id());
    signed_in(&ctx.app, &user, None)
}

/// The answer to a sign-in that worked.
pub(crate) fn signed_in(app: &App, user: &User, meta: Option<Value>) -> Answer {
    let mut answer = json!({"record": user.to_json_with_email(), "token": new_token(app, user)?});
    if let Some(meta) = meta {
        answer["meta"] = meta;
    }
    json(StatusCode::OK, &answer)
}

/// `POST /api/collections/users/auth-refresh`: a new token for one that still works.
pub fn refresh(ctx: &Ctx) -> Answer {
    let Some(user) = &ctx.auth else {
        return Err(ApiError::pocketbase(
            StatusCode::UNAUTHORIZED,
            "The request requires valid record authorization token.",
            json!({}),
        ));
    };
    let claims = crypto::read_token_unchecked(sent_token(ctx)).unwrap_or_default();
    // With an API key there is no token to renew
    if !ctx.header("X-API-KEY").is_empty() || claims.get("refreshable") != Some(&true.into()) {
        let answer = json!({"record": user.to_json_with_email(), "token": sent_token(ctx)});
        return json(StatusCode::OK, &answer);
    }
    signed_in(&ctx.app, user, None)
}

/// Finds a user by user ID or e-mail address. Upper and lower case only matter when two users differ in nothing else.
fn find_user(app: &App, name: &str) -> DbResult<Option<User>> {
    let field = if name.contains('@') {
        "email"
    } else if USER_ID.is_match(name) {
        "userID"
    } else {
        return Ok(None);
    };
    let condition = format!("LOWER({field}) = LOWER(?)");
    let found = User::select(&app.db, &condition, &[&name])?;
    let only = found.len() == 1;
    Ok(found
        .into_iter()
        .find(|u| (only || u.get_str(field) == name) && u.user_id() != "ROOT"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};

    fn sign_in(t: &TestApp, identity: &str, password: &str) -> (u16, Value) {
        let body = json!({"identity": identity, "password": password});
        let path = "//api/collections/users/auth-with-password";
        let (status, body) = t.call("POST", path, "", body);
        (status.as_u16(), body)
    }

    fn with_token(t: &TestApp, method: &str, path: &str, header: &str) -> (u16, Value) {
        let request = http::Request::builder()
            .method(method)
            .uri(path)
            .header("Authorization", header)
            .body(axum::body::Body::empty())
            .unwrap();
        let (status, body) = t.send(request);
        (
            status.as_u16(),
            serde_json::from_slice(&body).unwrap_or_default(),
        )
    }

    #[test]
    fn password_sign_in() {
        let t = testing::app("");
        let (mut jd, _) = t.user("JD", 2, false);
        t.user("ROOT", 1, true);
        for name in ["JD", "jd", "JD@example.com", "jd@EXAMPLE.com"] {
            let (status, body) = sign_in(&t, name, "password");
            assert_eq!(status, 200, "{name}: {body}");
            assert_eq!(body["record"]["email"], "JD@example.com");
            assert!(body["record"].get("tokenKey").is_none());
        }
        for (name, password) in [
            ("JD", "wrong"),
            ("XX", "password"),
            ("ROOT", "password"),
            ("root@example.com", "password"),
            ("JD' OR 1=1", "password"),
        ] {
            let (status, body) = sign_in(&t, name, password);
            assert_eq!(
                (status, &body["message"]),
                (400, &json!("Failed to authenticate."))
            );
        }
        let (status, body) = sign_in(&t, "JD", "");
        assert_eq!(status, 400);
        assert_eq!(body["data"]["password"]["code"], "validation_required");

        let token = sign_in(&t, "JD", "password").1["token"]
            .as_str()
            .unwrap()
            .to_owned();
        let who = "/api/v2/whoami";
        assert_eq!(with_token(&t, "GET", who, &token).0, 200);
        assert_eq!(
            with_token(&t, "GET", who, &format!("bearer {token}")).0,
            200
        );
        let path = "/api/collections/users/auth-refresh";
        let (status, body) = with_token(&t, "POST", path, &token);
        assert_eq!(status, 200);
        let new = body["token"].as_str().unwrap();
        assert_eq!(with_token(&t, "GET", who, new).0, 200);
        assert_eq!(with_token(&t, "POST", path, "nothing").0, 401);

        // A new password ends all sessions
        jd = User::by_id(&t.db, jd.id()).unwrap().unwrap();
        jd.set("password", crypto::hash_password("something else").unwrap());
        t.db.save(&mut jd).unwrap();
        assert_eq!(with_token(&t, "GET", who, &token).0, 401);
        assert_eq!(sign_in(&t, "JD", "something else").0, 200);
    }

    #[test]
    fn exact_name_wins_when_several_differ_only_in_case() {
        let t = testing::app("");
        t.user("JD", 2, false);
        t.user("jd", 3, false);
        assert_eq!(sign_in(&t, "jd", "password").1["record"]["userID"], "jd");
        assert_eq!(sign_in(&t, "JD", "password").1["record"]["userID"], "JD");
        assert_eq!(sign_in(&t, "Jd", "password").0, 400);
    }

    #[test]
    fn too_many_wrong_passwords() {
        let t = testing::app("");
        t.user("JD", 2, false);
        t.user("OT", 3, false);
        for _ in 0..MAX_FAILURES {
            assert_eq!(sign_in(&t, "jd", "wrong").0, 400);
        }
        assert_eq!(sign_in(&t, "JD", "password").0, 429);
        assert_eq!(sign_in(&t, "jd@example.com", "password").0, 429);
        assert_eq!(sign_in(&t, "OT", "password").0, 200);

        let (l, start) = (Limiter::default(), Instant::now());
        for _ in 0..MAX_FAILURES {
            assert!(l.try_now("a", start));
        }
        assert!(!l.try_now("a", start + PAUSE / 2));
        assert!(l.try_now("a", start + PAUSE));
        l.succeeded("a");
        assert!(l.0.lock().is_empty());
    }

    #[test]
    fn new_passwords() {
        assert!(check_new_password("12345678").is_ok());
        for bad in ["1234567", "with\nline break", &"x".repeat(72)] {
            assert!(check_new_password(bad).is_err());
        }
    }
}
