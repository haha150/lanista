<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Golden ranges
<!-- /nav -->

# Golden ranges

A golden range is a saved copy of a deployed range. Ranges that use it start as fast linked clones of machines
that are already installed and configured, instead of running every role again.

```bash
lanista power shutdown -n all            # disks are copied in a clean state
lanista golden create corp-lab           # runs in the background: lanista golden list
lanista -r TEAM2 golden apply corp-lab   # replaces TEAM2's config
lanista -r TEAM2 range plan
lanista -r TEAM2 range deploy
```

Delete one that no range uses any more with `lanista golden rm corp-lab`.

- The router is not saved: every range builds its own.
- Each VM is stored as a full copy, so a golden range takes as much disk as the range itself.
- Golden ranges are visible to every user of the server, like templates. **Do not save ranges that contain
  secrets.** The creator or an admin can delete them, once no range uses their templates any more.
- VMs keep their host name and get the new range's IP addresses. This also works for a range with a
  Windows **domain**: the machines find the domain controller at its new address and still trust it. After the deploy, DNS in the
  domain can take a few minutes to catch up.
- VMs need the QEMU guest agent, which every template of Lanista has. The deploy uses it to move a copy to the new addresses.
- Ranges with `defaults.use_cert_auth` cannot be saved, because their VMs only accept the source range's key.

<!-- nav -->
---

← [Sources](sources.md) · [All pages](../../README.md) · [Exercises](exercises.md) →
<!-- /nav -->
