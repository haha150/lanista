#!/usr/bin/env python3
"""Writes crates/<program>/THIRD_PARTY_NOTICES.md: the libraries in each Rust program and their license texts.

Usage: scripts/rust-notices.py ZIG_DIRECTORY   (`make notices` does this)

Texts that several libraries share are there once. Which licenses are allowed at all is checked by deny.toml.
"""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LINUX = ["x86_64-unknown-linux-musl"]
CLIENT = LINUX + [
    "aarch64-unknown-linux-musl", "armv7-unknown-linux-musleabihf", "x86_64-apple-darwin", "aarch64-apple-darwin",
    "x86_64-pc-windows-gnullvm", "i686-pc-windows-gnullvm", "aarch64-pc-windows-gnullvm"]
# The server contains the inventory program
PROGRAMS = {"lanista-server": (["lanista-server", "lanista-inventory"], LINUX), "lanista-inventory": (["lanista-inventory"], LINUX),
            "lanista-client": (["lanista-client"], CLIENT)}
LICENSE_FILE = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense)", re.I)
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def run(*command):
    return subprocess.run(command, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def libraries(crates, targets):
    """Everything that is linked into these crates: no build scripts' or tests' libraries. The names come from
    `cargo tree`, because `cargo metadata` also lists optional libraries that no feature turns on."""
    platforms = [f"--target={target}" for target in targets]
    tree = run("cargo", "tree", "--locked", "--all-features", "--edges=normal", "--prefix=none", "--format={p}", *(f"--package={crate}" for crate in crates), *platforms)
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    packages = json.loads(run("cargo", "metadata", "--format-version=1", "--locked", "--all-features"))["packages"]
    found = [p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in used]
    return sorted(found, key=lambda package: (package["name"], package["version"]))


def texts(package, apache):
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and LICENSE_FILE.match(f.name) and f.suffix.lower() in ("", ".md", ".txt", ".mit", ".apache")]
    if files:
        return [f.read_text(errors="replace") for f in files]
    # A few packages name their license, but forgot the text
    authors = ", ".join(re.sub(r" *<[^>]*>", "", author) for author in package["authors"]) or f"the {package['name']} authors"
    if "MIT" in package["license"]:
        return [f"MIT License\n\nCopyright (c) {authors}\n\n{MIT}"]
    if "Apache-2.0" in package["license"]:
        return [apache]
    sys.exit(f"{package['name']}: no license file, and no known text for {package['license']}")


def main():
    zig = pathlib.Path(sys.argv[1]) / "lib"
    rust = pathlib.Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust/licenses"
    apache = (rust / "Apache-2.0.txt").read_text()
    version = run("rustc", "--version").split()[1]
    for program, (crates, targets) in PROGRAMS.items():
        found = libraries(crates, targets)
        toolchain = [
            (f"Rust standard library {version}", "MIT OR Apache-2.0", "https://github.com/rust-lang/rust",
             [f"Copyright (c) The Rust Project Contributors\n\n{MIT}", apache]),
            ("musl (C library, Linux)", "MIT", "https://musl.libc.org", [(zig / "libc/musl/COPYRIGHT").read_text()]),
        ]
        if targets is CLIENT:
            toolchain += [
                ("cobra (completion scripts)", "Apache-2.0", "https://github.com/spf13/cobra", [f"Copyright 2013-2023 The Cobra Authors\n\n{apache}"]),
                ("LLVM libunwind (Windows)", "Apache-2.0 WITH LLVM-exception", "https://llvm.org", [(zig / "libunwind/LICENSE.TXT").read_text()]),
                ("MinGW-w64 runtime (Windows)", "ZPL-2.1 and others", "https://www.mingw-w64.org", [(zig / "libc/mingw/COPYING").read_text()]),
            ]
        entries = toolchain + [
            (f"{p['name']} {p['version']}", p["license"], p["repository"] or f"https://crates.io/crates/{p['name']}", texts(p, apache)) for p in found]
        shared = {}  # text without its spacing -> (text, names)
        lines = ["# Third-Party Notices", "", "This program includes the following third-party software. The license texts follow the list.",
                 "Written by `make notices`: do not edit.", ""]
        for name, spdx, url, files in entries:
            lines.append(f"* [{name}]({url}): {spdx}")
            for text in files:
                names = shared.setdefault(re.sub(r"\W+", " ", text).strip().lower(), (text, []))[1]
                if name not in names:
                    names.append(name)
        for text, names in shared.values():
            text = "\n".join(line.rstrip() for line in text.strip("\n").splitlines())
            fence = "````" if "```" in text else "```"
            lines += ["", f"## {', '.join(names)}", "", fence + "text", text, fence]
        out = ROOT / "crates" / program / "THIRD_PARTY_NOTICES.md"
        out.write_text("\n".join(lines) + "\n")
        print(f"{out.relative_to(ROOT)}: {len(found)} libraries, {len(shared)} texts, {out.stat().st_size // 1024} KB")


main()
