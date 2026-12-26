# wexplorer

A fast, native replacement for the Windows shell (`explorer.exe`), written in Rust.

Every shell surface (taskbar, desktop, tray, Start, menus, run box, the file
manager, and later Alt-Tab and quick settings) is drawn by our own renderer
on Direct2D, DirectWrite and DirectComposition. There's no web view, no
XAML and no UI framework. The goal is a shell that starts instantly, answers
on the next frame, and uses no CPU while you're not touching it.

**Status: 10 milestones done**:
1. shell foundation;
2. grouped taskbar, tray and session plumbing;
3. Start and search;
4. desktop icons and context menus;
5. the file manager;
6. window switching;
7. quick settings and notifications;
8. multiple monitors and accessibility;
9. deployment: a setup for a running Windows, and a patcher for any
   Windows 11 ISO;
10. the look and feel: light and dark following Windows, the accent
    colour, a centred taskbar or floating dock, and a restyled file
    manager and Start;
11. a Material redesign of the shell (step 1): colours from the
    wallpaper, Google Sans and Material Symbols, taskbar islands with live
    weather, a new Start, quick settings and notifications, desktop
    widgets, and spring animations throughout;
12. the file manager in the Material look (step 2): a navigation rail,
    a round top bar, filter chips and a Cards view with previews.

Since then: a Settings app (M11), Task Manager (M12), media (M12.5),
hardening, file search and accessibility (M13), speed (M14): every
surface is timed against a budget in CI, and icons are drawn pixel for
pixel; everyday tools (M15): clipboard history and emoji, screenshots
and screen recording, archives as folders, Properties and paste conflicts;
the last shell gaps (M16): per-monitor taskbars, grouped and live
notifications, snap assist and snap groups, Bluetooth and Cast; and
power tools (M17): an Alt+Space command palette, text from the screen,
a colour picker, keep on top, and updates from GitHub Releases. Then
a new look replaced Material: calm glass, one accent, thin line icons,
Segoe UI Variable and every app's own icon (see
[docs/DESIGN.md](docs/DESIGN.md)).

See [docs/ROADMAP.md](docs/ROADMAP.md).

![wexplorer as the real shell on a CI VM: a folder of 20,000 files with the preview pane](docs/img/m5-files.png)

*Real shell mode on a fresh Windows VM with explorer.exe killed, from the CI self-test.
A folder of 20,000 files lists in 39 ms (first items after 8 ms) and scrolls at 15 ms a frame.
Start opens in 3.6 ms; the shell's first frame comes 42 ms after start, with 0% idle CPU.*

![The Material shell: Start with its today card over the taskbar islands, from the CI self-test](docs/img/material-start.png)

![Files in the Material look: the rail, filter chips and the Cards view, from the CI self-test](docs/img/material-files.png)

## What works today

- **Real shell replacement.** Registers as the shell (`SetShellWindow`,
  `SetTaskmanWindow`, a `Progman` desktop, work area, hidden minimized
  windows). A supervisor process restarts the shell if it crashes and falls
  back to `explorer.exe` after repeated crashes.
- **Store apps without explorer.exe.** Settings, the Store and Store apps
  start through Windows' own Store-app host (`ShellAppRuntime.exe`), which
  wexplorer runs in place of explorer.exe. This needs Windows 11 24H2 or
  later; on older builds those apps can't start without explorer.exe.
- **Desktop.** Your Windows wallpaper (or one from the config) on every
  monitor, in fill/fit/stretch/center/tile/span modes, with your desktop
  icons: Explorer's icons and thumbnails, selection, rename, copy/paste,
  drag and drop, icon sizes, sorting and saved positions.
- **File manager.** Folder windows with tabs, a breadcrumb address bar,
  search, navigation and preview panes, details/tiles/icon views with
  thumbnails, and every file operation. Win+E, desktop folders and
  `explorer.exe PATH` open here; `wexplorer --register-folders` makes
  other apps' *Show in folder* open here too.
- **Calm glass look.** Near-neutral glass over the blurred wallpaper
  with a trace of its colour, one accent, one soft shadow and a lit rim;
  thin line icons (wexplorer Symbols, built in), Segoe UI Variable, and
  every app's own icon. The taskbar floats as islands (weather, apps,
  status), Start greets you with a today card and recent files, quick
  settings has quiet tiles that light up with the accent, notifications
  slide in as hairline cards, and the desktop shows a big light clock
  with glass widgets. Light and dark follow Windows, and so does our own
  wallpaper, Liquid: a splash of molten glass lit from orange round to
  purple, throwing its caustics onto the surface below. Folder windows have
  a navigation rail with a storage card, filter chips and a Cards view
  with picture previews.
- **Widgets.** A board of glass widgets on the desktop, right of the
  icons, and a second board in a panel that Win+W opens: today with the
  weather, battery, focus timer, a system monitor (processor, memory,
  GPU, disk and network, each with its last minute), notes and to-do
  lists you type into in place (kept as Markdown in
  `%APPDATA%\wexplorer\notes`), an agenda from your calendar links and
  Windows' own calendars, world clocks, what's playing with its album
  art, and a photo frame. Each comes in small, medium or large and has
  its own options on right-click; Edit widgets adds, removes and drags
  them on a snapping grid.
- **The island.** A dark capsule at the top of the screen (or the
  bottom, or inside the taskbar; drag it to move it) that shows what is
  going on and springs open to show more: what's playing with its
  controls, volume and brightness, new notifications, timers, a
  stopwatch and alarms, long copies, screen recording, the microphone or
  camera in use, charging and Bluetooth. Quick settings and the
  notification center grow out of it. Type `timer 10m tea` or
  `alarm 6:45 weekdays` in the Alt+Space palette.
- **Settings app.** Start's Settings button (and the gears in quick
  settings and folder windows) open wexplorer's own Settings: a home page
  with your PC, light/dark, colour seeds, Wi-Fi and tiles for the display,
  sound, battery and storage, then pages of switches, chips and sliders
  for the taskbar, Start, files, weather and the rest, plus links to
  Windows' own Settings pages. Changes write one line of `config.toml` and
  apply at once. `wexplorer --settings taskbar` opens a page directly.
- **Surface mode.** On a tablet or 2-in-1 the shell turns touch-first by
  itself (or from a quick settings tile): everything larger, a taskbar
  that collapses to a thin bar over full-screen apps, drag and flick to
  scroll, press and hold for menus, swipe toasts away, pinch folders,
  swipes in from the screen's edges for notifications, Task View and
  Start, a full-screen Start and the touch keyboard for text boxes.
- **Look and feel.** Dark and light follow Windows (the shell the system
  mode, folder windows the apps' mode), as does the accent colour, live.
  The taskbar is centred (or left) with a search button and dots under
  running apps, or is a floating dock. Folder windows draw their own
  title bar. This PC is grouped with drive usage, and copies show a
  progress card with a speed graph. Start has an account footer with
  folder shortcuts.
- **Window switching.** Alt+Tab with live previews in most-recently-used
  order (a quick tap switches straight back), Task View (Win+Tab) with
  every window and your virtual desktops, Win+Ctrl+Left/Right/D/F4 for
  desktops, Win+arrow snapping and a Win+Z snap layouts flyout. Releasing
  Alt or Win never opens a menu bar or Windows' Start.
- **Quick settings and notifications.** Win+A quick settings (Wi-Fi with
  network list and connect, Bluetooth, airplane mode, night light, dark
  mode, focus, project, brightness, volume and sound output, the playing
  media). Win+N notification center over a calendar, reading Windows' own
  notification store, with toast pop-ups (pictures, progress bars and
  reply boxes), volume/media keys and a volume OSD, all without
  explorer.exe. Windows' own leftover pop-ups are hidden.
- **Multiple monitors and accessibility.** A taskbar on every monitor,
  with window buttons on all bars or only on the window's own monitor.
  Every surface is visible to UI Automation, so Narrator, NVDA and voice
  access can read and use it, text boxes included (text, words, lines and
  selection). High contrast themes, right-to-left layout (folder windows
  fully mirrored) and open animations in DirectComposition follow
  Windows, and animations turn off when animation effects are off.
- **Context menus** with other apps' entries (Open with, Send to, 7-Zip…),
  built in a separate process so a bad shell extension can't hang or crash
  the shell.
- **Start.** Pinned apps, recent apps, All apps and instant search over
  apps, Settings pages and commands, opened by the Start button, the Win
  key, Ctrl+Esc or Win+S. Right-click to pin, run as administrator or open
  the file location. The app list comes from the same place as Windows'
  Start and is cached, so Start is full from the first frame.
- **Taskbar.** Start button, pinned apps, and one button per app with
  its windows grouped as in Windows 11: a count badge, a window list on
  click, Ctrl+click to cycle, Shift+click for a new instance. Active,
  flashing and minimized states, tooltips, a right-click menu, overflow,
  and a clock that updates once a minute (no timers ticking in between).
- **Notification area.** Apps' tray icons on the taskbar (a chevron menu
  holds the rest), with clicks, balloons and tooltips working as under
  Explorer. Volume (with a flyout), network, battery and keyboard-layout
  indicators.
- **Session plumbing.** Startup apps run once per sign-in, AppBar docks
  get their screen edge, and a changed environment reaches apps you start
  next.
- **Menus** for Win+X (power-user tools, also on right-click of the Start
  button), windows, the taskbar and the desktop, with keyboard navigation
  and mnemonics.
- **Run box** (Win+R): history, inline completion, Ctrl+Shift+Enter to run
  as administrator, paths with spaces work without quotes.
- **Hotkeys** (when explorer isn't running): Win or Ctrl+Esc Start, Win+S
  search, Win+X power menu, Win+R run, Win+E files, Win+D show desktop,
  Alt+Tab, Win+Tab, Win+Ctrl+arrows/D/F4, Win+arrows, Win+Z, Win+W.
- **Session:** lock, sign out, restart and shut down from Start or Win+X.
- **Task Manager.** `wex-taskmgr.exe` replaces taskmgr.exe everywhere
  (Ctrl+Shift+Esc, Ctrl+Alt+Del, Run): processes grouped by app,
  performance graphs for CPU, memory, disks, networks and GPUs, startup
  apps, users, details and services, in the same Material look. It opens
  without UAC and offers *Run as administrator* when an action needs it.
- **Media.** `wex-media.exe` opens photos (zoom, slideshow, rotate, crop
  and colour adjustments with Save or Save a copy), video (exact seeking,
  0.25× to 2× speed, subtitles and audio tracks, full screen) and music,
  with a library of your Music folder (albums with covers, artists,
  genres, playlists, a queue with shuffle and repeat), media keys and the
  lock screen's controls, and a mini player that stays on top. Space in a
  folder window is **Quick Look**. FFmpeg's LGPL DLLs decode the video.
- **Media online.** Add your YouTube and Spotify accounts in Media:
  YouTube videos (search, subscriptions, playlists, links) play in Media's
  own native player through yt-dlp, and download for offline as video or
  sound only; Spotify's playlists and library drive whichever of your
  devices is playing, through Spotify Connect.
- **Instant file search.** Start lists your files and folders as you type,
  and a folder window's search box searches every folder below it.
  `wex-search.exe` keeps the index: as a service that follows every NTFS
  drive's change journal (installed for everyone) and shows each user only
  files they can open, or as each account's own indexer of its profile.
- **Taskbar on any edge:** bottom, top, left or right, each monitor its own.
- **Install for good:** `wexplorer-setup.exe` installs on a running
  Windows, for everyone or for one account, updates in place and
  uninstalls from Settings > Apps. `deploy\wexplorer-iso.cmd` patches any
  Windows 11 ISO, so new installs start with wexplorer. See
  [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).
- **Live config:** `%APPDATA%\wexplorer\config.toml` reloads the moment you
  save it. See [config/default.toml](config/default.toml) for every option.
- Per-monitor DPI, and frosted glass over a blurred copy of the wallpaper on every surface (works with Transparency effects off), or Windows' acrylic, blur or Mica.

## Try it

Get `wexplorer.exe` and `wexplorer-setup.exe` from the latest CI run's
`wexplorer-windows-x64` artifact, or build them yourself (below). Then
pick one:

| How | What happens | How to go back |
|---|---|---|
| `wexplorer-setup.exe` | Installs it for everyone or just for you, from a dialog; it starts at your next sign-in | Settings > Apps > wexplorer > Uninstall |
| `deploy\wexplorer-iso.cmd` | Patches a Windows 11 ISO, so the Windows it installs starts with wexplorer | The same, on that Windows |
| `scripts\try-now.cmd` (double-click) or `try-now.ps1` | Asks explorer.exe to exit and starts wexplorer in this session. Changes no settings. | Right-click the taskbar → *Switch to Windows Explorer*, or sign out |
| `scripts\install-shell.ps1` | Sets wexplorer as your shell (per user, `-Scope Machine` for everyone). Takes effect at next sign-in. | `scripts\uninstall-shell.ps1`, then sign out |
| `wexplorer.exe --dev` | Runs next to explorer, docked as an app bar. Good for poking around (no tray icons, startup apps or Win key in this mode). | Right-click the taskbar → *Exit wexplorer* |

**If you get stuck:** Ctrl+Shift+Esc opens Task Manager → *Run new task* →
`explorer.exe`. Signing out always works too.

Testing in a VM is recommended. The self-test in CI runs exactly this
scenario on a fresh Windows VM on every push.

## Build

```powershell
# On Windows (MSVC toolchain)
cargo build --release          # target\release\wexplorer.exe, wex-taskmgr.exe, wex-media.exe, wexplorer-setup.exe
ci\ffmpeg.ps1                   # FFmpeg 7.1 LGPL DLLs into target\release\ffmpeg\ (and sample media)
# one-file setup, with everything inside:
$env:WEX_EMBED_EXE = "$PWD\target\release\wexplorer.exe"
$env:WEX_EMBED_TASKMGR = "$PWD\target\release\wex-taskmgr.exe"
$env:WEX_EMBED_MEDIA = "$PWD\target\release\wex-media.exe"
$env:WEX_EMBED_FFMPEG = "$PWD\target\release\ffmpeg"; cargo build --release -p wexplorer-setup
cargo test --workspace

# End-to-end self-test on your own machine/VM (writes screenshots + report.json)
target\release\wexplorer.exe --dev --selftest .\selftest-out
```

From Linux or macOS you can run the core tests and cross-check the Windows code:

```sh
cargo test --workspace
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu
# with mingw-w64 installed you can also link a real .exe:
cargo build --release --target x86_64-pc-windows-gnu
```

## Layout

| Crate | What it does |
|---|---|
| `crates/wex-core` | Platform-independent logic: config, taskbar model, grouping and layout, the tray and AppBar protocols (parsing and state), startup-app planning, the app catalog format, search ranking, Start layout and pins, menus, text editing, history, watchdog policy, desktop icon layout, the file manager's locations, listings, sorting, search and view layout, the shortcut key router, Alt-Tab and Task View layouts, snap zones, the calendar grid, quick settings layout, the night light blob, Wi-Fi profiles and the toast XML parser. Unit-tested on any OS. |
| `crates/wex-win` | Native Windows layer: the D3D11/D2D/DirectWrite/DirectComposition renderer, windows and DPI, menu and text box widgets, icons, backdrops, Core Audio, clipboard, capture. |
| `crates/wex-taskmgr` | `wex-taskmgr.exe`, the Task Manager: the sampler thread (processes, performance counters, services, sessions, startup apps), the window, its pages and actions, UI Automation, self-test. |
| `crates/wex-media` | `wex-media.exe`, the media app: FFmpeg bindings (loaded at run time), the decoder and WASAPI audio threads, WIC photos and saving, the library scanner and cover loader, system media controls, the window (photos and the editor, the player, the library, the mini player, Quick Look), UI Automation, self-test. |
| `crates/wex-search` | `wex-search.exe`: the file search index as a service (every NTFS drive, through the change journal, answering as the asking user) or as one account's indexer of its profile. |
| `crates/wexplorer-setup` | `wexplorer-setup.exe`: installs, updates and removes wexplorer on a running Windows (task dialog or command line), with `wexplorer.exe`, `wex-taskmgr.exe`, `wex-media.exe`, `wex-search.exe` and FFmpeg built in. |
| `deploy/` | The ISO patcher (`wexplorer-iso.cmd`, `Build-WexplorerIso.ps1`), offline image servicing (`Add-Wexplorer.ps1`), the IMAPI2 ISO writer and an answer file example. |
| `crates/wexplorer` | The shell executable: supervisor, shell registration, window tracking, taskbar, tray and AppBar hosts, indicators and flyouts, startup apps, app catalog, Start, keyboard hook, desktop and its icons, drag and drop, file operations, the context-menu host, folder windows, Alt-Tab, Task View, virtual desktops, snapping, quick settings and its system backends, the notification store reader, notification center, toasts and OSD, menus, run box, self-test. |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how it fits together and
[docs/M1-TEST-PLAN.md](docs/M1-TEST-PLAN.md),
[docs/M2-TEST-PLAN.md](docs/M2-TEST-PLAN.md),
[docs/M3-TEST-PLAN.md](docs/M3-TEST-PLAN.md),
[docs/M4-TEST-PLAN.md](docs/M4-TEST-PLAN.md),
[docs/M5-TEST-PLAN.md](docs/M5-TEST-PLAN.md),
[docs/M6-TEST-PLAN.md](docs/M6-TEST-PLAN.md),
[docs/M7-TEST-PLAN.md](docs/M7-TEST-PLAN.md),
[docs/M8-TEST-PLAN.md](docs/M8-TEST-PLAN.md),
[docs/M9-TEST-PLAN.md](docs/M9-TEST-PLAN.md),
[docs/M10-TEST-PLAN.md](docs/M10-TEST-PLAN.md) and
[docs/M12-TEST-PLAN.md](docs/M12-TEST-PLAN.md),
[docs/M12.5-TEST-PLAN.md](docs/M12.5-TEST-PLAN.md),
[docs/M13-TEST-PLAN.md](docs/M13-TEST-PLAN.md),
[docs/M14-TEST-PLAN.md](docs/M14-TEST-PLAN.md),
[docs/M15-TEST-PLAN.md](docs/M15-TEST-PLAN.md),
[docs/M16-TEST-PLAN.md](docs/M16-TEST-PLAN.md),
[docs/M17-TEST-PLAN.md](docs/M17-TEST-PLAN.md) for the manual test checklists,
and [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) for installing it for good.

## License

MIT OR Apache-2.0
