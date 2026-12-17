# M3 manual test plan

Run this in a VM with wexplorer as the shell (`scripts\try-now.ps1` or
`install-shell.ps1`). The Win key works only when wexplorer is the shell; in
`--dev` mode next to explorer, explorer keeps the Win key, Win+S and Win+X.
CI already automates the starred (★) items on every push; the rest need eyes
and hands. The M1 and M2 plans still apply.

## App catalog
- [ ] ★ Start lists installed apps: Start Menu shortcuts (all users and the current user) and Store apps (Calculator, Settings, Photos).
- [ ] ★ Apps show their own icons, sharp at your display scale.
- [ ] Sign out and back in: Start is filled at once from the cache, with no "Finding your apps…" pause.
- [ ] Install an app (or drop a shortcut into `%APPDATA%\Microsoft\Windows\Start Menu\Programs`), then open Start a minute later: the app is there.
- [ ] Uninstall an app: it leaves Start the next time Start refreshes (a minute at most).
- [ ] Shortcuts that point at missing files, uninstallers and help links do not clutter the list more than under Explorer.

## Opening and closing
- [ ] ★ Click the Start button: Start opens above the taskbar and takes the keyboard focus. Clicking the Start button again closes it.
- [ ] ★ Win key (shell mode): opens Start. ★ Win again: closes it.
- [ ] Ctrl+Esc: toggles Start too.
- [ ] Win+R, Win+E, Win+D and other Win chords do not open Start.
- [ ] Click outside Start (desktop, an app window, the taskbar): Start closes.
- [ ] ★ Esc: clears the search text, then goes back from All apps, then closes Start.
- [ ] `[start] align = "center"` puts Start in the middle of the screen; `width`, `height` and `columns` change its size and grid. Changes apply as soon as you save the config.
- [ ] With the taskbar at the top, Start opens below it.

## Pinned and recent
- [ ] ★ A new user sees default pins (File Explorer, Settings, Edge, Terminal or Command Prompt, Notepad, Calculator… whichever are installed).
- [ ] ★ Right-click an app, *Pin to Start*: it appears at the end of the grid. *Unpin from Start* removes it. ★ The change survives a shell restart (`%LOCALAPPDATA%\wexplorer\start.txt`).
- [ ] *Move to front* on a pinned app moves it to the first cell.
- [ ] Apps you launch from Start appear under *Recent*, newest first. `show_recent = false` hides the section.
- [ ] Arrow keys move through the pinned grid and then into the recent list. Enter opens the selected app.

## All apps
- [ ] ★ *All apps ›* shows every app in alphabetical order, under letter headers (with `#` for digits and symbols).
- [ ] The mouse wheel, Page Up/Page Down and the arrow keys scroll the list. The selection stays in view.
- [ ] *‹ Back* returns to the pinned view.

## Search
- [ ] ★ Typing anywhere in Start searches. ★ "notepad" puts Notepad first as *Best match*, in well under a frame.
- [ ] Initials and word starts match: "vsc" finds Visual Studio Code, "cp" finds Control Panel, "power" finds PowerShell and Power Options.
- [ ] Settings pages match by name and keyword: "wifi", "bluetooth", "display", "uninstall", "dark mode".
- [ ] Apps you launch often move up in the results.
- [ ] The last row always offers *Run "…"*: Enter on it runs the text like the Run box (`cmd`, `\\server\share`, `https://…`, `shell:startup`).
- [ ] Accented and mixed-case input matches ("café" finds "Cafe", "NOTEPAD" finds Notepad).
- [ ] An IME (Japanese, Chinese) composes in place in the search box.

## Launching
- [ ] ★ Enter or a click on an app launches it, and Start closes. The app comes to the front, not behind Start.
- [ ] Ctrl+Shift+Enter, or *Run as administrator* in the right-click menu, starts a desktop app elevated (UAC prompt). The entry is greyed out for Store apps.
- [ ] *Open file location* opens a File Explorer window with the shortcut's target selected.
- [ ] *Uninstall* opens Settings > Apps > Installed apps.
- [ ] Store apps (Calculator, Photos) and desktop apps both launch.
- [ ] A failed launch (an app whose target is gone) shows the error in the Run box.

## Footer
- [ ] The user name and initials show at the bottom left. Clicking them offers account settings, lock and sign out.
- [ ] The folder button opens File Explorer; the gear opens Settings.
- [ ] The power button offers Lock, Sign out, Restart and Shut down. Lock locks the session.

## Win+X menu
- [ ] ★ Win+X (shell mode) and ★ a right-click on the Start button open the power-user menu.
- [ ] Each entry opens the right tool: Installed apps, Power Options, Event Viewer, System, Device Manager, Network Connections, Disk Management, Computer Management, Terminal, Terminal (Admin) with a UAC prompt, Task Manager, Settings, File Explorer, Search (Start with the search box), Run.
- [ ] Lock, Sign out, Restart, Shut down and Desktop (show desktop) work.
- [ ] The wexplorer entries (edit configuration, restart, switch to Explorer) still work.

## Speed (the point of the project)
- [ ] Start opens with no visible delay, also right after sign-in.
- [ ] Typing in search never lags, also with hundreds of apps installed.
- [ ] Scrolling All apps stays smooth.
