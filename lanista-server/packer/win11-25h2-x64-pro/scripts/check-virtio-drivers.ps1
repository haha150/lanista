# iso/install-virtio-drivers.ps1 ran before the build could connect. 3010 means that a restart completes it.
$result = Get-Content C:\lanista\virtio-drivers.txt -ErrorAction SilentlyContinue
if ($result -notin "exit code 0", "exit code 3010") { throw "The VirtIO drivers were not installed: $result" }
$net = Get-CimInstance Win32_PnPSignedDriver | Where-Object DeviceName -like "*VirtIO Ethernet*" | Select-Object -First 1
Write-Host "VirtIO drivers installed ($result), network driver $($net.DriverVersion)"
if ((Get-Service QEMU-GA).Status -ne "Running") { throw "The QEMU guest agent is not running" }
