# AD lab with Wazuh and Sysmon

A domain controller, a Windows 11 workstation and a Kali box, with telemetry from the first boot: Sysmon and
the Wazuh agent on both Windows machines, reporting to a Wazuh server in its own VLAN. Kali cannot reach that server.

```bash
lanista source add -d source --all            # from a checkout of the Lanista repository
lanista blueprint list                        # shows the ID
lanista blueprint apply <blueprint ID>
lanista range plan && lanista range deploy
```

Open `https://10.<range number>.20.10` as `admin`; the password is in `/root/wazuh-passwords.txt` on the
`wazuh` VM. Sysmon events are under *Threat Hunting* with `data.win.system.channel: Microsoft-Windows-Sysmon/Operational`.

To add telemetry to your own range, use the roles directly and set `lanista_wazuh_manager` (see each role's
`defaults/main.yml`).

**Status:** the agent role is tested in a Debian container. The server role, the Windows parts and the blueprint
as a whole have not been deployed on a real Lanista server yet.
