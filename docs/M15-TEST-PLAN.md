# M15 manual test plan

M15 replaces the everyday tools around Files: clipboard history and the
emoji panel, the screenshot and screen-recording tool, archives as
folders, the Properties sheet and the paste conflict dialog. CI automates
the starred (★) items: they are checks in `report.json` in the
`selftest-results` artifact, and the screenshots `98-` to `9f-` show each
tool as the test left it.

## Clipboard history and emoji (Win+V, Win+.)
- [ ] ★ Win+. (or Win+;) opens the emoji panel at the caret; typing searches, Enter types the emoji into the window that had focus, and the panel closes.
- [ ] ★ Win+V opens clipboard history (Windows' own history; turn it on in the panel when it is off). The item just copied is first; Enter pastes it.
- [ ] Pin an item: it stays at the top, also after a restart (the panel keeps its own pins). Removing an item and *Clear all* act on Windows' own history too.
- [ ] The Symbols and Kaomoji tabs type what is chosen; skin tones apply to emoji that have them.

## Screenshots (Win+Shift+S, Print Screen)
- [ ] ★ Win+Shift+S freezes the screen and opens the overlay in under 150 ms (`budget_screenshot_overlay_opens`).
- [ ] Drag a rectangle, or press Tab for a window (click one) or the whole screen (Enter): the overlay closes.
- [ ] ★ The capture is on the clipboard (pastes into Paint and Word) and a toast shows it; the toast's *Save* puts it in Pictures\Screenshots (or the folder set in Settings) and *Show in folder* selects it.
- [ ] Print Screen does the same when it is set to (Settings → Capture); Esc or a right-click leaves without a capture.
- [ ] On two monitors with different scaling, the overlay covers both and a rectangle across them is captured whole.

## Screen recording (Win+Shift+R)
- [ ] ★ Win+Shift+R opens the overlay in its video mode; a rectangle starts recording and a small pill shows the time (it is not in the video).
- [ ] ★ The pill's stop button (or Win+Shift+R again) saves an MP4 in Videos\Screen Recordings, playable in Media and other players, with the pointer in it. A toast opens it or shows it in its folder.
- [ ] Record for a few minutes while moving windows: the video keeps time and does not stutter.

## Archives in Files
- [ ] ★ Open a .zip, .7z, .tar, .tar.gz/.tgz, .tar.xz or .tar.bz2 in Files: it opens as a folder (read-only), with sizes, dates and icons; folders in it open too.
- [ ] ★ Copy a file out of an archive and paste it into a folder: it arrives whole. Opening a file in an archive opens a copy (taken out to a temporary folder).
- [ ] ★ *Extract all* makes a folder named after the archive beside it ("name (2)" when the name is taken) and opens it; *Extract here* on chosen items puts them beside the archive.
- [ ] ★ *Compress to → ZIP file / 7z file* on files and folders makes the archive beside them and selects it.
- [ ] The progress card shows how far an extract or compress is, and *Cancel* stops it without leaving half a file.
- [ ] An archive whose names would escape its folder (`../`, drive letters) only extracts what is safe and says so.
- [ ] Inside an archive New, Cut, Delete, Rename and Paste are hidden, drag and drop is refused, and the address bar takes a path inside an archive.

## Properties
- [ ] ★ Properties (Alt+Enter, or the menu) on a folder opens the sheet; its size and the numbers of files and folders are counted while it is open and match Windows' own count.
- [ ] ★ On a file: its type, the app that opens it, its dates, owner and your access. *Hashes* works out SHA-256 and CRC-32; clicking one copies it.
- [ ] ★ The Read-only and Hidden chips apply at once.
- [ ] On a drive: its file system, how full it is (a bar), used, free and capacity.
- [ ] On several items: "3 items", all of one type or several, their total size.
- [ ] *More…* opens Windows' own Properties with every tab (Security, Previous versions, Details).
- [ ] Shell places (Recycle Bin, This PC, Control Panel) open Windows' own Properties.

## Paste conflicts
- [ ] ★ Pasting items whose names are taken shows one dialog with each pair side by side: a preview, the size and date, and which is newer.
- [ ] ★ *Keep both* gives the pasted one a new name (Windows chooses it: "name - Copy"); *Skip* leaves those out and pastes the rest; *Replace* puts the pasted ones in place.
- [ ] *Cancel* (or Esc) pastes nothing. Pasting into the folder the items came from still makes "name - Copy" without asking.
- [ ] The same dialog asks for pastes on the desktop.
