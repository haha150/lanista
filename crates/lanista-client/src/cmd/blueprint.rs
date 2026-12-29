use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::cli::{Args, Command, Flag, Matches, find};
use crate::cmd::edit;
use crate::cmd::source::{Artifact, Galaxy, failures, print_outcome};
use crate::rest::{Client, Upload};
use crate::root::{self, Ctx};
use crate::table::Table;
use crate::utils::{
    Time, base_name, confirm, decode, escape, join_or_dash, parse_ids, print_bulk_result,
    print_result, read_file, with_param,
};
use crate::{error, info, out, outln, warn};

const EDITOR: Flag = Flag::str(
    "editor",
    "external editor to use (e.g., vim, nano, code); overrides $LANISTA_EDITOR",
)
.short('e');
const VERSION: Flag = Flag::str("version", "semver version");
const TAGS: Flag = Flag::slice("tag", "tag (repeatable, or comma-separated: --tag a,b,c)");
const MIN_VERSION: Flag = Flag::str("min-lanista-version", "minimum Lanista version");

pub fn register(root: &mut Command) {
    root.add(
        Command::new("blueprint", "Perform actions related to blueprints")
            .aliases(&["blueprints"])
            .sub(
                Command::new("list", "List all blueprints you can access")
                    .aliases(&["status", "get", "ls"])
                    .args(Args::None)
                    .flag(Flag::str("tag", "filter blueprints by tag"))
                    .run(list),
            )
            .sub(create_command())
            .sub(
                Command::new(
                    "apply [blueprintID]",
                    "Apply a blueprint configuration to a range",
                )
                .args(Args::Exact(1))
                .flags([
                    Flag::str("target-range", "target rangeID").short('t'),
                    Flag::bool(
                        "force",
                        "force apply even when testing is enabled on the target range",
                    ),
                ])
                .run(apply),
            )
            .sub(config_command())
            .sub(
                Command::new(
                    "access [blueprintID]",
                    "Inspect blueprint access (users + groups)",
                )
                .args(Args::AtMost(1))
                .run(access)
                .sub(
                    Command::new(
                        "users [blueprintID]",
                        "List users with access to a blueprint",
                    )
                    .aliases(&["user"])
                    .args(Args::Exact(1))
                    .run(|ctx, m| {
                        users_table(&ctx.get(&path(m, "/access/users"))?)?.print();
                        Ok(())
                    }),
                )
                .sub(
                    Command::new(
                        "groups [blueprintID]",
                        "List shared groups and their users for a blueprint",
                    )
                    .aliases(&["group"])
                    .args(Args::Exact(1))
                    .run(|ctx, m| {
                        groups_table(&ctx.get(&path(m, "/access/groups"))?)?.print();
                        Ok(())
                    }),
                ),
            )
            .sub(
                Command::new("share", "Share a blueprint with groups or users")
                    .sub(
                        Command::new(
                            "group [blueprintID] [groupName(s)...]",
                            "Share a blueprint with one or more groups",
                        )
                        .aliases(&["groups"])
                        .args(Args::AtLeast(2))
                        .run(|ctx, m| share(ctx, m, true, "group")),
                    )
                    .sub(
                        Command::new(
                            "user [blueprintID] [userID(s)...]",
                            "Share a blueprint with one or more users",
                        )
                        .aliases(&["users"])
                        .args(Args::AtLeast(2))
                        .run(|ctx, m| share(ctx, m, true, "user")),
                    ),
            )
            .sub(
                Command::new("unshare", "Remove blueprint sharing from groups or users")
                    .sub(
                        Command::new(
                            "group [blueprintID] [groupName(s)...]",
                            "Unshare a blueprint from one or more groups",
                        )
                        .aliases(&["groups"])
                        .args(Args::AtLeast(2))
                        .run(|ctx, m| share(ctx, m, false, "group")),
                    )
                    .sub(
                        Command::new(
                            "user [blueprintID] [userID(s)...]",
                            "Unshare a blueprint from one or more users",
                        )
                        .aliases(&["users"])
                        .args(Args::AtLeast(2))
                        .run(|ctx, m| share(ctx, m, false, "user")),
                    ),
            )
            .sub(
                Command::new("rm [blueprintID]", "Delete a blueprint you own")
                    .aliases(&["delete", "remove"])
                    .args(Args::Exact(1))
                    .flag(Flag::bool("no-prompt", "skip the confirmation prompt"))
                    .run(remove),
            )
            .sub(
                Command::new("info <id>", "Show blueprint metadata and dependency status")
                    .aliases(&["describe"])
                    .args(Args::Exact(1))
                    .run(|ctx, m| {
                        out!("{}", details(&decode(&ctx.get(&path(m, ""))?)?));
                        Ok(())
                    }),
            )
            .sub(
                Command::new(
                    "install <id>",
                    "Install galaxy/git role dependencies for a blueprint",
                )
                .long(
                    "Install the galaxy/git role dependencies a blueprint declares.\n\n\
                     Idempotent — re-running on a fully-installed blueprint is fast.\n\n\
                     Works on local blueprints (e.g. 'my-lab') OR slug-prefixed source-blueprints (e.g. 'bsl/goad').",
                )
                .args(Args::Exact(1))
                .flags([
                    Flag::bool(
                        "global",
                        "admin only: install the source's roles and collections for all users",
                    ),
                    Flag::bool("force-roles", "overwrite already-installed roles"),
                ])
                .run(install),
            )
            .sub(
                Command::new("update <id>", "Update fields on a local blueprint")
                    .long(
                        "Update fields on a local blueprint. Pass an empty string to clear a\n\
                         field. For interactive editing of the YAML config, use 'lanista blueprint config edit'.",
                    )
                    .args(Args::Exact(1))
                    .flags([
                        Flag::str("name", "blueprint display name"),
                        Flag::str("description", "blueprint description"),
                        VERSION,
                        TAGS,
                        Flag::bool("clear-tags", "remove all tags"),
                        MIN_VERSION,
                    ])
                    .run(update),
            )
            .sub(
                Command::new(
                    "export <id>",
                    "Export a blueprint bundle to a gzipped tarball",
                )
                .long(
                    "Export a self-contained blueprint bundle as a gzipped tarball.\n\n\
                     The bundle includes the range config, pinned requirements.yml, copies of every\n\
                     local role, copies of every template's HCL build dir, and any subscription\n\
                     references. Subscription role bytes are NOT included.\n\n\
                     The exported tarball can be imported on another Lanista instance via\n\
                     'lanista blueprint create --import'.",
                )
                .args(Args::Exact(1))
                .flag(Flag::str("output", "Output path (default <id>.tar.gz)").short('o'))
                .run(export),
            )
            // The old names of `create --import` and `config edit`, for scripts
            .sub(
                Command::new(
                    "import <tar-path>",
                    "Deprecated alias for `blueprint create --import <tar-path>`",
                )
                .hidden()
                .args(Args::Exact(1))
                .run(|ctx, m| import(ctx, &m.args[0], "", "")),
            )
            .sub(
                Command::new(
                    "edit <id>",
                    "Deprecated alias for `blueprint config edit <id>`",
                )
                .hidden()
                .args(Args::Exact(1))
                .flag(EDITOR)
                .run(edit_config),
            ),
    );
}

fn create_command() -> Command {
    Command::new(
        "create",
        "Create a new blueprint (empty, from a range, copied, or imported)",
    )
    .aliases(&["save"])
    .args(Args::None)
    .flags([
        Flag::str("id", "blueprint ID for the new blueprint"),
        Flag::str("name", "blueprint display name").short('n'),
        Flag::str("description", "blueprint description").short('d'),
        Flag::str("from-range", "source rangeID to create from").short('s'),
        Flag::str("from-blueprint", "source blueprintID to copy from").short('b'),
        Flag::str("import", "path to an exported blueprint tarball"),
        Flag::str(
            "config",
            "seed range-config.yml from this file (from-scratch only)",
        ),
        VERSION,
        TAGS,
        MIN_VERSION,
    ])
    .run(create)
}

fn config_command() -> Command {
    Command::new("config", "Get or set blueprint configuration content")
        .sub(
            Command::new(
                "get [blueprintID]",
                "Get the raw configuration for a blueprint",
            )
            .args(Args::Exact(1))
            .run(|ctx, m| {
                let body = ctx.get(&path(m, "/config"))?;
                out!("{}", edit::config_in(&body)?);
                Ok(())
            }),
        )
        .sub(
            Command::new(
                "set <blueprintID>",
                "Replace a blueprint's range config from a file",
            )
            .args(Args::Exact(1))
            .flag(
                Flag::str("file", "path to the YAML config file to upload")
                    .short('f')
                    .required(),
            )
            .run(set_config),
        )
        .sub(
            Command::new(
                "edit <blueprintID>",
                "Edit a blueprint's range config in an editor",
            )
            .long(
                "Edit a blueprint's range config either in a built-in TUI editor or an\n\
                 external editor specified by --editor. Mirrors 'lanista range config edit'.\n\n\
                 Editor selection: --editor, then $LANISTA_EDITOR, then the built-in TUI editor.\n\n\
                 For metadata edits (name, description, tags, etc.), use 'lanista blueprint update'.",
            )
            .args(Args::Exact(1))
            .flag(EDITOR)
            .run(edit_config),
        )
}

/// The address of the blueprint that the first argument names. The ID can have a slash in it.
fn path(m: &Matches, rest: &str) -> String {
    format!("/blueprints/{}{rest}", escape(&m.args[0]))
}

fn list(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Blueprint {
        #[serde(rename = "blueprintID")]
        id: String,
        name: String,
        #[serde(rename = "ownerUserID")]
        owner: String,
        access_type: String,
        shared_users: Vec<String>,
        shared_groups: Vec<String>,
        tags: Vec<String>,
        updated: Time,
    }
    let path = match m.str("tag") {
        "" => "/blueprints".to_owned(),
        tag => with_param("/blueprints", "tag", tag),
    };
    let blueprints: Vec<Blueprint> = decode(&ctx.get(&path)?)?;
    if blueprints.is_empty() {
        info!("No blueprints found");
        return Ok(());
    }
    let count = |list: &[String]| list.iter().filter(|s| !s.is_empty()).count().to_string();
    let mut table = Table::new([
        "Blueprint ID",
        "Name",
        "Owner",
        "Access",
        "Shared Users",
        "Shared Groups",
        "Tags",
        "Updated",
    ]);
    for b in blueprints {
        table.row([
            b.id,
            b.name,
            b.owner,
            b.access_type,
            count(&b.shared_users),
            count(&b.shared_groups),
            b.tags.join(", "),
            b.updated.local("%Y-%m-%d %H:%M"),
        ]);
    }
    table.print();
    Ok(())
}

/// The options that were given, under the names of the API.
fn fields(m: &Matches, names: &[(&str, &str)]) -> Map<String, Value> {
    let given = names
        .iter()
        .filter(|(flag, _)| !m.str(flag).trim().is_empty());
    given
        .map(|&(flag, name)| (name.to_owned(), m.str(flag).trim().into()))
        .collect()
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = m.str("id").trim();
    let copied = m.str("from-blueprint").trim();
    let imported = m.str("import").trim();
    let config = m.str("config").trim();
    let from_range = m.changed("from-range");
    let ways = [!copied.is_empty(), from_range, !imported.is_empty()];
    let ways = ways.iter().filter(|way| **way).count();
    if ways > 1 {
        bail!("Specify only one of --from-blueprint, --from-range, --import.");
    }
    if ways > 0 && !config.is_empty() {
        bail!("--config can only be used when creating a new blueprint from scratch.");
    }
    if !imported.is_empty() {
        return import(ctx, imported, id, m.str("name"));
    }

    let mut body = fields(
        m,
        &[
            ("id", "blueprintID"),
            ("name", "name"),
            ("description", "description"),
        ],
    );
    let mut more = fields(
        m,
        &[
            ("version", "version"),
            ("min-lanista-version", "min_lanista_version"),
        ],
    );
    if !m.list("tag").is_empty() {
        more.insert("tags".into(), json!(m.list("tag")));
    }
    let answer = if !copied.is_empty() {
        ctx.quietly(|ctx| ctx.post(&format!("/blueprints/{}/copy", escape(copied)), &body))?
    } else if from_range {
        if id.is_empty() {
            bail!(
                "Blueprint ID is required when creating from a range. Use --id to specify the blueprint ID."
            );
        }
        let range = match m.str("from-range").trim() {
            "" => &ctx.range,
            range => range,
        };
        if !range.is_empty() {
            body.insert("rangeID".into(), range.into());
        }
        ctx.quietly(|ctx| ctx.post("/blueprints/from-range", &body))?
    } else {
        if id.is_empty() {
            bail!("Blueprint ID is required. Use --id to specify it.");
        }
        if !config.is_empty() {
            let content = read_file(config).map_err(|e| anyhow!("read --config {config}: {e}"))?;
            if !content.is_empty() {
                body.insert("config".into(), String::from_utf8_lossy(&content).into());
            }
        }
        body.append(&mut more); // the other two requests know nothing of these
        ctx.quietly(|ctx| ctx.post("/blueprints", &body))?
    };

    let installed: Installed = decode(&answer)?;
    let new_id = if installed.blueprint_id.is_empty() {
        id
    } else {
        &installed.blueprint_id
    };
    if !more.is_empty()
        && !new_id.is_empty()
        && let Err(e) = change(&ctx.client()?, new_id, &more)
    {
        warn!("Blueprint created but metadata update failed: {e}");
        ctx.partial_failure = true;
    }
    let Some(answer) = ctx.show(answer) else {
        return Ok(());
    };
    if installed.blueprint_id.is_empty() {
        return print_result(&answer);
    }
    info!("{} (ID: {new_id})", installed.result);
    installed.print();
    Ok(())
}

/// The answer to everything that installs what a blueprint needs.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Installed {
    result: String,
    #[serde(rename = "blueprintID")]
    blueprint_id: String,
    template_results: Vec<Artifact>,
    local_role_results: Vec<Artifact>,
    ansible_results: Vec<Galaxy>,
}

impl Installed {
    fn print(&self) {
        let artifacts: [(&str, &[Artifact]); 2] = [
            ("template", &self.template_results),
            ("local_role", &self.local_role_results),
        ];
        print_outcome(
            &format!("Blueprint '{}'", self.blueprint_id),
            "dependencies installed",
            "install completed with errors",
            &failures(&artifacts, &self.ansible_results),
        );
    }
}

fn install(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut options = Map::new();
    for (flag, name) in [("global", "global"), ("force-roles", "forceRoles")] {
        if m.bool(flag) {
            options.insert(name.into(), true.into());
        }
    }
    let body = ctx.post(&path(m, "/install"), &options)?;
    match decode::<Installed>(&body) {
        Ok(installed) if !installed.blueprint_id.is_empty() => installed.print(),
        _ => info!("{}", String::from_utf8_lossy(&body)),
    }
    Ok(())
}

fn import(ctx: &mut Ctx, file: &str, id: &str, name: &str) -> Result<()> {
    let data = read_file(file).context("read tarball")?;
    let archive = Upload {
        field: "archive",
        name: &base_name(file),
        data: &data,
    };
    let path = ctx.path("/blueprints/import");
    let answer = ctx
        .client()?
        .upload("POST", &path, &archive, &[("id", id), ("name", name)]);
    let installed: Installed = decode(&ctx.finish(answer)?)?;
    info!("imported as blueprint id: {}", installed.blueprint_id);
    if !installed.blueprint_id.is_empty() {
        installed.print();
    }
    Ok(())
}

fn export(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = &m.args[0];
    let file = match m.str("output") {
        // The ID of a blueprint from a source has a slash: not a folder here
        "" => format!("{}.tar.gz", id.replace('/', "-")),
        file => file.to_owned(),
    };
    ctx.client()?
        .download(&ctx.path(&path(m, "/export")), &file)?;
    if ctx.json {
        outln!(
            "{}",
            json!({"blueprintID": id, "path": file, "result": "exported"})
        );
    } else {
        info!("wrote {file}");
    }
    Ok(())
}

fn apply(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut body = Map::new();
    let range = match m.str("target-range") {
        "" => &ctx.range,
        range => range,
    };
    if !range.is_empty() {
        body.insert("rangeID".into(), range.into());
    }
    if m.bool("force") {
        body.insert("force".into(), true.into());
    }
    print_result(&ctx.post(&path(m, "/apply"), &body)?)
}

fn set_config(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let file = m.str("file");
    let content = read_file(file).map_err(|e| anyhow!("Could not read {file}: {e}"))?;
    let body = json!({"config": String::from_utf8_lossy(&content)});
    print_result(&ctx.put(&path(m, "/config"), &body)?)
}

fn edit_config(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let path = path(m, "/config");
    let body = ctx.quietly(|ctx| ctx.get(&path))?;
    let old = edit::config_in(&body).context("parse config response")?;
    let file = tempfile::Builder::new()
        .prefix("lanista-bp-config-")
        .suffix(".yml")
        .tempfile()?
        .into_temp_path();
    let Some(new) = edit::edit(&old, m.str("editor"), &file)? else {
        return Ok(());
    };
    let answer = ctx.client()?.put(&ctx.path(&path), &json!({"config": new}));
    if answer.is_err() {
        let file = file.keep()?;
        error!(
            "Load your edits with: lanista blueprint config set {} --file {}",
            m.args[0],
            file.display()
        );
    }
    print_result(&ctx.finish(answer)?)
}

fn users_table(body: &[u8]) -> Result<Table> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct User {
        #[serde(rename = "userID")]
        id: String,
        name: String,
        access: Vec<String>,
        groups: Vec<String>,
    }
    let mut table = Table::new(["UserID", "Name", "Access", "Groups"]);
    for user in decode::<Vec<User>>(body)? {
        table.row([
            user.id,
            user.name,
            join_or_dash(&user.access),
            join_or_dash(&user.groups),
        ]);
    }
    Ok(table)
}

fn groups_table(body: &[u8]) -> Result<Table> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Group {
        #[serde(rename = "groupName")]
        name: String,
        managers: Vec<String>,
        members: Vec<String>,
    }
    let mut table = Table::new(["Group", "Managers", "Members"]);
    for group in decode::<Vec<Group>>(body)? {
        table.row([
            group.name,
            join_or_dash(&group.managers),
            join_or_dash(&group.members),
        ]);
    }
    Ok(table)
}

fn access(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if m.args.is_empty() {
        let root = root::command();
        let (found, _) =
            find(&root, &["blueprint".into(), "access".into()]).map_err(|e| anyhow!("{e}"))?;
        out!("{}", found.help());
        return Ok(());
    }
    let (users, groups) = ctx.quietly(|ctx| {
        Ok((
            ctx.get(&path(m, "/access/users"))?,
            ctx.get(&path(m, "/access/groups"))?,
        ))
    })?;
    if ctx.json {
        let text = |body: &[u8]| String::from_utf8_lossy(body).trim().to_owned();
        outln!(
            "{{\"groups\":{},\"users\":{}}}",
            text(&groups),
            text(&users)
        );
        return Ok(());
    }
    for (title, table) in [
        ("Users:", users_table(&users)?),
        ("\nGroups:", groups_table(&groups)?),
    ] {
        outln!("{title}");
        if table.is_empty() {
            outln!("  (none)");
        } else {
            table.print();
        }
    }
    Ok(())
}

fn share(ctx: &mut Ctx, m: &Matches, on: bool, with: &str) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Done {
        success: Vec<String>,
        errors: Vec<Failed>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Failed {
        item: String,
        reason: String,
    }
    let names = parse_ids(&m.args[1..]);
    let body = if with == "group" {
        json!({"groupNames": names})
    } else {
        json!({"userIDs": names})
    };
    let path = ctx.path(&path(m, &format!("/share/{with}s")));
    let client = ctx.client()?;
    let answer = if on {
        client.post(&path, &body)
    } else {
        client.delete_with(&path, &body)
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
    let action = if on { "shared with" } else { "unshared from" };
    print_bulk_result(action, &format!("{with}(s)"), &done.success, &errors);
    Ok(())
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! This will delete blueprint: {} !!!\nThis action cannot be undone.\n\nDo you want to continue? (y/N): ",
            m.args[0]
        ))?;
    }
    print_result(&ctx.delete(&path(m, ""))?)
}

fn update(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut body = Map::new();
    for (flag, name) in [
        ("name", "name"),
        ("description", "description"),
        ("version", "version"),
        ("min-lanista-version", "min_lanista_version"),
    ] {
        if m.changed(flag) {
            body.insert(name.into(), m.str(flag).into());
        }
    }
    if m.bool("clear-tags") {
        body.insert("tags".into(), json!([]));
    } else if m.changed("tag") {
        body.insert("tags".into(), json!(m.list("tag")));
    }
    if body.is_empty() {
        bail!("at least one field flag is required");
    }
    let answer = change(&ctx.client()?, &m.args[0], &body);
    ctx.finish(answer)?;
    info!("Blueprint '{}' updated", m.args[0]);
    Ok(())
}

/// Changes fields of a blueprint, such as its version.
fn change(client: &Client, id: &str, fields: &Map<String, Value>) -> Result<Vec<u8>> {
    let record = client.record_id("blueprints", "blueprintID", id)?;
    let path = format!("/api/collections/blueprints/records/{}", escape(&record));
    client.patch(&path, fields)
}

/// A value of an answer, for the terminal.
fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(plain).collect();
            format!("[{}]", items.join(" "))
        }
        other => other.to_string(),
    }
}

fn details(blueprint: &Value) -> String {
    let field = |name: &str| plain(&blueprint[name]);
    let mut text = format!(
        "ID:          {}\nName:        {}\nVersion:     {}\n",
        field("id"),
        field("name"),
        field("version")
    );
    for (title, name) in [
        ("Description: ", "description"),
        ("Authors:     ", "authors"),
        ("Homepage:    ", "homepage"),
        ("License:     ", "license"),
        ("Tags:        ", "tags"),
        ("Min Lanista:   ", "min_lanista_version"),
    ] {
        let value = field(name);
        if !value.is_empty() && value != "[]" {
            text += &format!("{title}{value}\n");
        }
    }
    let lists: [(&str, &str, &[&str], &[&str]); 2] = [
        (
            "Templates:",
            "templateStatus",
            &["Name", "Built"],
            &["built"],
        ),
        (
            "Roles:",
            "roleStatus",
            &["Name", "Installed", "Subscription"],
            &["installed", "subscription"],
        ),
    ];
    for (title, name, header, switches) in lists {
        let Some(items) = blueprint[name].as_array().filter(|items| !items.is_empty()) else {
            continue;
        };
        let mut table = Table::new(header.iter().copied());
        for item in items {
            let yes_or_no = |name: &&str| if item[*name] == true { "yes" } else { "no" };
            let mut row = vec![plain(&item["name"])];
            row.extend(switches.iter().map(yes_or_no).map(str::to_owned));
            table.row(row);
        }
        text += &format!("\n{title}\n{}", table.render());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_details() {
        let text = details(&json!({
            "id": "a/b", "name": "Lab", "version": null, "description": "", "authors": ["x", "y"], "tags": [],
            "roleStatus": [{"name": "r", "installed": true}],
        }));
        assert!(
            text.starts_with("ID:          a/b\nName:        Lab\nVersion:     \nAuthors:     [x y]\n\nRoles:\n+--"),
            "{text}"
        );
        assert!(text.contains("| r    | yes       | no "), "{text}");
        assert!(
            !text.contains("Templates") && !text.contains("Tags"),
            "{text}"
        );
    }
}
