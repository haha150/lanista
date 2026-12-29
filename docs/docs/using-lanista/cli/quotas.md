<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista quotas
<!-- /nav -->

# lanista quotas

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Quotas](../../administration/quotas.md)

Perform actions related to quotas

| Command | What it does |
| --- | --- |
| [`lanista quotas group`](#lanista-quotas-group) | Perform quota actions for a group (admin only) |
| [`lanista quotas user`](#lanista-quotas-user) | Perform quota actions for a specific user (admin only) |
| [`lanista quotas view`](#lanista-quotas-view) | View effective quotas and current usage |

Also: `quota`

## `lanista quotas group`

Perform quota actions for a group (admin only)

| Command | What it does |
| --- | --- |
| [`lanista quotas group reset`](#lanista-quotas-group-reset) | Remove group default quotas (admin only) |
| [`lanista quotas group set`](#lanista-quotas-group-set) | Set group default quotas (admin only) |

## `lanista quotas group reset`

Remove default resource quota limits for a group, returning members to system defaults. Specify which quotas to reset with flags, or omit flags to reset all.

```text
lanista quotas group reset [flags]
```

**Examples**

```bash
# Only the RAM limit
lanista quotas group reset -g students --ram
# All limits
lanista quotas group reset -g students
```

**Options**

| Option | Meaning |
| --- | --- |
| `--cpu` | reset CPU quota |
| `-g`, `--group <text>` | the group name(s) to reset quotas for (comma-separated for multiple) |
| `--ram` | reset RAM quota |
| `--ranges` | reset ranges quota |
| `--vms` | reset VMs quota |

## `lanista quotas group set`

Set default resource quota limits for a group. These apply to members that don't have per-user overrides. Only provide flags for the quotas you want to change. Use `lanista quotas group reset` to remove limits.

```text
lanista quotas group set [flags]
```

**Examples**

```bash
lanista quotas group set -g students --ram 32 --cpu 16 --vms 6 --ranges 1
```

**Options**

| Option | Meaning |
| --- | --- |
| `--cpu <number>` | CPU core limit |
| `-g`, `--group <text>` | the group name(s) to set quotas for (comma-separated for multiple) |
| `--ram <number>` | RAM limit in GB |
| `--ranges <number>` | range count limit |
| `--vms <number>` | VM count limit |

## `lanista quotas user`

Perform quota actions for a specific user (admin only)

| Command | What it does |
| --- | --- |
| [`lanista quotas user reset`](#lanista-quotas-user-reset) | Remove per-user quota overrides (admin only) |
| [`lanista quotas user set`](#lanista-quotas-user-set) | Set per-user quota overrides (admin only) |

## `lanista quotas user reset`

Remove resource quota limits for one or more users, returning them to group or system defaults. Specify which quotas to reset with flags, or omit flags to reset all quotas. For multiple users, provide comma-separated userIDs.

```text
lanista quotas user reset [flags]
```

**Examples**

```bash
lanista quotas user reset -i JD
```

**Options**

| Option | Meaning |
| --- | --- |
| `--cpu` | reset CPU quota |
| `--ram` | reset RAM quota |
| `--ranges` | reset ranges quota |
| `-i`, `--userid <text>` | the UserID of the user to reset quotas for |
| `--vms` | reset VMs quota |

## `lanista quotas user set`

Set resource quota limits for one or more users. For multiple users, provide comma-separated userIDs (e.g., -i "su,eh,nu"). Only provide flags for the quotas you want to change. Use `lanista quotas user reset` to remove limits.

```text
lanista quotas user set [flags]
```

**Examples**

```bash
lanista quotas user set -i JD --ram 64 --vms 12
lanista quotas user set -i JD,EH --ranges 2
```

**Options**

| Option | Meaning |
| --- | --- |
| `--cpu <number>` | CPU core limit |
| `--ram <number>` | RAM limit in GB |
| `--ranges <number>` | range count limit |
| `-i`, `--userid <text>` | the UserID of the user to set quotas for |
| `--vms <number>` | VM count limit |

## `lanista quotas view`

Display effective quota limits and current resource usage.

```text
lanista quotas view            View your own quotas
lanista quotas view users      View all users' quotas (admin only)
lanista quotas view groups     View all groups' default quotas (admin only)
lanista quotas view defaults   View system-wide default quotas (admin only)
```

```text
lanista quotas view [users|groups|defaults] [flags]
```

**Examples**

```bash
lanista quotas view
lanista quotas view users
```

Also: `status`, `show`

<!-- nav -->
---

← [lanista power](power.md) · [All pages](../../../README.md) · [lanista range](range.md) →
<!-- /nav -->
