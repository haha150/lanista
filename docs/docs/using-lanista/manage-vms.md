---
title: "🔌 Manage VMs"
description: "Shut down, restart, open the screen of, and delete VMs and ranges"
---

# Manage VMs

Every command works on your default range, or on another one with `-r <range ID>`. VMs can be given by name or Proxmox ID, and
`web01` is enough for `ALI-web01`. The same actions are on the Range and Ranges pages of the web UI.

```bash
lanista range status                      # the VMs of the range, and which are on

lanista power on -n all
lanista power shutdown -n web01,dc01      # clean, waits until they are off
lanista power restart -n web01

lanista power restart -n web01 --force    # for a VM that hangs: like the reset button
lanista power off -n web01                # like pulling the plug

lanista vm console web01                  # link to the VM's screen, when its network or login is broken
```

:::warning

`power off` and `restart --force` don't let the VM finish its work. That can damage data, most of all on a domain controller. Use
`shutdown` and `restart` when the VM still responds.

:::

A VM that doesn't shut down within 3 minutes keeps running, and the command says so.

## Delete

```bash
lanista vm destroy web01                  # one VM. The next deploy creates it again unless you remove it from the config
lanista range rm                          # all VMs. The range and its config stay
lanista range rm-range -r old-lab --force # the range, its config and its VMs
```

Each asks first; `--no-prompt` skips that in scripts.

## In Proxmox

Lanista leaves the rest to Proxmox, at `https://<server IP>:8006` with the login that `lanista user creds get` shows: backups, moving VMs between
servers, and changing disks. Change CPUs and memory in the [range config](../configuration.mdx), not in Proxmox, so that the next deploy keeps them.
