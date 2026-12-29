<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista users
<!-- /nav -->

# lanista users

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Create Additional Users](../../quick-start/create-a-user.md), [Admin Notes](../../administration/admin.md)

Perform actions related to users

| Command | What it does |
| --- | --- |
| [`lanista users add`](#lanista-users-add) | Add a user to Lanista |
| [`lanista users apikey`](#lanista-users-apikey) | Get a new Lanista apikey for a user |
| [`lanista users approve`](#lanista-users-approve) | Make the accounts of people who asked for one (admin only) |
| [`lanista users creds`](#lanista-users-creds) | Perform actions related to Proxmox credentials |
| [`lanista users demote`](#lanista-users-demote) | Make an admin a normal user |
| [`lanista users list`](#lanista-users-list) | List information about a user (alias: status) |
| [`lanista users promote`](#lanista-users-promote) | Make a user an admin of Lanista |
| [`lanista users reject`](#lanista-users-reject) | Refuse people who asked for an account (admin only) |
| [`lanista users rm`](#lanista-users-rm) | Remove a user from Lanista |
| [`lanista users waiting`](#lanista-users-waiting) | Show who asked for an account with an invite link (admin only) |
| [`lanista users wireguard`](#lanista-users-wireguard) | Get the Lanista wireguard configuration for a user |

Also: `user`

## `lanista users add`

Add a user to Lanista

```text
lanista users add [flags]
```

**Examples**

```bash
lanista users add -n "John Smith" -i JS -e john.smith@example.com
# An admin
lanista users add -n "Jane Doe" -i JD -e jane.doe@example.com --admin
```

**Options**

| Option | Meaning |
| --- | --- |
| `-a`, `--admin` | set this flag to make the user an admin of Lanista |
| `-e`, `--email <text>` | the email for the user |
| `-n`, `--name <text>` | the name of the user (typically 'first last') |
| `-p`, `--password <text>` | the password for the user (must be at least 8 characters long, omit to prompt and generate a random password) |
| `-i`, `--userid <text>` | the UserID of the new user (2-20 chars, typically capitalized initials) |

## `lanista users apikey`

Get a new Lanista apikey for a user

```text
lanista users apikey [flags]
```

**Examples**

```bash
# Your own key: the old one stops working
lanista users apikey
# An admin, for user JS
lanista users apikey -u JS
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |
| `--value` | output only the API key value without table formatting |

## `lanista users approve`

Make the accounts of people who asked for one (admin only)

```text
lanista users approve <userID>... [flags]
```

**Examples**

```bash
lanista users approve JS
lanista users approve JS EH --no-wait
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-wait` | return at once instead of waiting for the accounts |

## `lanista users creds`

Perform actions related to Proxmox credentials

| Command | What it does |
| --- | --- |
| [`lanista users creds get`](#lanista-users-creds-get) | Get Proxmox credentials for a user |
| [`lanista users creds set`](#lanista-users-creds-set) | Set the proxmox password for a Lanista user |

## `lanista users creds get`

Get Proxmox credentials for a user

```text
lanista users creds get [flags]
```

**Examples**

```bash
lanista users creds get
# An admin, for user JS
lanista users creds get -u JS
```

## `lanista users creds set`

Set the proxmox password for a Lanista user

```text
lanista users creds set [flags]
```

**Examples**

```bash
# Asks for the new password
lanista users creds set
lanista users creds set -i JS
```

**Options**

| Option | Meaning |
| --- | --- |
| `-p`, `--password <text>` | the proxmox password of the user (omit to be asked for it) |
| `-i`, `--userid <text>` | the UserID of the user (default: the user ID of the API key) |

## `lanista users demote`

Make an admin a normal user

```text
lanista users demote [flags]
```

**Examples**

```bash
lanista users demote -i JS
```

**Options**

| Option | Meaning |
| --- | --- |
| `-i`, `--userid <text>` | the UserID of the user |

## `lanista users list`

Optionally supply the value "all" to retrieve information about all users.

```text
lanista users list [all] [flags]
```

**Examples**

```bash
lanista users list
lanista users list all
```

Also: `status`

## `lanista users promote`

Make a user an admin of Lanista

```text
lanista users promote [flags]
```

**Examples**

```bash
lanista users promote -i JS
```

**Options**

| Option | Meaning |
| --- | --- |
| `-i`, `--userid <text>` | the UserID of the user |

## `lanista users reject`

Refuse people who asked for an account (admin only)

```text
lanista users reject <userID>... [flags]
```

**Examples**

```bash
lanista users reject JS
```

## `lanista users rm`

Remove a user from Lanista

```text
lanista users rm [flags]
```

**Examples**

```bash
lanista users rm -i JS
# Also the range that was made with the user, and its VMs
lanista users rm -i JS --delete-range
```

**Options**

| Option | Meaning |
| --- | --- |
| `--delete-range` | also delete the range that was made with the user, and its VMs |
| `--no-prompt` | skip the confirmation prompt |
| `-i`, `--userid <text>` | the UserID of the user to remove |

Also: `remove`, `delete`

## `lanista users waiting`

Show who asked for an account with an invite link (admin only)

```text
lanista users waiting [flags]
```

**Examples**

```bash
lanista users waiting
```

## `lanista users wireguard`

Get the Lanista wireguard configuration for a user

```text
lanista users wireguard [flags]
```

**Examples**

```bash
lanista users wireguard > lanista.conf
# An admin, for user JS
lanista users wireguard -u JS > js.conf
```

See also: [Create Additional Users](../../quick-start/create-a-user.md), [Wireguard](../../troubleshooting/wireguard.md)

<!-- nav -->
---

← [lanista update](update.md) · [All pages](../../../README.md) · [lanista version](version.md) →
<!-- /nav -->
