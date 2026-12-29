#!/bin/bash
# The browser test without a server: Lanista runs in the container of test/parity, with a pretend Proxmox.
#   test/browser/local.sh SERVER_BINARY [TEST...]      the server must have the web UI inside
set -euo pipefail
cd "$(dirname "$0")/../.."
server=$1; shift
name=lanista-browser-$$
out=$(mktemp -d)
cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  wait || true
  docker network rm "$name" >/dev/null 2>&1 || true
  rm -rf "$out"
}
trap cleanup EXIT
docker network create --internal "$name" >/dev/null # reachable from this computer only, and without the internet
PARITY_NAME=$name PARITY_NETWORK=$name PARITY_SERVE=1 PARITY_ONLY=00 test/parity/run.sh "$server" "$out/run" >"$out/log" 2>&1 &
for _ in $(seq 180); do
  grep -q ' serving$' "$out/log" && break
  kill -0 $! 2>/dev/null || { cat "$out/log"; exit 1; }
  sleep 1
done
grep -q ' serving$' "$out/log" || { cat "$out/log"; exit 1; }
address=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$name")
LANISTA_API_KEY=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["key.admin"])' "$out/run/keys.json")
export LANISTA_API_KEY LANISTA_URL=https://$address:8080
"${PYTHON:-python3}" "${SCRIPT:-test/browser/test_webui.py}" "$@"
