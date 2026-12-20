# Soak test: wexplorer runs the same actions over and over for -Minutes,
# with Task Manager and Media cycling their own pages, sampling each one's
# private memory, handles and GDI/USER objects; it fails on a steady climb
# (see crates/wex-core/src/soak.rs) or a crash. Writes soak.csv, soak.txt
# and report.json to -Out.
param(
  [double]$Minutes = 4,
  [string]$Out = (Join-Path $PWD 'selftest-soak'),
  [string]$Samples = (Join-Path $PWD 'media-samples'),
  [switch]$Dev
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$env:WEX_MEDIA_SAMPLES = if (Test-Path $Samples) { $Samples } else { '' }
$env:WEX_CRASH_DIR = Join-Path $Out 'crashes'
$argv = @()
if ($Dev) { $argv += '--dev' }
$argv += '--selftest', "`"$Out`"", '--soak', "$Minutes"
$p = Start-Process target\release\wexplorer.exe -ArgumentList $argv -PassThru `
  -RedirectStandardOutput "$Out\stdout.txt" -RedirectStandardError "$Out\stderr.txt"
$limit = [int](($Minutes + 4) * 60000)
if (-not $p.WaitForExit($limit)) {
  "soak still running after $([int]($limit / 60000)) minutes; stopping it"
  Get-Content "$Out\wexplorer.log" -ErrorAction SilentlyContinue | Select-Object -Last 80
  Get-Process wexplorer, wex-taskmgr, wex-media -ErrorAction SilentlyContinue | Stop-Process -Force
  exit 1
}
Get-Process wex-taskmgr, wex-media -ErrorAction SilentlyContinue | Stop-Process -Force
if (Test-Path "$Out\soak.txt") { Get-Content "$Out\soak.txt" }
if (Test-Path "$Out\report.json") {
  $r = Get-Content "$Out\report.json" -Raw | ConvertFrom-Json
  $r.checks | Where-Object { -not $_.ok } | ForEach-Object { "::error::$($_.name): $($_.detail)" }
} else {
  Get-Content "$Out\wexplorer.log" -ErrorAction SilentlyContinue | Select-Object -Last 80
}
"exit code: $($p.ExitCode)"
exit $p.ExitCode
