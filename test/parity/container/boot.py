#!/usr/bin/env python3
"""Runs inside the container: makes a machine that looks installed, starts everything, plays the scenario, collects the results in /parity/out."""
import glob
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time
import traceback

import yaml

sys.path.insert(0, "/parity/src/container")
import collect  # noqa: E402
import player  # noqa: E402

ROOT = "/opt/lanista"
SRC = "/parity/src"
OUT = "/parity/out"
STANDINS = {"/usr/local/bin": ["ansible-playbook", "ansible-galaxy", "packer", "systemctl", "iptables", "iptables-restore", "wg", "lscpu", "pvesm", "pveperf", "lanista-install-status"],
            "/usr/sbin": ["pveum", "ifup", "ifdown", "iptables"], "/usr/bin": ["systemctl"]}
CONFIG = {"proxmox_node": "pve", "proxmox_interface": "ens18", "proxmox_invalid_cert": True, "proxmox_url": "https://127.0.0.1:8006", "proxmox_hostname": "parity.example",
          "proxmox_local_ip": "192.168.77.10", "proxmox_public_ip": "192.168.77.10", "proxmox_gateway": "192.168.77.1", "proxmox_netmask": "255.255.255.0",
          "check_for_updates": False, "register_default_source": False, "sync_sources_on_startup": True, "database_encryption_key": player.KEY.decode(),
          "reserved_range_numbers": [4], "default_roles": ["parity.role,2.1.0"]}
SERVICE_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"


def log(text):
    print("[%s] %s" % (time.strftime("%H:%M:%S"), text), flush=True)


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, mode)


def run(*args, **kw):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL, **kw)


def machine():
    for d in ("log", "run", "control", "out"):
        os.makedirs("/parity/" + d, exist_ok=True)
        os.chmod("/parity/" + d, 0o777)
    for f, text in (("log/pve.jsonl", ""), ("log/commands.jsonl", ""), ("log/headscale.jsonl", ""), ("control/rules.json", "[]")):
        write("/parity/" + f, text, 0o666)
    shutil.copy(SRC + "/container/standin.py", "/parity/standin.py")
    os.chmod("/parity/standin.py", 0o755)
    for folder, names in STANDINS.items():
        for n in names:
            if os.path.lexists(folder + "/" + n):
                os.remove(folder + "/" + n)
            os.symlink("/parity/standin.py", folder + "/" + n)
    for g in ("pveusers", "lanista"):
        run("groupadd", g)
    run("useradd", "-m", "-s", "/bin/bash", "-g", "lanista", "-G", "www-data", "lanista")
    openssl("/parity/pve", "/CN=127.0.0.1")
    openssl("/parity/ca", "/CN=Parity CA")  # a website of its own: a certificate for a host must not be a CA itself
    openssl("/parity/allowed", "/CN=allowed.example", "-CA", "/parity/ca.pem", "-CAkey", "/parity/ca.key", "-addext", "basicConstraints=CA:FALSE", "-addext", "subjectAltName=DNS:allowed.example", "-addext", "crlDistributionPoints=URI:http://crl.example/a.crl", "-addext", "authorityInfoAccess=OCSP;URI:http://ocsp.example/")
    shutil.copy("/parity/ca.pem", "/usr/local/share/ca-certificates/parity.crt")
    run("update-ca-certificates", stderr=subprocess.DEVNULL)
    with open("/etc/hosts", "a") as f:
        f.write("127.0.0.1 allowed.example crl.example ocsp.example github.com\n192.0.2.99 blocked.example\n")
    write("/etc/pve/nodes/pve/pve-ssl.pem", open("/parity/pve.pem").read(), 0o640)
    write("/etc/pve/nodes/pve/pve-ssl.key", open("/parity/pve.key").read(), 0o640)
    for f in ("pem", "key"):
        shutil.chown("/etc/pve/nodes/pve/pve-ssl." + f, "root", "www-data")
    write("/etc/network/interfaces", "auto lo\niface lo inet loopback\n\nauto vmbr1000\niface vmbr1000 inet static\n    address 192.0.2.254/24\n    bridge-ports none\n")
    for f, t in (("server-private-key", "cGFyaXR5LXNlcnZlci1wcml2YXRlLWtleS0zMmJ5dGU="), ("server-public-key", "cGFyaXR5LXNlcnZlci1wdWJsaWMta2V5LS0zMmJ5dGU="), ("wg0.conf", "[Interface]\nAddress = 198.51.100.1/24\nListenPort = 51820")):
        write("/etc/wireguard/" + f, t + "\n", 0o600)
    # The Guacamole VM has a fixed address: services.py answers for it. iptables itself is a stand-in here
    run("ip", "route", "add", "192.0.2.4/32", "dev", "lo", "src", "127.0.0.1")
    run("/usr/sbin/xtables-nft-multi", "iptables", "-t", "nat", "-A", "OUTPUT", "-d", "192.0.2.4", "-p", "tcp", "--dport", "8080", "-j", "DNAT", "--to-destination", "127.0.0.1:8481")
    # Repositories for git, also in place of GitHub
    for repo in sorted(os.listdir(SRC + "/fixtures/git")):
        for path in ("/srv/git/" + repo,):
            shutil.copytree(SRC + "/fixtures/git/" + repo, path)
            env = dict(os.environ, GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
            run("git", "-C", path, "init", "-q", "-b", "main", env=env)
            run("git", "-C", path, "add", "-A", env=env)
            run("git", "-C", path, "-c", "user.name=parity", "-c", "user.email=parity@example.com", "commit", "-qm", "one", env=env)
            run("git", "-C", path, "branch", "other", env=env)
    write("/etc/gitconfig", "[safe]\n\tdirectory = *\n[url \"/srv/git/\"]\n\tinsteadOf = https://github.com/parity/\n\tinsteadOf = https://github.com/haha150/\n")


def openssl(name, subject, *more):
    run("openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "3650", "-subj", subject, "-keyout", name + ".key", "-out", name + ".pem", *more, stderr=subprocess.DEVNULL)


def install():
    """What the installer leaves behind (lanista-server/install.go and ansible/proxmox-install)."""
    os.makedirs(ROOT)
    shutil.copytree("/repo/lanista-server/ansible", ROOT + "/ansible")
    shutil.copytree("/repo/lanista-server/packer", ROOT + "/packer")
    if not os.path.exists(ROOT + "/ansible/range-management/dynamic-inventory"):
        sys.exit("lanista-server/ansible/range-management/dynamic-inventory is missing: run `make build-inventory` first")
    shutil.copy("/parity/server", ROOT + "/lanista-server")
    write(ROOT + "/config.yml", yaml.safe_dump(CONFIG), 0o644)
    write(ROOT + "/install/.stage-3-complete", "")
    write(ROOT + "/install/initial-admin.yml", "name: Parity Admin\nemail: admin@parity.example\nuserID: PA\npassword: parity-admin-1\n", 0o600)
    shutil.copytree(SRC + "/fixtures/ansible-root", ROOT + "/users/root/.ansible")
    os.makedirs(ROOT + "/ranges")
    run(ROOT + "/lanista-server", "--set-permissions")


def wait_port(port, process=None, limit=60):
    end = time.time() + limit
    while time.time() < end:
        if process is not None and process.poll() is not None:
            raise RuntimeError("the server for port %d ended with code %s: see server-*.log" % (port, process.returncode))
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            return
        except OSError:
            time.sleep(0.05)
    raise RuntimeError("nothing listens on port %d" % port)


class Servers:
    """The server twice, like the two systemd units."""

    def __init__(self):
        self.processes = []

    def start(self):
        base = {"PATH": SERVICE_PATH, "LANG": "C.UTF-8", "LANISTA_SECRET_PARITY": "a secret for Ansible"}
        for name, user, port in (("root", "root", 8081), ("lanista", "lanista", 8080)):
            home = "/root" if user == "root" else "/home/lanista"
            command = [ROOT + "/lanista-server"]
            if user != "root":
                command = ["setpriv", "--reuid", user, "--regid", user, "--init-groups", "--no-new-privs"] + command
            p = subprocess.Popen(command, cwd="/", env=dict(base, HOME=home, USER=user, LOGNAME=user, SHELL="/bin/bash"), stdin=subprocess.DEVNULL,
                                 stdout=open(OUT + "/server-%s.log" % name, "a"), stderr=subprocess.STDOUT)
            self.processes.append(p)
            wait_port(port, p)

    def stop(self):
        for p in reversed(self.processes):
            p.send_signal(signal.SIGTERM)
            try:
                p.wait(20)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
        self.processes = []

    def restart(self, config):
        self.stop()
        settings = yaml.safe_load(open(ROOT + "/config.yml"))
        settings.update(config)
        write(ROOT + "/config.yml", yaml.safe_dump(settings))
        run(ROOT + "/lanista-server", "--set-permissions")
        self.start()


def watch_memory(stop, peak):
    while not stop.wait(1):
        try:
            peak[0] = max(peak[0], int(open("/sys/fs/cgroup/memory.current").read()))
        except OSError:
            return


def main():
    started = time.time()
    subjects = sorted(glob.glob(SRC + "/scenario/*.txt"))
    only = os.environ.get("PARITY_ONLY")
    if only:  # the first file makes the users, all others need it
        subjects = [s for s in subjects if os.path.basename(s)[:2] in ["00", "01"] + only.split(",")]
    machine()
    install()
    with open(OUT + "/server.json", "w") as f:  # compare.py excuses one race of the Go program
        json.dump({"language": "go" if b"Go buildinf" in open("/parity/server", "rb").read() else "rust"}, f)
    subprocess.Popen(["python3", SRC + "/container/pve.py"], stderr=open(OUT + "/pve-errors.log", "w"))
    subprocess.Popen(["python3", SRC + "/container/services.py"], stderr=open(OUT + "/services-errors.log", "w"))
    wait_port(8006)
    wait_port(443)
    stop, peak = threading.Event(), [0]
    threading.Thread(target=watch_memory, args=(stop, peak), daemon=True).start()
    servers = Servers()
    log("starting the server")
    servers.start()
    p = player.Player(servers, log)
    p.vars["key.root"] = open(ROOT + "/install/root-api-key").read().strip()
    p.vars["key.wrong"] = "PA.this-is-not-the-key-of-anybody-at-all-000"
    code = 0
    for f in subjects:
        name = os.path.basename(f)[:-4]
        t = time.time()
        try:
            result = p.play(player.read_scenario(f), name)
        except player.ScenarioError as e:
            log("FAILED %s" % e)
            code, result = 1, e.steps
        with open("%s/steps/%s.json" % (OUT, name), "w") as out:
            json.dump(result, out, indent=1, sort_keys=True)
        if code:
            break
        log("%-28s %4d steps %6.1f s" % (name, len(result), time.time() - t))
        crashed = [q.returncode for q in servers.processes if q.poll() is not None]
        if crashed:
            log("FAILED: a server ended by itself with code %s" % crashed)
            code = 1
            break
    if os.environ.get("PARITY_SERVE") and not code:  # for the browser test: go on until the container is stopped
        p.play(player.read_scenario(SRC + "/scenario/serve/serve.txt"), "serve")
        write(OUT + "/keys.json", json.dumps({k: v for k, v in p.vars.items() if k.startswith("key.")}))
        run("chown", "-R", os.environ["PARITY_OWNER"], OUT)
        log("serving")
        while all(q.poll() is None for q in servers.processes):
            time.sleep(1)
        log("FAILED: a server ended by itself")
        return 1
    collect.everything(p, OUT)
    servers.stop()
    stop.set()
    log("done in %d s, at most %d MB of memory" % (time.time() - started, peak[0] >> 20))
    return code


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda *a: sys.exit(1))
    os.makedirs(OUT + "/steps", exist_ok=True)
    try:
        code = main()
    except Exception:
        traceback.print_exc()
        code = 1
    run("chown", "-R", os.environ.get("PARITY_OWNER", "0:0"), OUT)
    sys.exit(code)
