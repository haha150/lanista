<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Cluster Support
<!-- /nav -->

# Cluster Support

Lanista can use all servers (nodes) of a Proxmox cluster. You install it on **one** of them; the others only need Proxmox. A range can have VMs on several nodes: they still reach each other, their router and the internet.

| You do, in Proxmox | Lanista does |
|---|---|
| Make the cluster | Finds the nodes |
| Add a storage that all nodes share | Puts the templates and VMs on it |
| | Sets up the networks between the nodes |
| | Chooses a node for every new VM, or uses the one you ask for |

If the node with Lanista is off, VMs on the other nodes keep running, but Lanista, the VPN and the way to the internet do not work until it is back.

## Install Lanista on a cluster

1. **Make the cluster** in Proxmox: `Datacenter` → `Cluster`. The nodes must reach each other on UDP port 4789, which carries the networks of the ranges.
2. **Add a shared storage** in Proxmox: `Datacenter` → `Storage` → `Add`, for example NFS or Ceph. Allow it for all nodes, and for `Disk image` and `ISO image`.
3. **Install Lanista** on one node, as on [any Proxmox server](../deployment-options/proxmox.md). The installer sees the cluster, offers only shared storage for the VMs and sets up the networks.
4. **Check it**:

```shell-session
lanista cluster check
✅ Nodes: 3 nodes, all online
✅ Lanista: Uses the networks of the cluster
✅ Network zone: 'lanista' connects all nodes
✅ Range networks: Every range has its network
✅ Networks of the nodes: Up to date
✅ Storage: All nodes have 'shared'
✅ Permissions: The users of Lanista may use the storage and their networks
✅ Templates: All are on shared storage
```

Where something is missing, it says what to do. `lanista cluster status` shows how busy the nodes are and which VM runs where. Admins find both in the web UI on the Admin page.

## Add or remove a node

Join the node to the cluster in Proxmox (or remove it there), then run this. Running VMs are not interrupted:

```shell-session
lanista cluster setup
```

## Turn a single Lanista server into a cluster

1. In Proxmox, make a cluster on the server with Lanista, and join the other servers to it. Those must not have VMs yet.
2. Add a shared storage, and set it in `/opt/lanista/config.yml` as `proxmox_vm_storage_pool`. Set `proxmox_vm_storage_format` to `raw` for Ceph and `qcow2` for NFS. Then restart Lanista with `systemctl restart lanista lanista-admin`.
3. Run `lanista cluster setup`. It moves the server and all VMs to the networks of the cluster, and gives the users of Lanista the permissions for both. The VMs lose their connection for about a minute, and Lanista restarts.
4. Restart the VMs it names. Until then their network packets are too big for the new networks.
5. Move the disks of the templates to the shared storage: in Proxmox, the template → `Hardware` → select the disk → `Disk Action` → `Move Storage`. Without this, new VMs from them can only be on the first node. `lanista cluster check` names the templates. If VMs were made from the template before, it keeps the old disk as an unused disk: leave it there as long as those VMs exist.

VMs that you had before stay on the first node. To have them on other nodes too, delete and deploy them again.

The old network settings are kept in `/etc/network/interfaces.before-cluster`.

## When a node is off

- VMs on it are shown as `Node off`. A range that has VMs there cannot be deployed or tested until the node is back; Lanista says which VMs they are.
- Other ranges work as usual, and new VMs go to the other nodes. Networks made in the meantime are added to the node when it is back, with the next deployment or `lanista cluster setup`.
- Lanista does not move VMs to another node, and does not start them there.

## How the networks work

Lanista uses the software-defined networks of Proxmox (SDN). A VXLAN zone, `lanista`, connects the nodes. In it, every range has a network (`r1`, `r2`, …), and `lannat` leads to the internet over the node with Lanista. VXLAN needs 50 bytes of each packet, so the VMs use an MTU of 1450.

VXLAN does not encrypt: connect the nodes over a network that you trust. To use another network than that of the cluster for it, change the peer addresses of the zone in Proxmox (`Datacenter` → `SDN` → `Zones`) to those of the nodes in that network. Lanista then leaves them alone, and you add new nodes there yourself.

## Range configuration: node placement

When deploying ranges on a cluster, you can control which Proxmox node each VM uses. These keys are valid only when the Lanista server is in cluster mode; they are ignored on a single-node install.

### Node selection priority

For each VM, the chosen node is determined in this order:

1. **Existing VM**: If the VM already exists, it stays on the node it is on. **This is true even if you set a target_node after initial deployment that differs from the node the VM is running on; Lanista will not migrate VMs**
2. **VM `target_node`**: If the VM has `target_node` set in the range config, that node is used.
3. **Range default**: If the `defaults.target_node` key is set in the range config, that node is used.
4. **Auto-select**: Lanista picks a node using a weighted score (80% available RAM, 20% free CPU). Only nodes that are online and have the storage are considered.
5. **Server `proxmox_node`**: If auto-select fails, the server’s configured `proxmox_node` is used.

Example range config with node placement:

```yaml
defaults:
  # Default node for the whole range (optional)
  target_node: pve1

lanista:
  - vm_name: "{{ range_id }}-dc01"
    hostname: "{{ range_id }}-DC01"
    template: win2019-server-x64-standard-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 8
    cpus: 4
    # This VM is pinned to pve2
    target_node: pve2
    windows:
      sysprep: false
    domain:
      fqdn: lanista.network
      role: primary-dc

  - vm_name: "{{ range_id }}-workstation-1"
    hostname: "{{ range_id }}-WIN11-1"
    template: win11-25h2-x64-pro-template
    vlan: 10
    ip_last_octet: 21
    ram_gb: 8
    cpus: 4
    # No target_node: uses range default (pve1)
    windows:
      sysprep: false
    domain:
      fqdn: lanista.network
      role: member
```

You can also set `target_node` for the `router` key. The Builder in the web UI has it as **Node**, and the command line as `--node`:

```shell-session
lanista range config edit-vm web01 --node pve2
lanista range config router --node pve2
```

These keys are validated when the range config is saved or deployed: if a `target_node` value is not a node in the cluster, validation fails with an error.

## Server configuration (cluster)

These options go in the Lanista server config file (e.g. `/opt/lanista/config.yml`), not in the range config.

| Option | Type | Default | Description |
|--------|------|---------|-------------|
| `cluster_mode` | boolean | *auto* | Force cluster mode on or off. If unset, Lanista detects cluster mode from the Proxmox API (multiple nodes = cluster). |
| `sdn_zone` | string | `lanista` | Name of the Proxmox SDN zone used for Lanista networking. `lanista cluster setup` makes it. |
| `vxlan_tag_base` | integer | `0` | Base VXLAN tag (VNI). Each range gets a VNet with tag `vxlan_tag_base + range_number`. Use a non-zero base if you need to avoid overlapping with existing VXLAN VNets. |

Example server config snippet:

```yaml
# Optional: force cluster mode (otherwise auto-detected from Proxmox)
# cluster_mode: true

# SDN zone name
sdn_zone: lanista

# Base VXLAN tag; range 1 gets tag 1, range 2 gets tag 2, etc.
vxlan_tag_base: 0
```

<!-- nav -->
---

← [Nexus Cache](nexus-cache.md) · [All pages](../../README.md) · [Storage](storage.md) →
<!-- /nav -->
