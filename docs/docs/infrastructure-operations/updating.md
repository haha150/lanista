---
sidebar_position: 7
title: "🆙 Updating"
---

import Tabs from '@theme/Tabs';
import TabItem from '@theme/TabItem';

# 🆙 Updating Lanista

:::tip[Don't trust the binaries?]

    Lanista binaries are built in CI, but you can always [build them from source](../developers/building-from-source) yourself.

:::

## Is there a new version?

Admins see it at the top of the web UI and in `lanista version`. On the server:

```shell
sudo lanista-server --upgrade --check
```

The server asks GitHub once a day for the newest version number and sends nothing about itself. With a [Git server](./git.md), it also
asks Docker Hub for the newest GitLab. To turn that off, set
`check_for_updates: false` in `/opt/lanista/config.yml`.

## Updating a Lanista server

:::warning

Version 0.11 and older can't be updated to a newer version. The update refuses that and changes nothing: install the new version
from scratch, on a clean server.

:::

```shell
sudo lanista-server --upgrade
```

It asks no questions:

1. It stops before changing anything if a template is being built, a range is being deployed, or the checksum of the download is wrong.
2. It saves the installed version, with its database and settings, in `/opt/lanista/previous-versions`.
3. It installs the new version and the Ansible roles and tools that it needs. VMs keep running; the API and web UI are away until that is done.
4. It updates the `lanista` command on the server to the same version.
5. If the new version doesn't work, or a download fails, it puts the saved one back.

`--to v1.2.0` installs that release instead of the newest. Older releases than the installed one are refused. The log is in `/opt/lanista/install/upgrade.log`.

To do it every Sunday at 4:00:

```shell
echo '0 4 * * 0 root /opt/lanista/lanista-server --upgrade' | sudo tee /etc/cron.d/lanista-upgrade
```

The newest 3 saved versions stay, older ones are removed. They hold passwords and keys. They are on the same disk as Lanista, so they are no replacement for a [backup](backups.md).

### If the power goes out during an update

Download the `lanista-server` file of the [newest release](https://github.com/haha150/lanista/releases) and run it with
`--update`, as described in [Updating a Lanista server manually](#updating-a-lanista-server-manually). It puts all program
files back and keeps your database.

### With the install script

The install script finds the server and updates it too. It saves the installed version, but doesn't put it back when the new one doesn't work.

```shell
# terminal-command-local
ssh user@lanista

# All-in-one command
curl -s https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash

# If you want to check out the install script
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
cat install.sh
chmod +x install.sh
./install.sh

[+] Client install prefix set to /usr/local/bin
[+] Created temp dir at /tmp/lanista-client.AvRubQ
[+] Architecture detected as x86_64
[+] OS detected as Linux
[+] Downloaded lanista-client_linux-amd64 into /tmp/lanista-client.AvRubQ
[+] Downloaded lanista checksums file into /tmp/lanista-client.AvRubQ
[+] Checksum of /tmp/lanista-client.AvRubQ/lanista-client_linux-amd64 verified
[+] Install prefix already exists. No need to create it.
[+] Asking for sudo password to install file: /tmp/lanista-client.AvRubQ/lanista to directory: /usr/local/bin/
[sudo] password for debian:
[+] Installed lanista-client_linux-amd64 to /usr/local/bin/ as 'lanista'
[+] Lanista client installation complete
[+] Shell completions already installed
[+] Lanista server already installed in /opt/lanista
[?] Would you like to update the Lanista server on this host?
[?] (y/n): y
[+] Updating Lanista server
[+] Downloaded lanista-server into /tmp/lanista-client.AvRubQ
[+] Checksum of /tmp/lanista-client.AvRubQ/lanista-server verified
Saved the installed version and its database in /opt/lanista/previous-versions/20261222-180000.000
Extracting lanista to /opt/lanista...
Lanista files extracted successfully
Lanista updated to v1.2.0
```

:::warning

    The Lanista server binary will refuse to update if any `ansible` or `packer` processes are active on the machine to prevent possible interruption to active range or template activity.

:::

## Updating the Lanista client

<Tabs groupId="operating-systems">
  <TabItem value="linux" label="Linux">
Run the update command

```shell
#terminal-command-local
lanista update client
```

OR

The same installer script used to install the server/client will update the client on a Linux machine.

```shell
# All-in-one command
#terminal-command-local
curl -s https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash

# If you want to check out the install script
#terminal-command-local
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
#terminal-command-local
cat install.sh
#terminal-command-local
chmod +x install.sh
#terminal-command-local
./install.sh
```

  </TabItem>
  <TabItem value="macos" label="macOS">

Run the update command

```shell
#terminal-command-local
lanista update client
```

OR

The same installer script used to install the server/client will update the client on a macOS machine.


```shell
# All-in-one command
#terminal-command-local
curl -s https://raw.githubusercontent.com/haha150/lanista/main/install.sh | zsh

# If you want to check out the install script
#terminal-command-local
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
#terminal-command-local
cat install.sh
#terminal-command-local
chmod +x install.sh
#terminal-command-local
./install.sh
```
  </TabItem>
  <TabItem value="windows" label="Windows">

Run the update command

```
PS C:\> lanista update client
```

  </TabItem>
</Tabs>

## Updating a Lanista server manually

Updating a Lanista server manually is easy:

1. Download the server [release binary](https://github.com/haha150/lanista/releases) (or build from source) of the version you wish to update to.
1. Copy the Lanista server binary to the Lanista server host
1. Run the Lanista server binary as root with the `--update` flag.

```
local:~$ scp lanista-server user@lanista:
local:~$ ssh user@lanista
user@lanista:~$ chmod +x lanista-server
user@lanista:~$ sudo ./lanista-server --update
Saved the installed version and its database in /opt/lanista/previous-versions/20261222-180000.000
Extracting lanista to /opt/lanista...
Lanista files extracted successfully
Lanista updated to v1.2.0
```
