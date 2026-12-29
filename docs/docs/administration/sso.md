<!-- nav -->
[Docs](../../README.md) › [Administration](README.md) › SSO
<!-- /nav -->

# SSO

The Lanista server can check sign-ins of Google, Microsoft, GitHub, GitLab, and any service with OpenID Connect.

> [!NOTE]
> The Lanista web UI has no button for this yet. A page or program of your own can use the API:
> `GET /api/collections/users/auth-methods` lists the services, and `POST /api/collections/users/auth-with-oauth2` signs in.

## Configure a service

Add the services to the config file, and restart Lanista:

```yaml title="/opt/lanista/config.yml"
sso_providers:
  - name: github
    client_id: the ID from GitHub
    client_secret: the secret from GitHub
  - name: oidc
    display_name: Our login
    client_id: lanista
    client_secret: the secret from your service
    auth_url: https://login.example.com/authorize
    token_url: https://login.example.com/token
    user_info_url: https://login.example.com/userinfo
```

```shell-session
# On the server, as root
systemctl restart lanista lanista-admin
```

- `name` is `google`, `microsoft`, `github`, `gitlab`, or `oidc` for all others. For more than one of those, also `oidc2` and `oidc3`.
- `microsoft` also needs `auth_url` and `token_url`, because they contain your tenant.
- The file contains secrets now: `chmod 640 /opt/lanista/config.yml` keeps other users of the server out. It must stay
  readable for the user `lanista`.

Some services only work with a domain name, so you may have to set up DNS first.

## Account requirements

By default, SSO only works for users who already have a Lanista account. An administrator must create the account before the user's first SSO login. The email returned by the provider must exactly match the email stored in Lanista, including for accounts already linked to an SSO provider. Existing users retain their roles and access.

This restriction is controlled by `/opt/lanista/config.yml`:

```yaml
sso_require_existing_user: true
```

The default is `true`, including when the key is absent from an existing configuration file. If no matching account exists or the provider email does not match, login is rejected with a message asking the user to contact an administrator to create the account or change this setting.

To allow automatic account creation on first SSO login, explicitly set:

```yaml
sso_require_existing_user: false
```

To create SSO accounts without automatically creating a default range, set both options:

```yaml
sso_require_existing_user: false
create_default_range: false
```

`create_default_range` defaults to `true` when omitted and applies to all new users, not just SSO users. It does not change existing ranges. See [Default ranges for new users](admin.md#default-ranges-for-new-users).

> [!WARNING]
> With `sso_require_existing_user: false`, any user who can authenticate to a configured OAuth2 provider can create a Lanista account. On first login, Lanista provisions a PAM user and Proxmox token. A default range is also created unless `create_default_range` is `false`.

Automatically created SSO users are standard users. When default range creation is enabled, they initially have access only to their own range. With `create_default_range: false`, they start without a default range. Admins can add them to groups, share ranges and blueprints with them, or grant access to other resources as needed.

<!-- nav -->
---

← [Use your own certificate](certificates.md) · [All pages](../../README.md) · [Ready-made labs](../environment-guides/README.md) →
<!-- /nav -->
