# M12 Task Manager manual test plan

These checks cover `wex-taskmgr.exe`, wexplorer's Task Manager. CI
automates the starred (★) items: its screenshots (`*-light.png` and
`*-dark.png`) and `report.json` are in the `selftest-taskmgr` folder of the
`selftest-results` artifact. Run them once as a standard user and once as an
administrator.

## Opening it
- [ ] ★ Installed for everyone, `taskmgr` in Run (or Win+R) opens wexplorer's Task Manager, not Windows'.
- [ ] Ctrl+Shift+Esc opens it, also with the shell hung or not running.
- [ ] Ctrl+Alt+Del > Task Manager opens it.
- [ ] The taskbar's right-click menu > *Task Manager* and Start's search for "Task Manager" open it.
- [ ] ★ Starting it again shows the window that is already open (no second window).
- [ ] `msconfig` > Startup > *Open Task Manager* opens it on *Startup apps*.
- [ ] ★ Uninstalling wexplorer puts Windows' Task Manager back (or the tool that was its debugger before, such as Process Explorer).
- [ ] It opens with no UAC prompt as a standard user and as an administrator with UAC on.

## Processes
- [ ] ★ Apps, background processes and Windows processes are in their sections; apps with windows are under *Apps*.
- [ ] ★ A browser or an app with child processes is one row with a count; the arrow (or Right/Left) shows and hides its processes.
- [ ] A hung app shows *Not responding* in red; a suspended Store app shows *Suspended*, greyed.
- [ ] CPU, memory, disk and GPU are close to Windows' own Task Manager's numbers; busy cells are shaded darker.
- [ ] ★ Each column title shows the total (CPU 12%, memory 61%...); ★ clicking it sorts (numbers busiest first), clicking again reverses.
- [ ] ★ Search by name, publisher or PID filters as you type; typing anywhere starts a search; Esc clears it.
- [ ] *Group processes by type* off (Settings): one list, no sections.

## Actions
- [ ] ★ *Run new task* runs a program, a folder, a document or a website; ★ an error stays in the dialog; *Create this task as an administrator* runs it elevated (UAC prompt).
- [ ] ★ *End task* ends an app at once; ending a Windows process (e.g. `RuntimeBroker.exe`) asks first.
- [ ] ★ *End process tree* asks first, then ends the process and everything it started.
- [ ] *Switch to* brings an app's window to the front; double-click or Enter on its row does the same.
- [ ] ★ *Set priority* shows the current one checked and changes it; ★ *Set affinity* shows each processor and saves the choice.
- [ ] *Open file location* opens its folder with the file selected; *Properties* shows the file's properties.
- [ ] *Go to details* and *Go to services* jump to the process or its services, selected.
- [ ] *Copy* puts the row's text on the clipboard.
- [ ] On `wexplorer.exe`, *Restart* restarts the shell (the taskbar comes back within seconds).
- [ ] ★ As a standard user, ending an elevated process shows a snackbar with *Run as administrator*; it reopens Task Manager elevated on the same page, without the title bar's *Run as administrator* button.

## Performance
- [ ] ★ CPU, Memory, every disk, every network adapter and every GPU are listed with a live sparkline.
- [ ] ★ CPU: the graph moves every second; *Each core* shows one graph per logical processor; speed, processes, threads, handles, up time, sockets, cores and logical processors are right.
- [ ] ★ Memory: in use, available, committed, cached and the pools, with the composition bar.
- [ ] ★ Disk: active time, response time, read and write speeds, capacity and SSD/HDD; copying a big file shows up in the transfer graph.
- [ ] Network: a download shows up in the receive line with a sensible scale.
- [ ] GPU: a video or a game shows up in the busiest engine and the engine bars; dedicated and shared memory.

## Startup apps, users, details, services
- [ ] ★ Startup apps lists the Run keys' and Startup folders' apps (yours and everyone's) with publisher and state.
- [ ] Disabling one keeps it from starting at the next sign-in, and Windows' own Task Manager shows it disabled too; enabling brings it back. One for everyone asks for an administrator.
- [ ] ★ Users lists each signed-in user with CPU and memory; *Disconnect* and *Sign out* ask first (another user's needs an administrator).
- [ ] ★ Details lists every process with PID, status, user, CPU, memory, architecture and description.
- [ ] ★ Services lists every service; *Start*, *Stop* and *Restart* work as an administrator and offer *Run as administrator* otherwise; *Open Services* opens services.msc.

## Settings, look and keyboard
- [ ] ★ Update speed, start page, always on top, group by type and the CPU graph apply at once and are saved in `[taskmgr]` of `config.toml`.
- [ ] *Paused* stops the numbers; F5 still refreshes once.
- [ ] ★ It follows Windows' apps light/dark mode and the shell's wallpaper colours; high contrast works.
- [ ] The window moves by its title bar, snaps, maximizes, and redraws crisply when dragged to a monitor with another scale.
- [ ] ★ Arrows, Page Up/Down, Home/End, Enter, Delete, the menu key, Ctrl+Tab and Ctrl+F work.
- [ ] Narrator reads the pages, the column titles and each row; ★ every page and row is in the UI Automation tree.
- [ ] It uses little CPU itself at *Normal* (under 1% on a recent PC).
