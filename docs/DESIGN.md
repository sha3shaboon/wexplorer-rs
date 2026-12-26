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

| Use | Size and weight |
|---|---|
| Captions, meta | 11 to 12 regular |
| Body | 13 regular (the base size) |
| Labels, names | 13 to 13.5 semibold |
| Panel titles | 16 semibold |
| Greeting, big numbers | 22 to 26 semibold, or light for clocks |
| The desktop clock | 108 light |

## Icons

**wexplorer Symbols** (built in): Google's Material Symbols Outlined
instanced at weight 300 and optical size 20, so every line is thin and
even. **wexplorer Symbols Filled** draws what is on or chosen: a lit
tile, the open notification center, the playing control. The fonts
share Material's codepoints, so `wex_core::symbols` names them.

Apps show their own icons (`theme.app_icons = "pictures"`, the default),
drawn pixel for pixel at 32 of every 48 DIPs with nothing behind them.
`"symbols"` draws well-known apps as line symbols on quiet rounded
squares instead.

## Motion

Opacity and position only, eased out; surfaces open with one movement
and their parts follow in a short stagger. Reduced motion (Windows'
setting or `accessibility.animations = false`) turns it off.

## Looking at it

`wexplorer --selftest DIR --tour` opens every surface in dark and then
light mode and saves a screenshot of each (`tour-dark-start.png` and so
on). The *Design tour* workflow runs it on every push in a few minutes,
over the wallpapers in `ci/tour/`, and uploads the pictures as the
`design-tour` artifact.
