# Installs the Lanista client on Windows, for the current user. No administrator rights are needed.
#
#   irm https://raw.githubusercontent.com/haha150/lanista/main/install.ps1 | iex
#
# Optional environment variables:
#   LANISTA_VERSION  release to install, such as v0.7.0 (default: the newest)
#   LANISTA_PREFIX   folder to install into (default: %LOCALAPPDATA%\Programs\Lanista)
#   LANISTA_REPO     GitHub owner/repo to install from (default: haha150/lanista)

# In a block of its own, so that nothing set here stays behind in the PowerShell window that runs it
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # the progress bar makes downloads very slow in Windows PowerShell 5
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = if ($env:LANISTA_REPO) { $env:LANISTA_REPO } else { 'haha150/lanista' }
    $dir = if ($env:LANISTA_PREFIX) { $env:LANISTA_PREFIX } else { Join-Path $env:LOCALAPPDATA 'Programs\Lanista' }
    $version = $env:LANISTA_VERSION
    if (-not $version) {
        $version = (Invoke-RestMethod -UseBasicParsing "https://api.github.com/repos/$repo/releases/latest").tag_name
    }

    # A 32-bit PowerShell on 64-bit Windows has the real architecture in the second variable
    $cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $arch = switch ($cpu) { 'AMD64' { 'amd64' } 'ARM64' { 'arm64' } 'x86' { '386' } default { throw "Lanista has no client for this processor: $cpu" } }

    $name = "lanista-client_windows-$arch.exe"
    $url = "https://github.com/$repo/releases/download/$version"
    $temp = Join-Path ([IO.Path]::GetTempPath()) ('lanista-' + [Guid]::NewGuid())
    New-Item -ItemType Directory $temp | Out-Null
    try {
        Write-Host "Downloading the Lanista client $version ($arch)"
        Invoke-WebRequest -UseBasicParsing "$url/$name" -OutFile "$temp\lanista.exe"
        Invoke-WebRequest -UseBasicParsing "$url/lanista_${version}_checksums.txt" -OutFile "$temp\checksums.txt"
        $line = Get-Content "$temp\checksums.txt" | Where-Object { ($_ -split '\s+\*?')[1] -eq $name }
        $wanted = ("$line" -split '\s+')[0]
        $actual = (Get-FileHash -Algorithm SHA256 "$temp\lanista.exe").Hash
        if (-not $wanted -or $wanted -ne $actual) { throw "The checksum of $name is wrong. Nothing was installed." }

        New-Item -ItemType Directory -Force $dir | Out-Null
        Move-Item -Force "$temp\lanista.exe" "$dir\lanista.exe"
    } finally {
        Remove-Item -Recurse -Force $temp
    }

    # Read and written through the registry: the usual .NET calls would expand variables such as %USERPROFILE% in it
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    if (($path -split ';') -notcontains $dir) {
        $key.SetValue('Path', (@($path.TrimEnd(';'), $dir) | Where-Object { $_ }) -join ';', 'ExpandString')
        [Environment]::SetEnvironmentVariable('LANISTA_INSTALL_DONE', $null, 'User') # tells Windows that the path changed
    }
    $key.Close()
    if (($env:Path -split ';') -notcontains $dir) { $env:Path = "$env:Path;$dir" }

    Write-Host "Installed $dir\lanista.exe"
    Write-Host 'Run "lanista apikey" to set your API key.'
}
