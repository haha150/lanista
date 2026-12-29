<!-- nav -->
[Docs](../../README.md) › [Troubleshooting](README.md) › Creating an admin user with the ROOT API Key
<!-- /nav -->

# Creating an admin user with the ROOT API Key

The ROOT API key can be used to create an admin user in the event that the initial interactive admin user was not created successfully, or if Lanista is installed non-interactively. The ROOT API key is only readable by the `root` user.

```shell-session
# On the server, as root
export LANISTA_API_KEY=$(cat /opt/lanista/install/root-api-key)
lanista user add --admin --name "John Smith" --userid JS --email john.smith@example.com
Enter password for the user (leave empty to generate a random password):
[INFO]  Adding user to Lanista, this can take up to a minute. Please wait.
+--------+------------------+-------+---------------------------------------------+
| USERID | PROXMOX USERNAME | ADMIN |                   API KEY                   |
+--------+------------------+-------+---------------------------------------------+
| JS     | john-smith       | true  | JS.EdhoQGqRv7wxZvfiFFfzp3t2xEmTgTsmNBeduqxp |
+--------+------------------+-------+---------------------------------------------+
```

<!-- nav -->
---

← [Lost API Key](api-key-issues.md) · [All pages](../../README.md) · [Proxmox Issues](proxmox.md) →
<!-- /nav -->
