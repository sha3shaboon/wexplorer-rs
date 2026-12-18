<#
.SYNOPSIS
  Swap explorer.exe for wexplorer in the current session, without signing out
  and without changing any settings for good. Use "Switch to Windows Explorer"
  in the taskbar menu (or sign out) to go back.

.DESCRIPTION
  Windows starts explorer.exe again whenever it stops unexpectedly
  (the Winlogon "AutoRestartShell" setting). If explorer does not exit when
  asked politely, this script turns that setting off for a few seconds while
  it stops explorer, and puts it back right after. That needs one
  administrator prompt; wexplorer itself still runs as you, not as admin.

.PARAMETER Exe
  Path to wexplorer.exe. Defaults to the one next to this script, then the
  one in the folder above (the release package), then the cargo build.

.PARAMETER NoAdmin
  Never ask for administrator rights (explorer may then come back).

.PARAMETER CheckOnly
  Only say which wexplorer.exe would start; change nothing.
#>
param([string]$Exe, [switch]$NoAdmin, [switch]$CheckOnly)

$ErrorActionPreference = 'Stop'
if (-not $Exe) {
    # Next to this script, the release package (scripts\ under it), then the cargo build.
    $candidates = @("$PSScriptRoot\wexplorer.exe", "$PSScriptRoot\..\wexplorer.exe", "$PSScriptRoot\..\target\release\wexplorer.exe")
    $Exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Exe -or -not (Test-Path $Exe)) { throw "wexplorer.exe not found; pass -Exe <path>" }
if ($CheckOnly) { "would use $((Resolve-Path $Exe).Path)"; return }
$Exe = (Resolve-Path $Exe).Path

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin) {
    Write-Warning 'This PowerShell runs as administrator, so wexplorer and every app you start from it would too. Better run this script from a normal PowerShell window.'
}

$log = Join-Path $env:LOCALAPPDATA 'wexplorer\wexplorer.log'
$winlogon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'

Add-Type -Namespace Wex -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr FindWindow(string cls, string title);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
'@

function Test-Explorer { [bool](Get-Process explorer -ErrorAction SilentlyContinue) }

function Wait-ExplorerGone([int]$Ms) {
    for ($t = 0; $t -lt $Ms -and (Test-Explorer); $t += 250) { Start-Sleep -Milliseconds 250 }
    -not (Test-Explorer)
}

# 1) Ask explorer to exit cleanly (its hidden "Exit Explorer" command). A clean
#    exit is not restarted by Windows.
$tray = [Wex.Native]::FindWindow('Shell_TrayWnd', $null)
if ($tray -ne [IntPtr]::Zero) {
    Write-Host 'Asking explorer.exe to exit...'
    [void][Wex.Native]::PostMessage($tray, 0x5B4, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](Wait-ExplorerGone 5000)
}

# 2) Still there: stop it, with Windows' automatic restart off for a moment.
if (Test-Explorer) {
    $auto = (Get-ItemProperty $winlogon -Name AutoRestartShell -ErrorAction SilentlyContinue).AutoRestartShell
    if ($auto -ne 0 -and -not $NoAdmin) {
        Write-Host 'explorer.exe did not exit by itself. Stopping it with Windows'' automatic restart'
        Write-Host 'switched off for a few seconds (administrator prompt)...'
        # Elevated helper: restart off, stop explorer, wait until it is gone, restart back on.
        $helper = @"
`$k = '$winlogon'
Set-ItemProperty `$k -Name AutoRestartShell -Value 0 -Type DWord
try {
    Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
    for (`$i = 0; `$i -lt 40 -and (Get-Process explorer -ErrorAction SilentlyContinue); `$i++) { Start-Sleep -Milliseconds 250 }
    Start-Sleep -Seconds 3
} finally {
    Set-ItemProperty `$k -Name AutoRestartShell -Value 1 -Type DWord
}
"@
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($helper))
        try {
            Start-Process powershell.exe -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
        } catch {
            Write-Warning 'No administrator rights; stopping explorer.exe anyway (it may come back).'
        }
    }
    if (Test-Explorer) {
        Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
        [void](Wait-ExplorerGone 3000)
    }
}

# 3) Make sure it stays gone before wexplorer takes over.
Start-Sleep -Seconds 3
if (Test-Explorer) {
    Write-Warning 'explorer.exe came back by itself (Windows restarts it when it is stopped).'
    Write-Warning 'wexplorer will run next to it in dev mode: no desktop icons. Run this script again and accept the administrator prompt, or use install-shell.ps1.'
}

$mark = if (Test-Path $log) { (Get-Item $log).Length } else { 0 }
Write-Host "Starting $Exe"
Write-Host 'If anything goes wrong: Ctrl+Shift+Esc > Run new task >'
Write-Host '  cmd /c "taskkill /f /im ShellAppRuntime.exe & start explorer.exe"'
Start-Process $Exe

# 4) Watch the first seconds and say what happened if explorer is back.
Start-Sleep -Seconds 12
if (Test-Explorer) {
    Write-Warning 'explorer.exe is running again. What wexplorer logged:'
    if (Test-Path $log) {
        $fs = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite')
        try {
            [void]$fs.Seek([Math]::Min($mark, $fs.Length), 'Begin')
            $text = (New-Object IO.StreamReader($fs)).ReadToEnd()
        } finally { $fs.Close() }
        $lines = $text -split "`r?`n" | Where-Object { $_ }
        $lines | Select-Object -Last 40 | ForEach-Object { Write-Host "  $_" }
        if ($text -match 'starting fallback shell') {
            Write-Warning 'wexplorer stopped unexpectedly several times and started explorer.exe as a safety net. Please send the log above.'
        } elseif ($text -match 'another shell is running') {
            Write-Warning 'explorer.exe was back before wexplorer started, so wexplorer ran next to it.'
        }
    } else {
        Write-Warning "No log at $log"
    }
} else {
    Write-Host 'wexplorer is your shell now. Right-click the taskbar > Switch to Windows Explorer to go back.'
    $text = if (Test-Path $log) { Get-Content $log -Raw } else { '' }
    if ($text -match 'hosts Store apps') {
        Write-Host 'Settings, the Store and Store apps run through ShellAppRuntime.exe (no explorer.exe).'
    } elseif ($text -match 'no ShellAppRuntime.exe') {
        Write-Warning 'This Windows has no ShellAppRuntime.exe (Windows 11 24H2 or later), so Settings, the Store and Store apps cannot start without explorer.exe.'
    }
}
