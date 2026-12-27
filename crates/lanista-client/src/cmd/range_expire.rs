use anyhow::{Result, bail};
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::Expiry;
use crate::root::Ctx;
use crate::utils::{confirm, decode, with_param};
use crate::{error, outln};

const PATH: &str = "/range/expiry";

pub fn register(root: &mut Command) {
    root.at(&["range"]).add(
        Command::new("expire", "Delete all VMs of a range at a date (its end date)")
            .long(
                "The end date of a range: at that time Lanista deletes all its VMs, like `lanista range rm`. The range, its\n\
                 config and who has access stay. Without a subcommand: show the end date.",
            )
            .args(Args::None)
            .run(|ctx, _| show(&ctx.get(PATH)?))
            .sub(
                Command::new("set", "Set the end date")
                    .long(
                        "Set the end date. Shows which VMs would be deleted and when, and asks before it does anything.\n\n\
                         A deploy does not change the end date.",
                    )
                    .example(
                        "  lanista range expire set --in 5d\n  \
                         lanista range expire set --at \"2027-01-08 18:00\"",
                    )
                    .args(Args::None)
                    .flags([
                        Flag::str("in", "how long from now, like 5d, 12h or 1w2d"),
                        Flag::str("at", "date and time in the time zone of the server, like \"2027-01-08 18:00\""),
                        Flag::bool("no-prompt", "skip the confirmation prompt"),
                    ])
                    .run(set),
            )
            .sub(
                Command::new("off", "Remove the end date")
                    .args(Args::None)
                    .run(|ctx, _| show(&ctx.delete(PATH)?)),
            ),
    );
}

fn set(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (name, value) = match (m.str("in").trim(), m.str("at").trim()) {
        ("", "") => bail!("Use --in 5d or --at \"2027-01-08 18:00\""),
        (span, "") => ("in", span),
        ("", time) => ("at", time),
        _ => bail!("Use either --in or --at, not both"),
    };
    // The server knows its time zone and the VMs. What it says now is what gets set, also when the question waits
    let plan = ctx.quietly(|ctx| ctx.get(&with_param(PATH, name, value)))?;
    let plan: Expiry = decode(&plan)?;
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! {} !!!\n\nDo you want to continue? (y/N): ",
            plan.message
        ))?;
    }
    let body = ctx.put(PATH, &json!({"at": plan.expires_at}))?;
    show(&body)?;
    outln!("To keep the VMs: lanista range expire off");
    Ok(())
}

fn show(body: &[u8]) -> Result<()> {
    let expiry: Expiry = decode(body)?;
    outln!("{}", expiry.message);
    if !expiry.error.is_empty() {
        error!("Lanista could not delete the VMs: {}", expiry.error);
    }
    Ok(())
}
