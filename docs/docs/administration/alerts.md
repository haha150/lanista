<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Alerts and Activity
<!-- /nav -->

# Alerts and Activity

Both are for admins only, and also on the Admin page of the web UI.

## Alerts

Lanista looks every ten minutes, and has an alert when

- a disk of the server, or a storage for VMs or ISO files, is 90% full. In a [cluster](../infrastructure-operations/cluster.md), that includes the storages of all nodes.
- the daily [backup](../infrastructure-operations/backups.md) failed, or there was none for two days
- the [end date](schedule-and-end-date.md) of a range is reached, but its VMs cannot be deleted
- somebody asked for an account with an [invite link](invite-links.md) and waits for an admin
- there is a [new version](../infrastructure-operations/updating.md) of Lanista, or of GitLab for the [Git server](../infrastructure-operations/git.md)

The web UI shows problems to admins on every page. On the command line:

```shell-session
lanista alerts status
```

It ends with an error when there is a problem, so that scripts can use it too.

### Get a message

Alerts can go to e-mail, Discord, Slack, Teams, Telegram, ntfy, Gotify and more, or as JSON to a web page of yours:

```shell-session
lanista alerts add
Address: smtp://user:password@mail.example.com:587/?fromAddress=lanista@example.com&toAddresses=me@example.com
```

The addresses look like those of [`notify.urls`](../configuration.md) in a range config. Lanista sends a test message first, and adds the address only if that works. Addresses are encrypted in the database, and nobody can read their passwords again.

You get one message when a problem starts, and one when it is solved. `lanista alerts test` sends a test message to all addresses, and `lanista alerts rm ID` removes one.

### When a disk counts as full

Set it in `/opt/lanista/config.yml`; 0 turns the alerts about disks off:

```yaml
disk_warning_percent: 85
```

When a disk stays full, VMs stop with errors. To get room, delete ranges, snapshots, templates or ISO files that nobody needs.

## Activity

Who deployed, deleted, shared or changed something, and when:

```shell-session
lanista activity
lanista activity --by BOB
lanista activity --about RANGE1 -n 500
```

This has every change that worked, through the command line, the web UI and the API, for a year. It doesn't have what somebody only looked at, what is in a config, or passwords. When an admin acts for somebody else, both are named. The output of deployments is in `lanista range logs history`.

<!-- nav -->
---

← [Quotas](quotas.md) · [All pages](../../README.md) · [Auto Shutdown](auto-shutdown.md) →
<!-- /nav -->
