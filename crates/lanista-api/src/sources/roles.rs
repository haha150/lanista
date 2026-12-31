//! What blueprints need from Ansible Galaxy.

use super::install::{self, Options, claim};
use super::schema::{Collection, Requirements};
use super::walker::{WalkedSource, base_name};
use super::{
    global_collections_path, global_roles_path, storage, user_ansible_home, user_collections_path,
    user_roles_path,
};
use crate::ansible::{GalaxyArtifact, galaxy_install_command, run_command};
use crate::ansible_inventory::role_galaxy_name;
use crate::app::App;
use crate::dto::BlueprintCreatedResponseAnsibleResult as AnsibleResult;
use crate::range_config;
use anyhow::{Context, bail};
use lanista_core::ansible_log::own_error;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const ROLE: &str = "role";
const COLLECTION: &str = "collection";

/// What a source brings itself, so that ansible-galaxy must not get it.
#[derive(Debug, Default)]
pub struct Vendored {
    roles: HashSet<String>,
    /// Roles that blueprints know by their name on Galaxy.
    galaxy: HashMap<String, PathBuf>,
    collections: HashSet<String>,
}

impl Vendored {
    pub fn of(walked: &WalkedSource) -> Self {
        let mut vendored = Self::default();
        for directory in &walked.roles {
            let base = base_name(directory);
            let name = role_galaxy_name(directory, &base);
            if !name.is_empty() && name != base {
                vendored.roles.insert(name.clone());
                vendored.galaxy.insert(name, directory.clone());
            }
            vendored.roles.insert(base);
        }
        let collections = walked.valid_collections();
        vendored.collections = collections.map(|(_, c)| c.fqcn()).collect();
        vendored
    }
}

fn failure(kind: &str, name: &str, error: String) -> AnsibleResult {
    AnsibleResult {
        r#type: kind.into(),
        name: name.into(),
        error,
        ..Default::default()
    }
}

/// Installs what the `requirements.yml` of a blueprint names. `source` is the ID of its record; empty when the
/// blueprint has none.
pub fn install_requirements(
    app: &App,
    yaml: &[u8],
    vendored: &Vendored,
    source: &str,
    options: &Options,
) -> Vec<AnsibleResult> {
    let parsed = Requirements::parse(yaml);
    let mut requirements = parsed.as_ref().cloned().unwrap_or_default();
    let paid = requirements.subscription_role_names();
    if !paid.is_empty() {
        let error = format!(
            "subscription roles do not exist in Lanista: install roles from Ansible Galaxy, a git source, or a local \
             tarball instead: [{}]",
            paid.join(" ")
        );
        return vec![failure("subscription_role", "", error)];
    }
    let mut out = Vec::new();
    for name in requirements.role_names() {
        let Some(directory) = vendored.galaxy.get(&name) else {
            continue;
        };
        let done = install::install_role(app, directory, &name, options);
        out.push(match done {
            Err(e) => failure(ROLE, &name, format!("{e:#}")),
            Ok(()) => AnsibleResult {
                r#type: ROLE.into(),
                version: local_role_version(app, directory),
                name,
                ok: true,
                ..Default::default()
            },
        });
    }
    let before = requirements.roles.len() + requirements.collections.len();
    requirements
        .roles
        .retain(|r| !vendored.roles.contains(&r.name));
    let collections = &mut requirements.collections;
    collections.retain(|c| !vendored.collections.contains(&c.name));
    // Only when something is taken out, because there may be keys in it that we do not know
    let filtered = (requirements.roles.len() + requirements.collections.len() < before)
        .then(|| requirements.to_yaml().into_bytes());
    let yaml = filtered.as_deref().unwrap_or(yaml);
    // When a file has entries that we do not understand, ansible-galaxy says what is wrong with them
    if !requirements.roles.is_empty() || parsed.is_err() && has_list(yaml, "roles") {
        out.extend(galaxy_roles(app, yaml, &requirements, options));
    }
    if !requirements.collections.is_empty() || parsed.is_err() && has_list(yaml, "collections") {
        out.extend(galaxy_collections(app, yaml, &requirements, options));
    }
    if !source.is_empty() {
        for r in out.iter().filter(|r| r.ok && !r.name.is_empty()) {
            let kind = if r.r#type == ROLE {
                "galaxy_role"
            } else {
                COLLECTION
            };
            if let Err(e) = claim(app, source, kind, &r.name, &r.version) {
                tracing::error!("cannot remember the {kind} {}: {e:#}", r.name);
            }
        }
    }
    out
}

fn has_list(yaml: &[u8], name: &str) -> bool {
    let document = range_config::parse(yaml).unwrap_or_default();
    document[name].as_array().is_some_and(|l| !l.is_empty())
}

/// Runs `ansible-galaxy … install -r`. Returns its output and whether it worked.
fn galaxy(
    app: &App,
    artifact: GalaxyArtifact,
    yaml: &[u8],
    path: &Path,
    options: &Options,
) -> anyhow::Result<(bool, String)> {
    let mut file = tempfile::Builder::new()
        .prefix("lanista-requirements-")
        .suffix(".yml")
        .tempfile()?;
    std::io::Write::write_all(&mut file, yaml)?;
    let kind = match artifact {
        GalaxyArtifact::Role => ROLE,
        GalaxyArtifact::Collection => COLLECTION,
    };
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let mut command = galaxy_install_command(
        app,
        artifact,
        &[kind.into(), "install".into()],
        &["-r".into(), text(file.path())],
        options.force,
        &text(path),
        &text(&user_ansible_home(app, &options.proxmox_username)),
    );
    command.current_dir(file.path().parent().context("no parent directory")?);
    let (status, output) = run_command(command, None)?;
    Ok((status.success(), output))
}

fn galaxy_roles(
    app: &App,
    yaml: &[u8],
    requirements: &Requirements,
    options: &Options,
) -> Vec<AnsibleResult> {
    let path = if options.global {
        global_roles_path(app)
    } else {
        user_roles_path(app, &options.proxmox_username)
    };
    let run = || {
        let (worked, output) = galaxy(app, GalaxyArtifact::Role, yaml, &path, options)?;
        let results = role_results(&output);
        if !worked && results.is_empty() {
            bail!("ansible-galaxy install failed: {}", output.trim());
        }
        Ok(results)
    };
    let mut results = run().unwrap_or_else(|e| vec![failure(ROLE, "", format!("{e:#}"))]);
    for result in &mut results {
        result.r#type = ROLE.into();
        if !result.ok || !result.error.contains("already installed") {
            continue;
        }
        let wanted = requirements.roles.iter().rfind(|r| r.name == result.name);
        let wanted = wanted.map_or("", |r| &r.version);
        let installed = galaxy_installed_version(&path, &result.name);
        if !wanted.is_empty() && !installed.is_empty() && installed != wanted {
            result.ok = false;
            result.error = format!(
                "version mismatch: requested {wanted}, installed {installed}; set force=true to overwrite"
            );
        }
    }
    results
}

fn galaxy_collections(
    app: &App,
    yaml: &[u8],
    requirements: &Requirements,
    options: &Options,
) -> Vec<AnsibleResult> {
    // Without a path, ansible-galaxy takes the directory of the user
    let (path, base) = if options.global {
        let path = global_collections_path(app);
        (path.clone(), path)
    } else {
        let base = user_collections_path(app, &options.proxmox_username);
        (PathBuf::new(), base)
    };
    let run = || {
        let (worked, output) = galaxy(app, GalaxyArtifact::Collection, yaml, &path, options)?;
        let mut results = collection_results(&output);
        if !worked && results.is_empty() {
            bail!(
                "ansible-galaxy collection install failed: {}",
                output.trim()
            );
        }
        if worked {
            // It does not name those that are there already
            for c in &requirements.collections {
                if c.name.is_empty() || results.iter().any(|r| r.name == c.name) {
                    continue;
                }
                let installed = collection_directory(&base, &c.name)
                    .and_then(|d| manifest_version(&d))
                    .filter(|v| !v.is_empty());
                results.push(AnsibleResult {
                    name: c.name.clone(),
                    version: installed.unwrap_or_else(|| c.version.clone()),
                    ok: true,
                    ..Default::default()
                });
            }
        }
        Ok(results)
    };
    let mut results = run().unwrap_or_else(|e| vec![failure("", "", format!("{e:#}"))]);
    for result in &mut results {
        result.r#type = COLLECTION.into();
    }
    results
}

/// Reads the output of `ansible-galaxy role install`:
///
/// ```text
/// - geerlingguy.docker (6.0.0) was installed successfully
/// - geerlingguy.docker (6.0.0) is already installed, skipping.
/// [WARNING]: - x.y was NOT installed successfully: - sorry, x.y was not found on https://galaxy.ansible.com.
/// ERROR! - you can use --ignore-errors to skip failed roles and finish processing the list.
/// ```
fn role_results(output: &str) -> Vec<AnsibleResult> {
    let mut results = Vec::new();
    for line in output.lines().map(str::trim) {
        let mut line = line;
        if let Some(warning) = line.strip_prefix("[WARNING]:") {
            let warning = warning.trim();
            if warning.contains("was NOT installed successfully") {
                let text = warning.strip_prefix('-').unwrap_or(warning).trim();
                let (name, reason) = text
                    .split_once(" was NOT installed successfully:")
                    .unwrap_or((text, ""));
                results.push(failure("", name.trim(), reason.trim().into()));
                continue;
            }
            if !warning.contains("is already installed") {
                continue;
            }
            line = warning;
        } else if line.starts_with("[DEPRECATION") || line.starts_with("[NOTICE]") {
            continue;
        }
        let already = line.contains("is already installed");
        if already || line.contains("was installed successfully") {
            let words: Vec<&str> = line.trim_start_matches('-').split_whitespace().collect();
            let name = match words[..] {
                // "the role x is already installed"
                ["the", "role", name, ..] if already => name,
                [name, ..] => name,
                [] => continue,
            };
            let version = words.get(1).filter(|w| w.starts_with('('));
            results.push(AnsibleResult {
                name: name.into(),
                version: version.map_or("", |w| w.trim_matches(['(', ')'])).into(),
                ok: true,
                error: if already {
                    "already installed (skipped)".into()
                } else {
                    String::new()
                },
                ..Default::default()
            });
            continue;
        }
        let is_advice =
            own_error(line).is_some_and(|e| e.starts_with("- you can use --ignore-errors"));
        if (own_error(line).is_some() || line.to_uppercase().starts_with("ERROR")) && !is_advice {
            results.push(failure("", "", line.into()));
        }
    }
    results
}

/// Reads the output of `ansible-galaxy collection install`:
///
/// ```text
/// Installing 'community.general:9.0.0' to '/home/x/.ansible/collections/ansible_collections/community/general'
/// community.general:9.0.0 was installed successfully
/// ```
fn collection_results(output: &str) -> Vec<AnsibleResult> {
    let mut results: Vec<AnsibleResult> = Vec::new();
    for line in output.lines().map(str::trim) {
        if let Some(error) = own_error(line) {
            results.push(failure("", "", error.into()));
        } else if line.starts_with("Installing '") || line.contains("was installed successfully") {
            let Some(quoted) = line.split('\'').nth(1).filter(|q| !q.is_empty()) else {
                continue;
            };
            let (name, version) = quoted.split_once(':').unwrap_or((quoted, ""));
            if !results.iter().any(|r| r.name == name) {
                results.push(AnsibleResult {
                    name: name.into(),
                    version: version.into(),
                    ok: true,
                    ..Default::default()
                });
            }
        }
    }
    results
}

/// The version that ansible-galaxy noted at a role. Empty when it is not known.
pub fn galaxy_installed_version(roles_path: &Path, name: &str) -> String {
    if roles_path.as_os_str().is_empty() || !crate::roles::is_plain_name(name) {
        return String::new();
    }
    let info = roles_path.join(name).join("meta/.galaxy_install_info");
    let text = fs::read_to_string(info).unwrap_or_default();
    let version = text.lines().find_map(|l| l.trim().strip_prefix("version:"));
    let version = version.unwrap_or("").trim();
    version.trim_matches(['"', '\'']).to_owned()
}

/// Where a collection is below a directory for collections.
pub fn collection_directory(base: &Path, fqcn: &str) -> Option<PathBuf> {
    let (namespace, name) = super::schema::split_fqcn(fqcn).ok()?;
    let place = base.join("ansible_collections").join(namespace).join(name);
    (!base.as_os_str().is_empty()).then_some(place)
}

/// The version of a collection; empty when it says none, `None` when there is no collection.
pub fn installed_collection_version(directory: &Path) -> Option<String> {
    if let Some(version) = manifest_version(directory) {
        return Some(version);
    }
    let yaml = fs::read(directory.join("galaxy.yml")).ok()?;
    Some(Collection::parse(&yaml).unwrap_or_default().version)
}

/// `None` without a `MANIFEST.json`.
fn manifest_version(directory: &Path) -> Option<String> {
    let content = fs::read(directory.join("MANIFEST.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&content).unwrap_or_default();
    let version = manifest["collection_info"]["version"].as_str();
    Some(version.unwrap_or("").to_owned())
}

/// The version of a role in a source: what it says, or the tag of its own git repository.
pub fn local_role_version(app: &App, directory: &Path) -> String {
    let yaml = fs::read(directory.join("meta/version.yml")).unwrap_or_default();
    let version = super::schema::role_version(&yaml);
    if !version.is_empty() || !directory.join(".git").exists() {
        return version;
    }
    let git = |arguments: &[&str]| storage::git_output(app, directory, arguments);
    let top = git(&["rev-parse", "--show-toplevel"]).and_then(|t| fs::canonicalize(t).ok());
    if top.is_none() || top != fs::canonicalize(directory).ok() {
        return String::new();
    }
    let tag = git(&["describe", "--tags", "--exact-match", "HEAD"]).unwrap_or_default();
    tag.strip_prefix('v').unwrap_or(&tag).to_owned()
}

/// The name that a collection from a git repository probably has: that of the repository. Empty when it does not look
/// like `namespace.name`; the real one is known only after the installation.
pub fn collection_from_git_url(url: &str) -> String {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z0-9_]+\.[a-z0-9_]+$").expect("a pattern"));
    let url = url.trim();
    let url = url.strip_prefix("git+").unwrap_or(url);
    let url = url.split(['#', '?']).next().unwrap_or("");
    let url = url.trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let name = url.rsplit(['/', ':']).next().unwrap_or("");
    if NAME.is_match(name) {
        name.to_owned()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn output_of_ansible_galaxy() {
        let output = "Starting galaxy role install process\n- downloading role 'docker', owned by geerlingguy\n\
            - a.docker (6.0.0) was installed successfully\n[WARNING]: - b.c (1.0) is already installed - use --force\n\
            - the role d.e is already installed, skipping.\n[DEPRECATION WARNING]: ERROR\n[WARNING]: something\n\
            [WARNING]: - x.y was NOT installed successfully: - sorry, x.y was not found\n\
            ERROR! - you can use --ignore-errors to skip failed roles\nERROR! Unexpected\n\
            [ERROR]: - you can use --ignore-errors to skip failed roles\n[ERROR]: New\n";
        let results: Vec<_> = role_results(output)
            .into_iter()
            .map(|r| (r.name, r.version, r.ok, r.error))
            .collect();
        let row = |n: &str, v: &str, ok, e: &str| (n.into(), v.into(), ok, e.into());
        let skipped = "already installed (skipped)";
        assert_eq!(
            results,
            [
                row("a.docker", "6.0.0", true, ""),
                row("b.c", "1.0", true, skipped),
                row("d.e", "", true, skipped),
                row("x.y", "", false, "- sorry, x.y was not found"),
                row("", "", false, "ERROR! Unexpected"),
                row("", "", false, "[ERROR]: New"),
            ]
        );
        let output = "Installing 'c.general:9.0.0' to '/x'\nc.general:9.0.0 was installed successfully\n\
            'a.b' was installed successfully\nERROR! no\n";
        let results: Vec<_> = collection_results(output)
            .into_iter()
            .map(|r| (r.name, r.version, r.ok, r.error))
            .collect();
        assert_eq!(
            results,
            [
                row("c.general", "9.0.0", true, ""),
                row("a.b", "", true, ""),
                row("", "", false, "no"),
            ]
        );
    }

    #[test]
    fn names_of_git_collections() {
        for (url, name) in [
            ("https://github.com/x/a.b.git", "a.b"),
            ("git+https://github.com/x/a.b.git#/sub", "a.b"),
            ("git@github.com:a.b", "a.b"),
            ("https://github.com/x/ansible-a/", ""),
        ] {
            assert_eq!(collection_from_git_url(url), name);
        }
    }

    #[test]
    fn requirements_go_to_ansible_galaxy() {
        let t = testing::app("");
        let log = t.path("log");
        t.program(
            "ansible-galaxy",
            &format!(
                "echo \"$@\" $ANSIBLE_HOME >> {0}\ncat \"$4\" >> {0}\n\
                 [ $1 = role ] && echo '[WARNING]: - a.b (1.0) is already installed'\nexit 0",
                log.display()
            ),
        );
        let own = t.path("source/own");
        fs::create_dir_all(own.join("meta")).unwrap();
        fs::write(
            own.join("meta/main.yml"),
            "galaxy_info: {namespace: me, role_name: own}\n",
        )
        .unwrap();
        fs::write(own.join("meta/version.yml"), "version: 1.10\n").unwrap();
        let walked = WalkedSource {
            roles: vec![own],
            ..Default::default()
        };
        let options = Options {
            proxmox_username: "jd".into(),
            ..Default::default()
        };
        let info = user_roles_path(&t, "jd").join("a.b/meta");
        fs::create_dir_all(&info).unwrap();
        fs::write(info.join(".galaxy_install_info"), "version: '1.0'\n").unwrap();
        let yaml = b"roles:\n- {name: a.b, version: 2.0}\n- name: me.own\ncollections: [{name: c.d, version: 3.0}]\n";
        let results = install_requirements(&t, yaml, &Vendored::of(&walked), "", &options);
        let short: Vec<_> = results
            .iter()
            .map(|r| (&*r.name, &*r.version, r.ok, &*r.r#type))
            .collect();
        assert_eq!(
            short,
            [
                ("me.own", "1.10", true, "role"),
                ("a.b", "1.0", false, "role"),
                ("c.d", "3.0", true, "collection")
            ]
        );
        assert!(results[1].error.contains("requested 2.0, installed 1.0"));
        assert!(user_roles_path(&t, "jd").join("me.own/meta").exists());
        let log = fs::read_to_string(log).unwrap();
        assert!(
            log.contains("--roles-path") && !log.contains("me.own"),
            "{log}"
        );
        assert!(log.contains("users/jd/.ansible\n"), "{log}");
        // Without a source for paid roles
        let results = install_requirements(
            &t,
            b"subscription_roles: [x]",
            &Vendored::default(),
            "",
            &options,
        );
        assert!(!results[0].ok && results[0].error.ends_with("[x]"));
        // Not understood here, so ansible-galaxy has to say it
        t.program("ansible-galaxy", "echo 'ERROR! bad entry'; exit 1");
        let bad = b"roles: [just-a-name]";
        let results = install_requirements(&t, bad, &Vendored::default(), "", &options);
        assert_eq!(results[0].error, "ERROR! bad entry");
        assert!(install_requirements(&t, b"", &Vendored::default(), "", &options).is_empty());
    }
}
