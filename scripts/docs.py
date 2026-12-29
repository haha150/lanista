#!/usr/bin/env python3
"""The docs are a wiki of Markdown files, read on GitHub. docs/menu.json has its pages in their order.

docs.py nav      writes docs/README.md, the README.md of every section, and the links above and below every page
docs.py check    nothing of that is out of date, every link, picture and heading exists, and GitHub can show every page
"""
import glob
import json
import os
import re
import subprocess
import sys
import urllib.parse

os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
PAGES, HOME = "docs/docs", "docs/README.md"
TOP = re.compile(r"\A<!-- nav -->.*?<!-- /nav -->\n+", re.S)
END = re.compile(r"\n+<!-- nav -->(?:(?!<!-- nav -->).)*<!-- /nav -->\s*\Z", re.S)
FENCE = re.compile(r"^([ \t>]*)(```+|~~~+).*?^[ \t>]*\2[ \t]*$", re.M | re.S)


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def title(path):
    return re.search(r"^# (.+)$", FENCE.sub("", read(path)), re.M).group(1).strip()


def link(source, target, text):
    return f"[{text}]({os.path.relpath(target, os.path.dirname(source))})"


def navigation():
    """Path -> the whole text it must have."""
    menu = json.loads(read("docs/menu.json"))
    out, order = {}, []  # order: (path, title, section)
    home = ["# Lanista documentation", "", "Lanista builds cyber ranges: networks of virtual machines for training, testing and research.", "",
            "**New here?** Follow " + link(HOME, f"{PAGES}/quick-start/start-here.md", "Start here") + ". **In a hurry?** Use the "
            + link(HOME, f"{PAGES}/guides/cheat-sheet.md", "cheat sheet") + ". **Something is broken?** See "
            + link(HOME, f"{PAGES}/guides/fix-a-failed-deploy.md", "Fix a failed deploy") + ".", "",
            "To search all pages, press `/` on GitHub and add `repo:haha150/lanista path:docs` to your words.", ""]
    for section in menu:
        readme = f"{PAGES}/{section['folder']}/README.md"
        order.append((readme, section["title"], None))
        rows = []
        for page, about, *name in section["pages"]:
            path = os.path.normpath(f"{PAGES}/{section['folder']}/{page}")
            name = name[0] if name else title(path)
            rows.append((path, name, about))
            if path.endswith(".md") and path not in [p for p, *_ in order]:
                order.append((path, name, (readme, section["title"])))
        table = lambda source: ["| Page | What it is about |", "| --- | --- |"] + [f"| {link(source, p, n)} | {a} |" for p, n, a in rows]
        about = re.sub(r"\]\(([^)]+)\)", lambda m: f"]({os.path.relpath(os.path.normpath(os.path.join(os.path.dirname(readme), m[1])), 'docs')})", section["about"])
        home += [f"## {link(HOME, readme, section['title'])}", "", about, "", *table(HOME), ""]
        out[readme] = "\n".join([f"# {section['title']}", "", section["about"], "", *table(readme)]) + "\n"
    out[HOME] = "\n".join(home).rstrip() + "\n"
    cli = f"{PAGES}/using-lanista/cli.md"
    commands = sorted(glob.glob(f"{PAGES}/using-lanista/cli/*.md"))

    def finish(path, above, below):
        text = END.sub("\n", TOP.sub("", out.get(path) or read(path))).strip()
        out[path] = f"<!-- nav -->\n{' › '.join(above)}\n<!-- /nav -->\n\n{text}\n\n<!-- nav -->\n---\n\n{' · '.join(below)}\n<!-- /nav -->\n"

    def around(path, pages, i):
        return ([f"← {link(path, *pages[i - 1][:2])}"] if i else []) + [link(path, HOME, "All pages")] + (
            [f"{link(path, *pages[i + 1][:2])} →"] if i + 1 < len(pages) else [])

    for i, (path, name, section) in enumerate(order):
        above = [link(path, HOME, "Docs")] + ([link(path, *section)] if section else [])
        finish(path, above + [name], around(path, order, i))
    commands = [(path, title(path)) for path in commands]
    for i, (path, name) in enumerate(commands):
        finish(path, [link(path, HOME, "Docs"), link(path, cli, title(cli)), name], around(path, commands, i))
    return out


def anchors(path):
    """The names that GitHub gives to the headings."""
    seen, names = {}, set()
    for heading in re.findall(r"^ {0,3}#{1,6} +(.+?)[ #]*$", FENCE.sub("", read(path)), re.M):
        text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", heading).replace("`", "")
        text = re.sub(r"\\(.)", r"\1", re.sub(r"<[^>]+>", "", text))
        name = re.sub(r"[^\w\- ]", "", re.sub(r"\*", "", text).strip().lower()).replace(" ", "-")
        n = seen[name] = seen.get(name, -1) + 1
        names.add(f"{name}-{n}" if n else name)
    return names | set(re.findall(r'<a (?:id|name)="([^"]+)"', read(path)))


def problems():
    for path, text in navigation().items():
        if not os.path.isfile(path) or read(path) != text:
            yield f"{path}: the links above and below are out of date: run `make docs`"
    listed = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "*.md"], capture_output=True, text=True, check=True).stdout.split("\n")
    files = [f for f in listed if f and os.path.isfile(f)]
    reached, tracked = set(), set(subprocess.run(["git", "ls-files", "-co", "--exclude-standard"], capture_output=True, text=True, check=True).stdout.split("\n"))
    for path in files:
        text = read(path)
        text = FENCE.sub(lambda m: "\n" * m[0].count("\n"), text)
        plain = re.sub(r"(`+)(?!`).+?(?<!`)\1(?!`)", "``", text)
        for number, line in enumerate(plain.split("\n"), 1):
            where = f"{path}:{number}"
            for url in re.findall(r"\]\(\s*<?([^)\s>]+)", line) + re.findall(r"^\s*\[[^\]]+\]:\s*(\S+)", line) + re.findall(r'(?:src|href)="([^"]+)"', line):
                if re.match(r"[a-z][a-z+.-]*:", url):
                    continue
                target, _, anchor = urllib.parse.unquote(url).partition("#")
                full = os.path.normpath(os.path.join(os.path.dirname(path), target)) if target else path
                if target.startswith("/") or not (full in tracked or os.path.isdir(full)):
                    yield f"{where}: {url} does not exist"
                    continue
                reached.add(full)
                if anchor and full.endswith(".md") and anchor not in anchors(full):
                    yield f"{where}: {full} has no heading #{anchor}"
            if path.startswith("docs/"):
                if re.match(r"\s*(:::|import .+ from |</?[A-Z])", line):
                    yield f"{where}: GitHub does not understand this: {line.strip()[:60]}"
                if tag := re.search(r"(?<!\\)<(?!/?(?:br|a|img|kbd|sub|sup|details|summary|https?:)\b|!--)/?[A-Za-z][^>]*>", line):
                    yield f"{where}: GitHub hides {tag[0]}: put it in backticks"
        if path.startswith("docs/"):
            first = TOP.sub("", read(path)).split("\n")[0]
            if not first.startswith("# "):
                yield f"{path}: does not start with a title"
            if read(path).count("```") % 2:
                yield f"{path}: a code block does not end"
    for path in files:
        if path.startswith(PAGES) and path not in reached:
            yield f"{path}: no link goes there: add it to docs/menu.json"


if sys.argv[1:] == ["nav"]:
    for path, text in navigation().items():
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if not os.path.isfile(path) or read(path) != text:
            with open(path, "w", encoding="utf-8") as f:
                f.write(text)
elif sys.argv[1:] == ["check"]:
    found = list(problems())
    print("\n".join(found) or "All links work")
    sys.exit(bool(found))
else:
    sys.exit(__doc__)
