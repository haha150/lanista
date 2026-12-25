use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, Range, range_ip, truncate};
use serde::Deserialize;
use std::thread;
use std::time::Duration;

/// Renders tailscale-router.yml with the auth key and the login server (Headscale), if there is one, and returns the path
/// of the file. enabled=false renders the "off" config.
fn render_fixture(t: &T, key: &str, login_server: &str, enabled: bool) -> String {
    let raw = std::fs::read_to_string(fixture("tailscale-router.yml")).or_fatal(t, "read fixture");
    let mut out = String::new();
    for line in raw.lines() {
        if line.contains("__TAILSCALE_LOGIN_SERVER__") {
            if login_server.is_empty() {
                continue;
            }
            out += &line.replacen(
                r#""https://__TAILSCALE_LOGIN_SERVER__""#,
                &format!("\"{login_server}\""),
                1,
            );
        } else if line.contains("__TAILSCALE_AUTHKEY__") {
            out += &line.replacen("__TAILSCALE_AUTHKEY__", key, 1);
        } else if !enabled && line.trim() == "enabled: true" {
            out += &line.replacen("true", "false", 1);
        } else {
            out += line;
        }
        out.push('\n');
    }
    temp_file(t, "tailscale-router.yml", &out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Status {
    backend_state: String,
    #[serde(rename = "Self")]
    this: Device,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Device {
    host_name: String,
    primary_routes: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Prefs {
    #[serde(rename = "AdvertiseRoutes")]
    advertise_routes: Option<Vec<String>>,
    #[serde(rename = "ExitNodeID")]
    exit_node_id: String,
    #[serde(rename = "CorpDNS")]
    corp_dns: bool,
}

/// The state of tailscale on the router, which must be logged in.
#[track_caller]
fn router_status(t: &T, c: &Config, r: &Range) -> Status {
    let out = router_shell(t, c, r, "tailscale status --json --peers=false");
    let status: Status = serde_json::from_str(&out.out_data).or_fatal(
        t,
        &format!(
            "parse tailscale status {}{}",
            truncate(&out.out_data, 2000),
            out.err_data
        ),
    );
    if status.backend_state != "Running" {
        t.fatal(format!(
            "tailscale BackendState = {:?}, want Running",
            status.backend_state
        ));
    }
    status
}

/// Deploys a range whose router joins a tailnet (Tailscale SaaS, or Headscale with LANISTA_TAILSCALE_LOGIN_SERVER) and
/// advertises VLAN 10 only.
///
/// Needs LANISTA_TAILSCALE_AUTHKEY: a reusable, pre-authorized (ideally ephemeral) key. For the routes to become primary,
/// approve them in the admin console / `headscale routes enable`, or use autoApprovers.
pub fn tailscale(t: &T) {
    let admin = suite(t, "tailscale");
    let var = |name| std::env::var(name).unwrap_or_default();
    let (key, login) = (
        var("LANISTA_TAILSCALE_AUTHKEY"),
        var("LANISTA_TAILSCALE_LOGIN_SERVER"),
    );
    if key.is_empty() {
        t.skip("LANISTA_TAILSCALE_AUTHKEY not set: the tailscale suite needs an auth key for a test tailnet or Headscale");
    }
    let c = &test_user(t, &admin, "E2ETS");
    let r = &deploy_config_file(t, c, &render_fixture(t, &key, &login, true), &[]);
    let n = r.range_number;
    let (vlan10, vlan20) = (range_ip(n, 10, 0) + "/24", range_ip(n, 20, 0) + "/24");

    t.run("router is logged in", |t| {
        let device = router_status(t, c, r).this;
        must_contain(
            t,
            "tailnet hostname",
            &device.host_name.to_lowercase(),
            "-e2e-router",
        );
        t.log(format!(
            "primary routes (need approval on the control server): {:?}",
            device.primary_routes
        ));
    });

    t.run("only the selected VLANs are advertised", |t| {
        let out = router_shell(t, c, r, "tailscale debug prefs").out_data;
        let prefs: Prefs = serde_json::from_str(&out)
            .or_fatal(t, &format!("parse prefs {}", truncate(&out, 2000)));
        if prefs.advertise_routes.as_deref() != Some(std::slice::from_ref(&vlan10)) {
            t.fatal(format!(
                "AdvertiseRoutes = {:?}, want [{vlan10}]",
                prefs.advertise_routes
            ));
        }
        if !prefs.exit_node_id.is_empty() || prefs.corp_dns {
            t.fatal(format!(
                "router must not use an exit node or tailnet DNS: {prefs:?}"
            ));
        }
    });

    let to_vlan10 = format!("-d {vlan10} -i tailscale0");
    t.run("router firewall", |t| {
        let out = router_shell(
            t,
            c,
            r,
            "iptables -S FORWARD; iptables -S LANISTA_TAILSCALE; iptables -S LANISTA_TAILSCALE_IN",
        )
        .out_data;
        if !out
            .lines()
            .nth(1)
            .is_some_and(|rule| rule.ends_with("-j LANISTA_TAILSCALE"))
        {
            t.fatal(format!(
                "first FORWARD rule must jump to LANISTA_TAILSCALE:\n{out}"
            ));
        }
        must_contain(t, "tailnet -> VLAN 10", &out, &to_vlan10);
        if out.contains(&vlan20) {
            t.fatal(format!(
                "VLAN 20 must not be reachable from the tailnet:\n{out}"
            ));
        }
    });

    let a = find(t, r, "-e2e-ts-a");
    t.run(
        "testing mode keeps the tailnet and blocks VM internet",
        |t| {
            start_testing(t, c, &[]);
            thread::sleep(Duration::from_secs(15)); // conntrack was flushed; let tailscaled reconnect
            router_status(t, c, r);
            let out = router_shell(t, c, r, "iptables -S LANISTA_TAILSCALE").out_data;
            must_contain(t, "tailnet -> VLAN 10 in testing mode", &out, &to_vlan10);
            if internet_reachable(t, c, a) {
                t.fatal("VM reached the internet while in testing mode");
            }
        },
    );

    t.run("disabling removes tailscale from the router", |t| {
        let r = deploy_config_file(t, c, &render_fixture(t, &key, &login, false), &["-t", "network"]);
        let script = "command -v tailscale || echo no-tailscale; iptables-save | grep -c LANISTA_TAILSCALE || true";
        let out = router_shell(t, c, &r, script).out_data;
        must_contain(t, "tailscale binary removed", &out, "no-tailscale");
        if !out.trim().ends_with("\n0") {
            t.fatal(format!("Lanista Tailscale chains still present:\n{out}"));
        }
    });
}
