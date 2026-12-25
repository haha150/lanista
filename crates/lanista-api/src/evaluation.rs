//! Keeps evaluation versions of Windows out: they stop after 90 or 180 days. Sources do not list templates that install
//! one, and uploading or building one is refused. Configs that name one get the full version.

use crate::files::find_files;
use crate::packer_file::ENDINGS;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const REFUSED: &str = "this template installs an evaluation version of Windows, which stops after some months. Lanista does not use those: see `lanista templates list` for full versions";

/// Does the template install Windows from an evaluation ISO, and leave it like that? Microsoft offers Windows Server only
/// on such an ISO. Our templates change it to the full version, and `check-edition.ps1` makes the build fail if that did
/// not work.
pub fn is_evaluation_template(packer_file: &Path) -> bool {
    static COMMENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^[ \t]*(#|//).*$").expect("pattern"));
    static ISO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)eval[^"/\n]*\.iso\b"#).expect("pattern"));
    let Ok(content) = std::fs::read(packer_file) else {
        return false;
    };
    let text = String::from_utf8_lossy(&content);
    let text = COMMENT.replace_all(&text, "");
    ISO.is_match(&text) && !text.contains("check-edition.ps1")
}

/// Takes out the template directories whose Windows stops working after some days.
pub fn without_evaluation_templates(mut directories: Vec<PathBuf>) -> Vec<PathBuf> {
    directories.retain(|directory| {
        let files = find_files(directory, &ENDINGS).unwrap_or_default();
        !files.iter().any(|f| is_evaluation_template(f))
    });
    directories
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = r#"variable "iso_url" { default = "https://example.com/22621_CLIENTENTERPRISEEVAL_OEMRET_x64FRE_en-us.iso" }"#;

    #[test]
    fn evaluation_templates() {
        let dir = tempfile::tempdir().unwrap();
        let converted = format!(
            "{URL}\nscripts = [\"scripts/convert-edition.ps1\", \"scripts/check-edition.ps1\"]"
        );
        let server = r#"default = "https://example.com/Windows_Server_2016_Datacenter_EVAL_en-us_14393_refresh.ISO""#;
        for (hcl, evaluation) in [
            (URL, true),
            (server, true),
            (
                r#"iso_file = "local:iso/SERVER_EVAL_x64FRE_en-us.iso""#,
                true,
            ),
            (&converted, false),
            (
                "  # not the SERVER_EVAL_x64.iso\ndefault = \"https://example.com/debian-13.iso\"",
                false,
            ),
        ] {
            let file = dir.path().join("a.pkr.hcl");
            std::fs::write(&file, hcl).unwrap();
            assert_eq!(is_evaluation_template(&file), evaluation, "{hcl}");
        }
    }

    #[test]
    fn sources_do_not_list_them() {
        let dir = tempfile::tempdir().unwrap();
        let add = |name: &str, hcl: &str| {
            let template = dir.path().join(name);
            std::fs::create_dir(&template).unwrap();
            std::fs::write(template.join(format!("{name}.pkr.hcl")), hcl).unwrap();
            template
        };
        let evaluation = add("eval", URL);
        let debian = add("debian", r#"default = "https://example.com/debian-13.iso""#);
        assert_eq!(
            without_evaluation_templates(vec![evaluation, debian.clone()]),
            [debian]
        );
    }

    #[test]
    fn none_of_ours_is_one() {
        let ours = crate::templates::shipped();
        assert!(ours.len() >= 10, "only {} templates found", ours.len());
        for file in ours {
            assert!(!is_evaluation_template(&file), "{}", file.display());
        }
    }
}
