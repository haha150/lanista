#!/usr/bin/env bash
# L1 test for install.sh: serve a fake GitHub API + release assets from a local HTTP server,
# run the installer non-interactively into a temp prefix, and check the result.
# Usage: bash test/install/test_install_script.sh   (needs dist/lanista from `make build-client`)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
CLIENT="${ROOT}/dist/lanista"
[[ -x "${CLIENT}" ]] || { echo "missing ${CLIENT}; run 'make build-client' first"; exit 1; }

WORK="$(mktemp -d)"
cleanup() { [[ -n "${SERVER_PID:-}" ]] && kill "${SERVER_PID}" 2>/dev/null || true; rm -rf "${WORK}"; }
trap cleanup EXIT

TAG="v0.0.0-test"
REPO="example/lanista"
SITE="${WORK}/site"
OS="linux"
case "$(uname -m)" in x86_64|amd64) ARCH=amd64;; aarch64|arm64) ARCH=arm64;; *) ARCH=unknown;; esac

mkdir -p "${SITE}/repos/${REPO}" "${SITE}/${REPO}/releases/download/${TAG}"
# Fake GitHub API: test releases first (must be skipped), then the real one
cat > "${SITE}/repos/${REPO}/releases" <<JSON
[{"tag_name": "v9.9.9-rc1"}, {"tag_name": "v9.9.9-beta1"}, {"tag_name": "${TAG}"}]
JSON
cp "${SITE}/repos/${REPO}/releases" "${SITE}/repos/${REPO}/releases?per_page=30" 2>/dev/null || true
ASSETS="${SITE}/${REPO}/releases/download/${TAG}"
cp "${CLIENT}" "${ASSETS}/lanista-client_${OS}-${ARCH}"
(cd "${ASSETS}" && sha256sum "lanista-client_${OS}-${ARCH}" > "lanista_${TAG}_checksums.txt")
# Another file whose name starts the same, as that of linux-arm64 starts with that of linux-arm
echo "$(printf '0%.0s' {1..64})  lanista-client_${OS}-${ARCH}-other" >> "${ASSETS}/lanista_${TAG}_checksums.txt"

PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
# Query strings are ignored by http.server's file lookup, so /releases?per_page=30 serves /releases
(cd "${SITE}" && exec python3 -m http.server "${PORT}" --bind 127.0.0.1 >/dev/null 2>&1) &
SERVER_PID=$!
for _ in $(seq 50); do curl -fs "http://127.0.0.1:${PORT}/repos/${REPO}/releases" >/dev/null && break; sleep 0.1; done

pass=0; fail=0
check() { if eval "$2"; then echo "ok   $1"; pass=$((pass+1)); else echo "FAIL $1"; fail=$((fail+1)); fi; }

run_installer() {
  LANISTA_REPO="${REPO}" LANISTA_API_BASE="http://127.0.0.1:${PORT}" LANISTA_DOWNLOAD_BASE="http://127.0.0.1:${PORT}" \
  LANISTA_NONINTERACTIVE=1 "$@" bash "${ROOT}/install.sh" -p "${PREFIX}" > "${WORK}/out.log" 2>&1
}

# 1. Happy path: latest release
PREFIX="${WORK}/bin"; mkdir -p "${PREFIX}"
run_installer env && rc=0 || rc=$?
check "installer exits 0" "[[ ${rc} -eq 0 ]]"
check "picks the latest tag that is not a test release" "grep -q 'Installed lanista-client_${OS}-${ARCH}' '${WORK}/out.log'"
check "installs lanista" "[[ -x '${PREFIX}/lanista' ]]"
check "lanista runs and is the Lanista client" "'${PREFIX}/lanista' --help | grep 'Lanista client' >/dev/null"
check "installs a file, not a symlink" "[[ ! -L '${PREFIX}/lanista' ]]"
check "skips prompts when non-interactive" "grep -q 'LANISTA_NONINTERACTIVE=1' '${WORK}/out.log'"

# Bash completion for root is added to .bashrc; what was there stays
printf 'alias mine=ls\n' > "${WORK}/bashrc"
sed -n '/^add_completions_to() {/,/^}/p' "${ROOT}/install.sh" > "${WORK}/completions.sh"
echo 'add_completions_to "$1"' >> "${WORK}/completions.sh"
bash "${WORK}/completions.sh" "${WORK}/bashrc" || true
check "adds bash completion and keeps the .bashrc" "grep -qx 'alias mine=ls' '${WORK}/bashrc' && grep -q bash_completion '${WORK}/bashrc'"

# The Mac's shell is zsh, but people start the script with bash. The hint is only there until the .zshrc has the folder
{ echo 'set -eu; print_message() { echo "$1"; }; lanista() { echo "#compdef lanista"; }'
  sed -n '/^install_completions() {/,/^}/p' "${ROOT}/install.sh"; echo install_completions; } > "${WORK}/zsh.sh"
mkdir "${WORK}/mac"
zsh_completions() { env -u XDG_CONFIG_HOME -u ZDOTDIR SHELL=/bin/zsh HOME="${WORK}/mac" bash "${WORK}/zsh.sh" > "${WORK}/zsh.log" 2>&1; }
zsh_completions || true
check "installs zsh completion and says how to enable it" "grep -q compdef '${WORK}/mac/.config/zsh/completions/_lanista' && grep -q compinit '${WORK}/zsh.log'"
grep fpath "${WORK}/zsh.log" > "${WORK}/mac/.zshrc" || true
check "works again without the hint" "zsh_completions && ! grep -q compinit '${WORK}/zsh.log'"

# 2. Tampered binary must be rejected by the checksum check
PREFIX="${WORK}/bin2"; mkdir -p "${PREFIX}"
cp "${ASSETS}/lanista-client_${OS}-${ARCH}" "${WORK}/orig"
printf 'tampered' >> "${ASSETS}/lanista-client_${OS}-${ARCH}"
set +e; run_installer env; rc=$?; set -e
check "tampered binary fails checksum (exit != 0)" "[[ ${rc} -ne 0 ]]"
check "tampered binary is not installed" "[[ ! -e '${PREFIX}/lanista' ]]"
cp "${WORK}/orig" "${ASSETS}/lanista-client_${OS}-${ARCH}"

# 3. Explicit version that does not exist must fail cleanly
PREFIX="${WORK}/bin3"; mkdir -p "${PREFIX}"
set +e; run_installer env LANISTA_VERSION=v404; rc=$?; set -e
check "missing version fails (exit != 0)" "[[ ${rc} -ne 0 ]]"

# 4. An installed server gets the update and not a fresh install.
# The server is a stub, sudo is faked and the prompt is answered on a pseudo terminal.
if [[ "${ARCH}" == amd64 ]] && command -v script >/dev/null; then
  mkdir -p "${WORK}/fakebin" "${WORK}/data/bash-completion/completions"
  touch "${WORK}/data/bash-completion/completions/lanista"   # no question about completions
  printf '#!/bin/sh\nwhile [ "${1#-}" != "$1" ]; do shift; done # its own options\nexec "$@"\n' > "${WORK}/fakebin/sudo"; chmod +x "${WORK}/fakebin/sudo"
  printf '#!/bin/sh\necho "args: $*" > "%s/server.log"\n' "${WORK}" > "${ASSETS}/lanista-server"
  (cd "${ASSETS}" && sha256sum lanista-server >> "lanista_${TAG}_checksums.txt")
  PREFIX="${WORK}/bin6"; mkdir -p "${PREFIX}"

  run_with_server() { # $1 = folder that stands for / ; answers the prompt with y
    rm -f "${WORK}/server.log"
    printf 'y\n' | env PATH="${WORK}/fakebin:${PATH}" SHELL=/bin/sh HOME="${WORK}" XDG_DATA_HOME="${WORK}/data" \
      LANISTA_SERVER_ROOT="$1" LANISTA_REPO="${REPO}" LANISTA_API_BASE="http://127.0.0.1:${PORT}" \
      LANISTA_DOWNLOAD_BASE="http://127.0.0.1:${PORT}" LANISTA_NONINTERACTIVE=0 \
      timeout 60 script -qec "bash '${ROOT}/install.sh' -p '${PREFIX}'" /dev/null > "${WORK}/out.log" 2>&1
  }
  root="${WORK}/root-lanista"
  mkdir -p "${root}/opt/lanista" "${root}/etc/systemd/system"
  touch "${root}/opt/lanista/lanista-server" "${root}/etc/systemd/system/lanista.service" "${root}/etc/systemd/system/lanista-admin.service"
  set +e; run_with_server "${root}"; rc=$?; set -e
  check "finds the server" "[[ ${rc} -eq 0 ]] && grep 'already installed in ${root}/opt/lanista' '${WORK}/out.log' >/dev/null"
  check "updates the server" "[[ \$(cat '${WORK}/server.log') == 'args: --update' ]]"
  # A folder without services is not a server: stop, as before
  mkdir -p "${WORK}/root-empty/opt/lanista"
  set +e; run_with_server "${WORK}/root-empty"; rc=$?; set -e
  check "an /opt/lanista without services stops the script" "[[ ${rc} -ne 0 && ! -e '${WORK}/server.log' ]] && grep 'is not installed' '${WORK}/out.log' >/dev/null"
  # The installer was quit at its first question: only unpacked files, so install again
  left="${WORK}/root-quit/opt/lanista"
  mkdir -p "${WORK}/root-quit/etc"; printf 'ID=debian\nVERSION_ID="13"\n' > "${WORK}/root-quit/etc/os-release"
  mkdir -p "${left}"/{ansible,packer,install,previous-versions}; touch "${left}/lanista-server"
  set +e; run_with_server "${WORK}/root-quit"; rc=$?; set -e
  check "a cancelled install can be started again" "[[ ${rc} -eq 0 && \$(cat '${WORK}/server.log') == 'args: ' && ! -e '${left}' ]]"
  # Anything more than that is kept
  for extra in config.yml db/data.db install/install.log; do
    mkdir -p "${left}"/{ansible,packer,install,db}; touch "${left}/lanista-server" "${left}/${extra}"
    [[ "${extra}" == db/* ]] || rmdir "${left}/db"
    set +e; run_with_server "${WORK}/root-quit"; rc=$?; set -e
    check "a folder with ${extra} is kept" "[[ ${rc} -ne 0 && ! -e '${WORK}/server.log' && -e '${left}/${extra}' ]]"
    rm -r "${left}"
  done
else
  echo "skip server detection (needs amd64 and the 'script' command)"
fi

echo "${pass} passed, ${fail} failed"
[[ ${fail} -eq 0 ]]
