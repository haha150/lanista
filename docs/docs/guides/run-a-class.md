<!-- nav -->
[Docs](../../README.md) › [Guides](README.md) › Run a class or workshop
<!-- /nav -->

# Run a class or workshop

Give every participant the same lab, with accounts they make themselves and a scoreboard. For admins.

**You need:** a server with enough RAM. Count the RAM of one lab and multiply it by the number of participants.

## 1. Build the lab once

Make a range for the original, and work on it until everything is as you want it:

```bash
lanista range create -r MASTER -n "Class lab"
lanista range config set -r MASTER -f class-lab.yml
lanista range deploy -r MASTER
lanista range logs -r MASTER -f
```

## 2. Save it as a golden range

Copies of a [golden range](../using-lanista/golden-ranges.md) start in minutes, because everything is installed already.

```bash
lanista power shutdown -r MASTER -n all
lanista golden create class-lab -r MASTER
lanista golden list                      # wait until it is ready
```

> [!WARNING]
> Every user of the server can use a golden range. Don't save answers or real passwords in it.

## 3. Invite the participants

Make a group and a link. Everybody who opens the [invite link](../administration/invite-links.md) chooses a name, a user ID and a password.

```bash
lanista groups create class-a --description "Class of January"
lanista invite create --name class-a --group class-a --uses 20 --expires 2d --vms 6 --ram 32 --no-approval
```

With `--no-approval`, accounts are made at once. Without it, you approve each person with `lanista users approve <user ID>`.

## 4. Give everybody their copy

Each participant has a range with their own user ID. See them with `lanista range list all`. Then, for each:

```bash
for id in ALI BOB EVE; do
  lanista golden apply class-lab -r "$id"
  lanista range deploy -r "$id"
done
```

Do this a few at a time on a small server. `lanista range list all` shows which are done.

## 5. Add tasks and a scoreboard

Write an [exercise](../using-lanista/exercises.md) and give it to the ranges:

```bash
lanista exercise set intro intro.yml
lanista exercise assign intro ALI BOB EVE
lanista exercise scoreboard intro
```

## 6. Save power and clean up

```bash
# On from 08:00 to 18:00 on weekdays
lanista range schedule set -r ALI --start 08:00 --stop 18:00 --days mon-fri
# Delete the machines after the course. The range and its config stay
lanista range expire set -r ALI --in 14d
```

See [Schedule and end date](../administration/schedule-and-end-date.md). When the class is over:

```bash
lanista users rm -i ALI --delete-range
lanista groups delete class-a
lanista golden rm class-lab              # when no range uses it any more
```

## What participants do

1. Open the invite link and make an account.
2. In the web UI, open **Connect** and use a machine in the browser, or set up [WireGuard](../quick-start/using-cli-locally.md).
3. Open **Exercises** and start.

If somebody breaks a machine, they can delete it and deploy again: it comes back as in the golden range.

<!-- nav -->
---

← [Build an Active Directory lab](build-an-ad-lab.md) · [All pages](../../README.md) · [Fix a failed deploy](fix-a-failed-deploy.md) →
<!-- /nav -->
