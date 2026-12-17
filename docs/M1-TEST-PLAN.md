# M1 manual test plan

Run this in a VM (or with `scripts\try-now.ps1` on a machine you don't mind
restarting). CI already automates the starred (★) items on every push; the
rest need eyes and hands.

## Start and recovery
- [ ] ★ `try-now.ps1`: explorer's taskbar disappears and wexplorer's appears, with your wallpaper behind it.
- [ ] ★ Kill `wexplorer.exe --shell` in Task Manager: it comes back within about a second.
- [ ] ★ Kill it four times within a minute: explorer.exe comes back.
- [ ] Right-click the taskbar → *Switch to Windows Explorer*: explorer's taskbar returns.
- [ ] Right-click the taskbar → *Restart wexplorer*: the bar blinks and comes back.
- [ ] `install-shell.ps1`, sign out, sign in: wexplorer is the shell. `uninstall-shell.ps1`, sign out, sign in: explorer is back.

## Taskbar
- [ ] ★ Open a few apps: each gets a button with the right icon and title.
- [ ] ★ Click a background app's button: it comes to the front. Click again: it minimizes. Click again: it restores.
- [ ] A title change (e.g. switching browser tabs) updates the button.
- [ ] Middle-click a button: that window closes.
- [ ] Right-click a button: Restore/Minimize/Maximize/Close work, and items are disabled when they don't apply.
- [ ] An app asking for attention (e.g. a terminal `echo ^G` while it's in the background) makes its button glow orange until you activate it.
- [ ] Open 30+ windows: buttons shrink, then a `+N` button lists the rest.
- [ ] Minimize a window: it animates into its button.
- [ ] Maximize a window: it stops at the taskbar instead of going under it.
- [ ] A fullscreen video or game covers the taskbar. Leaving fullscreen brings the taskbar back on top.
- [ ] The clock shows the right time and date, in your locale's format, and rolls over on the minute.

## Menus and run box
- [ ] ★ Right-click on the Start button (Win+X since M3) opens the power-user menu. Arrow keys, Enter, Esc and mnemonic letters work. Clicking outside closes it. (Since M3 a left click, Ctrl+Esc and Win+S open Start: see the M3 plan.)
- [ ] Clicking the launcher button while its menu is open closes the menu.
- [ ] Right-clicking the desktop opens the desktop menu. Right-clicking empty taskbar space opens the taskbar menu.
- [ ] ★ Win+R opens the run box.
  - [ ] `notepad` + Enter starts Notepad and the box closes.
  - [ ] `C:\Program Files\Windows NT\Accessories\wordpad.exe` works without quotes (if WordPad exists).
  - [ ] `https://example.com` opens the browser. `shell:startup` opens the folder.
  - [ ] `nonsense123` shows an error in red, and the box stays open.
  - [ ] Up/Down cycle history. Typing a prefix shows gray completion, and Tab/Right accept it.
  - [ ] Ctrl+A/C/X/V, Ctrl+Left/Right, Shift+arrows, Home/End and mouse drag-select behave like a normal text field.
  - [ ] Ctrl+Shift+Enter shows a UAC prompt.
  - [ ] An IME (e.g. Japanese) composes at the caret.
- [ ] Win+D minimizes everything. Win+D again restores those windows.
- [ ] Win+E opens a File Explorer window (explorer.exe as a file manager, until M5).

## Desktop and config
- [ ] ★ Change the wallpaper in Settings: the desktop updates.
- [ ] ★ Right-click the taskbar → *Edit wexplorer configuration*, then change `taskbar.height` and save: the bar resizes immediately.
- [ ] Set `position = "top"`: the bar moves to the top, and the work area and menus follow.
- [ ] Set `backdrop = "mica"` / `"blur"` / `"none"`: the look changes.
- [ ] Break the TOML (e.g. `height = `): the shell keeps working, and the Win+X menu shows the config error.
- [ ] Two monitors: the wallpaper is on both, and the taskbar is on the primary.
- [ ] Change display scaling (100% → 150%): the bar stays crisp and correctly sized.

## Session
- [ ] Win+X → Sign out / Restart / Shut down each work.
