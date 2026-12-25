use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::info;
use crate::rest::Upload;
use crate::root::Ctx;
use crate::table::{Align, Table};
use crate::utils::{
    base_name, decode, escape, file_error, print_result, print_template_log, show_log_history,
    tar_directory, with_param,
};

use super::template_vars;

pub fn register(root: &mut Command) {
    root.add(
        Command::new("templates", "List, build, add, or get the status of templates")
            .aliases(&["template"])
            .sub(Command::new("list", "List all templates").args(Args::None).run(list))
            .sub(
                Command::new("build", "Build templates")
                    .long("Build a template or all un-built templates")
                    .args(Args::None)
                    .flags([
                        Flag::slice("names", "template names to build separated by commas (use 'all' to build all templates)").short('n'),
                        Flag::int("parallel", "build templates in parallel (speeds things up). Specify what number of templates to build at a time").short('p').default("1"),
                        Flag::array("var", "set a template variable for this build, KEY=VALUE (repeatable), e.g. --var iso_file=local:iso/Win11.iso"),
                        Flag::str("var-file", "file with KEY=VALUE lines of template variables for this build (--var wins)"),
                    ])
                    .run(build),
            )
            .sub(
                Command::new("logs", "Get the latest packer logs")
                    .args(Args::None)
                    .flags([
                        Flag::bool("follow", "continuously poll the log and print new lines as they are written").short('f'),
                        Flag::int("tail", "number of lines of the log from the end to print").short('t'),
                        Flag::bool("verbose-packer", "print all lines from the packer log").short('v'),
                        Flag::bool("history", "show log history entries"),
                        Flag::str("id", "view a specific historical log entry by ID"),
                    ])
                    .run(logs),
            )
            .sub(
                Command::new("status", "Get templates being built")
                    .long("Show the templates currently being built by packer")
                    .args(Args::None)
                    .run(status),
            )
            .sub(
                Command::new("add", "Add a template directory to lanista")
                    .long("Add a specified directory to lanista as a template. Windows templates should include an Autounattend.xml file in the root of their directory")
                    .args(Args::None)
                    .flags([
                        Flag::str("directory", "the path to the local directory of the template to add to lanista").short('d'),
                        Flag::bool("force", "remove the template directory if it exists on lanista before adding").short('f'),
                    ])
                    .run(add),
            )
            .sub(
                Command::new("abort", "Kill any running packer processes for the given user (default: calling user)")
                    .long("Finds any running packer processes with the given user's username and kills them. It uses a SIGINT signal, which should cause packer to clean up the running VMs")
                    .args(Args::None)
                    .run(|ctx, _| print_result(&ctx.send_empty("POST", "/templates/abort")?)),
            )
            .sub(
                Command::new("rm", "Remove a template for the given user (default: calling user)")
                    .long("Removes any built VM template for the given name as well as the template directory. Will not remove built-in template directories that ship with Lanista.")
                    .aliases(&["remove", "delete"])
                    .args(Args::None)
                    .flag(Flag::str("name", "the name of the template to remove").short('n'))
                    .run(remove),
            ),
    );
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Template {
        name: String,
        built: bool,
        status: String,
        os: String,
    }
    let templates: Vec<Template> = decode(&ctx.get("/templates")?)?;
    let mut table = Table::new(["Template", "OS", "Status"]);
    for template in templates {
        let status = match template.built {
            _ if template.status == "building" => "🚧 BUILDING",
            true => "✅ BUILT",
            false => "❌ NOT BUILT",
        };
        table.row([template.name, template.os, status.to_owned()]);
    }
    table.print();
    Ok(())
}

fn build(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut names = m.list("names").to_vec();
    if names.is_empty() {
        names.push("all".to_owned());
    }
    let mut body = json!({"templates": names});
    if m.int("parallel") != 0 {
        body["parallel"] = m.int("parallel").into();
    }
    let vars = template_vars::parse(m.list("var"), m.str("var-file"))?;
    if !vars.is_empty() {
        body["vars"] = json!(vars);
    }
    print_result(&ctx.post("/templates", &body)?)
}

fn status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Build {
        user: String,
        template: String,
    }
    let builds: Vec<Build> = decode(&ctx.get("/templates/status")?)?;
    if builds.is_empty() {
        info!("No template builds in progress");
        return Ok(());
    }
    let mut table = Table::new(["Template Being Built", "User"]).align(Align::Center);
    for build in builds {
        table.row([build.template, build.user]);
    }
    table.print();
    Ok(())
}

/// A piece of a log, and where the next piece starts.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct LogPiece {
    pub result: String,
    pub cursor: i64,
}

/// Shows what is added to a log every two seconds, until the server answers with an error.
pub fn follow_log(
    path: &str,
    mut get: impl FnMut(&str) -> Result<Vec<u8>>,
    mut show: impl FnMut(&str),
) -> Result<()> {
    let mut cursor = 0;
    loop {
        let piece: LogPiece = decode(&get(&with_param(path, "cursor", cursor))?)?;
        cursor = piece.cursor;
        if !piece.result.is_empty() {
            show(&piece.result);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn logs(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    const HISTORY: &str = "/templates/logs/history";
    let (follow, id, verbose) = (m.bool("follow"), m.str("id"), m.bool("verbose-packer"));
    if follow && m.bool("history") && id.is_empty() {
        bail!(
            "`lanista templates logs --history -f` requires `--id` for a specific running build."
        );
    }
    let path = ctx.path("/templates/logs");
    let client = ctx.client()?;
    if follow && !id.is_empty() {
        let result = follow_log(
            &with_param(&path, "logID", id),
            |path| client.get(path),
            |log| print_template_log(log, verbose),
        );
        return match result {
            // It does not run any more: show what was kept of it
            Err(e) if crate::utils::is_rejected(&e) => {
                show_log_history(ctx, m, HISTORY).map(|_| ())
            }
            other => other,
        };
    }
    if show_log_history(ctx, m, HISTORY)? {
        return Ok(());
    }
    if follow {
        return follow_log(
            &path,
            |path| client.get(path),
            |log| print_template_log(log, verbose),
        );
    }
    let tail = m.int("tail");
    let path = if tail > 0 {
        with_param(&path, "tail", tail)
    } else {
        path
    };
    let answer = ctx.client()?.get(&path);
    print_template_log(&decode::<LogPiece>(&ctx.finish(answer)?)?.result, verbose);
    Ok(())
}

fn add(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let dir = m.str("directory");
    let files = packer_files(dir.as_ref())
        .map_err(|e| anyhow!("Error finding .pkr.hcl or .pkr.json template files: {e}"))?;
    let file = match files.as_slice() {
        [] => bail!("Could not find any .hcl or .json files in the provided directory"),
        [file] => file,
        _ => bail!(
            "Found more than one .hcl or .json template file in the provided directory. Only add one template directory at a time."
        ),
    };
    // All of the directory that has the file, which may be below the given one
    let tar =
        tar_directory(file).map_err(|e| anyhow!("Could not tar directory: {dir}, error: {e}"))?;
    let upload = Upload {
        field: "file",
        name: &base_name(dir),
        data: &tar,
    };
    let answer = ctx.client()?.upload(
        "PUT",
        &ctx.path("/templates"),
        &upload,
        &[("force", m.str("force"))],
    );
    print_result(&ctx.finish(answer)?)
}

fn packer_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let info = std::fs::metadata(dir).map_err(|e| file_error("stat", dir, &e))?;
    if !info.is_dir() {
        bail!("the provided path is not a directory");
    }
    let mut files = vec![];
    for entry in walkdir::WalkDir::new(dir).sort_by_file_name() {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy();
        if !entry.file_type().is_dir()
            && (name.ends_with(".pkr.hcl") || name.ends_with(".pkr.json"))
        {
            files.push(entry.into_path());
        }
    }
    Ok(files)
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    if m.str("name").is_empty() {
        bail!("You must specify a template name to delete");
    }
    print_result(&ctx.delete(&format!("/template/{}", escape(m.str("name"))))?)
}
