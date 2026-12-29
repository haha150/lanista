<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista antisandbox
<!-- /nav -->

# lanista antisandbox

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Anti-sandbox](../antisandbox.md)

Some malware does nothing when it notices that it runs in a VM. These commands give Windows VMs the hardware of a real PC and remove the drivers and programs of a VM, also the guest agent.

Do it last, when the VMs have everything they need: deploys leave these VMs alone afterwards. Only a custom build of QEMU could hide everything; `lanista antisandbox status` lists what is still visible.

| Command | What it does |
| --- | --- |
| [`lanista antisandbox disable`](#lanista-antisandbox-disable) | Go back to the snapshot from before (what happened in the VMs since then is lost) |
| [`lanista antisandbox enable`](#lanista-antisandbox-enable) | Make VMs look like real PCs (a few minutes, they restart several times) |
| [`lanista antisandbox profiles`](#lanista-antisandbox-profiles) | List the PCs that a VM can look like |
| [`lanista antisandbox status`](#lanista-antisandbox-status) | Show which VMs look like real PCs, and what is still visible |

Also: `anti-sandbox`

## `lanista antisandbox disable`

Go back to the snapshot from before (what happened in the VMs since then is lost)

```text
lanista antisandbox disable [flags]
```

**Examples**

```bash
lanista antisandbox disable -n JD-win11
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | names or IDs of the VMs, separated by commas |
| `--no-prompt` | skip the confirmation prompt |

## `lanista antisandbox enable`

Make VMs look like real PCs (a few minutes, they restart several times)

```text
lanista antisandbox enable [flags]
```

**Examples**

```bash
lanista antisandbox enable -n JD-win11 --drop-files --browser-data
lanista antisandbox status --follow
lanista testing start
```

**Options**

| Option | Meaning |
| --- | --- |
| `--browser-data` | also fill the history and favorites of Edge and Chrome |
| `--drop-files` | also make documents and pictures, as on a used PC |
| `-n`, `--name <text>` | names or IDs of the VMs, separated by commas |
| `--org <text>` | the organization that Windows is registered to |
| `--owner <text>` | who Windows is registered to (default: a made-up name) |
| `--profile <text>` | the PC that they look like, see `lanista antisandbox profiles` (default "dell-optiplex") |

## `lanista antisandbox profiles`

List the PCs that a VM can look like

```text
lanista antisandbox profiles [flags]
```

**Examples**

```bash
lanista antisandbox profiles
```

## `lanista antisandbox status`

Show which VMs look like real PCs, and what is still visible

```text
lanista antisandbox status [flags]
```

**Examples**

```bash
lanista antisandbox status --follow
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--follow` | wait until all VMs are finished |

<!-- nav -->
---

← [lanista ansible](ansible.md) · [All pages](../../../README.md) · [lanista apikey](apikey.md) →
<!-- /nav -->
