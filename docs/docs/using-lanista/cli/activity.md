<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista activity
<!-- /nav -->

# lanista activity

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Alerts and Activity](../../administration/alerts.md)

Who did what: deployed, deleted, shared, … (admin only)

The newest is at the end. Every change through the command line, the web UI and the API is kept for a year.

```text
lanista activity [flags]
```

**Examples**

```bash
lanista activity --by BOB
lanista activity --about RANGE1 -n 500
```

**Options**

| Option | Meaning |
| --- | --- |
| `--about <text>` | only what was done to this range |
| `--by <text>` | only what this user did |
| `-n`, `--number <number>` | how many lines, 1000 at most (default 50) |

<!-- nav -->
---

[All pages](../../../README.md) · [lanista alerts](alerts.md) →
<!-- /nav -->
