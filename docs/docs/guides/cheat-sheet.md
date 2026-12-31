<!-- nav -->
[Docs](../../README.md) › [Guides](README.md) › Cheat sheet
<!-- /nav -->

# Cheat sheet

The commands you need most. Add `-r <range ID>` for another range, `--help` for all flags, and `--json` for scripts. Everything else is in
the [CLI reference](../using-lanista/cli.md).

## Every day

| I want to | Command |
| --- | --- |
| See my machines | `lanista range status` |
| Know how to log in | `lanista connect` |
| Open a machine | `lanista connect web01` |
| Turn all machines on | `lanista power on -n all` |
| Shut them down | `lanista power shutdown -n all` |
| See the screen of a machine that hangs | `lanista vm console web01` |

## Build a range

| I want to | Command |
| --- | --- |
| Edit the config | `lanista range config edit` |
| Use a file | `lanista range config set -f range.yml` |
| Save the config in a file | `lanista range config get > range.yml` |
| Add a VM without YAML | `lanista range config add-vm web01 -t debian-13-x64-server` |
| Allow a port | `lanista range config rule add web --from 20 --to web01 --ports 80,443` |
| See what a deploy would do | `lanista range plan` |
| Deploy | `lanista range deploy` |
| Deploy all but one VM | `lanista range deploy --exclude web01` |
| Follow the log | `lanista range logs -f` |
| Only run the roles, on one VM | `lanista range deploy -t user-defined-roles --limit web01` |
| See what went wrong | `lanista range errors` |
| Stop a deploy | `lanista range abort` |

## Templates, roles and ready-made ranges

| I want to | Command |
| --- | --- |
| See the templates | `lanista templates list` |
| Build one | `lanista templates build -n win11-25h2-x64-pro-template` |
| Stop the builds | `lanista templates abort` |
| See the roles | `lanista ansible role list` |
| Add a role | `lanista ansible role add geerlingguy.docker` |
| Get the community blueprints | `lanista source add community` |
| Use a blueprint | `lanista blueprint apply <ID>` |

## Go back

| I want to | Command |
| --- | --- |
| Take a snapshot | `lanista snapshots create clean` |
| Go back to it | `lanista snapshots revert clean` |
| Cut off the internet and snapshot | `lanista testing start` |
| Allow one site meanwhile | `lanista testing allow -d example.com` |
| Take that back | `lanista testing deny -d example.com` |
| End testing and go back | `lanista testing stop` |

## Delete

| I want to | Command |
| --- | --- |
| Delete one VM | `lanista vm destroy web01` |
| Delete all VMs, keep the config | `lanista range rm`, with `--all` also the VMs [to keep](../using-lanista/manage-vms.md#keep-a-vm) |
| Delete the range too | `lanista range rm-range --force` |

## For admins

| I want to | Command |
| --- | --- |
| Add a user | `lanista users add -i JD -n "John Doe" -e john.doe@example.com` |
| Let people sign up | `lanista invite create --name team` |
| See who waits | `lanista users waiting` |
| Share a range | `lanista range assign JD DEMO` |
| See all ranges | `lanista range list all` |
| See problems of the server | `lanista alerts` |
| Update the server | `sudo lanista-server --upgrade` |

<!-- nav -->
---

← [Guides](README.md) · [All pages](../../README.md) · [Build an Active Directory lab](build-an-ad-lab.md) →
<!-- /nav -->
