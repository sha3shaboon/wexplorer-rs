# wexplorer user guide

wexplorer replaces the Windows 11 shell: the taskbar, Start, the desktop,
quick settings, notifications, Alt+Tab, Files and the lock screen. Your apps,
files and Windows settings stay as they are, and explorer.exe is never
removed, so you can go back at any time.

If something goes wrong, see [Troubleshooting](TROUBLESHOOTING.md).

## Getting it

Open PowerShell (press Win+X, then *Terminal*) and paste one line:

```powershell
# Try it in this session only; Explorer comes back when you sign out
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/try.ps1 | iex

# Install it for your account; it starts at your next sign-in
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex
```

Each command downloads the latest release and checks it against its
published SHA-256 before running anything. To do the same by hand, see
[Checking a download](TROUBLESHOOTING.md#checking-a-download).

To install for every account on the PC, download the release zip, run
`wexplorer-setup.exe` and choose *Install for everyone*. Windows asks for
administrator rights once. Installing for everyone also replaces the lock
screen.

## The first sign-in

The first time wexplorer starts for an account, Settings opens on a welcome
card. It shows the keys to start with, the light, dark and auto buttons and
the accent colours, and a *Switch to Windows Explorer* button. Choose *Got
it* and the card doesn't come back.

## Keys

| Keys | What they do |
|---|---|
| Win, or Ctrl+Esc | Start |
| Win+S | Search |
| Alt+Space | The command palette: apps, files, settings, sums, timers |
| Win+A | Quick settings |
| Win+N | Notifications and the calendar |
| Win+W | Widgets |
| Win+E | Files |
| Win+V | Clipboard history |
| Win+. | Emoji |
| Alt+Tab, Win+Tab | Switch windows, Task View |
| Win+Ctrl+Left or Right | The previous or next virtual desktop |
| Win+Ctrl+D, Win+Ctrl+F4 | A new virtual desktop, close this one |
| Win+arrows, Win+Z | Snap a window, snap layouts |
| Win+Shift+Left or Right | Move a window to the next monitor |
| Win+Shift+S, Print Screen | Screenshot |
| Win+Shift+R | Record the screen |
| Win+Shift+T | Copy text from the screen |
| Win+Shift+C | Colour picker |
| Win+Ctrl+T | Keep a window on top |
| Win+D | Show the desktop |
| Win+R | Run |
| Win+X | The power menu |
| Win+L | Lock |
| Ctrl+Shift+Esc | Task Manager |

## Changing the look

- **Light or dark:** on Settings Home, choose *Light*, *Dark* or *Auto*.
  Auto follows Windows.
- **Colour:** pick a swatch on the *Dynamic colour* card, or let it follow
  your wallpaper.
- **The taskbar:** Settings > Taskbar sets its style (islands, bar or dock),
  its edge on each monitor, its alignment and the live meters.
- **Start:** Settings > Start sets the apps per row and the folders in the
  footer. Right-click an app in Start to pin it.
- **Widgets:** press Win+W, then *Edit widgets* to add, move or resize them.
- **The island:** Settings > The island chooses where it sits and what it
  shows: timers, media, calls and the volume.
- **Language:** Settings > Shell > Language. wexplorer speaks English,
  Arabic, Spanish, French, German, Simplified Chinese, Japanese and
  Portuguese. Dates and numbers follow Windows' region settings.

Every setting lives in `%APPDATA%\wexplorer\config.toml`, which reloads as
soon as you save it. Settings > Shell > *Edit config.toml* opens it.
[config/default.toml](../config/default.toml) lists every option.

## Files

Win+E opens Files. Tabs live in the title bar (Ctrl+T opens one). The nav
pane lists your folders and drives, and zip files open like folders. Press
Space on a file for a quick look. *Cards*, *Details*, *Tiles* and the icon
sizes change the view, and the kind filter narrows it to folders, pictures, documents, videos or music.
Search is instant once the search service has indexed your drives.

## Updates

wexplorer checks its GitHub releases once a day. When a new version is out,
a notification offers to install it. Nothing downloads until you choose
*Install*. The download is checked against its SHA-256, then the new
version replaces the old one. To check now, press Alt+Space and type *update*,
then choose *Check for wexplorer updates*.

Only GitHub is contacted, and only to read releases. To turn the check off,
set `check = false` under `[update]` in `config.toml`.

## Going back to Explorer

| You ran | To go back |
|---|---|
| `try.ps1` or `try-now.cmd` | Right-click the taskbar, then *Switch to Windows Explorer*. Or sign out. |
| `install.ps1` or `wexplorer-setup.exe` | Settings > Apps > Installed apps > wexplorer > Uninstall, then sign out. Or run `wexplorer-setup.exe --uninstall`. |
| A patched ISO | The same Settings > Apps entry, on that PC |

*Switch to Windows Explorer* works at any time. In an installed shell, it
starts Explorer for this session only, and wexplorer is back at your next
sign-in.
