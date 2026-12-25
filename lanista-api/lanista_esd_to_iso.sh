#!/usr/bin/env bash
# Makes a Windows installation ISO from an ESD file, the format Microsoft's Media Creation Tool downloads.
# Usage: esd_to_iso.sh <url> <sha256> <edition id, e.g. Professional> <output.iso>
# Works next to the output file and needs about 12 GB there. Needs curl, wimtools and genisoimage.
set -euo pipefail
url="$1"; sha256="$2"; edition="$3"; out="$4"
for tool in curl wimlib-imagex genisoimage; do
  command -v "${tool}" >/dev/null || { echo "${tool} is missing on this server: apt install curl wimtools genisoimage"; exit 1; }
done
dir="$(dirname "${out}")"
free=$(( $(df --output=avail -B1M "${dir}" | tail -1) ))
[[ ${free} -ge 12000 ]] || { echo "making the ISO needs 12 GB of free space in ${dir}, there are ${free} MB"; exit 1; }
work="$(mktemp -d "${out}.XXXX")"
trap 'rm -rf "${work}"' EXIT
echo "==> Downloading Windows from Microsoft (about 4 GB)"
curl -fsSL --retry 3 -o "${work}/windows.esd" "${url}"
echo "${sha256}  ${work}/windows.esd" | sha256sum --check --status || { echo "the downloaded file has the wrong checksum"; exit 1; }
esd="${work}/windows.esd"; media="${work}/media"; mkdir "${media}"
count="$(wimlib-imagex info "${esd}" | sed -n 's/^Image Count: *//p')"
index=""
for i in $(seq 4 "${count}"); do # 1-3 are the setup files
  if [[ "$(wimlib-imagex info "${esd}" "${i}" | sed -n 's/^Edition ID: *//p')" == "${edition}" ]]; then index="${i}"; break; fi
done
[[ -n ${index} ]] || { echo "the download does not contain the edition ${edition}"; exit 1; }
echo "==> Making the installation ISO (takes several minutes)"
wimlib-imagex apply "${esd}" 1 "${media}" --no-acls >/dev/null
wimlib-imagex export "${esd}" 2 "${media}/sources/boot.wim" --compress=LZX >/dev/null
wimlib-imagex export "${esd}" 3 "${media}/sources/boot.wim" --compress=LZX --boot >/dev/null
wimlib-imagex export "${esd}" "${index}" "${media}/sources/install.wim" --compress=LZX >/dev/null
rm "${esd}"
genisoimage -quiet -V WINDOWS -udf -iso-level 3 -allow-limited-size -D -N -relaxed-filenames -allow-lowercase \
  -b boot/etfsboot.com -no-emul-boot -boot-load-size 8 -eltorito-alt-boot -b efi/microsoft/boot/efisys.bin -no-emul-boot \
  -o "${work}/windows.iso" "${media}"
mv "${work}/windows.iso" "${out}"
echo "==> ISO ready"
