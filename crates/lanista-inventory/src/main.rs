//! Ansible's inventory: tells which VMs there are on Proxmox, and how to reach them.

use std::fmt;
use std::io::{self, Write as _};
use std::process::ExitCode;

mod community;
mod http;
mod inventory;
mod json;
mod options;
mod proxmox;
mod range;
mod tls;

use json::{Object, Value};
use options::{Options, Stop};
use proxmox::Proxmox;
use range::Range;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().map(|argument| argument.to_string_lossy().into_owned());
    let program = arguments.next().unwrap_or_default();
    let defaults = Options::from_env(env);
    let options = match defaults.with_arguments(&program, arguments) {
        Ok(options) => options,
        Err(Stop { message, code }) => {
            eprint!("{message}");
            return ExitCode::from(code);
        }
    };

    if !options.complete() {
        let problem = "Missing mandatory parameters. Check --url, --username, and auth method (--password OR --token and --secret).";
        return fail(&options, problem);
    }
    let proxmox = match connect(&options) {
        Ok(proxmox) => proxmox,
        Err(error) => return fail(&options, format_args!("Auth failed: {error}")),
    };
    let output = if options.list {
        inventory::list(&proxmox, &Range::from_env(env))
    } else if !options.host.is_empty() {
        inventory::host(&proxmox, &Range::from_env(env), &options.host)
    } else {
        eprint!("{}", defaults.usage(&program));
        return ExitCode::FAILURE;
    };
    match print(output, options.pretty) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&options, format_args!("Failed to encode output: {error}")),
    }
}

fn env(name: &str) -> String {
    std::env::var_os(name)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn connect(options: &Options) -> Result<Proxmox, String> {
    let mut proxmox = Proxmox::new(options)?;
    match options.api_token() {
        Some(token) => proxmox.use_token(&token),
        None => proxmox.sign_in(&options.username, &options.password)?,
    }
    Ok(proxmox)
}

fn print(output: Object, pretty: bool) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(Value::Object(output).to_document(pretty).as_bytes())?;
    stdout.flush()
}

/// Ends with an error, but still prints JSON without hosts: whoever reads the output expects it.
fn fail(options: &Options, problem: impl fmt::Display) -> ExitCode {
    eprintln!("{problem}");
    let output = if options.host.is_empty() {
        inventory::empty(&Range::from_env(env))
    } else {
        Object::new()
    };
    if let Err(error) = print(output, options.pretty) {
        eprintln!("Failed to encode fallback output: {error}");
    }
    ExitCode::FAILURE
}
