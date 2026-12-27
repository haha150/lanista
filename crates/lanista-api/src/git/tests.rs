use super::*;
use crate::app::testing::{self, TestApp};
use crate::models::{Group, Table};
use axum::body::Body;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::{HeaderMap, Request};
use http_body_util::BodyExt;
use std::io::Read;

#[test]
fn addresses_of_the_server() {
    let mut saved = Saved::default();
    let ask = |home: &str, url: &str, saved: &Saved| {
        let body = Deploy {
            home: home.into(),
            url: url.into(),
            update: false,
        };
        addresses(&body, saved, 8082)
    };
    let expected = ("https://lab:8082/".into(), "https://lab:8080".into());
    assert_eq!(ask("https://lab:8080/", "", &saved).unwrap(), expected);
    let own = ask("https://lab", "https://git.example.com", &saved).unwrap();
    assert_eq!(own.0, "https://git.example.com/");
    for bad in [
        "",
        "lab",
        "http://lab",
        "https://a@lab",
        "https://lab/x",
        "https://lab/?a",
    ] {
        assert!(ask(bad, "", &saved).is_err(), "{bad}");
    }
    (saved.url, saved.home) = own;
    assert_eq!(ask("", "", &saved).unwrap().0, "https://git.example.com/");
}

#[test]
fn only_own_pages() {
    for fine in ["/", "/a/b?c=//d"] {
        assert_eq!(proxy::own_path(fine), fine);
    }
    for bad in ["", "a", "//evil.example", "/\\evil.example", "/a\nb"] {
        assert_eq!(proxy::own_path(bad), "/");
    }
}

#[test]
fn who_may_do_what() {
    let t = testing::app("");
    let (_, user) = t.user("BOB", 2, false);
    let (_, admin) = t.user("ADA", 3, true);
    assert_eq!(
        t.call("GET", "/git", &user, Value::Null).1["state"],
        "absent"
    );
    for (method, path) in [
        ("POST", "/git/deploy"),
        ("DELETE", "/git/deploy"),
        ("GET", "/git/logs"),
        ("POST", "/git/sync"),
    ] {
        assert_eq!(t.call(method, path, &user, json!({})).0, 403, "{path}");
    }
    let update = json!({"update": true});
    assert_eq!(t.call("POST", "/git/deploy", &user, update).0, 403);
    assert_eq!(t.call("POST", "/git/deploy", &admin, json!({})).0, 400);
    assert_eq!(t.call("POST", "/git/open", &user, json!({})).0, 409);
}

/// A request to the port of the Git server.
fn visit(
    t: &TestApp,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, HeaderMap, String) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).unwrap();
    let app = t.app.clone();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let answer = proxy::answer(app, ([127, 0, 0, 1], 1).into(), request).await;
        let (parts, body) = answer.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&body).into_owned();
        (parts.status.as_u16(), parts.headers, text)
    })
}

fn basic(name: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{name}:{password}")))
}

/// What a browser keeps, for the next request.
fn keep(jar: &mut Vec<(String, String)>, headers: &HeaderMap) {
    for cookie in headers.get_all("set-cookie") {
        let pair = cookie.to_str().unwrap().split(';').next().unwrap();
        let (name, value) = pair.split_once('=').unwrap();
        jar.retain(|(n, _)| n != name);
        jar.push((name.into(), value.into()));
    }
}

fn cookies(jar: &[(String, String)]) -> String {
    let all: Vec<_> = jar.iter().map(|(n, v)| format!("{n}={v}")).collect();
    all.join("; ")
}

/// `test/git/run.sh` starts a GitLab with the settings of the playbook.
#[test]
fn with_a_real_gitlab() {
    let Ok(address) = std::env::var("GIT_TEST_ADDRESS") else {
        return;
    };
    let t = testing::app("");
    let (bob, bob_key) = t.user("BOB", 2, false);
    let (ada, ada_key) = t.user("ADA", 3, true);
    // GitLab keeps the name "admin" for itself
    let (odd, odd_key) = t.user("ADMIN", 4, false);
    let mut group = Group::create();
    group.set("name", "Red Team");
    group.add_to("members", bob.id());
    t.db.save(&mut group).unwrap();
    std::fs::create_dir_all(t.path("install")).unwrap();
    let service = service(&t.app);
    service.address.set(address.clone()).unwrap();
    service
        .change(&t.app, |saved| {
            saved.state = State::Running;
            saved.url = "https://lab.invalid:8082/".into();
            saved.home = "https://lab.invalid:8080".into();
            saved.jwt_secret = std::env::var("GIT_TEST_JWT_SECRET").unwrap();
            saved.token = std::env::var("GIT_TEST_TOKEN").unwrap();
        })
        .unwrap();
    service.sync(&t.app).unwrap();
    let saved = service.saved(&t.app).unwrap();
    service.sync(&t.app).unwrap();
    let same = service.saved(&t.app).unwrap();
    assert!(same.accounts == saved.accounts && same.groups == saved.groups);
    assert_eq!(saved.accounts[bob.id()].name, "bob");
    assert_eq!(saved.accounts[odd.id()].name, "admin-2");
    assert_eq!(saved.groups[group.id()].name, "red-team");

    let agent = sync::agent();
    let api = |method: &str, path: &str, token: &str, body: Value| -> (u16, Value) {
        let request = Request::builder()
            .method(method)
            .uri(format!("http://{address}/api/v4/{path}"))
            .header("PRIVATE-TOKEN", token)
            .header("Content-Type", "application/json");
        let mut answer = agent.run(request.body(body.to_string()).unwrap()).unwrap();
        let data = answer.body_mut().read_to_vec().unwrap();
        let data = serde_json::from_slice(&data).unwrap_or_default();
        (answer.status().as_u16(), data)
    };
    let root = saved.token.as_str();

    // A browser
    let page = ("accept", "text/html");
    let (status, headers, _) = visit(&t, "GET", "/red-team", &[page]);
    assert_eq!(status, 303);
    assert_eq!(
        headers["location"],
        "https://lab.invalid:8080/ui/#/git?to=%2Fred%2Dteam"
    );
    let enter = |key: &str, jar: &mut Vec<(String, String)>| {
        let open = t.call("POST", "/git/open", key, json!({"path": "/red-team"}));
        let url = open.1["url"].as_str().unwrap().to_owned();
        let path = url.strip_prefix("https://lab.invalid:8082").unwrap();
        let before = cookies(jar);
        let (status, headers, text) = visit(&t, "GET", path, &[page, ("cookie", &before)]);
        assert_eq!(status, 303, "{text}");
        assert_eq!(headers["location"], "/red-team");
        for cookie in headers.get_all("set-cookie") {
            let cookie = cookie.to_str().unwrap();
            assert!(cookie.to_lowercase().contains("secure"), "{cookie}");
        }
        keep(jar, &headers);
        path.to_owned()
    };
    let mut jar = Vec::new();
    let used = enter(&bob_key, &mut jar);
    assert!(jar.iter().any(|(n, _)| n == "_gitlab_session"), "{jar:?}");
    let as_bob = cookies(&jar);
    let (status, _, text) = visit(&t, "GET", "/red-team", &[page, ("cookie", &as_bob)]);
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Red Team"));
    let again = visit(&t, "GET", &used, &[page]).1;
    assert!(
        again["location"].to_str().unwrap().contains("/ui/#/git"),
        "a ticket works once"
    );
    let me = |jar: &str| {
        let answer = visit(&t, "GET", "/api/v4/user", &[("cookie", jar)]);
        let data: Value = serde_json::from_str(&answer.2).unwrap_or_default();
        data["username"].as_str().unwrap_or("").to_owned()
    };
    assert_eq!(me(&as_bob), "bob");
    assert_eq!(visit(&t, "GET", "/admin", &[("cookie", &as_bob)]).0, 404);
    // GitLab's session is worth nothing without ours
    let only = |name: &str| {
        let own: Vec<_> = jar.iter().filter(|(n, _)| n == name).cloned().collect();
        cookies(&own)
    };
    assert_eq!(me(&only("_gitlab_session")), "");
    let ours = only("lanista_git");
    let (status, headers, _) = visit(&t, "GET", "/red-team", &[page, ("cookie", &ours)]);
    assert_eq!(status, 303, "GitLab's session is over");
    let to = headers["location"].to_str().unwrap();
    assert!(to.ends_with("/ui/#/git?to=%2Fred%2Dteam"), "{to}");
    // Somebody else in the same browser gets an own session, and the accounts stay apart
    enter(&ada_key, &mut jar);
    assert_eq!(me(&cookies(&jar)), "ada");
    assert_eq!(
        visit(&t, "GET", "/admin", &[page, ("cookie", &cookies(&jar))]).0,
        200
    );
    enter(&bob_key, &mut jar);
    assert_eq!(me(&cookies(&jar)), "bob");
    // Only Lanista can sign somebody in
    let claims = json!({"sub": ada.id(), "name": "x", "email": "ada@lanista.invalid",
        "iat": Utc::now().timestamp()});
    let forged = lanista_core::crypto::sign_token(
        claims.as_object().unwrap().clone(),
        "another secret, which is long enough for this",
        60,
    );
    let path = format!("/users/auth/jwt/callback?jwt={forged}");
    let (_, headers, _) = visit(&t, "GET", &path, &[("cookie", &ours)]);
    let mut other = vec![(
        "lanista_git".to_owned(),
        ours["lanista_git=".len()..].into(),
    )];
    keep(&mut other, &headers);
    assert_eq!(me(&cookies(&other)), "");

    // Git, with the API key
    let team = saved.groups[group.id()].id;
    let project = json!({"name": "tools", "namespace_id": team, "initialize_with_readme": true});
    let bobs = saved.accounts[bob.id()].token.as_str();
    let (status, project) = api("POST", "projects", bobs, project);
    assert_eq!(status, 201, "a member can make projects: {project}");
    assert_eq!(project["visibility"], "private");
    let refs = "/red-team/tools.git/info/refs?service=git-receive-pack";
    let git = |authorization: &str| visit(&t, "GET", refs, &[("authorization", authorization)]).0;
    let anonymous = visit(&t, "GET", refs, &[]);
    assert_eq!(anonymous.0, 401);
    assert!(anonymous.1.contains_key("www-authenticate"));
    assert_eq!(git(&basic("bob", &bob_key)), 200, "a member can push");
    assert_eq!(git(&basic("x", &ada_key)), 200, "an admin too");
    assert_ne!(git(&basic("x", &odd_key)), 200, "nobody else");
    assert_eq!(git(&basic("bob", "BOB.wrong")), 401);
    assert_eq!(git(&basic("bob", "wrong")), 401);

    // A member can push to the main branch, but not replace its history. Through the real port's code, without TLS.
    let read = |owner: &str| {
        let mut git = std::process::Command::new("git");
        let settings = settings_for(&t.app, owner, "https://lab.invalid:8082/red-team/tools.git");
        assert_eq!(settings.len(), 4);
        git.env("GIT_CONFIG_COUNT", "4")
            .env("GIT_TERMINAL_PROMPT", "0");
        for (i, (key, value)) in settings.iter().enumerate() {
            git.env(format!("GIT_CONFIG_KEY_{i}"), key);
            git.env(format!("GIT_CONFIG_VALUE_{i}"), value);
        }
        git
    };
    let url = "https://lab.invalid:8082/red-team/tools.git";
    let folder = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| {
        let mut git = read(bob.id());
        git.current_dir(folder.path());
        git.args([
            "-c",
            "user.name=Bob",
            "-c",
            "user.email=bob@lanista.invalid",
        ]);
        git.args(arguments).output().unwrap().status.success()
    };
    assert!(run(&["clone", "-q", url, "."]));
    assert!(run(&["commit", "-q", "--allow-empty", "-m", "one"]));
    assert!(run(&["push", "-q", "origin", "HEAD:main"]));
    assert!(run(&[
        "commit",
        "-q",
        "--amend",
        "--allow-empty",
        "-m",
        "two"
    ]));
    assert!(!run(&["push", "-q", "--force", "origin", "HEAD:main"]));
    // As a source: somebody without access gets nothing
    assert!(
        !read(odd.id())
            .args(["ls-remote", url])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(settings_for(&t.app, bob.id(), "https://example.com/a.git").is_empty());

    // A token that Bob makes works too, also as the one of a project
    let own = json!({"name": "own", "scopes": ["read_repository", "write_repository"]});
    let bob_id = saved.accounts[bob.id()].id;
    let path = format!("users/{bob_id}/personal_access_tokens");
    let (status, made) = api("POST", &path, root, own);
    assert_eq!(status, 201, "{made}");
    let own = basic("bob", made["token"].as_str().unwrap());
    assert_eq!(git(&own), 200);
    let mine = api("POST", "projects", bobs, json!({"name": "mine"})).1;
    let path = format!("projects/{}/access_tokens", mine["id"]);
    let end = (Utc::now() + chrono::Duration::days(9)).date_naive();
    let body = json!({"name": "bot", "scopes": ["read_repository"], "access_level": 30,
        "expires_at": end.to_string()});
    let (status, bot) = api("POST", &path, bobs, body);
    assert_eq!(status, 201, "{bot}");
    let bot = basic("x", bot["token"].as_str().unwrap());
    let mine = "/bob/mine.git/info/refs?service=git-upload-pack";
    let bot_reads = || visit(&t, "GET", mine, &[("authorization", &bot)]).0;
    assert_eq!(bot_reads(), 200);

    // Lanista's own token comes back when Bob deletes it
    let path = format!(
        "personal_access_tokens/{}",
        saved.accounts[bob.id()].token_id
    );
    assert_eq!(api("DELETE", &path, root, Value::Null).0, 204);
    assert_eq!(git(&basic("bob", &bob_key)), 401);
    service.sync(&t.app).unwrap();
    assert_eq!(git(&basic("bob", &bob_key)), 200);
    assert_eq!(bot_reads(), 200, "a sync leaves the bots of current users");

    // Who leaves the group, and who is gone
    group.set("members", Vec::<String>::new());
    t.db.save(&mut group).unwrap();
    service.sync(&t.app).unwrap();
    assert_ne!(git(&own), 200, "no longer in the group");
    assert_ne!(git(&basic("bob", &bob_key)), 200);
    group.add_to("managers", bob.id());
    t.db.save(&mut group).unwrap();
    service.sync(&t.app).unwrap();
    assert_eq!(git(&own), 200);
    let member = api(
        "GET",
        &format!("groups/{team}/members/{bob_id}"),
        root,
        Value::Null,
    );
    assert_eq!(member.1["access_level"], 40);
    let as_bob = cookies(&jar);
    assert_eq!(me(&as_bob), "bob");
    t.db.delete(&bob).unwrap();
    assert_eq!(git(&basic("bob", &bob_key)), 401);
    assert_eq!(
        visit(&t, "GET", "/red-team", &[page, ("cookie", &as_bob)]).0,
        303
    );
    service.sync(&t.app).unwrap();
    assert_ne!(git(&own), 200);
    assert_ne!(bot_reads(), 200);

    // Somebody new with the old name does not get the old account
    let mut fresh = User::create();
    for field in [
        "userID",
        "name",
        "email",
        "tokenKey",
        "password",
        "hashedAPIKey",
    ] {
        fresh.set(field, bob.get(field).clone());
    }
    fresh.set("userNumber", 2);
    t.db.save(&mut fresh).unwrap();
    service.sync(&t.app).unwrap();
    let saved = service.saved(&t.app).unwrap();
    assert_eq!(saved.accounts[fresh.id()].name, "bob-2");
    // The same for a group
    t.db.delete(&group).unwrap();
    let mut group = Group::create();
    group.set("name", "Red Team");
    t.db.save(&mut group).unwrap();
    service.sync(&t.app).unwrap();
    let saved = service.saved(&t.app).unwrap();
    assert_eq!(saved.groups[group.id()].name, "red-team-2");
    assert_eq!(service.now.lock().sync_error, "");
}

/// The version of this Lanista with another patch.
fn patch(change: i32) -> String {
    let [major, minor, patch] = numbers(&OWN.version).unwrap();
    format!(
        "{major}.{minor}.{}",
        patch.checked_add_signed(change).unwrap()
    )
}

fn digest(letter: &str) -> String {
    format!("sha256:{}", letter.repeat(64))
}

/// A pretend Docker Hub. `answer` gets `GET /path` and returns the status, headers with their line ends, and the body.
fn hub(
    answer: impl Fn(&str) -> (u16, String, String) + Send + 'static,
) -> (Registry, Arc<Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let head: Vec<String> = stream
                .by_ref()
                .lines()
                .map(Result::unwrap)
                .take_while(|l| !l.is_empty())
                .collect();
            let Some(request) = head.first().and_then(|l| l.strip_suffix(" HTTP/1.1")) else {
                continue;
            };
            let has = |line: &str| head.iter().any(|l| l.eq_ignore_ascii_case(line));
            assert!(has("user-agent: lanista"), "{head:?}");
            let (status, headers, body) = if request.starts_with("GET /token?") {
                (200, String::new(), r#"{"token": "abc"}"#.into())
            } else {
                assert!(has("authorization: Bearer abc"), "{head:?}");
                answer(request)
            };
            log.lock().push(request.to_owned());
            let text = format!(
                "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.get_mut().write_all(text.as_bytes());
        }
    });
    let registry = Registry {
        tokens: address.clone(),
        images: address,
    };
    (registry, asked)
}

fn tags(more: bool, tags: &[&str]) -> (u16, String, String) {
    let link = if more {
        "Link: </x>; rel=\"next\"\r\n"
    } else {
        ""
    };
    (200, link.into(), json!({"tags": tags}).to_string())
}

/// A Docker Hub whose newest patch is this one.
fn hub_with(version: String) -> (Registry, Arc<Mutex<Vec<String>>>) {
    hub(move |request| {
        if request.starts_with("HEAD ") {
            assert!(request.ends_with(&format!("/{version}-ce.0")), "{request}");
            let header = format!("Docker-Content-Digest: {}\r\n", digest("b"));
            return (200, header, String::new());
        }
        tags(false, &[&format!("{version}-ce.0")])
    })
}

#[test]
fn versions() {
    assert_eq!(numbers("19.6.10"), Some([19, 6, 10]));
    for bad in [
        "", "19.6", "19.6.4.1", "19.6.x", "19.6.+4", "19.6.04", "19.6.4 ", "19.6.4\n",
    ] {
        assert_eq!(numbers(bad), None, "{bad:?}");
    }
    // images.yml, and that it can be deployed
    assert!(numbers(FIRST) <= numbers(&OWN.version), "{:?}", *OWN);
    assert_eq!(choose(&Saved::default(), None).unwrap(), *OWN);
}

#[test]
fn what_a_deployment_installs() {
    let image = |version: &str| Image {
        version: version.into(),
        digest: digest("a"),
    };
    let there = |version: &str| Saved {
        installed: image(version),
        ..Saved::default()
    };
    let newer = image(&patch(1));
    // A new Lanista brings an older patch than the one that is there
    assert_eq!(choose(&there(&patch(1)), None).unwrap(), newer);
    let found = Some(image(&patch(2)));
    assert_eq!(choose(&there(&patch(1)), found).unwrap(), image(&patch(2)));
    assert_eq!(choose(&there(&patch(0)), None).unwrap(), *OWN, "ours");
    // Docker Hub knows less than we do
    let found = Some(image(&patch(-1)));
    assert_eq!(choose(&there(&patch(1)), found.clone()).unwrap(), newer);
    assert_eq!(choose(&Saved::default(), found).unwrap(), *OWN);
    // An update that did not end well may have changed the database
    let mut saved = there(&patch(0));
    saved.starting = Some(newer.clone());
    assert_eq!(choose(&saved, None).unwrap(), newer);

    let error = |saved: &Saved, found| choose(saved, found).unwrap_err().to_string();
    for bad in [
        "",
        "sha256:abc",
        &digest("g"),
        &digest("A"),
        &(digest("a") + "\n"),
    ] {
        let mut image = newer.clone();
        image.digest = bad.into();
        let text = error(&Saved::default(), Some(image));
        assert!(text.contains("digest"), "{bad}: {text}");
    }
    let [major, minor, _] = numbers(&OWN.version).unwrap();
    let text = error(&there(&format!("{major}.{}.0", minor + 1)), None);
    assert!(text.contains("Update Lanista first"), "{text}");
    let text = error(&there(&format!("{}.0.0", major - 1)), None);
    assert!(text.contains("must come first"), "{text}");
}

#[test]
fn stops_of_the_upgrade_path() {
    let stop = |from, to| versions::stop_between(numbers(from).unwrap(), numbers(to).unwrap());
    for (from, to) in [
        ("19.6.4", "19.6.9"),
        ("19.6.4", "19.8.0"),
        ("19.8.1", "19.11.0"),
        ("19.11.5", "20.0.0"),
        ("19.11.5", "20.2.0"),
        ("19.8.1", "19.6.4"),
    ] {
        assert_eq!(stop(from, to), None, "{from} {to}");
    }
    for (from, to, first) in [
        ("19.6.4", "19.9.0", "19.8"),
        ("19.6.4", "20.3.0", "19.8"),
        ("19.10.0", "20.0.0", "19.11"),
        ("19.11.0", "20.3.0", "20.2"),
    ] {
        assert_eq!(stop(from, to).as_deref(), Some(first), "{from} {to}");
    }
}

#[test]
fn newest_patch_at_docker_hub() {
    let [major, minor, _] = numbers(&OWN.version).unwrap();
    let ours = move |end: &str| format!("{major}.{minor}.{end}");
    // As text, 10 comes before 2
    let first = [ours("0-ce.0"), ours("10-ce.0"), ours("2-ce.0")];
    let second = [
        ours("90-rc1.ce.0"),
        ours("91-ce.1"),
        ours("+92-ce.0"),
        "9.9.99-ce.0".into(),
    ];
    let (registry, asked) = hub(move |request| {
        let last = request.rsplit_once("last=").unwrap().1;
        if last == utf8_percent_encode(&ours(""), NON_ALPHANUMERIC).to_string() {
            return tags(true, &first.each_ref().map(|t| &**t));
        }
        assert_eq!(
            last,
            utf8_percent_encode(&first[2], NON_ALPHANUMERIC).to_string()
        );
        tags(true, &second.each_ref().map(|t| &**t))
    });
    assert_eq!(registry.newest().unwrap(), ours("10"));
    assert_eq!(asked.lock().len(), 3, "stops after our versions");

    let same = ours("1-ce.0");
    for (answer, want) in [
        (tags(false, &["9.9.9-ce.0"]), "has no GitLab"),
        (tags(false, &[]), "has no GitLab"),
        (tags(true, &[&same]), "same tags again"),
        ((429, String::new(), String::new()), "429"),
        ((200, String::new(), "<html>".into()), "expected value"),
        ((200, String::new(), "{}".into()), "tags"),
    ] {
        let (registry, _) = hub(move |_| answer.clone());
        let error = format!("{:#}", registry.newest().unwrap_err());
        assert!(error.contains(want), "{want}: {error}");
    }
    // Without a usable digest there is no update
    for header in ["", "Docker-Content-Digest: sha256:abc\r\n"] {
        let own = format!("{}-ce.0", OWN.version);
        let (registry, _) = hub(move |request| match request.starts_with("HEAD ") {
            true => (200, header.into(), String::new()),
            false => tags(false, &[&own]),
        });
        let error = registry.find().unwrap_err().to_string();
        assert!(error.contains("no valid digest"), "{error}");
    }
}

/// Needs the internet: `cargo test -p lanista-api -- --ignored`.
#[test]
#[ignore = "needs the internet"]
fn the_real_docker_hub() {
    let registry = Registry::default();
    let image = registry.find().unwrap();
    println!("{image:?}");
    assert!(numbers(&image.version) >= numbers(&OWN.version));
    if image.version == OWN.version {
        assert_eq!(image, *OWN, "somebody changed the tag");
    }
}

/// An app with a running Git server of this version, and the key of an admin.
fn with_server(config: &str, version: &str, registry: Registry) -> (TestApp, String) {
    let t = testing::app(config);
    let (_, admin) = t.user("ADA", 3, true);
    std::fs::create_dir_all(t.path("install")).unwrap();
    let service = service(&t.app);
    assert!(service.registry.set(registry).is_ok());
    service.address.set("127.0.0.1:1".into()).unwrap();
    let change = |saved: &mut Saved| {
        saved.state = State::Running;
        saved.url = "https://lab.invalid:8082/".into();
        saved.home = "https://lab.invalid:8080".into();
        saved.installed = Image {
            version: version.into(),
            digest: digest("a"),
        };
    };
    service.change(&t.app, change).unwrap();
    (t, admin)
}

/// A new start of Lanista: everything is read from the file.
fn restart(t: &TestApp) -> Saved {
    let mut now = Now::default();
    now.load(&t.app).unwrap();
    now.saved
}

#[test]
fn looks_once_a_day() {
    let (registry, asked) = hub_with(patch(1));
    let (t, admin) = with_server("", &patch(0), registry);
    let (_, user) = t.user("BOB", 2, false);
    let (service, now) = (service(&t.app), Utc::now());
    let look = |hours: i64| {
        let at = now + chrono::Duration::hours(hours);
        service.look_for_update(&t.app, at).unwrap();
        asked.lock().iter().filter(|r| r.contains("/tags/")).count()
    };
    assert_eq!((look(0), look(23), look(25)), (1, 1, 2));
    assert!(!asked.lock().iter().any(|r| r.starts_with("HEAD")));
    let get = |key: &str| t.call("GET", "/git", key, Value::Null).1;
    assert_eq!(get(&admin)["version"], patch(0));
    assert_eq!(get(&admin)["newVersion"], patch(1));
    assert_eq!(get(&user).get("newVersion"), None);
    assert_eq!(restart(&t).newest, patch(1), "a restart does not ask again");
    let alerts = t.call("GET", "/alerts", &admin, Value::Null).1;
    let ours = |a: &&Value| a["id"] == format!("gitlab:{}", patch(1));
    let alert = alerts["alerts"].as_array().unwrap().iter().find(ours);
    assert!(alert.is_some_and(|a| a["problem"] == false), "{alerts}");
    // The file of an older Lanista, or of one that had another minor version
    service
        .change(&t.app, |saved| saved.newest = "1.2.3".into())
        .unwrap();
    assert_eq!(get(&admin).get("newVersion"), None);
    assert_eq!(look(26), 3);
    service
        .change(&t.app, |saved| saved.state = State::Absent)
        .unwrap();
    assert_eq!(look(99), 3, "no Git server");

    let (registry, asked) = hub_with(patch(1));
    let (t, admin) = with_server("check_for_updates: false", &patch(0), registry);
    let service = super::service(&t.app);
    service.look_for_update(&t.app, now).unwrap();
    assert!(asked.lock().is_empty());
    service.found(&t.app, patch(1), now).unwrap(); // from before it was turned off
    let status = t.call("GET", "/git", &admin, Value::Null).1;
    assert_eq!(status.get("newVersion"), None);

    let (registry, _) = hub(|_| (503, String::new(), String::new()));
    let (t, _) = with_server("", &patch(0), registry);
    let service = super::service(&t.app);
    service.look_for_update(&t.app, now).unwrap();
    assert!(restart(&t).looked == 0, "tries again in an hour");
}

/// Ansible as the playbook would run: `end` is the shell script after it has read the variables.
fn ansible(t: &TestApp, end: &str) {
    let vars = t.path("vars.json");
    let script = format!(
        r#"for a in "$@"; do f=${{a#@}}; [ "$f" != "$a" ] && grep -q git_started_file "$f" && cp "$f" {vars}; done
started=$(sed 's/.*"git_started_file":"\([^"]*\)".*/\1/' {vars})
{end}"#,
        vars = vars.display()
    );
    t.program("ansible-playbook", &script);
}

/// Deploys, and returns the version and digest that the playbook got, and what is saved after it.
fn deploy(t: &TestApp, admin: &str, body: Value) -> (Value, Value, Saved) {
    let (status, answer) = t.call("POST", "/git/deploy", admin, body);
    assert_eq!(status, 202, "{answer}");
    let service = service(&t.app);
    for _ in 0..400 {
        if !service.now.lock().busy {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!service.now.lock().busy);
    let vars = std::fs::read(t.path("vars.json")).unwrap();
    let vars: Value = serde_json::from_slice(&vars).unwrap();
    let (version, digest) = (&vars["git_version"], &vars["git_digest"]);
    (version.clone(), digest.clone(), restart(t))
}

const WORKS: &str = r#"echo x >"$started""#;
const FAILS: &str = r#"echo x >"$started"; exit 2"#;

#[test]
fn updates() {
    let (registry, _) = hub_with(patch(1));
    let (t, admin) = with_server("", &patch(0), registry);
    ansible(&t, WORKS);
    let (version, got, saved) = deploy(&t, &admin, json!({"update": true}));
    assert_eq!((version, got), (json!(patch(1)), json!(digest("b"))));
    assert!(saved.state == State::Running && saved.starting.is_none());
    assert_eq!(saved.installed.version, patch(1));
    assert_eq!(saved.installed.digest, digest("b"));
    // Nothing is newer now
    let (status, answer) = t.call("POST", "/git/deploy", &admin, json!({"update": true}));
    assert_eq!(status, 200, "{answer}");
    assert!(answer.to_string().contains("no newer patch"), "{answer}");
    // A normal deployment keeps it
    let (version, got, _) = deploy(&t, &admin, json!({}));
    assert_eq!((version, got), (json!(patch(1)), json!(digest("b"))));

    // An older Git server gets ours, with the digest from images.yml
    let (registry, _) = hub(|_| unreachable!("a deployment does not ask"));
    let (t, admin) = with_server("", &patch(-1), registry);
    ansible(&t, WORKS);
    let (version, got, _) = deploy(&t, &admin, json!({}));
    assert_eq!((version, got), (json!(OWN.version), json!(OWN.digest)));
}

#[test]
fn updates_that_fail() {
    let (registry, _) = hub_with(patch(1));
    let (t, admin) = with_server("", &patch(0), registry);
    let update = || deploy(&t, &admin, json!({"update": true})).2;
    // The download does not work: the old version still has the data
    ansible(&t, "exit 2");
    let saved = update();
    assert!(saved.state == State::Failed && saved.starting.is_none());
    assert_eq!(saved.installed.version, patch(0));
    assert!(
        saved.error.contains("was not started yet"),
        "{}",
        saved.error
    );
    // GitLab does not come up: from now on, only the new version can work
    ansible(&t, FAILS);
    let saved = update();
    assert!(saved.state == State::Failed && !saved.error.contains("not started"));
    assert_eq!(saved.installed.version, patch(0));
    assert_eq!(saved.starting.unwrap().version, patch(1));
    let status = t.call("GET", "/git", &admin, Value::Null).1;
    assert_eq!(status["version"], patch(1));
    assert_eq!(status.get("newVersion"), None);
    // Also when the next try does not come that far
    ansible(&t, "exit 2");
    let (version, _, saved) = deploy(&t, &admin, json!({}));
    assert_eq!(version, patch(1));
    assert_eq!(saved.starting.unwrap().version, patch(1));
    ansible(&t, WORKS);
    let (version, got, saved) = deploy(&t, &admin, json!({}));
    assert_eq!((version, got), (json!(patch(1)), json!(digest("b"))));
    assert!(saved.state == State::Running && saved.starting.is_none());
    assert_eq!(saved.installed.version, patch(1));
}

#[test]
fn update_that_cannot_start() {
    let (registry, _) = hub(|_| (429, String::new(), String::new()));
    let (t, admin) = with_server("", &patch(0), registry);
    let update = json!({"update": true});
    let (status, answer) = t.call("POST", "/git/deploy", &admin, update.clone());
    assert_eq!(status, 502, "{answer}");
    assert!(answer.to_string().contains("Nothing was changed"));
    let service = service(&t.app);
    assert!(restart(&t).state == State::Running && !service.now.lock().busy);
    // Too old
    service
        .change(&t.app, |saved| saved.installed.version = "18.0.0".into())
        .unwrap();
    let (status, answer) = t.call("POST", "/git/deploy", &admin, json!({}));
    assert_eq!(status, 409, "{answer}");
    assert!(answer.to_string().contains("GitLab 18.2 must come first"));
    assert!(restart(&t).state == State::Running);
    service
        .change(&t.app, |saved| *saved = Saved::default())
        .unwrap();
    assert_eq!(t.call("POST", "/git/deploy", &admin, update).0, 409);
}

#[test]
fn after_a_restart() {
    let t = testing::app("");
    std::fs::create_dir_all(t.path("install")).unwrap();
    let load = |text: Value| {
        std::fs::write(t.path(FILE), text.to_string()).unwrap();
        restart(&t)
    };
    // From Lanista v1.7
    let saved = load(json!({"state": "running", "url": "https://lab:8082/"}));
    assert_eq!(saved.installed.version, FIRST);
    // It ended in the middle of an update
    let saved = load(
        json!({"state": "deploying", "installed": {"version": patch(0)},
        "starting": {"version": patch(1), "digest": digest("b")}}),
    );
    assert!(saved.state == State::Failed);
    let image = choose(&saved, None).unwrap();
    assert_eq!((image.version, image.digest), (patch(1), digest("b")));
}
