<!-- nav -->
[Docs](../../README.md) › [Guides](README.md) › Fix a failed deploy
<!-- /nav -->

# Fix a failed deploy

`lanista range status` says `ERROR`. Go through these steps in order: most problems are solved by the second one.

## 1. Read the first error

```bash
lanista range errors
```

Look at the **first** error. The ones after it are often only a consequence. In the web UI, the errors are on the **Range** page.

To see what happened around it:

```bash
lanista range logs -t 200                     # the last 200 lines
lanista range logs --history                  # earlier deploys
lanista range taskoutput "Install all updates and reboot as many times as needed"   # one step, by its name
```

## 2. Deploy again

```bash
lanista range deploy
```

A deploy can be repeated without harm. Finished steps are quick, and a machine that was slow or restarting the first time is
often ready now. If the same error comes back, go on.

To save time, repeat only a part: the machine that failed, or [one step](../using-lanista/tags.md).

```bash
lanista range deploy --limit pc01
lanista range deploy -t user-defined-roles --limit pc01
```

Or finish the others first and look at the broken machine later: `lanista range deploy --exclude pc01`.

## 3. Find the error in this list

| The error says | Reason | What to do |
| --- | --- | --- |
| `UNREACHABLE` | The VM is off, still starting or has no network | `lanista range status`, then `lanista power on -n <vm>`. Look at its screen with `lanista vm console <vm>` |
| `template not found or not built on this server` | The template isn't built | `lanista templates list`, then `lanista templates build -n <template>` |
| `The role ... does not exist on the Lanista server` | The role isn't on the server | `lanista ansible role list`, then [add it](../using-lanista/roles.md#add-a-role) |
| `Ansible Galaxy ... does not answer` | The website for roles is down | [Add the role from Git](../using-lanista/roles.md#add-a-role) |
| `Multiple VMs with name` | Two VMs have the same name | See [Ansible issues](../troubleshooting/ansible.md#multiple-vms-with-name-found) |
| Something about your quota | The range is larger than you may use | Ask an admin. `lanista quotas view` shows your limits |
| `testing` is enabled | A deploy would change protected machines | `lanista testing stop`. **This resets the machines** to the state before testing |
| No space left | The server's disk is full | An admin looks at `lanista alerts` |
| Downloads fail in the VMs | The range has no internet or DNS | See [Network problems](../troubleshooting/network.md) |

## 4. Make the broken machine again

If one machine is damaged, delete it and let the deploy make a new one. Everything on it is lost.

```bash
lanista vm destroy pc01
lanista range deploy
```

If a domain controller is replaced, its domain is new too, so replace the machines that joined it as well.

## A deploy that doesn't end

Some steps take long: Windows updates, Visual Studio or a big role can need an hour. `lanista range logs -f` shows whether something still happens.
To stop it:

```bash
lanista range abort
```

The machines stay as they are at that moment. Deploy again to finish.

## Still stuck?

- [Troubleshooting](../troubleshooting/README.md) has pages for templates, network, WireGuard, Kali and more.
- Run the deploy with more details: `lanista range deploy --verbose-ansible`
- Report it on [GitHub](https://github.com/haha150/lanista/issues) with the output of `lanista version` and `lanista range errors`. Remove passwords and addresses first.

<!-- nav -->
---

← [Run a class or workshop](run-a-class.md) · [All pages](../../README.md) · [Using Lanista](../using-lanista/README.md) →
<!-- /nav -->
