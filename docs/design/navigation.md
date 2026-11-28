# Navigation

Where a character can walk, how that is worked out from the world, and how a path is found and
answered. Status: built 2026-11-28 (roadmap M3 open item 4; opens M7). Decision in
`decisions.md` (*A navigation mesh of integer voxels, built in the engine*).

## The shape of it

The mesh is built the way Recast and Detour build theirs, in less code:

1. **Voxelise.** The ground plane is cut into voxels of 0.5 m (`gamecraft_nav::VOXEL_M`). Per
   voxel column, the terrain and the solids in it give a few walkable surfaces with a height.
2. **Erode.** A character is a disc of `radius_m`: a surface closer than that to a wall, a drop
   or deep water is not walkable (a distance field over the columns, as Recast's
   `rcErodeWalkableArea`).
3. **Regions.** The walkable columns are grouped into connected regions (4-connected; two
   columns join when their surfaces differ by at most `max_climb_m`).
4. **Polygons.** Each region is cut into rectangles: maximal runs of columns, merged over the
   rows where the run is the same. A rectangle is a convex polygon whose four corners carry
   their height. Recast goes on to simplified contours and merged convex polygons; the
   rectangles here cut no corner, so a path never leaves what the raster found walkable.
5. **Tiles.** The world is cut into tiles of 64 m (`TILE_M`), built one at a time; the polygons
   of two tiles that share a border line are linked by portals along it.
6. **Path.** A\* over the polygons, from tile to tile, then the funnel algorithm (string
   pulling) over the portals the search crossed: the corners of a path, as few as possible.

The polygons are **one layer per column and region**: a bridge above a street gives a region
above another region, joined only where a ramp or a stair connects their heights. Rooftops,
decks and the tops of walls are surfaces like the ground: walkable when they are wide enough
for the agent after the erosion.

## The agent

An agent is five numbers, given with each command (`agent`), and nothing is compiled in:

| Field | Default | Meaning |
|---|---|---|
| `radius_m` | 0.3 | the disc's radius; a surface is eroded by it |
| `height_m` | 1.8 | standing height; a surface with less room above it is not walkable |
| `max_climb_m` | 0.35 | the step a character takes (`gamecraft_sim::STEP_HEIGHT_M`): stairs join, walls do not |
| `max_slope_deg` | 45 | steepest ground walked on (`character.max_slope_deg`) |
| `max_depth_m` | 1.5 | deepest water waded (`gamecraft_sim::WADE_MAX_DEPTH_M`) |

`agent` is an entity with a `character` component (its `radius_m`, `height_m` and
`max_slope_deg`, with the two other defaults), or an object with any of the five fields, or
left out (the defaults, which are the default character's). The mesh is cached per tile **and
per agent**: two agents differ only when a field differs.

## Tiles and cells

A tile is `TILE_M` square, and the tiles are laid from the world origin: tile `[tx, tz]`
covers x from `tx * TILE_M` to `(tx + 1) * TILE_M`, the same for z. `nav.build {tile_m}` chooses
16, 32, 64 (the default) or 128. A tile's voxels are the world's voxels: tile borders fall on
voxel borders, so two tiles see the same heights and solids along their common line, and their
portals meet exactly.

**A project's cells** (`design/projects.md`: `cell_size_m`, 16 m to 16 km, 512 usual) hold
whole tiles when the cell size is a multiple of the tile size, which every power of two from the
tile size up is. `nav.build {cells, cell_size_m}` builds the tiles that meet those cells. An
edit inside a cell touches tiles of that cell only (plus one more when the cell size is not a
multiple of the tile size).

## What is an obstacle

Per voxel column, in the order of height:

- **The terrain**: its height on the triangle the renderer draws (`HeightField::height_at`).
  A column is walkable ground when the triangle's normal is within `max_slope_deg` of up and
  the water over it is at most `max_depth_m` deep. Outside the terrain there is no ground.
- **Solid shapes** (`shape` with `solid: true`): a box or a cylinder is a span from the entity's
  base to its top, over its footprint (scaled and turned as the simulation turns it); a sphere
  is taken as the cylinder around it, which blocks a little more than the ball does. The top of
  a box or cylinder is a surface to walk on; a sphere's is not.
- **Solid models** (`model` with `solid: true`): one span per box of its collider, as the
  simulation collides with them (`World::model_boxes`): the asset's bounding box, or with the
  `mesh` collider each part of its own geometry.
- **Water** (`water` components): the highest surface over the column; its depth over a surface
  decides whether that surface is walkable.
- **Characters** never block (they move; the simulation pushes them).

A surface is walkable when the next span above it starts at least `height_m` higher (room to
stand): the ground under a table is not walkable, the top of the table is. Roads and plants are
not obstacles: a road lies on the ground and plants do not collide.

## Deterministic, bit for bit

- The raster is integers. Heights are quantised to millimetres on the way in
  (`round(h * 1000)`, by `floor` and `ceil`, which every platform has exactly); the walkable,
  climb, slope, depth and clearance tests compare integers and one cosine of the agent's
  `max_slope_deg` (`gamecraft_math::Portable`), computed once per build.
- The columns are visited in index order, the solids in id order, the regions are labelled in
  scan order, the rectangles run top to bottom and left to right, the portals are found by a
  sweep. There is no hash map anywhere in a result.
- A tile's mesh has one byte layout (`gamecraft_nav::TileMesh::bytes`), and its hash is the
  engine's state hash over those bytes: the same world and the same agent give the same hash on
  every run, natively and in the browser. `nav.info` lists it per tile.
- A path is worked out in integers too: the points of the funnel are voxel corners times 1024,
  so the corners of a path are the same points everywhere. Only lengths are `f64` (`+`, `-`,
  `*`, `/` and `sqrt`, exact on every platform).

## Derived data, cached per tile

The mesh is derived from the world document (rule 2): it is never written to a file, never
part of the state hash, and thrown away at will. The session keeps it per tile, per agent,
lazily (`gamecraft_engine::Session`, like the document's spatial index):

- A query on a tile that is not built, or was marked dirty, builds it first; nothing else is
  built. `nav.build` builds tiles ahead of time: those of `cells`, or every tile over the
  terrain.
- **An edit marks the tiles it touches dirty**: the tiles that meet the footprint of the solid
  it added, changed or removed (before and after, grown by 4 m: the erosion of any agent up to
  that radius), or the area of the sculpt edit it appended (`terrain.sculpt`); paint does not
  change heights, so painting marks nothing. A change that cannot be followed entity by entity
  (a removed entity, a changed prefab, another terrain, another document) marks every tile
  dirty. They are rebuilt on the next query or `nav.build`, each only when it is asked for.
- While a simulation runs, the mesh is that of the running world (the game master's walls
  count); while editing, that of the document.

A copy in the project's cooked cache, so that a large project does not build its tiles again at
every open, is not done: the tiles build in about a millisecond each (below), and a project
could keep them as it keeps terrain tiles.

## Asking

All three are queries: they change no world and no history, and work the same while editing and
while playing. `ms` fields are `null` until a host hands the session a clock
(`Session::set_clock`); the automation host does.

- `nav.build {cells?, cell_size_m? = 512, tile_m? = 64, agent?}`: `{tile_m, agent, tiles, built,
  cells, polygons, ms}`. Builds the tiles that meet `cells` (`[[cx, cz], ...]` of the project's
  grid), or every tile over the terrain; a tile that is current is not built again. Another
  `tile_m` than the mesh has drops every tile first.
- `nav.path {from, to, agent?, snap_m? = 2}`: `from` and `to` are `[x, z]`, `[x, y, z]` or an
  entity. `{points: [[x, y, z], ...], length_m, corners, tiles, polygons, ms}`: `points` starts
  at `from` and ends at `to`, snapped to the nearest walkable point within `snap_m`; with
  several layers there, the one nearest the given `y` (the ground without a `y`). When there is
  no path: `{ok: false, reason, nearest?, tiles, polygons, ms}`, and `nearest` is the walkable
  point the search came closest to `to` with. A successful answer has `ok: true`.
- `nav.info {agent?}`: `{tile_m, agent, tiles, dirty, polygons, vertices, built_ms, list: [{tile,
  dirty, polygons, vertices, cells, ms, hash}]}`; `list` names the tiles kept (at most 10 000,
  the lowest ids first).

## What is not here yet

- `gm.order`, patrols and behaviours move as before, in a straight line with the pushes of the
  simulation: walking a `nav.path` is the next step (`behaviour.rs`, M7), then steering and a
  path cut short when the world changes under it.
- Jumping down a ledge, ladders, swimming, doors that open: a surface is reached only by walking
  (steps of at most `max_climb_m`).
- Merging rectangles into larger convex polygons (Hertel–Mehlhorn), which would cut the polygon
  count of organic boundaries; off-mesh links (a jump, a ladder); a mesh kept in a project.
