#!/usr/bin/env bash
# L2 lab helper: ping 1.1.1.1 from a lab VM namespace and report which way the packets left the router.
# Usage: probe.sh <vm-netns>   prints "reply=<0|1> tunnel=<n> wan=<n>" (packets that reached `inet` per path)
set -uo pipefail
count() { ip netns exec inet iptables -w -L INPUT -v -x -n | awk -v c="$1" '$0 ~ "/\\* "c" \\*/" {print $1}'; }
t0=$(count via-tunnel); w0=$(count via-wan)
reply=0
ip netns exec "$1" ping -n -c 3 -i 0.3 -W 2 1.1.1.1 >/dev/null 2>&1 && reply=1
echo "reply=${reply} tunnel=$(( $(count via-tunnel) - t0 )) wan=$(( $(count via-wan) - w0 ))"
