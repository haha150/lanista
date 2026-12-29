use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::rest::Upload;
use crate::root::Ctx;
use crate::table::{Align, Table};
use crate::utils::{base_name, decode, print_result, split_ids, tar_directory};
use crate::{info, warn};

pub fn register(root: &mut Command) {
    let role = Command::new("role", "Perform actions related to ansible roles")
        .aliases(&["roles"])
        .sub(
            Command::new("list", "List available Ansible roles on the Lanista host")
                .long("Get the name and version of available ansible roles on the Lanista host")
                .aliases(&["status", "get"])
                .args(Args::None)
                .run(|ctx, _| list(ctx, "role")),
        )
        .sub(
            Command::new("add <rolename | roleurl | -d directory>", "Add an ansible role to the lanista host")
                .long("Specify a role name (to pull from galaxy.ansible.com), a URL, or a local path to a role directory")
                .args(Args::Between(0, 1))
                .flags([
                    Flag::str("directory", "the path to the local directory of the role to install").short('d'),
                    Flag::bool("force", "force the role to be added").short('f'),
                    Flag::str("version", "the role version to install"),
                    Flag::bool("global", "install the role for all users").short('g'),
                ])
                .run(add_role),
        )
        .sub(
            Command::new("rm <rolename>", "Remove an ansible role from the lanista host")
                .long("Specify a role name to remove from the lanista host")
                .aliases(&["remove", "del"])
                .args(Args::Exact(1))
                .flag(Flag::bool("global", "remove the role that is installed for all users").short('g'))
                .run(remove_role),
        )
        .sub(
            Command::new(
                "scope <global|local> <rolename>[,<rolename>,...]",
                "Move or copy roles between global and local scopes",
            )
            .long("Move or copy one or more Ansible roles between global (all users) and local (current user) installation scopes. Provide scope as 'global' or 'local', followed by a comma-separated list of role names.")
            .args(Args::Exact(2))
            .flag(Flag::bool("copy", "copy the role instead of moving it (keeps the source)").short('c'))
            .run(scope),
        );
    let collection = Command::new("collection", "Perform actions related to ansible collections")
        .aliases(&["collections"])
        .sub(
            Command::new("list", "List available user Ansible collections on the Lanista host")
                .long("Get the name and version of available ansible collections on the Lanista host installed by the user (default Ansible collections are not shown)")
                .args(Args::None)
                .run(|ctx, _| list(ctx, "collection")),
        )
        .sub(
            Command::new("add <collection | url>", "Add an ansible collection to the lanista host")
                .long("Specify a collection name (to pull from galaxy.ansible.com), or a URL to a tar.gz collection artifact")
                .args(Args::Between(0, 1))
                .flags([
                    Flag::bool("force", "force the collection to be added").short('f'),
                    Flag::str("version", "the collection version to install"),
                    Flag::bool("global", "install the collection for all users").short('g'),
                ])
                .run(add_collection),
        )
        .sub(
            Command::new("rm <collection>", "Remove an ansible collection from the lanista host")
                .long("Specify a collection FQCN (namespace.name) to remove from the lanista host. ansible-galaxy has no collection remove, so Lanista deletes the collection's directory.")
                .aliases(&["remove", "del"])
                .args(Args::Exact(1))
                .flag(Flag::bool("global", "remove the collection installed for all users (admin only)").short('g'))
                .run(remove_collection),
        );
    root.add(
        Command::new(
            "ansible",
            "Perform actions related to ansible roles and collections",
        )
        .sub(role)
        .sub(collection),
    );
}

fn list(ctx: &mut Ctx, kind: &str) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Item {
        name: String,
        version: String,
        r#type: String,
        global: bool,
    }
    let items: Vec<Item> = decode(&ctx.get("/ansible")?)?;
    let mut table = Table::new(["Name", "Version", "Global"]).align(Align::Center);
    for item in items.into_iter().filter(|item| item.r#type == kind) {
        table.row([item.name, item.version, item.global.to_string()]);
    }
    table.print();
    Ok(())
}

fn remove_role(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({"role": m.args[0], "action": "remove", "global": m.bool("global")});
    print_result(&ctx.post("/ansible/role", &body)?)
}

fn add_role(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let dir = m.str("directory");
    match (m.args.first(), dir) {
        (None, "") => bail!("No role name or role directory specified"),
        (Some(role), "") => {
            let body = json!({
                "role": role, "force": m.bool("force"), "version": m.str("version"), "action": "install",
                "global": m.bool("global"),
            });
            print_result(&ctx.post("/ansible/role", &body)?)
        }
        (None, dir) => {
            let tar = tar_directory(dir.as_ref())
                .map_err(|e| anyhow!("Could not tar directory: {dir}, error: {e}"))?;
            let file = Upload {
                field: "file",
                name: &base_name(dir),
                data: &tar,
            };
            let fields = [("force", m.str("force")), ("global", m.str("global"))];
            let answer =
                ctx.client()?
                    .upload("PUT", &ctx.path("/ansible/role/fromtar"), &file, &fields);
            print_result(&ctx.finish(answer)?)
        }
        _ => bail!("You cannot specify a role name and a directory at the same time"),
    }
}

fn add_collection(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let name = m.args.first().context("No collection name specified")?;
    let body = json!({
        "collection": name, "force": m.bool("force"), "version": m.str("version"), "global": m.bool("global"),
    });
    print_result(&ctx.post("/ansible/collection", &body)?)
}

fn remove_collection(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({"collection": m.args[0], "action": "remove", "global": m.bool("global")});
    print_result(&ctx.post("/ansible/collection", &body)?)
}

fn scope(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Failure {
        role: String,
        error: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Done {
        success: Vec<String>,
        errors: Vec<Failure>,
    }
    let (scope, copy) = (&m.args[0], m.bool("copy"));
    ensure!(
        scope == "global" || scope == "local",
        "Scope must be either 'global' or 'local', got: {scope}"
    );
    let mut body = json!({"roles": split_ids(&m.args[1]), "global": scope == "global"});
    if copy {
        body["copy"] = true.into();
    }
    let answer = ctx.client()?.patch(&ctx.path("/ansible/role/scope"), &body);
    let done: Done = decode(&ctx.finish(answer)?).context("Failed to parse response")?;
    if !done.success.is_empty() {
        let action = if copy { "copied" } else { "moved" };
        info!(
            "Successfully {action} roles to {scope} scope: {}",
            done.success.join(", ")
        );
    }
    if !done.errors.is_empty() {
        warn!("Failed to process {} role(s):", done.errors.len());
        for failure in &done.errors {
            warn!("  - {}: {}", failure.role, failure.error);
        }
    }
    if done.success.is_empty() && done.errors.is_empty() {
        info!("No roles were processed");
    }
    Ok(())
}
