#!/usr/bin/env python3
"""A pretend Proxmox API: https, state in memory, every request in a log.

It knows only what the Lanista server, its dynamic inventory and the stand-in programs use. Everything it answers is the
same in every run: counters instead of random numbers, a fixed date instead of the time.

/_ctl/<command> is not part of Proxmox: the stand-in programs and the scenarios change the state with it.
"""
import base64
import hashlib
import json
import re
import ssl
import struct
import sys
import threading
import time
import urllib.parse
import uuid
from email.parser import BytesParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = "/parity/log/pve.jsonl"
GB = 1 << 30
NOW = 1767225600  # 2026-01-01
lock = threading.RLock()


class State:
    nodes = ["pve"]
    vms = {}  # vmid -> dict
    pools = {"SHARED": "Shared VMs and templates", "ADMIN": "Admin"}
    users = {}  # userid -> dict(password, groups, tokens, comment...)
    groups = {"lanista_users": "", "lanista_admins": ""}
    acl = []  # dicts: path, ugid, type, roleid, propagate
    zones = []
    vnets = []
    subnets = {}
    iso = {}  # volid -> size
    tasks = {}  # upid -> exit status
    execs = {}  # pid -> result
    fail = []  # dicts: method, path (regular expression), code, message, times
    next_pid = 1000
    next_task = 1
    next_vmid = 100


S = State


class Refuse(Exception):
    def __init__(self, code, message, errors=None):
        self.code, self.message, self.errors = code, message, errors


def new_vm(a):
    vmid = int(a.get("vmid") or next_vmid())
    vm = {"vmid": vmid, "name": "vm%d" % vmid, "node": S.nodes[0], "pool": "", "status": "running", "template": 0, "cpus": 2,
          "mem": 2, "ip": "", "os": "linux", "agent": 1, "lock": "", "snapshots": [], "exec": [], "description": "", "tags": "",
          "net": {"net0": "virtio=BC:24:11:00:%02X:%02X,bridge=vmbr1000,firewall=1" % (vmid // 256, vmid % 256)}, "running_snapshot": "current"}
    vm.update({k: v for k, v in a.items() if k != "vmid"})
    S.vms[vmid] = vm
    return vm


def next_vmid():
    while S.next_vmid in S.vms:
        S.next_vmid += 1
    return S.next_vmid


def task(kind, ident, user, node=None, status="OK"):
    upid = "UPID:%s:%08X:%08X:%08X:%s:%s:%s:" % (node or S.nodes[0], S.next_task, 1, NOW, kind, ident, user)
    S.next_task += 1
    S.tasks[upid] = status
    return upid


# ---------------------------------------------------------------------------------------------- rights


def is_admin(user):
    return user == "root@pam" or "lanista_admins" in S.users.get(user, {}).get("groups", [])


def may_pool(user, pool):
    if is_admin(user) or pool in ("SHARED",):
        return True
    groups = S.users.get(user, {}).get("groups", [])
    for a in S.acl:
        if a["path"] in ("/pool/" + pool, "/", "/pool") and (a["type"], a["ugid"]) in [("user", user)] + [("group", g) for g in groups]:
            return True
    return False


def the_vm(user, vmid, right):
    vm = S.vms.get(int(vmid))
    if vm is None:
        raise Refuse(500, "Configuration file 'nodes/%s/qemu-server/%s.conf' does not exist" % (S.nodes[0], vmid))
    if not may_pool(user, vm["pool"]):
        raise Refuse(403, "Permission check failed (/vms/%s, %s)" % (vmid, right))
    return vm


def resource(vm, full=True):
    on = vm["status"] == "running"
    r = {"id": "qemu/%d" % vm["vmid"], "type": "qemu", "vmid": vm["vmid"], "name": vm["name"], "node": vm["node"], "status": vm["status"],
         "template": vm["template"], "maxcpu": vm["cpus"], "maxmem": vm["mem"] * GB, "maxdisk": 60 * GB, "disk": 0, "diskread": 0,
         "diskwrite": 0, "netin": 0, "netout": 0, "cpu": 0.01 if on else 0, "mem": GB if on else 0, "uptime": 100 if on else 0}
    if vm["pool"] and full:
        r["pool"] = vm["pool"]
    if vm["tags"]:
        r["tags"] = vm["tags"]
    return r


def node_info(name):
    return {"id": "node/" + name, "node": name, "type": "node", "status": "online", "level": "", "cpu": 0.1, "maxcpu": 16,
            "mem": (32 if name == S.nodes[0] else 16) * GB, "maxmem": 128 * GB, "disk": 100 * GB, "maxdisk": 1000 * GB, "uptime": 100000, "ssl_fingerprint": "AA:BB"}


# ---------------------------------------------------------------------------------------------- routes

ROUTES = []


def route(method, pattern):
    def add(f):
        ROUTES.append((method, re.compile("^" + pattern + "/?$"), f))
        return f
    return add


@route("GET", "/version")
def version(q):
    return {"release": "9.0", "repoid": "0000000000000000", "version": "9.0.3"}


@route("POST", "/access/ticket")
def ticket(q):
    name = q.body.get("username", "")
    if "@" not in name:
        name += "@" + (q.body.get("realm") or "pam")
    u = S.users.get(name)
    if u is None or (q.body.get("password") != u["password"] and q.body.get("password") != "TICKET:" + name):
        raise Refuse(401, "authentication failure")
    return {"username": name, "ticket": "TICKET:" + name, "CSRFPreventionToken": "CSRF:" + name, "cap": {}}


@route("GET", "/access/users")
def users(q):
    return [{"userid": n, "enable": 1} for n in sorted(S.users)]


def the_user(name):
    if name not in S.users:
        raise Refuse(500, "no such user ('%s')" % name)
    return S.users[name]


@route("GET", "/access/users/([^/]+)")
def user_get(q, name):
    u = the_user(name)
    return {"enable": 1, "expire": 0, "groups": list(u["groups"]), "comment": u["comment"], "tokens": {t: {"privsep": 0, "expire": 0} for t in u["tokens"]}}


@route("POST", "/access/users")
def user_add(q):
    q.root()
    b = q.body
    if b["userid"] in S.users:
        raise Refuse(500, "create user failed: user '%s' already exists" % b["userid"])
    S.users[b["userid"]] = {"password": b.get("password", ""), "groups": as_list(b.get("groups")), "tokens": {}, "comment": b.get("comment", "")}


@route("PUT", "/access/users/([^/]+)")
def user_put(q, name):
    q.root()
    u = the_user(name)
    if "groups" in q.body:
        new = as_list(q.body["groups"])
        for g in new:
            if g not in S.groups:
                raise Refuse(500, "update user failed: group '%s' does not exist" % g)
        u["groups"] = sorted(set(u["groups"] + new)) if q.body.get("append") else new
    elif not q.body.get("append"):
        u["groups"] = [] if q.body.get("groups", None) is not None else u["groups"]
    u["comment"] = q.body.get("comment", u["comment"])


@route("DELETE", "/access/users/([^/]+)")
def user_del(q, name):
    q.root()
    if name not in S.users:
        raise Refuse(500, "delete user failed: user '%s' does not exist" % name)
    del S.users[name]
    S.acl = [a for a in S.acl if (a["type"], a["ugid"]) != ("user", name)]


@route("POST", "/access/users/([^/]+)/token/([^/]+)")
def token_add(q, name, token):
    u = the_user(name)
    if token in u["tokens"]:
        raise Refuse(400, "Parameter verification failed.", {"tokenid": "Token already exists."})
    u["n"] = u.get("n", 0) + 1
    u["tokens"][token] = str(uuid.uuid5(uuid.NAMESPACE_DNS, "%s!%s#%d" % (name, token, u["n"])))
    return {"full-tokenid": "%s!%s" % (name, token), "info": {"privsep": "0"}, "value": u["tokens"][token]}


@route("DELETE", "/access/users/([^/]+)/token/([^/]+)")
def token_del(q, name, token):
    if the_user(name)["tokens"].pop(token, None) is None:
        raise Refuse(500, "no such token '%s' for user '%s'" % (token, name))


@route("GET", "/access/groups")
def groups(q):
    return [{"groupid": g, "comment": c, "users": ",".join(sorted(u for u in S.users if g in S.users[u]["groups"]))} for g, c in sorted(S.groups.items())]


@route("POST", "/access/groups")
def group_add(q):
    q.root()
    if q.body["groupid"] in S.groups:
        raise Refuse(500, "create group failed: group '%s' already exists" % q.body["groupid"])
    S.groups[q.body["groupid"]] = q.body.get("comment", "")


@route("GET", "/access/groups/([^/]+)")
def group_get(q, name):
    if name not in S.groups:
        raise Refuse(500, "group '%s' does not exist" % name)
    return {"comment": S.groups[name], "members": sorted(u for u in S.users if name in S.users[u]["groups"])}


@route("DELETE", "/access/groups/([^/]+)")
def group_del(q, name):
    q.root()
    if name not in S.groups:
        raise Refuse(500, "delete group failed: group '%s' does not exist" % name)
    del S.groups[name]
    for u in S.users.values():
        u["groups"] = [g for g in u["groups"] if g != name]
    S.acl = [a for a in S.acl if (a["type"], a["ugid"]) != ("group", name)]


@route("GET", "/access/acl")
def acl_get(q):
    return S.acl


@route("PUT", "/access/acl")
def acl_put(q):
    q.root()
    b = q.body
    for kind, key in (("user", "users"), ("group", "groups"), ("token", "tokens")):
        for who in as_list(b.get(key)):
            for role in as_list(b.get("roles")):
                entry = {"path": b["path"], "type": kind, "ugid": who, "roleid": role}
                S.acl = [a for a in S.acl if {k: a[k] for k in entry} != entry]
                if str(b.get("delete", 0)).lower() not in ("1", "true"):
                    if kind == "user" and who not in S.users:
                        raise Refuse(500, "ACL update failed: user '%s' does not exist" % who)
                    S.acl.append(dict(entry, propagate=1))


@route("GET", "/pools")
def pools(q):
    name = q.args.get("poolid")
    if not name:
        return [{"poolid": p, "comment": c} for p, c in sorted(S.pools.items()) if may_pool(q.user, p)]
    if name not in S.pools:
        raise Refuse(500, "pool '%s' does not exist" % name)
    if not may_pool(q.user, name):
        raise Refuse(403, "Permission check failed (/pool/%s, Pool.Audit)" % name)
    return [{"poolid": name, "comment": S.pools[name], "members": [resource(v, False) for _, v in sorted(S.vms.items()) if v["pool"] == name]}]


@route("GET", "/pools/([^/]+)")
def pool_old(q, name):
    q.args["poolid"] = name
    return pools(q)[0]


@route("POST", "/pools")
def pool_add(q):
    q.root()
    if q.body["poolid"] in S.pools:
        raise Refuse(500, "create pool failed: pool '%s' already exists" % q.body["poolid"])
    S.pools[q.body["poolid"]] = q.body.get("comment", "")


@route("PUT", "/pools")
def pool_put(q):
    for v in as_list(q.body.get("vms")):
        S.vms[int(v)]["pool"] = "" if q.body.get("delete") else q.body["poolid"]


@route("DELETE", "/pools")
def pool_del(q):
    q.root()
    name = q.args.get("poolid")
    if name not in S.pools:
        raise Refuse(500, "delete pool failed: pool '%s' does not exist" % name)
    if any(v["pool"] == name for v in S.vms.values()):
        raise Refuse(500, "delete pool failed: pool '%s' is not empty" % name)
    del S.pools[name]
    S.acl = [a for a in S.acl if a["path"] != "/pool/" + name]


@route("GET", "/cluster/status")
def cluster(q):
    out = [{"id": "node/" + n, "ip": "127.0.0.1", "level": "", "local": int(i == 0), "name": n, "nodeid": i + 1, "online": 1, "type": "node"} for i, n in enumerate(S.nodes)]
    return ([{"id": "cluster", "name": "parity", "nodes": len(S.nodes), "quorate": 1, "type": "cluster", "version": 2}] if len(S.nodes) > 1 else []) + out


@route("GET", "/cluster/resources")
def resources(q):
    kind = q.args.get("type")
    out = []
    if kind in (None, "vm"):
        out += [resource(v) for _, v in sorted(S.vms.items()) if may_pool(q.user, v["pool"])]
    if kind in (None, "node"):
        out += [node_info(n) for n in S.nodes]
    if kind in (None, "storage"):
        out += [{"id": "storage/%s/local" % n, "type": "storage", "node": n, "storage": "local", "status": "available", "content": "iso,images", "plugintype": "dir"} for n in S.nodes]
    return out


@route("GET", "/cluster/nextid")
def nextid(q):
    if q.args.get("vmid"):
        if int(q.args["vmid"]) in S.vms:
            raise Refuse(400, "Parameter verification failed.", {"vmid": "VM %s already exists" % q.args["vmid"]})
        return q.args["vmid"]
    return str(next_vmid())


@route("GET", "/nodes")
def nodes(q):
    return [node_info(n) for n in S.nodes]


@route("GET", "/nodes/([^/]+)/status")
def node_status(q, node):
    if node not in S.nodes:
        raise Refuse(500, "hostname lookup '%s' failed" % node)
    return {"kversion": "Linux 6.14", "pveversion": "pve-manager/9.0.3", "loadavg": ["0.10", "0.20", "0.30"], "cpu": 0.1, "wait": 0, "idle": 0, "uptime": 100000,
            "cpuinfo": {"cores": 8, "cpus": 16, "model": "Parity CPU", "sockets": 1, "threads": 16, "mhz": "3000", "hvm": "1", "flags": ""},
            "memory": {"free": 96 * GB, "total": 128 * GB, "used": 32 * GB}, "swap": {"free": 0, "total": 0, "used": 0},
            "rootfs": {"avail": 900 * GB, "free": 900 * GB, "total": 1000 * GB, "used": 100 * GB}, "ksm": {"shared": 0}}


@route("GET", "/nodes/([^/]+)/version")
def node_version(q, node):
    return version(q)


@route("GET", "/nodes/([^/]+)/qemu")
def node_vms(q, node):
    return [dict(resource(v), cpus=v["cpus"]) for _, v in sorted(S.vms.items()) if v["node"] == node and may_pool(q.user, v["pool"])]


VM = "/nodes/([^/]+)/qemu/([0-9]+)"


@route("GET", VM + "/status/current")
def vm_status(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Audit")
    r = resource(v)
    r.update(cpus=v["cpus"], qmpstatus=v["status"], agent=v["agent"], ha={"managed": 0})
    if v["lock"]:
        r["lock"] = v["lock"]
    if not v["template"]:
        del r["template"]
    return r


@route("POST", VM + "/status/(start|stop|shutdown|reboot|reset|suspend|resume)")
def vm_power(q, node, vmid, action):
    v = the_vm(q.user, vmid, "VM.PowerMgmt")
    if action == "start" and v["status"] == "running":
        raise Refuse(500, "VM %s already running" % vmid)
    if action in ("reset", "reboot") and v["status"] != "running":
        raise Refuse(500, "VM %s not running" % vmid)
    if action == "shutdown" and v.get("stuck"):
        return task("qmshutdown", vmid, q.user, node, "VM quit/powerdown failed - got timeout")
    v["status"] = "running" if action in ("start", "reset", "reboot", "resume") else "stopped"
    return task("qm" + action, vmid, q.user, node)


@route("GET", VM + "/config")
def vm_config(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Audit")
    c = {"name": v["name"], "cores": v["cpus"], "sockets": 1, "memory": str(v["mem"] * 1024), "agent": "1", "ostype": "win11" if v["os"] == "windows" else "l26",
         "scsi0": "local:%s/vm-%s-disk-0.qcow2,size=60G" % (vmid, vmid), "digest": "0" * 40, "boot": "order=scsi0"}
    c.update(v["net"])
    for k in ("description", "tags", "lock"):
        if v[k]:
            c[k] = v[k]
    if v["template"]:
        c["template"] = 1
    return c


@route("(?:POST|PUT)", VM + "/config")
def vm_config_set(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Config.Options")
    for k, x in q.body.items():
        if k.startswith("net"):
            v["net"][k] = x
        elif k in ("name", "description", "tags"):
            v[k] = x
    return task("qmconfig", vmid, q.user, node)


@route("POST", VM + "/clone")
def vm_clone(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Clone")
    new = int(q.body["newid"])
    if new in S.vms:
        raise Refuse(500, "unable to create VM %d: config file already exists" % new)
    c = json.loads(json.dumps(v))
    c.update(vmid=new, name=q.body.get("name", "Copy-of-" + v["name"]), pool=q.body.get("pool", ""), description=q.body.get("description", ""), status="stopped", template=0, snapshots=[], ip="")
    S.vms[new] = c
    return task("qmclone", vmid, q.user, node)


@route("POST", VM + "/template")
def vm_template(q, node, vmid):
    the_vm(q.user, vmid, "VM.Allocate")["template"] = 1
    return task("qmtemplate", vmid, q.user, node)


@route("DELETE", VM)
def vm_delete(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Allocate")
    if v["status"] == "running":
        raise Refuse(500, "VM %s is running - destroy failed" % vmid)
    del S.vms[int(vmid)]
    return task("qmdestroy", vmid, q.user, node)


@route("GET", VM + "/snapshot")
def snapshots(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Audit")
    out, parent = [], None
    for s in v["snapshots"]:
        s = dict(s)
        if parent:
            s["parent"] = parent
        parent = s["name"]
        out.append(s)
    cur = {"name": "current", "description": "You are here!", "digest": "0" * 40, "running": int(v["status"] == "running")}
    if parent:
        cur["parent"] = parent
    return out + [cur]


@route("POST", VM + "/snapshot")
def snapshot_add(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Snapshot")
    name = q.body.get("snapname", "")
    if not re.match(r"^[A-Za-z][A-Za-z0-9_-]+$", name):
        raise Refuse(400, "Parameter verification failed.", {"snapname": "invalid format - invalid configuration ID '%s'" % name})
    if any(s["name"] == name for s in v["snapshots"]):
        return task("qmsnapshot", vmid, q.user, node, "snapshot name '%s' already used" % name)
    v["snapshots"].append({"name": name, "description": q.body.get("description", ""), "snaptime": NOW + len(v["snapshots"]), "vmstate": int(str(q.body.get("vmstate", 0)).lower() in ("1", "true"))})
    return task("qmsnapshot", vmid, q.user, node)


@route("POST", VM + "/snapshot/([^/]+)/rollback")
def snapshot_back(q, node, vmid, name):
    v = the_vm(q.user, vmid, "VM.Snapshot.Rollback")
    if not any(s["name"] == name for s in v["snapshots"]):
        raise Refuse(500, "snapshot '%s' does not exist" % name)
    return task("qmrollback", vmid, q.user, node)


@route("DELETE", VM + "/snapshot/([^/]+)")
def snapshot_del(q, node, vmid, name):
    v = the_vm(q.user, vmid, "VM.Snapshot")
    if not any(s["name"] == name for s in v["snapshots"]):
        return task("qmdelsnapshot", vmid, q.user, node, "snapshot '%s' does not exist" % name)
    v["snapshots"] = [s for s in v["snapshots"] if s["name"] != name]
    return task("qmdelsnapshot", vmid, q.user, node)


def agent(q, vmid, right="VM.GuestAgent.Audit"):
    v = the_vm(q.user, vmid, right)
    if v["status"] != "running":
        raise Refuse(500, "VM %s is not running" % vmid)
    if not v["agent"]:
        raise Refuse(500, "QEMU guest agent is not running")
    return v


@route("GET", VM + "/agent/network-get-interfaces")
def agent_net(q, node, vmid):
    v = agent(q, vmid)
    out = [{"name": "lo", "hardware-address": "00:00:00:00:00:00", "ip-addresses": [{"ip-address": "127.0.0.1", "ip-address-type": "ipv4", "prefix": 8}]}]
    ips = as_list(v["ip"])
    out.append({"name": "eth0", "hardware-address": "bc:24:11:00:00:01", "ip-addresses": [{"ip-address": i, "ip-address-type": "ipv4", "prefix": 24} for i in ips]})
    return {"result": out}


@route("GET", VM + "/agent/get-osinfo")
def agent_os(q, node, vmid):
    if agent(q, vmid)["os"] == "windows":
        return {"result": {"id": "mswindows", "name": "Microsoft Windows", "pretty-name": "Windows Server 2022 Standard", "version": "Microsoft Windows Server 2022", "version-id": "2022", "machine": "x86_64", "kernel-release": "20348", "kernel-version": "10.0"}}
    return {"result": {"id": "debian", "name": "Debian GNU/Linux", "pretty-name": "Debian GNU/Linux 13 (trixie)", "version": "13 (trixie)", "version-id": "13", "machine": "x86_64", "kernel-release": "6.12", "kernel-version": "#1 SMP"}}


CANNED = [("tailscale status --json --peers=false", 0, '{"missing":true}\n', ""),
          ("Win32_OperatingSystem", 0, "Microsoft Windows Server 2022 Standard\r\n", ""),
          ("slmgr.vbs", 0, "License Status: Licensed\r\nTimebased activation expiration: 60204 minute(s) (42 day(s))\r\nRemaining Windows rearm count: 5\r\n", ""),
          ("Get-HotFix", 0, "2025-12-10\r\n", "")]


@route("POST", VM + "/agent/exec")
def agent_exec(q, node, vmid):
    v = agent(q, vmid, "VM.GuestAgent.Unrestricted")
    command = q.body.get("command")
    text = command if isinstance(command, str) else " ".join(command)
    code, out, err = 0, "", ""
    for pattern, code_, out_, err_ in [tuple(e) for e in v["exec"]] + CANNED:
        if re.search(pattern, text):
            code, out, err = code_, out_, err_
            break
    S.next_pid += 1
    S.execs[S.next_pid] = {"exited": 1, "exitcode": code, "out-data": out, "err-data": err}
    return {"pid": S.next_pid}


@route("GET", VM + "/agent/exec-status")
def agent_exec_status(q, node, vmid):
    agent(q, vmid)
    return S.execs.get(int(q.args.get("pid", 0))) or {"exited": 0}


@route("POST", VM + "/vncproxy")
def vncproxy(q, node, vmid):
    v = the_vm(q.user, vmid, "VM.Console")
    port = str(5900 + int(vmid) % 100)
    return {"cert": "none", "port": port, "ticket": "PVEVNC:%s:%s" % (vmid, port), "upid": task("vncproxy", vmid, q.user, node), "user": q.user, "password": "vnc-%s" % v["vmid"]}


@route("GET", "/nodes/([^/]+)/tasks")
def tasks(q, node):
    return []


@route("GET", "/nodes/([^/]+)/tasks/([^/]+)/status")
def task_status(q, node, upid):
    if upid not in S.tasks:
        raise Refuse(500, "no such task")
    p = upid.split(":")
    return {"upid": upid, "node": p[1], "pid": 1, "pstart": 1, "starttime": NOW, "type": p[5], "id": p[6], "user": p[7], "status": "stopped", "exitstatus": S.tasks[upid]}


@route("GET", "/nodes/([^/]+)/tasks/([^/]+)/log")
def task_log(q, node, upid):
    return [{"n": 1, "t": "TASK " + S.tasks.get(upid, "OK")}]


@route("GET", "/nodes/([^/]+)/storage")
def storages(q, node):
    return [storage(q, node, "local")]


@route("GET", "/storage")
def storages_all(q):
    return [{"storage": "local", "type": "dir", "content": "iso,images", "path": "/var/lib/vz"}]


@route("GET", "/nodes/([^/]+)/storage/([^/]+)/status")
def storage(q, node, name):
    if name != "local":
        raise Refuse(500, "storage '%s' does not exist" % name)
    return {"storage": "local", "type": "dir", "content": "iso,images,vztmpl", "active": 1, "enabled": 1, "shared": 0, "avail": 900 * GB, "used": 100 * GB, "total": 1000 * GB, "used_fraction": 0.1}


@route("GET", "/nodes/([^/]+)/storage/([^/]+)/content")
def content(q, node, name):
    return [{"volid": v, "size": s, "format": v.rsplit(".", 1)[-1], "content": "iso", "ctime": NOW} for v, s in sorted(S.iso.items())]


@route("DELETE", "/nodes/([^/]+)/storage/([^/]+)/content/(.+)")
def content_del(q, node, name, vol):
    if vol not in S.iso:
        raise Refuse(500, "volume '%s' does not exist" % vol)
    del S.iso[vol]
    return task("imgdel", vol.replace(":", "_"), q.user, node)


@route("POST", "/nodes/([^/]+)/storage/([^/]+)/upload")
def upload(q, node, name):
    S.iso["%s:iso/%s" % (name, q.body["filename"]["name"])] = q.body["filename"]["size"]
    return task("imgcopy", "", q.user, node)


@route("POST", "/nodes/([^/]+)/storage/([^/]+)/download-url")
def download(q, node, name):
    if q.body["filename"].startswith("exists"):
        raise Refuse(400, "refusing to override existing file '%s'" % q.body["filename"])
    S.iso["%s:iso/%s" % (name, q.body["filename"])] = 4242
    return task("download", q.body["filename"], q.user, node)


def listing(name, items, key):
    @route("GET", "/cluster/sdn/" + name)
    def get(q):
        return getattr(S, name)

    @route("GET", "/cluster/sdn/" + name + "/([^/]+)")
    def one(q, ident):
        for x in getattr(S, name):
            if x[key] == ident:
                return x
        raise Refuse(500, "sdn %s '%s' does not exist" % (items, ident))

    @route("POST", "/cluster/sdn/" + name)
    def add(q):
        q.root()
        if any(x[key] == q.body[key] for x in getattr(S, name)):
            raise Refuse(500, "create sdn %s object failed: sdn %s object ID '%s' already defined" % (items, items, q.body[key]))
        getattr(S, name).append(dict(q.body))

    @route("DELETE", "/cluster/sdn/" + name + "/([^/]+)")
    def remove(q, ident):
        q.root()
        one(q, ident)
        setattr(S, name, [x for x in getattr(S, name) if x[key] != ident])


listing("zones", "zone", "zone")
listing("vnets", "vnet", "vnet")


@route("GET", "/cluster/sdn/vnets/([^/]+)/subnets")
def subnets(q, vnet):
    return S.subnets.get(vnet, [])


@route("POST", "/cluster/sdn/vnets/([^/]+)/subnets")
def subnet_add(q, vnet):
    S.subnets.setdefault(vnet, []).append(dict(q.body))


@route("PUT", "/cluster/sdn")
def sdn_apply(q):
    q.root()
    return task("reloadnetworkall", "", q.user)


# ---------------------------------------------------------------------------------------------- not Proxmox


def ctl(command, a):
    if command == "vm-add":
        return new_vm(a)
    if command == "vm-set":  # by name or vmid
        for v in S.vms.values():
            if v["name"] == a.get("name") or v["vmid"] == a.get("vmid"):
                v.update({k: x for k, x in a.items() if k not in ("vmid", "name")})
        return True
    if command == "vm-delete":
        S.vms = {i: v for i, v in S.vms.items() if v["name"] != a.get("name") and v["pool"] != a.get("pool")}
        return True
    if command == "fail":
        S.fail.append(dict({"method": "", "code": 500, "message": "parity: a failure", "times": 1}, **a))
        return True
    if command == "fail-none":
        S.fail = []
        return True
    if command == "nodes":
        S.nodes = a["nodes"]
        return True
    if command == "sdn-zone":  # an administrator makes it by hand on a cluster
        S.zones.append(a)
        return True
    if command == "iso-add":
        S.iso[a["volid"]] = a.get("size", 1)
        return True
    if command == "password":
        S.users.setdefault(a["user"], {"password": "", "groups": [], "tokens": {}, "comment": ""})["password"] = a["password"]
        return True
    if command == "dump":
        return {"nodes": S.nodes, "vms": S.vms, "pools": S.pools, "users": S.users, "groups": S.groups, "acl": sorted(S.acl, key=json.dumps), "zones": S.zones, "vnets": S.vnets, "subnets": S.subnets, "iso": S.iso}
    raise Refuse(400, "no such command " + command)


def as_list(v):
    if v is None or v == "":
        return []
    return [x for x in (v if isinstance(v, list) else str(v).split(",")) if x]


class Request:
    def __init__(self, user, args, body):
        self.user, self.args, self.body = user, args, body

    def root(self):
        if self.user != "root@pam":
            raise Refuse(403, "Permission check failed (/, Sys.Modify)")


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "pve-api-daemon/3.0"
    sys_version = ""

    def log_message(self, *a):
        pass

    def who(self):
        auth = self.headers.get("Authorization", "")
        m = re.match(r"PVEAPIToken=([^!]+)!([^=]+)=(.+)$", auth)
        if m:
            user, token, secret = m.groups()
            if S.users.get(user, {}).get("tokens", {}).get(token) == secret:
                return user
            raise Refuse(401, "no such token '%s' for user '%s'" % (token, user))
        m = re.search(r"PVEAuthCookie=TICKET:([^;]+)", urllib.parse.unquote(self.headers.get("Cookie", "")))
        if m and m.group(1) in S.users:
            return m.group(1)
        raise Refuse(401, "No ticket")

    def read_body(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n) if n else b""
        kind = self.headers.get("Content-Type", "")
        if kind.startswith("multipart/"):
            msg = BytesParser().parsebytes(b"Content-Type: " + kind.encode() + b"\r\n\r\n" + raw)
            out = {}
            for part in msg.get_payload():
                name, data = part.get_param("name", header="content-disposition"), part.get_payload(decode=True)
                fname = part.get_filename()
                out[name] = {"name": fname, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()} if fname else data.decode()
            return out
        if kind.startswith("application/json"):
            return json.loads(raw or b"{}")
        return {k: v[0] if len(v) == 1 else v for k, v in urllib.parse.parse_qs(raw.decode(), keep_blank_values=True).items()}

    def handle_any(self):
        url = urllib.parse.urlsplit(self.path)
        args = {k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()}
        path = urllib.parse.unquote(url.path)
        body = self.read_body()
        if path.startswith("/_ctl/"):
            with lock:
                try:
                    return self.answer(200, "OK", {"data": ctl(path[6:], body)})
                except Refuse as r:
                    return self.answer(r.code, r.message, {"data": None})
        path = re.sub("^/api2/(json|extjs)", "", path)
        if self.headers.get("Upgrade", "").lower() == "websocket":
            return self.websocket(path, args)
        user = "-"
        code, message, data = 200, "OK", {"data": None}
        with lock:
            try:
                if path != "/access/ticket":
                    user = self.who()
                for f in list(S.fail):
                    if (not f["method"] or f["method"] == self.command) and re.search(f["path"], path):
                        f["times"] -= 1
                        if f["times"] <= 0:
                            S.fail.remove(f)
                        raise Refuse(f["code"], f["message"])
                for method, pattern, f in ROUTES:
                    m = pattern.match(path)
                    if m and re.fullmatch(method, self.command):
                        data = {"data": f(Request(user, args, body), *m.groups())}
                        break
                else:
                    raise Refuse(501, "Method '%s %s' not implemented" % (self.command, path))
            except Refuse as r:
                code, message = r.code, r.message
                if r.errors:
                    data["errors"] = r.errors
            write_log({"user": user, "method": self.command, "path": path, "args": args, "body": body, "code": code, "message": message})
        self.answer(code, message, data)

    do_GET = do_POST = do_PUT = do_DELETE = handle_any

    def answer(self, code, message, data):
        raw = json.dumps(data).encode()
        self.send_response(code, message.replace("\n", " "))
        self.send_header("Content-Type", "application/json;charset=UTF-8")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def websocket(self, path, args):
        """The console: greets like VNC, then sends back what it gets."""
        write_log({"user": "websocket", "method": "GET", "path": path, "args": args, "body": {}, "code": 101, "message": "",
                   "cookie": bool(self.headers.get("Cookie")), "authorization": bool(self.headers.get("Authorization"))})
        key = self.headers["Sec-WebSocket-Key"]
        self.send_response(101, "Switching Protocols")
        self.send_header("Upgrade", "websocket")
        self.send_header("Connection", "Upgrade")
        self.send_header("Sec-WebSocket-Accept", base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode())
        if self.headers.get("Sec-WebSocket-Protocol"):
            self.send_header("Sec-WebSocket-Protocol", "binary")
        self.end_headers()
        self.close_connection = True

        def send(op, data):
            self.wfile.write(bytes([0x80 | op]) + (bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack(">H", len(data))) + data)
            self.wfile.flush()
        send(2, b"RFB 003.008\n")
        while True:
            h = self.rfile.read(2)
            if len(h) < 2:
                return
            op, n = h[0] & 15, h[1] & 127
            if n == 126:
                n = struct.unpack(">H", self.rfile.read(2))[0]
            mask = self.rfile.read(4)
            data = bytes(b ^ mask[i % 4] for i, b in enumerate(self.rfile.read(n)))
            if op == 8:
                send(8, data[:2])
                return
            send(op if op != 9 else 10, data)


log_file = open(LOG, "a", buffering=1)


def write_log(entry):
    log_file.write(json.dumps(entry) + "\n")


class Server(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 128


if __name__ == "__main__":
    S.users["root@pam"] = {"password": "parity-root", "groups": [], "tokens": {}, "comment": ""}
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain("/parity/pve.pem", "/parity/pve.key")
    server = Server(("127.0.0.1", 8006), Handler)
    server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    server.serve_forever()
