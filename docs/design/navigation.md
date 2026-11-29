# Navigation

Where a character can walk, how that is worked out from the world, and how a path is found and
answered, and who walks it. Status: built 2026-11-28 (roadmap M3 open item 4); characters
walk it since the same day, steer towards what moves on it and give way to each other since
2026-11-29 (M7). Decision in `decisions.md` (*A navigation mesh of integer voxels, built in
the engine*, and *Steering towards what moves*).

## The shape of it

The mesh is built the way Recast and Detour build theirs, in less code:

1. **Voxelise.** The ground plane is cut into voxels of 0.25 m (`gamecraft_nav::VOXEL_M`). Per
   voxel column, the terrain and the solids in it give a few walkable surfaces with a height.
   The raster of a tile is larger than the tile by a padding of four voxels or the agent's
   reach, so what the next tile holds counts at the border.
2. **Erode.** A character is a disc of `radius_m`: a surface closer than that to a wall, a drop
   or deep water is not walkable. A distance field over the columns (half a voxel a step, as
   Recast's `rcErodeWalkableArea`) starts at every surface that has, beside it or diagonally,
   a column it cannot step to.
3. **Regions.** The walkable columns are grouped into connected regions (4-connected; two
   columns join when their surfaces differ by at most `max_climb_m`); a region with less than
   2 m² inside the tile is left out.
4. **Polygons.** Each region and layer is cut into rectangles: maximal runs of columns, merged
   over the rows where the run is the same. A rectangle ends at the centres of its outer
   columns and keeps the height of every column. Recast goes on to simplified contours and
   merged convex polygons; the rectangles here cut no corner, and a point on one is as far
   from what is not walkable as the columns it was made of.
5. **Tiles.** The world is cut into tiles of 32 m (`TILE_M`), built one at a time; the polygons
   of two tiles that share a border line are linked by portals along it, at the centres of the
   columns beside the line.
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
covers x from `tx * TILE_M` to `(tx + 1) * TILE_M`, the same for z. `nav.build {tile_m}`
chooses 16, 32 (the first size), 64 or 128. A tile's voxels are the world's voxels: tile
borders fall on voxel borders, so two tiles see the same heights and solids along their common
line, and their portals meet exactly. A place that falls in the voxel between two tiles' polygons
snaps half a voxel to the nearer one. Each border lists the edges of its rectangles by place on
the border. Until 2026-11-29 the list was ordered by rectangle, and the sweep that pairs a
border with the one across the line had passed the edge it needed by the time it came to a
rectangle of a lower index further along: such a pair got no portal, with both sides walkable,
and a way between them went round through other tiles or was not found at all (the first route
point of a patrol on a large map was shut in by a tile line that way). A region is kept by its
ground inside one tile (2 m²): a way narrower than that in a tile is dropped there, though it
goes on in the next.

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
- **A tipped box** (a shape's or a model's, with a `pitch_deg` or a `roll_deg`): the upright span
  around its eight corners, turned as the simulation turns them. It contains the box everywhere,
  so no way is planned through it; a ramp the simulation walks up is a block to the mesh, which
  plans round it (*What is not here yet*).
- **Water** (`water` components): the highest surface over the column; its depth over a surface
  decides whether that surface is walkable.
- **Characters** never block (they move; the simulation pushes them).

A surface is walkable when the lowest span not buried under it starts at least `height_m` higher
(room to stand): the ground under a table is not walkable, the top of the table is. A span that
ends at or below a surface lies inside the ground and is no obstacle; one that crosses the
surface is not buried: a wall with its base a little under the ground, as a wall laid out along
a slope is at its upper end, takes the ground under it as a wall standing on the ground does
(the simulation holds a character back with either), and a kerb sunk the same way is still a
step onto its top. Until 2026-11-29 every span that *started* under a surface was skipped, so
such a wall was invisible: on a large map the way of a patrol was planned through one, and the
patrol, pushed back by the solid every tick, stood against it for good (`walk.blocked: null`).
Roads and plants are not obstacles: a road lies on the ground and plants do not collide.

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
- A path is worked out in integers too: the points of the funnel are voxel units times 1024 (a
  quarter of a millimetre), so the corners of a path are the same points everywhere. Only
  lengths are `f64` (`+`, `-`, `*`, `/` and `sqrt`, exact on every platform).
- The rim of the terrain is an edge like any other: its last columns, within the agent's reach
  of the drop, are not walkable.

## Derived data, cached per tile

The mesh is derived from the world document (rule 2): it is never written to a file, never
part of the state hash, and thrown away at will. The session keeps it per tile, per agent,
lazily (`gamecraft_engine::Session`, like the document's spatial index):

- A query on a tile that is not built, or was marked dirty, builds it first; nothing else is
  built. `nav.build` builds tiles ahead of time: those of `cells`, or every tile over the
  terrain.
- **An edit marks the tiles it touches dirty**: the tiles that meet the footprint of the solid
  it added, changed or removed (before and after, grown by 5 m: more than the erosion of any
  agent, whose radius is at most 4 m), or the area of the sculpt edit it appended
  (`terrain.sculpt`); paint does not change heights, so painting marks nothing. A road that
  starts or stops flattening the ground, or whose zone moved, marks the tiles under its zone
  dirty, before and after (its footprint and shoulder, `Flattener::zone`): the same tiles the
  ground computes again (`World::rebuild_ground`), so a way is planned over the bed as it is;
  a sculpt edit that meets the zone of a flattening road marks that road's whole zone too, since
  its bed follows the ground along its whole length (2026-11-29). A change that cannot be
  followed entity by entity (a removed entity, a changed prefab, another terrain, another
  document) marks every tile dirty. They are rebuilt on the next query or `nav.build`, each
  only when it is asked for.
- While a simulation runs, the mesh is that of the running world (the game master's walls
  count); while editing, that of the document.

A copy in the project's cooked cache, so that a large project does not build its tiles again at
every open, is not done: the tiles build in about a millisecond each (below), and a project
could keep them as it keeps terrain tiles.

## Who walks the mesh

The engine plans, the simulation walks. A behaviour says how it walks to the points of its
route with `path`: `straight` (the default, left out of the file, so every world made before
walks and hashes as it did) or `nav`. `gm.order {path: "nav"}` sets it for `patrol` and `move`.

- **The engine plans** (`gamecraft-engine/src/walk.rs`) after `sim.start` and after every World
  command on the running world, for every character whose behaviour patrols a route and asks
  for the mesh: **stretches** of corners, the first from where the character stands to the
  point it heads for, then from each point of the route to the next, round the lap; each with
  the character's own agent (its radius, height and slope) and `nav.path`'s default snap.
- **The simulation walks** (`gamecraft_sim::walk`): a patrol follows its walk corner after
  corner, within 0.25 m of a corner and 1 m of a point of the route; after the lap it starts
  again at the lap's first stretch. The walk is runtime state of the simulation, like a brain:
  in the state hash under its own mark, never in the document, dropped when the route changes.
- **Planned again** when the route changed, when an edit made a tile the rest of the way crosses
  stale (a wall dropped on it: from where the character stands, at the next tick boundary), and
  when the way is blocked ahead and an edit marked any tile since. Every character's case is
  decided before any path is planned, so a tile rebuilt for one does not hide the edit from
  another. An edit that touches no tile of the way leaves it.
- **No way**: the stretch is blocked with the reason the search gave; the character holds when
  it gets there, `gm.order` answers `{ok: false, reason}` in `walk`, and `gm.overview` says
  `walk.blocked`. Without ground (no terrain, a heightmap without samples) there is nothing to
  plan over: the character walks straight and the order says so.
- The replay of a journal runs the same commands over the same worlds, so the plans are the
  same; `gamecraft-wasmcheck`'s `walk-the-mesh` scenario proves it across targets.

A patrol pushed off its way by something that moves (another character) goes on to its next
corner; only an edit plans its way again. A character on a box, a ledge or a wall top cannot
walk off it over the mesh (a step down of more than `max_climb_m` is not a way, and there are
no off-mesh links yet): such an order holds and says why; order `path: "straight"` to have it
walk off as before.

## Steering towards what moves

A patrol's route is planned once. An enemy moves while a fighter closes on it, a last known
position is another place every time, and the way home starts wherever the character happens
to be: those are **steered**, since 2026-11-29, by the same rule, the engine plans and the
simulation walks, a tick at a time (`gamecraft-engine/src/steer.rs`,
`gamecraft_sim::steer`). A behaviour with `path: "nav"` (any order of `gm.order` takes it
now: a guard or a squad holding a post steers too) steers in three states: **engaging** an
enemy it sees but is out of range of, **searching** (on its way to where it last saw an enemy
or heard a shot) and **returning** (on its way back to its route or post). A fighter in
range, a searcher turning on the spot, a patrol and a guard on their feet walk as before.

- **The simulation asks, the engine answers.** Each tick a steering character without a way
  for where it heads is in `Sim::wanted` with its goal (the enemy's position, the search
  point, home). After the tick (`sim.step`) and after every World command, the engine plans
  the asked ways from where each character stands, with its own agent, and hands them over
  (`Sim::set_steer`): the goal and the corners, the first where the character stood.
- **At most 4 ways a tick, the lowest ids first** (`MAX_PLANS_PER_TICK`): a plan costs what
  the tiles it enters cost to build (below). The others go on as they did this tick and are
  the first served next tick.
- **Planned again** when the goal moved more than **3 m** (`REPLAN_GOAL_M`: the enemy went
  on) or the character is more than **1 m** off the corners it still has to walk
  (`CORRIDOR_M`: pushed aside by a crowd or a solid), and, by the engine, when an edit made a
  tile under the way stale. Until the new way comes, the old one takes the character as far as
  it leads (or holds it); past the last corner the rest is walked straight, which is never
  far.
- **No way**: the character holds where it is and `gm.overview` says why in `steer.blocked`
  (the reason of `nav.path`); the way is planned again when the goal moved or an edit
  happened. Without ground there is nothing to plan over and the character walks straight. A
  simulation on its own is handed nothing and walks straight, as a behaviour without the mesh
  does.
- **In the state hash**, under its own mark and only when there is any: a world where nobody
  steers on the mesh keeps its file text and its hashes, to the bit.

`gamecraft-wasmcheck`'s `steer-the-mesh` scenario (two pairs of riflemen closing on each
other through a gate) proves the plans the same natively and in the browser; a journal replays
them (`tests/steer.rs` of the engine).

## Local avoidance

Characters walk through each other, as in M0, with one exception: a character that **steers**
this tick (above: it walks a way towards what moves, `path: "nav"`) gives way, and is the only
one ever moved by another character (`gamecraft_sim::avoid`). So a patrol on its route, a
guard at its post, a character an agent drives and a fighter standing to fire walk exactly as
before, and a world where nobody steers hashes as it did. Deterministic: the characters are
looked at in id order with `f64` `+`, `-`, `*`, `/` and `sqrt`.

Between two whose discs conflict, one has the **right of way**: one that does not steer always
does, and of two that steer the one with the lower id. The other gives way:

1. **Look ahead 1.5 s** (`AVOID_HORIZON_S`). For each character with the right of way on the
   same layer: where would the two come closest if both went on as they are about to this
   tick, and when. Nearer than their radii plus **0.2 m** (`AVOID_CLEARANCE_M`): the yielder
   steps aside, towards the side the other is not on, or to its own right when the other is
   dead ahead, by the sideways speed that clears it by then (at most its own), keeping its
   speed. The enemy a fighter closes on is never given way to: it is where the fighter goes.
2. **Give way** when even stepping fully aside would not clear the other in time: the yielder
   stops advancing and steps aside at its speed. So two that meet head-on in a corridor pass
   each other, and at a doorway the one with the lower id goes through first while the others
   wait beside the opening (`tests/steer.rs`: four through one doorway, from both sides, in
   under twenty seconds). A passage narrower than the two discs lets no two pass: the yielder
   is pushed back ahead of the other until there is room.
3. **Never through each other.** After it moved, the yielder's disc is pushed out of the discs
   with the right of way where they are and where they are about to step, and out of the
   solids again (up to four rounds): never into a wall, and apart to within a centimetre
   unless a wall and a crowd squeeze them together.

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

## Measured

`cargo test -p gamecraft-engine --release --test nav bench -- --ignored` builds a generated
world (noise terrain of 2 km at 4 m, 625 blocks of four walls and a house: 3 125 solid boxes)
and asks for paths, in release on the build server while other builds ran (2026-11-28):

| What | Result |
|---|---|
| `nav.build` of a cell of 512 m (256 tiles of 32 m) | 1.8 s; 31 309 polygons, 122 a tile; 4.17 M walkable columns |
| a tile of the city | 7 to 10 ms (median 6 to 10, at most 28) |
| a tile of open terrain | 4.5 ms, one polygon |
| a tile outside the terrain | 0.3 ms |
| `nav.path` over 500 m, tiles to build on the way | 43 to 77 ms on average (about 5.5 tiles a path), 0.5 to 0.9 s at most |
| the same paths, tiles current | 3 to 6 ms on average, 31 ms at most |

A path costs what the tiles it enters cost to build; the raster is the cost of a tile (about
250 ns a column over open ground: the distance field and the regions call a closure per
neighbour), the first thing to tighten when a large world asks for all its tiles at once.

## What is not here yet

- Jumping down a ledge, ladders, swimming, doors that open: a surface is reached only by walking
  (steps of at most `max_climb_m`). Off-mesh links would need five things: a **link** in the
  raster (a directed edge from the polygon at an edge or at a `nav_link` component to the
  polygon it lands on, with its kind: a jump down at most so far, a ladder, a vault, each
  walkable for the agent or not); the link as a **one-way portal of no width** in the search
  (`path::across` gives portals between rectangles: a link would be another, with a cost and
  its kind, which the funnel passes without a corner); the tile's **bytes and hash** covering
  its links; the **walk** carrying the kind per corner, so the behaviour writes the matching
  input (hold `jump` at the edge, climb at a ladder's speed, wait at its top) and the
  simulation carries the character across (a fall, a climb); and a `steer-the-mesh`-like
  scenario with pinned hashes. A squad that jumps a fence together also needs the landing
  checked for characters, which avoidance does not foresee.
- A patrol pushed off its way by something that moves is planned again only when an edit
  touches the way; asking for a new way when it is off its corners, as a steering character
  does, would cost a plan per patrol after every crowd.
- Avoidance only for characters that steer: a patrol, a guard and a player's character walk
  through others as before, and are never moved by one.
- A tipped box as the sloped surface it is: the raster takes the upright span around it, so a
  ramp is planned round, not over.
- Merging rectangles into larger convex polygons (Hertel–Mehlhorn), which would cut the polygon
  count of organic boundaries; off-mesh links (a jump, a ladder); a mesh kept in a project.
- A region counted over the tiles it crosses: one with less than 2 m² inside a tile is dropped
  there, so a band of one row along a tile's edge ends at the tile (found 2026-11-29).
