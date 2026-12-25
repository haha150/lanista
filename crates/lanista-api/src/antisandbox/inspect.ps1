# Changes nothing: is this Windows fit for it, and which addresses does it have?
$cards = @(foreach ($a in Get-NetAdapter -Physical) {
        $address = Get-NetIPAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4 | Select-Object -First 1
        [ordered]@{
            mac = $a.MacAddress -replace '-', ':'
            name = $a.Name
            fixed = "$($address.PrefixOrigin)" -eq 'Manual'
            address = "$($address.IPAddress)"
            prefix = [int]$address.PrefixLength
            gateway = "$((Get-NetRoute -InterfaceIndex $a.ifIndex -DestinationPrefix 0.0.0.0/0 | Select-Object -First 1).NextHop)"
            dns = @((Get-DnsClientServerAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4).ServerAddresses)
            category = "$((Get-NetConnectionProfile -InterfaceIndex $a.ifIndex).NetworkCategory)"
        }
    })
Answer ([ordered]@{
        build = [Environment]::OSVersion.Version.Build
        encrypted = @(Get-CimInstance -Namespace root\cimv2\Security\MicrosoftVolumeEncryption Win32_EncryptableVolume |
                Where-Object ProtectionStatus -eq 1).Count -gt 0
        domainController = (Get-CimInstance Win32_ComputerSystem).DomainRole -ge 4
        cards = $cards
    })
