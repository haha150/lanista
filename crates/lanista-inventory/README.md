# dynamic-inventory

An [Ansible dynamic inventory](https://docs.ansible.com/ansible/latest/inventory_guide/intro_dynamic_inventory.html) "script" (binary) that returns the VMs of a Proxmox cluster as an Ansible inventory, with Lanista-specific filtering and host-variable resolution.

The compiled program belongs at `lanista-server/ansible/range-management/dynamic-inventory` and is passed to `ansible-playbook -i ...` / `ansible-inventory -i ...` by the Lanista API.

## Building

```sh
cargo build --release -p lanista-inventory --target x86_64-unknown-linux-musl
```

This gives one static program without dependencies. It is embedded into the server, and Ansible starts it often, so it uses few libraries: rustls for TLS, and a YAML reader for the range config. HTTP and JSON are small modules of its own, because the usual libraries hide Proxmox's error messages (they are in the status line) and write numbers and escapes differently.

| File           | What is in it |
|----------------|---------------|
| `main.rs`      | Start, exit codes, output |
| `options.rs`   | Command line and `PROXMOX_*` variables |
| `range.rs`     | `LANISTA_*` variables, range config, choice of the IP address |
| `inventory.rs` | `--list` and `--host` |
| `proxmox.rs`   | The requests to Proxmox and what they answer |
| `http.rs`, `tls.rs`, `json.rs` | The layers below |

## Ansible contract

Ansible calls dynamic inventory scripts in two modes:

| Flag             | What Ansible expects                                                            | Implementation        |
|------------------|----------------------------------------------------------------------------------|-----------------------|
| `--list`         | JSON with `all`, `_meta.hostvars`, and one key per group. On Proxmox API errors this is an empty inventory object, never empty stdout. | `list` in `inventory.rs` |
| `--host <name>`  | JSON object of hostvars (`{}` if unknown, out of range, or not ready). Auth/config failures still print this object before exiting. | `host` in `inventory.rs` |

All hosts have the order in which Proxmox lists them. Hosts in groups come from pools in the order of the pool, then by name.

`--list` performs:

1. Pool lookup — in unfiltered mode, `GET /pools` then `GET /pools/{id}` for each pool; in range-filtered mode, only the requested pool plus `ADMIN` for admins. This populates visible pool-named groups and the set of VMIDs that may be returned.
2. `GET /cluster/resources?type=vm` — a single typed call for every qemu/lxc/openvz on the cluster.
3. For each VM that survives the range filter, in parallel (worker pool of 20):
   - `GET /nodes/{node}/{type}/{vmid}/config` — for the `description`/notes JSON and (for LXC) the `net0` line.
   - For running qemu VMs: `agent network-get-interfaces` and `agent os-info` via the QEMU guest agent.

`--host` applies the same visibility rules as `--list`, then looks only at that VM of the cluster-resources list so a single-host lookup avoids per-node inventory walks.

## Configuration

Proxmox credentials are resolved from CLI flags first, then environment variables.

| CLI flag                  | Env var                | Notes                                          |
|---------------------------|------------------------|------------------------------------------------|
| `--url`                   | `PROXMOX_URL`          | e.g. `https://10.0.0.1:8006`                   |
| `--username`              | `PROXMOX_USERNAME`     |                                                |
| `--password`              | `PROXMOX_PASSWORD`     | Used if no token/secret provided.              |
| `--token`                 | `PROXMOX_TOKEN`        | API token ID (`user@pve!tokenname`).           |
| `--secret`                | `PROXMOX_SECRET`       | API token secret.                              |
| `--trust-invalid-certs`   | `PROXMOX_INVALID_CERT` | Boolean value (`true`, `1`, or `yes`) disables TLS verification. |
| `--pretty`                |                        | Indent the JSON output.                        |

If a token+secret pair is present it is preferred; otherwise the script logs in with username+password.

Proxy variables (`HTTPS_PROXY`) are not used. There is no time limit for answers; without `--trust-invalid-certs`, connecting may take 30 seconds and the TLS handshake 10.

## Lanista integration

These environment variables are set by `lanista-api` before invoking ansible-playbook and are read by the inventory script:

| Variable                  | Meaning                                                                                  |
|---------------------------|------------------------------------------------------------------------------------------|
| `LANISTA_RANGE_ID`          | The pool ID for the calling user's range. Used both for filtering and `{{ range_id }}` template substitution. |
| `LANISTA_RANGE_NUMBER`      | Second octet for the range's 10.X.0.0/16 network. Used to compute the per-VM "config IP". |
| `LANISTA_USER_IS_ADMIN`     | When true, the `ADMIN` pool is also considered "in range" for filtering.                  |
| `LANISTA_RETURN_ALL_RANGES` | When true, the range filter is disabled and every VM on the cluster is returned.          |
| `LANISTA_RANGE_CONFIG`      | Path to the user's `range-config.yml`. Used to resolve per-VM IP and OS hints.            |

### Range filtering

When `LANISTA_RANGE_ID` is set and `LANISTA_RETURN_ALL_RANGES` is false, the inventory only returns VMs that belong to that pool (plus the `ADMIN` pool for admins), or whose name matches an entry in the caller's range config. The range-config match covers VMs that exist on the cluster but are not in the pool yet (just-cloned). Anything else is skipped before the per-VM config/agent calls — this both prevents leakage and keeps the call count bounded.

The requested `LANISTA_RANGE_ID` is always emitted as a group, even when the pool is missing or empty, so playbooks can target it without conditional logic.

### IP resolution (`Range::choose_address`)

For running qemu VMs, the guest agent typically reports several IPs. Addresses that a VM of the range cannot have (all but `10.<range number>.0.0/16` and `192.0.2.0/24`) are ignored, so that a VM cannot lead Ansible to another machine. In a list of all ranges, this only applies to the VMs of the requested range. From the rest, the script picks `ansible_host` in this priority:

1. The "config IP" computed from `LANISTA_RANGE_NUMBER` + the VM's `vlan` + `ip_last_octet` in the range config — if the guest agent actually reports it.
2. Any address inside `192.0.2.0/24` (Lanista's WireGuard client range).
3. The first non-loopback / non-link-local / non-`172.16.0.0/12` address (skipping the Docker default network).
4. If the VM's range-config entry has `force_ip: true` and nothing usable was reported, fall back to the config IP anyway.

For LXC containers, `ansible_host` is parsed out of the `ip=` field in the container's `net0` line, since LXCs don't run a guest agent. The same limits apply.

### OS detection

For running QEMU VMs, `proxmox_os_id` comes from the guest agent's `os-info` call. `mswindows` is normalized to `windows`; macOS identifiers `macos` and `osx` retain their matching inventory groups.

What a guest says is reduced to plain text (letters, digits and ` ._-+()/:,`), so that it cannot contain a template. An OS identifier with anything but ASCII letters, digits and `._-` counts as none.

If the agent is unreachable or returns no OS identifier, the script falls back to the range-config OS key: `windows` accepts its documented mapping form (and the legacy boolean form), `linux` accepts a boolean or mapping, and `macos` is boolean. A configured mapping marks that OS as enabled. Setting `macos: true` selects the `macos` group even when the VM name has no macOS hint. Only when neither the agent nor the config identifies the OS does a VM name containing `macos` act as a last-resort hint.

### Notes-based groups and hostvars

The Proxmox VM `description` field is parsed as JSON and merged into the VM's hostvars. A `groups` key whose value is an array adds the host to each named group. Single-quoted JSON is tolerated (matches the old Python script's fallback).

Everybody who can edit the VM can write its notes, so some things are left out: variables whose names start with `ansible_`, `proxmox_`, `lanista_` (or the prefix of community roles), `range_`, `router_` or `office_`, variables that contain a template (`{{`, `{%` or `{#`), and groups named `all`, `ungrouped`, `localhost`, `_meta` or like a host. VMs named `localhost`, `127.0.0.1` or `::1` are not listed.

## Groups emitted

For each VM that survives filtering and is not a template:

- One group per visible pool the VM is in. In range-filtered mode, only the requested range pool is emitted, plus the `ADMIN` pool for admins.
- `running` — qemu/lxc VMs whose `proxmox_status == "running"`.
- One group per resolved `proxmox_os_id` (e.g. `windows`, `linux`, `macos`).
- One group per entry in the VM's notes `groups` array.

Templates are excluded from `all` and from every group.

## Testing

```sh
cargo test -p lanista-inventory
```

`src/inventory/tests.rs` runs `--list` and `--host` against a pretend Proxmox. The other tests are next to their code.
