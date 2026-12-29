<!-- nav -->
[Docs](../../README.md) › [Start](README.md) › Create Additional Users
<!-- /nav -->

# Create Additional Users

> [!TIP]
> To not do this for every new person, share an [invite link](../administration/invite-links.md): people make their own accounts, and you approve them.

## Using the Lanista client to create a Lanista user

> [!WARNING]
> If the user name you specify (converted to lowercase and spaces replaced with `-`) exists
> on the system already, Lanista will refuse to overwrite it. Choose a new user name for your Lanista user.


```shell-session
lanista user add --name "John Smith" --userid JS --email john.smith@example.com
Enter password for the user (leave empty to generate a random password):
[INFO]  Adding user to Lanista, this can take up to a minute. Please wait.
+--------+------------------+-------+---------------------------------------------+
| USERID | PROXMOX USERNAME | ADMIN |                   API KEY                   |
+--------+------------------+-------+---------------------------------------------+
| JS     | john-smith       | false | JS.EdhoQGqRv7wxZvfiFFfzp3t2xEmTgTsmNBeduqxp |
+--------+------------------+-------+---------------------------------------------+
```

## Get Proxmox Credentials

Lanista is built on top of the [Proxmox](https://www.proxmox.com/en/) hypervisor which has a web interface.
It's available at `https://<lanista IP>:8006` and the credentials for the web GUI can be retrieved with `lanista --user JS user creds get`.

> [!TIP]
> Since we (John Doe) are an admin, we have full access to all users and can impersonate them with the `--user` option.
>
> Without this, we would get our own (John Doe's) credentials.


```shell-session
lanista --user JS user creds get
+------------------------+------------------+---------------+------------------------+
|      LANISTA EMAIL       | PROXMOX USERNAME | PROXMOX REALM | PROXMOX/LANISTA PASSWORD |
+------------------------+------------------+---------------+------------------------+
| john.smith@example.com | john-smith       | pam           | xHC3sxk49xWHWrF        |
+------------------------+------------------+---------------+------------------------+
```

> [!NOTE]
> As a reminder, you can still log into the proxmox console as the `root` user with the password you set during Debian installation for more advanced configurations such as adding a disk to your Proxmox server or adding a separate NIC to a virtual machine. Careful not to break anything!

<!-- nav -->
---

← [Install Lanista](install-lanista.md) · [All pages](../../README.md) · [Use the CLI locally](using-cli-locally.md) →
<!-- /nav -->
