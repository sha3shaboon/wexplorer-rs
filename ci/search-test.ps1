# Instant file search (wex-search), in both modes.
#
# 1. The per-user indexer on a test folder: it lists it, follows creates,
#    renames and deletes, and answers in milliseconds.
# 2. The service, installed as setup installs it: it lists every fixed NTFS
#    drive's file table, follows the change journals, and answers each user
#    only with what that user can open. A standard account created for the
#    test asks too, and must not see a file in a folder only administrators
#    can open (not even that it exists).
#
# The service is left running for the shell's self-tests (Start and Files
# search); setup's test installs and removes it again later.
param([string]$Out = (Join-Path $PWD 'selftest-search'))
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$exe = (Resolve-Path 'target\release\wex-search.exe').Path
$failed = 0
$results = [ordered]@{}
function Check([string]$name, [bool]$ok, [string]$detail = '') {
  $script:results[$name] = @{ ok = $ok; detail = $detail }
  if ($ok) { "ok   $name $detail" } else { "FAIL $name $detail"; "::error::search: $name $detail"; $script:failed++ }
}

# Ask the index; the answer as an object (or $null).
function Ask([string]$q, [string]$scope = '', [int]$limit = 50) {
  $file = Join-Path $Out 'answer.json'
  Remove-Item $file -ErrorAction SilentlyContinue
  $a = @('--query', $q, '--limit', $limit, '--out', $file)
  if ($scope) { $a += @('--scope', $scope) }
  & $exe @a | Out-Null
  if (Test-Path $file) { Get-Content $file -Raw | ConvertFrom-Json } else { $null }
}

# Ask until `test` holds for the answer, up to `secs` seconds.
function AskUntil([string]$q, [scriptblock]$test, [double]$secs = 10) {
  $t0 = Get-Date
  do {
    $r = Ask $q
    if ($r -and (& $test $r)) { return @{ ok = $true; r = $r; s = ((Get-Date) - $t0).TotalSeconds } }
    Start-Sleep -Milliseconds 250
  } while (((Get-Date) - $t0).TotalSeconds -lt $secs)
  @{ ok = $false; r = $r; s = $secs }
}

function Paths($r) { @($r.hits | ForEach-Object { $_.path }) }
function Same($a, $b) { (@($a) -join '|') -eq (@($b) -join '|') }

$tag = 'wexq' + (Get-Random -Minimum 100000 -Maximum 999999)
$root = "C:\wex-search-test"
Remove-Item -Recurse -Force $root -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$root\public\deep\er", "$root\secret", "$root\out" | Out-Null
Set-Content "$root\public\deep\er\$tag-report.txt" 'report'
Set-Content "$root\public\$tag Quarterly Plan.docx" 'plan'
Set-Content "$root\secret\$tag-secret.txt" 'secret'
New-Item -ItemType Directory -Force "$root\public\$tag-folder" | Out-Null
# Only administrators and LocalSystem may open the secret folder.
icacls "$root\secret" /inheritance:r /grant:r '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-18:(OI)(CI)F' | Out-Null
# The test account writes its answers here.
icacls "$root\out" /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null

# --- 1. Per-user indexer ---------------------------------------------------
Get-Service WexSearch -ErrorAction SilentlyContinue | Out-Null
& $exe --uninstall | Out-Null
$user = Start-Process $exe -ArgumentList '--user', '--roots', $root -PassThru -WindowStyle Hidden
& $exe --wait-ready 60 --out "$Out\user-ready.json" | Out-Null
$ready = Get-Content "$Out\user-ready.json" -Raw | ConvertFrom-Json
Check 'user_indexer_ready' ($ready.ready -and $ready.mode -eq 'user' -and $ready.entries -ge 7) "$($ready.entries) names in $([int]$ready.ms) ms, covers $($ready.covers -join ', ') $($ready.error)"
$r = Ask $tag
Check 'user_finds_names' ($r.hits.Count -eq 4) "$((Paths $r) -join '; ')"
$r = Ask "$tag quarterly"
Check 'user_two_words' (Same (Paths $r) "$root\public\$tag Quarterly Plan.docx") "$((Paths $r) -join '; ')"
Set-Content "$root\public\$tag-fresh.txt" 'new'
$w = AskUntil "$tag-fresh" { param($r) $r.hits.Count -eq 1 }
Check 'user_sees_new_file' $w.ok "$([math]::Round($w.s, 2)) s"
Rename-Item "$root\public\$tag-fresh.txt" "$tag-renamed.txt"
$w = AskUntil "$tag-renamed" { param($r) $r.hits.Count -eq 1 }
$gone = (Ask "$tag-fresh").hits.Count -eq 0
Check 'user_follows_rename' ($w.ok -and $gone) "$([math]::Round($w.s, 2)) s"
Rename-Item "$root\public\deep" 'deeper'
$w = AskUntil "$tag-report" { param($r) (Paths $r) -contains "$root\public\deeper\er\$tag-report.txt" }
Check 'user_follows_folder_rename' $w.ok "$((Paths $w.r) -join '; ')"
Rename-Item "$root\public\deeper" 'deep'
Remove-Item "$root\public\$tag-renamed.txt"
$w = AskUntil "$tag-renamed" { param($r) $r.hits.Count -eq 0 }
Check 'user_follows_delete' $w.ok
$user | Stop-Process -Force
Start-Sleep -Milliseconds 500

# --- 2. The service ----------------------------------------------------------
$t0 = Get-Date
& $exe --install
Check 'service_installs' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
$svc = Get-CimInstance Win32_Service -Filter "Name='WexSearch'"
Check 'service_runs_as_localsystem' ($svc.State -eq 'Running' -and $svc.StartName -eq 'LocalSystem' -and $svc.StartMode -eq 'Auto') "$($svc.State) $($svc.StartName) $($svc.StartMode)"
& $exe --wait-ready 900 --out "$Out\service-ready.json" | Out-Null
$ready = Get-Content "$Out\service-ready.json" -Raw | ConvertFrom-Json
$secs = ((Get-Date) - $t0).TotalSeconds
Check 'service_lists_every_drive' ($ready.ready -and $ready.mode -eq 'service' -and $ready.entries -gt 100000 -and $ready.covers -contains 'C:\') "$($ready.entries) names on $($ready.covers -join ', ') in $([int]$secs) s $($ready.error)"

$r = Ask $tag
$p = Paths $r
Check 'admin_sees_everything' ($p -contains "$root\secret\$tag-secret.txt" -and $p -contains "$root\public\deep\er\$tag-report.txt" -and $p.Count -eq 4) "$($p -join '; ')"
$hit = $r.hits | Where-Object { $_.path -like '*report.txt' }
Check 'answers_have_size_and_date' ($hit.size -gt 0 -and $hit.modified -gt 0) "size $($hit.size), modified $($hit.modified)"
$r = Ask $tag "$root\public"
Check 'scope_keeps_to_folder' ((Paths $r).Count -eq 3 -and -not ((Paths $r) -like '*secret*')) "$((Paths $r) -join '; ')"
$r = Ask "$tag folder:"
Check 'folders_only' (Same (Paths $r) "$root\public\$tag-folder") "$((Paths $r) -join '; ')"
$r = Ask "$tag ext:docx"
$e = @(Paths $r)
Check 'extension_filter' ($e.Count -eq 1 -and $e[0] -like '*.docx') "$((Paths $r) -join '; ')"

# Live: the change journal.
Set-Content "$root\public\$tag-fresh.txt" 'new'
$w = AskUntil "$tag-fresh" { param($r) $r.hits.Count -eq 1 }
Check 'service_sees_new_file' $w.ok "$([math]::Round($w.s, 2)) s"
Rename-Item "$root\public\$tag-fresh.txt" "$tag-renamed.txt"
$w = AskUntil "$tag-renamed" { param($r) $r.hits.Count -eq 1 }
Check 'service_follows_rename' ($w.ok -and (Ask "$tag-fresh").hits.Count -eq 0) "$([math]::Round($w.s, 2)) s"
Rename-Item "$root\public\deep" 'deeper'
$w = AskUntil "$tag-report" { param($r) (Paths $r) -contains "$root\public\deeper\er\$tag-report.txt" }
Check 'service_follows_folder_rename' $w.ok "$((Paths $w.r) -join '; ')"
Remove-Item "$root\public\$tag-renamed.txt"
$w = AskUntil "$tag-renamed" { param($r) $r.hits.Count -eq 0 }
Check 'service_follows_delete' $w.ok

# Speed: what the service measures for an answer.
$times = @(1..15 | ForEach-Object { (Ask $tag).ms })
$common = @(1..5 | ForEach-Object { (Ask 'e').ms })
$median = ($times | Sort-Object)[7]
Check 'answers_in_milliseconds' ($median -lt 150) ("rare word: median {0:N1} ms; one letter: {1:N0} ms" -f $median, (($common | Sort-Object)[2]))

# --- A standard account asks -------------------------------------------------
$name = 'wexsearchtest'
$bytes = New-Object byte[] 18
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
# Letters and digits first: a password starting with '/' reads as an option to net user.
$pw = 'Wx' + ([Convert]::ToBase64String($bytes) -replace '[/+=]', 'q') + 'aA1!'
# Its output stays out of the log (an error would echo the password).
net user $name $pw /add /y 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Host "net user /add failed: exit $LASTEXITCODE" }
try {
  $cred = New-Object Management.Automation.PSCredential(".\$name", (ConvertTo-SecureString $pw -AsPlainText -Force))
  foreach ($q in @($tag, "$tag-secret")) {
    $file = "$root\out\" + ($q -replace '[^a-z0-9-]', '_') + '.json'
    $p = Start-Process $exe -ArgumentList '--query', "`"$q`"", '--out', "`"$file`"" -Credential $cred -WorkingDirectory "$root\out" -LoadUserProfile -WindowStyle Hidden -PassThru
    $p.WaitForExit(60000) | Out-Null
  }
  $all = Get-Content "$root\out\$tag.json" -Raw | ConvertFrom-Json
  $secret = Get-Content "$root\out\$tag-secret.json" -Raw | ConvertFrom-Json
  $p = Paths $all
  Check 'user_sees_what_they_can_open' ($p -contains "$root\public\deeper\er\$tag-report.txt" -and $p.Count -eq 3) "$($p -join '; ') $($all.error)"
  Check 'user_does_not_see_secret' (-not ($p -like '*secret*')) "$($p -join '; ')"
  Check 'nothing_said_about_secret' ($secret.hits.Count -eq 0 -and $secret.total -eq 0 -and -not $secret.more) "hits $($secret.hits.Count), total $($secret.total), more $($secret.more)"
} catch {
  Check 'standard_account_asks' $false "$_"
} finally {
  net user $name /delete | Out-Null
}

# The pipe answers only on this machine, and only its own server.
$pipe = Get-ChildItem '\\.\pipe\' | Where-Object Name -eq 'wexplorer-search'
Check 'pipe_exists' ([bool]$pipe)

Copy-Item "$env:SystemRoot\System32\config\systemprofile\AppData\Local\wexplorer\search\search.log" "$Out\service.log" -ErrorAction SilentlyContinue
$results | ConvertTo-Json -Depth 4 | Set-Content "$Out\results.json"
if ($failed) { "$failed search checks failed"; exit 1 }
"search: all checks passed"
