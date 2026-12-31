<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Roles
<!-- /nav -->

# Roles

## How to use Roles

> [!TIP]
> Looking to create your own roles? Check out the [role developer](../developers/ansible-roles.md) page!

Roles are Ansible roles that are applied to VMs in Lanista after they are deployed and configured. It's easy to add a role to a Lanista VM, simply add the role to Lanista and then define the `roles` key in the config.

Roles are unique to each user on a Lanista host, which allows users to have different versions of roles, custom roles, etc without overwriting or breaking each other's roles.

> [!TIP]
> **Ansible Galaxy**
>
> Any ansible role (35,000+) can be used with Lanista, as long as it is compatible with the OS of the VM and the roles pre-requisites are met. You can search for roles on [Ansible Galaxy](https://galaxy.ansible.com/ui/standalone/roles/).

In the web UI, use the **Roles** page. A role you upload there is a `.tar.gz` whose file name is the role's name.

## Roles on every server

A new server installs these roles for everyone. It does this in the background when it starts, so they can take a minute to appear:

| Role | What it does |
|---|---|
| [`geerlingguy.docker`](https://github.com/geerlingguy/ansible-role-docker) | Installs Docker on Linux |
| [`haha150.ludus_tailscale`](https://github.com/haha150/ludus_tailscale) | Connects one VM to your Tailscale account. Set `tailscale_authkey` in `role_vars`, and check with `tailscale status` on the VM: the deploy also succeeds when the login fails. To reach a whole range, use a [tailnet](../infrastructure-operations/tailnets.md) instead |

To add your own, list them in `/opt/lanista/config.yml` and run `systemctl restart lanista`:

```yaml
default_roles:
  - geerlingguy.ntp,4.0.0                                          # from Ansible Galaxy
  - git+https://github.com/example/my_role.git,v1.0,example.my_role   # from Git: address, version, name
```

A server without internet access starts without them and tries again at the next start. `journalctl -u lanista | grep "default roles"`
shows what failed. A role you remove stays away.

## Add a role

To add a role to Lanista, use the client as the user that will deploy the role (optionally specify the user/range that will use the role with `--user`)

```bash
# Add directly from Ansible Galaxy
lanista ansible role add badsectorlabs.ludus_adcs

# Add from a local directory
lanista ansible role add -d ./my_role

# Add a role for another user/range (as an admin)
lanista ansible role add badsectorlabs.ludus_adcs --user USER2

# Add a role globally for all users (admin only)
lanista ansible role add badsectorlabs.ludus_adcs --global
```

```bash
# Add from Git: address, version and name. This also works when Ansible Galaxy is down
lanista ansible role add "git+https://github.com/geerlingguy/ansible-role-ntp.git,4.0.0,geerlingguy.ntp"

# Replace a role with another version
lanista ansible role add geerlingguy.ntp --version 4.0.0 --force
```

The web UI takes the same text for Git roles in the field on the **Roles** page. Tick **replace it if it is there already** to replace
a role. Machines get the new version when you run their roles again: `lanista range deploy -t user-defined-roles`.

```bash
# The roles you can use
lanista ansible role list

# Admins: make one of your roles available to everybody, or take it back. --copy keeps the original
lanista ansible role scope global geerlingguy.docker
lanista ansible role scope local geerlingguy.docker
```

Roles added from a directory will be listed as the directory name, regardless of what is in `meta/main.yml`. This is how `ansible-galaxy` works when installing roles.

After roles have been added to Lanista, you can modify the range config to use them:

```yaml title="range-config.yml"
lanista:
  - vm_name: "{{ range_id }}-docker-host"
    hostname: "{{ range_id }}-docker"
    template: debian-12-x64-server-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 8
    cpus: 4
    linux: true
    roles:                  # This key is an array of user-defined roles that will be installed on this VM. Roles must exist on the Lanista server and can be installed with `lanista ansible role add`
      - geerlingguy.docker  # Arbitrary role name, as it appears in `lanista ansible roles list`
    role_vars:              # This key contains `key: value` pairs of variables that are passed to ALL user-defined roles.
      docker_edition: ce    # Arbitrary variables for user-defined roles. Do *not* use hyphens to prefix these variables, the role_vars key *must* be a dictionary!
      docker_users:         # You can use lists or dicts here
        - localuser
```

You can define any variables that will be passed to the role with `role_vars` as seen above. Note that all variable in `role_vars` will be passed to all roles.

## Ansible versions

Lanista runs roles with Ansible 2.22 when the server has Debian 13, and with Ansible 2.18 when it has Debian 12. Both are installed on Debian 13.

Most older roles work with both. If one fails with 2.22, choose the older version for that range and deploy again:

```yaml title="range-config.yml"
defaults:
  ansible_version: "2.18"
```

These are signs of a role that is too old for 2.22:

- A task fails because a text is used where a list or a dictionary has to be, for example `Invalid data passed to 'loop'`.
- A task fails because a condition is put together from templates, for example `that: "{{ a }} {{ operator }} {{ b }}"`.
- The VM has a Python older than 3.9.

Templates are built with the newer version.

## Ansible Collections

Ansible collections bundle modules, roles, and plugins under a namespaced name (`namespace.name`). Like roles, collections install per-user by default, and any collection on [Ansible Galaxy](https://galaxy.ansible.com/ui/standalone/collections/) works with Lanista. Admins can install a collection instance-wide for all users with `--global`.

Manage them with `lanista ansible collection` (alias `collections`):

```bash
# Add from Ansible Galaxy (pin a version with --version)
lanista ansible collection add community.windows

# Add globally for all users (admin only)
lanista ansible collection add community.windows --global

# Add from a .tar.gz collection artifact URL
lanista ansible collection add https://example.com/my_namespace-my_collection-1.0.0.tar.gz

# List your installed collections
lanista ansible collection list

# Remove a collection by its FQCN (namespace.name). ansible-galaxy has no
# "collection remove", so Lanista deletes the collection's directory. Admins can
# add --global to remove an instance-wide copy.
lanista ansible collection rm community.windows
```

HTTP(S) URLs whose path ends in `.tar.gz` are downloaded as collection artifacts; query strings are preserved. Other URLs retain Git-source handling. Use an explicit `git+` prefix for a Git repository whose path ends in `.tar.gz`. `--version` pins Galaxy collections or selects Git refs; an archive's version comes from its metadata.

Roles bundled in a collection can be used in a range config — reference them in the `roles:` key by their fully-qualified name (e.g. `badsectorlabs.ludus_windows_utils.ludus_ad_password_policy`).

Both range deployments and template builds can use user-local and globally installed roles and collections. When the same role or collection is installed in both scopes, the initiating user's copy takes precedence.

## Community Roles

Most Ansible roles work with Lanista. The roles below were made by the community for ranges like these. Many of their names carry another prefix: use each name exactly as it is written here.

| Role | Description | Author | Notes |
| ---- | ----------- | ------ | ----- |
| [badsectorlabs.ludus_vulhub](https://github.com/badsectorlabs/ludus_vulhub) | Runs [Vulhub](https://vulhub.org/) environments on a Linux system. | Bad Sector Labs | See [the env guide](../environment-guides/vulhub.md) |
| [badsectorlabs.ludus_adcs](https://github.com/badsectorlabs/ludus_adcs) | Installs ADCS on Windows Server and optionally configures Certified Preowned templates. | Bad Sector Labs | See [the env guide](../environment-guides/adcs.md) |
| [badsectorlabs.ludus_bloodhound_ce](https://github.com/badsectorlabs/ludus_bloodhound_ce) | Installs Bloodhound CE on a Debian based system. | Bad Sector Labs ||
| [badsectorlabs.ludus_mssql](https://github.com/badsectorlabs/ludus_mssql) | Installs MSSQL on Windows systems. | Bad Sector Labs ||
| [badsectorlabs.ludus_elastic_container](https://github.com/badsectorlabs/ludus_elastic_container) | Installs "The Elastic Container Project" on a Linux system. | Bad Sector Labs | See [the env guide](../environment-guides/elastic.md) |
| [badsectorlabs.ludus_elastic_agent](https://github.com/badsectorlabs/ludus_elastic_agent) | Installs an Elastic Agent on a Windows, Debian, or Ubuntu system | Bad Sector Labs | See [the env guide](../environment-guides/elastic.md) |
| [badsectorlabs.ludus_xz_backdoor](https://github.com/badsectorlabs/ludus_xz_backdoor) | Installs the xz backdoor (CVE-2024-3094) on a Debian host and optionally installs the xzbot tool. | Bad Sector Labs | See [the env guide](../environment-guides/malware-lab.md) |
| [badsectorlabs.ludus_commandovm](https://github.com/badsectorlabs/ludus_commandovm) | Sets up Commando VM on Windows >= 10 hosts | Bad Sector Labs | |
| [badsectorlabs.ludus_flarevm](https://github.com/badsectorlabs/ludus_flarevm) | Installs Flare VM on Windows >= 10 hosts | Bad Sector Labs | |
| [badsectorlabs.ludus_remnux](https://github.com/badsectorlabs/ludus_remnux) | Installs REMnux on Ubuntu 20.04 systems | Bad Sector Labs | Available as a [template](https://github.com/badsectorlabs/ludus-source-bsl/tree/main/templates/remnux) |
| [badsectorlabs.ludus_emux](https://github.com/badsectorlabs/ludus_emux) | Installs EMUX and runs an emulated device on Debian based hosts | Bad Sector Labs | |
| [aleemladha.wazuh_server_install](https://github.com/aleemladha/wazuh_server_install) | Install Wazuh SIEM Unified XDR and SIEM protection with SOC Fortress Rules | [@LadhaAleem](https://twitter.com/LadhaAleem) ||
| [aleemladha.ludus_wazuh_agent](https://github.com/aleemladha/ludus_wazuh_agent) | Deploys Wazuh Agents to Windows systems | [@LadhaAleem](https://twitter.com/LadhaAleem) ||
| [aleemladha.ludus_exchange](https://github.com/aleemladha/ludus_exchange) | Installs Microsoft Exchange Server on a Windows Server host | [@LadhaAleem](https://twitter.com/LadhaAleem) ||
| [ludus_child_domain](https://github.com/ChoiSG/ludus_ansible_roles) | Create a child domain and domain controller because ansible's microsoft.ad doesn't support it | [@_choisec](https://twitter.com/_choisec) | Must install from directory |
| [ludus_child_domain_join](https://github.com/ChoiSG/ludus_ansible_roles) | Join a machine to the child domain created from ludus_child_domain, since Lanista's backend does not support domain/controllers created with 3rd party ansible roles | [@_choisec](https://twitter.com/_choisec) | Must install from directory |
| [ludus-local-users](https://github.com/Cyblex-Consulting/ludus-local-users) | Manages local users and groups for Windows or Linux | [@tigrebleu](https://infosec.exchange/@tigrebleu) | Must install from directory |
| [ludus-gitlab-ce](https://github.com/Cyblex-Consulting/ludus-gitlab-ce) | Handles the installation of a Gitlab instance | [@tigrebleu](https://infosec.exchange/@tigrebleu) | Must install from directory |
| [ludus-ad-content](https://github.com/Cyblex-Consulting/ludus-ad-content) | Creates content in an Active Directory (OUs, Groups, Users) | [@tigrebleu](https://infosec.exchange/@tigrebleu) | Must install from directory |
| [ludus_tailscale](https://github.com/NocteDefensor/ludus_tailscale) | Provision or remove a device to/from a Tailnet | [@__Mastadon](https://x.com/__Mastadon) | |
| [ludus_velociraptor_client](https://github.com/fmurer/ludus_velociraptor_client) | Install a Velociraptor Agent on a System in Lanista | [@f_Murer](https://x.com/f_Murer) | Must install from directory |
| [ludus_velociraptor_server](https://github.com/fmurer/ludus_velociraptor_server) | Install a Velociraptor Server in Lanista | [@f_Murer](https://x.com/f_Murer) | Must install from directory |
| [bagelByt3s.ludus_adfs](https://github.com/bagelByt3s/ludus_adfs) | Installs an ADFS deployment with optional configurations. | [Beyviel David](https://github.com/bagelByt3s) | Must install from directory |
| [ludus_caldera_server](https://github.com/frack113/ludus_caldera_server) | Installs [Caldera Server](https://caldera.mitre.org/) main branch on linux | [@frack113](https://x.com/frack113) | |
| [ludus_caldera_agent](https://github.com/frack113/ludus_caldera_agent) | Installs [Caldera Agent](https://caldera.mitre.org/) on Windows | [@frack113](https://x.com/frack113) | |
| [ludus_aurora_agent](https://github.com/frack113/ludus_aurora_agent) | Installs [Aurora Agent](https://www.nextron-systems.com/aurora/) on Windows | [@frack113](https://x.com/frack113) | You must have a package and a valid license (edit the role before using) |
| [ludus_graylog_server](https://github.com/frack113/my-ludus-roles) | Installs Graylog server on Ubuntu 22.04 | [@frack113](https://x.com/frack113) | Must install from directory |
| [ludus_filigran_opencti](https://github.com/frack113/ludus_filigran_opencti) | Installs [OpenCTI](https://filigran.io/solutions/open-cti/) | [@frack113](https://x.com/frack113) |  |
| [ludus_ghosts_server](https://github.com/frack113/ludus_ghosts_server) | Installs [Ghosts](https://github.com/cmu-sei/GHOSTS) on a Linux server | [@frack113](https://x.com/frack113) | |
| [jasonmull.ludus_ghosts_client](https://github.com/jasonmull/ludus_ghosts_client) | Installs [Ghosts](https://github.com/cmu-sei/GHOSTS) client on a Windows endpoint | [@jasonmull](https://github.com/jasonmull) | |
| [jasonmull.empire_c2_docker](https://github.com/jasonmull/empire_docker_ansible) | Deploy [Empire C2](https://github.com/BC-SECURITY/Empire) via Docker | [@jasonmull](https://github.com/jasonmull) | |
| [0xRedpoll.ludus_cobaltstrike_teamserver](https://github.com/0xRedpoll/ludus_cobaltstrike_teamserver) | Install and provision a Cobalt Strike teamserver in Lanista | [@0xRedpoll](https://github.com/0xRedpoll) ||
| [0xRedpoll.ludus_mythic_teamserver](https://github.com/0xRedpoll/ludus_mythic_teamserver) | Installs and spins up a Mythic Teamserver on a Debian or Ubuntu server | [@0xRedpoll](https://github.com/0xRedpoll) ||
| [ludus-ad-vulns](https://github.com/Primusinterp/ludus-ad-vulns) | Adds vulnerabilities in an Active Directory. | [@Primusinterp](https://github.com/Primusinterp) | Must install from directory |
| [ludus_juiceshop](https://github.com/xurger/ludus_juiceshop) | Installs [OWASP Juice Shop](https://github.com/juice-shop/juice-shop) | [xurger](https://github.com/xurger) | Must install from directory |
| [netpenguins.ludus_sliver](https://github.com/NetPenguins/ludus_sliver) | Installs [SliverC2](https://github.com/BishopFox/sliver) | [NetPenguins](https://github.com/NetPenguins) ||
| [netpenguins.ludus_redirector](https://github.com/NetPenguins/ludus_redirector) | Sets up an Apache2 redirector for adversarial simulation ranges | [NetPenguins](https://github.com/NetPenguins) ||
| [netpenguins.ludus_k3s](https://github.com/NetPenguins/ludus_k3s) | Deploys a [k3s](https://docs.k3s.io/) cluster in Lanista ranges | [NetPenguins](https://github.com/NetPenguins) ||
| [ludus_enable_asr](https://github.com/curi0usJack/Ludus-MDE-MDI-Roles/tree/main/ludus_enable_asr) | Enables many Attack Surface Reduction rules on a Windows host | [Jason Lang @curi0usJack](https://x.com/curi0usJack) | Must install from directory |
| [ludus_enable_mdi_gpo](https://github.com/curi0usJack/Ludus-MDE-MDI-Roles/tree/main/ludus_enable_mdi_gpo) | Uses Set-MDIConfiguration to create GPOs and add the recommended auditing settings for a Microsoft Defender for Identity rollout on a Windows host | [Jason Lang @curi0usJack](https://x.com/curi0usJack) | Must install from directory |
| [ludus_badblood](https://github.com/curi0usJack/ludus_badblood) | Outfits your AD domain with BadBlood info | [Jason Lang @curi0usJack](https://x.com/curi0usJack) | Must install from directory |
| [ludus_splunk_universalforwarder](https://github.com/curi0usJack/ludus_splunk_universalforwarder) | Installs Splunk Universal Forwarder on Windows endpoints for Lanista ranges. | [Jason Lang @curi0usJack](https://x.com/curi0usJack) | Must install from directory |
| [ludus_splunk](https://github.com/curi0usJack/ludus_splunk) | Installs Splunk Enterprise on Linux for Lanista ranges. | [Jason Lang @curi0usJack](https://x.com/curi0usJack) | Must install from directory |
| [ludus_adtimeline_syncthing](https://github.com/mojeda101/ludus_adtimeline_syncthing) | Installs [ADTimeline](https://splunkbase.splunk.com/app/4897) Splunk app in a Splunk Docker Container and to sync the automatic ingestion folder additionally Syncthing is added. | [mojeda101](https://github.com/mojeda101) |
| [ludus_litterbox](https://github.com/professor-moody/ludus_litterbox_role) | Installs [Litterbox](https://github.com/BlackSnufkin/LitterBox) controlled sandbox environment designed for security professionals to develop and test payloads. | [professor-moody](https://github.com/professor-moody) |
| [professor_moody.scorch.ludus](https://github.com/professor-moody/ludus_scorch) | Sets up a full SCORCH (System Center Orchestrator) deployment with various common misconfigurations. | [professor-moody](https://galaxy.ansible.com/ui/repo/published/professor_moody/ludus_scorch/) collection |
| [5tuk0v.ludus_wsus](https://github.com/5tuk0v/ludus_wsus) | Installs Windows Server Update Services (WSUS) on Windows Server and optionally configures products, classifications, and synchronization schedules. | [@stuk0v_](https://x.com/stuk0v_) |
| [5tuk0v.ludus_vectr](https://github.com/5tuk0v/ludus_vectr) | Installs [VECTR](https://github.com/SecurityRiskAdvisors/VECTR), a threat tracking and campaign management tool, on Ubuntu 22.04 LTS using Docker Compose. | [@stuk0v_](https://x.com/stuk0v_) |
| [5tuk0v.ludus_ghostwriter](https://github.com/5tuk0v/ludus_ghostwriter) | Installs [Ghostwriter](https://github.com/GhostManager/Ghostwriter) on a Linux-based host using ghostwriter-cli and Docker Compose. | [@stuk0v_](https://x.com/stuk0v_) |
| [5tuk0v.ludus_zeek](https://github.com/5tuk0v/ludus_zeek/) | Installs [Zeek](https://github.com/zeek/zeek) on Debian and Ubuntu hosts. | [@stuk0v_](https://x.com/stuk0v_) |
| [inf0junki3.ludus.netbox](https://galaxy.ansible.com/ui/repo/published/inf0junki3/ludus/content/role/netbox/) | Sets up the Netbox network & infrastructure management solution. | [inf0junki3](https://github.com/Inf0Junki3) | Part of the [inf0junki3.ludus](https://galaxy.ansible.com/ui/repo/published/inf0junki3/ludus/docs/) collection | 
| [inf0junki3.ludus.vectr](https://galaxy.ansible.com/ui/repo/published/inf0junki3/ludus/content/role/vectr/) | Sets up the VECTR red/purple team platform | [inf0junki3](https://github.com/Inf0Junki3) | Part of the [inf0junki3.ludus](https://galaxy.ansible.com/ui/repo/published/inf0junki3/ludus/docs/) collection | 
| [brmkit.ludus_nemesis](https://github.com/brmkit/ludus_nemesis) | Installs [Nemesis](https://github.com/SpecterOps/Nemesis) by SpecterOps | [@_brmkit](https://x.com/_brmkit) | |
| [brmkit.ludus_guacamole](https://github.com/brmkit/ludus_guacamole) | Installs [Guacamole](https://guacamole.apache.org/) on Linux in a Lanista range, and optionally configures connections. This is one per range; for one that serves all ranges, see [Guacamole](../infrastructure-operations/guacamole.md). [@_brmkit](https://x.com/_brmkit) | |
| [e1a.ludus_windows_smb_share](https://github.com/E1A/ludus_windows_smb_share) | Creates a Windows SMB share and configures both share permissions and NTFS ACLs for read and write groups | [E1A](https://x.com/7hreathunter) | |
| [mojeda101.ludus_win_privesc](https://github.com/mojeda101/ludus_win_privesc) | Configures a Windows host with intentional privilege escalation misconfigurations for hands-on security training, based on the [Windows-Local-Privilege-Escalation-Cookbook](https://github.com/nickvourd/Windows-Local-Privilege-Escalation-Cookbook) by [@nickvourd](https://github.com/nickvourd). |
| [whispergate.ludus_nginx_redirector](https://github.com/Whispergate/ludus_nginx_redirector) | Deploy and configure a malleable Nginx-based HTTP/HTTPS redirector | [Whispergate](https://github.com/Whispergate) ||
| [bu5h-d.ludus_kubernetes_goat](https://github.com/bu5h-d/ludus_kubernetes_goat) | Installs [Kubernetes Goat](https://github.com/madhuakula/kubernetes-goat) on a Debian based Lanista VM using k3s and Helm | [bu5h](https://github.com/bu5h-d) ||

<!-- nav -->
---

← [Templates](templates.md) · [All pages](../../README.md) · [Deploy Tags](tags.md) →
<!-- /nav -->
