<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Security
<!-- /nav -->

# Security

The nature of Lanista, allowing users to add Ansible and Packer templates, presents security risks.
While efforts have been made to secure Lanista against malicious users, only trusted users should be granted access to Lanista.

## External Access

By default, Lanista listens on port 8080 (configurable via `port` in `config.yml`) on all interfaces. This allows users to deploy Lanista in a private network (like on a small form factor computer or laptop) and be able to access it immediately. However, if Lanista is deployed on a system with a public IP, access to this port should be restricted. Ideally, a firewall should be used to disable all access except over WireGuard.

The following iptables command can be run on the Lanista host to restrict traffic to the Lanista server to only hosts that are connected via WireGuard. Replace `8080` with your configured `port` if changed.

```bash
sudo iptables -I INPUT -p tcp --dport 8080 ! -i wg0 -j DROP

# Persist the rule across reboots
sudo apt install iptables-persistent
sudo /sbin/iptables-save > /etc/iptables/rules.v4
```

You may also wish to limit access to the Proxmox web interface (tcp/8006) in the same way.

## Always Blocked Networks

If you wish to always prevent range networks from reaching a specific network, such as the LAN the Lanista host is deployed on, you can define a list of CIDRs that the range router will prevent access to in the `always_blocked_networks` key in your range config.

```
network: 
  always_blocked_networks:   # Define any networks that ranges should never be able to reach (i.e. the LAN where the Lanista host is located)
    - 192.168.1.0/24         # entries must be in CIDR format
```

## SSH Access

Users that have SSH access to the Lanista host can interact with any deployed VM if they tunnel traffic through the Lanista host, or initiate connections with utilities on the Lanista host.
For this reason, only trusted users should have SSH access to the Lanista host. The easiest way to prevent user access via SSH is to use [key-only authentication](https://www.server-world.info/en/note?os=Debian_12&p=ssh&f=4).

You may set the following iptables rules to limit access to the range routers from the lanista host to only system processes and the `lanista` user.

```
# For each user
iptables -A OUTPUT -d 10.{{ USER RANGE SECOND OCTET }}.0.0/16 ! -o {{ LANISTA EXTERNAL INTERFACE }} -m owner --uid-owner {{ UID }} -m comment --comment "Allow {{ USERNAME }} to reach their range" -j ACCEPT

# After all user rules have been added
iptables -A OUTPUT -d 10.0.0.0/8 ! -o {{ LANISTA EXTERNAL INTERFACE }} -m owner --uid-owner 0-999 -m comment --comment "Lanista: allow system processes to 10/8" -j ACCEPT
iptables -A OUTPUT -d 10.0.0.0/8 ! -o {{ LANISTA EXTERNAL INTERFACE }} -m owner --uid-owner {{ LANISTA USER UID }} -m comment --comment "Lanista: default allow lanista access to all user ranges" -j ACCEPT
iptables -A OUTPUT -d 10.0.0.0/8 ! -o {{ LANISTA EXTERNAL INTERFACE }} -m comment --comment "Lanista: default deny access to user ranges" -j DROP

iptables-save /etc/iptables/rules.v4
```

## Malicious Users

Giving users the ability to add arbitrary Ansible roles is effectively allowing for remote code execution, as a role could simply be a reverse shell executed on host `localhost` (the Lanista host).
The flexibility offered by arbitrary Ansible roles is worth the security trade off for nearly all use cases.

To prevent non-admin users from adding Ansible roles or collections, set the following option in the Lanista config file.

```yaml title="/opt/lanista/config.yml"
prevent_user_ansible_add: true
```

With this option, users who are not admins also cannot install roles and collections from sources and blueprints, and their range configs cannot contain Jinja templates other than `{{ range_id }}`, because Ansible would run those on the Lanista host. Blueprints with other templates can then only be applied by admins. Packer templates that users add still run on the Lanista host.

The Lanista server process (port 8080), is heavily sandboxed (i.e. all files outside of /opt/lanista are read only), however there are likely still methods of privilege escalation.

User's router VMs are configured to allow traffic from the Lanista host, and the user's WireGuard IP. A user could write an Ansible module to execute as `localhost` and interact with other user's router VMs.

## Addresses of Routers

The routers of all ranges are in one network, `192.0.2.0/24`, and the owner of a range is root on its router. By default nothing on the Lanista host
stops a router from using the address of another machine in that network, such as another router or Guacamole.

If you give ranges to people you do not fully trust, turn on the check. It counts after a few seconds, without a restart.

```yaml title="/opt/lanista/config.yml"
check_router_addresses: true
```

The host then drops everything a router sends with an address that is not its own (`192.0.2.<100 + range number>`), not in its range
(`10.<range number>.0.0/16`), and not one that new machines get at first (`192.0.2.50` to `.100`). The same goes for wrong MAC addresses and
for IPv6. VMs in the `SHARED` pool, where templates are built, can only use addresses for new machines. VMs that admins make, in the `ADMIN` pool or without a
pool, are not checked.

- `nft list table bridge lanista_addresses` on the host shows the rules. `false` removes them.
- It does not check VMs on a Proxmox cluster.
- A router can still send traffic to the real address of another router. The firewall of that router decides about it.
- Traffic is not checked between the start of the server and the start of the `lanista-admin` service. While that service is off, new VMs
  in this network get no connection.

## CPU Flaws

In order to [maximize CPU speed](https://www.phoronix.com/review/retbleed-benchmark), Lanista disables all CPU mitigations for [meltdown, spectre](https://meltdownattack.com/), [retbleed](https://en.wikipedia.org/wiki/Retbleed), [downfall](https://downfall.page/), and others. 
Lanista makes conscious tradeoffs between security and usability.
Lanista is designed for individual or team use, and not to be shared with untrusted users.

## Passwords/Tokens

In order to allow admins to impersonate users (act on their behalf), user Proxmox tokens are stored encrypted in the database and are readable by the `lanista` user. Malicious users could deploy custom Ansible roles to read other user's Proxmox credentials.

Simple passwords (often literally `password`) are used throughout Lanista virtual machines. Lanista VMs are meant for testing and not serious infrastructure deployment.

<!-- nav -->
---

← [Schedule and End Date](schedule-and-end-date.md) · [All pages](../../README.md) · [Use your own certificate](certificates.md) →
<!-- /nav -->
