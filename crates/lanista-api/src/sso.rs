//! Sign-in with other services (OAuth2, OpenID Connect), as PocketBase did it. The services are in `sso_providers` in
//! config.yml.

use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, json};
use crate::models::{Table, User};
use crate::{dto, signin, users};
use anyhow::{Context, bail, ensure};
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD, Engine};
use http::StatusCode;
use lanista_core::config::SsoProvider;
use lanista_core::{DbResult, Record, crypto};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::form_urlencoded;

const TIMEOUT: Duration = Duration::from_secs(30);
/// How much the clocks may differ, in seconds.
const LEEWAY: f64 = 300.0;
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// What is known about a service, with the settings of this server.
struct Service {
    settings: SsoProvider,
    scopes: Vec<&'static str>,
    pkce: bool,
}

/// Fills in what is known. `None` for a service that is not supported, or has not all it needs.
fn service(mut settings: SsoProvider) -> Option<Service> {
    let (label, scopes, addresses): (_, &[_], _) = match settings.name.as_str() {
        "google" => (
            "Google",
            &[
                "https://www.googleapis.com/auth/userinfo.profile",
                "https://www.googleapis.com/auth/userinfo.email",
            ],
            [
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                "https://www.googleapis.com/oauth2/v3/userinfo",
            ],
        ),
        // The addresses of Microsoft for signing in contain the tenant, so they have to be in the settings
        "microsoft" => (
            "Microsoft",
            &["User.Read"],
            ["", "", "https://graph.microsoft.com/v1.0/me"],
        ),
        "github" => (
            "GitHub",
            &["read:user", "user:email"],
            [
                "https://github.com/login/oauth/authorize",
                "https://github.com/login/oauth/access_token",
                "https://api.github.com/user",
            ],
        ),
        "gitlab" => (
            "GitLab",
            &["read_user"],
            [
                "https://gitlab.com/oauth/authorize",
                "https://gitlab.com/oauth/token",
                "https://gitlab.com/api/v4/user",
            ],
        ),
        "oidc" | "oidc2" | "oidc3" => ("OIDC", &["openid", "email", "profile"], ["", "", ""]),
        other => {
            tracing::warn!("Sign-in with {other:?} is not supported");
            return None;
        }
    };
    let mut scopes = scopes.to_vec();
    if settings.name == "microsoft" && !extra(&settings, "idTokenEmailClaim").is_empty() {
        scopes.push("openid"); // otherwise there is no ID token
    }
    let [auth, token, user] = addresses;
    for (value, default) in [
        (&mut settings.auth_url, auth),
        (&mut settings.token_url, token),
        (&mut settings.user_info_url, user),
        (&mut settings.display_name, label),
    ] {
        if value.is_empty() {
            default.clone_into(value);
        }
    }
    if settings.client_id.is_empty()
        || settings.auth_url.is_empty()
        || settings.token_url.is_empty()
    {
        tracing::warn!(
            "Sign-in with {} needs client_id, auth_url and token_url",
            settings.name
        );
        return None;
    }
    Some(Service {
        pkce: settings.pkce.unwrap_or(true),
        settings,
        scopes,
    })
}

fn extra<'a>(settings: &'a SsoProvider, name: &str) -> &'a str {
    let extra = settings.extra.as_ref();
    extra
        .and_then(|e| e.get(name))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// The services of this server.
fn services(app: &App) -> Vec<Service> {
    let settings = app.config().sso_providers.clone();
    settings.into_iter().filter_map(service).collect()
}

/// `GET /api/collections/users/auth-methods`: how people can sign in, with what a page needs to send them to a service.
pub fn auth_methods(ctx: &Ctx) -> Answer {
    let services: Vec<Value> = services(&ctx.app).iter().map(offer).collect();
    let enabled = !services.is_empty();
    json(
        StatusCode::OK,
        &json!({
            "password": {"enabled": true, "identityFields": ["email"]},
            "oauth2": {"enabled": enabled, "providers": services},
            "mfa": {"enabled": false, "duration": 0},
            "otp": {"enabled": false, "duration": 0},
            // Older pages read these
            "authProviders": if enabled { json!(services) } else { Value::Null },
            "usernamePassword": false,
            "emailPassword": true,
        }),
    )
}

fn offer(service: &Service) -> Value {
    let settings = &service.settings;
    let state = crypto::random_string(30);
    let (mut verifier, mut challenge, mut method) = (String::new(), String::new(), "");
    if service.pkce {
        verifier = crypto::random_string(43);
        challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        method = "S256";
    }
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.append_pair("client_id", &settings.client_id);
    if service.pkce {
        query.append_pair("code_challenge", &challenge);
        query.append_pair("code_challenge_method", method);
    }
    query.append_pair("response_type", "code");
    query.append_pair("scope", &service.scopes.join(" "));
    query.append_pair("state", &state);
    let separator = if settings.auth_url.contains('?') {
        '&'
    } else {
        '?'
    };
    // The page adds its own address at the end
    let url = format!(
        "{}{separator}{}&redirect_uri=",
        settings.auth_url,
        query.finish()
    );
    json!({
        "name": settings.name,
        "displayName": settings.display_name,
        "logo": "",
        "state": state,
        "authURL": url,
        "authUrl": url,
        "codeVerifier": verifier,
        "codeChallenge": challenge,
        "codeChallengeMethod": method,
    })
}

/// What a service gives for the code of a sign-in.
#[derive(Default)]
struct Token {
    access: String,
    refresh: String,
    id: String,
    expiry: String,
}

/// Who somebody is at a service.
#[derive(Debug, Default)]
struct Account {
    id: String,
    name: String,
    username: String,
    /// Only when the service has checked it.
    email: String,
    picture: String,
    raw: Value,
}

impl Service {
    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .proxy(lanista_core::web_proxy::for_ureq())
            .tls_config(lanista_core::tls::ureq_config(false))
            .user_agent("lanista")
            .build()
            .new_agent()
    }

    fn token(&self, code: &str, verifier: &str, redirect: &str) -> anyhow::Result<Token> {
        let s = &self.settings;
        let send = |in_form: bool| -> anyhow::Result<(u16, String)> {
            let mut form = vec![("grant_type", "authorization_code"), ("code", code)];
            if !redirect.is_empty() {
                form.push(("redirect_uri", redirect));
            }
            if self.pkce {
                form.push(("code_verifier", verifier));
            }
            let mut request = Self::agent()
                .post(&s.token_url)
                .header("Accept", "application/json");
            if in_form {
                form.push(("client_id", &s.client_id));
                if !s.client_secret.is_empty() {
                    form.push(("client_secret", &s.client_secret));
                }
            } else {
                let escape =
                    |t: &str| form_urlencoded::byte_serialize(t.as_bytes()).collect::<String>();
                let login = format!("{}:{}", escape(&s.client_id), escape(&s.client_secret));
                let login = format!("Basic {}", BASE64_STANDARD.encode(login));
                request = request.header("Authorization", login);
            }
            let mut answer = request.send_form(form)?;
            Ok((
                answer.status().as_u16(),
                answer.body_mut().read_to_string()?,
            ))
        };
        // The standard way first; some services want the secret in the form
        let mut result = read_token(send(false)?);
        if result.is_err() {
            result = read_token(send(true)?);
        }
        result
    }

    fn get(&self, url: &str, token: &Token) -> anyhow::Result<(u16, Value)> {
        let mut answer = Self::agent()
            .get(url)
            .header("Accept", "application/json")
            .header("Authorization", format!("Bearer {}", token.access))
            .call()?;
        let text = answer.body_mut().read_to_string()?;
        let value = serde_json::from_str(&text).unwrap_or_default();
        Ok((answer.status().as_u16(), value))
    }

    fn account(&self, token: &Token) -> anyhow::Result<Account> {
        let s = &self.settings;
        let oidc = s.name.starts_with("oidc");
        let raw = if oidc && s.user_info_url.is_empty() {
            let issuers = s.extra.as_ref().and_then(|e| e.get("issuers"));
            Value::Object(id_token(&token.id, Some(&s.client_id), issuers)?)
        } else {
            let (status, raw) = self.get(&s.user_info_url, token)?;
            ensure!(status < 400, "the service answers {status}");
            raw
        };
        let text = |field: &str| raw[field].as_str().unwrap_or("").to_owned();
        let number = |field: &str| raw[field].as_i64().filter(|n| *n != 0);
        let number = |field: &str| number(field).map_or_else(String::new, |n| n.to_string());
        let mut account = match s.name.as_str() {
            "microsoft" => Account {
                id: text("id"),
                name: text("displayName"),
                email: microsoft_email(extra(s, "idTokenEmailClaim"), &token.id, text("mail")),
                ..Default::default()
            },
            "github" => Account {
                id: number("id"),
                name: text("name"),
                username: text("login"),
                picture: text("avatar_url"),
                email: self.github_email(token)?,
                ..Default::default()
            },
            "gitlab" => Account {
                id: number("id"),
                name: text("name"),
                username: text("username"),
                picture: text("avatar_url"),
                email: match text("confirmed_at").is_empty() {
                    true => String::new(),
                    false => text("email"),
                },
                ..Default::default()
            },
            _ => Account {
                id: text("sub"),
                name: text("name"),
                username: text("preferred_username"),
                picture: text("picture"),
                email: match is_true(&raw["email_verified"]) {
                    true => text("email"),
                    false => String::new(),
                },
                ..Default::default()
            },
        };
        // Otherwise all without an ID would be the same person
        ensure!(!account.id.is_empty(), "the service gave no ID of the user");
        account.raw = raw;
        Ok(account)
    }

    /// The main address, also when it is private. Without the right to read it, there is none.
    fn github_email(&self, token: &Token) -> anyhow::Result<String> {
        let url = format!("{}/emails", self.settings.user_info_url);
        let (status, emails) = self.get(&url, token)?;
        if matches!(status, 401 | 403 | 404) {
            return Ok(String::new());
        }
        let emails = emails
            .as_array()
            .context("the list of e-mail addresses is wrong")?;
        let main = emails
            .iter()
            .find(|e| e["verified"] == true && e["primary"] == true);
        let main = main.and_then(|e| e["email"].as_str());
        Ok(main.unwrap_or("").to_owned())
    }
}

/// Some services write booleans as text.
fn is_true(value: &Value) -> bool {
    value == &json!(true) || value == "true" || value == "1" || value == 1
}

fn read_token((status, body): (u16, String)) -> anyhow::Result<Token> {
    let answer: Map<String, Value> = serde_json::from_str(&body).unwrap_or_else(|_| {
        form_urlencoded::parse(body.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned().into()))
            .collect()
    });
    let text = |field: &str| answer.get(field).and_then(Value::as_str).unwrap_or("");
    let problem = [text("error"), text("error_description")].join(" ");
    ensure!(
        status < 300 && problem == " ",
        "the service answers {status} {problem}"
    );
    ensure!(
        !text("access_token").is_empty(),
        "the service gave no access_token"
    );
    let seconds = answer.get("expires_in").and_then(|v| match v {
        Value::String(s) => s.parse().ok(),
        v => v.as_i64(),
    });
    let expiry = seconds
        .filter(|s| *s > 0)
        .and_then(chrono::TimeDelta::try_seconds)
        .and_then(|d| chrono::Utc::now().checked_add_signed(d));
    Ok(Token {
        access: text("access_token").into(),
        refresh: text("refresh_token").into(),
        id: text("id_token").into(),
        expiry: expiry.map_or_else(String::new, lanista_core::record::format_time),
    })
}

/// Reads an ID token. Its signature needs no check, because it comes directly from the service over TLS (OpenID
/// Connect Core, 3.1.3.7).
fn id_token(
    token: &str,
    client_id: Option<&str>,
    issuers: Option<&Value>,
) -> anyhow::Result<Map<String, Value>> {
    let claims = crypto::read_token_unchecked(token).context("empty or invalid id_token")?;
    let now = chrono::Utc::now().timestamp() as f64;
    for (claim, sign) in [("exp", -1.0), ("nbf", 1.0), ("iat", 1.0)] {
        if let Some(value) = claims.get(claim) {
            let time = value
                .as_f64()
                .with_context(|| format!("{claim} is no time"))?;
            ensure!(
                (time - now) * sign <= LEEWAY,
                "the time {claim} of the id_token is wrong"
            );
        }
    }
    let has = |claim: &Value, wanted: &str| match claim {
        Value::Array(all) => all.iter().any(|v| v == wanted),
        one => one == wanted,
    };
    if let Some(id) = client_id {
        let audience = claims.get("aud").unwrap_or(&Value::Null);
        ensure!(has(audience, id), "the id_token is for somebody else");
    }
    if let Some(issuers) = issuers.filter(|i| !matches!(i, Value::Null) && **i != json!([])) {
        let issuer = claims.get("iss").and_then(Value::as_str).unwrap_or("");
        ensure!(has(issuers, issuer), "the id_token is from {issuer:?}");
    }
    Ok(claims)
}

/// Which address of Microsoft to trust is a choice of the administrator.
fn microsoft_email(choice: &str, token: &str, mail: String) -> String {
    let claims = || id_token(token, None, None).unwrap_or_default();
    let text = |claims: &Map<String, Value>, name: &str| {
        let value = claims.get(name).and_then(Value::as_str);
        value.unwrap_or("").to_owned()
    };
    let primary = || text(&claims(), "verified_primary_email");
    let verified = || {
        let claims = claims();
        match claims.get("xms_edov").is_some_and(is_true) {
            true => text(&claims, "email"),
            false => String::new(),
        }
    };
    match choice {
        "any_verified" => Some(primary())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(verified),
        "verified_primary_email" => primary(),
        "email_and_xms_edov" => verified(),
        "email" => text(&claims(), "email"),
        _ => mail,
    }
}

fn refused(message: &str) -> ApiError {
    ApiError::pocketbase(StatusCode::BAD_REQUEST, message, json!({}))
}

/// For errors whose reason is only for the log: it can contain what a service sent.
fn because(message: &'static str) -> impl FnOnce(anyhow::Error) -> ApiError {
    move |e| {
        tracing::error!("Sign-in with another service: {message} {e:#}");
        refused(message)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Request {
    provider: String,
    code: String,
    #[serde(rename = "codeVerifier")]
    code_verifier: String,
    #[serde(rename = "redirectURL")]
    redirect: String,
    /// As older pages write it.
    #[serde(rename = "redirectUrl")]
    old_redirect: String,
}

/// `POST /api/collections/users/auth-with-oauth2`
pub fn sign_in(ctx: &Ctx) -> Answer {
    let services = services(&ctx.app);
    if services.is_empty() {
        return Err(ApiError::pocketbase(
            StatusCode::FORBIDDEN,
            "The collection is not configured to allow OAuth2 authentication.",
            json!({}),
        ));
    }
    const LOADING: &str = "An error occurred while loading the submitted data.";
    let body: Request = ctx.json().map_err(|_| refused(LOADING))?;
    let blank = json!({"code": "validation_required", "message": "Cannot be blank."});
    let mut problems = Map::new();
    let service = services.iter().find(|s| s.settings.name == body.provider);
    if body.provider.is_empty() {
        problems.insert("provider".into(), blank.clone());
    } else if service.is_none() {
        let message = format!(
            "Provider with name {} is missing or is not enabled.",
            body.provider
        );
        let problem = json!({"code": "validation_invalid_provider", "message": message});
        problems.insert("provider".into(), problem);
    }
    if body.code.is_empty() {
        problems.insert("code".into(), blank);
    }
    let Some(service) = service.filter(|_| problems.is_empty()) else {
        let data = Value::Object(problems);
        return Err(ApiError::pocketbase(StatusCode::BAD_REQUEST, LOADING, data));
    };

    let redirect = match body.redirect.as_str() {
        "" => &body.old_redirect,
        r => r,
    };
    let token = service
        .token(&body.code, &body.code_verifier, redirect)
        .map_err(because("Failed to fetch OAuth2 token."))?;
    let account = service
        .account(&token)
        .map_err(because("Failed to fetch OAuth2 user."))?;
    let (user, is_new) = find_or_create(ctx, &body.provider, &account)?;
    let user = link(ctx, user, &body.provider, &account)
        .map_err(|e| because("Failed to authenticate.")(e.into()))?;
    let meta = json!({
        "id": account.id,
        "name": account.name,
        "username": account.username,
        "email": account.email,
        "avatarURL": account.picture,
        "avatarUrl": account.picture,
        "rawUser": account.raw,
        "accessToken": token.access,
        "refreshToken": token.refresh,
        "expiry": token.expiry,
        "isNew": is_new,
    });
    signin::signed_in(&ctx.app, &user, Some(meta))
}

/// The user who signed in with this account before, or the one who is signed in already, or the one with its address.
fn find(ctx: &Ctx, provider: &str, account: &Account) -> DbResult<Option<User>> {
    let db = &ctx.app.db;
    let linked: Option<String> = db
        .sql()
        .query_row(
            "SELECT recordRef FROM _externalAuths WHERE collectionRef = ? AND provider = ? AND providerId = ?",
            [Record::new("users").collection_id(), provider, &account.id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = linked
        && let Some(user) = User::by_id(db, &id)?
    {
        return Ok(Some(user));
    }
    if ctx.auth.is_some() {
        return Ok(ctx.auth.clone());
    }
    match account.email.as_str() {
        "" => Ok(None),
        email => User::find(db, "email", email),
    }
}

fn find_or_create(ctx: &Ctx, provider: &str, account: &Account) -> Result<(User, bool), ApiError> {
    let user = find(ctx, provider, account)?;
    if user.as_ref().is_some_and(|u| u.user_id() == "ROOT") {
        return Err(refused("Failed to authenticate."));
    }
    if ctx.app.config().sso_require_existing_user {
        return match user {
            Some(u) if !account.email.is_empty() && u.email() == account.email => Ok((u, false)),
            _ => Err(ApiError::pocketbase(
                StatusCode::FORBIDDEN,
                users::SSO_NEEDS_ACCOUNT,
                json!({}),
            )),
        };
    }
    match user {
        Some(user) => Ok((user, false)),
        None => provision(&ctx.app, account)
            .map(|user| (user, true))
            .map_err(because(
                "Something went wrong while processing your request.",
            )),
    }
}

/// Lets the service that runs as root make an account, because only that can.
fn provision(app: &App, account: &Account) -> anyhow::Result<User> {
    ensure!(
        !account.email.is_empty(),
        "the service gave no e-mail address"
    );
    let name = [account.name.trim(), account.username.trim(), "OAuth2 User"]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or_default();
    let user_id = free_user_id(app, account)?;
    let body = dto::ProvisionOAuth2UserRequest {
        name: name.into(),
        email: account.email.clone(),
        password: crypto::random_string(15),
        proxmox_username: login_name(name).unwrap_or_else(|| user_id.to_lowercase()),
        is_admin: false,
        user_id,
    };
    let now = chrono::Utc::now().timestamp();
    let secret = app.encrypt(&format!("{}|{}|{now}", body.user_id, body.is_admin))?;
    let url = format!(
        "https://127.0.0.1:{}/api/v2/user/provision-oauth2",
        app.config().admin_port
    );
    // No time limit: this runs Ansible. The certificate is our own
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .tls_config(lanista_core::tls::ureq_config(true))
        .build()
        .new_agent();
    let mut answer = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("X-Internal-Token", secret)
        .send(serde_json::to_vec(&body)?)
        .context("cannot ask the admin service for an account")?;
    let text = answer.body_mut().read_to_string()?;
    if answer.status() != StatusCode::CREATED {
        bail!("the admin service answers {}: {text}", answer.status());
    }
    let made: dto::ProvisionOAuth2UserResponse = serde_json::from_str(&text)?;
    User::by_id(&app.db, &made.record_id)?.context("the new user is not in the database")
}

/// A user name for Linux and Proxmox: `Jane Doe` is `jane-doe`.
pub(crate) fn login_name(name: &str) -> Option<String> {
    let name: String = name
        .to_lowercase()
        .replace(' ', "-")
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
        .collect();
    let name = name.trim_matches(['-', '.']);
    let good = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.len() <= 32;
    good.then(|| name.to_owned())
}

/// The initials, with a number when somebody has them already.
fn free_user_id(app: &App, account: &Account) -> DbResult<String> {
    let base = initials(match account.name.trim() {
        "" => &account.username,
        name => name,
    });
    let mut id = base.clone();
    let mut n = 2;
    while users::RESERVED_IDS.contains(&id.as_str())
        || app.db.count("users", "userID = ? COLLATE NOCASE", &[&id])? > 0
    {
        id = format!("{base}{n}");
        n += 1;
    }
    Ok(id)
}

fn initials(name: &str) -> String {
    let words: Vec<String> = name
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(char::is_ascii_alphabetic)
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let id = match &words[..] {
        [] => crypto::random_from(3, LETTERS),
        [one] if one.len() == 1 => format!("{one}{}", crypto::random_from(2, LETTERS)),
        [one] => one[..2].to_owned(),
        [first, .., last] => format!("{}{}", &first[..1], &last[..1]),
    };
    id.to_uppercase()
}

/// Remembers that this account belongs to the user.
fn link(ctx: &Ctx, user: User, provider: &str, account: &Account) -> DbResult<User> {
    ctx.app.db.transaction(|db| {
        // It can have changed since we found it, and the root service writes to the same database
        let mut user = User::by_id(db, user.id())?.unwrap_or(user);
        if !user.verified() {
            // Whoever made this account with a wrong address must not keep a way into it
            if ctx.auth.as_ref() != Some(&user) {
                let password = crypto::hash_password(&crypto::random_string(30));
                let password = password.map_err(|e| lanista_core::DbError::Other(e.to_string()))?;
                user.set("password", password);
            }
            db.sql().execute(
                "DELETE FROM _externalAuths WHERE collectionRef = ? AND recordRef = ?",
                [user.collection_id(), user.id()],
            )?;
        }
        if user.email().is_empty() && !account.email.is_empty() {
            user.set("email", account.email.clone());
        }
        if user.email() == account.email {
            user.set("verified", true);
        }
        db.save(&mut user)?;
        let now = lanista_core::record::format_time(chrono::Utc::now());
        let there: i64 = db.sql().query_row(
            "SELECT COUNT(*) FROM _externalAuths WHERE collectionRef = ? AND provider = ? AND providerId = ? AND recordRef = ?",
            [user.collection_id(), provider, &account.id, user.id()],
            |row| row.get(0),
        )?;
        if there == 0 {
            db.sql().execute(
                "INSERT INTO _externalAuths (collectionRef, recordRef, provider, providerId, created, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                [user.collection_id(), user.id(), provider, &account.id, &now],
            )?;
        }
        Ok(user)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use axum_server::tls_rustls::RustlsConfig;
    use std::sync::Arc;

    /// A service for sign-ins and the service that runs as root, in one. Returns their ports.
    fn pretend(runtime: &tokio::runtime::Runtime, email: &str, app: Arc<App>) -> (u16, u16) {
        let user = json!({"sub": "provider-user", "name": "SSO Regression Account", "email": email, "email_verified": true});
        let provider = axum::Router::new().fallback(move |request: axum::extract::Request| {
            let has_login = request.headers().contains_key("Authorization");
            let answer = match request.uri().path() {
                "/token" => json!({"access_token": "test-token", "expires_in": 60}),
                "/user" if request.headers()["Authorization"] == "Bearer test-token" => {
                    user.clone()
                }
                _ => Value::Null,
            };
            async move {
                assert!(has_login);
                answer.to_string()
            }
        });
        let admin = axum::Router::new().fallback(move |request: axum::extract::Request| {
            let app = app.clone();
            async move {
                let secret = request.headers()["X-Internal-Token"].to_str().unwrap();
                let secret = app.decrypt(secret).unwrap();
                let body = crate::http::read_all(request.into_body()).await.unwrap();
                let body: dto::ProvisionOAuth2UserRequest = serde_json::from_slice(&body).unwrap();
                assert!(secret.starts_with("SA|false|"));
                assert_eq!(body.proxmox_username, "sso-regression-account");
                let mut user = User::create();
                user.set("userID", body.user_id).set("email", body.email);
                user.set("name", body.name).set("userNumber", 9);
                user.set("proxmoxUsername", body.proxmox_username);
                user.set("password", crypto::hash_password(&body.password).unwrap());
                app.db.save(&mut user).unwrap();
                (
                    StatusCode::CREATED,
                    json!({"recordID": user.id()}).to_string(),
                )
            }
        });
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let (cert, key) = (made.cert.pem(), made.signing_key.serialize_pem());
        runtime.block_on(async {
            let _ = Arc::unwrap_or_clone(lanista_core::tls::provider()).install_default();
            let tls = RustlsConfig::from_pem(cert.into(), key.into())
                .await
                .unwrap();
            let (one, two) = (axum_server::Handle::new(), axum_server::Handle::new());
            let any = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
            let server = axum_server::bind(any).handle(one.clone());
            tokio::spawn(server.serve(provider.into_make_service()));
            let server = axum_server::bind_rustls(any, tls).handle(two.clone());
            tokio::spawn(server.serve(admin.into_make_service()));
            let (one, two) = (one.listening().await, two.listening().await);
            (one.unwrap().port(), two.unwrap().port())
        })
    }

    fn call(t: &TestApp, method: &str, action: &str, body: Value) -> (u16, Value) {
        let path = format!("//api/collections/users/{action}");
        let (status, body) = t.call(method, &path, "", body);
        (status.as_u16(), body)
    }

    #[test]
    fn who_may_sign_in() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        // Existing user needed, address at the service, linked before, status, makes an account
        for (needed, email, linked, wanted, makes) in [
            (true, "unknown@example.com", false, 403, false),
            (true, "existing@example.com", false, 200, false),
            (true, "changed@example.com", true, 403, false),
            (true, "", true, 403, false),
            (false, "changed@example.com", true, 200, false),
            (false, "new@example.com", false, 200, true),
            (false, "", false, 400, false),
            (false, "ROOT@example.com", false, 400, false),
        ] {
            let case = format!("{needed} {email} {linked}");
            // The pretended root service works on the database of a second app in the same directory
            let t = testing::app("");
            let (oidc, admin) = pretend(&runtime, email, t.app.clone());
            let config = format!(
                "sso_require_existing_user: {needed}\nadmin_port: {admin}\nsso_providers:\n- name: oidc\n  client_id: test-client\n  auth_url: http://127.0.0.1:{oidc}/auth\n  token_url: http://127.0.0.1:{oidc}/token\n  user_info_url: http://127.0.0.1:{oidc}/user\n"
            );
            std::fs::write(t.app.path("config.yml"), config).unwrap();
            std::thread::sleep(Duration::from_millis(1100)); // until the app looks at the file again
            t.user("ROOT", 1, true);
            let (mut existing, _) = t.user("EX", 2, false);
            existing
                .set("email", "existing@example.com")
                .set("verified", true);
            t.db.save(&mut existing).unwrap();
            if linked {
                t.db.sql()
                    .execute(
                        "INSERT INTO _externalAuths (collectionRef, recordRef, provider, providerId) VALUES (?, ?, 'oidc', 'provider-user')",
                        [existing.collection_id(), existing.id()],
                    )
                    .unwrap();
            }
            let (_, methods) = call(&t, "GET", "auth-methods", Value::Null);
            let offer = &methods["oauth2"]["providers"][0];
            assert!(
                offer["authURL"]
                    .as_str()
                    .unwrap()
                    .ends_with("&redirect_uri=")
            );
            let body = json!({"provider": "oidc", "code": "test-code", "codeVerifier": offer["codeVerifier"], "redirectURL": "http://localhost/callback"});
            let (status, answer) = call(&t, "POST", "auth-with-oauth2", body.clone());
            assert_eq!(status, wanted, "{case}: {answer}");
            if wanted == 200 {
                assert!(!answer["token"].as_str().unwrap().is_empty());
                assert_eq!(answer["meta"]["isNew"], makes, "{case}");
                assert_eq!(answer["record"]["id"] == existing.id(), !makes, "{case}");
                let (_, again) = call(&t, "POST", "auth-with-oauth2", body);
                assert_eq!(again["record"]["id"], answer["record"]["id"], "{case}");
            } else {
                assert!(answer.get("token").is_none());
            }
            if wanted == 403 {
                let message = answer["message"].as_str().unwrap();
                assert!(message.contains("sso_require_existing_user: false"));
            }
            assert_eq!(
                t.db.count("users", "1", &[]).unwrap(),
                2 + i64::from(makes),
                "{case}"
            );
        }
    }

    #[test]
    fn services_of_the_server() {
        let t = testing::app("");
        assert_eq!(
            call(&t, "GET", "auth-methods", Value::Null).1["authProviders"],
            Value::Null
        );
        assert_eq!(call(&t, "POST", "auth-with-oauth2", json!({})).0, 403);

        let t = testing::app(
            "sso_providers:\n  - {name: google, client_id: a}\n  - {name: somebody, client_id: a}\n",
        );
        let (_, methods) = call(&t, "GET", "auth-methods", Value::Null);
        assert_eq!(methods["authProviders"].as_array().unwrap().len(), 1);
        assert_eq!(methods["oauth2"]["providers"][0]["displayName"], "Google");
        let (status, answer) = call(&t, "POST", "auth-with-oauth2", json!({"provider": "x"}));
        assert_eq!(status, 400);
        assert_eq!(
            answer["data"]["provider"]["code"],
            "validation_invalid_provider"
        );
        assert_eq!(answer["data"]["code"]["code"], "validation_required");
    }

    #[test]
    fn id_tokens() {
        let now = chrono::Utc::now().timestamp();
        let sign = |claims: Value| {
            let Value::Object(claims) = claims else {
                unreachable!()
            };
            crypto::sign_token(claims, "x", 60)
        };
        let good = sign(json!({"aud": ["other", "me"], "iss": "https://a", "iat": now}));
        assert!(id_token(&good, Some("me"), Some(&json!(["https://a"]))).is_ok());
        assert!(id_token(&good, Some("you"), None).is_err());
        assert!(id_token(&good, Some("me"), Some(&json!(["https://b"]))).is_err());
        assert!(
            id_token(
                &sign(json!({"aud": "me", "iat": now + 1000})),
                Some("me"),
                None
            )
            .is_err()
        );
        let Value::Object(claims) = json!({"aud": "me"}) else {
            unreachable!()
        };
        assert!(id_token(&crypto::sign_token(claims, "x", -1000), Some("me"), None).is_err());
        assert!(id_token("", None, None).is_err());

        let mail = sign(json!({"email": "a@example.com"}));
        assert_eq!(microsoft_email("", &mail, "b".into()), "b");
        assert_eq!(microsoft_email("email", &mail, "b".into()), "a@example.com");
        assert_eq!(microsoft_email("any_verified", &mail, "b".into()), "");
    }

    #[test]
    fn names() {
        for (name, id) in [
            ("Jane Doe", "JD"),
            ("Jane van Doe", "JD"),
            ("jane", "JA"),
            ("\u{d6}zil Max 3", "ZM"),
        ] {
            assert_eq!(initials(name), id);
        }
        for name in ["", "x", "\u{4e2d}\u{6587}", "42"] {
            assert!(users::USER_ID.is_match(&initials(name)), "{name}");
        }
        assert_eq!(login_name("Jane Doe").as_deref(), Some("jane-doe"));
        assert_eq!(login_name("J; rm -rf /").as_deref(), Some("j-rm--rf"));
        assert_eq!(login_name("\u{4e2d}\u{6587}"), None);
    }
}
