<!-- nav -->
[Docs](../../README.md) › [Reference](../reference/README.md) › CLI reference
<!-- /nav -->

# CLI reference

> Generated from the client: do not edit, run `make cli-docs`.

All commands of `lanista`, with a link to their details and examples. The same text is in the client: add `--help` to
any command, for example `lanista range deploy --help`.

New here? Read [Start here](../quick-start/start-here.md) first, and
[Using the CLI on your computer](../quick-start/using-cli-locally.md) to install the client.

In the details, `<name>` stands for something you must give, and `[name]` for something you can leave out.

## Options that every command has

| Option | Meaning |
| --- | --- |
| `--config <text>` | Use this config file instead of `~/.config/lanista/config.yml` |
| `--json` | Print the answer as JSON, for scripts |
| `--proxy <text>` | Address of an HTTP proxy, for example `http://proxy.example.com:3128` |
| `-r`, `--range <text>` | The range to work on. Without it: your default range |
| `--url <text>` | Address of the Lanista server, for example `https://lanista.example.com:8080` |
| `-u`, `--user <text>` | Do it as this user (admins only) |
| `--verbose` | Show more about what the client does, such as its requests |
| `--verify` | Check the HTTPS certificate of the server. Off by default, because Lanista makes its own certificate |

## Which range and which user

Commands about ranges and VMs use your default range. Choose another one with `-r`, or change the default:

```bash
lanista range deploy -r LAB1
lanista range default set LAB1
```

Admins can add `-u` to do something as another user, for example `lanista users wireguard -u JS`.

## Settings of the client

The client looks for its settings in this order, and takes the first that it finds:

| Setting | Option | Environment variable | In `~/.config/lanista/config.yml` |
| --- | --- | --- | --- |
| Address of the server | `--url` | `LANISTA_URL` | `url` |
| HTTP proxy | `--proxy` | `LANISTA_PROXY` | `proxy` |
| Check the server's certificate | `--verify` | `LANISTA_VERIFY` | `verify` |
| Your API key | | `LANISTA_API_KEY` | `api_key` |

An API key that is in none of them is read from the keyring of your system, where
[`lanista apikey`](./cli/apikey.md) saves it. [`lanista config`](./cli/config.md) shows and changes the file.

## Scripts

`--json` prints the answer of the server as JSON. A command that fails ends with an exit code other than 0.

```bash
lanista range list --json | jq -r '.VMs[].name'
```

## All commands

### activity

Who did what: deployed, deleted, shared, … (admin only)

| Command | What it does |
| --- | --- |
| [`lanista activity`](./cli/activity.md) | Who did what: deployed, deleted, shared, … (admin only) |

### alerts

What needs an admin: full disks, failed backups, new versions (admin only)

| Command | What it does |
| --- | --- |
| [`lanista alerts add`](./cli/alerts.md#lanista-alerts-add) | Send alerts to this address too |
| [`lanista alerts rm`](./cli/alerts.md#lanista-alerts-rm) | Stop sending alerts to an address |
| [`lanista alerts status`](./cli/alerts.md#lanista-alerts-status) | Show the alerts, how full the disks are, and where alerts are sent |
| [`lanista alerts test`](./cli/alerts.md#lanista-alerts-test) | Send a test message to all addresses |

### ansible

Perform actions related to ansible roles and collections

| Command | What it does |
| --- | --- |
| [`lanista ansible collection add`](./cli/ansible.md#lanista-ansible-collection-add) | Add an ansible collection to the lanista host |
| [`lanista ansible collection list`](./cli/ansible.md#lanista-ansible-collection-list) | List available user Ansible collections on the Lanista host |
| [`lanista ansible collection rm`](./cli/ansible.md#lanista-ansible-collection-rm) | Remove an ansible collection from the lanista host |
| [`lanista ansible role add`](./cli/ansible.md#lanista-ansible-role-add) | Add an ansible role to the lanista host |
| [`lanista ansible role list`](./cli/ansible.md#lanista-ansible-role-list) | List available Ansible roles on the Lanista host |
| [`lanista ansible role rm`](./cli/ansible.md#lanista-ansible-role-rm) | Remove an ansible role from the lanista host |
| [`lanista ansible role scope`](./cli/ansible.md#lanista-ansible-role-scope) | Move or copy roles between global and local scopes |

### antisandbox

Make Windows VMs look like real PCs, for malware analysis

| Command | What it does |
| --- | --- |
| [`lanista antisandbox disable`](./cli/antisandbox.md#lanista-antisandbox-disable) | Go back to the snapshot from before (what happened in the VMs since then is lost) |
| [`lanista antisandbox enable`](./cli/antisandbox.md#lanista-antisandbox-enable) | Make VMs look like real PCs (a few minutes, they restart several times) |
| [`lanista antisandbox profiles`](./cli/antisandbox.md#lanista-antisandbox-profiles) | List the PCs that a VM can look like |
| [`lanista antisandbox status`](./cli/antisandbox.md#lanista-antisandbox-status) | Show which VMs look like real PCs, and what is still visible |

### apikey

Store your Lanista API key in the system keyring

| Command | What it does |
| --- | --- |
| [`lanista apikey`](./cli/apikey.md) | Store your Lanista API key in the system keyring |

### backup

Backups of Lanista itself (admin only)

| Command | What it does |
| --- | --- |
| [`lanista backup run`](./cli/backup.md#lanista-backup-run) | Make a backup now, in the folder of the daily backups |
| [`lanista backup status`](./cli/backup.md#lanista-backup-status) | Show whether there are daily backups, and how the last one went |

### blueprint

Perform actions related to blueprints

| Command | What it does |
| --- | --- |
| [`lanista blueprint access`](./cli/blueprint.md#lanista-blueprint-access) | Inspect blueprint access (users + groups) |
| [`lanista blueprint access groups`](./cli/blueprint.md#lanista-blueprint-access-groups) | List shared groups and their users for a blueprint |
| [`lanista blueprint access users`](./cli/blueprint.md#lanista-blueprint-access-users) | List users with access to a blueprint |
| [`lanista blueprint apply`](./cli/blueprint.md#lanista-blueprint-apply) | Apply a blueprint configuration to a range |
| [`lanista blueprint config edit`](./cli/blueprint.md#lanista-blueprint-config-edit) | Edit a blueprint's range config in an editor |
| [`lanista blueprint config get`](./cli/blueprint.md#lanista-blueprint-config-get) | Get the raw configuration for a blueprint |
| [`lanista blueprint config set`](./cli/blueprint.md#lanista-blueprint-config-set) | Replace a blueprint's range config from a file |
| [`lanista blueprint create`](./cli/blueprint.md#lanista-blueprint-create) | Create a new blueprint (empty, from a range, copied, or imported) |
| [`lanista blueprint export`](./cli/blueprint.md#lanista-blueprint-export) | Export a blueprint bundle to a gzipped tarball |
| [`lanista blueprint info`](./cli/blueprint.md#lanista-blueprint-info) | Show blueprint metadata and dependency status |
| [`lanista blueprint install`](./cli/blueprint.md#lanista-blueprint-install) | Install galaxy/git role dependencies for a blueprint |
| [`lanista blueprint list`](./cli/blueprint.md#lanista-blueprint-list) | List all blueprints you can access |
| [`lanista blueprint rm`](./cli/blueprint.md#lanista-blueprint-rm) | Delete a blueprint you own |
| [`lanista blueprint share group`](./cli/blueprint.md#lanista-blueprint-share-group) | Share a blueprint with one or more groups |
| [`lanista blueprint share user`](./cli/blueprint.md#lanista-blueprint-share-user) | Share a blueprint with one or more users |
| [`lanista blueprint unshare group`](./cli/blueprint.md#lanista-blueprint-unshare-group) | Unshare a blueprint from one or more groups |
| [`lanista blueprint unshare user`](./cli/blueprint.md#lanista-blueprint-unshare-user) | Unshare a blueprint from one or more users |
| [`lanista blueprint update`](./cli/blueprint.md#lanista-blueprint-update) | Update fields on a local blueprint |

### cluster

Use Lanista on a Proxmox cluster

| Command | What it does |
| --- | --- |
| [`lanista cluster check`](./cli/cluster.md#lanista-cluster-check) | Check that the cluster has what Lanista needs (admin only) |
| [`lanista cluster setup`](./cli/cluster.md#lanista-cluster-setup) | Set up the networks of the cluster (admin only) |
| [`lanista cluster status`](./cli/cluster.md#lanista-cluster-status) | Show the nodes, and which VM runs where |

### completion

Generate the autocompletion script for the specified shell

| Command | What it does |
| --- | --- |
| [`lanista completion bash`](./cli/completion.md#lanista-completion-bash) | Generate the autocompletion script for bash |
| [`lanista completion fish`](./cli/completion.md#lanista-completion-fish) | Generate the autocompletion script for fish |
| [`lanista completion powershell`](./cli/completion.md#lanista-completion-powershell) | Generate the autocompletion script for powershell |
| [`lanista completion zsh`](./cli/completion.md#lanista-completion-zsh) | Generate the autocompletion script for zsh |

### config

Show or change the settings of this client

| Command | What it does |
| --- | --- |
| [`lanista config`](./cli/config.md) | Show or change the settings of this client |
| [`lanista config set`](./cli/config.md#lanista-config-set) | Change a setting |
| [`lanista config unset`](./cli/config.md#lanista-config-unset) | Remove a setting, so that its default counts |

### connect

Show how to reach the machines of a range, or log in to one

| Command | What it does |
| --- | --- |
| [`lanista connect`](./cli/connect.md) | Show how to reach the machines of a range, or log in to one |

### diagnostics

Get system diagnostics from the Lanista server

| Command | What it does |
| --- | --- |
| [`lanista diagnostics`](./cli/diagnostics.md) | Get system diagnostics from the Lanista server |

### exercise

Objectives and scoring for ranges

| Command | What it does |
| --- | --- |
| [`lanista exercise assign`](./cli/exercise.md#lanista-exercise-assign) | Set the ranges that play an exercise (admin; replaces the list) |
| [`lanista exercise export`](./cli/exercise.md#lanista-exercise-export) | Print the challenges as CSV for CTFd's importer (admin; contains the answers) |
| [`lanista exercise hint`](./cli/exercise.md#lanista-exercise-hint) | Reveal a hint; its cost is deducted from the objective |
| [`lanista exercise list`](./cli/exercise.md#lanista-exercise-list) | List the exercises you can see |
| [`lanista exercise rm`](./cli/exercise.md#lanista-exercise-rm) | Delete an exercise and its scores (admin) |
| [`lanista exercise scoreboard`](./cli/exercise.md#lanista-exercise-scoreboard) | Show the ranking |
| [`lanista exercise set`](./cli/exercise.md#lanista-exercise-set) | Create or replace an exercise (admin) |
| [`lanista exercise show`](./cli/exercise.md#lanista-exercise-show) | Show the objectives and your range's progress |
| [`lanista exercise submit`](./cli/exercise.md#lanista-exercise-submit) | Submit an answer |

### git

Repositories for everybody, with one optional Git server

| Command | What it does |
| --- | --- |
| [`lanista git deploy`](./cli/git.md#lanista-git-deploy) | Deploy, update or repair the Git server (admin) |
| [`lanista git login`](./cli/git.md#lanista-git-login) | Let git on this computer use your Lanista login |
| [`lanista git logs`](./cli/git.md#lanista-git-logs) | Show the log of the last deploy (admin) |
| [`lanista git open`](./cli/git.md#lanista-git-open) | Open the Git server in your browser |
| [`lanista git remove`](./cli/git.md#lanista-git-remove) | Delete the Git server with all repositories (admin) |
| [`lanista git status`](./cli/git.md#lanista-git-status) | Show whether the Git server runs, and where |
| [`lanista git sync`](./cli/git.md#lanista-git-sync) | Update accounts and groups on the Git server now (admin) |
| [`lanista git update`](./cli/git.md#lanista-git-update) | Install the newest security fixes of GitLab (admin) |

### golden

Save a deployed range and deploy copies of it in minutes

| Command | What it does |
| --- | --- |
| [`lanista golden apply`](./cli/golden.md#lanista-golden-apply) | Make the current range use a golden range (replaces its config) |
| [`lanista golden create`](./cli/golden.md#lanista-golden-create) | Save the current range (power its VMs off first) |
| [`lanista golden list`](./cli/golden.md#lanista-golden-list) | List golden ranges |
| [`lanista golden rm`](./cli/golden.md#lanista-golden-rm) | Delete a golden range and its templates |

### groups

Perform actions related to groups

| Command | What it does |
| --- | --- |
| [`lanista groups add range`](./cli/groups.md#lanista-groups-add-range) | Grant group access to range(s) |
| [`lanista groups add user`](./cli/groups.md#lanista-groups-add-user) | Add user(s) to a group |
| [`lanista groups create`](./cli/groups.md#lanista-groups-create) | Create a new group |
| [`lanista groups delete`](./cli/groups.md#lanista-groups-delete) | Delete a group |
| [`lanista groups list`](./cli/groups.md#lanista-groups-list) | List all groups |
| [`lanista groups members`](./cli/groups.md#lanista-groups-members) | List group members |
| [`lanista groups ranges`](./cli/groups.md#lanista-groups-ranges) | List group accessible ranges |
| [`lanista groups remove range`](./cli/groups.md#lanista-groups-remove-range) | Revoke group access from range(s) |
| [`lanista groups remove user`](./cli/groups.md#lanista-groups-remove-user) | Remove user(s) from a group |

### guacamole

All your machines in the browser, with one optional VM for the whole server

| Command | What it does |
| --- | --- |
| [`lanista guacamole deploy`](./cli/guacamole.md#lanista-guacamole-deploy) | Deploy, update or repair Guacamole (admin) |
| [`lanista guacamole logs`](./cli/guacamole.md#lanista-guacamole-logs) | Show the log of the last deploy (admin) |
| [`lanista guacamole open`](./cli/guacamole.md#lanista-guacamole-open) | Open Guacamole, or one machine in it, in your browser |
| [`lanista guacamole remove`](./cli/guacamole.md#lanista-guacamole-remove) | Delete Guacamole's VM and all recordings (admin) |
| [`lanista guacamole settings`](./cli/guacamole.md#lanista-guacamole-settings) | Show the settings, or change those you give (admin) |
| [`lanista guacamole status`](./cli/guacamole.md#lanista-guacamole-status) | Show whether Guacamole runs, and its settings |
| [`lanista guacamole sync`](./cli/guacamole.md#lanista-guacamole-sync) | Update the machines and permissions in Guacamole now (admin) |

### invite

Links with which people make their own accounts (admin only)

| Command | What it does |
| --- | --- |
| [`lanista invite create`](./cli/invite.md#lanista-invite-create) | Make a link to share |
| [`lanista invite list`](./cli/invite.md#lanista-invite-list) | Show the links |
| [`lanista invite rm`](./cli/invite.md#lanista-invite-rm) | Delete a link. Accounts and requests that were made with it stay |

### mcp

Let an AI assistant use Lanista (MCP server)

| Command | What it does |
| --- | --- |
| [`lanista mcp`](./cli/mcp.md) | Let an AI assistant use Lanista (MCP server) |

### power

Control the power state of range VMs

| Command | What it does |
| --- | --- |
| [`lanista power off`](./cli/power.md#lanista-power-off) | Power off range VMs at once, like pulling the plug (use shutdown when you can) |
| [`lanista power on`](./cli/power.md#lanista-power-on) | Power on range VMs |
| [`lanista power restart`](./cli/power.md#lanista-power-restart) | Restart range VMs cleanly |
| [`lanista power shutdown`](./cli/power.md#lanista-power-shutdown) | Shut down range VMs cleanly |

### quotas

Perform actions related to quotas

| Command | What it does |
| --- | --- |
| [`lanista quotas group reset`](./cli/quotas.md#lanista-quotas-group-reset) | Remove group default quotas (admin only) |
| [`lanista quotas group set`](./cli/quotas.md#lanista-quotas-group-set) | Set group default quotas (admin only) |
| [`lanista quotas user reset`](./cli/quotas.md#lanista-quotas-user-reset) | Remove per-user quota overrides (admin only) |
| [`lanista quotas user set`](./cli/quotas.md#lanista-quotas-user-set) | Set per-user quota overrides (admin only) |
| [`lanista quotas view`](./cli/quotas.md#lanista-quotas-view) | View effective quotas and current usage |

### range

Perform actions on your range

| Command | What it does |
| --- | --- |
| [`lanista range abort`](./cli/range.md#lanista-range-abort) | Kill the ansible process deploying a range |
| [`lanista range accessible`](./cli/range.md#lanista-range-accessible) | List all ranges accessible to the current user |
| [`lanista range assign`](./cli/range.md#lanista-range-assign) | Assign a range to a user (admin only) |
| [`lanista range auto-shutdown get`](./cli/range.md#lanista-range-auto-shutdown-get) | Get current range auto-shutdown settings |
| [`lanista range auto-shutdown reset`](./cli/range.md#lanista-range-auto-shutdown-reset) | Reset range auto-shutdown timeout to server default |
| [`lanista range auto-shutdown set`](./cli/range.md#lanista-range-auto-shutdown-set) | Set range auto-shutdown timeout |
| [`lanista range config add-vm`](./cli/range.md#lanista-range-config-add-vm) | Add a VM to the range config |
| [`lanista range config edit`](./cli/range.md#lanista-range-config-edit) | Edit the range configuration in an editor |
| [`lanista range config edit-vm`](./cli/range.md#lanista-range-config-edit-vm) | Change a VM in the range config |
| [`lanista range config get`](./cli/range.md#lanista-range-config-get) | Get the current Lanista range configuration for a user |
| [`lanista range config rm-vm`](./cli/range.md#lanista-range-config-rm-vm) | Remove a VM from the range config |
| [`lanista range config router`](./cli/range.md#lanista-range-config-router) | Set the CPU, RAM and node of the range's router |
| [`lanista range config rule add`](./cli/range.md#lanista-range-config-rule-add) | Add a rule |
| [`lanista range config rule list`](./cli/range.md#lanista-range-config-rule-list) | Show the rules |
| [`lanista range config rule rm`](./cli/range.md#lanista-range-config-rule-rm) | Remove a rule |
| [`lanista range config set`](./cli/range.md#lanista-range-config-set) | Set the configuration for a range |
| [`lanista range config traffic`](./cli/range.md#lanista-range-config-traffic) | Allow or block traffic between the range's networks and to the internet |
| [`lanista range create`](./cli/range.md#lanista-range-create) | Create a new range |
| [`lanista range default get`](./cli/range.md#lanista-range-default-get) | Get the default range ID for a user |
| [`lanista range default set`](./cli/range.md#lanista-range-default-set) | Set the default range ID for a user |
| [`lanista range deploy`](./cli/range.md#lanista-range-deploy) | Deploy a range, running specific tags if specified |
| [`lanista range errors`](./cli/range.md#lanista-range-errors) | Parse the latest deploy logs from your range and print any non-ignored fatal errors |
| [`lanista range etc-hosts`](./cli/range.md#lanista-range-etc-hosts) | Get an /etc/hosts formatted file for all hosts in the range |
| [`lanista range expire`](./cli/range.md#lanista-range-expire) | Delete all VMs of a range at a date (its end date) |
| [`lanista range expire off`](./cli/range.md#lanista-range-expire-off) | Remove the end date |
| [`lanista range expire set`](./cli/range.md#lanista-range-expire-set) | Set the end date |
| [`lanista range gettags`](./cli/range.md#lanista-range-gettags) | Get the ansible tags available for use with deploy |
| [`lanista range inventory`](./cli/range.md#lanista-range-inventory) | Get the ansible inventory file for a range |
| [`lanista range link add`](./cli/range.md#lanista-range-link-add) | Link this range to another range |
| [`lanista range link apply`](./cli/range.md#lanista-range-link-apply) | Re-apply this range's links to its router (no VM changes) |
| [`lanista range link approve`](./cli/range.md#lanista-range-link-approve) | Approve a link that another user created to your range |
| [`lanista range link list`](./cli/range.md#lanista-range-link-list) | List the links of this range |
| [`lanista range link rm`](./cli/range.md#lanista-range-link-rm) | Remove a link |
| [`lanista range link test`](./cli/range.md#lanista-range-link-test) | Try a link's rules live, from inside the VMs |
| [`lanista range list`](./cli/range.md#lanista-range-list) | List details about your range (alias: status) |
| [`lanista range logs`](./cli/range.md#lanista-range-logs) | Get the latest deploy logs from your range |
| [`lanista range machine-credentials`](./cli/range.md#lanista-range-machine-credentials) | Download a range's machine credentials as a ZIP |
| [`lanista range plan`](./cli/range.md#lanista-range-plan) | Show what a deploy would change, without changing anything |
| [`lanista range rdp`](./cli/range.md#lanista-range-rdp) | Get a zip of RDP configuration files for all Windows hosts in a range |
| [`lanista range revoke`](./cli/range.md#lanista-range-revoke) | Revoke range access from a user (admin only) |
| [`lanista range rm`](./cli/range.md#lanista-range-rm) | Destroy all VMs in your range (keeps range) |
| [`lanista range rm-range`](./cli/range.md#lanista-range-rm-range) | Delete your range object from database and optionally destroy all VMs |
| [`lanista range schedule`](./cli/range.md#lanista-range-schedule) | Turn the VMs of a range on and off at fixed times |
| [`lanista range schedule off`](./cli/range.md#lanista-range-schedule-off) | Remove the schedule |
| [`lanista range schedule set`](./cli/range.md#lanista-range-schedule-set) | Set the times and days |
| [`lanista range tailscale`](./cli/range.md#lanista-range-tailscale) | Show the Tailscale status of the range router |
| [`lanista range taskoutput`](./cli/range.md#lanista-range-taskoutput) | Get the output of a task by name from the latest deploy logs |
| [`lanista range update`](./cli/range.md#lanista-range-update) | Update label fields on a range (name, description, purpose) |
| [`lanista range users`](./cli/range.md#lanista-range-users) | List users with access to a range (admin only) |
| [`lanista range wireguard config`](./cli/range.md#lanista-range-wireguard-config) | Print (or save with -o) the config of one inbound WireGuard client |
| [`lanista range wireguard list`](./cli/range.md#lanista-range-wireguard-list) | List the inbound WireGuard clients of the range |

### signup

Make your own account with a link from an admin

| Command | What it does |
| --- | --- |
| [`lanista signup`](./cli/signup.md) | Make your own account with a link from an admin |

### snapshots

Manage snapshots for VMs

| Command | What it does |
| --- | --- |
| [`lanista snapshots create`](./cli/snapshots.md#lanista-snapshots-create) | Create a snapshot for VMs |
| [`lanista snapshots list`](./cli/snapshots.md#lanista-snapshots-list) | List snapshots for VMs |
| [`lanista snapshots revert`](./cli/snapshots.md#lanista-snapshots-revert) | revert VM(s) to a snapshot |
| [`lanista snapshots rm`](./cli/snapshots.md#lanista-snapshots-rm) | rm a snapshot |

### source

Manage sources

| Command | What it does |
| --- | --- |
| [`lanista source add`](./cli/source.md#lanista-source-add) | Register a source or manage what's installed from an existing one |
| [`lanista source list`](./cli/source.md#lanista-source-list) | List registered sources, or show details for one |
| [`lanista source rm`](./cli/source.md#lanista-source-rm) | Delete a source (its registration + blueprints; installed templates/roles stay) |
| [`lanista source set-url`](./cli/source.md#lanista-source-set-url) | Repoint a git source's remote URL and/or tracked ref |
| [`lanista source sync`](./cli/source.md#lanista-source-sync) | Re-pull a git source and refresh its catalog |
| [`lanista source update`](./cli/source.md#lanista-source-update) | Replace an upload source's content |

### tailnet

Private networks that connect your devices, ranges and shared services

| Command | What it does |
| --- | --- |
| [`lanista tailnet create`](./cli/tailnet.md#lanista-tailnet-create) | Create a tailnet (admin) |
| [`lanista tailnet devices`](./cli/tailnet.md#lanista-tailnet-devices) | List devices (admins: all, others: their own and the services) |
| [`lanista tailnet join`](./cli/tailnet.md#lanista-tailnet-join) | Get the command that adds a device |
| [`lanista tailnet list`](./cli/tailnet.md#lanista-tailnet-list) | List the tailnets you can use |
| [`lanista tailnet remove-device`](./cli/tailnet.md#lanista-tailnet-remove-device) | Remove a device from a tailnet |
| [`lanista tailnet rm`](./cli/tailnet.md#lanista-tailnet-rm) | Delete a tailnet and disconnect its devices (admin) |
| [`lanista tailnet service add`](./cli/tailnet.md#lanista-tailnet-service-add) | Add or change a service |
| [`lanista tailnet service rm`](./cli/tailnet.md#lanista-tailnet-service-rm) | Remove a service |
| [`lanista tailnet set`](./cli/tailnet.md#lanista-tailnet-set) | Choose the ranges that may join (admin) |

### templates

List, build, add, or get the status of templates

| Command | What it does |
| --- | --- |
| [`lanista templates abort`](./cli/templates.md#lanista-templates-abort) | Kill any running packer processes for the given user (default: calling user) |
| [`lanista templates add`](./cli/templates.md#lanista-templates-add) | Add a template directory to lanista |
| [`lanista templates build`](./cli/templates.md#lanista-templates-build) | Build templates |
| [`lanista templates iso download`](./cli/templates.md#lanista-templates-iso-download) | Have Proxmox download an ISO from a URL into the ISO storage |
| [`lanista templates iso list`](./cli/templates.md#lanista-templates-iso-list) | List ISOs in the Proxmox ISO storage |
| [`lanista templates iso rm`](./cli/templates.md#lanista-templates-iso-rm) | Remove an ISO from the Proxmox ISO storage |
| [`lanista templates iso upload`](./cli/templates.md#lanista-templates-iso-upload) | Upload a local ISO to the Proxmox ISO storage (resumable, checksum-verified) |
| [`lanista templates list`](./cli/templates.md#lanista-templates-list) | List all templates |
| [`lanista templates logs`](./cli/templates.md#lanista-templates-logs) | Get the latest packer logs |
| [`lanista templates rm`](./cli/templates.md#lanista-templates-rm) | Remove a template for the given user (default: calling user) |
| [`lanista templates status`](./cli/templates.md#lanista-templates-status) | Get templates being built |

### testing

Control the testing state of the range

| Command | What it does |
| --- | --- |
| [`lanista testing allow`](./cli/testing.md#lanista-testing-allow) | allow a domain, IP, or file containing domains and IPs during testing |
| [`lanista testing deny`](./cli/testing.md#lanista-testing-deny) | deny a previously allowed domain, IP, or file containing domains and IPs during testing |
| [`lanista testing start`](./cli/testing.md#lanista-testing-start) | Snapshot all testing VMs and block all outbound connections and DNS from testing VMs |
| [`lanista testing status`](./cli/testing.md#lanista-testing-status) | Get the current testing status as well as any allowed domains and IPs (alias: list) |
| [`lanista testing stop`](./cli/testing.md#lanista-testing-stop) | Revert all testing VMs and enable all outbound connections and DNS from testing VMs |
| [`lanista testing update`](./cli/testing.md#lanista-testing-update) | Perform a Windows update on a VM or group of VMs |

### update

Update the Lanista client

| Command | What it does |
| --- | --- |
| [`lanista update client`](./cli/update.md#lanista-update-client) | Update this Lanista client from the GitHub releases |

### users

Perform actions related to users

| Command | What it does |
| --- | --- |
| [`lanista users add`](./cli/users.md#lanista-users-add) | Add a user to Lanista |
| [`lanista users apikey`](./cli/users.md#lanista-users-apikey) | Get a new Lanista apikey for a user |
| [`lanista users approve`](./cli/users.md#lanista-users-approve) | Make the accounts of people who asked for one (admin only) |
| [`lanista users creds get`](./cli/users.md#lanista-users-creds-get) | Get Proxmox credentials for a user |
| [`lanista users creds set`](./cli/users.md#lanista-users-creds-set) | Set the proxmox password for a Lanista user |
| [`lanista users demote`](./cli/users.md#lanista-users-demote) | Make an admin a normal user |
| [`lanista users list`](./cli/users.md#lanista-users-list) | List information about a user (alias: status) |
| [`lanista users promote`](./cli/users.md#lanista-users-promote) | Make a user an admin of Lanista |
| [`lanista users reject`](./cli/users.md#lanista-users-reject) | Refuse people who asked for an account (admin only) |
| [`lanista users rm`](./cli/users.md#lanista-users-rm) | Remove a user from Lanista |
| [`lanista users waiting`](./cli/users.md#lanista-users-waiting) | Show who asked for an account with an invite link (admin only) |
| [`lanista users wireguard`](./cli/users.md#lanista-users-wireguard) | Get the Lanista wireguard configuration for a user |

### version

Prints the version of this lanista binary

| Command | What it does |
| --- | --- |
| [`lanista version`](./cli/version.md) | Prints the version of this lanista binary |

### vm

Perform actions on VMs

| Command | What it does |
| --- | --- |
| [`lanista vm console`](./cli/vm.md#lanista-vm-console) | Print the link to a VM's screen, to use when the network or login of the VM is broken |
| [`lanista vm destroy`](./cli/vm.md#lanista-vm-destroy) | Destroy a VM |

<!-- nav -->
---

← [Range Configuration](../configuration.md) · [All pages](../../README.md) · [Network and services](../infrastructure-operations/README.md) →
<!-- /nav -->
