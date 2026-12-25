# Updating Lanista

See [Updating Lanista](docs/docs/infrastructure-operations/updating.md).

If an update changes the database, wait for the migration to finish. Follow it with
`journalctl -u lanista-admin -n 20 -f`.
