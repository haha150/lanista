# L1 test for install.ps1. Changes the user's PATH: meant for a throwaway Windows machine (CI).
# Installs a published release, because the script only talks to GitHub.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$script = Get-Content -Raw "$root\install.ps1"
function Check($what, $ok) { if (-not $ok) { throw "FAIL $what" }; Write-Host "ok   $what" }
function UserPath { [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') }

$latest = try { (Invoke-RestMethod -UseBasicParsing 'https://api.github.com/repos/haha150/lanista/releases/latest').tag_name } catch {
    if ([int]$_.Exception.Response.StatusCode -ne 404) { throw }
}
if (-not $latest) { Write-Host 'skip install.ps1: no release yet'; exit 0 }

$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$key.SetValue('Path', '%USERPROFILE%\keep-me', 'ExpandString'); $key.Close()
Remove-Item env:LANISTA_VERSION, env:LANISTA_PREFIX -ErrorAction SilentlyContinue

Invoke-Expression $script
$dir = "$env:LOCALAPPDATA\Programs\Lanista"
Check 'installs the client' (Test-Path "$dir\lanista.exe")
Check 'it runs by name in the same window' ((lanista --help | Out-String) -match 'Lanista client')
Check 'keeps the variables in the user PATH' ((UserPath) -eq "%USERPROFILE%\keep-me;$dir")
Check 'leaves the settings of the window alone' ($ProgressPreference -eq 'Continue')

$env:LANISTA_VERSION = $latest
Invoke-Expression $script
Check 'installs a chosen version over it' ((lanista --help | Out-String) -match "Lanista client $([regex]::Escape($latest))")
Check 'adds itself to the PATH only once' ((UserPath) -eq "%USERPROFILE%\keep-me;$dir")

# A download that does not match its checksum
$env:LANISTA_PREFIX = Join-Path $env:TEMP 'lanista-tampered'
function Get-FileHash { @{ Hash = '00' } }
$message = ''
try { Invoke-Expression $script } catch { $message = "$_" }
Check 'refuses a wrong checksum' ($message -match 'checksum')
Check 'and installs nothing' (-not (Test-Path "$env:LANISTA_PREFIX\lanista.exe"))
