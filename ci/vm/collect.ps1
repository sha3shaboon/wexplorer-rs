# CI only: runs in the test VM at the first sign-in (HKLM Run, started by
# wexplorer as the shell). Exercises the shell a little, writes what it finds
# and screenshots to the disk labelled WEXRESULTS, then shuts the VM down.

$ErrorActionPreference = 'Continue'
$vol = $null
for ($i = 0; $i -lt 30 -and -not $vol; $i++) {
    $vol = Get-Volume | Where-Object FileSystemLabel -eq 'WEXRESULTS' | Select-Object -First 1
    if (-not $vol) { Start-Sleep 2 }
}
$out = if ($vol) { "$($vol.DriveLetter):\" } else { 'C:\wexci\out\' }
New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $out 'collect.log'
function Log([string]$m) { "$(Get-Date -Format o) $m" | Out-File -Append -Encoding utf8 $log }
Log "collector started as $env:USERNAME, results on $out"

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Wex -Name Keys -MemberDefinition @'
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, System.UIntPtr extra);
'@
function Shot([string]$name) {
    try {
        $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
        $bmp.Save((Join-Path $out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $g.Dispose(); $bmp.Dispose()
        Log "screenshot $name"
    } catch { Log "screenshot $name failed: $_" }
}
function Key([byte]$vk, [switch]$Up) { [Wex.Keys]::keybd_event($vk, 0, $(if ($Up) { 2 } else { 0 }), [UIntPtr]::Zero) }
function Names { @(Get-Process | Where-Object SessionId -eq (Get-Process -Id $PID).SessionId | ForEach-Object Name) }

$summary = [ordered]@{}
try {
    # Let the sign-in settle: Active Setup and the startup apps run first.
    Start-Sleep 40
    $summary.os = (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) $($_.Version)" })
    $summary.boot_time = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToString('o')
    $summary.collector_started = (Get-Date).ToString('o')
    $summary.machine_shell = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon').Shell
    $summary.first_logon_animation = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -ErrorAction SilentlyContinue).EnableFirstLogonAnimation
    $names = Names
    $summary.wexplorer_processes = @($names | Where-Object { $_ -eq 'wexplorer' }).Count
    $summary.explorer_running = $names -contains 'explorer'
    $summary.store_app_host_running = $names -contains 'ShellAppRuntime'
    $summary.machine_config = Test-Path 'C:\ProgramData\wexplorer\config.toml'
    $summary.user_config = Test-Path (Join-Path $env:APPDATA 'wexplorer\config.toml')
    $summary.folder_handler = (Get-ItemProperty 'HKCU:\Software\Classes\Folder\shell\open\command' -ErrorAction SilentlyContinue).'(default)'
    $machine = @(Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Active Setup\Installed Components' | Where-Object {
            $p = Get-ItemProperty $_.PSPath; $p.StubPath -and ($p.IsInstalled -ne 0) })
    $user = @(Get-ChildItem 'HKCU:\SOFTWARE\Microsoft\Active Setup\Installed Components' -ErrorAction SilentlyContinue)
    $summary.active_setup_machine = $machine.Count
    $summary.active_setup_user_records = $user.Count
    $wexlog = Join-Path $env:LOCALAPPDATA 'wexplorer\wexplorer.log'
    if (Test-Path $wexlog) {
        Copy-Item $wexlog (Join-Path $out 'wexplorer.log')
        $text = Get-Content $wexlog
        $summary.shell_ready_line = ($text | Select-String 'shell ready signalled' | Select-Object -First 1).Line
        $summary.first_frame_line = ($text | Select-String 'first frame on screen' | Select-Object -First 1).Line
        $summary.active_setup_line = ($text | Select-String 'active setup: \d+ components' | Select-Object -First 1).Line
    }
    Shot '01-desktop'

    # Start, through the Windows key (wexplorer's keyboard hook).
    Key 0x5B; Key 0x5B -Up
    Start-Sleep 3
    Shot '02-start'
    Key 0x1B; Key 0x1B -Up
    Start-Sleep 1

    # A folder through the folder handler (as any app opening a folder would).
    Start-Process 'C:\Windows'
    Start-Sleep 6
    Shot '03-folder'
    $summary.folder_window = [bool](Get-Content $wexlog -ErrorAction SilentlyContinue | Select-String 'folder window opened')

    # Settings, a Store app, without explorer.exe.
    Start-Process 'ms-settings:about'
    for ($i = 0; $i -lt 30 -and -not (Get-Process SystemSettings -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 }
    Start-Sleep 5
    $summary.settings_opened = [bool](Get-Process SystemSettings -ErrorAction SilentlyContinue)
    Shot '04-settings'
    Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -Force

    # A desktop app on the taskbar.
    $np = Start-Process notepad -PassThru
    Start-Sleep 4
    Shot '05-notepad'
    $np | Stop-Process -Force -ErrorAction SilentlyContinue

    $summary.explorer_running_at_end = (Names) -contains 'explorer'
    Get-Process | Where-Object SessionId -eq (Get-Process -Id $PID).SessionId |
        Select-Object Name, Id, StartTime, Path | Export-Csv -NoTypeInformation (Join-Path $out 'processes.csv')
} catch {
    Log "collector error: $_"
    $summary.error = "$_"
}
$summary | ConvertTo-Json | Out-File -Encoding utf8 (Join-Path $out 'summary.json')
Log 'done'
'done' | Out-File -Encoding ascii (Join-Path $out 'done.txt')
Stop-Computer -Force
