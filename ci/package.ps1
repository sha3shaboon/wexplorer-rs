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

Copy-Item target\release\wexplorer.exe, target\release\wex-taskmgr.exe, target\release\wex-media.exe, target\release\wex-search.exe, target\release\wex-downloads.exe, target\release\wex-lock.exe, target\release\wex_credprov.dll, target\release\wexplorer-setup.exe, README.md $out
Copy-Item -Recurse extension "$out\extension"
if (Test-Path target\release\ffmpeg) { Copy-Item -Recurse target\release\ffmpeg "$out\ffmpeg" }
Copy-Item scripts\*.ps1, scripts\*.cmd "$out\scripts"
Copy-Item deploy\*.ps1, deploy\*.cmd, deploy\autounattend.xml, deploy\media-associations.xml "$out\deploy"
Copy-Item config\default.toml "$out\config"
Copy-Item docs\DEPLOYMENT.md, docs\M9-TEST-PLAN.md, docs\M10-TEST-PLAN.md, docs\MATERIAL-TEST-PLAN.md, docs\SURFACE-TEST-PLAN.md, docs\M12-TEST-PLAN.md, docs\M12.5-TEST-PLAN.md, docs\MEDIA-ONLINE-TEST-PLAN.md, docs\M13-TEST-PLAN.md, docs\M23-TEST-PLAN.md, docs\M24-TEST-PLAN.md "$out\docs"
@"
wexplorer $version

wexplorer-setup.exe        install on this PC (double-click), for everyone or just you
scripts\try-now.cmd        try it in this session without installing (double-click)
deploy\wexplorer-iso.cmd   patch a Windows 11 ISO (double-click, or drop an ISO on it)

The Material look: colours from your wallpaper, Google Sans and Material
Symbols built in, taskbar islands with live weather, desktop widgets,
folder windows with a navigation rail, filter chips and a Cards view, and
a Settings app (Start > Settings, or wexplorer --settings) for all of it.
Surface mode makes it touch-first on tablets and 2-in-1s (by itself in
tablet posture, or the quick settings tile): larger, gestures, edge swipes.
wex-taskmgr.exe is the Task Manager; installed for everyone it opens for
Ctrl+Shift+Esc, Ctrl+Alt+Del and taskmgr.
wex-search.exe keeps the names of your files for instant search in Start and
in folder windows. Installed for everyone it is a service that indexes every
drive and shows each person only what they can open; otherwise each account
indexes its own folders.
wex-downloads.exe is the download manager: paste or drop a link, or type
"download <link>" in the palette (Alt+Space); several connections at once,
pause and resume that survive restarts, a speed limit and a schedule. The
island and its taskbar button show how it goes. For browser downloads, load
extension\ unpacked in Edge or Chrome (Extensions, Developer mode, Load
unpacked) or Firefox (about:debugging, Load Temporary Add-on); setup tells
the browsers where to find wex-downloads.exe.
wex-lock.exe is the lock screen (in progress): wex-lock --preview shows it on
your desktop, where nothing locks and no password is checked. As
administrator, wex-lock --install sets up its service and wex_credprov.dll,
and [lock] enabled = true in %ProgramData%\wexplorer\config.toml turns it
on; Windows' own sign-in always stays one tap away. wex-lock --uninstall
removes them.
wex-media.exe opens photos (with editing), video and music (with a library
of your Music folder); Space in a folder window is Quick Look. ffmpeg\
holds FFmpeg's LGPL DLLs it decodes with (see ffmpeg\README.txt).
Media online (Accounts in Media's rail): YouTube search, subscriptions and
playlists play in Media's own player through yt-dlp (Install yt-dlp on the
YouTube page fetches it from its GitHub releases), and download for offline
as video or sound only; Spotify's playlists and library drive whichever of
your devices plays (Spotify Connect, Premium). Sign-in needs your own
Google and Spotify client IDs: the Accounts page says where to make them.
Or by hand, in %APPDATA%\wexplorer\config.toml:
  [theme]    scheme = "tonal_spot"   or "vibrant", "expressive", "fidelity",
                                     "neutral" (Start's sparkle button cycles them)
  [taskbar]  style = "islands"       or "bar", "dock"
  [weather]  city = "Paris, France"  empty: Windows' location; enabled = false hides it
  [desktop]  widgets = true          the big clock, today card and focus timer
  [files]    view = "cards"          or "details", "tiles", "medium", "large", "extra-large"
  [surface]  mode = "auto"           or "on", "off"; scale = 1.25 (1.0 to 1.6)

See docs\M13-TEST-PLAN.md, docs\MEDIA-ONLINE-TEST-PLAN.md, docs\M12.5-TEST-PLAN.md, docs\M12-TEST-PLAN.md, docs\SURFACE-TEST-PLAN.md, docs\MATERIAL-TEST-PLAN.md, docs\M10-TEST-PLAN.md and docs\DEPLOYMENT.md.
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
