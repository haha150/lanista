<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista signup
<!-- /nav -->

# lanista signup

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Invite Links](../../administration/invite-links.md)

Make your own account with a link that you got from an admin. Asks for your name, a user ID and a password, waits until the account is ready, and saves the address of the server and your API key on this computer.

```text
lanista signup <link> [flags]
```

**Examples**

```bash
lanista signup 'https://203.0.113.5:8080/ui/#/signup/xxxxxxxx'
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | your name (omit to be asked for it) |
| `-p`, `--password <text>` | your password, 8 to 71 characters (omit to be asked for it) |
| `-i`, `--userid <text>` | the user ID that you want, typically your initials (omit to be asked for it) |

<!-- nav -->
---

← [lanista range](range.md) · [All pages](../../../README.md) · [lanista snapshots](snapshots.md) →
<!-- /nav -->
