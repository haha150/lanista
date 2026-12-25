---
sidebar_position: 2
title: "🗺️ Blueprints"
description: "Save, share, and reuse range configurations with blueprints"
keywords: [blueprints, range, config, sharing, reuse]
---

# 🗺️ Blueprints

A blueprint is a range config bundled with its dependencies: pinned role versions, copies of any local roles, and template build configs.

```bash
# Save your range config as a blueprint
lanista blueprint create --id ad-lab --name "AD Lab"

# Share it with your team
lanista blueprint share group ad-lab sec-team

# A teammate creates a new range from it
lanista range create -r ad-lab -n "AD Lab" --from-blueprint ad-lab

# Deploy the range
lanista range deploy
```

:::tip Where blueprints come from

Create blueprints from your own ranges with `lanista blueprint create --from-range`, or register them in bulk from a [source](./sources.md): a git repo or tarball that ships blueprints, roles, and templates together.

:::

## Creating a Blueprint

### Blueprint IDs
Every blueprint has a unique identifier and must follow these rules:
  - Start with a letter (A-Z or a-z)
  - Followed by any number of: alphanumeric, `_`, or `-` characters
  - Optionally up to 2 `/`-separated segments, each containing alphanumeric, `_`, or `-`

#### Examples
```
- `my-blueprint`
- `team/windows`
- `org/team/prod-lab`
```

### From Scratch

By default, `blueprint create` seeds the new blueprint with the same example range config that `range create` uses (a small AD lab) so you start with a working layout to edit:

```bash
# terminal-command-local
lanista blueprint create --id <blueprintID>
lanista blueprint config edit <blueprintID>
```

Override the seed with your own YAML in one shot:

```bash
# terminal-command-local
lanista blueprint create --id <blueprintID> --config ./range-config.yml
```

The metadata flags (`--name`, `--description`, `--version`, `--tag`, `--min-lanista-version`) are accepted inline — no follow-up `update` needed.

### From a Range

```bash
# terminal-command-local
lanista blueprint create --id <blueprintID> --from-range <rangeID>
```

### Copying an Existing Blueprint

```bash
# terminal-command-local
lanista blueprint create --from-blueprint <sourceBlueprintID>
```

The copy is owned by you and is shared with no one. `--id` is optional and if it is omitted, the copy's blueprint ID will be `{source}-copy`, then `{source}-copy-2`, etc.

## Listing Blueprints

```bash
# terminal-command-local
lanista blueprint list
```

```
+--------------------+------------------+---------+--------+--------------+---------------+------------------+
|   BLUEPRINT ID     |       NAME       |  OWNER  | ACCESS | SHARED USERS | SHARED GROUPS |     UPDATED      |
+--------------------+------------------+---------+--------+--------------+---------------+------------------+
| ad-lab             | AD Lab           | JD-1    | owner  |            2 |             1 | 2026-02-10 09:30 |
| team/windows       | Windows Range    | JD-1    | owner  |            0 |             0 | 2026-02-12 14:15 |
| org/sec/malware    | Malware Lab      | admin   | group  |            3 |             2 | 2026-02-15 11:00 |
+--------------------+------------------+---------+--------+--------------+---------------+------------------+
```

The `ACCESS` column shows your relationship to each blueprint: `admin`, `owner`, `direct` (shared with you), `group` (shared via a group), or `source` (inherited from a shared [source](./sources.md)).

## Viewing a Blueprint Config

```bash
# terminal-command-local
lanista blueprint config get <blueprintID>
```
This will print the YAML config to stdout.

## Applying a Blueprint

To create a new range from a blueprint, pass `--from-blueprint` to `range create`:

```bash
# terminal-command-local
lanista range create -r ad-lab -n "AD Lab" --from-blueprint ad-lab
lanista range deploy --range ad-lab
```

If the apply step fails after the range is created, the range still exists; the error includes the retry command.

To apply a blueprint to a range that already exists:

```bash
# Apply to your default range
# terminal-command-local
lanista blueprint apply ad-lab

# Apply to a specific range
# terminal-command-local
lanista blueprint apply ad-lab --target-range JD-1-range-2
```

:::warning
Applying a blueprint **overwrites** the target range configuration, and does not redeploy the range for you. Please run `lanista range deploy --range <your range>` to deploy the applied configuration.
:::

If testing mode is enabled on the target range, apply will fail. Use `--force` to override it.

## Sharing Blueprints

### Share with Users

```bash
# terminal-command-local
lanista blueprint share user <blueprintID> <userID...>
```

```bash
# Single user
lanista blueprint share user ad-lab JD-1

# Multiple users (space-separated or comma-separated)
lanista blueprint share user ad-lab JD-1 AS-2 BW-3
lanista blueprint share user ad-lab JD-1,AS-2,BW-3
```

### Share with Groups

```bash
# terminal-command-local
lanista blueprint share group <blueprintID> <groupName...>
```

```bash
# Single group
lanista blueprint share group ad-lab sec-team

# Multiple groups
lanista blueprint share group ad-lab sec-team,dev-team
```

### Unshare

```bash
# terminal-command-local
lanista blueprint unshare user <blueprintID> <userID...>
# terminal-command-local
lanista blueprint unshare group <blueprintID> <groupName...>
```

### View Access

```
# terminal-command-local
lanista blueprint access users <blueprintID>
```

```
+---------+---------------+---------------+-----------+
| USERID  |     NAME      |    ACCESS     |  GROUPS   |
+---------+---------------+---------------+-----------+
| JD-1    | John Doe      | owner         | -         |
| AS-2    | Alice Smith   | direct, group | sec-team  |
| BW-3    | Bob Williams  | group         | sec-team  |
+---------+---------------+---------------+-----------+
```

```
# terminal-command-local
lanista blueprint access groups <blueprintID>
```

```
+-----------+----------+---------+
|   GROUP   | MANAGERS | MEMBERS |
+-----------+----------+---------+
| sec-team  | AS-2     | BW-3    |
+-----------+----------+---------+
```

## Deleting a Blueprint

```
# terminal-command-local
lanista blueprint rm <blueprintID>
```

Only the owner or an admin can delete a blueprint. You will be prompted for confirmation, unless you use `--no-prompt` to skip it.

## Permissions
You may only see blueprints you have access to. Admins have access to all blueprints. When a blueprint is shared with a group, all members and managers of that group gain access to the blueprint.

| Action | Admin | Owner | Group Manager | Shared User | Group Member |
|--------|:-----:|:-----:|:-------------:|:-----------:|:------------:|
| View / list / apply / copy | ✅ | ✅ | ✅ | ✅ | ✅ |
| Edit config | ✅ | ✅ | ❌ | ❌ | ❌ |
| Share / unshare | ✅ | ✅ | ✅* | ❌ | ❌ |
| Delete | ✅ | ✅ | ❌ | ❌ | ❌ |

\* Group managers can only share with groups they manage, or with users in their groups.

## CLI Reference

| Command | Description |
|---------|-------------|
| `lanista blueprint list` | List all accessible blueprints; `--tag <tag>` filters |
| `lanista blueprint create` | Create from scratch, a range, an existing blueprint, or an exported tarball |
| `lanista blueprint info <id>` | Show metadata and dependency status |
| `lanista blueprint apply <id>` | Apply a blueprint to a range |
| `lanista blueprint install <id>` | (Re-)install a blueprint's role dependencies |
| `lanista blueprint update <id>` | Update name, description, version, tags, etc. |
| `lanista blueprint config get <id>` | Print the YAML config |
| `lanista blueprint config edit <id>` | Edit the YAML config (built-in TUI or `$LANISTA_EDITOR`) |
| `lanista blueprint config set <id> -f <file>` | Replace the YAML config from a file |
| `lanista blueprint export <id>` | Export the bundle as a `.tar.gz` |
| `lanista blueprint access users <id>` | List users with access |
| `lanista blueprint access groups <id>` | List groups with access |
| `lanista blueprint share user <id> <userID...>` | Share with users |
| `lanista blueprint share group <id> <groupName...>` | Share with groups |
| `lanista blueprint unshare user <id> <userID...>` | Unshare from users |
| `lanista blueprint unshare group <id> <groupName...>` | Unshare from groups |
| `lanista blueprint rm <id>` | Delete a blueprint |

## Directory Structure

Each blueprint is stored on disk as a small directory holding its range config and dependency manifest. Applying it always produces the same range.

```
<lanista_install_path>/blueprints/<record-id>/
├── blueprint.yml      # display metadata (imported blueprints only)
├── range-config.yml   # the range config
├── requirements.yml   # galaxy roles and collections
└── thumbnail.png      # optional display thumbnail
```

`blueprint.yml` holds display metadata. Locally created blueprints keep this in the database; the file appears in exports and is hand-written when authoring a blueprint for a [source](./sources.md).

```yaml
manifest_version: 1
id: my-lab
name: "My Lab"
description: "Short tagline"               # shown in the catalog and picker
version: 1.0.0
tags: [ad, workshop]
min_lanista_version: 2.1.2
config: range-config.yml
```

`range-config.yml` is a standard Lanista [range config](../configuration.mdx) — the same format `lanista range config get` returns. Lanista reads it to surface which templates and roles the blueprint references on the blueprint detail page.

`requirements.yml` declares the galaxy roles and collections the blueprint depends on, so any instance it lands on can install them. When Lanista creates a blueprint from a range config, it writes this file for you — pinning each galaxy role at its installed version. When editing by hand, every role referenced under `roles:` in `range-config.yml` must be declared here.

```yaml
roles:
  - name: geerlingguy.docker
    version: 7.4.4                                  # pin a galaxy role
  - name: badsectorlabs.ludus_adcs                  # off-galaxy: name + src
    src: https://github.com/badsectorlabs/ludus_adcs
    version: v1.2.0

collections:                                        # required for any 3-part
  - name: community.crypto                          # FQCN role like
    version: 2.16.0                                 # community.crypto.openssl_certificate
  - name: my.collection                             # off-galaxy collection
    source: https://github.com/foo/my-collection.git # NOTE: collections use
    type: git                                       # `source:` not `src:`
    version: main
```

### Export and import

Export a blueprint and move it to another instance:

```bash
# terminal-command-local
lanista blueprint export my-lab -o my-lab.tar.gz
```

Import it elsewhere:

```bash
# terminal-command-local
lanista blueprint create --import my-lab.tar.gz
lanista blueprint apply my-lab
lanista range deploy
```

Blueprint export is a **config snapshot**, not a full installable artifact. The tarball carries `blueprint.yml` (display metadata), `range-config.yml`, `requirements.yml`, and the blueprint's thumbnail if one is set. Galaxy role and collection pins in `requirements.yml` are re-resolved on the importer's instance via ansible-galaxy. Custom local roles and Packer templates do not travel with a single-blueprint export — if you need to distribute those alongside a blueprint, package them as a [source](./sources.md) instead.

### Recovering from a failed install

Dependencies install automatically when a blueprint is created, imported, or its source is synced. (Copies inherit the source bundle's installed deps.) If an install fails partway, retry with:

```bash
# terminal-command-local
lanista blueprint install <id>
```
