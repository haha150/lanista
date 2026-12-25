use super::*;
use crate::app::testing::{self, TestApp};
use crate::models::{Range, Table, User};
use axum::extract::WebSocketUpgrade;
use axum::response::IntoResponse;
use http::Request;
use std::io::Read;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

/// Answers requests in the background, until the test program ends.
fn listen(router: axum::Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            axum::serve(listener, service).await.unwrap();
        });
    });
    address
}

/// Method, address and headers of the requests that arrived.
type Seen = Arc<Mutex<Vec<(String, http::HeaderMap)>>>;

/// An empty Guacamole that takes everything. `/guacamole/echo` sends back what it gets, and so does the tunnel.
fn pretend_guacamole() -> (SocketAddr, Seen) {
    let seen = Seen::default();
    let list = seen.clone();
    let tunnel = |ws: WebSocketUpgrade| async {
        ws.protocols(["guacamole"])
            .on_upgrade(|mut socket| async move {
                while let Some(Ok(m)) = socket.recv().await {
                    let _ = socket.send(m).await;
                }
            })
    };
    let echo = async |request: axum::extract::Request| {
        let headers = [
            ("Location", "/guacamole/elsewhere"),
            ("Set-Cookie", "JSESSIONID=1; Path=/guacamole"),
        ];
        (StatusCode::FOUND, headers, request.into_body())
    };
    let api = async |request: axum::extract::Request| match request.uri().path() {
        "/guacamole/api/tokens" => r#"{"authToken":"token"}"#,
        _ => "{}",
    };
    let router = axum::Router::new()
        .route("/guacamole/websocket-tunnel", axum::routing::get(tunnel))
        .route("/guacamole/echo", axum::routing::any(echo))
        .fallback(api)
        .layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let line = format!("{} {}", request.method(), request.uri());
                list.lock().push((line, request.headers().clone()));
                async { next.run(request).await.into_response() }
            },
        ));
    (listen(router), seen)
}

/// A server whose Guacamole runs, with the user Bob and the admin AD, and no ranges.
fn start(address: SocketAddr) -> (TestApp, String, String) {
    let t = testing::app("");
    std::fs::create_dir(t.path("install")).unwrap();
    let file = json!({"state": "running", "authHeader": "X-Secret", "dbPassword": "db-secret"});
    std::fs::write(t.path("install/guacamole.json"), file.to_string()).unwrap();
    service(&t).address.set(address.to_string()).unwrap();
    let ((_, bob), (_, admin)) = (t.user("Bob", 2, false), t.user("AD", 3, true));
    for range in Range::all(&t.db).unwrap() {
        t.db.delete(&range).unwrap();
    }
    (t, bob, admin)
}

/// Signs in like a browser and returns the cookie.
fn enter(t: &TestApp, key: &str) -> String {
    let (status, answer) = t.call("POST", "/guacamole/open", key, json!({}));
    assert_eq!(status, 200, "{answer}");
    let url = answer["url"].as_str().unwrap().strip_suffix("#/").unwrap();
    let (status, page, headers) = get(t, url, "");
    assert_eq!(status, 200);
    assert!(page.contains("GUAC_AUTH_TOKEN"));
    let policy = headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("script-src 'sha256-"));
    let cookie = headers["set-cookie"].to_str().unwrap();
    assert!(
        cookie.ends_with("; Path=/guacamole/; Max-Age=43200; HttpOnly; Secure; SameSite=Lax"),
        "{cookie}"
    );
    let (_, page, headers) = get(t, url, "");
    assert!(page.contains("/ui/#/guacamole"), "a ticket works once");
    assert!(!headers.contains_key("set-cookie"));
    cookie.split(';').next().unwrap().to_owned()
}

fn get(t: &TestApp, path: &str, cookie: &str) -> (u16, String, http::HeaderMap) {
    let request = Request::get(path).header("Cookie", cookie);
    let request = request.body(axum::body::Body::empty()).unwrap();
    let app = t.app.clone();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let answer = crate::server::handle(app, ([127, 0, 0, 1], 1).into(), request).await;
        let (parts, body) = answer.into_parts();
        let body = crate::http::read_all(body).await.unwrap();
        let text = String::from_utf8_lossy(&body).into_owned();
        (parts.status.as_u16(), text, parts.headers)
    })
}

fn wait_for(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "it takes too long"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn settings_and_state() {
    let t = testing::app("");
    std::fs::create_dir(t.path("install")).unwrap();
    let ((_, bob), (_, admin)) = (t.user("Bob", 2, false), t.user("AD", 3, true));
    let settings = |days: i64, sharing: bool| json!({"fileTransfer": true, "clipboard": true, "sharing": sharing, "recording": false, "recordingDays": days});
    let state = || t.call("GET", "/guacamole", &bob, Value::Null).1;
    assert_eq!(
        state(),
        json!({"state": "absent", "version": "1.6.0", "error": "", "lastSync": "", "connections": 0,
            "settings": settings(30, true)})
    );
    for (method, path) in [
        ("POST", "/guacamole/deploy"),
        ("DELETE", "/guacamole/deploy"),
        ("GET", "/guacamole/logs"),
        ("PUT", "/guacamole/settings"),
        ("POST", "/guacamole/sync"),
    ] {
        let (status, answer) = t.call(method, path, &bob, json!({}));
        assert_eq!(status, 403, "{path}");
        assert_eq!(answer["error"], "only admins can manage Guacamole");
    }
    let put = |body: Value| t.call("PUT", "/guacamole/settings", &admin, body);
    assert_eq!(put(json!({"recordingDays": 0})).0, 400);
    assert_eq!(put(json!({"recordingDays": 3651})).0, 400);
    assert_eq!(put(json!({"sharing": "yes"})).0, 400);
    let (status, answer) = put(json!({"recordingDays": 7, "sharing": false, "clipboard": null}));
    assert_eq!((status.as_u16(), answer), (200, settings(7, false)));
    let file = t.path("install/guacamole.json");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    for path in ["/guacamole/sync", "/guacamole/open"] {
        let (status, answer) = t.call("POST", path, &admin, json!({}));
        assert_eq!(status, 409);
        assert_eq!(answer["error"], "Guacamole is not running");
    }

    // A new server reads the file. One that was deploying has failed
    let saved = std::fs::read_to_string(&file).unwrap();
    let read = |text: &str| {
        std::fs::write(&file, text).unwrap();
        *service(&t).now.lock() = Now::default();
        state()
    };
    assert_eq!(read(&saved)["settings"], settings(7, false));
    let restarted = read(&saved.replace("absent", "deploying"));
    assert_eq!(restarted["state"], "failed");
    assert!(restarted["error"].as_str().unwrap().contains("restarted"));
    let broken = read("{")["error"].as_str().unwrap().to_owned();
    assert!(broken.starts_with("cannot read the Guacamole settings"));
}

/// Ansible is missing here, so this is about what is left behind.
#[test]
fn deployments_that_fail() {
    let t = testing::app("");
    std::fs::create_dir(t.path("install")).unwrap();
    let (_, admin) = t.user("AD", 3, true);
    let s = service(&t);
    s.begin(&t, |_| {}).ok().unwrap();
    for (method, path) in [
        ("POST", "/guacamole/deploy"),
        ("DELETE", "/guacamole/deploy"),
        ("PUT", "/guacamole/settings"),
    ] {
        assert_eq!(t.call(method, path, &admin, json!({})).0, 409, "{path}");
    }
    s.end(&t, State::Absent, String::new());

    let (status, answer) = t.call("POST", "/guacamole/deploy", &admin, Value::Null);
    assert_eq!(status, 202, "{answer}");
    wait_for(|| !s.now.lock().busy);
    let first = s.saved(&t).unwrap();
    assert!(first.auth_header.starts_with("X-Lanista-") && first.auth_header.len() == 36);
    assert_eq!(first.db_password.len(), 26);
    let (_, status) = t.call("GET", "/guacamole", &admin, Value::Null);
    assert_eq!(status["state"], "failed");
    assert_eq!(status["error"], "Ansible failed. The log says why.");
    assert!(!status.to_string().contains(&first.db_password));

    // The secrets belong to the VM that may be there, so they stay the same
    t.call("POST", "/guacamole/deploy", &admin, Value::Null);
    wait_for(|| !s.now.lock().busy);
    assert!(s.saved(&t).unwrap().db_password == first.db_password);
    let (status, _) = t.call("DELETE", "/guacamole/deploy", &admin, Value::Null);
    assert_eq!(status, 500);
    assert!(s.saved(&t).unwrap().db_password == first.db_password);
}

#[test]
fn log() {
    let (t, _, admin) = start(([127, 0, 0, 1], 1).into());
    let log = || t.call("GET", "/guacamole/logs", &admin, Value::Null).1;
    assert_eq!(log()["result"], "");
    std::fs::write(t.path("install/guacamole.log"), "PLAY\n").unwrap();
    assert_eq!(log()["result"], "PLAY\n");
}

#[test]
fn syncs_users() {
    let (address, seen) = pretend_guacamole();
    let (t, _, admin) = start(address);
    let (status, answer) = t.call("POST", "/guacamole/sync", &admin, Value::Null);
    assert_eq!((status.as_u16(), &answer["connections"]), (200, &json!(0)));
    assert!(answer["lastSync"].as_str().unwrap().ends_with('Z'));
    let requests: Vec<_> = seen.lock().iter().map(|(line, _)| line.clone()).collect();
    let data = "/guacamole/api/session/data/postgresql";
    let changes: Vec<_> = requests.iter().filter(|r| !r.starts_with("GET")).collect();
    assert_eq!(
        changes,
        [
            "POST /guacamole/api/tokens",
            &format!("POST {data}/users"),
            &format!("PATCH {data}/users/ad-3/permissions"),
            &format!("POST {data}/users"),
        ]
    );
    let seen = seen.lock();
    assert!(seen.iter().all(|(_, h)| h["x-secret"] == ADMIN));
    assert_eq!(seen.last().unwrap().1["guacamole-token"], "token");
}

#[test]
fn a_guacamole_that_is_gone() {
    let (t, bob, admin) = start(([127, 0, 0, 1], 1).into());
    let (status, _) = t.call("POST", "/guacamole/open", &bob, json!({}));
    assert_eq!(status, 502);
    let (_, state) = t.call("GET", "/guacamole", &bob, Value::Null);
    assert_eq!(state["state"], "unreachable");
    let (status, answer) = t.call(
        "PUT",
        "/guacamole/settings",
        &admin,
        json!({"sharing": false}),
    );
    assert_eq!(status, 502);
    let error = answer["error"].as_str().unwrap();
    assert!(error.starts_with("The settings are saved, but"), "{error}");
    assert!(!service(&t).saved(&t).unwrap().settings.sharing);
}

#[test]
fn who_gets_in() {
    let (address, seen) = pretend_guacamole();
    let (t, bob, _) = start(address);
    let (status, text, _) = get(&t, "/guacamole/api/x", "");
    assert_eq!(status, 401);
    assert!(text.contains("Open Guacamole from Lanista first"));
    assert!(get(&t, "/guacamole/", "").1.contains("/ui/#/guacamole"));
    assert_eq!(get(&t, "/guacamole", "").0, 404);
    let wrong = format!("lanista_guacamole={}", secret());
    assert_eq!(get(&t, "/guacamole/api/x", &wrong).0, 401);

    let cookie = format!("a=b; {}", enter(&t, &bob));
    assert!(get(&t, "/guacamole/", &cookie).1.contains("localStorage"));
    assert_eq!(get(&t, "/guacamole/?in", &cookie).1, "{}");
    let last = || seen.lock().last().unwrap().clone();
    assert_eq!(last().0, "GET /guacamole/?in");
    assert_eq!(last().1["x-secret"], "bob-2");

    // Changes to the user count at the next request
    let mut user = User::find(&t.db, "userID", "Bob").unwrap().unwrap();
    user.set("userID", "Rob");
    t.db.save(&mut user).unwrap();
    assert_eq!(get(&t, "/guacamole/api/x", &cookie).0, 200);
    assert_eq!(last().1["x-secret"], "rob-2");
    t.db.delete(&user).unwrap();
    assert_eq!(get(&t, "/guacamole/api/x", &cookie).0, 401);
    assert!(
        get(&t, "/guacamole/", &cookie)
            .1
            .contains("/ui/#/guacamole")
    );
}

#[test]
fn not_while_it_is_off() {
    let (address, _) = pretend_guacamole();
    let (t, bob, _) = start(address);
    let cookie = enter(&t, &bob);
    let s = service(&t);
    s.end(&t, State::Failed, "x".into());
    assert_eq!(get(&t, "/guacamole/api/x", &cookie).0, 503);
    s.end(&t, State::Absent, String::new());
    assert_eq!(get(&t, "/guacamole/api/x", &cookie).0, 503);
}

/// The header is what Guacamole believes, so a browser must not get its own version of it through.
#[test]
fn headers() {
    let (address, seen) = pretend_guacamole();
    let (t, bob, _) = start(address);
    let cookie = enter(&t, &bob);
    let request = Request::get("/guacamole/echo?a=%2F&b")
        .header("X-Secret", "lanista-sync")
        .header("X-Secret", "other")
        .header("Connection", "keep-alive, X-Secret, X-Forwarded-For")
        .header("Cookie", cookie)
        .header("Authorization", "Bearer token")
        .header("X-Forwarded-For", "1.2.3.4")
        .header("Host", "lanista.example")
        .header("Guacamole-Token", "mine")
        .body(axum::body::Body::empty());
    assert_eq!(t.send(request.unwrap()).0, 302);
    let (line, headers) = seen.lock().last().unwrap().clone();
    assert_eq!(line, "GET /guacamole/echo?a=%2F&b");
    let values = |name| headers.get_all(name).iter().collect::<Vec<_>>();
    assert_eq!(values("x-secret"), ["bob-2"]);
    assert_eq!(values("x-forwarded-for"), ["127.0.0.1"]);
    assert_eq!(values("x-forwarded-host"), ["lanista.example"]);
    assert_eq!(values("x-forwarded-proto"), ["https"]);
    assert_eq!(values("host"), [address.to_string().as_str()]);
    assert_eq!(values("guacamole-token"), ["mine"]);
    for name in ["cookie", "authorization", "connection"] {
        assert!(!headers.contains_key(name), "{name}");
    }
}

/// A session without a WebSocket: both sides send while the other one has not finished.
#[test]
fn streams_both_ways() {
    let (address, _) = pretend_guacamole();
    let (t, bob, _) = start(address);
    let cookie = enter(&t, &bob);
    let front = listen(crate::server::router(t.app.clone()));
    let mut stream = TcpStream::connect(front).unwrap();
    let time = Some(Duration::from_secs(10));
    stream.set_read_timeout(time).unwrap();
    let head = format!(
        "POST /guacamole/echo HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\nTransfer-Encoding: chunked\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut answer = String::new();
    for word in ["first", "other"] {
        write!(stream, "5\r\n{word}\r\n").unwrap();
        while !answer.contains(word) {
            let mut buffer = [0; 1024];
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0, "{answer}");
            answer += std::str::from_utf8(&buffer[..n]).unwrap();
        }
    }
    let answer = answer.to_lowercase();
    assert!(answer.starts_with("http/1.1 302"));
    assert!(answer.contains("location: /guacamole/elsewhere\r\n"));
    assert!(answer.contains("set-cookie: jsessionid=1; path=/guacamole\r\n"));
}

#[test]
fn tunnel() {
    let (address, seen) = pretend_guacamole();
    let (t, bob, _) = start(address);
    let cookie = enter(&t, &bob);
    let front = listen(crate::server::router(t.app.clone()));
    let connect = |cookie: &str| {
        let url = format!("ws://{front}/guacamole/websocket-tunnel?token=x");
        let mut request = url.into_client_request().unwrap();
        let headers = request.headers_mut();
        headers.insert("Sec-WebSocket-Protocol", "guacamole".parse().unwrap());
        headers.insert("Cookie", cookie.parse().unwrap());
        headers.insert("X-Secret", "lanista-sync".parse().unwrap());
        tungstenite::connect(request)
    };
    assert!(connect("a=b").is_err());
    let (mut socket, answer) = connect(&cookie).unwrap();
    assert_eq!(answer.headers()["sec-websocket-protocol"], "guacamole");
    for text in ["4.sync,1.1;", "3.nop;"] {
        socket.send(Message::text(text)).unwrap();
        assert_eq!(socket.read().unwrap(), Message::text(text));
    }
    let (line, headers) = seen.lock().last().unwrap().clone();
    assert_eq!(line, "GET /guacamole/websocket-tunnel?token=x");
    assert_eq!(headers["x-secret"], "bob-2");
    assert!(!headers.contains_key("cookie"));
    // The end of one side is the end of the other
    socket.close(None).unwrap();
    while socket.read().is_ok() {}
}

#[test]
fn network_rule() {
    let t = testing::root_app("");
    let log = t.dir.path().join("log");
    let script = |state: State, check: &str| {
        let script = format!("echo \"$@\" >> {}\n{check}", log.display());
        t.program("iptables", &script);
        let saved = Saved {
            state,
            ..Saved::default()
        };
        std::fs::create_dir_all(t.path("install")).unwrap();
        let saved = serde_json::to_vec(&saved).unwrap();
        std::fs::write(t.path("install/guacamole.json"), saved).unwrap();
        apply_snat(&t).unwrap();
        let lines = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        lines.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    let (there, not_there) = ("exit 0", "[ $4 != -C ]");
    assert_eq!(script(State::Running, there).len(), 1);
    assert_eq!(script(State::Absent, not_there).len(), 1);
    let rule = "POSTROUTING -s 192.0.2.4/32 -d 10.0.0.0/8 -p tcp -m multiport --dports 22,3389 \
                -j SNAT --to-source 192.0.2.254";
    let lines = script(State::Running, not_there);
    assert_eq!(lines[1..], [format!("-w -t nat -I {rule}")]);
    let lines = script(State::Absent, there);
    assert_eq!(lines[1..], [format!("-w -t nat -D {rule}")]);
}
