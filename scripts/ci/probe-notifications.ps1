# CI probe for M7: what an unpackaged process can see of notifications, and
# whether Windows shows a toast at all in the current mode.
# Run with Windows PowerShell 5.1 (it projects WinRT types; pwsh 7 does not).
param([string]$Out = 'probe')

$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force $Out | Out-Null
$log = Join-Path $Out 'probe.txt'
function Say($s) { $s | Tee-Object -FilePath $log -Append }

Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTaskOp = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function Await($op, [Type]$t) {
    $task = $asTaskOp.MakeGenericMethod($t).Invoke($null, @($op))
    if (-not $task.Wait(10000)) { throw 'timed out' }
    $task.Result
}

Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class Wins {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static List<string> List() {
    var r = new List<string>();
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      var t = new StringBuilder(256); GetWindowText(h, t, 256);
      var c = new StringBuilder(256); GetClassName(h, c, 256);
      uint pid; GetWindowThreadProcessId(h, out pid);
      string name = "?"; try { name = System.Diagnostics.Process.GetProcessById((int)pid).ProcessName; } catch {}
      r.Add(name + " | " + c + " | " + t);
      return true; }, IntPtr.Zero);
    return r;
  }
}
'@

function Shot($name) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
    $bmp.Save((Join-Path $Out "$name.png"))
    $g.Dispose(); $bmp.Dispose()
}

Say "== processes"
Get-Process ShellExperienceHost, ShellAppRuntime, explorer, StartMenuExperienceHost, ShellHost -ErrorAction SilentlyContinue |
    ForEach-Object { Say "$($_.ProcessName) $($_.Id)" }

[Windows.UI.Notifications.Management.UserNotificationListener, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null

Say "== listener"
try {
    $l = [Windows.UI.Notifications.Management.UserNotificationListener]::Current
    Say "access status: $($l.GetAccessStatus())"
    try { Say "request access: $(Await ($l.RequestAccessAsync()) ([Windows.UI.Notifications.Management.UserNotificationListenerAccessStatus]))" } catch { Say "request access threw: $($_.Exception.InnerException.Message) $($_.Exception.Message)" }
} catch { Say "listener threw: $($_.Exception.Message)" }

Say "== send toast"
$aumid = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
try {
    $xml = New-Object Windows.Data.Xml.Dom.XmlDocument
    $xml.LoadXml('<toast><visual><binding template="ToastGeneric"><text>wexplorer probe</text><text>Hello from CI</text></binding></visual></toast>')
    $t = [Windows.UI.Notifications.ToastNotification]::new($xml)
    $t.Tag = 'probe'
    [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($aumid).Show($t)
    Say "shown"
} catch { Say "show threw: $($_.Exception.Message)" }
Start-Sleep -Milliseconds 1500
Shot 'toast'
Say "== visible windows"
[Wins]::List() | ForEach-Object { Say "  $_" }

Say "== history"
try {
    $h = [Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory($aumid)
    Say "own history: $($h.Count)"
    foreach ($n in $h) { Say "  tag=$($n.Tag) xml=$($n.Content.GetXml())" }
} catch { Say "history threw: $($_.Exception.Message)" }

Say "== listener read"
try {
    $kinds = [Windows.UI.Notifications.NotificationKinds]::Toast
    $ns = Await ($l.GetNotificationsAsync($kinds)) ([System.Collections.Generic.IReadOnlyList[Windows.UI.Notifications.UserNotification]])
    Say "listener sees $($ns.Count)"
} catch { Say "listener read threw: $($_.Exception.InnerException.Message) $($_.Exception.Message)" }

Say "== notification settings (apps known to the platform)"
Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings' -ErrorAction SilentlyContinue |
    Select-Object -First 30 | ForEach-Object { Say "  $($_.PSChildName)" }

Say "== wpndatabase"
$db = "$env:LOCALAPPDATA\Microsoft\Windows\Notifications\wpndatabase.db"
if (Test-Path $db) {
    Say "exists, $((Get-Item $db).Length) bytes"
    try { Copy-Item $db (Join-Path $Out 'wpndatabase.db') -ErrorAction Stop; Say "copied" } catch { Say "copy failed: $($_.Exception.Message)" }
    try { $fs = [IO.File]::Open($db, 'Open', 'Read', 'ReadWrite'); Say "opened shared read: $($fs.Length)"; $fs.Close() } catch { Say "open failed: $($_.Exception.Message)" }
} else { Say "missing" }

Say "== clear"
try { [Windows.UI.Notifications.ToastNotificationManager]::History.Clear($aumid); Say "cleared" } catch { Say "clear threw: $($_.Exception.Message)" }
exit 0
