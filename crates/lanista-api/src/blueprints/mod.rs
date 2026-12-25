//! Blueprints: range configs to use again, own ones and those of sources.

mod access;
mod files;

pub use access::{
    list_blueprint_access_groups, list_blueprint_access_users, share_blueprint_with_groups,
    share_blueprint_with_users, unshare_blueprint_with_groups, unshare_blueprint_with_users,
};
pub use files::with_range_id_placeholder;

use crate::ansible_inventory::AnsibleInventory;
use crate::app::App;
use crate::archive::{self, BadArchive, ExtractOptions};
use crate::community::convert_range_config;
use crate::dto::{
    ApplyBlueprintRequest, BlueprintCreatedResponse,
    BlueprintCreatedResponseAnsibleResult as AnsibleResult, CopyBlueprintRequest,
    CreateBlueprintFromRangeRequest, CreateBlueprintRequest, InstallBlueprintDepsRequest,
    ListBlueprintsResponseItem, UpdateBlueprintConfigRequest,
};
use crate::http::{Answer, ApiError, Caller, Ctx, Response, fail, json, ok};
use crate::models::{Blueprint, Range, Source, Table, User};
use crate::range_config;
use crate::range_config_write::write_range_config;
use crate::records::NOT_IN_PATH;
use crate::roles::is_plain_name;
use crate::sources::install::Options;
use crate::sources::roles::{Vendored, install_requirements};
use crate::sources::schema::{BLUEPRINT_ID, infer_from_range_config};
use crate::sources::storage::{EXTRACT, checkout_dir};
use crate::sources::sync::{ansible_failures, describe, tags};
use crate::sources::walker::{base_name, walk_blueprint, walk_source};
use crate::sources::{global_roles_path, read_form, user_roles_path};
use crate::{templates, validate};
use http::StatusCode;
use http::header::CONTENT_DISPOSITION;
use percent_encoding::utf8_percent_encode;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

pub fn root_dir(app: &App) -> PathBuf {
    app.path("blueprints")
}

pub fn normalize_id(blueprint_id: &str) -> String {
    blueprint_id.trim().to_owned()
}

fn bad_request(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

/// A server error with some words before it.
fn internal(what: &str, error: &anyhow::Error) -> ApiError {
    let message = format!("{what}: {error:#}");
    fail(StatusCode::INTERNAL_SERVER_ERROR, message)
}

fn body<T: serde::de::DeserializeOwned>(ctx: &Ctx) -> Result<T, ApiError> {
    ctx.json()
        .map_err(|e| bad_request(format!("Invalid request body: {}", e.message)))
}

/// By its ID, or by that of its record.
fn lookup(app: &App, id: &str) -> Result<Option<Blueprint>, ApiError> {
    Ok(match Blueprint::find(&app.db, "blueprintID", id)? {
        None => Blueprint::by_id(&app.db, id)?,
        found => found,
    })
}

/// The blueprint in the path, without a look at who asks.
fn find_any(ctx: &Ctx) -> Result<Blueprint, ApiError> {
    let id = ctx.param("blueprintID").trim();
    if id.is_empty() {
        return Err(bad_request("Blueprint ID is required"));
    }
    lookup(&ctx.app, id)?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("Blueprint {id} not found")))
}

/// The blueprint in the path, if the user may use it.
fn find(ctx: &Ctx) -> Result<Blueprint, ApiError> {
    let blueprint = find_any(ctx)?;
    if access::access_type(&ctx.app, ctx.user()?, &blueprint)?.is_none() {
        let message = "You do not have access to this blueprint";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(blueprint)
}

/// The blueprint in the path, if the user may change it.
fn find_own(ctx: &Ctx, what: &str) -> Result<Blueprint, ApiError> {
    let (blueprint, user) = (find_any(ctx)?, ctx.user()?);
    if !user.is_admin() && blueprint.owner() != user.id() {
        let message = format!("You do not own this blueprint and cannot {what} it");
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(blueprint)
}

/// The config of a blueprint that `user` may use.
pub fn config_for_apply(ctx: &Ctx, user: &User, blueprint_id: &str) -> Result<Vec<u8>, ApiError> {
    let blueprint = lookup(&ctx.app, blueprint_id)?.ok_or_else(|| {
        let message = format!("blueprint {blueprint_id:?} not found");
        fail(StatusCode::NOT_FOUND, message)
    })?;
    if access::access_type(&ctx.app, user, &blueprint)?.is_none() {
        let message = "you do not have access to this blueprint";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    files::config(&ctx.app, &blueprint).map_err(|e| internal("Error reading blueprint config", &e))
}

/// The source that a blueprint comes from.
fn source_of(app: &App, blueprint: &Blueprint) -> Result<Option<Source>, ApiError> {
    Ok(match blueprint.source() {
        "" => None,
        id => Source::by_id(&app.db, id)?,
    })
}

fn public_id(blueprint: &Blueprint) -> &str {
    match blueprint.blueprint_id().trim() {
        "" => blueprint.id(),
        id => id,
    }
}

pub fn list_blueprints(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    let (source, tag) = (ctx.query("from-source").trim(), ctx.query("tag").trim());
    let source = match source {
        "" => None,
        id => match Source::find(&app.db, "sourceID", id)? {
            None => return json(StatusCode::OK, &[(); 0]),
            source => source,
        },
    };
    let mut answer = Vec::new();
    for b in Blueprint::select(&app.db, "1 ORDER BY updated DESC", &[])? {
        let tags: Vec<String> = b.get_json("tags").unwrap_or_default();
        if source.as_ref().is_some_and(|s| s.id() != b.source())
            || !tag.is_empty() && !tags.iter().any(|t| t == tag)
        {
            continue;
        }
        let Some(access_type) = access::access_type(app, user, &b)? else {
            continue;
        };
        let owner = access::user_ids(app, &[b.owner().to_owned()])?.pop();
        answer.push(ListBlueprintsResponseItem {
            blueprint_id: public_id(&b).into(),
            name: b.name().into(),
            description: b.description().into(),
            thumbnail_url: match b.thumbnail() {
                "" => String::new(),
                name => format!(
                    "/api/files/blueprints/{}/{}",
                    b.id(),
                    utf8_percent_encode(name, NOT_IN_PATH)
                ),
            },
            owner_user_id: owner.unwrap_or_default(),
            shared_users: access::user_ids(app, &b.shared_users())?,
            shared_groups: access::group_names(app, &b.shared_groups())?,
            access_type: access_type.into(),
            source_id: source_of(app, &b)?.map_or_else(String::new, |s| s.source_id().into()),
            tags,
            created: b.created().into(),
            updated: b.updated().into(),
        });
    }
    json(StatusCode::OK, &answer)
}

pub fn get_blueprint_detail(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let b = find(ctx)?;
    let config = files::config(app, &b).unwrap_or_default();
    let (templates, roles) = infer_from_range_config(&config).unwrap_or_default();
    let mut answer = json!({
        "id": b.blueprint_id(),
        "name": b.name(),
        "description": b.description(),
        "version": b.version(),
        "tags": b.get_json::<Vec<String>>("tags").unwrap_or_default(),
        "min_lanista_version": b.min_lanista_version(),
        "templateStatus": template_status(&ctx.caller()?, &templates),
        "roleStatus": role_status(app, ctx.user()?, &roles),
        "lastInstallStatus": b.last_install_status(),
        "lastInstallError": b.last_install_error(),
        "lastInstalledAt": b.last_installed_at(),
    });
    if let Some(source) = source_of(app, &b)? {
        answer["authors"] = json!(
            source
                .get_json::<Vec<String>>("authors")
                .unwrap_or_default()
        );
        answer["homepage"] = source.homepage().into();
        answer["license"] = source.license().into();
    }
    json(StatusCode::OK, &answer)
}

fn template_status(caller: &Caller, names: &[String]) -> Vec<Value> {
    let known = if names.is_empty() {
        Vec::new()
    } else {
        templates::status_of_all(caller).unwrap_or_else(|e| {
            tracing::warn!("cannot find out which templates are built: {e:#}");
            Vec::new()
        })
    };
    let built = |name: &String| known.iter().any(|t| t.name == *name && t.built);
    let status = |name| json!({"name": name, "built": built(name)});
    names.iter().map(status).collect()
}

fn role_status(app: &App, user: &User, names: &[String]) -> Vec<Value> {
    let inventory = AnsibleInventory::load(app, user.proxmox_username());
    let places = [
        global_roles_path(app),
        user_roles_path(app, user.proxmox_username()),
    ];
    let installed = |name: &String| {
        // Three parts: a role in a collection
        if let [namespace, collection, _, ..] = name.split('.').collect::<Vec<_>>()[..] {
            let collection = format!("{namespace}.{collection}");
            return inventory.collection(&collection).is_some();
        }
        let is_there = |p: &PathBuf| !p.as_os_str().is_empty() && p.join(name).is_dir();
        is_plain_name(name) && places.iter().any(is_there)
    };
    let status = |name| json!({"name": name, "installed": installed(name), "subscription": false});
    names.iter().map(status).collect()
}

/// Checks the ID for a new blueprint.
fn check_new_id(app: &App, id: &str) -> Result<(), ApiError> {
    if id.is_empty() {
        return Err(bad_request("Blueprint ID is required"));
    }
    if !BLUEPRINT_ID.is_match(id) {
        return Err(bad_request(
            "Blueprint ID must be a valid ID (e.g. 'blueprint-1', 'team/windows' or 'my_blueprint')",
        ));
    }
    if Blueprint::find(&app.db, "blueprintID", id)?.is_some() {
        let message = format!("Blueprint ID {id} already in use");
        return Err(fail(StatusCode::CONFLICT, message));
    }
    Ok(())
}

fn check_config(app: &App, config: &[u8]) -> anyhow::Result<()> {
    validate::check_schema(&validate::schema(app)?, config)
}

fn new_record(owner: &User, id: &str, name: &str, description: &str, version: &str) -> Blueprint {
    let mut blueprint = Blueprint::create();
    blueprint
        .set("blueprintID", id)
        .set("name", name)
        .set("description", description)
        .set("owner", owner.id())
        .set("version", version);
    blueprint
}

fn created(result: &str, blueprint: &Blueprint) -> Answer {
    let answer = BlueprintCreatedResponse {
        result: result.into(),
        blueprint_id: public_id(blueprint).into(),
        ..Default::default()
    };
    json(StatusCode::CREATED, &answer)
}

/// `text`, or something else when it is empty.
fn or(text: String, other: impl FnOnce() -> String) -> String {
    if text.is_empty() { other() } else { text }
}

pub fn create_blueprint(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    let request: CreateBlueprintRequest = body(ctx)?;
    let id = request.blueprint_id.trim();
    check_new_id(app, id)?;
    let config = if request.config.is_empty() {
        let example = fs::read(app.path("ansible/user-files/range-config.example.yml"));
        let example = example.ok().filter(|c| !c.is_empty());
        example.unwrap_or_else(|| b"lanista: []\n".to_vec())
    } else {
        convert_range_config(request.config.into_bytes())
    };
    check_config(app, &config)
        .map_err(|e| bad_request(format!("invalid blueprint config: {e:#}")))?;
    let name = or(request.name, || id.to_owned());
    let version = or(request.version, || "1.0.0".into());
    let mut blueprint = new_record(user, id, &name, &request.description, &version);
    blueprint
        .set("tags", tags(&request.tags))
        .set("min_lanista_version", request.min_lanista_version);
    files::build(app, &config, user)
        .and_then(|files| files::store(app, &files, &mut blueprint))
        .map_err(|e| internal("Error creating blueprint", &e))?;
    created("Blueprint created successfully", &blueprint)
}

pub fn create_blueprint_from_range(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    let request: CreateBlueprintFromRangeRequest = body(ctx)?;
    let id = request.blueprint_id.trim();
    check_new_id(app, id)?;
    let range = if request.range_id.is_empty() {
        ctx.range().map_err(|_| {
            bad_request("No source range provided and no range found in request context")
        })?
    } else {
        range_for(ctx, &request.range_id)?
    };
    let range_id = range.range_id();
    let config = fs::read(range_config::path(app, range_id))
        .map_err(|e| internal("Error reading range config", &e.into()))?;
    let config = with_range_id_placeholder(&config, range_id);
    let name = or(request.name, || format!("{} Blueprint", range.name()));
    let description = or(request.description, || {
        format!("Blueprint created from range {range_id}")
    });
    let mut blueprint = new_record(user, id, &name, &description, "1.0.0");
    files::build(app, &config, user)
        .and_then(|files| files::store(app, &files, &mut blueprint))
        .map_err(|e| internal("Error creating blueprint", &e))?;
    created("Blueprint created successfully", &blueprint)
}

/// A range that a request names, if the user may use it.
fn range_for(ctx: &Ctx, range_id: &str) -> Result<Range, ApiError> {
    let range = Range::find(&ctx.app.db, "rangeID", range_id)?.ok_or_else(|| {
        let message = format!("Range {range_id} not found");
        fail(StatusCode::NOT_FOUND, message)
    })?;
    if !ctx.user()?.is_admin() && !ctx.has_range_access(range.range_number()) {
        let message = format!("You do not have access to range {range_id}");
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(range)
}

pub fn copy_blueprint(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    let old = find(ctx)?;
    let request: CopyBlueprintRequest = body(ctx)?;
    let conflict = |message: String| fail(StatusCode::CONFLICT, message);
    let directory = files::directory(app, &old).ok_or_else(|| {
        conflict(
            "source blueprint has no blueprint dir on disk; cannot copy. Re-create or re-import the source blueprint."
                .into(),
        )
    })?;
    let config = files::config(app, &old)
        .map_err(|e| conflict(format!("source blueprint dir is unavailable: {e:#}")))?;
    let id = match request.blueprint_id.trim() {
        "" => free_copy_id(app, public_id(&old))?,
        id => id.to_owned(),
    };
    check_new_id(app, &id)?;
    let name = or(request.name, || format!("{} (Copy)", old.name()));
    let description = or(request.description, || old.description().into());
    let mut new = new_record(user, &id, &name, &description, old.version());
    new.set("tags", old.tags().clone())
        .set("min_lanista_version", old.min_lanista_version());
    if let Some(path) = app.db.file_path(&old, "thumbnail")
        && let Ok(content) = fs::read(&path)
    {
        new.set_file("thumbnail", &base_name(&path), content);
    }
    files::copy(app, &directory, &config)
        .and_then(|files| files::store(app, &files, &mut new))
        .map_err(|e| internal("Error copying blueprint", &e))?;
    created("Blueprint copied successfully", &new)
}

fn free_copy_id(app: &App, id: &str) -> Result<String, ApiError> {
    let id = if BLUEPRINT_ID.is_match(id) {
        id
    } else {
        "blueprint"
    };
    let mut candidate = format!("{id}-copy");
    for number in 2.. {
        if Blueprint::find(&app.db, "blueprintID", &candidate)?.is_none() {
            break;
        }
        candidate = format!("{id}-copy-{number}");
    }
    Ok(candidate)
}

pub fn apply_blueprint_to_range(ctx: &Ctx) -> Answer {
    let id = ctx.param("blueprintID").trim();
    if id.is_empty() {
        return Err(bad_request("Blueprint ID is required"));
    }
    let request: ApplyBlueprintRequest = body(ctx)?;
    let range = if request.range_id.is_empty() {
        let range = ctx.range()?;
        range_for(ctx, range.range_id())?
    } else {
        range_for(ctx, &request.range_id)?
    };
    let config = config_for_apply(ctx, ctx.user()?, id)?;
    write_range_config(&ctx.caller()?, &range, &config, request.force)?;
    ok(format!("Blueprint applied to range {}", range.range_id()))
}

pub fn delete_blueprint(ctx: &Ctx) -> Answer {
    let blueprint = find_own(ctx, "delete")?;
    // The files of a source belong to the source
    let directory =
        files::directory(&ctx.app, &blueprint).filter(|_| blueprint.source().is_empty());
    ctx.app
        .db
        .delete(&blueprint)
        .map_err(|e| internal("Error deleting blueprint", &e.into()))?;
    if let Some(directory) = directory
        && let Err(e) = fs::remove_dir_all(&directory)
    {
        tracing::error!("cannot delete {}: {e}", directory.display());
    }
    ok("Blueprint deleted successfully")
}

pub fn get_blueprint_config(ctx: &Ctx) -> Answer {
    let blueprint = find(ctx)?;
    let config = files::config(&ctx.app, &blueprint)
        .map_err(|e| internal("Error reading blueprint config", &e))?;
    match ctx.query("download") {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => {
            let name = blueprint.name().trim();
            let name = if name.is_empty() {
                public_id(&blueprint)
            } else {
                name
            };
            let name = name.to_lowercase().replace([' ', '/'], "-");
            Ok(
                Response::bytes(StatusCode::OK, "application/x-yaml", config)
                    .download(&format!("{name}.yml")),
            )
        }
        "" | "0" | "f" | "F" | "FALSE" | "false" | "False" => ok(String::from_utf8_lossy(&config)),
        _ => Err(bad_request("Invalid download query parameter")),
    }
}

pub fn update_blueprint_config(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let mut blueprint = find_own(ctx, "update")?;
    if !blueprint.source().is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            "cannot edit a source-derived blueprint; copy it to a local blueprint first or edit the source",
        ));
    }
    let request: UpdateBlueprintConfigRequest = body(ctx)?;
    if request.config.trim().is_empty() {
        return Err(bad_request("Blueprint config cannot be empty"));
    }
    let config = convert_range_config(request.config.into_bytes());
    check_config(app, &config).map_err(|e| bad_request(format!("Configuration error: {e:#}")))?;
    let mut rebuild = || {
        let owner = User::by_id(&app.db, blueprint.owner())?;
        let owner = owner.ok_or_else(|| anyhow::anyhow!("the blueprint has no owner"))?;
        let files = files::build(app, &config, &owner)?;
        files::replace(app, &files, &mut blueprint)
    };
    rebuild().map_err(|e| internal("Error rebuilding blueprint dir", &e))?;
    ok("Blueprint config updated successfully")
}

/// Notes at a blueprint how the installation of its roles went.
fn save_install_status(
    app: &App,
    blueprint: &mut Blueprint,
    results: &[AnsibleResult],
) -> Result<(), ApiError> {
    let failures = ansible_failures(results);
    let status = match failures.len() {
        0 => "ok",
        1 => "error",
        _ => "partial",
    };
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    blueprint
        .set("lastInstallStatus", status)
        .set("lastInstallError", failures.join("; "))
        .set("lastInstalledAt", now);
    Ok(app.db.save(blueprint)?)
}

/// Installs the roles and collections that a blueprint needs.
pub fn install_blueprint_deps(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    crate::roles::check_rights(app, user)?;
    let request: InstallBlueprintDepsRequest = ctx.json().unwrap_or_default();
    if request.global && !user.is_admin() {
        let message = "global requires admin caller";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    let mut blueprint = find(ctx)?;
    let source = blueprint.source().to_owned();
    let vendored = if source.is_empty() {
        Vendored::default()
    } else {
        let walked = walk_source(&checkout_dir(app, &source));
        walked.map(|w| Vendored::of(&w)).unwrap_or_default()
    };
    let options = Options {
        global: request.global,
        force: request.force_roles,
        no_deps: false,
        proxmox_username: user.proxmox_username().into(),
    };
    let yaml = files::requirements(app, &blueprint);
    let results = install_requirements(app, &yaml, &vendored, &source, &options);
    save_install_status(app, &mut blueprint, &results)?;
    let answer = json!({
        "blueprintID": ctx.param("blueprintID").trim(),
        "ansibleResults": results,
    });
    json(StatusCode::OK, &answer)
}

/// Takes a blueprint that another server exported.
pub fn import_blueprint(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    let form = read_form(ctx)?;
    let file = form.as_ref().and_then(|f| f.file("archive"));
    let (Some(form), Some(file)) = (&form, file) else {
        return Err(bad_request("form field 'archive' (file) is required"));
    };
    let unpacked = tempfile::tempdir()?;
    let options = ExtractOptions {
        strip_single_root: false,
        ..EXTRACT
    };
    archive::extract_tar_gz(file.file.path(), unpacked.path(), options).map_err(|e| {
        if e.is::<BadArchive>() {
            bad_request(format!("{e:#}"))
        } else {
            internal("cannot unpack the archive", &e)
        }
    })?;
    let mut walked = walk_blueprint(&files::unpacked_root(unpacked.path()))
        .map_err(|e| bad_request(format!("invalid blueprint dir: {e:#}")))?;
    let (id, name) = (form.value("id").trim(), form.value("name").trim());
    if !id.is_empty() {
        walked.manifest.id = id.into();
    }
    if !name.is_empty() {
        walked.manifest.name = name.into();
    }
    let id = &walked.manifest.id;
    check_new_id(app, id).map_err(|e| {
        if e.status != StatusCode::CONFLICT {
            return e;
        }
        let message = format!(
            "blueprint {id:?} already exists; choose another ID with --id or delete the existing blueprint first"
        );
        fail(StatusCode::CONFLICT, message)
    })?;
    let mut blueprint = new_record(user, id, "", "", "");
    describe(&mut blueprint, &walked);
    if !walked.requirements_yaml.trim_ascii().is_empty() {
        crate::roles::check_rights(app, user)?;
    }
    let config = convert_range_config(walked.config);
    files::copy(app, &walked.directory, &config)
        .and_then(|files| files::store(app, &files, &mut blueprint))
        .map_err(|e| internal("Error importing blueprint", &e))?;
    let options = Options {
        proxmox_username: user.proxmox_username().into(),
        ..Default::default()
    };
    let yaml = &walked.requirements_yaml;
    let results = install_requirements(app, yaml, &Vendored::default(), "", &options);
    save_install_status(app, &mut blueprint, &results)?;
    let answer = BlueprintCreatedResponse {
        id: blueprint.id().into(),
        blueprint_id: blueprint.blueprint_id().into(),
        ansible_results: results,
        ..Default::default()
    };
    json(StatusCode::CREATED, &answer)
}

pub fn export_blueprint(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let blueprint = find(ctx)?;
    let directory = files::directory(app, &blueprint).ok_or_else(|| {
        let message =
            "blueprint has no blueprint dir; cannot export until blueprint dir is rebuilt";
        fail(StatusCode::UNPROCESSABLE_ENTITY, message)
    })?;
    let file = files::config(app, &blueprint)
        .and_then(|config| files::export(app, &blueprint, &directory, &config))
        .map_err(|e| internal("Error exporting blueprint", &e))?;
    let name = files::export_name(blueprint.blueprint_id());
    let disposition = format!("attachment; filename=\"{name}.tar.gz\"");
    Ok(Response::file(file.path(), "application/gzip")?.header(CONTENT_DISPOSITION, &disposition))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use crate::models::Group;
    use crate::sources::tests::{FILES, pack, send_form};
    use std::path::Path;

    const SCHEMA: &str = "../../lanista-server/ansible/user-files/range-config.jsonschema";
    const CONFIG: &str = "lanista:\n  - vm_name: \"{{ range_id }}-a\"\n    hostname: \"{{ range_id }}-a\"\n    template: debian-12-x64-server-template\n    vlan: 10\n    ip_last_octet: 11\n    ram_gb: 2\n    cpus: 2\n    linux: true\n";

    fn start() -> TestApp {
        let t = testing::app("");
        fs::create_dir_all(t.path("ansible/user-files")).unwrap();
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join(SCHEMA);
        fs::copy(schema, t.path("ansible/user-files/range-config.jsonschema")).unwrap();
        t
    }

    fn create(t: &TestApp, key: &str, id: &str, config: &str) -> (u16, Value) {
        let body = json!({"blueprintID": id, "config": config, "tags": ["x"]});
        let (status, answer) = t.call("POST", "/blueprints", key, body);
        (status.as_u16(), answer)
    }

    fn get(t: &TestApp, id: &str) -> Blueprint {
        Blueprint::find(&t.db, "blueprintID", id).unwrap().unwrap()
    }

    #[test]
    fn placeholders() {
        let config = r#"# ALI-web01 is the web server
lanista:
  - vm_name: ALI-web01
    hostname: ALI-web01
    depends_on: [{vm_name: ALI-db, role: x}]
  - {vm_name: ALI-db, hostname: 'ALI-db', template: ALI-dbx-template, linux: true} # ALI-db
  - vm_name: other
    hostname: "ALI-web01-2"
    role_vars: {url: "http://ALI-web01:80/", owner: ALI-CE, list: [ALI-db, "ALI-web01"]}
"#;
        let want = r#"# {{ range_id }}-web01 is the web server
lanista:
  - vm_name: "{{ range_id }}-web01"
    hostname: "{{ range_id }}-web01"
    depends_on: [{vm_name: "{{ range_id }}-db", role: x}]
  - {vm_name: "{{ range_id }}-db", hostname: '{{ range_id }}-db', template: ALI-dbx-template, linux: true} # {{ range_id }}-db
  - vm_name: other
    hostname: "{{ range_id }}-web01-2"
    role_vars: {url: "http://{{ range_id }}-web01:80/", owner: ALI-CE, list: ["{{ range_id }}-db", "{{ range_id }}-web01"]}
"#;
        for (config, want) in [
            (config, want),
            ("lanista: [", "lanista: ["),
            (
                "lanista:\n  - vm_name: BOB-x\n",
                "lanista:\n  - vm_name: BOB-x\n",
            ),
            (want, want),
        ] {
            let got = with_range_id_placeholder(config.as_bytes(), "ALI");
            assert_eq!(String::from_utf8(got).unwrap(), want);
        }
    }

    #[test]
    fn create_change_copy_delete() {
        let t = start();
        let (_, key) = t.user("JD", 2, false);
        let (_, other) = t.user("XX", 3, false);
        let (_, admin) = t.user("AD", 4, true);
        assert_eq!(create(&t, &key, "../x", CONFIG).0, 400);
        assert_eq!(create(&t, &key, "x", "lanista: 5\n").0, 400);
        let (status, answer) = create(&t, &key, "team/x", CONFIG);
        assert_eq!(status, 201, "{answer}");
        assert_eq!(answer["blueprintID"], "team/x");
        assert_eq!(create(&t, &key, "team/x", CONFIG).0, 409);
        let id = get(&t, "team/x").id().to_owned();
        assert!(t.path(format!("blueprints/{id}/range-config.yml")).exists());
        assert_eq!(fs::read_dir(t.path("blueprints")).unwrap().count(), 1);

        let path = format!("/blueprints/{id}");
        let config = |key: &str| t.call("GET", &format!("{path}/config"), key, json!(null));
        assert_eq!(config(&key).1["result"], CONFIG);
        assert_eq!(config(&other).0, 403);
        assert_eq!(t.call("GET", "/blueprints/no", &key, json!(null)).0, 404);
        let list = |key: &str, query: &str| {
            let (_, answer) = t.call("GET", &format!("/blueprints{query}"), key, json!(null));
            answer.as_array().unwrap().clone()
        };
        assert_eq!(list(&other, ""), [] as [Value; 0]);
        assert_eq!(list(&admin, "?tag=x")[0]["accessType"], "admin");
        assert_eq!(
            list(&admin, "?tag=y").len() + list(&admin, "?from-source=no").len(),
            0
        );

        // Roles: from Galaxy, in a collection, with a known version
        let roles = t.path("users/jd/.ansible/roles");
        fs::create_dir_all(roles.join("known.role/meta")).unwrap();
        fs::write(
            roles.join("known.role/meta/.galaxy_install_info"),
            "version: 1.2.0\n",
        )
        .unwrap();
        let put = |key: &str, config: &str| {
            let body = json!({"config": config});
            t.call("PUT", &format!("{path}/config"), key, body)
        };
        let with_roles = |roles: &str| format!("{CONFIG}    roles: [{roles}]\n");
        assert_eq!(put(&other, CONFIG).0, 403);
        let (status, answer) = put(&key, &with_roles("known.role, a.b, n.c.r"));
        assert_eq!(status, 200, "{answer}");
        let file = t.path(format!("blueprints/{id}/requirements.yml"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "roles:\n    - name: a.b\n    - name: known.role\n      version: 1.2.0\ncollections:\n    - name: n.c\n"
        );
        // One of their own cannot be installed elsewhere; the old config stays
        fs::create_dir_all(roles.join("mine")).unwrap();
        for bad in ["mine", "../../x"] {
            let (status, answer) = put(&key, &with_roles(&format!("'{bad}'")));
            assert!(status.as_u16() >= 400, "{answer}");
        }
        assert!(file.exists());
        let (_, detail) = t.call("GET", &path, &key, json!(null));
        assert_eq!(
            detail["roleStatus"][1],
            json!({"name": "known.role", "installed": true, "subscription": false})
        );

        let copy = |key: &str, body| t.call("POST", &format!("{path}/copy"), key, body);
        assert_eq!(copy(&other, json!(null)).0, 403);
        assert_eq!(copy(&key, json!(null)).1["blueprintID"], "team/x-copy");
        assert_eq!(copy(&key, json!(null)).1["blueprintID"], "team/x-copy-2");
        let new = get(&t, "team/x-copy");
        assert_eq!((new.name(), new.version()), ("team/x (Copy)", "1.0.0"));
        assert!(
            t.path(format!("blueprints/{}/requirements.yml", new.id()))
                .exists()
        );

        assert_eq!(t.call("DELETE", &path, &other, json!(null)).0, 403);
        assert_eq!(t.call("DELETE", &path, &key, json!(null)).0, 200);
        assert!(!t.path(format!("blueprints/{id}")).exists());
    }

    /// A record must not make us read or delete something else.
    #[test]
    fn records_with_strange_paths() {
        let t = start();
        let (user, key) = t.user("JD", 2, false);
        fs::create_dir_all(t.path("blueprints/other")).unwrap();
        fs::create_dir_all(t.path("precious")).unwrap();
        for directory in ["blueprints", "precious"] {
            fs::write(t.path(directory).join("range-config.yml"), CONFIG).unwrap();
        }
        let root = root_dir(&t).to_string_lossy().into_owned();
        for path in [
            root.clone(),
            format!("{root}/"),
            format!("{root}/."),
            format!("{root}/.."),
            format!("{root}/../precious"),
            t.path("precious").to_string_lossy().into_owned(),
            "precious".into(),
            "/".into(),
        ] {
            let mut b = new_record(&user, "b", "b", "", "");
            b.set("blueprintDirPath", path.as_str());
            t.db.save(&mut b).unwrap();
            assert_eq!(files::directory(&t, &b), None, "{path}");
            assert_eq!(
                t.call("GET", "/blueprints/b/config", &key, json!(null)).0,
                500
            );
            assert_eq!(
                t.call("GET", "/blueprints/b/export", &key, json!(null)).0,
                422
            );
            assert_eq!(
                t.call("POST", "/blueprints/b/copy", &key, json!(null)).0,
                409
            );
            assert_eq!(t.call("DELETE", "/blueprints/b", &key, json!(null)).0, 200);
        }
        assert!(t.path("precious/range-config.yml").exists());
        assert!(t.path("blueprints/other").exists());
        // The same for blueprints of sources
        let mut source = Source::create();
        source
            .set("sourceID", "s")
            .set("name", "s")
            .set("type", "upload");
        source.set("owner", user.id());
        t.db.save(&mut source).unwrap();
        fs::create_dir_all(checkout_dir(&t, source.id())).unwrap();
        for path in [
            "../../precious/range-config.yml",
            "/etc/passwd",
            "",
            "range-config.yml",
        ] {
            let mut b = new_record(&user, "s/b", "b", "", "");
            b.set("source", source.id()).set("config_path", path);
            t.db.save(&mut b).unwrap();
            assert!(files::config(&t, &b).is_err(), "{path}");
            assert_eq!(files::directory(&t, &b), None, "{path}");
            t.db.delete(&b).unwrap();
        }
    }

    #[test]
    fn sharing() {
        let t = start();
        let (me, key) = t.user("JD", 2, false);
        let (friend, friend_key) = t.user("FR", 3, false);
        let (_, stranger_key) = t.user("ST", 4, false);
        create(&t, &key, "b", CONFIG);
        let mut group = Group::create();
        group
            .set("name", "team")
            .add_to("managers", me.id())
            .add_to("members", friend.id());
        t.db.save(&mut group).unwrap();
        let mut foreign = Group::create();
        t.db.save(foreign.set("name", "foreign")).unwrap();
        let change = |method: &str, what: &str, key: &str, body| {
            t.call(method, &format!("/blueprints/b/share/{what}"), key, body)
        };
        let access = |key: &str| {
            let (_, list) = t.call("GET", "/blueprints", key, json!(null));
            list[0]["accessType"].as_str().unwrap_or("").to_owned()
        };
        assert_eq!(
            change("POST", "users", &stranger_key, json!({"userIDs": ["ST"]})).0,
            403
        );
        assert_eq!(
            change("POST", "users", &key, json!({"userIDs": [" "]})).0,
            400
        );
        let (_, answer) = change(
            "POST",
            "users",
            &key,
            json!({"userIDs": ["FR, ST", "FR", "NO"]}),
        );
        assert_eq!(
            answer,
            json!({"success": ["FR"], "errors": [
                {"item": "ST", "reason": "You are not a manager of a group that contains user ST"},
                {"item": "NO", "reason": "User NO not found"},
            ]})
        );
        assert_eq!(access(&friend_key), "direct");
        let (_, answer) = change("POST", "users", &key, json!({"userIDs": ["FR"]}));
        assert_eq!(
            answer["errors"][0]["reason"],
            "Blueprint already shared with user FR"
        );
        let (_, answer) = change(
            "POST",
            "groups",
            &key,
            json!({"groupNames": ["team", "foreign"]}),
        );
        assert_eq!(answer["success"], json!(["team"]));
        assert_eq!(
            answer["errors"][0]["reason"],
            "You are not a manager of group foreign"
        );
        let (_, answer) = t.call("GET", "/blueprints/b/access/users", &key, json!(null));
        assert_eq!(
            answer,
            json!([
                {"userID": "FR", "name": "FR", "access": ["direct", "group-member"], "groups": ["team"]},
                {"userID": "JD", "name": "JD", "access": ["group-manager", "owner"], "groups": ["team"]},
            ])
        );
        let (_, answer) = t.call("GET", "/blueprints/b/access/groups", &key, json!(null));
        assert_eq!(
            answer,
            json!([{"groupName": "team", "managers": ["JD"], "members": ["FR"]}])
        );
        change("DELETE", "users", &key, json!({"userIDs": ["FR"]}));
        assert_eq!(access(&friend_key), "group");
        change("DELETE", "groups", &key, json!({"groupNames": ["team"]}));
        assert_eq!(access(&friend_key), "");
        let (_, answer) = change("DELETE", "groups", &key, json!({"groupNames": ["team"]}));
        assert_eq!(
            answer["errors"][0]["reason"],
            "Blueprint is not shared with group team"
        );
    }

    #[test]
    fn export_and_import() {
        let t = start();
        t.program(
            "ansible-galaxy",
            "echo '- else.where (1.0.0) was installed successfully'",
        );
        let (_, key) = t.user("JD", 2, false);
        // One of a source: its config has another name and place, and a picture
        let picture = ("r/blueprints/lab/my.png", "\u{89}");
        let manifest = "id: lab\nname: Lab\ndescription: |\n  two\n  lines\nversion: 1.0.0\nconfig: conf/lab.yml\ntags: [x]\n";
        let mut content: Vec<_> = FILES.to_vec();
        content.retain(|(n, _)| !n.ends_with("lab/blueprint.yml"));
        content.push(("r/blueprints/lab/blueprint.yml", manifest));
        content.push(picture);
        let send = |path: &str, fields: &[(&str, &str)], archive: &[u8]| {
            let file = Some(("archive", "x.tar.gz", archive));
            send_form(&t, "POST", path, &key, fields, file)
        };
        send(
            "/sources",
            &[("type", "upload"), ("id", "src")],
            &pack(&content),
        );
        let body = json!({"selection": {"blueprints": ["lab"]}});
        let (status, answer) = t.call("POST", "/sources/src/install", &key, body);
        assert_eq!(status, 200, "{answer}");
        let mut b = get(&t, "src/lab");
        b.set_file("thumbnail", "p.png", b"\x89PNG\r\n\x1a\n".to_vec());
        t.db.save(&mut b).unwrap();
        let export = |id: &str| {
            let request = http::Request::get(format!("/api/v2/blueprints/{id}/export"))
                .header("X-API-KEY", &key)
                .body(axum::body::Body::empty())
                .unwrap();
            let (status, archive) = t.send(request);
            assert_eq!(status, 200, "{}", String::from_utf8_lossy(&archive));
            archive
        };
        let archive = export("src%2Flab");
        assert_eq!(send("/blueprints/import", &[], &archive).0, 409);
        let (status, answer) = send(
            "/blueprints/import",
            &[("id", "mine"), ("name", "N")],
            &archive,
        );
        assert_eq!(status, 201, "{answer}");
        assert_eq!(answer["ansibleResults"][0]["version"], "1.0.0");
        let new = get(&t, "mine");
        assert_eq!(
            (new.name(), new.description(), new.version()),
            ("N", "two\nlines\n", "1.0.0")
        );
        assert_eq!(new.last_install_status(), "ok");
        assert!(!new.thumbnail().is_empty());
        let config = files::config(&t, &new).unwrap();
        assert!(config.starts_with(b"lanista:"), "{config:?}");
        assert!(
            t.path(format!("blueprints/{}/conf/lab.yml", new.id()))
                .exists()
        );
        assert_eq!(
            send("/blueprints/import", &[("id", "again")], &export("mine")).0,
            201
        );
        // What an import refuses
        let bad: [&[(&str, &str)]; 3] = [
            &[("x", "y")],
            &[(
                "blueprint.yml",
                "id: a\nname: a\nversion: 1.0.0\nconfig: ../x\n",
            )],
            &[("a/blueprint.yml", manifest)],
        ];
        for files in bad {
            assert_eq!(send("/blueprints/import", &[], &pack(files)).0, 400);
        }
        assert_eq!(send("/blueprints/import", &[], b"no archive").0, 400);
        assert_eq!(Blueprint::all(&t.db).unwrap().len(), 3);
        // The roles of a blueprint that is not from a source, too
        let (status, answer) = t.call("POST", "/blueprints/mine/install", &key, json!(null));
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["ansibleResults"][0]["name"], "else.where");
        // It belongs to the source
        let body = json!({"config": CONFIG});
        assert_eq!(
            t.call("PUT", "/blueprints/src%2Flab/config", &key, body).0,
            409
        );
    }

    #[test]
    fn from_a_range() {
        let t = start();
        let (_, key) = t.user("JD", 2, false);
        t.range("SECRET", 5);
        fs::create_dir_all(t.path("ranges/JD")).unwrap();
        let config = CONFIG.replace("{{ range_id }}", "JD");
        fs::write(t.path("ranges/JD/range-config.yml"), config).unwrap();
        let from = |id: &str, range: &str| {
            let body = json!({"blueprintID": id, "rangeID": range});
            t.call("POST", "/blueprints/from-range", &key, body)
        };
        assert_eq!(from("a", "NO").0, 404);
        assert_eq!(from("a", "SECRET").0, 403);
        assert_eq!(from("a", "JD").0, 201);
        let (status, answer) = from("b", "");
        assert_eq!(status, 201, "{answer}");
        assert_eq!(files::config(&t, &get(&t, "b")).unwrap(), CONFIG.as_bytes());
        let body = json!({"rangeID": "SECRET"});
        assert_eq!(t.call("POST", "/blueprints/b/apply", &key, body).0, 403);
    }
}
