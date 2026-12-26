# New look: test plan (0.23)

Automated: the *Design tour* workflow screenshots every surface in dark
and light on each push (artifact `design-tour`); the full self-test
still runs every surface in CI.

On a real Windows 11 PC, in dark and then light mode (Settings >
Personalization > Colors), with a colourful wallpaper:

- [ ] Text is in Segoe UI Variable; small labels look crisp, not bold.
- [ ] Icons on the taskbar, in Start, quick settings and the
      notification center are thin lines; a tile that is on shows a
      filled icon on the accent.
- [ ] Pinned apps, taskbar buttons and notifications show each app's own
      icon with nothing behind it (`theme.app_icons = "symbols"` brings
      back line symbols on quiet squares).
- [ ] Glass surfaces show the blurred wallpaper, a single soft shadow
      and a thin rim lit at the top; nothing on them has its own shadow.
- [ ] The accent follows the wallpaper (or Windows' accent with
      `theme.color_source = "accent"`) and appears only on things that
      are on, chosen or the main action.
- [ ] The wallpaper is Liquid: the dark picture in dark mode, the light
      one in light, swapping when the mode changes; Settings > Personalization
      > Wallpaper > Windows' wallpaper brings back your own.
- [ ] Desktop names and the clock read on both (dark ink on the light one).
- [ ] Weather symbols and folders are a warm amber in both modes.
- [ ] Nothing anywhere is a scalloped blob.
- [ ] High contrast (left Alt + left Shift + Print Screen) still draws
      every surface in the system colours.
