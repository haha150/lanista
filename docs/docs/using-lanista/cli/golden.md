<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista golden
<!-- /nav -->

# lanista golden

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Golden ranges](../golden-ranges.md)

A golden range is a full copy of every VM of a deployed range (except the router), kept as Proxmox templates. Ranges that use it are fast linked clones of machines that are already set up. Golden ranges are visible to all users of this server, like templates.

| Command | What it does |
| --- | --- |
| [`lanista golden apply`](#lanista-golden-apply) | Make the current range use a golden range (replaces its config) |
| [`lanista golden create`](#lanista-golden-create) | Save the current range (power its VMs off first) |
| [`lanista golden list`](#lanista-golden-list) | List golden ranges |
| [`lanista golden rm`](#lanista-golden-rm) | Delete a golden range and its templates |

## `lanista golden apply`

Make the current range use a golden range (replaces its config)

```text
lanista golden apply <name> [flags]
```

**Examples**

```bash
# Replaces the config of range JD. Deploy it afterwards
lanista golden apply corp-lab -r JD
```

## `lanista golden create`

Save the current range (power its VMs off first)

```text
lanista golden create <name> [flags]
```

**Examples**

```bash
lanista power off -n all && lanista golden create corp-lab
```

**Options**

| Option | Meaning |
| --- | --- |
| `--description <text>` | free-text description |

## `lanista golden list`

List golden ranges

```text
lanista golden list [flags]
```

**Examples**

```bash
lanista golden list
```

## `lanista golden rm`

Delete a golden range and its templates

```text
lanista golden rm <name> [flags]
```

**Examples**

```bash
lanista golden rm corp-lab
```

<!-- nav -->
---

← [lanista git](git.md) · [All pages](../../../README.md) · [lanista groups](groups.md) →
<!-- /nav -->
