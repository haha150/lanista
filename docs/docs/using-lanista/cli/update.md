<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista update
<!-- /nav -->

# lanista update

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Updating Lanista](../../infrastructure-operations/updating.md)

Update the Lanista client

| Command | What it does |
| --- | --- |
| [`lanista update client`](#lanista-update-client) | Update this Lanista client from the GitHub releases |

Also: `upgrade`

## `lanista update client`

Downloads the client for this platform from the Lanista GitHub releases, verifies it against the release checksums, and replaces this binary. Set LANISTA_REPO to use a different fork, and GITHUB_TOKEN if that is private.

```text
lanista update client [flags]
```

**Examples**

```bash
lanista update client
lanista update client --version v1.10.0
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | reinstall even if already at that version |
| `--version <text>` | install this release tag instead of the latest |

<!-- nav -->
---

← [lanista testing](testing.md) · [All pages](../../../README.md) · [lanista users](users.md) →
<!-- /nav -->
