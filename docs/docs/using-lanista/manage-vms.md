<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Manage VMs
<!-- /nav -->

# Manage VMs

Every command works on your default range, or on another one with `-r <range ID>`. VMs can be given by name or Proxmox ID, and
`web01` is enough for `ALI-web01`. The same actions are on the Range and Ranges pages of the web UI.

```bash
lanista range status                      # the VMs of the range, and which are on

lanista power on -n all
lanista power shutdown -n web01,dc01      # clean, waits until they are off
lanista power restart -n web01

lanista power restart -n web01 --force    # for a VM that hangs: like the reset button
lanista power off -n web01                # like pulling the plug

lanista vm console web01                  # link to the VM's screen, when its network or login is broken
```

> [!WARNING]
> `power off` and `restart --force` don't let the VM finish its work. That can damage data, most of all on a domain controller. Use
> `shutdown` and `restart` when the VM still responds.

A VM that doesn't shut down within 3 minutes keeps running, and the command says so.

## Delete

```bash
lanista vm destroy web01                  # one VM. The next deploy creates it again unless you remove it from the config
lanista range rm                          # all VMs. The range and its config stay
lanista range rm-range -r old-lab --force # the range, its config and its VMs
```

Each asks first; `--no-prompt` skips that in scripts.

### Keep a VM

Some VMs take work by hand, such as one that collects logs, while you make the others again for every exercise. Set `keep` for such a VM in the
[range config](../configuration.md), with `lanista range config edit-vm logs --keep`, or in the web UI's Builder under **More settings**:

```yaml
lanista:
  - vm_name: "{{ range_id }}-logs"
    keep: true
```

```bash
lanista range rm                          # leaves that VM and the router, without which it has no network
lanista range rm --all                    # deletes them too
```

- The next deploy makes the missing VMs again. It also runs on the VM that stayed, with its roles, and can change back what you set by hand.
  `lanista range deploy --exclude logs` [leaves it alone](tags.md#only-some-vms).
- Don't keep a VM of a Windows domain without its domain controller: the new domain does not know it.
- In testing mode, stop testing first. That sets the VM back to its snapshot, unless `testing.snapshot` is off for it.
- The [end date](../administration/schedule-and-end-date.md) of a range, `lanista vm destroy` and deleting the range or its user do not leave the VM.

## In Proxmox

Lanista leaves the rest to Proxmox, at `https://<server IP>:8006` with the login that `lanista user creds get` shows: backups, moving VMs between
servers, and changing disks.

### Change CPUs, memory or VLAN

A deploy never changes the CPUs, memory, VLAN or template of a VM that exists. There are two ways:

- **Make the VM again:** change the [range config](../configuration.md), delete the VM with `lanista vm destroy web01`, and deploy. Everything on it is lost.
- **Keep the VM:** change CPUs or memory in Proxmox, and write the same numbers in the config. Then a later rebuild gets them too.

## More than one range

```bash
lanista range accessible                                  # all ranges you can use
lanista range create -r LAB2 -n "Second lab"              # make another one
lanista range update LAB2 --description "For the web test" # change its labels
lanista range default get                                 # the range that commands use without -r
lanista range default set LAB2
```

To give others access, see [Share a range](sharing.md).

<!-- nav -->
---

← [Connect to Your Machines](connect.md) · [All pages](../../README.md) · [Snapshots](snapshots.md) →
<!-- /nav -->
