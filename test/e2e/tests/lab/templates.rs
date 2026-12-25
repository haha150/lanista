use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{
    Config, NON_EVAL_TEMPLATES, WINDOWS_EDITION_COMMAND, check_windows_edition, comma_list,
    in_minutes, truncate,
};
use serde_json::Value;
use std::fmt::Write;
use std::thread;
use std::time::{Duration, Instant};

/// L6: deploy one VM from every built non-evaluation template and check, inside the guest, that the installed edition is
/// the promised one and not an evaluation. With LANISTA_TEMPLATE the templates are built first.
pub fn non_eval(t: &T) {
    let admin = &suite(t, "templates");
    let want = std::env::var("LANISTA_TEMPLATE").unwrap_or_default();
    if !want.is_empty() {
        build_templates(t, admin, &want);
    }
    let c = &test_user(t, admin, "E2ETPL");
    let on_server = built_templates(t, c);
    let built: Vec<&str> = NON_EVAL_TEMPLATES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| on_server.iter().any(|b| b == name))
        .collect();
    if built.is_empty() {
        t.skip("no non-evaluation templates are built on this server");
    }
    t.log(format!("verifying {}", built.join(", ")));

    let mut config = String::from("lanista:\n");
    for (i, name) in built.iter().enumerate() {
        let _ = write!(
            config,
            r#"  - vm_name: "{{{{ range_id }}}}-tpl-{i}"
    hostname: "{{{{ range_id }}}}-T{i}"
    template: {name}
    vlan: 10
    ip_last_octet: {}
    ram_gb: 4
    cpus: 2
    windows:
      sysprep: false
"#,
            20 + i
        );
    }
    let r = &deploy_config_file(t, c, &temp_file(t, "templates-nonEval.yml", &config), &[]);

    for (i, name) in built.iter().enumerate() {
        let suffix = &format!("-tpl-{i}");
        let Some(vm) = r.find_vm(suffix) else {
            t.error(format!("{name}: VM not found in range"));
            continue;
        };
        let res = match c.guest_exec(in_minutes(5), vm.proxmox_id, 120, &WINDOWS_EDITION_COMMAND) {
            Ok(res) => res,
            Err(e) => {
                t.error(format!("{name}: guest exec: {e}"));
                continue;
            }
        };
        match check_windows_edition(name, &res.out_data) {
            Ok(()) => t.log(format!("ok {name}: EditionID {}", res.out_data.trim())),
            Err(e) => t.error(e),
        }
        let wrong = powershell(t, c, r, suffix, WINDOWS_TEMPLATE_CHECKS);
        if !wrong.is_empty() {
            t.error(format!("{name}: {wrong}"));
        }
    }
}

/// Prints one line for everything that is wrong with a VM made from a Windows template.
const WINDOWS_TEMPLATE_CHECKS: &str = r#"
$license = Get-CimInstance SoftwareLicensingProduct -Filter "ApplicationID='55c92734-d682-4d71-983e-d6ec3f16059f' AND PartialProductKey IS NOT NULL"
if ($license.Description -match 'EVAL') { "licence channel is an evaluation: $($license.Description)" }
if ((Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server').fDenyTSConnections -ne 0) { 'remote desktop is off' }
if ((Get-Service WinRM).Status -ne 'Running') { 'WinRM does not run' }
if (-not (Get-LocalUser localuser -ErrorAction SilentlyContinue).Enabled) { 'the account localuser is missing' }
if (Test-Path C:\hiberfil.sys) { 'hibernation is on' }
$bad = Get-PnpDevice -PresentOnly | Where-Object Status -eq 'Error'
if ($bad) { "devices without a driver: $($bad.FriendlyName -join ', ')" }
$free = [math]::Round((Get-PSDrive C).Free / 1GB)
if ($free -lt 20) { "only $free GB free on C:" }"#;

/// L6: a domain built from non-evaluation media. The DC promotes, the Pro workstation joins, and both report their
/// non-eval editions.
pub fn ad_non_eval(t: &T) {
    let c = &test_user(t, &suite(t, "templates-ad"), "E2EAD");
    let r = &deploy_fixture(t, c, "ad-noneval.yml");
    for (suffix, template) in [
        ("-ad-dc-2022-std", "win2022-server-x64-standard-template"),
        ("-ad-win11-pro", "win11-25h2-x64-pro-template"),
    ] {
        let vm = find(t, r, suffix);
        let res = c
            .guest_exec(in_minutes(5), vm.proxmox_id, 120, &WINDOWS_EDITION_COMMAND)
            .or_fatal(t, suffix);
        if let Err(e) = check_windows_edition(template, &res.out_data) {
            t.error(e);
        }
    }
    let domain = powershell(
        t,
        c,
        r,
        "-ad-win11-pro",
        "(Get-CimInstance Win32_ComputerSystem).Domain",
    );
    must_contain(
        t,
        "workstation domain",
        &domain.to_lowercase(),
        "lanista.lab",
    );
}

/// The names of the templates that are built.
#[track_caller]
fn built_templates(t: &T, c: &Config) -> Vec<String> {
    let all: Vec<Value> = c
        .cli_json(in_minutes(5), &["templates", "list"])
        .or_fatal(t, "templates list");
    all.iter()
        .filter(|template| template["built"] == true)
        .filter_map(|template| Some(template["name"].as_str()?.into()))
        .collect()
}

/// Builds the named templates (comma-separated, or "all" for every non-eval template), passing LANISTA_TEMPLATE_VARS
/// (comma-separated KEY=VALUE) as --var, and waits until they are built.
fn build_templates(t: &T, c: &Config, want: &str) {
    let names: Vec<String> = if want == "all" {
        NON_EVAL_TEMPLATES
            .iter()
            .map(|(name, _)| name.to_string())
            .collect()
    } else {
        comma_list(want)
            .iter()
            .map(|name| format!("{}-template", name.trim_end_matches("-template")))
            .collect()
    };
    let (list, vars) = (
        names.join(","),
        comma_list(&std::env::var("LANISTA_TEMPLATE_VARS").unwrap_or_default()),
    );
    let mut args = vec!["templates", "build", "-n", &list];
    vars.iter().for_each(|var| args.extend(["--var", var]));
    c.cli(in_minutes(5), &args).or_fatal(t, "templates build");
    let until = in_minutes(600);
    loop {
        thread::sleep(Duration::from_mins(1));
        let running: Value = c
            .cli_json(in_minutes(5), &["templates", "status"])
            .unwrap_or_default();
        if running.as_array().is_none_or(Vec::is_empty) {
            break;
        }
        if Instant::now() > until {
            t.fatal("templates still building after 10h");
        }
    }
    let built = built_templates(t, c);
    let missing: Vec<&String> = names.iter().filter(|name| !built.contains(name)).collect();
    if !missing.is_empty() {
        let logs = c
            .cli(in_minutes(5), &["templates", "logs", "--tail", "200"])
            .unwrap_or_else(|e| e.stdout);
        t.fatal(format!(
            "{missing:?} did not build:\n{}",
            truncate(&logs, 4000)
        ));
    }
}
