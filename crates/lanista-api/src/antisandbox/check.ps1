# What malware could still notice. The guest agent and its driver go at the very end, so they do not count here.
$found = [Collections.Generic.List[string]]::new()
$pc = Get-CimInstance Win32_ComputerSystem
$bios = Get-ItemProperty HKLM:\HARDWARE\DESCRIPTION\System
if ($pc.HypervisorPresent) { $found.Add('The CPU says that there is a hypervisor') }
if ("$($pc.Manufacturer) $($pc.Model)" -match 'QEMU|Standard PC|Proxmox') { $found.Add("The PC is called $($pc.Manufacturer) $($pc.Model)") }
if ("$($bios.SystemBiosVersion)" -match 'QEMU|BOCHS|BXPC|SeaBIOS|EDK|Proxmox') { $found.Add('The registry value SystemBiosVersion names the firmware of VMs') }
if (Test-Path HKLM:\HARDWARE\ACPI\DSDT\BOCHS_) { $found.Add('The ACPI tables name BOCHS') }
foreach ($d in Get-CimInstance Win32_DiskDrive) { if ($d.Model -match 'QEMU|VirtIO|Red Hat|Virtual') { $found.Add("A disk is called $($d.Model)") } }
$devices = Get-PnpDevice
$own = $devices | Where-Object { $_.Present -and $_.InstanceId -match 'VEN_1234|VEN_1B36|QEMU' }
if ($own) { $found.Add("The IDs of $(@($own).Count) devices belong to QEMU: the display adapter, PCI bridges and a firmware device") }
if ($devices | Where-Object { $_.Present -and $_.InstanceId -match 'VEN_8086&DEV_1237' }) { $found.Add('The chipset is an Intel 440FX of 1996') }
$old = $devices | Where-Object { $_.InstanceId -match $names -and !$_.Present }
if ($old) { $found.Add("Windows remembers old devices: $(@($old | ForEach-Object FriendlyName | Sort-Object -Unique) -join ', ')") }
$agent = 'qemu-ga|QEMU-GA|QEMU Guest Agent|vioser|VirtioSerial'
$services = Get-CimInstance Win32_Service | Where-Object { "$($_.Name) $($_.PathName)" -match $names }
$drivers = Get-CimInstance Win32_SystemDriver | Where-Object { "$($_.Name) $($_.PathName)" -match $names }
foreach ($s in @($services) + @($drivers)) { if ($s -and "$($s.Name) $($s.PathName)" -notmatch $agent -and (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$($s.Name)")) { $found.Add("The service $($s.Name) is installed") } }
foreach ($x in Get-Process) { if ($x.Name -match $names -and $x.Name -notmatch $agent) { $found.Add("The program $($x.Name) is running") } }
foreach ($f in 'C:\lanista', 'C:\Program Files\Virtio-Win', 'C:\Program Files\Spice Agent', 'C:\Program Files\Red Hat') {
    if (Test-Path $f) { $found.Add("The folder $f exists") }
}
foreach ($c in Get-NetAdapter -Physical) { if ($c.MacAddress -match '^(BC-24-11|52-54-00)') { $found.Add("The network card $($c.Name) has an address of Proxmox or QEMU") } }
if (!(Get-CimInstance Win32_Fan)) { $found.Add('Windows finds no fan, temperature or voltage sensors') }
if ($pc.TotalPhysicalMemory -lt 7GB) { $found.Add('Less than 8 GB of RAM (ram_gb)') }
if ($pc.NumberOfLogicalProcessors -lt 4) { $found.Add('Fewer than 4 CPUs (cpus)') }
if ((Get-CimInstance Win32_LogicalDisk -Filter "DeviceID='C:'").Size -lt 100GB) { $found.Add('Drive C: is smaller than 100 GB') }
foreach ($u in Get-People) {
    $n = Split-Path $u.LocalPath -Leaf
    if ($n -match '^(localuser|user|admin|test|sandbox|malware|vagrant|domainuser|domainadmin)$') { $found.Add("The user is called $n") }
}
Answer ([string[]]$found.ToArray())
