#!/usr/bin/env bash
# A throwaway Proxmox cluster on one Proxmox server: three nodes and a storage server, all VMs with a network of their own.
# Run it as root on the Proxmox server, for example: ssh root@server 'bash -s up' < test/lab/cluster.sh
#
#   cluster.sh up                 make everything, and save it as the snapshot "clean" (about 20 minutes)
#   cluster.sh start              start it again, also after the server was restarted
#   cluster.sh stop               turn all VMs off
#   cluster.sh save [name]        snapshot of all VMs (default: clean)
#   cluster.sh back [name]        go back to it
#   cluster.sh ssh pve1 [cmd...]  run a command: pve1, pve2, pve3 or storage
#   cluster.sh down               remove everything
#
# Needs nested virtualization, 40 GB of free RAM and 100 GB of disk. It installs xorriso on the server and changes no settings: the bridge and the
# firewall rule are gone after a restart, and `start` makes them again.
set -euo pipefail

DIR="${LAB_DIR:-/var/lib/lanista-lab}"
STORAGE="${LAB_STORAGE:-local}" # for the disks of the VMs
BRIDGE=clab
NET=172.30.0
NODES=(pve1 pve2 pve3)
ALL=(storage "${NODES[@]}")
declare -A ID=([pve1]=9001 [pve2]=9002 [pve3]=9003 [storage]=9004)
declare -A IP=([pve1]=$NET.11 [pve2]=$NET.12 [pve3]=$NET.13 [storage]=$NET.10)
declare -A RAM=([pve1]=16384 [pve2]=12288 [pve3]=8192 [storage]=2048)
declare -A DISK=([pve1]=120 [pve2]=60 [pve3]=60 [storage]=300)
declare -A CPUS=([pve1]=8 [pve2]=6 [pve3]=4 [storage]=2)

say() { echo "[$(date +%T)] $*"; }
on() {
  local name="$1"; shift
  ssh -i "${DIR}/key" -o LogLevel=ERROR -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="${DIR}/known_hosts" \
    -o ConnectTimeout=5 "root@${IP[${name}]}" "$@"
}
mac() { printf 'BC:24:11:C1:00:%02X' "$((${ID[$1]} - 9000))"; }

# Only VMs that this script made: the others of the server have other names
exists() { [[ "$(qm config "${ID[$1]}" 2>/dev/null | sed -n 's/^name: //p')" == "lab-$1" ]]; }

wait_for() { # <seconds> <what> <command...>
  local end=$((SECONDS + $1)) what="$2"; shift 2
  until "$@" >/dev/null 2>&1; do
    if ((SECONDS > end)); then echo "gave up waiting for: ${what}"; exit 1; fi
    sleep 5
  done
}

network() {
  if [[ ! -d "/sys/class/net/${BRIDGE}" ]]; then
    ip link add "${BRIDGE}" type bridge
    ip addr add "${NET}.1/24" dev "${BRIDGE}"
    ip link set "${BRIDGE}" up
  fi
  local rule=(POSTROUTING -s "${NET}.0/24" ! -o "${BRIDGE}" -j MASQUERADE)
  iptables -t nat -C "${rule[@]}" 2>/dev/null || iptables -t nat -A "${rule[@]}"
}

# The installer of Proxmox with the answers for one node
node_iso() {
  local name="$1" iso="$2" tool="$3"
  cat >"${DIR}/${name}.toml" <<EOF
[global]
keyboard = "en-us"
country = "us"
fqdn = "${name}.lab.internal"
mailto = "root@lab.internal"
timezone = "UTC"
root-password = "$(cat "${DIR}/password")"
root-ssh-keys = ["$(cat "${DIR}/key.pub")"]

[network]
source = "from-answer"
cidr = "${IP[${name}]}/24"
gateway = "${NET}.1"
dns = "${LAB_DNS:-1.1.1.1}"
filter.ID_NET_NAME_MAC = "*$(mac "${name}" | tr -d : | tr '[:upper:]' '[:lower:]')"

[disk-setup]
filesystem = "ext4"
disk-list = ["sda"]
EOF
  "${tool}" validate-answer "${DIR}/${name}.toml"
  "${tool}" prepare-iso "${iso}" --fetch-from iso --answer-file "${DIR}/${name}.toml" --output "${DIR}/${name}.iso" --tmp "${DIR}"
}

vm() { # <name> <more arguments of qm create>
  local name="$1"; shift
  qm create "${ID[${name}]}" --name "lab-${name}" --memory "${RAM[${name}]}" --cores "${CPUS[${name}]}" --cpu host \
    --ostype l26 --scsihw virtio-scsi-single --net0 "virtio=$(mac "${name}"),bridge=${BRIDGE}" --onboot 0 "$@"
}

up() {
  [[ "$(cat /sys/module/kvm_{intel,amd}/parameters/nested 2>/dev/null)" =~ ^(Y|1) ]] || { echo "nested virtualization is off"; exit 1; }
  local name used
  for name in "${ALL[@]}"; do
    used="$(find /etc/pve/nodes -name "${ID[${name}]}.conf")"
    [[ -z "${used}" ]] || { echo "VM ${ID[${name}]} exists already"; exit 1; }
  done
  mkdir -p "${DIR}"; chmod 700 "${DIR}"; cd "${DIR}"
  command -v xorriso >/dev/null || apt-get install -y -q xorriso >/dev/null
  [[ -f key ]] || ssh-keygen -q -t ed25519 -N '' -C lanista-lab -f key
  [[ -f password ]] || head -c 24 /dev/urandom | base64 | tr -d '/+=' >password
  rm -f known_hosts
  network

  say "downloading Proxmox and Debian"
  local site=https://enterprise.proxmox.com/iso iso image=debian-13-genericcloud-amd64.qcow2
  iso="$(curl -fsS "${site}/" | grep -oE 'proxmox-ve_[0-9.]+-[0-9]+\.iso' | sort -uV | tail -1)"
  if [[ ! -f "${iso}" ]]; then
    curl -fsS -o "${iso}.part" "${site}/${iso}"
    [[ "$(curl -fsS "${site}/SHA256SUMS" | awk -v f="${iso}" '$2 == f {print $1}')" == "$(sha256sum "${iso}.part" | cut -d' ' -f1)" ]] \
      || { echo "wrong checksum: ${iso}"; exit 1; }
    mv "${iso}.part" "${iso}"
  fi
  [[ -f "${image}" ]] || { curl -fsSL -o "${image}.part" "https://cloud.debian.org/images/cloud/trixie/latest/${image}"; mv "${image}.part" "${image}"; }
  # Not installed on the server: only unpacked here
  if [[ ! -x tool/usr/bin/proxmox-auto-install-assistant ]]; then
    (mkdir -p deb && cd deb && chmod 755 . && apt-get download -q proxmox-auto-install-assistant >/dev/null)
    dpkg-deb -x deb/proxmox-auto-install-assistant_*.deb tool
  fi

  say "making the VMs"
  vm storage --serial0 socket --scsi0 "${STORAGE}:0,import-from=${DIR}/${image},format=qcow2,discard=on" --boot order=scsi0 \
    --ide2 "${STORAGE}:cloudinit" --ciuser root --sshkeys "${DIR}/key.pub" --ipconfig0 "ip=${IP[storage]}/24,gw=${NET}.1" \
    --nameserver "${LAB_DNS:-1.1.1.1}"
  qm resize "${ID[storage]}" scsi0 "${DISK[storage]}G"
  qm start "${ID[storage]}"
  for name in "${NODES[@]}"; do
    node_iso "${name}" "${DIR}/${iso}" "${DIR}/tool/usr/bin/proxmox-auto-install-assistant"
    vm "${name}" --scsi0 "${STORAGE}:${DISK[${name}]},format=qcow2,discard=on"
    # Its own CD-ROM drive, without a storage that has ISO files
    qm set "${ID[${name}]}" --boot order=scsi0 --args "-drive file=${DIR}/${name}.iso,if=none,id=setup,media=cdrom,readonly=on -device ide-cd,drive=setup,bootindex=200"
    qm start "${ID[${name}]}"
  done

  say "waiting for the installers"
  for name in "${ALL[@]}"; do wait_for 1500 "${name}" on "${name}" true; done
  for name in "${NODES[@]}"; do qm set "${ID[${name}]}" --delete args >/dev/null; done

  say "setting up the storage server"
  on storage 'cloud-init status --wait >/dev/null; export DEBIAN_FRONTEND=noninteractive; apt-get update -q >/dev/null
    apt-get install -y -q nfs-kernel-server >/dev/null; mkdir -p /srv/shared
    echo "/srv/shared '"${NET}"'.0/24(rw,sync,no_subtree_check,no_root_squash)" >/etc/exports; exportfs -ra'

  say "making the cluster"
  for name in "${NODES[@]}"; do
    on "${name}" 'cd /etc/apt/sources.list.d; for f in pve-enterprise.sources ceph.sources; do [ ! -f $f ] || echo "Enabled: false" >>$f; done
      printf "Types: deb\nURIs: http://download.proxmox.com/debian/pve\nSuites: trixie\nComponents: pve-no-subscription\nSigned-By: /usr/share/keyrings/proxmox-archive-keyring.gpg\n" >pve-no-subscription.sources
      cat >/etc/hosts' <<EOF
127.0.0.1 localhost.localdomain localhost
$(for n in "${NODES[@]}"; do echo "${IP[${n}]} ${n}.lab.internal ${n}"; done)
EOF
  done
  # The nodes must trust each other before they can join without a password
  for name in "${NODES[@]}"; do on "${name}" 'cat /root/.ssh/id_rsa.pub'; done >"${DIR}/node-keys"
  for name in "${NODES[@]}"; do on "${name}" 'cat >>/root/.ssh/authorized_keys' <"${DIR}/node-keys"; done
  on pve1 pvecm create lab
  wait_for 60 "the cluster" on pve1 'pvecm status | grep -q "Quorate: *Yes"'
  for name in pve2 pve3; do
    on "${name}" "ssh-keyscan -t ed25519,rsa ${IP[pve1]} >>/root/.ssh/known_hosts 2>/dev/null; pvecm add ${IP[pve1]} --use_ssh"
    wait_for 120 "${name} in the cluster" on "${name}" 'pvecm status | grep -q "Quorate: *Yes"'
    sleep 5
  done
  on pve1 "pvesm add nfs shared --server ${IP[storage]} --export /srv/shared --content images,iso,vztmpl,snippets"
  wait_for 60 "the shared storage" on pve3 'pvesm status --storage shared | grep -q active'
  on pve1 'pvecm nodes; pvesm status'
  save clean
  say "ready: cluster.sh ssh pve1"
}

each() { local name; for name in "$@"; do exists "${name}" || { echo "VM lab-${name} does not exist"; exit 1; }; done; }

start() {
  each "${ALL[@]}"; network
  local name
  for name in "${ALL[@]}"; do
    qm status "${ID[${name}]}" | grep running >/dev/null || qm start "${ID[${name}]}"
    [[ "${name}" != storage ]] || wait_for 180 storage on storage true
  done
  for name in "${NODES[@]}"; do wait_for 300 "${name}" on "${name}" true; done
  wait_for 180 "the cluster" on pve1 'pvecm status | grep -q "Quorate: *Yes" && pvesm status --storage shared | grep -q active'
}

stop() {
  each "${ALL[@]}"
  local name
  for name in "${NODES[@]}" storage; do # the storage last
    qm status "${ID[${name}]}" | grep stopped >/dev/null || qm shutdown "${ID[${name}]}" --timeout 180 --forceStop 1
  done
}

save() {
  local tag="${1:-clean}" name
  stop
  for name in "${ALL[@]}"; do
    qm delsnapshot "${ID[${name}]}" "${tag}" >/dev/null 2>&1 || true
    qm snapshot "${ID[${name}]}" "${tag}" >/dev/null
  done
  say "saved: ${tag}"
  start
}

back() {
  local tag="${1:-clean}" name
  each "${ALL[@]}"
  for name in "${ALL[@]}"; do
    qm listsnapshot "${ID[${name}]}" | grep -w "${tag}" >/dev/null || { echo "lab-${name} has no snapshot ${tag}"; exit 1; }
  done
  for name in "${ALL[@]}"; do qm stop "${ID[${name}]}" >/dev/null; qm rollback "${ID[${name}]}" "${tag}" >/dev/null; done
  start
  say "back at: ${tag}"
}

down() {
  local name
  for name in "${ALL[@]}"; do
    exists "${name}" || continue
    qm stop "${ID[${name}]}" >/dev/null 2>&1 || true
    qm destroy "${ID[${name}]}" --purge 1 --destroy-unreferenced-disks 1 >/dev/null
  done
  iptables -t nat -D POSTROUTING -s "${NET}.0/24" ! -o "${BRIDGE}" -j MASQUERADE 2>/dev/null || true
  ip link del "${BRIDGE}" 2>/dev/null || true
  [[ ! -f "${DIR}/key" ]] || rm -rf "${DIR}"
}

case "${1:-}" in
  up | start | stop | down) "$1" ;;
  save | back) "$@" ;;
  ssh) shift; on "$@" ;;
  *) sed -n '2,/^set -/p' "$0" 2>/dev/null | grep '^#'; exit 1 ;;
esac
