<!-- nav -->
[Docs](../../README.md) › [Troubleshooting](README.md) › Flare-VM
<!-- /nav -->

# Flare-VM

## Disable Defender 1 Error (Blocked by antivirus)

```
 TASK [badsectorlabs.ludus_flarevm : Disable Defender 1] ************************
fatal: [flare]: FAILED! => {"changed": true, "debug": [], "error": [{"category_info": {"activity": "", "category": "ParserError", "category_id": 17, "reason": "ParentContainsErrorRecordException", "target_name": "", "target_type": ""}, "error_details": null, "exception": {"help_link": null, "hresult": -2146233087, "inner_exception": null, "message": "At line:1 char:1\r\n+ Add-MpPreference -ExclusionPath 'C:\\'\r\n+ ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~\nThis script contains malicious content and has been blocked by your antivirus software.", "source": null, "type": "System.Management.Automation.ParentContainsErrorRecordException"}, "fully_qualified_error_id": "ScriptContainedMaliciousContent", "output": "At line:1 char:1\r\n+ Add-MpPreference -ExclusionPath 'C:\\'\r\n+ ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~\r\nThis script contains malicious content and has been blocked by your antivirus software.\r\n    + CategoryInfo          : ParserError: (:) [], ParentContainsErrorRecordException\r\n    + FullyQualifiedErrorId : ScriptContainedMaliciousContent\r\n \r\n", "pipeline_iteration_info": [], "script_stack_trace": "", "target_object": null}], "host_err": "", "host_out": "", "information": [], "output": [], "result": {}, "verbose": [], "warning": []}
```

Microsoft Defender blocks the role. Turn it off by hand and deploy that VM again:

1. Open the VM's console on the Range page. In Windows, go to **Windows Security > Virus & threat protection > Manage settings**
   and turn off **Tamper Protection** and **Real-time protection**.
2. Deploy only this VM. Replace `JD-flare` with its name:

```bash
lanista range deploy --limit localhost,JD-flare
lanista range logs -f
```

<!-- nav -->
---

← [KasmVNC](kasmvnc.md) · [All pages](../../README.md) · [How to Cleanup Lanista Packer Cache](packer-cache-cleanup.md) →
<!-- /nav -->
