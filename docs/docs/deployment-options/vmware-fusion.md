<!-- nav -->
[Docs](../../README.md) › [Where to install](README.md) › VMware Fusion
<!-- /nav -->

# VMware Fusion

> [!WARNING]
> Using a type 2 hypervisor is not recommended. However, using the settings below allow for acceptable performance.

> [!CAUTION]
> Apple Silicon macs (M1, M2, M3, etc.) are not supported!

## VM Setup

Create a Debian 12/13 VM with the following settings (disk can be larger than 250GB as available):

| Where | Setting | Value |
| --- | --- | --- |
| Processors & Memory | Processors | 8 cores |
| Processors & Memory | Memory | 32768 MB |
| Processors & Memory | Enable hypervisor applications in this virtual machine | on |
| Processors & Memory | Enable IOMMU in this virtual machine | on |
| Advanced | Firmware type | UEFI |
| Advanced | Enable UEFI Secure Boot | off |
| Advanced | Disable Side Channel Mitigations | on |
| Hard Disk | Disk size | 250 GB |
| Hard Disk | Bus type | NVMe |
| Hard Disk | Pre-allocate disk space | off |
| Hard Disk | Split into multiple files | on |

## Install

Once Debian 12/13 is installed and running, follow [Install Lanista](../quick-start/install-lanista.md).

<!-- nav -->
---

← [Hyper-V](hyper-v.md) · [All pages](../../README.md) · [Troubleshooting](../troubleshooting/README.md) →
<!-- /nav -->
