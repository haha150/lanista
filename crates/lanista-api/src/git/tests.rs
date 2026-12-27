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

/// `test/git/run.sh` starts a Forgejo with the settings of the playbook.
#[test]
fn with_a_real_forgejo() {
    let Ok(address) = std::env::var("GIT_TEST_ADDRESS") else {
        return;
    };
    let t = testing::app("");
    let (bob, bob_key) = t.user("BOB", 2, false);
    let (_, ada_key) = t.user("ADA", 3, true);
    // Forgejo keeps the name "admin" for itself
    let (odd, _) = t.user("ADMIN", 4, false);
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
            saved.auth_header = std::env::var("GIT_TEST_HEADER").unwrap();
            saved.token = std::env::var("GIT_TEST_TOKEN").unwrap();
        })
        .unwrap();
    service.sync(&t.app).unwrap();
    service.sync(&t.app).unwrap(); // changes nothing
    let saved = service.saved(&t.app).unwrap();
    assert_eq!(saved.accounts[bob.id()], "bob");
    assert_eq!(saved.accounts[odd.id()], "admin-2");
    assert_eq!(saved.organizations[group.id()], "red-team");

    // A browser
    let page = ("accept", "text/html");
    let (status, headers, _) = visit(&t, "GET", "/red-team", &[page]);
    assert_eq!(status, 303);
    assert_eq!(
        headers["location"],
        "https://lab.invalid:8080/ui/#/git?to=%2Fred%2Dteam"
    );
    let open = t.call("POST", "/git/open", &bob_key, json!({"path": "/red-team"}));
    let url = open.1["url"].as_str().unwrap().to_owned();
    let path = url.strip_prefix("https://lab.invalid:8082").unwrap();
    let (status, headers, _) = visit(&t, "GET", path, &[page]);
    assert_eq!(
        (status, &headers["location"]),
        (303, &"/red-team".parse().unwrap())
    );
    let cookie = headers["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly; Secure; SameSite=Lax"));
    let cookie = ("cookie", cookie.split(';').next().unwrap());
    let (status, _, text) = visit(&t, "GET", "/red-team", &[page, cookie]);
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Red Team"));
    let again = visit(&t, "GET", path, &[page]).1;
    assert!(
        again["location"].to_str().unwrap().contains("/ui/#/git"),
        "a ticket works once"
    );
    // Nobody can say who they are
    let header = (saved.auth_header.as_str(), "ada");
    let (status, headers, _) = visit(&t, "GET", "/user/settings", &[header]);
    assert_eq!(status, 303, "{headers:?}");
    let (_, _, text) = visit(&t, "GET", "/user/settings", &[header, cookie]);
    assert!(text.contains("value=\"bob\"") && !text.contains("value=\"ada\""));
    assert_eq!(visit(&t, "GET", "/admin", &[cookie]).0, 403);

    // Git, with the API key
    let api = |method: &str, path: &str, user: &str, body: Value| {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build();
        let request = Request::builder()
            .method(method)
            .uri(format!("http://{address}/api/v1/{path}"))
            .header("Authorization", format!("token {}", saved.token))
            .header("Content-Type", "application/json")
            .header("Sudo", user)
            .body(body.to_string())
            .unwrap();
        ureq::Agent::from(agent)
            .run(request)
            .unwrap()
            .status()
            .as_u16()
    };
    let repository = json!({"name": "tools", "private": true, "auto_init": true});
    assert_eq!(api("POST", "orgs/red-team/repos", "ada", repository), 201);
    let refs = "/red-team/tools.git/info/refs?service=git-receive-pack";
    let git = |authorization: &str| visit(&t, "GET", refs, &[("authorization", authorization)]).0;
    let anonymous = visit(&t, "GET", refs, &[]);
    assert_eq!(anonymous.0, 401);
    assert!(anonymous.1.contains_key("www-authenticate"));
    assert_eq!(git(&basic("bob", &bob_key)), 200, "a member can push");
    assert_eq!(git(&basic("x", &ada_key)), 200, "an admin too");
    assert_eq!(git(&basic("bob", "BOB.wrong")), 401);
    assert_eq!(git(&basic("bob", "wrong")), 401);

    // As a source: somebody without access gets nothing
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
        git.args(["ls-remote", "https://lab.invalid:8082/red-team/tools.git"]);
        git.output().unwrap().status.success()
    };
    assert!(read(bob.id()) && !read(odd.id()));
    assert!(settings_for(&t.app, bob.id(), "https://example.com/a.git").is_empty());

    // A token of Forgejo works as well, but not after the user is gone
    let token = std::process::Command::new("docker")
        .args(["exec", &std::env::var("GIT_TEST_CONTAINER").unwrap()])
        .args(["forgejo", "admin", "user", "generate-access-token"])
        .args([
            "--username",
            "bob",
            "--token-name",
            "t",
            "--scopes",
            "all",
            "--raw",
        ])
        .output()
        .unwrap();
    let token = String::from_utf8(token.stdout).unwrap();
    let token = basic("bob", token.trim());
    assert_eq!(git(&token), 200);
    group.set("members", Vec::<String>::new());
    t.db.save(&mut group).unwrap();
    service.sync(&t.app).unwrap();
    assert_ne!(git(&token), 200, "no longer in the group");
    assert_ne!(git(&basic("bob", &bob_key)), 200);
    group.add_to("members", bob.id());
    t.db.save(&mut group).unwrap();
    service.sync(&t.app).unwrap();
    assert_eq!(git(&token), 200);
    t.db.delete(&bob).unwrap();
    assert_eq!(git(&basic("bob", &bob_key)), 401);
    assert_eq!(visit(&t, "GET", "/red-team", &[page, cookie]).0, 303);
    service.sync(&t.app).unwrap();
    assert_eq!(git(&token), 401);

    // Somebody new with the old name does not get the old account
    let mut new = bob.clone();
    new.set("id", "");
    let mut fresh = User::create();
    for field in [
        "userID",
        "name",
        "email",
        "tokenKey",
        "password",
        "hashedAPIKey",
    ] {
        fresh.set(field, new.get(field).clone());
    }
    fresh.set("userNumber", 2);
    t.db.save(&mut fresh).unwrap();
    service.sync(&t.app).unwrap();
    let saved = service.saved(&t.app).unwrap();
    assert_eq!(saved.accounts[fresh.id()], "bob-2");
    assert_eq!(service.now.lock().sync_error, "");
}
