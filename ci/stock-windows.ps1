<#
.SYNOPSIS
  Screenshots of the stock Windows shell, for the film's "before" shots:
  the desktop, Start, search, quick settings, the notification centre and
  File Explorer, each as Windows draws it, with explorer.exe running.

.PARAMETER Out
  Where the PNGs go (win-desktop.png and so on). The sample folder File
  Explorer opens is made under it, as the tour makes its own (Tour\Projects),
  so both show the same files.

.NOTES
  Run it before explorer.exe is stopped. It also saves the wallpaper alone,
  as Windows draws it (its desktop icons and taskbar hidden for the moment),
  as walls\wallpaper-light.jpg, for WEX_TOUR_WALLPAPERS: the tour then draws
  the same wallpaper and the two sets line up.
#>
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Film -Name Keys -MemberDefinition @'
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, System.UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindow(string cls, string title);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindowEx(System.IntPtr parent, System.IntPtr after, string cls, string title);
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int cmd);
[DllImport("user32.dll")] public static extern bool PostMessage(System.IntPtr h, uint msg, System.IntPtr w, System.IntPtr l);
'@

function Shot([string]$name, [string]$dir = $Out) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $path = Join-Path $dir $name
    if ($name.EndsWith('.jpg')) {
        $enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
        $p = New-Object System.Drawing.Imaging.EncoderParameters 1
        $p.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), 95L
        $bmp.Save($path, $enc, $p)
    } else {
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    $g.Dispose(); $bmp.Dispose()
    "saved $name ($($b.Width)x$($b.Height))"
}

# A key down and up; with -Win, held with the Windows key.
function Press([byte]$vk, [switch]$Win) {
    if ($Win) { [Film.Keys]::keybd_event(0x5B, 0, 0, [UIntPtr]::Zero) }
    [Film.Keys]::keybd_event($vk, 0, 0, [UIntPtr]::Zero)
    [Film.Keys]::keybd_event($vk, 0, 2, [UIntPtr]::Zero)
    if ($Win) { [Film.Keys]::keybd_event(0x5B, 0, 2, [UIntPtr]::Zero) }
}
function WinKey { [Film.Keys]::keybd_event(0x5B, 0, 0, [UIntPtr]::Zero); [Film.Keys]::keybd_event(0x5B, 0, 2, [UIntPtr]::Zero) }
function Escape { Press 0x1B; Start-Sleep -Milliseconds 900 }

# The desktop's icon view, wherever this Windows keeps it (under Progman or a WorkerW).
function IconView {
    $top = [IntPtr]::Zero
    while (($top = [Film.Keys]::FindWindowEx([IntPtr]::Zero, $top, [NullString]::Value, [NullString]::Value)) -ne [IntPtr]::Zero) {
        $view = [Film.Keys]::FindWindowEx($top, [IntPtr]::Zero, 'SHELLDLL_DefView', [NullString]::Value)
        if ($view -ne [IntPtr]::Zero) { return [Film.Keys]::FindWindowEx($view, [IntPtr]::Zero, 'SysListView32', [NullString]::Value) }
    }
    [IntPtr]::Zero
}

# The same sample folder as the tour's (selftest_tour::make_samples).
$projects = Join-Path $Out 'Tour\Projects'
Remove-Item $projects -Recurse -Force -ErrorAction SilentlyContinue
foreach ($d in 'Design', 'Photos', 'Invoices', 'Music') { New-Item -ItemType Directory -Force (Join-Path $projects $d) | Out-Null }
Set-Content (Join-Path $projects 'Roadmap.txt') "Ship the new look."
Set-Content (Join-Path $projects 'Budget.csv') "item,cost`r`nfonts,0"
Set-Content (Join-Path $projects 'Notes.md') "# Notes"
[IO.File]::WriteAllBytes((Join-Path $projects 'Launch film.mp4'), (New-Object byte[] 4096))
$bmp = New-Object System.Drawing.Bitmap 320, 200
for ($x = 0; $x -lt 320; $x++) { for ($y = 0; $y -lt 200; $y++) { $bmp.SetPixel($x, $y, [System.Drawing.Color]::FromArgb(255, [int](255 * $x / 320), [int](160 * $y / 200), 200)) } }
$bmp.Save((Join-Path $projects 'Hero shot.bmp'), [System.Drawing.Imaging.ImageFormat]::Bmp); $bmp.Dispose()

# A fresh runner may show a notice about its paging file: it is no part of the desktop.
$notice = [Film.Keys]::FindWindow([NullString]::Value, 'System Properties')
if ($notice -ne [IntPtr]::Zero) { [Film.Keys]::PostMessage($notice, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }

# The pointer off to the side, every window down: the bare desktop.
[Film.Keys]::SetCursorPos(1900, 540) | Out-Null
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 4
Shot 'win-desktop.png'

# The wallpaper alone: the icons and the taskbar hidden for one picture.
$walls = Join-Path $Out 'walls'
New-Item -ItemType Directory -Force $walls | Out-Null
$icons = IconView
$bar = [Film.Keys]::FindWindow('Shell_TrayWnd', [NullString]::Value)
foreach ($h in $icons, $bar) { if ($h -ne [IntPtr]::Zero) { [Film.Keys]::ShowWindow($h, 0) | Out-Null } }
Start-Sleep -Seconds 2
Shot 'wallpaper-light.jpg' $walls
foreach ($h in $icons, $bar) { if ($h -ne [IntPtr]::Zero) { [Film.Keys]::ShowWindow($h, 5) | Out-Null } }
Start-Sleep -Seconds 2

# Start, opened once and let go first: its first opening is slow to draw.
WinKey; Start-Sleep -Seconds 4; Escape
WinKey; Start-Sleep -Seconds 3
Shot 'win-start.png'
Escape

# Search, with the query the tour types.
Press 0x53 -Win; Start-Sleep -Seconds 3
[System.Windows.Forms.SendKeys]::SendWait('settings')
Start-Sleep -Seconds 4
Shot 'win-search.png'
Escape; Escape

# Quick settings, then the notification centre with its calendar.
Press 0x41 -Win; Start-Sleep -Seconds 3
Shot 'win-quick.png'
Escape
Press 0x4E -Win; Start-Sleep -Seconds 3
Shot 'win-center.png'
Escape

# File Explorer on the sample folder.
Start-Process explorer.exe -ArgumentList "`"$projects`""
Start-Sleep -Seconds 5
Shot 'win-files.png'
(New-Object -ComObject Shell.Application).Windows() | ForEach-Object { try { $_.Quit() } catch {} }
Start-Sleep -Seconds 2
Get-ChildItem $Out -Filter 'win-*.png' | Format-Table Name, Length
