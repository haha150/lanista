//! Roles and collections of Ansible.

use crate::ansible::{self, GalaxyArtifact, galaxy_install_command, galaxy_role_install_skipped};
use crate::ansible_inventory::{scan_collections, scan_roles};
use crate::app::App;
use crate::dto::{
    GetRoleVarsRequest, GetRoleVarsResponse, GetRoleVarsResponseRole,
    GetRolesAndCollectionsResponseItem, InstallCollectionRequest, InstallRoleRequest,
    MoveRoleScopeRequest, MoveRoleScopeResponse, MoveRoleScopeResponseErrorsItem,
};
use crate::http::{Answer, ApiError, Ctx, Form, fail, failed, json, result};
use crate::models::User;
use crate::sources::{self, catalog, collections, install};
use crate::{logs, range_config};
use anyhow::{Context, bail};
use axum::http::StatusCode;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

/// The roles and collections of `ansible/requirements.yml`. Deployments fail without them.
const CORE_ROLES: &[&str] = &[
    "lae.proxmox",
    "geerlingguy.packer",
    "ansible-thoteam.nexus3-oss",
];
const CORE_COLLECTIONS: &[&str] = &[
    "ansible.windows",
    "ansible.posix",
    "ansible.utils",
    "community.general",
    "community.library_inventory_filtering_v1",
    "community.proxmox",
    "community.windows",
    "chocolatey.chocolatey",
    "microsoft.ad",
    "vladgh.samba",
];

/// Longer ones before those that they end with.
const ARCHIVE_SUFFIXES: &[&str] = &[
    ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".txz", ".tar", ".zip", ".gz",
    ".bz2", ".xz", ".zst",
];

/// Is this the name of one directory? Names come from requests and become parts of paths.
pub(crate) fn is_plain_name(name: &str) -> bool {
    !name.starts_with('-')
        && !name.contains(['/', '\0'])
        && matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        )
}

/// Copies a directory with everything in it. A link could point to a file that is nobody's business, so there must be
/// none. `.git` stays behind: in a submodule it points into the source.
pub fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    let info = fs::symlink_metadata(from)?;
    if info.is_dir() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(info.permissions().mode())
            .create(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if entry.file_name() != ".git" {
                copy_dir(&entry.path(), &to.join(entry.file_name()))?;
            }
        }
    } else if info.is_symlink() {
        bail!(
            "refusing to copy symlink {from:?}: blueprint dirs and role/template dirs must contain only regular files \
             and directories"
        );
    } else if info.is_file() {
        std::io::copy(&mut File::open(from)?, &mut File::create(to)?)?;
    } else {
        bail!("refusing to copy non-regular file {from:?}");
    }
    Ok(())
}

/// Writes the version of a role into the file where ansible-galaxy looks for it. Returns the version.
pub fn reflect_role_version(role_dir: &Path) -> anyhow::Result<String> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct VersionFile {
        #[serde(deserialize_with = "range_config::text")]
        version: String,
    }
    let meta = role_dir.join("meta");
    let content = match fs::read(meta.join("version.yml")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        content => content.with_context(|| format!("read version.yml in {}", meta.display()))?,
    };
    let file: Option<VersionFile> = range_config::from_yaml(&content)
        .with_context(|| format!("parse version.yml in {}", meta.display()))?;
    let version = file.unwrap_or_default().version.trim().to_owned();
    if version.is_empty() {
        return Ok(version);
    }
    let info = meta.join(".galaxy_install_info");
    let line = format!("version: {version}");
    let text = match fs::read_to_string(&info) {
        Err(_) => format!("install_date: \"\"\n{line}\n"),
        Ok(old) => {
            let mut lines: Vec<_> = old.split('\n').collect();
            match lines.iter_mut().find(|l| l.starts_with("version:")) {
                Some(old) => *old = &line,
                None => lines.push(&line),
            }
            lines.join("\n")
        }
    };
    logs::write(&info, &text)
        .with_context(|| format!("write .galaxy_install_info in {}", meta.display()))?;
    Ok(version)
}

/// `my_role-1.2.tar.gz` is `my_role-1.2`. Only what archives end with is removed: `namespace.role` stays.
pub fn role_name_from_archive(file_name: &str) -> String {
    let mut name = file_name;
    while let Some(rest) = ARCHIVE_SUFFIXES.iter().find_map(|suffix| {
        let (rest, end) = name.split_at_checked(name.len().checked_sub(suffix.len())?)?;
        end.eq_ignore_ascii_case(suffix).then_some(rest)
    }) {
        name = rest;
    }
    name.to_owned()
}

/// May the user change roles and collections?
pub fn check_rights(app: &App, user: &User) -> Result<(), ApiError> {
    if !user.is_admin() && app.config().prevent_user_ansible_add {
        let message = "You are not authorized to perform this ansible action";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(())
}

fn check_not_root(user: &User) -> Result<(), ApiError> {
    if user.proxmox_username() == "root" {
        let message = "Don't use the ROOT API key for ansible actions, use a user API key instead.";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(())
}

fn check_global(global: bool, user: &User) -> Result<(), ApiError> {
    if global && !user.is_admin() {
        let message = "Only administrators can perform global ansible actions";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    Ok(())
}

/// Something that starts with a dash would be an option for ansible-galaxy.
fn check_argument(kind: &str, name: &str) -> Result<(), ApiError> {
    if name.is_empty() || name.starts_with('-') {
        let message = format!("invalid name of a {kind}: {name:?}");
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    Ok(())
}

/// `source,version,name`: ansible-galaxy installs to ROLES_PATH/name, also when that is ../../somebody. Without a name
/// it takes the last part of the source.
fn check_role_source(source: &str) -> Result<(), ApiError> {
    let parts: Vec<&str> = source.split(',').collect();
    let file = parts[0].rsplit('/').next().unwrap_or_default();
    let file = file.strip_suffix(".git").unwrap_or(file);
    let file = file.strip_suffix(".tar.gz").unwrap_or(file);
    let good_name = parts.get(2).is_none_or(|name| is_plain_name(name));
    if parts.len() > 3 || !good_name || matches!(file, "" | "." | "..") {
        let message = format!("invalid role: {source}");
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    Ok(())
}

/// Where something for everybody goes; empty for something of a user.
fn scope(global: bool, path: impl FnOnce() -> PathBuf) -> String {
    if global {
        path().to_string_lossy().into_owned()
    } else {
        String::new()
    }
}

fn internal(message: String) -> ApiError {
    fail(StatusCode::INTERNAL_SERVER_ERROR, message)
}

/// Runs ansible-galaxy and returns its output. `what` is for the message, for example `install the ansible role x`.
fn galaxy(command: std::process::Command, what: &str) -> Result<String, ApiError> {
    let (status, output) = ansible::run_command(command, None)
        .map_err(|e| internal(format!("Unable to {what}: {e:#}; Output was: ")))?;
    if !status.success() {
        let hint = galaxy_hint(&output);
        return Err(internal(format!(
            "{hint}Unable to {what}: {status}; Output was: {output}"
        )));
    }
    Ok(output)
}

/// What to do when Ansible Galaxy itself does not work. The output of ansible-galaxy is hard to read.
fn galaxy_hint(output: &str) -> &'static str {
    let words = output.split_whitespace().collect::<Vec<_>>().join(" ");
    let asks_galaxy = words.contains("galaxy.ansible.com");
    let down = [
        "HTTP Code: 5",
        "timed out",
        "Name or service not known",
        "Connection refused",
        "Temporary failure",
    ];
    if asks_galaxy && down.iter().any(|d| words.contains(d)) {
        "Ansible Galaxy (galaxy.ansible.com) does not answer, or this server cannot reach it. Try again later, or give a \
         Git address instead: git+https://github.com/OWNER/REPOSITORY.git,VERSION,NAME\n\n"
    } else {
        ""
    }
}

/// ansible-galaxy did nothing, and says why only among other things.
fn role_skipped(output: String) -> ApiError {
    let words = output.split_whitespace().collect::<Vec<_>>().join(" ");
    static THERE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"- (\S+) \((.*?)\) is already installed").expect("a correct pattern")
    });
    match THERE.captures(&words) {
        Some(c) => {
            let version = Some(&c[2]).filter(|v| !["", "null", "unspecified"].contains(v));
            let version = version
                .map(|v| format!(" in version {v}"))
                .unwrap_or_default();
            let message = format!(
                "The role {} is installed already{version}. To replace it, use --force, or tick \"replace it\" in the web UI.",
                &c[1]
            );
            fail(StatusCode::CONFLICT, message)
        }
        None => internal(output),
    }
}

pub fn get_roles_and_collections(ctx: &Ctx) -> Answer {
    let app = &ctx.app;
    let user = ctx.user()?.proxmox_username();
    let roles = scan_roles(
        &sources::user_roles_path(app, user),
        &sources::global_roles_path(app),
    );
    let collections = scan_collections(
        &catalog::candidate_ansible_homes(app, user),
        &sources::global_collections_path(app),
    );
    let mut items = Vec::new();
    for scope in ["user", "global"] {
        let global = scope == "global";
        let of_scope = roles.iter().filter(|r| r.scope == scope);
        items.extend(of_scope.map(|r| GetRolesAndCollectionsResponseItem {
            global,
            name: r.name.clone(),
            version: if r.version.is_empty() {
                "(unknown version)".into() // as ansible-galaxy says it
            } else {
                r.version.clone()
            },
            r#type: "role".into(),
            core: CORE_ROLES.contains(&&*r.name),
        }));
        let of_scope = collections.iter().filter(|c| c.scope == scope);
        items.extend(of_scope.map(|c| GetRolesAndCollectionsResponseItem {
            global,
            name: c.fqcn.clone(),
            version: c.version.clone(),
            r#type: "collection".into(),
            core: CORE_COLLECTIONS.contains(&&*c.fqcn),
        }));
    }
    json(StatusCode::OK, &items)
}

/// Installs a role from Ansible Galaxy or a git server, or removes one.
pub fn action_role_from_internet(ctx: &Ctx) -> Answer {
    let request: InstallRoleRequest = ctx.json()?;
    let (app, user) = (&ctx.app, ctx.user()?);
    check_not_root(user)?;
    check_rights(app, user)?;
    check_global(request.global, user)?;
    let (action, name) = (&*request.action, &*request.role);
    let removes = action == "remove";
    if !removes && action != "install" {
        return Err(internal(
            "action must be one of 'install' or 'remove'".into(),
        ));
    }
    if removes && CORE_ROLES.contains(&name) {
        let message =
            "You cannot remove this core Lanista role as it is required for Lanista to function";
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    check_argument("role", name)?;
    // ansible-galaxy deletes ROLES_PATH/name, also when that is ../../somebody/.ansible/roles/name
    if removes && !is_plain_name(name) {
        let message = format!("invalid name of a role: {name:?}");
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    let role = if request.version.is_empty() {
        name.to_owned()
    } else {
        format!("{name},{}", request.version)
    };
    check_role_source(&role)?;
    let command = galaxy_install_command(
        app,
        GalaxyArtifact::Role,
        &[action.into()],
        std::slice::from_ref(&role),
        request.force && !removes,
        &scope(request.global, || sources::global_roles_path(app)),
        &home(app, user),
    );
    let output = galaxy(command, &format!("{action} the ansible role {role}"))?;
    if galaxy_role_install_skipped(&output) {
        return Err(role_skipped(output));
    }
    if output.contains("is not installed, skipping.") {
        return Err(fail(StatusCode::CONFLICT, output));
    }
    if removes {
        install::release_claims(app, &["local_role", "galaxy_role"], name);
        return result(StatusCode::CREATED, format!("Successfully removed: {role}"));
    }
    result(
        StatusCode::CREATED,
        format!("Successfully installed: {role}"),
    )
}

fn home(app: &App, user: &User) -> String {
    let path = sources::user_ansible_home(app, user.proxmox_username());
    path.to_string_lossy().into_owned()
}

fn role_path(app: &App, user: &User, name: &str, global: bool) -> PathBuf {
    if global {
        sources::global_roles_path(app).join(name)
    } else {
        sources::user_roles_path(app, user.proxmox_username()).join(name)
    }
}

/// `true` and `false`, and what Go takes for them. Missing is `false`.
fn flag(form: &Form, field: &str) -> Result<bool, ApiError> {
    match form.value(field) {
        "" | "0" | "f" | "F" | "false" | "FALSE" | "False" => Ok(false),
        _ if form.is(field) => Ok(true),
        other => {
            let message = format!(
                "Invalid boolean value for '{field}': strconv.ParseBool: parsing {other:?}: invalid syntax"
            );
            Err(fail(StatusCode::BAD_REQUEST, message))
        }
    }
}

pub fn install_role_from_tar(ctx: &Ctx) -> Answer {
    let (app, user) = (&ctx.app, ctx.user()?);
    check_rights(app, user)?;
    let form = ctx.form(1 << 30)?;
    let (force, global) = (flag(&form, "force")?, flag(&form, "global")?);
    check_global(global, user)?;
    let upload = form
        .file("file")
        .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "File retrieval failed"))?;
    let name = role_name_from_archive(&upload.name);
    if !is_plain_name(&name) {
        let message = format!("invalid name of a role: {name:?}");
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    // In a directory of its own: ansible-galaxy names the role after the file, and two uploads can have the same name
    let home = home(app, user);
    let parent = Path::new(&home).join("tmp");
    fs::create_dir_all(&parent).map_err(failed("Unable to save the file"))?;
    let directory = tempfile::tempdir_in(&parent).map_err(failed("Unable to save the file"))?;
    fs::copy(upload.file.path(), directory.path().join(&name))
        .map_err(failed("Unable to save the file"))?;
    let mut command = galaxy_install_command(
        app,
        GalaxyArtifact::Role,
        &["role".into(), "install".into()],
        std::slice::from_ref(&name),
        force,
        &scope(global, || sources::global_roles_path(app)),
        &home,
    );
    // It cannot unpack a file that is given with its directory
    command.current_dir(directory.path());
    let output = galaxy(command, &format!("install the ansible role {name}"))?;
    if galaxy_role_install_skipped(&output) {
        return Err(role_skipped(output));
    }
    reflect_role_version(&role_path(app, user, &name, global))?;
    result(StatusCode::CREATED, "Successfully installed role")
}

/// What `ansible-galaxy collection install` gets: `name:==version`, `git+URL,ref`, or the URL of an archive as it is,
/// because its version is in it.
fn collection_argument(collection: &str, version: &str) -> String {
    let is_url = collection.contains("://");
    let is_archive = url::Url::parse(collection)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.path().ends_with(".tar.gz"));
    let is_git =
        !is_archive && (is_url || collection.starts_with("git@") || collection.starts_with("git+"));
    if is_git {
        let prefix = if is_url && !collection.starts_with("git+") {
            "git+"
        } else {
            ""
        };
        let separator = if version.is_empty() { "" } else { "," };
        return format!("{prefix}{collection}{separator}{version}");
    }
    if version.is_empty() || is_url {
        collection.to_owned()
    } else {
        format!("{collection}:=={version}")
    }
}

/// Installs a collection from Ansible Galaxy, a git server or a URL, or removes one.
pub fn action_collection_from_internet(ctx: &Ctx) -> Answer {
    let request: InstallCollectionRequest = ctx.json()?;
    let (app, user) = (&ctx.app, ctx.user()?);
    check_not_root(user)?;
    check_rights(app, user)?;
    if !matches!(&*request.action, "" | "install" | "remove") {
        let message = "action must be one of 'install' or 'remove'";
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    check_global(request.global, user)?;
    let name = &*request.collection;
    if request.action == "remove" {
        if CORE_COLLECTIONS.contains(&name) {
            let message = "You cannot remove this core Lanista collection as it is required for Lanista to function";
            return Err(fail(StatusCode::BAD_REQUEST, message));
        }
        let owner = if request.global {
            ""
        } else {
            user.proxmox_username()
        };
        let what = format!("Unable to remove the ansible collection {name}");
        collections::remove_local(app, name, owner, request.global)
            .map_err(|e| failed(&what)(format!("{e:#}")))?;
        install::release_claims(app, &["local_collection", "collection"], name);
        return result(StatusCode::CREATED, format!("Successfully removed: {name}"));
    }
    check_argument("collection", name)?;
    let collection = collection_argument(name, &request.version);
    let command = galaxy_install_command(
        app,
        GalaxyArtifact::Collection,
        &["collection".into(), "install".into()],
        std::slice::from_ref(&collection),
        request.force,
        &scope(request.global, || sources::global_collections_path(app)),
        &home(app, user),
    );
    let output = galaxy(
        command,
        &format!("install the ansible collection {collection}"),
    )?;
    if output.contains("Nothing to do. All requested collections are already installed") {
        let message = "Collection already installed. Collections from https://docs.ansible.com/ansible/latest/collections/index.html are installed globally. If you want to reinstall it, consider using `--force`.";
        return Err(fail(StatusCode::CONFLICT, message));
    }
    // Not "without a warning": it can warn about other collections
    if !output.contains("was installed successfully") {
        return Err(internal(output));
    }
    result(
        StatusCode::CREATED,
        format!("Successfully installed: {collection}"),
    )
}

/// The defaults of roles: what users can set.
pub fn get_role_vars(ctx: &Ctx) -> Answer {
    let request: GetRoleVarsRequest = ctx.json()?;
    if request.roles.is_empty() {
        let message = "At least one role name is required";
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    let user = ctx.user()?;
    let find = |name: String| {
        // Not the roles of other users, by way of ../
        let found = [false, true].into_iter().find_map(|global| {
            let path = role_path(&ctx.app, user, &name, global);
            (is_plain_name(&name) && path.exists()).then_some((global, path))
        });
        let vars = found
            .as_ref()
            .and_then(|(_, path)| fs::read(path.join("defaults/main.yml")).ok())
            .and_then(|content| range_config::from_yaml::<Map<String, Value>>(&content).ok())
            .unwrap_or_default();
        GetRoleVarsResponseRole {
            name,
            global: found.is_some_and(|(global, _)| global),
            vars: vars.into_iter().collect(),
        }
    };
    let answer = GetRoleVarsResponse {
        roles: request.roles.into_iter().map(find).collect(),
    };
    json(StatusCode::OK, &answer)
}

/// There is no catalog of paid roles here, but clients ask for it.
pub fn get_subscription_roles(_: &Ctx) -> Answer {
    json(StatusCode::OK, &[(); 0])
}

pub fn install_subscription_roles(_: &Ctx) -> Answer {
    Err(fail(
        StatusCode::NOT_FOUND,
        "subscription roles do not exist in Lanista: install roles from Ansible Galaxy, a git source, or a local tarball instead",
    ))
}

/// Moves or copies roles from the user to everybody, or back.
pub fn move_role_scope(ctx: &Ctx) -> Answer {
    let request: MoveRoleScopeRequest = ctx.json()?;
    if request.roles.is_empty() {
        let message = "At least one role name is required";
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    let user = ctx.user()?;
    if !user.is_admin() {
        let message = "Only administrators can move roles between scopes";
        return Err(fail(StatusCode::FORBIDDEN, message));
    }
    let mut answer = MoveRoleScopeResponse::default();
    for role in request.roles {
        let paths = [true, false].map(|global| role_path(&ctx.app, user, &role, global));
        match move_role(&role, paths, request.global, request.copy) {
            Ok(()) => answer.success.push(role),
            Err(e) => answer.errors.push(MoveRoleScopeResponseErrorsItem {
                role,
                error: format!("{e:#}"),
            }),
        }
    }
    json(StatusCode::OK, &answer)
}

fn move_role(
    role: &str,
    [global, own]: [PathBuf; 2],
    to_global: bool,
    copy: bool,
) -> anyhow::Result<()> {
    let is_global = global.exists();
    if !is_plain_name(role) || !is_global && !own.exists() {
        bail!("Role '{role}' not found");
    }
    if is_global == to_global {
        let scope = if to_global { "global" } else { "local" };
        bail!("Role is already installed in {scope} scope");
    }
    let (from, to) = if to_global {
        (own, global)
    } else {
        (global, own)
    };
    if to.exists() {
        bail!("Role already exists at destination");
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).context("Failed to create destination directory")?;
    }
    if let Err(e) = copy_dir(&from, &to) {
        // Half a role would be in the way of the next try
        let _ = fs::remove_dir_all(&to);
        return Err(e.context("Failed to copy role"));
    }
    if !copy && let Err(e) = fs::remove_dir_all(&from) {
        tracing::warn!("cannot remove the moved role {}: {e}", from.display());
    }
    if let Err(e) = reflect_role_version(&to) {
        tracing::warn!("{e:#}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn role_sources_stay_in_the_directory_for_roles() {
        for good in [
            "geerlingguy.docker",
            "geerlingguy.docker,7.4.1",
            "git+https://x.com/a/b.git,main,my.role",
            "git@x.com:a/b.git",
            "https://x.com/b-1.0.tar.gz?a=b&c=d",
        ] {
            assert!(check_role_source(good).is_ok(), "{good}");
        }
        for bad in [
            "https://x.com/a.tar.gz,,../../bob/.ansible/roles/a",
            "a,1,..",
            "a,1,b,c",
            "https://x.com/..",
            "https://x.com/...git",
            "https://x.com/a/",
        ] {
            assert!(check_role_source(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn says_what_to_do_instead() {
        let there = "[WARNING]: - geerlingguy.packer (1.0.2) is already installed - use --force to\nchange version to 8.0.0\n";
        let e = role_skipped(there.into());
        assert_eq!(e.status, 409);
        assert!(
            e.message
                .starts_with("The role geerlingguy.packer is installed already in version 1.0.2. ")
        );
        let folder = "[WARNING]: - my_role (null) is already installed - use --force to change version to\nunspecified";
        assert!(
            role_skipped(folder.into())
                .message
                .starts_with("The role my_role is installed already. ")
        );
        assert_eq!(role_skipped("[WARNING]: something".into()).status, 500);

        let down = "Error when finding\navailable api versions from default (https://galaxy.ansible.com) (HTTP Code:\n503, Message: Service Unavailable)";
        assert!(galaxy_hint(down).contains("git+https://"));
        assert_eq!(
            galaxy_hint("- x was not found on https://galaxy.ansible.com/api/"),
            ""
        );
    }

    #[test]
    fn collection_arguments() {
        for (collection, version, expected) in [
            (
                "http://127.0.0.1:8000/a_b-1.0.6.tar.gz",
                "",
                "http://127.0.0.1:8000/a_b-1.0.6.tar.gz",
            ),
            (
                "https://x.com/a-1.0.0.tar.gz?token=abc#download",
                "",
                "https://x.com/a-1.0.0.tar.gz?token=abc#download",
            ),
            (
                "https://x.com/a-1.0.0.tar.gz",
                "1.0.0",
                "https://x.com/a-1.0.0.tar.gz",
            ),
            (
                "https://x.com/ns/collection.git",
                "",
                "git+https://x.com/ns/collection.git",
            ),
            (
                "https://x.com/ns/collection",
                "devel",
                "git+https://x.com/ns/collection,devel",
            ),
            (
                "git+https://x.com/c.tar.gz",
                "v1.0.0",
                "git+https://x.com/c.tar.gz,v1.0.0",
            ),
            (
                "ssh://git@x.com/ns/c.git",
                "main",
                "git+ssh://git@x.com/ns/c.git,main",
            ),
            ("git@x.com:ns/c.git", "main", "git@x.com:ns/c.git,main"),
            ("community.windows", "", "community.windows"),
            ("community.windows", "3.0.0", "community.windows:==3.0.0"),
        ] {
            assert_eq!(collection_argument(collection, version), expected);
        }
    }

    #[test]
    fn core_matches_requirements() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let file = fs::read(root.join("lanista-server/ansible/requirements.yml")).unwrap();
        let requirements = range_config::parse(&file).unwrap();
        for (kind, core) in [("roles", CORE_ROLES), ("collections", CORE_COLLECTIONS)] {
            let all = requirements[kind].as_array().unwrap();
            let mut names: Vec<_> = all.iter().map(|r| r["name"].as_str().unwrap()).collect();
            let mut core = core.to_vec();
            names.sort_unstable();
            core.sort_unstable();
            assert_eq!(names, core);
        }
    }

    /// The real ansible-galaxy, an archive on a web server, and a query in its URL.
    #[test]
    fn installs_an_archive() {
        if !Path::new("/usr/bin/ansible-galaxy").exists() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let archive =
            root.join("lanista-api/testdata/ansible/lanista_ci-http_archive-1.0.0.tar.gz");
        let archive = fs::read(archive).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = BufReader::new(stream.try_clone().unwrap()).lines();
                request
                    .map_while(Result::ok)
                    .take_while(|l| !l.is_empty())
                    .for_each(drop);
                let head = format!(
                    "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n",
                    archive.len()
                );
                stream
                    .write_all(&[head.as_bytes(), &archive].concat())
                    .unwrap();
            }
        });
        let t = testing::app("");
        t.program("ansible-galaxy", "exec /usr/bin/ansible-galaxy \"$@\"");
        let url = format!("http://{address}/lanista_ci-http_archive-1.0.0.tar.gz?token=ci");
        let scope = t.app.path("collections");
        let mut command = galaxy_install_command(
            &t.app,
            GalaxyArtifact::Collection,
            &["collection".into(), "install".into()],
            &[collection_argument(&url, "")],
            true,
            scope.to_str().unwrap(),
            t.app.path("home").to_str().unwrap(),
        );
        command.env("ANSIBLE_LOCAL_TEMP", t.app.path("tmp"));
        let (status, output) = ansible::run_command(command, None).unwrap();
        assert!(
            status.success() && output.contains("was installed successfully"),
            "{output}"
        );
        let manifest = scope.join("ansible_collections/lanista_ci/http_archive/MANIFEST.json");
        let manifest: Value = serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
        assert_eq!(manifest["collection_info"]["version"], "1.0.0");
    }

    #[test]
    fn names() {
        for (file, name) in [
            ("role.tar.gz", "role"),
            ("ns.my_role.TGZ", "ns.my_role"),
            ("ns.my_role", "ns.my_role"),
            ("role-1.2.tar.gz", "role-1.2"),
            (".tar.gz", ""),
            ("ü.gz", "ü"),
        ] {
            assert_eq!(role_name_from_archive(file), name);
        }
        for bad in ["", ".", "..", "../x", "/x", "a/b", "-r", "a/.."] {
            assert!(!is_plain_name(bad), "{bad}");
        }
        assert!(is_plain_name("ns.role"));
    }

    #[test]
    fn versions_and_moves() {
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name);
        fs::create_dir_all(path("own/r/meta")).unwrap();
        fs::create_dir(path("own/r/.git")).unwrap();
        fs::write(path("own/r/meta/version.yml"), "version: 1.20\n").unwrap();
        let paths = || [path("global/r"), path("own/r")];
        move_role("r", paths(), true, false).unwrap();
        assert!(!path("own/r").exists() && !path("global/r/.git").exists());
        let info = path("global/r/meta/.galaxy_install_info");
        let text = fs::read_to_string(&info).unwrap();
        assert!(
            text.starts_with("install_date: \"\"\nversion: 1.2"),
            "{text}"
        );
        fs::write(&info, "install_date: x\nversion: 0\nend").unwrap();
        fs::write(path("global/r/meta/version.yml"), "version: v2").unwrap();
        assert_eq!(reflect_role_version(&path("global/r")).unwrap(), "v2");
        assert_eq!(
            fs::read_to_string(&info).unwrap(),
            "install_date: x\nversion: v2\nend"
        );
        assert_eq!(reflect_role_version(&path("nothing")).unwrap(), "");

        let error = |to_global| {
            move_role("r", paths(), to_global, true)
                .unwrap_err()
                .to_string()
        };
        assert_eq!(error(true), "Role is already installed in global scope");
        std::os::unix::fs::symlink("/etc/passwd", path("global/r/link")).unwrap();
        assert_eq!(error(false), "Failed to copy role");
        assert!(!path("own/r").exists());
        fs::remove_dir_all(path("global/r")).unwrap();
        assert_eq!(error(false), "Role 'r' not found");
    }
}
