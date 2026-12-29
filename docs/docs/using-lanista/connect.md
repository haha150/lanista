<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Connect to Your Machines
<!-- /nav -->

# Connect to Your Machines

`lanista connect` shows everything you need to reach a range from your own computer. The **Connect** page of the [web UI](web-ui.md) shows the same.

```shell-session
lanista connect
1. Connect this computer to range JS (10.2.0.0/16), once:

   lanista user wireguard > lanista.conf      import the file in the WireGuard app
   or: lanista tailnet join team              prints the command for the Tailscale app

2. Use the machines:

+----------+------------+-------+--------------------+----------+--------------------------+
| MACHINE  |  ADDRESS   | POWER |       LOGIN        | PASSWORD |       CONNECT WITH       |
+----------+------------+-------+--------------------+----------+--------------------------+
| JS-web01 | 10.2.10.12 | on    | debian             | debian   | lanista connect JS-web01 |
| JS-ws01  | 10.2.10.21 | on    | JS-ws01\localuser  | password | lanista connect JS-ws01  |
|          |            |       | corp\domainuser    | password |                          |
+----------+------------+-------+--------------------+----------+--------------------------+
```

The tailnet line is there when the range is on a [tailnet](../infrastructure-operations/tailnets.md) you may use.

## Log in to a machine

```bash
lanista connect web01                                  # SSH; you can leave out the range ID
lanista connect web01 --login root --key ~/.ssh/mykey  # another account
lanista connect ws01                                   # Windows: saves ws01.rdp and opens it
```

On Linux the remote desktop file is only saved; open it with an app such as Remmina.

If ssh says that the host identification has changed, the machine was rebuilt since your last login. Remove the old entry with `ssh-keygen -R <address>`.

With [SSH key authentication](ssh-key-authentication.md), get the range's key with `lanista range machine-credentials` and add `--key`.

## In the browser

Without WireGuard or a tailnet, use **remote desktop here** or **SSH here** on the **Connect** page of the [web UI](web-ui.md#use-your-machines). They need remote desktop (port 3389) or SSH (port 22) to be on in the machine, as Lanista's templates have it.

If your server has [Guacamole](../infrastructure-operations/guacamole.md), `lanista guacamole open web01` opens a machine there. It adds
file transfer and sharing a session with a colleague.

## Other ranges and people

- `lanista connect -r <rangeID>` shows another range you have access to.
- Admins can add `--user <userID>` to see what somebody else sees.
- For scripts, `lanista connect --json` prints the same data as JSON.

## Which logins it shows

The accounts Lanista sets up: the template's own account, and the domain accounts from the range config. It does not know about passwords you change on a machine, about accounts that roles create, or about machines that are `unmanaged` or not in the range config.

<!-- nav -->
---

← [Web UI](web-ui.md) · [All pages](../../README.md) · [Manage VMs](manage-vms.md) →
<!-- /nav -->
