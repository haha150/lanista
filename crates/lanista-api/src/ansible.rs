//! Runs Ansible.

use crate::app::App;
use crate::deploy_targets::Targets;
use crate::files;
use crate::http::Caller;
use crate::log_history::{self, LogOf};
use crate::models::{Range, Table};
use crate::range_config::{self, RangeConfig, insert_range_id};
use crate::{antisandbox, links, notifications, range_access, range_auth, sdn, sources, tailnets};
use anyhow::{Context, bail};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Instant;

const DEPLOYMENT: &str = "ansible/range-management/lanista.yml";

/// Ansible's default, and a check whether the other side still answers. Without it, a deployment waits forever for a
/// VM that lost its power or network in the middle of a task.
const SSH_ARGS: &str = "-C -o ControlMaster=auto -o ControlPersist=60s -o ServerAliveInterval=15 -o ServerAliveCountMax=8";

/// Ansible ended with an error. The output says why.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct AnsibleError {
    pub message: String,
    pub output: String,
}

/// An error before Ansible has started.
impl From<anyhow::Error> for AnsibleError {
    fn from(e: anyhow::Error) -> Self {
        Self {
            message: format!("{e:#}"),
            output: String::new(),
        }
    }
}

/// What to run. `Playbook::default()` is the whole deployment of the range of the caller.
#[derive(Clone, Debug, Default)]
pub struct Playbook {
    /// Empty: `ansible/range-management/lanista.yml`.
    pub playbooks: Vec<PathBuf>,
    pub extra_vars_files: Vec<PathBuf>,
    pub extra_vars: Map<String, Value>,
    pub tags: String,
    pub verbose: bool,
    pub limit: String,
    /// The full names of VMs that the deployment leaves alone.
    pub excluded: Vec<String>,
    /// Where the output goes. `None`: the `ansible.log` of the range.
    pub log_file: Option<PathBuf>,
}

/// Runs a playbook for the user and the range of the caller, and returns its output.
pub fn run_playbook(caller: &Caller, playbook: Playbook) -> Result<String, AnsibleError> {
    let app = &caller.app;
    let range = caller.range()?;
    let id = range.range_id();
    let is_root = caller.user.user_id() == "ROOT";
    let mut playbooks = playbook.playbooks;
    if playbooks.is_empty() {
        playbooks.push(app.path(DEPLOYMENT));
    }
    let is_deployment = playbooks.contains(&app.path(DEPLOYMENT));
    let config_path = range_config::path(app, id);

    let (default_node, nodes) = target_nodes(caller, range);
    let mut vars = range_vars(caller, range);
    vars.insert("wireguard_port".into(), app.config().wireguard_port.into());
    vars.insert("range_default_target_node".into(), default_node.into());
    vars.insert("vm_target_nodes".into(), json!(nodes));
    vars.insert("lanista_cluster_mode".into(), app.use_sdn().into());
    if is_deployment && let Ok(config) = std::fs::read(&config_path) {
        let tailnet = tailnets::deploy_vars(app, range, &config)
            .inspect_err(|e| tailnets::report_error(app, id, e))?;
        if !tailnet.is_empty() {
            vars.insert("lanista_tailnet".into(), tailnet.into());
        }
    }
    match links::router_links(app, range) {
        Ok(links) => drop(vars.insert("lanista_links".into(), links.into())),
        Err(e) => tracing::error!("range links for {id}: {e:#}"),
    }
    vars.extend(playbook.extra_vars);

    // ROOT has no range config and cannot use the dynamic inventory
    let config_path = (!is_root && config_path.is_file()).then_some(config_path);
    let (mut files, defaults) = config_vars(app, config_path.as_deref());
    if cert_auth_enabled(&defaults)? {
        let makes_keys = is_deployment
            && playbook
                .tags
                .split(',')
                .any(|t| matches!(t, "" | "all" | "bootstrap-auth"));
        let ready = if makes_keys {
            range_auth::ensure(app, id)
        } else {
            range_auth::machine_credentials_dir(app, id).map(drop)
        };
        ready.with_context(|| {
            format!("certificate authentication material unavailable for range {id}")
        })?;
    }
    files.extend(playbook.extra_vars_files.iter().map(|f| from_file(f)));
    let mut limit = playbook.limit;
    if is_deployment && !is_root {
        // Setting them up again would bring back what tells that they are VMs
        let hidden = antisandbox::hidden_vms(app, range)
            .context("unable to find out which VMs use anti-sandbox")?;
        let excluded = playbook.excluded;
        if limit.is_empty() && !(hidden.is_empty() && excluded.is_empty()) {
            vars.insert("lanista_limit_is_automatic".into(), true.into());
            limit = "all".into();
        }
        for vm in hidden.iter().chain(&excluded) {
            limit += &format!(",!{vm}");
        }
        if !hidden.is_empty() {
            vars.insert("lanista_hidden_vms".into(), hidden.into());
        }
        // Plays on localhost do not know the limit
        if !excluded.is_empty() {
            vars.insert("lanista_excluded_vms".into(), excluded.into());
        }
    }
    if !limit.is_empty() && !limit.contains("localhost") {
        limit += ",localhost";
    }

    let mut command = playbook_command(
        app,
        &Arguments {
            old_ansible: wants_old_ansible(&defaults),
            vars: &vars,
            files: &files,
            inventory: if is_root {
                "127.0.0.1".into()
            } else {
                app.path("ansible/range-management/dynamic-inventory")
            },
            limit: &limit,
            tags: &playbook.tags,
            verbose: playbook.verbose,
            playbooks: &playbooks,
        },
    );
    user_environment(&mut command, app, caller.user.proxmox_username());
    proxmox_environment(&mut command, app);
    if !is_root {
        files::run_as_service_user(&mut command)?;
    }
    let user = &caller.user;
    let secret = app
        .decrypt(user.proxmox_token_secret())
        .context("could not decrypt proxmox token secret")?;
    // To change who may use a range, Ansible must find routers of ranges the user has no access to
    let all_ranges = playbooks.contains(&app.path("ansible/range-management/range-access.yml"));
    command
        .env(
            "PROXMOX_USERNAME",
            format!("{}@{}", user.proxmox_username(), user.proxmox_realm()),
        )
        .env("PROXMOX_TOKEN", user.proxmox_token_id())
        .env("PROXMOX_SECRET", &secret)
        .env("LANISTA_RANGE_CONFIG", range_config::path(app, id))
        .env("LANISTA_RANGE_NUMBER", range.range_number().to_string())
        .env("LANISTA_RANGE_ID", id)
        .env("LANISTA_USER_IS_ADMIN", user.is_admin().to_string())
        .env("LANISTA_RETURN_ALL_RANGES", all_ranges.to_string());

    make_roles_placeholder(app, id);
    let log = playbook.log_file.unwrap_or_else(|| {
        app.path(if is_root {
            "install/ansible.log".into()
        } else {
            format!("ranges/{id}/ansible.log")
        })
    });
    let start = Instant::now();
    let result = run_with_log(app, command, &log, &secret);
    if is_deployment {
        let output = match &result {
            Ok(output) => output,
            Err(e) => &e.output,
        };
        notifications::deployment_finished(app, id, result.is_ok(), output, start.elapsed());
    }
    result
}

/// Runs the deployment of the range of the caller, and writes its result to the range and to the history of logs.
pub fn run_range_management(
    caller: &Caller,
    tags: &str,
    verbose: bool,
    only_roles: &[String],
    targets: Targets,
) -> Result<String, AnsibleError> {
    let app = &caller.app;
    let range = caller.range()?;
    let only_roles: Vec<_> = only_roles.iter().filter(|r| !r.is_empty()).collect();
    let mut extra_vars = Map::new();
    // With an empty list the playbook would run no role at all
    if !only_roles.is_empty() {
        extra_vars.insert("only_roles".into(), json!(only_roles));
    }
    let log = app.path(format!("ranges/{}/ansible.log", range.range_id()));
    let start = Utc::now();
    let of = LogOf {
        user_id: caller.user.id(),
        range_id: range.id(),
        template: "",
    };
    let log_id = log_history::start(app, of, &log, start);
    let playbook = Playbook {
        extra_vars,
        tags: tags.into(),
        verbose,
        limit: targets.limit,
        excluded: targets.excluded,
        ..Playbook::default()
    };
    // A mistake in our code must not leave a range that is being deployed forever
    let result = catch_unwind(AssertUnwindSafe(|| {
        let now = Range::by_id(&app.db, range.id()).context("cannot read the range")?;
        if now.is_none_or(|r| r.range_state() == "ABORTED") {
            return Err(anyhow::anyhow!("aborted before it started").into());
        }
        let output = run_playbook(caller, playbook)?;
        if let Ok(config) = std::fs::read(range_config::path(app, range.range_id())) {
            tailnets::tidy(app, range, &config);
        }
        Ok(output)
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("internal error, see the log of the server").into()));

    let saved = save_state(app, range, result.is_ok());
    let status = saved.as_ref().map_or("failure", |s| *s);
    if log_id.is_empty() {
        log_history::save(app, of, status, &log, start);
    } else {
        log_history::finish(app, &log_id, status, &log, Utc::now());
    }
    saved.context("error saving range")?;
    result
}

/// Writes the end of a deployment into the range, unless somebody aborted it. Returns the status for the history.
fn save_state(app: &App, range: &Range, success: bool) -> anyhow::Result<&'static str> {
    app.db.transaction(|db| {
        let mut range = Range::by_id(db, range.id())?.context("the range is gone")?;
        if range.range_state() == "ABORTED" {
            return Ok("aborted");
        }
        range.set("rangeState", if success { "SUCCESS" } else { "ERROR" });
        db.save(&mut range)?;
        Ok(if success { "success" } else { "failure" })
    })
}

/// Runs one tag of a playbook in `ansible/range-management`.
pub fn run_with_tag(
    caller: &Caller,
    playbook: &str,
    tag: &str,
    verbose: bool,
) -> Result<String, AnsibleError> {
    let playbook = Playbook {
        playbooks: vec![
            caller
                .app
                .path(format!("ansible/range-management/{playbook}")),
        ],
        tags: tag.into(),
        verbose,
        ..Playbook::default()
    };
    run_playbook(caller, playbook)
}

/// `extra_vars`: username, user_id, user_number, proxmox_public_ip, user_is_admin, proxmox_password.
pub fn run_add_user(app: &App, extra_vars: Map<String, Value>) -> Result<String, AnsibleError> {
    run_user_management(app, "ansible/user-management/add-user.yml", &extra_vars)
}

pub fn run_delete_user(app: &App, extra_vars: Map<String, Value>) -> Result<String, AnsibleError> {
    run_user_management(app, "ansible/user-management/del-user.yml", &extra_vars)
}

/// Runs a playbook that needs no range and no user.
fn run_user_management(
    app: &App,
    playbook: &str,
    vars: &Map<String, Value>,
) -> Result<String, AnsibleError> {
    // In a file that only we can read: everybody can see the arguments of a process, and there is a password in them
    let mut private = tempfile::NamedTempFile::new().context("cannot write the variables")?;
    serde_json::to_writer(&mut private, vars).context("cannot write the variables")?;
    private.flush().context("cannot write the variables")?;
    let files = [
        from_file(&app.path("config.yml")),
        from_file(&app.path("ansible/server-config.yml")),
        from_file(private.path()),
    ];
    let arguments = Arguments {
        old_ansible: false,
        vars: &Map::new(),
        files: &files,
        inventory: "127.0.0.1".into(),
        limit: "",
        tags: "",
        verbose: false,
        playbooks: &[app.path(playbook)],
    };
    let mut command = playbook_command(app, &arguments);
    // Root runs this, so it must not take plugins from a folder that the main service writes to
    command.env("ANSIBLE_HOME", app.path("users/root/.ansible"));
    proxmox_environment(&mut command, app);
    run_with_log(app, command, &app.path("install/ansible.log"), "")
}

/// Runs a local playbook on `.tmp-range-config.yml`, a config that is not the one of the range yet. No log.
pub fn run_on_new_config(caller: &Caller, playbook: &Path) -> Result<String, AnsibleError> {
    let app = &caller.app;
    let range = caller.range()?;
    let config = app.path(format!("ranges/{}/.tmp-range-config.yml", range.range_id()));
    let (files, defaults) = config_vars(app, Some(&config));
    let arguments = Arguments {
        old_ansible: wants_old_ansible(&defaults),
        vars: &range_vars(caller, range),
        files: &files,
        inventory: "127.0.0.1".into(),
        limit: "",
        tags: "",
        verbose: false,
        playbooks: &[playbook.to_owned()],
    };
    let mut command = playbook_command(app, &arguments);
    user_environment(&mut command, app, caller.user.proxmox_username());
    files::run_as_service_user(&mut command)?;
    execute(command, None, "")
}

fn range_vars(caller: &Caller, range: &Range) -> Map<String, Value> {
    // Every deployment gets these: the router may be a new one that knows nobody yet
    let users = range_access::range_users(&caller.app, range.range_number()).unwrap_or_else(|e| {
        tracing::error!("cannot read the users of {}: {e:#}", range.range_id());
        Vec::new()
    });
    let vars = [
        ("username", caller.user.proxmox_username().into()),
        ("range_id", range.range_id().into()),
        ("range_second_octet", range.range_number().into()),
        ("access_grants_array", json!(users)),
        ("lanista_testing_enabled", range.testing_enabled().into()),
    ];
    vars.map(|(k, v): (&str, Value)| (k.to_owned(), v))
        .into_iter()
        .collect()
}

struct Arguments<'a> {
    /// `defaults.ansible_version` of the range.
    old_ansible: bool,
    vars: &'a Map<String, Value>,
    /// `@file` or JSON. Later ones count more than earlier ones and `vars`.
    files: &'a [String],
    inventory: PathBuf,
    limit: &'a str,
    tags: &'a str,
    verbose: bool,
    playbooks: &'a [PathBuf],
}

fn playbook_command(app: &App, arguments: &Arguments<'_>) -> Command {
    let mut command = match std::env::var("LANISTA_ANSIBLE_BINARY") {
        Ok(binary) if !binary.is_empty() => other_ansible(app, &binary),
        _ => app.command("ansible-playbook"),
    };
    if arguments.old_ansible {
        lanista_core::ansible::use_from_system(&mut command);
    }
    if !arguments.vars.is_empty() {
        command
            .arg("--extra-vars")
            .arg(json!(arguments.vars).to_string());
    }
    for file in arguments.files {
        command.args(["--extra-vars", file]);
    }
    command.arg("--inventory").arg(&arguments.inventory);
    for (option, value) in [("--limit", arguments.limit), ("--tags", arguments.tags)] {
        if !value.is_empty() {
            command.args([option, value]);
        }
    }
    if arguments.verbose {
        command.arg("-vvvv");
    }
    command
        .args(["--connection", "local"])
        .args(arguments.playbooks)
        .env("ANSIBLE_NOCOLOR", "true")
        .env("ANSIBLE_STDOUT_CALLBACK", "default");
    command
}

/// The ansible-playbook of LANISTA_ANSIBLE_BINARY. The programs it starts must be of the same installation.
fn other_ansible(app: &App, binary: &str) -> Command {
    let mut command = app.command(binary);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let resolved = if binary.contains('/') {
        Some(PathBuf::from(binary))
    } else {
        std::env::split_paths(&path)
            .map(|d| d.join(binary))
            .find(|p| p.is_file())
    };
    let directory = resolved
        .and_then(|p| std::path::absolute(p).ok())
        .and_then(|p| p.parent().map(Path::to_owned));
    if let Some(directory) = directory
        && let Ok(path) =
            std::env::join_paths(std::iter::once(directory).chain(std::env::split_paths(&path)))
    {
        command.env("PATH", path);
    }
    command
}

fn user_environment(command: &mut Command, app: &App, proxmox_username: &str) {
    let home = app.path(format!("users/{proxmox_username}/.ansible"));
    command
        .env("ANSIBLE_SSH_ARGS", SSH_ARGS)
        .env("ANSIBLE_SSH_CONTROL_PATH_DIR", home.join("cp"));
    galaxy_environment(command, app, proxmox_username);
}

fn galaxy_environment(command: &mut Command, app: &App, proxmox_username: &str) {
    let home = app.path(format!("users/{proxmox_username}/.ansible"));
    command
        .env("ANSIBLE_HOME", home)
        .env(
            "ANSIBLE_ROLES_PATH",
            roles_search_path(app, proxmox_username),
        )
        .env(
            "ANSIBLE_COLLECTIONS_PATH",
            collections_search_path(app, proxmox_username),
        );
}

fn proxmox_environment(command: &mut Command, app: &App) {
    let config = app.config();
    command
        .env("PROXMOX_NODE", &config.proxmox_node)
        .env(
            "PROXMOX_INVALID_CERT",
            config.proxmox_invalid_cert.to_string(),
        )
        .env("PROXMOX_URL", &config.proxmox_url)
        .env("PROXMOX_HOSTNAME", &config.proxmox_hostname);
}

/// Runs a command with its output in a log file, which is empty at the start. `secret` is left out of both: everybody with
/// access to a range can read its log.
fn run_with_log(
    app: &App,
    command: Command,
    path: &Path,
    secret: &str,
) -> Result<String, AnsibleError> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o660)
        .open(path)
        .map_err(|e| AnsibleError {
            message: format!("failed to open ansible log file: {e}"),
            output: "Failed to open ansible log file".into(),
        })?;
    let result = execute(command, Some(log), secret);
    give_to_service(app, path);
    result
}

/// Both services write to these files.
fn give_to_service(app: &App, path: &Path) {
    if app.is_root
        && let Err(e) = files::chown(path, files::SERVICE_USER)
    {
        tracing::error!("{e:#}");
    }
}

/// Runs a command until its end and until nobody writes to its output any more. Returns normal output and errors as one
/// text.
pub fn run_command(command: Command, log: Option<File>) -> anyhow::Result<(ExitStatus, String)> {
    run_command_without(command, log, "")
}

/// `run_command` with `***` instead of a secret.
fn run_command_without(
    mut command: Command,
    mut log: Option<File>,
    secret: &str,
) -> anyhow::Result<(ExitStatus, String)> {
    let program = command.get_program().to_string_lossy().into_owned();
    // One pipe for both, so that errors stay where they belong in the text
    let (mut reader, writer) = std::io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0);
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot start {program}"))?;
    drop(command); // closes our end of the pipe
    let (mut output, mut buffer) = (Vec::new(), [0; 1 << 14]);
    let mut waiting = Vec::new();
    loop {
        let n = match reader.read(&mut buffer) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            n => n?,
        };
        waiting.extend_from_slice(&buffer[..n]);
        // Whole lines, because a secret can be in two parts
        let end = match waiting.iter().rposition(|b| *b == b'\n') {
            _ if n == 0 || secret.is_empty() => waiting.len(),
            Some(last) => last + 1,
            None => 0,
        };
        let mut part: Vec<u8> = waiting.drain(..end).collect();
        if !secret.is_empty() {
            part = without(&part, secret.as_bytes());
        }
        if n == 0 && part.is_empty() {
            break;
        }
        output.extend_from_slice(&part);
        if let Some(file) = &mut log
            && let Err(e) = file.write_all(&part)
        {
            // Ansible must go on, even when the disk is full
            tracing::error!("cannot write the log of Ansible: {e}");
            log = None;
        }
    }
    Ok((child.wait()?, String::from_utf8_lossy(&output).into_owned()))
}

fn without(text: &[u8], secret: &[u8]) -> Vec<u8> {
    let (mut out, mut rest) = (Vec::with_capacity(text.len()), text);
    while let Some(at) = rest.windows(secret.len()).position(|w| w == secret) {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(b"***");
        rest = &rest[at + secret.len()..];
    }
    out.extend_from_slice(rest);
    out
}

/// Runs ansible-playbook.
fn execute(command: Command, log: Option<File>, secret: &str) -> Result<String, AnsibleError> {
    let (status, output) = run_command_without(command, log, secret)?;
    if status.success() {
        return Ok(output);
    }
    let reason = match status.code() {
        Some(1) => "general error",
        Some(2) => "one or more host failed",
        Some(3) => "one or more host unreachable",
        Some(4) => "parser error",
        Some(5) => "bad or incomplete options",
        Some(99) => "user interrupted execution",
        Some(250) => "unexpected error",
        _ => "stopped",
    };
    // Not the command and its environment: there are secrets in it
    Err(AnsibleError {
        message: format!("ansible-playbook error: {reason} ({status})"),
        output,
    })
}

/// The deployment includes this file, so there must be one.
fn make_roles_placeholder(app: &App, range_id: &str) {
    let path = app.path(format!("ranges/{range_id}/user-defined-roles.yml"));
    if path.is_file() {
        return;
    }
    let text = r#"- name: Run debug task on localhost
  tags: [user-defined-roles]
  hosts: localhost
  gather_facts: false
  tasks:
    - name: No user-defined roles to run
      ansible.builtin.debug:
        msg: "No user-defined roles to run""#;
    if let Err(e) = crate::logs::write(&path, text) {
        tracing::error!("cannot write {}: {e}", path.display());
    }
    give_to_service(app, &path);
}

/// The value of ANSIBLE_COLLECTIONS_PATH for a user.
pub fn collections_search_path(app: &App, proxmox_username: &str) -> String {
    // The first match wins: the own copy of a user before the one for all
    let own = sources::user_collections_path(app, proxmox_username);
    let global = sources::global_collections_path(app);
    format!("{}:{}", own.display(), global.display())
}

/// The value of ANSIBLE_ROLES_PATH for a user.
pub fn roles_search_path(app: &App, proxmox_username: &str) -> String {
    let own = sources::user_roles_path(app, proxmox_username);
    let global = sources::global_roles_path(app);
    format!("{}:{}", own.display(), global.display())
}

fn from_file(path: &Path) -> String {
    format!("@{}", path.display())
}

/// The variables of the server and of a range config. A range config that has only some `defaults` would replace all of
/// the server's, so the merged ones come last.
fn config_vars(app: &App, range_config: Option<&Path>) -> (Vec<String>, Map<String, Value>) {
    let server_config = app.path("ansible/server-config.yml");
    let mut files = vec![
        from_file(&app.path("config.yml")),
        from_file(&server_config),
    ];
    files.extend(range_config.map(from_file));
    let defaults = merged_defaults(&server_config, range_config.unwrap_or(Path::new("")));
    files.push(json!({"defaults": defaults}).to_string());
    (files, defaults)
}

/// The defaults of the server config with those of the range config over them.
pub fn merged_defaults(server_config: &Path, range_config: &Path) -> Map<String, Value> {
    let read = |path: &Path| -> anyhow::Result<Option<Map<String, Value>>> {
        let config = range_config::parse(&std::fs::read(path)?)?;
        Ok(config.get("defaults").and_then(Value::as_object).cloned())
    };
    let mut merged = Map::new();
    for path in [server_config, range_config] {
        if path == range_config && !path.is_file() {
            continue;
        }
        match read(path) {
            Ok(defaults) => merged.extend(defaults.unwrap_or_default()),
            Err(e) => {
                tracing::debug!("no defaults from {}: {e:#}", path.display());
                break;
            }
        }
    }
    merged
}

/// `defaults.ansible_version: "2.18"`, also without the quotes.
fn wants_old_ansible(defaults: &Map<String, Value>) -> bool {
    match defaults.get("ansible_version") {
        Some(Value::String(version)) => version == "2.18",
        Some(Value::Number(version)) => version.as_f64() == Some(2.18),
        _ => false,
    }
}

pub fn cert_auth_enabled(defaults: &Map<String, Value>) -> anyhow::Result<bool> {
    match defaults.get("use_cert_auth") {
        None => Ok(false),
        Some(Value::Bool(yes)) => Ok(*yes),
        Some(_) => bail!("defaults.use_cert_auth must be a boolean"),
    }
}

pub fn role_exists(caller: &Caller, role: &str) -> anyhow::Result<bool> {
    InstalledNames::new(caller).has_role(role)
}

/// Asks ansible-galaxy once what is installed for a user. Use this to check several roles: each question takes a
/// second.
pub struct InstalledNames<'a> {
    caller: &'a Caller,
    roles: Mutex<Option<Vec<String>>>,
    collections: Mutex<Option<Vec<String>>>,
}

impl<'a> InstalledNames<'a> {
    pub fn new(caller: &'a Caller) -> Self {
        Self {
            caller,
            roles: Mutex::new(None),
            collections: Mutex::new(None),
        }
    }

    /// A role in a collection (`namespace.collection.role`) counts as there when the collection is: ansible-galaxy
    /// cannot list these roles.
    pub fn has_role(&self, role: &str) -> anyhow::Result<bool> {
        type Reader = fn(&str) -> anyhow::Result<Vec<String>>;
        let (known, name, arguments, read): (_, _, &[&str], Reader) =
            match role.split('.').collect::<Vec<_>>()[..] {
                [namespace, collection, _] => (
                    &self.collections,
                    format!("{namespace}.{collection}"),
                    &["collection", "list", "--format", "json"],
                    collections_from_list,
                ),
                _ => (
                    &self.roles,
                    role.to_owned(),
                    &["role", "list"],
                    roles_from_list,
                ),
            };
        let mut known = known.lock();
        if known.is_none() {
            let output = self
                .list(arguments)
                .with_context(|| format!("unable to get the ansible {}s", arguments[0]))?;
            *known = Some(read(&output)?);
        }
        Ok(known.as_ref().is_some_and(|k| k.contains(&name)))
    }

    fn list(&self, arguments: &[&str]) -> anyhow::Result<String> {
        let app = &self.caller.app;
        let mut command = app.command("ansible-galaxy");
        galaxy_environment(&mut command, app, self.caller.user.proxmox_username());
        let output = command
            .args(arguments)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        anyhow::ensure!(output.status.success(), "{}", output.status);
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

/// Reads `- name, version` lines.
fn roles_from_list(output: &str) -> anyhow::Result<Vec<String>> {
    let lines = output.lines().filter_map(|l| l.strip_prefix("- "));
    Ok(lines
        .filter_map(|l| Some(l.split_once(", ")?.0.trim().to_owned()))
        .collect())
}

/// The collections of the user and of all users, without those that are part of Ansible.
fn collections_from_list(output: &str) -> anyhow::Result<Vec<String>> {
    let paths: HashMap<String, Map<String, Value>> =
        serde_json::from_str(output).context("Unable to parse ansible collections JSON")?;
    Ok(paths
        .into_iter()
        .filter(|(path, _)| path.contains(".ansible") || path.contains("global-collections"))
        .flat_map(|(_, collections)| collections.into_iter().map(|(name, _)| name))
        .collect())
}

/// On which node of the cluster new VMs go: the default, and for each VM. A VM that exists stays where it is; then its
/// `target_node` counts, then that of the range, then the node with the most free resources.
fn target_nodes(caller: &Caller, range: &Range) -> (String, HashMap<String, String>) {
    let app = &caller.app;
    let id = range.range_id();
    let configured = app.config().proxmox_node.clone();
    let config = match RangeConfig::of(app, id) {
        Ok(config) => config,
        Err(e) => {
            tracing::debug!("no target nodes for {id}: {e:#}");
            return (configured, HashMap::new());
        }
    };
    let mut wanted: Vec<(String, &str)> = config
        .lanista
        .iter()
        .map(|vm| (insert_range_id(&vm.vm_name, id), vm.target_node.as_str()))
        .collect();
    let router = config.router.as_ref();
    if !app.use_sdn() {
        wanted.extend(router.map(|r| (insert_range_id(&r.vm_name, id), "")));
        let nodes = wanted
            .into_iter()
            .map(|(vm, _)| (vm, configured.clone()))
            .collect();
        return (configured, nodes);
    }

    if let Ok(name) = range_config::router_vm_name(app, range)
        && !name.is_empty()
    {
        wanted.push((name, router.map_or("", |r| r.target_node.as_str())));
    }
    let mut default = config.defaults.target_node.clone();
    if default.is_empty() {
        default = sdn::select_optimal_node(app).unwrap_or(configured);
    }
    let vms = caller
        .proxmox()
        .and_then(|p| Ok(p.resources("vm")?))
        .unwrap_or_else(|e| {
            tracing::error!("cannot read the VMs of the cluster: {e:#}");
            Vec::new()
        });
    let nodes = wanted
        .into_iter()
        .map(|(name, target)| {
            let current = vms.iter().find(|vm| vm.name == name).map(|vm| &*vm.node);
            let node = current
                .into_iter()
                .chain([target, &default])
                .find(|n| !n.is_empty())
                .unwrap_or("");
            tracing::debug!("VM {name} of range {id} goes to node {node}");
            (name, node.to_owned())
        })
        .collect();
    (default, nodes)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GalaxyArtifact {
    Role,
    Collection,
}

/// `ansible-galaxy … install`. `base` are options, `target` is what to install, `scope_path` is where to: empty for the
/// directory of the user. `ansible_home` may be empty, but then ansible-galaxy uses /home, which the service cannot
/// write to. Set the working directory where it matters (tar files, `-r`).
pub fn galaxy_install_command(
    app: &App,
    artifact: GalaxyArtifact,
    base: &[String],
    target: &[String],
    force: bool,
    scope_path: &str,
    ansible_home: &str,
) -> Command {
    let mut command = app.command("ansible-galaxy");
    command.args(base).args(target).stdin(Stdio::null());
    if force {
        command.arg("-f");
    }
    if !ansible_home.is_empty() {
        command.env("ANSIBLE_HOME", ansible_home);
    }
    if !scope_path.is_empty() {
        match artifact {
            GalaxyArtifact::Role => command.args(["--roles-path", scope_path]),
            // Also in the environment, or it warns that nobody will find the collection there
            GalaxyArtifact::Collection => command
                .args(["--collections-path", scope_path])
                .env("ANSIBLE_COLLECTIONS_PATH", scope_path),
        };
    }
    command
}

/// Did ansible-galaxy do nothing, because the role is there already? It ends without an error then. An installation
/// that worked can have warnings too, so only output without a line about success counts. The role that was asked for
/// is installed before its dependencies, so any such line will do.
pub fn galaxy_role_install_skipped(output: &str) -> bool {
    output.contains("[WARNING]") && !output.contains(" was installed successfully")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also when it comes in two parts.
    #[test]
    fn hides_the_secret() {
        let mut command = Command::new("sh");
        command.args([
            "-c",
            "printf 'a SEC'; sleep 0.2; printf 'RET b\\nSECRETSECRET'",
        ]);
        let log = tempfile::NamedTempFile::new().unwrap();
        let (_, output) =
            run_command_without(command, Some(log.reopen().unwrap()), "SECRET").unwrap();
        assert_eq!(output, "a *** b\n******");
        assert_eq!(std::fs::read_to_string(log.path()).unwrap(), output);
    }
    use crate::app::testing;

    fn arguments(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn variable(command: &Command, name: &str) -> Option<String> {
        let (_, value) = command.get_envs().find(|(n, _)| *n == name)?;
        Some(value?.to_string_lossy().into_owned())
    }

    #[test]
    fn command_line() {
        let t = testing::app("");
        let vars = json!({"a": {"b": [1]}});
        let mut arguments_of = Arguments {
            old_ansible: false,
            vars: vars.as_object().unwrap(),
            files: &["@/x.yml".into()],
            inventory: "127.0.0.1".into(),
            limit: "vm,localhost",
            tags: "one,two",
            verbose: true,
            playbooks: &["/p.yml".into()],
        };
        let command = playbook_command(&t.app, &arguments_of);
        assert_eq!(
            arguments(&command).join(" "),
            "--extra-vars {\"a\":{\"b\":[1]}} --extra-vars @/x.yml --inventory 127.0.0.1 --limit vm,localhost \
             --tags one,two -vvvv --connection local /p.yml"
        );
        (arguments_of.limit, arguments_of.tags, arguments_of.verbose) = ("", "", false);
        let command = arguments(&playbook_command(&t.app, &arguments_of));
        assert_eq!(
            command[4..],
            [
                "--inventory",
                "127.0.0.1",
                "--connection",
                "local",
                "/p.yml"
            ]
        );
    }

    #[test]
    fn a_range_can_use_the_old_ansible() {
        for (config, old) in [
            ("{ansible_version: '2.18'}", true),
            ("{ansible_version: 2.18}", true),
            ("{timezone: UTC}", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("range-config.yml");
            std::fs::write(&file, format!("defaults: {config}")).unwrap();
            let server = dir.path().join("server-config.yml");
            std::fs::write(&server, "defaults: {}").unwrap();
            let defaults = merged_defaults(&server, &file);
            assert_eq!(wants_old_ansible(&defaults), old, "{config}");
        }
    }

    #[test]
    fn other_binary() {
        let t = testing::app("");
        let command = other_ansible(&t.app, "/opt/ansible/bin/ansible-playbook");
        assert!(
            variable(&command, "PATH")
                .unwrap()
                .starts_with("/opt/ansible/bin:")
        );
    }

    #[test]
    fn runs_and_logs() {
        let t = testing::app("proxmox_node: pve9");
        std::fs::create_dir_all(t.app.path("install")).unwrap();
        let log = t.app.path("install/ansible.log");
        std::fs::write(&log, "old").unwrap();
        t.program(
            "ansible-playbook",
            "echo \"$PROXMOX_NODE $ANSIBLE_NOCOLOR $ANSIBLE_HOME\"; echo problem >&2; exit $CODE",
        );
        let output = run_add_user(&t.app, Map::new()).unwrap();
        let home = t.app.path("users/root/.ansible");
        assert_eq!(output, format!("pve9 true {}\nproblem\n", home.display()));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), output);

        t.program("ansible-playbook", "echo oh; exit 2");
        let error = run_delete_user(&t.app, Map::new()).unwrap_err();
        assert_eq!(error.output, "oh\n");
        assert_eq!(
            error.to_string(),
            "ansible-playbook error: one or more host failed (exit status: 2)"
        );
    }

    #[test]
    fn galaxy() {
        let t = testing::app("");
        let command = galaxy_install_command(
            &t.app,
            GalaxyArtifact::Collection,
            &["collection".into(), "install".into()],
            &["a.b".into()],
            true,
            "/scope",
            "/home/x",
        );
        assert_eq!(
            arguments(&command).join(" "),
            "collection install a.b -f --collections-path /scope"
        );
        assert_eq!(variable(&command, "ANSIBLE_HOME").unwrap(), "/home/x");
        assert_eq!(
            variable(&command, "ANSIBLE_COLLECTIONS_PATH").unwrap(),
            "/scope"
        );
        assert!(galaxy_role_install_skipped(
            "[WARNING]: is already installed"
        ));
        assert!(!galaxy_role_install_skipped(
            "[WARNING]: x\n- a (1) was installed successfully"
        ));

        let roles = roles_from_list("# /x\n- one, 1.0\n- two.three, (unknown version)\n").unwrap();
        assert_eq!(roles, ["one", "two.three"]);
        let list =
            r#"{"/usr/lib/x": {"p.q": {}}, "/u/.ansible/collections": {"a.b": {"version": "1"}}}"#;
        assert_eq!(collections_from_list(list).unwrap(), ["a.b"]);
    }

    /// What Ansible itself makes of the files with defaults.
    #[test]
    fn defaults() {
        let t = testing::app("");
        let server = json!({
            "ad_domain_admin": "serveradmin", "timezone": "America/New_York", "snapshot_with_RAM": true,
            "stale_hours": 7, "use_cert_auth": true
        });
        let write = |path: &str, value: Value| {
            std::fs::write(t.app.path(path), value.to_string()).unwrap();
        };
        std::fs::create_dir(t.app.path("ansible")).unwrap();
        write("config.yml", json!({"precedence": "config"}));
        write("ansible/server-config.yml", json!({"defaults": server}));
        let ansible = Path::new("/usr/bin/ansible-inventory");
        for (case, defaults, caller_file) in [
            ("some", Some(json!({"timezone": "Europe/Zurich"})), false),
            ("empty", Some(json!({})), false),
            ("omitted", None, false),
            ("no config", None, false),
            (
                "false",
                Some(json!({"snapshot_with_RAM": false, "stale_hours": 0})),
                false,
            ),
            ("no cert auth", Some(json!({"use_cert_auth": false})), false),
            ("caller", Some(json!({"timezone": "Europe/Zurich"})), true),
        ] {
            let has_config = case != "no config";
            let mut config = json!({"precedence": "range"});
            if let Some(defaults) = &defaults {
                config["defaults"] = defaults.clone();
            }
            write("range-config.yml", config);
            let range_config = t.app.path("range-config.yml");
            let (mut files, merged) = config_vars(&t.app, has_config.then_some(&*range_config));
            let mut expected = server.as_object().unwrap().clone();
            expected.extend(
                defaults
                    .and_then(|d| d.as_object().cloned())
                    .unwrap_or_default(),
            );
            assert_eq!(merged, expected, "{case}");
            assert_eq!(cert_auth_enabled(&merged).unwrap(), case != "no cert auth");
            if caller_file {
                expected = json!({"timezone": "Pacific/Auckland"})
                    .as_object()
                    .unwrap()
                    .clone();
                write("caller.yml", json!({"defaults": expected}));
                files.push(from_file(&t.app.path("caller.yml")));
            }
            if !ansible.exists() {
                continue;
            }
            let mut command = Command::new(ansible);
            command.args(["--extra-vars", r#"{"precedence": "inline"}"#]);
            for file in &files {
                command.args(["--extra-vars", file]);
            }
            let output = command
                .args(["-i", "localhost,", "--host", "localhost"])
                .env("ANSIBLE_HOME", t.app.path("home"))
                .env("ANSIBLE_LOCAL_TEMP", t.app.path("tmp"))
                .output()
                .unwrap();
            let seen: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(seen["defaults"], Value::from(expected), "{case}");
            let precedence = if has_config { "range" } else { "config" };
            assert_eq!(seen["precedence"], precedence, "{case}");
        }
        assert!(cert_auth_enabled(json!({"use_cert_auth": "yes"}).as_object().unwrap()).is_err());
    }

    #[test]
    fn nodes_for_vms() {
        let pve = crate::proxmox::pretend::start(|what, _| {
            Ok(if what == "GET /cluster/resources?type=storage" {
                json!([{"storage": "nfs", "node": "pve3", "shared": 1, "status": "available"}])
            } else if what.starts_with("GET /cluster/resources") {
                json!([{"type": "qemu", "vmid": 1, "name": "ND-old", "node": "pve2"}])
            } else {
                json!([{"node": "pve3", "status": "online", "maxmem": 100, "mem": 1, "maxcpu": 4, "cpu": 0.1}])
            })
        });
        let t = pve.app("proxmox_node: pve1\nproxmox_vm_storage_pool: nfs\n");
        let (user, _) = t.user("ND", 2, false);
        let range = Range::find(&t.app.db, "rangeID", "ND").unwrap().unwrap();
        let caller = Caller {
            app: t.app.clone(),
            user,
            is_admin: false,
            range: Some(range.clone()),
        };
        assert_eq!(
            target_nodes(&caller, &range),
            ("pve1".into(), HashMap::new())
        );
        std::fs::create_dir_all(t.app.path("ranges/ND")).unwrap();
        let config = "lanista:\n- vm_name: '{{ range_id }}-old'\n  target_node: pve9\n- vm_name: new\n\
            - vm_name: placed\n  target_node: pve9\nrouter:\n  vm_name: r\n  target_node: pve8\n";
        std::fs::write(range_config::path(&t.app, "ND"), config).unwrap();
        let expect = |default: &str, nodes: [&str; 4]| {
            let names = ["ND-old", "new", "placed", "r"].map(String::from);
            let nodes = names.into_iter().zip(nodes.map(String::from)).collect();
            assert_eq!(target_nodes(&caller, &range), (default.to_owned(), nodes));
        };
        expect("pve1", ["pve1"; 4]);
        t.app.set_use_sdn(true);
        expect("pve3", ["pve2", "pve3", "pve9", "pve8"]);
        let config = format!("{config}defaults:\n  target_node: pve7\n");
        std::fs::write(range_config::path(&t.app, "ND"), config).unwrap();
        expect("pve7", ["pve2", "pve7", "pve9", "pve8"]);
    }
}
