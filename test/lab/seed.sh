#!/usr/bin/env bash
# Manage seed VMs on the lab Proxmox host (PLAN.md §4.3). Run on the lab host as root, or set
# LAB_SSH=root@<lab-host> to run remotely.
#
#   seed.sh clone  <seed-vmid> <new-vmid> [name]   linked clone of a seed's "seed" snapshot, then start
#   seed.sh ip     <vmid>                          print the clone's IPv4 (via guest agent)
#   seed.sh destroy <vmid>                         stop and destroy a clone
#   seed.sh snapshot <vmid>                        (re)create the "seed" snapshot on a seed VM
#
# Seeds (create once, refresh nightly): seed-debian (clean Debian 13), seed-installed (Lanista
# installed + admin user), seed-templates (+ templates built), seed-range (+ small fixture range).
set -euo pipefail

run() { if [[ -n "${LAB_SSH:-}" ]]; then ssh -o BatchMode=yes "${LAB_SSH}" "$(printf '%q ' "$@")"; else "$@"; fi; }

cmd="${1:-}"; shift || true
case "${cmd}" in
  clone)
    seed="${1:?seed vmid}"; new="${2:?new vmid}"; name="${3:-lanista-test-${new}}"
    run qm clone "${seed}" "${new}" --name "${name}" --snapname seed 2>/dev/null || run qm clone "${seed}" "${new}" --name "${name}"
    run qm start "${new}"
    echo "${new}"
    ;;
  ip)
    vmid="${1:?vmid}"
    for _ in $(seq 60); do
      ip=$(run qm guest cmd "${vmid}" network-get-interfaces 2>/dev/null \
        | python3 -c 'import json,sys
for i in json.load(sys.stdin):
  if i.get("name")=="lo": continue
  for a in i.get("ip-addresses",[]):
    if a.get("ip-address-type")=="ipv4": print(a["ip-address"]); sys.exit()' || true)
      [[ -n "${ip}" ]] && { echo "${ip}"; exit 0; }
      sleep 5
    done
    echo "no IP for ${vmid}" >&2; exit 1
    ;;
  destroy)
    vmid="${1:?vmid}"
    run qm stop "${vmid}" --skiplock 1 || true
    run qm destroy "${vmid}" --purge 1 --destroy-unreferenced-disks 1
    ;;
  snapshot)
    vmid="${1:?vmid}"
    run qm delsnapshot "${vmid}" seed 2>/dev/null || true
    run qm snapshot "${vmid}" seed --description "Lanista test seed $(date -I)"
    ;;
  *)
    sed -n '2,13p' "$0"; exit 1 ;;
esac
