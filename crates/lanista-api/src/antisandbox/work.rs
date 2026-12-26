//! Changes a VM, step by step.

use super::hardware::Change;
use super::identity::{self, Profile};
use super::{ERROR, Enable, ON, SNAPSHOT, TAG, hardware, root};
use crate::app::App;
use crate::models::{HiddenVm, Table};
use crate::proxmox::find_vm;
use anyhow::{Context, bail, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use chrono::Utc;
use lanista_core::proxmox::{ExecResult, PveError, PveResult, Vm};
use lanista_core::{Proxmox, crypto};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);
/// Between two questions to the guest agent.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 2000 });

const LIB: &str = include_str!("lib.ps1");
const INSPECT: &str = include_str!("inspect.ps1");
const PREPARE: &str = include_str!("prepare.ps1");
const HIDE: &str = include_str!("hide.ps1");
const CHECK: &str = include_str!("check.ps1");
const FINISH: &str = include_str!("finish.ps1");

/// The answer of `inspect.ps1`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Windows {
    encrypted: bool,
    domain_controller: bool,
    cards: Vec<Card>,
}

/// A network card with its settings, which the new one gets.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    mac: String,
    #[serde(default)]
    new_mac: String,
    name: String,
    fixed: bool,
    address: String,
    prefix: i64,
    gateway: String,
    dns: Vec<String>,
    category: String,
}

#[derive(Deserialize)]
struct Hidden {
    notes: Vec<String>,
}

/// Saves what happens with a VM, so that everybody can see it.
struct Progress<'a> {
    app: &'a App,
    record: HiddenVm,
}

impl Progress<'_> {
    fn step(&mut self, step: &str) -> anyhow::Result<()> {
        tracing::debug!("anti-sandbox {}: {step}", self.record.vm());
        self.record.set("step", step);
        self.save()
    }

    fn save(&mut self) -> anyhow::Result<()> {
        Ok(self.app.db.save(&mut self.record)?)
    }
}

/// Hides a VM. When something fails, the VM goes back to the state from before.
pub fn hide(app: &App, proxmox: &Proxmox, record: &HiddenVm, wanted: &Enable) {
    let record = record.clone();
    let id = record.vmid();
    let mut progress = Progress { app, record };
    let mut changed = false;
    let done = catch_unwind(AssertUnwindSafe(|| {
        steps(&mut progress, proxmox, wanted, &mut changed)
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("interrupted")));
    let record = &mut progress.record;
    match done {
        Ok(()) => {
            record.set("state", ON).set("step", "");
        }
        Err(e) => {
            let mut error = format!("{e:#}");
            tracing::error!("anti-sandbox {}: {error}", record.vm());
            let mut step = "";
            if changed {
                match back(proxmox, id, true) {
                    Ok(()) => error += ". The VM is back in its old state",
                    Err(e) => {
                        // `disable` can try it again
                        step = "undo";
                        error += &format!(". Going back to the old state failed too: {e:#}");
                    }
                }
            }
            let error: String = error.chars().take(5000).collect();
            record
                .set("state", ERROR)
                .set("step", step)
                .set("error", error);
        }
    }
    record.set("hardware", "");
    if let Err(e) = progress.save() {
        tracing::error!("anti-sandbox: {e:#}");
    }
}

/// Back to the snapshot from before.
pub fn back(proxmox: &Proxmox, id: i64, start: bool) -> anyhow::Result<()> {
    let vm = find_vm(proxmox, id)?;
    ensure!(
        vm.snapshots()?.iter().any(|s| s.name == SNAPSHOT),
        "its snapshot {SNAPSHOT} is gone. Delete the VM and deploy it again to get a normal one"
    );
    if vm.is_running() {
        vm.power("stop", json!({}), 2 * MINUTE)?;
    }
    vm.rollback(SNAPSHOT, 10 * MINUTE)
        .context("Proxmox cannot go back to the snapshot")?;
    if start {
        vm.power("start", json!({}), 2 * MINUTE)?;
    }
    vm.delete_snapshot(SNAPSHOT, 10 * MINUTE)
        .context("the VM is back in its old state, but its snapshot could not be deleted")
}

/// What can be told without looking into the VM.
pub fn check(
    proxmox: &Proxmox,
    id: i64,
    profile: &Profile,
    seed: i64,
) -> anyhow::Result<(Vm, Change)> {
    let vm = find_vm(proxmox, id)?;
    ensure!(
        vm.setting("ostype").starts_with('w'),
        "it is not a Windows VM"
    );
    let change = hardware::change(&vm.config, profile, seed)?;
    Ok((vm, change))
}

fn steps(
    progress: &mut Progress,
    proxmox: &Proxmox,
    wanted: &Enable,
    changed: &mut bool,
) -> anyhow::Result<()> {
    let id = progress.record.vmid();
    let seed = progress.record.seed();
    let profile = identity::find(progress.record.profile()).context("unknown profile")?;

    progress.step("checking")?;
    let (vm, change) = check(proxmox, id, profile, seed)?;
    if !vm.is_running() {
        vm.power("start", json!({}), 2 * MINUTE)?;
    }
    wait_for_agent(&vm, 5 * MINUTE)?;
    let windows: Windows = script(&vm, INSPECT, &json!({}), 2 * MINUTE)?;
    ensure!(
        !windows.domain_controller,
        "it is a domain controller: other VMs need its address and its services"
    );
    ensure!(
        !windows.encrypted,
        "BitLocker is on: with other hardware, Windows would ask for the recovery key"
    );
    let ready: bool = script(&vm, PREPARE, &json!({}), MINUTE)?;
    ensure!(ready, "Windows cannot start from a SATA disk");

    progress.step("taking a snapshot")?;
    turn_off(&vm)?;
    if vm.snapshots()?.iter().any(|s| s.name == SNAPSHOT) {
        vm.delete_snapshot(SNAPSHOT, 10 * MINUTE)?; // of an older try
    }
    vm.take_snapshot(
        SNAPSHOT,
        "Before anti-sandbox. Lanista needs it to turn anti-sandbox off.",
        false,
        10 * MINUTE,
    )?;
    *changed = true;

    progress.step("changing the hardware")?;
    if !change.delete.is_empty() {
        vm.configure(json!({"delete": change.delete}))?;
    }
    vm.configure(change.set.clone())?;
    set_arguments(progress)?;

    progress.step("starting Windows with the new hardware")?;
    vm.power("start", json!({}), 2 * MINUTE)?;
    wait_for_agent(&vm, 10 * MINUTE).context("Windows did not start with the new hardware")?;

    progress.step("cleaning Windows")?;
    let mut cards = windows.cards;
    cards.retain_mut(|card| {
        let new = change.cards.iter().find(|(old, _)| *old == card.mac);
        card.new_mac = new.map(|(_, new)| new.clone()).unwrap_or_default();
        new.is_some()
    });
    let settings = json!({
        "cards": cards, "seed": seed, "owner": owner(wanted, seed), "organization": wanted.organization,
        "installed": Utc::now().timestamp() - (120 + seed % 200) * 24 * 60 * 60 - seed % 80_000,
        "dropFiles": wanted.drop_files, "browserData": wanted.browser_data,
    });
    let hidden: Hidden = script(&vm, HIDE, &settings, 10 * MINUTE)?;
    progress.record.set("notes", json!(hidden.notes));

    progress.step("checking the result")?;
    let remaining: Vec<String> = script(&vm, CHECK, &json!({}), 3 * MINUTE)?;
    progress.record.set("remaining", json!(remaining));

    progress.step("removing the guest agent")?;
    finish(&vm)?;
    let mut settings = json!({"agent": "0"});
    let tags = vm.setting("tags");
    settings["tags"] = if tags.is_empty() {
        TAG.into()
    } else {
        format!("{tags};{TAG}").into()
    };
    vm.configure(settings)?;
    vm.power("start", json!({}), 2 * MINUTE)?;
    Ok(())
}

/// Somebody must own it: Windows shows the name in its settings.
fn owner(wanted: &Enable, seed: i64) -> String {
    const NAMES: [&str; 8] = [
        "Anna Berg",
        "Daniel Weber",
        "Emma Clark",
        "James Miller",
        "Laura Jensen",
        "Mark Evans",
        "Peter Novak",
        "Sarah Lewis",
    ];
    let text = wanted.owner.trim();
    if text.is_empty() {
        return NAMES[seed.unsigned_abs() as usize % NAMES.len()].into();
    }
    text.into()
}

/// Asks the root service, and waits for its answer.
fn set_arguments(progress: &mut Progress) -> anyhow::Result<()> {
    progress.record.set("hardware", root::WANTED);
    progress.save()?;
    let end = Instant::now() + MINUTE;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let record = HiddenVm::by_id(&progress.app.db, progress.record.id())?;
        progress.record = record.context("the record of the VM is gone")?;
        match progress.record.hardware() {
            root::DONE => return Ok(()),
            root::WANTED if Instant::now() < end => {}
            root::WANTED => bail!("the service lanista-admin does not answer"),
            error => bail!("{error}"),
        }
    }
}

fn turn_off(vm: &Vm) -> anyhow::Result<()> {
    let options = json!({"timeout": 240, "forceStop": 1});
    Ok(vm.power("shutdown", options, 5 * MINUTE)?)
}

/// Waits until the guest agent answers every time: while Windows starts, it answers once and then not for a while.
fn wait_for_agent(vm: &Vm, max: Duration) -> anyhow::Result<()> {
    const IN_A_ROW: usize = 10;
    let end = Instant::now() + max;
    let mut answers = 0;
    while answers < IN_A_ROW {
        match vm.os_info() {
            Ok(_) => answers += 1,
            Err(e) => {
                ensure!(Instant::now() < end, "the guest agent does not answer: {e}");
                answers = 0;
            }
        }
        std::thread::sleep(PAUSE);
    }
    Ok(())
}

/// Asks the guest agent again for a minute when `again` says that this does no harm.
fn patiently<T>(
    again: impl Fn(&PveError) -> bool,
    mut ask: impl FnMut() -> PveResult<T>,
) -> PveResult<T> {
    let end = Instant::now() + MINUTE;
    loop {
        match ask() {
            Err(e) if again(&e) && Instant::now() < end => std::thread::sleep(PAUSE),
            answer => return answer,
        }
    }
}

/// A program that may have started is not started again.
fn exec(vm: &Vm, command: &[&str], max: Duration) -> PveResult<ExecResult> {
    patiently(PveError::is_agent_off, || vm.exec(command, max))
}

/// A script with its settings, as one file. The settings can have any text, so they are encoded.
fn file(script: &str, settings: &Value) -> String {
    let settings = BASE64_STANDARD.encode(settings.to_string());
    format!(
        "$p = ConvertFrom-Json ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{settings}')))\n{LIB}\n{script}"
    )
}

fn send(vm: &Vm, content: &str) -> anyhow::Result<String> {
    let path = format!("C:\\Windows\\Temp\\{}.ps1", crypto::random_string(8));
    patiently(
        |e| e.is_agent_off() || e.is_agent_timeout(),
        || vm.write_file(&path, content),
    )?;
    Ok(path)
}

/// Runs a script as SYSTEM, and reads its answer.
fn script<T: for<'de> Deserialize<'de>>(
    vm: &Vm,
    script: &str,
    settings: &Value,
    max: Duration,
) -> anyhow::Result<T> {
    let path = send(vm, &file(script, settings))?;
    let command = [
        "powershell.exe",
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
        &path,
    ];
    let result = exec(vm, &command, max)?;
    serde_json::from_str(result.out_data.trim()).with_context(|| {
        let text: String = [result.err_data.trim(), result.out_data.trim()]
            .concat()
            .chars()
            .take(500)
            .collect();
        format!(
            "a script in Windows failed (code {}): {text}",
            result.exit_code
        )
    })
}

/// The last script removes the guest agent and turns the VM off. It must go on without the agent that started it.
fn finish(vm: &Vm) -> anyhow::Result<()> {
    let path = send(vm, &file(FINISH, &json!({})))?;
    let start = format!(
        "exit (Invoke-CimMethod Win32_Process Create -Arguments @{{CommandLine='powershell.exe -NoProfile -ExecutionPolicy Bypass -File {path}'}}).ReturnValue"
    );
    let result = exec(
        vm,
        &["powershell.exe", "-NoProfile", "-Command", &start],
        MINUTE,
    )?;
    ensure!(result.exit_code == 0, "the last script did not start");
    let end = Instant::now() + 5 * MINUTE;
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if !vm.is_on()? {
            return Ok(());
        }
        ensure!(Instant::now() < end, "Windows did not turn itself off");
    }
}
