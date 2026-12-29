<!-- nav -->
[Docs](../../README.md) › [How it works](README.md) › How Lanista works
<!-- /nav -->

# How Lanista works

Lanista turns one text file into a network of virtual machines. This page explains the parts, so that the other pages and error messages
make sense. For the words themselves, see the [glossary](glossary.md).

## The big picture

```mermaid
flowchart LR
    you["You<br/>CLI, web UI or AI assistant"] -- "API key or password<br/>port 8080" --> api["Lanista server"]
    api -- "Packer: builds" --> tpl["Templates"]
    api -- "Ansible: deploys and configures" --> range
    tpl -- "are cloned" --> range
    subgraph range["Your range 10.N.0.0/16"]
        router["Router"] --- v10["VLAN 10<br/>10.N.10.0/24"]
        router --- v20["VLAN 20<br/>10.N.20.0/24"]
    end
    you -- "WireGuard or a tailnet" --> router
    router -- "if allowed" --> net["Internet"]
```

| Part | What it does |
| --- | --- |
| **Lanista server** | One program on your [Proxmox](https://www.proxmox.com/en/) server. It has the API, the [web UI](../using-lanista/web-ui.md) and the database, and starts all other work. |
| **Proxmox** | Runs the virtual machines. Lanista uses it for you, but you can always look or change things there yourself. |
| **Client** | The `lanista` command on your own computer. It does nothing by itself: it asks the server. |
| **Packer** | Installs an operating system from its ISO, once, and saves the result as a [template](../using-lanista/templates.md). |
| **Ansible** | Clones the templates, and sets up addresses, domains, programs and [roles](../using-lanista/roles.md) in the VMs. |
| **Router** | A small Debian VM in every range. It connects the range's networks, answers DNS and holds the firewall. |

## From a config to running machines

1. **Templates.** An admin or user builds a template, for example Windows 11. This takes from ten minutes to over an hour, but only once.
2. **Range config.** You describe the machines in a [YAML file](../configuration.md), or click them together in the
   [Builder](../using-lanista/web-ui.md#build-a-range). Saving it changes no machine.
3. **Plan.** `lanista range plan` shows what a deploy would do.
4. **Deploy.** `lanista range deploy` starts Ansible on the server. You can close your computer meanwhile. In this order, it
   - makes the router and the VMs that are missing, as clones of their templates,
   - gives them their names and addresses, and sets the firewall,
   - creates Windows domains and joins the members,
   - installs programs, and then your roles.
5. **Use it.** `lanista connect` shows how to reach each machine.

## What a deploy changes, and what it doesn't

You can run a deploy as often as you like. Steps that are done already are skipped or finish quickly.

| You changed in the config | What the next deploy does |
| --- | --- |
| Added a VM | Creates it |
| Roles, role variables, programs, firewall rules, DNS names | Applies them |
| **CPUs, RAM, VLAN or template** of a VM that exists | **Nothing.** Delete the VM with `lanista vm destroy`, then deploy again |
| **Removed a VM** from the config | **Nothing:** the VM stays. Delete it with `lanista vm destroy` |

`lanista range plan` tells you about both cases. To run only some steps, use [tags](../using-lanista/tags.md).

## Addresses

Every range has a number, and its network follows from it. In range number 5, a VM with `vlan: 10` and `ip_last_octet: 21` has the address
`10.5.10.21`. The router is `10.5.10.254` in that network, and `.254` in every other VLAN too.

| Network | Used for |
| --- | --- |
| `10.<range number>.<vlan>.0/24` | The VMs of a range |
| `198.51.100.0/24` | People on the WireGuard VPN. The server is `198.51.100.1` |
| `192.0.2.0/24` | Between the server, the routers, template builds and shared services |

More in [Networking](../infrastructure-operations/networking.md).

## Who can reach what

- **Two ranges can't reach each other**, unless somebody makes a [range link](../infrastructure-operations/range-links.md).
- **People reach only the ranges they have access to**: their own, and those [shared with them](users-groups-and-ranges.md).
- **VMs reach the internet** unless the config or [testing mode](../quick-start/testing-mode.md) blocks it.
- **VMs in different VLANs reach each other** unless the [firewall rules](../infrastructure-operations/networking.md#user-defined-firewall-rules) say otherwise.

There are three ways to your machines:

| Way | Good for |
| --- | --- |
| [WireGuard](../quick-start/using-cli-locally.md) | The normal way. One file per person, for all their ranges |
| [Tailnets](../infrastructure-operations/tailnets.md) | People who like the Tailscale app, or can't open ports |
| Browser: the [web UI](../using-lanista/web-ui.md#use-your-machines) or [Guacamole](../infrastructure-operations/guacamole.md) | Nothing to install |

## Where things are on the server

| Place | What is there |
| --- | --- |
| `/opt/lanista/config.yml` | Settings of the server |
| `/opt/lanista/ranges/<range ID>/` | Config, inventory and logs of a range |
| `/opt/lanista/install/` | State and secrets of the installation |
| `journalctl -u lanista -u lanista-admin` | The server's own log |

## Next

- [Start here](../quick-start/start-here.md): from an empty server to your first machine
- [Users, groups and ranges](users-groups-and-ranges.md): who may do what

<!-- nav -->
---

← [How it works](README.md) · [All pages](../../README.md) · [Users, groups and ranges](users-groups-and-ranges.md) →
<!-- /nav -->
