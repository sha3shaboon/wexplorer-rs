# Soak test: wexplorer runs the same actions over and over for -Minutes,
# with Task Manager and Media cycling their own pages, sampling each one's
# private memory, handles and GDI/USER objects; it fails on a steady climb
# (see crates/wex-core/src/soak.rs) or a crash. Writes soak.csv, soak.txt
# and report.json to -Out.
param(
  [double]$Minutes = 4,
  [string]$Out = (Join-Path $PWD 'selftest-soak'),
  [string]$Samples = (Join-Path $PWD 'media-samples'),
  [switch]$Dev,
  [switch]$PageHeap
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$env:WEX_MEDIA_SAMPLES = if (Test-Path $Samples) { $Samples } else { '' }
$env:WEX_CRASH_DIR = Join-Path $Out 'crashes'
# A crash the program cannot report itself (heap corruption ends it with a
# fail-fast that skips its own handler) still leaves a dump: Windows Error
# Reporting writes one, and cdb prints its stack below. With -PageHeap every
# allocation gets a guard page, so a write past the end stops the program at
# that write rather than at some later allocation.
$dumps = Join-Path $Out 'dumps'
New-Item -ItemType Directory -Force $dumps | Out-Null
$ld = 'HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps\wexplorer.exe'
try {
  New-Item -Force $ld | Out-Null
  Set-ItemProperty $ld -Name DumpFolder -Value $dumps -Type ExpandString
  Set-ItemProperty $ld -Name DumpType -Value 1 -Type DWord
  Set-ItemProperty $ld -Name DumpCount -Value 4 -Type DWord
} catch { "cannot ask Windows Error Reporting for dumps: $($_.Exception.Message)" }
$dbg = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Debuggers\x64'
$gflags = Join-Path $dbg 'gflags.exe'
if ($PageHeap -and (Test-Path $gflags)) {
  & $gflags /p /enable wexplorer.exe /full | Out-Host
  "page heap on for wexplorer.exe (memory figures include its guard pages)"
}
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
if ($PageHeap -and (Test-Path $gflags)) { & $gflags /p /disable wexplorer.exe | Out-Null }
$cdb = Join-Path $dbg 'cdb.exe'
$found = @(Get-ChildItem $dumps -Filter *.dmp -ErrorAction SilentlyContinue)
if ($found -and (Test-Path $cdb)) {
  foreach ($d in $found) {
    "---- $($d.Name): the crashing stack ----"
    $sym = "srv*$env:RUNNER_TEMP\symcache*https://msdl.microsoft.com/download/symbols;$PWD\target\release"
    & $cdb -z $d.FullName -y $sym -lines -c '.ecxr; kn 60; !analyze -v; q' 2>&1 |
      Select-String -NotMatch '^\s*$' | Select-Object -Last 160 | ForEach-Object { $_.Line }
  }
} elseif ($p.ExitCode -ne 0) {
  "no dump was written ($dumps)"
}
exit $p.ExitCode
