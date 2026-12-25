//! The rules of links between ranges, without any input or output.
//!
//! A link between the ranges A and B lets traffic flow between their networks (10.A.x.x and 10.B.x.x) over the bridge
//! that the routers share (192.0.2.0/24), limited to explicit rules. Each rule is for one direction; everything else
//! between the ranges stays blocked.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Allows one kind of traffic in one direction.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkRule {
    /// The side that opens connections: `a` or `b`.
    pub from: String,
    /// 2-255 or `all`.
    pub vlan_src: String,
    pub vlan_dst: String,
    /// `tcp`, `udp`, `icmp` or `all`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub protocol: String,
    /// `22`, `80,443` or `8000:8100`; only with tcp and udp.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ports: String,
}

/// A link as the API returns it.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: String,
    pub range_a: String,
    pub range_b: String,
    pub range_a_number: i64,
    pub range_b_number: i64,
    pub rules: Vec<LinkRule>,
    pub allow_in_testing: bool,
    pub approved_a: bool,
    pub approved_b: bool,
    /// `active` or `pending`.
    pub status: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// One ACCEPT rule of iptables on a router.
#[derive(Debug, PartialEq, Serialize)]
pub struct RouterLinkRule {
    /// `out` (from this range) or `in` (from the other one).
    pub direction: &'static str,
    pub src: String,
    pub dst: String,
    pub protocol: String,
    /// A list for `multiport`; empty for any.
    pub ports: String,
}

/// Everything a router needs for one link. The names are used in Ansible.
#[derive(Debug, PartialEq, Serialize)]
pub struct RouterLinkPeer {
    pub link_id: String,
    pub peer_number: i64,
    pub peer_cidr: String,
    pub peer_wan: String,
    pub allow_in_testing: bool,
    pub rules: Vec<RouterLinkRule>,
}

static PORTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9]{1,5}(:[0-9]{1,5})?(,[0-9]{1,5}(:[0-9]{1,5})?)*$")
        .expect("a correct pattern")
});

fn normalize_vlan(vlan: &str) -> Result<String, String> {
    let vlan = vlan.trim().to_lowercase();
    match (vlan.as_str(), vlan.parse::<i64>()) {
        ("" | "all", _) => Ok("all".into()),
        (_, Ok(n @ 2..=255)) => Ok(n.to_string()),
        _ => Err(format!("invalid VLAN {vlan:?}: use 2-255 or all")),
    }
}

/// Checks rules and returns them in one form.
pub fn normalize(rules: &[LinkRule]) -> Result<Vec<LinkRule>, String> {
    if rules.is_empty() {
        return Err("a link needs at least one rule".into());
    }
    if rules.len() > 100 {
        return Err("too many rules (max 100)".into());
    }
    rules
        .iter()
        .enumerate()
        .map(|(i, r)| normalize_rule(r).map_err(|e| format!("rule {}: {e}", i + 1)))
        .collect()
}

fn normalize_rule(rule: &LinkRule) -> Result<LinkRule, String> {
    let from = rule.from.trim().to_lowercase();
    if from != "a" && from != "b" {
        return Err("from must be a or b".into());
    }
    let (vlan_src, vlan_dst) = (
        normalize_vlan(&rule.vlan_src)?,
        normalize_vlan(&rule.vlan_dst)?,
    );
    let mut protocol = rule.protocol.trim().to_lowercase();
    if protocol.is_empty() {
        protocol = "all".into();
    }
    if !matches!(protocol.as_str(), "tcp" | "udp" | "icmp" | "all") {
        return Err("protocol must be tcp, udp, icmp or all".into());
    }
    let mut ports = rule.ports.trim().replace(' ', "").replace('-', ":");
    if ports == "all" {
        ports.clear();
    }
    if !ports.is_empty() {
        if protocol != "tcp" && protocol != "udp" {
            return Err("ports need protocol tcp or udp".into());
        }
        if !PORTS.is_match(&ports) {
            return Err(format!("invalid ports {ports:?}"));
        }
        let all: Vec<&str> = ports.split([',', ':']).collect();
        if let Some(p) = all
            .iter()
            .find(|p| !p.parse().is_ok_and(|n: u32| (1..=65535).contains(&n)))
        {
            return Err(format!("port {p} out of range"));
        }
        // The limit of `multiport`
        if all.len() > 15 {
            return Err("at most 15 port entries per rule".into());
        }
    }
    Ok(LinkRule {
        from,
        vlan_src,
        vlan_dst,
        protocol,
        ports,
    })
}

fn subnet(range_number: i64, vlan: &str) -> String {
    match vlan {
        "all" => format!("10.{range_number}.0.0/16"),
        vlan => format!("10.{range_number}.{vlan}.0/24"),
    }
}

/// What the router of the range `me` needs for these links.
pub fn router_peers(me: i64, links: &[Link]) -> Vec<RouterLinkPeer> {
    let mut peers: Vec<RouterLinkPeer> = links
        .iter()
        .filter_map(|l| {
            let (peer, my_side) = if l.range_a_number == me {
                (l.range_b_number, "a")
            } else if l.range_b_number == me {
                (l.range_a_number, "b")
            } else {
                return None;
            };
            let rules = l.rules.iter().map(|r| {
                let (from, to, direction) = if r.from == my_side {
                    (me, peer, "out")
                } else {
                    (peer, me, "in")
                };
                RouterLinkRule {
                    direction,
                    src: subnet(from, &r.vlan_src),
                    dst: subnet(to, &r.vlan_dst),
                    protocol: r.protocol.clone(),
                    ports: r.ports.replace('-', ":"),
                }
            });
            Some(RouterLinkPeer {
                link_id: l.id.clone(),
                peer_number: peer,
                peer_cidr: format!("10.{peer}.0.0/16"),
                peer_wan: format!("192.0.2.{}", 100 + peer),
                allow_in_testing: l.allow_in_testing,
                rules: rules.collect(),
            })
        })
        .collect();
    peers.sort_by(|a, b| (a.peer_number, &a.link_id).cmp(&(b.peer_number, &b.link_id)));
    peers
}

/// Who has agreed to a link.
#[derive(Clone, Copy, Debug, Default)]
pub struct Approval {
    pub a: bool,
    pub b: bool,
}

/// What somebody may do with a link.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rights {
    pub a: bool,
    pub b: bool,
    pub admin: bool,
}

impl Approval {
    pub fn active(self) -> bool {
        self.a && self.b
    }

    /// For a new link from A to B. Whoever makes it needs access to A, and approves B too when they may.
    pub fn new(who: Rights) -> Result<Self, String> {
        if !who.a && !who.admin {
            return Err("you need access to the range you are linking from".into());
        }
        Ok(Self {
            a: true,
            b: who.b || who.admin,
        })
    }

    pub fn approve(self, who: Rights) -> Result<Self, String> {
        if !who.a && !who.b && !who.admin {
            return Err("you need access to one of the linked ranges".into());
        }
        Ok(Self {
            a: self.a || who.a || who.admin,
            b: self.b || who.b || who.admin,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(from: &str, src: &str, dst: &str, protocol: &str, ports: &str) -> LinkRule {
        LinkRule {
            from: from.into(),
            vlan_src: src.into(),
            vlan_dst: dst.into(),
            protocol: protocol.into(),
            ports: ports.into(),
        }
    }

    #[test]
    fn rules_get_one_form() {
        let got = normalize(&[
            rule("A", "10", "20", "TCP", "22, 80-90"),
            rule("b", "", "all", "", ""),
        ])
        .unwrap();
        assert_eq!(got[0], rule("a", "10", "20", "tcp", "22,80:90"));
        assert_eq!(got[1], rule("b", "all", "all", "all", ""));
        for (what, bad) in [
            ("from", rule("c", "10", "20", "", "")),
            ("vlan low", rule("a", "1", "20", "", "")),
            ("vlan high", rule("a", "256", "20", "", "")),
            ("vlan text", rule("a", "ten", "20", "", "")),
            ("protocol", rule("a", "10", "20", "gre", "")),
            ("icmp ports", rule("a", "10", "20", "icmp", "22")),
            ("port range", rule("a", "10", "20", "tcp", "70000")),
            ("port zero", rule("a", "10", "20", "tcp", "0")),
            ("injection", rule("a", "10", "20", "tcp", "22;reboot")),
            ("other digits", rule("a", "10", "20", "tcp", "٢٢")),
            ("too many", rule("a", "10", "20", "tcp", &"1,".repeat(15))),
            (
                "too many",
                rule("a", "10", "20", "tcp", &("1,".repeat(15) + "1")),
            ),
        ] {
            assert!(normalize(&[bad]).is_err(), "{what} accepted");
        }
        assert!(normalize(&[rule("a", "10", "20", "tcp", &("1,".repeat(14) + "1"))]).is_ok());
        assert!(normalize(&[]).is_err());
        assert!(normalize(&vec![rule("a", "", "", "", ""); 101]).is_err());
    }

    #[test]
    fn routers_of_both_sides() {
        let rules = normalize(&[
            rule("a", "10", "20", "tcp", "22"),
            rule("b", "all", "10", "icmp", ""),
        ]);
        let links = [Link {
            id: "L1".into(),
            range_a_number: 3,
            range_b_number: 7,
            rules: rules.unwrap(),
            allow_in_testing: true,
            ..Link::default()
        }];
        let peers = |me| serde_json::to_value(router_peers(me, &links)).unwrap();
        assert_eq!(
            peers(3),
            json!([{"link_id": "L1", "peer_number": 7, "peer_cidr": "10.7.0.0/16", "peer_wan": "192.0.2.107", "allow_in_testing": true, "rules": [
                {"direction": "out", "src": "10.3.10.0/24", "dst": "10.7.20.0/24", "protocol": "tcp", "ports": "22"},
                {"direction": "in", "src": "10.7.0.0/16", "dst": "10.3.10.0/24", "protocol": "icmp", "ports": ""}]}])
        );
        assert_eq!(
            peers(7),
            json!([{"link_id": "L1", "peer_number": 3, "peer_cidr": "10.3.0.0/16", "peer_wan": "192.0.2.103", "allow_in_testing": true, "rules": [
                {"direction": "in", "src": "10.3.10.0/24", "dst": "10.7.20.0/24", "protocol": "tcp", "ports": "22"},
                {"direction": "out", "src": "10.7.0.0/16", "dst": "10.3.10.0/24", "protocol": "icmp", "ports": ""}]}])
        );
        assert_eq!(peers(9), json!([]), "an unrelated range got rules");
    }

    #[test]
    fn approvals() {
        let who = |a, b, admin| Rights { a, b, admin };
        for (what, rights, active) in [
            ("owner of both", who(true, true, false), Some(true)),
            ("owner of A only", who(true, false, false), Some(false)),
            ("admin", who(false, false, true), Some(true)),
            ("no access to A", who(false, true, false), None),
            ("stranger", who(false, false, false), None),
        ] {
            assert_eq!(
                Approval::new(rights).ok().map(Approval::active),
                active,
                "{what}"
            );
        }
        let pending = Approval { a: true, b: false };
        assert!(pending.approve(who(false, false, false)).is_err());
        assert!(
            !pending.approve(who(true, false, false)).unwrap().active(),
            "A again"
        );
        assert!(pending.approve(who(false, true, false)).unwrap().active());
    }
}
