//! The arguments of the program. They follow the rules of Go's `flag` package, because an older version starts the new
//! one: `-update` is the same as `--update`, `--check=false` works, and flags end at the first other argument.

use std::fmt::Write as _;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Options {
    pub update: bool,
    pub upgrade: bool,
    pub upgrade_check: bool,
    pub upgrade_to: String,
    /// A folder
    pub backup: String,
    /// A folder, or `off`
    pub backup_daily: String,
    /// A file
    pub restore: String,
    pub version: bool,
    pub help: bool,
    pub no_prompt: bool,
    pub no_dep_update: bool,
    /// Only for the playbooks of the installation, so not in the help text
    pub set_permissions: bool,
    pub debug: bool,
    /// The first argument that is not a flag. Only read with `--no-prompt`.
    pub node_name: Option<String>,
}

enum Target<'a> {
    Switch(&'a mut bool),
    Text(&'a mut String),
}

/// Name and description of every flag, in the order of the help text.
const FLAGS: [(&str, &str); 14] = [
    (
        "backup",
        "make a backup of Lanista, without the VMs, in this folder",
    ),
    (
        "backup-daily",
        "make a backup in this folder every day, or \"off\"",
    ),
    (
        "check",
        "with --upgrade: only tell whether there is a newer release",
    ),
    (
        "debug",
        "enable debug mode (can also be set with the LANISTA_DEBUG environment variable)",
    ),
    ("h", "display help information"),
    ("help", "display help information"),
    ("no-dep-update", "skip the dependency update check"),
    (
        "no-prompt",
        "run the installer without prompting for confirmation",
    ),
    (
        "restore",
        "put back this backup, on the same server or on a new one with Lanista",
    ),
    (
        "to",
        "with --upgrade: install this release, for example v0.7.0, instead of the newest",
    ),
    (
        "update",
        "update the Lanista install with this binary and embedded files and restart the Lanista services",
    ),
    (
        "upgrade",
        "download the newest release and install it; goes back if it does not work",
    ),
    ("v", "print the version of this Lanista server"),
    ("version", "print the version of this Lanista server"),
];

impl Options {
    fn target(&mut self, name: &str) -> Option<Target<'_>> {
        Some(Target::Switch(match name {
            "backup" => return Some(Target::Text(&mut self.backup)),
            "backup-daily" => return Some(Target::Text(&mut self.backup_daily)),
            "restore" => return Some(Target::Text(&mut self.restore)),
            "check" => &mut self.upgrade_check,
            "debug" => &mut self.debug,
            "h" | "help" => &mut self.help,
            "no-dep-update" => &mut self.no_dep_update,
            "no-prompt" => &mut self.no_prompt,
            "set-permissions" => &mut self.set_permissions,
            "to" => return Some(Target::Text(&mut self.upgrade_to)),
            "update" => &mut self.update,
            "upgrade" => &mut self.upgrade,
            "v" | "version" => &mut self.version,
            _ => return None,
        }))
    }

    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg.len() < 2 || !arg.starts_with('-') {
                options.node_name = Some(arg);
                break;
            }
            if arg == "--" {
                options.node_name = args.next();
                break;
            }
            let flag = arg.strip_prefix("--").unwrap_or(&arg[1..]);
            if flag.starts_with(['-', '=']) {
                return Err(format!("bad flag syntax: {arg}"));
            }
            let (name, value) = match flag.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (flag, None),
            };
            match options.target(name) {
                None => return Err(format!("flag provided but not defined: -{name}")),
                Some(Target::Switch(switch)) => {
                    *switch = match value {
                        None | Some("1" | "t" | "T" | "true" | "TRUE" | "True") => true,
                        Some("0" | "f" | "F" | "false" | "FALSE" | "False") => false,
                        Some(value) => {
                            return Err(format!(
                                "invalid boolean value {value:?} for -{name}: parse error"
                            ));
                        }
                    }
                }
                Some(Target::Text(text)) => {
                    *text = match value {
                        Some(value) => value.to_owned(),
                        None => args
                            .next()
                            .ok_or_else(|| format!("flag needs an argument: -{name}"))?,
                    };
                    // An unset variable in a script must not start something else
                    if text.is_empty() {
                        return Err(format!("flag needs an argument: -{name}"));
                    }
                }
            }
        }
        Ok(options)
    }
}

pub fn help() -> String {
    let mut text = String::from(
        "
Lanista is a project to enable teams to quickly and
safely deploy test environments (ranges) to test tools and
techniques against representative virtual machines.
Free software under the AGPL-3.0. Source code: https://github.com/haha150/lanista

When run without arguments, Lanista will check for an existing
install at /opt/lanista and prompt the user to install Lanista
if an existing install is not found.

When run with --no-prompt an optional node name can be provided as an
argument to set the proxmox node name in the configuration file.

Usage:
    lanista-server
    lanista-server --no-prompt [nodename]
    lanista-server --upgrade [--check] [--to version]
    lanista-server --update
    lanista-server --backup folder
    lanista-server --backup-daily folder|off
    lanista-server --restore file [--no-prompt]

Flags:
",
    );
    for (name, description) in FLAGS {
        let value = match name {
            "to" => " string",
            "backup" | "backup-daily" => " folder",
            "restore" => " file",
            _ => "",
        };
        let gap = if name.len() == 1 { "\t" } else { "\n    \t" };
        let _ = writeln!(text, "  -{name}{value}{gap}{description}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Options, String> {
        Options::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn flags() {
        assert_eq!(parse("").unwrap(), Options::default());
        for line in ["--update", "-update", "--update=true", "--update=1"] {
            assert!(parse(line).unwrap().update, "{line}");
        }
        assert!(!parse("--update --update=false").unwrap().update);
        for line in ["-v", "--v", "-version", "--version"] {
            assert!(parse(line).unwrap().version, "{line}");
        }
        for line in [
            "--upgrade --to v0.7.0 --check",
            "-check -to=v0.7.0 -upgrade",
        ] {
            let options = parse(line).unwrap();
            assert!(options.upgrade && options.upgrade_check, "{line}");
            assert_eq!(options.upgrade_to, "v0.7.0");
        }
    }

    #[test]
    fn node_name() {
        let options = parse("--no-prompt lab1 --debug").unwrap();
        assert!(
            options.no_prompt && !options.debug,
            "flags end at the first argument"
        );
        assert_eq!(options.node_name.as_deref(), Some("lab1"));
        assert_eq!(
            parse("--no-prompt -- -x").unwrap().node_name.as_deref(),
            Some("-x")
        );
        assert_eq!(parse("--no-prompt").unwrap().node_name, None);
    }

    #[test]
    fn errors() {
        for (line, want) in [
            ("--bogus", "flag provided but not defined: -bogus"),
            ("---x", "bad flag syntax: ---x"),
            ("--=x", "bad flag syntax: --=x"),
            ("--to", "flag needs an argument: -to"),
            (
                "--check=x",
                "invalid boolean value \"x\" for -check: parse error",
            ),
        ] {
            assert_eq!(parse(line).unwrap_err(), want);
        }
    }

    #[test]
    fn help_has_every_flag() {
        let text = help();
        for (name, _) in FLAGS {
            assert!(Options::default().target(name).is_some(), "{name}");
            assert!(text.contains(&format!("\n  -{name}")), "{name}");
        }
        assert!(
            text.contains("\n  -h\tdisplay")
                && text.contains("\n  -to string\n    \twith --upgrade")
        );
    }
}
