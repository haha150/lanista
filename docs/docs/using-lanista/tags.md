<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Deploy Tags
<!-- /nav -->

# Deploy Tags

Lanista supports deploy tags to control which parts of the deployment process are run.
This is useful after an initial deployment to skip steps that are not needed on subsequent deployments.

Tags belong to one deploy and are not saved in the range config. In the web UI, tick them under **Choose what to deploy** on the
**Range** or **Builder** page.

## Deploy Tags Meaning

| Tag | Meaning |
| --- | --- |
| access-control | Apply your firewall rules and [Tailscale](../infrastructure-operations/tailscale.md) on the router. Part of `network` |
| additional-tools | Install firefox, chrome, VSCode, burp suite, 7zip, process hacker, ilspy and other useful utilities on Windows VMs |
| allow-share-access | Allow anonymous access to SMB shares on all Windows VMs. Consider using the `anon_share_access` gpo to allow anonymous access to SMB shares on all Windows VMs instead of this tag. |
| assign-ip | Configure the static IP and hostname for all VMs |
| bootstrap-auth | Set up [SSH keys](ssh-key-authentication.md) on new VMs, if the range uses them |
| custom-choco | Install user defined chocolatey packages |
| custom-groups | Sets custom ansible groups for VMs, which are reflected in the inventory returned by `lanista range inventory` |
| dcs | Configure primary and alternate domain controllers |
| debug | Runs a one-off task. Only useful when developing Lanista (edit the debug task and use this tag) |
| dns-rewrites | Setup all DNS mappings for VMs and any user defined DNS rewrite rules on the DNS server of the router |
| domain-join | Join Windows VMs to the domain |
| generate-rdp | Creates the RDP zip file for all Windows VMs. Should not be called directly. Use `lanista range rdp` |
| links | Apply the [range links](../infrastructure-operations/range-links.md) on the router. Part of `network` |
| linux-packages | Install user-defined packages on Linux hosts |
| install-office | Install Microsoft Office on Windows VMs |
| install-visual-studio | Install Visual Studio on Windows VMs |
| network | Setup all VLANs and network rules on the router, including any firewall rules, inbound, and outbound WireGuard. Does **not** setup DNS rewrites (use `dns-rewrites` for that) |
| share | Deploy Lanista Share VM - exposes `readonlyshare` and `readwriteshare`. Consider using the `anon_share_access` gpo to allow anonymous access to SMB shares on all Windows VMs |
| sysprep | Run Sysprep on Windows VMs with a sysprep key set to `true` |
| tailscale | Set up or remove [Tailscale](../infrastructure-operations/tailscale.md) on the router. Part of `network` |
| user-defined-roles | Apply all user defined roles to VMs and the router |
| user-management | Used by Lanista itself when it makes or removes users. A deploy refuses it |
| vm-deploy | Deploy all VMs defined in the range config and make sure they are powered on |
| windows | Configure all Windows VMs (automatic logon, firewall, RDP, SMB, Network Sharing) |

## Listing Deploy Tags

```shell-session
lanista range gettags
access-control, additional-tools, allow-share-access, assign-ip, bootstrap-auth, custom-choco, custom-groups, dcs,
debug, dns-rewrites, domain-join, generate-rdp, install-office, install-visual-studio, links, linux-packages, network,
share, sysprep, tailscale, user-defined-roles, user-management, vm-deploy, windows
```

## Using Deploy Tags

You can specify one or more deploy tags when deploying a range.

```shell-session
lanista range deploy -t user-defined-roles
lanista range deploy -t network,vm-deploy
```

## Only Some VMs

`--limit` (`-l`) picks the VMs of a deploy, and `--exclude` (`-x`) leaves some out. Both combine with tags. You can leave out the range
ID in front of a name.

```shell-session
lanista range deploy --limit web01,db01
lanista range deploy --limit 'web*'
lanista range deploy --exclude web01,db01
```

- A VM that you leave out is not made, started or changed, even when it is off or broken. DNS keeps its name. `--limit '!web01'` does the same.
- With `--limit`, the router stays as it is too. Lanista still makes and starts other VMs of the config that are missing or have no address.
- The router cannot be left out. Neither can the primary domain controller when it is not running and other VMs need it for their domain.
- A role that waits for a role of a VM you left out runs without waiting.
- A name that does not exist stops the deploy before it starts. `--limit` also takes the groups that [`lanista range inventory`](cli/range.md#lanista-range-inventory) shows.

In the web UI, tick VMs on the **Range** page, then open **Choose what to deploy** to deploy only these or all others.

## Common Use Cases

### Adding a single VM to a range, then configuring it.

You must first deploy the VM before it can be used in a `--limit` argument.
The `network` tag is required in the event the VM is in a VLAN that was not previously configured.

```shell-session
lanista range deploy -t vm-deploy,network,dns-rewrites
lanista range deploy --limit <VM NAME>
```

### Setting up the Lanista Share

```shell-session
lanista range deploy -t share
```

### Allowing anonymous access to SMB shares

You must run this on a range after a deploy if you wish to use the Lanista Shares set up with `share` from Windows.

```shell-session
lanista range deploy -t allow-share-access
```

<!-- nav -->
---

← [Roles](roles.md) · [All pages](../../README.md) · [Blueprints](blueprints.md) →
<!-- /nav -->
