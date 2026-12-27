# M20 manual test plan

M20 adds three tools to the taskbar:

- **Live meters** beside the tray.
- **Taskbar groups:** several pinned apps behind one button.
- **Folder stacks:** a pinned folder that pops up its newest files.

CI automates the starred (★) items. Each one is a check in `report.json`
in the `selftest-results` artifact, and the `m20-` screenshots show each
one as the test left it. The design tour adds three shots:
`tour-*-taskbar-tools`, `tour-*-group-pop-up` and `tour-*-stack`.

## Live meters
- [ ] Settings › Taskbar › Live meters › Show turns on a capsule beside
  the tray. CPU, memory and network are on by default; GPU and disk can
  be added. It appears in every taskbar style and on every edge: before
  the tray in the bar and dock, as an island of its own in islands, and
  as a stack of cells down a side taskbar.
- [ ] ★ The capsule sits before the clock and fills with readings. Its
  tooltip names each meter (`meters_capsule`).
- [ ] ★ Screen readers find a "Live meters" button (`meters_a11y`).
- [ ] Each cell shows a small moving graph and a number. A cell turns
  warm above 85% load.
- [ ] A click opens the system monitor widget when the Win+W panel has
  one. Otherwise it opens Task Manager's performance page.
- [ ] With the meters off and no system monitor shown, nothing samples
  (Task Manager shows no CPU from wexplorer's sampler).

## Taskbar groups
- [ ] ★ Dragging one pinned app onto another makes a group. While you
  drag, the button under the pointer lights up as a target, and a line
  marks a gap between buttons (`group_by_dragging`).
- [ ] Dropping into a gap moves the pinned app there instead. Letting
  go off the taskbar, or another window taking the mouse, cancels the
  drag.
- [ ] Right-click › New group, and Add to group › (a group), do the same
  from the menu.
- [ ] The group's button shows its first four apps in a 2×2.
- [ ] ★ The group's button holds its apps' windows, with a running dot
  and a count. Those windows get no button of their own
  (`group_holds_windows`).
- [ ] ★ A click opens the group's pop-up. It lists each app as a tile,
  then the open windows (`group_pop_up`). A click on a tile starts that
  app; a click on a window brings it forward.
- [ ] ★ A click on the group's name renames it in place. Enter saves the
  new name to the config file (`group_renamed`).
- [ ] Right-click on a tile: Start, Take out of group, Remove.
- [ ] ★ Right-click › Ungroup puts the apps back in the group's place
  (`group_ungrouped`). Unpin removes the whole group.

## Folder stacks
- [ ] In Files, right-click a folder › Pin to taskbar as a stack. The
  item is greyed out once that folder is pinned.
- [ ] The stack's button shows the folder's icon and name.
- [ ] ★ A click on a folder of up to 20 files pops up a glass grid of
  its newest files, with thumbnails (`stack_grid`).
- [ ] ★ With more than 20 files it is a scrolling list that shows each
  file's age (`stack_list`). The wheel scrolls it.
- [ ] A click opens a file, and a folder inside the stack opens in
  Files. Open in Files opens the stack's own folder.
- [ ] Dragging a file out of the stack drops it anywhere: the desktop, a
  Files window, a mail. The pop-up stays open during the drag.
- [ ] A network folder that is slow to answer shows "Loading…" without
  freezing the taskbar. A missing folder says so.

## Saving
- [ ] ★ Pins are written back to `config.toml`, keeping comments and
  other settings in place. The file still parses
  (`pins_saved_in_place`).
- [ ] Editing `[[taskbar.pinned]]` blocks by hand (`stack = true`, or
  `[[taskbar.pinned.group]]` entries) reloads at once.
- [ ] A running app that isn't pinned has Pin to taskbar on its menu.
