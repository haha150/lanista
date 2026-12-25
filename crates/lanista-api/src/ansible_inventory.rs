//! Which roles and collections are installed. The list of `lanista ansible list` and the catalog of sources both read it
//! here, so that they cannot disagree.

use crate::app::App;
use crate::sources::catalog::{InstalledArtifact, ScopeInstall, candidate_ansible_homes};
use crate::sources::roles::{galaxy_installed_version, installed_collection_version};
use crate::sources::{global_collections_path, global_roles_path, user_roles_path};
use serde_yaml::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledRole {
    /// The name of the directory: this is what Ansible looks for.
    pub name: String,
    /// Empty when it is not known.
    pub version: String,
    /// `global` or `user`.
    pub scope: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledCollection {
    /// `namespace.name`
    pub fqcn: String,
    pub version: String,
    pub scope: String,
}

#[derive(Default)]
pub struct AnsibleInventory {
    pub roles: HashMap<String, Vec<InstalledRole>>,
    pub collections: HashMap<String, Vec<InstalledCollection>>,
}

impl AnsibleInventory {
    pub fn load(app: &App, proxmox_username: &str) -> Self {
        let mut inventory = Self::default();
        let user_roles = user_roles_path(app, proxmox_username);
        for role in scan_roles(&user_roles, &global_roles_path(app)) {
            let copies = inventory.roles.entry(role.name.clone()).or_default();
            copies.push(role);
        }
        let homes = candidate_ansible_homes(app, proxmox_username);
        for collection in scan_collections(&homes, &global_collections_path(app)) {
            let copies = inventory.collections.entry(collection.fqcn.clone());
            copies.or_default().push(collection);
        }
        inventory
    }

    /// The installed copies of a role that has one of these names, for example its directory and its name on Galaxy.
    pub fn role(&self, global_only: bool, names: &[&str]) -> Option<InstalledArtifact> {
        let mut copies: Vec<&InstalledRole> = names
            .iter()
            .filter_map(|n| self.roles.get(*n))
            .flatten()
            .filter(|r| !global_only || r.scope == "global")
            .collect();
        copies.sort_by_key(|r| (&r.scope, &r.name));
        copies.dedup();
        artifact(copies.iter().map(|r| (&r.scope, &r.version)))
    }

    pub fn collection(&self, fqcn: &str) -> Option<InstalledArtifact> {
        let copies = self.collections.get(fqcn)?;
        artifact(copies.iter().map(|c| (&c.scope, &c.version)))
    }
}

fn artifact<'a>(
    copies: impl Iterator<Item = (&'a String, &'a String)>,
) -> Option<InstalledArtifact> {
    let scopes: Vec<ScopeInstall> = copies
        .map(|(scope, version)| ScopeInstall {
            scope: scope.clone(),
            version: version.clone(),
            ..Default::default()
        })
        .collect();
    Some(InstalledArtifact {
        version: scopes.first()?.version.clone(),
        global: scopes.iter().any(|s| s.scope == "global"),
        scopes,
    })
}

/// The names of the directories in a directory, without links; none when it cannot be read.
fn directories(path: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
    entries
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Does the directory have `meta/main.yml`? `ansible-galaxy role list` has the same rule.
pub fn is_role(directory: &Path) -> bool {
    ["meta/main.yml", "meta/main.yaml"]
        .iter()
        .any(|f| directory.join(f).is_file())
}

/// The installed roles, the global ones first. An empty path is left out.
pub fn scan_roles(user_path: &Path, global_path: &Path) -> Vec<InstalledRole> {
    let mut roles = Vec::new();
    for (base, scope) in [(global_path, "global"), (user_path, "user")] {
        if base.as_os_str().is_empty() {
            continue;
        }
        for name in directories(base) {
            if is_role(&base.join(&name)) {
                let version = galaxy_installed_version(base, &name);
                let scope = scope.to_owned();
                roles.push(InstalledRole {
                    name,
                    version,
                    scope,
                });
            }
        }
    }
    roles.sort_by(|a, b| (&a.scope, &a.name).cmp(&(&b.scope, &b.name)));
    roles
}

/// The installed collections, the global ones first. When several homes have the same one, the first home counts, as in
/// ANSIBLE_COLLECTIONS_PATH.
pub fn scan_collections(ansible_homes: &[PathBuf], global_path: &Path) -> Vec<InstalledCollection> {
    let mut found = Vec::new();
    if !global_path.as_os_str().is_empty() {
        scan_tree(
            &global_path.join("ansible_collections"),
            "global",
            &mut found,
        );
    }
    for home in ansible_homes.iter().filter(|h| !h.as_os_str().is_empty()) {
        scan_tree(
            &home.join("collections/ansible_collections"),
            "user",
            &mut found,
        );
    }
    let mut seen = HashSet::new();
    found.retain(|c| seen.insert((c.scope.clone(), c.fqcn.clone())));
    found.sort_by(|a, b| (&a.scope, &a.fqcn).cmp(&(&b.scope, &b.fqcn)));
    found
}

fn scan_tree(base: &Path, scope: &str, found: &mut Vec<InstalledCollection>) {
    for namespace in directories(base) {
        for name in directories(&base.join(&namespace)) {
            let directory = base.join(&namespace).join(&name);
            if let Some(version) = installed_collection_version(&directory) {
                found.push(InstalledCollection {
                    fqcn: format!("{namespace}.{name}"),
                    version,
                    scope: scope.into(),
                });
            }
        }
    }
}

/// The name under which a role of a source is installed: the one it has on Galaxy, otherwise that of its directory.
pub fn local_role_name(directory: &Path) -> String {
    let base = directory.file_name().unwrap_or_default().to_string_lossy();
    match role_galaxy_name(directory, &base) {
        name if name.is_empty() => base.into_owned(),
        name => name,
    }
}

/// The name of a role on Galaxy (`namespace.role`) by its `meta/main.yml`; empty when the file does not say it.
/// Older roles have the namespace in `author`, but there may also be the name of a person.
pub fn role_galaxy_name(role_dir: &Path, basename: &str) -> String {
    let read = |name: &str| std::fs::read_to_string(role_dir.join("meta").join(name));
    let Ok(text) = read("main.yml").or_else(|_| read("main.yaml")) else {
        return String::new();
    };
    let meta: Value = serde_yaml::from_str(&text).unwrap_or_default();
    let field = |name: &str| match &meta["galaxy_info"][name] {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    };
    let first = |values: [String; 2]| {
        values
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    };
    let namespace = first([field("namespace"), field("author")]);
    let name = first([field("role_name"), basename.to_owned()]);
    if is_galaxy_token(&namespace) && is_galaxy_token(&name) {
        format!("{namespace}.{name}")
    } else {
        String::new()
    }
}

fn is_galaxy_token(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    !text.is_empty() && text.chars().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn galaxy_names() {
        let dir = tempfile::tempdir().unwrap();
        let role = dir.path().join("my_role");
        std::fs::create_dir_all(role.join("meta")).unwrap();
        assert_eq!(local_role_name(&role), "my_role");
        assert!(!is_role(&role));
        for (meta, name) in [
            ("galaxy_info: {namespace: me, role_name: other}", "me.other"),
            ("galaxy_info: {author: ' me '}", "me.my_role"),
            ("galaxy_info: {author: Jane Doe}", "my_role"),
            ("galaxy_info: {namespace: a.b}", "my_role"),
            ("dependencies: []", "my_role"),
            ("{{", "my_role"),
        ] {
            std::fs::write(role.join("meta/main.yml"), meta).unwrap();
            assert_eq!(local_role_name(&role), name, "{meta}");
        }
        assert!(is_role(&role));
    }

    #[test]
    fn copies_of_a_role() {
        let role = |name: &str, version: &str, scope: &str| InstalledRole {
            name: name.into(),
            version: version.into(),
            scope: scope.into(),
        };
        let mut inventory = AnsibleInventory::default();
        let roles = &mut inventory.roles;
        roles.insert("a".into(), vec![role("a", "1", "user")]);
        roles.insert(
            "me.a".into(),
            vec![role("me.a", "2", "global"), role("me.a", "3", "user")],
        );
        let found = inventory.role(false, &["a", "me.a", "", "a"]).unwrap();
        let versions: Vec<_> = found.scopes.iter().map(|s| s.version.as_str()).collect();
        assert_eq!((versions, found.global), (vec!["2", "1", "3"], true));
        assert_eq!(found.version, "2");
        assert!(inventory.role(true, &["a"]).is_none());
        assert!(inventory.collection("a.b").is_none());
    }

    #[test]
    fn finds_what_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let file = dir.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        write("global/b/meta/main.yml", "");
        write("user/a/meta/main.yaml", "");
        write("user/a/meta/.galaxy_install_info", "version: '1.2'\n");
        write("user/no-role/tasks/main.yml", "");
        let roles = scan_roles(&dir.path().join("user"), &dir.path().join("global"));
        let roles: Vec<_> = roles
            .iter()
            .map(|r| (&*r.scope, &*r.name, &*r.version))
            .collect();
        assert_eq!(roles, [("global", "b", ""), ("user", "a", "1.2")]);

        write(
            "one/collections/ansible_collections/n/c/galaxy.yml",
            "namespace: n\nname: c\nversion: 1.0.0\n",
        );
        write(
            "two/collections/ansible_collections/n/c/galaxy.yml",
            "namespace: n\nname: c\nversion: 2.0.0\n",
        );
        write("two/collections/ansible_collections/n/none/x", "");
        let homes = [dir.path().join("one"), dir.path().join("two")];
        let found = scan_collections(&homes, Path::new(""));
        let found: Vec<_> = found.iter().map(|c| (&*c.fqcn, &*c.version)).collect();
        assert_eq!(found, [("n.c", "1.0.0")]);
    }
}
