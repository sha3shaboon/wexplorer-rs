# Troubleshooting

See the [user guide](USER-GUIDE.md) for everyday use.

## Getting Explorer back right now

Any of these works, from the gentlest to the bluntest:

1. Right-click the taskbar, then choose *Switch to Windows Explorer*.
2. Press Ctrl+Shift+Esc for Task Manager, choose *Run new task*, type
   `explorer.exe` and press Enter.
3. Sign out (Ctrl+Alt+Del, then *Sign out*). A `try` session always comes
   back as Explorer.
4. Uninstall: Settings > Apps > Installed apps > wexplorer > Uninstall, or
   run `wexplorer-setup.exe --uninstall`. Then sign out.

wexplorer never removes or changes explorer.exe. If the shell crashes three
times within a minute, its supervisor starts Explorer for you.

## "Windows protected your PC"

wexplorer's programs aren't code-signed yet, so Microsoft Defender
SmartScreen can warn about `wexplorer-setup.exe` and the other programs in a
downloaded zip, mostly in the first days after a new version comes out.

1. First [check the download](#checking-a-download). If the hash doesn't
   match, delete the file and stop.
2. If it matches, choose *More info*, then *Run anyway*.

The one-line commands in the guide do the check for you and aren't stopped
by SmartScreen, because PowerShell runs them.

## Checking a download

Every release publishes a `.sha256` file next to its zip. To compare them
in PowerShell, in the folder you downloaded to:

```powershell
$zip = Get-Item .\wexplorer-*-windows-x64.zip | Select-Object -Last 1
$published = (Get-Content "$($zip.FullName).sha256").Split(' ')[0]
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash
if ($actual -eq $published) { 'OK: the zip matches' } else { 'MISMATCH: do not use it' }
```

The comparison ignores case. You can also download the `.sha256` file from
the [releases page](https://github.com/sha3shaboon/wexplorer-rs/releases),
open it in Notepad and compare it with `Get-FileHash`'s output by eye.

## The one-line command fails

- **"irm: The remote name could not be resolved" or a timeout:** the PC is
  offline, or a proxy or firewall blocks `raw.githubusercontent.com` or
  `github.com`. Download the zip by hand from the releases page instead.
- **"does not match its .sha256":** the download was damaged or changed on
  the way. Run the command again. If it fails again, don't run anything
  from that download.
- **"running scripts is disabled on this system":** this comes from
  running a `.ps1` file directly. Double-click `scripts\try-now.cmd`
  instead, or use the `irm … | iex` line, which execution policy doesn't
  stop.

## Something looks wrong or doesn't work

- **A feature is off or shows a notice:** open Settings > Windows
  compatibility. wexplorer checks the parts of Windows it builds on (virtual
  desktops, Store apps, the tray and others) and turns a feature off when a
  Windows update has changed something underneath it. The page says which
  feature was turned off and why.
- **Tray icons or startup apps are missing:** they work only when wexplorer
  is the shell. With `wexplorer.exe --dev`, Explorer keeps them.
- **The Win key opens Explorer's Start:** Explorer is still running in this
  session. Use `try-now` or sign in again after installing.
- **The lock screen is Windows' own:** wexplorer's lock screen comes with
  *Install for everyone*, and can be turned off in Settings > Shell > Lock
  screen. Windows' own sign-in is always one tap away on it.
- **Settings didn't change, or all went back to the defaults:** look in
  `%APPDATA%\wexplorer\config.toml`. If the file isn't valid TOML (a
  missing quote, say), wexplorer uses the defaults until it's fixed and
  writes the line and the reason to the log. Changes made in the Settings
  app always keep the file valid.

## The files wexplorer keeps

| What | Where |
|---|---|
| Your settings | `%APPDATA%\wexplorer\config.toml` |
| The log | `%LOCALAPPDATA%\wexplorer\wexplorer.log` |
| Crash reports | `%LOCALAPPDATA%\wexplorer\crashes\`, also listed in Settings > Shell |
| Install report from a patched ISO | `C:\ProgramData\wexplorer\first-boot.log` |
| Installed programs, for everyone | `C:\Program Files\wexplorer\` |
| Installed programs, for one account | `%LOCALAPPDATA%\Programs\wexplorer\` |

To see the welcome card again, delete `%LOCALAPPDATA%\wexplorer\welcomed`
and sign in again.

## Reporting a problem

Open an issue on [GitHub](https://github.com/sha3shaboon/wexplorer-rs/issues)
with your Windows version (`winver`), the wexplorer version (`VERSION.txt` in
the install folder, or `wexplorer.exe --version`), what you did, and what happened.
The end of `wexplorer.log` and the newest crash report help most. They hold
window titles and paths from your PC, so read them before you attach them.
