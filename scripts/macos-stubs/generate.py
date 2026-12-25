#!/usr/bin/env python3
"""Writes the .tbd files in this directory (see README). Run it when linking the macOS client fails with an undefined
symbol, usually after an update of security-framework-sys or core-foundation-sys."""
import json
import pathlib
import re
import subprocess

HERE = pathlib.Path(__file__).resolve().parent
FRAMEWORKS = {"security-framework-sys": "Security", "core-foundation-sys": "CoreFoundation"}
NAME = re.compile(r"^\s*pub (?:fn|static(?: mut)?) (\w+)\s*[(:]", re.M)

metadata = subprocess.run(["cargo", "metadata", "--format-version=1", "--locked"], cwd=HERE, check=True, capture_output=True)
for package in json.loads(metadata.stdout)["packages"]:
    framework = FRAMEWORKS.get(package["name"])
    if not framework:
        continue
    sources = pathlib.Path(package["manifest_path"]).parent.joinpath("src").rglob("*.rs")
    symbols = sorted({"_" + name for source in sources for name in NAME.findall(source.read_text())})
    out = HERE / f"System/Library/Frameworks/{framework}.framework/{framework}.tbd"
    out.parent.mkdir(parents=True, exist_ok=True)
    listed = ",\n                  ".join(symbols)
    out.write_text(f"""--- !tapi-tbd
tbd-version:     4
targets:         [ x86_64-macos, arm64-macos ]
install-name:    '/System/Library/Frameworks/{framework}.framework/Versions/A/{framework}'
exports:
  - targets:     [ x86_64-macos, arm64-macos ]
    symbols:     [ {listed} ]
...
""")
    print(f"{out.relative_to(HERE)}: {len(symbols)} symbols from {package['name']} {package['version']}")
