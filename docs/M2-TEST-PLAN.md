# M2 manual test plan

Run this in a VM with wexplorer as the shell (`scripts\try-now.ps1` or
`install-shell.ps1`). The tray, AppBar host and startup apps work only when
wexplorer is the shell, not in `--dev` mode next to explorer. CI already
automates the starred (★) items on every push; the rest need eyes and hands.
The M1 plan still applies.

## Grouped taskbar buttons
- [ ] ★ Start Notepad while it is pinned: no new button appears. The pinned Notepad button gets the running dash.
- [ ] ★ Click that button: Notepad minimizes. Click again: it restores.
- [ ] ★ Start a second Notepad: still one button, now with a "2" badge.
- [ ] ★ Click the button: a list of both windows opens. Clicking one brings it to the front.
- [ ] Ctrl+click a multi-window button: the windows come to the front one after another, then wrap around.
- [ ] Shift+click, or middle-click with `middle_click = "new"`: a new window of that app opens.
- [ ] Hover a multi-window button: the tooltip shows the app name and every window title.
- [ ] Right-click a multi-window button: the menu offers the app name (new window) and *Close all N windows*.
- [ ] Store apps (Calculator, Settings) and Win32 apps with an AppUserModelID (browsers, Office) group correctly. Two different browser profiles get separate buttons.
- [ ] Pin an app by its AppUserModelID (`app_id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"`): its window lands in the pinned slot.
- [ ] `combine = "never"`: every window gets its own button again.

## Notification area
- [ ] ★ Apps that start after the shell show their tray icons on the taskbar, left of the indicators.
- [ ] ★ Apps that were running before the shell started (or before a shell restart) re-add their icons within a second (TaskbarCreated).
- [ ] ★ Left-click and right-click an icon: the app gets the click (WM_LBUTTONUP + NIN_SELECT, WM_RBUTTONUP + WM_CONTEXTMENU).
- [ ] Double-click an icon, and check real apps react as under Explorer (e.g. a tray menu opens at the cursor and takes keyboard focus).
- [ ] ★ Balloon notifications (`NIF_INFO`) appear above the icon.
- [ ] Balloons disappear after about 7 seconds. Clicking one tells the app (NIN_BALLOONUSERCLICK).
- [ ] Hovering an icon shows its tooltip. Apps that draw their own pop-up (version 4 without NIF_SHOWTIP) get NIN_POPUPOPEN/CLOSE instead.
- [ ] Many icons: the extra ones go behind a chevron (^). The chevron menu lists them by name, and choosing one clicks it.
- [ ] Icons that change (e.g. a sync client spinning) animate.
- [ ] Killing an app removes its icon at once (no ghost icons on hover).
- [ ] `show_tray = false` hides the notification area.

## Indicators
- [ ] ★ Volume and network glyphs show next to the clock. Battery appears on a laptop. A language indicator appears once you have two keyboard layouts.
- [ ] ★ Click the volume glyph: a flyout with a slider opens. ★ Esc closes it.
- [ ] In the flyout, dragging, the wheel, arrows, Home/End and Space (mute) all work. A click elsewhere closes it.
- [ ] The wheel over the volume glyph changes the volume without opening anything.
- [ ] Changing the volume with the keyboard's volume keys or another app updates the glyph.
- [ ] Right-click the volume glyph: Mute, the volume mixer and sound settings.
- [ ] Unplug the network cable or turn off Wi-Fi: the glyph changes within a second or two. A click opens network settings.
- [ ] Unplug a laptop: the battery glyph loses its charging bolt.
- [ ] Switch keyboard layout (Win+Space or Alt+Shift): the language indicator follows. Clicking it lists the layouts, and choosing one switches the app in front.

## AppBars (third-party docks and toolbars)
- [ ] ★ A docked appbar (for example a dock app or `--test-client appbar`) gets its space: maximized windows stop at its edge.
- [ ] ★ Closing it gives the space back.
- [ ] A fullscreen video makes appbars and the taskbar step back (ABN_FULLSCREENAPP).

## Startup and session
- [ ] ★ Entries in `HKCU\...\Run` and the Startup folder start. Ones turned off in Settings > Apps > Startup do not.
- [ ] `HKLM\...\Run` and the common Startup folder start at sign-in too.
- [ ] ★ `RunOnce` entries run once and are removed.
- [ ] Restarting the shell (launcher → *Restart wexplorer*, or a crash) does not start them a second time. Signing out and in does.
- [ ] `run_startup_apps = false` turns it off.
- [ ] ★ Change a user environment variable in System Properties, then start a new terminal from wexplorer: it sees the new value.
