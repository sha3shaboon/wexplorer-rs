# Crash reports: each program crashes on purpose, once by a Rust panic and
# once by an access violation, and must leave a report (.json) and a dump
# (.dmp) in WEX_CRASH_DIR. Without WEX_CRASH_TEST=1 the switch does nothing.
param([string]$Out = (Join-Path $PWD 'selftest-crash'))
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$failed = 0
# No Windows Error Reporting dialog or notification for these deliberate crashes.
$wer = 'HKCU:\Software\Microsoft\Windows\Windows Error Reporting'
if (-not (Test-Path $wer)) { New-Item $wer | Out-Null }
Set-ItemProperty $wer -Name DontShowUI -Value 1 -Type DWord
$summary = @()
foreach ($exe in 'wexplorer', 'wex-taskmgr', 'wex-media') {
  # Without the opt-in variable, nothing happens.
  $env:WEX_CRASH_TEST = $null
  $dir = Join-Path $Out "$exe-off"
  $env:WEX_CRASH_DIR = $dir
  $p = Start-Process "target\release\$exe.exe" -ArgumentList '--crash-test', 'panic' -PassThru
  if (-not $p.WaitForExit(30000)) { $p | Stop-Process -Force }
  $files = @(Get-ChildItem $dir -ErrorAction SilentlyContinue)
  if ($files.Count -ne 0 -or $p.ExitCode -ne 3) {
    "::error::$exe --crash-test without WEX_CRASH_TEST=1: exit $($p.ExitCode), $($files.Count) files"
    $failed++
  }
  foreach ($kind in 'panic', 'exception') {
    $dir = Join-Path $Out "$exe-$kind"
    $env:WEX_CRASH_TEST = '1'
    $env:WEX_CRASH_DIR = $dir
    $p = Start-Process "target\release\$exe.exe" -ArgumentList '--crash-test', $kind -PassThru
    if (-not $p.WaitForExit(60000)) { "$exe $kind still running; stopping it"; $p | Stop-Process -Force }
    $json = @(Get-ChildItem $dir -Filter *.json -ErrorAction SilentlyContinue)
    $dmp = @(Get-ChildItem $dir -Filter *.dmp -ErrorAction SilentlyContinue)
    $ok = $json.Count -eq 1 -and $dmp.Count -eq 1 -and $dmp[0].Length -gt 10000
    $detail = ''
    if ($json.Count -eq 1) {
      $r = Get-Content $json[0].FullName -Raw | ConvertFrom-Json
      $expected = if ($kind -eq 'panic') { 'panic' } else { 'exception' }
      if ($r.kind.type -ne $expected -or $r.app -ne $exe) { $ok = $false }
      if ($kind -eq 'exception' -and [uint64]$r.kind.code -ne 3221225477) { $ok = $false }
      $detail = "$($r.kind.type) '$($r.message)' at $($r.location)"
    }
    $line = "{0,-12} {1,-9} exit 0x{2:X8}  json {3}  dmp {4} ({5:N0} bytes)  {6}  {7}" -f $exe, $kind, $p.ExitCode, $json.Count, $dmp.Count,
      ($(if ($dmp.Count) { $dmp[0].Length } else { 0 })), $(if ($ok) { 'ok' } else { 'FAILED' }), $detail
    $line
    $summary += $line
    if (-not $ok) {
      $failed++
      Get-ChildItem $dir -ErrorAction SilentlyContinue | Format-Table Name, Length
      if ($json.Count) { Get-Content $json[0].FullName }
    }
  }
}
$env:WEX_CRASH_TEST = $null
$env:WEX_CRASH_DIR = $null
$summary | Set-Content (Join-Path $Out 'summary.txt')
if ($failed) { "$failed crash checks failed"; exit 1 }
"every crash left a report and a dump"
