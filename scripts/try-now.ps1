<#
.SYNOPSIS
  Swap explorer.exe for wexplorer in the current session, without signing out
  or changing any settings. Use "Switch to Windows Explorer" in the launcher
  menu (or sign out) to go back.

.PARAMETER Exe
  Path to wexplorer.exe. Defaults to the one next to this script, then the
  cargo release build.
#>
param([string]$Exe)

$ErrorActionPreference = 'Stop'
if (-not $Exe) {
    $candidates = @("$PSScriptRoot\wexplorer.exe", "$PSScriptRoot\..\target\release\wexplorer.exe")
    $Exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Exe -or -not (Test-Path $Exe)) { throw "wexplorer.exe not found; pass -Exe <path>" }
$Exe = (Resolve-Path $Exe).Path

Add-Type -Namespace Wex -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr FindWindow(string cls, string title);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
'@

# Ask explorer to exit cleanly (the hidden "Exit Explorer" command). A clean
# exit is not restarted by Winlogon, unlike a killed explorer.
$tray = [Wex.Native]::FindWindow('Shell_TrayWnd', $null)
if ($tray -ne [IntPtr]::Zero) {
    Write-Host 'Asking explorer.exe to exit...'
    [void][Wex.Native]::PostMessage($tray, 0x5B4, [IntPtr]::Zero, [IntPtr]::Zero)
    for ($i = 0; $i -lt 20 -and (Get-Process explorer -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
}
if (Get-Process explorer -ErrorAction SilentlyContinue) {
    Write-Host 'Stopping explorer.exe...'
    Get-Process explorer | Stop-Process -Force
    Start-Sleep -Seconds 2
}
if (Get-Process explorer -ErrorAction SilentlyContinue) {
    Write-Warning 'explorer.exe came back (AutoRestartShell). wexplorer will start in dev mode next to it.'
}

Write-Host "Starting $Exe"
Write-Host 'If anything goes wrong: Ctrl+Shift+Esc > Run new task > explorer.exe'
Start-Process $Exe
