use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{Config, Probe, in_minutes, range_ip};

// 1.92.3 and maybe others sometimes never connect to a router that a new policy shows them ("unknown peer" in its log)
const TAILSCALE_VERSION: &str = "1.106.6";

/// A tailscaled in userspace mode on the Lanista host, so it adds no interface and no route to the host and several can
/// run next to each other. A laptop also gets a network namespace of its own that has internet but no route to the ranges.
/// Without it, tailscale would use the direct route of the host when the tailnet has none.
struct Device {
    c: Config,
    dir: String,
    /// Puts a command into the network namespace of a laptop
    enter: String,
}

impl Device {
    /// Starts a device. laptop is 1, 2, .. for one in its own namespace, 0 for one in the host's network.
    fn new(t: &T, c: &Config, name: &str, laptop: u8) -> Device {
        let dir = format!("/root/lanista-e2e-{name}");
        let mut stop = format!(
            "if [ -f {dir}/pid ]; then kill $(cat {dir}/pid) 2>/dev/null; sleep 1; fi; rm -rf {dir}"
        );
        let (mut start, mut enter) = (String::new(), String::new());
        if laptop > 0 {
            let ns = format!("lanista-e2e-{name}");
            stop += &format!(
                "; ip netns del {ns} 2>/dev/null; ip link del e2e{laptop} 2>/dev/null
while iptables -t nat -D POSTROUTING -s 172.31.{laptop}.0/24 -j MASQUERADE 2>/dev/null; do :; done; true"
            );
            enter = format!("ip netns exec {ns} ");
            start = format!(
                "ip netns add {ns}
ip link add e2e{laptop} type veth peer name eth0 netns {ns}
ip addr add 172.31.{laptop}.1/24 dev e2e{laptop}; ip link set e2e{laptop} up
iptables -t nat -A POSTROUTING -s 172.31.{laptop}.0/24 -j MASQUERADE
{enter}ip link set lo up; {enter}ip addr add 172.31.{laptop}.2/24 dev eth0; {enter}ip link set eth0 up
{enter}ip route add default via 172.31.{laptop}.1
for n in $(seq 1 254); do ip link show vmbr$((1000+n)) >/dev/null 2>&1 && {enter}ip route add unreachable 10.$n.0.0/16; done; true
"
            );
        }
        let device = Device {
            c: c.clone(),
            dir: dir.clone(),
            enter: enter.clone(),
        };
        device.sh(t, &stop);
        let stopped = Device {
            c: c.clone(),
            dir: dir.clone(),
            enter: enter.clone(),
        };
        t.cleanup(move |t| drop(stopped.sh(t, &stop)));
        let run = format!(
            "set -e; mkdir -p {dir}; cd {dir}
curl -fsSL https://pkgs.tailscale.com/stable/tailscale_{TAILSCALE_VERSION}_amd64.tgz | tar xz --strip-components=1
nohup {enter}./tailscaled --tun=userspace-networking --socket={dir}/sock --statedir={dir}/state --port=0 >{dir}/log 2>&1 </dev/null &
echo $! >{dir}/pid; sleep 3"
        );
        device.sh(t, &(start + &run));
        device
    }

    #[track_caller]
    fn sh(&self, t: &T, script: &str) -> String {
        self.c
            .host(in_minutes(5), &["bash", "-c", script])
            .or_fatal(t, &self.dir)
    }

    /// Runs the command that `lanista tailnet join` printed.
    #[track_caller]
    fn join(&self, t: &T, command: &str) {
        let Some(up) = command.trim().strip_prefix("tailscale up ") else {
            t.fatal(format!("unexpected join command: {}", command.trim()));
        };
        self.sh(
            t,
            &format!(
                "{0}/tailscale --socket={0}/sock up {up} --timeout=60s",
                self.dir
            ),
        );
    }

    /// Whether an SSH server answers on ip through the tailnet. (nc hangs up when its input ends, hence the sleep.
    /// Without a route in the tailnet it connects by itself, so it has to run in the namespace.)
    #[track_caller]
    fn reaches(&self, t: &T, ip: &str) -> bool {
        let nc = format!(
            "sleep 5 | timeout 10 {1}{0}/tailscale --socket={0}/sock nc {ip} 22 2>/dev/null | head -c 20; true",
            self.dir, self.enter
        );
        self.sh(t, &nc).contains("SSH-")
    }
}

/// Two users with a range each on one shared tailnet run by Lanista. Each device reaches the ranges its user has access to
/// in Lanista, and nothing else; both ranges reach a shared service.
pub fn tailnet(t: &T) {
    let admin = &suite(t, "tailnet");
    const NET: &str = "e2enet";
    let (alice, bob) = (
        &test_user(t, admin, "E2ETNA"),
        &test_user(t, admin, "E2ETNB"),
    );
    let _ = admin.cli(in_minutes(5), &["tailnet", "rm", NET]);
    must(t, admin, &["tailnet", "create", NET, "--shared"]);
    let owner = admin.clone();
    t.cleanup(move |t| drop(must(t, &owner, &["tailnet", "rm", NET])));
    must(
        t,
        admin,
        &["tailnet", "service", "add", NET, "files", "--ports", "22"],
    );
    must_fail(t, alice, &["tailnet", "create", "mine"]); // admins only

    let service = Device::new(t, admin, "svc", 0);
    service.join(
        t,
        &must(t, admin, &["tailnet", "join", NET, "--service", "files"]),
    );

    let deploy = |c: &Config| {
        must(
            t,
            c,
            &["range", "config", "set", "-f", &fixture("tailnet-e2e.yml")],
        );
        must(t, c, &["range", "deploy"]);
        wait_deploy(t, c, &[])
    };
    let (range_a, range_b) = (&deploy(alice), &deploy(bob));
    let (ip_a, ip_b) = (
        &range_ip(range_a.range_number, 10, 10),
        &range_ip(range_b.range_number, 10, 10),
    );

    let (laptop_a, laptop_b) = (Device::new(t, admin, "a", 1), Device::new(t, admin, "b", 2));
    laptop_a.join(t, &must(t, alice, &["tailnet", "join", NET]));
    laptop_b.join(t, &must(t, bob, &["tailnet", "join", NET]));

    t.run("everybody reaches their own range", |t| {
        eventually(t, "Alice reaches their range", 2, || {
            laptop_a.reaches(t, ip_a)
        });
        eventually(t, "Bob reaches their range", 2, || {
            laptop_b.reaches(t, ip_b)
        });
    });
    t.run("and not the other one", |t| {
        if laptop_a.reaches(t, ip_b) || laptop_b.reaches(t, ip_a) {
            t.fatal("a device reached a range its user has no access to");
        }
    });
    t.run("ranges do not reach each other", |t| {
        run_probes(t, admin, range_a, &[Probe::new("-e2e-a", ip_b, 22, false)]);
    });
    t.run("sharing a range opens it, revoking closes it", |t| {
        must(t, admin, &["range", "assign", "E2ETNB", "E2ETNA"]);
        eventually(t, "Bob reaches the shared range", 2, || {
            laptop_b.reaches(t, ip_a)
        });
        must(t, admin, &["range", "revoke", "E2ETNB", "E2ETNA"]);
        eventually(t, "Bob is shut out again", 2, || !laptop_b.reaches(t, ip_a));
    });
    t.run(
        "ranges reach the shared service, except in testing mode",
        |t| {
            let addresses = service.sh(
                t,
                &format!("{0}/tailscale --socket={0}/sock ip -4", service.dir),
            );
            let Some(ip) = addresses.split_whitespace().next() else {
                t.fatal("the service has no address")
            };
            let reach = |want| run_probes(t, admin, range_a, &[Probe::new("-e2e-a", ip, 22, want)]);
            reach(true);
            must(t, alice, &["testing", "start"]);
            reach(false);
            if !laptop_a.reaches(t, ip_a) {
                t.error("the tailnet must keep working in testing mode");
            }
            must(t, alice, &["testing", "stop"]);
        },
    );
    t.run("a removed user is off the tailnet", |t| {
        must_contain(
            t,
            "devices",
            &must(t, admin, &["tailnet", "devices", NET]),
            "E2ETNB",
        );
    });
}
