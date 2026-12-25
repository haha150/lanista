"""Writes down what the run left behind: the database, the files, the state of Proxmox."""
import hashlib
import grp
import json
import os
import pwd
import sqlite3
import stat

import player

# Too large or not ours: SQLite's own files, and what boot.py copied (listed as one hash per file below)
SKIP = ("/opt/lanista/db/data.db", "/opt/lanista/db/auxiliary.db", "/opt/lanista/lanista-server")
FOLDERS = ("/opt/lanista", "/etc/wireguard", "/etc/network", "/etc/lanista", "/etc/systemd/system", "/tmp", "/home")


def everything(p, out):
    p.db = None
    save(out + "/database.json", database(p.database()))
    save(out + "/ids.json", p.ids)
    save(out + "/files.json", files())
    save(out + "/proxmox.json", json.loads(ctl("dump")))
    os.system("cp /parity/log/*.jsonl %s/" % out)


def ctl(command):
    import ssl
    import urllib.request
    with urllib.request.urlopen(urllib.request.Request("https://127.0.0.1:8006/_ctl/" + command, b"{}", {"Content-Type": "application/json"}), context=ssl._create_unverified_context()) as r:
        return json.dumps(json.load(r)["data"])


def save(path, data):
    with open(path, "w") as f:
        json.dump(data, f, indent=1, sort_keys=True)


def database(db):
    out = {}
    db.row_factory = sqlite3.Row
    for r in db.execute("SELECT name, sql FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").fetchall():
        rows = []
        for row in db.execute("SELECT * FROM `%s`" % r["name"]):
            rows.append({k: value(row[k]) for k in row.keys()})
        indexes = [i["sql"] for i in db.execute("SELECT sql FROM sqlite_master WHERE type='index' AND tbl_name=? AND sql IS NOT NULL ORDER BY name", (r["name"],))]
        out[r["name"]] = {"sql": r["sql"], "indexes": indexes, "rows": rows}
    return out


def value(v):
    if isinstance(v, bytes):
        return "bytes:" + v.hex()
    if isinstance(v, str):
        plain = player.decrypt(v) if len(v) >= 40 and not v.startswith(("$", "{", "[")) else None
        if plain is not None:
            return "encrypted:" + plain  # proves that the other server can read it
        if v[:1] in "{[":
            try:
                return {"json": json.loads(v)}
            except ValueError:
                pass
    return v


def files():
    out = {}
    for folder in FOLDERS:
        for base, dirs, names in os.walk(folder):
            dirs.sort()
            for n in [""] + names:
                path = os.path.join(base, n) if n else base
                if path.startswith(SKIP):
                    continue
                out[path] = describe(path)
            dirs[:] = [d for d in dirs if d != ".git" and not os.path.islink(os.path.join(base, d))]
    return out


def describe(path):
    s = os.lstat(path)
    entry = {"mode": stat.filemode(s.st_mode), "owner": name(pwd.getpwuid, s.st_uid) + ":" + name(grp.getgrgid, s.st_gid)}
    if stat.S_ISLNK(s.st_mode):
        entry["link"] = os.readlink(path)
    elif stat.S_ISREG(s.st_mode):
        raw = open(path, "rb").read()
        same = original(path)
        if same is not None and same == raw:
            entry["content"] = "as installed"
        else:
            entry["content"] = player.readable(raw, "json" if path.endswith(".json") else "")
    return entry


def original(path):
    for here, there in (("/opt/lanista/ansible/", "/repo/lanista-server/ansible/"), ("/opt/lanista/packer/", "/repo/lanista-server/packer/")):
        if path.startswith(here) and os.path.exists(there + path[len(here):]):
            return open(there + path[len(here):], "rb").read()
    return None


def name(lookup, ident):
    try:
        return lookup(ident)[0]
    except KeyError:
        return str(ident)
