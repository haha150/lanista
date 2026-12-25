//! `lanista range plan`: preview what a deploy would change.

use std::collections::HashMap;

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::out;
use crate::root::{Ctx, Exit};
use crate::utils::{decode, read_file};

pub fn register(root: &mut Command) {
    root.at(&["range"]).add(
        Command::new("plan", "Show what a deploy would change, without changing anything")
            .long(
                "Compares the saved range config (or a local file with -f, which is not saved) with the\n\
                 deployed VMs, and checks validation, quotas and testing mode.\n\n\
                 A deploy creates missing VMs and configures existing ones again. It does not change the CPU,\n\
                 RAM, VLAN or template of existing VMs, and does not delete VMs you removed from the config;\n\
                 the plan points these out. Exits with status 2 if a deploy would be refused.",
            )
            .args(Args::None)
            .flag(Flag::str("file", "plan this local config file instead of the saved one").short('f'))
            .run(run),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Vm {
    name: String,
    action: String,
    template: String,
    ip: String,
    cpus: i64,
    ram: i64,
    notes: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Plan {
    #[serde(rename = "rangeID")]
    range_id: String,
    vms: Vec<Vm>,
    summary: HashMap<String, i64>,
    problems: Vec<String>,
    warnings: Vec<String>,
}

fn run(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut body = json!({});
    if !m.str("file").is_empty() {
        body["config"] = String::from_utf8_lossy(&read_file(m.str("file"))?).into();
    }
    let plan: Plan = decode(&ctx.post("/range/plan", &body)?)?;
    out!("{}", render(&plan));
    if plan.problems.is_empty() {
        Ok(())
    } else {
        Err(Exit(2).into())
    }
}

/// + is created, ~ configured again, ! left over.
fn render(plan: &Plan) -> String {
    let mut out = format!("Plan for range {}\n\n", plan.range_id);
    for vm in &plan.vms {
        let sign = match vm.action.as_str() {
            "create" => "+",
            "configure" => "~",
            "leftover" => "!",
            _ => "",
        };
        let mut details = vec![vm.ip.clone(), vm.template.clone()];
        if vm.cpus > 0 {
            details.push(format!("{} CPU, {} GB", vm.cpus, vm.ram));
        }
        details.retain(|detail| !detail.is_empty());
        out += &format!(
            "  {sign} {:<10} {}  ({})\n",
            vm.action,
            vm.name,
            details.join(", ")
        );
        for note in &vm.notes {
            out += &format!("      {note}\n");
        }
    }
    let count = |action: &str| plan.summary.get(action).copied().unwrap_or(0);
    let (create, configure, leftover) = (count("create"), count("configure"), count("leftover"));
    out += &format!(
        "\n{create} to create, {configure} to configure again, {leftover} not in the config\n"
    );
    out.extend(
        plan.warnings
            .iter()
            .map(|text| format!("\nWarning: {text}\n")),
    );
    out.extend(
        plan.problems
            .iter()
            .map(|text| format!("\nProblem: {text}\n")),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders() {
        let plan = decode(
            br#"{"rangeID":"RA","vms":[
                {"name":"RA-kali","action":"create","template":"kali","ip":"10.2.99.1","cpus":2,"ram":4},
                {"name":"RA-dc","action":"configure","ip":"10.2.10.11","notes":["will not change: x"]}],
                "summary":{"create":1,"configure":1},"problems":["quota"],"warnings":null}"#,
        );
        let want = "Plan for range RA\n\n\
                    \x20 + create     RA-kali  (10.2.99.1, kali, 2 CPU, 4 GB)\n\
                    \x20 ~ configure  RA-dc  (10.2.10.11)\n\
                    \x20     will not change: x\n\n\
                    1 to create, 1 to configure again, 0 not in the config\n\n\
                    Problem: quota\n";
        assert_eq!(render(&plan.unwrap()), want);
    }
}
