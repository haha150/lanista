//! Shows what a deployment would change.
//!
//! A deployment clones the VMs whose name does not exist yet, and configures the others again. It never changes the
//! hardware, VLAN or template of an existing VM, and never deletes a VM that is no longer in the config. Users see
//! that here, and not only afterwards.

use crate::access::vms_for_range;
use crate::http::{Answer, Ctx, fail, failed, json};
use crate::models::{Range, RangeVm as Vm};
use crate::range_config::{self, RangeConfig, insert_range_id};
use crate::{community, quotas, templates, validate, vms};
use http::StatusCode;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::net::Ipv4Addr;
use std::sync::LazyLock;

/// Stands for the range ID in range configs.
pub static RANGE_ID_PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*range_id\s*\}\}").expect("a correct pattern"));

/// The VM does not exist: it is cloned.
const CREATE: &str = "create";
/// The VM exists: configuration and roles run again.
const CONFIGURE: &str = "configure";
/// The VM exists, but is not in the config: nothing happens to it.
const LEFTOVER: &str = "leftover";
/// How notes start about something in the config that a deployment does not do.
const NOT_APPLIED: &str = "will not change";

#[derive(Default, Serialize)]
struct PlannedVm {
    name: String,
    action: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    template: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    ip: String,
    cpus: i64,
    ram: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<String>,
}

#[derive(Default, Serialize)]
struct Plan {
    #[serde(rename = "rangeID")]
    range_id: String,
    /// The router first, then those of the config, then the rest.
    vms: Vec<PlannedVm>,
    summary: BTreeMap<&'static str, usize>,
    /// With these, a deployment is refused or fails.
    problems: Vec<String>,
    warnings: Vec<String>,
}

impl PlannedVm {
    /// An existing VM keeps its CPUs and RAM, whatever the config says.
    fn keep_hardware(&mut self, vm: &Vm) {
        self.action = CONFIGURE;
        if ![0, self.cpus].contains(&vm.cpu()) {
            self.notes.push(format!(
                "{NOT_APPLIED}: the VM has {} CPU(s), the config says {}",
                vm.cpu(),
                self.cpus
            ));
            self.cpus = vm.cpu();
        }
        if ![0, self.ram].contains(&vm.ram()) {
            self.notes.push(format!(
                "{NOT_APPLIED}: the VM has {} GB RAM, the config says {} GB",
                vm.ram(),
                self.ram
            ));
            self.ram = vm.ram();
        }
    }
}

/// Compares a config with the VMs there are.
fn plan_vms(
    config: &RangeConfig,
    existing: &[Vm],
    range: &Range,
    default_router_template: &str,
) -> Vec<PlannedVm> {
    let (id, number) = (range.range_id(), range.range_number());
    let find = |name: &str| existing.iter().find(|vm| vm.name() == name);

    // The same defaults as in range-management/lanista.yml
    let own = config.router.clone().unwrap_or_default();
    let or = |value: i64, default| if value > 0 { value } else { default };
    let mut router = PlannedVm {
        name: match own.vm_name.as_str() {
            "" => range_config::default_router_vm_name(id),
            name => insert_range_id(name, id),
        },
        action: CREATE,
        template: match own.template {
            t if t.is_empty() => default_router_template.into(),
            t => t,
        },
        ip: format!("192.0.2.{}", 100 + number),
        cpus: or(own.cpus, 2),
        ram: if own.ram_gb > 0.0 {
            own.ram_gb as i64
        } else {
            2
        },
        notes: Vec::new(),
    };
    if let Some(vm) = find(&router.name) {
        router.keep_hardware(vm);
    }
    let mut planned = vec![router];

    for vm in &config.lanista {
        let mut new = PlannedVm {
            name: insert_range_id(&vm.vm_name, id),
            action: CREATE,
            template: vm.template.clone(),
            ip: format!("10.{number}.{}.{}", vm.vlan, vm.ip_last_octet),
            cpus: vm.cpus,
            ram: vm.ram_gb as i64,
            notes: Vec::new(),
        };
        if let Some(old) = find(&new.name) {
            new.keep_hardware(old);
            // Only addresses in this range say anything about the VLAN
            if let Ok([10, r, vlan, octet]) = old.ip().parse::<Ipv4Addr>().map(|ip| ip.octets())
                && i64::from(r) == number
            {
                if i64::from(vlan) != vm.vlan {
                    new.notes.push(format!(
                        "{NOT_APPLIED}: the VM is on VLAN {vlan} ({}), the config says VLAN {}",
                        old.ip(),
                        vm.vlan
                    ));
                } else if i64::from(octet) != vm.ip_last_octet {
                    let note = format!("IP address: {} -> {}", old.ip(), new.ip);
                    new.notes.push(note);
                }
            }
        }
        planned.push(new);
    }

    let wanted: HashSet<&str> = planned.iter().map(|vm| vm.name.as_str()).collect();
    let mut leftovers: Vec<&Vm> = existing
        .iter()
        .filter(|vm| !wanted.contains(vm.name()))
        .collect();
    leftovers.sort_by_key(|vm| vm.name());
    planned.extend(leftovers.into_iter().map(|vm| PlannedVm {
        name: vm.name().into(),
        action: LEFTOVER,
        template: String::new(),
        ip: vm.ip().into(),
        cpus: vm.cpu(),
        ram: vm.ram(),
        notes: vec!["not in the config: the deploy leaves it running; remove it with `lanista vm destroy`".into()],
    }));
    planned
}

/// Every new range needs a router, whatever VMs it has.
fn router_problem(router: &PlannedVm, built: &[String]) -> Option<String> {
    let name = &router.template;
    (router.action == CREATE && !built.contains(name)).then(|| {
        format!("the range's router needs the template {name}, which is not built: run `lanista templates build -n {name}`")
    })
}

/// What the router is made from when the config does not say.
fn default_router_template(ctx: &Ctx) -> String {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Settings {
        default_router_template_name: String,
    }
    let settings = fs::read(ctx.app.path("ansible/server-config.yml"))
        .ok()
        .and_then(|yaml| range_config::from_yaml::<Settings>(&yaml).ok())
        .unwrap_or_default();
    match settings.default_router_template_name {
        t if t.is_empty() => "debian-13-x64-server-template".into(),
        t => t,
    }
}

pub fn post_range_plan(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Body {
        config: String,
    }
    let mut range = ctx.range()?;
    let bad_request = |message| fail(StatusCode::BAD_REQUEST, message);
    let body: Body = ctx
        .json()
        .map_err(|e| bad_request(format!("invalid body: {e}")))?;
    let yaml = if body.config.trim().is_empty() {
        fs::read(range_config::path(&ctx.app, range.range_id())).map_err(|_| {
            fail(
                StatusCode::NOT_FOUND,
                "this range has no saved config: set one, or send a config to plan",
            )
        })?
    } else {
        body.config.into_bytes()
    };
    let yaml = community::convert_range_config(yaml);
    let config = RangeConfig::parse(&yaml)
        .map_err(|e| bad_request(format!("Configuration error: {e:#}")))?;
    vms::update_range_vm_data(ctx, &mut range).map_err(failed("unable to read the range's VMs"))?;

    let caller = ctx.caller()?;
    let checks = Checks {
        built: templates::names(&caller, true),
        config: validate::schema(&ctx.app)
            .and_then(|schema| validate::check_schema(&schema, &yaml))
            .and_then(|()| validate::check_range(&caller, &yaml)),
        quota: quotas::check_config(&ctx.app, &caller.user, range.range_id(), &yaml),
    };
    let existing = vms_for_range(&ctx.app, &range)?;
    let vms = plan_vms(&config, &existing, &range, &default_router_template(ctx));
    json(StatusCode::OK, &plan(&range, vms, checks))
}

struct Checks {
    /// The names of the templates that are ready.
    built: anyhow::Result<Vec<String>>,
    config: anyhow::Result<()>,
    quota: anyhow::Result<Vec<quotas::QuotaViolation>>,
}

fn plan(range: &Range, vms: Vec<PlannedVm>, checks: Checks) -> Plan {
    let mut plan = Plan {
        range_id: range.range_id().into(),
        vms,
        ..Default::default()
    };
    match checks.built {
        Ok(built) => plan.problems.extend(router_problem(&plan.vms[0], &built)),
        Err(e) => plan.warnings.push(format!("templates not checked: {e:#}")),
    }
    for vm in &plan.vms {
        *plan.summary.entry(vm.action).or_default() += 1;
    }
    if let Err(e) = checks.config {
        plan.problems.push(format!("{e:#}"));
    }
    match checks.quota {
        Ok(v) if v.is_empty() => {}
        Ok(v) => plan.problems.push(quotas::format_violations(&v)),
        Err(e) => plan.warnings.push(format!("quota not checked: {e:#}")),
    }
    if range.testing_enabled() {
        plan.problems
            .push("testing mode is on: a deploy is refused unless forced".into());
    }
    let differs = |vm: &&PlannedVm| vm.notes.iter().any(|n| n.starts_with(NOT_APPLIED));
    match plan.vms.iter().filter(differs).count() {
        0 => {}
        n => plan.warnings.push(format!(
            "{n} existing VM(s) differ from the config in ways a deploy does not apply. To apply them, destroy the VM (`lanista vm destroy`) and deploy again"
        )),
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::models::Table;
    use anyhow::anyhow;
    use serde_json::{Value, json};

    const CONFIG: &str = r#"
lanista:
  - {vm_name: "{{ range_id }}-dc", hostname: dc, template: win2022, vlan: 10, ip_last_octet: 11, cpus: 4, ram_gb: 8}
  - {vm_name: "{{ range_id }}-ws", hostname: ws, template: win11, vlan: 20, ip_last_octet: 21, cpus: 2, ram_gb: 4}
  - {vm_name: "{{ range_id }}-kali", hostname: kali, template: kali, vlan: 99, ip_last_octet: 1, cpus: 2, ram_gb: 4}
"#;

    fn vm(name: &str, ip: &str, cpu: i64, ram: i64) -> Vm {
        let mut vm = Vm::create();
        vm.set("name", name)
            .set("ip", ip)
            .set("cpu", cpu)
            .set("ram", ram);
        vm
    }

    fn range() -> Range {
        let mut range = Range::create();
        range.set("rangeID", "RA").set("rangeNumber", 2);
        range
    }

    fn compare(config: &str, existing: &[Vm]) -> Vec<PlannedVm> {
        let config = RangeConfig::parse(config.as_bytes()).unwrap();
        plan_vms(&config, existing, &range(), "default")
    }

    #[test]
    fn comparing_vms() {
        let existing = [
            vm("RA-router-debian13-x64", "192.0.2.102", 2, 2),
            vm("RA-dc", "10.2.10.12", 2, 8), // the address will change, but not the CPUs
            vm("RA-ws", "10.2.30.21", 2, 4), // wrong VLAN
            vm("RA-old", "10.2.10.50", 1, 1),
        ];
        let got = compare(CONFIG, &existing);
        let rows: Vec<_> = got
            .iter()
            .map(|v| (v.name.as_str(), v.action, v.notes.join(" | ")))
            .collect();
        let want = [
            ("RA-router-debian13-x64", CONFIGURE, ""),
            ("RA-dc", CONFIGURE, "will not change: the VM has 2 CPU(s), the config says 4 | IP address: 10.2.10.12 -> 10.2.10.11"),
            ("RA-ws", CONFIGURE, "will not change: the VM is on VLAN 30 (10.2.30.21), the config says VLAN 20"),
            ("RA-kali", CREATE, ""),
            ("RA-old", LEFTOVER, "not in the config: the deploy leaves it running; remove it with `lanista vm destroy`"),
        ]
        .map(|(name, action, notes)| (name, action, notes.to_owned()));
        assert_eq!(rows, want);
        // The address of a VM that is off is not known
        let off = compare(CONFIG, &[vm("RA-dc", "null", 4, 8)]);
        assert!(off[1].action == CONFIGURE && off[1].notes.is_empty());
    }

    #[test]
    fn the_router() {
        let router = |config: &str, existing: &[Vm]| compare(config, existing).remove(0);
        let r = router("lanista: []", &[]);
        assert_eq!((r.cpus, r.ram, r.action), (2, 2, CREATE));
        assert_eq!(
            (r.template.as_str(), r.ip.as_str()),
            ("default", "192.0.2.102")
        );
        let r = router("router: {template: deb, cpus: 4, ram_gb: 1.5}", &[]);
        assert_eq!((r.cpus, r.ram), (4, 1));
        assert!(router_problem(&r, &["kali".into()]).is_some());
        assert!(router_problem(&r, &["deb".into()]).is_none());
        let existing = [vm("RA-r", "", 2, 2)];
        let r = router("router: {vm_name: '{{ range_id }}-r', cpus: 4}", &existing);
        assert_eq!((r.cpus, r.notes.len()), (2, 1));
        assert!(router_problem(&r, &[]).is_none());
    }

    #[test]
    fn problems_and_warnings() {
        let mut range = range();
        range.set("testingEnabled", true);
        let existing = [vm("RA-dc", "10.2.10.11", 2, 8)];
        let checks = Checks {
            built: Ok(vec!["kali".into()]),
            config: Err(anyhow!("template kali is not built")),
            quota: Ok(vec![quotas::QuotaViolation {
                resource: "RAM".into(),
                limit: 10,
                current: 0,
                requested: 16,
            }]),
        };
        let plan = json!(plan(&range, compare(CONFIG, &existing), checks));
        assert_eq!(plan["summary"], json!({"create": 3, "configure": 1}));
        assert_eq!(
            plan["problems"],
            json!([
                "the range's router needs the template default, which is not built: run `lanista templates build -n default`",
                "template kali is not built",
                "Quota exceeded: RAM: limit 10, current 0, requested 16 (would be 16)",
                "testing mode is on: a deploy is refused unless forced",
            ])
        );
        assert_eq!(plan["warnings"].as_array().map(Vec::len), Some(1), "{plan}");
        assert_eq!(plan["vms"][3]["template"], "kali");
        assert_eq!(plan["vms"][3]["notes"], Value::Null);
    }

    #[test]
    fn a_range_without_config() {
        let t = testing::app("");
        let (_, key) = t.user("ALI", 2, false);
        assert_eq!(t.call("POST", "/range/plan", &key, json!(null)).0, 404);
        for wrong in [json!(5), json!("lanista: [")] {
            let body = json!({"config": wrong});
            assert_eq!(t.call("POST", "/range/plan", &key, body).0, 400, "{wrong}");
        }
    }
}
