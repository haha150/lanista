<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista groups
<!-- /nav -->

# lanista groups

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Share a range](../sharing.md)

Perform actions related to groups

| Command | What it does |
| --- | --- |
| [`lanista groups add`](#lanista-groups-add) | Add users or ranges to groups |
| [`lanista groups create`](#lanista-groups-create) | Create a new group |
| [`lanista groups delete`](#lanista-groups-delete) | Delete a group |
| [`lanista groups list`](#lanista-groups-list) | List all groups |
| [`lanista groups members`](#lanista-groups-members) | List group members |
| [`lanista groups ranges`](#lanista-groups-ranges) | List group accessible ranges |
| [`lanista groups remove`](#lanista-groups-remove) | Remove users or ranges from groups |

Also: `group`

## `lanista groups add`

Add users to groups or grant group access to ranges.

| Command | What it does |
| --- | --- |
| [`lanista groups add range`](#lanista-groups-add-range) | Grant group access to range(s) |
| [`lanista groups add user`](#lanista-groups-add-user) | Add user(s) to a group |

## `lanista groups add range`

Grant a group access to one or more ranges. For multiple ranges, provide comma-separated rangeIDs (e.g., "range1,range2,range3").

```text
lanista groups add range [rangeID(s)] [groupName] [flags]
```

**Examples**

```bash
# Everybody in red-team may use the ranges LAB1 and LAB2
lanista groups add range LAB1,LAB2 red-team
```

Also: `ranges`

## `lanista groups add user`

Add one or more users to a group. For multiple users, provide comma-separated userIDs (e.g., "user1,user2,user3").

```text
lanista groups add user [userID(s)] [groupName] [flags]
```

**Examples**

```bash
lanista groups add user JD,EH red-team
# A manager of the group
lanista groups add user JD red-team --manager
```

**Options**

| Option | Meaning |
| --- | --- |
| `-m`, `--manager` | whether the user(s) should be manager(s) of the group |

Also: `users`

## `lanista groups create`

Create a new group with the specified name.

```text
lanista groups create [name] [flags]
```

**Examples**

```bash
lanista groups create red-team --description "Red team"
```

**Options**

| Option | Meaning |
| --- | --- |
| `--description <text>` | Description of the group |

## `lanista groups delete`

Delete a group and clean up all memberships and range access.

```text
lanista groups delete [groupName] [flags]
```

**Examples**

```bash
lanista groups delete red-team
```

## `lanista groups list`

List all groups in the system.

```text
lanista groups list [flags]
```

**Examples**

```bash
lanista groups list
```

## `lanista groups members`

List all users who are members and managers of the specified group.

```text
lanista groups members [groupName] [flags]
```

**Examples**

```bash
lanista groups members red-team
```

## `lanista groups ranges`

List all ranges that the specified group has access to.

```text
lanista groups ranges [groupName] [flags]
```

**Examples**

```bash
lanista groups ranges red-team
```

## `lanista groups remove`

Remove users from groups or revoke group access to ranges.

| Command | What it does |
| --- | --- |
| [`lanista groups remove range`](#lanista-groups-remove-range) | Revoke group access from range(s) |
| [`lanista groups remove user`](#lanista-groups-remove-user) | Remove user(s) from a group |

## `lanista groups remove range`

Revoke a group's access to one or more ranges. For multiple ranges, provide comma-separated rangeIDs (e.g., "range1,range2,range3").

```text
lanista groups remove range [rangeID(s)] [groupName] [flags]
```

**Examples**

```bash
lanista groups remove range LAB2 red-team
```

Also: `ranges`

## `lanista groups remove user`

Remove one or more users from a group. For multiple users, provide comma-separated userIDs (e.g., "user1,user2,user3").

```text
lanista groups remove user [userID(s)] [groupName] [flags]
```

**Examples**

```bash
lanista groups remove user EH red-team
```

Also: `users`

<!-- nav -->
---

← [lanista golden](golden.md) · [All pages](../../../README.md) · [lanista guacamole](guacamole.md) →
<!-- /nav -->
