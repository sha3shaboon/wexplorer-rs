<#
.SYNOPSIS
  Put wexplorer into an offline Windows image as the shell for every user.

.DESCRIPTION
  Works on any offline Windows tree: an image mounted with DISM
  (Mount-WindowsImage), a Windows installation on another disk, or a
  mounted VHD. It makes the same changes as install-shell.ps1 -Scope
  Machine, plus what a fresh account needs:

    <root>\Program Files\wexplorer\    wexplorer.exe, uninstall-shell.ps1
    <root>\ProgramData\wexplorer\      config.toml (every new user's starting config)
    SOFTWARE hive                      Winlogon\Shell = "C:\Program Files\wexplorer\wexplorer.exe"
                                       Policies\System\EnableFirstLogonAnimation = 0 (unless -KeepFirstLogonAnimation)
    Default user hive                  folders opened from any app open in wexplorer (unless -NoFolderHandler)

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
$uninstall = Find-First @("$repo\scripts\uninstall-shell.ps1", "$PSScriptRoot\uninstall-shell.ps1")

$WindowsRoot = (Resolve-Path $WindowsRoot).Path
$software = Join-Path $WindowsRoot 'Windows\System32\config\SOFTWARE'
$defaultUser = Join-Path $WindowsRoot 'Users\Default\NTUSER.DAT'
if (-not (Test-Path $software)) { throw "$WindowsRoot is not an offline Windows tree (no Windows\System32\config\SOFTWARE)" }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Loading the image''s registry needs an elevated PowerShell.' }

# Paths as the installed system will see them (it always boots as C:).
$target = 'C:\Program Files\wexplorer\wexplorer.exe'

Write-Host "Copying wexplorer into $WindowsRoot"
$programDir = Join-Path $WindowsRoot 'Program Files\wexplorer'
New-Item -ItemType Directory -Force -Path $programDir | Out-Null
Copy-Item -Force $Exe (Join-Path $programDir 'wexplorer.exe')
if ($uninstall) { Copy-Item -Force $uninstall $programDir }
$dataDir = Join-Path $WindowsRoot 'ProgramData\wexplorer'
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
if ($Config) { Copy-Item -Force $Config (Join-Path $dataDir 'config.toml') }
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

# Loaded hives must be unloaded whatever happens, or the image cannot be saved.
$mounted = @()
try {
    Invoke-Reg @('load', 'HKLM\WEX_SOFTWARE', $software)
    $mounted += 'HKLM\WEX_SOFTWARE'
    $winlogon = 'HKLM\WEX_SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    Invoke-Reg @('add', $winlogon, '/v', 'Shell', '/t', 'REG_SZ', '/d', "`"$target`"", '/f')
    if (-not $KeepFirstLogonAnimation) {
        Invoke-Reg @('add', 'HKLM\WEX_SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System', '/v', 'EnableFirstLogonAnimation', '/t', 'REG_DWORD', '/d', '0', '/f')
    }
    Write-Host "  shell for every user: $target"

    if (-not $NoFolderHandler -and (Test-Path $defaultUser)) {
        Invoke-Reg @('load', 'HKLM\WEX_DEFAULTUSER', $defaultUser)
        $mounted += 'HKLM\WEX_DEFAULTUSER'
        foreach ($class in 'Folder', 'Directory', 'Drive') {
            $verb = "HKLM\WEX_DEFAULTUSER\Software\Classes\$class\shell\open"
            Invoke-Reg @('add', $verb, '/v', 'wexplorer', '/t', 'REG_SZ', '/d', '1', '/f')
            Invoke-Reg @('add', "$verb\command", '/ve', '/t', 'REG_SZ', '/d', "`"$target`" --open `"%1`"", '/f')
            Invoke-Reg @('add', "$verb\command", '/v', 'DelegateExecute', '/t', 'REG_SZ', '/d', '', '/f')
        }
        Write-Host '  new users: folders open in wexplorer'
    }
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
Write-Host 'Done.'
