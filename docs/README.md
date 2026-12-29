# Lanista documentation

Lanista builds cyber ranges: networks of virtual machines for training, testing and research.

**New here?** Follow [Start here](docs/quick-start/start-here.md). **In a hurry?** Use the [cheat sheet](docs/guides/cheat-sheet.md). **Something is broken?** See [Fix a failed deploy](docs/guides/fix-a-failed-deploy.md).

To search all pages, press `/` on GitHub and add `repo:haha150/lanista path:docs` to your words.

## [Start](docs/quick-start/README.md)

From an empty server to your first machine.

| Page | What it is about |
| --- | --- |
| [What is Lanista?](docs/intro.md) | What it is, and what you need |
| [Start here](docs/quick-start/start-here.md) | The whole way on one page. **New? Begin here** |
| [Install Lanista](docs/quick-start/install-lanista.md) | Requirements, the installer and its settings |
| [Create Additional Users](docs/quick-start/create-a-user.md) | Add people, and get their keys and VPN files |
| [Use the CLI locally](docs/quick-start/using-cli-locally.md) | Install the client on Linux, macOS or Windows, and connect with WireGuard |
| [Build Templates](docs/quick-start/build-templates.md) | Make the clean machines that ranges are made of |
| [Deploy a range](docs/quick-start/deploy-range.md) | Set a config, deploy it and follow the log |
| [Testing mode](docs/quick-start/testing-mode.md) | Snapshots and no internet, for dangerous tests |
| [Congratulations!](docs/quick-start/congratulations.md) | Where to go from here |

## [How it works](docs/concepts/README.md)

The ideas behind Lanista. Read this once and the rest makes sense.

| Page | What it is about |
| --- | --- |
| [How Lanista works](docs/concepts/how-lanista-works.md) | The parts, what a deploy does, addresses and who reaches what |
| [Users, groups and ranges](docs/concepts/users-groups-and-ranges.md) | Who may do what |
| [Glossary](docs/concepts/glossary.md) | Every word explained in one line |

## [Guides](docs/guides/README.md)

Common jobs from start to finish.

| Page | What it is about |
| --- | --- |
| [Cheat sheet](docs/guides/cheat-sheet.md) | The commands you need most, on one page |
| [Build an Active Directory lab](docs/guides/build-an-ad-lab.md) | A Windows domain with a workstation and Kali |
| [Run a class or workshop](docs/guides/run-a-class.md) | The same lab for everybody, with invite links and a scoreboard |
| [Fix a failed deploy](docs/guides/fix-a-failed-deploy.md) | Find the error and get going again |

## [Using Lanista](docs/using-lanista/README.md)

Everything you do with ranges and machines.

| Page | What it is about |
| --- | --- |
| [Web UI](docs/using-lanista/web-ui.md) | Do it in the browser, page by page |
| [Connect to Your Machines](docs/using-lanista/connect.md) | SSH, remote desktop and the browser |
| [Manage VMs](docs/using-lanista/manage-vms.md) | Turn on and off, delete, change, and use several ranges |
| [Snapshots](docs/using-lanista/snapshots.md) | Save the state of machines and go back |
| [Share a range](docs/using-lanista/sharing.md) | Give people and groups access |
| [Templates](docs/using-lanista/templates.md) | The systems you can use, and how to add your own |
| [Roles](docs/using-lanista/roles.md) | Install software with Ansible |
| [Deploy Tags](docs/using-lanista/tags.md) | Run only some steps of a deploy |
| [Blueprints](docs/using-lanista/blueprints.md) | Save and share range configs |
| [Sources](docs/using-lanista/sources.md) | Get blueprints, templates and roles from git |
| [Golden ranges](docs/using-lanista/golden-ranges.md) | Copies of a finished range in minutes |
| [Exercises](docs/using-lanista/exercises.md) | Objectives, hints and a scoreboard |
| [Anti-sandbox](docs/using-lanista/antisandbox.md) | Make Windows VMs look like real PCs |
| [File Share](docs/using-lanista/file-share.md) | A shared folder for all ranges |
| [Default Passwords](docs/using-lanista/passwords.md) | The default logins of machines |
| [SSH key authentication (`use_cert_auth`)](docs/using-lanista/ssh-key-authentication.md) | SSH keys in place of the default passwords |
| [Use Lanista with an AI assistant](docs/using-lanista/mcp.md) | Let Claude, Codex or Cursor use Lanista |

## [Reference](docs/reference/README.md)

Every setting and command.

| Page | What it is about |
| --- | --- |
| [Range Configuration](docs/configuration.md) | Every key of the range config, by example |
| [CLI reference](docs/using-lanista/cli.md) | Every command with its flags and examples |
| [Deploy Tags](docs/using-lanista/tags.md) | Every step of a deploy |
| [Range config schema](static/schemas/range-config.json) | JSON schema of the range config, for editors |
| [API](static/api/lanista.openapi.yaml) | The HTTP API (OpenAPI), for your own programs |

## [Network and services](docs/infrastructure-operations/README.md)

Networks, VPNs, shared services, backups and updates.

| Page | What it is about |
| --- | --- |
| [Networking](docs/infrastructure-operations/networking.md) | Addresses, VLANs and firewall rules |
| [Range Links](docs/infrastructure-operations/range-links.md) | Allow traffic between two ranges |
| [DNS](docs/infrastructure-operations/DNS.md) | Names inside a range |
| [Tailnets](docs/infrastructure-operations/tailnets.md) | Reach ranges with the Tailscale app. No account needed |
| [Tailscale](docs/infrastructure-operations/tailscale.md) | Join a Tailscale network that you have already |
| [Outbound WireGuard](docs/infrastructure-operations/outbound-wireguard.md) | Send a range's internet traffic through a VPN |
| [Guacamole](docs/infrastructure-operations/guacamole.md) | All machines in the browser, for everybody |
| [Git Server](docs/infrastructure-operations/git.md) | A GitLab for your users |
| [Nexus Cache](docs/infrastructure-operations/nexus-cache.md) | Keep Windows packages on the server |
| [Cluster Support](docs/infrastructure-operations/cluster.md) | Use several Proxmox servers |
| [Storage](docs/infrastructure-operations/storage.md) | Use other disks |
| [Lanista behind a web proxy](docs/infrastructure-operations/web-proxy.md) | A server without direct internet |
| [Backups of Lanista](docs/infrastructure-operations/backups.md) | Back up and restore Lanista |
| [Updating Lanista](docs/infrastructure-operations/updating.md) | Update the server and the client |

## [Administration](docs/administration/README.md)

For admins: users, limits and security.

| Page | What it is about |
| --- | --- |
| [Admin Notes](docs/administration/admin.md) | Users, admins, logs and server settings |
| [Invite Links](docs/administration/invite-links.md) | Let people make their own accounts |
| [Quotas](docs/administration/quotas.md) | Limit RAM, CPUs, VMs and ranges |
| [Alerts and Activity](docs/administration/alerts.md) | Warnings, and who did what |
| [Auto Shutdown](docs/administration/auto-shutdown.md) | Turn off ranges that nobody uses |
| [Schedule and End Date](docs/administration/schedule-and-end-date.md) | Turn ranges on and off by the clock, and delete them on a date |
| [Security](docs/administration/security.md) | What is open, and how to protect the server |
| [Use your own certificate](docs/administration/certificates.md) | Replace the self-made HTTPS certificate |
| [SSO](docs/administration/sso.md) | Sign in with your company's accounts |

## [Ready-made labs](docs/environment-guides/README.md)

Complete labs to deploy, from a small domain to large attack labs.

| Page | What it is about |
| --- | --- |
| [Basic Active Directory Network](docs/environment-guides/basic-ad-network.md) | The config that every new range has |
| [Active Directory Certificate Services Lab](docs/environment-guides/adcs.md) | Certificate services with known weaknesses |
| [SCCM Lab](docs/environment-guides/sccm.md) | Microsoft Configuration Manager |
| [Game of Active Directory (GOAD)](docs/environment-guides/goad.md) | Several domains with many weaknesses |
| [Game of Active Directory (GOAD) - NHA - Ninja Hacker Academy](docs/environment-guides/goad-nha.md) | GOAD: a challenge without a guide |
| [Game of Active Directory (GOAD) - SCCM](docs/environment-guides/goad-sccm.md) | GOAD with Configuration Manager |
| [Game of Active Directory (GOAD) - DRACARYS](docs/environment-guides/goad-dracarys.md) | GOAD: another challenge |
| [Elastic Security Lab](docs/environment-guides/elastic.md) | Detect attacks with Elastic |
| [Splunk Attack Range](docs/environment-guides/splunk-attack-range.md) | Detect attacks with Splunk |
| [Malware Lab (xz backdoor)](docs/environment-guides/malware-lab.md) | Look at the xz backdoor safely |
| [Pivot Lab](docs/environment-guides/pivot-lab.md) | Practise moving from network to network |
| [Vulhub](docs/environment-guides/vulhub.md) | Ready-made vulnerable services |
| [BarbHack CTF 2024 (Gotham City - Active Directory Lab)](docs/environment-guides/barbhack-ctf-2024.md) | The BarbHack 2024 competition |
| [Netexec Workshop (leHACK 2024)](docs/environment-guides/netexec-workshop-lehack-2024.md) | The leHACK 2024 workshop |
| [Netexec Workshop (leHACK 2025)](docs/environment-guides/netexec-workshop-lehack-2025.md) | The leHACK 2025 workshop |
| [SANS Workshop: Active Directory Privilege Escalation with Empire!](docs/environment-guides/sans-workshop-active-directory-privilege-escalation-with-empire.md) | From user to domain admin |
| [SANS Workshop: Shadow Steps](docs/environment-guides/shadow-steps.md) | Moving between machines |

## [Where to install](docs/deployment-options/README.md)

Hardware and clouds that Lanista runs on.

| Page | What it is about |
| --- | --- |
| [Bare Metal (recommended)](docs/deployment-options/bare-metal.md) | Your own machine. The best choice |
| [Proxmox](docs/deployment-options/proxmox.md) | A server that has Proxmox already |
| [Google Cloud Platform (GCP)](docs/deployment-options/google-cloud.md) | A VM in Google Cloud |
| [Azure](docs/deployment-options/azure.md) | A VM in Azure |
| [Hyper-V](docs/deployment-options/hyper-v.md) | A VM on Windows |
| [VMware Fusion](docs/deployment-options/vmware-fusion.md) | A VM on an Intel Mac |

## [Troubleshooting](docs/troubleshooting/README.md)

What to do when something doesn't work. For deploys, start with [Fix a failed deploy](docs/guides/fix-a-failed-deploy.md).

| Page | What it is about |
| --- | --- |
| [Ansible Issues](docs/troubleshooting/ansible.md) | Errors during a deploy |
| [Template Issues](docs/troubleshooting/templates.md) | Builds that fail |
| [Network Issues](docs/troubleshooting/network.md) | Machines that can't reach something |
| [Wireguard](docs/troubleshooting/wireguard.md) | The VPN doesn't work |
| [How to enable callbacks to WireGuard clients](docs/troubleshooting/callbacks-to-wireguard.md) | Machines that must reach your computer |
| [Lanista CLI Issues](docs/troubleshooting/client.md) | The `lanista` command |
| [Lost API Key](docs/troubleshooting/api-key-issues.md) | Lost or refused API keys |
| [Creating an admin user with the ROOT API Key](docs/troubleshooting/create-admin.md) | The first admin is missing |
| [Proxmox Issues](docs/troubleshooting/proxmox.md) | Proxmox itself |
| [Kali](docs/troubleshooting/kali.md) | Kali machines |
| [KasmVNC](docs/troubleshooting/kasmvnc.md) | The desktop in the browser |
| [Flare-VM](docs/troubleshooting/flarevm.md) | FLARE-VM |
| [How to Cleanup Lanista Packer Cache](docs/troubleshooting/packer-cache-cleanup.md) | Get disk space back |
| [Uninstall Lanista](docs/troubleshooting/uninstall.md) | Remove Lanista |

## [Developers](docs/developers/README.md)

Change Lanista, or write roles for it.

| Page | What it is about |
| --- | --- |
| [Contributing Guide](docs/developers/contributing.md) | How to take part |
| [Building from source](docs/developers/building-from-source.md) | Build the server and the client |
| [Ansible Roles for Lanista](docs/developers/ansible-roles.md) | Write a role |
| [Developer Tips and Tricks](docs/developers/developer-tips.md) | Work faster |
