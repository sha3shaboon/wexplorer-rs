<#
.SYNOPSIS
  Patch a Windows 11 installation ISO (any release) so the Windows it
  installs starts with wexplorer as the shell, with wexplorer's tools.

.DESCRIPTION
  Works with any Windows 11 (or 10) ISO from Microsoft, current or future,
  because it changes only what every release has in common:

  - The install image, whatever form the ISO has: sources\install.wim,
    install.esd (Media Creation Tool), or split install.swm parts. Each
    chosen edition is mounted with DISM and gets wexplorer through
    Add-Wexplorer.ps1. Setup, WinPE and the boot files are left as they
    are, so Secure Boot and the media's own boot chain keep working.
  - The boot entries of the new ISO are the source ISO's own: its El Torito
    boot catalog says which of the media's boot files it used (efisys.bin,
    the 2023-signed efisys_EX.bin, etfsboot.com...), and those are used
    again. ARM64 media (UEFI only) are handled the same way.
  - An ISO that was already patched can be patched again: the wexplorer in
    it is replaced by the new one.

  The new ISO is written with oscdimg (Windows ADK) when it is installed,
  else with Windows' own IMAPI2 (install.wim then goes on the ISO as
  install.swm parts under 4 GB, which Setup reads as one image).

  Needs an elevated PowerShell (DISM), Windows 10 or 11, and free space of
  about three times the ISO's size in -WorkDir. Double-click
  wexplorer-iso.cmd for the same with questions instead of parameters.

.PARAMETER SourceIso
  The Windows ISO, or a folder or drive holding its files (a mounted ISO,
  a USB stick made by the Media Creation Tool).

.PARAMETER OutIso
  The new ISO. Default: next to the source, named <source>-wexplorer.iso.

.PARAMETER Edition
  Which editions to patch, by name, wildcards allowed (e.g. '*Pro',
  'Windows 11 Home'). Index numbers differ between releases; names do not.
  Default: all.

.PARAMETER Index
  Which editions to patch, by index (see Get-WindowsImage).

.PARAMETER OnlySelected
  Leave the editions that are not patched out of the new ISO (smaller,
  faster).

.PARAMETER Exe
  wexplorer.exe (x64). Default: next to this script, then this
  repository's release build.

.PARAMETER ExeArm64
  wexplorer.exe built for ARM64, for ARM64 editions. Without it they get
  the x64 build, which Windows 11 on ARM runs under emulation.

.PARAMETER Unattend
  An answer file to put at the ISO's root as autounattend.xml (see the
  example next to this script).

.PARAMETER IsoTool
  auto (default: oscdimg if found, else IMAPI2), oscdimg or imapi.

.PARAMETER NoPrompt
  Boot straight into Setup on UEFI, without "Press any key to boot from CD
  or DVD". The machine then boots into Setup on every start while the ISO
  is attached.

.EXAMPLE
  .\Build-WexplorerIso.ps1 -SourceIso Win11_25H2_English_x64.iso

.EXAMPLE
  .\Build-WexplorerIso.ps1 -SourceIso E:\ -OutIso D:\Win11-Pro-wexplorer.iso -Edition '*Pro' -OnlySelected -Unattend .\autounattend.xml
#>
[CmdletBinding()]
param(
    [string]$SourceIso,
    [string]$OutIso,
    [string[]]$Edition,
    [int[]]$Index,
    [Alias('OnlyIndex')][switch]$OnlySelected,
    [string]$Exe,
    [string]$ExeArm64,
    [string]$Config,
    [string]$Unattend,
    [hashtable]$AddFiles = @{},
    [string]$WorkDir,
    [ValidateSet('auto', 'oscdimg', 'imapi')][string]$IsoTool = 'auto',
    [string]$Oscdimg,
    [string]$Label,
    [switch]$NoPrompt,
    [switch]$KeepFirstLogonAnimation,
    [switch]$NoFolderHandler,
    [switch]$KeepWorkDir,
    # Ask for what is missing (wexplorer-iso.cmd).
    [switch]$Interactive
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$t0 = Get-Date
function Step([string]$m) { Write-Host ("[{0,6:n0} s] {1}" -f ((Get-Date) - $t0).TotalSeconds, $m) }
function Find-First([string[]]$Paths) { $Paths | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1 }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run this from an elevated PowerShell (DISM needs it), or double-click wexplorer-iso.cmd.' }

$repo = Split-Path $PSScriptRoot -Parent
# Files from a downloaded zip carry the internet mark, and PowerShell would refuse to run the scripts.
Get-ChildItem -Recurse -File $PSScriptRoot, (Join-Path $repo 'scripts') -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue

if (-not $SourceIso -and $Interactive) {
    Add-Type -AssemblyName System.Windows.Forms
    $dlg = New-Object System.Windows.Forms.OpenFileDialog
    $dlg.Title = 'Choose the Windows ISO to patch with wexplorer'
    $dlg.Filter = 'Windows ISO (*.iso)|*.iso'
    if ($dlg.ShowDialog() -ne 'OK') { throw 'No ISO chosen.' }
    $SourceIso = $dlg.FileName
}
if (-not $SourceIso) { throw 'Pass -SourceIso <Windows ISO, or a folder or drive with its files>.' }
$SourceIso = (Resolve-Path $SourceIso).Path
$sourceIsFile = Test-Path $SourceIso -PathType Leaf
if (-not $OutIso) {
    $base = if ($sourceIsFile) { [IO.Path]::GetFileNameWithoutExtension($SourceIso) } else { 'Windows' }
    $dir = if ($sourceIsFile) { Split-Path $SourceIso -Parent } else { [Environment]::GetFolderPath('Desktop') }
    $OutIso = Join-Path $dir "$base-wexplorer.iso"
}
$OutIso = [IO.Path]::GetFullPath($OutIso)
if ($Unattend) { $Unattend = (Resolve-Path $Unattend).Path }
if (-not $Exe) { $Exe = Find-First @("$PSScriptRoot\wexplorer.exe", "$repo\wexplorer.exe", "$repo\target\release\wexplorer.exe") }
if (-not $Exe) { throw 'wexplorer.exe not found; pass -Exe <path>' }
$Exe = (Resolve-Path $Exe).Path
$version = try { (& $Exe --version 2>$null | Select-Object -First 1) } catch { $null }
if (-not $version) { $version = 'wexplorer (version unknown)' }

# Work space: three times the source, on the drive with the most room unless given.
$sourceSize = if ($sourceIsFile) { (Get-Item $SourceIso).Length } else { (Get-ChildItem -Recurse -File -Force $SourceIso | Measure-Object Length -Sum).Sum }
if (-not $WorkDir) {
    $best = Get-PSDrive -PSProvider FileSystem | Where-Object { $_.Free -and $_.Root -match '^[A-Z]:\\$' } | Sort-Object Free -Descending | Select-Object -First 1
    $WorkDir = Join-Path $best.Root 'wexplorer-iso-work'
}
$WorkDir = [IO.Path]::GetFullPath($WorkDir)
$free = (Get-PSDrive ($WorkDir.Substring(0, 1))).Free
if ($free -lt $sourceSize * 2.5) {
    throw ("{0:n1} GB free at {1}; about {2:n1} GB needed. Pass -WorkDir on a drive with more room." -f ($free / 1GB), $WorkDir, ($sourceSize * 3 / 1GB))
}

Step "$version -> $OutIso"
$isoDir = Join-Path $WorkDir 'iso'
$mountDir = Join-Path $WorkDir 'mount'
# A mount left by an earlier run that stopped half-way.
Get-WindowsImage -Mounted | Where-Object { $_.Path -like "$WorkDir*" } | ForEach-Object {
    Step "Discarding a mount left at $($_.Path)"
    Dismount-WindowsImage -Path $_.Path -Discard | Out-Null
}
if (Test-Path $WorkDir) { Remove-Item -Recurse -Force $WorkDir }
New-Item -ItemType Directory -Force -Path $isoDir, $mountDir | Out-Null

# --- 1. The source's files, and which boot images its ISO used ---------------
function Get-BootCatalog([string]$Iso) {
    # El Torito: the boot record (sector 17) points to the boot catalog; each
    # entry names a platform (0: BIOS, 0xEF: UEFI) and where its image starts.
    $fs = [IO.File]::OpenRead($Iso)
    try {
        $sector = New-Object byte[] 2048
        $fs.Position = 17 * 2048
        [void]$fs.Read($sector, 0, 2048)
        if ([Text.Encoding]::ASCII.GetString($sector, 7, 23) -ne 'EL TORITO SPECIFICATION') { return @() }
        $cat = New-Object byte[] 2048
        $fs.Position = [int64][BitConverter]::ToUInt32($sector, 0x47) * 2048
        [void]$fs.Read($cat, 0, 2048)
        $slots = New-Object System.Collections.ArrayList
        [void]$slots.Add(@(32, [int]$cat[1]))   # the default entry, after the validation entry
        $off = 64
        while ($off -lt 2048 -and ($cat[$off] -eq 0x90 -or $cat[$off] -eq 0x91)) {
            $platform = [int]$cat[$off + 1]
            $n = [BitConverter]::ToUInt16($cat, $off + 2)
            $off += 32
            for ($k = 0; $k -lt $n -and $off -lt 2048; $k++) {
                [void]$slots.Add(@($off, $platform))
                $off += 32
            }
        }
        foreach ($slot in $slots) {
            if ($cat[$slot[0]] -eq 0x88) {
                [pscustomobject]@{ Platform = $slot[1]; Lba = [BitConverter]::ToUInt32($cat, $slot[0] + 8) }
            }
        }
    } finally { $fs.Dispose() }
}

$catalog = @()
if ($sourceIsFile) {
    Step "Copying $SourceIso"
    $catalog = @(Get-BootCatalog $SourceIso)
    $img = Mount-DiskImage -ImagePath $SourceIso -PassThru
    try {
        $vol = $img | Get-Volume
        if (-not $Label) { $Label = $vol.FileSystemLabel }
        & robocopy.exe "$($vol.DriveLetter):\" $isoDir /E /NFL /NDL /NJH /NJS /NP /R:1 /W:1 | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "copying the ISO failed (robocopy $LASTEXITCODE)" }
    } finally {
        Dismount-DiskImage -ImagePath $SourceIso | Out-Null
    }
} else {
    Step "Copying $SourceIso"
    & robocopy.exe $SourceIso $isoDir /E /NFL /NDL /NJH /NJS /NP /R:1 /W:1 /XD 'System Volume Information' '$RECYCLE.BIN' | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "copying the files failed (robocopy $LASTEXITCODE)" }
}
Get-ChildItem -Recurse -File $isoDir | Where-Object IsReadOnly | ForEach-Object { $_.IsReadOnly = $false }
if (-not $Label) { $Label = 'WEXPLORER' }

# --- 2. The install image, as one install.wim --------------------------------
$sources = Join-Path $isoDir 'sources'
$wim = Join-Path $sources 'install.wim'
$esd = Join-Path $sources 'install.esd'
$swm = Join-Path $sources 'install.swm'
if (Test-Path $wim) {
    $from = $null
} elseif (Test-Path $esd) {
    $from = @{ SourceImagePath = $esd }
    Step 'install.esd: converting to install.wim (this is the slow part)'
} elseif (Test-Path $swm) {
    $from = @{ SourceImagePath = $swm; SplitImageFilePattern = (Join-Path $sources 'install*.swm') }
    Step 'install.swm parts: joining them into install.wim'
} else {
    throw 'This is not Windows installation media: no sources\install.wim, install.esd or install.swm.'
}
$all = if ($from) { Get-WindowsImage -ImagePath $from.SourceImagePath } else { Get-WindowsImage -ImagePath $wim }

function Test-Chosen($image) {
    if (-not $Edition -and -not $Index) { return $true }
    if ($Index -and $image.ImageIndex -in $Index) { return $true }
    foreach ($pattern in $Edition) { if ($image.ImageName -like $pattern) { return $true } }
    $false
}
$chosen = @($all | Where-Object { Test-Chosen $_ })
if ($Interactive -and -not $Edition -and -not $Index -and $all.Count -gt 1) {
    Write-Host ''
    $all | ForEach-Object { Write-Host ("  {0,2}  {1}" -f $_.ImageIndex, $_.ImageName) }
    $answer = Read-Host 'Editions to patch (numbers separated by commas; Enter: all)'
    if ($answer.Trim()) {
        $Index = $answer -split '[,\s]+' | Where-Object { $_ } | ForEach-Object { [int]$_ }
        $chosen = @($all | Where-Object { $_.ImageIndex -in $Index })
        $OnlySelected = (Read-Host 'Leave the other editions out of the new ISO? (y/N)') -match '^[yY]'
    }
}
if (-not $chosen) { throw "No edition matches. On this ISO: $(($all | ForEach-Object { "$($_.ImageIndex) $($_.ImageName)" }) -join '; ')" }

if ($from -or $OnlySelected) {
    # Export what goes on the new ISO into a fresh install.wim (also drops the
    # space that deleted files leave in a WIM).
    $fresh = Join-Path $WorkDir 'install.wim'
    $keep = if ($OnlySelected) { $chosen } else { $all }
    $src = if ($from) { $from } else { @{ SourceImagePath = $wim } }
    foreach ($i in $keep) {
        Export-WindowsImage @src -SourceIndex $i.ImageIndex -DestinationImagePath $fresh -CompressionType max | Out-Null
    }
    Remove-Item -Force (Join-Path $sources 'install*.swm'), $esd, $wim -ErrorAction SilentlyContinue
    Move-Item -Force $fresh $wim
    $names = $chosen.ImageName
    $all = Get-WindowsImage -ImagePath $wim
    $chosen = @($all | Where-Object { $_.ImageName -in $names })
}

# --- 3. wexplorer into each chosen edition --------------------------------------
function Get-Architecture([string]$Root, $Info) {
    # The image's own ntdll.dll says what it runs on; the WIM's metadata
    # (absent from images that were not captured from Windows) is the fallback.
    $ntdll = Join-Path $Root 'Windows\System32\ntdll.dll'
    if (Test-Path $ntdll) {
        $fs = [IO.File]::OpenRead($ntdll)
        try {
            $head = New-Object byte[] 4096
            [void]$fs.Read($head, 0, $head.Length)
            $pe = [BitConverter]::ToInt32($head, 0x3C)
            if ($pe -gt 0 -and $pe -lt 4090) {
                switch ([BitConverter]::ToUInt16($head, $pe + 4)) {
                    0x8664 { return 'x64' } 0xAA64 { return 'arm64' } 0x014C { return 'x86' } 0x01C4 { return 'arm' }
                }
            }
        } finally { $fs.Dispose() }
    }
    if ($Info.Version -and ([version]$Info.Version).Major -gt 0) {
        switch ([int]$Info.Architecture) { 0 { return 'x86' } 5 { return 'arm' } 9 { return 'x64' } 12 { return 'arm64' } }
    }
    'unknown'
}

$add = @{ WindowsRoot = $mountDir; AddFiles = $AddFiles; KeepFirstLogonAnimation = $KeepFirstLogonAnimation; NoFolderHandler = $NoFolderHandler; Version = $version }
if ($Config) { $add.Config = (Resolve-Path $Config).Path }
$setupExe = Find-First @((Join-Path (Split-Path $Exe -Parent) 'wexplorer-setup.exe'), "$PSScriptRoot\wexplorer-setup.exe", "$repo\target\release\wexplorer-setup.exe")
if ($setupExe) { $add.Setup = $setupExe }
$report = @()
foreach ($i in $chosen) {
    $info = Get-WindowsImage -ImagePath $wim -Index $i.ImageIndex
    # Images not captured from a real Windows say 0.0.0.0.
    $build = if ($info.Version -and ([version]$info.Version).Major -gt 0) { [version]$info.Version } else { $null }
    Step "Edition $($i.ImageIndex): $($i.ImageName)$(if ($build) { " ($build)" }): mounting"
    Mount-WindowsImage -ImagePath $wim -Index $i.ImageIndex -Path $mountDir | Out-Null
    $ok = $false
    $arch = 'unknown'
    try {
        $arch = Get-Architecture $mountDir $info
        if ($arch -eq 'x86' -or $arch -eq 'arm') {
            Write-Warning "$arch edition: wexplorer needs 64-bit Windows; it is left as it is."
        } else {
            if ($build -and $build.Build -lt 22000) { Write-Warning 'This is Windows 10: wexplorer is made for Windows 11 and is untested here.' }
            if ($arch -eq 'unknown') { Write-Warning 'Could not tell the architecture; adding the x64 wexplorer.' }
            $add.Exe = $Exe
            if ($arch -eq 'arm64') {
                if ($ExeArm64) { $add.Exe = (Resolve-Path $ExeArm64).Path }
                else { Write-Warning 'ARM64 edition: it gets the x64 wexplorer, which runs under emulation (pass -ExeArm64 for a native one).' }
            }
            & (Join-Path $PSScriptRoot 'Add-Wexplorer.ps1') @add
            $ok = $true
        }
    } finally {
        Step "  $arch$(if ($ok) { ': saving' } else { ': discarding' })"
        if ($ok) { Dismount-WindowsImage -Path $mountDir -Save | Out-Null } else { Dismount-WindowsImage -Path $mountDir -Discard | Out-Null }
    }
    if ($ok) { $report += "$($i.ImageIndex) $($i.ImageName) ($arch$(if ($build) { ", $build" }))" }
}
if (-not $report) { throw 'No edition could be patched.' }

# --- 4. The answer file ---------------------------------------------------------
if (-not $Unattend -and $Interactive) {
    $example = Join-Path $PSScriptRoot 'autounattend.xml'
    if ((Test-Path $example) -and ((Read-Host 'Add the example answer file (skips the online-account and privacy screens)? (Y/n)') -notmatch '^[nN]')) {
        $Unattend = $example
    }
}
if ($Unattend) {
    Copy-Item -Force $Unattend (Join-Path $isoDir 'autounattend.xml')
    Step 'Added autounattend.xml'
}

# --- 5. The new ISO -----------------------------------------------------------------
# Boot images: the files the source ISO's boot catalog points at, else the usual ones.
$candidates = @(Get-ChildItem -File -Recurse (Join-Path $isoDir 'boot'), (Join-Path $isoDir 'efi') -Include *.bin, *.com -ErrorAction SilentlyContinue)
$sha = [Security.Cryptography.SHA256]::Create()
function Find-BootFile([int]$Platform, [string[]]$Defaults) {
    # The media's file whose bytes are the boot image the source ISO's entry
    # points at (whole files: efisys.bin and efisys_noprompt.bin start alike).
    foreach ($e in @($catalog | Where-Object Platform -eq $Platform)) {
        $fs = [IO.File]::OpenRead($SourceIso)
        try {
            foreach ($c in $candidates) {
                $file = [IO.File]::ReadAllBytes($c.FullName)
                $onIso = New-Object byte[] $file.Length
                $fs.Position = [int64]$e.Lba * 2048
                if ($fs.Read($onIso, 0, $onIso.Length) -ne $onIso.Length) { continue }
                if ([BitConverter]::ToString($sha.ComputeHash($file)) -eq [BitConverter]::ToString($sha.ComputeHash($onIso))) { return $c.FullName }
            }
        } finally { $fs.Dispose() }
    }
    Find-First ($Defaults | ForEach-Object { Join-Path $isoDir $_ })
}
$bios = Find-BootFile 0 @('boot\etfsboot.com')
$efi = Find-BootFile 0xEF @('efi\microsoft\boot\efisys.bin')
if ($efi -and $NoPrompt) {
    $np = Join-Path (Split-Path $efi -Parent) ((Split-Path $efi -Leaf) -replace '^efisys', 'efisys_noprompt')
    if (Test-Path $np) { $efi = $np } else { Write-Warning "no no-prompt variant of $(Split-Path $efi -Leaf); keeping the prompt" }
}
if (-not $efi -and -not $bios) { throw 'No boot files on the media (boot\etfsboot.com, efi\microsoft\boot\efisys*.bin).' }
Step ("Boot: {0}" -f ((@($bios, $efi) | Where-Object { $_ } | ForEach-Object { $_.Substring($isoDir.Length + 1) }) -join ' + '))

if (-not $Oscdimg) {
    $kits = @(${env:ProgramFiles(x86)}, $env:ProgramFiles) | Where-Object { $_ } | ForEach-Object {
        Join-Path $_ 'Windows Kits\10\Assessment and Deployment Kit\Deployment Tools\amd64\Oscdimg\oscdimg.exe'
    }
    $Oscdimg = Find-First (@((Get-Command oscdimg.exe -ErrorAction SilentlyContinue).Source) + $kits)
}
if ($IsoTool -eq 'auto') { $IsoTool = if ($Oscdimg) { 'oscdimg' } else { 'imapi' } }
if (Test-Path $OutIso) { Remove-Item -Force $OutIso }
New-Item -ItemType Directory -Force -Path (Split-Path $OutIso -Parent) | Out-Null

if ($IsoTool -eq 'oscdimg') {
    if (-not $Oscdimg) { throw 'oscdimg.exe not found (Windows ADK Deployment Tools); pass -Oscdimg or use -IsoTool imapi' }
    Step "Writing the ISO with oscdimg"
    $boot = @()
    if ($bios) { $boot += "p0,e,b$bios" }
    if ($efi) { $boot += "pEF,e,b$efi" }
    & $Oscdimg -m -o -u2 -udfver102 "-l$Label" "-bootdata:$($boot.Count)#$($boot -join '#')" $isoDir $OutIso
    if ($LASTEXITCODE -ne 0) { throw "oscdimg failed ($LASTEXITCODE)" }
} else {
    if ((Get-Item $wim).Length -ge 4GB - 1MB) {
        Step 'Splitting install.wim into parts under 4 GB'
        Split-WindowsImage -ImagePath $wim -SplitImagePath $swm -FileSize 3800 -CheckIntegrity | Out-Null
        Remove-Item -Force $wim
    }
    Step 'Writing the ISO with IMAPI2'
    $iso = @{ Source = $isoDir; OutIso = $OutIso; Label = $Label }
    if ($bios) { $iso.BiosBoot = $bios }
    if ($efi) { $iso.EfiBoot = $efi }
    & (Join-Path $PSScriptRoot 'New-BootableIso.ps1') @iso
}

if (-not $KeepWorkDir) { Remove-Item -Recurse -Force $WorkDir -ErrorAction SilentlyContinue }
Step ("Done: {0} ({1:n2} GB)" -f $OutIso, ((Get-Item $OutIso).Length / 1GB))
$report | ForEach-Object { Write-Host "  wexplorer added to $_" }
