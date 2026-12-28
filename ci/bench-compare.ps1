# Speed against Explorer: puts wex-bench's two result files side by side
# (Markdown), for the job summary and bench\comparison.md.
param([string]$Dir = (Join-Path $PWD 'bench'))
$ErrorActionPreference = 'Stop'
$e = Get-Content (Join-Path $Dir 'explorer.json') -Raw | ConvertFrom-Json
$w = Get-Content (Join-Path $Dir 'wexplorer.json') -Raw | ConvertFrom-Json
function Ms($v) { if ($null -eq $v) { 'did not show' } else { '{0:N0} ms' -f $v } }
function Times($v) { if ($null -eq $v.e -or $null -eq $v.w -or $v.w -le 0) { '' } else { '{0:N1}x' -f ($v.e / $v.w) } }
$rows = @(
  @('Start (Win), first frame', $e.start.warm_first, $w.start.warm_first),
  @('Start, opening over', $e.start.warm_settled, $w.start.warm_settled),
  @('Start, first time', $e.start.cold_first, $w.start.cold_first),
  @('Files (Win+E), first frame', $e.files.warm_first, $w.files.warm_first),
  @('Files, opening over', $e.files.warm_settled, $w.files.warm_settled),
  @('Files, first time', $e.files.cold_first, $w.files.cold_first),
  @('Alt+Tab, first frame', $e.alt_tab.warm_first, $w.alt_tab.warm_first),
  @('Alt+Tab, opening over', $e.alt_tab.warm_settled, $w.alt_tab.warm_settled)
)
$md = @()
$md += '| | Explorer | wexplorer | Explorer / wexplorer |'
$md += '|---|---:|---:|---:|'
foreach ($r in $rows) { $md += "| $($r[0]) | $(Ms $r[1]) | $(Ms $r[2]) | $(Times @{ e = $r[1]; w = $r[2] }) |" }
$md += "| Private memory | $('{0:N0} MB' -f $e.memory.private_mb) | $('{0:N0} MB' -f $w.memory.private_mb) | $(Times @{ e = $e.memory.private_mb; w = $w.memory.private_mb }) |"
$md += "| Working set | $('{0:N0} MB' -f $e.memory.working_set_mb) | $('{0:N0} MB' -f $w.memory.working_set_mb) | $(Times @{ e = $e.memory.working_set_mb; w = $w.memory.working_set_mb }) |"
$md += ''
$md += "Medians of $($e.start.runs - 1) presses after the first, measured from outside by wex-bench on the same runner ($($e.screen) work area): from the key press to the first changed look at the screen, and to the last change before it kept still. One look at the screen took about $($w.look_ms) ms (Explorer's turn: $($e.look_ms) ms). Missed presses (nothing shown in 4 s): Explorer $($e.start.missed + $e.files.missed + $e.alt_tab.missed), wexplorer $($w.start.missed + $w.files.missed + $w.alt_tab.missed)."
$md += ''
$md += 'Memory, by process: Explorer ' + (($e.memory.processes | ForEach-Object { "$($_.name) $('{0:N0}' -f $_.private_mb) MB" }) -join ', ') + '; wexplorer ' + (($w.memory.processes | ForEach-Object { "$($_.name) $('{0:N0}' -f $_.private_mb) MB" }) -join ', ') + ' (private).'
$text = $md -join "`n"
Set-Content (Join-Path $Dir 'comparison.md') $text
$text
if ($env:GITHUB_STEP_SUMMARY) { "## Speed against Explorer`n`n$text`n" | Add-Content $env:GITHUB_STEP_SUMMARY }
