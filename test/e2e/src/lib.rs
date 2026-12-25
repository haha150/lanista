//! The Lanista end-to-end test harness (PLAN.md §4.5).
//!
//! The suites in `tests/lab` (feature `e2e`) drive a real Lanista server through the `lanista` CLI and look inside range
//! VMs with `qm guest exec` on the Proxmox host. This library needs no server: `make test-unit` tests it.
//! The environment variables are in `test/README.md`.

pub mod runner;
pub mod wireguard;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use wait_timeout::ChildExt;

/// The harness configuration. A copy with another `api_key` acts as another user.
#[derive(Clone, Default)]
pub struct Config {
    pub cli: String,
    pub url: String,
    pub api_key: String,
    pub host_ssh: String,
    pub sudo: bool,
    pub keep: bool,
    pub reuse: bool,
    pub features: Vec<String>,
}

/// What a command printed.
#[derive(Debug, Default)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
}

/// A command that did not run or did not succeed. The message includes what it printed.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct CommandError {
    pub stdout: String,
    message: String,
}

/// The moment until which a command may run.
pub fn in_minutes(minutes: u64) -> Instant {
    Instant::now() + Duration::from_mins(minutes)
}

/// The path of a file in this repository.
pub fn repo_path(name: &str) -> String {
    format!("{}/../../{name}", env!("CARGO_MANIFEST_DIR"))
}

impl Config {
    pub fn from_env() -> Config {
        Config::from_vars(|name| std::env::var(name).unwrap_or_default())
    }

    fn from_vars(var: impl Fn(&str) -> String) -> Config {
        let mut cli = var("LANISTA_CLI");
        if cli.is_empty() {
            // the client that belongs to this source tree, else the installed one
            let built = repo_path("dist/lanista");
            cli = if PathBuf::from(&built).exists() {
                built
            } else {
                "lanista".into()
            };
        }
        Config {
            cli,
            url: var("LANISTA_URL"),
            api_key: var("LANISTA_API_KEY"),
            host_ssh: var("LANISTA_HOST_SSH"),
            sudo: var("LANISTA_SUDO") == "1",
            keep: var("LANISTA_KEEP") == "1",
            reuse: var("LANISTA_REUSE") == "1",
            features: comma_list(&var("LANISTA_FEATURE")),
        }
    }

    /// Whether a feature suite should run (all run when none are selected).
    pub fn wants(&self, feature: &str) -> bool {
        self.features.is_empty() || self.features.iter().any(|f| f == feature)
    }

    fn cli_args(&self, args: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = args.iter().map(ToString::to_string).collect();
        if !self.url.is_empty() {
            out.extend(["--url".into(), self.url.clone()]);
        }
        out
    }

    /// Runs the client and returns stdout.
    pub fn cli(&self, until: Instant, args: &[&str]) -> Result<String, CommandError> {
        self.cli_output(until, args).map(|out| out.stdout)
    }

    pub fn cli_output(&self, until: Instant, args: &[&str]) -> Result<Output, CommandError> {
        let mut command = Command::new(&self.cli);
        command.args(self.cli_args(args));
        if !self.api_key.is_empty() {
            command.env("LANISTA_API_KEY", &self.api_key);
        }
        let (out, result) = run(&mut command, until);
        match result {
            Ok(()) => Ok(out),
            Err(why) => Err(CommandError {
                message: format!(
                    "{} {}: {why}\nstdout: {}\nstderr: {}",
                    self.cli,
                    args.join(" "),
                    out.stdout,
                    out.stderr
                ),
                stdout: out.stdout,
            }),
        }
    }

    /// Runs the client with --json and decodes the result.
    pub fn cli_json<D: DeserializeOwned>(
        &self,
        until: Instant,
        args: &[&str],
    ) -> Result<D, String> {
        let out = self
            .cli(until, &[args, &["--json"]].concat())
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&out).map_err(|e| {
            format!(
                "decode {:?}: {e} (output: {})",
                args.join(" "),
                truncate(&out, 500)
            )
        })
    }

    /// The program and arguments that run a command on the Proxmox host.
    fn host_command(&self, argv: &[&str]) -> Vec<String> {
        let own = |args: &[&str]| args.iter().map(ToString::to_string).collect::<Vec<_>>();
        if !self.host_ssh.is_empty() {
            let quoted: Vec<String> = argv.iter().map(|a| shell_quote(a)).collect();
            let options = [
                "ssh",
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=accept-new",
            ];
            return own(&[&options[..], &[&self.host_ssh, &quoted.join(" ")]].concat());
        }
        if self.sudo {
            own(&[&["sudo"], argv].concat())
        } else {
            own(argv)
        }
    }

    /// Runs a command on the Proxmox host and returns stdout.
    pub fn host(&self, until: Instant, argv: &[&str]) -> Result<String, CommandError> {
        let full = self.host_command(argv);
        let (out, result) = run(Command::new(&full[0]).args(&full[1..]), until);
        match result {
            Ok(()) => Ok(out.stdout),
            Err(why) => Err(CommandError {
                stdout: out.stdout,
                message: format!("host {}: {why}\nstderr: {}", argv.join(" "), out.stderr),
            }),
        }
    }

    /// Runs argv inside a VM through the QEMU guest agent, and tries again when the agent does not answer.
    /// The command itself may take `seconds`. Its exit code is in the result, it is not an error.
    pub fn guest_exec(
        &self,
        until: Instant,
        vmid: i32,
        seconds: u32,
        argv: &[&str],
    ) -> Result<GuestExecResult, String> {
        let (vmid, seconds) = (vmid.to_string(), seconds.to_string());
        let args = [
            &["qm", "guest", "exec", &vmid, "--timeout", &seconds, "--"],
            argv,
        ]
        .concat();
        let mut last = String::new();
        for _ in 0..3 {
            match self.host(until, &args) {
                Ok(out) => return parse_guest_exec(&out),
                Err(e) if e.stdout.contains("exitcode") => return parse_guest_exec(&e.stdout),
                Err(e) => last = e.to_string(),
            }
            let left = until.saturating_duration_since(Instant::now());
            thread::sleep(left.min(Duration::from_secs(10)));
            if Instant::now() >= until {
                return Err(format!("out of time: {last}"));
            }
        }
        Err(last)
    }
}

/// Runs a command and kills it when its time is over.
fn run(command: &mut Command, until: Instant) -> (Output, Result<(), String>) {
    let mut child = match command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return (Output::default(), Err(e.to_string())),
    };
    let (stdout, stderr) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
    let result = match child.wait_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(Some(status)) if status.success() => Ok(()),
        Ok(Some(status)) => Err(status.to_string()),
        Ok(None) => {
            let _ = child.kill();
            let _ = child.wait();
            Err("killed, it took too long".into())
        }
        Err(e) => Err(e.to_string()),
    };
    let text = |reader: thread::JoinHandle<Vec<u8>>| {
        String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned()
    };
    (
        Output {
            stdout: text(stdout),
            stderr: text(stderr),
        },
        result,
    )
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut data = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut data);
        }
        data
    })
}

/// The parts of "a, b,,c" without spaces and empty ones.
pub fn comma_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(String::from)
        .collect()
}

/// Quotes s for a POSIX shell.
fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,@%+".contains(c))
    {
        return s.into();
    }
    format!("'{}'", s.replace('\'', r#"'"'"'"#))
}

/// The JSON printed by `qm guest exec`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct GuestExecResult {
    #[serde(rename = "exitcode")]
    pub exit_code: i32,
    #[serde(rename = "out-data")]
    pub out_data: String,
    #[serde(rename = "err-data")]
    pub err_data: String,
}

fn parse_guest_exec(out: &str) -> Result<GuestExecResult, String> {
    serde_json::from_str(out).map_err(|e| {
        format!(
            "parse guest exec output: {e} (output: {})",
            truncate(out, 300)
        )
    })
}

/// The parts of `lanista range list --json` that the tests use.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Range {
    pub range_state: String,
    pub range_number: i32,
    #[serde(rename = "rangeID")]
    pub range_id: String,
    pub testing_enabled: bool,
    #[serde(rename = "numberOfVMs")]
    pub number_of_vms: i32,
    #[serde(rename = "VMs", deserialize_with = "null_is_empty")]
    pub vms: Vec<Vm>,
}

fn null_is_empty<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Vm>, D::Error> {
    Ok(Option::deserialize(input)?.unwrap_or_default())
}

/// One VM of a range.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Vm {
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i32,
    pub name: String,
    pub powered_on: bool,
    pub ip: String,
    pub is_router: bool,
}

impl Range {
    /// The first VM whose name ends with suffix.
    pub fn find_vm(&self, suffix: &str) -> Option<&Vm> {
        self.vms.iter().find(|vm| vm.name.ends_with(suffix))
    }

    pub fn router(&self) -> Option<&Vm> {
        self.vms
            .iter()
            .find(|vm| vm.is_router || vm.name.contains("router"))
    }
}

/// The address of a VM in range number n.
pub fn range_ip(n: i32, vlan: u8, octet: u8) -> String {
    format!("10.{n}.{vlan}.{octet}")
}

/// The router's address on the shared host network.
pub fn router_wan_ip(n: i32) -> String {
    format!("192.0.2.{}", 100 + n)
}

/// One expected connection from a VM (by the end of its name) to a TCP port.
pub struct Probe {
    pub from: &'static str,
    pub to_ip: String,
    pub port: u16,
    pub expect: bool,
}

impl Probe {
    pub fn new(from: &'static str, to_ip: impl Into<String>, port: u16, expect: bool) -> Probe {
        Probe {
            from,
            to_ip: to_ip.into(),
            port,
            expect,
        }
    }

    /// A TCP connection test that exits 0 when the port is reachable.
    pub fn command(&self) -> [String; 5] {
        let connect = format!("</dev/tcp/{}/{}", self.to_ip, self.port);
        [
            "timeout".into(),
            "5".into(),
            "bash".into(),
            "-c".into(),
            connect,
        ]
    }
}

/// The probes that went another way than expected, as a table; empty when everything matched.
pub fn matrix_report(results: &[(&Probe, Result<bool, String>)]) -> String {
    let mut rows: Vec<String> = results
        .iter()
        .filter_map(|(probe, got)| {
            let got = match got {
                Ok(got) if *got == probe.expect => return None,
                Ok(got) => format!("got={got}"),
                Err(e) => format!("ERROR {e}"),
            };
            Some(format!(
                "{:<22} -> {:<15} :{:<5} expected={:<5} {got}",
                probe.from, probe.to_ip, probe.port, probe.expect
            ))
        })
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    rows.sort();
    format!("connectivity mismatches:\n  {}", rows.join("\n  "))
}

/// Shortens s to n bytes for log output.
pub fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.into()
    } else {
        format!("{}...", &s[..s.floor_char_boundary(n)])
    }
}

/// Every non-evaluation template with the Windows EditionID it must install
/// (HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\EditionID).
pub const NON_EVAL_TEMPLATES: [(&str, &str); 9] = [
    ("win10-22h2-x64-enterprise-full-template", "Enterprise"),
    ("win10-22h2-x64-pro-template", "Professional"),
    ("win11-25h2-x64-enterprise-full-template", "Enterprise"),
    ("win11-25h2-x64-pro-template", "Professional"),
    ("win2019-server-x64-standard-template", "ServerStandard"),
    ("win2022-server-x64-datacenter-template", "ServerDatacenter"),
    ("win2022-server-x64-standard-template", "ServerStandard"),
    ("win2025-server-x64-datacenter-template", "ServerDatacenter"),
    ("win2025-server-x64-standard-template", "ServerStandard"),
];

/// Prints the EditionID inside a Windows guest.
pub const WINDOWS_EDITION_COMMAND: [&str; 5] = [
    "powershell.exe",
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    r"(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').EditionID",
];

/// Checks a guest's EditionID against what its template promises: exactly that edition, and never an evaluation.
pub fn check_windows_edition(template: &str, edition_id: &str) -> Result<(), String> {
    let got = edition_id.trim();
    if got.to_lowercase().ends_with("eval") {
        return Err(format!(
            "{template} installed an evaluation edition ({got})"
        ));
    }
    let Some((_, want)) = NON_EVAL_TEMPLATES
        .iter()
        .find(|(name, _)| *name == template)
    else {
        return Err(format!("{template} is not a known non-evaluation template"));
    };
    if !got.eq_ignore_ascii_case(want) {
        return Err(format!(
            "{template} installed edition {got:?}, want {want:?}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_wants() {
        assert!(
            Config::default().wants("tailscale"),
            "no selection should run everything"
        );
        let c = Config {
            features: vec!["links".into(), "baseline".into()],
            ..Config::default()
        };
        assert!(c.wants("links") && !c.wants("tailscale"));
    }

    #[test]
    fn config_from_env() {
        let c = Config::from_vars(|name| {
            let value = match name {
                "LANISTA_FEATURE" => " tailscale, ,links ",
                "LANISTA_CLI" => "/x/lanista",
                "LANISTA_KEEP" => "1",
                "LANISTA_REUSE" => "0",
                _ => "",
            };
            value.into()
        });
        assert_eq!(
            (c.cli.as_str(), c.features),
            ("/x/lanista", vec!["tailscale".into(), "links".into()])
        );
        assert!(c.keep && !c.reuse && !c.sudo && c.api_key.is_empty());
    }

    #[test]
    fn cli_args_adds_url() {
        let c = Config {
            url: "https://h:8080".into(),
            ..Config::default()
        };
        assert_eq!(
            c.cli_args(&["range", "list"]).join(" "),
            "range list --url https://h:8080"
        );
    }

    #[test]
    fn host_command() {
        assert_eq!(
            Config::default().host_command(&["qm", "list"]),
            ["qm", "list"]
        );
        assert_eq!(
            Config {
                sudo: true,
                ..Config::default()
            }
            .host_command(&["qm", "list"]),
            ["sudo", "qm", "list"]
        );
        let ssh = Config {
            host_ssh: "root@h".into(),
            ..Config::default()
        };
        let got = ssh.host_command(&[
            "qm",
            "guest",
            "exec",
            "101",
            "--",
            "bash",
            "-c",
            "echo 'hi there'",
        ]);
        assert_eq!(
            (got[0].as_str(), got[got.len() - 2].as_str()),
            ("ssh", "root@h")
        );
        assert_eq!(
            got[got.len() - 1],
            r#"qm guest exec 101 -- bash -c 'echo '"'"'hi there'"'"''"#
        );
    }

    #[test]
    fn quoting() {
        for (text, want) in [
            ("abc", "abc"),
            ("a b", "'a b'"),
            ("", "''"),
            ("10.1.2.3:22", "10.1.2.3:22"),
            ("$(x)", "'$(x)'"),
        ] {
            assert_eq!(shell_quote(text), want);
        }
    }

    #[test]
    fn commands() {
        let c = Config {
            cli: "sh".into(),
            api_key: "KEY".into(),
            ..Config::default()
        };
        let out = c
            .cli_output(
                in_minutes(1),
                &["-c", "echo $LANISTA_API_KEY; echo message >&2"],
            )
            .unwrap();
        assert_eq!(
            (out.stdout.as_str(), out.stderr.as_str()),
            ("KEY\n", "message\n")
        );
        let failed = c
            .cli(
                in_minutes(1),
                &["-c", "echo out; echo not found >&2; exit 3"],
            )
            .unwrap_err();
        assert_eq!(failed.stdout, "out\n");
        assert!(
            failed.to_string().contains("not found") && failed.to_string().contains('3'),
            "{failed}"
        );
        let start = Instant::now();
        let slow = c
            .host(start + Duration::from_millis(100), &["sleep", "20"])
            .unwrap_err();
        assert!(
            slow.to_string().contains("too long") && start.elapsed() < Duration::from_secs(10),
            "{slow}"
        );
        assert!(c.host(in_minutes(1), &["/no/such/program"]).is_err());
    }

    #[test]
    fn guest_exec_output() {
        let r = parse_guest_exec(
            "{\"exitcode\":1,\"exited\":1,\"out-data\":\"x\\n\",\"err-data\":\"boom\"}\n",
        )
        .unwrap();
        assert_eq!(
            (r.exit_code, r.out_data.as_str(), r.err_data.as_str()),
            (1, "x\n", "boom")
        );
        assert!(parse_guest_exec("not json").is_err());
    }

    #[test]
    fn range_helpers() {
        let r: Range = serde_json::from_str(
            r#"{"rangeState":"SUCCESS","rangeNumber":3,"rangeID":"JD","testingEnabled":true,"numberOfVMs":2,"other":null,"VMs":[
                {"proxmoxID":100,"name":"JD-router-debian11-x64","isRouter":true},
                {"proxmoxID":101,"name":"JD-e2e-a","poweredOn":true,"ip":"10.3.10.10"}]}"#,
        )
        .unwrap();
        assert_eq!(
            (r.range_state.as_str(), r.range_number, r.range_id.as_str()),
            ("SUCCESS", 3, "JD")
        );
        assert!(r.testing_enabled && r.number_of_vms == 2);
        let a = r.find_vm("-e2e-a").unwrap();
        assert!(a.proxmox_id == 101 && a.powered_on && a.ip == "10.3.10.10");
        assert!(r.find_vm("-nope").is_none());
        assert_eq!(r.router().unwrap().proxmox_id, 100);
        assert_eq!(
            (range_ip(3, 10, 21).as_str(), router_wan_ip(3).as_str()),
            ("10.3.10.21", "192.0.2.103")
        );
        assert!(
            serde_json::from_str::<Range>(r#"{"VMs":null}"#)
                .unwrap()
                .vms
                .is_empty()
        );
    }

    #[test]
    fn connectivity_report() {
        let good = Probe::new("a", "1.1.1.1", 22, true);
        assert_eq!(matrix_report(&[(&good, Ok(true))]), "");
        let (open, broken) = (
            Probe::new("b", "1.1.1.2", 80, false),
            Probe::new("c", "1.1.1.3", 80, false),
        );
        let report = matrix_report(&[
            (&good, Ok(true)),
            (&open, Ok(true)),
            (&broken, Err("agent down".into())),
        ]);
        assert!(
            report.contains("got=true") && report.contains("agent down") && !report.contains(" a "),
            "{report}"
        );
    }

    #[test]
    fn probe_command() {
        assert_eq!(
            Probe::new("a", "10.1.20.20", 22, true).command().join(" "),
            "timeout 5 bash -c </dev/tcp/10.1.20.20/22"
        );
    }

    #[test]
    fn windows_editions() {
        for (template, edition) in [
            ("win11-25h2-x64-pro-template", "Professional\r\n"),
            ("win2022-server-x64-datacenter-template", "ServerDatacenter"),
            ("win2025-server-x64-standard-template", "serverstandard"),
        ] {
            assert_eq!(check_windows_edition(template, edition), Ok(()));
        }
        for (template, edition) in [
            ("win2022-server-x64-standard-template", "ServerStandardEval"), // evaluation media slipped in
            ("win11-25h2-x64-pro-template", "Enterprise"), // wrong edition from a multi-edition ISO
            ("win2025-server-x64-datacenter-template", "ServerStandard"), // wrong image index
            ("debian-12-x64-server-template", "Professional"), // not a non-eval template
            ("win10-22h2-x64-pro-template", ""),
        ] {
            assert!(
                check_windows_edition(template, edition).is_err(),
                "{template} {edition}"
            );
        }
    }

    /// Every Windows template of this repository must be in the list.
    #[test]
    fn all_templates_are_known() {
        for name in [
            "win11-25h2-x64-pro",
            "win11-25h2-x64-enterprise-full",
            "win10-22h2-x64-pro",
            "win10-22h2-x64-enterprise-full",
            "win2019-server-x64-standard",
            "win2022-server-x64-standard",
            "win2022-server-x64-datacenter",
            "win2025-server-x64-standard",
            "win2025-server-x64-datacenter",
        ] {
            assert!(
                NON_EVAL_TEMPLATES
                    .iter()
                    .any(|(known, _)| *known == format!("{name}-template")),
                "{name}"
            );
        }
    }
}
