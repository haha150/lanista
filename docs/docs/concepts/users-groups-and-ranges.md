<!-- nav -->
[Docs](../../README.md) › [How it works](README.md) › Users, groups and ranges
<!-- /nav -->

# Users, groups and ranges

Who may do what in Lanista. For the steps to share a range, see [Share a range](../using-lanista/sharing.md).

## Users

There are two kinds: **users** and **admins**.

| | User | Admin |
| --- | --- | --- |
| Make, deploy and delete own ranges | yes, within their [quota](../administration/quotas.md) | yes |
| Use a range that is shared with them | yes | all ranges |
| See and use other people's ranges | no | yes |
| Add users, make groups, share any range | no | yes |
| Change the server, build shared services | no | yes |

An admin can run a command for somebody else with `--user`: `lanista --user JD range status`.

A new user gets a [default range](../administration/admin.md#default-ranges-for-new-users) with the same ID as the user, a password for the web UI
and Proxmox, and an API key.

## Ranges

A range has an ID, a number, a config and people with access. It doesn't have an owner with more rights: **everybody with access can
do everything with it**, also deploy it, change its config and delete its machines. Share a range only with people you trust with it.

Commands work on your default range. Choose another one with `-r`:

```bash
lanista range accessible            # every range you can use
lanista range status -r DEMO        # one command for another range
lanista range default get           # which one is used without -r
lanista range default set DEMO      # from now on, use DEMO
```

## Groups

A group gives several people access to several ranges at once. Somebody new gets access to all of them by joining the group.

| | Member | Manager | Admin |
| --- | --- | --- | --- |
| Use the group's ranges | yes | yes | yes |
| Add and remove users | no | yes | yes |
| Add ranges | no | those they can use themselves | yes |
| Remove ranges | no | yes | yes |
| Make and delete groups | no | no | yes |

Groups can also have [quotas](../administration/quotas.md) for their members, and [blueprints](../using-lanista/blueprints.md) can be shared with them.

## How access works

Access is more than a line in the database. When you share a range, Lanista also

- lets the person's VPN address through on the range's router. The router must be on for that;
- gives the person rights to the range's VMs in Proxmox;
- lets them into the range on [tailnets](../infrastructure-operations/tailnets.md) and in [Guacamole](../infrastructure-operations/guacamole.md), if you use these.

A range that isn't deployed yet has no router. The access is set up when it is deployed.

<!-- nav -->
---

← [How Lanista works](how-lanista-works.md) · [All pages](../../README.md) · [Glossary](glossary.md) →
<!-- /nav -->
