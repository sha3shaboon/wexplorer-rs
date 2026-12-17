# M5 manual test plan

Folder windows work in both modes: as the shell, and next to explorer
(`--dev`). CI already automates the starred (★) items on every push, in
both modes, on a generated folder of 20,000 files; the rest need eyes and
hands. The M1 to M4 plans still apply.

## Opening folders
- [ ] ★ Win+E, *File Explorer* in Start and the Win+X menu, and double-clicking a folder on the desktop open a wexplorer folder window (Win+E only in shell mode: explorer owns it otherwise).
- [ ] ★ `explorer.exe C:\Windows`, `explorer /select,C:\Windows\notepad.exe` (selects it) and `shell:Downloads` in the Run box open here too. Typing a folder path in the Run box does the same.
- [ ] This PC and the Recycle Bin on the desktop open here; Control Panel still opens Windows' own window.
- [ ] ★ `wexplorer --open PATH` from a command prompt opens PATH in the running shell, in front.
- [ ] `wexplorer --register-folders`, then *Show in folder* in a browser's downloads or *Open file location* in another app: the folder opens here. `wexplorer --unregister-folders` gives it back to Windows.
- [ ] `open_folders = false` under `[files]` in the config: folders open in explorer.exe again.

## Listing and views
- [ ] ★ A folder of 20,000 files lists in well under a second, and the first items show at once (CI measures both).
- [ ] ★ Icons appear for what is on screen first; scrolling fast never stutters (★ CI draws 40 pages of a 20,000-file folder).
- [ ] ★ Details, Tiles, Medium, Large and Extra large icons (View button, the background menu, Ctrl+mouse wheel). Large and Extra large show picture thumbnails.
- [ ] Details: click a column header to sort (again to reverse), drag a divider to resize, right-click the header to choose columns. Folders stay first.
- [ ] Hidden files show faded only with *View > Hidden items*. *File name extensions* toggles extensions, like Explorer's setting.
- [ ] A file created, renamed or deleted by another program appears within a moment, keeping the selection and the scroll position.
- [ ] An empty folder says so; a folder you may not open shows the error instead of items.
- [ ] Network shares (`\\server\share`) and This PC list; Recycle Bin lists what is in it.

## Navigation
- [ ] ★ Double-click or Enter opens a folder here; Ctrl+Enter or middle-click opens it in a new tab.
- [ ] ★ Back (Alt+Left, Backspace, mouse button 4), Forward (Alt+Right, button 5), ★ Up (Alt+Up, which selects the folder you came from).
- [ ] Back and Forward return to the same scroll position and focused item.
- [ ] The address bar shows breadcrumbs; click one to go there. When the path is too long, the first ones fold into a « button.
- [ ] Click the empty part of the address bar, Ctrl+L or Alt+D: edit the path. Enter goes there (paths, `shell:` names, `%VARS%`, `..`); a file opens in its app; a URL opens in the browser; a command such as `cmd` runs.
- [ ] The navigation pane: Home, Desktop, Downloads, Documents, Pictures, Music, Videos, This PC, each drive and the Recycle Bin. The current place is highlighted.

## Tabs and windows
- [ ] ★ Ctrl+T opens a tab; ★ Ctrl+W closes it (the last one closes the window). Ctrl+Tab and Ctrl+Shift+Tab cycle; Ctrl+1…9 pick one.
- [ ] Drag a tab along the strip to reorder it. Middle-click a tab closes it. Double-click the empty strip opens a tab.
- [ ] Ctrl+N opens a new window at the same place. Each window has its own taskbar button, with the folder's name.
- [ ] Windows are sharp at 100%, 125%, 150% and 200%, and when dragged to a monitor with another scale.

## Selection, search and keyboard
- [ ] ★ Click selects; Ctrl+click toggles; Shift+click selects a range; drag on the background draws a rubber band (it scrolls when you reach the edge).
- [ ] ★ Arrow keys, Page Up/Down, Home, End; Shift extends, Ctrl moves the focus only, Ctrl+Space toggles.
- [ ] ★ Typing a name jumps to it.
- [ ] ★ Ctrl+E or Ctrl+F: search this folder as you type (words, or wildcards such as `*.png`); ★ Esc clears it.
- [ ] Ctrl+A, Esc clears the selection. The status bar shows the item count, how many are selected and their size.

## File operations
- [ ] ★ F2 renames inline; Enter keeps it, Esc cancels. Invalid names are refused with a message in the status bar.
- [ ] ★ Ctrl+Shift+N or *New folder* makes "New folder" and ★ starts renaming it.
- [ ] ★ Delete recycles; Shift+Delete deletes for good after asking.
- [ ] Ctrl+C / Ctrl+X / Ctrl+V copy, cut (faded) and paste, also between wexplorer, the desktop and Explorer. Ctrl+Shift+C copies the path.
- [ ] Big copies show their progress in the status bar instead of a dialog; the window stays responsive. Conflicts still ask (Windows' dialog).
- [ ] Drag items to another folder, a tab, the navigation pane, the desktop or another app; drop files from other apps into the window.

## Preview and menus
- [ ] ★ Alt+P shows the preview pane: ★ text files show their first lines, pictures show the picture, other files their icon and details.
- [ ] ★ Right-click an item: Open, Open in new tab/window, Cut, Copy, Copy as path, Delete, Rename, Properties, and other apps' entries (from the menu host, as on the desktop).
- [ ] Right-click the background: View, Sort by, Refresh, Paste, New (every file type), Open in Terminal, Select all, Properties.
