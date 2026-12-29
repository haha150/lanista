<!-- nav -->
[Docs](../../README.md) › [Start](README.md) › Use the CLI locally
<!-- /nav -->

# Use the CLI locally

## WireGuard

The easiest way to interact with Lanista is over WireGuard which allows the lanista CLI to talk to the API server
and allows you to access VMs directly - via SSH, RDP, KasmVNC, etc.
To get the WireGuard configuration file for your user, run the `user wireguard` command.
Admins can get WireGuard configurations for other users with the `user wireguard --user <UserID>` command.

Once connected, the lanista client's default url (`https://198.51.100.1:8080`)
will work for all future commands. Without WireGuard, tell the client where the server is, once: `lanista config set url <server IP>`.
`lanista config` shows all settings, and `lanista config unset url` goes back to the default.

```shell-session
lanista user wireguard | tee lanista.conf
[Interface]
PrivateKey = KBxrT+PFLClI+uJo9a6XLm/b23vbqL5KmNQ5Ac6uwGI=
Address = 198.51.100.2/32

[Peer]
PublicKey = 5nlDO6gtqVXI89xQNkd2c2L0US7RnPinbAlfiyWHHBM=
Endpoint = 10.2.99.240:51820
AllowedIPs = 10.2.0.0/16, 198.51.100.1/32
PersistentKeepalive = 25
```

**On your local machine**, import this WireGuard configuration (`lanista.conf`) into the [WireGuard GUI client](https://www.wireguard.com/install/) or on the command line with [wg-quick](https://manpages.ubuntu.com/manpages/jammy/man8/wg-quick.8.html) and connect. `wg setconf` is not supported by this configuration. Now you can directly interact with range VMs as if you were on the same network.

## Setting up the Lanista client locally

**Linux**

The same installer script used to install the server will install the client on a Linux machine.

```shell
# All-in-one command
curl -s https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash

# If you want to check out the install script
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
cat install.sh
chmod +x install.sh
./install.sh
```

**macOS**

The same installer script used to install the server will install the client on a macOS machine.


```shell
# All-in-one command
curl -s https://raw.githubusercontent.com/haha150/lanista/main/install.sh | zsh

# If you want to check out the install script
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
cat install.sh
chmod +x install.sh
./install.sh
```

**Windows**

> [!NOTE]
> This documentation assumes the use of the Windows Terminal and Powershell (not cmd.exe and batch).

The installer gets the newest release, checks it and puts it in `%LOCALAPPDATA%\Programs\Lanista`. It needs no administrator rights.

```shell-session
irm https://raw.githubusercontent.com/haha150/lanista/main/install.ps1 | iex

lanista
Lanista client v1.2.0

Lanista is a CLI application to control a Lanista server
This application can manage users as well as ranges.
...
```

If you don't want to use the powershell script you can copy the correct Lanista client binary (get it [here](https://github.com/haha150/lanista/releases)) to your Windows device and place it in your PATH.

## Set the API Key

With an [invite link](../administration/invite-links.md) you need neither this nor the address of the server: `lanista signup '<link>'` makes your account and saves both.

Using the key from the previous step, run `lanista apikey` and provide the user API key.

**Linux**

```shell-session
lanista apikey
[INFO]  Enter your Lanista API Key for https://198.51.100.1:8080:
JD._7Gx2T5kTUSD%uTWZ*lFi=Os6MpFR^OrG+yT94Xt
[INFO]  Lanista API key set successfully
```

> [!TIP]
> On headless Linux systems or Linux systems without a keyring, save the key in the config file instead: `lanista config set api_key`
>
> The key is not encrypted there, but only you can read the file. The environment variable `LANISTA_API_KEY` works too.

**macOS**

```shell-session
lanista apikey
[INFO]  Enter your Lanista API Key for https://198.51.100.1:8080:
JD._7Gx2T5kTUSD%uTWZ*lFi=Os6MpFR^OrG+yT94Xt
[INFO]  Lanista API key set successfully
```

> [!TIP]
> On headless macOS systems or macOS systems without a keyring, save the key in the config file instead: `lanista config set api_key`
>
> The key is not encrypted there, but only you can read the file. The environment variable `LANISTA_API_KEY` works too.

**Windows**

```shell-session
lanista apikey
[INFO]  Enter your Lanista API Key for https://198.51.100.1:8080:
JD._7Gx2T5kTUSD%uTWZ*lFi=Os6MpFR^OrG+yT94Xt
[INFO]  Lanista API key set successfully
```

With the API key set, all user commands are available!

You can manage your range, enter/exit testing mode, and more from your local machine.

`lanista -h` will show you all the options.

<!-- nav -->
---

← [Create Additional Users](create-a-user.md) · [All pages](../../README.md) · [Build Templates](build-templates.md) →
<!-- /nav -->
