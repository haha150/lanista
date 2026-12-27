use super::*;
use crate::ansible::AnsibleError;
use crate::app::testing::TestApp;
use crate::models::Range;
use crate::users::tests::{add as pretend_playbook, assert_clean, host, proxmox};
use serde_json::{Value, json};

fn invite(t: &TestApp, admin: &str, body: Value) -> Value {
    let (status, answer) = t.call("POST", "/invites", admin, body);
    assert_eq!(status, 201, "{answer}");
    answer
}

fn sign_up(t: &TestApp, token: &Value, id: &str) -> (u16, Value) {
    let body = json!({"invite": token, "userID": id, "name": id, "password": "a password"});
    let (status, answer) = t.call("POST", "/signup", "", body);
    (status.as_u16(), answer)
}

fn state(t: &TestApp, answer: &Value) -> Value {
    let ticket = json!({"ticket": answer["ticket"]});
    t.call("POST", "/signup/status", "", ticket).1["state"].clone()
}

fn app() -> (TestApp, String, String) {
    let t = crate::app::testing::app("");
    let (_, admin) = t.user("AD", 5, true);
    let (_, jd) = t.user("JD", 2, false);
    (t, admin, jd)
}

#[test]
fn only_admins_invite_and_approve() {
    let (t, admin, jd) = app();
    for (method, path) in [
        ("GET", "/invites"),
        ("POST", "/invites"),
        ("DELETE", "/invites/x"),
        ("GET", "/signups"),
        ("POST", "/signups/X/approve"),
        ("POST", "/signups/X/reject"),
    ] {
        assert_eq!(t.call(method, path, &jd, json!({})).0, 403, "{path}");
        assert_eq!(t.call(method, path, "", json!({})).0, 401, "{path}");
    }
    for wrong in [
        json!({"maxUses": -1}),
        json!({"quotaRAM": -1}),
        json!({"expiresIn": "soon"}),
        json!({"expiresIn": "0d"}),
        json!({"name": "a\nb"}),
    ] {
        assert_eq!(
            t.call("POST", "/invites", &admin, wrong.clone()).0,
            400,
            "{wrong}"
        );
    }
    let group = json!({"group": "none"});
    assert_eq!(t.call("POST", "/invites", &admin, group).0, 404);

    let made = invite(&t, &admin, json!({"name": "team", "quotaRAM": 32}));
    assert_eq!(made["approve"], true, "that is the default");
    assert!(made["valid"] == true && made["quotaRAM"] == 32 && made["createdBy"] == "AD");
    let link = made["link"].as_str().unwrap();
    assert!(link.ends_with(&format!("/ui/#/signup/{}", made["token"].as_str().unwrap())));
    let (_, all) = t.call("GET", "/invites", &admin, Value::Null);
    assert_eq!(all, json!([made]));
    let in_database: String =
        t.db.sql()
            .query_row("SELECT secret FROM lanista_invites", [], |r| r.get(0))
            .unwrap();
    let secret = made["token"].as_str().unwrap().split_once('.').unwrap().1;
    assert!(!in_database.contains(secret));
}

#[test]
fn links_that_do_not_work() {
    let (t, admin, _) = app();
    let good = invite(&t, &admin, json!({"maxUses": 2, "expiresIn": "1d"}));
    let check = |token: Value| {
        t.call("POST", "/signup/check", "", json!({"invite": token}))
            .0
            .as_u16()
    };
    assert_eq!(check(good["token"].clone()), 200);
    let id = good["id"].as_str().unwrap();
    for wrong in [
        String::new(),
        "x".into(),
        ".".into(),
        format!("{id}."),
        format!("{id}.x"),
    ] {
        assert_eq!(check(json!(wrong)), 404, "{wrong}");
        assert_eq!(sign_up(&t, &json!(wrong), "AB").0, 404, "{wrong}");
    }
    // A wrong link does not say who is here
    assert_eq!(sign_up(&t, &json!("x.y"), "JD").0, 404);

    assert_eq!(sign_up(&t, &good["token"], "AB").0, 201);
    assert_eq!(sign_up(&t, &good["token"], "CD").0, 201);
    assert_eq!(sign_up(&t, &good["token"], "EF").0, 404, "used twice");
    assert_eq!(
        t.call("POST", "/signups/CD/reject", &admin, Value::Null).0,
        200
    );
    assert_eq!(
        check(good["token"].clone()),
        200,
        "the rejected one does not count"
    );
    let past = format_time(Utc::now() - TimeDelta::minutes(1));
    t.db.sql()
        .execute("UPDATE lanista_invites SET expires = ?", [past])
        .unwrap();
    assert_eq!(check(good["token"].clone()), 404, "expired");

    let gone = invite(&t, &admin, json!({}));
    let path = format!("/invites/{}", gone["id"].as_str().unwrap());
    assert_eq!(t.call("DELETE", &path, &admin, Value::Null).0, 200);
    assert_eq!(t.call("DELETE", &path, &admin, Value::Null).0, 404);
    assert_eq!(check(gone["token"].clone()), 404, "deleted");
}

#[test]
fn asking_for_an_account() {
    let (t, admin, _) = app();
    let token = invite(&t, &admin, json!({"name": "team"}))["token"].clone();
    for (field, content) in [
        ("userID", ""),
        ("userID", "1A"),
        ("userID", "../x"),
        ("userID", "ABCDEFGHIJKLMNOPQRSTU"),
        ("name", " "),
        ("name", "a\u{1b}[2J"),
        ("name", "<b>@everyone</b>"),
        ("password", "short"),
        ("password", "line\nbreak"),
    ] {
        let mut body =
            json!({"invite": token, "userID": "AB", "name": "A B", "password": "a password"});
        body[field] = content.into();
        assert_eq!(
            t.call("POST", "/signup", "", body).0,
            400,
            "{field} {content:?}"
        );
    }
    for taken in ["JD", "jd", "ROOT", "shared"] {
        assert_eq!(sign_up(&t, &token, taken).0, 409, "{taken}");
    }
    let (status, answer) = sign_up(&t, &token, "AB");
    assert_eq!((status, &answer["state"]), (201, &json!("waiting")));
    assert_eq!(sign_up(&t, &token, "ab").0, 409, "somebody waits with it");
    assert_eq!(state(&t, &answer), "waiting");
    let other = json!({"ticket": format!("{}.x", answer["ticket"].as_str().unwrap().split_once('.').unwrap().0)});
    assert_eq!(t.call("POST", "/signup/status", "", other).0, 404);

    let (_, all) = t.call("GET", "/signups", &admin, Value::Null);
    assert_eq!(
        (&all[0]["userID"], &all[0]["invite"]),
        (&json!("AB"), &json!("team"))
    );
    assert!(!all.to_string().contains("assword"), "{all}");
    let password = || signups(&t.db, "1", &[]).unwrap()[0].password.clone();
    assert!(!password().contains("a password"));
    let text = &waiting(&t).unwrap()[0].1;
    assert!(text.contains("lanista users approve AB"), "{text}");

    assert_eq!(
        t.call("POST", "/signups/XX/approve", &admin, Value::Null).0,
        404
    );
    assert_eq!(
        t.call("POST", "/signups/ab/reject", &admin, Value::Null).0,
        200
    );
    assert_eq!(state(&t, &answer), "rejected");
    assert_eq!(password(), "");
    assert!(waiting(&t).unwrap().is_empty());
    assert_eq!(sign_up(&t, &token, "AB").0, 201, "again");
    assert_eq!(
        t.call("POST", "/signups/AB/approve", &admin, Value::Null).0,
        200
    );
    assert_eq!(
        t.call("POST", "/signups/AB/reject", &admin, Value::Null).0,
        409,
        "too late"
    );
}

#[test]
fn not_too_many() {
    let (t, admin, _) = app();
    let token = invite(&t, &admin, json!({}))["token"].clone();
    for i in 0..MAX_WAITING {
        assert_eq!(sign_up(&t, &token, &format!("U{i}")).0, 201);
    }
    assert_eq!(sign_up(&t, &token, "X").0, 429);
    let now = Utc::now();
    assert_eq!(clean(&t, now + TimeDelta::days(29)).unwrap(), 0);
    t.call("POST", "/signups/U1/reject", &admin, Value::Null);
    assert_eq!(clean(&t, now + TimeDelta::days(8)).unwrap(), 1);
    assert_eq!(
        clean(&t, now + TimeDelta::days(31)).unwrap() as i64,
        MAX_WAITING - 1
    );
}

/// Writes down a request as the main service does it: the service of these tests is the one that runs as root.
fn request(t: &TestApp, state: &str, error: &str) {
    let password = t.encrypt("a password").unwrap();
    let now = format_time(Utc::now());
    t.db.sql()
        .execute(
            "INSERT INTO lanista_signups (id, secret, user_id, name, password, state, error, invite, invite_name, grp, limits, created, changed) VALUES ('x', '', 'JD', 'JD', ?, ?, ?, '', 'team', '', '{\"quotaRAM\": 16}', ?, ?)",
            params![password, state, error, now, now],
        )
        .unwrap();
}

fn only(t: &TestApp) -> Signup {
    signups(&t.db, "1", &[]).unwrap().remove(0)
}

#[test]
fn makes_the_account() {
    let (pve, things) = proxmox("");
    let (t, _) = host(&pve);
    request(&t, WAITING, "");
    work(&t.app, &|_, _| panic!("nobody has approved this")).unwrap();
    set_state(&t.db, &only(&t), APPROVED, "").unwrap();
    work(&t.app, &|_, vars| {
        assert_eq!(only(&t).error, "making jd", "for a restart");
        assert_eq!(
            (&vars["username"], &vars["user_is_admin"]),
            (&json!("jd"), &json!(false))
        );
        pretend_playbook(&t, &things);
        Ok(String::new())
    })
    .unwrap();
    let signup = only(&t);
    assert_eq!(
        (&*signup.state, &*signup.error, &*signup.password),
        (DONE, "", "")
    );
    let user = User::find(&t.db, "userID", "JD").unwrap().unwrap();
    assert!(!user.is_admin() && user.quota_ram() == 16 && user.default_range_id() == "JD");
    assert!(crypto::check_hash("a password", user.password()));
    assert!(user.email().ends_with(".invalid"));
}

#[test]
fn an_account_that_fails() {
    let (pve, things) = proxmox("");
    let (t, _) = host(&pve);
    request(&t, APPROVED, "");
    let fails = |_: &App, _: serde_json::Map<String, Value>| {
        pretend_playbook(&t, &things);
        Err(AnsibleError {
            message: "exit status 2".into(),
            output: "fatal".into(),
        })
    };
    work(&t.app, &fails).unwrap();
    let signup = only(&t);
    assert!(
        signup.state == FAILED && signup.error.contains("exit status 2"),
        "{signup:?}"
    );
    assert!(!signup.password.is_empty(), "for another try");
    assert_clean(&t, &things, "failed");
    assert!(waiting(&t).unwrap()[0].1.contains("could not be made"));
}

#[test]
fn a_restart_in_the_middle() {
    let (pve, things) = proxmox("");
    let (t, _) = host(&pve);
    pretend_playbook(&t, &things); // that far it came
    request(&t, APPROVED, "making jd");
    work(&t.app, &|_, _| panic!("an admin has to look first")).unwrap();
    assert_eq!(only(&t).state, FAILED);
    assert_clean(&t, &things, "stopped");
    assert!(Range::find(&t.db, "rangeID", "AD").unwrap().is_some());

    set_state(&t.db, &only(&t), APPROVED, "").unwrap();
    work(&t.app, &|_, _| {
        pretend_playbook(&t, &things);
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(only(&t).state, DONE);
    set_state(&t.db, &only(&t), APPROVED, "making jd").unwrap();
    work(&t.app, &|_, _| panic!("it is there")).unwrap();
    assert_eq!(only(&t).state, DONE);
    assert!(User::find(&t.db, "userID", "JD").unwrap().is_some());
}
