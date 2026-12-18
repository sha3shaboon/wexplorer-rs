@echo off
rem Patch a Windows 11 ISO with wexplorer: double-click, or drop an ISO on this file.
setlocal
net session >nul 2>&1
if errorlevel 1 (
    rem DISM needs an administrator: ask once, then run again elevated.
    powershell.exe -NoProfile -Command "Start-Process -FilePath '%~f0' -ArgumentList '\"%~1\"' -Verb RunAs"
    exit /b
)
set "SRC=%~1"
if defined SRC (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Build-WexplorerIso.ps1" -Interactive -SourceIso "%SRC%"
) else (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Build-WexplorerIso.ps1" -Interactive
)
echo.
pause
