#!/usr/bin/env python3
"""Checks the Rust and web UI libraries that we use against the public list of known vulnerabilities (https://osv.dev).

    python3 scripts/check-vulnerabilities.py

Sends the names and versions of the libraries, which are public in this repository. Ends with an error when there is
one that is not in ACCEPTED.
"""
import json
import re
import sys
import tomllib
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Library: {number: why it is accepted}. Remove an entry when it is not needed any more: the check says so.
ACCEPTED = {
    "chrono": {"RUSTSEC-2026-0543": "nobody maintains it any more, but no hole is known; used for all dates"},
    "unsafe-libyaml": {"RUSTSEC-2024-0449": "nobody maintains it any more, but no hole is known; reads all YAML"},
}


def ask(path, body=None):
    request = urllib.request.Request(f"https://api.osv.dev/v1/{path}", data=body and json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)


def libraries():
    for p in tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]:
        if p.get("source", "").startswith("registry"):
            yield "crates.io", p["name"], p["version"]
    for path, p in json.loads((ROOT / "webui/package-lock.json").read_text())["packages"].items():
        if path and "version" in p:
            yield "npm", p.get("name") or re.split(r"(?:^|/)node_modules/", path)[-1], p["version"]


def main():
    used = sorted(set(libraries()))
    found = []
    for start in range(0, len(used), 500):
        part = used[start:start + 500]
        queries = [{"package": {"ecosystem": e, "name": n}, "version": v} for e, n, v in part]
        for library, answer in zip(part, ask("querybatch", {"queries": queries})["results"], strict=True):
            found += [(library, v["id"]) for v in answer.get("vulns", [])]
    bad, seen = 0, set()
    for (_, name, version), number in found:
        reason = ACCEPTED.get(name, {}).get(number)
        if reason:
            seen.add((name, number))
            print(f"accepted  {name} {version}  {number}: {reason}")
            continue
        bad += 1
        about = ask(f"vulns/{number}")
        fixed = sorted({e["fixed"] for a in about.get("affected", []) if a["package"]["name"] == name
                        for r in a.get("ranges", []) for e in r["events"] if "fixed" in e})
        print(f"PROBLEM   {name} {version}  {number}: {about.get('summary') or about.get('details', '')[:100]}"
              f"  (fixed in {', '.join(fixed) or 'no version'})  https://osv.dev/{number}")
    for name, numbers in ACCEPTED.items():
        for number in numbers:
            if (name, number) not in seen:
                bad += 1
                print(f"PROBLEM   {name} {number} is accepted in this script, but not found any more: remove it")
    print(f"{len(used)} libraries checked, {bad} problem(s)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
