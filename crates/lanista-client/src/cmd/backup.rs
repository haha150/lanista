use anyhow::Result;
use serde::Deserialize;

use crate::cli::{Args, Command, Matches};
use crate::models::ResultMessage;
use crate::outln;
use crate::root::{Ctx, Exit};
use crate::utils::decode;

pub fn register(root: &mut Command) {
    root.add(
        Command::new("backup", "Backups of Lanista itself (admin only)")
            .long(
                "Backups of Lanista itself: users, ranges, settings, roles, templates and keys, but not the VMs (admin only).\n\n\
                 Turn them on, and put one back, on the server:\n\n\
                 \x20 sudo lanista-server --backup-daily FOLDER\n\
                 \x20 sudo lanista-server --restore FILE",
            )
            .sub(
                Command::new("status", "Show whether there are daily backups, and how the last one went")
                    .long(
                        "Show whether there are daily backups, and how the last one went.\n\n\
                         Ends with an error when the last one failed or is more than two days old.",
                    )
                    .args(Args::None)
                    .run(status),
            )
            .sub(
                Command::new("run", "Make a backup now, in the folder of the daily backups")
                    .args(Args::None)
                    .run(run),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
    daily: bool,
    directory: String,
    keep: i64,
    last_time: String,
    last_file: String,
    last_size: i64,
    same_disk: bool,
    late: bool,
    error: String,
}

fn status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let body = ctx.client()?.get("/backups")?;
    let s: Status = decode(&body)?;
    if ctx.show(body).is_some() {
        if s.daily {
            outln!("Every day, in {} (the newest {} stay)", s.directory, s.keep);
        } else {
            outln!("There are no daily backups. Turn them on, on the server:");
            outln!("  sudo lanista-server --backup-daily FOLDER");
        }
        if !s.last_time.is_empty() {
            #[allow(clippy::cast_precision_loss)]
            let size = s.last_size as f64 / 1e6;
            outln!("Last: {}, {} ({size:.1} MB)", s.last_time, s.last_file);
        }
        if !s.error.is_empty() {
            outln!("Problem: {}", s.error);
        } else if s.late {
            outln!("Problem: there was no backup for more than two days");
        }
        if s.same_disk && s.daily {
            outln!("Warning: they are on the same disk as Lanista, and get lost with it");
        }
    }
    if s.late || !s.error.is_empty() {
        return Err(Exit(1).into());
    }
    Ok(())
}

fn run(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let answer = ctx.client()?.send_empty("POST", "/backups");
    let body = ctx.finish(answer)?;
    if let Some(body) = ctx.show(body) {
        let done: ResultMessage = decode(&body)?;
        outln!("{}", done.result);
    }
    Ok(())
}
