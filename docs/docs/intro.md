<!-- nav -->
[Docs](../README.md) › [Start](quick-start/README.md) › What is Lanista?
<!-- /nav -->

# What is Lanista?

Lanista is a system to build easy to use cyber environments, or "ranges" for testing and development.

Built on [Proxmox](https://www.proxmox.com/en/), Lanista enables advanced automation while still allowing easy manual modifications or setup of virtual machines and networks.

Lanista is implemented as a server that runs [Packer](https://www.packer.io/) and [Ansible](https://www.ansible.com/) to create templates and deploy complex cyber environments from a single configuration file. Lanista is accessed via the [Lanista CLI](using-lanista/cli.md) (client), the [web UI](using-lanista/web-ui.md) or the Proxmox web interface. Normal users should not need to access Lanista via SSH.

As a user, you can *always* make manual changes or set up manual environments via Proxmox instead of/in addition to Lanista managed VMs/networks.
Lanista is an automation overlay on top of Proxmox, not a 100% replacement for manual configuration - just most of the common setup tasks!

How the parts work together is in [How Lanista works](concepts/how-lanista-works.md).

## Getting Started

New here? Follow **[Start here](quick-start/start-here.md)**, from an empty server to your first machine.

Lanista is *only* compatible with virtualization capable Debian 12/13 or Proxmox 8/9 (on-prem or in the cloud). No other environments or hosting solutions will be supported.

### Requirements
- x86_64 (aka amd64 aka 64-bit "Intel") CPU with a [Passmark](https://www.cpubenchmark.net/cpu_list.php) score > 6,000
- A host capable of virtualization running Debian 12/13 or Proxmox 8/9 (e.g. "bare metal", Azure Dv3 and Ev3, AWS *.metal, [supported Google Cloud VMs](https://cloud.google.com/compute/docs/instances/nested-virtualization/managing-constraint) see [Deployment Options](deployment-options/README.md))
- at least 32GB RAM per range that will be deployed
- at least 200GB storage for initial templates and at least 50GB per range that will be deployed (large, fast NVMe drives recommended)
- no more than 150 ranges per Lanista instance
- Internet connected (not via WiFi)
- Root shell access
- If you want to access Lanista across the internet
    - 1 public IP address
    - the ability to allow in arbitrary ports (i.e. port forwarding or control of the cloud firewall)

Machines with lower specs than listed above may work, but are not tested/supported.

### User Quick Start

If you are a Lanista user and your Lanista server has already been installed, getting started is easy!

1. Get your API key and WireGuard config from your Lanista admin.
2. Download or compile the Lanista client
3. Import and connect the WireGuard VPN
4. Run `lanista apikey` and give it your API key
5. Use the **[Lanista CLI](using-lanista/cli.md)** to manage your range!

<!-- nav -->
---

← [Start](quick-start/README.md) · [All pages](../README.md) · [Start here](quick-start/start-here.md) →
<!-- /nav -->
