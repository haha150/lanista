#!/usr/bin/env python3
"""Makes the pictures of the web UI for the docs, without a real server. The machines in them are pretended.

    SCRIPT=test/browser/docs_pictures.py test/browser/local.sh dist/lanista-server
"""
import json
import re

import yaml
from playwright.sync_api import sync_playwright

from test_webui import ROOT, Site, cli

TO = ROOT / "docs/static/img/webui"
CONFIG = """lanista:
  - {vm_name: "{{ range_id }}-dc01", hostname: "{{ range_id }}-DC01", template: win2022-server-x64-standard-template, vlan: 10, ip_last_octet: 11,
     ram_gb: 8, cpus: 4, windows: {sysprep: true}, domain: {fqdn: corp.lab, role: primary-dc}}
  - {vm_name: "{{ range_id }}-pc01", hostname: "{{ range_id }}-PC01", template: win11-25h2-x64-pro-template, vlan: 10, ip_last_octet: 21,
     ram_gb: 8, cpus: 4, windows: {sysprep: true}, domain: {fqdn: corp.lab, role: member}}
  - {vm_name: "{{ range_id }}-kali", hostname: "{{ range_id }}-kali", template: kali-x64-desktop-template, vlan: 99, ip_last_octet: 1,
     ram_gb: 8, cpus: 4, linux: true}
  - {vm_name: "{{ range_id }}-web01", hostname: "{{ range_id }}-web01", template: debian-13-x64-server-template, vlan: 20, ip_last_octet: 12,
     ram_gb: 2, cpus: 2, linux: true, roles: [geerlingguy.docker]}
network:
  inter_vlan_default: REJECT
  rules:
    - {name: kali to web, vlan_src: 99, vlan_dst: 20, ip_last_octet_dst: 12, protocol: tcp, ports: "80,443", action: ACCEPT}
    - {name: web to domain, vlan_src: 20, ip_last_octet_src: 12, vlan_dst: 10, ip_last_octet_dst: 11, protocol: tcp, ports: 389, action: ACCEPT}
"""
MACHINES = [("JD-router", "10.1.10.254", 2, 2, "linux", []), ("JD-dc01", "10.1.10.11", 4, 8, "windows", [("corp\\domainadmin", "password")]),
            ("JD-pc01", "10.1.10.21", 4, 8, "windows", [("corp\\domainuser", "password"), ("JD-PC01\\localuser", "password")]),
            ("JD-kali", "10.1.99.1", 4, 8, "linux", [("kali", "kali")]), ("JD-web01", "10.1.20.12", 2, 2, "linux", [("debian", "debian")])]
BUILT = {"debian-13-x64-server-template", "kali-x64-desktop-template", "win11-25h2-x64-pro-template", "win2022-server-x64-standard-template"}
LOG = "\n".join(f"TASK [{t}] {'*' * (70 - len(t))}\nok: [JD-dc01]\nchanged: [JD-pc01]\nchanged: [JD-web01]\n" for t in (
    "Set the computer name", "Join the domain", "Install the packages", "geerlingguy.docker : Start Docker")) + "\nPLAY RECAP: everything is done\n"


def main():
    TO.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        s = Site(pw.chromium.launch(), viewport={"width": 1280, "height": 900}).sign_in_as_admin()
        p = s.page
        vms = [{"ID": 100 + i, "proxmoxID": 100 + i, "rangeNumber": 1, "name": n, "ip": ip, "cpu": c, "ram": r, "poweredOn": n != "JD-kali", "isRouter": i == 0}
               for i, (n, ip, c, r, *_) in enumerate(MACHINES)]
        connect = {"rangeID": "JD", "network": "10.1.0.0/16", "tailnet": "", "usesKeys": False, "machines": [
            {"name": n, "proxmoxID": 100 + i, "ip": ip, "poweredOn": n != "JD-kali", "os": os, "ssh": f"{logins[0][0]}@{ip}" if os == "linux" else "",
             "logins": [{"user": u, "password": w} for u, w in logins], "rdpFile": "x" if os == "windows" else ""}
            for i, (n, ip, _, _, os, logins) in enumerate(MACHINES) if logins]}
        scores = [("TEAM1", 400, 2), ("TEAM2", 100, 1)]
        exercise = {"title": "Corp breach", "description": "Get from the web server to domain admin."}
        answers = {
            "alerts": lambda d: {**d, "alerts": [], "disks": [{"name": "local", "node": "", "used": 320 << 30, "total": 1800 << 30, "percent": 18}]},
            "range": lambda d: {**d, "VMs": vms, "numberOfVMs": 5, "rangeState": "SUCCESS", "lastDeployment": "2026-12-28T09:30:00Z", "name": "Default Range for Jane Doe"},
            "range/connect": lambda d: connect,
            "range/config": lambda d: {"result": yaml.safe_dump(yaml.safe_load(CONFIG), sort_keys=False)},
            "range/tailscale": lambda d: {"configured": False, "state": "", "ips": [], "advertisedRoutes": [], "approvedRoutes": [], "exitNode": False, "health": []},
            "range/logs": lambda d: {**d, "result": LOG},
            "templates": lambda d: [{**t, "built": t["name"] in BUILT, "status": "built" if t["name"] in BUILT else "not_built"} for t in d],
            "invites": lambda d: [{**(d or [{}])[0], "id": "1", "name": "class-a", "group": "class-a", "uses": 7, "maxUses": 20}] if d else d,
            "exercises": lambda d: [{**exercise, "name": "corp-breach", "objectives": 3, "points": 600, "ranges": ["TEAM1", "TEAM2", "JD"]}],
            "exercises/corp-breach": lambda d: {**exercise, "name": "corp-breach", "rangeID": "JD", "points": 600, "solved": 1, "objectives": [
                {"id": "a", "title": "Read /root/flag.txt on the web server", "category": "Web", "points": 100, "solved": True, "solvedBy": "JD", "hints": []},
                {"id": "b", "title": "What is the password of svc_sql?", "category": "Windows", "points": 300, "solved": False, "hints": [{"cost": 10, "text": "Which services have an SPN?"}, {"cost": 50}]},
                {"id": "c", "title": "Read the flag on the desktop of the domain admin", "category": "Windows", "points": 200, "solved": False, "hints": []}]},
            "exercises/corp-breach/scoreboard": lambda d: [{"rank": i + 1, "rangeID": r, "points": n, "solved": k, "lastSolve": "2026-12-28T10:00:00Z"} for i, (r, n, k) in enumerate(scores)],
        }

        plan = {"rangeID": "JD", "problems": [], "warnings": [], "summary": {"create": 1, "configure": 3},
                "vms": [{"name": n, "ip": ip, "action": "create" if n == "JD-web01" else "configure"} for n, ip, *_ in MACHINES[1:]]}

        def answer(route):
            path = re.sub(r".*/api/v2/?|\?.*", "", route.request.url)
            if path == "range/plan":
                return route.fulfill(json=plan)
            if route.request.method != "GET":
                return route.continue_()
            r = route.fetch()
            text = re.sub(r"v[0-9.]+-[\w.+-]+", "v1", r.text()).replace("Parity Admin", "Jane Doe").replace("parity-admin", "jane-doe")
            text = re.sub(r'"PA(?=["-])', '"JD', text)
            if path in answers:
                try:
                    data = json.loads(text) if r.ok else {}
                except ValueError:
                    data = {}
                return route.fulfill(status=200, content_type="application/json", body=json.dumps(answers[path](data)))
            return route.fulfill(response=r, body=text)

        cli("invite", "create", "--name", "class-a", "--uses", "20", "--expires", "7d")
        p.route("**/api/v2/**", answer)
        p.reload()
        p.locator("text=Jane Doe").first.wait_for()

        def picture(name, height=None):
            p.wait_for_timeout(700)
            if height:
                p.set_viewport_size({"width": 1280, "height": height})
                p.wait_for_timeout(300)
            p.screenshot(path=TO / f"{name}.png")
            p.set_viewport_size({"width": 1280, "height": 900})

        for page in ("config", "connect", "templates", "network", "exercises", "admin"):
            s.open(page)
            if page == "exercises":
                p.locator("tr button", has_text="Open").first.click()
            if page == "config":
                p.locator("button", has_text=re.compile("review")).first.click()
                p.locator("textarea").first.evaluate("e => e.style.height = '330px'")
            picture(page)
        s.open("range")
        p.get_by_label("Choose JD-pc01").check()
        p.get_by_label("Choose JD-web01").check()
        picture("range")
        s.open("builder")
        p.locator("text=JD-web01").first.click()
        picture("builder", 1150)


main()
