<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Schedule and End Date
<!-- /nav -->

# Schedule and End Date

Forgotten ranges fill up a server. Two settings of a range help:

- The **schedule** turns its VMs on and off at fixed times. Nothing is lost.
- The **end date** deletes its VMs at a time that you choose.

Whoever may use a range may set both, on the **Range** page of the web UI or with the commands below. Add `-r <rangeID>` for
another range than your default one. To turn off ranges that nobody uses, see [Auto Shutdown](auto-shutdown.md).

All times are in the **time zone of the server**, which every answer names.

## Schedule

```bash
# On at 08:00 and off at 18:00, on workdays
lanista range schedule set --start 08:00 --stop 18:00 --days mon-fri

# Only off, every evening
lanista range schedule set --stop 20:00

# Show it, with the next times
lanista range schedule

# Turn it off
lanista range schedule off
```

* `--start`, `--stop`: hours and minutes. Leave one out if only the other should happen.
* `--days`: days or parts of the week, like `mon-fri` or `mon,wed,sat`. Without it: every day.

What happens at these times:

- VMs are shut down. One that does not react for three minutes is powered off.
- Lanista acts once at each time. If you turn a VM on in the evening, it stays on until the next stop.
- With a stop that is earlier than the start, such as `--start 18:00 --stop 02:00`, the VMs go off on the next day. `--days fri` then
  means from Friday evening to Saturday morning.
- While the range is being deployed, a playbook runs for it, anti-sandbox changes a VM or a golden range is made of it, Lanista
  waits. After 15 minutes it skips that time. The same goes when Lanista itself was not running.
- Testing mode changes nothing: the VMs are turned on and off as well.
- In spring, a time that the clocks skip is done right after the change. In autumn, a time that comes twice is done once.

## End date

> [!WARNING]
> At the end date Lanista deletes **all VMs of the range with everything on them**, like `lanista range rm --all`. This cannot be undone.


```bash
# In five days
lanista range expire set --in 5d

# At a date
lanista range expire set --at "2027-01-08 18:00"

# Show it
lanista range expire

# Keep the VMs
lanista range expire off
```

`set` shows which VMs would be deleted and when, and asks before it sets the date. `--no-prompt` skips the question.

* `--in`: weeks, days, hours and minutes from now, like `5d`, `12h` or `1w2d`.
* `--at`: `YYYY-MM-DD HH:MM`.

What stays is the range with its config and blueprints, and who has access. Templates and golden ranges stay too. You can deploy the
range again at any time.

- No range has an end date unless somebody sets one. Copies such as golden ranges and blueprints do not get it.
- `lanista range status`, `lanista range list all` and the web UI show the date, with a warning in the last 24 hours.
- **A deploy does not change the end date.** Afterwards the date is removed, so VMs that you deploy later are safe.
  Between the end date and the end of the deleting, a deploy is refused.
- Lanista waits while the range is being deployed or a playbook runs for it. When Lanista was not running at that time, it
  deletes the VMs as soon as it runs again.
- When deleting fails, Lanista tries again every 30 minutes, and admins get an [alert](alerts.md).
- Admins see in the [activity log](alerts.md) who set or removed a date, and what Lanista deleted.

Backups of Lanista contain both settings. When a backup is restored, end dates that have passed since are removed and nothing is
deleted because of them; the restore lists these ranges.

<!-- nav -->
---

← [Auto Shutdown](auto-shutdown.md) · [All pages](../../README.md) · [Security](security.md) →
<!-- /nav -->
