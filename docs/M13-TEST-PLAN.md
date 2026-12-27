# M13 manual test plan

M13 hardens the shell and fills in what earlier milestones left out. CI
automates the starred (★) items; its results are in the `selftest-crash`,
`selftest-soak`, `selftest-search` and self-test folders of the `selftest-results` artifact,
and the nightly *Long soak* workflow's in `soak-results`.

## Crash reports
- [ ] ★ `wexplorer.exe --crash-test panic` with `WEX_CRASH_TEST=1` set leaves `wexplorer-<time>-<pid>.json` and `.dmp` in `%LOCALAPPDATA%\wexplorer\crashes`; so do `exception`, and the same for `wex-taskmgr.exe` and `wex-media.exe`.
- [ ] ★ Without `WEX_CRASH_TEST=1`, `--crash-test` does nothing (exit code 3, no files).
- [ ] ★ The report names the program, its version, the panic message and where it happened, or the exception (e.g. "Access violation") and the module and offset.
- [ ] The dump opens in WinDbg or Visual Studio, with the crashing thread's stack (load the matching PDBs from the build).
- [ ] After more than ten crashes only the newest ten reports (each with its dump) are kept.
- [ ] Settings → Shell shows a *Crash reports* card: "No crashes so far" with a tick, or how many and when the last was, with the last three listed.
- [ ] *Open folder* opens the crashes folder in a folder window; *Copy details* puts the last report as text on the clipboard; *Clear* empties the folder and the card.
- [ ] The card's buttons are reachable with Tab and with Narrator.
- [ ] When the running shell crashes (supervised), the supervisor restarts it and the crash shows on the card.

## Soak test
- [ ] ★ `wexplorer.exe --selftest DIR --soak 4` (CI, as the shell) goes round Start and its search, quick settings, the notification center, Alt-Tab, Task View, a folder window and Settings, with Task Manager and Media cycling their own pages, and writes `soak.csv`, `soak.txt` and `report.json`.
- [ ] ★ No process's private memory, handles, GDI or USER objects climb beyond their allowance after the warm-up; no crash reports are left; Task Manager and Media finish with exit code 0.
- [ ] ★ The *Long soak* workflow (nightly, or run by hand with any length) passes for two hours (one hour before M25).
- [ ] Open `soak.csv` in a spreadsheet: each counter levels off after the warm-up.

## The taskbar on any edge
- [ ] ★ With `position = "left"`, `"right"` and `"top"` the taskbar sits on that edge; Start, search and the app buttons run from the top (or left) and the tray and clock from the bottom (or right).
- [ ] ★ The work area leaves the taskbar out (shell mode): maximized windows stop at its edge.
- [ ] ★ Start, quick settings, the notification center and the taskbar's right-click menu open beside it, on the desktop's side.
- [ ] ★ `[taskbar.edges]` puts another monitor's taskbar on its own edge.
- [ ] ★ Settings → Taskbar → *Edges* lists each monitor and writes its edge to the config.
- [ ] The islands and dock styles look right down a side, in light and dark.
- [ ] Toasts, tooltips, the volume pop-up and the run box sit beside a side or top taskbar.
- [ ] In surface mode, swiping in from the taskbar's edge still opens it when collapsed.
- [ ] Dragging an app onto a side taskbar pins it in the right place.

## Instant file search
- [ ] ★ `wex-search.exe --user` indexes the profile; a file made, renamed or deleted there shows up (or goes) within a few seconds.
- [ ] ★ Setup (everyone) installs the *wexplorer Search* service (WexSearch), running as LocalSystem and starting automatically; an update keeps it running; uninstalling removes it and its index.
- [ ] ★ The service lists every fixed NTFS drive (more than 100,000 names on C:) and follows changes within a second or two.
- [ ] ★ Searches answer in under 150 ms (the median).
- [ ] ★ A standard account sees its own files and public ones, never a file it cannot open, and nothing in the answer hints that such a file exists.
- [ ] ★ Start shows matching files and folders under *Files* as you type; clicking a folder opens it.
- [ ] ★ A folder window's search box lists matches from every folder below after a short pause; Back returns to the folder.
- [ ] `ext:pdf`, `*.pdf`, `"two words"`, `folder:` and `file:` narrow the results as described.
- [ ] Turning off *Start → Files in search* leaves only apps and settings in Start; turning off *Files → Instant search* makes the box filter this folder only.
- [ ] After a restart the service loads its saved index and catches up on changes made while it was stopped, without listing the drive again.
- [ ] A fixed NTFS drive added later (a new partition or VHD) is indexed within a minute; removable drives are left out.
- [ ] Task Manager shows the service using little memory and no CPU while idle.

## Notifications
- [ ] ★ A toast with a hero picture, a round app logo and an inline picture shows all three (try a messaging app, or the PowerShell toast in `selftest_m13d.rs`).
- [ ] ★ A toast with a progress bar shows its title, status and value; an app updating the progress changes the bar in place, without a new pop-up.
- [ ] ★ A reply box takes typing after a click; Enter or the send button sends it, and the app receives the text (a desktop app with a COM activator, such as a chat app).
- [ ] A choice list in a toast picks a value, and the chosen value is sent with the button.
- [ ] Esc in a focused reply box closes the pop-up; clicking elsewhere gives the keyboard back to the app in front.
- [ ] ★ In shell mode no Windows "New notification" banner or old flyout shows up; turning off *Hide Windows' pop-ups* lets them show again.

## Screen readers and right to left
- [ ] ★ With Narrator on, Start's search box, a folder window's address and search boxes, the run box and Settings' search read their text, and reading by character, word and line works as you move the caret.
- [ ] ★ Narrator announces typed characters and selections in those boxes; NVDA does too.
- [ ] ★ With `direction = "rtl"` (or a right-to-left display language) a folder window is mirrored: the navigation pane on the right, window buttons on the left, Back pointing right, columns from the right. Text and thumbnails are not mirrored.
- [ ] ★ Clicking, right-clicking, dragging files and scrolling all act on what is under the pointer in the mirrored window, and menus open at the pointer.
- [ ] Typing, selecting with the mouse and the caret in the address and search boxes behave as in a left-to-right window.
- [ ] Switching the direction in Settings while a folder window is open mirrors it at once.
