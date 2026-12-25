//! The command line, read by the rules of Go's `flag` package: `-list` and `--list` are the same, values follow after a space or `=`.

use std::fmt::Write as _;

#[derive(Clone, Default)]
pub struct Options {
    pub list: bool,
    pub host: String,
    pub url: String,
    pub username: String,
    pub password: String,
    pub token: String,
    pub secret: String,
    pub pretty: bool,
    pub trust_invalid_certs: bool,
}

/// Ends the program: what to print on stderr, and the exit code.
#[derive(Debug, PartialEq)]
pub struct Stop {
    pub message: String,
    pub code: u8,
}

enum Field<'a> {
    Switch(&'a mut bool),
    Text(&'a mut String),
}

/// All options with their help texts, in the order in which they are shown.
const HELP: [(&str, &str); 9] = [
    ("host", "Get variables for a specific host"),
    ("list", "List all hosts"),
    ("password", "Proxmox Password"),
    ("pretty", "Pretty print JSON"),
    ("secret", "Proxmox API Secret"),
    ("token", "Proxmox API Token ID"),
    ("trust-invalid-certs", "Trust invalid certificates"),
    ("url", "Proxmox URL"),
    ("username", "Proxmox Username"),
];

/// Whether an environment variable says yes.
pub fn is_true(value: &str) -> bool {
    matches!(value.to_lowercase().as_str(), "true" | "1" | "yes")
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Some(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Some(false),
        _ => None,
    }
}

impl Options {
    /// The options without a command line.
    pub fn from_env(env: impl Fn(&str) -> String) -> Self {
        Self {
            url: env("PROXMOX_URL"),
            username: env("PROXMOX_USERNAME"),
            password: env("PROXMOX_PASSWORD"),
            token: env("PROXMOX_TOKEN"),
            secret: env("PROXMOX_SECRET"),
            trust_invalid_certs: is_true(&env("PROXMOX_INVALID_CERT")),
            ..Self::default()
        }
    }

    /// Reads the arguments after the program's name; `self` has the defaults.
    pub fn with_arguments(
        &self,
        program: &str,
        arguments: impl IntoIterator<Item = String>,
    ) -> Result<Self, Stop> {
        let wrong = |message: String| Stop {
            message: format!("{message}\n{}", self.usage(program)),
            code: 2,
        };
        let mut options = self.clone();
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let Some(name) = argument.strip_prefix('-').filter(|name| !name.is_empty()) else {
                break;
            };
            let name = name.strip_prefix('-').unwrap_or(name);
            if name.is_empty() {
                break;
            }
            if name.starts_with(['-', '=']) {
                return Err(wrong(format!("bad flag syntax: {argument}")));
            }
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (name, None),
            };
            match options.field(name) {
                Some(Field::Switch(switch)) => {
                    let value = value.unwrap_or_else(|| "true".into());
                    *switch = parse_bool(&value).ok_or_else(|| {
                        wrong(format!(
                            "invalid boolean value {value:?} for -{name}: parse error"
                        ))
                    })?;
                }
                Some(Field::Text(text)) => {
                    *text = value
                        .or_else(|| arguments.next())
                        .ok_or_else(|| wrong(format!("flag needs an argument: -{name}")))?;
                }
                None if matches!(name, "h" | "help") => {
                    return Err(Stop {
                        message: self.usage(program),
                        code: 0,
                    });
                }
                None => return Err(wrong(format!("flag provided but not defined: -{name}"))),
            }
        }
        Ok(options)
    }

    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        Some(match name {
            "list" => Field::Switch(&mut self.list),
            "host" => Field::Text(&mut self.host),
            "url" => Field::Text(&mut self.url),
            "username" => Field::Text(&mut self.username),
            "password" => Field::Text(&mut self.password),
            "token" => Field::Text(&mut self.token),
            "secret" => Field::Text(&mut self.secret),
            "pretty" => Field::Switch(&mut self.pretty),
            "trust-invalid-certs" => Field::Switch(&mut self.trust_invalid_certs),
            _ => return None,
        })
    }

    /// The help. The defaults come from the environment, so `self` has to be what [`Self::from_env`] gave.
    pub fn usage(&self, program: &str) -> String {
        let mut defaults = self.clone();
        let mut out = format!("Usage of {program}:\n");
        for (name, help) in HELP {
            let (kind, default) = match defaults.field(name) {
                Some(Field::Switch(true)) => ("", " (default true)".into()),
                Some(Field::Text(text)) if !text.is_empty() => {
                    // The help ends up in logs that others can read.
                    let hidden = matches!(name, "password" | "secret");
                    (
                        " string",
                        format!(" (default {:?})", if hidden { "***" } else { text }),
                    )
                }
                Some(Field::Text(_)) => (" string", String::new()),
                _ => ("", String::new()),
            };
            let _ = writeln!(out, "  -{name}{kind}\n    \t{help}{default}");
        }
        out
    }

    /// The API token, when both of its parts are there. It is preferred over the password.
    pub fn api_token(&self) -> Option<String> {
        (!self.token.is_empty() && !self.secret.is_empty())
            .then(|| format!("{}={}", self.token, self.secret))
    }

    pub fn complete(&self) -> bool {
        !self.url.is_empty()
            && !self.username.is_empty()
            && (!self.password.is_empty() || self.api_token().is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(arguments: &[&str]) -> Result<Options, Stop> {
        let defaults = Options {
            url: "https://pve:8006".into(),
            password: "hidden".into(),
            ..Options::default()
        };
        defaults.with_arguments("inv", arguments.iter().map(ToString::to_string))
    }

    #[test]
    fn env_true() {
        for value in ["true", "TRUE", "True", "1", "yes", "YES"] {
            assert!(is_true(value), "{value}");
        }
        for value in ["", "0", "no", "false", "truthy"] {
            assert!(!is_true(value), "{value}");
        }
    }

    #[test]
    fn go_flag_syntax() {
        let options = read(&[
            "--list",
            "-pretty=false",
            "--host",
            "a",
            "-url=https://b?c=d",
            "-username",
            "-x",
        ])
        .ok()
        .unwrap();
        assert!(options.list && !options.pretty);
        assert_eq!(
            (options.host, options.url, options.username),
            ("a".into(), "https://b?c=d".into(), "-x".into())
        );
        assert!(
            !read(&["x", "--list"]).ok().unwrap().list,
            "options end at the first other argument"
        );
        assert!(!read(&["--", "--list"]).ok().unwrap().list);
    }

    #[test]
    fn wrong_arguments() {
        for (argument, want) in [
            (
                "--nope",
                "flag provided but not defined: -nope\nUsage of inv:\n",
            ),
            ("--host", "flag needs an argument: -host\nUsage of inv:\n"),
            (
                "--list=x",
                "invalid boolean value \"x\" for -list: parse error\nUsage of inv:\n",
            ),
            ("---list", "bad flag syntax: ---list\nUsage of inv:\n"),
        ] {
            let stop = read(&[argument]).err().unwrap();
            assert!(stop.message.starts_with(want), "{}", stop.message);
            assert_eq!(stop.code, 2);
        }
        let stop = read(&["-h"]).err().unwrap();
        assert_eq!(stop.code, 0);
        assert!(
            stop.message
                .contains("  -url string\n    \tProxmox URL (default \"https://pve:8006\")\n")
        );
        assert!(!stop.message.contains("hidden"));
    }

    #[test]
    fn credentials() {
        let mut options = Options {
            url: "u".into(),
            username: "n".into(),
            token: "t".into(),
            ..Options::default()
        };
        assert!(!options.complete());
        options.secret = "s".into();
        assert!(options.complete());
        assert_eq!(options.api_token().as_deref(), Some("t=s"));
        options.token.clear();
        assert!(!options.complete());
        options.password = "p".into();
        assert!(options.complete() && options.api_token().is_none());
    }
}
