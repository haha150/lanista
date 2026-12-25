use std::io::{IsTerminal, Write};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use flate2::{Compression, write::GzEncoder};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use url::Url;

use crate::cli::{Args, Command, Flag, Matches, quote};
use crate::rest::{Body, Upload};
use crate::root::Ctx;
use crate::sourcepicker::{
    self, Catalog, INSTALLED, Item, Options, Selection, UPGRADE_AVAILABLE, Undeclared, is_present,
};
use crate::table::Table;
use crate::utils::{base_name, decode, escape, is_rejected, read_file, read_word, tar_directory};
use crate::{info, log, out, outln, warn};

const GLOBAL: Flag = Flag::bool(
    "global",
    "admin only: install the source's roles and collections for all users",
);
const FORCE: Flag = Flag::bool(
    "force",
    "force install: re-extract templates and source roles, and rerun ansible-galaxy with -f for galaxy roles and collections",
);

pub fn register(root: &mut Command) {
    root.add(
        Command::new("source", "Manage sources")
            .aliases(&["sources"])
            .sub(add_command())
            .sub(
                Command::new("list [<sourceID>]", "List registered sources, or show details for one")
                    .long(
                        "List registered sources. With a sourceID, show that source's metadata;\n\
                         add --catalog to instead see what it ships (blueprints, templates, and\n\
                         ansible roles/collections) joined with the current install state.",
                    )
                    .aliases(&["ls", "status"])
                    .args(Args::AtMost(1))
                    .flag(Flag::bool(
                        "catalog",
                        "show the source's catalog (blueprints, templates, ansible) instead of its metadata; requires a sourceID",
                    ))
                    .run(list),
            )
            .sub(
                Command::new("sync [<sourceID>]", "Re-pull a git source and refresh its catalog")
                    .long(
                        "Refresh the catalog view of a git source by re-pulling its working tree.\n\
                         Sync is read-only — it does NOT install, update, or remove any blueprints,\n\
                         templates, or roles. To apply upstream changes, re-run 'lanista source add\n\
                         <sourceID>' to commit a fresh selection. Upload sources don't sync — push\n\
                         a new tarball with 'lanista source update' instead.",
                    )
                    .args(Args::AtMost(1))
                    .flags([GLOBAL, FORCE])
                    .run(sync),
            )
            .sub(
                Command::new("update <sourceID> [<tarball>]", "Replace an upload source's content")
                    .long(
                        "Push new content to an existing upload-type source. The archive is\n\
                         extracted in place of the old content and everything this source has\n\
                         installed is re-applied against it. (For git sources, use 'source set-url'\n\
                         to repoint the remote or change the tracked ref.)\n\n  \
                         lanista source update <id> ./new-source.tar.gz  # replace content with a tarball\n  \
                         lanista source update <id> -d ./source-dir      # tar a directory and replace",
                    )
                    .args(Args::Between(1, 2))
                    .keep_flag_order()
                    .flags([
                        Flag::str(
                            "directory",
                            "tar a local directory and upload it as the new source content",
                        )
                        .short('d'),
                        GLOBAL,
                        Flag::bool(
                            "force",
                            "force install when the new archive triggers the inline reinstall",
                        ),
                    ])
                    .run(update),
            )
            .sub(
                Command::new(
                    "set-url <sourceID> [<git-url>]",
                    "Repoint a git source's remote URL and/or tracked ref",
                )
                .long(
                    "Change where a git source pulls from. The old checkout is dropped and the\n\
                     next sync re-clones from the new remote.\n\n  \
                     lanista source set-url <id> <git-url>             # repoint the remote\n  \
                     lanista source set-url <id> <git-url> --ref main  # repoint and switch the tracked ref\n  \
                     lanista source set-url <id> --ref v2              # just switch the tracked ref",
                )
                .args(Args::Between(1, 2))
                .flag(Flag::str("ref", "git branch/tag/commit to track"))
                .run(set_url),
            )
            .sub(
                Command::new(
                    "rm <sourceID>",
                    "Delete a source (its registration + blueprints; installed templates/roles stay)",
                )
                .aliases(&["delete", "del"])
                .long(
                    "Delete the source from Lanista. Drops the source record and the blueprints\n\
                     it provided.\n\n\
                     Installed templates, roles, and collections are left on disk — templates live\n\
                     in your per-user packer dir, and roles/collections may be shared with ranges\n\
                     or other blueprints. To uninstall those, remove individual items with the\n\
                     templates/ansible commands ('lanista templates rm', 'lanista ansible role rm',\n\
                     'lanista ansible collection rm').",
                )
                .args(Args::Exact(1))
                .flag(Flag::bool("no-prompt", "skip confirmation prompt"))
                .run(remove),
            ),
    );
}

fn add_command() -> Command {
    Command::new(
        "add <url | tarball | existing-sourceID>",
        "Register a source or manage what's installed from an existing one",
    )
    .long(
        "Register an external source of blueprints, or manage installs from a source you've\n\
         already registered.\n\n\
         The positional argument is classified by shape:\n  \
         lanista source add community                     # GOAD and many templates — register + pick\n  \
         lanista source add https://github.com/foo/bar    # git URL — register + pick\n  \
         lanista source add ./source.tar.gz               # uploaded tarball/zip — register + pick\n  \
         lanista source add goad                          # existing sourceID — open the picker\n  \
         lanista source add -d ./local-source-dir         # local directory (must use -d)\n\n\
         Run without selection flags in a TTY to open the interactive picker. Pass\n\
         --blueprints / --templates / --source-roles / --source-collections for a scripted install. Pass --all\n\
         to install everything. To inspect a registered source's catalog without\n\
         installing, use 'lanista source list <sourceID> --catalog'.",
    )
    .args(Args::AtMost(1))
    .keep_flag_order()
    .flags([
        Flag::str("id", "explicit sourceID; overrides auto-derived slug"),
        Flag::str("ref", "git branch/tag/commit (git sources only)"),
        Flag::str(
            "directory",
            "treat the value as a local directory (required for directory uploads)",
        )
        .short('d'),
        Flag::bool("all", "install everything from the source"),
        Flag::names("blueprints", "blueprint IDs to install (Comma separated values)"),
        Flag::names("templates", "template names to install (Comma separated values)"),
        Flag::names("source-roles", "source role names to install (Comma separated values)"),
        Flag::names(
            "source-collections",
            "source collection FQCNs to install (Comma separated values)",
        ),
        GLOBAL,
        FORCE,
        Flag::bool(
            "no-deps",
            "skip installing blueprint galaxy role/collection dependencies; use only what's already on disk",
        ),
    ])
    .run(add)
}

// Results of an install

/// How a template, role or collection went.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Artifact {
    name: String,
    ok: bool,
    message: String,
}

/// How something from Ansible Galaxy went.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Galaxy {
    name: String,
    ok: bool,
    error: String,
    #[serde(rename = "type")]
    kind: String,
}

/// Grouped by the folder of the source that the content came from.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SyncResult {
    #[serde(rename = "sourceID")]
    source_id: String,
    template_results: Vec<Artifact>,
    local_ansible_results: LocalResults,
    blueprint_results: BlueprintResults,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LocalResults {
    role_results: Vec<Artifact>,
    collection_results: Vec<Artifact>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BlueprintResults {
    ansible_results: Vec<Galaxy>,
    undeclared_dependencies: Vec<Undeclared>,
}

pub fn failures(artifacts: &[(&str, &[Artifact])], galaxy: &[Galaxy]) -> Vec<String> {
    let artifacts = artifacts.iter().flat_map(|&(kind, list)| {
        let failed = list.iter().filter(|a| !a.ok);
        failed.map(move |a| format!("{kind} {}: {}", a.name, a.message))
    });
    let galaxy = galaxy.iter().filter(|g| !g.ok).map(|g| {
        let kind = if g.kind.is_empty() { "role" } else { &g.kind };
        format!("{kind} {}: {}", g.name, g.error)
    });
    artifacts.chain(galaxy).collect()
}

pub fn print_outcome(what: &str, success: &str, failure: &str, failures: &[String]) {
    if failures.is_empty() {
        info!("{what} {success}.");
        return;
    }
    warn!("{what} {failure}:");
    for line in failures {
        warn!("  - {line}");
    }
}

/// `verb` is what the user asked for: "installed", "synced" or "updated".
fn print_result(body: &[u8], verb: &str) {
    let result = match decode::<SyncResult>(body) {
        Ok(result) if !result.source_id.is_empty() => result,
        _ => {
            info!("{}", String::from_utf8_lossy(body));
            return;
        }
    };
    let failures = failures(
        &[
            ("template", &result.template_results),
            ("local_role", &result.local_ansible_results.role_results),
            (
                "local_collection",
                &result.local_ansible_results.collection_results,
            ),
        ],
        &result.blueprint_results.ansible_results,
    );
    print_outcome(
        &format!("Source '{}'", result.source_id),
        &format!("{verb} successfully"),
        &format!("{verb} with errors"),
        &failures,
    );
    let undeclared = &result.blueprint_results.undeclared_dependencies;
    if !undeclared.is_empty() {
        warn!(
            "{} undeclared dependency reference(s) — install will be skipped at deploy:",
            undeclared.len()
        );
        for line in undeclared_lines(undeclared) {
            warn!("{line}");
        }
    }
}

/// The roles that range configs of blueprints use without declaring them. Each is named once, with all its blueprints.
fn undeclared_lines(undeclared: &[Undeclared]) -> Vec<String> {
    let mut lines = vec![];
    for (is_collection, title, advice) in [
        (
            false,
            "  Missing roles:",
            "    → declare in requirements.yml or ship as a local role under roles/",
        ),
        (
            true,
            "  Missing collections:",
            "    → declare the parent collection in requirements.yml",
        ),
    ] {
        // What is missing, how it is shown, and the blueprints
        let mut groups: Vec<(&str, String, Vec<&str>)> = vec![];
        for item in undeclared {
            if (item.kind == "missing_collection") != is_collection {
                continue;
            }
            let (key, label) = if is_collection {
                let name = &item.parent_collection;
                (name, format!("{name}  (refs {})", item.role))
            } else {
                (&item.role, item.role.clone())
            };
            let id = item.blueprint_id.as_str();
            match groups.iter_mut().find(|group| group.0 == key) {
                Some((_, _, blueprints)) if blueprints.contains(&id) => {}
                Some((_, _, blueprints)) => blueprints.push(id),
                None => groups.push((key, label, vec![id])),
            }
        }
        if !groups.is_empty() {
            lines.push(title.to_owned());
            let shown = groups.iter().map(|(_, label, blueprints)| {
                format!("    {label}  in: {}", blueprints.join(", "))
            });
            lines.extend(shown);
            lines.push(advice.to_owned());
        }
    }
    lines
}

// What the user means

/// The rule for sourceIDs, as on the server.
static SOURCE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_-]*$").expect("fixed pattern"));

fn source_id(arg: &str) -> Result<&str> {
    if SOURCE_ID.is_match(arg) {
        Ok(arg)
    } else if is_git_url(arg) {
        bail!(
            "{} is a git URL — this command takes the sourceID (see `lanista source list`)",
            quote(arg)
        )
    } else {
        bail!(
            "{} is not a valid sourceID (letters, digits, _ and - only; see `lanista source list`)",
            quote(arg)
        )
    }
}

fn is_git_url(text: &str) -> bool {
    // git:// is what git's own server speaks, which mirrors without internet use
    text.starts_with("git@")
        || Url::parse(text).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "git"))
}

/// A file that the server can unpack. A directory needs -d, so that all commands treat it alike.
fn is_archive(path: &str) -> bool {
    let name = path.to_lowercase();
    [".tar.gz", ".tgz", ".zip"]
        .iter()
        .any(|end| name.ends_with(end))
        && std::fs::metadata(path).is_ok_and(|file| !file.is_dir())
}

/// What `source add` was given.
#[derive(Debug, PartialEq)]
enum Target<'a> {
    Directory(&'a str),
    Git(&'a str),
    Archive(&'a str),
    /// A source that is registered already.
    Existing(&'a str),
}

impl<'a> Target<'a> {
    fn new(directory: &'a str, arg: Option<&'a String>) -> Result<Self> {
        if !directory.is_empty() {
            return Ok(Target::Directory(directory));
        }
        let arg =
            arg.context("source add requires a URL, tarball, or existing sourceID (or -d <dir>)")?;
        // The server knows the address of the community source
        Ok(if arg == "community" || is_git_url(arg) {
            Target::Git(arg)
        } else if is_archive(arg) {
            Target::Archive(arg)
        } else {
            Target::Existing(arg)
        })
    }
}

#[derive(Debug, PartialEq)]
enum Mode {
    Interactive,
    Selected(Selection),
    Everything,
}

fn mode(all: bool, selection: Selection, is_terminal: bool) -> Mode {
    if all {
        Mode::Everything
    } else if !selection.is_empty() {
        Mode::Selected(selection)
    } else if is_terminal {
        Mode::Interactive
    } else {
        Mode::Everything
    }
}

// Adding

fn add(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let target = Target::new(m.str("directory"), m.args.first())?;
    let list = |name: &str| m.list(name).to_vec();
    let selection = Selection {
        blueprints: list("blueprints"),
        templates: list("templates"),
        local_roles: list("source-roles"),
        local_collections: list("source-collections"),
    };
    let mode = mode(m.bool("all"), selection, std::io::stdin().is_terminal());
    let options = Options {
        global: m.bool("global"),
        force: m.bool("force"),
        no_deps: m.bool("no-deps"),
    };

    let is_new = !matches!(target, Target::Existing(_));
    let (id, catalog) = match target {
        Target::Existing(id) => (id.to_owned(), existing_catalog(ctx, id)?),
        target => register_source(ctx, &target, m)?,
    };
    let (selection, options) = match mode {
        Mode::Everything => (None, options),
        Mode::Selected(selection) => (Some(selection), options),
        Mode::Interactive => match sourcepicker::run(&catalog, options)? {
            None if is_new => {
                info!("Aborted. Run `lanista source add {id}` to resume.");
                return Ok(());
            }
            None => {
                info!("Aborted.");
                return Ok(());
            }
            Some((picked, _)) if picked.is_empty() && is_new => {
                info!("Nothing selected. Run `lanista source add {id}` to resume.");
                return Ok(());
            }
            Some((picked, _)) if picked.is_empty() => {
                info!("Nothing selected; nothing to install.");
                return Ok(());
            }
            Some((picked, options)) => (Some(with_installed(&catalog, picked)), options),
        },
    };
    let body = ctx.post(
        &format!("/sources/{}/install", escape(&id)),
        &Install {
            selection,
            global: options.global,
            force: options.force,
            no_deps: options.no_deps,
        },
    )?;
    print_result(&body, "installed");
    Ok(())
}

/// Without a selection, the server installs everything.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Install {
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<Selection>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    global: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    force: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_deps: bool,
}

fn existing_catalog(ctx: &mut Ctx, id: &str) -> Result<Catalog> {
    let unknown = || {
        anyhow!(
            "could not interpret {}: expected a git URL, tarball/zip path, or existing sourceID (pass -d for a local directory)",
            quote(id)
        )
    };
    if !SOURCE_ID.is_match(id) {
        return Err(unknown());
    }
    match ctx
        .client()?
        .get(&ctx.path(&format!("/sources/{id}/catalog")))
    {
        Ok(body) => (decode::<Catalog>(&body).ok())
            .filter(|catalog| !catalog.source_id.is_empty())
            .ok_or_else(unknown),
        Err(e) if is_rejected(&e) => Err(unknown()),
        Err(e) => Err(e),
    }
}

/// Makes the server fetch or unpack the source. Returns its ID and what it offers; installing is a request of its own.
fn register_source(ctx: &mut Ctx, target: &Target, m: &Matches) -> Result<(String, Catalog)> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Registered {
        #[serde(rename = "sourceID")]
        source_id: String,
        catalog: Catalog,
    }
    let archive = match target {
        Target::Directory(path) => Some(pack(path).with_context(|| format!("tar {path}"))?),
        Target::Archive(path) => Some((base_name(path), read_file(path)?)),
        _ => None,
    };
    let mut fields = vec![];
    if let Target::Git(url) = target {
        fields.extend([("type", "git"), ("url", *url), ("ref", m.str("ref"))]);
    } else {
        fields.push(("type", "upload"));
    }
    fields.push(("id", m.str("id")));
    fields.retain(|(_, value)| !value.is_empty());
    let on = ["global", "force"].into_iter().filter(|name| m.bool(name));

    let (client, path) = (ctx.client()?, ctx.path("/sources"));
    let answer = if let Some((name, data)) = archive {
        fields.extend(on.map(|name| (name, "true")));
        client.upload("POST", &path, &upload(&name, &data), &fields)
    } else {
        let fields = fields
            .iter()
            .map(|&(name, value)| (name.to_owned(), json!(value)));
        let body: serde_json::Map<_, _> = fields
            .chain(on.map(|name| (name.to_owned(), json!(true))))
            .collect();
        client.post(&path, &body)
    };
    let body = ctx.quietly(|ctx| ctx.finish(answer))?;
    let registered: Registered = decode(&body).context("decode register response")?;
    Ok((registered.source_id, registered.catalog))
}

fn upload<'a>(name: &'a str, data: &'a [u8]) -> Upload<'a> {
    Upload {
        field: "archive",
        name,
        data,
    }
}

/// A directory as an archive, with its name.
fn pack(path: &str) -> Result<(String, Vec<u8>)> {
    let mut gzip = GzEncoder::new(vec![], Compression::default());
    gzip.write_all(&tar_directory(path.as_ref())?)?;
    Ok((base_name(path) + ".tar.gz", gzip.finish()?))
}

/// What is installed already, together with what was picked: installing refreshes both.
fn with_installed(catalog: &Catalog, picked: Selection) -> Selection {
    fn union<'a>(
        installed: impl Iterator<Item = (&'a String, &'a String)>,
        picked: Vec<String>,
    ) -> Vec<String> {
        let installed = installed.filter(|(state, _)| is_present(state));
        let mut all: Vec<String> = installed
            .map(|(_, name)| name.clone())
            .chain(picked)
            .collect();
        all.sort();
        all.dedup();
        all
    }
    Selection {
        blueprints: union(
            catalog.blueprints.items.iter().map(|b| (&b.state, &b.id)),
            picked.blueprints,
        ),
        templates: union(
            catalog.templates.iter().map(state_and_name),
            picked.templates,
        ),
        local_roles: union(
            catalog.local_roles.iter().map(state_and_name),
            picked.local_roles,
        ),
        local_collections: union(
            catalog.local_collections.iter().map(state_and_name),
            picked.local_collections,
        ),
    }
}

fn state_and_name(item: &Item) -> (&String, &String) {
    (&item.state, &item.name)
}

// Showing

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Source {
    #[serde(rename = "sourceID")]
    source_id: String,
    name: String,
    description: String,
    authors: Vec<String>,
    homepage: String,
    license: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
    #[serde(rename = "ref")]
    reference: String,
    #[serde(rename = "ownerUserID")]
    owner: String,
    last_synced_at: String,
    last_sync_status: String,
    last_sync_error: String,
}

/// Whether to show who owns a source. Users who are not admins see only their own ones.
fn shows_owner(ctx: &Ctx) -> Result<bool> {
    let answer = ctx.client()?.send("GET", "/whoami", &Body::None);
    let Some(reply) = answer.ok().filter(|reply| reply.status == 200) else {
        return Ok(true);
    };
    let body: Result<serde_json::Value, _> = serde_json::from_slice(&reply.body);
    Ok(body.map_or(true, |body| body["user"]["isAdmin"] == true))
}

fn list(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = m.args.first().map(|arg| source_id(arg)).transpose()?;
    match id {
        Some(id) if m.bool("catalog") => {
            let catalog = decode(&ctx.get(&format!("/sources/{id}/catalog"))?)?;
            out!("{}", catalog_text(&catalog));
            return Ok(());
        }
        Some(id) => return show_details(ctx, id),
        None if m.bool("catalog") => {
            bail!("--catalog requires a sourceID: lanista source list <sourceID> --catalog")
        }
        None => {}
    }
    let sources: Vec<Source> = decode(&ctx.get("/sources")?)?;
    if sources.is_empty() {
        info!("No sources registered.");
        return Ok(());
    }
    let shows_owner = shows_owner(ctx)?;
    // "Last Updated" is right for both kinds: the last pull from Git, or the last upload
    let mut header = vec![
        "Source ID",
        "Name",
        "Authors",
        "Type",
        "Last Updated",
        "Status",
    ];
    header.extend(shows_owner.then_some("Owner"));
    let mut table = Table::new(header);
    for source in sources {
        let mut row = vec![
            source.source_id,
            source.name,
            source.authors.join(", "),
            source.kind,
            source.last_synced_at,
            source.last_sync_status,
        ];
        row.extend(shows_owner.then_some(source.owner));
        table.row(row);
    }
    table.print();
    Ok(())
}

fn show_details(ctx: &mut Ctx, id: &str) -> Result<()> {
    let source: Source = decode(&ctx.get(&format!("/sources/{id}"))?)?;
    let is_git = source.kind == "git";
    let mut rows = vec![
        ("Name", source.name),
        ("Authors", source.authors.join(", ")),
        ("Description", source.description),
    ];
    if is_git {
        rows.extend([("Git URL", source.url), ("Ref", source.reference)]);
    }
    rows.extend([
        (
            if is_git { "Last Sync" } else { "Uploaded" },
            source.last_synced_at,
        ),
        ("Errors", source.last_sync_error),
        ("Homepage", source.homepage),
        ("License", source.license),
    ]);
    if shows_owner(ctx)? {
        rows.push(("Owner", source.owner));
    }
    let mut table = Table::new([""; 0]);
    for (name, value) in rows {
        if !value.is_empty() {
            table.row([name, &value]);
        }
    }
    table.print();
    outln!(
        "\nRun `lanista source list {id} --catalog` to see what this source ships (blueprints, templates, ansible)."
    );
    Ok(())
}

/// Only the kinds of content that the source has.
fn catalog_text(catalog: &Catalog) -> String {
    let mut text = if catalog.source_name.is_empty() {
        format!("Source: {}\n", catalog.source_id)
    } else {
        format!("Source: {} ({})\n", catalog.source_name, catalog.source_id)
    };
    let mut section = |title: &str, header: &[&str], rows: Vec<Vec<&str>>| {
        if rows.is_empty() {
            return;
        }
        text += &format!("\n{title} ({})\n", rows.len());
        let mut table = Table::new(header.iter().copied());
        for row in rows {
            table.row(row);
        }
        text += &table.render();
    };

    let states: Vec<String> = catalog
        .blueprints
        .items
        .iter()
        .map(|b| state(&b.state, &b.installed_version))
        .collect();
    let blueprints = catalog.blueprints.items.iter().zip(&states);
    section(
        "Blueprints",
        &["ID", "Name", "Version", "State"],
        blueprints
            .map(|(b, state)| vec![b.id.as_str(), &b.name, &b.version, state])
            .collect(),
    );
    let states: Vec<String> = catalog
        .templates
        .iter()
        .map(|t| state(&t.state, &t.installed_version))
        .collect();
    let templates = catalog.templates.iter().zip(&states);
    section(
        "Templates",
        &["Name", "State"],
        templates
            .map(|(t, state)| vec![t.name.as_str(), state])
            .collect(),
    );
    let roles = catalog.local_roles.iter().map(|item| ("role", item));
    let collections = catalog
        .local_collections
        .iter()
        .map(|item| ("collection", item));
    let ansible: Vec<_> = roles
        .chain(collections)
        .map(|(kind, item)| (kind, item, places(item)))
        .collect();
    section(
        "Ansible",
        &["Name", "Kind", "Version", "Install State"],
        ansible
            .iter()
            .map(|(kind, item, places)| {
                let version = if item.version.is_empty() {
                    "-"
                } else {
                    &item.version
                };
                vec![item.name.as_str(), kind, version, places]
            })
            .collect(),
    );

    let undeclared = &catalog.blueprints.undeclared_dependencies;
    if !undeclared.is_empty() {
        text += &format!("\nUndeclared dependencies ({})\n", undeclared.len());
        for line in undeclared_lines(undeclared) {
            text += &format!("{line}\n");
        }
    }
    text
}

/// Where a role or collection is installed: "(global, v1.0.0), user". A role of the source can be without a version.
fn places(item: &Item) -> String {
    let number = |version: &str| version.strip_prefix('v').unwrap_or(version).to_owned();
    if !item.scopes.is_empty() {
        let copies = item.scopes.iter().map(|copy| match copy.version.as_str() {
            "" => copy.scope.clone(),
            version => format!("({}, v{})", copy.scope, number(version)),
        });
        return copies.collect::<Vec<_>>().join(", ");
    }
    match (item.state.as_str(), item.installed_version.as_str()) {
        ("" | "not_installed", _) => "not installed".to_owned(),
        (_, "") => "installed".to_owned(),
        (_, version) => format!("installed (v{})", number(version)),
    }
}

fn state(state: &str, installed: &str) -> String {
    match state {
        INSTALLED => "installed".to_owned(),
        UPGRADE_AVAILABLE if installed.is_empty() => "△ upgrade".to_owned(),
        UPGRADE_AVAILABLE => format!("△ installed {installed} → upgrade"),
        "" | "not_installed" => "not installed".to_owned(),
        other => other.to_owned(),
    }
}

// Changing

fn sync(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let ids = if let Some(arg) = m.args.first() {
        vec![source_id(arg)?.to_owned()]
    } else {
        let body = ctx.quietly(|ctx| ctx.get("/sources"))?;
        let sources: Vec<Source> = decode(&body)?;
        let git = sources.into_iter().filter(|source| source.kind == "git");
        git.map(|source| source.source_id).collect()
    };
    let mut options = serde_json::Map::new();
    for name in ["global", "force"] {
        if m.bool(name) {
            options.insert(name.to_owned(), true.into());
        }
    }
    let total = ids.len();
    if total > 1 && !ctx.json {
        outln!("Syncing {total} git sources...");
    }
    for (at, id) in ids.iter().enumerate() {
        if total > 1 && !ctx.json {
            outln!("\n== [{}/{total}] {id} ==", at + 1);
        }
        let path = format!("/sources/{}/sync", escape(id));
        let body = ctx.quietly(|ctx| ctx.post(&path, &options))?;
        if ctx.json {
            log::stdout(&[&body[..], b"\n"].concat());
        } else {
            print_result(&body, "synced");
        }
    }
    Ok(())
}

fn update(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = source_id(&m.args[0])?;
    let (name, data) = match (m.args.get(1), m.str("directory")) {
        (Some(_), directory) if !directory.is_empty() => {
            bail!("pass either a positional tarball path or -d <dir>, not both")
        }
        (None, "") => bail!("provide a tarball path or -d <dir>"),
        (None, directory) => pack(directory)?,
        (Some(path), _) if is_archive(path) => (base_name(path), read_file(path)?),
        (Some(path), _) => bail!(
            "could not interpret {}: expected a tarball/zip path (use -d for a local directory)",
            quote(path)
        ),
    };
    let on = ["global", "force"].into_iter().filter(|name| m.bool(name));
    let fields: Vec<(&str, &str)> = on.map(|name| (name, "true")).collect();
    let path = ctx.path(&format!("/sources/{id}"));
    let answer = ctx
        .client()?
        .upload("PATCH", &path, &upload(&name, &data), &fields);
    print_result(&ctx.finish(answer)?, "updated");
    Ok(())
}

fn set_url(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = source_id(&m.args[0])?;
    let url = m.args.get(1).map_or("", String::as_str);
    let reference = m.str("ref");
    if m.args.len() == 2 && !is_git_url(url) {
        bail!("could not interpret {} as a git URL", quote(url));
    }
    let mut body = json!({"ref": reference});
    let changed = match (url.is_empty(), reference.is_empty()) {
        (true, true) => bail!("provide a git URL and/or --ref"),
        (true, false) => "ref",
        (false, true) => "url",
        (false, false) => "url and ref",
    };
    if !url.is_empty() {
        body["url"] = url.into();
    }
    let answer = ctx
        .client()?
        .patch(&ctx.path(&format!("/sources/{id}")), &body);
    ctx.finish(answer)?;
    info!("Source '{id}' {changed} updated. Run `lanista source sync {id}` to apply.");
    Ok(())
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = source_id(&m.args[0])?;
    // Scripts can't answer
    if !m.bool("no-prompt") && std::io::stdin().is_terminal() {
        out!(
            "Remove source '{id}' and its blueprints? Installed templates, roles, and collections stay on disk. [y/N]: "
        );
        if !read_word().eq_ignore_ascii_case("y") {
            info!("Aborted.");
            return Ok(());
        }
    }
    ctx.delete(&format!("/sources/{id}"))?;
    info!(
        "Source {} removed. Its blueprints are gone; installed templates, roles, and collections remain on disk.",
        quote(id)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sourcepicker::testing::catalog;

    fn selection(blueprint: &str) -> Selection {
        Selection {
            blueprints: vec![blueprint.to_owned()],
            ..Selection::default()
        }
    }

    #[test]
    fn modes() {
        let none = Selection::default;
        assert_eq!(mode(true, none(), true), Mode::Everything);
        assert_eq!(mode(true, selection("x"), true), Mode::Everything);
        assert_eq!(
            mode(false, selection("x"), true),
            Mode::Selected(selection("x"))
        );
        assert_eq!(mode(false, none(), true), Mode::Interactive);
        assert_eq!(mode(false, none(), false), Mode::Everything);
        #[cfg(unix)]
        assert!(!std::fs::File::open("/dev/null").unwrap().is_terminal());
    }

    #[test]
    fn targets() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        std::fs::write(path("a.TAR.gz"), "").unwrap();
        std::fs::write(path("a.txt"), "").unwrap();
        std::fs::create_dir(path("b.zip")).unwrap();
        let target = |directory: &str, arg: &str| {
            format!(
                "{:?}",
                Target::new(directory, Some(&arg.to_owned())).unwrap()
            )
        };
        for (arg, want) in [
            ("community", "Git"),
            ("https://example.com/a.zip", "Git"),
            ("git://example.com/a", "Git"),
            ("git@example.com:a/b", "Git"),
            ("goad", "Existing"),
            ("ssh://example.com/a", "Existing"),
            (&path("a.TAR.gz"), "Archive"),
            (&path("a.txt"), "Existing"),
            (&path("b.zip"), "Existing"),
            (&path("none.zip"), "Existing"),
        ] {
            assert!(target("", arg).starts_with(want), "{arg}");
        }
        assert_eq!(target("dir", "community"), "Directory(\"dir\")");
        assert!(Target::new("", None).is_err());
    }

    #[test]
    fn source_ids() {
        assert_eq!(source_id("my_source-1").unwrap(), "my_source-1");
        assert!(
            source_id("https://x/y")
                .unwrap_err()
                .to_string()
                .contains("is a git URL")
        );
        for bad in ["", "1a", "a/b", "a b", "ä"] {
            assert!(
                source_id(bad)
                    .unwrap_err()
                    .to_string()
                    .contains("not a valid sourceID")
            );
        }
    }

    #[test]
    fn installed_items_stay_selected() {
        let all = with_installed(&catalog(), selection("goad"));
        assert_eq!(all.blueprints, ["elk", "goad", "mini"]);
        assert_eq!(all.templates, ["ubuntu"]);
        assert_eq!(all.local_roles, ["ad_setup"]);
        assert!(all.local_collections.is_empty());
        let again = with_installed(&catalog(), selection("elk"));
        assert_eq!(again.blueprints, ["elk", "mini"]);
        assert_eq!(
            serde_json::to_string(&selection("x")).unwrap(),
            r#"{"blueprints":["x"]}"#
        );
    }

    #[test]
    fn undeclared() {
        let item = |blueprint: &str, role: &str, kind: &str| Undeclared {
            blueprint_id: blueprint.into(),
            role: role.into(),
            kind: kind.into(),
            parent_collection: role.rsplit_once('.').map_or("", |r| r.0).into(),
        };
        let lines = undeclared_lines(&[
            item("b1", "a.b.one", "missing_collection"),
            item("b1", "x", "missing_role"),
            item("b2", "x", ""),
            item("b2", "x", ""),
            item("b2", "a.b.two", "missing_collection"),
        ]);
        assert_eq!(
            lines,
            [
                "  Missing roles:",
                "    x  in: b1, b2",
                "    → declare in requirements.yml or ship as a local role under roles/",
                "  Missing collections:",
                "    a.b  (refs a.b.one)  in: b1, b2",
                "    → declare the parent collection in requirements.yml",
            ]
        );
    }

    #[test]
    fn states() {
        let catalog = catalog();
        assert_eq!(
            places(&catalog.local_roles[0]),
            "(global, v1.6.0), (user, v1.5.0)"
        );
        assert_eq!(places(&catalog.local_collections[0]), "not installed");
        assert_eq!(places(&catalog.templates[1]), "installed");
        assert_eq!(state(UPGRADE_AVAILABLE, "1.0"), "△ installed 1.0 → upgrade");
        assert_eq!(state("", ""), "not installed");
    }

    #[test]
    fn packs() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("lab");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("source.yml"), "x").unwrap();
        let (name, data) = pack(&format!("{}/", source.display())).unwrap();
        assert_eq!(name, "lab.tar.gz");
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(&data[..]));
        let first = tar.entries().unwrap().next().unwrap().unwrap();
        assert_eq!(first.path().unwrap().to_str(), Some("lab/source.yml"));
    }
}
