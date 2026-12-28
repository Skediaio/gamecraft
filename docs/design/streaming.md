# Streaming cells near the viewer

Decided 2026-12-10 (`decisions.md`, *Streaming keeps the picture resident, never the
simulation*). Step 1 is built: the rule (`crates/gamecraft-project/src/streaming.rs`), the
renderer that draws by it (`crates/gamecraft-render`) and the command `view.streaming`. The
scene is built in parts since 2026-12-11: a cell that enters adds its items, a cell that
leaves drops them, and a live frame's budget is in bytes. A project is opened from the cells'
files round the view since 2026-12-11 (*Opening from the cells' files*, below), and a
network client's document is a view of its resident cells since 2026-12-11 (*A client's
resident set*, below), and the page in a browser chooses its radius from a memory budget
since 2026-12-11 (*The browser*, below), and the cells a camera's frustum meets are wanted
first and kept longer since 2026-12-16 (*The cells a camera's frustum meets*, below), and the
footprint of a camera that looks steeply down since 2026-12-21 (the same section). The
rest of step 2 is *(planned)*; everything named
here that does not exist yet is marked.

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
| 2 | a client's resident set: the records of the cells round the view, loaded from their files or sent by the server | built, 2026-12-11: the files round the view are read first at an open, and a network client keeps the records of the cells the server says are resident |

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
  a third person's camera a few metres back never notices. With `frustum_far_m` the cells
  the camera's frustum meets are kept too, beyond the radius (*The cells a camera's frustum
  meets*, below), and since 2026-12-21 a camera that looks steeply down keeps the footprint
  its picture lands on; the round stays the floor.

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
  is uploaded: its entities' geometry (44 bytes a vertex, 4 an index, 64 an instance of an
  item) and the terrain chunks it brings (8 bytes a vertex more for their layer weights), the
  textures of the models and images it shows that are not read yet; what stands already
  costs nothing. A cell whose cost is not known (a file is not read yet) comes in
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
  that walk and what hangs on them, a vehicle that has wheels and whatever has a cable, the
  cables (planned over the view, as their ends stand in cells), the pictures, and the far
  levels, each cell of which is kept from the change before while its content and its
  take-over distance are the same. Every look of their entities is drawn there, from the list
  a cell's part draws its entities with (`standing_looks`): shapes, prisms, models, ponds,
  plants, decals and glows. An entity is whole over the view or of a cell, never both, so
  nothing is drawn twice; until 2026-12-21 the whole drew no shape and no glow, and a vehicle
  drawn by a shape had wheels and no body in a streamed picture, a walking character no lamp.
  A prism of the whole that stands on the ground is made again where the ground under it
  moved, as a cell's is. The roads are planned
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

It sets the rule and reports: the settings in force (`budget_bytes` and `memory_bytes` among
them), the radius in force (`radius_in_force_m`: the setting's, or the budget's choice), where
the view stands, the cells that are resident (`[[x, z], ...]`) and those that wait, what they
hold on the host (`resident_bytes`), what the last build kept of the world and left out for
the streamer's sake, and what the last change of the cells cost (`last_change`).
`memory_bytes` is the budget of *The browser*, for any host; 0 is none. `frustum_far_m` is
the far distance of *The cells a camera's frustum meets*; 0 is the round alone, and
`frustum` says `{far_m, form, heading, half_deg, footprint, resident_met, resident_beyond}`,
`null` without it: `form` is `"wedge"` or `"footprint"` (`null` while nothing is taken) and
`footprint` the footprint's corners as `[[x, z], ...]` (`null` for a wedge). A parameter
that is wrong is refused naming it, and nothing
changes. The document does not change and there is nothing to undo.

A project opened with the cells round a view read first answers `near: {at, radius_m,
read_first: [[cx, cz], ...], unread}`; a picture taken before the rest is read says the same
in `near`, and `project.info` keeps how the open went in `opened_in_parts: {near, at,
radius_m, rest_ms}` once the project is whole:

```jsonl
{"id": 1, "method": "engine.execute", "params": {"command": "project.open", "params": {"path": "skirmish-night-mod", "near": [820, -410], "radius_m": 1500}}}
{"id": 2, "method": "engine.execute", "params": {"command": "view.render", "params": {"camera": {"position": [830, 30, -380], "target": [820, 0, -410]}}}}
{"id": 3, "method": "engine.execute", "params": {"command": "project.info", "params": {}}}
```

The first reads the cells within 1500 m of (820, -410) and answers with the nine cells it read
first and how many wait; the second is drawn from them alone; the third reads the rest before
it answers, and the project is whole and saves from then on.

## Opening from the cells' files

A project split in cells is opened in two steps (`project.open` with `near: [x, z]`, and
`radius_m`, 2000 m unless given), so that it is drawn sooner. A host that *plays* a world
still needs the whole document, by the decision above, and the document is the small part of
it: the scene is what costs memory. Whether a world too large to hold as a document at all can
be played is not a question of streaming and is not decided here.

1. **The cells round the view are read first, nearest first.** The host reads every file that
   is not a cell file, as it always did, and lists the cell files. The world that opens and the
   side of its cells are known from the `pack.json` and `world.json` files alone
   (`Project::opening`), so the grid is known before any cell is read. The cells within the
   radius are the streamer's own list (`cells_round`: the rule of *The radius rule* with no
   band, nearest first, as near as each other by x then z), and their files are read in that
   order; `Project::load_cells` loads them. The project is taken as open: the document holds
   the entities of those cells over the whole world's terrain, environment and fields, and a
   picture can be drawn at once (`view.render`, `view.streaming` work on it, and say in their
   answer that the rest is unread: `near: {read_first, entities, unread}`).
2. **The rest is read before any other command.** The next command that is not a picture
   (`view.render`, `view.screenshot`, `view.streaming`) first reads the other cell files, in
   the same order (the cells of the world nearest first, then those of other worlds), and
   opens the project whole (`Project::load`): the document is replaced by the whole, with the
   ids a whole open gives, and the project saves as any other. A command that replaces what is
   open (`project.open`, `project.new`, `file.open`, `file.new`) has no use for the rest and
   drops it unread when it succeeds; when it fails, what was open stays as it was, rest
   included. A cell file that cannot be read, or that is no layer file (each is checked as it
   is read: `check_layer_file`), is an error of the first command that needs it, naming the
   file; what was read before stays read, and every command but a picture says the same error
   until the file is mended, so nothing else runs on the part. A whole that does not load once
   every file is read fails the same way each time, until the project is opened again.

What follows from this:

- **Nothing but a picture runs on the part.** No edit is made on it, so nothing is lost when
  the whole replaces it; and no command that changes something hands out an id of the part.
- **The ids of the part are not the whole's.** A runtime id is an entity's place in the
  resolved order, and the cells unread hold places. So while the rest is unread `view.render`
  refuses an entity named by id (`follow.entity`, `camera.entity`, `for`, `other` as a number)
  with a sentence that says why: name it by name, or run any other command first. By name is
  right, as it always is.
- **A picture of the part is a picture of those cells**: the entities and chunks of the cells
  read, the whole world's terrain, environment, sea and endless ground, and the lamps of the
  cells read only (a lamp beyond the radius does not light a wall inside it until the rest is
  read). The streamed picture of the whole differs there, and at the radius nothing else does.
- **The index waits for the whole.** A project opened round a view makes no SQL index until
  its rest is read (`index: {deferred}`): the rows of a part would be rebuilt at once. Whole,
  the files read are the same set as a whole open reads, so an index on disk that holds their
  world is recognised and reused as before.
- **A project with every cell in the round is whole at once** (`near.unread` is 0). A world
  not saved in cells has no cells to read first: it opens whole, with a warning that says so.
- **`cells`** (`project.open` with `cells: [[cx, cz], ...]`) stays what it was: those cells
  only, never the rest, for a host that looks at an area and saves nothing. Such a project
  refuses to save. `cells` and `near` are not given together.
- **Counted, not timed** (rule 18): the files are read in one order on disk, every cell file
  once (`projects.rs`: the small files, then the round nearest first, then the rest); a load
  with the round parses the cell files of the round only, though the packs hold every cell
  (`pack.rs`); the cell files of the rest are parsed twice, checked as they are read and by
  the load, the round's once; a save round trip of a project opened in parts is
  byte-identical to one opened whole; the town of `open_oracle.rs` opened round a view plays at
  the same pinned state hash.

## A window opens at the world's start (2026-12-16)

A window opens a project where its world starts and reads outwards from there, as most
engines do (a start point in the part of a level that is always loaded, the rest streamed
round it). Decided 2026-12-16 (`decisions.md`, *A world in cells records where it starts*).

- **The start view is found from the document** (`gamecraft_project::start_view`): the
  player's character, which is the first character in id order, the one a window follows;
  else the place of the camera the world names (`view.camera.position`); else nothing. The
  document has no other start: there is no spawn point in the world model, so a world with
  neither has no start view and is opened whole.
- **A save records it.** The characters are in the cell files, so the start cannot be found
  before a cell is read. `project.save` (and `project.new`) of a world in cells therefore
  writes the place as `start: [x, z]` in the root pack's `world.json`, beside `cell_size_m`:
  a key of the project, not of the world (it is in no document and no hash), rewritten by the
  save after which it differs, and left out for a world in one file per layer, where there is
  nothing to read first. It is derived, and it only ever decides the order files are read
  in: a `start` that is stale or written by hand costs time and nothing else, because the
  player is found again from the whole document.
- **`project.open {at_start: true}`** opens in two steps as `near` does, round that place
  (`Project::opening` gives it with the grid, from the small files alone), and says so
  (`near: {at, from: "start", ...}`). A world that records no start opens whole, with a
  warning that says to save it once or to give `near`. Not with `near` or `cells`.
- **The window** (`Game::from_project`, natively) opens with `at_start` and the streamer's
  default radius (2000 m), reads the rest (`Host::read_the_rest`: a game plays the whole
  document, by the decision at the top of this file) and starts. Its line on stderr says how
  many cell files round the start were read first and how many after them
  (`StartTimings::near`). Told to follow another character (`--follow`), it opens whole.
  What the view then brings in as it walks out is the scene's, by the streamer
  (`view.streaming`), as before.

Not done here, and why: the window's first frame is still drawn after the rest is read,
because its game is built from the whole document before the first frame; drawing from the
part while the rest is read on a thread is the thread item below, and of it the models'
files are read off the frame since 2026-12-16 (*Reading off the frame*), while the cells' own
files are still read by the command that needs them. Opening without replacing the document
comes with it. The design keeps them possible: the part is only ever looked at. The page in
a browser opens a world file an export wrote (one file, no cells), so there is nothing for it
to read first: a page that fetches a project's cell files is not built. Tests:
`open_cells.rs` of `gamecraft-automation` (the open at the start, the picture of the part,
the rest, the view walking out; the save that records the start and the one after a move)
and the window's `a_project_in_cells_opens_from_the_cells_round_its_start`.

## A client's resident set (step 2, 2026-12-11)

A client of a network session used to hold the whole document and, over it, only the *records*
of the relevant entities (`design/networking.md`): relevancy there is an entity's distance from
a view point (`enter_m`, `leave_m`) with the same hysteresis. Now its world is a view of the
resident cells over what the server sends, by the rule of *The radius rule*, so that the
relevancy of the network and the residency of the host agree on what is round the view. The
server holds everything and streams nothing (`gamecraft-net`, `resident.rs` and
`NetServer::with_residency`):

- **Each seat has its resident cells**, placed by `Residency` (the rule above for several view
  points: a cell is resident within `radius_m` of any of them and leaves beyond
  `radius_m + band_m` of all of them) round the view points the replication uses for that
  seat: where its own characters are, and any extra points it was given. The settings are the
  streamer's (`radius_m`, `band_m`, `cell_m`; the frame budgets are not used, a server draws
  nothing). The server tells the seat its cells, all of them each time they change
  (`{"resident": {cell_m, cells, drop_rest}}` on the reliable channel).
- **The records of a cell come with the cell.** The entities that do not move are indexed by
  the cell each stands in (`Standing`); when a cell comes into a seat's set, the seat is sent
  the records of the cell's entities with its next records message (256 a message, so a cell
  of plants travels in several), and when the cell leaves they are dropped. What moves keeps
  its rule: a record with its first replica, while it is relevant.
- **An entity stands in the cell of its root**, as in the cells' files
  (`gamecraft-project/src/cells.rs`): the entity at the top of its chain of parents, so the
  children of a prefab instance go with their instance; an item in a slot stands where its
  container does (`standing_cell`). So what a host loads from the files round a view and what
  a server sends for the same cells are the same records.
- **Edits are cut to the cells.** What a command changed of the entities that do not move
  reaches a seat when the entity stands in one of its resident cells, or when the seat held
  its record and it left them (then it goes). The environment, the scenario, the journal and
  the next id still reach every seat.
- **At its join the client makes its document a view** of the cells it is told first
  (`drop_rest`): it opened the whole project, and keeps what stands in them; the edit that
  follows brings those records as the server has them now and drops the movers among them.
  **A seat that looked at nothing holds everything** until it is given a view point (a game
  master or a spectator without a camera): then its document is made a view the same way.
- **Relevancy and residency are checked together** (`check_agreement`): `enter_m` within
  `radius_m` and `leave_m` within `radius_m + band_m`, else a mover a seat is shown could
  stand in a cell whose ground that seat does not hold. A server made with `NetServer::new`
  starts from the streamer's defaults widened to its replication; `with_residency` refuses
  settings that disagree, naming both rules.
- **The client's picture is a whole build of its document**: streamed by the same rule round
  its character, bit for bit the picture of the document drawn whole, nothing of it left out.
- **Counted, not timed** (rule 18): round a view that runs 177 m, the cells the client is
  told and the records it holds equal the rule's own statement at every packet tick, within
  the radius and not beyond radius and band, nothing between flapping; 45 cells and 45
  records at the join (the rounded square of 7 by 7 cells without its corners); as many
  records as cells at every tick; every mover the client is shown has the server's record and
  stands in a held cell; the server's counts of cells entered and left are the test's
  (`gamecraft-net`, `tests/resident.rs`; the picture in `gamecraft-cli`'s `net_view`).

Not done here: a budget for the records of the cells that come in (a cell of plants is sent
whole, in as many messages as it takes); what a player may read, which is still cut down to
the movers its client holds and not to its cells, so a reading of a player names what stands
still wherever it stands (`design/networking.md`, *What a player may read*); an entity's own
place in another cell than its root's, which the renderer's view judges by the entity's own
position while the files and the server go by the root's; and an item in the slot of a moving
character, which is neither replicated with the character nor a record of a cell.

## The browser (step 2, 2026-12-11)

A page has far less memory than a native host, so the window in a browser streams within a
**memory budget**: a setting, `memory_bytes` of `StreamingSettings` (the command's
`memory_bytes`; a project's document does not hold it, as none of the streamer's settings),
with a named default, `DEFAULT_MEMORY_BYTES` = 256 MiB. With a budget `radius_m` is the cap,
and the radius in force is chosen at every view as **the largest whole number of cells** (the
cap itself when it is not one) **whose round fits the budget**: the cells within the radius
and the band, each taken to hold what the host was told of it and a cell never told of the
largest told of (`DEFAULT_CELL_BYTES` = 8 MiB before any). When not even one cell's round
fits, the radius is one cell (the cap when that is below one cell), whatever it holds.

- **Where the budget comes from** (`apps/gamecraft/src/stream_budget.rs`, a pure rule):
  `?memory=<MiB>` (a whole number from 1 to 1048576; `0`: the page streams no cells, as
  before); else an eighth of what the browser says the device has
  ([`DEVICE_MEMORY_SHARE`]): `navigator.deviceMemory`, Chromium only and in a secure context,
  rounded down to a power of two and no more than 8 GiB, so 32 MiB to 1 GiB; else the
  default. What was decided, and why a `?memory=` was not used, is told on the console.
- **What the page can learn of its memory** is that one approximate number, and nothing more:
  no browser tells a page how much it may allocate. So the budget is a share of the device,
  never a measurement of the tab.
- **How resident-cell bytes map to a radius** (`MemoryBudget` in
  `crates/gamecraft-project/src/streaming.rs`): the round's bytes are the sum over its cells
  of what each was told (`Streamer::held`: a renderer tells each cell it built) and of the
  largest told of for the rest. The choice is a search over the whole numbers of cells up to
  the cap (at most a few dozen candidates, each counted over the cells the budget remembers:
  `MAX_KNOWN_CELLS` = 4096, the farthest quarter forgotten when it is full).
- **Counted, never timed** (rule 18): the renderer counts what the resident cells hold on
  the GPU (`WorldRenderer::resident_bytes`): each cell's part (the bytes it uploaded) and the
  terrain chunks its cells were the first to touch, with the apron when the whole field is
  resident. Nothing is measured by the clock.
- **No update brings a cell in over the budget**, a live frame or a view that is not one (a
  still, a new rule), **except the view's own cell**: it comes in whatever it holds, and
  nothing more until cells leave. So the resident set passes the budget by at most that one
  cell.
- **The page starts its streamer with the budget** when its device is made
  (`GameView::stream_within_memory`), the other settings their defaults; the streamer stands
  at the first frame's camera *before the first sync*, so the whole world is never built in
  parts. The native window streams only when `view.streaming` asks for it, as before. The page
  tells `window.__gcStream` what `view.streaming` answers, for a test or a tool.
- **A server's residency refuses a budget** (`Residency::new`): nothing tells it what a cell
  holds, so it could not keep one; the error says to leave `memory_bytes` out.
- **Counted, not timed**: for a given budget the resident bytes stay under it (over it by the
  own cell alone) as the view moves; the radius chosen is the largest that fits, by a closed
  form over a table of what cells hold; two streamers with one budget choose alike at every
  step of one walk; on the GPU, 1 byte leaves the view's own cell alone (16 chunks of a 2 km
  field built for it, 256 in the field), 1 MiB holds three cells of a third of a megabyte,
  16 MiB brings the radius to 160 m and 1 GiB to the cap, and the browser's smoke test reads
  the budget back from the page (`gamecraft-project` and `gamecraft-render`, `streaming`;
  `apps/gamecraft`, `stream_budget` and `offscreen`; `browser-smoke/smoke.mjs`).

Not done here: what a cell holds on the GPU is counted as what was uploaded for it, not what
the driver made of it (a texture's mipmaps, alignment); the whole view's own uploads and the
models' files are not in it; and a page that joins a network session holds the cells of its
seat (`Residency`), which know no budget.

## The cells a camera's frustum meets (step 2, 2026-12-16)

The round of the radius knows nothing of where the camera looks: it keeps as much behind the
viewer as ahead. With `frustum_far_m` (off by default: `None`, and 0 at the command) the
streamer also takes where the camera looks, as engines do, and within the same budgets:

- **The look is the host's to say** (`Streamer::look`, a `ViewLook`: the forward direction
  and the fields of view across and up the picture). The renderer says it by itself at every
  frame and picture, from the camera it draws with; an orthographic camera says none. It is
  in no document and no hash.
- **A look whose picture takes the horizon is taken on the ground as a wedge**
  (`gamecraft-project::frustum`): its point at the view, its middle along the look's
  direction on the ground, as long as `frustum_far_m` (the far distance the picture draws).
  It is as wide as the picture's middle row: a camera pitched by `p` covers
  `atan(tan(fov / 2) / cos p)` to each side, wider than half its field of view, and at most
  74 degrees (`MAX_WEDGE_HALF_DEG`), so the wedge stays convex. A camera that looks straight
  down or up (the look's part on the ground under 0.05 of its length, `MIN_LOOK_LEVEL`) has
  no direction on the ground: there is no wedge then. A cell *meets* the wedge when the
  nearest of its points within the wedge is within the far distance; the cell's square is cut
  by the wedge's two sides exactly, so a cell a side crosses is measured to the part within.
- **A camera that looks steeply down leaves a footprint** (2026-12-21). A look pitched by
  more than half its field of view up the picture takes only ground, and a wedge from the
  point under the camera says nothing of where its picture lands: before, such a picture
  needed a radius that reached everything it showed. Now the picture's four sides are cut
  against the plane of the lowest ground. That height is the host's to say
  ([`Streamer::ground`]); the renderer says the bottom of its scene's box, which is the
  terrain's lowest sample and every entity's base. Each side, which is a plane through the
  view, cuts the ground plane in a line, and the footprint is what the four half planes leave
  round the point under the view, as far as `frustum_far_m` from it on the ground, as a wedge
  is. The near side is moved back to the point under the view where it lies ahead of it, so
  the ground between the view and the picture's near row is taken in too. A camera straight
  down leaves a rectangle round the point under it, cut at the far distance; one 300 m up,
  pitched 75 degrees, 90 degrees across and 60 up its picture, a trapezoid from 80 m behind
  the point under it (its bottom row, 15 degrees past the vertical) to 300 m ahead of it,
  367 m to each side at its top and 269 m at its bottom. A cell *meets* the footprint when the
  nearest of its points within it is within the far distance; the cell's square is cut by the
  footprint's sides exactly, as by a wedge's.
  Without the ground said ([`Streamer::ground`] left out), or with the view at or below that
  plane, there is no footprint and the wedge is taken, as before (the round alone for a
  camera straight down). The look is taken as the renderer's camera takes one that does not
  roll: its up is the world's, and the negative z axis once it is nearly straight down or up
  (`STRAIGHT_UP_DOWN`).
- **Wanted first.** The order of entering is: the cells of the round the frustum meets (the
  wedge or the footprint), nearest first; then the rest of the round (those beside and behind
  the camera), nearest first; then the cells the frustum meets beyond the radius, nearest
  first; as near as each other by x, then z. A frame's budgets in cells and bytes cut that
  list as they cut the round's.
- **The round stays the floor.** No cell of the round waits for one beyond it: they are
  earlier in the order at every update. Under a memory budget the radius is chosen as
  before, from the round alone; the cells beyond it come in only while they keep the
  resident bytes within the budget, and wait in `pending` otherwise. When the view moves and
  the cells of the round that are missing would not fit, the cells that are resident for the
  frustum's sake alone (beyond the radius and the band) leave, farthest first, until they
  do.
- **Kept longer.** A resident cell leaves only when it is beyond the round's band *and*
  beyond the frustum's keep: farther than `frustum_far_m + band_m`, or out of a wedge 15
  degrees wider to each side (`FRUSTUM_KEEP_DEG`), or out of the footprint of a field of view
  15 degrees wider to each side and to that farther distance. That is the hysteresis of a
  camera that turns a little to and fro, as the band is of one that moves. A cell behind the
  camera has only the round's band, as before.
- **The cap on what an update looks at** counts the far distance: `frustum_far_m + band_m`
  with the side of a cell must stay within `MAX_AREA_CELLS`, or the setting is refused
  naming it.
- **Reported.** `view.streaming` answers `frustum_far_m` and `frustum: {far_m, form,
  heading, half_deg, footprint, resident_met, resident_beyond}`: which form was taken (`form`:
  `"wedge"`, `"footprint"`, or `null` while no look was said or it takes neither), the look's
  direction on the ground (`null` while no look was said, or one nearly straight down or
  up), half the wedge's angle (`null` for a footprint), the footprint's corners as
  `[[x, z], ...]` in metres, in order round it (`footprint`, `null` for a wedge: the
  footprint cut by a polygon of sixteen sides that holds the circle of the far distance, so
  that it shows every cell the streamer wants of it), the resident cells the frustum meets
  and those of them that are resident for its sake alone.
  Nothing is hidden: an agent can draw what the streamer will want.

| Constant | Value | Why |
|---|---|---|
| `DEFAULT_FRUSTUM_FAR_M` | 4000 m | twice the default radius; named in errors as the example |
| `MIN_FRUSTUM_FAR_M`, `MAX_FRUSTUM_FAR_M` | 16, 20 000 m | the radius's limits |
| `MAX_WEDGE_HALF_DEG` | 74 | with the 15 of the keep, under a quarter turn: the wedge is convex |
| `FRUSTUM_KEEP_DEG` | 15 | a head's turn to and fro does not unload a cell, for a wedge or a footprint |
| `MIN_LOOK_LEVEL` | 0.05 | a pitch over about 87 degrees has no heading worth a wedge |
| `STRAIGHT_UP_DOWN` | 0.999 | where a look nearly straight down or up takes its up from the negative z axis, as the renderer's camera does |
| `FAR_SIDES` | 16 | the sides of the polygon a footprint's corners are reported by: it holds the circle of the far distance, within two hundredths of it |

The footprint of a camera that looks steeply down was the open item of this section until
2026-12-21. Its oracles:

| Test | Oracle |
|---|---|
| `a_camera_that_looks_steeply_down_holds_the_cells_its_picture_lands_on` (`gamecraft-project`, cells of 64 m, a round of 64 m, the frustum to 2000 m) | the picture's trapezoid by closed forms (300 m up, 75 degrees down, 90 across, 60 up): every cell that a grid of 21 by 21 points of it covers is resident; the round of 9 cells is the floor; cells far to the side, far ahead, far behind and beyond the far distance are not; the report says `footprint` with the four corners; by live frames the round comes first, then the nearest cell beyond it, and the set is the settled one's; under a memory budget of 20 cells the round is held and nothing more |
| `a_camera_straight_down_holds_the_rectangle_round_the_point_under_it` (`gamecraft-project`) | 500 m up, 90 across and 60 up: every cell that a grid of points of the rectangle of 500 m to each side and 288.7 m before and behind covers is resident, the cells beyond it on every side are not, `heading` is `null` |
| `a_steep_camera_keeps_its_cells_over_a_small_turn_and_keeps_its_wedge_without_ground` (`gamecraft-project`) | a turn of 10 degrees and a tilt of 10 degrees keep every resident cell; a turn about face drops the cells that were far to one side; without the ground said the wedge is taken as before (`2240 m` ahead resident, the ground behind the view not), a height that is not a number is refused naming `ground`, a view at the lowest ground has no footprint |
| `frustum.rs`'s own tests (`gamecraft-project`) | the straight-down footprint is the rectangle of 500 by 288.68 m to a rounding; the 75-degree one has the four closed-form corners and the view's point inside it; the 45-degree one takes the point under the view into its near side (a cell behind it is not met); the 31-degree one is cut at the far distance on the ground (a cell of its picture's ground beyond it is not met); a look at or below the plane, a number that is not whole and a hostile place give no footprint and never panic |
| `a_picture_from_high_above_holds_the_cells_its_picture_lands_on` (`gamecraft-render`, llvmpipe or a GPU) | a yard of cubes from 150 m up, pitched 75 degrees: the picture with the footprint differs from the whole build's in fewer than a tenth of the pixels the round alone's picture does, and more than 500 pixels differ between the round alone and the whole build; the report says `footprint`; a camera straight down from 300 m holds the cells of its picture's rectangle round the point under it, within the far distance |

Not done: the window and the page do not turn it on by themselves (`view.streaming
{frustum_far_m}` does, on any host); the command line says the eye before a picture's sync
but not the look, so a picture with a frustum builds its scene a second time for the cells
ahead; a server's residency has no camera and refuses the setting; the footprint's plane is
the lowest ground of the whole scene, so over a map with high relief it is larger than the
picture's ground (the cells from the point under the view out, and farther ahead than the
picture lands); the look carries no roll, so a camera that rolls has the footprint of one
that does not; and a look that takes the horizon keeps its wedge from high above too, which
wants the cells from the point under the camera out to the far distance where the picture
shows ground only from its bottom row on.

## Reading off the frame (2026-12-16)

A model that comes into a world that is being played (a cell a server sends, something a
game master places, a command) needs its files read and the model read from them. The native
window did both on the frame that first showed it. Now its frames do neither.

- **The host lists, the window's threads read.** `Host::wanted_assets` is the hand-over as a
  list: each file by where it lies (`AssetWant`), in the order of the hand-over, with the
  asset it belongs to; nothing is read. After the first list only the entities that changed
  since the last one are looked at (`Host::asset_looks` counts them: one character that walked
  is one look); all of them once when a sheet, a round or a marking kind of the catalogs
  changed, as an entity that did not change then names another file
  (`gamecraft_world::named::Looks`). What an entity names is said in one place, `gamecraft_world::named::visit_named`,
  for that look, the look over the whole world, the prefabs, an export and `asset.list` alike:
  models, mounts, gear, weapon slots with their mounts, the cases of the rounds a launcher or a
  magazine names, decals, a road's material, wall and markings, sheets, icons and a vehicle's
  sounds (since 2026-12-23; before, a weapon given through `weapons` after a picture never got
  its file). `Host::hand_over_assets` is that list read on the
  spot, as before, and is what the command line's pictures use. The window
  (`apps/gamecraft/src/asset_reader.rs`) asks its reader for the list, one job per asset, and
  the reader's threads (`READER_THREADS` = 2, the window's own, joined when the game ends)
  read the files. Nothing below the window has a thread (rule 9).
- **A fixed order, whatever finishes first.** The jobs of one hand-over are a batch. Their
  results are given out together, once the last of them is in, and batch after batch in the
  order asked (`InOrder`): a result that is in before an earlier one waits for it. So the
  renderer goes through the states a window that reads on the spot goes through, only later,
  and never sees a model without the files that came with it. What is drawn is a function of
  how many hand-overs have arrived, never of which read won.
- **A live frame neither reads nor waits** (`Game::poll_assets`). A model whose file is not
  in yet is not drawn yet, and is at a later frame. **A picture on demand waits**
  (`Game::take_assets`, which `view.screenshot` of the window calls), so it never depends on
  how far the reading is; and so does a window's first frame, which opens on the whole
  picture as it did.
- **The model is read on the thread too.** `gamecraft_render::read_model_ahead` reads a
  model from files, plain data in and out, and remembers every file it asked for and what it
  saw of it (the bytes, or no file). The window hands that to the renderer after the files
  (`WorldRenderer::provide_model_ahead`). The build that uploads the model takes the read in
  the place of its own **only when every one of those files is, in what the renderer holds
  then, exactly what the read saw**; otherwise it reads the model itself. It is the same
  function over the same bytes, so the picture is the same with it and without. A read is
  spent by the upload; at most `MAX_MODELS_AHEAD` (256) wait.
- **The images are decoded on the thread too** (2026-12-26). What a build decoded on its
  frame is plain data work: an image's bytes become RGBA8 pixels, a road surface's images
  are baked (averaged down, the wear darkened into them), a terrain layer's images are
  averaged down. So the job that reads a file decodes it when it is an image (a decal's, a
  road marking's, a sheet's, an interface icon's, a road's, a layer's), the job that reads a
  model decodes the model's own images with it, and the job that reads a road's base image
  bakes the road's surface and the one that reads a layer's base image reads the layer's
  images: `gamecraft_render` offers the functions on plain data
  (`decode_image_ahead`, `bake_surface_ahead`, `read_layer_ahead`, the same read and bake
  the build uses) and `makes_of`, which says what a look's entities let a thread make (the
  surfaces their roads show; the layers' images when they may have changed); the window's
  reader runs them (`apps/gamecraft/src/asset_reader.rs`, `Make`). A surface's normal map
  that another job reads is read again for the baking, by a want the host names
  (`Host::asset_want`). The renderer takes each result **by its content**, as a read ahead
  of a model: only while the bytes the making saw are the bytes the renderer holds then
  (`WorldRenderer::provide_decoded_ahead`); otherwise the build decodes, bakes or reads the
  thing itself, by the same functions over the same bytes, so the picture is the same. The
  image files among a model's own files (a `.gltf`'s textures) are decoded with the model,
  not by themselves. A
  hostile file is the same error ahead as on the spot (the decode's size limits hold on the
  thread too; a file whose header cannot be read has no cost to reserve and is left to the
  frame), and a job that panics is done again where it was asked, as ever.
- **One budget for all that waits decoded, wherever it waits** (`DecodeBudget`, 256 MiB,
  shared by the threads and the renderer as an `Arc`): on the thread that decodes, in the
  hand-over on its way, in the window until a frame takes it, in the renderer's store. A
  thread **reserves an image's cost before it decodes it**, from the size in its header (the
  pixels times four, and the bytes); a surface reserves its peak and keeps only what it
  bakes. No room: the image is not decoded ahead, the frame decodes it as it always did, and
  the job is **asked again as room comes free** (`Game::ask_deferred`, a few at a time) —
  but never for a file the view is done with (`WorldRenderer::uploaded_images`, the failed
  uploads too), so no image is decoded twice; a cost dearer than the whole budget is dropped
  at once, since it never has room. A model's images are reserved **together** (the sum
  once, then each its part): all of them or none, so two threads cannot each lose half way
  and decode the same images again. The room comes back when the frame takes the result,
  when the result is dropped, forgotten with its file, or unwound by a job that panicked.
  Nothing decoded is thrown away for something bigger. **A result is let go of at the end of
  the second finished build after it came** (`LET_GO_AFTER_SYNCS`,
  `ImagesAhead::end_of_sync`, called at the end of every live sync), whatever is missing: what
  no build took it did not need — the same image in a second model shares the GPU's texture,
  a model no entity shows is not uploaded — and a later build asks for what it needs through
  the hand-over, as ever. Two builds, not one: the icons of the HUD, a held view and the map
  are drawn *after* a frame's sync and must find what came with that frame's files. And
  "whatever is missing": a file that never comes (a broken reference, a mod) must not keep
  room for good; what a retry then lacks is made on the spot, as before. During a loading's
  steps nothing ages. So in a long game what waits goes back to nought. A surface or a layer
  made on the spot is refused ahead only until its file changes (`ImagesAhead::forget`
  forgets that too). Who gets room first: road surfaces and
  layers (the dearest steps of a loading screen), then the images decals and sheets show,
  then the models' in the order the loading uploads them (`AssetJob::priority`); the
  hand-over is given out in the order asked, whatever order the threads work in. The
  files a surface or a layer is made of are not decoded by themselves (the surface is baked
  and the layer read of them as a whole), unless a decal or a sheet shows the file. A
  result that comes after its frame decoded the image on the spot is dropped when it comes.
  Counted, not timed: `WorldRenderer::image_decodes` says how many images, surfaces and
  layers the builds took from a result ahead and how many they made themselves, how many
  results had no room, and what waits.
- **Not moved:** the mip chains of the textures the build uploads, which VisionCraft draws
  on the GPU inside the upload (out of this card: uploads); the mip chains the processor
  makes for the interface's sprite images (`sprites.rs`: icons, held views), which are
  small; the map sheet, which has its own stepping; and a road surface none of whose files
  is in the hand-over (its wear changed alone), which its build bakes.
- **Should the threads be gone** (none could be started, or one died), the thread that asks
  reads: slower, never wrong or stuck. `Game::frames_that_read_files` counts the frames that
  had to.
- **Counted, not timed** (rule 18): in a walk in which a model comes in, no frame reads a
  file (`frames_that_read_files` is 0) and no build reads a model
  (`WorldRenderer::model_reads`: reads taken from a read ahead, reads a build made); what
  the view was given once everything arrived is what a read on the spot gives, file for
  file and in its order, for any order the reads finish in (a shuffled completion order,
  and threads made to finish last-asked first); the window's last frame is byte for byte
  the frame of a window that waits for every file and reads every model itself; a read
  ahead made from other bytes, or before its file was there, is not used
  (`apps/gamecraft`: `asset_reader`, `tests`, `offscreen`; `gamecraft-render`: `models`).
- **A dressed body's variants are read on the thread too** (2026-12-28). A character whose
  model wears gear is drawn from variants of its body: the body without the nodes the gear
  hides, the body without the triangles of the regions the gear covers, each worn item
  without the triangles the layers over it cover. Until this date a build read the model
  again for each of them, on the frame: a tenth of a second and more a read with a game's
  models, five of them in a cold start. Now **what is hidden and what is cut is a function
  of the files** of the body and its gear (`gamecraft_render::dressed_of`: a gear model's
  file says whether it is worn on the skeleton and what it hides, whoever reads it), so the
  answer does not depend on which gear happens to be resident. The window's reader lists each
  **outfit** once (`makes_of`: the body, what is mounted on it and the worn list decide its
  reads, not an entity's place, scale or distances, so 200 soldiers in one outfit are one)
  and reads its variants in a job of their own (`Make::Variants`), **after the files' jobs,
  whose files say what is hidden**: `read_dressed_ahead` reads the gear for what it
  declares, then the body once without the hidden nodes and each covered item once, and
  cuts each set of regions' triangles from the read (`cut_of`: the same
  `triangle_regions` the build used). The renderer keeps what came by (asset, hidden) with
  its cuts by regions (`VariantsAhead`), takes a read **by its content**, as a model's
  read ahead, and only uploads (`WorldRenderer::provide_variants_ahead`;
  `build_variant`). The room for the variant's meshes is asked of the read once, before the
  uploads. The reads wait in the one budget, counted in bytes once made (a read's cost is
  not known before), are let go of at the end of the second finished build after they came,
  and a file's new version forgets what saw its last. **While a variant is not there** (the
  browser, where the reader has no threads; a read that had no room; one that saw other
  bytes) the build reads it on the frame, as before the date, and keeps that read for the
  cuts that follow of it: the same rule as for a model's read ahead, and the picture is the
  same — never a body through its clothes, never a body missing that was there. In the
  browser the build reads fewer than before the date: one read of the body serves both its
  variants (three reads for a vest over a coat before, two now), in a step of the loading
  that is one upload long (`Upload::Worn`, however long its read is: the plants' slice of
  12 ms does not bound it; 42 to 50 ms for that outfit on a software adapter, counted in
  the renderer's `dressed_ahead`).
  Hostile gear is as before: a name the body has not hides nothing, the root hides all below
  it, two pieces on one node name it once, a gear file that cannot be read leaves the body
  drawn whole and the reason said once. Counted: `WorldRenderer::variant_reads` (reads taken
  from one made ahead, reads a build made itself); the window's `dressed_ahead` opens ten
  dressed characters and reads none on the frame, the renderer's that the pictures are the
  same to the pixel.

- **A page fetches what comes late** (2026-12-23). It loads what its world names, its prefabs'
  included, before its first frame. From then on each frame looks at the world as the native
  window does (`Looks`), asks for every file named for the first time (`apps/gamecraft`,
  `late`), and takes what has arrived, ask by ask in the order asked (`InOrder`): it neither
  fetches nor waits. A file that cannot be had is told once on the console and not asked for
  again; the stand-in stays. **What came late is for the picture alone**: the simulation gets
  no bounds, collision parts or sockets of it, as the moment it arrives depends on the network
  and a run must not (rule 3). A native host measures its pack when it opens; for a page to
  know as much, an export has to write the measurements beside the world *(planned)*.

Not done here: a model with nodes left out or with parts apart is read by its build (the
thread does not know them), except a model with parts of its own, which its preparation reads
once for its room and its upload; the files a page fetches while it runs are read as models by
the frame that uploads them, as it has no thread; and the cells' own files of a project opened
with `near` are still read by the first command that needs the rest.

## Step 2 *(planned)*

- **A client's resident set**: built 2026-12-11, above. Open in it: a budget for what a cell
  costs as it comes in.
- **The browser**: built 2026-12-11, above.
- **A window opening at the world's start**: built 2026-12-16, above. Open in it: a frame
  drawn from the part while the rest is read on a thread, and a page that fetches a
  project's cells.
- **The cells the camera's frustum meets**: built 2026-12-16, above, beside the round and not
  in its place; the footprint of a camera that looks steeply down since 2026-12-21, so that a
  picture from high above no longer needs a radius that reaches what it shows. Open in it:
  turning it on by default in the window, the footprint's plane taken from the ground round
  the view rather than from the whole scene, and a rolled camera.
