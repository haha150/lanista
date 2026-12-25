use anyhow::{Result, anyhow};

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::{Range, Vm};
use crate::outln;
use crate::root::Ctx;
use crate::utils::{confirm, decode, is_rejected, print_result};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("vm", "Perform actions on VMs")
            .sub(
                Command::new("destroy <VM name or ID>", "Destroy a VM")
                    .long("Destroy a VM. The VM will be stopped if running and then permanently deleted.")
                    .aliases(&["rm", "delete"])
                    .args(Args::Exact(1))
                    .flag(Flag::bool("no-prompt", "skip the confirmation prompt"))
                    .run(destroy),
            )
            .sub(
                Command::new(
                    "console <VM name or ID>",
                    "Print the link to a VM's screen, to use when the network or login of the VM is broken",
                )
                .args(Args::Exact(1))
                .run(console),
            ),
    );
}

impl Range {
    /// Accepts a Proxmox ID, a full VM name, or the part after the range ID (web01 for ALI-web01).
    pub fn find_vm(&self, name: &str) -> Result<&Vm> {
        let find = |name: &str| {
            let is_it = |vm: &&Vm| {
                vm.name.to_lowercase() == name.to_lowercase() || vm.proxmox_id.to_string() == name
            };
            self.vms.iter().find(is_it)
        };
        find(name)
            .or_else(|| find(&format!("{}-{name}", self.range_id)))
            .ok_or_else(|| {
                let names: Vec<&str> = self.vms.iter().map(|vm| vm.name.as_str()).collect();
                anyhow!(
                    "range {} has no VM {name}. VMs: {}",
                    self.range_id,
                    names.join(", ")
                )
            })
    }
}

impl Ctx {
    /// The selected range.
    pub fn read_range(&self) -> Result<Range> {
        let body = self.client()?.get(&self.path("/range"));
        decode(&body.map_err(|e| {
            if is_rejected(&e) {
                anyhow!("Unable to read the range")
            } else {
                e
            }
        })?)
    }

    /// The ID of a VM and how to call it. An ID is used as it is, so that VMs outside the range work too.
    fn resolve_vm(&self, name: &str) -> Result<(i64, String)> {
        if let Ok(id) = name.parse() {
            return Ok((id, name.to_owned()));
        }
        let range = self.read_range()?;
        let vm = range.find_vm(name)?;
        Ok((vm.proxmox_id, format!("{} ({})", vm.name, vm.proxmox_id)))
    }

    /// Turns "web01,104" into IDs. Nothing given means all VMs, which the server fills in.
    pub fn resolve_vms(&self, list: &str) -> Result<Vec<i64>> {
        let (mut ids, mut range) = (vec![], None);
        for name in list
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            if let Ok(id) = name.parse() {
                ids.push(id);
                continue;
            }
            let range = match &mut range {
                Some(range) => range,
                None => range.insert(self.read_range()?),
            };
            ids.push(range.find_vm(name)?.proxmox_id);
        }
        Ok(ids)
    }
}

fn destroy(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (id, name) = ctx.resolve_vm(&m.args[0])?;
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! This will permanently destroy VM {name} !!!\nThe VM will be stopped if running and then deleted.\n\n\
             Do you want to continue? (y/N): "
        ))?;
    }
    print_result(&ctx.delete(&format!("/vm/{id}"))?)
}

fn console(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (id, _) = ctx.resolve_vm(&m.args[0])?;
    outln!("{}/ui/#/console/{id}", ctx.url.trim_end_matches('/'));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_vms() {
        let vm = |name: &str, id| Vm {
            name: name.into(),
            proxmox_id: id,
            ..Vm::default()
        };
        let range = Range {
            range_id: "ALI".into(),
            vms: vec![vm("ALI-web01", 104), vm("web02", 105)],
            ..Range::default()
        };
        for (name, want) in [
            ("ALI-web01", 104),
            ("web01", 104),
            ("WEB01", 104),
            ("104", 104),
            ("web02", 105),
        ] {
            assert_eq!(range.find_vm(name).unwrap().proxmox_id, want, "{name}");
        }
        for name in ["web", "ALI", ""] {
            let error = range.find_vm(name).unwrap_err().to_string();
            assert_eq!(
                error,
                format!("range ALI has no VM {name}. VMs: ALI-web01, web02")
            );
        }
    }
}
