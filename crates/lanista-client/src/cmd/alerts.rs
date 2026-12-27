use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Matches};
use crate::models::ResultMessage;
use crate::root::{Ctx, Exit};
use crate::table::Table;
use crate::utils::{decode, escape, read_word};
use crate::{out, outln};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("alerts", "What needs an admin: full disks, failed backups, new versions (admin only)")
            .long(
                "What needs an admin: full disks, failed backups, new versions (admin only).\n\n\
                 Lanista looks every ten minutes, and can send alerts by e-mail, Discord, Slack, Teams, Telegram and more.",
            )
            .sub(
                Command::new("status", "Show the alerts, how full the disks are, and where alerts are sent")
                    .long(
                        "Show the alerts, how full the disks are, and where alerts are sent.\n\n\
                         Ends with an error when there is a problem.",
                    )
                    .aliases(&["list"])
                    .args(Args::None)
                    .run(status),
            )
            .sub(
                Command::new("add [address]", "Send alerts to this address too")
                    .long(
                        "Send alerts to this address too. It gets a test message, and is only added when that works.\n\n\
                         The addresses are those of `notify.urls` in a range config. Without one the command asks for it,\n\
                         so that a password in it does not get into the history of your shell.",
                    )
                    .example(
                        "  lanista alerts add 'smtp://user:password@mail.example.com:587/?fromAddress=lanista@example.com&toAddresses=me@example.com'\n  \
                         lanista alerts add 'discord://token@webhookid'",
                    )
                    .args(Args::AtMost(1))
                    .run(add),
            )
            .sub(
                Command::new("rm <id>", "Stop sending alerts to an address")
                    .aliases(&["remove"])
                    .args(Args::Exact(1))
                    .run(remove),
            )
            .sub(
                Command::new("test", "Send a test message to all addresses")
                    .args(Args::None)
                    .run(test),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
    alerts: Vec<Alert>,
    disks: Vec<Disk>,
    disk_warning_percent: i64,
    addresses: Vec<Address>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Alert {
    text: String,
    problem: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Disk {
    name: String,
    node: String,
    used: i64,
    total: i64,
    percent: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Address {
    id: String,
    service: String,
    to: String,
}

#[allow(clippy::cast_precision_loss)]
fn gigabytes(bytes: i64) -> String {
    format!("{:.0} GB", bytes as f64 / 1e9)
}

fn status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let body = ctx.client()?.get("/alerts")?;
    let s: Status = decode(&body)?;
    if ctx.show(body).is_some() {
        for alert in &s.alerts {
            outln!(
                "{} {}",
                if alert.problem { "⚠️ " } else { "ℹ️ " },
                alert.text
            );
        }
        if s.alerts.is_empty() {
            outln!("There are no alerts.");
        }
        outln!("");
        let mut table = Table::new(["Disk", "Node", "Used", "Free", "Size"]);
        for d in &s.disks {
            table.row([
                d.name.clone(),
                d.node.clone(),
                format!("{}%", d.percent),
                gigabytes(d.total - d.used),
                gigabytes(d.total),
            ]);
        }
        table.print();
        if s.disk_warning_percent > 0 {
            outln!(
                "There is an alert when a disk is {}% full.",
                s.disk_warning_percent
            );
        } else {
            outln!("Alerts about full disks are off.");
        }
        outln!("");
        if s.addresses.is_empty() {
            outln!("Alerts are not sent anywhere. Add an address with: lanista alerts add");
        } else {
            let mut table = Table::new(["ID", "Sent with", "To"]);
            for a in &s.addresses {
                table.row([a.id.clone(), a.service.clone(), a.to.clone()]);
            }
            table.print();
        }
    }
    if s.alerts.iter().any(|a| a.problem) {
        return Err(Exit(1).into());
    }
    Ok(())
}

fn finish(ctx: &mut Ctx, answer: Result<Vec<u8>>) -> Result<()> {
    let body = ctx.finish(answer)?;
    if let Some(body) = ctx.show(body) {
        let done: ResultMessage = decode(&body)?;
        outln!("{}", done.result);
    }
    Ok(())
}

fn add(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let address = match m.args.first() {
        Some(address) => address.clone(),
        None => {
            out!("Address: ");
            read_word()
        }
    };
    if address.is_empty() {
        bail!("the address is missing");
    }
    let answer = ctx
        .client()?
        .post("/alerts/addresses", &json!({"url": address}));
    finish(ctx, answer)
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = format!("/alerts/addresses/{}", escape(&m.args[0]));
    let answer = ctx.client()?.delete(&path);
    finish(ctx, answer)
}

fn test(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let answer = ctx.client()?.send_empty("POST", "/alerts/test");
    finish(ctx, answer)
}
