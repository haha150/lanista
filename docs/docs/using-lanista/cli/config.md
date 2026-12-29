<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista config
<!-- /nav -->

# lanista config

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Use the CLI locally](../../quick-start/using-cli-locally.md)

The settings of this client on this computer: where the server is, and how to reach it. They are in the file .config/lanista/config.yml in your home directory. Without a subcommand: show them.

```text
url     address of the Lanista server
proxy   address of an HTTP proxy
verify  true: check the HTTPS certificate of the server
api_key your API key, for computers without a keyring. It is only sent to the server in the same file
```

Flags like --url win over the environment (LANISTA_URL and so on), and that over the file. The config of a range is something else: lanista range config

| Command | What it does |
| --- | --- |
| [`lanista config set`](#lanista-config-set) | Change a setting |
| [`lanista config unset`](#lanista-config-unset) | Remove a setting, so that its default counts |

```text
lanista config [flags]
```

**Examples**

```bash
lanista config
```

## `lanista config set`

Change a setting: url, proxy, verify or api_key. Makes the file when there is none, and leaves everything else in it as it is. An address of a server without https:// and port gets https:// and port 8080; a full address stays as you write it.

Leave out the value of api_key to be asked for it, so that it is not in the history of your shell. The key is not encrypted in the file, but only you can read it. `lanista apikey` saves it in the keyring of your system instead.

```text
lanista config set <name> [value] [flags]
```

**Examples**

```bash
lanista config set url 203.0.113.5
lanista config set url https://lanista.example.com:8080
lanista config set verify true
lanista config set api_key
```

## `lanista config unset`

Remove a setting, so that its default counts

```text
lanista config unset <name> [flags]
```

**Examples**

```bash
lanista config unset proxy
```

<!-- nav -->
---

← [lanista completion](completion.md) · [All pages](../../../README.md) · [lanista connect](connect.md) →
<!-- /nav -->
