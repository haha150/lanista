#!/usr/bin/env bash
# Prints what a deployed range looks like on its router, to compare it before and after an update.
#   deployed_range_state.sh <client> <range config or nothing>
set -u
R="$(qm list | awk '/router/ {print $1; exit}')"
r() { qm guest exec "$R" --timeout 30 -- bash -c "$1" | jq -r '."out-data" // empty'; }
echo "== rules"; r 'iptables-save | grep -v "^#" | sed "s/\[[0-9]*:[0-9]*\]//"'
echo "== saved rules"; r 'grep -v "^#" /etc/iptables/rules.v4 | sed "s/\[[0-9]*:[0-9]*\]//"'
echo "== units"; r 'systemctl list-unit-files --no-legend | grep -iE "lanista|adguard|dnsmasq|wg-quick|tailscale"; systemctl --failed --no-legend'
echo "== files"; r 'find / -xdev -iname "*lanista*" -not -path "/proc/*" 2>/dev/null'
echo "== network"; r 'ip -br a; ip route; ip6tables-save | grep -v "^#" | head -20'
