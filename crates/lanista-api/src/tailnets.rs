//! Tailnets run by Lanista: private networks that connect the devices of people, ranges and shared services. Nobody
//! needs an account at Tailscale: each tailnet is a Headscale server on this computer.
//!
//! A range joins with `router.tailscale: {enabled: true, tailnet: <name>}`. The rights are those of Lanista: on a
//! tailnet, people reach exactly the ranges they have access to, and ranges never reach each other.

mod policy;
#[cfg(test)]
mod tests;

pub use policy::is_name;

use crate::access::accessible_range_numbers;
use crate::app::App;
use crate::headscale::{self, Client, Host, Node, Systemd};
use crate::http::{Answer, ApiError, Ctx, fail, json, ok};
use crate::models::{Range, Table, TailnetRecord, User};
use anyhow::{Context, bail};
use http::StatusCode;
use parking_lot::Mutex;
use policy::{OWNER, RANGE_TAG, SERVICE_TAG, Service, USER_PREFIX, user_name};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::time::Duration;

const FIRST_PORT: i64 = 8480;

/// A machine on a tailnet.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    id: String,
    name: String,
    /// `user`, `range` or `service`.
    kind: &'static str,
    /// The ID of a user, or the name of a service.
    owner: String,
    ips: Vec<String>,
    online: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    last_seen: String,
    routes: Vec<String>,
}

/// The policies that are in place already, by record. Locked while a tailnet is changed.
#[derive(Default)]
struct Policies(Mutex<HashMap<String, String>>);

/// Keeps the rights up to date when ranges are shared or users removed.
pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let weak = Arc::downgrade(app);
    let work = move || {
        let Some(app) = weak.upgrade() else {
            return Ok(());
        };
        let mut errors = Vec::new();
        for tailnet in TailnetRecord::all(&app.db)? {
            if let Err(e) = sync(&app, &tailnet) {
                errors.push(format!("tailnet {}: {e:#}", tailnet.name()));
            }
        }
        if !errors.is_empty() {
            bail!(errors.join("\n"));
        }
        Ok(())
    };
    app.scheduler
        .register("lanista-tailnet-access", Duration::from_secs(30), work);
}

/// Repairs the services of all tailnets that are damaged or of an older version. For the service that runs as root.
pub fn repair(app: &App) {
    repair_with(app, &Systemd::new(app));
}

fn repair_with(app: &App, host: &dyn Host) {
    let tailnets = TailnetRecord::all(&app.db).unwrap_or_else(|e| {
        tracing::error!("tailnets: {e}");
        Vec::new()
    });
    for t in tailnets {
        if let Err(e) = host.repair(t.name(), t.port(), t.url()) {
            tracing::error!("tailnet {}: {e:#}", t.name());
        }
    }
}

/// Does this request make or remove a tailnet? That needs a system service.
pub fn needs_root(ctx: &Ctx) -> bool {
    changes_services(&ctx.method, &ctx.path)
}

fn changes_services(method: &http::Method, path: &str) -> bool {
    let path = path.strip_prefix(crate::routes::API).unwrap_or("");
    let one = path
        .strip_prefix("/tailnets/")
        .is_some_and(|name| !name.contains('/'));
    (path == "/tailnets" && method == http::Method::POST) || (one && method == http::Method::DELETE)
}

pub fn find(app: &App, name: &str) -> anyhow::Result<Option<TailnetRecord>> {
    Ok(TailnetRecord::find(&app.db, "name", name)?)
}

/// Admins, and users with access to a range that may join it.
pub fn can_use(ctx: &Ctx, tailnet: &TailnetRecord) -> bool {
    let mine = || -> anyhow::Result<bool> {
        let access = access(&ctx.app, tailnet)?;
        let user = ctx.user()?.user_id();
        Ok(access.get(user).is_some_and(|numbers| !numbers.is_empty()))
    };
    ctx.caller_is_admin() || mine().unwrap_or(false)
}

fn services(tailnet: &TailnetRecord) -> Vec<Service> {
    tailnet.get_json("services").unwrap_or_default()
}

fn public(app: &App, tailnet: &TailnetRecord) -> Result<Value, ApiError> {
    let ranges = Range::related(&app.db, tailnet, "ranges")?;
    let ids: Vec<&str> = ranges.iter().map(|r| r.range_id()).collect();
    Ok(json!({
        "name": tailnet.name(), "url": tailnet.url(), "shared": tailnet.shared(), "rangeIDs": ids,
        "services": services(tailnet),
    }))
}

fn client(app: &App, tailnet: &TailnetRecord) -> anyhow::Result<Client> {
    let key = app
        .decrypt(tailnet.api_key())
        .map_err(|_| anyhow::anyhow!("unable to read this tailnet's key"))?;
    Ok(Client::new(tailnet.port(), key))
}

/// May this range join?
fn serves(tailnet: &TailnetRecord, range: &Range) -> bool {
    tailnet.shared() || tailnet.ranges().iter().any(|id| id == range.id())
}

/// The numbers of the ranges that may join.
fn served_numbers(app: &App, tailnet: &TailnetRecord) -> anyhow::Result<Vec<i64>> {
    let ranges = Range::all(&app.db)?;
    let served = ranges.iter().filter(|r| serves(tailnet, r));
    Ok(served.map(|r| r.range_number()).collect())
}

/// Which of the ranges on the tailnet each user has access to. Admins have access to all of them.
fn access(app: &App, tailnet: &TailnetRecord) -> anyhow::Result<HashMap<String, Vec<i64>>> {
    let served = served_numbers(app, tailnet)?;
    let mut access = HashMap::new();
    for user in User::all(&app.db)? {
        if user.user_id() == "ROOT" {
            continue;
        }
        let mut numbers = served.clone();
        if !user.is_admin() {
            let own = accessible_range_numbers(app, &user)?;
            numbers.retain(|n| own.contains(n));
        }
        access.insert(user.user_id().to_owned(), numbers);
    }
    Ok(access)
}

/// The number of the range of a router. None for other devices.
fn range_of(node: &Node) -> Option<i64> {
    let number = |t: &String| t.strip_prefix(RANGE_TAG)?.strip_prefix('-')?.parse().ok();
    node.tags.iter().find_map(number)
}

/// Gives a tailnet the users, ranges and rights of Lanista, and removes the devices of users who are gone.
fn sync(app: &App, tailnet: &TailnetRecord) -> anyhow::Result<()> {
    let state = app.state::<Policies>();
    let mut policies = state.0.lock();
    // As it is now: it may have changed while this waited
    let Some(tailnet) = &TailnetRecord::by_id(&app.db, tailnet.id())? else {
        return Ok(());
    };
    let client = client(app, tailnet)?;
    client.ensure_user(OWNER)?;
    let access = access(app, tailnet)?;
    let known: HashMap<String, Vec<i64>> = access
        .into_iter()
        .map(|(id, numbers)| (user_name(&id), numbers))
        .collect();
    let users = client.users()?;
    let (joined, gone): (Vec<_>, Vec<_>) = users
        .into_iter()
        .filter(|u| u.name.starts_with(USER_PREFIX))
        .partition(|u| known.contains_key(&u.name));
    let joined: BTreeMap<String, Vec<i64>> = joined
        .into_iter()
        .map(|u| (u.name.clone(), known[&u.name].clone()))
        .collect();
    // First take the rights away, then clean up: the policy must not name users who are removed
    let served = served_numbers(app, tailnet)?;
    let policy = policy::build(&joined, &services(tailnet), &served);
    if policies.get(tailnet.id()) != Some(&policy) || !gone.is_empty() {
        client.set_policy(&policy)?;
        policies.insert(tailnet.id().into(), policy);
    }
    let nodes = client.nodes()?;
    for node in &nodes {
        if range_of(node).is_some_and(|n| !served.contains(&n)) {
            client.delete_node(&node.id)?; // the range is gone, or may not join any more
        }
    }
    for user in gone {
        for node in &nodes {
            if node.user.id == user.id && node.tags.is_empty() {
                client.delete_node(&node.id)?;
            }
        }
        client.delete_user(&user.id)?;
    }
    Ok(())
}

fn admin_only(ctx: &Ctx) -> Result<(), ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "only admins can manage tailnets",
    ))
}

fn not_found() -> ApiError {
    fail(StatusCode::NOT_FOUND, "tailnet not found")
}

fn bad(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

fn bad_gateway(e: anyhow::Error) -> ApiError {
    fail(StatusCode::BAD_GATEWAY, format!("{e:#}"))
}

/// The tailnet in the address, if the user may use it.
fn usable(ctx: &Ctx) -> Result<TailnetRecord, ApiError> {
    find(&ctx.app, ctx.param("name"))?
        .filter(|t| can_use(ctx, t))
        .ok_or_else(not_found)
}

pub fn list_tailnets(ctx: &Ctx) -> Answer {
    let all = TailnetRecord::select(&ctx.app.db, "1 ORDER BY name", &[])?;
    let usable = all.iter().filter(|t| can_use(ctx, t));
    let list: Vec<Value> = usable
        .map(|t| public(&ctx.app, t))
        .collect::<Result<_, _>>()?;
    json(StatusCode::OK, &list)
}

fn free_port(app: &App) -> anyhow::Result<i64> {
    let config = app.config();
    let mut used = vec![config.port, config.admin_port];
    used.extend(TailnetRecord::all(&app.db)?.iter().map(|t| t.port()));
    (FIRST_PORT..FIRST_PORT + 500)
        .find(|p| !used.contains(p) && TcpListener::bind(format!("0.0.0.0:{p}")).is_ok())
        .context("no free port for another tailnet")
}

/// The host in the address of a tailnet. None when the address is wrong.
fn host_of(address: &str) -> Option<String> {
    // The library accepts and corrects much, but the devices of people get the address as it is
    let (_, rest) = address.split_once("://")?;
    let wrong = |c: char| c.is_control() || c.is_whitespace() || c == '"' || c == '\\';
    if rest.starts_with(['/', '?', '#']) || address.contains(wrong) {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']).to_owned();
    matches!(url.scheme(), "http" | "https").then_some(host)
}

pub fn create_tailnet(ctx: &Ctx) -> Answer {
    create(ctx, &Systemd::new(&ctx.app))
}

fn create(ctx: &Ctx, host: &dyn Host) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        name: String,
        shared: bool,
        url: String,
    }
    admin_only(ctx)?;
    let app = &ctx.app;
    let Request {
        name,
        shared,
        mut url,
    } = ctx.valid_json()?;
    if !is_name(&name) {
        return Err(bad(
            "name: use 2-20 lowercase letters, digits and dashes, starting with a letter",
        ));
    }
    let _guard = crate::provisioning::lock();
    if find(app, &name)?.is_some() {
        return Err(fail(StatusCode::CONFLICT, "this tailnet exists already"));
    }
    let port = free_port(app)?;
    if url.is_empty() {
        url = format!("http://{}:{port}", app.config().proxmox_public_ip);
    }
    let hostname =
        host_of(&url).ok_or_else(|| bad("the address must look like https://vpn.example.com"))?;
    let plain = url
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("http:"));
    if plain && !headscale::plain_http_works(&hostname) {
        return Err(bad(format!(
            "{hostname} is not a private address, and Tailscale apps need HTTPS for those: put a reverse proxy \
             with a certificate in front of port {port} on this server, and give its address with --address https://vpn.example.com"
        )));
    }
    let make = || -> anyhow::Result<TailnetRecord> {
        let key = host.create(&name, port, &url)?;
        let mut tailnet = TailnetRecord::create();
        tailnet
            .set("name", name.as_str())
            .set("port", port)
            .set("url", url.as_str());
        tailnet
            .set("api_key", app.encrypt(&key)?)
            .set("shared", shared)
            .set("services", json!([]));
        app.db.save(&mut tailnet)?;
        if let Err(e) = sync(app, &tailnet) {
            app.db.delete(&tailnet)?;
            return Err(e);
        }
        Ok(tailnet)
    };
    match make() {
        Ok(tailnet) => json(StatusCode::CREATED, &public(app, &tailnet)?),
        Err(e) => {
            if let Err(e) = host.remove(&name) {
                tracing::error!("removing the unfinished tailnet: {e:#}");
            }
            Err(crate::http::failed("creating the tailnet failed")(e))
        }
    }
}

pub fn delete_tailnet(ctx: &Ctx) -> Answer {
    delete(ctx, &Systemd::new(&ctx.app))
}

fn delete(ctx: &Ctx, host: &dyn Host) -> Answer {
    admin_only(ctx)?;
    let tailnet = find(&ctx.app, ctx.param("name"))?.ok_or_else(not_found)?;
    host.remove(tailnet.name())?;
    ctx.app.db.delete(&tailnet)?;
    ok(
        "tailnet deleted: its devices are disconnected. Ranges that use it need another tailnet, or tailscale.enabled: false",
    )
}

/// Replaces the settings.
pub fn update_tailnet(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        shared: bool,
        #[serde(rename = "rangeIDs")]
        range_ids: Vec<String>,
        services: Vec<Service>,
    }
    admin_only(ctx)?;
    let mut tailnet = find(&ctx.app, ctx.param("name"))?.ok_or_else(not_found)?;
    let request: Request = ctx.valid_json()?;
    let services = policy::normalize_services(&request.services).map_err(bad)?;
    let ranges = range_records(&ctx.app, &request.range_ids)?;
    tailnet
        .set("shared", request.shared)
        .set("ranges", ranges)
        .set_json("services", &services);
    ctx.app
        .db
        .save(&mut tailnet)
        .map_err(|e| bad(e.to_string()))?;
    sync(&ctx.app, &tailnet).map_err(|e| bad_gateway(e.context("saved, but not applied yet")))?;
    json(StatusCode::OK, &public(&ctx.app, &tailnet)?)
}

/// The IDs of the records of ranges.
pub(crate) fn range_records(app: &App, range_ids: &[String]) -> Result<Vec<String>, ApiError> {
    range_ids
        .iter()
        .map(|id| {
            let range = Range::find(&app.db, "rangeID", id.trim())?;
            range
                .map(|r| r.id().to_owned())
                .ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("range {id} not found")))
        })
        .collect()
}

/// Returns the command that adds a device of the user, or of a service.
pub fn join_tailnet(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Request {
        service: String,
    }
    let tailnet = usable(ctx)?;
    let Request { service } = ctx.valid_json()?;
    let client = client(&ctx.app, &tailnet)?;
    let (owner, tags, options) = if service.is_empty() {
        let owner = user_name(ctx.user()?.user_id());
        (owner, vec![], "--accept-routes".to_owned())
    } else {
        admin_only(ctx)?;
        if !services(&tailnet).iter().any(|s| s.name == service) {
            let message = format!("this tailnet has no service {service}");
            return Err(fail(StatusCode::NOT_FOUND, message));
        }
        let tag = format!("{SERVICE_TAG}{service}");
        (OWNER.into(), vec![tag], format!("--hostname={service}"))
    };
    let key = || {
        let id = client.ensure_user(&owner)?;
        sync(&ctx.app, &tailnet)?; // a new user needs rules before the first device joins
        client.join_key(&id, &tags)
    };
    let (key, url) = (key().map_err(bad_gateway)?, tailnet.url());
    json(
        StatusCode::OK,
        &json!({"loginServer": url, "authKey": key,
            "command": format!("tailscale up --login-server={url} --auth-key={key} {options}")}),
    )
}

/// `users` has the IDs of the users of Lanista by their names in Headscale.
fn device(node: Node, users: &HashMap<String, String>) -> Device {
    let (mut kind, mut owner) = ("user", users.get(&node.user.name).cloned());
    for tag in &node.tags {
        if tag.starts_with(RANGE_TAG) {
            (kind, owner) = ("range", None);
        } else if let Some(service) = tag.strip_prefix(SERVICE_TAG) {
            (kind, owner) = ("service", Some(service.to_owned()));
        }
    }
    Device {
        id: node.id,
        name: node.given_name,
        kind,
        owner: owner.unwrap_or_default(),
        ips: node.ip_addresses,
        online: node.online,
        last_seen: node.last_seen,
        routes: node.approved_routes,
    }
}

/// The devices the caller may see: their own and the services, or all for admins.
fn devices(ctx: &Ctx, client: &Client) -> anyhow::Result<Vec<Device>> {
    let nodes = client.nodes()?;
    let users = User::all(&ctx.app.db)?
        .iter()
        .map(|u| (user_name(u.user_id()), u.user_id().to_owned()))
        .collect();
    let me = ctx.user()?.user_id();
    let mut devices: Vec<Device> = nodes.into_iter().map(|n| device(n, &users)).collect();
    if !ctx.caller_is_admin() {
        devices.retain(|d| d.kind == "service" || (d.kind == "user" && d.owner == me));
    }
    Ok(devices)
}

pub fn list_tailnet_devices(ctx: &Ctx) -> Answer {
    let tailnet = usable(ctx)?;
    let devices = client(&ctx.app, &tailnet).and_then(|c| devices(ctx, &c));
    json(StatusCode::OK, &devices.map_err(bad_gateway)?)
}

pub fn remove_tailnet_device(ctx: &Ctx) -> Answer {
    let tailnet = usable(ctx)?;
    let client = client(&ctx.app, &tailnet).map_err(bad_gateway)?;
    let id = ctx.param("id");
    let device = devices(ctx, &client)
        .map_err(bad_gateway)?
        .into_iter()
        .find(|d| d.id == id && (d.kind == "user" || ctx.caller_is_admin()))
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "device not found"))?;
    client.delete_node(&device.id).map_err(bad_gateway)?;
    ok(format!("{} removed from the tailnet", device.name))
}

/// The name in a range config; empty without one, and when Tailscale is off.
pub fn name_in_config(config: &[u8]) -> String {
    let config = crate::range_config::parse(config).unwrap_or_default();
    let tailscale = &config["router"]["tailscale"];
    match &tailscale["tailnet"] {
        _ if tailscale["enabled"] != true => String::new(),
        Value::Null => String::new(),
        Value::String(name) => name.clone(),
        // `on` or `12` without quotes: no tailnet has this name, and the user has to hear that
        other => other.to_string(),
    }
}

/// Writes a deployment that failed before Ansible started into the log of the range.
pub fn report_error(app: &App, range_id: &str, error: &anyhow::Error) {
    let message = json!(format!("{error:#}"));
    let text = format!(
        "TASK [Join the tailnet] ***\nfatal: [localhost]: FAILED! => {{\"msg\": {message}}}\n"
    );
    if fs::write(app.path(format!("ranges/{range_id}/ansible.log")), text).is_err() {
        tracing::error!("range {range_id}: {error:#}");
    }
}

/// The variable `lanista_tailnet` for a deployment; empty when the range does not join one. Writes a new key that works
/// once into a private file, because everybody can see the variables in the list of processes.
pub fn deploy_vars(app: &App, range: &Range, config: &[u8]) -> anyhow::Result<Map<String, Value>> {
    let name = name_in_config(config);
    if name.is_empty() {
        return Ok(Map::new());
    }
    let Some(tailnet) = find(app, &name)?.filter(|t| serves(t, range)) else {
        bail!(
            "router.tailscale.tailnet: {name} does not exist or range {} may not use it (see `lanista tailnet list`)",
            range.range_id()
        );
    };
    let client = client(app, &tailnet)?;
    sync(app, &tailnet).with_context(|| format!("tailnet {name}"))?;
    let key = client.join_key(
        &client.ensure_user(OWNER)?,
        &[policy::range_tag(range.range_number())],
    )?;
    let file = app.path(format!("ranges/{}/.tailnet-authkey", range.range_id()));
    let _ = fs::remove_file(&file);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true) // never through a link that somebody put there
        .mode(0o600)
        .open(&file)?
        .write_all(key.as_bytes())?;
    Ok(Map::from_iter([
        ("name".into(), name.into()),
        (
            "login_server".into(),
            format!("http://{}:{}", headscale::HOST_IP, tailnet.port()).into(),
        ),
        ("auth_key_file".into(), file.to_string_lossy().into()),
        ("services".into(), json!(services(&tailnet))),
    ]))
}

/// Removes what the router of a range left behind when it moved to another tailnet, stopped using one, or was made anew.
/// Only after a deployment that worked: a router that is not listed any more cannot sign out properly. When this fails,
/// only an old entry stays.
pub fn tidy(app: &App, range: &Range, config: &[u8]) {
    let tailnets = TailnetRecord::all(&app.db).unwrap_or_else(|e| {
        tracing::error!("tailnets: {e}");
        Vec::new()
    });
    let mut clients = HashMap::new();
    let mut routers = BTreeMap::new();
    for tailnet in &tailnets {
        let name = tailnet.name().to_owned();
        let read = || {
            let client = client(app, tailnet)?;
            let mut nodes = client.nodes()?;
            nodes.retain(|n| range_of(n) == Some(range.range_number()));
            anyhow::Ok((client, nodes))
        };
        match read() {
            Ok((client, nodes)) => {
                clients.insert(name.clone(), client);
                routers.insert(name, nodes);
            }
            Err(e) => tracing::error!("tailnet {name}: {e:#}"),
        }
    }
    for (name, id) in stale(&routers, &name_in_config(config)) {
        if let Err(e) = clients[&name].delete_node(&id) {
            tracing::error!(
                "range {} is still listed on tailnet {name}: {e:#}",
                range.range_id()
            );
        }
    }
}

/// Picks the entries of one range that can go, as names of tailnets with IDs. A router that is connected to the present
/// tailnet of the range has left all others, even if they have not noticed yet. Without that proof, only entries on other
/// tailnets that are not connected go.
fn stale(routers: &BTreeMap<String, Vec<Node>>, current: &str) -> Vec<(String, String)> {
    let arrived = routers
        .get(current)
        .is_some_and(|nodes| nodes.iter().any(|n| n.online));
    let mut stale = Vec::new();
    for (name, nodes) in routers {
        for node in nodes {
            let old = if name == current {
                arrived && !node.online
            } else {
                arrived || !node.online
            };
            if old {
                stale.push((name.clone(), node.id.clone()));
            }
        }
    }
    stale
}
