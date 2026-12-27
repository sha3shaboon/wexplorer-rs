<#
.SYNOPSIS
  Get wexplorer with one PowerShell command: download the latest release,
  check it, then try it now or install it.

.DESCRIPTION
  Try it in this session (Explorer comes back when you sign out or choose
  "Switch to Windows Explorer"):

    irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/try.ps1 | iex

  Install it for your account (it starts at your next sign-in):

    irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex

  Or ask which:

    irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/get.ps1 | iex

  Releases from 0.29.0 on carry the same three scripts as assets
  (.../releases/latest/download/try.ps1).

  The script downloads wexplorer-<version>-windows-x64.zip from the latest
  GitHub release, checks it against the SHA-256 published with it (and
  stops if they differ), unpacks it under %LOCALAPPDATA%\wexplorer-get, and
  then runs the package's own scripts\try-now.ps1 or wexplorer-setup.exe.
  It changes nothing else. Uninstall from Settings > Apps > wexplorer.

.PARAMETER Mode
  Try, Install (this account), InstallAll (every account; asks for
  administrator) or Ask. Defaults to the name of the file you ran.

.PARAMETER Version
  A release to get (0.29.0) in place of the latest.

.PARAMETER Package
  A release zip already on disk, in place of a download (its .sha256 next
  to it is checked when there is one).

.PARAMETER CheckOnly
  Download, check and unpack, say what would run, and stop.
#>
param(
    [ValidateSet('', 'Try', 'Install', 'InstallAll', 'Ask')][string]$Mode = '',
    [string]$Version = '',
    [string]$Package = '',
    [switch]$CheckOnly
)

# try.ps1 and install.ps1 are this file with this line changed.
$DefaultMode = 'Ask'

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Repo = 'sha3shaboon/wexplorer-rs'

function Say([string]$text) { Write-Host "wexplorer: $text" }
function Fail([string]$text) {
    Write-Host "wexplorer: $text" -ForegroundColor Red
    # Under "irm | iex" an exit would close the person's window: throw instead.
    throw $text
}

if (-not $Mode) { $Mode = $env:WEX_GET_MODE }
if (-not $Mode) { $Mode = $DefaultMode }

# Windows 11 22H2 or later, 64-bit.
$build = [int](Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber
if ($build -lt 22621) { Fail "needs Windows 11 22H2 or later (this is build $build)." }
if (-not [Environment]::Is64BitOperatingSystem) { Fail 'needs 64-bit Windows.' }

# Windows PowerShell 5.1 may not offer TLS 1.2 by default.
try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch {}

$root = Join-Path $env:LOCALAPPDATA 'wexplorer-get'
New-Item -ItemType Directory -Force $root | Out-Null

# GitHub sometimes answers 5xx for a moment: try a request three times.
function With-Retry([scriptblock]$request) {
    for ($i = 1; ; $i++) {
        try { return & $request }
        catch { if ($i -ge 3) { throw }; Start-Sleep -Seconds (2 * $i) }
    }
}
function Get-Hash([string]$path) { (Get-FileHash -Algorithm SHA256 $path).Hash.ToLowerInvariant() }
function Read-Published([string]$path) { ((Get-Content -Raw $path).Trim() -split '\s+')[0].ToLowerInvariant() }

if ($Package) {
    $zip = (Resolve-Path $Package).Path
    $sumFile = "$zip.sha256"
    if (Test-Path $sumFile) {
        if ((Get-Hash $zip) -ne (Read-Published $sumFile)) { Fail "$zip does not match its .sha256: not using it." }
        Say "checked $([IO.Path]::GetFileName($zip)) against its SHA-256."
    } else {
        Say "no .sha256 next to $zip; not checked."
    }
} else {
    $api = if ($Version) { "https://api.github.com/repos/$Repo/releases/tags/v$($Version.TrimStart('v'))" } else { "https://api.github.com/repos/$Repo/releases/latest" }
    Say 'looking up the release...'
    try { $release = With-Retry { Invoke-RestMethod -Uri $api -Headers @{ 'User-Agent' = 'wexplorer' } } }
    catch { Fail "cannot reach GitHub ($($_.Exception.Message))." }
    $asset = $release.assets | Where-Object { $_.name -like 'wexplorer-*-windows-x64.zip' } | Select-Object -First 1
    $sum = $release.assets | Where-Object { $_.name -eq "$($asset.name).sha256" } | Select-Object -First 1
    if (-not $asset) { Fail "release $($release.tag_name) has no Windows package." }
    if (-not $sum) { Fail "release $($release.tag_name) has no SHA-256 for its package: not using it." }
    $zip = Join-Path $root $asset.name
    $sumFile = "$zip.sha256"
    Say "downloading $($asset.name) ($([math]::Round($asset.size / 1MB)) MB)..."
    With-Retry { Invoke-WebRequest -Uri $sum.browser_download_url -OutFile $sumFile -UseBasicParsing -Headers @{ 'User-Agent' = 'wexplorer' } }
    With-Retry { Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip -UseBasicParsing -Headers @{ 'User-Agent' = 'wexplorer' } }
    $want = Read-Published $sumFile
    $got = Get-Hash $zip
    if ($got -ne $want) {
        Remove-Item -Force $zip -ErrorAction SilentlyContinue
        Fail "the download does not match the published SHA-256 (got $got, expected $want): removed it, nothing was run."
    }
    Say "checked against the published SHA-256 ($want)."
}

# Unpack to a folder named after the package and its hash. Run again, the
# same package is used from there: it may be running (try mode), so it is
# never deleted from under itself.
$name = [IO.Path]::GetFileNameWithoutExtension($zip) -replace '-windows-x64$', ''
$dest = Join-Path $root "$name-$((Get-Hash $zip).Substring(0, 12))"
$complete = Join-Path $dest '.unpacked'
if (Test-Path $complete) {
    Say "already unpacked to $dest"
} else {
    if (Test-Path $dest) { Remove-Item -Recurse -Force $dest -ErrorAction SilentlyContinue }
    if (Test-Path $dest) { $dest = "$dest-$(Get-Random)"; $complete = Join-Path $dest '.unpacked' }
    $stage = Join-Path $root "unpacking-$(Get-Random)"
    Expand-Archive -Path $zip -DestinationPath $stage -Force
    $inner = @(Get-Item $stage) + @(Get-ChildItem $stage -Directory) | Where-Object { Test-Path (Join-Path $_.FullName 'wexplorer.exe') } | Select-Object -First 1
    if (-not $inner) {
        Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
        Fail 'the package has no wexplorer.exe.'
    }
    Move-Item -LiteralPath $inner.FullName -Destination $dest
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue }
    New-Item -ItemType File -Force $complete | Out-Null
    Say "unpacked to $dest"
}
$exe = Join-Path $dest 'wexplorer.exe'
$setup = Join-Path $dest 'wexplorer-setup.exe'
$tryScript = Join-Path $dest 'scripts\try-now.ps1'

if ($Mode -eq 'Ask') {
    Write-Host ''
    Write-Host '  [T] Try it now, in this session (Explorer comes back when you sign out)'
    Write-Host '  [I] Install it for me (starts at my next sign-in)'
    Write-Host '  [E] Install it for everyone on this PC (asks for administrator)'
    Write-Host '  [Q] Quit'
    $answer = (Read-Host 'Choose').Trim().ToUpperInvariant()
    $Mode = switch ($answer) { 'T' { 'Try' } 'I' { 'Install' } 'E' { 'InstallAll' } default { 'Quit' } }
    if ($Mode -eq 'Quit') { Say "nothing run. The package stays in $dest"; return }
}

# Scripts in the package run even where script policy blocks them: the
# person asked for this, and they come from the checked package.
$hostExe = (Get-Process -Id $PID).Path
if (-not $hostExe -or $hostExe -notmatch '(powershell|pwsh)\.exe$') { $hostExe = 'powershell.exe' }

switch ($Mode) {
    'Try' {
        if ($CheckOnly) { Say "would try: $tryScript"; & $hostExe -NoProfile -ExecutionPolicy Bypass -File $tryScript -CheckOnly; return }
        Say 'starting wexplorer in place of Explorer for this session...'
        & $hostExe -NoProfile -ExecutionPolicy Bypass -File $tryScript
    }
    { $_ -in 'Install', 'InstallAll' } {
        $argv = @('--install', $(if ($Mode -eq 'InstallAll') { '--all-users' } else { '--user' }), '--quiet')
        if ($CheckOnly) { Say "would install: $setup $($argv -join ' ')"; return }
        Say "installing ($(if ($Mode -eq 'InstallAll') { 'every account' } else { 'this account' }))..."
        $p = Start-Process -FilePath $setup -ArgumentList $argv -Wait -PassThru
        switch ($p.ExitCode) {
            0 {
                Say 'installed. It starts the next time you sign in; Settings > Apps > wexplorer uninstalls it.'
                $now = Read-Host 'Sign out now to start it? [y/N]'
                if ($now.Trim().ToLowerInvariant() -eq 'y') { & shutdown.exe /l }
            }
            1223 { Fail 'administrator rights were declined; nothing was installed.' }
            default { Fail "setup failed (exit code $($p.ExitCode)). Run $setup for details." }
        }
    }
}
