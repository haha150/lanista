//! What all suites use.

use lanista_e2e::runner::T;
use lanista_e2e::{
    Config, GuestExecResult, Probe, Range, Vm, in_minutes, matrix_report, repo_path, truncate,
};
use serde_json::Value;
use std::fmt::Display;
use std::thread;
use std::time::{Duration, Instant};

/// Ends the test when something that has to work did not.
pub trait OrFatal<V> {
    fn or_fatal(self, t: &T, what: &str) -> V;
}

impl<V, E: Display> OrFatal<V> for Result<V, E> {
    #[track_caller]
    fn or_fatal(self, t: &T, what: &str) -> V {
        match self {
            Ok(value) => value,
            Err(e) => t.fatal(format!("{what}: {e}")),
        }
    }
}

/// Returns the harness config, and skips the test when no server is configured or the feature is not selected.
pub fn suite(t: &T, feature: &str) -> Config {
    let c = Config::from_env();
    if c.api_key.is_empty() {
        t.skip("LANISTA_API_KEY not set: lab tests need a Lanista server (see test/README.md)");
    }
    if !feature.is_empty() && !c.wants(feature) {
        t.skip(format!(
            "feature {feature:?} not selected by LANISTA_FEATURE"
        ));
    }
    c
}

/// The path of a test/fixtures/ranges file.
pub fn fixture(name: &str) -> String {
    repo_path(&format!("test/fixtures/ranges/{name}"))
}

/// Writes a file that is removed at the end of the test, and returns its path.
pub fn temp_file(t: &T, name: &str, content: &str) -> String {
    let path = t.temp_dir().join(name);
    std::fs::write(&path, content).or_fatal(t, "write");
    path.display().to_string()
}

#[track_caller]
pub fn get_range(t: &T, c: &Config, extra: &[&str]) -> Range {
    c.cli_json(in_minutes(2), &[&["range", "list"], extra].concat())
        .or_fatal(t, "range list")
}

/// Sets the range config to a fixture, deploys it and waits for the end.
#[track_caller]
pub fn deploy_fixture(t: &T, c: &Config, name: &str) -> Range {
    deploy_config_file(t, c, &fixture(name), &[])
}

/// Sets the range config from a file, deploys it and waits for the end; deploy_args go to `range deploy`.
#[track_caller]
pub fn deploy_config_file(t: &T, c: &Config, path: &str, deploy_args: &[&str]) -> Range {
    let until = in_minutes(180);
    c.cli(until, &["range", "config", "set", "-f", path])
        .or_fatal(t, "config set");
    c.cli(until, &[&["range", "deploy"], deploy_args].concat())
        .or_fatal(t, "deploy");
    wait_deploy(t, c, &[])
}

/// Waits until the deploy is over and requires SUCCESS.
#[track_caller]
pub fn wait_deploy(t: &T, c: &Config, extra: &[&str]) -> Range {
    let until = in_minutes(180);
    thread::sleep(Duration::from_secs(10));
    loop {
        let r = get_range(t, c, extra);
        match r.range_state.as_str() {
            "SUCCESS" => return r,
            "DEPLOYING" | "WAITING" => {}
            state => {
                let errors = c
                    .cli(in_minutes(1), &[&["range", "errors"], extra].concat())
                    .unwrap_or_else(|e| e.stdout);
                t.fatal(format!("deploy finished in state {state}\n{errors}"));
            }
        }
        if Instant::now() > until {
            t.fatal(format!("deploy still {} after 3h", r.range_state));
        }
        thread::sleep(Duration::from_secs(30));
    }
}

/// Tries all connections at once from inside the VMs, and fails when one goes another way than expected.
#[track_caller]
pub fn run_probes(t: &T, c: &Config, r: &Range, probes: &[Probe]) {
    let until = in_minutes(20);
    let run = |probe: &Probe| {
        let vm = r
            .find_vm(probe.from)
            .ok_or(format!("no VM with name suffix {}", probe.from))?;
        let argv = probe.command();
        let out = c.guest_exec(
            until,
            vm.proxmox_id,
            15,
            &argv.each_ref().map(String::as_str),
        )?;
        Ok(out.exit_code == 0)
    };
    let results: Vec<_> = thread::scope(|scope| {
        let running: Vec<_> = probes
            .iter()
            .map(|probe| (probe, scope.spawn(move || run(probe))))
            .collect();
        running
            .into_iter()
            .map(|(probe, thread)| (probe, thread.join().unwrap()))
            .collect()
    });
    let report = matrix_report(&results);
    if !report.is_empty() {
        t.fatal(report);
    }
}

/// Whether vm can open TCP 443 to a well-known public address.
#[track_caller]
pub fn internet_reachable(t: &T, c: &Config, vm: &Vm) -> bool {
    let probe = Probe::new("", "1.1.1.1", 443, true).command();
    let out = c.guest_exec(
        in_minutes(2),
        vm.proxmox_id,
        15,
        &probe.each_ref().map(String::as_str),
    );
    out.or_fatal(t, &format!("guest exec on {}", vm.name))
        .exit_code
        == 0
}

/// Runs a shell command on the range router.
#[track_caller]
pub fn router_shell(t: &T, c: &Config, r: &Range, script: &str) -> GuestExecResult {
    let Some(router) = r.router() else {
        t.fatal("range has no router VM")
    };
    c.guest_exec(
        in_minutes(5),
        router.proxmox_id,
        60,
        &["bash", "-c", script],
    )
    .or_fatal(t, "router exec")
}

#[track_caller]
pub fn must_contain(t: &T, what: &str, text: &str, part: &str) {
    if !text.contains(part) {
        t.fatal(format!(
            "{what}: expected to find {part:?} in:\n{}",
            truncate(text, 4000)
        ));
    }
}

/// Creates a Lanista user with an own range, and returns the config that acts as that user. The user, the range and its
/// VMs are removed at the end of the test (LANISTA_KEEP=1 keeps them), so suites do not touch each other's ranges and can
/// run in parallel. admin must have the key of an admin.
#[track_caller]
pub fn test_user(t: &T, admin: &Config, id: &str) -> Config {
    test_user_for(t, t, admin, id)
}

/// Adds the user in the subtest t, and removes it when parent ends.
#[track_caller]
pub fn test_user_for(t: &T, parent: &T, admin: &Config, id: &str) -> Config {
    let remove = |admin: &Config, id: &str| {
        admin.cli(
            in_minutes(30),
            &["users", "rm", "-i", id, "--delete-range", "--no-prompt"],
        )
    };
    let user = |key: &str| Config {
        api_key: key.trim().into(),
        ..admin.clone()
    };
    if admin.reuse
        && let Ok(key) = admin.cli(
            in_minutes(1),
            &["users", "apikey", "-u", id, "--no-prompt", "--value"],
        )
    {
        t.log(format!("LANISTA_REUSE=1: going on with the range of {id}"));
        return user(&key);
    }
    let _ = remove(admin, id); // left over from a test that was stopped
    let (name, email, password) = (
        format!("Test {id}"),
        format!("{}@example.com", id.to_lowercase()),
        format!("Test-pass-{id}"),
    );
    let args = [
        "users", "add", "-i", id, "-n", &name, "-e", &email, "-p", &password,
    ];
    let added: Value = admin
        .cli_json(in_minutes(5), &args)
        .or_fatal(t, "users add");
    let key = added["apiKey"].as_str().unwrap_or_default();
    if key.is_empty() {
        t.fatal(format!("users add {id} returned no API key"));
    }
    let (admin, id) = (admin.clone(), id.to_string());
    let added = user(key);
    parent.cleanup(move |parent| {
        if admin.keep {
            parent.log(format!("LANISTA_KEEP=1: leaving user {id} in place"));
        } else if let Err(e) = remove(&admin, &id)
            && !e.to_string().contains("not found")
        // the test may have removed it
        {
            parent.error(format!("cleanup: users rm {id}: {e}"));
        }
    });
    added
}

/// Runs a CLI command that has to succeed and returns everything it printed (messages go to stderr).
#[track_caller]
pub fn must(t: &T, c: &Config, args: &[&str]) -> String {
    match c.cli_output(in_minutes(30), args) {
        Ok(out) => out.stdout + &out.stderr,
        Err(e) => t.fatal(e.to_string()),
    }
}

/// Runs a CLI command that the server has to refuse and returns everything it printed.
#[track_caller]
pub fn must_fail(t: &T, c: &Config, args: &[&str]) -> String {
    match c.cli(in_minutes(5), args) {
        Ok(out) => t.fatal(format!(
            "lanista {} succeeded, it must be refused:\n{out}",
            args.join(" ")
        )),
        Err(e) => e.to_string(),
    }
}

/// Finds a VM by the end of its name.
#[track_caller]
pub fn find<'a>(t: &T, r: &'a Range, suffix: &str) -> &'a Vm {
    r.find_vm(suffix)
        .unwrap_or_else(|| t.fatal(format!("no VM with name suffix {suffix}")))
}

/// Runs a shell command as root in a Linux VM; the command has to succeed.
#[track_caller]
pub fn guest(t: &T, c: &Config, r: &Range, vm_suffix: &str, script: &str) -> String {
    guest_run(t, c, r, vm_suffix, &["bash", "-c", script])
}

/// Runs a PowerShell command as SYSTEM in a Windows VM; the command has to succeed.
#[track_caller]
pub fn powershell(t: &T, c: &Config, r: &Range, vm_suffix: &str, script: &str) -> String {
    guest_run(
        t,
        c,
        r,
        vm_suffix,
        &[
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ],
    )
}

#[track_caller]
fn guest_run(t: &T, c: &Config, r: &Range, vm_suffix: &str, argv: &[&str]) -> String {
    let vm = find(t, r, vm_suffix);
    let res = c
        .guest_exec(in_minutes(10), vm.proxmox_id, 120, argv)
        .or_fatal(t, &vm.name);
    if res.exit_code != 0 {
        t.fatal(format!(
            "{}: {argv:?} exited {}\n{}{}",
            vm.name, res.exit_code, res.out_data, res.err_data
        ));
    }
    res.out_data.trim().into()
}

/// Waits until ok returns true.
#[track_caller]
pub fn eventually(t: &T, what: &str, minutes: u64, ok: impl Fn() -> bool) {
    let until = in_minutes(minutes);
    while !ok() {
        if Instant::now() > until {
            t.fatal(format!("{what}: not true after {minutes} minutes"));
        }
        thread::sleep(Duration::from_secs(5));
    }
}

/// Turns testing mode on, and off again at the end of the subtest.
#[track_caller]
pub fn start_testing(t: &T, c: &Config, extra: &[&'static str]) {
    let until = in_minutes(30);
    let (c2, stop) = (c.clone(), [&["testing", "stop"], extra].concat());
    c.cli(until, &[&["testing", "start"], extra].concat())
        .or_fatal(t, "testing start");
    t.cleanup(move |t| {
        if let Err(e) = c2.cli(until, &stop) {
            t.error(format!("testing stop: {e}"));
        }
    });
}
