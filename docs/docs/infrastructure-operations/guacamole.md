<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Guacamole
<!-- /nav -->

# Guacamole

[Apache Guacamole](https://guacamole.apache.org/) shows remote desktops and SSH sessions in the browser. Lanista can run one for the
whole server. It is optional.

## Do you need it?

The [web UI](../using-lanista/web-ui.md#use-your-machines) already has remote desktop and SSH in the browser. That stays, with or without
Guacamole.

| | Built-in remote desktop and SSH | Guacamole |
|---|---|---|
| Extra VM | None | One for the whole server: about 4 GB of RAM and 2 cores |
| Set up | Nothing to do | An admin deploys it once |
| Machines | One range at a time | All ranges you have access to, in one list |
| Copy and paste text | Windows desktops | Yes |
| Copy files | No | Yes |
| Share a live session with a colleague | No | Yes |
| Record sessions | No | Yes, off by default |

## Deploy it (admins)

You need:

- about 4 GB of free RAM and 2 cores
- the template `debian-13-x64-server-template`, [built](../quick-start/build-templates.md)
- internet access on the server, for the first deploy

Then press **Deploy** under **Guacamole** on the **Admin** page of the web UI, or run:

```bash
lanista guacamole deploy
```

The command shows the progress until Guacamole runs. You can stop the command; the deploy goes on. With `--no-wait` it returns at once.

```bash
lanista guacamole status     # does it run, how many machines does it have (everybody)
lanista guacamole logs       # the log of the last deploy (admins)
```

## Use it

In the web UI, on **Connect**:

- **Open Guacamole** shows all your machines.
- **remote desktop here** and **SSH here** next to a machine now open it in Guacamole. Choose the login next to it. **without
  Guacamole** opens the built-in viewer.

With the command:

```bash
lanista guacamole open                          # the list of all your machines
lanista guacamole open web01                    # one machine; you can leave out the range ID
lanista guacamole open ws01 --login localuser   # with another of the machine's logins
lanista guacamole open web01 -r R2              # a machine of another range
```

The command opens your browser and prints the address. The address signs you in, so do not send it to anybody. It works once, for
one minute.

There is **no second password**. Lanista signs you in to Guacamole, and Guacamole to the machine. It uses the logins that
[`lanista connect`](../using-lanista/connect.md#which-logins-it-shows) shows. A machine with more than one login is in the list once for each.

In a session, **Ctrl+Alt+Shift** opens and closes Guacamole's menu, with the clipboard, files and sharing. On a Windows desktop, your
files are also in the drive **Lanista**.

## Who sees which machines

You see the machines of exactly the ranges you have access to in Lanista: your own, those shared with you, and those of your groups.
Admins see all ranges.
To add machines or change permissions, don't use Guacamole's own settings; [share the range](../using-lanista/sharing.md) in Lanista instead.

When somebody loses access to a range, its machines disappear from their list and their open sessions on them end, within about a minute.

## Settings (admins)

They are under **Guacamole** on the **Admin** page of the web UI. With the command:

```bash
lanista guacamole settings                                     # show them
lanista guacamole settings --file-transfer off --clipboard off # change only these
lanista guacamole settings --recording on --recording-days 14
```

| Setting | Default | What it does |
|---|---|---|
| `--file-transfer` | on | Copy files between your computer and the machines |
| `--clipboard` | on | Copy text between your computer and the machines |
| `--sharing` | on | People can share a live session |
| `--recording` | off | Record the sessions of everybody |
| `--recording-days` | 30 | Delete recordings after this many days (1 to 3650) |

### Share a session

In the session, open the menu with **Ctrl+Alt+Shift** and choose **Share**, **Work together**. Send the link to your colleague. They need an account on the same
Lanista server and sign in first if they have not yet. They can use the keyboard and mouse too. The link stops working when your session ends.

### Recordings

> [!WARNING]
> **Privacy**
>
> A recording shows everything on the screen, and may hold passwords and personal data. Tell everybody before you turn it on, and
> check whether the rules where you work allow it.

Admins can play them in Guacamole, under **Settings**, **History**. The files are on the Guacamole VM, in `/var/lib/guacamole/recordings`. Lanista deletes them after the number of days you set.
They are also deleted when you remove Guacamole. Copy those you want to keep.

## Update or repair

Deploy it again. This is also the way after a Lanista update that brings a new version of Guacamole:

```bash
lanista guacamole deploy
```

Recordings and settings stay. Open sessions can end.

## Remove it

```bash
lanista guacamole remove
```

This deletes the VM **with all recordings**. Your ranges are not changed, and the built-in remote desktop keeps working.

## How it works

- Guacamole runs in the VM `ADMIN-guacamole`, in the Proxmox pool `ADMIN`, at `192.0.2.4`.
- You reach it at `https://<server IP>:8080/guacamole/`. Lanista passes the traffic on (a reverse proxy) and tells Guacamole who you are.
  You need no route to the VM.
- Lanista writes the machines and permissions into Guacamole, and keeps them up to date every minute (the sync). An admin can
  start a sync by hand with `lanista guacamole sync`. Changes you make in Guacamole's own database can be overwritten.

## Troubleshooting

| Problem | What to do |
|---|---|
| The deploy failed | Read `lanista guacamole logs`, solve the problem and deploy again |
| The state is `unreachable` | Check in Proxmox that the VM `ADMIN-guacamole` is on. If that does not help, deploy again |
| A machine is missing | Check that `lanista connect` shows it with an address and a login. Then an admin can run `lanista guacamole sync` |
| A machine does not connect | Check that it is on, and that remote desktop (port 3389) or SSH (port 22) is on in it |
| The login is refused | Somebody changed the password on the machine. Lanista only knows the passwords it set up |
| The address from `lanista guacamole open` does not work | It works once, for one minute. Run the command again |

<!-- nav -->
---

← [Outbound WireGuard](outbound-wireguard.md) · [All pages](../../README.md) · [Git Server](git.md) →
<!-- /nav -->
