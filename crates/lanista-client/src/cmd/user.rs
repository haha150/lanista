use std::io::{IsTerminal, Read};

use anyhow::{Result, anyhow, bail, ensure};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{Time, confirm, decode, escape, print_result, with_param};
use crate::{info, out, outln, progress};

pub fn register(root: &mut Command) {
    let new_user = |usage| Flag::str("userid", usage).short('i');
    let no_prompt = || Flag::bool("no-prompt", "skip the confirmation prompt");
    root.add(
        Command::new("users", "Perform actions related to users")
            .aliases(&["user"])
            .sub(
                Command::new("list [all]", "List information about a user (alias: status)")
                    .long("Optionally supply the value \"all\" to retrieve\n\tinformation about all users.")
                    .aliases(&["status"])
                    .args(Args::Between(0, 1))
                    .run(list),
            )
            .sub(
                Command::new("apikey", "Get a new Lanista apikey for a user")
                    .args(Args::None)
                    .flags([
                        no_prompt(),
                        Flag::bool("value", "output only the API key value without table formatting"),
                    ])
                    .run(api_key),
            )
            .sub(
                Command::new("wireguard", "Get the Lanista wireguard configuration for a user")
                    .args(Args::None)
                    .run(wireguard),
            )
            .sub(
                Command::new("add", "Add a user to Lanista")
                    .args(Args::Exact(0))
                    .flags([
                        new_user("the UserID of the new user (2-20 chars, typically capitalized initials)").required(),
                        Flag::str("name", "the name of the user (typically 'first last')").short('n').required(),
                        Flag::bool("admin", "set this flag to make the user an admin of Lanista").short('a'),
                        Flag::str("password", "the password for the user (must be at least 8 characters long, omit to prompt and generate a random password)").short('p'),
                        Flag::str("email", "the email for the user").short('e').required(),
                    ])
                    .run(add),
            )
            .sub(
                Command::new("rm", "Remove a user from Lanista")
                    .aliases(&["remove", "delete"])
                    .args(Args::Exact(0))
                    .flags([
                        new_user("the UserID of the user to remove").required(),
                        Flag::bool("delete-range", "also delete the range that was made with the user, and its VMs"),
                        no_prompt(),
                    ])
                    .run(remove),
            )
            .sub(
                Command::new("promote", "Make a user an admin of Lanista")
                    .args(Args::Exact(0))
                    .flags([new_user("the UserID of the user").required()])
                    .run(|ctx, m| set_admin(ctx, m, true)),
            )
            .sub(
                Command::new("demote", "Make an admin a normal user")
                    .args(Args::Exact(0))
                    .flags([new_user("the UserID of the user").required()])
                    .run(|ctx, m| set_admin(ctx, m, false)),
            )
            .sub(
                Command::new("creds", "Perform actions related to Proxmox credentials")
                    .sub(
                        Command::new("get", "Get Proxmox credentials for a user").args(Args::None).run(get_credentials),
                    )
                    .sub(
                        Command::new("set", "Set the proxmox password for a Lanista user")
                            .args(Args::Exact(0))
                            .flags([
                                new_user("the UserID of the user (default: the user ID of the API key)"),
                                Flag::str("password", "the proxmox password of the user (omit to be asked for it)").short('p'),
                            ])
                            .run(set_credentials),
                    ),
            ),
    );
}

/// Some answers have what matters one level down.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Wrapped<T> {
    pub result: T,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct User {
    name: String,
    #[serde(rename = "userID")]
    user_id: String,
    #[serde(rename = "dateCreated")]
    created: Time,
    #[serde(rename = "dateLastActive")]
    active: Time,
    #[serde(rename = "isAdmin")]
    is_admin: bool,
    #[serde(rename = "proxmoxUsername")]
    proxmox_username: String,
    #[serde(rename = "apiKey")]
    api_key: String,
}

fn list(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = if m.args.first().is_some_and(|arg| arg == "all") {
        "/user/all".to_owned()
    } else if ctx.user.is_empty() {
        "/user".to_owned()
    } else {
        with_param("/user", "userID", &ctx.user)
    };
    let body = ctx.client()?.get(&path)?;
    let users: Vec<User> = decode(&body)?;
    if ctx.show(body).is_none() {
        return Ok(());
    }
    let mut table = Table::new(["Name", "userID", "Created", "Last Active", "Admin"]);
    for user in users {
        let time = |time: &Time| time.local("%Y-%m-%d %H:%M");
        table.row([
            user.name,
            user.user_id,
            time(&user.created),
            time(&user.active),
            user.is_admin.to_string(),
        ]);
    }
    table.print();
    Ok(())
}

fn get_credentials(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Credentials {
        proxmox_username: String,
        proxmox_realm: String,
        proxmox_password: String,
        lanista_email: String,
    }
    let body = ctx.client()?.get(&ctx.path("/user/credentials"))?;
    let Wrapped::<Credentials> { result } = decode(&body)?;
    if ctx.show(body).is_none() {
        return Ok(());
    }
    let mut table = Table::new([
        "Lanista Email",
        "Proxmox Username",
        "Proxmox Realm",
        "Proxmox/Lanista Password",
    ]);
    table.row([
        result.lanista_email,
        result.proxmox_username,
        result.proxmox_realm,
        result.proxmox_password,
    ]);
    table.print();
    Ok(())
}

fn set_credentials(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let own = ctx.api_key.split('.').next().unwrap_or_default();
    let user = if m.str("userid").is_empty() {
        own
    } else {
        m.str("userid")
    };
    let mut password = m.str("password").to_owned();
    if password.is_empty() {
        password = ask_password(&format!("Enter the Proxmox password of {user}: "))?;
        ensure!(!password.is_empty(), "No password was entered");
    }
    let body = json!({"userID": user, "proxmoxPassword": password});
    print_result(&ctx.post("/user/credentials", &body)?)
}

fn api_key(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    ctx.user = ctx.acting_user().to_owned();
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! This will create a new API key for user ID: {} !!!\n         The old key will no longer work\n\n\
             Do you want to continue? (y/N): ",
            ctx.user
        ))?;
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Key {
        #[serde(rename = "apiKey")]
        api_key: String,
        #[serde(rename = "userID")]
        user_id: String,
    }
    let Wrapped::<Key> { result } = decode(&ctx.get("/user/apikey")?)?;
    if m.bool("value") {
        outln!("{}", result.api_key);
        return Ok(());
    }
    let mut table = Table::new(["UserID", "API Key"]);
    table.row([result.user_id, result.api_key]);
    table.print();
    Ok(())
}

fn wireguard(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Config {
        #[serde(rename = "wireGuardConfig")]
        config: String,
    }
    let Wrapped::<Config> { result } = decode(&ctx.get("/user/wireguard")?)?;
    out!("{}", result.config);
    Ok(())
}

fn add(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut password = m.str("password").to_owned();
    if password.is_empty() {
        password = ask_password(
            "Enter password for the user (leave empty to generate a random password): ",
        )?;
    }
    ensure!(
        password.is_empty() || password.len() >= 8,
        "Password must be at least 8 characters long"
    );
    info!("Adding user to Lanista, this can take up to a minute. Please wait.");
    let body = json!({
        "name": m.str("name"), "password": password, "email": m.str("email"),
        "userID": m.str("userid"), "isAdmin": m.bool("admin"),
    });
    let user: User = decode(&ctx.post("/user", &body)?)?;
    let mut table = Table::new(["UserID", "Proxmox Username", "Admin", "API Key"]);
    table.row([
        user.user_id,
        user.proxmox_username,
        user.is_admin.to_string(),
        user.api_key,
    ]);
    table.print();
    Ok(())
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let user = m.str("userid");
    let mut path = ctx.path(&format!("/user/{}", escape(user)));
    if m.bool("delete-range") {
        if !m.bool("no-prompt") {
            confirm(&format!(
                "\n!!! WARNING: If you continue the range {user} and any VMs it contains will be permanently deleted !!!\n\n\
                 Do you want to continue? (y/N): "
            ))?;
        }
        path = with_param(&path, "deleteRange", "true");
    }
    let answer = ctx.client()?.delete(&path);
    print_result(&ctx.finish(answer)?)
}

fn set_admin(ctx: &mut Ctx, m: &Matches, is_admin: bool) -> Result<()> {
    let path = format!("/user/{}/admin", escape(m.str("userid")));
    print_result(&ctx.put(&path, &json!({"isAdmin": is_admin}))?)
}

pub(super) fn ask_password(question: &str) -> Result<String> {
    progress!("{question}");
    read_password().map_err(|e| anyhow!("Failed to read password: {e}"))
}

/// Reads a password from the terminal, and shows an asterisk for each character.
fn read_password() -> Result<String> {
    ensure!(
        std::io::stdin().is_terminal(),
        "inappropriate ioctl for device"
    );
    ratatui::crossterm::terminal::enable_raw_mode()?;
    let result = edit_password(std::io::stdin().lock().bytes(), |echo| progress!("{echo}"));
    ratatui::crossterm::terminal::disable_raw_mode()?;
    progress!("\n");
    result
}

fn edit_password(
    keys: impl Iterator<Item = std::io::Result<u8>>,
    echo: impl Fn(&str),
) -> Result<String> {
    let mut typed = vec![];
    for key in keys {
        match key? {
            b'\r' | b'\n' => break,
            3 => bail!("interrupted"), // Ctrl+C
            8 | 127 => {
                let mut text = String::from_utf8_lossy(&typed).into_owned();
                if text.pop().is_some() {
                    echo("\x08 \x08");
                }
                typed = text.into_bytes();
            }
            byte => {
                typed.push(byte);
                // Only the first byte of a character
                if byte & 0xc0 != 0x80 {
                    echo("*");
                }
            }
        }
    }
    Ok(String::from_utf8(typed)?)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn passwords() {
        let type_keys = |keys: &str| {
            let shown = RefCell::new(String::new());
            let bytes: Vec<_> = keys.bytes().map(Ok).collect();
            let password = edit_password(bytes.into_iter(), |echo| *shown.borrow_mut() += echo);
            (password.map_err(|e| e.to_string()), shown.into_inner())
        };
        assert_eq!(
            type_keys("\x7fpä\x7fq\rrest"),
            (Ok("pq".into()), "**\x08 \x08*".into())
        );
        assert_eq!(type_keys("ab"), (Ok("ab".into()), "**".into()));
        assert_eq!(type_keys("a\x03").0, Err("interrupted".into()));
    }
}
