<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista alerts
<!-- /nav -->

# lanista alerts

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Alerts and Activity](../../administration/alerts.md)

What needs an admin: full disks, failed backups, new versions (admin only).

Lanista looks every ten minutes, and can send alerts by e-mail, Discord, Slack, Teams, Telegram and more.

| Command | What it does |
| --- | --- |
| [`lanista alerts add`](#lanista-alerts-add) | Send alerts to this address too |
| [`lanista alerts rm`](#lanista-alerts-rm) | Stop sending alerts to an address |
| [`lanista alerts status`](#lanista-alerts-status) | Show the alerts, how full the disks are, and where alerts are sent |
| [`lanista alerts test`](#lanista-alerts-test) | Send a test message to all addresses |

## `lanista alerts add`

Send alerts to this address too. It gets a test message, and is only added when that works.

The addresses are those of `notify.urls` in a range config. Without one the command asks for it, so that a password in it does not get into the history of your shell.

```text
lanista alerts add [address] [flags]
```

**Examples**

```bash
lanista alerts add 'smtp://user:password@mail.example.com:587/?fromAddress=lanista@example.com&toAddresses=me@example.com'
lanista alerts add 'discord://token@webhookid'
```

## `lanista alerts rm`

Stop sending alerts to an address

```text
lanista alerts rm <id> [flags]
```

**Examples**

```bash
# `lanista alerts status` shows the IDs
lanista alerts rm h3k9xq
```

Also: `remove`

## `lanista alerts status`

Show the alerts, how full the disks are, and where alerts are sent.

Ends with an error when there is a problem.

```text
lanista alerts status [flags]
```

**Examples**

```bash
lanista alerts status
```

Also: `list`

## `lanista alerts test`

Send a test message to all addresses

```text
lanista alerts test [flags]
```

**Examples**

```bash
lanista alerts test
```

<!-- nav -->
---

← [lanista activity](activity.md) · [All pages](../../../README.md) · [lanista ansible](ansible.md) →
<!-- /nav -->
