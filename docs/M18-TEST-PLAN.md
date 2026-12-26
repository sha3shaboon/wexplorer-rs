# M18 manual test plan

M18 adds widgets: a board on the desktop and a second one in a panel
that Win+W opens. CI automates the starred (★) items: they are checks in
`report.json` in the `selftest-results` artifact, and the screenshots
`m18-` show each one as the test left it. The stage tries the widgets on
the desktop's board in shell mode and on the panel's in dev mode, which
has no desktop. The design tour adds
`tour-*-widgets` and `tour-*-widgets-panel`.

## The desktop board
- [ ] ★ The board sits at the top right of the main monitor, right of the
  icons, which never sit under it (`desktop_widgets` in shell mode).
- [ ] With many icons the board narrows to two columns, then goes, so
  every icon keeps a cell of its own.
- [ ] Settings › Widgets › Desktop columns (2–4) widens the board at once.
- [ ] Settings › Personalization › Desktop widgets off hides the clock,
  chips and board.
- [ ] An empty board gives its room to the icons; right-click on the
  desktop › Widgets › Add widget brings it back.

## Editing
- [ ] Right-click on a widget: Size, its own options, Add widget, Edit
  widgets, Widget settings, Remove widget.
- [ ] ★ Size › Small/Medium/Large resizes it; the others move out of its
  way and close up again (`widgets_resize`).
- [ ] Edit widgets outlines every widget with a remove button and shows
  Add widget and Done above the board; Esc or Done ends it.
- [ ] ★ In edit mode a widget drags to another cell, with the cell it
  will land in shown under it (`widgets_drag`).
- [ ] The boards are kept in `%APPDATA%\wexplorer\widgets-desktop.json`
  and `widgets-panel.json` and come back after a restart.

## The widgets
- [ ] Today: the date and the weather; the large size lists today's
  events. A click opens the calendar.
- [ ] Battery (on a laptop): charge and whether it is plugged in.
- [ ] Focus: starts and stops a 25-minute session; the ring runs down.
- [ ] ★ System monitor: processor, memory, GPU, disk and network, with a
  minute's graph each, updated every second while it shows; Show picks
  the meters (`widgets_meters`). Nothing is sampled while none shows.
- [ ] ★ Notes: click and type; Enter starts a new line, Up/Down/Home/End
  move by line, the wheel scrolls. The note is a Markdown file in
  `%APPDATA%\wexplorer\notes` (`widgets_note_typing`).
- [ ] ★ To do: Add a task, Enter adds it; its box ticks it; the × removes
  it; Show done items and Clear done items (`widgets_todo_add`, `widgets_todo_tick`).
- [ ] ★ Agenda: events from the calendar links in Settings › Widgets
  (https or webcal, as iCalendar: Google Calendar's secret address,
  Outlook's published calendar) and from Windows' calendars when Windows
  allows; repeating events, exceptions and time zones come out right. It
  answers with events or why there are none (`widgets_agenda_answers`).
- [ ] ★ World clocks: the cities in Settings › Widgets (`London; New
  York; Tokyo`, or `Home = Pacific Standard Time`), as faces or a list,
  with how far ahead each is (`widgets_world_clocks`).
- [ ] Now playing: the title, artist and album art of what plays, with
  previous, play/pause and next.
- [ ] Photo frame: pictures from Pictures (or the folder in Settings ›
  Widgets), changing every few minutes; hover for its name and Next;
  a click opens it.

## The panel (Win+W)
- [ ] ★ Win+W opens the panel at the left of the main monitor with the
  time, the date and Edit, Add and Settings buttons; its widgets are
  readable by Narrator (`widgets_panel_opens`).
- [ ] ★ Esc, Win+W or a click elsewhere closes it (`widgets_panel_closes`).
- [ ] A board taller than the panel scrolls with the wheel.
- [ ] Settings › Widgets › Widgets panel off leaves Win+W to Windows.
