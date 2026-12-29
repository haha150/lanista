<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista testing
<!-- /nav -->

# lanista testing

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Testing mode](../../quick-start/testing-mode.md)

Control the testing state of the range

| Command | What it does |
| --- | --- |
| [`lanista testing allow`](#lanista-testing-allow) | allow a domain, IP, or file containing domains and IPs during testing |
| [`lanista testing deny`](#lanista-testing-deny) | deny a previously allowed domain, IP, or file containing domains and IPs during testing |
| [`lanista testing start`](#lanista-testing-start) | Snapshot all testing VMs and block all outbound connections and DNS from testing VMs |
| [`lanista testing status`](#lanista-testing-status) | Get the current testing status as well as any allowed domains and IPs (alias: list) |
| [`lanista testing stop`](#lanista-testing-stop) | Revert all testing VMs and enable all outbound connections and DNS from testing VMs |
| [`lanista testing update`](#lanista-testing-update) | Perform a Windows update on a VM or group of VMs |

## `lanista testing allow`

If providing a file, domains and IPs will be extracted with regex that require them to start at the beginning of a line.

```text
lanista testing allow [flags]
```

**Examples**

```bash
lanista testing allow -d example.com,github.com
lanista testing allow -i 203.0.113.10
lanista testing allow -f allowed.txt
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--domain <text>` | A domain or comma separated list of domains (and HTTPS certificate CRL domains) to allow. Resolved on Lanista. |
| `-f`, `--file <text>` | A file containing domains and/or IPs to allow |
| `-i`, `--ip <text>` | An IP or comma separated list of IPs to allow |

## `lanista testing deny`

If providing a file, domains and IPs will be extracted with regex that require them to start at the beginning of a line.

```text
lanista testing deny [flags]
```

**Examples**

```bash
lanista testing deny -d github.com
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--domain <text>` | A domain or comma separated list of domains to deny. |
| `-f`, `--file <text>` | A file containing domains and/or IPs to deny |
| `-i`, `--ip <text>` | An IP or comma separated list of IPs to deny |

## `lanista testing start`

Snapshot all testing VMs and block all outbound connections and DNS from testing VMs

```text
lanista testing start [flags]
```

**Examples**

```bash
lanista testing start
```

## `lanista testing status`

Get the current testing status as well as any allowed domains and IPs (alias: list)

```text
lanista testing status [flags]
```

**Examples**

```bash
lanista testing status
```

Also: `list`

## `lanista testing stop`

Revert all testing VMs and enable all outbound connections and DNS from testing VMs

```text
lanista testing stop [flags]
```

**Examples**

```bash
lanista testing stop
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | force lanista to exit testing mode even if one or more snapshot reverts fails |

## `lanista testing update`

Perform a Windows update on a VM or group of VMs

```text
lanista testing update [flags]
```

**Examples**

```bash
# One VM
lanista testing update -n JD-pc01
# All Windows VMs of range JD
lanista testing update -n JD_windows_endpoints
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | A VM name (JD-win10-21h2-enterprise-x64-1) or group name (JD_windows_endpoints) to update with Windows Update |

<!-- nav -->
---

← [lanista templates](templates.md) · [All pages](../../../README.md) · [lanista update](update.md) →
<!-- /nav -->
