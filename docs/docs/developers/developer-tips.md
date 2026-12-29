<!-- nav -->
[Docs](../../README.md) › [Developers](README.md) › Developer Tips and Tricks
<!-- /nav -->

# Developer Tips and Tricks

## Try a change

```shell-session
make help                                          # every command
make test                                          # all tests that need no server
make build-inventory build-server build-client     # the programs, in dist/
test/lab/local_vm.sh up                            # a server in a VM on this machine (docker, KVM, 16 GB RAM)
test/lab/local_vm.sh install dist/lanista-server
```

On an existing server, `lanista-server --update` installs the version you built.

## DEBUG logging

Lanista logs at the INFO level by default, but you can get DEBUG logging by setting an environment variable.

To set one:

```shell-session
# On the server, as root
systemctl set-environment LANISTA_DEBUG=1
systemctl restart lanista lanista-admin
```

The following environment variable can be used to enable DEBUG level logging:

- `LANISTA_DEBUG` can be set to `1` to enable debug logging from the backend

To unset the variables, use

```shell-session
# On the server, as root
systemctl unset-environment LANISTA_DEBUG
systemctl restart lanista lanista-admin
```

## Ansible variables

These variables are set/unset the same way as Lanista DEBUG variables

- `LANISTA_SECRET_*` variables are injected into the environment for Ansible
- `LANISTA_ANSIBLE_BINARY` can be used to overwrite the default `ansible-playbook` binary (if you are using your own in a venv)

<!-- nav -->
---

← [Ansible Roles for Lanista](ansible-roles.md) · [All pages](../../README.md)
<!-- /nav -->
