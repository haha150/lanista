#!/bin/bash
# Plays the scenario against one server program and writes what happened to OUTPUT_DIR. See README.md.
set -euo pipefail
if [ $# -ne 2 ]; then
  echo "usage: $0 SERVER_BINARY OUTPUT_DIR   (PARITY_ONLY=05,07 plays only these files, after 00 and 01)" >&2
  exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
server=$(realpath "$1")
[ -x "$server" ] || { echo "$1 is not a program" >&2; exit 2; }
if [ -e "$2" ] && [ -n "$(ls -A "$2")" ]; then
  echo "$2 is not empty: give a new directory for every run" >&2
  exit 2
fi
mkdir -p "$2"
out=$(realpath "$2")

image=lanista-parity:$(sha256sum "$here/Dockerfile" | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || docker build -t "$image" - < "$here/Dockerfile"

name=${PARITY_NAME:-lanista-parity-$$}
trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT
# No network at all: only localhost. NET_ADMIN is for the bridges of the ranges, inside the container.
docker run --rm --init --name "$name" --hostname pve --network "${PARITY_NETWORK:-none}" --cap-add NET_ADMIN --memory 2g --memory-swap 2g \
  -e PARITY_OWNER="$(id -u):$(id -g)" -e PARITY_ONLY="${PARITY_ONLY:-}" -e PARITY_SERVE="${PARITY_SERVE:-}" -e PYTHONDONTWRITEBYTECODE=1 \
  -v "$repo:/repo:ro" -v "$here:/parity/src:ro" -v "$server:/parity/server:ro" -v "$out:/parity/out" \
  "$image" python3 /parity/src/container/boot.py
if [ -z "${PARITY_ONLY:-}" ]; then
  python3 "$here/coverage.py" "$repo/crates/lanista-api/src/routes.rs" "$out"
fi
