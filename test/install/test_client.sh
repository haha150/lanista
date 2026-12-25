#!/usr/bin/env bash
# Runs a client from `make release` on the system it is for (clients.yml): Linux built it, so nothing there shows
# whether macOS and Windows accept it. Usage: test/install/test_client.sh dist/lanista-client_macOS-arm64
set -euo pipefail
CLIENT="${1:?path to the client}"
chmod +x "${CLIENT}"
unset LANISTA_API_KEY

"${CLIENT}" --help | grep 'Lanista client' >/dev/null
echo "ok   it runs"

# Macs with an Apple processor refuse a program without a signature; the linker makes one without an identity
if [[ "$(uname -sm)" == "Darwin arm64" ]]; then
  codesign --verify --verbose "${CLIENT}"
  echo "ok   the signature is valid"
fi

# Linux build machines have no keyring service
if [[ "$(uname -s)" != Linux ]]; then
  URL=https://lanista-test.invalid:8080
  echo 'TEST.lanista-test' | "${CLIENT}" --url "${URL}" apikey
  out="$("${CLIENT}" --url "${URL}" --verbose version 2>&1 || true)"
  grep 'Got API key: TEST' <<<"${out}" >/dev/null || { echo "${out}"; echo "FAIL the key is not in the keyring"; exit 1; }
  echo "ok   the system's keyring keeps the API key"
fi

# From GitHub, so this also checks the certificates that the system trusts, and replacing a running program
COPY="$(dirname "${CLIENT}")/copy.exe"
cp "${CLIENT}" "${COPY}"
if ! out="$("${COPY}" update client --force 2>&1)"; then
  echo "${out}"
  # Before the first release there is nothing to update to
  grep 'no releases found' <<<"${out}" >/dev/null && { echo "skip it updates itself: no release yet"; exit 0; }
  exit 1
fi
tag="$(tr -d '\r' <<<"${out}" | sed -nE 's/.*Updated .* to (v[0-9][^ ]*)$/\1/p')"
[[ -n "${tag}" ]] || { echo "${out}"; echo "FAIL no version in the output"; exit 1; }
"${COPY}" --help | grep -F "Lanista client ${tag}" >/dev/null
echo "ok   it updates itself to ${tag}"
