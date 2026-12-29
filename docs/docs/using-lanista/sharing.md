<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Share a range
<!-- /nav -->

# Share a range

Give somebody access to one range, or give a group access to several. What access means is in
[Users, groups and ranges](../concepts/users-groups-and-ranges.md).

> [!WARNING]
> Everybody with access can do everything with the range, also change and delete its machines.

## With one person (admins)

```bash
lanista range assign DU DEMO        # user DU may use range DEMO
lanista range users DEMO            # who has access
lanista range revoke DU DEMO        # take it back
```

This takes a moment, because Lanista changes the firewall of the range's router. The router must be on. If it is broken, `lanista range revoke --force`
takes the access away anyway.

In the web UI: **Ranges**.

## With a group

An admin makes the group. After that, its managers can do the rest.

```bash
lanista groups create red-team --description "Red team"
lanista groups add user DU,AB red-team            # members
lanista groups add user JD red-team --manager     # may add and remove users and ranges
lanista groups add range DEMO,LAB2 red-team
```

Look at groups:

```bash
lanista groups list
lanista groups members red-team
lanista groups ranges red-team
```

Take access back:

```bash
lanista groups remove user AB red-team
lanista groups remove range LAB2 red-team
lanista groups delete red-team                    # the users and ranges stay
```

In the web UI: **Groups**.

## Use a range that was shared with you

```bash
lanista range accessible            # all ranges you can use
lanista connect -r DEMO             # its machines and how to log in
lanista range default set DEMO      # use it without -r from now on
```

If you can't reach the machines with WireGuard, get the file again with `lanista user wireguard > lanista.conf`: the new range has to be in it.

## Other ways to share

| You want to | Use |
| --- | --- |
| Give others the same lab, but their own machines | A [blueprint](blueprints.md) (the config) or a [golden range](golden-ranges.md) (finished machines) |
| Let machines of two ranges talk to each other | A [range link](../infrastructure-operations/range-links.md) |
| Show a machine to a colleague | A shared session in [Guacamole](../infrastructure-operations/guacamole.md) |
| Teach a class | [Run a class](../guides/run-a-class.md) |

<!-- nav -->
---

← [Snapshots](snapshots.md) · [All pages](../../README.md) · [Templates](templates.md) →
<!-- /nav -->
