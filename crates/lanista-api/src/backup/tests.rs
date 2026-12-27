use super::*;
use crate::app::testing::{self, TestApp};
use crate::models::{Range, RangeVm, User};
use crate::proxmox::pretend;
use lanista_core::Db;
use serde_json::{Value, json};
use std::collections::HashSet;

/// A server with a user JD, whose files, keys and VM are in place.
fn filled(t: &TestApp) {
    let (mut jd, _) = t.user("JD", 2, true);
    jd.set("proxmoxPassword", t.encrypt("their password").unwrap());
    t.db.save(&mut jd).unwrap();
    for (path, text) in [
        ("ranges/JD/range-config.yml", "lanista: []"),
        ("ranges/JD/machine-credentials/ssh/lanista_ed25519", "key"),
        ("users/jd/.ansible/roles/mine/tasks/main.yml", "- debug:"),
        ("users/jd/packer/packer_cache/big.iso", "big"),
        ("users/root/.ansible/roles/x", "of the installation"),
        ("install/root-api-key", "ROOT.key"),
        ("db/storage/logs/1.log", "log"),
        ("previous-versions/x", "old"),
        ("host/etc/wireguard/JD-client-private-key", "wg"),
        ("host/etc/wireguard/office.conf", "not ours"),
    ] {
        fs::create_dir_all(t.path(path).parent().unwrap()).unwrap();
        fs::write(t.path(path), text).unwrap();
    }
}

fn config(t: &TestApp, more: &str) {
    let text = format!(
        "proxmox_node: one\nproxmox_public_ip: 192.0.2.1\ndata_directory: {}\n{more}",
        t.path("db").display()
    );
    fs::write(t.path("config.yml"), text).unwrap();
    std::thread::sleep(Duration::from_millis(1100)); // until it is read again
}

#[test]
fn a_backup_has_everything_and_needs_its_password() {
    let vm = json!({"type": "qemu", "vmid": 105, "name": "JD-dc", "pool": "JD", "node": "one"});
    let pve = pretend::start(move |_, _| Ok(json!([vm])));
    let t = pve.root_app("");
    filled(&t);
    config(&t, &format!("proxmox_url: {}\n", pve.url));
    let to = tempfile::tempdir().unwrap();
    assert!(create(&t, &to.path().join("no"), "secret").is_err());
    let made = create(&t, to.path(), "secret word").unwrap();
    assert_eq!(made.warning, None);
    assert_eq!(
        made.file.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_dir(to.path()).unwrap().count(), 1);

    let stage = private_folder("x", to.path()).unwrap();
    let mode = stage.path().metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let error = open(&made.file, "wrong", stage.path()).unwrap_err();
    assert!(error.to_string().contains("password is wrong"), "{error:#}");
    let mut damaged = fs::read(&made.file).unwrap();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    fs::write(to.path().join("damaged"), damaged).unwrap();
    assert!(open(&to.path().join("damaged"), "secret word", stage.path()).is_err());

    let stage = tempfile::tempdir().unwrap();
    let manifest = open(&made.file, "secret word", stage.path()).unwrap();
    assert_eq!(manifest.public_ip, "192.0.2.1");
    assert_eq!(
        (manifest.vms[0].id, manifest.vms[0].pool.as_str()),
        (105, "JD")
    );
    for (path, there) in [
        ("config.yml", true),
        ("ranges/JD/range-config.yml", true),
        ("ranges/JD/machine-credentials/ssh/lanista_ed25519", true),
        ("users/jd/.ansible/roles/mine/tasks/main.yml", true),
        ("users/jd/packer/packer_cache/big.iso", false),
        ("users/root", false),
        ("install/root-api-key", true),
        ("storage/logs/1.log", true),
        ("previous-versions", false),
        ("wireguard/JD-client-private-key", true),
        ("wireguard/office.conf", false),
    ] {
        assert_eq!(stage.path().join(path).exists(), there, "{path}");
    }
    let db = Db::open(stage.path()).unwrap();
    assert_eq!(restore::names(&db).unwrap(), ["jd"]);
}

#[test]
fn daily_backups() {
    let t = testing::root_app("");
    let (_, admin) = t.user("AD", 1, true);
    let (_, jd) = t.user("JD", 2, false);
    fs::create_dir(t.path("install")).unwrap();
    let main = testing::app(""); // this one shows how it goes
    let (_, user) = main.user("JD", 2, false);
    assert_eq!(main.call("GET", "/backups", &user, json!(null)).0, 403);
    let (_, user) = main.user("AD", 1, true);
    let (status, body) = main.call("GET", "/backups", &user, json!(null));
    assert_eq!((status.as_u16(), &body["daily"]), (200, &json!(false)));
    assert_eq!(t.call("POST", "/backups", &jd, json!(null)).0, 403);
    assert_eq!(t.call("POST", "/backups", &admin, json!(null)).0, 409);
    assert!(!is_due(&t, Utc::now()));

    let to = tempfile::tempdir().unwrap();
    set_directory(&t, &to.path().display().to_string()).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    assert!(is_due(&t, Utc::now()));
    assert!(run_daily(&t).is_err());
    assert!(read_state(&t).error.contains("no password"));
    set_daily_password(&t, "secret").unwrap();
    let names = |names: &[&str]| {
        for name in names {
            fs::write(to.path().join(name), "").unwrap();
        }
    };
    let old: Vec<_> = (1..=8)
        .map(|day| format!("lanista-backup-server-2026010{day}-000000.tar.gz.gpg"))
        .collect();
    names(&old.iter().map(String::as_str).collect::<Vec<_>>());
    names(&["lanista-backup-other-20200101-000000.tar.gz.gpg", "my file"]);
    assert_eq!(t.call("POST", "/backups", &admin, json!(null)).0, 200);
    let state = read_state(&t);
    assert!(state.error.contains("Proxmox does not answer"), "{state:?}");
    assert!(!is_due(&t, Utc::now()));
    assert!(is_due(&t, Utc::now() + chrono::Duration::hours(24)));
    let left: Vec<_> = old.iter().filter(|n| to.path().join(n).exists()).collect();
    assert_eq!(left, old[2..].iter().collect::<Vec<_>>());
    assert_eq!(fs::read_dir(to.path()).unwrap().count(), 6 + 1 + 2);
}

#[test]
fn the_server_keeps_its_own_network() {
    let old = "# mine\nproxmox_node: one\nproxmox_public_ip: 192.0.2.1\ndatabase_encryption_key: OLD\nport: 80\n";
    assert_eq!(
        restore::merge_config(old, &old.replace("OLD", "NEW")).unwrap(),
        old
    );
    let new = "proxmox_node: two\nproxmox_public_ip: 192.0.2.2\nhttp_proxy: http://p\ndatabase_encryption_key: NEW\n";
    let merged = restore::merge_config(old, new).unwrap();
    assert_eq!(
        merged,
        "proxmox_node: two\nproxmox_public_ip: 192.0.2.2\nhttp_proxy: http://p\ndatabase_encryption_key: OLD\nport: 80\n"
    );
}

#[test]
fn accounts_of_lanista() {
    let list = r#"[{"userid": "root@pam", "groups": ""}, {"userid": "jd@pam", "groups": "lanista_admins,lanista_users"},
        {"userid": "bob@pam"}, {"userid": "x@pve", "groups": "lanista_users"}]"#;
    assert_eq!(
        restore::accounts(list).unwrap(),
        HashSet::from(["jd".to_owned()])
    );
}

/// JD had a VM and a template. The VM was restored in Proxmox, that of BO was not.
#[test]
fn a_new_server_gets_the_users_and_ranges() {
    let vm = |id: i64, name: &str, pool: &str| json!({"type": "qemu", "vmid": id, "name": name, "pool": pool, "node": "two"});
    let linked = Arc::new(Mutex::new(false));
    let state = linked.clone();
    let pve = pretend::start(move |what, body| {
        let mut linked = state.lock();
        Ok(match what {
            "GET /pools" => json!([{"poolid": "JD"}, {"poolid": "SHARED"}, {"poolid": "BO"},
                {"poolid": "LATER", "comment": "Created by Lanista"}, {"poolid": "mine"}]),
            "GET /cluster/resources?type=vm" => {
                json!([
                    vm(105, "JD-dc", if *linked { "JD" } else { "" }),
                    vm(106, "stranger", "")
                ])
            }
            "PUT /pools" => {
                *linked = true;
                assert_eq!(body, &json!({"poolid": "JD", "vms": "105"}));
                Value::Null
            }
            "GET /access/users/jd@pam" => json!({"groups": ["lanista_users", "mine"]}),
            "GET /access/users/bo@pam" => json!({"groups": ["lanista_users", "lanista_admins"]}),
            "GET /access/acl" => json!([
                {"path": "/pool/JD", "roleid": "PVEVMAdmin", "type": "user", "ugid": "jd@pam"},
                {"path": "/pool/JD", "roleid": "PVEVMAdmin", "type": "user", "ugid": "bo@pam"},
                {"path": "/pool/JD", "roleid": "PVEVMAdmin", "type": "user", "ugid": "somebody@pve"},
                {"path": "/pool/JD", "roleid": "PVEAdmin", "type": "group", "ugid": "lanista_admins"},
            ]),
            _ => json!({}),
        })
    });
    let t = pve.root_app("cluster_mode: false\nproxmox_public_ip: 192.0.2.2\n");
    crate::network::pretend_host(&t);
    t.program("id", "exit 0");
    t.program("chown", "exit 0");
    t.user("JD", 2, true);
    t.user("BO", 3, false);
    for (id, vmid) in [("JD", 105), ("BO", 107)] {
        let mut range = Range::find(&t.db, "rangeID", id).unwrap().unwrap();
        range.set("numberOfVMs", 1).set("rangeState", "SUCCESS");
        // The date of JD passed since the backup, that of BO not yet
        let end = Utc::now() + chrono::Duration::hours(if id == "JD" { -1 } else { 1 });
        range.set_time("expiresAt", end);
        t.db.save(&mut range).unwrap();
        let mut row = RangeVm::create();
        row.set("proxmoxID", vmid)
            .set("range", range.id())
            .set("name", format!("{id}-dc"));
        t.db.save(&mut row).unwrap();
    }
    let known = |id: i64, name: &str, pool: &str, template: bool| KnownVm {
        id,
        name: name.into(),
        pool: pool.into(),
        template,
    };
    let manifest = Manifest {
        public_ip: "192.0.2.1".into(),
        vms: vec![
            known(105, "JD-dc", "JD", false),
            known(106, "BO-dc", "BO", false), // another VM has its number now
            known(101, "debian-template", "SHARED", true),
            known(200, "elsewhere", "OTHER", false),
        ],
        ..Manifest::default()
    };
    let accounts = ["jd", "bo", "eve"].map(str::to_owned).into();
    let notes = restore::apply(&t, &manifest, &accounts).unwrap().join("\n");
    for part in [
        "Build these templates again: debian-template",
        "deploy them again: BO",
        "Missing VMs: 106 (BO-dc).",
        "changed from 192.0.2.1 to 192.0.2.2",
        "not in the backup: LATER.",
        "eve is not in the backup",
        "because of an old date: JD.",
    ] {
        assert!(notes.contains(part), "{part}: {notes}");
    }
    assert_eq!(notes.lines().count(), 7, "{notes}");
    assert!(*linked.lock());

    let range = |id: &str| Range::find(&t.db, "rangeID", id).unwrap().unwrap();
    assert_eq!(range("JD").range_state(), "SUCCESS");
    assert_eq!(range("BO").range_state(), "NEVER DEPLOYED");
    assert!(range("JD").expires_at().is_none() && range("BO").expires_at().is_some());
    assert_eq!(RangeVm::all(&t.db).unwrap().len(), 1);
    assert!(User::find(&t.db, "userID", "JD").unwrap().is_some());

    let changes = pve.changes();
    let has = |method: &str, parts: &[&str]| {
        changes
            .iter()
            .any(|c| c.starts_with(method) && parts.iter().all(|p| c.contains(p)))
    };
    assert!(has(
        "PUT /access/users/jd@pam",
        &["lanista_admins", "lanista_users", "mine"]
    ));
    assert!(!has("PUT /access/users/bo@pam", &["lanista_admins"]));
    let revoked: Vec<_> = changes
        .iter()
        .filter(|c| c.contains("\"delete\""))
        .collect();
    assert_eq!(revoked.len(), 1, "{revoked:?}");
    assert!(revoked[0].contains("bo@pam"));
}
