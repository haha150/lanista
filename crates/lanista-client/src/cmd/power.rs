use anyhow::Result;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::root::Ctx;
use crate::utils::print_result;

pub fn register(root: &mut Command) {
    let command = |name, short| {
        let names = Flag::str(
            "name",
            "VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough",
        );
        Command::new(name, short)
            .args(Args::None)
            .flag(names.short('n').required())
    };
    root.add(
        Command::new("power", "Control the power state of range VMs")
            .sub(command("shutdown", "Shut down range VMs cleanly").run(|ctx, m| power(ctx, m, "shutdown", false)))
            .sub(
                command("restart", "Restart range VMs cleanly")
                    .flag(Flag::bool("force", "for a VM that hangs: like the reset button, without shutting down"))
                    .run(|ctx, m| power(ctx, m, "restart", m.bool("force"))),
            )
            .sub(command("on", "Power on range VMs").run(|ctx, m| power(ctx, m, "poweron", false)))
            .sub(
                command("off", "Power off range VMs at once, like pulling the plug (use shutdown when you can)")
                    .run(|ctx, m| power(ctx, m, "poweroff", false)),
            ),
    );
}

fn power(ctx: &mut Ctx, m: &Matches, action: &str, force: bool) -> Result<()> {
    let machines: Vec<&str> = m.str("name").split(',').collect();
    let mut body = json!({"machines": machines});
    if force {
        body["force"] = true.into();
    }
    print_result(&ctx.put(&format!("/range/{action}"), &body)?)
}
