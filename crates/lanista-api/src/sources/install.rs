//! Installs templates, roles and collections from the files of a source.

use super::schema::Collection;
use super::walker::{WalkedSource, base_name};
use super::{
    global_collections_path, global_roles_path, roles, user_collections_path, user_roles_path,
};
use crate::ansible_inventory::local_role_name;
use crate::app::App;
use crate::dto::InstallSelectionDTO;
use crate::files::find_files;
use crate::models::{SourceArtifact, Table, Template};
use crate::roles::{copy_dir, is_plain_name, reflect_role_version};
use crate::templates;
use anyhow::{Context, bail, ensure};
use serde::Serialize;
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const PACKER: &[&str] = &["pkr.hcl", "pkr.json"];

/// Where to install, and how.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Roles and collections for all users, instead of for one.
    pub global: bool,
    /// Also what is there already.
    pub force: bool,
    /// Not what the blueprints need from Ansible Galaxy.
    pub no_deps: bool,
    pub proxmox_username: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ArtifactResult {
    pub name: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
}

impl ArtifactResult {
    fn new(name: String, done: anyhow::Result<()>) -> Self {
        let message = done.err().map_or_else(String::new, |e| format!("{e:#}"));
        Self {
            name,
            ok: message.is_empty(),
            message,
        }
    }
}

pub fn install_templates(
    app: &App,
    source: &str,
    walked: &WalkedSource,
    chosen: &InstallSelectionDTO,
    options: &Options,
) -> Vec<ArtifactResult> {
    let install = |directory: &PathBuf| {
        let name = template_name(directory);
        let done = || {
            install_template(app, directory, &name, options)?;
            let icon = template_icon(directory);
            ensure_template_row(app, &name, directory, &icon, options.force)?;
            claim(app, source, "template", &name, "")
        };
        chosen
            .templates
            .contains(&name)
            .then(|| ArtifactResult::new(name.clone(), done()))
    };
    walked.templates.iter().filter_map(install).collect()
}

pub fn install_roles(
    app: &App,
    source: &str,
    walked: &WalkedSource,
    chosen: &InstallSelectionDTO,
    options: &Options,
) -> Vec<ArtifactResult> {
    let install = |directory: &PathBuf| {
        let name = local_role_name(directory);
        let done = || {
            install_role(app, directory, &name, options)?;
            claim(app, source, "local_role", &name, "")
        };
        chosen
            .local_roles
            .contains(&name)
            .then(|| ArtifactResult::new(name.clone(), done()))
    };
    walked.roles.iter().filter_map(install).collect()
}

pub fn install_collections(
    app: &App,
    source: &str,
    walked: &WalkedSource,
    chosen: &InstallSelectionDTO,
    options: &Options,
) -> Vec<ArtifactResult> {
    let install = |directory: &PathBuf| {
        let collection = match Collection::read(directory) {
            Ok(collection) => collection,
            Err(e) => return Some(ArtifactResult::new(base_name(directory), Err(e))),
        };
        let name = collection.fqcn();
        let done = || {
            install_collection(app, directory, &collection, options)?;
            claim(app, source, "local_collection", &name, "")
        };
        chosen
            .local_collections
            .contains(&name)
            .then(|| ArtifactResult::new(name.clone(), done()))
    };
    walked.collections.iter().filter_map(install).collect()
}

/// Copies a directory next to its place first, so that the old one stays when something is wrong with the new one.
fn replace_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    let parent = to.parent().context("no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let copy = tempfile::Builder::new()
        .prefix(".incoming-")
        .tempdir_in(parent)?;
    let new = copy.path().join("new");
    copy_dir(from, &new)
        .with_context(|| format!("copying {} to {}", from.display(), to.display()))?;
    swap_in(copy.path(), to)
}

/// Moves the directory `new` in `temp` to `to`. What was there goes into `temp`, and comes back when it does not work.
pub fn swap_in(temp: &Path, to: &Path) -> anyhow::Result<()> {
    let old = temp.join("old");
    let had_one = to.symlink_metadata().is_ok();
    if had_one {
        fs::rename(to, &old).with_context(|| format!("removing {}", to.display()))?;
    }
    let done = fs::rename(temp.join("new"), to);
    if done.is_err() && had_one {
        fs::rename(&old, to).with_context(|| format!("putting back {}", to.display()))?;
    }
    done.with_context(|| format!("creating {}", to.display()))
}

/// The name of the template in a directory: that of the VM that Packer makes, otherwise that of the directory.
pub fn template_name(directory: &Path) -> String {
    let name = find_files(directory, PACKER)
        .ok()
        .and_then(|files| templates::name_from_hcl(files.first()?).ok());
    name.filter(|n| !n.is_empty())
        .unwrap_or_else(|| base_name(directory))
}

/// The names of the templates in a directory with many.
fn template_names(directory: &Path) -> HashSet<String> {
    let files = find_files(directory, PACKER).unwrap_or_default();
    files
        .iter()
        .filter_map(|f| templates::name_from_hcl(f).ok())
        .collect()
}

pub fn user_template_names(app: &App, proxmox_username: &str) -> HashSet<String> {
    if proxmox_username.is_empty() {
        return HashSet::new();
    }
    template_names(&app.path(format!("users/{proxmox_username}/packer")))
}

fn install_template(
    app: &App,
    directory: &Path,
    name: &str,
    options: &Options,
) -> anyhow::Result<()> {
    let user = &options.proxmox_username;
    ensure!(!user.is_empty(), "no initiating user for template install");
    ensure!(is_plain_name(name), "{name:?} is not a valid name");
    let files = find_files(directory, PACKER)
        .with_context(|| format!("scanning template directory {}", directory.display()))?;
    let place = directory.display();
    match files.len() {
        0 => bail!("no *.pkr.hcl or *.pkr.json found in {place}"),
        1 => {}
        _ => bail!("more than one packer file found in {place}: {files:?}"),
    }
    ensure!(
        !template_names(&app.path("packer")).contains(name),
        "template {name:?} matches a built-in template name and cannot be installed from a source"
    );
    if !options.force && user_template_names(app, user).contains(name) {
        return Ok(());
    }
    replace_dir(
        directory,
        &app.path(format!("users/{user}/packer")).join(name),
    )
}

/// Makes the record of a template when there is none. `icon` may be empty. A record that has a picture keeps it, except
/// with `force`.
pub fn ensure_template_row(
    app: &App,
    name: &str,
    directory: &Path,
    icon: &Path,
    force: bool,
) -> anyhow::Result<()> {
    let old = Template::find(&app.db, "name", name)?;
    let is_new = old.is_none();
    let mut template = old.unwrap_or_else(Template::create);
    if is_new {
        let os = find_files(directory, PACKER)?
            .first()
            .map_or_else(String::new, |f| templates::os_from_hcl(f));
        let os = if os.is_empty() {
            templates::os_from_name(name)
        } else {
            os
        };
        template.set("name", name).set("os", os).set("shared", true);
    }
    if !icon.as_os_str().is_empty()
        && (is_new || force || template.icon().is_empty())
        && let Ok(content) = fs::read(icon)
    {
        template.set_file("icon", &base_name(icon), content);
    }
    Ok(app.db.save(&mut template)?)
}

/// Remembers that a source installed something.
pub fn claim(app: &App, source: &str, kind: &str, name: &str, version: &str) -> anyhow::Result<()> {
    let condition = "source = ? AND kind = ? AND name = ? LIMIT 1";
    let old = SourceArtifact::select(&app.db, condition, &[&source, &kind, &name])?;
    let mut artifact = old
        .into_iter()
        .next()
        .unwrap_or_else(SourceArtifact::create);
    artifact
        .set("source", source)
        .set("kind", kind)
        .set("name", name)
        .set("version", version);
    Ok(app.db.save(&mut artifact)?)
}

/// Forgets that sources installed something, because it is gone.
pub fn release_claims(app: &App, kinds: &[&str], name: &str) {
    for kind in kinds {
        let condition = "kind = ? AND name = ?";
        let claims = SourceArtifact::select(&app.db, condition, &[kind, &name]);
        for claim in claims.unwrap_or_default() {
            if let Err(e) = app.db.delete(&claim) {
                tracing::error!("cannot forget the {kind} {name} of a source: {e}");
            }
        }
    }
}

/// The picture of a template; empty when it has none.
pub fn template_icon(directory: &Path) -> PathBuf {
    let icon = templates::packer_var(directory, "icon_path");
    let icon = super::storage::clean(&icon);
    super::storage::inside(directory, Path::new(&icon)).unwrap_or_default()
}

/// Copies a role from a source. What is there already stays, except with `force`.
pub fn install_role(
    app: &App,
    directory: &Path,
    name: &str,
    options: &Options,
) -> anyhow::Result<()> {
    ensure!(is_plain_name(name), "{name:?} is not a valid name");
    let base = if options.global {
        global_roles_path(app)
    } else {
        user_roles_path(app, &options.proxmox_username)
    };
    ensure!(
        !base.as_os_str().is_empty(),
        "no initiating user for the install of role {name:?}"
    );
    let parts = [
        "tasks",
        "meta",
        "defaults",
        "handlers",
        "vars",
        "files",
        "templates",
        "library",
    ];
    ensure!(
        parts.iter().any(|p| directory.join(p).exists()),
        "directory {} does not appear to contain an ansible role (no tasks/, meta/, defaults/, etc.)",
        directory.display()
    );
    let to = base.join(name);
    let meta = to.join("meta");
    let copied = options.force || !to.exists();
    if copied {
        replace_dir(directory, &to)?;
    }
    // Without it, ansible-galaxy does not list the role
    if !["main.yml", "main.yaml"]
        .iter()
        .any(|f| meta.join(f).exists())
    {
        fs::create_dir_all(&meta)?;
        fs::write(
            meta.join("main.yml"),
            format!(
                "galaxy_info:\n  role_name: {name}\n  author: lanista-source\n  \
                 description: \"Auto-generated by Lanista source install; replace with real metadata.\"\n"
            ),
        )?;
    }
    let version_file = meta.join("version.yml");
    if copied && !version_file.exists() {
        let version = roles::local_role_version(app, directory);
        if !version.is_empty() {
            fs::write(version_file, format!("version: {version}\n"))?;
        }
    }
    if let Err(e) = reflect_role_version(&to) {
        tracing::warn!("version of the role {name}: {e:#}");
    }
    Ok(())
}

fn install_collection(
    app: &App,
    directory: &Path,
    collection: &Collection,
    options: &Options,
) -> anyhow::Result<()> {
    let base = if options.global {
        global_collections_path(app)
    } else {
        user_collections_path(app, &options.proxmox_username)
    };
    ensure!(
        !base.as_os_str().is_empty(),
        "no initiating user for collection install"
    );
    let to = base
        .join("ansible_collections")
        .join(&collection.namespace)
        .join(&collection.name);
    if options.force || !to.exists() {
        replace_dir(directory, &to)?;
    }
    // ansible-galaxy lists only collections with this file; `*` is its own word for no version
    let manifest = to.join("MANIFEST.json");
    if !manifest.exists() {
        let version = match &*collection.version {
            "" => "*",
            version => version,
        };
        let content = json!({
            "collection_info": {
                "namespace": collection.namespace,
                "name": collection.name,
                "version": version,
                "description": collection.description,
            },
            "format": 1,
        });
        fs::write(manifest, serde_json::to_string_pretty(&content)? + "\n")?;
    }
    Ok(())
}
