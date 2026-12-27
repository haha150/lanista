use super::*;
use crate::app::testing::{self, TestApp};
use crate::models::{Group, Table};
use axum::body::Body;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::{HeaderMap, Request};
use http_body_util::BodyExt;

#[test]
fn addresses_of_the_server() {
    let mut saved = Saved::default();
    let ask = |home: &str, url: &str, saved: &Saved| {
        let body = Deploy {
            home: home.into(),
            url: url.into(),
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
