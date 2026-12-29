<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista mcp
<!-- /nav -->

# lanista mcp

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Use Lanista with an AI assistant](../mcp.md)

Runs a server for the Model Context Protocol on standard input and output. AI assistants such as Claude Code, Claude Desktop, Codex and Cursor start this command themselves: add it to their settings instead of running it by hand.

The assistant gets the rights of your API key, which is read from the keyring like for every other command. Give it a Lanista user of its own to limit what it can reach, or --read-only so that it can look but not change anything. Passwords and keys of Lanista users stay hidden from it unless you add --allow-secrets.

```text
lanista mcp [flags]
```

**Examples**

```bash
# Claude Code
claude mcp add lanista -- lanista mcp

# Codex
codex mcp add lanista -- lanista mcp

# Other programs: their list of MCP servers
{"mcpServers": {"lanista": {"command": "lanista", "args": ["mcp"]}}}
```

**Options**

| Option | Meaning |
| --- | --- |
| `--allow-secrets` | let the assistant read and reset the API keys, passwords and VPN keys of Lanista users |
| `--read-only` | only offer tools that change nothing |

<!-- nav -->
---

← [lanista invite](invite.md) · [All pages](../../../README.md) · [lanista power](power.md) →
<!-- /nav -->
