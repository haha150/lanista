//! Links between ranges.
//!
//! Applying one runs a playbook only on the routers; VMs are not touched. Routers are changed for the ranges the caller
//! has access to. The other side gets the change at its next deployment, or with `lanista range link apply`.

mod probe;
mod rules;

pub use probe::probe_range_link;
pub use rules::{LinkRule, normalize};

use crate::ansible::{AnsibleError, Playbook};
use crate::app::App;
use crate::http::{Answer, ApiError, Caller, Ctx, fail, json};
use crate::models::{Range, RangeLink, Table};
use http::StatusCode;
use rules::{Approval, Link, Rights};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// Changes the router of the range of the caller. Tests put something else in its place.
type Apply<'a> = &'a dyn Fn(&Caller, &Range) -> Result<(), String>;

impl Ctx {
    /// Reads a JSON body; a wrong one is an error with status 400.
    pub(crate) fn valid_json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        self.json()
            .map_err(|e| fail(e.status, format!("invalid body: {e}")))
    }
}

fn read_link(link: &RangeLink, a: &Range, b: &Range) -> Link {
    let approval = approval(link);
    Link {
        id: link.id().into(),
        range_a: a.range_id().into(),
        range_b: b.range_id().into(),
        range_a_number: a.range_number(),
        range_b_number: b.range_number(),
        rules: link.get_json("rules").unwrap_or_default(),
        allow_in_testing: link.allow_in_testing(),
        approved_a: approval.a,
        approved_b: approval.b,
        status: if approval.active() {
            "active"
        } else {
            "pending"
        },
        description: link.description().into(),
    }
}

fn approval(link: &RangeLink) -> Approval {
    Approval {
        a: link.approved_a(),
        b: link.approved_b(),
    }
}

fn sides(app: &App, link: &RangeLink) -> anyhow::Result<(Range, Range)> {
    let find = |id: &str| -> anyhow::Result<Range> {
        Range::by_id(&app.db, id)?.ok_or_else(|| anyhow::anyhow!("link references a missing range"))
    };
    Ok((find(link.range_a())?, find(link.range_b())?))
}

fn links_of(app: &App, range: &Range) -> anyhow::Result<Vec<Link>> {
    let condition = "range_a = ?1 OR range_b = ?1 ORDER BY rowid";
    RangeLink::select(&app.db, condition, &[&range.id()])?
        .iter()
        .map(|link| {
            let (a, b) = sides(app, link)?;
            Ok(read_link(link, &a, &b))
        })
        .collect()
}

/// The active links of a range as its router needs them: the variable `lanista_links` for Ansible.
pub fn router_links(app: &App, range: &Range) -> anyhow::Result<Vec<Value>> {
    let mut links = links_of(app, range)?;
    links.retain(|l| l.status == "active");
    let peers = rules::router_peers(range.range_number(), &links);
    Ok(peers
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()?)
}

fn run_playbook(caller: &Caller, range: &Range) -> Result<(), String> {
    let links = router_links(&caller.app, range).map_err(|e| format!("{e:#}"))?;
    let playbook = Playbook {
        playbooks: vec![
            caller
                .app
                .path("ansible/range-management/lanista-links.yml"),
        ],
        extra_vars: Map::from_iter([("lanista_links".into(), links.into())]),
        ..Playbook::default()
    };
    crate::ansible::run_playbook(&caller.with_range(range), playbook)
        .map(drop)
        .map_err(|e: AnsibleError| e.to_string())
}

/// Changes the routers of the ranges the caller has access to, and says what happened to each.
fn apply_to(ctx: &Ctx, ranges: &[&Range], apply: Apply) -> Result<Vec<String>, ApiError> {
    let caller = ctx.caller()?;
    let one = |r: &&Range| {
        let id = r.range_id();
        if !ctx.has_range_access(r.range_number()) && !ctx.caller_is_admin() {
            return format!(
                "{id}: not applied (no access): its owner must run `lanista range link apply` or redeploy"
            );
        }
        match apply(&caller, r) {
            Ok(()) => format!("{id}: router updated"),
            Err(e) => format!("{id}: apply failed: {e}"),
        }
    };
    Ok(ranges.iter().map(one).collect())
}

pub fn get_range_links(ctx: &Ctx) -> Answer {
    json(StatusCode::OK, &links_of(&ctx.app, &ctx.range()?)?)
}

pub fn create_range_link(ctx: &Ctx) -> Answer {
    create(ctx, &run_playbook)
}

fn create(ctx: &Ctx, apply: Apply) -> Answer {
    #[derive(Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    #[derive(Default)]
    struct Request {
        #[serde(rename = "peerRangeID")]
        peer_range_id: String,
        rules: Vec<LinkRule>,
        allow_in_testing: bool,
        description: String,
    }
    let bad = |message: String| fail(StatusCode::BAD_REQUEST, message);
    let (a, user) = (ctx.range()?, ctx.user()?);
    let request: Request = ctx.valid_json()?;
    let rules = normalize(&request.rules).map_err(bad)?;
    let b =
        Range::find(&ctx.app.db, "rangeID", request.peer_range_id.trim())?.ok_or_else(|| {
            fail(
                StatusCode::NOT_FOUND,
                format!("range {:?} not found", request.peer_range_id),
            )
        })?;
    if a.id() == b.id() {
        return Err(bad("a range cannot be linked to itself".into()));
    }
    let rights = rights(ctx, &a, &b);
    let mut link = RangeLink::create();
    // Two requests at the same time must not make two links
    let approval = ctx.app.db.transaction(|db| {
        let condition =
            "(range_a = ?1 AND range_b = ?2) OR (range_a = ?2 AND range_b = ?1) ORDER BY rowid";
        if let Some(old) = RangeLink::select(db, condition, &[&a.id(), &b.id()])?.first() {
            let message = format!(
                "{} and {} are already linked (link {}): remove it first to change the rules",
                a.range_id(),
                b.range_id(),
                old.id()
            );
            return Err(fail(StatusCode::CONFLICT, message));
        }
        let approval = Approval::new(rights).map_err(|e| fail(StatusCode::FORBIDDEN, e))?;
        link.set("range_a", a.id()).set("range_b", b.id());
        link.set_json("rules", &rules)
            .set("allow_in_testing", request.allow_in_testing);
        link.set("approved_a", approval.a)
            .set("approved_b", approval.b);
        link.set("description", request.description.as_str())
            .set("created_by", user.id());
        db.save(&mut link).map_err(|e| bad(e.to_string()))?;
        Ok(approval)
    })?;
    let applied = if approval.active() {
        apply_to(ctx, &[&a, &b], apply)?
    } else {
        vec![format!(
            "pending: someone with access to {} must run `lanista range link approve {}`",
            b.range_id(),
            link.id()
        )]
    };
    json(
        StatusCode::CREATED,
        &json!({"link": read_link(&link, &a, &b), "apply": applied}),
    )
}

fn rights(ctx: &Ctx, a: &Range, b: &Range) -> Rights {
    Rights {
        a: ctx.has_range_access(a.range_number()),
        b: ctx.has_range_access(b.range_number()),
        admin: ctx.caller_is_admin(),
    }
}

struct Found {
    link: RangeLink,
    a: Range,
    b: Range,
    rights: Rights,
}

/// The link in the address. For people without access to one of its ranges there is none.
fn find_for_caller(ctx: &Ctx) -> Result<Found, ApiError> {
    let not_found = || fail(StatusCode::NOT_FOUND, "link not found");
    let link = RangeLink::by_id(&ctx.app.db, ctx.param("id"))?.ok_or_else(not_found)?;
    let (a, b) = sides(&ctx.app, &link)?;
    let rights = rights(ctx, &a, &b);
    if !rights.a && !rights.b && !rights.admin {
        return Err(not_found());
    }
    Ok(Found { link, a, b, rights })
}

pub fn approve_range_link(ctx: &Ctx) -> Answer {
    approve(ctx, &run_playbook)
}

fn approve(ctx: &Ctx, apply: Apply) -> Answer {
    let Found {
        mut link,
        a,
        b,
        rights,
    } = find_for_caller(ctx)?;
    let before = approval(&link);
    let after = before
        .approve(rights)
        .map_err(|e| fail(StatusCode::FORBIDDEN, e))?;
    link.set("approved_a", after.a).set("approved_b", after.b);
    ctx.app.db.save(&mut link)?;
    let mut answer = json!({"link": read_link(&link, &a, &b)});
    if after.active() && !before.active() {
        answer["apply"] = apply_to(ctx, &[&a, &b], apply)?.into();
    }
    json(StatusCode::OK, &answer)
}

pub fn delete_range_link(ctx: &Ctx) -> Answer {
    delete(ctx, &run_playbook)
}

fn delete(ctx: &Ctx, apply: Apply) -> Answer {
    let Found { link, a, b, .. } = find_for_caller(ctx)?;
    ctx.app.db.delete(&link)?;
    let mut answer = json!({"result": "link removed"});
    if approval(&link).active() {
        answer["apply"] = apply_to(ctx, &[&a, &b], apply)?.into();
    }
    json(StatusCode::OK, &answer)
}

/// Writes the links of a range to its router again.
pub fn apply_range_links(ctx: &Ctx) -> Answer {
    let applied = apply_to(ctx, &[&ctx.range()?], &run_playbook)?;
    json(StatusCode::OK, &json!({"apply": applied}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use crate::test_requests::call;
    use std::cell::RefCell;

    #[test]
    fn life_of_a_link() {
        let t = testing::app("");
        let (_, alice) = t.user("RA", 3, false);
        let (_, bob) = t.user("RB", 7, false);
        let (_, carol) = t.user("RC", 9, false);
        let applied = RefCell::new(Vec::new());
        let apply = |_: &Caller, r: &Range| {
            applied.borrow_mut().push(r.range_id().to_owned());
            Ok(())
        };
        let taken = || applied.take().join(",");
        let rules = json!([{"from": "a", "vlanSrc": "10", "vlanDst": "20", "protocol": "tcp", "ports": "22"}]);
        let make = |key: &str, peer: &str, rules: &Value| {
            let body = json!({"peerRangeID": peer, "rules": rules});
            call(&t, ("POST", "/links"), key, body, |ctx| create(ctx, &apply))
        };
        let router_a = |t: &TestApp| {
            let a = Range::find(&t.db, "rangeID", "RA").unwrap().unwrap();
            router_links(t, &a).unwrap()
        };

        assert_eq!(make(&alice, "RB", &json!([{"from": "x"}])).0, 400);
        assert_eq!(make(&alice, "RB", &Value::Null).0, 400);
        assert_eq!(make(&alice, "RA", &rules).0, 400, "itself");
        let (code, m) = make(&alice, "NOPE", &rules);
        assert_eq!(
            (code, &m["error"]),
            (404, &json!("range \"NOPE\" not found"))
        );

        // Alice has only A: nothing happens yet
        let (code, m) = make(&alice, "RB", &rules);
        let id = m["link"]["id"].as_str().unwrap().to_owned();
        assert_eq!((code, &m["link"]["status"]), (201, &json!("pending")));
        assert_eq!(m["link"]["rules"], rules);
        assert_eq!(taken(), "");
        assert_eq!(make(&alice, "RB", &rules).0, 409);
        assert_eq!(make(&bob, "RA", &rules).0, 409, "the other way round");
        assert!(router_a(&t).is_empty(), "a pending link is on the router");

        let (approve_path, delete_path) = (format!("/links/{id}/approve"), format!("/links/{id}"));
        let approve_as = |key: &str| {
            call(&t, ("POST", &approve_path), key, Value::Null, |ctx| {
                approve(ctx, &apply)
            })
        };
        let delete_as = |key: &str| {
            call(&t, ("DELETE", &delete_path), key, Value::Null, |ctx| {
                delete(ctx, &apply)
            })
        };
        // Carol has neither
        assert_eq!(approve_as(&carol).0, 404);
        assert_eq!(delete_as(&carol).0, 404);
        assert_eq!(t.call("GET", "/links", &carol, Value::Null).1, json!([]));

        // Bob has B, so only that router is changed
        let (code, m) = approve_as(&bob);
        assert_eq!((code, &m["link"]["status"]), (200, &json!("active")));
        assert_eq!(taken(), "RB");
        let notes = m["apply"].as_array().unwrap();
        assert!(
            notes.len() == 2 && notes[0].as_str().unwrap().starts_with("RA: not applied"),
            "{notes:?}"
        );
        let links = router_a(&t);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0]["peer_number"], 7);
        assert_eq!(links[0]["rules"][0]["direction"], "out");
        let (_, list) = t.call("GET", "/links", &alice, Value::Null);
        assert_eq!(list[0]["rangeBNumber"], 7);

        assert_eq!(delete_as(&alice).0, 200);
        assert_eq!(taken(), "RA");
        assert!(router_a(&t).is_empty());

        // With access to both, the link works at once
        let (mut dan, key) = t.user("RD", 10, false);
        let id = |name| Range::find(&t.db, "rangeID", name).unwrap().unwrap();
        dan.add_to("ranges", id("RA").id())
            .add_to("ranges", id("RB").id());
        t.db.save(&mut dan).unwrap();
        let body = json!({"peerRangeID": "RB", "rules": rules});
        let (code, m) = call(&t, ("POST", "/links?rangeID=RA"), &key, body, |ctx| {
            create(ctx, &apply)
        });
        assert_eq!((code, &m["link"]["status"]), (201, &json!("active")));
        assert_eq!(taken(), "RA,RB");
        assert_eq!(
            m["apply"],
            json!(["RA: router updated", "RB: router updated"])
        );
    }
}
