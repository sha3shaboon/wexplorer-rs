# Architecture

## Processes

```
winlogon ──starts──▶ wexplorer.exe            (supervisor, tiny, no UI)
                        │  restarts on crash, falls back to explorer.exe
                        └─▶ wexplorer.exe --shell   (the shell: all UI, one thread)
                               ├─ worker threads: launches, watchers, scans, file operations
                               └─▶ wexplorer.exe --exthost  (other apps' context-menu entries)
```

- The **supervisor** applies `wex_core::watchdog::CrashPolicy`. A clean exit
  stops it. A crash restarts the shell. More than `watchdog_max_restarts`
  crashes inside `watchdog_window_secs` start `explorer.exe`, and the
  supervisor then waits for it so Winlogon's `AutoRestartShell` does not
  start a second shell. Special exit codes ask for a restart or for explorer.
  Every 2 seconds it also sends the shell's taskbar a message with a
  timeout; a shell silent for `hang_secs` (10 by default) gets a minidump
  and a crash report of kind `hang`, is ended, and counts as a crash.
- The **shell** runs all UI on one thread with a standard Win32 message loop.
  Anything that can block (launching programs through `ShellExecuteExW`,
  watching the config folder) runs on a worker thread and reports back with
  `PostMessage`.

- The **extension host** runs third-party `IContextMenu` handlers (see
  *Desktop icons and context menus*). The shell starts it and starts it
  again if it dies.

## Rendering

Each shell window is a `WS_EX_NOREDIRECTIONBITMAP` popup whose content is a
DXGI flip-model swapchain hosted in a DirectComposition visual. Drawing uses
a Direct2D device context, and text uses DirectWrite.

- One D3D11 device per UI thread, shared by every window. It falls back to
  WARP when there is no GPU, which is the case on CI VMs.
- Premultiplied alpha: windows can be translucent and rounded without
  layered-window tricks, and acrylic/blur/Mica backdrops show through.
- Everything is laid out in DIPs and each surface carries its monitor's DPI,
  so it is crisp at any scale.
- **Nothing renders unless something changed.** Windows are repainted on
  `WM_PAINT` after an explicit invalidate. No animation loop runs, and the
  clock timer fires once a minute. The self-test measures idle CPU, and CI
  fails at 1% or more.
- A lost GPU device makes the shell exit with `EXIT_RESTART`. The supervisor
  starts a fresh process, which is the most reliable way to rebuild every
  device object.

## State and reentrancy

All shell state lives in one `Shell` value in a thread-local. Every window
procedure borrows it for the length of one message.

Some Win32 calls made while handling a message send another message to one
of our windows synchronously (`SetWindowPos`, `DestroyWindow`,
`SetForegroundWindow`...). That nested message cannot borrow the state
again, so it gets `DefWindowProc`. This is safe because handlers never
depend on nested messages: sizes, positions and repaints are always driven
explicitly. The rare call that pumps messages (the modal move loop when
dragging the run box) is queued with `window::defer` and runs after the
borrow is released.

One nested message cannot be dropped: a `Shell_NotifyIcon` update
(`WM_COPYDATA`) that arrives while the state is borrowed. Its bytes are
copied, posted back to the taskbar as `WM_WEX_TRAYDATA`, and applied from
the message loop. The sending app is told it succeeded.

Work that would delay the first frame waits for it: once the first paint
lands, the shell posts itself `WM_WEX_LATE_INIT`. That sets up the
indicators (Core Audio, network and power notifications), broadcasts
`TaskbarCreated`, starts the app catalog scan, creates the (hidden) Start
window, installs the Win key hook and starts the startup apps.

## Start and the app catalog

- **Catalog.** A worker thread (COM STA, background priority) enumerates
  `shell:AppsFolder`, the same merged list Explorer's Start uses: Start Menu
  shortcuts of all users and the current user, plus packaged apps. Each item
  gives a display name, a parsing name (a known-folder path or an
  AppUserModelID), and for shortcuts the target path. Apps launch as
  `shell:AppsFolder\<id>`, so shortcuts keep their arguments and packaged
  apps activate normally. Icons come from `IShellItemImageFactory` at the
  display's scale, as premultiplied BGRA pixels. Results are posted to the
  controller as `WM_WEX_CATALOG`. The list and the icons are cached under
  `%LOCALAPPDATA%\wexplorer\cache`, so after the first sign-in Start is
  filled from disk at once. A fresh scan runs in the background when Start
  opens, at most once a minute.
- **Search** (`wex_core::search`) ranks in memory on the UI thread: exact,
  prefix, word-prefix, initials ("vsc"), substring and subsequence matches,
  accent and case folded, plus a boost for apps you launch often or
  recently. It also searches about 50 Settings and Control Panel pages by
  name and keyword. A query over a couple of hundred apps takes well under
  a millisecond.
- **Start window.** Created hidden after the first frame and painted once
  while hidden, so opening it is a show plus one paint. Layout, keyboard
  navigation and pin/recent state are in `wex_core::start`. Pins and
  launch counts live in `%LOCALAPPDATA%\wexplorer\start.txt`.
- **Focus.** Start closes when it loses activation, except to its own
  right-click menu. When that menu closes, Start takes the focus back unless
  the click went to another window. The taskbar never takes the focus, so a
  mouse-down on it closes Start explicitly. When the system refuses
  `SetForegroundWindow`, Start shares input state with the foreground
  thread for a moment (`AttachThreadInput`). Before launching an app, Start
  calls `AllowSetForegroundWindow` so the app comes to the front.
- **Win key.** With explorer gone nothing opens Start on the Win key. A
  low-level keyboard hook on its own thread watches for LWin/RWin pressed
  and released with nothing else in between (no other key, no click) and
  posts `WM_WEX_WINKEY`. The hook only watches; it never swallows keys.
  Ctrl+Esc arrives as `SC_TASKLIST`; a second toggle from the other source
  within 400 ms is ignored, because some systems send both for one press.
  Win+S (Start, search) and Win+X (power-user menu) are ordinary hotkeys.

## Desktop icons and context menus

- **Items** come from the shell namespace: `SHGetDesktopFolder` lists the
  merged user and public Desktop, plus the system icons (Recycle Bin, This
  PC…) that are turned on under `HideDesktopIcons\NewStartPanel`. A worker
  thread lists them, then extracts icons and thumbnails with
  `IShellItemImageFactory` in batches, skipping any whose stamp (path, size,
  date, Recycle Bin full or empty) has not changed. Change notifications
  on both Desktop folders trigger a rescan 150 ms after the last change.
- **Layout and input** are `wex_core::desktop`: a column-major grid in the
  primary monitor's work area, sort orders, saved cells, moving icons,
  arrow-key navigation, type-to-find and click/band selection rules. Icons
  are drawn on the wallpaper surface with the rest of the desktop.
- **File operations** (rename, delete, paste, new folder) use
  `IFileOperation` on a worker thread that owns its own OLE apartment, so
  Windows' progress, conflict and confirmation dialogs never block the
  shell, and undo works as in File Explorer. Copy and cut put the items'
  own shell data object on the clipboard with *Preferred DropEffect*.
- **Drag and drop**: the desktop window's `IDropTarget` hands every drag to
  the shell's own drop target for whatever is under the cursor (a folder
  or Recycle Bin icon, a program, or the Desktop folder), so the effects
  and key modifiers are Explorer's. Our own drags start with
  `SHDoDragDrop` after the current message, never while the state is
  borrowed, and icons dropped back on the desktop only move on the grid.
- **Context menus** are drawn by our menu renderer, with cascading
  submenus. For other apps' entries the shell asks the extension host
  (`wex_core::exthost`, one escaped line per message over stdin/stdout).
  The host builds the real menu with `IContextMenu` (filling lazy submenus
  such as *New* and *Send to* via `WM_INITMENUPOPUP`), sends it back as a
  tree with verbs, and later invokes the chosen entry. The shell waits at
  most `extension_timeout_ms`; after that the menu opens with the built-in
  entries and the late answer is dropped. Entries the shell does itself
  (cut, copy, paste, delete, rename, new folder) are taken over by verb.
  A host that dies is started again at once; one that crashes five times
  in a minute is left off for a while.
  A host that has not answered for 5 s is replaced on the next request.

## File manager

- **Folder windows** (`fm`, `fm_paint`) are ordinary top-level windows of
  the shell process, on its UI thread, drawn with the same renderer. Each
  has tabs; a tab owns its listing, selection, layout and history (all in
  `wex_core::files`, unit-tested). Only the rows or cells in view are laid
  out and drawn, so the cost of a frame does not depend on the folder's
  size.
- **Listing** (`folder`) runs on a worker per request, tagged with a
  generation so answers for a place the tab has left are dropped. Plain
  folders use `FindFirstFileExW` with the large-fetch flag and file types
  looked up once per extension; shell locations (This PC, Recycle Bin,
  libraries…) enumerate `IShellItem`s. The first 256 items (or what was
  read in 100 ms) are sent at once; after that a batch goes every 250 ms
  or at 65,536 items. A huge folder is therefore sorted a few times while
  it loads, and a slow drive still shows what it has read. Sorting makes
  each name's natural sort key once (`natural_key`: digit runs by value,
  case folded) and compares bytes. A refresh collects into a side buffer
  and swaps it in when complete, with the selection kept by key. A
  directory watcher relists 250 ms after changes settle.
- **Slow drives never hold up the window.** The few things the UI thread
  asks a drive itself (what a typed path is, a drive's label and free
  space) go through `wex_win::util::within`, which gives up after 300 ms:
  a place that does not answer in time opens anyway, and its listing
  reports what Windows finally says.
- **Icons and thumbnails** come from a small pool of worker threads that
  only ever work on what is visible: each frame replaces the queue with
  the items on screen. Plain folders and files of one type share one icon
  per size; executables, shortcuts and thumbnails are per item.
- **Opening folders**: every launch goes through `Shell::launch`, which
  keeps `explorer.exe` (with its `/e`, `/root`, `/select` arguments), folder
  paths and shell folders and opens them in a folder window. Another
  process can hand over a location with `wexplorer --open PATH`
  (`WM_COPYDATA` to the controller window); `--register-folders` points
  the per-user *open* verb of folders, directories and drives at that.
- **File operations** reuse the desktop's `IFileOperation` worker, with a
  progress sink that reports to the window's status bar instead of
  Windows' progress dialog. Item menus use the extension host like the
  desktop, with *open* and *explore* taken over so folders stay here.

## Settings app

- **The model** (`wex_core::settings`) lists every page, group, setting
  and link as constants: each setting names its `[section]` and key, a
  control (switch, choice, slider, text) and search keywords. Values are
  read generically by serialising the parsed config to a TOML table, so
  the window holds no per-setting code; unit tests check every key against
  the config and that every value it can write reads back. Layout (rows,
  cards, the home dashboard) is plain arithmetic in the same module.
- **Writing** edits only the setting's line in `config.toml`
  (`config::set_value`, which keeps comments and order), parses the
  result, writes it and applies it like a live reload. The file watcher's
  echo finds nothing changed.
- **The window** (`settings`, `settings_paint`) is a single top-level
  window of the UI thread, like a folder window: its own title bar, a
  DirectComposition surface, springs for hover, switches and page
  entrances, and a UIA tree with every control. Another process opens it
  with `wexplorer --settings PAGE` (`WM_COPYDATA` to the controller).

## Widgets

- **The model** (`wex_core::board`): a `Board` of items (kind, size, cell,
  options) on a grid of 110-DIP cells; `settle` moves items down out of
  each other's way and up into gaps, so any add, resize or drop leaves no
  overlaps. `Grid` maps cells to DIPs and back for snapping. Boards are
  JSON in `%APPDATA%\wexplorer\widgets-desktop.json` and
  `widgets-panel.json`; `wex_core::widgets::fitted` gives the desktop
  board as many columns as leave the icons room.
- **One host, two places** (`board::BoardHost`): the desktop window and
  the Win+W panel (`wpanel.rs`, a tool window closed when something else
  comes to the front) each own a host that paints the board, hit-tests,
  drags, and keeps the text boxes of notes and to-do lists. What the
  widgets show is one owned `BoardView` built per paint, so the hosts
  borrow nothing from the shell.
- **Data** (`wdata.rs`): a sampler thread reads the processor
  (`GetSystemTimes`), memory and the PDH counters shared with Task Manager
  (`wex_win::perf`) once a second, and runs only while a system monitor
  shows. Calendar links are fetched with WinHTTP and parsed by
  `wex_core::ics` (recurrence, exceptions, time zones); Windows' calendars
  come from `AppointmentManager` when access is allowed. Photos are listed
  and decoded on threads. Each posts `WM_WEX_WIDGETS` with what changed,
  and only those widgets' rectangles are redrawn.
- **Notes** are plain Markdown files in `%APPDATA%\wexplorer\notes`,
  written on each change; to-do lists are `- [ ]` / `- [x]` lines.

## The island

- **The model** (`wex_core::island`): a list of activities, each of a
  kind with a fixed priority (alarm, volume, notification, recording,
  microphone/camera, timer, focus, stopwatch, copy, media, power,
  device). `Island::shape` picks the form (hidden, pill, compact, split,
  expanded) and size from the leading activity and the next one;
  `dock` places it at the top, the bottom or in a free stretch of the
  taskbar; `drop_placement` says where a drag lands. Timers, the
  stopwatch and alarms are `wex_core::timers`, kept in
  `%APPDATA%\wexplorer\timers.json` (alarms in `[island] alarms`).
- **One still window** (`island.rs`): a tool window owned by the
  taskbar, sized to the largest shape the dock allows, so a morph never
  moves or resizes it; the capsule springs (`motion::Tweens`) inside
  it, and the content of the old and new shapes crossfades, clipped to
  the moving capsule. While still, the window region is cut to the
  capsule; outside its parts the hit test answers `HTTRANSPARENT`.
  Frames are drawn only while it moves or shows something live.
- **Sources:** media from the quick settings backends, volume and
  brightness from the OSD path, notifications from the toast listener,
  copies from the file operations, recording from the snipping tool,
  power from `WM_POWERBROADCAST`, Bluetooth from the radio watcher, and
  microphone and camera from a thread (`privacy.rs`) that waits on the
  consent store's registry keys.
- **Flyouts out of it:** `island_flyout` sets `from_island` to the
  island's rect; quick settings and the notification center then open
  centred under it and play `OpenMotion::Morph`, scaled about the
  island's middle from its width, and close the same way.

## Task Manager

- **Its own process** (`wex-taskmgr.exe`), so it opens when the shell is
  hung and can restart it: the supervised shell child is ended with exit
  code 1, which the supervisor restarts; a shell with no supervisor is
  ended and started again.
- **Replacing taskmgr.exe:** `HKLM\...\Image File Execution Options\taskmgr.exe`
  `Debugger` names it, so Windows starts it with taskmgr's path and
  switches as arguments (ignored, except `/startup`). Setup remembers a
  debugger that was there before and restores it on uninstall.
- **Sampler thread:** one thread reads everything each tick: processes and
  per-CPU times (`NtQuerySystemInformation` classes 5 and 8), memory
  (`GlobalMemoryStatusEx`, `GetPerformanceInfo`), PDH counters for disks,
  GPU engines and memory and processor performance, `GetIfTable2` for
  networks, DXGI for adapters, the service manager and WTS sessions. Paths,
  descriptions and users of new processes are read once and cached by
  (pid, creation time). The finished `Tick` is posted to the window
  (`WM_APP+1`); the window builds its table from it and draws.
- **The model** (`wex_core::taskmgr`): rates from two samples, grouping
  into apps/background/Windows with child processes, sort keys, natural
  ordering, search, number formatting, graph series and points, and the
  window's layout, all unit-tested.
- **The look** comes from wexplorer's config and Windows' light/dark mode;
  the wallpaper's colour is what the shell last found
  (`HKCU\Software\wexplorer\WallpaperColor`).
- **Elevation:** it runs as the user; a refused action offers *Run as
  administrator*, which starts it again with `runas` and
  `--page X --elevated-restart` and closes this one.

## Media

- **Its own process** (`wex-media.exe`), one window: a second start hands
  its files over (`WM_COPYDATA` to the window of class `WexMedia`) and
  exits. Quick Look is the same program with `--peek FILE --owner HWND`,
  a separate process and window (`WexMediaPeek`); the file manager starts
  it on Space, it posts the registered message `WexplorerPeekNav` (wParam:
  the arrow key) to its owner, and the owner sends the next file with
  `WM_COPYDATA` kind 2.
- **FFmpeg** is not linked: `ffi.rs` holds bindgen's types for the 7.1
  headers (layouts checked at compile time), and `ff.rs` fills a table of
  function pointers from `avutil-59`, `avcodec-61`, `avformat-61`,
  `swscale-8` and `swresample-5` (`LoadLibraryExW` from `ffmpeg\` beside
  the exe). A missing or wrong DLL leaves photos working through WIC and
  says why in the player.
- **The player** (`player.rs`): a decode thread demuxes and decodes video
  into BGRA frames sized to the monitor (swscale), audio into the device's
  float format (swresample) and through the WSOLA time stretcher
  (`wex_core::media::stretch`) for speed, and subtitles (text, ASS, or
  bitmaps premultiplied for Direct2D). A WASAPI thread (shared mode,
  event-driven) plays the sound and publishes the audio clock; with no
  device a wall clock takes over. A serial number advanced by every seek
  makes stale packets and frames drop out. The UI thread's loop waits with
  `MsgWaitForMultipleObjectsEx` until the next frame is due
  (`wex_core::media::sync::decide`), uploads it into a reused Direct2D
  bitmap and paints.
- **Photos** decode through WIC (EXIF orientation applied, at most 8192
  px across), animated GIFs through the player; edits are applied to a
  shrunk copy for the preview and to the full image on save, written back
  through WIC to a temporary file that replaces the original.
- **The library** (`library.rs`): a scan thread lists the music folder,
  reads only new or changed files' tags and durations with FFmpeg
  (`wex_core::media::library::Library::plan`), and saves
  `%LOCALAPPDATA%\wexplorer\music.json`; a cover thread decodes album art
  (embedded pictures, else `cover.jpg`/`folder.jpg`) on demand. Both post
  their results to the window through an inbox and `WM_APP+1`.
- **System media controls** (`smtc.rs`):
  `ISystemMediaTransportControlsInterop::GetForWindow` gives the window
  its own entry for the media keys, the lock screen and wexplorer's quick
  settings media card; the button events are posted back as `WM_APP+3`.
- **Drawing and UIA:** `paint.rs` draws each mode and records every
  control as a target (rect, hit, label, role, state, range); clicks hit
  test those targets and `access.rs` builds the UIA tree from them, so
  what is drawn and what a screen reader sees cannot drift apart.
- **Registration:** setup writes ProgIDs `wexplorer.Media.Photo/Video/Audio`,
  `OpenWithProgids` for each type, `Capabilities` and
  `RegisteredApplications` (Settings > Default apps), and imports
  `deploy\media-associations.xml` with DISM as the default for new
  accounts. Existing accounts keep their choices: Windows lets only the
  user change those.
- **Online** (`online.rs`, `net.rs`, `ytdlp.rs`): HTTP goes through
  WinHTTP with the generic agent `wexplorer` on worker threads that post
  `Event::Online` replies to the inbox. Sign-in is OAuth 2.0 with PKCE in
  the default browser and a loopback redirect (`127.0.0.1`, any port for
  Google, `43821` for Spotify, which needs a fixed one); the client IDs
  are the user's own, typed on the Accounts page. The IDs and tokens are
  saved in `%LOCALAPPDATA%\wexplorer\media-accounts.dat`, encrypted for
  the account with DPAPI (`CryptProtectData`), and refreshed when stale.
  The models (PKCE, URLs, response parsing, yt-dlp's JSON and progress
  lines, the download queue, Spotify commands) are in
  `wex_core::media::{oauth, yt, spotify}` with unit tests.
- **YouTube** is played natively, never in a web view: yt-dlp (the
  user's copy, installed from its GitHub releases into
  `%LOCALAPPDATA%\wexplorer\tools` and updated with `-U`) answers `-J`
  with the formats, `yt::pick` chooses a picture stream up to the chosen
  height and the best sound, and the player opens the two URLs as two
  FFmpeg inputs (`ff::Source`), reading from whichever is behind and
  seeking both; audio stream indexes of the second input are offset by
  `ff::EXTRA`. URLs open with `async:` read-ahead, reconnect options and an
  interrupt callback that a closing player trips. Subscriptions and
  playlists come from the YouTube Data API with the signed-in token.
- **Downloads** run yt-dlp with a progress template (`WEXP` lines) and
  `--print after_move:WEXF`, `--ffmpeg-location` pointing at the bundled
  `ffmpeg.exe` to merge or extract sound, parts kept under
  `download-parts\` until done; at most two run at once, and a paused
  job is stopped and later picks up from its part files.
- **Spotify** is a remote for Spotify Connect: the Web API lists
  playlists, the library and search, and `/me/player` commands play on a
  device the user picks (the desktop app, a phone, a speaker); the app
  polls the player every few seconds while the page is open. Spotify's
  audio itself is never decoded here.

## Surface mode and touch

- **The switch** is `[surface] mode`, resolved with the posture
  (`wex_win::access::tablet_posture`: an integrated, ready digitizer and
  `SM_CONVERTIBLESLATEMODE` = 0) into `cfg.surface.active` by
  `access::effective`, like the accessibility settings; the
  `ConvertibleSlateMode` setting change re-reads it.
- **Bigger targets** are one process-wide UI zoom
  (`wex_win::gfx::set_ui_zoom`): every surface draws at
  `dpi / 96 * zoom` (`gfx::ui_scale`), so layouts in DIPs grow uniformly.
  A change re-places the taskbars and Start and posts `WM_SIZE` to the
  folder and Settings windows.
- **The collapsible taskbar** reserves only a thin strip as its appbar;
  expanded, the window is taller than its strip and overlaps the apps.
  The foreground hook collapses it, a click or tap expands it, a timer
  collapses it again once the pointer has left.
- **Gestures** (`touch`): a finger's `WM_POINTER*` messages on folders,
  Settings, Start, the notification center, quick settings, toasts and the
  taskbar go
  to a `wex_core::touch::Recognizer` per window. Taps and long presses are
  posted back as mouse clicks, so each window keeps one input path; pans
  call a small per-surface scroll hook, and a 16 ms timer runs the glide
  and the long-press clock. Not calling `DefWindowProc` keeps Windows from
  promoting those touches to mouse input; contacts that start on a slider,
  scroll bar or column edge, and every touch on the other windows, are
  passed on and promoted as usual. `WM_POINTERACTIVATE` follows the
  window's `WM_MOUSEACTIVATE` answer.
- **Edge swipes** (`edge`): two topmost strips without content at the
  left and right edges answer `WM_NCHITTEST` with `HTCLIENT` only for
  touch and pen (`GetCurrentInputMessageSource`, else the cursor's
  position), `HTTRANSPARENT` for the mouse. Windows holds a contact that
  starts at a screen edge for the shell's edge UI (twinui) unless the
  EdgeUI policy `AllowEdgeSwipe` is 0; with no Explorer nothing ever
  gets it, so the machine install sets the policy (and the log says
  whether it is set). The swipe up is a gesture of
  the taskbar's own: its touches are handled like the other windows'
  (taps and long presses posted back as clicks), so a swipe that starts
  on a button does not also click it.
- **Tablet layout:** `start::layout_full` centres Start's parts in a
  full-screen window; new taskbar windows are maximized with
  `ShowWindowAsync` when they are sizable; the touch keyboard is
  `TabTip`'s `ITipInvocation::Toggle`, called only when
  `IFrameworkInputPane` reports it hidden.

## Window tracking

Out-of-context `SetWinEventHook` hooks watch create/destroy/show/hide, name
changes, minimize, cloak and foreground changes. The callbacks only
`PostMessage` to the controller window. The controller re-evaluates that one
window with the same rules the Windows taskbar uses
(`wex_core::taskbar::wants_button`) and updates `TaskbarModel`. Shell hook
messages add flashing (`HSHELL_FLASH`) and minimize-animation targets
(`HSHELL_GETMINRECT`). There is no polling.

Each window's app is looked up once, when it is first seen (and again when
it is shown or redrawn, since apps often set it late): the AppUserModelID
from the window's property store, else the packaged process's ID, else the
executable path. `wex_core::taskbar::build_groups` turns the windows and the
pinned apps into buttons. Windows of one app share a button, and a pinned
app's windows go into its pinned slot.

Window titles come from `GetWindowTextW`, which reads the cached caption of
other processes' windows without sending messages. Icons come from
`WM_GETICON` with `SMTO_ABORTIFHUNG` and a 100 ms cap. A hung app cannot
freeze the shell.

## Window switching

- **Keys.** In shell mode one low-level keyboard hook, on its own thread,
  feeds every key to `wex_core::keys::Router`. The router decides whether
  to pass the key, swallow it, or swallow it and replay it behind the
  unassigned VK 0xE8. The replay is for releasing Win or Alt after a
  shortcut, so Windows doesn't see Win alone (its Start) or Alt alone (the
  app's menu bar). Commands go to the controller as `WM_WEX_KEYCMD`. The
  hook does no other work, so it never comes near the hook timeout.
- **Alt+Tab.** The order is most recently used first
  (`wex_core::switcher::Mru`, fed by foreground events), then z-order for
  windows never activated. Releasing Alt before `show_delay_ms` switches
  without drawing anything. Otherwise a `WS_EX_NOACTIVATE` window shows
  cards laid out by `switcher_layout`.
- **Live previews.** Previews are DWM thumbnails (`DwmRegisterThumbnail`),
  composed by DWM over our DirectComposition surface. That surface is
  created behind the thumbnails (`CreateTargetForHwnd(topmost = false)`),
  so the cards' frames and titles are ours and the moving pictures are
  DWM's, and we never copy a pixel.
- **Task View.** Task View is a full-work-area window with the same cards
  in a grid (`grid_layout`) and a desktop strip. Dragging a card moves its
  thumbnail with the mouse; dropping it on a desktop moves the window.
- **Virtual desktops.** The public `IVirtualDesktopManager` can only tell
  where a window is and move our own windows. Switching, creating,
  removing, moving other apps' windows and pinning go through
  `IVirtualDesktopManagerInternal`, from the immersive shell's service
  provider. Its vtable differs between Windows builds while the IID stays
  the same: 24H2 adds `SwitchDesktopAndMoveForegroundView`. The layout is
  therefore picked by build number (22621–22631, 26100–26999). It is
  probed by checking that the current desktop is in the list, and turned
  off with a logged reason anywhere else.
- **Snapping.** `wex_core::snap::detect` works out which zone a window is
  in from its visible frame (DWM extended bounds), and `next` applies
  Windows' Win+arrow rules. `place_visible` sets the window rect so that
  the visible frame, not the invisible resize border, lands on the zone.
  Rects from before snapping are kept, so restoring gives back the old
  size. Win+Z opens a flyout with the six layouts in `snap::LAYOUTS`.

## Quick settings and notifications

Windows draws quick settings, the notification center, the calendar,
toast pop-ups and the volume OSD in `ShellExperienceHost.exe`, which needs
explorer.exe. wexplorer draws all of them itself.

- **Backends.** Each system backend runs on its own worker thread and posts
  `WM_WEX_QUICK` (wParam says which) when its state changes. The UI thread
  then reads a snapshot. Wi-Fi and Bluetooth go through
  `Windows.Devices.Radios`. Airplane mode goes through the radio management
  service's 🔬 `IRadioManager`. The Wi-Fi list and connecting use the
  native WLAN API (`wlanapi`), with a profile from `wex_core::wifi` for new
  networks. Brightness uses WMI (`WmiMonitorBrightness`), and DDC/CI on
  external monitors. The media card follows
  `GlobalSystemMediaTransportControlsSessionManager`. Sound outputs come
  from Core Audio; switching the default output uses the 🔬 `IPolicyConfig`
  that Windows' own sound settings use. These backends start the first
  time quick settings opens.
- **Settings without an API.** Dark mode is the two `Personalize` registry
  values plus an `ImmersiveColorSet` broadcast. Night light is a 🔬
  CloudStore blob (`wex_core::nightlight`). The night light service watches
  that blob and applies a change within a second. Projection uses
  `SetDisplayConfig` with the `SDC_TOPOLOGY_*` flags, the same call Win+P
  makes. Focus (do not disturb) is a flag of our own, kept in the state
  folder.
- **Notifications.** `UserNotificationListener` refuses apps without
  package identity, and that refusal was confirmed on the CI VM. Instead,
  wexplorer reads Windows' notification store,
  `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`. It holds
  every app's toasts with their XML. The read uses the SQLite that ships
  with Windows (`winsqlite3.dll`, loaded at run time) on a copy of the
  database and its WAL, so the notification service's locks are never
  touched. A re-read starts when the folder watch fires or when a cheap
  signature changes: the SQLite WAL-index header (its change counter moves
  on every commit) and the WAL's size, read through handles every two
  seconds. The signature is needed because NTFS reports a write to a file
  that stays open only when the directory entry is updated, which can be
  much later. Re-reads are debounced. `wex_core::toast` parses the toast XML: text, attribution,
  buttons, scenario and duration, pictures (`resolve_image` turns
  `file:///`, `ms-appx:///` and `ms-appdata:///local/` into paths through
  the package's install and LocalState folders; web pictures are not
  fetched), progress bars (a `{binding}` counts as missing) and inputs.
- **Acting on a notification.** Protocol toasts open their URI. Packaged
  apps are activated by AUMID with the toast's arguments
  (`IApplicationActivationManager`). Desktop apps that registered a COM
  activator (`CustomActivator` under `AppUserModelId\<aumid>`) get
  `INotificationActivationCallback::Activate`. Anything else starts the app
  from `shell:AppsFolder`. Dismissing a notification records its id, so it
  stays dismissed, and takes it out of Windows' history where Windows
  allows (`ToastNotificationHistory`).
- **Pop-ups** are `WS_EX_NOACTIVATE` windows stacked above the taskbar's
  end. The first store read only primes the "seen" set. After that, every
  unseen id counts as unread (shown on the clock) and pops up in shell
  mode, unless focus is on. Next to explorer, Windows shows its own. A
  pop-up's height comes from `toastpop::layout`: hero, header, logo and
  text, inline picture, progress, reply boxes and buttons. Pictures are
  decoded once when it opens. A click in a reply box makes the pop-up the
  foreground window, so it gets the keys, with a `TextBox` per input;
  sending passes the inputs as `NOTIFICATION_USER_INPUT_DATA` to the COM
  activator. A new store entry with the same app, tag and group replaces
  the pop-up in place.
- **Windows' leftovers** (`leftover.rs`). With explorer gone, Windows still
  shows some pop-ups from `ShellExperienceHost` and `ShellHost` (a "New
  notification" banner, old flyouts). A WinEvent hook on `EVENT_OBJECT_SHOW`
  hides those that `wex_core::leftovers::is_leftover` names, and a sweep
  catches any already up. One can hold the foreground even when hidden,
  which steals the keyboard, so when one comes to the front the window
  that was there before gets it back. It is on in shell mode (unless
  `hide_windows_popups` is off) and in the self-test.
- **Volume and media keys.** Windows sends `WM_APPCOMMAND` to the window in
  front, and from there it reaches shell hook windows as
  `HSHELL_APPCOMMAND`. In shell mode wexplorer handles volume (with the
  OSD) and sends media commands to the current media session. In dev mode
  it leaves them to explorer.

## Multiple monitors

Every monitor gets its own taskbar when `all_monitors` is on. The main
taskbar is `Shell.taskbar`; the others are in `Shell.bars`. A message for
another bar swaps it into `Shell.taskbar` for the length of the call
(`with_bar`), so the taskbar code has one bar to think about.
`sync_bars` adds and removes bars when monitors come and go
(`WM_DISPLAYCHANGE`), and each bar reserves its own work area.
`buttons_on` decides where a window's button shows: on every bar (`all`),
on the main bar and the bar of its monitor (`main_and_own`), or only on its
monitor's bar (`own`). A button follows its window when the window moves
to another monitor. The CI VM has one monitor, so the
self-test adds a *simulated* bar over part of it.

## Accessibility

- **UI Automation.** Each surface describes what it last drew as a
  `wex_core::a11y::Tree`: roles, names, screen rectangles, focus and state
  (invokable, toggled, expanded, a value or range, selected). It uses the
  same geometry that its hit-testing uses. `wex_win::uia` holds one generic
  provider. It answers `WM_GETOBJECT` and serves fragments, patterns
  (Invoke, Toggle, ExpandCollapse, Value, RangeValue, SelectionItem) and
  `ElementProviderFromPoint` from that tree. UIA calls a provider on its own
  threads, so each read is handed to the window's thread with a sent
  `WM_WEX_UIA_CALL`. The tree is cached for 40 ms, which covers a screen
  reader's burst of property reads. Actions (invoke, toggle, set value)
  are queued and posted as `WM_WEX_UIA`, so they run like a click would and
  never inside a UIA call. Keyboard moves raise focus events. The
  self-test reads the trees from another process, as Narrator does, and
  compares them with the trees built in-process.
- **Text boxes** have the text pattern. A node made `with_text` carries the
  text and selection (in characters). The provider's `ITextRangeProvider`
  keeps a character span and does its unit work (character, word, line,
  paragraph, document: moving, expanding, comparing, finding) in
  `wex_core::textunits`, which is tested on Linux. `Select` queues a
  `SelectText` action like any other. A `TextBox` with an `a11y` binding
  raises text-changed and selection-changed events as the user types or
  moves the caret.
- **High contrast.** It follows `SPI_GETHIGHCONTRAST`, or `high_contrast`
  in `[accessibility]`. The effective config (`wex_core::access::effective`)
  replaces the theme with the system colors (`GetSysColor`). It makes the
  taskbar opaque and drops acrylic and mica. `WM_SYSCOLORCHANGE` and
  `WM_SETTINGCHANGE` apply a change straight away.
- **Right to left.** It follows the display language's reading layout, or
  `direction`. The taskbar layout is mirrored, menus open leftwards with
  mirrored items, Start aligned "left" opens at the right, and DirectWrite
  lays text out right to left. Folder windows are drawn mirrored as a
  whole (`Surface::set_mirror`): the painter flips each frame, so the
  layout code stays left-to-right. Text, pictures, glass and text boxes go
  through `Painter::upright`, which draws them the right way round where
  the mirror puts them, and a lone arrow or chevron symbol is swapped for
  its opposite (`symbols::mirrored`). Points coming in (mouse, touch,
  drops, `WM_NCHITTEST`) are flipped back with `FolderWindow::layout_point`,
  points going out (menus, accessibility rectangles) with `screen_px` and
  `mirror_rect`, and a text box flips points inside itself back.
- **Motion.** Start, quick settings, the notification center, menus,
  toasts, the OSD and task view open with DirectComposition animations
  (offset and opacity with an ease-out cubic). They run in the compositor,
  so the UI thread is free as soon as the first frame is drawn. They are
  off when Windows' animation effects are off, in high contrast, or with
  `animations = "off"`. Alt-Tab never animates, because its live previews
  are DWM thumbnails outside the visual tree.

## Shell registration (shell mode)

- **Store apps** (Settings, the Store, Calculator, Photos…) need the
  immersive shell, which explorer.exe normally hosts: without it their
  activation fails (0x80040900) or they hang on the splash screen. Windows
  11 24H2+ ships it as its own program, `ShellAppRuntime.exe` (`apphost`).
  We start it off the UI thread before claiming the shell, and it must own
  the shell window. It also starts ApplicationFrameHost,
  StartMenuExperienceHost and friends. It is restarted if it dies (three
  times a minute at most) and stopped before explorer.exe is started as the
  fallback. If it is missing or doesn't take the shell window within 10 s,
  we claim the shell window ourselves, and Store apps can't start.
- Its Start would open on a lone Win key too. The keyboard hook holds back
  that release and replays it behind an unassigned key (0xE8), so Windows
  sees Win + key and only our Start opens.
- `SetShellWindow` and `SetProgmanWindow` point at our `Progman` desktop
  window (when there is no Store-app host), and `SetTaskmanWindow` at the
  controller. That gives us shell hook messages and `SC_TASKLIST`
  (Ctrl+Esc).
- `SPI_SETMINIMIZEDMETRICS` with `ARW_HIDE` keeps minimized windows from
  being parked as title bars at the bottom-left.
- `SPI_SETWORKAREA` reserves the taskbar's space, so maximized windows don't
  cover it.
- The taskbar's class is `Shell_TrayWnd`, which apps look for, with a
  `TrayNotifyWnd` child over the icons. Three protocols arrive there as
  `WM_COPYDATA`:
  - `dwData = 1`: `Shell_NotifyIcon`. shell32 sends a `SHELLTRAYDATA` (a
    magic number, the NIM_ command and a `NOTIFYICONDATAW` with 32-bit
    handles). `wex_core::tray` parses it and keeps the icon model. Icons are
    copied to bitmaps at once, because apps may destroy them right after
    the call. Mouse events go back to the app in its version's format (0–4),
    with `AllowSetForegroundWindow` so its menu can take focus.
  - `dwData = 0`: `SHAppBarMessage`. `wex_core::appbar` keeps the docked
    bars, answers QUERYPOS/SETPOS, and the work area of each monitor is the
    monitor minus the taskbar and the bars. Replies go back through the
    shared memory block the app passed (`SHLockShared`).
  - `dwData = 3`: `Shell_NotifyIconGetRect`.
- `TaskbarCreated` is broadcast from a worker thread once the taskbar is up,
  so running apps add their icons again.
- Startup apps (`Run`, `RunOnce`, the Startup folders, honouring
  `StartupApproved`) run once per sign-in. A volatile registry key marks the
  session, so shell restarts don't run them twice.
- `WM_SETTINGCHANGE("Environment")` rebuilds our environment from the
  registry (`CreateEnvironmentBlock`), so apps we start see new variables.

In **dev mode** (explorer running) none of that happens. The taskbar
registers as an AppBar, so explorer reserves space for it.

## The taskbar on any edge

`wex_core::config::Edge` has all four sides; `TaskbarConfig::edge_for(device)`
reads `[taskbar.edges]` (device names such as `DISPLAY2`) and falls back
to `position`. The taskbar layouts are written once for a horizontal bar
and turned for a vertical one: Start, search and the buttons run down
from the top, the tray, status icons and a stacked clock up from the
bottom. Everything placed beside the taskbar (Start, flyouts, the
notification center, toasts, menus, tooltips, the OSD, the run box) asks
for the edge of the monitor it opens on. The appbar and the work area
(shell mode) leave that edge out.

## File search

`wex_core::findex` is the index and is platform independent:

- **Index:** a node per name, with its parent's id. Every folded name sits
  in one buffer, scanned with `memchr::memmem` for the query's rarest
  term; a hit's path is built from its parents only when it is shown.
  Results rank exact and stem matches over prefixes, word starts and
  substrings, then folders, shallow paths and short names, and push down
  caches and hidden folders.
- **Records:** parses `USN_RECORD_V2` (the drive's file table and change
  journal) and `FILE_NOTIFY_INFORMATION` into changes.
- **Store:** saves and loads the index with each drive's journal id and
  position, so a restart catches up instead of listing again.
- **Proto:** one JSON line asks (`Request`), one answers (`Response`).

`wex-search.exe` runs it two ways:

- `--service` (the *WexSearch* service, LocalSystem, holding only
  SeChangeNotify, SeImpersonate and SeManageVolume) lists each fixed NTFS
  drive with `FSCTL_ENUM_USN_DATA` and follows `FSCTL_READ_USN_JOURNAL`
  every half second. It serves `\\.\pipe\wexplorer-search` (local
  clients only; SYSTEM and administrators full, authenticated users
  read/write). For each request it impersonates the client
  (`ImpersonateNamedPipeClient`) and drops each candidate the client
  cannot read the attributes of (`GetFileAttributesExW`). Counts cover only
  what the client can see.
- `--user` walks the profile (not AppData), follows
  `ReadDirectoryChangesW` and serves `wexplorer-search-<SID>`, which only
  that user and SYSTEM can open. The shell starts it when no index answers.

`wex_win::search` asks the service pipe, then the user's. It checks who
serves the pipe first: the service's process (from the service manager)
or a process of the same user. Start asks on a worker thread 120 ms after
typing stops. Folder windows show results as a `search:<scope>|<query>`
location, which `folder.rs` lists from the index.

## Measuring speed

Every surface is named (`Surface::set_label`), and `Surface::draw` times
each frame in three parts: drawing, `EndDraw` (where Direct2D does the
actual work, on the CPU under WARP) and `Present` (the wait for the
screen, which only paces frames). The thread's `wex_core::perf::Recorder`
keeps them per surface, with the first frame apart (fonts and resources
are made then), and keeps latencies: how long Start, quick settings, the
notification center, the switcher, Task View, a folder window and menus
take to show, the first frame after start, and how long a key or click
waits for the frame that answers it.

The self-test writes them all to `report.json` (`perf.measured`) and
checks them against `wex_core::perf::BUDGETS`, so CI fails when something
gets slower. The worst surface counts for the frame budgets. A window's
first frame each time it is shown is part of opening it: it is kept out
of the frame budgets and held to one of its own.

| Budget | Limit |
|---|---|
| frame time, 95th percentile | 34 ms (two refreshes at 60 Hz, 33.3 ms, rounded up); waiting for the screen counts up to one refresh, as more means the compositor missed refreshes |
| frame work (draw + EndDraw), 95th percentile | 16 ms |
| frame work, median | 8 ms |
| Start, quick settings, the switcher, menus open (median) | 50 ms |
| notification center / Task View / folder window open (median) | 60 / 80 / 120 ms |
| key or click to its frame, 95th percentile | 66 ms |
| first frame after start | 400 ms |
| a window's first frame each time it is shown (work), 95th percentile | 40 ms |
| the shell's private memory at the end of the run | 160 MB |

What keeps frames cheap:

- **Pictures are drawn at their own size.** Icons are asked for at the
  pixel size they are drawn at (window icons fall back to the program's
  larger icon when Windows only has 32 px), placed on whole pixels
  (`snap_to_pixels`) and copied pixel for pixel (`Painter::icon`); only
  sizes that do not match are resampled, with high-quality cubic
  filtering. The self-test counts both and fails if fewer than three in
  four icons are copied. The wallpaper, decoded at the screen's size, is
  copied the same way (`Painter::picture`).
- **Backdrops are drawn once.** The glass behind a panel is a rounded shape
  filled from the blurred wallpaper; one asked for twice at the same place
  and size is drawn into a picture of its own and copied after that.
- **Nothing is made twice.** The wallpaper is decoded, and the glass
  picture made, only when what they come from changed (file, its date and
  size, mode, monitors, colours); Refresh forces both.

## Crash reports and the soak test

`wex_win::crash::install` runs first in every program (shell, Task
Manager, Media). A panic hook and an unhandled-exception filter
(`SetUnhandledExceptionFilter`) both write a minidump
(`MiniDumpWriteDump`, with thread info and indirectly referenced memory)
and a JSON report (`wex_core::crash::Report`: program, version, role, time,
panic message and location or exception code and `module+offset`,
thread and a trimmed backtrace) to `%LOCALAPPDATA%\wexplorer\crashes`
(or `WEX_CRASH_DIR`), keeping the newest ten. The release profile aborts
on panic, so the hook writes before the process ends; a guard keeps a
crash inside the handler from recursing. Settings' Shell page reads the
folder each time it is laid out. `--crash-test panic|exception` crashes
on purpose, only with `WEX_CRASH_TEST=1`.

`--selftest DIR --soak MINUTES` replaces the self-test's steps with a
loop of shell actions every 1.2 s, and starts Task Manager and Media with
their own `--soak MINUTES`, which cycle their pages (Media plays the
samples when `WEX_MEDIA_SAMPLES` names them). The shell samples each
process's private bytes, handle count and GDI/USER objects
(`GetProcessMemoryInfo`, `GetProcessHandleCount`, `GetGuiResources`) about
60 times; `wex_core::soak::judge` skips a warm-up (a fifth of the run, one
to ten minutes), fits a line through the rest and fails a counter whose
fitted growth is above the larger of a fixed allowance and a share of its
starting value.

`--selftest DIR --tour` is the design tour: it checks nothing, but opens
each surface in dark and then light mode, over Liquid (or the pictures in
the folder `WEX_TOUR_WALLPAPERS` names), and saves a screenshot of each. Its own workflow builds and runs it in a few minutes, for a quick
look at the design (see [DESIGN.md](DESIGN.md)).

## Testing

- `wex-core` has unit tests for every model, layout and policy decision.
- `--selftest DIR` drives the real shell with real input (`SendInput`): it
  launches windows, clicks their buttons and the window list, opens menus
  and the volume flyout, hovers for tooltips, types in the run box and edits
  the config file. It opens Start, searches, pins and unpins from the
  right-click menu, launches from the results, browses All apps, and in
  shell mode presses the Win key and Win+X. In shell mode it also makes
  files on the desktop and selects, band-selects, renames, copies, pastes,
  deletes and drags them (onto a folder and to an empty spot), opens item
  and desktop menus with the host's entries and their submenus, makes a
  New folder, and makes the host hang and crash. Stand-in apps (`--test-client tray|appbar`, separate
  processes) use the real `Shell_NotifyIconW` and `SHAppBarMessage`. It
  also plants startup entries and changes a user environment variable. It verifies each effect with
  Win32 queries, saves screenshots and writes `report.json`.
- CI runs it on a Windows VM twice: next to explorer (dev mode) and with
  explorer killed (shell mode). It also kills the shell repeatedly to prove
  that the supervisor restarts it and then falls back to explorer.
