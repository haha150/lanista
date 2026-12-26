# Lanista: plan and status

Lanista (https://github.com/haha150/lanista) is an open-source (AGPL-3.0) system for building cyber ranges, where
**every feature, the installer and every Packer template can be tested easily and repeatably**.

It started from an existing AGPL-3.0 project. This plan calls that project **upstream** and the code that came from it
**inherited code**.

Status legend: ⬜ not started · 🟨 in progress · ✅ done · ⏸ deferred

---

## Table of contents

1. [Goals, non-goals, decisions](#1-goals-non-goals-decisions)
2. [How Lanista is built](#2-how-lanista-is-built)
3. [Repository](#3-repository)
4. [Testability strategy (applies to every phase)](#4-testability-strategy-applies-to-every-phase)
5. [Phases](#5-phases)
6. [Taking fixes from upstream](#6-taking-fixes-from-upstream)
7. [Risks and open questions](#7-risks-and-open-questions)
8. [Status tracker](#8-status-tracker)
9. [Appendix: where things are](#9-appendix-where-things-are)
10. [Replacing inherited code step by step](#10-replacing-inherited-code-step-by-step)

---

## 1. Goals, non-goals, decisions

### Goals
- **No paid features.** Everything is in the open repo. There's no license key, no entitlement checks, no closed plugin.
- **Our priority features:**
  1. Windows templates from **non-evaluation media** (Windows 11 Pro, Server Standard/Datacenter, …).
  2. **Tailscale integration** (reach range networks from our tailnet).
  3. **Range-to-range communication** (controlled links between ranges).
  4. After those: quotas, auto-shutdown, outbound/inbound WireGuard per range, SSH-key provisioning, roles on the
     router (with `role_vars`), and a web UI.
- **Testability first.** A feature isn't done until it has automated tests at the right levels (see §4) and can be checked with one command.
- **Replace inherited code step by step** (§10), and still take useful upstream fixes (§6).

### Non-goals / explicitly out of scope
- ❌ **Windows licensing / KMS** (`/kms/*`). Removed by decision. Templates take an optional product key (see Phase 1), and that's it.
- ⏸ **Custom QEMU/OVMF builds for anti-sandbox**: high effort, and somebody has to keep them up to date. The rest of anti-sandbox is done, see section 8.
- ⏸ **macOS.** Paused on 2026-12-22 (not a priority). The code that exists stays (SSH-key bootstrap for macOS guests), untested; no new macOS work and no macOS lab checks.
- ❌ Copying closed or paid code or role content from anyone. We write our own versions.
- ❌ A private role catalog. We use or write open roles (`source/`).
- ❌ The upstream brand. Only the Lanista name is used; the AGPL notices and copyright stay (license).

### Decisions so far
| # | Decision | Why |
|---|---|---|
| D1 | Start from existing code, don't rewrite at once | ~45k lines of Go plus ~8k lines of Ansible that already work. AGPL allows it and we're open source anyway. |
| D2 | Lanista is AGPL-3.0 | The license requires it. Fine for us. |
| D3 | No licensing/KMS feature | User decision. |
| D4 | Non-eval Windows templates that download from Microsoft only | Avoids eval expiry. Nothing is activated; a product key or your own ISO is optional. |
| D5 | ~~Don't edit inherited files until approved~~ | Done: that rule only applied before the first rebrand. |
| D6 | **Use the Lanista name everywhere**, internal names included (paths, services, config keys, variables, modules). Replaces the earlier decision to rename only what users see | One brand. Existing servers are moved by the update, and names from before v0.3.0 are still understood where it matters (range configs, community roles). |

---

## 2. How Lanista is built

| Component | Path | What it does |
|---|---|---|
| Server / installer | `crates/lanista-server`, `lanista-server/` | One Rust program. On first run it installs Proxmox on Debian 12/13 through 3 Ansible stages, writes `/opt/lanista/config.yml`, then serves the API. It embeds `ansible/` and `packer/`. |
| API | `crates/lanista-api` | SQLite. Users, ranges, templates, testing mode, snapshots, blueprints, sources, groups, SDN/cluster, WireGuard. It runs as two systemd units: `lanista` (:8080, non-root) and `lanista-admin` (:8081, root, localhost). |
| CLI | `crates/lanista-client` | `lanista …`. All commands support `--json`. |
| Inventory | `crates/lanista-inventory` | An Ansible dynamic inventory built from Proxmox. |
| Range engine | `lanista-server/ansible/range-management/lanista.yml` | Deploys the router VM per range, VLANs, firewall, VMs, AD, and user roles. Invoked by the API through `ansible-playbook`. |
| Templates | `lanista-server/packer/*`, `templates/*`, plus templates from sources | Packer HCL using our Proxmox plugin (`haha150/packer-plugin-proxmox`). The server passes the Proxmox-related variables; users add their own with `--var`. |
| Docs | `docs/` | Docusaurus. Embedded in the server binary. |
| Web UI | `webui/` | React SPA, embedded in the server binary with the `embedwebui` build tag. |
| CI | `.github/workflows/` | Hosted lint, unit and role tests, release builds, and lab tests on a self-hosted runner (§4.4). |

---

## 3. Repository

### 3.1 Layout
```
lanista/
  lanista-server/   lanista-api/   lanista-client/   dynamic-inventory/
  webui/                      # web UI
  docs/                       # documentation site
  templates/                  # our Packer templates
  source/                     # our blueprints and roles, usable with `lanista source add`
  test/                       # all test tooling (see §4)
    e2e/                      # end-to-end harness and suites
    fixtures/ranges/          # range configs used by tests
    lab/                      # nested lab server, install and template tests
  Makefile                    # single entry point: make test-unit, make test-e2e, ...
```

### 3.2 Rules for changes
- Put new behaviour in **new files** where that is practical. Hooks in inherited files are marked `// lanista-ext:`, so `git grep 'lanista-ext'` lists every place to re-check when a fix from upstream is merged.
- Keep config keys **additive** (new keys under `router.tailscale`, `range_links`, …) and add them to the JSON schema `ansible/user-files/range-config.jsonschema`.

### 3.3 Templates as a "source"
The server has a source mechanism (`lanista source add <git url>`). Our templates (and blueprints and roles) can move to a **separate repo `lanista-source`** with that layout, so that they are versioned and tested on their own (template CI, §4.6). For now they are in `templates/` and `source/`.

### 3.4 The Lanista name (Phase 0)

Done, in two steps:
- [x] Everything users see: command line client, installer, server messages, docs, build and release names (`lanista`, `lanista-server`), `install.sh` from GitHub Releases, logo and favicon, `NOTICE` and `README.md`.
- [x] Internal names (D7): `/opt/lanista`, the services `lanista` and `lanista-admin`, the `lanista` system user, `lanista-install-status`, the `lanista:` range-config key, config keys, API paths, Go module names, Ansible variables, `LANISTA_*` environment variables, the keyring service, `~/.config/lanista`, the SDN VNet `lannat`, and the docs `baseUrl` `/lanista/`.

Names of other people's roles and repositories are not ours to change: they keep their own names.

---

## 4. Testability strategy (applies to every phase)

**Principle:** each layer of the system gets a test level that is as cheap as possible. Fast levels run on every commit; slow levels (real VMs) run per merge request on demand, and nightly. Every level is runnable locally with **one `make` target** and in CI with the same command.

### 4.1 Test levels (the pyramid)

| Level | What | Tooling | Runs on | Time | When |
|---|---|---|---|---|---|
| **L0 Static** | Lint/format/validate everything | `rustfmt`, `clippy`, `ansible-lint`, `yamllint`, `shellcheck`, `packer fmt -check`, `packer validate` (dummy vars), JSON-schema validation of every fixture range config | Any machine / hosted CI | < 2 min | Every commit (pre-commit hook + CI) |
| **L1 Unit** | Logic: config parsing, quota math, link permission model, rule generation | `cargo test`, **golden files** for generated artifacts (iptables rules, router configs, Tailscale flags, WireGuard configs) | Any machine / hosted CI | < 5 min | Every commit |
| **L2 Ansible role tests** | Router tasks (iptables, Tailscale install, WireGuard, range links) against a Debian container/VM | **Molecule** (Podman/Docker driver for Debian 12/13; **delegated/Proxmox driver** where real networking is needed) + `testinfra`/`goss` assertions | Hosted CI (containers) or lab host | 5–15 min | Every MR touching `ansible/` |
| **L3 API integration** | The real server binary against a real Proxmox, but with cheap fixtures (tiny Linux VMs, no Windows) | e2e harness `test/e2e` (calls the API + CLI `--json`) | Lab host, from snapshot seed | 10–30 min | Per MR (on demand) + nightly |
| **L4 End-to-end features** | Deploy fixture ranges, then assert behaviour **from inside the VMs** (connectivity matrices, internet blocked in testing mode, Tailscale reachability, range-link allow/deny) | `test/e2e` + `lanista range`/`testing` CLI + probes run in guests (Ansible ad-hoc / guest agent `exec`) | Lab host | 30–90 min | Nightly + before release |
| **L5 Install tests** | Fresh Debian 12/13 → full install → services healthy → API works; existing-Proxmox path; **upgrade** from previous release | Seeded Debian VM + non-interactive install (`lanista-server` auto-config) + `lanista-install-status` polling + smoke suite | Lab host | 30–60 min | Nightly + before release |
| **L6 Template tests** | Build each Packer template, then **verify the image** (boots, WinRM/SSH, edition, not eval, guest agent, Ansible ping) | `packer build` through the API + post-build verifier (§4.6) | Lab host | 1–3 h (Windows) | Nightly/weekly rotation + when a template changes |

### 4.2 One command per level
```bash
make lint            # L0
make test-unit       # L1
make test-ansible    # L2 (molecule, containers)
make test-api        # L3 (needs LAB_HOST / checked-out test VM)
make test-e2e        # L4 (needs lab; FEATURE=tailscale|range-links|... to run a subset)
make test-install    # L5
make test-templates  # L6 (TEMPLATE=win11-25h2-x64-pro to build/verify one)
make test-all        # everything, in order, fail fast
```
Every test prints a clear PASS/FAIL summary and writes **JUnit XML + logs** to `test/out/` so CI can show the results.

### 4.3 Lab environment (needed from Phase 0)
- **One physical "lab host"** running Proxmox VE: ≥ 64 GB RAM recommended (32 GB minimum), fast NVMe, nested virtualization enabled (`kvm_intel nested=1` / `kvm_amd nested=1`).
- Test servers run **as nested VMs** on the lab host, so each test gets a disposable server.
- **Snapshot seeds**:

  | Seed | State | Used by |
  |---|---|---|
  | `seed-debian` | Clean Debian 13 + SSH key | L5 install |
  | `seed-installed` | Our build installed, admin user created | L3 |
  | `seed-templates` | + debian/kali + test templates built | L3/L4 |
  | `seed-range` | + a small fixture range deployed | L4 fast path |

  A test **linked-clones** a seed, runs, and **destroys the clone on success / keeps it on failure** for debugging. Seeds are rebuilt by a nightly job, so they track `main`.
- A tiny **"fixture" Linux template** (Debian minimal, 1 vCPU / 512 MB) so most L3/L4 tests never need Windows.
- Developer inner loop: `test/lab/local_vm.sh` starts a complete server in a VM on your own machine; then `make test-e2e FEATURE=...`.

### 4.4 CI layout
- **Hosted runners** (GitHub Actions or GitLab shared): L0, L1, L2 (containers) on every push.
- **Self-hosted runner on the lab host**: L3–L6. Triggered by an MR label or manually (`/test e2e`), plus a **nightly** full run and a **weekly** full template rebuild.
- Concurrency limited to what the lab host can hold (e.g. 2 nested Lanista VMs at once). Jobs claim seeds or clones with a lock.
- Artifacts: JUnit, Ansible logs (`lanista range logs`), Packer logs, and on failure a `lanista diagnostics`-style bundle.

### 4.5 E2E harness design (`test/e2e`)
- Written in Rust: the crate `lanista-e2e` (feature `e2e`), with its own test runner.
- Fixtures: `test/fixtures/ranges/*.yml`, one per scenario. Each one is validated at L0 against the JSON schema.
- Helpers:
  - `DeployRange(cfg)`: waits for status, collects logs on failure.
  - `Exec(vm, cmd)`: through the QEMU guest agent or SSH/WinRM via the router.
  - `AssertReachable(from, to, port)` / `AssertBlocked(...)`: connectivity checks using `nc`/`Test-NetConnection`.
  - `WithTestingMode(...)`: enter/exit testing mode around a check.
- **Connectivity matrix tests**: a table of (source VM, destination, port, expected) → run all → report a diff table. Used by the network, testing-mode, Tailscale and range-link features.
- Idempotency checks: deploy **twice**; the second run must report no changes in the tagged steps that matter.
- Cleanup is always attempted (`t.Cleanup`), unless `KEEP=1` is set for debugging.

### 4.6 Template test design (L6)
For each template in `templates/*`:
1. **Static (L0):** `packer fmt -check`, `packer validate` with the server-provided vars stubbed out, XML well-formedness check of the rendered `Autounattend.xml` (render the `.pkrtpl` with test values).
2. **Build:** `lanista templates build -n <template>`. Watch the logs with a timeout; fail on a Packer error.
3. **Verify:** clone the resulting template into a throwaway VM in a verification range, then assert:
   - boots, gets DHCP, guest agent responds;
   - **Windows:** WinRM over HTTPS works with `localuser:password`;
     `(Get-CimInstance Win32_OperatingSystem).Caption` matches the expected edition (e.g. `Windows 11 Pro`);
     **not eval**: `Get-CimInstance SoftwareLicensingProduct` shows no `Eval` channel and `slmgr /dli` doesn't say "Timebased";
     RDP enabled; virtio drivers present; hibernate off;
   - **Linux:** SSH, python3, sudo, DHCP;
   - `ansible -m ping` / `win_ping` through the Lanista inventory;
   - can join a domain (Windows client templates) via a tiny fixture AD range (weekly only, it's slow).
4. Record build time and image size, so regressions are visible.

### 4.7 Definition of Done (every feature)
- [ ] Range-config schema updated + example fixture added + L0 schema check passes
- [ ] Unit tests (L1) for logic, golden files for any generated config/rules
- [ ] Ansible tasks covered by Molecule (L2), if they run on the router or Linux hosts
- [ ] E2E scenario (L4) that proves the behaviour **from inside the range**, including the negative case (what must be blocked stays blocked)
- [ ] Testing-mode interaction tested (doesn't leak internet, still works or is cleanly disabled)
- [ ] Redeploy and removal tested (turning the feature off cleans up)
- [ ] Docs page + CLI `--help` + `--json` output
- [ ] All `lanista-ext` touch points listed in the PR description

---

## 5. Phases

Each phase ends with **exit criteria**. Don't start the next phase until they pass in CI.

### Phase 0 — Foundations 🟨
**Goal:** Lanista builds, installs and passes its tests on our lab, with the test harness skeleton in place.

1. Pick the project name; create the public repo with the inherited history.
2. Use the Lanista name (§3.4). Add a NOTICE. Make `install.sh` point at our releases.
3. Build from source locally: `go.work` workspace, `dynamic-inventory` first (it's embedded), then `lanista-server` and `lanista-client`, then docs. Write it down as `make build`.
4. Set up the lab host (§4.3): Proxmox, nested virtualization, runner, storage for ISOs.
5. Create the seed VMs.
6. Test skeleton: `Makefile` targets, `test/` tree, L0 linters, existing 12 Go `_test.go` files running as L1, an empty `test/e2e` with one smoke test (`whoami`, `templates list`, deploy the fixture range, destroy).
7. **Baseline E2E of the inherited features** (before we change anything): install, template build (debian + one Windows), range deploy, testing mode on/off, snapshots, user add/remove. These become the regression suite.
8. CI: hosted L0/L1; self-hosted L3–L5 runner; nightly schedule.

**Exit criteria:** `make test-install` and `make test-e2e` pass on a fresh clone; nightly runs green for 3 nights in a row.

### Phase 1 — Non-evaluation Windows templates 🟨
**Goal:** Windows templates installed from our own retail/volume ISOs (Pro, Server Standard/Datacenter), with verified editions.

Tasks (see the tracker for the state of each):
1. Windows 11 Pro, Windows 10 Pro 22H2, Windows Server 2022 and 2025 Standard and Datacenter (Desktop Experience), all with the same parameters (ISO / edition / key). Optional later: Windows 11 Pro without Defender, Server 2019 Standard.
2. One `Autounattend` template per family (client and server), generated by `templates/_generator`.
3. **Per-build variables without editing files:** `lanista templates build -n X --var iso_file=... --var product_key=...`.
4. ISO helpers: `lanista templates iso upload <file>` and `lanista templates iso list`, so nobody needs the Proxmox UI.
5. ⬜ Put the templates in the `lanista-source` repo (§3.3) with their own template CI.
6. ⬜ Make sure range features work with the new templates: AD primary DC on Server Standard, member Win11 Pro join, Office/Chocolatey roles.

**Tests:** L0 (fmt/validate/XML render for every template), L6 (build + verify edition and "not eval"), L4 (fixture AD range: Server 2022 Std DC + Win11 Pro member, domain join works).

**Exit criteria:** each new template builds and passes verification on the lab; the AD fixture range deploys with only non-eval templates.

### Phase 2 — Remove license checks ✅
**Goal:** every feature is always available, with no license code paths left.

1. Removed the license and entitlement system: the license server, the license prompt in the installer, and the closed-plugin download. `GET /license` stays for old clients and always answers "active".
2. Removed the Ansible `assert`s on entitlements. **Roles on the router** work, with `role_vars` and `depends_on`.
3. Quotas are always enforced (the management handlers came in Phase 6).
4. Removed the `/kms/*` and `/antisandbox/*` routes and the `kms`/`antisandbox` client commands (out of scope then; anti-sandbox came back later as our own code).
5. Removed the private role catalog. `/ansible/subscription-roles` stays for old clients and is always empty.

**Tests:** L1 (no code path checks a license), L4 (router roles + `role_vars` deploy on a fixture range; deploy still works with no license key configured).

**Exit criteria:** `make lint-no-paywall` passes; router-roles E2E green.

### Phase 3 — Tailscale integration ✅
**Goal:** reach a range's networks from our tailnet, safely, in a declarative way.

**Design (to confirm in a short design note before coding):**
```yaml
router:
  tailscale:
    enabled: true
    auth_key: "{{ vault/secret }}"     # tskey-auth-... (ephemeral, pre-authorized, tagged)
    login_server: ""                   # optional: self-hosted Headscale URL
    hostname: "{{ range_id }}-router"
    advertise_vlans: [10, 20]          # default: all range VLANs -> 10.<range#>.<vlan>.0/24
    advertise_tags: ["tag:range"]
    accept_routes: false
    exit_node: false                   # optional: route range egress via Tailscale exit node
```
- The router VM runs `tailscaled` as a **subnet router**, advertising the selected VLAN subnets. The existing router firewall still controls traffic between VLANs; we add explicit rules for `tailscale0` → VLANs.
- **Secrets:** the auth key is stored encrypted (PocketBase already has DB encryption via `database_encryption_key`) and never written to logs (`no_log: true`).
- **Testing mode:** the router needs outbound access to the Tailscale control plane and DERP relays while the VMs stay blocked. Implement it as a narrow allow-list on the router (Tailscale/Headscale endpoints only) for the router's own traffic, never for VLAN traffic. This interaction is the biggest risk, so it gets its own E2E test.
- Cluster/SDN mode: verify it works when the router lives on a different node.
- CLI: `lanista range tailscale status` (shows peer state and advertised routes), `lanista range tailscale up|down`.
- Optional, later: Tailscale on the **Lanista host** itself, so users can reach the API/WireGuard through the tailnet.

**Tests:**
- L1: generation of `tailscale up` flags and router firewall rules (golden files), schema validation.
- L2: Molecule on Debian. The role installs a pinned version, is idempotent, applies `--advertise-routes` correctly (mock control server, or check flag rendering only).
- L4 (needs a test tailnet or a **Headscale container on the lab host**, which is recommended because it's free, self-contained and needs no external account):
  1. Deploy a range with Tailscale enabled → the router shows up as a node with the routes approved.
  2. From a "tailnet client" container: reach `10.<r>.10.x:22` ✅, and an un-advertised VLAN ❌.
  3. Enter testing mode → the tailnet still reaches the VMs ✅, the VMs still can't reach the internet ❌.
  4. Disable Tailscale and redeploy → the node is logged out and its routes are removed.

**Exit criteria:** all 4 E2E checks green against Headscale; one manual check against real Tailscale SaaS documented.

### Phase 4 — Range-to-range communication ✅
**Goal:** controlled, explicit connectivity between two ranges (same user or different users).

**Design:**
- Every range router already sits on the shared host bridge at `192.0.2.(100+range#)`, with range subnets `10.<range#>.<vlan>.0/24`. A link adds:
  - on router A: a route to `10.<B>.0.0/16` via B's router IP, plus FORWARD rules limited to the link's allowed VLANs/ports;
  - the mirror image on router B;
  - on the Lanista host: allow forwarding between the two router IPs only (the default stays deny).
- **Link object** (new PocketBase collection `range_links`): `range_a`, `range_b`, `rules[]` (vlan_src, vlan_dst, protocol, ports, action, like the existing `network.rules` format), `status`, `approved_by_a`, `approved_by_b`.
- **Permission model:** creating a link needs access to both ranges, or an approval from the owner of the other range; admins can force it. Range sharing/groups already exist, so we reuse `range_access.go`.
- **Testing mode:** a linked range in testing mode stays reachable from its peer only if the link says `allow_in_testing: true`; the default is false.
- Cluster/SDN mode: the routes go over the `lannat` VNet; validate across nodes.
- CLI:
  - `lanista range link add --to <rangeID> --rule ...`
  - `lanista range link list|approve|remove`
  - `lanista range link test` (runs the connectivity matrix live).
- Applying a link runs a **tagged, router-only Ansible play**, so it doesn't redeploy VMs. Removal fully reverts.

**Tests:**
- L1: permission model (table tests), rule generation (golden iptables), overlap/conflict detection (two ranges with the same number can't happen, a VLAN that doesn't exist, …).
- L2: Molecule for the router link tasks: idempotent; removal leaves no rules behind.
- L4 (two fixture ranges with tiny Linux VMs):
  1. No link → A↔B blocked ❌.
  2. Link with rule `A:10 → B:20 tcp/22` → allowed ✅; `A:10 → B:20 tcp/80` ❌; `B → A` ❌.
  3. Bidirectional link → both directions ✅.
  4. Third range C is never reachable ❌.
  5. Testing mode on A with `allow_in_testing: false` → link blocked; internet still blocked.
  6. Remove the link → back to the state in step 1; the router rules diff is empty.
  7. Permission: user without access to B can't create the link; approval flow works.

**Exit criteria:** E2E matrix green on a single node; cluster mode verified once.

### Phase 5 — WireGuard extras ✅
1. **Outbound WireGuard per range** (`router.outbound_wireguard_config`, `outbound_wireguard_vlans`): policy routing on the router. Only full tunnels (`AllowedIPs = 0.0.0.0/0`); no IPv6. Traffic to the host and to WireGuard clients stays outside the tunnel.
2. **Inbound WireGuard server per range** (`/range/wireguard`): a per-range WG endpoint on the router or host, so outsiders (e.g. students, a client) can reach one range only.

**Tests:** L1 config rendering; L4 egress IP check (VM's public IP == tunnel IP; host/WG client traffic is excluded), kill-switch behaviour when the tunnel is down (no leak), inbound peer reaches its range only.

### Phase 6 — Operations: quotas, auto-shutdown, SSH-key auth 🟨
1. **Quotas** (`/user/quotas*`, `/groups/quotas`): RAM, CPU, VMs, ranges; priority user → group → system default; warn on `config set`, block on `deploy`/`create`.
2. **Auto-shutdown** (`/range/auto-shutdown`): inactivity is no remote desktop/SSH connection + no API activity; config at server level and per range. Uses the existing `scheduler` package.
3. **SSH-key / cert-auth provisioning** (last: the most intricate). Write the `tasks/bootstrap/*` files and the
   `/range/machine-credentials` handler. Test matrix: normal; keep template accounts; Administrator/root;
   missing/disabled account with `cert_auth_create_accounts` off/on; old template passwords rejected.

**Tests:** L1 quota resolution table tests + scheduler tests with a fake clock; L3 API (deploy blocked when over quota); L4 auto-shutdown with a 2-minute timeout on a fixture range.

### Phase 7 — Web UI ✅
- Our own web UI:
  - SPA embedded in the server binary, served at `/ui`;
  - talks only to the documented API (there's already `/openapi`);
  - pages: ranges list, range editor (YAML editor with schema validation + visual topology), deploy logs (streaming), power/snapshots/testing mode, templates, users/groups, Tailscale/link status, VNC console (there's an existing `console_page`).
- **Tests:** component tests; **Playwright** E2E against a lab server (login, edit config, deploy fixture range, view logs, testing mode toggle); an API contract test generated from `/openapi`, so UI and API can't drift apart.

### Phase 8 — More features 🟨
- `range plan`: show a diff of what a deploy would change before applying it.
- Range "golden snapshots": save a deployed range and clone it in minutes.
- Exercise layer: objectives, scoring, CTFd-style integration.
- Telemetry pipeline built in (Elastic/Wazuh + Sysmon roles as a blueprint).
- Anti-sandbox: done per VM, without changes to the host (status table).
- Custom provisioning credentials for templates: not planned for now; look at it together with SSH-key provisioning.

---

## 6. Taking fixes from upstream
- The inherited code is from upstream commit `6ec23e5`. Since the rename, whole-branch merges conflict nearly everywhere: read the upstream changes and port single fixes by hand to a `sync/<date>` branch.
- Re-check the hooks in inherited files (`git grep -n 'lanista-ext'`).
- **A sync is only accepted when `make test-all` is green on the lab.** That's the main payoff of the testability work.
- Stay compatible with range-config keys that community roles and blueprints use, where it's cheap.

---

## 7. Risks and open questions

| Risk / question | Impact | Mitigation / decision needed |
|---|---|---|
| ~~Project name~~ | — | ✅ Lanista. |
| **Lab hardware** (≥ 32 GB, ideally 64 GB+, NVMe, nested virt) | Blocks L3–L6 | ❓ Which machine? Reuse an existing Proxmox host? |
| ~~Where to host the repo + CI~~ | — | ✅ GitHub, GitHub Actions. |
| Windows ISOs | Phase 1 | Retail ISO links expire, so keep an internal ISO store (Proxmox storage or an internal HTTP server) with checksums. |
| Windows build times (1–3 h) | Slow feedback | Template CI only on change + weekly; seeds with prebuilt templates for E2E. |
| Testing mode × Tailscale | Possible OPSEC leak | Dedicated E2E negative tests; allow-list only router-originated control traffic. |
| Cluster/SDN mode differences | Features may work single-node only | Single-node first; cluster verification job per feature. |
| Upstream moves on | Fixes get harder to port | Port single fixes (§6) + full test suite as the merge gate; the share of inherited code goes down (§10). |
| AGPL obligations | Compliance | Public repo; source offer in the UI footer and `/version` endpoint. |
| Licensing of Windows images | Legal | Each user is responsible for having licenses for the editions and keys they use. We don't ship keys beyond Microsoft's public generic install keys. No activation tooling. |

---

## 8. Status tracker

| Phase | Item | Status | Notes |
|---|---|---|---|
| 0 | Name and repo | ✅ | `haha150/lanista` (public since 2026-12-22). Merge pull requests locally and push `main`: GitHub stamps its own merge commits with the account's main address |
| 0 | Lanista name | ✅ | Everywhere, internal names included. Versions before v0.3.0 are not supported any more. The old name is left in legal notices, real names and addresses of community projects, and the code that reads their configs (`lanista-api/community_content.go`, `group_vars/all/community-roles.yml`). |
| 0 | Build from source (`make build`, `make release`) | ✅ | Release assets: `lanista-server`, `lanista-client_<os>-<arch>`, checksums |
| 0 | Lab host + seeds | ✅ | Scripts ready (`test/lab/seed.sh`, `test/lab/test_install.sh`); needs the physical lab host **Lab 2026-12-21:** `test/lab/local_vm.sh` gives a throwaway nested Proxmox (VM disk in RAM). L5 install test passes 10/10, `--update` works. |
| 0 | Test skeleton + baseline E2E | ✅ | L0–L2 run locally and pass; L3–L6 suites written, not yet run (no lab) |
| 0 | CI (hosted + self-hosted) | ✅ | `ci.yml` (L0–L2 + build), `release.yml`, `lab.yml` (self-hosted, never on fork PRs) |
| 0 | `install.sh` from GitHub Releases | ✅ | Installs `lanista`; tested against a fake release server |
| 1 | Nine non-eval templates (Win10 and 11 Pro/Enterprise, Server 2019 Std, 2022/2025 Std/DC) | ✅ | They download from Microsoft: Windows 11 ISO, Windows 10 ESD (the server makes an ISO), Server evaluation ISOs converted with DISM. Installed for real without Proxmox by `test/lab/windows_template.sh`: all seven passed on 2026-12-22. **Server 2026-12-23:** the first seven built through Proxmox (L6); Windows 10 Enterprise and Server 2019 too. Server 2016 cannot be converted (DISM error 1168), so configs that name it get 2019. All are on every server; every config that names an evaluation version gets the full one (`fullWindows` in `community_content.go`), and templates that install one are not listed, accepted or built (`lanista_evaluation.go`). |
| 1 | `templates build --var` / `--var-file` | ✅ | Values go through a 0600 `.pkrvars.hcl` (HCL-escaped, never the shell string); server-set vars rejected; undeclared vars rejected. Unit-tested. **Lab 2026-12-21:** Debian 13 built with `--var vm_memory=1024` in 7 minutes; reserved and unknown variables refused. |
| 1 | ISO upload / download / list / rm CLI | ✅ | `lanista templates iso ...`; chunked, resumable, sha256-verified upload (avoids PocketBase buffering whole bodies); admin-only writes. The web UI sends the same pieces and confirms the size, because a browser cannot hash files of several GB. **Server 2026-12-23:** upload, list and delete in the web UI. |
| 1 | L6 verifier + AD fixture | ✅ | `TestTemplatesNonEval` (EditionID, not `*Eval`), `TestTemplatesADNonEval` (`ad-noneval.yml`); not yet run (no lab). **Server 2026-12-23:** all seven Windows and three Linux templates built through Proxmox and checked; a domain with a Windows 11 member. |
| 1 | Download URL health | ✅ | `make check-downloads` (Debian/Kali data sources + every `iso_url`), weekly `downloads.yml`; Debian 13 base URL overridable (`--var debian_iso_base_url=...`). |
| 2 | Remove entitlements, router roles | ✅ | License server, keygen deps, enterprise-plugin download, subscription-role catalog, installer license prompt/EULA, `/kms` + `/antisandbox` routes and client cmds, all Ansible entitlement asserts removed; quotas always enforced (0 = unlimited); `lanista update client` now uses GitHub releases (checksum-verified). Guard: `make lint-no-paywall`. Router-roles E2E written, not run (no lab). **Lab 2026-12-21:** router role with `role_vars` ran on a real router. |
| 3 | Tailscale | ✅ | `router.tailscale` (auth key, Headscale `login_server`, `advertise_vlans`, `exit_node`, tags); own iptables chains; L2 green incl. removal. `exit_node: true` = the router offers itself as an exit node; it never uses one. Not run: real tailnet/Headscale login (L4 `FEATURE=tailscale`). **Lab 2026-12-21:** real router joined a Headscale tailnet; range VM reached from a second device; testing mode, idempotent redeploy and removal checked. |
| 3 | Tailnets run by Lanista | ✅ | `lanista tailnet ...` + UI: one Headscale per tailnet, access follows Lanista users and ranges, shared services, `router.tailscale.tailnet`. L1 against a real Headscale (`make test-tailnet`), L2 rules. **Lab 2026-12-22:** two people, two ranges and a file server on one tailnet; sharing and revoking; testing mode; moving between tailnets; server restart; self-repair after a crash. Not run: with a public address behind an HTTPS proxy; cluster mode. |
| 4 | Range-to-range links | ✅ | `range_links` collection, `/links*` API with two-sided approval, `lanista range link add/list/approve/rm/apply`, router chain `LANISTA_LINKS`. L1: golden rules, approval table, DB-backed lifecycle. L2: three real routers in network namespaces, connectivity matrix incl. testing mode and byte-identical removal. L4 (`FEATURE=links`) and cluster mode not run (no lab). `range link test` probes live through the guest agent. **Lab 2026-12-21:** full matrix between two deployed ranges: direction, port, testing mode (both kinds), router reboot, removal, `range link test`. Cluster mode still not run. **Server 2026-12-23:** L4 `links` passed. |
| 5 | Outbound/inbound WireGuard | ✅ | Router tasks (policy routing + kill switch; server with N clients), `/range/wireguard`, `lanista range wireguard list/config`, opt-in host port forward (`inbound_wireguard_portforward`). L2 with real tunnels: outbound, inbound, both combined with a range link. Not run: L4 `FEATURE=wireguard`. **Lab 2026-12-21:** inbound: outside client through the host port forward to a range VM. Outbound: VLAN routed through a tunnel, no packet on the normal uplink with the tunnel up, down, restarting or in testing mode (counted before NAT); router reboot and removal checked. **Server 2026-12-23:** L4 `wireguard` passed. |
| 6 | Quotas | ✅ | `/user/quotas*`, `/groups/quotas` handlers (admin-gated writes, transactional, 0 clears); DB-backed tests with a migrated temp PocketBase. |
| 6 | Auto-shutdown | ✅ | `/range/auto-shutdown` + scheduler job (1 min): API activity / last deploy, remote desktop and SSH connections (asked through the guest agent); tests with a fake Proxmox. L4 not run. **Lab 2026-12-21:** idle range powered off after its timeout. **Server 2026-12-23:** L4 `autoshutdown` passed. |
| 6 | SSH-key auth | 🟨 | `tasks/bootstrap/*`, `/range/machine-credentials`; off by default. Linux: L2 with seven scenarios. Windows (incl. DCs) and macOS: written and syntax-checked, never run on a VM. **Lab 2026-12-21:** Linux VM and router: key works, template password refused, second run changes nothing. Windows still not run; macOS paused. **Server 2026-12-23:** Linux and Windows Server 2022 VMs (`certauth`, `certauth-windows`). |
| 8 | `range plan` | ✅ | `POST /range/plan`, `lanista range plan [-f]`, preview in the web UI. Shows creations, leftovers, changes a deploy will not apply, validation/quota/testing problems. **Lab 2026-12-21:** predictions matched the deploys. |
| 8 | Golden ranges | ✅ | `lanista golden create/list/apply/rm` + UI. VMs saved as templates, then the normal deploy path. Tests with a fake Proxmox; the copy itself and domain ranges need a lab. **Lab 2026-12-21:** saved a VM in under 4 minutes, deployed a copy, deletion refused while in use. Ranges with a domain not run. **Server 2026-12-23:** Linux range and Windows domain copied to another user (`golden`, `golden-domain`). |
| 8 | Exercises | ✅ | Objectives, answers, hints, scoreboard, rate limit, CTFd CSV export; API, CLI, UI; DB-backed tests. **Lab 2026-12-21:** checked on a live server. |
| 8 | Telemetry blueprint | ✅ | `source/`: `lanista-telemetry` (AD + Wazuh + Sysmon) and three roles. Agent role: L2 on Debian. **Server 2026-12-23:** the whole lab deployed; agents connected, Sysmon events arrive, network rules hold (`telemetry`). |
| 8 | Anti-sandbox | ✅ | `lanista antisandbox enable/status/disable/profiles` + UI, `/range/antisandbox`. Per Windows VM, no changes to the host: PC hardware (`crates/lanista-api/src/antisandbox`), scripts through the guest agent, which is removed at the end. A root job sets the QEMU arguments from fixed profiles, because Proxmox lets only root do it. The VM tag `antisandbox` marks the VMs: their address comes from the config, deploys leave them alone, golden ranges refuse them. Undo by snapshot. L1 with a pretended Proxmox, L4 suite `antisandbox`. |
| 8 | MCP server | ✅ | `lanista mcp` in the client: seven general tools over the API description that the server serves, so new calls need no code (`every_call_is_described` keeps the description complete). Protocol 2026-07-28 and the older ones with a handshake. `--read-only`, `--allow-secrets`. |
| 7 | Web UI | ✅ | `webui/` (React SPA, embedded at `/ui` with `-tags embedwebui`): range, config, network map + links, templates, snapshots, VNC console, quotas, auto-shutdown, groups, users. vitest + a Go contract test (every UI call must be a registered route) + embed test + a browser suite against a real server (`make test-browser`). **Lab 2026-12-21:** all pages and the VNC console checked in a browser against a live server. Remote desktop (IronRDP, relayed by `lanista_remote.go`), SSH (xterm.js) and all screens in the browser. |
| 7 | New design and themes | ✅ | Sidebar with grouped pages, light / dark / same as computer (`webui/src/theme.ts`, every colour is a `light-dark()` pair in `styles.css`), phone menu. Text contrast is at least 4.5:1 on every page. |
| 7 | Range builder | ✅ | `webui/src/builder.ts` + the Builder page: drag templates onto networks, dropdowns for system, CPU, RAM, AD role, Office, roles. Edits the config text in place, so comments and other settings stay. CLI: `lanista range config add-vm/edit-vm/rm-vm/traffic/router`. |
| 7 | Rest of the CLI's features in the web UI | ✅ | Roles page, limits of users and groups, ISO files, own templates from a folder (`webui/src/tar.ts`), earlier deploy and build logs, blueprint copy/export/import, default range, role settings in the builder (CLI: `--role-var`). **Server 2026-12-23:** each one used in a browser (`make test-browser`). Only in the CLI: inventory and hosts files, diagnostics. |
| 7 | Connect page | ✅ | `GET /range/connect` (addresses, logins, SSH targets, RDP files, tailnet), shown by `lanista connect [machine]` and the web UI's Connect page (WireGuard file/QR, tailnet command). Password sign-in for the web UI with a pause after 10 wrong passwords. The CLI stays the main tool: the page only uses calls the CLI also uses. |
| 7 | Proxmox clusters | ✅ | One Lanista for all nodes: the installer and `lanista cluster setup` make the VXLAN zone, `cluster check` says what is missing, `cluster status` shows nodes and VMs; also a single server that becomes a cluster; node choice in the Builder and with `--node`; ranges with VMs on a node that is off get a clear answer. **Lab 2026-12-25:** three nodes and NFS in VMs (`test/lab/cluster.sh`). Not covered: real switches, Ceph, mixed processors. |
| 7 | Behind a web proxy | ✅ | `http_proxy` / `no_proxy` in config.yml, taken from the terminal by the installer (`web_proxy.rs`); VMs need no settings: the host firewall hands their connections to ports 80 and 443 to the root service, which asks the proxy (`vm_proxy.rs`). **Lab 2026-12-26 (Debian 13 without direct internet, Squid with a password):** install, ISO and template build, range with Windows, testing mode, tailnet, update. Not tested: other proxies, a DNS server that knows no internet names, a cluster. |
| 8 | Backup and restore of Lanista | ✅ | `lanista-server --backup`, `--backup-daily`, `--restore`; `lanista backup status/run`, web UI card and warning (`backup.rs`, `backup/restore.rs`). A tar archive encrypted with gpg. Restore makes Linux and Proxmox fit the restored database, so the same code works on the old and on a new server. The daily password is in a file of root, because Ansible gets config.yml. **Lab 2026-12-26 (two Debian 13 servers):** restore on the same server with running VMs, on a new server with another address, with VMs from `vzdump`, twice in a row, and with a broken database; then sign-in, VPN to a VM, tailnet, deploy. Not tested: a cluster, Guacamole with its VM, own templates, a network share. |
| 7 | Guacamole for the whole server | ✅ | Optional: `lanista guacamole ...` and the web UI deploy one Apache Guacamole 1.6.0 (VM `ADMIN-guacamole`), reverse-proxied at `/guacamole/`. Lanista signs people in and writes connections and permissions through Guacamole's REST API; access follows Lanista. File transfer, clipboard, shared sessions, recording (off by default). The built-in remote desktop stays and needs no VM. Tested on a real server with Windows and Linux, and with Linux on a Proxmox cluster |
| 7 | VMs, ranges and blueprints in the web UI | ✅ | Clean shutdown and restart (`lanista power shutdown/restart`, `--force`), delete VMs/ranges/templates, create and share ranges, blueprints and sources, snapshots of some VMs, testing allow list. **Lab 2026-12-22 (Debian 13):** every button used in a browser on Linux VMs; GOAD installed from its source, not deployed. |
| 7 | New version notice and `lanista-server --upgrade` | ✅ | Admins see a newer release in the web UI and `lanista version` (`check_for_updates`). `--upgrade` checks, saves version and database, installs, and goes back when the new version does not answer. **Lab 2026-12-22 (Debian 13):** good, broken and tampered releases, a lost connection, and running from cron's environment. |
| — | KMS / licensing | ❌ | Out of scope (decision D3). |
| — | Anti-sandbox | ⏸ | Deferred. |
| 9 | Own copies of what we depend on | ✅ | `haha150/packer-plugin-proxmox` (MPL-2.0, with release files) and its library `haha150/proxmox-api-go` (MIT). No build or install step uses an upstream address any more; the community source is only used when someone adds it. |
| 9 | Dependencies up to date | ✅ | Go 1.27, all direct Go modules, web UI, CI actions, collections. Held back on purpose: Packer 1.9.5 (later versions are not open source), ansible-core 2.18 (2.19 rejects much of what older roles do, such as those of GOAD; Debian 12 has no Python for 2.20), the collections that need a newer one, and the `lae.proxmox` role (1.10.1 breaks installs on Proxmox 8). |
| 9 | Less inherited code | 🟨 | Section 10. |
| — | macOS | ⏸ | Paused, not a priority (section 1). |

---

## 9. Appendix: where things are

| Topic | Path |
|---|---|
| Server entrypoint, TLS, ports | `crates/lanista-server/src/main.rs`, `serve.rs` |
| Non-interactive install config | `crates/lanista-server/src/checks.rs` |
| Install stages | `lanista-server/ansible/proxmox-install/stage-{1,2,3}.yml`, `existing-proxmox.yml` |
| Range deploy playbook | `lanista-server/ansible/range-management/lanista.yml` |
| Router tasks (VLANs, firewall) | `lanista-server/ansible/range-management/tasks/router/` |
| Testing mode | `lanista-server/ansible/range-management/testing.yml`, `crates/lanista-api/src/testing_mode.rs` |
| Range config schema + example | `lanista-server/ansible/user-files/range-config.jsonschema`, `range-config.example.yml` |
| API routes | `crates/lanista-api/src/routes.rs` |
| Ansible invocation | `crates/lanista-api/src/ansible.rs` |
| Packer build command (fixed `-var`s) | `crates/lanista-api/src/templates.rs` |
| Template name discovery (`vm_name`) | `crates/lanista-api/src/packer_file.rs` |
| Sources | `crates/lanista-api/src/sources`, `source/` |

---

## 10. Replacing inherited code step by step

Inherited lines that are unchanged since the start: 66% before this work started, 64% on 2026-12-22 (renamed lines count as inherited). About two thirds
of what is left is in four places. Replace a part when it needs work anyway, with tests first, and keep the API and the
config format, so that existing servers keep working.

| Step | Part | Inherited lines | Why there |
|---|---|---|---|
| done | Inherited CI, developer scripts, logger, tables, snapshots, console | 7,500 | Unused, or easy to do better |
| 1 | Built-in Packer templates (`lanista-server/packer`) | 3,300 | `templates/_generator` already makes better Windows ones; generate Debian and Kali too |
| 2 | `install.sh` and the installer (`lanista-server/*.go`, `proxmox-install`) | 6,000 | One installer instead of three stages; L5 tests it completely |
| 3 | `dynamic-inventory` | 1,900 | Small and separate; can become a call to the server |
| 4 | Range deployment (`range-management`) | 7,400 | The heart of it. Router tasks first (L2 covers them), then VM creation |
| 5 | API: ranges, templates, users, groups, blueprints, sources (`lanista-api`) | 28,000 | One file at a time, behind the tests that call the real routes |
| 6 | Command line client | 10,000 | Generate most of it from the API description |

Doing steps 1 to 3 brings the share to about 52%; with step 4 to about 44%.

**This does not change the license.** Code that is rewritten by people (or an AI) who know the original is still based
on it, so Lanista stays AGPL-3.0 and keeps the notice in `NOTICE`. Only a version written by someone who never saw the
inherited code, from a description of its behaviour, could have another license.

## The Rust version

Until 2026-12-25 Lanista was written in Go. v1.0.0 is the first release in Rust, and the git history starts with it. There is no upgrade
from the Go versions: install from scratch.

| Part | Where |
|---|---|
| Database, sign-in, config, HTTP, Proxmox client | `crates/lanista-core` |
| API | `crates/lanista-api` |
| Server program and installer | `crates/lanista-server` |
| Command-line tool | `crates/lanista-client` |
| Ansible inventory program | `crates/lanista-inventory` |
| Lab and API tests | `test/e2e` |
| Playbooks and Packer templates in the server program | `lanista-server` |

- **Database:** the same SQLite file and tables. `lanista-core::db` has records with checks, cascades,
  password hashes and encryption.
- **Requests:** handlers are plain blocking functions on worker threads. Only WebSockets and the Guacamole proxy are async.
- **Global state** is gone: everything gets an `App`. Tests make one in a temporary directory.
- **TLS** is rustls with ring; no OpenSSL. The server is one static program (musl), so it runs on every Debian.
- **`unsafe` is not allowed.**

### Open questions

- New certificates have an ECDSA key instead of RSA. Every current browser knows it.
- Should requests of the inventory program to Proxmox have a time limit? Without one a hanging Proxmox blocks Ansible forever.
- Aborting a template build ends Packer at once, so a half-built VM can stay in Proxmox. Give Packer time to clean up?
- A `requirements.yml` goes to ansible-galaxy unchanged, so it can name local paths. Refuse local paths and `include:`?
- `lanista range config edit` keeps the text in `/tmp/lanista-config.yml`: a fixed name in a shared folder. Move it to the user's
  own folder? (advice: yes)
- Sign-in with other services (SSO): the web UI has no button for it; the API has it. Decided by the user on 2026-12-24: no button for now.
- `docs/docs/configuration.mdx` names `script:///file` for notifications, which never worked. Remove the line?
- Keep the built-in remote desktop next to Guacamole?
- `check_router_addresses` (the host checks the addresses of routers) is off by default. On for everybody after some time in use?
- `lanista --verbose` shows the first and last three characters of the API key. Hide them too?

### Known problems

- One of nine tailnet test runs on a real server failed: a range did not reach a shared service within 5 seconds, right after a revoke.
  Not explained; 20 later tries passed.
- Tailscale 1.92.3 sometimes never connects to a router that a new policy shows it ("unknown peer" in its log). 1.106.6 does.
- Sharing or revoking a range cuts its open connections, because the connection table of the router is emptied.
- The number of a deleted range or user can be given to a new one, while rules for the old one are still on linked or shared routers.
- `lanista range revoke --force` does the same as without `--force`.
- After an abort, a clone that Proxmox has started already can finish and stay.
- Wrong firewall rules in a range config (such as `ports` with `protocol: icmp`) are found by the deployment, not when the config is set.
- Range links can't be tested on a nested lab VM with 7 GB of memory: Linux stops VMs.
