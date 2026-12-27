//! Invite links: people make their own accounts, so that an admin does not have to type them in.
//!
//! Strangers can reach the three calls without a sign-in, so these only write down a request. The service that runs as root
//! looks for approved ones and makes the accounts. It takes nothing from the internet itself.

use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, fail, failed, json, ok};
use crate::models::{Group, Table, User};
use crate::users::{self, NewAccount, RESERVED_IDS, USER_ID};
use crate::{activity, ansible, expiry, groups, signin, sso};
use anyhow::bail;
use chrono::{DateTime, TimeDelta, Utc};
use http::StatusCode;
use lanista_core::record::format_time;
use lanista_core::{Db, DbResult, crypto};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

/// So that a link that got into wrong hands does not fill the list of the admins.
const MAX_WAITING: i64 = 50;
const FORGET_WAITING: TimeDelta = TimeDelta::days(30);
/// The people themselves still ask how it went.
const FORGET_DECIDED: TimeDelta = TimeDelta::days(7);
const LOOK_EVERY: Duration = Duration::from_secs(2);
const CLEAN_EVERY: Duration = Duration::from_secs(60 * 60);

const WAITING: &str = "waiting";
/// Until the account is there.
const APPROVED: &str = "approved";
/// In the error of an approved request, with the login: this account is being made just now.
const MAKING: &str = "making ";
const DONE: &str = "done";
const FAILED: &str = "failed";
const REJECTED: &str = "rejected";

/// Limits of a user; 0 is the default of their group or the server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Limits {
    #[serde(rename = "quotaRAM")]
    ram: i64,
    #[serde(rename = "quotaCPU")]
    cpu: i64,
    #[serde(rename = "quotaVMs")]
    vms: i64,
    #[serde(rename = "quotaRanges")]
    ranges: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Invite {
    id: String,
    name: String,
    group: String,
    max_uses: i64,
    used: i64,
    expires_at: String,
    valid: bool,
    approve: bool,
    #[serde(flatten)]
    limits: Limits,
    created_by: String,
    created: String,
    token: String,
    link: String,
}

#[derive(Debug)]
struct Signup {
    id: String,
    secret: String,
    user_id: String,
    name: String,
    password: String,
    state: String,
    error: String,
    invite: String,
    group: String,
    limits: Limits,
    created: String,
}

const INVITE: &str =
    "id, name, grp, max_uses, used, expires, approve, limits, created_by, created, secret";
const SIGNUP: &str =
    "id, secret, user_id, name, password, state, error, invite_name, grp, limits, created";

/// Without the token and the link.
fn read_invite(row: &Row) -> rusqlite::Result<(Invite, String)> {
    let (max_uses, used): (i64, i64) = (row.get(3)?, row.get(4)?);
    let expires_at: String = row.get(5)?;
    let limits: String = row.get(7)?;
    let in_time = expires_at.is_empty() || expires_at > format_time(Utc::now());
    let invite = Invite {
        id: row.get(0)?,
        name: row.get(1)?,
        group: row.get(2)?,
        max_uses,
        used,
        valid: in_time && (max_uses == 0 || used < max_uses),
        expires_at,
        approve: row.get(6)?,
        limits: serde_json::from_str(&limits).unwrap_or_default(),
        created_by: row.get(8)?,
        created: row.get(9)?,
        token: String::new(),
        link: String::new(),
    };
    Ok((invite, row.get(10)?))
}

fn read_signup(row: &Row) -> rusqlite::Result<Signup> {
    let limits: String = row.get(9)?;
    Ok(Signup {
        id: row.get(0)?,
        secret: row.get(1)?,
        user_id: row.get(2)?,
        name: row.get(3)?,
        password: row.get(4)?,
        state: row.get(5)?,
        error: row.get(6)?,
        invite: row.get(7)?,
        group: row.get(8)?,
        limits: serde_json::from_str(&limits).unwrap_or_default(),
        created: row.get(10)?,
    })
}

fn signups(db: &Db, condition: &str, values: &[&dyn rusqlite::ToSql]) -> DbResult<Vec<Signup>> {
    let sql = db.sql();
    let mut query = sql.prepare(&format!(
        "SELECT {SIGNUP} FROM lanista_signups WHERE {condition} ORDER BY created, id"
    ))?;
    let all = query.query_map(values, read_signup)?;
    Ok(all.collect::<Result<_, _>>()?)
}

fn invites(app: &App) -> anyhow::Result<Vec<Invite>> {
    let found: Vec<(Invite, String)> = {
        let sql = app.db.sql();
        let mut query = sql.prepare(&format!(
            "SELECT {INVITE} FROM lanista_invites ORDER BY created, id"
        ))?;
        let all = query.query_map([], read_invite)?;
        all.collect::<Result<_, _>>()?
    };
    let config = app.config();
    let mut all = Vec::new();
    for (mut invite, secret) in found {
        invite.token = format!("{}.{}", invite.id, app.decrypt(&secret)?);
        invite.link = format!(
            "https://{}:{}/ui/#/signup/{}",
            config.proxmox_public_ip, config.port, invite.token
        );
        all.push(invite);
    }
    Ok(all)
}

/// Compares hashes, so that the time says nothing about the secret.
fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && Sha256::digest(a) == Sha256::digest(b)
}

fn not_valid() -> ApiError {
    fail(
        StatusCode::NOT_FOUND,
        "This invite link is not valid any more. Ask for a new one",
    )
}

/// The invite of a token, when it can still be used.
fn invite_of(app: &App, token: &str) -> Result<Invite, ApiError> {
    let (id, secret) = token.trim().split_once('.').ok_or_else(not_valid)?;
    let found = app.db.sql().query_row(
        &format!("SELECT {INVITE} FROM lanista_invites WHERE id = ?"),
        [id],
        read_invite,
    );
    let found = found
        .optional()
        .map_err(failed("Error reading the invite"))?;
    let (invite, saved) = found.ok_or_else(not_valid)?;
    let saved = app
        .decrypt(&saved)
        .map_err(failed("Error reading the invite"))?;
    if !same(secret, &saved) || !invite.valid {
        return Err(not_valid());
    }
    Ok(invite)
}

fn bad(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

fn body<T: serde::de::DeserializeOwned>(ctx: &Ctx) -> Result<T, ApiError> {
    ctx.json()
        .map_err(|e| bad(format!("invalid body: {}", e.message)))
}

fn admins_only(ctx: &Ctx) -> Result<(), ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "Only admins can invite and approve users",
    ))
}

fn one_line(what: &str, text: &str) -> Result<String, ApiError> {
    let text = text.trim();
    if text.chars().count() > 64 || text.contains(char::is_control) {
        return Err(bad(format!(
            "The {what} must be one line with at most 64 characters"
        )));
    }
    Ok(text.to_owned())
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NewInvite {
    name: String,
    group: String,
    max_uses: i64,
    expires_in: String,
    approve: bool,
    #[serde(flatten)]
    limits: Limits,
}

impl Default for NewInvite {
    fn default() -> Self {
        Self {
            name: String::new(),
            group: String::new(),
            max_uses: 0,
            expires_in: String::new(),
            approve: true,
            limits: Limits::default(),
        }
    }
}

/// `POST /invites`
pub fn create_invite(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let app = &ctx.app;
    let new: NewInvite = body(ctx)?;
    let name = one_line("name", &new.name)?;
    let l = &new.limits;
    if [new.max_uses, l.ram, l.cpu, l.vms, l.ranges]
        .iter()
        .any(|n| *n < 0)
    {
        return Err(bad("The number of uses and the limits cannot be below 0"));
    }
    if !new.group.is_empty() {
        let group = Group::find(&app.db, "name", new.group.as_str())
            .map_err(failed("Error finding group"))?;
        group.ok_or_else(|| {
            fail(
                StatusCode::NOT_FOUND,
                format!("Group {} not found", new.group),
            )
        })?;
    }
    let expires = match new.expires_in.trim() {
        "" => String::new(),
        text => {
            let span = expiry::parse_in(text).filter(|s| *s > TimeDelta::zero());
            let span = span.ok_or_else(|| {
                bad(format!("{text:?} is not a time from now: use weeks, days, hours and minutes, like 7d or 12h"))
            })?;
            format_time(Utc::now() + span)
        }
    };
    let id = crypto::random_string(8);
    let secret = app
        .encrypt(&crypto::random_string(32))
        .map_err(failed("Error saving the invite"))?;
    let limits = serde_json::to_string(l).map_err(failed("Error saving the invite"))?;
    let saved = app.db.sql().execute(
        "INSERT INTO lanista_invites (id, secret, name, grp, max_uses, used, expires, approve, limits, created_by, created) VALUES (?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?)",
        params![id, secret, name, new.group, new.max_uses, expires, new.approve, limits, ctx.user()?.user_id(), format_time(Utc::now())],
    );
    saved.map_err(failed("Error saving the invite"))?;
    let approval = if new.approve { "with" } else { "WITHOUT" };
    ctx.about.lock().push(format!("{approval} approval"));
    let all = invites(app).map_err(failed("Error reading the invites"))?;
    json(StatusCode::CREATED, &all.iter().find(|i| i.id == id))
}

/// `GET /invites`
pub fn list_invites(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let all = invites(&ctx.app).map_err(failed("Error reading the invites"))?;
    json(StatusCode::OK, &all)
}

/// `DELETE /invites/{id}`. Who has signed up already is not touched.
pub fn delete_invite(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let deleted = ctx
        .app
        .db
        .sql()
        .execute(
            "DELETE FROM lanista_invites WHERE id = ?",
            [ctx.param("id")],
        )
        .map_err(failed("Error deleting the invite"))?;
    if deleted == 0 {
        return Err(fail(StatusCode::NOT_FOUND, "There is no such invite"));
    }
    ok("Invite deleted. Accounts that were made with it stay")
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Token {
    invite: String,
    ticket: String,
}

/// `POST /signup/check`, without a sign-in. A POST, so that the token is in no log.
pub fn check_invite(ctx: &Ctx) -> Answer {
    let invite = invite_of(&ctx.app, &body::<Token>(ctx)?.invite)?;
    json(
        StatusCode::OK,
        &serde_json::json!({"approve": invite.approve}),
    )
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewSignup {
    invite: String,
    #[serde(rename = "userID")]
    user_id: String,
    name: String,
    password: String,
}

/// `POST /signup`, without a sign-in.
pub fn sign_up(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let new: NewSignup = body(ctx)?;
    invite_of(app, &new.invite)?; // first: others get to know nothing
    let id = new.user_id.trim();
    if !USER_ID.is_match(id) || id.len() > 20 {
        return Err(bad(
            "The user ID must begin with a letter and have only letters and digits, 20 at most",
        ));
    }
    let taken = || {
        fail(
            StatusCode::CONFLICT,
            format!("The user ID {id} is taken. Choose another one"),
        )
    };
    if RESERVED_IDS.iter().any(|r| r.eq_ignore_ascii_case(id)) {
        return Err(taken());
    }
    let name = one_line("name", &new.name)?;
    if name.is_empty() {
        return Err(bad("Your name is needed"));
    }
    // It ends up in messages to admins, in terminals and in the names of files
    let fine = |c: char| c.is_alphanumeric() || " .,'-".contains(c);
    if !name.chars().all(fine) {
        return Err(bad(
            "The name can only have letters, digits, spaces and . , ' -",
        ));
    }
    signin::check_new_password(&new.password).map_err(|e| bad(e.to_string()))?;
    let password = app
        .encrypt(&new.password)
        .map_err(failed("Error saving the request"))?;
    let (record, secret) = (crypto::random_string(12), crypto::random_string(32));

    // Everything again, together with saving: many may do this at the same moment
    let state = app.db.transaction(|db| -> Result<&str, ApiError> {
        let invite = invite_of(app, &new.invite)?;
        let what = "Error saving the request";
        if users::exists(app, "userID", id, "user")? {
            return Err(taken());
        }
        let count = |condition: &str, value: &str| {
            let query = format!("SELECT count(*) FROM lanista_signups WHERE {condition}");
            db.sql().query_row(&query, [value], |r| r.get::<_, i64>(0))
        };
        let same = "user_id = ? COLLATE NOCASE AND state IN ('waiting', 'approved', 'failed')";
        if count(same, id).map_err(failed(what))? > 0 {
            return Err(taken());
        }
        if count("state = ?", WAITING).map_err(failed(what))? >= MAX_WAITING {
            return Err(fail(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many people wait for approval. Try again later, or ask an admin",
            ));
        }
        let state = if invite.approve { WAITING } else { APPROVED };
        let limits = serde_json::to_string(&invite.limits).map_err(failed(what))?;
        db.sql().execute(
            "INSERT INTO lanista_signups (id, secret, user_id, name, password, state, error, invite, invite_name, grp, limits, created, changed) VALUES (?, ?, ?, ?, ?, ?, '', ?, ?, ?, ?, ?, ?)",
            params![record, hash(&secret), id, name, password, state, invite.id, invite.name, invite.group, limits, format_time(Utc::now()), format_time(Utc::now())],
        ).map_err(failed(what))?;
        db.sql()
            .execute("UPDATE lanista_invites SET used = used + 1 WHERE id = ?", [&invite.id])
            .map_err(failed(what))?;
        Ok(state)
    })?;
    json(
        StatusCode::CREATED,
        &serde_json::json!({"ticket": format!("{record}.{secret}"), "state": state}),
    )
}

fn hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret))
}

/// `POST /signup/status`, without a sign-in: how it goes, for the one who has signed up.
pub fn signup_status(ctx: &Ctx) -> Answer {
    let gone = || fail(StatusCode::NOT_FOUND, "There is no such request any more");
    let ticket = body::<Token>(ctx)?.ticket;
    let (id, secret) = ticket.trim().split_once('.').ok_or_else(gone)?;
    let found =
        signups(&ctx.app.db, "id = ?", &[&id]).map_err(failed("Error reading the request"))?;
    let signup = found
        .into_iter()
        .find(|s| same(&hash(secret), &s.secret))
        .ok_or_else(gone)?;
    // The error is for admins
    json(
        StatusCode::OK,
        &serde_json::json!({"state": signup.state, "userID": signup.user_id}),
    )
}

/// `GET /signups`
pub fn list_signups(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let all = signups(&ctx.app.db, "1", &[]).map_err(failed("Error reading the requests"))?;
    let item = |s: &Signup| {
        serde_json::json!({"userID": s.user_id, "name": s.name, "state": s.state, "error": if s.state == APPROVED { "" } else { &s.error },
            "invite": s.invite, "group": s.group, "created": s.created})
    };
    json(StatusCode::OK, &all.iter().map(item).collect::<Vec<_>>())
}

/// Changes the state of the request of this user, when it is one of `from`.
fn decide(ctx: &Ctx, to: &str, from: &str) -> Result<(), ApiError> {
    admins_only(ctx)?;
    let id = ctx.param("userID");
    let what = "Error saving the decision";
    ctx.app.db.transaction(|db| {
        let open = "user_id = ? COLLATE NOCASE AND state IN ('waiting', 'approved', 'failed')";
        let found = signups(db, open, &[&id]).map_err(failed(what))?;
        let signup = found.first().ok_or_else(|| {
            fail(StatusCode::NOT_FOUND, format!("Nobody with the user ID {id} waits for approval"))
        })?;
        if !from.contains(&signup.state) {
            return Err(fail(StatusCode::CONFLICT, format!("The account of {id} is being made already")));
        }
        set_state(db, signup, to, "").map_err(failed(what))?;
        if to == REJECTED {
            // Somebody else may use the link instead
            db.sql()
                .execute(
                    "UPDATE lanista_invites SET used = max(used - 1, 0) WHERE id = (SELECT invite FROM lanista_signups WHERE id = ?)",
                    [&signup.id],
                )
                .map_err(failed(what))?;
        }
        Ok(())
    })
}

/// The password goes as soon as nobody needs it any more.
fn set_state(db: &Db, signup: &Signup, state: &str, error: &str) -> DbResult<()> {
    let password = if [DONE, REJECTED].contains(&state) {
        ""
    } else {
        &signup.password
    };
    db.sql().execute(
        "UPDATE lanista_signups SET state = ?, error = ?, password = ?, changed = ? WHERE id = ?",
        params![state, error, password, format_time(Utc::now()), signup.id],
    )?;
    Ok(())
}

/// `POST /signups/{userID}/approve`
pub fn approve_signup(ctx: &Ctx) -> Answer {
    decide(ctx, APPROVED, "waiting failed")?;
    ok(format!(
        "Approved. The account of {} is being made, which takes about a minute",
        ctx.param("userID")
    ))
}

/// `POST /signups/{userID}/reject`
pub fn reject_signup(ctx: &Ctx) -> Answer {
    decide(ctx, REJECTED, "waiting failed")?;
    ok(format!(
        "The request of {} is rejected",
        ctx.param("userID")
    ))
}

/// Who waits, for the alerts: ID and text.
pub fn waiting(app: &App) -> DbResult<Vec<(String, String)>> {
    let all = signups(&app.db, "state IN ('waiting', 'failed')", &[])?;
    Ok(all
        .iter()
        .map(|s| {
            let (name, id) = (&s.name, &s.user_id);
            let text = match s.state.as_str() {
                FAILED => format!("The account of {name} ({id}) could not be made: {}. Try again with: lanista users approve {id}", s.error),
                _ => format!("{name} would like to have an account with the user ID {id}. To allow it: lanista users approve {id}"),
            };
            (format!("signup-{}:{}", s.state, s.id), text)
        })
        .collect())
}

/// Makes the accounts of the approved requests, one after the other.
fn work(app: &Arc<App>, playbook: users::Playbook) -> anyhow::Result<()> {
    for signup in signups(&app.db, "state = 'approved'", &[])? {
        let id = &signup.user_id;
        let made = match signup.error.strip_prefix(MAKING) {
            None => make(app, &signup, playbook),
            Some(login) => after_stop(app, &signup, login),
        };
        let (state, error) = match &made {
            Ok(note) => (DONE, note.clone()),
            Err(e) => (FAILED, format!("{e:#}")),
        };
        set_state(&app.db, &signup, state, &error)?;
        if made.is_ok() {
            tracing::info!("{id} signed up with the invite {:?}", signup.invite);
            let details = format!("user {id}, invite {}", signup.invite);
            activity::note_own(app, "added a user", "", &details);
        }
        if !error.is_empty() {
            tracing::error!("the account of {id}: {error}");
        }
    }
    Ok(())
}

/// Lanista was stopped while it made this account.
fn after_stop(app: &App, signup: &Signup, login: &str) -> anyhow::Result<String> {
    if User::find(&app.db, "userID", signup.user_id.as_str())?.is_some() {
        return Ok("Lanista was stopped at the end. Check the group and the limits".into());
    }
    users::clean_up_after_stop(app, &signup.user_id, login);
    bail!("Lanista was stopped while it made the account")
}

/// Returns what did not work although the account is there.
fn make(app: &Arc<App>, signup: &Signup, playbook: users::Playbook) -> anyhow::Result<String> {
    let password = app.decrypt(&signup.password)?;
    let login = sso::login_name(&signup.name);
    let mut user = users::add(
        app,
        NewAccount {
            name: signup.name.clone(),
            user_id: signup.user_id.clone(),
            // Nobody has checked an address, and SSO would let its owner in. This one cannot belong to anybody
            email: format!("{}@users.lanista.invalid", signup.user_id.to_lowercase()),
            logins: login
                .into_iter()
                .chain([signup.user_id.to_lowercase()])
                .collect(),
            password,
        },
        playbook,
        &|login| {
            Ok(set_state(
                &app.db,
                signup,
                APPROVED,
                &format!("{MAKING}{login}"),
            )?)
        },
    )?;
    let mut notes = Vec::new();
    let l = &signup.limits;
    if *l != Limits::default() {
        user.set("quotaRAM", l.ram)
            .set("quotaCPU", l.cpu)
            .set("quotaVMs", l.vms)
            .set("quotaRanges", l.ranges);
        if let Err(e) = app.db.save(&mut user) {
            notes.push(format!("the limits could not be set: {e}"));
        }
    }
    if !signup.group.is_empty() {
        match groups::add_new_member(app, &signup.group, &user) {
            Ok(closed) if closed.is_empty() => {}
            Ok(closed) => notes.push(format!(
                "these ranges of the group {} do not let them in before the next deploy: {}",
                signup.group,
                closed.join(", ")
            )),
            Err(e) => notes.push(format!("could not join the group {}: {e}", signup.group)),
        }
    }
    Ok(notes.join("; "))
}

/// Forgets old requests.
fn clean(app: &App, now: DateTime<Utc>) -> DbResult<usize> {
    let before = |age| format_time(now - age);
    Ok(app.db.sql().execute(
        "DELETE FROM lanista_signups WHERE (state IN ('done', 'rejected') AND changed < ?) OR (state IN ('waiting', 'failed') AND changed < ?)",
        [before(FORGET_DECIDED), before(FORGET_WAITING)],
    )?)
}

/// The service that runs as root makes the accounts, the other one tidies up.
pub fn register_job(app: &Arc<App>) {
    let weak = Arc::downgrade(app); // the app has the scheduler, and would never end
    if app.is_root {
        app.scheduler
            .register("lanista-signups", LOOK_EVERY, move || {
                match weak.upgrade() {
                    Some(app) => work(&app, &ansible::run_add_user),
                    None => Ok(()),
                }
            });
        return;
    }
    app.scheduler
        .register("lanista-signups-clean", CLEAN_EVERY, move || {
            if let Some(app) = weak.upgrade() {
                clean(&app, Utc::now())?;
            }
            Ok(())
        });
}

#[cfg(test)]
mod tests;
