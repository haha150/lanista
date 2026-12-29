<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Networking
<!-- /nav -->

# Networking

```mermaid
flowchart LR
  pc["Your computer<br>198.51.100.x (WireGuard)"] <--> wg
  subgraph host["Lanista server (Proxmox)"]
    wg["WireGuard<br>198.51.100.1"]
    subgraph nat["vmbr1000: 192.0.2.0/24"]
      share["File share, optional<br>192.0.2.3"]
      guac["Guacamole, optional<br>192.0.2.4"]
      git["Git server, optional<br>192.0.2.5"]
    end
    subgraph r1["Range 1: 10.1.0.0/16"]
      router1["Router<br>192.0.2.101 and 10.1.VLAN.254"]
      vms1["VMs in up to 254 VLANs<br>10.1.VLAN.x"]
      router1 --- vms1
    end
    subgraph r2["Range 2: 10.2.0.0/16"]
      router2["Router<br>192.0.2.102 and 10.2.VLAN.254"]
      vms2["VMs in up to 254 VLANs<br>10.2.VLAN.x"]
      router2 --- vms2
    end
    wg --> router1
    wg --> router2
    router1 --> share
    router2 --> share
  end
```

Lanista requires a static IP for access (a requirement inherited from Proxmox) which is set during install.

The arrows show who opens connections. Ranges reach the Git server through the address of the Lanista server, and people
open Guacamole through the web UI. Everything else between a range and other machines on the server is blocked, except
[links between ranges](range-links.md).

## Default Networks

Lanista uses [RFC 5735](https://www.rfc-editor.org/rfc/rfc5735#section-4) defined `TEST-NET` networks to hopefully avoid IP conflicts with the network Lanista is deployed into.

### WireGuard Network (wg0)

The WireGuard interface, `198.51.100.0/24` on `wg0`, is set up during Lanista install. The Lanista host is always `198.51.100.1`. Users will be assigned static IPs in this network starting at the `.2` and incrementing as users are added. This number belongs to the user, not to a range: it can differ from the range number.

The user's router VM only allows traffic in from the user's WireGuard IP. Additionally, the router VM always allows related or established traffic back out to the user's WireGuard IP, regardless of any user defined rules or testing status. This allows a user to RDP, SSH, VNC, or otherwise access VMs at all times.

### NAT'd Network (vmbr1000)

There is a single default network for VMs created during install: `192.0.2.0/24`, on interface `vmbr1000` (or other interface as specified in the lanista config with `lanista_nat_interface`). This network has DHCP and DNS thanks to a `dnsmasq` service running on the Lanista host.
This network's "router" is at `.254` and offers DHCP IPs in the range of `.50` to `.100`. This DHCP pool is used for template creation.

Lanista user routers are assigned a static IP in this network where their range number + 100 is the last octet. If a user has range number 2, their router has a "WAN" interface at `192.0.2.102`. This is what limits Lanista to 153 concurrent users, because each user will take one IP from this pool of 100-253. Lanista sets up a static route for the user's /16 through this "WAN" interface, allowing ansible and wireguard clients to access the range VMs.

#### Reserved IPs in the NAT'd Network

| IP | Description |
| --- | --- |
| 192.0.2.3 | [File share server](../using-lanista/file-share.md) |
| 192.0.2.4 | Guacamole |
| 192.0.2.5 | [Git server](git.md) |

The file share is only for ranges, the Git server is for people and ranges, and Guacamole is only for people. Ranges reach the Git server through its port of the
Lanista server, not at its own address.

The remaining IPs in the `.1 - .50` range are reserved for future use.

## User Networks

Lanista assigns a unique Linux bridge interface in Proxmox to each user which is capable of supporting 254 VLANs (2-255). The user's `vmbr` number is 1000 + their Lanista range number (e.g. a Lanista user with range number 2 would have `vmbr1002`).
This interface can be thought of conceptually as a virtual switch. If you wish to capture packets on this interface see [Packet Capture](#packet-capture).

All user networks are /16 with VLANs of /24 in the format `10.{{ lanista range number }}.{{ VLAN }}.{{ ip_last_octet }}`. Because all user networks are within 10.0.0.0/8, admins deploying Lanista into a network within 10.0.0.0/8 will need to avoid issuing users with a range number that overlaps the existing range. Lanista admins should set the `reserved_range_numbers` array in `/opt/lanista/config.yml` for any networks that would conflict. For example, if the Lanista server itself has an IP of 10.10.0.123, range number 10 will cause routing issues for people who are also on the 10.10.0.0/16 network. The admin should set `reserved_range_numbers: [10]` to prevent this.

VMs are limited to a single network interface when deployed with Lanista.

Users simply define which VLAN each VM is a member of in their Lanista config file and the interface, DHCP/DNS, and routing is configured on the router automatically.

```yaml
lanista:
  - vm_name: "{{ range_id }}-ad-dc-win2019-server-x64"
    hostname: "{{ range_id }}-DC01-2019"
    template: win2019-server-x64-standard-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 8
    cpus: 4
    domain:
      fqdn: lanista.network
      role: primary-dc
    windows:
      sysprep: true
```

## User defined firewall rules

For basic setups the defaults, allow internet and allow inter-vlan-routing, will be suitable for many users and no `network` key needs to be set in the user's config.

If you want to get callbacks from range VMs to WireGuard clients, see **[Getting callbacks to WireGuard clients](../troubleshooting/callbacks-to-wireguard.md)**.

Users are able to define custom firewall rules that will always be enforced regardless of testing status. Testing rules will be inserted above user defined rules and take precedence over them.
Rules are defined in the `network.rules` object.
Two keys exists to set the default for traffic leaving the network: `external_default`, and traffic between VLANs: `inter_vlan_default`. By default both of these values are `ACCEPT`.

Rules can act on entire vlans by not defining `ip_last_octet_src` or `ip_last_octet_dst`, ranges of machines `ip_last_octet_src: 21-25`, or single machines `ip_last_octet_src: 21`.

`vlan_src` and `vlan_dst` can accept the special values:
 - `public` which allows traffic to the internet, but not other VLANs. This is useful for cases where the `external_default` is `REJECT`. In the rule this is converted to `! 10.ID.0.0/16`.
 - `all` which is all VLANs, and is converted to `10.ID.0.0/16` in the rule.
 - `wireguard` which is the wireguard users subnet. This is converted to `198.51.100.0/24` unless an `ip_last_octet_[src|dst]` is defined.

The `ports` key is optional, and if omitted `all` is assumed. A range of ports can be defined using the `start:end` syntax. These values should be quoted to avoid yaml interpreting them as hex values.

All user defined rules are added to the `LANISTA_USER_RULES` chain except rules that use `wireguard` as a vlan src or dst; those are applied to the `LANISTA_DEFAULTS` chain so they can override the default WireGuard client access rule or any access grant rules. Rules with `wireguard` as a vlan src or dst will take priority over testing mode rules, but since they only operate against hosts in the 198.51.100.0/24 range, this should not cause any issue.

**The order counts: when more than one rule fits, the one furthest down in the list wins.** So write general rules first and
exceptions after them. Rules with `wireguard` on one side come before all others, whatever their place in the list.

You don't have to write the rules by hand:

```bash
# Network 20 may open the website on the VM web01. --from and --to take a VM, a network, one or several addresses
# (10.21, 10.21-30), all, public or wireguard
lanista range config rule add web --from 20 --to web01 --ports 80,443
# Network 30 may not go out to the internet, but one VM in it may
lanista range config rule add no-internet --from 30 --to public --block
lanista range config rule add updates --from 30.11 --to public
lanista range config rule list
lanista range config rule rm web
# Apply them to a range that is deployed already
lanista range deploy -t network
```

A rule saves the address of the VM, not its name. `lanista range config edit-vm` changes the rules of a VM when it gets another address.

> [!NOTE]
> When these rules are deployed, first all the user defined rules are removed before being re-created in order to prevent rules removed from the config from remaining active. During this time the FORWARD chain is set to drop all traffic, so VMs may lose connectivity briefly during this time.

An example of a different types of user defined firewall rules are listed below.

```yaml
network:
  external_default: ACCEPT
  inter_vlan_default: REJECT
  wireguard_vlan_default: ACCEPT
  always_blocked_networks:
    - 192.168.1.0/24
  rules:
    - name: Only allow TCP 443 from VLAN 10 to VLAN 20
      vlan_src: 10
      vlan_dst: 20
      protocol: tcp
      ports: 443
      action: ACCEPT
    - name: Allow VLAN 20 out to internet using any protocol (and any port) - only useful when external_default is set to REJECT
      vlan_src: 20
      vlan_dst: public
      protocol: all
      ports: all
      action: ACCEPT
    - name: Allow VLAN 30 to all VLANs using TCP on port 80
      vlan_src: 30
      vlan_dst: all
      protocol: tcp
      ports: 80
      action: ACCEPT
    - name: Only allow the .21 on VLAN 20 to hit port 445 of the .31 on VLAN 10 using TCP
      vlan_src: 20
      ip_last_octet_src: 21
      vlan_dst: 10
      ip_last_octet_dst: 31
      protocol: tcp
      ports: 445
      action: ACCEPT
    - name: Allow the .21 to .25 machines on VLAN 20 to access the .21 on VLAN 10 using TCP
      vlan_src: 20
      ip_last_octet_src: 21-25
      vlan_dst: 10
      ip_last_octet_dst: 21
      protocol: tcp
      ports: 445
      action: ACCEPT
    - name: Allow the .11 on VLAN 10 to access the .21 to .25 machines on VLAN 20 using TCP port 8080
      vlan_src: 10
      ip_last_octet_src: 11
      vlan_dst: 20
      ip_last_octet_dst: 21-25
      protocol: tcp
      ports: 8080
      action: ACCEPT
    - name: Allow TCP ports 8080 to 8088 from VLAN 10 to VLAN 20
      vlan_src: 10
      vlan_dst: 20
      protocol: tcp
      ports: "8080:8088"
      action: ACCEPT
    - name: Block all traffic from a specific WG client to a vlan
      vlan_src: wireguard
      ip_last_octet_src: 12
      vlan_dst: 20
      protocol: all
      ports: all
      action: REJECT
    - name: Block tcp traffic from a specific WG clients to a vlan
      vlan_src: wireguard
      ip_last_octet_src: 12-15
      vlan_dst: 30
      protocol: tcp
      ports: all
      action: REJECT
    - name: Block all traffic from a specific IP to any wireguard client
      vlan_src: 10
      ip_last_octet_src: 11
      vlan_dst: wireguard
      protocol: all
      ports: all
      action: REJECT
```

See more details about the range config schema (which includes the network object) [here](../configuration.md).

## Testing Mode

Each range has a Debian based router/firewall VM.
This VM controls how traffic is routed between VLANs/subnets in the range as well as traffic out of the range to other networks/the internet.
The router uses `iptables` to control traffic flow, using three custom chains in the filter table.
Note that the FORWARD chain, which controls traffic from outside the router with a destination that is not the route itself has a policy of `DROP` meaning that if no rule matches the traffic will not be forwarded.
This is a "deny by default" policy, and prevents accidental traffic from leaving the range in the event that IP addresses change or machines are added while testing mode is enabled.

Traffic to the router itself (`INPUT`) goes through `LANISTA_DEFAULTS`. Traffic through the router (`FORWARD`) goes through the three chains in this order:

| Chain | Rules |
| --- | --- |
| `LANISTA_DEFAULTS` | Allow related/established traffic, the Lanista host, WireGuard, and WireGuard for users with granted access. Deny traffic from the range to the Lanista host, to template builds and to other routers, and everything else that comes in on the "WAN" interface. |
| `LANISTA_TESTING` | Allow VMs with `block_internet: false`, and the domains and IPs that the user allowed. |
| `LANISTA_USER_RULES` | The rules in the `network:` block of the range config, the default inter-VLAN rule, and the default external rule (removed during testing). |

A deployment builds the new rules next to the old ones and replaces them in one step. If a rule is wrong, the deployment fails and the old rules stay. Open connections are cut, so programs may need to connect again.

For the default [basic AD network](../environment-guides/basic-ad-network.md), when not in testing mode the iptables filter table has the following rules.

```
Chain INPUT (policy ACCEPT)
target              prot  in     source           destination
LANISTA_DEFAULTS    all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista default routing rules */
REJECT              tcp   *      10.2.0.0/16      0.0.0.0/0        tcp dpt:22 /* Default: Deny SSH traffic from range to this router */
REJECT              tcp   *      10.2.0.0/16      0.0.0.0/0        tcp dpt:3000 /* Default: Deny range traffic to the DNS settings of this router */

Chain FORWARD (policy DROP)
target              prot  in     source           destination
LANISTA_DEFAULTS    all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista default routing rules */
LANISTA_TESTING     all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista testing mode routing rules */
LANISTA_USER_RULES  all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista user defined rules */

Chain OUTPUT (policy ACCEPT)

Chain LANISTA_DEFAULTS (2 references)
target              prot  in     source           destination
ACCEPT              all   *      0.0.0.0/0        0.0.0.0/0        ctstate RELATED,ESTABLISHED /* Default: allow related/established rule */
ACCEPT              all   ens18  192.0.2.254      0.0.0.0/0        /* Default: Lanista access rule */
REJECT              all   *      10.2.0.0/16      192.0.2.254      /* Default: Deny traffic to the host IP of 192.0.2.254 */
REJECT              all   *      10.2.0.0/16      203.0.113.136    /* Default: Deny traffic to the host IP of 203.0.113.136 */
REJECT              all   *      10.2.0.0/16      203.0.113.136    /* Default: Deny traffic to the public IP of 203.0.113.136 */
REJECT              all   *      10.2.0.0/16      198.51.100.1     /* Default: Deny traffic in on WireGuard interface */
REJECT              all   *      10.2.0.0/16      0.0.0.0/0        destination IP range 192.0.2.4-192.0.2.253 /* Default: Deny traffic to template builds and other routers */
ACCEPT              all   ens18  198.51.100.3     0.0.0.0/0        /* Access Grant: WireGuard client access rule for test1 */
ACCEPT              all   ens18  198.51.100.2     0.0.0.0/0        /* Access Grant: WireGuard client access rule for test2 */
REJECT              all   ens18  0.0.0.0/0        0.0.0.0/0        /* Default: Deny traffic in on external interface */

Chain LANISTA_TESTING (1 references)

Chain LANISTA_USER_RULES (1 references)
target              prot  in     source           destination
ACCEPT              all   *      10.2.99.0/24     10.2.10.0/24     /* User Rule: Allow kali to all windows */
ACCEPT              tcp   *      10.2.10.0/24     10.2.99.0/24     tcp dpt:8080 /* User Rule: Only allow windows to kali on 8080 */
ACCEPT              tcp   *      10.2.10.0/24     10.2.99.0/24     tcp dpt:80 /* User Rule: Only allow windows to kali on 80 */
ACCEPT              tcp   *      10.2.10.0/24     10.2.99.0/24     tcp dpt:443 /* User Rule: Only allow windows to kali on 443 */
REJECT              all   *      10.2.0.0/16      10.2.0.0/16      /* User Default: Inter-VLAN Rule */
ACCEPT              all   *      10.2.0.0/16      !10.2.0.0/16     /* User Default: External Rule */
```

When testing mode is enabled, and the user has allowed `example.com` and `8.8.8.8`, the iptables filter table has the following rules.

```
Chain INPUT (policy ACCEPT)
target              prot  in     source           destination
LANISTA_DEFAULTS    all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista default routing rules */
REJECT              tcp   *      10.2.0.0/16      0.0.0.0/0        tcp dpt:22 /* Default: Deny SSH traffic from range to this router */
REJECT              tcp   *      10.2.0.0/16      0.0.0.0/0        tcp dpt:3000 /* Default: Deny range traffic to the DNS settings of this router */

Chain FORWARD (policy DROP)
target              prot  in     source           destination
LANISTA_DEFAULTS    all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista default routing rules */
LANISTA_TESTING     all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista testing mode routing rules */
LANISTA_USER_RULES  all   *      0.0.0.0/0        0.0.0.0/0        /* Default: Apply Lanista user defined rules */

Chain OUTPUT (policy ACCEPT)

Chain LANISTA_DEFAULTS (2 references)
target              prot  in     source           destination
ACCEPT              all   *      0.0.0.0/0        0.0.0.0/0        ctstate RELATED,ESTABLISHED /* Default: allow related/established rule */
ACCEPT              all   ens18  192.0.2.254      0.0.0.0/0        /* Default: Lanista access rule */
REJECT              all   *      10.2.0.0/16      192.0.2.254      /* Default: Deny traffic to the host IP of 192.0.2.254 */
REJECT              all   *      10.2.0.0/16      203.0.113.136    /* Default: Deny traffic to the host IP of 203.0.113.136 */
REJECT              all   *      10.2.0.0/16      203.0.113.136    /* Default: Deny traffic to the public IP of 203.0.113.136 */
REJECT              all   *      10.2.0.0/16      198.51.100.1     /* Default: Deny traffic in on WireGuard interface */
REJECT              all   *      10.2.0.0/16      0.0.0.0/0        destination IP range 192.0.2.4-192.0.2.253 /* Default: Deny traffic to template builds and other routers */
ACCEPT              all   ens18  198.51.100.3     0.0.0.0/0        /* Access Grant: WireGuard client access rule for test1 */
ACCEPT              all   ens18  198.51.100.2     0.0.0.0/0        /* Access Grant: WireGuard client access rule for test2 */
REJECT              all   ens18  0.0.0.0/0        0.0.0.0/0        /* Default: Deny traffic in on external interface */

Chain LANISTA_TESTING (1 references)
target              prot  in     source           destination
ACCEPT              all   *      10.2.99.1        !10.2.0.0/16     /* Lanista Testing: Allow VM 10.2.99.1 */
ACCEPT              all   *      10.2.0.0/16      93.184.215.14    /* Lanista Testing: Allow example.com */
ACCEPT              all   *      10.2.0.0/16      192.229.211.108  /* Lanista Testing: Allow crl3.digicert.com */
ACCEPT              all   *      10.2.0.0/16      192.229.211.108  /* Lanista Testing: Allow crl4.digicert.com */
ACCEPT              all   *      10.2.0.0/16      192.229.211.108  /* Lanista Testing: Allow ocsp.digicert.com */
ACCEPT              all   *      10.2.0.0/16      8.8.8.8          /* Lanista Testing: Allow specific IP - 8.8.8.8 */

Chain LANISTA_USER_RULES (1 references)
target              prot  in     source           destination
ACCEPT              all   *      10.2.99.0/24     10.2.10.0/24     /* User Rule: Allow kali to all windows */
ACCEPT              tcp   *      10.2.10.0/24     10.2.99.0/24     tcp dpt:8080 /* User Rule: Only allow windows to kali on 8080 */
ACCEPT              tcp   *      10.2.10.0/24     10.2.99.0/24     tcp dpt:80 /* User Rule: Only allow windows to kali on 80 */
ACCEPT              tcp   *      10.2.10.0/24     10.2.99.0/24     tcp dpt:443 /* User Rule: Only allow windows to kali on 443 */
REJECT              all   *      10.2.0.0/16      10.2.0.0/16      /* User Default: Inter-VLAN Rule */
```

## Let somebody in without a Lanista account

A range's router can run its own WireGuard server, for example for a guest who should only reach this range. Turn it on with
`router.inbound_wireguard` in the [range config](../configuration.md), and deploy. Then get the files for the guests:

```bash
lanista range wireguard list                       # the clients
lanista range wireguard config -c 1 -o guest1.conf # the file for the first one
```

To reach it from outside the server, an admin sets `inbound_wireguard_portforward: true` in `/opt/lanista/config.yml`. The port is UDP 51000 + the range number.

## Packet Capture

By default, the bridge interfaces in Proxmox are MAC aware, which means they will "learn" which MACs are on which "ports" and only send traffic for a MAC to its "port." This means that VMs on the same VLAN only see traffic destined for their MAC (and broadcast) by default. If you wish to use some type of packet capture appliance like Zeek or Suricata, the `bridge-ageing` parameter needs to be set to `0` on the Proxmox host for the bridge interface of the range. This effectively turns the bridge interface into a hub, where all traffic on a VLAN is sent to all machines.

To complete this step, open up a shell to your proxmox host and enter the following commands:

`brctl setageing vmbr10XX 0` where `vmbr10XX` is the Linux bridge for your Lanista range (1000 + range number/range second octet)

You can confirm this settings with the `ip -d link show vmbr10XX` command which should show `ageing_time 0`.

To make this change persist reboots of the Lanista server, add `bridge-ageing 0` to the options for the interface in `/etc/network/interfaces`

<!-- nav -->
---

← [Network and services](README.md) · [All pages](../../README.md) · [Range Links](range-links.md) →
<!-- /nav -->
