//! `lanista guacamole`: the optional Guacamole of the server, which shows all machines in the browser.

use std::process::{Command as Program, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail, ensure};
use chrono::DateTime;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use url::Url;

use crate::cli::{Args, Command, Flag, Matches, quote};
use crate::models::ResultMessage;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{Time, confirm, decode, print_result};
use crate::{out, outln};

use super::connect::Info;

pub fn register(root: &mut Command) {
    let on_off = |name, usage| Flag::str(name, usage);
    root.add(
        Command::new("guacamole", "All your machines in the browser, with one optional VM for the whole server")
            .aliases(&["guac"])
            .long(
                "Apache Guacamole shows remote desktops and SSH sessions in the browser. An admin deploys it once for the whole\n\
                 server. Everybody then sees the machines of the ranges they have access to, without another password.\n\
                 The remote desktop and SSH of the web UI work without it.",
            )
            .sub(
                Command::new("status", "Show whether Guacamole runs, and its settings").args(Args::None).run(|ctx, _| {
                    out!("{}", render_status(&decode(&ctx.get("/guacamole")?)?));
                    Ok(())
                }),
            )
            .sub(
                Command::new("deploy", "Deploy, update or repair Guacamole (admin)")
                    .long(
                        "Creates the VM ADMIN-guacamole, or updates and repairs it when it is there already. It needs about 4 GB of RAM,\n\
                         2 cores, and the template debian-13-x64-server-template.\n\
                         Shows the progress until it is done. The deploy goes on when you stop this command.",
                    )
                    .args(Args::None)
                    .flag(Flag::bool("no-wait", "return at once instead of showing the progress"))
                    .run(deploy),
            )
            .sub(
                Command::new("logs", "Show the log of the last deploy (admin)").args(Args::None).run(|ctx, _| {
                    let log: ResultMessage = decode(&ctx.get("/guacamole/logs")?)?;
                    outln!("{}", log.result.trim_end_matches('\n'));
                    Ok(())
                }),
            )
            .sub(
                Command::new("settings", "Show the settings, or change those you give (admin)")
                    .example(
                        "  lanista guacamole settings\n\
                         \x20 lanista guacamole settings --file-transfer off --clipboard off\n\
                         \x20 lanista guacamole settings --recording on --recording-days 14",
                    )
                    .args(Args::None)
                    .flags([
                        on_off("file-transfer", "on or off: copy files to and from the machines"),
                        on_off("clipboard", "on or off: copy text to and from the machines"),
                        on_off("sharing", "on or off: people can share a live session with a colleague"),
                        on_off("recording", "on or off: record the sessions of everybody (tell them first)"),
                        Flag::int("recording-days", "delete recordings after this many days, 1 to 3650"),
                    ])
                    .run(settings),
            )
            .sub(
                Command::new("sync", "Update the machines and permissions in Guacamole now (admin)")
                    .long("Lanista does this by itself. Use it when a change does not show up.")
                    .args(Args::None)
                    .run(|ctx, _| {
                        let status: Status = decode(&ctx.post("/guacamole/sync", &json!({}))?)?;
                        outln!("Guacamole is up to date, with {} connections.", status.connections);
                        Ok(())
                    }),
            )
            .sub(
                Command::new("remove", "Delete Guacamole's VM and all recordings (admin)")
                    .aliases(&["rm"])
                    .args(Args::None)
                    .flag(Flag::bool("no-prompt", "skip the confirmation prompt"))
                    .run(remove),
            )
            .sub(
                Command::new("open [machine]", "Open Guacamole, or one machine in it, in your browser")
                    .long(
                        "Without a machine: opens the list of all machines you have access to.\n\
                         It also prints the address. The address signs you in, so do not share it. It works once, for one minute.",
                    )
                    .example(
                        "  lanista guacamole open\n\
                         \x20 lanista guacamole open web01\n\
                         \x20 lanista guacamole open ws01 --login localuser",
                    )
                    .args(Args::AtMost(1))
                    .flag(Flag::str("login", "the account to log in with (default: the machine's first one)"))
                    .run(open),
            ),
    );
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    file_transfer: bool,
    clipboard: bool,
    sharing: bool,
    recording: bool,
    recording_days: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
    /// absent, deploying, running, unreachable or failed.
    state: String,
    version: String,
    error: String,
    last_sync: String,
    connections: i64,
    settings: Settings,
}

impl Settings {
    fn rows(&self) -> [[String; 2]; 5] {
        let on_off = |on| if on { "on" } else { "off" }.to_owned();
        [
            ["File transfer".to_owned(), on_off(self.file_transfer)],
            ["Clipboard".to_owned(), on_off(self.clipboard)],
            ["Sharing".to_owned(), on_off(self.sharing)],
            ["Recording".to_owned(), on_off(self.recording)],
            [
                "Keep recordings".to_owned(),
                format!("{} days", self.recording_days),
            ],
        ]
    }
}

fn render_status(status: &Status) -> String {
    let mut table = Table::new(["Guacamole", ""]).no_wrap();
    table.row(["State", &status.state]);
    if !status.error.is_empty() {
        table.row(["Error", &status.error]);
    }
    if status.state != "absent" {
        let synced = DateTime::parse_from_rfc3339(&status.last_sync);
        table.row(["Version", &status.version]);
        table.row(["Connections", &status.connections.to_string()]);
        table.row([
            "Last sync",
            &synced.map_or("never".to_owned(), |time| {
                Time(time).local("%Y-%m-%d %H:%M:%S")
            }),
        ]);
    }
    for row in status.settings.rows() {
        table.row(row);
    }
    let mut out = table.render();
    if status.state == "absent" {
        out += "Guacamole is not deployed. An admin can do that with: lanista guacamole deploy\n";
    }
    out
}

/// Asks until the deploy is over, and returns the last status. A deploy that does not end with a running Guacamole is
/// an error too.
fn wait(mut ask: impl FnMut() -> Result<Status>, every: Duration) -> Result<(Status, Result<()>)> {
    loop {
        std::thread::sleep(every);
        let status = ask()?;
        let result = match status.state.as_str() {
            "deploying" => continue,
            "running" => Ok(()),
            _ if !status.error.is_empty() => Err(anyhow!("{}", status.error)),
            state => Err(anyhow!("Guacamole is {state} after the deploy")),
        };
        return Ok((status, result));
    }
}

/// The name of the task that Ansible works on.
pub(super) fn last_task(log: &str) -> &str {
    static TASK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^TASK \[(.+)\]").expect("fixed pattern"));
    TASK.captures_iter(log)
        .last()
        .and_then(|found| found.get(1))
        .map_or("", |name| name.as_str())
}

fn deploy(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let start = |ctx: &mut Ctx| ctx.post("/guacamole/deploy", &json!({}));
    if m.bool("no-wait") {
        return print_result(&start(ctx)?);
    }
    print_result(&ctx.quietly(start)?)?;
    let (started, mut task) = (Instant::now(), String::new());
    let ask = || {
        ctx.quietly(|ctx| {
            let status: Status = decode(&ctx.get("/guacamole")?)?;
            if status.state == "deploying" {
                let log: ResultMessage = decode(&ctx.get("/guacamole/logs")?)?;
                let current = last_task(&log.result);
                if current != task {
                    current.clone_into(&mut task);
                    eprintln!("{:>6}  {task}", duration(started.elapsed().as_secs()));
                }
            }
            Ok(status)
        })
    };
    let (status, result) = wait(ask, Duration::from_secs(5))?;
    if ctx.json {
        outln!("{}", serde_json::to_string(&status)?);
    }
    result.map_err(|e| {
        anyhow!("The deploy failed: {e}\nSee what happened with: lanista guacamole logs")
    })?;
    if !ctx.json {
        outln!("Guacamole is running. Open it with: lanista guacamole open");
    }
    Ok(())
}

/// "1m5s"
pub(super) fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m{}s", seconds / 60, seconds % 60),
        _ => format!("{}h{}m{}s", seconds / 3600, seconds / 60 % 60, seconds % 60),
    }
}

/// Only the settings whose flags are given.
fn changes(m: &Matches) -> Result<Map<String, Value>> {
    let mut changes = Map::new();
    for (flag, field) in [
        ("file-transfer", "fileTransfer"),
        ("clipboard", "clipboard"),
        ("sharing", "sharing"),
        ("recording", "recording"),
    ] {
        if !m.changed(flag) {
            continue;
        }
        let on = match m.str(flag) {
            "on" => true,
            "off" => false,
            other => bail!("--{flag} must be on or off, not {}", quote(other)),
        };
        changes.insert(field.to_owned(), on.into());
    }
    if m.changed("recording-days") {
        let days = m.int("recording-days");
        ensure!(
            (1..=3650).contains(&days),
            "--recording-days must be 1 to 3650"
        );
        changes.insert("recordingDays".to_owned(), days.into());
    }
    Ok(changes)
}

fn settings(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let changes = changes(m)?;
    let settings: Settings = if changes.is_empty() {
        decode::<Status>(&ctx.quietly(|ctx| ctx.get("/guacamole"))?)?.settings
    } else {
        decode(&ctx.quietly(|ctx| ctx.put("/guacamole/settings", &changes))?)?
    };
    if ctx.json {
        outln!("{}", serde_json::to_string(&settings)?);
        return Ok(());
    }
    let mut table = Table::new(["Setting", "Value"]).no_wrap();
    for row in settings.rows() {
        table.row(row);
    }
    table.print();
    Ok(())
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if !m.bool("no-prompt") {
        confirm(
            "\n!!! This will permanently delete the Guacamole VM and all session recordings !!!\n\
             Open sessions end. Your ranges are not changed.\n\nDo you want to continue? (y/N): ",
        )?;
    }
    print_result(&ctx.delete("/guacamole/deploy")?)
}

/// Puts the path that the server gave behind the server's own address. A browser gets it, so nothing else may come
/// out of it.
fn full_address(server: &str, path: &str) -> Result<String> {
    let base = Url::parse(server)
        .ok()
        .filter(|url| matches!(url.scheme(), "https" | "http") && url.has_host());
    ensure!(
        base.is_some(),
        "{} is not the address of a Lanista server",
        quote(server)
    );
    ensure!(
        path.starts_with("/guacamole/"),
        "the server gave an unexpected address: {}",
        quote(path)
    );
    Ok(Url::parse(&format!("{}{path}", server.trim_end_matches('/')))?.into())
}

/// Starts the default browser, without a shell. False: there is none to start.
pub(super) fn open_browser(address: &str) -> bool {
    let mut program = match std::env::consts::OS {
        "windows" => {
            let mut program = Program::new("rundll32");
            program.arg("url.dll,FileProtocolHandler");
            program
        }
        "macos" => Program::new("open"),
        // Without a desktop, xdg-open can start a text browser, which would use up the address
        _ if ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .all(|name| std::env::var_os(name).is_none_or(|v| v.is_empty())) =>
        {
            return false;
        }
        _ => Program::new("xdg-open"),
    };
    program
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// What to ask the server for: one machine, with one of its logins.
fn target(info: &Info, name: &str, login: &str) -> Result<Value> {
    let machine = info.find(name)?;
    machine.check_power()?;
    let mut body = json!({});
    if let Some(id) = machine.proxmox_id {
        body["proxmoxID"] = id.into();
    }
    if login.is_empty() {
        return Ok(body);
    }
    let wanted = login.to_lowercase();
    let users: Vec<&str> = machine
        .logins
        .iter()
        .map(|login| login.user.as_str())
        .collect();
    let exact = users.iter().find(|user| user.to_lowercase() == wanted);
    // localuser for WS01\localuser
    let found = exact.or_else(|| {
        users
            .iter()
            .find(|user| user.to_lowercase().ends_with(&format!("\\{wanted}")))
    });
    let Some(user) = found else {
        bail!(
            "Lanista knows no login {login} for {}. Logins: {}",
            machine.name,
            users.join(", ")
        );
    };
    body["user"] = (*user).into();
    Ok(body)
}

fn open(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Answer {
        url: String,
    }
    let login = m.str("login");
    let body = match m.args.first() {
        Some(machine) => target(
            &decode(&ctx.quietly(|ctx| ctx.get("/range/connect"))?)?,
            machine,
            login,
        )?,
        None if login.is_empty() => json!({}),
        None => bail!("--login needs a machine"),
    };
    let answer: Answer = decode(&ctx.quietly(|ctx| ctx.post("/guacamole/open", &body))?)?;
    let address = full_address(&ctx.url, &answer.url)?;
    if ctx.json {
        outln!("{}", json!({"url": address}));
        return Ok(());
    }
    if open_browser(&address) {
        outln!(
            "Opening your browser. If nothing happens, open this address (it works once, for one minute):"
        );
    } else {
        outln!("Open this address in your browser (it works once, for one minute):");
    }
    outln!("{address}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::find;

    #[test]
    fn addresses() {
        for server in ["https://198.51.100.1:8080", "https://198.51.100.1:8080/"] {
            let got = full_address(server, "/guacamole/?ticket=a-b#/client/MQBj").unwrap();
            assert_eq!(
                got,
                "https://198.51.100.1:8080/guacamole/?ticket=a-b#/client/MQBj"
            );
        }
        for (server, path) in [
            ("https://lanista", "//evil.example/guacamole/"),
            ("https://lanista", "@evil.example/"),
            ("https://lanista", "https://evil.example/"),
            ("https://lanista", ""),
            ("-x", "/guacamole/"),
            ("file:///etc", "/guacamole/"),
        ] {
            assert!(full_address(server, path).is_err(), "{server} {path}");
        }
    }

    #[test]
    fn targets() {
        let info: Info = decode(
            br#"{"rangeID":"R2","machines":[
                {"name":"R2-web01","proxmoxID":104,"poweredOn":true,"logins":[{"user":"corp\\alice"},{"user":"localuser"}]},
                {"name":"R2-dc01","proxmoxID":105}]}"#,
        )
        .unwrap();
        assert_eq!(
            target(&info, "WEB01", "").unwrap(),
            json!({"proxmoxID": 104})
        );
        for (login, want) in [
            ("localuser", "localuser"),
            ("Alice", "corp\\alice"),
            ("CORP\\alice", "corp\\alice"),
        ] {
            assert_eq!(target(&info, "R2-web01", login).unwrap()["user"], want);
        }
        for (name, login, want) in [
            ("web01", "ice", "localuser"),
            ("dc01", "", "powered off"),
            ("nope", "", "no machine"),
        ] {
            let error = target(&info, name, login).unwrap_err().to_string();
            assert!(error.contains(want), "{error}");
        }
    }

    #[test]
    fn waits() {
        let status = |state: &str, error: &str| Status {
            state: state.into(),
            error: error.into(),
            ..Status::default()
        };
        for (last, want) in [
            (status("running", ""), None),
            (status("failed", "no template"), Some("no template")),
            (
                status("absent", ""),
                Some("Guacamole is absent after the deploy"),
            ),
        ] {
            let mut answers = vec![
                last.clone(),
                status("deploying", ""),
                status("deploying", ""),
            ];
            let (got, result) = wait(|| Ok(answers.pop().unwrap()), Duration::ZERO).unwrap();
            assert_eq!(
                (got, result.err().map(|e| e.to_string()).as_deref()),
                (last, want)
            );
            assert!(answers.is_empty());
        }
        assert!(wait(|| bail!("gone"), Duration::ZERO).is_err());
        assert_eq!(
            last_task("TASK [Clone] ***\nok: [x]\nTASK [db : Start [1]] ***\nchanged\n"),
            "db : Start [1]"
        );
        assert_eq!(
            [duration(5), duration(65), duration(3605)],
            ["5s", "1m5s", "1h0m5s"]
        );
    }

    #[test]
    fn settings_from_flags() {
        let root = crate::root::command();
        for (flags, want) in [
            ("", Some(json!({}))),
            ("--clipboard off", Some(json!({"clipboard": false}))),
            (
                "--recording on --recording-days 7",
                Some(json!({"recording": true, "recordingDays": 7})),
            ),
            ("--sharing maybe", None),
            ("--recording-days 0", None),
        ] {
            let args: Vec<String> = format!("guacamole settings {flags}")
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let (found, rest) = find(&root, &args).unwrap();
            let got = changes(&found.parse(&rest).unwrap());
            assert_eq!(got.ok().map(Value::from), want, "{flags}");
        }
    }

    #[test]
    fn shows_the_status() {
        let mut status = Status {
            state: "absent".into(),
            ..Status::default()
        };
        assert!(render_status(&status).contains("lanista guacamole deploy"));
        status.state = "running".into();
        status.connections = 12;
        status.last_sync = "2026-12-23T10:00:00Z".into();
        status.settings.recording_days = 30;
        let text = render_status(&status);
        for want in ["running", "12", "2026-12-2", "30 days"] {
            assert!(text.contains(want), "{want} in {text}");
        }
    }
}
