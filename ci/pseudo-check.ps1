# The pseudo-language check (M27): every string the shell drew during a
# tour in qps-ploc is bracketed and accented if it went through tr. The
# tour writes the ones with plain English left in untranslated.txt (the
# words, a tab, the string); this fails if any word is not in the list of
# names that are data (apps, files, brands), not text to translate.
param(
  [Parameter(Mandatory = $true)][string]$List,
  [Parameter(Mandatory = $true)][string]$Allow
)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path $List)) { "no ${List}: the tour did not write it"; exit 1 }
$set = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($line in Get-Content $Allow) {
  $t = $line.Trim()
  if ($t -and -not $t.StartsWith('#')) { [void]$set.Add($t) }
}
$bad = [System.Collections.Generic.List[string]]::new()
foreach ($line in Get-Content $List -Encoding UTF8) {
  if (-not $line) { continue }
  $words, $text = $line -split "`t", 2
  if ($set.Contains($text)) { continue }
  $left = @($words -split ' ' | Where-Object { $_ -and -not $set.Contains($_) })
  if ($left.Count -gt 0) { $bad.Add("$($left -join ' ')`t$text") }
}
$total = @(Get-Content $List -Encoding UTF8 | Where-Object { $_ }).Count
"$total drawn strings had plain English; $($bad.Count) not explained by $Allow"
$bad | Select-Object -First 300
if ($bad.Count -gt 0) { exit 1 }
