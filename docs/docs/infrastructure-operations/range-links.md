<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Range Links
<!-- /nav -->

# Range Links

Ranges are isolated from each other. A **link** lets VMs in two ranges talk, limited to the traffic you
list. Everything else between the ranges, and every other range, stays blocked.

```bash
# VMs in my range's VLAN 10 may open SSH to VLAN 20 of range TEAM2
lanista range link add --to TEAM2 --out 10:20:tcp:22

# TEAM2 may reach our web servers
lanista range link add --to TEAM2 --in all:30:tcp:80,443

# Everything, both ways, also while testing mode is on
lanista range link add --to TEAM2 --both all:all --allow-in-testing

lanista range link list
lanista range link test <link ID>   # tries the rules with real connections between the VMs
lanista range link rm <link ID>
```

A rule is `SRC_VLAN:DST_VLAN[:PROTO[:PORTS]]`. VLANs are numbers or `all`; the protocol is `tcp`, `udp`,
`icmp` or `all`; ports are lists and ranges such as `22,8000-8100`. `--out`, `--in` and `--both` can be
repeated. There is one link per pair of ranges: to change it, remove it and add it again.

## Who can create a link

- With access to **both** ranges (or as an admin), the link is active at once.
- With access to only **your** range, the link is `pending` until someone with access to the other range
  runs `lanista range link approve <link ID>`.
- Either side can remove a link.

Lanista updates the routers of the ranges you have access to right away. If you cannot access the other
range, its router is updated by its next deploy or by `lanista range link apply`. Both routers enforce the
rules, so a link only works once both are updated, and stops as soon as either one is.

## Testing mode

While either range is in [testing mode](../quick-start/testing-mode.md) the link is blocked, unless it was
created with `--allow-in-testing`. It comes back when testing mode ends.

## How it works

Range routers share the `192.0.2.0/24` bridge. A link adds a route to the other range (`10.<n>.0.0/16`)
via its router, skips NAT between the two (VMs see each other's real IPs), and puts the rules in the
`LANISTA_LINKS` iptables chain. VMs are not touched or redeployed. When the last link is removed, the
router is left exactly as it was.

<!-- nav -->
---

← [Networking](networking.md) · [All pages](../../README.md) · [DNS](DNS.md) →
<!-- /nav -->
