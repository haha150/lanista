use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Probe, in_minutes, range_ip};

/// Makes a Windows VM look like a PC, and goes back. In between it has no guest agent, but keeps its address, and a
/// deploy leaves it alone. Template: win11-25h2-x64-pro.
pub fn antisandbox(t: &T) {
    let admin = &suite(t, "antisandbox");
    let c = &test_user(t, admin, "E2EHIDE");
    let r = &deploy_fixture(t, c, "antisandbox.yml");
    let pc = find(t, r, "-e2e-pc").name.clone();
    let linux = find(t, r, "-e2e-a").name.clone();
    must_fail(t, c, &["antisandbox", "enable", "-n", &linux]);
    powershell(t, c, r, "-e2e-pc", "Set-Content C:\\kept.txt before");

    let args = [
        "antisandbox",
        "enable",
        "-n",
        &pc,
        "--drop-files",
        "--browser-data",
    ];
    must(t, c, &args);
    let status = must(t, c, &["antisandbox", "status", "--follow"]);
    if !status.contains("Dell OptiPlex 7010") {
        t.fatal(format!("{pc} does not look like a PC:\n{status}"));
    }
    // Only a custom QEMU could hide the rest
    for line in [
        "hypervisor",
        "service",
        "program",
        "A disk",
        "PC is called",
        "The folder",
        "Did not work",
    ] {
        if status.contains(line) {
            t.error(format!("still visible ({line}):\n{status}"));
        }
    }
    // It has just been turned on
    let rdp = Probe::new("-e2e-a", range_ip(r.range_number, 10, 21), 3389, true).command();
    let rdp = rdp.each_ref().map(String::as_str);
    let from = find(t, r, "-e2e-a").proxmox_id;
    eventually(t, "remote desktop answers at the old address", 5, || {
        c.guest_exec(in_minutes(1), from, 15, &rdp)
            .is_ok_and(|out| out.exit_code == 0)
    });
    must(t, c, &["range", "deploy"]);
    wait_deploy(t, c, &[]);
    let log = must(t, c, &["range", "logs"]);
    if !log.contains(&format!("Left alone because of anti-sandbox: {pc}")) {
        t.error("the deploy does not say that it left the VM alone");
    }
    if !must(t, c, &["antisandbox", "status"]).contains("Dell OptiPlex 7010") {
        t.error("the deploy changed the VM");
    }

    must(t, c, &["antisandbox", "disable", "-n", &pc, "--no-prompt"]);
    let kept = powershell(
        t,
        c,
        r,
        "-e2e-pc",
        "Get-Content C:\\kept.txt; Test-Path C:\\lanista",
    );
    if !kept.contains("before") || !kept.contains("True") {
        t.error(format!("not the state from before: {kept}"));
    }
}
