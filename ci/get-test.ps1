# The one-command installer (scripts\get.ps1): from Windows PowerShell and
# PowerShell 7 it checks a package against its SHA-256, unpacks it and finds
# what to run for each mode; it refuses a package that does not match; and
# it gets the latest published release from GitHub.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$work = Join-Path $env:RUNNER_TEMP 'get-test'
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $work, "$work\bad" | Out-Null
$zip = Join-Path $work "wexplorer-$version-windows-x64.zip"
Compress-Archive -Path "dist\wexplorer-$version" -DestinationPath $zip
"$((Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($zip))" | Set-Content -Encoding ascii "$zip.sha256"
# A package changed after its hash was published.
$bad = Join-Path "$work\bad" ([IO.Path]::GetFileName($zip))
Copy-Item $zip $bad
Copy-Item "$zip.sha256" "$bad.sha256"
[IO.File]::AppendAllText($bad, 'x')

$failed = $false
function Run($ps, $argv, $expect, $wantOk) {
    $said = & $ps -NoProfile -ExecutionPolicy Bypass -File scripts\get.ps1 @argv 2>&1 | Out-String
    $ok = (($LASTEXITCODE -eq 0) -eq $wantOk) -and $said -match $expect
    "{0,-15} {1,-60} {2}" -f $ps, ($argv -join ' '), $(if ($ok) { 'ok' } else { 'FAILED' })
    if (-not $ok) { $said.Trim(); $script:failed = $true }
}
foreach ($ps in 'powershell.exe', 'pwsh.exe') {
    Run $ps @('-Package', $zip, '-Mode', 'Try', '-CheckOnly') 'would try' $true
    Run $ps @('-Package', $zip, '-Mode', 'Install', '-CheckOnly') 'would install: .*--install --user' $true
    Run $ps @('-Package', $zip, '-Mode', 'InstallAll', '-CheckOnly') 'would install: .*--all-users' $true
    Run $ps @('-Package', $bad, '-Mode', 'Try', '-CheckOnly') 'does not match' $false
}
# scripts\try.ps1 and scripts\install.ps1 (the README's commands) run
# get.ps1 in their mode, here the local copy.
$env:WEX_GET_PS1 = Join-Path $repo 'scripts\get.ps1'
foreach ($ps in 'powershell.exe', 'pwsh.exe') {
    foreach ($w in @(@('try', 'would try'), @('install', 'would install: .*--install --user'))) {
        $said = & $ps -NoProfile -ExecutionPolicy Bypass -File "scripts\$($w[0]).ps1" -Package $zip -CheckOnly 2>&1 | Out-String
        $ok = $LASTEXITCODE -eq 0 -and $said -match $w[1]
        "{0,-15} {1,-60} {2}" -f $ps, "scripts\$($w[0]).ps1", $(if ($ok) { 'ok' } else { 'FAILED' })
        if (-not $ok) { $said.Trim(); $failed = $true }
    }
}
# The same through "| iex", as the README runs them: nothing can be passed
# in that way, so a stand-in for get.ps1 shows what each would run.
$stub = Join-Path $work 'stub-get.ps1'
Set-Content -Path $stub -Value 'param([string]$Mode) "stand-in got mode $Mode"'
$env:WEX_GET_PS1 = $stub
foreach ($ps in 'powershell.exe', 'pwsh.exe') {
    foreach ($w in @(@('try', 'Try'), @('install', 'Install'))) {
        $said = & $ps -NoProfile -ExecutionPolicy Bypass -Command "Get-Content -Raw scripts\$($w[0]).ps1 | Invoke-Expression" 2>&1 | Out-String
        $ok = $LASTEXITCODE -eq 0 -and $said -match "stand-in got mode $($w[1])\b"
        "{0,-15} {1,-60} {2}" -f $ps, "scripts\$($w[0]).ps1 | iex", $(if ($ok) { 'ok' } else { 'FAILED' })
        if (-not $ok) { $said.Trim(); $failed = $true }
    }
}
# Run twice, the same package is used again from its folder, even while
# something in it is running.
$env:WEX_GET_PS1 = Join-Path $repo 'scripts\get.ps1'
$first = & pwsh.exe -NoProfile -File scripts\get.ps1 -Package $zip -Mode Try -CheckOnly 2>&1 | Out-String
$dir = [regex]::Match($first, 'unpacked to (\S+)').Groups[1].Value
$held = [IO.File]::Open((Join-Path $dir 'wexplorer.exe'), 'Open', 'Read', 'Read')
$again = & pwsh.exe -NoProfile -File scripts\get.ps1 -Package $zip -Mode Try -CheckOnly 2>&1 | Out-String
$held.Close()
$ok = $LASTEXITCODE -eq 0 -and $again -match 'already unpacked to' -and $again -match 'would try'
"{0,-15} {1,-60} {2}" -f 'pwsh.exe', 'the same package again, while in use', $(if ($ok) { 'ok' } else { 'FAILED' })
if (-not $ok) { $first.Trim(); $again.Trim(); $failed = $true }
Remove-Item Env:WEX_GET_PS1
# The wrappers fetch get.ps1 from the default branch, which must serve it.
# Three tries: raw.githubusercontent.com sometimes answers 503 for a moment.
$live = $null
for ($i = 1; $i -le 3 -and -not $live; $i++) {
    try { $live = Invoke-RestMethod -UseBasicParsing 'https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/get.ps1' }
    catch { "fetching get.ps1 from the default branch, try ${i}: $($_.Exception.Message)"; Start-Sleep -Seconds (5 * $i) }
}
if ($live -notmatch 'DefaultMode') { 'the default branch does not serve scripts/get.ps1'; $failed = $true } else { 'default branch serves get.ps1: ok' }
# The latest published release, downloaded and checked for real.
Run 'pwsh.exe' @('-Mode', 'Try', '-CheckOnly') 'checked against the published SHA-256' $true
# try.ps1 and install.ps1 are made from get.ps1 by changing one line.
$line = (Select-String -Path scripts\get.ps1 -Pattern "^\`$DefaultMode = 'Ask'$").Count
"default mode line: $line"
if ($line -ne 1) { $failed = $true }
if ($failed) { exit 1 }
