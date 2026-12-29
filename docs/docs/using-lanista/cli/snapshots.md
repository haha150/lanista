<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista snapshots
<!-- /nav -->

# lanista snapshots

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Snapshots](../snapshots.md)

Manage snapshots for VMs

| Command | What it does |
| --- | --- |
| [`lanista snapshots create`](#lanista-snapshots-create) | Create a snapshot for VMs |
| [`lanista snapshots list`](#lanista-snapshots-list) | List snapshots for VMs |
| [`lanista snapshots revert`](#lanista-snapshots-revert) | revert VM(s) to a snapshot |
| [`lanista snapshots rm`](#lanista-snapshots-rm) | rm a snapshot |

Also: `snapshot`

## `lanista snapshots create`

Create a snapshot for VMs

```text
lanista snapshots create [snapshot name] [flags]
```

**Examples**

```bash
# All VMs of the range
lanista snapshots create clean
lanista snapshots create before-attack -n web01,dc01 -d "Before the attack"
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--description <text>` | Description of the snapshot |
| `--noRAM` | Don't include RAM in the snapshot |
| `-n`, `--vmids <text>` | VM names or IDs, separated by commas, to create snapshots for (default: all VMs in the range) |

Also: `take`

## `lanista snapshots list`

List snapshots for VMs

```text
lanista snapshots list [flags]
```

**Examples**

```bash
lanista snapshots list
lanista snapshots list -n web01
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--vmids <text>` | VM names or IDs, separated by commas, to list snapshots for (default: all VMs in the range) |

## `lanista snapshots revert`

revert VM(s) to a snapshot

```text
lanista snapshots revert [snapshot name] [flags]
```

**Examples**

```bash
# What happened in the VMs since then is lost
lanista snapshots revert clean
lanista snapshots revert before-attack -n web01
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--vmids <text>` | VM names or IDs, separated by commas, to rollback snapshots for (default: all VMs in the range) |

Also: `rollback`

## `lanista snapshots rm`

rm a snapshot

```text
lanista snapshots rm [snapshot name] [flags]
```

**Examples**

```bash
lanista snapshots rm before-attack
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--vmids <text>` | VM names or IDs, separated by commas, to remove snapshots from (default: all VMs in the range) |

Also: `delete`, `remove`

<!-- nav -->
---

← [lanista signup](signup.md) · [All pages](../../../README.md) · [lanista source](source.md) →
<!-- /nav -->
