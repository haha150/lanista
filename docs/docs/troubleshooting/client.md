<!-- nav -->
[Docs](../../README.md) › [Troubleshooting](README.md) › Lanista CLI Issues
<!-- /nav -->

# Lanista CLI Issues

If you encounter errors while using the Lanista CLI, the `--verbose` flag will print the full details of the request and response.
This data includes all the configuration file, environmental variables, and CLI arguments that are read and processed.
API keys are redacted: only the userID before the `.` and the first and last three characters of the key are shown. These command outputs are safe to share in issues or other documents.
The output will leak your username in the path to the configuration file if no configuration file is specified on the command line.

```plain
$ lanista users list all --verbose
[DEBUG] 2026/12/24 15:49:09 root.rs:321 Using config file: /home/user/.config/lanista/config.yml
[DEBUG] 2026/12/24 15:49:09 root.rs:335 --- Configuration from cli and read from file ---
[DEBUG] 2026/12/24 15:49:09 root.rs:337 	json = false
[DEBUG] 2026/12/24 15:49:09 root.rs:337 	proxy =
[DEBUG] 2026/12/24 15:49:09 root.rs:337 	url = https://198.51.100.1:8080
[DEBUG] 2026/12/24 15:49:09 root.rs:337 	user =
[DEBUG] 2026/12/24 15:49:09 root.rs:337 	verbose = true
[DEBUG] 2026/12/24 15:49:09 root.rs:337 	verify = false
[DEBUG] 2026/12/24 15:49:09 root.rs:339 ---
[DEBUG] 2026/12/24 15:49:09 root.rs:376 Got API key: EA.***REDACTED***
[DEBUG] 2026/12/24 15:49:09 rest.rs:126 Endpoint URL:  https://198.51.100.1:8080
[DEBUG] 2026/12/24 15:49:09 rest.rs:131 Endpoint SSL Verify:  false
==============================================================================
~~~ REQUEST ~~~
GET  /api/v2/user/all
HOST   : 198.51.100.1:8080
HEADERS:
	accept: application/json
	user-agent: lanista-client/v1.2.0
	x-api-key: EA.a1B***REDACTED***z9Y
BODY   :
***** NO CONTENT *****
------------------------------------------------------------------------------
[DEBUG] 2026/12/24 15:49:09 rest.rs:213 The server answered after 21.77966ms
~~~ RESPONSE ~~~
STATUS       : 200 OK
BODY         :
[
  {
    "dateCreated": "2026-12-20T09:28:35Z",
    "dateLastActive": "2026-12-24T14:02:11Z",
    "isAdmin": true,
    "name": "Example Admin",
    "proxmoxUsername": "example-admin",
    "userID": "EA"
  }
]
==============================================================================
```

<!-- nav -->
---

← [How to enable callbacks to WireGuard clients](callbacks-to-wireguard.md) · [All pages](../../README.md) · [Lost API Key](api-key-issues.md) →
<!-- /nav -->
