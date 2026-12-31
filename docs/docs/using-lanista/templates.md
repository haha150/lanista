<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Templates
<!-- /nav -->

# Templates

Templates are the basis of every VM deployed by Lanista.
Unlike other solutions, Lanista templates are built from scratch (ISO), and by design don't contain any customization.
This allows users to modify base templates into arbitrary VMs during a deploy without having to maintain a library of stale, customized VMs.
This focus on infrastructure as code allows Lanista users to create fresh, up to date VMs every deployment.

Lanista supports highly customized templates if that is your preferred option, but all the builtin and included templates deploy the bare minimum to allow Ansible to work (python3/powershell and SSH/WinRM) and a user to connect (RDP, SSH, KasmVNC).

## Builtin Templates

Lanista comes with 12 builtin templates:

- debian13
- debian12
- kali
- win10-22h2-x64-pro
- win10-22h2-x64-enterprise-full
- win11-25h2-x64-pro
- win11-25h2-x64-enterprise-full
- win2019-server-x64-standard
- win2022-server-x64-standard
- win2022-server-x64-datacenter
- win2025-server-x64-standard
- win2025-server-x64-datacenter

The Windows templates are full versions that do not expire. They download Windows from Microsoft; activating it is up to you. A template takes disk space only after it is built, so build the ones you need: `lanista templates build -n <name>`.

They take a license you buy, which evaluation versions don't. Install the key on each VM, in PowerShell as administrator:

```powershell
slmgr /ipk XXXXX-XXXXX-XXXXX-XXXXX-XXXXX   # your key
slmgr /ato                                 # activate; needs internet
```

The key must be for the same edition. Windows 10 and 11 Enterprise need a volume license or a subscription from Microsoft; for a normal Pro key, use the Pro templates.

Blueprints and configs from other sources often name an evaluation version of Windows. Lanista uses the full version instead, in every config:

| Named in the config | Used |
|---|---|
| Windows 10 Enterprise (`win10-22h2-x64-enterprise-template`, `win10-21h1-...`) | `win10-22h2-x64-enterprise-full-template` |
| Windows 11 Enterprise (`win11-22h2-x64-enterprise-template`, `23h2`, `24h2`, `25h2`) | `win11-25h2-x64-enterprise-full-template` |
| Windows Server 2016 and 2019 (`win2016-server-x64-template`, `win2019-server-x64-template`) | `win2019-server-x64-standard-template` |
| Windows Server 2022 (`win2022-server-x64-template`) | `win2022-server-x64-standard-template` |
| Windows Server 2025 (`win2025-server-x64-template`, `...-tpm-template`) | `win2025-server-x64-standard-template` |

Lanista has no evaluation versions, because those stop after 90 or 180 days. Sources don't list templates that install one, and uploading or building one is refused. Windows Server 2016 becomes 2019, because Microsoft's download of 2016 cannot be converted to the full version. Windows Server 2012 R2 and the Commando VM and FLARE-VM templates of the community collection are not available. For the last two, use their roles on a Windows VM.

More templates are in the [community collection](https://github.com/badsectorlabs/ludus-source-bsl/tree/main/templates) (add it with `lanista source add community`): additional Debian, Ubuntu and Rocky versions, and REMnux. `remnux` builds on a base image and needs its role `badsectorlabs.ludus_remnux` installed first.

## Adding Templates to Lanista

Beyond the builtins, templates come from [sources](sources.md). Once you have added a source, you can install and build its templates. Install a template's definition, then build the image:

```
local:~$ lanista source add community --templates ubuntu-24.04-x64-server-template
[INFO]  Source 'JD-community' installed successfully.
local:~$ lanista templates list
+-----------------------------------------+-------+
| TEMPLATE                                | BUILT |
+-----------------------------------------+-------+
| debian-13-x64-server-template           | TRUE  |
| debian-12-x64-server-template           | TRUE  |
| kali-x64-desktop-template               | TRUE  |
| win11-25h2-x64-pro-template             | TRUE  |
| win11-25h2-x64-enterprise-full-template | TRUE  |
| win2022-server-x64-standard-template    | TRUE  |
| win2022-server-x64-datacenter-template  | TRUE  |
| win2025-server-x64-standard-template    | TRUE  |
| win2025-server-x64-datacenter-template  | TRUE  |
| ubuntu-24.04-x64-server-template        | FALSE |
+-----------------------------------------+-------+
local:~$ lanista templates build -n ubuntu-24.04-x64-server-template
[INFO]  Template building started
local:~$ lanista templates logs -f
2024/01/17 18:19:11 [INFO] Packer version: 1.9.4 [go1.20.7 linux amd64]
...
```

Lanista sets up VMs with Ansible 2.22, which needs Python 3.9 or newer on Linux and PowerShell 5.1 on Windows.
For Python 3.8, choose [Ansible 2.18](roles.md#ansible-versions) for the range. A server with Debian 12 always uses 2.18.
If you make a template of an older Linux yourself, add a newer Python to it, as the community templates for Debian 10 and
Rocky 8 do, or deploy it as an [`unmanaged`](../configuration.md) VM.

To add a template you maintain yourself, point `lanista templates add -d <directory>` at a local template directory.

## Creating Your Own Templates for Lanista

Templates in Lanista must contain certain variables to function correctly.
To create a new template, copy an [existing working template](https://github.com/badsectorlabs/ludus-source-bsl/tree/main/templates) and modify it as necessary.
Templates for different Linux flavors and Windows are provided.
While macOS VMs are supported by Lanista, their automated templating is not (see [Non-Automated OS Template Builds](#non-automated-os-template-builds)).

Examples of community-contributed templates:

- [Croko-fr ludus-templates](https://github.com/Croko-fr/ludus-templates)

Every Lanista template is a packer file (`.pkr.hcl` and `.pkr.json` supported, but `.pkr.hcl` preferred), and any supporting files (resources, scripts, etc.).
The template file MUST include the `.pkr.` portion of the file name to be recognized as valid by Lanista.

Lanista template packer files *must* include the following variables, which are set dynamically by Lanista during build time:

```
# This block has to be in each file or packer won't be able to use the variables
variable "proxmox_url" {
  type = string
}
variable "proxmox_host" {
  type = string
}
variable "proxmox_username" {
  type = string
}
variable "proxmox_password" {
  type      = string
  sensitive = true
}
variable "proxmox_storage_pool" {
  type = string
}
variable "proxmox_storage_format" {
  type = string
}
variable "proxmox_skip_tls_verify" {
  type = bool
}
variable "proxmox_pool" {
  type = string
}
variable "iso_storage_pool" {
  type = string
}
variable "ansible_home" {
  type = string
}
variable "lanista_nat_interface" {
  type = string
}
####
```

These variables are to be used in the packer configuration to ensure that the template is built correctly depending on how the Lanista server is configured (i.e. with a custom ZFS storage pool).

The template name displayed by Lanista is extracted from the `vm_name` in the `source`. Lanista will resolve the `vm_name` if there is a variable reference.

It is the Lanista convention to use `localuser:password` as the user account for templates unless there is a reason not to (i.e. kali).

### Performance Options

#### Disk

For best performance of VMs in Proxmox, it is recommended to set the following options:

```
  scsi_controller = "virtio-scsi-single" # Allows the use of io_thread for the disk
  disks {
    disk_size         = "${var.vm_disk_size}"
    format            = "${var.proxmox_storage_format}"
    storage_pool      = "${var.proxmox_storage_pool}"
    type              = "virtio"
    discard           = true # allows Proxmox to reclaim space when files are deleted
    io_thread         = true 
  }

```

> IOThreads deliver performance gains exceeding 15% at low queue depth. The performance benefits of an IOThread (for a single storage device) appear to diminish with increasing queue depth. However, in most cases, the benefits outweigh any potential consequences.

[Source](https://kb.blockbridge.com/technote/proxmox-aio-vs-iouring/)

#### Network

For network hardware, `virtio` is recommended if the guest supports it (see any Windows template provided with Lanista for how to automatically install the virtio drivers during install):

```
  network_adapters {
    bridge = "${var.lanista_nat_interface}"
    model  = "virtio"
  }
```

While the `e1000` adaptor is an emulated Intel network card, the `virtio` adaptor is [paravirtualized](https://en.wikipedia.org/wiki/Paravirtualization) and much faster.

#### CPU

Setting `cpu_type = "host"` in your template will essentially "pass through" the CPU without any compatibility to migrate between hosts with different CPUs.

> If you don’t care about live migration or have a homogeneous cluster where all nodes have the same CPU and same microcode version, set the CPU type to host, as in theory this will give your guests maximum performance.

[Source](https://pve.proxmox.com/wiki/Qemu/KVM_Virtual_Machines#qm_virtual_machines_settings)

### Non-Automated OS Template Builds

> [!NOTE]
> Templates must be in the `SHARED` pool to be accessible to all Lanista users

#### Requirements

Lanista uses remote management (WinRM and Powershell for windows, SSH and python3 for Linux/macOS) to do all the configuration of machines deployed from templates. Thus templates need to have a form of remote management (WinRM/SSH, with proper credentials) enabled and anything ansible needs (powershell for windows, python3 for linux/macOS) installed. Additionally, based on how lanista works, it expects templates to boot with DHCP enabled to get an IP to perform their initial configuration (i.e. getting a static IP set). If you have all those components set up in a VM you built by hand, and you power it off and convert it to a template, Lanista should be able to use that template in ranges without issue.

Windows:

- Qemu Guest Agent installed
- WinRM must be enabled and available over HTTPS
- Powershell must be installed
- DCHP must be enabled
- `localuser:password` must be a local admin account

Linux/macOS:

- Qemu Guest Agent installed
- SSH must be enabled
- python3 must be installed
- sudo must be installed
- DHCP must be enabled
- `localuser:password` must be an account that has sudo permissions for all commands (`debian:debian` on debian for legacy reasons, see [group_vars](https://github.com/haha150/lanista/tree/main/lanista-server/ansible/range-management/group_vars) for all expected credentials)

#### Converting to Template

To convert a VM to a template, power it off and in the Proxmox web UI, right click the VM, then click `Convert to template`.

!['Converting a VM to a Template'](../../static/img/templates/convert-to-template.png)

#### Uploading ISOs

Admins can manage the ISO files on the server from the command line:

```bash
lanista templates iso list
lanista templates iso upload ./windows7.iso                    # from this computer; --resume continues a broken upload
lanista templates iso download https://example.com/linux.iso --checksum <sha256>   # the server downloads it
lanista templates iso rm windows7.iso
```

Or in Proxmox: click the datastore, then `ISO Images`, then `Upload`.

#### Windows 7

If you wish to use VirtIO devices during install, follow [this guide](https://pve.proxmox.com/wiki/Windows_7_guest_best_practices).

1. [Upload](#uploading-isos) your own Windows 7 ISO, for example from your Visual Studio subscription
2. Create a VM with your desired hardware options
3. Boot the VM and install Windows 7
4. Install an [old version of the virtio drivers](https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/archive-virtio/virtio-win-0.1.173-4/virtio-win-0.1.173.iso) manually
5. Install Service Pack 1 from [here](http://download.windowsupdate.com/msdownload/update/software/svpk/2011/02/windows6.1-kb976932-x64_74865ef2562006e51d7f9333b4a8d45b7a749dab.exe)
6. Install .NET 4.5 from [here](https://www.microsoft.com/en-us/download/details.aspx?id=30653)
7. Install Windows Management Framework 5.1 from [here](https://www.microsoft.com/en-us/download/details.aspx?id=54616) and reboot
8. Copy the `setup-for-ansible.ps1` script to the host and run `powershell -exec bypass .\setup-for-ansible.ps1`
9. Convert to template

#### Windows 2008 R2 x64

1. [Upload](#uploading-isos) your own Windows Server 2008 R2 x64 ISO, for example from your Visual Studio subscription
2. Create a VM with your desired hardware options
3. Boot the VM and install Windows 2008 R2
4. Install an [old version of the virtio drivers](https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/archive-virtio/virtio-win-0.1.173-4/virtio-win-0.1.173.iso) manually
5. Install Firefox because IE8 (yes 8) can't load Microsoft sites
6. Install SP1 from [here](https://catalog.s.download.windowsupdate.com/msdownload/update/software/svpk/2011/02/windows6.1-kb976932-x64_74865ef2562006e51d7f9333b4a8d45b7a749dab.exe)
7. Install KB2677070-x64.msu from [here](https://www.catalog.update.microsoft.com/Search.aspx?q=KB2677070)
8. Download and install the MicrosoftRootCertificateAuthority2011.cer into Trusted Root Certification Authorities ([guide](https://stackoverflow.com/questions/47176239/a-certificate-chain-could-not-be-built-to-a-trusted-root-authority/60812129#60812129)) from [here](http://go.microsoft.com/fwlink/?linkid=747875&clcid=0x409)
9. Set the date to 2013-10-10
10. Download and install the .Net 4.5.2 offline installer from [here](https://www.microsoft.com/en-us/download/details.aspx?id=42642)
11. Reset the date to current date
12. Install Windows Management Framework 5.1 from [here](https://www.microsoft.com/en-us/download/details.aspx?id=54616) and reboot
13. Copy the `setup-for-ansible.ps1` script to the host and run `powershell -exec bypass .\setup-for-ansible.ps1`
14. Convert to template

#### macOS

1. Follow [this](https://www.nicksherlock.com/2022/10/installing-macos-13-ventura-on-proxmox/)
2. Run `python3` in a terminal in the VM to install python3
3. Optionally, install Xcode or other tools
4. Convert to template

> [!WARNING]
> The VM name MUST include the string `macos` to be properly identified as macOS by the dynamic inventory script since macOS doesn't have QEMU agent support.

<!-- nav -->
---

← [Share a range](sharing.md) · [All pages](../../README.md) · [Roles](roles.md) →
<!-- /nav -->
