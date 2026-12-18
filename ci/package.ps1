<#
.SYNOPSIS
  Build the release package (dist\wexplorer-<version>\) from the release
  build, then check that its scripts find wexplorer.exe where the package
  puts it.
#>
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$name = "wexplorer-$version"
$out = Join-Path $repo "dist\$name"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out, "$out\docs", "$out\scripts", "$out\deploy", "$out\config" | Out-Null

Copy-Item target\release\wexplorer.exe, target\release\wexplorer-setup.exe, README.md $out
Copy-Item scripts\*.ps1, scripts\*.cmd "$out\scripts"
Copy-Item deploy\*.ps1, deploy\*.cmd, deploy\autounattend.xml "$out\deploy"
Copy-Item config\default.toml "$out\config"
Copy-Item docs\DEPLOYMENT.md, docs\M9-TEST-PLAN.md, docs\M10-TEST-PLAN.md "$out\docs"
@"
wexplorer $version

wexplorer-setup.exe        install on this PC (double-click), for everyone or just you
scripts\try-now.cmd        try it in this session without installing (double-click)
deploy\wexplorer-iso.cmd   patch a Windows 11 ISO (double-click, or drop an ISO on it)

Glass: every surface shows a blurred copy of your wallpaper, drawn by
wexplorer itself (works with Windows' Transparency effects off). In
%APPDATA%\wexplorer\config.toml, [theme]:
  glass = 0.75                 0 almost solid, 1 the most see-through
  transparency = "on"          "off" makes everything solid
  glass_source = "wallpaper"   "system" uses Windows' own blur instead

See docs\M10-TEST-PLAN.md and docs\DEPLOYMENT.md.
"@ | Set-Content -Encoding ascii "$out\START-HERE.txt"

# The scripts must find the package's wexplorer.exe, from Windows PowerShell
# as a user starts them (and from PowerShell 7).
$expected = (Resolve-Path "$out\wexplorer.exe").Path
$failed = $false
foreach ($script in 'try-now.ps1', 'install-shell.ps1') {
    foreach ($ps in 'powershell.exe', 'pwsh.exe') {
        $said = & $ps -NoProfile -ExecutionPolicy Bypass -File "$out\scripts\$script" -CheckOnly 2>&1 | Out-String
        $ok = $LASTEXITCODE -eq 0 -and $said -match [regex]::Escape($expected)
        "{0,-18} {1,-15} {2}: {3}" -f $script, $ps, $(if ($ok) { 'ok' } else { 'FAILED' }), $said.Trim()
        if (-not $ok) { $failed = $true }
    }
}
Get-ChildItem -Recurse -File $out | ForEach-Object { $_.FullName.Substring($out.Length + 1) }
if ($failed) { exit 1 }
