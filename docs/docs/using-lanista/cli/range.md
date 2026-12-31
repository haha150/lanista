<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista range
<!-- /nav -->

# lanista range

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Deploy a range](../../quick-start/deploy-range.md), [Range Configuration](../../configuration.md)

Perform actions on your range

| Command | What it does |
| --- | --- |
| [`lanista range abort`](#lanista-range-abort) | Kill the ansible process deploying a range |
| [`lanista range accessible`](#lanista-range-accessible) | List all ranges accessible to the current user |
| [`lanista range assign`](#lanista-range-assign) | Assign a range to a user (admin only) |
| [`lanista range auto-shutdown`](#lanista-range-auto-shutdown) | Manage range auto-shutdown settings |
| [`lanista range config`](#lanista-range-config) | Get or set a range configuration |
| [`lanista range create`](#lanista-range-create) | Create a new range |
| [`lanista range default`](#lanista-range-default) | Get or set the default range ID for a user |
| [`lanista range deploy`](#lanista-range-deploy) | Deploy a range, running specific tags if specified |
| [`lanista range errors`](#lanista-range-errors) | Parse the latest deploy logs from your range and print any non-ignored fatal errors |
| [`lanista range etc-hosts`](#lanista-range-etc-hosts) | Get an /etc/hosts formatted file for all hosts in the range |
| [`lanista range expire`](#lanista-range-expire) | Delete all VMs of a range at a date (its end date) |
| [`lanista range gettags`](#lanista-range-gettags) | Get the ansible tags available for use with deploy |
| [`lanista range inventory`](#lanista-range-inventory) | Get the ansible inventory file for a range |
| [`lanista range link`](#lanista-range-link) | Allow controlled traffic between this range and another range |
| [`lanista range list`](#lanista-range-list) | List details about your range (alias: status) |
| [`lanista range logs`](#lanista-range-logs) | Get the latest deploy logs from your range |
| [`lanista range machine-credentials`](#lanista-range-machine-credentials) | Download a range's machine credentials as a ZIP |
| [`lanista range plan`](#lanista-range-plan) | Show what a deploy would change, without changing anything |
| [`lanista range rdp`](#lanista-range-rdp) | Get a zip of RDP configuration files for all Windows hosts in a range |
| [`lanista range revoke`](#lanista-range-revoke) | Revoke range access from a user (admin only) |
| [`lanista range rm`](#lanista-range-rm) | Destroy all VMs in your range (keeps range) |
| [`lanista range rm-range`](#lanista-range-rm-range) | Delete your range object from database and optionally destroy all VMs |
| [`lanista range schedule`](#lanista-range-schedule) | Turn the VMs of a range on and off at fixed times |
| [`lanista range tailscale`](#lanista-range-tailscale) | Show the Tailscale status of the range router |
| [`lanista range taskoutput`](#lanista-range-taskoutput) | Get the output of a task by name from the latest deploy logs |
| [`lanista range update`](#lanista-range-update) | Update label fields on a range (name, description, purpose) |
| [`lanista range users`](#lanista-range-users) | List users with access to a range (admin only) |
| [`lanista range wireguard`](#lanista-range-wireguard) | Get the inbound WireGuard client configs of a range (router.inbound_wireguard) |

## `lanista range abort`

Kill the ansible process deploying a range

```text
lanista range abort [flags]
```

**Examples**

```bash
lanista range abort
```

## `lanista range accessible`

List all ranges that the current user can access, including direct assignments and group-based access.

```text
lanista range accessible [flags]
```

**Examples**

```bash
lanista range accessible
```

## `lanista range assign`

Assign an existing range to a user, granting them direct access. Admin privileges required.

```text
lanista range assign [userID] [rangeID] [flags]
```

**Examples**

```bash
# User EH may now use range JD
lanista range assign EH JD
```

See also: [Share a range](../sharing.md)

## `lanista range auto-shutdown`

Manage range auto-shutdown settings

| Command | What it does |
| --- | --- |
| [`lanista range auto-shutdown get`](#lanista-range-auto-shutdown-get) | Get current range auto-shutdown settings |
| [`lanista range auto-shutdown reset`](#lanista-range-auto-shutdown-reset) | Reset range auto-shutdown timeout to server default |
| [`lanista range auto-shutdown set`](#lanista-range-auto-shutdown-set) | Set range auto-shutdown timeout |

See also: [Auto Shutdown](../../administration/auto-shutdown.md)

## `lanista range auto-shutdown get`

Get current range auto-shutdown settings

```text
lanista range auto-shutdown get [flags]
```

**Examples**

```bash
lanista range auto-shutdown get
```

## `lanista range auto-shutdown reset`

Reset the per-range auto-shutdown timeout override so the range falls back to the server default.

```text
lanista range auto-shutdown reset
```

```text
lanista range auto-shutdown reset [flags]
```

**Examples**

```bash
lanista range auto-shutdown reset
```

## `lanista range auto-shutdown set`

Set range auto-shutdown timeout

```text
lanista range auto-shutdown set [flags]
```

**Examples**

```bash
# Shut down after 4 hours without use
lanista range auto-shutdown set -t 4h
# Never
lanista range auto-shutdown set -t 0
```

**Options**

| Option | Meaning |
| --- | --- |
| `-t`, `--timeout <text>` | Inactivity timeout duration (e.g., '4h', '30m', '0' to disable) |

## `lanista range config`

Get or set a range configuration

| Command | What it does |
| --- | --- |
| [`lanista range config add-vm`](#lanista-range-config-add-vm) | Add a VM to the range config |
| [`lanista range config edit`](#lanista-range-config-edit) | Edit the range configuration in an editor |
| [`lanista range config edit-vm`](#lanista-range-config-edit-vm) | Change a VM in the range config |
| [`lanista range config get`](#lanista-range-config-get) | Get the current Lanista range configuration for a user |
| [`lanista range config rm-vm`](#lanista-range-config-rm-vm) | Remove a VM from the range config |
| [`lanista range config router`](#lanista-range-config-router) | Set the CPU, RAM and node of the range's router |
| [`lanista range config rule`](#lanista-range-config-rule) | Show, add and remove the firewall rules of a range |
| [`lanista range config set`](#lanista-range-config-set) | Set the configuration for a range |
| [`lanista range config traffic`](#lanista-range-config-traffic) | Allow or block traffic between the range's networks and to the internet |

See also: [Range Configuration](../../configuration.md)

## `lanista range config add-vm`

Adds a VM to the saved range config. Only the template is needed; the rest has defaults. This deploys nothing. The Builder page of the web UI does the same.

```text
lanista range config add-vm [name] [flags]
```

**Examples**

```bash
lanista range config add-vm web01 -t debian-13-x64-server
lanista range config add-vm dc01 -t win2022-server-x64-standard --domain corp.lab --domain-role primary-dc
lanista range config add-vm pc01 -t win11-25h2-x64-pro --domain corp.lab --office 2021 --packages firefox,7zip
```

**Options**

| Option | Meaning |
| --- | --- |
| `--additional-tools` | Windows: install Firefox, Chrome, VS Code, 7-Zip, Burp Suite and other tools |
| `--autologon-password <text>` | Windows: the password of that user |
| `--autologon-user <text>` | Windows: sign in this user when the VM starts (default: localuser, or the domain user) |
| `--cpus <number>` | CPU cores (default for a new VM: 2 for a Linux server, else 4) |
| `--dns <a,b,…>` | more names for the VM in the range, separated by commas, for example www.corp.lab |
| `--domain <text>` | Windows: the Active Directory domain, for example corp.lab |
| `--domain-role <text>` | Windows: primary-dc, alt-dc or member (default member) |
| `--force` | change the config even while testing mode is on |
| `--ip <number>` | the last number of the IP address, 1 to 253 (default: a free one) |
| `--keep` | leave the VM when `lanista range rm` deletes the others |
| `--node <text>` | in a cluster: the node for a new VM (default: the one with the most free resources). "" removes it |
| `--office <number>` | Windows: Microsoft Office 2013, 2016, 2019 or 2021 |
| `--packages <a,b,…>` | programs to install, separated by commas (Windows: Chocolatey names) |
| `--ram <number>` | RAM in GB (default for a new VM: 2 for a Linux server, else 8) |
| `--role-var <text>` | a setting for the roles, as KEY=VALUE. Can be repeated. KEY= removes it |
| `--roles <a,b,…>` | Ansible roles, separated by commas (see `lanista ansible role list`) |
| `--sysprep` | Windows: run Sysprep first, which gives the VM an identity of its own |
| `-t`, `--template <text>` | the template, with or without "-template" at the end (see `lanista templates list`) |
| `--testing-block-internet` | cut the VM off from the internet while testing (default true) |
| `--testing-snapshot` | snapshot the VM when testing starts, and go back to it at the end (default true) |
| `--visual-studio <number>` | Windows: Visual Studio 2017, 2019 or 2022 |
| `--vlan <number>` | the network, 2 to 255 (default for a new VM: 10) |

## `lanista range config edit`

Edit the range configuration either in a built-in editor or an external editor specified by --editor

```text
lanista range config edit [flags]
```

**Examples**

```bash
lanista range config edit
lanista range config edit -e nano
```

**Options**

| Option | Meaning |
| --- | --- |
| `-e`, `--editor <text>` | external editor to use (e.g., vim, nano, code) |
| `-f`, `--file <text>` | path to a file to read in for editing (default: get config from server) |
| `--force` | force the configuration to be updated, even with testing enabled |
| `-t`, `--temp-file-path <text>` | temporary file path for external editor (default "/tmp/lanista-config.yml") |

## `lanista range config edit-vm`

Changes a VM in the saved range config. Only what you give changes. --domain "", --packages "", --roles "", --dns "", --autologon-user "", --office 0 and --visual-studio 0 remove the setting.

A deploy does not change the template, CPU, RAM or network of a VM that already exists: destroy the VM first.

```text
lanista range config edit-vm <name> [flags]
```

**Examples**

```bash
lanista range config edit-vm web01 --cpus 4 --ram 8
lanista range config edit-vm pc01 --vlan 20 --name pc02
lanista range config edit-vm web01 --roles geerlingguy.docker --role-var docker_edition=ce --role-var 'docker_users=[debian]'
```

**Options**

| Option | Meaning |
| --- | --- |
| `--additional-tools` | Windows: install Firefox, Chrome, VS Code, 7-Zip, Burp Suite and other tools |
| `--autologon-password <text>` | Windows: the password of that user |
| `--autologon-user <text>` | Windows: sign in this user when the VM starts (default: localuser, or the domain user) |
| `--cpus <number>` | CPU cores (default for a new VM: 2 for a Linux server, else 4) |
| `--dns <a,b,…>` | more names for the VM in the range, separated by commas, for example www.corp.lab |
| `--domain <text>` | Windows: the Active Directory domain, for example corp.lab |
| `--domain-role <text>` | Windows: primary-dc, alt-dc or member (default member) |
| `--force` | change the config even while testing mode is on |
| `--ip <number>` | the last number of the IP address, 1 to 253 (default: a free one) |
| `--keep` | leave the VM when `lanista range rm` deletes the others |
| `--name <text>` | a new name |
| `--node <text>` | in a cluster: the node for a new VM (default: the one with the most free resources). "" removes it |
| `--office <number>` | Windows: Microsoft Office 2013, 2016, 2019 or 2021 |
| `--packages <a,b,…>` | programs to install, separated by commas (Windows: Chocolatey names) |
| `--ram <number>` | RAM in GB (default for a new VM: 2 for a Linux server, else 8) |
| `--role-var <text>` | a setting for the roles, as KEY=VALUE. Can be repeated. KEY= removes it |
| `--roles <a,b,…>` | Ansible roles, separated by commas (see `lanista ansible role list`) |
| `--sysprep` | Windows: run Sysprep first, which gives the VM an identity of its own |
| `-t`, `--template <text>` | the template, with or without "-template" at the end (see `lanista templates list`) |
| `--testing-block-internet` | cut the VM off from the internet while testing (default true) |
| `--testing-snapshot` | snapshot the VM when testing starts, and go back to it at the end (default true) |
| `--visual-studio <number>` | Windows: Visual Studio 2017, 2019 or 2022 |
| `--vlan <number>` | the network, 2 to 255 (default for a new VM: 10) |

## `lanista range config get`

Provide the 'example' argument to get an example range configuration

```text
lanista range config get [example] [flags]
```

**Examples**

```bash
lanista range config get > config.yml
# A long example with explanations
lanista range config get example
```

## `lanista range config rm-vm`

Removes a VM from the saved range config, or with --all everything in it, to start empty. A VM that is already deployed keeps running: delete it with `lanista vm destroy`.

```text
lanista range config rm-vm <name> [flags]
```

**Examples**

```bash
lanista range config rm-vm web01
lanista range config rm-vm --all
```

**Options**

| Option | Meaning |
| --- | --- |
| `--all` | remove all VMs and firewall rules, to start empty |
| `--force` | change the config even while testing mode is on |

## `lanista range config router`

Every range has a router, which a deploy makes first: 2 CPU cores and 2 GB RAM if you don't change it. A router that is already deployed keeps its CPU, RAM and node.

```text
lanista range config router [flags]
```

**Examples**

```bash
lanista range config router --cpus 4 --ram 4
```

**Options**

| Option | Meaning |
| --- | --- |
| `--cpus <number>` | CPU cores |
| `--force` | change the config even while testing mode is on |
| `--node <text>` | in a cluster: the node for a new router. "" removes it |
| `--ram <number>` | RAM in GB |

## `lanista range config rule`

Firewall rules for traffic between the range's networks, to the internet and to VPN users. When more than one rule fits, the one furthest down in the list wins. Traffic that no rule names follows `lanista range config traffic`. Deploy only the rules with `lanista range deploy -t network`.

| Command | What it does |
| --- | --- |
| [`lanista range config rule add`](#lanista-range-config-rule-add) | Add a rule |
| [`lanista range config rule list`](#lanista-range-config-rule-list) | Show the rules |
| [`lanista range config rule rm`](#lanista-range-config-rule-rm) | Remove a rule |

Also: `rules`

See also: [Networking](../../infrastructure-operations/networking.md)

## `lanista range config rule add`

Adds a rule at the end of the list, or with --before further up. When more than one rule fits, the one furthest down in the list wins.

--from and --to take:

```text
web01       a VM of the range config
10          a network
10.21       one address in network 10; 10.21-30 for several
all         all networks of the range
public      the internet, and everything else outside of the range
wireguard   people on the VPN
```

```text
lanista range config rule add <name> [flags]
```

**Examples**

```bash
lanista range config rule add web --from 20 --to web01 --ports 80,443
lanista range config rule add no-internet --from 30 --to public --block
```

**Options**

| Option | Meaning |
| --- | --- |
| `--before <text>` | put it above this rule, which then wins over it |
| `--block` | block the traffic instead of allowing it |
| `--force` | change the config even while testing mode is on |
| `--from <text>` | where the traffic comes from |
| `--ports <text>` | 80, 80,443 or 8000:8100 (default: all) |
| `--protocol <text>` | tcp, udp, icmp, sctp, … or all (default: tcp with --ports, else all) |
| `--to <text>` | where it goes |

## `lanista range config rule list`

Show the rules

```text
lanista range config rule list [flags]
```

**Examples**

```bash
lanista range config rule list
```

## `lanista range config rule rm`

Remove a rule

```text
lanista range config rule rm <name> [flags]
```

**Examples**

```bash
lanista range config rule rm no-internet
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | change the config even while testing mode is on |

Also: `remove`, `delete`

## `lanista range config set`

Set the configuration for a range

```text
lanista range config set [flags]
```

**Examples**

```bash
lanista range config set -f config.yml
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--file <text>` | the range configuration file |
| `--force` | force the configuration to be updated, even with testing enabled |

## `lanista range config traffic`

Sets what happens to traffic that no firewall rule in the range config names.

```text
lanista range config traffic [flags]
```

**Examples**

```bash
lanista range config traffic --between-networks block --internet allow
```

**Options**

| Option | Meaning |
| --- | --- |
| `--between-networks <text>` | allow or block |
| `--force` | change the config even while testing mode is on |
| `--internet <text>` | allow or block |

See also: [Networking](../../infrastructure-operations/networking.md)

## `lanista range create`

Create a new range with a name and pool name. Description, purpose, and userID are optional.

Pass --from-blueprint &lt;id&gt; to seed the new range from an existing blueprint (local id or source-prefixed, e.g. 'bsl/goad'). Lanista checks access and subscription roles before creating the range. Then run `lanista range deploy`.

```text
lanista range create [flags]
```

**Examples**

```bash
lanista range create -r LAB1 -n "Lab 1"
# For two users, with the config of a blueprint
lanista range create -r GOAD -n "GOAD" --from-blueprint bsl/goad --users JD,EH
```

**Options**

| Option | Meaning |
| --- | --- |
| `-d`, `--description <text>` | Description of the range |
| `--from-blueprint <text>` | blueprintID to apply to the new range (e.g. 'my-lab' or 'bsl/goad') |
| `-n`, `--name <text>` | Name of the range |
| `-o`, `--purpose <text>` | Purpose of the range |
| `--range-number <number>` | Specific range number to assign (optional) |
| `--users <text>` | Comma-separated list of User IDs to assign the range to (optional). By default the current user is assigned. To assign no users to the range, use --users 'none' |

## `lanista range default`

Get or set the default range ID for a user

| Command | What it does |
| --- | --- |
| [`lanista range default get`](#lanista-range-default-get) | Get the default range ID for a user |
| [`lanista range default set`](#lanista-range-default-set) | Set the default range ID for a user |

## `lanista range default get`

Get the default range ID for a user

```text
lanista range default get [flags]
```

**Examples**

```bash
lanista range default get
```

## `lanista range default set`

Set the default range ID for a user

```text
lanista range default set [rangeID] [flags]
```

**Examples**

```bash
lanista range default set LAB1
```

## `lanista range deploy`

Deploy a range, running specific tags if specified

```text
lanista range deploy [flags]
```

**Examples**

```bash
lanista range deploy
# Only run the Ansible roles, and only on one VM
lanista range deploy -t user-defined-roles -l web01
# Everything except two VMs, which stay as they are
lanista range deploy --exclude web01,db01
# Another range than your default one
lanista range deploy -r LAB1
```

**Options**

| Option | Meaning |
| --- | --- |
| `-x`, `--exclude <a,b,…>` | leave these VMs alone, comma separated: they are not made, started or changed |
| `--force` | force the deployment if testing is enabled (default: false) |
| `-l`, `--limit <text>` | only these VMs or groups, comma separated: web01, 'web\*', or '!web01' for all others |
| `--only-roles <text>` | limit the user defined roles to be run to this comma separated list of roles |
| `-t`, `--tags <text>` | the ansible tags to run for this deploy (default: all) |
| `-v`, `--verbose-ansible` | enable verbose output from ansible during the deploy (default: false) |

Also: `build`

See also: [Deploy a range](../../quick-start/deploy-range.md), [Deploy Tags](../tags.md)

## `lanista range errors`

Parse the latest deploy logs from your range and print any non-ignored fatal errors

```text
lanista range errors [flags]
```

**Examples**

```bash
lanista range errors
```

Also: `error`

See also: [Ansible Issues](../../troubleshooting/ansible.md)

## `lanista range etc-hosts`

Get an /etc/hosts formatted file for all hosts in the range

```text
lanista range etc-hosts [flags]
```

**Examples**

```bash
lanista range etc-hosts
# Add the names of your VMs to this computer
lanista range etc-hosts | sudo tee -a /etc/hosts
```

## `lanista range expire`

The end date of a range: at that time Lanista deletes all its VMs, like `lanista range rm`. The range, its config and who has access stay. Without a subcommand: show the end date.

| Command | What it does |
| --- | --- |
| [`lanista range expire off`](#lanista-range-expire-off) | Remove the end date |
| [`lanista range expire set`](#lanista-range-expire-set) | Set the end date |

```text
lanista range expire [flags]
```

**Examples**

```bash
lanista range expire
```

See also: [Schedule and End Date](../../administration/schedule-and-end-date.md)

## `lanista range expire off`

Remove the end date

```text
lanista range expire off [flags]
```

**Examples**

```bash
lanista range expire off
```

## `lanista range expire set`

Set the end date. Shows which VMs would be deleted and when, and asks before it does anything.

A deploy does not change the end date.

```text
lanista range expire set [flags]
```

**Examples**

```bash
lanista range expire set --in 5d
lanista range expire set --at "2027-01-08 18:00"
```

**Options**

| Option | Meaning |
| --- | --- |
| `--at <text>` | date and time in the time zone of the server, like "2027-01-08 18:00" |
| `--in <text>` | how long from now, like 5d, 12h or 1w2d |
| `--no-prompt` | skip the confirmation prompt |

## `lanista range gettags`

Get the ansible tags available for use with deploy

```text
lanista range gettags [flags]
```

**Examples**

```bash
lanista range gettags
```

See also: [Deploy Tags](../tags.md)

## `lanista range inventory`

Get the ansible inventory file for a range

```text
lanista range inventory [flags]
```

**Examples**

```bash
lanista range inventory > inventory.yml
```

**Options**

| Option | Meaning |
| --- | --- |
| `--all` | return inventory for all ranges this user has access to (useful for admin users) |

## `lanista range link`

Ranges are isolated from each other. A link opens exactly the traffic its rules describe, in the given direction, and nothing else. If you do not have access to the other range, someone who does must approve the link before it takes effect.

| Command | What it does |
| --- | --- |
| [`lanista range link add`](#lanista-range-link-add) | Link this range to another range |
| [`lanista range link apply`](#lanista-range-link-apply) | Re-apply this range's links to its router (no VM changes) |
| [`lanista range link approve`](#lanista-range-link-approve) | Approve a link that another user created to your range |
| [`lanista range link list`](#lanista-range-link-list) | List the links of this range |
| [`lanista range link rm`](#lanista-range-link-rm) | Remove a link |
| [`lanista range link test`](#lanista-range-link-test) | Try a link's rules live, from inside the VMs |

Also: `links`

See also: [Range Links](../../infrastructure-operations/range-links.md)

## `lanista range link add`

Link this range to another range

```text
lanista range link add --to RANGE (--out|--in|--both) SRC_VLAN:DST_VLAN[:PROTO[:PORTS]] [flags]
```

**Examples**

```bash
# VMs in this range's VLAN 10 may open SSH to VLAN 20 of range TEAM2
lanista range link add --to TEAM2 --out 10:20:tcp:22
# everything both ways, also while testing mode is on
lanista range link add --to TEAM2 --both all:all --allow-in-testing
```

**Options**

| Option | Meaning |
| --- | --- |
| `--allow-in-testing` | keep the link open while either range is in testing mode |
| `--both <text>` | same rule in both directions (repeatable) |
| `--description <text>` | free-text note |
| `--in <text>` | traffic the other range may open to this range (repeatable) |
| `--out <text>` | traffic this range may open to the other range (repeatable) |
| `--to <text>` | ID of the range to link to |

## `lanista range link apply`

Re-apply this range's links to its router (no VM changes)

```text
lanista range link apply [flags]
```

**Examples**

```bash
lanista range link apply
```

## `lanista range link approve`

Approve a link that another user created to your range

```text
lanista range link approve <link ID> [flags]
```

**Examples**

```bash
# `lanista range link list` shows the IDs
lanista range link approve x7p2m9k4q1w8e5r
```

## `lanista range link list`

List the links of this range

```text
lanista range link list [flags]
```

**Examples**

```bash
lanista range link list
```

## `lanista range link rm`

Remove a link

```text
lanista range link rm <link ID> [flags]
```

**Examples**

```bash
lanista range link rm x7p2m9k4q1w8e5r
```

Also: `remove`, `delete`

## `lanista range link test`

Opens real connections from running VMs on both sides (through the QEMU guest agent) and compares the outcome with the link's rules. Exits with status 1 if something does not match.

```text
lanista range link test <link ID> [flags]
```

**Examples**

```bash
lanista range link test x7p2m9k4q1w8e5r
```

## `lanista range list`

List details about your range (alias: status)

```text
lanista range list [all] [flags]
```

**Examples**

```bash
lanista range list
# All ranges you have access to
lanista range list all
lanista range list -r LAB1 --details
```

**Options**

| Option | Meaning |
| --- | --- |
| `--details` | show additional VM details: OS version, license status (Windows), and last update (Windows) |

Also: `status`, `get`

## `lanista range logs`

Get the latest deploy logs from your range

```text
lanista range logs [flags]
```

**Examples**

```bash
# Watch a deploy
lanista range logs -f
lanista range logs -t 50
# Older deploys
lanista range logs --history
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--follow` | continuously poll the log and print new lines as they are written |
| `--history` | show log history entries |
| `--id <text>` | view a specific historical log entry by ID |
| `-t`, `--tail <number>` | number of lines of the log from the end to print |

## `lanista range machine-credentials`

Download the existing SSH private key, public key, and connection instructions for a range. This does not create or rotate credentials.

The archive grants administrative access to the range. Keep it private.

```text
lanista range machine-credentials [flags]
```

**Examples**

```bash
lanista range machine-credentials -o jd-keys.zip
```

**Options**

| Option | Meaning |
| --- | --- |
| `-o`, `--output <text>` | the output file path (default "machine-credentials.zip") |

See also: [SSH key authentication (`use_cert_auth`)](../ssh-key-authentication.md)

## `lanista range plan`

Compares the saved range config (or a local file with -f, which is not saved) with the deployed VMs, and checks validation, quotas and testing mode.

A deploy creates missing VMs and configures existing ones again. It does not change the CPU, RAM, VLAN or template of existing VMs, and does not delete VMs you removed from the config; the plan points these out. Exits with status 2 if a deploy would be refused.

```text
lanista range plan [flags]
```

**Examples**

```bash
lanista range plan
# Check a file before you upload it
lanista range plan -f config.yml
```

**Options**

| Option | Meaning |
| --- | --- |
| `-f`, `--file <text>` | plan this local config file instead of the saved one |

## `lanista range rdp`

The RDP zip file will contain two configs for each Windows box: one for the domainadmin user, and another for the domainuser user

```text
lanista range rdp [flags]
```

**Examples**

```bash
lanista range rdp -o jd-rdp.zip
```

**Options**

| Option | Meaning |
| --- | --- |
| `-o`, `--output <text>` | the output file path (default "rdp.zip") |

See also: [Connect to Your Machines](../connect.md)

## `lanista range revoke`

Revoke a user's direct access to a range. Admin privileges required.

```text
lanista range revoke [userID] [rangeID] [flags]
```

**Examples**

```bash
lanista range revoke EH JD
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | force the access action even if the target router is inaccessible |

See also: [Share a range](../sharing.md)

## `lanista range rm`

Destroy all VMs in your range but keep the range object in the database. Use this to start fresh with your range configuration. VMs with `keep: true` in the config stay, and then the router too.

```text
lanista range rm [flags]
```

**Examples**

```bash
# Deletes the VMs; the range and its config stay
lanista range rm -r LAB1
# Also those with `keep: true` in the config
lanista range rm -r LAB1 --all
```

**Options**

| Option | Meaning |
| --- | --- |
| `--all` | also destroy the VMs that the config says to keep |
| `--no-prompt` | skip the confirmation prompt |

Also: `rm-vms`, `destroy`

## `lanista range rm-range`

Delete your range object from the database and destroy all VMs. Use --force to delete all VMs.

```text
lanista range rm-range [flags]
```

**Examples**

```bash
# Deletes the range itself, and with --force also its VMs
lanista range rm-range -r LAB1 --force
```

**Options**

| Option | Meaning |
| --- | --- |
| `--force` | force deletion of range even if it has VMs |
| `--no-prompt` | skip the confirmation prompt |

Also: `destroy-range`

## `lanista range schedule`

Turn the VMs of a range on and off at fixed times. Without a subcommand: show the schedule.

The times are in the time zone of the server, which the answer names. Lanista acts once at each time: VMs that you turn on or off afterwards stay as they are.

| Command | What it does |
| --- | --- |
| [`lanista range schedule off`](#lanista-range-schedule-off) | Remove the schedule |
| [`lanista range schedule set`](#lanista-range-schedule-set) | Set the times and days |

```text
lanista range schedule [flags]
```

**Examples**

```bash
lanista range schedule
```

See also: [Schedule and End Date](../../administration/schedule-and-end-date.md)

## `lanista range schedule off`

Remove the schedule

```text
lanista range schedule off [flags]
```

**Examples**

```bash
lanista range schedule off
```

## `lanista range schedule set`

Set the times and days. This replaces the schedule that the range has.

Leave out --start or --stop if only one of them should happen. A stop that is earlier than the start is on the next day.

```text
lanista range schedule set [flags]
```

**Examples**

```bash
lanista range schedule set --start 08:00 --stop 18:00 --days mon-fri
lanista range schedule set --stop 20:00
```

**Options**

| Option | Meaning |
| --- | --- |
| `--days <text>` | the days, like mon-fri or mon,wed,sat (default: every day) |
| `--start <text>` | when to turn the VMs on, like 08:00 |
| `--stop <text>` | when to shut the VMs down, like 18:00 |

## `lanista range tailscale`

Show the Tailscale status of the range router

```text
lanista range tailscale [flags]
```

**Examples**

```bash
lanista range tailscale
```

See also: [Tailscale](../../infrastructure-operations/tailscale.md)

## `lanista range taskoutput`

Get the output of a task by name from the latest deploy logs

```text
lanista range taskoutput <task name> [flags]
```

**Examples**

```bash
lanista range taskoutput "Install all updates and reboot as many times as needed"
```

## `lanista range update`

Update label fields on a range. Lifecycle-related fields (testing allowlists, autoshutdown, etc.) have their own dedicated commands and are not editable here.

At least one of --name, --description, --purpose must be provided. Pass an empty string to clear a field.

```text
lanista range update <rangeID> [flags]
```

**Examples**

```bash
lanista range update LAB1 --name "Lab 1" --purpose training
```

**Options**

| Option | Meaning |
| --- | --- |
| `--description <text>` | range description |
| `--name <text>` | range name |
| `--purpose <text>` | range purpose |

## `lanista range users`

List all users who have access to a specific range, including direct and group-based access. Admin privileges required.

```text
lanista range users [rangeID] [flags]
```

**Examples**

```bash
lanista range users LAB1
```

## `lanista range wireguard`

Get the inbound WireGuard client configs of a range (router.inbound_wireguard)

| Command | What it does |
| --- | --- |
| [`lanista range wireguard config`](#lanista-range-wireguard-config) | Print (or save with -o) the config of one inbound WireGuard client |
| [`lanista range wireguard list`](#lanista-range-wireguard-list) | List the inbound WireGuard clients of the range |

## `lanista range wireguard config`

Print (or save with -o) the config of one inbound WireGuard client

```text
lanista range wireguard config [flags]
```

**Examples**

```bash
lanista range wireguard config -c 2 -o client2.conf
```

**Options**

| Option | Meaning |
| --- | --- |
| `-c`, `--client <number>` | client number (1..router.inbound_wireguard.clients) (default 1) |
| `-o`, `--output <text>` | write the config to this file (mode 0600) instead of stdout |

## `lanista range wireguard list`

List the inbound WireGuard clients of the range

```text
lanista range wireguard list [flags]
```

**Examples**

```bash
lanista range wireguard list
```

<!-- nav -->
---

← [lanista quotas](quotas.md) · [All pages](../../../README.md) · [lanista signup](signup.md) →
<!-- /nav -->
