# Windows only starts from a SATA disk when it loads this driver from the beginning
& sc.exe config storahci start= boot | Out-Null
Remove-Item HKLM:\SYSTEM\CurrentControlSet\Services\storahci\StartOverride -Recurse -Force
Answer ((Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\storahci).Start -eq 0)
