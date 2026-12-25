# Runs on its own, because it removes the guest agent. The server waits until the VM is off.
Start-Sleep 4
$agent = 'C:\Program Files\Qemu-ga'
Stop-Service QEMU-GA -Force
& "$agent\qemu-ga.exe" -s vss-uninstall | Out-Null
& "$agent\qemu-ga.exe" -s uninstall | Out-Null
Get-Process qemu-ga | Stop-Process -Force
Remove-Services 'QEMU-GA', 'QEMU Guest Agent VSS Provider'
[Devices]::Remove($names + '|VEN_1AF4&DEV_1003|VEN_1AF4&DEV_1043', $true) | Out-Null
Remove-Drivers ''
Remove-Services 'VirtioSerial', 'VirtioSerialPort', 'vioser'
Remove-Programs 'QEMU|Virtio|Spice Agent|QXL'
Remove-Item $agent, C:\ProgramData\qemu-ga -Recurse -Force
Remove-Traces
Get-ChildItem C:\Windows\Temp, C:\Users\*\AppData\Local\Temp | Remove-Item -Recurse -Force
foreach ($log in 'Windows PowerShell', 'Microsoft-Windows-PowerShell/Operational', 'Application', 'System') { & wevtutil.exe cl $log }
& shutdown.exe /s /t 0 /f
