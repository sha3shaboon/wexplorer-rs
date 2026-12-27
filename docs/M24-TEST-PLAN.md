# M24 manual test plan

M24 makes other apps work on wexplorer's taskbar the way they do on
Explorer's: their progress, badges and thumbnail buttons
(`ITaskbarList3`), live window previews on hover, jump lists in the
button menu, and the everyday pieces of Windows that apps lean on, run
for real with `explorer.exe` gone.

CI automates the starred (★) items, in the shell-mode self-test (the
checks are in `selftest-shell/report.json` in the `selftest-results`
artifact, with `m24-` screenshots):

- A stand-in app (`--test-client taskband`) calls Windows' own
  `ITaskbarList3` and `ICustomDestinationList`, as browsers, chat apps
  and media players do (`taskband_*`, `peek_*`, `jump_*` checks).
- Real software runs too (`realapp_*` checks): a Windows Forms tray icon
  and Open and Save dialogs from PowerShell, a `.txt` file opened by its
  type, the context menu entries of 7-Zip, Notepad++ and VS Code,
  Microsoft Edge's jump list and VLC's thumbnail buttons. CI installs
  Notepad++, VS Code and VLC first; on other machines, apps that are not
  installed are skipped.

Everything here is about shell mode: with Explorer running, Explorer's
taskbar answers these calls.

## Progress, badges and buttons on the taskbar

- [ ] ★ Copy a big file in an app that shows copy progress, or download
  in a browser: its button fills from the left as it goes
  (`taskband_progress`). On a taskbar at the side it fills bottom-up.
- [ ] ★ Paused shows in the caution colour, an error in red
  (`taskband_paused`, `taskband_error`), and "working, no end known"
  as a moving band (`taskband_indeterminate`). Done clears it
  (`taskband_cleared`).
- [ ] ★ A chat app's unread badge shows on the corner of its icon, and
  goes when read (`taskband_overlay_badge`). Its text is what screen
  readers hear.
- [ ] Wexplorer's own downloads show on the download manager's button
  first, ahead of anything the app sets.
- [ ] ★ A game or video player that marks itself full screen gets the
  screen to itself: the taskbar stays down (`taskband_full_screen_mark`),
  and comes back once it stops (`taskband_full_screen_unmarked`).
- [ ] ★ Closing the app leaves nothing behind on its button
  (`taskband_forgets_closed_app`).
- [ ] Restart the shell while an app shows progress: the app gets
  "TaskbarButtonCreated" again and shows it again.

## Hover previews

- [ ] ★ Rest the pointer on a button with open windows: each window shows
  as a live thumbnail rising from it, with its title and icon
  (`peek_opens`, `peek_shows_window_and_buttons`). Video keeps playing in
  it.
- [ ] A window's shape is kept: tall windows show tall.
- [ ] Hovering a thumbnail shows its close button; clicking it closes
  that window. A middle click on a thumbnail closes it too.
- [ ] Clicking a thumbnail brings that window forward, restoring it if
  minimized.
- [ ] ★ A media player's previous, play and next buttons show under its
  thumbnail and work (`peek_button_reaches_app`). A disabled button shows
  faded and does nothing.
- [ ] An app's own thumbnail tooltip (`SetThumbnailTooltip`) shows in
  place of the window title.
- [ ] A button with many windows shows a list of titles when the
  thumbnails don't fit.
- [ ] The preview never takes the focus from the window you're typing in,
  and goes once the pointer has left both it and the button.
- [ ] A pinned app with no windows still shows its name as a tip.
- [ ] ★ Screen readers read each window, its close button and the app's
  buttons by name (`peek_accessible`).
- [ ] The preview follows the taskbar's edge: it rises from a bottom
  taskbar, hangs from a top one, and sits beside a side one.

## Jump lists

- [ ] ★ Right-click a button of an app with a jump list: the menu starts
  with its own categories and tasks, under headers, ahead of the window
  commands (`jump_list_in_menu`).
- [ ] ★ Choosing a task runs it (`jump_task_runs`); choosing a recent file
  opens it.
- [ ] Apps without their own layout show their recent files under
  "Recent", once they have any (Notepad, Paint, WordPad).
- [ ] ★ Microsoft Edge shows its tasks (New window, New InPrivate window)
  (`realapp_browser_jump_list`). Chrome and Firefox show theirs.
- [ ] A pinned app with no windows open shows its jump list too.
- [ ] Headers are read as headers by screen readers, and are never
  selected with the arrow keys.

## Real apps with Explorer gone

- [ ] ★ A Windows Forms tray icon shows with its picture and tip, its
  balloon shows, and a click reaches it (`realapp_tray_icon`,
  `realapp_tray_icon_picture`, `realapp_tray_balloon`,
  `realapp_tray_click`).
- [ ] ★ Opening a file opens it in the app Windows has for its type, and
  its window gets a button (`realapp_file_association`,
  `realapp_window_on_taskbar`; CI uses a type it registers, since the apps
  it installs all claim `.txt`). With several apps for one type, Windows'
  "How do you want to open this file?" chooser shows and works.
- [ ] ★ An app's Open dialog opens with its folder view and closes with
  Cancel (`realapp_open_dialog`, `realapp_open_dialog_folder_view`,
  `realapp_open_dialog_closes`).
- [ ] ★ An app's Save dialog saves (`realapp_save_dialog`,
  `realapp_save_dialog_saves`). Browse to another folder and make a new
  folder from it too.
- [ ] ★ 7-Zip's, Notepad++'s and VS Code's entries show in a file's
  right-click menu in Files and on the desktop (`realapp_7zip_menu`,
  `realapp_notepadpp_menu`, `realapp_vscode_menu`), and work: Add to
  archive, Edit with Notepad++, Open with Code.
- [ ] ★ VLC playing a file shows its previous, play and next buttons in
  its hover preview (`realapp_media_thumbnail_buttons`), and they work.
- [ ] Install and run, with Explorer gone: an office suite, a chat app,
  other browsers. For each: its window and button,
  its tray icon and menu, its toasts, its right-click entries in Files,
  its Open and Save dialogs, its jump list.
