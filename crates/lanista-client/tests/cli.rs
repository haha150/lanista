//! Runs the program itself, against a pretend server.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[path = "../src/testing.rs"]
mod testing;

use testing::serve;

struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn lanista(home: &Path, env: &[(&str, &str)], args: &[&str]) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_lanista"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", std::env::var_os("PATH").unwrap())
        .envs(env.iter().copied())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    Outcome {
        code: output.status.code(),
        stdout: text(output.stdout),
        stderr: text(output.stderr),
    }
}

const KEY: (&str, &str) = ("LANISTA_API_KEY", "JD.secret");
/// Nobody listens there.
const NOWHERE: &str = "http://127.0.0.1:1";

#[test]
fn a_copied_blueprint_gets_its_version() {
    let home = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(vec![]));
    let log = asked.clone();
    let url = serve(move |r| {
        let path = r.path.split('?').next().unwrap().to_owned();
        let sent = |h: &String| h.eq_ignore_ascii_case("x-api-key: JD.secret");
        assert!(r.headers.iter().any(sent));
        let body = String::from_utf8(r.body).unwrap();
        let answer: &[u8] = match (r.method.as_str(), path.as_str()) {
            ("POST", "/api/v2/blueprints/old/copy") => br#"{"result":"ok","blueprintID":"new"}"#,
            ("GET", "/api/collections/blueprints/records") => br#"{"items":[{"id":"abc"}]}"#,
            ("PATCH", "/api/collections/blueprints/records/abc") => b"{}",
            _ => return (404, b"{}".to_vec()),
        };
        log.lock().unwrap().push((r.method, body));
        (200, answer.to_vec())
    });
    let args = "blueprint create --from-blueprint old --id new --version 1.2.0 --tag a,b --url";
    let args: Vec<&str> = args.split(' ').chain([url.as_str()]).collect();
    let run = lanista(home.path(), &[KEY], &args);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let change = asked.lock().unwrap().pop().unwrap();
    let want = r#"{"tags":["a","b"],"version":"1.2.0"}"#;
    assert_eq!(change, ("PATCH".to_owned(), want.to_owned()));
}

#[cfg(unix)]
#[test]
fn edit_says_why_saving_failed() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.yml");
    std::fs::write(&file, "lanista: []\n").unwrap();
    let (file, edited) = (file.to_str().unwrap(), home.path().join("edited.yml"));
    let args = ["range", "config", "edit", "-e", "true", "-f", file];
    let more = ["-t", edited.to_str().unwrap(), "--url", NOWHERE];
    let run = lanista(home.path(), &[KEY], &[&args[..], &more].concat());
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("connection refused"), "{}", run.stderr);
    assert!(run.stderr.contains("Load your edits"), "{}", run.stderr);
}

#[test]
fn wrong_settings_stop_the_command() {
    let home = tempfile::tempdir().unwrap();
    let args = ["range", "list", "--url", NOWHERE];
    let run = lanista(home.path(), &[KEY, ("LANISTA_VERIFY", "ture")], &args);
    assert!(
        run.stderr.contains("wrong value of verify"),
        "{}",
        run.stderr
    );
    let args = [&args[..], &["--config", "/none.yml"]].concat();
    let run = lanista(home.path(), &[KEY], &args);
    assert!(run.stderr.contains("/none.yml"), "{}", run.stderr);
    assert_eq!(run.code, Some(1));
}

#[test]
fn missing_secrets_are_not_sent_or_stored() {
    let home = tempfile::tempdir().unwrap();
    let args = ["users", "creds", "set", "--url", NOWHERE];
    let run = lanista(home.path(), &[KEY], &args);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("Enter the Proxmox password of JD: "));
    assert!(run.stderr.contains("Failed to read password"));

    let run = lanista(home.path(), &[], &["apikey"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("No API key was entered"),
        "{}",
        run.stderr
    );
}

#[test]
fn uploads_print_only_json() {
    let home = tempfile::tempdir().unwrap();
    let iso = home.path().join("x.iso");
    std::fs::write(&iso, "data").unwrap();
    let url = serve(|r| match r.method.as_str() {
        "PUT" => (200, br#"{"size":4}"#.to_vec()),
        _ => (200, br#"{"result":"done"}"#.to_vec()),
    });
    let args = ["templates", "iso", "upload", iso.to_str().unwrap()];
    let args = [&args[..], &["--json", "--url", &url]].concat();
    let run = lanista(home.path(), &[KEY], &args);
    assert_eq!(run.stdout, "{\"result\":\"done\"}\n", "{}", run.stderr);
    assert!(run.stderr.contains("4 B / 4 B"), "{}", run.stderr);
}

#[test]
fn signs_up_and_sets_the_client_up() {
    let home = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(vec![]));
    let log = asked.clone();
    let url = serve(move |r| {
        let body = String::from_utf8(r.body).unwrap();
        let has = |name: &str| {
            let mut all = r.headers.iter();
            all.any(|h| h.to_lowercase().starts_with(name))
        };
        assert!(!has("x-api-key"), "{:?}", r.headers);
        let answer: &[u8] = match (r.method.as_str(), r.path.as_str()) {
            ("POST", "/api/v2/signup/check") => br#"{"approve":true}"#,
            ("POST", "/api/v2/signup") => br#"{"ticket":"t.1","state":"waiting"}"#,
            ("POST", "/api/v2/signup/status") => br#"{"state":"done","userID":"JD"}"#,
            ("POST", "/api/collections/users/auth-with-password") => br#"{"token":"jwt"}"#,
            ("GET", "/api/v2/user/apikey") if has("authorization: jwt") => {
                br#"{"result":{"userID":"JD","apiKey":"JD.fresh"}}"#
            }
            _ => return (404, br#"{"error":"no"}"#.to_vec()),
        };
        log.lock().unwrap().push(body);
        (200, answer.to_vec())
    });
    let link = format!("{url}/ui/#/signup/ab.cd");
    let args = ["signup", &link, "--name", "Jane Doe", "--userid", "JD"];
    let args = [&args[..], &["--password", "correct horse", "--verbose"]].concat();
    let run = lanista(home.path(), &[], &args);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        asked.lock().unwrap()[1],
        r#"{"invite":"ab.cd","name":"Jane Doe","password":"correct horse","userID":"JD"}"#
    );
    for secret in ["correct horse", "JD.fresh", "jwt", "t.1"] {
        let all = format!("{}{}", run.stdout, run.stderr);
        assert!(!all.contains(secret), "{secret} is in {all}");
    }
    // There is no keyring here
    #[cfg(target_os = "linux")]
    {
        let file = home.path().join(".config/lanista/config.yml");
        let text = std::fs::read_to_string(file).unwrap();
        assert_eq!(text, format!("url: {url}\napi_key: JD.fresh\n"));

        // Another account does not replace this one
        let args: Vec<&str> = args[..args.len() - 1].to_vec();
        let run = lanista(home.path(), &[], &args);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert!(run.stdout.contains("not shown again: JD.fresh"));
    }
}

#[test]
fn a_dead_link_stops_before_the_questions() {
    let home = tempfile::tempdir().unwrap();
    let url = serve(|_| {
        (
            404,
            br#"{"error":"This link does not work any more"}"#.to_vec(),
        )
    });
    let link = format!("{url}/ui/#/signup/ab.cd");
    let run = lanista(home.path(), &[], &["signup", &link]);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("does not work any more"));
    assert!(!run.stderr.contains("Your name"), "{}", run.stderr);
}

#[test]
fn approves_people() {
    let home = tempfile::tempdir().unwrap();
    let url = serve(|r| {
        match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/api/v2/signups/NO/approve") => (404, br#"{"error":"nobody waits"}"#.to_vec()),
        ("POST", _) => (200, br#"{"result":"ok"}"#.to_vec()),
        _ => (
            200,
            br#"[{"userID":"JD","name":"Jane","state":"done","created":"2026-12-27T10:00:00Z"},
                {"userID":"XY","name":"X","state":"failed","error":"no room","created":"2026-12-27T10:00:00Z"}]"#
                .to_vec(),
        ),
    }
    });
    let args = ["users", "approve", "JD", "XY", "NO", "--url", &url];
    let run = lanista(home.path(), &[KEY], &args);
    assert_eq!(run.code, Some(1));
    for text in [
        "JD (Jane) has an account",
        "XY: failed. no room",
        "nobody waits",
    ] {
        assert!(run.stderr.contains(text), "{text}: {}", run.stderr);
    }
    let run = lanista(home.path(), &[KEY], &["users", "waiting", "--url", &url]);
    assert!(run.stdout.contains("XY") && !run.stdout.contains("JD"));
}

#[test]
fn firewall_rules_follow_their_vm() {
    let home = tempfile::tempdir().unwrap();
    let start = "lanista:\n  - vm_name: '{{ range_id }}-web01' # mine\n    template: x\n    vlan: 10\n    ip_last_octet: 21\n    linux: true\n";
    let saved = Arc::new(Mutex::new(start.to_owned()));
    let config = saved.clone();
    let url = serve(move |r| {
        let path = r.path.split('?').next().unwrap();
        let mut config = config.lock().unwrap();
        let answer = match (r.method.as_str(), path) {
            ("GET", "/api/v2/range/config") => serde_json::json!({ "result": *config }),
            ("GET", "/api/v2/range") => serde_json::json!({"rangeID": "JD"}),
            ("PUT", "/api/v2/range/config") => {
                let body = String::from_utf8(r.body).unwrap();
                let (_, file) = body.split_once("lanista:").unwrap();
                let (file, _) = file.split_once("\r\n--").unwrap();
                *config = format!("lanista:{file}");
                serde_json::json!({"result": "saved"})
            }
            _ => return (404, b"{}".to_vec()),
        };
        (200, answer.to_string().into_bytes())
    });
    let run = |args: &str| {
        let args = args.split(' ').chain(["--url", &url]).collect::<Vec<_>>();
        let run = lanista(home.path(), &[KEY], &args);
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        run.stdout + &run.stderr
    };
    run("range config rule add web --from 20 --to JD-web01 --ports 80,443");
    let changed = run("range config edit-vm web01 --vlan 30");
    assert!(changed.contains("new address too: web"), "{changed}");
    let list = run("range config rule list");
    assert!(
        list.contains("web01 (30.21)") && list.contains("80,443"),
        "{list}"
    );
    let removed = run("range config rm-vm web01");
    assert!(removed.contains("still name its address: web"), "{removed}");
    let json: serde_json::Value =
        serde_json::from_str(&run("range config rule list --json")).unwrap();
    assert_eq!(json[0]["ip_last_octet_dst"], 21);
    run("range config rule rm web");
    assert!(!saved.lock().unwrap().contains("name: web"));
}
