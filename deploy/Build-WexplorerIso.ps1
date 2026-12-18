<#
.SYNOPSIS
  Make a Windows installation ISO whose Windows starts with wexplorer as the
  shell, from an official Windows 10/11 ISO.

.DESCRIPTION
  1. Copies the source ISO's files to a work folder.
  2. For each chosen edition in sources\install.wim (or install.esd), mounts
     it with DISM and runs Add-Wexplorer.ps1 on it.
  3. Optionally adds an answer file (autounattend.xml) at the root.
  4. Writes a new ISO that boots on UEFI and legacy BIOS: with oscdimg from
     the Windows ADK when it is installed, else with Windows' own IMAPI2
     (install.wim is then split into install.swm parts under 4 GB, which
     Windows Setup reads as one image).

  Needs an elevated PowerShell (DISM), and free space of about three times
  the ISO's size in -WorkDir.

.PARAMETER SourceIso
  The Windows ISO to start from (e.g. from microsoft.com/software-download).

.PARAMETER OutIso
  Where to write the new ISO.

.PARAMETER Index
  Which editions to change (see Get-WindowsImage). Default: all. Editions
  left out are removed from the new ISO when -OnlyIndex is set.

.PARAMETER Unattend
  An answer file to put at the ISO's root as autounattend.xml (see
  autounattend.xml next to this script).

.PARAMETER IsoTool
  auto (default: oscdimg if found, else IMAPI2), oscdimg or imapi.

.PARAMETER NoPrompt
  Boot straight into Setup on UEFI, without "Press any key to boot from CD
  or DVD" (uses efisys_noprompt.bin). Careful: the machine then boots into
  Setup again on every start while the ISO is attached.

.EXAMPLE
  .\Build-WexplorerIso.ps1 -SourceIso Win11_24H2_English_x64.iso -OutIso Win11-wexplorer.iso
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$SourceIso,
    [Parameter(Mandatory)][string]$OutIso,
    [string]$Exe,
    [string]$Config,
    [int[]]$Index,
    [switch]$OnlyIndex,
    [string]$Unattend,
    [hashtable]$AddFiles = @{},
    [string]$WorkDir = (Join-Path ([IO.Path]::GetTempPath()) 'wexplorer-iso'),
    [ValidateSet('auto', 'oscdimg', 'imapi')][string]$IsoTool = 'auto',
    [string]$Oscdimg,
    [string]$Label,
    [switch]$NoPrompt,
    [switch]$KeepFirstLogonAnimation,
    [switch]$NoFolderHandler,
    [switch]$KeepWorkDir
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$t0 = Get-Date
function Step([string]$m) { Write-Host ("[{0,6:n0} s] {1}" -f ((Get-Date) - $t0).TotalSeconds, $m) }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run this from an elevated PowerShell (DISM needs it).' }
$SourceIso = (Resolve-Path $SourceIso).Path
$OutIso = [IO.Path]::GetFullPath($OutIso)
if ($Unattend) { $Unattend = (Resolve-Path $Unattend).Path }

$isoDir = Join-Path $WorkDir 'iso'
$mountDir = Join-Path $WorkDir 'mount'
if (Test-Path $WorkDir) {
    # A mount left from an earlier run that failed half-way.
    Get-WindowsImage -Mounted | Where-Object { $_.Path -like "$mountDir*" } | ForEach-Object {
        Dismount-WindowsImage -Path $_.Path -Discard | Out-Null
    }
    Remove-Item -Recurse -Force $WorkDir
}
New-Item -ItemType Directory -Force -Path $isoDir, $mountDir | Out-Null

# 1. The source ISO's files.
Step "Copying $SourceIso"
$img = Mount-DiskImage -ImagePath $SourceIso -PassThru
try {
    $drive = ($img | Get-Volume).DriveLetter
    if (-not $Label) { $Label = ($img | Get-Volume).FileSystemLabel }
    & robocopy.exe "${drive}:\" $isoDir /E /NFL /NDL /NJH /NJS /NP /R:1 /W:1 | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "copying the ISO failed (robocopy $LASTEXITCODE)" }
} finally {
    Dismount-DiskImage -ImagePath $SourceIso | Out-Null
}
Get-ChildItem -Recurse -File $isoDir | Where-Object IsReadOnly | ForEach-Object { $_.IsReadOnly = $false }
if (-not $Label) { $Label = 'WEXPLORER' }

# 2. The editions.
$wim = Join-Path $isoDir 'sources\install.wim'
$esd = Join-Path $isoDir 'sources\install.esd'
if (-not (Test-Path $wim)) {
    if (-not (Test-Path $esd)) { throw 'No sources\install.wim or install.esd on the ISO.' }
    Step 'install.esd: exporting the editions to install.wim (slow)'
    foreach ($i in (Get-WindowsImage -ImagePath $esd)) {
        if ($OnlyIndex -and $Index -and $i.ImageIndex -notin $Index) { continue }
        Export-WindowsImage -SourceImagePath $esd -SourceIndex $i.ImageIndex -DestinationImagePath $wim -CompressionType max | Out-Null
    }
    Remove-Item -Force $esd
    if ($OnlyIndex -and $Index) { $Index = 1..$Index.Count }
} elseif ($OnlyIndex -and $Index) {
    Step "Keeping editions $($Index -join ', ')"
    $kept = Join-Path $WorkDir 'install.wim'
    foreach ($i in $Index) {
        Export-WindowsImage -SourceImagePath $wim -SourceIndex $i -DestinationImagePath $kept -CompressionType max | Out-Null
    }
    Move-Item -Force $kept $wim
    $Index = 1..$Index.Count
}
$editions = Get-WindowsImage -ImagePath $wim
if (-not $Index) { $Index = $editions.ImageIndex }
$add = @{ WindowsRoot = $mountDir; AddFiles = $AddFiles; KeepFirstLogonAnimation = $KeepFirstLogonAnimation; NoFolderHandler = $NoFolderHandler }
if ($Exe) { $add.Exe = $Exe }
if ($Config) { $add.Config = $Config }
foreach ($i in $Index) {
    $name = ($editions | Where-Object ImageIndex -eq $i).ImageName
    Step "Edition $i ($name): mounting"
    Mount-WindowsImage -ImagePath $wim -Index $i -Path $mountDir | Out-Null
    $ok = $false
    try {
        & (Join-Path $PSScriptRoot 'Add-Wexplorer.ps1') @add
        $ok = $true
    } finally {
        Step "Edition ${i}: $(if ($ok) { 'saving' } else { 'discarding' })"
        if ($ok) { Dismount-WindowsImage -Path $mountDir -Save | Out-Null } else { Dismount-WindowsImage -Path $mountDir -Discard | Out-Null }
    }
}

# 3. The answer file.
if ($Unattend) {
    Copy-Item -Force $Unattend (Join-Path $isoDir 'autounattend.xml')
    Step 'Added autounattend.xml'
}

# 4. The ISO.
$bios = Join-Path $isoDir 'boot\etfsboot.com'
$efi = Join-Path $isoDir ('efi\microsoft\boot\' + $(if ($NoPrompt) { 'efisys_noprompt.bin' } else { 'efisys.bin' }))
foreach ($f in $bios, $efi) { if (-not (Test-Path $f)) { throw "boot file missing: $f" } }
if (-not $Oscdimg) {
    $kits = @(${env:ProgramFiles(x86)}, $env:ProgramFiles) | Where-Object { $_ } | ForEach-Object {
        Join-Path $_ 'Windows Kits\10\Assessment and Deployment Kit\Deployment Tools\amd64\Oscdimg\oscdimg.exe'
    }
    $Oscdimg = @((Get-Command oscdimg.exe -ErrorAction SilentlyContinue).Source) + $kits | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}
if ($IsoTool -eq 'auto') { $IsoTool = if ($Oscdimg) { 'oscdimg' } else { 'imapi' } }
if (Test-Path $OutIso) { Remove-Item -Force $OutIso }
New-Item -ItemType Directory -Force -Path (Split-Path $OutIso -Parent) | Out-Null

if ($IsoTool -eq 'oscdimg') {
    if (-not $Oscdimg) { throw 'oscdimg.exe not found (Windows ADK Deployment Tools); pass -Oscdimg or use -IsoTool imapi' }
    Step "Writing $OutIso with oscdimg"
    & $Oscdimg -m -o -u2 -udfver102 "-l$Label" "-bootdata:2#p0,e,b$bios#pEF,e,b$efi" $isoDir $OutIso
    if ($LASTEXITCODE -ne 0) { throw "oscdimg failed ($LASTEXITCODE)" }
} else {
    # ISO 9660 cannot hold files of 4 GB or more; Setup reads split images.
    if ((Get-Item $wim).Length -ge 4GB - 1MB) {
        Step 'Splitting install.wim into parts under 4 GB'
        Split-WindowsImage -ImagePath $wim -SplitImagePath (Join-Path $isoDir 'sources\install.swm') -FileSize 3800 -CheckIntegrity | Out-Null
        Remove-Item -Force $wim
    }
    Step "Writing $OutIso with IMAPI2"
    & (Join-Path $PSScriptRoot 'New-BootableIso.ps1') -Source $isoDir -OutIso $OutIso -Label $Label -BiosBoot $bios -EfiBoot $efi
}

if (-not $KeepWorkDir) { Remove-Item -Recurse -Force $WorkDir -ErrorAction SilentlyContinue }
$size = (Get-Item $OutIso).Length / 1GB
Step ("Done: {0} ({1:n2} GB)" -f $OutIso, $size)
