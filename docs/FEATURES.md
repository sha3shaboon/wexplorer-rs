# wexplorer, surface by surface

Every part of the shell in detail: what it does, how it behaves and where
its settings are. For the short version, see the [README](../README.md).
For keys and everyday use, see the [user guide](USER-GUIDE.md).

Every picture and clip here comes from CI. A fresh Windows VM runs
wexplorer as the real shell, with explorer.exe stopped, and records itself.
The [design tour workflow](../.github/workflows/design-tour.yml) makes them
again on every push.

## Contents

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
- [Downloads](#downloads)
- [Media](#media)
- [Menus, the run box and keys](#menus-the-run-box-and-keys)
- [Several monitors, tablets and accessibility](#several-monitors-tablets-and-accessibility)
- [Under the hood](#under-the-hood)

## The desktop and the look

![The desktop in light mode](img/readme/widgets-light.jpg)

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

## The taskbar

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
  <img src="img/readme/window-list.jpg" width="420" alt="Two Notepad windows grouped under one taskbar button, with the window list open">
</p>

| A group's pop-up | A folder stack |
|---|---|
| ![A taskbar group of four apps, its pop-up open](img/readme/group-pop-up-dark.jpg) | ![A folder stack's grid of newest files](img/readme/stack-dark.jpg) |

## Start and search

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
| ![Start in dark mode](img/readme/start-dark.jpg) | ![Start searching](img/readme/search-dark.jpg) |

## The island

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
| ![The island open on a timer](img/readme/island-open-dark.jpg) | ![A notification in the island](img/readme/island-notification-dark.jpg) | ![Quick settings grown out of the island](img/readme/island-quick-dark.jpg) |

| Pages as tabs | Pages as a deck | Pages on a rail |
|---|---|---|
| ![The island's Day page, with tabs](img/readme/island-hub-dark.jpg) | ![The Prayer times page as a deck of cards](img/readme/island-hub-deck-dark.jpg) | ![The System page beside a rail of page icons](img/readme/island-hub-rail-dark.jpg) |

| Files dragged to the island: four drops | The fan |
|---|---|
| ![Keep, Share, Path · Move and Tools](img/readme/island-drop-dark.jpg) | ![Capsules fanned out under the island](img/readme/island-drop-fan-dark.jpg) |

## Widgets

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

![Editing widgets: dragging one on the grid](img/readme/widgets-edit.jpg)

## Quick settings

<p align="center">
  <img src="img/readme/clip-quick-settings.webp" width="520" alt="Quick settings opening, its sound page, and back">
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
| ![Quick settings in dark mode](img/readme/quick-settings-dark.jpg) | ![Quick settings in light mode](img/readme/quick-settings-light.jpg) |

## Notifications and the calendar

<p align="center">
  <img src="img/readme/clip-notifications.webp" width="520" alt="A toast slides in, then the notification centre opens over the calendar">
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
| ![The notification centre and the calendar](img/readme/notifications-dark.jpg) | ![A toast with a picture, a progress bar and a reply box](img/readme/toast-reply.jpg) |

## The command palette

**Alt+Space** opens one box for everything:

- Apps, windows, files, Settings pages and shell commands.
- A **calculator** (`2+3*4`), and **timers and alarms**.
- Prefixes: `>` runs a command, `?` searches the web, `@` lists your open
  windows and `/` searches files.

| Results | The calculator |
|---|---|
| ![The palette in dark mode](img/readme/palette-dark.jpg) | ![The palette calculating 2+3*4](img/readme/palette-calc.jpg) |

## Clipboard, emoji and screen tools

| Emoji and symbols (Win+.) | Screenshot (Win+Shift+S) | Colour picker (Win+Shift+C) |
|---|---|---|
| ![The emoji panel searching for "grinning face"](img/readme/emoji.jpg) | ![The screenshot bar: area, window, screen and recording](img/readme/screenshot.jpg) | ![The colour picker's magnifier](img/readme/color-picker.jpg) |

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

## Files

| Cards view | Details view |
|---|---|
| ![Files in the Cards view, with previews](img/readme/files-cards-dark.jpg) | ![Files in the details view](img/readme/files-details-dark.jpg) |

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
| ![The copy progress card with its speed graph](img/readme/copy-progress.jpg) | ![The name conflict dialog](img/readme/conflict.jpg) | ![The Properties sheet](img/readme/properties.jpg) |

![A folder of 100,000 files with one selected and the preview pane](img/readme/huge-folder.jpg)

## Window switching, snapping and tiling

| Alt+Tab | Task View (Win+Tab) |
|---|---|
| ![Alt+Tab with live previews](img/readme/alt-tab.jpg) | ![Task View with the desktop strip](img/readme/task-view-dark.jpg) |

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
| ![The snap layouts flyout](img/readme/snap-layouts.jpg) | ![Snap assist offering the other windows](img/readme/snap-assist.jpg) |

**Tiling**, for keyboard people: Win+Shift+E turns on an i3-style tiling
window manager for every desktop and monitor, with i3's keys and Win as
`$mod`. Choose between i3's manual splits (with tabs and stacks),
scrolling columns, main and stack, and a spiral. Workspaces are your
virtual desktops, and dialogs float. There are gaps and a focus outline,
and windows slide into place. Drag a window onto another to swap them,
or drag the edge between two to resize. Turn it off and every window
goes back where it was. See the [keys](USER-GUIDE.md#tiling).

![Files and Settings tiled side by side, with an outline round the focused window](img/readme/show-tiling.jpg)

## Settings

![wexplorer's Settings app on the Personalization page, in dark mode](img/readme/settings-dark.jpg)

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

## Task Manager

| Processes | Performance |
|---|---|
| ![Task Manager's Processes page in dark mode](img/readme/taskmgr-processes.jpg) | ![Task Manager's Performance page](img/readme/taskmgr-performance.jpg) |

`wex-taskmgr.exe` replaces taskmgr.exe everywhere: Ctrl+Shift+Esc,
Ctrl+Alt+Del and Run.

- **Processes** are grouped by app, with search, *End task* and *Run new
  task*.
- **Performance** has graphs for the CPU (overall or each core), memory,
  each disk, network and GPU.
- **Startup apps, users, details and services.**
- It opens without UAC, and offers *Run as administrator* when an action
  needs it.

## Downloads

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

## Media

| Music library | Video with subtitles | Photo editor |
|---|---|---|
| ![The music library's albums](img/readme/media-albums.jpg) | ![A video playing with subtitles](img/readme/media-video.jpg) | ![The photo editor's adjustments](img/readme/media-photo.jpg) |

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

## Menus, the run box and keys

| Win+X | A desktop context menu |
|---|---|
| ![The Win+X power menu](img/readme/win-x.jpg) | ![A context menu with 7-Zip's submenu, from the menu host](img/readme/context-menu.jpg) |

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

## Several monitors, tablets and accessibility

| Surface mode | High contrast | Right to left |
|---|---|---|
| ![Surface mode: Start full screen, opened by a swipe up](img/readme/surface.jpg) | ![High contrast: system colours everywhere](img/readme/high-contrast.jpg) | ![A folder window mirrored right to left](img/readme/right-to-left.jpg) |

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

## Under the hood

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
