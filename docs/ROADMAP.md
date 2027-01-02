# wexplorer roadmap

wexplorer replaces `explorer.exe` as the Windows shell, along with any other
shell UI process it can take over, so the whole visible shell is drawn by our
own native Rust renderer (Direct2D + DirectWrite + DirectComposition).

Each milestone produces something you can run and test end to end.
Nothing gets merged half-done: every milestone ships with tests in
`wex-core`, a self-test scenario that CI runs on a real Windows desktop with
`explorer.exe` killed, and a manual test checklist.

Legend: ✅ done · 🚧 in progress · ⏳ planned · 🔬 needs research or has caveats

## The road to 1.0

✅ **Released as 1.0.0.** 1.0 is a finished product to use every day, not
a project to try in a VM. It has to hold up with the apps people really run, through the
things a PC really goes through, in their language, and be easy to get
and to leave. Each step below is a milestone like the others, with CI
checks on a real Windows desktop with `explorer.exe` gone.

- ✅ **M24 — Works with real apps.** CI installs everyday apps (browsers,
  an office suite, a chat app, 7-Zip, VS Code, Notepad++, a media
  player) and drives them with explorer.exe gone: their tray icons and
  menus, right-click entries in Files, Open and Save dialogs, toast
  notifications, file associations, jump lists and progress on taskbar
  buttons. Whatever breaks is fixed. Done so far: apps' progress,
  badges, thumbnail buttons and full-screen marks on their buttons
  (`ITaskbarList3`, answered through `TaskbandHWND`); live window
  previews on hover; jump lists in the button menu; and a real-app stage
  in the shell-mode self-test (a Windows Forms tray icon, Open and Save
  dialogs, a file opened by its type, the menu entries of 7-Zip,
  Notepad++ and VS Code, Edge's jump list, VLC's thumbnail buttons).
  Toasts come through Windows' own notification platform, sent the way
  apps send them (pictures, progress, a reply box). An office suite and a
  chat app are too large to install on every CI run: their tray icons,
  dialogs and toasts use the paths checked above, and the manual test
  plan covers them. [Test plan](M24-TEST-PLAN.md).
- ✅ **M25 — Survives daily use.** Sleep and resume, monitors plugged in
  and out, DPI, resolution and theme changes, sign-out and fast user
  switching, a restarted DWM, low memory, and soak tests measured in
  hours. A shell that fails always falls back to Explorer; nobody is
  left without a desktop. Decided: a nightly 2-hour soak (pushes keep
  the 4-minute one); CI sends the messages Windows sends for sleep,
  resume, display, DPI and theme changes and restarts DWM, while real
  sleep and monitor plugging go in a manual test plan; the supervisor
  treats a UI thread silent for 10 seconds as a crash (a dump, a
  restart, Explorer if it repeats); CI makes a second local user and
  checks the shell starts in its session with its own settings.
  Done so far: the supervisor dumps, ends and restarts a shell that
  stops answering; the shell refreshes after waking, unlocking,
  switching back and remote connections, follows resolution and
  light/dark changes, starts afresh when DWM restarts, trims its memory
  when Windows says it is low, and puts its own account's environment
  back when started with another's. CI checks each of these (a second
  user and a DWM restart included), and the nightly soak runs two
  hours. Real sleep and plugging monitors in and out are in the manual
  test plan. [Test plan](M25-TEST-PLAN.md).
- ✅ **M26 — Guarded internals.** Every undocumented Windows interface
  (virtual desktops, parts of quick settings and notifications) is
  probed at start. When a Windows update changes one, only that feature
  hides itself, with a note in Settings; CI forces each probe to fail
  and checks the fallback. Decided: a Windows compatibility page in
  Settings lists every guarded feature (working, hidden, untested, and
  why), and the first time one hides a single notification points
  there; on a Windows build newer than any known, virtual desktops try
  the newest known layout but only after harmless read calls answer
  sensibly; guarded are virtual desktops, audio output switching,
  airplane mode, night light, the touch keyboard, the notification
  store, glass blur, Store-app hosting and the toast-banner match (the
  decade-old taskbar, tray and dock message formats keep their sanity
  checks); Windows' toast banner is recognised by its shape and owner,
  not its English title.
  Done so far: every check runs at start and records why it failed
  (`wex_core::guard`); each feature hides or falls back on its own; the
  Settings > Windows compatibility page; the one notice, remembered
  across restarts and never shown for a forced failure; virtual
  desktops on an unknown build only after their read calls answer
  sensibly; the toast banner recognised by its corner, size and
  owner; `compat_*` self-test checks in every run and a CI step with
  `WEX_BREAK=all`, which passes. Plan:
  [M26-TEST-PLAN.md](M26-TEST-PLAN.md).
- ✅ **M27 — Speaks your language.** Every string through one
  translation table, following Windows' display language: English,
  Arabic (right to left), Spanish, French, German, Chinese (Simplified),
  Japanese and Portuguese, drafted and marked for native review. A
  pseudo-language in CI catches clipped and untranslated text.
  Decided: the language follows Windows' display language unless
  Settings picks another, and it switches live; Arabic mirrors every
  surface (taskbar, Start, flyouts, Files, Settings), extending M8's
  mirroring; all languages are built into the exe, and a `.toml` file in
  the config folder can fix or add strings without a rebuild; dates,
  times, numbers and sizes follow Windows' regional format, not the
  display language. Done so far: the shell, Files, Settings, Task
  Manager, Media, Downloads and the setup dialog go through the tables
  (about 1,610 strings in each language); a test keeps every table
  complete; file dates use Windows' short date; Task Manager,
  Downloads and Media mirror right to left like the shell and Files
  (photos, video and the photo being cropped stay the right way round,
  with zoom, pan and the crop frame following the picture), and switch
  language live with the shell. The Design tour runs a pseudo-language
  tour that fails on English left untranslated (its first run's
  findings are fixed), and an Arabic tour whose screenshots show the
  mirroring. The pseudo tour comes back clean: every English string it
  finds is a name on its allow list (`ci/pseudo-allow.txt`). How to fix
  or add a translation: [TRANSLATING.md](TRANSLATING.md). Plan:
  [M27-TEST-PLAN.md](M27-TEST-PLAN.md).
- ✅ **M28 — Lock screen.** wexplorer's own lock screen and sign-in.
  A small system service shows it on Windows' secure desktop, where
  Windows' own lock screen runs (so it needs the install for every
  account). It shows the clock and date, what's playing with its
  controls, waiting notifications as app and count only ("Mail · 3
  new", no sender or text until you sign in), battery, network,
  weather and the next calendar event. Windows' own curtain is hidden,
  or dismissed for you, guarded like the other Windows-internal pieces
  (M26). The sign-in is restyled too: wexplorer's screen takes your
  password and hands it to Windows through a credential provider.
  Typing digits or tapping *PIN* switches to Windows' own PIN box, and
  face and fingerprint still unlock in the background. Windows' own
  sign-in options always stay available, so a bug can't lock you out.
  Done so far: the model in `wex_core::lock` (what shows, notifications
  as app and count, the curtain-to-sign-in stages, the layout); the
  `wex-lock` program with `--preview` (on your own desktop: nothing
  locks and no password is checked) and a CI self-test; the `WexLock`
  service (`wex-lock --install`), which shows it over Windows' own
  lock screen when a session locks and `[lock] enabled` is on in the
  machine's config; and `wex_credprov.dll`, a credential provider that
  shows no tile of its own until the curtain hands it the password over
  a LocalSystem-only pipe, then gives it to Windows and sends Windows'
  answer back. A PIN and the other sign-in options open Windows' own
  screen, and if the provider can't be reached the curtain steps aside
  for it. Setup installs both, off until switched on: while it is on, Windows' sign-in lists the provider
  and Windows' own curtain is hidden (only a policy wexplorer set is ever
  undone), and switching it off or uninstalling puts both back. Each
  account switches it on for itself in Settings › Shell › Lock screen (or
  the machine's config for everyone), with what it shows; the curtain
  uses that account's look and choices. CI drives the provider as
  LocalSystem the way Windows' sign-in does, without locking anything
  ([test plan](M28-TEST-PLAN.md)). The offline image tools copy the lock
  screen and provider into an image and finish the install on its first
  boot. A real lock and unlock is in the manual test plan, because CI
  can't lock its runner and unlock it again.
- ✅ **M29 — Easy to get and trust, then 1.0.** A first-run welcome (the
  keys, the look, how to go back to Explorer), a user guide and a
  troubleshooting page, a winget manifest, and SHA-256 hashes on every
  release. Binaries are not code-signed for 1.0; the guide explains the
  SmartScreen prompt and how to check a download. Done: the first time an
  account runs the shell, Settings opens on a welcome card with six key
  chips, the look on the same page, *Got it* and *Switch to Windows
  Explorer* (checked by the M11 self-test); the
  [user guide](USER-GUIDE.md) and [troubleshooting](TROUBLESHOOTING.md);
  every release carries its winget manifests (`ci/winget.sh`), ready to
  submit to winget-pkgs by hand.
- ✅ **Polish.** From the design tour's screenshots: Start opens by its
  button and is only as tall as its pins; desktop labels read on any
  wallpaper; the weather shows once; dates and times follow the region;
  quick settings names fit; the widget panel is as tall as its widgets;
  clipboard history has no dead end; Task View keeps the end of long
  paths; drives are named in Files; every hover uses one timing; the
  palette's typed commands, keep awake, notification ages and a world
  clock's day speak every language; and the lock screen no longer
  stumbles when a screen reader reads the password box as you type.

## After 1.0

- ✅ **M30 — Tiling, released as 1.1.0.** An i3-style tiling window manager, off
  until turned on (Win+Shift+E, Settings > Multitasking, the palette), for
  every desktop and monitor at once. i3's default keys with Win as
  `$mod`; four layouts, switchable per desktop: i3's manual tree with
  tabs and stacks, scrolling columns, main and stack, and a spiral;
  workspaces are Windows' virtual desktops; dialogs and small tools
  float, with `[[tiling.rule]]` for the rest. Gaps, a focus outline,
  sliding moves, drag to swap, drag a border to resize, and Win+wheel
  through the columns. Windows go back where they were when it's turned
  off. The self-test drives three windows through every layout with the
  real hook and mouse ([test plan](M30-TEST-PLAN.md)).
  Also in 1.1.0: the lock screen now wears the desktop's look (its
  wallpaper, the colour picked from it, light or dark, and glass islands
  like the widgets), Win+wheel no longer lets Windows' own Start or
  Search open when Explorer is gone, and a visual pass over every
  surface: one type and spacing scale, crisper icons, calmer motion, and
  no more ghosting when flyouts and menus fade.
- ✅ **M31 — Explorer's leftover gaps, in 1.2.0.** What Explorer did
  quietly and stopped with it. Windows' own Win keys: Win+1 to Win+0
  (workspaces while tiling), Win+T and Win+B walk the taskbar, Win+Home,
  Win+M, Win+, to peek, Win+Print Screen, Win+I and Win+U for wexplorer
  Settings, Win+P and Win+K, and the Copilot key. Three- and four-finger
  touchpad gestures, read from the touchpad itself, with Windows'
  defaults, each settable. Snap layouts on the maximize button, the snap
  bar at the top of the screen, and title bar shake. The notification
  area's microphone, camera and location icons, Safely Remove Hardware
  and AutoPlay. A wallpaper slideshow and Windows Spotlight that change,
  following Windows' Background setting. The self-test checks each with
  Explorer gone ([test plan](M31-TEST-PLAN.md)).
- ✅ **Speed round, in 1.3.0.** Measured first, then fixed where the time
  went. CI now times both shells from outside, the same way on the same
  machine (`wex-bench`): Start, a Files window, Alt+Tab and memory, with
  Explorer as the shell and then with wexplorer. Win+. no longer draws its
  colour emoji on the first open (671 ms before); a filter in a huge
  folder no longer sorts it again; Quick Look, media and captures start
  their process off the drawing thread; tooltips keep their backdrop; the
  switcher is made while Alt is held, so it only has to appear. The
  shell runs on the segment heap, which gives freed memory back (153 MB
  to 125 MB with Explorer gone). The snap bar and shake work when Windows
  drags only an outline. Every open has a budget about three times its
  slowest CI time, and the slowest first open of any surface one of
  150 ms ([test plan](M14-TEST-PLAN.md)).
- ✅ **Taskbar auto-hide, in 1.4.0.** *Hide automatically* in Settings > Taskbar:
  every taskbar slides out of sight and windows get the whole screen. It
  comes up at the screen's edge, with Win, Win+T or Win+B, a swipe from
  the edge, or an app asking for attention, and goes a second after the
  pointer leaves. Apps asking Windows about an auto-hide bar are told
  where it is ([test plan](M31-TEST-PLAN.md#taskbar-auto-hide)).
- ✅ **Speed round, part two, in 1.4.0.** Alt+Tab learns how quick your
  quick switches are and waits only that long (60 to 120 ms), a second Tab
  shows the switcher at once, and it waits on screen cloaked so the end of
  the wait only uncloaks it. When the last Files window closes, the shell
  lets go of the shell extensions it no longer uses: private memory at the
  end of the self-test went from 123 MB to 102 MB, and its budget from
  160 MB to 130 MB. Drawing the emoji ahead stops for a look that is gone,
  virtual desktops are tried again if Windows isn't ready at sign-in, and
  every thread the shell starts has a name. The CPU checks count
  processor cycles, which timer ticks measured to only 0.4% in 4 s.

- ✅ **Customization, in 1.5.0.** Settings > Personalization edits every
  part of the look live, with a reset beside each setting: accent and
  surface colours for light and dark (surface tones kept where text stays
  readable), the glass's tint and strength, corners from square to
  rounder than designed, the font and the text size. Themes are fragments
  of the config: six come built in, `.wextheme` files (a zip of
  `theme.toml`, its wallpaper and icon pack) install into a Themes folder
  from Settings, Files or `wexplorer --theme`, and the current look saves
  as one. Icon packs (SVG drawn by Direct2D, or PNG) replace folder, drive
  and file icons in Files and on the desktop, and the shell's own symbols.
  The wallpaper can be another picture in dark mode, change by time of
  day, loop a video (Media Foundation), or run one of five HLSL shaders
  that follow the pointer and the music, resting on battery saver, behind
  full-screen apps, when covered and while locked
  ([test plan](M32-TEST-PLAN.md)).
- ✅ **A taskbar of our own, and clean edges (M33).** Three new styles
  next to islands, bar and dock: the **lens** (one capsule in the middle,
  an accent glow gliding under the app in front, the weather, tray and
  clock in a chip), the **shelf** (no bar: a shade from the screen edge,
  a big clock with the date and weather at the start, the apps standing
  in the middle) and the **rail** (a hairline of each running app's
  colour that grows into a full bar under the pointer). See-through
  taskbars and every pop-up ask DWM for no frame line, so no thin border
  and no ghost outline while they fade; our apps draw before they show
  and hide at once on close. CI maximizes Files and Notepad and checks
  each fills the work area with no black edges. Settings paints a new
  choice before the rest of the shell restyles, and Start greets you by
  the account's full name ([test plan](M33-TEST-PLAN.md)).
- ✅ **Start and the island, reworked (M34).** Start has four styles in
  vivid glass: **Mosaic** (live tiles for the weather, the next event,
  what plays and the system, then pin groups of small, wide and large
  tiles), **Spotlight** (search first: recent files, suggestions, pins in
  tabs, live cards) and **Deck** (a Now pane with toggles beside tabs of
  pins), next to **Classic**. Pins make folders and groups by dragging;
  suggestions learn the hour you open each app, on this PC only; search
  groups its results under filter chips with a preview and its actions.
  Icons sit on plates of one size, each drawn at the size it was made.
  The island has three looks (**Liquid**, **Frost**, **Capsules**) and
  rests as a sliver, the glance (time, weather, next; a card on a click)
  or live, with up to three activities side by side
  ([test plan](M34-TEST-PLAN.md)).
- ✅ **The island's pages and drops (M35).** A click on the glance opens
  nine pages: Shelf, Clipboard, Day (the sun's arc), Prayer times (worked
  out on this PC, with banners and an optional sound of your own), Now
  playing, Focus, Devices, a scratch note and System. They come as
  **Tabs**, a **Deck** of cards or a **Rail**, and each page can be
  switched off. Files dragged to the island open it into places to drop
  them: keep them on the shelf, share them, copy their paths, move them
  (recent folders get their own targets), zip them, or convert or halve
  pictures. These come as four drops, two halves and a row, or a fan.
  Every choice is in Settings > Island ([test plan](M35-TEST-PLAN.md)).

## M1 — Shell foundation: desktop, taskbar, run box ✅

- Cargo workspace. `wex-core` holds the platform-independent logic and runs
  its unit tests on any OS. `wex-win` holds the native rendering and window
  plumbing. `wexplorer` is the shell binary.
- Supervisor (watchdog) process. It restarts the shell if it crashes and
  starts `explorer.exe` after repeated crashes, so you never get a black screen.
- Registers as the real shell: `SetShellWindow`, `SetTaskmanWindow`, a
  `Progman` desktop window, hidden minimized-window arrangement, and work-area
  reservation.
- Desktop window: the wallpaper, read from the system setting, in
  fill/fit/stretch/center/tile modes across all monitors. Falls back to a
  solid color.
- Taskbar: a launcher button, pinned apps, a live button for each window
  (icon, title, active, flashing and minimized states), click to
  activate/minimize, middle-click to close, a right-click window menu,
  overflow into a menu, and a clock (zero CPU while idle).
- Our own popup menu widget (keyboard and mouse) and text box widget
  (caret, selection, clipboard, IME position) on Direct2D.
- Run box (Win+R, or the launcher button) with history.
- Per-monitor DPI v2, translucent/acrylic backdrop, configuration from
  `%APPDATA%\wexplorer\config.toml` that reloads live.
- Tools: `scripts/try-now.ps1` (swap the shell without logging off) and
  `install-shell.ps1` / `uninstall-shell.ps1` (per-user or machine-wide
  `Winlogon\Shell`).

Measured by the CI self-test on a Windows Server 2025 VM (1024×768, shell
mode, explorer.exe killed): **first frame 39 ms after process start**, 0.000%
idle CPU, a 58 MB working set, and paints averaging about 4 ms. The
supervisor's restart and explorer fallback were verified by killing the shell
four times.

## M2 — Grouped taskbar, system tray and session plumbing ✅

- **Grouped buttons, Windows 11 style.** Windows of one app share a button,
  found by AppUserModelID (window property or packaged process), else by
  executable. A pinned app's windows go into its pinned slot. Several
  windows show a count badge. A click on them lists the windows, Ctrl+click
  cycles through them, Shift+click (or middle-click with
  `middle_click = "new"`) starts another instance. The tooltip lists the
  titles, and the right-click menu offers a new window and *Close all*.
  `combine = "never"` brings back one button per window.
- **Notification area** on `Shell_TrayWnd`: `Shell_NotifyIcon` over
  `WM_COPYDATA` (ADD/MODIFY/DELETE/SETVERSION, hidden icons,
  GUID-identified icons). Icons sit inline on the taskbar, and the ones that
  don't fit go behind a chevron menu. Mouse callbacks follow each icon's
  version (0–4, including NIN_SELECT, WM_CONTEXTMENU and the version-4 pop-up
  events). Also balloons (`NIF_INFO`) with their NIN_BALLOON* events,
  tooltips, `Shell_NotifyIconGetRect`, and a `TaskbarCreated` broadcast so
  running apps re-add their icons.
- **Indicators**: volume (Core Audio, with a flyout slider, mute and wheel
  control), network (connectivity hint + adapter type), battery, and
  keyboard layout (shown with two or more layouts; click to switch). All
  event driven.
- **AppBar host** (`SHAppBarMessage`) for docks and toolbars: they get their
  edge, and the work area of each monitor shrinks to match. They hear about
  position changes and fullscreen apps.
- **Startup apps**: `Run` (64/32-bit), `RunOnce`, and the user and common
  Startup folders, in Explorer's order, once per sign-in, skipping entries
  turned off in Settings. HKLM `RunOnce` only runs elevated.
- **Environment refresh** on `WM_SETTINGCHANGE("Environment")`.
- Hover tooltips for every taskbar item.

Measured by the CI self-test on the same Windows Server 2025 VM (shell mode,
explorer.exe killed): all 53 checks pass (32 in dev mode next to explorer). The first frame comes **51 ms**
after start (indicators, the tray broadcast and startup apps wait until
after it), with 0.000% idle CPU, a 60 MB working set and paints averaging
3.4 ms. A real third-party tray app already running on the VM re-added its
icon on our TaskbarCreated broadcast.

![Grouped Notepad button with a count badge, a test app's tray icon and balloon](img/m2-tray-and-groups.png)

Manual checklist: [M2-TEST-PLAN.md](M2-TEST-PLAN.md).

## M3 — Start menu and search ✅

- **App catalog** from `shell:AppsFolder`: Start Menu shortcuts (all users
  and the current user) and packaged apps, scanned on a background thread,
  with names, targets and icons cached on disk. Rescanned in the
  background when Start opens (at most once a minute).
- **Start**: pinned grid (sensible defaults until you change it), recent
  apps, All apps with letter headers, and a footer with the user (account
  settings, lock, sign out), File Explorer, Settings and power (lock, sign
  out, restart, shut down). Left or centered, sized from the config.
- **Search** as you type, in memory: apps (exact, prefix, word starts,
  initials, substring, fuzzy, ranked up by use), about 50 Settings and
  Control Panel pages by keyword, and a *Run "…"* fallback that works like
  the Run box.
- **Launching**: Enter or click, Ctrl+Shift+Enter or the menu for *Run as
  administrator*, *Open file location*, pin/unpin/move to front, uninstall.
  Full keyboard navigation (arrows, Page Up/Down, Esc steps back, the menu
  key).
- **Win key** through a low-level keyboard hook (shell mode), Ctrl+Esc,
  Win+S for search, and a **Win+X** power-user menu like Windows 11's (also
  on right-click of the Start button).
- Replaces: `StartMenuExperienceHost.exe`, `SearchHost.exe` (UI side).

Measured by the CI self-test on the Windows Server 2025 VM (shell mode,
explorer.exe killed): all 74 checks pass (49 in dev mode next to explorer).
The catalog finds 176 apps in **61 ms**. Extracting their icons the first
time takes 3.4 s in the background; after that they load from the cache
at once. Start opens in **3.6 ms** (show plus one 1.5 ms paint), and a search
for "notepad" ranks every app and Settings page in **0.19 ms**. The first
frame comes 27 ms after start, with 0.000% idle CPU and a 74 MB working
set.

![Start in shell mode on the CI VM](img/m3-start.png)

Manual checklist: [M3-TEST-PLAN.md](M3-TEST-PLAN.md).

## M4 — Desktop icons, shell namespace, context menus ✅

- **Desktop icons** from the shell namespace: your Desktop and the Public
  Desktop, plus the system icons turned on in *Desktop icon settings*
  (Recycle Bin, This PC…), with Explorer's own icons, shortcut arrows and
  thumbnails, kept up to date by change notifications.
- **Selection and keyboard** as in Explorer: click, Ctrl/Shift+click,
  rubber band, arrows, type-to-find, Enter, F2, Delete, Ctrl+A/C/X/V.
- **Arrange**: three icon sizes, auto arrange, sort by name, size, type or
  date, and positions saved across restarts.
- **Drag and drop** onto folders, programs and the Recycle Bin, out to
  other apps, in from other apps, and moving icons on the desktop.
- **File operations** (rename, delete, copy/cut/paste, new folder) through
  `IFileOperation` off the UI thread, with undo shared with File Explorer.
- **Context menus** drawn by our renderer with cascading submenus. Other
  apps' entries (Open with, Send to, 7-Zip, New…) come from a separate
  menu host process, so a slow or crashing shell extension can never hang
  or crash the shell: the menu opens without them after 800 ms, a crashed
  host restarts at once, and a stuck one is replaced.
- Replaces: explorer.exe's desktop (`SHELLDLL_DefView`) and its menus.

Measured by the CI self-test in shell mode (134 checks pass, 75 in dev
mode): the desktop lists in **15.5 ms** and extracts its icons in batches
of a few milliseconds. The menu host builds a full item menu in **113 ms**.
When it hangs, the menu still opens in under a second with the built-in
entries, and a replacement host serves the next menu in **222 ms**.

![Desktop icons and a context menu with 7-Zip's entries from the menu host](img/m4-desktop-menu.png)

Manual checklist: [M4-TEST-PLAN.md](M4-TEST-PLAN.md).

## M5 — File manager ✅

- **Folder windows** with tabs, Back/Forward/Up, a breadcrumb address bar
  (click to type a path, `shell:` name or command), search as you type, a
  navigation pane, a preview pane (text and pictures) and a status bar
  that also shows file-operation progress.
- **Views**: Details (sortable, resizable, choosable columns), Tiles, and
  Medium, Large and Extra large icons with thumbnails. Ctrl+wheel zooms.
- **Fast listing**: plain folders through `FindFirstFileExW` with large
  fetches; everything else through the shell namespace. Only what is on
  screen is laid out, drawn and given icons.
- **Everything you do in Explorer**: selection and keyboard as on the
  desktop, rename, new folder, delete, copy/cut/paste, Copy as path, drag
  and drop, other apps' menu entries, Open in Terminal, Properties, mouse
  back/forward buttons.
- **Folders open here**: Win+E, desktop folders, Start's File Explorer,
  `explorer.exe PATH` and `explorer /select,FILE` from any program run by
  the shell, `wexplorer --open PATH` from anywhere, and (opt-in)
  `wexplorer --register-folders` so other apps' *Show in folder* comes
  here too.
- Replaces: File Explorer windows (`CabinetWClass`).
- Deferred: an instant search service over the NTFS MFT/USN journal
  (needs an admin service; search today filters the open folder), and
  previews beyond text and pictures.

Measured by the CI self-test, in both modes, on a generated folder of
20,000 files: the first items show **8 ms** after opening and the whole
folder is listed in **39 ms**. Scrolling through it page by page takes
**15 ms** a frame including presentation (max 30 ms), and switching views
redraws in 2 to 23 ms. Clicking, keys, search, preview, rename, new
folder, delete, navigation, tabs, the context menu and `--open` from a
second process are all driven like a user would.

![A folder of 20,000 files with the preview pane, in shell mode on the CI VM](img/m5-files.png)

Manual checklist: [M5-TEST-PLAN.md](M5-TEST-PLAN.md).

## M6 — Window switching ✅

- **Keyboard hook**: one low-level hook routes Alt+Tab, Win+Tab,
  Win+Ctrl+Left/Right/D/F4, Win+arrows and Win+Z (a pure, unit-tested
  router in `wex_core::keys`). Releasing Alt or Win after a shortcut is
  masked, so neither the app's menu bar nor Windows' Start opens.
- **Alt+Tab**: most recently used first; a quick tap switches straight
  back; held, a switcher with live DWM thumbnails (`DwmRegisterThumbnail`)
  that never takes the focus. Tab/Shift+Tab, arrows, Enter, Esc, Delete,
  hover close buttons and clicks.
- **Task View** (Win+Tab): every window with live thumbnails in a grid,
  the desktop strip (switch, new, close), drag a window onto a desktop,
  and a right-click menu with *Move to*, *Show this window on all
  desktops* and *Close*.
- **Virtual desktops** through the 🔬 internal
  `IVirtualDesktopManagerInternal`, with the vtable layout picked by
  Windows build (23H2, 24H2 and later) and probed before use. They work
  without explorer.exe, served by the Store-app host.
- **Snapping**: Windows 11's Win+arrow rules (halves, quarters, maximize,
  minimize, next monitor), restore sizes, Win+Shift+arrow between
  monitors, and a Win+Z snap layouts flyout (six layouts; mouse, digits or
  arrows).
- Replaces: explorer's Alt-Tab, Task View and snap UI.
- Deferred: snap layouts on hovering the maximize button (needs a hook in
  other processes), snap groups, and Windows' drag-to-edge snap assist
  suggestions.

Measured by the CI self-test, in both modes; in shell mode the keys are
real key presses through the hook. The switcher shows in **4.9 ms** once
Alt has been held for the 120 ms delay, and Task View opens in **19 ms**
with live thumbnails. Alt+Tab (quick, held, Esc), Task View clicks,
creating, switching and closing desktops, moving a window between them,
Win+arrow snapping and the snap layouts flyout are all checked. The
shell's first frame is still **39 ms** after start, with 0% idle CPU.

![Alt+Tab with live thumbnails, in shell mode on the CI VM](img/m6-alttab.png)

![Task View with the desktop strip](img/m6-taskview.png)

Manual checklist: [M6-TEST-PLAN.md](M6-TEST-PLAN.md).

## M7 — Quick settings and notifications ✅

- **Quick settings** (Win+A, or a click on the network, volume or battery
  indicator) replaces the volume flyout. Tiles for Wi-Fi, Bluetooth,
  airplane mode (🔬 `IRadioManager`), night light (🔬 CloudStore blob),
  dark mode, focus (do not disturb), energy saver, project and
  accessibility, chosen and ordered in `[quick]`. Brightness (WMI, or
  DDC/CI) and volume sliders, the media session that is playing, and
  pages for Wi-Fi networks (connect with a key, disconnect), sound output
  (🔬 `IPolicyConfig`) and display projection (`SetDisplayConfig`).
- **Notification center** (clock, Win+N, Win+Alt+D) over a **month
  calendar**. `UserNotificationListener` refuses unpackaged apps, so
  notifications come from Windows' own store (`wpndatabase.db`) through
  Windows' SQLite, grouped by app. Click to open (protocol, packaged-app
  activation, COM activator), buttons, dismiss, clear all.
- **Toast pop-ups** in shell mode, stacked above the taskbar's end without
  taking the focus, with an unread count on the clock. Focus mode
  silences them.
- **Volume and media keys** without explorer (`HSHELL_APPCOMMAND`), with a
  volume OSD.
- Replaces: the `ShellExperienceHost.exe` UI (quick settings, notification
  center, calendar, toasts, volume OSD).
- Deferred: notification images and progress bars, toast text input,
  Bluetooth device pairing and cast pages, hiding Windows' own pop-ups
  next to explorer.

Measured by the CI self-test, in both modes. Quick settings opens in
**2.9 ms** (6.2 ms the first time, when its system helpers start), and the
notification center opens in **4.2 ms**. A new toast is in the store,
noticed and popped up **2 to 3 s** after PowerShell is started to send it,
most of which is PowerShell starting. The pop-up itself takes 2.5 ms.
Reading the store takes about 35 ms on a worker thread. The self-test
sends a PowerShell toast; it is noticed without a forced re-read, popped
up (shell mode), listed in the center and dismissed. Dark mode and night
light are toggled and put back. Win+A and Win+N go through the keyboard
hook in shell mode. The shell's first frame is still **35 ms** after
start, with 0% idle CPU. The CI VM has no sound device, so the volume key
and OSD checks are skipped there and need the manual plan.

![Quick settings, in shell mode on the CI VM](img/m7-quick.png)

![The notification center with a toast from PowerShell, and the calendar](img/m7-center.png)

Manual checklist: [M7-TEST-PLAN.md](M7-TEST-PLAN.md).

## M8 — Multi-monitor, accessibility, polish ✅

- **A taskbar on every monitor**, each with its own work area, Start,
  clock (`clock_on_all`) and fullscreen handling. The tray stays on the
  main bar. `buttons_on` places window buttons on every bar, on the main
  bar and the window's own monitor, or only on the window's own monitor.
  Buttons follow windows between monitors, and bars come and go with
  monitors.
- **UI Automation for every surface:** the taskbar, Start, menus, quick
  settings, the notification center, toasts, the OSD, Alt-Tab, Task View,
  the run box, folder windows and desktop icons. Screen readers and voice
  access get names, roles, positions, keyboard focus and the Invoke,
  Toggle, ExpandCollapse, Value, RangeValue and SelectionItem patterns.
  One generic provider serves trees that each surface builds from what it
  drew.
- **High contrast** with the system's colors, **right-to-left** mirroring
  (taskbar, menus, Start, text) and **open animations** in
  DirectComposition. They follow Windows (contrast themes, display
  language, animation effects) or the `[accessibility]` config section.
  Animations are off in reduce-motion mode and in high contrast.
- Deferred: UIA text pattern for the text boxes (they expose Value), UIA
  for the file manager's preview pane contents, per-monitor taskbar
  positions, and a mirrored file manager.

The CI self-test drives an out-of-process UIA client, as a screen reader
would. It walks the taskbar, Start, quick settings and a context menu, and
compares each tree with the one built in-process. It finds Start by screen
point, opens Start with Invoke, searches with Value and toggles a tile with
Toggle. A simulated second monitor checks each button placement mode and a
window moving between monitors. High contrast, right-to-left and
animations are forced through the config and checked against the system
palette, a mirrored layout and the animations that played. A full walk
of the taskbar from the other process (12 elements, every property) takes
**23 ms**, and Start's 20 take 34 ms. Each provider call is answered on
the window's own thread. The shell's first frame is still **46 ms** after
start, with 0% idle CPU, and all 201 shell-mode checks pass.

![A simulated second monitor with its own taskbar, showing only the Notepad on it ("own" mode)](img/m8-second-taskbar.png)

![High contrast (forced through the config): system colors, an opaque taskbar, no acrylic](img/m8-high-contrast.png)

![Right to left (forced): Start and the buttons on the right, the clock on the left. On an English system the time reads "AM 5:03", because DirectWrite applies Unicode bidi ordering to it.](img/m8-right-to-left.png)

Manual checklist: [M8-TEST-PLAN.md](M8-TEST-PLAN.md).

## M9 — Deployment and ISO ✅

- **`wexplorer-setup.exe` for a Windows that is already running.** It is
  one file, with `wexplorer.exe` built in. A native task dialog offers to
  install for everyone (one elevation prompt), install for this account
  only (no elevation) or uninstall. The same can be done from scripts
  (`--install [--all-users|--user] --quiet`, `--uninstall`, `--status`).
  It updates in place while wexplorer is the running shell: files in use
  are renamed and deleted later. It registers in Settings > Apps, sets the
  folder handler for you and for new accounts, and gives back the exact
  shell it replaced.
- **A patcher for any Windows 11 ISO,** current or future
  (`deploy\wexplorer-iso.cmd`, or `Build-WexplorerIso.ps1`):
  - it takes `install.wim`, `install.esd` or split `install.swm`;
  - editions are chosen by name or index, and each edition's architecture
    is read from its own `ntdll.dll`;
  - the new ISO reuses the source ISO's own boot images, found through its
    El Torito catalog;
  - an ISO it patched can be patched again;
  - it writes with oscdimg, or with Windows' own IMAPI2 when the ADK is
    missing, up to full-size images.
- **`Add-Wexplorer.ps1`** services any offline Windows: files, the
  machine config, the Winlogon shell, the Settings > Apps entry and the
  Default-profile folder handler. It reads every value back before
  unloading the hives.
- **Sign-in duties explorer had:** Active Setup (64- and 32-bit
  components) before the startup apps, the shell-ready events Winlogon
  waits for, and a machine-wide starting config
  (`C:\ProgramData\wexplorer\config.toml`) for new accounts.
- An `autounattend.xml` example that skips the online-account and privacy
  screens.
- Not done: removing or disabling Explorer-dependent processes. Nothing
  needs it: wexplorer runs Windows' own Store-app host and leaves the
  rest of Windows as it is, so Windows Update keeps working. Also not
  done: a signed installer (MSI or MSIX).

CI tests it all on every push:

- The patcher runs end to end on ISOs it generates, with real boot files,
  WIMs captured from a fake Windows tree, and real registry hives:
  - `install.wim` with an edition chosen by name;
  - an ISO it already patched;
  - `install.esd` with a no-prompt boot image, which must carry over;
  - split `install.swm`, under Windows PowerShell 5.1.

  Each result is mounted, and its editions, boot catalog, files and
  registry values are checked.
- IMAPI2 writes a 5.6 GB ISO holding one 5.6 GB file (UDF, as Microsoft's media are).
- `wexplorer-setup.exe` installs for everyone on the runner, updates while
  wexplorer runs from the install folder, and uninstalls through the copy
  Settings > Apps runs. Then it does the same for one account. Every file
  and registry value is checked, including the Default user hive.
- Active Setup runs a planted component and skips ones that are done or
  switched off, in both modes.

The real Windows 11 Enterprise evaluation ISO (26100.1742) is patched in
**7.4 minutes** on the runner without the ADK. IMAPI2 writes the 5.04 GB
result in 33 s. The manual *ISO in a VM* workflow then installs it in
QEMU/KVM.

Manual checklist: [M9-TEST-PLAN.md](M9-TEST-PLAN.md). Guide:
[DEPLOYMENT.md](DEPLOYMENT.md).

## M10 — Look and feel ✅

The visual pass, after the "Windows 12 Imagined" concept: neutral surfaces,
frosted glass, a light blue accent and Segoe Fluent Icons. Speed is kept:
nothing here costs a frame or idle CPU.

- **Design tokens** (`wex_core::design`): text, fill, surface, stroke and
  state colours for dark and light, made from the accent's palette. Every
  surface draws with them, and text on the accent picks black or white by
  contrast. Colours the config sets itself still win.
- **Follows Windows, live:** light or dark (the shell follows the system
  mode, folder windows the apps' mode) and the accent colour, as soon as
  Settings changes them. `theme.mode = "light"` or `"dark"` forces one.
  Open flyouts restyle in place rather than close.
- **Glass, drawn by wexplorer:** Windows' own blur shows nothing with
  Transparency effects off (and in many VMs), so wexplorer decodes the
  wallpaper at an eighth of screen size, blurs it and boosts its colours
  once on a worker thread, and every glass surface draws the piece that
  lies under it, under a thin tint with a lit rim and a sheen (like Mica).
  It costs one bitmap draw per paint. `theme.glass` sets how see-through
  surfaces are; `theme.glass_source = "system"` goes back to Windows' blur.
- **Taskbar:** icons centred (or left), a search button, dots under running
  apps (or lines), and a floating **dock** (`taskbar.style = "dock"`): a
  rounded pill sized to its content, centred over a reserved strip.
- **Folder windows:**
  - their own title bar: tabs as chips in the caption row, our own
    minimise, maximise and close buttons, and Windows' snap layouts and
    resize edges kept;
  - a full-height glass navigation pane with collapsible Quick access and This PC groups,
    OneDrive, and Settings at the bottom;
  - labelled command dropdowns (New, Select, View, Sort, More);
  - This PC opens as tiles, grouped into *Folders*, *Devices and drives*
    and *Network locations*, with each drive's usage bar ("X free of Y").
    The user's folders are back in This PC;
  - a copy and delete progress card: a big percentage, a speed graph,
    time remaining and Cancel.
- **Start:** "All apps ›" and "More ›" pills, Recommended in two columns,
  and a footer with the account picture, the Microsoft account (or "Local
  account"), and Documents, Downloads, Pictures, File Explorer, Settings
  and power.
- **Quick settings:** sliders with a light thumb in an accent ring.
- Not done here: the concept's weather, stocks and news feed. The weather
  came with the Material redesign (below).

The self-test checks:

- no system caption above a folder window's own title bar;
- This PC in tiles and groups, with its drives measured;
- the progress card showing, and its Cancel working;
- Start's footer shortcuts;
- the dock floating centred;
- glass drawn over the blurred wallpaper;
- dark and light reaching the shell and folder windows.

Screenshots: `m10-*.png`. Manual checklist: [M10-TEST-PLAN.md](M10-TEST-PLAN.md).

![This PC in dark mode, from the CI self-test](img/m10-dark.png)

![Start over the blurred wallpaper, from the CI self-test](img/m10-glass.png)

## M10.5 — Material redesign, step 1: the shell ✅

A new direction after M10: instead of looking like Windows 11, the shell
takes after a Google-style "Windows reimagined" concept. Surfaces are
tonal over glass, colours come from the wallpaper, shapes are soft and
rounded, and every change moves. Folder windows (step 2) and a Settings
app (step 3, M11) follow.

- **Fonts and icons, built in:** Google Sans Flex for text and Material
  Symbols (outlined and filled) for icons, both open-licensed and loaded
  from memory, so nothing has to be installed.
- **Colour from the wallpaper:** the shell picks a seed colour from the
  wallpaper and builds a Material colour scheme (primary, secondary,
  tertiary, tonal surfaces) for dark and light. `theme.scheme` chooses how
  colourful it is (`tonal_spot`, `vibrant`, `expressive`, `fidelity`,
  `neutral`); the sparkle button in Start cycles through them.
- **Motion:** springs and Material easing for hover, press and open;
  lists come in staggered. Animations only run while something moves (no
  timer ticks when still), and they turn off with Windows' animation
  effects.
- **Taskbar islands** (`taskbar.style = "islands"`, the new default): the
  weather on the left, a dock of apps in the middle and the status
  island (tray, clock, bell) on the right, each floating on its own.
- **Live weather** from api.open-meteo.com (free, no account), for
  `weather.city` or Windows' location. Click it for the week.
- **Start:** a greeting with your name, a search pill, pinned apps as
  tonal shapes that pop in, a side panel with a *today* card, a focus
  chip and *Jump back in* (recent files), places and settings buttons,
  and a segmented lock, restart and power control. Restart asks for a
  second click.
- **Quick settings:** pill tiles that change colour and shape when on,
  expressive sliders, a media card with a turning cover shape and a wave
  while music plays, and a footer with battery, cast and power.
- **Notifications:** tonal cards with the app's mark that slide in, a
  "new" count, Clear all and Do not disturb, and the calendar on its own
  card. Toast pop-ups match.
- **Desktop:** a big clock and the date, weather and focus chips, a
  *today* card, battery and a 25-minute focus timer with a progress ring
  (`desktop.widgets`). The widgets give way when the icons need the
  room. Desktop icons are tonal shapes (folders, drives,
  apps, file types); pictures and videos keep their thumbnails.
- Not reproduced: the concept's lock screen, which belongs to Windows'
  sign-in screen (LogonUI), not the shell.

The self-test checks Start's layout and colour styles, the quick settings
and notification center, and the desktop widgets (the icons keep clear of
them, the focus timer starts and stops). Manual checklist:
[MATERIAL-TEST-PLAN.md](MATERIAL-TEST-PLAN.md).

![The desktop: big clock, focus chip, today card and focus timer, with tonal icons, from the CI self-test](img/material-desktop.png)

![Start: greeting, pinned apps as tonal shapes, today card and segmented power, from the CI self-test](img/material-start.png)

![Quick settings in dark mode: pill tiles, sliders, cast and power, from the CI self-test](img/material-quick-settings.png)

![Notification center: tonal cards and the calendar card, from the CI self-test](img/material-notifications.png)

## M10.6 — Material redesign, step 2: Files ✅

Folder windows in the same Material look as the shell.

- **A navigation rail** with the *Files* mark, a large *New* button,
  pill-shaped rows for Home, the pinned places, This PC and the drives,
  and a storage card at the foot that shows how full the system drive is
  (click it for This PC).
- **A round top bar:** back, forward and up as circles, the path as
  breadcrumbs with the current folder in a tonal pill, a search pill
  ("Search in Documents") and round window buttons. Tabs show as a strip
  only once there are two or more (Ctrl+T as before).
- **The folder in a panel:** a large title with the item count and size,
  a sort pill, a cards/details toggle, and *View* and *More* buttons.
- **Filter chips** under the title: All, Folders, Images, Documents,
  Videos and Music, with *Select all* and *Paste* at the end of the row.
- **A selection bar:** select something and a tonal bar slides in over
  the chips with the count, a clear button, and cut, copy, paste, rename
  and delete (each only when it would work).
- **The Cards view** (`files.view = "cards"`, the new default): folders
  first, as tinted cards with a shape mark, then files as cards with a
  picture (the file's thumbnail, or shapes in its type's colours), the name, and
  when it changed. Drives in This PC show as cards with a usage bar.
- **Motion:** hover and selection move on springs, and the items come in
  staggered when a folder opens or a chip changes. Nothing runs when
  still, and Windows' animation setting turns it off.
- The details, tiles and icon views remain, in the new colours.

The self-test checks the Cards view (folders and files in two groups,
several columns), the chips (all six fit; counts for All, Folders and
Images), the selection bar (its actions, and that it covers the chips), and the
existing folder-window checks in the details view. Manual checklist: the
*Files* section of [MATERIAL-TEST-PLAN.md](MATERIAL-TEST-PLAN.md).

![A folder in the Cards view: the rail, filter chips and file cards with previews, from the CI self-test](img/material-files.png)

![The selection bar over the chips, with the count and the actions, from the CI self-test](img/material-files-selected.png)

## M11 — Settings app ✅

wexplorer's own settings in a Material window, so nobody has to edit
`config.toml` by hand (it is still there, and still reloads live).

- **Where it opens:** Start's *Settings* button, the gear in quick
  settings, the gear in folder windows, *Settings* on the desktop's menu,
  and `wexplorer --settings [PAGE]` (`taskbar`, `weather`, …), which hands
  the page to the running shell.
- **The rail:** your account card, *Find a setting*, and the pages, each
  with a tinted round icon; the chosen page's pill slides to it.
- **Home:** "Hello, *name*", light/dark/auto, a card for this PC (model,
  Windows edition and build, *Rename* and *System info*), Windows Update,
  tiles for the display, sound output, battery and storage (each opens
  Windows' page for it), the dynamic colour seeds (your wallpaper or four
  colours) and a Wi-Fi switch.
- **Pages:** Personalization, Taskbar, Start, Files, Multitasking,
  Notifications, Weather, Accessibility and Shell, as cards of rows with
  Material switches, chips, sliders and text fields. Every change writes
  one line of `config.toml` (comments and the rest of the file stay as
  they are) and applies at once.
- **Windows settings:** a page of tiles for Windows' own Settings pages
  (display, sound, network, apps, accounts, update, …); search finds
  them too.
- **Search** across every page by title, help text and keywords, from
  the box or by just typing.
- **Keyboard and screen readers:** Tab and the arrows move between
  controls, Space and Enter use them, Ctrl+F searches, Alt+Left goes back
  and Up/Down switch pages from the rail. Every control is in the UI
  Automation tree with its state.
- **Motion:** pages come in staggered, switches slide and chips pop on
  springs; nothing runs while still, and Windows' animation setting turns
  it off.

The model (every page, setting and link) lives in `wex-core`, and its
tests check that each setting's key exists in the config, that every value
it can write reads back, and that rows and home cards fit. The self-test
opens Settings from Start, switches pages, flips a switch and a chip and
checks `config.toml`, searches, turns dark mode on from Home, forwards
`--settings weather` from a second process and closes the window. Manual
checklist: the *Settings* section of
[MATERIAL-TEST-PLAN.md](MATERIAL-TEST-PLAN.md).

![The Settings app's home page, from the CI self-test](img/material-settings.png)

![The Personalization page in dark mode, from the CI self-test](img/material-settings-dark.png)

## M11.5 — Surface mode ✅

A touch-first shell for tablets and 2-in-1s, easier to control and
navigate with a finger.

- **On and off:** *Auto* (the default) turns it on when a touch PC goes
  into tablet posture (folded back, or its keyboard taken off) and off
  again when it comes back; the *Surface mode* quick settings tile and
  Settings > *Surface mode* force it on or off.
- **Bigger targets:** every surface (taskbar, Start, quick settings,
  notifications, menus, folder windows, Settings) draws larger, 125% by
  default (*Size*, 100–160%), and windows that are open re-lay out at once.
- **Collapsible taskbar:** while an app is in front the taskbar is a thin
  bar with a handle and the time, and apps get the rest of the screen. A
  tap, or a swipe up from the bottom edge, brings the whole taskbar up
  over the app; it goes back down when an app comes to the front, or a few
  seconds after you leave it. With no app open it stays up.
- **Gestures:** in folder windows, Settings, Start, quick settings and
  the notification center, drag to scroll and flick to glide; tap to
  click, double-tap to open, press and hold for the menu; swipe a toast or
  a notification sideways to dismiss it; pinch a folder to change its view
  size. Sliders, scroll bars and column edges are still dragged as usual,
  and the desktop takes touch as before.
- **Edge swipes:** in from the right edge for notifications, from the
  left edge for Task View, up from the taskbar for the taskbar and then
  Start. The edges only answer a finger or a pen: the mouse goes through
  to the app beneath. Windows keeps touches that start at a screen edge
  for Explorer's own edge UI, even with no Explorer running, so the
  installer (and the image tool) turns that off with the EdgeUI policy
  (`AllowEdgeSwipe = 0`) and uninstalling puts it back. (With Explorer
  still running, as in dev mode, the side edges stay Explorer's.)
- **Tablet layout:** Start fills the screen above the taskbar, with more
  pinned apps to a row; apps open maximized when they can be (*Open apps
  maximized*); and tapping a text box (Start's search, a Settings field, a
  folder's address or search box) brings up Windows' touch keyboard
  (*Touch keyboard*).

In `config.toml`:

```toml
[surface]
mode = "auto"            # or "on", "off"
scale = 1.25             # 1.0 to 1.6
collapse_taskbar = true
maximize_apps = true
touch_keyboard = true
```

The gesture recognizer (tap, double tap, long press, pan, flick, pinch)
and the glide and dismiss rules live in `wex_core::touch`, with unit tests;
the posture comes from `SM_CONVERTIBLESLATEMODE` and the digitizer. The
self-test turns surface mode on through Settings' model and checks the
zoom, the larger and then collapsed taskbar and the thin work area, then
plays a synthetic finger (Windows' pointer injection): a tap brings the
taskbar up, a flick scrolls Settings and glides on, a long press opens a
folder's menu, swipes in from both edges open notifications and Task View
(in shell mode),
and swipes up from the taskbar bring it up and open Start full screen.
Then the quick settings tile turns it all off again. Manual checklist:
[SURFACE-TEST-PLAN.md](SURFACE-TEST-PLAN.md).

![Surface mode: the taskbar collapsed to a thin bar under a maximized folder window, from the CI self-test](img/surface-collapsed.png)

![Surface mode: Start full screen, opened by a swipe up from the taskbar, from the CI self-test](img/surface-start.png)

## M12 — Task Manager ✅

`wex-taskmgr.exe`, a native replacement for `taskmgr.exe` in the same
Material look. It is its own program, so it still opens when the shell
hangs, and it can restart the shell.

- **Everywhere:** the installer (and the image tool) names it as
  taskmgr.exe's debugger in *Image File Execution Options*, so
  Ctrl+Shift+Esc, Ctrl+Alt+Del > Task Manager, `taskmgr` in Run and every
  shortcut to Task Manager open it; uninstalling puts Windows' own back
  (or whatever debugger was there before). The taskbar's menu and Start
  open it too. A second start shows the window that is already open.
- **Processes:** apps, background processes and Windows processes in
  sections, grouped by program with their child processes (expand a group
  to see them), with status (*Not responding*, *Suspended*), CPU, memory,
  disk and GPU; busy cells are shaded and each column title shows the
  total. Sort by any column, search by name, publisher or PID (or just
  start typing).
- **Performance:** CPU (overall or a graph per logical processor), memory
  (with its composition), every disk (active time and transfer rates),
  every network adapter (send and receive) and every GPU (busiest engine,
  per-engine bars, dedicated and shared memory), each with a sparkline in
  the list and a 60-second graph with the numbers underneath.
- **Startup apps:** what starts with Windows (the Run keys and Startup
  folders, for you and for everyone), with publisher and state; enable or
  disable each, exactly as Windows' Task Manager records it.
- **Users:** each signed-in user with their CPU and memory; disconnect or
  sign out.
- **Details:** every process with PID, status, user, CPU, memory,
  architecture and description.
- **Services:** every service with its PID, description, state and group;
  start, stop and restart.
- **Actions:** End task, End process tree (asks first), Switch to, Set
  priority, Set affinity, Open file location, Properties, Go to details or
  services, Copy, and *Run new task* (optionally as administrator). Ending
  part of Windows asks first. On the wexplorer process, *Restart* restarts
  the shell.
- **Ask when needed:** it opens without a UAC prompt. When something needs
  an administrator (a protected process, a service, a startup app for
  everyone), a snackbar says so and offers *Run as administrator*, which
  reopens it elevated on the same page; the title bar has the same button.
- **Settings:** update speed (high, normal, low, paused), start page,
  always on top, group by type and the CPU graph, saved in the `[taskmgr]`
  section of `config.toml`.
- **Keyboard and screen readers:** arrows, Page Up/Down, Home/End, Enter,
  Delete (End task), the menu key, Left/Right to collapse and expand,
  Ctrl+Tab between pages, Ctrl+F, F5; every page, row and button is in the
  UI Automation tree.

All reading happens on a sampler thread (`NtQuerySystemInformation`, PDH
counters, IP Helper, DXGI, the service manager, WTS), which hands the
window one finished snapshot per tick; the window never waits on the
system. Grouping, sorting, search, formatting, graphs and layout live in
`wex_core::taskmgr` with unit tests. The CI self-test opens it, checks
processes, details, performance, services, startup apps and users against
the system, sorts and searches, starts a process through *Run new task*,
changes its priority and ends it, ends a process tree, saves a setting,
checks the UIA tree, and screenshots every page in light and dark; the
setup test checks that taskmgr.exe starts it once installed. Manual
checklist: [M12-TEST-PLAN.md](M12-TEST-PLAN.md).

![Task Manager's Processes page, from the CI self-test](img/taskmgr-processes.png)

![Task Manager's Performance page in dark mode, from the CI self-test](img/taskmgr-performance-dark.png)

## M12.5 — Media ✅

`wex-media.exe`: photos, video and music in one native app, in the same
Material look, and Quick Look for the file manager. Its own process, so a
stuck video never touches the shell.

- **Photos:** opens every format WIC knows (JPEG, PNG, GIF, BMP, TIFF,
  WebP, HEIC and AVIF with their extensions installed, RAW through the
  camera codecs) and falls back to FFmpeg for the rest; turned upright
  from EXIF. Zoom with the wheel, pinch, Ctrl+plus/minus or the toolbar
  (to the point under the cursor), pan by dragging, double-click to fit or
  100%. Left/Right walk the folder in its natural order; a slideshow, an
  info panel (size, camera, date taken), Delete (to the Recycle Bin) and
  *Open folder*.
- **Editing:** rotate and flip, crop with handles and aspect ratios (free,
  original, square, 4:3, 16:9, 3:2), brightness, contrast and saturation,
  with a live preview; *Save* replaces the file (JPEG, PNG, BMP, TIFF) and
  *Save a copy* writes `name (edited).ext` beside it.
- **Video:** FFmpeg decodes it on a thread of its own, sized to the
  screen; WASAPI plays the sound and is the clock the pictures follow.
  Seeking is exact (to the frame), speed is 0.25× to 2× with the pitch
  kept (a WSOLA stretcher), Space/K pause, J/L and the arrow keys skip,
  `,` and `.` step a frame at a time. Subtitles: the file's own (text or
  pictures) or `.srt`/`.vtt` beside it; choose them, and the audio track,
  from the menus. F11 for full screen.
- **Music library:** the Music folder (or `[media] music_folder`) read into
  songs, albums with their covers, artists and genres; search across all
  of it; recently played; playlists (new, add to, rename, delete). A queue
  with play next, add to queue, shuffle and repeat (all or one), and a
  now-playing bar under every page.
- **Media keys and the lock screen:** play/pause, next and previous from
  the keyboard, the quick settings media card and the lock screen (the
  system media controls), with title, artist and cover.
- **Mini player:** a small window that stays on top, resizable, docking to
  the nearest corner of the screen when dropped.
- **Quick Look:** Space in a folder window previews the selected photo,
  video, song, PDF or text file in a window over it; the arrow keys move
  through the folder, Enter opens the file, Space or Esc closes it.
  Double-clicking a photo, video or song opens it in Media.
- **Default apps:** setup (and the image tool) registers Media for every
  photo, video and audio type, so it appears in *Open with* and Settings >
  Default apps; new accounts get it as the default for the common types.
- **FFmpeg** 7.1 is loaded at run time from LGPL-only DLLs in `ffmpeg\`
  beside `wex-media.exe` (no GPL parts; replaceable by any compatible
  build). Without them, photos still open through WIC.

The models (queue and shuffle, the library's grouping, sorting and search,
subtitle parsing, the time stretcher, crop and adjustments, zoom and pan,
A/V sync) are in `wex_core::media` with unit tests. CI downloads FFmpeg,
makes sample media with it (photos, a video with a subtitle file, an MKV
with two audio tracks and a subtitle track, tagged songs with covers), and
the media self-test drives the library, photos and the editor (saving a
square, brighter copy and reading it back), video (frames, pause, frame
step, exact seek, measured 2× speed, tracks and subtitles), the mini
player and a Quick Look window from another process, checks the UIA tree
and screenshots each in light and dark. The file manager's self-test opens
and closes Quick Look with Space; the setup test checks the registration.
Manual checklist: [M12.5-TEST-PLAN.md](M12.5-TEST-PLAN.md).

![The music library's albums, from the CI self-test](img/media-albums.png)

![A video with subtitles in dark mode, from the CI self-test](img/media-video-dark.png)

## M12.6 — Media online ✅

Media becomes the central place for media: YouTube and Spotify accounts
sit under an *Online* heading in its rail, beside the library.

- **Accounts:** the user enters their own Google client ID and secret and
  Spotify client ID on the Accounts page (each service's developer
  console makes them in a minute; the page shows the redirect address to
  register). *Sign in* opens the browser, the answer comes back to a
  loopback address, and the tokens are kept encrypted for the Windows
  account (DPAPI). *Sign out* forgets them.
- **YouTube, played natively:** search, a signed-in account's
  subscriptions, playlists and liked videos, and pasted links. No web
  view and no embedding: yt-dlp finds the streams and FFmpeg plays them
  in Media's own player, with a quality chip (sound only, or any height
  the video offers),
  subtitles, speed, the mini player, media keys and the queue.
- **yt-dlp:** Media uses the user's own copy. *Install yt-dlp* fetches it
  from yt-dlp's official GitHub releases; *Update* runs its own `-U`. An
  installed copy on `PATH` is found too.
- **Offline downloads:** any video or playlist entry, as video (up to the
  chosen quality, merged with the bundled `ffmpeg.exe`) or as sound only
  (M4A, with the title and cover embedded), into Videos or the music
  library's folder; the Downloads
  page shows progress, speed and time left, with pause, resume, cancel,
  *Download link* and *Clear finished*. Downloaded songs join the music
  library at its next scan. Downloading is subject to YouTube's terms and to copyright:
  download what you have the right to keep.
- **Spotify Connect remote:** playlists, saved songs and albums, search,
  and a now-playing card with play/pause, previous/next, shuffle,
  repeat, volume and a device picker. Spotify plays on one of your
  devices (it needs Premium for remote control); Media does not decode
  Spotify's audio.
- The package now carries `ffmpeg.exe` and `ffprobe.exe` (with the
  avfilter and avdevice DLLs they need) beside the LGPL DLLs.

The media self-test drives the online pages with a stand-in yt-dlp (the
test copies `wex-media.exe` as `yt-dlp.exe`, which then answers like
yt-dlp from the sample files): it checks that the accounts file is
encrypted, that the loopback sign-in catches the browser's answer,
search, playing separate picture and sound streams, subtitles, sound
only, downloading a video and its sound, and the version shown, and
screenshots each page. Manual checklist:
[MEDIA-ONLINE-TEST-PLAN.md](MEDIA-ONLINE-TEST-PLAN.md).

![A YouTube video (a stand-in) playing natively in Media, with subtitles, from the CI self-test](img/media-youtube.png)

## M13 — Hardening and deferred items ✅

Four stages, each complete and tested on its own.

### M13a — Crash reports and the soak test ✅

- **Crash reports:** the shell, Task Manager and Media catch panics and
  unhandled exceptions and write a minidump and a readable report
  (program, version, message or exception, module and offset, backtrace)
  to `%LOCALAPPDATA%\wexplorer\crashes`, keeping the newest ten.
- **Settings → Shell → Crash reports:** how many and when, the last
  three, *Open folder*, *Copy details* (for an issue) and *Clear*.
- **Soak test:** `--selftest DIR --soak MINUTES` runs Start, search,
  quick settings, notifications, Alt-Tab, Task View, folder windows and
  Settings over and over, with Task Manager and Media cycling their
  pages, sampling memory, handles and GDI/USER objects and failing on a
  steady climb. CI soaks for 4 minutes; the *Long soak* workflow soaks
  nightly for an hour.

CI also crashes each program on purpose (`--crash-test`, opt-in through
`WEX_CRASH_TEST=1`) and checks for the report and the dump. Manual
checklist: [M13-TEST-PLAN.md](M13-TEST-PLAN.md).

### M13b — The taskbar on any edge ✅

- `[taskbar] position` takes `left` and `right` as well as `bottom` and
  `top`. A vertical taskbar stacks Start, search and the app buttons from
  the top, and the tray, status icons and a stacked clock from the bottom.
  The islands and dock styles run down the side too.
- The work area, Start, quick settings, the notification center, toasts,
  menus, tooltips, the volume pop-up, the run box and touch edge swipes
  all follow the taskbar's edge.
- **Per monitor:** `[taskbar.edges]` puts one monitor's taskbar on another
  edge (`DISPLAY2 = "left"`), set from the new *Edges* card on Settings'
  Taskbar page.

The self-test puts the taskbar on the left (islands), the right (bar) and
the top (dock). Each time it checks where the taskbar is, its layout, the
work area and every pop-up, and it gives a stand-in second monitor its
own edge.

### M13c — Instant file search ✅

- **wex-search**, a new program, keeps an index of every file name:
  - **The search service** (installed by setup for everyone-installs) reads
    each fixed NTFS drive's file table and then follows its change journal,
    so a new, renamed or deleted file shows within a second. It answers
    each search as the user who asked, so nobody is shown a file they
    cannot open, nor told how many such files there are.
  - **Without the service** (per-user installs, *Try now*), the shell
    starts the account's own indexer. It covers the user's profile, except
    AppData, and only that user can ask it.
- **Start** lists matching files and folders under *Files* as you type,
  below apps and settings.
- **Folder windows:** the search box searches the folder and every folder
  below it after a short pause in typing. One Back returns to the folder.
- Search syntax: words in any order, `"exact phrase"`, `ext:pdf;docx` or
  `*.pdf`, `folder:` and `file:`.
- Settings: *Start → Files in search*, *Files → Instant search*.

CI checks the per-user indexer, then the service on every drive with an
admin account and a standard account. It checks live changes, that search
answers in under 150 ms, and that the standard account never sees a file
it cannot open. It also checks that setup installs, updates and removes
the service. The shell self-test finds new files from Start and from a
folder window.

### M13d — Notifications and accessibility ✅

- **Richer toasts:** pop-ups show the hero picture, the app's logo (round
  for a person's picture), inline pictures, progress bars (with their
  title, status and value, or a moving bar when the value is unknown),
  reply boxes and choice lists. Enter or the send button next to a reply
  box sends it; the text reaches desktop apps with a COM activator. A
  toast that updates its progress, or replaces an earlier one with the
  same tag, changes in place.
- **Windows' leftover pop-ups:** in shell mode, the banners and flyouts
  that `ShellExperienceHost` and `ShellHost` still show are hidden as they
  appear, and the window that was in front gets the keyboard back.
  *Settings → Quick settings → Hide Windows' pop-ups* turns it off.
- **Screen readers read text boxes:** every text box (Start's search,
  folder windows' address and search, the run box, Settings, Task Manager
  and Media) has the UI Automation text pattern: text, words, lines,
  selection, caret moves and text-changed events, so Narrator and NVDA
  read and edit them.
- **Right-to-left file manager:** in a right-to-left layout, folder
  windows are drawn mirrored. The navigation pane, buttons, columns and
  scroll bar are on the other side and arrows point the other way, while
  text and pictures still read correctly. Clicks, touch, drops, menus and
  the accessibility tree all follow the mirror.

The self-test sends a toast with pictures, a progress bar and a reply
box, types a reply and checks what the app would get. It shows a
stand-in for Windows' pop-ups and checks that it is hidden, and reads and
selects text in Start's search box from another process, as a screen
reader does. It also opens a mirrored folder window and clicks into it.
It now fails if any frame cannot be drawn.

## M14 — Speed and performance ✅

Measured on the CI VM, which has no GPU (Windows draws in software); a
PC with a graphics card does better.

- **Measured, with budgets CI enforces:** every surface's frames are timed
  (the wait for a free buffer, drawing, EndDraw, Present), along with how
  long Start, quick settings, the notification center, the switcher, Task
  View, folder windows and menus take to open, how long a key or click
  waits for its frame, the first frame after start and the shell's
  memory. `report.json` lists them all, and the self-test fails when one
  is over its budget (see ARCHITECTURE, *Measuring speed*).
- **Smooth frames:** the busiest frame on any surface now costs at most
  6–7 ms of work (95th percentile), down from 47 ms on the desktop and
  31 ms in quick settings. The wallpaper is copied pixel for pixel
  instead of being resampled every frame, glass backdrops are drawn once
  and copied, and each frame waits for a free buffer *before* drawing
  (one frame queued at most), so drawing never stalls on a buffer the
  screen still holds and input shows a frame sooner.
- **Crisp icons:** icons are asked for at the pixel size they are drawn
  at, kept per size, placed on whole pixels and copied pixel for pixel.
  Window icons fall back to the program's own larger icon when Windows
  only has 32 px. 96% of the icons drawn in a run are now exact copies;
  CI fails below 75%.
- **Less wasted work:** the wallpaper is decoded, and the glass picture
  made, only when what they come from changes (they were redone about 30
  times in a run). Startup logs how long each step takes.
- **Huge folders and slow drives:** a folder of 100,000 files lists in
  about 0.4 s and never holds the window up for more than 50 ms: batches
  go by time, and sorting compares precomputed keys (three times faster).
  Paths the window checks itself give up after 300 ms, so a network place
  that is gone or a sleeping disk never freezes the shell.

| | Before | After |
|---|---|---|
| Worst frame work, 95th percentile | 47 ms (desktop) | ~7 ms |
| Quick settings frame work, 95th percentile | 31 ms | 4 ms |
| Icons copied pixel for pixel | — | 96% |
| Wallpaper decodes in a self-test run | 32 | 1–2 |
| Folder test | 20,000 files | 100,000 files in 0.4 s |
| Start / quick settings open (median) | 6–12 ms | 4–5 ms |

## M15 — Everyday tools ✅

- **Clipboard history and emoji (Win+V, Win+.):** one Material panel
  with Windows' own clipboard history (removing and clearing act on it;
  pins are kept by the panel), emoji with search and skin tones, symbols
  and kaomoji. A choice is typed or pasted into the window that had
  focus.
- **Screenshots (Win+Shift+S, Print Screen):** the screen freezes under
  an overlay: a rectangle, a window or the whole screen. The picture goes
  on the clipboard and into a toast whose *Save* button keeps it (in
  Pictures\Screenshots, or a folder set in Settings).
- **Screen recording (Win+Shift+R):** a rectangle is recorded to MP4 by
  the bundled FFmpeg (Windows' own H.264 encoder where there is one), with
  the pointer, and a small control that is left out of the video.
- **Archives as folders:** zip, 7z, tar and gz/xz/bz2 open in Files as
  read-only folders, read in Rust (no shell extension). Opening a file in
  one takes it out first; Copy, *Extract here*, *Extract all* and
  *Compress to ZIP / 7z* run with the progress card and can be cancelled.
  Names that would escape the folder are refused.
- **Properties:** a Material sheet for files, folders, drives and
  selections. A folder's size is counted while it is open; owner, access,
  the app that opens a file, dates, SHA-256 and CRC-32 on asking, and
  Read-only and Hidden as chips. *More…* opens Windows' own dialog, with
  its other tabs.
- **Paste conflicts:** names that are taken are asked about once, with
  each pair shown side by side: Replace, Keep both or Skip.

## M16 — Shell gaps ✅

- **Per-monitor taskbars:** each monitor has its own edge, style
  (islands, bar, dock), clock and search button, or no taskbar at all,
  set in Settings' Monitors card and kept in
  `[taskbar.monitors.<display>]`.
- **Richer notifications:** toast headers group notifications in the
  center. Buttons can be green (success) or red (critical). Data-bound
  progress bars follow the app's updates, read from Windows' toast
  history.
- **Snap assist and snap groups:** snapping a window offers the others
  for the empty part of the screen. Windows snapped together form a
  group: Alt+Tab shows it as one entry, and the taskbar can bring it back.
- **Bluetooth and Cast:** a Bluetooth page in quick settings that lists
  paired and nearby devices. It can pair them (showing any PIN), remove
  them, and connect or disconnect audio devices through Windows' own
  one-shot reconnect request. The Project page lists wireless displays
  and connects by pairing.

## M17 — Power tools ✅

- **Command palette (Alt+Space):** apps, open windows, files, settings
  pages and shell commands in one box, with sums answered as you type,
  addresses opened and Google search. Prefixes narrow it: `>` run, `=`
  sum, `?` web, `@` windows, `/` files.
- **Text from the screen (Win+Shift+T):** drag around text on the
  frozen screen; Windows' own OCR reads it onto the clipboard.
- **Colour picker (Win+Shift+C):** a loupe over the frozen screen; a
  click copies the colour as hex, rgb or hsl.
- **Keep on top (Win+Ctrl+T):** the front window stays above the others,
  marked by an accent border.
- **Self-update:** CI publishes every green build as a GitHub release
  with a SHA-256; the shell checks once a day (or when asked), and
  installs a checked download with its own setup.
- **Smoother desktop:** surfaces can redraw only the parts that change;
  the desktop's widget animations no longer redraw the whole screen.

## M18 — Widgets ✅

- **Widget boards:** the desktop's fixed column becomes a grid of
  widgets (two to four columns, narrowing when the icons need the room),
  and Win+W opens a glass panel with a board of its own.
- **Sizes and options:** small, medium or large where a kind allows,
  per-widget options on right-click, and an edit mode with outlines,
  remove buttons, Add and Done, and drag to a snapping cell.
- **Ten widgets:** today, battery, focus, system monitor, notes, to-do,
  agenda (iCalendar links and Windows' calendars), world clocks, now
  playing with album art, and a photo frame.
- **Shared counters:** Task Manager's performance counters move to
  wex-win; the widgets sample them only while a system monitor shows.

## M19 — The island ✅

- **A capsule that morphs:** a dark pill at the top centre of the screen
  springs between a pill, a compact capsule, a split with a bubble for a
  second activity, and a wide card with controls.
- **Docking:** at the top, the bottom (above the taskbar) or in the
  taskbar's widest free stretch; drag it and let go to dock it.
- **What it shows:** now playing; volume and brightness in place of
  their pop-up; new notifications; timers, a stopwatch with laps, focus
  and alarms; long copies, screen recording, microphone and camera in
  use, charging and Bluetooth devices.
- **Flyouts out of it:** quick settings and the notification center
  grow out of the island and shrink back into it.

## M20 — Taskbar tools ✅

- **Live meters:** a capsule beside the tray. CPU, memory, network, GPU
  and disk each get a small moving graph and a number, with an island of
  their own in the islands style. A click opens the system monitor
  widget or Task Manager's performance page.
- **Taskbar groups:** drop one pinned app onto another, or use New
  group. The button shows its first four apps in a 2×2 and holds their
  windows, with a running dot and a count. Its pop-up lists the apps and
  their windows, and the group can be renamed in place.
- **Folder stacks:** pin a folder from Files. Its pop-up shows the newest
  files as a glass grid of thumbnails, or a list past twenty. Files open
  on click, drag out anywhere, and Open in Files is one click away.
- **Pins are saved:** dragging and the menus write `[[taskbar.pinned]]`
  back into the config file, leaving the rest of it alone.

## M21 — Utilities ✅

- **Screen ruler:** Win+Shift+M freezes the screen under a ruler that
  measures spacing, one direction, or a dragged box, snapping to edges
  in the picture. A click copies the reading.
- **Colour history:** the colour picker keeps the colours you pick in a
  panel at the top of the screen, each one in HEX, RGB and HSL.
- **Workspaces:** save the open windows (app, monitor, place, size, how
  each is shown, Files folders) under a name. Opening one moves what
  runs back into place and starts the rest. From the taskbar menu,
  Start's account menu or the palette.
- **Keep awake:** a quick settings tile, with 30 minutes, 1 or 2 hours,
  until a time, or until turned off, and an option to keep the screen
  on. The island shows a coffee activity with the time left.
- **File tools in Files:** batch rename with a live preview of every
  name and undo; picture resize; what's using a file, through Restart
  Manager; and finding duplicates by size and SHA-256, reviewed before
  they go to the Recycle Bin.

## M22 — Drop shelf and notes that stick to things ✅

- **Drop shelf:** shake the pointer while dragging, or hold a drag at the
  screen's right edge, and a shelf opens to park things on. Also from
  Win+Shift+D, the palette and a taskbar button that shows while it
  holds something. Files and folders are kept as pointers (dragging one
  out moves or copies it); text, links and pictures as small files. It
  survives restarts and follows renames in Files.
- **Notes that stick to things:** a note belongs to a document, a folder,
  an app or a website, and hangs as a coloured tab from the top of the
  window in front when that window has it open. A click opens it as a
  card to write in. Documents are recognised by name in the title,
  folders from Files, apps from the taskbar and websites from the
  browser's address bar (UI Automation). Made from Win+Shift+N, the
  palette, a taskbar button's menu or Files; Files marks noted items.

## M23 — Download manager ✅

- **Its own app:** `wex-downloads.exe`, with its own window and taskbar
  button, like Task Manager. Add a link by pasting it, by dropping it (or
  a `.url` file), or with the palette's `download <link>`. A second start
  hands its links to the window that is already open.
- **Several connections per file** (8 by default, up to 16), each
  writing its part straight into one `.wexpart` file. A connection that
  finishes takes half of the biggest part still going.
- **Resumable:** the list and every part's progress are saved. A
  download goes on after a pause, a restart or a dropped network if the
  server's file is still the same (size, ETag, Last-Modified). Dropped
  connections are tried again with growing waits. Servers without byte
  ranges get one connection.
- **Queue, limits, schedule:** downloads at once, a shared speed limit
  and a time window. Saved to Downloads (or a chosen folder), with
  " (2)" for names that are taken, and the Mark of the Web on finished
  files.
- **In the shell:** a download activity on the island (name, progress,
  speed, time left, Pause and Open), progress on its taskbar button, and
  a toast with Open and Show in folder when one finishes.
- **Browser extension** for Edge, Chrome and Firefox (one Manifest V3
  folder). Every download goes to the app except from excluded sites and
  private windows. It talks to the app through native messaging; setup
  registers the host for each browser and adds Downloads to Start.
- HTTP and HTTPS through WinHTTP: no new dependencies.

## The new look (0.23)

- **Calm glass replaces Material:** near-neutral surfaces with a trace
  of the wallpaper's hue, one accent, muted kind colours, one soft
  shadow and a lit rim; groups on glass are a veil. No blobs.
- **Thin line icons:** wexplorer Symbols (Material Symbols Outlined at
  weight 300), filled only for what is on.
- **Segoe UI Variable** at its optical sizes; Segoe UI where missing.
- **Every app's own icon** by default, with nothing behind it.
- **Radii by level:** 22, 14, 10, 8.
- **A design tour:** `--selftest DIR --tour` and its own quick workflow
  screenshot every surface in dark and light.

## Beyond Explorer: other replaceable UI

| Surface | Owner today | Feasibility |
|---|---|---|
| Taskbar, desktop, tray, menus, file manager | explorer.exe | ✅ M1/M2/M4/M5 |
| Start / search UI | StartMenuExperienceHost, SearchHost | ✅ M3 |
| Quick settings, notifications, clock flyout | ShellExperienceHost | ✅/🔬 M7 |
| Alt-Tab, Task View | explorer.exe | ✅ M6 |
| Run dialog, Win+X, "Open with" chooser | explorer/shell32 | ✅ M1/M3/M5 |
| Task Manager | taskmgr.exe | ✅ M12, as a separate app |
| Browser downloads | each browser's own | ✅ M23, a download manager with a browser extension |
| Photos, Media Player, Quick Look | Photos / Media Player apps, PowerToys Peek | ✅ M12.5, as a separate app |
| YouTube, Spotify, offline video | browser tabs, the Spotify app | ✅ M12.6, inside Media (yt-dlp, Spotify Connect) |
| Volume/brightness pop-ups | explorer / shell | ✅ M7 (suppress native OSD 🔬) |
| Taskbars on other monitors, UIA for the shell | explorer.exe | ✅ M8 |
| Lock screen, logon UI | LogonUI.exe | 🔬 credential providers only; full UI not replaceable |
| UAC prompt | consent.exe | ❌ secure desktop, not replaceable |
| Window frames and title bars | DWM | ❌ only by injecting into every process; out of scope |
| Open/Save dialogs inside other apps | comdlg32 (in-process) | 🔬 only by injection; out of scope for now |
