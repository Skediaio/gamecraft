# Soil: ground that can be moved

*Decided 2026-12-20, step 1 of **Spoilbank** (`roadmap.md`, *Versatile engine*, item 12): a
tool takes a volume of soil out of the terrain, the volume is carried, and it is set down as a
pile that settles to its angle of repose. The mechanism is in the engine in its general form
(AGENTS.md rule 16); nothing here names a bucket, an excavator or a quarry. Hydraulic tools
are step 2, water that runs is step 3.*

A **soil** is a kind of ground: how heavy a cubic metre of it is, at what angle a heap of it
stands, and how hard a blade has to push to cut it. Soils are data of the world, as the
`surfaces` a tyre finds are. The ground a world stands on is its terrain with a **soil layer**:
for the samples a tool moved, how deep the ground was cut and how high loose soil lies on it.
Everything that walks, drives, falls, sees or asks about the ground reads one height field, the
terrain's own with the roads' levelling, the rivers' beds and the soil applied.

## Where the moved soil lives

**A soil layer of the document, not an edit of `terrain.edits`.** The document's `soil` is a
list of the terrain's samples that were moved, in the order of the height field (row by row,
then column), each `{"at": [col, row], "cut_m", "fill_m", "soil"}`: how deep the firm ground
was cut away, how high loose soil lies on it, and which soil the loose soil is. A sample with
neither is not in the list. The height of the ground at a sample is the firm ground plus
`fill_m` minus `cut_m`.

- **Why not a recipe.** A terrain edit is a recipe: the height of a sample follows from the
  source and the edits alone, which is what makes a tile rebuild exact (`gamecraft-world`'s
  `sculpt.rs`). Ground a tool moved is *state*: how deep a cut went depended on the ground at
  that moment, and where a heap came to rest depended on its neighbours. There is no recipe
  to evaluate again per tile; there is a result to keep.
- **Volume is linear in the layer.** The volume of a change is the cell area times the mean of
  the change at each cell's four corners. So the volume taken out of the ground, the volume
  in a load and the volume set down are three sums of the same numbers, and conservation holds
  by construction (the oracles below). The layer's numbers are `f64`, as every number of the
  document; the height field keeps `f32` samples, as it always did.
- **Sparse and ordered.** A world where nothing was moved writes no `soil` and hashes as it
  did. In the pretty format a sample is a few lines of its own, in a fixed order, so two
  changes to different places merge as text and nothing a change does shifts another's lines.
- **How big it may grow.** At most `SOIL_SAMPLES_MAX` (`limits.rs`) samples (262 144: a
  512 m square at 1 m cells), each cut at most `SOIL_CUT_MAX_M` (50 m) and
  each fill at most `SOIL_FILL_MAX_M` (100 m). A change that would pass the cap is refused,
  naming the cap, the count and the nearest thing to do: a game that digs for days fills a
  smaller area or coarser cells. Unlike the ruts, nothing is dropped to make room: ground that
  was moved must not come back.
- **In a project** `soil` is a field of `world.json` and `soils` is a table of it, written only
  where the world has them and merged as any list or table is (a pack's `soil.samples`
  replaces the list below it; a pack's soil adds to the table by name, `design/projects.md`). The terrain's edits have a file of their
  own because a sculpting session appends to them by the hundred; the soil layer grows by a
  command at a time and stays in `world.json` until a map shows that is too coarse.

## Soil types

The world's `soils` is a table by name; the engine knows six, and a world's entry replaces
the engine's field by field (`gamecraft_world::Soil`, `World::soil`). An entry is
`{density_kg_m3, repose_deg, cut_resistance_mpa, layer}`. The numbers are the
public tables', rounded: angles of repose as Wikipedia's *Angle of repose* lists them for dry
sand, crushed stone, dry clay, soil and snow; dry bulk densities as Wikipedia's *Bulk density*
gives the range of a mineral soil (1.0 to 1.6 g/cm³) and of one rich in organic matter (below
1.0). The resistance to cutting is a penetrometer reading (the pressure a cone meets, MPa), an
estimate in the range the agricultural literature gives for loose to compacted ground; nothing
reads it in this step (tools are step 2).

| Soil | `density_kg_m3` | `repose_deg` | `cut_resistance_mpa` | `layer` |
|---|---|---|---|---|
| `earth` (the soil of ground no other soil names) | 1500 | 35 | 2 | none |
| `topsoil` | 1200 | 40 | 1 | `topsoil` |
| `sand` | 1600 | 34 | 2.5 | `sand` |
| `gravel` | 1700 | 45 | 5 | `gravel` |
| `clay` | 1500 | 32 | 4 | `clay` |
| `snow` | 300 | 38 | 0.3 | `snow` |

- **A soil names the terrain layer it wears** (`layer`, a name of `terrain.layers`): the
  direction is the soil's, so a layer's file text and every layer built in code stay as they
  are. **Which soil a sample of the firm ground is**: the soil whose `layer` is the painted
  layer that covers most there (`HeightField::top_layer_at`), the first by name when two name
  the same layer; a layer no soil names is `earth`. A pack whose grass is to dig as topsoil
  writes `"soils": {"topsoil": {"layer": "grass"}}`. A sample with loose soil is its `soil`.
- **A soil the engine does not know** is one the world's table says whole: an entry of a new
  name that leaves one of the three numbers out is refused, naming it. An entry for an engine
  soil may give only the fields it changes. A reference to a name neither knows (a sample's
  `soil`, a load's) is refused by name, as a material is; a `layer` that is not one of the
  terrain's is refused too.
- **What the ground wears.** A sample where soil lies loose wears its soil's `layer`; a
  sample that was cut wears the `layer` of the soil cut there. A soil without a `layer`, or
  one whose `layer` the terrain does not have, changes no weights: the heap is drawn as the
  ground it lies on. The weights are derived (rules, edits, the roads' shoulders, then the
  soil's paint), rebuilt with the tile, never stored.

## The load

A **`load`** is a component of any entity (`gamecraft_world::SoilLoad`): `volume_m3` (above 0,
at most `SOIL_VOLUME_MAX_M3`), `soil` (a soil the world knows) and `mass_kg` (left out: the
soil's density times the volume).
It is what a bucket, a bed or a wagon holds. `soil.take` with `into` adds to the entity's load
(a load that is not there is made) and `soil.put` with `from` takes out of it; a load that
holds nothing is removed. The mass is the soil's bulk density times the volume for a load a
world gives, and *what the taken ground weighed* for a load a command filled: a take reports
what it took soil by soil, the load takes the soil the most was taken of and keeps the mass of
the mix (a mixed load is homogenised to its main soil by volume).

**Mass is read, nothing more, in this step**: a rigid body's mass is its own plus the mass of
its load (`colliders.rs`, as an additional mass, so a load that comes and goes moves a body's
mass without making its collider again), and a vehicle's chassis is its body, so a loaded
truck weighs what it carries. A change that only changed an entity's `load` keeps the body
flying (`Sim::sync_rigids`): loading a wagon on the move does not stop it. A character's
carried mass (`World::carried_mass_kg`) counts a load too, so a barrow one pushes is heavy.

## The commands

| Command | Answers |
|---|---|
| `soil.take {at, radius_m or box_m (+ rotation_deg), volume_m3 or depth_m, into?, falloff? = 0}` | what was taken: `volume_m3`, `mass_kg`, `soil`, `taken: [{soil, volume_m3}]`, `samples`, the carrier's `load` (null without `into`), `tiles_rebuilt`, `tiles_total`, `tiles` (the first 64), `min_height_m`, `max_height_m`, `settling` |
| `soil.put {at, volume_m3, soil or from, spread_m? = 1 or box_m (+ rotation_deg), falloff? = 0}` | the pile: `volume_m3`, `mass_kg`, `soil`, `apex_m` (the highest sample before it settled), `samples`, the `load` it came out of (null without `from`), the tiles rebuilt, the ground's range, `settling` |
| `soil.settle {at?, radius_m?}` | the slump pass over the layer, or a disc of it: `settling`'s numbers at the top level (`passes`, `moves`, `visits`, `at_rest`, `moved_m3`), `samples`, the tiles rebuilt, the ground's range |
| `soil.define {name, density_kg_m3?, repose_deg?, cut_resistance_mpa?, layer?}` | `name`, the soil as it now is (`soil`) and every soil the world knows (`soils`), the tiles rebuilt |
| `soil.forget {name}` | `name`, `forgotten: true`, the tiles rebuilt |
| `soil.inspect {}` (a query) | the layer (`samples`, `cut_m3`, `fill_m3`, `tiles`, the first 64) and `soils`, every soil the world knows with its numbers |
| `query.soil {x, z}` | at a point: `height_m`, `firm_m`, `cut_m`, `fill_m`, `soil` (of the loose soil, null for firm ground), `ground_soil`, and the `repose_deg` and `density_kg_m3` of the soil asked of (the loose one where there is any, else the firm ground's); nulls outside the terrain |

Every World command's `settling` is `{passes, moves, visits, at_rest, moved_m3}`, or null
where there was nothing to settle. `control-protocol.md` has the rows.

**Taking.** The shape is a disc of `radius_m` round `at`, or a box of `box_m` `[x, z]` turned
by `rotation_deg`; a sample is in it by its position. Exactly one of `volume_m3` and `depth_m`
says how much: `depth_m` is the depth at the centre, the same over the whole shape when
`falloff` is 0 (a bucket's flat bottom; the default), easing to nothing at the edge as the
sculpt brushes do when it is not. For a volume the depth follows from it: the volume is the
depth times the sum of the samples' areas (a sample owns a quarter of each cell that meets
in it). Each sample gives its loose soil first, then is cut into the firm ground: `fill_m`
goes down to 0, `cut_m` goes up to `SOIL_CUT_MAX_M`. A volume or depth the ground under the
shape cannot give is refused with what it can give. The shape may hold at most
`SOIL_SAMPLES_MAX` samples that are not in the layer yet.

**Setting down.** The volume is spread over a disc of `spread_m` round `at` (uniformly; the
same `falloff`) and lies there as loose soil of the load's soil, or of `soil` when the command
creates ground (a heap a world starts with). With `from` the volume comes out of the entity's
load, which must hold it. A heap deeper than `SOIL_FILL_MAX_M` at a sample is refused with the
depth it would have: spread it wider or pour less.

**Settling** runs after every take and every put, and alone on demand: see the next section.

## The slump pass

Loose soil flows. After a change the layer is brought to rest by passes over the samples that
hold loose soil and their eight neighbours (`gamecraft-sim`'s `soil.rs`):

1. **Who moves.** A sample with `fill_m` above 0 can give; its eight neighbours can take, in
   the terrain (a heap spreads over ground that was firm, and into a cut beside it). The
   terrain's edge holds it: nothing leaves the terrain. The firm ground never gives: a cut
   stands as it was dug. The surface a pair is compared by is the ground the loose soil lies
   on (the firm ground minus the cut) plus the fill. Cohesion is not modelled in this step; a
   soil's angle of repose is all a heap knows.
2. **When.** Two neighbours stand too far apart when the higher one is more than the distance
   between them times the tangent of its soil's angle of repose above the lower one (a
   diagonal is `sqrt(2)` cells away). The threshold uses the *giving* sample's soil.
3. **How much.** Half of what exceeds: after the move the two stand at exactly the threshold.
   A sample gives to each neighbour that stands too low, and never more in all than half of
   what it holds: when it would, every move is scaled down by the same share. So a column
   poured at a point stays the highest point while it spreads and grows into a cone, and a
   cylinder set down over a disc keeps its flat top and gains sides at the angle (a mesa).
4. **All at once.** Every move of a pass is worked out from the ground as the pass began and
   applied together (a Jacobi pass), so a heap does not lean towards whichever neighbour the
   loop reached first; a mirrored heap settles to its mirror image.
5. **Volume, not height, moves.** A move is a volume: the metres the giving sample loses
   times its area are the metres the receiving one gains times its own. Interior samples own
   the same area, so metres move one to one there; at the terrain's edge a sample owns half or
   a quarter of a cell, and the sum is kept to the bit.
6. **Whose soil a sample is.** The receiving sample's loose soil is the soil the most of it
   is after the pass (what lay there and what came), the first by name on a tie. A mixed heap
   reads as its main soil; the volumes are kept whatever it reads as.
7. **Until it rests.** Passes go on while any move is more than a ten-thousandth of the
   threshold, and stop at `SOIL_SETTLE_PASSES_MAX` passes or `SOIL_SETTLE_WORK_MAX` pair
   visits; then `at_rest` is false and the next `soil.settle` goes on from there. The pass
   works on the bounding box of the loose soil grown by the radius a heap of that volume at
   that angle could reach (so a heap never runs out of its scratch), inside the terrain.

Only `+ - * /` and one `tan` per soil (the diagonal's distance is a constant): the same layer
settles to the same bits natively and as wasm, and the same run twice gives the same layer.
A mirrored pair of heaps settles to its mirror image up to the order two additions are made
in: the pass reads every pair the same way whichever it reaches first. The pass is a
function of the layer, the firm ground and the soils; it is run by the commands, not by the
tick. A world's heap is at
rest when the command that made it answers, so a command's result never depends on when the
next tick comes and the static hash (the world's text) is not written again between ticks. A
later step that wants a heap to creep may run the same pass per tick under a budget; nothing
here would change.

**Why not per tick.** The static hash is taken of the running world's whole text; a layer
that moved every tick would write that text every tick. And a command that reports the pile
it made must make the pile, not promise it.

## In a running world

`soil.*` are World commands (rule 6): while the world plays they change the running world
between two ticks, as `terrain.sculpt` does.

- **The take-over is listed.** The change is a world field and, with `into` or `from`, one
  entity; the terrain, the assets and the entities are otherwise as they were, so the
  simulation brings its lists up to date for that entity only (`Sim::replace_world`). The
  carrier's body stays and weighs its new load (above). A soil the world stopped knowing makes
  the take-over whole, as a material that went does.
- **The height field is rebuilt in the tiles the change touches.** `World::same_ground` and
  `same_roads` say the ground changed when the soil layer changed; `World::rebuild_ground`
  finds the samples that differ between the two layers (one walk over the two ordered lists),
  marks their tiles dirty with the terrain's and the roads', and recomputes those only: the
  terrain's own samples, the levelling, the soil and the weights. `Ground.tiles` says which.
  It goes both ways: an undo (the layer as it was against the ground with it) starts from the
  firm ground the old ground kept, so the trench closes exactly.
- **The firm ground is kept** beside the final one (`Ground::firm`) while the world has a
  layer: the slump pass reads it, the painted soil is found on it, and a road's retaining
  walls are the step between the terrain's own ground and the levelled one, as they were (a
  heap on a shoulder is not a wall).
- **The navigation mesh** marks the tiles over the changed samples (grown by a cell) dirty,
  as it does for a road that started or stopped levelling the ground (`nav_cmds.rs`).
- **The terrain collider is made again whole.** A height field's samples cannot be changed
  once the library has it (rapier 0.36.1, pinned), so `Sim::sync_terrain` remakes the one
  collider from the new field, as it does for a sculpt edit in play. It costs what the field
  is big: 40,401 samples for a 400 m site at 2 m cells for a bite of five samples
  (`it/soil_collider.rs`), and only while the world holds a rigid body. A collider per tile
  was tried on 2026-12-20 (the follow-up's report, `soilchunks-report.md`, has the patch): one
  compound of the tiles' height fields gets no contact with a cuboid at all in the library's
  narrow phase; one collider per tile of 32 cells lets rigid bodies roll, slide and rest
  across the borders as over one field (a ball within 2e-14 m of the one field's path, the
  test car's readings identical, a crate asleep at the bottom of a dig made in place), but a
  character standing across a border is pushed differently, 0.08 m and 0.24 m from where it
  stopped before in two tests of `it/bodies.rs` (it has a contact pair per tile then, where
  it had one), and 18 of the 103 pinned scenario tests of `gamecraft-wasmcheck` move with it,
  with its test of resuming a long session: a body on a border has a contact pair per tile,
  where it had one. Not taken: a different physics near a line nobody sees is a seam. It stays open below, with what would settle it: a terrain for the
  characters' capsules apart from the tiles (a collision bit of its own), or a library that
  fixes internal edges across shapes.
- **The picture is redrawn per chunk** (`gamecraft-render`, since 2026-12-20). The scene's
  key holds the soil layer, so a change is never missed. A change of the soil layer alone,
  under the same terrain, is drawn by replacing what moved: `DirtyGround` finds the samples
  the two layers differ in (every moved sample of either layer when the soils table changed,
  for a soil's look follows from it), and marks the terrain chunks over them with a
  one-sample ring round each, for the normals and the seams; those chunks are built again and
  replaced in place (`vc::Renderer::replace_terrain_chunk`), with the road chunks, their
  walls and markings over the same chunks, and the apron when a chunk on the terrain's border
  is among them. Everything else stays: the entities, the plants, the walls, the markings of
  the chunks that did not move, the scene's box. A prism whose walls stand on the ground
  (`shape.base` `terrain`) reads the ground under its corners, so the prisms on the ground
  whose footprint's box meets the changed samples and their ring have the meshes of their
  items made again over the new ground, from the entities each item merged, and replaced
  where they stand (since 2026-12-21). A prism on its base reads no ground and keeps its
  mesh, and so does one whose footprint the change did not reach, whichever chunk it lies
  in. Any other change of the terrain's recipe builds the scene whole, as before. The
  streamed scene does the same with the chunks its resident cells keep, and the prisms of
  those cells. What it is counted by: `WorldRenderer::terrain_chunk_uploads`,
  `scene_triangles_uploaded` and `ground_rebuild_count`. On Spoilbank's site a whole build is
  17 terrain chunks and 89,600 triangles; a bite is 1 chunk and 8,192 triangles, a pit where
  four chunks meet under a road 4 chunks and 34,075, a bite 3 m from the corner of a building
  on the ground 1 chunk and the building's 10 and nothing more; a second sync of the same
  document uploads nothing. The dug picture is a whole rebuild's within two levels a channel
  (`tests/soil_chunks.rs`), and the one beside the building is a whole rebuild's to the
  pixel (`tests/prism_dig.rs`).

## Oracles

- **Conservation.** A take's `volume_m3` is the volume the layer lost; the load's is the same
  number; a put's is what the layer gained. Checked on the layer's own sums (to 1e-9
  relative) and on the `f32` height field (the volume between the firm and the final ground,
  within `SOIL_VOLUME_TOLERANCE`: the samples touched times the cell area times the field's
  resolution at that height).
- **Repose.** After settling, no two neighbours among the samples with loose soil stand further
  apart than their distance times the tangent of the giving soil's angle, plus a tolerance of
  half a percent (the pass stops a ten-thousandth short of the threshold, and the field keeps
  `f32`). A heap poured at a point on flat ground is a cone: its apex is at most the closed
  form `h = (3 V tan²θ / π)^(1/3)` (a stable heap holds at least the cone's volume below its
  apex) and within `2.5` cells of it.
- **Round trip.** The changed ground and a carried load written and read give the same world;
  the ground rebuilt change by change and built in one go from the saved document is the same
  bits; a crate dropped on a heap and one into a trench come to rest alike from the edited
  session and from the saved document (`gamecraft-wasmcheck`'s `soil-dig-dump`, its hashes pinned
  natively and compared with wasm by `cargo xtask wasm-hash`).
- **Hostile input.** A point that is not a number, a radius of 0 or of a kilometre, a volume
  the ground does not hold, a soil that is not, a sample past the cap: an error naming the
  parameter; `panic_hunt` stays green.

## What is not here yet

- **The terrain collider per tile** (above): tried and not taken on 2026-12-20, for
  characters are pushed differently across a tile's border and the pinned hashes move. What
  would settle it: a terrain for the capsules apart from the tiles, or internal edges fixed
  across shapes in the library.
- **Cohesion.** A cut in clay stands as dug and a heap of wet sand is as loose as dry. A
  soil's `cut_resistance_mpa` is data for the tools of step 2; nothing reads it.
- **Layers of ground.** Topsoil over clay over rock: a sample of the firm ground is one soil,
  whatever was cut away above it.
- **Compaction and wetting.** Soil that was dug is loose (the heap's bulk density is the
  soil's); nothing settles under its own weight, rain or a wheel, and the `surfaces` a tyre
  finds do not follow a heap (step 3 wets the ground).
- **Water.** Step 3.
