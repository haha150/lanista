//! Runs commands in VMs through the QEMU guest agent, with the rights the caller has in Proxmox.

use crate::access::vms_for_range;
use crate::http::{Answer, Ctx, fail, json};
use anyhow::Context;
use http::StatusCode;
use lanista_core::proxmox::ExecResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// `exec` for a request. Tests put something else in its place.
pub type Exec<'a> = &'a (dyn Fn(i64, &[&str], Duration) -> anyhow::Result<ExecResult> + Sync);

/// Runs a program in a VM and waits for its end.
pub fn exec(ctx: &Ctx, vmid: i64, command: &[&str], max: Duration) -> anyhow::Result<ExecResult> {
    let vm = crate::proxmox::find_vm(&crate::proxmox::client_for_user(ctx)?, vmid)?;
    vm.exec(command, max).context("guest agent")
}

/// What the router of a range says about Tailscale.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct TailscaleStatus {
    configured: bool,
    /// `Running`, `NeedsLogin`, `Stopped`… or `not installed`.
    state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    host_name: String,
    ips: Vec<String>,
    advertised_routes: Vec<String>,
    /// The routes that the admin of the tailnet allowed.
    approved_routes: Vec<String>,
    exit_node: bool,
    health: Vec<String>,
}

const TAILSCALE_STATUS: &str = r#"command -v tailscale >/dev/null 2>&1 || { echo '{"missing":true}'; exit 0; }
printf '{"status":'; tailscale status --json --peers=false || printf 'null'
printf ',"prefs":'; tailscale debug prefs 2>/dev/null || printf 'null'
printf '}'"#;

/// Reads the output of `TAILSCALE_STATUS`.
fn parse_tailscale_status(output: &str) -> anyhow::Result<TailscaleStatus> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Output {
        missing: bool,
        status: Status,
        prefs: Prefs,
    }
    #[derive(Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    struct Status {
        backend_state: String,
        health: Vec<String>,
        #[serde(rename = "Self")]
        this: Node,
    }
    impl Default for Status {
        fn default() -> Self {
            Self {
                backend_state: "unknown".into(),
                health: Vec::new(),
                this: Node::default(),
            }
        }
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Node {
        #[serde(rename = "HostName")]
        host_name: String,
        #[serde(rename = "TailscaleIPs")]
        ips: Vec<String>,
        #[serde(rename = "AllowedIPs")]
        allowed_ips: Vec<String>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "PascalCase")]
    struct Prefs {
        advertise_routes: Vec<String>,
    }
    let read = |text: &str| -> serde_json::Result<Output> {
        let mut value: Value = serde_json::from_str(text)?;
        crate::http::drop_nulls(&mut value);
        serde_json::from_value(value)
    };
    let output = read(output).context("unexpected output from the router")?;
    if output.missing {
        return Ok(TailscaleStatus {
            state: "not installed".into(),
            ..TailscaleStatus::default()
        });
    }
    let (exit, advertised_routes): (Vec<_>, Vec<_>) = output
        .prefs
        .advertise_routes
        .into_iter()
        .partition(|r| r == "0.0.0.0/0" || r == "::/0");
    let node = output.status.this;
    Ok(TailscaleStatus {
        configured: true,
        state: output.status.backend_state,
        host_name: node.host_name,
        ips: node.ips,
        advertised_routes,
        // Its own addresses are in the list too
        approved_routes: node
            .allowed_ips
            .into_iter()
            .filter(|a| !a.ends_with("/32") && !a.ends_with("/128"))
            .collect(),
        exit_node: !exit.is_empty(),
        health: output.status.health,
    })
}

pub fn get_range_tailscale(ctx: &Ctx) -> Answer {
    tailscale(ctx, &|vmid, command, max| exec(ctx, vmid, command, max))
}

fn tailscale(ctx: &Ctx, exec: Exec) -> Answer {
    let vms = vms_for_range(&ctx.app, &ctx.range()?)?;
    let router = vms.iter().find(|v| v.is_router()).ok_or_else(|| {
        fail(
            StatusCode::NOT_FOUND,
            "this range has no router yet: deploy it first",
        )
    })?;
    if !router.powered_on() {
        return Err(fail(
            StatusCode::CONFLICT,
            "the range router is powered off",
        ));
    }
    let bad = |text: String| fail(StatusCode::BAD_GATEWAY, text);
    let command = ["sh", "-c", TAILSCALE_STATUS];
    let result = exec(router.proxmox_id(), &command, Duration::from_secs(20))
        .map_err(|e| bad(format!("unable to ask the range router: {e:#}")))?;
    let status = parse_tailscale_status(&result.out_data).map_err(|e| bad(format!("{e:#}")))?;
    json(StatusCode::OK, &status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::models::{Range, RangeVm, Table};
    use crate::test_requests::call;
    use serde_json::json;

    #[test]
    fn tailscale_status() {
        let status =
            |output: &str| serde_json::to_value(parse_tailscale_status(output).unwrap()).unwrap();
        assert_eq!(
            status(
                r#"{"status":{"BackendState":"Running","Health":null,"Self":{"HostName":"ra-router","TailscaleIPs":["100.64.0.7","fd7a::7"],
                "AllowedIPs":["100.64.0.7/32","fd7a::7/128","10.2.10.0/24"]}},"prefs":{"AdvertiseRoutes":["10.2.10.0/24","10.2.20.0/24","0.0.0.0/0","::/0"]}}"#
            ),
            json!({"configured": true, "state": "Running", "hostName": "ra-router", "ips": ["100.64.0.7", "fd7a::7"],
                "advertisedRoutes": ["10.2.10.0/24", "10.2.20.0/24"], "approvedRoutes": ["10.2.10.0/24"], "exitNode": true, "health": []})
        );
        assert_eq!(
            status(r#"{"missing":true}"#),
            json!({"configured": false, "state": "not installed", "ips": [], "advertisedRoutes": [], "approvedRoutes": [],
                "exitNode": false, "health": []})
        );
        assert_eq!(
            status(r#"{"status":null,"prefs":null}"#)["state"],
            "unknown",
            "the service is down"
        );
        assert!(parse_tailscale_status("boom").is_err());
    }

    #[test]
    fn asks_the_router() {
        let t = testing::app("");
        let (_, key) = t.user("JD", 2, false);
        let ask = |answer: &str| {
            let exec = |vmid: i64, _: &[&str], _: Duration| {
                assert_eq!(vmid, 100);
                let mut result = ExecResult::default();
                result.out_data = answer.into();
                Ok(result)
            };
            call(&t, ("GET", "/range/tailscale"), &key, Value::Null, |ctx| {
                tailscale(ctx, &exec)
            })
        };
        assert_eq!(ask("").0, 404);
        let range = Range::find(&t.db, "rangeID", "JD").unwrap().unwrap();
        let mut vm = RangeVm::create();
        vm.set("name", "r")
            .set("range", range.id())
            .set("proxmoxID", 100)
            .set("isRouter", true);
        t.db.save(&mut vm).unwrap();
        assert_eq!(ask("").0, 409);
        vm.set("poweredOn", true);
        t.db.save(&mut vm).unwrap();
        assert_eq!(ask("{").0, 502);
        assert_eq!(ask(r#"{"missing":true}"#).1["state"], "not installed");
    }
}
