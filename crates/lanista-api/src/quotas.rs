//! Quotas: how much a user may use. The limit of the user counts, otherwise the highest one of their groups,
//! otherwise the one in config.yml. 0 is no limit.

use crate::app::App;
use crate::dto;
use crate::http::{Answer, ApiError, Ctx, fail, json, ok};
use crate::models::{Group, Range, Table, User};
use anyhow::Context;
use http::StatusCode;
use lanista_core::{DbError, DbResult};

/// How much there is of what quotas limit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Amounts {
    ram: i64,
    cpu: i64,
    vms: i64,
    ranges: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaViolation {
    pub resource: String,
    pub limit: i64,
    pub current: i64,
    pub requested: i64,
}

/// The limits of a user, their groups and the server.
struct Limits([Amounts; 3]);

impl Limits {
    fn of(app: &App, user: &User) -> DbResult<Self> {
        let own = Amounts {
            ram: user.quota_ram(),
            cpu: user.quota_cpu(),
            vms: user.quota_vms(),
            ranges: user.quota_ranges(),
        };
        let mut group = Amounts::default();
        for g in Group::related(&app.db, user, "groups")? {
            group = Amounts {
                ram: group.ram.max(g.default_quota_ram()),
                cpu: group.cpu.max(g.default_quota_cpu()),
                vms: group.vms.max(g.default_quota_vms()),
                ranges: group.ranges.max(g.default_quota_ranges()),
            };
        }
        Ok(Self([own, group, of_server(app)]))
    }

    /// The limit that counts, and where it comes from: `U` for the user, `G` for a group, `S` for the server.
    fn one(&self, pick: fn(&Amounts) -> i64) -> (i64, &'static str) {
        let mut all = self.0.iter().map(pick).zip(["U", "G", "S"]);
        all.find(|(limit, _)| *limit > 0).unwrap_or((0, ""))
    }

    fn effective(&self) -> Amounts {
        Amounts {
            ram: self.one(|a| a.ram).0,
            cpu: self.one(|a| a.cpu).0,
            vms: self.one(|a| a.vms).0,
            ranges: self.one(|a| a.ranges).0,
        }
    }
}

fn of_server(app: &App) -> Amounts {
    let config = app.config();
    Amounts {
        ram: config.default_quota_ram,
        cpu: config.default_quota_cpu,
        vms: config.default_quota_vms,
        ranges: config.default_quota_ranges,
    }
}

/// What the ranges of a user use, without those of their groups, and without the range with the ID `except`.
fn used(app: &App, user: &User, except: &str) -> anyhow::Result<Amounts> {
    let mut used = Amounts::default();
    for range in Range::related(&app.db, user, "ranges")? {
        used.ranges += 1;
        if range.id() == except {
            continue;
        }
        let vms = crate::access::vms_for_range(app, &range)
            .with_context(|| format!("error finding VMs for range {}", range.range_id()))?;
        let mut has = Amounts::default();
        for vm in vms {
            has.ram += vm.ram();
            has.cpu += vm.cpu();
            has.vms += 1;
        }
        // The VMs of a deployment are written down only when somebody looks at the range
        if matches!(range.range_state(), "DEPLOYING" | "SUCCESS")
            && let Ok(config) = std::fs::read(crate::range_config::path(app, range.range_id()))
            && let Ok(wants) = needed(&config)
        {
            has.ram = has.ram.max(wants.ram);
            has.cpu = has.cpu.max(wants.cpu);
            has.vms = has.vms.max(wants.vms);
        }
        used.ram += has.ram;
        used.cpu += has.cpu;
        used.vms += has.vms;
    }
    Ok(used)
}

/// What the VMs in a range config need.
fn needed(config: &[u8]) -> anyhow::Result<Amounts> {
    let amount = |n: &serde_json::Value| -> anyhow::Result<i64> {
        if n.is_null() {
            return Ok(0);
        }
        let from_float = || n.as_f64().filter(|f| f.abs() < 1e15);
        n.as_i64()
            .or_else(|| from_float().map(|f| f.ceil() as i64))
            .with_context(|| format!("{n} is not a number"))
    };
    let read = || -> anyhow::Result<Amounts> {
        // The same reader as for the checks of the config, so that nothing means something else here
        let config = crate::range_config::parse(config)?;
        let mut needed = Amounts::default();
        for vm in config["lanista"].as_array().into_iter().flatten() {
            needed.ram = needed.ram.saturating_add(amount(&vm["ram_gb"])?);
            needed.cpu = needed.cpu.saturating_add(amount(&vm["cpus"])?);
            needed.vms += 1;
        }
        Ok(needed)
    };
    read().context("failed to parse range config YAML")
}

fn violation(resource: &str, limit: i64, current: i64, requested: i64) -> Option<QuotaViolation> {
    (limit != 0 && current.saturating_add(requested) > limit).then(|| QuotaViolation {
        resource: resource.into(),
        limit,
        current,
        requested,
    })
}

/// Would this range config break a quota of the user?
pub fn check_config(
    app: &App,
    user: &User,
    range_id: &str,
    config: &[u8],
) -> anyhow::Result<Vec<QuotaViolation>> {
    let limit = Limits::of(app, user)?.effective();
    let range = Range::find(&app.db, "rangeID", range_id)?
        .with_context(|| format!("error finding range {range_id}: not in database"))?;
    // A deployment replaces the VMs of the range
    let others = used(app, user, range.id()).context("failed to calculate user usage")?;
    let new = needed(config).context("failed to calculate config resources")?;
    let all = [
        violation("CPU", limit.cpu, others.cpu, new.cpu),
        violation("RAM", limit.ram, others.ram, new.ram),
        violation("VMs", limit.vms, others.vms, new.vms),
    ];
    Ok(all.into_iter().flatten().collect())
}

/// Would deploying the config a range has break a quota?
pub fn check_deploy(app: &App, user: &User, range_id: &str) -> anyhow::Result<Vec<QuotaViolation>> {
    let path = app.path(format!("ranges/{range_id}/range-config.yml"));
    let config = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()), // no VMs
        read => read.with_context(|| format!("failed to read range config {}", path.display()))?,
    };
    check_config(app, user, range_id, &config)
}

/// May the user have one more range?
pub fn check_range(app: &App, user: &User) -> anyhow::Result<Vec<QuotaViolation>> {
    let limit = Limits::of(app, user)?.effective().ranges;
    let used = used(app, user, "").context("failed to calculate user usage")?;
    let found = violation("Ranges", limit, used.ranges, 1);
    Ok(found.into_iter().collect())
}

pub fn format_violations(violations: &[QuotaViolation]) -> String {
    if violations.is_empty() {
        return String::new();
    }
    let parts = violations.iter().map(|v| {
        format!(
            "{}: limit {}, current {}, requested {} (would be {})",
            v.resource,
            v.limit,
            v.current,
            v.requested,
            v.current.saturating_add(v.requested)
        )
    });
    format!("Quota exceeded: {}", parts.collect::<Vec<_>>().join("; "))
}

fn admins_only(ctx: &Ctx, what: &str) -> Result<(), ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    let message = format!("only admins can {what}");
    Err(fail(StatusCode::FORBIDDEN, message))
}

fn status(limit: Amounts, used: Amounts) -> Answer {
    let status = dto::GetQuotaStatusResponse {
        limit_ram: limit.ram,
        limit_cpu: limit.cpu,
        limit_vms: limit.vms,
        limit_ranges: limit.ranges,
        used_ram: used.ram,
        used_cpu: used.cpu,
        used_vms: used.vms,
        used_ranges: used.ranges,
    };
    json(StatusCode::OK, &status)
}

pub fn get_user_quotas(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    status(
        Limits::of(&ctx.app, user)?.effective(),
        used(&ctx.app, user, "")?,
    )
}

pub fn get_all_user_quotas(ctx: &Ctx) -> Answer {
    admins_only(ctx, "view all users' quotas")?;
    let mut all = Vec::new();
    for user in User::all(&ctx.app.db)? {
        if user.user_id() == "ROOT" {
            continue;
        }
        let limits = Limits::of(&ctx.app, &user)?;
        let (limit, used) = (limits.effective(), used(&ctx.app, &user, "")?);
        all.push(dto::GetAllQuotaStatusResponseItem {
            user_id: user.user_id().into(),
            name: user.name().into(),
            limit_ram: limit.ram,
            limit_cpu: limit.cpu,
            limit_vms: limit.vms,
            limit_ranges: limit.ranges,
            used_ram: used.ram,
            used_cpu: used.cpu,
            used_vms: used.vms,
            used_ranges: used.ranges,
            source_ram: limits.one(|a| a.ram).1.into(),
            source_cpu: limits.one(|a| a.cpu).1.into(),
            source_vms: limits.one(|a| a.vms).1.into(),
            source_ranges: limits.one(|a| a.ranges).1.into(),
        });
    }
    all.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    json(StatusCode::OK, &all)
}

pub fn get_default_quotas(ctx: &Ctx) -> Answer {
    admins_only(ctx, "view the system default quotas")?;
    status(of_server(&ctx.app), Amounts::default())
}

pub fn get_group_quotas(ctx: &Ctx) -> Answer {
    admins_only(ctx, "view group quotas")?;
    let groups = Group::all(&ctx.app.db)?;
    let item = |g: &Group| dto::GetGroupQuotaResponseItem {
        name: g.name().into(),
        default_quota_ram: g.default_quota_ram(),
        default_quota_cpu: g.default_quota_cpu(),
        default_quota_vms: g.default_quota_vms(),
        default_quota_ranges: g.default_quota_ranges(),
        member_count: g.members().len() as i64,
    };
    let mut all: Vec<_> = groups.iter().map(item).collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    json(StatusCode::OK, &all)
}

pub fn set_user_quotas(ctx: &Ctx) -> Answer {
    admins_only(ctx, "set quotas")?;
    let body: dto::SetUserQuotaRequest = read_body(ctx)?;
    let values = [
        ("quotaRAM", body.quota_ram),
        ("quotaCPU", body.quota_cpu),
        ("quotaVMs", body.quota_vms),
        ("quotaRanges", body.quota_ranges),
    ];
    let done = set::<User>(ctx, ("user", "userID", "userIDs"), &body.user_ids, &values)?;
    ok(format!("Quotas updated for {done}"))
}

pub fn set_group_quotas(ctx: &Ctx) -> Answer {
    admins_only(ctx, "set group quotas")?;
    let body: dto::SetGroupQuotaRequest = read_body(ctx)?;
    let values = [
        ("defaultQuotaRAM", body.default_quota_ram),
        ("defaultQuotaCPU", body.default_quota_cpu),
        ("defaultQuotaVMs", body.default_quota_vms),
        ("defaultQuotaRanges", body.default_quota_ranges),
    ];
    let names = ("group", "name", "groupNames");
    let done = set::<Group>(ctx, names, &body.group_names, &values)?;
    ok(format!("Group quotas updated for {done}"))
}

fn read_body<T: serde::de::DeserializeOwned>(ctx: &Ctx) -> Result<T, ApiError> {
    ctx.json()
        .map_err(|e| fail(StatusCode::BAD_REQUEST, format!("invalid body: {e}")))
}

/// Sets the given values for all of `ids`, or for none. `names` are the word for the kind of record, the field with
/// the ID, and the field in the request. Returns whom it changed.
fn set<T: Table>(
    ctx: &Ctx,
    (kind, field, request_field): (&str, &str, &str),
    ids: &[String],
    values: &[(&str, Option<i64>)],
) -> Result<String, ApiError> {
    let bad = |message: String| fail(StatusCode::BAD_REQUEST, message);
    if ids.is_empty() {
        return Err(bad(format!("{request_field} is required")));
    }
    if values.iter().any(|(_, v)| v.is_some_and(|v| v < 0)) {
        return Err(bad("quota values must be >= 0".into()));
    }
    let done = ctx.app.db.transaction(|db| {
        let mut done = Vec::new();
        for id in ids {
            let found = T::find(db, field, id.trim())?;
            let mut record =
                found.ok_or_else(|| DbError::Other(format!("{kind} {id} not found")))?;
            if values.iter().all(|(_, v)| v.is_none()) {
                return Err(DbError::Other("no quota values given".into()));
            }
            for (name, value) in values {
                if let Some(value) = value {
                    record.set(name, *value);
                }
            }
            db.save(&mut record)?;
            done.push(record.get_str(field).to_owned());
        }
        Ok(done)
    });
    Ok(done.map_err(|e| bad(e.to_string()))?.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use crate::models::RangeVm;
    use serde_json::{Value, json};

    fn vm(t: &TestApp, range: &str, id: i64, cpu: i64, ram: i64) {
        let range = Range::find(&t.db, "rangeID", range).unwrap().unwrap();
        let mut vm = RangeVm::create();
        vm.set("range", range.id())
            .set("name", "a")
            .set("proxmoxID", id);
        vm.set("cpu", cpu).set("ram", ram);
        t.db.save(&mut vm).unwrap();
    }

    #[test]
    fn limits() {
        let t = testing::app("default_quota_ram: 8\ndefault_quota_cpu: 4\n");
        let (mut jd, _) = t.user("JD", 2, false);
        for (name, vms) in [("a", 5), ("b", 7)] {
            let mut group = Group::create();
            group
                .set("name", name)
                .set("defaultQuotaVMs", vms)
                .set("defaultQuotaCPU", 1);
            t.db.save(&mut group).unwrap();
            jd.add_to("groups", group.id());
        }
        jd.set("quotaRAM", 16);
        let limits = Limits::of(&t, &jd).unwrap();
        assert_eq!(limits.one(|a| a.ram), (16, "U"));
        assert_eq!(limits.one(|a| a.cpu), (1, "G"));
        assert_eq!(limits.one(|a| a.vms), (7, "G"));
        assert_eq!(limits.one(|a| a.ranges), (0, ""));
        let (other, _) = t.user("OT", 3, false);
        let limits = Limits::of(&t, &other).unwrap();
        assert_eq!(limits.one(|a| a.ram), (8, "S"));
        assert!(check_range(&t, &jd).unwrap().is_empty());
        jd.set("quotaRanges", 1);
        assert_eq!(
            format_violations(&check_range(&t, &jd).unwrap()),
            "Quota exceeded: Ranges: limit 1, current 1, requested 1 (would be 2)"
        );
    }

    #[test]
    fn a_deployment_replaces_the_vms_of_the_range() {
        let t = testing::app("default_quota_ram: 10\ndefault_quota_cpu: 6\n");
        let (mut jd, _) = t.user("JD", 2, false);
        jd.add_to("ranges", t.range("SECOND", 3).id());
        t.db.save(&mut jd).unwrap();
        t.range("COLLEAGUE", 4);
        vm(&t, "JD", 100, 2, 4);
        vm(&t, "SECOND", 101, 2, 4);
        vm(&t, "COLLEAGUE", 102, 2, 4);
        let config =
            b"lanista:\n- &a {cpus: 2, ram_gb: 3}\n- {<<: *a, ram_gb: 3.0}\n- vm_name: x\n";
        assert!(check_config(&t, &jd, "JD", config).unwrap().is_empty());
        let found = check_config(&t, &jd, "COLLEAGUE", config).unwrap();
        assert_eq!(
            format_violations(&found),
            "Quota exceeded: CPU: limit 6, current 4, requested 4 (would be 8); RAM: limit 10, current 8, requested 6 (would be 14)"
        );
        assert!(check_config(&t, &jd, "NONE", config).is_err());
        assert!(check_config(&t, &jd, "JD", b"lanista: [{cpus: two}]").is_err());
        let ram = |config: &str| needed(config.as_bytes()).unwrap().ram;
        assert_eq!(ram("lanista: [{ram_gb: 8.5}]"), 9);
        assert_eq!(ram("lanista: [{ram_gb: 6_4}]"), 64, "as Ansible reads it");
        assert_eq!(needed(b"").unwrap(), Amounts::default());
        assert!(check_deploy(&t, &jd, "JD").unwrap().is_empty());
    }

    #[test]
    fn handlers() {
        // The addresses below /user belong to root, those below /groups do not
        let (t, u) = (testing::root_app(""), testing::app(""));
        let ((_, jd), (_, admin)) = (t.user("JD", 2, false), t.user("AD", 3, true));
        vm(&t, "JD", 100, 2, 4);
        let put = |key: &str, body: Value| {
            let (status, answer) = t.call("PUT", "/user/quotas", key, body);
            (status.as_u16(), answer)
        };
        assert_eq!(put(&jd, json!({})).0, 403);
        for (body, error) in [
            (json!({}), "userIDs is required"),
            (json!({"userIDs": ["JD"]}), "no quota values given"),
            (
                json!({"userIDs": ["JD"], "quotaRAM": -1}),
                "quota values must be >= 0",
            ),
            (
                json!({"userIDs": ["JD", "XX"], "quotaRAM": 5}),
                "user XX not found",
            ),
        ] {
            assert_eq!(put(&admin, body), (400, json!({ "error": error })));
        }
        let own = || t.call("GET", "/user/quotas", &jd, Value::Null).1;
        assert_eq!(own()["limitRAM"], 0);
        assert_eq!(
            put(&admin, json!({"userIDs": [" JD", "AD"], "quotaRAM": 5})),
            (200, json!({"result": "Quotas updated for JD, AD"}))
        );
        assert_eq!(
            (&own()["limitRAM"], &own()["usedRAM"]),
            (&json!(5), &json!(4))
        );
        let (_, all) = t.call("GET", "/user/quotas/all", &admin, Value::Null);
        assert_eq!(all[0]["userID"], "AD");
        assert_eq!(all[1]["sourceRAM"], "U");
        let (status, _) = t.call("GET", "/user/quotas/all", &jd, Value::Null);
        assert_eq!(status, 403);
        assert_eq!(
            put(&admin, json!({"userIDs": ["JD"], "quotaRAM": 0})).0,
            200
        );
        assert_eq!(own()["limitRAM"], 0);
        let (_, admin) = u.user("AD", 3, true);
        let mut group = Group::create();
        group.set("name", "red");
        u.db.save(&mut group).unwrap();
        let body = json!({"groupNames": ["red"], "defaultQuotaVMs": 3});
        let (_, answer) = u.call("PUT", "/groups/quotas", &admin, body);
        assert_eq!(answer["result"], "Group quotas updated for red");
        let (_, groups) = u.call("GET", "/groups/quotas", &admin, Value::Null);
        assert_eq!(groups[0]["defaultQuotaVMs"], 3);
    }
}
