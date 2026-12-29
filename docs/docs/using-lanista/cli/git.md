<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista git
<!-- /nav -->

# lanista git

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Git Server](../../infrastructure-operations/git.md)

A Git server (GitLab) for the whole Lanista server: repositories, merge requests, issues, wikis and packages. An admin deploys it once. Everybody then has an account with their Lanista login, and every group has a place to share.

| Command | What it does |
| --- | --- |
| [`lanista git deploy`](#lanista-git-deploy) | Deploy, update or repair the Git server (admin) |
| [`lanista git login`](#lanista-git-login) | Let git on this computer use your Lanista login |
| [`lanista git logs`](#lanista-git-logs) | Show the log of the last deploy (admin) |
| [`lanista git open`](#lanista-git-open) | Open the Git server in your browser |
| [`lanista git remove`](#lanista-git-remove) | Delete the Git server with all repositories (admin) |
| [`lanista git status`](#lanista-git-status) | Show whether the Git server runs, and where |
| [`lanista git sync`](#lanista-git-sync) | Update accounts and groups on the Git server now (admin) |
| [`lanista git update`](#lanista-git-update) | Install the newest security fixes of GitLab (admin) |

## `lanista git deploy`

Creates the VM ADMIN-git, or updates and repairs it when it is there already; the repositories stay. It needs 8 GB of RAM, 4 cores, and the template debian-13-x64-server-template. The first deploy takes about 5 to 10 minutes. During an update, the Git server does not answer for some minutes. It never installs an older GitLab than the one that is there. For security fixes that are newer than this Lanista, use lanista git update. People reach it at the name of the Lanista server, on port 8082 (git_port in config.yml). Shows the progress until it is done. The deploy goes on when you stop this command.

```text
lanista git deploy [flags]
```

**Examples**

```bash
lanista git deploy
lanista git deploy --address https://git.example.com
```

**Options**

| Option | Meaning |
| --- | --- |
| `--address <text>` | another address that people use, for example of a proxy in front of it |
| `--no-wait` | return at once instead of showing the progress |

## `lanista git login`

After this, git clone, git pull and git push work with the Git server without a password. It adds Lanista to your git settings, only for the address of the Git server. The API key stays where it is.

```text
lanista git login [flags]
```

**Examples**

```bash
lanista git login
# Remove it again
lanista git login --undo
```

**Options**

| Option | Meaning |
| --- | --- |
| `--undo` | remove Lanista from your git settings |

## `lanista git logs`

Show the log of the last deploy (admin)

```text
lanista git logs [flags]
```

**Examples**

```bash
lanista git logs
```

## `lanista git open`

It also prints the address. The address signs you in, so do not share it. It works once, for one minute.

```text
lanista git open [page] [flags]
```

**Examples**

```bash
lanista git open
lanista git open red-team/tools
```

## `lanista git remove`

Delete the Git server with all repositories (admin)

```text
lanista git remove [flags]
```

**Examples**

```bash
lanista git remove
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |

Also: `rm`

## `lanista git status`

Show whether the Git server runs, and where

```text
lanista git status [flags]
```

**Examples**

```bash
lanista git status
```

## `lanista git sync`

Lanista does this by itself every minute. Use it when a change does not show up.

```text
lanista git sync [flags]
```

**Examples**

```bash
lanista git sync
```

## `lanista git update`

GitLab closes security holes about twice a month. This installs the newest patch of the minor version that this Lanista knows, for example 19.6.5 in place of 19.6.4. New minor versions, such as 19.7, come with new versions of Lanista. lanista git status shows whether there is a newer patch. The repositories stay, but Lanista has no backup of them, and GitLab cannot go back to an older version. It does not answer for some minutes. Shows the progress until it is done. The update goes on when you stop this command.

```text
lanista git update [flags]
```

**Examples**

```bash
lanista git update
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-prompt` | skip the confirmation prompt |
| `--no-wait` | return at once instead of showing the progress |

<!-- nav -->
---

← [lanista exercise](exercise.md) · [All pages](../../../README.md) · [lanista golden](golden.md) →
<!-- /nav -->
