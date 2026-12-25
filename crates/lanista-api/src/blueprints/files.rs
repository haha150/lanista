//! The directories of blueprints. One of a source is in the files of the source; every other one is in `blueprints/`
//! and has the ID of its record as its name. It always has a `range-config.yml`, and a `requirements.yml` when needed.

use super::root_dir;
use crate::app::App;
use crate::community;
use crate::files::is_file;
use crate::models::{Blueprint, User};
use crate::range_config;
use crate::roles::{copy_dir, is_plain_name};
use crate::sources::install::swap_in;
use crate::sources::roles::galaxy_installed_version;
use crate::sources::schema::{
    BlueprintManifest, RequiredCollection, RequiredRole, Requirements, infer_from_range_config,
};
use crate::sources::storage::{checkout_dir, inside};
use crate::sources::{global_roles_path, user_roles_path};
use anyhow::{Context, bail, ensure};
use flate2::write::GzEncoder;
use lanista_core::crypto;
use parking_lot::Mutex;
use regex::{Captures, Regex};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tempfile::{NamedTempFile, TempDir};
use walkdir::WalkDir;

pub const CONFIG: &str = "range-config.yml";
const REQUIREMENTS: &str = "requirements.yml";
const MANIFEST: &str = "blueprint.yml";

/// Only one at a time may replace the files of a blueprint.
#[derive(Default)]
struct Replacing(Mutex<()>);

/// The directory of a blueprint. `None` when there is none, also when the record has a path that is not in the place
/// for blueprints.
pub fn directory(app: &App, blueprint: &Blueprint) -> Option<PathBuf> {
    if !blueprint.source().is_empty() {
        let path = match blueprint.blueprint_path() {
            "" => blueprint.config_path(),
            path => path,
        };
        let checkout = checkout_dir(app, blueprint.source());
        return inside(&checkout, Path::new(path).parent()?);
    }
    let root = root_dir(app);
    let relative = Path::new(blueprint.blueprint_dir_path()).strip_prefix(&root);
    inside(&root, relative.ok()?)
}

/// The range config of a blueprint.
pub fn config(app: &App, blueprint: &Blueprint) -> anyhow::Result<Vec<u8>> {
    let path = if blueprint.source().is_empty() {
        let directory = directory(app, blueprint).context("blueprint dir is missing")?;
        inside(&directory, Path::new(CONFIG))
    } else {
        let checkout = checkout_dir(app, blueprint.source());
        inside(&checkout, Path::new(blueprint.config_path()))
    };
    let path = path.context("the config of the blueprint is missing")?;
    Ok(community::read_range_config(&path)?)
}

/// The `requirements.yml` of a blueprint; empty when it has none.
pub fn requirements(app: &App, blueprint: &Blueprint) -> Vec<u8> {
    if !blueprint.source().is_empty() {
        return blueprint.requirements_yaml().as_bytes().to_vec();
    }
    let path = directory(app, blueprint).and_then(|d| inside(&d, Path::new(REQUIREMENTS)));
    path.and_then(|p| fs::read(p).ok()).unwrap_or_default()
}

/// A directory with the files of a blueprint in `new`. It is deleted when nobody moves them.
fn staging(app: &App) -> anyhow::Result<(TempDir, PathBuf)> {
    let root = root_dir(app);
    fs::create_dir_all(&root).context("create blueprint dir root")?;
    let temp = tempfile::Builder::new().prefix(".new-").tempdir_in(root)?;
    let new = temp.path().join("new");
    Ok((temp, new))
}

/// Makes the files of a blueprint from a range config. `owner` has the roles that say which versions are needed.
pub fn build(app: &App, config: &[u8], owner: &User) -> anyhow::Result<TempDir> {
    let (temp, new) = staging(app)?;
    fs::create_dir(&new)?;
    let config = community::convert_range_config(config.to_vec());
    fs::write(new.join(CONFIG), &config)?;
    let (_, roles) = infer_from_range_config(&config)?;
    let places = [
        user_roles_path(app, owner.proxmox_username()),
        global_roles_path(app),
    ];
    let mut requirements = Requirements::default();
    let mut custom = Vec::new();
    for role in roles {
        ensure!(is_plain_name(&role), "{role:?} is not the name of a role");
        // Three parts: a role in a collection
        if let [namespace, name, _, ..] = role.split('.').collect::<Vec<_>>()[..] {
            let name = format!("{namespace}.{name}");
            if !requirements.collections.iter().any(|c| c.name == name) {
                requirements.collections.push(RequiredCollection {
                    name,
                    ..Default::default()
                });
            }
            continue;
        }
        let place = places
            .iter()
            .find(|p| !p.as_os_str().is_empty() && p.join(&role).exists());
        let version = place.map_or_else(String::new, |p| galaxy_installed_version(p, &role));
        if place.is_some() && version.is_empty() {
            custom.push(role);
            continue;
        }
        requirements.roles.push(RequiredRole {
            name: role,
            version,
            ..Default::default()
        });
    }
    if !custom.is_empty() {
        bail!(
            "range-config references custom local roles [{}] which are not galaxy-installable; package them as a \
             source (a roles+blueprints source can distribute both together)",
            custom.join(" ")
        );
    }
    if requirements != Requirements::default() {
        fs::write(new.join(REQUIREMENTS), requirements.to_yaml())?;
    }
    Ok(temp)
}

/// Copies the files of a blueprint, with its config under the usual name.
pub fn copy(app: &App, from: &Path, config: &[u8]) -> anyhow::Result<TempDir> {
    let (temp, new) = staging(app)?;
    copy_dir(from, &new)?;
    fs::write(new.join(CONFIG), config)?;
    Ok(temp)
}

/// Moves the files of a new blueprint to their place and saves the record.
pub fn store(app: &App, files: &TempDir, blueprint: &mut Blueprint) -> anyhow::Result<()> {
    let id = crypto::random_from(15, "abcdefghijklmnopqrstuvwxyz0123456789");
    let to = root_dir(app).join(&id);
    blueprint
        .set("id", id)
        .set("blueprintDirPath", to.to_string_lossy().into_owned());
    fs::set_permissions(files.path().join("new"), Permissions::from_mode(0o755))?;
    swap_in(files.path(), &to)?;
    app.db
        .save(blueprint)
        .inspect_err(|_| drop(fs::remove_dir_all(&to)))?;
    Ok(())
}

/// Puts new files in the place of those of a blueprint.
pub fn replace(app: &App, files: &TempDir, blueprint: &mut Blueprint) -> anyhow::Result<()> {
    let state = app.state::<Replacing>();
    let _lock = state.0.lock();
    let to = root_dir(app).join(blueprint.id());
    swap_in(files.path(), &to)?;
    blueprint.set("blueprintDirPath", to.to_string_lossy().into_owned());
    Ok(app.db.save(blueprint)?)
}

pub fn export_name(blueprint_id: &str) -> String {
    blueprint_id.replace('/', "_").replace("..", "_")
}

/// Packs a blueprint so that another server can import it. The manifest is made from the record.
pub fn export(
    app: &App,
    blueprint: &Blueprint,
    directory: &Path,
    config: &[u8],
) -> anyhow::Result<NamedTempFile> {
    let mut manifest = BlueprintManifest {
        id: blueprint.blueprint_id().into(),
        name: blueprint.name().into(),
        description: blueprint.description().into(),
        version: blueprint.version().into(),
        tags: blueprint.get_json("tags").unwrap_or_default(),
        min_lanista_version: blueprint.min_lanista_version().into(),
        config: CONFIG.into(),
        ..Default::default()
    };
    let picture = app.db.file_path(blueprint, "thumbnail");
    let picture = picture.and_then(|p| Some((fs::read(&p).ok()?, p)));
    if let Some((_, path)) = &picture {
        let ending = path.extension().unwrap_or_default().to_string_lossy();
        manifest.thumbnail_path = format!("thumbnail.{ending}");
    }
    let prefix = PathBuf::from(export_name(blueprint.blueprint_id()));
    let file = NamedTempFile::new()?;
    let mut tar = tar::Builder::new(GzEncoder::new(file.as_file(), Default::default()));
    let now = chrono::Utc::now().timestamp().unsigned_abs();
    let mut add = |name: &Path, size: u64, mode: u32, content: &mut dyn Read| {
        let mut header = tar::Header::new_gnu();
        header.set_size(size);
        header.set_mode(mode);
        header.set_mtime(now);
        tar.append_data(&mut header, prefix.join(name), content)
    };
    let yaml = manifest.to_yaml();
    let mut own = vec![
        (MANIFEST.to_owned(), yaml.as_bytes()),
        (CONFIG.to_owned(), config),
    ];
    if let Some((content, _)) = &picture {
        own.push((manifest.thumbnail_path.clone(), content));
    }
    for (name, mut content) in own.iter().map(|(n, c)| (n, *c)) {
        add(Path::new(name), content.len() as u64, 0o644, &mut content)?;
    }
    let entries = WalkDir::new(directory).sort_by_file_name().into_iter();
    for entry in entries.filter_entry(|e| e.file_name() != ".git") {
        let entry = entry?;
        let name = entry.path().strip_prefix(directory)?;
        // Links are left out: an import refuses them
        if !entry.file_type().is_file() || own.iter().any(|(n, _)| Path::new(n) == name) {
            continue;
        }
        let mut file = fs::File::open(entry.path())?;
        let info = file.metadata()?;
        let mode = info.permissions().mode() & 0o755;
        add(name, info.len(), mode, &mut (&mut file).take(info.len()))?;
    }
    tar.into_inner()?.finish()?.flush()?;
    Ok(file)
}

/// The directory with the `blueprint.yml` in an unpacked archive: often there is one directory around everything.
pub fn unpacked_root(directory: &Path) -> PathBuf {
    let entries: Vec<_> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    match &entries[..] {
        [one] if is_file(&one.path().join(MANIFEST)) => one.path(),
        _ => directory.to_owned(),
    }
}

/// Puts `{{ range_id }}` in the place of a range ID in names of VMs, so that the config fits every range. Text and
/// comments stay as they are.
pub fn with_range_id_placeholder(config: &[u8], range_id: &str) -> Vec<u8> {
    let (Ok(text), Ok(parsed)) = (std::str::from_utf8(config), range_config::parse(config)) else {
        return config.to_vec();
    };
    if range_id.is_empty() {
        return config.to_vec();
    }
    let prefix = format!("{range_id}-");
    let mut text = text.to_owned();
    let mut done = HashSet::new();
    let vms = parsed["lanista"].as_array().into_iter().flatten();
    for vm in vms.chain([&parsed["router"]]) {
        for name in ["vm_name", "hostname"] {
            let name = vm[name].as_str().unwrap_or("");
            let Some(rest) = name.strip_prefix(&prefix) else {
                continue;
            };
            if !done.insert(name) {
                continue;
            }
            let new = format!("{{{{ range_id }}}}-{rest}");
            let quoted = regex::escape(name);
            // As a value of its own it needs quotes, because it begins with a brace
            let bare = format!(r"(?m)([:\-,\[][ \t]+|\[){quoted}([ \t]*(?:[,\]}}#\r]|$))");
            let inside = format!(r"(^|[^A-Za-z0-9_.-]){quoted}($|[^A-Za-z0-9_-])");
            for (pattern, new) in [(bare, format!("\"{new}\"")), (inside, new)] {
                let Ok(pattern) = Regex::new(&pattern) else {
                    return config.to_vec();
                };
                let put = |c: &Captures<'_>| format!("{}{new}{}", &c[1], &c[2]);
                text = pattern.replace_all(&text, put).into_owned();
            }
        }
    }
    match range_config::parse(text.as_bytes()) {
        Ok(Value::Null) | Err(_) => config.to_vec(),
        Ok(_) => text.into_bytes(),
    }
}
