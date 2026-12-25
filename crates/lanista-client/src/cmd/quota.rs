use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::cli::{Args, Command, Flag, Matches, quote};
use crate::outln;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{decode, print_result, split_ids};

pub fn register(root: &mut Command) {
    let limits = || {
        [
            Flag::int("ram", "RAM limit in GB"),
            Flag::int("cpu", "CPU core limit"),
            Flag::int("vms", "VM count limit"),
            Flag::int("ranges", "range count limit"),
        ]
    };
    let resets = || {
        [
            Flag::bool("ram", "reset RAM quota"),
            Flag::bool("cpu", "reset CPU quota"),
            Flag::bool("vms", "reset VMs quota"),
            Flag::bool("ranges", "reset ranges quota"),
        ]
    };
    let user = |usage| Flag::str("userid", usage).short('i').required();
    let group = |usage| Flag::str("group", usage).short('g').required();
    root.add(
        Command::new("quotas", "Perform actions related to quotas")
            .aliases(&["quota"])
            .sub(
                Command::new("view [users|groups|defaults]", "View effective quotas and current usage")
                    .long(
                        "Display effective quota limits and current resource usage.\n\n\
                         \x20 lanista quotas view            View your own quotas\n\
                         \x20 lanista quotas view users      View all users' quotas (admin only)\n\
                         \x20 lanista quotas view groups     View all groups' default quotas (admin only)\n\
                         \x20 lanista quotas view defaults   View system-wide default quotas (admin only)",
                    )
                    .aliases(&["status", "show"])
                    .args(Args::Between(0, 1))
                    .run(view),
            )
            .sub(
                Command::new("user", "Perform quota actions for a specific user (admin only)")
                    .sub(
                        Command::new("set", "Set per-user quota overrides (admin only)")
                            .long(
                                "Set resource quota limits for one or more users. For multiple users,\n\
                                 provide comma-separated userIDs (e.g., -i \"su,eh,nu\"). Only provide flags\n\
                                 for the quotas you want to change. Use \"lanista quotas user reset\" to remove limits.",
                            )
                            .args(Args::None)
                            .flag(user("the UserID of the user to set quotas for"))
                            .flags(limits())
                            .run(|ctx, m| change(ctx, m, &USER, false)),
                    )
                    .sub(
                        Command::new("reset", "Remove per-user quota overrides (admin only)")
                            .long(
                                "Remove resource quota limits for one or more users, returning them to\n\
                                 group or system defaults. Specify which quotas to reset with flags, or omit\n\
                                 flags to reset all quotas. For multiple users, provide comma-separated userIDs.",
                            )
                            .args(Args::None)
                            .flag(user("the UserID of the user to reset quotas for"))
                            .flags(resets())
                            .run(|ctx, m| change(ctx, m, &USER, true)),
                    ),
            )
            .sub(
                Command::new("group", "Perform quota actions for a group (admin only)")
                    .sub(
                        Command::new("set", "Set group default quotas (admin only)")
                            .long(
                                "Set default resource quota limits for a group. These apply to members\n\
                                 that don't have per-user overrides. Only provide flags for the quotas you\n\
                                 want to change. Use \"lanista quotas group reset\" to remove limits.",
                            )
                            .args(Args::None)
                            .flag(group("the group name(s) to set quotas for (comma-separated for multiple)"))
                            .flags(limits())
                            .run(|ctx, m| change(ctx, m, &GROUP, false)),
                    )
                    .sub(
                        Command::new("reset", "Remove group default quotas (admin only)")
                            .long(
                                "Remove default resource quota limits for a group, returning members to\n\
                                 system defaults. Specify which quotas to reset with flags, or omit flags to reset all.",
                            )
                            .args(Args::None)
                            .flag(group("the group name(s) to reset quotas for (comma-separated for multiple)"))
                            .flags(resets())
                            .run(|ctx, m| change(ctx, m, &GROUP, true)),
                    ),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Quota {
    #[serde(rename = "userID")]
    user_id: String,
    name: String,
    #[serde(rename = "limitRAM")]
    limit_ram: i64,
    #[serde(rename = "limitCPU")]
    limit_cpu: i64,
    #[serde(rename = "limitVMs")]
    limit_vms: i64,
    #[serde(rename = "limitRanges")]
    limit_ranges: i64,
    #[serde(rename = "usedRAM")]
    used_ram: i64,
    #[serde(rename = "usedCPU")]
    used_cpu: i64,
    #[serde(rename = "usedVMs")]
    used_vms: i64,
    #[serde(rename = "usedRanges")]
    used_ranges: i64,
    #[serde(rename = "sourceRAM")]
    source_ram: String,
    #[serde(rename = "sourceCPU")]
    source_cpu: String,
    #[serde(rename = "sourceVMs")]
    source_vms: String,
    #[serde(rename = "sourceRanges")]
    source_ranges: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Group {
    name: String,
    #[serde(rename = "defaultQuotaRAM")]
    ram: i64,
    #[serde(rename = "defaultQuotaCPU")]
    cpu: i64,
    #[serde(rename = "defaultQuotaVMs")]
    vms: i64,
    #[serde(rename = "defaultQuotaRanges")]
    ranges: i64,
    #[serde(rename = "memberCount")]
    members: i64,
}

fn limit_text(limit: i64) -> String {
    if limit == 0 {
        "unlimited".to_owned()
    } else {
        limit.to_string()
    }
}

fn available(used: i64, limit: i64) -> String {
    match limit - used {
        _ if limit == 0 => "unlimited".to_owned(),
        left if left < 0 => format!("over by {}", -left),
        left => left.to_string(),
    }
}

/// "3/10 (G)": used, the limit, and whether it is the user's own, the group's or the system's.
fn used_of(used: i64, limit: i64, source: &str) -> String {
    match (used, limit) {
        (0, 0) => "-".to_owned(),
        (used, 0) => used.to_string(),
        _ if source.is_empty() => format!("{used}/{limit}"),
        _ => format!("{used}/{limit} ({source})"),
    }
}

fn view(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    match m.args.first().map(String::as_str) {
        None => view_own(ctx),
        Some("users") => view_users(ctx),
        Some("groups") => view_groups(ctx),
        Some("defaults") => view_defaults(ctx),
        Some(other) => bail!(
            "Unknown subcommand {}. Use: users, groups, or defaults",
            quote(other)
        ),
    }
}

fn view_own(ctx: &mut Ctx) -> Result<()> {
    let quota: Quota = decode(&ctx.get("/user/quotas")?)?;
    let mut table = Table::new(["Resource", "Used", "Limit", "Available"]);
    for (name, used, limit) in [
        ("RAM (GB)", quota.used_ram, quota.limit_ram),
        ("CPU (cores)", quota.used_cpu, quota.limit_cpu),
        ("VMs", quota.used_vms, quota.limit_vms),
        ("Ranges", quota.used_ranges, quota.limit_ranges),
    ] {
        table.row([
            name.to_owned(),
            used.to_string(),
            limit_text(limit),
            available(used, limit),
        ]);
    }
    table.print();
    Ok(())
}

fn view_users(ctx: &mut Ctx) -> Result<()> {
    let quotas: Vec<Quota> = decode(&ctx.get("/user/quotas/all")?)?;
    let mut table = Table::new(["User", "Name", "RAM (GB)", "CPU", "VMs", "Ranges"]);
    for q in quotas {
        table.row([
            q.user_id,
            q.name,
            used_of(q.used_ram, q.limit_ram, &q.source_ram),
            used_of(q.used_cpu, q.limit_cpu, &q.source_cpu),
            used_of(q.used_vms, q.limit_vms, &q.source_vms),
            used_of(q.used_ranges, q.limit_ranges, &q.source_ranges),
        ]);
    }
    table.print();
    outln!("(U) = user quota, (G) = group default, (S) = system default");
    Ok(())
}

fn view_groups(ctx: &mut Ctx) -> Result<()> {
    let groups: Vec<Group> = decode(&ctx.get("/groups/quotas")?)?;
    let mut table = Table::new(["Group", "RAM (GB)", "CPU", "VMs", "Ranges", "Members"]);
    for g in groups {
        let [ram, cpu, vms, ranges] = [g.ram, g.cpu, g.vms, g.ranges].map(limit_text);
        table.row([g.name, ram, cpu, vms, ranges, g.members.to_string()]);
    }
    table.print();
    Ok(())
}

fn view_defaults(ctx: &mut Ctx) -> Result<()> {
    let quota: Quota = decode(&ctx.get("/user/quotas/defaults")?)?;
    let mut table = Table::new(["Resource", "System Default"]);
    table.row(["RAM (GB)".to_owned(), limit_text(quota.limit_ram)]);
    table.row(["CPU (cores)".to_owned(), limit_text(quota.limit_cpu)]);
    table.row(["VMs".to_owned(), limit_text(quota.limit_vms)]);
    table.row(["Ranges".to_owned(), limit_text(quota.limit_ranges)]);
    table.print();
    outln!("Set in /opt/lanista/config.yml (default_quota_ram, etc.)");
    Ok(())
}

/// What the API calls the quotas of users and of groups.
struct Target {
    path: &'static str,
    flag: &'static str,
    names: &'static str,
    /// For --ram, --cpu, --vms and --ranges.
    fields: [&'static str; 4],
}

const USER: Target = Target {
    path: "/user/quotas",
    flag: "userid",
    names: "userIDs",
    fields: ["quotaRAM", "quotaCPU", "quotaVMs", "quotaRanges"],
};

const GROUP: Target = Target {
    path: "/groups/quotas",
    flag: "group",
    names: "groupNames",
    fields: [
        "defaultQuotaRAM",
        "defaultQuotaCPU",
        "defaultQuotaVMs",
        "defaultQuotaRanges",
    ],
};

fn change(ctx: &mut Ctx, m: &Matches, target: &Target, reset: bool) -> Result<()> {
    let limits: Vec<_> = ["ram", "cpu", "vms", "ranges"]
        .into_iter()
        .zip(target.fields)
        .collect();
    let given = limits.iter().filter(|(flag, _)| m.changed(flag));
    let mut body: Map<String, Value> = given
        .map(|(flag, field)| {
            (
                (*field).to_owned(),
                if reset { 0 } else { m.int(flag) }.into(),
            )
        })
        .collect();
    if body.is_empty() {
        ensure!(
            reset,
            "No quota flags provided. Use --ram, --cpu, --vms, or --ranges to set quotas."
        );
        body = target
            .fields
            .iter()
            .map(|field| ((*field).to_owned(), 0.into()))
            .collect();
    }
    body.insert(
        target.names.to_owned(),
        split_ids(m.str(target.flag)).into(),
    );
    print_result(&ctx.put(target.path, &body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(
            [available(1, 0), available(1, 3), available(5, 3)],
            ["unlimited", "2", "over by 2"]
        );
        assert_eq!(
            [
                used_of(0, 0, "S"),
                used_of(2, 0, ""),
                used_of(2, 3, "G"),
                used_of(2, 3, "")
            ],
            ["-", "2", "2/3 (G)", "2/3"]
        );
    }
}
