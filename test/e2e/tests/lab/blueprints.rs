//! These suites deploy the large blueprints. They need the templates that each comment names, and time.

use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, Probe, range_ip, repo_path};

const DOMAIN: &str = "(Get-CimInstance Win32_ComputerSystem).Domain";

/// The lanista-telemetry blueprint of this repository. Every machine reports to Wazuh, Sysmon events arrive there, and
/// the attacker's network cannot reach the Wazuh server. About 26 GB of RAM.
/// Templates: debian-12-x64-server, win2022-server-x64-standard, win11-25h2-x64-pro, kali-x64-desktop.
pub fn telemetry(t: &T) {
    let c = &test_user(t, &suite(t, "telemetry"), "E2ETEL");
    must(
        t,
        c,
        &[
            "source",
            "add",
            "-d",
            &repo_path("source"),
            "--id",
            "e2e-source",
            "--all",
        ],
    );
    must(
        t,
        c,
        &[
            "blueprint",
            "apply",
            &find_blueprint(t, c, "lanista-telemetry"),
        ],
    );
    must(t, c, &["range", "deploy"]);
    let r = &wait_deploy(t, c, &[]);
    let n = r.range_number;

    t.run("agents are connected", |t| {
        eventually(t, "DC01 and WS01 are active in Wazuh", 5, || {
            let out = guest(t, c, r, "-wazuh", "/var/ossec/bin/agent_control -lc");
            out.contains("DC01") && out.contains("WS01")
        });
    });
    t.run("Sysmon runs and its events reach Wazuh", |t| {
        for vm in ["-DC01", "-WS01"] {
            must_contain(
                t,
                vm,
                &powershell(t, c, r, vm, "(Get-Service Sysmon*).Status"),
                "Running",
            );
        }
        powershell(
            t,
            c,
            r,
            "-WS01",
            "whoami /all; net user lanista-e2e Passw0rd-e2e! /add; net user lanista-e2e /delete",
        );
        eventually(t, "an alert about WS01", 5, || {
            guest(
                t,
                c,
                r,
                "-wazuh",
                "grep -c 'lanista-e2e' /var/ossec/logs/alerts/alerts.json || true",
            ) != "0"
        });
    });
    t.run("domain", |t| {
        must_contain(
            t,
            "WS01",
            &powershell(t, c, r, "-WS01", DOMAIN),
            "telemetry.lab",
        );
    });
    t.run("network", |t| {
        run_probes(
            t,
            c,
            r,
            &[
                Probe::new("-kali", range_ip(n, 10, 11), 445, true),
                Probe::new("-kali", range_ip(n, 20, 10), 443, false),
                Probe::new("-kali", range_ip(n, 20, 10), 1514, false),
            ],
        );
    });
}

/// Game of Active Directory from the community source: three domains on five Windows servers and a Kali.
/// About 46 GB of RAM and several hours.
/// Templates: debian-13-x64-server, win2022-server-x64-standard, kali-x64-desktop.
pub fn goad(t: &T) {
    let c = &test_user(t, &suite(t, "goad"), "E2EGOAD");
    must(
        t,
        c,
        &["source", "add", "community", "--blueprints", "goad"],
    );
    must(t, c, &["blueprint", "apply", &find_blueprint(t, c, "goad")]);
    must(t, c, &["range", "deploy"]);
    let r = &wait_deploy(t, c, &[]);
    let n = r.range_number;

    t.run("domains", |t| {
        for (vm, domain) in [
            ("-DC01", "sevenkingdoms.local"),
            ("-DC02", "north.sevenkingdoms.local"),
            ("-DC03", "essos.local"),
            ("-SRV02", "north.sevenkingdoms.local"),
            ("-SRV03", "essos.local"),
        ] {
            let got = powershell(t, c, r, vm, DOMAIN);
            if got != domain {
                t.error(format!("{vm} is in {got:?}, want {domain:?}"));
            }
        }
    });
    t.run("forest trust", |t| {
        must_contain(
            t,
            "trusts of sevenkingdoms",
            &powershell(t, c, r, "-DC01", "(Get-ADTrust -Filter *).Name"),
            "essos.local",
        );
    });
    t.run("users", |t| {
        for (vm, user) in [
            ("-DC01", "cersei.lannister"),
            ("-DC02", "jon.snow"),
            ("-DC03", "daenerys.targaryen"),
        ] {
            must_contain(
                t,
                vm,
                &powershell(t, c, r, vm, &format!("(Get-ADUser {user}).Enabled")),
                "True",
            );
        }
    });
    t.run("attackable from Kali", |t| {
        #[rustfmt::skip]
        let open = [
            (10, 389), (11, 389), (13, 389), (12, 1433), (14, 1433), (14, 80), (10, 445), (11, 445), (12, 445), (13, 445), (14, 445),
        ];
        run_probes(t, c, r, &open.map(|(octet, port)| Probe::new("-kali", range_ip(n, 10, octet), port, true)));
        // GOAD's first foothold: hodor uses their name as password
        let shares = format!(
            "command -v smbclient >/dev/null || {{ apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y smbclient; }} >/dev/null 2>&1; \
             smbclient -L //{} -U 'north.sevenkingdoms.local/hodor%hodor'",
            range_ip(n, 10, 11)
        );
        must_contain(t, "SMB as hodor", &guest(t, c, r, "-kali", &shares), "SYSVOL");
    });
}

/// The ID of the installed blueprint whose ID ends with name.
fn find_blueprint(t: &T, c: &Config, name: &str) -> String {
    let list = must(t, c, &["blueprint", "list"]);
    let mut words = list.split([' ', '|', '\t', '\n']);
    match words.find(|word| *word == name || word.ends_with(&format!("/{name}"))) {
        Some(id) => id.into(),
        None => t.fatal(format!("blueprint {name} is not installed")),
    }
}
