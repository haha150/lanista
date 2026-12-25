#!/usr/bin/env bash
# Checks a connectivity matrix between lab VMs with real TCP connections.
# Usage: matrix.sh "<from> <to> <port> <yes|no>" ...     e.g. "a10 b20 22 yes"
# With PEER=1, "yes" probes also check that the target saw the client's own IP (no NAT).
set -uo pipefail
ip_of() { local n; case ${1:0:1} in a) n=2 ;; b) n=3 ;; c) n=4 ;; esac; echo "10.$n.${1:1}.10"; }
fail=0
for t in "$@"; do
  read -r from to port want <<<"$t"
  log=$(mktemp)
  ip netns exec "$to" timeout 6 nc -v -n -l "$port" </dev/null >/dev/null 2>"$log" & srv=$!
  for _ in $(seq 20); do ip netns exec "$to" ss -ltnH "sport = :$port" | grep -q . && break; sleep 0.1; done
  got=no
  ip netns exec "$from" timeout 2 bash -c "</dev/tcp/$(ip_of "$to")/$port" 2>/dev/null && got=yes
  sleep 0.1; pkill -P $srv 2>/dev/null; kill $srv 2>/dev/null; wait $srv 2>/dev/null
  note=""
  if [ "$got" = yes ] && ! grep -q "$(ip_of "$from")" "$log"; then note=" (source address was rewritten)"; got=nat; fi
  if [ "$got" = "$want" ]; then echo "ok   $from -> $to:$port $got"; else echo "FAIL $from -> $to:$port got=$got want=$want$note"; fail=1; fi
  rm -f "$log"
done
exit $fail
