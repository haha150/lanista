<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista blueprint
<!-- /nav -->

# lanista blueprint

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Blueprints](../blueprints.md)

Perform actions related to blueprints

| Command | What it does |
| --- | --- |
| [`lanista blueprint access`](#lanista-blueprint-access) | Inspect blueprint access (users + groups) |
| [`lanista blueprint apply`](#lanista-blueprint-apply) | Apply a blueprint configuration to a range |
| [`lanista blueprint config`](#lanista-blueprint-config) | Get or set blueprint configuration content |
| [`lanista blueprint create`](#lanista-blueprint-create) | Create a new blueprint (empty, from a range, copied, or imported) |
| [`lanista blueprint export`](#lanista-blueprint-export) | Export a blueprint bundle to a gzipped tarball |
| [`lanista blueprint info`](#lanista-blueprint-info) | Show blueprint metadata and dependency status |
| [`lanista blueprint install`](#lanista-blueprint-install) | Install galaxy/git role dependencies for a blueprint |
| [`lanista blueprint list`](#lanista-blueprint-list) | List all blueprints you can access |
| [`lanista blueprint rm`](#lanista-blueprint-rm) | Delete a blueprint you own |
| [`lanista blueprint share`](#lanista-blueprint-share) | Share a blueprint with groups or users |
| [`lanista blueprint unshare`](#lanista-blueprint-unshare) | Remove blueprint sharing from groups or users |
| [`lanista blueprint update`](#lanista-blueprint-update) | Update fields on a local blueprint |

Also: `blueprints`

## `lanista blueprint access`

Inspect blueprint access (users + groups)

| Command | What it does |
| --- | --- |
| [`lanista blueprint access groups`](#lanista-blueprint-access-groups) | List shared groups and their users for a blueprint |
| [`lanista blueprint access users`](#lanista-blueprint-access-users) | List users with access to a blueprint |

```text
lanista blueprint access [blueprintID] [flags]
```

**Examples**

```bash
lanista blueprint access my-lab
```

## `lanista blueprint access groups`

List shared groups and their users for a blueprint

```text
lanista blueprint access groups [blueprintID] [flags]
```

**Examples**

```bash
lanista blueprint access groups my-lab
```

Also: `group`

## `lanista blueprint access users`

List users with access to a blueprint

```text
lanista blueprint access users [blueprintID] [flags]
```

**Examples**

```bash
lanista blueprint access users my-lab
```

Also: `user`

## `lanista blueprint apply`

Apply a blueprint configuration to a range

```text
lanista blueprint apply [blueprintID] [flags]
```

**Examples**

```bash
# Replaces the config of range JD. Deploy it afterwards
lanista blueprint apply bsl/goad -t JD
lanista range deploy -r JD
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | force apply even when testing is enabled on the target range |
| `-t`, `--target-range <text>` | target rangeID |

## `lanista blueprint config`

Get or set blueprint configuration content

| Command | What it does |
| --- | --- |
| [`lanista blueprint config edit`](#lanista-blueprint-config-edit) | Edit a blueprint's range config in an editor |
| [`lanista blueprint config get`](#lanista-blueprint-config-get) | Get the raw configuration for a blueprint |
| [`lanista blueprint config set`](#lanista-blueprint-config-set) | Replace a blueprint's range config from a file |

## `lanista blueprint config edit`

Edit a blueprint's range config either in a built-in TUI editor or an external editor specified by --editor. Mirrors `lanista range config edit`.

Editor selection: --editor, then $LANISTA_EDITOR, then the built-in TUI editor.

For metadata edits (name, description, tags, etc.), use `lanista blueprint update`.

```text
lanista blueprint config edit <blueprintID> [flags]
```

**Examples**

```bash
lanista blueprint config edit my-lab
lanista blueprint config edit my-lab -e nano
```

**Options**

| Option | Meaning |
| --- | --- |
| `-e`, `--editor <text>` | external editor to use (e.g., vim, nano, code); overrides $LANISTA_EDITOR |

## `lanista blueprint config get`

Get the raw configuration for a blueprint

```text
lanista blueprint config get [blueprintID] [flags]
```

**Examples**

```bash
lanista blueprint config get my-lab > my-lab.yml
```

## `lanista blueprint config set`

Replace a blueprint's range config from a file

```text
lanista blueprint config set <blueprintID> [flags]
```

**Examples**

```bash
lanista blueprint config set my-lab -f my-lab.yml
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--file <text>` | path to the YAML config file to upload |

## `lanista blueprint create`

Create a new blueprint (empty, from a range, copied, or imported)

```text
lanista blueprint create [flags]
```

**Examples**

```bash
# From the config of a range
lanista blueprint create --id my-lab -n "My lab" -s JD
# A copy of another blueprint
lanista blueprint create --id my-goad -b bsl/goad
# From a file that another server exported
lanista blueprint create --import my-lab.tar.gz
```

**Options**

| Option | Meaning |
| --- | --- |
| `--config <text>` | seed range-config.yml from this file (from-scratch only) |
| `-d`, `--description <text>` | blueprint description |
| `-b`, `--from-blueprint <text>` | source blueprintID to copy from |
| `-s`, `--from-range <text>` | source rangeID to create from |
| `--id <text>` | blueprint ID for the new blueprint |
| `--import <text>` | path to an exported blueprint tarball |
| `--min-lanista-version <text>` | minimum Lanista version |
| `-n`, `--name <text>` | blueprint display name |
| `--tag <a,b,…>` | tag (repeatable, or comma-separated: --tag a,b,c) |
| `--version <text>` | semver version |

Also: `save`

## `lanista blueprint export`

Export a self-contained blueprint bundle as a gzipped tarball.

The bundle includes the range config, pinned requirements.yml, copies of every local role, copies of every template's HCL build dir, and any subscription references. Subscription role bytes are NOT included.

The exported tarball can be imported on another Lanista instance via `lanista blueprint create --import`.

```text
lanista blueprint export <id> [flags]
```

**Examples**

```bash
lanista blueprint export my-lab
lanista blueprint export my-lab -o ~/labs/my-lab.tar.gz
```

**Options**

| Option | Meaning |
| --- | --- |
| `-o`, `--output <text>` | Output path (default &lt;id&gt;.tar.gz) |

## `lanista blueprint info`

Show blueprint metadata and dependency status

```text
lanista blueprint info <id> [flags]
```

**Examples**

```bash
lanista blueprint info bsl/goad
```

Also: `describe`

## `lanista blueprint install`

Install the galaxy/git role dependencies a blueprint declares.

Idempotent — re-running on a fully-installed blueprint is fast.

Works on local blueprints (e.g. 'my-lab') OR slug-prefixed source-blueprints (e.g. 'bsl/goad').

```text
lanista blueprint install <id> [flags]
```

**Examples**

```bash
lanista blueprint install bsl/goad
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force-roles` | overwrite already-installed roles |
| `--global` | admin only: install the source's roles and collections for all users |

## `lanista blueprint list`

List all blueprints you can access

```text
lanista blueprint list [flags]
```

**Examples**

```bash
lanista blueprint list
lanista blueprint list --tag ad
```

**Options**

| Option | Meaning |
| --- | --- |
| `--tag <text>` | filter blueprints by tag |

Also: `status`, `get`, `ls`

## `lanista blueprint rm`

Delete a blueprint you own

```text
lanista blueprint rm [blueprintID] [flags]
```

**Examples**

```bash
lanista blueprint rm my-lab
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |

Also: `delete`, `remove`

## `lanista blueprint share`

Share a blueprint with groups or users

| Command | What it does |
| --- | --- |
| [`lanista blueprint share group`](#lanista-blueprint-share-group) | Share a blueprint with one or more groups |
| [`lanista blueprint share user`](#lanista-blueprint-share-user) | Share a blueprint with one or more users |

## `lanista blueprint share group`

Share a blueprint with one or more groups

```text
lanista blueprint share group [blueprintID] [groupName(s)...] [flags]
```

**Examples**

```bash
lanista blueprint share group my-lab red-team blue-team
```

Also: `groups`

## `lanista blueprint share user`

Share a blueprint with one or more users

```text
lanista blueprint share user [blueprintID] [userID(s)...] [flags]
```

**Examples**

```bash
lanista blueprint share user my-lab JD EH
```

Also: `users`

## `lanista blueprint unshare`

Remove blueprint sharing from groups or users

| Command | What it does |
| --- | --- |
| [`lanista blueprint unshare group`](#lanista-blueprint-unshare-group) | Unshare a blueprint from one or more groups |
| [`lanista blueprint unshare user`](#lanista-blueprint-unshare-user) | Unshare a blueprint from one or more users |

## `lanista blueprint unshare group`

Unshare a blueprint from one or more groups

```text
lanista blueprint unshare group [blueprintID] [groupName(s)...] [flags]
```

**Examples**

```bash
lanista blueprint unshare group my-lab blue-team
```

Also: `groups`

## `lanista blueprint unshare user`

Unshare a blueprint from one or more users

```text
lanista blueprint unshare user [blueprintID] [userID(s)...] [flags]
```

**Examples**

```bash
lanista blueprint unshare user my-lab EH
```

Also: `users`

## `lanista blueprint update`

Update fields on a local blueprint. Pass an empty string to clear a field. For interactive editing of the YAML config, use `lanista blueprint config edit`.

```text
lanista blueprint update <id> [flags]
```

**Examples**

```bash
lanista blueprint update my-lab --name "Corp lab" --version 1.1.0 --tag ad,windows
# Remove the description
lanista blueprint update my-lab --description ""
```

**Options**

| Option | Meaning |
| --- | --- |
| `--clear-tags` | remove all tags |
| `--description <text>` | blueprint description |
| `--min-lanista-version <text>` | minimum Lanista version |
| `--name <text>` | blueprint display name |
| `--tag <a,b,…>` | tag (repeatable, or comma-separated: --tag a,b,c) |
| `--version <text>` | semver version |

<!-- nav -->
---

← [lanista backup](backup.md) · [All pages](../../../README.md) · [lanista cluster](cluster.md) →
<!-- /nav -->
