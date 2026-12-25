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
