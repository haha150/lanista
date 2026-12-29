<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista invite
<!-- /nav -->

# lanista invite

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Invite Links](../../administration/invite-links.md)

Links with which people make their own accounts (admin only)

| Command | What it does |
| --- | --- |
| [`lanista invite create`](#lanista-invite-create) | Make a link to share |
| [`lanista invite list`](#lanista-invite-list) | Show the links |
| [`lanista invite rm`](#lanista-invite-rm) | Delete a link. Accounts and requests that were made with it stay |

Also: `invites`

## `lanista invite create`

Make a link to share. Whoever has it can ask for an account of their own, in the browser or with `lanista signup`. The account is made when an admin approves it: lanista users approve &lt;userID&gt;

Without --uses and --expires the link works until somebody deletes it.

```text
lanista invite create [flags]
```

**Examples**

```bash
lanista invite create --name team
lanista invite create --name class --group class-a --uses 20 --expires 7d --no-approval --vms 5
```

**Options**

| Option | Meaning |
| --- | --- |
| `--cpu <number>` | how many CPU cores each new user may use (0: the usual limit) |
| `--expires <text>` | how long the link works, like 7d or 12h (default: until it is deleted) |
| `-g`, `--group <text>` | new users become members of this group |
| `-n`, `--name <text>` | what the link is for, to recognize it |
| `--no-approval` | make the accounts at once, without asking an admin |
| `--ram <number>` | how much RAM in GB each new user may use (0: the usual limit) |
| `--ranges <number>` | how many ranges each new user may have (0: the usual limit) |
| `--uses <number>` | how many people can use the link (0: any number) |
| `--vms <number>` | how many VMs each new user may have (0: the usual limit) |

## `lanista invite list`

Show the links

```text
lanista invite list [flags]
```

**Examples**

```bash
lanista invite list
```

Also: `status`

## `lanista invite rm`

Delete a link. Accounts and requests that were made with it stay

```text
lanista invite rm <id> [flags]
```

**Examples**

```bash
# `lanista invite list` shows the IDs
lanista invite rm h3k9xq7m
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |

Also: `remove`, `delete`

<!-- nav -->
---

← [lanista guacamole](guacamole.md) · [All pages](../../../README.md) · [lanista mcp](mcp.md) →
<!-- /nav -->
