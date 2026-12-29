<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Auto Shutdown
<!-- /nav -->

# Auto Shutdown

## Overview

Lanista can automatically power off all VMs in a range after a configurable period of inactivity. This is useful for shared environments where users may forget to power down their ranges, saving resources on the host.

Inactivity is determined by two signals:

1. **Connections** — somebody is connected to a VM of the range with remote desktop or SSH. Lanista asks the QEMU guest agent of each VM every 15 minutes, so a range can go off up to 15 minutes earlier than the timeout after somebody disconnects. Being logged in is not enough, because Windows VMs log in by themselves when they start. A disconnected remote desktop does not count.
2. **API activity** — any API call that targets the range (deploys, power operations, config changes, etc.) resets the inactivity timer. So does having the range open in a visible tab of the web UI, consoles included.

A range is only powered off when **both** signals are idle for longer than the configured timeout.

> [!NOTE]
> VMs without the QEMU guest agent installed (e.g. anti-sandbox VMs, EDR appliances) cannot report connections. Ranges composed entirely of such VMs fall back to API activity as the sole signal.

To turn a range on and off at fixed times, or to delete its VMs at a date, see [Schedule and End Date](schedule-and-end-date.md).

## Configuration

Auto shutdown is **opt-in** and disabled by default. It can be configured at two levels:

### Server-wide default

Set a default timeout for all ranges in the Lanista server config file. This value applies to any range that does not have a per-range override.

```yaml title="/opt/lanista/config.yml"
inactivity_shutdown_timeout: 4h
```

The value is a Go duration string (e.g. `4h`, `30m`, `1h30m`). Set to `0` or omit to disable.

Changes to this value are picked up automatically without restarting the Lanista services.

### Per-range override

Individual ranges can override the server default using the CLI or API. A per-range override always takes precedence.

## Commands

### `lanista range auto-shutdown get`

**Description:** Retrieve the current auto-shutdown configuration for a range, showing the server default, per-range override, and effective timeout.

**Usage:**
```bash
lanista range auto-shutdown get
```

**Example output:**
```
+------------------------+----------------+----------------+-----------+
|        SETTING         | SERVER DEFAULT | RANGE OVERRIDE | EFFECTIVE |
+------------------------+----------------+----------------+-----------+
| Auto Shutdown Timeout  |       4h       |       2h       |    2h     |
+------------------------+----------------+----------------+-----------+
```

### `lanista range auto-shutdown set`

**Description:** Set a per-range auto-shutdown timeout.

**Usage:**
```bash
lanista range auto-shutdown set --timeout <duration>
```

**Arguments:**

* `--timeout, -t <duration>` (Required): A Go duration string (e.g. `4h`, `30m`), or `0` to explicitly disable auto shutdown for this range.

**Examples:**

```bash
# Set a 4 hour timeout
lanista range auto-shutdown set --timeout 4h

# Disable auto shutdown for this range even if the server has a default
lanista range auto-shutdown set --timeout 0
```

### `lanista range auto-shutdown reset`

**Description:** Clear the per-range override so the range falls back to the server default.

**Usage:**
```bash
lanista range auto-shutdown reset
```

<!-- nav -->
---

← [Alerts and Activity](alerts.md) · [All pages](../../README.md) · [Schedule and End Date](schedule-and-end-date.md) →
<!-- /nav -->
