# M26 manual test plan

wexplorer uses a few parts of Windows that Microsoft doesn't document,
and a Windows update can change any of them. M26 checks each one when
the shell starts. If a check fails, only that feature turns off and the
rest of the shell keeps working. Settings > Windows compatibility says
what turned off and why. The first time a feature turns off, one
notification points to that page.

The guarded features, and what you get instead when one is off:

| Feature | When it's off |
|---|---|
| Virtual desktops | Task View shows your windows without desktops |
| Sound output switching | The output list is hidden; Windows Settings > Sound still switches it |
| Airplane mode | The airplane tile is hidden; Wi-Fi and Bluetooth still work |
| Night light | The tile is hidden; Windows Settings > Display has it |
| Touch keyboard | Open it from its tray button |
| Notification store | The center stays empty and says why; apps still notify through Windows |
| Glass blur | Glass is drawn see-through, without blur |
| Store-app hosting | Store apps and Windows Settings may not open while Explorer is gone |
| Toast banner match | Windows' own toast banner may show next to wexplorer's |

The taskbar, tray and dock message formats are more than ten years old
and aren't turned off. They only get sanity checks.

CI automates the starred (★) items:

- In every self-test run, the `compat_*` checks show that the page lists
  every feature, that each start-up check answered, and that each
  feature's visibility matches its check. The screenshot is
  `m26-compat-page`.
- The *Guarded internals fall back* step runs with `WEX_BREAK=all`, which
  makes every check fail (`selftest-break`). Each feature must fall back
  while the shell keeps drawing, and no notification may appear for a
  forced failure. The screenshots are `m26-compat-forced`,
  `m26-center-store-off` and `m26-task-view-no-desktops`.

`WEX_BREAK` takes `all` or a comma-separated list of keys:
`vdesk`, `audio`, `airplane`, `nightlight`, `touchkb`, `notifications`,
`glass`, `storeapps` and `toastbanner`. Set it for the shell's process
only, never for your whole account.

## The page

- [ ] ★ Settings > Windows compatibility lists all nine features, each
  marked Working, Turned off or Not checked
  (`compat_page_lists_every_feature`).
- [ ] On a supported Windows 11 build (22H2, 23H2 or 24H2), everything
  you use reads Working, and Settings > Shell has nothing new to report.
- [ ] Narrator reads each row as the feature, its status, the reason, and
  what to do instead.

## One feature off

Start the shell from a terminal with one check forced off, for example:

```powershell
$env:WEX_BREAK = 'nightlight'; & "$env:LOCALAPPDATA\Programs\wexplorer\wexplorer.exe" --dev
```

- [ ] ★ The night light tile is gone from quick settings, and every other
  tile works (`compat_hidden_tiles_gone`).
- [ ] The page shows Night light as Turned off, with the reason.
- [ ] ★ No notification appears, because a forced failure isn't news
  (`compat_no_notice_for_forced`).
- [ ] Repeat with `vdesk`: ★ Task View opens and shows windows, with no
  desktop strip (`compat_task_view_follows_its_check`).
- [ ] Repeat with `notifications`: ★ the center opens empty and says
  notifications can't be read on this Windows
  (`compat_center_follows_its_check`). Windows' own banners still
  appear.
- [ ] Repeat with `glass`: ★ glass surfaces are see-through without blur
  (`compat_glass_follows_its_check`), and text stays readable in light
  and dark.
- [ ] Repeat with `audio`: the Sound page has no output list. Volume
  still works.
- [ ] Repeat with `toastbanner` in shell mode: ★ Windows' toast banner is
  left alone (`compat_banner_follows_its_check`).
- [ ] Repeat with `storeapps` in shell mode: Explorer-free Store app
  hosting doesn't start, and the page says so.

## A real failure

These need a real failure, not a forced one: for example, a Windows
Insider build newer than any wexplorer knows.

- [ ] On a build newer than any known (above 26100), virtual desktops
  either work, with the page saying "a newer build: read calls checked
  first", or are turned off with a reason. They never crash.
- [ ] The first time a feature turns off, one notification says which
  one. *Open Settings* goes to the compatibility page.
- [ ] Restart the shell: the same feature is still off, and there's no
  second notification.
- [ ] Once a Windows update fixes it, the feature comes back on its own.
  If it breaks again later, you're told again.

## Windows' toast banner, in any language

- [ ] Switch the Windows display language to one that isn't English
  (Arabic, German or Japanese), sign out and back in with wexplorer as
  the shell, then send a test notification (for example, from the
  Snipping Tool). Only wexplorer's banner shows: Windows' banner is
  recognised by its shape and owner, not its title.
- [ ] An app's own pop-up near the corner (a chat app's call window, a
  "Saved" tooltip) still shows.
