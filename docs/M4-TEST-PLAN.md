# M4 manual test plan

Run this in a VM with wexplorer as the shell (`scripts\try-now.ps1` or
`install-shell.ps1`). Desktop icons only show in shell mode: next to
explorer (`--dev`), explorer owns the desktop. CI already automates the
starred (★) items on every push; the rest need eyes and hands. The M1 to M3
plans still apply.

## Icons
- [ ] ★ The desktop shows what is in your Desktop folder and the Public Desktop, plus ★ the Recycle Bin.
- [ ] Turn on This PC, Network, Control Panel or your user folder in *Settings > Personalization > Themes > Desktop icon settings*, then Refresh: they appear. Turning the Recycle Bin off hides it.
- [ ] ★ Icons are the ones Explorer shows: app icons for shortcuts and programs, ★ with the shortcut arrow; pictures and videos show their content.
- [ ] ★ A file added, renamed or deleted in the Desktop folder by another program shows up within a moment, without a refresh.
- [ ] ★ The Recycle Bin icon shows full or empty.
- [ ] Long names wrap to two lines with an ellipsis; the selected, focused icon shows its whole name.
- [ ] Icons are sharp at 100%, 125%, 150% and 200% scale, and on a second monitor's scale.
- [ ] More icons than fit: the rest pile up in the last cell instead of disappearing.

## Selection and keyboard
- [ ] ★ Click selects one icon; ★ Ctrl+click adds or removes; Shift+click selects a range; ★ clicking the empty desktop clears.
- [ ] ★ Dragging on the empty desktop draws a rubber band and selects what it touches. Ctrl+drag adds to the selection.
- [ ] Hovering highlights an icon.
- [ ] ★ Arrow keys move between icons (Shift extends, Ctrl moves the focus only, Ctrl+Space toggles). Home and End go to the first and last icon.
- [ ] ★ Typing a name jumps to the first icon that starts with it.
- [ ] Enter or double-click opens the selection: files in their app, folders in a File Explorer window, This PC and Recycle Bin too. Alt+Enter opens Properties.
- [ ] Ctrl+A selects everything. Esc clears the selection.

## Rename and file operations
- [ ] ★ F2 renames inline, with the name selected without its extension. ★ Enter keeps the new name; Esc cancels; clicking elsewhere keeps it.
- [ ] Renaming to a name that exists, or to an invalid name, shows Windows' own message and leaves the file alone.
- [ ] ★ Ctrl+C, then ★ Ctrl+V on the desktop makes "name - Copy". Ctrl+X fades the icon; pasting elsewhere (in File Explorer) moves it.
- [ ] Files copied in File Explorer paste onto the desktop with Ctrl+V or *Paste* in the desktop menu.
- [ ] ★ Delete sends the selection to the Recycle Bin. Shift+Delete asks, then deletes for good.
- [ ] Ctrl+Z in File Explorer undoes a desktop rename or delete (Windows keeps one undo list).
- [ ] Big copies show Windows' progress dialog; the desktop stays responsive meanwhile.

## Drag and drop
- [ ] ★ Drag a file onto a folder icon: it moves into it. Ctrl+drag copies, Alt+drag makes a shortcut, right-drag asks.
- [ ] Drag a file onto the Recycle Bin: it is recycled.
- [ ] Drag a file onto a program's icon: the program opens it.
- [ ] ★ Drag icons to an empty place: they move there and stay after a restart (`%LOCALAPPDATA%\wexplorer\desktop.txt`). With *Auto arrange* on they snap back in order.
- [ ] Drag files from File Explorer or a browser download bar onto the desktop: they are copied or moved there, with the drag image under the cursor.
- [ ] Drag desktop icons into File Explorer, an email or a chat app: they arrive as files.

## Context menus
- [ ] ★ Right-click an icon: Open, Cut, Copy, Delete, Rename, Properties and ★ other apps' entries (Open with, Send to, archivers, editors…).
- [ ] ★ Submenus (Send to, Open with, New) open on hover after a moment or with the Right key, and Left or Esc closes them.
- [ ] ★ Right-click the desktop: View (★ icon size, auto arrange, show icons), Sort by, Refresh, Paste, ★ New (★ Folder and every file type Windows offers), Display settings, Personalize, and a wexplorer submenu.
- [ ] ★ *New > Folder* makes "New folder" and starts renaming it.
- [ ] Shift+F10 or the menu key opens the menu of the focused icon.
- [ ] Properties opens the real Properties window (in the menu host process), in front.

## Extension host
- [ ] ★ Other apps' menu entries run in `wexplorer.exe --exthost`, not in the shell (Task Manager shows it as a separate process).
- [ ] ★ If the host takes longer than `extension_timeout_ms` (800 ms), the menu opens with the built-in entries only; ★ the shell never waits longer.
- [ ] ★ Kill the host in Task Manager: the next right-click starts it again and its entries are back.
- [ ] `shell_extensions = false` in the config: menus show built-in entries only and no host runs.
- [ ] A Properties or Open with dialog from the host stays open after the shell restarts; the host exits once it is closed.
