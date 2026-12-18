# M6 manual test plan

Window switching works fully in shell mode, where wexplorer's keyboard hook
takes the shortcuts. Next to explorer (`--dev`), Explorer keeps Alt+Tab,
Win+Tab and the Win shortcuts. CI automates the starred (★) items on every
push, in both modes; in dev mode it calls the commands the shortcuts would
send. The M1 to M5 plans still apply.

## Alt+Tab
- [ ] ★ A quick Alt+Tab goes back to the window you used before, without showing anything.
- [ ] ★ Hold Alt and press Tab: after a moment the switcher shows every window, most recently used first, with ★ live previews (video keeps playing). Minimized windows show their icon.
- [ ] ★ Tab and Shift+Tab move through the list, arrows move in the grid, and ★ releasing Alt switches to the selected window. Alt+Shift+Tab starts from the end.
- [ ] ★ Esc closes it and leaves the front window where it was. Enter switches.
- [ ] ★ Releasing Alt never opens the app's menu bar (Notepad, Paint, Office).
- [ ] Hover a card: a close button appears; click it to close that window, the list updates. Delete closes the selected window.
- [ ] Click a card to switch to it.
- [ ] ★ The switcher never takes the focus from the window behind it.
- [ ] With many windows the cards shrink and wrap so everything fits on the screen.
- [ ] Alt+Tab while Start or a menu is open closes it first.
- [ ] `alt_tab = false` under `[switcher]` gives Alt+Tab back to Windows. `show_delay_ms` sets how long Alt is held before the switcher shows.

## Task View
- [ ] ★ Win+Tab opens Task View on the monitor you are using: every window, with ★ live previews, and the desktops along the bottom. Win+Tab or Esc closes it.
- [ ] ★ Click a window to switch to it. The close button on a card closes that window.
- [ ] Arrows move the selection, Enter switches, Delete closes the selected window.
- [ ] Click a desktop to switch to it; *New desktop* adds one; the close button on a desktop removes it (its windows move to the next one).
- [ ] Drag a window onto a desktop to move it there.
- [ ] Right-click a window: *Move to* (each other desktop, or a new one), *Show this window on all desktops*, *Close*.
- [ ] Task View closes when another window comes to the front.

## Virtual desktops
- [ ] ★ Win+Ctrl+D creates a desktop and switches to it.
- [ ] ★ Win+Ctrl+Left and Win+Ctrl+Right switch between desktops.
- [ ] ★ Win+Ctrl+F4 closes the current desktop; ★ its windows move to the neighbouring one.
- [ ] ★ A window moved to another desktop leaves the taskbar of this one, and comes back when you switch.
- [ ] Desktops keep their names (set in Windows' Settings or by renaming in Windows' Task View before).
- [ ] On a build where the internal interfaces are unknown, Task View still opens without the desktop strip, and the log says why.

## Snapping
- [ ] ★ Win+Left and Win+Right snap the window to that half of the screen; again moves it to the next monitor.
- [ ] ★ From a half, Win+Up and Win+Down make it a quarter; from a quarter, the other direction makes it a half again.
- [ ] ★ Win+Up maximizes a restored window; Win+Down restores a maximized window, and minimizes a restored one; Win+Up brings it back.
- [ ] Restoring a snapped window gives it back the size it had before.
- [ ] Win+Shift+Left/Right moves the window to the same place on the next monitor.
- [ ] ★ Win+Z opens the snap layouts under the window: six layouts. Hover a zone and click it; or type the layout's number then the zone's (★ 2 then 1); or use arrows and Enter. Esc closes it.
- [ ] Snapped windows line up with the screen edges with no gap (the invisible borders of Windows 10/11 frames are accounted for).
- [ ] `snap = false` under `[switcher]` gives Win+arrows and Win+Z back to Windows.

## Speed
- [ ] ★ The switcher shows in a few milliseconds once Alt has been held for `show_delay_ms`; the log says how long it took.
- [ ] Task View opens in well under 100 ms with twenty windows.
