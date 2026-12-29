<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Exercises
<!-- /nav -->

# Exercises

An exercise adds objectives, hints and a scoreboard to ranges. A range is a team: everybody with access to it
shares its progress. Players use the **Exercises** page of the web UI or the CLI.

```yaml title="corp-breach.yml"
title: Corp breach
description: Get from the web server to domain admin.
objectives:
  - id: foothold
    title: Read /root/flag.txt on the web server
    category: Web
    points: 100
    answers: ["FLAG{example}"]          # any of them is correct; upper/lower case does not matter
    hints:
      - {text: "Which ports are open?", cost: 10}
  - id: domain-admin
    title: What is the password of svc_sql?
    points: 300
    answers: ["Summer2026!"]
    case_sensitive: true
```

```bash
# admin
lanista exercise set corp-breach corp-breach.yml
lanista exercise list
lanista exercise assign corp-breach TEAM1 TEAM2
lanista exercise export corp-breach > challenges.csv   # for CTFd's CSV import (contains the answers)

lanista exercise rm corp-breach                        # deletes it with all scores

# player
lanista exercise show corp-breach
lanista exercise hint corp-breach foothold 1
lanista exercise submit corp-breach foothold 'FLAG{example}'
lanista exercise scoreboard corp-breach
```

- Only admins can create exercises, and players never see answers or unrevealed hints.
- A hint's cost is deducted once the objective is solved. On equal points, whoever got there first leads.
- After 10 wrong answers to an objective within a minute, a team has to wait.
- Saving an exercise again keeps the scores; removed objectives no longer count.

<!-- nav -->
---

← [Golden ranges](golden-ranges.md) · [All pages](../../README.md) · [Anti-sandbox](antisandbox.md) →
<!-- /nav -->
