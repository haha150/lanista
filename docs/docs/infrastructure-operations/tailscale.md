<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Tailscale
<!-- /nav -->

# Tailscale

A range router can join a tailnet (Tailscale, or a self-hosted [Headscale](https://headscale.net)) as a
**subnet router**. Team members on the tailnet then reach the range VMs at their normal
`10.<range number>.<vlan>.<octet>` addresses, alongside or instead of the Lanista WireGuard tunnel.

> [!TIP]
> Lanista can also run the tailnet for you, without a Tailscale account or keys: see [Tailnets](tailnets.md).
> This page is about joining a tailnet that you manage elsewhere.

## Configuration

```yaml title="range-config.yml"
router:
  tailscale:
    enabled: true
    auth_key: tskey-auth-xxxxx        # optional, see "Auth keys" below
    login_server: https://hs.example  # optional: Headscale. Omit for Tailscale SaaS
    hostname: "{{ range_id }}-router" # default
    advertise_vlans: [10, 20]         # default: every VLAN used in the range
    accept_routes: false              # default
    exit_node: false                  # default: advertise the router as an exit node
    tags: ["tag:range"]               # optional: the key must be allowed to use them
    version: "1.80.2"                 # optional: pin the package version (default: latest)
```

Then run `lanista range deploy` (or `lanista range deploy -t tailscale` if the range is already deployed).
Each VLAN in `advertise_vlans` is advertised as `10.<range number>.<vlan>.0/24`.
The routes still have to be approved on the control server:

- **Tailscale:** approve them in the admin console under *Machines → Edit route settings*, or use
  [`autoApprovers`](https://tailscale.com/kb/1337/acl-syntax#auto-approvers) for the tag.
- **Headscale:** `headscale nodes list-routes` and `headscale nodes approve-routes`, or `autoApprovers` in
  the policy. Older Headscale versions use `headscale routes list` and `headscale routes enable`.

To remove Tailscale, set `enabled: false` (or delete the block) and deploy again. The router logs out
(an ephemeral node is deleted with its routes), and the package, firewall chains and files are removed.

## Auth keys

Use a **pre-authorized**, preferably **ephemeral** and **tagged** key. The key is only needed for the first
login. It is never written to the Ansible logs, and it only stays on the router for the duration of `tailscale up`.
If `auth_key` is not set in the config, the server uses the first of these files that exists:

1. `/opt/lanista/ranges/<range_id>/tailscale-authkey`: a key for one range;
2. `/opt/lanista/tailscale-authkey`: a server-wide key. Every range that sets `enabled: true` joins this tailnet.

Use these files if you don't want the key stored in the range config.

## Security model

The router runs `tailscaled` with `--netfilter-mode=off` and `--accept-dns=false`. It also never uses an exit node.
Lanista manages the firewall with its own chains. The jumps to these chains come before the Lanista chains:

| Traffic | Result |
|---|---|
| tailnet → advertised VLANs | allowed, **also in testing mode** (the same as WireGuard user access) |
| tailnet → other VLANs, the Proxmox host, `192.0.2.0/24`, WireGuard clients | rejected |
| range VMs → tailnet | only replies; VMs can never open connections into the tailnet |
| range VMs → internet through a tailnet exit node | impossible: the router does not use exit nodes, and VM traffic into `tailscale0` is rejected |
| tailnet → router | ICMP and DNS (port 53) only; no SSH |
| tailnet → internet through the router (`exit_node: true`) | allowed, masqueraded on the WAN. Not affected by testing mode, which only applies to range VMs |

Testing mode still blocks the range VMs from the internet. The router's own connection to the Tailscale control
plane and DERP relays is router traffic (`OUTPUT`), so it doesn't go through the testing-mode rules.

Tailnet ACLs still apply on top of this. Use them to limit which team members can reach which ranges, e.g. with
one tag per range.

**DNS for range hostnames:** add a split-DNS nameserver in the tailnet (Tailscale *DNS → Add nameserver →
Restrict to domain*, or Headscale `dns.nameservers.split`). Point it at the router's VLAN address
`10.<range number>.<vlan>.254` for your range's domain.

## Tests

- L0: `make lint-schema` checks `test/fixtures/ranges/tailscale-router.yml`, and also checks that an invalid config is rejected.
- L2: `make test-ansible ROLE=tailscale` installs Tailscale in a Debian 12 container and checks the firewall and
  `tailscale up` arguments, idempotence, a config change and the removal path. It doesn't log in, because CI has no tailnet.
- L4: `LANISTA_TAILSCALE_AUTHKEY=... [LANISTA_TAILSCALE_LOGIN_SERVER=https://hs...] make test-e2e FEATURE=tailscale`
  deploys the fixture against a real tailnet. A Headscale container on the lab host works.

## Checking it

`lanista range tailscale`, or the Network page of the web UI, shows whether the router is connected and which routes
still have to be approved in the Tailscale or Headscale admin console.

<!-- nav -->
---

← [Tailnets](tailnets.md) · [All pages](../../README.md) · [Outbound WireGuard](outbound-wireguard.md) →
<!-- /nav -->
