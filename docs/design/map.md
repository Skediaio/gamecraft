# The map screen

A full-screen paper map, as a soldier unfolds one: a sheet the pack declares, panned and zoomed
with the mouse, its grid read under the cursor, the held compass laid on it, and private tools
(ruler, protractor, pencil, markers with short text) whose marks are the player's own and never
enter the world. Status: built 2026-12-02 (roadmap M10, #22). Decisions in `decisions.md` (*The
map screen: a pack's sheet with its own grid in world metres, no georeference, and nothing says
where the player is*, 2026-12-02). Code: `gamecraft-project`'s `map.rs` (the sheet and the
notes), `gamecraft-render`'s `map.rs` (the layout, GPU-free), the window's `game/map.rs`, the
automation's `map.rs`.

**Nothing says where the player is.** There is no own-position marker on the sheet, ever: the
grid reference under the cursor is the only thing that ties the player to the paper, and the
notes hold what the player drew and put, nothing else.

## A sheet

A pack declares its sheets in its `pack.json` (`Manifest.maps`, at most 16; a later pack's sheet
of the same name replaces an earlier one's, as its asset of the same path does):

```json
"maps": [{
  "name": "aerial", "image": "maps/aerial.png",
  "world_to_image": {"a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]},
  "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
}]
```

| Field | Means |
|---|---|
| `name` | a plain name, 1 to 64 ASCII letters, digits, `-` or `_`; the notes file is kept under it |
| `image` | a PNG or JPEG path inside `assets/`, or a tile mosaic (below). Required unless the sheet has a vector layer |
| `vector` | a layer object or a path to a JSON layer under the pack's `maps/` directory |
| `body` | optional grid clip boundary, given as two opposite rectangle corners in increasing order or as a simple polygon of 3 to 256 vertices. Coordinates are whole-sheet image pixels with a raster, or world metres on a vector-only sheet |
| `max_zoom_px_per_m` | optional positive limit in screen pixels per world metre, at most 4,096. The default is eight times the raster's pixels per metre, or eight screen pixels per metre on a vector-only sheet |
| `world_to_image` | the sheet's transform: two points `a` and `b` in world metres (`[x, z]`) and where they lie on the image in pixels (`a_px`, `b_px`, u right, v down, the origin the image's top left). A similarity: the distance gives the scale (here 0.2 pixels a metre), the turn of `a` to `b` the sheet's rotation; the points must be distinct and the scale representable. With `b` due east of `a` and to the right on the image, up the image is the world's north (−Z) and east is +X; a sheet scanned sideways is turned by its points. Required with a raster. Vector-only maps derive their frame from their extent |
| `grid.origin_m` | the south-west corner of an axis-aligned grid, `[x, z]` metres; required unless `world_to_grid` is given |
| `grid.world_to_grid` | instead of `origin_m`, two distinct world points `a_m`, `b_m` (`[x, z]` metres) and their grid coordinates `a_grid`, `b_grid` (`[easting, northing]` metres). A similarity in east/north coordinates: rotation, uniform scale and offset; scale must be 0.9 to 1.1 inclusive. Both forms together are refused |
| `grid.square_m` | the side of a grid square, metres, above 0 |
| `grid.figures` | 4, 6, 8 or 10: the digits of a grid reference, half for the easting, half for the northing |
| `font` | optional bitmap font `{image, chars, height?}`, with the same validation as a held view's font (`held-weapon.md`); its image is an asset of the pack |

For a large sheet, set `image` to an object:

```json
{"tiles": [["maps/a.png", "maps/b.png"], ["maps/c.png", "maps/d.png"]], "tile_px": [4096, 4096]}
```

Rows run top to bottom and columns left to right. Every row has the same number of paths.
Only the last column may be narrower and only the last row may be shorter. Their widths and
heights must agree along the edge. Tile paths are relative to `assets/`. Each tile has at
most 8192 pixels on either side. A sheet has at most 256 tiles and 134,217,728 nominal
pixels (tile count × nominal width × nominal height). This caps its uncompressed RGBA8
base-level payload at 512 MiB on the GPU. GPU mip levels add at most a third to it: a
4096 × 4096 tile uses up to 85.33 MiB there. In memory its pixels are held only until they are
uploaded, at most four images at a time (*What a frame costs*, below), plus the encoded bytes
of every asset. The box-filtered mip levels are built on the CPU in linear light, with colour
weighted by alpha. The chain stops when its shorter axis reaches one
texel to stay within the memory cap. The renderer interpolates between mip levels to reduce
aliasing when zoomed out. Linear filtering clamps at tile edges, so at fractional sample
positions interpolated colours can differ from a single texture near a tile edge.

The tile grid only places textures. Calibration, drawn grid lines, pan, zoom and tools use
whole-sheet coordinates. Manifest and asset errors name the field and offending tile.
Tile dimensions are checked when the image is read for display.

The **grid reference** (`MapSheet::grid_reference`) counts squares from the origin at the
figures' resolution (4 figures: 1 km squares, 6: 100 m, 8: 10 m, 10: 1 m), zero-padded and
truncated: the point 500 m east and 375 m north of the origin of the sheet above is `005003`.
A reference wraps every 100 km (`GRID_WRAP_M`); there is no georeference, no datum and no
real-place name anywhere in a sheet. A non-finite point or a grid out of range gives an empty
string. With `world_to_grid`, the grid coordinates themselves are wrapped and the drawn lines
are at integer multiples of `square_m` in that frame. For example:

```json
"grid": {"world_to_grid": {"a_m": [0, 0], "a_grid": [50000, 50000],
         "b_m": [1000, 0], "b_grid": [50999.6573, 50026.1769]},
         "square_m": 1000, "figures": 6}
```

## Vector layers

The vector layer lies over the raster when supplied. Coordinates in features are `[x, z]`
in world metres. `extent_m` is the minimum and maximum corner in that order. On a
vector-only map it defines a north-up sheet with a nominal scale of one pixel per metre.
Features draw in ascending integer `layer` order (default 0), with ties drawn in file order.

```json
{
  "name": "survey",
  "grid": {"origin_m": [0, 100], "square_m": 20, "figures": 6},
  "body": [[5, 5], [95, 95]],
  "max_zoom_px_per_m": 6,
  "vector": {
    "extent_m": [[0, 0], [100, 100]],
    "features": [
      {"kind": "area", "outer": [[15, 15], [55, 15], [55, 65], [15, 65]],
       "holes": [[[25, 25], [35, 25], [35, 35], [25, 35]]],
       "fill": [0.2, 0.45, 0.35, 1], "outline": {"color": [0, 0, 0, 1], "width_px": 1}},
      {"kind": "line", "points": [[5, 45], [50, 70], [95, 70]],
       "color": [0.45, 0.25, 0.1, 1], "width_px": 1, "dash_m": 4}
    ]
  }
}
```

- An `area` has an `outer` ring, optional `holes`, a `fill` and an optional `outline`
  with `color` and `width_px`. The loader triangulates the polygon once.
- A `line` has `points`, `color` and exactly one of `width_m` and `width_px`. A metre
  width scales with zoom. A pixel width stays fixed. Optional `dash_m` gives the length
  of each dash and gap in metres. Optional `caps` is `butt` (the default: the stroke stops
  at its end points) or `round` (a disc of the stroke's width at each end).
- A `label` has `at`, `text`, and `size_px`, with optional `rotation_deg`, `color`,
  `halo` (a colour and radius up to 8 screen pixels), `min_zoom` and `max_zoom`. The sheet must declare a
  bitmap `font` with the label's characters. Nearest sampling and integer glyph scaling
  preserve crisp edges. Zoom bounds use the same multiplier as the view.
- A `point` has `at`, `image` (a licensed sprite path inside `assets/`) and `size_px`.
  Each sheet can reference up to 64 distinct symbol images, each at most 512 pixels per
  side and 2 MiB on disk.

Colours use linear RGBA with channels from 0 to 1. A layer has at most 4,096 features,
256 vertices per feature, 65,536 vertices and 131,072 quads in total (a segment of a stroke
is three: a core and two feathers; each of its vertices is a disc). A label
has at most 128 characters and a dashed line at most 2,048 dash intervals. An external
layer file is at most 8 MiB. `map.list` includes the resolved `vector_extent_m` and the
per-kind `vector_counts`.

**Strokes are sharp at every zoom.** The layer is drawn at the resolution of the picture,
never scaled from the raster, and a stroke holds exactly the ink of its width: a building's
one-pixel outline is one pixel wide at 1x and at 16x, and a road of six metres is six
metres wide at every zoom. How a stroke is made (`gamecraft-render/src/map/vector.rs`):
under one pixel, a tent three pixels wide at the width's opacity; from one to two pixels,
the renderer's line profile twice the width wide, whose soft edges take nothing from its
core; wider, a flat core a pixel narrower than the stroke with a one-pixel ramp centred on
each edge, the coverage a pixel has of a hard edge. Every vertex inside a line gets a round
join. A `label` keeps its `size_px` at every zoom: bitmap glyphs at an integer multiple of
their size, never a scaled raster of text. The test `a_buildings_edge_is_one_pixel_wide_at_every_zoom`
of `crates/gamecraft-render/tests/map_vector.rs` measures both at 1x, 4x, 8x and 16x.

## The view

`MapView` is the world point under the middle of the picture, `[x, z]` metres, and the zoom, a
multiplier of the sheet's own scale (1: one pixel of the image is one pixel of the picture). A
zoom that is not above 0 means the whole sheet (`MapView::WHOLE`): `fit_zoom` fits it with a
margin of 4 % (`FIT_MARGIN` 0.96). `resolve` keeps the view on the sheet: the zoom never under
the fit nor over the sheet's zoom limit, and the middle of the picture never leaves the
sheet. A sheet that fits whole in a direction is centred on it. The limit caps the fit for
vector-only sheets and sheets with an explicit world-scale limit. A legacy raster can
still fit above its nominal limit on a large enough screen. One notch of the wheel multiplies the zoom by
`ZOOM_STEP` (1.25) about the cursor (`zoomed`); a drag moves the paper with the cursor
(`panned`). At fit the entire sheet stays centred. Zoom in to pan along an axis.
The sheet's coordinates follow its transform and zoom, so the grid, drawings and compass
stay on the paper when the sheet is turned (`Screen`: a point of
the world to the picture and back; `metres_per_px`).

The picture: a dark table (`gamecraft/white.png`, the engine's own pixel, tinted), the sheet,
the vector layer, its grid (a line every `square_m` from the origin, clipped to the
sheet and to its `body` when supplied, a core that grows with
the zoom; past 4096 lines every n-th is drawn), then the notes, the tools, the compass, the
cursor's cross and grid reference. The reference stays at bottom left on a sheet with no
body. With a body it appears near the cursor while it is inside the body, and is clipped
to the body. Readouts use the sheet's `font` if present,
else the **font of what the character carries** (the `font`
of its first attachment's `held_view`, `held-weapon.md`): without either nothing is written.
The window draws no text of its own.

## The keys

| Action | Default | Does |
|---|---|---|
| `map` | `KeyM`, `PadEast` | opens the screen on the first sheet of the project's packs (by name), or closes it; without a sheet it is said once per press. Raising the game master's camera closes the map and saves its notes. The map silently ignores its actions while that camera is up. |
| `map_tool` | `Tab`, `PadDpadRight` | while the map is open: the next tool, around: none, ruler, protractor, pencil, marker; said in a notice |
| `map_erase` | `Delete`, `PadDpadLeft` | while the map is open: the last line or marker put, in the order they were put |
| `release` | `Escape` | the typing of a marker ends without it; else the ruler and the protractor are put away; else the screen closes |
| `mute` | `ctrl+KeyM` | the sound: the plain M is the map's, and a binding with its modifier wins |

`map_tool` and `map_erase` act only while the map is open: with the map closed a press does
nothing and says nothing, so a pack may bind them to keys that are free in play (a `controls.json`
with `"map": ["Tab"], "map_tool": ["KeyT"]`: Tab opens the map, T cycles the tool while it is
open, and T in play stays silent).

While the screen is open the pointer is free (the window does not lock it on a click): the
wheel zooms, a drag of the right button pans whatever the tool, the left button uses the tool,
and a press on the compass's card drags the compass. The platform that can keeps the cursor
inside the window during a drag. The character walks and neither fires, nor aims, nor runs
(`Game::send_input`), as through a raised view; while a marker is typed it stands still, and the
window's other actions wait except Esc. `map.list` names the sheets of the open project, or of the pack of the open world file.

## The tools

| Tool | A press and a drag | Kept |
|---|---|---|
| none | pans | |
| ruler | measures from the press to the release: a line, a tick at each end and shorter ones at the quarters, and between them `1234  045  0800`: the distance in metres, the bearing in degrees clockwise from north and in mils of a 6400-mil turn (`gamecraft_project::bearing`, `distance_m`), over a dark backing | until the next press, the tool changes or Esc |
| protractor | the press sets its centre, the drag its arm: a ring of 90 pixels with a tick every 15° (longer every 45°, the longest at the cardinal points, the first pointing at the world's north on the sheet, turned with the sheet) and at the arm's end the bearing `090 1600` | as the ruler |
| pencil | draws a line while the button is held, in the pack's pencil (red), growing with the zoom as the print does | in the notes: at most 64 lines (`MAX_STROKES`) of 2 to 256 points (`MAX_STROKE_POINTS`) |
| marker | the press puts a cross and starts its text; the keys typed are the text (at most 32 characters, `MAX_MARKER_TEXT_CHARS`), Backspace erases, Enter keeps it, Esc drops it | in the notes: at most 64 markers (`MAX_MARKERS`); an empty one is not kept |

## The compass

The compass on the sheet is the one the character carries: the first model mounted on its own
model when its `held_view` declares a `needle` (`held-weapon.md`, *Held view*). Its face
(`held_view::face`) is laid out as the raised view's and put on the picture by a transform
(`COMPASS_SCALE` 0.35 of the raised size, no turn) with its card where the player laid it; the
card turns with the character's heading as it does raised (`Needle`), its readouts say what
they say raised. It lies in the middle of the picture until the player drags it; nothing
carried, nothing laid. The readouts of the sheet itself (the grid reference, the ruler's) take
the sheet's `font`, or the same item's `font` when the sheet has none.

The grid reference uses digits; the ruler uses digits and spaces; the protractor uses digits
and a space. The protractor appends `°` to degrees when the font has it; both tools append
` mil` to the mils when the font contains the space and all three letters. Missing glyphs
otherwise leave their cells blank as before. Fonts accept distinct printable ASCII including
space, and `°`, up to 64 characters.

## The notes

The lines and markers are the player's state, not the project's: the document and the
simulation never hear of them, and the state hash does not move. Natively they are kept in
`<config>/gamecraft/maps/<project>--<sheet>.json` (`$XDG_CONFIG_HOME`, else `~/.config`; a
window may be given another folder, `Game::set_map_notes_dir`), in the browser in the page's
local storage under `gamecraft.maps.<project>--<sheet>`; written whole (a temporary file and a
rename) at every change and at the close, read at the open. The file is `MapNotes`'s, with its
format key:

```json
{"gamecraft_map_notes": 1,
 "strokes": [[[234.5, 120.0], [240.0, 118.25]], [[500.0, 375.0], [502.0, 375.0], [503.5, 374.0]]],
 "markers": [{"at": [512.0, 380.5], "text": "bridge"}]}
```

A file without the key is version 1 (`design/formats.md`); one that cannot be read or parsed is
told once and the notes start empty. `view.render`'s `follow.map` takes `notes` in this shape.

## Pictures

`view.render` with `follow: {map: name}` or `follow: {map: {sheet, centre_m?, zoom?,
cursor_px?, entity?, compass_at_m?, notes?, ruler_m?, protractor_m?}}` draws the screen over
the world instead of the world (`gamecraft_automation::MapRequest`; `gamecraft-cli`'s GPU
pictures build the frame): the sheet whole unless `centre_m` and `zoom` are both given, the
notes and tools asked for, the compass of what `entity` carries laid at `compass_at_m` (its
card settled on the heading) and the readouts in the sheet's font or the carried font. The camera is nothing then. The
renderer reads the sheet's image from the files handed over (`Host::hand_over_assets` hands the
sheets' images over as it does a model's files); an image it cannot read is a problem of the
picture, never a crash. The stills of `crates/gamecraft-render/tests/map.rs`
(`out/render-map-*.png`) are made that way.

`map.list` and `view.render` with `follow.map` work on an open project and on a world file whose
pack gives sheets, an exported game's among them (`docs/design/projects.md`, `project.export`).
The page of a web export draws the sheets the marker's `catalogs` name.

## What a frame costs

**The sheet.** Reading a sheet of 8192 × 8192 pixels, halving it into its mips and uploading
it takes a second, and it used to be one frame's. Now (`gamecraft-render/src/map_images.rs`):

- The size of an image comes from its header, so the map is laid out at once.
- A thread reads the image and builds the mips. A page has no threads: its frames do it, 12 ms
  each, while the loading screen is shown and while the map is open.
- A frame uploads at most 8 MiB of what is ready: such a sheet in 43 frames.
- The window asks for the sheet the `map` key opens as soon as it has the project
  (`WorldRenderer::expect_map`), so the frames of the loading screen take it along. The
  loading screen does not wait for it and has no stage for it. A map opened before its sheet
  is there shows paper of one colour with the features, the grid, the notes and the tools, and
  each tile of the sheet appears when all of it is there.
- A picture (`view.render`) waits for the whole sheet: it never shows the paper without it.
- A file that is missing or whose header cannot be read is told in the first frame of the map;
  one that turns out to be broken further on, when its reading gets there. The sentence is the
  same.

A JPEG, and a PNG that is interlaced, animated or of 16 bits a channel, is read in one step:
that is a thread's step, but on a page it is one long frame. An 8-bit PNG has no such frame.

**The features** (`gamecraft-render/src/map/kept.rs`). A feature becomes quads the first time
it is in view at a zoom, and they are kept until the zoom changes; a pan only moves them. What
lies outside the picture is not in the frame. A map that stands still builds nothing and
gives the GPU the buffers it has; a cursor, a note or a tool that changes builds the notes and
tools again and not the paper under them. Neighbouring quads that show the same image are one
draw.

`view.stats` counts it: `map_quads_built`, `map_quads` and `sheet_bytes` in `work`, and
`sheet_images {there, coming}`. The tests are `crates/gamecraft-render/tests/map_open.rs` and
`apps/gamecraft/tests/map_window.rs`.

## Open

- The window opens the first sheet by name; the others are a picture's and `map.list`'s only.
  A key to switch sheets when a pack has several.
- The gamepad pans and zooms with nothing: the tools and the keys are on it, the sheet itself
  is the mouse's.
- Text of the engine's own waits for the versatile engine track's text drawing; a readout is
  written only in a sheet's or carried item's font today.
- The notes are a window's and a picture's: an agent has no notes file to read (`map.list` does
  not list them).
