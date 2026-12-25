#!/usr/bin/env python3
"""compare.py A B: shows how two runs of run.sh differ. Exit code 0 when they do not, or only as accepted-differences.txt allows.

What must differ from run to run is replaced: record IDs by the name of their record, other random values by their kind, and the same value must still
stand in the same places, times by their form. null and [] are the same. The order of calls counts, also per VM and per program after wait and restart, but not in
parallel blocks.

  --reads   also compare what was only read from Proxmox
  --all     do not shorten the list
"""
import argparse
import base64
import difflib
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

JWT = re.compile(r"\beyJ[\w-]+\.(eyJ[\w-]+)\.[\w-]+")
BCRYPT = re.compile(r"\$2([aby])\$(\d\d)\$[./A-Za-z0-9]{53}")
TIME = re.compile(r"\b(\d{4})-\d\d-\d\d([T ])\d\d[:-]\d\d([:-]\d\d)?([.,]\d+)?(Z|[+-]\d\d:?\d\d)?")
WORDTIME = re.compile(r"\b(Mon|Tue|Wed|Thu|Fri|Sat|Sun),? (\d+ )?(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) [\d: ]+(GMT|UTC)?( \d{4})?")
CLOCK = re.compile(r"(?<![:\w])\d\d:\d\d:\d\d(\.\d+)?(?![:\w])")
DURATION = re.compile(r"\b\d+(\.\d+)?(ns|µs|ms)\b|\b(\d+m)?\d+\.\d+s\b")
UNIX = re.compile(r"\b1[789]\d{8}(\d{3}|\d{6}|\d{9})?\b")
UUID = re.compile(r"\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
PEM = re.compile(r"-----BEGIN ([A-Z ]+)-----.*?-----END \1-----", re.S)
SSHKEY = re.compile(r"\b(ssh-(?:ed25519|rsa)) [A-Za-z0-9+/=]+")
TEMPORARY = re.compile(r"(/tmp/[A-Za-z_.-]*?|/\.?[A-Za-z_.-]*(?:tmp|staging|upload|clone)[A-Za-z_.-]*?)[-_.]?\d{6,}\b|(/tmp/lanista-[a-z-]*?)[A-Za-z0-9]{6}(?![\w<-])")
WORD = re.compile(r"(?<![A-Za-z0-9])[A-Za-z0-9]{15,}(?![A-Za-z0-9])")
LONG = re.compile(r"(?<![A-Za-z0-9+/_=-])[A-Za-z0-9+/_-]{32,}={0,2}(?![A-Za-z0-9+/_=-])")
HEX = re.compile(r"\b[0-9a-f]{32,}\b")
NUMBERS = re.compile(r'(\\*"(?:rangeNumber|userNumber|user_number|range_number|range_second_octet)\\*": ?|vmbr1|198\.51\.100\.)\d+')
FIXED_YEARS = ("0001", "1970")
IMAGE = re.compile(r"(?<![a-zA-Z0-9])((?:icon|picture)_)([a-z0-9]{10})(?=\.png\b)")
MACHINE = re.compile(r"/nodes/[^/]+/qemu/(\d+)/")
# The number of a task of Proxmox: it grows with every task
UPID = re.compile(r"(UPID:[\w-]+):[0-9A-F]{8}:")
# Rust writes ..._24t10_... where Go wrote ..._24_t10_..., and the time in the name of a template log in another place: only the name of a stored file
LOGFILE = re.compile(r"(?<![\w-])([\w-]+?)(?:_\d{4}_\d\d_\d\dt\d\d_\d\d_\d\d_\d+z)?_\d{4}_\d\d_\d\d_?t\d\d_\d\d_\d\d_([a-z0-9]{10})(\.\d-\d\d-\d\dT\d\d-\d\d-\d\d)?(?=\.log\b)")
ENV_BLOCK = re.compile(r"(?m)(^Environment variables:\n)((?:[A-Za-z_]\w*=[^\n]*\n)+)")
GO_TOKEN = re.compile(r"(?<![A-Za-z0-9])[A-Z2-7]{26}(?![A-Za-z0-9])")


def several_machines(step, entries):
    """One request for the power or the snapshots of several VMs: each VM has its own order, but the VMs have none among each other."""
    return re.search(r" PUT /api/v2/range/(?:poweron|poweroff|shutdown|restart)\?| POST /api/v2/snapshots/", step) and all(MACHINE.match(e["path"]) for e in entries)


def proxmox_line(entry):
    """What the server does in the background can run at the same time for several VMs, but for one VM it is done one after the other."""
    m = re.search(r"/(qemu|lxc)/\d+", entry["path"])
    return m.group(0) if m else ""


def is_random(word):
    if word.isdigit():
        return False
    digits, upper, lower = (sum(f(c) for c in word) for f in (str.isdigit, str.isupper, str.islower))
    if not word.isalnum():  # base64, not a name like win2022-server-x64-standard-template
        return digits and any(len(x) >= 10 and x.lower() != x != x.upper() for x in re.split(r"[^A-Za-z0-9]", word))
    return (digits and lower and (upper or digits > 1)) or (len(word) == 15 and upper >= 4 and lower >= 4)


class Run:
    def __init__(self, folder):
        self.folder = folder
        self.ids = self.load("ids.json")
        self.numbers = {}
        self.common = set()  # random looking words that both runs have: they are not random
        # Pin attachment suffixes to the owning records before walking randomly named files.
        self.attachments = {}
        self.fractions = {}
        db = self.load("database.json")
        for table, field, pattern in (("templates", "icon", IMAGE), ("blueprints", "thumbnail", IMAGE),
                                      ("users", "avatar", IMAGE), ("logs", "log", LOGFILE)):
            for row in db.get(table, {}).get("rows", []):
                match = pattern.search(row.get(field) or "")
                if match and row["id"] in self.ids:
                    self.attachments[match[2]] = self.ids[row["id"]]

    def load(self, name):
        with open(os.path.join(self.folder, name)) as f:
            return json.load(f)

    def words(self):
        """Everything in this run that looks random."""
        out = set()
        for base, _, files in os.walk(self.folder):
            for f in files:
                if f.endswith((".json", ".jsonl")) and f != "ids.json":
                    text = open(os.path.join(base, f)).read()
                    out |= set(WORD.findall(text)) | set(LONG.findall(text)) | set(HEX.findall(text)) | set(UUID.findall(text))
        return out

    # -- one string

    def number(self, kind, value):
        n = self.numbers.setdefault(value, len(self.numbers) + 1) if self.counting else 0
        return "<%s §%d>" % (kind, n)

    def text(self, s):
        if len(s) < 5:
            return s
        s = ENV_BLOCK.sub(lambda m: m[1] + "".join(sorted(m[2].splitlines(keepends=True))), s)
        s = UPID.sub(r"\1:<task>:", s)
        s = IMAGE.sub(self.attachment, s)
        s = LOGFILE.sub(self.attachment, s)
        s = GO_TOKEN.sub(lambda m: m[0] if m[0] in self.common else self.number("base32", m[0]), s)
        s = PEM.sub(lambda m: self.number(m.group(1).lower(), m.group(0)), s)
        s = JWT.sub(self.jwt, s)
        s = BCRYPT.sub(r"<bcrypt 2\1 \2>", s)
        s = TIME.sub(self.time, s)
        s = WORDTIME.sub(lambda m: "<%s time%s>" % ("comma" if "," in m.group(0) else "word", " " + m.group(4) if m.group(4) else ""), s)
        s = CLOCK.sub("<clock>", s)
        s = SSHKEY.sub(lambda m: m.group(1) + " " + self.number("key", m.group(0)), s)
        s = UUID.sub(lambda m: m.group(0) if m.group(0) in self.common else self.number("uuid", m.group(0)), s)
        s = DURATION.sub("<duration>", s)
        s = TEMPORARY.sub(lambda m: (m[1] or m[2]).rstrip("-_.") + "<number>", s)
        s = UNIX.sub(lambda m: "<unix time %d>" % len(m.group(0)), s)
        s = WORD.sub(self.word, s)
        return LONG.sub(self.long, s)

    def attachment(self, m):
        owner = self.attachments.get(m[2])
        if owner:
            suffix = "<file:%s>" % owner
        else:
            suffix = self.number("upload", m[2])
        if m.re is IMAGE:
            return m[1] + suffix
        return m[1] + "_<time>_" + suffix

    def jwt(self, m):
        try:
            raw = m.group(1)
            data = json.loads(base64.urlsafe_b64decode(raw + "=" * (-len(raw) % 4)))
        except ValueError:
            return m.group(0)
        return "<jwt %s>" % json.dumps(self.value(data), sort_keys=True)

    @staticmethod
    def time(m):
        if m.group(1) in FIXED_YEARS or (m.group(0).startswith("2026-01-01") and "00:00" in m.group(0)):
            return m.group(0)
        digits = len(m.group(4) or ".") - 1
        if m.group(2) == " ":  # the times of records: always the same number of digits
            fraction = "%d digits" % digits
        else:  # Go leaves out zeros at the end, so .120 is .12 and .000 is nothing. See also precision()
            fraction = "ns" if digits > 3 else "ms"
        return "<time%s%s %s%s>" % ("" if m.group(2) == " " else m.group(2), "" if m.group(3) else " minutes", fraction, m.group(5) or "")

    def precision(self):
        """Per field: do its times have parts of seconds? text() cannot say so for a single time that Go wrote."""
        return {k: "seconds" if without > total / 2 else "parts of seconds" for k, (without, total) in self.fractions.items() if total > 2}

    def word(self, m):
        w = m.group(0)
        if w in self.ids:
            return "<%s>" % self.ids[w]
        if w in self.common or not is_random(w):
            return w
        return self.number("random %d" % len(w), w)

    def long(self, m):
        w = m.group(0)
        if w in self.common or not is_random(w) or "/" in w[:1]:
            return w
        return self.number("random %d" % len(w), w)

    def value(self, v):
        if isinstance(v, str):
            if v[:1] in ("{", "[") and len(v) > 2:  # JSON inside of a string: the order of its keys means nothing
                try:
                    return {"json text": self.value(json.loads(v))}
                except ValueError:
                    pass
            return self.text(v)
        if isinstance(v, bool) or v is None:
            return v
        if isinstance(v, (int, float)):
            return self.text(str(v)) if UNIX.fullmatch(str(v)) else v
        if isinstance(v, list):
            return [self.value(x) for x in v] or None
        for k, x in v.items():
            m = TIME.fullmatch(x) if isinstance(x, str) else None
            if m and m.group(2) == "T" and m.group(1) not in FIXED_YEARS:
                without, total = self.fractions.get(k, (0, 0))
                self.fractions[k] = (without + (m.group(4) is None), total + 1)
        return {self.text(k): self.value(x) for k, x in sorted(v.items())}

    def unordered(self, items):
        """Items without a fixed order, sorted before they get their numbers."""
        self.counting = False
        pairs = sorted(((json.dumps(self.value(i), sort_keys=True), i) for i in items), key=lambda p: p[0])
        self.counting = True
        return [self.value(i) for _, i in pairs]

    counting = True

    # -- the parts of a run

    def steps(self, reads):
        out = {}
        for name in sorted(os.listdir(self.folder + "/steps")):
            seen = {}
            for step in self.load("steps/" + name):
                seen[step["step"]] = seen.get(step["step"], 0) + 1
                key = "%s: %s%s" % (step.pop("at"), step["step"], "" if seen[step["step"]] == 1 else " (%d.)" % seen[step["step"]])
                log = step.pop("log", {})
                step.pop("step")
                racy = "parallel" in step or step.pop("racy", False)
                background = step.pop("background", False)
                parallel = step.pop("parallel", None)
                items = step["body"].get("items") if isinstance(step.get("body"), dict) else None
                if items and " GET /api/collections/" in key:  # without ?sort= (Rust has none) the records have no order
                    items.sort(key=lambda r: str([r.get(k) for k in ("userID", "rangeID", "name")]))
                result = self.value(step)
                if racy:  # who came first gets the lower number
                    log = json.loads(NUMBERS.sub(r"\g<1>0", json.dumps(log)))
                if parallel:
                    result["parallel"] = self.unordered(sort_lists(json.loads(NUMBERS.sub(r"\g<1>0", json.dumps(parallel)))))
                proxmox = [e for e in log.get("pve", []) if reads or e["method"] != "GET"]
                if several_machines(key, proxmox):
                    proxmox.sort(key=lambda e: int(MACHINE.match(e["path"])[1]))
                commands = log.get("commands", [])
                for c in commands:
                    if not c["command"] == "ansible-playbook":  # Go sets it for itself, so every program gets it
                        c.get("env", {}).pop("ANSIBLE_STDOUT_CALLBACK", None)
                if background:
                    proxmox, commands = sorted(proxmox, key=proxmox_line), sorted(commands, key=lambda e: e["command"])
                for title, entries in (("Proxmox", proxmox), ("programs", commands)):
                    entries = self.unordered(entries) if racy else [self.value(e) for e in entries]
                    if entries:
                        result[title] = entries
                out[key] = result
        return out

    def database(self, tables):
        out = {}
        for table, data in tables.items():
            out[table] = {"sql": data["sql"], "indexes": data["indexes"], "rows": self.rows(data["rows"])}
        return out

    def rows(self, rows):
        """By the name of the record, when it has one."""
        if rows and all(r.get("id") in self.ids for r in rows):
            return {self.ids[r["id"]]: self.value(r) for r in rows}
        return self.unordered(rows)

    def go_race(self, database, files):
        """Go only: two threads finish the log of a template build that is aborted. It then ends as "failure" or "aborted", and an extra file can stay.
        Rust must always end with "aborted" and one file, so nothing is done for it."""
        if self.load("server.json")["language"] != "go":
            return
        for step in self.load("steps/04-templates.json") if os.path.exists(self.folder + "/steps/04-templates.json") else []:
            if step["step"].endswith("POST /api/v2/templates/abort") and step.get("status") == 200:
                break
        else:
            return  # it was not aborted
        logs = [r for r in database["logs"]["rows"] if (r["log"] or "").startswith("parity_two_template_")]
        if logs:
            last = max(logs, key=lambda r: r["start"])
            last["status"] = "aborted"
            for path in [p for p in files if "/%s/parity_two_template_" % last["id"] in p and last["log"] not in p]:
                del files[path]
            stored = [f for p, f in files.items() if p.endswith(last["log"])]
            if stored and "/opt/lanista/users/bob/packer.log" in files:
                files["/opt/lanista/users/bob/packer.log"]["content"] = stored[0]["content"]

    def everything(self, reads):
        database, files = self.load("database.json"), self.load("files.json")
        self.go_race(database, files)
        out = {"step": self.steps(reads), "database": self.database(database), "file": self.value(files), "Proxmox at the end": self.value(self.load("proxmox.json")),
                "Headscale": [self.value(json.loads(line)) for line in open(self.folder + "/headscale.jsonl")]}
        out["precision of times"] = self.precision()
        return out


# ------------------------------------------------------------------------------------------------ differences


MARK = re.compile(r" §(\d+)")  # the number of a random value within its run


def plain(v):
    return MARK.sub("", v if isinstance(v, str) else json.dumps(v, sort_keys=True, ensure_ascii=False))


def sort_lists(v):
    if isinstance(v, dict):
        return {k: sort_lists(x) for k, x in v.items()}
    return sorted((sort_lists(x) for x in v), key=lambda x: str(x.get("name")) if isinstance(x, dict) else str(x)) if isinstance(v, list) else v


def same_kind(a, b):
    """Is it useful to show the difference inside of two entries of a list, or are they two different things?"""
    if isinstance(a, dict) and isinstance(b, dict):
        return all(plain(a.get(k)) == plain(b.get(k)) for k in ("command", "method", "id", "name", "file", "userID", "rangeID"))
    return True


class Pairs:
    """Which random value of A is which one of B. The first place where both stand decides, all others must agree."""

    def __init__(self):
        self.there, self.back = {}, {}

    def agree(self, a, b):
        ok = True
        for x, y in zip(MARK.findall(a), MARK.findall(b)):
            ok = self.there.setdefault(x, y) == y and self.back.setdefault(y, x) == x and ok
        return ok


def differences(a, b, pairs, place=""):
    if isinstance(a, dict) and isinstance(b, dict):
        left, right = {plain(k): k for k in a}, {plain(k): k for k in b}
        for k in sorted(set(left) | set(right)):
            where = (place + " > " if place else "") + k
            if k not in left:
                yield where, "only in B: " + short(b[right[k]])
            elif k not in right:
                yield where, "only in A: " + short(a[left[k]])
            else:
                yield from differences(a[left[k]], b[right[k]], pairs, where)
    elif isinstance(a, list) and isinstance(b, list):
        for op, a1, a2, b1, b2 in difflib.SequenceMatcher(None, [plain(x) for x in a], [plain(x) for x in b], autojunk=False).get_opcodes():
            for i in range(max(a2 - a1, b2 - b1)):
                x, y = a1 + i, b1 + i
                if x < a2 and y < b2 and same_kind(a[x], b[y]):
                    yield from differences(a[x], b[y], pairs, "%s[%d]" % (place, x))
                    continue
                if x < a2:
                    yield "%s[%d]" % (place, x), "only in A: " + short(a[x])
                if y < b2:
                    yield "%s[%d]" % (place, y), "only in B: " + short(b[y])
    elif isinstance(a, str) and isinstance(b, str) and plain(a) == plain(b):
        if not pairs.agree(a, b):
            yield place, "a random value is not the one that stood in its place before: " + short(a)
    elif a != b:
        if isinstance(a, str) and isinstance(b, str) and ("\n" in a or "\n" in b):
            lines = [x for x in difflib.unified_diff(plain(a).splitlines(), plain(b).splitlines(), "A", "B", lineterm="", n=1)][2:]
            yield place, "\n    ".join(["the text differs:"] + lines[:40] + (["..."] if len(lines) > 40 else []))
        else:
            yield place, "A: %s\n    B: %s" % (short(a), short(b))


def short(v):
    v = plain(v) if isinstance(v, str) else json.loads(plain(v))
    text = v if isinstance(v, str) else json.dumps(v, sort_keys=True)
    return repr(text) if isinstance(v, str) and len(text) < 600 else text if len(text) < 600 else text[:600] + "..."


def accepted(path):
    """Blocks of "place: REGEX", "difference: REGEX" (optional) and "reason: TEXT", with an empty line between them."""
    rules = []
    for block in re.split(r"\n\s*\n", open(path).read()):
        rule = dict(re.match(r"(\w+):\s*(.*)", line).groups() for line in block.splitlines() if line.strip() and not line.startswith("#"))
        if rule:
            if "place" not in rule or not rule.get("reason"):
                sys.exit("%s: every block needs a place and a reason: %r" % (path, block))
            rules.append(dict(rule, used=0))
    return rules


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("a", metavar="A")
    p.add_argument("b", metavar="B")
    p.add_argument("--reads", action="store_true", help=argparse.SUPPRESS)
    p.add_argument("--all", action="store_true", help=argparse.SUPPRESS)
    p.add_argument("--accepted", default=HERE + "/accepted-differences.txt", help="another file of accepted differences")
    o = p.parse_args()
    a, b = Run(o.a), Run(o.b)
    a.common = b.common = a.words() & b.words()
    rules = accepted(o.accepted)
    found, allowed = [], 0
    for where, what in differences(a.everything(o.reads), b.everything(o.reads), Pairs()):
        rule = next((r for r in rules if re.search(r["place"], where) and re.search(r.get("difference", ""), what, re.S)), None)
        if rule:
            rule["used"] += 1
            allowed += 1
        else:
            found.append((where, what))
    for where, what in found if o.all else found[:200]:
        print("%s\n    %s\n" % (where, what))
    if len(found) > 200 and not o.all:
        print("... and %d more (--all shows them)\n" % (len(found) - 200))
    for r in rules:
        print("accepted %d times: %s (%s)" % (r["used"], r["place"], r["reason"]))
    print("%d differences, %d accepted" % (len(found), allowed))
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
