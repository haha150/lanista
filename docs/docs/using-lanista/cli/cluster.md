<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista cluster
<!-- /nav -->

# lanista cluster

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Cluster Support](../../infrastructure-operations/cluster.md)

Use Lanista on a Proxmox cluster.

Lanista is installed on one node, and puts VMs on all of them. Make the cluster and the shared storage in Proxmox; Lanista sets up the networks.

| Command | What it does |
| --- | --- |
| [`lanista cluster check`](#lanista-cluster-check) | Check that the cluster has what Lanista needs (admin only) |
| [`lanista cluster setup`](#lanista-cluster-setup) | Set up the networks of the cluster (admin only) |
| [`lanista cluster status`](#lanista-cluster-status) | Show the nodes, and which VM runs where |

## `lanista cluster check`

Check that the cluster has what Lanista needs, and say what to do where something is missing.

Ends with an error when something is missing (admin only).

```text
lanista cluster check [flags]
```

**Examples**

```bash
lanista cluster check
```

## `lanista cluster setup`

Set up the networks of the cluster (admin only).

Run it after you added a node to the cluster or removed one, and after the server of Lanista became part of a cluster. Then it also changes the network of the server, moves all VMs to the new networks and restarts Lanista. It can be repeated at any time.

```text
lanista cluster setup [flags]
```

**Examples**

```bash
lanista cluster setup
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |

## `lanista cluster status`

Show the nodes, and which VM runs where

```text
lanista cluster status [flags]
```

**Examples**

```bash
lanista cluster status
```

Also: `list`

<!-- nav -->
---

← [lanista blueprint](blueprint.md) · [All pages](../../../README.md) · [lanista completion](completion.md) →
<!-- /nav -->
