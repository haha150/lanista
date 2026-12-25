use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, in_minutes};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

/// Adds several users at the same moment, and removes one in the middle of a deploy. Each user must get an own range
/// number and network bridge, other requests must keep working, and nothing may be left behind.
pub fn provisioning(t: &T) {
    let admin = &suite(t, "provisioning");
    const IDS: [&str; 3] = ["E2EPRA", "E2EPRB", "E2EPRC"];
    let added: Mutex<HashMap<String, Config>> = Mutex::default();

    let (busy, stopped) = channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            // what every open web UI does
            while stopped.recv_timeout(Duration::from_millis(500)) == Err(RecvTimeoutError::Timeout)
            {
                if let Err(e) = admin.cli(in_minutes(1), &["range", "list", "--json"]) {
                    t.error(format!("range list while users are added: {e}"));
                    return;
                }
            }
        });
        t.run("at once", |group| {
            group.run_at_once(&IDS, |sub, id| {
                let user = test_user_for(sub, t, admin, id);
                added.lock().unwrap().insert(id.into(), user);
            });
        });
        drop(busy);
    });
    if t.failed() {
        return;
    }
    let added = added.into_inner().unwrap();
    let users = IDS.map(|id| (id, &added[id]));

    let mut seen: HashMap<i32, &str> = HashMap::new();
    for (id, c) in users {
        let n = get_range(t, c, &[]).range_number;
        if let Some(other) = seen.insert(n, id) {
            t.fatal(format!("{id} and {other} both have range number {n}"));
        }
        if let Err(e) = c.host(in_minutes(1), &["ip", "link", "show", &bridge_of(n)]) {
            t.error(format!("{id} has no network bridge: {e}"));
        }
    }

    let (id, c) = users[0];
    let bridge = bridge_of(get_range(t, c, &[]).range_number);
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
    must(t, c, &["range", "deploy"]);
    eventually(t, "the deploy made a VM", 10, || {
        c.host(in_minutes(1), &["qm", "list"])
            .is_ok_and(|out| out.contains(&format!("{id}-")))
    });
    must(
        t,
        admin,
        &["users", "rm", "-i", id, "--delete-range", "--no-prompt"],
    );
    let search = format!(
        r#"qm list | grep -- '{id}-'; pvesh get /pools --output-format json | grep -o '"{id}"'; ls -d /opt/lanista/ranges/{id} /sys/class/net/{bridge} 2>/dev/null; grep -w {bridge} /etc/network/interfaces; grep -lz 'LANISTA_RANGE_ID={id}' /proc/[0-9]*/environ 2>/dev/null; true"#
    );
    let left = c
        .host(in_minutes(1), &["bash", "-c", &search])
        .or_fatal(t, "search");
    if !left.trim().is_empty() {
        t.error(format!(
            "left after removing a user who was deploying:\n{}",
            left.trim()
        ));
    }
}

fn bridge_of(range_number: i32) -> String {
    format!("vmbr{}", 1000 + range_number)
}
