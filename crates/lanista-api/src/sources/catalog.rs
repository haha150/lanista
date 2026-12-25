//! What a source offers, and what of it is installed.

use super::install::{template_name, user_template_names};
use super::roles::{collection_from_git_url, local_role_version};
use super::schema::{RequiredCollection, role_description, satisfies, version};
use super::storage::inside;
use super::walker::{WalkedBlueprint, WalkedSource, base_name};
use crate::ansible_inventory::{AnsibleInventory, local_role_name};
use crate::app::App;
use crate::dto::{
    CatalogBlueprintDTO, CatalogItemDTO, ScopeInstallDTO, SourceCatalogDTO, UndeclaredDependencyDTO,
};
use crate::models::{Blueprint, Source, Table, User};
use crate::templates;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const NOT_INSTALLED: &str = "not_installed";
const INSTALLED: &str = "installed";
const UPGRADE_AVAILABLE: &str = "upgrade_available";

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ScopeInstall {
    pub scope: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstalledArtifact {
    /// The one of the first scope.
    pub version: String,
    pub global: bool,
    pub scopes: Vec<ScopeInstall>,
}

/// The Ansible directories where collections may be: that of the user, and one that old versions wrote to.
pub fn candidate_ansible_homes(app: &App, proxmox_username: &str) -> Vec<PathBuf> {
    let own = super::user_ansible_home(app, proxmox_username);
    let own = (!own.as_os_str().is_empty()).then_some(own);
    own.into_iter()
        .chain([app.path("resources/.ansible-subscription")])
        .collect()
}

/// What the range config of a blueprint uses of the source itself.
#[derive(Debug, Default)]
pub struct References {
    pub templates: Vec<String>,
    pub local_roles: BTreeSet<String>,
    /// All roles by the names in the config.
    roles: Vec<String>,
}

pub fn references(blueprint: &WalkedBlueprint, role_names: &HashMap<String, String>) -> References {
    let (templates, roles) =
        super::schema::infer_from_range_config(&blueprint.config).unwrap_or_default();
    References {
        local_roles: roles
            .iter()
            .filter_map(|r| role_names.get(r))
            .cloned()
            .collect(),
        templates,
        roles,
    }
}

/// The roles that a config uses, but that neither the source brings nor a `requirements.yml` names.
pub fn undeclared(walked: &WalkedSource) -> Vec<UndeclaredDependencyDTO> {
    let role_names = walked.role_names();
    let mut out = Vec::new();
    for blueprint in &walked.blueprints {
        let requirements = &blueprint.requirements;
        let declared: Vec<_> = [
            requirements.role_names(),
            requirements.subscription_role_names(),
        ]
        .concat();
        let collections = requirements.collection_names();
        for role in references(blueprint, &role_names).roles {
            if role_names.contains_key(&role) || declared.contains(&role) {
                continue;
            }
            // Three parts: a role in a collection
            let parts: Vec<_> = role.split('.').collect();
            let parent = match parts[..] {
                [namespace, name, _, ..] => format!("{namespace}.{name}"),
                _ => String::new(),
            };
            if collections.contains(&parent) {
                continue;
            }
            let kind = if parent.is_empty() {
                "missing_role"
            } else {
                "missing_collection"
            };
            out.push(UndeclaredDependencyDTO {
                blueprint_id: blueprint.manifest.id.clone(),
                role,
                kind: kind.into(),
                parent_collection: parent,
            });
        }
    }
    out
}

/// `wanted` may be a condition such as `>=1.0`.
fn state(installed: &str, wanted: &str) -> String {
    let fits = wanted.is_empty()
        || installed.is_empty()
        || wanted == installed
        || satisfies(installed, wanted);
    let state = if fits { INSTALLED } else { UPGRADE_AVAILABLE };
    state.to_owned()
}

fn item(name: &str, version: String, installed: Option<InstalledArtifact>) -> CatalogItemDTO {
    let mut item = CatalogItemDTO {
        name: name.to_owned(),
        state: NOT_INSTALLED.into(),
        ..Default::default()
    };
    if let Some(installed) = installed {
        item.state = state(&installed.version, &version);
        let scope = |s: ScopeInstall| ScopeInstallDTO {
            state: state(&s.version, &version),
            scope: s.scope,
            version: s.version,
        };
        item.scopes = installed.scopes.into_iter().map(scope).collect();
        item.installed_version = installed.version;
        item.global = installed.global;
    }
    item.version = version;
    item
}

/// What a source offers, with what `viewer` has of it.
pub fn compute(
    app: &App,
    viewer: &User,
    source: &Source,
    walked: &WalkedSource,
) -> anyhow::Result<SourceCatalogDTO> {
    let inventory = AnsibleInventory::load(app, viewer.proxmox_username());
    let role_names = walked.role_names();
    let mut catalog = SourceCatalogDTO {
        source_id: source.source_id().into(),
        source_name: source.name().into(),
        description: source.description().into(),
        source_type: source.r#type().into(),
        last_synced_at: source.get_str("lastSyncedAt").into(),
        ..Default::default()
    };
    // Which blueprints need a role or collection of the source, by its name
    let mut roles_needed: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut collections_needed: HashMap<String, BTreeSet<String>> = HashMap::new();
    for blueprint in &walked.blueprints {
        let manifest = &blueprint.manifest;
        let used = references(blueprint, &role_names);
        let required_collections = blueprint.requirements.collection_names();
        for (needed, names) in [
            (
                &mut roles_needed,
                used.local_roles.iter().collect::<Vec<_>>(),
            ),
            (
                &mut collections_needed,
                required_collections.iter().collect(),
            ),
        ] {
            for name in names {
                let blueprints = needed.entry(name.clone()).or_default();
                blueprints.insert(manifest.id.clone());
            }
        }
        let condition = "source = ? AND sourceBlueprintID = ? LIMIT 1";
        let installed = Blueprint::select(&app.db, condition, &[&source.id(), &manifest.id])?.pop();
        let installed_version = installed.as_ref().map_or("", |b| b.version()).to_owned();
        let state = match &installed {
            None => NOT_INSTALLED,
            Some(_) if installed_version.is_empty() || installed_version == manifest.version => {
                INSTALLED
            }
            Some(_) => UPGRADE_AVAILABLE,
        };
        catalog.blueprints.items.push(CatalogBlueprintDTO {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            description: manifest.description.clone(),
            version: manifest.version.clone(),
            state: state.into(),
            installed_version,
            required_templates: used.templates,
            required_local_roles: used.local_roles.into_iter().collect(),
            required_roles: blueprint.requirements.role_names(),
            required_collections,
        });
    }
    let sorted = |needed: Option<&BTreeSet<String>>| -> Vec<String> {
        needed.into_iter().flatten().cloned().collect()
    };

    let own_templates = user_template_names(app, viewer.proxmox_username());
    for directory in &walked.templates {
        let name = template_name(directory);
        let installed = own_templates
            .contains(&name)
            .then(InstalledArtifact::default);
        catalog.templates.push(CatalogItemDTO {
            description: templates::packer_var(directory, "description"),
            ..item(&name, String::new(), installed)
        });
    }
    for directory in &walked.roles {
        let name = local_role_name(directory);
        let installed = inventory.role(false, &[&name, &base_name(directory)]);
        catalog.local_roles.push(CatalogItemDTO {
            description: describe_role(directory),
            // Not part of the state: people see for themselves that another version is there
            version: local_role_version(app, directory),
            required_by: sorted(roles_needed.get(&name)),
            ..item(&name, String::new(), installed)
        });
    }
    for (_, collection) in walked.valid_collections() {
        let name = collection.fqcn();
        catalog.local_collections.push(CatalogItemDTO {
            description: collection.description.trim().into(),
            version: collection.version.clone(),
            required_by: sorted(collections_needed.get(&name)),
            ..item(&name, String::new(), inventory.collection(&name))
        });
    }
    for items in [
        &mut catalog.templates,
        &mut catalog.local_roles,
        &mut catalog.local_collections,
    ] {
        items.sort_by(|a, b| a.name.cmp(&b.name));
    }

    let blueprints = &mut catalog.blueprints;
    blueprints.required_roles = required(walked, |b| {
        let roles = b.requirements.roles.iter();
        roles.map(|r| (r.name.clone(), r.version.clone())).collect()
    })
    .into_iter()
    .map(|r| r.into_item(|name| inventory.role(false, &[name])))
    .collect();
    blueprints.subscription_roles = required(walked, |b| {
        let names = b.requirements.subscription_role_names().into_iter();
        names.map(|n| (n, String::new())).collect()
    })
    .into_iter()
    .map(|r| r.into_item(|name| inventory.role(true, &[name])))
    .collect();
    blueprints.required_collections = required_collections(walked, &inventory);
    blueprints.undeclared_dependencies = undeclared(walked);
    Ok(catalog)
}

fn describe_role(directory: &Path) -> String {
    let read = |name: &str| std::fs::read(inside(directory, Path::new(name))?).ok();
    let yaml = read("meta/main.yml").or_else(|| read("meta/main.yaml"));
    role_description(&yaml.unwrap_or_default())
}

/// Something that blueprints need, and the version that each of them wants.
struct Required {
    name: String,
    blueprints: BTreeSet<String>,
    versions: BTreeMap<String, String>,
}

impl Required {
    fn into_item(self, installed: impl Fn(&str) -> Option<InstalledArtifact>) -> CatalogItemDTO {
        let version = self.versions.values().next().cloned().unwrap_or_default();
        CatalogItemDTO {
            required_by: self.blueprints.into_iter().collect(),
            version_by_blueprint: self.versions,
            ..item(&self.name, version, installed(&self.name))
        }
    }
}

/// Sorted by name. `of` returns names and versions.
fn required(
    walked: &WalkedSource,
    of: impl Fn(&WalkedBlueprint) -> Vec<(String, String)>,
) -> Vec<Required> {
    let mut found: BTreeMap<String, Required> = BTreeMap::new();
    for blueprint in &walked.blueprints {
        let id = &blueprint.manifest.id;
        for (name, version) in of(blueprint) {
            if name.is_empty() {
                continue;
            }
            let entry = found.entry(name.clone()).or_insert_with(|| Required {
                name,
                blueprints: BTreeSet::new(),
                versions: BTreeMap::new(),
            });
            entry.blueprints.insert(id.clone());
            if !version.is_empty() {
                entry.versions.insert(id.clone(), version);
            }
        }
    }
    found.into_values().collect()
}

fn required_collections(
    walked: &WalkedSource,
    inventory: &AnsibleInventory,
) -> Vec<CatalogItemDTO> {
    let entries: HashMap<&str, &RequiredCollection> = walked
        .blueprints
        .iter()
        .flat_map(|b| &b.requirements.collections)
        .map(|c| (&*c.name, c))
        .collect();
    let found = required(walked, |b| {
        let collections = b.requirements.collections.iter();
        collections
            .map(|c| (c.name.clone(), c.version.clone()))
            .collect()
    });
    let to_item = |r: Required| {
        if entries.get(&*r.name).is_none_or(|c| c.r#type != "git") {
            return r.into_item(|name| inventory.collection(name));
        }
        // The name is the address of a repository
        let fqcn = collection_from_git_url(&r.name);
        let mut item = r.into_item(|_| inventory.collection(&fqcn));
        item.r#type = "git".into();
        item.fqcn = fqcn;
        // A branch or commit cannot be compared with a version
        if item.state == UPGRADE_AVAILABLE && version(&item.version).is_none() {
            item.state = INSTALLED.into();
        }
        item
    };
    found.into_iter().map(to_item).collect()
}
