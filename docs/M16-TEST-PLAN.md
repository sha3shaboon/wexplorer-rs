# M16 manual test plan

M16 fills the shell gaps that were left: a taskbar set up per monitor,
richer notifications, snap assist and snap groups, and Bluetooth and
Cast in quick settings. CI automates the starred (★) items: they are
checks in `report.json` in the `selftest-results` artifact, and the
screenshots `m16-` show each one as the test left it. The CI machine has
no Bluetooth adapter and no wireless display, so those parts need a real
PC.

## Per-monitor taskbars
- [ ] ★ Settings → Taskbar → Monitors lists each monitor. Its chips set
  that monitor's edge (Same, Bottom, Top, Left, Right), its style (Same,
  Islands, Bar, Dock), and whether it has a taskbar, a clock and a search
  button. Each change applies at once.
- [ ] ★ A monitor set to Top and Bar with no clock and no search gets
  exactly that, while the main monitor keeps its own settings.
- [ ] ★ Turning off a monitor's taskbar removes it, and its windows show
  on the main taskbar. *Same* puts the main settings back.
- [ ] Unplug and plug in a monitor: its bar comes back with its own
  settings, which are kept in `[taskbar.monitors.<display>]`.

## Notifications
- [ ] ★ A toast with a header (for example from Teams or an app built on
  toast headers) is grouped under that header in the notification
  center, named "Header · App".
- [ ] ★ Success and critical buttons are drawn green and red, on the
  pop-up and in the center.
- [ ] ★ A toast with a progress bar bound to data (a download in Edge, an
  app update in the Store) moves as the app updates it. In CI the bound
  value is read from Windows' toast history. Check on a real PC that it
  follows another app's updates too.
- [ ] An indeterminate progress bar animates.

## Snap assist and snap groups
- [ ] ★ Snapping a window to a half (Win+Left, or dragging it to an
  edge) offers the other windows in the empty half. Choosing one fills
  that half. Esc, or a click outside, leaves the half empty.
- [ ] ★ The two windows form a snap group. Alt+Tab shows them as one entry,
  "A + B", with both thumbnails, and choosing it brings both back.
- [ ] ★ After minimizing both, the taskbar button's menu has *Snap group:
  A + B*, and its tooltip says so. Either way brings the group back in its
  halves.
- [ ] Moving or resizing either window out of its zone breaks the group.
  So does closing it.
- [ ] Layouts with three or four zones (Win+Z) offer windows for each
  empty zone in turn.
- [ ] Settings → Multitasking → *Snap assist* turns the offer off.

## Bluetooth
- [ ] ★ The Bluetooth tile has a chevron that opens the Bluetooth page.
  Without an adapter it says "No Bluetooth adapter". With the radio off
  it says "Bluetooth is off", and the switch in the header turns it on.
- [ ] Paired devices are listed first, connected ones marked, each with
  its kind (headphones, mouse, keyboard, controller, phone...). Devices
  nearby appear while the page is open.
- [ ] Pair a device. If it asks for a PIN, the PIN is shown on the page
  (compare it, or type it on a keyboard). It moves to the paired list.
- [ ] Headphones or a speaker: *Disconnect* and *Connect* work, and the
  audio output follows.
- [ ] *Remove* unpairs a device. The tile's subtitle names a connected
  device.

## Cast
- [ ] ★ The Project page lists PC screen only, Duplicate, Extend and Second
  screen only, followed by the wireless displays Windows knows.
- [ ] On a PC with Miracast and a receiver (a TV, a dongle): choosing it
  connects and the screen appears there. Choosing it again disconnects.
  If connecting from here isn't possible, the page says so and *Display
  settings* opens Windows' own way.
