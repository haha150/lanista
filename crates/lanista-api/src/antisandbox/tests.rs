use super::*;
use crate::app::testing::TestApp;
use crate::proxmox::pretend::{self, Pretend};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use parking_lot::Mutex;
use std::time::{Duration, Instant};

/// A range with a router and one Windows VM. The pretended Proxmox remembers what is done to it.
struct Pc {
    on: bool,
    config: Value,
    snapshot: Option<Value>,
    /// The last script that was sent to it.
    script: String,
    fail_at: &'static str,
    /// So many questions to the guest agent get no answer.
    missed: usize,
}

fn proxmox(pc: Arc<Mutex<Pc>>) -> Pretend {
    pretend::start(move |what, body| {
        let mut pc = pc.lock();
        if !pc.fail_at.is_empty() && what.contains(pc.fail_at) {
            return Err("it is broken".into());
        }
        if pc.missed > 0 && what.contains("/agent/") {
            pc.missed -= 1;
            return Err("QEMU guest agent is not running".into());
        }
        let status = if pc.on { "running" } else { "stopped" };
        let tags = pc.config["tags"].as_str().unwrap_or_default().to_owned();
        let vms = json!([
            {"type": "qemu", "vmid": 101, "name": "ALI-pc", "node": "pve", "pool": "ALI", "status": status, "tags": tags},
            {"type": "qemu", "vmid": 102, "name": "ALI-router-debian13-x64", "node": "pve", "pool": "ALI"}]);
        let task = json!("UPID:pve:0:0:0:x:101:u:");
        let path = what.replace("/nodes/pve/qemu/101", "");
        Ok(match path.as_str() {
            "GET /cluster/resources?type=vm" => vms,
            "GET /pools/?poolid=ALI&type=qemu" => {
                // Without the tags, as the real one
                let mut members = vms;
                members[0].as_object_mut().unwrap().remove("tags");
                json!([{ "members": members }])
            }
            "GET /nodes/pve/status" => json!({"cpuinfo": {"vendor": "GenuineIntel"}}),
            "GET /status/current" => json!({"vmid": 101, "name": "ALI-pc", "status": status}),
            "GET /config" => pc.config.clone(),
            "GET /snapshot" => match pc.snapshot {
                Some(_) => json!([{"name": SNAPSHOT}, {"name": "current"}]),
                None => json!([{"name": "current"}]),
            },
            "POST /snapshot" => {
                pc.snapshot = Some(pc.config.clone());
                task
            }
            "DELETE /snapshot/lanista_before_antisandbox" => {
                pc.snapshot = None;
                task
            }
            "POST /snapshot/lanista_before_antisandbox/rollback" => {
                pc.config = pc.snapshot.clone().unwrap();
                pc.on = false;
                task
            }
            "POST /config" => {
                assert!(!pc.on, "the VM must be off for {body}");
                for name in ["args", "vmgenid", "lock"] {
                    assert!(body.get(name).is_none(), "only root can set {name}");
                }
                for name in body["delete"].as_str().unwrap_or_default().split(',') {
                    pc.config.as_object_mut().unwrap().remove(name);
                }
                for (name, value) in body.as_object().unwrap() {
                    if name != "delete" {
                        pc.config[name] = value.clone();
                    }
                }
                task
            }
            "POST /status/start" => {
                pc.on = true;
                task
            }
            "POST /status/shutdown" | "POST /status/stop" => {
                pc.on = false;
                task
            }
            "GET /agent/get-osinfo" if pc.on => json!({"result": {"id": "mswindows"}}),
            "POST /agent/file-write" => {
                pc.script = body["content"].as_str().unwrap().into();
                pc.missed = 2; // a busy Windows
                Value::Null
            }
            "POST /agent/exec" => {
                if pc.script.contains("qemu-ga.exe") {
                    pc.on = false;
                }
                json!({"pid": 5})
            }
            "GET /agent/exec-status?pid=5" => {
                let answer = |marks: &str| pc.script.contains(marks);
                let out = if answer("domainController =") {
                    json!({"build": 26200, "encrypted": false, "domainController": false, "cards": [{
                        "mac": "BC:24:11:00:00:01", "name": "Ethernet", "fixed": true, "address": "10.2.10.21",
                        "prefix": 24, "gateway": "10.2.10.254", "dns": ["10.2.10.254"], "category": "Public"}]})
                } else if answer("$p.dropFiles") {
                    json!({"removed": 5, "notes": ["nobody has logged in"]})
                } else if answer("Win32_Fan") {
                    json!(["The chipset is old"])
                } else {
                    json!(true)
                };
                json!({"exited": 1, "exitcode": 0, "out-data": out.to_string()})
            }
            other => return Err(format!("not known: {other}")),
        })
    })
}

fn pc() -> Arc<Mutex<Pc>> {
    let config = json!({"ostype": "win11", "bios": "ovmf", "boot": "order=virtio0", "tags": "blue",
        "virtio0": "local:1/a.qcow2,iothread=1,size=250G", "net0": "virtio=BC:24:11:00:00:01,bridge=vmbr1002,tag=10"});
    let pc = Pc {
        on: true,
        config,
        snapshot: None,
        script: String::new(),
        fail_at: "",
        missed: 0,
    };
    Arc::new(Mutex::new(pc))
}

/// Does the work of the root service until nothing happens any more.
fn wait(t: &TestApp, key: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(40);
    loop {
        root::run(t).unwrap();
        let (_, answer) = t.call("GET", "/range/antisandbox", key, json!(null));
        if answer["machines"][0]["state"] != WORKING {
            return answer["machines"][0].clone();
        }
        assert!(Instant::now() < end, "{answer}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn start(pc: &Arc<Mutex<Pc>>) -> (Pretend, TestApp, String) {
    let pve = proxmox(pc.clone());
    let t = pve.app("");
    // In the place of root's program: writes down what it gets
    t.program(
        "pvesh",
        &format!("echo \"$@\" >> {}", t.path("pvesh.log").display()),
    );
    let (_, key) = t.user("ALI", 2, false);
    (pve, t, key)
}

#[test]
fn on_and_off() {
    let pc = pc();
    let (_pve, t, key) = start(&pc);
    let call = |method: &str, path: &str, body| t.call(method, path, &key, body);
    let before = pc.lock().config.clone();

    let (_, answer) = call("GET", "/range/antisandbox", json!(null));
    assert_eq!(answer["machines"].as_array().unwrap().len(), 1, "no router");
    assert_eq!(answer["machines"][0]["state"], "off");
    assert_eq!(answer["profiles"][0]["name"], "dell-optiplex");

    let wanted = json!({"machines": ["ali-pc"], "owner": "Zoë \"Z\" O'Neil", "dropFiles": true});
    let (status, answer) = call("POST", "/range/antisandbox", wanted.clone());
    assert_eq!(status, 202, "{answer}");
    // Nothing else may touch the VM now
    let (status, _) = call("POST", "/range/antisandbox", wanted.clone());
    assert_eq!(status, 409);
    assert_eq!(call("POST", "/range/deploy", json!({})).0, 409);
    assert_eq!(call("PUT", "/testing/start", json!({})).0, 409);

    let machine = wait(&t, &key);
    assert_eq!(machine["state"], ON, "{machine}");
    assert_eq!(machine["remaining"], json!(["The chipset is old"]));
    assert_eq!(machine["notes"], json!(["nobody has logged in"]));
    {
        let pc = pc.lock();
        assert!(pc.on && pc.snapshot.as_ref() == Some(&before));
        assert_eq!(
            (&pc.config["agent"], &pc.config["tags"]),
            (&json!("0"), &json!("blue;antisandbox"))
        );
        assert!(pc.config.get("virtio0").is_none());
        assert!(
            pc.config["net0"]
                .as_str()
                .unwrap()
                .starts_with("e1000e=B8:CA:3A:")
        );
    }
    let log = std::fs::read_to_string(t.path("pvesh.log")).unwrap();
    assert!(
        log.starts_with(
            "set /nodes/pve/qemu/101/config --args -global host-x86_64-cpu.hypervisor=off"
        ),
        "{log}"
    );
    assert!(log.contains("uefi=on") && !log.contains("Zo"), "{log}");

    // Its address comes from the config now, and a golden range cannot be made of it
    let range = Range::find(&t.db, "rangeID", "ALI").unwrap().unwrap();
    assert_eq!(hidden_vms(&t, &range).unwrap(), ["ALI-pc"]);
    let config =
        "lanista:\n  - vm_name: \"{{ range_id }}-pc\"\n    vlan: 10\n    ip_last_octet: 21\n";
    std::fs::create_dir_all(t.path("ranges/ALI")).unwrap();
    std::fs::write(range_config::path(&t, "ALI"), config).unwrap();
    let vms = call("GET", "/range", json!(null)).1["VMs"].clone();
    let pc_ip = vms
        .as_array()
        .unwrap()
        .iter()
        .find(|vm| vm["name"] == "ALI-pc");
    assert_eq!(pc_ip.unwrap()["ip"], "10.2.10.21");
    assert_eq!(call("POST", "/range/antisandbox", wanted).0, 409);

    let (status, answer) = call(
        "POST",
        "/range/antisandbox/disable",
        json!({"machines": ["101"]}),
    );
    assert_eq!(status, 200, "{answer}");
    assert!(pc.lock().on && pc.lock().snapshot.is_none() && pc.lock().config == before);
    assert!(hidden_vms(&t, &range).unwrap().is_empty());
    let (status, _) = call(
        "POST",
        "/range/antisandbox/disable",
        json!({"machines": ["101"]}),
    );
    assert_eq!(status, 409, "it is off");
}

#[test]
fn a_failure_goes_back() {
    let pc = pc();
    let (_pve, t, key) = start(&pc);
    let before = pc.lock().config.clone();
    t.program("pvesh", "echo no permission >&2; exit 2");
    let wanted = json!({"machines": ["ALI-pc"]});
    assert_eq!(
        t.call("POST", "/range/antisandbox", &key, wanted.clone()).0,
        202
    );
    let machine = wait(&t, &key);
    let error = machine["error"].as_str().unwrap();
    assert_eq!(machine["state"], ERROR);
    assert!(
        error.contains("no permission") && error.ends_with("back in its old state"),
        "{error}"
    );
    assert!(pc.lock().on && pc.lock().config == before);

    // Going back fails too: only `disable` may try it again
    pc.lock().fail_at = "/rollback";
    assert_eq!(
        t.call("POST", "/range/antisandbox", &key, wanted.clone()).0,
        202
    );
    assert!(
        wait(&t, &key)["error"]
            .as_str()
            .unwrap()
            .contains("it is broken")
    );
    assert_eq!(
        t.call("POST", "/range/antisandbox", &key, wanted.clone()).0,
        409
    );
    pc.lock().fail_at = "";
    assert_eq!(
        t.call("POST", "/range/antisandbox/disable", &key, wanted).0,
        200
    );
    assert!(pc.lock().config == before);
}

#[test]
fn what_is_refused() {
    let pc = pc();
    let (pve, t, key) = start(&pc);
    for (body, want) in [
        (json!({}), "at least one VM"),
        (
            json!({"machines": ["ALI-router-debian13-x64"]}),
            "not a VM of this range",
        ),
        (json!({"machines": ["7"]}), "not a VM of this range"),
        (
            json!({"machines": ["ALI-pc"], "profile": "x"}),
            "dell-optiplex",
        ),
        (
            json!({"machines": ["ALI-pc"], "owner": "a\nb"}),
            "60 characters",
        ),
    ] {
        let (status, answer) = t.call("POST", "/range/antisandbox", &key, body);
        assert_eq!(status, 400, "{answer}");
        assert!(answer["error"].as_str().unwrap().contains(want), "{answer}");
    }
    assert!(pve.changes().is_empty());
    pc.lock().config["ostype"] = "l26".into();
    let body = json!({"machines": ["ALI-pc"]});
    let (status, answer) = t.call("POST", "/range/antisandbox", &key, body);
    assert_eq!(status, 400, "{answer}");
    assert_eq!(answer["error"], "ALI-pc: it is not a Windows VM");
    assert!(pve.changes().is_empty());
}

/// A record that somebody else wrote must not make root change another VM.
#[test]
fn root_checks_the_vm() {
    let pc = pc();
    let (_pve, t, _) = start(&pc);
    let other = t.range("BOB", 3);
    let mut record = HiddenVm::create();
    record
        .set("range", other.id())
        .set("vmid", 101)
        .set("vm", "ALI-pc")
        .set("state", WORKING)
        .set("profile", "dell-optiplex")
        .set("hardware", root::WANTED);
    t.db.save(&mut record).unwrap();
    root::run(&t).unwrap();
    let record = HiddenVm::by_id(&t.db, record.id()).unwrap().unwrap();
    assert_eq!(record.hardware(), "it is not a VM of this range");
    assert!(!t.path("pvesh.log").exists());
    // After a restart nobody works on it any more
    reconcile_at_start(&t).unwrap();
    assert_eq!(
        HiddenVm::by_id(&t.db, record.id())
            .unwrap()
            .unwrap()
            .state(),
        ERROR
    );
}

/// Windows PowerShell reads a file without a mark as text of an old code page, and the guest agent takes 60 KiB.
#[test]
fn scripts() {
    let lib = include_str!("lib.ps1");
    for script in [
        include_str!("inspect.ps1"),
        include_str!("prepare.ps1"),
        include_str!("hide.ps1"),
        include_str!("check.ps1"),
        include_str!("finish.ps1"),
    ] {
        assert!(script.is_ascii());
        assert!(BASE64_STANDARD.encode(script).len() + lib.len() < 50 << 10);
    }
    assert!(lib.is_ascii());
}
