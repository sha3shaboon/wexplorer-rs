<div align="center">

# wexplorer

**Windows 11's desktop, rebuilt from scratch to be instant.**

Start, the taskbar, your files, notifications, Alt+Tab and the lock screen,
plus a lot that Windows never had. All of it opens before you finish blinking.

[![CI](https://github.com/sha3shaboon/wexplorer-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/sha3shaboon/wexplorer-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/sha3shaboon/wexplorer-rs)](https://github.com/sha3shaboon/wexplorer-rs/releases/latest)
![Windows 11 22H2+](https://img.shields.io/badge/Windows%2011-22H2%2B-0a5bd6)
![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-555)

[![wexplorer in 20 seconds: explorer.exe is killed, the new shell blooms in, Start, quick settings and menus open in a few milliseconds, every surface, the drop shelf and sticky notes](docs/brag/teaser.webp)](docs/brag/wexplorer-launch.mp4)

**[▶ The launch video](docs/brag/wexplorer-launch.mp4)** (21 s) ·
**[▶ The feature tour](docs/brag/wexplorer-features.mp4)** (31 s) ·
**[▶ Vertical, for phones](docs/brag/wexplorer-vertical.mp4)** (21 s) ·
**[▶ The trailer](docs/brag/wexplorer-trailer-vertical.mp4)** (74 s, vertical, 60 fps) ·
**[▶ Minus the wait: the usual shell vs wexplorer](docs/brag/wexplorer-minus-the-wait.mp4)** (62 s, vertical) ·
**[▶ The showcase: one monitor, the whole shell](docs/brag/wexplorer-showcase-vertical.mp4)** (30 s, vertical, 60 fps) ·
**[▶ Every feature, then how to install](docs/brag/wexplorer-smooth-vertical.mp4)** (61 s, vertical) ·
**[Try it in one minute](#try-it-in-one-minute)**

**1.6** · free and open source · Windows 11 22H2 or later · eight languages ·
Explorer is always one click away

</div>

> **New in 1.6: a taskbar of its own.** Six looks to choose from, three of
> them new: one glowing **lens**, a bare **shelf**, and a hairline **rail**
> that grows when you reach for it. Menus, pop-ups and windows now open and
> close without a ghostly outline. [See them all](#a-taskbar-thats-yours).

## Try it in one minute

Press **Win+X**, choose **Terminal**, and paste one line:

```powershell
# Try it now, just for this session (sign out and Explorer is back)
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/try.ps1 | iex

# Or keep it: it starts every time you sign in, and uninstalls from Settings > Apps
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex
```

Trying it changes nothing for good, and the download is checked before it
runs. Prefer clicking? Get the zip from the
[latest release](https://github.com/sha3shaboon/wexplorer-rs/releases/latest).
There are more ways [further down](#quick-start).

## What you get

<p align="center"><a href="docs/brag/wexplorer-features.mp4"><img src="docs/brag/features-teaser.webp" width="860" alt="The feature tour: tiling with four layouts, Alt-Tab and Task View, the island, widgets, bulk rename and zips in Files, the colour picker, emoji and screenshots, taskbar meters, stacks and groups, replying to a notification, Task Manager and Media, the lock screen, Arabic, high contrast and touch"></a></p>

### Faster than you can blink

A blink takes about 100 milliseconds. Start opens in **6 ms**, quick
settings in **6 ms**, and a folder of **100,000 files** shows its first
files in a twentieth of a second. Timed from outside on the same machine, a
Files window is on screen **2.7× sooner than Explorer's** (the first
time, **26×**), and the whole desktop uses **less than half
the memory** of Explorer and its helpers. When you aren't touching it,
wexplorer uses **almost none of your processor**, so your battery lasts and
your fans stay quiet. A fresh Windows machine measures all of this on every
change, and the build fails if anything gets slower
([every number](#speed)).

### A taskbar that's yours

Pick a look in **Settings › Taskbar › Style**, for every screen or one
screen at a time:

<p align="center"><img src="docs/img/readme/taskbar-styles.jpg" width="900" alt="The six taskbar styles: islands, lens, shelf, dock, bar and rail, resting and grown"></p>

- **Islands** (the default) float the weather, your apps and the clock as three pieces.
- **Lens** gathers everything into one capsule, with a soft glow that glides to the app in front.
- **Shelf** has no bar at all: a big clock on the left, your apps standing in the middle.
- **Rail** rests as a thin line in your apps' colours, and grows into a full bar under the pointer.
- **Dock** and **Bar** for something familiar, on any edge of the screen.

<p align="center"><img src="docs/img/readme/clip-taskbar-styles.webp" width="900" alt="The taskbar changing from islands to lens, shelf, dock and bar, then the rail growing under the pointer and resting again"></p>

Drop one app onto another to make a **group**, pin a folder as a **stack**
of its newest files, turn on **live meters** for your processor, memory and
network, or let the taskbar **hide** until you need it.

| Groups | Folder stacks |
|---|---|
| ![A taskbar group of four apps, its pop-up open](docs/img/readme/group-pop-up-dark.jpg) | ![A folder stack's grid of newest files](docs/img/readme/stack-dark.jpg) |

### A desktop that looks the part

Frosted glass, one accent colour, soft shadows and smooth motion. Light and
dark follow Windows and switch live, and so does the built-in *Liquid*
wallpaper.

**Make it yours:** colours for light and dark, how strong and how tinted the
glass is, the corners, the font and the text size, all live, each with a
reset. Apply a theme in one click, share your look as a `.wextheme` file,
swap the file icons for an icon pack, or let the wallpaper move: a looping
video, or an aurora, waves or nebula that follows your pointer and rests
when you can't see it.

<p align="center"><img src="docs/img/readme/clip-light-and-dark.webp" width="860" alt="Switching between dark and light mode: every surface and the wallpaper follow"></p>

### Start and search that keep up with your typing

Press Win and start typing. Apps, settings and every file on your PC turn up
as fast as you type, with your pinned apps and recent files a glance away.
Pick the Start you like: **Mosaic** (live tiles and groups of pins),
**Spotlight** (search first, with suggestions) or **Deck** (a Now pane
beside your apps), or keep the **Classic** one.

<p align="center"><img src="docs/img/readme/clip-start.webp" width="760" alt="Start opening and searching"></p>

### The island: what's happening, at a glance

A small capsule at the top of the screen shows what's playing, your timers,
the volume, a download or a call, and springs open when you want more.
Notifications drop into it, and quick settings grows out of it.

<p align="center"><img src="docs/img/readme/clip-island.webp" width="760" alt="The island: a timer, a stopwatch, the volume, a notification, and quick settings growing out of it"></p>

### Quick settings, notifications and your calendar

Wi-Fi, Bluetooth, sound, brightness and night light in one tap. Reply to a
message right from its notification. The calendar sits beside them.

| Quick settings | Notifications and the calendar | Reply in place |
|---|---|---|
| ![Quick settings](docs/img/readme/quick-settings-dark.jpg) | ![The notification centre and the calendar](docs/img/readme/notifications-dark.jpg) | ![A notification with a reply box](docs/img/readme/toast-reply.jpg) |

### Widgets on your desktop

The weather, a focus timer, your processor and memory, notes and to-do
lists, your agenda, world clocks, what's playing and a photo frame. Drag them
where you like, and press **Win+W** for a second board.

<p align="center"><img src="docs/img/readme/clip-widgets.webp" width="860" alt="The desktop's widgets, then the widget panel sliding in"></p>

### One box for everything

Press **Alt+Space** and type. Open an app or a file, jump to a window or a
setting, do sums (`2+3*4`), search the web, or say `timer 10m tea`.

<p align="center"><img src="docs/img/readme/clip-palette.webp" width="760" alt="Typing 'timer 5m tea' into the palette starts a timer in the island"></p>

### Files, the way it should feel

Tabs, big picture previews, and a peek at any file with the **Space** bar.
Zip and 7z archives open like folders. Rename a hundred files in one go,
find duplicates, and see what's keeping a file locked. Huge folders and slow
network drives never freeze the window.

| Cards with previews | Rename many files at once |
|---|---|
| ![Files in the Cards view, with previews](docs/img/readme/files-cards-dark.jpg) | ![Batch rename, previewing every new name](docs/img/readme/show-rename.jpg) |

### Windows where you want them

Alt+Tab with live previews, Task View with your desktops, and snap layouts
that arrange two, three or four windows in one move. Or press
**Win+Shift+E** and every window **tiles** itself: no overlaps, neat gaps,
four layouts, and the keys tiling fans know from i3. Press it again and
every window goes back where it was.

<p align="center"><img src="docs/img/readme/clip-tiling.webp" width="860" alt="Files and Settings tiled, cycling through the layouts: manual splits, tabs, scrolling columns, main and stack, and spiral"></p>

| Alt+Tab | Task View | Snap layouts |
|---|---|---|
| ![Alt+Tab with live previews](docs/img/readme/alt-tab.jpg) | ![Task View with the desktop strip](docs/img/readme/task-view-dark.jpg) | ![The snap layouts flyout](docs/img/readme/snap-layouts.jpg) |

### Little helpers, built in

| Drop shelf | Sticky notes on anything | Downloads, fast |
|---|---|---|
| ![The drop shelf holding files, text and a link](docs/img/readme/show-shelf.jpg) | ![A note stuck to a folder in Files](docs/img/readme/show-notes.jpg) | ![A download in the island](docs/img/readme/show-downloads.jpg) |

- **Clipboard history** (Win+V), **emoji** (Win+.), **screenshots**
  (Win+Shift+S) and **screen recording** (Win+Shift+R).
- **Copy text from anything on screen** (Win+Shift+T), even from a picture.
- A **colour picker** (Win+Shift+C) and a **screen ruler** (Win+Shift+M).
- A **drop shelf**: shake the pointer while dragging to park things for a moment.
- **Sticky notes** that stay with the document, folder, app or website they're about (Win+Shift+N).
- **Workspaces** bring back a whole set of windows; **keep awake** stops the
  PC sleeping; **keep on top** (Win+Ctrl+T) pins a window above the rest.
- **Downloads** fetches files over many connections at once, survives
  restarts, and takes over your browser's downloads.

And everything Explorer did quietly still works: touchpad gestures, snap
layouts on the maximize button, Windows' own Win shortcuts, the privacy
icons by the clock, Safely Remove Hardware, AutoPlay, and a wallpaper
slideshow or Windows Spotlight.

### Apps that come with it

| Settings | Task Manager | Media: music, video and photos |
|---|---|---|
| ![wexplorer's Settings](docs/img/readme/settings-dark.jpg) | ![Task Manager's Processes page](docs/img/readme/taskmgr-processes.jpg) | ![The music library](docs/img/readme/media-albums.jpg) |

**Settings** changes everything here, live. **Task Manager** opens with
Ctrl+Shift+Esc as usual. **Media** plays your music, videos and photos,
edits pictures, and brings in YouTube and Spotify.

### Its own lock screen

Your notifications and music at a glance, then your password or PIN, in
your desktop's wallpaper and colours. It's off until you turn it on.

![The lock screen: the time, notifications and music controls, then the password box](docs/img/readme/show-lock.jpg)

### For everyone

| In Arabic, mirrored right to left | Touch first on tablets | High contrast |
|---|---|---|
| ![Start in Arabic, laid out right to left](docs/img/readme/show-languages.jpg) | ![Surface mode: Start full screen](docs/img/readme/surface.jpg) | ![High contrast everywhere](docs/img/readme/high-contrast.jpg) |

**Eight languages** (English, العربية, Español, Français, Deutsch, 简体中文,
日本語 and Português), switched live. Big targets and edge swipes on
tablets. Narrator, NVDA, voice access, high contrast and reduced motion all
work, and every monitor gets its own taskbar.

### Safe to try, easy to leave

- Your apps, Store apps, tray icons and right-click menus keep working.
- If something crashes, it restarts by itself in a moment. If it keeps
  crashing, Windows' own Explorer takes over.
- Right-click the taskbar and choose *Switch to Windows Explorer* at any
  time. Signing out always brings Explorer back.
- It updates itself from GitHub when you say so.

## Everything, at a glance

| | |
|---|---|
| 🖥️ **Desktop** | Glass look, light and dark, live wallpaper, slideshow and Spotlight, icons, a big clock, weather, widgets |
| 🎨 **Customization** | Themes (.wextheme files), colours per mode, glass tint, corners, font and text size, icon packs, video and shader wallpapers, pictures by time of day |
| 📌 **Taskbar** | Islands, lens, shelf, rail, dock or bar, any edge, auto-hide, groups, folder stacks, live meters, tray icons, one per monitor |
| 🏝️ **Island** | Now playing, timers, alarms, volume, downloads, recording, notifications |
| 🔍 **Start and search** | Instant search for apps, settings and every file on your PC, pinned apps, recent files |
| ⚡ **Quick settings** | Wi-Fi, Bluetooth, sound, brightness, night light, focus, keep awake, cast |
| 🔔 **Notifications** | Every app's notifications, with pictures, progress bars, buttons and reply boxes, beside a calendar |
| ⌨️ **Command palette** | Apps, files, windows, settings, sums, timers, web search, commands |
| 📁 **Files** | Tabs, previews, Quick Look, archives, batch rename, resize pictures, duplicates, what's locking a file, sticky notes |
| 🪟 **Windows** | Alt+Tab with previews, Task View, virtual desktops, snap layouts, snap assist, snap bar, shake, tiling |
| 🖐️ **Touchpad and keys** | Three- and four-finger gestures, Windows' own Win shortcuts |
| 🔌 **Devices** | Microphone, camera and location icons, Safely Remove Hardware, AutoPlay |
| 🧰 **Helpers** | Clipboard history, emoji, screenshots, screen recording, text from screen, colour picker, ruler, keep on top, workspaces, drop shelf |
| 📦 **Apps** | Settings, Task Manager, Media (music, video, photos, YouTube, Spotify), Downloads with a browser extension |
| 🔒 **Lock screen** | Notifications, music controls, password and PIN |
| 🌍 **For everyone** | Eight languages, right to left, touch, screen readers, high contrast, several monitors |
| 🛡️ **Safety** | Restarts itself, falls back to Explorer, one click back, self-update |

---

# The details

Everything below is for the curious and the technical: how it works, every
option, and how to build it.

wexplorer is a native replacement for the whole Windows 11 shell, written
in Rust. Every surface is drawn by its own renderer on Direct2D,
DirectWrite and DirectComposition, with no web view, no XAML and no UI
framework.

## Contents

- [Why](#why)
- [Quick start](#quick-start)
- [A tour](#a-tour)
  - [The desktop and the look](#the-desktop-and-the-look)
  - [The taskbar](#the-taskbar)
  - [Start and search](#start-and-search)
  - [The island](#the-island)
  - [Widgets](#widgets)
  - [Quick settings](#quick-settings)
  - [Notifications and the calendar](#notifications-and-the-calendar)
  - [The command palette](#the-command-palette)
  - [Clipboard, emoji and screen tools](#clipboard-emoji-and-screen-tools)
  - [Files](#files)
  - [Window switching, snapping and tiling](#window-switching-snapping-and-tiling)
  - [Settings](#settings)
  - [Task Manager](#task-manager)
  - [Media](#media)
  - [Downloads](#downloads)
  - [Menus, the run box and keys](#menus-the-run-box-and-keys)
  - [Several monitors, tablets and accessibility](#several-monitors-tablets-and-accessibility)
  - [Under the hood](#under-the-hood)
- [Speed](#speed)
- [Install for good](#install-for-good)
- [Configure](#configure)
- [Build from source](#build-from-source)
- [How it's laid out](#how-its-laid-out)
- [Documentation](#documentation)

## Why

The Windows shell is a pile of frameworks from different decades. Some
parts are Win32, some XAML, some web views. It is slow to open things and
it keeps working while you aren't touching it. wexplorer replaces all of
it with one native renderer and one look. The aims:

- **Instant.** Start, quick settings and menus open in about 6 ms. The
  shell's first frame is up about 50 ms after it starts.
- **Quiet.** It uses 0% CPU when you aren't using it, because no timers
  tick in between.
- **Complete.** Every shell surface is replaced, not just restyled. Store
  apps, tray icons, startup apps and shell extensions still work with
  explorer.exe gone.
- **Safe.** A supervisor restarts the shell if it crashes, and falls back
  to explorer.exe if it keeps crashing. Shell extensions run in a
  separate process, so a bad one can't hang the taskbar.

## Quick start

**One command**, in PowerShell (press Win+X, then *Terminal*):

```powershell
# Try it in this session; Explorer comes back when you sign out
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/try.ps1 | iex

# Install it for your account; it starts at your next sign-in
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex
```

Each command downloads the latest release and checks it against the
SHA-256 published with it, stopping if they differ. It then runs the
package's own try script or installer. `get.ps1` in place of `try.ps1`
asks which you want. The script is [scripts/get.ps1](scripts/get.ps1):
read it first if you like. Releases from 0.29.0 on also carry these
scripts, at `…/releases/latest/download/try.ps1` and `install.ps1`.

**Or by hand:**

1. Download `wexplorer-<version>-windows-x64.zip` from the
   [latest release](https://github.com/sha3shaboon/wexplorer-rs/releases/latest)
   and unzip it.
2. Choose how to run it:

| How | What happens | How to go back |
|---|---|---|
| **`scripts\try-now.cmd`** (double-click) | Closes explorer.exe and runs wexplorer in this session. It changes no settings. | Right-click the taskbar, then *Switch to Windows Explorer*, or sign out |
| `wexplorer.exe --dev` | Runs next to Explorer, docked at the screen edge, so you can look around. Tray icons, startup apps and the Win key stay with Explorer in this mode. | Right-click the taskbar, then *Exit wexplorer* |
| **`wexplorer-setup.exe`** | Installs it for everyone or just for you. It starts at your next sign-in. | Settings > Apps > wexplorer > Uninstall |
| `deploy\wexplorer-iso.cmd` | Patches a Windows 11 ISO, so every Windows it installs starts with wexplorer | The same, on that Windows |
| `scripts\install-shell.ps1` | Makes wexplorer your shell from the next sign-in, for you or (with `-Scope Machine`) for everyone | `scripts\uninstall-shell.ps1`, then sign out |

**If you get stuck:** press Ctrl+Shift+Esc for Task Manager, choose *Run new
task* and type `explorer.exe`. Signing out always works too. See
[Troubleshooting](docs/TROUBLESHOOTING.md) for SmartScreen and more.

## A tour

Every picture and clip below comes from CI. A fresh Windows VM runs
wexplorer as the real shell, with explorer.exe stopped, and records itself.
The [design tour workflow](.github/workflows/design-tour.yml) makes them
again on every push.

### The desktop and the look

![The desktop in light mode](docs/img/readme/widgets-light.jpg)

- **Clean edges.** Menus, pop-ups, the taskbar and wexplorer's own
  windows have no hairline frame from Windows, and they appear already
  drawn and vanish at once, so nothing leaves a ghostly outline behind.
- **Calm glass.** Every surface is near-neutral frosted glass over a
  blurred copy of the wallpaper, with a trace of its colour. There is one
  accent colour, one soft shadow and a lit rim. The type is Segoe UI
  Variable, with thin line icons (wexplorer Symbols, built in) and every
  app's own icon. The glass works even with Windows' transparency effects
  off. You can choose Windows' acrylic, blur or Mica instead.
- **Light and dark follow Windows**, live. So does the accent colour, and
  so does our own wallpaper, *Liquid*: molten glass lit from orange round
  to purple.
- **Desktop icons** work as in Explorer, with the same icons and
  thumbnails. You can select, rename, copy and paste, drag and drop,
  resize, sort, and keep icons where you put them. Your own wallpaper
  works too, on every monitor, in fill, fit, stretch, centre, tile or span.
- **A big clock** with the date, the weather and a focus chip, and
  [widgets](#widgets) to its right.
- **Motion.** Surfaces open and close on springs in DirectComposition.
  Motion turns off when Windows' animation effects are off.
- **Themes.** Settings > Personalization starts with a card of themes:
  your look now and six that come with wexplorer (Graphite, Paper, Aurora,
  Ember, Ocean and wexplorer's own), each shown as a small desktop in its
  colours and corners. A click applies one. *Save as theme* writes your
  look, and the pictures it uses, to a `.wextheme` file (a zip with a
  `theme.toml`); opening one, from Settings, Files or
  `wexplorer --theme FILE`, puts it in your Themes folder and applies it.
- **Every part of the look**, live, with a reset button beside each
  setting: an accent and a surface colour for light mode and for dark, a
  tint and its strength for the glass, corners from square to rounder than
  designed, the font and the text size (90% to 120%). Surface colours keep
  their tone in a range where text stays readable.
- **Icon packs.** A folder of SVG or PNG pictures named by what they stand
  for (`folder.svg`, `folder-music.svg`, `drive-removable.svg`, `pdf.svg`,
  `image.svg`, `file.svg`) replaces Windows' folder, drive and file icons in
  Files and on the desktop. Pictures in its `ui` folder, named as the
  shell's symbols are (`ui/wifi.svg`), replace those symbols everywhere,
  tinted like the symbol was. Apps keep their own icons.
- **Wallpapers that change and move.** A second picture for dark mode; a
  folder of pictures named by the time each starts (`07-00.jpg`,
  `19-30.jpg`); a looping video without sound; or one of five small GPU
  shaders (aurora, waves, nebula, gradient, particles) in your accent
  colour that lean toward the pointer and move with the music. A moving
  wallpaper rests on its last frame on battery saver (and on battery
  unless you allow it), behind a full-screen app, while windows cover the
  desktop, and while the PC is locked.

### The taskbar

- **Six styles**, per monitor (Settings › Taskbar › Style):
  - **Islands** (the default): weather on the left; Start, search and your
    apps in the middle; the tray and clock on the right, each a floating
    piece of glass.
  - **Lens**: one capsule in the middle for everything, its status chip
    holding the temperature, tray, clock and bell. A soft accent glow
    glides under the app in front.
  - **Shelf**: no bar. A soft shade rises from the edge, with a big clock
    and the date at the start and your apps standing in the middle.
  - **Rail**: a thin line in your running apps' colours, the active one
    brighter. Point at it and it grows into a full bar with titles; it
    rests again a moment after you leave, and windows get almost the
    whole screen.
  - **Dock**: one floating, rounded dock. **Bar**: a classic full-width
    bar, centred or on the left.

  It sits on any edge (bottom, top, left or right). On the sides, the
  lens floats as islands and the shelf and rail stand as a bar.
- **The Start button** is wexplorer's own mark: a ring with an accent
  dot, in every style.
- **Hide it automatically** (Settings > Taskbar > *Hide automatically*)
  and windows get the whole screen. It slides up when the pointer
  reaches the edge, with Win, Win+T or a swipe from the edge, and when
  an app asks for attention; a second after you leave it, it goes again.
- **Apps are grouped as in Windows 11.** Each group has a count badge and
  a window list on click. Ctrl+click cycles through the windows and
  Shift+click opens a new one. Active, flashing and minimized states,
  tooltips, a right-click menu and overflow all work.
- **The notification area** shows apps' tray icons, with clicks, balloons
  and tooltips working as under Explorer, plus a chevron for the rest.
  It also has volume, network, battery and keyboard-layout indicators.
- **The clock** updates once a minute, with no timer ticking in between.
- **Live meters** (Settings › Taskbar › Live meters) sit beside the tray:
  CPU, memory, network, GPU and disk, each a small moving graph and a
  number. A click opens the system monitor.
- **Taskbar groups.** Drop one pinned app onto another to make a group.
  Its button shows four of its apps in a 2×2 and holds all their windows.
  A click pops up the apps and their windows, and the group's name can be
  edited in place.
- **Folder stacks.** In Files, right-click a folder › Pin to taskbar as a
  stack. Its button pops up the newest files as a grid of thumbnails, or
  a list when there are many. Click a file to open it, or drag it out to
  anywhere.

<p align="center">
  <img src="docs/img/readme/window-list.jpg" width="420" alt="Two Notepad windows grouped under one taskbar button, with the window list open">
</p>

| A group's pop-up | A folder stack |
|---|---|
| ![A taskbar group of four apps, its pop-up open](docs/img/readme/group-pop-up-dark.jpg) | ![A folder stack's grid of newest files](docs/img/readme/stack-dark.jpg) |

### Start and search

- Start opens with **Win, Ctrl+Esc or the Start button**. It shows a
  greeting, pinned apps, a today card with the weather and a focus timer,
  and the files you opened recently.
- **Search as you type** (or press Win+S) across apps, Settings pages,
  commands and **every file on your PC**. The file index comes from
  `wex-search.exe`, a service that follows each NTFS drive's change
  journal and shows each user only the files they can open.
- **All apps**: right-click any app to pin or unpin it, run it as
  administrator or open its file location. The list comes from the same
  place as Windows' Start and is cached, so Start is full from its first
  frame.
- An account footer has folder shortcuts and lock, sign out, restart and
  shut down.
- **Four styles** (Settings > Start > Style), all in vivid glass:
  - **Mosaic:** live tiles for the weather, your next event, what plays
    and the system, then your pins in groups, each tile small, wide or
    large.
  - **Spotlight:** a big search box, the files you were just in, apps
    suggested for this time of day, pins in group tabs and a strip of
    live cards.
  - **Deck:** a Now pane (the time, what plays, what is next, and focus,
    dark mode and keep awake toggles) beside tabs of pins and the day's
    files.
  - **Classic:** the Start above, as it was.
- **Folders and groups:** drag a pin onto another to make a folder,
  between two to reorder, onto a tab or a group's title to move it.
  Right-click to resize a tile, rename a folder or group, or hide a live
  tile.
- **Suggestions** come from what you open and when, learned on this PC
  only, and from apps you just installed.
- **Rich results:** results come under headings with filter chips (Tab
  moves between them) and a preview of the chosen one with its actions
  and their shortcuts: Ctrl+Shift+Enter runs as administrator, Ctrl+P
  pins, Ctrl+Shift+C copies a file's path.

| Start | Search |
|---|---|
| ![Start in dark mode](docs/img/readme/start-dark.jpg) | ![Start searching](docs/img/readme/search-dark.jpg) |

### The island

A dark capsule at the top of the screen shows what is going on, then
springs open to show more. You can drag it to the bottom of the screen
or into the taskbar.

- **Live activities:** what's playing, with its art and controls; volume
  and brightness; timers, a stopwatch and alarms; long copies; screen
  recording; the microphone or camera in use; charging; Bluetooth.
- **Two at once:** with two activities it splits into a capsule and a
  bubble.
- **Three looks:** *Liquid* (black glass whose rim glows in the colour of
  what plays), *Frost* (frosted glass over your wallpaper) and *Capsules*
  (one capsule for each thing, splitting apart and merging back).
- **With nothing going on** it can hide, rest as a *sliver* that grows
  into the glance when you point at it, show the *glance* (the time, the
  weather and what is next; a click opens it into a card), or go *live*:
  the glance, and up to three activities side by side.
- **Pages, a click away:** the shelf, your clipboard, the day's sun arc,
  prayer times, what plays, focus, devices and their batteries, a scratch
  note and the system. They come as tabs, a deck of cards or a rail, and
  you choose which pages it keeps.
- **Drop files on it** to keep them on the shelf, share them, copy their
  paths, move them to a folder you used lately, zip them, or convert or
  halve pictures. The targets come as four drops, two halves or a fan.
- **Notifications** drop in as a banner you can act on or dismiss.
- **Flyouts grow out of it.** Quick settings and the notification centre
  morph out of the capsule and shrink back into it. Scroll over it to
  change the volume.
- If you like, it hides over full-screen apps and games, or when nothing
  is going on.
- Type `timer 10m tea` or `alarm 6:45 weekdays` in the
  [command palette](#the-command-palette).

| Open | A notification | Quick settings out of the island |
|---|---|---|
| ![The island open on a timer](docs/img/readme/island-open-dark.jpg) | ![A notification in the island](docs/img/readme/island-notification-dark.jpg) | ![Quick settings grown out of the island](docs/img/readme/island-quick-dark.jpg) |

### Widgets

There is a board of glass widgets on the desktop, and a second board in a
panel that **Win+W** opens.

- **Today:** the weather, battery and a focus timer.
- **System monitor:** processor, memory, GPU, disk and network, each with
  its last minute.
- **Notes and to-do lists** you type into in place. They are kept as
  Markdown in `%APPDATA%\wexplorer\notes`.
- **Agenda** from your calendar links and Windows' own calendars, and
  **world clocks**.
- **Now playing** with its album art, and a **photo frame**.
- Each widget comes in small, medium or large and has its own options on
  right-click. *Edit widgets* adds, removes and drags them on a snapping
  grid.

![Editing widgets: dragging one on the grid](docs/img/readme/widgets-edit.jpg)

### Quick settings

<p align="center">
  <img src="docs/img/readme/clip-quick-settings.webp" width="520" alt="Quick settings opening, its sound page, and back">
</p>

**Win+A**, or the status island on the taskbar, opens quick settings:

- **Wi-Fi** with the network list and connecting, **Bluetooth** with
  pairing, and **Cast** and **Project**.
- Airplane mode, night light, dark mode, focus, energy saver,
  accessibility and Surface mode.
- **Brightness and volume** sliders, the sound output, and the media
  that's playing.
- It all works without explorer.exe, through Windows' own APIs.

| Dark | Light |
|---|---|
| ![Quick settings in dark mode](docs/img/readme/quick-settings-dark.jpg) | ![Quick settings in light mode](docs/img/readme/quick-settings-light.jpg) |

### Notifications and the calendar

<p align="center">
  <img src="docs/img/readme/clip-notifications.webp" width="520" alt="A toast slides in, then the notification centre opens over the calendar">
</p>

- **Toasts** slide in as hairline cards, with pictures, progress bars,
  buttons and reply boxes. wexplorer reads Windows' own notification
  store, so every app's notifications arrive.
- **Win+N** opens the notification centre over a calendar. Notifications
  are grouped by app, and live ones update in place.
- **Volume and media keys** show a small on-screen display, or show in
  the island.
- Windows' own leftover pop-ups are hidden.

| Notification centre | Toast with a reply box |
|---|---|
| ![The notification centre and the calendar](docs/img/readme/notifications-dark.jpg) | ![A toast with a picture, a progress bar and a reply box](docs/img/readme/toast-reply.jpg) |

### The command palette

**Alt+Space** opens one box for everything:

- Apps, windows, files, Settings pages and shell commands.
- A **calculator** (`2+3*4`), and **timers and alarms**.
- Prefixes: `>` runs a command, `?` searches the web, `@` lists your open
  windows and `/` searches files.

| Results | The calculator |
|---|---|
| ![The palette in dark mode](docs/img/readme/palette-dark.jpg) | ![The palette calculating 2+3*4](docs/img/readme/palette-calc.jpg) |

### Clipboard, emoji and screen tools

| Emoji and symbols (Win+.) | Screenshot (Win+Shift+S) | Colour picker (Win+Shift+C) |
|---|---|---|
| ![The emoji panel searching for "grinning face"](docs/img/readme/emoji.jpg) | ![The screenshot bar: area, window, screen and recording](docs/img/readme/screenshot.jpg) | ![The colour picker's magnifier](docs/img/readme/color-picker.jpg) |

- **Clipboard history (Win+V)** keeps text and pictures, and you can pin
  items. **Win+.** gives emoji, kaomoji and symbols, with search.
- **Screenshots:** Win+Shift+S or Print Screen. Choose an area, a window
  or the whole screen. The picture is copied and saved, with a toast to
  open or share it.
- **Screen recording:** Win+Shift+R records to MP4 through FFmpeg, with a
  small control, while the island shows the time.
- **Text from the screen:** press Win+Shift+T and drag round anything.
  Its text is copied, using Windows' own OCR.
- **Colour picker:** Win+Shift+C copies the colour under a magnifier,
  as HEX, RGB or HSL. The colours you pick are kept in a panel at the top
  of the screen.
- **Screen ruler:** Win+Shift+M measures the spacing around the pointer,
  one direction, or a box you drag, snapping to edges. A click copies
  the reading.
- **Keep on top:** Win+Ctrl+T pins the window you're in above the rest.
- **Keep awake:** a quick settings tile keeps the PC (and, if you like,
  the screen) from sleeping for half an hour, an hour or two, until a
  time, or until you turn it off. The island shows a coffee cup and the
  time left.
- **Workspaces:** save the open windows under a name, from the taskbar's
  right-click menu, Start or the palette ("save workspace Coding").
  Opening it puts every window back on its monitor, at its place and
  size, and starts the apps that aren't running.
- **Drop shelf:** shake the pointer while dragging, or hold the drag at
  the screen's right edge, and a shelf opens to park files, text, links
  and pictures on while you find where they go. Win+Shift+D and a
  taskbar button open it too, and it keeps what it holds across
  restarts.
- **Notes that stick to things:** Win+Shift+N puts a note on the
  document, folder, app or website in the window in front. It hangs from
  the top of that window as a small coloured tab whenever the thing is
  open, and opens as a card to write in. Files marks noted items.

### Files

| Cards view | Details view |
|---|---|
| ![Files in the Cards view, with previews](docs/img/readme/files-cards-dark.jpg) | ![Files in the details view](docs/img/readme/files-details-dark.jpg) |

wexplorer's file manager opens for Win+E, for desktop folders and for
`explorer.exe PATH`. After `wexplorer --register-folders`, other apps'
*Show in folder* opens it too.

- **A navigation rail** with Quick access and a storage card. **Tabs**
  sit in the title bar, with a breadcrumb address bar, back and forward.
- **Views:** Cards with picture previews, details, tiles, and three icon
  sizes. Filter chips narrow the list by kind (folders, images,
  documents, videos, music).
- **Huge folders:** a folder of 100,000 files lists in about 140 ms, with
  the first items after about 25 ms. Slow and network drives never block
  the window.
- **Search** through every folder below, and type-to-find.
- **A preview pane**, and **Quick Look** with Space.
- **Every file operation**, with a progress card and speed graph, and a
  clear dialog when names clash (skip, keep both or replace).
- **Archives are folders.** You can open and browse zip, 7z and tar
  (plain, gz, xz or bz2) archives and copy out of them, and compress to
  zip or 7z.
- **Properties:** size, contents, dates, owner and your access, with
  read-only and hidden switches.
- **Context menus** include other apps' entries (Open with, Send to,
  7-Zip and so on). They are built in a separate process.
- **Tools** (right-click › Tools):
  - **Batch rename** (F2 with several selected): find and replace, with
    regex, case and numbering (`{n:2}`, `{date}`, `{name}`). Every new
    name is previewed, clashes are flagged, and Ctrl+Z undoes it.
  - **Resize pictures** to Small, Medium, Large or Phone, as copies or
    in place, as JPEG, PNG or the same format.
  - **What's using this?** lists the programs that hold a file open, and
    can ask them to close.
  - **Find duplicates** by size, then content. All but the oldest copy
    are marked, and you choose what goes to the Recycle Bin.

| A copy in progress | Name conflict | Properties |
|---|---|---|
| ![The copy progress card with its speed graph](docs/img/readme/copy-progress.jpg) | ![The name conflict dialog](docs/img/readme/conflict.jpg) | ![The Properties sheet](docs/img/readme/properties.jpg) |

![A folder of 100,000 files with one selected and the preview pane](docs/img/readme/huge-folder.jpg)

### Window switching, snapping and tiling

| Alt+Tab | Task View (Win+Tab) |
|---|---|
| ![Alt+Tab with live previews](docs/img/readme/alt-tab.jpg) | ![Task View with the desktop strip](docs/img/readme/task-view-dark.jpg) |

- **Alt+Tab** shows live previews in most-recently-used order. A quick tap
  switches straight back.
- **Task View** shows every window and your **virtual desktops**.
  Win+Ctrl+Left, Right, D and F4 switch, add and close desktops.
- **Snapping:** Win+arrows, the **Win+Z snap layouts** flyout, and **snap
  assist**, which offers your other windows for the empty side. Snapped
  windows become **snap groups**, which come back together from the
  taskbar or Alt+Tab.
- Win+Shift+Left and Right move a window to the next monitor.
- Releasing Alt or Win never opens a menu bar or Windows' Start.

| Snap layouts (Win+Z) | Snap assist |
|---|---|
| ![The snap layouts flyout](docs/img/readme/snap-layouts.jpg) | ![Snap assist offering the other windows](docs/img/readme/snap-assist.jpg) |

**Tiling**, for keyboard people: Win+Shift+E turns on an i3-style tiling
window manager for every desktop and monitor, with i3's keys and Win as
`$mod`. Choose between i3's manual splits (with tabs and stacks),
scrolling columns, main and stack, and a spiral. Workspaces are your
virtual desktops, and dialogs float. There are gaps and a focus outline,
and windows slide into place. Drag a window onto another to swap them,
or drag the edge between two to resize. Turn it off and every window
goes back where it was. See the [keys](docs/USER-GUIDE.md#tiling).

![Files and Settings tiled side by side, with an outline round the focused window](docs/img/readme/show-tiling.jpg)

### Settings

![wexplorer's Settings app on the Personalization page, in dark mode](docs/img/readme/settings-dark.jpg)

Start's Settings button, and the gears in quick settings and in folder
windows, open wexplorer's own **Settings**:

- A **home page** with your PC, light and dark mode, colour seeds, Wi-Fi,
  and tiles for the display, sound, battery and storage.
- **Pages** for the taskbar, Start, widgets, the island, files,
  multitasking, Surface mode, notifications, weather, accessibility and
  the shell. They use switches, chips and sliders, and link to Windows'
  own Settings pages.
- Each change writes one line of `config.toml` and applies at once.
  `wexplorer --settings taskbar` opens a page directly.
- **Check for updates** fetches new versions from GitHub Releases.

### Task Manager

| Processes | Performance |
|---|---|
| ![Task Manager's Processes page in dark mode](docs/img/readme/taskmgr-processes.jpg) | ![Task Manager's Performance page](docs/img/readme/taskmgr-performance.jpg) |

`wex-taskmgr.exe` replaces taskmgr.exe everywhere: Ctrl+Shift+Esc,
Ctrl+Alt+Del and Run.

- **Processes** are grouped by app, with search, *End task* and *Run new
  task*.
- **Performance** has graphs for the CPU (overall or each core), memory,
  each disk, network and GPU.
- **Startup apps, users, details and services.**
- It opens without UAC, and offers *Run as administrator* when an action
  needs it.

### Downloads

`wex-downloads.exe` is a download manager with its own window and
taskbar button, like Task Manager.

- **Adding a download:** paste a link into its bar, drop a link (or a
  `.url` file) on its window, or type `download <link>` in the palette.
  The **browser extension** for Edge, Chrome and Firefox hands every
  download to it, except from sites you exclude.
- **Fast:** each file is fetched over several connections at once (8 by
  default, up to 16). When one finishes its part, it takes half of the
  biggest part still going. Each card's bar shows every part filling in.
- **Resumable:** pausing, closing the app, a restart or a dropped network
  loses nothing. It goes on from where it stopped if the file on the
  server is still the same (same size and ETag or date). Dropped
  connections are tried again, waiting a little longer each time.
- **Queue, limits and a schedule:** how many download at once, a speed
  limit shared by all of them, and hours when downloads may run (for
  example 1:00-7:00).
- **Saved to your Downloads folder** (or a folder you choose in its
  settings). A name that is already taken gets " (2)". Finished files get
  the Mark of the Web, as a browser's downloads do.
- **In the shell:** the island shows the name, how far it is, the speed
  and the time left, with Pause and Open buttons. Its taskbar button
  fills up as it goes. When a download finishes, a toast offers to open
  it or show it in its folder.
- **The extension** is in the `extension` folder next to the app. In Edge
  or Chrome: Extensions › Developer mode › Load unpacked. In Firefox:
  about:debugging › Load Temporary Add-on. Setup has already told the
  browsers where the app is. Private windows are left alone.
- HTTP and HTTPS, through Windows' own WinHTTP.

### Media

| Music library | Video with subtitles | Photo editor |
|---|---|---|
| ![The music library's albums](docs/img/readme/media-albums.jpg) | ![A video playing with subtitles](docs/img/readme/media-video.jpg) | ![The photo editor's adjustments](docs/img/readme/media-photo.jpg) |

*The media self-test plays generated test patterns, so these show coloured
bars instead of real films.*

`wex-media.exe` is one app for photos, video and music:

- **Photos:** zoom, slideshow, rotate, crop and colour adjustments, then
  Save or Save a copy.
- **Video:** exact seeking, 0.25× to 2× speed, subtitles and audio tracks,
  and full screen. Decoding uses FFmpeg's LGPL DLLs, which ship in the
  zip.
- **Music:** a library of your Music folder (albums with covers, artists,
  genres, playlists) and a queue with shuffle and repeat. Media keys and
  the lock screen's controls work, and a mini player stays on top.
- **Online:** add your YouTube account to search, follow subscriptions and
  open playlists. Videos play in Media's own player through yt-dlp, and
  can be downloaded to watch offline. Spotify's playlists and library
  drive your devices through Spotify Connect.
- Press **Space** in a folder window for Quick Look.

### Menus, the run box and keys

| Win+X | A desktop context menu |
|---|---|
| ![The Win+X power menu](docs/img/readme/win-x.jpg) | ![A context menu with 7-Zip's submenu, from the menu host](docs/img/readme/context-menu.jpg) |

- **Menus** for Win+X (also on right-click of Start), windows, the taskbar
  and the desktop, with keyboard navigation and mnemonics.
- **The run box (Win+R)** has history and inline completion.
  Ctrl+Shift+Enter runs as administrator, and paths with spaces work
  without quotes.
- **Keys**, when Explorer isn't running:

| Keys | What they do |
|---|---|
| Win, Ctrl+Esc | Start |
| Win+S | Search |
| Alt+Space | Command palette |
| Win+A | Quick settings |
| Win+N, Win+Alt+D | Notifications and the calendar |
| Win+W | Widgets |
| Win+E | Files |
| Win+R | Run |
| Win+X | Power menu |
| Win+D | Show desktop |
| Alt+Tab, Win+Tab | Switcher, Task View |
| Win+Ctrl+Left, Right, D, F4 | Virtual desktops |
| Win+arrows, Win+Z | Snap, snap layouts |
| Win+Shift+Left, Right | Move a window to the next monitor |
| Win+V, Win+. | Clipboard history, emoji |
| Win+Shift+S, Print Screen | Screenshot |
| Win+Shift+R | Record the screen |
| Win+Shift+T | Text from the screen |
| Win+Shift+C | Colour picker |
| Win+Ctrl+T | Keep on top |
| Ctrl+Shift+Esc | Task Manager |

### Several monitors, tablets and accessibility

| Surface mode | High contrast | Right to left |
|---|---|---|
| ![Surface mode: Start full screen, opened by a swipe up](docs/img/readme/surface.jpg) | ![High contrast: system colours everywhere](docs/img/readme/high-contrast.jpg) | ![A folder window mirrored right to left](docs/img/readme/right-to-left.jpg) |

- **Several monitors:** each monitor gets its own taskbar. A window's
  button shows on every bar or only on its own monitor's. Per-monitor DPI
  works everywhere.
- **Surface mode:** on a tablet or 2-in-1 the shell turns touch-first by
  itself, or from a quick settings tile:
  - Everything gets larger.
  - The taskbar collapses to a thin bar over full-screen apps.
  - You drag and flick to scroll, press and hold for menus, swipe toasts
    away and pinch folders.
  - Swiping in from the edges opens notifications, Task View and Start.
  - Start goes full screen, and the touch keyboard opens for text boxes.
- **Accessibility:** every surface is visible to UI Automation, so
  Narrator, NVDA and voice access can read and use it, text boxes
  included. High contrast themes and right-to-left layouts follow Windows,
  and animations stop when Windows' animation effects are off.

### Under the hood

- **It is the real shell.** It registers as the shell (`SetShellWindow`,
  `SetTaskmanWindow`, a `Progman` desktop, the work area, hidden
  minimized windows). Startup apps run once per sign-in, AppBar docks get
  their screen edge, and a changed environment reaches the apps you start
  next.
- **Store apps without explorer.exe.** Settings, the Store and Store apps
  start through Windows' own Store-app host (`ShellAppRuntime.exe`), which
  wexplorer runs in place of explorer.exe. This needs Windows 11 24H2 or
  later.
- **A supervisor** restarts the shell after a crash, saves a crash dump,
  and falls back to explorer.exe after repeated crashes.
- **Shell extensions** (context menu entries) run in a separate process,
  which is restarted if it hangs or crashes.

## Speed

These numbers are from the latest CI run. CI uses a Windows Server VM with
no GPU, so Windows draws in software. wexplorer runs as the real shell,
with explorer.exe stopped. Every number has a budget, and CI fails if a
number goes over it.

| What | Median | Budget |
|---|---|---|
| First frame after the shell starts | 47 ms | 400 ms |
| Start opens | 6.3 ms | 25 ms |
| Quick settings opens | 6.1 ms | 25 ms |
| Alt+Tab opens (once it shows) | 4.3 ms | 20 ms |
| Menus open | 6.0 ms | 25 ms |
| Notification centre opens | 7.8 ms | 25 ms |
| The emoji panel opens | 6.3 ms | 25 ms |
| Task View opens | 20 ms | 40 ms |
| A folder window opens | 48 ms | 60 ms |
| The slowest first open of any of these | 83 ms | 150 ms (worst, not median) |
| A frame's work | 3.2 ms | 6 ms (16 ms at the 95th percentile) |
| A key or click is answered on screen | 64 ms | 66 ms (95th percentile, with up to three waits for the screen) |
| A folder of 100,000 files lists | 1.5 s just after the files are made, 0.14 s after that (first items after 24 ms; 0.9 s the first time) | 5 s |
| CPU while idle | 0.5% | under 1% |
| CPU with the live meters on | 1.2% | under 3% |
| Private memory after the whole self-test | 108 MB | 130 MB |

These are wexplorer's own timings, from the moment it is asked until its
frame is drawn. The self-test runs 621 checks in shell mode. See
[docs/M14-TEST-PLAN.md](docs/M14-TEST-PLAN.md) for how it measures.

### Next to Explorer

The same runner also times both shells from outside, the way you would see
them: `wex-bench` presses the keys and watches the screen until it changes
and then keeps still. It runs once with Explorer as the shell and once with
wexplorer, ten presses each after a first one.

| | Explorer | wexplorer | |
|---|---:|---:|---|
| Start (Win) | 94 ms | 67 ms | 1.4× sooner |
| Start, the first time | 158 ms | 45 ms | 3.5× sooner |
| A Files window (Win+E) | 275 ms | 101 ms | 2.7× sooner |
| A Files window, until it keeps still | 930 ms | 148 ms | 6.3× sooner |
| A Files window, the first time | 2,056 ms | 80 ms | 26× sooner |
| Alt+Tab | 141 ms | 177 ms | 1.3× later |
| Private memory | 213 MB | 88 MB | 2.4× less |
| Working set | 598 MB | 221 MB | 2.7× less |

Explorer's memory is explorer.exe with the processes behind its Start,
notifications and search (StartMenuExperienceHost, ShellExperienceHost
and SearchHost); wexplorer's is the one wexplorer.exe. One look at the
screen took about 29 ms in wexplorer's turn and 16 ms in Explorer's, so
each time is good to about that much.

Alt+Tab is the one wexplorer loses. It waits up to 120 ms before showing
the switcher, so that a quick Alt+Tab switches straight back without
anything flashing up, and Windows waits less. The wait learns: after a
few quick Alt+Tabs it is only as long as yours take (never under 60 ms),
and a second Tab shows the switcher at once. The bench only holds Alt
down, so it always sees the full wait. Set `show_delay_ms` under
`[switcher]` lower, or to 0, if you'd rather see it at once.

## Install for good

- **One command:** `irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex`
  downloads, checks and runs `wexplorer-setup.exe` for your account.
  For every account, use `get.ps1` and choose *E*.
- **`wexplorer-setup.exe`** installs on a running Windows, for everyone or
  for one account. It updates in place and uninstalls from Settings > Apps.
  Everything is inside it: the shell, Task Manager, Media, the search
  service and FFmpeg.
- **`deploy\wexplorer-iso.cmd`** patches any Windows 11 ISO, so new
  installs start with wexplorer.

See [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Configure

Everything is in `%APPDATA%\wexplorer\config.toml`, which reloads the
moment you save it. The Settings app writes the same file.
[config/default.toml](config/default.toml) lists every option with its
default. For example:

```toml
[theme]
mode = "auto"          # "auto" (follow Windows), "light" or "dark"

[taskbar]
position = "bottom"    # "bottom", "top", "left" or "right"
style = "islands"      # "islands", "bar", "dock", "lens", "shelf" or "rail"
alignment = "center"   # "center" or "left"

[taskbar.meters]
show = true            # live meters beside the tray
gpu = true             # cpu, memory and network are on by default

[[taskbar.pinned]]     # a folder stack
name = "Downloads"
command = 'C:\Users\me\Downloads'
stack = true

[island]
enabled = true
placement = "top"      # "top", "bottom" or "taskbar"
idle = "auto"          # with nothing to show: "auto", "hide" or "pill"
```

## Build from source

```powershell
# On Windows, with the MSVC toolchain
cargo build --release          # wexplorer.exe, wex-taskmgr.exe, wex-media.exe, wex-search.exe, wexplorer-setup.exe
ci\ffmpeg.ps1                  # FFmpeg 7.1 LGPL DLLs into target\release\ffmpeg\ (and sample media)
cargo test --workspace

# The end-to-end self-test on your own machine or VM (screenshots and report.json)
target\release\wexplorer.exe --dev --selftest .\selftest-out

# The design tour (every surface in dark and light) and the README's clips
target\release\wexplorer.exe --selftest .\tour --tour
target\release\wexplorer.exe --selftest .\clips --clips
```

To make a one-file setup with everything inside:

```powershell
$env:WEX_EMBED_EXE = "$PWD\target\release\wexplorer.exe"
$env:WEX_EMBED_TASKMGR = "$PWD\target\release\wex-taskmgr.exe"
$env:WEX_EMBED_MEDIA = "$PWD\target\release\wex-media.exe"
$env:WEX_EMBED_FFMPEG = "$PWD\target\release\ffmpeg"
cargo build --release -p wexplorer-setup
```

From Linux or macOS you can run the core tests and check the Windows code:

```sh
cargo test --workspace
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu
```

## How it's laid out

| Crate | What it does |
|---|---|
| [`wex-core`](crates/wex-core) | Platform-independent logic, unit-tested on any OS: config, the taskbar model and layout, tray and AppBar protocols, Start, search ranking, menus, text editing, the file manager's listings, sorting and views, the key router, Alt-Tab, Task View and snap layouts, quick settings, the calendar, widgets, the island, design tokens and the settings model. |
| [`wex-win`](crates/wex-win) | The native Windows layer: the D3D11, Direct2D, DirectWrite and DirectComposition renderer, windows and DPI, text boxes, icons, backdrops, Core Audio, the clipboard and capture. |
| [`wexplorer`](crates/wexplorer) | The shell: supervisor, shell registration, taskbar, tray, desktop, Start, the island, widgets, flyouts, notifications, folder windows, Alt-Tab, Task View, snapping, the palette, the screen tools, Settings and the self-test. |
| [`wex-taskmgr`](crates/wex-taskmgr) | `wex-taskmgr.exe`, Task Manager. |
| [`wex-media`](crates/wex-media) | `wex-media.exe`: photos, video, music, YouTube and Spotify, and Quick Look. FFmpeg is loaded at run time. |
| [`wex-downloads`](crates/wex-downloads) | `wex-downloads.exe`: the download manager over WinHTTP, and the browser extension's native messaging host. The extension is in [`extension/`](extension). |
| [`wex-search`](crates/wex-search) | `wex-search.exe`: the file index, as a service following NTFS change journals or as one account's indexer. |
| [`wex-archive`](crates/wex-archive) | Archives as folders. |
| [`wexplorer-setup`](crates/wexplorer-setup) | `wexplorer-setup.exe`: installs, updates and removes wexplorer. |
| [`deploy/`](deploy) | The ISO patcher and offline image servicing. |

## Documentation

- [User guide](docs/USER-GUIDE.md): the keys, the look, updates and going
  back to Explorer.
- [Troubleshooting](docs/TROUBLESHOOTING.md): getting Explorer back,
  SmartScreen, checking a download, and where the logs are.
- [Architecture](docs/ARCHITECTURE.md): how it fits together.
- [Design](docs/DESIGN.md): the look, its tokens and motion.
- [Roadmap](docs/ROADMAP.md): every milestone, what each one added, and
  what comes next.
- [Translating](docs/TRANSLATING.md): the eight languages, fixing a
  string on your own machine, and adding one for everyone.
- [Deployment](docs/DEPLOYMENT.md): setup, the ISO patcher and machine
  config.
- Manual test plans:
  [M1](docs/M1-TEST-PLAN.md) · [M2](docs/M2-TEST-PLAN.md) ·
  [M3](docs/M3-TEST-PLAN.md) · [M4](docs/M4-TEST-PLAN.md) ·
  [M5](docs/M5-TEST-PLAN.md) · [M6](docs/M6-TEST-PLAN.md) ·
  [M7](docs/M7-TEST-PLAN.md) · [M8](docs/M8-TEST-PLAN.md) ·
  [M9](docs/M9-TEST-PLAN.md) · [M10](docs/M10-TEST-PLAN.md) ·
  [M12](docs/M12-TEST-PLAN.md) · [Media](docs/M12.5-TEST-PLAN.md) ·
  [Media online](docs/MEDIA-ONLINE-TEST-PLAN.md) ·
  [M13](docs/M13-TEST-PLAN.md) · [M14](docs/M14-TEST-PLAN.md) ·
  [M15](docs/M15-TEST-PLAN.md) · [M16](docs/M16-TEST-PLAN.md) ·
  [M17](docs/M17-TEST-PLAN.md) · [Design](docs/DESIGN-TEST-PLAN.md) ·
  [Surface](docs/SURFACE-TEST-PLAN.md) · [M18](docs/M18-TEST-PLAN.md) ·
  [M19](docs/M19-TEST-PLAN.md) · [M20](docs/M20-TEST-PLAN.md) ·
  [M21](docs/M21-TEST-PLAN.md) · [M22](docs/M22-TEST-PLAN.md) ·
  [M23](docs/M23-TEST-PLAN.md) · [M24](docs/M24-TEST-PLAN.md) ·
  [M25](docs/M25-TEST-PLAN.md) · [M26](docs/M26-TEST-PLAN.md) ·
  [M27](docs/M27-TEST-PLAN.md) · [M28](docs/M28-TEST-PLAN.md) · [M30](docs/M30-TEST-PLAN.md) ·
  [M31](docs/M31-TEST-PLAN.md) · [M32](docs/M32-TEST-PLAN.md) · [M33](docs/M33-TEST-PLAN.md) · [M34](docs/M34-TEST-PLAN.md) · [M35](docs/M35-TEST-PLAN.md)

## License

MIT OR Apache-2.0, at your choice.
