//! Community blueprints and templates, such as GOAD, are written for the project Lanista came from and use its names.
//! They are read as they are. Community roles are covered by `group_vars/all/community-roles.yml`.

use regex::bytes::{Captures, Regex};
use std::path::Path;
use std::sync::LazyLock;

macro_rules! regex {
    ($name:ident, $text:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a regex"));
    };
}

/// The name of the network variable in community templates.
pub const COMMUNITY_NAT_VAR: &str = "ludus_nat_interface";

/// The community source by Bad Sector Labs has templates, roles and blueprints such as GOAD. `lanista source add
/// community` adds it without its address.
pub const SOURCE_ID: &str = "community";
pub const SOURCE_NAME: &str = "Community collection (Bad Sector Labs)";
pub const SOURCE_DESCRIPTION: &str =
    "GOAD and detection labs, and many Linux and Windows templates.";
pub const SOURCE_URL: &str = "https://github.com/badsectorlabs/ludus-source-bsl.git";

pub fn is_community_source(url: &str) -> bool {
    let url = url.strip_suffix('/').unwrap_or(url);
    url.strip_suffix(".git").unwrap_or(url) == SOURCE_URL.trim_end_matches(".git")
}

/// The template to use instead of an evaluation version of Windows. All of them come with every server.
fn full_windows(template: &[u8]) -> Option<&'static str> {
    Some(match template {
        b"win10-21h1-x64-enterprise-template" | b"win10-22h2-x64-enterprise-template" => {
            "win10-22h2-x64-enterprise-full-template"
        }
        b"win11-22h2-x64-enterprise-template"
        | b"win11-23h2-x64-enterprise-template"
        | b"win11-24h2-x64-enterprise-template"
        | b"win11-24h2-x64-enterprise-tpm-template"
        | b"win11-25h2-x64-enterprise-template" => "win11-25h2-x64-enterprise-full-template",
        b"win2016-server-x64-template" | b"win2019-server-x64-template" => {
            "win2019-server-x64-standard-template"
        }
        b"win2022-server-x64-template" => "win2022-server-x64-standard-template",
        b"win2025-server-x64-template" | b"win2025-server-x64-tpm-template" => {
            "win2025-server-x64-standard-template"
        }
        _ => return None,
    })
}

/// Changes a community range config into one of ours: the top-level keys, and in every config evaluation versions of
/// Windows into full ones. The rest of the file, comments included, stays as it is.
pub fn convert_range_config(config: Vec<u8>) -> Vec<u8> {
    regex!(OURS, r#"(?m)^["']?lanista["']?[ \t]*:"#);
    regex!(THEIRS, r#"(?m)^(["']?)ludus(_extensions)?(["']?[ \t]*:)"#);
    regex!(
        TEMPLATE,
        r#"(?m)^([ \t]*(?:-[ \t]+)?template[ \t]*:[ \t]*["']?)([a-zA-Z0-9_.-]+)"#
    );
    let config = if OURS.is_match(&config) {
        config
    } else {
        let ours = b"${1}lanista${2}${3}".as_slice();
        THEIRS.replace_all(&config, ours).into_owned()
    };
    let full = |found: &Captures| match full_windows(&found[2]) {
        Some(full) => [&found[1], full.as_bytes()].concat(),
        None => found[0].to_vec(),
    };
    TEMPLATE.replace_all(&config, full).into_owned()
}

/// The same for a `blueprint.yml`.
pub fn convert_blueprint_manifest(manifest: &[u8]) -> Vec<u8> {
    regex!(VERSION, r"(?m)^min_ludus_version([ \t]*:)");
    let ours = b"min_lanista_version${1}".as_slice();
    VERSION.replace_all(manifest, ours).into_owned()
}

pub fn read_range_config(path: &Path) -> std::io::Result<Vec<u8>> {
    Ok(convert_range_config(std::fs::read(path)?))
}

/// The name of the variable with the network interface in a Packer file. Community templates use another one, and
/// packer refuses variables that are not declared.
pub fn nat_interface_var(packer_file: &Path) -> String {
    let declared = crate::template_vars::declared(packer_file).unwrap_or_default();
    choose_nat_var(|name| declared.contains_key(name)).to_owned()
}

fn choose_nat_var(declared: impl Fn(&str) -> bool) -> &'static str {
    const OURS: &str = "lanista_nat_interface";
    if declared(COMMUNITY_NAT_VAR) && !declared(OURS) {
        COMMUNITY_NAT_VAR
    } else {
        OURS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_configs() {
        for (name, from, to) in [
            (
                "key",
                "# my range\nludus:\n  - vm_name: a # ludus: here\nrouter:\n  ludus: x\n",
                "# my range\nlanista:\n  - vm_name: a # ludus: here\nrouter:\n  ludus: x\n",
            ),
            ("empty list", "ludus: []\n", "lanista: []\n"),
            (
                "extensions",
                "ludus: []\nludus_extensions:\n  x: 1\n",
                "lanista: []\nlanista_extensions:\n  x: 1\n",
            ),
            ("quoted", "\"ludus\" : []\n", "\"lanista\" : []\n"),
            (
                "already ours",
                "lanista: []\nludus: []\n",
                "lanista: []\nludus: []\n",
            ),
            (
                "role variables stay",
                "lanista:\n  - role_vars:\n      ludus_adcs_domain: x\n",
                "lanista:\n  - role_vars:\n      ludus_adcs_domain: x\n",
            ),
            (
                "evaluation Windows",
                "ludus:\n  - vm_name: a\n    template: win2022-server-x64-template # x\n  - template: 'win11-22h2-x64-enterprise-template'\n  - template: win2022-server-x64-template-mine\n",
                "lanista:\n  - vm_name: a\n    template: win2022-server-x64-standard-template # x\n  - template: 'win11-25h2-x64-enterprise-full-template'\n  - template: win2022-server-x64-template-mine\n",
            ),
            (
                "evaluation Windows in our own configs",
                "lanista:\n  - template: win10-22h2-x64-enterprise-template\n    vlan: 10\n",
                "lanista:\n  - template: win10-22h2-x64-enterprise-full-template\n    vlan: 10\n",
            ),
            ("longer names stay", "ludus_x: 1\n", "ludus_x: 1\n"),
            ("Windows line ends", "ludus: []\r\n", "lanista: []\r\n"),
        ] {
            let got = convert_range_config(from.into());
            assert_eq!(String::from_utf8(got).unwrap(), to, "{name}");
        }
        let latin1 = b"ludus: [] # \xe4\n".to_vec();
        assert_eq!(convert_range_config(latin1), b"lanista: [] # \xe4\n");
    }

    #[test]
    fn manifests() {
        assert_eq!(
            convert_blueprint_manifest(b"id: a\nmin_ludus_version: \"2.0.0\"\n"),
            b"id: a\nmin_lanista_version: \"2.0.0\"\n"
        );
    }

    #[test]
    fn network_variable() {
        let ours = "lanista_nat_interface";
        for (declared, want) in [
            (vec![COMMUNITY_NAT_VAR], COMMUNITY_NAT_VAR),
            (vec![ours], ours),
            (vec![COMMUNITY_NAT_VAR, ours], ours),
            (vec!["x"], ours),
        ] {
            assert_eq!(choose_nat_var(|name| declared.contains(&name)), want);
        }
    }

    #[test]
    fn addresses_of_the_community_source() {
        let bare = SOURCE_URL.trim_end_matches(".git");
        for (url, want) in [
            (SOURCE_URL.to_owned(), true),
            (bare.to_owned(), true),
            (format!("{bare}/"), true),
            (format!("{SOURCE_URL}-other"), false),
            ("https://github.com/me/labs.git".into(), false),
        ] {
            assert_eq!(is_community_source(&url), want, "{url}");
        }
    }

    /// A swap must lead to a template that every server has, and that is not an evaluation version itself.
    #[test]
    fn full_windows_templates_are_built_in() {
        let packer = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lanista-server/packer");
        for (system, versions) in [
            ("win10-{}-x64-enterprise-template", vec!["21h1", "22h2"]),
            (
                "win11-{}-x64-enterprise-template",
                vec!["22h2", "23h2", "24h2", "25h2"],
            ),
            (
                "win{}-server-x64-template",
                vec!["2016", "2019", "2022", "2025"],
            ),
        ] {
            for version in versions {
                let from = system.replace("{}", version);
                let to = full_windows(from.as_bytes()).expect(&from);
                assert!(full_windows(to.as_bytes()).is_none());
                let directory = packer.join(to.trim_end_matches("-template"));
                assert!(directory.exists(), "{from} -> {to}");
            }
        }
    }
}
