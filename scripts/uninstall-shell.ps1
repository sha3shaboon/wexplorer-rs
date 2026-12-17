<#
.SYNOPSIS
  Restore explorer.exe as the shell (undoes install-shell.ps1).
#>
param([ValidateSet('User', 'Machine')][string]$Scope = 'User')

$ErrorActionPreference = 'Stop'
if ($Scope -eq 'Machine') {
    Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon' -Name Shell -Value 'explorer.exe'
    Write-Host 'Machine shell restored to explorer.exe.'
} else {
    Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon' -Name Shell -ErrorAction SilentlyContinue
    Write-Host 'Per-user shell override removed.'
}
# The Store-app host wexplorer starts would keep explorer.exe from becoming the shell.
Write-Host 'Sign out and back in to return to explorer.exe.'
Write-Host 'Or now: stop wexplorer and ShellAppRuntime.exe, then start explorer.exe:'
Write-Host '  taskkill /f /im wexplorer.exe /im ShellAppRuntime.exe; start explorer.exe'
