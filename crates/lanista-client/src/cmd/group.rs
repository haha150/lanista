use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cli::{Args, Command, Flag, Matches};
use crate::info;
use crate::models::Range;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{decode, escape, print_bulk_result, split_ids};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("groups", "Perform actions related to groups")
            .aliases(&["group"])
            .sub(Command::new("list", "List all groups").long("List all groups in the system.").args(Args::None).run(list))
            .sub(
                Command::new("create [name]", "Create a new group")
                    .long("Create a new group with the specified name.")
                    .args(Args::Exact(1))
                    .flag(Flag::str("description", "Description of the group"))
                    .run(create),
            )
            .sub(
                Command::new("delete [groupName]", "Delete a group")
                    .long("Delete a group and clean up all memberships and range access.")
                    .args(Args::Exact(1))
                    .run(delete),
            )
            .sub(
                Command::new("add", "Add users or ranges to groups")
                    .long("Add users to groups or grant group access to ranges.")
                    .sub(
                        Command::new("user [userID(s)] [groupName]", "Add user(s) to a group")
                            .long("Add one or more users to a group. For multiple users, provide comma-separated userIDs (e.g., \"user1,user2,user3\").")
                            .aliases(&["users"])
                            .args(Args::Exact(2))
                            .flag(Flag::bool("manager", "whether the user(s) should be manager(s) of the group").short('m'))
                            .run(add_users),
                    )
                    .sub(
                        Command::new("range [rangeID(s)] [groupName]", "Grant group access to range(s)")
                            .long("Grant a group access to one or more ranges. For multiple ranges, provide comma-separated rangeIDs (e.g., \"range1,range2,range3\").")
                            .aliases(&["ranges"])
                            .args(Args::Exact(2))
                            .run(|ctx, m| {
                                let ids = json!({"rangeIDs": split_ids(&m.args[0])});
                                change(ctx, true, m, "ranges", &ids, "granted access to", "range(s)")
                            }),
                    ),
            )
            .sub(
                Command::new("remove", "Remove users or ranges from groups")
                    .long("Remove users from groups or revoke group access to ranges.")
                    .sub(
                        Command::new("user [userID(s)] [groupName]", "Remove user(s) from a group")
                            .long("Remove one or more users from a group. For multiple users, provide comma-separated userIDs (e.g., \"user1,user2,user3\").")
                            .aliases(&["users"])
                            .args(Args::Exact(2))
                            .run(|ctx, m| {
                                let ids = json!({"userIDs": split_ids(&m.args[0])});
                                change(ctx, false, m, "users", &ids, "removed", "user(s)")
                            }),
                    )
                    .sub(
                        Command::new("range [rangeID(s)] [groupName]", "Revoke group access from range(s)")
                            .long("Revoke a group's access to one or more ranges. For multiple ranges, provide comma-separated rangeIDs (e.g., \"range1,range2,range3\").")
                            .aliases(&["ranges"])
                            .args(Args::Exact(2))
                            .run(|ctx, m| {
                                let ids = json!({"rangeIDs": split_ids(&m.args[0])});
                                change(ctx, false, m, "ranges", &ids, "revoked access from", "range(s)")
                            }),
                    ),
            )
            .sub(
                Command::new("members [groupName]", "List group members")
                    .long("List all users who are members and managers of the specified group.")
                    .args(Args::Exact(1))
                    .run(members),
            )
            .sub(
                Command::new("ranges [groupName]", "List group accessible ranges")
                    .long("List all ranges that the specified group has access to.")
                    .args(Args::Exact(1))
                    .run(ranges),
            ),
    );
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Group {
        name: String,
        description: String,
        num_members: i64,
        num_managers: i64,
        num_ranges: i64,
    }
    let groups: Vec<Group> = decode(&ctx.get("/groups")?)?;
    let mut table = Table::new(["Name", "Description", "Managers", "Members", "Ranges"]);
    for group in groups {
        let numbers =
            [group.num_managers, group.num_members, group.num_ranges].map(|n| n.to_string());
        table.row([group.name, group.description].into_iter().chain(numbers));
    }
    table.print();
    Ok(())
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    ctx.post(
        "/groups",
        &json!({"name": m.args[0], "description": m.str("description")}),
    )?;
    info!("Group '{}' created successfully", m.args[0]);
    Ok(())
}

fn delete(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    ctx.delete(&format!("/groups/{}", escape(&m.args[0])))?;
    info!("Group {} deleted successfully", m.args[0]);
    Ok(())
}

fn add_users(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let users = split_ids(&m.args[0]);
    let mut body = json!({"userIDs": users});
    if m.bool("manager") {
        body["managers"] = json!(users);
    }
    change(ctx, true, m, "users", &body, "added", "user(s)")
}

/// Adds or removes the users or ranges in the first argument, for the group in the second.
fn change(
    ctx: &mut Ctx,
    add: bool,
    m: &Matches,
    what: &str,
    body: &Value,
    action: &str,
    items: &str,
) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Failure {
        item: String,
        reason: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Done {
        success: Vec<String>,
        errors: Vec<Failure>,
    }
    let path = ctx.path(&format!("/groups/{}/{what}", escape(&m.args[1])));
    let client = ctx.client()?;
    let answer = if add {
        client.post(&path, body)
    } else {
        client.delete_with(&path, body)
    };
    let Ok(done) = decode::<Done>(&ctx.finish(answer)?) else {
        info!("Operation completed successfully");
        return Ok(());
    };
    let errors: Vec<_> = done
        .errors
        .into_iter()
        .map(|e| (e.item, e.reason))
        .collect();
    print_bulk_result(action, items, &done.success, &errors);
    Ok(())
}

fn members(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Member {
        name: String,
        #[serde(rename = "userID")]
        user_id: String,
        role: String,
    }
    let members: Vec<Member> = decode(&ctx.get(&format!("/groups/{}/users", escape(&m.args[0])))?)?;
    let mut table = Table::new(["UserID", "Name", "Role"]);
    for member in members {
        table.row([member.user_id, member.name, member.role]);
    }
    table.print();
    Ok(())
}

fn ranges(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let ranges: Vec<Range> = decode(&ctx.get(&format!("/groups/{}/ranges", escape(&m.args[0])))?)?;
    let mut table = Table::new([
        "Range Number",
        "Range ID",
        "Name",
        "Number of VMs",
        "Testing Enabled",
    ]);
    for range in ranges {
        let (number, vms) = (
            range.range_number.to_string(),
            range.number_of_vms.to_string(),
        );
        table.row([
            number,
            range.range_id,
            range.name,
            vms,
            range.testing_enabled.to_string(),
        ]);
    }
    table.print();
    Ok(())
}
