#!/usr/bin/env bash
# Installs Windows from one of our templates without Proxmox: same answer file, same drivers, same build
# steps (run by Packer), in a QEMU VM that is wired like the one Proxmox creates. Fits a 16 GB machine.
#
#   test/lab/windows_template.sh <template directory name> [work directory]
#
# Needs docker, /dev/kvm, about 14 GB of RAM (the ISO is kept in RAM) and 12 GB of disk (Windows 11: 16 GB). The VM disk is
# deleted afterwards; KEEP=1 keeps the VM running. It does not test what Proxmox does (ISO download by the
# server, conversion to a template).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
T="${1:?template directory name}"; DIR="lanista-server/packer/${T}"; [[ -f "${ROOT}/${DIR}/${T}.pkr.hcl" ]]
WORK="${2:-$(mktemp -d)}"; mkdir -p "${WORK}"; WORK="$(cd "${WORK}" && pwd)"
NAME=lanista-wintest
cleanup() { if [[ ${KEEP:-0} != 1 ]]; then docker rm -f "${NAME}" >/dev/null 2>&1 || true; rm -f "${WORK}/disk.qcow2" "${WORK}/win.iso"; fi; }
trap cleanup EXIT
docker run -d --name "${NAME}" --memory=13500m --memory-swap=13500m --device /dev/kvm --tmpfs /iso:size=8400m \
  -v "${ROOT}:/work:ro" -v "${WORK}:/disk" debian:13-slim sleep infinity >/dev/null
docker exec -i "${NAME}" env T="${T}" DIR="${DIR}" RAM="${VM_RAM:-4096}" bash -s <<'IN'
set -euo pipefail
say() { echo "[$(date +%H:%M:%S)] $*"; }
apt-get update -qq; DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends qemu-system-x86 qemu-utils ovmf genisoimage curl ca-certificates socat netcat-openbsd >/dev/null 2>&1
export CHECKPOINT_DISABLE=1 HOME=/root
P=/work/.tools/packer; D=/work/$DIR; cp -r "$D" /root/t; cd /root/t
default() { sed -n "/^variable \"$1\" {/,/^}/p" "$T.pkr.hcl" | sed -n 's/^ *default *= *"\(.*\)"$/\1/p'; }
# the answer file, rendered by Packer with the template's own logic
setup_key="$(sed -n 's/^ *setup_key *= *//p' "$T.pkr.hcl" | sed "s/var\.iso_file/\"$(default iso_file)\"/; s/var\.iso_checksum/\"$(default iso_checksum)\"/; s/var\.product_key/\"$(default product_key)\"/")"
mkdir -p /root/prov; cp iso/* /root/prov/
echo "templatefile(\"/root/t/Autounattend.xml.pkrtpl\", {image_key=\"$(default image_key)\", image_value=\"$(default image_value)\", product_key=(${setup_key})})" | $P console -config-type=hcl2 > /root/prov/Autounattend.xml
say "product key in the answer file: $(grep -c '<Key>.*-.*-' /root/prov/Autounattend.xml || true)"
genisoimage -quiet -o /root/prov.iso -V PROVISION -J -R /root/prov
get() { curl -fsSL --retry 3 -o "$2" "$1"; [[ "sha256:$(sha256sum "$2" | cut -d' ' -f1)" == "$3" ]] || { echo "checksum of $1 is wrong"; exit 1; }; }
virtio="$(grep -oE 'https://[^"]*virtio-win[^"]*iso' "$T.pkr.hcl")"; vsum="$(grep -B1 -F "$virtio" "$T.pkr.hcl" | grep -oE 'sha256:[0-9a-f]+')"
get_windows() { # the same way the server does it: an ESD file is turned into an ISO first
  if [[ -n "$(default windows_esd_url)" ]]; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends wimtools >/dev/null 2>&1
    bash /work/lanista-api/lanista_esd_to_iso.sh "$(default windows_esd_url)" "$(default windows_esd_sha256)" "$(default windows_esd_edition)" /disk/win.iso
    mv /disk/win.iso /iso/win.iso # leaves the disk space to the VM
  else get "$(default iso_url)" /iso/win.iso "$(default iso_checksum)"; fi
}
get_windows & a=$!; get "$virtio" /iso/virtio.iso "$vsum" & b=$!; wait $a; wait $b
say "ISOs downloaded and verified"
qemu-img create -q -f qcow2 /disk/disk.qcow2 "$(default vm_disk_size)"; cp /usr/share/OVMF/OVMF_VARS_4M.fd /root/vars.fd
qemu-system-x86_64 -machine pc,accel=kvm -cpu host,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_time -smp 4 -m "$RAM" -display none -vga std \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=/root/vars.fd \
  -drive file=/disk/disk.qcow2,if=none,id=hd0,format=qcow2,discard=unmap,detect-zeroes=unmap,cache=unsafe -device virtio-blk-pci,drive=hd0,bootindex=0 \
  -drive file=/iso/win.iso,if=none,id=cd0,media=cdrom,readonly=on -device ide-cd,bus=ide.0,drive=cd0,bootindex=1 \
  -device ahci,id=ahci -drive file=/root/prov.iso,if=none,id=cd3,media=cdrom,readonly=on -device ide-cd,bus=ahci.3,drive=cd3 \
  -drive file=/iso/virtio.iso,if=none,id=cd4,media=cdrom,readonly=on -device ide-cd,bus=ahci.4,drive=cd4 \
  -netdev user,id=n0,hostfwd=tcp:127.0.0.1:5986-:5986 -device virtio-net-pci,netdev=n0 -usb -device usb-tablet \
  -monitor unix:/root/mon,server,nowait -pidfile /root/pid -daemonize
( for _ in $(seq 50); do echo "sendkey ret"; sleep 1; done | socat - UNIX-CONNECT:/root/mon >/dev/null 2>&1 ) &
say "installing Windows"
ok=0; for i in $(seq 120); do
  sleep 15; printf "sendkey ctrl\nscreendump /root/screen.ppm\n" | socat - UNIX-CONNECT:/root/mon >/dev/null 2>&1 || { echo "the VM stopped"; exit 1; }
  [[ $(df -m --output=avail /disk | tail -1) -gt 2500 ]] || { echo "less than 2.5 GB of disk left: stopping"; kill "$(cat /root/pid)"; exit 1; }
  if curl -sk -m 5 -o /dev/null https://127.0.0.1:5986/wsman; then ok=1; break; fi
done
[[ $ok = 1 ]] || { cp /root/screen.ppm /disk/; echo "Windows did not come up within 30 minutes; see screen.ppm in the work directory"; exit 1; }
say "Windows is up, disk used: $(du -m /disk/disk.qcow2 | cut -f1) MB; running the template's build steps"
sleep 30
{ echo "variable \"product_key\" { default = \"$(default product_key)\" }"
  echo 'source "null" "t" {
  communicator = "winrm"
  winrm_host = "127.0.0.1"
  winrm_username = "localuser"
  winrm_password = "password"
  winrm_use_ssl = true
  winrm_insecure = true
}'
  sed -n '/^build {/,$p' "$T.pkr.hcl" | sed 's/source\.proxmox-iso\.[a-z0-9-]*/source.null.t/'; } > steps.pkr.hcl
rm "$T.pkr.hcl"; $P build -color=false steps.pkr.hcl
say "all build steps passed"
IN
