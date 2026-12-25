#!/usr/bin/env python3
"""Stand-ins for the programs that the server starts. One file, linked under every name (see boot.py).

Every call goes to /parity/log/commands.jsonl with its arguments, the interesting part of its environment, its working
directory and its standard input. What a program should do differently (fail, take long) stands in /parity/control/rules.json,
which the scenario writes with the "command" directive.
"""
import atexit
import base64
import fcntl
import hashlib
import json
import os
import re
import shutil
import ssl
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile

import yaml

NAME = os.path.basename(sys.argv[0])
ARGS = sys.argv[1:]
ROOT = "/opt/lanista"
RULES = "/parity/control/rules.json"
KEEP = re.compile(r"^(ANSIBLE_|PROXMOX_|LANISTA_|PKR_|PACKER_|CHECKPOINT_|ADDRFAM$|TMPDIR$|GIT_)")


def log(entry):
    with open("/parity/log/commands.jsonl", "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        f.write(json.dumps(entry) + "\n")


def ctl(command, /, **data):
    req = urllib.request.Request("https://127.0.0.1:8006/_ctl/" + command, json.dumps(data).encode(), {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, context=ssl._create_unverified_context()) as r:
        return json.load(r)["data"]


def api(method, path, /, **data):
    """The API of Proxmox as root@pam, like pveum and pvesh on the server itself."""
    req = urllib.request.Request("https://127.0.0.1:8006/api2/json" + path, json.dumps(data).encode() if data else None,
                                 {"Content-Type": "application/json", "Cookie": "PVEAuthCookie=TICKET:root@pam"}, method=method)
    try:
        with urllib.request.urlopen(req, context=ssl._create_unverified_context()) as r:
            return json.load(r)["data"]
    except urllib.error.HTTPError as e:
        detail = json.load(e).get("errors") or {}
        sys.exit(say(sys.stderr, "%s %s\n%s" % (e.code, e.reason, "\n".join("%s: %s" % kv for kv in detail.items())), 255))


def say(stream, text, code):
    stream.write(text.rstrip("\n") + "\n")
    stream.flush()
    return code


def rule():
    """The first rule for this call. It counts down under a lock, so that calls at the same time get one each."""
    try:
        with open(RULES, "r+") as f:
            fcntl.flock(f, fcntl.LOCK_EX)
            rules = json.load(f)
            for r in rules:
                if r["command"] == NAME and r.get("times", 1) > 0 and re.search(r.get("match", ""), " ".join(ARGS)):
                    r["times"] = r.get("times", 1) - 1
                    f.seek(0)
                    f.truncate()
                    json.dump(rules, f)
                    return r
    except OSError:
        pass
    return {}


def own(path, user, group="lanista", mode=None):
    if os.geteuid() == 0:
        shutil.chown(path, user, group)
    if mode is not None:
        os.chmod(path, mode)


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, mode)


# ------------------------------------------------------------------------------------------------ Proxmox


def pveum():
    a = [x for x in ARGS if x not in ("-privsep", "0", "--output-format", "json")]
    if a[0] == "passwd":
        lines = STDIN.split("\n")
        if len(lines) < 2 or lines[0] != lines[1]:
            return say(sys.stderr, "passwords do not match", 255)
        ctl("password", user=a[1], password=lines[0])
    elif a[:3] == ["user", "token", "add"]:
        r = api("POST", "/access/users/%s/token/%s" % (a[3], a[4]), privsep=0)
        print(json.dumps(r))
    elif a[:3] == ["user", "token", "del"]:
        api("DELETE", "/access/users/%s/token/%s" % (a[3], a[4]))
    elif a[:2] == ["user", "add"]:
        api("POST", "/access/users", userid=a[2], password=a[a.index("--password") + 1], groups=a[a.index("-group") + 1])
    elif a[:2] == ["user", "delete"]:
        api("DELETE", "/access/users/" + a[2])
    elif a[:2] == ["user", "modify"]:
        api("PUT", "/access/users/" + a[2], groups=a[a.index("--groups") + 1], append=1)
    elif a[0] == "aclmod":
        for i, x in enumerate(a):
            if x == "-role":
                who = {"users": a[a.index("-user") + 1]} if "-user" in a else {"groups": a[a.index("-group") + 1]}
                api("PUT", "/access/acl", path=a[1], roles=a[i + 1], **who)
    else:
        return say(sys.stderr, "pveum: the parity stand-in does not know this call", 255)
    return 0


def interface(up):
    """ifup and ifdown of a bridge: the server looks at /sys/class/net."""
    name = ARGS[-1]
    exists = os.path.exists("/sys/class/net/" + name)
    if up and not exists:
        for kind in ("bridge", "dummy"):
            if subprocess.run(["/usr/sbin/ip", "link", "add", name, "type", kind], stderr=subprocess.DEVNULL).returncode == 0:
                return 0
        return say(sys.stderr, "cannot make " + name, 1)
    if not up and exists:
        return subprocess.run(["/usr/sbin/ip", "link", "del", name]).returncode
    return 0


def iptables():
    """Remembers the rules that were added, which is enough for -C, -S, -I, -A and -D."""
    path = "/parity/control/iptables.json"
    state = json.load(open(path)) if os.path.exists(path) else []
    a = [x for x in ARGS if x != "-w"]
    if a[:2] == ["-t", "nat"]:
        a = a[2:]
    op, key = a[0], a[1:]
    code = 0
    if op in ("-I", "-A"):
        state.append(key)
    elif op == "-C":
        code = 0 if key in state else 1
    elif op == "-D":
        code = 0 if key in state else 1
        state = [k for k in state if k != key]
    elif op in ("-S", "-F", "-X"):
        code = 0 if "chain " + key[0] in state else 1
        if op == "-X":
            state = [k for k in state if k != "chain " + key[0]]
    json.dump(state, open(path, "w"))
    return code if code == 0 else say(sys.stderr, "iptables: Bad rule (does a matching rule exist in that chain?).", code)


def iptables_restore():
    path = "/parity/control/iptables.json"
    state = json.load(open(path)) if os.path.exists(path) else []
    state += ["chain " + m for m in re.findall(r"^:(\S+)", STDIN, re.M)]
    json.dump(state, open(path, "w"))
    return 0


def wg():
    if ARGS[0] == "genkey":
        print(key("genkey"))
    elif ARGS[0] == "pubkey":
        print(key(STDIN.strip()))
    return 0


def key(text):
    return base64.b64encode(hashlib.sha256(text.encode()).digest()).decode()


FIXED = {
    "lscpu": "Architecture:        x86_64\nCPU(s):              16\nModel name:          Parity CPU @ 3.00GHz\n",
    "pvesm": "Name         Type     Status     Total (KiB)      Used (KiB) Available (KiB)        %\n"
             "local         dir     active      1048576000       262144000       786432000   25.00%\n"
             "tank      zfspool     active      2097152000      1048576000      1048576000   50.00%\n"
             "off           nfs   inactive               0               0               0    0.00%\n",
    "pveperf": "CPU BOGOMIPS:      121375.20\nREGEX/SECOND:      7276490\nHD SIZE:           1831.55 GB (/dev/md0)\n"
               "BUFFERED READS:    5228.59 MB/sec\nAVERAGE SEEK TIME: 0.11 ms\nFSYNCS/SECOND:     1322.63\nDNS EXT:           17.29 ms\n",
}

# ------------------------------------------------------------------------------------------------ Ansible


def ansible_options():
    """The options of a call of ansible-playbook. Extra vars of files and of the command line together."""
    out = {"vars": {}, "tags": "", "limit": "", "playbooks": []}
    i = 0
    while i < len(ARGS):
        a = ARGS[i]
        if a in ("--extra-vars", "-e"):
            v = ARGS[i + 1]
            out["vars"].update((yaml.safe_load(open(v[1:])) if v.startswith("@") else yaml.safe_load(v)) or {})
            i += 1
        elif a in ("--tags", "--limit", "--inventory", "-i", "--connection", "--user"):
            out[a.strip("-")] = ARGS[i + 1]
            i += 1
        elif not a.startswith("-"):
            out["playbooks"].append(a)
        i += 1
    return out


def ansible_playbook():
    o = ansible_options()
    book = os.path.basename(o["playbooks"][0])
    v = o["vars"]
    print("\nPLAY [parity: %s] ***" % book, flush=True)
    print("\nTASK [Tags: %s, limit: %s] ***\nok: [localhost]" % (o["tags"] or "none", o["limit"] or "none"), flush=True)
    code = {"add-user.yml": add_user, "del-user.yml": del_user, "lanista.yml": deploy}.get(book, lambda *_: 0)(v, o["tags"].split(","))
    print("\nPLAY RECAP ***\nlocalhost                  : ok=2    changed=1    unreachable=0    failed=0    skipped=0    rescued=0    ignored=0", flush=True)
    return code


def run(name, *args):
    subprocess.run([name, *args], check=True)


def add_user(v, tags):
    user, uid, home = v["username"], v["user_id"], "%s/users/%s" % (ROOT, v["username"])
    default_range = v.get("user_has_default_range", v.get("create_default_range", True))
    for d in ("", "/packer", "/packer/tmp", "/.ansible"):
        os.makedirs(home + d, exist_ok=True)
    if default_range:
        d = "%s/ranges/%s" % (ROOT, uid)
        os.makedirs(d, exist_ok=True)
        own(d, "lanista", mode=0o770)
        text = open(ROOT + "/ansible/user-management/templates/range-config.yml.j2").read().replace("{{ user_id }}", uid)
        write(d + "/range-config.yml", text.replace("{{ '{{' }}", "{{").replace("{{ '}}' }}", "}}"), 0o600)
        own(d + "/range-config.yml", "lanista")
    if subprocess.run(["id", user], capture_output=True).returncode != 0:
        run("/usr/sbin/useradd", "-m", "-s", "/bin/bash", "-G", "pveusers", user)
    private = key("private " + uid)
    write("/etc/wireguard/%s-client-private-key" % uid, private + "\n")
    write("/etc/wireguard/%s-client-public-key" % uid, key(private) + "\n")
    with open("/etc/wireguard/wg0.conf", "a") as f:
        f.write("# BEGIN ANSIBLE MANAGED BLOCK FOR %s\n[Peer]\nPublicKey = %s\nAllowedIPs = 198.51.100.%s/32\n# END ANSIBLE MANAGED BLOCK FOR %s\n" % (uid, key(private), v["user_number"], uid))
    shutil.copytree(ROOT + "/users/root/.ansible", home + "/.ansible", dirs_exist_ok=True)
    for base, dirs, files in os.walk(home):
        own(base, user, mode=0o770)
        for f in files:
            own(os.path.join(base, f), user, mode=0o660)
    run("pveum", "user", "add", user + "@pam", "--password", str(v["proxmox_password"]), "-group", "lanista_users")
    if default_range:
        run("pveum", "aclmod", "/pool/" + uid, "-user", user + "@pam", "-role", "PVEAdmin", "-role", "PVESDNAdmin")
        run("pveum", "aclmod", "/pool/" + uid, "-group", "lanista_admins", "-role", "PVEAdmin", "-role", "PVESDNAdmin")
    run("pveum", "aclmod", "/storage/local", "-user", user + "@pam", "-role", "PVEDatastoreAdmin")
    if v.get("user_is_admin"):
        run("pveum", "user", "modify", user + "@pam", "--groups", "lanista_admins", "--append")
    return 0


def del_user(v, tags):
    user, uid = v["username"], v["user_id"]
    shutil.rmtree("%s/users/%s" % (ROOT, user), ignore_errors=True)
    subprocess.run(["/usr/sbin/userdel", "-r", user], capture_output=True)
    for f in ("private", "public"):
        try:
            os.remove("/etc/wireguard/%s-client-%s-key" % (uid, f))
        except OSError:
            pass
    conf = open("/etc/wireguard/wg0.conf").read()
    conf = re.sub(r"# BEGIN ANSIBLE MANAGED BLOCK FOR %s\n.*?# END ANSIBLE MANAGED BLOCK FOR %s\n" % (uid, uid), "", conf, flags=re.S)
    write("/etc/wireguard/wg0.conf", conf, 0o600)
    return 0


def deploy(v, tags):
    """lanista.yml: makes the VMs of the config and the files that the server gives to its users."""
    rid, number = os.environ["LANISTA_RANGE_ID"], int(os.environ["LANISTA_RANGE_NUMBER"])
    folder = "%s/ranges/%s" % (ROOT, rid)
    config = yaml.safe_load(open(os.environ["LANISTA_RANGE_CONFIG"])) or {}

    def full(name):
        return re.sub(r"{{\s*range_id\s*}}", rid, str(name))
    vms = config.get("lanista") or []
    if "generate-rdp" in tags:
        with zipfile.ZipFile(folder + "/rdp.zip", "w") as z:
            for vm in vms:
                if "windows" in vm:
                    z.writestr(zipfile.ZipInfo(full(vm["vm_name"]) + ".rdp", (2026, 1, 1, 0, 0, 0)), "full address:s:10.%d.%d.%d\r\n" % (number, vm["vlan"], vm["ip_last_octet"]))
        return 0
    if not {"", "all", "vm-deploy"} & set(tags):
        return 0
    have = {x["name"] for x in ctl("dump")["vms"].values()}
    router = config.get("router") or {}
    name = full(router.get("vm_name") or rid + "-router-debian13-x64")
    if name not in have:
        ctl("vm-add", name=name, pool=rid, ip="192.0.2.%d,10.%d.10.254" % (100 + number, number), cpus=router.get("cpus", 2), mem=router.get("ram_gb", 2), node=v.get("vm_target_nodes", {}).get(name, "pve"))
    hosts = ["192.0.2.%d %s" % (100 + number, name)]
    for vm in vms:
        n, ip = full(vm["vm_name"]), "10.%d.%d.%d" % (number, vm["vlan"], vm["ip_last_octet"])
        if n not in have:
            ctl("vm-add", name=n, pool=rid, ip=ip, cpus=vm.get("cpus", 2), mem=vm.get("ram_gb", 2), os="windows" if "windows" in vm else "linux", node=v.get("vm_target_nodes", {}).get(n, "pve"))
        hosts.append("%s %s" % (ip, full(vm.get("hostname", n))))
        print("\nTASK [Deploy %s] ***\nchanged: [localhost]" % n, flush=True)
    write(folder + "/etc-hosts", "\n".join(hosts) + "\n")
    inbound = router.get("inbound_wireguard") or {}
    for i in range(1, (inbound.get("clients") or 1) + 1 if inbound.get("enabled") else 0):
        write(folder + "/inbound-wireguard/client-%d.conf" % i, "[Interface]\nPrivateKey = %s\nAddress = 10.254.254.%d/32\n\n[Peer]\nPublicKey = %s\nEndpoint = 192.0.2.%d:51820\nAllowedIPs = 10.%d.10.0/24\nPersistentKeepalive = 25\n"
              % (key("%s client %d" % (rid, i)), i + 1, key(rid + " router"), 100 + number, number), 0o600)
    return 0


GALAXY = {"geerlingguy.ntp": "4.0.0", "geerlingguy.docker": "8.0.1", "haha150.ludus_tailscale": "1.0.0", "parity.role": "2.1.0", "community.docker": "4.0.0", "parity.tools": "1.5.0"}


def galaxy_target():
    """Roles path, collections path."""
    def option(name):
        return ARGS[ARGS.index(name) + 1] if name in ARGS else None
    home = os.environ.get("ANSIBLE_HOME", "/root/.ansible")
    return option("--roles-path") or os.environ.get("ANSIBLE_ROLES_PATH", home + "/roles").split(":")[0], (option("--collections-path") or os.environ.get("ANSIBLE_COLLECTIONS_PATH", home + "/collections").split(":")[0]) + "/ansible_collections"


def ansible_galaxy():
    roles, collections = galaxy_target()
    words = [a for a in ARGS if a in ("role", "collection", "install", "remove", "list")]
    force = "-f" in ARGS
    rest = [a for i, a in enumerate(ARGS) if not a.startswith("-") and a not in words and not (i and ARGS[i - 1] in ("--roles-path", "--collections-path", "-r", "--format"))]
    if "list" in words:
        return galaxy_list("collection" in words)
    if "-r" in ARGS:
        doc = yaml.safe_load(open(ARGS[ARGS.index("-r") + 1])) or {}
        want = doc.get("collections" if "collection" in words else "roles") if isinstance(doc, dict) else doc
        want = [(w, "") if isinstance(w, str) else (w.get("name") or w.get("src"), str(w.get("version", ""))) for w in want or []]
    else:
        want = [tuple((r.split(":", 1) if "collection" in words and "://" not in r else r.split(",", 1)) + [""])[:2] for r in rest]
    if "remove" in words:
        for name, _ in want:
            if os.path.isdir(roles + "/" + name):
                shutil.rmtree(roles + "/" + name)
                print("- successfully removed " + name)
            else:
                print("- %s is not installed, skipping." % name)
        return 0
    if "collection" in words:
        return galaxy_collections(want, collections, force)
    code = 0
    for name, version in want:
        code = max(code, galaxy_role(name, version, roles, force))
    return code


def galaxy_role(name, version, roles, force):
    target = roles + "/" + os.path.basename(name)
    if os.path.isdir(target) and not force:
        print("[WARNING]: - %s (%s) is already installed - use --force to change version to %s" % (name, version, version or "unspecified"))
        return 0
    if os.path.isfile(name):
        shutil.rmtree(target, ignore_errors=True)
        with tarfile.open(name) as t:
            top = {m.name.split("/")[0] for m in t.getmembers()}
            t.extractall(target + ".tmp", filter="data")
        os.rename("%s.tmp/%s" % (target, top.pop()), target)
        os.rmdir(target + ".tmp")
        version = ""
    elif name in GALAXY:
        version = version or GALAXY[name]
        shutil.rmtree(target, ignore_errors=True)
        write(target + "/tasks/main.yml", "---\n- name: %s\n  ansible.builtin.debug:\n    msg: parity\n" % name)
        write(target + "/defaults/main.yml", "---\nparity_name: %s\nparity_list:\n  - one\n  - two\n" % name)
        write(target + "/meta/main.yml", "---\ngalaxy_info:\n  description: The role %s\n" % name)
    else:
        print("[WARNING]: - %s was NOT installed successfully: - sorry, %s was not found on https://galaxy.ansible.com." % (name, name))
        print("ERROR! - you can use --ignore-errors to skip failed roles and finish processing the list.")
        return 1
    write(target + "/meta/.galaxy_install_info", "install_date: 'Thu 01 Jan 2026 00:00:00 AM '\nversion: '%s'\n" % version)
    print("- extracting %s to %s\n- %s (%s) was installed successfully" % (name, target, name, version))
    return 0


def galaxy_collections(want, folder, force):
    print("Starting galaxy collection install process\nProcess install dependency map")
    todo = []
    for name, version in want:
        base = name.rsplit("/", 1)[-1]
        if "://" in name:
            m = re.match(r"([a-z0-9_]+)-([a-z0-9_]+)-([0-9.]+)\.tar\.gz", base)
            if not m:
                return say(sys.stderr, "ERROR! Failed to download " + name, 1)
            name, version = m.group(1) + "." + m.group(2), m.group(3)
        elif name not in GALAXY:
            return say(sys.stderr, "ERROR! Failed to resolve the requested dependencies map. Could not satisfy the following requirements:\n* %s:%s (direct request)" % (name, version or "*"), 1)
        elif not re.match(r"^[0-9.]+$", version):
            version = GALAXY[name]
        if force or not os.path.isdir(folder + "/" + name.replace(".", "/")):
            todo.append((name, version))
    if not todo:
        print("Nothing to do. All requested collections are already installed. If you want to reinstall them, consider using `--force`.")
        return 0
    print("Starting collection install process")
    for name, version in todo:
        d = folder + "/" + name.replace(".", "/")
        ns, n = name.split(".")
        write(d + "/MANIFEST.json", json.dumps({"collection_info": {"namespace": ns, "name": n, "version": version, "description": "The collection " + name}, "format": 1}) + "\n")
        print("Installing '%s:%s' to '%s'\n%s:%s was installed successfully" % (name, version, d, name, version))
    return 0


def galaxy_list(collection):
    out = {}
    home = os.environ.get("ANSIBLE_HOME", "/root/.ansible")
    for path in os.environ.get("ANSIBLE_COLLECTIONS_PATH" if collection else "ANSIBLE_ROLES_PATH", home + ("/collections" if collection else "/roles")).split(":"):
        if collection:
            base = path + "/ansible_collections"
            for m in sorted(p for p in walk(base, 2) if os.path.exists(p + "/MANIFEST.json")):
                info = json.load(open(m + "/MANIFEST.json"))["collection_info"]
                out.setdefault(base, {})[info["namespace"] + "." + info["name"]] = {"version": info["version"]}
        elif os.path.isdir(path):
            print("# " + path)
            for r in sorted(os.listdir(path)):
                info = path + "/" + r + "/meta/.galaxy_install_info"
                if os.path.isdir(path + "/" + r):
                    print("- %s, %s" % (r, (yaml.safe_load(open(info)) or {}).get("version") if os.path.exists(info) else "(unknown version)"))
    if collection:
        print(json.dumps(out))
    return 0


def walk(base, depth):
    if depth == 0:
        return [base]
    return [p for d in (sorted(os.listdir(base)) if os.path.isdir(base) else []) if os.path.isdir(base + "/" + d) for p in walk(base + "/" + d, depth - 1)]


# ------------------------------------------------------------------------------------------------ the others


def packer():
    if ARGS[:1] != ["build"]:
        print("Packer v1.9.5")
        return 0
    text = open(ARGS[-1]).read()
    m = re.search(r'variable\s+"vm_name"\s*{[^}]*?default\s*=\s*"([^"]+)"', text, re.S)
    name = m.group(1) if m else "unknown"
    print("==> parity: Creating VM\n==> parity: %s" % name, flush=True)
    time.sleep(0.1)  # the server reads the output and this file at the same time
    path = os.environ.get("PACKER_LOG_PATH")
    if path:
        with open(path, "a") as f:
            f.write("packer: %s\n==> parity: Creating VM\n" % name)
    ctl("vm-delete", name=name)
    ctl("vm-add", name=name, pool="SHARED", template=1, status="stopped", cpus=4, mem=8, os="windows" if "win" in name else "linux")
    time.sleep(0.1)
    print("Build 'parity' finished after 1 second.", flush=True)
    return 0


def systemctl():
    if "is-active" in ARGS:
        print("active")
    return 0


def lanista_install_status():
    return 0


COMMANDS = {"pveum": pveum, "ifup": lambda: interface(True), "ifdown": lambda: interface(False), "iptables": iptables, "iptables-restore": iptables_restore, "wg": wg,
            "ansible-playbook": ansible_playbook, "ansible-galaxy": ansible_galaxy, "packer": packer, "systemctl": systemctl}

if __name__ == "__main__":
    STDIN = ""
    if NAME == "pveum" and ARGS[0] == "passwd":  # like passwd: two lines, and the server may leave the pipe open
        STDIN = sys.stdin.readline() + sys.stdin.readline()
    elif NAME == "iptables-restore" or NAME == "wg" and ARGS[0] == "pubkey":
        STDIN = sys.stdin.read()
    cwd = os.getcwd()
    if "PARITY_CHILD" not in os.environ:  # what a stand-in starts is not the server's doing
        log({"command": NAME, "user": __import__("pwd").getpwuid(os.geteuid()).pw_name, "args": ARGS, "stdin": STDIN, "cwd": cwd if cwd not in ("/", "/opt/lanista") else "",
             "env": {k: v for k, v in sorted(os.environ.items()) if KEEP.match(k)}})
        os.environ["PARITY_CHILD"] = "1"
    marker = "/parity/run/%d" % os.getpid()  # the player waits until no stand-in runs
    open(marker, "w").close()
    atexit.register(lambda: os.path.exists(marker) and os.remove(marker))
    r = rule()
    for line in r.get("before", "").splitlines():
        print(line, flush=True)
    for i in range(r.get("seconds", 0)):
        print("parity: waited %d" % (i + 1), flush=True)
        time.sleep(1)
    if "code" in r:
        print(r.get("output", "parity: a failure"), flush=True)
        sys.exit(r["code"])
    if NAME in FIXED:
        sys.stdout.write(FIXED[NAME])
        sys.exit(0)
    sys.exit(COMMANDS.get(NAME, lambda: 0)())
