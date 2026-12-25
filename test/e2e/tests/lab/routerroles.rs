use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{in_minutes, repo_path};

/// Phase 2: roles + role_vars run on the router and on a VM, with no license.
pub fn router_roles(t: &T) {
    let c = &test_user(t, &suite(t, "routerroles"), "E2EROLES");
    let role = repo_path("test/fixtures/roles/lanista_test_marker");
    c.cli(
        in_minutes(10),
        &["ansible", "role", "add", "-d", &role, "--force"],
    )
    .or_fatal(t, "role add");
    let r = &deploy_fixture(t, c, "router-roles.yml");

    let marker = router_shell(t, c, r, "cat /etc/lanista-test-marker").out_data;
    must_contain(t, "router marker", &marker, "router-roles-ok");

    let vm = find(t, r, "-e2e-a");
    let out = c
        .guest_exec(
            in_minutes(5),
            vm.proxmox_id,
            60,
            &["cat", "/etc/lanista-test-marker"],
        )
        .or_fatal(t, &vm.name);
    if out.out_data.trim() != "vm-roles-ok" {
        t.fatal(format!("VM marker = {:?}", out.out_data));
    }
}
