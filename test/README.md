# Lanista tests

Everything runs through `make`. The levels below follow `PLAN.md` §4.

| Level | Command | Needs | What it checks |
|---|---|---|---|
| L0 | `make lint` | Rust (rustup), Python 3, internet on first run | rustfmt/clippy, licenses of the libraries, shellcheck, yamllint, Ansible syntax checks of the range playbooks, range configs against the JSON schema, `packer fmt`/`validate` + Autounattend rendering for every template in `templates/` |
| L1 | `make test-unit`, `make test-webui` | Rust, Node or Docker | Unit tests of every Rust crate, the helpers of the lab tests among them, and of the web UI |
| L1 | `make test-install-script`, `make test-docs` | Rust, Python 3 | `install.sh` against a fake release server; every `lanista` command in the docs exists |
| L2 | `make test-ansible [ROLE=suite]` | Docker | Ansible tasks in a privileged Debian container: converge, **idempotence**, verify, cleanup. `ANSIBLE=2.18` uses the older version |
| L2 | `make test-guacamole` | Docker | The sync with a real Guacamole: permissions, live and shared sessions |
| L3 | `make test-api` | A server | Access, quotas, exercises, blueprints and exit codes through the real CLI. No VMs |
| L4 | `make test-e2e [FEATURE=...] [PARALLEL=3]` | A server | Deploys small Linux ranges and checks the behaviour **from inside the VMs** |
| L2 | `make test-browser-local TAGS=embedwebui` | Docker, `make webui` | The web UI in Chromium, all tests that need no VMs. The server runs in the container of `test/parity`, with a pretend Proxmox |
| L4 | `make test-browser [DEPLOY=1]` | A server | The web UI in Chromium: every page, light and dark, phone, range builder; with `DEPLOY=1` also console, all screens, SSH in the browser and Guacamole (which it deploys and leaves there), with `DEPLOY=windows` remote desktop too |
| L4 | `make test-blueprints FEATURE=telemetry\|goad` | A server with 32 / 64 GB of RAM | Deploys the large Active Directory labs and checks them |
| L5 | `make test-install` | A clean Debian 12/13 | Full installation without questions, reboots included, and 12 checks |
| L6 | `make test-templates [TEMPLATE=name]` | A server | Builds templates, then checks a VM of each, and a domain made from them |

The server contains the Ansible collections and roles of `lanista-server/ansible/requirements.yml`. `make addons` gets them
(the build does it too), and `make check-addons` looks for newer versions. GitHub does that every week, and the job fails when
there is one.

`make test` runs L0–L2, which need no lab. `make tools` installs the local tooling (`.venv`, Packer 1.9.5 and the `haha150/proxmox` v1.2.4 plugin, the same versions the server uses).

## Layout

```
test/
  tools/        L0 scripts (schema validation, packer checks, ansible syntax), tool requirements
  fixtures/     range configs used by tests; files named invalid-* must be REJECTED by the schema
  install/      install.sh test (fake release server), test_client.sh: runs a released client on its own system
  fixtures/exercises/   exercises used by tests
  ansible/      L2 container image, runner, one directory per suite (converge/verify/cleanup)
  e2e/          the crate lanista-e2e: src/ has the harness (unit tested), tests/lab the suites for a real server (feature `e2e`).
  browser/      browser tests of the web UI
  lab/          lab host scripts: install test, seed VM management
```

## Which test covers what

Add a line here when you add a feature. "Inside" means that the check runs in the VMs, not only against the API.

| Feature | Test | Inside |
|---|---|---|
| Installation, reboots, services, never sleeps | `test/lab/test_install.sh`; L2 `keep-awake` | |
| `install.sh`, `lanista update` | `test/install/` | |
| Linux and Windows templates, editions, drivers, remote access | `TestTemplatesNonEval` | yes |
| Active Directory from our templates, joining a domain | `TestTemplatesADNonEval` | yes |
| Range config with commands, `range plan`, router size, power, console link, snapshots, delete | `TestE2EVMs` | yes |
| Firewall rules, testing mode, internet | `TestE2EBaseline` | yes |
| Ansible roles on VMs and the router | `TestE2ERouterRoles` | yes |
| The roles every server has: Docker, Tailscale | `TestAPISmoke`; `make test-unit` | |
| Routers with addresses of others (`check_router_addresses`) | `TestE2EAddresses`; unit tests | yes |
| Links between ranges | `TestE2ERangeLinks`; L2 `range-links` | yes |
| WireGuard in and out of a range | `TestE2EWireGuard`; L2 `wireguard-*` | yes |
| Tailnets run by Lanista, shared services | `TestE2ETailnet`; `make test-tailnet` | yes |
| Tailscale with your own key | `TestE2ETailscale` (needs a key); L2 `tailscale` | yes |
| SSH keys instead of passwords, Linux and Windows | `TestE2ECertAuthLinux`, `TestE2ECertAuthWindows`; L2 `cert-auth` | yes |
| Anti-sandbox on Windows, and back | `TestE2EAntiSandbox` | no |
| Golden ranges, also with a Windows domain | `TestE2EGolden`, `TestE2EGoldenDomain` | yes |
| Auto-shutdown | `TestE2EAutoShutdown` | |
| Users, groups, sharing, keys, admin port | `TestAPIAccess`, `TestAPIAdminPort` | |
| Several users at once, removing a user who is deploying | `TestE2EProvisioning` | |
| Quotas / exercises / blueprints | `TestAPIQuotas` / `TestAPIExercises` / `TestAPIBlueprints` | |
| Exit codes of the CLI | `TestAPIFailuresExitNonZero` | |
| Web UI | `test/browser/test_webui.py`; `make test-webui` | |
| Wazuh and Sysmon lab | `TestBlueprintTelemetry`; L2 `wazuh-agent` | yes |
| GOAD | `TestBlueprintGOAD` | yes |

Not covered: a Lanista server on an existing Proxmox, macOS VMs, sign-in with Google or GitHub.

## Writing a test for a real server

Every suite has a name for `FEATURE` and its own user, so it cannot disturb another one or your own ranges:

```rust
pub fn my_feature(t: &T) {
    let c = &test_user(t, &suite(t, "myfeature"), "E2EMINE"); // removed again at the end, with range and VMs
    let r = &deploy_fixture(t, c, "vm-single-linux.yml"); // waits, and shows the Ansible errors when it fails
    must(t, c, &["power", "shutdown", "-n", "all"]); // a CLI command that has to work
    must_fail(t, c, &["vm", "destroy", "nope"]); // one that has to be refused
    t.run("the hosts file", |t| {
        guest(t, c, r, "-e2e-a", "test -f /etc/hosts"); // a command in a VM; powershell() for Windows
    });
    run_probes(t, c, r, &[Probe::new("-e2e-a", "1.1.1.1", 443, true)]); // true: it must be reachable
}
```

Put it in a file in `test/e2e/tests/lab`, and its name (`TestE2EMyFeature`) in the list in `main.rs`. The name says which target runs
it: `TestAPI..`, `TestE2E..`, `TestBlueprint..` or `TestTemplates..`. `t.fatal` ends a test, `t.error` goes on, and what `t.cleanup` got
runs at the end, also after a failure or a panic, the last one first.

To run one suite without `make`, after `make build-client`:
`cargo test -p lanista-e2e --features e2e --test lab -- TestE2EVMs` (also `--list`, `--parallel 3`, `--timeout 8h`).

Test what must **not** work too: the blocked port, the other user, the wrong password.

## A lab on your own machine

`test/lab/local_vm.sh` starts a clean Debian VM with nested KVM inside a container, by default with its disk in RAM.
Any Linux machine with docker, nested virtualization and 16 GB of RAM can run the install test in about 10 minutes:

```bash
make build-server
test/lab/local_vm.sh up
test/lab/local_vm.sh install dist/lanista-server     # L5
test/lab/local_vm.sh down
```

It also fits a small Linux template and two tiny ranges. For Windows, give it memory and a disk:
`LAB_MEM=40g LAB_VM_MEM=32000 LAB_DISK_DIR=/data/lab test/lab/local_vm.sh up`.

## Tests on a real server (L3–L6)

You need a machine with 64 GB of RAM that may be erased, with a fresh Debian 13, and `root` reachable with your SSH key.
Its address must not appear in the repository.

```bash
export LANISTA_INSTALL_HOST=root@server LANISTA_HOST_SSH=root@server LANISTA_URL=https://server:8080
make test-install                                  # 10 minutes; reboots the machine twice
export LANISTA_API_KEY=...                         # of an admin, see "Create a user" in the docs
dist/lanista --url $LANISTA_URL templates build -n all -p 5
make test-api test-e2e test-browser DEPLOY=1
make test-templates                                # the templates that are built
make test-blueprints FEATURE=telemetry
make test-blueprints FEATURE=goad
```

The harness runs `qm guest exec` on the server over `LANISTA_HOST_SSH`. After a failure, `LANISTA_KEEP=1` keeps the user,
the range and the VMs, so you can look around; the next run removes them. Logs are in `test/out/`.

To start clean every time, make the server a VM on a Proxmox host with nested virtualization
(`options kvm_intel nested=1` or `kvm_amd nested=1`) and use snapshots:

```bash
test/lab/seed.sh snapshot <vmid>             # once, when the VM is in the state you want to return to
test/lab/seed.sh clone <vmid> 9100           # linked clone, started
ip=$(test/lab/seed.sh ip 9100)
test/lab/seed.sh destroy 9100
```

### Environment variables

| Variable | Meaning |
|---|---|
| `LANISTA_CLI` | Path to the `lanista` client (default: the one `make build-client` made) |
| `LANISTA_URL` | Server URL (`--url`) |
| `LANISTA_API_KEY` | API key of an admin; the suites create their own users |
| `LANISTA_HOST_SSH` | `root@<server>` for host commands (`qm`). Empty means run locally |
| `LANISTA_SUDO` | `1` to run local host commands with sudo |
| `LANISTA_KEEP` | `1` to keep users and ranges after tests |
| `LANISTA_REUSE` | `1` to go on with a user and range that `LANISTA_KEEP` or a stopped test left, instead of starting over. They are kept |
| `LANISTA_FEATURE` / `FEATURE` | Comma list of suites. L3: `access,quotas,exercises,blueprints`. L4: `addresses,provisioning,vms,baseline,routerroles,links,wireguard,tailnet,tailscale,certauth,certauth-windows,golden,golden-domain,autoshutdown,antisandbox`. Labs: `telemetry,goad`. L6: `templates,templates-ad` |
| `LANISTA_TEMPLATE` / `TEMPLATE` | Template(s) for L6, or `all` |
| `LANISTA_INSTALL_HOST` | `root@<ip>` of a clean Debian VM for L5 |
| `LANISTA_TAILSCALE_AUTHKEY` | Pre-authorized auth key for the `tailscale` suite (the suite skips without it) |
| `LANISTA_TAILSCALE_LOGIN_SERVER` | Headscale URL for the `tailscale` suite (empty = Tailscale SaaS) |

Without `LANISTA_API_KEY`, lab tests **skip** instead of failing, so the suites are safe to start anywhere. `cargo test --workspace`
does not even build them: they need the feature `e2e`.

## CI

- `.github/workflows/ci.yml` runs L0–L2 and builds release assets on every push and pull request.
- `.github/workflows/lab.yml` runs L3–L6 on a self-hosted runner labelled `lanista-lab`: nightly, weekly for templates, on manual dispatch, or when the `lab` label is added to a pull request from this repository. It never runs for fork pull requests.
- `.github/workflows/release.yml` builds and publishes the assets that `install.sh` downloads when a `v*` tag is pushed.

## A Proxmox cluster in VMs

`lab/cluster.sh` makes a cluster of three Proxmox nodes and a storage server (NFS) as VMs on one real Proxmox server with about
40 GB of free RAM. It is only for tests, and slower than a real cluster. Copy it to that server and run it as root:

```sh
bash cluster.sh up              # about 7 minutes; ends with the snapshot "clean"
bash cluster.sh ssh pve1        # a shell on a node
bash cluster.sh back clean      # all four VMs as they were in the beginning
bash cluster.sh down            # removes everything it made
```

A real cluster also has switches, network cards and processors of different kinds, which this does not show.
