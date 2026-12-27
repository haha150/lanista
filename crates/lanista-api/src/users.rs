//! Users.

use crate::ansible::{self, AnsibleError};
use crate::app::App;
use crate::dto;
use crate::http::{Answer, ApiError, Ctx, fail, failed, json, ok};
use crate::middleware::admin_endpoint_error;
use crate::models::{Blueprint, Range, Table, User};
use crate::{
    default_range, host_users, network, provisioning, proxmox, ranges, signin, user_wireguard,
};
use anyhow::{Context, ensure};
use http::StatusCode;
use lanista_core::{DbError, crypto};
use regex::Regex;
use serde_json::{Map, Value, json as value};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

/// What a user ID may look like.
pub static USER_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9]{0,20}$").expect("a correct pattern"));

/// ADMIN is the pool for VMs that all can use, SHARED the one for templates, CICD the user of the tests of Lanista.
/// Proxmox says that it made a pool 0, but does not make it.
pub(crate) const RESERVED_IDS: [&str; 5] = ["ADMIN", "ROOT", "CICD", "SHARED", "0"];

pub const SSO_NEEDS_ACCOUNT: &str = "SSO requires an existing Lanista account with a matching email address. Ask an administrator to create your account or set sso_require_existing_user: false in /opt/lanista/config.yml to allow automatic account creation.";

fn bad(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

/// Like `failed`, with all reasons of an `anyhow` error.
fn because(what: &str) -> impl FnOnce(anyhow::Error) -> ApiError {
    move |e| failed(what)(format!("{e:#}"))
}

/// Runs one of the playbooks for users.
pub(crate) type Playbook<'a> = &'a dyn Fn(&App, Map<String, Value>) -> Result<String, AnsibleError>;

/// Makes the account of a user everywhere: range, host, Proxmox, database. `user` has the name, IDs, e-mail address
/// and `isAdmin` already. Returns the API key. After an error, nothing is left. Hold `provisioning::lock()`, and check
/// before that nothing with these names exists: the clean-up would remove it.
///
/// This is no database transaction: it takes many seconds, in which nobody else could save anything.
pub fn create(app: &App, user: &mut User, password: &str) -> anyhow::Result<String> {
    create_with(app, user, password, &ansible::run_add_user)
}

fn create_with(
    app: &App,
    user: &mut User,
    password: &str,
    playbook: Playbook,
) -> anyhow::Result<String> {
    let created = provision(app, user, password, playbook);
    if created.is_err() {
        clean_up(app, user);
    }
    created
}

fn provision(
    app: &App,
    user: &mut User,
    password: &str,
    playbook: Playbook,
) -> anyhow::Result<String> {
    user.set("password", crypto::hash_password(password)?)
        .set("proxmoxPassword", app.encrypt(password)?)
        .set("proxmoxRealm", "pam");
    let number = default_range::next_user_number(app)?;
    ensure!(number <= 150, "cannot create more than 150 users");
    user.set("userNumber", number);
    default_range::create_for_bootstrap(app, user).context("creating default range")?;

    let mut vars = playbook_vars(user);
    vars.insert("proxmox_password".into(), password.into());
    let ip = app.config().proxmox_public_ip.clone();
    vars.insert("proxmox_public_ip".into(), ip.into());
    let has_range = !user.default_range_id().is_empty();
    vars.insert("user_has_default_range".into(), has_range.into());
    playbook(app, vars)
        .map_err(|e| anyhow::anyhow!("running add-user playbook: {e} (output: {})", e.output))?;

    let api_key = crypto::new_api_key(user.user_id());
    let hash = crypto::hash_api_key(&api_key).context("hashing API key")?;
    user.set("hashedAPIKey", hash);
    let (name, realm) = (user.proxmox_username(), user.proxmox_realm());
    let (id, secret) = proxmox::create_user_token(app, name, realm, password)
        .context("creating Proxmox API token")?;
    let secret = app.encrypt(&secret);
    user.set("proxmoxTokenID", id).set(
        "proxmoxTokenSecret",
        secret.context("encrypting Proxmox token secret")?,
    );
    if has_range {
        default_range::grant_proxmox_access(app, user)
            .context("granting Proxmox access to default range")?;
    }
    app.db.save(user).context("saving user")?;
    Ok(api_key)
}

fn playbook_vars(user: &User) -> Map<String, Value> {
    let vars = value!({
        "username": user.proxmox_username(),
        "user_id": user.user_id(),
        "user_number": user.user_number(),
        "user_is_admin": user.is_admin(),
    });
    match vars {
        Value::Object(vars) => vars,
        _ => Map::new(),
    }
}

/// Removes what `provision` made before it failed. The user itself is saved last, so it is not in the database.
fn clean_up(app: &App, user: &User) {
    let name = user.proxmox_username();
    let range = || -> anyhow::Result<()> {
        let id = user.default_range_id();
        if id.is_empty() {
            return Ok(());
        }
        if let Some(range) = Range::find(&app.db, "rangeID", id)? {
            app.db.delete(&range)?;
            network::manage_range_network(app, id, range.range_number(), false)?;
        }
        Ok(())
    };
    for (what, done) in [
        ("host user", host_users::remove(app, name)),
        ("Proxmox user", proxmox::remove_user(app, name, "pam")),
        ("pool", proxmox::remove_pool(app, user.user_id())),
        ("default range", range()),
    ] {
        if let Err(e) = done {
            tracing::error!("cannot remove the {what} of {}: {e:#}", user.user_id());
        }
    }
}

pub(crate) fn exists(app: &App, field: &str, id: &str, what: &str) -> Result<bool, ApiError> {
    // Tailnets, and files on some computers, do not know "Bob" from "bob"
    let condition = format!("`{field}` = ? COLLATE NOCASE");
    let count = app.db.count("users", &condition, &[&id]);
    let what = format!("Error checking if {what} already exists");
    Ok(count.map_err(failed(&what))? > 0)
}

fn new_user(name: String, id: String, email: String, is_admin: bool, username: String) -> User {
    let mut user = User::create();
    user.set("name", name)
        .set("userID", id)
        .set("email", email)
        .set("isAdmin", is_admin)
        .set("proxmoxUsername", username);
    user
}

pub fn add_user(ctx: &Ctx) -> Answer {
    add_user_with(ctx, &ansible::run_add_user)
}

fn add_user_with(ctx: &Ctx, playbook: Playbook) -> Answer {
    let app = &ctx.app;
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "You are not an admin and cannot add users",
        ));
    }
    if !app.is_root {
        return Err(admin_endpoint_error(app, "lanista users add"));
    }
    let mut body: dto::AddUserRequest = ctx.json().unwrap_or_default();
    if body.name.is_empty() || body.user_id.is_empty() {
        return Err(bad("Name and userID are required"));
    }
    if !USER_ID.is_match(&body.user_id) {
        return Err(bad("provided userID does not match ^[A-Za-z0-9]{1,20}$"));
    }
    if RESERVED_IDS.contains(&body.user_id.as_str()) {
        return Err(bad(format!("{} is a reserved user ID", body.user_id)));
    }
    if body.email.is_empty() {
        return Err(bad("Email is required"));
    }
    if body.password.is_empty() {
        body.password = crypto::random_string(15);
    }
    if body.password.len() < 8 {
        return Err(bad("Password must be at least 8 characters long"));
    }
    signin::check_new_password(&body.password).map_err(|e| bad(e.to_string()))?;

    let _guard = provisioning::lock();
    if exists(app, "userID", &body.user_id, "user")? {
        return Err(bad("User with that ID already exists"));
    }
    let username = body.name.to_lowercase().replace(' ', "-");
    if exists(app, "proxmoxUsername", &username, "username")? {
        return Err(bad("User with that name already exists"));
    }
    if host_users::exists(app, &username) {
        return Err(bad(
            "User with that name already exists on the host system. Lanista uses the PAM for user authentication, so you must use a unique username for each Lanista user.",
        ));
    }
    check_pool(app, &body.user_id)?;
    let mut user = new_user(body.name, body.user_id, body.email, body.is_admin, username);
    let api_key = create_with(app, &mut user, &body.password, playbook)
        .map_err(because("Error provisioning user"))?;
    let response = dto::AddUserResponse {
        name: user.name().into(),
        user_id: user.user_id().into(),
        date_created: user.created().into(),
        date_last_active: user.updated().into(),
        is_admin: user.is_admin(),
        proxmox_username: user.proxmox_username().into(),
        api_key,
    };
    json(StatusCode::CREATED, &response)
}

fn check_pool(app: &App, id: &str) -> Result<(), ApiError> {
    if proxmox::pool_exists(app, id) {
        return Err(bad(format!("Pool with the name {id} already exists")));
    }
    Ok(())
}

/// An account that nobody has typed in for somebody else.
pub(crate) struct NewAccount {
    pub name: String,
    pub user_id: String,
    pub email: String,
    /// Names for Linux and Proxmox. The first free one is taken.
    pub logins: Vec<String>,
    pub password: String,
}

/// Makes the account, never of an admin. `begin` gets the login just before anything is made.
pub(crate) fn add(
    app: &App,
    new: NewAccount,
    playbook: Playbook,
    begin: &dyn Fn(&str) -> anyhow::Result<()>,
) -> anyhow::Result<User> {
    let _guard = provisioning::lock();
    let text = |e: ApiError| anyhow::anyhow!("{}", e.message);
    let id = &new.user_id;
    let range = Range::select(&app.db, "rangeID = ? COLLATE NOCASE", &[id])?;
    ensure!(
        !exists(app, "userID", id, "user").map_err(text)? && range.is_empty(),
        "a user or range with the ID {id} exists already"
    );
    check_pool(app, id).map_err(text)?;
    let mut free = None;
    for login in new.logins {
        if !exists(app, "proxmoxUsername", &login, "username").map_err(text)?
            && !host_users::exists(app, &login)
        {
            free = Some(login);
            break;
        }
    }
    let login = free.context("a user with that name exists already")?;
    begin(&login)?;
    let mut user = new_user(new.name, new.user_id, new.email, false, login);
    create_with(app, &mut user, &new.password, playbook)?;
    Ok(user)
}

/// Removes what `add` left when Lanista was stopped in the middle of it. Nothing with these names was there before.
pub(crate) fn clean_up_after_stop(app: &App, id: &str, login: &str) {
    let _guard = provisioning::lock();
    let mut user = new_user(String::new(), id.into(), String::new(), false, login.into());
    user.set("defaultRangeID", id);
    clean_up(app, &user);
}

/// The main service made `token` from the request, less than 30 seconds ago: `userID|isAdmin|time`, encrypted.
fn check_internal_token(app: &App, token: &str, id: &str, is_admin: bool) -> anyhow::Result<()> {
    let text = app.decrypt(token).context("invalid internal token")?;
    let parts: Vec<&str> = text.splitn(3, '|').collect();
    let [token_id, token_admin, time] = parts[..] else {
        anyhow::bail!("malformed internal token");
    };
    ensure!(token_id == id, "token userID mismatch");
    ensure!(
        token_admin == is_admin.to_string(),
        "token isAdmin mismatch"
    );
    let time: i64 = time.parse().ok().context("invalid timestamp in token")?;
    let now = chrono::Utc::now().timestamp();
    ensure!(now.abs_diff(time) <= 30, "token expired");
    Ok(())
}

/// The main service asks the one that runs as root for the account of a new user from a sign-in service.
pub fn provision_oauth2_user(ctx: &Ctx) -> Answer {
    provision_oauth2_user_with(ctx, &ansible::run_add_user)
}

fn provision_oauth2_user_with(ctx: &Ctx, playbook: Playbook) -> Answer {
    let app = &ctx.app;
    let forbidden = |message: String| fail(StatusCode::FORBIDDEN, message);
    if !app.is_root {
        return Err(forbidden(
            "This endpoint is only available on the admin API".into(),
        ));
    }
    let ip = ctx.remote.ip();
    if ip != Ipv4Addr::LOCALHOST && ip != Ipv6Addr::LOCALHOST {
        return Err(forbidden(
            "This endpoint is only available from localhost".into(),
        ));
    }
    let body: dto::ProvisionOAuth2UserRequest = ctx
        .json()
        .map_err(|e| bad(format!("Invalid request body: {}", e.message)))?;
    let needed = [
        &body.name,
        &body.email,
        &body.user_id,
        &body.password,
        &body.proxmox_username,
    ];
    if needed.iter().any(|v| v.is_empty()) {
        return Err(bad(
            "name, email, userID, password, and proxmoxUsername are required",
        ));
    }
    let token = ctx.header("X-Internal-Token");
    if token.is_empty() {
        return Err(forbidden("Missing internal token".into()));
    }
    check_internal_token(app, token, &body.user_id, body.is_admin)
        .map_err(|e| forbidden(format!("Token validation failed: {e:#}")))?;
    if app.config().sso_require_existing_user {
        return Err(ApiError::pocketbase(
            StatusCode::FORBIDDEN,
            SSO_NEEDS_ACCOUNT,
            value!({}),
        ));
    }
    let _guard = provisioning::lock();
    if exists(app, "userID", &body.user_id, "user")? {
        return Err(bad("User with that ID already exists"));
    }
    if exists(app, "proxmoxUsername", &body.proxmox_username, "username")? {
        return Err(bad("User with that proxmox username already exists"));
    }
    if host_users::exists(app, &body.proxmox_username) {
        return Err(bad("User with that name already exists on the host system"));
    }
    check_pool(app, &body.user_id)?;
    let mut user = new_user(
        body.name,
        body.user_id,
        body.email,
        body.is_admin,
        body.proxmox_username,
    );
    create_with(app, &mut user, &body.password, playbook)
        .map_err(because("Error provisioning user"))?;
    let record_id = user.id().to_owned();
    json(
        StatusCode::CREATED,
        &dto::ProvisionOAuth2UserResponse { record_id },
    )
}

pub fn delete_user(ctx: &Ctx) -> Answer {
    delete_user_with(ctx, &ansible::run_delete_user)
}

fn delete_user_with(ctx: &Ctx, playbook: Playbook) -> Answer {
    let app = &ctx.app;
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot delete users",
        ));
    }
    if !app.is_root {
        return Err(admin_endpoint_error(app, "lanista users rm"));
    }
    let id = ctx.param("userID");
    if id.is_empty() {
        return Err(bad("userID not provided"));
    }
    // The playbook would delete the home directory of Ansible that it runs from
    if ctx.auth.as_ref().is_some_and(|u| u.user_id() == id) {
        return Err(bad("You cannot remove yourself"));
    }
    if id == "ROOT" {
        return Err(bad("You cannot delete the root user"));
    }
    let _guard = provisioning::lock();
    let user = User::find(&app.db, "userID", id)
        .map_err(failed("Error finding user"))?
        .ok_or_else(|| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "User was not found in the Lanista database: sql: no rows in result set",
            )
        })?;

    // The range goes first: when that fails, the user is still complete and the admin can try again.
    // It is the range that was made with the user, not their default range: that can be one of a colleague
    if ctx.query("deleteRange") == "true" {
        let range = Range::find(&app.db, "rangeID", id).map_err(failed("Error finding range"))?;
        if let Some(range) = range {
            ranges::stop_deploy(app, &range)
                .map_err(because(&format!("Error stopping the deploy of range {id}")))?;
            ranges::delete_range_resources(&ctx.caller()?, &range, true)
                .map_err(|e| failed("Error deleting range resources")(e.message))?;
        }
    }
    playbook(app, playbook_vars(&user)).map_err(|e| {
        let message = format!("Error running ansible playbook: {e} (output: {})", e.output);
        fail(StatusCode::INTERNAL_SERVER_ERROR, message)
    })?;
    proxmox::remove_user(app, user.proxmox_username(), "pam")
        .map_err(because("Error removing user from Proxmox"))?;
    host_users::remove(app, user.proxmox_username())
        .map_err(because("Error removing user from host system"))?;
    delete_record(app, &user).map_err(failed("Error deleting user"))?;
    ok("User deleted")
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct SetAdmin {
    #[serde(rename = "isAdmin")]
    is_admin: Option<bool>,
}

/// Makes a user an admin, or takes that away: in Lanista and in Proxmox.
pub fn set_admin(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot change who is one",
        ));
    }
    let body: SetAdmin = ctx.json()?;
    let is_admin = body.is_admin.ok_or_else(|| bad("isAdmin is required"))?;
    let id = ctx.param("userID");
    // Otherwise a server could end up without any admin
    if ctx.auth.as_ref().is_some_and(|u| u.user_id() == id) {
        return Err(bad("You cannot change this for yourself"));
    }
    if id == "ROOT" {
        return Err(bad("The root user is always an admin"));
    }
    let _guard = provisioning::lock();
    let mut user = User::find(&app.db, "userID", id)?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("User {id} not found")))?;
    let (name, realm) = (
        user.proxmox_username().to_owned(),
        user.proxmox_realm().to_owned(),
    );
    let in_proxmox = |admin: bool| {
        let change = if admin {
            proxmox::add_to_group
        } else {
            proxmox::remove_from_group
        };
        change(app, &name, &realm, "lanista_admins")
    };
    in_proxmox(is_admin).map_err(because("Error changing the user in Proxmox"))?;
    let was = user.is_admin();
    user.set("isAdmin", is_admin);
    if let Err(e) = app.db.save(&mut user) {
        if let Err(e) = in_proxmox(was) {
            tracing::error!("cannot undo the change of {id} in Proxmox: {e:#}");
        }
        return Err(failed("Error saving user")(e));
    }
    ok(if is_admin {
        format!("User {id} is now an admin")
    } else {
        format!("User {id} is no longer an admin")
    })
}

/// The blueprints of the user go to ROOT, because every blueprint needs an owner.
fn delete_record(app: &App, user: &User) -> Result<(), DbError> {
    app.db.transaction(|db| {
        let root = User::find(db, "userID", "ROOT")?
            .ok_or_else(|| DbError::Other("there is no ROOT user for the blueprints".into()))?;
        for mut blueprint in Blueprint::select(db, "owner = ?", &[&user.id()])? {
            blueprint.set("owner", root.id());
            db.save(&mut blueprint)?;
        }
        let shared = "EXISTS (SELECT 1 FROM json_each(sharedUsers) WHERE value = ?)";
        for mut blueprint in Blueprint::select(db, shared, &[&user.id()])? {
            blueprint.remove_from("sharedUsers", user.id());
            db.save(&mut blueprint)?;
        }
        db.delete(user)
    })
}

/// A new API key for the user. The old one stops working.
pub fn get_api_key(ctx: &Ctx) -> Answer {
    let mut user = ctx.user()?.clone();
    let api_key = crypto::new_api_key(user.user_id());
    let hash = crypto::hash_api_key(&api_key).map_err(because("Error hashing API key"))?;
    user.set("hashedAPIKey", hash);
    let saved = ctx.app.db.save(&mut user);
    saved.map_err(failed("Error saving user"))?;
    let result = dto::GetAPIKeyResponseResult {
        api_key,
        user_id: user.user_id().into(),
    };
    let response = dto::GetAPIKeyResponse {
        result: Some(result),
    };
    json(StatusCode::CREATED, &response)
}

/// How the user signs in to Proxmox.
pub fn get_credentials(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    if user.proxmox_password().is_empty() {
        let id = user.user_id();
        let message = format!("Lanista does not know the Proxmox password for user {id}");
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, message));
    }
    let password = ctx.app.decrypt(user.proxmox_password());
    let result = dto::GetCredentialsResponseResult {
        proxmox_username: user.proxmox_username().into(),
        proxmox_realm: user.proxmox_realm().into(),
        proxmox_password: password.map_err(because("Error decrypting Proxmox password"))?,
        lanista_email: user.email().into(),
    };
    let response = dto::GetCredentialsResponse {
        result: Some(result),
    };
    json(StatusCode::OK, &response)
}

pub fn get_wireguard_config(ctx: &Ctx) -> Answer {
    let wireguard_config = user_wireguard::config_for_user(&ctx.app, ctx.user()?)
        .map_err(because("Error getting wireguard config"))?;
    let result = dto::GetWireguardConfigResponseResult { wireguard_config };
    let response = dto::GetWireguardConfigResponse {
        result: Some(result),
    };
    json(StatusCode::OK, &response)
}

pub fn get_default_range_id(ctx: &Ctx) -> Answer {
    let default_range_id = ctx.user()?.default_range_id().to_owned();
    if default_range_id.is_empty() {
        return Err(fail(StatusCode::NOT_FOUND, "User has no default range"));
    }
    json(
        StatusCode::OK,
        &dto::GetOrPostDefaultRangeIDResponse { default_range_id },
    )
}

pub fn set_default_range_id(ctx: &Ctx) -> Answer {
    let mut user = ctx.user()?.clone();
    let body: dto::PostDefaultRangeIDRequest = ctx.json().unwrap_or_default();
    let id = body.default_range_id;
    if id.is_empty() {
        return Err(bad("defaultRangeID is required"));
    }
    let not_found = |why: String| {
        let message = format!("Range {id} not found: {why}");
        fail(StatusCode::NOT_FOUND, message)
    };
    let range = Range::find(&ctx.app.db, "rangeID", id.as_str())
        .map_err(|e| not_found(format!("error finding range: {e}")))?
        .ok_or_else(|| not_found("not in database".into()))?;
    let user_id = user.user_id().to_owned();
    if !user.is_admin() && !ctx.has_range_access(range.range_number()) {
        let message = format!("User {user_id} does not have access to range {id}");
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    user.set("defaultRangeID", id.as_str());
    let what = format!("Unable to set defaultRangeID for user {user_id}");
    ctx.app.db.save(&mut user).map_err(failed(&what))?;
    json(
        StatusCode::OK,
        &dto::GetOrPostDefaultRangeIDResponse {
            default_range_id: id,
        },
    )
}

pub fn list_all_users(ctx: &Ctx) -> Answer {
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot list all users",
        ));
    }
    let users = User::all(&ctx.app.db).map_err(failed("Error listing users"))?;
    let users = users.iter().filter(|u| u.user_id() != "ROOT").map(details);
    json(StatusCode::OK, &users.collect::<Vec<_>>())
}

pub fn list_user(ctx: &Ctx) -> Answer {
    json(StatusCode::OK, &[details(ctx.user()?)])
}

fn details(user: &User) -> dto::ListUserResponseItem {
    dto::ListUserResponseItem {
        name: user.name().into(),
        user_id: user.user_id().into(),
        user_number: user.user_number(),
        date_created: user.created().into(),
        date_last_active: user.last_active().into(),
        is_admin: user.is_admin(),
        proxmox_username: user.proxmox_username().into(),
        quota_ram: user.quota_ram(),
        quota_cpu: user.quota_cpu(),
        quota_vms: user.quota_vms(),
        quota_ranges: user.quota_ranges(),
    }
}

/// Sets the password for Lanista and Proxmox.
pub fn post_credentials(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let body: dto::PostCredentialsRequest = ctx.json().unwrap_or_default();
    let (id, password) = (body.user_id.as_str(), body.proxmox_password.as_str());
    if password.is_empty() {
        return Err(bad("Missing proxmoxPassword value"));
    }
    if id.is_empty() {
        return Err(bad("Missing userID value"));
    }
    // Before Proxmox gets it, and then the database refuses it
    signin::check_new_password(password).map_err(|e| bad(e.to_string()))?;
    let mut user = User::find(&app.db, "userID", id)
        .map_err(failed("Error finding user"))?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("User {id} not found")))?;
    if user.user_id() == "ROOT" {
        return Err(bad("You cannot update the password for the root user"));
    }
    let acting = ctx.user()?;
    if !acting.is_admin() && acting.user_id() != user.user_id() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot update the password for another user",
        ));
    }
    proxmox::set_system_password(app, user.proxmox_username(), user.proxmox_realm(), password)
        .map_err(because("Error setting Proxmox system password"))?;
    let encrypted = app
        .encrypt(password)
        .map_err(because("Error encrypting Proxmox password"))?;
    let hash = crypto::hash_password(password).map_err(because("Error saving user"))?;
    user.set("proxmoxPassword", encrypted).set("password", hash);
    app.db
        .save(&mut user)
        .map_err(failed("Error saving user"))?;
    ok(format!(
        "The Lanista and Proxmox password for {id} has been successfully updated"
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::testing::TestApp;
    use crate::proxmox::pretend::{self, Pretend};
    use parking_lot::Mutex;
    use std::sync::Arc;

    /// A Proxmox that remembers its pools, users and tokens. `broken` is the request that fails.
    pub(crate) fn proxmox(broken: &'static str) -> (Pretend, Arc<Mutex<Vec<String>>>) {
        let things = Arc::new(Mutex::new(Vec::<String>::new()));
        let inside = things.clone();
        let pve = pretend::start(move |what, body| {
            if what == broken {
                return Err("broken".into());
            }
            let (mut things, is) = (inside.lock(), |w: &str| what.starts_with(w));
            let has = |t: &str| things.iter().any(|x| x == t);
            if what == "POST /pools" || what == "POST /pools/" {
                things.push(format!("pool {}", body["poolid"].as_str().unwrap()));
            } else if is("DELETE /pools") {
                things.retain(|t| !t.starts_with("pool"));
            } else if is("GET /pools") {
                if !has("pool JD") {
                    return Err("pool 'JD' does not exist".into());
                }
                return Ok(value!([{"poolid": "JD", "members": []}]));
            } else if is("POST /access/users/") {
                return Ok(value!({"full-tokenid": "jd@pam!lanista-token", "value": "SECRET"}));
            } else if is("GET /access/users/jd@pam/token") {
                return Ok(value!([]));
            } else if is("GET /access/users/") {
                if !has("user jd") {
                    return Err("no such user ('jd@pam')".into());
                }
                return Ok(value!({"groups": []}));
            } else if is("DELETE /access/users/jd@pam") {
                things.retain(|t| t != "user jd");
            }
            Ok(Value::Null)
        });
        (pve, things)
    }

    /// The service with the programs of a host that has the users in `<dir>/hosts/`.
    pub(crate) fn host(pve: &Pretend) -> (TestApp, String) {
        let t = pve.root_app("sso_require_existing_user: false\n");
        network::pretend_host(&t);
        let users = t.dir.path().join("hosts");
        std::fs::create_dir(&users).unwrap();
        let users = users.display().to_string();
        t.program("id", &format!("[ -e \"{users}/$2\" ]"));
        t.program("userdel", &format!("rmdir \"{users}/$3\" || exit 6"));
        let (_, key) = t.user("AD", 5, true);
        (t, key)
    }

    fn request(t: &TestApp, key: &str, method: &str, path: &str, body: Value) -> Ctx {
        let request = axum::extract::Request::builder()
            .method(method)
            .uri(path)
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        let mut ctx = Ctx::new(t.app.clone(), "127.0.0.1:5".parse().unwrap(), request);
        let id = key.split('.').next().unwrap();
        ctx.auth = User::find(&t.db, "userID", id).unwrap();
        ctx.user = ctx.auth.clone();
        if let Some(id) = ctx.path.strip_prefix("/user/") {
            ctx.params.insert("userID".into(), id.to_owned());
        }
        ctx
    }

    fn new_jd() -> Value {
        value!({"name": "JD", "userID": "JD", "email": "jd@example.com", "password": "a password"})
    }

    /// Is nothing of JD left?
    pub(crate) fn assert_clean(t: &TestApp, things: &Mutex<Vec<String>>, step: &str) {
        assert!(things.lock().is_empty(), "{step}: {:?}", things.lock());
        assert!(!host_users::exists(t, "jd"), "{step}");
        assert!(
            User::find(&t.db, "userID", "JD").unwrap().is_none(),
            "{step}"
        );
        assert!(
            Range::find(&t.db, "rangeID", "JD").unwrap().is_none(),
            "{step}"
        );
        let devices = std::fs::read_dir(t.host_path("/sys/class/net")).unwrap();
        assert_eq!(devices.count(), 0, "{step}");
        let interfaces = std::fs::read_to_string(t.host_path("/etc/network/interfaces")).unwrap();
        assert_eq!(interfaces, "auto lo\n", "{step}");
    }

    /// What add-user.yml does.
    pub(crate) fn add(t: &TestApp, things: &Mutex<Vec<String>>) {
        std::fs::create_dir(t.dir.path().join("hosts/jd")).unwrap();
        things.lock().push("user jd".into());
    }

    #[test]
    fn admins_come_and_go() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _inside = runtime.enter(); // for the body of the requests
        let groups = Arc::new(Mutex::new(String::from("red")));
        let (inside, broken) = (groups.clone(), Arc::new(Mutex::new(false)));
        let fails = broken.clone();
        let pve = pretend::start(move |what, body| {
            let mut groups = inside.lock();
            if what == "GET /access/users/jd@pam" {
                let list: Vec<_> = groups.split(',').filter(|g| !g.is_empty()).collect();
                return Ok(value!({"enable": 1, "groups": list}));
            }
            if *fails.lock() {
                return Err("broken".into());
            }
            assert_eq!(what, "PUT /access/users/jd@pam");
            *groups = body["groups"].as_str().unwrap().into();
            Ok(Value::Null)
        });
        let (t, admin) = host(&pve);
        let (_, jd) = t.user("JD", 2, false);
        let set = |key: &str, id: &str, body: Value| {
            let mut ctx = request(&t, key, "PUT", "/", body);
            ctx.params.insert("userID".into(), id.into());
            set_admin(&ctx)
                .map_err(|e| (e.status.as_u16(), e.message))
                .err()
        };
        let is_admin = || {
            User::find(&t.db, "userID", "JD")
                .unwrap()
                .unwrap()
                .is_admin()
        };
        let yes = || value!({"isAdmin": true});

        assert_eq!(set(&jd, "JD", yes()).unwrap().0, 403);
        assert_eq!(
            set(&admin, "AD", value!({"isAdmin": false})).unwrap().0,
            400
        );
        assert_eq!(
            set(&admin, "ROOT", value!({"isAdmin": false})).unwrap().0,
            400
        );
        assert_eq!(set(&admin, "JD", value!({})).unwrap().0, 400);
        assert_eq!(set(&admin, "XX", yes()).unwrap().0, 404);
        assert!(!is_admin());

        assert_eq!(set(&admin, "JD", yes()), None);
        assert!(is_admin() && *groups.lock() == "red,lanista_admins");
        *broken.lock() = true;
        assert_eq!(
            set(&admin, "JD", value!({"isAdmin": false})).unwrap().0,
            500
        );
        assert!(is_admin(), "nothing changes when Proxmox fails");
        *broken.lock() = false;
        assert_eq!(set(&admin, "JD", value!({"isAdmin": false})), None);
        assert!(!is_admin() && *groups.lock() == "red");
    }

    #[test]
    fn a_failed_creation_leaves_nothing() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _inside = runtime.enter(); // for the body of the requests
        for (broken, error) in [
            (
                "POST /pools",
                "creating default range: unable to create pool",
            ),
            (
                "ansible",
                "running add-user playbook: exit status 2 (output: fatal)",
            ),
            (
                "POST /access/users/jd@pam/token/lanista-token",
                "creating Proxmox API token: ",
            ),
            (
                "PUT /access/acl",
                "granting Proxmox access to default range: granting lanista_admins",
            ),
            ("database", "saving user: "),
        ] {
            let (pve, things) = proxmox(broken);
            let (t, key) = host(&pve);
            let mut body = new_jd();
            if broken == "database" {
                body["email"] = "AD@example.com".into(); // another user has it
            }
            let ctx = request(&t, &key, "POST", "/user", body);
            let answer = add_user_with(&ctx, &|_, _| {
                add(&t, &things);
                if broken == "ansible" {
                    return Err(AnsibleError {
                        message: "exit status 2".into(),
                        output: "fatal".into(),
                    });
                }
                Ok(String::new())
            });
            let e = answer
                .err()
                .unwrap_or_else(|| panic!("{broken} did not fail"));
            assert_eq!(e.status, 500);
            let wanted = format!("Error provisioning user: {error}");
            assert!(e.message.starts_with(&wanted), "{broken}: {}", e.message);
            assert_clean(&t, &things, broken);
        }
    }

    #[test]
    fn from_beginning_to_end() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _inside = runtime.enter(); // for the body of the requests
        let (pve, things) = proxmox("");
        let (t, admin) = host(&pve);
        let ctx = request(&t, &admin, "POST", "/user", new_jd());
        let vars = Mutex::new(Map::new());
        let answer = add_user_with(&ctx, &|_, v| {
            *vars.lock() = v;
            add(&t, &things);
            Ok(String::new())
        });
        let Ok(answer) = answer else {
            panic!("{}", answer.err().unwrap().message)
        };
        assert_eq!(answer.status, 201);
        assert_eq!(
            Value::Object(vars.into_inner()),
            value!({"username": "jd", "user_id": "JD", "user_number": 2, "user_is_admin": false,
                "proxmox_password": "a password", "proxmox_public_ip": "127.0.0.1", "user_has_default_range": true})
        );
        let user = User::find(&t.db, "userID", "JD").unwrap().unwrap();
        assert_eq!(user.default_range_id(), "JD");
        assert_eq!(user.proxmox_token_id(), "jd@pam!lanista-token");
        assert_eq!(t.decrypt(user.proxmox_token_secret()).unwrap(), "SECRET");
        assert_eq!(t.decrypt(user.proxmox_password()).unwrap(), "a password");
        assert!(crypto::check_hash("a password", user.password()));

        let again = request(&t, &admin, "POST", "/user", new_jd());
        let e = add_user_with(&again, &|_, _| panic!("too late"))
            .err()
            .unwrap();
        assert_eq!(
            (e.status.as_u16(), e.message.as_str()),
            (400, "User with that ID already exists")
        );
        assert!(host_users::exists(&t, "jd"), "a refusal removes nothing");

        let mut blueprint = Blueprint::create();
        blueprint
            .set("blueprintID", "b")
            .set("name", "b")
            .set("owner", user.id())
            .add_to("sharedUsers", user.id());
        t.db.save(&mut blueprint).unwrap();
        let ctx = request(&t, &admin, "DELETE", "/user/JD", Value::Null);
        let deleted = delete_user_with(&ctx, &|_, _| Ok(String::new()));
        assert!(deleted.is_ok(), "{}", deleted.err().unwrap().message);
        assert!(User::find(&t.db, "userID", "JD").unwrap().is_none());
        assert!(!host_users::exists(&t, "jd") && !things.lock().contains(&"user jd".into()));
        let blueprint = Blueprint::by_id(&t.db, blueprint.id()).unwrap().unwrap();
        let root = User::find(&t.db, "userID", "ROOT").unwrap().unwrap();
        assert_eq!(blueprint.owner(), root.id());
        assert!(blueprint.shared_users().is_empty());
    }

    #[test]
    fn refusals() {
        let (pve, _) = proxmox("");
        let (t, admin) = host(&pve);
        let (_, jd) = t.user("JD", 2, false);
        let add = |key: &str, field: &str, content: &str| {
            let mut body = new_jd();
            body["userID"] = "XY".into();
            body["name"] = "XY".into();
            body[field] = content.into();
            let (status, answer) = t.call("POST", "/user", key, body);
            let text = answer["error"].as_str().unwrap_or("").to_owned();
            (status.as_u16(), text)
        };
        assert_eq!(add(&jd, "name", "X").0, 401);
        for (field, content, error) in [
            ("name", "", "Name and userID are required"),
            (
                "userID",
                "../x",
                "provided userID does not match ^[A-Za-z0-9]{1,20}$",
            ),
            ("userID", "SHARED", "SHARED is a reserved user ID"),
            ("email", "", "Email is required"),
            (
                "password",
                "short",
                "Password must be at least 8 characters long",
            ),
            (
                "password",
                "line\nbreak",
                "The password cannot contain line breaks or other control characters",
            ),
            ("name", "jd", "User with that name already exists"),
        ] {
            assert_eq!(add(&admin, field, content), (400, error.into()));
        }
        std::fs::create_dir(t.dir.path().join("hosts/root-x")).unwrap();
        assert!(
            add(&admin, "name", "Root X")
                .1
                .contains("on the host system")
        );
        for (key, id, status) in [
            (&jd, "AD", 403),
            (&admin, "AD", 400),
            (&admin, "ROOT", 400),
            (&admin, "NO", 500),
        ] {
            let answer = t.call("DELETE", &format!("/user/{id}"), key, Value::Null);
            assert_eq!(answer.0, status, "{id}");
        }
    }

    #[test]
    fn internal_tokens() {
        let (pve, _) = proxmox("");
        let (t, _) = host(&pve);
        let now = chrono::Utc::now().timestamp();
        let check = |text: String| {
            let token = t.encrypt(&text).unwrap();
            check_internal_token(&t, &token, "JD", false).map_err(|e| e.to_string())
        };
        assert_eq!(check(format!("JD|false|{now}")), Ok(()));
        for (text, error) in [
            (format!("XX|false|{now}"), "token userID mismatch"),
            (format!("JD|true|{now}"), "token isAdmin mismatch"),
            (format!("JD|false|{}", now - 40), "token expired"),
            (format!("JD|false|{}", i64::MIN), "token expired"),
            ("JD|false".into(), "malformed internal token"),
            ("JD|false|x".into(), "invalid timestamp in token"),
        ] {
            assert_eq!(check(text), Err(error.into()));
        }
        assert!(check_internal_token(&t, "JD|false|1", "JD", false).is_err());
    }

    #[test]
    fn own_data() {
        let (pve, _) = proxmox("");
        let (t, admin) = host(&pve);
        let (_, jd) = t.user("JD", 2, false);
        let get = |path: &str, key: &str| t.call("GET", path, key, Value::Null);
        let (_, me) = get("/user", &jd);
        assert_eq!(
            (&me[0]["userID"], &me[0]["userNumber"]),
            (&value!("JD"), &value!(2))
        );
        assert_eq!(get("/user/all", &jd).0, 403);
        let (_, all) = get("/user/all", &admin);
        assert_eq!(all.as_array().unwrap().len(), 2, "without ROOT");
        assert_eq!(get("/user/default-range", &jd).1["defaultRangeID"], "JD");
        let set = |id: &str| {
            let body = value!({"defaultRangeID": id});
            t.call("POST", "/user/default-range", &jd, body).0.as_u16()
        };
        assert_eq!(
            [set("AD"), set("NO"), set(""), set("JD")],
            [403, 404, 400, 200]
        );
        assert_eq!(get("/user/credentials", &jd).0, 500, "no password is known");

        let input = t.dir.path().join("input");
        t.program("chpasswd", &format!("cat > {}", input.display()));
        t.program("pveum", "cat > /dev/null");
        let post = |key: &str, id: &str| {
            let body = value!({"userID": id, "proxmoxPassword": "new password"});
            t.call("POST", "/user/credentials", key, body)
        };
        assert_eq!(post(&jd, "AD").0, 403);
        assert_eq!(post(&admin, "ROOT").0, 400);
        let (status, answer) = post(&jd, "JD");
        assert_eq!(status, 200, "{answer}");
        let (_, credentials) = get("/user/credentials", &jd);
        assert_eq!(credentials["result"]["proxmoxPassword"], "new password");
        let user = User::find(&t.db, "userID", "JD").unwrap().unwrap();
        assert!(crypto::check_hash("new password", user.password()));

        let (status, answer) = get("/user/apikey", &jd);
        assert_eq!(status, 201);
        assert_eq!(get("/user", &jd).0, 401, "the old key");
        let key = answer["result"]["apiKey"].as_str().unwrap();
        assert_eq!(get("/user", key).0, 200);
    }
}
