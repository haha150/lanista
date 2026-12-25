use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::wireguard::{config_value, iptables_counter, render_placeholders};
use lanista_e2e::{Config, Probe, Vm, in_minutes, range_ip, router_wan_ip};
use serde_json::Value;

// What the suite makes on the Lanista host; all of it is removed at the end
const PEER_IF: &str = "lanista-e2e-wg"; // the other end of the outbound tunnel
const CLIENT_IF: &str = "lanista-e2e-cli"; // inbound client
const PEER_PORT: u16 = 51899;
const PROBE_PORT: u16 = 9; // TCP probe target on the peer address; closed, only the SYN counters matter
const PEER_IP: &str = "10.99.0.1";
const ROUTER_IP: &str = "10.99.0.2";
const TUNNEL_MARK: &str = "lanista-e2e-tunnel";
const WAN_MARK: &str = "lanista-e2e-wan";

/// Covers outbound WireGuard (VLAN egress through the tunnel, other VLANs untouched, testing mode, kill switch) and the
/// inbound WireGuard server (client configs through the CLI, a client reaches its allowed VLAN only), then checks that
/// removing both from the range config cleans the router up.
///
/// The outbound peer is a WireGuard interface on the Lanista host (192.0.2.254), so the suite needs no external VPN.
/// Egress is told apart with two iptables counters on the host: SYNs from the router's tunnel address on the peer
/// interface (tunnel) and SYNs from the router's WAN address (normal route).
pub fn wireguard(t: &T) {
    let c = &test_user(t, &suite(t, "wireguard"), "E2EWG");
    let n = get_range(t, c, &[]).range_number;
    deploy_fixture(t, c, "baseline-small-linux.yml"); // the peer has no internet, which setting up new VMs needs

    let (router_key, peer_key) = setup_outbound_peer(t, c, n);
    let config = std::fs::read_to_string(fixture("wireguard-outbound-inbound.yml"))
        .or_fatal(t, "read fixture");
    let endpoint = format!("192.0.2.254:{PEER_PORT}");
    let values = [
        ("ROUTER_PRIVATE_KEY", &*router_key),
        ("PEER_PUBLIC_KEY", &*peer_key),
        ("PEER_ENDPOINT", &*endpoint),
    ];
    let rendered = render_placeholders(&config, &values).or_fatal(t, "render fixture");
    let r = &deploy_config_file(t, c, &temp_file(t, "wireguard.yml", &rendered), &[]);
    let (a, b) = (find(t, r, "-e2e-a"), find(t, r, "-e2e-b"));

    t.run("router state", |t| {
        let script = "ip rule show; ip route show table 51; wg show outbound_wg; wg show inbound_wg; iptables -t mangle -S LANISTA_OUTBOUND_WG";
        let out = router_shell(t, c, r, script).out_data;
        must_contain(t, "router", &out, "fwmark 0x1 lookup");
        must_contain(t, "router", &out, "default dev outbound_wg");
        must_contain(t, "router", &out, "listening port: 51820");
        must_contain(t, "router", &out, &format!("-s 10.{n}.10.0/24 -j MARK"));
        if out.contains(&format!("-s 10.{n}.20.0/24")) {
            t.fatal(format!("VLAN 20 is marked for the tunnel:\n{out}"));
        }
    });

    t.run(
        "VLAN 10 egress uses the tunnel, VLAN 20 the normal route",
        |t| {
            let (tunnel, wan) = egress(t, c, a);
            if tunnel == 0 || wan != 0 {
                t.fatal(format!(
                    "VLAN 10: tunnel={tunnel} wan={wan}, want tunnel>0 wan=0"
                ));
            }
            let (tunnel, wan) = egress(t, c, b);
            if tunnel != 0 || wan == 0 {
                t.fatal(format!(
                    "VLAN 20: tunnel={tunnel} wan={wan}, want tunnel=0 wan>0"
                ));
            }
        },
    );

    t.run("testing mode blocks tunnel egress", |t| {
        start_testing(t, c, &[]);
        let sent = egress(t, c, a);
        if sent != (0, 0) {
            t.fatal(format!(
                "VLAN 10 left the range in testing mode: (tunnel, wan)={sent:?}"
            ));
        }
    });

    t.run("kill switch: tunnel down, no leak", |t| {
        let (c2, r2) = (c.clone(), r.clone());
        t.cleanup(move |t| {
            drop(router_shell(
                t,
                &c2,
                &r2,
                "systemctl start wg-quick@outbound_wg",
            ))
        });
        router_shell(t, c, r, "systemctl stop wg-quick@outbound_wg");
        let sent = egress(t, c, a);
        if sent != (0, 0) {
            t.fatal(format!(
                "VLAN 10 traffic left with the tunnel down: (tunnel, wan)={sent:?}"
            ));
        }
        if internet_reachable(t, c, a) {
            t.fatal("VLAN 10 reached the internet with the tunnel down");
        }
    });

    t.run("inbound client reaches its allowed VLAN only", |t| {
        let until = in_minutes(5);
        let list: Value = c.cli_json(until, &["range", "wireguard", "list"]).or_fatal(t, "range wireguard list");
        let clients = &list["result"]["clients"];
        if clients.as_array().map(Vec::len) != Some(2) {
            t.fatal(format!("want 2 clients, got {clients}"));
        }
        let answer: Value = c.cli_json(until, &["range", "wireguard", "config", "-c", "1"]).or_fatal(t, "range wireguard config");
        let config = answer["result"]["wireGuardConfig"].as_str().unwrap_or_default();
        let allowed_ips = config_value(config, "AllowedIPs");
        if allowed_ips != format!("10.254.254.1/32, 10.{n}.10.0/24") {
            t.fatal(format!("client AllowedIPs = {allowed_ips:?}"));
        }
        // Connect from the Lanista host straight to the router WAN address (no host port forward needed), routing
        // both VMs into the tunnel so the router has to enforce allowed_vlans.
        let (allowed, denied, router) = (range_ip(n, 10, 10), range_ip(n, 20, 20), router_wan_ip(n));
        let script = format!(
            r#"set -e
ip link del {CLIENT_IF} 2>/dev/null || true
ip link add {CLIENT_IF} type wireguard
wg set {CLIENT_IF} private-key <(echo "$1") peer "$2" endpoint {router}:51820 allowed-ips 10.254.254.1/32,{allowed}/32,{denied}/32
ip addr add "$3" dev {CLIENT_IF}
ip link set {CLIENT_IF} up
ip route add {allowed}/32 dev {CLIENT_IF} src 10.254.254.2
ip route add {denied}/32 dev {CLIENT_IF} src 10.254.254.2
set +e
for ip in {allowed} {denied}; do timeout 5 bash -c "</dev/tcp/$ip/22" 2>/dev/null && echo "$ip=ok" || echo "$ip=blocked"; done
ip link del {CLIENT_IF}"#
        );
        let [private, public, address] = ["PrivateKey", "PublicKey", "Address"].map(|key| config_value(config, key));
        let out = c.host(until, &["bash", "-c", &script, "wgclient", private, public, address]).or_fatal(t, "inbound client");
        must_contain(t, "inbound probe", &out, &format!("{allowed}=ok"));
        must_contain(t, "inbound probe", &out, &format!("{denied}=blocked"));
    });

    t.run("removing the config cleans up", |t| {
        let r = &deploy_config_file(t, c, &fixture("baseline-small-linux.yml"), &["-t", "network"]);
        let script = "ip link show outbound_wg 2>&1; ip link show inbound_wg 2>&1; ip rule show; iptables-save | grep -c LANISTA_ || true; ls /etc/wireguard";
        let out = router_shell(t, c, r, script).out_data;
        for bad in ["fwmark 0x1", "outbound_wg.conf", "inbound_wg.conf", "lanista-inbound"] {
            if out.contains(bad) {
                t.fatal(format!("{bad:?} left on the router:\n{out}"));
            }
        }
        if c.cli(in_minutes(5), &["range", "wireguard", "list"]).is_ok() {
            t.fatal("range wireguard list still returns clients after disabling inbound WireGuard");
        }
        let (tunnel, wan) = egress(t, c, a);
        if tunnel != 0 || wan == 0 {
            t.fatal(format!("VLAN 10 after cleanup: tunnel={tunnel} wan={wan}, want normal route"));
        }
    });
}

/// Creates the outbound tunnel peer and the egress counters on the Lanista host and returns (router private key, peer
/// public key). Everything is removed when the test ends.
fn setup_outbound_peer(t: &T, c: &Config, n: i32) -> (String, String) {
    let router = router_wan_ip(n);
    let tunnel_rule = format!(
        "-i {PEER_IF} -s {ROUTER_IP} -p tcp --dport {PROBE_PORT} -m comment --comment {TUNNEL_MARK}"
    );
    let wan_rule = format!(
        "-s {router} -d {PEER_IP} -p tcp --dport {PROBE_PORT} -m comment --comment {WAN_MARK}"
    );
    let peer_rule =
        format!("-p udp --dport {PEER_PORT} -m comment --comment {TUNNEL_MARK}-peer -j ACCEPT");
    let setup = format!(
        r#"set -e
ip link del {PEER_IF} 2>/dev/null || true
d=$(mktemp -d); umask 077
wg genkey > $d/peer.key; wg genkey > $d/router.key
ip link add {PEER_IF} type wireguard
wg set {PEER_IF} listen-port {PEER_PORT} private-key $d/peer.key peer "$(wg pubkey < $d/router.key)" allowed-ips {ROUTER_IP}/32
ip addr add {PEER_IP}/24 dev {PEER_IF}
ip link set {PEER_IF} up
iptables -I INPUT 1 {tunnel_rule}
iptables -I INPUT 1 {wan_rule}
iptables -I INPUT 1 {peer_rule}
echo "$(cat $d/router.key) $(wg pubkey < $d/peer.key)"
rm -rf $d"#
    );
    let cleanup = format!(
        "ip link del {PEER_IF} 2>/dev/null
ip link del {CLIENT_IF} 2>/dev/null
while iptables -D INPUT {tunnel_rule} 2>/dev/null; do :; done
while iptables -D INPUT {wan_rule} 2>/dev/null; do :; done
while iptables -D INPUT {peer_rule} 2>/dev/null; do :; done
true"
    );
    let host = c.clone();
    t.cleanup(move |t| {
        if let Err(e) = host.host(in_minutes(1), &["bash", "-c", &cleanup]) {
            t.log(format!("host cleanup: {e}"));
        }
    });
    let out = c
        .host(in_minutes(2), &["bash", "-c", &setup])
        .or_fatal(t, "host peer setup");
    match out.split_whitespace().collect::<Vec<_>>()[..] {
        [router_key, peer_key] => (router_key.into(), peer_key.into()),
        _ => t.fatal(format!("unexpected key output {out:?}")),
    }
}

/// Sends TCP SYNs from vm to the peer's tunnel address and returns how many arrived through the tunnel and through the
/// router's normal WAN route.
#[track_caller]
fn egress(t: &T, c: &Config, vm: &Vm) -> (i64, i64) {
    let read = || {
        let out = c
            .host(
                in_minutes(1),
                &["iptables", "-L", "INPUT", "-v", "-x", "-n"],
            )
            .or_fatal(t, "read counters");
        (
            iptables_counter(&out, TUNNEL_MARK).or_fatal(t, "tunnel"),
            iptables_counter(&out, WAN_MARK).or_fatal(t, "wan"),
        )
    };
    let probe = Probe::new("", PEER_IP, PROBE_PORT, false).command();
    let (tunnel, wan) = read();
    for _ in 0..3 {
        let sent = c.guest_exec(
            in_minutes(2),
            vm.proxmox_id,
            15,
            &probe.each_ref().map(String::as_str),
        );
        sent.or_fatal(t, &format!("probe from {}", vm.name));
    }
    let (tunnel_after, wan_after) = read();
    (tunnel_after - tunnel, wan_after - wan)
}
