use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::outln;
use crate::root::Ctx;
use crate::table::{Align, Table};
use crate::utils::decode;

pub fn register(root: &mut Command) {
    let timeout = Flag::str(
        "timeout",
        "Inactivity timeout duration (e.g., '4h', '30m', '0' to disable)",
    );
    root.at(&["range"]).add(
        Command::new("auto-shutdown", "Manage range auto-shutdown settings")
            .sub(
                Command::new("get", "Get current range auto-shutdown settings")
                    .args(Args::None)
                    .run(|ctx, _| show(&ctx.get(PATH)?)),
            )
            .sub(
                Command::new("set", "Set range auto-shutdown timeout")
                    .args(Args::None)
                    .flag(timeout.short('t').required())
                    .run(|ctx, m: &Matches| {
                        change(ctx, m.str("timeout"), "Range auto-shutdown settings updated successfully")
                    }),
            )
            .sub(
                Command::new("reset", "Reset range auto-shutdown timeout to server default")
                    .long(
                        "Reset the per-range auto-shutdown timeout override so the range falls back to the server default.\n\n\
                         \x20 lanista range auto-shutdown reset",
                    )
                    .args(Args::None)
                    .run(|ctx, _| change(ctx, "", "Auto-shutdown timeout reset to server default")),
            ),
    );
}

const PATH: &str = "/range/auto-shutdown";

fn change(ctx: &mut Ctx, timeout: &str, done: &str) -> Result<()> {
    let body = ctx.put(PATH, &json!({"autoShutdownTimeout": timeout}))?;
    outln!("{done}");
    show(&body)
}

fn show(body: &[u8]) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Timeout {
        server_default: String,
        range_override: String,
        effective: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Answer {
        auto_shutdown_timeout: Timeout,
    }
    let timeout = decode::<Answer>(body)?.auto_shutdown_timeout;
    let mut table = Table::new(["Setting", "Server Default", "Range Override", "Effective"])
        .align(Align::Center);
    table.row([
        "Auto Shutdown Timeout".into(),
        timeout.server_default,
        timeout.range_override,
        timeout.effective,
    ]);
    table.print();
    Ok(())
}
