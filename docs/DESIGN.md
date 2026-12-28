# Design

wexplorer's look is calm glass: near-neutral surfaces over a blurred
copy of the wallpaper, one accent, thin line icons, and each app's own
icon. Light and dark follow Windows and get equal care. This page holds
the values every surface draws with; they live in
`wex_core::design` (tokens and radii), `wex_core::material` (the colour
scheme) and `wexplorer::app::mat` (shared drawing).

## Colour

One source colour makes the whole scheme: the wallpaper's main colour,
or Windows' accent (`theme.color_source`), or `theme.accent` when the
file sets it. `Scheme::calm` builds from it:

| Role | Dark | Light |
|---|---|---|
| Surfaces | neutral tones 6 to 21, chroma 3 in the source's hue | tones 90 to 100 |
| Text | tone 95; secondary tone 72 | tone 10; secondary tone 38 |
| Accent fill | tone 72 with dark text | tone 44 with white text |
| Accent text | the accent lifted towards white | the accent darkened a little |
| Containers | chroma ≤ 20, tones 24 to 30 | tones 90 to 92 |
| Kind colours (`tints`) | chroma 18 containers, chroma 40 fills | same, light tones |
| Warm (weather, folders) | amber tone 82 | amber tone 72 |

`theme.scheme` only changes how colourful the accent is: `tonal_spot`
(chroma 34 to 52, the default), `vibrant`/`expressive` (52 to 76),
`fidelity` (the source's own) and `neutral` (greys).

Text keeps 7:1 on every surface and 4.5:1 for secondary and accent text,
over the glass's typical backdrop; `design::tests` checks it for many
accents in both modes.

## Glass and elevation

- **Surfaces** (taskbar islands, Start, flyouts, menus, toasts, desktop
  widgets): the blurred wallpaper, a tint about 70% opaque, one soft
  shadow (`mat::shadow`: four widening layers, 30% black in dark, 10% in
  light) and a 1-DIP rim lit at the top (`rim`, white 12% dark, 65%
  light) that fades into `stroke` at the bottom.
- **Groups on glass** (`group`, `group_hover`, `group_pressed`): a veil,
  white 5.5%/8.5%/4% in dark and 55%/75%/40% in light. A group never gets
  a shadow.
- **Controls**: `control` fills with a `control_stroke` hairline; the
  focused field's edge turns to the accent.
- **Hover** is `subtle_hover` (white 7% dark, black 5% light), drawn over
  whatever is there.

One elevation per surface: glass gets the shadow and rim, everything on
it is flat.

### One control set

Every window draws its controls with `wex_win::calm` (the shell, Task
Manager and Media alike), so a button looks the same everywhere:

- **Buttons**: `Kind::Primary` is the accent fill, one per view (Save,
  Close, Rename, Connect); `Secondary` is `control` with a hairline;
  `Quiet` shows only on hover; `Danger` is the critical colour. All
  `shape::CONTROL` corners, 36 DIPs high.
- **Chosen things** are the accent veil (`accent_veil`, accent at 20% in
  dark, 13% in light) with `text_accent` ink: a selected row, a toggle
  that is on, the current tab inside a segment. A selected card adds a
  1.5-DIP accent ring.
- **Navigation** (`nav_back`): a `chosen_veil` with a 3-DIP accent bar
  at the start edge; the icon turns filled and accent.
- **Chips and options**: `chip` is the one pill (filters, attributes);
  `option` is a `CONTROL`-cornered choice with a check when on.
- **Fields** (`field`): `control` with a hairline, the accent at 1.5 DIPs
  when focused. The search field is a pill; others use `CONTROL`.
- **Switch**: a 40×20 track, `control` to accent, the knob to
  `text_on_accent`.
- **Floating** pieces (menus, snackbars, dialogs, op cards) use
  `floating`: one shadow, the flyout fill and the rim. Hints over the
  screen (the snipping tool's) use `hint`, dark glass with white text.
- **Squares for symbols** (`symbol_tile`) stand in for missing covers and
  thumbnails: a group veil with a line symbol, never a tonal blob.

The Material role names in `Tokens::m` remain for colour, but tonal
containers (`primary_container`, `secondary_container` and the like) are
no longer used as fills.

## Widgets

Widgets are glass surfaces on a 110-DIP grid with 12-DIP gaps: small is
one cell, medium two across, large two by two. A widget's title is a
quiet label in its top left with its icon; numbers are big and light.
Meters are thin rings and sparklines in the accent, warm when near full.
Edit mode outlines each widget with a dashed rim and a round remove
button, and the cell a dragged widget will land in shows as a veil.

## The island

The island is the one surface that is dark in both light and dark mode:
a near-black capsule (radius half its height, at most 28 DIPs) with no
glass, so it reads as part of the screen's edge. Each kind of activity
has one colour for its icon, ring or bars (orange for timers, red for
recording and alarms, green for the microphone and charging, purple for
focus, cyan for copies, the accent for media). Text is white, secondary
text 60% white. It moves on a spring (damping 0.72, stiffness 320);
content crossfades over 340 ms.

## Shape

| Level | Radius (DIPs) |
|---|---|
| Surfaces: Start, flyouts, windows (`shape::SURFACE`) | 22 |
| Groups and cards (`shape::CARD`) | 14 (16 for large cards) |
| Controls: buttons, fields, tiles (`shape::CONTROL`) | 10 (12 for tiles) |
| Small squares: icon chips (`shape::SMALL`) | 8 |
| Chips, sliders, the search pill | half the height |

No blobs: things are circles, rounded squares or pills.

## Type

Segoe UI Variable, at its optical size for each size (Small under 11.5
DIPs, Text to 19.5, Display above); Segoe UI where it is missing, as on
Windows Server. Google Sans Flex is still built in for
`theme.font_family = "Google Sans Flex"`.

One scale for every surface, in `wex_core::design::ty`; every text
helper snaps to it, so nothing that is read is smaller than 12 (the
counts inside badge dots aside). Spacing sits on a 4-DIP grid
(`wex_core::design::space`: 4, 8, 12, 16, 24, 32).

| Step | Size | Use |
|---|---|---|
| Caption | 12 | Secondary lines, labels under icons, times |
| Body | 14 (the base size) | List rows, buttons, menu items |
| Body large | 16 | Names that lead a row or a card; panel titles |
| Subtitle | 20 | A surface's heading |
| Title | 28 | A page's heading, the greeting |
| Display | 40 | Big figures: a clock, a temperature |

The desktop clock (108, light) is the one size past the scale.

## Icons

**wexplorer Symbols** (built in): Google's Material Symbols Outlined
instanced at weight 400 and optical size 20, so every line is even and
holds up at taskbar sizes. **wexplorer Symbols Filled** draws what is on or chosen: a lit
tile, the open notification center, the playing control. The fonts
share Material's codepoints, so `wex_core::symbols` names them.

Apps show their own icons (`theme.app_icons = "pictures"`, the default),
drawn pixel for pixel at 32 of every 48 DIPs with nothing behind them.
`"symbols"` draws well-known apps as line symbols on quiet rounded
squares instead.

## Motion

Opacity and position only, eased out; surfaces open with one movement
and their parts follow in a short stagger. One set of timings
(`wex_core::motion::dur`) for every surface:

| What | Time |
|---|---|
| A surface opening (spring from the taskbar or the island) | 0.40 s |
| Its content coming in | 0.32 s each, the last starting by 0.12 s |
| Menus, tooltips, pop-ups | 0.20 s |
| Anything closing | 0.20 s, accelerating away |
| The desktop at sign-in | 0.50 s each, the last starting by 0.35 s |

So a panel settles with its own opening instead of finishing in pieces,
and surfaces that grow out of the island use the island's spring. A
surface reopened during its exit ends that exit first. Reduced motion
(Windows' setting or `accessibility.animations = false`) turns it off.

## The wallpaper: Liquid

wexplorer's own wallpaper is the default (`desktop.wallpaper =
"wexplorer"`; `""` goes back to the one Windows is set to). A splash of
thick molten glass pours across the screen, folding over itself, with
lobes and tendrils at its edges and droplets flung off round it. It
hovers over a satin surface with a fine grain and long, shallow ripples,
in a dark studio lit from orange round to purple. The glass is the same
idea as the shell's own glass surfaces: clear, shiny, and coloured only
by the light it bends. A dark picture for dark mode and a light one for
light; the shell swaps them as the mode changes, and the colour scheme
follows the picture like any other.

`tools/wallpaper/liquid.py` renders both with Mitsuba 3, physically:

- The glass is a signed distance field (a warped, folding sheet with
  rounded rims, joined smoothly to ellipsoid droplets), meshed with
  marching cubes, Taubin smoothed so no facet shows where light nearly
  reflects totally inside it, and path traced as dielectric glass with
  red, green and blue each bent by their own index, so hard folds and
  caustics are rainbow edged.
- Its colour comes from high studio panels the glass reflects, and from
  two spotlights shining through it.
- The light reaching the surface (straight from the lights, or bent and
  reflected through the glass) is light traced first and baked onto the
  surface, so the glass's shadows and caustics land on it cleanly; low
  lights out of frame pool orange on one side and purple on the other.

`assets/wallpapers/` holds the 4K pictures it made; the shell carries
them and writes them to `%LOCALAPPDATA%\wexplorer\wallpapers` on first
use.

On a bright wallpaper (the light Liquid, say) the clock and the desktop's
names turn to dark ink: the shell measures the left of the picture when
it loads it.

## Looking at it

`wexplorer --selftest DIR --tour` opens every surface in dark and then
light mode and saves a screenshot of each (`tour-dark-start.png` and so
on). The *Design tour* workflow runs it on every push in a few minutes,
over Liquid, and uploads the pictures as the
`design-tour` artifact.
