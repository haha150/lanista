---
title: "⌨️ CLI"
---

# CLI reference

Generated from the client: do not edit, run `make cli-docs`.

```text

Lanista is a CLI application to control a Lanista server
This application can manage users as well as ranges.

Lanista is a project to enable teams to quickly and
safely deploy test environments (ranges) to test tools and
techniques against representative virtual machines.

Free software under the AGPL-3.0. Source code: https://github.com/haha150/lanista

Usage:
  lanista [command]

Available Commands:
  activity    Who did what: deployed, deleted, shared, … (admin only)
  alerts      What needs an admin: full disks, failed backups, new versions (admin only)
  ansible     Perform actions related to ansible roles and collections
  antisandbox Make Windows VMs look like real PCs, for malware analysis
  apikey      Store your Lanista API key in the system keyring
  backup      Backups of Lanista itself (admin only)
  blueprint   Perform actions related to blueprints
  cluster     Use Lanista on a Proxmox cluster
  completion  Generate the autocompletion script for the specified shell
  config      Show or change the settings of this client
  connect     Show how to reach the machines of a range, or log in to one
  diagnostics Get system diagnostics from the Lanista server
  exercise    Objectives and scoring for ranges
  git         Repositories for everybody, with one optional Git server
  golden      Save a deployed range and deploy copies of it in minutes
  groups      Perform actions related to groups
  guacamole   All your machines in the browser, with one optional VM for the whole server
  invite      Links with which people make their own accounts (admin only)
  mcp         Let an AI assistant use Lanista (MCP server)
  power       Control the power state of range VMs
  quotas      Perform actions related to quotas
  range       Perform actions on your range
  signup      Make your own account with a link from an admin
  snapshots   Manage snapshots for VMs
  source      Manage sources
  tailnet     Private networks that connect your devices, ranges and shared services
  templates   List, build, add, or get the status of templates
  testing     Control the testing state of the range
  update      Update the Lanista client
  users       Perform actions related to users
  version     Prints the version of this lanista binary
  vm          Perform actions on VMs

Flags:
      --config string   config file (default is $HOME/.config/lanista/config.yml)
  -h, --help            help for lanista
      --json            format output as json
      --proxy string    HTTP(S) Proxy URL
  -r, --range string    A range ID to operate on (uses default range if not specified)
      --url string      Server Host URL (default "https://198.51.100.1:8080")
  -u, --user string     A user ID to impersonate (only available to admins)
      --verbose         verbose client output
      --verify          verify the HTTPS certificate of the Lanista server
```

### `lanista activity`

```text
Who did what: deployed, deleted, shared, … (admin only)

The newest is at the end. Every change through the command line, the web UI and the API is kept for a year.

Usage:
  lanista activity [flags]

Examples:
  lanista activity --by BOB
  lanista activity --about RANGE1 -n 500

Flags:
      --about string   only what was done to this range
      --by string      only what this user did
  -h, --help           help for activity
  -n, --number int     how many lines, 1000 at most (default 50)
```

### `lanista alerts`

```text
What needs an admin: full disks, failed backups, new versions (admin only).

Lanista looks every ten minutes, and can send alerts by e-mail, Discord, Slack, Teams, Telegram and more.

Usage:
  lanista alerts [command]

Available Commands:
  add         Send alerts to this address too
  rm          Stop sending alerts to an address
  status      Show the alerts, how full the disks are, and where alerts are sent
  test        Send a test message to all addresses

Flags:
  -h, --help   help for alerts
```

#### `lanista alerts add`

```text
Send alerts to this address too. It gets a test message, and is only added when that works.

The addresses are those of `notify.urls` in a range config. Without one the command asks for it,
so that a password in it does not get into the history of your shell.

Usage:
  lanista alerts add [address] [flags]

Examples:
  lanista alerts add 'smtp://user:password@mail.example.com:587/?fromAddress=lanista@example.com&toAddresses=me@example.com'
  lanista alerts add 'discord://token@webhookid'

Flags:
  -h, --help   help for add
```

#### `lanista alerts rm`

```text
Stop sending alerts to an address

Usage:
  lanista alerts rm <id> [flags]

Aliases:
  rm, remove

Flags:
  -h, --help   help for rm
```

#### `lanista alerts status`

```text
Show the alerts, how full the disks are, and where alerts are sent.

Ends with an error when there is a problem.

Usage:
  lanista alerts status [flags]

Aliases:
  status, list

Flags:
  -h, --help   help for status
```

#### `lanista alerts test`

```text
Send a test message to all addresses

Usage:
  lanista alerts test [flags]

Flags:
  -h, --help   help for test
```

### `lanista ansible`

```text
Perform actions related to ansible roles and collections

Usage:
  lanista ansible [command]

Available Commands:
  collection  Perform actions related to ansible collections
  role        Perform actions related to ansible roles

Flags:
  -h, --help   help for ansible
```

#### `lanista ansible collection`

```text
Perform actions related to ansible collections

Usage:
  lanista ansible collection [command]

Aliases:
  collection, collections

Available Commands:
  add         Add an ansible collection to the lanista host
  list        List available user Ansible collections on the Lanista host
  rm          Remove an ansible collection from the lanista host

Flags:
  -h, --help   help for collection
```

##### `lanista ansible collection add`

```text
Specify a collection name (to pull from galaxy.ansible.com), or a URL to a tar.gz collection artifact

Usage:
  lanista ansible collection add [flags]

Flags:
  -f, --force            force the collection to be added
  -g, --global           install the collection for all users
  -h, --help             help for add
      --version string   the collection version to install
```

##### `lanista ansible collection list`

```text
Get the name and version of available ansible collections on the Lanista host installed by the user (default Ansible collections are not shown)

Usage:
  lanista ansible collection list [flags]

Flags:
  -h, --help   help for list
```

##### `lanista ansible collection rm`

```text
Specify a collection FQCN (namespace.name) to remove from the lanista host. ansible-galaxy has no collection remove, so Lanista deletes the collection's directory.

Usage:
  lanista ansible collection rm <collection> [flags]

Aliases:
  rm, remove, del

Flags:
  -g, --global   remove the collection installed for all users (admin only)
  -h, --help     help for rm
```

#### `lanista ansible role`

```text
Perform actions related to ansible roles

Usage:
  lanista ansible role [command]

Aliases:
  role, roles

Available Commands:
  add         Add an ansible role to the lanista host
  list        List available Ansible roles on the Lanista host
  rm          Remove an ansible role from the lanista host
  scope       Move or copy roles between global and local scopes

Flags:
  -h, --help   help for role
```

##### `lanista ansible role add`

```text
Specify a role name (to pull from galaxy.ansible.com), a URL, or a local path to a role directory

Usage:
  lanista ansible role add <rolename | roleurl | -d directory> [flags]

Flags:
  -d, --directory string   the path to the local directory of the role to install
  -f, --force              force the role to be added
  -g, --global             install the role for all users
  -h, --help               help for add
      --version string     the role version to install
```

##### `lanista ansible role list`

```text
Get the name and version of available ansible roles on the Lanista host

Usage:
  lanista ansible role list [flags]

Aliases:
  list, status, get

Flags:
  -h, --help   help for list
```

##### `lanista ansible role rm`

```text
Specify a role name to remove from the lanista host

Usage:
  lanista ansible role rm <rolename> [flags]

Aliases:
  rm, remove, del

Flags:
  -d, --directory string   the path to the local directory of the role to install
  -f, --force              force the role to be added
  -g, --global             install the role for all users
  -h, --help               help for rm
      --version string     the role version to install
```

##### `lanista ansible role scope`

```text
Move or copy one or more Ansible roles between global (all users) and local (current user) installation scopes. Provide scope as 'global' or 'local', followed by a comma-separated list of role names.

Usage:
  lanista ansible role scope <global|local> <rolename>[,<rolename>,...] [flags]

Flags:
  -c, --copy   copy the role instead of moving it (keeps the source)
  -h, --help   help for scope
```

### `lanista antisandbox`

```text
Some malware does nothing when it notices that it runs in a VM. These commands give Windows VMs the
hardware of a real PC and remove the drivers and programs of a VM, also the guest agent.

Do it last, when the VMs have everything they need: deploys leave these VMs alone afterwards. Only a
custom build of QEMU could hide everything; `lanista antisandbox status` lists what is still visible.

Usage:
  lanista antisandbox [command]

Aliases:
  antisandbox, anti-sandbox

Available Commands:
  disable     Go back to the snapshot from before (what happened in the VMs since then is lost)
  enable      Make VMs look like real PCs (a few minutes, they restart several times)
  profiles    List the PCs that a VM can look like
  status      Show which VMs look like real PCs, and what is still visible

Flags:
  -h, --help   help for antisandbox
```

#### `lanista antisandbox disable`

```text
Go back to the snapshot from before (what happened in the VMs since then is lost)

Usage:
  lanista antisandbox disable [flags]

Flags:
  -h, --help          help for disable
  -n, --name string   names or IDs of the VMs, separated by commas
      --no-prompt     skip the confirmation prompt
```

#### `lanista antisandbox enable`

```text
Make VMs look like real PCs (a few minutes, they restart several times)

Usage:
  lanista antisandbox enable [flags]

Examples:
  lanista antisandbox enable -n JD-win11 --drop-files --browser-data
  lanista antisandbox status --follow
  lanista testing start

Flags:
      --browser-data                           also fill the history and favorites of Edge and Chrome
      --drop-files                             also make documents and pictures, as on a used PC
  -h, --help                                   help for enable
  -n, --name string                            names or IDs of the VMs, separated by commas
      --org string                             the organization that Windows is registered to
      --owner string                           who Windows is registered to (default: a made-up name)
      --profile lanista antisandbox profiles   the PC that they look like, see lanista antisandbox profiles (default "dell-optiplex")
```

#### `lanista antisandbox profiles`

```text
List the PCs that a VM can look like

Usage:
  lanista antisandbox profiles [flags]

Flags:
  -h, --help   help for profiles
```

#### `lanista antisandbox status`

```text
Show which VMs look like real PCs, and what is still visible

Usage:
  lanista antisandbox status [flags]

Flags:
  -f, --follow   wait until all VMs are finished
  -h, --help     help for status
```

### `lanista apikey`

```text
This command stores the Lanista API key in the system
keyring. This is implemented differently on different OS's but
is more secure than writing unencrypted to a file.

Usage:
  lanista apikey [flags]

Flags:
  -h, --help   help for apikey
```

### `lanista backup`

```text
Backups of Lanista itself: users, ranges, settings, roles, templates and keys, but not the VMs (admin only).

Turn them on, and put one back, on the server:

  sudo lanista-server --backup-daily FOLDER
  sudo lanista-server --restore FILE

Usage:
  lanista backup [command]

Available Commands:
  run         Make a backup now, in the folder of the daily backups
  status      Show whether there are daily backups, and how the last one went

Flags:
  -h, --help   help for backup
```

#### `lanista backup run`

```text
Make a backup now, in the folder of the daily backups

Usage:
  lanista backup run [flags]

Flags:
  -h, --help   help for run
```

#### `lanista backup status`

```text
Show whether there are daily backups, and how the last one went.

Ends with an error when the last one failed or is more than two days old.

Usage:
  lanista backup status [flags]

Flags:
  -h, --help   help for status
```

### `lanista blueprint`

```text
Perform actions related to blueprints

Usage:
  lanista blueprint [command]

Aliases:
  blueprint, blueprints

Available Commands:
  access      Inspect blueprint access (users + groups)
  apply       Apply a blueprint configuration to a range
  config      Get or set blueprint configuration content
  create      Create a new blueprint (empty, from a range, copied, or imported)
  export      Export a blueprint bundle to a gzipped tarball
  info        Show blueprint metadata and dependency status
  install     Install galaxy/git role dependencies for a blueprint
  list        List all blueprints you can access
  rm          Delete a blueprint you own
  share       Share a blueprint with groups or users
  unshare     Remove blueprint sharing from groups or users
  update      Update fields on a local blueprint

Flags:
  -h, --help   help for blueprint
```

#### `lanista blueprint access`

```text
Inspect blueprint access (users + groups)

Usage:
  lanista blueprint access [blueprintID] [flags]
  lanista blueprint access [command]

Available Commands:
  groups      List shared groups and their users for a blueprint
  users       List users with access to a blueprint

Flags:
  -h, --help   help for access
```

##### `lanista blueprint access groups`

```text
List shared groups and their users for a blueprint

Usage:
  lanista blueprint access groups [blueprintID] [flags]

Aliases:
  groups, group

Flags:
  -h, --help   help for groups
```

##### `lanista blueprint access users`

```text
List users with access to a blueprint

Usage:
  lanista blueprint access users [blueprintID] [flags]

Aliases:
  users, user

Flags:
  -h, --help   help for users
```

#### `lanista blueprint apply`

```text
Apply a blueprint configuration to a range

Usage:
  lanista blueprint apply [blueprintID] [flags]

Flags:
      --force                 force apply even when testing is enabled on the target range
  -h, --help                  help for apply
  -t, --target-range string   target rangeID
```

#### `lanista blueprint config`

```text
Get or set blueprint configuration content

Usage:
  lanista blueprint config [command]

Available Commands:
  edit        Edit a blueprint's range config in an editor
  get         Get the raw configuration for a blueprint
  set         Replace a blueprint's range config from a file

Flags:
  -h, --help   help for config
```

##### `lanista blueprint config edit`

```text
Edit a blueprint's range config either in a built-in TUI editor or an
external editor specified by --editor. Mirrors 'lanista range config edit'.

Editor selection: --editor, then $LANISTA_EDITOR, then the built-in TUI editor.

For metadata edits (name, description, tags, etc.), use 'lanista blueprint update'.

Usage:
  lanista blueprint config edit <blueprintID> [flags]

Flags:
  -e, --editor string   external editor to use (e.g., vim, nano, code); overrides $LANISTA_EDITOR
  -h, --help            help for edit
```

##### `lanista blueprint config get`

```text
Get the raw configuration for a blueprint

Usage:
  lanista blueprint config get [blueprintID] [flags]

Flags:
  -h, --help   help for get
```

##### `lanista blueprint config set`

```text
Replace a blueprint's range config from a file

Usage:
  lanista blueprint config set <blueprintID> [flags]

Flags:
  -f, --file string   path to the YAML config file to upload
  -h, --help          help for set
```

#### `lanista blueprint create`

```text
Create a new blueprint (empty, from a range, copied, or imported)

Usage:
  lanista blueprint create [flags]

Aliases:
  create, save

Flags:
      --config string                seed range-config.yml from this file (from-scratch only)
  -d, --description string           blueprint description
  -b, --from-blueprint string        source blueprintID to copy from
  -s, --from-range string            source rangeID to create from
  -h, --help                         help for create
      --id string                    blueprint ID for the new blueprint
      --import string                path to an exported blueprint tarball
      --min-lanista-version string   minimum Lanista version
  -n, --name string                  blueprint display name
      --tag strings                  tag (repeatable, or comma-separated: --tag a,b,c)
      --version string               semver version
```

#### `lanista blueprint export`

```text
Export a self-contained blueprint bundle as a gzipped tarball.

The bundle includes the range config, pinned requirements.yml, copies of every
local role, copies of every template's HCL build dir, and any subscription
references. Subscription role bytes are NOT included.

The exported tarball can be imported on another Lanista instance via
'lanista blueprint import'.

Usage:
  lanista blueprint export <id> [flags]

Flags:
  -h, --help            help for export
  -o, --output string   Output path (default <id>.tar.gz)
```

#### `lanista blueprint info`

```text
Show blueprint metadata and dependency status

Usage:
  lanista blueprint info <id> [flags]

Aliases:
  info, describe

Flags:
  -h, --help   help for info
```

#### `lanista blueprint install`

```text
Install the galaxy/git role dependencies a blueprint declares.

Idempotent — re-running on a fully-installed blueprint is fast.

Works on local blueprints (e.g. 'my-lab') OR slug-prefixed source-blueprints (e.g. 'bsl/goad').

Usage:
  lanista blueprint install <id> [flags]

Flags:
      --force-roles   overwrite already-installed roles
      --global        admin only: install the source's roles and collections for all users
  -h, --help          help for install
```

#### `lanista blueprint list`

```text
List all blueprints you can access

Usage:
  lanista blueprint list [flags]

Aliases:
  list, status, get, ls

Flags:
  -h, --help         help for list
      --tag string   filter blueprints by tag
```

#### `lanista blueprint rm`

```text
Delete a blueprint you own

Usage:
  lanista blueprint rm [blueprintID] [flags]

Aliases:
  rm, delete, remove

Flags:
  -h, --help        help for rm
      --no-prompt   skip the confirmation prompt
```

#### `lanista blueprint share`

```text
Share a blueprint with groups or users

Usage:
  lanista blueprint share [command]

Available Commands:
  group       Share a blueprint with one or more groups
  user        Share a blueprint with one or more users

Flags:
  -h, --help   help for share
```

##### `lanista blueprint share group`

```text
Share a blueprint with one or more groups

Usage:
  lanista blueprint share group [blueprintID] [groupName(s)...] [flags]

Aliases:
  group, groups

Flags:
  -h, --help   help for group
```

##### `lanista blueprint share user`

```text
Share a blueprint with one or more users

Usage:
  lanista blueprint share user [blueprintID] [userID(s)...] [flags]

Aliases:
  user, users

Flags:
  -h, --help   help for user
```

#### `lanista blueprint unshare`

```text
Remove blueprint sharing from groups or users

Usage:
  lanista blueprint unshare [command]

Available Commands:
  group       Unshare a blueprint from one or more groups
  user        Unshare a blueprint from one or more users

Flags:
  -h, --help   help for unshare
```

##### `lanista blueprint unshare group`

```text
Unshare a blueprint from one or more groups

Usage:
  lanista blueprint unshare group [blueprintID] [groupName(s)...] [flags]

Aliases:
  group, groups

Flags:
  -h, --help   help for group
```

##### `lanista blueprint unshare user`

```text
Unshare a blueprint from one or more users

Usage:
  lanista blueprint unshare user [blueprintID] [userID(s)...] [flags]

Aliases:
  user, users

Flags:
  -h, --help   help for user
```

#### `lanista blueprint update`

```text
Update fields on a local blueprint. Pass an empty string to clear a
field. For interactive editing of the YAML config, use 'lanista blueprint config edit'.

Usage:
  lanista blueprint update <id> [flags]

Flags:
      --clear-tags                   remove all tags
      --description string           blueprint description
  -h, --help                         help for update
      --min-lanista-version string   minimum Lanista version
      --name string                  blueprint display name
      --tag strings                  tag (repeatable, or comma-separated: --tag a,b,c)
      --version string               semver version
```

### `lanista cluster`

```text
Use Lanista on a Proxmox cluster.

Lanista is installed on one node, and puts VMs on all of them. Make the cluster and the shared
storage in Proxmox; Lanista sets up the networks.

Usage:
  lanista cluster [command]

Available Commands:
  check       Check that the cluster has what Lanista needs (admin only)
  setup       Set up the networks of the cluster (admin only)
  status      Show the nodes, and which VM runs where

Flags:
  -h, --help   help for cluster
```

#### `lanista cluster check`

```text
Check that the cluster has what Lanista needs, and say what to do where something is missing.

Ends with an error when something is missing (admin only).

Usage:
  lanista cluster check [flags]

Flags:
  -h, --help   help for check
```

#### `lanista cluster setup`

```text
Set up the networks of the cluster (admin only).

Run it after you added a node to the cluster or removed one, and after the server of Lanista
became part of a cluster. Then it also changes the network of the server, moves all VMs to the
new networks and restarts Lanista. It can be repeated at any time.

Usage:
  lanista cluster setup [flags]

Flags:
  -h, --help        help for setup
      --no-prompt   skip the confirmation prompt
```

#### `lanista cluster status`

```text
Show the nodes, and which VM runs where

Usage:
  lanista cluster status [flags]

Aliases:
  status, list

Flags:
  -h, --help   help for status
```

### `lanista config`

```text
The settings of this client on this computer: where the server is, and how to reach it. They are in the file
.config/lanista/config.yml in your home directory. Without a subcommand: show them.

  url     address of the Lanista server
  proxy   address of an HTTP proxy
  verify  true: check the HTTPS certificate of the server
  api_key your API key, for computers without a keyring. It is only sent to the server in the same file

Flags like --url win over the environment (LANISTA_URL and so on), and that over the file.
The config of a range is something else: lanista range config

Usage:
  lanista config [flags]
  lanista config [command]

Available Commands:
  set         Change a setting
  unset       Remove a setting, so that its default counts

Flags:
  -h, --help   help for config
```

#### `lanista config set`

```text
Change a setting: url, proxy, verify or api_key. Makes the file when there is none, and leaves everything else
in it as it is. An address of a server without https:// and port gets https:// and port 8080; a full address stays
as you write it.

Leave out the value of api_key to be asked for it, so that it is not in the history of your shell. The key is not
encrypted in the file, but only you can read it. `lanista apikey` saves it in the keyring of your system instead.

Usage:
  lanista config set <name> [value] [flags]

Examples:
  lanista config set url 203.0.113.5
  lanista config set url https://lanista.example.com:8080
  lanista config set verify true
  lanista config set api_key

Flags:
  -h, --help   help for set
```

#### `lanista config unset`

```text
Remove a setting, so that its default counts

Usage:
  lanista config unset <name> [flags]

Flags:
  -h, --help   help for unset
```

### `lanista connect`

```text
Without a machine: shows how to connect your computer, and every machine's address and login.
With a machine: starts an SSH session, or for Windows saves a remote desktop file and opens it.
The addresses and logins are the ones Lanista sets up; passwords changed on a machine are not known here.

Usage:
  lanista connect [machine] [flags]

Examples:
  lanista connect
  lanista connect web01
  lanista connect web01 --login root --key ~/.ssh/id_ed25519

Flags:
  -h, --help           help for connect
      --key string     the SSH private key to log in with
      --login string   the account to log in with over SSH (default: the one Lanista set up)
```

### `lanista diagnostics`

```text
Get system diagnostics from the Lanista server including:
- CPU information (model and cores)
- Storage pool information (size, used, free, percentage)
- Performance metrics from pveperf (CPU, regex, disk, network)

Usage:
  lanista diagnostics [flags]

Flags:
  -h, --help   help for diagnostics
```

### `lanista exercise`

```text
An exercise is a list of objectives with answers and points. Admins create it from a YAML file and
choose the ranges that play it; everybody with access to a range plays as one team.

Usage:
  lanista exercise [command]

Aliases:
  exercise, exercises

Available Commands:
  assign      Set the ranges that play an exercise (admin; replaces the list)
  export      Print the challenges as CSV for CTFd's importer (admin; contains the answers)
  hint        Reveal a hint; its cost is deducted from the objective
  list        List the exercises you can see
  rm          Delete an exercise and its scores (admin)
  scoreboard  Show the ranking
  set         Create or replace an exercise (admin)
  show        Show the objectives and your range's progress
  submit      Submit an answer

Flags:
  -h, --help   help for exercise
```

#### `lanista exercise assign`

```text
Set the ranges that play an exercise (admin; replaces the list)

Usage:
  lanista exercise assign <name> [rangeID...] [flags]

Flags:
  -h, --help   help for assign
```

#### `lanista exercise export`

```text
Print the challenges as CSV for CTFd's importer (admin; contains the answers)

Usage:
  lanista exercise export <name> [flags]

Flags:
  -h, --help   help for export
```

#### `lanista exercise hint`

```text
Reveal a hint; its cost is deducted from the objective

Usage:
  lanista exercise hint <name> <objective> <number> [flags]

Flags:
  -h, --help   help for hint
```

#### `lanista exercise list`

```text
List the exercises you can see

Usage:
  lanista exercise list [flags]

Flags:
  -h, --help   help for list
```

#### `lanista exercise rm`

```text
Delete an exercise and its scores (admin)

Usage:
  lanista exercise rm <name> [flags]

Flags:
  -h, --help   help for rm
```

#### `lanista exercise scoreboard`

```text
Show the ranking

Usage:
  lanista exercise scoreboard <name> [flags]

Flags:
  -h, --help   help for scoreboard
```

#### `lanista exercise set`

```text
Create or replace an exercise (admin)

Usage:
  lanista exercise set <name> <file.yml> [flags]

Flags:
  -h, --help   help for set
```

#### `lanista exercise show`

```text
Show the objectives and your range's progress

Usage:
  lanista exercise show <name> [flags]

Flags:
  -h, --help   help for show
```

#### `lanista exercise submit`

```text
Submit an answer

Usage:
  lanista exercise submit <name> <objective> <answer> [flags]

Flags:
  -h, --help   help for submit
```

### `lanista git`

```text
A Git server (GitLab) for the whole Lanista server: repositories, merge requests, issues, wikis and packages. An
admin deploys it once. Everybody then has an account with their Lanista login, and every group has a place to share.

Usage:
  lanista git [command]

Available Commands:
  deploy      Deploy, update or repair the Git server (admin)
  login       Let git on this computer use your Lanista login
  logs        Show the log of the last deploy (admin)
  open        Open the Git server in your browser
  remove      Delete the Git server with all repositories (admin)
  status      Show whether the Git server runs, and where
  sync        Update accounts and groups on the Git server now (admin)
  update      Install the newest security fixes of GitLab (admin)

Flags:
  -h, --help   help for git
```

#### `lanista git deploy`

```text
Creates the VM ADMIN-git, or updates and repairs it when it is there already; the repositories stay. It needs
8 GB of RAM, 4 cores, and the template debian-13-x64-server-template.
The first deploy takes about 5 to 10 minutes. During an update, the Git server does not answer for some
minutes. It never installs an older GitLab than the one that is there. For security fixes that are newer than
this Lanista, use lanista git update.
People reach it at the name of the Lanista server, on port 8082 (git_port in config.yml).
Shows the progress until it is done. The deploy goes on when you stop this command.

Usage:
  lanista git deploy [flags]

Examples:
  lanista git deploy
  lanista git deploy --address https://git.example.com

Flags:
      --address string   another address that people use, for example of a proxy in front of it
  -h, --help             help for deploy
      --no-wait          return at once instead of showing the progress
```

#### `lanista git login`

```text
After this, git clone, git pull and git push work with the Git server without a password. It adds Lanista to
your git settings, only for the address of the Git server. The API key stays where it is.

Usage:
  lanista git login [flags]

Flags:
  -h, --help   help for login
      --undo   remove Lanista from your git settings
```

#### `lanista git logs`

```text
Show the log of the last deploy (admin)

Usage:
  lanista git logs [flags]

Flags:
  -h, --help   help for logs
```

#### `lanista git open`

```text
It also prints the address. The address signs you in, so do not share it. It works once, for one minute.

Usage:
  lanista git open [page] [flags]

Examples:
  lanista git open
  lanista git open red-team/tools

Flags:
  -h, --help   help for open
```

#### `lanista git remove`

```text
Delete the Git server with all repositories (admin)

Usage:
  lanista git remove [flags]

Aliases:
  remove, rm

Flags:
  -h, --help        help for remove
      --no-prompt   skip the confirmation prompt
```

#### `lanista git status`

```text
Show whether the Git server runs, and where

Usage:
  lanista git status [flags]

Flags:
  -h, --help   help for status
```

#### `lanista git sync`

```text
Lanista does this by itself every minute. Use it when a change does not show up.

Usage:
  lanista git sync [flags]

Flags:
  -h, --help   help for sync
```

#### `lanista git update`

```text
GitLab closes security holes about twice a month. This installs the newest patch of the minor version that
this Lanista knows, for example 19.6.5 in place of 19.6.4. New minor versions, such as 19.7, come with new
versions of Lanista.
lanista git status shows whether there is a newer patch. The repositories stay, but Lanista has no backup of
them, and GitLab cannot go back to an older version. It does not answer for some minutes.
Shows the progress until it is done. The update goes on when you stop this command.

Usage:
  lanista git update [flags]

Flags:
  -h, --help        help for update
      --no-prompt   skip the confirmation prompt
      --no-wait     return at once instead of showing the progress
```

### `lanista golden`

```text
A golden range is a full copy of every VM of a deployed range (except the router), kept as
Proxmox templates. Ranges that use it are fast linked clones of machines that are already set up.
Golden ranges are visible to all users of this server, like templates.

Usage:
  lanista golden [command]

Available Commands:
  apply       Make the current range use a golden range (replaces its config)
  create      Save the current range (power its VMs off first)
  list        List golden ranges
  rm          Delete a golden range and its templates

Flags:
  -h, --help   help for golden
```

#### `lanista golden apply`

```text
Make the current range use a golden range (replaces its config)

Usage:
  lanista golden apply <name> [flags]

Flags:
  -h, --help   help for apply
```

#### `lanista golden create`

```text
Save the current range (power its VMs off first)

Usage:
  lanista golden create <name> [flags]

Examples:
  lanista power off -n all && lanista golden create corp-lab

Flags:
      --description string   free-text description
  -h, --help                 help for create
```

#### `lanista golden list`

```text
List golden ranges

Usage:
  lanista golden list [flags]

Flags:
  -h, --help   help for list
```

#### `lanista golden rm`

```text
Delete a golden range and its templates

Usage:
  lanista golden rm <name> [flags]

Flags:
  -h, --help   help for rm
```

### `lanista groups`

```text
Perform actions related to groups

Usage:
  lanista groups [command]

Aliases:
  groups, group

Available Commands:
  add         Add users or ranges to groups
  create      Create a new group
  delete      Delete a group
  list        List all groups
  members     List group members
  ranges      List group accessible ranges
  remove      Remove users or ranges from groups

Flags:
  -h, --help   help for groups
```

#### `lanista groups add`

```text
Add users to groups or grant group access to ranges.

Usage:
  lanista groups add [command]

Available Commands:
  range       Grant group access to range(s)
  user        Add user(s) to a group

Flags:
  -h, --help   help for add
```

##### `lanista groups add range`

```text
Grant a group access to one or more ranges. For multiple ranges, provide comma-separated rangeIDs (e.g., "range1,range2,range3").

Usage:
  lanista groups add range [rangeID(s)] [groupName] [flags]

Aliases:
  range, ranges

Flags:
  -h, --help   help for range
```

##### `lanista groups add user`

```text
Add one or more users to a group. For multiple users, provide comma-separated userIDs (e.g., "user1,user2,user3").

Usage:
  lanista groups add user [userID(s)] [groupName] [flags]

Aliases:
  user, users

Flags:
  -h, --help      help for user
  -m, --manager   whether the user(s) should be manager(s) of the group
```

#### `lanista groups create`

```text
Create a new group with the specified name.

Usage:
  lanista groups create [name] [flags]

Flags:
      --description string   Description of the group
  -h, --help                 help for create
```

#### `lanista groups delete`

```text
Delete a group and clean up all memberships and range access.

Usage:
  lanista groups delete [groupName] [flags]

Flags:
  -h, --help   help for delete
```

#### `lanista groups list`

```text
List all groups in the system.

Usage:
  lanista groups list [flags]

Flags:
  -h, --help   help for list
```

#### `lanista groups members`

```text
List all users who are members and managers of the specified group.

Usage:
  lanista groups members [groupName] [flags]

Flags:
  -h, --help   help for members
```

#### `lanista groups ranges`

```text
List all ranges that the specified group has access to.

Usage:
  lanista groups ranges [groupName] [flags]

Flags:
  -h, --help   help for ranges
```

#### `lanista groups remove`

```text
Remove users from groups or revoke group access to ranges.

Usage:
  lanista groups remove [command]

Available Commands:
  range       Revoke group access from range(s)
  user        Remove user(s) from a group

Flags:
  -h, --help   help for remove
```

##### `lanista groups remove range`

```text
Revoke a group's access to one or more ranges. For multiple ranges, provide comma-separated rangeIDs (e.g., "range1,range2,range3").

Usage:
  lanista groups remove range [rangeID(s)] [groupName] [flags]

Aliases:
  range, ranges

Flags:
  -h, --help   help for range
```

##### `lanista groups remove user`

```text
Remove one or more users from a group. For multiple users, provide comma-separated userIDs (e.g., "user1,user2,user3").

Usage:
  lanista groups remove user [userID(s)] [groupName] [flags]

Aliases:
  user, users

Flags:
  -h, --help   help for user
```

### `lanista guacamole`

```text
Apache Guacamole shows remote desktops and SSH sessions in the browser. An admin deploys it once for the whole
server. Everybody then sees the machines of the ranges they have access to, without another password.
The remote desktop and SSH of the web UI work without it.

Usage:
  lanista guacamole [command]

Aliases:
  guacamole, guac

Available Commands:
  deploy      Deploy, update or repair Guacamole (admin)
  logs        Show the log of the last deploy (admin)
  open        Open Guacamole, or one machine in it, in your browser
  remove      Delete Guacamole's VM and all recordings (admin)
  settings    Show the settings, or change those you give (admin)
  status      Show whether Guacamole runs, and its settings
  sync        Update the machines and permissions in Guacamole now (admin)

Flags:
  -h, --help   help for guacamole
```

#### `lanista guacamole deploy`

```text
Creates the VM ADMIN-guacamole, or updates and repairs it when it is there already. It needs about 4 GB of RAM,
2 cores, and the template debian-13-x64-server-template.
Shows the progress until it is done. The deploy goes on when you stop this command.

Usage:
  lanista guacamole deploy [flags]

Flags:
  -h, --help      help for deploy
      --no-wait   return at once instead of showing the progress
```

#### `lanista guacamole logs`

```text
Show the log of the last deploy (admin)

Usage:
  lanista guacamole logs [flags]

Flags:
  -h, --help   help for logs
```

#### `lanista guacamole open`

```text
Without a machine: opens the list of all machines you have access to.
It also prints the address. The address signs you in, so do not share it. It works once, for one minute.

Usage:
  lanista guacamole open [machine] [flags]

Examples:
  lanista guacamole open
  lanista guacamole open web01
  lanista guacamole open ws01 --login localuser

Flags:
  -h, --help           help for open
      --login string   the account to log in with (default: the machine's first one)
```

#### `lanista guacamole remove`

```text
Delete Guacamole's VM and all recordings (admin)

Usage:
  lanista guacamole remove [flags]

Aliases:
  remove, rm

Flags:
  -h, --help        help for remove
      --no-prompt   skip the confirmation prompt
```

#### `lanista guacamole settings`

```text
Show the settings, or change those you give (admin)

Usage:
  lanista guacamole settings [flags]

Examples:
  lanista guacamole settings
  lanista guacamole settings --file-transfer off --clipboard off
  lanista guacamole settings --recording on --recording-days 14

Flags:
      --clipboard string       on or off: copy text to and from the machines
      --file-transfer string   on or off: copy files to and from the machines
  -h, --help                   help for settings
      --recording string       on or off: record the sessions of everybody (tell them first)
      --recording-days int     delete recordings after this many days, 1 to 3650
      --sharing string         on or off: people can share a live session with a colleague
```

#### `lanista guacamole status`

```text
Show whether Guacamole runs, and its settings

Usage:
  lanista guacamole status [flags]

Flags:
  -h, --help   help for status
```

#### `lanista guacamole sync`

```text
Lanista does this by itself. Use it when a change does not show up.

Usage:
  lanista guacamole sync [flags]

Flags:
  -h, --help   help for sync
```

### `lanista invite`

```text
Links with which people make their own accounts (admin only)

Usage:
  lanista invite [command]

Aliases:
  invite, invites

Available Commands:
  create      Make a link to share
  list        Show the links
  rm          Delete a link. Accounts and requests that were made with it stay

Flags:
  -h, --help   help for invite
```

#### `lanista invite create`

```text
Make a link to share. Whoever has it can ask for an account of their own, in the browser or with
`lanista signup`. The account is made when an admin approves it: lanista users approve <userID>

Without --uses and --expires the link works until somebody deletes it.

Usage:
  lanista invite create [flags]

Examples:
  lanista invite create --name team
  lanista invite create --name class --group class-a --uses 20 --expires 7d --no-approval --vms 5

Flags:
      --cpu int          how many CPU cores each new user may use (0: the usual limit)
      --expires string   how long the link works, like 7d or 12h (default: until it is deleted)
  -g, --group string     new users become members of this group
  -h, --help             help for create
  -n, --name string      what the link is for, to recognize it
      --no-approval      make the accounts at once, without asking an admin
      --ram int          how much RAM in GB each new user may use (0: the usual limit)
      --ranges int       how many ranges each new user may have (0: the usual limit)
      --uses int         how many people can use the link (0: any number)
      --vms int          how many VMs each new user may have (0: the usual limit)
```

#### `lanista invite list`

```text
Show the links

Usage:
  lanista invite list [flags]

Aliases:
  list, status

Flags:
  -h, --help   help for list
```

#### `lanista invite rm`

```text
Delete a link. Accounts and requests that were made with it stay

Usage:
  lanista invite rm <id> [flags]

Aliases:
  rm, remove, delete

Flags:
  -h, --help        help for rm
      --no-prompt   skip the confirmation prompt
```

### `lanista mcp`

```text
Runs a server for the Model Context Protocol on standard input and output. AI assistants such as
Claude Code, Claude Desktop, Codex and Cursor start this command themselves: add it to their
settings instead of running it by hand.

The assistant gets the rights of your API key, which is read from the keyring like for every
other command. Give it a Lanista user of its own to limit what it can reach, or --read-only so
that it can look but not change anything. Passwords and keys of Lanista users stay hidden from
it unless you add --allow-secrets.

Usage:
  lanista mcp [flags]

Examples:
  # Claude Code
  claude mcp add lanista -- lanista mcp

  # Codex
  codex mcp add lanista -- lanista mcp

  # Other programs: their list of MCP servers
  {"mcpServers": {"lanista": {"command": "lanista", "args": ["mcp"]}}}

Flags:
      --allow-secrets   let the assistant read and reset the API keys, passwords and VPN keys of Lanista users
  -h, --help            help for mcp
      --read-only       only offer tools that change nothing
```

### `lanista power`

```text
Control the power state of range VMs

Usage:
  lanista power [command]

Available Commands:
  off         Power off range VMs at once, like pulling the plug (use shutdown when you can)
  on          Power on range VMs
  restart     Restart range VMs cleanly
  shutdown    Shut down range VMs cleanly

Flags:
  -h, --help   help for power
```

#### `lanista power off`

```text
Power off range VMs at once, like pulling the plug (use shutdown when you can)

Usage:
  lanista power off [flags]

Flags:
  -h, --help          help for off
  -n, --name string   VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough
```

#### `lanista power on`

```text
Power on range VMs

Usage:
  lanista power on [flags]

Flags:
  -h, --help          help for on
  -n, --name string   VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough
```

#### `lanista power restart`

```text
Restart range VMs cleanly

Usage:
  lanista power restart [flags]

Flags:
      --force         for a VM that hangs: like the reset button, without shutting down
  -h, --help          help for restart
  -n, --name string   VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough
```

#### `lanista power shutdown`

```text
Shut down range VMs cleanly

Usage:
  lanista power shutdown [flags]

Flags:
  -h, --help          help for shutdown
  -n, --name string   VM names or IDs separated by commas, or 'all'. For ALI-web01, web01 is enough
```

### `lanista quotas`

```text
Perform actions related to quotas

Usage:
  lanista quotas [command]

Aliases:
  quotas, quota

Available Commands:
  group       Perform quota actions for a group (admin only)
  user        Perform quota actions for a specific user (admin only)
  view        View effective quotas and current usage

Flags:
  -h, --help   help for quotas
```

#### `lanista quotas group`

```text
Perform quota actions for a group (admin only)

Usage:
  lanista quotas group [command]

Available Commands:
  reset       Remove group default quotas (admin only)
  set         Set group default quotas (admin only)

Flags:
  -h, --help   help for group
```

##### `lanista quotas group reset`

```text
Remove default resource quota limits for a group, returning members to
system defaults. Specify which quotas to reset with flags, or omit flags to reset all.

Usage:
  lanista quotas group reset [flags]

Flags:
      --cpu            reset CPU quota
  -g, --group string   the group name(s) to reset quotas for (comma-separated for multiple)
  -h, --help           help for reset
      --ram            reset RAM quota
      --ranges         reset ranges quota
      --vms            reset VMs quota
```

##### `lanista quotas group set`

```text
Set default resource quota limits for a group. These apply to members
that don't have per-user overrides. Only provide flags for the quotas you
want to change. Use "lanista quotas group reset" to remove limits.

Usage:
  lanista quotas group set [flags]

Flags:
      --cpu int        CPU core limit
  -g, --group string   the group name(s) to set quotas for (comma-separated for multiple)
  -h, --help           help for set
      --ram int        RAM limit in GB
      --ranges int     range count limit
      --vms int        VM count limit
```

#### `lanista quotas user`

```text
Perform quota actions for a specific user (admin only)

Usage:
  lanista quotas user [command]

Available Commands:
  reset       Remove per-user quota overrides (admin only)
  set         Set per-user quota overrides (admin only)

Flags:
  -h, --help   help for user
```

##### `lanista quotas user reset`

```text
Remove resource quota limits for one or more users, returning them to
group or system defaults. Specify which quotas to reset with flags, or omit
flags to reset all quotas. For multiple users, provide comma-separated userIDs.

Usage:
  lanista quotas user reset [flags]

Flags:
      --cpu             reset CPU quota
  -h, --help            help for reset
      --ram             reset RAM quota
      --ranges          reset ranges quota
  -i, --userid string   the UserID of the user to reset quotas for
      --vms             reset VMs quota
```

##### `lanista quotas user set`

```text
Set resource quota limits for one or more users. For multiple users,
provide comma-separated userIDs (e.g., -i "su,eh,nu"). Only provide flags
for the quotas you want to change. Use "lanista quotas user reset" to remove limits.

Usage:
  lanista quotas user set [flags]

Flags:
      --cpu int         CPU core limit
  -h, --help            help for set
      --ram int         RAM limit in GB
      --ranges int      range count limit
  -i, --userid string   the UserID of the user to set quotas for
      --vms int         VM count limit
```

#### `lanista quotas view`

```text
Display effective quota limits and current resource usage.

  lanista quotas view            View your own quotas
  lanista quotas view users      View all users' quotas (admin only)
  lanista quotas view groups     View all groups' default quotas (admin only)
  lanista quotas view defaults   View system-wide default quotas (admin only)

Usage:
  lanista quotas view [users|groups|defaults] [flags]

Aliases:
  view, status, show

Flags:
  -h, --help   help for view
```

### `lanista range`

```text
Perform actions on your range

Usage:
  lanista range [command]

Available Commands:
  abort               Kill the ansible process deploying a range
  accessible          List all ranges accessible to the current user
  assign              Assign a range to a user (admin only)
  auto-shutdown       Manage range auto-shutdown settings
  config              Get or set a range configuration
  create              Create a new range
  default             Get or set the default range ID for a user
  deploy              Deploy a range, running specific tags if specified
  errors              Parse the latest deploy logs from your range and print any non-ignored fatal errors
  etc-hosts           Get an /etc/hosts formatted file for all hosts in the range
  expire              Delete all VMs of a range at a date (its end date)
  gettags             Get the ansible tags available for use with deploy
  inventory           Get the ansible inventory file for a range
  link                Allow controlled traffic between this range and another range
  list                List details about your range (alias: status)
  logs                Get the latest deploy logs from your range
  machine-credentials Download a range's machine credentials as a ZIP
  plan                Show what a deploy would change, without changing anything
  rdp                 Get a zip of RDP configuration files for all Windows hosts in a range
  revoke              Revoke range access from a user (admin only)
  rm                  Destroy all VMs in your range (keeps range)
  rm-range            Delete your range object from database and optionally destroy all VMs
  schedule            Turn the VMs of a range on and off at fixed times
  tailscale           Show the Tailscale status of the range router
  taskoutput          Get the output of a task by name from the latest deploy logs
  update              Update label fields on a range (name, description, purpose)
  users               List users with access to a range (admin only)
  wireguard           Get the inbound WireGuard client configs of a range (router.inbound_wireguard)

Flags:
  -h, --help   help for range
```

#### `lanista range abort`

```text
Kill the ansible process deploying a range

Usage:
  lanista range abort [flags]

Flags:
  -h, --help   help for abort
```

#### `lanista range accessible`

```text
List all ranges that the current user can access, including direct assignments and group-based access.

Usage:
  lanista range accessible [flags]

Flags:
  -h, --help   help for accessible
```

#### `lanista range assign`

```text
Assign an existing range to a user, granting them direct access. Admin privileges required.

Usage:
  lanista range assign [userID] [rangeID] [flags]

Flags:
  -h, --help   help for assign
```

#### `lanista range auto-shutdown`

```text
Manage range auto-shutdown settings

Usage:
  lanista range auto-shutdown [command]

Available Commands:
  get         Get current range auto-shutdown settings
  reset       Reset range auto-shutdown timeout to server default
  set         Set range auto-shutdown timeout

Flags:
  -h, --help   help for auto-shutdown
```

##### `lanista range auto-shutdown get`

```text
Get current range auto-shutdown settings

Usage:
  lanista range auto-shutdown get [flags]

Flags:
  -h, --help   help for get
```

##### `lanista range auto-shutdown reset`

```text
Reset the per-range auto-shutdown timeout override so the range falls back to the server default.

  lanista range auto-shutdown reset

Usage:
  lanista range auto-shutdown reset [flags]

Flags:
  -h, --help   help for reset
```

##### `lanista range auto-shutdown set`

```text
Set range auto-shutdown timeout

Usage:
  lanista range auto-shutdown set [flags]

Flags:
  -h, --help             help for set
  -t, --timeout string   Inactivity timeout duration (e.g., '4h', '30m', '0' to disable)
```

#### `lanista range config`

```text
Get or set a range configuration

Usage:
  lanista range config [command]

Available Commands:
  add-vm      Add a VM to the range config
  edit        Edit the range configuration in an editor
  edit-vm     Change a VM in the range config
  get         Get the current Lanista range configuration for a user
  rm-vm       Remove a VM from the range config
  router      Set the CPU, RAM and node of the range's router
  rule        Show, add and remove the firewall rules of a range
  set         Set the configuration for a range
  traffic     Allow or block traffic between the range's networks and to the internet

Flags:
  -h, --help   help for config
```

##### `lanista range config add-vm`

```text
Adds a VM to the saved range config. Only the template is needed; the rest has defaults.
This deploys nothing. The Builder page of the web UI does the same.

Usage:
  lanista range config add-vm [name] [flags]

Examples:
  lanista range config add-vm web01 -t debian-13-x64-server
  lanista range config add-vm dc01 -t win2022-server-x64-standard --domain corp.lab --domain-role primary-dc
  lanista range config add-vm pc01 -t win11-25h2-x64-pro --domain corp.lab --office 2021 --packages firefox,7zip

Flags:
      --additional-tools                   Windows: install Firefox, Chrome, VS Code, 7-Zip, Burp Suite and other tools
      --autologon-password string          Windows: the password of that user
      --autologon-user string              Windows: sign in this user when the VM starts (default: localuser, or the domain user)
      --cpus int                           CPU cores (default for a new VM: 2 for a Linux server, else 4)
      --dns strings                        more names for the VM in the range, separated by commas, for example www.corp.lab
      --domain string                      Windows: the Active Directory domain, for example corp.lab
      --domain-role string                 Windows: primary-dc, alt-dc or member (default member)
      --force                              change the config even while testing mode is on
  -h, --help                               help for add-vm
      --ip int                             the last number of the IP address, 1 to 253 (default: a free one)
      --node string                        in a cluster: the node for a new VM (default: the one with the most free resources). "" removes it
      --office int                         Windows: Microsoft Office 2013, 2016, 2019 or 2021
      --packages strings                   programs to install, separated by commas (Windows: Chocolatey names)
      --ram int                            RAM in GB (default for a new VM: 2 for a Linux server, else 8)
      --role-var stringArray               a setting for the roles, as KEY=VALUE. Can be repeated. KEY= removes it
      --roles lanista ansible roles list   Ansible roles, separated by commas (see lanista ansible roles list)
      --sysprep                            Windows: run Sysprep first, which gives the VM an identity of its own
  -t, --template lanista templates list    the template, with or without "-template" at the end (see lanista templates list)
      --testing-block-internet             cut the VM off from the internet while testing (default true)
      --testing-snapshot                   snapshot the VM when testing starts, and go back to it at the end (default true)
      --visual-studio int                  Windows: Visual Studio 2017, 2019 or 2022
      --vlan int                           the network, 2 to 255 (default for a new VM: 10)
```

##### `lanista range config edit`

```text
Edit the range configuration either in a built-in editor or an external editor specified by --editor

Usage:
  lanista range config edit [flags]

Flags:
  -e, --editor string           external editor to use (e.g., vim, nano, code)
  -f, --file string             path to a file to read in for editing (default: get config from server)
      --force                   force the configuration to be updated, even with testing enabled
  -h, --help                    help for edit
  -t, --temp-file-path string   temporary file path for external editor (default "/tmp/lanista-config.yml")
```

##### `lanista range config edit-vm`

```text
Changes a VM in the saved range config. Only what you give changes. --domain "", --packages "",
--roles "", --dns "", --autologon-user "", --office 0 and --visual-studio 0 remove the setting.

A deploy does not change the template, CPU, RAM or network of a VM that already exists: destroy the VM first.

Usage:
  lanista range config edit-vm <name> [flags]

Examples:
  lanista range config edit-vm web01 --cpus 4 --ram 8
  lanista range config edit-vm pc01 --vlan 20 --name pc02
  lanista range config edit-vm web01 --roles geerlingguy.docker --role-var docker_edition=ce --role-var 'docker_users=[debian]'

Flags:
      --additional-tools                   Windows: install Firefox, Chrome, VS Code, 7-Zip, Burp Suite and other tools
      --autologon-password string          Windows: the password of that user
      --autologon-user string              Windows: sign in this user when the VM starts (default: localuser, or the domain user)
      --cpus int                           CPU cores (default for a new VM: 2 for a Linux server, else 4)
      --dns strings                        more names for the VM in the range, separated by commas, for example www.corp.lab
      --domain string                      Windows: the Active Directory domain, for example corp.lab
      --domain-role string                 Windows: primary-dc, alt-dc or member (default member)
      --force                              change the config even while testing mode is on
  -h, --help                               help for edit-vm
      --ip int                             the last number of the IP address, 1 to 253 (default: a free one)
      --name string                        a new name
      --node string                        in a cluster: the node for a new VM (default: the one with the most free resources). "" removes it
      --office int                         Windows: Microsoft Office 2013, 2016, 2019 or 2021
      --packages strings                   programs to install, separated by commas (Windows: Chocolatey names)
      --ram int                            RAM in GB (default for a new VM: 2 for a Linux server, else 8)
      --role-var stringArray               a setting for the roles, as KEY=VALUE. Can be repeated. KEY= removes it
      --roles lanista ansible roles list   Ansible roles, separated by commas (see lanista ansible roles list)
      --sysprep                            Windows: run Sysprep first, which gives the VM an identity of its own
  -t, --template lanista templates list    the template, with or without "-template" at the end (see lanista templates list)
      --testing-block-internet             cut the VM off from the internet while testing (default true)
      --testing-snapshot                   snapshot the VM when testing starts, and go back to it at the end (default true)
      --visual-studio int                  Windows: Visual Studio 2017, 2019 or 2022
      --vlan int                           the network, 2 to 255 (default for a new VM: 10)
```

##### `lanista range config get`

```text
Provide the 'example' argument to get an example range configuration

Usage:
  lanista range config get [example] [flags]

Flags:
  -h, --help   help for get
```

##### `lanista range config rm-vm`

```text
Removes a VM from the saved range config, or with --all everything in it, to start empty.
A VM that is already deployed keeps running: delete it with `lanista vm destroy`.

Usage:
  lanista range config rm-vm <name> [flags]

Flags:
      --all     remove all VMs and firewall rules, to start empty
      --force   change the config even while testing mode is on
  -h, --help    help for rm-vm
```

##### `lanista range config router`

```text
Every range has a router, which a deploy makes first: 2 CPU cores and 2 GB RAM if you don't change it.
A router that is already deployed keeps its CPU, RAM and node.

Usage:
  lanista range config router [flags]

Examples:
  lanista range config router --cpus 4 --ram 4

Flags:
      --cpus int      CPU cores
      --force         change the config even while testing mode is on
  -h, --help          help for router
      --node string   in a cluster: the node for a new router. "" removes it
      --ram int       RAM in GB
```

##### `lanista range config rule`

```text
Firewall rules for traffic between the range's networks, to the internet and to VPN users.
When more than one rule fits, the one furthest down in the list wins. Traffic that no rule names follows
`lanista range config traffic`. Deploy only the rules with `lanista range deploy -t network`.

Usage:
  lanista range config rule [command]

Aliases:
  rule, rules

Available Commands:
  add         Add a rule
  list        Show the rules
  rm          Remove a rule

Flags:
  -h, --help   help for rule
```

##### `lanista range config rule add`

```text
Adds a rule at the end of the list, or with --before further up. When more than one rule fits, the one furthest down in the list wins.

--from and --to take:
  web01       a VM of the range config
  10          a network
  10.21       one address in network 10; 10.21-30 for several
  all         all networks of the range
  public      the internet, and everything else outside of the range
  wireguard   people on the VPN

Usage:
  lanista range config rule add <name> [flags]

Examples:
  lanista range config rule add web --from 20 --to web01 --ports 80,443
  lanista range config rule add no-internet --from 30 --to public --block

Flags:
      --before string     put it above this rule, which then wins over it
      --block             block the traffic instead of allowing it
      --force             change the config even while testing mode is on
      --from string       where the traffic comes from
  -h, --help              help for add
      --ports string      80, 80,443 or 8000:8100 (default: all)
      --protocol string   tcp, udp, icmp, sctp, … or all (default: tcp with --ports, else all)
      --to string         where it goes
```

##### `lanista range config rule list`

```text
Show the rules

Usage:
  lanista range config rule list [flags]

Flags:
  -h, --help   help for list
```

##### `lanista range config rule rm`

```text
Remove a rule

Usage:
  lanista range config rule rm <name> [flags]

Aliases:
  rm, remove, delete

Flags:
      --force   change the config even while testing mode is on
  -h, --help    help for rm
```

##### `lanista range config set`

```text
Set the configuration for a range

Usage:
  lanista range config set [flags]

Flags:
  -f, --file string   the range configuration file
      --force         force the configuration to be updated, even with testing enabled
  -h, --help          help for set
```

##### `lanista range config traffic`

```text
Sets what happens to traffic that no firewall rule in the range config names.

Usage:
  lanista range config traffic [flags]

Examples:
  lanista range config traffic --between-networks block --internet allow

Flags:
      --between-networks string   allow or block
      --force                     change the config even while testing mode is on
  -h, --help                      help for traffic
      --internet string           allow or block
```

#### `lanista range create`

```text
Create a new range with a name and pool name. Description, purpose, and userID are optional.

Pass --from-blueprint <id> to seed the new range from an existing blueprint
(local id or source-prefixed, e.g. 'bsl/goad'). Lanista checks access and
subscription roles before creating the range. Then run 'lanista range deploy'.

Usage:
  lanista range create [flags]

Flags:
  -d, --description string      Description of the range
      --from-blueprint string   blueprintID to apply to the new range (e.g. 'my-lab' or 'bsl/goad')
  -h, --help                    help for create
  -n, --name string             Name of the range
  -o, --purpose string          Purpose of the range
      --range-number int        Specific range number to assign (optional)
      --users string            Comma-separated list of User IDs to assign the range to (optional). By default the current user is assigned. To assign no users to the range, use --users 'none'
```

#### `lanista range default`

```text
Get or set the default range ID for a user

Usage:
  lanista range default [command]

Available Commands:
  get         Get the default range ID for a user
  set         Set the default range ID for a user

Flags:
  -h, --help   help for default
```

##### `lanista range default get`

```text
Get the default range ID for a user

Usage:
  lanista range default get [flags]

Flags:
  -h, --help   help for get
```

##### `lanista range default set`

```text
Set the default range ID for a user

Usage:
  lanista range default set [rangeID] [flags]

Flags:
  -h, --help   help for set
```

#### `lanista range deploy`

```text
Deploy a range, running specific tags if specified

Usage:
  lanista range deploy [flags]

Aliases:
  deploy, build

Flags:
      --force               force the deployment if testing is enabled (default: false)
  -h, --help                help for deploy
  -l, --limit string        limit the deploy to VM that match the specified pattern
      --only-roles string   limit the user defined roles to be run to this comma separated list of roles
  -t, --tags string         the ansible tags to run for this deploy (default: all)
  -v, --verbose-ansible     enable verbose output from ansible during the deploy (default: false)
```

#### `lanista range errors`

```text
Parse the latest deploy logs from your range and print any non-ignored fatal errors

Usage:
  lanista range errors [flags]

Aliases:
  errors, error

Flags:
  -h, --help   help for errors
```

#### `lanista range etc-hosts`

```text
Get an /etc/hosts formatted file for all hosts in the range

Usage:
  lanista range etc-hosts [flags]

Flags:
  -h, --help   help for etc-hosts
```

#### `lanista range expire`

```text
The end date of a range: at that time Lanista deletes all its VMs, like `lanista range rm`. The range, its
config and who has access stay. Without a subcommand: show the end date.

Usage:
  lanista range expire [flags]
  lanista range expire [command]

Available Commands:
  off         Remove the end date
  set         Set the end date

Flags:
  -h, --help   help for expire
```

##### `lanista range expire off`

```text
Remove the end date

Usage:
  lanista range expire off [flags]

Flags:
  -h, --help   help for off
```

##### `lanista range expire set`

```text
Set the end date. Shows which VMs would be deleted and when, and asks before it does anything.

A deploy does not change the end date.

Usage:
  lanista range expire set [flags]

Examples:
  lanista range expire set --in 5d
  lanista range expire set --at "2027-01-08 18:00"

Flags:
      --at string   date and time in the time zone of the server, like "2027-01-08 18:00"
  -h, --help        help for set
      --in string   how long from now, like 5d, 12h or 1w2d
      --no-prompt   skip the confirmation prompt
```

#### `lanista range gettags`

```text
Get the ansible tags available for use with deploy

Usage:
  lanista range gettags [flags]

Flags:
  -h, --help   help for gettags
```

#### `lanista range inventory`

```text
Get the ansible inventory file for a range

Usage:
  lanista range inventory [flags]

Flags:
      --all    return inventory for all ranges this user has access to (useful for admin users)
  -h, --help   help for inventory
```

#### `lanista range link`

```text
Ranges are isolated from each other. A link opens exactly the traffic its rules
describe, in the given direction, and nothing else. If you do not have access to the
other range, someone who does must approve the link before it takes effect.

Usage:
  lanista range link [command]

Aliases:
  link, links

Available Commands:
  add         Link this range to another range
  apply       Re-apply this range's links to its router (no VM changes)
  approve     Approve a link that another user created to your range
  list        List the links of this range
  rm          Remove a link
  test        Try a link's rules live, from inside the VMs

Flags:
  -h, --help   help for link
```

##### `lanista range link add`

```text
Link this range to another range

Usage:
  lanista range link add --to RANGE (--out|--in|--both) SRC_VLAN:DST_VLAN[:PROTO[:PORTS]] [flags]

Examples:
  # VMs in this range's VLAN 10 may open SSH to VLAN 20 of range TEAM2
  lanista range link add --to TEAM2 --out 10:20:tcp:22
  # everything both ways, also while testing mode is on
  lanista range link add --to TEAM2 --both all:all --allow-in-testing

Flags:
      --allow-in-testing     keep the link open while either range is in testing mode
      --both stringArray     same rule in both directions (repeatable)
      --description string   free-text note
  -h, --help                 help for add
      --in stringArray       traffic the other range may open to this range (repeatable)
      --out stringArray      traffic this range may open to the other range (repeatable)
      --to string            ID of the range to link to
```

##### `lanista range link apply`

```text
Re-apply this range's links to its router (no VM changes)

Usage:
  lanista range link apply [flags]

Flags:
  -h, --help   help for apply
```

##### `lanista range link approve`

```text
Approve a link that another user created to your range

Usage:
  lanista range link approve <link ID> [flags]

Flags:
  -h, --help   help for approve
```

##### `lanista range link list`

```text
List the links of this range

Usage:
  lanista range link list [flags]

Flags:
  -h, --help   help for list
```

##### `lanista range link rm`

```text
Remove a link

Usage:
  lanista range link rm <link ID> [flags]

Aliases:
  rm, remove, delete

Flags:
  -h, --help   help for rm
```

##### `lanista range link test`

```text
Opens real connections from running VMs on both sides (through the QEMU guest agent) and
compares the outcome with the link's rules. Exits with status 1 if something does not match.

Usage:
  lanista range link test <link ID> [flags]

Flags:
  -h, --help   help for test
```

#### `lanista range list`

```text
List details about your range (alias: status)

Usage:
  lanista range list [all] [flags]

Aliases:
  list, status, get

Flags:
      --details   show additional VM details: OS version, license status (Windows), and last update (Windows)
  -h, --help      help for list
```

#### `lanista range logs`

```text
Get the latest deploy logs from your range

Usage:
  lanista range logs [flags]

Flags:
  -f, --follow      continuously poll the log and print new lines as they are written
  -h, --help        help for logs
      --history     show log history entries
      --id string   view a specific historical log entry by ID
  -t, --tail int    number of lines of the log from the end to print
```

#### `lanista range machine-credentials`

```text
Download the existing SSH private key, public key, and connection instructions
for a range. This does not create or rotate credentials.

The archive grants administrative access to the range. Keep it private.

Usage:
  lanista range machine-credentials [flags]

Flags:
  -h, --help            help for machine-credentials
  -o, --output string   the output file path (default "machine-credentials.zip")
```

#### `lanista range plan`

```text
Compares the saved range config (or a local file with -f, which is not saved) with the
deployed VMs, and checks validation, quotas and testing mode.

A deploy creates missing VMs and configures existing ones again. It does not change the CPU,
RAM, VLAN or template of existing VMs, and does not delete VMs you removed from the config;
the plan points these out. Exits with status 2 if a deploy would be refused.

Usage:
  lanista range plan [flags]

Flags:
  -f, --file string   plan this local config file instead of the saved one
  -h, --help          help for plan
```

#### `lanista range rdp`

```text
The RDP zip file will contain two configs for each Windows box:
one for the domainadmin user, and another for the domainuser user

Usage:
  lanista range rdp [flags]

Flags:
  -h, --help            help for rdp
  -o, --output string   the output file path (default "rdp.zip")
```

#### `lanista range revoke`

```text
Revoke a user's direct access to a range. Admin privileges required.

Usage:
  lanista range revoke [userID] [rangeID] [flags]

Flags:
      --force   force the access action even if the target router is inaccessible
  -h, --help    help for revoke
```

#### `lanista range rm`

```text
Destroy all VMs in your range but keep the range object in the database. Use this to start fresh with your range configuration.

Usage:
  lanista range rm [flags]

Aliases:
  rm, rm-vms, destroy

Flags:
  -h, --help        help for rm
      --no-prompt   skip the confirmation prompt
```

#### `lanista range rm-range`

```text
Delete your range object from the database and destroy all VMs. Use --force to delete all VMs.

Usage:
  lanista range rm-range [flags]

Aliases:
  rm-range, destroy-range

Flags:
      --force       force deletion of range even if it has VMs
  -h, --help        help for rm-range
      --no-prompt   skip the confirmation prompt
```

#### `lanista range schedule`

```text
Turn the VMs of a range on and off at fixed times. Without a subcommand: show the schedule.

The times are in the time zone of the server, which the answer names. Lanista acts once at each time:
VMs that you turn on or off afterwards stay as they are.

Usage:
  lanista range schedule [flags]
  lanista range schedule [command]

Available Commands:
  off         Remove the schedule
  set         Set the times and days

Flags:
  -h, --help   help for schedule
```

##### `lanista range schedule off`

```text
Remove the schedule

Usage:
  lanista range schedule off [flags]

Flags:
  -h, --help   help for off
```

##### `lanista range schedule set`

```text
Set the times and days. This replaces the schedule that the range has.

Leave out --start or --stop if only one of them should happen. A stop that is earlier than the
start is on the next day.

Usage:
  lanista range schedule set [flags]

Examples:
  lanista range schedule set --start 08:00 --stop 18:00 --days mon-fri
  lanista range schedule set --stop 20:00

Flags:
      --days string    the days, like mon-fri or mon,wed,sat (default: every day)
  -h, --help           help for set
      --start string   when to turn the VMs on, like 08:00
      --stop string    when to shut the VMs down, like 18:00
```

#### `lanista range tailscale`

```text
Show the Tailscale status of the range router

Usage:
  lanista range tailscale [flags]

Flags:
  -h, --help   help for tailscale
```

#### `lanista range taskoutput`

```text
Get the output of a task by name from the latest deploy logs

Usage:
  lanista range taskoutput [flags]

Flags:
  -h, --help   help for taskoutput
```

#### `lanista range update`

```text
Update label fields on a range. Lifecycle-related fields (testing
allowlists, autoshutdown, etc.) have their own dedicated commands and are
not editable here.

At least one of --name, --description, --purpose must be provided. Pass an
empty string to clear a field.

Usage:
  lanista range update <rangeID> [flags]

Flags:
      --description string   range description
  -h, --help                 help for update
      --name string          range name
      --purpose string       range purpose
```

#### `lanista range users`

```text
List all users who have access to a specific range, including direct and group-based access. Admin privileges required.

Usage:
  lanista range users [rangeID] [flags]

Flags:
  -h, --help   help for users
```

#### `lanista range wireguard`

```text
Get the inbound WireGuard client configs of a range (router.inbound_wireguard)

Usage:
  lanista range wireguard [command]

Available Commands:
  config      Print (or save with -o) the config of one inbound WireGuard client
  list        List the inbound WireGuard clients of the range

Flags:
  -h, --help   help for wireguard
```

##### `lanista range wireguard config`

```text
Print (or save with -o) the config of one inbound WireGuard client

Usage:
  lanista range wireguard config [flags]

Flags:
  -c, --client int      client number (1..router.inbound_wireguard.clients) (default 1)
  -h, --help            help for config
  -o, --output string   write the config to this file (mode 0600) instead of stdout
```

##### `lanista range wireguard list`

```text
List the inbound WireGuard clients of the range

Usage:
  lanista range wireguard list [flags]

Flags:
  -h, --help   help for list
```

### `lanista signup`

```text
Make your own account with a link that you got from an admin. Asks for your name, a user ID and a password, waits
until the account is ready, and saves the address of the server and your API key on this computer.

Usage:
  lanista signup <link> [flags]

Examples:
  lanista signup 'https://203.0.113.5:8080/ui/#/signup/xxxxxxxx'

Flags:
  -h, --help              help for signup
  -n, --name string       your name (omit to be asked for it)
  -p, --password string   your password, 8 to 71 characters (omit to be asked for it)
  -i, --userid string     the user ID that you want, typically your initials (omit to be asked for it)
```

### `lanista snapshots`

```text
Manage snapshots for VMs

Usage:
  lanista snapshots [command]

Aliases:
  snapshots, snapshot

Available Commands:
  create      Create a snapshot for VMs
  list        List snapshots for VMs
  revert      revert VM(s) to a snapshot
  rm          rm a snapshot

Flags:
  -h, --help   help for snapshots
```

#### `lanista snapshots create`

```text
Create a snapshot for VMs

Usage:
  lanista snapshots create [snapshot name] [flags]

Aliases:
  create, take

Flags:
  -d, --description string   Description of the snapshot
  -h, --help                 help for create
      --noRAM                Don't include RAM in the snapshot
  -n, --vmids string         VM names or IDs, separated by commas, to create snapshots for (default: all VMs in the range)
```

#### `lanista snapshots list`

```text
List snapshots for VMs

Usage:
  lanista snapshots list [flags]

Flags:
  -h, --help           help for list
  -n, --vmids string   VM names or IDs, separated by commas, to list snapshots for (default: all VMs in the range)
```

#### `lanista snapshots revert`

```text
revert VM(s) to a snapshot

Usage:
  lanista snapshots revert [snapshot name] [flags]

Aliases:
  revert, rollback

Flags:
  -h, --help           help for revert
  -n, --vmids string   VM names or IDs, separated by commas, to rollback snapshots for (default: all VMs in the range)
```

#### `lanista snapshots rm`

```text
rm a snapshot

Usage:
  lanista snapshots rm [snapshot name] [flags]

Aliases:
  rm, delete, remove

Flags:
  -h, --help           help for rm
  -n, --vmids string   VM names or IDs, separated by commas, to remove snapshots from (default: all VMs in the range)
```

### `lanista source`

```text
Manage sources

Usage:
  lanista source [command]

Aliases:
  source, sources

Available Commands:
  add         Register a source or manage what's installed from an existing one
  list        List registered sources, or show details for one
  rm          Delete a source (its registration + blueprints; installed templates/roles stay)
  set-url     Repoint a git source's remote URL and/or tracked ref
  sync        Re-pull a git source and refresh its catalog
  update      Replace an upload source's content

Flags:
  -h, --help   help for source
```

#### `lanista source add`

```text
Register an external source of blueprints, or manage installs from a source you've
already registered.

The positional argument is classified by shape:
  lanista source add community                     # GOAD and many templates — register + pick
  lanista source add https://github.com/foo/bar    # git URL — register + pick
  lanista source add ./source.tar.gz               # uploaded tarball/zip — register + pick
  lanista source add goad                          # existing sourceID — open the picker
  lanista source add -d ./local-source-dir         # local directory (must use -d)

Run without selection flags in a TTY to open the interactive picker. Pass
--blueprints / --templates / --source-roles / --source-collections for a scripted install. Pass --all
to install everything. To inspect a registered source's catalog without
installing, use 'lanista source list <sourceID> --catalog'.

Usage:
  lanista source add <url | tarball | existing-sourceID> [flags]

Flags:
      --id string                           explicit sourceID; overrides auto-derived slug
      --ref string                          git branch/tag/commit (git sources only)
  -d, --directory string                    treat the value as a local directory (required for directory uploads)
      --all                                 install everything from the source
      --blueprints stringSliceCSV           blueprint IDs to install (Comma separated values)
      --templates stringSliceCSV            template names to install (Comma separated values)
      --source-roles stringSliceCSV         source role names to install (Comma separated values)
      --source-collections stringSliceCSV   source collection FQCNs to install (Comma separated values)
      --global                              admin only: install the source's roles and collections for all users
      --force                               force install: re-extract templates and source roles, and rerun ansible-galaxy with -f for galaxy roles and collections
      --no-deps                             skip installing blueprint galaxy role/collection dependencies; use only what's already on disk
  -h, --help                                help for add
```

#### `lanista source list`

```text
List registered sources. With a sourceID, show that source's metadata;
add --catalog to instead see what it ships (blueprints, templates, and
ansible roles/collections) joined with the current install state.

Usage:
  lanista source list [<sourceID>] [flags]

Aliases:
  list, ls, status

Flags:
      --catalog   show the source's catalog (blueprints, templates, ansible) instead of its metadata; requires a sourceID
  -h, --help      help for list
```

#### `lanista source rm`

```text
Delete the source from Lanista. Drops the source record and the blueprints
it provided.

Installed templates, roles, and collections are left on disk — templates live
in your per-user packer dir, and roles/collections may be shared with ranges
or other blueprints. To uninstall those, remove individual items with the
templates/ansible commands ('lanista templates rm', 'lanista ansible role rm',
'lanista ansible collection rm').

Usage:
  lanista source rm <sourceID> [flags]

Aliases:
  rm, delete, del

Flags:
  -h, --help        help for rm
      --no-prompt   skip confirmation prompt
```

#### `lanista source set-url`

```text
Change where a git source pulls from. The old checkout is dropped and the
next sync re-clones from the new remote.

  lanista source set-url <id> <git-url>             # repoint the remote
  lanista source set-url <id> <git-url> --ref main  # repoint and switch the tracked ref
  lanista source set-url <id> --ref v2              # just switch the tracked ref

Usage:
  lanista source set-url <sourceID> [<git-url>] [flags]

Flags:
  -h, --help         help for set-url
      --ref string   git branch/tag/commit to track
```

#### `lanista source sync`

```text
Refresh the catalog view of a git source by re-pulling its working tree.
Sync is read-only — it does NOT install, update, or remove any blueprints,
templates, or roles. To apply upstream changes, re-run 'lanista source add
<sourceID>' to commit a fresh selection. Upload sources don't sync — push
a new tarball with 'lanista source update' instead.

Usage:
  lanista source sync [<sourceID>] [flags]

Flags:
      --force    force install: re-extract templates and source roles, and rerun ansible-galaxy with -f for galaxy roles and collections
      --global   admin only: install the source's roles and collections for all users
  -h, --help     help for sync
```

#### `lanista source update`

```text
Push new content to an existing upload-type source. The archive is
extracted in place of the old content and everything this source has
installed is re-applied against it. (For git sources, use 'source set-url'
to repoint the remote or change the tracked ref.)

  lanista source update <id> ./new-source.tar.gz  # replace content with a tarball
  lanista source update <id> -d ./source-dir      # tar a directory and replace

Usage:
  lanista source update <sourceID> [<tarball>] [flags]

Flags:
  -d, --directory string   tar a local directory and upload it as the new source content
      --global             admin only: install the source's roles and collections for all users
      --force              force install when the new archive triggers the inline reinstall
  -h, --help               help for update
```

### `lanista tailnet`

```text
Lanista runs its own Tailscale-compatible servers (Headscale), so no Tailscale account is needed.
People install the normal Tailscale app. On a tailnet they reach exactly the ranges they have access
to in Lanista; ranges never reach each other. Ranges join with this in their config:

  router:
    tailscale:
      enabled: true
      tailnet: <name>

Usage:
  lanista tailnet [command]

Aliases:
  tailnet, tailnets

Available Commands:
  create        Create a tailnet (admin)
  devices       List devices (admins: all, others: their own and the services)
  join          Get the command that adds a device
  list          List the tailnets you can use
  remove-device Remove a device from a tailnet
  rm            Delete a tailnet and disconnect its devices (admin)
  service       Shared services that every range on a tailnet may use (admin)
  set           Choose the ranges that may join (admin)

Flags:
  -h, --help   help for tailnet
```

#### `lanista tailnet create`

```text
Create a tailnet (admin)

Usage:
  lanista tailnet create <name> [flags]

Examples:
  lanista tailnet create team --shared
  lanista tailnet create client-x --address https://vpn.example.com

Flags:
      --address string   address devices use (default: http://<server's public IP>:<port>)
  -h, --help             help for create
      --shared           every range may join
```

#### `lanista tailnet devices`

```text
List devices (admins: all, others: their own and the services)

Usage:
  lanista tailnet devices <name> [flags]

Flags:
  -h, --help   help for devices
```

#### `lanista tailnet join`

```text
Prints a command to run on the device, which needs the normal Tailscale app. Its key works once, for an
hour. With --service (admin), the device becomes a shared service that ranges may use.

Usage:
  lanista tailnet join <name> [flags]

Flags:
  -h, --help             help for join
      --service string   add the device as this shared service (admin)
```

#### `lanista tailnet list`

```text
List the tailnets you can use

Usage:
  lanista tailnet list [flags]

Flags:
  -h, --help   help for list
```

#### `lanista tailnet remove-device`

```text
Remove a device from a tailnet

Usage:
  lanista tailnet remove-device <name> <device ID> [flags]

Flags:
  -h, --help   help for remove-device
```

#### `lanista tailnet rm`

```text
Delete a tailnet and disconnect its devices (admin)

Usage:
  lanista tailnet rm <name> [flags]

Flags:
  -h, --help   help for rm
```

#### `lanista tailnet service`

```text
A service is a machine outside the ranges, such as a file server. Range VMs may open connections to it on
its ports only. Ranges pick changes up on their next deploy (lanista range deploy -t tailscale).

Usage:
  lanista tailnet service [command]

Available Commands:
  add         Add or change a service
  rm          Remove a service

Flags:
  -h, --help   help for service
```

##### `lanista tailnet service add`

```text
Add or change a service

Usage:
  lanista tailnet service add <tailnet> <service> --ports PORTS [flags]

Examples:
  lanista tailnet service add team files --ports 445
  lanista tailnet join team --service files     # then run the printed command on the file server

Flags:
      --allow-in-testing   ranges may use it while testing mode is on
  -h, --help               help for add
      --ports string       ports, such as 445 or 80,443 or 8000-8100
      --protocol string    tcp or udp (default "tcp")
```

##### `lanista tailnet service rm`

```text
Remove a service

Usage:
  lanista tailnet service rm <tailnet> <service> [flags]

Flags:
  -h, --help   help for rm
```

#### `lanista tailnet set`

```text
Choose the ranges that may join (admin)

Usage:
  lanista tailnet set <name> [flags]

Flags:
  -h, --help             help for set
      --not-shared       only the ranges set with --ranges may join
      --ranges strings   range IDs that may join, separated by commas (replaces the list)
      --shared           every range may join
```

### `lanista templates`

```text
List, build, add, or get the status of templates

Usage:
  lanista templates [command]

Aliases:
  templates, template

Available Commands:
  abort       Kill any running packer processes for the given user (default: calling user)
  add         Add a template directory to lanista
  build       Build templates
  iso         Manage ISOs used by templates (list, upload, download, rm)
  list        List all templates
  logs        Get the latest packer logs
  rm          Remove a template for the given user (default: calling user)
  status      Get templates being built

Flags:
  -h, --help   help for templates
```

#### `lanista templates abort`

```text
Stops the running template builds of the user and empties their queue. Packer deletes the VMs it was building; the answer says so if one is left

Usage:
  lanista templates abort [flags]

Flags:
  -h, --help   help for abort
```

#### `lanista templates add`

```text
Add a specified directory to lanista as a template. Windows templates should include an Autounattend.xml file in the root of their directory

Usage:
  lanista templates add [flags]

Flags:
  -d, --directory string   the path to the local directory of the template to add to lanista
  -f, --force              remove the template directory if it exists on lanista before adding
  -h, --help               help for add
```

#### `lanista templates build`

```text
Build a template or all un-built templates

Usage:
  lanista templates build [flags]

Flags:
  -h, --help              help for build
  -n, --names strings     template names to build separated by commas (use 'all' to build all templates)
  -p, --parallel int      build templates in parallel (speeds things up). Specify what number of templates to build at a time (default 1)
      --var stringArray   set a template variable for this build, KEY=VALUE (repeatable), e.g. --var iso_file=local:iso/Win11.iso
      --var-file string   file with KEY=VALUE lines of template variables for this build (--var wins)
```

#### `lanista templates iso`

```text
Manage ISOs in the Proxmox ISO storage, e.g. the Windows media for the
non-evaluation templates. Uploading, downloading and removing are admin-only.

Usage:
  lanista templates iso [command]

Available Commands:
  download    Have Proxmox download an ISO from a URL into the ISO storage
  list        List ISOs in the Proxmox ISO storage
  rm          Remove an ISO from the Proxmox ISO storage
  upload      Upload a local ISO to the Proxmox ISO storage (resumable, checksum-verified)

Flags:
  -h, --help   help for iso
```

##### `lanista templates iso download`

```text
Have Proxmox download an ISO from a URL into the ISO storage

Usage:
  lanista templates iso download <url> [flags]

Flags:
      --checksum string             expected checksum of the ISO (recommended)
      --checksum-algorithm string   md5, sha1, sha224, sha256, sha384 or sha512 (default "sha256")
  -h, --help                        help for download
      --name string                 file name in the ISO storage (default: from the URL)
```

##### `lanista templates iso list`

```text
List ISOs in the Proxmox ISO storage

Usage:
  lanista templates iso list [flags]

Flags:
  -h, --help   help for list
```

##### `lanista templates iso rm`

```text
Remove an ISO from the Proxmox ISO storage

Usage:
  lanista templates iso rm <name.iso> [flags]

Flags:
  -h, --help   help for rm
```

##### `lanista templates iso upload`

```text
Upload a local ISO to the Proxmox ISO storage (resumable, checksum-verified)

Usage:
  lanista templates iso upload <file.iso> [flags]

Flags:
  -h, --help          help for upload
      --name string   file name in the ISO storage (default: the local file name)
      --resume        continue an interrupted upload
```

#### `lanista templates list`

```text
List all templates

Usage:
  lanista templates list [flags]

Flags:
  -h, --help   help for list
```

#### `lanista templates logs`

```text
Get the latest packer logs

Usage:
  lanista templates logs [flags]

Flags:
  -f, --follow           continuously poll the log and print new lines as they are written
  -h, --help             help for logs
      --history          show log history entries
      --id string        view a specific historical log entry by ID
  -t, --tail int         number of lines of the log from the end to print
  -v, --verbose-packer   print all lines from the packer log
```

#### `lanista templates rm`

```text
Removes any built VM template for the given name as well as the template directory. Will not remove built-in template directories that ship with Lanista.

Usage:
  lanista templates rm [flags]

Aliases:
  rm, remove, delete

Flags:
  -h, --help          help for rm
  -n, --name string   the name of the template to remove
```

#### `lanista templates status`

```text
Show the templates currently being built by packer

Usage:
  lanista templates status [flags]

Flags:
  -h, --help   help for status
```

### `lanista testing`

```text
Control the testing state of the range

Usage:
  lanista testing [command]

Available Commands:
  allow       allow a domain, IP, or file containing domains and IPs during testing
  deny        deny a previously allowed domain, IP, or file containing domains and IPs during testing
  start       Snapshot all testing VMs and block all outbound connections and DNS from testing VMs
  status      Get the current testing status as well as any allowed domains and IPs (alias: list)
  stop        Revert all testing VMs and enable all outbound connections and DNS from testing VMs
  update      Perform a Windows update on a VM or group of VMs

Flags:
  -h, --help   help for testing
```

#### `lanista testing allow`

```text
If providing a file, domains and IPs will be extracted with 
regex that require them to start at the beginning of a line.

Usage:
  lanista testing allow [flags]

Flags:
  -d, --domain string   A domain or comma separated list of domains (and HTTPS certificate CRL domains) to allow. Resolved on Lanista.
  -f, --file string     A file containing domains and/or IPs to allow
  -h, --help            help for allow
  -i, --ip string       An IP or comma separated list of IPs to allow
```

#### `lanista testing deny`

```text
If providing a file, domains and IPs will be extracted with 
regex that require them to start at the beginning of a line.

Usage:
  lanista testing deny [flags]

Flags:
  -d, --domain string   A domain or comma separated list of domains to deny.
  -f, --file string     A file containing domains and/or IPs to deny
  -h, --help            help for deny
  -i, --ip string       An IP or comma separated list of IPs to deny
```

#### `lanista testing start`

```text
Snapshot all testing VMs and block all outbound connections and DNS from testing VMs

Usage:
  lanista testing start [flags]

Flags:
  -h, --help   help for start
```

#### `lanista testing status`

```text
Get the current testing status as well as any allowed domains and IPs (alias: list)

Usage:
  lanista testing status [flags]

Aliases:
  status, list

Flags:
  -h, --help   help for status
```

#### `lanista testing stop`

```text
Revert all testing VMs and enable all outbound connections and DNS from testing VMs

Usage:
  lanista testing stop [flags]

Flags:
      --force   force lanista to exit testing mode even if one or more snapshot reverts fails
  -h, --help    help for stop
```

#### `lanista testing update`

```text
Perform a Windows update on a VM or group of VMs

Usage:
  lanista testing update [flags]

Flags:
  -h, --help          help for update
  -n, --name string   A VM name (JD-win10-21h2-enterprise-x64-1) or group name (JD_windows_endpoints) to update with Windows Update
```

### `lanista update`

```text
Update the Lanista client

Usage:
  lanista update [command]

Aliases:
  update, upgrade

Available Commands:
  client      Update this Lanista client from the GitHub releases

Flags:
  -h, --help   help for update
```

#### `lanista update client`

```text
Downloads the client for this platform from the Lanista GitHub releases, verifies it
against the release checksums, and replaces this binary. Set LANISTA_REPO to use a
different fork, and GITHUB_TOKEN if that is private.

Usage:
  lanista update client [flags]

Flags:
      --force            reinstall even if already at that version
  -h, --help             help for client
      --version string   install this release tag instead of the latest
```

### `lanista users`

```text
Perform actions related to users

Usage:
  lanista users [command]

Aliases:
  users, user

Available Commands:
  add         Add a user to Lanista
  apikey      Get a new Lanista apikey for a user
  approve     Make the accounts of people who asked for one (admin only)
  creds       Perform actions related to Proxmox credentials
  demote      Make an admin a normal user
  list        List information about a user (alias: status)
  promote     Make a user an admin of Lanista
  reject      Refuse people who asked for an account (admin only)
  rm          Remove a user from Lanista
  waiting     Show who asked for an account with an invite link (admin only)
  wireguard   Get the Lanista wireguard configuration for a user

Flags:
  -h, --help   help for users
```

#### `lanista users add`

```text
Add a user to Lanista

Usage:
  lanista users add [flags]

Flags:
  -a, --admin             set this flag to make the user an admin of Lanista
  -e, --email string      the email for the user
  -h, --help              help for add
  -n, --name string       the name of the user (typically 'first last')
  -p, --password string   the password for the user (must be at least 8 characters long, omit to prompt and generate a random password)
  -i, --userid string     the UserID of the new user (2-20 chars, typically capitalized initials)
```

#### `lanista users apikey`

```text
Get a new Lanista apikey for a user

Usage:
  lanista users apikey [flags]

Flags:
  -h, --help        help for apikey
      --no-prompt   skip the confirmation prompt
      --value       output only the API key value without table formatting
```

#### `lanista users approve`

```text
Make the accounts of people who asked for one (admin only)

Usage:
  lanista users approve <userID>... [flags]

Flags:
  -h, --help      help for approve
      --no-wait   return at once instead of waiting for the accounts
```

#### `lanista users creds`

```text
Perform actions related to Proxmox credentials

Usage:
  lanista users creds [command]

Available Commands:
  get         Get Proxmox credentials for a user
  set         Set the proxmox password for a Lanista user

Flags:
  -h, --help   help for creds
```

##### `lanista users creds get`

```text
Get Proxmox credentials for a user

Usage:
  lanista users creds get [flags]

Flags:
  -h, --help   help for get
```

##### `lanista users creds set`

```text
Set the proxmox password for a Lanista user

Usage:
  lanista users creds set [flags]

Flags:
  -h, --help              help for set
  -p, --password string   the proxmox password of the user (omit to be asked for it)
  -i, --userid string     the UserID of the user (default: the user ID of the API key)
```

#### `lanista users demote`

```text
Make an admin a normal user

Usage:
  lanista users demote [flags]

Flags:
  -h, --help            help for demote
  -i, --userid string   the UserID of the user
```

#### `lanista users list`

```text
Optionally supply the value "all" to retrieve
	information about all users.

Usage:
  lanista users list [all] [flags]

Aliases:
  list, status

Flags:
  -h, --help   help for list
```

#### `lanista users promote`

```text
Make a user an admin of Lanista

Usage:
  lanista users promote [flags]

Flags:
  -h, --help            help for promote
  -i, --userid string   the UserID of the user
```

#### `lanista users reject`

```text
Refuse people who asked for an account (admin only)

Usage:
  lanista users reject <userID>... [flags]

Flags:
  -h, --help   help for reject
```

#### `lanista users rm`

```text
Remove a user from Lanista

Usage:
  lanista users rm [flags]

Aliases:
  rm, remove, delete

Flags:
      --delete-range    also delete the range that was made with the user, and its VMs
  -h, --help            help for rm
      --no-prompt       skip the confirmation prompt
  -i, --userid string   the UserID of the user to remove
```

#### `lanista users waiting`

```text
Show who asked for an account with an invite link (admin only)

Usage:
  lanista users waiting [flags]

Flags:
  -h, --help   help for waiting
```

#### `lanista users wireguard`

```text
Get the Lanista wireguard configuration for a user

Usage:
  lanista users wireguard [flags]

Flags:
  -h, --help   help for wireguard
```

### `lanista version`

```text
Prints the version of this lanista binary.
The version includes the SemVer version and the first
8 character of the git commit hash of the commit
this binary was built from.

Usage:
  lanista version [flags]

Flags:
  -h, --help   help for version
```

### `lanista vm`

```text
Perform actions on VMs

Usage:
  lanista vm [command]

Available Commands:
  console     Print the link to a VM's screen, to use when the network or login of the VM is broken
  destroy     Destroy a VM

Flags:
  -h, --help   help for vm
```

#### `lanista vm console`

```text
Print the link to a VM's screen, to use when the network or login of the VM is broken

Usage:
  lanista vm console <VM name or ID> [flags]

Flags:
  -h, --help   help for console
```

#### `lanista vm destroy`

```text
Destroy a VM. The VM will be stopped if running and then permanently deleted.

Usage:
  lanista vm destroy <VM name or ID> [flags]

Aliases:
  destroy, rm, delete

Flags:
  -h, --help        help for destroy
      --no-prompt   skip the confirmation prompt
```
