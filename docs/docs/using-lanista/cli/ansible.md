<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista ansible
<!-- /nav -->

# lanista ansible

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Roles](../roles.md)

Perform actions related to ansible roles and collections

| Command | What it does |
| --- | --- |
| [`lanista ansible collection`](#lanista-ansible-collection) | Perform actions related to ansible collections |
| [`lanista ansible role`](#lanista-ansible-role) | Perform actions related to ansible roles |

## `lanista ansible collection`

Perform actions related to ansible collections

| Command | What it does |
| --- | --- |
| [`lanista ansible collection add`](#lanista-ansible-collection-add) | Add an ansible collection to the lanista host |
| [`lanista ansible collection list`](#lanista-ansible-collection-list) | List available user Ansible collections on the Lanista host |
| [`lanista ansible collection rm`](#lanista-ansible-collection-rm) | Remove an ansible collection from the lanista host |

Also: `collections`

## `lanista ansible collection add`

Specify a collection name (to pull from galaxy.ansible.com), or a URL to a tar.gz collection artifact

```text
lanista ansible collection add <collection | url> [flags]
```

**Examples**

```bash
lanista ansible collection add community.docker --version 4.1.0
# From a file on the web, when Ansible Galaxy does not answer
lanista ansible collection add https://example.com/community-docker-4.1.0.tar.gz
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--force` | force the collection to be added |
| `-g`, `--global` | install the collection for all users |
| `--version <text>` | the collection version to install |

## `lanista ansible collection list`

Get the name and version of available ansible collections on the Lanista host installed by the user (default Ansible collections are not shown)

```text
lanista ansible collection list [flags]
```

**Examples**

```bash
lanista ansible collection list
```

## `lanista ansible collection rm`

Specify a collection FQCN (namespace.name) to remove from the lanista host. ansible-galaxy has no collection remove, so Lanista deletes the collection's directory.

```text
lanista ansible collection rm <collection> [flags]
```

**Examples**

```bash
lanista ansible collection rm community.docker
```

**Options**

| Option | Meaning |
| --- | --- |
| `-g`, `--global` | remove the collection installed for all users (admin only) |

Also: `remove`, `del`

## `lanista ansible role`

Perform actions related to ansible roles

| Command | What it does |
| --- | --- |
| [`lanista ansible role add`](#lanista-ansible-role-add) | Add an ansible role to the lanista host |
| [`lanista ansible role list`](#lanista-ansible-role-list) | List available Ansible roles on the Lanista host |
| [`lanista ansible role rm`](#lanista-ansible-role-rm) | Remove an ansible role from the lanista host |
| [`lanista ansible role scope`](#lanista-ansible-role-scope) | Move or copy roles between global and local scopes |

Also: `roles`

## `lanista ansible role add`

Specify a role name (to pull from galaxy.ansible.com), a URL, or a local path to a role directory

```text
lanista ansible role add <rolename | roleurl | -d directory> [flags]
```

**Examples**

```bash
# From Ansible Galaxy
lanista ansible role add geerlingguy.docker
# From Git: address, version, name
lanista ansible role add "git+https://github.com/geerlingguy/ansible-role-ntp.git,4.0.0,geerlingguy.ntp"
# A folder on this computer; --force replaces the role if it is there already
lanista ansible role add -d ./my_role --force
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--directory <text>` | the path to the local directory of the role to install |
| `-f`, `--force` | force the role to be added |
| `-g`, `--global` | install the role for all users |
| `--version <text>` | the role version to install |

## `lanista ansible role list`

Get the name and version of available ansible roles on the Lanista host

```text
lanista ansible role list [flags]
```

**Examples**

```bash
lanista ansible role list
```

Also: `status`, `get`

## `lanista ansible role rm`

Specify a role name to remove from the lanista host

```text
lanista ansible role rm <rolename> [flags]
```

**Examples**

```bash
lanista ansible role rm geerlingguy.docker
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--directory <text>` | the path to the local directory of the role to install |
| `-f`, `--force` | force the role to be added |
| `-g`, `--global` | install the role for all users |
| `--version <text>` | the role version to install |

Also: `remove`, `del`

## `lanista ansible role scope`

Move or copy one or more Ansible roles between global (all users) and local (current user) installation scopes. Provide scope as 'global' or 'local', followed by a comma-separated list of role names.

```text
lanista ansible role scope <global|local> <rolename>[,<rolename>,...] [flags]
```

**Examples**

```bash
# Give all users two of your roles, and keep your own copies
lanista ansible role scope global geerlingguy.docker,my_role --copy
```

**Options**

| Option | Meaning |
| --- | --- |
| `-c`, `--copy` | copy the role instead of moving it (keeps the source) |

<!-- nav -->
---

← [lanista alerts](alerts.md) · [All pages](../../../README.md) · [lanista antisandbox](antisandbox.md) →
<!-- /nav -->
