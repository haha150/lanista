<!-- nav -->
[Docs](../../README.md) › [Where to install](README.md) › Proxmox
<!-- /nav -->

# Proxmox

> [!WARNING]
> Using an existing Proxmox installation may cause issues with existing customizations as it is impossible for Lanista to account for every Proxmox setup. If starting from scratch the [bare metal Debian 12/13 install](bare-metal.md) is recommended.

Existing Proxmox 8/9 servers can install Lanista without a reboot.

To use several Proxmox servers, see [Cluster Support](../infrastructure-operations/cluster.md).

Lanista will make the following changes - **do NOT do any actions below yourself before running the install script**:

- Extract files to `/opt/lanista`
- Install the following packages to the Proxmox host: ansible, packer, dnsmasq, sshpass, curl, jq, iptables-persistent, gpg-agent, dbus, dbus-user-session, and vim
- Install the following python packages to the host: proxmoxer, requests, netaddr, pywinrm, dnspython, and jmespath
- Replace `/etc/dnsmasq.conf` (the old file is kept next to it, with the date in its name)
- Create the proxmox groups `lanista_users` and `lanista_admins`
- Create the proxmox pools `SHARED` and `ADMIN`
- Create a wireguard server wg0 with IP range `198.51.100.0/24`
- Create an interface `vmbr1000` with IP range 192.0.2.0/24 that NATs traffic (in a cluster: the SDN zone `lanista` with the network `lannat`)
- Create user ranges with IPs in the 10.0.0.0/16 network starting at 10.2.0.0/8 and incrementing the second octet for each user
- Create user interfaces starting at `vmbr1002` incrementing for each user
- Create the pam user `lanista` and pam users for all Lanista users added
- Create the `lanista-admin` and `lanista` systemd services that listen on 127.0.0.1:8081 and 0.0.0.0:8080 (configurable via `admin_port` and `port` in `config.yml`)

## Install

1. Run the install script. Be careful to choose your datastores correctly!

```shell
# All-in-one command
curl -s https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash

# If you want to check out the install script
curl https://raw.githubusercontent.com/haha150/lanista/main/install.sh > install.sh
cat install.sh
chmod +x install.sh
./install.sh
```

2. Follow the Quick start guide as normal starting at [Create a User](../quick-start/create-a-user.md).

If you made a mistake, you can update the values in `/opt/lanista/config.yml` to reflect the install.
After updating the config, restart the lanista processes with `systemctl restart lanista-admin` and `systemctl restart lanista`.

If you changed the datastores you are using with Lanista, you will need to give permissions to the `lanista_users` and `lanista_admins` group. As root on your Promox host, run the following:

```shell
pveum acl modify /storage/<your new storage> -group lanista_users -roles DatastoreUser
pveum acl modify /storage/<your new storage> -group lanista_admins -roles PVEDatastoreAdmin
```

If you encounter networking issues like VMs not getting IP addresses or having internet access, see [this guide](../troubleshooting/network.md).

<!-- nav -->
---

← [Bare Metal (recommended)](bare-metal.md) · [All pages](../../README.md) · [Google Cloud Platform (GCP)](google-cloud.md) →
<!-- /nav -->
