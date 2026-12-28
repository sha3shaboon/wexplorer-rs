# M31 manual test plan: Explorer's leftover gaps

With Explorer gone, some things it did quietly stopped working: a group
of Win keys, three- and four-finger touchpad gestures, snap layouts on
the maximize button, the snap bar and shake, the notification area's
privacy and eject icons, AutoPlay, and a wallpaper slideshow or
Spotlight that changes. wexplorer now does each of them.

CI automates the starred (★) items: the self-test's M31 stage, in dev
mode and again with Explorer stopped. In shell mode the keys go through
the keyboard hook and the pointer through the mouse hook, as a person's
would. In dev mode Explorer owns Win, so the stage calls the commands
the keys send, and leaves out the pointer steps. The touchpad steps feed
the gesture recognizer frames shaped like a touchpad's reports, then
check what happened on screen.

## Before you start

- Stop Explorer (install wexplorer, or try it in a session). Most of
  these work in dev mode too, but there Explorer answers Win first.
- Open three or four windows, pinned and unpinned apps among them.
- `%LOCALAPPDATA%\wexplorer\wexplorer.log` says which gesture was seen,
  which drive arrived and what the slideshow shows.

## Win keys

| Keys | What they do |
|---|---|
| Win+1 to Win+0 | The taskbar's nth app: open it, bring it up, or minimize it if it's in front |
| Win+Shift+1 to 0 | A new window of it |
| Win+Ctrl+1 to 0 | Its last-used window |
| Win+Alt+1 to 0 | Its jump list |
| Win+T, Win+B | The keyboard on the taskbar's apps, or on the notification area |
| Win+M, Win+Home | Minimize everything; minimize all but the window in front (again: back) |
| Win+, (held) | Peek at the desktop until Win is let go |
| Win+Print Screen | Save the whole screen to Pictures\Screenshots |
| Win+I, Win+U | wexplorer Settings; its Accessibility page |
| Win+P, Win+K | Quick settings' displays page: project or cast to a screen |
| The Copilot key | Copilot if it is installed, else search |

While tiling is on, Win+1 to Win+0 go to virtual desktops instead (as
i3's workspaces do).

1. Win+1, then Win+1 again: the first app comes up, then goes down.
   Win+Shift+1 opens a new window of it. Win+Alt+1 opens its jump list
   at its button.
2. ★ Win+T: a focus ring goes round the first app. ★ The arrows move
   it, and Home and End go to the ends. Enter opens the app, Shift+Enter
   a new window, the menu key (or Shift+F10) its jump list, Tab goes to
   the notification area. ★ Esc, or a click anywhere, gives the
   keyboard back.
3. Win+B: the same, starting at the notification area.
4. ★ Win+Home: every window but the one in front goes down. ★ Win+Home
   again: they come back. Win+M minimizes everything.
5. ★ Hold Win and press the comma: the desktop comes over the windows.
   ★ Let go of Win: the windows come back, and Start doesn't open.
6. ★ Win+Print Screen: a picture of every screen lands in
   Pictures\Screenshots, and a notification says so, with *Show in
   folder*.
7. ★ Win+I opens wexplorer Settings. ★ Win+U opens its Accessibility
   page.
8. ★ Win+P opens quick settings at the displays page, where you can
   project or cast to a screen. Win+K opens the same page.
9. On a keyboard with a Copilot key: Copilot opens, or search if it
   isn't installed.

## Touchpad gestures

Windows' defaults, each settable in Settings > Multitasking > Touchpad
gestures (`[gestures]` in the config):

| Fingers | Up | Down | Left | Right | Tap |
|---|---|---|---|---|---|
| Three | Task View | Show the desktop | Next app | Previous app | Search |
| Four | Task View | Show the desktop | Next desktop | Previous desktop | Notifications |

Each can also be nothing, Start, play or pause, the next or previous
track, or the volume up or down.

1. Three fingers up: Task View. Up again: it closes.
2. ★ Three fingers down: the desktop. ★ Down again: the windows come
   back.
3. Three fingers left and right: through the windows, most recent first.
4. ★ A three-finger tap: search.
5. Four fingers left and right: the next and previous desktop. A
   four-finger tap: notifications.
6. ★ Set the three-finger tap to *Notifications*, then tap: the
   notification center opens.
7. Turn *Three- and four-finger gestures* off: nothing happens.
8. A precision touchpad's two-finger scroll and pinch still work in
   every app (wexplorer only listens).

## Windows

1. ★ Rest the pointer on a window's maximize button (*Layouts on the
   maximize button* in Settings > Multitasking): snap layouts open
   under it, without taking the focus. ★ Move away: they close. Pick a
   zone: the window snaps there.
2. ★ Drag a window by its title bar to the top of the screen: the snap
   bar comes down. Drop it on a zone: the window snaps there. ★ Drag
   away from the top: the bar goes.
3. ★ Turn on *Title bar shake* (Settings > Multitasking), grab a
   window's title bar and shake it: the other windows go down. Shake
   again: they come back.
4. With tiling on, the snap bar stays away (tiling places windows).

## Taskbar auto-hide

1. ★ Turn on *Hide automatically* (Settings > Taskbar): a second later
   the taskbar slides out of sight, on every monitor, and a maximized
   window fills the whole screen.
2. ★ Move the pointer to the screen's edge under it: it slides up. Move
   away: a second later it goes. Over another monitor's edge, the same
   for that monitor's bar.
3. ★ Press Win: Start opens above the taskbar, which comes up with it.
   Close Start: the taskbar goes. Win+T and Win+B bring it up with the
   keyboard on it; Win+A and Win+N with their panels.
4. ★ Make an app ask for attention (a download finishing in the
   background): the taskbar comes up and stays while its button
   flashes.
5. On a touch screen, swipe in from that edge: it comes up.
6. Play a video full screen: the pointer at the edge does not bring the
   taskbar over it.
7. A taskbar on a side or the top hides and comes back the same way.
8. ★ Turn it off: the taskbar is back, and maximized windows leave room
   for it again.

## Notification area

1. ★ Start something that uses the microphone (Voice Recorder): a
   microphone icon sits by the clock, and its tooltip names the app.
   ★ Stop recording: the icon goes. The same goes for the camera
   (Camera) and location (Maps). A click opens Windows' privacy page for
   each.
2. ★ Plug in a USB drive: the eject icon appears (★ and is absent with
   none in). Click it: each device is listed with its drive letters.
   Choose one: a notification says it is safe to remove. With a file
   open on it: a notification says why it can't be ejected yet.
3. Turn *Microphone, camera and location* or *Safely remove hardware*
   off in Settings > Taskbar > Devices: the icons go.

## AutoPlay

1. ★ Plug in a USB drive: a notification asks what to do: *Open folder
   to view files*, *View photos* if it has a DCIM folder, or *Take no
   action*. ★ *Open folder*: Files opens at the drive.
2. ★ In Windows' Settings > Bluetooth & devices > AutoPlay, choose
   *Open folder to view files* for removable drives, then plug one in:
   Files opens without asking. *Take no action*: nothing happens.
   Turning AutoPlay off there, or in Settings > Taskbar > Devices,
   stops the notification.

## Wallpaper slideshow and Spotlight

1. ★ Settings > Personalization > Slideshow folder: pick a folder of
   pictures. ★ The first one shows, and the desktop's menu has *Next
   desktop background*. ★ Choose it: the next picture. After *Change
   picture every* minutes, it changes by itself.
2. *Shuffle* on: a random order, never the same picture twice in a row.
3. Restart the shell: it carries on from the same picture.
4. ★ Clear the folder: the wallpaper goes back to what it was.
5. With the wallpaper set to *Windows' wallpaper*, choose *Slideshow* in
   Windows' Settings > Personalization > Background: wexplorer follows
   its folder, interval and shuffle. Choose *Windows Spotlight* there:
   Spotlight's pictures take turns, changing every six hours.
6. ★ Wallpaper *Windows Spotlight* in wexplorer's Settings: the same,
   whatever Windows is set to. With no Spotlight pictures on the PC yet,
   Windows' own wallpaper shows.
7. The lock screen and the glass behind the taskbar follow the picture
   shown.
