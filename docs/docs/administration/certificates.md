<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Use your own certificate
<!-- /nav -->

# Use your own certificate

Everything is HTTPS from the start, with a certificate that the server made itself. That is why browsers show a warning.
With a certificate of your own, the warning is gone and the `lanista` client can check that it talks to the right server.

You upload the certificate once, in Proxmox. Lanista uses the same one:

| What | Port |
| --- | --- |
| Proxmox web page | 8006 |
| Lanista web UI and API | 8080 |
| [Git server](../infrastructure-operations/git.md), if there is one | 8082 |

Lanista takes the first of these that it finds:

1. the certificate that you uploaded to Proxmox (`pveproxy-ssl.pem` and `pveproxy-ssl.key` in `/etc/pve/nodes/<node>/`)
2. the one that Proxmox made (`pve-ssl.pem` and `pve-ssl.key` in the same folder)
3. its own (`/opt/lanista/cert.pem` and `key.pem`)

## What you need

- A name for the server, such as `lanista.example.com`, that leads to its address on the computers of your users.
- A certificate for that name, with the certificates in between (often called `fullchain.pem`), and its key without a
  password (`privkey.pem`). Both are PEM files.

A certificate from your company's own authority works too, on computers that trust that authority.

## Upload it

> [!WARNING]
> The second command restarts Lanista. Do it while no range is being deployed and no template is being built.

```shell-session
# On the server, as root
pvenode cert set fullchain.pem privkey.pem --force --restart
systemctl restart lanista lanista-admin
```

Or upload it in the Proxmox web page: choose your node, then **System → Certificates → Upload Custom Certificate**. Lanista
still needs its restart afterwards.

## Get a free one from Let's Encrypt

Proxmox can do that by itself, on the same **Certificates** page under **ACME**. If the server cannot be reached from the
internet, use a DNS plugin there. The [Proxmox manual](https://pve.proxmox.com/wiki/Certificate_Management) has the steps.

> [!IMPORTANT]
> Lanista reads the certificate only when it starts. Proxmox renews these certificates by itself, but Lanista keeps using
> the old one until you run `systemctl restart lanista lanista-admin`. Do that after every renewal.

## Tell the client

On every computer with the `lanista` client, use the name from the certificate and switch the check on:

```shell-session
lanista config set url https://lanista.example.com:8080
lanista config set verify true
```

The check is off by default, because the certificate that the server makes itself cannot be checked. The client's default
address, `https://198.51.100.1:8080`, is not in your certificate, so the check fails with it.

## See which one is used

```shell-session
# On the server
echo | openssl s_client -connect 127.0.0.1:8080 2>/dev/null | openssl x509 -noout -subject -issuer -enddate
```

## Go back

```shell-session
# On the server, as root
pvenode cert delete --restart
systemctl restart lanista lanista-admin
```

On the clients, run `lanista config unset verify` and `lanista config unset url`.

<!-- nav -->
---

← [Security](security.md) · [All pages](../../README.md) · [SSO](sso.md) →
<!-- /nav -->
