<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Backups of Lanista
<!-- /nav -->

# Backups of Lanista

Lanista can back up itself, and put a backup back on the same server or on a new one. A backup is one encrypted file, usually
smaller than 100 MB.

| In the backup | Not in the backup |
|---|---|
| Users, groups, ranges, access rights, blueprints and the log history | VMs and their disks: use the backups of [Proxmox](https://pve.proxmox.com/wiki/Backup_and_Restore) for those that you can't deploy again |
| Range configs, and the SSH keys of their VMs | Built templates: build them again |
| Your own templates, Ansible roles, collections and sources | ISO files |
| `config.yml` | |
| VPN keys, tailnets with their devices, and the Guacamole settings | Recorded Guacamole sessions, and [repositories on the Git server](git.md#backups) |

## Every day

Choose a folder on another disk or on a network share. If it is on the disk of Lanista, the backups are lost together with it.

```shell
# On the server, as root
lanista-server --backup-daily /mnt/backup
```

It asks for a password, makes the first backup at once, and from then on one every day. The newest 7 stay; to keep more, set
`backup_keep: 30` in `/opt/lanista/config.yml`. Several Lanista servers can use the same folder.

> [!WARNING]
> **Keep the password somewhere else too**
>
> Without the password nobody can open the backup. The server has it in `/etc/lanista/backup-password`, which is gone together with the server.

Admins see on the **Admin** page of the web UI when the last backup was made, and on every page if it fails. In the terminal:

```shell
lanista backup status
lanista backup run
```

`lanista backup status` ends with an error if the last backup failed or is more than two days old, so a monitoring system can use it.

`lanista-server --backup-daily off` stops the daily backups.

## Once

```shell
# On the server, as root
lanista-server --backup /mnt/usb
```

Lanista keeps running. Scripts can give the password in the environment variable `LANISTA_BACKUP_PASSWORD`.

## Restoring

### On the same server

```shell
# On the server, as root
lanista-server --restore /mnt/backup/lanista-backup-pve1-20261226-030000.tar.gz.gpg
```

It checks the backup, shows what is in it and asks before it changes anything. Lanista stops for a few minutes; VMs keep running
and stay in their ranges. What was there before is saved in `/opt/lanista/previous-versions`, in a folder that ends with `-before-restore`.

### On a new server

1. [Install Lanista](../quick-start/install-lanista.md), the same version as in the backup or a newer one. The first admin that the installer asks for can have the same name as in the backup.
2. If you have backups of VMs, restore them in Proxmox now, **with the same VM IDs as before**. Lanista puts them back into their ranges.
3. Restore the backup with the same command as above.

Lanista makes the accounts of all users in Linux and Proxmox again. Their passwords and API keys stay the same. The new server keeps its own
network and storage settings. At the end, the restore lists what is left to do, for example:

```plain
Lanista is restored and runs.
- Build these templates again: debian-12-x64-server-template
- The VMs of these ranges are gone, deploy them again: JD
- The address of the server changed from 192.168.1.10 to 192.168.1.20, so everybody needs a new WireGuard file: lanista user wireguard
```

If the new server gets the address of the old one, the WireGuard files of the users keep working.

### If something goes wrong

A restore can be repeated: solve the problem that it shows and run the same command again.

The backup is a normal archive, encrypted with [GnuPG](https://gnupg.org). To look into it without Lanista:

```shell
gpg -d lanista-backup-pve1-20261226-030000.tar.gz.gpg | tar -tz
```

<!-- nav -->
---

← [Lanista behind a web proxy](web-proxy.md) · [All pages](../../README.md) · [Updating Lanista](updating.md) →
<!-- /nav -->
