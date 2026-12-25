use super::*;
use crate::app::testing::TestApp;
use crate::proxmox::pretend;
use crate::test_requests::call;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

pub const SOURCE: &str = r#"
defaults: {timezone: UTC}
lanista:
  - {vm_name: "{{ range_id }}-DC01", hostname: "{{ range_id }}-DC01", template: win2022, vlan: 10, ip_last_octet: 11, cpus: 4, ram_gb: 8, windows: {sysprep: true}, domain: {fqdn: corp.lab, role: primary-dc}}
  - {vm_name: "{{ range_id }}-web", hostname: web, template: debian-12, vlan: 20, ip_last_octet: 5, cpus: 1, ram_gb: 1, linux: true}
"#;

struct Vms {
    list: Vec<(i64, String, String, bool)>, // ID, name, status, template
    fail_on: String,
    in_use: String,
}

/// A Proxmox with the VMs of the range RA, which can clone, convert and delete.
fn proxmox(vms: &Arc<Mutex<Vms>>) -> pretend::Pretend {
    let vms = vms.clone();
    pretend::start(move |what, body| {
        let mut vms = vms.lock();
        let id = |part: usize| -> i64 {
            let word = what.split('/').nth(part).unwrap_or("");
            word.parse().unwrap_or(0)
        };
        let task = |ok: bool, reason: &str| {
            let user = if ok {
                "root@pam".into()
            } else {
                format!("FAILED_{reason}")
            };
            Ok(format!("UPID:pve:0:0:0:qm:1:{user}:").into())
        };
        let pool = |id: i64| if id < 900 { "RA" } else { "SHARED" };
        let resource = |(id, name, status, template): &(i64, String, String, bool)| {
            json!({"type": "qemu", "vmid": id, "name": name, "node": "pve", "status": status, "pool": pool(*id),
                "template": i32::from(*template), "maxcpu": 1, "maxmem": 1 << 30})
        };
        match what {
            "GET /cluster/resources?type=vm" => Ok(vms.list.iter().map(resource).collect()),
            "GET /cluster/nextid" => Ok((900 + vms.list.len()).to_string().into()),
            _ if what.starts_with("GET /pools/") => {
                let members: Vec<Value> = vms
                    .list
                    .iter()
                    .filter(|v| v.0 < 900)
                    .map(resource)
                    .collect();
                Ok(json!([{"poolid": "RA", "members": members}]))
            }
            _ if what.starts_with("GET ") && what.contains("/agent/") => Err("no agent".into()),
            _ if what.ends_with("/status/current") => Ok(json!({"status": "stopped"})),
            _ if what.ends_with("/config") => Ok(json!({})),
            _ if what.ends_with("/clone") => {
                let name = body["name"].as_str().unwrap().to_owned();
                assert_eq!(
                    (&body["pool"], &body["full"]),
                    (&json!("SHARED"), &json!(1))
                );
                let ok = name != vms.fail_on;
                vms.list.push((
                    body["newid"].as_i64().unwrap(),
                    name,
                    "stopped".into(),
                    false,
                ));
                task(ok, "disk_full")
            }
            _ if what.ends_with("/template") => {
                let id = id(4);
                vms.list.iter_mut().find(|v| v.0 == id).unwrap().3 = true;
                task(true, "")
            }
            _ if what.starts_with("DELETE ") => {
                let id = id(4);
                let at = vms.list.iter().position(|v| v.0 == id).unwrap();
                if !vms.in_use.is_empty() && vms.list[at].1.starts_with(&vms.in_use) {
                    return task(false, "base_volume_is_in_use");
                }
                vms.list.remove(at);
                task(true, "")
            }
            _ => Err(format!("unexpected {what}")),
        }
    })
}

fn status(t: &TestApp, name: &str) -> String {
    let find = || GoldenRange::find(&t.db, "name", name).unwrap().unwrap();
    for _ in 0..200 {
        if find().status() != "creating" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    find().status().to_owned()
}

#[test]
fn life_of_a_golden_range() {
    let vm = |id, name: &str, status: &str| (id, name.to_owned(), status.to_owned(), false);
    let vms = Arc::new(Mutex::new(Vms {
        list: vec![
            vm(100, "RA-router-debian13-x64", "running"),
            vm(101, "RA-DC01", "stopped"),
            vm(102, "RA-web", "running"),
        ],
        fail_on: String::new(),
        in_use: String::new(),
    }));
    let pve = proxmox(&vms);
    let t = pve.app("");
    let (_, alice) = t.user("RA", 2, false);
    let (_, bob) = t.user("RB", 3, false);
    let create = |name: &str| {
        t.call(
            "POST",
            "/golden",
            &alice,
            json!({"name": name, "description": "d"}),
        )
    };
    let templates = || -> Vec<String> {
        let vms = vms.lock();
        vms.list
            .iter()
            .filter(|v| v.0 >= 900)
            .map(|v| v.1.clone())
            .collect()
    };

    assert_eq!(create("Bad Name").0, 400);
    assert_eq!(create("corp").0, 409, "never deployed");
    let mut range = Range::find(&t.db, "rangeID", "RA").unwrap().unwrap();
    range.set("rangeState", "SUCCESS");
    t.db.save(&mut range).unwrap();
    assert_eq!(create("corp").0, 404, "no config");
    std::fs::create_dir_all(t.path("ranges/RA")).unwrap();
    let config = t.path("ranges/RA/range-config.yml");
    let elsewhere = t.path("elsewhere");
    std::fs::write(&elsewhere, SOURCE).unwrap();
    std::os::unix::fs::symlink(elsewhere, &config).unwrap();
    assert_eq!(create("corp").0, 404, "a link");
    std::fs::remove_file(&config).unwrap();
    std::fs::write(&config, SOURCE).unwrap();
    // The VMs that run are named, but the router does not matter
    let (code, m) = create("corp");
    let error = m["error"].as_str().unwrap();
    assert!(
        code == 409 && error.contains("RA-web") && !error.contains("router"),
        "{error}"
    );
    vms.lock().list[2].2 = "stopped".into();

    // A copy that fails cleans up
    vms.lock().fail_on = "golden-broken-web".into();
    let (code, m) = create("broken");
    assert_eq!(
        (code.as_u16(), &m["status"]),
        (201, &json!("creating")),
        "{m}"
    );
    assert_eq!(status(&t, "broken"), "error");
    let broken = GoldenRange::find(&t.db, "name", "broken").unwrap().unwrap();
    assert_eq!(broken.error(), "copying RA-web failed: disk full");
    assert!(templates().is_empty());
    assert_eq!(
        t.call("POST", "/golden/broken/apply", &bob, Value::Null).0,
        409
    );

    assert_eq!(create("corp").0, 201);
    assert_eq!(status(&t, "corp"), "ready");
    assert_eq!(templates(), ["golden-corp-dc01", "golden-corp-web"]);
    assert_eq!(create("corp").0, 409);

    let mut written = String::new();
    let (code, _) = call(
        &t,
        ("POST", "/golden/corp/apply"),
        &bob,
        Value::Null,
        |ctx| {
            apply(ctx, |range, config| {
                written = format!("{}:{}", range.range_id(), String::from_utf8_lossy(config));
                Ok(())
            })
        },
    );
    assert!(code == 200 && written.starts_with("RB:") && written.contains("golden-corp-web"));
    let (_, list) = t.call("GET", "/golden", &bob, Value::Null);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[1]["name"], "corp");
    assert_eq!(list[1]["vms"].as_array().unwrap().len(), 2);
    assert_eq!(list[1]["createdBy"], "RA");
    assert!(list[1].get("error").is_none());

    let delete = |key: &str| {
        t.call("DELETE", "/golden/corp", key, Value::Null)
            .0
            .as_u16()
    };
    assert_eq!(delete(&bob), 403);
    vms.lock().in_use = "golden-corp-".into();
    assert_eq!(
        (delete(&alice), status(&t, "corp").as_str()),
        (409, "ready"),
        "nothing was deleted"
    );
    vms.lock().in_use = "golden-corp-web".into();
    assert_eq!(
        (delete(&alice), status(&t, "corp").as_str()),
        (409, "error"),
        "one is gone"
    );
    vms.lock().in_use = String::new();
    assert_eq!(delete(&alice), 200);
    assert!(templates().is_empty());
    assert_eq!(delete(&alice), 404);
}
