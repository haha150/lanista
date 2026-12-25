use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Probe, in_minutes, range_ip};
use serde_json::Value;

/// Phase 4: three ranges with baseline-small-linux.yml. C must stay unreachable throughout.
/// The key must be an admin's: an admin's link needs no approval by the other side.
pub fn range_links(t: &T) {
    let c = &suite(t, "links");
    const IDS: [&str; 3] = ["E2ELNKA", "E2ELNKB", "E2ELNKC"];
    let [id_a, id_b, _] = IDS;
    for id in IDS {
        test_user(t, c, id);
        must(
            t,
            c,
            &[
                "range",
                "config",
                "set",
                "-f",
                &fixture("baseline-small-linux.yml"),
                "-r",
                id,
            ],
        );
        must(t, c, &["range", "deploy", "-r", id]);
    }
    let [a, b, other] = &IDS.map(|id| wait_deploy(t, c, &["-r", id]));
    let link = |args: &[&str]| must(t, c, &[&["range", "link"], args].concat());
    // The ID of A's only link
    let link_id = || {
        let links: Vec<Value> = c
            .cli_json(in_minutes(1), &["range", "link", "list", "-r", id_a])
            .or_fatal(t, "link list");
        match &links[..] {
            [link] if link["status"] == "active" => {
                link["id"].as_str().unwrap_or_default().to_string()
            }
            _ => t.fatal(format!("links of A: {links:?}")),
        }
    };
    let router_rules =
        |t: &T| router_shell(t, c, a, "iptables-save | grep '^-A'; ip route").out_data;
    // Probes A (VLAN 10) -> B (VLAN 20) tcp/22, the reverse, and C from both
    let matrix = |t: &T, a_to_b: bool, b_to_a: bool| {
        let to = |r: &lanista_e2e::Range, vlan, octet| range_ip(r.range_number, vlan, octet);
        run_probes(
            t,
            c,
            a,
            &[
                Probe::new("-e2e-a", to(b, 20, 20), 22, a_to_b),
                Probe::new("-e2e-a", to(b, 10, 10), 22, b_to_a), // only open with a bidirectional link
                Probe::new("-e2e-a", to(other, 10, 10), 22, false),
            ],
        );
        run_probes(
            t,
            c,
            b,
            &[
                Probe::new("-e2e-b", to(a, 10, 10), 22, b_to_a),
                Probe::new("-e2e-b", to(other, 10, 10), 22, false),
            ],
        );
    };

    matrix(t, false, false);
    let before = router_rules(t);

    link(&["add", "-r", id_a, "--to", id_b, "--out", "10:20:tcp:22"]);
    let admin = c.clone();
    t.cleanup(move |t| {
        if let Ok(out) = admin.cli(
            in_minutes(1),
            &["range", "link", "list", "-r", id_a, "--json"],
        ) && out.contains("\"id\"")
        {
            t.log(format!("a link is still present after the test:\n{out}"));
        }
    });
    let id = link_id();
    t.run("one direction", |t| matrix(t, true, false));

    t.run("blocked in testing mode", |t| {
        start_testing(t, c, &["-r", id_a]);
        matrix(t, false, false);
    });
    t.run("restored after testing mode", |t| matrix(t, true, false));

    link(&["rm", &id, "-r", id_a]);
    t.run("removal restores the router", |t| {
        matrix(t, false, false);
        let after = router_rules(t);
        if after != before {
            t.fatal(format!("router state differs after removing the link:\n--- before\n{before}\n--- after\n{after}"));
        }
    });

    link(&["add", "-r", id_a, "--to", id_b, "--both", "all:all"]);
    let id = link_id();
    t.run("both directions", |t| matrix(t, true, true));
    link(&["rm", &id, "-r", id_a]);
}
