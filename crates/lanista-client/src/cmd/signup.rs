//! `lanista signup`: makes your own account with an invite link, and sets this client up for it. The other half, for
//! admins: who waits, and letting them in.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::json;

use super::client_config;
use super::user::{Wrapped, ask_password};
use crate::cli::{Args, Command, Flag, Matches};
use crate::rest::Client;
use crate::root::{self, Ctx};
use crate::table::Table;
use crate::utils::{Time, decode, escape, print_result};
use crate::{error, info, outln, progress, warn};

const LOOK_EVERY: Duration = Duration::from_secs(3);
/// Making an account takes a minute or two.
const ACCOUNT_TIME: Duration = Duration::from_secs(15 * 60);
/// The server may be updated while somebody waits.
const MAX_FAILURES: u32 = 100;

pub fn register(root: &mut Command) {
    root.add(
        Command::new("signup <link>", "Make your own account with a link from an admin")
            .long(
                "Make your own account with a link that you got from an admin. Asks for your name, a user ID and a password, waits\n\
                 until the account is ready, and saves the address of the server and your API key on this computer.",
            )
            .example("  lanista signup 'https://203.0.113.5:8080/ui/#/signup/xxxxxxxx'")
            .args(Args::Exact(1))
            .flags([
                Flag::str("name", "your name (omit to be asked for it)").short('n'),
                Flag::str("userid", "the user ID that you want, typically your initials (omit to be asked for it)").short('i'),
                Flag::str("password", "your password, 8 to 71 characters (omit to be asked for it)").short('p'),
            ])
            .run(signup),
    );
    let users = root.at(&["users"]);
    users.add(
        Command::new(
            "waiting",
            "Show who asked for an account with an invite link (admin only)",
        )
        .args(Args::None)
        .run(waiting),
    );
    users.add(
        Command::new(
            "approve <userID>...",
            "Make the accounts of people who asked for one (admin only)",
        )
        .args(Args::AtLeast(1))
        .flags([Flag::bool(
            "no-wait",
            "return at once instead of waiting for the accounts",
        )])
        .run(approve),
    );
    users.add(
        Command::new(
            "reject <userID>...",
            "Refuse people who asked for an account (admin only)",
        )
        .args(Args::AtLeast(1))
        .run(|ctx, m| {
            for id in &m.args {
                print_result(&ctx.post(&path(id, "reject"), &json!({}))?)?;
            }
            Ok(())
        }),
    );
}

fn path(id: &str, action: &str) -> String {
    format!("/signups/{}/{action}", escape(id))
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Signup {
    #[serde(rename = "userID")]
    user_id: String,
    name: String,
    state: String,
    error: String,
    invite: String,
    group: String,
    created: Time,
}

fn waiting(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let all: Vec<Signup> = decode(&ctx.get("/signups")?)?;
    let open: Vec<_> = all
        .iter()
        .filter(|s| !["done", "rejected"].contains(&&*s.state) || !s.error.is_empty())
        .collect();
    if open.is_empty() {
        outln!("Nobody is waiting.");
        return Ok(());
    }
    let mut table = Table::new(["userID", "Name", "State", "Link", "Group", "Asked"]);
    for s in &open {
        table.row([
            &*s.user_id,
            &s.name,
            word(&s.state),
            &s.invite,
            &s.group,
            &s.created.local("%Y-%m-%d %H:%M"),
        ]);
    }
    table.print();
    for s in open.iter().filter(|s| !s.error.is_empty()) {
        error!("{}: {}", s.user_id, s.error);
    }
    outln!(
        "Let somebody in with: lanista users approve <userID>. Refuse with: lanista users reject <userID>"
    );
    Ok(())
}

fn word(state: &str) -> &str {
    match state {
        "approved" => "being created",
        other => other,
    }
}

fn approve(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let client = ctx.client()?;
    let mut open: Vec<&String> = vec![];
    for id in &m.args {
        // One that fails does not stop the others
        match client.post(&path(id, "approve"), &json!({})) {
            Ok(_) => open.push(id),
            Err(e) => {
                error!("{id}: {e:#}");
                ctx.partial_failure = true;
            }
        }
    }
    if m.bool("no-wait") || open.is_empty() {
        if !open.is_empty() {
            info!("The accounts are being created. Look with: lanista users waiting");
        }
        return Ok(());
    }
    info!("Creating the accounts. This takes a minute or two for each.");
    let end = Instant::now() + ACCOUNT_TIME * u32::try_from(open.len()).unwrap_or(1);
    while !open.is_empty() {
        ensure!(
            Instant::now() < end,
            "The accounts are still not ready. Look with: lanista users waiting"
        );
        std::thread::sleep(LOOK_EVERY);
        let all: Vec<Signup> = decode(&client.get("/signups")?)?;
        open.retain(|id| {
            let state = all.iter().find(|s| s.user_id.eq_ignore_ascii_case(id));
            let Some(s) = state else {
                error!("{id}: the request is gone");
                ctx.partial_failure = true;
                return false;
            };
            match &*s.state {
                "waiting" | "approved" => return true,
                "done" => {
                    info!("{} ({}) has an account now", s.user_id, s.name);
                    if !s.error.is_empty() {
                        warn!("{}: {}", s.user_id, s.error);
                        ctx.partial_failure = true;
                    }
                }
                state => {
                    error!("{}: {state}. {}", s.user_id, s.error);
                    ctx.partial_failure = true;
                }
            }
            false
        });
    }
    Ok(())
}

/// The server and the secret in a link.
fn parts(link: &str) -> Result<(String, String)> {
    let link = link.trim();
    let found = ["/ui/#/signup/", "/ui#/signup/"]
        .iter()
        .find_map(|middle| link.split_once(middle));
    let (server, token) = found
        .filter(|(_, token)| {
            !token.is_empty() && !token.contains(['/', '?', '#']) && !token.contains(char::is_whitespace)
        })
        .context("This is not an invite link. It looks like https://203.0.113.5:8080/ui/#/signup/xxxxxxxx (put it in quotes)")?;
    ensure!(
        server.starts_with("https://") || server.starts_with("http://"),
        "The link must start with https://"
    );
    Ok((client_config::address("url", server)?, token.to_owned()))
}

fn check_user_id(id: &str) -> Result<()> {
    ensure!(
        (1..=20).contains(&id.len())
            && id.starts_with(|c: char| c.is_ascii_alphabetic())
            && id.chars().all(|c| c.is_ascii_alphanumeric()),
        "A user ID has letters and digits, begins with a letter, and is not longer than 20 characters"
    );
    Ok(())
}

fn ask(given: &str, question: &str) -> String {
    if !given.is_empty() {
        return given.trim().to_owned();
    }
    progress!("{question}: ");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim().to_owned()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    approve: bool,
    ticket: String,
    state: String,
    token: String,
}

fn signup(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (url, token) = parts(&m.args[0])?;
    let client = Client::without_key(&url, &ctx.proxy, ctx.verify);
    // Before anybody types a password: does the link still work?
    let invite: Answer = decode(&client.post("/signup/check", &json!({"invite": token}))?)?;
    let name = ask(m.str("name"), "Your name");
    ensure!(!name.is_empty(), "No name was entered");
    let id = ask(m.str("userid"), "User ID, for example your initials");
    check_user_id(&id)?;
    let mut password = m.str("password").to_owned();
    if password.is_empty() {
        password = ask_password("Password (8 to 71 characters): ")?;
        ensure!(
            ask_password("The same password again: ")? == password,
            "The passwords are not the same"
        );
    }
    ensure!(
        (8..=71).contains(&password.len()),
        "The password must have 8 to 71 characters"
    );
    let body = json!({"invite": token, "userID": id, "name": name, "password": password});
    let sent: Answer = decode(&client.post("/signup", &body)?)?;
    if invite.approve {
        info!("An admin has to let you in now. This command waits for it.");
        info!(
            "You can also stop it with Ctrl+C, and sign in later at {url}/ui with your user ID and password: your API key is on the User page there."
        );
    } else {
        info!("Your account is being created. This takes a minute or two.");
    }
    wait(&client, &sent.ticket, &url)?;
    info!("Your account is ready");

    let body = json!({"identity": id, "password": password});
    let session: Answer =
        decode(&client.post("/api/collections/users/auth-with-password", &body)?)?;
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Key {
        #[serde(rename = "apiKey")]
        api_key: String,
    }
    let key = client.with_token(&session.token).get("/user/apikey")?;
    let Wrapped::<Key> { result } = decode(&key)?;
    ensure!(
        !result.api_key.is_empty(),
        "The server gave no API key. Get one at {url}/ui, on the User page"
    );
    save(ctx, m, &url, result.api_key)
}

/// Until the account is there.
fn wait(client: &Client, ticket: &str, url: &str) -> Result<()> {
    let (mut failures, mut said) = (0, String::new());
    loop {
        let body = crate::rest::Body::Data(
            "application/json",
            serde_json::to_vec(&json!({"ticket": ticket}))?,
        );
        match client.send("POST", "/signup/status", &body) {
            Ok(reply) if reply.status == 200 => {
                failures = 0;
                let now: Answer = decode(&reply.body)?;
                match &*now.state {
                    "done" => return Ok(()),
                    "rejected" => bail!("An admin did not approve your account"),
                    state if state != said => {
                        match state {
                            "failed" => warn!(
                                "The account could not be created. An admin sees the reason, and can try again"
                            ),
                            "approved" if !said.is_empty() => {
                                info!("You are approved. The account is being created");
                            }
                            _ => {}
                        }
                        said = now.state;
                    }
                    _ => {}
                }
            }
            Ok(reply) if reply.status == 404 => {
                bail!("The server does not know your request any more. Sign up again")
            }
            other => {
                failures += 1;
                if failures > MAX_FAILURES {
                    other?.check()?;
                    bail!("The server does not answer. Sign in later at {url}/ui");
                }
            }
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Without replacing what is there: an admin may try a link, and has a key already.
fn save(ctx: &Ctx, m: &Matches, url: &str, api_key: String) -> Result<()> {
    let path = client_config::file(m)?;
    let there = match path.is_file() {
        true => root::load_config(&path)?,
        false => Default::default(),
    };
    let text = |name: &str| there.get(name).and_then(serde_yaml::Value::as_str);
    let other_url = text("url").filter(|u| u.trim_end_matches('/') != url);
    if other_url.is_some() || root::key_in_file(&there).is_some() || root::has_api_key(url) {
        warn!("This computer is set up for another server or user, and stays like that.");
        outln!("Your API key, which is not shown again: {api_key}");
        outln!("To use it here: lanista config set url {url}, and then: lanista apikey");
        return Ok(());
    }
    client_config::change(&path, "url", Some(&url.into()))?;
    let new = Ctx {
        url: url.into(),
        api_key,
        proxy: ctx.proxy.clone(),
        ..Ctx::default()
    };
    match root::store_api_key(&new) {
        Ok(()) => info!("Your API key is in the keyring of this computer"),
        Err(_) => {
            client_config::change(&path, root::API_KEY, Some(&new.api_key.into()))?;
            info!(
                "This computer has no keyring, so your API key is in {}. Only you can read it",
                path.display()
            );
        }
    }
    outln!("Everything is ready. Try: lanista range list");
    outln!("To reach your machines, also set up the VPN: lanista user wireguard > lanista.conf");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_links() {
        assert_eq!(
            parts(" https://lab.example:8080/ui/#/signup/ab.Cd ").unwrap(),
            ("https://lab.example:8080".into(), "ab.Cd".into())
        );
        assert_eq!(parts("https://lab.example/ui#/signup/x").unwrap().1, "x");
        for wrong in [
            "",
            "ab.Cd",
            "https://lab.example/ui/",
            "https://lab.example/ui/#/signup/",
            "https://lab.example/ui/#/signup/a/b",
            "lab.example/ui/#/signup/x",
            "ftp://lab.example/ui/#/signup/x",
        ] {
            assert!(parts(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn user_ids() {
        assert!(check_user_id("JD").is_ok() && check_user_id(&"a".repeat(20)).is_ok());
        for wrong in ["", "1JD", "J D", "Jö", "../x", &"a".repeat(21)] {
            assert!(check_user_id(wrong).is_err(), "{wrong}");
        }
        assert_eq!(path("J/D", "approve"), "/signups/J%2FD/approve");
    }
}
