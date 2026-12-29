<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista vm
<!-- /nav -->

# lanista vm

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Manage VMs](../manage-vms.md)

Perform actions on VMs

| Command | What it does |
| --- | --- |
| [`lanista vm console`](#lanista-vm-console) | Print the link to a VM's screen, to use when the network or login of the VM is broken |
| [`lanista vm destroy`](#lanista-vm-destroy) | Destroy a VM |

## `lanista vm console`

Print the link to a VM's screen, to use when the network or login of the VM is broken

```text
lanista vm console <VM name or ID> [flags]
```

**Examples**

```bash
lanista vm console web01
```

## `lanista vm destroy`

Destroy a VM. The VM will be stopped if running and then permanently deleted.

```text
lanista vm destroy <VM name or ID> [flags]
```

**Examples**

```bash
lanista vm destroy web01
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |

Also: `rm`, `delete`

<!-- nav -->
---

← [lanista version](version.md) · [All pages](../../../README.md)
<!-- /nav -->
