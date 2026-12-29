<!-- nav -->
[Docs](../../README.md) › [Developers](README.md) › Building from source
<!-- /nav -->

# Building from source

> [!CAUTION]
> The main branch is not guaranteed to be stable. For guaranteed stability, use the most recent release's tag:
>
> ```shell
> git clone https://github.com/haha150/lanista.git
> cd lanista
> git checkout "$(git tag -l 'v0.*' --sort=-v:refname | head -1)"
> ```

## What you need

A Linux machine (x86_64) with `git`, `make`, `curl`, `xz` and Python 3, and [Rust through rustup](https://rustup.rs). There is nothing else
to install: `make` gets the right Rust version, and puts a C compiler and linker for all platforms (zig) into `.tools/`.

```shell
curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
git clone https://github.com/haha150/lanista.git
cd lanista
```

## Server and client

```shell
make build
```

This makes `dist/lanista-server` and `dist/lanista`. Both are static programs that run on every x86_64 Linux. The server contains the
playbooks, the Packer files and the inventory program, but not the web UI. To add it:

```shell
make webui                             # needs Node 22 or newer, or Docker
make build-server TAGS=embedwebui
```

To install or update a server with your own build, copy `dist/lanista-server` to it and run it there: without options for a new installation,
with `--update` on a server that has Lanista.

## Client for other platforms

`make build-client-all` makes the client for Linux, macOS and Windows on one Linux machine, and `make release` makes all files of a release.

On macOS, `make build-client` uses the compiler of the machine (`xcode-select --install`). On Windows, use
`cargo build --release -p lanista-client`.

## While you change something

```shell
cargo run -p lanista-client -- --help
make lint-rust test-unit
```

The server contains the inventory program, so nothing of it compiles before that is there. The targets of `make` see to it; before you use
`cargo` directly, run `make build-inventory` once.

<!-- nav -->
---

← [Contributing Guide](contributing.md) · [All pages](../../README.md) · [Ansible Roles for Lanista](ansible-roles.md) →
<!-- /nav -->
