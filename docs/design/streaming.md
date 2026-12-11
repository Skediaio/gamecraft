# Streaming cells near the viewer

Decided 2026-12-10 (`decisions.md`, *Streaming keeps the picture resident, never the
simulation*). Step 1 is built: the rule (`crates/gamecraft-project/src/streaming.rs`), the
renderer that draws by it (`crates/gamecraft-render`) and the command `view.streaming`. The
scene is built in parts since 2026-12-11: a cell that enters adds its items, a cell that
leaves drops them, and a live frame's budget is in bytes. Step 2, a client's resident set, is
*(planned)*; everything named here that does not exist yet is marked.

## What it is, and what it is not

A large world is split into cells (`design/projects.md`, *A large world is stored in cells*):
one file per cell, so that no file holds the whole world. Streaming decides which of those
cells a **host** keeps *resident*: loaded, and drawn. It is a rule for the host's memory and
its pictures, and for nothing else.

**The simulation stays authoritative over the whole document.** A server, and any host that
plays a world, hold every entity and step all of them, wherever a viewer stands. Nothing of
streaming is in the document, in a command's result, in the journal or in the state hash: the
same world and the same inputs give the same hash on every host, whether it streams, where its
viewer stands and whether anybody looks at all. That is rule 3, and it is what a replay, a
save and the network's interest hash rest on.

So, in the terms of the roadmap item (*streaming cells near the player in the renderer and the
simulation*), the simulation never streams. What streams is what a host keeps **drawn and
resident**:

| Step | What is kept to the resident cells | Status |
|---|---|---|
| 1 | the renderer's scene: the entities (plants are entities) and the terrain chunks of the cells round the view | built, 2026-12-10 |
| 2 | a client's resident set: the records of the cells round the view, loaded from their files or sent by the server | *(planned)* |

A server holds everything and streams nothing: its world is whole by definition.

## What stays the whole world's

Streaming takes away what is *placed in cells*. What is one thing over the whole world stays
as it always was, and a streamed picture shows it unchanged:

- the environment, the sun and the sky;
- the lights: every lamp's light on the ground of a cell that is drawn comes from the whole
  world's list of lamps, so a lamp in a cell beyond the radius still lights a wall inside it;
- the sea and the water areas, planned over the whole terrain;
- the endless ground plane beyond the terrain;
- the terrain's collision and its heights: a character walks on the whole field, and a
  character beyond the radius falls and collides as ever. Only what is *drawn* of the terrain
  is cut into chunks;
- the far levels of cells (`HLOD`), which have their own rule already: they settle around the
  eye by distance, over frames, and are not cells of this grid.

The followed character and the hidden one (the driver whose body the camera is inside) are
drawn wherever they stand.

## The cells

A cell is a project's: `(cx, cz)` on a grid of `cell_size_m` metres, `cx * size <= x <
(cx + 1) * size` (`design/projects.md`). A world file has no project and no grid, so the
settings carry the side of a cell (`cell_m`, 512 by default, the project's default).

- **An entity stands in the cell of its own place on the ground**, by its x and z: where it is
  drawn. (A cell *file* holds an entity by its root, so that a prefab instance stays together
  in storage; that is where it is stored, not where it is seen.)
- **A cable stands where both its ends stand.** A cable is kept only when both the entities
  its ends belong to are kept: the scene never holds a line an end is missing from, which the
  renderer would report as broken. A cable to a post beyond the radius is left out whole, with
  the post; the cables of the resident cells are listed, and one goes out or comes in as an
  end leaves or returns, without a walk. An end that is not in the world at all is not
  streaming's doing: that cable is kept and says so, as without streaming. No other drawn
  entity depends on another for where it is drawn (a child is drawn at its own place).
- **A terrain chunk is kept when a resident cell touches its square.** The terrain is drawn in
  chunks of 64 x 64 terrain cells; a chunk on the edge of the radius is drawn whole, so no
  crack opens at the radius. The apron that eases the terrain's border down to the endless
  ground is drawn only when the whole field is resident: it belongs to the border, not to a
  cell.

## The radius rule

The view stands at a point on the ground (its x and z; the height is not looked at).

- A cell **enters** when the nearest of its points is within `radius_m` of the view. The
  nearest point, not the centre: as soon as any of a cell's ground is within the radius the
  cell is resident, so nothing within the radius is ever missing.
- A cell **leaves only beyond `radius_m + band_m`.** The band between the two is hysteresis: a
  cell at the edge of the view does not load and unload again and again while the viewer moves
  a little, and each flap would cost a build.
- **The radius is measured on the ground, from where the view stands.** A camera high above
  the ground stands over a point of its own: the cells kept are those round that point,
  whatever the camera looks at. A picture from far above (an overview, a drone's) needs a
  radius that reaches what it shows, or streaming off; a view on foot, from a vehicle or from
  a third person's camera a few metres back never notices. Keeping the cells the camera's
  frustum meets, up to its far plane, is a change for step 2.

| Constant | Value | Why |
|---|---|---|
| `DEFAULT_RADIUS_M` | 2000 m | twice the distance a model's own items draw at the most, so a view on foot holds what it can make out |
| `MIN_RADIUS_M` | 16 m | a cell's smallest side |
| `MAX_RADIUS_M` | 20 000 m | about the far plane of a view: a cell beyond it draws nothing |
| `DEFAULT_BAND_M` | 200 m | a tenth of the radius: more than a view on foot covers in a second |
| `MIN_BAND_M`, `MAX_BAND_M` | 0, 2000 m | none, or a whole radius |
| `DEFAULT_CELLS_PER_FRAME` | 16 | a frame's budget below |
| `MIN_CELLS_PER_FRAME`, `MAX_CELLS_PER_FRAME` | 1, 4096 | |
| `MAX_AREA_CELLS` | 65 536 | the cells one update looks at, at the most |

The radii and the side of a cell together decide how many cells one update walks (the square
round the view of `radius_m + band_m`); over the cap the settings are refused, naming the
largest radius that fits. A view never walks a grid of millions.

## The order

- **Leaving is free and at once**: a cell beyond the band goes in the update that finds it
  there, whatever the budget. Letting go costs nothing next to building.
- **Entering is nearest first.** Cells that are as near as each other enter by their
  coordinates: the lower x, then the lower z. The distances are compared as `f64` bit patterns
  (`total_cmp`), so the same view at the same place gives the same order on every platform,
  and two hosts with the same settings admit the same cells in the same order.
- **Before the first update** (no view was given yet) everything is resident: the whole world,
  as it always was. A host that never says where it looks never streams.

## The budget

- A **live frame** brings in at most `cells_per_frame` cells; the others wait (`pending`),
  nearest first, for the frames after. A frame that finds the view among other cells also
  *shows* what is already resident: the cells that wait are not drawn until they enter.
- A **picture is settled**: every cell within the radius comes in at once. A picture is one
  image of one instant; it has no frames to wait over.
- A live frame's budget is **in cells and in bytes** (`budget_bytes`, 8 MiB by default): a
  frame brings in at most `cells_per_frame` cells, and stops before the first that would
  bring what the frame uploaded past the bytes. What a cell costs is counted before anything
  is uploaded: its entities' geometry and the terrain chunks it brings (44 bytes a vertex, 4
  an index, 8 a vertex more for a terrain chunk's layer weights), the textures of the models
  and images it shows that are not read yet, and the far level of its cell; what stands
  already costs nothing. A cell whose cost is not known (a file is not read yet) comes in
  only as a frame's first cell. A frame brings one cell in at the least, whatever it weighs,
  so that nothing starves: the budget bounds a frame, it never blocks.

## In the renderer, as built

`WorldRenderer` streams from `set_streaming` on, and stops with `stop_streaming`;
`streaming()` is its report. Nothing of VisionCraft is
named in that interface (rule 13): the streamer lives in `gamecraft-project`, beside the cells
it names, and the renderer only asks it.

- **The scene is built at a sync**, as it always was, and a sync builds it from a **view** of
  the world (`gamecraft-render/src/streaming_view.rs`): a copy that holds only the entities
  of the resident cells (`World::view_keeping`). The view is made once for a set of cells and brought level with
  the world for what changed since, by the change list and without walking the world again
  (`World::refresh_view`): a character that walks costs what it always cost. When the resident
  cells, the followed or the hidden character change, the view is made again and everything is
  looked at.
- **A live frame** (`draw_view`, `advance_view`) gives the streamer the eye and a frame's
  budget. If the resident set changed, the scene stays as it was built for that frame and the
  sync of the next frame builds it for the new cells: a frame costs at most one build, and
  the cells come in over the frames.
- **A picture** is drawn for every cell within the radius of its eye. The command line says
  where before the sync (`set_view_point`), so the scene is built once, for those cells. A
  host that does not know the eye before the sync draws with `render_view_over`, which hands
  the height field and builds the scene for the eye when the sync did not know it. A picture
  through `render_view` whose eye was never said is drawn as the scene is and says so in its
  problems: never a wrong picture without a word.
- **The window** answers `view.streaming` as it answers `view.screenshot`: the control asks it
  right before the line runs, the window applies the ask to its renderer and builds the scene
  there and then, and the host's answer is what the window said.
- **The scene is in parts** (`renderer/stream_parts.rs`), from the first build at a placed
  view. Every resident cell has a part: the items of the entities that stand in it (shapes,
  prisms, models, plants, decals and glows), built over that cell alone. A terrain chunk is
  one item of its own, kept while any resident cell touches its square and dropped when none
  does. A cell that enters adds its part; a cell that leaves drops its part; the entities
  are indexed by cell, so neither walks the world.
- **What is whole over the view** is built again at each change, as one build: the entities
  that walk and what hangs on them, the cables (planned over the view, as their ends stand
  in cells), the pictures, and the far levels, each cell of which is kept from the change
  before while its content and its take-over distance are the same. The roads are planned
  over the view and differ per chunk and look: a chunk's item stays while its mesh is the
  same. The water plan and the lamp lights are the whole world's and change only with the
  world.
- **A whole build** (one build of everything, as before streaming had parts) is still what
  a sync makes when streaming is off, when the streamer's cell side changes, when a model is
  read again with a node that is a part now, when an entity that stands changed (a command
  edited the world), when the terrain, the ground's grid, the sheets or the assets changed
  (the chunks, the roads and the tile maps were made from other ground), and for another
  world.
- **Plants** of a cell's part are generated for that cell, through the near-mesh cache of
  the change (`stream_scene.rs`): what the entering cells stage is counted, taken by their
  builds and settled at the end of the change.

What a change of the resident cells costs:

- The parts of the cells that came in, the chunks they bring, and what is whole over the
  view; the cells that left only let go. At a walk that is a few cells' items and the far
  levels that changed, once per cell crossed; the world is not walked. The report of
  `streaming()` says what the last change did (`last_change`): the cells added and dropped,
  the bytes they and their chunks uploaded, the bytes of what was built over the view, and
  whether a budget cut the change short.
- What is not counted is not spent twice: a cell that re-enters finds its chunks, its
  models' files and the far level of its cell where they were.

## The command

`view.streaming` is a host command (the command line's pictures, or a window):

```jsonl
{"id": 1, "method": "engine.execute", "params": {"command": "view.streaming", "params": {"on": true, "radius_m": 1500}}}
{"id": 2, "method": "engine.execute", "params": {"command": "view.streaming", "params": {"eye": [820, 2, -410]}}}
{"id": 3, "method": "engine.execute", "params": {"command": "view.streaming", "params": {}}}
```

It sets the rule and reports: the settings in force (`budget_bytes` among them), where the
view stands, the cells that are resident (`[[x, z], ...]`) and those that wait, what the last
build kept of the world and left out for the streamer's sake, and what the last change of
the cells cost (`last_change`). A parameter that is wrong is refused naming it, and nothing
changes. The document does not change and there is nothing to undo.

## Step 2 *(planned)*

- **A client's resident set.** A client of a network session holds the whole document and
  only the *records* of the relevant entities (`design/networking.md`): relevancy there is an
  entity's distance from a view point (`enter_m`, `leave_m`) with the same hysteresis. Step 2
  makes the client's world a view of the resident cells over what the server sends, by this
  same rule, so that the relevancy of the network and the residency of the host agree on what
  is round the view.
- **Opening from the cells' files.** A project is opened by reading its cells round the view
  first (`Project::load_cells`), so that it is drawn sooner, and the rest of the cells after:
  a host that *plays* a world still needs the whole document, by the decision above, and the
  document is the small part of it (the scene is what costs memory). Until step 2 such a
  project refuses to save. Whether a world too large to hold as a document at all can be
  played is not a question of streaming and is not decided here.
- **Keeping the cells the camera's frustum meets**, up to its far plane, in the place of the
  cells round the view point (the radius rule above): a picture from far above would then
  need no radius that reaches what it shows.
- **The browser**: a radius chosen from a memory budget, since a page has far less than a
  native host.
