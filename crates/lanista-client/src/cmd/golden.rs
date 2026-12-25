use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cli::{Args, Command, Flag, Matches};
use crate::outln;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{decode, escape, print_result};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("golden", "Save a deployed range and deploy copies of it in minutes")
            .long(
                "A golden range is a full copy of every VM of a deployed range (except the router), kept as\n\
                 Proxmox templates. Ranges that use it are fast linked clones of machines that are already set up.\n\
                 Golden ranges are visible to all users of this server, like templates.",
            )
            .sub(
                Command::new("create <name>", "Save the current range (power its VMs off first)")
                    .example("  lanista power off -n all && lanista golden create corp-lab")
                    .args(Args::Exact(1))
                    .flag(Flag::str("description", "free-text description"))
                    .run(create),
            )
            .sub(Command::new("list", "List golden ranges").args(Args::None).run(list))
            .sub(
                Command::new("apply <name>", "Make the current range use a golden range (replaces its config)")
                    .args(Args::Exact(1))
                    .run(|ctx, m| {
                        print_result(&ctx.post(&format!("/golden/{}/apply", escape(&m.args[0])), &json!({}))?)
                    }),
            )
            .sub(
                Command::new("rm <name>", "Delete a golden range and its templates")
                    .args(Args::Exact(1))
                    .run(|ctx, m| print_result(&ctx.delete(&format!("/golden/{}", escape(&m.args[0])))?)),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Golden {
    name: String,
    description: String,
    source_range: String,
    status: String,
    error: String,
    warnings: Vec<String>,
    vms: Vec<Value>,
    created_by: String,
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({"name": m.args[0], "description": m.str("description")});
    let golden: Golden = decode(&ctx.post("/golden", &body)?)?;
    outln!(
        "Saving {} VM(s) as golden range {}. This takes a while: check with `lanista golden list`. \
         Keep the VMs off until it is ready.",
        golden.vms.len(),
        golden.name
    );
    for warning in golden.warnings {
        outln!("Warning: {warning}");
    }
    Ok(())
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let all: Vec<Golden> = decode(&ctx.get("/golden")?)?;
    let mut table =
        Table::new(["Name", "Status", "VMs", "Saved from", "By", "Description"]).no_wrap();
    for golden in all {
        let status = if golden.error.is_empty() {
            golden.status
        } else {
            format!("{}: {}", golden.status, golden.error)
        };
        let vms = golden.vms.len().to_string();
        table.row([
            golden.name,
            status,
            vms,
            golden.source_range,
            golden.created_by,
            golden.description,
        ]);
    }
    table.print();
    Ok(())
}
