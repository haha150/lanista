---
sidebar_position: 6
title: "🌿 Git Server"
---

# 🌿 Git Server

Lanista can run one Git server for everybody: repositories, pull requests, issues, wikis and packages. It is
[Forgejo](https://forgejo.org/), free software from a non-profit. It is optional, and off until an admin deploys it.

## Deploy it (admins)

You need 2 GB of free RAM, 2 cores, internet access on the server for the first deploy, and the template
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

Running the deploy again updates or repairs the server. The repositories stay.

## Use it

**In the browser:** press **Open Git** on the **Connect** page, or run `lanista git open`. There is no second password.

**With git on your computer:** run this once, then clone and push as usual:

```bash
lanista git login
git clone https://lanista.example.com:8082/red-team/tools.git
```

`lanista git login` adds Lanista to your git settings, only for this address. `lanista git login --undo` removes it. Without the command,
use your Lanista API key as the password, with any name.

**In a script:** don't put your API key there. Make a token on the Git server, under **Settings** and **Applications**, with only the rights
it needs, and use it as the password.

**From a range:** the machines of a range can use it too, at the same address, with a token like a script. The rest of the Lanista server
stays closed to them. The rules of the range decide, as for the internet: with `external_default: REJECT` or in testing mode, there is no way
to it until you allow it (`lanista testing allow -i <address of the server>`). Somebody who takes over a machine can read the token on it, so give it only
the right to read. Ranges deployed before v1.6.1 need `lanista range deploy -t network` once.

SSH addresses do not work, only `https://`.

## Who sees what

- Every user has an account. New repositories are private.
- Every [group](../using-lanista/sharing.md) has an organization. Its members can read and change all repositories in it, and its managers
  can also change their settings.
- Admins see everything.
- Nobody sees anything without signing in.

Lanista updates this every minute; `lanista git sync` does it at once. Manage people and groups in Lanista, not on the Git server.

When you delete a user, they are out of the web pages at once, and their tokens are deleted within a minute. Their repositories stay, and
an admin can move them. The repositories of a deleted group stay too.

## Blueprints, templates and roles from it

A repository on the Git server can be a [source](../using-lanista/sources.md), also a private one. Lanista reads it with the rights of
the person who added the source:

```bash
lanista source add https://lanista.example.com:8082/red-team/blueprints.git
```

## Backups

:::warning
[Lanista's backup](./backups.md) does not contain the repositories. They are in the VM `ADMIN-git`. Add that VM to a backup job in
Proxmox, under **Datacenter** and **Backup**.
:::

## Remove it

```bash
lanista git remove
```

This deletes the VM with **all repositories, issues and packages of everybody**.
