#!/usr/bin/env bash
# L5: install Lanista on a clean Debian 12/13 VM and verify the result.
#
# Usage: LANISTA_INSTALL_HOST=root@<ip> bash test/lab/test_install.sh dist/lanista-server
#
# The VM must be a fresh Debian 12/13 with root SSH key access, >= 32 GB RAM and nested virtualization.
# Best practice: create it as a linked clone of the `seed-debian` snapshot (test/lab/seed.sh) so every
# run starts clean. LANISTA_INSTALL_VERIFY_ONLY=1 only waits for a running install and checks the result.
# The install reboots the machine twice; this script waits through that.
set -euo pipefail

BIN="${1:?path to lanista-server}"
HOST="${LANISTA_INSTALL_HOST:?set LANISTA_INSTALL_HOST=root@<ip>}"
TIMEOUT_MIN="${LANISTA_INSTALL_TIMEOUT_MIN:-120}"
SSH=(ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=10 -o ServerAliveInterval=15)
OUT="${OUT:-test/out}"; mkdir -p "${OUT}"

log() { echo "[$(date +%H:%M:%S)] $*"; }
pass=0; fail=0
check() { if "${SSH[@]}" "${HOST}" "$2" >/dev/null 2>&1; then log "ok   $1"; pass=$((pass+1)); else log "FAIL $1"; fail=$((fail+1)); fi; }

if [[ "${LANISTA_INSTALL_VERIFY_ONLY:-0}" != 1 ]]; then
log "Copying $(basename "${BIN}") to ${HOST}"
scp -o BatchMode=yes -o StrictHostKeyChecking=accept-new "${BIN}" "${HOST}:/root/lanista-server"

log "Starting non-interactive install"
# The installer reboots; an SSH disconnect (255) during kickoff is expected
set +e
"${SSH[@]}" "${HOST}" 'chmod +x /root/lanista-server; cd /root; setsid nohup ./lanista-server --no-prompt > /root/lanista-install-kickoff.log 2>&1 < /dev/null & exit 0'
set -e
fi

log "Waiting up to ${TIMEOUT_MIN} minutes for the install to finish"
deadline=$(( $(date +%s) + TIMEOUT_MIN * 60 ))
while :; do
  if [[ $(date +%s) -gt ${deadline} ]]; then
    log "Timed out; last install log lines:"
    "${SSH[@]}" "${HOST}" 'tail -n 50 /opt/lanista/install/install.log' || true
    exit 1
  fi
  status=$("${SSH[@]}" "${HOST}" 'if test -f /opt/lanista/install/.stage-3-complete && ! test -f /etc/systemd/system/lanista-install.service; then echo DONE; elif grep -Eq "(failed|unreachable)=[1-9]" /opt/lanista/install/install.log 2>/dev/null && ! systemctl is-active -q lanista-install; then echo FAILED; else echo RUNNING; fi' 2>/dev/null || echo REBOOTING)
  case "${status}" in
    DONE) log "Install finished"; break ;;
    FAILED) log "Install failed:"; "${SSH[@]}" "${HOST}" 'grep -B5 -A20 "fatal: \[\|FAILED!" /opt/lanista/install/install.log | tail -n 80'; exit 1 ;;
    *) sleep 30 ;;
  esac
done

"${SSH[@]}" "${HOST}" 'cat /opt/lanista/install/install.log' > "${OUT}/install.log" 2>/dev/null || true

log "Verifying"
# the services start after the installer's last step
for _ in $(seq 24); do
  "${SSH[@]}" "${HOST}" 'curl -sk -o /dev/null https://127.0.0.1:8080/api/v2/ && curl -sk -o /dev/null https://127.0.0.1:8081/api/v2/' 2>/dev/null && break
  sleep 5
done
check "proxmox is installed"            'command -v pveversion'
check "lanista (user API) service active"  'systemctl is-active -q lanista'
check "lanista-admin service active"       'systemctl is-active -q lanista-admin'
check "user API answers on :8080"        'curl -sk -o /dev/null -w "%{http_code}" https://127.0.0.1:8080/api/v2/ | grep -qE "^(200|401|404)$"'
# shellcheck disable=SC2016
check "admin API accepts the root key"   'curl -skf -H "X-API-KEY: $(cat /opt/lanista/install/root-api-key)" https://127.0.0.1:8081/api/v2/user | grep -q ROOT'
check "server reports a Lanista build"   '/opt/lanista/lanista-server --version'
check "services did not crash on the way"  '! journalctl -u lanista -u lanista-admin -o cat | grep -q "^panic"'
# shellcheck disable=SC2016
check "the server can save blueprints and sources" 'for d in blueprints sources; do test "$(stat -c %U /opt/lanista/$d)" = lanista || exit 1; done'
check "Packer is the last open source version" 'packer version | grep -qF v1.9.5'
# shellcheck disable=SC2016
check "Debian 13 has the newer Ansible next to 2.18" 'ansible --version | grep -qF "core 2.18" && { grep -q "^12" /etc/debian_version || { test -s /usr/local/lib/lanista/ansible/ready && su lanista -s /bin/sh -c "/usr/local/lib/lanista/ansible/bin/ansible --version" | grep -qF "core $(cat /usr/local/lib/lanista/ansible/ready)"; }; }'
check "Proxmox kernel is running"        'uname -r | grep -q pve'
check "NAT bridge exists"                'ip link show lanista || ip link show vmbr1000'
# shellcheck disable=SC2016
check "the server cannot go to sleep"    'for t in sleep suspend hibernate hybrid-sleep suspend-then-hibernate; do test "$(systemctl is-enabled $t.target)" = masked || exit 1; done'
check "WireGuard server configured"      'test -f /etc/wireguard/wg0.conf'

log "${pass} passed, ${fail} failed"
[[ ${fail} -eq 0 ]]
