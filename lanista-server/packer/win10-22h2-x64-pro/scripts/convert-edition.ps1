# Turns an evaluation install of Windows Server into the full edition, and Windows 11 Pro into Enterprise, the ways
# Microsoft documents:
# https://learn.microsoft.com/windows-server/get-started/upgrade-conversion-options
# https://learn.microsoft.com/windows/deployment/upgrade/windows-edition-upgrades
# It does not activate Windows. Does nothing on other media.
$ErrorActionPreference = "Stop"
$edition = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion").EditionID
if ($edition -eq "Professional" -and $env:TARGET_EDITION -eq "Enterprise") {
    if (-not $env:PRODUCT_KEY) { throw "Set product_key to change $edition to $env:TARGET_EDITION." }
    Write-Host "Changing $edition to $env:TARGET_EDITION"
    & cscript.exe //nologo C:\Windows\System32\slmgr.vbs /ipk $env:PRODUCT_KEY
    if ($LASTEXITCODE -ne 0) { throw "Windows did not accept the product key (exit code $LASTEXITCODE)" }
    exit 0
}
if ($edition -notlike "*Eval") {
    Write-Host "Installed edition is $edition, nothing to convert"
    exit 0
}
if (-not $env:PRODUCT_KEY) {
    throw "This is an evaluation version ($edition). Set product_key to convert it to $env:TARGET_EDITION."
}
Write-Host "Converting $edition to $env:TARGET_EDITION (takes a few minutes)"
& dism.exe /Online "/Set-Edition:$env:TARGET_EDITION" "/ProductKey:$env:PRODUCT_KEY" /AcceptEula /NoRestart /Quiet
if ($LASTEXITCODE -notin 0, 3010) {
    Get-Content C:\Windows\Logs\DISM\dism.log -Tail 400 | Where-Object { $_ -match ", (Error|Warning) " } | Select-Object -Last 25 | Write-Host
    throw "DISM could not convert the edition (exit code $LASTEXITCODE)"
}
# 3010 means "restart needed", which the template does next. Packer would take it for a failure.
exit 0
