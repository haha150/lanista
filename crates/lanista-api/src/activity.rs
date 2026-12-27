//! Who did what: every change that somebody makes through the API, for admins to read. Not what was in it: configs and
//! passwords stay out. The logs of deployments are in `log_history`.

use crate::app::App;
use crate::dto::ActivityEntry;
use crate::http::{Answer, Ctx, fail, json};
use crate::models::User;
use http::{Method, StatusCode};
use lanista_core::db::DbResult;
use lanista_core::record::format_time;
use rusqlite::params;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const KEEP_DAYS: i64 = 365;
const MAX_ENTRIES: i64 = 1000;
const MAX_DETAILS: usize = 300;

/// What each call of the API does, and whether that is about the range of the request. An empty text: it changes nothing
/// that matters to others.
const ACTIONS: &[(&str, &str, bool)] = &[
    ("POST /range/deploy", "started a deploy", true),
    ("POST /range/abort", "stopped a deploy", true),
    ("PUT /range/config", "changed the config", true),
    ("DELETE /range/{rangeID}/vms", "deleted all VMs", true),
    ("DELETE /range", "deleted the range", true),
    ("POST /ranges/create", "created a range", false),
    ("DELETE /vm/{vmID}", "deleted a VM", true),
    ("PUT /range/poweron", "turned VMs on", true),
    ("PUT /range/poweroff", "turned VMs off", true),
    ("PUT /range/shutdown", "shut VMs down", true),
    ("PUT /range/restart", "restarted VMs", true),
    (
        "PUT /range/auto-shutdown",
        "changed the automatic shutdown",
        true,
    ),
    ("PUT /range/schedule", "changed the schedule", true),
    ("DELETE /range/schedule", "turned the schedule off", true),
    ("PUT /range/expiry", "set the end date", true),
    ("DELETE /range/expiry", "removed the end date", true),
    ("POST /range/antisandbox", "turned anti-sandbox on", true),
    (
        "POST /range/antisandbox/disable",
        "turned anti-sandbox off",
        true,
    ),
    ("POST /invites", "made an invite link", false),
    ("DELETE /invites/{id}", "deleted an invite link", false),
    ("POST /signups/{userID}/approve", "approved a user", false),
    ("POST /signups/{userID}/reject", "rejected a user", false),
    ("POST /signup", "", false),
    ("POST /signup/check", "", false),
    ("POST /signup/status", "", false),
    ("POST /range/plan", "", true),
    ("POST /range/connect", "", true),
    ("POST /range/wireguard", "", true),
    (
        "POST /ranges/assign/{userID}/{rangeID}",
        "gave access to a range",
        true,
    ),
    (
        "DELETE /ranges/revoke/{userID}/{rangeID}",
        "took away the access to a range",
        true,
    ),
    ("POST /snapshots/create", "made a snapshot", true),
    ("POST /snapshots/rollback", "went back to a snapshot", true),
    ("POST /snapshots/remove", "deleted a snapshot", true),
    ("PUT /testing/start", "started testing", true),
    ("PUT /testing/stop", "stopped testing", true),
    (
        "POST /testing/allow",
        "allowed addresses during testing",
        true,
    ),
    (
        "POST /testing/deny",
        "blocked addresses during testing",
        true,
    ),
    ("POST /testing/update", "started Windows updates", true),
    ("POST /links", "asked for a range link", true),
    ("POST /links/apply", "applied the range links", true),
    ("POST /links/{id}/approve", "approved a range link", true),
    ("DELETE /links/{id}", "deleted a range link", true),
    ("POST /links/{id}/test", "", true),
    ("POST /tailnets", "created a tailnet", false),
    ("PUT /tailnets/{name}", "changed a tailnet", false),
    ("DELETE /tailnets/{name}", "deleted a tailnet", false),
    (
        "POST /tailnets/{name}/join",
        "made a key for a tailnet",
        false,
    ),
    (
        "DELETE /tailnets/{name}/devices/{id}",
        "removed a device from a tailnet",
        false,
    ),
    ("POST /golden", "made a golden range", true),
    ("POST /golden/{name}/apply", "applied a golden range", true),
    ("DELETE /golden/{name}", "deleted a golden range", false),
    ("PUT /exercises/{name}", "saved an exercise", false),
    ("DELETE /exercises/{name}", "deleted an exercise", false),
    (
        "POST /exercises/{name}/ranges",
        "chose the ranges of an exercise",
        false,
    ),
    ("POST /exercises/{name}/submit", "", true),
    ("POST /exercises/{name}/hint", "", true),
    ("POST /templates", "started to build templates", false),
    ("POST /templates/abort", "stopped building templates", false),
    ("PUT /templates", "added a template", false),
    (
        "DELETE /template/{templateName}",
        "deleted a template",
        false,
    ),
    ("PUT /templates/isos/{name}", "", false),
    (
        "POST /templates/isos/{name}/complete",
        "uploaded an ISO file",
        false,
    ),
    (
        "POST /templates/isos/download",
        "downloaded an ISO file",
        false,
    ),
    (
        "DELETE /templates/isos/{name}",
        "deleted an ISO file",
        false,
    ),
    (
        "PUT /ansible/role/fromtar",
        "added a role from a file",
        false,
    ),
    ("POST /ansible/role", "changed a role", false),
    ("POST /ansible/role/vars", "", false),
    (
        "PATCH /ansible/role/scope",
        "changed who can use roles",
        false,
    ),
    ("POST /ansible/collection", "changed a collection", false),
    ("POST /ansible/subscription-roles", "installed roles", false),
    ("POST /blueprints", "created a blueprint", false),
    (
        "POST /blueprints/from-range",
        "made a blueprint of a range",
        true,
    ),
    ("POST /blueprints/import", "imported a blueprint", false),
    (
        "POST /blueprints/{blueprintID}/apply",
        "applied a blueprint",
        true,
    ),
    (
        "POST /blueprints/{blueprintID}/copy",
        "copied a blueprint",
        false,
    ),
    (
        "POST /blueprints/{blueprintID}/install",
        "installed what a blueprint needs",
        false,
    ),
    (
        "PUT /blueprints/{blueprintID}/config",
        "changed a blueprint",
        false,
    ),
    (
        "DELETE /blueprints/{blueprintID}",
        "deleted a blueprint",
        false,
    ),
    (
        "POST /blueprints/{blueprintID}/share/groups",
        "shared a blueprint",
        false,
    ),
    (
        "DELETE /blueprints/{blueprintID}/share/groups",
        "stopped sharing a blueprint",
        false,
    ),
    (
        "POST /blueprints/{blueprintID}/share/users",
        "shared a blueprint",
        false,
    ),
    (
        "DELETE /blueprints/{blueprintID}/share/users",
        "stopped sharing a blueprint",
        false,
    ),
    ("POST /sources", "added a source", false),
    ("PATCH /sources/{sourceID}", "changed a source", false),
    ("DELETE /sources/{sourceID}", "deleted a source", false),
    ("POST /sources/{sourceID}/sync", "synced a source", false),
    (
        "POST /sources/{sourceID}/install",
        "installed from a source",
        false,
    ),
    ("POST /groups", "created a group", false),
    ("DELETE /groups/{groupName}", "deleted a group", false),
    (
        "POST /groups/{groupName}/users",
        "added users to a group",
        false,
    ),
    (
        "DELETE /groups/{groupName}/users",
        "removed users from a group",
        false,
    ),
    (
        "POST /groups/{groupName}/ranges",
        "gave a group access to ranges",
        false,
    ),
    (
        "DELETE /groups/{groupName}/ranges",
        "took ranges away from a group",
        false,
    ),
    ("PUT /user/quotas", "changed the limits of users", false),
    ("PUT /groups/quotas", "changed the limits of groups", false),
    ("POST /user", "added a user", false),
    ("DELETE /user/{userID}", "deleted a user", false),
    (
        "PUT /user/{userID}/admin",
        "changed the admin rights of a user",
        false,
    ),
    ("POST /user/credentials", "changed a password", false),
    ("POST /user/default-range", "", false),
    ("POST /user/provision-oauth2", "", false), // nobody is signed in
    (
        "POST /git/deploy",
        "installed or updated the Git server",
        false,
    ),
    ("DELETE /git/deploy", "removed the Git server", false),
    ("POST /git/sync", "", false),
    ("POST /git/open", "", false),
    ("POST /guacamole/deploy", "installed Guacamole", false),
    ("DELETE /guacamole/deploy", "removed Guacamole", false),
    (
        "PUT /guacamole/settings",
        "changed the settings of Guacamole",
        false,
    ),
    ("POST /guacamole/sync", "", false),
    ("POST /guacamole/open", "", false),
    (
        "POST /alerts/addresses",
        "added an address for alerts",
        false,
    ),
    (
        "DELETE /alerts/addresses/{id}",
        "removed an address for alerts",
        false,
    ),
    ("POST /alerts/test", "", false),
    ("POST /backups", "made a backup", false),
    ("POST /cluster/setup", "set up the cluster", false),
];

/// The names in requests that say what or who it is about. Nothing else of a request is kept: there are passwords in it.
const NAMES: &[(&str, &str)] = &[
    ("userID", "user"),
    ("userIDs", "user"),
    ("groupName", "group"),
    ("groupNames", "group"),
    ("rangeID", "range"),
    ("rangeIDs", "range"),
    ("peerRangeID", "range"),
    ("blueprintID", "blueprint"),
    ("templateName", "template"),
    ("templates", "template"),
    ("sourceID", "source"),
    ("role", "role"),
    ("roles", "role"),
    ("collection", "collection"),
    ("action", "action"),
    ("name", "name"),
    ("vmID", "VM"),
    ("vmIDs", "VM"),
    ("vmids", "VM"),
    ("machines", "VM"),
    ("limit", "only"),
    ("tags", "tags"),
    ("domains", "domain"),
    ("ips", "address"),
    ("managers", "manager"),
    ("isAdmin", "admin"),
    ("quotaRAM", "RAM"),
    ("quotaCPU", "CPU"),
    ("quotaVMs", "VMs"),
    ("quotaRanges", "ranges"),
    ("defaultQuotaRAM", "RAM"),
    ("defaultQuotaCPU", "CPU"),
    ("defaultQuotaVMs", "VMs"),
    ("defaultQuotaRanges", "ranges"),
];

/// `user BOB, EVE`
fn describe(name: &str, value: &Value) -> Option<String> {
    let label = NAMES.iter().find(|(n, _)| *n == name)?.1;
    let one = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Bool(yes) => if *yes { "yes" } else { "no" }.into(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let text = match value {
        Value::Array(all) => all.iter().map(one).collect::<Vec<_>>().join(", "),
        v => one(v),
    };
    (!text.is_empty()).then(|| format!("{label} {text}"))
}

/// What a JSON body is about.
pub fn names(body: &Value) -> Vec<String> {
    let Value::Object(fields) = body else {
        return Vec::new();
    };
    let known = NAMES
        .iter()
        .filter_map(|(n, _)| Some((*n, fields.get(*n)?)));
    known.filter_map(|(n, v)| describe(n, v)).collect()
}

/// These texts end up in terminals, and users choose some of them.
fn clean(text: &str) -> String {
    let mut text: String = text.chars().filter(|c| !c.is_control()).collect();
    if text.chars().count() > MAX_DETAILS {
        text = text.chars().take(MAX_DETAILS).collect::<String>() + "…";
    }
    text
}

/// Notes a request that worked. Called once per request, by the service that did the work.
pub fn note(ctx: &Ctx, status: StatusCode) {
    let Some(auth) = &ctx.auth else { return };
    if matches!(ctx.method, Method::GET | Method::HEAD) || status.as_u16() >= 400 {
        return;
    }
    let call = format!("{} {}", ctx.method, ctx.route);
    let Some((_, action, about_range)) = ACTIONS.iter().find(|(c, ..)| *c == call) else {
        return;
    };
    if action.is_empty() {
        return;
    }
    let mut range = ctx.params.get("rangeID").cloned().unwrap_or_default();
    if range.is_empty() && *about_range {
        range = ctx
            .range
            .as_ref()
            .map_or(String::new(), |r| r.range_id().into());
    }
    let mut details: Vec<String> = ctx
        .route
        .split('/')
        .filter_map(|part| {
            let name = part.strip_prefix('{')?.strip_suffix('}')?;
            let value = ctx.params.get(name).filter(|_| name != "rangeID")?;
            describe(name, &value.as_str().into())
        })
        .collect();
    details.extend(ctx.about.lock().drain(..));
    if status == StatusCode::MULTI_STATUS {
        details.push("a part of it failed".into());
    }
    let user = ctx.user.as_ref().map_or("", User::user_id);
    let for_user = if user == auth.user_id() { "" } else { user };
    let saved = add(
        &ctx.app,
        auth.user_id(),
        for_user,
        action,
        &range,
        &details.join("; "),
    );
    if let Err(e) = saved {
        tracing::error!("cannot write the activity log: {e}");
    }
}

/// Notes what Lanista did by itself, because somebody asked for it earlier.
pub fn note_own(app: &App, action: &str, range: &str, details: &str) {
    if let Err(e) = add(app, "Lanista", "", action, range, details) {
        tracing::error!("cannot write the activity log: {e}");
    }
}

fn add(
    app: &App,
    user: &str,
    for_user: &str,
    action: &str,
    range: &str,
    details: &str,
) -> DbResult<()> {
    app.db.sql().execute(
        "INSERT INTO lanista_activity (time, user, for_user, action, range, details) VALUES (?, ?, ?, ?, ?, ?)",
        params![format_time(chrono::Utc::now()), user, for_user, action, clean(range), clean(details)],
    )?;
    Ok(())
}

/// `GET /activity?user=&range=&limit=&before=`: the newest first. `before` is the ID of the last one of the page before.
pub fn get_activity(ctx: &Ctx) -> Answer {
    if !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "You are not an admin and cannot see the activity log",
        ));
    }
    let number = |name: &str, otherwise: i64| match ctx.query(name) {
        "" => Ok(otherwise),
        text => text.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(|| {
            fail(
                StatusCode::BAD_REQUEST,
                format!("{name} must be a number above 0"),
            )
        }),
    };
    let limit = number("limit", 100)?.min(MAX_ENTRIES);
    let before = number("before", i64::MAX)?;
    let sql = ctx.app.db.sql();
    let mut statement = sql
        .prepare(
            "SELECT id, time, user, for_user, action, range, details FROM lanista_activity
             WHERE id < ?1 AND (?2 = '' OR user = ?2 COLLATE NOCASE OR for_user = ?2 COLLATE NOCASE)
             AND (?3 = '' OR range = ?3 COLLATE NOCASE) ORDER BY id DESC LIMIT ?4",
        )
        .map_err(lanista_core::DbError::from)?;
    let entries = statement
        .query_map(
            params![before, ctx.query("user"), ctx.query("range"), limit],
            |r| {
                Ok(ActivityEntry {
                    id: r.get(0)?,
                    time: r.get::<_, String>(1)?.replacen(' ', "T", 1),
                    user: r.get(2)?,
                    for_user: r.get(3)?,
                    action: r.get(4)?,
                    range: r.get(5)?,
                    details: r.get(6)?,
                })
            },
        )
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(lanista_core::DbError::from)?;
    json(StatusCode::OK, &entries)
}

/// Deletes what is older than a year.
pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let job = app.clone();
    app.scheduler.register("lanista-activity", DAY, move || {
        remove_old(&job, chrono::Utc::now())?;
        Ok(())
    });
}

fn remove_old(app: &App, now: chrono::DateTime<chrono::Utc>) -> DbResult<usize> {
    let oldest = format_time(now - chrono::Duration::days(KEEP_DAYS));
    Ok(app
        .db
        .sql()
        .execute("DELETE FROM lanista_activity WHERE time < ?", [oldest])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::ROUTES;
    use serde_json::json;

    #[test]
    fn every_change_has_a_text() {
        let mut changes: Vec<_> = ROUTES
            .iter()
            .filter(|r| r.0 != Method::GET)
            .map(|r| format!("{} {}", r.0, r.1))
            .collect();
        let mut known: Vec<_> = ACTIONS.iter().map(|a| a.0.to_owned()).collect();
        changes.sort();
        known.sort();
        assert_eq!(known, changes);
    }

    #[test]
    fn notes_who_did_what() {
        let p = crate::proxmox::pretend::start(|_, _| Ok(json!([])));
        let t = p.app("");
        let (_, user) = t.user("BOB", 2, false);
        let (_, admin) = t.user("ADM", 3, true);
        let get = |query: &str| {
            t.call("GET", &format!("/activity{query}"), &admin, json!(null))
                .1
        };
        assert_eq!(t.call("GET", "/activity", &user, json!(null)).0, 403);

        assert_eq!(
            t.call("POST", "/groups", &user, json!({"name": "no"})).0,
            403
        );
        assert_eq!(get(""), json!([]), "only what worked");
        assert_eq!(
            t.call(
                "POST",
                "/groups",
                &admin,
                json!({"name": "red", "description": "secret"})
            )
            .0,
            201
        );
        let body = json!({"userIDs": ["BOB"]});
        assert_eq!(t.call("POST", "/groups/red/users", &admin, body).0, 200);
        let all = get("");
        let last = &all[0];
        assert_eq!(last["user"], "ADM");
        assert_eq!(last["forUser"], "");
        assert_eq!(last["action"], "added users to a group");
        assert_eq!(last["details"], "group red; user BOB");
        assert_eq!(all[1]["details"], "name red");
        let body = json!({"autoShutdownTimeout": "4h"});
        let path = "/range/auto-shutdown?userID=BOB";
        assert_eq!(t.call("PUT", path, &admin, body).0, 200);
        let last = &get("")[0];
        assert_eq!(
            (&last["user"], &last["forUser"], &last["range"]),
            (&json!("ADM"), &json!("BOB"), &json!("BOB"))
        );
        assert_eq!(get("?limit=1").as_array().unwrap().len(), 1);
        assert_eq!(get("?user=bob").as_array().unwrap().len(), 1);
        assert_eq!(get("?range=bob").as_array().unwrap().len(), 1);
        assert_eq!(get("?range=X"), json!([]));
        assert_eq!(get(&format!("?before={}", all[0]["id"]))[0], all[1]);
        assert_eq!(
            t.call("GET", "/activity?limit=x", &admin, json!(null)).0,
            400
        );

        let now = chrono::Utc::now();
        assert_eq!(remove_old(&t, now).unwrap(), 0);
        assert!(remove_old(&t, now + chrono::Duration::days(366)).unwrap() > 0);
    }

    #[test]
    fn keeps_no_secrets() {
        let body = json!({"userID": "EVE", "password": "hunter2", "email": "e@example.com", "isAdmin": true, "x": 1});
        assert_eq!(names(&body), ["user EVE", "admin yes"]);
        assert_eq!(names(&json!({"proxmoxPassword": "hunter2"})), [""; 0]);
        assert_eq!(clean("a\u{1b}[2J\nb"), "a[2Jb");
        assert_eq!(clean(&"x".repeat(400)).chars().count(), MAX_DETAILS + 1);
    }
}
