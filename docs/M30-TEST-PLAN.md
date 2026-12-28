# M30 manual test plan: tiling

wexplorer can tile every window, on every virtual desktop and monitor,
the way i3 does on Linux, with i3's default keys and Win as `$mod`. It is
off until you turn it on: one switch for everything (Win+Shift+E,
Settings > Multitasking > Tiling, or *Tiling on or off* in the palette).

Four layouts, switchable per desktop with Win+Shift+W:

- **Manual splits** (the default): i3's tree. New windows open beside
  the focused one. Win+H and Win+V choose the direction of the next
  split. Win+W and Win+S make a container tabbed or stacked, and Win+E
  turns it back into a split.
- **Scrolling columns**: a strip of columns wider than the screen.
  Moving the focus scrolls it, and so does Win+wheel or a sideways
  touchpad swipe while Win is held.
- **Main and stack**: one large window, the rest in a column beside it.
- **Spiral**: each window takes half of what is left.

How it fits together:

- Each monitor of each virtual desktop is its own space. A window joins
  the space that had the focus when it opens, and leaves when it closes,
  minimises or hides. Moved to another desktop, it goes with that
  desktop.
- Dialogs, tool windows, pop-ups, windows that can't be resized and a
  short list of known apps float. `[[tiling.rule]]` entries in
  `config.toml` decide the rest.
- Windows are placed by their visible frame, so they meet gap to gap.
  Placing is asynchronous, so a hung app can't stall the shell.
- A background tab or a column out of view goes behind the others,
  never off the screen, so nothing is lost if the shell stops.
- Turning tiling off puts every window back where it was before.

CI automates the starred (★) items: the self-test's tiling stage drives
three windows of a test client with the real keyboard hook and the real
mouse.

## Keys

| Keys | What they do |
|---|---|
| Win+Shift+E | Tiling on or off |
| Win+Enter | A terminal (`[tiling] terminal`; PowerShell without Windows Terminal) |
| Win+D | The palette, to launch an app |
| Win+J, K, L, ; or the arrows | Focus left, down, up, right (Win+L still locks: use Win+Up) |
| Win+Shift+J, K, L, ; or the arrows | Move the window left, down, up, right |
| Win+H, Win+V | The next window splits the space side by side, or one above the other |
| Win+F | Full screen |
| Win+W, Win+S, Win+E | Tabbed, stacked, split again |
| Win+Shift+Space | Float the window, or tile it again |
| Win+Space | Focus between floating and tiled windows |
| Win+A | Focus the container round the window |
| Win+1 to Win+0 | Virtual desktop 1 to 10 (made when needed) |
| Win+Shift+1 to Win+Shift+0 | Send the window to that desktop |
| Win+R | Resize mode: the arrows or J K L ; resize, Enter or Esc ends it |
| Win+Shift+Q | Close the window |
| Win+Shift+C, Win+Shift+R | Reload the config; arrange everything again |
| Win+Shift+W | The next layout for this desktop |

While tiling is on, these keys replace Windows' own meanings (Win+D,
Win+E, Win+R and the others). Turning tiling off gives them back.

## Before you start

- Open four or five ordinary windows: Notepad, Files, a browser,
  Settings. Keep one dialog handy (Notepad's *Save as*).
- With two monitors, test on both. Some steps need virtual desktops.
- `%LOCALAPPDATA%\wexplorer\wexplorer.log` says what tiling took and
  why something floats.

## Turning it on and off

1. ★ Press Win+Shift+E. Every window tiles side by side with even gaps,
   and an accent outline goes round the window in front. A note says how
   to turn it off.
2. ★ Press Win+Shift+E again. Every window goes back where it was.
3. Turn it on from Settings > Multitasking > Tiling, then from the
   palette (*Tiling on or off*). Both behave like the key.
4. Sign out and in with tiling on. It comes back on, and arranges the
   windows that open at sign-in.

## The tree

1. ★ Win+Left and Win+Right move the focus, and the outline follows.
2. ★ Win+Shift+Right moves the window one place right. At the right
   edge, it goes to the monitor beside, if there is one.
3. Win+V, then open a window: it opens under the focused one. Win+H,
   then open another: it opens beside it.
4. ★ Win+W: the container becomes tabs, with a title bar of tabs above
   it. ★ Click another tab: its window comes up. A middle click closes
   it, and the wheel steps through the tabs. Narrator reads the bar as a
   tab list.
5. Win+S: the same, stacked one title above another.
6. ★ Win+E: back to a split. Win+E again flips its direction.
7. Win+A, then Win+Shift+Right: the whole container moves.
8. Win+F: full screen, over the taskbar. Win+F again comes back.

## The other layouts

1. ★ Win+Shift+W: *Scrolling columns*. Columns are half the screen
   wide (`column_width`). Moving the focus past the edge scrolls the
   strip.
2. ★ Hold Win and turn the wheel, or swipe sideways on a touchpad: the
   strip scrolls. Letting go of Win opens nothing: not wexplorer's Start,
   and, with Explorer gone, not Windows' own Start or Search either.
3. ★ Win+Shift+W: *Main and stack*. The main window takes
   `master_ratio` of the screen.
4. ★ Win+Shift+W: *Spiral*. The first window takes half, the next half
   of the rest, and so on.
5. ★ Win+Shift+W once more: back to *Manual splits*.

## Floating

1. ★ Win+Shift+Space floats the window in front: it stays where it is,
   above the others, and they fill its space. ★ Win+Shift+Space again
   tiles it.
2. Open *Save as* in Notepad: it floats over Notepad, and nothing
   moves.
3. Add a rule and save the config:

   ```toml
   [[tiling.rule]]
   exe = "calc.exe"
   float = true
   ```

   Open Calculator: it floats.
4. Win+Space moves the focus between floating and tiled windows.

## The mouse

1. ★ Drag a tiled window by its title bar onto another: the two swap.
   Onto a window on another monitor: it joins that monitor.
2. Drag it and let go over empty space on the same monitor: it goes
   back to its tile.
3. ★ Drag the edge between two windows: the split moves.
4. Drag a floating window anywhere. It stays where you leave it, and the
   outline comes back round it.

## Resize mode

1. ★ Win+R: the outline turns the caution colour and a note says what
   to press.
2. ★ Right and Left grow and shrink the window, and Up and Down do the
   same for its height.
3. ★ Enter or Esc ends it, and the outline goes back to the accent.

## Desktops

1. ★ Win+Shift+2 sends the window to desktop 2, made if needed. The rest
   close up.
2. ★ Win+2 goes there: the window fills the screen. ★ Win+1 comes back.
3. Move a window to another desktop in Task View: it tiles there.
4. ★ Move it back: it tiles here again.

## Closing, reload, restart

1. ★ Win+Shift+Q closes the window in front. The rest close up.
2. Change `gaps_inner` in the config and save. Gaps change at once. So
   does Win+Shift+C.
3. Win+Shift+R arranges everything again from scratch.

## What to watch for

- A window that won't go where it's put (some apps keep a minimum size),
  or keeps jumping: note the app, and whether a float rule helps.
- An app that hangs while tiling: the rest should go on moving.
- Changing the display (resolution, a monitor plugged in or out): every
  window lands on a monitor that is there.
