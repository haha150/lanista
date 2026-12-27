#!/usr/bin/env bash
# Lab for the real firewall tasks: this namespace is the router of range 2, others play the rest. Idempotent.
#
#   vm10 10.2.10.10 --- v10 --+
#   vm20 10.2.20.20 --- v20 --+-- router --- wan0 192.0.2.102 --- net (every address outside of the range)
#
# Everything listens on the ports 22, 80, 3000, 8006 and 8082.
set -euo pipefail
ip netns list | grep -qw net && { echo present; exit 0; }

serve() { # command prefix of the namespace
  for port in 22 80 3000 8006 8082; do setsid "$@" python3 -m http.server --directory /var/empty "$port" >/dev/null 2>&1 </dev/null & done
}
mkdir -p /var/empty
sysctl -q -w net.ipv4.ip_forward=1
ip netns add net
ip link add wan0 type veth peer name eth0 netns net
ip addr add 192.0.2.102/24 dev wan0 && ip link set wan0 up
ip -n net link set lo up && ip -n net link set eth0 up
# host, cache, template build, router of range 3
for a in 254 2 60 103; do ip -n net addr add "192.0.2.$a/24" dev eth0; done
# host (WireGuard, local, public), WireGuard client, second cluster node, internet
for a in 198.51.100.1 192.168.50.10 203.0.113.10 198.51.100.7 192.168.50.11 1.1.1.1; do ip -n net addr add "$a/32" dev lo; done
ip -n net route add 10.2.0.0/16 via 192.0.2.102
ip route replace default via 192.0.2.254 dev wan0
for v in 10 20; do
  ip netns add "vm$v"
  ip link add "v$v" type veth peer name eth0 netns "vm$v"
  ip addr add "10.2.$v.254/24" dev "v$v" && ip link set "v$v" up
  ip -n "vm$v" addr add "10.2.$v.$v/24" dev eth0 && ip -n "vm$v" link set eth0 up && ip -n "vm$v" link set lo up
  ip -n "vm$v" route add default via "10.2.$v.254"
  iptables -w -t nat -A POSTROUTING -s "10.2.$v.0/24" ! -d 198.51.100.0/24 -o wan0 -j MASQUERADE
  serve ip netns exec "vm$v"
done
serve ip netns exec net
serve env
sleep 2
echo built
