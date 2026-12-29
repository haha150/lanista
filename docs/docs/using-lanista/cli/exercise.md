<!-- nav -->
[Docs](../../../README.md) › [CLI reference](../cli.md) › lanista exercise
<!-- /nav -->

# lanista exercise

> Generated from the client: do not edit, run `make cli-docs`.

[All commands](../cli.md) · See also: [Exercises](../exercises.md)

An exercise is a list of objectives with answers and points. Admins create it from a YAML file and choose the ranges that play it; everybody with access to a range plays as one team.

| Command | What it does |
| --- | --- |
| [`lanista exercise assign`](#lanista-exercise-assign) | Set the ranges that play an exercise (admin; replaces the list) |
| [`lanista exercise export`](#lanista-exercise-export) | Print the challenges as CSV for CTFd's importer (admin; contains the answers) |
| [`lanista exercise hint`](#lanista-exercise-hint) | Reveal a hint; its cost is deducted from the objective |
| [`lanista exercise list`](#lanista-exercise-list) | List the exercises you can see |
| [`lanista exercise rm`](#lanista-exercise-rm) | Delete an exercise and its scores (admin) |
| [`lanista exercise scoreboard`](#lanista-exercise-scoreboard) | Show the ranking |
| [`lanista exercise set`](#lanista-exercise-set) | Create or replace an exercise (admin) |
| [`lanista exercise show`](#lanista-exercise-show) | Show the objectives and your range's progress |
| [`lanista exercise submit`](#lanista-exercise-submit) | Submit an answer |

Also: `exercises`

## `lanista exercise assign`

Set the ranges that play an exercise (admin; replaces the list)

```text
lanista exercise assign <name> [rangeID...] [flags]
```

**Examples**

```bash
lanista exercise assign corp-breach TEAM1 TEAM2
```

## `lanista exercise export`

Print the challenges as CSV for CTFd's importer (admin; contains the answers)

```text
lanista exercise export <name> [flags]
```

**Examples**

```bash
lanista exercise export corp-breach > challenges.csv
```

## `lanista exercise hint`

Reveal a hint; its cost is deducted from the objective

```text
lanista exercise hint <name> <objective> <number> [flags]
```

**Examples**

```bash
# The first hint of the objective "foothold"
lanista exercise hint corp-breach foothold 1
```

## `lanista exercise list`

List the exercises you can see

```text
lanista exercise list [flags]
```

**Examples**

```bash
lanista exercise list
```

## `lanista exercise rm`

Delete an exercise and its scores (admin)

```text
lanista exercise rm <name> [flags]
```

**Examples**

```bash
lanista exercise rm corp-breach
```

## `lanista exercise scoreboard`

Show the ranking

```text
lanista exercise scoreboard <name> [flags]
```

**Examples**

```bash
lanista exercise scoreboard corp-breach
```

## `lanista exercise set`

Create or replace an exercise (admin)

```text
lanista exercise set <name> <file.yml> [flags]
```

**Examples**

```bash
lanista exercise set corp-breach corp-breach.yml
```

## `lanista exercise show`

Show the objectives and your range's progress

```text
lanista exercise show <name> [flags]
```

**Examples**

```bash
lanista exercise show corp-breach
```

## `lanista exercise submit`

Submit an answer

```text
lanista exercise submit <name> <objective> <answer> [flags]
```

**Examples**

```bash
lanista exercise submit corp-breach foothold 'FLAG{example}'
```

<!-- nav -->
---

← [lanista diagnostics](diagnostics.md) · [All pages](../../../README.md) · [lanista git](git.md) →
<!-- /nav -->
