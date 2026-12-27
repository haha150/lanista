//! Tells admins when something needs them: a disk that gets full, backups that fail, a new version. In the web UI, in
//! `lanista alerts`, and as a message to the addresses they choose.

use crate::app::App;
use crate::dto::{Alert, AlertAddress, AlertsResponse, DiskUse};
use crate::http::{Answer, ApiError, Ctx, fail, json, ok};
use crate::updates::Updates;
use crate::{backup, expiry, git, notifications, signup};
use anyhow::Context;
use http::StatusCode;
use lanista_core::release::newer;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(10 * 60);
/// The web UI asks on every page.
const FRESH: Duration = Duration::from_secs(60);
/// A disk must have this much more room before its alert ends, or it would come and go.
const BACK: i64 = 3;
const MAX_ADDRESSES: usize = 20;

/// Settings in the database. The addresses contain passwords, so they are encrypted, and not in config.yml: Ansible
/// gets that file, with the roles of users.
const ADDRESSES: &str = "alerts.addresses";
const SENT: &str = "alerts.sent";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Address {
    id: String,
    url: String,
}

/// The alerts that admins know about: ID and text.
type Sent = BTreeMap<String, String>;

#[derive(Default)]
struct Cache(Mutex<Option<Look>>);

/// When, and what there was.
type Look = (Instant, Vec<Alert>, Vec<DiskUse>);

fn addresses(app: &App) -> anyhow::Result<Vec<Address>> {
    match app.db.setting(ADDRESSES)?.filter(|s| !s.is_empty()) {
        Some(secret) => Ok(serde_json::from_str(&app.decrypt(&secret)?)?),
        None => Ok(Vec::new()),
    }
}

fn save_addresses(app: &App, all: &[Address]) -> anyhow::Result<()> {
    let secret = app.encrypt(&serde_json::to_string(all)?)?;
    Ok(app.db.set_setting(ADDRESSES, &secret)?)
}

fn sent(app: &App) -> anyhow::Result<Sent> {
    let text = app.db.setting(SENT)?.unwrap_or_default();
    Ok(serde_json::from_str(&text).unwrap_or_default())
}

fn percent(used: i64, total: i64) -> i64 {
    if total <= 0 {
        0
    } else {
        (used as f64 * 100.0 / total as f64).round() as i64
    }
}

/// The disk that a folder is on.
fn disk_of(folder: &Path, name: &str) -> anyhow::Result<(DiskUse, i64)> {
    let s = nix::sys::statvfs::statvfs(folder)?;
    let bytes = |blocks: u64| i64::try_from(blocks * s.fragment_size()).unwrap_or(i64::MAX);
    let used = bytes(s.blocks() - s.blocks_free());
    // Without what only root can use, as `df` does
    let total = used + bytes(s.blocks_available());
    let disk = DiskUse {
        name: name.into(),
        node: String::new(),
        used,
        total,
        percent: percent(used, total),
    };
    Ok((disk, bytes(s.blocks())))
}

/// The disks of the server, and the storages where Lanista puts VMs and ISO files. The second value is false when Proxmox
/// does not answer.
fn disks(app: &App) -> (Vec<DiskUse>, bool) {
    use std::os::unix::fs::MetadataExt;
    let (root, own) = (Path::new("/"), app.path(""));
    let device = |path: &Path| path.metadata().map(|m| m.dev()).ok();
    let mut found = Vec::new();
    let mut sizes = Vec::new();
    let mut folders = vec![(root, "the system")];
    if device(root) != device(&own) {
        folders.push((&own, "Lanista"));
    }
    for (folder, name) in folders {
        match disk_of(folder, name) {
            Ok((disk, size)) => {
                found.push(disk);
                sizes.push(size);
            }
            Err(e) => tracing::error!("cannot see how full {} is: {e:#}", folder.display()),
        }
    }
    let storages = app.root_proxmox().and_then(|p| Ok(p.resources("storage")?));
    let storages = match storages {
        Ok(all) => all,
        Err(e) => {
            tracing::debug!("cannot see how full the storages are: {e:#}");
            return (found, false);
        }
    };
    let config = app.config();
    let mut shared = Vec::new();
    for s in storages {
        let ours = [
            &config.proxmox_vm_storage_pool,
            &config.proxmox_iso_storage_pool,
        ];
        if !ours.contains(&&s.storage)
            || s.maxdisk <= 0
            || (s.shared && shared.contains(&s.storage))
        {
            continue;
        }
        // A folder on a disk that is in the list already
        if s.node == config.proxmox_node && !s.shared && sizes.contains(&s.maxdisk) {
            continue;
        }
        if s.shared {
            shared.push(s.storage.clone());
        }
        found.push(DiskUse {
            node: if s.shared { String::new() } else { s.node },
            name: s.storage,
            used: s.disk,
            total: s.maxdisk,
            percent: percent(s.disk, s.maxdisk),
        });
    }
    (found, true)
}

fn disk_alerts(disks: &[DiskUse], limit: i64, known: &Sent) -> Vec<Alert> {
    let mut alerts = Vec::new();
    for disk in disks.iter().filter(|_| limit > 0) {
        let id = format!("disk:{}:{}", disk.node, disk.name);
        let limit = if known.contains_key(&id) {
            limit - BACK
        } else {
            limit
        };
        if disk.percent < limit {
            continue;
        }
        let place = match (&*disk.name, &*disk.node) {
            ("the system" | "Lanista", _) => format!("The disk of {}", disk.name),
            (name, "") => format!("The storage {name}"),
            (name, node) => format!("The storage {name} on {node}"),
        };
        let free = (disk.total - disk.used).max(0) as f64 / 1e9;
        alerts.push(Alert {
            id,
            text: format!("{place} is {}% full: {free:.0} GB are free", disk.percent),
            problem: true,
        });
    }
    alerts
}

/// What needs an admin now.
fn look(app: &App, known: &Sent) -> (Vec<Alert>, Vec<DiskUse>) {
    let (disks, complete) = disks(app);
    let limit = app.config().disk_warning_percent;
    let mut alerts = disk_alerts(&disks, limit, known);
    if !complete && limit > 0 {
        // Not known is not solved
        for (id, text) in known.iter().filter(|(id, _)| id.starts_with("disk:")) {
            let measured = disks
                .iter()
                .any(|d| *id == format!("disk:{}:{}", d.node, d.name));
            if !measured {
                alerts.push(Alert {
                    id: id.clone(),
                    text: text.clone(),
                    problem: true,
                });
            }
        }
    }
    if let Some(text) = backup::problem(app) {
        alerts.push(Alert {
            id: "backup".into(),
            text,
            problem: true,
        });
    }
    match expiry::problems(app) {
        Ok(all) => alerts.extend(all.into_iter().map(|(id, text)| Alert {
            id,
            text,
            problem: true,
        })),
        Err(e) => tracing::error!("cannot read the end dates of the ranges: {e}"),
    }
    match signup::waiting(app) {
        Ok(all) => alerts.extend(all.into_iter().map(|(id, text)| Alert {
            id,
            text,
            problem: false,
        })),
        Err(e) => tracing::error!("cannot read who waits for approval: {e}"),
    }
    if let Some(version) = app.state::<Updates>().newer_than(&app.version) {
        alerts.push(Alert {
            id: format!("version:{version}"),
            text: format!("Lanista {version} is available. To update, on the server: sudo lanista-server --upgrade"),
            problem: false,
        });
    }
    if let Some((old, new)) = git::update(app) {
        alerts.push(Alert {
            id: format!("gitlab:{new}"),
            text: format!("GitLab {new} is available for the Git server, which has {old}. New patches often close security holes. To update: lanista git update"),
            problem: false,
        });
    }
    (alerts, disks)
}

/// The messages to send, and what admins know after that.
fn news(app_version: &str, known: &Sent, now: &[Alert]) -> (Vec<(String, bool)>, Sent) {
    let mut messages = Vec::new();
    let mut after = Sent::new();
    for alert in now {
        if !known.contains_key(&alert.id) {
            messages.push((alert.text.clone(), false));
        }
        after.insert(alert.id.clone(), alert.text.clone());
    }
    for (id, text) in known
        .iter()
        .filter(|(id, _)| !after.contains_key(*id))
        .collect::<Vec<_>>()
    {
        match id.split_once(':') {
            // After a restart it is not known yet whether there is a new version
            Some(("version", version)) if newer(version, app_version) => {
                drop(after.insert(id.clone(), text.clone()))
            }
            Some(("version" | "gitlab" | "signup-waiting" | "signup-failed", _)) => {}
            _ => messages.push((format!("Solved. The problem was: {text}"), true)),
        }
    }
    (messages, after)
}

/// Sends what is new. `send` returns whether somebody got it.
fn check(app: &App, send: impl Fn(&[Address], &str, bool) -> bool) -> anyhow::Result<()> {
    let known = sent(app)?;
    let (alerts, disks) = look(app, &known);
    let (messages, after) = news(&app.version, &known, &alerts);
    *app.state::<Cache>().0.lock() = Some((Instant::now(), alerts, disks));
    if !messages.is_empty() {
        let to = addresses(app).context("cannot read the addresses for alerts")?;
        for (text, _) in messages.iter().filter(|(_, solved)| !solved) {
            tracing::warn!("{text}");
        }
        let mut reached = to.is_empty();
        for (text, solved) in &messages {
            reached |= !to.is_empty() && send(&to, text, *solved);
        }
        anyhow::ensure!(
            reached,
            "nobody got the alerts; the next try is in ten minutes"
        );
    }
    if after != known {
        app.db.set_setting(SENT, &serde_json::to_string(&after)?)?;
    }
    Ok(())
}

fn send(app: &App, to: &[Address], text: &str, good: bool) -> Vec<anyhow::Result<()>> {
    let to: Vec<&str> = to.iter().map(|a| &*a.url).collect();
    notifications::message(&app.config().proxmox_node, &to, text, good)
}

pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let job = app.clone();
    app.scheduler.register("lanista-alerts", EVERY, move || {
        check(&job, |to, text, good| {
            let results = send(&job, to, text, good);
            for e in results.iter().filter_map(|r| r.as_ref().err()) {
                tracing::error!("cannot send an alert: {e:#}");
            }
            results.iter().any(Result::is_ok)
        })
    });
}

fn admins_only(ctx: &Ctx) -> Result<(), ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "You are not an admin and cannot use alerts",
    ))
}

fn public(address: &Address) -> AlertAddress {
    let (service, to) = notifications::describe(&address.url);
    AlertAddress {
        id: address.id.clone(),
        service,
        to,
    }
}

/// `GET /alerts`
pub fn get_alerts(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let app = &ctx.app;
    let cache = app.state::<Cache>();
    let cached = cache
        .0
        .lock()
        .clone()
        .filter(|(at, ..)| at.elapsed() < FRESH);
    let (alerts, disks) = match cached {
        Some((_, alerts, disks)) => (alerts, disks),
        None => {
            let (alerts, disks) = look(app, &sent(app)?);
            *cache.0.lock() = Some((Instant::now(), alerts.clone(), disks.clone()));
            (alerts, disks)
        }
    };
    json(
        StatusCode::OK,
        &AlertsResponse {
            alerts,
            disks,
            disk_warning_percent: app.config().disk_warning_percent,
            addresses: addresses(app)?.iter().map(public).collect(),
        },
    )
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AddAddress {
    url: String,
}

/// `POST /alerts/addresses`: sends a test message first, so that a wrong address is found now and not when it matters.
pub fn add_address(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let bad = |text: String| fail(StatusCode::BAD_REQUEST, text);
    let url = ctx.json::<AddAddress>()?.url.trim().to_owned();
    if url.is_empty() {
        return Err(bad("The address is missing".into()));
    }
    let app = &ctx.app;
    let has_it = |all: &[Address]| all.iter().any(|a| a.url == url);
    let all = addresses(app)?;
    if has_it(&all) {
        return Err(fail(
            StatusCode::CONFLICT,
            "This address is in the list already",
        ));
    }
    if all.len() >= MAX_ADDRESSES {
        return Err(bad(format!(
            "There can be {MAX_ADDRESSES} addresses at most"
        )));
    }
    let id: String = lanista_core::crypto::random_string(6);
    let address = Address {
        id,
        url: url.clone(),
    };
    test(app, std::slice::from_ref(&address)).map_err(|e| {
        bad(format!(
            "Not added, because the test message did not arrive: {e}"
        ))
    })?;
    let shown = public(&address);
    // Read again: sending takes a while
    app.db.transaction(|_| {
        let mut all = addresses(app)?;
        if !has_it(&all) {
            all.push(address);
            save_addresses(app, &all)?;
        }
        Ok::<_, ApiError>(())
    })?;
    ok(format!(
        "Alerts go to {} {} now. A test message is there",
        shown.service, shown.to
    )
    .replace("  ", " "))
}

/// `DELETE /alerts/addresses/{id}`
pub fn remove_address(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    ctx.app.db.transaction(|_| {
        let mut all = addresses(&ctx.app)?;
        let before = all.len();
        all.retain(|a| a.id != ctx.param("id"));
        if all.len() == before {
            return Err(fail(
                StatusCode::NOT_FOUND,
                "There is no address with this ID",
            ));
        }
        save_addresses(&ctx.app, &all)?;
        Ok::<_, ApiError>(())
    })?;
    ok("Address removed")
}

/// `POST /alerts/test`
pub fn send_test(ctx: &Ctx) -> Answer {
    admins_only(ctx)?;
    let all = addresses(&ctx.app)?;
    if all.is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            "There are no addresses yet. Add one with: lanista alerts add",
        ));
    }
    test(&ctx.app, &all).map_err(|e| fail(StatusCode::BAD_GATEWAY, e))?;
    ok(format!("Sent a test message to {} address(es)", all.len()))
}

/// Sends the alerts of now, or that there are none. The error names every address that does not work.
fn test(app: &App, to: &[Address]) -> Result<(), String> {
    let known = sent(app).unwrap_or_default();
    let problems: Vec<_> = look(app, &known).0.into_iter().map(|a| a.text).collect();
    let text = if problems.is_empty() {
        "This is a test. Lanista sends its alerts here. Now there are none.".to_owned()
    } else {
        format!(
            "This is a test. Lanista sends its alerts here. Now:\n{}",
            problems.join("\n")
        )
    };
    let results = send(app, to, &text, true);
    let failed: Vec<_> = to
        .iter()
        .zip(results)
        .filter_map(|(a, r)| Some(format!("{}: {:#}", public(a).service, r.err()?)))
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::proxmox::pretend;
    use serde_json::json;
    use std::cell::RefCell;

    fn disk(name: &str, node: &str, percent: i64) -> DiskUse {
        DiskUse {
            name: name.into(),
            node: node.into(),
            used: percent * 10_000_000_000,
            total: 1_000_000_000_000,
            percent,
        }
    }

    #[test]
    fn full_disks() {
        let mut known = Sent::new();
        let texts = |disks: &[DiskUse], known: &Sent| -> Vec<String> {
            disk_alerts(disks, 90, known)
                .into_iter()
                .map(|a| a.text)
                .collect()
        };
        let all = [
            disk("the system", "", 91),
            disk("local", "pve", 89),
            disk("nfs", "", 90),
        ];
        assert_eq!(
            texts(&all, &known),
            [
                "The disk of the system is 91% full: 90 GB are free",
                "The storage nfs is 90% full: 100 GB are free"
            ]
        );
        known.insert("disk:pve:local".into(), String::new());
        assert_eq!(texts(&all[1..2], &known).len(), 1, "89% is not solved yet");
        assert!(texts(&[disk("local", "pve", 86)], &known).is_empty());
        assert!(disk_alerts(&all, 0, &known).is_empty(), "turned off");
    }

    #[test]
    fn says_everything_once() {
        let alert = |id: &str| Alert {
            id: id.into(),
            text: format!("about {id}"),
            problem: true,
        };
        let now = [alert("backup"), alert("version:v9.0.0")];
        let (messages, known) = news("v1.0.0", &Sent::new(), &now);
        assert_eq!(
            messages,
            [
                ("about backup".to_owned(), false),
                ("about version:v9.0.0".to_owned(), false)
            ]
        );
        assert!(news("v1.0.0", &known, &now).0.is_empty());
        let (messages, known) = news("v1.0.0", &known, &[]);
        assert_eq!(
            messages,
            [("Solved. The problem was: about backup".to_owned(), true)]
        );
        assert_eq!(known.len(), 1, "the new version is still new");
        let (messages, known) = news("v9.0.0", &known, &[]);
        assert!(messages.is_empty() && known.is_empty());
        // One message for every patch of GitLab, and none when it is installed
        let (mut known, mut texts) = (Sent::new(), Vec::new());
        for now in [
            &["gitlab:19.6.5"][..],
            &["gitlab:19.6.5"],
            &["gitlab:19.6.6"],
            &[],
        ] {
            let now: Vec<_> = now.iter().copied().map(alert).collect();
            let (messages, after) = news("v1.0.0", &known, &now);
            texts.extend(messages.into_iter().map(|(text, _)| text));
            known = after;
        }
        assert_eq!(texts, ["about gitlab:19.6.5", "about gitlab:19.6.6"]);
        assert!(known.is_empty());
    }

    #[test]
    fn storages() {
        let p = pretend::start(|request, _| match request {
            "GET /cluster/resources?type=storage" => Ok(json!([
                {"storage": "nfs", "node": "a", "shared": 1, "disk": 95, "maxdisk": 100},
                {"storage": "nfs", "node": "b", "shared": 1, "disk": 95, "maxdisk": 100},
                {"storage": "local", "node": "a", "disk": 10, "maxdisk": 100},
                {"storage": "local", "node": "b", "disk": 20, "maxdisk": 100},
                {"storage": "backups", "node": "a", "disk": 99, "maxdisk": 100},
                {"storage": "local", "node": "off"}])),
            other => Err(format!("unexpected: {other}")),
        });
        let t = p.app("proxmox_node: a\nproxmox_vm_storage_pool: nfs\n");
        let (found, complete) = disks(&t);
        assert!(complete);
        let found: Vec<_> = found
            .iter()
            .filter(|d| d.total == 100)
            .map(|d| (&*d.name, &*d.node, d.percent))
            .collect();
        assert_eq!(
            found,
            [("nfs", "", 95), ("local", "a", 10), ("local", "b", 20)]
        );
    }

    #[test]
    fn tries_again_until_somebody_got_it() {
        let t = testing::app("disk_warning_percent: 0\nbackup_directory: /nowhere\n");
        let texts = RefCell::new(Vec::new());
        let run = |works: bool| {
            check(&t, |_, text, _| {
                texts.borrow_mut().push(text.to_owned());
                works
            })
        };
        let one = Address {
            id: "a".into(),
            url: "https://user:secret@example.test/x".into(),
        };
        save_addresses(&t, &[one]).unwrap();
        assert!(!t.db.setting(ADDRESSES).unwrap().unwrap().contains("secret"));
        assert!(run(false).is_err());
        run(true).unwrap();
        run(true).unwrap();
        let texts = texts.into_inner();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(texts[1].contains("backup"), "{texts:?}");
    }

    #[test]
    fn addresses_of_admins() {
        let t = testing::app("disk_warning_percent: 0");
        let (_, user) = t.user("BOB", 2, false);
        let (_, admin) = t.user("ADM", 3, true);
        for (method, path) in [
            ("GET", "/alerts"),
            ("POST", "/alerts/test"),
            ("POST", "/alerts/addresses"),
            ("DELETE", "/alerts/addresses/x"),
        ] {
            assert_eq!(
                t.call(method, path, &user, json!({})).0,
                403,
                "{method} {path}"
            );
        }
        let (status, answer) = t.call("GET", "/alerts", &admin, json!(null));
        assert_eq!(
            (status.as_u16(), &answer["alerts"], &answer["addresses"]),
            (200, &json!([]), &json!([]))
        );
        assert_eq!(t.call("POST", "/alerts/test", &admin, json!(null)).0, 409);

        let (url, server) = notifications::tests::one_request();
        let (status, answer) = t.call("POST", "/alerts/addresses", &admin, json!({"url": url}));
        assert_eq!(status, 200, "{answer}");
        let (_, body) = server.join().unwrap();
        assert!(String::from_utf8_lossy(&body).contains("This is a test"));
        let list = t.call("GET", "/alerts", &admin, json!(null)).1["addresses"].clone();
        assert!(!list.to_string().contains("hook"), "{list}");
        assert_eq!(list[0]["service"], "http");
        assert_eq!(
            t.call("POST", "/alerts/addresses", &admin, json!({"url": url}))
                .0,
            409
        );
        let (status, answer) = t.call(
            "POST",
            "/alerts/addresses",
            &admin,
            json!({"url": "nothing://x"}),
        );
        assert_eq!(status, 400, "{answer}");

        let id = list[0]["id"].as_str().unwrap();
        assert_eq!(
            t.call("DELETE", "/alerts/addresses/none", &admin, json!(null))
                .0,
            404
        );
        assert_eq!(
            t.call(
                "DELETE",
                &format!("/alerts/addresses/{id}"),
                &admin,
                json!(null)
            )
            .0,
            200
        );
        assert_eq!(
            t.call("GET", "/alerts", &admin, json!(null)).1["addresses"],
            json!([])
        );
    }
}
