//! `templates build --var key=value` and `--var-file`.

use std::collections::BTreeMap;

use anyhow::{Result, bail};

use crate::cli::quote;
use crate::utils::read_file;

/// Merges KEY=VALUE pairs from a file (one per line, # comments allowed) and from --var flags (flags win). Values may
/// contain '='; quotes around values in the file are removed.
pub fn parse(flags: &[String], file: &str) -> Result<BTreeMap<String, String>> {
    let mut vars = BTreeMap::new();
    if !file.is_empty() {
        let text = String::from_utf8_lossy(&read_file(file)?).into_owned();
        for (number, line) in (1..).zip(text.lines().map(str::trim)) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                bail!("{file}:{number}: expected KEY=VALUE")
            };
            let value = value.trim();
            let inner = ['"', '\'']
                .iter()
                .find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q));
            vars.insert(key.trim().to_owned(), inner.unwrap_or(value).to_owned());
        }
    }
    for flag in flags {
        match flag.split_once('=') {
            Some((key, value)) if !key.trim().is_empty() => {
                vars.insert(key.trim().to_owned(), value.to_owned())
            }
            _ => bail!("--var {}: expected KEY=VALUE", quote(flag)),
        };
    }
    Ok(vars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_variables() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vars");
        let path = file.to_string_lossy();
        let text = "# comment\n\niso_file = local:iso/a.iso\nimage_value=\"Windows 11 Pro\"\nproduct_key=''\nurl=https://x/?a=b\n";
        std::fs::write(&file, text).unwrap();
        let got = parse(&["iso_file=local:iso/b.iso".into(), "empty=".into()], &path).unwrap();
        let want = [
            ("empty", ""),
            ("image_value", "Windows 11 Pro"),
            ("iso_file", "local:iso/b.iso"),
            ("product_key", ""),
            ("url", "https://x/?a=b"),
        ];
        assert!(
            got.iter().map(|(k, v)| (k.as_str(), v.as_str())).eq(want),
            "{got:?}"
        );

        assert_eq!(
            parse(&["novalue".into()], "").unwrap_err().to_string(),
            "--var \"novalue\": expected KEY=VALUE"
        );
        std::fs::write(&file, "a=b\nbroken line\n").unwrap();
        assert!(
            parse(&[], &path)
                .unwrap_err()
                .to_string()
                .ends_with("vars:2: expected KEY=VALUE")
        );
        let error = parse(&[], &dir.path().join("missing").to_string_lossy())
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("open ") && error.ends_with("missing: no such file or directory"),
            "{error}"
        );
    }
}
