//! Gets the newest version of sources, and installs what somebody chose.

use super::catalog;
use super::install::{self, ArtifactResult, Options};
use super::roles::{Vendored, install_requirements};
use super::schema::SourceManifest;
use super::storage::{checkout_dir, clone_or_update, replace_with_archive};
use super::walker::{WalkedBlueprint, WalkedSource, base_name, walk_source};
use crate::ansible_inventory::local_role_name;
use crate::app::App;
use crate::community;
use crate::dto::{
    BlueprintCreatedResponseAnsibleResult as AnsibleResult, InstallSelectionDTO,
    UndeclaredDependencyDTO,
};
use crate::models::{Blueprint, Source, SourceArtifact, Table, User};
use anyhow::{Context, bail, ensure};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

const WORKERS_AT_START: usize = 4;
const MAX_ERROR: usize = 4000;

/// An archive that somebody sent: the file, and the name the sender gave it.
pub type Archive<'a> = (&'a Path, &'a str);

/// What to install of a source.
pub enum Choice {
    All,
    These(InstallSelectionDTO),
    /// What was installed from it before.
    Installed,
}

/// Somebody chose what the source does not have.
#[derive(Debug)]
pub struct NotAvailable(String);

impl fmt::Display for NotAvailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "requested items are not available in this source: {}",
            self.0
        )
    }
}

impl std::error::Error for NotAvailable {}

/// What happened, for the answer.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub template_results: Vec<ArtifactResult>,
    pub local_ansible_results: LocalAnsibleResults,
    pub blueprint_results: BlueprintResults,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalAnsibleResults {
    pub role_results: Vec<ArtifactResult>,
    pub collection_results: Vec<ArtifactResult>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintResults {
    pub ansible_results: Vec<AnsibleResult>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub undeclared_dependencies: Vec<UndeclaredDependencyDTO>,
}

/// Only one at a time may change the files of a source.
#[derive(Default)]
struct Locks(Mutex<HashMap<String, Arc<Mutex<()>>>>);

pub fn locked<T>(app: &App, source: &Source, work: impl FnOnce() -> T) -> T {
    let lock = app
        .state::<Locks>()
        .0
        .lock()
        .entry(source.id().to_owned())
        .or_default()
        .clone();
    let _guard = lock.lock();
    work()
}

/// Cuts a text for a field that people read.
fn shorten(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let end = text.floor_char_boundary(max - 3);
    format!("{}...", &text[..end])
}

/// Gets the files of a source and looks what is in them. The record says how it went. Use `locked`.
pub fn fetch(
    app: &App,
    source: &mut Source,
    archive: Option<Archive>,
) -> anyhow::Result<WalkedSource> {
    let result = try_fetch(app, source, archive);
    if let Err(e) = &result {
        source
            .set("lastSyncStatus", "error")
            .set("lastSyncError", shorten(format!("{e:#}"), MAX_ERROR / 2));
        if let Err(e) = app.db.save(source) {
            tracing::error!("cannot save the state of a source: {e}");
        }
    }
    result
}

fn try_fetch(
    app: &App,
    source: &mut Source,
    archive: Option<Archive>,
) -> anyhow::Result<WalkedSource> {
    let directory = checkout_dir(app, source.id());
    let landed = match (source.r#type(), archive) {
        ("git", _) => {
            let settings = crate::git::settings_for(app, source.owner(), source.url());
            clone_or_update(app, &directory, source.url(), source.r#ref(), &settings)?;
            true
        }
        ("upload", Some((file, name))) => {
            replace_with_archive(&directory, file, name)?;
            true
        }
        ("upload", None) => {
            ensure!(
                directory.exists(),
                "upload source has no on-disk content; re-upload via PATCH /sources/{}",
                source.source_id()
            );
            false
        }
        (other, _) => bail!("unknown source type: {other:?}"),
    };
    if landed {
        source.set_time("lastSyncedAt", chrono::Utc::now());
        app.db.save(source)?;
    }
    let walked = walk_source(&directory)?;
    ensure!(
        !walked.blueprints.is_empty() || !walked.templates.is_empty() || !walked.roles.is_empty(),
        "source has no blueprints, templates, or roles to register"
    );
    Ok(walked)
}

/// Gets the newest files, but installs nothing.
pub fn refresh(app: &App, source: &mut Source) -> anyhow::Result<WalkedSource> {
    let id = source.clone();
    locked(app, &id, || {
        let walked = fetch(app, source, None)?;
        apply_manifest(source, walked.manifest.as_ref());
        source.set("lastSyncStatus", "ok").set("lastSyncError", "");
        app.db.save(source)?;
        Ok(walked)
    })
}

/// Gets the newest files and installs from them.
pub fn install(
    app: &App,
    source: &mut Source,
    archive: Option<Archive>,
    choice: Choice,
    options: &Options,
) -> anyhow::Result<SyncResult> {
    let id = source.clone();
    locked(app, &id, || {
        install_locked(app, source, archive, choice, options)
    })
}

fn install_locked(
    app: &App,
    source: &mut Source,
    archive: Option<Archive>,
    choice: Choice,
    options: &Options,
) -> anyhow::Result<SyncResult> {
    let walked = fetch(app, source, archive)?;
    let mut chosen = match choice {
        Choice::All => everything(&walked),
        Choice::These(chosen) => {
            check_available(&chosen, &everything(&walked))?;
            chosen
        }
        Choice::Installed => installed_before(app, source, &walked)?,
    };
    add_dependencies(&mut chosen, &walked);
    apply_manifest(source, walked.manifest.as_ref());
    app.db.save(source)?;
    if let Err(e) = save_blueprints(app, source, &walked, &chosen.blueprints) {
        let error = shorten(format!("{e:#}"), MAX_ERROR / 2);
        source
            .set("lastSyncStatus", "error")
            .set("lastSyncError", error);
        app.db.save(source)?;
        return Err(e);
    }
    let id = source.id().to_owned();
    let result = SyncResult {
        template_results: install::install_templates(app, &id, &walked, &chosen, options),
        local_ansible_results: LocalAnsibleResults {
            role_results: install::install_roles(app, &id, &walked, &chosen, options),
            collection_results: install::install_collections(app, &id, &walked, &chosen, options),
        },
        blueprint_results: BlueprintResults {
            ansible_results: if options.no_deps {
                Vec::new()
            } else {
                let vendored = Vendored::of(&walked);
                let blueprints = walked.blueprints.iter();
                blueprints
                    .filter(|b| chosen.blueprints.contains(&b.manifest.id))
                    .flat_map(|b| {
                        install_requirements(app, &b.requirements_yaml, &vendored, &id, options)
                    })
                    .collect()
            },
            undeclared_dependencies: catalog::undeclared(&walked),
        },
    };
    let failures = failures(&result);
    let status = if failures.is_empty() { "ok" } else { "partial" };
    source
        .set("lastSyncStatus", status)
        .set("lastSyncError", shorten(failures.join("; "), MAX_ERROR));
    app.db.save(source)?;
    Ok(result)
}

fn failures(result: &SyncResult) -> Vec<String> {
    let local = &result.local_ansible_results;
    let artifacts = |kind: &'static str, results: &[ArtifactResult]| -> Vec<String> {
        let failed = results.iter().filter(|r| !r.ok);
        failed
            .map(|r| format!("{kind} {}: {}", r.name, r.message))
            .collect()
    };
    [
        artifacts("template", &result.template_results),
        artifacts("local_role", &local.role_results),
        ansible_failures(&result.blueprint_results.ansible_results),
        artifacts("local_collection", &local.collection_results),
    ]
    .concat()
}

pub fn ansible_failures(results: &[AnsibleResult]) -> Vec<String> {
    let failed = results.iter().filter(|r| !r.ok);
    failed
        .map(|r| format!("{} {}: {}", r.r#type, r.name, r.error))
        .collect()
}

fn everything(walked: &WalkedSource) -> InstallSelectionDTO {
    let blueprints = walked.blueprints.iter();
    InstallSelectionDTO {
        blueprints: blueprints.map(|b| b.manifest.id.clone()).collect(),
        templates: walked
            .templates
            .iter()
            .map(|d| install::template_name(d))
            .collect(),
        local_roles: walked.roles.iter().map(|d| local_role_name(d)).collect(),
        local_collections: walked.valid_collections().map(|(_, c)| c.fqcn()).collect(),
    }
}

fn check_available(
    chosen: &InstallSelectionDTO,
    available: &InstallSelectionDTO,
) -> Result<(), NotAvailable> {
    let missing: Vec<String> = [
        ("template", &chosen.templates, &available.templates),
        ("blueprint", &chosen.blueprints, &available.blueprints),
        ("role", &chosen.local_roles, &available.local_roles),
        (
            "collection",
            &chosen.local_collections,
            &available.local_collections,
        ),
    ]
    .into_iter()
    .flat_map(|(kind, chosen, available)| {
        let missing = chosen.iter().filter(|n| !available.contains(n));
        missing.map(move |n| format!("{kind} {n:?}"))
    })
    .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(NotAvailable(missing.join(", ")))
    }
}

/// Adds the templates, roles and collections of the source that the chosen blueprints need.
fn add_dependencies(chosen: &mut InstallSelectionDTO, walked: &WalkedSource) {
    let all = everything(walked);
    let role_names = walked.role_names();
    let add = |list: &mut Vec<String>, name: &str| {
        if !list.iter().any(|n| n == name) {
            list.push(name.to_owned());
        }
    };
    for blueprint in &walked.blueprints {
        if !chosen.blueprints.contains(&blueprint.manifest.id) {
            continue;
        }
        let used = catalog::references(blueprint, &role_names);
        for name in used.templates.iter().filter(|n| all.templates.contains(n)) {
            add(&mut chosen.templates, name);
        }
        let required = blueprint.requirements.role_names();
        let required = required.iter().filter_map(|n| role_names.get(n));
        for name in used.local_roles.iter().chain(required) {
            add(&mut chosen.local_roles, name);
        }
        let required = blueprint.requirements.collection_names();
        for name in required
            .iter()
            .filter(|n| all.local_collections.contains(n))
        {
            add(&mut chosen.local_collections, name);
        }
    }
}

/// What was installed from a source, as far as it still has it.
fn installed_before(
    app: &App,
    source: &Source,
    walked: &WalkedSource,
) -> anyhow::Result<InstallSelectionDTO> {
    let blueprints = Blueprint::select(&app.db, "source = ?", &[&source.id()])?;
    let artifacts = SourceArtifact::select(&app.db, "source = ?", &[&source.id()])?;
    let mut all = everything(walked);
    let was = |kind: &str, name: &str| {
        artifacts
            .iter()
            .any(|a| a.kind() == kind && a.name() == name)
    };
    all.blueprints
        .retain(|id| blueprints.iter().any(|b| b.source_blueprint_id() == id));
    all.templates.retain(|n| was("template", n));
    all.local_roles.retain(|n| was("local_role", n));
    all.local_collections.retain(|n| was("local_collection", n));
    Ok(all)
}

pub fn apply_manifest(source: &mut Source, manifest: Option<&SourceManifest>) {
    let Some(manifest) = manifest else { return };
    for (field, value) in [
        ("name", &manifest.name),
        ("description", &manifest.description),
        ("homepage", &manifest.homepage),
        ("license", &manifest.license),
    ] {
        if !value.is_empty() {
            source.set(field, value.as_str());
        }
    }
    if !manifest.authors.is_empty() {
        source.set("authors", manifest.authors.clone());
    }
    // Its own name is that of the other project
    if community::is_community_source(source.url()) {
        source
            .set("name", community::SOURCE_NAME)
            .set("description", community::SOURCE_DESCRIPTION);
    }
}

/// Makes or updates the records of the chosen blueprints, and deletes those that the source does not have any more.
fn save_blueprints(
    app: &App,
    source: &Source,
    walked: &WalkedSource,
    chosen: &[String],
) -> anyhow::Result<()> {
    let mut old = Blueprint::select(&app.db, "source = ?", &[&source.id()])?;
    let has = |id: &str| walked.blueprints.iter().any(|b| b.manifest.id == id);
    for blueprint in &walked.blueprints {
        let id = &blueprint.manifest.id;
        if !chosen.contains(id) {
            continue;
        }
        let position = old.iter().position(|b| b.source_blueprint_id() == id);
        let mut record = position.map_or_else(Blueprint::create, |i| old.swap_remove(i));
        if record.is_new() {
            let public_id = format!("{}/{id}", source.source_id());
            ensure!(
                Blueprint::find(&app.db, "blueprintID", &public_id)?.is_none(),
                "blueprint id {public_id:?} is already in use; rename the conflicting blueprint or pick a different source id"
            );
            record
                .set("source", source.id())
                .set("sourceBlueprintID", id.as_str())
                .set("blueprintID", public_id)
                .set("owner", source.owner());
        }
        describe(&mut record, blueprint);
        let root = checkout_dir(app, source.id());
        let relative = |path: &Path| -> anyhow::Result<String> {
            Ok(path.strip_prefix(&root)?.to_string_lossy().into_owned())
        };
        record
            .set(
                "blueprint_path",
                relative(&blueprint.directory.join("blueprint.yml"))?,
            )
            .set("config_path", relative(&blueprint.config_path)?)
            .set(
                "requirements_yaml",
                String::from_utf8_lossy(&blueprint.requirements_yaml).into_owned(),
            );
        app.db
            .save(&mut record)
            .with_context(|| format!("save blueprint {}/{id}", source.source_id()))?;
    }
    for record in old.iter().filter(|b| !has(b.source_blueprint_id())) {
        app.db.delete(record)?;
    }
    Ok(())
}

/// Sets the fields of a record that its manifest knows.
pub fn describe(record: &mut Blueprint, blueprint: &WalkedBlueprint) {
    let manifest = &blueprint.manifest;
    record
        .set("name", manifest.name.as_str())
        .set("description", manifest.description.as_str())
        .set("version", manifest.version.as_str())
        .set("tags", tags(&manifest.tags))
        .set("min_lanista_version", manifest.min_lanista_version.as_str());
    if let Some(path) = &blueprint.thumbnail
        && let Ok(content) = std::fs::read(path)
    {
        record.set_file("thumbnail", &base_name(path), content);
    }
}

/// No tags are `null`, as in Go.
pub fn tags(tags: &[String]) -> Value {
    if tags.is_empty() {
        Value::Null
    } else {
        tags.into()
    }
}

/// Adds the community source, when the configuration says so.
pub fn seed_community_source(app: &App) {
    if !app.config().register_default_source {
        return;
    }
    let seed = || -> anyhow::Result<()> {
        let Some(root) = User::find(&app.db, "userID", "ROOT")? else {
            return Ok(());
        };
        let condition = "owner = ? AND sourceID = ?";
        if !Source::select(&app.db, condition, &[&root.id(), &community::SOURCE_ID])?.is_empty() {
            return Ok(());
        }
        let mut source = Source::create();
        source
            .set("sourceID", community::SOURCE_ID)
            .set("name", community::SOURCE_NAME)
            .set("type", "git")
            .set("owner", root.id())
            .set("url", community::SOURCE_URL);
        app.db.save(&mut source)?;
        tracing::info!("registered the source {}", community::SOURCE_ID);
        Ok(())
    };
    if let Err(e) = seed() {
        tracing::warn!("cannot register the source {}: {e:#}", community::SOURCE_ID);
    }
}

/// In the background.
pub fn sync_all_at_start(app: &Arc<App>) {
    if !app.config().sync_sources_on_startup {
        return;
    }
    let sources = match Source::all(&app.db) {
        Ok(sources) => Arc::new(Mutex::new(sources)),
        Err(e) => return tracing::error!("cannot read the sources: {e}"),
    };
    for _ in 0..WORKERS_AT_START {
        let (app, sources) = (app.clone(), sources.clone());
        std::thread::spawn(move || {
            while let Some(mut source) = { sources.lock().pop() } {
                if let Err(e) = refresh(&app, &mut source) {
                    tracing::warn!("cannot sync the source {}: {e:#}", source.source_id());
                }
            }
        });
    }
}
