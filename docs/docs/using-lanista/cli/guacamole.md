<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista guacamole
<!-- /nav -->

# lanista guacamole

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Guacamole](../../infrastructure-operations/guacamole.md)

Apache Guacamole shows remote desktops and SSH sessions in the browser. An admin deploys it once for the whole server. Everybody then sees the machines of the ranges they have access to, without another password. The remote desktop and SSH of the web UI work without it.

| Command | What it does |
| --- | --- |
| [`lanista guacamole deploy`](#lanista-guacamole-deploy) | Deploy, update or repair Guacamole (admin) |
| [`lanista guacamole logs`](#lanista-guacamole-logs) | Show the log of the last deploy (admin) |
| [`lanista guacamole open`](#lanista-guacamole-open) | Open Guacamole, or one machine in it, in your browser |
| [`lanista guacamole remove`](#lanista-guacamole-remove) | Delete Guacamole's VM and all recordings (admin) |
| [`lanista guacamole settings`](#lanista-guacamole-settings) | Show the settings, or change those you give (admin) |
| [`lanista guacamole status`](#lanista-guacamole-status) | Show whether Guacamole runs, and its settings |
| [`lanista guacamole sync`](#lanista-guacamole-sync) | Update the machines and permissions in Guacamole now (admin) |

Also: `guac`

## `lanista guacamole deploy`

Creates the VM ADMIN-guacamole, or updates and repairs it when it is there already. It needs about 4 GB of RAM, 2 cores, and the template debian-13-x64-server-template. Shows the progress until it is done. The deploy goes on when you stop this command.

```text
lanista guacamole deploy [flags]
```

**Examples**

```bash
lanista guacamole deploy
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-wait` | return at once instead of showing the progress |

## `lanista guacamole logs`

Show the log of the last deploy (admin)

```text
lanista guacamole logs [flags]
```

**Examples**

```bash
lanista guacamole logs
```

## `lanista guacamole open`

Without a machine: opens the list of all machines you have access to. It also prints the address. The address signs you in, so do not share it. It works once, for one minute.

```text
lanista guacamole open [machine] [flags]
```

**Examples**

```bash
lanista guacamole open
lanista guacamole open web01
lanista guacamole open ws01 --login localuser
```

**Options**

| Option | Meaning |
| --- | --- |
| `--login <text>` | the account to log in with (default: the machine's first one) |

## `lanista guacamole remove`

Delete Guacamole's VM and all recordings (admin)

```text
lanista guacamole remove [flags]
```

**Examples**

```bash
lanista guacamole remove
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |

Also: `rm`

## `lanista guacamole settings`

Show the settings, or change those you give (admin)

```text
lanista guacamole settings [flags]
```

**Examples**

```bash
lanista guacamole settings
lanista guacamole settings --file-transfer off --clipboard off
lanista guacamole settings --recording on --recording-days 14
```

**Options**

| Option | Meaning |
| --- | --- |
| `--clipboard <text>` | on or off: copy text to and from the machines |
| `--file-transfer <text>` | on or off: copy files to and from the machines |
| `--recording <text>` | on or off: record the sessions of everybody (tell them first) |
| `--recording-days <number>` | delete recordings after this many days, 1 to 3650 |
| `--sharing <text>` | on or off: people can share a live session with a colleague |

## `lanista guacamole status`

Show whether Guacamole runs, and its settings

```text
lanista guacamole status [flags]
```

**Examples**

```bash
lanista guacamole status
```

## `lanista guacamole sync`

Lanista does this by itself. Use it when a change does not show up.

```text
lanista guacamole sync [flags]
```

**Examples**

```bash
lanista guacamole sync
```

<!-- nav -->
---

← [lanista groups](groups.md) · [All pages](../../../README.md) · [lanista invite](invite.md) →
<!-- /nav -->
