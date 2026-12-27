//! Turns the VMs of ranges on and off at fixed times, for example on at 08:00 and off at 18:00 from Monday to Friday.
//!
//! The times are those of the server's time zone. Lanista acts once at each time, so a person who turns a VM on or off
//! afterwards is left alone. When it could not act in time, it still does within `LATE`.

use crate::app::App;
use crate::dto::{ScheduleRequest, ScheduleResponse};
use crate::http::{Answer, Ctx, fail, json};
use crate::models::{GoldenRange, Range, Table};
use crate::{activity, antisandbox, power, processes, ranges, vms};
use anyhow::{Context, bail, ensure};
use chrono::{DateTime, Datelike, Days, Local, LocalResult, NaiveDateTime, NaiveTime};
use chrono::{SecondsFormat, TimeDelta, TimeZone, Utc, Weekday};
use http::StatusCode;
use lanista_core::record::format_time;
use lanista_core::{DbError, DbResult};
use std::fmt::Display;
use std::sync::Arc;
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
const LATE: TimeDelta = TimeDelta::minutes(15);
/// How many ranges are turned on or off at once. Windows can need minutes, and the others must not get too late.
const AT_ONCE: usize = 16;
const WEEK: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Switch {
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq)]
struct Schedule {
    start: Option<NaiveTime>,
    stop: Option<NaiveTime>,
    /// In the order of the week.
    days: Vec<Weekday>,
}

/// The name of the server's time zone, for example `Europe/Berlin`.
pub fn zone_name() -> String {
    let set = std::env::var("TZ").ok().filter(|name| !name.is_empty());
    set.or_else(|| iana_time_zone::get_timezone().ok())
        .unwrap_or_else(|| Local::now().format("UTC%:z").to_string())
}

/// The moment when the clocks show this time. A time that is skipped in spring is the first one after the gap. One that
/// comes twice in autumn is the first, or the second with `latest`.
pub fn moment<Z: TimeZone>(zone: &Z, mut time: NaiveDateTime, latest: bool) -> DateTime<Z> {
    // The longest gap ever was a day
    for _ in 0..=24 * 60 {
        match zone.from_local_datetime(&time) {
            LocalResult::Single(t) => return t,
            LocalResult::Ambiguous(first, second) => return if latest { second } else { first },
            LocalResult::None => time += TimeDelta::minutes(1),
        }
    }
    zone.from_utc_datetime(&time)
}

/// With the difference to UTC: `2027-01-04T08:00:00+01:00`.
pub fn rfc3339<Z: TimeZone<Offset: Display>>(time: &DateTime<Z>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn parse_clock(text: &str) -> anyhow::Result<Option<NaiveTime>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let time = NaiveTime::parse_from_str(text, "%H:%M");
    let time = time.with_context(|| {
        format!("{text:?} is not a time: use hours and minutes, from 00:00 to 23:59")
    });
    time.map(Some)
}

/// `mon`, `Monday`, or several like `mon-fri`. `sat-mon` goes over the end of the week.
fn parse_days(texts: &[String]) -> anyhow::Result<Vec<Weekday>> {
    let day = |text: &str| {
        let day = text.trim().parse::<Weekday>();
        day.map_err(|_| {
            anyhow::anyhow!(
                "{text:?} is not a day: use mon, tue, wed, thu, fri, sat, sun, or mon-fri"
            )
        })
    };
    let mut found = Vec::new();
    for text in texts.iter().flat_map(|t| t.split(',')) {
        let (first, last) = text.split_once('-').unwrap_or((text, text));
        let (mut one, last) = (day(first)?, day(last)?);
        found.push(one);
        while one != last {
            one = one.succ();
            found.push(one);
        }
    }
    let every = found.is_empty();
    Ok(WEEK
        .into_iter()
        .filter(|d| every || found.contains(d))
        .collect())
}

fn day_name(day: Weekday) -> String {
    day.to_string().to_lowercase()
}

/// `every day`, `mon-fri` or `mon, wed, thu`.
fn describe_days(days: &[Weekday]) -> String {
    if days.len() == WEEK.len() {
        return "every day".into();
    }
    if let [first, .., last] = days
        && days.len() > 2
        && last.days_since(*first) as usize == days.len() - 1
    {
        return format!("{}-{}", day_name(*first), day_name(*last));
    }
    let names: Vec<_> = days.iter().copied().map(day_name).collect();
    names.join(", ")
}

impl Schedule {
    fn parse(request: &ScheduleRequest) -> anyhow::Result<Self> {
        let schedule = Self {
            start: parse_clock(&request.start)?,
            stop: parse_clock(&request.stop)?,
            days: parse_days(&request.days)?,
        };
        if schedule.start.is_none() && schedule.stop.is_none() {
            bail!("a start time, a stop time or both are needed");
        }
        ensure!(
            schedule.start != schedule.stop,
            "the start and the stop time are the same"
        );
        Ok(schedule)
    }

    /// That of a range, if it has one.
    fn of(range: &Range) -> Option<Self> {
        let saved = serde_json::from_value(range.schedule().clone()).ok()?;
        Self::parse(&saved).ok()
    }

    fn to_request(&self) -> ScheduleRequest {
        let text =
            |time: Option<NaiveTime>| time.map_or(String::new(), |t| t.format("%H:%M").to_string());
        ScheduleRequest {
            start: text(self.start),
            stop: text(self.stop),
            days: self.days.iter().copied().map(day_name).collect(),
        }
    }

    /// After midnight: the stop belongs to the start of the day before.
    fn stops_next_day(&self) -> bool {
        self.start.is_some_and(|start| Some(start) > self.stop) && self.stop.is_some()
    }

    /// Everything after `from` and until `to`, in order.
    fn between<Z: TimeZone>(
        &self,
        zone: &Z,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Vec<(DateTime<Z>, Switch)> {
        let mut found = Vec::new();
        // A stop can belong to the day before, and a time in the gap of spring moves
        let mut day = from.with_timezone(zone).date_naive() - Days::new(2);
        let last = to.with_timezone(zone).date_naive();
        while day <= last {
            if self.days.contains(&day.weekday()) {
                let stop_day = day + Days::new(u64::from(self.stops_next_day()));
                let on = self.start.map(|t| (day.and_time(t), Switch::On));
                let off = self.stop.map(|t| (stop_day.and_time(t), Switch::Off));
                found.extend(on.into_iter().chain(off));
            }
            day = day + Days::new(1);
        }
        // Two times in the same gap become the same moment: then the later one counts
        found.sort_by_key(|(time, _)| *time);
        let found = found
            .into_iter()
            .map(|(time, what)| (moment(zone, time, false), what));
        found
            .filter(|(time, _)| from < time.to_utc() && time.to_utc() <= to)
            .collect()
    }

    fn describe(&self, zone: &str) -> String {
        let time = |t: NaiveTime| t.format("%H:%M");
        let what = match (self.start, self.stop) {
            (Some(start), Some(stop)) => format!(
                "on at {} and off at {}{}",
                time(start),
                time(stop),
                if self.stops_next_day() {
                    " on the next day"
                } else {
                    ""
                }
            ),
            (Some(start), None) => format!("on at {}", time(start)),
            (None, stop) => format!(
                "off at {}",
                stop.map(time).map_or(String::new(), |t| t.to_string())
            ),
        };
        format!(
            "The VMs go {what}, {} (time zone: {zone})",
            describe_days(&self.days)
        )
    }
}

fn describe<Z: TimeZone<Offset: Display>>(
    range: &Range,
    zone: &Z,
    now: DateTime<Utc>,
) -> ScheduleResponse {
    let name = zone_name();
    let empty = ScheduleResponse {
        range_id: range.range_id().into(),
        time_zone: name.clone(),
        message: format!("This range has no schedule (time zone: {name})"),
        ..Default::default()
    };
    let Some(schedule) = Schedule::of(range) else {
        return empty;
    };
    let next = schedule.between(zone, now, now + TimeDelta::days(9));
    let next = |what: Switch| {
        let found = next.iter().find(|(_, w)| *w == what);
        found.map_or(String::new(), |(time, _)| rfc3339(time))
    };
    let ScheduleRequest { start, stop, days } = schedule.to_request();
    ScheduleResponse {
        start,
        stop,
        days,
        next_start: next(Switch::On),
        next_stop: next(Switch::Off),
        message: schedule.describe(&name),
        ..empty
    }
}

/// For the list of ranges.
pub fn of_range(range: &Range) -> Option<ScheduleResponse> {
    Schedule::of(range).map(|_| describe(range, &Local, Utc::now()))
}

fn answer(range: &Range) -> Answer {
    json(StatusCode::OK, &describe(range, &Local, Utc::now()))
}

/// `GET /range/schedule`
pub fn get_schedule(ctx: &Ctx) -> Answer {
    answer(&ctx.range()?)
}

/// `PUT /range/schedule`: replaces the whole schedule.
pub fn put_schedule(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    let bad_request = |message| fail(StatusCode::BAD_REQUEST, message);
    let body: ScheduleRequest = ctx
        .json()
        .map_err(|e| bad_request(format!("invalid body: {e}")))?;
    let schedule = Schedule::parse(&body).map_err(|e| bad_request(e.to_string()))?;
    let now = Utc::now();
    range
        .set_json("schedule", &schedule.to_request())
        .set_time("scheduleDone", now); // only what comes from now on
    ctx.app.db.save(&mut range)?;
    ctx.about.lock().push(schedule.describe(&zone_name()));
    answer(&range)
}

/// `DELETE /range/schedule`
pub fn delete_schedule(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    range.set("schedule", serde_json::Value::Null);
    ctx.app.db.save(&mut range)?;
    answer(&range)
}

/// Why the VMs of a range must be left alone now.
pub fn busy(app: &App, range: &Range) -> anyhow::Result<Option<&'static str>> {
    let state = range.range_state();
    if state == ranges::DEPLOYING {
        return Ok(Some("it is being deployed"));
    }
    if state == ranges::DESTROYING {
        return Ok(Some("its VMs are being deleted"));
    }
    if antisandbox::is_working(&app.db, range)? {
        return Ok(Some("anti-sandbox is changing a VM"));
    }
    let copies = GoldenRange::select(
        &app.db,
        "source_range = ? AND status = 'creating'",
        &[&range.range_id()],
    )?;
    // An older one was interrupted, see `golden::delete_golden`
    let recent = |g: &GoldenRange| {
        g.updated()
            .is_some_and(|t| Utc::now() - t < TimeDelta::hours(3))
    };
    if copies.iter().any(recent) {
        return Ok(Some("a golden range is being made of it"));
    }
    if !processes::of_range(app, range.range_id())?.is_empty() {
        return Ok(Some("a playbook is running"));
    }
    Ok(None)
}

/// What the schedule of a range asks for now, if it was not done yet.
fn due<Z: TimeZone>(
    range: &Range,
    zone: &Z,
    now: DateTime<Utc>,
) -> Option<(DateTime<Utc>, Switch)> {
    let schedule = Schedule::of(range)?;
    // A time in the future is from before somebody corrected the clock of the server
    let done = range.schedule_done().filter(|done| *done <= now);
    let from = done.map_or(now - LATE, |done| done.max(now - LATE));
    // Off and on again shortly after another, while Lanista was down: only the last one matters
    let (time, what) = schedule.between(zone, from, now).pop()?;
    Some((time.to_utc(), what))
}

/// Notes that a time was dealt with. False: somebody changed the schedule or uses the range in the meantime.
fn claim(app: &App, range: &Range, time: DateTime<Utc>) -> DbResult<bool> {
    app.db.transaction(|db| {
        let Some(now) = Range::by_id(db, range.id())? else {
            return Ok(false);
        };
        let same = now.schedule() == range.schedule()
            && now.schedule_done() == range.schedule_done()
            && ![ranges::DEPLOYING, ranges::DESTROYING].contains(&now.range_state());
        if same {
            db.sql()
                .execute(
                    "UPDATE ranges SET scheduleDone = ? WHERE id = ?",
                    [&format_time(time), range.id()],
                )
                .map_err(DbError::from)?;
        }
        Ok(same)
    })
}

/// Looks at all ranges once.
fn check<Z: TimeZone>(app: &App, zone: &Z, now: DateTime<Utc>) -> anyhow::Result<()> {
    let mut work = Vec::new();
    for range in Range::select(&app.db, "schedule IS NOT NULL", &[])? {
        let Some((time, what)) = due(&range, zone, now) else {
            continue;
        };
        if let Some(why) = busy(app, &range)? {
            if now - time > LATE - TimeDelta::minutes(1) {
                let id = range.range_id();
                tracing::warn!("schedule: range {id}: skipped {what:?} of {time}, because {why}");
            }
            continue;
        }
        work.push((range, time, what));
    }
    if work.is_empty() {
        return Ok(());
    }
    let proxmox = app.root_proxmox()?;
    let mut all = proxmox.resources("vm").context("cannot list the VMs")?;
    all.retain(|vm| vm.r#type == "qemu" && !vm.template);
    vms::at_once(&work, AT_ONCE, |(range, time, what)| {
        let id = range.range_id();
        match claim(app, range, *time) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => return tracing::error!("schedule: range {id}: {e}"),
        }
        let status = match what {
            Switch::On => "stopped",
            Switch::Off => "running",
        };
        let ours = all.iter().filter(|vm| vm.pool == id && vm.status == status);
        let vmids: Vec<i64> = ours.map(|vm| vm.vmid).collect();
        if *what == Switch::On {
            // Nobody has used the range all night: the automatic shutdown must not turn it off again at once
            let sql = "UPDATE ranges SET lastActive = ? WHERE id = ?";
            let done = app.db.sql().execute(sql, [&format_time(now), range.id()]);
            if let Err(e) = done {
                tracing::error!("schedule: range {id}: {e}");
            }
        }
        if vmids.is_empty() {
            return;
        }
        tracing::info!(
            "schedule: range {id}: turning {} VM(s) {what:?}",
            vmids.len()
        );
        let errors = match what {
            Switch::On => power::act_on_vms(&proxmox, &vmids, "start").1,
            Switch::Off => power::turn_off(&proxmox, &vmids).err().unwrap_or_default(),
        };
        let mut details = format!("schedule, {} VMs", vmids.len());
        if !errors.is_empty() {
            details += &format!(", {} failed", errors.len());
            tracing::error!("schedule: range {id}: {}", errors.join("; "));
        }
        let action = match what {
            Switch::On => "turned VMs on",
            Switch::Off => "shut VMs down",
        };
        activity::note_own(app, action, id, &details);
    });
    Ok(())
}

/// Checks every minute, in one of the two services only.
pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let weak = Arc::downgrade(app); // the app has the scheduler, and would never end
    app.scheduler
        .register("lanista-schedule", MINUTE, move || match weak.upgrade() {
            Some(app) => check(&app, &Local, Utc::now()),
            None => Ok(()),
        });
}

#[cfg(test)]
pub(crate) mod tests;
