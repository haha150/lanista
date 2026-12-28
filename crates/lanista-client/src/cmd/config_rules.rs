//! `lanista range config rule`: the firewall rules in the range config.

use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value};

use crate::cli::{Args, Command, Flag, quote};
use crate::cmd::config_vm::{Config, FORCE, change_saved, read_saved, same, short_name, text};
use crate::outln;
use crate::table::Table;

const ORDER: &str = "When more than one rule fits, the one furthest down in the list wins.";

pub fn command() -> Command {
    Command::new("rule", "Show, add and remove the firewall rules of a range")
        .aliases(&["rules"])
        .long(format!(
            "Firewall rules for traffic between the range's networks, to the internet and to VPN users.\n\
             {ORDER} Traffic that no rule names follows\n\
             `lanista range config traffic`. Deploy only the rules with `lanista range deploy -t network`."
        ))
        .sub(
            Command::new("list", "Show the rules")
                .args(Args::None)
                .run(|ctx, _| {
                    let config = read_saved(ctx)?;
                    if ctx.json {
                        outln!("{}", serde_json::to_string(config.rules())?);
                        return Ok(());
                    }
                    if config.rules().is_empty() {
                        outln!("There are no firewall rules. Add one with `lanista range config rule add`.");
                        return Ok(());
                    }
                    let mut table = Table::new(["Name", "Action", "From", "To", "Protocol", "Ports"]);
                    for rule in config.rules() {
                        let action = match text(rule, "action").as_str() {
                            "ACCEPT" => "allow".to_owned(),
                            "REJECT" => "block".to_owned(),
                            "DROP" => "block silently".to_owned(),
                            other => other.to_owned(),
                        };
                        table.row([
                            text(rule, "name"),
                            action,
                            config.describe(rule, "src"),
                            config.describe(rule, "dst"),
                            text(rule, "protocol"),
                            text(rule, "ports"),
                        ]);
                    }
                    table.print();
                    outln!("{ORDER}");
                    Ok(())
                }),
        )
        .sub(
            Command::new("add <name>", "Add a rule")
                .long(format!(
                    "Adds a rule at the end of the list, or with --before further up. {ORDER}\n\n\
                     --from and --to take:\n  \
                     web01       a VM of the range config\n  \
                     10          a network\n  \
                     10.21       one address in network 10; 10.21-30 for several\n  \
                     all         all networks of the range\n  \
                     public      the internet, and everything else outside of the range\n  \
                     wireguard   people on the VPN"
                ))
                .example(
                    "  lanista range config rule add web --from 20 --to web01 --ports 80,443\n  \
                     lanista range config rule add no-internet --from 30 --to public --block",
                )
                .args(Args::Exact(1))
                .flags([
                    Flag::str("from", "where the traffic comes from").required(),
                    Flag::str("to", "where it goes").required(),
                    Flag::str(
                        "protocol",
                        "tcp, udp, icmp, sctp, … or all (default: tcp with --ports, else all)",
                    ),
                    Flag::str("ports", "80, 80,443 or 8000:8100 (default: all)"),
                    Flag::bool("block", "block the traffic instead of allowing it"),
                    Flag::str("before", "put it above this rule, which then wins over it"),
                    FORCE,
                ])
                .run(|ctx, m| {
                    change_saved(ctx, m, |ctx, config| {
                        let rule = NewRule {
                            name: &m.args[0],
                            from: m.str("from"),
                            to: m.str("to"),
                            protocol: m.str("protocol"),
                            ports: m.str("ports"),
                            block: m.bool("block"),
                            before: m.str("before"),
                        };
                        config.add_rule(&rule, || Ok(ctx.read_range()?.range_id))?;
                        Ok(format!("Added the rule {}.", m.args[0]))
                    })
                }),
        )
        .sub(
            Command::new("rm <name>", "Remove a rule")
                .aliases(&["remove", "delete"])
                .args(Args::Exact(1))
                .flags([FORCE])
                .run(|ctx, m| {
                    change_saved(ctx, m, |_, config| {
                        let at = config.find_rule(&m.args[0])?;
                        config.rules_mut()?.remove(at);
                        Ok(format!("Removed the rule {}.", m.args[0]))
                    })
                }),
        )
}

struct NewRule<'a> {
    name: &'a str,
    from: &'a str,
    to: &'a str,
    protocol: &'a str,
    ports: &'a str,
    block: bool,
    before: &'a str,
}

/// One side of a rule: a network or a word like `public`, and maybe the ends of addresses in it.
type Side = (Value, Option<Value>);

impl Config {
    fn rules(&self) -> &[Value] {
        let rules = self.values.get("network").and_then(|n| n.get("rules"));
        rules
            .and_then(Value::as_sequence)
            .map_or(&[], Vec::as_slice)
    }

    fn rules_mut(&mut self) -> Result<&mut Vec<Value>> {
        let rules = self
            .section("network")?
            .entry("rules".into())
            .or_insert(Value::Null);
        if rules.is_null() {
            *rules = Value::Sequence(vec![]);
        }
        rules
            .as_sequence_mut()
            .context("\"rules\" in the range config is not a list")
    }

    fn find_rule(&self, name: &str) -> Result<usize> {
        let mut rules = self.rules().iter();
        rules
            .position(|rule| same(&text(rule, "name"), name))
            .with_context(|| {
                format!("no rule {name}. See them with `lanista range config rule list`")
            })
    }

    fn add_rule(&mut self, new: &NewRule, range_id: impl Fn() -> Result<String>) -> Result<()> {
        if new.name.trim().is_empty() {
            bail!("a rule needs a name");
        }
        if self.find_rule(new.name).is_ok() {
            bail!("there is already a rule {}", new.name);
        }
        let from = self.side(new.from, &range_id)?;
        let to = self.side(new.to, &range_id)?;
        let ports = parse_ports(new.ports)?;
        let protocol = match (new.protocol.to_lowercase(), &ports) {
            (p, Value::String(all)) if p.is_empty() && all == "all" => "all".to_owned(),
            (p, _) if p.is_empty() => "tcp".to_owned(),
            (p, _) => p,
        };
        let with_ports = ["tcp", "udp", "sctp"];
        let others = ["all", "icmp", "ipv6-icmp", "udplite", "esp", "ah"];
        if !with_ports.contains(&protocol.as_str()) {
            if !others.contains(&protocol.as_str()) {
                bail!(
                    "unknown --protocol {}. Use tcp, udp, icmp, … or all",
                    quote(&protocol)
                );
            }
            if ports.as_str() != Some("all") {
                bail!("--ports works only with the protocols tcp, udp and sctp");
            }
        }
        let at = match new.before {
            "" => self.rules().len(),
            before => self.find_rule(before)?,
        };
        let mut rule = Mapping::new();
        rule.insert("name".into(), new.name.into());
        for (end, (vlan, octet)) in [("src", from), ("dst", to)] {
            rule.insert(format!("vlan_{end}").into(), vlan);
            if let Some(octet) = octet {
                rule.insert(format!("ip_last_octet_{end}").into(), octet);
            }
        }
        rule.insert("protocol".into(), protocol.into());
        rule.insert("ports".into(), ports);
        let action = if new.block { "REJECT" } else { "ACCEPT" };
        rule.insert("action".into(), action.into());
        self.rules_mut()?.insert(at, rule.into());
        Ok(())
    }

    /// Reads what --from and --to can be.
    fn side(&self, given: &str, range_id: impl Fn() -> Result<String>) -> Result<Side> {
        let word = given.to_lowercase();
        if ["all", "public", "wireguard"].contains(&word.as_str()) {
            return Ok((word.into(), None));
        }
        let (vlan, end) = given
            .split_once('.')
            .map_or((given, None), |(vlan, end)| (vlan, Some(end)));
        if let Ok(vlan) = vlan.parse::<i64>() {
            if !(2..=255).contains(&vlan) {
                bail!("a network is a number from 2 to 255, not {vlan}");
            }
            return Ok((vlan.into(), end.map(parse_ends).transpose()?));
        }
        let at = self.find(given, &range_id()?).with_context(|| {
            format!(
                "{} is no network, address, all, public or wireguard",
                quote(given)
            )
        })?;
        let vm = &self.vms()[at];
        match (number(vm, "vlan"), number(vm, "ip_last_octet")) {
            (Some(vlan), Some(ip)) => Ok((vlan.into(), Some(ip.into()))),
            _ => bail!("{given} has no fixed address in the range config"),
        }
    }

    /// One side of a rule for people: the name of the VM that has this address, or what the rule says.
    fn describe(&self, rule: &Value, end: &str) -> String {
        let vlan = text(rule, &format!("vlan_{end}"));
        let octet = text(rule, &format!("ip_last_octet_{end}"));
        if octet.is_empty() {
            return vlan;
        }
        let vm = self
            .vms()
            .iter()
            .find(|vm| text(vm, "vlan") == vlan && text(vm, "ip_last_octet") == octet);
        match vm {
            Some(vm) => format!("{} ({vlan}.{octet})", short_name(&text(vm, "vm_name"))),
            None => format!("{vlan}.{octet}"),
        }
    }

    /// The network and the end of the address of a VM.
    pub(super) fn address(&self, at: usize) -> Option<(i64, i64)> {
        let vm = self.vms().get(at)?;
        Some((number(vm, "vlan")?, number(vm, "ip_last_octet")?))
    }

    /// The names of the rules that name exactly this address. None if a VM has it: then they are for that one.
    pub(super) fn rules_of(&self, address: (i64, i64)) -> Vec<String> {
        if (0..self.vms().len()).any(|at| self.address(at) == Some(address)) {
            return vec![];
        }
        let rules = self.rules().iter();
        let rules = rules.filter(|rule| ENDS.iter().any(|end| names(rule, end, address)));
        rules.map(|rule| text(rule, "name")).collect()
    }

    /// Changes the rules that name exactly the old address of a VM, and returns their names.
    pub(super) fn follow(&mut self, old: (i64, i64), new: (i64, i64)) -> Result<Vec<String>> {
        let found = self.rules_of(old);
        if found.is_empty() {
            return Ok(found);
        }
        for rule in self.rules_mut()? {
            for end in ENDS {
                if names(rule, end, old) {
                    rule[format!("vlan_{end}")] = new.0.into();
                    rule[format!("ip_last_octet_{end}")] = new.1.into();
                }
            }
        }
        Ok(found)
    }
}

const ENDS: [&str; 2] = ["src", "dst"];

fn names(rule: &Value, end: &str, (vlan, ip): (i64, i64)) -> bool {
    number(rule, &format!("vlan_{end}")) == Some(vlan)
        && number(rule, &format!("ip_last_octet_{end}")) == Some(ip)
}

fn number(map: &Value, key: &str) -> Option<i64> {
    text(map, key).parse().ok()
}

/// `21` or `21-30`.
fn parse_ends(given: &str) -> Result<Value> {
    let number = |text: &str| match text.parse::<i64>() {
        Ok(n) if (1..=255).contains(&n) => Ok(n),
        _ => bail!(
            "the end of an address is 21 or 21-30, from 1 to 255, not {}",
            quote(given)
        ),
    };
    match given.split_once('-') {
        None => Ok(number(given)?.into()),
        Some((first, last)) => {
            let (first, last) = (number(first)?, number(last)?);
            if first > last {
                bail!("{given} starts after its end");
            }
            Ok(format!("{first}-{last}").into())
        }
    }
}

fn parse_ports(given: &str) -> Result<Value> {
    let given = given.replace(' ', "").to_lowercase();
    if given.is_empty() || given == "all" {
        return Ok("all".into());
    }
    for part in given.split(',') {
        let (first, last) = part.split_once(':').unwrap_or((part, part));
        match (first.parse::<u16>(), last.parse::<u16>()) {
            (Ok(first), Ok(last)) if first <= last => {}
            _ => bail!(
                "--ports needs 80, 80,443 or 8000:8100, not {}",
                quote(&given)
            ),
        }
    }
    Ok(given
        .parse::<i64>()
        .map_or_else(|_| given.into(), Value::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = r#"lanista:
  - vm_name: "{{ range_id }}-dc"
    vlan: 10
    ip_last_octet: 11
  - vm_name: "{{ range_id }}-web" # public
    vlan: 20
    ip_last_octet: 11
network:
  rules: # keep
    - {name: a, vlan_src: 10, vlan_dst: 20, protocol: tcp, ports: 80, action: ACCEPT}
    - name: b # mine
      vlan_src: 10
      ip_last_octet_src: 11
      vlan_dst: 20
      ip_last_octet_dst: 10-20
      protocol: all
      ports: all
      action: DROP
"#;

    const NEW: NewRule = NewRule {
        name: "new",
        from: "10",
        to: "20",
        protocol: "",
        ports: "",
        block: false,
        before: "",
    };

    fn added(text: &str, rule: NewRule) -> Result<String> {
        let mut config = Config::open(text)?;
        config.add_rule(&rule, || Ok("JD".to_owned()))?;
        config.text()
    }

    #[test]
    fn adds() {
        let text = added(
            OWN,
            NewRule {
                from: "wireguard",
                to: "JD-web",
                ports: "10:20",
                ..NEW
            },
        )
        .unwrap();
        let end = "    - name: new\n      vlan_src: wireguard\n      vlan_dst: 20\n      ip_last_octet_dst: 11\n      \
                   protocol: tcp\n      ports: '10:20'\n      action: ACCEPT\n";
        assert_eq!(text, format!("{OWN}{end}"));
        let text = added(
            OWN,
            NewRule {
                before: "B",
                from: "10.21-30",
                to: "Public",
                block: true,
                ..NEW
            },
        )
        .unwrap();
        let config = Config::open(&text).unwrap();
        assert_eq!(
            text_of(&config, 1),
            "new 10.21-30 public all all REJECT",
            "{text}"
        );
        assert!(text.contains("# keep") && text.contains("- name: b # mine"));
        for start in ["", "network:\n", "network:\n  rules: []\n"] {
            let text = added(
                start,
                NewRule {
                    ports: "80, 443",
                    protocol: "UDP",
                    ..NEW
                },
            )
            .unwrap();
            let config = Config::open(&text).unwrap();
            assert_eq!(text_of(&config, 0), "new 10 20 udp 80,443 ACCEPT", "{text}");
        }
        let text = added(
            "",
            NewRule {
                ports: "443",
                ..NEW
            },
        )
        .unwrap();
        assert!(text.contains("ports: 443\n"), "{text}");
    }

    fn text_of(config: &Config, at: usize) -> String {
        let rule = &config.rules()[at];
        let rest = ["protocol", "ports", "action"]
            .map(|key| text(rule, key))
            .join(" ");
        let [from, to] = ENDS.map(|end| config.describe(rule, end));
        format!("{} {from} {to} {rest}", text(rule, "name"))
    }

    #[test]
    fn refuses() {
        for (what, rule) in [
            ("a name that is taken", NewRule { name: "A", ..NEW }),
            ("no name", NewRule { name: " ", ..NEW }),
            (
                "an unknown VM",
                NewRule {
                    from: "nope",
                    ..NEW
                },
            ),
            ("nothing", NewRule { from: "", ..NEW }),
            ("a network that cannot be", NewRule { from: "1", ..NEW }),
            (
                "an address that cannot be",
                NewRule {
                    to: "10.256",
                    ..NEW
                },
            ),
            (
                "half a range of addresses",
                NewRule {
                    to: "10.20-",
                    ..NEW
                },
            ),
            (
                "a reversed range",
                NewRule {
                    to: "10.20-10",
                    ..NEW
                },
            ),
            (
                "ports that cannot be",
                NewRule {
                    ports: "70000",
                    ..NEW
                },
            ),
            (
                "ports without a number",
                NewRule {
                    ports: "80,",
                    ..NEW
                },
            ),
            (
                "ports of ICMP",
                NewRule {
                    ports: "80",
                    protocol: "icmp",
                    ..NEW
                },
            ),
            (
                "ports of everything",
                NewRule {
                    ports: "80",
                    protocol: "all",
                    ..NEW
                },
            ),
            (
                "an unknown protocol",
                NewRule {
                    protocol: "http",
                    ..NEW
                },
            ),
            ("before nothing", NewRule { before: "z", ..NEW }),
        ] {
            assert!(added(OWN, rule).is_err(), "{what}");
        }
    }

    #[test]
    fn rules_follow_a_vm() {
        let mut config = Config::open(OWN).unwrap();
        assert_eq!(text_of(&config, 1), "b dc (10.11) 20.10-20 all all DROP");
        assert!(
            config.follow((10, 11), (30, 5)).unwrap().is_empty(),
            "the VM is still there"
        );
        let vms = config.values["lanista"].as_sequence_mut().unwrap();
        vms[0]["vlan"] = 30.into();
        assert_eq!(config.rules_of((10, 11)), ["b"]);
        assert_eq!(config.follow((10, 11), (30, 11)).unwrap(), ["b"]);
        assert_eq!(text_of(&config, 1), "b dc (30.11) 20.10-20 all all DROP");
        assert!(config.follow((20, 11), (30, 12)).unwrap().is_empty());
        config.text().unwrap();
        config.rules_mut().unwrap().clear();
        assert!(config.text().unwrap().contains("rules: []"));
    }
}
