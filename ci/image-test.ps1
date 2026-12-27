# CI only: the image tools end to end, on generated media.
#  1. Add-Wexplorer.ps1 on a fake offline Windows tree.
#  2. A small dual-boot ISO from IMAPI2 (no ADK).
#  3. Build-WexplorerIso.ps1 on generated Windows-like ISOs: install.wim with
#     editions picked by name, install.esd, split install.swm (under Windows
#     PowerShell 5.1), an ISO it already patched, and the source ISO's own boot
#     images reused.
#  4. A 5.6 GB ISO from IMAPI2 holding one 5.6 GB file (install.wim is over 4 GB).
param([switch]$SkipLarge)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$failed = 0
function Check([string]$name, [bool]$ok, [string]$detail = '') {
    Write-Host ("{0} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail)
    if (-not $ok) { $script:failed++ }
}
$repo = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $repo 'target\release\wexplorer.exe'
$tmp = Join-Path $env:RUNNER_TEMP 'imagetest'
Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $tmp | Out-Null
$target = '"C:\Program Files\wexplorer\wexplorer.exe"'
$sysBios = 'C:\Windows\Boot\DVD\PCAT\etfsboot.com'
$sysEfi = 'C:\Windows\Boot\DVD\EFI\en-US\efisys.bin'
$sysEfiNp = 'C:\Windows\Boot\DVD\EFI\en-US\efisys_noprompt.bin'

function New-FakeWindows([string]$Root, [string]$Tag) {
    # What the tools touch in a Windows tree: the SOFTWARE and Default user
    # hives (built under HKCU and saved as files) and ntdll.dll.
    New-Item -ItemType Directory -Force "$Root\Windows\System32\config", "$Root\Users\Default", "$Root\Program Files" | Out-Null
    reg add "HKCU\WexFake$Tag\Microsoft\Windows NT\CurrentVersion\Winlogon" /v Shell /d explorer.exe /f | Out-Null
    reg save "HKCU\WexFake$Tag" "$Root\Windows\System32\config\SOFTWARE" /y | Out-Null
    reg add "HKCU\WexFakeU$Tag\Software" /f | Out-Null
    reg save "HKCU\WexFakeU$Tag" "$Root\Users\Default\NTUSER.DAT" /y | Out-Null
    reg delete "HKCU\WexFake$Tag" /f | Out-Null
    reg delete "HKCU\WexFakeU$Tag" /f | Out-Null
    Copy-Item C:\Windows\System32\ntdll.dll "$Root\Windows\System32\ntdll.dll"
    Set-Content "$Root\Windows\edition.txt" $Tag
}

function Test-Offline([string]$Root, [string]$Name, [switch]$Expect) {
    # The changes Add-Wexplorer.ps1 makes, read from an offline tree.
    $exeThere = Test-Path "$Root\Program Files\wexplorer\wexplorer.exe"
    if (-not $Expect) {
        Check "$Name left as it is" (-not $exeThere)
        return
    }
    Check "$Name exe copied" $exeThere
    Check "$Name scripts copied" (Test-Path "$Root\Program Files\wexplorer\scripts\uninstall-shell.ps1")
    $ver = Get-Content "$Root\Program Files\wexplorer\VERSION.txt" -ErrorAction SilentlyContinue | Select-Object -First 1
    Check "$Name VERSION.txt" ($ver -like 'wexplorer *') "$ver"
    Check "$Name machine config" (Test-Path "$Root\ProgramData\wexplorer\config.toml")
    foreach ($f in 'wex-search.exe', 'wex-downloads.exe', 'wex-lock.exe', 'wex_credprov.dll') {
        Check "$Name $f copied" (Test-Path "$Root\Program Files\wexplorer\$f")
    }
    # Services need a running Windows: the setup finishes on first boot.
    $complete = Get-Content -Raw "$Root\Windows\Setup\Scripts\SetupComplete.cmd" -ErrorAction SilentlyContinue
    Check "$Name first boot finishes the install" ($complete -match 'wexplorer-setup\.exe" --elevated-install') "$complete"
    Check "$Name first boot step once" (([regex]::Matches("$complete", 'rem wexplorer: finish installing')).Count -eq 1)
    reg load HKLM\WEXCHK_SW "$Root\Windows\System32\config\SOFTWARE" | Out-Null
    reg load HKLM\WEXCHK_DU "$Root\Users\Default\NTUSER.DAT" | Out-Null
    try {
        $shell = (Get-ItemProperty 'HKLM:\WEXCHK_SW\Microsoft\Windows NT\CurrentVersion\Winlogon').Shell
        Check "$Name Winlogon shell" ($shell -eq $target) $shell
        $anim = (Get-ItemProperty 'HKLM:\WEXCHK_SW\Microsoft\Windows\CurrentVersion\Policies\System').EnableFirstLogonAnimation
        Check "$Name first logon animation off" ($anim -eq 0) "$anim"
        $edge = (Get-ItemProperty 'HKLM:\WEXCHK_SW\Policies\Microsoft\Windows\EdgeUI' -ErrorAction SilentlyContinue).AllowEdgeSwipe
        Check "$Name edge swipes to wexplorer" ($edge -eq 0) "$edge"
        $dbg = (Get-ItemProperty 'HKLM:\WEXCHK_SW\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe' -ErrorAction SilentlyContinue).Debugger
        Check "$Name Task Manager replaced" (($dbg -eq '"C:\Program Files\wexplorer\wex-taskmgr.exe"') -and (Test-Path "$Root\Program Files\wexplorer\wex-taskmgr.exe")) "$dbg"
        $u = Get-ItemProperty 'HKLM:\WEXCHK_SW\Microsoft\Windows\CurrentVersion\Uninstall\wexplorer' -ErrorAction SilentlyContinue
        Check "$Name Settings > Apps entry" ($u -and $u.DisplayName -eq 'wexplorer' -and $u.UninstallString) "$($u.DisplayVersion) $($u.UninstallString)"
        $cmd = (Get-ItemProperty 'HKLM:\WEXCHK_DU\Software\Classes\Folder\shell\open\command').'(default)'
        Check "$Name folder handler for new users" ($cmd -eq "$target --open `"%1`"") $cmd
        $de = (Get-ItemProperty 'HKLM:\WEXCHK_DU\Software\Classes\Directory\shell\open\command').DelegateExecute
        Check "$Name system folder handler hidden" ($de -eq '') "'$de'"
    } finally {
        [GC]::Collect(); [GC]::WaitForPendingFinalizers()
        reg unload HKLM\WEXCHK_SW | Out-Null
        reg unload HKLM\WEXCHK_DU | Out-Null
    }
}

function Get-BootImages([string]$Iso) {
    # El Torito: platform and first bytes of each boot entry's image.
    $fs = [IO.File]::OpenRead($Iso)
    try {
        $s = New-Object byte[] 2048
        $fs.Position = 17 * 2048; [void]$fs.Read($s, 0, 2048)
        if ([Text.Encoding]::ASCII.GetString($s, 7, 23) -ne 'EL TORITO SPECIFICATION') { return @() }
        $cat = New-Object byte[] 2048
        $fs.Position = [int64][BitConverter]::ToUInt32($s, 0x47) * 2048; [void]$fs.Read($cat, 0, 2048)
        $entries = @(@{ Off = 32; Platform = [int]$cat[1] })
        $off = 64
        while ($off -lt 2048 -and ($cat[$off] -eq 0x90 -or $cat[$off] -eq 0x91)) {
            $p = [int]$cat[$off + 1]; $n = [BitConverter]::ToUInt16($cat, $off + 2); $off += 32
            for ($k = 0; $k -lt $n; $k++) { $entries += @{ Off = $off; Platform = $p }; $off += 32 }
        }
        foreach ($e in $entries) {
            if ($cat[$e.Off] -ne 0x88) { continue }
            $fs.Position = [int64][BitConverter]::ToUInt32($cat, $e.Off + 8) * 2048
            $b = New-Object byte[] 65536
            [void]$fs.Read($b, 0, $b.Length)
            [pscustomobject]@{ Platform = $e.Platform; Bytes = $b }
        }
    } finally { $fs.Dispose() }
}
function Test-SameStart([byte[]]$OnIso, [string]$File) {
    $f = [IO.File]::ReadAllBytes($File)
    $n = [Math]::Min($f.Length, $OnIso.Length)
    for ($i = 0; $i -lt $n; $i++) { if ($f[$i] -ne $OnIso[$i]) { return $false } }
    $true
}

# --- 1. Add-Wexplorer.ps1 on an offline tree -------------------------------------
$root = Join-Path $tmp 'offline'
New-FakeWindows $root 'Offline'
$extra = Join-Path $tmp 'extra.txt'
'hello' | Out-File $extra
& (Join-Path $repo 'deploy\Add-Wexplorer.ps1') -WindowsRoot $root -Exe $exe -AddFiles @{ $extra = 'wexci\extra.txt' }
Test-Offline $root 'offline tree:' -Expect
Check 'offline tree: extra file' (Test-Path "$root\wexci\extra.txt")

$haveBoot = (Test-Path $sysBios) -and (Test-Path $sysEfi)
if (-not $haveBoot) {
    Write-Host 'no DVD boot files on this machine: ISO checks skipped'
} else {
    # --- 2. A small dual-boot ISO ------------------------------------------------
    $tree = Join-Path $tmp 'isotree'
    New-Item -ItemType Directory -Force "$tree\boot", "$tree\efi\microsoft\boot", "$tree\sources\deep\er\still" | Out-Null
    Copy-Item $sysBios "$tree\boot\etfsboot.com"
    Copy-Item $sysEfi "$tree\efi\microsoft\boot\efisys.bin"
    Copy-Item $exe "$tree\sources\deep\er\still\wexplorer.exe"
    $iso = Join-Path $tmp 'test.iso'
    $t = Measure-Command {
        & (Join-Path $repo 'deploy\New-BootableIso.ps1') -Source $tree -OutIso $iso -Label WEXTEST -BiosBoot "$tree\boot\etfsboot.com" -EfiBoot "$tree\efi\microsoft\boot\efisys.bin"
    }
    Check 'ISO written' (Test-Path $iso) ("{0:n1} s" -f $t.TotalSeconds)
    $boot = @(Get-BootImages $iso)
    Check 'boots on BIOS and UEFI' ((@($boot.Platform) -contains 0) -and (@($boot.Platform) -contains 0xEF)) ("platforms " + (($boot | ForEach-Object { '0x{0:X2}' -f $_.Platform }) -join ', '))
    $m = Mount-DiskImage -ImagePath $iso -PassThru
    try {
        $d = ($m | Get-Volume).DriveLetter
        # A fresh mount can take a moment before its files can be read.
        $deep = "${d}:\sources\deep\er\still\wexplorer.exe"
        for ($i = 0; $i -lt 20 -and -not (Test-Path $deep); $i++) { Start-Sleep -Milliseconds 500 }
        Check 'ISO readable, deep paths kept' (Test-Path $deep) "drive $d"
        Check 'volume label' (($m | Get-Volume).FileSystemLabel -eq 'WEXTEST') ($m | Get-Volume).FileSystemLabel
    } finally {
        Dismount-DiskImage -ImagePath $iso | Out-Null
    }

    # --- 3. The ISO patcher on generated Windows-like media ----------------------
    $pro = Join-Path $tmp 'fake-pro'; New-FakeWindows $pro 'Pro'
    $home_ = Join-Path $tmp 'fake-home'; New-FakeWindows $home_ 'Home'
    # Incompressible padding, so the image can be split into several parts.
    $rnd = New-Object Random 7
    foreach ($k in 1..3) { $b = New-Object byte[] (1536KB); $rnd.NextBytes($b); [IO.File]::WriteAllBytes("$pro\Windows\pad$k.bin", $b) }
    $srcWim = Join-Path $tmp 'install.wim'
    New-WindowsImage -CapturePath $home_ -ImagePath $srcWim -Name 'Windows 11 Home' | Out-Null
    Add-WindowsImage -CapturePath $pro -ImagePath $srcWim -Name 'Windows 11 Pro' | Out-Null

    function New-SourceIso([string]$Name, [string]$Kind, [string]$EfiFile) {
        $t = Join-Path $tmp "src-$Name"
        New-Item -ItemType Directory -Force "$t\boot", "$t\efi\microsoft\boot", "$t\sources" | Out-Null
        Copy-Item $sysBios "$t\boot\etfsboot.com"
        Copy-Item $sysEfi "$t\efi\microsoft\boot\efisys.bin"
        if (Test-Path $sysEfiNp) { Copy-Item $sysEfiNp "$t\efi\microsoft\boot\efisys_noprompt.bin" }
        Set-Content "$t\setup.txt" 'setup stays as it is'
        switch ($Kind) {
            'wim' { Copy-Item $srcWim "$t\sources\install.wim" }
            'esd' {
                # (Export-WindowsImage has no ESD compression; dism.exe does.)
                foreach ($i in 1, 2) {
                    & dism.exe /English /Export-Image "/SourceImageFile:$srcWim" "/SourceIndex:$i" "/DestinationImageFile:$t\sources\install.esd" /Compress:recovery | Out-Null
                    if ($LASTEXITCODE -ne 0) { throw "dism /Export-Image to ESD failed ($LASTEXITCODE)" }
                }
            }
            'swm' { Split-WindowsImage -ImagePath $srcWim -SplitImagePath "$t\sources\install.swm" -FileSize 2 | Out-Null }
        }
        $out = Join-Path $tmp "src-$Name.iso"
        & (Join-Path $repo 'deploy\New-BootableIso.ps1') -Source $t -OutIso $out -Label ("SRC_$Name".ToUpper()) -BiosBoot "$t\boot\etfsboot.com" -EfiBoot "$t\efi\microsoft\boot\$EfiFile" | Out-Null
        $out
    }

    function Test-Patched([string]$Iso, [string]$Name, [string[]]$Editions, [string[]]$Patched, [string]$EfiFile) {
        Check "$Name ISO written" (Test-Path $Iso)
        if (-not (Test-Path $Iso)) { return }
        $boot = @(Get-BootImages $Iso)
        $efiImg = $boot | Where-Object Platform -eq 0xEF | Select-Object -First 1
        $biosImg = $boot | Where-Object Platform -eq 0 | Select-Object -First 1
        Check "$Name BIOS boot image is the media's" ($biosImg -and (Test-SameStart $biosImg.Bytes $sysBios))
        Check "$Name UEFI boot image is the source's ($EfiFile)" ($efiImg -and (Test-SameStart $efiImg.Bytes $EfiFile))
        $m = Mount-DiskImage -ImagePath $Iso -PassThru
        $mnt = Join-Path $tmp "mnt-$Name"
        try {
            $d = ($m | Get-Volume).DriveLetter
            Check "$Name other files kept" (Test-Path "${d}:\setup.txt")
            Check "$Name answer file" (Test-Path "${d}:\autounattend.xml")
            $img = Get-ChildItem "${d}:\sources\install.wim", "${d}:\sources\install.swm" -ErrorAction SilentlyContinue | Select-Object -First 1
            Check "$Name install image" ([bool]$img) "$($img.Name)"
            if (-not $img) { return }
            $split = @{}
            if ($img.Extension -eq '.swm') { $split.SplitImageFilePattern = "${d}:\sources\install*.swm" }
            $images = @(Get-WindowsImage -ImagePath $img.FullName)
            $names = @($images.ImageName)
            Check "$Name editions" ((($names | Sort-Object) -join ',') -eq (($Editions | Sort-Object) -join ',')) ($names -join ', ')
            foreach ($i in $images) {
                New-Item -ItemType Directory -Force $mnt | Out-Null
                Mount-WindowsImage -ImagePath $img.FullName -Index $i.ImageIndex -Path $mnt -ReadOnly @split | Out-Null
                try {
                    Test-Offline $mnt "$Name [$($i.ImageName)]" -Expect:($i.ImageName -in $Patched)
                } finally {
                    Dismount-WindowsImage -Path $mnt -Discard | Out-Null
                }
            }
        } finally {
            Dismount-DiskImage -ImagePath $Iso | Out-Null
        }
    }

    $build = Join-Path $repo 'deploy\Build-WexplorerIso.ps1'
    $unattend = Join-Path $repo 'deploy\autounattend.xml'
    $work = Join-Path $tmp 'work'

    # install.wim, one edition chosen by name, the others left out.
    $src = New-SourceIso 'wim' 'wim' 'efisys.bin'
    $out1 = Join-Path $tmp 'out-wim.iso'
    & $build -SourceIso $src -OutIso $out1 -Edition '*Pro' -OnlySelected -Unattend $unattend -Exe $exe -IsoTool imapi -WorkDir $work
    Test-Patched $out1 'wim' @('Windows 11 Pro') @('Windows 11 Pro') $sysEfi

    # An ISO this tool already made, patched again: wexplorer is replaced.
    $out1b = Join-Path $tmp 'out-again.iso'
    & $build -SourceIso $out1 -OutIso $out1b -Unattend $unattend -Exe $exe -IsoTool imapi -WorkDir $work
    Test-Patched $out1b 'again' @('Windows 11 Pro') @('Windows 11 Pro') $sysEfi

    # install.esd (Media Creation Tool media), chosen by index, all kept; the
    # source boots without the key prompt, and so does the new ISO.
    $efiName = if (Test-Path $sysEfiNp) { 'efisys_noprompt.bin' } else { 'efisys.bin' }
    $efiFile = if (Test-Path $sysEfiNp) { $sysEfiNp } else { $sysEfi }
    $src = New-SourceIso 'esd' 'esd' $efiName
    $out2 = Join-Path $tmp 'out-esd.iso'
    & $build -SourceIso $src -OutIso $out2 -Index 1 -Unattend $unattend -Exe $exe -IsoTool imapi -WorkDir $work
    Test-Patched $out2 'esd' @('Windows 11 Home', 'Windows 11 Pro') @('Windows 11 Home') $efiFile

    # Split install.swm, from Windows PowerShell 5.1 (what a stock Windows has).
    $src = New-SourceIso 'swm' 'swm' 'efisys.bin'
    $parts = @(Get-ChildItem "$tmp\src-swm\sources\install*.swm").Count
    Check 'swm source has several parts' ($parts -gt 1) "$parts parts"
    $out3 = Join-Path $tmp 'out-swm.iso'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $build -SourceIso $src -OutIso $out3 -Unattend $unattend -Exe $exe -IsoTool imapi -WorkDir $work
    Check 'Windows PowerShell 5.1 run' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
    Test-Patched $out3 'swm' @('Windows 11 Home', 'Windows 11 Pro') @('Windows 11 Home', 'Windows 11 Pro') $sysEfi

    # --- 4. A full-size ISO from IMAPI2 --------------------------------------------
    if (-not $SkipLarge) {
        $big = Join-Path $tmp 'bigtree'
        New-Item -ItemType Directory -Force "$big\boot", "$big\efi\microsoft\boot", "$big\sources" | Out-Null
        Copy-Item $sysBios "$big\boot\etfsboot.com"
        Copy-Item $sysEfi "$big\efi\microsoft\boot\efisys.bin"
        # One file over 4 GB, as install.wim is on current media.
        fsutil file createnew "$big\sources\install.wim" 5600000000 | Out-Null
        $bigIso = Join-Path $tmp 'big.iso'
        $t = Measure-Command {
            & (Join-Path $repo 'deploy\New-BootableIso.ps1') -Source $big -OutIso $bigIso -Label BIG -BiosBoot "$big\boot\etfsboot.com" -EfiBoot "$big\efi\microsoft\boot\efisys.bin"
        }
        $len = if (Test-Path $bigIso) { (Get-Item $bigIso).Length } else { 0 }
        Check '5.6 GB ISO from IMAPI2' ($len -gt 5600000000) ("{0:n2} GB in {1:n0} s" -f ($len / 1GB), $t.TotalSeconds)
        if ($len) {
            $m = Mount-DiskImage -ImagePath $bigIso -PassThru
            try {
                $d = ($m | Get-Volume).DriveLetter
                Check '5.6 GB ISO readable, 5.6 GB file whole' ((Get-Item "${d}:\sources\install.wim").Length -eq 5600000000)
            } finally { Dismount-DiskImage -ImagePath $bigIso | Out-Null }
        }
        Remove-Item -Recurse -Force $big, $bigIso -ErrorAction SilentlyContinue
    }
}
if ($failed) { throw "$failed image tool checks failed" }
Write-Host 'image tools: all checks passed'
