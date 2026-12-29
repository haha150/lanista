#!/usr/bin/env python3
"""Checks that every `lanista ...` command and flag in the docs exists in the client.

Usage: check-doc-commands.py <path to the lanista client>
"""
import functools
import glob
import os
import re
import shlex
import subprocess
import sys

CLIENT = os.path.abspath(sys.argv[1])
ENV = dict(os.environ, HOME="/nonexistent", LANISTA_API_KEY="x.y")
# At the start of a line, after a prompt or a backtick
COMMAND = re.compile(r"(?:^|[`$]\s*|> )\s*lanista ([a-z-][^`|<>#\n]*)")
GLOBAL_WITH_VALUE = ("--user", "-u", "--range", "-r", "--url", "--proxy", "--config")


@functools.cache
def help_text(path):
    r = subprocess.run([CLIENT, *path, "--help"], capture_output=True, text=True, env=ENV)
    return r.stdout + r.stderr


@functools.cache
def subcommands(path):
    """Maps every name and alias below path to the real name."""
    block = re.search(r"Available Commands:\n(.*?)\n\n", help_text(path), re.S)
    names = {}
    for name in re.findall(r"^  (\S+)", block.group(1), re.M) if block else []:
        names[name] = name
        aliases = re.search(r"Aliases:\n  (.*)", help_text(path + (name,)))
        for alias in aliases.group(1).split(",") if aliases else []:
            names.setdefault(alias.strip(), name)
    return names


def problem(command):
    try:
        words = shlex.split(command)
    except ValueError:
        words = command.split()
    path, flags = (), []
    while words:
        word = words.pop(0)
        if word.startswith("-"):
            flags.append(word)
            if word in GLOBAL_WITH_VALUE and words:
                words.pop(0)
            continue
        known = subcommands(path)
        if not known:  # an argument: only flags matter from here
            flags += [w for w in words if w.startswith("-") and len(w) > 1]
            break
        if word not in known:
            return f"no command {word!r} in lanista {' '.join(path)}"
        path += (known[word],)
    for flag in (f.split("=")[0] for f in flags):
        if flag not in ("--", "-h", "--help") and not re.search(
            rf"(^|[\s,]){re.escape(flag)}(?=[\s,=]|$)", help_text(path), re.M
        ):
            return f"no flag {flag} in lanista {' '.join(path)}"
    return None


files = ["README.md", "templates/README.md"]
files += glob.glob("docs/docs/**/*.md*", recursive=True) + glob.glob("source/**/*.md", recursive=True)
checked = wrong = 0
for name in sorted(files):
    if "using-lanista/cli/" in name:  # generated from the client, and tested there
        continue
    with open(name, encoding="utf-8") as f:
        for number, line in enumerate(f, 1):
            for command in COMMAND.findall(line):
                checked += 1
                if found := problem(command):
                    wrong += 1
                    print(f"{name}:{number}: {found}\n    {line.strip()[:120]}")
print(f"{checked} commands checked, {wrong} wrong")
sys.exit(1 if wrong or checked < 100 else 0)  # finding almost none means that the search itself broke
