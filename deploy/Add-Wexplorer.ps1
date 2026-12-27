<#
.SYNOPSIS
  Put wexplorer into an offline Windows image as the shell for every user.

.DESCRIPTION
  Works on any offline Windows tree: an image mounted with DISM
  (Mount-WindowsImage), a Windows installation on another disk, or a
  mounted VHD. It makes the same changes as install-shell.ps1 -Scope
  Machine, plus what a fresh account needs:

    <root>\Program Files\wexplorer\    wexplorer.exe, wex-taskmgr.exe, wex-media.exe with ffmpeg\,
                                       wex-search.exe, wex-downloads.exe, wex-lock.exe,
                                       wex_credprov.dll and wexplorer-setup.exe (when found),
                                       scripts\*.ps1, VERSION.txt
    <root>\Windows\Setup\Scripts\     SetupComplete.cmd runs wexplorer-setup.exe once at the end of
                                       Windows setup (as SYSTEM): it registers the file search and
                                       lock screen services and the download manager's browser
                                       hosts, which an offline image cannot do
    <root>\ProgramData\wexplorer\      config.toml (every new user's starting config)
    SOFTWARE hive                      Winlogon\Shell = "C:\Program Files\wexplorer\wexplorer.exe"
                                       Policies\Microsoft\Windows\EdgeUI\AllowEdgeSwipe = 0 (edge swipes to wexplorer)
                                       Image File Execution Options\taskmgr.exe\Debugger = wex-taskmgr.exe (when found)
                                       Policies\System\EnableFirstLogonAnimation = 0 (unless -KeepFirstLogonAnimation)
                                       Uninstall\wexplorer (Settings > Apps lists it)
                                       Classes\wexplorer.Media.*, RegisteredApplications (Media, when found)
    DISM default associations          new users open photos, videos and music in Media (when found)
    Default user hive                  folders opened from any app open in wexplorer (unless -NoFolderHandler)

  Every value is read back before the hives are unloaded; a value that did
  not stick stops the script with an error.

  explorer.exe stays in the image. wexplorer's supervisor falls back to it
  if the shell keeps crashing, and uninstall-shell.ps1 -Scope Machine
  switches back.

.PARAMETER WindowsRoot
  The root of the offline Windows tree: the folder that holds Windows\ and
  Program Files\ (a DISM mount directory, or a drive such as E:\).

.PARAMETER Exe
  wexplorer.exe to install. Defaults to the one next to this script, then
  the release build of this repository.

.PARAMETER Config
  A config.toml to give every new user. Defaults to config\default.toml.

.PARAMETER Setup
  wexplorer-setup.exe to put next to wexplorer.exe (Settings > Apps then
  uninstalls through it). Defaults to the one next to wexplorer.exe.

.PARAMETER Version
  The version text for VERSION.txt and Settings > Apps. Default: what
  wexplorer.exe --version prints, when this machine can run it.

.PARAMETER AddFiles
  More files to put into the image: a hashtable of source path to path
  inside the image, e.g. @{ 'C:\tools\setup.ps1' = 'Setup\setup.ps1' }.

.EXAMPLE
  Mount-WindowsImage -ImagePath .\install.wim -Index 1 -Path C:\mount
  .\Add-Wexplorer.ps1 -WindowsRoot C:\mount
  Dismount-WindowsImage -Path C:\mount -Save
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$WindowsRoot,
    [string]$Exe,
    [string]$Config,
    [string]$Setup,
    [string]$Version,
    [hashtable]$AddFiles = @{},
    [switch]$KeepFirstLogonAnimation,
    [switch]$NoFolderHandler
)

$ErrorActionPreference = 'Stop'

function Find-First([string[]]$Paths) {
    $Paths | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}

$repo = Split-Path $PSScriptRoot -Parent
if (-not $Exe) {
    $Exe = Find-First @("$PSScriptRoot\wexplorer.exe", "$repo\wexplorer.exe", "$repo\target\release\wexplorer.exe")
}
if (-not $Exe -or -not (Test-Path $Exe)) { throw 'wexplorer.exe not found; pass -Exe <path>' }
if (-not $Config) {
    $Config = Find-First @("$PSScriptRoot\config.toml", "$repo\config\default.toml")
}
$scripts = @(Get-ChildItem -File -ErrorAction SilentlyContinue "$repo\scripts\*.ps1", "$PSScriptRoot\scripts\*.ps1", (Join-Path (Split-Path $Exe -Parent) 'scripts\*.ps1') |
    Sort-Object Name -Unique)
$taskmgr = Find-First @((Join-Path (Split-Path $Exe -Parent) 'wex-taskmgr.exe'), "$repo\target\release\wex-taskmgr.exe")
$media = Find-First @((Join-Path (Split-Path $Exe -Parent) 'wex-media.exe'), "$repo\target\release\wex-media.exe")
# The other programs, next to wexplorer.exe or freshly built.
$extras = @('wex-search.exe', 'wex-downloads.exe', 'wex-lock.exe', 'wex_credprov.dll') | ForEach-Object {
    Find-First @((Join-Path (Split-Path $Exe -Parent) $_), "$repo\target\release\$_")
} | Where-Object { $_ }
$ffmpeg = if ($media) { Find-First @((Join-Path (Split-Path $media -Parent) 'ffmpeg')) } else { $null }
$assocXml = Find-First @("$PSScriptRoot\media-associations.xml", "$repo\deploy\media-associations.xml")
if (-not $Setup) { $Setup = Find-First @((Join-Path (Split-Path $Exe -Parent) 'wexplorer-setup.exe'), "$repo\target\release\wexplorer-setup.exe") }
if (-not $Version) {
    $Version = try { (& $Exe --version 2>$null | Select-Object -First 1) } catch { $null }
}
if (-not $Version) { $Version = 'wexplorer' }
$numeric = if ($Version -match '(\d+(\.\d+)+)') { $Matches[1] } else { '0' }

$WindowsRoot = (Resolve-Path $WindowsRoot).Path
$software = Join-Path $WindowsRoot 'Windows\System32\config\SOFTWARE'
$defaultUser = Join-Path $WindowsRoot 'Users\Default\NTUSER.DAT'
if (-not (Test-Path $software)) { throw "$WindowsRoot is not an offline Windows tree (no Windows\System32\config\SOFTWARE)" }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Loading the image''s registry needs an elevated PowerShell.' }

# Paths as the installed system will see them (it always boots as C:).
$installDir = 'C:\Program Files\wexplorer'
$target = "$installDir\wexplorer.exe"

Write-Host "Copying wexplorer into $WindowsRoot"
$programDir = Join-Path $WindowsRoot 'Program Files\wexplorer'
New-Item -ItemType Directory -Force -Path $programDir | Out-Null
Copy-Item -Force $Exe (Join-Path $programDir 'wexplorer.exe')
if ($Setup) { Copy-Item -Force $Setup (Join-Path $programDir 'wexplorer-setup.exe') }
if ($taskmgr) { Copy-Item -Force $taskmgr (Join-Path $programDir 'wex-taskmgr.exe') }
if ($media) {
    Copy-Item -Force $media (Join-Path $programDir 'wex-media.exe')
    if ($ffmpeg) { Copy-Item -Recurse -Force $ffmpeg (Join-Path $programDir 'ffmpeg') }
    else { Write-Warning 'no ffmpeg folder next to wex-media.exe: Media opens photos only' }
}
foreach ($x in $extras) { Copy-Item -Force $x (Join-Path $programDir (Split-Path $x -Leaf)) }
if ($scripts) {
    New-Item -ItemType Directory -Force -Path (Join-Path $programDir 'scripts') | Out-Null
    $scripts | ForEach-Object { Copy-Item -Force $_.FullName (Join-Path $programDir 'scripts') }
}
Set-Content -Encoding UTF8 -Path (Join-Path $programDir 'VERSION.txt') -Value @(
    $Version
    "Added to this image on $((Get-Date).ToString('yyyy-MM-dd HH:mm')) by Add-Wexplorer.ps1"
)
$size = [int]((Get-ChildItem -Recurse -File $programDir | Measure-Object Length -Sum).Sum / 1KB)
$dataDir = Join-Path $WindowsRoot 'ProgramData\wexplorer'
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
if ($Config) { Copy-Item -Force $Config (Join-Path $dataDir 'config.toml') }
# Services and per-machine registrations need a running Windows: the setup
# does them once, at the end of Windows setup, as SYSTEM (it reports to
# ProgramData\wexplorer\first-boot.log). Windows skips SetupComplete.cmd
# on some OEM-keyed installs; the setup can then be run by hand.
if ($Setup) {
    $scriptsDir = Join-Path $WindowsRoot 'Windows\Setup\Scripts'
    New-Item -ItemType Directory -Force -Path $scriptsDir | Out-Null
    $complete = Join-Path $scriptsDir 'SetupComplete.cmd'
    $folderArg = if ($NoFolderHandler) { ' --no-folders' } else { '' }
    $line = "`"$installDir\wexplorer-setup.exe`" --elevated-install$folderArg --report=`"C:\ProgramData\wexplorer\first-boot.log`""
    $marker = 'rem wexplorer: finish installing'
    $old = if (Test-Path $complete) { Get-Content -Raw $complete } else { '' }
    if ($old -notmatch [regex]::Escape($marker)) {
        # Kept in the file's own encoding (ANSI): cmd.exe reads it that way.
        $add = "$marker`r`n$line`r`n"
        if ($old -and -not $old.EndsWith("`n")) { $add = "`r`n$add" }
        [IO.File]::AppendAllText($complete, $(if ($old) { $add } else { "@echo off`r`n$add" }), [Text.Encoding]::ASCII)
    }
    Write-Host "  First boot: $line"
} else {
    Write-Warning 'no wexplorer-setup.exe: the file search and lock screen services are not registered on first boot'
}
foreach ($src in $AddFiles.Keys) {
    $dest = Join-Path $WindowsRoot $AddFiles[$src]
    New-Item -ItemType Directory -Force -Path (Split-Path $dest -Parent) | Out-Null
    Copy-Item -Force $src $dest
    Write-Host "  added $($AddFiles[$src])"
}

function Invoke-Reg([string[]]$RegArgs) {
    $out = & reg.exe @RegArgs 2>&1
    if ($LASTEXITCODE -ne 0) { throw "reg $($RegArgs -join ' ') failed: $out" }
}
# Set a value, then read it back: a hive that did not take it fails here, not at
# first boot. Through .NET, not reg.exe: Windows PowerShell 5.1 passes arguments
# with quotes in them ("C:\...\x.exe" --open "%1") to native programs mangled.
$written = New-Object System.Collections.ArrayList
function Set-Value([string]$Key, [string]$Name, [string]$Type, [string]$Data) {
    $sub = $Key -replace '^HKLM\\', ''
    $k = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey($sub)
    try {
        if ($Type -eq 'REG_DWORD') { $k.SetValue($Name, [int]$Data, [Microsoft.Win32.RegistryValueKind]::DWord) }
        else { $k.SetValue($Name, $Data, [Microsoft.Win32.RegistryValueKind]::String) }
    } finally { $k.Close() }
    [void]$written.Add([pscustomobject]@{ Key = $Key; Name = $Name; Type = $Type; Data = $Data })
}
function Test-Written {
    foreach ($w in $written) {
        $path = 'Registry::' + ($w.Key -replace '^HKLM\\', 'HKEY_LOCAL_MACHINE\')
        $item = Get-Item -LiteralPath $path
        $actual = $item.GetValue($(if ($w.Name) { $w.Name } else { '' }), $null, 'DoNotExpandEnvironmentNames')
        $item.Close()
        if ($null -eq $actual -or "$actual" -ne $w.Data) {
            throw "the image did not keep $($w.Key)\$($w.Name) (wrote '$($w.Data)', read '$actual')"
        }
    }
    Write-Host "  checked $($written.Count) registry values"
}

# Loaded hives must be unloaded whatever happens, or the image cannot be saved.
$mounted = @()
try {
    Invoke-Reg @('load', 'HKLM\WEX_SOFTWARE', $software)
    $mounted += 'HKLM\WEX_SOFTWARE'
    $winlogon = 'HKLM\WEX_SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    Set-Value $winlogon 'Shell' 'REG_SZ' "`"$target`""
    if (-not $KeepFirstLogonAnimation) {
        Set-Value 'HKLM\WEX_SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' 'EnableFirstLogonAnimation' 'REG_DWORD' '0'
    }
    Write-Host "  shell for every user: $target"
    # With no Explorer, Windows would hold touches at the screen edges for an
    # edge UI that is not there: hand them to wexplorer (surface mode).
    Set-Value 'HKLM\WEX_SOFTWARE\Policies\Microsoft\Windows\EdgeUI' 'AllowEdgeSwipe' 'REG_DWORD' '0'
    Set-Value 'HKLM\WEX_SOFTWARE\wexplorer' 'EdgeSwipeSaved' 'REG_DWORD' '1'
    if ($taskmgr) {
        # Ctrl+Shift+Esc, Ctrl+Alt+Del and taskmgr open wexplorer's Task Manager.
        Set-Value 'HKLM\WEX_SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe' 'Debugger' 'REG_SZ' "`"$installDir\wex-taskmgr.exe`""
        Set-Value 'HKLM\WEX_SOFTWARE\wexplorer' 'TaskmgrSaved' 'REG_DWORD' '1'
        Write-Host "  Task Manager: $installDir\wex-taskmgr.exe"
    }

    if ($media -and $assocXml) {
        # Media: the ProgIDs, the types "Open with" lists, and the app
        # registration Settings > Default apps reads (as wexplorer-setup writes).
        $mediaExe = "$installDir\wex-media.exe"
        $classes = 'HKLM\WEX_SOFTWARE\Classes'
        foreach ($kind in 'Photo', 'Video', 'Audio') {
            $progid = "$classes\wexplorer.Media.$kind"
            Set-Value $progid '' 'REG_SZ' "$kind (wexplorer Media)"
            Set-Value "$progid\DefaultIcon" '' 'REG_SZ' "$mediaExe,0"
            Set-Value "$progid\shell\open" 'FriendlyAppName' 'REG_SZ' 'wexplorer Media'
            Set-Value "$progid\shell\open\command" '' 'REG_SZ' "`"$mediaExe`" `"%1`""
        }
        $caps = 'HKLM\WEX_SOFTWARE\wexplorer\Media\Capabilities'
        Set-Value $caps 'ApplicationName' 'REG_SZ' 'wexplorer Media'
        Set-Value $caps 'ApplicationDescription' 'REG_SZ' 'Photos, videos and music, with a music library'
        Set-Value $caps 'ApplicationIcon' 'REG_SZ' "$mediaExe,0"
        foreach ($a in ([xml](Get-Content -Raw $assocXml)).DefaultAssociations.Association) {
            Set-Value "$caps\FileAssociations" $a.Identifier 'REG_SZ' $a.ProgId
            Set-Value "$classes\$($a.Identifier)\OpenWithProgids" $a.ProgId 'REG_SZ' ''
        }
        Set-Value 'HKLM\WEX_SOFTWARE\RegisteredApplications' 'wexplorer Media' 'REG_SZ' 'Software\wexplorer\Media\Capabilities'
        Set-Value 'HKLM\WEX_SOFTWARE\wexplorer' 'MediaDefaults' 'REG_DWORD' '1'
        Write-Host "  Media: $mediaExe"
    }

    # The same entry wexplorer-setup.exe writes, so either can remove it.
    $entry = 'HKLM\WEX_SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\wexplorer'
    $uninstallCmd = "`"$installDir\wexplorer-setup.exe`" --uninstall"
    if (-not $Setup) { $uninstallCmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$installDir\scripts\uninstall-shell.ps1`" -Scope Machine" }
    Set-Value $entry 'DisplayName' 'REG_SZ' 'wexplorer'
    Set-Value $entry 'DisplayVersion' 'REG_SZ' $numeric
    Set-Value $entry 'Publisher' 'REG_SZ' 'wexplorer'
    Set-Value $entry 'DisplayIcon' 'REG_SZ' "$target,0"
    Set-Value $entry 'InstallLocation' 'REG_SZ' $installDir
    Set-Value $entry 'UninstallString' 'REG_SZ' $uninstallCmd
    Set-Value $entry 'NoModify' 'REG_DWORD' '1'
    Set-Value $entry 'NoRepair' 'REG_DWORD' '1'
    Set-Value $entry 'EstimatedSize' 'REG_DWORD' "$size"
    Write-Host "  Settings > Apps: wexplorer $numeric"

    if (-not $NoFolderHandler -and (Test-Path $defaultUser)) {
        Invoke-Reg @('load', 'HKLM\WEX_DEFAULTUSER', $defaultUser)
        $mounted += 'HKLM\WEX_DEFAULTUSER'
        foreach ($class in 'Folder', 'Directory', 'Drive') {
            $verb = "HKLM\WEX_DEFAULTUSER\Software\Classes\$class\shell\open"
            Set-Value $verb 'wexplorer' 'REG_SZ' '1'
            Set-Value "$verb\command" '' 'REG_SZ' "`"$target`" --open `"%1`""
            Set-Value "$verb\command" 'DelegateExecute' 'REG_SZ' ''
        }
        Write-Host '  new users: folders open in wexplorer'
    }
    Test-Written
} finally {
    [GC]::Collect()
    [GC]::WaitForPendingFinalizers()
    foreach ($h in $mounted) {
        for ($i = 0; $i -lt 5; $i++) {
            & reg.exe unload $h 2>&1 | Out-Null
            if ($LASTEXITCODE -eq 0) { break }
            Start-Sleep -Seconds 1
        }
        if ($LASTEXITCODE -ne 0) { Write-Warning "could not unload $h" }
    }
}
if ($media -and $assocXml) {
    # New users open photos, videos and music in Media (DISM services the
    # image's own hives, so this runs once ours are unloaded).
    $dismOut = & dism.exe /Image:"$WindowsRoot" /Import-DefaultAppAssociations:"$assocXml" 2>&1
    if ($LASTEXITCODE -eq 0) { Write-Host '  new users: photos, videos and music open in Media' }
    else { Write-Warning "DISM could not import the media associations: $($dismOut | Out-String)" }
}
Write-Host "Done: $Version"
