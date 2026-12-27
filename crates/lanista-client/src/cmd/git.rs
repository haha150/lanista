//! `lanista git`: the optional Git server.

use std::io::Read;
use std::process::Command as Program;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::json;
use url::Url;

use super::guacamole::{duration, last_task, open_browser};
use crate::cli::{Args, Command, Flag, Matches};
use crate::models::ResultMessage;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{Time, confirm, decode, print_result};
use crate::{out, outln};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("git", "Repositories for everybody, with one optional Git server")
            .long(
                "A Git server (GitLab) for the whole Lanista server: repositories, merge requests, issues, wikis and packages. An\n\
                 admin deploys it once. Everybody then has an account with their Lanista login, and every group has a place to share.",
            )
            .sub(
                Command::new("status", "Show whether the Git server runs, and where").args(Args::None).run(|ctx, _| {
                    out!("{}", render_status(&decode(&ctx.get("/git")?)?));
                    Ok(())
                }),
            )
            .sub(
                Command::new("deploy", "Deploy, update or repair the Git server (admin)")
                    .long(
                        "Creates the VM ADMIN-git, or updates and repairs it when it is there already; the repositories stay. It needs\n\
                         8 GB of RAM, 4 cores, and the template debian-13-x64-server-template.\n\
                         The first deploy takes about 5 to 10 minutes. During an update, the Git server does not answer for some\n\
                         minutes. It never installs an older GitLab than the one that is there. For security fixes that are newer than\n\
                         this Lanista, use lanista git update.\n\
                         People reach it at the name of the Lanista server, on port 8082 (git_port in config.yml).\n\
                         Shows the progress until it is done. The deploy goes on when you stop this command.",
                    )
                    .example(
                        "  lanista git deploy\n\
                         \x20 lanista git deploy --address https://git.example.com",
                    )
                    .args(Args::None)
                    .flags([
                        Flag::str("address", "another address that people use, for example of a proxy in front of it"),
                        Flag::bool("no-wait", "return at once instead of showing the progress"),
                    ])
                    .run(deploy),
            )
            .sub(
                Command::new("update", "Install the newest security fixes of GitLab (admin)")
                    .long(
                        "GitLab closes security holes about twice a month. This installs the newest patch of the minor version that\n\
                         this Lanista knows, for example 19.6.5 in place of 19.6.4. New minor versions, such as 19.7, come with new\n\
                         versions of Lanista.\n\
                         lanista git status shows whether there is a newer patch. The repositories stay, but Lanista has no backup of\n\
                         them, and GitLab cannot go back to an older version. It does not answer for some minutes.\n\
                         Shows the progress until it is done. The update goes on when you stop this command.",
                    )
                    .args(Args::None)
                    .flags([
                        Flag::bool("no-prompt", "skip the confirmation prompt"),
                        Flag::bool("no-wait", "return at once instead of showing the progress"),
                    ])
                    .run(update),
            )
            .sub(
                Command::new("logs", "Show the log of the last deploy (admin)").args(Args::None).run(|ctx, _| {
                    let log: ResultMessage = decode(&ctx.get("/git/logs")?)?;
                    outln!("{}", log.result.trim_end_matches('\n'));
                    Ok(())
                }),
            )
            .sub(
                Command::new("sync", "Update accounts and groups on the Git server now (admin)")
                    .long("Lanista does this by itself every minute. Use it when a change does not show up.")
                    .args(Args::None)
                    .run(|ctx, _| {
                        let status: Status = decode(&ctx.post("/git/sync", &json!({}))?)?;
                        outln!(
                            "The Git server is up to date, with {} accounts and {} groups.",
                            status.accounts, status.groups
                        );
                        Ok(())
                    }),
            )
            .sub(
                Command::new("remove", "Delete the Git server with all repositories (admin)")
                    .aliases(&["rm"])
                    .args(Args::None)
                    .flag(Flag::bool("no-prompt", "skip the confirmation prompt"))
                    .run(remove),
            )
            .sub(
                Command::new("open [page]", "Open the Git server in your browser")
                    .long("It also prints the address. The address signs you in, so do not share it. It works once, for one minute.")
                    .example("  lanista git open\n\x20 lanista git open red-team/tools")
                    .args(Args::AtMost(1))
                    .run(open),
            )
            .sub(
                Command::new("login", "Let git on this computer use your Lanista login")
                    .long(
                        "After this, git clone, git pull and git push work with the Git server without a password. It adds Lanista to\n\
                         your git settings, only for the address of the Git server. The API key stays where it is.",
                    )
                    .args(Args::None)
                    .flag(Flag::bool("undo", "remove Lanista from your git settings"))
                    .run(login),
            )
            .sub(
                Command::new("credential <address> <action>", "Answer git when it asks for a password")
                    .hidden()
                    .args(Args::Exact(2))
                    .run(credential),
            ),
    );
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
    /// absent, deploying, running, unreachable or failed.
    state: String,
    version: String,
    /// A newer patch, when there is one. Only admins see it.
    #[serde(skip_serializing_if = "String::is_empty")]
    new_version: String,
    error: String,
    url: String,
    account: String,
    last_sync: String,
    accounts: i64,
    groups: i64,
}

fn render_status(status: &Status) -> String {
    let mut table = Table::new(["Git server", ""]).no_wrap();
    table.row(["State", &status.state]);
    if !status.error.is_empty() {
        table.row(["Error", &status.error]);
    }
    if status.state == "absent" {
        return table.render()
            + "The Git server is not deployed. An admin can do that with: lanista git deploy\n";
    }
    table.row(["Address", &status.url]);
    if !status.account.is_empty() {
        table.row(["Your account", &status.account]);
    }
    let synced = DateTime::parse_from_rfc3339(&status.last_sync);
    table.row(["Accounts", &status.accounts.to_string()]);
    table.row(["Groups", &status.groups.to_string()]);
    table.row([
        "Last sync",
        &synced.map_or("never".to_owned(), |time| {
            Time(time).local("%Y-%m-%d %H:%M:%S")
        }),
    ]);
    table.row(["Version", &format!("GitLab {}", status.version)]);
    if status.new_version.is_empty() {
        return table.render();
    }
    table.row(["New version", &format!("GitLab {}", status.new_version)]);
    table.render() + "New patches often close security holes. To install it: lanista git update\n"
}

/// Scheme, name and port of the server that this client uses.
fn origin(address: &str) -> Result<String> {
    let url = Url::parse(address).with_context(|| format!("{address:?} is not an address"))?;
    ensure!(url.has_host(), "{address:?} is not an address");
    Ok(url.origin().ascii_serialization())
}

fn deploy(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({"home": origin(&ctx.url)?, "url": m.str("address")});
    let host = Url::parse(&ctx.url)?.host_str().unwrap_or("").to_owned();
    if m.str("address").is_empty() && ["localhost", "127.0.0.1", "[::1]"].contains(&&*host) {
        bail!(
            "Your client uses the address {}, which nobody else can use. Run this again with the server's address, for \
             example:\n  lanista git deploy --url https://lanista.example.com:8080",
            ctx.url
        );
    }
    let Some(status) = start(ctx, m, &body)? else {
        return Ok(());
    };
    if !ctx.json {
        outln!(
            "The Git server is running at {}\nOpen it with: lanista git open\nUse it with git after: lanista git login",
            status.url
        );
    }
    Ok(())
}

fn update(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if !m.bool("no-prompt") {
        confirm(
            "\nThis installs the newest patch of GitLab. The Git server does not answer for some minutes. The repositories stay,\n\
             but Lanista has no backup of them, and GitLab cannot go back to an older version.\n\n\
             Do you want to continue? (y/N): ",
        )?;
    }
    if let Some(status) = start(ctx, m, &json!({"update": true}))?
        && !ctx.json
    {
        outln!("The Git server is running with GitLab {}", status.version);
    }
    Ok(())
}

/// Starts a deployment and shows its progress until the Git server runs. None with --no-wait.
fn start(ctx: &mut Ctx, m: &Matches, body: &serde_json::Value) -> Result<Option<Status>> {
    let start = |ctx: &mut Ctx| ctx.post("/git/deploy", body);
    if m.bool("no-wait") {
        print_result(&start(ctx)?)?;
        return Ok(None);
    }
    print_result(&ctx.quietly(start)?)?;
    let (started, mut task) = (Instant::now(), String::new());
    let status = loop {
        let status: Status = decode(&ctx.quietly(|ctx| ctx.get("/git"))?)?;
        if status.state != "deploying" {
            break status;
        }
        std::thread::sleep(Duration::from_secs(5));
        let log: ResultMessage = decode(&ctx.quietly(|ctx| ctx.get("/git/logs"))?)?;
        let current = last_task(&log.result);
        if current != task {
            current.clone_into(&mut task);
            eprintln!("{:>6}  {task}", duration(started.elapsed().as_secs()));
        }
    };
    if ctx.json {
        outln!("{}", serde_json::to_string(&status)?);
    }
    if status.state != "running" {
        let why = Some(status.error).filter(|e| !e.is_empty());
        let why = why.unwrap_or_else(|| format!("the Git server is {}", status.state));
        return Err(anyhow!(
            "The deploy failed: {why}\nSee what happened with: lanista git logs"
        ));
    }
    Ok(Some(status))
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if !m.bool("no-prompt") {
        confirm(
            "\n!!! This will permanently delete the Git server with all repositories, issues and packages of everybody !!!\n\
             Lanista has no backup of them.\n\nDo you want to continue? (y/N): ",
        )?;
    }
    print_result(&ctx.delete("/git/deploy")?)
}

fn open(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Answer {
        url: String,
    }
    let page = m.args.first().map_or("", |p| p.trim_start_matches('/'));
    let body = json!({"path": format!("/{page}")});
    let answer: Answer = decode(&ctx.quietly(|ctx| ctx.post("/git/open", &body))?)?;
    ensure!(
        Url::parse(&answer.url).is_ok_and(|url| url.scheme() == "https"),
        "the server gave an unexpected address"
    );
    if ctx.json {
        outln!("{}", json!({"url": answer.url}));
        return Ok(());
    }
    if open_browser(&answer.url) {
        outln!(
            "Opening your browser. If nothing happens, open this address (it works once, for one minute):"
        );
    } else {
        outln!("Open this address in your browser (it works once, for one minute):");
    }
    outln!("{}", answer.url);
    Ok(())
}

/// One of the user's git settings. Without a value: removes it.
fn set(name: &str, value: Option<&str>) -> Result<()> {
    let mut git = Program::new("git");
    git.args(["config", "--global"]);
    match value {
        Some(value) => git.args(["--replace-all", name, value]),
        None => git.args(["--unset-all", name]),
    };
    let done = git
        .output()
        .context("git does not start. Is it installed?")?;
    // 5: there was nothing to remove
    let fine = done.status.success() || (value.is_none() && done.status.code() == Some(5));
    ensure!(
        fine,
        "git config failed: {}",
        String::from_utf8_lossy(&done.stderr).trim()
    );
    Ok(())
}

/// What git runs, with a shell. Git for Windows has one too, and knows paths with `/`.
fn helper(program: &str, address: &str) -> String {
    let program = program.replace('\\', "/").replace('\'', "'\\''");
    format!("!'{program}' git credential '{address}'")
}

fn login(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let status: Status = decode(&ctx.quietly(|ctx| ctx.get("/git"))?)?;
    ensure!(
        !status.url.is_empty(),
        "The Git server is not deployed. An admin can do that with: lanista git deploy"
    );
    let address = origin(&status.url)?;
    ensure!(
        address.starts_with("https://") && !address.contains('\''),
        "the server gave an unexpected address"
    );
    let (credential, verify) = (
        format!("credential.{address}.helper"),
        format!("http.{address}/.sslVerify"),
    );
    if m.bool("undo") {
        set(&credential, None)?;
        set(&verify, None)?;
        outln!("Lanista is no longer in your git settings.");
        return Ok(());
    }
    let program = std::env::current_exe()?;
    let program = program
        .to_str()
        .context("the path of this program is not UTF-8")?;
    set(&credential, Some(&helper(program, &address)))?;
    // Like this client: most servers have a certificate that they made themselves
    set(&verify, (!ctx.verify).then_some("false"))?;
    outln!(
        "git can use {address} now. Your account there: {}\nTry it with: git clone {address}/<owner>/<repository>.git",
        if status.account.is_empty() {
            "not ready yet"
        } else {
            &status.account
        }
    );
    if !ctx.verify {
        outln!(
            "git does not check the certificate of this server, like your client. With --verify it does."
        );
    }
    Ok(())
}

/// The protocol of git's credential helpers. Only the Git server gets the key.
fn credential_answer(address: &str, question: &str, key: &str) -> Option<String> {
    let value = |name: &str| {
        question
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
    };
    let asked = format!("{}://{}", value("protocol")?, value("host")?);
    let same = origin(&asked).ok()? == origin(address).ok()? && asked.starts_with("https://");
    (same && !key.is_empty()).then(|| format!("username=lanista\npassword={key}\n"))
}

fn credential(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut question = String::new();
    std::io::stdin()
        .take(64 << 10)
        .read_to_string(&mut question)?;
    // `store` and `erase`: there is nothing to do
    if m.args[1] == "get"
        && let Some(answer) = credential_answer(&m.args[0], &question, &ctx.api_key)
    {
        out!("{answer}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_git_server_gets_the_key() {
        let ask = |question: &str| credential_answer("https://lab:8082", question, "BOB.x");
        let answer = Some("username=lanista\npassword=BOB.x\n".to_owned());
        assert_eq!(ask("protocol=https\nhost=lab:8082\n"), answer);
        for other in [
            "",
            "protocol=http\nhost=lab:8082\n",
            "protocol=https\nhost=lab\n",
            "protocol=https\nhost=lab:8082.evil.example\n",
            "protocol=https\nhost=lab:8082@evil.example\n",
        ] {
            assert_eq!(ask(other), None, "{other}");
        }
    }

    #[test]
    fn helpers() {
        assert_eq!(
            helper("C:\\Program Files\\lanista.exe", "https://lab:8082"),
            "!'C:/Program Files/lanista.exe' git credential 'https://lab:8082'"
        );
    }

    #[test]
    fn status() {
        let absent = Status {
            state: "absent".into(),
            ..Status::default()
        };
        assert!(render_status(&absent).contains("lanista git deploy"));
        let running = Status {
            state: "running".into(),
            url: "https://lab:8082/".into(),
            account: "bob".into(),
            version: "19.6.4".into(),
            groups: 7,
            ..Status::default()
        };
        let text = render_status(&running);
        assert!(
            text.contains("https://lab:8082/") && text.contains("bob") && text.contains("never")
        );
        assert!(text.contains("GitLab 19.6.4") && text.contains('7'));
        assert!(!text.contains("lanista git update"));
        let old = Status {
            new_version: "19.6.5".into(),
            ..running
        };
        let text = render_status(&old);
        assert!(text.contains("GitLab 19.6.5") && text.contains("lanista git update"));
    }
}
