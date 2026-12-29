<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista tailnet
<!-- /nav -->

# lanista tailnet

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Tailnets](../../infrastructure-operations/tailnets.md)

Lanista runs its own Tailscale-compatible servers (Headscale), so no Tailscale account is needed. People install the normal Tailscale app. On a tailnet they reach exactly the ranges they have access to in Lanista; ranges never reach each other. Ranges join with this in their config:

```text
router:
  tailscale:
    enabled: true
    tailnet: <name>
```

| Command | What it does |
| --- | --- |
| [`lanista tailnet create`](#lanista-tailnet-create) | Create a tailnet (admin) |
| [`lanista tailnet devices`](#lanista-tailnet-devices) | List devices (admins: all, others: their own and the services) |
| [`lanista tailnet join`](#lanista-tailnet-join) | Get the command that adds a device |
| [`lanista tailnet list`](#lanista-tailnet-list) | List the tailnets you can use |
| [`lanista tailnet remove-device`](#lanista-tailnet-remove-device) | Remove a device from a tailnet |
| [`lanista tailnet rm`](#lanista-tailnet-rm) | Delete a tailnet and disconnect its devices (admin) |
| [`lanista tailnet service`](#lanista-tailnet-service) | Shared services that every range on a tailnet may use (admin) |
| [`lanista tailnet set`](#lanista-tailnet-set) | Choose the ranges that may join (admin) |

Also: `tailnets`

## `lanista tailnet create`

Create a tailnet (admin)

```text
lanista tailnet create <name> [flags]
```

**Examples**

```bash
lanista tailnet create team --shared
lanista tailnet create client-x --address https://vpn.example.com
```

**Options**

| Option | Meaning |
| --- | --- |
| `--address <text>` | address devices use (default: http://&lt;server's public IP&gt;:&lt;port&gt;) |
| `--shared` | every range may join |

## `lanista tailnet devices`

List devices (admins: all, others: their own and the services)

```text
lanista tailnet devices <name> [flags]
```

**Examples**

```bash
lanista tailnet devices team
```

## `lanista tailnet join`

Prints a command to run on the device, which needs the normal Tailscale app. Its key works once, for an hour. With --service (admin), the device becomes a shared service that ranges may use.

```text
lanista tailnet join <name> [flags]
```

**Examples**

```bash
lanista tailnet join team
```

**Options**

| Option | Meaning |
| --- | --- |
| `--service <text>` | add the device as this shared service (admin) |

## `lanista tailnet list`

List the tailnets you can use

```text
lanista tailnet list [flags]
```

**Examples**

```bash
lanista tailnet list
```

## `lanista tailnet remove-device`

Remove a device from a tailnet

```text
lanista tailnet remove-device <name> <device ID> [flags]
```

**Examples**

```bash
# `lanista tailnet devices team` shows the IDs
lanista tailnet remove-device team 3
```

## `lanista tailnet rm`

Delete a tailnet and disconnect its devices (admin)

```text
lanista tailnet rm <name> [flags]
```

**Examples**

```bash
lanista tailnet rm team
```

## `lanista tailnet service`

A service is a machine outside the ranges, such as a file server. Range VMs may open connections to it on its ports only. Ranges pick changes up on their next deploy (lanista range deploy -t tailscale).

| Command | What it does |
| --- | --- |
| [`lanista tailnet service add`](#lanista-tailnet-service-add) | Add or change a service |
| [`lanista tailnet service rm`](#lanista-tailnet-service-rm) | Remove a service |

## `lanista tailnet service add`

Add or change a service

```text
lanista tailnet service add <tailnet> <service> --ports PORTS [flags]
```

**Examples**

```bash
lanista tailnet service add team files --ports 445
lanista tailnet join team --service files     # then run the printed command on the file server
```

**Options**

| Option | Meaning |
| --- | --- |
| `--allow-in-testing` | ranges may use it while testing mode is on |
| `--ports <text>` | ports, such as 445 or 80,443 or 8000-8100 |
| `--protocol <text>` | tcp or udp (default "tcp") |

## `lanista tailnet service rm`

Remove a service

```text
lanista tailnet service rm <tailnet> <service> [flags]
```

**Examples**

```bash
lanista tailnet service rm team files
```

## `lanista tailnet set`

Choose the ranges that may join (admin)

```text
lanista tailnet set <name> [flags]
```

**Examples**

```bash
lanista tailnet set team --shared
lanista tailnet set team --not-shared --ranges LAB1,LAB2
```

**Options**

| Option | Meaning |
| --- | --- |
| `--not-shared` | only the ranges set with --ranges may join |
| `--ranges <a,b,…>` | range IDs that may join, separated by commas (replaces the list) |
| `--shared` | every range may join |

<!-- nav -->
---

← [lanista source](source.md) · [All pages](../../../README.md) · [lanista templates](templates.md) →
<!-- /nav -->
