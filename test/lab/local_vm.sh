#!/usr/bin/env bash
# A throwaway Proxmox lab on one machine: a clean Debian VM with nested KVM, inside a container.
#
#   test/lab/local_vm.sh up              start it (prints how to connect)
#   test/lab/local_vm.sh install <bin>   L5: install Lanista in it and check the result
#   test/lab/local_vm.sh ssh [cmd...]    run a command in the VM (or open a shell)
#   test/lab/local_vm.sh cp <file> <vm path>
#   test/lab/local_vm.sh start           boot it again, after its container was stopped (needs LAB_DISK_DIR)
#   test/lab/local_vm.sh down            remove everything
#
# Needs docker, /dev/kvm with nested virtualization, and genisoimage or mkisofs. By default the VM's disk
# lives in RAM, which is fast and leaves nothing behind. The container can never use more than LAB_MEM.
#
#   LAB_MEM=12g        limit for VM memory plus an in-memory disk (12g: enough for the installer only)
#   LAB_VM_MEM=3500    VM memory in MB. For Windows ranges use 24000 or more, with LAB_DISK_DIR.
#   LAB_CPUS=4
#   LAB_DEBIAN=13      Debian release to start from: 12 or 13
#   LAB_DISK_DIR=      keep the VM disk in this directory instead of RAM: needed for templates and ranges (30 GB free for
#                      a small Linux range, 200 GB for Windows)
#
# Small Linux templates fit with: lanista templates build -n debian-13-x64-server-template --var vm_memory=1024
set -euo pipefail

NAME="${LAB_NAME:-lanista-lab}"
MEM="${LAB_MEM:-12g}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DEBIAN="${LAB_DEBIAN:-13}"
case "${DEBIAN}" in 12) CODENAME=bookworm ;; 13) CODENAME=trixie ;; *) echo "LAB_DEBIAN must be 12 or 13"; exit 1 ;; esac
IMAGE_URL="https://cloud.debian.org/images/cloud/${CODENAME}/latest/debian-${DEBIAN}-genericcloud-amd64.qcow2"
SSH_OPTS="-o LogLevel=ERROR -o StrictHostKeyChecking=accept-new"

in_lab() { docker exec -i "${NAME}" "$@"; }

up() {
  [[ -e /dev/kvm ]] || { echo "no /dev/kvm on this machine"; exit 1; }
  grep -qE '^(Y|1)$' /sys/module/kvm_{intel,amd}/parameters/nested 2>/dev/null || { echo "nested virtualization is off"; exit 1; }
  if docker inspect "${NAME}" >/dev/null 2>&1; then echo "${NAME} exists already: use down first"; exit 1; fi
  local mkiso tmp disk
  mkiso="$(command -v genisoimage || command -v mkisofs)" || { echo "genisoimage or mkisofs is needed"; exit 1; }
  if [[ -n "${LAB_DISK_DIR:-}" ]]; then
    mkdir -p "${LAB_DISK_DIR}"; disk=(-v "$(cd "${LAB_DISK_DIR}" && pwd):/lab")
  else
    disk=(--tmpfs "/lab:exec,size=75%")
  fi
  docker run -d --name "${NAME}" --memory="${MEM}" --memory-swap="${MEM}" --device /dev/kvm "${disk[@]}" \
    -v "${ROOT}:/work:ro" debian:12-slim sleep infinity >/dev/null
  in_lab bash -c 'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
    qemu-system-x86 qemu-utils openssh-client curl ca-certificates jq >/dev/null 2>&1; apt-get clean; ssh-keygen -q -t ed25519 -N "" -f /root/.ssh/id_ed25519'
  tmp="$(mktemp -d)"
  printf '#cloud-config\ndisable_root: false\nssh_pwauth: false\nusers:\n  - name: root\n    ssh_authorized_keys: ["%s"]\n' \
    "$(in_lab cat /root/.ssh/id_ed25519.pub)" > "${tmp}/user-data"
  printf 'instance-id: lab\nlocal-hostname: lanista-lab\n' > "${tmp}/meta-data"
  "${mkiso}" -quiet -output "${tmp}/seed.iso" -volid cidata -joliet -rock "${tmp}/user-data" "${tmp}/meta-data"
  in_lab bash -c 'cat > /root/seed.iso' < "${tmp}/seed.iso"
  rm -rf "${tmp}"
  echo "downloading Debian ${DEBIAN}"
  in_lab bash -c "curl -fsSL -o /lab/disk.qcow2 '${IMAGE_URL}' && qemu-img resize -q /lab/disk.qcow2 200G"
  boot
}

boot() {
  docker exec -d "${NAME}" qemu-system-x86_64 -machine q35,accel=kvm -cpu host -smp "${LAB_CPUS:-4}" -m "${LAB_VM_MEM:-3500}" \
    -display none -serial file:/lab/serial.log \
    -drive file=/lab/disk.qcow2,if=virtio,format=qcow2,discard=unmap,detect-zeroes=unmap,cache=unsafe \
    -drive file=/root/seed.iso,if=virtio,format=raw,readonly=on \
    -netdev user,id=n0,hostfwd=tcp::22-:22,hostfwd=tcp::8080-:8080,hostfwd=tcp::8006-:8006,hostfwd=tcp::8480-:8480,hostfwd=tcp::443-:443,hostfwd=udp::51820-:51820 -device virtio-net-pci,netdev=n0
  for _ in $(seq 60); do
    if in_lab bash -c "ssh ${SSH_OPTS} -o ConnectTimeout=3 root@127.0.0.1 true" 2>/dev/null; then
      local ip; ip="$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "${NAME}")"
      echo "ready. After the install: Lanista https://${ip}:8080, Proxmox https://${ip}:8006"
      return
    fi
    sleep 3
  done
  echo "the VM did not come up; see /lab/serial.log in container ${NAME}"; exit 1
}

case "${1:-}" in
  up) up ;;
  start) docker start "${NAME}" >/dev/null; boot ;;
  install)
    bin="${2:?path to lanista-server}"
    docker cp -q "${bin}" "${NAME}:/root/lanista-server"
    in_lab env OUT=/root/out LANISTA_INSTALL_HOST=root@127.0.0.1 bash /work/test/lab/test_install.sh /root/lanista-server ;;
  ssh) shift; if [[ $# -eq 0 ]]; then docker exec -it "${NAME}" ssh root@127.0.0.1; else in_lab ssh -o LogLevel=ERROR root@127.0.0.1 "$@"; fi ;;
  cp) in_lab ssh -o LogLevel=ERROR root@127.0.0.1 "cat > '${3:?target}'" < "${2:?file}" ;;
  down) docker rm -f "${NAME}" >/dev/null && echo removed ;;
  *) sed -n '2,23p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 1 ;;
esac
