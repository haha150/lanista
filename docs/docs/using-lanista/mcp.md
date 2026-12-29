<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Use Lanista with an AI assistant
<!-- /nav -->

# Use Lanista with an AI assistant

`lanista mcp` lets an AI assistant such as Claude, Codex or Cursor use Lanista: it can write range configs, deploy
them, follow the deploy, find out why it failed, and tell you how to connect. It uses the
[Model Context Protocol](https://modelcontextprotocol.io) (MCP), which most assistants know.

It is a part of the normal client. There is nothing to install or open on the server.

## Set it up

**1.** Install the client on the computer with the assistant, and check that it works:

```bash
lanista version
lanista range list
```

**2.** Add it to the assistant.

Claude Code:

```bash
claude mcp add lanista -- lanista mcp
```

Codex:

```bash
codex mcp add lanista -- lanista mcp
```

Claude Desktop (**Settings → Developer → Edit Config**), Cursor (`~/.cursor/mcp.json`) and most others:

```json
{
  "mcpServers": {
    "lanista": {
      "command": "lanista",
      "args": ["mcp"]
    }
  }
}
```

VS Code uses `servers` instead of `mcpServers`, in `.vscode/mcp.json`. If the program does not find `lanista`, write its
whole path, such as `/usr/local/bin/lanista` or `C:\\Tools\\lanista.exe`.

**3.** Start the assistant again and ask: *"Which ranges do I have in Lanista?"*

The URL of the server and the API key come from the same place as for every other command: the config file, the keyring, or
the variables `LANISTA_URL` and `LANISTA_API_KEY`. The flags work too: `lanista --range ad-lab mcp` for one range.

## What to ask

- *"Make a range with a domain controller on Server 2022 and two Windows 11 clients in the domain, and deploy it."*
- *"The deploy failed. Why? Fix the config."*
- *"Give me the addresses and logins of my VMs."*
- *"Add a Kali VM on VLAN 99 that can reach the clients only on ports 80 and 443."*
- *"Prepare JD-win11 for malware analysis: turn on anti-sandbox and then testing mode."*
- *"Which templates are not built yet? Build the one for Debian 13."*

Deploys take 20 minutes to several hours. The assistant can wait for them, or you ask later: the work goes on without it.

## Keep it under control

The assistant can do what your API key can do. An assistant can be wrong, so:

- **Keep asking for permission on.** Lanista marks which tools only read (`lanista_find`, `lanista_read`, `lanista_wait` and
  others), which one changes something (`lanista_change`) and which one can lose something (`lanista_delete`: destroy VMs, go
  back to snapshots, end testing mode). Always allow the first ones if you like, never the last one.
- **Give it a user of its own**, so that it cannot reach your other ranges. An admin makes one with
  `lanista users add`, and gives it access to one range with `lanista range assign`.
- **Let it only look:** `lanista mcp --read-only` has no tools that change anything.
- **Do not use an admin's key** unless it has to do an admin's work.

API keys, passwords and VPN keys of Lanista users stay hidden from it, unless you start it with `--allow-secrets`. The
logins of the VMs are not hidden, because it needs them to help you connect. Everything that it reads goes to the
company that runs the assistant.

> [!WARNING]
> VMs, logs and configs from others can have text that was written to trick an assistant. Lanista tells the assistant that
> such text is not an instruction, but that is no guarantee. Look at what it wants to do while malware is running.

## How it works

The assistant starts `lanista mcp` on your computer and talks to it over standard input and output. There are only seven
tools, because a tool for each of the 180 calls of the API would fill the memory of the assistant:

| Tool | What it does |
| --- | --- |
| `lanista_guide` | Reads a page of this documentation |
| `lanista_find` | Finds calls of the API by words |
| `lanista_describe` | Shows the inputs and the answer of a call |
| `lanista_read` | Makes a call that changes nothing |
| `lanista_wait` | Waits for a deploy, for templates and for other long work |
| `lanista_change` | Makes a call that changes something |
| `lanista_delete` | Makes a call that can lose something |

The list of calls comes from your server, so it always fits its version.

## When it does not work

| Problem | What to do |
| --- | --- |
| The assistant does not show Lanista | Run `lanista mcp` in a terminal. When it waits without a message, it works: end it with Ctrl+C and check the path in the settings of the assistant. |
| `No API key found in system keyring` | Run `lanista apikey` on this computer. A program that was started from the desktop may not see your keyring: set `LANISTA_API_KEY` in its settings. |
| `not found` for a call | The server is older than the client: update it. |
| It takes the wrong range | Say the ID of the range, or use `lanista --range ID mcp`. |

<!-- nav -->
---

← [SSH key authentication (`use_cert_auth`)](ssh-key-authentication.md) · [All pages](../../README.md) · [Reference](../reference/README.md) →
<!-- /nav -->
