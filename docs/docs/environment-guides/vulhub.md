<!-- nav -->
[Docs](../../README.md) › [Ready-made labs](README.md) › Vulhub
<!-- /nav -->

# Vulhub

1. Add the [vulhub role](https://github.com/badsectorlabs/ludus_vulhub) to your Lanista server

```shell-session
lanista ansible roles add badsectorlabs.ludus_vulhub
```

2. Edit your config to add vulhub to a debian based VM and define which environments you wish to run

```yaml title="config.yml"
lanista:
  - vm_name: "{{ range_id }}-vulhub"
    hostname: "{{ range_id }}-vulhub"
    template: debian-12-x64-server-template
    vlan: 20
    ip_last_octet: 1
    ram_gb: 4
    cpus: 2
    linux: true
    testing:
      snapshot: false
      block_internet: false
    roles:
      - badsectorlabs.ludus_vulhub
    role_vars:
      vulhub_envs:
        - confluence/CVE-2023-22527
        - airflow/CVE-2020-11978
```

```shell-session
lanista ansible roles add badsectorlabs.ludus_vulhub
lanista range config get > config.yml
# Edit config to add the role to the VMs you wish to install vulhub on and define your desired vulhub_envs (see above)
lanista range config set -f config.yml
```

3. Deploy the range

> [!NOTE]
> The `user-defined-roles` tag will only run the ansible to add roles to VMs
> you can always run a "full deploy" without any -t argument if you wish, but it will run every step


```shell-session
lanista range deploy -t user-defined-roles
```

<!-- nav -->
---

← [Pivot Lab](pivot-lab.md) · [All pages](../../README.md) · [BarbHack CTF 2024 (Gotham City - Active Directory Lab)](barbhack-ctf-2024.md) →
<!-- /nav -->
