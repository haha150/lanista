<!-- nav -->
[Docs](../../README.md) › [Where to install](README.md) › Bare Metal (recommended)
<!-- /nav -->

# Bare Metal (recommended)

Lanista works best on a "bare metal" machine. This can be a rented cloud "bare metal" server or a local machine dedicated to Lanista.

Relatively inexpensive small form factor (SFF) computers excel as Lanista hosts (i.e. [Intel NUCs](https://www.intel.com/content/www/us/en/products/details/nuc.html), [Minisforums](https://store.minisforum.com/), [Beelink](https://www.bee-link.com/), [GMKTec](https://www.gmktec.com/), etc.)

Cloud providers also offer dedicated or "bare metal" servers (i.e. [Contabo](https://contabo.com/en/dedicated-servers/), [Hetzner](https://www.hetzner.com/dedicated-rootserver?country=us&ram_from=32), [Equinix](https://deploy.equinix.com/product/bare-metal/), [Vultr](https://www.vultr.com/products/bare-metal/), etc.)

When looking for a Lanista host, try to get as much RAM as possible, followed by as many fast cores as possible, and finally as much fast NVMe as you can.

## What to buy

RAM decides how many machines can run at the same time, so spend on it first.

| | Small: one or two labs | Medium: a team | Large: classes |
| --- | --- | --- | --- |
| RAM | 64 GB | 96-128 GB | 256 GB or more |
| CPU | 8 cores | 8-16 fast cores | 32 cores or more |
| Disk | 1 TB NVMe | 2 TB NVMe | 4 TB NVMe or more |

- Use NVMe disks. Labs start many machines at once, and that is slow on hard disks.
- A mini PC with 8 cores and 96 GB of RAM runs a full Active Directory lab well, and is quiet and small.
- Check that the CPU supports virtualization (Intel VT-x or AMD-V) and that it is on in the BIOS.
- Use a network cable. Lanista doesn't work over WiFi.

`lanista diagnostics` measures the CPU and disk of a finished server.

## Install

1. Install Debian 13 - make note of the root and user passwords set during install. Set up RAID0 as shown below if you have multiple drives for greater speed.

Watch it: [setting up RAID0 in the Debian installer (video)](../../static/img/hardware/Debian_12_RAID0.mp4)

2. Follow [Install Lanista](../quick-start/install-lanista.md)

<!-- nav -->
---

← [Where to install](README.md) · [All pages](../../README.md) · [Proxmox](proxmox.md) →
<!-- /nav -->
