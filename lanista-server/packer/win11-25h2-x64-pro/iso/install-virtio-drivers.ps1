# Installs the VirtIO drivers and the QEMU guest agent from the driver ISO. This restarts the network card, which would
# cut off a remote build step, so Windows runs it at the first logon, before setup-for-ansible.ps1 lets anyone connect.
# scripts/check-virtio-drivers.ps1 reads the result.
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force C:\lanista | Out-Null
$result = "C:\lanista\virtio-drivers.txt"
try {
    $product = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion").ProductName
    $os = switch -Wildcard ($product) {
        "*2025*" { "2k25" }
        "*2022*" { "2k22" }
        "*2019*" { "2k19" }
        default { "w10" } # Windows 11 calls itself Windows 10 here
    }
    # Without this, Windows asks whether to trust the publisher of each driver
    $store = Get-Item Cert:\LocalMachine\TrustedPublisher
    $store.Open("ReadWrite")
    Get-ChildItem -Recurse "F:\*\$os\amd64" -Filter *.cat | ForEach-Object {
        $store.Add((Get-AuthenticodeSignature $_.FullName).SignerCertificate)
    }
    $store.Close()
    $setup = Start-Process F:\virtio-win-guest-tools.exe -ArgumentList "/install", "/quiet", "/norestart" -Wait -PassThru
    "exit code $($setup.ExitCode)" | Set-Content $result
} catch {
    "$_" | Set-Content $result
}
