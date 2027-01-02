# M35 manual test plan: the island's pages and drops

A click on the island's glance opens its **pages**: Shelf, Clipboard,
Day, Prayer times, Now playing, Focus, Devices, Scratch note and System.
There are three layouts: **Tabs** (a row of tabs over the page), **Deck**
(cards you turn, with the next one peeking out) and **Rail** (a capsule
of page icons beside the page). Dragging files to the island opens it
into places to drop them: keep them on the shelf, share them, copy their
paths, move them, zip them, or convert or halve pictures. These come in
three layouts too: **Four drops**, **Halves and a row** and **Fan**.

CI automates the starred (★) items in the self-test's M35 stage. Its
screenshots (`m35-hub-<layout>-<page>.png` for each layout and page,
`m35-hub-note-typing.png`, `m35-drop-drops.png`, `m35-drop-group.png`,
`m35-drop-halves.png` and `m35-drop-fan.png`) are in the
selftest-results artifact. The design tour adds `island-hub`,
`island-hub-deck`, `island-hub-rail`, `island-drop` and
`island-drop-fan`, in light and dark mode.

## Before you start

- Open Settings > Island. *Pages* is on, *Pages' layout* lists Auto,
  Tabs, Deck and Rail, and there is one switch for each page. *Drop
  files on the island* is on, and *Drop layout* lists Auto, Four drops,
  Halves and a row, and Fan. Auto follows the look: Liquid gives Tabs,
  Frost gives Deck and Capsules gives Rail.
- Set *With nothing to show* to Glance.

## Pages

1. ★ Point at the island, then click it. The pages open on the first
   page that is switched on. In Settings, a page that is switched off
   does not appear.
2. ★ In each layout, move between the pages with the tabs, the deck's
   arrows, the rail's icons, the dots at the foot and the mouse wheel.
   The island changes size to fit each page, with no jump.
3. ★ Move the pointer away. After a moment the island closes back to the
   glance.
4. Shelf: drop something on the shelf; it shows here. Click an item to
   open it.
5. Clipboard: copy three things; the newest comes first. Click one to
   copy it again.
6. Day: the sun sits on its arc at the right time of day, with sunrise,
   sunset, the weather and your next event.
7. Prayer times: set *Place* to your coordinates (or leave it empty to
   use the weather's place). The five times match your local timetable
   to within a minute or two, and the next prayer is highlighted. Try
   other methods, Asr schools and adjustments. With *Banner at prayer
   time* on, a banner drops in when a time comes. *Sound* plays a chime
   or your own file; none is shipped.
8. Now playing: play music. The art, the title and the controls work.
9. Focus: start a focus session from here; the timer shows on the glance.
10. Devices: connect Bluetooth headphones; their battery shows.
11. ★ Scratch note: click it and type. What you type stays after a
    restart (in `%APPDATA%\wexplorer\notes\island.md`). Esc or a click
    elsewhere stops typing.
12. System: the processor, memory and network lines move once a second
    while the page is open, and stop when it closes.

## Drops

1. ★ Drag two files from Files toward the island. Before you reach it,
   it opens into its targets.
2. ★ Four drops: rest the pointer on *Path · Move* for a moment. It opens
   into *Copy path*, *Move to…* and up to three folders you moved things
   to lately. *Back* returns to the four drops.
3. ★ Drop on *Copy path*: the paths are on the clipboard, one per line,
   and a banner says so.
4. ★ *Keep*: the files go on the shelf and the shelf does not open.
5. *Share*: Windows' share sheet opens. Pick an app; the banner names it.
   Cancel; the banner says nothing was changed.
6. ★ *Move to…*: pick a folder and the files move there. Drag more files
   in: that folder now has its own target.
7. ★ *Tools*: *Zip* makes a zip beside the files; *Convert* turns JPGs
   into PNGs and other pictures into PNGs; *Resize* makes half-size
   copies named "(50%)". The originals are kept.
8. ★ Halves and a row: Keep and Share are the two halves, and the rest
   are a row of chips under them.
9. ★ Fan: the capsules fan out from the island, and you only need to come
   close to one.
10. Drag text or a link: only the targets that make sense show.
11. Drag across the island without dropping: it closes when you let go
    elsewhere, or soon after the pointer leaves.
12. With *Drop files on the island* off, a drag over the island does
    nothing.
