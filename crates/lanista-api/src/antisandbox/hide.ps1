# Runs after the first start with the new hardware.
$notes = [Collections.Generic.List[string]]::new()

# The old devices first: the old network card still owns the address
$removed = [Devices]::Remove($names + '|VEN_1AF4|VID_0627|VMGEN|IDE\\CDROM|SCSI\\CDROM', $false)

foreach ($c in $p.cards) {
    $card = $null
    for ($i = 0; $i -lt 60 -and !$card; $i++) {
        $card = Get-NetAdapter -Physical | Where-Object { $_.MacAddress -eq ($c.newMac -replace ':', '-') }
        if (!$card) { Start-Sleep 1 }
    }
    if (!$card) { $notes.Add("network card $($c.name) did not appear"); continue }
    if ($card.Name -ne $c.name) { Rename-NetAdapter -Name $card.Name -NewName $c.name }
    if ($c.fixed -and $c.address) {
        Set-NetIPInterface -InterfaceIndex $card.ifIndex -AddressFamily IPv4 -Dhcp Disabled
        Get-NetIPAddress -InterfaceIndex $card.ifIndex -AddressFamily IPv4 | Remove-NetIPAddress -Confirm:$false
        Get-NetRoute -InterfaceIndex $card.ifIndex -DestinationPrefix 0.0.0.0/0 | Remove-NetRoute -Confirm:$false
        $new = @{ InterfaceIndex = $card.ifIndex; IPAddress = $c.address; PrefixLength = $c.prefix }
        if ($c.gateway) { $new.DefaultGateway = $c.gateway }
        New-NetIPAddress @new | Out-Null
    }
    if ($c.dns) { Set-DnsClientServerAddress -InterfaceIndex $card.ifIndex -ServerAddresses $c.dns }
    if ($c.category -in 'Private', 'Public') {
        for ($i = 0; $i -lt 20 -and !(Get-NetConnectionProfile -InterfaceIndex $card.ifIndex); $i++) { Start-Sleep 1 }
        Set-NetConnectionProfile -InterfaceIndex $card.ifIndex -NetworkCategory $c.category
    }
}

# Programs and drivers of VMs, apart from the guest agent
$services = Get-CimInstance Win32_Service | Where-Object { "$($_.Name) $($_.PathName)" -match $names -and $_.Name -notmatch 'QEMU' }
Remove-Services @($services | ForEach-Object Name)
Get-Process | Where-Object Name -match 'vdagent|blnsvr|virtiofs|bginfo' | Stop-Process -Force
Remove-Drivers 'vioser'
Remove-Services @(Get-ChildItem HKLM:\SYSTEM\CurrentControlSet\Services | ForEach-Object PSChildName |
        Where-Object { $_ -match '^(balloon|BalloonService|fwcfg|netkvm|viostor|vioscsi|viofs|viogpudo|viomem|viorng|vioinput|pvpanic|qxldod|gencounter|VirtioFsDrv)$' })
Remove-Programs 'Virtio|Spice Agent|QXL'
Remove-Traces
Remove-Item 'C:\Program Files\Virtio-Win', 'C:\Program Files\Spice Agent', 'C:\Program Files\Red Hat', 'C:\ProgramData\Package Cache\*' -Recurse -Force
Get-ChildItem C:\Windows\System32\*, C:\Windows\System32\drivers\* -Include vio*.sys, viogpu*, fwcfg.*, netkvm*, balloon*, qxl*, pvpanic*, blnsvr* | Remove-Item -Force
Remove-Values HKLM:\SYSTEM\MountedDevices 'QEMU'
$current = (Get-ItemProperty HKLM:\SYSTEM\HardwareConfig).LastConfig
Get-ChildItem HKLM:\SYSTEM\HardwareConfig | Where-Object { $_.PSChildName -notin $current, 'Current' } | Remove-Item -Recurse -Force
foreach ($w in '', 'WOW6432Node\') {
    Get-ChildItem "HKLM:\SOFTWARE\${w}Microsoft\Windows NT\CurrentVersion\NetworkCards" |
        Where-Object { (Get-ItemProperty $_.PSPath).Description -match $names } | Remove-Item -Recurse -Force
}

# What Lanista puts into a VM
Remove-Values HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run 'bginfo|lanista'
Remove-Item C:\lanista -Recurse -Force
Clear-DnsClientCache

# Owner and age
$installed = [DateTimeOffset]::FromUnixTimeSeconds($p.installed).LocalDateTime
$windows = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
Set-ItemProperty $windows RegisteredOwner $p.owner
Set-ItemProperty $windows RegisteredOrganization $p.organization
Set-ItemProperty $windows InstallDate ([int]$p.installed) -Type DWord
Set-ItemProperty $windows InstallTime $installed.ToFileTime() -Type QWord

$random = [Random]::new([int]$p.seed)
function Pick($list) { $list[$random.Next($list.Count)] }
function Past($days) { (Get-Date).AddDays(-$random.NextDouble() * $days) }

$people = @(Get-People)
foreach ($u in $people) {
    $hive = "Registry::HKEY_USERS\$($u.SID)"
    $loaded = Test-Path $hive
    if (!$loaded) { & reg.exe load "HKU\$($u.SID)" "$($u.LocalPath)\NTUSER.DAT" | Out-Null }
    $picture = "$env:SystemRoot\Web\Wallpaper\Windows\img0.jpg"
    Set-ItemProperty "$hive\Control Panel\Desktop" WallPaper $picture
    Remove-Item "$hive\SOFTWARE\Sysinternals\BGInfo", "$hive\SOFTWARE\Winternals\BGInfo" -Recurse -Force
    if (!$loaded) { [GC]::Collect(); & reg.exe unload "HKU\$($u.SID)" | Out-Null }
    Remove-Item "$($u.LocalPath)\AppData\Roaming\Microsoft\Windows\Themes\TranscodedWallpaper",
        "$($u.LocalPath)\AppData\Roaming\Microsoft\Windows\Themes\CachedFiles" -Recurse -Force
    (Get-Item $u.LocalPath -Force).CreationTime = (Get-Date).AddDays(-1501 - $random.Next(300))
}
Remove-Item 'Registry::HKEY_USERS\.DEFAULT\SOFTWARE\Sysinternals\BGInfo', 'Registry::HKEY_USERS\.DEFAULT\SOFTWARE\Winternals\BGInfo' -Recurse -Force
$me = $people | Select-Object -First 1
if (!$me) { $notes.Add('nobody has logged in to this VM yet, so there is no user to make files for') }

# --- files of a person who works here ---

Add-Type -AssemblyName System.IO.Compression, System.Drawing
$words = @('budget', 'meeting', 'project', 'customer', 'report', 'delivery', 'contract', 'schedule', 'team', 'offer', 'review', 'plan',
    'order', 'training', 'supplier', 'quality', 'results', 'summary', 'travel', 'quarter', 'account', 'update', 'invoice', 'notes')
function Sentences($n) {
    (1..$n | ForEach-Object {
            $s = (1..(6 + $random.Next(9)) | ForEach-Object { Pick $words }) -join ' '
            $s.Substring(0, 1).ToUpper() + $s.Substring(1) + '.'
        }) -join ' '
}
function Zip($path, $parts) {
    $file = [IO.File]::Create($path)
    $zip = [IO.Compression.ZipArchive]::new($file, 'Create')
    foreach ($part in $parts) {
        $w = [IO.StreamWriter]::new($zip.CreateEntry($part[0]).Open())
        $w.Write('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' + $part[1]); $w.Dispose()
    }
    $zip.Dispose(); $file.Dispose()
}
$types = 'http://schemas.openxmlformats.org/package/2006/content-types'
$rels = 'http://schemas.openxmlformats.org/package/2006/relationships'
$office = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'
$kind = 'application/vnd.openxmlformats-officedocument'
function Head($part, $type) {
    , @('[Content_Types].xml', "<Types xmlns=`"$types`"><Default Extension=`"rels`" ContentType=`"application/vnd.openxmlformats-package.relationships+xml`"/><Default Extension=`"xml`" ContentType=`"application/xml`"/><Override PartName=`"/$part`" ContentType=`"$kind.$type.main+xml`"/>EXTRA</Types>")
    , @('_rels/.rels', "<Relationships xmlns=`"$rels`"><Relationship Id=`"rId1`" Type=`"$office/officeDocument`" Target=`"$part`"/></Relationships>")
}
function New-Docx($path) {
    $text = (1..(4 + $random.Next(12)) | ForEach-Object { "<w:p><w:r><w:t>$(Sentences (2 + $random.Next(5)))</w:t></w:r></w:p>" }) -join ''
    $parts = @(Head 'word/document.xml' 'wordprocessingml.document')
    $parts[0][1] = $parts[0][1] -replace 'EXTRA', ''
    Zip $path ($parts + , @('word/document.xml', "<w:document xmlns:w=`"http://schemas.openxmlformats.org/wordprocessingml/2006/main`"><w:body>$text</w:body></w:document>"))
}
function New-Xlsx($path) {
    $rows = (1..(15 + $random.Next(80)) | ForEach-Object {
            "<row r=`"$_`"><c r=`"A$_`" t=`"inlineStr`"><is><t>$(Pick $words)</t></is></c><c r=`"B$_`"><v>$($random.Next(10, 90000))</v></c><c r=`"C$_`"><v>$($random.Next(1, 300))</v></c></row>"
        }) -join ''
    $parts = @(Head 'xl/workbook.xml' 'spreadsheetml.sheet')
    $parts[0][1] = $parts[0][1] -replace 'EXTRA', "<Override PartName=`"/xl/worksheets/sheet1.xml`" ContentType=`"$kind.spreadsheetml.worksheet+xml`"/>"
    $main = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main'
    Zip $path ($parts + , @('xl/workbook.xml', "<workbook xmlns=`"$main`" xmlns:r=`"$office`"><sheets><sheet name=`"Sheet1`" sheetId=`"1`" r:id=`"rId1`"/></sheets></workbook>") +
        , @('xl/_rels/workbook.xml.rels', "<Relationships xmlns=`"$rels`"><Relationship Id=`"rId1`" Type=`"$office/worksheet`" Target=`"worksheets/sheet1.xml`"/></Relationships>") +
        , @('xl/worksheets/sheet1.xml', "<worksheet xmlns=`"$main`"><sheetData>$rows</sheetData></worksheet>"))
}
function New-Pdf($path) {
    $lines = (1..(10 + $random.Next(25)) | ForEach-Object { "($(Sentences 1)) Tj T*" }) -join "`n"
    $stream = "BT /F1 11 Tf 14 TL 60 780 Td`n$lines`nET"
    $objects = '<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
        "<< /Length $($stream.Length) >>`nstream`n$stream`nendstream", '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'
    $out = "%PDF-1.4`n"; $table = "0000000000 65535 f `n"
    for ($i = 0; $i -lt 5; $i++) { $table += '{0:d10} 00000 n {1}' -f $out.Length, "`n"; $out += "$($i + 1) 0 obj`n$($objects[$i])`nendobj`n" }
    [IO.File]::WriteAllText($path, $out + "xref`n0 6`n$table" + "trailer << /Size 6 /Root 1 0 R >>`nstartxref`n$($out.Length)`n%%EOF", [Text.Encoding]::ASCII)
}
function New-Photo($path) {
    $bitmap = [Drawing.Bitmap]::new(1280, 853); $g = [Drawing.Graphics]::FromImage($bitmap)
    for ($i = 0; $i -lt 90; $i++) {
        $brush = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(120, $random.Next(256), $random.Next(256), $random.Next(256)))
        $g.FillEllipse($brush, $random.Next(-200, 1280), $random.Next(-200, 853), $random.Next(40, 700), $random.Next(40, 500))
    }
    $bitmap.Save($path, [Drawing.Imaging.ImageFormat]::Jpeg); $g.Dispose(); $bitmap.Dispose()
}

if ($p.dropFiles -and $me) {
    $home_ = $me.LocalPath
    $shell = New-Object -ComObject WScript.Shell
    $recent = "$home_\AppData\Roaming\Microsoft\Windows\Recent"
    $topics = 'Budget', 'Meeting notes', 'Invoice', 'Offer', 'Project plan', 'Travel expenses', 'Contract', 'Team overview', 'Price list',
        'Training', 'Quarterly report', 'Order', 'Inventory', 'Presentation notes', 'Insurance', 'Tax documents', 'Warranty', 'Manual'
    $count = 45 + $random.Next(30)
    $made = 0
    for ($i = 0; $i -lt $count; $i++) {
        $when = Past 1500
        $folder = "$home_\" + (Pick @('Documents', 'Documents', 'Documents\Work', 'Documents\Private', 'Downloads', 'Downloads', 'Desktop', 'Pictures'))
        New-Item -ItemType Directory -Force $folder | Out-Null
        $type = if ($folder -like '*Pictures') { 'jpg' } else { Pick @('docx', 'docx', 'xlsx', 'xlsx', 'pdf', 'pdf', 'pdf', 'txt', 'csv') }
        $name = if ($type -eq 'jpg') { 'IMG_{0:yyyyMMdd}_{1}' -f $when, $random.Next(100000, 235959) }
        else { (Pick $topics) + (Pick @(" $($when.Year)", $when.ToString(' yyyy-MM'), " $($random.Next(1000, 9999))", " v$($random.Next(2, 6))", ' final', ' (1)')) }
        $path = "$folder\$name.$type"
        if (Test-Path $path) { continue }
        switch ($type) {
            'docx' { New-Docx $path } 'xlsx' { New-Xlsx $path } 'pdf' { New-Pdf $path } 'jpg' { New-Photo $path }
            'txt' { Set-Content $path (Sentences (5 + $random.Next(30))) }
            'csv' { Set-Content $path (@('date;item;amount') + (1..40 | ForEach-Object { "$((Past 900).ToString('yyyy-MM-dd'));$(Pick $words);$($random.Next(5, 5000))" })) }
        }
        $file = Get-Item $path
        if (!$file) { continue }
        $made++
        $file.CreationTime = $when; $file.LastWriteTime = $when.AddDays($random.Next(0, 9)); $file.LastAccessTime = $file.LastWriteTime
        if ($file.LastWriteTime -gt (Get-Date)) { $file.LastWriteTime = $when }
        if ($i % 2 -eq 0) {
            $link = $shell.CreateShortcut("$recent\$($file.Name).lnk"); $link.TargetPath = $path; $link.Save()
            (Get-Item "$recent\$($file.Name).lnk").LastWriteTime = Past 60
        }
    }
    foreach ($folder in 'Documents', 'Downloads', 'Desktop', 'Pictures', 'AppData\Roaming\Microsoft\Windows\Recent') {
        & icacls.exe "$home_\$folder" /setowner "*$($me.SID)" /t /c /q | Out-Null
    }
    if (!$made) { $notes.Add('no files could be made') }
}

# --- the browser ---

if ($p.browserData -and $me) {
    $sites = ConvertFrom-Json @'
[["https://www.google.com/search?q=weather","weather - Google Search"],["https://www.youtube.com/","YouTube"],["https://www.wikipedia.org/","Wikipedia"],
["https://www.bbc.com/news","Home - BBC News"],["https://www.amazon.com/","Amazon.com. Spend less. Smile more."],["https://www.linkedin.com/feed/","Feed | LinkedIn"],
["https://outlook.office.com/mail/","Mail - Outlook"],["https://www.reddit.com/","Reddit - The heart of the internet"],["https://www.booking.com/","Booking.com | Official site"],
["https://www.nytimes.com/","The New York Times - Breaking News"],["https://www.google.com/maps","Google Maps"],["https://www.ebay.com/","Electronics, Cars, Fashion | eBay"],
["https://www.microsoft.com/microsoft-365","Microsoft 365"],["https://translate.google.com/","Google Translate"],["https://www.imdb.com/","IMDb: Ratings, Reviews"],
["https://www.google.com/search?q=excel+sum+formula","excel sum formula - Google Search"],["https://support.microsoft.com/","Microsoft Support"],
["https://www.ikea.com/","IKEA"],["https://www.dhl.com/","DHL | Global"],["https://www.tripadvisor.com/","Tripadvisor"],["https://www.allrecipes.com/","Allrecipes"],
["https://www.google.com/search?q=cheap+flights","cheap flights - Google Search"],["https://www.espn.com/","ESPN"],["https://www.accuweather.com/","AccuWeather"]]
'@
    Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Sqlite {
    [DllImport("winsqlite3.dll", CallingConvention = CallingConvention.StdCall)] static extern int sqlite3_open(byte[] name, out IntPtr db);
    [DllImport("winsqlite3.dll", CallingConvention = CallingConvention.StdCall)] static extern int sqlite3_exec(IntPtr db, byte[] sql, IntPtr c, IntPtr a, IntPtr e);
    [DllImport("winsqlite3.dll", CallingConvention = CallingConvention.StdCall)] static extern int sqlite3_close(IntPtr db);
    public static int Run(string file, string sql) {
        IntPtr db; int code = sqlite3_open(Encoding.UTF8.GetBytes(file + "\0"), out db);
        if (code == 0) code = sqlite3_exec(db, Encoding.UTF8.GetBytes(sql + "\0"), IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        sqlite3_close(db); return code;
    }
}
'@
    $browsers = @(@('msedge', 'Microsoft\Edge'), @('chrome', 'Google\Chrome') | ForEach-Object {
        $exe = "C:\Program Files (x86)\$($_[1])\Application\$($_[0]).exe", "C:\Program Files\$($_[1])\Application\$($_[0]).exe" | Where-Object { Test-Path $_ } | Select-Object -First 1
        if ($exe) { , @($_[0], $exe, "$($me.LocalPath)\AppData\Local\$($_[1])\User Data") }
    })
    if (!$browsers) { $notes.Add('there is no Edge or Chrome to fill') }
    foreach ($b in $browsers) {
        $name, $exe, $data = $b
        Get-Process $name | Stop-Process -Force
        if (!(Test-Path "$data\Default\History")) {
            # The browser makes its own files, so that they fit its version
            $run = Start-Process $exe "--headless --disable-gpu --no-first-run --user-data-dir=`"$data`" about:blank" -PassThru
            for ($i = 0; $i -lt 40 -and !(Test-Path "$data\Default\History"); $i++) { Start-Sleep 1 }
            Start-Sleep 4
            Get-Process $name | Stop-Process -Force; Start-Sleep 1
            Remove-Item "$data\Local State" -Force # has a key of SYSTEM
        }
        $chrome = { param($t) [long](($t.ToUniversalTime() - [DateTime]'1601-01-01').TotalMilliseconds) * 1000 }
        $sql = 'BEGIN;'
        for ($i = 0; $i -lt $sites.Count; $i++) {
            $visits = @(1..(1 + $random.Next(30)) | ForEach-Object { & $chrome (Past 85) } | Sort-Object)
            $url, $title = $sites[$i] | ForEach-Object { $_ -replace "'", "''" }
            $sql += "INSERT INTO urls(url,title,visit_count,typed_count,last_visit_time,hidden) VALUES('$url','$title',$($visits.Count),$($random.Next(4)),$($visits[-1]),0);"
            foreach ($v in $visits) { $sql += "INSERT INTO visits(url,visit_time,from_visit,transition,visit_duration) VALUES((SELECT id FROM urls WHERE url='$url'),$v,0,805306369,$($random.Next(5, 900))000000);" }
        }
        $code = [Sqlite]::Run("$data\Default\History", $sql + 'COMMIT;')
        if ($code -ne 0) { $notes.Add("the history of $name could not be written (SQLite error $code)") }
        if (!(Test-Path "$data\Default\Bookmarks")) {
            $time = & $chrome $installed
            $id = 4
            $marks = @($sites | Select-Object -First 9 | ForEach-Object { $id++; [ordered]@{ date_added = "$time"; guid = "$([Guid]::NewGuid())"; id = "$id"; name = $_[1]; type = 'url'; url = $_[0] } })
            $folder = { param($i, $n, $c) [ordered]@{ children = @($c); date_added = "$time"; guid = "$([Guid]::NewGuid())"; id = "$i"; name = $n; type = 'folder' } }
            $all = [ordered]@{ roots = [ordered]@{ bookmark_bar = & $folder 1 'Favorites bar' $marks; other = & $folder 2 'Other favorites' @(); synced = & $folder 3 'Mobile favorites' @() }; version = 1 }
            [IO.File]::WriteAllText("$data\Default\Bookmarks", (ConvertTo-Json $all -Depth 8))
        }
    }
}

Answer ([ordered]@{ removed = @($removed).Count; notes = @($notes) })
