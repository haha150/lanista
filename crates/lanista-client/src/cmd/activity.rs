use anyhow::Result;
use serde::Deserialize;

use crate::cli::{Args, Command, Flag, Matches};
use crate::outln;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{Time, decode, with_param};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("activity", "Who did what: deployed, deleted, shared, … (admin only)")
            .long(
                "Who did what: deployed, deleted, shared, … (admin only)\n\n\
                 The newest is at the end. Every change through the command line, the web UI and the API is kept for a year.",
            )
            .example("  lanista activity --by BOB\n  lanista activity --about RANGE1 -n 500")
            .args(Args::None)
            .flag(Flag::str("by", "only what this user did"))
            .flag(Flag::str("about", "only what was done to this range"))
            .flag(Flag::int("number", "how many lines, 1000 at most").short('n').default("50"))
            .run(run),
    );
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    time: Time,
    user: String,
    for_user: String,
    action: String,
    range: String,
    details: String,
}

fn run(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut path = with_param("/activity", "limit", m.int("number"));
    for (flag, name) in [("by", "user"), ("about", "range")] {
        if !m.str(flag).is_empty() {
            path = with_param(&path, name, m.str(flag));
        }
    }
    // Not `ctx.get`: that is about the selected range
    let body = ctx.client()?.get(&path)?;
    let Some(body) = ctx.show(body) else {
        return Ok(());
    };
    let entries: Vec<Entry> = decode(&body)?;
    if entries.is_empty() {
        outln!("Nothing yet.");
        return Ok(());
    }
    let mut table = Table::new(["Time", "User", "What", "Range", "Details"]);
    for e in entries.into_iter().rev() {
        let user = if e.for_user.is_empty() {
            e.user
        } else {
            format!("{} for {}", e.user, e.for_user)
        };
        table.row([
            e.time.local("%Y-%m-%d %H:%M"),
            user,
            e.action,
            e.range,
            e.details,
        ]);
    }
    table.print();
    Ok(())
}
