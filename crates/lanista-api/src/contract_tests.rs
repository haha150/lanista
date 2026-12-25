//! What has to fit together across the whole project: routes, web UI, schema.

use crate::routes::ROUTES;
use regex::Regex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn project(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn is_name(part: &str) -> bool {
    part.starts_with('{')
}

/// When two addresses fit the same request, one of them has to be the more specific one in every part. Otherwise it
/// depends on details which function answers.
#[test]
fn no_routes_in_doubt() {
    for (i, (method, a, _)) in ROUTES.iter().enumerate() {
        for (_, b, _) in ROUTES[..i].iter().filter(|r| r.0 == method) {
            let parts = || a.split('/').zip(b.split('/'));
            let overlap = a.split('/').count() == b.split('/').count()
                && parts().all(|(a, b)| a == b || is_name(a) || is_name(b));
            let a_wins = parts().any(|(a, b)| !is_name(a) && is_name(b));
            let b_wins = parts().any(|(a, b)| is_name(a) && !is_name(b));
            assert!(!overlap || a_wins != b_wins, "{method} {a} and {b}");
        }
    }
}

/// Every address that the web UI calls (`webui/src/api/client.ts`) exists.
#[test]
fn routes_of_the_web_ui() {
    let name = Regex::new(r"\{[^}]+\}").unwrap();
    let known: HashSet<String> = ROUTES
        .iter()
        .map(|(method, path, _)| format!("{method} {}", name.replace_all(path, "*")))
        .collect();
    let source = std::fs::read_to_string(project("webui/src/api/client.ts")).unwrap();
    let call = Regex::new(r"this\.request(?:<.*>)?\('([A-Z]+)', ['`]([^'`]+)['`]").unwrap();
    let value = Regex::new(r"\$\{[^}]+\}").unwrap();
    let calls: Vec<String> = call
        .captures_iter(&source)
        .map(|c| format!("{} {}", &c[1], value.replace_all(&c[2], "*")))
        .collect();
    assert!(
        calls.len() >= 30,
        "only {} calls found in client.ts: has the call style changed?",
        calls.len()
    );
    let missing: Vec<_> = calls.iter().filter(|c| !known.contains(*c)).collect();
    assert!(missing.is_empty(), "the web UI calls {missing:?}");
}

/// The fixtures are also checked with a Python validator in `make lint-schema`. Both libraries have to agree.
#[test]
fn fixtures_fit_the_schema() {
    let read = |path: &Path| -> serde_json::Value {
        serde_yaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let schema = read(&project(
        "lanista-server/ansible/user-files/range-config.jsonschema",
    ));
    let schema = jsonschema::validator_for(&schema).unwrap();
    let fixtures = crate::files::find_files(&project("test/fixtures/ranges"), &[".yml"]).unwrap();
    assert!(fixtures.len() >= 10, "only {} fixtures", fixtures.len());
    for path in fixtures {
        let name = path.file_name().unwrap().to_string_lossy();
        let config = read(&path);
        let answer = schema.validate(&config);
        assert_eq!(
            answer.is_err(),
            name.starts_with("invalid-"),
            "{name}: {answer:?}"
        );
    }
}
