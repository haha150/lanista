//! The command-line tool of Lanista.

// This program does not need the rest of that crate
#[path = "../../lanista-core/src/ansible_log.rs"]
mod ansible_log;
mod cli;
mod cmd;
mod completion;
mod editor;
mod examples;
mod keyring;
mod log;
mod mcp;
mod models;
mod release;
mod rest;
mod root;
mod sourcepicker;
mod table;
#[cfg(test)]
mod testing;
mod tui;
mod utils;
mod yaml_edit;

fn main() {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    std::process::exit(root::main(&args));
}
