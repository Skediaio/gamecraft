# Navigation

Where a character can walk, how that is worked out from the world, and how a path is found and
answered, and who walks it. Status: built 2026-11-28 (roadmap M3 open item 4); characters
walk it since the same day, steer towards what moves on it and give way to each other since
2026-11-29, and jump down ledges, climb ladders and vault fences on it since 2026-12-04, and
swim across deep water on it since 2026-12-05 (M7). Decisions in `decisions.md` (*A navigation
mesh of integer voxels, built in the engine*, *Steering towards what moves*, *Off-mesh links*
and *A `swim` block on the character, and deep water as ground to it*).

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
6. **Links.** The jumps down the raster found at ledges (*Off-mesh links*) and the ladders and
   vaults of the `nav_link` components whose start lies in the tile are placed: each end
   snapped to the polygon under it, so a link is a directed edge from one polygon to another,
   with its kind.
7. **Path.** A\* over the polygons, from tile to tile, then the funnel algorithm (string
   pulling) over the portals the search crossed: the corners of a path, as few as possible.
   A link is crossed as a portal of no width: its two points are corners, one after the other.

The polygons are **one layer per column and region**: a bridge above a street gives a region
above another region, joined only where a ramp or a stair connects their heights. Rooftops,
decks and the tops of walls are surfaces like the ground: walkable when they are wide enough
for the agent after the erosion.

## The agent

An agent is six numbers, a swim block and a list, given with each command (`agent`), and
nothing is compiled in:

| Field | Default | Meaning |
|---|---|---|
| `radius_m` | 0.3 | the disc's radius; a surface is eroded by it |
| `height_m` | 1.8 | standing height; a surface with less room above it is not walkable |
| `max_climb_m` | 0.35 | the step a character takes (`gamecraft_sim::STEP_HEIGHT_M`): stairs join, walls do not |
| `max_slope_deg` | 45 | steepest ground walked on (`character.max_slope_deg`) |
| `max_depth_m` | 1.5 | deepest water waded (`gamecraft_sim::WADE_MAX_DEPTH_M`) |
| `max_drop_m` | 2 | deepest ledge jumped down (*Off-mesh links*), from 0.01 to 10 m |
| `can` | `["drop"]` | the kinds of off-mesh link crossed: any of `drop`, `ladder`, `vault`; `[]` walks only |
| `swim` | absent | swimming (*Swimming*): `{float_depth_m? = 1.5, cost? = 1.6}`, or `true` for both defaults |

`agent` is an entity with a `character` component (its `radius_m`, `height_m`, `max_slope_deg`,
`max_drop_m` and `can`, with the other defaults), or an object with any of the fields, or
left out (the defaults, which are the default character's). A `character` with its `swim` block
on (*Swimming*) swims with `float_depth_m` as it says and `cost` 1.6. The mesh is cached per
tile **and per agent**: two agents differ only when a field differs. The links of a tile are found and
placed for every agent (a jump down is found from `max_drop_m`); whether the agent `can`
cross a ladder or a vault is decided by the search, so the tiles of two agents that differ
only in `can` are the same.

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
  is taken as the cylinder around it, which blocks a little more than the ball does. A prism is
  a span over its own rings, the material between its outline and its holes (2026-12-06): a
  courtyard is walkable ground and the missing quadrant of an L is not blocked. One on the
  terrain (2026-12-08) is a span from its lowest corner, where its walls go down to the
  ground; a rigid prism that is tilted is the upright prism around the turned corners of the
  hull of its extrusion, from its lowest to its highest corner, as a model's hull is, and
  nothing stands on it. The top of
  a box, a cylinder or a prism is a surface to walk on; a sphere's is not. A door's panel, 4 cm as a rule
  and so thinner than a voxel, takes every column whose square it crosses, not only those whose
  centre it holds (2026-12-04): the only way through a doorway is the door's link.
- **Solid models** (`model` with `solid: true`): one span per box of its collider, as the
  simulation collides with them (`World::model_boxes`): the asset's bounding box, or with the
  `mesh` collider each part of its own geometry; with the `convex` collider the upright span
  around the corners of each hull; with the `trimesh` collider (2026-12-08) one per triangle:
  a wall (a triangle seen edge-on from above) is a panel 4 cm wide (`WALL_PANEL_M`) over its
  line, from its foot to its top, a flat triangle is a surface to stand on at its height (a
  span 2 cm thick, `FLAT_SPAN_M`), and a slope is what the next paragraph says.
- **A sloped triangle of a mesh** (the `trimesh` collider; 2026-12-21): a surface for an
  agent whose `max_slope_deg` takes its steepness, and a block for every other. Within the
  agent's slope each column of the triangle's shadow has the triangle's height at the column's
  centre as its top, with a span 2 cm thick under it, as a flat triangle's: nothing walks
  under a ramp that leaves less than the agent's height, and the ground under a higher one is
  walked on, as the simulation lets a character pass under a deck. So a ramp, an incline or a
  sloped deck in a model's collision mesh is a way up, at the height of its own triangles.
  Steeper than the agent walks, it is a block over its shadow, from its lowest to its highest
  corner, as a tipped box is. The test is the terrain's (the square of the triangle's tangent
  against the agent's cosine, computed once per build), so the tiles of an agent of 25 degrees
  plan round a ramp of 30 and the default agent's go over it. A triangle without area or with
  a corner that is no number is no solid (the world refuses a mesh that holds one); one that
  stands nearly upright is a slope no agent walks, so the block it always was.
- **A tipped box** (a shape's or a model's, with a `pitch_deg` or a `roll_deg`): the upright span
  around its eight corners, turned as the simulation turns them. It contains the box everywhere,
  so no way is planned through it; a ramp the simulation walks up is a block to the mesh, which
  plans round it (*What is not here yet*).
- **Water** (`water` components): the highest surface over the column, an area's at its level or
  a river's at the level of its course there (`water.md`, *Rivers*); its depth over a surface
  decides whether that surface is walkable. For an agent that swims, water deeper than
  `max_depth_m` is itself a surface to swim on (*Swimming*).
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
  its bed follows the ground along its whole length (2026-11-29). A `nav_link` added, changed
  or removed marks the tiles of both its ends dirty (the tile of its start places it, the tile
  of its end may hold its landing). A change that cannot be followed entity by entity (a
  removed entity, a changed prefab, another terrain, another document) marks every tile dirty. They are rebuilt on the next query or `nav.build`, each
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
corner; only an edit plans its way again. A character on a box, a ledge or a wall top leaves
it over the mesh by a jump down (a ledge of at most `max_drop_m`), a ladder or a vault
(*Off-mesh links*); with no such link the order holds and says why; order `path: "straight"`
to have it walk off as before.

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

Characters walk through each other, as in M0, with one exception: a character that **walks the
mesh** this tick (its behaviour has `path: "nav"` and it follows the corners of a patrol's
route, or steers towards what moves) gives way, and is the only one ever moved by another
character (`gamecraft_sim::avoid`). So a guard at its post, a character an agent or a player
drives, a fighter standing to fire and a character crossing a link (committed to it) walk
exactly as before, and a world where nobody walks the mesh hashes as it did (before 2026-12-04
only a character that steered gave way; since, a patrol does too). Deterministic: the
characters are looked at in id order with `f64` `+`, `-`, `*`, `/` and `sqrt`.

Between two whose discs conflict, one has the **right of way**: one that does not walk the mesh
always does (a player's character, which is never moved by this, is avoided by everybody), and
of two that do the one with the lower id. The other gives way:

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

**A body that lies is where it lies** (2026-12-28). A character down on the ground, or one prone
by will, is not the disc at its feet but the ground footprint of its capsule as posed
(`Posture::body_capsule`): a walker foresees its whole length (the closest approach of its way
to the body's axis), bends round it and is pushed out of it. Where that leaves no way (a body
across a passage too narrow for the clearance), the walker does not freeze as it would at a
standing body: a body that lies still which the walker cannot clear in time, or is against
already, is **stepped over**: no threat from then on, and nothing to push against, while the
walker is at it. So a patrol walks over a corpse across a corridor as it did before a body
could lie, and round one in a wide street. The work is counted (`Sim::avoid_looks`,
`Sim::avoid_points`): a look at a lying body costs its bounding disc, and its length only where
that may conflict; in a crowd of 500 with 50 lying, 0.05 % more point tests (`tests/lying_rest.rs`).

## Asking

All three are queries: they change no world and no history, and work the same while editing and
while playing. `ms` fields are `null` until a host hands the session a clock
(`Session::set_clock`); the automation host does.

- `nav.build {cells?, cell_size_m? = 512, tile_m? = 64, agent?}`: `{tile_m, agent, tiles, built,
  cells, polygons, ms}`. Builds the tiles that meet `cells` (`[[cx, cz], ...]` of the project's
  grid), or every tile over the terrain; a tile that is current is not built again. Another
  `tile_m` than the mesh has drops every tile first.
- `nav.path {from, to, agent?, snap_m? = 2}`: `from` and `to` are `[x, z]`, `[x, y, z]` or an
  entity. `{points: [[x, y, z], ...], length_m, swim_m, corners, tiles, polygons, links, ms}`:
  `points` starts at `from` and ends at `to`, snapped to the nearest walkable point within
  `snap_m`; with several layers there, the one nearest the given `y` (the ground without a
  `y`). `swim_m` is how many metres of the way are swum (0 for anyone else). `links` is
  the off-mesh links on the way (*Off-mesh links*): `[{kind, at, from, to, entity}]`, `at` the
  index of the corner where it starts in `points`, `entity` the `nav_link` (null for a jump
  down a ledge). When there is no path: `{ok: false, reason, nearest?, tiles, polygons, ms}`,
  and `nearest` is the walkable point the search came closest to `to` with. A successful
  answer has `ok: true`.
- `nav.info {agent?}`: `{tile_m, agent, tiles, dirty, polygons, vertices, links, rejected,
  built_ms, list: [{tile, dirty, polygons, vertices, cells, links, ms, hash}]}`; `list` names
  the tiles kept (at most 10 000, the lowest ids first). `links` counts the off-mesh links of
  the tiles kept by kind, `{drop, ladder, vault}`; `rejected` is the number of `nav_link`
  components a tile could not place.
- `nav.links {near? = [0, 0], radius_m? = 100, agent?}`: `{agent, links: [{kind, from, to,
  entity, can_cross, tile, polygon, to_tile, to_polygon}], rejected: [{entity, name, tile,
  reason}], tiles, built, ms}` lists the off-mesh links of the tiles within `radius_m` of
  `near` (built as needed), each by the tile of its start. *Off-mesh links* says what a
  rejected one says.

## Measured

`cargo test -p gamecraft-engine --release --test it nav:: -- --ignored` builds a generated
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

## Off-mesh links

Built 2026-12-04 (M7). A link is a directed way from one polygon to another that is not a step:
a **jump down** a ledge, a **ladder**, a **vault**. Each has a kind (`gamecraft_world::LinkKind`).

**Found or declared.** A jump down is found by the raster of every tile (`raster::find_drops`,
step 6 above): from a walkable column on the ledge, out over the columns to the first that is
not a step from the one before it (the edge: each column on the way is a step from the last,
as a walk to it is, so a slope is no ledge however far it has risen; until 2026-12-21 each was
measured from the column the search started at, and a ramp's own continuation was a ledge),
the first walkable column beyond it within 1.5 m (`DROP_REACH_VOXELS`) whose surface lies
more than `max_climb_m` and at most `max_drop_m` below the surface at the edge is the landing;
the link goes from the column to it, one way, with no entity. Ladders and vaults are data: a
`nav_link` component on an entity, with `kind` (`ladder` or `vault`; `drop` is refused: the
mesh finds jumps itself), two points `from` and `to` (world positions, at most 64 m apart,
`NAV_LINK_LENGTH_MAX_M`) and `both_ways` (default true). The tile of `from` places it: both
ends are snapped to the walkable ground within 1 m (`LINK_SNAP_M`), the end also within 1 m of
the given height (`LINK_LANDING_M`); what cannot be placed is **rejected** with the reason
(`nav.links` lists it: `its start [x, y, z] is not on the ground within 1 m`, `its end ...
is ... above the ground there`), and a world where a link is refused still plans and plays.
A link whose end lies in another tile lands in that tile: the search finds the polygon there
on the way, the same snapping, so a ladder may stand on a border.

**Searched.** A link is a portal of no width in the A\* (`path::beside`): crossed only by an
agent whose `can` names its kind, at the cost of its length (over the ground plane and its
height) times `COST_DROP` 2, `COST_LADDER` 3 or `COST_VAULT` 2, in metres of walking; a door's
link also costs the walk to where it starts (`path::costs_the_walk`). So a
ledge is taken when walking round costs more, a ladder when nothing else goes up, and a
character that cannot cross takes the long way or has no way (`nav.path` says `reason`). The
funnel runs per stretch of walking between two links: both points of a link are corners of
the path, one after the other, and `nav.path` lists it in `links` with the index of its first
corner.

**Walked.** The walk and the steer of the simulation carry the kind and the landing point per
corner (`gamecraft_sim::walk::LinkStart`; a bad one is refused with `BadWalk`/`BadSteer`). The
behaviour, within 0.5 m of the start of a link (`LINK_REACH_M`), crosses it:

- a **drop**: it walks off the edge towards the landing, and the fall is the simulation's;
- a **vault**: it holds `vault` at the fence, as the vault mechanic takes it (`design/vault.md`);
- a **ladder**: it stands at the foot facing the landing and asks for the climb; the
  simulation moves the body along the link at `CLIMB_SPEED_MPS` (1 m/s), then holds it
  `CLIMB_TOP_TICKS` (0.5 s) at the top before it steps off. A character shot down lets go.

The landing is arrived within `CORNER_M` and 5 cm of height; a link not crossed within 3 s
(`LINK_TRY_TICKS`; a ladder: its length at 1 m/s plus 2.5 s) blocks the stretch with the
reason (`the vault at [x, y, z] was not crossed in 3 s`) and the hint `path: "straight"`, as
a blocked way does. A climb is runtime state like a brain: hashed only while somebody is on a
ladder (`HASH_MARK_CLIMB`), and the links and crossings of a walk under their own mark only
when it has any (`HASH_MARK_LINKS`); every other world hashes as it did.

The tile's bytes and hash cover its links (`GCNAV02`). `gamecraft-wasmcheck`'s `steer-offmesh`
scenario pins the paths, the listing and a patrol over a ledge and up a ladder, natively and
in the browser.

## Swimming

Built 2026-12-05 (M7). An agent that swims (`agent.swim`: a `character` whose `swim` block is
on, or `{float_depth_m?, cost?}`) crosses water deeper than it wades; anyone else is held by it
as before.

- **The surface is a surface.** In a column with water deeper than `max_depth_m`, the raster
  adds the level the body floats at: the surface minus `float_depth_m` (0.1 m to the agent's
  `height_m`, 5 m at most; `raster::float_level`), as a swum polygon with room to float in
  (nothing solid crosses that level, and the ground under the water is at least that far down;
  otherwise it wades, or steps onto what is there). The ground under deep water stays
  unwalkable, as it was.
- **Getting in and out is a step** (`steppable`): between a swum polygon and the ground, the
  ground may lie at most `max_climb_m` above the float level, either way. So a character swims
  ashore where the bank is at most 0.35 m above the water it floats in, onto the shallows it
  wades in, and into the water from such a bank. A bank higher than a step is a wall both
  ways: the way goes along it to a low place, or round the water. A jump down *into* deep
  water from a ledge above it is found as any jump down is.
- **The cost of a stretch of water is data**, for a pack: `cost` 1.6 by default
  (`gamecraft_nav::SWIM_COST_DEFAULT`, walk 1.6 m/s and swim 1 m/s: about the time), at least
  1 and at most 100. The search multiplies the length of every stretch left from a swum
  polygon by it, so a swimmer crosses a pond at 1.6 and goes round it when its water costs 5.
  Whether a character *can* swim does not depend on the cost: the block is, the cost only
  weighs.
- **The walk knows.** A patrol planned over the water is walked as any way is: the character
  walks into the pond, floats, swims at its `speed_mps` and climbs out; `sim.state` says
  `swimming` while it does (`water.md`, *Swimming*).
- **Tiles.** A swum rectangle carries a flag and never merges with ground; a tile with a swum
  polygon is written in `GCNAV03` (the flag per rectangle, `float_depth_m` and the cost at
  the end). Every other tile keeps the `GCNAV02` bytes and the hash it had: a world without
  swimming, or with water nobody was asked to swim in, is cached as it was.
- `swim_m` in a path's answer is measured along the way: half a voxel at a time, the share of
  the samples over swum polygons among those the way crosses. A sample is over a polygon when
  it lies in the polygon or in one of its columns: a polygon ends half a voxel inside its
  columns, and the polygons of two tiles leave a voxel-wide strip along their common border.
  Until 2026-12-10 a leg of the way that crossed a tile border on the slant lay in that strip
  for its whole length and counted as nothing, so a river with a flat floor, whose way took a
  jump down the bank, reported 3.7 m of 7.5 swum. A sample under a jump down is as the one
  before it.

`gamecraft-wasmcheck`'s `swim-across` scenario pins the ways over a pond and a crossing,
natively and in the browser.

## Doors

Built 2026-12-04 (M7). A door is an entity with a `door` component
(`gamecraft_world::Door`): its solid box `shape` is the panel (x its width along the wall, z
its thickness, y its height), standing upright, and the entity's pose is the panel's **closed
pose**. Its data: `open`, `locked`, `open_s` (the time the swing takes, 0.05 to 60 s, 1),
`swing_deg` (how far the panel turns from the closed pose, -180 to 180 and never 0; positive
into the entity's front, -z, on a `left` hinge and into its back, +z, on a `right` hinge, and
negative the other way; 90), `hinge` (the vertical edge that stays: `left`, the panel's -x
edge seen from its own front, or `right`), `key` (the item that unlocks it: an entity with
an `item` component, which a character holds when the item is inside a container it holds) and
`close_after_s` (how long after it stood open it closes by itself, 0.05 to 3600 s; left out, it
stays open until somebody closes it). It
is a component of its own, not an extension of `nav_link` or `interactable`: a door is a
thing an entity *is* (a panel that blocks and swings), and the link and the interaction follow
from it. An entity with a `body`, a `joint`, a `vehicle` or a `character` is refused as a door.

**The hinge is an animated angle, not a joint** (`docs/decisions.md`, 2026-12-04). The
simulation turns the panel itself, a constant number of degrees per tick (`swing_deg / open_s`
a second), through the maths crate's own sine and cosine, and writes the panel's pose into the
running world every tick it moves. A rigid body on a hinge would be pushed open by a walking
character (a pusher, a crowd), would need a motor and a limit per door, and a joint is made
satisfied where its body stands: a door left open and taken over would be hinged there. Both
paths are deterministic; this one is the simpler and the one a game master can rely on.

**The queries of a document meet a door where `open` says it stands** (2026-12-22,
`docs/decisions.md`). One function says where a door stands (`Door::standing_angle`: its
`swing_deg` when it stands open, 0 when it is closed); the simulation's take-over reads it,
and while nothing plays the session's queries (`query.raycast`, `query.line_of_sight`,
`query.cover`, `gm.sight`) read the document with every door that stands open posed there
(`Session::with_query_world`), so a document and a running world started from it answer the
same around a door. While a world plays a panel on its way is answered where the tick put it.
The document keeps the closed pose: `entity.get`, `world.inspect`, a saved file and the
static hash.

**A picture follows the standing angle too** (2026-12-22): while nothing plays, `view.render`,
the window and its streamed cells draw a door that stands open where it stands, as a running
world started from the document draws it at its first tick, from the world the engine hands a
renderer, `Session::picture_world` (`docs/decisions.md`, 2026-12-22); until that day the
picture drew the panel across the doorway, where the queries no longer met it.

**The simulation** (`gamecraft_sim::doors`). Closed, the panel is a fixed collider like any
solid: it stops walkers, rays, lines of sight and shots, and it is in the spatial index over
the whole sector its swing can cover, so the index needs no update while it turns. The panel
is *moved* (`physics::move_fixed`), never remade, so a listed take-over and a whole one hash
the same. `Sim::door_move` checks the ask as `gamecraft_world::check_move` says (the door
exists, the character reaches it within `DOOR_REACH_M` 2 m, a locked door opens only for the
holder of its key) and sets the swing's target; a key holder that opens a locked door
unlocks it as it does (`locked` is cleared in the running world, `door_unlocked` is raised
before the swing's `door_opened`, and from then on it is a door like any other until
`door.lock`). `swing_doors` turns every door each tick after
the brains. **A door never closes on a character:** when the panel's next turn would meet a
character's disc it stops there, `door.inspect` says who holds it (`held_by`), and it goes on
when the way is free. An opening panel pushes, as any solid does. Each arrival raises an
event: `door_opened`, `door_closed` (who asked: a character's id, or none for the game
master), and a character's try of a locked door without the key raises `door_locked_refused` (from `interact`,
from a behaviour at the door, or from `door.open` with a `who`, even though that command
fails). The swing's state is hashed under `HASH_MARK_DOORS`, apart from the static hash, which
sees a door where the document puts it. `interact` within reach toggles a door; the HUD's
prompt says `Open door`, `Close door` or `Locked`.

**Closing by itself** (2026-12-04). A door with `close_after_s` closes by itself that long
after it stood open: the countdown starts when the panel arrives open (a door the document
puts open, or a play starts with open, counts from the first tick), and `close_after_s` is
rounded up to whole ticks, so the close is the same tick on every target. The close is the
same swing back, asked by nobody (`door_closed` with no `who`). It never comes on a
character: due, the door waits and says who keeps it (`held_by`, with `closes_in_s` 0) until
nobody stands where the panel sweeps. It also waits for a behaviour that opened the door on
its way: the door remembers the character and the side it is headed for (`DoorMind::pass`)
and does not close before its disc is wholly on that side of the closed panel's plane and out
of the sweep, or the character is gone, down, or went away from the door (farther than `DOOR_REACH_M`
2 m from its closed pose). A character that merely stands in an open
doorway is not waited for: the time is up, the panel is held, and closes once the character
steps out. `door.inspect` and `sim.state` show `close_after_s`, `closes_in_s` and `closes_by`;
the countdown, the opener waited for and who will close are in the state hash, in a block
that is written only when a door has one of them, so a world without keeps its hashes.

**Closing behind** (2026-12-04, `docs/decisions.md`). A behaviour with `close_behind` closes
the door it opened on its way once it is through it and clear of the sweep: the door names it
(`closes_by`) from the ask, the `door_closed` event names it, and no time is set for that
door. The habit is a field of the behaviour, not of the door: it is who walks through, not the
door, that decides, and the same door is left open by a character without it. A patrol that
opens the same door again sets it again.

**On the mesh.** The panel blocks the raster's columns it crosses, though it be thinner than a
voxel, so no way is planned straight through a closed door. A door is an off-mesh link of the
kind `door` (`LinkKind::Door`), from the walkable ground before the panel to the ground behind
it, each a metre or so from the panel (`Door::sides`: the agent's radius,
half the panel's thickness and two voxels). A side that is not walkable ground within 1 m
keeps the door as a rejected link with its reason (`nav.links`: *the ground before its panel,
at [x, y, z], is not walkable for this agent within 1 m: leave the character's width free on
both sides of a door*). Each way is placed by the tile its start lies in, so a door on a
tile's border gives the tile before it one way and the tile behind it the other. The kind is
not one a character *can* cross (`Can` never lists it, `nav_link.kind` and `character.can`
refuse it): a path takes a door when the planner's `opens` predicate says so for the door it
names, at `COST_DOOR` 2 m of walking besides the walk to where its link starts (several doors
in one wall join the same two polygons: the nearer is taken); the engine's planner passes the
character the way is for, and a door is a way when it is not locked or that character holds
its key (as `check_move` lets it open it at the door). So a patrol's way runs through a closed,
unlocked door, a key holder's through its locked door, and a locked door is
planned around or has no way for everybody else (`gm.order` says which). The `nav.path`
command and the link list are asked for an agent without a character: there a locked door is
no way.

**Walked.** The link starts at the corner *before* the door. There the behaviour turns to the
door, asks it open (`door_move`) and waits, facing it, until the swing has turned 70 % of its
way (`DOOR_WALK_SHARE`); then it walks through, and the panel goes on swinging behind it. The
time the crossing may take grows by the door's `open_s` (`walk::try_ticks_waiting`); a door
that does not open, a locked one the planner did not know to be locked, blocks the stretch
with the reason once that time is up, as a link that is not crossed does.

**Commands.** `door.add`, `door.set` (with `close_after_s`; `null` takes the time off, and a
door that stands open counts from the change), `door.remove`, `door.open`, `door.close`,
`door.lock`, `door.unlock` (World commands: the document while editing, the running world
while playing, where the panel follows from the next tick) and `door.inspect` (Play);
`sim.state` lists the doors. `door.open` with a `who` that holds the key of a locked door
unlocks it, as a behaviour does; the game master alone opens it and leaves it locked. The
errors name the parameter, the door and why (`door.open` on a locked door names the
key and `door.unlock`). A trigger hears the four events with `$who` and `$target`, and may
run the door commands in its `do`.

`gamecraft-wasmcheck`'s `door-patrol` scenario pins the swings every ten ticks, the refusals,
the events and a patrol through a locked and an unlocked gate, and `door-close` a door that
closes by itself (held by a character in its sweep until it left), a patrol that closes a door
behind itself and a key holder through a locked gate, natively and in the browser.

## Held back by what the mesh does not know

Built 2026-12-06 (M7; `docs/decisions.md` of that day). The mesh is built from the world's
solids, once per tile. A character, a vehicle, a shape a body carried somewhere and a shape an
edit added before its tile is rebuilt are not where the mesh thinks the way is free: a
character that walks the mesh stands against one of them, and until now did so without a
word. From here the simulation says so, and the engine gets it round it.

**Detected by the simulation** (`gamecraft_sim::held_back`), every tick, for a character that
walks the mesh and is given its course by avoidance (`path: "nav"`): it set out to move (faster
than 0.05 m/s) and made less than a quarter of the progress it set out to make, along that
course. A tick without progress is counted; after `after_s` of its behaviour's `held` block
the character is **held**: a `nav.held` event is raised (`{"event": "nav.held", "who", "target",
"at", "tick"}`, `target` the entity held by or `null` when nothing is named), and `sim.state`,
`entity.get` and `gm.overview` say it under `nav.held`: `since_s`, `by` (`{"id", "name"}`, or
`"unknown"`), `at`, `tries` and `blocker_on_its_way`. The field is left out while the character
is not held, so every other report reads as it did. The hold is over after as many ticks of
good progress as it took to begin; while the character's order is blocked it stays, so that
`gm.overview` keeps saying what an order failed on.

**A character that does not walk the mesh says so too** (2026-12-21; `docs/decisions.md` of
that day): one that walks straight (a behaviour with `path: "straight"`: a patrol's route, an
order given without `path: "nav"`, a guard going back to its post) and one driven by an input
that is not its behaviour's (a player's character, a character an agent took over with
`sim.input`). It is found the same way, every tick it set out to move on its feet: it made
less than a quarter of the progress its input asked for, along it. For a straight walk that is
the line to its goal, since its input points there; for input it is the speed the stick asks
for, as the posture it reached, its load and the water it stands in leave it, times the tick.
Its rule is its behaviour's `held` block; a character without a behaviour goes by the
engine's second. What holds it is named as above, by the collision and the avoidance; deep
water it cannot swim in, a slope too steep and the edge of the terrain name nothing
(`unknown`). **Only said so**: `nav.held` is raised, the three reports say it with `tries` 0,
and the engine does nothing else. Nothing is sidestepped or replanned and no order fails: a
straight order promises no way and has no plan to plan again, a straight walker often gets
round by sliding along what it touches for longer than a second, and a player decides for a
player's character. A script or the game master decides, on the `nav.held` trigger: order
again with `path: "nav"`, or somewhere else. Walking freely is never held, and neither is
standing by choice: without an input, or with the stick at 0, a character does not set out.

**Waiting is no progress.** A character that waits for another with the right of way (*Local
avoidance*) makes no headway towards where it goes, whatever its course: the tick counts, by
the one it waits for. Whether that one is on its way is said with the hold
(`blocker_on_its_way`): a queue files through a doorway and the engine plans nothing against
the one in front; a character faced with one that stands (a guard at its post, a player's
character) is got round. A character that does not wait is held by the character with the right
of way whose disc touches its own, else by the first solid its step was pushed out of, else by
nothing.

**The rule is data**: a `held` block on a behaviour, taken by `ai.set` as `held_after_s` (0.1
to 60 s, 1 by default) and `held_tries` (a whole number, 0 to 10, 2 by default), written only
when it is not the default. A behaviour without one gets the engine's numbers, and so does a
character without a behaviour. `tries: 0` only says so: a script or the game master decides,
on the `nav.held` trigger. `tries` counts for a character that walks the mesh; one that walks
straight, or by input, is only said to be held at any number.

**Got round by the engine** (`gamecraft-engine/src/held.rs`), for a character that walks the
mesh, between the ticks, after the ways towards what moves and after every World command on
the running world:

1. Nothing while the blocker is a character still on its way.
2. The first try is a **sidestep**: a detour over the mesh from where the character stands,
   past what holds it, back to where its plan was going (a patrol's route point, a fighter's
   goal), with the footprints of everything it was held by kept out of the tiles the detour
   meets. A character is kept out as the upright cylinder of its disc, from its feet to the top
   of its standing height; anything else as the raster sees it (`gamecraft_nav::blocker_solids`).
   The way is rejoined 2 m past the blocker's far side, 8 to 16 m ahead, looked for on both
   sides: 0.5, 2 and 4 m beside the way, and as far as the blocker is wide. A detour of more
   than 12 corners, whose way to the rejoin is longer than one and a half times that distance
   plus 2 m, or which adds more than that to the way that remains, is a way round the block,
   not a sidestep. One that finds no way changes nothing.
3. Every later try is **a new way** to the same goal, those footprints kept out. One that finds
   none fails the order at once.
4. After `tries` tries the order **fails**: the stretch or the way is blocked with the reason
   (`held back by the character `Guard` (id 7): no way round it with it kept out (...)`), the
   character holds where it is, and `gm.order`, `gm.overview` and `sim.state` say why. Only a
   character that still makes no progress fails; one the last try got moving is let go, and the
   hold ends by itself.

Each hold counts its own tries, and in the same hold nothing is tried again before the rule's
seconds went by. What was tried is kept with the plan in hand (`gamecraft_sim::Chain`): a
plan handed over for any other reason starts over. The tiles a detour meets are built for that
plan with the footprints kept out and cached no longer than the plan: the mesh the world sees
is unchanged. A tile the cache rebuilt meanwhile is taken as it is.

Holds and chains are in the state hash under marks of their own, written only while there are
any; the stalls (the ticks without progress before a hold) are not, being reset by every good
tick. A world where nobody is held back hashes as it did. The tests are `held.rs` of the
engine's `it` suite: a crate dropped on a patrol's way after the mesh was built holds it, it says so by
that crate and gets round it; a guard or a crate in the only gate holds it and the order fails
naming the guard; a standing character where there is room is walked round and nobody is held;
a queue is held by the one in front and nothing is tried against it. Their state hashes are
pinned, and so are (2026-12-21) a straight order and a player's character held by a wall, with
nothing tried; the finding of each way of walking is in `held_back.rs` of the simulation's
`it` suite.

**What it costs is counted** (2026-12-22; AGENTS.md rule 18). A character that made no progress
is asked who touches it: the character with the right of way whose disc touches its own, else
the first solid its step was pushed out of. Until that day every stalled character was answered
by a walk over every character of the running world, so a hundred players each pushing into a
wall cost ten thousand looks a tick. From that day the characters are **listed by cell once a
tick**, the first time the question is asked (`gamecraft_sim::held_back::Nearby`): a tick where
nobody stalls pays nothing, a tick where somebody does pays one look at every character, and
each stalled character looks only at those in the 2 m cells around its reach. The answer is the
same to the bit: the walk is kept as the reference (`gamecraft_sim::held_back::HeldLookup`,
`Sim::set_held_lookup`), and `held_cells.rs` of the simulation's `it` suite plays a crowd
through both. The work is `TickWork::held_looks` and `TickWork::held_solid_tests` of a tick,
and the sums of the run are `Sim::held_looks` and `Sim::held_solid_tests`: in no hash, and not
in `sim.state`, whose `work` keeps its shape. What a held character costs a tick, with 1, 10 and
100 pushing into the walls of a lattice of 100 rooms for 600 ticks (`held_cost.rs`): the held
check 2 looks a character a tick, whatever their number (1, 10 and 100 by the walk); its step
24 to 136 solid tests, over the walls the index finds in the 32 m cells around it, which is
what any blocked step costs there; the members of the index and the solids the check tries 17
to 68; no walk of the entity store, and no pair in the physics (a character's capsule is
kinematic and a wall is fixed). The last 60 ticks cost exactly what the first 60 did, and
`nav.held` is raised once a hold, however long it lasts.

## What is not here yet

- The pose of a swimming character on the mesh's ways (M6), and a stroke under water: diving,
  and water that carries a body along (`design/water.md`, *Open*).
- Doors that open, climbing over a wall without a link, a jump up: a surface is
  reached by walking, by a jump down, a ladder and a vault.
- Swimming, climbing over a wall without a link, a jump up: a surface is reached by walking,
  by a jump down, a ladder, a vault and a door.
- A door found by the mesh from the world's shapes (a `door` component is declared), and a
  double door: two leaves are two doors.
- A thin solid that is no door (a plank of 4 cm) still hides from the raster between two column
  centres; only a door's panel takes the columns it crosses.
- A drop's, a ladder's and a vault's link is costed by its length alone, without the walk to
  where it starts (a door's link counts that walk): of two such links joining the same two
  polygons the first on the mesh wins, whichever is nearer. Counting the walk for every kind
  moves the pinned paths (the `steer-offmesh` walker would jump down at the nearest ledge
  instead of the shortest link; found 2026-12-05 through the doors), so it is a change to
  make on purpose, with the pins.
- The cost of a way over a tile border is the walk to the middle of what may be crossed there,
  and a border of two 32 m tiles is often one wide opening: a path whose way over it lies near
  the border's end looks longer to the search than it is, so a door a metre over the border
  may be planned round (found 2026-12-05 through a door: a patrol west of the border went
  round the wall, one east of it through the door). The cost of the crossing by its nearest
  point would fix it, and moves the pinned paths.
- A squad that jumps a fence together: the landing is not checked for characters, which
  avoidance does not foresee; they land on each other and are pushed apart afterwards.
- A ladder and a vault found by the mesh from the world's shapes (a rungs component, a fence
  of a height a character vaults): today both are declared with a `nav_link`.
- A patrol pushed off its way by something that moves is planned again only when an edit
  touches the way; asking for a new way when it is off its corners, as a steering character
  does, would cost a plan per patrol after every crowd.
- Avoidance moves only characters that walk the mesh: a guard at its post and a character an
  agent or a player drives walk through others as before (they are avoided, never moved).
- A tipped box as the sloped surface it is: the raster takes the upright span around it, so a
  ramp is planned round, not over. (A slope drawn in a `trimesh` collider is walked on since
  2026-12-21: *What is an obstacle*.)
- Merging rectangles into larger convex polygons (Hertel–Mehlhorn), which would cut the polygon
  count of organic boundaries; a mesh kept in a project.
- A region counted over the tiles it crosses: one with less than 2 m² inside a tile is dropped
  there, so a band of one row along a tile's edge ends at the tile (found 2026-11-29).
- A character that walks straight, or is driven by input, is only said to be held
  (2026-12-21): it is not got round over the mesh and its order does not fail. One that
  scrapes along what it touches, going on with less than a quarter of its way, is said to be
  held although it gets round by itself: the finding cannot tell that from standing for good.
  Its hold ends the tick it stops setting out (the stick let go, the goal reached), so a report
  reads it while the input lasts; the `nav.held` event is the record.
- One that stands in a corridor too narrow to pass it is got round by the corridor's end: the
  second try's new way is as long as that (found 2026-12-06: one sent the other out by the end
  near it and back along the outside). Waiting until it moves is not a try; a sidestep's
  rejoin chosen on the way itself, not at fixed distances beside it, would be tighter.
- What holds a character is what the collision or the avoidance names: one that avoidance
  pushed off its way into the wall beside an opening is held by that wall, although a
  character standing in the opening is why (found 2026-12-06, entering a gate diagonally).
  Naming the character ahead in its way when one is would read better.
