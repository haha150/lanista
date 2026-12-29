<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › DNS
<!-- /nav -->

# DNS

DNS inside a Lanista range is provided by the user's router, which is running [AdGuard Home](https://github.com/AdguardTeam/AdGuardHome).

AdGuard Home was chosen as it provides the following features important to Lanista:

- DNS rewrites ("pinning")
- DNS blocking/allowing based on requested domain and requesting client
- A REST API

Users can access their AdGuard Home instance at `http://10.{{ range ID }}.{{ any VLAN specified in user's config }}.254:3000`.
The credentials are `admin:password`.
The VMs of the range can't open this page, only you can, through WireGuard.

> [!NOTE]
> Windows VMs, when joined to a domain, will use their primary domain controller for DNS. The domain controller will forward queries
> outside of its domain to the router.

By default, the AdGuard Home instance includes but does not enable the [Windows Spy](https://github.com/crazy-max/WindowsSpyBlocker) list to block some requests to Microsoft Telemetry.
This blocking is of uncertain value.

## DNS servers

For names outside of the range, the router asks Cloudflare over HTTPS (`https://1.1.1.1/dns-query`). If your network blocks
that, or if VMs must find names of your own network, use other servers.

For one range, in the range config:

```yaml
router:
  dns_servers:
    - 192.0.2.53                         # an address
    - https://dns.example.com/dns-query  # DNS over HTTPS, or tls:// for DNS over TLS
    - "[/corp.example/]192.0.2.54"       # only for this domain
```

For all ranges, in `/opt/lanista/config.yml` on the server. The setting of a range comes first:

```yaml
router_dns_servers: [192.0.2.53]
```

A deploy sets them, also on a router that exists already. `lanista range deploy -t dns-rewrites` does only that.

## Query Log

The query log shows a log of all DNS queries made to the router VM.

> [!NOTE]
> If testing mode is not enabled, VMs may make DNS queries to an external DNS server, or use DNS over TLS/HTTPS to resolve domains.
> These queries will not appear in the Query Log.

![Query Log](../../static/img/dns/query-log.png)

## DNS rewrites (pins)

`Filter -> DNS rewrites` show a list of active DNS rewrite rules, or "pins". You can manually edit the rewrites, add your own, or remove existing rewrites.

By default, Lanista adds all VM names, and VM names appended with `home.arpa` to the DNS rewrite list.

![DNS rewrites](../../static/img/dns/dns-rewrites.png)

## Custom Filtering Rules

`Filters -> Custom rules` shows the active "custom" rules. Lanista uses these rules to enforce testing mode blocks (the `/.*/` rules), and allow rules (the `@@||` rules).

You can learn more about the syntax for these rules [here](https://adguard.com/kb/general/ad-filtering/create-own-filters/).

![Custom Rules](../../static/img/dns/custom-rules.png)

This image shows a range that is in testing mode, but has allowed `example.com`.
The first two rules block all queries for the two hosts, and the following rules allow example.com and its CRL domains.

<!-- nav -->
---

← [Range Links](range-links.md) · [All pages](../../README.md) · [Tailnets](tailnets.md) →
<!-- /nav -->
