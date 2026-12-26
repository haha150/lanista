//! VM templates.

use crate::app::App;
use crate::archive::{ExtractOptions, extract_tar};
use crate::dto::{BuildTemplatesRequest, GetTemplatesStatusResponseItem};
use crate::evaluation::{REFUSED, is_evaluation_template};
use crate::files::find_files;
use crate::http::{Answer, Caller, Ctx, fail, failed, json, ok};
use crate::models::{Table, Template, User};
use crate::packer_builds::{self, Builds, user_path};
use crate::packer_file::{ENDINGS, PackerFile};
use crate::sources::install::{ensure_template_row, release_claims, template_icon};
use crate::{log_history, logs, template_vars, vms};
use anyhow::{Context, bail};
use http::StatusCode;
use http::header::CONTENT_TYPE;
use lanista_core::Proxmox;
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, Serialize)]
pub struct TemplateStatus {
    pub name: String,
    pub built: bool,
    /// `built`, `building` or `not_built`.
    pub status: String,
    /// `linux`, `windows`, `macos` or `other`.
    pub os: String,
    /// Added by the user who asks.
    pub own: bool,
    /// Empty when there is only the VM: made by hand, or by somebody else.
    #[serde(skip)]
    pub file: PathBuf,
    /// The ID of the record of the user; empty for those of the server.
    #[serde(skip)]
    pub owner: String,
}

impl TemplateStatus {
    fn from_file(file: PathBuf, owner: &str) -> anyhow::Result<Self> {
        let name = name_from_hcl(&file)?;
        let os = Some(os_from_hcl(&file)).filter(|os| !os.is_empty());
        Ok(Self {
            os: os.unwrap_or_else(|| os_from_name(&name)),
            own: !owner.is_empty(),
            owner: owner.into(),
            name,
            file,
            ..Default::default()
        })
    }
}

/// The templates in a directory. Files that are no templates go to the log.
fn in_directory(directory: &Path, owner: &str) -> anyhow::Result<Vec<TemplateStatus>> {
    let files = find_files(directory, &ENDINGS)?.into_iter();
    let read = |file: PathBuf| {
        let status = TemplateStatus::from_file(file, owner);
        status.map_err(|e| tracing::error!("{e:#}")).ok()
    };
    Ok(files.filter_map(read).collect())
}

/// The templates of the server and of the user, and the template VMs that belong to neither.
pub fn status_of_all(caller: &Caller) -> anyhow::Result<Vec<TemplateStatus>> {
    let resources = caller.proxmox()?.resources("vm");
    let mut vms = resources.context("unable to list VMs from cluster")?;
    vms.retain(|vm| vm.r#type == "qemu" && vm.template);
    let (app, user) = (&caller.app, &caller.user);
    let global = in_directory(&app.path("packer"), "");
    let mut all = global.context("unable to get global packer templates")?;
    let own = in_directory(&user_path(app, user, "packer"), user.id());
    all.extend(own.context("unable to get user packer templates")?);
    let building = app.state::<Builds>().running();
    for template in &mut all {
        template.built = vms.iter().any(|vm| vm.name == template.name);
        template.status = if template.built {
            "built"
        } else if building.iter().any(|b| b.template == template.name) {
            "building"
        } else {
            "not_built"
        }
        .into();
    }
    let known: HashSet<String> = all.iter().map(|t| t.name.clone()).collect();
    let others = vms.into_iter().filter(|vm| !known.contains(&vm.name));
    all.extend(others.map(|vm| TemplateStatus {
        os: os_from_name(&vm.name),
        name: vm.name,
        built: true,
        status: "built".into(),
        ..Default::default()
    }));
    Ok(all)
}

pub fn names(caller: &Caller, only_built: bool) -> anyhow::Result<Vec<String>> {
    let all = status_of_all(caller)?.into_iter();
    Ok(all
        .filter(|t| t.built || !only_built)
        .map(|t| t.name)
        .collect())
}

/// The operating system by the variable `os`, which has a code of Proxmox such as `win11` or `l26`. Empty when there is none.
pub fn os_from_hcl(file: &Path) -> String {
    static OS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"variable\s+"os"\s*\{[^}]*default\s*=\s*"([^"]+)""#).expect("pattern")
    });
    let content = fs::read(file).unwrap_or_default();
    let content = String::from_utf8_lossy(&content);
    let Some(found) = OS.captures(&content) else {
        return String::new();
    };
    let code = found[1].trim().to_lowercase();
    let starts = |all: &[&str]| all.iter().any(|s| code.starts_with(s));
    if starts(&["win", "w2k"]) || code == "wxp" || code == "wvista" {
        "windows"
    } else if starts(&["l2"]) {
        "linux"
    } else {
        "other"
    }
    .into()
}

pub fn os_from_name(name: &str) -> String {
    let name = name.to_lowercase();
    if name.contains("win") {
        "windows"
    } else if name.contains("macos") || name.contains("osx") {
        "macos"
    } else {
        "linux"
    }
    .into()
}

pub fn name_from_hcl(file: &Path) -> anyhow::Result<String> {
    let what = || format!("could not find template name in {}", file.display());
    let name = PackerFile::read(file).with_context(what)?.vm_name();
    if name.is_empty() {
        bail!(what());
    }
    Ok(name)
}

/// The default value of a variable in the Packer files of a directory; empty when there is none.
pub fn packer_var(directory: &Path, name: &str) -> String {
    let files = find_files(directory, &ENDINGS).unwrap_or_default();
    let file = files.first().and_then(|f| PackerFile::read(f).ok());
    file.map_or(String::new(), |f| f.default_of(name))
}

/// Makes the records that are missing, and fills in owners and pictures that are not set.
fn sync_table(app: &App, templates: &[TemplateStatus]) -> anyhow::Result<()> {
    for template in templates {
        let name = template.name.as_str();
        let sync = || -> anyhow::Result<()> {
            let mut has_icon = false;
            app.db.transaction(|db| {
                let mut record = Template::find(db, "name", name)?.unwrap_or_else(|| {
                    let mut new = Template::create();
                    new.set("name", name)
                        .set("os", template.os.as_str())
                        .set("shared", true);
                    new
                });
                has_icon = !record.icon().is_empty();
                // The first one who made a template of this name keeps it
                let new_owner = !template.owner.is_empty() && record.owner().is_empty();
                if new_owner {
                    record.set("owner", template.owner.as_str());
                }
                if new_owner || record.is_new() {
                    db.save(&mut record)?;
                }
                anyhow::Ok(())
            })?;
            if let (false, Some(directory)) = (has_icon, template.file.parent()) {
                let icon = template_icon(directory);
                if !icon.as_os_str().is_empty() {
                    ensure_template_row(app, name, directory, &icon, false)?;
                }
            }
            Ok(())
        };
        sync().with_context(|| format!("template '{name}'"))?;
    }
    Ok(())
}

/// Brings the table of templates in line with the files.
pub fn sync_at_start(app: &App) -> anyhow::Result<()> {
    let mut all = Vec::new();
    let mut add = |directory: PathBuf, owner: &str| {
        if directory.exists() {
            all.extend(in_directory(&directory, owner)?);
        }
        anyhow::Ok(())
    };
    add(app.path("packer"), "").context("unable to list global templates")?;
    for user in User::all(&app.db)? {
        if user.user_id() != "ROOT" && !user.proxmox_username().trim().is_empty() {
            let what = || format!("unable to list templates for user {}", user.user_id());
            add(user_path(app, &user, "packer"), user.id()).with_context(what)?;
        }
    }
    let mut seen = HashSet::new();
    all.retain(|t| seen.insert(t.name.clone()));
    for template in &mut all {
        template.file = PathBuf::new(); // pictures come with the first list of the templates
    }
    sync_table(app, &all)
}

pub fn get_templates(ctx: &Ctx) -> Answer {
    let all =
        status_of_all(&ctx.caller()?).map_err(failed("Unable to get template status array"))?;
    sync_table(&ctx.app, &all).map_err(failed("Unable to sync templates collection"))?;
    json(StatusCode::OK, &all)
}

/// What is being built now, by anybody.
pub fn get_template_status(ctx: &Ctx) -> Answer {
    let running = ctx.app.state::<Builds>().running();
    let item = |b: &std::sync::Arc<packer_builds::Build>| GetTemplatesStatusResponseItem {
        template: b.template.clone(),
        user: b.user.proxmox_username().into(),
    };
    json(
        StatusCode::OK,
        &running.iter().map(item).collect::<Vec<_>>(),
    )
}

pub fn build_templates(ctx: &Ctx) -> Answer {
    let bad = |text: String| fail(StatusCode::BAD_REQUEST, text);
    let body: BuildTemplatesRequest = ctx.json().unwrap_or_default();
    if body.templates.is_empty() {
        return Err(bad("templates array cannot be empty".into()));
    }
    let caller = ctx.caller()?;
    let mut all = status_of_all(&caller).map_err(failed("Unable to get template name array"))?;
    for name in &body.templates {
        if name != "all" && !all.iter().any(|t| t.name == *name) {
            return Err(fail(
                StatusCode::NOT_FOUND,
                format!("Template '{name}' not found"),
            ));
        }
    }
    all.retain(|t| !t.file.as_os_str().is_empty());
    let named = |t: &&TemplateStatus| body.templates.contains(&t.name);
    if let Some(t) = all
        .iter()
        .filter(named)
        .find(|t| is_evaluation_template(&t.file))
    {
        return Err(bad(format!("{}: {REFUSED}", t.name)));
    }
    let build_all = body.templates.iter().any(|t| t == "all");
    if !body.vars.is_empty() {
        template_vars::validate(&body.vars).map_err(|e| bad(e.to_string()))?;
        if build_all {
            let message = "variables can only be passed when building named templates, not 'all'";
            return Err(bad(message.into()));
        }
        let files: Vec<&Path> = all.iter().filter(named).map(|t| t.file.as_path()).collect();
        let missing = template_vars::undeclared(&body.vars, &files);
        let missing = missing.map_err(failed("Unable to read template variables"))?;
        if !missing.is_empty() {
            return Err(bad(format!(
                "variable(s) {} are not declared by the selected template(s)",
                missing.join(", ")
            )));
        }
    }
    all.retain(|t| !t.built && (build_all || named(&t)) && !is_evaluation_template(&t.file));
    // A template that was added just now has no record yet, and the log of the build refers to it
    if let Err(e) = sync_table(&ctx.app, &all) {
        tracing::error!("{e:#}");
    }
    let parallel = usize::try_from(body.parallel).unwrap_or(1).max(1);
    let queue: Vec<_> = all.into_iter().map(|t| (t.name, t.file)).collect();
    packer_builds::start(&ctx.app, &caller.user, &queue, parallel, &body.vars);
    ok(format!(
        "Template building started - this will take a while. Building {parallel} template(s) at a time."
    ))
}

/// The log of a build that runs, otherwise that of the last one.
pub fn get_packer_logs(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let id = ctx.query("logID");
    if !id.is_empty() {
        let log = log_history::running_template_log_by_id(&ctx.app, user.id(), id).ok_or_else(|| {
            fail(StatusCode::BAD_REQUEST, "The provided log history ID is not currently running. Follow mode is only supported for active template builds.")
        })?;
        return logs::send(ctx, &log);
    }
    let running = log_history::latest_running_template_log(&ctx.app, user.id());
    logs::send(
        ctx,
        &running.unwrap_or_else(|| user_path(&ctx.app, user, "packer.log")),
    )
}

pub fn abort_packer(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let error = |text| fail(StatusCode::INTERNAL_SERVER_ERROR, text);
    let name = user.proxmox_username();
    let Some(warnings) = packer_builds::abort(&ctx.app, user) else {
        return Err(error(format!("No packer processes found for user {name}")));
    };
    let mut lines = vec![format!("Packer process(es) aborted for user {name}")];
    lines.extend(warnings);
    ok(lines.join("\n"))
}

/// The only directory at the top of a tar file.
fn root_of_tar(file: &Path) -> anyhow::Result<Option<String>> {
    let mut roots = BTreeSet::new();
    let mut is_directory = false;
    for entry in tar::Archive::new(fs::File::open(file)?).entries()? {
        let entry = entry?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let name = name
            .strip_prefix("./")
            .unwrap_or(&name)
            .trim_start_matches('/');
        let (root, below) = name
            .split_once('/')
            .map_or((name, false), |(root, _)| (root, true));
        if !root.is_empty() {
            is_directory |= below || entry.header().entry_type().is_dir();
            roots.insert(root.to_owned());
        }
    }
    Ok(roots
        .pop_first()
        .filter(|_| roots.is_empty() && is_directory))
}

pub fn put_template_tar(ctx: &Ctx) -> Answer {
    let bad = |text: String| fail(StatusCode::BAD_REQUEST, text);
    let error = |text: String| fail(StatusCode::INTERNAL_SERVER_ERROR, text);
    if !ctx.header(CONTENT_TYPE).starts_with("multipart/form-data") {
        return Err(bad("request Content-Type isn't multipart/form-data".into()));
    }
    let form = ctx.form(1 << 30)?;
    let force = form.is("force");
    if !force && !["0", "f", "F", "false", "FALSE", "False"].contains(&form.value("force")) {
        return Err(bad("Invalid boolean value".into()));
    }
    let upload = form
        .file("file")
        .ok_or_else(|| bad("File retrieval failed".into()))?;
    let root =
        root_of_tar(upload.file.path()).map_err(|e| bad(format!("Invalid tar archive: {e}")))?;
    let root = root.filter(|r| r != "." && r != "..");
    let root = root.ok_or_else(|| bad("Tar must contain a single root directory".into()))?;
    if ["tmp", "packer_cache", "log-history"].contains(&root.as_str()) {
        return Err(bad(format!(
            "A template directory cannot be named '{root}'"
        )));
    }

    let caller = ctx.caller()?;
    let current = status_of_all(&caller).map_err(failed("Error getting template names"))?;
    let directory = user_path(&ctx.app, &caller.user, "packer").join(&root);
    let exists = directory.symlink_metadata().is_ok();
    if exists && !force {
        return Err(bad(
            "Template already exists, use --force to overwrite it".into()
        ));
    }
    // Next to the templates, not among them, so that nobody sees it before it is checked
    let home = user_path(&ctx.app, &caller.user, "");
    let staging = tempfile::Builder::new()
        .prefix(".template-upload-")
        .tempdir_in(home)?;
    extract_tar(
        upload.file.path(),
        staging.path(),
        ExtractOptions::default(),
    )
    .map_err(|e| error(format!("Error untaring file:{e:#}")))?;
    let new = staging.path().join(&root);
    let files = find_files(&new, &ENDINGS);
    let files = files.map_err(failed("Error finding *.pkr.hcl or *.pkr.json files"))?;
    let final_path = |file: &Path| {
        directory
            .join(file.strip_prefix(&new).unwrap_or(file))
            .display()
            .to_string()
    };
    let file = match &files[..] {
        [] => {
            return Err(error(
                "No packer file (*.pkr.hcl or *.pkr.json) found in the tar!".into(),
            ));
        }
        [file] => file,
        all => {
            let all: Vec<_> = all.iter().map(|f| final_path(f)).collect();
            return Err(error(format!(
                "More than one packer file (*.pkr.hcl or *.pkr.json) found in the tar: [{}]",
                all.join(" ")
            )));
        }
    };
    if is_evaluation_template(file) {
        return Err(bad(REFUSED.into()));
    }
    let name = name_from_hcl(file).map_err(|_| {
        let path = final_path(file);
        error(format!(
            "Error extracting template name from {path}: could not find template name in {path}"
        ))
    })?;
    // The names of templates are unique on the server. Only an own template can be replaced
    if let Some(old) = current.iter().rfind(|t| t.name == name) {
        if !force {
            let message = "The uploaded template name is already present on the server. Template names must be unique.";
            return Err(error(message.into()));
        }
        if !old.own {
            let path = match old.file.as_os_str() {
                file if file.is_empty() => String::new(),
                file => format!(" (path: {})", file.display()),
            };
            return Err(bad(format!(
                "'{name}' is a template that does not belong to you{path}"
            )));
        }
    }
    if exists {
        fs::remove_dir_all(&directory)?;
    }
    fs::create_dir_all(user_path(&ctx.app, &caller.user, "packer"))?;
    fs::rename(&new, &directory)?;
    ok("Successfully added template")
}

/// Deletes the VM of a template, and its files when the user added them.
pub fn delete_template(ctx: &Ctx) -> Answer {
    let name = ctx.param("templateName");
    let caller = ctx.caller()?;
    let all = status_of_all(&caller)?;
    let template = all.iter().find(|t| t.name == name);
    let missing = || {
        fail(
            StatusCode::NOT_FOUND,
            format!("Template '{name}' not found"),
        )
    };
    let template = template.ok_or_else(missing)?;
    let directory = template.file.parent();
    if directory.is_none() && !ctx.caller_is_admin() {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            format!(
                "'{name}' is a user template that belongs to another user and you are not an Admin (path: .)"
            ),
        ));
    }
    if template.built {
        let deleted = caller.proxmox().and_then(|p| delete_built(&p, name));
        deleted.map_err(|e| fail(StatusCode::CONFLICT, format!("{e:#}")))?;
    }
    match directory {
        Some(_) if !template.own => {
            return ok(format!(
                "Deleted the built template {name}. It comes with Lanista, so it stays in the list and you can build it again"
            ));
        }
        Some(directory) => {
            let what = format!("Error removing '{name}' (path: {})", directory.display());
            fs::remove_dir_all(directory).map_err(failed(&what))?;
            release_claims(&ctx.app, &["template"], name);
        }
        None => {} // only the VM is ours to delete
    }
    ok(format!("Template '{name}' removed"))
}

fn delete_built(proxmox: &Proxmox, name: &str) -> anyhow::Result<()> {
    let mut vms = proxmox.resources("vm")?;
    vms.retain(|vm| vm.template && vm.name == name);
    match &vms[..] {
        [] => bail!("template '{name}' not found in Proxmox"),
        [vm] => vms::destroy(proxmox, vm.vmid),
        [a, b, ..] => bail!(
            "more than one template is named '{name}' (VM {} and VM {}): remove one in Proxmox first",
            a.vmid,
            b.vmid
        ),
    }
}

/// The Packer files that come with Lanista.
#[cfg(test)]
pub fn shipped() -> Vec<PathBuf> {
    let packer = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lanista-server/packer");
    find_files(&packer, &ENDINGS).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::TestApp;
    use crate::models::LogEntry;
    use crate::proxmox::pretend::{self, Pretend};
    use axum::body::Body;
    use parking_lot::Mutex;
    use serde_json::{Value, json as object};
    use std::time::{Duration, Instant};

    /// Proxmox with these template VMs, which can be deleted.
    fn proxmox(names: &[&str]) -> Pretend {
        let vm = |(i, name): (usize, &&str)| object!({"type": "qemu", "template": 1, "vmid": 100 + i, "name": name, "node": "pve"});
        let vms: Vec<Value> = names.iter().enumerate().map(vm).collect();
        let vms = Mutex::new(vms);
        pretend::start(move |what, _| {
            let mut vms = vms.lock();
            if let Some(id) = what.strip_prefix("DELETE /nodes/pve/qemu/") {
                let id: i64 = id.split(['?', ' ']).next().unwrap().parse().unwrap();
                vms.retain(|vm| vm["vmid"] != id);
                return Ok(object!("UPID:pve:0:0:0:qmdestroy:100:root@pam:"));
            }
            Ok(if what.starts_with("GET /cluster/resources") {
                vms.clone().into()
            } else if what.ends_with("/content") {
                object!([])
            } else if what.ends_with("/upload") {
                object!("UPID:pve:0:0:0:imgcopy::root@pam:")
            } else {
                object!({"status": "stopped", "vmid": 100, "node": "pve"})
            })
        })
    }

    fn hcl(name: &str) -> String {
        format!(
            "variable \"vm_name\" {{\n  type = string\n  default = \"{name}\"\n}}\n\
             variable \"os\" {{\n  default = \"win11\"\n}}\nvariable \"disk\" {{\n  default = \"1\"\n}}\n"
        )
    }

    fn add(t: &TestApp, directory: &str, name: &str) -> PathBuf {
        let directory = t.path(directory).join(name);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(format!("{name}.pkr.hcl")), hcl(name)).unwrap();
        directory
    }

    fn setup(p: &Pretend) -> (TestApp, User, String) {
        let t = p.app("proxmox_node: pve\n");
        let (user, key) = t.user("AA", 2, false);
        add(&t, "packer", "global");
        fs::create_dir_all(t.path("users/aa/packer")).unwrap();
        (t, user, key)
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waited too long: {what}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The status and the text of the log of all builds, the oldest first.
    fn history(t: &TestApp) -> Vec<(String, String)> {
        let entries = LogEntry::select(&t.db, "1 ORDER BY rowid", &[]).unwrap();
        let text = |e: &LogEntry| {
            let file = t.db.file_path(e, "log");
            file.map_or(String::new(), |f| fs::read_to_string(f).unwrap())
        };
        entries
            .iter()
            .map(|e| (e.status().to_owned(), text(e)))
            .collect()
    }

    fn wait_for_end(t: &TestApp, builds: usize) -> Vec<(String, String)> {
        until("end of the builds", || {
            let all = history(t);
            all.len() == builds && all.iter().all(|(status, _)| status != "running")
        });
        history(t)
    }

    fn leftovers(t: &TestApp) -> usize {
        fs::read_dir(t.path("users/aa/packer/log-history"))
            .unwrap()
            .count()
    }

    #[test]
    fn operating_systems() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pkr.hcl");
        for (code, os) in [
            ("win11", "windows"),
            ("w2k19", "windows"),
            ("l26", "linux"),
            ("other", "other"),
            ("x", "other"),
        ] {
            fs::write(
                &file,
                format!("variable \"os\" {{\n type = string\n default = \"{code}\"\n}}"),
            )
            .unwrap();
            assert_eq!(os_from_hcl(&file), os);
        }
        assert_eq!(os_from_hcl(&dir.path().join("none")), "");
        assert_eq!(os_from_name("Win-x"), "windows");
        assert_eq!(os_from_name("macos-15"), "macos");
        assert_eq!(os_from_name("debian"), "linux");
    }

    #[test]
    fn roots_of_tars() {
        let root = |names: &[&str]| {
            let file = tempfile::NamedTempFile::new().unwrap();
            let mut tar = tar::Builder::new(file.reopen().unwrap());
            for name in names {
                let mut header = tar::Header::new_gnu();
                header.set_size(0);
                header.set_entry_type(if name.ends_with('/') {
                    tar::EntryType::Directory
                } else {
                    tar::EntryType::Regular
                });
                header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
                header.set_cksum();
                tar.append(&header, &[][..]).unwrap();
            }
            tar.finish().unwrap();
            root_of_tar(file.path()).unwrap()
        };
        assert_eq!(root(&["./a/", "a/b"]).as_deref(), Some("a"));
        assert_eq!(root(&["a/b", "a/c/d"]).as_deref(), Some("a"));
        assert_eq!(root(&["a/"]).as_deref(), Some("a"));
        assert_eq!(root(&["a"]), None);
        assert_eq!(root(&["a/b", "c/d"]), None);
        assert_eq!(root(&[]), None);
    }

    #[test]
    fn lists_templates() {
        let p = proxmox(&["global", "by-hand-win"]);
        let (t, user, key) = setup(&p);
        add(&t, "users/aa/packer", "own");
        fs::write(t.path("users/aa/packer/broken.pkr.hcl"), "variable {").unwrap();
        let (status, all) = t.call("GET", "/templates", &key, object!(null));
        assert_eq!(status, 200, "{all}");
        let item = |name: &str, built: bool, own: bool| {
            let status = if built { "built" } else { "not_built" };
            object!({"name": name, "built": built, "status": status, "os": "windows", "own": own})
        };
        assert_eq!(
            all,
            object!([
                item("global", true, false),
                item("own", false, true),
                item("by-hand-win", true, false)
            ])
        );
        let record = Template::find(&t.db, "name", "own").unwrap().unwrap();
        assert_eq!(
            (record.owner(), record.os(), record.shared()),
            (user.id(), "windows", true)
        );
        sync_at_start(&t).unwrap();
        assert_eq!(Template::all(&t.db).unwrap().len(), 3);
    }

    #[test]
    fn builds() {
        let p = proxmox(&[]);
        let (t, _, key) = setup(&p);
        let own = add(&t, "users/aa/packer", "own").join("own.pkr.hcl");
        fs::write(own, hcl("own") + "variable \"extra\" {}\n").unwrap();
        t.program("packer", "echo \"args: $*\"; echo \"token: $PROXMOX_TOKEN\"; for a; do case $a in -var-file=*) cat \"${a#*=}\";; esac; done\n\
                             case \"$*\" in *own*) echo bad; exit 3;; esac");
        let post = |body: Value| t.call("POST", "/templates", &key, body);
        for (status, body) in [
            (400, object!({})),
            (404, object!({"templates": ["none"]})),
            (400, object!({"templates": ["all"], "vars": {"disk": "2"}})),
            (
                400,
                object!({"templates": ["global"], "vars": {"nope": "2"}}),
            ),
            (
                400,
                object!({"templates": ["global"], "vars": {"vm_name": "2"}}),
            ),
        ] {
            assert_eq!(post(body.clone()).0, status, "{body}");
        }
        let (status, answer) =
            post(object!({"templates": ["global"], "vars": {"disk": "2"}, "parallel": -1}));
        assert_eq!(status, 200, "{answer}");
        assert!(
            answer["result"]
                .as_str()
                .unwrap()
                .ends_with("Building 1 template(s) at a time.")
        );
        let (status, log) = wait_for_end(&t, 1).remove(0);
        assert_eq!(status, "success");
        assert!(
            log.contains("disk = \"2\"")
                && log.contains("token: secret")
                && log.contains("Build complete!"),
            "{log}"
        );
        assert!(
            log.contains("-var lanista_nat_interface=vmbr1000 -var-file="),
            "{log}"
        );
        until("the queue is empty", || t.state::<Builds>().is_empty());
        assert_eq!(
            fs::read_to_string(t.path("users/aa/packer.log")).unwrap(),
            log
        );
        assert_eq!(
            (
                leftovers(&t),
                fs::read_dir(t.path("users/aa/packer/tmp/vars"))
                    .unwrap()
                    .count()
            ),
            (0, 0)
        );

        // One that fails does not stop the others
        let both = object!({"templates": ["global", "own"], "vars": {"extra": "1"}, "parallel": 5});
        assert_eq!(post(both).0, 200);
        let mut all = wait_for_end(&t, 3).split_off(1);
        all.sort();
        assert_eq!(
            (all[0].0.as_str(), all[1].0.as_str()),
            ("failure", "success")
        );
        assert!(all[0].1.contains("bad\nError: exit status 3") && !all[0].1.contains("complete"));
        // Each gets only the variables that it declares, and without one there is no file
        assert!(all[0].1.contains("extra = \"1\"") && !all[1].1.contains("-var-file"));
    }

    #[test]
    fn aborts() {
        let p = proxmox(&[]);
        let (t, _, key) = setup(&p);
        add(&t, "packer", "second");
        let pid = t.path("child");
        t.program(
            "packer",
            &format!("echo begin; sleep 60 & echo $! > {}; wait", pid.display()),
        );
        let build = || {
            assert_eq!(
                t.call("POST", "/templates", &key, object!({"templates": ["all"]}))
                    .0,
                200
            )
        };
        let abort = || t.call("POST", "/templates/abort", &key, object!(null)).0;
        assert_eq!(abort(), 500);
        for round in 1..=2 {
            let _ = fs::remove_file(&pid);
            build();
            build(); // is in the queue already
            until("the build runs", || {
                fs::read_to_string(&pid).is_ok_and(|p| p.ends_with('\n'))
            });
            let (_, running) = t.call("GET", "/templates/status", &key, object!(null));
            assert_eq!(running, object!([{"user": "aa", "template": "global"}]));
            let (_, all) = t.call("GET", "/templates", &key, object!(null));
            assert_eq!(
                (&all[0]["status"], &all[1]["status"]),
                (&object!("building"), &object!("not_built"))
            );
            let (_, log) = t.call("GET", "/templates/logs", &key, object!(null));
            assert!(
                log["result"].as_str().unwrap().starts_with("begin"),
                "{log}"
            );
            assert_eq!(abort(), 200);
            // The answer comes when everything is noted
            let all = history(&t);
            assert_eq!(all.len(), round, "the second template must not start");
            assert!(
                all.iter()
                    .all(|e| *e == ("aborted".into(), "begin\n".into())),
                "{all:?}"
            );
            let child = fs::read_to_string(&pid).unwrap();
            let gone = || {
                !fs::read_to_string(format!("/proc/{}/stat", child.trim()))
                    .is_ok_and(|s| !s.contains(") Z"))
            };
            until("the child of Packer is gone", gone);
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(history(&t).len(), 2);
        assert_eq!((leftovers(&t), t.state::<Builds>().is_empty()), (0, true));
        assert_eq!(
            fs::read_to_string(t.path("users/aa/packer.log")).unwrap(),
            "begin\n"
        );
        let entries = LogEntry::all(&t.db).unwrap();
        for entry in entries {
            let directory = t.db.file_path(&entry, "log").unwrap();
            assert_eq!(
                fs::read_dir(directory.parent().unwrap()).unwrap().count(),
                1
            );
        }
    }

    #[test]
    fn warns_about_vms_that_are_left() {
        // What a build makes has the name of the template, and is not a template yet
        let p = pretend::start(|_, _| {
            Ok(object!([
                {"type": "qemu", "template": 1, "vmid": 100, "name": "other", "node": "pve"},
                {"type": "qemu", "vmid": 101, "name": "global", "node": "pve"},
            ]))
        });
        let (t, _, key) = setup(&p);
        let build = || {
            t.call(
                "POST",
                "/templates",
                &key,
                object!({"templates": ["global"]}),
            )
            .0
        };
        let warning = "Warning: the build left the VM global (101) in Proxmox. Delete it there.";
        t.program("packer", "echo begin; exit 1");
        assert_eq!(build(), 200);
        let (status, log) = wait_for_end(&t, 1).remove(0);
        assert_eq!(status, "failure");
        assert!(log.contains(warning), "{log}");

        until("the queue is empty", || t.state::<Builds>().is_empty());
        t.program("packer", "echo again; sleep 60");
        assert_eq!(build(), 200);
        until("the build runs", || {
            t.call("GET", "/templates/logs", &key, object!(null)).1["result"]
                .as_str()
                .is_some_and(|log| log.starts_with("again"))
        });
        let (status, answer) = t.call("POST", "/templates/abort", &key, object!(null));
        assert_eq!(status, 200);
        let answer = answer["result"].as_str().unwrap();
        assert!(
            answer.contains("aborted for user aa\n") && answer.ends_with(warning),
            "{answer}"
        );
        let log = fs::read_to_string(t.path("users/aa/packer.log")).unwrap();
        assert!(log.starts_with("again") && log.contains(warning), "{log}");
    }

    #[test]
    fn makes_the_iso_of_windows_10() {
        let p = proxmox(&[]);
        let (t, _, key) = setup(&p);
        let sum = "ab".repeat(32);
        let mut text = hcl("windows") + "variable \"iso_file\" {\n  default = \"\"\n}\n";
        for (name, value) in [
            ("url", "https://example.org/a.esd"),
            ("sha256", &sum),
            ("edition", "Professional"),
        ] {
            text += &format!("variable \"windows_esd_{name}\" {{\n  default = \"{value}\"\n}}\n");
        }
        fs::write(add(&t, "packer", "windows").join("windows.pkr.hcl"), text).unwrap();
        t.program(
            "packer",
            "for a; do case $a in -var-file=*) cat \"${a#*=}\";; esac; done",
        );
        let build = || {
            t.call(
                "POST",
                "/templates",
                &key,
                object!({"templates": ["windows"]}),
            )
            .0
        };

        t.program("bash", "echo no space; exit 1");
        assert_eq!(build(), 200);
        let (status, log) = wait_for_end(&t, 1).remove(0);
        assert_eq!(status, "failure");
        assert!(
            log.ends_with("no space\nError: making the Windows ISO failed: exit status 1\n"),
            "{log}"
        );
        until("the queue is empty", || t.state::<Builds>().is_empty());

        t.program("bash", "echo \"iso $2 $3 $4\"; echo iso > \"$5\"");
        assert_eq!(build(), 200);
        let (status, log) = wait_for_end(&t, 2).remove(1);
        assert_eq!(status, "success", "{log}");
        assert!(
            log.contains(&format!("iso https://example.org/a.esd {sum} Professional")),
            "{log}"
        );
        assert!(
            log.contains("iso_file = \"local:iso/windows-professional-abababababab.iso\""),
            "{log}"
        );
        assert!(!t.path("users/aa/packer/tmp/windows-iso").exists());
    }

    #[test]
    fn uploads_and_deletes() {
        let p = proxmox(&["global", "by-hand", "new"]);
        let (t, _, key) = setup(&p);
        let (_, admin) = t.user("BB", 3, true);
        fs::create_dir_all(t.path("users/bb/packer")).unwrap();
        let put = |root: &str, files: &[(&str, String)], force: &str| {
            let mut tar = tar::Builder::new(Vec::new());
            for (name, text) in files {
                let mut header = tar::Header::new_gnu();
                header.set_size(text.len() as u64);
                header.set_mode(0o644);
                tar.append_data(&mut header, format!("{root}/{name}"), text.as_bytes())
                    .unwrap();
            }
            let mut body = format!("--B\r\nContent-Disposition: form-data; name=\"force\"\r\n\r\n{force}\r\n--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.tar\"\r\n\r\n").into_bytes();
            body.extend(tar.into_inner().unwrap());
            body.extend(b"\r\n--B--\r\n");
            let request = http::Request::put("/api/v2/templates").header("X-API-KEY", &key);
            let request = request.header(CONTENT_TYPE, "multipart/form-data; boundary=B");
            let (status, answer) = t.send(request.body(Body::from(body)).unwrap());
            (status.as_u16(), String::from_utf8(answer).unwrap())
        };
        let file = |name: &str| ("a.pkr.hcl", hcl(name));
        let directory = t.path("users/aa/packer/one");
        for (status, root, files, force, text) in [
            (400, "one", vec![file("one")], "maybe", "Invalid boolean"),
            (500, "one", vec![], "false", "single root"),
            (
                500,
                "one",
                vec![("x", String::new())],
                "false",
                "No packer file",
            ),
            (
                500,
                "one",
                vec![file("one"), ("b.pkr.hcl", hcl("b"))],
                "false",
                "one/a.pkr.hcl",
            ),
            (
                500,
                "one",
                vec![("a.pkr.hcl", "{".into())],
                "false",
                "Error extracting",
            ),
            (500, "one", vec![file("global")], "false", "must be unique"),
            (
                400,
                "one",
                vec![file("global")],
                "true",
                "does not belong to you (path:",
            ),
            (
                400,
                "one",
                vec![file("by-hand")],
                "true",
                "does not belong to you\"",
            ),
            (
                400,
                "one",
                vec![("a.pkr.hcl", hcl("e") + "x = \"SERVER_EVAL.iso\"")],
                "true",
                "evaluation",
            ),
            (400, "tmp", vec![file("one")], "true", "cannot be named"),
            (200, "one", vec![file("one")], "false", "Successfully"),
            (400, "one", vec![file("one")], "false", "use --force"),
            (
                500,
                "one",
                vec![("x", String::new())],
                "true",
                "No packer file",
            ),
        ] {
            let (got, answer) = put(root, &files, force);
            let status = if files.is_empty() { 400 } else { status };
            assert!(
                got == status && answer.contains(text),
                "{status} {text}: {got} {answer}"
            );
        }
        assert!(
            directory.join("a.pkr.hcl").is_file(),
            "a bad upload deleted the old template"
        );
        assert_eq!(
            put("one", &[file("one"), ("y", String::new())], "true").0,
            200
        );
        assert!(directory.join("y").is_file());
        assert_eq!(
            fs::read_dir(t.path("users/aa")).unwrap().count(),
            1,
            "something is left of the uploads"
        );

        let delete = |key: &str, name: &str| {
            t.call("DELETE", &format!("/template/{name}"), key, object!(null))
        };
        assert_eq!(delete(&key, "none").0, 404);
        assert_eq!(delete(&key, "by-hand").0, 400);
        assert_eq!(delete(&admin, "by-hand").0, 200);
        assert_eq!(delete(&key, "one").0, 200);
        assert!(!directory.exists());
        let (status, answer) = delete(&key, "global");
        assert!(
            status == 200 && answer.to_string().contains("comes with Lanista"),
            "{answer}"
        );
        assert!(t.path("packer/global").exists());
        assert_eq!(
            p.changes()
                .iter()
                .filter(|c| c.starts_with("DELETE"))
                .count(),
            2
        );
    }

    #[test]
    #[ignore = "prints a table to compare with Go"]
    fn print_shipped() {
        for file in shipped() {
            let vars = template_vars::declared(&file).unwrap();
            let vars: Vec<_> = vars.into_keys().collect();
            let name = file.file_name().unwrap().to_string_lossy();
            println!(
                "T {name} {} {} {}",
                name_from_hcl(&file).unwrap(),
                os_from_hcl(&file),
                vars.join(",")
            );
        }
    }
}
