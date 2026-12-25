//! Sources: git repositories with blueprints, templates and roles.

pub mod catalog;
pub mod collections;
pub mod install;
pub mod roles;
pub mod schema;
pub mod storage;
pub mod sync;
pub mod walker;

use crate::app::App;
use crate::community;
use crate::dto::{
    CreateSourceRequest, DeleteSourceResponse, InstallRequest, ListSourceCollectionsResponseItem,
    ListSourceRolesResponseItem, ListSourceTemplatesResponseItem, RegisterSourceResponse,
    SourceBlueprintListItem, SourceResponse, UpdateSourceRequest,
};
use crate::http::{Answer, ApiError, Ctx, Form, Upload, fail, json};
use crate::models::{Blueprint, Source, SourceArtifact, Table, User};
use http::StatusCode;
use http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use install::Options;
use regex::Regex;
use std::path::PathBuf;
use std::sync::LazyLock;
use storage::{MAX_ARCHIVE, check_git_ref, check_git_url, checkout_dir};
use sync::{Archive, Choice, NotAvailable, SyncResult, locked};

static SOURCE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_\-]*$").expect("a pattern"));

/// Where roles and collections are, for all or for one user. An empty user name gives an empty path: there is no
/// place then, and ansible-galaxy takes its own.
pub fn global_roles_path(app: &App) -> PathBuf {
    app.path("resources/global-roles")
}

pub fn global_collections_path(app: &App) -> PathBuf {
    app.path("resources/global-collections")
}

pub fn user_ansible_home(app: &App, proxmox_username: &str) -> PathBuf {
    if proxmox_username.is_empty() {
        return PathBuf::new();
    }
    app.path(format!("users/{proxmox_username}/.ansible"))
}

pub fn user_roles_path(app: &App, proxmox_username: &str) -> PathBuf {
    below_home(app, proxmox_username, "roles")
}

pub fn user_collections_path(app: &App, proxmox_username: &str) -> PathBuf {
    below_home(app, proxmox_username, "collections")
}

fn below_home(app: &App, proxmox_username: &str, name: &str) -> PathBuf {
    match user_ansible_home(app, proxmox_username) {
        home if home.as_os_str().is_empty() => home,
        home => home.join(name),
    }
}

fn bad_request(message: impl std::fmt::Display) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message.to_string())
}

fn conflict(message: String) -> ApiError {
    fail(StatusCode::CONFLICT, message)
}

fn internal(error: anyhow::Error) -> ApiError {
    fail(StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}"))
}

/// The form of a request; `None` when it has JSON.
pub(crate) fn read_form(ctx: &Ctx) -> Result<Option<Form>, ApiError> {
    if !ctx.header(CONTENT_TYPE).starts_with("multipart/form-data") {
        return Ok(None);
    }
    let too_large = || {
        let message = format!("upload exceeds {MAX_ARCHIVE}-byte limit");
        fail(StatusCode::PAYLOAD_TOO_LARGE, message)
    };
    let length = ctx.header(CONTENT_LENGTH).parse::<u64>();
    if length.is_ok_and(|l| l > MAX_ARCHIVE) {
        return Err(too_large());
    }
    let form = ctx.form(MAX_ARCHIVE).map_err(|e| {
        if e.message.contains("exceeded") {
            too_large()
        } else {
            e
        }
    })?;
    Ok(Some(form))
}

fn archive(upload: &Upload) -> Archive<'_> {
    (upload.file.path(), &upload.name)
}

fn check_global(global: bool, user: &User) -> Result<(), ApiError> {
    if global && !user.is_admin() {
        let message = "global requires admin caller";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(())
}

/// Adds a source and returns what it offers. It installs nothing.
pub fn create_source(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let form = read_form(ctx)?;
    let mut request = match &form {
        None => ctx.json::<CreateSourceRequest>()?,
        Some(form) => {
            let text = |field: &str| form.value(field).trim().to_owned();
            CreateSourceRequest {
                id: text("id"),
                r#type: text("type"),
                url: text("url"),
                r#ref: text("ref"),
                global: form.value("global") == "true",
                force: form.value("force") == "true",
            }
        }
    };
    let upload = form.as_ref().and_then(|f| f.file("archive"));
    check_global(request.global, user)?;
    let is_git = match &*request.r#type {
        "git" => true,
        "upload" => false,
        other => {
            return Err(bad_request(format!(
                "type must be 'git' or 'upload', got {other:?}"
            )));
        }
    };
    if is_git {
        let url = &request.url;
        if url == community::SOURCE_ID || community::is_community_source(url) {
            request.url = community::SOURCE_URL.into();
        } else if !url.is_empty() {
            check_git_url(url).map_err(bad_request)?;
        }
        check_git_ref(&request.r#ref).map_err(bad_request)?;
    }
    let explicit = request.id.trim();
    let id = if explicit.is_empty() {
        let name = if is_git {
            &*request.url
        } else {
            upload.map_or("", |u| &u.name)
        };
        let derived = derive_id(is_git, name).ok_or_else(|| {
            bad_request("could not auto-derive sourceID; provide an explicit sourceID override")
        })?;
        format!("{}-{derived}", user.user_id())
    } else {
        explicit.to_owned()
    };
    if !SOURCE_ID.is_match(&id) {
        let pattern = SOURCE_ID.as_str();
        return Err(bad_request(format!(
            "sourceID {id:?} does not match {pattern}"
        )));
    }
    let taken = Source::select(&ctx.app.db, "sourceID = ?", &[&id])?;
    if let Some(mut source) = taken.iter().find(|s| s.owner() == user.id()).cloned() {
        if source.r#type() != request.r#type {
            return Err(conflict(format!(
                "source {id:?} already exists with type {:?}; choose a different source ID",
                source.r#type()
            )));
        }
        if is_git && !request.url.is_empty() && request.url != source.url() {
            return Err(conflict(format!(
                "source {id:?} already exists pointing at {}; choose a different source ID, or update the existing \
                 source's url",
                source.url()
            )));
        }
        let lock = source.clone();
        let walked = locked(&ctx.app, &lock, || {
            sync::fetch(&ctx.app, &mut source, upload.map(archive))
        });
        let walked = walked.map_err(|e| bad_request(format!("{e:#}")))?;
        return registered(ctx, user, &source, &walked);
    }
    if !taken.is_empty() {
        return Err(conflict(if explicit.is_empty() {
            format!(
                "auto-derived source id {id:?} is already in use; provide an explicit source id"
            )
        } else {
            format!("source id {id:?} is already in use; choose a different id")
        }));
    }
    let mut source = Source::create();
    source
        .set("sourceID", id.as_str())
        .set("name", id.as_str())
        .set("type", request.r#type.as_str())
        .set("owner", user.id());
    if is_git {
        if request.url.is_empty() {
            return Err(bad_request("url is required for git sources"));
        }
        let name = match &*request.r#ref {
            "" => "HEAD",
            name => name,
        };
        source.set("url", request.url.as_str()).set("ref", name);
    } else if upload.is_none() {
        return Err(bad_request(
            "upload sources require an 'archive' file field (.tar.gz, .tgz, or .zip)",
        ));
    }
    ctx.app.db.save(&mut source)?;
    let lock = source.clone();
    let walked = locked(&ctx.app, &lock, || {
        let walked = sync::fetch(&ctx.app, &mut source, upload.map(archive)).and_then(|walked| {
            sync::apply_manifest(&mut source, walked.manifest.as_ref());
            source.set("lastSyncError", "");
            ctx.app.db.save(&mut source)?;
            Ok(walked)
        });
        if walked.is_err() {
            let _ = std::fs::remove_dir_all(checkout_dir(&ctx.app, source.id()));
            if let Err(e) = ctx.app.db.delete(&source) {
                tracing::error!("cannot delete the source {id}: {e}");
            }
        }
        walked
    });
    let walked = walked.map_err(|e| bad_request(format!("{e:#}")))?;
    registered(ctx, user, &source, &walked)
}

fn registered(ctx: &Ctx, viewer: &User, source: &Source, walked: &walker::WalkedSource) -> Answer {
    let catalog = catalog::compute(&ctx.app, viewer, source, walked)?;
    let answer = RegisterSourceResponse {
        source_id: source.source_id().into(),
        catalog,
    };
    json(StatusCode::OK, &answer)
}

/// `owner-repository` of a git address, or the name of an archive, as an ID.
fn derive_id(is_git: bool, name: &str) -> Option<String> {
    if is_git && community::is_community_source(name) {
        return Some(community::SOURCE_ID.into());
    }
    let mut name = name.trim();
    let joined;
    if is_git {
        name = name.strip_suffix('/').unwrap_or(name);
        let path = match (name.split_once("://"), name.rsplit_once(':')) {
            (Some((_, rest)), _) => rest.split_once('/').map_or("", |(_, path)| path),
            (None, Some((_, path))) => path,
            (None, None) => name,
        };
        let mut parts = path.rsplit('/');
        let repository = parts.next().unwrap_or("");
        joined = match parts.next().filter(|o| !o.is_empty()) {
            Some(owner) => format!("{owner}-{repository}"),
            None => repository.to_owned(),
        };
        name = &joined;
    }
    let name = name.to_lowercase();
    let endings = [".tar.gz", ".tgz", ".zip", ".git"];
    let name = endings
        .iter()
        .find_map(|e| name.strip_suffix(e))
        .unwrap_or(&name);
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    let words: Vec<_> = name
        .split(|c| !allowed(c))
        .filter(|w| !w.is_empty())
        .collect();
    Some(words.join("-")).filter(|id| SOURCE_ID.is_match(id))
}

fn sync_response(source: &Source, result: &SyncResult) -> Answer {
    let mut answer = serde_json::to_value(result)?;
    answer["sourceID"] = source.source_id().into();
    json(StatusCode::OK, &answer)
}

fn to_response(app: &App, source: &Source) -> SourceResponse {
    let owner = User::by_id(&app.db, source.owner()).ok().flatten();
    let owner = owner
        .as_ref()
        .map(|o| o.user_id())
        .filter(|id| !id.is_empty());
    SourceResponse {
        id: source.id().into(),
        source_id: source.source_id().into(),
        name: source.name().into(),
        description: source.description().into(),
        authors: source.get_json("authors").unwrap_or_default(),
        homepage: source.homepage().into(),
        license: source.license().into(),
        r#type: source.r#type().into(),
        url: source.url().into(),
        r#ref: source.r#ref().into(),
        owner_user_id: owner.unwrap_or(source.owner()).into(),
        last_synced_at: source.get_str("lastSyncedAt").into(),
        last_sync_status: source.last_sync_status().into(),
        last_sync_error: source.last_sync_error().into(),
    }
}

/// The source in the path. Everybody sees their own; admins see all, unless they work for somebody else.
fn find_source(ctx: &Ctx) -> Result<Source, ApiError> {
    let (user, id) = (ctx.user()?, ctx.param("sourceID"));
    let sources = Source::select(&ctx.app.db, "sourceID = ?", &[&id])?;
    let sees_all = user.is_admin() && ctx.query("userID").is_empty();
    let found = sources
        .into_iter()
        .find(|s| sees_all || s.owner() == user.id());
    found.ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("source {id:?} not found")))
}

pub fn list_sources(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let condition = "(owner = ? OR ?) ORDER BY created DESC, rowid DESC";
    let sources = Source::select(&ctx.app.db, condition, &[&user.id(), &user.is_admin()])?;
    let answer: Vec<_> = sources.iter().map(|s| to_response(&ctx.app, s)).collect();
    json(StatusCode::OK, &answer)
}

pub fn get_source(ctx: &Ctx) -> Answer {
    json(StatusCode::OK, &to_response(&ctx.app, &find_source(ctx)?))
}

/// Changes the address of a source, or takes a new archive and installs what was installed from the old one.
pub fn update_source(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let mut source = find_source(ctx)?;
    let form = read_form(ctx)?;
    let request = match &form {
        None => ctx.json::<UpdateSourceRequest>()?,
        Some(form) => UpdateSourceRequest {
            r#ref: form.value("ref").trim().into(),
            url: form.value("url").trim().into(),
            global: form.value("global") == "true",
            force: form.value("force") == "true",
        },
    };
    let upload = form.as_ref().and_then(|f| f.file("archive"));
    check_global(request.global, user)?;
    let is_git = source.r#type() == "git";
    if upload.is_some() && is_git {
        return Err(bad_request(
            "archive uploads are only valid for upload-type sources; this source is git-backed",
        ));
    }
    for (field, value) in [("ref", &request.r#ref), ("url", &request.url)] {
        if !value.is_empty() && !is_git {
            let message = format!("{field} is only meaningful for git-type sources");
            return Err(bad_request(message));
        }
    }
    if !request.r#ref.is_empty() {
        check_git_ref(&request.r#ref).map_err(bad_request)?;
        source.set("ref", request.r#ref.as_str());
    }
    if !request.url.is_empty() && request.url != source.url() {
        check_git_url(&request.url).map_err(bad_request)?;
        source.set("url", request.url.as_str());
        locked(&ctx.app, &source, || {
            let _ = std::fs::remove_dir_all(checkout_dir(&ctx.app, source.id()));
        });
    }
    ctx.app.db.save(&mut source)?;
    let Some(upload) = upload else {
        return json(StatusCode::OK, &to_response(&ctx.app, &source));
    };
    let options = Options {
        global: request.global,
        force: request.force,
        no_deps: false,
        proxmox_username: user.proxmox_username().into(),
    };
    let archive = Some(archive(upload));
    let result = sync::install(&ctx.app, &mut source, archive, Choice::Installed, &options);
    let result = result.map_err(|e| bad_request(format!("{e:#}")))?;
    sync_response(&source, &result)
}

pub fn delete_source(ctx: &Ctx) -> Answer {
    let source = find_source(ctx)?;
    locked(&ctx.app, &source, || {
        let _ = std::fs::remove_dir_all(checkout_dir(&ctx.app, source.id()));
        ctx.app.db.delete(&source)
    })?;
    let answer = DeleteSourceResponse {
        status: "deleted".into(),
    };
    json(StatusCode::OK, &answer)
}

/// Gets the newest files. It installs nothing.
pub fn sync_source(ctx: &Ctx) -> Answer {
    let mut source = find_source(ctx)?;
    let walked = sync::refresh(&ctx.app, &mut source).map_err(internal)?;
    let mut result = SyncResult::default();
    result.blueprint_results.undeclared_dependencies = catalog::undeclared(&walked);
    sync_response(&source, &result)
}

pub fn get_source_catalog(ctx: &Ctx) -> Answer {
    let source = find_source(ctx)?;
    let walked = walker::walk_source(&checkout_dir(&ctx.app, source.id())).map_err(internal)?;
    let catalog = catalog::compute(&ctx.app, ctx.user()?, &source, &walked)?;
    json(StatusCode::OK, &catalog)
}

pub fn install_source(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    crate::roles::check_rights(&ctx.app, user)?;
    let mut source = find_source(ctx)?;
    let request: InstallRequest = ctx.json()?;
    check_global(request.global, user)?;
    let options = Options {
        global: request.global,
        force: request.force,
        no_deps: request.no_deps,
        proxmox_username: user.proxmox_username().into(),
    };
    let choice = request.selection.map_or(Choice::All, Choice::These);
    let result = sync::install(&ctx.app, &mut source, None, choice, &options);
    let result = result.map_err(|e| match e.downcast::<NotAvailable>() {
        Ok(e) => bad_request(e),
        Err(e) => internal(e),
    })?;
    sync_response(&source, &result)
}

pub fn list_source_blueprints(ctx: &Ctx) -> Answer {
    let source = find_source(ctx)?;
    let condition = "source = ? ORDER BY sourceBlueprintID";
    let blueprints = Blueprint::select(&ctx.app.db, condition, &[&source.id()])?;
    let to_item = |b: &Blueprint| SourceBlueprintListItem {
        id: format!("{}/{}", source.source_id(), b.source_blueprint_id()),
        source_id: source.source_id().into(),
        source_blueprint_id: b.source_blueprint_id().into(),
        name: b.name().into(),
        description: b.description().into(),
        version: b.version().into(),
        authors: source.get_json("authors").unwrap_or_default(),
        homepage: source.homepage().into(),
        license: source.license().into(),
        tags: b.get_json("tags").unwrap_or_default(),
        min_lanista_version: b.min_lanista_version().into(),
    };
    let answer: Vec<_> = blueprints.iter().map(to_item).collect();
    json(StatusCode::OK, &answer)
}

/// What was installed from the source in the path.
fn artifacts(ctx: &Ctx, kinds: &[&str]) -> Result<Vec<SourceArtifact>, ApiError> {
    let source = find_source(ctx)?;
    let condition = "source = ? ORDER BY name";
    let mut found = SourceArtifact::select(&ctx.app.db, condition, &[&source.id()])?;
    found.retain(|a| kinds.contains(&a.kind()));
    Ok(found)
}

pub fn list_source_templates(ctx: &Ctx) -> Answer {
    let found = artifacts(ctx, &["template"])?;
    let to_item = |a: &SourceArtifact| ListSourceTemplatesResponseItem {
        name: a.name().into(),
        version: a.version().into(),
    };
    json(
        StatusCode::OK,
        &found.iter().map(to_item).collect::<Vec<_>>(),
    )
}

pub fn list_source_roles(ctx: &Ctx) -> Answer {
    let found = artifacts(ctx, &["local_role", "galaxy_role"])?;
    let to_item = |a: &SourceArtifact| ListSourceRolesResponseItem {
        name: a.name().into(),
        version: a.version().into(),
        scope: a.kind().trim_end_matches("_role").into(),
    };
    json(
        StatusCode::OK,
        &found.iter().map(to_item).collect::<Vec<_>>(),
    )
}

pub fn list_source_collections(ctx: &Ctx) -> Answer {
    let found = artifacts(ctx, &["collection"])?;
    let to_item = |a: &SourceArtifact| ListSourceCollectionsResponseItem {
        name: a.name().into(),
        version: a.version().into(),
    };
    json(
        StatusCode::OK,
        &found.iter().map(to_item).collect::<Vec<_>>(),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use axum::body::Body;
    use serde_json::{Value, json};
    use std::fs;
    use std::path::Path;

    /// Packs files (names and contents) into a `.tar.gz`.
    pub fn pack(files: &[(&str, &str)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            Default::default(),
        ));
        for (name, content) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, name, content.as_bytes())
                .unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// Sends a form with fields and an archive.
    pub fn send_form(
        t: &TestApp,
        method: &str,
        path: &str,
        key: &str,
        fields: &[(&str, &str)],
        file: Option<(&str, &str, &[u8])>,
    ) -> (u16, Value) {
        let mut body = Vec::new();
        for (name, value) in fields {
            let part = format!(
                "--XX\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            );
            body.extend(part.bytes());
        }
        if let Some((field, name, content)) = file {
            let part = format!(
                "--XX\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n\r\n"
            );
            body.extend(part.bytes());
            body.extend(content);
            body.extend(b"\r\n");
        }
        body.extend(b"--XX--\r\n");
        let request = http::Request::builder()
            .method(method)
            .uri(format!("/api/v2{path}"))
            .header("X-API-KEY", key)
            .header(CONTENT_TYPE, "multipart/form-data; boundary=XX")
            .body(Body::from(body))
            .unwrap();
        let (status, answer) = t.send(request);
        let text = String::from_utf8_lossy(&answer).into_owned();
        let answer = serde_json::from_slice(&answer).unwrap_or(Value::String(text));
        (status.as_u16(), answer)
    }

    const PACKER: &str = "variable \"vm_name\" {\n  default = \"mine-template\"\n}\n\
        variable \"description\" {\n  default = \"Text\"\n}\n";

    pub const FILES: &[(&str, &str)] = &[
        (
            "r/source.yml",
            "name: My source\nauthors: [me]\nlicense: MIT\n",
        ),
        (
            "r/blueprints/lab/blueprint.yml",
            "id: lab\nname: Lab\nversion: 1.0.0\nconfig: conf/lab.yml\ntags: [x]\n",
        ),
        (
            "r/blueprints/lab/conf/lab.yml",
            "lanista:\n- vm_name: '{{ range_id }}-a'\n  template: mine-template\n  roles: [web, lanista.own, else.where, n.c.role]\n",
        ),
        (
            "r/blueprints/lab/requirements.yml",
            "roles:\n- name: else.where\n  version: 1.0.0\n",
        ),
        (
            "r/blueprints/a/b/blueprint.yml",
            "id: a/b\nname: AB\nversion: 0.1.0\nconfig: c.yml\n",
        ),
        ("r/blueprints/a/b/c.yml", "lanista: []\n"),
        ("r/templates/mine/mine.pkr.hcl", PACKER),
        ("r/ansible/roles/web/tasks/main.yml", "[]\n"),
        (
            "r/ansible/roles/own/meta/main.yml",
            "galaxy_info: {namespace: lanista, role_name: own, description: My role}\n",
        ),
        ("r/ansible/roles/unused/tasks/main.yml", "[]\n"),
        (
            "r/ansible/collections/c/galaxy.yml",
            "namespace: n\nname: c\nversion: 2.0.0\n",
        ),
    ];

    #[test]
    fn a_source_from_an_archive() {
        let t = testing::app("");
        t.program(
            "ansible-galaxy",
            "echo '- else.where (1.0.0) was installed successfully'",
        );
        let (_, key) = t.user("JD", 2, false);
        let (_, other) = t.user("XX", 3, false);
        let (_, admin) = t.user("AD", 4, true);
        let archive = pack(FILES);
        let create = |key: &str, fields: &[(&str, &str)], archive: &[u8]| {
            let file = Some(("archive", "My Labs.tar.gz", archive));
            send_form(&t, "POST", "/sources", key, fields, file)
        };
        let bad = create(&key, &[("type", "upload")], b"nothing");
        assert_eq!(bad.0, 400, "{}", bad.1);
        assert_eq!(Source::all(&t.db).unwrap().len(), 0);
        let global = create(&key, &[("type", "upload"), ("global", "true")], &archive);
        assert_eq!(global.0, 403);
        let (status, answer) = create(&key, &[("type", "upload")], &archive);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["sourceID"], "JD-my-labs");
        let catalog = &answer["catalog"];
        assert_eq!(catalog["sourceName"], "My source");
        assert_eq!(
            catalog["blueprints"]["items"][1],
            json!({
                "id": "lab", "name": "Lab", "version": "1.0.0", "state": "not_installed",
                "requiredTemplates": ["mine-template"], "requiredLocalRoles": ["lanista.own", "web"],
                "requiredRoles": ["else.where"]
            })
        );
        assert_eq!(
            catalog["templates"],
            json!([{"name": "mine-template", "description": "Text", "global": false, "state": "not_installed"}])
        );
        assert_eq!(
            catalog["blueprints"]["undeclaredDependencies"],
            json!([{"blueprintID": "lab", "role": "n.c.role", "kind": "missing_collection", "parentCollection": "n.c"}])
        );
        let path = "/sources/JD-my-labs";
        // Only for the owner and admins
        for path in [path.to_owned(), format!("{path}/catalog")] {
            assert_eq!(t.call("GET", &path, &other, json!(null)).0, 404);
            assert_eq!(t.call("GET", &path, &admin, json!(null)).0, 200);
        }
        assert_eq!(t.call("GET", "/sources", &other, json!(null)).1, json!([]));
        assert_eq!(
            create(
                &other,
                &[("type", "upload"), ("id", "JD-my-labs")],
                &archive
            )
            .0,
            409
        );

        let install = |body: Value| t.call("POST", &format!("{path}/install"), &key, body);
        let (status, answer) = install(json!({"selection": {"templates": ["no"]}}));
        assert_eq!(status, 400);
        assert_eq!(
            answer["error"],
            "requested items are not available in this source: template \"no\""
        );
        let (status, answer) = install(json!({"selection": {"blueprints": ["lab"]}}));
        assert_eq!(status, 200, "{answer}");
        assert_eq!(
            answer["localAnsibleResults"]["roleResults"],
            json!([{"name": "lanista.own", "ok": true}, {"name": "web", "ok": true}])
        );
        assert_eq!(answer["blueprintResults"]["ansibleResults"][0]["ok"], true);
        assert_eq!(answer["templateResults"][0]["ok"], true, "{answer}");
        let own = t.path("users/jd");
        assert!(own.join("packer/mine-template/mine.pkr.hcl").exists());
        assert!(own.join(".ansible/roles/web/meta/main.yml").exists());
        assert!(!own.join(".ansible/roles/unused").exists());
        let (_, answer) = t.call("GET", &format!("{path}/roles"), &key, json!(null));
        assert_eq!(answer.as_array().unwrap().len(), 3);
        assert_eq!(
            answer[0],
            json!({"name": "else.where", "version": "1.0.0", "scope": "galaxy"})
        );
        let (_, answer) = t.call("GET", &format!("{path}/blueprints"), &key, json!(null));
        assert_eq!(answer[0]["id"], "JD-my-labs/lab");

        // A new archive without the role; what was installed from it is installed again
        let (status, answer) =
            install(json!({"selection": {"localCollections": ["n.c"]}, "noDeps": true}));
        assert_eq!(status, 200, "{answer}");
        let files: Vec<_> = FILES
            .iter()
            .filter(|(name, _)| !name.contains("/web/"))
            .map(|(name, text)| (*name, text.replace("version: 1.0.0", "version: 1.1.0")))
            .collect();
        let files: Vec<_> = files.iter().map(|(n, t)| (*n, &**t)).collect();
        let (status, answer) = send_form(
            &t,
            "PATCH",
            path,
            &key,
            &[("force", "true")],
            Some(("archive", "x.tgz", &pack(&files))),
        );
        assert_eq!(status, 200, "{answer}");
        assert_eq!(
            answer["localAnsibleResults"]["collectionResults"][0]["name"],
            "n.c"
        );
        assert_eq!(
            answer["localAnsibleResults"]["roleResults"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let blueprints = Blueprint::all(&t.db).unwrap();
        assert_eq!((blueprints.len(), blueprints[0].version()), (1, "1.1.0"));
        let (_, answer) = t.call("GET", &format!("{path}/catalog"), &key, json!(null));
        assert_eq!(answer["localCollections"][0]["state"], "installed");
        assert_eq!(answer["templates"][0]["state"], "installed");
        // Only addresses of git sources can change
        assert_eq!(t.call("PATCH", path, &key, json!({"ref": "x"})).0, 400);
        assert_eq!(t.call("DELETE", path, &other, json!(null)).0, 404);
        assert_eq!(t.call("DELETE", path, &key, json!(null)).0, 200);
        assert_eq!(Blueprint::all(&t.db).unwrap().len(), 0);
        assert_eq!(fs::read_dir(t.path("sources")).unwrap().count(), 0);
    }

    #[test]
    fn git_sources() {
        let t = testing::app("");
        let (_, key) = t.user("JD", 2, false);
        t.program("git", "echo \"$@\" >&2; exit 128");
        let create = |body: Value| t.call("POST", "/sources", &key, body);
        for (url, name) in [
            ("/srv/x", ""),
            ("file:///srv/x", ""),
            ("--upload-pack=id", ""),
            ("https://git.test/a/b", "--upload-pack=id"),
        ] {
            let (status, answer) = create(json!({"type": "git", "url": url, "ref": name}));
            assert_eq!(status, 400);
            assert!(
                answer["error"].as_str().unwrap().contains("is not"),
                "{answer}"
            );
        }
        let (status, answer) = create(json!({"type": "git", "url": "https://git.test/a/b.git"}));
        assert_eq!(status, 400);
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.starts_with("git clone failed: clone --depth 1"),
            "{error}"
        );
        assert_eq!(create(json!({"type": "x"})).0, 400);
        assert_eq!(
            create(json!({"type": "git", "id": "a"})).1["error"],
            "url is required for git sources"
        );
        assert_eq!(
            create(json!({"type": "git", "id": "../a", "url": "https://a/b"})).0,
            400
        );
        assert_eq!(Source::all(&t.db).unwrap().len(), 0);
    }

    #[test]
    fn ids() {
        for (is_git, name, id) in [
            (
                true,
                "https://github.com/My-Org/Some.Repo.git",
                "my-org-some-repo",
            ),
            (true, "git@github.com:org/repo.git", "org-repo"),
            (true, "https://github.com/org/repo/", "org-repo"),
            (true, community::SOURCE_URL, "community"),
            (true, "https://host", ""),
            (false, "Labs (1).tar.gz", "labs-1"),
            (false, "123.zip", ""),
        ] {
            assert_eq!(derive_id(is_git, name).unwrap_or_default(), id, "{name}");
        }
    }

    #[test]
    fn links_and_paths_stay_inside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let lab = root.join("blueprints/lab");
        fs::create_dir_all(&lab).unwrap();
        fs::write(dir.path().join("secret.yml"), "lanista: []\n").unwrap();
        let manifest = |config: &str| {
            let text = format!("id: lab\nname: L\nversion: 1.0.0\nconfig: {config}\n");
            fs::write(lab.join("blueprint.yml"), text).unwrap();
        };
        manifest("c.yml");
        let error = |root: &Path| format!("{:#}", walker::walk_source(root).unwrap_err());
        assert_eq!(error(&root), "blueprints/lab: config file c.yml missing");
        std::os::unix::fs::symlink("../../../secret.yml", lab.join("c.yml")).unwrap();
        assert!(error(&root).contains("leads out of the source"));
        manifest("../../../secret.yml");
        assert!(error(&root).contains("must resolve inside"));
        fs::remove_file(lab.join("c.yml")).unwrap();
        fs::write(lab.join("c.yml"), "lanista: []\n").unwrap();
        manifest("c.yml");
        assert_eq!(walker::walk_source(&root).unwrap().blueprints.len(), 1);
        fs::rename(&lab, root.join("blueprints/other")).unwrap();
        assert!(error(&root).ends_with("does not match directory path"));
    }

    /// The source in this repository brings everything that its blueprints use.
    #[test]
    fn our_own_source() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../source");
        let walked = walker::walk_source(&root).unwrap();
        assert!(!walked.blueprints.is_empty() && !walked.roles.is_empty());
        assert_eq!(catalog::undeclared(&walked), []);
        assert!(!walked.manifest.unwrap().name.is_empty());
    }

    #[test]
    fn the_community_source_is_added_once() {
        let t = testing::app("register_default_source: true\n");
        sync::seed_community_source(&t);
        assert_eq!(Source::all(&t.db).unwrap().len(), 0);
        t.user("ROOT", 1, true);
        sync::seed_community_source(&t);
        sync::seed_community_source(&t);
        let sources = Source::all(&t.db).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].name(), community::SOURCE_NAME);
    }
}
