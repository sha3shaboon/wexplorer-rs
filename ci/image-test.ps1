# CI only: the image tools on a fake offline Windows tree, and a small
# dual-boot ISO from IMAPI2. The full run (a real ISO installed in a VM) is
# the "ISO in a VM" workflow.
$ErrorActionPreference = 'Stop'
$failed = 0
function Check([string]$name, [bool]$ok, [string]$detail = '') {
    Write-Host ("{0} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail)
    if (-not $ok) { $script:failed++ }
}
$repo = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $repo 'target\release\wexplorer.exe'
$tmp = Join-Path $env:RUNNER_TEMP 'imagetest'
Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
$root = Join-Path $tmp 'offline'
New-Item -ItemType Directory -Force "$root\Windows\System32\config", "$root\Users\Default", "$root\Program Files" | Out-Null

# Hives as an offline image has them: built under HKCU, saved to files.
reg add "HKCU\WexFakeSoftware\Microsoft\Windows NT\CurrentVersion\Winlogon" /v Shell /d explorer.exe /f | Out-Null
reg save HKCU\WexFakeSoftware "$root\Windows\System32\config\SOFTWARE" /y | Out-Null
reg add HKCU\WexFakeUser\Software /f | Out-Null
reg save HKCU\WexFakeUser "$root\Users\Default\NTUSER.DAT" /y | Out-Null
reg delete HKCU\WexFakeSoftware /f | Out-Null
reg delete HKCU\WexFakeUser /f | Out-Null
$extra = Join-Path $tmp 'extra.txt'
'hello' | Out-File $extra

& (Join-Path $repo 'deploy\Add-Wexplorer.ps1') -WindowsRoot $root -Exe $exe -AddFiles @{ $extra = 'wexci\extra.txt' }

Check 'exe copied' (Test-Path "$root\Program Files\wexplorer\wexplorer.exe")
Check 'uninstall script copied' (Test-Path "$root\Program Files\wexplorer\uninstall-shell.ps1")
Check 'machine config' (Test-Path "$root\ProgramData\wexplorer\config.toml")
Check 'extra file' (Test-Path "$root\wexci\extra.txt")
reg load HKLM\WEXCHK_SW "$root\Windows\System32\config\SOFTWARE" | Out-Null
reg load HKLM\WEXCHK_DU "$root\Users\Default\NTUSER.DAT" | Out-Null
try {
    $shell = (Get-ItemProperty 'HKLM:\WEXCHK_SW\Microsoft\Windows NT\CurrentVersion\Winlogon').Shell
    Check 'Winlogon shell' ($shell -eq '"C:\Program Files\wexplorer\wexplorer.exe"') $shell
    $anim = (Get-ItemProperty 'HKLM:\WEXCHK_SW\Microsoft\Windows\CurrentVersion\Policies\System').EnableFirstLogonAnimation
    Check 'first logon animation off' ($anim -eq 0) "$anim"
    $cmd = (Get-ItemProperty 'HKLM:\WEXCHK_DU\Software\Classes\Folder\shell\open\command').'(default)'
    Check 'folder handler for new users' ($cmd -eq '"C:\Program Files\wexplorer\wexplorer.exe" --open "%1"') $cmd
    $de = (Get-ItemProperty 'HKLM:\WEXCHK_DU\Software\Classes\Directory\shell\open\command').DelegateExecute
    Check 'system folder handler hidden' ($de -eq '') "'$de'"
} finally {
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()
    reg unload HKLM\WEXCHK_SW | Out-Null
    reg unload HKLM\WEXCHK_DU | Out-Null
}

# A bootable ISO without the ADK, with this machine's own boot files.
$tree = Join-Path $tmp 'isotree'
New-Item -ItemType Directory -Force "$tree\boot", "$tree\efi\microsoft\boot", "$tree\sources\deep\er\still" | Out-Null
$bios = Get-ChildItem 'C:\Windows\Boot\DVD\PCAT\etfsboot.com' -ErrorAction SilentlyContinue | Select-Object -First 1
$efi = Get-ChildItem 'C:\Windows\Boot\DVD\EFI\en-US\efisys.bin' -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $bios -or -not $efi) {
    Write-Host 'no boot files on this machine: ISO check skipped'
} else {
    Copy-Item $bios.FullName "$tree\boot\etfsboot.com"
    Copy-Item $efi.FullName "$tree\efi\microsoft\boot\efisys.bin"
    Copy-Item $exe "$tree\sources\deep\er\still\wexplorer.exe"
    $iso = Join-Path $tmp 'test.iso'
    $t = Measure-Command {
        & (Join-Path $repo 'deploy\New-BootableIso.ps1') -Source $tree -OutIso $iso -Label WEXTEST -BiosBoot "$tree\boot\etfsboot.com" -EfiBoot "$tree\efi\microsoft\boot\efisys.bin"
    }
    Check 'ISO written' (Test-Path $iso) ("{0:n1} s" -f $t.TotalSeconds)
    # El Torito: the boot record (sector 17) points at the boot catalog.
    $bytes = [IO.File]::ReadAllBytes($iso)
    $br = 17 * 2048
    $sig = [Text.Encoding]::ASCII.GetString($bytes, $br + 7, 23)
    Check 'El Torito boot record' ($sig -eq 'EL TORITO SPECIFICATION') $sig
    $cat = [BitConverter]::ToUInt32($bytes, $br + 0x47) * 2048
    $platforms = @($bytes[$cat + 1])  # validation entry: the default entry's platform
    for ($e = $cat + 64; $e -lt $cat + 2048; $e += 32) {
        if ($bytes[$e] -eq 0x90 -or $bytes[$e] -eq 0x91) { $platforms += $bytes[$e + 1] }
    }
    $names = ($platforms | ForEach-Object { '0x{0:X2}' -f $_ }) -join ', '
    Check 'boots on BIOS and UEFI' (($platforms -contains 0) -and ($platforms -contains 0xEF)) "platforms $names"
    $m = Mount-DiskImage -ImagePath $iso -PassThru
    try {
        $d = ($m | Get-Volume).DriveLetter
        Check 'ISO readable, deep paths kept' (Test-Path "${d}:\sources\deep\er\still\wexplorer.exe")
        Check 'volume label' (($m | Get-Volume).FileSystemLabel -eq 'WEXTEST') ($m | Get-Volume).FileSystemLabel
    } finally {
        Dismount-DiskImage -ImagePath $iso | Out-Null
    }
}
if ($failed) { throw "$failed image tool checks failed" }
Write-Host 'image tools: all checks passed'
