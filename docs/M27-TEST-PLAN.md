# M27 manual test plan

wexplorer shows its text in eight languages: English, Arabic, Spanish,
French, German, Simplified Chinese, Japanese and Brazilian Portuguese.
Arabic mirrors every surface right to left. The language follows
Windows' display language unless Settings › Shell › Language picks one,
and it switches live. Dates, times and numbers follow Windows' regional
format. Shortcut names (Win+R, Ctrl+C, F2) stay as Windows names them.
[TRANSLATING.md](TRANSLATING.md) explains the tables and the override
file.

CI automates the starred (★) items:

- `cargo test` checks every table: each string the code marks has a
  line, no line is left over, and every `{placeholder}` matches the
  English (`every_language_is_complete`).
- The Design tour runs once more in the pseudo-language `qps-ploc`,
  which brackets and accents every string that went through
  translation. ★ It fails on any drawn English that isn't data (files,
  apps, Windows' own names) listed in `ci/pseudo-allow.txt`. Its
  screenshots (`design-tour-pseudo`) show where longer text gets cut
  off.
- The Design tour also runs in Arabic (`design-tour-ar`), with every
  surface mirrored.

`WEX_LANG` forces a language for one process, for example
`$env:WEX_LANG = 'ar'` before starting the shell from a terminal. Set it
for that process only, never for your whole account.

## Choosing the language

- [ ] With Settings › Shell › Language on *Windows' language*, the shell
  speaks Windows' display language if it is one of the eight, and
  English otherwise.
- [ ] Pick another language in Settings. The taskbar, Start, the open
  Settings window and the desktop switch at once, without a restart.
- [ ] With Task Manager, Media and Downloads open, change the language
  again. Each switches too, including its search box's hint and its
  taskbar button's title.
- [ ] Set it back to *Windows' language*. The shell goes back to
  Windows' display language.
- [ ] Each language's name in the list is written in that language
  (العربية, 日本語, Deutsch…).

## Every surface, in each language

Go through these with French (long words) and Japanese (no spaces,
different glyphs):

- [ ] Start, its search and the All apps list.
- [ ] Quick settings, the calendar and the notification center.
- [ ] Right-click the desktop, the taskbar, a file and a folder: every
  wexplorer item is translated, and access keys (the underlined letter)
  still work. Items that Windows or other apps add stay in their own
  language.
- [ ] Files: the command bar, the navigation pane, column headers, the
  status bar ("9 items"), the details pane and Properties.
- [ ] Settings: page names, every setting's title and help, and search
  in Settings finds a setting by its translated name.
- [ ] Alt+Space: commands are found by their translated name and by
  their English name ("lock", "task manager").
- [ ] Widgets, the island, the drop shelf, notes, clipboard history,
  the colour picker and the ruler.
- [ ] Task Manager, Media and Downloads.
- [ ] No text is cut off without an ellipsis, and nothing overlaps.

## Arabic, right to left

- [ ] The taskbar starts from the right: Start at the right end, the
  clock and tray at the left.
- [ ] Menus open toward the left, and submenus open to the left of
  their parent.
- [ ] Files: the navigation pane is on the right, columns run right to
  left, and Back points right.
- [ ] Sliders fill from the right, and switches turn on toward the
  left.
- [ ] Text, icons with words, photos, video and file thumbnails are
  never drawn backwards.
- [ ] Media's photo viewer zooms toward the pointer and pans with it,
  and the photo editor's crop frame follows the pointer.
- [ ] Narrator reads items in order from the right, and each item's
  highlight is drawn where the item is.
- [ ] Text boxes: typing Arabic and English in one box keeps the caret
  where you type.

## Dates and numbers

- [ ] Set Windows' region to Germany and the language to English. Dates
  in Files read 27.12.2026, and the clock follows the region's format.
- [ ] Set the region to the United States and the language to French.
  The interface is French and dates read 12/27/2026.

## Your own fixes

- [ ] Create `%APPDATA%\wexplorer\translations.toml` with
  `[fr]` and `"Shut down" = "Éteindre maintenant"`. After switching to
  French (or restarting the shell), Alt+Space › "shut" lists
  *Éteindre maintenant*.
- [ ] Add a broken line (`"{n} items" = "éléments"`, which drops the
  placeholder). That line is skipped, the log has a
  `translations.toml: …` warning, and the rest of the file still
  applies.
