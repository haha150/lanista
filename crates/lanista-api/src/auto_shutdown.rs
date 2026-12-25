//! Turns off ranges that nobody uses.
//!
//! A range is in use when its API was used (the middleware writes that to `lastActive`), when it was deployed, or when
//! somebody is connected to one of its VMs with remote desktop or SSH, which the guest agent of the VM tells.

use crate::app::App;
use crate::dto;
use crate::http::{Answer, Ctx, fail, json};
use crate::models::{Range, Table};
use crate::{power, proxmox, vms};
use anyhow::bail;
use chrono::{DateTime, Utc};
use http::StatusCode;
use lanista_core::config::parse_duration;
use lanista_core::record::format_time;
use lanista_core::{DbError, Proxmox};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
/// How often the VMs of an idle range are asked whether somebody is connected.
const USE_CHECK_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// The setting of a range: nothing (the default of the server counts), or a time, where 0 means never.
fn parse_timeout(text: &str) -> anyhow::Result<Option<Duration>> {
    let text = text.trim().to_lowercase();
    match text.as_str() {
        "" => return Ok(None),
        "0" | "off" | "disabled" | "never" => return Ok(Some(Duration::ZERO)),
        _ => {}
    }
    match parse_duration(&text) {
        None => bail!("invalid timeout {text:?}: use a duration like 30m or 4h, or 0 to disable"),
        Some(d) if d < MINUTE => bail!("timeout {text:?} is too short: the minimum is 1m"),
        d => Ok(d),
    }
}

fn effective_timeout(default: Duration, of_range: &str) -> Duration {
    parse_timeout(of_range).ok().flatten().unwrap_or(default)
}

/// As Go writes it: `1h0m0s`.
fn format_timeout(d: Duration) -> String {
    let seconds = d.as_secs_f64() % 60.0;
    match (d.as_secs() / 3600, d.as_secs() / 60 % 60) {
        _ if d.is_zero() => "disabled".into(),
        (0, 0) => format!("{seconds}s"),
        (0, m) => format!("{m}m{seconds}s"),
        (h, m) => format!("{h}h{m}m{seconds}s"),
    }
}

/// Has nobody used the range for longer than this?
fn is_idle(range: &Range, now: DateTime<Utc>, timeout: Duration) -> bool {
    if timeout.is_zero() || ["DEPLOYING", "WAITING"].contains(&range.range_state()) {
        return false;
    }
    // Nothing is known about a range that was never used
    let last = range.last_active().max(range.last_deployment());
    last.is_some_and(|last| (now - last).to_std().is_ok_and(|idle| idle > timeout))
}

fn answer(app: &App, range: &Range) -> Answer {
    let default = app.config().inactivity_shutdown_timeout;
    let own = range.inactivity_shutdown_timeout();
    json(
        StatusCode::OK,
        &dto::AutoShutdownResponse {
            auto_shutdown_timeout: dto::AutoShutdownDetail {
                server_default: format_timeout(default),
                range_override: own.into(),
                effective: format_timeout(effective_timeout(default, own)),
            },
        },
    )
}

pub fn get_auto_shutdown(ctx: &Ctx) -> Answer {
    answer(&ctx.app, &ctx.range()?)
}

pub fn put_auto_shutdown(ctx: &Ctx) -> Answer {
    let mut range = ctx.range()?;
    let bad_request = |message| fail(StatusCode::BAD_REQUEST, message);
    let body: dto::AutoShutdownRequest = ctx
        .json()
        .map_err(|e| bad_request(format!("invalid body: {e}")))?;
    let timeout = body.auto_shutdown_timeout.trim();
    parse_timeout(timeout).map_err(|e| bad_request(e.to_string()))?;
    range.set("inactivityShutdownTimeout", timeout);
    ctx.app.db.save(&mut range)?;
    answer(&ctx.app, &range)
}

/// What the job needs from Proxmox; the tests have another one.
trait Power {
    fn running_vms(&self, pool: &str) -> anyhow::Result<Vec<i64>>;
    /// Is somebody connected to one of them?
    fn in_use(&self, vmids: &[i64]) -> bool;
    fn power_off(&self, vmids: &[i64]) -> Result<(), Vec<String>>;
}

impl Power for Proxmox {
    fn running_vms(&self, pool: &str) -> anyhow::Result<Vec<i64>> {
        let mut vms = self.resources("vm")?;
        vms.retain(|r| {
            r.r#type == "qemu" && r.pool == pool && r.status == "running" && !r.template
        });
        Ok(vms.iter().map(|r| r.vmid).collect())
    }

    fn in_use(&self, vmids: &[i64]) -> bool {
        let used = AtomicBool::new(false);
        // Not all at once: starting PowerShell in every VM would load the server
        vms::at_once(vmids, 4, |id| {
            if used.load(Relaxed) {
                return;
            }
            match remote_connections(self, *id) {
                Ok(0) => {}
                Ok(_) => used.store(true, Relaxed),
                // Without a guest agent nothing can be known, and such VMs must not keep every range on
                Err(e) => tracing::debug!(
                    "auto-shutdown: VM {id} does not say whether it is in use: {e:#}"
                ),
            }
        });
        used.into_inner()
    }

    fn power_off(&self, vmids: &[i64]) -> Result<(), Vec<String>> {
        // A VM that does not react is powered off: this is about freeing resources
        if power::act_on_vms(self, vmids, "shutdown").1.is_empty() {
            return Ok(());
        }
        match power::act_on_vms(self, vmids, "stop").1 {
            errors if errors.is_empty() => Ok(()),
            errors => Err(errors),
        }
    }
}

/// Remote desktop and SSH connections of a VM. A login itself says nothing: Lanista logs Windows in at boot, and newer
/// Linux versions keep no list of logins.
fn remote_connections(proxmox: &Proxmox, vmid: i64) -> anyhow::Result<u32> {
    let vm = proxmox::find_vm(proxmox, vmid)?;
    let command: &[&str] = if vm.os_info()?.id == "mswindows" {
        &[
            "powershell",
            "-NoProfile",
            "-Command",
            "@(Get-NetTCPConnection -LocalPort 22,3389 -State Established -ErrorAction SilentlyContinue).Count",
        ]
    } else {
        &[
            "sh",
            "-c",
            "ss -Htn state established '( sport = :22 or sport = :3389 )' | wc -l",
        ]
    };
    let result = vm.exec(command, Duration::from_secs(40))?;
    Ok(result.out_data.trim().parse()?)
}

/// When the VMs of a range were last asked, by the ID of its record.
#[derive(Default)]
struct UseChecks(Mutex<HashMap<String, DateTime<Utc>>>);

/// Looks at all ranges once. Returns the IDs of those that were turned off.
fn check_ranges(app: &App, power: &dyn Power, now: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    let default = app.config().inactivity_shutdown_timeout;
    let checks = app.state::<UseChecks>();
    let mut stopped = Vec::new();
    for range in Range::all(&app.db)? {
        let id = range.range_id();
        let timeout = effective_timeout(default, range.inactivity_shutdown_timeout());
        // Look before the time is up too: otherwise a range could go off right after a long session ends
        if timeout.is_zero() || !is_idle(&range, now, timeout.min(USE_CHECK_INTERVAL)) {
            continue;
        }
        let last = checks.0.lock().get(range.id()).copied();
        let just_asked =
            |last: DateTime<Utc>| (now - last).to_std().is_ok_and(|d| d < USE_CHECK_INTERVAL);
        if !is_idle(&range, now, timeout) && last.is_some_and(just_asked) {
            continue;
        }
        checks.0.lock().insert(range.id().into(), now);
        let vms = match power.running_vms(id) {
            Ok(vms) if vms.is_empty() => continue,
            Ok(vms) => vms,
            Err(e) => {
                tracing::warn!("auto-shutdown: cannot list the VMs of range {id}: {e:#}");
                continue;
            }
        };
        if power.in_use(&vms) {
            let sql = "UPDATE ranges SET lastActive = ? WHERE id = ?";
            let changed = app.db.sql().execute(sql, [&format_time(now), range.id()]);
            changed.map_err(DbError::from)?;
            continue;
        }
        // The check takes a while. Somebody may have started to use or deploy the range since
        let Some(range) = Range::by_id(&app.db, range.id())? else {
            continue;
        };
        let timeout = effective_timeout(default, range.inactivity_shutdown_timeout());
        if !is_idle(&range, now, timeout) {
            continue;
        }
        tracing::info!(
            "auto-shutdown: range {id} inactive for over {}, powering off {} VM(s)",
            format_timeout(timeout),
            vms.len()
        );
        match power.power_off(&vms) {
            Ok(()) => stopped.push(id.to_owned()),
            Err(errors) => tracing::error!(
                "auto-shutdown: range {id}: {} VM(s) failed to power off: {}",
                errors.len(),
                errors[0]
            ),
        }
    }
    Ok(stopped)
}

/// Checks every minute, in one of the two services only.
pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return;
    }
    let weak = Arc::downgrade(app); // the app has the scheduler, and would never end
    app.scheduler
        .register("lanista-auto-shutdown", MINUTE, move || {
            if let Some(app) = weak.upgrade() {
                check_ranges(&app, &app.root_proxmox()?, Utc::now())?;
            }
            Ok(())
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::proxmox::pretend;
    use serde_json::json;

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn timeouts() {
        for (text, want) in [
            ("", None),
            ("0", Some(0)),
            ("OFF", Some(0)),
            ("4h", Some(4 * 60)),
            (" 30m ", Some(30)),
        ] {
            let want = want.map(|m| m * MINUTE);
            assert_eq!(parse_timeout(text).unwrap(), want, "{text:?}");
        }
        assert!(parse_timeout("10s").is_err() && parse_timeout("soon").is_err());
        assert_eq!(effective_timeout(2 * HOUR, ""), 2 * HOUR);
        assert_eq!(effective_timeout(2 * HOUR, "0"), Duration::ZERO);
        assert_eq!(effective_timeout(HOUR, "garbage"), HOUR);
        assert_eq!(effective_timeout(Duration::ZERO, "1h"), HOUR);
        for (d, want) in [
            (HOUR, "1h0m0s"),
            (90 * MINUTE + Duration::from_millis(1500), "1h30m1.5s"),
            (30 * MINUTE, "30m0s"),
            (Duration::ZERO, "disabled"),
        ] {
            assert_eq!(format_timeout(d), want);
        }
    }

    #[test]
    fn idle_ranges() {
        let now = Utc::now();
        let ago = |minutes: u32| format_time(now - minutes * MINUTE);
        for (what, active, deployed, timeout, state, want) in [
            ("idle", ago(120), "".into(), HOUR, "SUCCESS", true),
            ("used", ago(30), "".into(), HOUR, "SUCCESS", false),
            ("deployed", ago(300), ago(10), HOUR, "SUCCESS", false),
            (
                "off",
                ago(3000),
                "".into(),
                Duration::ZERO,
                "SUCCESS",
                false,
            ),
            ("deploying", ago(300), "".into(), HOUR, "DEPLOYING", false),
            ("never used", "".into(), "".into(), HOUR, "SUCCESS", false),
        ] {
            let mut range = Range::create();
            range
                .set("lastActive", active)
                .set("lastDeployment", deployed)
                .set("rangeState", state);
            assert_eq!(is_idle(&range, now, timeout), want, "{what}");
        }
    }

    struct Pretend {
        in_use: bool,
        /// Somebody uses the API of the range while the VMs are asked.
        meanwhile: Option<Arc<App>>,
        stopped: Mutex<Vec<i64>>,
    }

    impl Power for Pretend {
        fn running_vms(&self, pool: &str) -> anyhow::Result<Vec<i64>> {
            Ok(if pool == "IDLE" {
                vec![201, 202]
            } else {
                vec![301]
            })
        }
        fn in_use(&self, _: &[i64]) -> bool {
            if let Some(app) = &self.meanwhile {
                let sql = "UPDATE ranges SET lastActive = ?";
                app.db
                    .sql()
                    .execute(sql, [format_time(Utc::now())])
                    .unwrap();
            }
            self.in_use
        }
        fn power_off(&self, vmids: &[i64]) -> Result<(), Vec<String>> {
            self.stopped.lock().extend(vmids);
            Ok(())
        }
    }

    #[test]
    fn only_unused_ranges_go_off() {
        let t = testing::app("inactivity_shutdown_timeout: 1h\n");
        let now = Utc::now();
        for (i, (id, minutes, own)) in [("IDLE", 180, ""), ("BUSY", 5, ""), ("OPTOUT", 540, "0")]
            .into_iter()
            .enumerate()
        {
            let mut range = t.range(id, i as i64 + 2);
            range
                .set("lastActive", format_time(now - minutes * MINUTE))
                .set("inactivityShutdownTimeout", own);
            t.db.save(&mut range).unwrap();
        }
        let power = |in_use, meanwhile| Pretend {
            in_use,
            meanwhile,
            stopped: Mutex::default(),
        };
        let idle_since = |now: DateTime<Utc>| {
            let range = Range::find(&t.db, "rangeID", "IDLE").unwrap().unwrap();
            now - range.last_active().unwrap()
        };

        let p = power(false, None);
        assert_eq!(check_ranges(&t, &p, now).unwrap(), ["IDLE"]);
        assert_eq!(*p.stopped.lock(), [201, 202]);

        // Somebody who is connected keeps the range on
        let p = power(true, None);
        assert!(check_ranges(&t, &p, now).unwrap().is_empty());
        assert!(p.stopped.lock().is_empty());
        assert!(idle_since(now).num_seconds() < 1);
        // and that is noticed before the time is up, so the hour starts when they leave
        let later = now + 50 * MINUTE;
        check_ranges(&t, &p, later).unwrap();
        assert!(idle_since(later).num_seconds() < 1);

        // Or somebody who comes while the VMs are asked
        let sql = "UPDATE ranges SET lastActive = ?";
        let long_ago = format_time(now - 3 * HOUR);
        t.db.sql().execute(sql, [long_ago]).unwrap();
        let p = power(false, Some(t.app.clone()));
        assert!(check_ranges(&t, &p, now).unwrap().is_empty());
        assert!(p.stopped.lock().is_empty());
    }

    #[test]
    fn connections() {
        let pve = pretend::start(|what, body| {
            let windows = what.contains("/101/");
            Ok(match what {
                "GET /cluster/resources?type=vm" => json!([
                    {"type": "qemu", "vmid": 101, "node": "pve", "pool": "A", "status": "running"},
                    {"type": "qemu", "vmid": 102, "node": "pve", "pool": "A", "status": "running"},
                    {"type": "qemu", "vmid": 103, "node": "pve", "pool": "A", "status": "stopped"},
                    {"type": "qemu", "vmid": 104, "node": "pve", "pool": "B", "status": "running"}]),
                w if w.ends_with("get-osinfo") && w.contains("/104/") => {
                    return Err("no agent".into());
                }
                w if w.ends_with("get-osinfo") => {
                    json!({"result": {"id": if windows { "mswindows" } else { "debian" }}})
                }
                w if w.ends_with("/agent/exec") => {
                    assert_eq!(
                        body["command"][0],
                        if windows { "powershell" } else { "sh" }
                    );
                    json!({"pid": 1})
                }
                w if w.contains("exec-status") => {
                    json!({"exited": 1, "exitcode": 0, "out-data": if windows { "0\r\n" } else { "2\n" }})
                }
                _ => json!({}),
            })
        });
        let proxmox = pve.app("").root_proxmox().unwrap();
        assert_eq!(proxmox.running_vms("A").unwrap(), [101, 102]);
        assert!(!proxmox.in_use(&[101, 104]));
        assert!(proxmox.in_use(&[101, 102]));
    }

    #[test]
    fn setting_of_a_range() {
        let t = testing::app("inactivity_shutdown_timeout: 1h\n");
        let (_, key) = t.user("ALI", 2, false);
        let path = "/range/auto-shutdown";
        let (_, answer) = t.call("GET", path, &key, json!(null));
        let want = json!({"serverDefault": "1h0m0s", "rangeOverride": "", "effective": "1h0m0s"});
        assert_eq!(answer["autoShutdownTimeout"], want);
        let put = |text: &str| t.call("PUT", path, &key, json!({"autoShutdownTimeout": text}));
        assert_eq!(put("5s").0, 400);
        assert_eq!(
            put(" 0").1["autoShutdownTimeout"],
            json!({"serverDefault": "1h0m0s", "rangeOverride": "0", "effective": "disabled"})
        );
        assert_eq!(put("4h").1["autoShutdownTimeout"]["effective"], "4h0m0s");
        let (_, answer) = t.call("GET", path, &key, json!(null));
        assert_eq!(answer["autoShutdownTimeout"]["rangeOverride"], "4h");

        let (mut bob, key) = t.user("BOB", 3, false);
        bob.set("ranges", json!([])).set("defaultRangeID", "");
        t.db.save(&mut bob).unwrap();
        for method in ["GET", "PUT"] {
            let body = json!({"autoShutdownTimeout": "4h"});
            assert_eq!(t.call(method, path, &key, body).0, 404, "{method}");
        }
    }
}
