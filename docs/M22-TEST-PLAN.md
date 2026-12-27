# M22 manual test plan

M22 adds two tools:

- **Drop shelf:** a place to park files, text, links and pictures while
  you look for where they belong.
- **Notes that stick to things:** a note belongs to a document, a folder,
  an app or a website, and hangs from the window that has it open.

CI automates the starred (★) items. Each one is a check in `report.json`
in the `selftest-results` artifact, and the `m22-` screenshots show each
one as the test left it. The design tour adds two shots: `tour-*-shelf`
and `tour-*-notes`.

## Drop shelf

### Opening it
- [ ] ★ Drag a file and shake the pointer left and right a few times. The
  shelf opens at the right edge of the screen (`shelf_shake_opens`, shell
  mode only: the shell watches the mouse there).
- [ ] Drag something to the right edge of the screen and hold it there
  for a moment. The shelf opens there too. On a screen with another
  monitor to its right, the edge between them does nothing.
- [ ] Dragging a window by its title bar to the edge snaps it, as before.
  It doesn't open the shelf.
- [ ] Settings › Shell › "Shake to open the drop shelf" and "Screen edge
  opens the drop shelf" turn each gesture off.
- [ ] Win+Shift+D (with Tool shortcuts on) and the palette's "Open the
  drop shelf" open it, and close it again.
- [ ] ★ While the shelf holds something, the taskbar shows a shelf button
  by the clock (dimmed while the shelf is closed). Clicking it opens the
  shelf and clicking again closes it (`shelf_survives_restart`,
  `shelf_button_opens`).
- [ ] A shelf opened by a drag closes again if the drop goes somewhere
  else, or once the pointer has left it after a drop. A shelf opened on
  purpose stays open until you close it (X, Win+Shift+D or the button).

### What it holds
- [ ] ★ Files and folders dropped on it stay where they are: the shelf
  points to them, and the drag shows a link, not a move
  (`shelf_drop_from_files`, `shelf_reads_drops`).
- [ ] ★ Text becomes a text file, a link becomes a `.url` file named
  after its page, and a picture becomes a `.png` (or `.bmp`) file, all
  kept in the shelf's own folder (`shelf_keeps_kinds`).
- [ ] Text that is a web address is kept as a link.
- [ ] Each row shows the item's icon, name and kind (or a link's site).
  Long lists scroll with the wheel.
- [ ] ★ The shelf is saved to `shelf.toml` and comes back after a restart,
  without the items that have gone in the meantime
  (`shelf_survives_restart`).
- [ ] ★ Renaming a shelved file in Files renames it on the shelf
  (`shelf_follows_rename`).

### Getting things off it
- [ ] Drag a row out to a folder: the file moves (Ctrl copies), as any
  drag would. Dropped somewhere, it leaves the shelf.
- [ ] "Drag all" drags every item at once.
- [ ] A click opens an item. Right-click offers Open, Show in Files and
  Take off the shelf.
- [ ] ★ The × on a row takes it off. A kept text, link or picture is
  deleted with it; a shelved file stays where it is (`shelf_removes`).
- [ ] ★ Clear empties the shelf (`shelf_clears`).
- [ ] Narrator reads each row with its kind, the buttons by name, and can
  open, remove and clear.

## Notes that stick to things

### Making a note
- [ ] ★ Win+Shift+N (or the palette's "Add a note to this window") offers
  what the window in front has open: this document, this folder, this
  app, this website (`note_chooser`). With only one choice, the note is
  made at once.
- [ ] The palette takes text too: "note call Sam about this" makes a note
  saying "call Sam about this".
- [ ] A taskbar button's right-click menu has "Add a note…" for its
  window.
- [ ] In Files, right-click a file or folder › Add a note.
- [ ] A new note opens as a card, ready to type in.

### Where notes show
- [ ] ★ A document's note hangs from the top of the window that has the
  document open, as a coloured tab with its first line, to the left of
  the caption buttons (`note_on_document`). Editors are recognised by the
  file's name in their title, with or without its extension.
- [ ] ★ It goes away when another window comes to the front, and comes
  back with its window (`note_leaves_with_window`,
  `note_returns_with_window`). Notes never show on windows behind.
- [ ] ★ An app's note shows on all that app's windows. A website's note
  shows on browser windows open at that site or any page below it, read
  from the address bar (`notes_on_app_and_site`).
- [ ] ★ A folder's note shows on Files windows at that folder
  (`note_on_folder`).
- [ ] ★ Files marks noted files and folders with a small note on their
  icon (`files_marks_noted`).
- [ ] The tabs follow their window when it moves or changes size, hide
  when it is minimised, and sit inside the window's top when it is
  maximised or there is no room above it.

### The card
- [ ] ★ A click on a tab opens the card; the fold button or Esc folds it
  back into the tab (`note_folds_to_tab`).
- [ ] The card shows what the note is on and takes typing over several
  lines. The text is saved as you type and when the card folds.
- [ ] The colour dots at the bottom change the note's colour.
- [ ] ★ The bin deletes the note (`note_deleted`).
- [ ] ★ Narrator reads the card: the note's text as an edit box, and the
  buttons and colours by name (`note_accessible`).

### Keeping notes
- [ ] ★ Notes are saved to `notes.toml` and come back after a restart
  (`notes_survive_restart`).
- [ ] ★ Renaming or moving a noted file or folder in Files moves its note
  too (`note_follows_rename`).
- [ ] The palette finds notes by their text or what they are on, and
  "notes" lists them all. Choosing one brings its window forward, or
  opens the document, folder or site, with the card open.
