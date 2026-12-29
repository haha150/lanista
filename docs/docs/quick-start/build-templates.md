<!-- nav -->
[Docs](../../README.md) › [Start](README.md) › Build Templates
<!-- /nav -->

# Build Templates

Before you can deploy a range, you first must build the template VMs (base VMs without customization) that will be used in your range.

Templates are the basis of every VM deployed by Lanista.
Unlike other solutions, Lanista templates are built from scratch (ISO), and by design don't contain any customization.
This allows users to modify base templates into arbitrary VMs during a deploy without having to maintain a library of stale, customized VMs.
This focus on infrastructure as code allows Lanista users to create fresh, up to date VMs every deployment.

The first step is to start the template build process. First, we can view the available templates.

> [!TIP]
> Adding a space at the beginning of the `export LANISTA_API_KEY=..` command will prevent it from being written to the
> shell's history file in most common shells.


```shell-session
# On the server, as your own user
su -
# On the server, as root
lanista-install-status
Initial admin credentials:
  userID: JD
  Proxmox username: john-doe
  Proxmox password: password
  Lanista Web username: john.doe@example.com
  Lanista Web password: password

  API key for user JD: JD._7Gx2T5kTUSD%uTWZ*lFi=Os6MpFR^OrG+yT94Xt
  [Note: This API key will be recreated if this command is run again and the old key will no longer work]
exit
# On the server, as your own user
 export LANISTA_API_KEY=JD._7Gx2T5kTUSD%uTWZ*lFi=Os6MpFR^OrG+yT94Xt
lanista templates list
+-----------------------------------------+--------------+
| TEMPLATE                                | STATUS       |
+-----------------------------------------+--------------+
| debian-12-x64-server-template           | ❌ NOT BUILT |
| debian-13-x64-server-template           | ❌ NOT BUILT |
| kali-x64-desktop-template               | ❌ NOT BUILT |
| win11-25h2-x64-pro-template             | ❌ NOT BUILT |
| win11-25h2-x64-enterprise-full-template | ❌ NOT BUILT |
| win2022-server-x64-standard-template    | ❌ NOT BUILT |
| win2022-server-x64-datacenter-template  | ❌ NOT BUILT |
| win2025-server-x64-standard-template    | ❌ NOT BUILT |
| win2025-server-x64-datacenter-template  | ❌ NOT BUILT |
+-----------------------------------------+--------------+
```

On a fresh install, no templates are built. Lanista will build them from ISO files (with checksums) with the following command.

```shell-session
lanista templates build
[INFO]  Template building started - this will take a while. Building 1 template(s) at a time.
```

That builds all of them, which takes hours and a lot of disk space. To build only the ones you need, name them. The
example range uses these:

```shell-session
lanista templates build -n debian-13-x64-server-template,kali-x64-desktop-template,win11-25h2-x64-pro-template,win2022-server-x64-standard-template
```

> [!TIP]
> If you have decently powerful hardware, you can build more than 1 template at a time with the `--parallel` option to specify how many
> templates to build concurrently. Be aware that when building in parallel, no template logs will be generated

To check the status of the template build, you can run `templates status`, `templates list` again, or follow the packer logs with 

```shell-session
lanista templates logs -f
2026/09/01 12:58:17 ui: ==> proxmox-iso.debian13: Retrieving ISO
2026/09/01 12:58:17 ui: ==> proxmox-iso.debian13: Trying https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/debian-13.6.0-amd64-netinst.iso
2026/09/01 12:58:27 ui: ==> proxmox-iso.debian13: Creating VM
...
```

> [!NOTE]
> Building templates will take a while (up to a few hours depending on your internet and hardware speed).
>
> If multiple VMs time out without getting created, there may be a [network issue](../troubleshooting/network.md).

Use `control+c` to stop following the logs.

You can also monitor template builds using the Proxmox web UI. It is available at `https://<lanista IP>:8006` and the credentials for the Proxmox web UI can be retrieved with `lanista user creds get`.

Once all the templates have been built, you can deploy a range.

Curious how templates work? Check out the [Templates](../using-lanista/templates.md) page.

<!-- nav -->
---

← [Use the CLI locally](using-cli-locally.md) · [All pages](../../README.md) · [Deploy a range](deploy-range.md) →
<!-- /nav -->
