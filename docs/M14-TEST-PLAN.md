# M14 manual test plan

M14 makes the shell faster and checks that it stays fast. CI automates the
starred (★) items. Its numbers are in `perf.measured` in each mode's
`report.json` in the `selftest-results` artifact, and each budget is a
`budget_*` check there. The CI VM has no GPU (Windows draws in software),
so a real PC should do better than every number below.

## Budgets in CI
- [ ] ★ Every surface's frames are timed (drawing, EndDraw, Present) and listed in `perf.measured.frames`, with the first frame apart.
- [ ] ★ The worst surface's 95th-percentile frame stays under 34 ms (two refreshes at 60 Hz, counting at most one refresh of waiting for the screen; the report also gives the full time), and its work (drawing and EndDraw) under 16 ms (median under 6 ms).
- [ ] ★ Medians: the switcher opens in under 20 ms; Start, quick settings, the notification center, menus and Win+V in under 25 ms; Task View and the command palette in under 40 ms; a folder window in under 60 ms; the screenshot overlay in under 100 ms. Each budget is about three times the slowest of recent CI runs.
- [ ] ★ The slowest open of any of these, the first time included, is under 150 ms (`budget_slowest_first_open`), and the first frame after a surface is shown is drawn in under 20 ms (95th percentile).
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

## Where time and memory go
- [ ] ★ Each slow frame in `slow_frames_listed` says where its drawing time went (text, text layouts, offscreen layers, picture uploads), and each slow answer to input how long ran before its frame.
- [ ] ★ `private_memory_breakdown` lists the heaps (committed and in use) and the process heap's kind, other private regions, modules' written pages, and the megabytes each picture cache and the window icons hold.
- [ ] ★ `wexplorer.exe` runs on the segment heap (its manifest asks for it), which gives freed memory back: the heaps' committed megabytes stay close to what is in use.
- [ ] Turn off *Show window contents while dragging* (System properties > Performance options), then drag a window to the top of the screen: the snap bar still opens, and shaking a window by its title bar still minimizes the others.
- [ ] ★ The first Win+. opens at once: its emoji were drawn ahead a few seconds after startup (`glyphs: N drawn ahead` in `wexplorer.log`), and later frames copy each emoji instead of drawing it again.
- [ ] Typing in, or clearing, the filter of a 100,000-file folder answers at once (the folder stays sorted; only the filter runs again).

## Speed against Explorer
- [ ] ★ `wex-bench` measures both shells from outside, the same way: it presses Win, Win+E and Alt+Tab eleven times each and looks at the screen (the work area, every other pixel of every other row) until it changes, the first frame, and then keeps still for 400 ms, the opening over. Explorer takes its turn while it is the shell, wexplorer its turn once Explorer is gone. The first press of each is reported apart (cold); the rest give medians.
- [ ] ★ It adds up each shell's private memory and working set: Explorer's `explorer.exe`, `StartMenuExperienceHost.exe`, `ShellExperienceHost.exe` and `SearchHost.exe`; wexplorer's `wexplorer.exe`. Neither search indexer is counted.
- [ ] ★ `ci/bench-compare.ps1` puts the two side by side in the job summary and in `bench/comparison.md` in the `selftest-results` artifact.
- [ ] On a real PC, run `wex-bench --shell explorer --out explorer.json` with Explorer as the shell and `wex-bench --shell wexplorer --out wexplorer.json` with wexplorer as the shell (nothing else on screen moving), then `ci\bench-compare.ps1 -Dir <folder>`.
