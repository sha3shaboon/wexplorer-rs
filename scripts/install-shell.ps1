<#
.SYNOPSIS
  Make wexplorer the Windows shell, for the current user (default) or for
  every user of this machine.

.DESCRIPTION
  Copies wexplorer.exe to a stable location and sets the Winlogon "Shell"
  value. Takes effect at the next sign-in. wexplorer's supervisor falls back
  to explorer.exe if the shell keeps crashing.

  Recovery if you ever get stuck: Ctrl+Shift+Esc opens Task Manager;
  "Run new task" > explorer.exe gives you the old shell; then run
  uninstall-shell.ps1.

.PARAMETER Scope
  User (HKCU, no admin needed) or Machine (HKLM, all users, needs admin).

.PARAMETER CheckOnly
  Only say which wexplorer.exe would be installed; change nothing.
#>
param(
    [ValidateSet('User', 'Machine')][string]$Scope = 'User',
    [string]$Exe,
    [switch]$CheckOnly
)

$ErrorActionPreference = 'Stop'
if (-not $Exe) {
    # Next to this script, the release package (scripts\ under it), then the cargo build.
    $candidates = @("$PSScriptRoot\wexplorer.exe", "$PSScriptRoot\..\wexplorer.exe", "$PSScriptRoot\..\target\release\wexplorer.exe")
    $Exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Exe -or -not (Test-Path $Exe)) { throw "wexplorer.exe not found; pass -Exe <path>" }
if ($CheckOnly) { "would use $((Resolve-Path $Exe).Path)"; return }

if ($Scope -eq 'Machine') {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $admin) { throw 'Machine scope needs an elevated PowerShell.' }
    $dir = Join-Path $env:ProgramFiles 'wexplorer'
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
} else {
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\wexplorer'
    $key = 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'
}

New-Item -ItemType Directory -Force -Path $dir | Out-Null
$target = Join-Path $dir 'wexplorer.exe'
Copy-Item -Force $Exe $target
if (-not (Test-Path $key)) { New-Item -Force -Path $key | Out-Null }
Set-ItemProperty -Path $key -Name Shell -Value "`"$target`""

Write-Host "Installed $target"
Write-Host "Shell set in $key. Sign out and back in to start wexplorer."
