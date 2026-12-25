# Used by the other scripts. $p has the settings. Everything here runs as SYSTEM through the guest agent.
$ErrorActionPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Remove-Item $MyInvocation.MyCommand.Path -Force # this file, it is in the memory already
$names = 'QEMU|VirtIO|Red ?Hat|RED_HAT|virtio-win|viostor|vioscsi|vioser|netkvm|blnsvr|vdagent|vdservice|spice-agent|Spice Agent|QXL|lanista|BGInfo'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Devices {
    [StructLayout(LayoutKind.Sequential)] struct Info { public int Size; public Guid Class; public uint Node; public IntPtr Reserved; }
    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr SetupDiGetClassDevs(IntPtr c, string e, IntPtr w, int flags);
    [DllImport("setupapi.dll")] static extern bool SetupDiEnumDeviceInfo(IntPtr set, int i, ref Info info);
    [DllImport("setupapi.dll", CharSet = CharSet.Unicode)]
    static extern bool SetupDiGetDeviceInstanceId(IntPtr set, ref Info info, StringBuilder id, int size, out int needed);
    [DllImport("setupapi.dll")] static extern bool SetupDiCallClassInstaller(int function, IntPtr set, ref Info info);
    [DllImport("setupapi.dll")] static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
    [DllImport("cfgmgr32.dll")] static extern int CM_Get_DevNode_Status(out uint status, out uint problem, uint node, int flags);
    // Forgets devices. pnputil can do it too, but not before Windows 10 2004.
    public static string[] Remove(string pattern, bool present) {
        var done = new List<string>();
        IntPtr set = SetupDiGetClassDevs(IntPtr.Zero, null, IntPtr.Zero, 4);
        var info = new Info(); info.Size = Marshal.SizeOf(info);
        for (int i = 0; SetupDiEnumDeviceInfo(set, i, ref info); i++) {
            uint status, problem; int needed;
            bool here = CM_Get_DevNode_Status(out status, out problem, info.Node, 0) == 0;
            var id = new StringBuilder(1024);
            if ((here && !present) || !SetupDiGetDeviceInstanceId(set, ref info, id, 1024, out needed)) continue;
            if (!System.Text.RegularExpressions.Regex.IsMatch(id.ToString(), pattern, System.Text.RegularExpressions.RegexOptions.IgnoreCase)) continue;
            if (SetupDiCallClassInstaller(5, set, ref info)) done.Add(id.ToString());
        }
        SetupDiDestroyDeviceInfoList(set);
        return done.ToArray();
    }
}
'@

function Answer($value) { [Console]::Out.Write((ConvertTo-Json -Compress -Depth 5 -InputObject $value)) }

# Deletes driver packages of these makers, apart from those that are still needed
function Remove-Drivers($except) {
    foreach ($d in Get-WindowsDriver -Online | Where-Object { $_.ProviderName -match 'Red Hat|QEMU' }) {
        if ($except -and $d.OriginalFileName -match $except) { continue }
        & pnputil.exe /delete-driver $d.Driver /uninstall /force | Out-Null
    }
}

function Remove-Services($services) {
    foreach ($s in $services) {
        Stop-Service $s -Force
        & sc.exe delete $s | Out-Null
        Remove-Item "HKLM:\SYSTEM\CurrentControlSet\Services\$s" -Recurse -Force
    }
}

# Windows Installer keeps a list of every program and its files. Uninstalling would need a restart, and would remove the
# guest agent, which has to work until the end.
function Remove-Programs($pattern) {
    $installer = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Installer'
    $codes = @(Get-ChildItem "$installer\UserData\S-1-5-18\Products" | Where-Object {
            (Get-ItemProperty "$($_.PSPath)\InstallProperties").DisplayName -match $pattern } | ForEach-Object PSChildName)
    foreach ($code in $codes) {
        Remove-Item "$installer\UserData\S-1-5-18\Products\$code", "HKLM:\SOFTWARE\Classes\Installer\Products\$code",
            "HKLM:\SOFTWARE\Classes\Installer\Features\$code" -Recurse -Force
    }
    $users = [Microsoft.Win32.Registry]::LocalMachine
    $path = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\S-1-5-18\Components'
    $components = $users.OpenSubKey($path, $true)
    if ($components -and $codes) {
        foreach ($name in $components.GetSubKeyNames()) {
            $key = $components.OpenSubKey($name, $true)
            $values = $key.GetValueNames()
            $mine = @($values | Where-Object { $codes -contains $_ })
            foreach ($v in $mine) { $key.DeleteValue($v) }
            $key.Close()
            if ($mine -and $mine.Count -eq $values.Count) { $components.DeleteSubKeyTree($name, $false) }
        }
    }
    foreach ($root in 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\SOFTWARE\Classes\Installer\Dependencies') {
        Get-ChildItem $root | Where-Object { (Get-ItemProperty $_.PSPath).DisplayName -match $pattern } | Remove-Item -Recurse -Force
    }
    Remove-Values "$installer\Folders" $names
}

# Deletes the values of a key whose name or text fits
function Remove-Values($path, $pattern) {
    $key = Get-Item $path
    foreach ($name in $key.GetValueNames()) {
        $data = $key.GetValue($name)
        if ($data -is [byte[]]) { $data = [Text.Encoding]::Unicode.GetString($data) }
        if ("$name $data" -match $pattern) { Remove-ItemProperty -LiteralPath $path -Name $name -Force }
    }
}

function Remove-Traces {
    Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services\bam\State\UserSettings' | ForEach-Object { Remove-Values $_.PSPath $names }
    Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services\EventLog' | Get-ChildItem |
        Where-Object PSChildName -match $names | Remove-Item -Recurse -Force
    Remove-Item 'HKLM:\SOFTWARE\RedHat', 'HKLM:\SOFTWARE\Red Hat', 'HKLM:\SOFTWARE\Microsoft\COM3\SelfReg\QGAVSSProvider',
        'HKLM:\SOFTWARE\Microsoft\COM3\SelfReg\CLSID\{6E6A3492-8D4D-440C-9619-5E5D0CC31CA8}',
        'HKLM:\SOFTWARE\Classes\TypeLib\{103B8142-6CE5-48A7-BDE1-794D3192FCF1}' -Recurse -Force
    Get-ChildItem HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DIFx\DriverStore |
        Where-Object { $_.GetValue('DependentInstallerName') -match $names -or $_.PSChildName -match $names } | Remove-Item -Recurse -Force
    Get-ChildItem HKLM:\SYSTEM\CurrentControlSet\Control\Class | Where-Object { $_.GetValue('Class') -eq 'VirtioSerial' } | Remove-Item -Recurse -Force
    Get-ChildItem C:\Windows\Prefetch | Where-Object Name -match "$names|BLNSVR|VDAGENT|POWERSHELL" | Remove-Item -Force
    Get-ChildItem C:\Windows\INF\setupapi*.log | Remove-Item -Force
}

# The people who use this PC: folder and SID, the latest first
function Get-People {
    Get-CimInstance Win32_UserProfile | Where-Object { !$_.Special -and $_.SID -like 'S-1-5-21-*' -and (Test-Path $_.LocalPath) } |
        Sort-Object LastUseTime -Descending
}
