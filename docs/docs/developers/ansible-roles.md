<!-- nav -->
[Docs](../../README.md) › [Developers](README.md) › Ansible Roles for Lanista
<!-- /nav -->

# Ansible Roles for Lanista

## Role structure

Ansible roles should follow the [standard structure](https://docs.ansible.com/ansible/latest/playbook_guide/playbooks_reuse_roles.html#role-directory-structure) and must have a `meta` folder with a `main.yml` file.

> [!TIP]
> Use this [role template](https://github.com/badsectorlabs/ludus_ansible_role_template) to quickly get started.

Example roles can be found in the table on the [roles page](../using-lanista/roles.md)

If you've built a role you'd like to share, open an [issue](https://github.com/haha150/lanista/issues) and we'll add it to the [roles list](../using-lanista/roles.md).

## Testing roles

To quickly test roles, use the `-t user-defined-roles`, `--limit` and `--only-roles` flags to execute only the role you are testing on the machine you are testing it on.

For example, given the following range config that begins:

```yaml
lanista:
  - vm_name: "{{ range_id }}-ad-dc-win2022-server-x64-1"
    hostname: "{{ range_id }}-DC01-2022"
    template: win2022-server-x64-standard-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 6
    cpus: 4
    windows:
      sysprep: true
    domain:
      fqdn: lanista.domain
      role: primary-dc
    roles:
      - testing_role
      - a_stable_role
      - another_stable_role
...
```

If you wish to only run the `testing_role` role on `JD-ad-dc-win2022-server-x64-1` (assuming range_id is JD) you would run:

```shell-session
lanista range deploy -t user-defined-roles --limit JD-ad-dc-win2022-server-x64-1 \
 --only-roles testing_role
```

This command construct enables the rapid testing of ansible roles in a loop such as:

1. Update role code locally in an editor
2. Update role code on the server with `lanista ansible roles add -d ./testing_role --force`
3. Run just the role on the test host with the command described above
4. Examine logs with `lanista range logs -f` or `lanista range errors`
5. Goto: 1

## Lanista specific variables

When developing a role for Lanista, you may want to access information about a host for use in your role.
The following variables are available for your use and reflect the values for the specific host that is executing your role:

```
lanista_dns_server          # Will always be the .254 of this VMs VLAN (i.e. 10.2.10.254 for a VM in VLAN 10)
lanista_domain_fqdn         # The full domain, if the VM has a domain defined, (i.e. lanista.internal.domain)
lanista_domain_netbios_name # The netbios part of the VM's domain, if the VM has a domain defined (i.e. lanista)
lanista_domain_fqdn_tail    # The non-netbios part of the VM's domain, if the VM has a domain defined (i.e. internal.domain)
lanista_dc_vm_name          # The name of the VM that is the primary DC for this VM's domain, if the VM has a domain defined
lanista_dc_ip               # The IP of the VM that is the primary DC for this VM's domain, if the VM has a domain defined
lanista_dc_hostname         # The hostname of the VM that is the primary DC for this VM's domain, if the VM has a domain defined
```

All other [ansible variables](https://docs.ansible.com/projects/ansible/latest/playbook_guide/playbooks_vars_facts.html) (i.e. `ansible_hostname`) and Lanista variables are also available to custom roles, such as `defaults`, `lanista`, or `network` as defined in the user's config.

<!-- nav -->
---

← [Building from source](building-from-source.md) · [All pages](../../README.md) · [Developer Tips and Tricks](developer-tips.md) →
<!-- /nav -->
