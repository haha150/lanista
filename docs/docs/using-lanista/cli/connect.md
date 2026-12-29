<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista connect
<!-- /nav -->

# lanista connect

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Connect to Your Machines](../connect.md)

Without a machine: shows how to connect your computer, and every machine's address and login. With a machine: starts an SSH session, or for Windows saves a remote desktop file and opens it. The addresses and logins are the ones Lanista sets up; passwords changed on a machine are not known here.

```text
lanista connect [machine] [flags]
```

**Examples**

```bash
lanista connect
lanista connect web01
lanista connect web01 --login root --key ~/.ssh/id_ed25519
```

**Options**

| Option | Meaning |
| --- | --- |
| `--key <text>` | the SSH private key to log in with |
| `--login <text>` | the account to log in with over SSH (default: the one Lanista set up) |

<!-- nav -->
---

← [lanista config](config.md) · [All pages](../../../README.md) · [lanista diagnostics](diagnostics.md) →
<!-- /nav -->
