<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista completion
<!-- /nav -->

# lanista completion

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md)

Generate the autocompletion script for lanista for the specified shell. See each sub-command's help for details on how to use the generated script.

| Command | What it does |
| --- | --- |
| [`lanista completion bash`](#lanista-completion-bash) | Generate the autocompletion script for bash |
| [`lanista completion fish`](#lanista-completion-fish) | Generate the autocompletion script for fish |
| [`lanista completion powershell`](#lanista-completion-powershell) | Generate the autocompletion script for powershell |
| [`lanista completion zsh`](#lanista-completion-zsh) | Generate the autocompletion script for zsh |

## `lanista completion bash`

Generate the autocompletion script for the bash shell.

This script depends on the 'bash-completion' package. If it is not installed already, you can install it via your OS's package manager.

To load completions in your current shell session:

```text
source <(lanista completion bash)
```

To load completions for every new session, execute once:

**Linux:**

```text
lanista completion bash > /etc/bash_completion.d/lanista
```

**macOS:**

```text
lanista completion bash > $(brew --prefix)/etc/bash_completion.d/lanista
```

You will need to start a new shell for this setup to take effect.

```text
lanista completion bash
```

**Examples**

```bash
# For this terminal only
source <(lanista completion bash)
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-descriptions` | disable completion descriptions |

## `lanista completion fish`

Generate the autocompletion script for the fish shell.

To load completions in your current shell session:

```text
lanista completion fish | source
```

To load completions for every new session, execute once:

```text
lanista completion fish > ~/.config/fish/completions/lanista.fish
```

You will need to start a new shell for this setup to take effect.

```text
lanista completion fish [flags]
```

**Examples**

```bash
lanista completion fish > ~/.config/fish/completions/lanista.fish
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-descriptions` | disable completion descriptions |

## `lanista completion powershell`

Generate the autocompletion script for powershell.

To load completions in your current shell session:

```text
lanista completion powershell | Out-String | Invoke-Expression
```

To load completions for every new session, add the output of the above command to your powershell profile.

```text
lanista completion powershell [flags]
```

**Examples**

```bash
lanista completion powershell | Out-String | Invoke-Expression
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-descriptions` | disable completion descriptions |

## `lanista completion zsh`

Generate the autocompletion script for the zsh shell.

If shell completion is not already enabled in your environment you will need to enable it.  You can execute the following once:

```text
echo "autoload -U compinit; compinit" >> ~/.zshrc
```

To load completions in your current shell session:

```text
source <(lanista completion zsh)
```

To load completions for every new session, execute once:

**Linux:**

```text
lanista completion zsh > "${fpath[1]}/_lanista"
```

**macOS:**

```text
lanista completion zsh > $(brew --prefix)/share/zsh/site-functions/_lanista
```

You will need to start a new shell for this setup to take effect.

```text
lanista completion zsh [flags]
```

**Examples**

```bash
# For this terminal only
source <(lanista completion zsh)
```

**Options**

| Option | Meaning |
| --- | --- |
| `--no-descriptions` | disable completion descriptions |

<!-- nav -->
---

← [lanista cluster](cluster.md) · [All pages](../../../README.md) · [lanista config](config.md) →
<!-- /nav -->
