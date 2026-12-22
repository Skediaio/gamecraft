# Architecture

The map of GameCraft: what must always hold, which crate does what, what the data is and how it
flows. It changes only when the structure changes. Status of each part: `roadmap.md`.

## Invariants

1. **One way in.** Every change to a world and every step of a game goes through a command of
   the `Session`. The window, the CLI, the control channel and MCP are four doors to the same
   room.
2. **Document, then derived.** The world document holds what was decided (a terrain's recipe, an
   entity's components, a generator's seed). Everything computed from it is a cache.
3. **Edit and play are two states of one session, and both take commands.** Editing changes
   the document, with undo. Playing runs a simulation on a copy of the document, and world
   commands sent meanwhile act on that running world: the game master's hand. Stopping throws
   the copy away, or keeps it as the new document when asked. Playing alone never changes the
   document.
4. **Bit-identical simulation.** Same document, same inputs, same ticks: the same state hash,
   on every platform.
5. **The core is headless.** Layers L0 to L3 have no GPU, no window, no file system, no clock
   and no network. They take data and return data, which is what makes them testable, portable
   to the browser and usable as a server.

## Crates and layers

Dependencies point downwards only (`cargo xtask layers`).

| Layer | Crate | Holds | Depends on outside the workspace |
|---|---|---|---|
| L0 | `gamecraft-math` | `Portable` maths, `Rng`, noise, `StateHasher`, angle helpers; re-exports glam | glam (with `libm`), libm |
| L1 | `gamecraft-world` | `World`, `Terrain`, `HeightField`, `Environment`, `Entity`, `Component`; JSON format; validation | serde, serde_json |
| L2 | `gamecraft-sim` | `Sim`: fixed step, `Input`, character movement, collisions, the spatial index of what a ray or a character can meet, rays, state hash; `physics`: the adapter of the rigid-body library | serde, rapier3d-f64 (behind `src/physics.rs`) |
| L2 | `gamecraft-nav` | the navigation mesh: walkable surfaces voxelised per tile in integers, polygons and their portals, A\* and the funnel over them (`design/navigation.md`) | none |
| L3 | `gamecraft-engine` | `Session`, `CommandSpec`, the commands, undo, edit and play, queries | serde, serde_json, visioncraft-flora (species list) |
| L4 | `gamecraft-render` | the adapter: world in, VisionCraft renderer calls and pictures out | visioncraft-render, visioncraft-flora, visioncraft-core (the particles), gamecraft-engine (the runs), wgpu, glam, png |
| L4 | `gamecraft-automation` | `Host` (session, files, pictures), JSON lines, MCP | serde, serde_json |
| L4 | `gamecraft-gm` | an extension: the game master's mode of the window (the free camera, the picking, the selection, the orders and spawns as commands, the panel's text); only the window depends on it, through its cargo feature `game-master` | none of its own |
| L4 | `gamecraft-net` | many players (`design/networking.md`): quantised replicas read off a running `Sim`, relevancy per client, acknowledged differences within a byte budget, the two packets of the protocol and a loopback link whose latency and loss are data; no socket yet | none |
| L5 | `gamecraft-cli` | the command line; wires the renderer into the host | pollster |
| L5 | `gamecraft` | the window, native and wasm: the game loop, input to input records, cameras | winit, wgpu |

## The world document

A world is one JSON document (`.gamecraft`, format version 1, `gamecraft-world`; its version
is read first, an older document is brought up and a newer one refused: `design/formats.md`):

- **`name`, `seed`.** Generators derive their random streams from the world seed and a label of
  their own, so a world is reproducible from its text.
- **`terrain`.** A square centred on the origin, sampled on a grid, described by its source: a
  flat plane or seeded fractal noise. The height samples are derived (`Terrain::build` gives a
  `HeightField`). The height at a point is interpolated over the same two triangles per cell
  that the renderer draws, so the ground a character stands on is the ground in the picture.
- **`environment`.** Time of day, day of the year, latitude (they give the sun), wind, clouds,
  mist, rain, and the picture's exposure: a compensation in stops on top of the automatic one
  (written only when it is not 0, so older worlds read and hash as before). A world with a
  `date` (and `longitude_deg`, `utc_offset_h`, `time_scale`) has a clock that runs while it
  plays: the simulation writes the time into the running world's environment every tick, and
  `gamecraft-world`'s `sky` gives the sun, the moon and the sidereal time of that moment
  (`design/clock.md`); a world without one is as it was. `wetness` (absent: as wet as it
  rains) is how wet the ground is, which the simulation moves towards the rain every tick
  while the world plays, at `wetting_rate_per_s` and `drying_rate_per_s`, and every tyre
  reads (`design/vehicle-dynamics.md`, *Step 2*). `dark_night` (absent: on where the
  clock runs) says whether the night is dark, which the renderer draws (`design/clock.md`,
  *The night*). `ground_albedo` (absent: the renderer's own choice) is the colour of the ground's
  light bounce into the shade (`design/clock.md`, *The bounce*).
- **`entities`.** Each has a numeric id that is never reused, a name, a position (its base: the
  point it stands on), a rotation about the vertical axis, a scale (one number when it is the
  same on every axis, else one along each of its own axes; `design/journal.md`), and components, at
  most one of each type. Component types today: `shape` (a box, sphere or cylinder to block out
  a world with, optionally solid; or a prism, an outline with holes extruded over a height, a
  building that keeps its footprint: `gamecraft-world`'s `prism` module checks the rings, cuts
  the caps into triangles and gives the surface, and every other crate reads them through
  `Shape::prism_rings`; a prism with a `body` is the hull of its extrusion and one with `base`
  `terrain` has its walls down to the ground under its corners, both read through the shape
  too: `Shape::extrusion`, `Shape::bottoms_on`), `plant` (a species of the plant library, a seed and a growth stage)
  and `character` (a body that an input can move).

Since then: scenario data (zones, objectives, timers, triggers; `design/scenarios.md`), combat
(`design/ballistics.md`) with materials (a `materials` table of the document, a `material`
component, the ground's `material` and what the collider nodes of a model asset are made of:
what a round goes through, stops in or bounces off; `design/ballistics.md`, *Materials*), the
(`design/ballistics.md`) with materials (a `materials` table of the document, a `material`
component, the ground's `material` and what the collider nodes of a model asset are made of:
what a round goes through, stops in or bounces off; `design/ballistics.md`, *Materials*), hit
zones of a character's body and the plates over them (`hit_zones` and `plates` components:
where a round hits, what it costs there and what its armour does, by the round's own
`tissue_depth_m`, and whether it breaks up in a body (`launcher.fragmentation`);
`design/ballistics.md`, *Bodies*), the posture of a character (stance, adjustable height, lean and free
look: state of the simulation, `design/stance.md`), cover in vegetation (the leaves of the
plants along a line of sight as partial occluders, computed in the simulation's `vegetation`
from the mature size, the crown base and the leaf density per kind that the engine's plant
library adapter hands over: derived data, never in the document) and prefabs with overrides and children, which an entity refers to by
`prefab` and a child to its `parent` (`design/journal.md`). Models (`model` components referring to glTF assets of a pack, whose bounding boxes the host
measures and the world carries as derived data, so the simulation can collide without reading a
file), terrain edits (sculpting and painting as an ordered list of recipes over the source),
water (`water` components: an outline, a level and a flow, derived into where it is water, how
deep and how it moves; `design/water.md`), decals (`decal` components: a flat image of the pack on a surface, decoration
the simulation never sees), glows (`glow` components: an emissive quad at the entity's pose, a lit
window that is no model, decoration the simulation never sees), effects (`effect` components: a
standing emitter of particles, smoke from a fire; a material's `effect` says what a hit and wheels
raise; the engine keeps the *runs* while the world plays, outside the document and the state hash,
and a host steps them into particles with VisionCraft's stepper; `design/effects.md`), sheets (the
world's `sheets` table: an image of a pack cut into frames), sprites (`sprite` components: one
frame of a sheet on a quad at the entity's pose, or a flip-book on the clock of the picture) and
tile maps (`tilemap` components: a grid of cells each showing a frame, the entity its frame;
decoration the simulation never sees, drawn by VisionCraft's sprite and tile pass;
`design/sprites.md`), the sides (a `sides` section: how two sides stand to each other, `friend`,
`neutral` or `enemy`, each pair once and a default for the pairs not named; written only when
a pair or another default than `enemy` is set, so every world without it reads and hashes as
before; the simulation reads it through `World::relation`, `side.relation` sets it on the
document and on a running world; `design/ai.md`, *Sides*), attachments (models mounted on a model's named sockets: a tree on the
`model` component, placed through sockets the host measures; `design/attachments.md`; what a
character carries is held relative to the eye in the first person, `design/held-weapon.md`), a
model's node animations played on the renderer by a launcher's shots (`design/animation.md`;
named by convention and fitted to the launcher's numbers, `design/clips.md`; a launcher's
separable parts, held by simulation state and thrown loose as rigid bodies of a small physics
world of their own, `design/clips.md`),
the skins of a glTF file read for both of its readers and a skinned mesh measured in its bind
pose (`design/characters.md`; M6, begun), cables (`cable` components: two ends in their entities' frames and a sag, bent into a curve
by the renderer; `design/cables.md`), what a landing from a fall costs a character with health
(by its impact speed: constants of the simulation, no document field; `design/falls.md`) and
projects of packs layered by id are in
(`design/projects.md`), and worlds played in turns, whose moves are taken back by the session
(`design/turns.md`). Entities have their full orientation since 2026-11-28 (three angles,
`gamecraft_math::Orientation`). Planned: layers, generators (forests, roads, rivers) (M3);
rigid bodies and colliders (M4); scripts (M5).

### Axes and units

Metres, seconds, degrees at the command surface. Y is up, the ground plane is x and z, north is
-Z and east is +X. `rotation_y_deg` turns counter-clockwise seen from above; at 0 an entity
faces north (-Z). `pitch_deg` and `roll_deg` (0 unless given) tilt it after the yaw: a pitch
about its own +X (positive raises the front), then a roll about its own +Z (`decisions.md`,
2026-11-28); `gamecraft_math::Orientation` turns points and gives the quaternion, and what is
not tilted keeps the bits it always had. World positions are `f64`; `f32` appears only in
stored height samples, colours and at the GPU boundary.

## Pipelines

**Edit.** A command arrives as `{command, params}`. The session finds its spec, checks the
parameters against it (types, required keys, allowed values; an unknown key is refused with the
nearest name), runs the handler on the world, validates the result and pushes the previous
world on the undo stack. A failed command leaves the world as it was. A question that needs
the simulation's own perception while nothing plays (`gm.sight`) reads one simulation of the
document, which the session keeps from question to question and lets go at every change of
the document, and `query.cover` reads the shapes and models of the document, gathered once
the same way and let go at every change too, with the document's spatial index: derived
data, never stepped and never hashed.

**Open.** `project.open` reads a folder of packs. Each layer file is read once: a pass finds the
lines by skipping their JSON text, and each line that is a plain entity is deserialised straight
into its typed form; no JSON value is made per entity. A file that is not all plain entities (a
removal, a wrong line) is read again as JSON values, so every refusal keeps its sentence. The
packs are layered by id into slots (string id, pack, layer, file), and the world is assembled
typed, as a `gamecraft_world::Document`: the small JSON of the merged `world.json` fields is read
once and the entities are moved in; `World::from_document` places, checks and validates them as
`from_json` does, putting each entity straight into the world's map of entities. With `near`
the open is in two steps (`design/streaming.md`, *Opening from the cells' files*): the cell
files within the radius are read first, nearest first, and loaded with `Project::load_cells`, a
picture is drawn from that part, and before any other command the rest is read, each file
checked as it is read, and the whole is loaded with `Project::load`. The layering
keeps one index of string ids for all that follows (the parents, the root pack's files), and a
layer split into cells is read through its cells, never copied into one list. The root pack's
files stay as they are: a line is made anew from the world only where the world says more than
the line does, so a project the engine wrote is not normalised when it is opened. The
value-based reader stays as the reader of last resort and as the oracle: the same text read
both ways must give the same world and the same refusals (`design/projects.md`).

**Play.** `sim.start` builds a `Sim` from a copy of the document: derived data first (the height
field), then, in one pass over the entities, the lists the simulation keeps while the world runs
(the characters, with a body each, the entities with health, the zones, the interactables, the
solids) and the spatial index. The world is validated once and hashed once, as its text with the
characters' positions set to zero. Nothing that runs per tick or answers a command searches the
world after that: the state hash, the answers and the window read those lists. `sim.input` stores
an input record for an entity; it stays until replaced. `sim.step` advances whole ticks of 1/60 s: for each character in id order, the
input gives a wanted velocity, gravity and the ground give the vertical motion (a landing from
a fall costs health by its speed, `design/falls.md`), the solid shapes
around it (found through the spatial index) push the body out, and in water it wades: slower by
the depth at its feet, it does not step into water deeper than 1.5 m, and water with a flow
carries it along (a swimmer at the whole flow, a wader by a share of it). A solid model is one
solid per part of its collider: its bounding box, with the `mesh` collider each part of its
own geometry, with the `convex` collider each hull of its mesh (`gamecraft-world`'s
`hull.rs`), met as a tipped box is: by its corners and the triangles between them. A rigid body that moved is a moving solid from one tick to the next, and the
index puts it back in the cells its footprint touches. The answer carries the tick and the
state hash; `sim.state` also counts what the last tick did
(`work`): the pushes the characters' steps needed, and the physics' awake and sleeping bodies,
contact pairs, joints and wheel casts, read from the library's own state after the step
(`design/physics.md`, *Performance and limits*). A world whose view says `turn_based` is
played in turns: it steps a tick only for a move (an input record sent with a control on, a
host's `sim.step {move: true}` for a menu's button, or a turn a script asked for with
`request_turn()`),
the session keeps the simulation as it stood at the end of each of its turns and where the
run started, and `sim.undo` gives an earlier turn back, to the state hash
(`design/turns.md`). `sim.stop` drops
the simulation, or with `keep` makes the running world the document, as one undo step.

**Direct.** A world command that arrives while a simulation runs (`entity.add`,
`environment.set`, `terrain.set`, …) is the same command with the same checks, run on a copy of
the running world. When it succeeds the simulation takes the new world over between two ticks:
bodies are matched to the characters that exist now (a new character gets a body at rest, a
removed one loses it, the others keep their motion), the lists and the solids are made again in
one pass, the index is updated for the entities the change touched, and the static hash is taken
again (the world's text: the cost of a command on a large world). There is no undo for a
command sent to a running world, but a world played in turns takes its moves back
(`sim.undo`, `design/turns.md`). The session's journal records these commands, the inputs
and the steps with their ticks and hashes, so a directed session replays to the same hash
(`docs/design/journal.md`).

**Picture.** `view.render` is a host command: the automation asks its `Pictures` implementation
(the CLI's is `gamecraft-render` on a headless wgpu device) to draw the world of the running
simulation, or else the document. The adapter turns the height field into terrain chunks, each
plant into meshes and textures from VisionCraft's generator, each shape into a mesh (a prism:
its walls and roof, merged per cell and colour near, into the far levels as the other shapes,
except one on the terrain, which follows the ground and is never merged),
and the environment into sun, sky, the moon and the stars of its clock, clouds, mist, wind and
exposure (the automatic exposure, which follows the sun and in a dark night the moon and the
lamps at the eye, and the environment's `exposure` in stops, unless the picture has one of its
own), each attachment at
its socket's full rotation, then reads the frame back and encodes a PNG. A picture taken in a
character's eyes
leaves that character's own body out, by the rule the window follows too
(`gamecraft_automation::hidden_body`): the camera is inside it.

## Determinism

The simulation's promise (rule 3) rests on five habits:

- **Fixed step.** `gamecraft_sim::TICK_HZ` ticks per second; a frame rate never reaches the
  simulation. A window interpolates between ticks for display only.
- **Portable maths.** Addition, multiplication, division and square root are exact IEEE-754 on
  every target. Sines, powers and logarithms are not, so they come from the `libm` crate through
  `gamecraft_math::Portable`, and glam is built with its `libm` feature. The simulation uses
  glam's `f64` types, whose code is scalar on every target; glam's `f32` types use SIMD on some
  targets and stay out of the simulation.
- **Ordered iteration.** Entities are stepped in id order; maps are `BTreeMap`. The spatial
  index (`gamecraft_sim::index`) gathers candidates out of id order, so where order could
  change a result it is restored: the solids around a character are sorted by id before they
  push, and a ray settles equal distances by the lowest id, as the walk in id order did. The
  characters' cells of a tick (`gamecraft_sim::cells`) offer a projectile's substep the
  characters near its segment, sorted by id again, so it hits what a walk over every
  character hit.
- **Seeded randomness.** `gamecraft_math::Rng`, forked per use from the world seed.
- **A hash of everything that moves or decides what moves next.** `Sim::state_hash` covers the
  tick, the static content of the running world, and for every character its position,
  rotation, velocity, grounded flag, input record and held facing, and the state of
  zones, projectiles, health and behaviours when there is any. Tests pin golden hashes; a replay compares
  them.

Proven across targets: `cargo xtask wasm-hash` (and CI) runs the scenarios of
`gamecraft-wasmcheck` natively and compiled to `wasm32-unknown-unknown` in Node, and every hash
is bit-identical: the example world played for 600 ticks with every kind of input (hashed every
60 ticks), the Lantern, Skirmish and Hollow Bell prototypes, the Tumble and Kindle Isle examples
and the Stackfall example played through to the end (every 60
ticks; their final hashes are the golden hashes of the CLI tests), `query.aim` solutions in still air and in
wind, a 4 km noise terrain with layers, paint rules and sculpting (heights in bands of 128 rows,
layer weights, interpolated heights and normals), two `entity.scatter` calls with the
document they leave, and the same boxes scattered on a 20 degree slope, flush, capped and half,
and on flat ground (`scatter-slope`: the three angles of every copy, which go through the maths
crate's own trigonometry), a road that levels the ground under it (rebuilt edit by edit and built
in one go from the saved document, then a character walked for a second in both sessions), the
navigation mesh of a built world (the hash of every tile and five
`nav.path` answers), characters walking that mesh (`gm.order {path: "nav"}`: a squad round
a wall, a wall dropped on a scout's way, a patrol through a gate; every order's answer and the
state hash at every second), characters steering towards what moves on it (`steer-the-mesh`:
two pairs of riflemen closing on each other through a gate, giving way to their mates; the
state hash at every second), and a launcher's sight and zero (`zeroed-shot`: the elevation it is
solved to, as its bits; shots at screens; a zeroed guard's fight, every second), a vault
over a wall and onto a block (`vault-wall`: the press, the event, the hash every ten ticks,
where it lands), and a door and a locked gate swung through the commands with a patrol
through them (`door-patrol`: each swing every ten ticks, the refusals and the events, the
door as `door.inspect` reads it, the patrol's orders and its walk), and doors that close
(`door-close`: one that closes by itself and is held by a character in its sweep, one a patrol
closes behind itself, and a key holder through a locked gate, every ten ticks with the events).
The physics
scene (`physics-600-ticks`) is compared the same way: the
scene of the physics spike, 200 rigid bodies onto a bumpy triangle-mesh ground for 600 ticks,
through the simulation's physics adapter, the state of every dynamic body hashed every 60
ticks, and rigid bodies through the simulation itself (`bodies-600-ticks`: entities a `body`
component makes dynamic, thrown onto a terrain by the world's seed and driven by the body
commands between ticks, the state hash every 60 ticks), and a pile of 1,000 rigid bodies
through the simulation on flat ground for five seconds (`physics-pile`: the state hash every
second, with what that tick did, awake and asleep bodies and contact pairs, in the label
beside it); their native hashes are pinned by the
test of `gamecraft-wasmcheck` and move only when the Rapier version moves. A difference fails with the scenario and its first differing tick or band.
Not covered yet: rendering (pictures may differ between GPUs; they are not part of the state),
threads (the simulation has none), and browsers other than Node's V8 (wasm floating point is
specified exactly, apart from NaN bit patterns, which the simulation never stores).

## The VisionCraft boundary

GameCraft uses two crates of VisionCraft as git dependencies pinned to one release tag:
`visioncraft-render` (the wgpu renderer: meshes, materials, instanced items, terrain chunks,
physical sky, atmosphere, clouds, wind, water, shadows, post-processing) and `visioncraft-flora`
(procedural, deterministic plants). Rule 13 keeps them behind `gamecraft-render` and the
engine's `plants` module, so a VisionCraft API change touches one adapter.

What GameCraft needs and VisionCraft's renderer does not have is built in VisionCraft. Known
gaps today: skeletal animation, camera-relative rendering for very large worlds, streaming of
terrain chunks by distance (GameCraft's adapter keeps only the chunks of the cells round the
viewer since 2026-12-10, `design/streaming.md`, by whole builds; the renderer loads none by
itself), and statistics per level of detail (the renderer counts a frame's
instances and triangles only; the adapter counts what each model drew per level again by the
renderer's rule, `gamecraft-render/src/culling.rs`), and a depth bias per material (the
reversed-Z depth buffer came with VisionCraft v0.2.4, 2026-12-01; the adapter chooses each
camera's near and far planes and lifts roads and decals off their surfaces itself: a decal's
lift is sized by the reversed buffer, eight of its steps at the distance, since 2026-12-07,
where a road keeps a fixed lift sized for the usual 0 to 1 range, more than the reversed buffer
needs: `decisions.md` 2026-11-30, 2026-12-01 and 2026-12-07. With a standard range the
resolution falls with the square of the distance, which kept the near plane of a view through
the eyes at 10 cm and cut a held rifle at a cheek weld; the reversed buffer resolves
`2^-24 x distance` whatever the near plane).
If the shared part grows, the renderer and the plant generator move
to a repository of their own that both projects depend on (`decisions.md`).

## The physics boundary

Rigid bodies are Rapier's: `rapier3d-f64`, pinned exactly (`0.36.1`) in the root `Cargo.toml`,
with its `enhanced-determinism` feature (every transcendental function through `libm`, so the
solver gives the same bits natively and as wasm) and without `parallel`, `simd8` and
`block-solver`. Rule 19 keeps it behind `gamecraft-sim/src/physics.rs`, the one file that names
it, as the renderer stays behind `gamecraft-render`. The adapter speaks the engine's terms: a
body belongs to an entity id (kept in a `BTreeMap`, found with `get`), a pose is metres and a
unit quaternion, a step is a tick (`DT` in four substeps), every number is checked finite
before it enters and every refusal is a `SimError` sentence; a triangle mesh is checked before
the library indexes it, and bodies, triangles and speeds have named caps. The plan is
`design/physics.md`: step 1 (2026-11-28) brought the dependency, the adapter and the oracle;
steps 3 and 4 (2026-11-29) the colliders and the bodies; step 9 (2026-12-06) the limits and
the counts: a world holds at most 8,192 rigid bodies, 4,096 joints and 256 vehicles
(`gamecraft_world::limits`), which the validation of the world refuses, whole and for a
change, naming the entity that tipped the count and the limit. A `body` component makes an entity's
shape, or its model's bounding box, a dynamic body: every tick with a body in the world the
physics steps once after the characters have moved and each body's pose is written into its
entity; while there is one, the terrain and the solid shapes and models are fixed colliders
(the terrain as the library's height field, cut along the engine's own diagonal; a prism as a
fixed triangle mesh, its checked surface; a rigid prism as the hull of its extrusion), and a
world without one has no physics in its tick at all. The state hash covers the bodies from the
library's own state, under their own mark, only when there is one. What a step did is not
state: `physics::Work` counts, from the library's islands and narrow phase after the step, the
awake and the sleeping dynamic bodies, the contact pairs and those that touch, and the joints
(the wheel casts of the tick count themselves in the vehicle step); the simulation adds what
its own tests counted and reports the whole as `work` in `sim.state`. The counts are the same
on every run of the same ticks and are hashed by nothing. A tick costs what is awake: a
sleeping body is neither solved nor written, and the budget of `design/physics.md` (1,000 awake
boxes at 60 ticks a second, headlessly, on the build server) is kept by a margin of two at the
least, with the engine's own bookkeeping of the moving bodies (their moving solids and their
cells in the index) costing more than the solver.

## Extensions: a feature a game turns on

Decided 2026-11-29 (`decisions.md`, 2026-11-30 for the rule): a feature that only some games
need, as Enfusion's are, is an **extension**, and a game that does not turn it on pays nothing
for it. The pattern, with the game master's mode as the first one:

1. **Its own crate**, `crates/gamecraft-<feature>`, at the layer its dependencies put it
   (`gamecraft-gm` is L4: it uses the engine's session, commands and controls, and the
   renderer's camera; that dependency on a crate of its own layer is the one the layer table
   allows, `layers::SAME_LAYER_ALLOWED`). Nothing below the window may depend on it, and no
   crate of its layer either: `cargo xtask layers` refuses both.
2. **A cargo feature of the window app** that compiles it in, on by default
   (`gamecraft`'s `game-master`). With `--no-default-features` the window builds and runs
   without it, and `cargo xtask wasm` checks the page both ways
   (`layers::WASM_APP_FEATURES`). The window's own code stays a thin hook: it routes input to
   the crate while the mode is on, does what the crate answers, and draws what the crate asks
   (`apps/gamecraft/src/game/gm.rs`; `game/no_gm.rs` is the same hooks doing nothing).
3. **A rule of the world document** that turns it on while playing, off by default (the `view`
   rule's `game_master`). A world that says nothing about it shows nothing of the feature: no
   key is bound (the mode's keys are a layer of the controls that the window installs only while
   the rule is on), nothing is drawn, and nothing is computed.

An extension adds no rule of the simulation: everything the game master's mode does is a
command that exists without it (`gm.order`, `prefab.spawn`, `entity.remove_many`,
`sim.release`), so the journal records and replays a person's moves as an agent's. Where such
commands live today (`gm.*` in the engine) stays as it is until a later step of the extensions
design moves them (`roadmap.md`, *Extensions*).

## Structural debt

- Undo keeps whole copies of the world (100 of them); it must keep changes instead before worlds
  grow (M3).
- The renderer adapter rebuilds everything when the world changes. It needs to update only what
  changed before worlds grow (M3).
- Positions reach the renderer as `f32` relative to the world origin. Beyond a few kilometres
  they need to be relative to the camera (M3).
- The static hash is taken of the running world's whole text (FNV-1a over its bytes), so a
  World command on a running world still reads all of it (54 ms on 300 000 entities)
  however little it changed; everything else of the take-over costs what changed
  (`World::changes_since`, `decisions.md` 2026-11-27). An incremental hash is a new hash.
- A removal walks the entities once to find what referred to the removed one (the session and
  the simulation each).
