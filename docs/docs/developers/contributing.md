<!-- nav -->
[Docs](../../README.md) › [Developers](README.md) › Contributing Guide
<!-- /nav -->

# Contributing Guide

Thank you for helping. Bugs and ideas go to [GitHub Issues](https://github.com/haha150/lanista/issues);
report security problems privately through the repository's **Security** tab.

For a bug, include the steps to reproduce it and the output of the command with `--verbose`.

## Changes

1. Open an issue first if the change is large.
2. Make the change with a test. `make help` lists every command, and
   [test/README.md](https://github.com/haha150/lanista/blob/main/test/README.md) explains the test levels.
3. Run `make test`: it needs Rust (rustup), Python 3 and Docker, but no server.
4. Open a pull request against `main`.

`test/lab/local_vm.sh` starts a complete Lanista server in a VM on your own machine, to try a change for real.

## Change the docs

The docs are Markdown files, made to be read on GitHub. `docs/menu.json` lists the pages in their order.

- **Change a page:** edit it. The lines between `<!-- nav -->` marks are written by a program.
- **Add, move or rename a page:** change `docs/menu.json` too, then run `make docs`. It writes the menus and the links above and below each page.
- **Commands:** the [CLI reference](../using-lanista/cli.md) comes from the client. Every new command needs an example in
  `crates/lanista-client/src/examples.rs`; then run `make cli-docs`.
- **Check:** `make lint-docs` finds links, pictures and headings that don't exist, and `make test-docs` tries every command.

Link to other pages with their file, like `[Roles](../using-lanista/roles.md#add-a-role)`. For a box, start a quote with `> [!TIP]`, `> [!NOTE]` or `> [!WARNING]`.

## License of contributions

Lanista is licensed under the [AGPL-3.0](https://github.com/haha150/lanista/blob/main/LICENSE). By contributing you
agree that your work is published under that license, and you confirm that you have the right to submit it.
Only submit code that is open source and compatible with that license.

<!-- nav -->
---

← [Developers](README.md) · [All pages](../../README.md) · [Building from source](building-from-source.md) →
<!-- /nav -->
