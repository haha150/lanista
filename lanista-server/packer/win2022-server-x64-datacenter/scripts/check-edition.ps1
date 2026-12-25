# A template that would expire must not be published as a non-evaluation one.
$ErrorActionPreference = "Stop"
$v = Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion"
Write-Host "Edition: $($v.EditionID), build $($v.CurrentBuild).$($v.UBR)"
if ($v.EditionID -like "*Eval") { throw "This is still an evaluation version: $($v.EditionID)" }
if ($env:TARGET_EDITION -eq "Enterprise" -and $v.EditionID -eq "Professional") { throw "This is still Windows Pro" }
