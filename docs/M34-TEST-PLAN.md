# M34 manual test plan: Start and the island, reworked

Start has four styles (Mosaic, Spotlight, Deck and Classic) with live
tiles, folders and groups, suggestions and rich search results. The
island has three looks (Liquid, Frost, Capsules) and rests as a sliver,
the glance or live.

CI automates the starred (★) items: the self-test's M34 stage. Its
screenshots (`m34-start-mosaic.png`, `m34-start-search.png`,
`m34-start-spotlight.png`, `m34-start-deck.png`,
`m34-island-glance-liquid.png`, `m34-island-card.png`,
`m34-island-glance-frost.png`, `m34-island-strip-capsules.png`) are in
the selftest-results artifact; the design tour adds `start-spotlight`,
`start-deck`, `island-glance`, `island-card` and `island-strip` in light
and dark mode.

## Before you start

- Open Settings > Start. *Style* lists Mosaic, Spotlight, Deck and
  Classic; *Live tiles* and *Suggestions* are on.
- Open Settings > Island. *With nothing to show* lists Auto, Sliver,
  Glance, Live and Hide; *Look* lists Liquid, Frost and Capsules.

## Mosaic

1. ★ Press Win: Start opens in under 100 ms with a *Today* group (the
   weather, the calendar, what plays, the system) and your pins under it
   in groups.
2. Right-click a pin > *Resize*: small, wide and large fit together with
   no gaps left inside a group.
3. Drag a pin onto another: they become a folder. Click it: the folder
   opens over Start; click its name to rename it, drag an app out, or
   press Esc to close it.
4. Drag a pin between two others: it moves there. Drop it on a group's
   title: it moves into that group. Right-click empty space > *New group*.
5. Play music: the media tile shows the title and its art, and its
   buttons work. The system tile's lines move once a second while Start
   is open, and stop when it closes.
6. Right-click a live tile > *Hide this tile*; bring it back from the
   *Live tiles* submenu on any tile.

## Spotlight and Deck

1. ★ Pick *Spotlight*: a big search box, the files you were in, apps
   suggested now (each says why), pins in group tabs and live cards at
   the bottom.
2. Open the same app at the same hour on a few days: it shows under
   *Suggested now* at that hour. Install an app: it shows as new.
3. ★ Pick *Deck*: a Now pane on the left with the time, what plays, what
   is next and three toggles (focus, dark mode, keep awake); each toggle
   works and stays lit while on.
4. Arrow keys move between every part; Enter opens, the menu key opens
   the menu.

## Search

1. ★ Type `note`: results come under headings; the first result is
   chosen and the preview shows its icon, what it is and its actions.
2. ★ Press Tab: the *Apps* filter is chosen and only apps stay. Shift+Tab
   goes back.
3. On an app, Ctrl+Shift+Enter runs it as administrator and Ctrl+P pins
   it; on a file, Ctrl+Shift+C copies its path (a note says so).

## Icons

1. Every app's icon sits centred on a plate of the same size, crisp, not
   stretched; apps without an icon show a symbol or their first letter on
   the same plate. Check at 100%, 150% and 200% scaling.

## The island

1. ★ Pick *Glance*: the island shows the time, the weather and what is
   next (the date with nothing next).
2. ★ Click it: it opens into a card with the date, the forecast, the next
   event and what plays with its buttons. ★ Click it again: it closes.
   Point away for a moment: it closes by itself.
3. Pick *Sliver*: a thin line; point at it and it grows into the glance,
   and shrinks back once the pointer leaves.
4. ★ Pick *Live* and *Capsules*, then start a timer and the stopwatch:
   they sit side by side, each in its own capsule. Click one: it opens.
5. ★ Pick *Frost* in light mode: light glass over the wallpaper with dark
   text; in dark mode, smoky glass with white text. *Liquid* glows at the
   rim in the colour of what plays.
