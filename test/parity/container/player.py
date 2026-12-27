"""Plays the scenario files (test/parity/scenario/*.txt) and records what happened. The format is explained in README.md."""
import base64
import gzip
import hashlib
import http.client
import io
import json
import os
import re
import shlex
import socket
import sqlite3
import ssl
import struct
import subprocess
import tarfile
import threading
import time
import urllib.request
import zipfile

ROOT = "/opt/lanista"
FIXTURES = "/parity/src/fixtures"
METHODS = {"GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"}
DIRECTIVES = {"wait", "pve", "command", "sh", "sql", "sql_check", "restart", "parallel", "websocket", "set", "sleep"}
HEADERS = ("content-type", "content-disposition", "content-encoding", "location", "cache-control", "set-cookie", "www-authenticate", "vary", "x-frame-options",
           "x-content-type-options", "x-xss-protection", "content-security-policy", "retry-after", "referrer-policy", "allow", "content-range", "accept-ranges", "upgrade")
TLS = ssl._create_unverified_context()


class ScenarioError(Exception):
    pass


# ------------------------------------------------------------------------------------------------ reading the files


def read_scenario(path):
    """A list of steps: {"line", "words", "options": [(name, value)], "steps": [...] for parallel}."""
    steps, stack = [], None
    text = re.sub(r"\\\n\s*", " ", open(path).read())
    for number, line in enumerate(text.split("\n"), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        indent = len(line) - len(line.lstrip())
        line = line.strip()
        if indent == 0:
            step = {"line": line, "at": "%s:%d" % (os.path.basename(path), number), "options": []}
            stack = step
            if line.split()[0] == "parallel":
                step["steps"] = []
            steps.append(step)
        elif "steps" in steps[-1] and indent <= 2 and is_step(line):
            stack = {"line": line, "at": "%s:%d" % (os.path.basename(path), number), "options": []}
            steps[-1]["steps"].append(stack)
        else:
            m = re.match(r"(\w+)\s*(.*?)\s*=\s*(.*)$", line) if not re.match(r"^\w+$", line) else None
            stack["options"].append((m.group(1), m.group(2), m.group(3)) if m else tuple(line.split(None, 1) + ["", ""])[:3])
    return steps


def is_step(line):
    w = line.split()
    return len(w) > 1 and (w[1] in METHODS or w[0] in DIRECTIVES)


# ------------------------------------------------------------------------------------------------ files to send


def tree(folder):
    for base, dirs, files in os.walk(folder):
        dirs.sort()
        for f in sorted(files):
            p = os.path.join(base, f)
            yield os.path.relpath(p, os.path.dirname(folder)), open(p, "rb").read()


def pack_tar(entries, gz):
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.GNU_FORMAT) as t:
        seen = set()
        for name, data in entries:
            parts = name.split("/")[:-1]
            for i in range(1, len(parts) + 1):
                d = "/".join(parts[:i])
                if d not in seen and not d.startswith(".."):
                    seen.add(d)
                    info = tarfile.TarInfo(d)
                    info.type, info.mode, info.mtime = tarfile.DIRTYPE, 0o755, 1767225600
                    t.addfile(info)
            info = tarfile.TarInfo(name)
            info.mode, info.mtime = 0o644, 1767225600
            if isinstance(data, str):  # a link to there
                info.type, info.linkname = tarfile.SYMTYPE, data
                t.addfile(info)
            else:
                info.size = len(data)
                t.addfile(info, io.BytesIO(data))
    return gzip.compress(raw.getvalue(), mtime=0) if gz else raw.getvalue()


def content(spec):
    """tar:folder, targz:folder, zip:folder, contents:folder (a tar.gz without the top folder), outside: and link: (archives that try to break out; outsidetar: and linktar: without gzip), zeros:N, a file name in
    fixtures/, or text:..."""
    kind, _, arg = spec.partition(":")
    folder = os.path.join(FIXTURES, arg)
    if kind == "tar":
        return pack_tar(tree(folder), False)
    if kind == "targz":
        return pack_tar(tree(folder), True)
    if kind == "contents":
        return pack_tar([(n.split("/", 1)[1], d) for n, d in tree(folder)], True)
    if kind == "zip":
        raw = io.BytesIO()
        with zipfile.ZipFile(raw, "w") as z:
            for n, d in tree(folder):
                z.writestr(zipfile.ZipInfo(n, (2026, 1, 1, 0, 0, 0)), d)
        return raw.getvalue()
    if kind in ("outside", "outsidetar"):
        return pack_tar(list(tree(folder)) + [("../../parity-outside", b"outside")], kind == "outside")
    if kind in ("link", "linktar"):
        return pack_tar(list(tree(folder)) + [(os.path.basename(arg) + "/link", "/etc/passwd")], kind == "link")
    if kind == "zeros":
        return bytes(int(arg))
    if kind == "text":
        return arg.encode().decode("unicode_escape").encode()
    return open(os.path.join(FIXTURES, spec), "rb").read()


# ------------------------------------------------------------------------------------------------ playing


class Player:
    def __init__(self, servers, log):
        self.servers = servers  # restart(config)
        self.log = log
        self.vars = {}
        self.ids = {}  # record ID -> "table:name"
        self.counts = {}
        self.offsets = {"pve": 0, "commands": 0}
        self.db = None

    # -- the state behind the server

    def database(self):
        if self.db is None:
            self.db = sqlite3.connect("file:%s/db/data.db?mode=ro" % ROOT, uri=True, timeout=10, isolation_level=None)
            self.db.row_factory = sqlite3.Row
        return self.db

    NAMES = {"users": "userID", "ranges": "rangeID", "groups": "name", "templates": "name", "blueprints": "blueprintID", "sources": "sourceID", "vms": "name", "tailnets": "name",
             "golden_ranges": "name", "exercises": "name", "_superusers": "email", "_collections": "name"}

    def collect_ids(self):
        """Gives every record ID a name that is the same in every run, so that compare.py can prove that the same record stands in the same place."""
        db = self.database()
        for (table,) in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").fetchall():
            columns = {r[1] for r in db.execute("PRAGMA table_info(`%s`)" % table)}
            if "id" not in columns:
                continue
            name = self.NAMES.get(table) if self.NAMES.get(table) in columns else None
            for r in db.execute("SELECT id, %s AS n FROM `%s` ORDER BY rowid" % ("`%s`" % name if name else "''", table)).fetchall():
                if not isinstance(r["id"], str) or not r["id"] or r["id"] in self.ids:  # those of the activity log are numbers
                    continue
                if name:
                    self.ids[r["id"]] = "%s:%s" % (table, r["n"])
                else:
                    self.counts[table] = self.counts.get(table, 0) + 1
                    self.ids[r["id"]] = "%s:%d" % (table, self.counts[table])

    def running(self):
        """Stand-ins that still run."""
        n = 0
        for pid in os.listdir("/parity/run"):
            if os.path.exists("/proc/" + pid):
                n += 1
            else:
                try:
                    os.remove("/parity/run/" + pid)
                except OSError:
                    pass
        return n

    def quiet(self, limit=60):
        """Waits until no stand-in runs and the logs stop growing."""
        end, last = time.time() + limit, None
        while time.time() < end:
            now = (self.running(), os.path.getsize("/parity/log/pve.jsonl"), os.path.getsize("/parity/log/commands.jsonl"))
            if now == last and now[0] == 0:
                return
            last = now
            time.sleep(0.025)
        raise ScenarioError("the server does not come to rest")

    def settle(self, limit=90):
        """Waits until no range is being changed and no log is open."""
        end = time.time() + limit
        while time.time() < end:
            time.sleep(0.3)
            busy = self.database().execute("SELECT (SELECT count(*) FROM ranges WHERE rangeState IN ('DEPLOYING','DESTROYING','WAITING')) + (SELECT count(*) FROM logs WHERE status IN ('running',''))").fetchone()[0]
            if not busy and not self.running():
                return self.quiet()
        raise ScenarioError("ranges are still being changed")

    def new_log(self):
        out = {}
        for name in self.offsets:
            with open("/parity/log/%s.jsonl" % name) as f:
                f.seek(self.offsets[name])
                raw = f.read()
            raw = raw[:raw.rfind("\n") + 1]
            self.offsets[name] += len(raw.encode())
            entries = [json.loads(line) for line in raw.splitlines()]
            if entries:
                out[name] = entries
        return out

    # -- steps

    def fill(self, text):
        def value(m):
            if m.group(1) not in self.vars:
                raise ScenarioError("unknown variable %s" % m.group(1))
            v = self.vars[m.group(1)]
            return v if isinstance(v, str) else json.dumps(v)
        return re.sub(r"\$\{([^}]+)\}", value, text)

    def play(self, steps, subject):
        out = []
        for step in steps:
            started = time.time()
            try:
                result = self.step(step)
            except (ScenarioError, OSError, KeyError, ValueError, IndexError, sqlite3.Error) as e:
                error = ScenarioError("%s: %s: %s: %s" % (step["at"], step["line"], type(e).__name__, e))
                error.steps = out
                raise error
            if result is None:
                continue
            result["at"] = step["at"].split(":")[0]
            waits = [o[0] for o in step["options"]]
            if "racy" in waits:
                result["racy"] = True
            if "nowait" not in waits:
                self.quiet()
                self.collect_ids()
                result["log"] = self.new_log()
            took = time.time() - started
            if took > 3:
                self.log("  %5.1f s  %s" % (took, step["line"][:100]))
            out.append(result)
        return out

    def step(self, step):
        words = step["line"].split(None, 1)
        rest = words[1] if len(words) > 1 else ""
        name = words[0]
        if name == "wait":
            self.settle(int(rest or 90))
            return {"step": step["line"], "background": True}
        if name == "sleep":
            time.sleep(float(rest))
            return None
        if name == "set":
            k, v = rest.split("=", 1)
            self.vars[k.strip()] = self.fill(v.strip())
            return None
        if name == "pve":
            command, _, data = self.fill(rest).partition(" ")
            req = urllib.request.Request("https://127.0.0.1:8006/_ctl/" + command, (data or "{}").encode(), {"Content-Type": "application/json"})
            with urllib.request.urlopen(req, context=TLS) as r:
                answer = json.load(r)["data"]
            for o in step["options"]:
                if o[0] == "save":
                    self.vars[o[1]] = dig(answer, o[2])
            return None
        if name == "command":
            rules = [json.loads(self.fill(rest))] if rest else []
            with open("/parity/control/rules.json", "r+") as f:
                old = json.load(f) if rules else []
                f.seek(0)
                f.truncate()
                json.dump([r for r in old if r.get("times", 1) > 0] + rules, f)
            return None
        if name == "sh":
            r = subprocess.run(["/bin/bash", "-c", self.fill(rest)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            return {"step": step["line"], "exit": r.returncode, "output": r.stdout}
        if name == "sql":
            db = sqlite3.connect(ROOT + "/db/data.db", timeout=10)
            db.create_function("encrypt", 1, encrypt)
            with db:
                db.execute(self.fill(rest))
            db.close()
            return None
        if name == "sql_check":
            return {"step": step["line"], "result": self.database().execute(self.fill(rest)).fetchone()[0]}
        if name == "restart":
            self.db = None
            self.servers.restart(json.loads(rest) if rest else {})
            return {"step": step["line"], "background": True}
        if name == "parallel":
            return self.parallel(step)
        if name == "websocket":
            return self.websocket(step, self.fill(rest))
        return self.request(step)

    def parallel(self, step):
        results, errors = [None] * len(step["steps"]), []

        def one(i, s):
            try:
                results[i] = self.request(s)
            except Exception as e:
                errors.append("%s: %s" % (s["line"], e))
        threads = [threading.Thread(target=one, args=(i, s)) for i, s in enumerate(step["steps"])]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        if errors:
            raise ScenarioError("; ".join(errors))
        return {"step": step["line"], "parallel": results}

    def request(self, step):
        parts = self.fill(step["line"]).split(None, 3)
        who, method, path, data = (parts + [None])[:4] if len(parts) < 4 else parts
        if method not in METHODS:
            raise ScenarioError("this is not a step")
        headers, body, saves, until, form, files = {}, None, [], None, [], []
        user, _, port = who.partition("@")
        if user.endswith("+token"):
            headers["Authorization"] = self.vars["token." + user[:-6]]
        elif user != "nobody":
            headers["X-API-KEY"] = self.vars["key." + user]
        if data is not None:
            headers["Content-Type"], body = "application/json", data.encode()
        for o in step["options"]:
            kind, name, value = (tuple(o) + ("", ""))[:3]
            value = self.fill(value)
            if kind == "save":
                saves.append((name, value))
            elif kind == "header":
                headers[name] = value
            elif kind == "provision" and port == "admin" and path == "/api/v2/user/provision-oauth2":
                # The offline fixture represents the user-side server's normal handoff.
                headers["X-Internal-Token"] = encrypt(f"{value}|false|{int(time.time())}")
            elif kind == "form":
                form.append((name, value))
            elif kind == "file":
                spec, _, filename = value.partition(" as ")
                files.append((name, filename or os.path.basename(spec.partition(":")[2] or spec), content(spec)))
            elif kind == "data":
                body = content(value or name)
                headers.setdefault("Content-Type", "application/octet-stream")
            elif kind == "until":
                until = (name, value)
            elif kind not in ("nowait", "racy"):
                raise ScenarioError("unknown option " + kind)
        if form or files:
            headers["Content-Type"], body = multipart(form, files)
        end = time.time() + 30
        while True:
            answer = self.send(port, method, path, headers, body)
            if until is None or (dig(answer.get("body"), until[0], None) or "") == until[1] or str(dig(answer.get("body"), until[0], None)).lower() == until[1]:
                break
            if time.time() > end:
                self.log("  %s never became %s: %s" % (until[0], until[1], step["line"][:120]))
                answer["never"] = "%s = %s" % until
                break
            time.sleep(0.2)
        for name, where in saves:
            try:
                self.vars[name] = dig(answer["body"], where)
            except (KeyError, IndexError, TypeError):
                self.vars[name] = "missing-" + re.sub(r"\W", "-", name)  # go on: compare.py shows what this answer lacks
                self.log("  no %s in the answer to %s" % (where, step["line"][:120]))
        return dict({"step": step["line"]}, **answer)

    def send(self, port, method, path, headers, body):
        c = http.client.HTTPSConnection("127.0.0.1", 8081 if port == "admin" else 8080, context=TLS, timeout=40)
        c.putrequest(method, path, skip_accept_encoding=True)
        for k, v in headers.items():
            c.putheader(k, v)
        if body is not None or method in ("POST", "PUT", "PATCH"):
            c.putheader("Content-Length", str(len(body or b"")))
        try:
            c.endheaders(body)
        except (BrokenPipeError, ConnectionResetError):
            pass  # the server may refuse a large body before it is complete
        try:
            r = c.getresponse()
            raw = r.read()
        except (http.client.HTTPException, ConnectionError) as e:
            return {"broken": type(e).__name__}
        finally:
            c.close()
        kept = {}
        for k, v in r.getheaders():
            if k.lower() in HEADERS or k.lower().startswith("access-control-"):
                kept[k.lower()] = kept[k.lower()] + " | " + v if k.lower() in kept else v
        return {"status": r.status, "headers": kept, "body": readable(raw, kept.get("content-type", ""))}

    def websocket(self, step, line):
        """websocket /path [text to send]: records the answer to the upgrade and the messages up to the echo of the text."""
        path, _, text = line.partition(" ")
        s = TLS.wrap_socket(socket.create_connection(("127.0.0.1", 8080), 20))
        extra = "".join("%s: %s\r\n" % (o[1], self.fill(o[2])) for o in step["options"] if o[0] == "header")
        s.sendall(("GET %s HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: %s\r\n%s\r\n" % (path, base64.b64encode(b"parity-parity-16").decode(), extra)).encode())
        f = s.makefile("rb")
        status = int(f.readline().split()[1])
        headers = {}
        for h in iter(f.readline, b"\r\n"):
            k, _, v = h.decode().partition(":")
            if k.lower() in HEADERS or k.lower().startswith("sec-websocket"):
                headers[k.lower()] = v.strip()
            if k.lower() == "content-length":
                size = int(v)
        out = {"step": step["line"], "status": status, "headers": headers}
        if status != 101:
            out["body"] = readable(f.read(size), headers.get("content-type", ""))
            s.close()
            return out

        def frame():
            h = f.read(2)
            if len(h) < 2:
                return None, b""
            n = h[1] & 127
            if n >= 126:
                n = struct.unpack(">H" if n == 126 else ">Q", f.read(2 if n == 126 else 8))[0]
            return h[0] & 15, f.read(n)
        messages = []
        if text:
            op, data = frame()
            messages.append([op, data.decode("latin1")])
            s.sendall(bytes([0x82, 0x80 | len(text)]) + bytes(4) + text.encode())
        while True:
            op, data = frame()
            if op is None:
                messages.append("closed")
                break
            if op == 9:  # a ping may come at any time
                continue
            messages.append([op, data[2:].decode("latin1") if op == 8 else data.decode("latin1"), struct.unpack(">H", data[:2])[0] if op == 8 and len(data) > 1 else None])
            if op == 8 or (text and data == text.encode()):
                break
        s.close()
        out["messages"] = messages
        return out


# ------------------------------------------------------------------------------------------------ helpers


NOTHING = object()


def dig(value, path, default=NOTHING):
    """a.b.0 in an answer; "a.name=x.id" finds the entry of a list by a field."""
    try:
        for p in [p for p in path.split(".") if p]:
            if isinstance(value, list) and "=" in p:
                k, v = p.split("=", 1)
                value = next(x for x in value if str(x.get(k)) == v)
            else:
                value = value[int(p)] if isinstance(value, list) else value[p]
        return value
    except (KeyError, IndexError, TypeError, ValueError, StopIteration):
        if default is NOTHING:
            raise KeyError(path)
        return default


def multipart(form, files):
    b = "parity-boundary-7c1f"
    out = b""
    for k, v in form:
        out += ("--%s\r\nContent-Disposition: form-data; name=\"%s\"\r\n\r\n%s\r\n" % (b, k, v)).encode()
    for k, name, data in files:
        out += ("--%s\r\nContent-Disposition: form-data; name=\"%s\"; filename=\"%s\"\r\nContent-Type: application/octet-stream\r\n\r\n" % (b, k, name)).encode() + data + b"\r\n"
    return "multipart/form-data; boundary=" + b, out + ("--%s--\r\n" % b).encode()


def readable(raw, kind):
    if raw[:4] == b"PK\x03\x04" or raw[:4] == b"PK\x05\x06":
        with zipfile.ZipFile(io.BytesIO(raw)) as z:
            return {"zip": [{"name": i.filename, "mode": "%o" % (i.external_attr >> 16), "content": readable(z.read(i), "")} for i in z.infolist()]}
    if raw[:2] == b"\x1f\x8b":
        raw = gzip.decompress(raw)
        try:
            with tarfile.open(fileobj=io.BytesIO(raw)) as t:
                return {"tar.gz": sorted(({"name": m.name, "mode": "%o" % m.mode, "type": m.type.decode(), "content": readable(t.extractfile(m).read(), "") if m.isfile() else m.linkname} for m in t), key=lambda x: x["name"])}
        except tarfile.TarError:
            pass
    try:
        text = raw.decode()
    except UnicodeDecodeError:
        return {"binary": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}
    if "json" in kind:
        try:
            return json.loads(text)
        except ValueError:
            pass
    if len(text) > 100000:
        return {"text": len(text), "sha256": hashlib.sha256(raw).hexdigest()}
    return text


KEY = b"parity-database-encryption-key32"


def encrypt(text):
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    nonce = os.urandom(12)
    return base64.b64encode(nonce + AESGCM(KEY).encrypt(nonce, text.encode(), None)).decode()


def decrypt(text):
    from cryptography.exceptions import InvalidTag
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    try:
        raw = base64.b64decode(text, validate=True)
        return AESGCM(KEY).decrypt(raw[:12], raw[12:], None).decode() if len(raw) > 28 else None
    except (InvalidTag, ValueError):
        return None
