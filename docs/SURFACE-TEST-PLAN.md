# Surface mode manual test plan

These checks cover surface mode, the touch-first shell for tablets and
2-in-1s. They need a touch screen (a Surface, a 2-in-1, or a touch
monitor); the posture checks need a convertible. CI automates the starred
(★) items with a synthetic finger; its screenshots (`surface-*.png`) are
in the `selftest-results` artifact. The earlier plans still apply.

## On and off
- [ ] Fold a convertible back (or take its keyboard off): with `surface.mode = "auto"`, surface mode comes on within a second or two; back in laptop posture it goes off.
- [ ] ★ The *Surface mode* quick settings tile turns it on and off; on a PC that is not in tablet posture, turning it off writes `mode = "auto"`, turning it on writes `"on"`.
- [ ] ★ Settings > *Surface mode*: *Auto / On / Off*, *Size*, *Collapse the taskbar*, *Open apps maximized* and *Touch keyboard* each apply at once.
- [ ] ★ On, the taskbar, Start, quick settings, the notification center, menus, folder windows and Settings are all larger (125% by default); the *Size* slider changes them all live, open windows included.

## The taskbar
- [ ] ★ With an app in front, the taskbar is a thin bar with a handle and the time; a maximized app reaches down to the bar.
- [ ] ★ A tap on the bar brings the whole taskbar up over the app; it goes back down a few seconds after you leave it, or when you switch apps.
- [ ] ★ A swipe up from the bottom edge brings it up too; ★ a second swipe up, from the whole taskbar, opens Start.
- [ ] With no app open (the desktop in front) the taskbar stays up.
- [ ] *Collapse the taskbar* off: the taskbar stays its normal (larger) self.

## Gestures
- [ ] ★ Drag a folder window's files, a Settings page, Start's All apps list, quick settings' lists or the notifications: they follow the finger; ★ a flick glides on and slows down.
- [ ] A finger put down during a glide stops it where it is.
- [ ] Tap opens a Start app, selects a file, flips a Settings switch; double-tap opens a file or folder.
- [ ] ★ Press and hold a file, a folder's empty space or a Start app: its menu opens.
- [ ] Swipe a toast sideways: it follows the finger and goes far enough to be dismissed; a short, slow swipe snaps back.
- [ ] Swipe a notification card in the notification center sideways: it fades as it goes and is dismissed (or slides back).
- [ ] Pinch out on a folder's files: the view grows a step at a time (details → tiles → cards → icons); pinch in shrinks it.
- [ ] Sliders (Settings, quick settings' volume and brightness), a folder's scroll bar and its column edges still drag with a finger.
- [ ] A pen and the mouse work as before (no gestures).

## Edge swipes
These need wexplorer as the shell, installed for everyone (the installer
turns off Windows' own edge swipes with the EdgeUI policy). While Explorer
runs, Windows gives swipes in from the edges to Explorer first; with *try
now* or a per-account install the policy is not set and the side edges
may not answer.
- [ ] ★ A swipe in from the right edge of the screen opens the notification center.
- [ ] ★ A swipe in from the left edge opens Task View.
- [ ] With the mouse, clicking at the very edge of the screen (a maximized app's scroll bar) reaches the app; the edges never get in the way of the mouse.
- [ ] With surface mode off, swipes in from the edges do nothing.

## Tablet layout
- [ ] ★ Start opens full screen above the taskbar, its content centred, with more pinned apps to a row; it still closes on Esc, on a tap on an app, and when another app comes to the front.
- [ ] ★ An app opened in surface mode (Notepad, a folder window, Settings) opens maximized; dialogs and fixed-size windows open as they are; windows already open are left alone.
- [ ] Tap Start's search box, a folder's address or search box, or a Settings text field: the touch keyboard comes up (not again if it is already up). *Touch keyboard* off: it does not.
