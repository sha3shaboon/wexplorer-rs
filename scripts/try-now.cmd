@echo off
rem Try wexplorer in this session: double-click this file.
rem Runs try-now.ps1 even where PowerShell scripts are blocked by policy.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0try-now.ps1" %*
echo.
pause
