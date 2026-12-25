use super::*;
use crate::app::testing;
use crate::test_requests::call;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

#[test]
fn which_requests_need_root() {
    for (request, root) in [
        ("POST /tailnets", true),
        ("DELETE /tailnets/team", true),
        ("GET /tailnets", false),
        ("PUT /tailnets/team", false),
        ("POST /tailnets/team/join", false),
        ("DELETE /tailnets/team/devices/3", false),
        ("GET /tailnets/team/devices", false),
    ] {
        let (method, path) = request.split_once(' ').unwrap();
        let path = format!("/api/v2{path}");
        assert_eq!(
            changes_services(&method.parse().unwrap(), &path),
            root,
            "{request}"
        );
    }
}

#[test]
fn addresses() {
    for (address, host) in [
        ("https://vpn.example.com", Some("vpn.example.com")),
        ("http://192.168.1.5:8480", Some("192.168.1.5")),
        ("http://[fd00::1]:8480", Some("fd00::1")),
        ("ftp://x", None),
        ("x", None),
        ("http:///x", None),
        ("https://a b", None),
        ("https://a\"b", None),
        ("https://a\n", None),
    ] {
        assert_eq!(host_of(address).as_deref(), host, "{address}");
    }
}

#[test]
fn devices_and_routers() {
    let users = HashMap::from([("u-ali".to_owned(), "ALI".to_owned())]);
    let tagged = |tag: &str| Node {
        tags: vec![tag.into()],
        ..Node::default()
    };
    let user = headscale::User {
        name: "u-ali".into(),
        ..headscale::User::default()
    };
    let ali = Node {
        user,
        ..Node::default()
    };
    for (node, kind, owner) in [
        (ali, "user", "ALI"),
        (tagged("tag:range-3"), "range", ""),
        (tagged("tag:svc-files"), "service", "files"),
    ] {
        let d = device(node, &users);
        assert_eq!((d.kind, d.owner.as_str()), (kind, owner));
    }
    let mut node = tagged("tag:range-42");
    node.available_routes = vec!["10.7.10.0/24".into()];
    assert_eq!(range_of(&node), Some(42), "whatever it announces");
    node.tags.clear();
    assert_eq!(range_of(&node), None, "somebody's own device");
}

#[test]
fn old_routers() {
    let node = |id: &str, online| Node {
        id: id.into(),
        online,
        ..Node::default()
    };
    let (on, off) = (|id| node(id, true), |id| node(id, false));
    for (what, routers, current, want) in [
        (
            "moved, the old tailnet has not noticed yet",
            vec![("old", vec![on("1")]), ("new", vec![on("2")])],
            "new",
            Some("old"),
        ),
        (
            "config changed, but this deployment did not touch the router",
            vec![("old", vec![on("1")])],
            "new",
            None,
        ),
        (
            "the router was made anew",
            vec![("new", vec![off("1"), on("2")])],
            "new",
            Some("new"),
        ),
        (
            "the router is off",
            vec![("new", vec![off("1")])],
            "new",
            None,
        ),
        (
            "Tailscale is switched off",
            vec![("old", vec![off("1")])],
            "",
            Some("old"),
        ),
    ] {
        let routers = routers
            .into_iter()
            .map(|(n, r)| (n.to_owned(), r))
            .collect();
        let want: Vec<_> = want
            .map(|n| (n.to_owned(), "1".to_owned()))
            .into_iter()
            .collect();
        assert_eq!(stale(&routers, current), want, "{what}");
    }
}

#[test]
fn names_in_configs() {
    let name = |config: &str| name_in_config(config.as_bytes());
    assert_eq!(
        name("router: {tailscale: {enabled: yes, tailnet: team}}"),
        "team"
    );
    assert_eq!(
        name("router: {tailscale: {enabled: false, tailnet: team}}"),
        ""
    );
    assert_eq!(name("router: {tailscale: {enabled: true}}"), "");
    assert_eq!(name("router:"), "");
    let odd = "router: {tailscale: {enabled: true, tailnet: 12}}";
    assert_eq!(name(odd), "12", "an error later, not silence");
    assert_eq!(name("a: ["), "");
}

/// Runs a real Headscale without systemd.
struct Plain {
    program: PathBuf,
    dir: tempfile::TempDir,
    fail: Cell<bool>,
    calls: RefCell<Vec<String>>,
    server: RefCell<Option<Child>>,
    key: RefCell<String>,
}

impl Host for Plain {
    fn create(&self, _: &str, port: i64, url: &str) -> anyhow::Result<String> {
        if self.fail.get() {
            bail!("no systemd");
        }
        let (dir, file) = (self.dir.path(), self.dir.path().join("c.yaml"));
        let derp = dir.join("derp.yaml");
        fs::write(
            &derp,
            "regions: {900: {regionid: 900, regioncode: t, regionname: t, nodes: [{name: 900a, regionid: 900, hostname: derp.invalid}]}}\n",
        )?;
        let config = headscale::config(&format!("127.0.0.1:{port}"), url, dir, dir).replace(
            r#"urls: ["https://controlplane.tailscale.com/derpmap/default"]"#,
            &format!("urls: []\n  paths: [{derp:?}]"),
        );
        fs::write(&file, config)?;
        let mut command = Command::new(&self.program);
        command.arg("-c").arg(&file).arg("serve");
        command.stdout(Stdio::null()).stderr(Stdio::null());
        self.server.replace(Some(command.spawn()?));
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", port as u16)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let key = headscale::new_api_key(&self.program, &file)?;
        self.key.replace(key.clone());
        Ok(key)
    }

    fn remove(&self, name: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("remove {name}"));
        Ok(())
    }

    fn repair(&self, name: &str, port: i64, url: &str) -> anyhow::Result<()> {
        let mut calls = self.calls.borrow_mut();
        calls.push(format!("repair {name} {port} {url}"));
        Ok(())
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

/// The whole life of a tailnet with a real Headscale: its API, and whether it accepts our policies.
#[test]
fn life_of_a_tailnet_with_real_headscale() {
    let Some(program) = std::env::var_os("LANISTA_HEADSCALE_BIN") else {
        eprintln!("skipped: set LANISTA_HEADSCALE_BIN (make test-tailnet does)");
        return;
    };
    let host = Plain {
        program: program.into(),
        dir: tempfile::tempdir().unwrap(),
        fail: Cell::new(true),
        calls: RefCell::default(),
        server: RefCell::default(),
        key: RefCell::default(),
    };
    let t = testing::app("proxmox_public_ip: 192.168.1.5\n");
    let (_, admin) = t.user("ADM", 2, true);
    let (mut alice, alice_key) = t.user("ALI", 3, false);
    let (_, bob) = t.user("BOB", 7, false);
    let make = |key: &str, body: Value| {
        call(&t, ("POST", "/tailnets"), key, body, |ctx| {
            create(ctx, &host)
        })
    };
    assert_eq!(make(&alice_key, json!({"name": "team"})).0, 403);
    for bad in [
        json!({"name": "Bad Name"}),
        json!({"name": "team", "url": "ftp://x"}),
        json!({"name": "team", "url": "http://vpn.example.com:8480"}),
        json!({"name": "team", "url": "HTTP://vpn.example.com:8480"}),
    ] {
        assert_eq!(make(&admin, bad.clone()).0, 400, "{bad}");
    }
    let (code, m) = make(&admin, json!({"name": "team"}));
    assert_eq!(
        (code, &m["error"]),
        (500, &json!("creating the tailnet failed: no systemd"))
    );
    assert_eq!(host.calls.take(), ["remove team"]);
    assert!(find(&t, "team").unwrap().is_none());
    host.fail.set(false);
    let (code, m) = make(&admin, json!({"name": "team"}));
    let team = || find(&t, "team").unwrap().unwrap();
    assert_eq!(code, 201, "{m}");
    assert!(
        m["url"]
            .as_str()
            .unwrap()
            .starts_with("http://192.168.1.5:8")
    );
    assert!(!m.to_string().contains(&*host.key.borrow()));
    assert!(!team().api_key().contains(&*host.key.borrow()));
    assert_eq!(make(&admin, json!({"name": "team"})).0, 409);

    // Only ALI may join: Bob does not even see the tailnet
    let ask = |method: &str, path: &str, key: &str, body: Value| {
        let (status, body) = t.call(method, path, key, body);
        (status.as_u16(), body)
    };
    let body = json!({"rangeIDs": ["ALI"], "services": [{"name": "files", "ports": "445"}]});
    let (code, m) = ask("PUT", "/tailnets/team", &admin, body);
    assert_eq!((code, &m["rangeIDs"]), (200, &json!(["ALI"])), "{m}");
    assert_eq!(m["services"][0]["protocol"], "tcp");
    assert_eq!(
        ask("PUT", "/tailnets/team", &admin, json!({"rangeIDs": ["X"]})).0,
        404
    );
    assert_eq!(ask("PUT", "/tailnets/team", &alice_key, json!({})).0, 403);
    assert_eq!(ask("GET", "/tailnets", &bob, Value::Null).1, json!([]));
    let join = |key: &str, body| ask("POST", "/tailnets/team/join", key, body);
    assert_eq!(join(&bob, Value::Null).0, 404);
    assert_eq!(
        ask("GET", "/tailnets/team/devices", &bob, Value::Null).0,
        404
    );
    assert_eq!(
        ask("GET", "/tailnets/team/devices", &alice_key, Value::Null).1,
        json!([])
    );
    assert_eq!(
        ask(
            "DELETE",
            "/tailnets/team/devices/1",
            &alice_key,
            Value::Null
        )
        .0,
        404
    );
    let (_, m) = join(&alice_key, Value::Null);
    let command = m["command"].as_str().unwrap();
    assert!(
        command.starts_with("tailscale up --login-server=http://192.168.1.5:8")
            && command.contains(" --auth-key=")
            && command.ends_with(" --accept-routes"),
        "{command}"
    );
    assert_eq!(join(&alice_key, json!({"service": "files"})).0, 403);
    assert_eq!(join(&admin, json!({"service": "nope"})).0, 404);
    let (_, m) = join(&admin, json!({"service": "files"}));
    assert!(
        m["command"]
            .as_str()
            .unwrap()
            .ends_with(" --hostname=files")
    );

    let policy = || -> String {
        let client = client(&t, &team()).unwrap();
        client
            .call(http::Method::GET, "policy", None, "policy")
            .unwrap()
    };
    let p = policy();
    assert!(p.contains("u-ali@") && p.contains("10.3.0.0/16:*"), "{p}");
    assert!(!p.contains("u-bob@") && !p.contains("10.7."), "{p}");

    // What a deployment gets
    let range = |id: &str| Range::find(&t.db, "rangeID", id).unwrap().unwrap();
    let config = b"router: {tailscale: {enabled: true, tailnet: team}}";
    fs::create_dir_all(t.path("ranges/ALI")).unwrap();
    for _ in 0..2 {
        let vars = deploy_vars(&t, &range("ALI"), config).unwrap();
        let server = vars["login_server"].as_str().unwrap();
        assert!(server.starts_with("http://172.31.255.254:"));
        let file = fs::metadata(vars["auth_key_file"].as_str().unwrap()).unwrap();
        assert!(file.permissions().mode() & 0o777 == 0o600 && file.len() >= 20);
        assert_eq!(vars["services"][0]["allowInTesting"], false);
    }
    assert!(deploy_vars(&t, &range("BOB"), config).is_err());
    let off = b"router: {tailscale: {enabled: false, tailnet: team}}";
    assert!(deploy_vars(&t, &range("BOB"), off).unwrap().is_empty());
    tidy(&t, &range("ALI"), config);

    // Alice loses the range, and then she is deleted
    alice.set("ranges", json!([]));
    t.db.save(&mut alice).unwrap();
    sync(&t, &team()).unwrap();
    assert!(!policy().contains("10.3.0.0/16:*"), "{}", policy());
    t.db.delete(&alice).unwrap();
    sync(&t, &team()).unwrap();
    let users = client(&t, &team()).unwrap().users().unwrap();
    assert!(!policy().contains("u-ali@") && !users.iter().any(|u| u.name == "u-ali"));

    repair_with(&t, &host);
    let want = format!("repair team {} {}", team().port(), team().url());
    assert_eq!(host.calls.take(), [want]);
    let remove = |key: &str| {
        call(&t, ("DELETE", "/tailnets/team"), key, Value::Null, |ctx| {
            delete(ctx, &host)
        })
    };
    assert_eq!(remove(&bob).0, 403);
    assert_eq!(remove(&admin).0, 200);
    assert!(find(&t, "team").unwrap().is_none());
    assert_eq!(remove(&admin).0, 404);
}
