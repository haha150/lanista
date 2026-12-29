<!-- nav -->
[Docs](../../README.md) › [Guides](README.md) › Build an Active Directory lab
<!-- /nav -->

# Build an Active Directory lab

A domain with a server, a workstation and an attacker machine, step by step. It takes a few minutes of work and one to three hours of waiting.

**You need:** 22 GB of free RAM and about 150 GB of disk.

## 1. Build the templates

```bash
lanista templates list
lanista templates build -n win2022-server-x64-standard-template,win11-25h2-x64-pro-template,kali-x64-desktop-template
lanista templates logs -f
```

Skip the ones that `lanista templates list` shows as built.

## 2. Write the config

Save this as `ad-lab.yml`:

```yaml title="ad-lab.yml"
lanista:
  - vm_name: "{{ range_id }}-dc01"
    hostname: "{{ range_id }}-DC01"
    template: win2022-server-x64-standard-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 6
    cpus: 4
    windows:
      sysprep: true
    domain:
      fqdn: corp.lab
      role: primary-dc
  - vm_name: "{{ range_id }}-pc01"
    hostname: "{{ range_id }}-PC01"
    template: win11-25h2-x64-pro-template
    vlan: 10
    ip_last_octet: 21
    ram_gb: 8
    cpus: 4
    windows:
      sysprep: true
    domain:
      fqdn: corp.lab
      role: member
  - vm_name: "{{ range_id }}-kali"
    hostname: "{{ range_id }}-kali"
    template: kali-x64-desktop-template
    vlan: 99
    ip_last_octet: 1
    ram_gb: 8
    cpus: 4
    linux: true
    testing:
      snapshot: false
      block_internet: false
```

- `domain` makes the first server the domain controller of `corp.lab`, and lets the workstation join.
- `sysprep: true` gives each Windows machine its own identity (SID). Machines from the same template have the same one otherwise.
- Kali is in its own VLAN, so you can control what it reaches.

Every key is explained in [Range configuration](../configuration.md). You can make the same in the
[Builder](../using-lanista/web-ui.md#build-a-range) of the web UI.

## 3. Deploy

```bash
lanista range config set -f ad-lab.yml
lanista range plan
lanista range deploy
lanista range logs -f
```

`Ctrl+C` stops following the log, not the deploy. When `lanista range status` says `SUCCESS`, the lab is ready. If it says `ERROR`, see
[Fix a failed deploy](fix-a-failed-deploy.md).

## 4. Log in

```bash
lanista connect            # addresses and logins of all machines
lanista connect pc01       # remote desktop
lanista connect kali       # SSH
```

The domain has the accounts `domainuser` and `domainadmin`, both with the password `password`. You can [change them](../using-lanista/passwords.md)
in the config.

## 5. Save a clean state

```bash
lanista snapshots create clean
lanista snapshots revert clean      # back to it, later
```

## 6. Make it more interesting

**Limit what Kali reaches.** Block traffic between the networks, then allow single ports:

```bash
lanista range config traffic --between-networks block
lanista range config rule add kali-smb --from kali --to dc01 --ports 445
lanista range deploy -t network
```

**Add certificate services** with a role. The steps are in the [ADCS lab](../environment-guides/adcs.md).

**Test something dangerous.** [Testing mode](../quick-start/testing-mode.md) cuts off the internet and brings the clean machines back afterwards:

```bash
lanista testing start
lanista testing stop
```

**Use a finished lab.** [GOAD](../environment-guides/goad.md) has several domains with many weaknesses to find.

<!-- nav -->
---

← [Cheat sheet](cheat-sheet.md) · [All pages](../../README.md) · [Run a class or workshop](run-a-class.md) →
<!-- /nav -->
