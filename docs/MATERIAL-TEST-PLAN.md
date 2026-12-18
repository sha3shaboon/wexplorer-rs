# Material shell manual test plan

These checks cover steps 1 and 2 of the Material redesign: the shell
and the folder windows. CI
automates the starred (★) items; its screenshots are in the
`selftest-results` artifact (`selftest-dev` and `selftest-shell`). The M1
to M10 plans still apply.

## Colour, type and motion
- [ ] Text is in Google Sans Flex and icons are Material Symbols, on a Windows with neither font installed.
- [ ] A new wallpaper changes the shell's colours at once: the Start button, toggles, sliders and cards take a colour from the picture.
- [ ] ★ The sparkle button in Start cycles the colour style (tonal spot, vibrant, expressive, fidelity, neutral) and writes `theme.scheme` to the config, keeping its comment.
- [ ] Dark and light still follow Windows; quick settings' *Dark mode* tile switches the shell at once.
- [ ] Hover and press on buttons, tiles and icons spring rather than snap; Start's pinned apps pop in one after another; notification cards slide in.
- [ ] With Settings > Accessibility > Visual effects > *Animation effects* off, everything appears at once and nothing moves.
- [ ] Idle CPU stays at 0% with Start, quick settings and the desktop clock showing (animations only run while something moves).

## Taskbar islands and weather
- [ ] ★ `taskbar.style = "islands"`: the weather, the apps and the status (tray, clock, bell) float as three rounded islands.
- [ ] `weather.city = "Lisbon, Portugal"` shows Lisbon's temperature and sky; an empty city uses Windows' location (when location services allow), and with no location or no network the weather island hides.
- [ ] Clicking the weather opens the week's forecast; `units = "fahrenheit"` switches units.
- [ ] `style = "bar"` and `"dock"` still work.

## Start
- [ ] ★ Start shows a greeting for the time of day with your name, a search pill, five columns of pinned apps and a side panel.
- [ ] The side panel has a today card (date and weather), a focus chip, *Jump back in* with your recently opened files (click one to open it) and round buttons for places, files and settings.
- [ ] Lock locks; Restart shows "Click restart again to restart now" and restarts only on a second click within four seconds; Power opens the power menu.
- [ ] Typing still searches; Esc closes; the keyboard reaches every button.

## Quick settings
- [ ] ★ Win+A: a header with the date and time, edit and settings buttons, pill tiles, brightness and volume sliders, and a footer with battery, cast and power.
- [ ] A tile turning on changes colour and gets squarer corners, smoothly.
- [ ] Dragging a slider changes brightness or volume; the thumb follows.
- [ ] With music playing, the media card shows the app, title and artist, its cover shape turns and the wave moves; pause makes the button round and stops the wave.
- [ ] Cast opens the Project page; Power opens the power menu.

## Notifications
- [ ] ★ Win+N: a header with the count of new notifications, *Clear all* and a Do not disturb button; each notification is a card with the app's mark, its age, title, body and action pills.
- [ ] The calendar is on its own card, with today in a coloured flower shape.
- [ ] Toast pop-ups use the same card.

## Desktop
- [ ] ★ In shell mode the desktop shows a big clock with the date, weather and focus chips, a today card, battery (on a laptop) and a focus circle; the icons stay clear of them.
- [ ] ★ Clicking the focus circle (or chip) starts a 25-minute timer whose ring fills; clicking again stops it. When it ends, Windows beeps and the circle says *Done* for a minute.
- [ ] The weather chip opens the forecast menu.
- [ ] ★ With more icons than fit beside the widgets (or after *View > Large icons*), the right column (today, battery, focus) gives way and the icons use the full width under the clock; with more still, the widgets hide. Icons never share a cell.
- [ ] Before the forecast arrives the today card says "Getting the weather…"; with `weather.enabled = false` it says "Weather is off".
- [ ] `desktop.widgets = false` hides the widgets and the icons use the whole desktop again. On a screen narrower than 800 DIPs the widgets hide by themselves.
- [ ] Desktop icons are tonal shapes: folders, drives, This PC, the Recycle Bin, apps and file types; pictures and videos keep their thumbnails.

## Files
- [ ] ★ A folder opens in the Cards view: a rail on the left (the *Files* mark, *New*, places, drives and a storage card), a round top bar with breadcrumbs and a search pill, and the folder in a rounded panel with a large title.
- [ ] ★ Folders come first as tinted cards, then files; pictures and videos show their thumbnail on the card, and files without one (or whose thumbnail Windows can't make) get shapes in their type's colours, never a cropped icon.
- [ ] ★ The chips (All, Folders, Images, Documents, Videos, Music) filter the folder; the cards come in staggered when the chip changes.
- [ ] ★ Selecting an item slides a tonal bar over the chips: "1 selected", a clear (×) button, and cut, copy, rename and delete (rename only for one item; paste only with something on the clipboard). Clearing the selection brings the chips back.
- [ ] On a narrow window the chips drop their icons before any chip is left out.
- [ ] The cards/details toggle switches views; *View* still offers tiles and the icon sizes.
- [ ] Hovering a card or a rail row fades its highlight in; with Windows' animation effects off, nothing moves.
- [ ] ★ This PC shows the drives in groups with usage bars; the storage card in the rail opens This PC.
- [ ] The tabs strip appears with a second tab (Ctrl+T) and goes when only one is left.
- [ ] Dark mode: the rail, panel and cards follow the apps' mode.
- [ ] Narrator reads the chips and the view toggle as toggle buttons with their state.
