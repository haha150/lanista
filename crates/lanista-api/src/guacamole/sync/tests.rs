use super::*;
use crate::app::testing;
use std::sync::mpsc::{Receiver, channel};
use std::thread::sleep;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

fn login(user: &str, password: &str) -> ConnectLogin {
    ConnectLogin {
        user: user.into(),
        password: password.into(),
    }
}

fn machine(name: &str, ip: &str, os: &str, logins: Vec<ConnectLogin>) -> ConnectMachine {
    ConnectMachine {
        name: name.into(),
        ip: ip.into(),
        os: os.into(),
        logins,
        ..ConnectMachine::default()
    }
}

#[test]
fn offers_connections() {
    let debian = || vec![login("debian", "debian")];
    let info = ConnectInfo {
        range_id: "R1".into(),
        network: "10.7.0.0/16".into(),
        machines: vec![
            machine(
                "R1-win",
                "10.7.10.5",
                "windows",
                vec![
                    login(r"R1-win\localuser", "pw"),
                    login(r"corp\admin", "pw2"),
                ],
            ),
            machine("R1-web", "10.7.10.6", "linux", debian()),
            machine("R1-key", "10.7.10.7", "linux", vec![login("lanista", "")]),
            machine("R1-liar", "10.8.10.6", "linux", debian()),
            machine("R1-off", "", "linux", debian()),
        ],
        ..ConnectInfo::default()
    };
    let mut settings = Settings {
        file_transfer: false,
        sharing: false,
        ..Settings::default()
    };
    let got = connections(&info, &settings, "KEY");
    let names: Vec<_> = got.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        ["R1-key", "R1-web", "R1-win", r"R1-win (corp\admin)"]
    );
    let admin = &got[r"R1-win (corp\admin)"];
    assert_eq!(admin.protocol, "rdp");
    for (name, value) in [
        ("domain", "corp"),
        ("username", "admin"),
        ("password", "pw2"),
        ("port", "3389"),
        ("enable-drive", "false"),
        ("disable-copy", "false"),
    ] {
        assert_eq!(admin.params[name], value);
    }
    assert!(!admin.params.contains_key("recording-path"));
    let key = &got["R1-key"];
    assert_eq!((key.protocol, &*key.params["private-key"]), ("ssh", "KEY"));
    assert_eq!(key.params["port"], "22");
    assert!(!key.params.contains_key("password"));

    settings.recording = true;
    let got = connections(&info, &settings, "");
    assert_eq!(got.len(), 3, "no key, no connection");
    assert!(got["R1-web"].params.contains_key("recording-path"));
}

#[test]
fn who_may_use_what() {
    let t = testing::app("");
    t.user("AD", 2, true);
    let (mut bob, _) = t.user("Bob", 3, false);
    t.user("ROOT", 1, true);
    let shared = t.range("SHARED", 7);
    bob.add_to("ranges", shared.id());
    t.db.save(&mut bob).unwrap();
    let all = people(&t).unwrap();
    let users: Vec<_> = all
        .users
        .iter()
        .map(|(n, u)| (n.as_str(), u.admin))
        .collect();
    assert_eq!(users, [("ad-2", true), ("bob-3", false)]);
    assert_eq!(all.users["bob-3"].full_name, "Bob");
    assert_eq!(all.admins, BTreeSet::from(["ad-2".into()]));
    let bob = BTreeSet::from(["bob-3".to_owned()]);
    assert_eq!(all.members, HashMap::from([(3, bob.clone()), (7, bob)]));
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn tree(api: &Api) -> TreeGroup {
    api.get("connectionGroups/ROOT/tree").unwrap()
}

/// Needs a Guacamole (`test/guacamole/run.sh` starts one): its address, the name of its header, and the address of an
/// SSH server for u/pw.
#[test]
fn with_a_real_guacamole() {
    let variable = |name| std::env::var(name).unwrap_or_default();
    let base = variable("GUACAMOLE_TEST_URL");
    let header = variable("GUACAMOLE_TEST_HEADER");
    let target = variable("GUACAMOLE_TEST_SSH");
    if base.is_empty() {
        return eprintln!("GUACAMOLE_TEST_URL is not set");
    }
    let mut settings = Settings {
        file_transfer: false,
        clipboard: false,
        ..Settings::default()
    };
    let range = |number: i64, members: &[&str], user: &str, machines: &[&str]| {
        let params = BTreeMap::from([
            ("hostname", target.clone()),
            ("port", "22".into()),
            ("username", user.into()),
            ("password", "pw".into()),
        ]);
        let protocol = "ssh";
        let connection = Connection { protocol, params };
        WantedRange {
            group: format!("range-{number}"),
            members: names(members),
            connections: machines
                .iter()
                .map(|m| ((*m).to_owned(), connection.clone()))
                .collect(),
        }
    };
    let user = |name: &str, admin| {
        let full_name = name.to_uppercase();
        (name.to_owned(), WantedUser { full_name, admin })
    };
    let mut want = Wanted {
        users: [
            user("boss-1", true),
            user("ann-2", false),
            user("bob-3", false),
        ]
        .into(),
        ranges: [
            (
                "R1".to_owned(),
                range(1, &["ann-2", "boss-1"], "u", &["R1-web", "R1-db"]),
            ),
            (
                "R2".to_owned(),
                range(2, &["bob-3", "boss-1"], "u", &["R2-web"]),
            ),
        ]
        .into(),
    };
    let sign_in = |name: &str| {
        let mut api = Api::new(&base, &header);
        let url = format!("{}/tokens", api.base);
        let form = "application/x-www-form-urlencoded";
        let request = ureq::post(url).header("Content-Type", form);
        let mut answer = request.header(&header, name).send("").unwrap();
        let answer: Value = answer.body_mut().read_json().unwrap();
        api.token = answer["authToken"].as_str().unwrap().to_owned();
        api.header = "X-Unused".into(); // from here on, only the token counts
        api
    };
    let sees = |name: &str, machines: &[&str]| {
        let root = tree(&sign_in(name));
        let folders = root.child_connection_groups.iter();
        let got = folders.flat_map(|f| &f.child_connections);
        let got: BTreeSet<_> = got.map(|c| c.name.clone()).collect();
        assert_eq!(got, names(machines), "{name}");
    };

    let mut api = Api::new(&base, &header);
    assert_eq!(api.apply(&want, &settings).unwrap(), 3);
    assert_eq!(api.apply(&want, &settings).unwrap(), 3); // nothing to do
    sees("ann-2", &["R1-db", "R1-web"]);
    sees("bob-3", &["R2-web"]);
    sees("boss-1", &["R1-db", "R1-web", "R2-web"]);

    // Lanista restarted: it does not know what it wrote before
    api = Api::new(&base, &header);
    assert_eq!(api.apply(&want, &settings).unwrap(), 3);
    let web = api.ids[&("R1".to_owned(), "R1-web".to_owned())].clone();
    let (ann, bob) = (sign_in("ann-2"), sign_in("bob-3"));
    let refused = |api: &Api, path: &str| api.get::<Value>(path).is_err();
    assert!(refused(&bob, &format!("connections/{web}")));
    assert!(refused(&ann, &format!("connections/{web}/parameters")));

    let session = Tunnel::open(&base, &ann.token, &web, "postgresql");
    session.wait_until_ready();
    sleep(Duration::from_secs(2));

    // A colleague without access to the range joins with a link, and stays in after the next sync
    let active: BTreeMap<String, ActiveConnection> = ann.get("activeConnections").unwrap();
    assert_eq!(active.len(), 1);
    let root = tree(&api);
    let mut machines = root
        .child_connection_groups
        .iter()
        .flat_map(|f| &f.child_connections);
    let machine = machines.find(|c| c.identifier == web).unwrap();
    assert_eq!(machine.sharing_profiles.len(), 1);
    let profile = &machine.sharing_profiles[0].identifier;
    let id = active.keys().next().unwrap();
    let path = format!("activeConnections/{id}/sharingCredentials/{profile}");
    let share: Value = ann.get(&path).unwrap();
    let key = share["values"]["key"].as_str().unwrap();
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([("token", bob.token.as_str()), ("key", key)])
        .finish();
    let form_type = "application/x-www-form-urlencoded";
    // The answer may be an error, but then the session is there anyway
    let _ = bob.send(Method::POST, "/tokens", form_type, Some(form.into()));
    let path = "/session/data/postgresql-shared/connectionGroups/ROOT/tree";
    let shared = bob.send(Method::GET, path, "application/json", None);
    let shared: TreeGroup = parse(&shared.unwrap()).unwrap();
    assert_eq!(shared.child_connections.len(), 1);
    let id = &shared.child_connections[0].identifier;
    let guest = Tunnel::open(&base, &bob.token, id, "postgresql-shared");
    guest.wait_until_ready();
    sleep(Duration::from_secs(1));
    assert_eq!(api.apply(&want, &settings).unwrap(), 3);
    sleep(Duration::from_secs(2));
    assert!(!session.ended() && !guest.ended(), "a sync ended a session");

    // Ann loses R1, R2 is gone, bob is gone, a password changed
    want.ranges = [("R1".to_owned(), range(1, &["boss-1"], "new", &["R1-web"]))].into();
    want.users.remove("bob-3");
    assert_eq!(api.apply(&want, &settings).unwrap(), 1);
    sleep(Duration::from_secs(3));
    assert!(session.ended() && guest.ended(), "sessions without access");
    sees("ann-2", &[]);
    sees("boss-1", &["R1-web"]);
    let params: Value = api.get(&format!("connections/{web}/parameters")).unwrap();
    assert_eq!(params["username"], "new");

    settings.sharing = false;
    assert_eq!(api.apply(&want, &settings).unwrap(), 1);
    assert_eq!(api.get::<Value>("sharingProfiles").unwrap(), json!({}));
    assert_eq!(api.apply(&Wanted::default(), &settings).unwrap(), 0);
}

/// A session, as a browser has it. The channel closes when it ends.
struct Tunnel(Receiver<String>);

impl Tunnel {
    fn open(base: &str, token: &str, id: &str, source: &str) -> Self {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("token", token),
                ("GUAC_DATA_SOURCE", source),
                ("GUAC_ID", id),
                ("GUAC_TYPE", "c"),
                ("GUAC_WIDTH", "800"),
                ("GUAC_HEIGHT", "600"),
                ("GUAC_DPI", "96"),
                ("GUAC_IMAGE", "image/png"),
            ])
            .finish();
        let base = base.replacen("http", "ws", 1);
        let url = format!("{base}/guacamole/websocket-tunnel?{query}");
        let mut request = url.into_client_request().unwrap();
        let protocol = "guacamole".parse().unwrap();
        request
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", protocol);
        let (mut socket, _) = tungstenite::connect(request).unwrap();
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            while let Ok(message) = socket.read() {
                let Ok(text) = message.into_text() else {
                    return;
                };
                for instruction in text.split(';') {
                    // A client that does not answer is dropped
                    if instruction.starts_with("4.sync,") {
                        let _ = socket.send(Message::text(format!("{instruction};")));
                    }
                    if instruction.starts_with("10.disconnect") {
                        return;
                    }
                }
                let _ = sender.send(text.to_string());
            }
        });
        Self(receiver)
    }

    fn wait_until_ready(&self) {
        loop {
            let text = self.0.recv_timeout(Duration::from_secs(15)).unwrap();
            assert!(!text.contains("5.error"), "the session failed: {text}");
            if text.contains("5.ready") || text.contains("4.size") {
                return;
            }
        }
    }

    fn ended(&self) -> bool {
        use std::sync::mpsc::TryRecvError;
        loop {
            match self.0.try_recv() {
                Ok(_) => {}
                Err(e) => return e == TryRecvError::Disconnected,
            }
        }
    }
}
