<!-- nav -->
[Docs](../../README.md) › [How it works](README.md) › Glossary
<!-- /nav -->

# Glossary

The words that Lanista and these pages use.

| Word | Meaning |
| --- | --- |
| **Admin** | A user who may do everything: add users, share any range, change the server. See [Admin notes](../administration/admin.md). |
| **Ansible** | The program that sets up the machines during a deploy. |
| **API key** | What the client uses to sign in. It looks like `JD.xxxxx`: the user ID, a dot and a secret. |
| **Blueprint** | A saved range config, to share and use again. See [Blueprints](../using-lanista/blueprints.md). |
| **Builder** | The page of the web UI where you make a range config without writing YAML. |
| **Client** | The `lanista` command. See the [CLI reference](../using-lanista/cli.md). |
| **Cluster** | Several Proxmox servers that work together. See [Clusters](../infrastructure-operations/cluster.md). |
| **Collection** | A package with Ansible roles and modules. |
| **Default range** | The range that commands work on when you leave out `-r`. Every new user gets one. |
| **Deploy** | Make and set up the machines of a range. |
| **Golden range** | A copy of a finished range, from which others start in minutes. See [Golden ranges](../using-lanista/golden-ranges.md). |
| **Group** | Users who share access to ranges. See [Users, groups and ranges](users-groups-and-ranges.md). |
| **Invite link** | A link with which people make their own account. See [Invite links](../administration/invite-links.md). |
| **Limit (deploy)** | The names of the VMs that a deploy is for: `lanista range deploy --limit web01`. |
| **Manager** | A member of a group who may add and remove its users and ranges. |
| **Packer** | The program that builds templates. |
| **Plan** | A preview of a deploy: `lanista range plan`. |
| **Proxmox** | The system that runs the virtual machines. |
| **Quota** | How much RAM and CPU, and how many VMs and ranges a user may have. See [Quotas](../administration/quotas.md). |
| **Range** | A network of virtual machines with one config, one router and one ID, like `JD`. |
| **Range config** | The YAML file that describes a range. See [Range configuration](../configuration.md). |
| **Range ID** | The short name of a range. In configs, `{{ range_id }}` stands for it. |
| **Range link** | Traffic that is allowed between two ranges. See [Range links](../infrastructure-operations/range-links.md). |
| **Range number** | The second part of a range's addresses: range number 5 is `10.5.0.0/16`. |
| **Role** | A package of Ansible steps that installs something in a VM. See [Roles](../using-lanista/roles.md). |
| **Router** | The VM in every range that connects its networks and holds the firewall. |
| **Snapshot** | The saved state of a VM, to go back to. See [Snapshots](../using-lanista/snapshots.md). |
| **Source** | A git repository or folder with blueprints, templates and roles. See [Sources](../using-lanista/sources.md). |
| **Tag** | The name of a step of the deploy. See [Deploy tags](../using-lanista/tags.md). |
| **Tailnet** | A private network for the Tailscale app, run by Lanista. See [Tailnets](../infrastructure-operations/tailnets.md). |
| **Template** | The finished installation of an operating system that VMs are cloned from. See [Templates](../using-lanista/templates.md). |
| **Testing mode** | Takes snapshots and cuts the range off from the internet until you end it. See [Testing mode](../quick-start/testing-mode.md). |
| **User ID** | The short name of a user, usually initials like `JD`. |
| **VLAN** | A network inside a range. VMs in the same VLAN reach each other directly, others go through the router. |
| **WireGuard** | The VPN with which people reach their machines. |

<!-- nav -->
---

← [Users, groups and ranges](users-groups-and-ranges.md) · [All pages](../../README.md) · [Guides](../guides/README.md) →
<!-- /nav -->
