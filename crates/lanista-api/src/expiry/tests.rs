use super::*;
use crate::schedule::tests::{Berlin, Lab, Vm, at, lab};
use serde_json::{Value, json};

fn minutes(n: i64) -> TimeDelta {
    TimeDelta::minutes(n)
}

/// Sets an end date that was reached five minutes ago.
fn reached(lab: &Lab, id: &str, now: DateTime<Utc>) {
    lab.set(id, "expiresAt", format_time(now - minutes(5)));
}

fn ids(lab: &Lab) -> Vec<i64> {
    lab.vms.lock().iter().map(|vm| vm.id).collect()
}

#[test]
fn what_people_write() {
    let now = at("2027-01-04 12:00") + TimeDelta::seconds(20);
    let parse = |at: &str, span: &str| {
        let request = ExpiryRequest {
            at: at.into(),
            r#in: span.into(),
        };
        parse(&request, &Berlin, now)
    };
    for (text, want) in [
        ("5d", "2027-01-09 12:01"),
        ("90m", "2027-01-04 13:31"),
        ("1w1d12h", "2027-01-13 00:01"),
        (" 2h ", "2027-01-04 14:01"),
    ] {
        assert_eq!(parse("", text).unwrap(), at(want), "{text}");
    }
    for (text, want) in [
        ("2027-01-08 18:00", at("2027-01-08 18:00")),
        ("2027-07-08T18:00", at("2027-07-08 18:00")),
        ("2027-01-08T18:00:00+01:00", at("2027-01-08 18:00")),
        ("2027-01-08T17:00:00Z", at("2027-01-08 18:00")),
        ("2027-03-28 02:30", at("2027-03-28 03:00")),
        // Comes twice: rather too late than too early
        ("2027-10-31 02:30", at("2027-10-31 02:30") + minutes(60)),
    ] {
        assert_eq!(parse(text, "").unwrap(), want, "{text}");
    }
    for (time, span) in [
        ("", ""),
        ("2027-01-08 18:00", "5d"),
        ("2027-01-04 12:00", ""),
        ("2026-01-08 18:00", ""),
        ("2027-01-08", ""),
        ("08.01.2027 18:00", ""),
        ("20270-01-08 18:00", ""),
        ("2047-01-08 18:00", ""),
        ("", "5"),
        ("", "-5d"),
        ("", "5 days"),
        ("", "d"),
        ("", "99999999999999999999d"),
        ("", "9999999999999w"),
    ] {
        assert!(parse(time, span).is_err(), "{time} {span}");
    }
}

#[test]
fn deletes_the_vms_and_keeps_the_range() {
    let lab = lab(&[(101, "A", true), (102, "A", false), (103, "B", true)]);
    let now = Utc::now();
    for (id, number) in [("A", 5), ("B", 6)] {
        lab.t.range(id, number);
        lab.set(id, "rangeState", "SUCCESS");
    }
    lab.vms.lock().push(Vm {
        id: 104,
        pool: "A",
        on: false,
        template: true,
    });
    check(&lab.t, now).unwrap();
    lab.set("A", "expiresAt", format_time(now + minutes(1)));
    check(&lab.t, now).unwrap();
    assert_eq!(ids(&lab).len(), 4, "not yet");
    lab.set("A", "testingEnabled", true);
    // Lanista was down for a week
    check(&lab.t, now + TimeDelta::days(7)).unwrap();
    assert_eq!(
        ids(&lab),
        [103, 104],
        "not the template and not other ranges"
    );
    let range = lab.range("A");
    assert_eq!(range.range_state(), "DESTROYED");
    assert!(range.expires_at().is_none() && !range.testing_enabled());
    assert_eq!(lab.range("B").range_state(), "SUCCESS");
    let (_, admin) = lab.t.user("ADM", 9, true);
    let log = lab.t.call("GET", "/activity", &admin, Value::Null).1;
    assert_eq!(log[0]["action"], "deleted all VMs");
    assert_eq!(
        log[0]["details"],
        "the end date was reached; vm101 (101), vm102 (102)"
    );
    // Deployed again: nothing happens to it any more
    lab.vms.lock().push(Vm {
        id: 105,
        pool: "A",
        on: true,
        template: false,
    });
    check(&lab.t, now + TimeDelta::days(8)).unwrap();
    assert_eq!(ids(&lab), [103, 104, 105]);
}

#[test]
fn a_range_without_vms_only_loses_its_date() {
    let lab = lab(&[]);
    let now = Utc::now();
    for (id, number) in [("A", 5), ("GONE", 6)] {
        lab.t.range(id, number);
        lab.set(id, "rangeState", "NEVER DEPLOYED");
        reached(&lab, id, now);
    }
    check(&lab.t, now).unwrap();
    for id in ["A", "GONE"] {
        let range = lab.range(id);
        assert!(range.expires_at().is_none(), "{id}");
        assert_eq!(range.range_state(), "NEVER DEPLOYED");
        assert_eq!(range.expiry_error(), "");
    }
    assert!(lab.pve.changes().is_empty());
}

#[test]
fn waits_for_a_deploy() {
    let lab = lab(&[(101, "A", true)]);
    let now = Utc::now();
    lab.t.range("A", 5);
    reached(&lab, "A", now);
    for state in ["DEPLOYING", "DESTROYING"] {
        lab.set("A", "rangeState", state);
        check(&lab.t, now).unwrap();
        assert_eq!(ids(&lab), [101]);
        assert_eq!(lab.range("A").range_state(), state);
    }
    assert!(problems(&lab.t).unwrap().is_empty());
    lab.set("A", "rangeState", "SUCCESS");
    check(&lab.t, now + minutes(1)).unwrap();
    assert!(ids(&lab).is_empty());
}

#[test]
fn a_date_that_changed_meanwhile_counts() {
    let lab = lab(&[(101, "A", true)]);
    let now = Utc::now();
    lab.t.range("A", 5);
    reached(&lab, "A", now);
    let old = lab.range("A");
    lab.set("A", "expiresAt", format_time(now + minutes(60)));
    expire(&lab.t, &old).unwrap();
    assert_eq!(ids(&lab), [101]);
    reached(&lab, "A", now);
    let old = lab.range("A");
    lab.set("A", "rangeState", "DEPLOYING");
    expire(&lab.t, &old).unwrap();
    assert_eq!(ids(&lab), [101]);
    assert_eq!(lab.range("A").range_state(), "DEPLOYING");
    // A new date while the VMs were deleted stays
    lab.set("A", "expiresAt", format_time(now + minutes(60)));
    clear(&lab.t, &old).unwrap();
    assert!(lab.range("A").expires_at().is_some());
}

#[test]
fn a_failure_is_tried_again_and_told_to_admins() {
    let lab = lab(&[(101, "A", false)]);
    let now = Utc::now();
    let (_, admin) = lab.t.user("ADM", 9, true);
    lab.t.range("A", 5);
    reached(&lab, "A", now);
    *lab.broken.lock() = Some("the storage is gone");
    check(&lab.t, now).unwrap();
    assert!(
        lab.range("A")
            .expiry_error()
            .contains("the storage is gone")
    );
    let alerts = lab.t.call("GET", "/alerts", &admin, Value::Null).1["alerts"].to_string();
    assert!(
        alerts.contains("expiry:A") && alerts.contains("the storage is gone"),
        "{alerts}"
    );
    // Not every minute
    *lab.broken.lock() = None;
    check(&lab.t, now + minutes(29)).unwrap();
    assert_eq!(ids(&lab), [101]);
    check(&lab.t, now + minutes(30)).unwrap();
    assert!(ids(&lab).is_empty());
    assert_eq!(lab.range("A").expiry_error(), "");
    assert!(problems(&lab.t).unwrap().is_empty());
}

#[test]
fn a_new_date_after_a_failure() {
    let lab = lab(&[(101, "A", false)]);
    let now = Utc::now();
    lab.t.range("A", 5);
    reached(&lab, "A", now);
    *lab.broken.lock() = Some("no");
    check(&lab.t, now).unwrap();
    *lab.broken.lock() = None;
    // It does not wait for the next try of the old one
    lab.set("A", "expiresAt", format_time(now + minutes(2)));
    lab.set("A", "expiryError", "");
    check(&lab.t, now + minutes(2)).unwrap();
    assert!(ids(&lab).is_empty());
}

#[test]
fn an_old_backup_deletes_nothing() {
    let lab = lab(&[(101, "A", true)]);
    let now = Utc::now();
    for (id, number) in [("A", 5), ("B", 6)] {
        lab.t.range(id, number);
    }
    reached(&lab, "A", now);
    lab.set("B", "expiresAt", format_time(now + minutes(60)));
    assert_eq!(forget_reached(&lab.t, now).unwrap(), ["A"]);
    check(&lab.t, now).unwrap();
    assert_eq!(ids(&lab), [101]);
    assert!(lab.range("B").expires_at().is_some());
}

#[test]
fn requests_and_rights() {
    let lab = lab(&[(101, "ALI", true)]);
    let t = &lab.t;
    let (_, ali) = t.user("ALI", 2, false);
    let (_, bob) = t.user("BOB", 3, false);
    let (_, admin) = t.user("ADM", 4, true);
    let path = "/range/expiry";
    let get = |query: &str, key: &str| t.call("GET", &format!("{path}{query}"), key, Value::Null);
    let (status, answer) = get("", &ali);
    assert_eq!((status.as_u16(), &answer["expiresAt"]), (200, &json!("")));

    // Asking changes nothing, and says what is lost
    let (status, answer) = get("?in=5d", &ali);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["vms"], json!(["vm101 (101)"]));
    let text = answer["message"].as_str().unwrap();
    assert!(
        text.contains("ALL VMs of range ALI") && text.contains("vm101 (101)"),
        "{text}"
    );
    assert_eq!(answer["soon"], false);
    assert_eq!(get("", &ali).1["expiresAt"], "");
    assert_eq!(get("?in=soon", &ali).0, 400);

    // The time of the answer can be sent back
    let wanted = &answer["expiresAt"];
    let (status, answer) = t.call("PUT", path, &ali, json!({"at": wanted}));
    assert_eq!(
        (status.as_u16(), &answer["expiresAt"]),
        (200, wanted),
        "{answer}"
    );
    assert_eq!(&get("", &ali).1["expiresAt"], wanted);
    let range = t.call("GET", "/range", &ali, Value::Null).1;
    assert_eq!(&range["expiry"]["expiresAt"], wanted, "{range}");
    for bad in [
        json!({}),
        json!({"at": "2020-01-01 10:00"}),
        json!({"in": "5d", "at": wanted}),
        json!({"in": 5}),
    ] {
        assert_eq!(t.call("PUT", path, &ali, bad.clone()).0, 400, "{bad}");
    }
    assert_eq!(&get("", &ali).1["expiresAt"], wanted);

    let body = json!({"in": "2h"});
    for method in ["GET", "PUT", "DELETE"] {
        let status = t
            .call(method, &format!("{path}?rangeID=ALI"), &bob, body.clone())
            .0;
        assert!(status == 403 || status == 404, "{method}: {status}");
        assert_eq!(t.call(method, path, "", body.clone()).0, 401, "{method}");
    }
    assert_eq!(&get("", &ali).1["expiresAt"], wanted);
    let (status, answer) = t.call("PUT", &format!("{path}?userID=ALI"), &admin, body.clone());
    assert_eq!((status.as_u16(), &answer["soon"]), (200, &json!(true)));

    // Nobody can be told what is deleted, so nothing is set
    *lab.broken.lock() = Some("no");
    assert_eq!(t.call("PUT", path, &ali, json!({"in": "9d"})).0, 500);
    *lab.broken.lock() = None;
    assert_eq!(get("", &ali).1["expiresAt"], answer["expiresAt"]);

    // Too late to change
    let mut range = lab.range("ALI");
    range
        .set("rangeState", "DESTROYING")
        .set_time("expiresAt", Utc::now());
    t.db.save(&mut range).unwrap();
    assert_eq!(t.call("DELETE", path, &ali, Value::Null).0, 409);
    lab.set("ALI", "rangeState", "SUCCESS");
    let (status, answer) = t.call("DELETE", path, &ali, Value::Null);
    assert_eq!((status.as_u16(), &answer["expiresAt"]), (200, &json!("")));
    check(t, Utc::now() + TimeDelta::days(99)).unwrap();
    assert_eq!(ids(&lab), [101]);
    let log = t.call("GET", "/activity", &admin, Value::Null).1;
    assert_eq!(log[0]["action"], "removed the end date");
    assert_eq!(log[1]["action"], "set the end date");
}
