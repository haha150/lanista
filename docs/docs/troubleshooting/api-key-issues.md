<!-- nav -->
[Docs](../../README.md) › [Troubleshooting](README.md) › Lost API Key
<!-- /nav -->

# Lost API Key

### Recover an API key for a user if an admin key is known

1. Run `lanista user apikey --user <userID>` 

### Recover an API key using the `ROOT` key (no admin key is known)

1. SSH into the Lanista host as root and run `cat /opt/lanista/install/root-api-key` which will print the `ROOT` key
2. Use the `ROOT` key with the client to reset the api key of the user with the lost key

```
LANISTA_API_KEY='ROOT.o>T3BMm!^\As_0Fhve8B\VrD&zqc#kCk&B&?e|aF' lanista user apikey --user <userID>
```

<!-- nav -->
---

← [Lanista CLI Issues](client.md) · [All pages](../../README.md) · [Creating an admin user with the ROOT API Key](create-admin.md) →
<!-- /nav -->
