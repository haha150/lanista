<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista templates
<!-- /nav -->

# lanista templates

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Templates](../templates.md), [Build Templates](../../quick-start/build-templates.md)

List, build, add, or get the status of templates

| Command | What it does |
| --- | --- |
| [`lanista templates abort`](#lanista-templates-abort) | Kill any running packer processes for the given user (default: calling user) |
| [`lanista templates add`](#lanista-templates-add) | Add a template directory to lanista |
| [`lanista templates build`](#lanista-templates-build) | Build templates |
| [`lanista templates iso`](#lanista-templates-iso) | Manage ISOs used by templates (list, upload, download, rm) |
| [`lanista templates list`](#lanista-templates-list) | List all templates |
| [`lanista templates logs`](#lanista-templates-logs) | Get the latest packer logs |
| [`lanista templates rm`](#lanista-templates-rm) | Remove a template for the given user (default: calling user) |
| [`lanista templates status`](#lanista-templates-status) | Get templates being built |

Also: `template`

## `lanista templates abort`

Stops the running template builds of the user and empties their queue. Packer deletes the VMs it was building; the answer says so if one is left

```text
lanista templates abort [flags]
```

**Examples**

```bash
lanista templates abort
```

## `lanista templates add`

Add a specified directory to lanista as a template. Windows templates should include an Autounattend.xml file in the root of their directory

```text
lanista templates add [flags]
```

**Examples**

```bash
lanista templates add -d ./my-template
# Replace it after you changed something
lanista templates add -d ./my-template --force
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--directory <text>` | the path to the local directory of the template to add to lanista |
| `-f`, `--force` | remove the template directory if it exists on lanista before adding |

## `lanista templates build`

Build a template or all un-built templates

```text
lanista templates build [flags]
```

**Examples**

```bash
lanista templates build -n debian-13-x64-server-template
# All that are not built yet, two at a time
lanista templates build -n all -p 2
# With an ISO that you uploaded
lanista templates build -n win11-25h2-x64-pro-template --var iso_file=local:iso/Win11.iso
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--names <a,b,…>` | template names to build separated by commas (use 'all' to build all templates) |
| `-p`, `--parallel <number>` | build templates in parallel (speeds things up). Specify what number of templates to build at a time (default 1) |
| `--var <text>` | set a template variable for this build, KEY=VALUE (repeatable), e.g. --var iso_file=local:iso/Win11.iso |
| `--var-file <text>` | file with KEY=VALUE lines of template variables for this build (--var wins) |

## `lanista templates iso`

Manage ISOs in the Proxmox ISO storage, e.g. the Windows media for the non-evaluation templates. Uploading, downloading and removing are admin-only.

| Command | What it does |
| --- | --- |
| [`lanista templates iso download`](#lanista-templates-iso-download) | Have Proxmox download an ISO from a URL into the ISO storage |
| [`lanista templates iso list`](#lanista-templates-iso-list) | List ISOs in the Proxmox ISO storage |
| [`lanista templates iso rm`](#lanista-templates-iso-rm) | Remove an ISO from the Proxmox ISO storage |
| [`lanista templates iso upload`](#lanista-templates-iso-upload) | Upload a local ISO to the Proxmox ISO storage (resumable, checksum-verified) |

## `lanista templates iso download`

Have Proxmox download an ISO from a URL into the ISO storage

```text
lanista templates iso download <url> [flags]
```

**Examples**

```bash
lanista templates iso download https://example.com/linux.iso --name linux.iso
```

**Options**

| Option | Meaning |
| --- | --- |
| `--checksum <text>` | expected checksum of the ISO (recommended) |
| `--checksum-algorithm <text>` | md5, sha1, sha224, sha256, sha384 or sha512 (default "sha256") |
| `--name <text>` | file name in the ISO storage (default: from the URL) |

## `lanista templates iso list`

List ISOs in the Proxmox ISO storage

```text
lanista templates iso list [flags]
```

**Examples**

```bash
lanista templates iso list
```

## `lanista templates iso rm`

Remove an ISO from the Proxmox ISO storage

```text
lanista templates iso rm <name.iso> [flags]
```

**Examples**

```bash
lanista templates iso rm linux.iso
```

## `lanista templates iso upload`

Upload a local ISO to the Proxmox ISO storage (resumable, checksum-verified)

```text
lanista templates iso upload <file.iso> [flags]
```

**Examples**

```bash
lanista templates iso upload ~/Downloads/Win11.iso
# Go on after the connection broke
lanista templates iso upload ~/Downloads/Win11.iso --resume
```

**Options**

| Option | Meaning |
| --- | --- |
| `--name <text>` | file name in the ISO storage (default: the local file name) |
| `--resume` | continue an interrupted upload |

## `lanista templates list`

List all templates

```text
lanista templates list [flags]
```

**Examples**

```bash
lanista templates list
```

## `lanista templates logs`

Get the latest packer logs

```text
lanista templates logs [flags]
```

**Examples**

```bash
# Watch a build
lanista templates logs -f
lanista templates logs --history
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--follow` | continuously poll the log and print new lines as they are written |
| `--history` | show log history entries |
| `--id <text>` | view a specific historical log entry by ID |
| `-t`, `--tail <number>` | number of lines of the log from the end to print |
| `-v`, `--verbose-packer` | print all lines from the packer log |

## `lanista templates rm`

Removes any built VM template for the given name as well as the template directory. Will not remove built-in template directories that ship with Lanista.

```text
lanista templates rm [flags]
```

**Examples**

```bash
lanista templates rm -n my-template
```

**Options**

| Option | Meaning |
| --- | --- |
| `-n`, `--name <text>` | the name of the template to remove |

Also: `remove`, `delete`

## `lanista templates status`

Show the templates currently being built by packer

```text
lanista templates status [flags]
```

**Examples**

```bash
lanista templates status
```

<!-- nav -->
---

← [lanista tailnet](tailnet.md) · [All pages](../../../README.md) · [lanista testing](testing.md) →
<!-- /nav -->
