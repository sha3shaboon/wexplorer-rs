# M17 manual test plan

M17 adds tools that Windows spreads over PowerToys and the Store: a
command palette, text from the screen, a colour picker, keeping a window
on top, and updating wexplorer itself. CI automates the starred (★) items:
they are checks in `report.json` in the `selftest-results` artifact, and
the screenshots `m17-` show each one as the test left it.

## Command palette (Alt+Space)
- [ ] ★ Alt+Space opens the palette in the middle of the screen the front
  window is on; Alt+Space or Esc closes it. It opens fast (the
  `palette_opens` budget: 60 ms on the CI machine).
- [ ] ★ Typing an app's name lists it first; Enter starts it, Shift+Enter
  starts it as administrator.
- [ ] ★ A sum (`2+3*4`, `15% of 80`, `sqrt(2)`, `0xff`) is answered at
  the top; Enter copies the answer.
- [ ] Open windows are listed by title; Enter brings one forward.
- [ ] Commands: lock, sleep, restart, shut down, sign out, empty the
  Recycle Bin, Task Manager, dark mode, night light, Wi-Fi, Bluetooth,
  do not disturb, show the desktop, keep on top, check for updates.
- [ ] Settings pages are found by name ("display", "bluetooth").
- [ ] Files are found as you type (the search service), after a short
  pause.
- [ ] Prefixes narrow the list: `>` runs a command line, `=` is a sum,
  `?` searches the web with Google, `@` lists windows, `/` lists files.
- [ ] An address (`github.com`) opens in the browser; anything else
  offers a web search.
- [ ] `[tools] palette = false` turns Alt+Space back over to Windows (the
  window menu).

## Text from the screen (Win+Shift+T)
- [ ] ★ The screen freezes; drag around text. The text goes on the
  clipboard and "Text copied" shows. In CI the palette's own words are
  read back (a machine without an OCR language says so instead).
- [ ] Small text (a menu, a tooltip) is read; it is enlarged before
  reading.
- [ ] `[tools] ocr_language = "de-DE"` reads German when that language's
  OCR is installed; otherwise the profile's languages are used.
- [ ] No text in the area shows "No text found"; Esc or a right click
  cancels.

## Colour picker (Win+Shift+C)
- [ ] ★ The screen freezes and a loupe follows the pointer, showing the
  pixels around it and the colour under it.
- [ ] ★ A click (or Enter) copies the colour and shows "Copied #1A73E8".
- [ ] `[tools] color_format = "rgb"` or `"hsl"` copies `rgb(26, 115,
  232)` or `hsl(214, 82%, 51%)`.
- [ ] Moving the loupe stays smooth on a 4K screen (it redraws only
  where it was and where it goes).

## Keep on top (Win+Ctrl+T)
- [ ] ★ The front window stays above the others and gets an accent
  border; "Kept on top" shows. Again lets it go and the border goes back.
- [ ] The palette's "Keep on top" does the same for the window that was
  in front before the palette opened.

## Updates
- [ ] ★ "Check for updates" in the palette answers: up to date, a newer
  release, or that it couldn't check.
- [ ] Once a day the shell asks GitHub for the latest release of
  `[update] repo` (only GitHub is contacted, as "wexplorer"). The
  repository must be public for this to work.
- [ ] A newer release shows a toast. *Install* downloads the zip, checks
  it against the published SHA-256, unpacks it and runs its setup (for
  this account, or for every account with an administrator prompt).
  A download that does not match is deleted and not installed.
- [ ] *Restart now* restarts the shell on the new version; open windows
  stay open.
- [ ] `[update] check = false` stops the daily check; the palette can
  still check when asked.
