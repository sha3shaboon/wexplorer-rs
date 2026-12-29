# M32 manual test plan: customization

Settings > Personalization edits every part of the look live; themes
bundle a look into one file; icon packs replace folder, file and shell
icons; and the wallpaper can change by mode and time of day, loop a
video, or run a shader.

CI automates the starred (★) items: the self-test's M32 stage, in dev
mode and again with Explorer stopped. The live wallpaper steps need the
desktop, so they run only with Explorer stopped; the video step also
needs Media Foundation and the bundled ffmpeg's H.264 encoder to make its
test video, and says so in the log when either is missing.

## Before you start

- Open Settings > Personalization.
- `%LOCALAPPDATA%\wexplorer\wexplorer.log` names each theme applied,
  installed or saved, the icon pack in use, and when a live wallpaper
  moves or rests and why.

## The look, live

1. Pick a *Light mode accent* swatch while in light mode: buttons,
   switches and highlights change at once. Do the same in dark mode.
2. Pick *Light mode surfaces* and *Dark mode surfaces*: the taskbar,
   menus and windows take the colour, and their text stays readable.
3. *Glass tint* washes a colour into the glass; *Tint strength* sets how
   much.
4. ★ Move *Corners* to 0 (square) and 1.5 (rounder): every surface's
   corners follow without a restart.
5. Choose another *Font*, and move *Text size* from 90% to 120%: all text
   follows, symbols keep their size.
6. Every setting you changed shows a reset button (↶); it puts that one
   setting back and comments its line out of `config.toml`.

## Themes

1. ★ The Themes card lists your look now and the six built-in themes,
   each drawn in its own colours and corners.
2. ★ Click *Graphite*: the look changes, and its tile shows a tick.
3. ★ Change the corners and text size, then *Save as theme*: a
   `.wextheme` file is written where you chose.
4. ★ Open that file from Files (or run `wexplorer --theme FILE`): Settings
   opens on Personalization, the theme lands in
   `%APPDATA%\wexplorer\themes`, is applied, and a line says so.
5. ★ Open a file that is not a theme (rename a text file to `.wextheme`):
   it is refused with a line saying why, and the look stays.
6. ★ Click the *wexplorer* theme: every look setting goes back to its
   default.
7. A theme that names a wallpaper, video or icon pack carries the file in
   the `.wextheme`; after installing it, they are used from the theme's
   folder.

## Icon packs

1. ★ Make a folder with `folder.svg` and `file.svg` and type its path in
   *Icon pack*: Files and the desktop draw those pictures for folders and
   for files without a picture of their own, at once.
2. Add `folder-documents.svg`, `drive.svg`, `pdf.png`: Documents, drives
   and PDFs get them. Programs and shortcuts keep their own icons, and
   pictures keep their thumbnails.
3. ★ Add `ui/file_open.svg`: the Themes card's *Open theme file* button
   draws it in place of its symbol, in the button's colour.
4. ★ Clear *Icon pack*: Windows' icons come back.

## Wallpapers

1. Set *Dark mode picture*: switching to dark mode shows it, and light
   mode shows the wallpaper again.
2. Set *Pictures by time of day* to a folder with `00-00.jpg` and a
   picture named a minute or two from now: the desktop changes when that
   minute comes, and the glass follows.
3. ★ Set *Moving wallpaper* to *Shader*: Aurora moves at about 30 frames
   a second, in your accent colour.
4. With *Follow the pointer* on, the shader leans toward the pointer.
   With *Move with music* on, it brightens with what is playing.
5. ★ Maximize a window over the desktop: the wallpaper rests on its last
   frame (the log says "resting (covered)"). Restore the window: it moves
   again. A full-screen video or game rests it too.
6. Turn on battery saver (or unplug, with *Keep moving on battery* off):
   it rests. Lock the PC: it rests until you sign back in.
7. ★ Set *Moving wallpaper* to *Video* and pick an MP4: it loops without
   sound, filling each monitor.
8. Turn *Moving wallpaper* off: the picture comes back.
