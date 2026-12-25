//! Golden ranges: templates made from the VMs of a range.

mod config;
mod templates;
#[cfg(test)]
mod tests;

use crate::app::App;
use crate::http::{Answer, ApiError, Ctx, fail, failed, json, ok};
use crate::models::{GoldenRange, Range, Table};
use crate::{access, antisandbox, files, range_config_write, vms};
use chrono::{TimeDelta, Utc};
use http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Create {
    name: String,
    description: String,
}

#[derive(Serialize, Deserialize)]
struct GoldenVm {
    vm: String,
    template: String,
}

fn public(rec: &GoldenRange) -> Value {
    let mut out = json!({
        "name": rec.name(), "description": rec.description(), "sourceRange": rec.source_range(),
        "status": rec.status(), "createdBy": rec.created_by(), "created": rec.get_str("created"),
        "warnings": rec.warnings().as_array().cloned().unwrap_or_default(),
        "vms": rec.vms().as_array().cloned().unwrap_or_default(),
    });
    if !rec.error().is_empty() {
        out["error"] = rec.error().into();
    }
    out
}

pub fn list_golden(ctx: &Ctx) -> Answer {
    let records = GoldenRange::select(&ctx.app.db, "id != '' ORDER BY name", &[])?;
    json(
        StatusCode::OK,
        &records.iter().map(public).collect::<Vec<_>>(),
    )
}

pub fn create_golden(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    let body: Create = ctx.valid_json()?;
    let name = &body.name;
    if !(1..=24).contains(&name.len())
        || name.starts_with('-')
        || name.ends_with('-')
        || !name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "name must be 1-24 lowercase letters, digits or dashes",
        ));
    }
    let app = ctx.app.clone();
    if GoldenRange::find(&app.db, "name", name)?.is_some() {
        return Err(fail(
            StatusCode::CONFLICT,
            "a golden range with this name exists: delete it first",
        ));
    }
    if range.testing_enabled() || range.range_state() != "SUCCESS" {
        return Err(fail(
            StatusCode::CONFLICT,
            "the range must be deployed successfully and not be in testing mode",
        ));
    }
    // Everybody can use a golden range: a link must not bring another file into it
    let path = std::path::Path::new(range.range_id()).join("range-config.yml");
    let source = files::read_below(&app.path("ranges"), &path, 4 << 20)
        .map_err(|_| fail(StatusCode::NOT_FOUND, "this range has no saved config"))?;
    let config = config::build(&source, name, range.range_id())
        .map_err(|e| fail(StatusCode::BAD_REQUEST, e.to_string()))?;
    vms::update_range_vm_data(ctx, &mut range).map_err(failed("unable to read the range's VMs"))?;
    let copies = preflight(&app, &range, &config.vms)?;
    let mut rec = GoldenRange::create();
    rec.set("name", name.as_str())
        .set("description", body.description)
        .set("source_range", range.range_id())
        .set("status", "creating")
        .set("config", config.yaml)
        .set("vms", json!(config.vms))
        .set("warnings", json!(config.warnings))
        .set("created_by", ctx.user()?.user_id());
    app.db
        .save(&mut rec)
        .map_err(|e| fail(StatusCode::BAD_REQUEST, e.to_string()))?;
    let id = rec.id().to_owned();
    let description = format!(
        "Lanista golden range {name}, saved from {}",
        range.range_id()
    );
    if let Err(e) = std::thread::Builder::new().spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(|| {
            templates::save(&app, &copies, &description)
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("golden range save interrupted")));
        if let Err(e) = finish(&app, &id, result) {
            tracing::error!("golden range: {e}");
        }
    }) {
        finish(&ctx.app, rec.id(), Err(anyhow::anyhow!("{e}")))?;
        return Err(e.into());
    }
    json(StatusCode::CREATED, &public(&rec))
}

fn preflight(
    app: &App,
    range: &Range,
    vms: &[GoldenVm],
) -> Result<Vec<templates::CopyVm>, ApiError> {
    let have = access::vms_for_range(app, range)?;
    // Copies would have the same serial numbers, and no guest agent that gives them an address
    let hidden = antisandbox::hidden_vms(app, range)?;
    if !hidden.is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            format!("turn anti-sandbox off first: {}", hidden.join(", ")),
        ));
    }
    let ids: HashMap<_, _> = have.iter().map(|vm| (vm.name(), vm.proxmox_id())).collect();
    let all = templates::all(&app.root_proxmox()?)?;
    let mut copies = Vec::new();
    for vm in vms {
        let Some(&id) = ids.get(vm.vm.as_str()).filter(|&&id| id > 0) else {
            return Err(fail(
                StatusCode::CONFLICT,
                format!(
                    "{} is in the config but not deployed: deploy the range first",
                    vm.vm
                ),
            ));
        };
        if all.iter().any(|r| r.name == vm.template) {
            return Err(fail(
                StatusCode::CONFLICT,
                format!("a VM named {} already exists", vm.template),
            ));
        }
        copies.push(templates::CopyVm {
            id,
            template: vm.template.clone(),
        });
    }
    let running: Vec<_> = have
        .iter()
        .filter(|v| v.powered_on() && !v.is_router())
        .map(|v| v.name())
        .collect();
    if !running.is_empty() {
        return Err(fail(
            StatusCode::CONFLICT,
            format!(
                "power these VMs off first, so their disks are copied in a clean state: {}",
                running.join(", ")
            ),
        ));
    }
    Ok(copies)
}

fn finish(app: &App, id: &str, result: anyhow::Result<()>) -> anyhow::Result<()> {
    let mut rec = GoldenRange::by_id(&app.db, id)?
        .ok_or_else(|| anyhow::anyhow!("golden range record vanished"))?;
    if let Err(e) = result {
        rec.set("status", "error").set(
            "error",
            format!("{e:#}").chars().take(5000).collect::<String>(),
        );
    } else {
        rec.set("status", "ready");
    }
    app.db.save(&mut rec)?;
    Ok(())
}

fn find(ctx: &Ctx) -> Result<GoldenRange, ApiError> {
    GoldenRange::find(&ctx.app.db, "name", ctx.param("name"))?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "golden range not found"))
}

pub fn apply_golden(ctx: &Ctx) -> Answer {
    apply(ctx, |range, config| {
        range_config_write::write_range_config(&ctx.caller()?, range, config, false)
    })
}

fn apply(ctx: &Ctx, write: impl FnOnce(&Range, &[u8]) -> Result<(), ApiError>) -> Answer {
    let range = ctx.range()?;
    let rec = find(ctx)?;
    if rec.status() != "ready" {
        return Err(fail(
            StatusCode::CONFLICT,
            format!("this golden range is not ready (status: {})", rec.status()),
        ));
    }
    write(&range, rec.config().as_bytes())?;
    ok(format!(
        "Range {} now uses golden range {}. Check it with `lanista range plan`, then run `lanista range deploy`",
        range.range_id(),
        rec.name()
    ))
}

pub fn delete_golden(ctx: &Ctx) -> Answer {
    let mut rec = find(ctx)?;
    if !ctx.caller_is_admin() && rec.created_by() != ctx.user()?.user_id() {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "only its creator or an admin can delete a golden range",
        ));
    }
    // A restart may have interrupted a copy; allow recovery after the longest copy.
    if rec.status() == "creating"
        && rec
            .updated()
            .is_some_and(|t| Utc::now() - t < TimeDelta::hours(3))
    {
        return Err(fail(
            StatusCode::CONFLICT,
            "this golden range is still being saved",
        ));
    }
    let vms: Vec<GoldenVm> = rec.get_json("vms")?;
    let mut errors = Vec::new();
    for vm in &vms {
        if let Err(e) = templates::delete(&ctx.app, &vm.template) {
            errors.push(format!("{e:#}"));
        }
    }
    if !errors.is_empty() {
        let message = errors.join("; ");
        if errors.len() < vms.len() {
            rec.set("status", "error")
                .set("error", message.chars().take(5000).collect::<String>());
            ctx.app.db.save(&mut rec)?;
        }
        return Err(fail(
            StatusCode::CONFLICT,
            format!("not deleted: {message}"),
        ));
    }
    ctx.app.db.delete(&rec)?;
    ok("golden range deleted")
}
