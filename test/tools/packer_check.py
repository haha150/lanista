#!/usr/bin/env python3
"""L0: static checks for every Packer template directory.

For each <dir>/<name>/*.pkr.hcl:
  1. `packer fmt -check`
  2. `packer validate` with the variables Lanista passes at build time stubbed out
     (needs our copy (haha150/proxmox); installed into .tools/plugins on first run)
  3. every *.pkrtpl next to it is rendered with test values and, if it is XML, parsed.
"""
import glob
import os
import re
import subprocess
import sys
import xml.dom.minidom

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PACKER = os.path.abspath(os.environ.get("PACKER", os.path.join(ROOT, ".tools/packer")))
PLUGIN_DIR = os.path.join(ROOT, ".tools/plugins")
PLUGINS = ["github.com/haha150/proxmox v1.2.4", "github.com/hashicorp/ansible v1.1.3"]

# Same -var set Lanista passes (crates/lanista-api/src/templates.rs)
LANISTA_VARS = {
    "proxmox_url": "https://127.0.0.1:8006/api2/json",
    "proxmox_host": "lanista",
    "proxmox_skip_tls_verify": "true",
    "proxmox_pool": "SHARED",
    "proxmox_storage_pool": "local",
    "proxmox_storage_format": "qcow2",
    "iso_storage_pool": "local",
    "ansible_home": "/tmp/ansible",
    "lanista_nat_interface": "vmbr1000",
}

# Values used to render *.pkrtpl files in step 3
TPL_VALUES = {
    "image_key": "/IMAGE/NAME",
    "image_value": "Windows 11 Pro",
    "product_key": "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE",
}


def run(cmd, **kw):
    env = dict(os.environ, PACKER_PLUGIN_PATH=PLUGIN_DIR, CHECKPOINT_DISABLE="1",
               PKR_VAR_proxmox_username="", PKR_VAR_proxmox_password="",
               # Lanista passes the API token via env at build time
               PROXMOX_USERNAME="root@pam!lanista-test", PROXMOX_TOKEN="00000000-0000-0000-0000-000000000000")
    return subprocess.run(cmd, capture_output=True, text=True, env=env, **kw)


def ensure_plugins():
    marker = os.path.join(PLUGIN_DIR, ".ok")
    if os.path.exists(marker) and open(marker).read() == "\n".join(PLUGINS):
        return
    os.makedirs(PLUGIN_DIR, exist_ok=True)
    for p in PLUGINS:
        r = run([PACKER, "plugins", "install", *p.split()])
        if r.returncode != 0:
            sys.exit(f"failed to install packer plugin {p}:\n{r.stdout}{r.stderr}")
    with open(marker, "w") as f:
        f.write("\n".join(PLUGINS))


def hcl_string(v: str) -> str:
    return '"' + v.replace("\\", "\\\\").replace('"', '\\"') + '"'


def render(tpl: str, values: dict) -> str:
    """Render a .pkrtpl exactly like Packer's templatefile() does, via `packer console`."""
    args = ", ".join(f"{k} = {hcl_string(v)}" for k, v in values.items())
    expr = f'templatefile({hcl_string(os.path.abspath(tpl))}, {{ {args} }})'
    r = run([PACKER, "console", "-config-type=hcl2"], input=expr + "\n")
    if r.returncode != 0 or r.stderr.strip():
        raise RuntimeError((r.stdout + r.stderr).strip())
    return r.stdout


def url_problem(url: str):
    """Return None if url answers 2xx/3xx to a HEAD (falling back to a 1-byte GET), else the reason."""
    import urllib.request
    for method, headers in (("HEAD", {}), ("GET", {"Range": "bytes=0-0"})):
        req = urllib.request.Request(url, method=method, headers=dict(headers, **{"User-Agent": "lanista-packer-check"}))
        try:
            with urllib.request.urlopen(req, timeout=30) as resp:
                if resp.status < 400:
                    return None
        except Exception as e:  # noqa: BLE001
            last = str(e)
            continue
    return last


def main() -> int:
    base = sys.argv[1] if len(sys.argv) > 1 else "templates"
    ensure_plugins()
    failures = 0
    hcls = sorted(glob.glob(os.path.join(ROOT, base, "*", "*.pkr.hcl")))
    for hcl in hcls:
        d, name = os.path.dirname(hcl), os.path.relpath(hcl, ROOT)
        problems = []
        r = run([PACKER, "fmt", "-check", "-diff", os.path.basename(hcl)], cwd=d)
        if r.returncode != 0:
            problems.append("packer fmt:\n" + r.stdout + r.stderr)
        args = [PACKER, "validate"]
        if re.search(r'^data\s+"', open(hcl).read(), re.M):
            # data sources (e.g. Debian's SHA512SUMS lookup) need the network to evaluate
            if os.environ.get("LANISTA_NETWORK_CHECKS") == "1":
                args.append("-evaluate-datasources")
            else:
                args.append("-syntax-only")
                print(f"note {name}: has data sources, syntax-only (set LANISTA_NETWORK_CHECKS=1 to fetch them)")
        for k, v in LANISTA_VARS.items():
            args += ["-var", f"{k}={v}"]
        if 'variable "windows_esd_url"' in open(hcl).read():
            args += ["-var", "iso_file=local:iso/windows.iso"]  # the server fills this in (windows_esd.rs)
        r = run(args + [os.path.basename(hcl)], cwd=d)
        if r.returncode != 0:
            problems.append("packer validate:\n" + r.stdout + r.stderr)
        if os.environ.get("LANISTA_NETWORK_CHECKS") == "1":
            # every literal download URL must still resolve (catches moved ISOs / dead mirrors)
            src = open(hcl).read()
            urls = re.findall(r'iso_url\s*=\s*"(https?://[^"$]+)"', src)
            urls += re.findall(r'variable "iso_url" \{[^}]*default\s*=\s*"(https?://[^"$]+)"', src)
            urls += re.findall(r'variable "windows_esd_url" \{[^}]*default\s*=\s*"(https?://[^"$]+)"', src)
            for url in sorted(set(urls)):
                err = url_problem(url)
                if err:
                    problems.append(f"iso_url {url}: {err}")
        for tpl in glob.glob(os.path.join(d, "*.pkrtpl")) + glob.glob(os.path.join(d, "**/*.pkrtpl"), recursive=True):
            # Render with and without a product key: both answer files must be valid XML,
            # and the empty key must drop the <ProductKey> element entirely.
            for variant in ({}, {"product_key": ""}):
                values = dict(TPL_VALUES, **variant)
                try:
                    out = render(tpl, values)
                    if tpl.endswith(".xml.pkrtpl"):
                        dom = xml.dom.minidom.parseString(out.encode())
                        keys = dom.getElementsByTagName("ProductKey")
                        if "server" in os.path.basename(d) and not dom.getElementsByTagName("AdministratorPassword"):
                            raise ValueError("Windows Server needs an AdministratorPassword, or setup stops and asks for it")
                        if values["product_key"] and not keys:
                            raise ValueError("ProductKey missing although product_key is set")
                        if not values["product_key"] and keys:
                            raise ValueError("ProductKey present although product_key is empty")
                except Exception as e:  # noqa: BLE001
                    problems.append(f"render {os.path.relpath(tpl, ROOT)} {variant or '(with key)'}: {e}")
        if problems:
            failures += 1
            print(f"FAIL {name}")
            for p in problems:
                print("    " + p.replace("\n", "\n    "))
        else:
            print(f"ok   {name}")
    print(f"{len(hcls) - failures}/{len(hcls)} templates passed")
    return 1 if failures or not hcls else 0


if __name__ == "__main__":
    sys.exit(main())
