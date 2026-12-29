<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista power
<!-- /nav -->

# lanista power

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Manage VMs](../manage-vms.md)

Control the power state of range VMs

| Command | What it does |
| --- | --- |
| [`lanista power off`](#lanista-power-off) | Power off range VMs at once, like pulling the plug (use shutdown when you can) |
| [`lanista power on`](#lanista-power-on) | Power on range VMs |
| [`lanista power restart`](#lanista-power-restart) | Restart range VMs cleanly |
| [`lanista power shutdown`](#lanista-power-shutdown) | Shut down range VMs cleanly |

## `lanista power off`

Power off range VMs at once, like pulling the plug (use shutdown when you can)

```text
lanista power off [flags]
```

**Examples**

```bash
lanista power off -n web01
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough |

## `lanista power on`

Power on range VMs

```text
lanista power on [flags]
```

**Examples**

```bash
lanista power on -n all
lanista power on -n web01,dc01
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough |

## `lanista power restart`

Restart range VMs cleanly

```text
lanista power restart [flags]
```

**Examples**

```bash
lanista power restart -n web01
# When the VM hangs
lanista power restart -n web01 --force
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | for a VM that hangs: like the reset button, without shutting down |
| `-n`, `--name <text>` | VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough |

## `lanista power shutdown`

Shut down range VMs cleanly

```text
lanista power shutdown [flags]
```

**Examples**

```bash
lanista power shutdown -n all
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough |

<!-- nav -->
---

← [lanista mcp](mcp.md) · [All pages](../../../README.md) · [lanista quotas](quotas.md) →
<!-- /nav -->
