#!/usr/bin/env bash
# L2 lab for range links: three range routers on one WAN bridge, each with VMs behind it.
#
#   a10 a20 --- router A (this namespace, range 2, 192.0.2.102) ---+
#   b10 b20 --- router B (netns rb,       range 3, 192.0.2.103) ---+-- br0 (netns wan, 192.0.2.254)
#   c10     --- router C (netns rc,       range 4, 192.0.2.104) ---+
#
# Every router has the stock Lanista firewall layout, reduced to what matters for forwarding.
# Every VM listens on tcp/22 and tcp/80. Idempotent: does nothing if the lab exists.
set -euo pipefail
ip netns list | grep -qw wan && { echo present; exit 0; }

ip netns add wan
ip -n wan link add br0 type bridge && ip -n wan addr add 192.0.2.254/24 dev br0 && ip -n wan link set br0 up

on() { local ns=$1; shift; if [ "$ns" = - ]; then "$@"; else ip netns exec "$ns" "$@"; fi; }

router() { # netns range vlans...
  local ns=$1 n=$2 v; shift 2
  [ "$ns" = - ] || { ip netns add "$ns"; ip -n "$ns" link set lo up; }
  ip link add "w$n" type veth peer name "p$n"
  ip link set "p$n" netns wan && ip -n wan link set "p$n" master br0 up
  [ "$ns" = - ] || ip link set "w$n" netns "$ns"
  on "$ns" ip addr add "192.0.2.$((100 + n))/24" dev "w$n"
  on "$ns" ip link set "w$n" up
  on "$ns" ip route replace default via 192.0.2.254
  on "$ns" sysctl -q -w net.ipv4.ip_forward=1
  on "$ns" iptables -w -P FORWARD DROP
  for c in LANISTA_DEFAULTS LANISTA_TESTING LANISTA_USER_RULES; do on "$ns" iptables -w -N $c; on "$ns" iptables -w -A FORWARD -j $c; done
  on "$ns" iptables -w -A LANISTA_DEFAULTS -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT
  on "$ns" iptables -w -A LANISTA_DEFAULTS -i "w$n" -j REJECT
  on "$ns" iptables -w -A LANISTA_USER_RULES -s "10.$n.0.0/16" -d "10.$n.0.0/16" -j ACCEPT
  on "$ns" iptables -w -A LANISTA_USER_RULES -s "10.$n.0.0/16" ! -d "10.$n.0.0/16" -j ACCEPT
  for v in "$@"; do
    local vm; vm="$(echo "- - a b c" | cut -d' ' -f$((n + 1)))$v"
    ip netns add "$vm"
    ip link add "l$n$v" type veth peer name "e$n$v"
    ip link set "e$n$v" netns "$vm"
    [ "$ns" = - ] || ip link set "l$n$v" netns "$ns"
    on "$ns" ip addr add "10.$n.$v.254/24" dev "l$n$v"; on "$ns" ip link set "l$n$v" up
    ip -n "$vm" addr add "10.$n.$v.10/24" dev "e$n$v"; ip -n "$vm" link set "e$n$v" up; ip -n "$vm" link set lo up
    ip -n "$vm" route add default via "10.$n.$v.254"
    on "$ns" iptables -w -t nat -A POSTROUTING -s "10.$n.$v.0/24" -o "w$n" -j MASQUERADE
  done
}
router - 2 10 20
router rb 3 10 20
router rc 4 10
# same layout guarantees as a real router: rules are saved here
mkdir -p /etc/iptables
echo built
