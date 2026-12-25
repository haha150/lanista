use std::time::Duration;

use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::outln;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{confirm, decode, print_result};

pub fn register(root: &mut Command) {
    let vms = |usage| Flag::str("name", usage).short('n').required();
    root.add(
        Command::new("antisandbox", "Make Windows VMs look like real PCs, for malware analysis")
            .aliases(&["anti-sandbox"])
            .long(
                "Some malware does nothing when it notices that it runs in a VM. These commands give Windows VMs the\n\
                 hardware of a real PC and remove the drivers and programs of a VM, also the guest agent.\n\n\
                 Do it last, when the VMs have everything they need: deploys leave these VMs alone afterwards. Only a\n\
                 custom build of QEMU could hide everything; `lanista antisandbox status` lists what is still visible.",
            )
            .sub(
                Command::new("enable", "Make VMs look like real PCs (a few minutes, they restart several times)")
                    .example(
                        "  lanista antisandbox enable -n JD-win11 --drop-files --browser-data\n  \
                         lanista antisandbox status --follow\n  \
                         lanista testing start",
                    )
                    .args(Args::None)
                    .flags([
                        vms("names or IDs of the VMs, separated by commas"),
                        Flag::str("profile", "the PC that they look like, see `lanista antisandbox profiles`")
                            .default("dell-optiplex"),
                        Flag::str("owner", "who Windows is registered to (default: a made-up name)"),
                        Flag::str("org", "the organization that Windows is registered to"),
                        Flag::bool("drop-files", "also make documents and pictures, as on a used PC"),
                        Flag::bool("browser-data", "also fill the history and favorites of Edge and Chrome"),
                    ])
                    .run(enable),
            )
            .sub(
                Command::new("status", "Show which VMs look like real PCs, and what is still visible")
                    .args(Args::None)
                    .flag(Flag::bool("follow", "wait until all VMs are finished").short('f'))
                    .run(status),
            )
            .sub(
                Command::new("disable", "Go back to the snapshot from before (what happened in the VMs since then is lost)")
                    .args(Args::None)
                    .flags([
                        vms("names or IDs of the VMs, separated by commas"),
                        Flag::bool("no-prompt", "skip the confirmation prompt"),
                    ])
                    .run(disable),
            )
            .sub(
                Command::new("profiles", "List the PCs that a VM can look like")
                    .args(Args::None)
                    .run(profiles),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct State {
    machines: Vec<Machine>,
    profiles: Vec<Profile>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Machine {
    name: String,
    state: String,
    step: String,
    error: String,
    profile: String,
    remaining: Vec<String>,
    notes: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Profile {
    name: String,
    description: String,
}

fn names(m: &Matches) -> Vec<&str> {
    let names = m.str("name").split(',').map(str::trim);
    names.filter(|n| !n.is_empty()).collect()
}

fn read(ctx: &mut Ctx) -> Result<State> {
    decode(&ctx.get("/range/antisandbox")?)
}

fn enable(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({
        "machines": names(m), "profile": m.str("profile"), "owner": m.str("owner"), "organization": m.str("org"),
        "dropFiles": m.bool("drop-files"), "browserData": m.bool("browser-data"),
    });
    print_result(&ctx.post("/range/antisandbox", &body)?)?;
    outln!("Follow it with `lanista antisandbox status --follow`");
    Ok(())
}

fn status(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut state = read(ctx)?;
    let mut said = Vec::new();
    let mut followed = Vec::new();
    while m.bool("follow") && state.machines.iter().any(|vm| vm.state == "working") {
        for vm in state.machines.iter().filter(|vm| vm.state == "working") {
            if !followed.contains(&vm.name) {
                followed.push(vm.name.clone());
            }
            let line = format!("{}: {}", vm.name, vm.step);
            if !said.contains(&line) {
                outln!("{line}");
                said.push(line);
            }
        }
        std::thread::sleep(Duration::from_secs(3));
        state = read(ctx)?;
    }
    let mut table = Table::new(["VM", "Anti-sandbox", "Looks like"]);
    for vm in &state.machines {
        let text = if vm.state == "working" {
            format!("working: {}", vm.step)
        } else {
            vm.state.clone()
        };
        let profile = state.profiles.iter().find(|p| p.name == vm.profile);
        let looks_like = profile
            .filter(|_| vm.state == "on")
            .map(|p| p.description.clone());
        table.row([vm.name.clone(), text, looks_like.unwrap_or_default()]);
    }
    table.print();
    for vm in &state.machines {
        for (title, lines) in [
            ("Still visible", &vm.remaining),
            ("Did not work", &vm.notes),
        ] {
            if !lines.is_empty() {
                outln!("\n{title} in {}:", vm.name);
                for line in lines {
                    outln!("  - {line}");
                }
            }
        }
    }
    let failed: Vec<_> = state
        .machines
        .iter()
        .filter(|vm| vm.state == "error")
        .collect();
    for vm in &failed {
        outln!("\n{} failed: {}", vm.name, vm.error);
    }
    // Not for what went wrong some other day
    if failed.iter().any(|vm| followed.contains(&vm.name)) {
        bail!("anti-sandbox failed");
    }
    Ok(())
}

fn disable(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let names = names(m);
    let question = format!(
        "{} will go back to the snapshot from before anti-sandbox. Everything that happened since then is lost. Continue? (y/N):",
        names.join(", ")
    );
    if !m.bool("no-prompt") {
        confirm(&question)?;
    }
    print_result(&ctx.post("/range/antisandbox/disable", &json!({"machines": names}))?)
}

fn profiles(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let mut table = Table::new(["Name", "PC"]);
    for profile in read(ctx)?.profiles {
        table.row([profile.name, profile.description]);
    }
    table.print();
    Ok(())
}
