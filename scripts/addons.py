#!/usr/bin/env python3
"""The Ansible collections and roles of lanista-server/ansible/requirements.yml.

addons.py build   get them from Git and write lanista-server/ansible/addons, which lanista-server contains
addons.py check   is there a newer version for both of our ansible-core versions? Then it prints it and ends with 1
"""
import gzip
import io
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import yaml
from packaging.specifiers import SpecifierSet
from packaging.version import InvalidVersion, Version

ANSIBLE = Path(__file__).resolve().parent.parent / "lanista-server/ansible"
OUT = ANSIBLE / "addons"
GALAXY = Path(sys.executable).parent / "ansible-galaxy"


def run(*command, cwd=None):
    done = subprocess.run([str(c) for c in command], cwd=cwd, capture_output=True, text=True, check=False,
                          env={**os.environ, "GIT_TERMINAL_PROMPT": "0"})
    if done.returncode:
        raise SystemExit(f"{' '.join(map(str, command))}: {done.stderr or done.stdout}")
    return done.stdout


def pack(entries, target):
    """Without times and owners. In the same order: ansible-galaxy is slow when the files are in another one than in its list."""
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w", format=tarfile.PAX_FORMAT) as tar:
        for name, info, content in entries:
            info.name, info.mtime, info.uid, info.gid, info.uname, info.gname = name, 0, 0, 0, "", ""
            info.pax_headers = {}
            tar.addfile(info, io.BytesIO(content) if info.isreg() else None)
    target.write_bytes(gzip.compress(data.getvalue(), 9, mtime=0))


def entries_of(archive):
    with tarfile.open(archive) as tar:
        return [(m.name, m, tar.extractfile(m).read() if m.isreg() else b"") for m in tar.getmembers()]


def build_one(kind, addon):
    name, version = addon["name"], str(addon["version"])
    target = OUT / f"{name}-{version}.tar.gz"
    with tempfile.TemporaryDirectory() as work:
        source = Path(work, "source")
        run("git", "init", "-q", source)
        # The commit is the checksum: Git refuses files that do not fit it
        run("git", "fetch", "-q", "--depth=1", addon["git"], addon["commit"], cwd=source)
        if kind == "roles":
            run("git", "archive", "-o", f"{work}/role.tar", f"--prefix={name}/", "FETCH_HEAD", cwd=source)
            pack(entries_of(f"{work}/role.tar"), target)
        else:
            run("git", "checkout", "-q", "FETCH_HEAD", cwd=source)
            folder = source / addon.get("folder", ".")
            about = folder / "galaxy.yml"
            # Chocolatey fills in the version when it builds
            about.write_text(about.read_text().replace("{{ REPLACE_VERSION }}", version))
            run(GALAXY, "collection", "build", folder, "--output-path", work)
            built = Path(work, f"{name.replace('.', '-')}-{version}.tar.gz")
            if not built.is_file():
                raise SystemExit(f"{name}: commit {addon['commit']} is not version {version}")
            pack(entries_of(built), target)
    if kind == "roles":
        return {"name": name, "src": target.name, "version": version}
    return {"name": target.name, "type": "file"}


def build(wanted):
    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir()
    everything = [(kind, addon) for kind in ("collections", "roles") for addon in wanted[kind]]
    with ThreadPoolExecutor(4) as pool:
        done = list(pool.map(lambda one: build_one(*one), everything))
    count = len(wanted["collections"])
    lists = {"collections": done[:count], "roles": done[count:]}
    # Last, because `make` takes it for the sign that all of them are there
    (OUT / "requirements.yml").write_text("---\n" + yaml.safe_dump(lists, sort_keys=False))
    print(f"{len(done)} add-ons, {sum(f.stat().st_size for f in OUT.iterdir()) / 1e6:.1f} MB")


def versions(git):
    """Released versions of a repository, the newest first: (version, tag, commit)."""
    tags = {}
    for line in run("git", "ls-remote", "--tags", git).splitlines():
        commit, ref = line.split("\t")
        tag = ref.removeprefix("refs/tags/")
        # An annotated tag has a second line with ^{}: the commit
        if tag.endswith("^{}") or tag not in tags:
            tags[tag.removesuffix("^{}")] = commit
    found = []
    for tag, commit in tags.items():
        try:
            version = Version(tag)
        except InvalidVersion:
            continue
        if not version.is_prerelease:
            found.append((version, tag, commit))
    return sorted(found, reverse=True)


def supports(addon, commit, core):
    with tempfile.TemporaryDirectory() as work:
        run("git", "init", "-q", work)
        run("git", "fetch", "-q", "--depth=1", "--filter=blob:none", addon["git"], commit, cwd=work)
        path = Path(addon.get("folder", "."), "meta/runtime.yml").as_posix()
        # The files are not here yet, and only a remote with a name can give them later
        run("git", "remote", "add", "origin", addon["git"], cwd=work)
        run("git", "config", "remote.origin.promisor", "true", cwd=work)
        text = run("git", "show", f"FETCH_HEAD:{path}", cwd=work)
    return core in SpecifierSet(yaml.safe_load(text).get("requires_ansible", ""))


def newer(kind, addon, cores):
    current = Version(str(addon["version"]))
    for version, tag, commit in versions(addon["git"]):
        if version <= current:
            return None
        if kind == "roles" or all(supports(addon, commit, core) for core in cores):
            return tag, commit
    return None


def check(wanted):
    code = (ANSIBLE.parent.parent / "crates/lanista-server/src/dependency_updates.rs").read_text()
    cores = [Version(v) for v in re.findall(r'ANSIBLE_CORE: &str = "([^"]+)"', code)]
    found = False
    for kind in ("collections", "roles"):
        for addon in wanted[kind]:
            result = newer(kind, addon, cores)
            if result is None:
                print(f"ok     {addon['name']} {addon['version']}")
            elif "stay" in addon:
                print(f"stays  {addon['name']} {addon['version']}, not {result[0]}: {addon['stay']}")
            else:
                found = True
                print(f"NEWER  {addon['name']} {addon['version']} -> {result[0]}, commit {result[1]}")
    return found


def main():
    wanted = yaml.safe_load((ANSIBLE / "requirements.yml").read_text())
    if sys.argv[1:] == ["build"]:
        build(wanted)
    elif sys.argv[1:] == ["check"]:
        sys.exit(1 if check(wanted) else 0)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
