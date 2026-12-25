use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{in_minutes, router_wan_ip};
use std::thread;
use std::time::Duration;

/// `check_router_addresses`: root on a router takes addresses of others. Without the setting that works, with it the
/// host gets nothing from them, and what the range is allowed to do still works.
pub fn addresses(t: &T) {
    let admin = &suite(t, "addresses");
    let on_host = |script: &str| admin.host(in_minutes(3), &["bash", "-c", script]);
    const CONFIG: &str = "/opt/lanista/config.yml";
    // The value before the test: the last line counts
    let before = on_host(&format!(
        "grep ^check_router_addresses: {CONFIG} | tail -n1 || true"
    ))
    .or_fatal(t, "read the setting");
    let set = |line: &str| {
        let line = line.trim();
        let script = format!(
            "sed -i /^check_router_addresses:/d {CONFIG}; [ -z \"{line}\" ] || echo \"{line}\" >> {CONFIG}; sleep 8"
        );
        on_host(&script).map(drop)
    };
    let c = &test_user(t, admin, "E2EADDR");
    let r = &deploy_fixture(t, c, "vm-single-linux.yml");
    let vm = find(t, r, "-e2e-a");
    let router = router_wan_ip(r.range_number);
    let (foreign_range, fake_mac) = ("10.254.254.1", "192.0.2.98");
    // .200: the router of another range. .99: from the pool of dnsmasq, which a new router needs. .98: from that pool too,
    // but with another MAC address
    let take = format!(
        "wan=$(ip -o -4 addr show | awk '$4 ~ /^192\\.0\\.2\\./ {{print $2; exit}}')
         sysctl -qw net.ipv4.conf.all.arp_ignore=1
         for a in 192.0.2.200 192.0.2.99 {foreign_range}; do ip addr add $a/32 dev $wan; done
         ip link add link $wan fake0 type macvlan mode bridge; ip addr add {fake_mac}/32 dev fake0; ip link set fake0 up
         iptables -I INPUT -p icmp -j ACCEPT; iptables -I OUTPUT -p icmp -j ACCEPT
         sysctl -qw net.ipv4.conf.all.rp_filter=0 net.ipv4.conf.$wan.rp_filter=0 net.ipv4.conf.fake0.rp_filter=0"
    );
    let taken = router_shell(t, c, r, &take);
    if taken.exit_code != 0 {
        t.fatal(format!("the router did not take the addresses: {taken:?}"));
    }
    let undo_route = format!("ip route del {foreign_range} via {router} || true");
    let (cleaner, old) = (admin.clone(), before.trim().to_owned());
    t.cleanup(move |t| {
        let restore = format!(
            "{undo_route}; sed -i /^check_router_addresses:/d {CONFIG}; [ -z \"{old}\" ] || echo \"{old}\" >> {CONFIG}"
        );
        if let Err(e) = cleaner.host(in_minutes(1), &["bash", "-c", &restore]) {
            t.log(format!("the setting was not restored: {e}"));
        }
    });
    on_host(&format!("ip route add {foreign_range} via {router}")).or_fatal(t, "route");

    let answers = |address: &str| {
        let ask = format!("ip neigh flush to 192.0.2.0/24; ping -c3 -W1 -q {address}");
        on_host(&ask).is_ok()
    };
    for (setting, attack_works) in [("false", true), ("true", false)] {
        set(&format!("check_router_addresses: {setting}")).or_fatal(t, "setting");
        for (what, address, expected) in [
            ("its own address", router.as_str(), true),
            ("an address of dnsmasq", "192.0.2.99", true),
            ("the address of another router", "192.0.2.200", attack_works),
            ("an address of another range", foreign_range, attack_works),
            ("another MAC address", fake_mac, attack_works),
            ("its VM", vm.ip.as_str(), true),
        ] {
            if answers(address) != expected {
                t.fatal(format!(
                    "check_router_addresses {setting}: the router with {what} ({address}) should {}answer",
                    if expected { "" } else { "not " }
                ));
            }
            t.log(format!("setting {setting}: {what}: {expected}"));
        }
        if !internet_reachable(t, c, vm) {
            t.fatal(format!("no internet with the setting {setting}"));
        }
        thread::sleep(Duration::from_secs(1));
    }
}
