# M10 manual test plan

These checks cover the look and feel. CI automates the starred (★)
items in both dev and shell mode; its screenshots are `m10-*.png` in the
`selftest-results` artifact. The M1 to M9 plans still apply.

## Light, dark and the accent colour
- [ ] Settings > Personalization > Colors > *Choose your mode* = Dark: the taskbar, Start, menus, flyouts, notifications and the desktop's menus turn dark at once, with no restart.
- [ ] *Custom* mode with Windows dark and apps light: the shell is dark and folder windows are light.
- [ ] A new accent colour (Settings > Colors > Accent color) shows at once on Start's selection, the toggles in quick settings, the dots under running apps and the selected row in folder windows.
- [ ] Text on accent-coloured fills stays readable with a very light accent (yellow) and a very dark one (navy).
- [ ] Quick settings stays open while you flip *Dark mode* in it, and restyles in place.
- [ ] ★ `theme.mode = "dark"` or `"light"` in the config forces one mode everywhere; `"auto"` follows Windows again.
- [ ] An uncommented colour in `[theme]` (for example `accent`) wins over Windows' colour in both modes.
- [ ] High contrast still takes over every colour (M8).

## Glass
- [ ] ★ The taskbar (bar and dock), Start, quick settings, the calendar, notifications, menus, the run box and folder windows show a blurred, slightly more colourful copy of the wallpaper through a thin tint, with a lit top edge and a sheen.
- [ ] Glass shows with Settings > Personalization > Colors > *Transparency effects* off, and in a VM with no graphics acceleration.
- [ ] A new wallpaper (Settings > Personalization > Background) shows through glass at once. So does a monitor being added or removed, and *Refresh* on the desktop menu.
- [ ] Text stays readable over a very bright wallpaper and a very dark one, in both modes.
- [ ] `theme.transparency = "off"` makes every surface solid; `"auto"` follows *Transparency effects*.
- [ ] `theme.glass = 0` is almost solid; `1` is the most glass.
- [ ] `theme.glass_source = "system"` leaves the blur to Windows (it needs *Transparency effects*): `taskbar.backdrop` and `[files] backdrop` then choose acrylic, blur, Mica or none.

## Taskbar and dock
- [ ] Start, search and the app buttons are centred; `alignment = "left"` puts them on the left.
- [ ] The search button opens Start with the search box focused.
- [ ] Running apps have a dot under their icon, which widens for the active one; `indicator_style = "line"` gives lines.
- [ ] ★ `style = "dock"`: the taskbar becomes a rounded pill sized to its content, centred above the screen's bottom edge, and maximised windows stop above it.
- [ ] Opening and closing apps resizes the dock and keeps it centred. The tray, clock and notification count stay inside it.
- [ ] Switching back to `style = "bar"` restores the full-width bar and the work area.

## Folder windows
- [ ] ★ There is only one title bar: tabs on the left, minimise/maximise/close on the right, and no Windows caption above them.
- [ ] Dragging the empty part of the tab row moves the window. A double-click maximises it. Hovering maximise shows Windows' snap layouts. Every edge and corner resizes, including the top.
- [ ] Maximised, nothing is cut off at the top, and the close button reaches the screen's corner.
- [ ] The navigation pane shows the wallpaper through frosted glass. Moving the window moves the blurred picture with it, as Mica does.
- [ ] *Quick access* and *This PC* collapse and expand with their chevrons. Narrator reads them as expandable tree items and can expand and collapse them.
- [ ] *Settings* at the bottom of the pane opens the config. The ⋮ button opens the options menu.
- [ ] The command bar: *New ▾* (Folder, Text document), Cut/Copy/Paste/Rename/Delete, *Select ▾* (all, none, invert), *View ▾*, *Sort ▾*, *More ▾* (copy path, properties, terminal, preview, hidden items).
- [ ] ★ This PC opens as tiles, grouped into *Folders (n)*, *Devices and drives (n)* and, with a mapped drive, *Network locations (n)*. Desktop, Documents, Downloads, Music, Pictures and Videos are listed.
- [ ] ★ Each local drive shows a usage bar and "X free of Y". A drive 90% full or more shows a red bar.
- [ ] Leaving This PC from tiles goes back to details if the window was in details before. Picking a view while in This PC keeps that view.
- [ ] Arrow keys move between groups (Down from the last row of Folders goes to the first drive). Rubber-band selection works across groups.
- [ ] ★ Copying a big folder (several GB) shows the progress card after a moment: the percentage, "Copying to …", a speed graph, time remaining and *Cancel*.
- [ ] ★ *Cancel* stops the copy ("Cancelling…"), and the card goes away.
- [ ] Deleting many files shows the same card.

## Start
- [ ] The *All apps ›* and *More ›* pills are outlined and highlight on hover. *More ›* opens the Recent items folder.
- [ ] Pinned shows six columns; Recommended shows two.
- [ ] ★ The footer shows your account picture (as chosen in Settings > Accounts), your name and your Microsoft account address (or "Local account"), then Documents, Downloads, Pictures, File Explorer, Settings and power. Each opens what it shows.
- [ ] Without an account picture, your initials show in an accent circle.
- [ ] Narrator reads the footer buttons by name.

## Quick settings
- [ ] The brightness and volume sliders have a light thumb in an accent ring; muted volume shows grey.

## Speed
- [ ] ★ Idle CPU stays below 1%. The first frame and Start's open time stay as in M9 (see the self-test report).
