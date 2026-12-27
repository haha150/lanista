//! The settings of this client: a small file in the home directory. People should not have to find and edit it.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use serde_yaml::Value;
use url::Url;

use crate::cli::{Args, Command, Matches};
use crate::rest::without_password;
use crate::root::{self, Ctx};
use crate::utils::{self, file_error, write_private_file};
use crate::{info, outln, table::Table, warn};

const NAMES: [&str; 4] = ["url", "proxy", "verify", root::API_KEY];

pub fn register(root: &mut Command) {
    root.add(
        Command::new("config", "Show or change the settings of this client")
            .long(
                "The settings of this client on this computer: where the server is, and how to reach it. They are in the file\n\
                 .config/lanista/config.yml in your home directory. Without a subcommand: show them.\n\n  \
                 url     address of the Lanista server\n  \
                 proxy   address of an HTTP proxy\n  \
                 verify  true: check the HTTPS certificate of the server\n  \
                 api_key your API key, for computers without a keyring. It is only sent to the server in the same file\n\n\
                 Flags like --url win over the environment (LANISTA_URL and so on), and that over the file.\n\
                 The config of a range is something else: lanista range config",
            )
            .args(Args::None)
            .run(show)
            .sub(
                Command::new("set <name> [value]", "Change a setting")
                    .long(
                        "Change a setting: url, proxy, verify or api_key. Makes the file when there is none, and leaves everything else
\
                         in it as it is. An address of a server without https:// and port gets https:// and port 8080; a full address stays
\
                         as you write it.

\
                         Leave out the value of api_key to be asked for it, so that it is not in the history of your shell. The key is not
\
                         encrypted in the file, but only you can read it. `lanista apikey` saves it in the keyring of your system instead.",
                    )
                    .example(
                        "  lanista config set url 203.0.113.5\n  \
                         lanista config set url https://lanista.example.com:8080\n  \
                         lanista config set verify true\n  \
                         lanista config set api_key",
                    )
                    .args(Args::Between(1, 2))
                    .run(set),
            )
            .sub(
                Command::new("unset <name>", "Remove a setting, so that its default counts")
                    .args(Args::Exact(1))
                    .run(unset),
            ),
    );
}

pub(super) fn file(m: &Matches) -> Result<PathBuf> {
    let home = std::env::home_dir().context("$HOME is not defined")?;
    Ok(root::config_file(m.str("config"), &home)
        .unwrap_or_else(|| home.join(".config/lanista/config.yml")))
}

fn show(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = file(m)?;
    let values = match path.is_file() {
        true => root::load_config(&path)?,
        false => Default::default(),
    };
    let env = |name: &str| std::env::var(name).ok();
    let mut answer = json!({"file": path, "exists": path.is_file()});
    let mut table = Table::new(["Setting", "Value", "From"]);
    for name in NAMES {
        let value = match name {
            root::API_KEY => {
                let own = env("LANISTA_API_KEY").filter(|key| !key.is_empty());
                hidden(&own.or(root::key_in_file(&values)).unwrap_or_default())
            }
            _ => without_password(&root::setting(name, m, env, &values)?),
        };
        let variable = format!("LANISTA_{}", name.to_uppercase());
        let from = if name != root::API_KEY && m.changed(name) {
            format!("--{name}")
        } else if env(&variable).is_some_and(|v| !v.is_empty()) {
            variable
        } else if values.get(name).is_some_and(|v| !v.is_null()) {
            "file".into()
        } else if name == root::API_KEY {
            "keyring".into()
        } else {
            "default".into()
        };
        table.row([name, &value, &from]);
        answer[name] = json!({"value": value, "from": from});
    }
    if ctx.json {
        outln!("{}", serde_json::to_string_pretty(&answer)?);
        return Ok(());
    }
    table.print();
    let missing = if path.is_file() {
        ""
    } else {
        " (not there yet)"
    };
    outln!("File: {}{missing}", path.display());
    outln!("Change a setting with: lanista config set url <address of the server>");
    Ok(())
}

fn known(name: &str) -> Result<&'static str> {
    let name = match &*name.to_lowercase() {
        "apikey" | "api-key" => root::API_KEY.into(),
        name => name.to_owned(),
    };
    let known = NAMES.into_iter().find(|n| *n == name);
    known.with_context(|| {
        format!(
            "There is no setting {name:?}. Use one of: {}",
            NAMES.join(", ")
        )
    })
}

/// Only whose key it is.
fn hidden(key: &str) -> String {
    match key.split_once('.') {
        _ if key.is_empty() => String::new(),
        Some((user, _)) => format!("{user}.***"),
        None => "***".into(),
    }
}

fn api_key(typed: &str) -> Result<String> {
    let key = typed.trim();
    ensure!(!key.is_empty(), "No API key was entered");
    let (user, secret) = key.split_once('.').unwrap_or_default();
    ensure!(
        !user.is_empty() && !secret.is_empty() && !key.contains(char::is_whitespace),
        "This is not an API key: it looks like JD.xxxxxxxx"
    );
    Ok(key.into())
}

/// The address of a server as the client needs it: people type `203.0.113.5`.
pub(super) fn address(name: &str, text: &str) -> Result<String> {
    let text = text.trim();
    let text = text
        .strip_suffix('/')
        .filter(|t| !t.ends_with('/'))
        .unwrap_or(text);
    let mut full = text.to_owned();
    if !text.contains("://") {
        ensure!(
            name == "url",
            "Write the {name} with its kind, like http://{text}"
        );
        full = format!("https://{text}");
        let host = text.rsplit(']').next().unwrap_or_default(); // an IPv6 address has colons too
        if !host.contains([':', '/']) {
            full += ":8080";
        }
    }
    let wrong = || format!("{text:?} is not an address like https://203.0.113.5:8080");
    let url = Url::parse(&full).with_context(wrong)?;
    ensure!(url.has_host(), wrong());
    if name == "url" {
        ensure!(["http", "https"].contains(&url.scheme()), wrong());
    }
    Ok(full)
}

fn set(_: &mut Ctx, m: &Matches) -> Result<()> {
    let name = known(&m.args[0])?;
    let typed;
    let text = match m.args.get(1) {
        Some(text) => text,
        None if name == root::API_KEY => {
            info!("Enter your Lanista API key: ");
            typed = utils::read_word();
            &typed
        }
        None => bail!("Say what {name} should be: lanista config set {name} <value>"),
    };
    let value = match name {
        root::API_KEY => Value::String(api_key(text)?),
        "verify" => Value::Bool(root::is_on(name, text)?),
        _ => Value::String(address(name, text)?),
    };
    let shown = match &value {
        Value::String(key) if name == root::API_KEY => hidden(key),
        Value::String(text) => without_password(text),
        _ => root::is_on(name, text)?.to_string(),
    };
    let path = file(m)?;
    change(&path, name, Some(&value))?;
    info!("{name} is now {shown} ({})", path.display());
    let variable = format!("LANISTA_{}", name.to_uppercase());
    if std::env::var(&variable).is_ok_and(|v| !v.is_empty()) {
        warn!("The environment variable {variable} is set too, and wins over the file");
    }
    if let ("url", Value::String(url)) = (name, &value) {
        if root::key_in_file(&root::load_config(&path)?).is_some() {
            outln!(
                "The API key in this file is used for this server from now on. Another one: lanista config set api_key"
            );
        } else if !root::has_api_key(url) {
            outln!("There is no API key for this server yet. Save it with: lanista apikey");
        }
    }
    Ok(())
}

fn unset(_: &mut Ctx, m: &Matches) -> Result<()> {
    let name = known(&m.args[0])?;
    let path = file(m)?;
    if path.is_file() {
        change(&path, name, None)?;
    }
    info!("{name} is not in {} any more", path.display());
    Ok(())
}

pub(super) fn change(path: &Path, name: &str, value: Option<&Value>) -> Result<()> {
    let old = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(file_error("open", path, &e)),
    };
    let new = edited(&old, name, value)
        .with_context(|| format!("cannot change {name} in {}", path.display()))?;
    if let Some(directory) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(directory).map_err(|e| file_error("create", directory, &e))?;
    }
    write_private_file(path, new.as_bytes()) // it can have an API key or a password
}

/// Changes only the line of this setting: people have comments in the file.
fn edited(old: &str, name: &str, value: Option<&Value>) -> Result<String> {
    let before = root::parse_config(old).context("the file is not valid, correct it by hand")?;
    let mut wanted = before;
    match value {
        Some(value) => wanted.insert(name.into(), value.clone()),
        None => wanted.remove(name),
    };
    if old.trim_start().starts_with('{') {
        return Ok(serde_json::to_string_pretty(&wanted)? + "\n");
    }
    let is_it = |line: &str| {
        line.split_once(':').is_some_and(|(key, _)| {
            key.trim_end()
                .trim_matches(['"', '\''])
                .eq_ignore_ascii_case(name)
        })
    };
    let mut line = match value {
        Some(value) => Some(format!(
            "{name}: {}",
            serde_yaml::to_string(value)?.trim_end()
        )),
        None => None,
    };
    let mut lines: Vec<String> = Vec::new();
    for old in old.lines() {
        if is_it(old) {
            lines.extend(line.take());
        } else {
            lines.push(old.into());
        }
    }
    lines.extend(line);
    let mut new = lines.join("\n");
    if !new.is_empty() {
        new.push('\n');
    }
    // A value over several lines, for example
    if root::parse_config(&new).ok() != Some(wanted) {
        bail!("the file has a form that this command does not know, change it by hand");
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (typed, full) in [
            ("203.0.113.5", "https://203.0.113.5:8080"),
            ("lab.example:9000", "https://lab.example:9000"),
            ("https://lab.example/", "https://lab.example"),
            ("[2001:db8::1]", "https://[2001:db8::1]:8080"),
        ] {
            assert_eq!(address("url", typed).unwrap(), full);
        }
        for wrong in ["", "a b", "https://", "ftp://lab.example"] {
            assert!(address("url", wrong).is_err(), "{wrong}");
        }
        assert!(address("proxy", "proxy.example:3128").is_err());
        assert!(address("proxy", "socks5://proxy.example:1080").is_ok());
        assert!(known("URL").is_ok() && known("range").is_err());
        assert_eq!(known("apikey").unwrap(), "api_key");
        assert_eq!(hidden("JD.secret"), "JD.***");
        assert_eq!(hidden("secret"), "***");
        for wrong in ["", "secret", ".x", "JD.", "JD.a b"] {
            assert!(api_key(wrong).is_err(), "{wrong}");
        }
        // Keys have characters that mean something in YAML
        let key = Value::String(api_key("JD._7G#x2:%u*l'F").unwrap());
        let new = edited("", "api_key", Some(&key)).unwrap();
        assert_eq!(root::parse_config(&new).unwrap()["api_key"], key);
    }

    #[test]
    fn only_one_line_changes() {
        let url = Value::String("https://new.example:8080".into());
        let old = "# my lab\nURL: https://old.example:8080\n\nproxy: http://p.example:1 # work\n";
        assert_eq!(
            edited(old, "url", Some(&url)).unwrap(),
            "# my lab\nurl: https://new.example:8080\n\nproxy: http://p.example:1 # work\n"
        );
        assert_eq!(
            edited(old, "proxy", None).unwrap(),
            "# my lab\nURL: https://old.example:8080\n\n"
        );
        assert_eq!(
            edited("# x", "verify", Some(&Value::Bool(true))).unwrap(),
            "# x\nverify: true\n"
        );
        assert_eq!(edited("url: x\n", "url", None).unwrap(), "");
        let json = edited("{\"verify\": true}", "url", Some(&url)).unwrap();
        assert_eq!(root::parse_config(&json).unwrap().len(), 2);
        let odd = Value::String("http://a:b #c@p.example:1".into());
        let new = edited("", "proxy", Some(&odd)).unwrap();
        assert_eq!(root::parse_config(&new).unwrap()["proxy"], odd);
        for broken in ["url: [", "url: >\n  https://old.example\n"] {
            assert!(edited(broken, "url", Some(&url)).is_err(), "{broken}");
        }
    }

    #[test]
    fn makes_the_file() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(".config/lanista/config.yml");
        change(&path, "verify", Some(&Value::Bool(true))).unwrap();
        change(
            &path,
            "url",
            Some(&Value::String("https://a.example".into())),
        )
        .unwrap();
        change(&path, "verify", Some(&Value::Bool(false))).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "verify: false\nurl: https://a.example\n");
    }
}
