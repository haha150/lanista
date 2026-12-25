//! Tries the rules of a link from inside the VMs.
//!
//! Every rule is tried once from a running VM on its side. Directions that the link does not open are tried too, and
//! must fail.

use super::rules::LinkRule;
use super::{find_for_caller, read_link};
use crate::access::vms_for_range;
use crate::guest::{self, Exec};
use crate::http::{Answer, Ctx, fail, json};
use crate::models::RangeVm;
use http::StatusCode;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::json;
use std::net::Ipv4Addr;
use std::time::Duration;

/// One attempt to connect.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Probe {
    from: String,
    #[serde(skip)]
    from_vmid: i64,
    to: String,
    #[serde(rename = "toIP")]
    to_ip: String,
    protocol: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    /// `open` or `blocked`.
    expected: &'static str,
    /// `open`, `closed` or `untested`; empty before the test.
    got: &'static str,
    ok: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    note: String,
}

/// A VM that a probe can start from or go to.
struct ProbeVm {
    name: String,
    ip: Ipv4Addr,
    vmid: i64,
}

fn probe_vms(vms: &[RangeVm], range_number: i64) -> Vec<ProbeVm> {
    let usable = |v: &RangeVm| {
        let ip: Ipv4Addr = v.ip().parse().ok()?;
        let [ten, range, ..] = ip.octets();
        let in_range = ten == 10 && i64::from(range) == range_number;
        (in_range && v.powered_on() && !v.is_router()).then(|| ProbeVm {
            name: v.name().into(),
            ip,
            vmid: v.proxmox_id(),
        })
    };
    vms.iter().filter_map(usable).collect()
}

fn pick<'a>(vms: &'a [ProbeVm], vlan: &str) -> Option<&'a ProbeVm> {
    vms.iter()
        .find(|v| vlan == "all" || v.ip.octets()[2].to_string() == vlan)
}

/// Decides what to try. `a` and `b` are the running VMs of both ranges.
fn plan(rules: &[LinkRule], a: &[ProbeVm], b: &[ProbeVm]) -> Vec<Probe> {
    let sides = |from: &str| if from == "b" { (b, a) } else { (a, b) };
    let mut probes: Vec<Probe> = rules
        .iter()
        .map(|r| {
            let (from, to) = sides(&r.from);
            let (from, to) = (pick(from, &r.vlan_src), pick(to, &r.vlan_dst));
            let tcp_or_udp = r.protocol == "tcp" || r.protocol == "udp";
            let mut p = Probe {
                from: from.map_or(format!("VLAN {}", r.vlan_src), |v| v.name.clone()),
                from_vmid: from.map_or(0, |v| v.vmid),
                to: to.map_or(format!("VLAN {}", r.vlan_dst), |v| v.name.clone()),
                to_ip: to.map_or(String::new(), |v| v.ip.to_string()),
                protocol: r.protocol.clone(),
                port: tcp_or_udp.then(|| {
                    let first = r.ports.split([',', ':', '-']).next();
                    first.and_then(|p| p.parse().ok()).unwrap_or(22)
                }),
                expected: "open",
                ..Probe::default()
            };
            if from.is_none() || to.is_none() {
                p.got = "untested";
                p.note = "no running VM on that side to test with".into();
            } else if r.protocol == "udp" {
                p.got = "untested";
                p.note = "UDP gives no reliable answer to a probe".into();
            } else if !tcp_or_udp {
                p.protocol = "icmp".into();
            }
            p
        })
        .collect();
    for side in ["a", "b"] {
        let (from, to) = sides(side);
        if let (false, Some(from), Some(to)) = (
            rules.iter().any(|r| r.from == side),
            from.first(),
            to.first(),
        ) {
            probes.push(Probe {
                from: from.name.clone(),
                from_vmid: from.vmid,
                to: to.name.clone(),
                to_ip: to.ip.to_string(),
                protocol: "icmp".into(),
                expected: "blocked",
                ..Probe::default()
            });
        }
    }
    probes
}

/// A command that ends with 0 when the other side answers.
fn command(p: &Probe, windows: bool) -> Vec<String> {
    let (ip, tcp) = (&p.to_ip, p.port.filter(|_| p.protocol == "tcp"));
    let words = |start: &[&str], script: String| {
        let mut words: Vec<String> = start.iter().map(|&w| w.into()).collect();
        words.push(script);
        words
    };
    if windows {
        let script = match tcp {
            Some(port) => format!(
                "$c = New-Object Net.Sockets.TcpClient; try {{ if ($c.ConnectAsync('{ip}', {port}).Wait(4000)) {{ exit 0 }} }} catch {{}}; exit 1"
            ),
            None => format!(
                "if (Test-Connection -ComputerName {ip} -Count 2 -Quiet) {{ exit 0 }} else {{ exit 1 }}"
            ),
        };
        let start = [
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
        ];
        return words(&start, script);
    }
    // Through sh, which Windows does not have: ping and timeout exist there too, with other meanings
    let script = match tcp {
        Some(port) => format!("timeout 4 bash -c '</dev/tcp/{ip}/{port}'"),
        None => format!("ping -n -c 2 -W 2 {ip}"),
    };
    words(&["sh", "-c"], script)
}

fn run(p: &mut Probe, exec: Exec, retry_after: Duration) {
    if !p.got.is_empty() {
        return;
    }
    let run = |windows: bool, seconds: u64| {
        let command = command(p, windows);
        let command: Vec<&str> = command.iter().map(String::as_str).collect();
        exec(p.from_vmid, &command, Duration::from_secs(seconds))
    };
    let mut result = run(false, 15).or_else(|e| run(true, 25).map_err(|_| e));
    for _ in 0..2 {
        if result.is_err() {
            // The guest agent sometimes loses a request
            std::thread::sleep(retry_after);
            result = run(false, 15).or_else(|e| run(true, 25).map_err(|_| e));
        }
    }
    let open = match result {
        Ok(r) => r.exit_code == 0,
        Err(e) => {
            p.got = "untested";
            p.note = format!("could not run a command in {}: {e:#}", p.from);
            return;
        }
    };
    p.got = if open { "open" } else { "closed" };
    p.ok = open == (p.expected == "open");
    if !p.ok && !open {
        p.note = match p.port {
            Some(port) => format!(
                "blocked, or nothing listens on port {port} of {}, or its own firewall refuses",
                p.to
            ),
            None => format!(
                "blocked, or {} does not answer ping (the Windows firewall drops it by default)",
                p.to
            ),
        };
    }
}

pub fn probe_range_link(ctx: &Ctx) -> Answer {
    let exec = |vmid, command: &[&str], max| guest::exec(ctx, vmid, command, max);
    probe(ctx, &exec, Duration::from_secs(2))
}

fn probe(ctx: &Ctx, exec: Exec, retry_after: Duration) -> Answer {
    let found = find_for_caller(ctx)?;
    let (a, b) = (&found.a, &found.b);
    let link = read_link(&found.link, a, b);
    if link.status != "active" {
        return Err(fail(
            StatusCode::CONFLICT,
            "this link is not active yet: both sides must approve it",
        ));
    }
    let vms = |range| {
        vms_for_range(&ctx.app, range).map_err(|_| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "unable to read the VMs of the linked ranges",
            )
        })
    };
    let (vms_a, vms_b) = (vms(a)?, vms(b)?);
    let mut probes = plan(
        &link.rules,
        &probe_vms(&vms_a, a.range_number()),
        &probe_vms(&vms_b, b.range_number()),
    );
    // A link that is closed in testing mode must block everything
    if (a.testing_enabled() || b.testing_enabled()) && !link.allow_in_testing {
        probes.iter_mut().for_each(|p| p.expected = "blocked");
    }
    let queue = Mutex::new(probes.iter_mut());
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                loop {
                    let next = queue.lock().next();
                    match next {
                        Some(p) => run(p, exec, retry_after),
                        None => break,
                    }
                }
            });
        }
    });
    let failed = probes
        .iter()
        .filter(|p| !p.ok && p.got != "untested")
        .count();
    json(
        StatusCode::OK,
        &json!({"link": link, "probes": probes, "failed": failed}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::models::{RangeLink, Table};
    use crate::test_requests::call;
    use lanista_core::proxmox::ExecResult;
    use serde_json::Value;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};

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
    fn what_is_tried() {
        let vm = |name: &str, ip: [u8; 4], vmid| ProbeVm {
            name: name.into(),
            ip: ip.into(),
            vmid,
        };
        let a = [vm("a10", [10, 2, 10, 5], 1)];
        let b = [vm("b20", [10, 3, 20, 5], 2)];
        let rules = [
            rule("a", "10", "20", "tcp", "443,8000:8100"),
            rule("a", "all", "all", "all", ""),
            rule("a", "10", "99", "tcp", ""),
            rule("a", "10", "20", "udp", "53"),
        ];
        let got = plan(&rules, &a, &b);
        let open = |protocol: &str, port| Probe {
            from: "a10".into(),
            from_vmid: 1,
            to: "b20".into(),
            to_ip: "10.3.20.5".into(),
            protocol: protocol.into(),
            port,
            expected: "open",
            ..Probe::default()
        };
        let want = [
            open("tcp", Some(443)),
            open("icmp", None),
            Probe {
                to: "VLAN 99".into(),
                to_ip: String::new(),
                got: "untested",
                note: "no running VM on that side to test with".into(),
                ..open("tcp", Some(22))
            },
            Probe {
                got: "untested",
                note: "UDP gives no reliable answer to a probe".into(),
                ..open("udp", Some(53))
            },
            // The direction without a rule
            Probe {
                from: "b20".into(),
                from_vmid: 2,
                to: "a10".into(),
                to_ip: "10.2.10.5".into(),
                expected: "blocked",
                ..open("icmp", None)
            },
        ];
        assert_eq!(got, want);
        assert_eq!(
            command(&got[0], false),
            ["sh", "-c", "timeout 4 bash -c '</dev/tcp/10.3.20.5/443'"]
        );
        assert_eq!(
            command(&got[1], false),
            ["sh", "-c", "ping -n -c 2 -W 2 10.3.20.5"]
        );
        assert!(command(&got[0], true)[4].contains("ConnectAsync('10.3.20.5', 443).Wait(4000)"));
        assert!(command(&got[1], true)[4].contains("-ComputerName 10.3.20.5 -Count 2"));
    }

    #[test]
    fn a_link_is_tried() {
        let t = testing::app("");
        let (mut alice, key) = t.user("RA", 2, false);
        let mut a = crate::models::Range::find(&t.db, "rangeID", "RA")
            .unwrap()
            .unwrap();
        let b = t.range("RB", 3);
        alice.add_to("ranges", b.id());
        t.db.save(&mut alice).unwrap();
        for (name, range, vmid, ip) in [
            ("a-linux", &a, 101, "10.2.10.5"),
            ("b-win", &b, 201, "10.3.20.5"),
        ] {
            let mut vm = RangeVm::create();
            vm.set("name", name)
                .set("range", range.id())
                .set("proxmoxID", vmid);
            vm.set("ip", ip).set("poweredOn", true);
            t.db.save(&mut vm).unwrap();
        }
        let mut link = RangeLink::create();
        link.set("range_a", a.id()).set("range_b", b.id());
        link.set("approved_a", true).set("approved_b", true);
        link.set_json("rules", &[rule("a", "10", "20", "tcp", "22")]);
        t.db.save(&mut link).unwrap();
        let path = format!("/links/{}/test", link.id());

        let leak = AtomicBool::new(false);
        let hiccups = AtomicI32::new(2); // the agent loses the first requests: try again
        let exec = |vmid: i64, command: &[&str], _: Duration| {
            if vmid == 101 && hiccups.fetch_sub(1, SeqCst) > 0 {
                anyhow::bail!("no pid returned");
            }
            if vmid == 201 && command[0] == "sh" {
                anyhow::bail!("no such program"); // Windows
            }
            let blocked = vmid == 201 && !leak.load(SeqCst);
            let mut result = ExecResult::default();
            result.exit_code = blocked.into();
            Ok(result)
        };
        let run = || {
            call(&t, ("POST", &path), &key, Value::Null, |ctx| {
                probe(ctx, &exec, Duration::ZERO)
            })
        };
        let (code, m) = run();
        assert_eq!((code, &m["failed"]), (200, &json!(0)), "{m}");
        assert_eq!(m["probes"].as_array().unwrap().len(), 2);
        assert_eq!(m["probes"][0]["port"], 22);
        leak.store(true, SeqCst);
        assert_eq!(run().1["failed"], 1, "the closed direction answers");
        leak.store(false, SeqCst);
        // Everything must be blocked now, but a-linux still gets through
        a.set("testingEnabled", true);
        t.db.save(&mut a).unwrap();
        assert_eq!(run().1["failed"], 1);
        link.set("approved_b", false);
        t.db.save(&mut link).unwrap();
        assert_eq!(run().0, 409);
    }
}
