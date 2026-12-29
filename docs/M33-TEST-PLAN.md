# M33 manual test plan: a taskbar of our own, clean edges

Three new taskbar styles (lens, shelf, rail) sit next to islands, bar and
dock. See-through taskbars and pop-ups have no frame line. Our apps open
with their content drawn and close without a ghost. Maximized windows
fill the work area.

CI automates the starred (★) items: the self-test's M33 stage, in dev
mode and again with Explorer stopped. Its screenshots (`m33-lens.png`,
`m33-shelf.png`, `m33-rail-rest.png`, `m33-rail-grown.png`,
`m33-islands.png`, `m33-files-maximized.png`,
`m33-notepad-maximized.png`) are in the selftest-results artifact.

## Before you start

- Open Settings > Taskbar. The *Style* choice lists all six styles, and
  each monitor's row on the *Monitors* card has a chip for each one.

## Lens

1. ★ Pick *Lens*: the taskbar becomes one capsule centred above the
   bottom edge, holding Start (a ring with an accent dot), search, the
   apps, and a chip with the temperature, the tray, the status icons, the
   clock and the bell.
2. Switch between two apps: a soft accent glow glides from one to the
   other under the app in front. With animations off it jumps.
3. Put the taskbar on the left or right edge: the lens runs down the side.
4. ★ No thin line around the capsule's window (DWM's border is off).

## Shelf

1. ★ Pick *Shelf*: there is no bar. A soft shade rises from the screen's
   bottom edge, the time (big) over the date and the temperature at the
   start, Start, the apps and search in the middle, the tray, the status
   icons and the bell at the end.
2. The app in front stands a little higher, with an accent line under
   it; other running apps have a short line.
3. Try it on a light and a dark wallpaper, in light and dark mode: the
   text stays readable on the shade.
4. A new notification shows as an accent dot on the bell, not a count.

## Rail

1. ★ Pick *Rail*: the taskbar rests as a thin strip with a short line in
   each running app's colour (a longer one for the app in front).
   Maximized windows reach almost to the bottom of the screen.
2. ★ Move the pointer onto it: it grows into a full bar with the apps'
   icons and titles, each with a line in its colour.
3. ★ Move the pointer away: it rests again after a moment. It stays up
   while Start, a menu or a flyout is open from it.
4. Win, Win+T and a click on the strip bring it up too.

## Frames and ghosts

1. ★ Islands: no thin line around the taskbar's islands or across the
   screen's bottom edge, in light and dark mode.
2. ★ Open and close quick settings, the calendar, the notification
   centre, Start and a right-click menu: no outline is left behind while
   they fade in or out.
3. ★ Open Files, Settings, Task Manager, Media and Downloads: each opens
   with its content, not an empty or black frame. Close each: it goes at
   once, with no empty outline fading after it.

## Maximize

1. ★ Maximize a Files window and Notepad: each fills the screen above the
   taskbar exactly, with no gap and no black strip along any edge.
2. Do the same with a Store app (Calculator, Settings) and a browser, and
   note any app that leaves black edges or a gap: say which app, which
   style and which edge.
