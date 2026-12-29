<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista source
<!-- /nav -->

# lanista source

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Sources](../sources.md)

Manage sources

| Command | What it does |
| --- | --- |
| [`lanista source add`](#lanista-source-add) | Register a source or manage what's installed from an existing one |
| [`lanista source list`](#lanista-source-list) | List registered sources, or show details for one |
| [`lanista source rm`](#lanista-source-rm) | Delete a source (its registration + blueprints; installed templates/roles stay) |
| [`lanista source set-url`](#lanista-source-set-url) | Repoint a git source's remote URL and/or tracked ref |
| [`lanista source sync`](#lanista-source-sync) | Re-pull a git source and refresh its catalog |
| [`lanista source update`](#lanista-source-update) | Replace an upload source's content |

Also: `sources`

## `lanista source add`

Register an external source of blueprints, or manage installs from a source you've already registered.

The positional argument is classified by shape:

```text
lanista source add community                     # GOAD and many templates — register + pick
lanista source add https://github.com/foo/bar    # git URL — register + pick
lanista source add ./source.tar.gz               # uploaded tarball/zip — register + pick
lanista source add goad                          # existing sourceID — open the picker
lanista source add -d ./local-source-dir         # local directory (must use -d)
```

Run without selection flags in a TTY to open the interactive picker. Pass --blueprints / --templates / --source-roles / --source-collections for a scripted install. Pass --all to install everything. To inspect a registered source's catalog without installing, use `lanista source list <sourceID> --catalog`.

```text
lanista source add <url | tarball | existing-sourceID> [flags]
```

**Examples**

```bash
# Choose from a list what to install
lanista source add community
lanista source add https://github.com/example/labs --ref main
# Without questions
lanista source add community --blueprints goad
```

**Options**

| Option | Meaning |
| --- | --- |
| `--id <text>` | explicit sourceID; overrides auto-derived slug |
| `--ref <text>` | git branch/tag/commit (git sources only) |
| `-d`, `--directory <text>` | treat the value as a local directory (required for directory uploads) |
| `--all` | install everything from the source |
| `--blueprints <a,b,…>` | blueprint IDs to install (Comma separated values) |
| `--templates <a,b,…>` | template names to install (Comma separated values) |
| `--source-roles <a,b,…>` | source role names to install (Comma separated values) |
| `--source-collections <a,b,…>` | source collection FQCNs to install (Comma separated values) |
| `--global` | admin only: install the source's roles and collections for all users |
| `--force` | force install: re-extract templates and source roles, and rerun ansible-galaxy with -f for galaxy roles and collections |
| `--no-deps` | skip installing blueprint galaxy role/collection dependencies; use only what's already on disk |

## `lanista source list`

List registered sources. With a sourceID, show that source's metadata; add --catalog to instead see what it ships (blueprints, templates, and ansible roles/collections) joined with the current install state.

```text
lanista source list [<sourceID>] [flags]
```

**Examples**

```bash
lanista source list
lanista source list community --catalog
```

**Options**

| Option | Meaning |
| --- | --- |
| `--catalog` | show the source's catalog (blueprints, templates, ansible) instead of its metadata; requires a sourceID |

Also: `ls`, `status`

## `lanista source rm`

Delete the source from Lanista. Drops the source record and the blueprints it provided.

Installed templates, roles, and collections are left on disk — templates live in your per-user packer dir, and roles/collections may be shared with ranges or other blueprints. To uninstall those, remove individual items with the templates/ansible commands (`lanista templates rm`, `lanista ansible role rm`, `lanista ansible collection rm`).

```text
lanista source rm <sourceID> [flags]
```

**Examples**

```bash
lanista source rm labs
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip confirmation prompt |

Also: `delete`, `del`

## `lanista source set-url`

Change where a git source pulls from. The old checkout is dropped and the next sync re-clones from the new remote.

```text
lanista source set-url <id> <git-url>             # repoint the remote
lanista source set-url <id> <git-url> --ref main  # repoint and switch the tracked ref
lanista source set-url <id> --ref v2              # just switch the tracked ref
```

```text
lanista source set-url <sourceID> [<git-url>] [flags]
```

**Examples**

```bash
lanista source set-url labs https://github.com/example/new-labs --ref main
```

**Options**

| Option | Meaning |
| --- | --- |
| `--ref <text>` | git branch/tag/commit to track |

## `lanista source sync`

Refresh the catalog view of a git source by re-pulling its working tree. Sync is read-only — it does NOT install, update, or remove any blueprints, templates, or roles. To apply upstream changes, re-run `lanista source add <sourceID>` to commit a fresh selection. Upload sources don't sync — push a new tarball with `lanista source update` instead.

```text
lanista source sync [<sourceID>] [flags]
```

**Examples**

```bash
lanista source sync community
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | force install: re-extract templates and source roles, and rerun ansible-galaxy with -f for galaxy roles and collections |
| `--global` | admin only: install the source's roles and collections for all users |

## `lanista source update`

Push new content to an existing upload-type source. The archive is extracted in place of the old content and everything this source has installed is re-applied against it. (For git sources, use 'source set-url' to repoint the remote or change the tracked ref.)

```text
lanista source update <id> ./new-source.tar.gz  # replace content with a tarball
lanista source update <id> -d ./source-dir      # tar a directory and replace
```

```text
lanista source update <sourceID> [<tarball>] [flags]
```

**Examples**

```bash
lanista source update labs ./labs.tar.gz
lanista source update labs -d ./labs
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--directory <text>` | tar a local directory and upload it as the new source content |
| `--global` | admin only: install the source's roles and collections for all users |
| `--force` | force install when the new archive triggers the inline reinstall |

<!-- nav -->
---

← [lanista snapshots](snapshots.md) · [All pages](../../../README.md) · [lanista tailnet](tailnet.md) →
<!-- /nav -->
