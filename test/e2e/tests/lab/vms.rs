use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, Probe, Range, in_minutes, range_ip};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
struct Plan {
    summary: HashMap<String, i32>,
    problems: Option<Vec<String>>,
}

impl Plan {
    fn of(t: &T, c: &Config) -> Plan {
        c.cli_json(in_minutes(2), &["range", "plan"])
            .or_fatal(t, "range plan")
    }

    fn count(&self, action: &str) -> i32 {
        self.summary.get(action).copied().unwrap_or_default()
    }
}

/// A user's day without an editor: build a range with commands, look at the plan, deploy, reach the machines, use power,
/// console and snapshots, change the range, and delete VMs.
pub fn vms(t: &T) {
    let c = &test_user(t, &suite(t, "vms"), "E2EVMS");
    const TEMPLATE: &str = "debian-12-x64-server";
    must(t, c, &["range", "config", "rm-vm", "--all"]); // a new range starts with an example config
    #[rustfmt::skip]
    must(t, c, &["range", "config", "add-vm", "web", "-t", TEMPLATE, "--vlan", "10", "--ram", "1", "--cpus", "1", "--packages", "nginx"]);
    must(
        t,
        c,
        &[
            "range", "config", "add-vm", "db", "-t", TEMPLATE, "--vlan", "20", "--ram", "1",
            "--cpus", "1",
        ],
    );
    must(
        t,
        c,
        &[
            "range",
            "config",
            "traffic",
            "--between-networks",
            "block",
            "--internet",
            "allow",
        ],
    );
    must(
        t,
        c,
        &["range", "config", "router", "--cpus", "1", "--ram", "1"],
    );

    t.run("mistakes are refused", |t| {
        must_fail(t, c, &["range", "config", "add-vm", "web", "-t", TEMPLATE]); // the name is taken
        must_fail(
            t,
            c,
            &["range", "config", "add-vm", "x", "-t", "no-such-template"],
        );
        must_fail(
            t,
            c,
            &[
                "range", "config", "add-vm", "x", "-t", TEMPLATE, "--vlan", "300",
            ],
        );
    });

    t.run("plan before the first deploy", |t| {
        let plan = Plan::of(t, c);
        if plan.problems.as_ref().is_some_and(|p| !p.is_empty()) || plan.count("create") != 3 {
            t.fatal(format!(
                "want 3 VMs to create (web, db, router) and no problems: {plan:?}"
            ));
        }
    });

    must(t, c, &["range", "deploy"]);
    let r = &wait_deploy(t, c, &[]);
    let n = r.range_number;
    let web = find(t, r, "-web");

    t.run("machines match the config", |t| {
        let got = guest(t, c, r, "-web", "systemctl is-active nginx; nproc");
        if got != "active\n1" {
            t.error(format!("web: {got:?}"));
        }
        let Some(router) = r.router() else {
            t.fatal("range has no router VM")
        };
        let out = c
            .host(
                in_minutes(1),
                &["qm", "config", &router.proxmox_id.to_string()],
            )
            .or_fatal(t, "qm config");
        must_contain(t, "router", &out, "cores: 1\n");
        must_contain(t, "router", &out, "memory: 1024\n");
        run_probes(
            t,
            c,
            r,
            &[
                Probe::new("-web", range_ip(n, 20, 2), 22, false),
                Probe::new("-web", "1.1.1.1", 443, true),
            ],
        );
    });

    t.run("a second plan changes nothing", |t| {
        let plan = Plan::of(t, c);
        if plan.count("create") != 0 || plan.count("delete") != 0 {
            t.fatal(format!("plan after deploy: {plan:?}"));
        }
    });

    t.run("ways to reach the machines", |t| {
        must_contain(t, "connect", &must(t, c, &["connect"]), &web.ip);
        must_contain(
            t,
            "etc-hosts",
            &must(t, c, &["range", "etc-hosts"]),
            &web.ip,
        );
        must_contain(
            t,
            "inventory",
            &must(t, c, &["range", "inventory"]),
            &web.name,
        );
        must_contain(
            t,
            "console link",
            &must(t, c, &["vm", "console", "web"]),
            &web.proxmox_id.to_string(),
        );
        must_contain(
            t,
            "WireGuard config",
            &must(t, c, &["users", "wireguard"]),
            "[Peer]",
        );
    });

    let running = |t: &T, name: &str| {
        get_range(t, c, &[])
            .find_vm(name)
            .is_some_and(|vm| vm.powered_on)
    };
    t.run("power", |t| {
        must(t, c, &["power", "shutdown", "-n", "web"]);
        eventually(t, "web is off", 3, || !running(t, "-web"));
        if !running(t, "-db") {
            t.error("shutting down web also stopped db");
        }
        must(t, c, &["power", "on", "-n", "web"]);
        eventually(t, "web is on", 3, || running(t, "-web"));
        wait_guest(t, c, r, "-web");
        const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";
        let before = guest(t, c, r, "-web", &format!("cat {BOOT_ID}"));
        must(t, c, &["power", "restart", "-n", "web"]);
        eventually(t, "web restarted", 4, || {
            let res = c.guest_exec(in_minutes(1), web.proxmox_id, 10, &["cat", BOOT_ID]);
            res.is_ok_and(|res| !res.out_data.is_empty() && res.out_data.trim() != before)
        });
        must(t, c, &["power", "off", "-n", "web"]);
        eventually(t, "web is off", 1, || !running(t, "-web"));
        must(t, c, &["power", "on", "-n", "web"]);
        wait_guest(t, c, r, "-web");
    });

    t.run("snapshot and revert", |t| {
        guest(t, c, r, "-web", "echo before > /root/state; sync");
        must(t, c, &["snapshots", "create", "clean", "-n", "web"]);
        guest(t, c, r, "-web", "echo after > /root/state; sync");
        must(t, c, &["snapshots", "revert", "clean", "-n", "web"]);
        wait_guest(t, c, r, "-web");
        let got = guest(t, c, r, "-web", "cat /root/state");
        if got != "before" {
            t.error(format!("after the revert the file says {got:?}"));
        }
        must(t, c, &["snapshots", "rm", "clean", "-n", "web"]);
    });

    t.run("change the range and deploy again", |t| {
        must(
            t,
            c,
            &["range", "config", "traffic", "--between-networks", "allow"],
        );
        must(t, c, &["range", "deploy"]);
        let r = wait_deploy(t, c, &[]);
        run_probes(
            t,
            c,
            &r,
            &[Probe::new("-web", &find(t, &r, "-db").ip, 22, true)],
        );
    });

    t.run("delete one VM", |t| {
        must(t, c, &["range", "config", "rm-vm", "db"]);
        must(t, c, &["vm", "destroy", "db", "--no-prompt"]);
        eventually(t, "db is gone", 3, || {
            get_range(t, c, &[]).find_vm("-db").is_none()
        });
        if !running(t, "-web") {
            t.error("web is no longer running");
        }
    });

    t.run("delete all VMs", |t| {
        must(t, c, &["range", "rm", "--no-prompt"]);
        eventually(t, "no VMs left", 5, || {
            get_range(t, c, &[]).number_of_vms == 0
        });
        let out = c
            .host(in_minutes(1), &["qm", "list"])
            .or_fatal(t, "qm list");
        if out.contains(&format!("{}-", r.range_id)) {
            t.error(format!("Proxmox still has VMs of {}:\n{out}", r.range_id));
        }
    });
}

/// Waits until a Linux VM answers through the guest agent.
fn wait_guest(t: &T, c: &Config, r: &Range, vm_suffix: &str) {
    let vm = find(t, r, vm_suffix);
    eventually(t, &format!("{} answers", vm.name), 5, || {
        c.guest_exec(in_minutes(1), vm.proxmox_id, 10, &["true"])
            .is_ok_and(|res| res.exit_code == 0)
    });
}
