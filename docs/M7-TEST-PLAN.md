# M7 manual test plan

Quick settings, the notification center, the calendar and the volume keys.
Notification pop-ups and the volume and media keys are wexplorer's in shell
mode only. Next to explorer (`--dev`), Windows shows its own pop-ups and
explorer owns those keys. Win+A and Win+N reach wexplorer only through its
keyboard hook (shell mode). In dev mode, click the indicators or the clock.
CI automates the starred (★) items on every push, in both modes. The M1 to
M6 plans still apply.

## Quick settings
- [ ] ★ Win+A opens quick settings at the right end of the taskbar. Win+A, Esc or a click elsewhere closes it.
- [ ] ★ A click on the network, volume or battery indicator opens it too. Clicking the indicator again closes it.
- [ ] The tiles follow `tiles` under `[quick]` in the config, in that order. Unknown names are skipped.
- [ ] Wi-Fi: the tile turns the Wi-Fi radio on and off and shows the network you are on. The chevron opens the Wi-Fi page.
- [ ] Bluetooth turns the Bluetooth radio on and off. Without a Bluetooth adapter the tile is grayed out.
- [ ] Airplane mode turns every radio off and back on. 🔬 It uses Windows' internal radio manager and is grayed out if that isn't there.
- [ ] ★ Night light turns on and off. The screen warms within a second, and Settings > Display > Night light agrees.
- [ ] ★ Dark mode switches apps and Windows between dark and light. Open apps follow.
- [ ] Focus: on, no notification pop-ups (and a moon on the clock). Off, they come back. It is remembered after a restart.
- [ ] Energy saver shows whether it is on and opens its settings (Windows has no public switch for it).
- [ ] Project opens the project page. Accessibility opens the accessibility settings.
- [ ] Brightness: the slider shows only on a display whose brightness Windows can set (laptops, and monitors with DDC/CI). Dragging it changes the brightness, and so does the wheel over it.
- [ ] Volume: the slider and the wheel change the volume. The speaker button mutes. The taskbar indicator follows.
- [ ] ★ The chevron after the volume opens the sound output page: every playback device. Click one to make it the default, then play a sound.
- [ ] Media: while something plays (a browser video, Spotify, Media Player), its title and artist show with previous, play/pause and next. Those control the player.
- [ ] The battery percentage (laptops) opens the battery settings. The gear opens Settings.

## Wi-Fi page
- [ ] ★ It lists the networks in range, the connected one first, then by signal. Secured ones show a lock.
- [ ] The switch at the top turns Wi-Fi on and off.
- [ ] Click a network: *Connect* appears. A saved network connects right away. An open network connects too.
- [ ] A new secured network asks for its key (dots, no copying). *Next* or Enter connects. A key shorter than 8 characters is refused.
- [ ] A wrong key shows the failure under the list.
- [ ] *Disconnect* on the connected network disconnects.
- [ ] *More Wi-Fi settings* opens Settings. Esc or the back arrow goes back to the tiles.

## Project page
- [ ] ★ It shows PC screen only, Duplicate, Extend and Second screen only, with the current mode marked.
- [ ] With a second display, each choice changes the displays like Win+P.

## Notification center and calendar
- [ ] ★ A click on the clock, Win+N or Win+Alt+D opens it. The same again, Esc or a click elsewhere closes it.
- [ ] ★ It lists the notifications Windows keeps (the same ones Windows' own center shows), grouped by app, newest first, with their age.
- [ ] ★ Opening it clears the unread count on the clock and closes the pop-ups.
- [ ] Click a notification: what it points to opens (an app, a web page, an email). Its buttons do what they say.
- [ ] Hover a notification: its × dismisses it. The × next to an app's name clears that app's. *Clear all* clears everything. ★ Dismissed ones don't come back.
- [ ] The bell button turns focus (do not disturb) on and off.
- [ ] ★ The calendar shows this month with today marked, the week starting on the day your region uses.
- [ ] ★ The arrows, Page Up/Page Down and the wheel over the calendar change the month. A click on the date at the top goes back to today.
- [ ] `week_numbers = true` under `[quick]` adds ISO week numbers.

## Notification pop-ups (shell mode)
- [ ] ★ A new notification pops up above the taskbar's end, without taking the focus from the window you are typing in. ★ The clock shows an unread count.
- [ ] Several stack, newest at the bottom, at most three.
- [ ] They go after 5 seconds (25 for "long" ones). Reminders, alarms and calls stay until you act on them. The mouse over one keeps it.
- [ ] Click it to open what it points to. Its buttons work. The × or a right-click closes it, and it stays in the center.
- [ ] Nothing pops up with focus on, or with `notification_popups = false`.

## Volume and media keys (shell mode)
- [ ] ★ Volume up and down change the volume in 2% steps and ★ show the volume OSD above the taskbar, which fades after a moment. Mute toggles mute.
- [ ] Volume up while muted unmutes.
- [ ] Play/pause, next, previous and stop control the media that is playing.
- [ ] `media_keys = false` leaves the keys to Windows. `osd = false` hides the OSD.

## Performance
- [ ] ★ Quick settings and the notification center open within a frame or two.
- [ ] ★ Idle CPU stays at 0% with quick settings closed. The radio, Wi-Fi, brightness and media helpers only start the first time quick settings opens.
