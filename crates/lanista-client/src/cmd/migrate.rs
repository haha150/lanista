use anyhow::Result;
use serde::Deserialize;

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::ResultMessage;
use crate::root::{Ctx, Exit};
use crate::utils::{decode, read_word};
use crate::{out, outln};

const LINE: &str = "================================================================";

pub fn register(root: &mut Command) {
    let sdn = Command::new("sdn", "SDN migration commands")
        .long("Commands for migrating from bridge-based networking to SDN VNets")
        .sub(
            Command::new("status", "Check SDN migration status")
                .long(
                    "Check the current status of SDN migration.\n\t\nThis command displays:\n\
                     - Whether SDN zone exists\n\
                     - Whether NAT VNet exists\n\
                     - Cluster mode status\n\
                     - Whether migration is needed\n\
                     - Current SDN zone name",
                )
                .args(Args::None)
                .run(status),
        )
        .sub(
            Command::new("run", "Run SDN migration")
                .long(
                    "Migrate Lanista from bridge-based networking to SDN VNets.\n\t\nThis is recommended for:\n\
                     - Proxmox deployments that have joined a cluster\n\n\
                     After migration:\n\
                     - Range VNets will be created as SDN VNets (r1, r2, etc.)\n\
                     - The NAT network will use the 'lanista-nat' VNet\n\
                     - Old vmbr interfaces can be manually removed after verification\n\n\
                     In cluster mode, the SDN zone must be pre-configured with correct VXLAN peer IPs.",
                )
                .args(Args::None)
                .flag(Flag::bool("no-prompt", "Skip confirmation prompt"))
                .run(run),
        );
    root.add(
        Command::new("migrate", "Migration commands")
            .long("Commands for migrating Lanista data and infrastructure")
            .sub(sdn),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Status {
    sdn_zone_exists: bool,
    nat_vnet_exists: bool,
    needs_migration: bool,
    cluster_mode: bool,
    requires_manual_zone: bool,
    current_sdn_zone: String,
    lanista_nat_interface: String,
    message: String,
}

fn status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let body = ctx.client()?.get("/migrate/sdn/status")?;
    let Some(body) = ctx.show(body) else {
        return Ok(());
    };
    let status: Status = decode(&body)?;
    outln!("{LINE}\nCURRENT SDN MIGRATION STATUS:\n{LINE}");
    outln!("SDN Zone Exists: {}", status.sdn_zone_exists);
    outln!("NAT VNet Exists: {}", status.nat_vnet_exists);
    outln!("Cluster Mode: {}", status.cluster_mode);
    outln!("Needs Migration: {}", status.needs_migration);
    outln!("Current SDN Zone: {}", status.current_sdn_zone);
    if !status.lanista_nat_interface.is_empty() {
        outln!("Lanista NAT Interface: {}", status.lanista_nat_interface);
    }
    if !status.message.is_empty() {
        outln!("\nMessage: {}", status.message);
    }
    outln!("{LINE}");
    Ok(())
}

fn run(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let status: Status = decode(&ctx.client()?.get("/migrate/sdn/status")?)?;
    if !status.needs_migration {
        outln!("{LINE}\nNO MIGRATION NEEDED\n{LINE}");
        if status.message.is_empty() {
            outln!("No migration status message returned from the API.");
        } else {
            outln!("\n{}", status.message);
        }
        outln!("{LINE}");
        return Ok(());
    }
    if status.requires_manual_zone {
        outln!("{LINE}\nMANUAL ZONE CREATION REQUIRED\n{LINE}");
        if !status.message.is_empty() {
            outln!("{}", status.message);
        }
        outln!("{LINE}");
        return Err(Exit(1).into());
    }
    if !m.bool("no-prompt") {
        outln!("{LINE}\nSDN MIGRATION\n{LINE}");
        outln!(
            "This will migrate your Lanista installation from bridge-based\nnetworking to SDN VXLAN VNets.\n"
        );
        outln!("After migration:");
        outln!("- Range VNets will be created as SDN VNets (r1, r2, etc.)");
        outln!("- The NAT network will use the 'lannat' VNet");
        outln!("- Old vmbr interfaces can be manually removed after verification\n");
        out!("Press ENTER to continue or Ctrl+C to abort: ");
        read_word();
    }
    let answer = ctx.client()?.send_empty("POST", "/migrate/sdn");
    let done: ResultMessage = decode(&ctx.finish(answer)?)?;
    outln!("{LINE}\nMIGRATION COMPLETE - MANUAL STEPS REQUIRED:\n{LINE}");
    outln!("{}\n", done.result);
    outln!("1. Verify all VMs are accessible on their new VNet interfaces");
    outln!("2. Test range connectivity (ping router, access VMs)");
    outln!("3. Once verified, remove old bridge entries from /etc/network/interfaces:");
    outln!("   - Look for lines containing \"vmbr1XXX\" where XXX is 001-254");
    outln!("   - Remove the associated \"auto\", \"iface\", and route entries");
    outln!("{LINE}");
    Ok(())
}
