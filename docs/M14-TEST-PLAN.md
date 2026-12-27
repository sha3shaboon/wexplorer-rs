# M14 manual test plan

M14 makes the shell faster and checks that it stays fast. CI automates the
starred (★) items. Its numbers are in `perf.measured` in each mode's
`report.json` in the `selftest-results` artifact, and each budget is a
`budget_*` check there. The CI VM has no GPU (Windows draws in software),
so a real PC should do better than every number below.

## Budgets in CI
- [ ] ★ Every surface's frames are timed (drawing, EndDraw, Present) and listed in `perf.measured.frames`, with the first frame apart.
- [ ] ★ The worst surface's 95th-percentile frame stays under 34 ms (two refreshes at 60 Hz, counting at most one refresh of waiting for the screen; the report also gives the full time), and its work (drawing and EndDraw) under 16 ms (median under 8 ms).
- [ ] ★ Start, quick settings, the switcher and menus open in under 50 ms; the notification center in under 60 ms; Task View in under 80 ms; a folder window in under 120 ms.
- [ ] ★ A key or click is answered on screen within 66 ms (95th percentile).
- [ ] ★ The first frame is on screen within 400 ms of start, and the shell's private memory is under 160 MB at the end of the run.
- [ ] ★ With nothing happening, the shell uses under 1% CPU. When it does not, the check names the surfaces that drew.

## Smooth frames
- [ ] Hover over the taskbar's islands and open and close Start, quick settings and the notification center repeatedly: the animations do not stutter.
- [ ] With a picture wallpaper, the desktop's widgets animate as smoothly as with a plain colour.
- [ ] Drag a quick settings slider: the panel follows the pointer without lag.

## Crisp icons
- [ ] ★ At least three in four icons are copied pixel for pixel (`icons_drawn_pixel_for_pixel`, which lists the sizes that were resampled).
- [ ] At 125% and 150% display scaling, app icons in Start (pinned and All apps), on the taskbar, on the desktop, in the switcher, Task View and folder windows are sharp, with no soft or doubled edges.
- [ ] An app that only gives Windows a 32 px window icon (an older program) shows its larger program icon on the taskbar.

## Startup, memory and wasted work
- [ ] ★ Opening and closing folder windows and Settings does not decode the wallpaper or make the glass again (`wexplorer.log` has no new "wallpaper … decoded" or "glass picture … made" lines).
- [ ] Changing the wallpaper, its fit, the colours or the monitors still updates the desktop and the glass; *Refresh* on the desktop reloads both.
- [ ] Sign in with wexplorer as the shell: the taskbar and desktop show at once, and the app list in Start is filled a moment later.

## Huge folders and slow drives
- [ ] ★ A folder of 100,000 files lists in under 5 seconds (the first items after under a second), and no batch holds up the window for 100 ms (`folder_batches_never_block`).
- [ ] ★ Typing a network path that does not exist (`\\no-such-host\share`) answers within a second; the folder then says the path was not found.
- [ ] Sort a 100,000-file folder by name, type, size and date: each takes a moment at most, and the window keeps answering.
- [ ] Open a folder on a slow drive (a USB stick, a network share): what has been read shows while the rest arrives, and the window can be moved and closed meanwhile.
- [ ] With a mapped network drive whose server is gone, This PC and the address bar never freeze the shell.
