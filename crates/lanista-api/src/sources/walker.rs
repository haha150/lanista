//! Finds blueprints, templates, roles and collections in the files of a source.

use super::schema::{BlueprintManifest, Collection, Requirements, SourceManifest};
use super::storage::{clean, inside};
use crate::ansible_inventory::local_role_name;
use crate::evaluation::without_evaluation_templates;
use anyhow::{Context, bail};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// An ID has three parts at the most.
const MAX_DEPTH: usize = 2;

#[derive(Debug, Default)]
pub struct WalkedSource {
    /// `None` without a `source.yml`.
    pub manifest: Option<SourceManifest>,
    /// Sorted by ID.
    pub blueprints: Vec<WalkedBlueprint>,
    /// The directories in `templates/`, `ansible/roles/` and `ansible/collections/`.
    pub templates: Vec<PathBuf>,
    pub roles: Vec<PathBuf>,
    pub collections: Vec<PathBuf>,
}

#[derive(Debug, Default)]
pub struct WalkedBlueprint {
    pub directory: PathBuf,
    pub manifest: BlueprintManifest,
    pub config_path: PathBuf,
    pub config: Vec<u8>,
    pub requirements_yaml: Vec<u8>,
    /// Empty when the file is not valid: one bad file must not hide all the others.
    pub requirements: Requirements,
    pub thumbnail: Option<PathBuf>,
}

impl WalkedSource {
    /// Every name that a config may use for a role in here (its directory, or its name on Galaxy), with the one that it
    /// is installed under.
    pub fn role_names(&self) -> HashMap<String, String> {
        let mut names = HashMap::new();
        for directory in &self.roles {
            let name = local_role_name(directory);
            names.insert(base_name(directory), name.clone());
            names.insert(name.clone(), name);
        }
        names
    }

    /// The collections in here that have a valid `galaxy.yml`.
    pub fn valid_collections(&self) -> impl Iterator<Item = (&Path, Collection)> {
        let read = |d: &PathBuf| Collection::read(d).ok();
        self.collections
            .iter()
            .filter_map(move |d| Some((d.as_path(), read(d)?)))
    }
}

pub fn base_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Reads a file of a source. `None` when there is none, an error when it is a link to somewhere else.
fn read(root: &Path, path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        found => found?,
    };
    let relative = path.strip_prefix(root)?;
    let path = inside(root, relative)
        .with_context(|| format!("{} leads out of the source", relative.display()))?;
    Ok(Some(fs::read(path)?))
}

/// Missing files are fine, but not wrong ones.
pub fn walk_source(root: &Path) -> anyhow::Result<WalkedSource> {
    let manifest = read(root, &root.join("source.yml"))?
        .map(|yaml| SourceManifest::parse(&yaml).context("source.yml"))
        .transpose()?;
    let mut blueprints = Vec::new();
    walk_tree(root, &root.join("blueprints"), "", 0, &mut blueprints)?;
    blueprints.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    let templates = directories(&root.join("templates"));
    Ok(WalkedSource {
        manifest,
        blueprints,
        templates: without_evaluation_templates(templates),
        roles: directories(&root.join("ansible/roles")),
        collections: directories(&root.join("ansible/collections")),
    })
}

/// Every directory with a `blueprint.yml` is a blueprint, and its path is its ID.
fn walk_tree(
    root: &Path,
    directory: &Path,
    id: &str,
    depth: usize,
    found: &mut Vec<WalkedBlueprint>,
) -> anyhow::Result<()> {
    for directory in directories(directory) {
        let name = base_name(&directory);
        if name.starts_with('.') {
            continue;
        }
        let id = if id.is_empty() {
            name
        } else {
            format!("{id}/{name}")
        };
        if let Some(blueprint) =
            walk_one(root, &directory).with_context(|| format!("blueprints/{id}"))?
        {
            if blueprint.manifest.id != id {
                bail!(
                    "blueprints/{id}: manifest id {:?} does not match directory path",
                    blueprint.manifest.id
                );
            }
            found.push(blueprint);
        } else if depth < MAX_DEPTH {
            walk_tree(root, &directory, &id, depth + 1, found)?;
        }
    }
    Ok(())
}

fn walk_one(root: &Path, directory: &Path) -> anyhow::Result<Option<WalkedBlueprint>> {
    let Some(yaml) = read(root, &directory.join("blueprint.yml"))? else {
        return Ok(None);
    };
    let manifest = BlueprintManifest::parse(&yaml).context("blueprint.yml")?;
    let config_path = directory.join(clean(&manifest.config));
    let config = read(root, &config_path)?
        .with_context(|| format!("config file {} missing", manifest.config))?;
    let requirements_yaml = read(root, &directory.join("requirements.yml"))?.unwrap_or_default();
    let thumbnail = (!manifest.thumbnail_path.is_empty())
        .then(|| directory.join(clean(&manifest.thumbnail_path)))
        .and_then(|path| inside(root, path.strip_prefix(root).ok()?));
    Ok(Some(WalkedBlueprint {
        directory: directory.to_owned(),
        config_path,
        config,
        requirements: Requirements::parse(&requirements_yaml).unwrap_or_default(),
        requirements_yaml,
        thumbnail,
        manifest,
    }))
}

/// Reads the directory of one blueprint.
pub fn walk_blueprint(directory: &Path) -> anyhow::Result<WalkedBlueprint> {
    walk_one(directory, directory)?
        .with_context(|| format!("no blueprint.yml found in {}", directory.display()))
}

/// The directories in a directory, sorted, without links: a link could lead anywhere.
fn directories(path: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}
