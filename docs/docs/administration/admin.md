<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Admin Notes
<!-- /nav -->

# Admin Notes

## New users

Add one with `lanista users add`, or share an [invite link](invite-links.md), with which people make their own accounts and you only approve them.

## Manage users

`-i` is the user ID. With `--user`, you run a command for somebody else.

```bash
lanista users list all
lanista users rm -i JD                       # the account. The range stays
lanista users rm -i JD --delete-range        # the account, its range and all VMs in it

lanista users apikey --user JD               # a new API key. The old one stops working
lanista users wireguard --user JD > jd.conf  # the VPN file
lanista users creds get --user JD            # the login for the web UI and Proxmox
lanista users creds set -i JD                # another password; asks for it
```

## Is the server fast enough?

`lanista diagnostics` shows the CPU and the storage, and measures the disk. It takes about ten seconds. Under about 200 `FSYNCS/SECOND`, the disk
slows down deploys with several VMs. In the web UI: **Speed of the server** on the *Admin* page.

## Promoting/Demoting a user to/from admin

```shell-session
lanista users promote -i JD
lanista users demote -i JD
```

In the web UI, use **Make admin** and **Remove admin** on the *Admin* page. This changes the user in Lanista and in Proxmox (group `lanista_admins`). You cannot change yourself, so there is always an admin left.

## Default ranges for new users

By default, Lanista creates a default range for each new user, including automatically provisioned SSO users and the initial admin account. To create users without a default range, set:

```yaml title="/opt/lanista/config.yml"
create_default_range: false
```

The default is `true` when this setting is omitted. Setting it to `false` skips the range record, range files, network and Proxmox pool setup, and range-specific permissions. User account provisioning continues normally.

This setting only affects new users; it does not remove or change existing ranges. Create or share ranges separately as needed. To also allow account creation on first SSO login, set `sso_require_existing_user: false`; see [SSO account requirements](sso.md#account-requirements).

## Forcing a range out of testing mode

```shell-session
lanista testing stop --force -r <rangeID>
```

This ends testing mode also when a snapshot cannot be reverted.

## Crash details

After an unexpected error, the details are in the log of the service:

```shell-session
# On the server, as root
journalctl -u lanista -u lanista-admin --since -1h
```

## Log history retention

Lanista keeps the last 100 deploy/build logs per range and per user (for template builds). To change this limit:

```yaml title="/opt/lanista/config.yml"
max_log_history: 25
```

```shell-session
# On the server, as root
systemctl restart lanista
```

## Auto shutdown

Lanista can automatically power off idle ranges after a configurable timeout. Set a server-wide default in the config file:

```yaml title="/opt/lanista/config.yml"
inactivity_shutdown_timeout: 4h
```

The value is a time span (e.g. `4h`, `30m`, `1h30m`). Set to `0` or omit to disable. Changes are picked up automatically without restarting the services.

Individual ranges can override the server default with `lanista range auto-shutdown set --timeout <duration>`. See the [Auto Shutdown](auto-shutdown.md) docs for details.

Users can also turn a range on and off at fixed times, and give it an end date at which its VMs are deleted: see [Schedule and End Date](schedule-and-end-date.md).

## Get the total resources for a range config

```
yq '{"Total VMs": (.lanista.[] as $vm_item ireduce (0; . + 1)),"Total CPUs": (.lanista.[] as $vm_item ireduce (0; . + $vm_item.cpus)),"Total RAM (GB)": (.lanista.[] as $vm_item ireduce (0; . + $vm_item.ram_gb))}' /opt/lanista/ranges/<rangeID>/range-config.yml
```

<!-- nav -->
---

← [Administration](README.md) · [All pages](../../README.md) · [Invite Links](invite-links.md) →
<!-- /nav -->
