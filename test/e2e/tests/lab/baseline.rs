use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Probe, in_minutes, range_ip};
use serde_json::Value;

/// The server answers, the key works, templates are listed.
pub fn smoke(t: &T) {
    let c = &suite(t, "");
    let until = in_minutes(2);
    must_contain(
        t,
        "version output",
        &must(t, c, &["version"]),
        "Lanista Server",
    );
    let templates: Vec<Value> = c
        .cli_json(until, &["templates", "list"])
        .or_fatal(t, "templates list");
    if templates.is_empty() {
        t.fatal("no templates listed");
    }
    // Installed for everyone on every server (default_roles.rs in lanista-api), unless an admin removed them
    let roles: Vec<Value> = c
        .cli_json(until, &["ansible", "role", "list"])
        .or_fatal(t, "ansible role list");
    for want in ["geerlingguy.docker", "haha150.ludus_tailscale"] {
        if !roles
            .iter()
            .any(|role| role["name"] == want && role["global"] == true)
        {
            t.error(format!(
                "{want} is not installed for everyone: journalctl -u lanista | grep 'default roles'"
            ));
        }
    }
}

/// The server checks a config against the schema.
pub fn rejects_invalid_config(t: &T) {
    let c = suite(t, "");
    if c.cli(
        in_minutes(2),
        &[
            "range",
            "config",
            "set",
            "-f",
            &fixture("invalid-unknown-router-key.yml"),
        ],
    )
    .is_ok()
    {
        t.fatal("server accepted a config with an unknown router key");
    }
}

/// Deploys the small Linux fixture and checks the features we must not break: firewall rules, testing mode (internet
/// blocked, then restored), snapshots.
pub fn baseline(t: &T) {
    let c = &test_user(t, &suite(t, "baseline"), "E2EBASE");
    let r = deploy_fixture(t, c, "baseline-small-linux.yml");
    let n = r.range_number;

    t.run("firewall matrix", |t| {
        run_probes(
            t,
            c,
            &r,
            &[
                Probe::new("-e2e-a", range_ip(n, 20, 20), 22, true), // rule: 10 -> 20 tcp/22
                Probe::new("-e2e-b", range_ip(n, 10, 10), 22, false), // default REJECT
            ],
        );
    });

    let a = find(t, &r, "-e2e-a");
    t.run("internet before testing mode", |t| {
        if !internet_reachable(t, c, a) {
            t.fatal("VM cannot reach the internet before testing mode");
        }
    });

    t.run("testing mode blocks internet", |t| {
        start_testing(t, c, &[]);
        if !get_range(t, c, &[]).testing_enabled {
            t.fatal("range does not report testingEnabled");
        }
        if internet_reachable(t, c, a) {
            t.fatal("VM reached the internet while in testing mode");
        }
    });

    t.run("internet restored after testing mode", |t| {
        if !internet_reachable(t, c, a) {
            t.fatal("VM cannot reach the internet after testing stop");
        }
    });

    t.run("snapshots", |t| {
        let until = in_minutes(20);
        let id = &a.proxmox_id.to_string();
        c.cli(
            until,
            &["snapshots", "create", "e2e-snap", "-n", id, "--noRAM"],
        )
        .or_fatal(t, "create");
        let list = c
            .cli(until, &["snapshots", "list", "-n", id])
            .or_fatal(t, "list");
        must_contain(t, "list", &list, "e2e-snap");
        c.cli(until, &["snapshots", "rm", "e2e-snap", "-n", id])
            .or_fatal(t, "rm");
    });
}
