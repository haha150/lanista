//! The `lanista` command itself: global flags, configuration, and running what was asked for.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde_yaml::Value;

use crate::cli::{Command, Flag, Matches, UsageError, find};
use crate::rest::{Client, Rejected, without_password};
use crate::{cmd, completion, debug, keyring, log, out, utils};

pub const API_BASE_PATH: &str = "/api/v2";
/// Its name in the config file.
pub const API_KEY: &str = "api_key";
const KEYRING_SERVICE: &str = "lanista-api";

const ABOUT: &str = "Lanista is a CLI application to control a Lanista server
This application can manage users as well as ranges.

Lanista is a project to enable teams to quickly and
safely deploy test environments (ranges) to test tools and
techniques against representative virtual machines.

Free software under the AGPL-3.0. Source code: https://github.com/haha150/lanista";

/// The version, set when building a release.
pub fn version() -> &'static str {
    option_env!("LANISTA_VERSION").unwrap_or("dev")
}

/// The version with the commit it was built from.
pub fn full_version() -> String {
    format!(
        "{}+{}",
        version(),
        option_env!("LANISTA_COMMIT").unwrap_or("unknown")
    )
}

/// Ends the program with this exit code. Whatever there was to say has been said.
#[derive(Debug)]
pub struct Exit(pub i32);

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exit code {}", self.0)
    }
}

impl std::error::Error for Exit {}

/// The settings of this run, which every command gets.
#[derive(Debug, Default)]
pub struct Ctx {
    pub url: String,
    pub proxy: String,
    pub verify: bool,
    pub json: bool,
    /// --user: act as this user. Empty: as the owner of the API key.
    pub user: String,
    /// --range. Empty: the default range.
    pub range: String,
    pub api_key: String,
    /// It comes from the config file, which wins over the keyring.
    pub key_in_file: bool,
    /// The server did only a part of what was asked: the command prints its result, and then exits with code 1.
    pub partial_failure: bool,
}

impl Ctx {
    pub fn client(&self) -> Result<Client> {
        Client::new(&self.url, &self.api_key, &self.proxy, self.verify)
    }

    /// The address of an API call, with the selected range and user.
    pub fn path(&self, path: &str) -> String {
        let mut full = format!("{API_BASE_PATH}{path}");
        for (name, value) in [("rangeID", &self.range), ("userID", &self.user)] {
            if !value.is_empty() {
                full = utils::with_param(&full, name, value);
            }
        }
        full
    }

    /// The user the command is for: --user, or the owner of the API key.
    pub fn acting_user(&self) -> &str {
        if self.user.is_empty() {
            self.api_key.split('.').next().unwrap_or_default()
        } else {
            &self.user
        }
    }

    /// Ends the command when the request failed (the reason has been printed), or after printing the answer with --json.
    pub fn finish(&mut self, answer: Result<Vec<u8>>) -> Result<Vec<u8>> {
        let body = answer.map_err(|e| {
            if e.is::<Rejected>() {
                anyhow!("Request failed")
            } else {
                e
            }
        })?;
        self.partial_failure |= utils::has_errors(&body);
        if self.json {
            print_json(&body);
            return Err(Exit(i32::from(self.partial_failure)).into());
        }
        Ok(body)
    }

    /// For commands that need more than one request: leaves printing with --json to them.
    pub fn quietly<T>(&mut self, requests: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let json = std::mem::take(&mut self.json);
        let result = requests(self);
        self.json = json;
        result
    }

    /// The answer of a request whose failure has been explained enough. With --json, prints it, and returns None.
    pub fn show(&mut self, body: Vec<u8>) -> Option<Vec<u8>> {
        if !self.json {
            return Some(body);
        }
        print_json(&body);
        None
    }

    // One request for the selected range and user, finished as above

    pub fn get(&mut self, path: &str) -> Result<Vec<u8>> {
        let answer = self.client()?.get(&self.path(path));
        self.finish(answer)
    }

    pub fn post(&mut self, path: &str, body: &impl serde::Serialize) -> Result<Vec<u8>> {
        let answer = self.client()?.post(&self.path(path), body);
        self.finish(answer)
    }

    /// A POST or PUT without a body.
    pub fn send_empty(&mut self, method: &str, path: &str) -> Result<Vec<u8>> {
        let answer = self.client()?.send_empty(method, &self.path(path));
        self.finish(answer)
    }

    pub fn put(&mut self, path: &str, body: &impl serde::Serialize) -> Result<Vec<u8>> {
        let answer = self.client()?.put(&self.path(path), body);
        self.finish(answer)
    }

    pub fn delete(&mut self, path: &str) -> Result<Vec<u8>> {
        let answer = self.client()?.delete(&self.path(path));
        self.finish(answer)
    }
}

fn print_json(body: &[u8]) {
    log::stdout(&[body, b"\n"].concat());
}

/// The whole command tree.
pub fn command() -> Command {
    let mut root = Command::new("lanista", "An application to control Lanista")
        .long(format!("Lanista client {}\n\n{ABOUT}", full_version()))
        .flags([
            Flag::str(
                "config",
                "config file (default is $HOME/.config/lanista/config.yml)",
            ),
            Flag::bool("verbose", "verbose client output"),
            Flag::str("url", "Server Host URL").default("https://198.51.100.1:8080"),
            Flag::str("proxy", "HTTP(S) Proxy URL"),
            Flag::bool(
                "verify",
                "verify the HTTPS certificate of the Lanista server",
            ),
            Flag::bool("json", "format output as json"),
            Flag::str(
                "user",
                "A user ID to impersonate (only available to admins)",
            )
            .short('u'),
            Flag::str(
                "range",
                "A range ID to operate on (uses default range if not specified)",
            )
            .short('r'),
        ]);
    cmd::register(&mut root);
    root.add(completion::command());
    root.add_examples("");
    root
}

/// Runs the command line and returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let mut root = command();
    if args.iter().any(|arg| arg.starts_with("__complete")) {
        root.add(completion::request_command());
    }
    let (found, rest) = match find(&root, args) {
        Ok(found) => found,
        Err(e) => {
            print_error(&format!(
                "Error: {e}\nRun 'lanista --help' for usage.\nError: {e}\n"
            ));
            return 1;
        }
    };
    let wrong = |text: &str| {
        print_error(&format!(
            "Error: {text}\n{}\nError: {text}\n",
            found.usage()
        ));
        1
    };
    if completion::is_request(&found) {
        return exit_code(completion::complete(&root, args));
    }
    let matches = match found.parse(&rest) {
        Ok(matches) => matches,
        Err(text) => return wrong(&text),
    };
    let Some(action) = found.action().filter(|_| !matches.bool("help")) else {
        out!("{}", found.help());
        return 0;
    };
    // A command can have a flag of its own with the name of a global one
    let config_file = found
        .global_flags()
        .iter()
        .any(|f| f.name() == "config")
        .then(|| matches.str("config"));
    let mut ctx = if found.full_name().starts_with("lanista config") {
        // Must also work without an API key, and when a wrong value has to be corrected
        log::set_verbose(matches.bool("verbose"));
        Ctx {
            json: matches.bool("json"),
            ..Ctx::default()
        }
    } else {
        match read_config(&matches, config_file.unwrap_or_default()) {
            Ok(ctx) => ctx,
            Err(e) => return exit_code(Err(e)),
        }
    };
    if let Err(UsageError::Unknown(text) | UsageError::Wrong(text)) = found.check_args(&matches) {
        return wrong(&text);
    }
    let code = exit_code(action(&mut ctx, &matches));
    warn_of_other_version(args);
    if code == 0 && ctx.partial_failure {
        1
    } else {
        code
    }
}

/// For people at a terminal, not for scripts. `version` and `update` say it themselves.
fn warn_of_other_version(args: &[String]) {
    let says_it = args
        .iter()
        .any(|arg| ["version", "update", "upgrade"].contains(&arg.as_str()));
    if says_it || !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        return;
    }
    if let Some(note) = crate::rest::SERVER_VERSION
        .get()
        .and_then(|server| crate::cmd::other_version(version(), server))
    {
        crate::warn!("{note}");
    }
}

fn print_error(text: &str) {
    let _ = std::io::stderr().write_all(text.as_bytes());
}

fn exit_code(result: Result<()>) -> i32 {
    let Err(e) = result else { return 0 };
    if let Some(Exit(code)) = e.downcast_ref() {
        return *code;
    }
    if !e.is::<Rejected>() {
        log::write("FATAL", log::RED, file!(), line!(), &format!("{e:#}"));
    }
    1
}

/// Flags win over the environment, the environment over the config file.
pub(crate) fn setting(
    name: &str,
    matches: &Matches,
    env: impl Fn(&str) -> Option<String>,
    file: &BTreeMap<String, Value>,
) -> Result<String> {
    if matches.changed(name) {
        return Ok(matches.str(name).to_owned());
    }
    if let Some(value) =
        env(&format!("LANISTA_{}", name.to_uppercase())).filter(|value| !value.is_empty())
    {
        return Ok(value);
    }
    Ok(match file.get(name) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(on)) => on.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        None | Some(Value::Null) => matches.str(name).to_owned(),
        Some(_) => bail!("wrong value of {name} in the config file: it must be a single value"),
    })
}

/// Also takes the words of YAML 1.1. Anything else is an error: a typo must not turn the check of certificates off.
pub(crate) fn is_on(name: &str, text: &str) -> Result<bool> {
    match text.to_lowercase().as_str() {
        "true" | "t" | "yes" | "y" | "on" => Ok(true),
        "" | "false" | "f" | "no" | "n" | "off" => Ok(false),
        number => match number.parse::<i64>() {
            Ok(number) => Ok(number != 0),
            Err(_) => bail!("wrong value of {name}: {text:?} is neither true nor false"),
        },
    }
}

/// Finds the config file: the one that was asked for, or the one in the home directory.
pub(crate) fn config_file(asked: &str, home: &Path) -> Option<PathBuf> {
    if !asked.is_empty() {
        return Some(PathBuf::from(asked));
    }
    let names = ["config.json", "config.yaml", "config.yml", "config"];
    names
        .iter()
        .map(|name| home.join(".config").join("lanista").join(name))
        .find(|path| path.is_file())
}

pub(crate) fn parse_config(text: &str) -> Result<BTreeMap<String, Value>> {
    let values: Option<BTreeMap<String, Value>> = serde_yaml::from_str(text)?; // none in an empty file
    Ok(values
        .unwrap_or_default()
        .into_iter()
        .map(|(name, value)| (name.to_lowercase(), value))
        .collect())
}

pub(crate) fn load_config(path: &Path) -> Result<BTreeMap<String, Value>> {
    let text = utils::read_file(path)?;
    std::str::from_utf8(&text)
        .map_err(Into::into)
        .and_then(parse_config)
        .with_context(|| format!("cannot use the config file {}", path.display()))
}

fn read_config(matches: &Matches, asked: &str) -> Result<Ctx> {
    log::set_verbose(matches.bool("verbose"));
    let home = std::env::home_dir().context("$HOME is not defined")?;
    let file = match config_file(asked, &home) {
        Some(path) => {
            debug!("Using config file: {}", path.display());
            load_config(&path)?
        }
        None => {
            debug!("No config file found - using defaults");
            BTreeMap::new()
        }
    };
    let get = |name: &str| setting(name, matches, |name| std::env::var(name).ok(), &file);
    let mut ctx = Ctx {
        url: get("url")?,
        proxy: get("proxy")?,
        verify: is_on("verify", &get("verify")?)?,
        json: matches.bool("json"),
        user: matches.str("user").to_owned(),
        range: matches.str("range").to_owned(),
        ..Ctx::default()
    };
    debug!("--- Configuration from cli and read from file ---");
    for name in ["json", "proxy", "url", "user", "verbose", "verify"] {
        debug!("\t{name} = {}", without_password(&get(name)?));
    }
    debug!("---");

    let url_asked =
        matches.changed("url") || std::env::var("LANISTA_URL").is_ok_and(|url| !url.is_empty());
    // The keyring last: a server without a desktop, or a session over SSH, has none
    if let Some(key) = std::env::var("LANISTA_API_KEY")
        .ok()
        .filter(|key| !key.is_empty())
    {
        ctx.api_key = key;
    } else if let Some(key) = key_for(&ctx.url, url_asked, &file) {
        ctx.api_key = key;
        ctx.key_in_file = true;
    } else {
        match keyring::get(KEYRING_SERVICE, &ctx.url) {
            Ok(key) => ctx.api_key = key,
            Err(e) => {
                debug!("Cannot read the system keyring: {e}");
                let line: String = std::env::args_os()
                    .skip(1)
                    .map(|arg| format!(" {}", arg.to_string_lossy()))
                    .collect();
                if ![
                    " apikey",
                    " version",
                    " completion",
                    " __complete",
                    " update client",
                    " signup", // the link says which server, and there is no key yet
                ]
                .iter()
                .any(|c| line.contains(c))
                {
                    bail!(
                        "No API key found in system keyring for {}.\nSet one using the `apikey` command.\
                         \nWithout a keyring, use `lanista config set api_key` or the LANISTA_API_KEY env variable.",
                        ctx.url
                    );
                }
            }
        }
    }
    match ctx.api_key.split_once('.') {
        Some((user, _)) if ctx.api_key.len() > 4 => debug!("Got API key: {user}.***REDACTED***"),
        _ => debug!("No API key loaded from system keyring"),
    }
    Ok(ctx)
}

/// For the server at this address.
pub fn has_api_key(url: &str) -> bool {
    std::env::var("LANISTA_API_KEY").is_ok_and(|key| !key.is_empty())
        || keyring::get(KEYRING_SERVICE, url).is_ok()
}

/// The API key in the config file.
pub fn key_in_file(file: &BTreeMap<String, Value>) -> Option<String> {
    let key = file.get(API_KEY)?.as_str()?.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

/// The key in the file is for the server in the same file: another one, from --url or LANISTA_URL, must not get it.
fn key_for(url: &str, asked: bool, file: &BTreeMap<String, Value>) -> Option<String> {
    let same = match file.get("url").and_then(Value::as_str) {
        Some(own) => own.trim_end_matches('/') == url.trim_end_matches('/'),
        None => !asked,
    };
    key_in_file(file).filter(|_| same)
}

pub fn store_api_key(ctx: &Ctx) -> Result<()> {
    keyring::set(KEYRING_SERVICE, &ctx.url, &ctx.api_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_settings() {
        let config = "url: https://config.example:8080\nproxy: http://config-proxy.example:3128\nverify: true\n";
        let env = [
            ("LANISTA_URL", "https://env.example:8080"),
            ("LANISTA_PROXY", "http://env-proxy.example:3128"),
            ("LANISTA_VERIFY", "false"),
        ];
        let flags =
            "--url https://flag.example:8080 --proxy http://flag-proxy.example:3128 --verify=true";
        for (name, config, env, flags, want) in [
            (
                "defaults",
                "{}",
                &[][..],
                "",
                ("https://198.51.100.1:8080", "", false),
            ),
            (
                "config file",
                config,
                &[],
                "",
                (
                    "https://config.example:8080",
                    "http://config-proxy.example:3128",
                    true,
                ),
            ),
            (
                "other forms",
                "URL: https://x\nverify: 1",
                &[],
                "",
                ("https://x", "", true),
            ),
            (
                "environment",
                config,
                &env,
                "",
                (
                    "https://env.example:8080",
                    "http://env-proxy.example:3128",
                    false,
                ),
            ),
            (
                "empty environment",
                config,
                &[("LANISTA_URL", "")],
                "",
                (
                    "https://config.example:8080",
                    "http://config-proxy.example:3128",
                    true,
                ),
            ),
            (
                "flags",
                config,
                &env,
                flags,
                (
                    "https://flag.example:8080",
                    "http://flag-proxy.example:3128",
                    true,
                ),
            ),
        ] {
            let root = command();
            let (found, rest) = find(
                &root,
                &flags
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            let matches = found.parse(&rest).unwrap();
            let file = parse_config(config).unwrap();
            let get = |key: &str| {
                setting(
                    key,
                    &matches,
                    |k| env.iter().find(|e| e.0 == k).map(|e| e.1.to_owned()),
                    &file,
                )
                .unwrap()
            };
            assert_eq!(
                (
                    get("url").as_str(),
                    get("proxy").as_str(),
                    is_on("verify", &get("verify")).unwrap()
                ),
                want,
                "{name}"
            );
        }
    }

    #[test]
    fn wrong_settings_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let load = |text: &[u8]| {
            std::fs::write(&path, text).unwrap();
            load_config(&path)
        };
        assert!(load(b"").unwrap().is_empty() && load(b"# only this\n").unwrap().is_empty());
        for wrong in [&b"verify: true\nurl: [x"[..], b"just text", b"url: \xff"] {
            let error = load(wrong).unwrap_err().to_string();
            assert!(error.contains("config.yml"), "{error}");
        }
        assert!(load_config(&dir.path().join("none")).is_err());
        for (on, words) in [
            (true, ["true", "TRUE", "t", "1", "2", "yes", "on"]),
            (false, ["false", "False", "f", "0", "", "no", "off"]),
        ] {
            for word in words {
                assert_eq!(is_on("verify", word).unwrap(), on, "{word}");
            }
        }
        assert!(is_on("verify", "ture").is_err());
        let root = command();
        let matches = find(&root, &[]).unwrap().0.parse(&[]).unwrap();
        let file = parse_config("verify: [true]\nproxy:\n").unwrap();
        let get = |name| setting(name, &matches, |_| None, &file);
        assert!(get("verify").is_err());
        assert_eq!(get("proxy").unwrap(), "");
    }

    #[test]
    fn exit_codes() {
        assert_eq!(exit_code(Ok(())), 0);
        assert_eq!(exit_code(Err(Exit(3).into())), 3);
        assert_eq!(exit_code(Err(anyhow::anyhow!("end"))), 1);
    }

    #[test]
    fn paths() {
        let mut ctx = Ctx {
            api_key: "JD.secret".into(),
            ..Ctx::default()
        };
        assert_eq!(
            (ctx.path("/range").as_str(), ctx.acting_user()),
            ("/api/v2/range", "JD")
        );
        ctx.user = "AB".into();
        assert_eq!(
            (ctx.path("/range").as_str(), ctx.acting_user()),
            ("/api/v2/range?userID=AB", "AB")
        );
        ctx.range = "R 1".into();
        assert_eq!(
            ctx.path("/range?x=1"),
            "/api/v2/range?x=1&rangeID=R%201&userID=AB"
        );
    }

    #[test]
    fn a_key_in_the_file_is_for_its_server() {
        let file = parse_config("url: https://a.example:8080\napi_key: JD.x\n").unwrap();
        let key = Some("JD.x".to_owned());
        assert_eq!(key_for("https://a.example:8080/", true, &file), key);
        assert_eq!(key_for("https://b.example:8080", true, &file), None);
        let file = parse_config("api_key: JD.x\n").unwrap();
        assert_eq!(key_for("https://198.51.100.1:8080", false, &file), key);
        assert_eq!(key_for("https://b.example:8080", true, &file), None);
        assert_eq!(key_in_file(&parse_config("api_key:\n").unwrap()), None);
    }

    #[test]
    fn finds_the_config_file() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".config/lanista");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(config_file("", home.path()), None);
        std::fs::write(dir.join("config.yml"), "").unwrap();
        assert_eq!(config_file("", home.path()), Some(dir.join("config.yml")));
        assert_eq!(config_file("/x.yml", home.path()), Some("/x.yml".into()));
    }
}
