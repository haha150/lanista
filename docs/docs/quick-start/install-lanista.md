---
sidebar_position: 1
---

# Install Lanista

:::warning

Lanista will be installed directly on the host. Docker should not be installed on the host as it interferes with networking.

:::

:::danger

Lanista is not supported on hosts that are connected to the network via WiFi. Please connect via ethernet.

:::

Lanista can **only** be installed on a host that meets the following requirements:

- x86_64 (aka amd64 aka 64-bit "Intel") CPU with a [Passmark](https://www.cpubenchmark.net/cpu_list.php) score > 6,000
- Debian 12/13 or Proxmox 8/9 (If Proxmox, see [this page](../deployment-options/proxmox.md) for details)
- Supports virtualization - vmx or svm in /proc/cpuinfo (nested virtualization is supported, but has a performance penalty)
- Has at least 32 GB of RAM
- Has at least 200 GB of disk space (fast NVMe recommended)
- Root access
- Internet access (not via WiFi), directly or through a [web proxy](../infrastructure-operations/web-proxy.md). Note: Bonded nics or other advanced networking is not supported. If you use these, you will need to console in and fix the network after install (edit `/etc/network/interfaces`), as Lanista assumes you have a single, standard interface.

Machines with lower specs than listed above may work, but are not tested/supported.

For Debian 13, use the [Debian 13 netinst ISO](https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/) (scroll down to `debian-13.x.x-amd64-netinst.iso`). 
At the screen below during install, uncheck `Debian desktop environment` and check `SSH server`.
If you already have a Debian with a desktop, it works too. Lanista takes over the wired network connection from the desktop
and gives the machine a fixed address: the one it has now.

![A screenshot of the Debian 12 install page with SSH Server and standard system utilities checked](/img/intro/debian-12-install.png)

To install lanista, use the installer script on a Debian machine as shown below. It will extract files into /opt/lanista and walk through the configuration
values during install.

:::tip[Don't trust the binaries?]

    Lanista binaries are built in CI, but you can always [build them from source](../developers/building-from-source.md) yourself.

:::

```shell
# terminal-command-local
ssh user@debian

# terminal-command-user-at-debian
su -
# Enter root password to elevate to root, then install the prerequisites
# terminal-command-root-at-debian
apt update && apt install curl sudo ca-certificates

# All-in-one command
# terminal-command-root-at-debian
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash

# If you want to check out the install script
# terminal-command-root-at-debian
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
# terminal-command-root-at-debian
cat install.sh
# terminal-command-root-at-debian
chmod +x install.sh
# terminal-command-root-at-debian
./install.sh
```

The `install.sh` script will install the `lanista` client, and optionally shell completions, and then prompt to install the server.
It selects the latest stable tag, ignoring tags containing `-beta` or `-rc`.
Follow the interactive installer. If you are unsure of any option, just accept the suggested value. Two answers are not preselected, to
prevent accidents: choose `I Understand` on the first screen and `Install` on the last one with the arrow keys. If you quit by
accident, run the script again. The installer will start and reboot the machine.

:::note

The installer switches off sleep and hibernation. A Debian with a desktop would otherwise go to sleep after 15 minutes
without keyboard or mouse, even while VMs run.

:::

If people reach the server at another address than its own, for example behind NAT, enter that address as the public IP.

After the reboot, the install will continue automatically. To monitor its progress, ssh into
the machine, elevate to root, and run `lanista-install-status`.

## After the install

`lanista-install-status` shows the first admin's user ID, password and API key. With those you can sign in to the web UI at
`https://<server IP>:8080/ui`, or [connect your own computer](./start-here.md#3-connect-your-own-computer). Next, [build templates](./build-templates.md).

## Customizing the install

In advanced setups `/opt/lanista/config.yml` can be modified after install to accommodate different storage pools,
ZFS, etc.

To have the Lanista server processes pick up any changes to the config file, you must restart the Lanista services with:

```shell-session
#terminal-command-lanista-root
systemctl restart lanista
#terminal-command-lanista-root
systemctl restart lanista-admin
```

```yaml title="/opt/lanista/config.yml"
---
proxmox_node: lanista               # The proxmox node/hostname for this machine
proxmox_invalid_cert: true        # Disables certificate checking when using the Proxmox API (default true because of the self signed certificates)
proxmox_interface: ens18          # The interface this machine uses to communicate to the internet
proxmox_local_ip: 203.0.113.136   # The IP address for this interface (will be set statically)
proxmox_public_ip: 203.0.113.136  # The public IP address to reach this machine (for use in cloud/NAT environments)
proxmox_gateway: 203.0.113.254    # The gateway this machine uses to reach the internet
proxmox_netmask: 255.255.255.0    # The netmask for the proxmox_interface
proxmox_vm_storage_pool: local    # The name of the VM storage pool - can be changed after install for custom pools
proxmox_vm_storage_format: qcow2  # The VM storage format - can be changed after install (i.e. raw)
proxmox_iso_storage_pool: local   # The storage pool used to store ISOs as they are downloaded for templates - can be changed after install
# boot_disk: /dev/sda             # Optional: override the auto-detected boot disk used for grub-pc recovery (e.g. /dev/nvme0n1 on EC2/NVMe hosts)
lanista_nat_interface: lanista        # The name of the interface Lanista will create on the proxmox host that Lanista will use as the "WAN" for range routers
prevent_user_ansible_add: false   # Set this to true to prevent non-admin users from adding Ansible roles or collections to the server
sso_require_existing_user: true  # Require SSO email to match an existing Lanista account; false allows automatic account creation
create_default_range: true       # Create a default range for each new user, including SSO users
expose_admin_port: false          # Set this to true to expose the admin API globally
check_router_addresses: false     # Set this to true to make the host check which addresses the routers of ranges use (see the security docs)
router_dns_servers: []            # The DNS servers that the routers of ranges ask, example: [192.0.2.53]. Empty: Cloudflare over HTTPS (see the DNS docs)
# http_proxy: http://proxy.example.com:3128  # Only for networks without direct internet access (see the web proxy docs)
# backup_directory: /mnt/backup  # Daily backups. Turn them on with `lanista-server --backup-daily FOLDER` (see the backup docs)
# backup_keep: 7  # How many daily backups stay
# disk_warning_percent: 90        # How full a disk may be before admins get an alert; 0 turns that off (see the alerts docs)
# no_proxy: [git.example.com]     # What Lanista reaches without the proxy
port: 8080                        # The TCP port the web UI and user-facing API listen on
admin_port: 8081                  # The TCP port the admin API listens on (localhost only by default, all interfaces if expose_admin_port is true)
git_port: 8082                    # The TCP port of the optional Git server. It is only open while there is one
reserved_range_numbers:           # An array of range numbers that should not be used by users (see networking docs for more info), example: [1,2,3,4]
data_directory: /opt/lanista/db     # The directory to store the lanista database and some lanista data. If you change it after the install, also change it in ReadWritePaths of /etc/systemd/system/lanista.service
database_encryption_key: abc12... # The key used to encrypt data in the database. DO NOT CHANGE AFTER INSTALL
wireguard_port: 51820             # The port WireGuard listens on
cluster_mode: false               # Override cluster detection and for cluster mode on (true) or off (false)
sdn_zone: lanista                   # The SDN Zone name Lanista will use for the `lannat` VNet and range VNets in cluster mode
vxlan_tag_base: 0                 # The number that will be added to the VXLAN tag used for each range's VNet (vxlan_tag_base + range_number = Range VNet VXLAN tag)
max_log_history: 100              # The number of log entries to keep per range and user (user logs for template builds)
```