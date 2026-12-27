# M21 manual test plan

M21 adds utilities:

- A **screen ruler**, and a **history panel** for the colour picker.
- **Workspaces:** your open apps and where their windows are, saved under
  a name and put back.
- **Keep awake:** the PC (and if you like, the screen) doesn't sleep.
- **File tools** in Files: batch rename, picture resize, what's using a
  file, and finding duplicates.

CI automates the starred (★) items. Each one is a check in `report.json`
in the `selftest-results` artifact, and the `m21-` screenshots show each
one as the test left it. The design tour adds four shots: `tour-*-ruler`,
`tour-*-colors`, `tour-*-keep-awake` and `tour-*-rename`.

## Screen ruler
- [ ] Win+Shift+M (with Settings › Shell › Tool shortcuts on) or the
  palette's "Measure the screen" freezes the screen under a ruler.
- [ ] ★ The default mode, Spacing, measures from the pointer out to the
  nearest edges, left to right and top to bottom, in pixels
  (`ruler_measures`).
- [ ] Horizontal and Vertical measure one direction only. Bounds measures
  the box you drag. Tab or 1–4 switch modes, and so does the bar at the
  top.
- [ ] The lines snap to edges in the picture, such as a button's border
  or a window's side.
- [ ] A click or Enter copies the reading ("320 × 48"), and a hint says
  so. Esc or right-click closes the ruler.

## Colour picker history
- [ ] Win+Shift+C opens the picker. A click copies the colour in the
  format chosen in Settings › Shell › Colour format (HEX, RGB or HSL).
- [ ] ★ The picked colours are kept, newest first, in a panel at the top
  of the screen, and saved to `colors.json` (`color_history_panel`).
- [ ] Clicking a swatch shows that colour in all three formats. A click
  on a format copies it, and the HEX/RGB/HSL switch changes the format.
- [ ] The magnifier hides while the pointer is over the panel.

## Workspaces
- [ ] Taskbar right-click › Workspaces › Save the open windows saves a
  workspace (named "Workspace 1", "Workspace 2" and so on). So do the
  palette ("save workspace Coding") and Start's account menu.
- [ ] ★ It records each window's app, monitor, place, size and whether
  it is maximised or minimised (`workspace_saved`). Files windows keep
  their folder.
- [ ] ★ Opening the workspace moves the windows that are running back
  into place (`workspace_moves_back`).
- [ ] ★ Apps that aren't running are started and placed as their
  windows appear (`workspace_launches`). Files folders open again.
- [ ] On a different set of monitors, each window goes to the monitor
  with the same name, or else the primary. It is scaled to that
  monitor's work area and kept inside it.
- [ ] Workspaces › Delete › (a name) removes it. The palette finds
  workspaces by name, and "workspaces" lists them all.

## Keep awake
- [ ] Quick settings has a Keep awake tile. A click turns it on until
  you turn it off, and another click turns it off. The chevron offers
  30 minutes, 1 hour, 2 hours, three "until" times, and "Keep the screen
  on too".
- [ ] ★ While it is on, the PC doesn't go to sleep. The island shows a
  coffee activity with the time left, and the setting survives a
  restart of the shell (`keep_awake_on`).
- [ ] ★ The open island's buttons add half an hour or turn it off
  (`keep_awake_island`).
- [ ] With "Keep the screen on too" (also in Settings › Shell), the
  display doesn't turn off either.
- [ ] When the time runs out it turns off by itself, with a short note.
- [ ] The palette: "keep awake", "awake 2h", "keep awake until 5:30pm".

## Batch rename
- [ ] In Files, select several items and press F2, or use right-click ›
  Tools › Rename.
- [ ] ★ Every new name is shown as you type (`rename_preview`).
- [ ] Find can be plain text or a regex (with groups such as `$1`), case
  sensitive or not, every match or the first. Rename works on the name,
  the extension or the whole name, and can change the case.
- [ ] Tokens: `{name}` the old name, `{n}` a counter (`{n:3}` pads it to
  three digits), `{date}` the modified date, `{ext}` the extension.
- [ ] Names that would clash, or that Windows won't accept, are shown in
  red and stop the rename until fixed.
- [ ] ★ Rename applies every name, even when names swap places
  (`rename_applies`).
- [ ] ★ Ctrl+Z in Files, or the background menu's Undo the rename, puts
  the old names back (`rename_undo`).

## Resize pictures
- [ ] Right-click pictures › Tools › Resize pictures.
- [ ] ★ Each picture's size is read and the new size shown
  (`resize_reads_sizes`).
- [ ] Sizes: Small, Medium, Large or Phone. Fit inside, fill and crop,
  or stretch. Same format, JPEG or PNG. "Only make them smaller" leaves
  small pictures alone.
- [ ] ★ By default a copy is made beside each picture, such as
  "beach (Medium).jpg" (`resize_writes_copy`). "Replace the originals"
  writes over them instead.
- [ ] A format Windows can't write (WebP, HEIC) is saved as PNG.

## What's using this
- [ ] Right-click a file › Tools › What's using this?
- [ ] ★ The programs holding the file are listed by name, kind and
  process number (`holders_listed`).
- [ ] Ask them to close asks those apps to close, as at sign-out. Nothing
  is forced, and wexplorer itself is never asked. Look again lists them
  again.

## Find duplicates
- [ ] Right-click folders › Tools › Find duplicates, or the background
  menu's Find duplicates here.
- [ ] ★ Files are compared by size, then by content (SHA-256). Each set of
  copies is listed with all but the oldest marked (`duplicates_found`).
- [ ] The tick boxes change which copies go. The subtitle says how much
  space would be freed.
- [ ] ★ Delete sends the marked copies to the Recycle Bin
  (`duplicates_deleted`).
