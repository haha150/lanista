---
title: "👏 Contributing Guide"
---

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

## License of contributions

Lanista is licensed under the [AGPL-3.0](https://github.com/haha150/lanista/blob/main/LICENSE). By contributing you
agree that your work is published under that license, and you confirm that you have the right to submit it.
Only submit code that is open source and compatible with that license.
