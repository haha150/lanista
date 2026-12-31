<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Web UI
<!-- /nav -->

# Web UI

The web UI is served at `https://<server IP>:8080/ui`. Sign in with your user ID (or email address) and password, or with your API key.

An admin sets the password when adding the user. `lanista user creds get` shows it, and `lanista user creds set` or the User page changes it. It is also your Proxmox password. After 10 wrong passwords an account can't sign in with a password for 5 minutes; the API key keeps working.

The web UI is optional: everything on it can be done with the `lanista` command.

Your browser warns about the certificate the first time, because the server made it itself. An admin can [use a real one](../administration/certificates.md).

![The Connect page: how to connect your computer, and every machine with its login](../../static/img/webui/connect.png)

At the top left, the **Range** list chooses which range the pages show. On a phone, the menu button opens it and the page list.

The three buttons at the bottom left set the theme: same as your computer, light or dark. Your browser remembers it.

## Pages

| Page | What you can do |
|---|---|
| Connect | [Connect your device and log in to your machines](connect.md), or use them [in the browser](#use-your-machines) |
| Screens | The live screens of all running VMs on one page; click one to use it |
| Range | Deploy, watch the logs and read those of earlier deploys, shut down, restart and delete VMs, open a VM console, testing mode and what it allows, [auto-shutdown](../administration/auto-shutdown.md), [schedule and end date](../administration/schedule-and-end-date.md) |
| Ranges | Create, share and delete ranges, choose your default range |
| Builder | [Put a range together](#build-a-range) by dragging VMs onto networks |
| Config | Edit the range config and preview what a deploy would change |
| Network | See the range's network, manage [range links](../infrastructure-operations/range-links.md), Tailscale status |
| Tailnets | Add your devices to a [tailnet](../infrastructure-operations/tailnets.md); admins create and manage them |
| Blueprints | Use a [blueprint](blueprints.md), save, copy and share your own, export and import them as files, add [sources](sources.md) |
| Roles | Add [Ansible roles](roles.md) and collections from Ansible Galaxy, a Git URL, a folder or a file, share them with everyone (admins), and remove them |
| Templates | Build and delete templates, [add your own](#add-your-own-template), read the logs of earlier builds, add and delete ISO files (admins) |
| Snapshots | Create, roll back and remove [snapshots](snapshots.md) of all or some VMs |
| Anti-sandbox | Make Windows VMs [look like real PCs](antisandbox.md) for malware analysis, and go back |
| Golden, Exercises | [Golden ranges](golden-ranges.md) and [exercises](exercises.md); admins create, assign and delete exercises |
| User | Your quota, WireGuard config, password and API key |
| Groups, Admin | Users, [invite links](#let-people-make-their-own-account-admins), groups and their [limits](#limit-what-people-use-admins), [Guacamole](../infrastructure-operations/guacamole.md) (admins only) |

## Build a template

1. On **Templates**, tick the templates you need.
2. Press **Build selected**. The log below shows the progress; you can leave the page, the build goes on.

![The Templates page](../../static/img/webui/templates.png)

With the command: `lanista templates build -n debian-13-x64-server-template`

## Add your own template

1. On **Templates**, press **Add your own template** and choose its folder. It must have exactly one Packer file (`*.pkr.hcl`).
2. Tick it in the list and press **Build selected**.

If the template needs an ISO file of yours, an admin can add it under **ISO files** on the same page: upload it, or let the server
download it from an address. The list shows the name to use in the Packer file, such as `local:iso/my.iso`.

With the command: `lanista templates add -d my-template`, `lanista templates iso upload my.iso`

## Build a range

On **Builder**, you make a range without writing its config yourself.

1. A new range has a few example VMs. Press **start empty** to remove them.
2. Drag a system from the left onto a network, or click it to add it to the marked network. Only templates that are built are listed.
3. Click a VM to change its name, system, CPU, RAM, address, Active Directory role, programs and [roles](roles.md). Drag it to
   another network to move it.
   A VM with a role also has **Role settings**: the role's variables, one `name: value` per line. The role's own page lists them.
   **More settings** has the user that Windows signs in by itself, extra tools, Sysprep, more DNS names, and what
   [testing mode](../quick-start/testing-mode.md) does with the VM.
4. Every range gets a router, shown at the top. A deploy makes it for you from the template `debian-13-x64-server-template`, so
   build that one too. Click the router to change its CPU and RAM.
5. Below the networks, choose whether they can reach each other and the internet.
   With **Add a rule** you make exceptions, for example one port of one VM. If more than one rule fits, the lowest in the list wins.
6. Press **Save and deploy**. It first says how many VMs it will create.

![The Builder page with a small Active Directory range](../../static/img/webui/builder.png)

The builder and the Config page change the same range config. The builder keeps the settings and comments it doesn't show, such as
the router's VPN settings. CPU, RAM, network and system only change for VMs that don't exist yet, and a VM you remove here
keeps running until you delete it on the Range page.

With the command:

```shell-session
lanista range config rm-vm --all
lanista range config add-vm dc01 -t win2022-server-x64-standard --domain corp.lab --domain-role primary-dc
lanista range config add-vm pc01 -t win11-25h2-x64-pro --domain corp.lab --office 2021
lanista range config add-vm web01 -t debian-13-x64-server --vlan 20
lanista range config edit-vm web01 --cpus 4 --ram 8
lanista range config edit-vm web01 --roles geerlingguy.docker --role-var docker_edition=ce
lanista range config rm-vm web01
lanista range config traffic --between-networks block
lanista range config router --cpus 4 --ram 4
lanista range deploy
```

## Deploy a range from its config

1. On **Config**, change the text or load the example, and press **Save config**.
2. Press **Preview deploy** to see what would be created or changed. This changes nothing.
3. On **Range**, press **Deploy**. The state becomes `SUCCESS` when everything is ready.

![The Config page with a preview of the deploy](../../static/img/webui/config.png)

With the command: `lanista range config set -f range.yml`, `lanista range plan`, `lanista range deploy`

Did you change one thing in a range that is deployed already? Open **Choose what to deploy** on **Range** or **Builder**, and tick only
the steps you need, such as `network` for firewall rules. [Deploy tags](tags.md) has common choices. On **Range**, tick VMs in the list to
deploy only these, or all others.

With the command: `lanista range deploy -t network`, `--limit web01` or `--exclude web01`

## Use your machines

**Connect** has your WireGuard file, a QR code for phones, and the address and login of every machine.

In the browser, without WireGuard:

- **remote desktop here** and **SSH here** on **Connect** log you in to a machine. Choose another account at the top. Text
  you copy goes to a Windows desktop and back, if your browser allows it.
- **console** shows the machine's screen as if you sat in front of it. It also works when the machine has no network.
- **Screens** shows all running machines at once. Click one to open its console.
- **Open Guacamole** is on **Connect** when an admin has deployed it. It shows the machines of all your ranges in one place, with
  file transfer and shared sessions. The two links above then use it too. See
  [Guacamole](../infrastructure-operations/guacamole.md).

![The Range page](../../static/img/webui/range.png)

**all remote desktop files** and **names of the machines for your hosts file** below the list are for your own programs.

With the command: `lanista connect`, `lanista range rdp`, `lanista range etc-hosts`

## Change machines that are deployed already

On **Range**, tick the machines in the list. Every button of the page is then only for them, also **Deploy**.

- **Run roles again** runs their [Ansible roles](roles.md), after you changed a role or its settings. Nothing else is deployed.
- **Windows updates** installs all updates on the Windows machines that are on. This can take an hour or more, and the machines
  restart by themselves. The deploy log shows when it is done.

With the command: `lanista range deploy -t user-defined-roles --limit DEV-web01`, `lanista testing update -n DEV-pc01`

## See the network

**Network** draws the range: its router, its VLANs and the machines in them. You can also [link it with another range](../infrastructure-operations/range-links.md) there.

![The Network page](../../static/img/webui/network.png)

## Take a snapshot and go back

1. On **Snapshots**, type a name and press the **Snapshot** button. Tick machines first to choose only those.
2. To go back, revert to the snapshot in the list below. Everything that changed on the machines since then is lost.

With the command: `lanista snapshots create clean`, `lanista snapshots revert clean`

## Use a blueprint

1. On **Blueprints**, add a source: press **Add the community collection**, or enter the address of a git repository.
2. Open **Blueprints in it** and install the one you want.
3. Press **Use for** your range. This replaces the range's config, but changes no machines yet.
4. Build the templates it needs, then deploy.

With the command: `lanista source add community`, `lanista blueprint apply <ID>`

To take a blueprint to another server, open its **Details**, press **Export as a file**, and use **Import a file** on the other one.
With the command: `lanista blueprint export <ID>`, `lanista blueprint create --import <file>`

## Play an exercise

On **Exercises**, open one, look around in the machines and send your answers. A hint costs points. See [Exercises](exercises.md).

![The Exercises page with objectives, hints and the scoreboard](../../static/img/webui/exercises.png)

## Add a user (admins)

On **Admin**, fill in the form and press **Add user**. The new user's API key is shown once. Send it to them with their
password over a safe channel.

With the command: `lanista user add --name "John Smith" --userid JS --email john.smith@example.com`

## Let people make their own account (admins)

With an invite link you don't have to add each user yourself:

1. On **Admin**, under **Invite links**, press **Make link**. You can choose a group, limits, how long the link is valid and for how many people.
2. Press **Copy link** in the list and send it to your people. They must be able to reach the server.
3. They open it and choose their name, user ID and password.
4. They appear at the top of the Admin page, under **Waiting for approval**. Press **Approve**: Lanista makes the account and a range, which takes about a minute.

Without **An admin must approve**, everybody who has the link gets an account at once. Links get passed on, so keep the approval on for a link that is always valid.

**Delete** makes a link useless. Accounts that were made with it stay.

![The Admin page](../../static/img/webui/admin.png)

## Limit what people use (admins)

**Limits** on the Admin page sets how much RAM and CPU and how many VMs and ranges a user may have. The same table on the Groups
page is for every member of a group. A user's own limit wins over the group's, and the group's over the server's default. An empty
field means no limit of its own.

With the command: `lanista quotas user set`, `lanista quotas group set`

## New versions (admins)

A bar at the top says when there is a new version and how to update. **Hide** hides it until the next one. See
[Updating](../infrastructure-operations/updating.md).

<!-- nav -->
---

← [Using Lanista](README.md) · [All pages](../../README.md) · [Connect to Your Machines](connect.md) →
<!-- /nav -->
