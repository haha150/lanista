//! Rules and names of tailnets, without any input or output.

use crate::links::{LinkRule, normalize};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Something on the tailnet that the VMs of ranges may use, for example a file server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Service {
    pub name: String,
    /// `tcp` or `udp`.
    pub protocol: String,
    /// `445`, `80,443` or `8000:8100`.
    pub ports: String,
    pub allow_in_testing: bool,
}

/// The user of Headscale that has the tags.
pub const OWNER: &str = "lanista";
pub const RANGE_TAG: &str = "tag:range";
/// Users of Headscale for users of Lanista: names must start with a letter.
pub const USER_PREFIX: &str = "u-";
pub const SERVICE_TAG: &str = "tag:svc-";

/// The tag of the router of one range. It decides which network the router may announce, so each has its own.
pub fn range_tag(number: i64) -> String {
    format!("{RANGE_TAG}-{number}")
}

pub fn is_name(name: &str) -> bool {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("^[a-z][a-z0-9-]{0,18}[a-z0-9]$").expect("a correct pattern"));
    NAME.is_match(name)
}

pub fn user_name(user_id: &str) -> String {
    format!("{USER_PREFIX}{}", user_id.to_lowercase())
}

/// Checks services and returns them in one form.
pub fn normalize_services(services: &[Service]) -> Result<Vec<Service>, String> {
    let mut out: Vec<Service> = Vec::new();
    for s in services {
        let name = &s.name;
        if !is_name(name) {
            return Err(format!(
                "service name {name:?}: use 2-20 lowercase letters, digits and dashes, starting with a letter"
            ));
        }
        if out.iter().any(|o| o.name == *name) {
            return Err(format!("service {name} is listed twice"));
        }
        // The rules of links have the same ports and limits
        let rule = LinkRule {
            from: "a".into(),
            protocol: if s.protocol.is_empty() {
                "tcp".into()
            } else {
                s.protocol.clone()
            },
            ports: s.ports.clone(),
            ..LinkRule::default()
        };
        let rule = normalize(&[rule]).ok().and_then(|mut r| r.pop());
        let Some(rule) = rule.filter(|r| !r.ports.is_empty()) else {
            return Err(format!(
                "service {name}: protocol must be tcp or udp, with ports such as 445 or 80,443"
            ));
        };
        out.push(Service {
            protocol: rule.protocol,
            ports: rule.ports,
            ..s.clone()
        });
    }
    Ok(out)
}

/// The policy for Headscale: people reach the ranges they have access to, and every service. The routers of ranges reach
/// only the services, on their ports. Everything else is forbidden, so ranges never reach each other, and nobody reaches
/// the devices of others.
///
/// `access` has the range numbers of the users of Headscale. All of them must exist there. `ranges` has the numbers of the
/// ranges that may join.
pub fn build(access: &BTreeMap<String, Vec<i64>>, services: &[Service], ranges: &[i64]) -> String {
    let tag = |s: &Service| format!("{SERVICE_TAG}{}", s.name);
    let owner = json!([format!("{OWNER}@")]);
    let mut ranges = ranges.to_vec();
    ranges.sort_unstable();
    let range_tags: Vec<_> = ranges.iter().map(|n| range_tag(*n)).collect();
    let mut owners: Map<String, serde_json::Value> = range_tags
        .iter()
        .map(|t| (t.clone(), owner.clone()))
        .collect();
    let routes: Map<String, serde_json::Value> = ranges
        .iter()
        .map(|n| (format!("10.{n}.0.0/16"), json!([range_tag(*n)])))
        .collect();
    owners.extend(services.iter().map(|s| (tag(s), owner.clone())));
    let mut acls: Vec<_> = services
        .iter()
        .filter(|_| !range_tags.is_empty())
        .map(|s| {
            json!({"action": "accept", "proto": s.protocol, "src": range_tags,
                "dst": [format!("{}:{}", tag(s), s.ports.replace(':', "-"))]})
        })
        .collect();
    for (user, numbers) in access {
        let mut numbers = numbers.clone();
        numbers.sort_unstable();
        let mut to: Vec<String> = services.iter().map(|s| format!("{}:*", tag(s))).collect();
        to.extend(numbers.iter().map(|n| format!("10.{n}.0.0/16:*")));
        if !to.is_empty() {
            acls.push(json!({"action": "accept", "src": [format!("{user}@")], "dst": to}));
        }
    }
    json!({"tagOwners": owners, "autoApprovers": {"routes": routes}, "acls": acls}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn service(name: &str, protocol: &str, ports: &str) -> Service {
        Service {
            name: name.into(),
            protocol: protocol.into(),
            ports: ports.into(),
            allow_in_testing: false,
        }
    }

    #[test]
    fn who_reaches_what() {
        let services = normalize_services(&[service("files", "", "445, 8000-8100")]).unwrap();
        let access = [("u-bob", vec![7, 3]), ("u-ali", vec![3]), ("u-eve", vec![])];
        let access = access.map(|(u, n)| (u.to_owned(), n)).into();
        let policy: Value = serde_json::from_str(&build(&access, &services, &[7, 3])).unwrap();
        assert_eq!(
            policy,
            json!({"acls": [
                {"action": "accept", "proto": "tcp", "src": ["tag:range-3", "tag:range-7"], "dst": ["tag:svc-files:445,8000-8100"]},
                {"action": "accept", "src": ["u-ali@"], "dst": ["tag:svc-files:*", "10.3.0.0/16:*"]},
                {"action": "accept", "src": ["u-bob@"], "dst": ["tag:svc-files:*", "10.3.0.0/16:*", "10.7.0.0/16:*"]},
                {"action": "accept", "src": ["u-eve@"], "dst": ["tag:svc-files:*"]}],
                "autoApprovers": {"routes": {"10.3.0.0/16": ["tag:range-3"], "10.7.0.0/16": ["tag:range-7"]}},
                "tagOwners": {"tag:range-3": ["lanista@"], "tag:range-7": ["lanista@"], "tag:svc-files": ["lanista@"]}})
        );
    }

    #[test]
    fn wrong_services() {
        for (what, s) in [
            ("no ports", service("files", "", "")),
            ("bad name", service("File Server", "", "445")),
            ("icmp", service("x1", "icmp", "")),
            ("injection", service("x1", "", "445 -j ACCEPT")),
        ] {
            assert!(normalize_services(&[s]).is_err(), "{what} accepted");
        }
        let twice = [service("x1", "", "1"), service("x1", "", "2")];
        assert!(normalize_services(&twice).is_err());
        assert!(normalize_services(&[]).unwrap().is_empty());
    }
}
