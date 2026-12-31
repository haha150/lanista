<!-- nav -->
[Docs](../../README.md) › [Troubleshooting](README.md) › Uninstall Lanista
<!-- /nav -->

# Uninstall Lanista

Run the following as root on the Lanista host to uninstall Lanista.

```
lanista users list all
# Repeat the next command for all users
lanista range rm --user <USER ID>
export LANISTA_API_KEY=$(cat /opt/lanista/install/root-api-key)
lanista users list all
# Repeat the next command for all users
lanista --url https://127.0.0.1:8081 user rm -i <USER ID>
systemctl disable --now lanista lanista-admin
rm /etc/systemd/system/lanista.service /etc/systemd/system/lanista-admin.service
systemctl daemon-reload
pveum group delete lanista_users
pveum group delete lanista_admins
pvesh delete /pools/SHARED
pvesh delete /pools/ADMIN # if created
rm -rf /opt/lanista /usr/local/lib/lanista
rm -f /usr/local/bin/lanista-server
# The WireGuard server of Lanista
systemctl disable --now wg-quick@wg0
# Remove vmbr1000 (and any other vmbr1000+ interfaces) using the Proxmox GUI
```

<!-- nav -->
---

← [How to Cleanup Lanista Packer Cache](packer-cache-cleanup.md) · [All pages](../../README.md) · [Developers](../developers/README.md) →
<!-- /nav -->
