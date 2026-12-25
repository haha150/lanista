use crate::common::*;
use lanista_e2e::in_minutes;
use lanista_e2e::runner::T;
use std::time::Instant;

/// A range nobody uses is switched off after its timeout, and not before, and never while somebody is connected to one of
/// its VMs. The state is read with qm on the host, because every `lanista` call counts as activity.
pub fn auto_shutdown(t: &T) {
    let c = &test_user(t, &suite(t, "autoshutdown"), "E2EAUTO");
    must_fail(t, c, &["range", "auto-shutdown", "set", "--timeout", "5s"]); // the minimum is a minute
    let r = deploy_fixture(t, c, "vm-single-linux.yml");
    let vm = find(t, &r, "-e2e-a");
    must(t, c, &["range", "auto-shutdown", "set", "--timeout", "3m"]);
    let running = || {
        let out = c
            .host(in_minutes(1), &["qm", "status", &vm.proxmox_id.to_string()])
            .or_fatal(t, "qm status");
        out.contains("running")
    };
    // Somebody logs in with SSH and stays longer than the timeout
    let start = Instant::now();
    let target = format!("debian@{}", vm.ip);
    #[rustfmt::skip]
    let ssh = ["sshpass", "-p", "debian", "ssh", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", &target, "sleep", "300"];
    c.host(in_minutes(6), &ssh)
        .or_fatal(t, "the connection broke");
    if !running() {
        t.fatal("the VM was switched off while somebody was connected to it");
    }
    t.log(format!(
        "still on after {}s with a connection",
        start.elapsed().as_secs()
    ));
    let start = Instant::now();
    eventually(t, "the VM is switched off", 6, || !running());
    t.log(format!("switched off after {}s", start.elapsed().as_secs()));

    must(t, c, &["range", "auto-shutdown", "set", "--timeout", "0"]);
    must_contain(
        t,
        "setting",
        &must(t, c, &["range", "auto-shutdown", "get"]),
        "disabled",
    );
}
