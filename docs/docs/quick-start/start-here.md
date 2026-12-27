---
sidebar_position: 0
---

# Start here

From an empty server to a machine you can log in to. Every step shows the `lanista` command; most can also be done in the
[web UI](../using-lanista/web-ui.md). The other pages of this quick start explain each step in more detail.

Everything on this page has been tested on a real server, including Windows domains and
[GOAD](../environment-guides/goad.md).

## 1. Install the server

You need a 64-bit Intel or AMD machine with a network cable, at least 32 GB of RAM and 200 GB of disk. For GOAD, plan
64 GB of RAM and 300 GB of disk. See all the [requirements](./install-lanista.md).

1. Install Debian 13 with only **SSH server** and **standard system utilities** selected.
2. Log in as root and run:

   ```shell
   # terminal-command-root-at-debian
   apt update && apt install -y curl sudo ca-certificates
   # terminal-command-root-at-debian
   curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash
   ```

3. Answer `y` to installing the server, choose **I Understand** and accept the license. Check the suggested values, fill in the name, email
   address, user ID and password of the first admin (you), and choose **Install**.

The server restarts by itself and the install goes on. Your SSH session ends; log in again and run `lanista-install-status`
as root to follow it.

Is Proxmox already on the machine? Read [this page](../deployment-options/proxmox.md) first.

## 2. Get your login

When the install is done, run this as root on the server:

```shell-session
#terminal-command-lanista-root
lanista-install-status
```

It shows the first admin's user ID, password and API key. Save them: running the command again makes a new API key,
and the old one stops working.

**Web UI:** open `https://<server IP>:8080/ui` and sign in with the user ID and password. Your browser warns about the
certificate, because the server made it itself.

## 3. Connect your own computer

Install the client:

```bash
# Linux and macOS. Answer n if it asks about installing the server
# terminal-command-local
curl -sSf https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash
```

```powershell
# Windows, in PowerShell
# terminal-command-powershell
irm https://raw.githubusercontent.com/haha150/lanista/main/install.ps1 | iex
```

Tell it where the server is:

```shell-session
#terminal-command-local
lanista config set url <server IP>
```

This is saved in `.config/lanista/config.yml` in your home folder (on Windows too). `lanista config` shows the settings.

Then save your API key and check that it works:

```shell-session
#terminal-command-local
lanista apikey
#terminal-command-local
lanista version
```

On a Linux machine without a desktop, `lanista apikey` can't store the key. Use `lanista config set api_key` instead: it saves the key in the config file, which only you can read.

This lets you control the server. To reach the machines in your range, also set up the VPN, once:

```shell-session
#terminal-command-local
lanista user wireguard > lanista.conf
```

Import the file in the [WireGuard app](https://www.wireguard.com/install/) and turn it on.
**Web UI:** the **Connect** page has the same file, and a QR code for phones.

## 4. Build a template

Templates are the clean machines that ranges are made of. A new server has none built. Start with one:

```shell-session
#terminal-command-local
lanista templates list
#terminal-command-local
lanista templates build -n debian-13-x64-server-template
#terminal-command-local
lanista templates logs -f
```

Press `Ctrl+C` to stop following the logs; the build goes on. Wait until `lanista templates list` shows it as built: the
next step needs it. Without `-n` it builds every template in the list, which can
take hours.

**Web UI:** on the **Templates** page, select the template and build it.

## 5. Deploy your first range

Save this as `range.yml`. It is one Debian machine; Lanista adds the router.

```yaml title="range.yml"
lanista:
  - vm_name: "{{ range_id }}-web01"
    hostname: "{{ range_id }}-web01"
    template: debian-13-x64-server-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 2
    cpus: 2
    linux: true
```

```shell-session
#terminal-command-local
lanista range config set -f range.yml
#terminal-command-local
lanista range plan
#terminal-command-local
lanista range deploy
#terminal-command-local
lanista range logs -f
```

`range plan` only shows what would happen. When `lanista range status` says `SUCCESS`, the range is ready.

**Web UI:** paste the text on the **Config** page, save it, and press **Deploy** on the **Range** page.

## 6. Use your machines

With WireGuard on:

```shell-session
#terminal-command-local
lanista connect
#terminal-command-local
lanista connect web01
```

The first command lists every machine with its address and login. The second logs you in; Windows machines open in remote
desktop. More in [Connect to your machines](../using-lanista/connect.md).

## 7. Keep it up to date

Admins see in the web UI and in `lanista version` when there is a new version.

```shell-session
# On the server
#terminal-command-lanista
sudo lanista-server --upgrade
# On your computer
#terminal-command-local
lanista update client
```

The upgrade saves the old version with its database, and goes back to it if the new one doesn't work. More in
[Updating](../infrastructure-operations/updating.md).

## What's next

- [Add your team](./create-a-user.md), and [share ranges](../using-lanista/sharing.md)
- [Range configuration](../configuration.mdx): Windows domains, more networks and firewall rules
- [Testing mode](./testing-mode.md): take a snapshot, cut off the internet, and go back afterwards
- [Blueprints](../using-lanista/blueprints.md): ready-made ranges, such as [GOAD](../environment-guides/goad.md)
- [Tailnets](../infrastructure-operations/tailnets.md): reach ranges with the Tailscale app, and share them
- [All commands](../using-lanista/cli.md)
