<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Lanista behind a web proxy
<!-- /nav -->

# Lanista behind a web proxy

Some networks only reach the internet through a web proxy (HTTP proxy). Lanista can be installed and used there. VMs need no
proxy settings.

## Installing

Set the proxy in the terminal before you run the install script. The installer finds it there and shows it as one of its questions:

```shell
export https_proxy=http://proxy.example.com:3128
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash
```

For `apt update && apt install curl` before that, also set `http_proxy` to the same address.

## Settings

On a server that is installed already, add the proxy to `/opt/lanista/config.yml`:

```yaml
http_proxy: http://proxy.example.com:3128
no_proxy: [git.example.com]   # optional: names and addresses that Lanista reaches directly
```

```shell
# On the server, as root
systemctl restart lanista lanista-admin
```

- With a password: `http://user:password@proxy.example.com:3128`. Write special characters as in a web address: `%40` for `@`, `%2F` for `/`.
- The address starts with `http://` also when the proxy is used for `https://` websites. The port is required.
- This server, the ranges and the VPN are never reached through the proxy.
- The proxy has to allow `CONNECT` to port 443, which is what every browser uses for `https://`.

To stop using a proxy, remove the lines and restart the services. Proxmox keeps its own setting, see below.

## What uses it

| | |
| --- | --- |
| The server | Installation and updates, Ansible roles, template sources, Packer, notifications, single sign-on |
| Proxmox | ISO downloads. Lanista fills in *Datacenter → Options → HTTP proxy* when that is empty |
| VMs in ranges, routers, template builds | Connections to ports 80 and 443 on the internet, automatically |

The host firewall sends the web connections of VMs to Lanista, which passes them to the proxy with the name of the website.
Encrypted connections stay encrypted. Rules of a range and testing mode still apply: they block a connection before it gets here.

## What doesn't work

- **Other ports than 80 and 443**, such as SSH to GitHub, NTP or a mail server for notifications: a web proxy does not carry them. In testing mode and after
  going back to a snapshot, Lanista sets the clocks of VMs itself.
- **HTTP/3 (QUIC)**: browsers use HTTPS over TCP instead.
- **A proxy that opens encrypted connections** (TLS inspection) uses its own certificate. The server needs it in
  `/usr/local/share/ca-certificates`, followed by `update-ca-certificates`. VMs need it too, or their downloads fail.
- **A DNS server that doesn't know names on the internet**: VMs look up a name before they connect. Routers ask Cloudflare over
  HTTPS, through the proxy, or your [`router_dns_servers`](DNS.md#dns-servers). Template builds ask the first DNS server that the
  server had at its installation: change the line `server=` in `/etc/dnsmasq.conf` when that one only knows internal names, and
  restart `dnsmasq`.
- **SOCKS proxies, and proxies that need a Windows sign-in (NTLM, Kerberos)**. A small proxy such as
  [Cntlm](https://cntlm.sourceforge.net/) between Lanista and the company's proxy can do that sign-in.

<!-- nav -->
---

← [Storage](storage.md) · [All pages](../../README.md) · [Backups of Lanista](backups.md) →
<!-- /nav -->
