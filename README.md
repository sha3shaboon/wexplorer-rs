<div align="center">

# wexplorer

**Windows 11's desktop, rebuilt from scratch to be instant.**

Start, the taskbar, your files, notifications, Alt+Tab and the lock screen,
plus a lot that Windows never had. All of it opens before you finish blinking.

[![CI](https://github.com/sha3shaboon/wexplorer-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/sha3shaboon/wexplorer-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/sha3shaboon/wexplorer-rs?color=0a5bd6)](https://github.com/sha3shaboon/wexplorer-rs/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/sha3shaboon/wexplorer-rs/total?color=0a5bd6)](https://github.com/sha3shaboon/wexplorer-rs/releases)
[![Stars](https://img.shields.io/github/stars/sha3shaboon/wexplorer-rs?style=flat&color=0a5bd6)](https://github.com/sha3shaboon/wexplorer-rs/stargazers)
[![Views](https://hits.sh/github.com/sha3shaboon/wexplorer-rs.svg?label=views&color=0a5bd6)](https://hits.sh/github.com/sha3shaboon/wexplorer-rs/)
<br>
![Windows 11 22H2+](https://img.shields.io/badge/Windows%2011-22H2%2B-555)
![Rust](https://img.shields.io/badge/written%20in-Rust-555)
![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-555)

[![wexplorer in 20 seconds: explorer.exe is killed, the new shell blooms in, Start, quick settings and menus open in a few milliseconds, every surface, the drop shelf and sticky notes](docs/brag/teaser.webp)](docs/brag/wexplorer-launch.mp4)

**[▶ Launch video](docs/brag/wexplorer-launch.mp4)** (21 s) ·
**[▶ Feature tour](docs/brag/wexplorer-features.mp4)** (31 s) ·
**[▶ More videos](#videos)**

**[Install](#install)** · **[Features](#features)** · **[Speed](#speed)** ·
**[Configure](#configure)** · **[Build](#build-from-source)** · **[Docs](#documentation)**

</div>

---

## What's new in 1.8

**The island opens into pages, and takes your files.** Click its glance for
nine pages: your shelf, your clipboard, the day's sun arc, prayer times,
what's playing, focus, devices and their batteries, a scratch note and the
system. Drag files onto it to keep them, share them, copy their paths, move
them, zip them, or convert or halve pictures. Every layout and every page
is a choice in **Settings › Island**.

| Pages as tabs | Pages as a deck | Pages on a rail |
|---|---|---|
| ![The island's Day page, with tabs](docs/img/readme/island-hub-dark.jpg) | ![The Prayer times page as a deck of cards](docs/img/readme/island-hub-deck-dark.jpg) | ![The System page beside a rail of page icons](docs/img/readme/island-hub-rail-dark.jpg) |

<p align="center"><img src="docs/img/readme/island-drop-fan-dark.jpg" width="760" alt="Files dragged to the island: Keep, Share, Copy path, Move to, Zip, Convert and Resize fanned out under it"></p>

Every release is listed in the [roadmap](docs/ROADMAP.md).

## Install

Press **Win+X**, choose **Terminal**, and paste one line:

```powershell
# Try it now, just for this session (sign out and Explorer is back)
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/try.ps1 | iex

# Or keep it: it starts every time you sign in, and uninstalls from Settings › Apps
irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex
```

Each command downloads the latest release and checks it against the SHA-256
published with it before anything runs. The script is
[scripts/get.ps1](scripts/get.ps1); read it first if you like.

<details>
<summary><b>Other ways to run it</b></summary>

<br>

Download `wexplorer-<version>-windows-x64.zip` from the
[latest release](https://github.com/sha3shaboon/wexplorer-rs/releases/latest),
unzip it, and pick one:

| How | What happens | How to go back |
|---|---|---|
| `scripts\try-now.cmd` (double-click) | Closes explorer.exe and runs wexplorer in this session. Nothing is changed for good. | Right-click the taskbar › *Switch to Windows Explorer*, or sign out |
| `wexplorer.exe --dev` | Runs next to Explorer so you can look around. Tray icons, startup apps and the Win key stay with Explorer. | Right-click the taskbar › *Exit wexplorer* |
| `wexplorer-setup.exe` | Installs it for everyone or just for you, from the next sign-in. Updates in place. | Settings › Apps › wexplorer › Uninstall |
| `scripts\install-shell.ps1` | Makes it your shell from the next sign-in; `-Scope Machine` for everyone. | `scripts\uninstall-shell.ps1`, then sign out |
| `deploy\wexplorer-iso.cmd` | Patches a Windows 11 ISO so every Windows it installs starts with wexplorer. | The same, on that Windows |

More in [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

</details>

**If you get stuck:** press Ctrl+Shift+Esc, choose *Run new task* and type
`explorer.exe`, or simply sign out. [Troubleshooting](docs/TROUBLESHOOTING.md)
covers SmartScreen and more.

## Features

<p align="center"><a href="docs/brag/wexplorer-features.mp4"><img src="docs/brag/features-teaser.webp" width="860" alt="The feature tour: tiling with four layouts, Alt-Tab and Task View, the island, widgets, bulk rename and zips in Files, the colour picker, emoji and screenshots, taskbar meters, stacks and groups, replying to a notification, Task Manager and Media, the lock screen, Arabic, high contrast and touch"></a></p>

This is the short version. Every surface in detail is in
**[docs/FEATURES.md](docs/FEATURES.md)**.

### A taskbar that's yours

Six looks, for every screen or one at a time (**Settings › Taskbar ›
Style**): **Islands** float the weather, your apps and the clock apart;
**Lens** gathers everything into one glowing capsule; **Shelf** has no bar
at all; **Rail** rests as a thin line and grows under the pointer; **Dock**
and **Bar** for something familiar, on any edge.

<p align="center"><img src="docs/img/readme/clip-taskbar-styles.webp" width="900" alt="The taskbar changing from islands to lens, shelf, dock and bar, then the rail growing under the pointer and resting again"></p>

Drop one app onto another to make a **group**, pin a folder as a **stack**
of its newest files, turn on **live meters**, or let it **hide** until you
need it.

| Groups | Folder stacks |
|---|---|
| ![A taskbar group of four apps, its pop-up open](docs/img/readme/group-pop-up-dark.jpg) | ![A folder stack's grid of newest files](docs/img/readme/stack-dark.jpg) |

### The island

A capsule at the top of the screen shows what's playing, your timers, the
volume, a download or a call, and springs open when you want more.
Notifications drop into it and quick settings grows out of it. Click it for
its pages; drag files onto it to act on them. It comes in three looks:
*Liquid*, *Frost* and *Capsules*.

<p align="center"><img src="docs/img/readme/clip-island.webp" width="760" alt="The island: a timer, a stopwatch, the volume, a notification, and quick settings growing out of it"></p>

### Start and search that keep up with your typing

Press Win and type. Apps, settings and every file on your PC turn up as
fast as you type. Pick **Mosaic** (live tiles and groups), **Spotlight**
(search first, with suggestions), **Deck** (a Now pane beside your apps) or
**Classic**.

<p align="center"><img src="docs/img/readme/clip-start.webp" width="760" alt="Start opening and searching"></p>

### A desktop that looks the part

Frosted glass, one accent colour, soft shadows and smooth motion. Light and
dark follow Windows, live. Make it yours with themes (share them as
`.wextheme` files), colours per mode, glass tint, corners, fonts, icon
packs, and wallpapers that move: a looping video, or an aurora, waves or
nebula that follows your pointer.

<p align="center"><img src="docs/img/readme/clip-light-and-dark.webp" width="860" alt="Switching between dark and light mode: every surface and the wallpaper follow"></p>

### Quick settings, notifications and widgets

Wi-Fi, Bluetooth, sound, brightness and night light in one tap. Reply to a
message right from its notification, with the calendar beside it. Widgets
on the desktop (weather, focus, system, notes, agenda, world clocks, music,
photos), and a second board on **Win+W**.

| Quick settings | Notifications and the calendar | Reply in place |
|---|---|---|
| ![Quick settings](docs/img/readme/quick-settings-dark.jpg) | ![The notification centre and the calendar](docs/img/readme/notifications-dark.jpg) | ![A notification with a reply box](docs/img/readme/toast-reply.jpg) |

### Files, the way it should feel

Tabs, big previews, and a peek at any file with **Space**. Zip and 7z
archives open like folders. Rename a hundred files at once, find
duplicates, and see what's locking a file. Huge folders and slow network
drives never freeze the window.

| Cards with previews | Rename many files at once |
|---|---|
| ![Files in the Cards view, with previews](docs/img/readme/files-cards-dark.jpg) | ![Batch rename, previewing every new name](docs/img/readme/show-rename.jpg) |

### Windows where you want them

Alt+Tab with live previews, Task View with your desktops, and snap layouts
for two, three or four windows. Press **Win+Shift+E** and every window
**tiles** itself, with four layouts and the keys i3 fans know. Press it
again and everything goes back.

<p align="center"><img src="docs/img/readme/clip-tiling.webp" width="860" alt="Files and Settings tiled, cycling through the layouts: manual splits, tabs, scrolling columns, main and stack, and spiral"></p>

### One box for everything

Press **Alt+Space** and type: open an app or file, jump to a window or a
setting, do sums (`2+3*4`), search the web, or say `timer 10m tea`.

<p align="center"><img src="docs/img/readme/clip-palette.webp" width="760" alt="Typing 'timer 5m tea' into the palette starts a timer in the island"></p>

### Little helpers, built in

| Drop shelf | Sticky notes on anything | Downloads, fast |
|---|---|---|
| ![The drop shelf holding files, text and a link](docs/img/readme/show-shelf.jpg) | ![A note stuck to a folder in Files](docs/img/readme/show-notes.jpg) | ![A download in the island](docs/img/readme/show-downloads.jpg) |

Clipboard history (Win+V), emoji (Win+.), screenshots (Win+Shift+S) and
screen recording (Win+Shift+R), text from anything on screen (Win+Shift+T),
a colour picker and a screen ruler, workspaces, keep awake and keep on top.

### Apps that come with it

| Settings | Task Manager | Media |
|---|---|---|
| ![wexplorer's Settings](docs/img/readme/settings-dark.jpg) | ![Task Manager's Processes page](docs/img/readme/taskmgr-processes.jpg) | ![The music library](docs/img/readme/media-albums.jpg) |

**Settings** changes everything, live. **Task Manager** opens with
Ctrl+Shift+Esc. **Media** plays music, video and photos, edits pictures,
and brings in YouTube and Spotify. There is also a **download manager** with
a browser extension, and an optional **lock screen** in your own look.

### For everyone, and safe to try

| In Arabic, right to left | Touch first on tablets | High contrast |
|---|---|---|
| ![Start in Arabic, laid out right to left](docs/img/readme/show-languages.jpg) | ![Surface mode: Start full screen](docs/img/readme/surface.jpg) | ![High contrast everywhere](docs/img/readme/high-contrast.jpg) |

- **Eight languages**, switched live: English, العربية, Español, Français,
  Deutsch, 简体中文, 日本語 and Português.
- Screen readers, voice access, high contrast, reduced motion, touch, and a
  taskbar on every monitor.
- Your apps, Store apps, tray icons and right-click menus keep working.
- It restarts itself after a crash, hands over to Explorer if it keeps
  crashing, and *Switch to Windows Explorer* is always one right-click away.

### At a glance

| | |
|---|---|
| 🖥️ **Desktop** | Glass look, light and dark, live wallpapers, slideshow and Spotlight, icons, a big clock, weather, widgets |
| 🎨 **Customization** | Themes, colours per mode, glass tint, corners, font and text size, icon packs, video and shader wallpapers |
| 📌 **Taskbar** | Islands, lens, shelf, rail, dock or bar, any edge, auto-hide, groups, folder stacks, live meters, one per monitor |
| 🏝️ **Island** | Now playing, timers, alarms, volume, downloads, notifications, nine pages, drop targets for files |
| 🔍 **Start and search** | Four styles, instant search for apps, settings and every file, suggestions, rich results |
| ⚡ **Quick settings** | Wi-Fi, Bluetooth, sound, brightness, night light, focus, keep awake, cast |
| 🔔 **Notifications** | Pictures, progress bars, buttons and reply boxes, beside a calendar |
| ⌨️ **Command palette** | Apps, files, windows, settings, sums, timers, web search, commands |
| 📁 **Files** | Tabs, previews, Quick Look, archives, batch rename, resize pictures, duplicates, sticky notes |
| 🪟 **Windows** | Alt+Tab, Task View, virtual desktops, snap layouts, snap assist, shake, tiling |
| 🧰 **Helpers** | Clipboard history, emoji, screenshots, recording, text from screen, colour picker, ruler, workspaces, drop shelf |
| 📦 **Apps** | Settings, Task Manager, Media, Downloads, lock screen |
| 🌍 **Everyone** | Eight languages, right to left, touch, screen readers, high contrast, several monitors |
| 🛡️ **Safety** | Restarts itself, falls back to Explorer, one click back, self-update |

## Speed

A blink takes about 100 ms. CI measures every number below on a fresh
Windows VM with no GPU, on every change, with wexplorer as the real shell,
and fails the build if one goes over its budget.

| What | Median | Budget |
|---|---:|---:|
| First frame after the shell starts | 47 ms | 400 ms |
| Start opens | 6.3 ms | 25 ms |
| Quick settings opens | 6.1 ms | 25 ms |
| Menus open | 6.0 ms | 25 ms |
| Alt+Tab opens (once it shows) | 4.3 ms | 20 ms |
| A folder window opens | 48 ms | 60 ms |
| A folder of 100,000 files shows its first items | 24 ms | — |
| CPU while idle | 0.5% | under 1% |
| Private memory after the whole self-test | 108 MB | 130 MB |

**Next to Explorer**, timed from outside by pressing keys and watching the
screen, on the same machine:

| | Explorer | wexplorer | |
|---|---:|---:|---|
| Start (Win) | 94 ms | 67 ms | 1.4× sooner |
| A Files window (Win+E) | 275 ms | 101 ms | 2.7× sooner |
| A Files window, the first time | 2,056 ms | 80 ms | 26× sooner |
| Private memory | 213 MB | 88 MB | 2.4× less |
| Working set | 598 MB | 221 MB | 2.7× less |

Alt+Tab is the one it loses (177 ms against 141 ms), because it waits a
moment so a quick Alt+Tab switches back without flashing. Set
`show_delay_ms` under `[switcher]` to 0 to skip the wait. Every number and
how it's measured: [docs/M14-TEST-PLAN.md](docs/M14-TEST-PLAN.md).

## Configure

Everything is in `%APPDATA%\wexplorer\config.toml`, which reloads the
moment you save it. The Settings app writes the same file, and
[config/default.toml](config/default.toml) lists every option with its
default.

```toml
[theme]
mode = "auto"          # "auto" (follow Windows), "light" or "dark"

[taskbar]
position = "bottom"    # "bottom", "top", "left" or "right"
style = "islands"      # "islands", "bar", "dock", "lens", "shelf" or "rail"

[island]
placement = "top"      # "top", "bottom" or "taskbar"
look = "liquid"        # "liquid", "frost" or "capsules"
hub_layout = "auto"    # its pages: "auto", "tabs", "deck" or "rail"
drop_layout = "auto"   # its drop targets: "auto", "drops", "halves" or "fan"
```

## Build from source

```powershell
# On Windows, with the MSVC toolchain
cargo build --release
ci\ffmpeg.ps1                  # FFmpeg 7.1 LGPL DLLs for Media and Quick Look
cargo test --workspace

# The end-to-end self-test, with screenshots and report.json
target\release\wexplorer.exe --dev --selftest .\selftest-out
```

From Linux or macOS you can run the core tests and check the Windows code:

```sh
cargo test --workspace
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu
```

<details>
<summary><b>The design tour, clips and the one-file setup</b></summary>

<br>

```powershell
# Every surface in dark and light, and the README's clips
target\release\wexplorer.exe --selftest .\tour --tour
target\release\wexplorer.exe --selftest .\clips --clips

# A one-file setup with everything inside
$env:WEX_EMBED_EXE = "$PWD\target\release\wexplorer.exe"
$env:WEX_EMBED_TASKMGR = "$PWD\target\release\wex-taskmgr.exe"
$env:WEX_EMBED_MEDIA = "$PWD\target\release\wex-media.exe"
$env:WEX_EMBED_FFMPEG = "$PWD\target\release\ffmpeg"
cargo build --release -p wexplorer-setup
```

</details>

### How it's laid out

Every surface is drawn by its own renderer on Direct2D, DirectWrite and
DirectComposition: no web view, no XAML, no UI framework.

| Crate | What it does |
|---|---|
| [`wex-core`](crates/wex-core) | Platform-independent logic, unit-tested on any OS: config, layouts, menus, search ranking, the file manager's model, the island, design tokens, translations. |
| [`wex-win`](crates/wex-win) | The native layer: the D3D11, Direct2D, DirectWrite and DirectComposition renderer, windows and DPI, text boxes, icons, audio, the clipboard. |
| [`wexplorer`](crates/wexplorer) | The shell: supervisor, taskbar, tray, desktop, Start, the island, widgets, flyouts, notifications, Files, window management, Settings and the self-test. |
| [`wex-taskmgr`](crates/wex-taskmgr) | Task Manager. |
| [`wex-media`](crates/wex-media) | Photos, video, music, YouTube and Spotify, and Quick Look. |
| [`wex-downloads`](crates/wex-downloads) | The download manager and the browser extension's host ([`extension/`](extension)). |
| [`wex-search`](crates/wex-search) | The file index, following NTFS change journals. |
| [`wex-archive`](crates/wex-archive) | Archives as folders. |
| [`wexplorer-setup`](crates/wexplorer-setup) | Installs, updates and removes wexplorer. |
| [`deploy/`](deploy) | The ISO patcher and offline image servicing. |

## Documentation

| | |
|---|---|
| [Features](docs/FEATURES.md) | Every surface in detail |
| [User guide](docs/USER-GUIDE.md) | Keys, the look, updates and going back to Explorer |
| [Troubleshooting](docs/TROUBLESHOOTING.md) | Getting Explorer back, SmartScreen, checking a download, logs |
| [Architecture](docs/ARCHITECTURE.md) · [Design](docs/DESIGN.md) | How it fits together; the look, its tokens and motion |
| [Deployment](docs/DEPLOYMENT.md) | Setup, the ISO patcher and machine config |
| [Translating](docs/TRANSLATING.md) | The eight languages and adding one |
| [Roadmap](docs/ROADMAP.md) | Every milestone and what comes next |
| [Test plans](docs/TEST-PLANS.md) | The manual test plan for each milestone |

## Videos

| | |
|---|---|
| [▶ The launch video](docs/brag/wexplorer-launch.mp4) | 21 s |
| [▶ The feature tour](docs/brag/wexplorer-features.mp4) | 31 s |
| [▶ Vertical, for phones](docs/brag/wexplorer-vertical.mp4) | 21 s, vertical |
| [▶ The trailer](docs/brag/wexplorer-trailer-vertical.mp4) | 74 s, vertical, 60 fps |
| [▶ Minus the wait: the usual shell vs wexplorer](docs/brag/wexplorer-minus-the-wait.mp4) | 62 s, vertical |
| [▶ The showcase: one monitor, the whole shell](docs/brag/wexplorer-showcase-vertical.mp4) | 30 s, vertical, 60 fps |
| [▶ Every feature, then how to install](docs/brag/wexplorer-smooth-vertical.mp4) | 61 s, vertical |

## License

MIT OR Apache-2.0, at your choice.
