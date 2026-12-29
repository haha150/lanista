<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Anti-sandbox
<!-- /nav -->

# Anti-sandbox

Malware often checks whether it runs in a VM, and does nothing when it does. Anti-sandbox makes a Windows VM look like a
real PC, so that such software shows what it really does. Use it for VMs in which you run malware or test detection
tools. It is for Windows 10, 11 and Windows Server VMs; domain controllers and other systems are refused.

## How to use it

Do it last, when the VM has everything that you need. Deploys leave the VM alone afterwards.

**1. Make a range with a VM that a person could own.** The size and the names are the first thing malware looks at:

```yaml
lanista:
  - vm_name: "{{ range_id }}-win11"
    hostname: "LAPTOP-7F3K2Q"    # not "win11" or "malware"
    template: win11-25h2-x64-pro-template
    vlan: 10
    ip_last_octet: 21
    ram_gb: 8                    # at least 8
    cpus: 4                      # at least 4
    windows:
      sysprep: false
```

**2. Deploy it, and make it a PC that somebody uses.** Install the programs that the victim would have, such as Office or a PDF
reader. The user `localuser` is in every VM, and malware may know that name. If it matters, make a user with a normal name and
log in once as this user: the documents and the browser history go to the user who logged in last.

**3. Turn anti-sandbox on.** It takes a few minutes, and the VM restarts several times:

```bash
lanista antisandbox enable -n JD-win11 --owner "Anna Berg" --drop-files --browser-data
lanista antisandbox status --follow
```

Afterwards Windows starts once more: remote desktop works after a minute or two.

**4. Start testing mode and run the sample.** [Testing mode](../quick-start/testing-mode.md) takes a snapshot and cuts the
range off from the internet:

```bash
lanista testing start
# copy the sample over with remote desktop, run it, look at what it does
lanista testing stop       # back to the clean PC, which still looks like a PC
```

In the web UI, everything is on the page **Anti-sandbox**. An [AI assistant](mcp.md) can do it too.

To change the VM later, turn anti-sandbox off, deploy, and turn it on again:

```bash
lanista antisandbox disable -n JD-win11
```

This goes back to the snapshot `lanista_before_antisandbox`. **Everything that happened in the VM since then is lost.**

## Options

| Option | What it does |
| --- | --- |
| `--profile` | The PC that the VM looks like. `lanista antisandbox profiles` lists them: a Dell, an HP and a Lenovo. |
| `--owner`, `--org` | Who Windows is registered to. Without `--owner`, it is a made-up name. |
| `--drop-files` | Makes about 50 documents, tables, PDF files and pictures of different ages, and a list of recent files. |
| `--browser-data` | Fills the history and the favorites of Edge and Chrome. No passwords and no cookies: they would be fakes that a look at them gives away. |

## What it changes

| Where | Before | After |
| --- | --- | --- |
| Processor | Tells that there is a hypervisor | The name of the real processor, without the hypervisor |
| PC, mainboard, BIOS, memory | QEMU | A Dell, HP or Lenovo with its own serial numbers |
| Disk | Red Hat VirtIO | A Samsung SSD on a SATA connector |
| Network | Red Hat VirtIO, an address of Proxmox | Intel 82574L, an address of the maker of the PC |
| ACPI tables | BOCHS | The maker of the PC |
| Windows | Drivers, services and programs of a VM, folders of Lanista, its wallpaper | Removed, with their traces in the registry |
| Guest agent | Installed | Removed |
| Installation | Today, by "User" | Some months ago, by the owner |

The IP address, the host name, the users, the domain and all programs that you installed stay as they are.

## What is still visible

`lanista antisandbox status` lists what software in the VM can still notice. Some of it can be helped:

- **Too little RAM, too few CPUs, a small disk, a user called `localuser` or `test`:** change the range config or the
  VM, and turn anti-sandbox on again.

The rest is a part of QEMU. Only a server with its own build of QEMU could hide it, which would then be your
job to keep up to date:

- the chipset (Intel 440FX of 1996), and the IDs of the display adapter and of some other devices
- the text of the firmware in the registry value `SystemBiosVersion`
- no fans and no sensors for temperature and voltage
- timing: some instructions take longer in a VM. Malware that measures this finds out.

So most malware that checks for a VM by names, drivers and files is fooled, but not all of it. When a sample still does
nothing, look for the check that it makes in a debugger.

## Good to know

- **Without the guest agent**, Lanista takes the address of the VM from the range config. Remote desktop, Guacamole,
  testing mode, snapshots and power work as before. The console in the browser works too, but its mouse can be less exact.
- **Deploys skip these VMs**, also with `--force`, because setting them up again would bring the traces back. The log
  of the deploy names them.
- **Golden ranges** cannot be made from a range with such VMs: the copies would all have the same serial numbers.
- **VMs with BitLocker** are refused, because Windows would ask for the recovery key.
- **The clock:** Proxmox does not know any more that it is a Windows VM. The clock is set to the local time of the server;
  Windows corrects it when it has internet access.
- **Activation:** Windows sees another computer. A licence that is tied to the hardware must be activated again.
- **Every VM has other serial numbers.** They stay the same until you turn it off.

## When it fails

The VM goes back to the snapshot by itself, and `lanista antisandbox status` says why. Then you can try again.

| Message | What to do |
| --- | --- |
| `Windows did not start with the new hardware` | Look at the console of the VM while it starts. Try again after installing the updates of Windows. |
| `the guest agent does not answer` | The VM is still starting or installs updates: wait, then try again. |
| `the service lanista-admin does not answer` | On the server: `systemctl status lanista-admin` |
| `it has QEMU arguments of its own` | An admin has set `args` for this VM. Remove them in Proxmox first. |
| `Proxmox cannot go back to the snapshot` | Some storages, such as ZFS, only go back to the newest snapshot: delete the newer ones of this VM first. |
| `its snapshot … is gone` | Somebody has deleted it. Destroy the VM (`lanista vm destroy`) and deploy it again. |

If Windows ends with a blue screen in normal use, it may have asked the processor for something that KVM does not know. An
admin can let KVM ignore this on the server: `echo 1 > /sys/module/kvm/parameters/ignore_msrs`, and
`options kvm ignore_msrs=1` in `/etc/modprobe.d/kvm.conf` to keep it after a restart. It applies to all VMs of the server.

<!-- nav -->
---

← [Exercises](exercises.md) · [All pages](../../README.md) · [File Share](file-share.md) →
<!-- /nav -->
