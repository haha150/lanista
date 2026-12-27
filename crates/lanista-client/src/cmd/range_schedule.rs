use anyhow::{Result, ensure};
use serde_json::json;

use super::range::server_time;
use crate::cli::{Args, Command, Flag, Matches};
use crate::models::Schedule;
use crate::outln;
use crate::root::Ctx;
use crate::table::{Align, Table};
use crate::utils::decode;

const PATH: &str = "/range/schedule";

pub fn register(root: &mut Command) {
    root.at(&["range"]).add(
        Command::new("schedule", "Turn the VMs of a range on and off at fixed times")
            .long(
                "Turn the VMs of a range on and off at fixed times. Without a subcommand: show the schedule.\n\n\
                 The times are in the time zone of the server, which the answer names. Lanista acts once at each time:\n\
                 VMs that you turn on or off afterwards stay as they are.",
            )
            .args(Args::None)
            .run(|ctx, _| show(&ctx.get(PATH)?))
            .sub(
                Command::new("set", "Set the times and days")
                    .long(
                        "Set the times and days. This replaces the schedule that the range has.\n\n\
                         Leave out --start or --stop if only one of them should happen. A stop that is earlier than the\n\
                         start is on the next day.",
                    )
                    .example(
                        "  lanista range schedule set --start 08:00 --stop 18:00 --days mon-fri\n  \
                         lanista range schedule set --stop 20:00",
                    )
                    .args(Args::None)
                    .flags([
                        Flag::str("start", "when to turn the VMs on, like 08:00"),
                        Flag::str("stop", "when to shut the VMs down, like 18:00"),
                        Flag::str("days", "the days, like mon-fri or mon,wed,sat (default: every day)"),
                    ])
                    .run(set),
            )
            .sub(
                Command::new("off", "Remove the schedule")
                    .args(Args::None)
                    .run(|ctx, _| show(&ctx.delete(PATH)?)),
            ),
    );
}

fn set(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (start, stop) = (m.str("start"), m.str("stop"));
    ensure!(
        !start.is_empty() || !stop.is_empty(),
        "Use --start, --stop or both, for example: --start 08:00 --stop 18:00 --days mon-fri"
    );
    let days: Vec<&str> = m.str("days").split(',').filter(|d| !d.is_empty()).collect();
    let body = json!({"start": start, "stop": stop, "days": days});
    show(&ctx.put(PATH, &body)?)
}

fn show(body: &[u8]) -> Result<()> {
    let schedule: Schedule = decode(body)?;
    outln!("{}", schedule.message);
    if schedule.start.is_empty() && schedule.stop.is_empty() {
        return Ok(());
    }
    let or_never = |text: String| if text.is_empty() { "-".into() } else { text };
    let mut table = Table::new(["", "Time", "Next"]).align(Align::Center);
    for (what, time, next) in [
        ("On", schedule.start, schedule.next_start),
        ("Off", schedule.stop, schedule.next_stop),
    ] {
        table.row([
            what.to_owned(),
            or_never(time),
            or_never(server_time(&next)),
        ]);
    }
    table.print();
    Ok(())
}
