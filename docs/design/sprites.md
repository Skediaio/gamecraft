# Sprites and tile maps

Flat pictures in the world, drawn by VisionCraft's sprite and tile pass: a 2D game's sprites and
levels, a tree card, a sign, a flip-book flame. A **sheet** is an **image of a pack cut into
frames**; a **sprite** shows one frame of it on a quad at an entity's position (or a flip-book
of frames); a **tile map** shows a grid of cells, each one frame. All three are data of the
world document, recipes only (AGENTS.md rule 2): the pixels are derived by the renderer and
never stored. They are decoration: nothing collides with them, no ray, line of sight or
projectile hits them, nothing stands on them, and the simulation never reads one. The state hash
moves only through the world's text, as it does for a `decal` (`decisions.md`, 2026-12-06).

A sheet, a sprite and a tile map are things of games in general, so they are the engine's (rule
16): the engine says what a frame, a pivot, a cell and a plane are; what the pictures show is a
pack's.

## The sheet as data

The world has a `sheets` table, by name, as it has `materials` and `surfaces`
(`gamecraft_world::Sheet`): 1 to 64 sheets, each named with 1 to 64 ASCII letters, digits, `-`
and `_` (`town`).

| Field | Meaning | Range, default |
| --- | --- | --- |
| `image` | The image: a path inside a pack's `assets/` folder ending in `.png`, `.jpg` or `.jpeg`, an asset of its own with its licence record (`asset.import`, `asset.list`, `asset.credits`). Never under `textures/`, the models' store. | required |
| `grid` | How the image is cut into equal frames, `[columns, rows]`; the frames run in rows from the top-left. | `[1, 1]`; 1 to 1024 each, at most 65536 frames |

The commands are `sheet.add`, `sheet.set`, `sheet.get`, `sheet.list` and `sheet.remove` (refused
while a sprite or a tile map shows the sheet, naming them); `world.inspect` lists the table. A
sheet may be cut again with `sheet.set` while things show it: a grid with as many frames or more
is taken, one with fewer is refused while a sprite's `frame` or a tile falls past the last,
naming the entity and the field. A sheet that came, grew or got another image makes the world
check no entity again (`World::validate_change`); one that went or shrank makes it check them
all.

A sheet is **one image per path in the renderer**: several sheets may cut the same image, and
the image is uploaded once. In the state hash the table is part of the world's text.

## The sprite as data

An entity's `sprite` component (`gamecraft_world::Sprite`) shows one frame of a sheet:

| Field | Meaning | Range, default |
| --- | --- | --- |
| `sheet` | The sheet's name in the world's `sheets`; its frames are the sprite's, by number. | required |
| `size_m` | The quad's width and height in metres, before the entity's scale (its x scale stretches the width, its y scale the height). | required; 0.01 to 1000 each |
| `frame` | The frame shown, 0 to one below the sheet's frame count; a flip-book starts here. | 0 |
| `fps` | A flip-book: frames a second from `frame`, looping over the sheet, on the clock of the picture. 0: a still frame. | 0; 0 to 120 |
| `pivot` | The image's point at the entity's position: `[x, y]` from its top-left corner, 0 to 1 each. `[0.5, 0.5]` its centre, `[0.5, 1]` its bottom (feet on the ground). | `[0.5, 0.5]` |
| `facing` | `world`: a quad in the entity's own plane (its right the entity's +x, its up the entity's +y, readable from the entity's +z side, the side behind one that faces north). `cylindrical`: upright, turned about world up to face the eye (a tree card). `camera`: in the plane of the screen. | `world` |
| `tint` | Linear RGB the frame is multiplied with. | white |
| `opacity` | How opaque it is, on top of the frame's own alpha. | 1; 0 to 1 |
| `alpha` | `blend`: blended over what is behind it, soft edges, drawn back to front. `cutout`: texels under half alpha are left out, the others drawn whole (a hard edge, for pixel art). | `blend` |
| `filter` | `linear`: smooth, with the image's own mip chain. `nearest`: the nearest texel, crisp pixel art when magnified. | `linear` |
| `flip_x`, `flip_y` | Mirror the frame about its pivot, along that axis. | false |
| `visible` | Whether the sprite is drawn. `entity.set` with `visible` shows or hides it, with the entity's other pictures (its shape or model, a tile map, a glow). A hidden sprite draws nothing and takes no place in the renderer's list; showing it again costs no rebuild of the picture. The component stays, so a script shows it again. | true |

Fields left out take their defaults and are not written. The sprite goes on, changes and comes
off with the component commands (`entity.add`, `entity.set_component`,
`entity.remove_component`, `entity.find {component: "sprite"}`, `component.list`), as any
component does; there is no `sprite.add`. A tile map and a glow have the same `visible` field, also
written only when it is false.

**The flip-book runs on the clock of the picture, never on the simulation's.** The frame shown
is `frame + floor(clock * fps)` around the sheet (`Sheet::frame_at`), with the clock the picture
is made at (`view.render`'s `time_s`, the window's frame time). So two pictures of one tick
are the same picture, a replay does not depend on a frame, and the state hash never holds one.
A still sprite (`fps` 0) shows `frame` at any clock.

**Where it stands.** The entity's position is the image's pivot; the entity's turn turns the
quad and its scale stretches it, in its own frame. The picture is read from one side, the same
for a sprite and for a wall map: the side at the entity's +z, which is behind an entity that
faces north (-z). A side view of a level puts its camera south of the level, looking north: the
characters' sprites and the walls are read the right way round from there. A sprite made to lie
on the ground is an entity pitched a right angle back (`pitch_deg: -90`): it lies flat, readable
from above with its top to the north, as a plan is read.

## The tile map as data

An entity's `tilemap` component (`gamecraft_world::TileMap`) is a grid of cells, each showing
a frame of a sheet: the ground of a level seen from above, the walls and roofs of a side view,
a layer of parallax.

| Field | Meaning | Range, default |
| --- | --- | --- |
| `sheet` | The sheet whose frames are the tiles, by number in rows from the top-left. | required |
| `plane` | How the grid lies in the entity's own frame. `ground`: flat, columns to +x and rows to +z (a plan read from above, north up the screen). `wall`: upright, columns to +x and rows down, read from the entity's +z side. | `ground` |
| `cells` | The grid's columns and rows, `[columns, rows]`. | required; 1 to 1024 each, at most 262144 cells together |
| `cell_m` | A cell's width along the columns and height along the rows, `[w, h]` metres, before the entity's scale. | required; 0.01 to 1000 each |
| `tiles` | The tile of every cell, row-major from cell (0, 0): a frame of the sheet, or -1 for a cell that shows nothing. | all empty |
| `tint`, `opacity`, `alpha`, `filter` | As a sprite's. | white, 1, `blend`, `linear` |

**The entity is the map's frame.** Its position is the corner of cell (0, 0), where the sheet's
top-left of its first tile lies; its turn and scale are the map's. So a map follows its entity,
and a game master moves a level by moving its entity. There is no offset field: put the entity
where the corner goes. A world holds at most 64 tile maps.

**A map is edited while the world plays.** `tilemap.add` makes a new entity (placed as
`entity.add` places one) or puts the component on an entity that exists; `tilemap.update`
changes the fields given (a new grid keeps the tiles that fit, row-major, and empties the
rest); `tilemap.set_cells` sets many cells at once, checked once and one undo step, answering
how many changed; `tilemap.get` reads it; `tilemap.remove` takes it off. All act on a running
world (AGENTS.md rule 6), as a game master paving a road under the players. `query.tile` says
which cell a world point is on (the point taken into the entity's own frame; `within_m`, 0.5 by
default, is how far off the map's plane it may be): for a character that walks onto a tile, a
click on the map, a trigger that asks what lies under a point. What is drawn is what it
answers for: a cell's centre in the renderer is the world's `TileMap::cell_centre`, turned and
scaled the same way (`gamecraft-render/src/sheets.rs`).

The ground a character walks on is the terrain's and a wall is a `shape`: a tile map is the
picture of them. A map lying on the ground is drawn when it lies within 5 mm and a tenth of a
percent of the surface under it (the renderer's depth test); over ground that is not flat, put
it a centimetre above.

## What a host draws

`gamecraft-render` hands them to VisionCraft, and only it (AGENTS.md rule 13):

- **Images.** Every image a sheet shows is uploaded once, by path, and again when its file
  changes (`provide_asset`); the upload is kept from one build of the scene to the next. The
  host hands the files over as it does a decal's (`gamecraft-automation/src/assets.rs`): a
  sheet's image is an asset its sprites and tile maps use, counted by `asset.list` and
  `asset.credits`, refused by the licence gate without a record, and missing when no pack has
  it (a sentence of `view.render`; those sprites and maps are not drawn).
- **Sprites.** One list for the renderer's sprite pass, in id order. A sprite follows its
  entity at every sync without a rebuild, and a flip-book's frame is set before every frame
  and picture from the clock (`animate_sprites`); a sync or a clock at which nothing changed
  hands the renderer nothing. A hidden sprite (`entity.set` with `visible: false`) leaves the
  list at that sync and comes back at the one that shows it again: no rebuild either way; the
  scene's key does not say whether a picture is shown. Most 65536 shown sprites in a picture;
  what is over it is left out and said.
- **An entity that is only a picture moves without a rebuild,** as a character does: one that
  draws a sprite or a tile map and nothing else is left out of the scene's key with its pose,
  because both are placed again at every sync. So a script may slide a layer of parallax every
  tick (`entity.set`), and move a glider, at the cost of no rebuild.
- **Tile maps.** One map in the renderer's tile pass per component. Its cells are stored in
  chunks of 64 x 64; a changed cell costs its chunk one write (`tile_uploads`), never a
  rebuild: the scene's key holds a map without the content of its tiles, and every sync that
  rebuilt nothing brings the tiles up to date (`refresh_tiles`). A map whose entity moved is
  set again where it stands, its cells once more: one write. A hidden map is let go of by the
  renderer at that sync, and added again where it stands, with its cells, at the one that shows
  it again: no rebuild either way. A map whose sheet, image, grid or look changed is set again
  in its place; a map of the build before is kept otherwise. A hidden glow is not a picture
  that way: its item is made again by a rebuild, as a hidden model's is.
- **Problems, never a crash.** A sprite or a map that cannot be placed (a number that is not
  finite) is a line per entity; an image that cannot be read or was not handed over is one
  line per image naming it, how many sprites and maps show it and why; a sheet the world does
  not define is said once.

They are drawn unlit in their own colours onto the tone-mapped picture, sorted back to front
among themselves and depth-tested against the scene: a box in front hides a sprite. They cast
no shadow and are not picked.

## Proven by

`gamecraft-world` (`tests/sprites.rs`): the fields' ranges and their sentences, the file
writing only what is set, the types `sprite` and `tilemap` in a file, a flip-book's frames and
loop, the cell a world point is on for every plane, turn and scale, what a change makes the
world check. `gamecraft-engine` (`tests/it/sprites.rs`): the sheets' commands, a sheet that
stays while something shows it, a sprite through the component commands and kept by the file,
every hostile field refused by its name, a tile map's life through its commands with undo, on a
running world, `query.tile`, and that none of it takes part in the simulation (the Scout walks,
sees and meets the same). `gamecraft-render`: `src/sheets.rs` without a GPU (where a quad and a
grid lie, what the renderer is handed, a cell's changes), `tests/sprites2d.rs` on one, with the
pictures `sprites2d-topdown.png` and `sprites2d-side.png`: every cell and sprite in its frame's
colour, a frame's clear corner and a flip, a box hiding a sprite, a changed cell costing its
chunk one write, a sprite following its walker, a flip-book stepping on the clock, a picture
that moves costing no rebuild and a map one write, a hidden sprite and map leaving the picture
and coming back with no rebuild and no tile write, a missing or broken image as a line;
without a GPU, that the scene's key does not say whether a sprite or a map is shown.
`gamecraft-automation` (`tests/it/sprites.rs`): the images as assets.

## An example of it: Lamplighter Drift

`examples/lamplighter-drift` (2026-12-06) is the first game made of it: a glider over a town
at dusk. The town is one `wall` plane of 246 by 14 cells over the street's `ground` plane; the
houses behind the town and the hills behind those are two more planes, which a pack script
moves at half and a quarter of the camera's travel (*Parallax*, below). The glider is a
flip-book of four frames, the clouds one of two; a lamp is two entities, dark and lit, and a
script swaps them with `entity.set {visible}` while the game plays, without a rebuild. The lit
lamp's halo is a blended sprite of 3 by 3 m, a soft light that fades out over the roof; the
town's tiles are `cutout` pixel art, sampled `nearest`.

## Left out, open

- **Parallax** is a layer that moves with the camera: a pack moves such a layer's entity itself
  (a script, or the camera's follower), with tile maps and sprites as they are;
  `examples/lamplighter-drift` does it in `tools/layers.rhai`. A layer field of the camera
  comes when a second game needs it.
- **Tiles as geometry.** A tile map is a picture; what a character walks on is the terrain, a
  platform's collider a `shape`. A pack that wants tiles as colliders makes them from
  `query.tile` and the shape commands.
- **Sorting layers between maps and sprites** are VisionCraft's (by depth); a pack that needs a
  sprite always over a map draws the map as the `ground` plane or puts it behind.
- **Animation of tiles** (a water tile that loops): `tilemap.set_cells` from a script or a
  trigger; a tile with a rate of its own when a game needs it.
