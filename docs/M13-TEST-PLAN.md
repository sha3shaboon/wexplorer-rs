# M13 manual test plan

M13 hardens the shell and fills in what earlier milestones left out. CI
automates the starred (★) items; its results are in the `selftest-crash`,
`selftest-soak` and self-test folders of the `selftest-results` artifact,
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
- [ ] ★ The *Long soak* workflow (nightly, or run by hand with any length) passes for an hour.
- [ ] Open `soak.csv` in a spreadsheet: each counter levels off after the warm-up.
