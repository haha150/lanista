<!-- nav -->
[Docs](../../README.md) › [Network and services](README.md) › Git Server
<!-- /nav -->

# Git Server

Lanista can run one Git server for everybody: repositories, merge requests, issues, wikis and packages. It is
[GitLab Community Edition](https://about.gitlab.com/install/), which is open source (MIT licence). It is optional, and off until an admin
deploys it. How to use GitLab itself is in [its documentation](https://docs.gitlab.com/).

> [!NOTE]
> Lanista before v1.7.0 used other software for the Git server. Run `lanista git remove` before the update; the repositories do not move
> over by themselves.

## Deploy it (admins)

You need 8 GB of free RAM, 4 cores, internet access on the server for the first deploy, and the template
`debian-13-x64-server-template`, [built](../quick-start/build-templates.md). Then press **Deploy** under **Git server** on the **Admin**
page of the web UI, or run:

```bash
lanista git deploy
lanista git status     # does it run, and where (everybody)
lanista git logs       # the log of the last deploy (admins)
```

People reach it at the name of your Lanista server, on port 8082. Open that port in a firewall in front of the server. `git_port` in
`/opt/lanista/config.yml` changes it; restart Lanista after that. When people use another address, for example of a proxy in front of
it, say so:

```bash
lanista git deploy --address https://git.example.com
```

The first deploy takes about 5 to 10 minutes. Running it again repairs the server, or brings it to the GitLab version of your Lanista
when that is newer: it does not answer for some minutes, and the repositories stay.

## Updates and security fixes (admins)

GitLab closes security holes about twice a month. You don't have to wait for a new Lanista to install them:

```bash
lanista git status     # shows a new version when there is one
lanista git update     # installs it
```

The **Admin** page has a button for it, and an [alert](../administration/alerts.md) tells you about every new patch once.
GitLab does not answer for some minutes. Make a [backup](#backups) first: GitLab cannot go back to an older version.

- `lanista git update` installs the newest patch of the same minor version, for example 19.6.5 in place of 19.6.4.
- A new minor version, such as 19.7, comes with a new Lanista: update Lanista, then run `lanista git deploy` or `lanista git update`.
  Lanista's settings are tested with one minor version, and GitLab has
  [versions that an update must not skip](https://docs.gitlab.com/update/upgrade_paths/). When you skipped too many Lanista versions,
  the deploy changes nothing and says which GitLab must come first.
- `lanista git deploy` never installs an older GitLab than the one you have, also after an update of Lanista.
- **When an update fails**, the data stays in the VM. See why with `lanista git logs`, and run `lanista git deploy` to repair it. When the
  new version had started already, that deploy continues with it.

Lanista asks Docker Hub once a day for the newest version, only while there is a Git server, and sends nothing about itself. It uses
`http_proxy`. `check_for_updates: false` in `/opt/lanista/config.yml` turns that off; `lanista git update` still works.

## Use it

**In the browser:** press **Open Git** on the **Connect** page, or run `lanista git open`. There is no second password.

**With git on your computer:** run this once, then clone and push as usual:

```bash
lanista git login
git clone https://lanista.example.com:8082/red-team/tools.git
```

`lanista git login` adds Lanista to your git settings, only for this address. `lanista git login --undo` removes it. Without the command,
use your Lanista API key as the password, with any name.

Lanista swaps the key for a GitLab token that it manages. That is the token `lanista` in your GitLab settings. If you revoke it, Lanista
makes a new one within a minute.

**In a script:** don't put your API key there. Make one of these tokens in GitLab, and use it as the password:

- A **deploy token** opens only one project, and with `read_repository` it can only read it. In the project, go to **Settings** >
  **Repository** > **Deploy tokens** and select **Add token**. Use it with the username that GitLab shows for it. You need to be a
  manager of the group, or own the project.
- A **personal access token** opens everything that you can open. Select your picture, **Edit profile**, then **Access** >
  **Personal access tokens** > **Generate token** > **Legacy token**. Any username works with it. It has an expiration date. Give it
  only the right it needs: `read_repository` to clone and pull, or `write_repository` to also push.

**From a range:** the machines of a range can use it too, at the same address. Use a deploy token with `read_repository`: somebody who
takes over a machine can read the token on it, and this one opens only one project, and only to read. The rest of the Lanista server
stays closed to them. The rules of the range decide, as for the internet: with `external_default: REJECT` or in testing mode, there is
no way to it until you allow it (`lanista testing allow -i <address of the server>`). Ranges deployed before v1.6.1 need
`lanista range deploy -t network` once.

SSH addresses and GitLab passwords do not work, only `https://` with a key or a token.

**CI/CD:** pipelines run when somebody registers a [GitLab Runner](https://docs.gitlab.com/runner/). Lanista does not install one. The
container registry is off.

## Who sees what

- Every user has an account.
- Every [group](../using-lanista/sharing.md) is a private group in GitLab. Its members are Developers there: they can read and change its
  projects, and create new ones. Its managers are Maintainers: they can also change the settings of the projects.
- Lanista admins are GitLab admins and see everything. Only they can create top-level groups. To push to the main branch of a group's
  project, they have to be in that group too.
- New projects are private. An **internal** project is open to everybody with an account. **Public** is off: nobody sees anything
  without signing in.

Lanista updates this every minute; `lanista git sync` does it at once. Manage people and groups in Lanista, not in GitLab.

When you delete a user, they are out of the web pages at once. Within a minute they are blocked in GitLab, and all their personal tokens
stop. Deploy tokens belong to a project and not to a person, so they keep working: remove them in the project. The repositories of the user
stay, and an admin can move them. The repositories of a deleted group stay too.

## Blueprints, templates and roles from it

A repository on the Git server can be a [source](../using-lanista/sources.md), also a private one. Lanista reads it with the rights of
the person who added the source:

```bash
lanista source add https://lanista.example.com:8082/red-team/blueprints.git
```

## Backups

> [!WARNING]
> [Lanista's backup](backups.md) does not contain the repositories. They are in the VM `ADMIN-git`. Add that VM to a backup job in
> Proxmox, under **Datacenter** and **Backup**.

## Remove it

```bash
lanista git remove
```

This deletes the VM with **all repositories, issues and packages of everybody**.

<!-- nav -->
---

← [Guacamole](guacamole.md) · [All pages](../../README.md) · [Cluster Support](cluster.md) →
<!-- /nav -->
