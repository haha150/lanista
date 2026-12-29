<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › SSH key authentication (`use_cert_auth`)
<!-- /nav -->

# SSH key authentication (`use_cert_auth`)

> [!WARNING]
> **Not tested on macOS**
>
> Tested on real Linux and Windows Server 2022 VMs. The macOS part has not been run on a real machine yet.
> It replaces or removes the template account, so try it on a range you can rebuild first.

Lanista can replace the templates' well-known provisioning passwords (`debian`/`debian`,
`localuser`/`password`, ...) with a per-range SSH key. Use it for ranges where guessable passwords are a
problem: malware analysis, honeypots, CTFs. It works on Linux, the range router, macOS and Windows
(Windows 10 1809 / Server 2019 or newer), including domain controllers. In Lanista this is part of the
open-source code; no license is needed.

## Turning it on

Add this to the range config and run a full deploy:

```yaml
defaults:
  use_cert_auth: true
```

```bash
lanista range config set -f range-config.yml
lanista range deploy
```

On the first deploy the server creates an Ed25519 key pair for the range in
`/opt/lanista/ranges/<rangeID>/machine-credentials/ssh/`. Existing keys are never regenerated or rotated.

### Choosing the provisioning accounts

By default the template's own account (for example `debian` or `localuser`) stays the provisioning
account. You can pick other accounts instead; the template account is then retired:

```yaml
defaults:
  use_cert_auth: true
  cert_auth_linux_user: root           # Linux VMs and the router
  cert_auth_macos_user: admin          # macOS VMs
  cert_auth_windows_user: Administrator # unqualified SAM name: local account, domain account on DCs
  cert_auth_create_accounts: false     # true: create missing accounts and enable disabled ones
```

- With `cert_auth_create_accounts: false` (the default) the chosen account must already exist and be
  enabled. Otherwise the deploy stops on that VM **before changing anything**, with a message naming the
  account.
- With `cert_auth_create_accounts: true` a missing account is created and a disabled one (Linux: expired
  or `nologin` shell; macOS: disabled user; Windows: disabled account) is enabled.
- The Windows account must differ from `defaults.ad_domain_admin` and `defaults.ad_domain_user`; domain
  roles still use those accounts and their passwords.

## What happens on each VM

Linux, router and macOS (`tasks/bootstrap/bootstrap-ssh-key.yml`):

1. If the range key already gives root access (a re-deploy), everything runs over the key. Otherwise
   Lanista logs in with the template user and password.
2. The provisioning account is checked, and created or enabled when allowed.
3. The range public key goes into the account's `~/.ssh/authorized_keys`. Non-root accounts get
   passwordless sudo in `/etc/sudoers.d/99-ssh-provisioning`.
4. A **fresh** SSH connection from the server must log in with the key (and `sudo -n` must work).
5. Only then: a replaced template account is deleted with its home (UID 0 accounts never are), a kept
   template account gets a random 64-character password, and a managed block at the top of
   `sshd_config` (`# BEGIN SSH KEY AUTH`) sets `PasswordAuthentication no`.
6. The key login is checked again, and the old template password must be rejected over SSH.

Windows (`bootstrap-windows-ssh-key.yml`, then `finalize-windows-ssh-key.yml`):

1. Over HTTPS WinRM with the template password, Lanista runs Sysprep first if the VM has
   `windows.sysprep: true`, installs or enables OpenSSH Server (7.9 or newer; a disabled Windows Update
   service is enabled temporarily for the install), and makes Windows PowerShell the default SSH shell.
2. The provisioning account is checked (local account; domain account on a domain controller), created
   or enabled when allowed, and added to `BUILTIN\Administrators`.
3. The range key goes into `%ProgramData%\ssh\administrators_authorized_keys`, owned by Administrators
   and readable only by Administrators and SYSTEM, as OpenSSH for Windows requires.
4. A fresh key login must give an administrator session. Then SSH password logins are disabled.
5. After **all** Windows VMs are bootstrapped, the template credentials are retired: a kept template
   account gets a random password; a replaced one is deleted with its profile (the built-in RID-500
   Administrator is only disabled). On domain controllers the template account is a domain account, so
   it is disabled and its password randomized, but not deleted. Accounts that run services are refused.
6. Later Ansible runs use PowerShell over SSH on port 22. When a DC is promoted, Lanista first makes
   sure the provisioning account exists in the domain and checks the key login again afterwards.

Random passwords are saved on the server **before** they are applied:

```text
/opt/lanista/ranges/<rangeID>/machine-credentials/passwords/<key-hash>/<scope>/<username>.password
```

`<scope>` is the VM name, or for domain accounts the primary DC's VM name (`domain-<SID>` if the range
has no managed primary DC). These files are owner-only and are not part of the download below.

## Downloading the key

Anyone with access to the range (its owner, users it was shared with, admins) can download it:

```bash
lanista range machine-credentials -r MYRANGE -o machine-credentials.zip
```

The archive holds `README.txt`, `ssh/lanista_ed25519` and `ssh/lanista_ed25519.pub`. It returns 404 when
the range has never been deployed with `use_cert_auth`. Treat it as administrative access to the range:

```bash
unzip machine-credentials.zip && chmod 600 ssh/lanista_ed25519
ssh -i ssh/lanista_ed25519 -o IdentitiesOnly=yes root@10.2.10.10
```

## Caveats

> [!CAUTION]
> - Template passwords stop working for SSH, WinRM, the console and RDP. Windows template autologon is
>   disabled and template RDP files are no longer generated. Setting `use_cert_auth: false` later does
>   **not** bring deleted accounts or old passwords back.
> - Back up `/opt/lanista/ranges/<rangeID>/machine-credentials` and the
>   `.machine-credentials-initialized` marker next to it. If the key is lost the server refuses to make a
>   new one for already provisioned VMs.
> - Only revert to snapshots taken **after** provisioning. An older snapshot brings back the template
>   password while the server believes it is retired.
> - Set `windows.sysprep: true` before the first cert-auth deploy. Sysprep is skipped (with a warning)
>   on VMs that already use the key; recreate the VM to sysprep it.
> - On macOS, password changes are refused while FileVault is on. macOS templates need Remote Login and
>   Python 3.
> - SSH key sessions on Windows have no reusable network credentials. Roles that reach other machines
>   (file shares, remote AD) need explicit credentials, for example `ansible_become_password`.

## Tests

- `make test-ansible ROLE=cert-auth` runs the Linux bootstrap against seven sshd "VMs" in a container:
  replace the template account, keep it, use root, create a missing account, enable a disabled one, and
  refuse missing/disabled accounts when `cert_auth_create_accounts` is off. A second run must change
  nothing.
- `make test-e2e FEATURE=certauth` deploys `test/fixtures/ranges/certauth-linux.yml` on a lab server;
  `LANISTA_CERTAUTH_WINDOWS=1` adds the Windows fixture (needs `win2022-server-x64-standard-template`).

<!-- nav -->
---

← [Default Passwords](passwords.md) · [All pages](../../README.md) · [Use Lanista with an AI assistant](mcp.md) →
<!-- /nav -->
