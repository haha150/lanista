use super::*;
use crate::app::testing::TestApp;
use crate::models::HiddenVm;
use crate::proxmox::pretend::{self, Pretend};
use chrono::{FixedOffset, NaiveDate};
use parking_lot::Mutex;
use serde_json::{Value, json};

/// Berlin in 2027: summer time from 28 March to 31 October, always at 01:00 UTC.
#[derive(Clone, Copy, Debug)]
pub struct Berlin;

impl TimeZone for Berlin {
    type Offset = FixedOffset;

    fn from_offset(_: &FixedOffset) -> Self {
        Self
    }

    fn offset_from_local_date(&self, _: &NaiveDate) -> LocalResult<FixedOffset> {
        unreachable!("not needed")
    }

    fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
        let offsets = [2, 1].map(|hours| FixedOffset::east_opt(hours * 3600).unwrap());
        let mut fit = offsets
            .into_iter()
            .filter(|o| self.offset_from_utc_datetime(&(*local - *o)) == *o);
        match (fit.next(), fit.next()) {
            (Some(first), Some(second)) => LocalResult::Ambiguous(first, second),
            (Some(only), None) => LocalResult::Single(only),
            _ => LocalResult::None,
        }
    }

    fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
        unreachable!("not needed")
    }

    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
        let change = |month, day| {
            let day = NaiveDate::from_ymd_opt(2027, month, day).unwrap();
            day.and_hms_opt(1, 0, 0).unwrap()
        };
        let summer = (change(3, 28)..change(10, 31)).contains(utc);
        FixedOffset::east_opt(if summer { 7200 } else { 3600 }).unwrap()
    }
}

pub struct Vm {
    pub id: i64,
    pub pool: &'static str,
    pub on: bool,
    pub template: bool,
}

/// A Proxmox whose VMs can be turned on and off and deleted.
pub struct Lab {
    pub t: TestApp,
    pub pve: Pretend,
    pub vms: Arc<Mutex<Vec<Vm>>>,
    /// The answer to everything, if there is one.
    pub broken: Arc<Mutex<Option<&'static str>>>,
}

pub fn lab(vms: &[(i64, &'static str, bool)]) -> Lab {
    let vms = vms.iter().map(|&(id, pool, on)| Vm {
        id,
        pool,
        on,
        template: false,
    });
    let vms = Arc::new(Mutex::new(vms.collect::<Vec<_>>()));
    let broken = Arc::new(Mutex::new(None::<&str>));
    let (state, fails) = (vms.clone(), broken.clone());
    let pve = pretend::start(move |what, _| {
        if let Some(why) = *fails.lock() {
            return Err(why.into());
        }
        let mut vms = state.lock();
        let show = |vm: &Vm| {
            json!({"type": "qemu", "vmid": vm.id, "name": format!("vm{}", vm.id), "node": "pve", "pool": vm.pool,
                "status": if vm.on { "running" } else { "stopped" }, "template": i64::from(vm.template)})
        };
        if what == "GET /cluster/resources?type=vm" {
            return Ok(vms.iter().map(show).collect());
        }
        if let Some(pool) = what.strip_prefix("GET /pools/?poolid=") {
            let pool = pool.trim_end_matches("&type=qemu");
            if pool == "GONE" {
                return Err("pool 'GONE' does not exist".into());
            }
            let members: Vec<_> = vms.iter().filter(|vm| vm.pool == pool).map(show).collect();
            return Ok(json!([{ "members": members }]));
        }
        let id = what.split('/').nth(4).and_then(|id| id.parse().ok());
        let Some(at) = vms.iter().position(|vm| Some(vm.id) == id) else {
            return Ok(json!({}));
        };
        match what.rsplit('/').next() {
            Some("current") => return Ok(show(&vms[at])),
            Some("start") => vms[at].on = true,
            Some("shutdown" | "stop") => vms[at].on = false,
            _ if what.starts_with("DELETE") => drop(vms.remove(at)),
            _ => return Ok(json!({})),
        }
        Ok(json!("UPID:pve:0:0:0:x:101:u:"))
    });
    let t = pve.app("");
    Lab {
        t,
        pve,
        vms,
        broken,
    }
}

impl Lab {
    pub fn range(&self, id: &str) -> Range {
        Range::find(&self.t.db, "rangeID", id).unwrap().unwrap()
    }

    pub fn set(&self, id: &str, field: &str, value: impl Into<Value>) {
        let mut range = self.range(id);
        range.set(field, value);
        self.t.db.save(&mut range).unwrap();
    }

    /// The IDs of the VMs that are on.
    pub fn on(&self) -> Vec<i64> {
        let vms = self.vms.lock();
        vms.iter().filter(|vm| vm.on).map(|vm| vm.id).collect()
    }

    fn turn(&self, id: i64, on: bool) {
        self.vms
            .lock()
            .iter_mut()
            .find(|vm| vm.id == id)
            .unwrap()
            .on = on;
    }

    /// A schedule that was set at `now`.
    fn plan(&self, id: &str, start: &str, stop: &str, days: &[&str], now: &str) {
        self.set(
            id,
            "schedule",
            json!({"start": start, "stop": stop, "days": days}),
        );
        self.set(id, "scheduleDone", format_time(at(now)));
    }

    fn check(&self, now: &str) {
        check(&self.t, &Berlin, at(now)).unwrap();
    }
}

/// `2027-01-04 08:00` in Berlin.
pub fn at(text: &str) -> DateTime<Utc> {
    let time = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
    moment(&Berlin, time, false).to_utc()
}

fn schedule(start: &str, stop: &str, days: &[&str]) -> anyhow::Result<Schedule> {
    Schedule::parse(&ScheduleRequest {
        start: start.into(),
        stop: stop.into(),
        days: days.iter().map(|d| (*d).to_owned()).collect(),
    })
}

/// What happens between two times, as `Mon 08:00+01 On`.
fn times(s: &Schedule, from: &str, to: &str) -> Vec<String> {
    let found = s.between(&Berlin, at(from), at(to));
    let show =
        |(t, what): &(DateTime<Berlin>, Switch)| format!("{} {what:?}", t.format("%a %H:%M%:::z"));
    found.iter().map(show).collect()
}

#[test]
fn what_people_write() {
    for (days, want) in [
        (&[][..], "every day"),
        (&["mon-fri"], "mon-fri"),
        (&["Monday", " fri "], "mon, fri"),
        (&["sat-mon"], "mon, sat, sun"),
        (&["wed,mon-tue", "mon"], "mon-wed"),
        (&["sat-sun"], "sat, sun"),
        (&["tue-mon"], "every day"),
    ] {
        let s = schedule("08:00", "", days).unwrap();
        assert_eq!(describe_days(&s.days), want, "{days:?}");
    }
    for (start, stop, days) in [
        ("", "", &["mon"][..]),
        ("08:00", "08:00", &[]),
        ("8", "", &[]),
        ("24:00", "", &[]),
        ("", "6pm", &[]),
        ("08:00:30", "", &[]),
        ("08:00", "", &["mon-"]),
        ("08:00", "", &["someday"]),
        ("08:00", "", &["mon-tue-wed"]),
    ] {
        assert!(
            schedule(start, stop, days).is_err(),
            "{start} {stop} {days:?}"
        );
    }
    let s = schedule("8:00", "18:00", &["mon-fri"]).unwrap();
    assert_eq!(s.to_request().start, "08:00");
    assert_eq!(
        s.describe("Europe/Berlin"),
        "The VMs go on at 08:00 and off at 18:00, mon-fri (time zone: Europe/Berlin)"
    );
    let s = schedule("", "20:00", &[]).unwrap();
    assert_eq!(
        s.describe("X"),
        "The VMs go off at 20:00, every day (time zone: X)"
    );
}

#[test]
fn days_and_midnight() {
    // 2027-01-01 is a Friday
    let s = schedule("08:00", "18:00", &["mon-fri"]).unwrap();
    assert_eq!(
        times(&s, "2027-01-01 08:00", "2027-01-04 18:00"),
        ["Fri 18:00+01 Off", "Mon 08:00+01 On", "Mon 18:00+01 Off"],
        "without the first moment, with the last"
    );
    // The stop of Friday evening is on Saturday, and there is none on Monday
    let s = schedule("18:00", "02:00", &["mon-fri"]).unwrap();
    assert_eq!(
        times(&s, "2027-01-01 12:00", "2027-01-05 12:00"),
        [
            "Fri 18:00+01 On",
            "Sat 02:00+01 Off",
            "Mon 18:00+01 On",
            "Tue 02:00+01 Off"
        ]
    );
    // Alone, a time belongs to its own day
    let s = schedule("", "02:00", &["sat"]).unwrap();
    assert_eq!(
        times(&s, "2027-01-01 12:00", "2027-01-08 12:00"),
        ["Sat 02:00+01 Off"]
    );
}

#[test]
fn daylight_saving_time() {
    let s = schedule("02:30", "18:00", &[]).unwrap();
    // 02:00 to 03:00 is missing on 28 March
    assert_eq!(
        times(&s, "2027-03-27 01:00", "2027-03-29 03:00"),
        [
            "Sat 02:30+01 On",
            "Sat 18:00+01 Off",
            "Sun 03:00+02 On",
            "Sun 18:00+02 Off",
            "Mon 02:30+02 On"
        ]
    );
    // and comes twice on 31 October
    assert_eq!(
        times(&s, "2027-10-30 12:00", "2027-11-01 03:00"),
        [
            "Sat 18:00+02 Off",
            "Sun 02:30+02 On",
            "Sun 18:00+01 Off",
            "Mon 02:30+01 On"
        ]
    );
    // Both in the gap: the later one counts
    let s = schedule("02:15", "02:45", &[]).unwrap();
    assert_eq!(
        times(&s, "2027-03-28 01:00", "2027-03-28 04:00"),
        ["Sun 03:00+02 On", "Sun 03:00+02 Off"]
    );
    let night = NaiveDate::from_ymd_opt(2027, 10, 31).unwrap();
    let twice = night.and_hms_opt(2, 30, 0).unwrap();
    assert_eq!(
        rfc3339(&moment(&Berlin, twice, true)),
        "2027-10-31T02:30:00+01:00"
    );
}

#[test]
fn acts_once_and_leaves_people_alone() {
    let lab = lab(&[(101, "A", true), (102, "A", false), (103, "B", true)]);
    lab.t.range("A", 5);
    lab.t.range("B", 6);
    lab.vms.lock().push(Vm {
        id: 104,
        pool: "A",
        on: false,
        template: true,
    });
    // Set after the time of today
    lab.plan("A", "08:00", "18:00", &["mon-fri"], "2027-01-04 08:01");
    lab.check("2027-01-04 08:02");
    assert_eq!(lab.on(), [101, 103]);
    lab.check("2027-01-04 17:59");
    assert_eq!(lab.on(), [101, 103]);
    lab.check("2027-01-04 18:00");
    assert_eq!(lab.on(), [103], "only its own VMs");
    lab.turn(102, true); // somebody works late
    lab.check("2027-01-04 18:01");
    lab.check("2027-01-04 23:00");
    assert_eq!(lab.on(), [102, 103]);
    lab.check("2027-01-05 08:00");
    assert_eq!(lab.on(), [101, 102, 103], "and not the template");
    assert_eq!(
        lab.range("A").last_active(),
        Some(at("2027-01-05 08:00")),
        "or the automatic shutdown would turn them off again"
    );
    assert_eq!(
        lab.pve.changes(),
        [
            "POST /nodes/pve/qemu/101/status/shutdown {\"timeout\":60}",
            "POST /nodes/pve/qemu/101/status/start"
        ]
    );
    // A schedule without VMs does nothing
    lab.vms.lock().clear();
    lab.check("2027-01-05 18:00");
    lab.check("2027-01-06 08:00");
    assert_eq!(lab.pve.changes().len(), 2);

    let (_, admin) = lab.t.user("ADM", 9, true);
    let log = lab.t.call("GET", "/activity", &admin, json!(null)).1;
    assert_eq!(log.as_array().unwrap().len(), 2);
    assert_eq!(
        (&log[0]["user"], &log[0]["action"], &log[0]["range"]),
        (&json!("Lanista"), &json!("turned VMs on"), &json!("A"))
    );
}

#[test]
fn catches_up_for_a_quarter_of_an_hour() {
    for (now, off) in [("18:14", true), ("18:15", false), ("23:00", false)] {
        let lab = lab(&[(101, "A", true)]);
        lab.t.range("A", 5);
        lab.plan("A", "", "18:00", &[], "2027-01-04 12:00");
        lab.check(&format!("2027-01-04 {now}"));
        assert_eq!(lab.on().is_empty(), off, "{now}");
    }
    // It was down at both times: only the last one counts
    let lab = lab(&[(101, "A", true)]);
    lab.t.range("A", 5);
    lab.plan("A", "18:05", "18:00", &[], "2027-01-04 12:00");
    lab.check("2027-01-04 18:10");
    assert_eq!(lab.on(), [101]);
    assert!(lab.pve.changes().is_empty());
    // The clock was wrong when it was set, and is right now
    lab.plan("A", "", "18:00", &[], "2030-01-04 12:00");
    lab.check("2027-01-05 18:00");
    assert!(lab.on().is_empty());
}

#[test]
fn waits_while_the_range_is_busy() {
    let lab = lab(&[(101, "A", true)]);
    let range = lab.t.range("A", 5);
    lab.plan("A", "", "18:00", &[], "2027-01-04 12:00");
    lab.set("A", "rangeState", "DEPLOYING");
    lab.check("2027-01-04 18:00");
    assert_eq!(lab.on(), [101]);
    lab.set("A", "rangeState", "SUCCESS");
    let mut hidden = HiddenVm::create();
    hidden
        .set("range", range.id())
        .set("vmid", 101)
        .set("vm", "vm101")
        .set("state", "working")
        .set("profile", "x");
    lab.t.db.save(&mut hidden).unwrap();
    lab.check("2027-01-04 18:05");
    assert_eq!(lab.on(), [101]);
    lab.t.db.delete(&hidden).unwrap();
    // Proxmox does not answer: that is not lost either
    *lab.broken.lock() = Some("no");
    assert!(check(&lab.t, &Berlin, at("2027-01-04 18:06")).is_err());
    *lab.broken.lock() = None;
    lab.set("A", "testingEnabled", true); // as the automatic shutdown, which does not look at it
    lab.check("2027-01-04 18:14");
    assert!(lab.on().is_empty());

    // Too long
    lab.turn(101, true);
    lab.set("A", "rangeState", "DEPLOYING");
    lab.check("2027-01-05 18:14");
    lab.set("A", "rangeState", "SUCCESS");
    lab.check("2027-01-05 18:16");
    assert_eq!(lab.on(), [101]);
}

#[test]
fn a_playbook_counts_as_busy() {
    let lab = lab(&[]);
    // Processes are found by the ID, so no other test may use it
    let range = lab.t.range("SCHEDULETEST", 5);
    assert_eq!(busy(&lab.t, &range).unwrap(), None);
    let mut process = std::process::Command::new("sleep")
        .arg("60")
        .env("LANISTA_RANGE_ID", "SCHEDULETEST")
        .spawn()
        .unwrap();
    // The new process has our environment for a moment
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while busy(&lab.t, &range).unwrap().is_none() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let why = busy(&lab.t, &range).unwrap();
    process.kill().unwrap();
    process.wait().unwrap();
    assert_eq!(why, Some("a playbook is running"));
    let mut golden = GoldenRange::create();
    golden
        .set("name", "g")
        .set("source_range", "SCHEDULETEST")
        .set("status", "creating");
    lab.t.db.save(&mut golden).unwrap();
    assert!(busy(&lab.t, &range).unwrap().is_some());
}

#[test]
fn a_change_in_the_meantime_wins() {
    let lab = lab(&[]);
    let range = lab.t.range("A", 5);
    let time = at("2027-01-04 18:00");
    assert!(claim(&lab.t, &range, time).unwrap());
    assert!(!claim(&lab.t, &range, time).unwrap(), "it was done");
    let range = lab.range("A");
    lab.set("A", "rangeState", "DEPLOYING");
    assert!(!claim(&lab.t, &range, time).unwrap());
}

#[test]
fn requests_and_rights() {
    let lab = lab(&[]);
    let t = &lab.t;
    let (_, ali) = t.user("ALI", 2, false);
    let (_, bob) = t.user("BOB", 3, false);
    let (_, admin) = t.user("ADM", 4, true);
    let path = "/range/schedule";
    let (status, answer) = t.call("GET", path, &ali, json!(null));
    assert_eq!((status.as_u16(), &answer["start"]), (200, &json!("")));
    assert!(!answer["timeZone"].as_str().unwrap().is_empty());

    let body = json!({"start": "8:00", "stop": "18:00", "days": ["mon-wed"]});
    let (status, answer) = t.call("PUT", path, &ali, body.clone());
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        (&answer["start"], &answer["days"]),
        (&json!("08:00"), &json!(["mon", "tue", "wed"]))
    );
    assert!(answer["nextStart"].as_str().unwrap().contains("T08:00:00"));
    assert!(answer["nextStop"].as_str().unwrap().contains("T18:00:00"));
    for bad in [
        json!({}),
        json!({"start": "25:00"}),
        json!({"days": ["mon"]}),
        json!({"start": 8}),
    ] {
        assert_eq!(t.call("PUT", path, &ali, bad.clone()).0, 400, "{bad}");
    }
    assert_eq!(t.call("GET", path, &ali, json!(null)).1["stop"], "18:00");
    let (_, range) = t.call("GET", "/range", &ali, json!(null));
    assert_eq!(range["schedule"]["stop"], "18:00", "{range}");

    for method in ["GET", "PUT", "DELETE"] {
        let other = format!("{path}?rangeID=ALI");
        let status = t.call(method, &other, &bob, body.clone()).0;
        assert!(status == 403 || status == 404, "{method}: {status}");
        let status = t
            .call(method, &format!("{path}?userID=ALI"), &bob, body.clone())
            .0;
        assert_eq!(status, 401, "{method}");
        assert_eq!(t.call(method, path, "", body.clone()).0, 401, "{method}");
        let status = t
            .call(method, &format!("{path}?userID=ALI"), &admin, body.clone())
            .0;
        assert_eq!(status, 200, "{method}");
    }
    assert!(lab.range("ALI").schedule().is_null());
    let (_, range) = t.call("GET", "/range", &ali, json!(null));
    assert!(range.get("schedule").is_none());
    // Only through its own address
    let id = lab.range("ALI").id().to_owned();
    let record = format!("//api/collections/ranges/records/{id}");
    for field in ["schedule", "expiresAt", "scheduleDone", "expiryError"] {
        t.call(
            "PATCH",
            &record,
            &ali,
            json!({field: "2027-01-01 00:00:00.000Z"}),
        );
        assert!(lab.range("ALI").expires_at().is_none());
        assert!(lab.range("ALI").schedule().is_null());
    }
    let log = t.call("GET", "/activity?limit=2", &admin, json!(null)).1;
    assert_eq!(log[0]["action"], "turned the schedule off");
    assert_eq!(log[1]["forUser"], "ALI");
    assert!(
        log[1]["details"].as_str().unwrap().contains("off at 18:00"),
        "{log}"
    );
}
