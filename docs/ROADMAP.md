# wexplorer roadmap

wexplorer replaces `explorer.exe` as the Windows shell, along with any other
shell UI process it can take over, so the whole visible shell is drawn by our
own native Rust renderer (Direct2D + DirectWrite + DirectComposition).

Each milestone produces something you can run and test end to end.
Nothing gets merged half-done: every milestone ships with tests in
`wex-core`, a self-test scenario that CI runs on a real Windows desktop with
`explorer.exe` killed, and a manual test checklist.

Legend: ✅ done · 🚧 in progress · ⏳ planned · 🔬 needs research or has caveats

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

## M2 — System tray and session plumbing ⏳

- Host the notification area: a `Shell_TrayWnd` window that receives
  `Shell_NotifyIcon` traffic (`WM_COPYDATA` NIM_ADD/MODIFY/DELETE/SETVERSION),
  plus callback forwarding, balloon/info tips, and an overflow flyout.
- Built-in indicators: volume (Core Audio), network (NLM), battery, input
  language.
- Startup apps: the `Run`/`RunOnce` keys and Startup folders, in the right
  order and only once per session.
- Environment refresh on `WM_SETTINGCHANGE("Environment")`, so newly
  launched apps see updated variables.
- AppBar host (`SHAppBarMessage`) for third-party docks, and
  `TaskbarCreated` broadcast.

## M3 — Start menu and search ⏳

- App catalog: Start Menu folders (all users plus the current user) and
  packaged apps (AppX/MSIX via `PackageManager`), with icons cached on disk.
- Pinned grid, all-apps list, instant fuzzy search (in-memory index), and
  launching with "run as admin".
- Win key handling (the low-level hook trick needed once explorer is gone)
  and the Win+X power menu.
- Replaces: `StartMenuExperienceHost.exe`, `SearchHost.exe` (UI side).

## M4 — Desktop icons, shell namespace, context menus ⏳

- Desktop icon view backed by the `IShellFolder` namespace (Desktop, This
  PC, Recycle Bin), with drag-drop (`IDropTarget`/`IDataObject`), rename and
  arrange.
- Context menus drawn by our renderer. Third-party `IContextMenu` shell
  extensions run in an out-of-process host (`wex-exthost.exe`) with
  timeouts, so slow or crashing extensions cannot freeze or kill the shell.

## M5 — File manager ⏳

- Virtualized list/grid (100k+ items), async enumeration, a direct
  `NtQueryDirectoryFile` fast path for plain folders, and the shell
  namespace for everything else.
- Tabs, breadcrumb address bar, navigation pane, preview pane,
  thumbnails (`IThumbnailCache`) on a background pool.
- File operations through `IFileOperation`, with our own progress UI.
- Registers as the folder handler (`Folder\shell\open`, `Directory`) so
  "open folder" anywhere opens our window.
- Optional: an instant search service reading the NTFS MFT/USN journal
  (admin service).

## M6 — Window switching ⏳

- Alt-Tab switcher and Task View with live DWM thumbnails
  (`DwmRegisterThumbnail`), plus virtual desktops
  (`IVirtualDesktopManager` + 🔬 internal interfaces).
- Snap layouts helper (🔬).

## M7 — Quick settings and notifications ⏳

- Quick settings flyout: Wi-Fi, Bluetooth, volume, brightness, night light,
  and so on, backed by WinRT/Win32 APIs.
- Notification center using `UserNotificationListener`. 🔬 Fully replacing
  toast pop-ups means suppressing `ShellExperienceHost` toasts.
- Calendar flyout from the clock.
- Replaces: `ShellExperienceHost.exe` UI.

## M8 — Multi-monitor, accessibility, polish ⏳

- Taskbar on each monitor, with options for where window buttons appear.
- UI Automation providers for every surface (screen readers, voice access).
- Right-to-left layout, high contrast, reduced-motion mode, animations
  through DirectComposition.

## M9 — Deployment and ISO ⏳

- Machine-wide install (`HKLM\...\Winlogon\Shell`) and an offline image
  servicing guide (DISM: mount `install.wim`, copy binaries, load the
  offline registry hives, set the shell). Also an `autounattend.xml` example.
- Tools to disable or remove the Explorer-dependent processes we replace.
- Optional: replacements for other shell-adjacent UI (see below).

## Beyond Explorer: other replaceable UI

| Surface | Owner today | Feasibility |
|---|---|---|
| Taskbar, desktop, tray, menus, file manager | explorer.exe | ✅ planned above |
| Start / search UI | StartMenuExperienceHost, SearchHost | ✅ M3 |
| Quick settings, notifications, clock flyout | ShellExperienceHost | ✅/🔬 M7 |
| Alt-Tab, Task View | explorer.exe | ✅ M6 |
| Run dialog, Win+X, "Open with" chooser | explorer/shell32 | ✅ M1/M3/M5 |
| Task Manager | taskmgr.exe | ✅ possible as a separate app (later) |
| Volume/brightness pop-ups | explorer / shell | ✅ M7 (suppress native OSD 🔬) |
| Lock screen, logon UI | LogonUI.exe | 🔬 credential providers only; full UI not replaceable |
| UAC prompt | consent.exe | ❌ secure desktop, not replaceable |
| Window frames and title bars | DWM | ❌ only by injecting into every process; out of scope |
| Open/Save dialogs inside other apps | comdlg32 (in-process) | 🔬 only by injection; out of scope for now |
