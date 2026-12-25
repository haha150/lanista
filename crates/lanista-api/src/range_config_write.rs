//! Checks and writes range configs.

use crate::http::{ApiError, Caller, fail, failed};
use crate::models::Range;
use crate::{ansible, community, files, logs, range_config, validate};
use axum::http::StatusCode;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// Writes the playbook with the roles that a config names, so that it always fits to the config. Call this whenever the
/// config of a range changes; the new one must be in `.tmp-range-config.yml`.
pub fn prepare_roles_playbook(
    caller: &Caller,
    range: &Range,
    config: &[u8],
) -> Result<(), ApiError> {
    let app = &caller.app;
    let directory = app.path(format!("ranges/{}", range.range_id()));
    if !has_roles(config) {
        // Or a deployment runs the roles of the former config
        return match std::fs::remove_file(directory.join("user-defined-roles.yml")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(failed("failed to remove stale user-defined-roles.yml")(e))
            }
            _ => Ok(()),
        };
    }

    let deploying = range.range_state() == "DEPLOYING";
    let log = |text: &str| {
        if deploying {
            return; // the deployment writes to it
        }
        let text = format!("Resolving dependencies for user-defined roles..\n{text}");
        if let Err(e) = logs::write(&directory.join("ansible.log"), &text) {
            tracing::error!("cannot write the log of {}: {e}", range.range_id());
        }
    };
    log("");
    let playbook = app.path("ansible/range-management/user-defined-roles.yml");
    let error = match ansible::run_on_new_config(&caller.with_range(range), &playbook) {
        Ok(output) => {
            log(&output);
            return Ok(());
        }
        Err(e) => e,
    };
    log(&error.output);
    let reason = Regex::new(r#"ERROR[^"]*"#).expect("a valid pattern");
    let message = match reason.find(&error.output) {
        Some(reason) => format!("Configuration error: {}", reason.as_str()),
        None => format!("Error generating ordered roles: {} {error}", error.output),
    };
    Err(fail(StatusCode::BAD_REQUEST, message))
}

/// Does a config name any role, for a VM or for the router?
fn has_roles(config: &[u8]) -> bool {
    let config = range_config::parse(config).unwrap_or_default();
    let vms = config["lanista"].as_array().into_iter().flatten();
    let has_some = |vm: &Value| vm["roles"].as_array().is_some_and(|r| !r.is_empty());
    vms.chain([&config["router"]]).any(has_some)
}

/// A text that Ansible would run as a template, except `{{ range_id }}`.
fn find_template(value: &Value) -> Option<String> {
    static RANGE_ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{\{\s*range_id\s*\}\}").expect("a valid pattern"));
    let check = |text: &str| {
        crate::testing_mode::is_template(&RANGE_ID.replace_all(text, "x")).then(|| text.to_owned())
    };
    match value {
        Value::String(text) => check(text),
        Value::Array(items) => items.iter().find_map(find_template),
        Value::Object(fields) => fields
            .iter()
            .find_map(|(key, value)| check(key).or_else(|| find_template(value))),
        _ => None,
    }
}

/// Checks a config and makes it the one of the range. `force` works also in testing mode.
pub fn write_range_config(
    caller: &Caller,
    range: &Range,
    config: &[u8],
    force: bool,
) -> Result<(), ApiError> {
    if range.testing_enabled() && !force {
        let message = "Testing is enabled; to prevent conflicts, the config cannot be updated while testing is enabled. Use --force to override.";
        return Err(fail(StatusCode::CONFLICT, message));
    }
    let config = community::convert_range_config(config.to_vec());
    let schema = validate::schema(&caller.app)
        .map_err(|e| failed("can't parse schema")(format!("{e:#}")))?;
    validate::check_schema(&schema, &config)
        .and_then(|()| validate::check_range(&caller.with_range(range), &config))
        .map_err(|e| {
            fail(
                StatusCode::BAD_REQUEST,
                format!("Configuration error: {e:#}"),
            )
        })?;
    if !caller.is_admin
        && caller.app.config().prevent_user_ansible_add
        && let Some(text) = range_config::parse(&config)
            .ok()
            .and_then(|c| find_template(&c))
    {
        return Err(fail(
            StatusCode::FORBIDDEN,
            format!(
                "Configuration error: only administrators can use templates other than {{{{ range_id }}}} on this server: {text:?}"
            ),
        ));
    }
    let directory = caller.app.path(format!("ranges/{}", range.range_id()));
    // Two requests at the same time use the same file
    static ONE_AT_A_TIME: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock();
    let new = directory.join(".tmp-range-config.yml");
    std::fs::write(&new, &config).map_err(failed("Unable to save temporary range config"))?;
    if caller.app.is_root {
        // Ansible reads it as the user of the main service
        files::set_range_dir_permissions(&directory);
    }
    prepare_roles_playbook(caller, range, &config)?;
    std::fs::rename(&new, directory.join("range-config.yml")).map_err(|e| {
        tracing::error!("cannot save the config of {}: {e}", range.range_id());
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to save the range config",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Table;

    #[test]
    fn finds_templates() {
        let found = |config: &str| find_template(&range_config::parse(config.as_bytes()).unwrap());
        assert_eq!(
            found("a: ['{{ range_id }}-x', '{{range_id}}', 'a } {']"),
            None
        );
        for config in [
            "a: ['{{ range_id }}{{ x }}']",
            "a: {b: '{% if x %}'}",
            r#"a: "\x7b\x7b x }}""#,
            "'{{ x }}': 1",
            "a: '{{ range_id | x }}'",
        ] {
            assert!(found(config).is_some(), "{config}");
        }
    }
    use crate::app::testing;

    #[test]
    fn finds_roles() {
        for (config, expected) in [
            ("lanista:\n  - vm_name: a\nrouter:\n  vm_name: r\n", false),
            (
                "lanista:\n  - vm_name: a\n    roles: []\nrouter:\n  roles: []\n",
                false,
            ),
            ("lanista:\n  - vm_name: a\n    roles:\n      - x\n", true),
            (
                "lanista:\n  - vm_name: a\nrouter:\n  roles:\n    - x\n",
                true,
            ),
            (
                "lanista:\n  - vm_name: a\nrouter:\n  roles:\n    - name: x\n      depends_on:\n        - vm_name: a\n          role: y\n",
                true,
            ),
            ("[", false),
            ("text", false),
        ] {
            assert_eq!(has_roles(config.as_bytes()), expected, "{config}");
        }
    }

    #[test]
    fn removes_the_old_playbook() {
        let t = testing::app("");
        let (user, _) = t.user("RW", 2, false);
        let mut range = Range::find(&t.app.db, "rangeID", "RW").unwrap().unwrap();
        let caller = Caller {
            app: t.app.clone(),
            user,
            is_admin: false,
            range: None,
        };
        let directory = t.app.path("ranges/RW");
        std::fs::create_dir_all(&directory).unwrap();
        let playbook = directory.join("user-defined-roles.yml");
        std::fs::write(&playbook, "old").unwrap();
        assert!(prepare_roles_playbook(&caller, &range, b"lanista: []").is_ok());
        assert!(!playbook.exists());
        assert!(prepare_roles_playbook(&caller, &range, b"lanista: []").is_ok());

        range.set("testingEnabled", true);
        let error = write_range_config(&caller, &range, b"lanista: []", false).unwrap_err();
        assert_eq!(error.into_response().status, StatusCode::CONFLICT);
    }
}
