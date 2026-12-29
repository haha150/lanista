#!/usr/bin/env python3
"""Writes the command reference from the client's own help, so that it cannot describe commands that do not exist.

Usage: gen-cli-docs.py <path to the lanista client>
Makes docs/docs/using-lanista/cli.md (the list) and docs/docs/using-lanista/cli/<command>.md (the details).
"""
import os
import pathlib
import re
import subprocess
import sys

CLIENT = os.path.abspath(sys.argv[1])
DOCS = pathlib.Path(__file__).resolve().parent.parent / "docs/docs"
OUT = DOCS / "using-lanista"
NOTE = "> Generated from the client: do not edit, run `make cli-docs`."

# Guides about a command or a group of commands. A longer name wins.
GUIDES = {
    "activity": ["administration/alerts.md"],
    "alerts": ["administration/alerts.md"],
    "ansible": ["using-lanista/roles.md"],
    "antisandbox": ["using-lanista/antisandbox.md"],
    "apikey": ["quick-start/using-cli-locally.md", "troubleshooting/api-key-issues.md"],
    "backup": ["infrastructure-operations/backups.md"],
    "blueprint": ["using-lanista/blueprints.md"],
    "cluster": ["infrastructure-operations/cluster.md"],
    "config": ["quick-start/using-cli-locally.md"],
    "connect": ["using-lanista/connect.md"],
    "exercise": ["using-lanista/exercises.md"],
    "git": ["infrastructure-operations/git.md"],
    "golden": ["using-lanista/golden-ranges.md"],
    "groups": ["using-lanista/sharing.md"],
    "guacamole": ["infrastructure-operations/guacamole.md"],
    "invite": ["administration/invite-links.md"],
    "mcp": ["using-lanista/mcp.md"],
    "power": ["using-lanista/manage-vms.md"],
    "quotas": ["administration/quotas.md"],
    "range": ["quick-start/deploy-range.md", "configuration.md"],
    "range assign": ["using-lanista/sharing.md"],
    "range auto-shutdown": ["administration/auto-shutdown.md"],
    "range config": ["configuration.md"],
    "range config rule": ["infrastructure-operations/networking.md"],
    "range config traffic": ["infrastructure-operations/networking.md"],
    "range deploy": ["quick-start/deploy-range.md", "using-lanista/tags.md"],
    "range errors": ["troubleshooting/ansible.md"],
    "range expire": ["administration/schedule-and-end-date.md"],
    "range gettags": ["using-lanista/tags.md"],
    "range link": ["infrastructure-operations/range-links.md"],
    "range machine-credentials": ["using-lanista/ssh-key-authentication.md"],
    "range rdp": ["using-lanista/connect.md"],
    "range revoke": ["using-lanista/sharing.md"],
    "range schedule": ["administration/schedule-and-end-date.md"],
    "range tailscale": ["infrastructure-operations/tailscale.md"],
    "signup": ["administration/invite-links.md"],
    "snapshots": ["using-lanista/snapshots.md"],
    "source": ["using-lanista/sources.md"],
    "tailnet": ["infrastructure-operations/tailnets.md"],
    "templates": ["using-lanista/templates.md", "quick-start/build-templates.md"],
    "testing": ["quick-start/testing-mode.md"],
    "update": ["infrastructure-operations/updating.md"],
    "users": ["quick-start/create-a-user.md", "administration/admin.md"],
    "users wireguard": ["quick-start/create-a-user.md", "troubleshooting/wireguard.md"],
    "vm": ["using-lanista/manage-vms.md"],
}

INTRO = f"""# CLI reference

{NOTE}

All commands of `lanista`, with a link to their details and examples. The same text is in the client: add `--help` to
any command, for example `lanista range deploy --help`.

New here? Read [Start here](../quick-start/start-here.md) first, and
[Using the CLI on your computer](../quick-start/using-cli-locally.md) to install the client.

In the details, `<name>` stands for something you must give, and `[name]` for something you can leave out.

## Options that every command has

{{flags}}

## Which range and which user

Commands about ranges and VMs use your default range. Choose another one with `-r`, or change the default:

```bash
lanista range deploy -r LAB1
lanista range default set LAB1
```

Admins can add `-u` to do something as another user, for example `lanista users wireguard -u JS`.

## Settings of the client

The client looks for its settings in this order, and takes the first that it finds:

| Setting | Option | Environment variable | In `~/.config/lanista/config.yml` |
| --- | --- | --- | --- |
| Address of the server | `--url` | `LANISTA_URL` | `url` |
| HTTP proxy | `--proxy` | `LANISTA_PROXY` | `proxy` |
| Check the server's certificate | `--verify` | `LANISTA_VERIFY` | `verify` |
| Your API key | | `LANISTA_API_KEY` | `api_key` |

An API key that is in none of them is read from the keyring of your system, where
[`lanista apikey`](./cli/apikey.md) saves it. [`lanista config`](./cli/config.md) shows and changes the file.

## Scripts

`--json` prints the answer of the server as JSON. A command that fails ends with an exit code other than 0.

```bash
lanista range list --json | jq -r '.VMs[].name'
```

## All commands
"""

# What the help of the client says too briefly
GLOBAL_FLAGS = {
    "config": "Use this config file instead of `~/.config/lanista/config.yml`",
    "json": "Print the answer as JSON, for scripts",
    "proxy": "Address of an HTTP proxy, for example `http://proxy.example.com:3128`",
    "range": "The range to work on. Without it: your default range",
    "url": "Address of the Lanista server, for example `https://lanista.example.com:8080`",
    "user": "Do it as this user (admins only)",
    "verbose": "Show more about what the client does, such as its requests",
    "verify": "Check the HTTPS certificate of the server. Off by default, because Lanista makes its own certificate",
}


# Names of kinds of values that say little to people
VALUES = {"string": "text", "int": "number", "strings": "a,b,…", "stringSliceCSV": "a,b,…", "stringArray": "text"}


class Command:
    def __init__(self, path):
        self.path = path
        self.name = " ".join(path)
        # A home directory that does not exist: no settings or paths of this computer in the text
        env = {"HOME": "/nonexistent", "PATH": os.environ["PATH"], "LANISTA_API_KEY": "x.y"}
        run = subprocess.run([CLIENT, *path, "--help"], capture_output=True, text=True, env=env, check=True)
        text, rest = run.stdout.split("\nUsage:\n", 1)
        self.description = text.strip("\n")
        parts = {"Usage": []}
        part = "Usage"
        for line in rest.splitlines():
            if line.startswith('Use "'):
                break
            if m := re.fullmatch(r"([A-Z][A-Za-z ]+):", line):
                part = m[1]
                parts[part] = []
            else:
                parts[part].append(line.rstrip())
        # "lanista range [command]" only says that there are subcommands
        self.usage = [u.strip() for u in parts["Usage"] if u.strip() and not u.endswith("[command]")]
        self.aliases = " ".join(parts.get("Aliases", [])).replace(",", " ").split()[1:]
        self.examples = "\n".join(line[2:] for line in parts.get("Examples", [])).strip("\n")
        self.flags = flags(parts.get("Flags", []))
        self.global_flags = flags(parts.get("Global Flags", []))
        self.subs = []
        for line in parts.get("Available Commands", []):
            if line.strip():
                name, short = line.split(None, 1)
                if name != "help":
                    sub = Command([*path, name])
                    sub.short = short
                    self.subs.append(sub)

    def all(self):
        yield self
        for sub in self.subs:
            yield from sub.all()

    def link(self, base):
        """Its place in the reference. GitHub and Docusaurus make the same anchors for these headings."""
        anchor = "" if len(self.path) == 1 else "#" + "-".join(["lanista", *self.path])
        return f"[`lanista {self.name}`]({base}{anchor})"


def flags(lines):
    found = []
    for line in lines:
        if m := re.match(r"\s+(?:-(\w), )?--([\w-]+)(?: (\S+(?: \S+)*))?\s{3,}(\S.*)", line):
            found.append([m[1], m[2], m[3] or "", m[4]])
        elif line.strip():
            found[-1][3] += " " + line.strip()
    return [f for f in found if f[1] != "help"]


def prose(text):
    """Text for GitHub and for Docusaurus, which would take < and { for code."""
    text = re.sub(r"(['\"])(lanista [^'\"]+)\1", r"`\2`", text)
    pieces = re.split(r"(`[^`]+`)", text)
    for i in range(0, len(pieces), 2):
        for char, code in (("&", "&amp;"), ("<", "&lt;"), (">", "&gt;"), ("{", "&#123;"), ("}", "&#125;"), ("*", "\\*")):
            pieces[i] = pieces[i].replace(char, code)
    return "".join(pieces)


def cell(text):
    return text.replace("|", "\\|")


def description(text):
    """Paragraphs as text; lines that are indented, such as lists of values, as they are."""
    out, code, words = [], [], []

    def finish():
        if words:
            out.append(prose(" ".join(words)))
            words.clear()
        if code:
            width = min(len(c) - len(c.lstrip()) for c in code if c.strip())
            out.append("```text\n" + "\n".join(c[width:] for c in code).strip("\n") + "\n```")
            code.clear()

    for line in text.expandtabs(2).splitlines():
        if line.startswith("#"):  # a heading in the help of `completion`
            finish()
            out.append(f"**{line.strip('# ')}**")
            continue
        # The text of `users list` goes on in the next line with a tab
        indented = line.startswith("  ") and not (words and not words[-1].endswith((":", ".")))
        if not line.strip():
            finish()
        elif indented:
            if words:
                finish()
            code.append(line)
        else:
            if code:
                finish()
            if line.startswith("- "):
                finish()
            words.append(line.strip())
    finish()
    return re.sub(r"(\n- [^\n]*)\n(?=\n- )", r"\1", "\n\n".join(out))


def flag_table(rows, texts=None):
    lines = ["| Option | Meaning |", "| --- | --- |"]
    for short, name, value, text in rows:
        value = VALUES.get(value, value)
        option = (f"`-{short}`, " if short else "") + f"`--{name}{' <' + value + '>' if value else ''}`"
        lines.append(f"| {option} | {cell((texts or {}).get(name) or prose(text))} |")
    return "\n".join(lines)


def title(guide):
    text = (DOCS / guide).read_text(encoding="utf-8")  # an error here: the guide has another name now
    heading = re.search(r"^# (.*)$", text, re.M) or re.search(r'^title: "?(.*?)"?$', text, re.M)
    return re.sub(r"^[^\w`]+", "", heading[1]).strip()


def guides(name):
    links = [f"[{title(g)}]({os.path.relpath(DOCS / g, OUT / 'cli')})" for g in GUIDES.get(name, [])]
    return f"See also: {', '.join(links)}" if links else ""


def table(commands, base):
    rows = [f"| {c.link(base)} | {cell(prose(c.short))} |" for c in commands]
    return "\n".join(["| Command | What it does |", "| --- | --- |", *rows])


def section(command):
    blocks = [description(command.description)]
    if command.subs:
        blocks.append(table(command.subs, ""))
    if command.usage:
        blocks.append("```text\n" + "\n".join(command.usage) + "\n```")
    if command.examples:
        blocks.append("**Examples**\n\n```bash\n" + command.examples + "\n```")
    if command.flags:
        blocks.append("**Options**\n\n" + flag_table(command.flags))
    if command.aliases:
        blocks.append("Also: " + ", ".join(f"`{a}`" for a in command.aliases))
    return blocks


top = Command([])
for name in GUIDES:
    if name not in {c.name for c in top.all()}:
        sys.exit(f"GUIDES: there is no command {name}")

pages = {}
for command in top.subs:
    here = f"{command.name}.md"
    blocks = [f"# lanista {command.name}", NOTE, "[All commands](../cli.md)"]
    if also := guides(command.name):
        blocks[-1] += f" · {also}"
    for c in command.all():
        if c is not command:
            blocks.append(f"## `lanista {c.name}`")
        blocks += section(c)
        if c is not command and (also := guides(c.name)):
            blocks.append(also)
    pages[here] = "\n\n".join(blocks) + "\n"

listing = [INTRO.format(flags=flag_table(top.flags, GLOBAL_FLAGS)).rstrip()]
for command in top.subs:
    runnable = [c for c in command.all() if c.usage]
    rows = [f"| {c.link(f'./cli/{command.name}.md')} | {cell(prose(c.short))} |" for c in runnable]
    listing.append(f"### {command.name}\n\n{prose(command.short)}\n\n" + "\n".join(["| Command | What it does |", "| --- | --- |", *rows]))

(OUT / "cli").mkdir(exist_ok=True)
for old in (OUT / "cli").glob("*.md"):
    if old.name not in pages:
        old.unlink()
for name, text in pages.items():
    (OUT / "cli" / name).write_text(text, encoding="utf-8")
(OUT / "cli.md").write_text("\n\n".join(listing) + "\n", encoding="utf-8")
print(f"{sum(1 for c in top.all() if c.usage)} commands in {len(pages)} pages")
