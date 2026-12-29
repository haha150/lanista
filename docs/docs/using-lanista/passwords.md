<!-- nav -->
[Docs](../../README.md) › [Using Lanista](README.md) › Default Passwords
<!-- /nav -->

# Default Passwords

Lanista templates use default credentials for provisioning with Ansible.

To replace template passwords with SSH keys and optionally use custom provisioning accounts, see [SSH key authentication and provisioning accounts](ssh-key-authentication.md).

## Default Machine Credentials
  - Kali
    - `kali:kali` (OS)
    - `kali:password` (KasmVNC - https port 8444)
  - Windows
    - `localuser:password` (local Administrator)
    - `LANISTA\domainuser:password`
    - `LANISTA\domainadmin:password` (Domain Admin)
  - Debian based boxes
    - `debian:debian`
  - Others
    - `localuser:password`

## Changing the default Windows domain accounts and passwords

It's possible to change the default Windows domain accounts and passwords by editing the `defaults.ad_domain_admin`, `defaults.ad_domain_admin_password`, `defaults.ad_domain_user`, and `defaults.ad_domain_user_password` keys in the Lanista config file.

> [!NOTE]
> You must set all keys in the `defaults` object if you define any of them.


```yaml
defaults:
  ...
  ad_domain_admin: DA-John.Doe
  ad_domain_admin_password: CorrectHorseBatteryStaple
  ad_domain_user: John.Doe
  ad_domain_user_password: letmein
  ...
```

These values are used by the `setup-win-domain.yml` playbook to create the domain admin and domain user accounts.

<!-- nav -->
---

← [File Share](file-share.md) · [All pages](../../README.md) · [SSH key authentication (`use_cert_auth`)](ssh-key-authentication.md) →
<!-- /nav -->
