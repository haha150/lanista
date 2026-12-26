//! Testing mode: the range without the internet.

use crate::ansible::{self, Playbook};
use crate::antisandbox;
use crate::app::App;
use crate::certificates::{crl_domains_from_domain, ip_from_domain};
use crate::cluster;
use crate::dto::{
    AllowRequest, AllowResponse, AllowResponseErrorsItem, DenyRequest, DenyResponse,
    DenyResponseErrorsItem, StopTestingRequest, UpdateRequest,
};
use crate::http::{Answer, ApiError, Caller, Ctx, fail, json, ok};
use crate::models::{Range, Table};
use crate::{access, clock, proxmox, vms};
use anyhow::Context;
use axum::http::StatusCode;
use serde_json::{Map, Value, json};

fn conflict(message: impl Into<String>) -> ApiError {
    fail(StatusCode::CONFLICT, message)
}

fn internal(message: String) -> ApiError {
    fail(StatusCode::INTERNAL_SERVER_ERROR, message)
}

/// Ansible would run what is in such a text, on the server.
pub fn is_template(text: &str) -> bool {
    ["{{", "{%", "{#"].iter().any(|mark| text.contains(mark))
}

/// Changes the range as it is now: a run of Ansible takes long.
fn change(app: &App, range: &mut Range, work: impl FnOnce(&mut Range)) -> anyhow::Result<()> {
    *range = app.db.transaction(|db| {
        let mut range = Range::by_id(db, range.id())?.context("the range is gone")?;
        work(&mut range);
        db.save(&mut range)?;
        anyhow::Ok(range)
    })?;
    Ok(())
}

/// Runs one tag of `testing.yml`. The error is the output of Ansible.
fn run(caller: &Caller, tag: &str, vars: Value) -> Result<(), String> {
    let playbook = Playbook {
        playbooks: vec![caller.app.path("ansible/range-management/testing.yml")],
        extra_vars: into_map(vars),
        tags: tag.into(),
        ..Playbook::default()
    };
    match ansible::run_playbook(caller, playbook) {
        Ok(_) => Ok(()),
        Err(e) if e.output.is_empty() => Err(e.message),
        Err(e) => Err(e.output),
    }
}

fn into_map(vars: Value) -> Map<String, Value> {
    match vars {
        Value::Object(vars) => vars,
        _ => Map::new(),
    }
}

/// The entry of a domain in the list of the range, `domain (address)`.
fn entry_of<'a>(allowed: &'a [String], domain: &str) -> Option<&'a String> {
    allowed.iter().find(|entry| {
        let rest = entry.strip_prefix(domain);
        rest.is_some_and(|r| r.starts_with(" ("))
    })
}

fn allow_domain(caller: &Caller, range: &mut Range, domain: &str) -> Result<(), String> {
    if is_template(domain) {
        return Err("not a domain".into());
    }
    let address = ip_from_domain(domain).map_err(|e| format!("{e:#}"))?;
    run(
        caller,
        "allow-domain",
        json!({"domain": domain, "domainIP": address}),
    )?;
    // After every one, so that the list is right when the next one fails
    let entry = format!("{domain} ({address})");
    change(&caller.app, range, |r| {
        r.add_to("allowedDomains", &entry);
    })
    .map_err(|e| format!("{e:#}"))
}

pub fn allow(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    if !range.testing_enabled() {
        return Err(conflict(format!(
            "testing not enabled for range {}",
            range.range_id()
        )));
    }
    let request: AllowRequest = ctx.json()?;
    let caller = ctx.caller()?;
    let mut answer = AllowResponse::default();
    let problem = |item: &str, reason: &str| AllowResponseErrorsItem {
        item: item.into(),
        reason: reason.into(),
    };
    for domain in request.domains.into_iter().filter(|d| !d.is_empty()) {
        if entry_of(&range.get_list("allowedDomains"), &domain).is_some() {
            answer.errors.push(problem(&domain, "already allowed"));
            continue;
        }
        if let Err(e) = allow_domain(&caller, &mut range, &domain) {
            answer.errors.push(problem(&domain, &e));
            continue;
        }
        // Windows does not accept a certificate when it cannot ask whether it was revoked
        let others = crl_domains_from_domain(&domain);
        answer.allowed.push(domain);
        for other in others {
            // No error: nobody asked for it
            if entry_of(&range.get_list("allowedDomains"), &other).is_some() {
                continue;
            }
            match allow_domain(&caller, &mut range, &other) {
                Ok(()) => answer.allowed.push(other),
                Err(e) => answer.errors.push(problem(&other, &e)),
            }
        }
    }
    for ip in request.ips.into_iter().filter(|i| !i.is_empty()) {
        let done = if range.get_list("allowedIPs").contains(&ip) {
            Err("already allowed".to_owned())
        } else if is_template(&ip) {
            Err("not an IP address".into())
        } else {
            run(&caller, "allow-ip", json!({"action_ip": ip})).and_then(|()| {
                change(&ctx.app, &mut range, |r| {
                    r.add_to("allowedIPs", &ip);
                })
                .map_err(|e| format!("{e:#}"))
            })
        };
        match done {
            Ok(()) => answer.allowed.push(ip),
            Err(e) => answer.errors.push(problem(&ip, &e)),
        }
    }
    json(StatusCode::OK, &answer)
}

pub fn deny(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    if !range.testing_enabled() {
        return Err(conflict(format!(
            "Testing not enabled for range {}",
            range.range_id()
        )));
    }
    let request: DenyRequest = ctx.json()?;
    let caller = ctx.caller()?;
    let mut answer = DenyResponse::default();
    let problem = |item: &str, reason: String| DenyResponseErrorsItem {
        item: item.into(),
        reason,
    };
    // The domains with its revocation lists stay: other domains can need them too
    for domain in request.domains.into_iter().filter(|d| !d.is_empty()) {
        let allowed = range.get_list("allowedDomains");
        let Some(entry) = entry_of(&allowed, &domain) else {
            answer.errors.push(problem(&domain, "not allowed".into()));
            continue;
        };
        // The address of today can be another one than that which was allowed
        let address = entry[domain.len()..].trim_matches([' ', '(', ')']);
        let vars = json!({"domain": domain, "domainIP": address});
        let done = run(&caller, "deny-domain", vars).and_then(|()| {
            change(&ctx.app, &mut range, |r| {
                r.remove_from("allowedDomains", entry);
            })
            .map_err(|e| format!("{e:#}"))
        });
        match done {
            Ok(()) => answer.denied.push(domain),
            Err(e) => answer.errors.push(problem(&domain, e)),
        }
    }
    for ip in request.ips.into_iter().filter(|i| !i.is_empty()) {
        if !range.get_list("allowedIPs").contains(&ip) {
            let text = format!("{ip} NOT denied as it is not allowed");
            answer.denied.push(text);
            continue;
        }
        let done = run(&caller, "deny-ip", json!({"action_ip": ip})).and_then(|()| {
            change(&ctx.app, &mut range, |r| {
                r.remove_from("allowedIPs", &ip);
            })
            .map_err(|e| format!("{e:#}"))
        });
        match done {
            Ok(()) => answer.denied.push(ip),
            Err(e) => answer.errors.push(problem(&ip, e)),
        }
    }
    json(StatusCode::OK, &answer)
}

/// A deployment and a change of the testing mode must not write the rules of the router at the same time.
fn check_idle(range: &Range) -> Result<(), ApiError> {
    match range.range_state() {
        "DEPLOYING" => Err(conflict(
            "The range is being deployed. Wait for it, or stop it with `range abort`",
        )),
        "DESTROYING" => Err(conflict("The VMs of the range are being destroyed")),
        _ => Ok(()),
    }
}

/// Takes snapshots and cuts the range off.
pub fn start_testing(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    cluster::check_vms_reachable(ctx, &range)?;
    // Before Ansible runs: a deployment that starts in the meantime would open the way to the internet again
    range = ctx.app.db.transaction(|db| -> Result<Range, ApiError> {
        let mut range = Range::by_id(db, range.id())?.context("the range is gone")?;
        if range.testing_enabled() {
            return Err(conflict("Testing already enabled"));
        }
        check_idle(&range)?;
        if antisandbox::is_working(db, &range)? {
            return Err(conflict(
                "Anti-sandbox is changing a VM of this range: wait until it is finished",
            ));
        }
        range.set("testingEnabled", true);
        db.save(&mut range)?;
        Ok(range)
    })?;
    if let Err(e) = run(&ctx.caller()?, "start-testing", json!({})) {
        change(&ctx.app, &mut range, |r| {
            r.set("testingEnabled", false);
        })?;
        return Err(internal(e));
    }
    ok("Testing started")
}

/// Reverts the VMs and connects the range again.
pub fn stop_testing(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    if !range.testing_enabled() {
        return Err(conflict("Testing not enabled"));
    }
    check_idle(&range)?;
    cluster::check_vms_reachable(ctx, &range)?;
    let request: StopTestingRequest = ctx.json().unwrap_or_default();
    let vars = json!({"force_stop": request.force});
    run(&ctx.caller()?, "stop-testing", vars).map_err(internal)?;
    set_clocks(ctx, &range);
    change(&ctx.app, &mut range, |r| {
        r.set("testingEnabled", false)
            .set("allowedDomains", json!([]))
            .set("allowedIPs", json!([]));
    })?;
    ok("Testing stopped")
}

/// The VMs went back to a snapshot that may have their memory in it.
fn set_clocks(ctx: &Ctx, range: &Range) {
    let work = || -> anyhow::Result<()> {
        let proxmox = proxmox::client_for_user(ctx).map_err(|e| anyhow::anyhow!(e.message))?;
        let vms = access::vms_for_range(&ctx.app, range)?;
        vms::at_once(&vms, 8, |vm| {
            if let Ok(vm) = proxmox::find_vm(&proxmox, vm.proxmox_id()) {
                clock::set_after_rollback(&vm, "lanista_automated_clean_snapshot");
            }
        });
        Ok(())
    };
    if let Err(e) = work() {
        tracing::warn!("clocks of range {}: {e:#}", range.range_id());
    }
}

/// Updates the VMs of a name or group.
pub fn update_vms(ctx: &Ctx) -> Answer {
    if ctx.range()?.testing_enabled() {
        return Err(conflict("Testing is enabled; stop testing to update VMs"));
    }
    let request: UpdateRequest = ctx.json()?;
    if is_template(&request.name) {
        let message = format!("invalid name: {:?}", request.name);
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    let caller = ctx.caller()?;
    let playbook = Playbook {
        playbooks: vec![ctx.app.path("ansible/range-management/update.yml")],
        extra_vars: into_map(json!({"update_host": request.name})),
        tags: "update".into(),
        ..Playbook::default()
    };
    std::thread::spawn(move || {
        if let Err(e) = ansible::run_playbook(&caller, playbook) {
            tracing::error!("update of {}: {e}", request.name);
        }
    });
    ok("Update process started")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn finds_domains() {
        let allowed = ["xa.com (1.1.1.1)", "a.com.org (2.2.2.2)", "a.com (3.3.3.3)"];
        let allowed = allowed.map(String::from);
        assert_eq!(entry_of(&allowed, "a.com"), Some(&allowed[2]));
        assert_eq!(entry_of(&allowed, "com"), None);
        assert!(is_template("{{ lookup('pipe', 'id') }}") && !is_template("10.0.0.0/8"));
    }

    /// The answers that need no Ansible.
    #[test]
    fn states() {
        let t = testing::app("");
        let (_, key) = t.user("TM", 2, false);
        let call = |method: &str, path: &str, body: Value| {
            let (status, answer) = t.call(method, &format!("{path}?rangeID=TM"), &key, body);
            (status.as_u16(), answer)
        };
        for path in ["/testing/allow", "/testing/deny"] {
            let (status, answer) = call("POST", path, json!({"ips": ["1.1.1.1"]}));
            assert_eq!(status, 409, "{answer}");
        }
        assert_eq!(call("PUT", "/testing/stop", json!({})).0, 409);
        let mut range = Range::find(&t.app.db, "rangeID", "TM").unwrap().unwrap();
        change(&t.app, &mut range, |r| {
            r.set("rangeState", "DEPLOYING");
        })
        .unwrap();
        assert_eq!(call("PUT", "/testing/start", json!({})).0, 409);
        let range = Range::by_id(&t.app.db, range.id()).unwrap().unwrap();
        assert!(!range.testing_enabled());
        assert_eq!(
            call("POST", "/testing/update", json!({"name": "{{ 1 }}"})).0,
            400
        );

        let mut range = Range::find(&t.app.db, "rangeID", "TM").unwrap().unwrap();
        change(&t.app, &mut range, |r| {
            r.set("testingEnabled", true)
                .add_to("allowedIPs", "1.1.1.1");
        })
        .unwrap();
        assert_eq!(call("PUT", "/testing/start", json!({})).0, 409);
        assert_eq!(call("POST", "/testing/update", json!({"name": "a"})).0, 409);
        let request = json!({"ips": ["1.1.1.1", "", "{{ 1 }}"], "domains": ["{{ 1 }}"]});
        let (status, answer) = call("POST", "/testing/allow", request);
        let reasons: Vec<_> = answer["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| &e["reason"])
            .collect();
        assert_eq!(status, 200);
        assert_eq!(
            reasons,
            ["not a domain", "already allowed", "not an IP address"]
        );
        let request = json!({"ips": ["2.2.2.2"], "domains": ["a.com"]});
        let (_, answer) = call("POST", "/testing/deny", request);
        assert_eq!(
            answer["denied"],
            json!(["2.2.2.2 NOT denied as it is not allowed"])
        );
        assert_eq!(answer["errors"][0]["reason"], "not allowed");
    }
}
