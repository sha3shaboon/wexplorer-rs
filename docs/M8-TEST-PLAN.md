# M8 manual test plan

This plan covers taskbars on several monitors, UI Automation (Narrator and
other screen readers), high contrast, right-to-left layout and motion. CI
automates the starred (★) items on every push, in both modes. The CI VM
has one monitor, so the multi-monitor items run against a *simulated*
second taskbar. Check them again on real monitors. The M1 to M7 plans
still apply.

## Taskbars on every monitor
- [ ] With two or more monitors, each one has a taskbar (`all_monitors = true`). Maximized windows on every monitor stop at their taskbar.
- [ ] Every taskbar has Start, and Start opens on that monitor. Each taskbar has its own clock when `clock_on_all = true`. The tray stays on the main taskbar.
- [ ] ★ `buttons_on = "all"`: every taskbar shows every window.
- [ ] ★ `buttons_on = "main_and_own"`: the main taskbar shows every window. The others show only the windows on their own monitor.
- [ ] ★ `buttons_on = "own"`: each taskbar shows only its own monitor's windows.
- [ ] ★ Drag a window to the other monitor (or press Win+Shift+Left/Right). Its button moves to that monitor's taskbar.
- [ ] Plug in or unplug a monitor, or change the layout in Settings > Display. Taskbars come and go. No taskbar is left over, and none goes missing.
- [ ] Monitors with different scaling (100% and 150%): each taskbar is sharp and sized for its own monitor.
- [ ] A fullscreen video on one monitor hides only that monitor's taskbar.
- [ ] `all_monitors = false`: only the main monitor has a taskbar.

## UI Automation (Narrator, NVDA, Accessibility Insights)
- [ ] ★ Narrator (Ctrl+Win+Enter) or Accessibility Insights sees the taskbar as a pane named "Taskbar". Inside are Start, a button per window with the window's title, the tray icons, the clock with time and date, and "Show desktop".
- [ ] ★ Hovering or touching an element reads the element under the pointer, such as Start.
- [ ] ★ Invoking Start (Narrator: Caps Lock+Enter on Start) opens Start.
- [ ] ★ Start reads its search box ("Search apps, settings and documents"), the pinned apps and the recommended items. ★ Typing into the search box through UIA searches.
- [ ] Arrow keys in Start, menus, the file manager and on desktop icons move the Narrator focus with them, and each item is read.
- [ ] ★ Quick settings: tiles read as toggle buttons with on/off, and ★ toggling one works. The volume and brightness sliders read their level, and Narrator can change it.
- [ ] ★ Context menus read every item, with its shortcut. Submenus read as expandable.
- [ ] The notification center reads each notification with its app. Toasts, the OSD, Alt-Tab, Task View and the run box are read too.
- [ ] The file manager reads its address bar, navigation pane, items (with their sizes) and tabs.
- [ ] Inspect or Accessibility Insights shows every element with a bounding rectangle that matches what is on screen, at any scaling.

## High contrast
- [ ] ★ Turn on a contrast theme (Settings > Accessibility > Contrast themes, or Left Alt+Left Shift+Print Screen). Within a second the taskbar, Start, menus, quick settings, the notification center and the file manager use the theme's colors, with no acrylic or mica.
- [ ] Each contrast theme (Aquatic, Desert, Dusk, Night sky) shows its own colors. Text and its background always contrast.
- [ ] Turning the theme off brings the normal look back without a restart.
- [ ] ★ `high_contrast = "on"` / `"off"` in `[accessibility]` forces it either way.

## Right to left
- [ ] With an Arabic or Hebrew display language (or `direction = "rtl"`), ★ the taskbar is mirrored: Start and the window buttons on the right, the clock and tray on the left.
- [ ] Menus open leftwards from where they are invoked. Their items are mirrored (text on the right, submenu arrows pointing left), and submenus open to the left.
- [ ] With `[start] align = "left"`, Start opens at the right edge.
- [ ] Arabic and Hebrew text lays out right to left, and mixed text (numbers, Latin names) is ordered correctly.
- [ ] `direction = "ltr"` keeps the normal layout under an RTL language.

## Motion
- [ ] ★ Start, quick settings and the notification center rise from the taskbar (they drop from it with a top taskbar). Menus lift slightly, toasts slide in from the side, and task view and the OSD fade in. Each takes about a quarter of a second, and none of them delays the first click.
- [ ] Pressing the volume key repeatedly does not restart the OSD animation.
- [ ] ★ Turn off Settings > Accessibility > Visual effects > Animation effects, or set `animations = "off"`. Surfaces then appear at once.
- [ ] ★ In high contrast there are no animations unless `animations = "on"`.
- [ ] Alt-Tab never animates, so switching stays instant.
