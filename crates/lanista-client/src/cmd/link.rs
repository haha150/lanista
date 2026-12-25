//! `lanista range link`: controlled traffic between two ranges.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches, quote};
use crate::outln;
use crate::root::{Ctx, Exit};
use crate::table::Table;
use crate::utils::{decode, escape};

pub fn register(root: &mut Command) {
    let link = Command::new("link", "Allow controlled traffic between this range and another range")
        .long(
            "Ranges are isolated from each other. A link opens exactly the traffic its rules\n\
             describe, in the given direction, and nothing else. If you do not have access to the\n\
             other range, someone who does must approve the link before it takes effect.",
        )
        .aliases(&["links"])
        .sub(
            Command::new(
                "add --to RANGE (--out|--in|--both) SRC_VLAN:DST_VLAN[:PROTO[:PORTS]]",
                "Link this range to another range",
            )
            .example(
                "  # VMs in this range's VLAN 10 may open SSH to VLAN 20 of range TEAM2\n\
                 \x20 lanista range link add --to TEAM2 --out 10:20:tcp:22\n\
                 \x20 # everything both ways, also while testing mode is on\n\
                 \x20 lanista range link add --to TEAM2 --both all:all --allow-in-testing",
            )
            .args(Args::None)
            .flags([
                Flag::str("to", "ID of the range to link to").required(),
                Flag::array("out", "traffic this range may open to the other range (repeatable)"),
                Flag::array("in", "traffic the other range may open to this range (repeatable)"),
                Flag::array("both", "same rule in both directions (repeatable)"),
                Flag::bool("allow-in-testing", "keep the link open while either range is in testing mode"),
                Flag::str("description", "free-text note"),
            ])
            .run(add),
        )
        .sub(Command::new("list", "List the links of this range").args(Args::None).run(list))
        .sub(
            Command::new("approve <link ID>", "Approve a link that another user created to your range")
                .args(Args::Exact(1))
                .run(|ctx, m| show(&ctx.post(&format!("/links/{}/approve", escape(&m.args[0])), &json!({}))?)),
        )
        .sub(
            Command::new("rm <link ID>", "Remove a link")
                .aliases(&["remove", "delete"])
                .args(Args::Exact(1))
                .run(|ctx, m| show(&ctx.delete(&format!("/links/{}", escape(&m.args[0])))?)),
        )
        .sub(
            Command::new("apply", "Re-apply this range's links to its router (no VM changes)")
                .args(Args::None)
                .run(|ctx, _| show(&ctx.post("/links/apply", &json!({}))?)),
        )
        .sub(
            Command::new("test <link ID>", "Try a link's rules live, from inside the VMs")
                .long(
                    "Opens real connections from running VMs on both sides (through the QEMU guest agent) and\n\
                     compares the outcome with the link's rules. Exits with status 1 if something does not match.",
                )
                .args(Args::Exact(1))
                .run(test),
        );
    root.at(&["range"]).add(link);
}

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Rule {
    /// The side that opens connections: "a" or "b".
    from: String,
    #[serde(rename = "vlanSrc")]
    vlan_src: String,
    #[serde(rename = "vlanDst")]
    vlan_dst: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    protocol: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    ports: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Link {
    id: String,
    range_a: String,
    range_b: String,
    rules: Vec<Rule>,
    allow_in_testing: bool,
    approved_a: bool,
    approved_b: bool,
    status: String,
}

/// Reads SRC_VLAN:DST_VLAN[:PROTO[:PORTS]], e.g. "10:20:tcp:22,8000-8100" or "all:all".
fn parse_rule(from: &str, text: &str) -> Result<Rule> {
    let parts: Vec<&str> = text.splitn(4, ':').collect();
    let (src, dst) = match parts[..] {
        [src, dst, ..] if !src.trim().is_empty() && !dst.trim().is_empty() => {
            (src.trim(), dst.trim())
        }
        _ => bail!(
            "rule {}: expected SRC_VLAN:DST_VLAN[:PROTO[:PORTS]], e.g. 10:20:tcp:22",
            quote(text)
        ),
    };
    let protocol = parts
        .get(2)
        .filter(|protocol| !protocol.is_empty())
        .unwrap_or(&"all");
    Ok(Rule {
        from: from.to_owned(),
        vlan_src: src.to_owned(),
        vlan_dst: dst.to_owned(),
        protocol: protocol.to_lowercase(),
        ports: parts.get(3).copied().unwrap_or_default().to_owned(),
    })
}

/// Turns the --out, --in and --both flags into rules. Side "a" is the current range.
fn parse_rules(out: &[String], into: &[String], both: &[String]) -> Result<Vec<Rule>> {
    let mut rules = vec![];
    for (texts, sides) in [(out, &["a"][..]), (into, &["b"]), (both, &["a", "b"])] {
        for text in texts {
            for side in sides {
                rules.push(parse_rule(side, text)?);
            }
        }
    }
    if rules.is_empty() {
        bail!("give at least one --out, --in or --both rule");
    }
    Ok(rules)
}

impl Rule {
    fn describe(&self, a: &str, b: &str) -> String {
        let (src, dst) = if self.from == "b" { (b, a) } else { (a, b) };
        let vlan = |vlan: &str| {
            if vlan == "all" {
                "any VLAN".to_owned()
            } else {
                format!("VLAN {vlan}")
            }
        };
        let ports = if self.ports.is_empty() {
            String::new()
        } else {
            format!("/{}", self.ports)
        };
        format!(
            "{src} {} -> {dst} {}: {}{ports}",
            vlan(&self.vlan_src),
            vlan(&self.vlan_dst),
            self.protocol
        )
    }
}

fn show(body: &[u8]) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Done {
        link: Option<Link>,
        result: String,
        apply: Vec<String>,
    }
    let done: Done = decode(body)?;
    if let Some(link) = done.link {
        outln!(
            "Link {} ({} <-> {}): {}",
            link.id,
            link.range_a,
            link.range_b,
            link.status
        );
    } else if !done.result.is_empty() {
        outln!("{}", done.result);
    }
    for line in done.apply {
        outln!("  {line}");
    }
    Ok(())
}

fn add(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let rules = parse_rules(m.list("out"), m.list("in"), m.list("both"))?;
    let body = json!({
        "peerRangeID": m.str("to"), "rules": rules, "allowInTesting": m.bool("allow-in-testing"),
        "description": m.str("description"),
    });
    show(&ctx.post("/links", &body)?)
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let links: Vec<Link> = decode(&ctx.get("/links")?)?;
    let mut table = Table::new([
        "ID",
        "Ranges",
        "Status",
        "In testing mode",
        "Allowed traffic",
    ])
    .no_wrap();
    for link in links {
        let rules: Vec<String> = link
            .rules
            .iter()
            .map(|rule| rule.describe(&link.range_a, &link.range_b))
            .collect();
        let status = match (link.approved_a, link.approved_b) {
            (false, _) => format!("{} (needs {})", link.status, link.range_a),
            (_, false) => format!("{} (needs {})", link.status, link.range_b),
            _ => link.status,
        };
        let testing = if link.allow_in_testing {
            "allowed"
        } else {
            "blocked"
        };
        let ranges = format!("{} <-> {}", link.range_a, link.range_b);
        table.row([
            link.id,
            ranges,
            status,
            testing.to_owned(),
            rules.join("\n"),
        ]);
    }
    table.print();
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Probe {
    from: String,
    to: String,
    protocol: String,
    port: i64,
    expected: String,
    got: String,
    ok: bool,
    note: String,
}

fn probe_table(probes: Vec<Probe>) -> Table {
    let mut table =
        Table::new(["Result", "From", "To", "What", "Expected", "Got", "Note"]).no_wrap();
    for probe in probes {
        let result = match probe.ok {
            _ if probe.got == "untested" => "skip",
            true => "ok",
            false => "FAIL",
        };
        let what = if probe.port > 0 {
            format!("{}/{}", probe.protocol, probe.port)
        } else {
            probe.protocol
        };
        table.row([
            result.to_owned(),
            probe.from,
            probe.to,
            what,
            probe.expected,
            probe.got,
            probe.note,
        ]);
    }
    table
}

fn test(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Tested {
        probes: Vec<Probe>,
        failed: i64,
    }
    let tested: Tested =
        decode(&ctx.post(&format!("/links/{}/test", escape(&m.args[0])), &json!({}))?)?;
    probe_table(tested.probes).print();
    if tested.failed > 0 {
        outln!("{} check(s) failed", tested.failed);
        return Err(Exit(1).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let list = |texts: &[&str]| {
            texts
                .iter()
                .map(|&text| text.to_owned())
                .collect::<Vec<_>>()
        };
        let rule = |from: &str, src: &str, dst: &str, protocol: &str, ports: &str| Rule {
            from: from.into(),
            vlan_src: src.into(),
            vlan_dst: dst.into(),
            protocol: protocol.into(),
            ports: ports.into(),
        };
        let got = parse_rules(
            &list(&["10:20:TCP:22,8000-8100"]),
            &list(&["all:10:icmp"]),
            &list(&["30:30"]),
        )
        .unwrap();
        let want = [
            rule("a", "10", "20", "tcp", "22,8000-8100"),
            rule("b", "all", "10", "icmp", ""),
            rule("a", "30", "30", "all", ""),
            rule("b", "30", "30", "all", ""),
        ];
        assert_eq!(got, want);
        assert!(parse_rules(&[], &[], &[]).is_err());
        for bad in ["10", ":20", "10:", ""] {
            assert!(parse_rules(&list(&[bad]), &[], &[]).is_err(), "{bad}");
        }
        assert_eq!(
            rule("b", "all", "20", "tcp", "22").describe("RA", "RB"),
            "RB any VLAN -> RA VLAN 20: tcp/22"
        );
    }

    #[test]
    fn probes() {
        let body = br#"[{"from":"a","to":"b","protocol":"tcp","port":22,"expected":"open","got":"open","ok":true},
            {"from":"b","to":"a","protocol":"icmp","expected":"blocked","got":"open"},
            {"from":"a","to":"VLAN 9","protocol":"udp","expected":"open","got":"untested"}]"#;
        let table = probe_table(decode(body).unwrap()).render();
        for want in ["ok", "tcp/22", "FAIL", "skip"] {
            assert!(table.contains(want), "{want} in {table}");
        }
    }
}
