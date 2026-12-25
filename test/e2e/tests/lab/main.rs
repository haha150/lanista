//! The suites for a real server; see test/README.md for how to run them and how to write one.

mod addresses;
mod antisandbox;
mod api_access;
mod autoshutdown;
mod baseline;
mod blueprints;
mod certauth;
mod common;
mod golden;
mod links;
mod provisioning;
mod routerroles;
mod tailnet;
mod tailscale;
mod templates;
mod vms;
mod wireguard;

use lanista_e2e::runner::{self, Suite};
use std::process::ExitCode;

const SUITES: &[Suite] = &[
    ("TestAPIAccess", api_access::access),
    ("TestAPIAdminPort", api_access::admin_port),
    ("TestAPIQuotas", api_access::quotas),
    ("TestAPIExercises", api_access::exercises),
    ("TestAPIBlueprints", api_access::blueprints),
    (
        "TestAPIFailuresExitNonZero",
        api_access::failures_exit_non_zero,
    ),
    ("TestE2EAddresses", addresses::addresses),
    ("TestE2EAntiSandbox", antisandbox::antisandbox),
    ("TestE2EAutoShutdown", autoshutdown::auto_shutdown),
    ("TestAPISmoke", baseline::smoke),
    (
        "TestAPIRejectsInvalidConfig",
        baseline::rejects_invalid_config,
    ),
    ("TestE2EBaseline", baseline::baseline),
    ("TestBlueprintTelemetry", blueprints::telemetry),
    ("TestBlueprintGOAD", blueprints::goad),
    ("TestE2ECertAuthLinux", certauth::linux),
    ("TestE2ECertAuthWindows", certauth::windows),
    ("TestE2EGolden", golden::golden),
    ("TestE2EGoldenDomain", golden::golden_domain),
    ("TestE2ERangeLinks", links::range_links),
    ("TestE2EProvisioning", provisioning::provisioning),
    ("TestE2ERouterRoles", routerroles::router_roles),
    ("TestE2ETailnet", tailnet::tailnet),
    ("TestE2ETailscale", tailscale::tailscale),
    ("TestTemplatesNonEval", templates::non_eval),
    ("TestTemplatesADNonEval", templates::ad_non_eval),
    ("TestE2EVMs", vms::vms),
    ("TestE2EWireGuard", wireguard::wireguard),
];

fn main() -> ExitCode {
    runner::main(SUITES)
}
