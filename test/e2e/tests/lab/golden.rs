use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, Probe, Range, in_minutes, range_ip};
use serde_json::Value;

/// Saves a deployed range, and deploys a copy for another user: the copy has the changes made by hand, its own addresses,
/// and does not depend on the first range.
pub fn golden(t: &T) {
    let admin = &suite(t, "golden");
    let (c, other) = (
        &test_user(t, admin, "E2EGOLD"),
        &test_user(t, admin, "E2ECOPY"),
    );
    let r = deploy_fixture(t, c, "baseline-small-linux.yml");
    guest(t, c, &r, "-e2e-a", "echo made-by-hand > /root/state; sync");
    must_fail(t, c, &["golden", "create", "e2e-golden"]); // the VMs are still on

    let copied = &deploy_golden_copy(t, admin, c, other, "e2e-golden");
    let state = guest(t, other, copied, "-e2e-a", "cat /root/state");
    if state != "made-by-hand" {
        t.error(format!("the copy lost the change: {state:?}"));
    }
    let n = copied.range_number;
    let (ip, want) = (&find(t, copied, "-e2e-a").ip, range_ip(n, 10, 10));
    if *ip != want {
        t.error(format!("the copy has address {ip}, want {want}"));
    }
    run_probes(
        t,
        other,
        copied,
        &[
            Probe::new("-e2e-a", range_ip(n, 20, 20), 22, true),
            Probe::new("-e2e-b", range_ip(n, 10, 10), 22, false),
            Probe::new("-e2e-a", "1.1.1.1", 443, true),
        ],
    );
}

/// The same with a Windows domain: in the copy, the workstation finds the domain controller at its new address and still
/// trusts it, and a user made by hand is there. About 16 GB of RAM, more than an hour.
/// Templates: win2022-server-x64-standard, win11-25h2-x64-pro.
pub fn golden_domain(t: &T) {
    let admin = &suite(t, "golden-domain");
    let (c, other) = (
        &test_user(t, admin, "E2EGOLDW"),
        &test_user(t, admin, "E2ECOPYW"),
    );
    let r = deploy_fixture(t, c, "ad-noneval.yml");
    powershell(t, c, &r, "-ad-dc-2022-std", "New-ADUser -Name made-by-hand");

    let copied = &deploy_golden_copy(t, admin, c, other, "e2e-domain");
    let dc = range_ip(copied.range_number, 10, 11);
    let user = powershell(
        t,
        other,
        copied,
        "-ad-dc-2022-std",
        "(Get-ADUser made-by-hand).Name",
    );
    must_contain(t, "users of the copy", &user, "made-by-hand");
    let resolve = "Clear-DnsClientCache; ((Resolve-DnsName lanista.lab -Type A -ErrorAction SilentlyContinue).IPAddress | Sort-Object -Unique) -join ','";
    eventually(t, "the domain's name leads to the new address", 10, || {
        powershell(t, other, copied, "-ad-win11-pro", resolve) == dc
    });
    let trust = powershell(
        t,
        other,
        copied,
        "-ad-win11-pro",
        "Test-ComputerSecureChannel",
    );
    must_contain(t, "trust between workstation and domain", &trust, "True");
}

/// Switches the range of c off, saves it as a golden range, and deploys it as the range of other.
fn deploy_golden_copy(
    t: &T,
    admin: &Config,
    c: &Config,
    other: &Config,
    name: &'static str,
) -> Range {
    must(t, c, &["power", "shutdown", "-n", "all"]);
    eventually(t, "all VMs are off", 10, || {
        get_range(t, c, &[]).vms.iter().all(|vm| !vm.powered_on)
    });
    must(t, c, &["golden", "create", name]);
    let (admin, c2, copy) = (admin.clone(), c.clone(), other.clone());
    t.cleanup(move |t| {
        // The golden range can go only after its copies, and the user of the copy is removed after this
        must(t, &copy, &["range", "rm", "--no-prompt"]);
        eventually(t, "copies are gone", 5, || {
            get_range(t, &copy, &[]).number_of_vms == 0
        });
        must(t, &admin, &["golden", "rm", name]);
        eventually(t, "the golden templates are gone", 5, || {
            c2.host(in_minutes(1), &["qm", "list"])
                .is_ok_and(|out| !out.contains(name))
        });
    });
    eventually(t, "the golden range is ready", 60, || {
        let all: Vec<Value> = c
            .cli_json(in_minutes(1), &["golden", "list"])
            .or_fatal(t, "golden list");
        let this = all.iter().find(|golden| golden["name"] == name);
        if let Some(golden) = this
            && golden["status"] == "error"
        {
            t.fatal(format!("golden create: {}", golden["error"]));
        }
        this.is_some_and(|golden| golden["status"] == "ready")
    });

    must(t, other, &["golden", "apply", name]);
    must(t, other, &["range", "deploy"]);
    wait_deploy(t, other, &[])
}
