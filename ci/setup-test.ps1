# CI only: wexplorer-setup.exe on this running Windows. Install for everyone,
# update while wexplorer runs from the install folder, uninstall through the
# copy Settings > Apps would run, then the same for one account.
$ErrorActionPreference = 'Stop'
$failed = 0
function Check([string]$name, [bool]$ok, [string]$detail = '') {
    Write-Host ("{0} {1} {2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail)
    if (-not $ok) { $script:failed++ }
}
$repo = Split-Path $PSScriptRoot -Parent
$built = Join-Path $repo 'target\release\wexplorer.exe'
# Alone in a folder: the wexplorer.exe it installs must be the one built into it.
$tmp = Join-Path $env:RUNNER_TEMP 'setuptest'
Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $tmp | Out-Null
$setup = Join-Path $tmp 'wexplorer-setup.exe'
Copy-Item (Join-Path $repo 'target\release\wexplorer-setup.exe') $setup

function Invoke-Setup([string]$Exe, [string[]]$SetupArgs) {
    # A windowed program: PowerShell would not wait for it with &. Its output
    # goes to the redirected file.
    $log = Join-Path $tmp 'setup-out.txt'
    $p = Start-Process -FilePath $Exe -ArgumentList $SetupArgs -Wait -PassThru -RedirectStandardOutput $log
    Get-Content $log -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "    | $_" }
    $script:lastOut = (Get-Content $log -Raw -ErrorAction SilentlyContinue)
    $p.ExitCode
}
function Get-Value([string]$Path, [string]$Name) {
    (Get-ItemProperty -LiteralPath $Path -ErrorAction SilentlyContinue).$Name
}
function Test-DefaultHive([bool]$Expect) {
    $hive = Join-Path (& { $d = Get-Value 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList' 'Default'; [Environment]::ExpandEnvironmentVariables($d) }) 'NTUSER.DAT'
    reg load HKLM\WEXCHK_DEF $hive | Out-Null
    try {
        $cmd = Get-Value 'HKLM:\WEXCHK_DEF\Software\Classes\Folder\shell\open\command' '(default)'
        if ($Expect) { Check 'new accounts: folder handler' ($cmd -like '*wexplorer.exe" --open "%1"') "$cmd" }
        else { Check 'new accounts: folder handler removed' (-not $cmd) "$cmd" }
    } finally {
        [GC]::Collect(); [GC]::WaitForPendingFinalizers()
        reg unload HKLM\WEXCHK_DEF | Out-Null
    }
}

$pf = Join-Path $env:ProgramFiles 'wexplorer'
$winlogon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
$entry = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\wexplorer'
$before = Get-Value $winlogon 'Shell'
Write-Host "Shell before: $before"
$edgeKey = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\EdgeUI'
$edgeBefore = Get-Value $edgeKey 'AllowEdgeSwipe'
$ifeo = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe'
$taskmgrBefore = Get-Value $ifeo 'Debugger'

# --- For everyone ------------------------------------------------------------------
$code = Invoke-Setup $setup @('--install', '--all-users', '--quiet')
Check 'install for everyone' ($code -eq 0) "exit $code"
Check 'exe installed (the built one)' ((Get-FileHash "$pf\wexplorer.exe").Hash -eq (Get-FileHash $built).Hash)
Check 'setup copied' (Test-Path "$pf\wexplorer-setup.exe")
Check 'scripts' (Test-Path "$pf\scripts\uninstall-shell.ps1")
Check 'VERSION.txt' ((Get-Content "$pf\VERSION.txt" | Select-Object -First 1) -like 'wexplorer *')
Check 'machine config' (Test-Path "$env:ProgramData\wexplorer\config.toml")
$shell = Get-Value $winlogon 'Shell'
Check 'Winlogon shell' ($shell -eq "`"$pf\wexplorer.exe`"") $shell
Check 'edge swipes to wexplorer' ((Get-Value $edgeKey 'AllowEdgeSwipe') -eq 0) "$(Get-Value $edgeKey 'AllowEdgeSwipe')"
Check 'Task Manager installed (the built one)' ((Get-FileHash "$pf\wex-taskmgr.exe").Hash -eq (Get-FileHash (Join-Path $repo 'target\release\wex-taskmgr.exe')).Hash)
$dbg = Get-Value $ifeo 'Debugger'
Check 'taskmgr.exe opens wexplorer''s Task Manager' ($dbg -eq "`"$pf\wex-taskmgr.exe`"") "$dbg"
# Windows itself starts it for taskmgr.exe (as for Ctrl+Shift+Esc).
Start-Process "$env:windir\System32\Taskmgr.exe" -ErrorAction SilentlyContinue
$tm = $null
for ($i = 0; $i -lt 20 -and -not $tm; $i++) { Start-Sleep -Milliseconds 500; $tm = Get-Process wex-taskmgr -ErrorAction SilentlyContinue }
Check 'taskmgr.exe starts wex-taskmgr.exe' ([bool]$tm) "$(($tm | ForEach-Object { $_.Path }) -join ', ')"
Start-Sleep -Seconds 2
$second = Start-Process "$pf\wex-taskmgr.exe" -PassThru
$second.WaitForExit(10000) | Out-Null
Check 'a second Task Manager shows the first' ($second.HasExited -and @(Get-Process wex-taskmgr -ErrorAction SilentlyContinue).Count -eq 1) "exited: $($second.HasExited)"
Get-Process wex-taskmgr, Taskmgr -ErrorAction SilentlyContinue | Stop-Process -Force
Check 'Media installed (the built one)' ((Get-FileHash "$pf\wex-media.exe").Hash -eq (Get-FileHash (Join-Path $repo 'target\release\wex-media.exe')).Hash)
Check 'FFmpeg installed' ((Test-Path "$pf\ffmpeg\avcodec-61.dll") -and (Test-Path "$pf\ffmpeg\LICENSE.txt"))
$mcmd = Get-Value 'HKLM:\SOFTWARE\Classes\wexplorer.Media.Video\shell\open\command' '(default)'
Check 'Media ProgID' ($mcmd -eq "`"$pf\wex-media.exe`" `"%1`"") "$mcmd"
Check 'Media in Default apps' ((Get-Value 'HKLM:\SOFTWARE\RegisteredApplications' 'wexplorer Media') -eq 'Software\wexplorer\Media\Capabilities')
Check 'Media offered for .mkv' ((Get-Value 'HKLM:\SOFTWARE\wexplorer\Media\Capabilities\FileAssociations' '.mkv') -eq 'wexplorer.Media.Video')
Check 'Downloads installed (the built one)' ((Get-FileHash "$pf\wex-downloads.exe").Hash -eq (Get-FileHash (Join-Path $repo 'target\release\wex-downloads.exe')).Hash)
Check 'browser extension beside it' ((Test-Path "$pf\extension\manifest.json") -and (Test-Path "$pf\extension\background.js"))
foreach ($b in @('Google\Chrome', 'Microsoft\Edge', 'Mozilla')) {
  $hm = Get-Value "HKLM:\SOFTWARE\$b\NativeMessagingHosts\com.wexplorer.downloads" '(default)'
  $ok = $hm -and (Test-Path $hm) -and ((Get-Content $hm -Raw | ConvertFrom-Json).path -eq "$pf\wex-downloads.exe")
  Check "native messaging host for $b" $ok "$hm"
}
Check 'Downloads in Start' (Test-Path "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Downloads (wexplorer).lnk")
# The host as a browser starts it: a ping, answered on stdout.
$hostOut = Join-Path $env:TEMP 'wex-host-out.bin'
$hostIn = Join-Path $env:TEMP 'wex-host-in.bin'
$ping = [Text.Encoding]::UTF8.GetBytes('{"type":"ping"}')
[IO.File]::WriteAllBytes($hostIn, [BitConverter]::GetBytes([int]$ping.Length) + $ping)
$hp = Start-Process "$pf\wex-downloads.exe" -ArgumentList 'chrome-extension://kmcpheiflcbcfailhbbkkpeklfifjgaa/' -RedirectStandardInput $hostIn -RedirectStandardOutput $hostOut -PassThru -WindowStyle Hidden
$hp.WaitForExit(15000) | Out-Null
$raw = if (Test-Path $hostOut) { [IO.File]::ReadAllBytes($hostOut) } else { @() }
$reply = if ($raw.Length -gt 4) { [Text.Encoding]::UTF8.GetString($raw, 4, $raw.Length - 4) } else { '' }
Check 'native messaging host answers' ($reply -like '*"ok":true*') "$reply"
$svc = Get-CimInstance Win32_Service -Filter "Name='WexSearch'"
Check 'search service installed and running' ($svc -and $svc.State -eq 'Running' -and $svc.PathName -eq "`"$pf\wex-search.exe`" --service" -and $svc.StartName -eq 'LocalSystem') "$($svc.State) $($svc.PathName) $($svc.StartName)"
Check 'search service starts with Windows' ($svc -and $svc.StartMode -eq 'Auto') "$($svc.StartMode)"
$lockSvc = Get-CimInstance Win32_Service -Filter "Name='WexLock'"
Check 'lock screen service installed and running' ($lockSvc -and $lockSvc.State -eq 'Running' -and $lockSvc.PathName -eq "`"$pf\wex-lock.exe`" --service" -and $lockSvc.StartName -eq 'LocalSystem') "$($lockSvc.State) $($lockSvc.PathName) $($lockSvc.StartName)"
$credClsid = 'HKLM:\SOFTWARE\Classes\CLSID\{53C1C353-3F8C-489F-A088-8837D2E5EC80}'
Check 'credential provider beside it' ((Get-Value "$credClsid\InprocServer32" '(default)') -eq "$pf\wex_credprov.dll")
Check 'lock screen off until switched on' (-not (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\{53C1C353-3F8C-489F-A088-8837D2E5EC80}'))
Check 'previous shell kept' ((Get-Value 'HKLM:\SOFTWARE\wexplorer' 'PreviousShell') -eq $before)
Check 'Settings > Apps entry' ((Get-Value $entry 'UninstallString') -eq "`"$pf\wexplorer-setup.exe`" --uninstall") (Get-Value $entry 'DisplayVersion')
$cmd = Get-Value 'HKCU:\Software\Classes\Folder\shell\open\command' '(default)'
Check 'this account: folder handler' ($cmd -eq "`"$pf\wexplorer.exe`" --open `"%1`"") "$cmd"
Test-DefaultHive $true
$code = Invoke-Setup $setup @('--status')
Check 'status' (($code -eq 0) -and ("$lastOut" -like '*For everyone*')) "exit $code"

# --- Update while wexplorer runs from the install folder ------------------------------
# (A dev-mode shell next to explorer.exe, as on a PC where it is in use.) The
# installed copy is made an "older version" first: a byte appended after the PE
# image, which still runs. Identical files are left alone by setup.
[IO.File]::AppendAllText("$pf\wexplorer.exe", 'x')
$running = Start-Process "$pf\wexplorer.exe" -ArgumentList '--dev' -PassThru
Start-Sleep -Seconds 4
Check 'installed wexplorer running' (-not $running.HasExited)
$code = Invoke-Setup $setup @('--install', '--quiet')
Check 'update while running' ($code -eq 0) "exit $code"
Check 'running exe set aside' (@(Get-ChildItem "$pf\wexplorer.exe.old*").Count -ge 1)
Check 'new exe in place' (Test-Path "$pf\wexplorer.exe")
$svc = Get-CimInstance Win32_Service -Filter "Name='WexSearch'"
Check 'search service running again after the update' ($svc -and $svc.State -eq 'Running') "$($svc.State)"
Get-CimInstance Win32_Process -Filter "Name='wexplorer.exe'" | Where-Object { $_.ExecutablePath -like "$pf\*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
Start-Sleep -Seconds 2

# --- Uninstall, as Settings > Apps runs it ---------------------------------------------
$code = Invoke-Setup "$pf\wexplorer-setup.exe" @('--uninstall', '--quiet')
Check 'uninstall' ($code -eq 0) "exit $code"
$shell = Get-Value $winlogon 'Shell'
Check 'shell restored' ($shell -eq $before) "$shell"
$edgeAfter = Get-Value $edgeKey 'AllowEdgeSwipe'
Check 'edge swipes restored' ("$edgeAfter" -eq "$edgeBefore") "before '$edgeBefore', after '$edgeAfter'"
$taskmgrAfter = Get-Value $ifeo 'Debugger'
Check 'Windows'' Task Manager restored' ("$taskmgrAfter" -eq "$taskmgrBefore") "before '$taskmgrBefore', after '$taskmgrAfter'"
Check 'entry removed' (-not (Test-Path $entry))
Check 'search service removed' (-not (Get-Service WexSearch -ErrorAction SilentlyContinue))
Check 'lock screen service removed' (-not (Get-Service WexLock -ErrorAction SilentlyContinue))
Check 'credential provider unregistered' (-not (Test-Path $credClsid))
Check 'native messaging hosts removed' (-not (Test-Path 'HKLM:\SOFTWARE\Google\Chrome\NativeMessagingHosts\com.wexplorer.downloads') -and -not (Test-Path 'HKLM:\SOFTWARE\Mozilla\NativeMessagingHosts\com.wexplorer.downloads'))
Check 'Downloads gone from Start' (-not (Test-Path "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Downloads (wexplorer).lnk"))
Check 'Media unregistered' (-not (Test-Path 'HKLM:\SOFTWARE\Classes\wexplorer.Media.Video') -and -not (Get-Value 'HKLM:\SOFTWARE\RegisteredApplications' 'wexplorer Media'))
Check 'state removed' (-not (Test-Path 'HKLM:\SOFTWARE\wexplorer'))
Check 'this account: folder handler removed' (-not (Test-Path 'HKCU:\Software\Classes\Folder\shell\open\command'))
Test-DefaultHive $false
Check 'files removed (setup itself goes at restart)' (-not (Test-Path "$pf\wexplorer.exe"))
Check 'unchanged machine config removed' (-not (Test-Path "$env:ProgramData\wexplorer\config.toml"))

# --- For one account -------------------------------------------------------------------
$ud = Join-Path $env:LOCALAPPDATA 'Programs\wexplorer'
$code = Invoke-Setup $setup @('--install', '--user', '--quiet')
Check 'install for me' ($code -eq 0) "exit $code"
Check 'per-account files' (Test-Path "$ud\wexplorer.exe")
$ushell = Get-Value 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon' 'Shell'
Check 'per-account shell' ($ushell -eq "`"$ud\wexplorer.exe`"") "$ushell"
Check 'per-account entry' (Test-Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\wexplorer')
Check 'machine shell untouched' ((Get-Value $winlogon 'Shell') -eq $before)
$code = Invoke-Setup $setup @('--uninstall', '--quiet')
Check 'uninstall for me' ($code -eq 0) "exit $code"
Check 'per-account shell removed' (-not (Get-Value 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon' 'Shell'))
Check 'per-account files removed' (-not (Test-Path "$ud\wexplorer.exe"))
Check 'per-account entry removed' (-not (Test-Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\wexplorer'))
$code = Invoke-Setup $setup @('--status')
Check 'status: not installed' ($code -eq 3) "exit $code"

if ($failed) { throw "$failed setup checks failed" }
Write-Host 'setup: all checks passed'
