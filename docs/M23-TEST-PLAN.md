# M23 manual test plan

M23 adds a download manager: `wex-downloads.exe`, a window of its own
with its own taskbar button, a download activity on the island, and a
browser extension for Edge, Chrome and Firefox that hands downloads to
it.

CI automates the starred (★) items:

- The download manager's own self-test (`wex-downloads.exe --selftest
  DIR`) starts a small web server on 127.0.0.1 and downloads from it
  through the window's own code, checking every file byte for byte. Its
  checks are in `selftest-downloads/report.json` in the
  `selftest-results` artifact, with screenshots (`empty`, `downloading`,
  `list`, `menu`, `settings`, `list-dark`).
- The shell's self-test sends what the download manager would send, and
  checks the island, the taskbar button, the toast and Show in folder.
  Those checks are in the shell's `report.json`, with `m23-` screenshots.
- The setup test checks what setup installs and registers, and pings the
  native messaging host as a browser would.
- A test runs the extension against a stand-in browser API
  (`node extension/test/background.test.js`).
- The design tour adds `tour-*-downloads`.

## Adding downloads

- [ ] ★ Paste a link into the bar at the top and press Enter or Download
  (`downloads_added_by_paste`). Several links pasted at once are all
  added.
- [ ] Ctrl+V anywhere in the window adds the links on the clipboard.
- [ ] Drag a link from a browser onto the window: "Drop to download"
  shows, and the link is added. A `.url` file from the desktop works too,
  and so does dropped text with links in it.
- [ ] ★ In the palette (Alt+Space), `download https://…` offers
  "Download <name>", and so does a pasted link on its own. `downloads`
  opens the window.
- [ ] ★ Starting `wex-downloads.exe <link>` while it runs hands the link
  to the open window (`downloads_second_start_hands_over`).
- [ ] Adding a link that is already waiting or downloading doesn't add
  it twice.

## Downloading

- [ ] ★ A large file is fetched over several connections at once
  (`downloads_several_connections`). The card's bar shows each part
  filling in at its place in the file.
- [ ] Settings › Connections per download changes how many (1, 2, 4, 8
  or 16) for the next downloads.
- [ ] ★ A server that doesn't do byte ranges gets one connection, and
  the download still finishes (`downloads_without_ranges`).
- [ ] A file whose size the server doesn't give shows a moving stretch
  and its speed instead of a percentage.
- [ ] ★ The name comes from the server's Content-Disposition header when
  it gives one, including non-English names (`downloads_name_from_server`),
  otherwise from the link, with an extension that fits the type.
- [ ] ★ Redirects are followed, and a name that is already taken in the
  folder gets " (2)" (`downloads_redirect_and_unique_name`).
- [ ] ★ A link that isn't there fails, and the card says why
  (`downloads_missing_fails`). Retry tries again.
- [ ] ★ Finished files carry the Mark of the Web: Properties shows
  "This file came from another computer", and SmartScreen checks
  programs (`downloads_mark_of_the_web`).
- [ ] While downloading, the file is `name.wexpart` in the folder. It
  becomes `name` when it is complete.

## Pausing, resuming and errors

- [ ] ★ A card's Pause stops it and keeps the part file; Resume goes on
  from where it stopped, asking the server only for what is missing
  (`downloads_pause`, `downloads_resume`).
- [ ] Pause all / Resume all in the title bar does every download.
- [ ] Close the window while downloading, start it again: the downloads
  are there, and go on where they stopped.
- [ ] Restart the PC while downloading: the same.
- [ ] ★ A connection that drops is tried again after a short wait (1, 2,
  4, 8, 15, then 30 seconds), and the download finishes
  (`downloads_retry_dropped_connection`).
- [ ] Unplug the network during a download: the card says it is waiting
  to try again; plug it back in and it goes on.
- [ ] If the file on the server changed since the download started
  (different size or ETag), it starts again from the beginning instead
  of mixing two files.
- [ ] Cancel deletes the part file. Remove takes a finished download off
  the list and leaves the file.

## Queue, limits and schedule

- [ ] Settings › Downloads at once: with 1, the second download waits
  ("Waiting") until the first is done.
- [ ] ★ Settings › Speed limit holds every download together under the
  limit (`downloads_speed_limit`). Off is full speed again.
- [ ] ★ Settings › Schedule, e.g. `1:00-7:00`: new downloads wait until
  then, and the card says when they start (`downloads_schedule`).
  Running downloads pause when the window ends and go on when it opens.
  A window across midnight works (`23:00-6:00`). Empty means any time.
- [ ] ★ Settings are saved to the `[downloads]` section of
  `config.toml` and apply at once (`downloads_settings_saved`). The same
  settings are in wexplorer's Settings › Files › Downloads.
- [ ] Settings › Save to: an empty folder means Downloads. A folder
  typed there is used for new downloads.

## The window

- [ ] ★ The filters show everything, what is in progress and what has
  finished (`downloads_filters`). Clear finished takes finished ones off
  the list.
- [ ] ★ Right-click a card: Open, Show in folder, Copy link, and Pause,
  Resume, Retry, Cancel or Remove as they fit (`downloads_menu`).
- [ ] Double-click a finished card opens the file. Delete removes the
  selected card; the arrow keys move the selection.
- [ ] ★ The list, saved to `%LOCALAPPDATA%\wexplorer\downloads.toml`,
  never contains cookies (`downloads_list_saved`).
- [ ] ★ Narrator reads each card with its name, status and progress, the
  buttons by name, the filters and the settings
  (`downloads_accessible`, `downloads_field_by_automation`).
- [ ] Light and dark follow wexplorer's theme.

## In the shell

- [ ] ★ While something downloads, the island shows a green download
  activity with the name and percentage; open, it shows the speed, the
  time left, Pause and Open (`downloads_island`). Pause pauses
  everything, and the island says "Downloads paused"
  (`downloads_paused`).
- [ ] ★ The download manager's taskbar button fills up as it goes
  (dimmed while paused, a moving stretch when the size isn't known)
  (`downloads_taskbar_button_fills`).
- [ ] ★ When a download finishes, a toast says so, with Open and Show in
  folder (`downloads_finished_toast`). Settings › Notify when done turns
  it off.
- [ ] ★ Show in folder opens the folder in Files with the file selected
  (`downloads_show_in_folder_opens`, `downloads_show_in_folder_selects`).
  With Explorer as the shell, Explorer does the same.
- [ ] ★ When nothing is left to download, the island lets it go
  (`downloads_island_ends`). Quitting the download manager ends it too.
- [ ] Downloads is in Start after setup.

## The browser extension

- [ ] Load the `extension` folder next to `wex-downloads.exe`: in Edge
  or Chrome, Extensions › Developer mode › Load unpacked; in Firefox,
  about:debugging › This Firefox › Load Temporary Add-on (pick
  `manifest.json`). The extension's id in Edge and Chrome is
  `kmcpheiflcbcfailhbbkkpeklfifjgaa`.
- [ ] ★ Setup writes the native messaging host for each browser (the
  registry keys under `Software\Google\Chrome`, `Software\Microsoft\Edge`
  and `Software\Mozilla`, pointing at `native-host-*.json` beside the
  app) and takes them away on uninstall (setup test).
- [ ] ★ Download something in the browser: it disappears from the
  browser's downloads and appears in the download manager, which opens
  if it wasn't running (`downloads_native_host`,
  `downloads_from_browser`, extension test).
- [ ] A download that needs you signed in (cookies) still works.
- [ ] ★ Settings › Excluded sites, e.g. `example.com`: downloads from
  that site (and its subdomains) stay in the browser
  (`downloads_excluded_site_stays_in_browser`).
- [ ] Settings › Take browser downloads off: every download stays in the
  browser.
- [ ] ★ Downloads in a private window stay in the browser (extension
  test).
- [ ] With the download manager not installed, the browser downloads as
  usual (extension test).
- [ ] `blob:` and `data:` downloads (made by a page) stay in the browser.
