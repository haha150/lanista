<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista backup
<!-- /nav -->

# lanista backup

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Backups of Lanista](../../infrastructure-operations/backups.md)

Backups of Lanista itself: users, ranges, settings, roles, templates and keys, but not the VMs (admin only).

Turn them on, and put one back, on the server:

```text
sudo lanista-server --backup-daily FOLDER
sudo lanista-server --restore FILE
```

| Command | What it does |
| --- | --- |
| [`lanista backup run`](#lanista-backup-run) | Make a backup now, in the folder of the daily backups |
| [`lanista backup status`](#lanista-backup-status) | Show whether there are daily backups, and how the last one went |

## `lanista backup run`

Make a backup now, in the folder of the daily backups

```text
lanista backup run [flags]
```

**Examples**

```bash
lanista backup run
```

## `lanista backup status`

Show whether there are daily backups, and how the last one went.

Ends with an error when the last one failed or is more than two days old.

```text
lanista backup status [flags]
```

**Examples**

```bash
lanista backup status
```

<!-- nav -->
---

← [lanista apikey](apikey.md) · [All pages](../../../README.md) · [lanista blueprint](blueprint.md) →
<!-- /nav -->
