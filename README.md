<img src="docs/static/img/logo.png" alt="The Lanista logo: a sword in an arena" width="110">

# Lanista

[![CI status](https://github.com/haha150/lanista/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/haha150/lanista/actions/workflows/ci.yml?query=branch%3Amain)

Lanista is a system for building cyber ranges: isolated lab networks of VMs (Active Directory domains,
Kali boxes, detection labs and more) for testing, training and development. It runs on
[Proxmox](https://www.proxmox.com/en/) and automates templates, networks, VMs and their configuration.

Everything is open source: no license keys and no paid features.

> **Status: early.** Linux and Windows templates and ranges, Active Directory domains among them, have been built and
> tested on a real Proxmox server. **macOS has not been run.** See [`PLAN.md`](PLAN.md#8-status-tracker) for the state of each feature.

## Install

On a clean Debian 12 or 13 server, or an existing Proxmox 8 or 9 host, as root:

```bash
curl -fsSL https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash
```

It installs the `lanista` client and asks before installing the server. On your own computer, use it for just the
client. On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/haha150/lanista/main/install.ps1 | iex
```

Then follow **[Start here](docs/docs/quick-start/start-here.md)**: log in, connect your computer, build a template and deploy
your first range. To update later, see [Updating](docs/docs/infrastructure-operations/updating.md).

## Highlights

- **Windows templates that do not expire**, downloaded from Microsoft: Windows 10/11 Pro and Enterprise, Server 2019 to 2025 Standard and
  Datacenter ([templates/](templates/README.md)), with `templates build --var` and `templates iso upload`.
- **[Tailnets](docs/docs/infrastructure-operations/tailnets.md):** private networks that connect your laptop, ranges and
  shared services with the normal Tailscale app. Lanista runs the servers itself, so no account is needed. Joining an
  existing [Tailscale](docs/docs/infrastructure-operations/tailscale.md) network works too.
- **[Range links](docs/docs/infrastructure-operations/range-links.md):** allow exactly the traffic you list
  between two ranges.
- **`range plan`:** see what a deploy would change before running it.
- **[Golden ranges](docs/docs/using-lanista/golden-ranges.md):** save a deployed range and deploy copies of it in minutes.
- **[Anti-sandbox](docs/docs/using-lanista/antisandbox.md):** make Windows VMs look like real PCs, for malware that hides from VMs.
- **[AI assistants](docs/docs/using-lanista/mcp.md):** let Claude, Codex or Cursor build and run ranges for you, with `lanista mcp`.
- **[Exercises](docs/docs/using-lanista/exercises.md):** objectives, hints and a scoreboard, with export to CTFd.
- **[Git server](docs/docs/infrastructure-operations/git.md):** optional; GitLab for everybody, with Lanista's users and groups
- **[Guacamole](docs/docs/infrastructure-operations/guacamole.md):** optional; all your machines in the browser, with file transfer
  and shared sessions. One command deploys it for the whole server, and nobody needs another password.
- **[Proxmox clusters](docs/docs/infrastructure-operations/cluster.md):** spread the VMs of your ranges over several servers.
- **[Backups](docs/docs/infrastructure-operations/backups.md):** daily, encrypted backups of Lanista itself, to restore on the same or a new server.
- **[Alerts and activity](docs/docs/administration/alerts.md):** messages about full disks, failed backups and new versions, and a log of who did what.
- **[Invite links](docs/docs/administration/invite-links.md):** share a link once; people make their own accounts, and an admin approves them.
- **[Web proxy](docs/docs/infrastructure-operations/web-proxy.md):** install and use Lanista in networks without direct internet access.
- **[Telemetry lab](source/blueprints/lanista-telemetry/README.md):** an AD blueprint with Wazuh and Sysmon.
- **Also included:** [web UI](docs/docs/using-lanista/web-ui.md), roles on the router, outbound and inbound WireGuard per range,
  quotas, auto-shutdown, schedules and end dates, and [SSH-key provisioning](docs/docs/using-lanista/ssh-key-authentication.md).
- **Testability.** Every feature, the installer and every template can be tested with one command
  ([test/](test/README.md)).

## Features

- **Automation:** from a Debian 12/13 install to a deployed Active Directory network with a few commands
- **Complex networks:** up to 255 VLANs per range, with firewall rules between them
- **Testing mode:** snapshots VMs and blocks them from the internet, with allow-listing of specific domains or IPs
- **Ansible:** apply any Ansible role to VMs (from Galaxy, a URL, or a local directory)
- **Templates:** build your own with Packer
- **Multi-user:** ranges per user, sharing and groups

## Docs

**[All documentation](docs/README.md)** is here in the repository, page by page:

| | |
| --- | --- |
| [Start here](docs/docs/quick-start/start-here.md) | From an empty server to your first machine |
| [How it works](docs/docs/concepts/how-lanista-works.md) | The parts, and what a deploy does |
| [Guides](docs/docs/guides/README.md) | Build an AD lab, run a class, fix a failed deploy |
| [Cheat sheet](docs/docs/guides/cheat-sheet.md) | The commands you need most |
| [Range configuration](docs/docs/configuration.md) | Every setting of a range, by example |
| [CLI reference](docs/docs/using-lanista/cli.md) | Every command with examples |
| [Troubleshooting](docs/docs/troubleshooting/README.md) | When something doesn't work |

The [web UI](docs/docs/using-lanista/web-ui.md) is at `https://<server IP>:8080/ui`. Its source and dev setup are in [`webui/`](webui/);
if you build the server yourself, include it with `make webui && make build-server TAGS=embedwebui`.

## License

AGPL-3.0, see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
