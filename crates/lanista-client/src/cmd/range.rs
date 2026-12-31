use anyhow::{Result, anyhow, bail, ensure};
use chrono::{TimeDelta, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::{Range, ResultMessage};
use crate::rest::{Body, Rejected, Spinner, Upload};
use crate::root::Ctx;
use crate::table::{
    Align, BLACK, BOLD, BRIGHT_RED, Colors, GREEN, ON_BLACK, ON_GREEN, Table, YELLOW,
};
use crate::utils::{
    confirm, decode, escape, file_error, print_fatal_errors, print_result, print_task_output,
    show_log_history, with_param,
};
use crate::{error, info, out, outln, warn};

use super::templates::{LogPiece, follow_log};

const GOOD: Colors = &[BLACK, BOLD, ON_GREEN];
const BAD: Colors = &[BRIGHT_RED, BOLD, ON_BLACK];
const BUSY: Colors = &[YELLOW, BOLD, ON_BLACK];
const GONE: Colors = &[GREEN, BOLD, ON_BLACK];

pub fn register(root: &mut Command) {
    let no_prompt = || Flag::bool("no-prompt", "skip the confirmation prompt");
    let mut range = Command::new("range", "Perform actions on your range");
    range.add(
        Command::new(
            "deploy",
            "Deploy a range, running specific tags if specified",
        )
        .aliases(&["build"])
        .args(Args::Exact(0))
        .flags([
            Flag::str(
                "tags",
                "the ansible tags to run for this deploy (default: all)",
            )
            .short('t'),
            Flag::bool(
                "force",
                "force the deployment if testing is enabled (default: false)",
            ),
            Flag::bool(
                "verbose-ansible",
                "enable verbose output from ansible during the deploy (default: false)",
            )
            .short('v'),
            Flag::str(
                "only-roles",
                "limit the user defined roles to be run to this comma separated list of roles",
            ),
            Flag::str(
                "limit",
                "only these VMs or groups, comma separated: web01, 'web*', or '!web01' for all others",
            )
            .short('l'),
            Flag::slice(
                "exclude",
                "leave these VMs alone, comma separated: they are not made, started or changed",
            )
            .short('x'),
        ])
        .run(deploy),
    );
    range.add(
        Command::new("logs", "Get the latest deploy logs from your range")
            .args(Args::None)
            .flags([
                Flag::bool(
                    "follow",
                    "continuously poll the log and print new lines as they are written",
                )
                .short('f'),
                Flag::int("tail", "number of lines of the log from the end to print").short('t'),
                Flag::bool("history", "show log history entries"),
                Flag::str("id", "view a specific historical log entry by ID"),
            ])
            .run(logs),
    );
    range.add(
        Command::new(
            "errors",
            "Parse the latest deploy logs from your range and print any non-ignored fatal errors",
        )
        .aliases(&["error"])
        .args(Args::None)
        .run(|ctx, _| {
            print_fatal_errors(&deploy_log(ctx)?);
            Ok(())
        }),
    );
    range.add(
        Command::new("list [all]", "List details about your range (alias: status)")
            .aliases(&["status", "get"])
            .args(Args::Between(0, 1))
            .flag(Flag::bool("details", "show additional VM details: OS version, license status (Windows), and last update (Windows)"))
            .run(list),
    );
    range.add(
        Command::new(
            "update <rangeID>",
            "Update label fields on a range (name, description, purpose)",
        )
        .long(
            "Update label fields on a range. Lifecycle-related fields (testing\n\
                 allowlists, autoshutdown, etc.) have their own dedicated commands and are\n\
                 not editable here.\n\n\
                 At least one of --name, --description, --purpose must be provided. Pass an\n\
                 empty string to clear a field.",
        )
        .args(Args::Exact(1))
        .flags([
            Flag::str("name", "range name"),
            Flag::str("description", "range description"),
            Flag::str("purpose", "range purpose"),
        ])
        .run(update),
    );
    range.add(
        Command::new("rm-range", "Delete your range object from database and optionally destroy all VMs")
            .long("Delete your range object from the database and destroy all VMs. Use --force to delete all VMs.")
            .aliases(&["destroy-range"])
            .args(Args::None)
            .flags([no_prompt(), Flag::bool("force", "force deletion of range even if it has VMs")])
            .run(delete),
    );
    range.add(
        Command::new("rm", "Destroy all VMs in your range (keeps range)")
            .long("Destroy all VMs in your range but keep the range object in the database. Use this to start fresh with your range configuration.\nVMs with `keep: true` in the config stay, and then the router too.")
            .aliases(&["rm-vms", "destroy"])
            .args(Args::None)
            .flags([no_prompt(), Flag::bool("all", "also destroy the VMs that the config says to keep")])
            .run(destroy_vms),
    );
    range.add(
        Command::new("config", "Get or set a range configuration")
            .sub(
                Command::new(
                    "get [example]",
                    "Get the current Lanista range configuration for a user",
                )
                .long("Provide the 'example' argument to get an example range configuration")
                .args(Args::Between(0, 1))
                .run(get_config),
            )
            .sub(
                Command::new("set", "Set the configuration for a range")
                    .args(Args::Exact(0))
                    .flags([
                        Flag::str("file", "the range configuration file")
                            .short('f')
                            .required(),
                        Flag::bool(
                            "force",
                            "force the configuration to be updated, even with testing enabled",
                        ),
                    ])
                    .run(set_config),
            ),
    );
    range.add(
        Command::new("default", "Get or set the default range ID for a user")
            .sub(
                Command::new("get", "Get the default range ID for a user")
                    .args(Args::None)
                    .run(get_default),
            )
            .sub(
                Command::new("set [rangeID]", "Set the default range ID for a user")
                    .args(Args::Between(0, 1))
                    .run(set_default),
            ),
    );
    range.add(
        Command::new("inventory", "Get the ansible inventory file for a range")
            .args(Args::None)
            .flag(Flag::bool(
                "all",
                "return inventory for all ranges this user has access to (useful for admin users)",
            ))
            .run(inventory),
    );
    range.add(
        Command::new(
            "gettags",
            "Get the ansible tags available for use with deploy",
        )
        .args(Args::Exact(0))
        .run(tags),
    );
    range.add(
        Command::new("abort", "Kill the ansible process deploying a range")
            .args(Args::Exact(0))
            .run(|ctx, _| print_result(&ctx.send_empty("POST", "/range/abort")?)),
    );
    range.add(
        Command::new(
            "rdp",
            "Get a zip of RDP configuration files for all Windows hosts in a range",
        )
        .long(
            "The RDP zip file will contain two configs for each Windows box:\n\
                 one for the domainadmin user, and another for the domainuser user",
        )
        .args(Args::None)
        .flag(
            Flag::str("output", "the output file path")
                .short('o')
                .default("rdp.zip"),
        )
        .run(|ctx, m| download(ctx, m, "/range/rdpconfigs")),
    );
    range.add(
        Command::new(
            "machine-credentials",
            "Download a range's machine credentials as a ZIP",
        )
        .long(
            "Download the existing SSH private key, public key, and connection instructions\n\
                 for a range. This does not create or rotate credentials.\n\n\
                 The archive grants administrative access to the range. Keep it private.",
        )
        .args(Args::None)
        .flag(
            Flag::str("output", "the output file path")
                .short('o')
                .default("machine-credentials.zip"),
        )
        .run(|ctx, m| download(ctx, m, "/range/machine-credentials")),
    );
    range.add(
        Command::new(
            "etc-hosts",
            "Get an /etc/hosts formatted file for all hosts in the range",
        )
        .args(Args::None)
        .run(|ctx, _| print_text(&ctx.get("/range/etchosts")?)),
    );
    range.add(
        Command::new(
            "taskoutput <task name>",
            "Get the output of a task by name from the latest deploy logs",
        )
        .args(Args::Exact(1))
        .run(|ctx, m| {
            print_task_output(&deploy_log(ctx)?, &m.args[0]);
            Ok(())
        }),
    );
    range.add(
        Command::new("create", "Create a new range")
            .long(
                "Create a new range with a name and pool name. Description, purpose, and userID are optional.\n\n\
                 Pass --from-blueprint <id> to seed the new range from an existing blueprint\n\
                 (local id or source-prefixed, e.g. 'bsl/goad'). Lanista checks access and\n\
                 subscription roles before creating the range. Then run 'lanista range deploy'.",
            )
            .args(Args::Exact(0))
            .flags([
                Flag::str("name", "Name of the range").short('n'),
                Flag::str("description", "Description of the range").short('d'),
                Flag::str("purpose", "Purpose of the range").short('o'),
                Flag::str("users", "Comma-separated list of User IDs to assign the range to (optional). By default the current user is assigned. To assign no users to the range, use --users 'none'"),
                Flag::int("range-number", "Specific range number to assign (optional)"),
                Flag::str("from-blueprint", "blueprintID to apply to the new range (e.g. 'my-lab' or 'bsl/goad')"),
            ])
            .run(create),
    );
    range.add(
        Command::new("assign [userID] [rangeID]", "Assign a range to a user (admin only)")
            .long("Assign an existing range to a user, granting them direct access. Admin privileges required.")
            .args(Args::Exact(2))
            .run(|ctx, m| {
                let path = format!("/ranges/assign/{}/{}", escape(&m.args[0]), escape(&m.args[1]));
                print_result(&ctx.send_empty("POST", &path)?)
            }),
    );
    range.add(
        Command::new(
            "revoke [userID] [rangeID]",
            "Revoke range access from a user (admin only)",
        )
        .long("Revoke a user's direct access to a range. Admin privileges required.")
        .args(Args::Exact(2))
        .flag(Flag::bool(
            "force",
            "force the access action even if the target router is inaccessible",
        ))
        .run(revoke),
    );
    range.add(
        Command::new("users [rangeID]", "List users with access to a range (admin only)")
            .long("List all users who have access to a specific range, including direct and group-based access. Admin privileges required.")
            .args(Args::Exact(1))
            .run(users),
    );
    range.add(
        Command::new("accessible", "List all ranges accessible to the current user")
            .long("List all ranges that the current user can access, including direct assignments and group-based access.")
            .args(Args::None)
            .run(accessible),
    );
    root.add(range);
}

fn state_color(state: &str) -> Colors {
    match state {
        "DEPLOYING" | "DESTROYING" => BUSY,
        "ERROR" | "ABORTED" => BAD,
        "SUCCESS" => GOOD,
        "DESTROYED" => GONE,
        _ => &[],
    }
}

/// The line about a range in a table.
fn summary(range: &Range) -> [String; 7] {
    [
        range.range_id.clone(),
        range.name.clone(),
        network(range.range_number),
        range.last_deployment.local("%Y-%m-%d %H:%M"),
        range.number_of_vms.to_string(),
        range.range_state.clone(),
        range.testing_enabled.to_string().to_uppercase(),
    ]
}

/// `2027-01-08 18:00` of `2027-01-08T18:00:00+01:00`: the time of the server, whatever the clock here says.
pub(super) fn server_time(text: &str) -> String {
    text.get(..16)
        .map_or(String::new(), |t| t.replace('T', " "))
}

/// What Lanista is going to do with the range by itself.
fn show_plans(range: &Range) {
    if let Some(schedule) = &range.schedule {
        outln!("Schedule: {}", schedule.message);
    }
    if let Some(expiry) = &range.expiry {
        if expiry.soon {
            // Not into the output, which may go into a file
            warn!("\n!!! {} !!!", expiry.message);
            warn!(
                "Keep the VMs with: lanista range expire off -r {}\n",
                range.range_id
            );
        } else {
            outln!("End date: {}", expiry.message);
        }
        if !expiry.error.is_empty() {
            error!("Lanista could not delete the VMs: {}", expiry.error);
        }
    }
}

fn network(number: i64) -> String {
    format!("10.{number}.0.0/16")
}

/// Prints the text in an answer like {"result": "..."} as it is.
fn print_text(body: &[u8]) -> Result<()> {
    out!("{}", decode::<ResultMessage>(body)?.result);
    Ok(())
}

fn list(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let details = m.bool("details");
    let path = match m.args.first().map(String::as_str) {
        None => ctx.path("/range"),
        Some("all") => "/range/all".to_owned(),
        Some(other) => bail!("Unknown argument: {other}"),
    };
    let path = if details {
        with_param(&path, "details", "true")
    } else {
        path
    };
    let body = ctx.client()?.get(&path)?;
    if m.args.is_empty() {
        let range: Range = decode(&body)?;
        if ctx.show(body).is_some() {
            show_range(range, details);
        }
    } else {
        let ranges: Vec<Range> = decode(&body)?;
        if ctx.show(body).is_some() {
            show_ranges(&ranges);
        }
    }
    Ok(())
}

fn show_range(range: Range, details: bool) {
    let header = [
        "Range ID",
        "Name",
        "Range Network",
        "Last Deployment",
        "Number of VMs",
        "Deployment Status",
        "Testing Enabled",
    ];
    let testing = if range.testing_enabled { GOOD } else { BAD };
    let mut table = Table::new(header).align(Align::Center);
    table.colored_row(
        summary(&range),
        &[
            &[],
            &[],
            &[],
            &[],
            &[],
            state_color(&range.range_state),
            testing,
        ],
    );
    table.print();

    if !range.description.is_empty() || !range.purpose.is_empty() {
        outln!();
        if !range.description.is_empty() {
            outln!("Description: {}", range.description);
        }
        if !range.purpose.is_empty() {
            outln!("Purpose: {}", range.purpose);
        }
        outln!();
    }
    show_plans(&range);

    let mut header = vec!["Proxmox ID", "VM Name", "Power", "IP"];
    let mut aligns = vec![Align::Center, Align::Left, Align::Center, Align::Left];
    let cluster = range.vms.iter().any(|vm| !vm.node.is_empty());
    if cluster {
        header.push("Node");
        aligns.push(Align::Left);
    }
    if details {
        header.extend(["OS Version", "License Status", "Last Update"]);
        aligns.extend([Align::Left; 3]);
    }
    let mut table = Table::new(header).aligns(&aligns).no_wrap();
    for vm in range.vms {
        let power = super::cluster::power(vm.powered_on, vm.offline);
        let mut row = vec![vm.proxmox_id.to_string(), vm.name, power.to_owned(), vm.ip];
        if cluster {
            row.push(vm.node);
        }
        if details {
            row.extend([vm.os_version, vm.license_status, vm.last_update]);
        }
        table.row(row);
    }
    table.print();
}

fn show_ranges(ranges: &[Range]) {
    let mut header = vec![
        "Range ID",
        "Name",
        "Range Network",
        "Last Deployment",
        "VM Count",
        "Deployment Status",
        "Testing Enabled",
    ];
    let with_end = ranges.iter().any(|r| r.expiry.is_some());
    if with_end {
        header.push("End Date");
    }
    let mut table = Table::new(header).align(Align::Center);
    for range in ranges {
        let age = Utc::now() - range.last_deployment.0.to_utc();
        let date = match age {
            age if age > TimeDelta::days(60) => BAD,
            age if age > TimeDelta::days(30) => BUSY,
            _ => GOOD,
        };
        let testing = if range.testing_enabled { GOOD } else { BAD };
        let mut row = summary(range).to_vec();
        let mut colors: Vec<Colors> = vec![
            &[],
            &[],
            &[],
            date,
            &[],
            state_color(&range.range_state),
            testing,
        ];
        if with_end {
            let end = range.expiry.as_ref();
            row.push(end.map_or(String::new(), |e| server_time(&e.expires_at)));
            colors.push(if end.is_some_and(|e| e.soon) {
                BAD
            } else {
                &[]
            });
        }
        table.colored_row(row, &colors);
    }
    table.print();
}

fn update(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let given = ["name", "description", "purpose"]
        .into_iter()
        .filter(|field| m.changed(field));
    let body: Map<String, Value> = given
        .map(|field| (field.to_owned(), m.str(field).into()))
        .collect();
    ensure!(
        !body.is_empty(),
        "at least one of --name, --description, --purpose is required"
    );
    let client = ctx.client()?;
    let id = client.record_id("ranges", "rangeID", &m.args[0])?;
    let answer = client.patch(
        &format!("/api/collections/ranges/records/{}", escape(&id)),
        &body,
    );
    ctx.finish(answer)?;
    info!("Range '{}' updated", m.args[0]);
    Ok(())
}

fn get_config(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = match m.args.first().map(String::as_str) {
        None => ctx.path("/range/config"),
        Some("example") => "/range/config/example".to_owned(),
        Some(other) => bail!("Unknown argument: {other}"),
    };
    let answer = ctx.client()?.get(&path);
    print_text(&ctx.finish(answer)?)
}

fn set_config(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = m.str("file");
    let content = std::fs::read(path).map_err(|e| {
        anyhow!(
            "Could not read: {path}, error: {}",
            file_error("open", path.as_ref(), &e)
        )
    })?;
    let file = Upload {
        field: "file",
        name: "file",
        data: &content,
    };
    let answer = ctx.client()?.upload(
        "PUT",
        &ctx.path("/range/config"),
        &file,
        &[("force", m.str("force"))],
    );
    print_result(&ctx.finish(answer)?)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DefaultRange {
    #[serde(rename = "defaultRangeID")]
    id: String,
}

fn get_default(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let default: DefaultRange = decode(&ctx.get("/user/default-range")?)?;
    info!(
        "Default range ID for user {} is: {}",
        ctx.acting_user(),
        default.id
    );
    Ok(())
}

fn set_default(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if let Some(range) = m.args.first() {
        ctx.range.clone_from(range);
    }
    ensure!(
        !ctx.range.is_empty(),
        "rangeID is required. Use -r <rangeID> to specify the range ID."
    );
    let body = json!({"defaultRangeID": ctx.range});
    let default: DefaultRange = decode(&ctx.post("/user/default-range", &body)?)?;
    info!(
        "Default range ID for user {} has been set to {}",
        ctx.acting_user(),
        default.id
    );
    Ok(())
}

fn deploy(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({
        "tags": m.str("tags"), "force": m.bool("force"), "verbose": m.bool("verbose-ansible"),
        "only_roles": m.str("only-roles").split(',').collect::<Vec<_>>(), "limit": m.str("limit"),
        "exclude": m.list("exclude"),
    });
    print_result(&ctx.post("/range/deploy", &body)?)
}

fn deploy_log(ctx: &mut Ctx) -> Result<String> {
    Ok(decode::<LogPiece>(&ctx.get("/range/logs")?)?.result)
}

fn logs(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let follow = m.bool("follow");
    if follow && !m.str("id").is_empty() {
        bail!(
            "`lanista range logs -f` only supports following the current deployment. Remove `--id` to use follow mode."
        );
    }
    if show_log_history(ctx, m, "/range/logs/history")? {
        return Ok(());
    }
    let path = ctx.path("/range/logs");
    let client = ctx.client()?;
    if follow {
        return follow_log(
            &path,
            |path| ctx.finish(client.get(path)),
            |log| out!("{log}"),
        );
    }
    let tail = m.int("tail");
    let path = if tail > 0 {
        with_param(&path, "tail", tail)
    } else {
        path
    };
    print_text(&ctx.finish(client.get(&path))?)
}

/// The range that a dangerous command is about: --range, or the default range of the user.
fn target_range(ctx: &Ctx, action: &str) -> Result<String> {
    if !ctx.range.is_empty() {
        return Ok(ctx.range.clone());
    }
    let default = match ctx.client()?.get(&ctx.path("/user/default-range")) {
        Ok(body) => decode::<DefaultRange>(&body).unwrap_or_default().id,
        Err(e) if e.is::<Rejected>() => String::new(),
        Err(e) => return Err(e),
    };
    ensure!(
        !default.is_empty(),
        "No default range found. Use -r <rangeID> to specify the range to {action}."
    );
    Ok(default)
}

fn delete(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let range = target_range(ctx, "delete")?;
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! This will delete the range: {range} !!!\nThis action cannot be undone.\n\n\
             Do you want to continue? (y/N): "
        ))?;
    }
    let path = ctx.path("/range");
    let path = if m.bool("force") {
        with_param(&path, "force", "true")
    } else {
        path
    };
    print_result(&ctx.client()?.delete(&path)?)
}

fn destroy_vms(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let range = target_range(ctx, "destroy")?;
    let kept = if m.bool("all") {
        "\nAlso those with `keep: true` in the config."
    } else {
        "\nVMs with `keep: true` in the config stay."
    };
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! This will destroy all VMs for the range: {range} !!!{kept}\n\
             The range object will be kept in the database.\n\nDo you want to continue? (y/N): "
        ))?;
    }
    let mut path = ctx.path(&format!("/range/{}/vms", escape(&range)));
    if m.bool("all") {
        path = with_param(&path, "all", "true");
    }
    print_result(&ctx.client()?.delete(&path)?)
}

fn inventory(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = ctx.path("/range/ansibleinventory");
    let path = if m.bool("all") {
        with_param(&path, "allranges", "true")
    } else {
        path
    };
    print_text(&ctx.client()?.get(&path)?)
}

fn tags(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Tags {
        tags: Vec<String>,
    }
    outln!(
        "{}",
        decode::<Tags>(&ctx.get("/range/tags")?)?.tags.join(", ")
    );
    Ok(())
}

fn download(ctx: &mut Ctx, m: &Matches, path: &str) -> Result<()> {
    let file = m.str("output");
    ctx.client()?.download(&ctx.path(path), file)?;
    info!("File downloaded and saved as {file}");
    Ok(())
}

/// The users who get a new range. None: nobody.
fn users_for_range(list: &str, caller: &str) -> Option<Vec<String>> {
    match list {
        "" => Some(vec![caller.to_owned()]),
        "none" => None,
        list => Some(
            list.split(',')
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty())
                .collect(),
        ),
    }
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    ensure!(
        !ctx.range.is_empty(),
        "Range ID is required. Use --range-id or -r to specify the range ID."
    );
    ensure!(
        !m.str("name").is_empty(),
        "Name is required. Use --name or -n to specify the name."
    );
    let mut body = json!({"name": m.str("name"), "rangeID": ctx.range});
    let blueprint = m.str("from-blueprint").trim();
    for (field, value) in [
        ("description", m.str("description").into()),
        ("purpose", m.str("purpose").into()),
        ("blueprintID", blueprint.into()),
        ("rangeNumber", m.int("range-number").into()),
        (
            "userID",
            users_for_range(m.str("users"), ctx.acting_user())
                .unwrap_or_default()
                .into(),
        ),
    ] {
        let value: Value = value;
        if ![json!(""), json!(0), json!([])].contains(&value) {
            body[field] = value;
        }
    }
    // Not with ctx.path: the server would look for the range that is only going to be created
    let mut path = "/ranges/create".to_owned();
    if !ctx.user.is_empty() {
        path = with_param(&path, "userID", &ctx.user);
    }
    let spinner = Spinner::start();
    let reply = ctx.client()?.send(
        "POST",
        &path,
        &Body::Data("application/json", serde_json::to_vec(&body)?),
    );
    drop(spinner);
    let reply = reply?;
    if reply.status >= 300 && explain_failure(ctx, &reply.body) {
        return Err(Rejected.into());
    }
    print_result(&reply.check()?)
}

/// Shows which users did not get the new range. False: the answer does not list any.
fn explain_failure(ctx: &Ctx, body: &[u8]) -> bool {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Failure {
        #[serde(rename = "userID")]
        user_id: String,
        error: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Failures {
        errors: Vec<Failure>,
    }
    let errors = decode::<Failures>(body).unwrap_or_default().errors;
    if errors.is_empty() {
        return false;
    }
    if ctx.json {
        outln!("{}", String::from_utf8_lossy(body));
        return true;
    }
    error!("Range creation completed with errors:");
    for failure in errors {
        error!("  User {}: {}", failure.user_id, failure.error);
    }
    true
}

fn revoke(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (user, range) = (&m.args[0], &m.args[1]);
    let path = ctx.path(&format!(
        "/ranges/revoke/{}/{}",
        escape(user),
        escape(range)
    ));
    let path = if m.bool("force") {
        with_param(&path, "force", "true")
    } else {
        path
    };
    let answer = ctx.client()?.delete(&path);
    ctx.finish(answer)?;
    outln!("Range {range} access revoked from user {user} successfully");
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Access {
    #[serde(rename = "userID")]
    user_id: String,
    name: String,
    #[serde(rename = "rangeID")]
    range_id: String,
    range_number: i64,
    access_type: String,
}

fn users(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let users: Vec<Access> = decode(&ctx.get(&format!("/ranges/{}/users", escape(&m.args[0])))?)?;
    let mut table = Table::new(["UserID", "Name", "Access Type"]);
    for user in users {
        table.row([user.user_id, user.name, user.access_type]);
    }
    table.print();
    Ok(())
}

fn accessible(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let ranges: Vec<Access> = decode(&ctx.get("/ranges/accessible")?)?;
    let mut table = Table::new(["Range ID", "Range Network", "Access Type"]);
    for range in ranges {
        table.row([
            range.range_id,
            network(range.range_number),
            range.access_type,
        ]);
    }
    table.print();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_the_server() {
        assert_eq!(server_time("2027-01-08T18:00:00+01:00"), "2027-01-08 18:00");
        assert_eq!(server_time(""), "");
    }

    #[test]
    fn users_of_a_new_range() {
        assert_eq!(users_for_range("", "JD"), Some(vec!["JD".to_owned()]));
        assert_eq!(users_for_range("none", "JD"), None);
        assert_eq!(
            users_for_range("a, b,,", "JD"),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
    }

    #[test]
    fn failures_of_a_new_range() {
        let ctx = Ctx::default();
        assert!(explain_failure(
            &ctx,
            br#"{"errors":[{"userID":"X","error":"no such user"}]}"#
        ));
        for body in [&br#"{"error":"exists"}"#[..], b"<html>", b""] {
            assert!(!explain_failure(&ctx, body));
        }
    }
}
