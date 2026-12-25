//! Completion of commands and flags in shells. The scripts are those that cobra (Apache License 2.0) made for the
//! Go version; they run `lanista __complete <words>` for each press of the tab key.

use anyhow::Result;

use crate::cli::{Args, Command, Flag, Found, Matches, find};
use crate::{out, outln};

const REQUEST: &str = "__complete";
const REQUEST_SHORT: &str = "__completeNoDesc";

const BASH: &str = "Generate the autocompletion script for the bash shell.

This script depends on the 'bash-completion' package.
If it is not installed already, you can install it via your OS's package manager.

To load completions in your current shell session:

\tsource <(lanista completion bash)

To load completions for every new session, execute once:

#### Linux:

\tlanista completion bash > /etc/bash_completion.d/lanista

#### macOS:

\tlanista completion bash > $(brew --prefix)/etc/bash_completion.d/lanista

You will need to start a new shell for this setup to take effect.";

const ZSH: &str = "Generate the autocompletion script for the zsh shell.

If shell completion is not already enabled in your environment you will need
to enable it.  You can execute the following once:

\techo \"autoload -U compinit; compinit\" >> ~/.zshrc

To load completions in your current shell session:

\tsource <(lanista completion zsh)

To load completions for every new session, execute once:

#### Linux:

\tlanista completion zsh > \"${fpath[1]}/_lanista\"

#### macOS:

\tlanista completion zsh > $(brew --prefix)/share/zsh/site-functions/_lanista

You will need to start a new shell for this setup to take effect.";

const FISH: &str = "Generate the autocompletion script for the fish shell.

To load completions in your current shell session:

\tlanista completion fish | source

To load completions for every new session, execute once:

\tlanista completion fish > ~/.config/fish/completions/lanista.fish

You will need to start a new shell for this setup to take effect.";

const POWERSHELL: &str = "Generate the autocompletion script for powershell.

To load completions in your current shell session:

\tlanista completion powershell | Out-String | Invoke-Expression

To load completions for every new session, add the output of the above command
to your powershell profile.";

pub fn command() -> Command {
    let shell = |name, short, long: &str| {
        let no_descriptions = Flag::bool("no-descriptions", "disable completion descriptions");
        Command::new(name, short)
            .long(long)
            .args(Args::None)
            .flag(no_descriptions)
    };
    Command::new(
        "completion",
        "Generate the autocompletion script for the specified shell",
    )
    .long(
        "Generate the autocompletion script for lanista for the specified shell.\n\
             See each sub-command's help for details on how to use the generated script.",
    )
    .args(Args::None)
    .sub(
        shell("bash", "Generate the autocompletion script for bash", BASH)
            .bare_usage()
            .run(|_, m| print_script(include_str!("completion/lanista.bash"), m)),
    )
    .sub(
        shell("zsh", "Generate the autocompletion script for zsh", ZSH)
            .run(|_, m| print_script(include_str!("completion/lanista.zsh"), m)),
    )
    .sub(
        shell("fish", "Generate the autocompletion script for fish", FISH)
            .run(|_, m| print_script(include_str!("completion/lanista.fish"), m)),
    )
    .sub(
        shell(
            "powershell",
            "Generate the autocompletion script for powershell",
            POWERSHELL,
        )
        .run(|_, m| print_script(include_str!("completion/lanista.ps1"), m)),
    )
}

fn print_script(script: &str, m: &Matches) -> Result<()> {
    if m.bool("no-descriptions") {
        out!("{}", script.replace(" __complete ", " __completeNoDesc "));
    } else {
        out!("{script}");
    }
    Ok(())
}

/// The command that the scripts call. It is not in the tree otherwise, so that nothing suggests it.
pub fn request_command() -> Command {
    Command::new(
        "__complete [command-line]",
        "Request shell completion choices for the specified command-line",
    )
    .aliases(&[REQUEST_SHORT])
    .hidden()
}

pub fn is_request(found: &Found) -> bool {
    found.command().name() == REQUEST
}

/// What the shell should do besides offering the words.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Directive {
    /// Offer files when there are no words.
    Default = 0,
    NoFiles = 4,
}

pub fn complete(root: &Command, args: &[String]) -> Result<()> {
    let Some(at) = args
        .iter()
        .position(|arg| arg == REQUEST || arg == REQUEST_SHORT)
    else {
        return Ok(());
    };
    let words = &args[at + 1..];
    let descriptions = args[at] == REQUEST
        && ![
            "LANISTA_COMPLETION_DESCRIPTIONS",
            "COBRA_COMPLETION_DESCRIPTIONS",
        ]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .is_some_and(|value| {
            matches!(
                value.as_str(),
                "0" | "f" | "F" | "false" | "FALSE" | "False"
            )
        });
    let (choices, directive) = choices(root, words);
    for (word, description) in choices {
        let description = description.lines().next().unwrap_or_default();
        outln!(
            "{}",
            if descriptions {
                format!("{word}\t{description}")
            } else {
                word
            }
            .trim()
        );
    }
    outln!(":{}", directive as i32);
    let name = if directive == Directive::Default {
        "ShellCompDirectiveDefault"
    } else {
        "ShellCompDirectiveNoFileComp"
    };
    eprintln!("Completion ended with directive: {name}");
    Ok(())
}

/// The words that fit at the end of the command line, with a description. The last word is the one being typed.
fn choices(root: &Command, words: &[String]) -> (Vec<(String, String)>, Directive) {
    let nothing = (vec![], Directive::Default);
    let Some((typed, before)) = words.split_last() else {
        return nothing;
    };
    let Ok((found, rest)) = find(root, before) else {
        return nothing;
    };
    let flags = found.all_flags();
    let is_flag = |word: &str| word.len() > 1 && word.starts_with('-') && word != "--";
    let named = |word: &str| {
        let (long, short) = (word.strip_prefix("--"), word.chars().last());
        flags
            .iter()
            .find(|f| long.map_or(f.short_name() == short, |long| f.name() == long))
    };
    let after_dashes = rest.iter().any(|word| word == "--");
    if !after_dashes {
        // The value of a flag is being typed: only the shell can help, with files
        if typed.starts_with('-') && typed.contains('=') {
            return nothing;
        }
        if let Some(last) = rest
            .last()
            .filter(|last| is_flag(last) && !last.contains('=') && !typed.starts_with('-'))
        {
            match named(last) {
                Some(flag) if flag.is_bool() => {}
                _ => return nothing,
            }
        }
    }
    let Ok(matches) = found.parse(&rest) else {
        return nothing;
    };
    if matches.bool("help") {
        return (vec![], Directive::NoFiles);
    }
    let words_for = |flag: &Flag| {
        let names = [
            Some(format!("--{}", flag.name())),
            flag.short_name().map(|short| format!("-{short}")),
        ];
        let names = names
            .into_iter()
            .flatten()
            .filter(|name| name.starts_with(typed.as_str()));
        names
            .map(|name| (name, found.flag_usage(flag)))
            .collect::<Vec<_>>()
    };
    let required: Vec<_> = found
        .required_flags(&matches)
        .iter()
        .flat_map(words_for)
        .collect();
    if typed.starts_with('-') && !after_dashes {
        if !required.is_empty() {
            return (required, Directive::NoFiles);
        }
        let ordered = [found.global_flags(), found.own_flags()].concat();
        let open = ordered
            .iter()
            .filter(|flag| flag.is_repeatable() || !matches.changed(flag.name()));
        return (open.flat_map(words_for).collect(), Directive::NoFiles);
    }
    let mut result = nothing;
    let own_flag_given = found.path.len() > 1
        && found
            .own_flags()
            .iter()
            .any(|flag| matches.changed(flag.name()));
    if matches.args.is_empty() && !own_flag_given {
        let subs = found.command().available_subs();
        if !subs.is_empty() {
            result.1 = Directive::NoFiles;
        }
        let fitting = subs
            .iter()
            .filter(|sub| sub.name().starts_with(typed.as_str()));
        result
            .0
            .extend(fitting.map(|sub| (sub.name().to_owned(), sub.short_text().to_owned())));
    }
    result.0.extend(required);
    if found.command().name() == "completion" {
        result.1 = Directive::NoFiles;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(line: &str) -> (Vec<String>, Directive) {
        let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
        let (choices, directive) = choices(&crate::root::command(), &words);
        (
            choices.into_iter().map(|(word, _)| word).collect(),
            directive,
        )
    }

    #[test]
    fn offers_words() {
        for (line, words, directive) in [
            ("ver", &["version"][..], Directive::NoFiles),
            (
                "completion ",
                &["bash", "fish", "powershell", "zsh"],
                Directive::NoFiles,
            ),
            (
                "completion bash --no",
                &["--no-descriptions"],
                Directive::NoFiles,
            ),
            (
                "completion bash --no-descriptions --no",
                &[],
                Directive::NoFiles,
            ),
            (
                "version --ver",
                &["--verbose", "--verify"],
                Directive::NoFiles,
            ),
            (
                "version -",
                &[
                    "--config",
                    "--json",
                    "--proxy",
                    "--range",
                    "-r",
                    "--url",
                    "--user",
                    "-u",
                    "--verbose",
                    "--verify",
                    "--help",
                    "-h",
                ],
                Directive::NoFiles,
            ),
            ("version --user ", &[], Directive::Default),
            ("version --user=", &[], Directive::Default),
            ("--json ver", &["version"], Directive::NoFiles),
            ("version ", &[], Directive::Default),
            ("nothing ", &[], Directive::Default),
            ("version --help ", &[], Directive::NoFiles),
        ] {
            assert_eq!(
                offered(line),
                (words.iter().map(|w| (*w).to_owned()).collect(), directive),
                "{line}"
            );
        }
    }
}
