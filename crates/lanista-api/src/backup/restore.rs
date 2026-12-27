//! Puts a backup back, on the same server or a new one. `lanista-server --restore` stops the services and replaces the
//! files; this makes Linux and Proxmox fit the restored database. All of it can be repeated.

use super::{Manifest, TAILNETS};
use crate::app::App;
use crate::models::{Group, HiddenVm, Range, RangeVm, Table, TailnetRecord, User};
use crate::programs::run;
use crate::{ansible, expiry, files, host_users, network, provisioning, proxmox, sdn, startup};
use anyhow::{Context, bail};
use lanista_core::proxmox::Resource;
use lanista_core::{Db, Proxmox};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use serde_yaml::Mapping;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;

const USERS_GROUP: &str = "lanista_users";
const ADMINS_GROUP: &str = "lanista_admins";

/// Settings about the server and its network. A new server keeps its own.
fn is_of_the_server(name: &str) -> bool {
    name.starts_with("proxmox_")
        || [
            "lanista_nat_interface",
            "cluster_mode",
            "sdn_zone",
            "vxlan_tag_base",
            "data_directory",
            "http_proxy",
            "no_proxy",
        ]
        .contains(&name)
}

/// The config.yml after a restore: that of the backup, with what is about the server from the one that is installed.
pub fn merge_config(backup: &str, installed: &str) -> anyhow::Result<String> {
    let parse = |text: &str| -> anyhow::Result<Mapping> {
        Ok(serde_yaml::from_str::<Option<Mapping>>(text)?.unwrap_or_default())
    };
    let split = |all: Mapping| -> (Mapping, Mapping) {
        all.into_iter()
            .partition(|(name, _)| name.as_str().is_some_and(is_of_the_server))
    };
    let (old_server, others) = split(parse(backup).context("config.yml in the backup")?);
    let (server, _) = split(parse(installed).context("the installed config.yml")?);
    if old_server == server {
        return Ok(backup.into()); // with its comments
    }
    let all: Mapping = server.into_iter().chain(others).collect();
    Ok(serde_yaml::to_string(&all)?)
}

/// The names of the people that Lanista made accounts for, from the output of `pveum user list --full 1`.
pub fn accounts(list: &str) -> anyhow::Result<HashSet<String>> {
    #[derive(Deserialize)]
    struct Account {
        userid: String,
        #[serde(default)]
        groups: String,
    }
    let all: Vec<Account> = serde_json::from_str(list).context("the users of Proxmox")?;
    let ours = all
        .iter()
        .filter(|a| a.groups.split(',').any(|g| g == USERS_GROUP));
    Ok(ours
        .filter_map(|a| a.userid.strip_suffix("@pam").map(str::to_owned))
        .collect())
}

/// The names in Linux of the users in a database.
pub fn names(db: &Db) -> anyhow::Result<Vec<String>> {
    let all = people(db)?;
    Ok(all
        .iter()
        .map(|u| u.proxmox_username().to_owned())
        .collect())
}

/// Everybody except root, whom each server has.
fn people(db: &Db) -> anyhow::Result<Vec<User>> {
    let mut all = User::all(db)?;
    all.retain(|user| user.user_id() != "ROOT");
    Ok(all)
}

/// Makes Linux and Proxmox fit the restored files. `accounts` are the ones from before. Returns
/// what the administrator has to know; a problem with one thing does not stop the others.
pub fn apply(
    app: &App,
    manifest: &Manifest,
    accounts: &HashSet<String>,
) -> anyhow::Result<Vec<String>> {
    let mut notes = Vec::new();
    // First: when something below fails, the service still starts with this database
    let reached = expiry::forget_reached(app, chrono::Utc::now())?;
    if !reached.is_empty() {
        notes.push(format!(
            "The end dates of these ranges passed since the backup and are removed, so that nothing is deleted because of an old date: {}. Set new ones with: lanista range expire set",
            reached.join(", ")
        ));
    }
    let _guard = provisioning::lock();
    sign_in_as_root(app, &mut notes)?;
    let proxmox = app.root_proxmox()?;
    app.set_use_sdn(sdn::is_cluster(app)?);
    let ranges = Range::all(&app.db)?;
    let mut problem = |what: String, done: anyhow::Result<()>| {
        if let Err(e) = done {
            notes.push(format!("{what}: {e:#}"));
        }
    };

    let pools = proxmox.pools()?;
    let unknown: Vec<_> = pools
        .iter()
        .filter(|pool| pool.comment == proxmox::CREATED_BY)
        .map(|pool| pool.poolid.as_str())
        .filter(|id| !ranges.iter().any(|range| range.range_id() == *id))
        .collect();
    let pools: HashSet<&str> = pools.iter().map(|pool| pool.poolid.as_str()).collect();
    for range in &ranges {
        let id = range.range_id();
        let make = || {
            if !pools.contains(id) {
                proxmox::create_pool(app, id)?;
            }
            network::manage_range_network(app, id, range.range_number(), true)?;
            proxmox::grant_group_access(app, ADMINS_GROUP, range)
        };
        problem(format!("Range {id}"), make());
    }
    let groups = Group::all(&app.db)?;
    for group in &groups {
        let make = || {
            if !proxmox.group_exists(group.name())? {
                proxmox::create_group(app, group.name())?;
            }
            for range in Range::related(&app.db, group, "ranges")? {
                proxmox::grant_group_access(app, group.name(), &range)?;
            }
            Ok(())
        };
        problem(format!("Group {}", group.name()), make());
    }
    for mut user in people(&app.db)? {
        let done = restore_user(app, &proxmox, &mut user, &groups);
        problem(format!("User {}", user.user_id()), done);
    }
    problem(
        "Rights in Proxmox".into(),
        remove_other_rights(app, &proxmox, &ranges, &groups),
    );

    let missing = link_vms(&proxmox, manifest, &mut problem)?;
    let all = proxmox.resources("vm")?;
    let mut to_deploy = Vec::new();
    for mut range in ranges {
        let id = range.range_id().to_owned();
        match forget_missing_vms(app, &mut range, &all) {
            Ok(true) => to_deploy.push(id),
            Ok(false) => {}
            Err(e) => problem(format!("Range {id}"), Err(e)),
        }
    }
    for (name, file, vm) in [
        ("Guacamole", "install/guacamole.json", "ADMIN-guacamole"),
        ("Git server", "install/git.json", "ADMIN-git"),
    ] {
        problem(name.into(), forget_service(app, &all, file, vm));
    }
    problem("Tailnets".into(), move_tailnets(app, &manifest.public_ip));

    let templates: Vec<_> = missing
        .iter()
        .filter(|vm| vm.template)
        .map(|vm| vm.name.as_str())
        .collect();
    if !templates.is_empty() {
        notes.push(format!(
            "Build these templates again: {}",
            templates.join(", ")
        ));
    }
    if !to_deploy.is_empty() {
        notes.push(format!(
            "The VMs of these ranges are gone, deploy them again: {}",
            to_deploy.join(", ")
        ));
    }
    if missing.iter().any(|vm| !vm.template) {
        let vms: Vec<_> = missing
            .iter()
            .filter(|vm| !vm.template)
            .map(|vm| format!("{} ({})", vm.id, vm.name))
            .collect();
        notes.push(format!(
            "Missing VMs: {}. If you have backups of them, restore them in Proxmox with the same numbers and run this restore once more",
            vms.join(", ")
        ));
    }
    let new_ip = &app.config().proxmox_public_ip;
    if *new_ip != manifest.public_ip {
        notes.push(format!(
            "The address of the server changed from {} to {new_ip}, so everybody needs a new WireGuard file: lanista user wireguard",
            manifest.public_ip
        ));
    }
    if !unknown.is_empty() {
        notes.push(format!(
            "These ranges are not in the backup: {}. In Proxmox, delete the pools with these names and the VMs in them if you don't need them",
            unknown.join(", ")
        ));
    }
    let known = names(&app.db)?;
    for name in accounts.iter().filter(|name| !known.contains(name)) {
        notes.push(format!(
            "{name} is not in the backup, but still has an account in Linux and Proxmox. Remove it with: pveum user delete {name}@pam; userdel -r {name}"
        ));
    }
    Ok(notes)
}

/// Lanista itself needs a token that this Proxmox knows.
fn sign_in_as_root(app: &App, notes: &mut Vec<String>) -> anyhow::Result<()> {
    let root = User::find(&app.db, "userID", "ROOT")?;
    if root.is_some_and(|root| works(app, &root)) {
        return Ok(());
    }
    startup::create_root(app).context("cannot make a new token in Proxmox")?;
    notes.push("There is a new key for the root user, in /opt/lanista/install/root-api-key".into());
    Ok(())
}

/// Does Proxmox accept the token of a user?
fn works(app: &App, user: &User) -> bool {
    app.proxmox_for(user)
        .is_ok_and(|proxmox| proxmox.get::<Value>("/version").is_ok())
}

fn restore_user(
    app: &App,
    proxmox: &Proxmox,
    user: &mut User,
    groups: &[Group],
) -> anyhow::Result<()> {
    let (id, name) = (
        user.user_id().to_owned(),
        user.proxmox_username().to_owned(),
    );
    let ranges = Range::related(&app.db, user, "ranges")?;
    let own_range = ranges.iter().any(|range| range.range_id() == id);
    if !host_users::exists(app, &name) || !works(app, user) {
        let password = app
            .decrypt(user.proxmox_password())
            .context("their password")?;
        proxmox::remove_user(app, &name, "pam")?;
        let vars = json!({
            "username": name,
            "user_id": id,
            "user_number": user.user_number(),
            "user_is_admin": user.is_admin(),
            "user_has_default_range": own_range,
            "proxmox_password": password,
            "proxmox_public_ip": app.config().proxmox_public_ip,
            "user_is_restored": true, // keep their files
        });
        let Value::Object(vars) = vars else {
            bail!("no variables");
        };
        add_user(app, vars)?;
        let (token, secret) = proxmox::create_user_token(app, &name, "pam", &password)?;
        user.set("proxmoxTokenID", token)
            .set("proxmoxTokenSecret", app.encrypt(&secret)?);
        app.db.save(user)?;
    }
    // The groups that a user is in, in one step. Those that Lanista does not know stay
    let account = format!("{name}@pam");
    let mut in_proxmox = proxmox.user(&account)?;
    let member = |group: &Group| {
        let all = group.members().into_iter().chain(group.managers());
        all.into_iter().any(|member| member == user.id())
    };
    let mut wanted: BTreeSet<String> = in_proxmox
        .groups
        .drain(..)
        .filter(|name| name != ADMINS_GROUP && !groups.iter().any(|g| g.name() == name))
        .collect();
    wanted.insert(USERS_GROUP.into());
    if user.is_admin() {
        wanted.insert(ADMINS_GROUP.into());
    }
    wanted.extend(
        groups
            .iter()
            .filter(|g| member(g))
            .map(|g| g.name().to_owned()),
    );
    in_proxmox.groups = wanted.into_iter().collect();
    proxmox.update_user(&account, &in_proxmox)?;
    for range in &ranges {
        proxmox::grant_user_access(app, &name, "pam", range)?;
    }
    let directory = app.path(format!("users/{name}"));
    if app.is_root && directory.exists() {
        run(app
            .command("/usr/bin/chown")
            .args(["-R", "--no-dereference", &format!("{name}:lanista")])
            .arg(directory))
        .map_err(|e| anyhow::anyhow!("{e}: {}", e.output))?;
    }
    Ok(())
}

fn add_user(app: &App, vars: Map<String, Value>) -> anyhow::Result<()> {
    ansible::run_add_user(app, vars)
        .map(drop)
        .map_err(|e| anyhow::anyhow!("cannot add the account: {e} (output: {})", e.output))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Right {
    path: String,
    roleid: String,
    r#type: String,
    ugid: String,
}

/// Takes away rights that somebody got after the backup.
fn remove_other_rights(
    app: &App,
    proxmox: &Proxmox,
    ranges: &[Range],
    groups: &[Group],
) -> anyhow::Result<()> {
    // Who may use which range: ("user", "jd@pam") and ("group", "red")
    let mut allowed: BTreeMap<(String, String), HashSet<String>> = BTreeMap::new();
    let ids = |all: Vec<Range>| all.iter().map(|r| r.range_id().to_owned()).collect();
    for user in people(&app.db)? {
        let ranges = ids(Range::related(&app.db, &user, "ranges")?);
        allowed.insert(
            ("user".into(), format!("{}@pam", user.proxmox_username())),
            ranges,
        );
    }
    for group in groups {
        let ranges = ids(Range::related(&app.db, group, "ranges")?);
        allowed.insert(("group".into(), group.name().into()), ranges);
    }
    for right in proxmox.get::<Vec<Right>>("/access/acl")? {
        let range = ranges.iter().find(|range| {
            right.path == format!("/pool/{}", range.range_id())
                || right.path.starts_with("/sdn/zones/")
                    && right.path.ends_with(&format!("/r{}", range.range_number()))
        });
        let Some(range) = range else { continue };
        let who = (right.r#type.clone(), right.ugid.clone());
        if allowed
            .get(&who)
            .is_some_and(|may| !may.contains(range.range_id()))
        {
            let kind = format!("{}s", right.r#type);
            proxmox.update_acl(&right.path, &right.roleid, (&kind, &right.ugid), true)?;
        }
    }
    Ok(())
}

/// Puts VMs that are there, with the same number and name but in no pool, into the pools they were in. That is how VMs
/// look after Proxmox restored them. Returns those that are not there.
fn link_vms(
    proxmox: &Proxmox,
    manifest: &Manifest,
    problem: &mut impl FnMut(String, anyhow::Result<()>),
) -> anyhow::Result<Vec<super::KnownVm>> {
    let pools: HashSet<String> = proxmox.pools()?.into_iter().map(|p| p.poolid).collect();
    let all = proxmox.resources("vm")?;
    let mut missing = Vec::new();
    // Not those of ranges and people that Lanista knows nothing about
    for known in manifest.vms.iter().filter(|vm| pools.contains(&vm.pool)) {
        let same_name = |vm: &&Resource| vm.name == known.name;
        match all.iter().find(|vm| vm.vmid == known.id).filter(same_name) {
            Some(vm) if vm.pool.is_empty() => {
                let add = json!({"poolid": known.pool, "vms": known.id.to_string()});
                let done = proxmox.put::<Value>("/pools", add).map(drop);
                problem(
                    format!("VM {} ({})", known.id, known.name),
                    done.map_err(Into::into),
                );
            }
            Some(_) => {}
            // A template that was built on the new server already has another number
            None if known.template && all.iter().any(|vm| vm.template && vm.name == known.name) => {
            }
            None => missing.push(known.clone()),
        }
    }
    Ok(missing)
}

/// A range without any of its VMs is as it was before its first deployment. Returns whether it is one.
fn forget_missing_vms(app: &App, range: &mut Range, all: &[Resource]) -> anyhow::Result<bool> {
    let vms = RangeVm::select(&app.db, "range = ?", &[&range.id()])?;
    let empty = !all.iter().any(|vm| vm.pool == range.range_id());
    if !empty || (vms.is_empty() && range.number_of_vms() == 0) {
        return Ok(false);
    }
    for vm in vms {
        app.db.delete(&vm)?;
    }
    for vm in HiddenVm::select(&app.db, "range = ?", &[&range.id()])? {
        app.db.delete(&vm)?;
    }
    range
        .set("numberOfVMs", 0)
        .set("testingEnabled", false)
        .set("rangeState", "NEVER DEPLOYED");
    app.db.save(range)?;
    Ok(true)
}

/// Without its VM, a service has to be deployed again. Its settings stay.
fn forget_service(app: &App, all: &[Resource], file: &str, vm: &str) -> anyhow::Result<()> {
    let path = app.path(file);
    if !path.exists() || all.iter().any(|v| v.name == vm) {
        return Ok(());
    }
    let mut saved: Map<String, Value> = serde_json::from_slice(&fs::read(&path)?)?;
    saved.remove("state");
    saved.remove("error");
    // These were in the VM
    for gone in ["accounts", "groups", "token"] {
        saved.remove(gone);
    }
    fs::write(&path, serde_json::to_vec_pretty(&saved)?)?;
    Ok(())
}

/// A tailnet without its own name has the address of the server, which devices use to sign in.
fn move_tailnets(app: &App, old_ip: &str) -> anyhow::Result<()> {
    let new_ip = app.config().proxmox_public_ip.clone();
    if new_ip == old_ip || old_ip.is_empty() {
        return Ok(());
    }
    for mut tailnet in TailnetRecord::all(&app.db)? {
        let url = tailnet
            .url()
            .replacen(&format!("://{old_ip}:"), &format!("://{new_ip}:"), 1);
        if url != tailnet.url() {
            tailnet.set("url", url);
            app.db.save(&mut tailnet)?;
        }
    }
    Ok(())
}

/// Puts the keys and devices of the tailnets in their place. Their services start again with Lanista. `saved` gets what
/// was there.
pub fn replace_tailnets(app: &App, from: &Path, saved: &Path) -> anyhow::Result<()> {
    let systemctl = |arguments: &[&str]| run(app.command("/usr/bin/systemctl").args(arguments));
    let mut names: BTreeSet<String> = BTreeSet::new();
    let settings = app.host_path("/etc/lanista/tailnets");
    for (directory, ending) in [(settings.as_path(), ".yaml"), (from, "")] {
        for entry in fs::read_dir(directory).into_iter().flatten() {
            let name = entry?.file_name().to_string_lossy().into_owned();
            names.extend(name.strip_suffix(ending).map(str::to_owned));
        }
    }
    fs::create_dir_all(saved)?;
    for name in names {
        anyhow::ensure!(
            crate::tailnets::is_name(&name),
            "wrong tailnet name {name:?}"
        );
        // One that is not in the backup stays off
        let _ = systemctl(&["disable", "--now", &format!("lanista-tailnet@{name}")]);
        // systemd keeps it here, with a link from the other place
        let private = app
            .host_path("/var/lib/private/lanista-tailnets")
            .join(&name);
        let public = app.host_path(TAILNETS).join(&name);
        for (old, part) in [(&private, "private"), (&public, "public")] {
            if old.is_symlink() {
                fs::remove_file(old)?;
            } else if old.exists() {
                move_to(old, &saved.join(format!("{name}-{part}")))?;
            }
        }
        if from.join(&name).exists() {
            fs::create_dir_all(app.host_path(TAILNETS))?;
            move_to(&from.join(&name), &public)?; // systemd gives it to the service
        } else {
            let _ = fs::remove_file(settings.join(format!("{name}.yaml")));
        }
    }
    Ok(())
}

/// Moves a file or folder, also to another disk.
pub fn move_to(from: &Path, to: &Path) -> anyhow::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut command = std::process::Command::new("mv");
    run(command.args(["-T", "--"]).arg(from).arg(to))
        .map(drop)
        .map_err(|e| anyhow::anyhow!("cannot move {}: {}", from.display(), e.output.trim()))
}

/// The files of ranges belong to the main service. On a new server its user can have another number.
pub fn give_files(app: &App) -> anyhow::Result<()> {
    for name in [
        "ranges",
        "blueprints",
        "sources",
        "resources/global-roles",
        "resources/global-collections",
        "install/guacamole.json",
        "install/default-roles.json",
    ] {
        if app.path(name).exists() {
            files::chown_all(&app.path(name), "lanista")?;
        }
    }
    Ok(())
}
