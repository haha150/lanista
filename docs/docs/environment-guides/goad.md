---
title: "Game of Active Directory (GOAD)"
---
import Tabs from '@theme/Tabs';
import TabItem from '@theme/TabItem';

# Game of Active Directory (GOAD)

:::success Props!

Huge shout out to [@M4yFly](https://twitter.com/M4yFly) for all the hard work to create GOAD!

:::

![GOAD Network Map](https://raw.githubusercontent.com/Orange-Cyberdefense/GOAD/main/docs/img/GOAD_schema.png)



GOAD has been deployed with Lanista on a real server: 7 VMs, about 46 GB of RAM and 2 hours. The Windows machines are full
versions that are not activated; use your own licenses. SQL Server is Microsoft's free Developer edition.

The Kali template has a desktop but few tools, so that it builds quickly. In the Kali VM, `sudo apt install kali-linux-default`
adds the usual ones (a 2 GB download).

### 1. Use the Lanista-native GOAD blueprint

```bash
# The templates GOAD needs. Windows is a full version that does not expire
#terminal-command-local
lanista templates build -n debian-13-x64-server-template,kali-x64-desktop-template,win2022-server-x64-standard-template
#terminal-command-local
lanista templates logs -f
# Wait for the templates to finish
#terminal-command-local
lanista source add community
Community collection (Bad Sector Labs)
GOAD and detection labs, and many Linux and Windows templates.
Synced 2h ago

  Blueprints 1/3 │ Templates 0/21 │ Ansible 0/13

  [ ] AD + Elastic Security Range                                  v0.1.0             ○ not installed
  [ ] Clean AD + Elastic Baseline                                  v0.1.0             ○ not installed
> [x] Game of Active Directory (GOAD)                              v1.1.35            ○ not installed
      Multi-forest AD attack lab based on GOAD.
# JD is your user ID
#terminal-command-local
lanista range create -r GOAD --name GOAD --from-blueprint JD-community/goad
#terminal-command-local
lanista range deploy -r GOAD
#terminal-command-local
lanista range logs -f -r GOAD
# Wait for the deploy to finish
```

### 2. Snapshot VMs

Take snapshots via the proxmox web UI or SSH run the following lanista command:

```bash
lanista -r GOAD snapshot create clean-setup -d "Clean GOAD setup after ansible run"
```

### 3. Hack!

Grab a fresh wireguard config with `lanista user wireguard` and connect.

With your WireGuard connected on a client machine (your laptop, etc.), access your Kali machine at `https://10.RANGENUMBER.10.99:8444` using the creds `kali:password`. Or you can access the lab directly from your client machine with WireGuard connected and attack the 10.RANGENUMBER.10.X subnet.

Follow [the GOAD guide](https://mayfly277.github.io/posts/GOADv2-pwning_part1/) or explore the network on your own.



---

:::info

## Below are the instructions for the official goad.sh script

## You do not need to follow this if you did the above steps.

:::

### 1. Build the Windows Server 2019 template

```bash
#terminal-command-local
lanista templates build -n debian-13-x64-server-template,win2019-server-x64-standard-template
[INFO]  Template building started - this will take a while. Building 1 template(s) at a time.
# Wait until the templates finish building, you can monitor them with `lanista templates logs -f` or `lanista templates status`
#terminal-command-local
lanista templates list
+----------------------------------------+-------+
|                TEMPLATE                | BUILT |
+----------------------------------------+-------+
| debian-13-x64-server-template          | TRUE  |
| debian-12-x64-server-template          | TRUE  |
| kali-x64-desktop-template              | TRUE  |
| win11-25h2-x64-pro-template            | TRUE  |
| win2022-server-x64-standard-template   | TRUE  |
| win2019-server-x64-standard-template   | TRUE  |
+----------------------------------------+-------+
```

### 2. On the Lanista host, clone and setup the GOAD project

:::tip

By default, GOAD will use Lanista to create a new users (`GOADxxxx`) for each new lab. If you want to use a specific name/user:
1. Create the user with Lanista
2. Set the API key for that user
3. Disable impersonation by setting `use_impersonation = no` in `~/.goad/goad.ini`

GOAD will deploy to whatever user you currently "are" (based on exported Lanista API key).

:::

```bash
git clone https://github.com/Orange-Cyberdefense/GOAD.git
cd GOAD
sudo apt install python3.11-venv || sudo apt install python3.13-venv
export LANISTA_API_KEY='myapikey'  # put your Lanista admin api key here
# GOAD calls its Lanista provider "ludus" and looks for a command with that name
mkdir -p ~/.goad/bin && ln -sf "$(command -v lanista)" ~/.goad/bin/ludus
export PATH="$HOME/.goad/bin:$PATH" LUDUS_VERSION=2
./goad.sh -p ludus
GOAD/ludus/local > check
GOAD/ludus/local > set_lab GOAD # GOAD/GOAD-Light/NHA/SCCM
GOAD/ludus/local > install
```

Now you wait. `[WARNING]` lines are ok, and some steps may take a long time, don't panic!

This will take a few hours. You'll know it is done when you see:

```
[*] Lab successfully provisioned in XX:YY:ZZ
```

:::tip It's always DNS...

If you encounter errors with `TASK [groups_domains : synchronizes all domains]` or similar, manually remove the `10.ID.10.254` entry from the DNS servers for the host. You can do this via the GUI (Network and Internet -> Change Adaptor Options -> Right-click -> Properties -> Internet Protocol Version 4 (TCP/IPv4) -> Properties) or via Powershell:

```powershell
# Run this on the failing host
$adapter = Get-WmiObject Win32_NetworkAdapterConfiguration | Where-Object { $_.IPAddress -ne $null }
$dnsServers = $adapter.DNSServerSearchOrder
$newDnsServers = $dnsServers | Where-Object { $_ -notmatch ".*\.254$" }
$adapter.SetDNSServerSearchOrder($newDnsServers)
```

:::

### Optional: Add a Kali VM

```
lanista --user GOADd126ca range config get > config.yml # Replace GOADd126ca with your GOAD UserID
vim config.yml # Edit the file to add a Kali VM (see below)
lanista --user GOADd126ca range config set -f config.yml
lanista --user GOADd126ca range deploy -t vm-deploy
# Wait for the deployment to finish
lanista --user GOADd126ca range logs -f
# Deploy the Kali VM
lanista --user GOADd126ca range deploy --limit localhost,GOADd126ca-kali
```

The added Kali VM should look like this at the end of the `lanista:` block:

```yaml
  - vm_name: "{{ range_id }}-kali"
    hostname: "{{ range_id }}-kali"
    template: kali-x64-desktop-template
    vlan: 10
    ip_last_octet: 99
    ram_gb: 4
    cpus: 4
    linux: true
    testing:
      snapshot: false
      block_internet: false
```


### 3. Snapshot VMs

Take snapshots via the proxmox web UI or SSH run the following lanista command:

```bash
lanista --user GOADGOADd126ca snapshot create clean-setup -d "Clean GOAD setup after ansible run"
```

### 4. Hack!

With your WireGuard connected on a client machine (your laptop, etc.), access your Kali machine (if you deployed one) at `https://10.RANGENUMBER.10.99:8444` using the creds `kali:password`. Or you can access the lab directly from your client machine with WireGuard connected and attack the 10.RANGENUMBER.10.X subnet.

Follow [the GOAD guide](https://mayfly277.github.io/posts/GOADv2-pwning_part1/) or explore the network on your own.