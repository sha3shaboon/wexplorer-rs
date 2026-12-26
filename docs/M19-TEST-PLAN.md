# M19 manual test plan

M19 adds the island: a dark capsule at the top of the screen that shows
what is going on, grows to show more, and opens quick settings and the
calendar out of itself. It has timers, a stopwatch and alarms built in.
CI automates the starred (★) items: they are checks in `report.json` in
the `selftest-results` artifact, and the screenshots `m19-` show each
one as the test left it. The stage runs in both dev and shell mode; the
earlier stages run with the island off so they still see the corner
pop-ups. The design tour adds `tour-*-island`, `tour-*-island-open`,
`tour-*-island-notification` and `tour-*-island-quick`.

## Where it sits
- [ ] By default it sits at the top centre and hides when nothing is
  going on; Settings › Island › When idle › Pill keeps a small pill.
- [ ] ★ With a pill it is 120 by 30 DIPs, centred 8 DIPs below the top
  (`island_pill`).
- [ ] ★ Settings › Island › Placement › Bottom puts it above the taskbar
  (`island_bottom`).
- [ ] ★ In the taskbar it sits in the widest free stretch of the bar,
  between the buttons and the tray (`island_taskbar`); with the taskbar
  down a side it falls back to the top.
- [ ] ★ Dragging it and letting go near the bottom docks it at the
  bottom, near the top at the top, and the choice is kept
  (`island_drag_docks`).
- [ ] ★ It hides while an app is full screen and comes back after
  (`island_full_screen`); Hide over full-screen apps off keeps it.
- [ ] Clicks just beside the capsule reach what is under it.

## Shapes and motion
- [ ] ★ A timer turns the pill into a compact capsule with the time left
  (`island_timer_compact`).
- [ ] ★ A second activity shows as a round bubble beside it
  (`island_split`).
- [ ] ★ A click opens it wide with its controls (`island_expands`); a
  click outside or Esc closes it after a moment.
- [ ] Each change springs from one shape to the next, and the content
  fades across; with Windows' animation effects off it snaps.
- [ ] Expand on hover opens it wide while the pointer rests on it.

## Activities
- [ ] Now playing: the art, the title and artist, a bar that moves, and
  previous, play/pause and next. Media off hides it.
- [ ] ★ Volume and brightness keys show their level in the island instead
  of the corner pop-up, and the banner ends by itself (`island_osd`,
  `island_banner_ends`). The wheel over the island turns the volume.
- [ ] ★ A new notification arrives in the island with its app, title and
  buttons (`island_notification`); a click on it opens it, the cross
  dismisses it. Ones with a text box, calls and alarms still come in the
  corner. Notifications off sends them all to the corner.
- [ ] A notification that comes while the volume shows opens once the
  volume is done, for its full time; turning the volume while a
  notification shows brings the notification back after.
- [ ] A long copy shows its progress and a Cancel button.
- [ ] Screen recording shows a red dot and the time, with Stop.
- [ ] An app using the microphone or the camera shows a green or orange
  dot and its name.
- [ ] Plugging the charger in or out, and a Bluetooth device connecting,
  show for a few seconds.

## Timers, stopwatch, alarms
- [ ] ★ Right-click › Timer › 5 minutes starts one; the controls pause,
  add a minute and stop it (`island_timer_controls`, `island_menu`).
- [ ] ★ The stopwatch starts, takes laps and resets
  (`island_stopwatch`).
- [ ] A finished timer rings: the island opens with Dismiss and the
  sound repeats until it is dismissed.
- [ ] ★ An alarm rings at its time with Snooze and Dismiss
  (`island_alarm`); Snooze brings it back in nine minutes. A one-off
  alarm is removed once it has rung.
- [ ] Alt+Space: `timer 10m tea`, `alarm 6:45 weekdays Work` and
  `stopwatch` do what they say.
- [ ] Timers are kept in `%APPDATA%\wexplorer\timers.json` and keep
  running across a restart; alarms are the Alarms line in Settings ›
  Island.
- [ ] The focus widget's session shows in the island as well.

## Flyouts out of the island
- [ ] ★ A click on the resting pill opens quick settings out of it,
  centred under it; a second click closes it back into the island.
  Right-click › Notifications and calendar does the same for the
  notification center (`island_flyouts_morph`).
- [ ] A click on the volume banner opens quick settings' sound page.
- [ ] Taskbar buttons and Win+A / Win+N still open them in their usual
  place.

## Accessibility
- [ ] Narrator reads the island and each of its buttons by name, and
  Invoke presses them.
