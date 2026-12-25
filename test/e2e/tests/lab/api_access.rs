//! These tests need a server but no templates and no VMs, so they finish in seconds.

use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, in_minutes, repo_path};
use serde_json::Value;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// What one user may see and do with another user's range, directly and through a group.
pub fn access(t: &T) {
    let admin = &suite(t, "access");
    let (alice, bob) = (
        &test_user(t, admin, "E2EALICE"),
        &test_user(t, admin, "E2EBOB"),
    );

    let sees = |t: &T| must(t, bob, &["range", "accessible"]).contains("E2EALICE");
    let refused = |t: &T| {
        if sees(t) {
            t.error("Bob's list shows Alice's range");
        }
        must_fail(t, bob, &["range", "config", "get", "-r", "E2EALICE"]);
        must_fail(t, bob, &["range", "rm", "--no-prompt", "-r", "E2EALICE"]);
    };

    t.run("another user's range is closed", refused);
    t.run("normal users cannot do admin work", |t| {
        must_fail(
            t,
            bob,
            &[
                "users",
                "add",
                "-i",
                "E2EEVE",
                "-n",
                "Eve",
                "-e",
                "eve@example.com",
                "-p",
                "Test-pass-eve",
            ],
        );
        must_fail(t, bob, &["users", "rm", "-i", "E2EALICE"]);
        must_fail(
            t,
            bob,
            &["quotas", "user", "set", "-i", "E2EBOB", "--ram", "999"],
        );
        must_fail(t, bob, &["range", "assign", "E2EBOB", "E2EALICE"]);
        must_fail(t, bob, &["range", "list", "--user", "E2EALICE"]); // impersonation
    });
    t.run("a wrong key is refused", |t| {
        let wrong = Config {
            api_key: "E2EBOB.not-the-key".into(),
            ..bob.clone()
        };
        must_fail(t, &wrong, &["range", "list"]);
    });

    t.run("assign and revoke", |t| {
        must(t, admin, &["range", "assign", "E2EBOB", "E2EALICE"]);
        if !sees(t) {
            t.error("Bob does not see the range that was assigned to them");
        }
        must(t, bob, &["range", "config", "get", "-r", "E2EALICE"]);
        must(t, admin, &["range", "revoke", "E2EBOB", "E2EALICE"]);
        refused(t);
    });

    t.run("through a group", |t| {
        new_group(t, admin, "e2e-group");
        must(
            t,
            admin,
            &["groups", "add", "range", "E2EALICE", "e2e-group"],
        );
        must(t, admin, &["groups", "add", "user", "E2EBOB", "e2e-group"]);
        if !sees(t) {
            t.error("Bob does not see the group's range");
        }
        must(
            t,
            admin,
            &["groups", "remove", "user", "E2EBOB", "e2e-group"],
        );
        refused(t);
    });

    // Bob's default range is Alice's now. Deleting Bob and their range must not touch it.
    t.run("deleting a user keeps the range of a colleague", |t| {
        must(t, admin, &["range", "assign", "E2EBOB", "E2EALICE"]);
        must(t, bob, &["range", "default", "set", "E2EALICE"]);
        must(
            t,
            admin,
            &[
                "users",
                "rm",
                "-i",
                "E2EBOB",
                "--delete-range",
                "--no-prompt",
            ],
        );
        must(t, alice, &["range", "config", "get"]);
        if must(t, admin, &["range", "list", "all"]).contains("E2EBOB") {
            t.error("Bob's own range is still there");
        }
    });
}

/// Makes a group that is removed at the end of the subtest.
fn new_group(t: &T, admin: &Config, name: &'static str) {
    let remove = |admin: &Config| drop(admin.cli(in_minutes(1), &["groups", "delete", name]));
    remove(admin);
    must(t, admin, &["groups", "create", name]);
    let admin = admin.clone();
    t.cleanup(move |_| remove(&admin));
}

/// The admin API must only listen on the server itself.
pub fn admin_port(t: &T) {
    let c = suite(t, "access");
    let host = match c.url.trim_start_matches("https://").split_once(':') {
        Some((host, _)) if host != "127.0.0.1" && host != "localhost" => host,
        _ => t.skip("LANISTA_URL is not a remote address"),
    };
    let mut addresses = (host, 8081).to_socket_addrs().or_fatal(t, host);
    if addresses.any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok())
    {
        t.fatal("the admin API answers on the network");
    }
}

/// Limits from the user and from a group, and what they block.
pub fn quotas(t: &T) {
    let admin = &suite(t, "quotas");
    let c = &test_user(t, admin, "E2EQUOTA");
    must(
        t,
        c,
        &[
            "range",
            "config",
            "set",
            "-f",
            &fixture("baseline-small-linux.yml"),
        ],
    ); // 2 VMs, 2 GB, 2 cores, plus the router

    t.run("a deploy over the limit is refused", |t| {
        must(
            t,
            admin,
            &["quotas", "user", "set", "-i", "E2EQUOTA", "--vms", "1"],
        );
        must_contain(
            t,
            "refusal",
            &must_fail(t, c, &["range", "deploy"]).to_lowercase(),
            "quota",
        );
        let n = get_range(t, c, &[]).number_of_vms;
        if n != 0 {
            t.fatal(format!("{n} VMs were made anyway"));
        }
        must(t, admin, &["quotas", "user", "reset", "-i", "E2EQUOTA"]);
    });
    t.run("a range over the limit is refused", |t| {
        must(
            t,
            admin,
            &["quotas", "user", "set", "-i", "E2EQUOTA", "--ranges", "1"],
        );
        let refusal = must_fail(
            t,
            c,
            &["range", "create", "-r", "E2EQUOTA2", "-n", "second"],
        );
        must_contain(t, "refusal", &refusal.to_lowercase(), "quota");
        must(t, admin, &["quotas", "user", "reset", "-i", "E2EQUOTA"]);
    });
    t.run("a group limit applies until the user has an own one", |t| {
        new_group(t, admin, "e2e-quota");
        must(
            t,
            admin,
            &["groups", "add", "user", "E2EQUOTA", "e2e-quota"],
        );
        must(
            t,
            admin,
            &["quotas", "group", "set", "-g", "e2e-quota", "--ram", "7"],
        );
        let check_limit = |from: &str, want: i64| {
            let quota: Value = c
                .cli_json(in_minutes(1), &["quotas", "view"])
                .or_fatal(t, "quotas view");
            if quota["limitRAM"] != want {
                t.error(format!(
                    "RAM limit from the {from} = {}, want {want}",
                    quota["limitRAM"]
                ));
            }
        };
        check_limit("group", 7);
        must(
            t,
            admin,
            &["quotas", "user", "set", "-i", "E2EQUOTA", "--ram", "9"],
        );
        check_limit("user", 9);
    });
}

/// Two teams play; answers stay secret, points and hints count.
pub fn exercises(t: &T) {
    let admin = &suite(t, "exercises");
    let (red, blue) = (
        &test_user(t, admin, "E2ERED"),
        &test_user(t, admin, "E2EBLUE"),
    );
    let file = &repo_path("test/fixtures/exercises/two-objectives.yml");
    const NAME: &str = "e2e-exercise";
    let remove = |admin: &Config| drop(admin.cli(in_minutes(1), &["exercise", "rm", NAME]));
    remove(admin);
    must(t, admin, &["exercise", "set", NAME, file]);
    let owner = admin.clone();
    t.cleanup(move |_| remove(&owner));

    must_fail(t, red, &["exercise", "show", NAME]); // not assigned yet
    must_fail(t, red, &["exercise", "set", "mine", file]);
    must_fail(t, red, &["exercise", "export", NAME]);
    must(t, admin, &["exercise", "assign", NAME, "E2ERED", "E2EBLUE"]);

    let shown = must(t, red, &["exercise", "show", NAME, "--json"]);
    if shown.contains("FLAG{one}") || shown.contains("Count to one") {
        t.fatal(format!("players can read answers or hints:\n{shown}"));
    }
    must_fail(t, red, &["exercise", "submit", NAME, "first", "wrong"]);
    must(t, red, &["exercise", "submit", NAME, "first", "flag{ONE}"]);
    must_fail(
        t,
        red,
        &["exercise", "submit", NAME, "second", "summer2026!"],
    );
    must_contain(
        t,
        "hint",
        &must(t, blue, &["exercise", "hint", NAME, "first", "1"]),
        "Count to one",
    );
    must(t, blue, &["exercise", "submit", NAME, "first", "FLAG{one}"]);

    let board: Vec<Value> = red
        .cli_json(in_minutes(1), &["exercise", "scoreboard", NAME])
        .or_fatal(t, "scoreboard");
    if board.len() != 2
        || board[0]["rangeID"] != "E2ERED"
        || board[0]["points"] != 100
        || board[1]["points"] != 90
    {
        t.fatal(format!(
            "scoreboard = {board:?}, want E2ERED 100, E2EBLUE 90"
        ));
    }
    must_contain(
        t,
        "CTFd export",
        &must(t, admin, &["exercise", "export", NAME]),
        "FLAG{one}",
    );
}

/// Save a range as a blueprint, export, import, share, and use it for a new range.
pub fn blueprints(t: &T) {
    let admin = &suite(t, "blueprints");
    let (c, other) = (
        &test_user(t, admin, "E2EBP"),
        &test_user(t, admin, "E2EBP2"),
    );
    must(
        t,
        c,
        &[
            "range",
            "config",
            "set",
            "-f",
            &fixture("baseline-small-linux.yml"),
        ],
    );
    const IDS: [&str; 2] = ["e2e-one", "e2e-two"];
    // blueprints outlive the user who made them
    let remove_all = |admin: &Config| {
        IDS.iter()
            .for_each(|id| drop(admin.cli(in_minutes(1), &["blueprint", "rm", id, "--no-prompt"])))
    };
    remove_all(admin);
    let owner = admin.clone();
    t.cleanup(move |_| remove_all(&owner));
    must(
        t,
        c,
        &[
            "blueprint",
            "create",
            "--id",
            "e2e-one",
            "-n",
            "One",
            "-s",
            "E2EBP",
        ],
    );

    let tar = &t.temp_dir().join("one.tar.gz").display().to_string();
    must(t, c, &["blueprint", "export", "e2e-one", "-o", tar]);
    if std::fs::metadata(tar).or_fatal(t, "export").len() == 0 {
        t.fatal("export: the file is empty");
    }
    must_fail(t, c, &["blueprint", "create", "--import", tar]); // the archive has the ID e2e-one, which exists
    must(
        t,
        c,
        &[
            "blueprint",
            "create",
            "--id",
            "e2e-two",
            "-n",
            "Two",
            "--import",
            tar,
        ],
    );

    must_fail(t, other, &["blueprint", "info", "e2e-one"]);
    must_fail(t, c, &["blueprint", "share", "user", "e2e-one", "E2EBP2"]); // only with people of a group you manage
    must(
        t,
        admin,
        &["blueprint", "share", "user", "e2e-one", "E2EBP2"],
    );
    must(t, other, &["blueprint", "info", "e2e-one"]);
    must(t, other, &["blueprint", "apply", "e2e-one"]);
    must_contain(
        t,
        "applied config",
        &must(t, other, &["range", "config", "get"]),
        "Allow SSH from VLAN 10 to VLAN 20",
    );
    must_fail(t, other, &["blueprint", "rm", "e2e-one", "--no-prompt"]);

    for id in IDS {
        must(t, c, &["blueprint", "rm", id, "--no-prompt"]);
    }
}

/// Scripts depend on the exit code, with and without --json.
pub fn failures_exit_non_zero(t: &T) {
    let c = suite(t, "");
    let commands: [&[&str]; 4] = [
        &["range", "list", "-r", "NOSUCHRANGE"],
        &["range", "config", "get", "-r", "NOSUCHRANGE"],
        &["templates", "build", "-n", "no-such-template"],
        &["snapshots", "create", "x", "-r", "NOSUCHRANGE"],
    ];
    for args in commands {
        must_fail(t, &c, args);
        must_fail(t, &c, &[args, &["--json"]].concat());
    }
}
