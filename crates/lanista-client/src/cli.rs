//! The command tree: which commands and flags there are, finding the one that is meant, and its help.
//!
//! clap reads the flags. Finding the command, the help pages and the texts of errors are done here, because scripts,
//! the documentation and people's habits rely on the form they had in the Go version (cobra).

use std::collections::HashMap;
use std::fmt;

use anyhow::Result;
use clap::error::{ContextKind, ContextValue, ErrorKind};

use crate::root::Ctx;

pub type Run = fn(&mut Ctx, &Matches) -> Result<()>;

/// How many arguments a command takes.
#[derive(Clone, Copy)]
pub enum Args {
    /// Any number. The top command and commands that only have subcommands leave it at this.
    Any,
    None,
    Exact(usize),
    AtLeast(usize),
    AtMost(usize),
    Between(usize, usize),
    /// Gets the flags and arguments, and returns the text of the error.
    Custom(fn(&Matches) -> Result<(), String>),
}

impl Args {
    fn check(self, path: &str, matches: &Matches) -> Result<(), String> {
        let args = &matches.args;
        let n = args.len();
        match self {
            Args::Any => Ok(()),
            Args::None if n > 0 => Err(format!(
                "unknown command {} for {}",
                quote(&args[0]),
                quote(path)
            )),
            Args::Exact(want) if n != want => Err(format!("accepts {want} arg(s), received {n}")),
            Args::AtLeast(min) if n < min => {
                Err(format!("requires at least {min} arg(s), only received {n}"))
            }
            Args::AtMost(max) if n > max => {
                Err(format!("accepts at most {max} arg(s), received {n}"))
            }
            Args::Between(min, max) if n < min || n > max => Err(format!(
                "accepts between {min} and {max} arg(s), received {n}"
            )),
            Args::Custom(check) => check(matches),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Str,
    Int,
    Bool,
    /// Can be given more than once; each value may hold several, separated by commas.
    Slice,
    /// Can be given more than once; values are taken as they are.
    Array,
    /// Like Slice, but without quotes: spaces around a value and empty values are left out.
    Names,
}

#[derive(Clone)]
pub struct Flag {
    name: &'static str,
    short: Option<char>,
    kind: Kind,
    default: &'static str,
    usage: &'static str,
    required: bool,
}

impl Flag {
    const fn new(kind: Kind, name: &'static str, usage: &'static str) -> Self {
        Flag {
            name,
            short: None,
            kind,
            default: "",
            usage,
            required: false,
        }
    }
    pub const fn str(name: &'static str, usage: &'static str) -> Self {
        Self::new(Kind::Str, name, usage)
    }
    pub const fn int(name: &'static str, usage: &'static str) -> Self {
        Self::new(Kind::Int, name, usage).default("0")
    }
    pub const fn bool(name: &'static str, usage: &'static str) -> Self {
        Self::new(Kind::Bool, name, usage).default("false")
    }
    pub const fn slice(name: &'static str, usage: &'static str) -> Self {
        Self::new(Kind::Slice, name, usage)
    }
    pub const fn array(name: &'static str, usage: &'static str) -> Self {
        Self::new(Kind::Array, name, usage)
    }
    pub const fn names(name: &'static str, usage: &'static str) -> Self {
        Self::new(Kind::Names, name, usage)
    }
    pub const fn short(mut self, short: char) -> Self {
        self.short = Some(short);
        self
    }
    pub const fn default(mut self, default: &'static str) -> Self {
        self.default = default;
        self
    }
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// The name of the value and the text, for the help page. A word in backquotes in the text is the name.
    fn describe(&self) -> (String, String) {
        let mut parts = self.usage.splitn(3, '`');
        if let (Some(before), Some(name), Some(after)) = (parts.next(), parts.next(), parts.next())
        {
            return (name.to_owned(), format!("{before}{name}{after}"));
        }
        let name = match self.kind {
            Kind::Str => "string",
            Kind::Int => "int",
            Kind::Bool => "",
            Kind::Slice => "strings",
            Kind::Array => "stringArray",
            Kind::Names => "stringSliceCSV",
        };
        (name.to_owned(), self.usage.to_owned())
    }

    fn default_note(&self) -> String {
        match (self.kind, self.default) {
            (_, "") | (Kind::Int, "0") | (Kind::Bool, "false") => String::new(),
            (Kind::Str, default) => format!(" (default {})", quote(default)),
            (_, default) => format!(" (default {default})"),
        }
    }

    /// The values that one use of the flag gives, or what is wrong with it.
    fn values(&self, raw: &str) -> Result<Vec<String>, String> {
        let parsed = match self.kind {
            Kind::Str | Kind::Array => Ok(vec![raw.to_owned()]),
            Kind::Int => parse_int(raw).map(|n| vec![n.to_string()]),
            Kind::Bool => parse_bool(raw).map(|b| vec![b.to_string()]),
            Kind::Slice => split_csv(raw),
            Kind::Names => Ok(crate::utils::parse_names(raw)),
        };
        parsed.map_err(|cause| {
            let name = match self.short {
                Some(short) => format!("-{short}, --{}", self.name),
                None => format!("--{}", self.name),
            };
            format!(
                "invalid argument {} for {} flag: {cause}",
                quote(raw),
                quote(&name)
            )
        })
    }

    fn to_clap(&self) -> clap::Arg {
        let flag = self.clone();
        let mut arg = clap::Arg::new(self.name)
            .long(self.name)
            .action(clap::ArgAction::Append)
            .allow_hyphen_values(true)
            .value_parser(move |raw: &str| flag.values(raw));
        if let Some(short) = self.short {
            arg = arg.short(short);
        }
        if self.kind == Kind::Bool {
            arg = arg
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("true");
        }
        arg
    }
}

/// The flags and arguments a command was called with.
#[derive(Default)]
pub struct Matches {
    flags: HashMap<&'static str, (bool, Vec<String>)>,
    pub args: Vec<String>,
}

impl Matches {
    fn values(&self, name: &str) -> &(bool, Vec<String>) {
        self.flags
            .get(name)
            .unwrap_or_else(|| panic!("this command does not declare --{name}"))
    }
    /// Whether the flag was given at all, even with its default value.
    pub fn changed(&self, name: &str) -> bool {
        self.values(name).0
    }
    pub fn str(&self, name: &str) -> &str {
        self.values(name).1.last().map_or("", String::as_str)
    }
    pub fn bool(&self, name: &str) -> bool {
        self.str(name) == "true"
    }
    pub fn int(&self, name: &str) -> i64 {
        self.str(name).parse().unwrap_or(0)
    }
    /// All values of a flag that can be given more than once.
    pub fn list(&self, name: &str) -> &[String] {
        &self.values(name).1
    }
}

pub struct Command {
    usage: &'static str,
    short: &'static str,
    long: String,
    example: &'static str,
    aliases: &'static [&'static str],
    args: Args,
    flags: Vec<Flag>,
    run: Option<Run>,
    hidden: bool,
    /// Leaves "[flags]" out of the usage line.
    bare_usage: bool,
    /// Lists the flags as they were added, not by name.
    keep_order: bool,
    subs: Vec<Command>,
}

impl Command {
    /// `usage` starts with the name: `"add <name> [file]"`.
    pub fn new(usage: &'static str, short: &'static str) -> Self {
        Command {
            usage,
            short,
            long: String::new(),
            example: "",
            aliases: &[],
            args: Args::Any,
            flags: vec![],
            run: None,
            hidden: false,
            bare_usage: false,
            keep_order: false,
            subs: vec![],
        }
    }
    pub fn long(mut self, text: impl Into<String>) -> Self {
        self.long = text.into();
        self
    }
    pub fn example(mut self, text: &'static str) -> Self {
        self.example = text;
        self
    }
    pub fn aliases(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }
    pub fn args(mut self, args: Args) -> Self {
        self.args = args;
        self
    }
    pub fn flag(mut self, flag: Flag) -> Self {
        self.flags.push(flag);
        self
    }
    pub fn flags(mut self, flags: impl IntoIterator<Item = Flag>) -> Self {
        self.flags.extend(flags);
        self
    }
    /// What the command does. One without it only shows its help.
    pub fn run(mut self, run: Run) -> Self {
        self.run = Some(run);
        self
    }
    pub fn sub(mut self, command: Command) -> Self {
        self.add(command);
        self
    }
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
    pub fn bare_usage(mut self) -> Self {
        self.bare_usage = true;
        self
    }

    pub fn keep_flag_order(mut self) -> Self {
        self.keep_order = true;
        self
    }

    pub fn add(&mut self, command: Command) {
        debug_assert!(
            self.sub_named(command.name()).is_none(),
            "{} is there twice",
            command.usage
        );
        self.subs.push(command);
    }

    /// A command of the tree, to add subcommands to: `root.at(&["range", "config"])`.
    pub fn at(&mut self, path: &[&str]) -> &mut Command {
        path.iter().fold(self, |command, name| {
            command
                .subs
                .iter_mut()
                .find(|sub| sub.name() == *name)
                .unwrap_or_else(|| panic!("no command {path:?}"))
        })
    }

    pub fn name(&self) -> &'static str {
        self.usage.split(' ').next().unwrap_or_default()
    }

    pub fn short_text(&self) -> &'static str {
        self.short
    }

    #[cfg(test)]
    pub fn example_text(&self) -> &'static str {
        self.example
    }

    /// Gives the commands below this one the examples of examples.rs. `parents` is their path with a space at the end.
    pub fn add_examples(&mut self, parents: &str) {
        for sub in &mut self.subs {
            let path = format!("{parents}{}", sub.name());
            if let Some(text) = crate::examples::of(&path) {
                debug_assert!(sub.example.is_empty(), "{path} has two lists of examples");
                sub.example = text;
            }
            sub.add_examples(&format!("{path} "));
        }
    }

    fn sub_named(&self, name: &str) -> Option<&Command> {
        self.subs
            .iter()
            .find(|sub| sub.name() == name || sub.aliases.contains(&name))
    }

    /// Whether help pages list it.
    fn is_available(&self) -> bool {
        !self.hidden && (self.run.is_some() || self.has_available_subs())
    }

    fn has_available_subs(&self) -> bool {
        self.subs.iter().any(Command::is_available)
    }

    pub fn available_subs(&self) -> Vec<&Command> {
        let mut subs: Vec<&Command> = self.subs.iter().filter(|sub| sub.is_available()).collect();
        subs.sort_by_key(|sub| sub.name());
        subs
    }
}

/// What the user asked for could not be understood.
#[derive(Debug, PartialEq)]
pub enum UsageError {
    /// There is no such command. The text goes with a hint to use --help.
    Unknown(String),
    /// The command is known, but not how it was called. The text goes with the usage page.
    Wrong(String),
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (UsageError::Unknown(text) | UsageError::Wrong(text)) = self;
        f.write_str(text)
    }
}

/// A command of the tree with its parents, from the top.
#[derive(Clone)]
pub struct Found<'a> {
    pub path: Vec<&'a Command>,
}

impl<'a> Found<'a> {
    pub fn command(&self) -> &'a Command {
        self.path[self.path.len() - 1]
    }

    fn root(&self) -> &'a Command {
        self.path[0]
    }

    pub fn full_name(&self) -> String {
        self.path
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Flags of the command itself, by name. All commands have --help.
    pub fn own_flags(&self) -> Vec<Flag> {
        let command = self.command();
        let mut flags = command.flags.clone();
        // The help pages say "help for add", with the command's name
        flags.push(Flag::bool("help", "").short('h'));
        if !command.keep_order {
            flags.sort_by_key(|f| f.name);
        }
        flags
    }

    /// Flags of the top command, which all others have too, unless they have one with the same name.
    pub fn global_flags(&self) -> Vec<Flag> {
        if self.path.len() == 1 {
            return vec![];
        }
        let own = &self.command().flags;
        let mut flags: Vec<Flag> = self
            .root()
            .flags
            .iter()
            .filter(|g| own.iter().all(|o| o.name != g.name))
            .cloned()
            .collect();
        flags.sort_by_key(|f| f.name);
        flags
    }

    pub fn all_flags(&self) -> Vec<Flag> {
        [self.own_flags(), self.global_flags()].concat()
    }

    /// Whether the word is a flag that takes the next word as its value. The search for the command does not know
    /// --help, so `lanista --help range` skips the "range", as it always did.
    fn takes_next(&self, word: &str) -> bool {
        if word.contains('=') {
            return false;
        }
        let mut flags = self.command().flags.iter().chain(&self.root().flags);
        let is_bool = if let Some(name) = word.strip_prefix("--") {
            flags.any(|f| f.name == name && f.kind == Kind::Bool)
        } else if let Some(short) = word.strip_prefix('-').filter(|rest| rest.len() == 1) {
            flags.any(|f| f.short.is_some_and(|c| short.starts_with(c)) && f.kind == Kind::Bool)
        } else {
            return false;
        };
        !is_bool
    }

    /// The first word that is not a flag or a value of one, and where it is.
    fn first_word(&self, args: &[String]) -> Option<usize> {
        let mut at = 0;
        while let Some(word) = args.get(at) {
            if word == "--" {
                return None;
            }
            if self.takes_next(word) {
                if args.len() - at <= 2 {
                    return None;
                }
                at += 2;
            } else if !word.is_empty() && !word.starts_with('-') {
                return Some(at);
            } else {
                at += 1;
            }
        }
        None
    }

    /// Splits flags from arguments. The outer error is a text for the user.
    pub fn parse(&self, args: &[String]) -> Result<Matches, String> {
        let flags = self.all_flags();
        let command = clap::Command::new("lanista")
            .no_binary_name(true)
            .disable_help_flag(true)
            .disable_version_flag(true)
            .args(flags.iter().map(Flag::to_clap))
            .arg(
                clap::Arg::new("")
                    .num_args(0..)
                    .action(clap::ArgAction::Append),
            );
        let found = command
            .try_get_matches_from(args)
            .map_err(|e| flag_error(&e, &flags, args))?;
        let mut matches = Matches::default();
        for flag in &flags {
            let given = found.get_occurrences::<Vec<String>>(flag.name);
            let value = match given {
                Some(given) => (true, given.flatten().flatten().cloned().collect()),
                None if matches!(flag.kind, Kind::Slice | Kind::Array | Kind::Names) => {
                    (false, vec![])
                }
                None => (false, vec![flag.default.to_owned()]),
            };
            matches.flags.insert(flag.name, value);
        }
        matches.args = found
            .get_many::<String>("")
            .unwrap_or_default()
            .cloned()
            .collect();
        Ok(matches)
    }

    /// Checks what can only be checked once the flags are known, and after the configuration was read.
    pub fn check_args(&self, matches: &Matches) -> Result<(), UsageError> {
        self.command()
            .args
            .check(&self.full_name(), matches)
            .map_err(UsageError::Wrong)?;
        let missing: Vec<&str> = self
            .own_flags()
            .iter()
            .filter(|f| f.required && !matches.changed(f.name))
            .map(|f| f.name)
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        Err(UsageError::Wrong(format!(
            "required flag(s) \"{}\" not set",
            missing.join("\", \"")
        )))
    }

    pub fn action(&self) -> Option<Run> {
        self.command().run
    }

    pub fn required_flags(&self, matches: &Matches) -> Vec<Flag> {
        self.own_flags()
            .into_iter()
            .filter(|f| f.required && !matches.changed(f.name))
            .collect()
    }

    pub fn usage(&self) -> String {
        let command = self.command();
        let path = self.full_name();
        let subs = command.available_subs();
        let mut out = String::from("Usage:");
        if command.run.is_some() {
            let parents = path.strip_suffix(command.name()).unwrap_or_default();
            out += &format!("\n  {parents}{}", command.usage);
            if !command.bare_usage && !command.usage.contains("[flags]") {
                out += " [flags]";
            }
        }
        if !subs.is_empty() {
            out += &format!("\n  {path} [command]");
        }
        if !command.aliases.is_empty() {
            out += &format!(
                "\n\nAliases:\n  {}, {}",
                command.name(),
                command.aliases.join(", ")
            );
        }
        if !command.example.is_empty() {
            out += &format!("\n\nExamples:\n{}", command.example);
        }
        if !subs.is_empty() {
            let width = command
                .subs
                .iter()
                .map(|sub| sub.name().len())
                .max()
                .unwrap_or(0)
                .max(11);
            out += "\n\nAvailable Commands:";
            for sub in &subs {
                out += &format!("\n  {:width$} {}", sub.name(), sub.short);
            }
        }
        out += &format!("\n\nFlags:\n{}", self.flag_lines(&self.own_flags()));
        let global = self.global_flags();
        if !global.is_empty() {
            out += &format!("\n\nGlobal Flags:\n{}", self.flag_lines(&global));
        }
        if !subs.is_empty() {
            out += &format!(
                "\n\nUse \"{path} [command] --help\" for more information about a command."
            );
        }
        out + "\n"
    }

    pub fn help(&self) -> String {
        let command = self.command();
        let text = if command.long.is_empty() {
            command.short
        } else {
            &command.long
        };
        format!("{}\n\n{}", text.trim_end(), self.usage())
    }

    pub fn flag_usage(&self, flag: &Flag) -> String {
        if flag.name == "help" {
            format!("help for {}", self.command().name())
        } else {
            flag.describe().1
        }
    }

    fn flag_lines(&self, flags: &[Flag]) -> String {
        let left: Vec<String> = flags
            .iter()
            .map(|flag| {
                let short = flag
                    .short
                    .map_or("      ".to_owned(), |c| format!("  -{c}, "));
                let value = flag.describe().0;
                format!(
                    "{short}--{}{}{value}",
                    flag.name,
                    if value.is_empty() { "" } else { " " }
                )
            })
            .collect();
        let width = left.iter().map(String::len).max().unwrap_or(0);
        let lines: Vec<String> = flags
            .iter()
            .zip(&left)
            .map(|(flag, left)| {
                let gap = " ".repeat(width - left.len() + 3);
                let text = self
                    .flag_usage(flag)
                    .replace('\n', &format!("\n{}", " ".repeat(width + 3)));
                format!("{left}{gap}{text}{}", flag.default_note())
            })
            .collect();
        lines.join("\n").trim_end().to_owned()
    }

    fn suggestions(&self, typed: &str) -> String {
        let typed = typed.to_lowercase();
        let near: Vec<&str> = (self
            .command()
            .subs
            .iter()
            .filter(|sub| sub.is_available())
            .map(|sub| sub.name()))
        .filter(|name| name.starts_with(&typed) || distance(&typed, name) <= 2)
        .collect();
        if near.is_empty() {
            return String::new();
        }
        near.iter()
            .fold("\n\nDid you mean this?\n".to_owned(), |text, name| {
                format!("{text}\t{name}\n")
            })
    }
}

impl Flag {
    pub fn name(&self) -> &'static str {
        self.name
    }
    pub fn short_name(&self) -> Option<char> {
        self.short
    }
    pub fn is_bool(&self) -> bool {
        self.kind == Kind::Bool
    }
    pub fn is_repeatable(&self) -> bool {
        matches!(self.kind, Kind::Slice | Kind::Array | Kind::Names)
    }
}

/// Finds the command that is meant, and returns the words without its name.
pub fn find<'a>(
    root: &'a Command,
    args: &[String],
) -> Result<(Found<'a>, Vec<String>), UsageError> {
    let mut found = Found { path: vec![root] };
    let mut rest = args.to_vec();
    while let Some(at) = found.first_word(&rest) {
        let Some(next) = found.command().sub_named(&rest[at]) else {
            if found.path.len() == 1 && !root.subs.is_empty() {
                let (word, name) = (&rest[at], root.name());
                let suggestions = found.suggestions(word);
                return Err(UsageError::Unknown(format!(
                    "unknown command {} for {}{suggestions}",
                    quote(word),
                    quote(name)
                )));
            }
            break;
        };
        rest.remove(at);
        found.path.push(next);
    }
    Ok((found, rest))
}

/// Says in the words of the Go version what clap found wrong.
fn flag_error(error: &clap::Error, flags: &[Flag], args: &[String]) -> String {
    let given = match error.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(given)) => given.as_str(),
        _ => "",
    };
    match error.kind() {
        ErrorKind::ValueValidation => {
            std::error::Error::source(error).map_or_else(|| error.to_string(), ToString::to_string)
        }
        ErrorKind::UnknownArgument => {
            let name = given.split('=').next().unwrap_or(given);
            match name.strip_prefix("--") {
                Some(long) if long.is_empty() || long.starts_with('-') => {
                    let whole = args
                        .iter()
                        .find(|a| a.starts_with(name))
                        .map_or(given, String::as_str);
                    format!("bad flag syntax: {whole}")
                }
                Some(_) => format!("unknown flag: {name}"),
                None => {
                    let short = name
                        .trim_start_matches('-')
                        .chars()
                        .next()
                        .unwrap_or_default();
                    let rest = args
                        .iter()
                        .find_map(|arg| unknown_in(arg, short, flags))
                        .unwrap_or(name[1..].to_owned());
                    format!("unknown shorthand flag: {} in -{rest}", quote_char(short))
                }
            }
        }
        // The only other thing that can go wrong is a last flag without its value
        _ => {
            let last = args.last().map_or("", String::as_str);
            match last.strip_prefix("--") {
                Some(_) => format!("flag needs an argument: {last}"),
                None => {
                    let short = last.chars().last().unwrap_or_default();
                    format!("flag needs an argument: {} in -{short}", quote_char(short))
                }
            }
        }
    }
}

/// The rest of a group of short flags (-abc) from the unknown one on.
fn unknown_in(arg: &str, unknown: char, flags: &[Flag]) -> Option<String> {
    let group = arg
        .strip_prefix('-')
        .filter(|group| !group.starts_with('-'))?;
    for (at, c) in group.char_indices() {
        match flags.iter().find(|f| f.short == Some(c)) {
            None if c == unknown => return Some(group[at..].to_owned()),
            Some(flag) if flag.kind == Kind::Bool => {}
            _ => return None,
        }
    }
    None
}

fn parse_int(raw: &str) -> Result<i64, String> {
    let fail = |why| Err(format!("strconv.ParseInt: parsing {}: {why}", quote(raw)));
    let (negative, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw.strip_prefix('+').unwrap_or(raw)),
    };
    let lower = digits.to_lowercase();
    let (radix, digits) = if let Some(hex) = lower.strip_prefix("0x") {
        (16, hex)
    } else if let Some(binary) = lower.strip_prefix("0b") {
        (2, binary)
    } else if let Some(octal) = lower.strip_prefix("0o") {
        (8, octal)
    } else if lower.len() > 1 && lower.starts_with('0') {
        (8, &lower[1..])
    } else {
        (10, lower.as_str())
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return fail("invalid syntax");
    }
    match i128::from_str_radix(digits, radix).map(|n| i64::try_from(if negative { -n } else { n }))
    {
        Ok(Ok(n)) => Ok(n),
        _ => fail("value out of range"),
    }
}

fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err(format!(
            "strconv.ParseBool: parsing {}: invalid syntax",
            quote(raw)
        )),
    }
}

/// One line of comma-separated values; a value in double quotes may contain commas.
fn split_csv(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Ok(vec![]);
    }
    let line = raw.split(['\n', '\r']).next().unwrap_or(raw);
    let (mut fields, mut rest) = (vec![], line);
    loop {
        let column = |rest: &str| line.len() - rest.len() + 1;
        let Some(quoted) = rest.strip_prefix('"') else {
            let (field, after) = rest
                .split_once(',')
                .map_or((rest, None), |(f, after)| (f, Some(after)));
            if let Some(at) = field.find('"') {
                return Err(format!(
                    "parse error on line 1, column {}: bare \" in non-quoted field",
                    column(&rest[at..])
                ));
            }
            fields.push(field.to_owned());
            match after {
                Some(after) => rest = after,
                None => return Ok(fields),
            }
            continue;
        };
        let (mut field, mut inside) = (String::new(), quoted);
        loop {
            let Some((text, after)) = inside.split_once('"') else {
                return Err(format!(
                    "parse error on line 1, column {}: extraneous or missing \" in quoted-field",
                    line.len() + 1
                ));
            };
            field += text;
            if let Some(more) = after.strip_prefix('"') {
                field.push('"');
                inside = more;
                continue;
            }
            fields.push(field);
            if after.is_empty() {
                return Ok(fields);
            }
            match after.strip_prefix(',') {
                Some(after) => rest = after,
                None => {
                    return Err(format!(
                        "parse error on line 1, column {}: extraneous or missing \" in quoted-field",
                        column(after) - 1
                    ));
                }
            }
            break;
        }
    }
}

/// Text in double quotes, with everything escaped that does not print (Go's %q).
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out += "\\\"",
            _ => escape_into(&mut out, c),
        }
    }
    out + "\""
}

fn quote_char(c: char) -> String {
    let mut out = String::from("'");
    match c {
        '\'' => out += "\\'",
        _ => escape_into(&mut out, c),
    }
    out + "'"
}

fn escape_into(out: &mut String, c: char) {
    match c {
        '\\' => *out += "\\\\",
        '\n' => *out += "\\n",
        '\r' => *out += "\\r",
        '\t' => *out += "\\t",
        '\x07' => *out += "\\a",
        '\x08' => *out += "\\b",
        '\x0b' => *out += "\\v",
        '\x0c' => *out += "\\f",
        c if (c as u32) < 0x20 || c as u32 == 0x7f => *out += &format!("\\x{:02x}", c as u32),
        c if c.is_control() => *out += &format!("\\u{:04x}", c as u32),
        c => out.push(c),
    }
}

/// How many letters to change, add or remove to get from one word to the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let changed = if x == *y {
                diagonal
            } else {
                1 + diagonal.min(row[j]).min(row[j + 1])
            };
            diagonal = std::mem::replace(&mut row[j + 1], changed);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Command {
        Command::new("lanista", "")
            .flags([
                Flag::str("user", "a user").short('u'),
                Flag::bool("json", "as json"),
            ])
            .sub(
                Command::new("range", "Ranges").sub(
                    Command::new("list [all]", "List")
                        .aliases(&["status"])
                        .args(Args::Between(0, 1))
                        .run(|_, _| Ok(()))
                        .flags([
                            Flag::int("tail", "lines").short('t'),
                            Flag::bool("all", "all").short('a'),
                            Flag::bool("force", "force").short('f'),
                            Flag::slice("names", "names"),
                            Flag::array("var", "vars"),
                            Flag::str("file", "file").short('i').required(),
                        ]),
                ),
            )
            .sub(Command::new("rm", "Remove").run(|_, _| Ok(())))
    }

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace()
            .map(|w| w.replace("''", ""))
            .collect()
    }

    fn parse(line: &str) -> Result<Matches, String> {
        let tree = tree();
        let (found, rest) = find(&tree, &words(line)).map_err(|e| e.to_string())?;
        found.parse(&rest)
    }

    #[test]
    fn finds_commands() {
        let tree = tree();
        for (line, name, rest) in [
            ("", "lanista", ""),
            ("range list all", "lanista range list", "all"),
            (
                "--json -u range range status -t 5",
                "lanista range list",
                "--json -u range -t 5",
            ),
            ("range nothing list", "lanista range", "nothing list"),
            ("--help range", "lanista", "--help range"),
            ("-- range", "lanista", "-- range"),
        ] {
            let (found, args) = find(&tree, &words(line)).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(
                (found.full_name().as_str(), args),
                (name, words(rest)),
                "{line}"
            );
        }
        for (line, want) in [
            (
                "rang",
                "unknown command \"rang\" for \"lanista\"\n\nDid you mean this?\n\trange\n",
            ),
            (
                "R",
                "unknown command \"R\" for \"lanista\"\n\nDid you mean this?\n\trange\n\trm\n",
            ),
            ("nothing", "unknown command \"nothing\" for \"lanista\""),
        ] {
            assert_eq!(
                find(&tree, &words(line)).err(),
                Some(UsageError::Unknown(want.to_owned()))
            );
        }
    }

    #[test]
    fn reads_flags() {
        let m = parse("range list -fat 0x10 x --names a,b --names \"c,d\",e --var a,b --var=c -u=me --file= --json=false -- -y").unwrap();
        assert_eq!(m.args, ["x", "-y"]);
        assert_eq!(m.list("names"), ["a", "b", "c,d", "e"]);
        assert_eq!(m.list("var"), ["a,b", "c"]);
        assert_eq!(
            (m.int("tail"), m.bool("all"), m.bool("force"), m.str("user")),
            (16, true, true, "me")
        );
        assert!(
            m.changed("json") && !m.bool("json") && m.changed("file") && m.str("file").is_empty()
        );
        let m = parse("range list -t 1 -t2 --file --json -u -").unwrap();
        assert_eq!(
            (m.int("tail"), m.str("file"), m.bool("json"), m.str("user")),
            (2, "--json", false, "-")
        );
        assert!(!m.changed("names") && m.list("names").is_empty());
        assert_eq!(parse("range list --file ''").unwrap().list("file"), [""]);
        assert_eq!(parse("range list -i --").unwrap().str("file"), "--");
    }

    #[test]
    fn explains_wrong_flags() {
        for (line, want) in [
            ("range list --foo=1", "unknown flag: --foo"),
            ("range list -z", "unknown shorthand flag: 'z' in -z"),
            ("range list -afzt", "unknown shorthand flag: 'z' in -zt"),
            ("range list -5", "unknown shorthand flag: '5' in -5"),
            ("range list ---x=y", "bad flag syntax: ---x=y"),
            ("range list --file", "flag needs an argument: --file"),
            ("range list -ai", "flag needs an argument: 'i' in -i"),
            (
                "range list -t x",
                "invalid argument \"x\" for \"-t, --tail\" flag: strconv.ParseInt: parsing \"x\": invalid syntax",
            ),
            (
                "range list --tail=99999999999999999999",
                "invalid argument \"99999999999999999999\" for \"-t, --tail\" flag: strconv.ParseInt: parsing \"99999999999999999999\": value out of range",
            ),
            (
                "range list --json=maybe",
                "invalid argument \"maybe\" for \"--json\" flag: strconv.ParseBool: parsing \"maybe\": invalid syntax",
            ),
            (
                "range list --names a\"b",
                "invalid argument \"a\\\"b\" for \"--names\" flag: parse error on line 1, column 2: bare \" in non-quoted field",
            ),
        ] {
            assert_eq!(parse(line).err().as_deref(), Some(want), "{line}");
        }
    }

    #[test]
    fn checks_arguments() {
        let tree = tree();
        let check = |line: &str| {
            let (found, rest) = find(&tree, &words(line)).unwrap();
            found
                .check_args(&found.parse(&rest).unwrap())
                .err()
                .map(|e| e.to_string())
        };
        assert_eq!(check("range list -i x"), None);
        assert_eq!(
            check("range list").unwrap(),
            "required flag(s) \"file\" not set"
        );
        assert_eq!(
            check("range list a b").unwrap(),
            "accepts between 0 and 1 arg(s), received 2"
        );
        let args = Matches {
            args: vec!["x".to_owned()],
            ..Matches::default()
        };
        for (rule, want) in [
            (Args::None, "unknown command \"x\" for \"lanista rm\""),
            (Args::Exact(2), "accepts 2 arg(s), received 1"),
            (
                Args::AtLeast(2),
                "requires at least 2 arg(s), only received 1",
            ),
            (Args::AtMost(0), "accepts at most 0 arg(s), received 1"),
        ] {
            assert_eq!(rule.check("lanista rm", &args).unwrap_err(), want);
        }
    }

    #[test]
    fn help_page() {
        let tree = tree();
        let (found, _) = find(&tree, &words("range list")).unwrap();
        assert_eq!(
            found.help(),
            "List\n\nUsage:\n  lanista range list [all] [flags]\n\nAliases:\n  list, status\n\nFlags:\n  \
             -a, --all               all\n  -i, --file string       file\n  -f, --force             force\n  \
             -h, --help              help for list\n      --names strings     names\n  -t, --tail int          lines\n      \
             --var stringArray   vars\n\nGlobal Flags:\n      --json          as json\n  -u, --user string   a user\n"
        );
    }

    /// A flag with the name of a global one takes its place: `tailnet create --url X` would talk to server X.
    #[test]
    fn commands_do_not_shadow_global_flags() {
        fn walk(command: &Command, path: &str, global: &[Flag]) {
            for flag in &command.flags {
                let taken = global
                    .iter()
                    .any(|g| g.name == flag.name || (g.short.is_some() && g.short == flag.short));
                let known = path == "lanista blueprint create" && flag.name == "config";
                assert!(
                    !taken || known,
                    "{path}: --{} takes the place of a global flag",
                    flag.name
                );
                assert_ne!(flag.name, "help", "{path}");
            }
            for sub in &command.subs {
                walk(sub, &format!("{path} {}", sub.name()), global);
            }
        }
        let root = crate::root::command();
        for sub in &root.subs {
            walk(sub, &format!("lanista {}", sub.name()), &root.flags);
        }
    }

    #[test]
    fn quotes() {
        assert_eq!(quote("a\"b\\\n\x01é"), "\"a\\\"b\\\\\\n\\x01é\"");
        assert_eq!(distance("rang", "range"), 1);
        assert_eq!(distance("kitten", "sitting"), 3);
    }
}
