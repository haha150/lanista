<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › Invite Links
<!-- /nav -->

# Invite Links

With an invite link, people make their own accounts. You share one link once, for example in your team's chat, and only approve who
asks. There is no public sign-up: without a link nobody can ask.

## Make a link

On the **Admin** page of the web UI, or:

```shell-session
lanista invite create --name team
```

This link works until you delete it, and you approve everybody. For a class or a workshop, you can set more:

```bash
# 20 people within a week. They are members of class-a, may have 5 VMs each, and get in without asking you
lanista invite create --name class --group class-a --uses 20 --expires 7d --vms 5 --no-approval
```

* `--uses`: how many people can use the link. `--expires`: how long it works, like `7d` or `12h`.
* `--group`: new users become members of this [group](../using-lanista/sharing.md).
* `--ram`, `--cpu`, `--vms`, `--ranges`: [limits](quotas.md) of each new user.
* `--no-approval`: the accounts are made at once.

> [!WARNING]
> Links get forwarded. Use `--no-approval` only together with `--uses` and `--expires`.

`lanista invite list` shows the links, and `lanista invite rm <id>` deletes one. Accounts and requests that were made with it stay.

## Sign up

People open the link in a browser and choose a name, a user ID and a password. Then they wait on that page until their account is
ready, or come back later and sign in.

The [Lanista client](../quick-start/using-cli-locally.md) can do the same, and saves the address of the server and the API key too:

```shell-session
lanista signup 'https://203.0.113.5:8080/ui/#/signup/xxxxxxxx'
```

They must be able to reach the server, from its network or with a VPN that they have already. Lanista's own VPN file is only there
once they have an account.

## Approve

When somebody asks for an account, admins get an [alert](alerts.md) within ten minutes. The Admin page shows who waits, or:

```shell-session
lanista users waiting
lanista users approve JD
lanista users reject XY
```

After you approve, Lanista makes the account, the user's own range and the rest, in a minute or two. If that fails,
`lanista users waiting` shows the reason, and you can approve the same person again.

Anybody with the link can type any name. When you do not know who `JD` is, ask before you approve.

## Good to know

- Until you approve, Lanista only stores the request, with the password encrypted. There is no account, no range and no access.
- Nobody becomes an admin with a link. Use `lanista users promote` for that.
- At most 50 people can wait at the same time. Requests that nobody answers are removed after 30 days.
- Lanista does not ask for an e-mail address. [SSO](sso.md), which finds people by their address, does not find these accounts.
  For people who sign in with SSO, use `lanista users add`.
- The [activity log](alerts.md#activity) has who made links and who approved whom.

<!-- nav -->
---

← [Admin Notes](admin.md) · [All pages](../../README.md) · [Quotas](quotas.md) →
<!-- /nav -->
