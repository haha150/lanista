<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Tailnets
<!-- /nav -->

# Tailnets

A tailnet is a private network that connects people's devices, ranges and shared services. Lanista runs its own
Tailscale-compatible servers ([Headscale](https://headscale.net)), one per tailnet, so **no Tailscale account is
needed**. People use the normal Tailscale app. You can have as many tailnets as you like: one for the whole
team, and separate ones for clients.

To use Tailscale's own service or an existing Headscale instead, see [Tailscale](tailscale.md).

## Set one up

```bash
# admin
lanista tailnet create team --shared                # every range may join
lanista tailnet create client-x
lanista tailnet set client-x --ranges X1,X2         # only these ranges may join
```

In the range config, then `lanista range deploy` (or `-t tailscale` for a deployed range):

```yaml
router:
  tailscale:
    enabled: true
    tailnet: team
```

Keys, routes and approvals are handled for you. A range is on one tailnet at a time. To move it, change the name
and deploy.

```bash
# everybody
lanista tailnet join team      # prints a command to run on your laptop
lanista tailnet devices team
```

## Who reaches what

| From | To |
|---|---|
| A person's device | The ranges **that person has access to in Lanista**, and all services. Admins: every range on the tailnet |
| A range VM | The services, on their ports |
| A range | Never another range (use a [range link](range-links.md)), never people's devices |
| A person's device | Never another person's device |

Access follows Lanista within 30 seconds: share a range and the user reaches it, remove the user and their
devices are gone from the tailnet.

## Shared services

A service is a machine outside the ranges that every range on the tailnet may use, such as a file server:

```bash
lanista tailnet service add team files --ports 445
lanista tailnet join team --service files           # run the printed command on the file server
lanista tailnet devices team                        # shows its address, for example 100.64.0.7
```

VMs then open `\\100.64.0.7\share`. Ranges pick up new services on their next deploy. The service sees the
range router's address, not the VM's. This traffic counts as internet traffic: it follows the range's
`external_default` and is blocked in testing mode, unless the service has `--allow-in-testing`.

## Look at it and clean up

```bash
lanista tailnet list                       # the tailnets you can use
lanista tailnet devices team               # its devices, with their IDs
lanista tailnet remove-device team 7       # a laptop that is lost, for example
lanista tailnet service rm team wiki       # admin: a shared service
lanista tailnet rm team                    # admin: the tailnet, and disconnects all its devices
```

## Reaching the server

Each tailnet listens on its own TCP port, from 8480 up. Devices must be able to reach
`http://<server's public IP>:<port>`; open the port in your firewall. The connection is encrypted by Tailscale's
own protocol.

This works without HTTPS **only if the server's address is private** (`10.x`, `172.16-31.x`, `192.168.x`). With a
public address or a name, Tailscale apps insist on HTTPS. Put a reverse proxy with a certificate in front of the
tailnet's port. With [Caddy](https://caddyserver.com), which gets the certificate by itself:

1. Point a DNS name, for example `vpn.example.com`, at the server, and open TCP ports 80 and 443 in your firewall.
2. Create the tailnet with that address: `lanista tailnet create team --address https://vpn.example.com`
3. Find its port on the server, as root: `ss -ltnp | grep headscale` (8480 for the first tailnet)
4. Install Caddy (`apt install caddy`), put this in `/etc/caddy/Caddyfile`, and run `systemctl restart caddy`:

   ```
   vpn.example.com {
       reverse_proxy 127.0.0.1:8480
   }
   ```

`https://vpn.example.com/health` then answers `{"status":"pass"}`. People only need to reach port 443; the tailnet's
own port can stay closed.

Devices connect directly when they can. When they cannot, Tailscale's public relays pass on the traffic, which
is encrypted end to end. The devices and the Lanista server need internet access for that.

<!-- nav -->
---

← [DNS](DNS.md) · [All pages](../../README.md) · [Tailscale](tailscale.md) →
<!-- /nav -->
