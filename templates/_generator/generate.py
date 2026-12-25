#!/usr/bin/env python3
"""Generate the non-evaluation Windows Packer templates in lanista-server/packer/<name>/. Every server comes with them.

Every template directory must be self-contained (`lanista templates add -d <dir>` uploads one
directory), so shared pieces are generated rather than referenced:

    templates/_generator/
      template.pkr.hcl.in          Packer template source (@@PLACEHOLDERS@@ filled per template)
      Autounattend.xml.pkrtpl.in   answer file source (rendered by Packer's templatefile at build time)
      iso/ scripts/ icon.png       copied verbatim into every template

Usage:
    python3 templates/_generator/generate.py          # (re)write all template directories
    python3 templates/_generator/generate.py --check  # exit 1 if any directory is out of date (L0)
"""
import filecmp
import os
import shutil
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
TEMPLATES = os.path.dirname(HERE)
BUILTIN = os.path.join(os.path.dirname(TEMPLATES), "lanista-server", "packer")

LABCONFIG = """            <!-- This bypasses the TPM, Secure boot, and RAM checks during install -->
            <RunSynchronous>
                <RunSynchronousCommand wcm:action="add">
                    <Order>1</Order>
                    <Description>BypassTPMCheck</Description>
                    <Path>cmd /c reg add "HKLM\\SYSTEM\\Setup\\LabConfig" /v "BypassTPMCheck" /t REG_DWORD /d 1</Path>
                </RunSynchronousCommand>
                <RunSynchronousCommand wcm:action="add">
                    <Order>2</Order>
                    <Description>BypassSecureBootCheck</Description>
                    <Path>cmd /c reg add "HKLM\\SYSTEM\\Setup\\LabConfig" /v "BypassSecureBootCheck" /t REG_DWORD /d 1</Path>
                </RunSynchronousCommand>
                <RunSynchronousCommand wcm:action="add">
                    <Order>3</Order>
                    <Description>BypassRAMCheck</Description>
                    <Path>cmd /c reg add "HKLM\\SYSTEM\\Setup\\LabConfig" /v "BypassRAMCheck" /t REG_DWORD /d 1</Path>
                </RunSynchronousCommand>
             </RunSynchronous>
"""

TPM = """  tpm_config {
    tpm_storage_pool = "${var.proxmox_storage_pool}"
    tpm_version      = "v2.0"
  }
"""

CLIENT_KEY_NOTE = ("The default is Microsoft's published generic install key for this edition:\n"
                   "# it selects the edition and installs, but does NOT activate. Use your own key to activate.")
SERVER_KEY_NOTE = ("The default is Microsoft's published KMS client setup key (GVLK) for this edition:\n"
                   "# it selects the edition, but does NOT activate. Use your own key to activate.")
PRO_KEY = "VK7JG-NPHTM-C97JM-9MPGT-3V66T"
MS = "https://software-static.download.prss.microsoft.com"
# Checksums computed from Microsoft's files on 2026-12-22.
DOWNLOADS = {
    "win11": (f"{MS}/dbazure/888969d5-f34g-4e03-ac9d-1f9786c66749/26200.6584.250915-1905.25h2_ge_release_svc_refresh_CLIENT_CONSUMER_x64FRE_en-us.iso",
              "sha256:d141f6030fed50f75e2b03e1eb2e53646c4b21e5386047cb860af5223f102a32"),
    "win2019": (f"{MS}/dbazure/988969d5-f34g-4e03-ac9d-1f9786c66749/17763.3650.221105-1748.rs5_release_svc_refresh_SERVER_EVAL_x64FRE_en-us.iso",
                "sha256:6dae072e7f78f4ccab74a45341de0d6e2d45c39be25f1f5920a2ab4f51d7bcbb"),
    "win2022": (f"{MS}/sg/download/888969d5-f34g-4e03-ac9d-1f9786c66749/SERVER_EVAL_x64FRE_en-us.iso",
                "sha256:3e4fa6d8507b554856fc9ca6079cc402df11a8b79344871669f0251535255325"),
    "win2025": (f"{MS}/dbazure/888969d5-f34g-4e03-ac9d-1f9786c66749/26100.1742.240906-0331.ge_release_svc_refresh_SERVER_EVAL_x64FRE_en-us.iso",
                "sha256:d0ef4502e350e3c6c53c15b1b3020d38a5ded011bf04998e950720ac8579b23d"),
}

HINT_CLIENT = """# The ISO is downloaded from Microsoft (about 8 GB) and contains several editions, Pro among them.
# To use your own ISO instead, set iso_file to "<storage>:iso/<filename>" (upload it with
# `lanista templates iso upload <file>`), or iso_url and iso_checksum to an address of your own."""
HINT_SERVER = """# Microsoft offers Windows Server for download only as an evaluation version. This template downloads that ISO
# (5-6 GB) and converts the installed system to the full edition with the product key below.
# To use your own volume-license or retail ISO instead, set iso_file to "<storage>:iso/<filename>" (upload it
# with `lanista templates iso upload <file>`), or iso_url and iso_checksum to an address of your own."""
HINT_ENTERPRISE = """# Microsoft offers Windows 11 Enterprise for download only as an evaluation version. This template downloads the ISO
# with Windows 11 Pro (about 8 GB), installs that and changes it to Enterprise with the product key below.
# To use your own volume-license ISO instead, set iso_file to "<storage>:iso/<filename>" (upload it with
# `lanista templates iso upload <file>`) and image_value to "Windows 11 Enterprise"."""
HINT_ESD = """# Microsoft has no permanent link to a Windows 10 ISO, but its Media Creation Tool downloads this file (4 GB).
# On the first build the Lanista server makes an ISO of it and keeps it in the ISO storage.
# To use your own ISO instead, set iso_file to "<storage>:iso/<filename>" (upload it with
# `lanista templates iso upload <file>`), or iso_url and iso_checksum to an address of your own."""
HINT_ESD_ENTERPRISE = HINT_ESD.replace("# On the first build", """# It has Windows 10 Pro: Microsoft offers Enterprise only as an evaluation version. This template installs Pro and changes
# it to Enterprise with the product key below.
# On the first build""").replace("""# `lanista templates iso upload <file>`), or iso_url and iso_checksum to an address of your own.""", """# `lanista templates iso upload <file>`) and image_value to "Windows 10 Enterprise".""")
# From Microsoft's list for the Media Creation Tool (https://go.microsoft.com/fwlink/?LinkId=841361), whose
# SHA-1 for this file is e35f49be74010d22e1bf9d2f200e48f3f7fd0a66.
ESD = """
variable "windows_esd_url" {
  type    = string
  default = "http://dl.delivery.mp.microsoft.com/filestreamingservice/files/f7d48c2e-eb2c-4f13-97e1-45a08c90bcfe/19045.3803.231204-0204.22h2_release_svc_refresh_CLIENTCONSUMER_RET_x64FRE_en-us.esd"
}

variable "windows_esd_sha256" {
  type    = string
  default = "0c8cc284d29d6b9bee19daa3fbb7bafd7536d98069c2cd0cc7055e2703eda7e9"
}

variable "windows_esd_edition" {
  type    = string
  default = "Professional"
}
"""

# Windows Server stops at first boot and asks for this if it is missing (Windows 10/11 has no such step).
ADMINPASSWORD = """                <AdministratorPassword>
                    <Value>password</Value>
                    <PlainText>true</PlainText>
                </AdministratorPassword>
"""

CONVERT = """
  # Change the installed edition to the promised one, then restart to finish
  provisioner "powershell" {
    environment_vars = ["TARGET_EDITION=@@TARGET@@", "PRODUCT_KEY=${var.product_key}"]
    scripts          = ["scripts/convert-edition.ps1"]
    timeout          = "1h"
  }
  provisioner "windows-restart" {
    restart_timeout = "30m"
  }
"""

# iso: key in DOWNLOADS, or None to make the ISO from an ESD file. target: edition to change the installed one to.
SPECS = [
    dict(name="win11-25h2-x64-pro", title="Windows 11 25H2 Pro", iso="win11", iso_file="",
         image_key="/IMAGE/NAME", image_value="Windows 11 Pro", product_key=PRO_KEY, key_note=CLIENT_KEY_NOTE,
         os="win11", memory="4096", drivers="w11", tpm=False, labconfig=True, computer="WIN11-PRO-X64", target=None),
    dict(name="win11-25h2-x64-enterprise-full", title="Windows 11 25H2 Enterprise", iso="win11", iso_file="",
         image_key="/IMAGE/NAME", image_value="Windows 11 Pro", product_key="NPPR9-FWDCX-D2C8J-H872K-2YT43", key_note=SERVER_KEY_NOTE,
         os="win11", memory="4096", drivers="w11", tpm=False, labconfig=True, computer="WIN11-ENT-X64", target="Enterprise"),
    dict(name="win10-22h2-x64-pro", title="Windows 10 22H2 Pro", iso=None, iso_file="",
         image_key="/IMAGE/NAME", image_value="Windows 10 Pro", product_key=PRO_KEY, key_note=CLIENT_KEY_NOTE,
         os="win10", memory="4096", drivers="w10", tpm=False, labconfig=False, computer="WIN10-PRO-X64", target=None),
    dict(name="win10-22h2-x64-enterprise-full", title="Windows 10 22H2 Enterprise", iso=None, iso_file="",
         image_key="/IMAGE/NAME", image_value="Windows 10 Pro", product_key="NPPR9-FWDCX-D2C8J-H872K-2YT43", key_note=SERVER_KEY_NOTE,
         os="win10", memory="4096", drivers="w10", tpm=False, labconfig=False, computer="WIN10-ENT-X64", target="Enterprise"),
    # No Server 2016: DISM cannot change Microsoft's evaluation version of it (error 1168, "Failed to copy edition license file")
    dict(name="win2019-server-x64-standard", title="Windows Server 2019 Standard", iso="win2019", iso_file="",
         image_key="/IMAGE/INDEX", image_value="2", product_key="N69G4-B89J2-4G8F4-WWYCC-J464C", key_note=SERVER_KEY_NOTE,
         os="win10", memory="4096", drivers="2k19", tpm=False, labconfig=False, computer="WIN2019-STD", target="ServerStandard"),
    dict(name="win2022-server-x64-standard", title="Windows Server 2022 Standard", iso="win2022", iso_file="",
         image_key="/IMAGE/INDEX", image_value="2", product_key="VDYBN-27WPP-V4HQT-9VMD4-VMK7H", key_note=SERVER_KEY_NOTE,
         os="win11", memory="4096", drivers="2k22", tpm=False, labconfig=False, computer="WIN2022-STD", target="ServerStandard"),
    dict(name="win2022-server-x64-datacenter", title="Windows Server 2022 Datacenter", iso="win2022", iso_file="",
         image_key="/IMAGE/INDEX", image_value="4", product_key="WX4NM-KYWYW-QJJR4-XV3QB-6VM33", key_note=SERVER_KEY_NOTE,
         os="win11", memory="4096", drivers="2k22", tpm=False, labconfig=False, computer="WIN2022-DC", target="ServerDatacenter"),
    dict(name="win2025-server-x64-standard", title="Windows Server 2025 Standard", iso="win2025", iso_file="",
         image_key="/IMAGE/INDEX", image_value="2", product_key="TVRH6-WHNXV-R9WG3-9XRFY-MY832", key_note=SERVER_KEY_NOTE,
         os="win11", memory="4096", drivers="2k25", tpm=True, labconfig=False, computer="WIN2025-STD", target="ServerStandard"),
    dict(name="win2025-server-x64-datacenter", title="Windows Server 2025 Datacenter", iso="win2025", iso_file="",
         image_key="/IMAGE/INDEX", image_value="4", product_key="D764K-2NDRG-47T6Q-P8T8W-YP6DF", key_note=SERVER_KEY_NOTE,
         os="win11", memory="4096", drivers="2k25", tpm=True, labconfig=False, computer="WIN2025-DC", target="ServerDatacenter"),
]
# Index 2 / 4 = "Standard (Desktop Experience)" / "Datacenter (Desktop Experience)" on Server 2016-2025 media.


def fill(text: str, spec: dict) -> str:
    url, checksum = DOWNLOADS[spec["iso"]] if spec["iso"] else ("", "none")
    server = (spec["target"] or "").startswith("Server")
    hint = HINT_SERVER if server else (HINT_ENTERPRISE if spec["iso"] else HINT_ESD_ENTERPRISE) if spec["target"] else HINT_CLIENT if spec["iso"] else HINT_ESD
    # Our own ISO has another edition, whose setup refuses the key of the promised one, so that key is used afterwards.
    # The server passes the ISO it makes from an ESD file as iso_file, so there the edition tells whose ISO it is.
    setup_key = "var.product_key"
    if spec["target"]:
        ours = f'var.iso_file == "" && var.iso_checksum == "{checksum}"' if spec["iso"] else f'var.image_value == "{spec["image_value"]}"'
        setup_key = f'{ours} ? "{"" if server else PRO_KEY}" : var.product_key'
    repl = {
        "@@ADMINPASSWORD@@": ADMINPASSWORD if server else "", "@@CONVERT@@": CONVERT if spec["target"] else "", "@@TARGET@@": spec["target"] or "",
        "@@ESD@@": "" if spec["iso"] else ESD, "@@ISO_URL@@": url, "@@ISO_CHECKSUM@@": checksum, "@@ISO_HINT@@": hint,
        "@@SETUP_KEY@@": setup_key,
        "@@NAME@@": spec["name"], "@@TITLE@@": spec["title"],
        "@@ISO_FILE@@": spec["iso_file"], "@@IMAGE_KEY@@": spec["image_key"], "@@IMAGE_VALUE@@": spec["image_value"],
        "@@PRODUCT_KEY@@": spec["product_key"], "@@KEY_NOTE@@": spec["key_note"], "@@OS@@": spec["os"],
        "@@MEMORY@@": spec["memory"], "@@DRIVERS@@": spec["drivers"], "@@TPM@@": TPM if spec["tpm"] else "",
        "@@LABCONFIG@@": LABCONFIG if spec["labconfig"] else "", "@@COMPUTERNAME@@": spec["computer"],
    }
    for k, v in repl.items():
        text = text.replace(k, v)
    if "@@" in text:
        raise ValueError(f"unfilled placeholder in {spec['name']}: {text[text.index('@@') - 20:text.index('@@') + 30]}")
    return text


def home(name: str) -> str:
    return os.path.join(BUILTIN, name)


def write_all(where) -> list:
    """where: function from a template name to its directory"""
    hcl_in = open(os.path.join(HERE, "template.pkr.hcl.in")).read()
    xml_in = open(os.path.join(HERE, "Autounattend.xml.pkrtpl.in")).read()
    names = []
    for spec in SPECS:
        d = where(spec["name"])
        if os.path.isdir(d):
            shutil.rmtree(d)
        os.makedirs(d)
        with open(os.path.join(d, f"{spec['name']}.pkr.hcl"), "w") as f:
            f.write(fill(hcl_in, spec))
        with open(os.path.join(d, "Autounattend.xml.pkrtpl"), "w") as f:
            f.write(fill(xml_in, spec))
        for item in ("iso", "scripts"):
            shutil.copytree(os.path.join(HERE, item), os.path.join(d, item))
        shutil.copy2(os.path.join(HERE, "icon.png"), os.path.join(d, "icon.png"))
        names.append(spec["name"])
    return names


def dirs_equal(a: str, b: str) -> bool:
    cmp = filecmp.dircmp(a, b)
    if cmp.left_only or cmp.right_only or cmp.funny_files:
        return False
    _, mismatch, errors = filecmp.cmpfiles(a, b, cmp.common_files, shallow=False)
    if mismatch or errors:
        return False
    return all(dirs_equal(os.path.join(a, s), os.path.join(b, s)) for s in cmp.common_dirs)


def main() -> int:
    if "--check" in sys.argv:
        with tempfile.TemporaryDirectory() as tmp:
            stale = [n for n in write_all(lambda name: os.path.join(tmp, name))
                     if not os.path.isdir(home(n)) or not dirs_equal(os.path.join(tmp, n), home(n))]
        if stale:
            print("generated templates are out of date (run `make templates`): " + ", ".join(stale))
            return 1
        print(f"ok   {len(SPECS)} generated templates are up to date")
        return 0
    for n in write_all(home):
        print(f"wrote {os.path.relpath(home(n), os.path.dirname(TEMPLATES))}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
