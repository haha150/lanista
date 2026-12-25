//! Sends log files, and writes short ones.

use crate::http::{Answer, Ctx, fail, failed, json};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Answers with a log file, or with the part that `?tail=` or `?cursor=` asks for.
pub fn send(ctx: &Ctx, file: &Path) -> Answer {
    let content = std::fs::read(file).map_err(failed(&format!(
        "Unable to read the log file {}",
        file.display()
    )))?;
    let text = String::from_utf8_lossy(&content);
    let answer = part(&text, ctx.query("tail"), ctx.query("cursor"))
        .map_err(|e| fail(StatusCode::BAD_REQUEST, e))?;
    json(StatusCode::OK, &answer)
}

fn part(text: &str, tail: &str, cursor: &str) -> Result<Value, String> {
    let number = |name: &str, value: &str| {
        value.parse::<usize>().map_err(|_| {
            format!(
                "Invalid number provided to {name}: strconv.Atoi: parsing {value:?}: invalid syntax"
            )
        })
    };
    let lines: Vec<_> = text.split('\n').collect();
    let skipped = if !tail.is_empty() {
        lines.len().saturating_sub(number("tail", tail)?)
    } else if !cursor.is_empty() {
        // The whole log when it is shorter: a new one has begun since the last request
        Some(number("cursor", cursor)?)
            .filter(|n| *n < lines.len())
            .unwrap_or(0)
    } else {
        0
    };
    Ok(json!({"result": lines[skipped..].join("\n"), "cursor": lines.len() - 1}))
}

/// Writes a file that both services may change.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o660)
        .open(path)?;
    file.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_parts() {
        let all = "a\nb\nc\n";
        for (tail, cursor, text) in [
            ("", "", all),
            ("2", "", "c\n"),
            ("99", "1", all),
            ("", "2", "c\n"),
            ("", "3", ""),
            ("", "4", all),
        ] {
            let expected = json!({"result": text, "cursor": 3});
            assert_eq!(part(all, tail, cursor), Ok(expected), "{tail} {cursor}");
        }
        assert!(part(all, "x", "").is_err());
        assert!(part(all, "", "-1").is_err());
    }
}
