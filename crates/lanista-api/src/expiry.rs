//! End dates of ranges, so that forgotten ones do not fill up the server. At that time Lanista deletes the VMs, like
//! `lanista range rm`: the range, its config and who has access stay.
//!
//! Only a date that somebody has set for this range does that. When Lanista was down at the time, it is done later.

use crate::app::App;
use crate::dto::{ExpiryRequest, ExpiryResponse};
use crate::http::{Answer, ApiError, Ctx, fail, failed, json};
use crate::models::{Range, Table};
use crate::schedule::{busy, moment, rfc3339, zone_name};
use crate::{activity, proxmox, ranges};
use anyhow::{Context, bail, ensure};
use chrono::{DateTime, Local, NaiveDateTime, SubsecRound, TimeDelta, TimeZone, Utc};
use http::StatusCode;
use lanista_core::record::format_time;
use lanista_core::{DbResult, Proxmox};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
/// After a failure.
const TRY_AGAIN: TimeDelta = TimeDelta::minutes(30);
/// When people are warned.
const SOON: TimeDelta = TimeDelta::hours(24);
const MAX_DAYS: i64 = 3660;

/// `5d`, `12h`, `1w2d` or `1d12h30m`.
pub(crate) fn parse_in(text: &str) -> Option<TimeDelta> {
    let mut minutes: i64 = 0;
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit())?;
        let number: i64 = rest[..end].parse().ok()?;
        let unit = match rest.as_bytes()[end] {
            b'w' => 7 * 24 * 60,
            b'd' => 24 * 60,
            b'h' => 60,
            b'm' => 1,
            _ => return None,
        };
        minutes = minutes.checked_add(number.checked_mul(unit)?)?;
        rest = &rest[end + 1..];
    }
    TimeDelta::try_minutes(minutes).filter(|d| !text.is_empty() && *d <= TimeDelta::days(MAX_DAYS))
}

/// The end date that somebody asks for, always a full minute.
fn parse<Z: TimeZone>(
    request: &ExpiryRequest,
    zone: &Z,
    now: DateTime<Utc>,
) -> anyhow::Result<DateTime<Utc>> {
    let time = match (request.at.trim(), request.r#in.trim()) {
        ("", "") => bail!("an end date is needed: `at` a time, or `in` some days or hours"),
        ("", span) => {
            let Some(span) = parse_in(span) else {
                bail!(
                    "{span:?} is not a time from now: use weeks, days, hours and minutes, like 5d, 12h or 1d12h (10 years at most)"
                );
            };
            let time = now + span;
            // Rather a little later than what was asked for
            let seconds = time.timestamp().rem_euclid(60);
            time.trunc_subsecs(0) + TimeDelta::seconds((60 - seconds) % 60)
        }
        (at, "") => {
            let local = ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M"]
                .iter()
                .find_map(|format| NaiveDateTime::parse_from_str(at, format).ok());
            match (local, DateTime::parse_from_rfc3339(at)) {
                (Some(local), _) => moment(zone, local, true).to_utc(),
                (None, Ok(time)) => time.to_utc(),
                (None, Err(_)) => bail!(
                    "{at:?} is not a date with a time: use YYYY-MM-DD HH:MM in the time zone of the server ({})",
                    zone_name()
                ),
            }
        }
        _ => bail!("use either `at` or `in`, not both"),
    };
    ensure!(time > now, "the end date must be in the future");
    ensure!(
        time <= now + TimeDelta::days(MAX_DAYS),
        "the end date is more than 10 years away"
    );
    Ok(time)
}

/// `2027-01-08 18:00 (Europe/Berlin, UTC+01:00)`
fn readable(time: DateTime<Utc>) -> String {
    let time = time.with_timezone(&Local);
    format!(
        "{} ({}, UTC{})",
        time.format("%Y-%m-%d %H:%M"),
        zone_name(),
        time.format("%:z")
    )
}

fn describe(range: &Range, now: DateTime<Utc>) -> ExpiryResponse {
    let id = range.range_id();
    let empty = ExpiryResponse {
        range_id: id.into(),
        time_zone: zone_name(),
        ..Default::default()
    };
    let Some(time) = range.expires_at() else {
        return ExpiryResponse {
            message: format!("Range {id} has no end date: Lanista never deletes its VMs by itself"),
            ..empty
        };
    };
    let when = if time > now {
        format!("On {} Lanista deletes", readable(time))
    } else {
        format!(
            "The end date {} is reached. As soon as possible Lanista deletes",
            readable(time)
        )
    };
    ExpiryResponse {
        expires_at: rfc3339(&time.with_timezone(&Local)),
        soon: time - now <= SOON,
        error: range.expiry_error().into(),
        message: format!(
            "{when} ALL VMs of range {id} with everything on them. The range, its config and who has access stay"
        ),
        ..empty
    }
}

/// For the list of ranges.
pub fn of_range(range: &Range) -> Option<ExpiryResponse> {
    range.expires_at().map(|_| describe(range, Utc::now()))
}

/// With the names of the VMs, for those who are about to set the date.
fn describe_with_vms(ctx: &Ctx, range: &Range) -> Result<ExpiryResponse, ApiError> {
    let proxmox = proxmox::client_for_user(ctx)?;
    let vms = vms_of(&proxmox, range).map_err(failed("failed to get VMs for range"))?;
    let mut answer = describe(range, Utc::now());
    answer.vms = vms;
    answer.message += &match &answer.vms[..] {
        [] => ". It has no VMs now; those that it has then are deleted".to_owned(),
        vms => format!(". Now it has {}: {}", vms.len(), vms.join(", ")),
    };
    Ok(answer)
}

/// The names of the VMs that would be deleted. Without a pool there are none.
fn vms_of(proxmox: &Proxmox, range: &Range) -> anyhow::Result<Vec<String>> {
    let vms = match proxmox::read_vms_for_pool(proxmox, range.range_id()) {
        Err(e) if ranges::pool_is_gone(&e, range.range_id()) => Vec::new(),
        vms => vms?,
    };
    Ok(vms
        .into_iter()
        .map(|vm| format!("{} ({})", vm.name, vm.vmid))
        .collect())
}

fn bad_request(message: impl Into<String>) -> ApiError {
    fail(StatusCode::BAD_REQUEST, message)
}

/// `GET /range/expiry`. With `?at=` or `?in=` it says what setting this end date would do, and changes nothing.
pub fn get_expiry(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    let request = ExpiryRequest {
        at: ctx.query("at").into(),
        r#in: ctx.query("in").into(),
    };
    if request == ExpiryRequest::default() {
        return json(StatusCode::OK, &describe(&range, Utc::now()));
    }
    let time = parse(&request, &Local, Utc::now()).map_err(|e| bad_request(e.to_string()))?;
    range.set_time("expiresAt", time).set("expiryError", ""); // not saved
    json(StatusCode::OK, &describe_with_vms(ctx, &range)?)
}

/// Changes the end date, unless it is too late.
fn change(ctx: &Ctx, time: Option<DateTime<Utc>>) -> Result<Range, ApiError> {
    let id = ctx.range()?.id().to_owned();
    ctx.app.db.transaction(|db| {
        let mut range = Range::by_id(db, &id)?
            .ok_or_else(|| fail(StatusCode::NOT_FOUND, "The range does not exist any more"))?;
        let reached = range.expires_at().is_some_and(|t| t <= Utc::now());
        if reached && range.range_state() == ranges::DESTROYING {
            return Err(fail(
                StatusCode::CONFLICT,
                "The end date is reached, and the VMs of the range are being deleted now",
            ));
        }
        let time = time.map_or(String::new(), format_time);
        range.set("expiresAt", time).set("expiryError", "");
        db.save(&mut range)?;
        Ok(range)
    })
}

/// `PUT /range/expiry`
pub fn put_expiry(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    let body: ExpiryRequest = ctx
        .json()
        .map_err(|e| bad_request(format!("invalid body: {e}")))?;
    let time = parse(&body, &Local, Utc::now()).map_err(|e| bad_request(e.to_string()))?;
    // First, so that nothing is set when nobody can say what it is about
    range.set_time("expiresAt", time).set("expiryError", "");
    let answer = describe_with_vms(ctx, &range)?;
    change(ctx, Some(time))?;
    ctx.about.lock().push(readable(time));
    json(StatusCode::OK, &answer)
}

/// `DELETE /range/expiry`
pub fn delete_expiry(ctx: &Ctx) -> Answer {
    json(StatusCode::OK, &describe(&change(ctx, None)?, Utc::now()))
}

/// Where deleting failed: when to try again, by the ID of the record. After a restart Lanista tries at once.
#[derive(Default)]
struct Failures(Mutex<HashMap<String, DateTime<Utc>>>);

/// Looks at all ranges once.
fn check(app: &App, now: DateTime<Utc>) -> anyhow::Result<()> {
    let failures = app.state::<Failures>();
    let reached = "expiresAt != '' AND expiresAt <= ?";
    for range in Range::select(&app.db, reached, &[&format_time(now)])? {
        // A new date has no error yet
        let wait = failures.0.lock().get(range.id()).is_some_and(|t| now < *t);
        if wait && !range.expiry_error().is_empty() {
            continue;
        }
        let id = range.range_id();
        if let Some(why) = busy(app, &range)? {
            tracing::debug!("the end date of range {id} waits, because {why}");
            continue;
        }
        let Err(e) = expire(app, &range) else {
            failures.0.lock().remove(range.id());
            continue;
        };
        failures.0.lock().insert(range.id().into(), now + TRY_AGAIN);
        let error = format!("{e:#}");
        if error != range.expiry_error() {
            tracing::error!("the end date of range {id} is reached, but: {error}");
        }
        app.db.sql().execute(
            "UPDATE ranges SET expiryError = ? WHERE id = ? AND expiresAt = ?",
            [&error, range.id(), range.get_str("expiresAt")],
        )?;
    }
    Ok(())
}

/// Deletes the VMs of a range whose end date is reached, and then the date.
fn expire(app: &App, range: &Range) -> anyhow::Result<()> {
    let id = range.range_id();
    let proxmox = app.root_proxmox()?;
    let vms = vms_of(&proxmox, range).context("cannot list its VMs")?;
    if vms.is_empty() {
        tracing::info!("the end date of range {id} is reached; it has no VMs");
        return Ok(clear(app, range)?);
    }
    // Somebody may have changed the date or started a deploy just now, and nobody may start one from here on
    let ours = app.db.transaction(|db| -> DbResult<bool> {
        let Some(mut now) = Range::by_id(db, range.id())? else {
            return Ok(false);
        };
        let same =
            now.expires_at() == range.expires_at() && now.range_state() == range.range_state();
        if same {
            now.set("rangeState", ranges::DESTROYING);
            db.save(&mut now)?;
        }
        Ok(same)
    })?;
    if !ours {
        return Ok(());
    }
    tracing::info!(
        "the end date of range {id} is reached: deleting {}",
        vms.join(", ")
    );
    ranges::destroy_vms_and_finish(app, &proxmox, range, &[])
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
    clear(app, range)?;
    let details = format!("the end date was reached; {}", vms.join(", "));
    activity::note_own(app, "deleted all VMs", id, &details);
    Ok(())
}

/// Removes the date that was reached, but not a new one that somebody has set in the meantime.
fn clear(app: &App, range: &Range) -> DbResult<()> {
    app.db.sql().execute(
        "UPDATE ranges SET expiresAt = '', expiryError = '' WHERE id = ? AND expiresAt = ?",
        [range.id(), range.get_str("expiresAt")],
    )?;
    Ok(())
}

/// The ranges that could not be deleted, for the alerts: ID and text.
pub fn problems(app: &App) -> DbResult<Vec<(String, String)>> {
    let failed = Range::select(&app.db, "expiresAt != '' AND expiryError != ''", &[])?;
    Ok(failed
        .iter()
        .map(|range| {
            let id = range.range_id();
            let since = range.expires_at().map(readable).unwrap_or_default();
            let text = format!(
                "The end date of range {id} was {since}, but Lanista cannot delete its VMs: {}. It tries again every {} minutes",
                range.expiry_error(),
                TRY_AGAIN.num_minutes()
            );
            (format!("expiry:{id}"), text)
        })
        .collect())
}

/// After a restore: the backup may be older than the end date, and somebody may have changed or removed the date since.
/// Nothing is deleted because of it. Returns the ranges whose date was removed.
pub fn forget_reached(app: &App, now: DateTime<Utc>) -> DbResult<Vec<String>> {
    let reached = Range::select(
        &app.db,
        "expiresAt != '' AND expiresAt <= ?",
        &[&format_time(now)],
    )?;
    for range in &reached {
        clear(app, range)?;
    }
    Ok(reached.iter().map(|r| r.range_id().to_owned()).collect())
}

/// Checks every minute, in one of the two services only.
pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let weak = Arc::downgrade(app); // the app has the scheduler, and would never end
    app.scheduler
        .register("lanista-expiry", MINUTE, move || match weak.upgrade() {
            Some(app) => check(&app, Utc::now()),
            None => Ok(()),
        });
}

#[cfg(test)]
mod tests;
