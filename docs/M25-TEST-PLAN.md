# M25 manual test plan

M25 makes the shell survive what a PC goes through in a day: sleep and
wake, screens and resolutions changing, light and dark, locking and
other users, a restarted window compositor, low memory, a shell that
stops answering, and many hours of use. Whatever happens, nobody is
left without a desktop: a shell that fails restarts, and Explorer takes
over if it keeps failing.

CI automates the starred (★) items:

- The shell-mode self-test's daily-use stage (`daily_*` checks in
  `selftest-shell/report.json`, with `m25-` screenshots) gives the shell
  what Windows gives it when it sleeps, changes resolution, switches
  light and dark and unlocks, and has it trim its memory.
- Separate CI steps start the real shell under its supervisor and:
  make it hang (`selftest-hang`), restart DWM under it (`selftest-dwm`),
  and run it for a second, standard user (`selftest-user2`).
- The *Long soak* workflow runs every night for two hours; each push
  runs a four-minute soak.

Real sleep, real monitors and real fast user switching can't happen on
a CI machine: try those on a real PC or a VM, with wexplorer as the
shell.

## Sleep and wake

- [ ] ★ After a wake the clock shows the time now, and the taskbar is
  drawn (`daily_resume_refreshes`).
- [ ] Put the PC to sleep (Start > Power > Sleep), wait a few minutes,
  wake it. The clock is right at once; the battery, Wi-Fi and volume
  icons show what is true now; the desktop and taskbar fit the screens.
- [ ] Sleep with a laptop plugged into an external screen, unplug it,
  wake it: the taskbar and desktop move to the laptop's screen.
- [ ] Hibernate (`shutdown /h`) and start again: as for sleep.
- [ ] Sleep for over an hour: the weather and calendar update within a
  minute of waking.

## Screens, resolution and DPI

- [ ] ★ Change the resolution: the taskbar and desktop follow, and
  follow back (`daily_resolution_follows`, `daily_resolution_restored`).
- [ ] Plug a second monitor in: it gets its own taskbar (if taskbars on
  every screen are on), and the desktop's icons stay where they were.
  Unplug it: its windows move to the remaining screen and nothing is
  drawn off-screen.
- [ ] Change the scale (Settings > Display > Scale, 100% → 150%): the
  taskbar, Start, flyouts and Files redraw sharp at the new size,
  without signing out.
- [ ] Two screens with different scales: drag Files from one to the
  other; it is redrawn sharp at the other's scale.
- [ ] Rotate a tablet's screen: the taskbar follows the new long edge.

## Light, dark and accent

- [ ] ★ Switch Windows between light and dark: the shell follows, and
  follows back (`daily_theme_follows`, `daily_theme_restored`).
- [ ] Change the accent colour and the wallpaper: the shell's colours
  follow within a second.
- [ ] Turn on a high contrast theme and off again: every surface
  follows.

## Locking, users and remote sessions

- [ ] ★ After an unlock the clock is fresh (`daily_unlock_refreshes`).
- [ ] ★ A second, standard (not administrator) user with a new profile
  gets a working shell with its own settings, and the first user's
  settings are untouched (CI step "A second user…").
- [ ] Lock (Win+L), wait, unlock: everything is as it was and the clock
  is right.
- [ ] Fast user switching: sign in as a second user (both set up with
  wexplorer), switch back and forth. Each has their own taskbar, pins
  and settings; nothing from one shows in the other.
- [ ] Connect to the PC with Remote Desktop at a different resolution:
  the taskbar fits the remote screen; disconnect and sign in at the
  console: it fits the console's screen again.
- [ ] Sign out: the shell closes cleanly, with no "this app is
  preventing sign out" screen. Sign in again: the shell starts.
- [ ] Shut down and restart: no prompt about wexplorer.

## Failures

- [ ] ★ A shell that stops answering for 10 seconds is dumped, ended and
  restarted (CI step "Supervisor ends and restarts a shell that stops
  answering"); its report shows on the Crashes card in Settings.
- [ ] ★ A shell that crashes is restarted, and after repeated crashes
  Explorer takes over (CI step "Supervisor restarts a crashed shell…").
- [ ] ★ When DWM restarts (after a graphics driver update or a crash),
  the shell comes back drawn (CI step "Shell comes back after the window
  compositor (DWM) restarts").
- [ ] Update the graphics driver (or disable and re-enable the display
  adapter in Device Manager): the screen flickers, and the shell comes
  back drawn within a few seconds.
- [ ] End `wexplorer.exe` (the shell, not the supervisor) in Task
  Manager: it comes back within a few seconds.

## Memory and hours of use

- [ ] ★ When memory is low the shell drops what it keeps to draw faster
  and keeps drawing (`daily_low_memory_trims`).
- [ ] ★ Four minutes of the same actions on every push, and two hours
  every night, show no steady climb in memory, handles or GDI/USER
  objects (`soak.csv` in the soak results).
- [ ] Open many big apps until memory runs short: the shell keeps
  answering, and its private memory drops (Task Manager > Details).
- [ ] Leave the PC on and in use for a working day: the shell's memory
  in the evening is within a few MB of the morning's.
