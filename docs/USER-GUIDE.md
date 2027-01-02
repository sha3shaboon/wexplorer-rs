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
| Win+D, Win+M | Show the desktop; minimize everything |
| Win+Home | Minimize all but the window in front (again: back) |
| Win+, (held) | Peek at the desktop |
| Win+1 to Win+0 | The taskbar's nth app (Shift: a new window, Ctrl: its last window, Alt: its jump list) |
| Win+T, Win+B | The keyboard on the taskbar or the notification area: arrows, Enter, Esc |
| Win+I, Win+U | Settings; its Accessibility page |
| Win+P, Win+K | Project or cast to a screen |
| Win+Print Screen | Save the whole screen to Pictures\Screenshots |
| Win+R | Run |
| Win+X | The power menu |
| Win+L | Lock |
| Ctrl+Shift+Esc | Task Manager |
| Win+Shift+E | Tiling on or off (see below) |

A quick Alt+Tab goes straight back to the window before, without the
switcher flashing up; hold Alt and it shows. It waits only as long as
your quick Alt+Tabs take, which it learns from the last few, and a
second Tab shows it at once.

### Tiling

wexplorer can tile your windows the way i3 does, with i3's keys and Win
as `$mod`. Turn it on with Win+Shift+E, in Settings > Multitasking, or
from the palette. Windows tile as they open, on every desktop and
monitor; dialogs and small tool windows float. Turning it off puts every
window back where it was.

| Keys, while tiling | What they do |
|---|---|
| Win+J, K, L, ; or the arrows | Focus left, down, up, right (Win+L still locks) |
| Win+Shift+J, K, L, ; or the arrows | Move the window |
| Win+Enter, Win+D | A terminal; the palette to launch an app |
| Win+H, Win+V | Split side by side, or one above the other, for the next window |
| Win+W, Win+S, Win+E | Tabbed, stacked, split again |
| Win+F | Full screen |
| Win+Shift+Space, Win+Space | Float or tile the window; focus between the two |
| Win+A | Focus the container round the window |
| Win+1 to Win+0, Win+Shift+1 to 0 | Go to a virtual desktop; send the window there |
| Win+R | Resize mode: arrows, then Enter |
| Win+Shift+Q | Close the window |
| Win+Shift+W | The next layout: manual splits, scrolling columns, main and stack, spiral |
| Win+Shift+C, Win+Shift+R | Reload the config; arrange everything again |

With the mouse, drag a window onto another to swap them, drag the edge
between two to resize, and hold Win while turning the wheel to scroll
the columns. While tiling is on these keys replace Windows' own (Win+D,
Win+E, Win+R and the rest). Settings > Multitasking > Tiling sets the
layout, the gaps and the outline, and `[[tiling.rule]]` in the config
picks the apps that float. A program that won't shrink to its tile,
such as a terminal on a small screen, covers its neighbour: float it
with Win+Shift+Space, or for good with a rule by its class or program:

```toml
[[tiling.rule]]
class = "CASCADIA_HOSTING_WINDOW_CLASS"   # Windows Terminal
float = true
```

[The tiling test plan](M30-TEST-PLAN.md) covers it all.

### Touchpad, windows and devices

On a precision touchpad, three fingers up show Task View, down the
desktop, and left or right switch apps. A three-finger tap is search.
Four fingers left or right change the virtual desktop, and a four-finger
tap opens notifications. Settings > Multitasking > Touchpad gestures
changes any of them.

Rest the pointer on a window's maximize button for snap layouts, or drag
a window to the top of the screen and drop it on the snap bar. Shaking a
window by its title bar to minimize the others is off until you turn on
*Title bar shake*.

While an app uses the microphone, camera or location, its icon sits by
the clock. With a USB drive in, the eject icon lists what can be safely
removed. A drive plugged in asks what to do, as Windows' AutoPlay
settings say. The [M31 test plan](M31-TEST-PLAN.md) has the details.

## Changing the look

- **Light or dark:** on Settings Home, choose *Light*, *Dark* or *Auto*.
  Auto follows Windows.
- **Colour:** pick a swatch on the *Dynamic colour* card, or let it follow
  your wallpaper.
- **The taskbar:** Settings > Taskbar sets its style (islands, bar, dock, lens,
  shelf or rail; the rail rests as a thin line until the pointer reaches
  it),
  its edge on each monitor, its alignment and the live meters. *Hide
  automatically* keeps it out of sight until the pointer reaches the
  screen's edge (or Win, Win+T, a swipe from the edge, or an app asking
  for attention brings it up), so windows get the whole screen.
- **Start:** Settings > Start sets the apps per row and the folders in the
  footer. Right-click an app in Start to pin it.
- **Widgets:** press Win+W, then *Edit widgets* to add, move or resize them.
- **Wallpaper:** Settings > Personalization chooses Liquid, Windows
  Spotlight or Windows' own wallpaper (its slideshow and Spotlight too),
  or a slideshow folder of your own. The desktop's menu has *Next
  desktop background*. *Dark mode picture* shows another picture in dark
  mode; *Pictures by time of day* takes a folder of pictures named by the
  time each starts (`07-00.jpg`, `12-00.jpg`, `19-30.jpg`) and moves on
  when the time comes.
- **Moving wallpaper:** Settings > Personalization > *Moving wallpaper*
  plays a video (MP4, looped, without sound) or a shader: Aurora, Waves,
  Nebula, Gradient or Particles, in your accent colour. Shaders can follow
  the pointer and move with the music, at the speed you choose. It rests
  on battery saver, on battery (unless *Keep moving on battery* is on),
  behind a full-screen app, while windows cover the desktop, and while the
  PC is locked.
- **Themes:** the card at the top of Settings > Personalization. Click a
  theme to apply it; *Save as theme* writes your look to a `.wextheme`
  file you can share; *Open theme file* installs one (so does opening a
  `.wextheme` file in Files). Installed themes live in
  `%APPDATA%\wexplorer\themes`, one folder each (*Themes folder* opens
  it). The *wexplorer* theme puts every look setting back to its default.
- **Colours, glass, corners and text:** Settings > Personalization sets an
  accent and a surface colour for light and for dark mode, a tint for the
  glass and how strong it is, how round corners are, the font and the
  text size. Each setting you changed has a reset button beside it.
- **Icon packs:** put a folder of SVG or PNG icons in
  `%APPDATA%\wexplorer\icons` and type its name (or any folder's path) in
  Settings > Personalization > *Icon pack*. Name the pictures by what they
  stand for: `folder`, `folder-documents` (also desktop, downloads, music,
  pictures, videos, home), `drive`, `drive-removable`, `drive-network`,
  `drive-cd`, `file`, a kind (`image`, `video`, `audio`, `document`,
  `archive`, `code`, `program`) or an extension (`pdf`). A `ui` folder
  inside replaces the shell's symbols by their names (`ui/wifi.svg`,
  `ui/volume_up.svg`). A `pack.toml` may give its `name` and `author`.
- **The island:** Settings > The island chooses where it sits and what it
  shows: timers, media, calls and the volume. *Pages* sets what a click
  on the glance opens (each of the nine pages can be switched off, in
  tabs, a deck or a rail), *Drop layout* sets how the drop targets are
  arranged, and the *Prayer times* rows set the method, the place, any
  adjustments, banners and the sound.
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
