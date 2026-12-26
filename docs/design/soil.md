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
`{density_kg_m3, repose_deg, cut_resistance_mpa, layer, soft, packed_volume_share, falls,
dust}` (`falls` and `dust`, how it is seen falling, since 2026-12-25: *Falling soil* in
`effects.md`; `soft`
since 2026-12-21: below, *Loose soil under a wheel*; `packed_volume_share` since 2026-12-21:
*The share*, under *Compaction by wheels*). The numbers are the
public tables', rounded: angles of repose as Wikipedia's *Angle of repose* lists them for dry
sand, crushed stone, dry clay, soil and snow; dry bulk densities as Wikipedia's *Bulk density*
gives the range of a mineral soil (1.0 to 1.6 g/cm³) and of one rich in organic matter (below
1.0). The resistance to cutting is a penetrometer reading (the pressure a cone meets, MPa), an
estimate in the range the agricultural literature gives for loose to compacted ground; a
tool's edge meets it as the ground's resistance to being cut (*Tools*).

| Soil | `density_kg_m3` | `repose_deg` | `cut_resistance_mpa` | `layer` | `packed_volume_share` |
|---|---|---|---|---|---|
| `earth` (the soil of ground no other soil names) | 1500 | 35 | 2 | none | 0.8 |
| `topsoil` | 1200 | 40 | 1 | `topsoil` | 0.8 |
| `sand` | 1600 | 34 | 2.5 | `sand` | 0.8 |
| `gravel` | 1700 | 45 | 5 | `gravel` | 0.8 |
| `clay` | 1500 | 32 | 4 | `clay` | 0.8 |
| `snow` | 300 | 38 | 0.3 | `snow` | 0.8 |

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

**Mass is read**: a rigid body's mass is its own plus the mass of its load (since 2026-12-21,
`Physics::weigh`: an additional mass on the body, so a load that comes and goes moves a body's
mass without making its collider again; weighed at every take-over and, for what a tool
fills, every tick), and a vehicle's chassis is its body, so a loaded truck weighs what it
carries. A change that only changed an entity's `load` keeps the body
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

## Loose soil under a wheel

*Decided 2026-12-21 (the brief `loosesoil`, Spoilbank's tyre on fresh spoil): where the soil
layer lies deep enough under a wheel on the ground, the wheel finds the soil's loose
softness, not the surface's own. It is the soft ground of `vehicle-dynamics.md`, *Step 4*,
fed by the soil layer; nothing here is a Spoilbank special.*

**A soil says how soft it is loose.** A `Soil` has a `soft` block with the names and units of
a surface's `soft` (`SoftGround`): the sinkage exponent `n`, the moduli `k_c_pa` and
`k_phi_pa`, the cohesion `cohesion_pa`, the angle of shear `friction_angle_deg`, the
`slip_sinkage_m` and the `recovery_mps`. A world's entry changes the fields it gives
(`soils.<name>.soft`, `soil.define`); a field left out is the engine's soil's own (`earth`'s
for a soil the engine does not know). The block is written only where it says something, so
an old document reads with the defaults and is written as it was. `soil.inspect` with `soft`
true says every soil's; every number is checked as a surface's `soft` is (an error names
`soils.sand.soft.n`). `slip_sinkage_m` (0.03) and `recovery_mps` (0.0005) are the engine's
mud's everywhere, but the snow's (0.001, as the snow road's). The loose states, one source
line per value:

| Soil | Its loose state | `n` | `k_c_pa` | `k_phi_pa` | `cohesion_pa` | `friction_angle_deg` | Source |
|---|---|---|---|---|---|---|---|
| `earth` | a sandy loam at 15 % moisture, the engine's `mud` | 0.7 | 5 270 | 1 515 040 | 1 720 | 29 | Wong 2008, *Theory of Ground Vehicles*, the table of terrain values (sandy loam, 15 %), as `vehicle-dynamics-research.md` 4.4 quotes it: `k_c` 5.27 kN/m^(n+1), `k_φ` 1515.04 kN/m^(n+2), `c` 1.72 kPa |
| `topsoil` | a sandy loam at 23 %, the engine's `ploughed_field` (tilled) | 0.4 | 11 420 | 808 960 | 9 650 | 35 | the same table, sandy loam 23 % (`k_c` 11.42, `k_φ` 808.96, `c` 9.65) |
| `sand` | dry sand, the engine's `sand` | 1.1 | 990 | 1 528 430 | 1 040 | 28 | the same table, dry sand (`k_c` 0.99, `k_φ` 1528.43, `c` 1.04) |
| `gravel` | an estimate: no row of the table is a gravel | 1.1 | 0 | 21 000 000 | 0 | 45 | `n` dry sand's, a granular material's (Wong 2008, the table's dry sand row); `phi` the soil's angle of repose (Wikipedia, *Angle of repose*: crushed stone 45 degrees); `k_c` and `c` 0, nothing holds it together; `k_phi_pa` chosen that Bekker's relation gives the default car's tyre (220 kPa, 0.205 m wide) a sinkage of 1.5 cm, as on a ploughed field |
| `clay` | a clayey soil at 38 % moisture | 0.5 | 13 190 | 692 150 | 4 140 | 13 | the same table, clayey soil 38 % (`k_c` 13.19, `k_φ` 692.15, `c` 4.14) |
| `snow` | fresh snow, unpacked by traffic (the engine's `snow` surface is a snow road) | 1.6 | 4 370 | 196 720 | 1 030 | 19.7 | the same table, its first snow row (`k_c` 4.37, `k_φ` 196.72, `c` 1.03) |

- **Why `earth` is the 15 % row.** The table has no looser state of a soil: its rows of one
  soil differ by moisture. Its drier row (11 %: `n` 0.9, `k_c` 52.53, `k_φ` 1127.97) was
  tried first and let go: in this model the loaded truck of the tests (30 t on six tyres
  0.6 m wide at 300 kPa) sank 22 cm into a metre of it and did not cross it, and Spoilbank
  is a game of driving onto the heap just tipped. On the 15 % row the truck sinks 13 cm and
  crosses; the default car crosses it slowly, as it crosses the `mud` surface (2.7 cm). The
  wetter rows are `deep_mud`'s (22 %) and the clays' part: in a metre of `clay` or of fresh
  `snow` the truck bogs down within its own length, and the car in a metre of `sand`.
- **Clean room.** The values are the public table's, through the research document's own
  transcription; no code, asset or format of a closed engine or game was consulted.

**The depth from which a wheel feels it is a constant, not data of the document.** Loose
soil lies from `SOIL_LOOSE_FADE_M` (0.05 m) to `SOIL_LOOSE_DEPTH_M` (0.3 m): at 5 cm a wheel
crosses it as if it were not there, from 30 cm the loose soil is all it finds, and in between
it counts more the deeper it lies (`loose_share`: a smoothstep, 0 to 1). Why constants: they
are properties of a rut, not of a world. A car tyre's rut on ground it still crosses is two
to five centimetres, a loaded truck's about thirty: a layer no deeper than the rut a wheel
digs there is what the wheel itself packs, and a thicker layer is softer than the firm
ground under it for any rut the wheel can dig. A world that wants its heaps firmer or softer
changes its soils' `soft`, which is the data; the band is the rule. The smoothstep is what
keeps a wheel from being jerked at the edge of a heap: its slope is at most 1.5 per band of
depth, bounded by a test, where a step would change a wheel's ground from one tick to the
next.

**What the wheel finds** (`World::loose_soil_at`, and `soft_stand` in the physics adapter).
A wheel that stands on the terrain (not on an entity's platform) asks the ground under its
contact point. The triangle of the height field under the point shares the loose soil of its
three samples as it shares their heights (`HeightField::triangle_at`), so a heap's flank is
one slope to a wheel and to the ground alike; the depth is the shares times the samples'
`fill_m`, and the soil is the sample that holds the most of it there. The stand the vehicle
model receives has three parts: `ground`, the soil's softness; `own`, the softness of the
surface under it (`None` on firm ground, `mud`'s over the `mud` surface); and the share.
Everything the ground answers the wheel with is the two answers so shared:

- **Sinkage and pressure**: Bekker's closed form (`sinkage`) under the wheel's load for each
  ground; the loose soil's answer by the share over the surface's own (which is 0 on firm
  ground). A wheel sinks no deeper than the loose soil lying there plus what the surface
  under it gives: it does not fall through a 20 cm dressing to a metre-heap's sinkage.
- **The grip the soil leaves** (`soil_friction`, Janosi and Hanamoto's `c + p tan phi`): the
  loose soil's and the surface's own by the share; over firm ground the tyre's own peak is
  what the rest of the ground leaves.
- **The rut's compaction**: the work of the rut (`compaction_n`) in each ground, shared.
- **Slip sinkage and the rut's recovery**: shared.

**Firm ground stays as it is**, cut or not: a wheel over no loose soil, or under 5 cm of
it, gets the surface's own softness by the same code path as before, to the bit (the pins of
`vehicle-soft-ground`, `soil-dig-dump` and the playthroughs did not move).

**Compaction by a pass** is the next section: since 2026-12-21 a wheel packs the loose soil
its rut goes through and the next finds it firmer; before, a second pass sank as much as the
first.

## Compaction by wheels

*Decided 2026-12-21 (the brief `compaction`, Spoilbank's haul road that firms up under its
trucks): a wheel packs the loose soil its rut goes through, the sample lies lower and is
denser with the same mass, and the next wheel finds it firmer. Everything is in the soil
layer, so it is the document's truth, diffs and merges, and a run ends with it in the
document (AGENTS.md rule 6).*

**A sample keeps a packed depth, not a density.** A `SoilSample` has `packed_m`: how thick
the packed soil at its top is, in metres as it lies (never more than `fill_m`), and
`covered_m`: loose soil tipped over that bed since (a `soil.put`, a heap's slump). Both are
written only where they are not 0, so a layer that was never wheeled reads and writes as it
did. Why a depth and not a bulk density per sample: the layer's numbers are depths of one
soil whose density is the soil's own (`Soil::density_kg_m3`), so the volume of a sample is
its depths times the area it owns, its mass is the loose volume plus the packed depth over
the share, and every sum the layer makes (a take, a put, the slump) stays a sum of depths. A
density per sample would make each of those a product and would need a second number to say
how deep the denser part goes, which is the number the wheel's rut asks for.

**The share is the soil's own** (`packed_volume_share`, since 2026-12-21, the brief
`packshare`; before, `SOIL_PACKED_VOLUME_SHARE` was one number for every soil). Loose soil
keeps that share of its volume where a wheel packed it, and the rest is the settlement, so a
packed sample lies lower by a fifth of the depth it lost and is denser by a quarter at 0.8.
A world says it per soil (`soils.<name>.packed_volume_share`, `soil.define`'s parameter of
that name; `soil.inspect`'s `soils` says every soil's): above `SOIL_PACKED_SHARE_MIN` (0.5)
and at most `SOIL_PACKED_SHARE_MAX` (1). A loose soil does not grow where a wheel packs it,
and it keeps more than half its volume: a settlement of at most half. An error names the
field and the value to use (`soils.snow.packed_volume_share` 1.2: use 1). Left out, an
entry keeps the engine soil's own, and a soil the engine does not know keeps the engine's
soils' own, 0.8 (`earth`'s): a world written before the field existed reads, writes and
hashes as it did, and every pinned hash stayed. The built-ins all keep 0.8, each checked
against the public literature as the soil's loose bulk density over the density a vehicle
compacts it to:

| Soils | `packed_volume_share` | Why |
|---|---|---|
| `earth`, `topsoil`, `clay` | 0.8 | a middle estimate for fill under a loaded wheel: a loose earth or spoil heap put down at 70 to 80 percent of its compacted density settles 15 to 25 percent under the first passes of heavy traffic (the earthwork handbooks' compaction of tipped earth by rubber-tyred plant); `earth` so packs to 1875 kg/m³, a compacted fill's density. The same for `clay`: tipped clay lumps under rubber-tyred plant settle in the same band, and nothing in the literature gives one wheel's pass a figure of its own |
| `sand` | 0.8 | a loose dry sand is 1440 to 1600 kg/m³ and a compacted one about 1700 to 1900, a share of 0.84 to 0.94 where a roller finishes it; no source for what one wheel's pass leaves says a figure that clearly contradicts 0.8, and a wheel in loose sand shears and displaces as much as it packs, which the layer counts as settlement |
| `gravel` | 0.8 | an estimate, as its softness is: crushed stone is compacted by vibration and its own weight, not by a tyre |
| `snow` | 0.8 | the compacted snow a vehicle meets is 370 to 560 kg/m³ (Shoop et al. 2010, as the *Review of compressed snow mechanics: Testing methods*, 2021, cites it). The soil's 300 at 0.8 packs to 375, the range's bottom, which is one pass of a light vehicle; the range's middle, 500, is traffic's and a roller's, which would be 0.6. Not clearly wrong, so not moved: a pack whose snow is driven all day says `soils.snow.packed_volume_share` 0.6 |

**The rule** (`compact_soil`, closed form). A wheel's rut reaches `d` below the ground at a
sample whose bed is `P` thick under `C` of cover. The rut goes through the cover first (it is
loose soil as any other), then through the loose soil under the bed, and it packs what it
went through: `c = max(0, d - C - P)`. The cover goes down by `min(c, C)`, the bed grows by
the rest, the sample lies lower by `(1 - share) c`, and its mass is what it was. Nothing new
is asked of the soil's parameters: the sinkage `d` is Bekker's answer the vehicle model
already gives under the wheel's load for the loose ground (*Loose soil under a wheel*), and
the packed depth is where the rut's bottom is under the bed's. A second relation from the
sinkage exponent was not taken: it would say how deep the pressure reaches, which is the
one thing the rut itself shows.

**Passes converge.** Once the note is written the ground lies lower with a bed `share × c`
thick, and a wheel as deep as the first below that ground reaches `d - share × c` of loose
soil: a fifth of the first where it was as deep (0.2 of it for `share` 0.8), a twenty-fifth
on the third, and never past the rut's own depth: the bed of a wheel that sinks `d` is at
most `d` thick, for a rut no deeper than the bed packs nothing. The ground stays above the
firm ground it was tipped on, to the bit, for nothing is packed that was not loose.

**A wheel answers the ground it came onto** (`soft_stand` in the physics adapter). The
share of the loose soil is read when a wheel comes onto a cell of the ground's samples, and
kept while it stays in it; the next wheel to come reads the soil as it is then, the ruts
before it counted as written. For what a wheel packs is its own sinking: set down on loose
soil, it sinks to what Bekker's relation gives under its load and does not rise the moment
its rut is written; the ground gives way under it as its notes are written and it goes down
with it, so a wheel that stands or rolls long enough over one sample ends in a rut as deep
as the bed under it (a pass over a heap packs a little more than the depth its wheels first
sank, a quarter at most, and a car parked on it keeps settling by that). The wheel that
comes after, in a rut that sprang back or over a track whose bed is as thick as its rut,
finds firmer ground: it sinks to the share of what is left, and packs a fifth of what the
first did where its rut is deeper than the bed, nothing where it is not. A thick layer
(a metre) stays all a wheel finds (`loose_m` far over `SOIL_LOOSE_DEPTH_M`), so there the
second pass sinks as deep as the first and packs a fifth; a thin dressing (a tenth or two)
is packed by the first pass and the second reads the share of what is left and hardly sinks.

## Fewer writes

*Decided 2026-12-21: what the wheels pack is written into the soil layer at a named cadence
and only where it moved the ground by a named amount.*

A write is a change of the running world's document: the height field of the tiles over the
samples that moved is rebuilt, the terrain collider is made again whole (*In a running
world*), and the chunks over them are redrawn. Per wheel and per tick that would be a
collider per tick on a haul road. So:

- **A note per sample** (`gamecraft_sim::Compaction`): the deepest a wheel's rut reached
  below the ground at the sample since the layer was written there. A wheel notes the
  samples of the triangle under it (`HeightField::triangle_at`) as the tick ends when it
  sank further than the tick before or rolled at least `ROLLED_M` (0.1 mm, 6 mm/s) in its
  rut: a wheel that stands still adds nothing, and nothing is noted on firm ground or
  outside the terrain.
- **The cadence**: every `COMPACTION_WRITE_EVERY_TICKS` (30, half a second) the notes are
  written, through `Sim::replace_world` as a `soil.take` in play is, and only at a sample
  where its note settles the ground by at least `SOIL_COMPACT_MIN_SETTLE_M` (1 mm): what
  settles less stays noted until more comes over it. Half a second is the pace a picture
  keeps up with (a truck at 10 m/s has gone five metres, a little over a cell, so the chunks
  redrawn per write are those under the last of its track), and a millimetre is a fortieth
  of what a loaded truck's wheels settle in a metre of loose earth on a first pass and less
  than a picture of the ground can tell.
- **The cap**: at most 65 536 samples are noted (a track three samples wide, 200 km long at
  4 m cells). Past it the notes that settle their sample by less than the threshold go
  first, then the least deep; what is written is never touched for room.
- **The notes are state of the running world** (rule 6): in the state hash (behind
  `HASH_MARK_COMPACTION`), read by the next wheel as if they were written
  (`World::loose_soil_under`, `unwritten_m` in `query.soil`), counted in `sim.state`
  (`compaction?`: `pending`, `writes`, `samples`, `settled_m3`; only while a wheel has noted
  or written something, as `wetness` is, so a world without loose soil answers as it always
  did), let go when a command changes the soil layer under them, and all written when a run
  ends (`Sim::into_world`). A write the
  take-over refuses is said in `problems` once.

**Oracles** (`gamecraft-sim`'s `tests/it/compaction.rs`, `gamecraft-world`'s soil tests,
the wasmcheck scene `vehicle-compaction`). One pass of the car over a metre of loose earth
packs the ruts' depth at its track and nothing where no wheel went, and the ground lies
lower; a second pass packs a small part of it (a tenth at most in the test, a fifth in the
scene of `gamecraft-wasmcheck`, whose samples are 2 m apart), the third less again and a
tenth pass less still, with the rut as deep as ever on every pass; the
mass of every sample is what it was to 1e-9 relative and the layer's volume went down by
what was packed; ten passes leave the metre well above the firm ground, and a dressing of
12 cm of sand is packed a little at a time and never more than what lies there; a wheel at
rest adds nothing; two runs agree to the bit and the notes are in the hash; a dig through
compacted soil takes the compacted mass (`soil.take`); a document with a bed and a cover
reads back as it was written and refuses a bed deeper than its fill or a cover over nothing.
A soil that keeps less of its volume packs more per pass than one that keeps more: two
heaps of `earth`, one redefined to 0.6 and one to 0.9, the same car over each: the second
pass goes through two fifths of the depth the first did in the first soil and a tenth in
the second, and packs 0.24 of it against 0.09, more than 1.5 times the mass, while every
sample keeps its mass to 1e-9; a share out of range
or not a number is refused naming `soils.<name>.packed_volume_share` and the value to use;
the field is read back and said by `soil.inspect`, and `query.soil`'s `packed_m` is the
packed depth whatever the share.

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
  firm ground the old ground kept, so the trench closes exactly. The same tiles say where
  the ground moved (`HeightField::moved_from`: the rectangle of the samples that differ, per
  tile), and what is derived from the ground and kept in place follows them, as the water on
  the ground does (`run-water.md`, *The ground moves*). The rebuild always starts from
  the firm ground (`Ground::firm`), never from the final ground: the tiles it does not compute
  again keep the final ground they had, soil and all, and the others get the layer laid over
  the new firm ground, as a tool's tick does (`World::reground_soil`). So the field and the
  firm ground are bit for bit a whole build's after any chain of changes (*One ground*,
  `decisions.md` 2026-12-22; before it, a rebuild under a levelling road kept the soil of the
  other tiles in the firm ground, and the next tick there laid it on twice).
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
  where it had one. Not taken: a different physics near a line nobody sees is a seam. Decided
  against on 2026-12-21 (below): the one collider stays, rebuilt whole, until a profile of a
  long Spoilbank session shows its rebuild among the top costs.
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
- **The picture shows the track** (since 2026-12-21, `gamecraft-render`'s `tracks.rs`). A
  sample of the soil layer with a compacted part (`packed_m` above 0) is drawn as a quad
  half a cell round it, lying 12 mm over the height field: under the ruts of the run
  (`ruts.rs`, 15 mm, the wet troughs a wheel broke open) and over the film of water
  (`runoff.rs`, 4 mm). The quad is black at 0.22 over the ground, the ground's own colour a
  fifth darker whatever the terrain is painted there (pressed soil is darker because it is
  denser, not because it is another colour), and smoother than a terrain layer (roughness 0.7
  against 0.9): a soft sheen that gives back part of the darkening, as pressed dry soil does.
  So a track is a little darker and catches the light, as a wheel track in dry loose soil is,
  where a rut that is wet is the run's own and goes when it springs back. The adapter reads
  the soil layer and nothing else: a track a session kept is the document's and is drawn as
  long as it lies there; the item is made again where the ruts are (a whole build, a change
  of the ground, the end of a change in parts), counted by `WorldRenderer::track_items` and
  `track_samples_drawn`. Seen from above over the heap of `vehicle-compaction` after its ten
  passes, the track is darker than the loose soil beside it by more than 12 levels of 255
  summed over the colours (four a colour; 21 measured), and the same ground with its
  compacted parts unmarked is the same picture away from the track to two levels a colour,
  bar the renderer's noise at single pixels on the heap's slopes (`tests/compacted_track.rs`).
- **A load is drawn** (`gamecraft-render`, since 2026-12-21). What a bucket or a body holds is
  drawn: a mound of the soil over the top face of the carrier's box, a bucket's opening or a
  bed's plate (and a wagon's that `soil.take` filled: any box with a `load`; a blade holds
  nothing, and a load on one is not drawn). The mound is the free heap of the soil's angle of
  repose over that face, its plan the face with the corners cut, as wide as the tool's edge
  where that is shorter (a bucket's cutting edge, a body's tail), grown from the middle of
  the face by the cube root of how full the carrier is: full, the largest heap the face
  holds at that angle, a ridge over a long bed and a pyramid over a square bucket's opening;
  a cube root, so what is drawn is a share of what the face heaps. The dump-body truck's two
  bucketfuls are 0.30 of its 4 m3: a heap 0.67 of the bed's largest, 0.50 m high over its
  plate; the tool-dig bucket's 0.6 m3 is full: a pyramid 0.31 m high. It heaps in the colour
  of the ground the soil wears (`World::soil_wearing`), as the moved ground is painted
  there. What the carrier holds out of sight (a bucket's inside, the soil between a bed's
  walls) is not drawn: the mound says how much is carried, as a heap over a rim does, and it
  never stands steeper than the soil heaps (one of 90 degrees, as dumped, is drawn at 80).
  The mound is derived data: made again at every build of the scene from the document and
  the running state as the host hands it, never stored, and nothing of the simulation reads
  it, so no hash moves with it. Only a carrier with a load pays: one mesh of at most 32
  vertices and 16 triangles (a ridge's 10, a pyramid's 8), one item, and one draw in each
  pass that draws it (forward, depth, a shadow cascade); a load that comes, goes or changes
  is in the scene's key, so it builds the scene again (the streamed scene: the part of its
  cell, or what is whole over the view for a body the simulation moves). Two changes build
  nothing: a body that moves takes its heap with it (`WorldRenderer::move_shapes`), and a load
  that changes with the ground in one sync, as a bucket that digs, has its heap made again
  beside the ground's chunks (`WorldRenderer::reheap`). A load on an entity without a drawn box to heap it on is said in `sync`'s problems.
  Counted by `WorldRenderer::loads_drawn`, `item_count`, `scene_triangles_uploaded` and
  `frame_pass_draws`; the pictures are `tests/load_drawn.rs`'s (`out/load-drawn-*.png`):
  the laden truck and the full bucket against the same worlds without the load, which
  differ inside the carrier's screen box and nowhere else.

A save keeps it (2026-12-21). A checkpoint (`sim.save`, `sim.load`) is the run at its tick and
loses nothing of a dig, a load or a spill under way; a kept document (`sim.stop` with `keep`)
holds the layer, the loads and the ruts as the run left them, and a run started from it reads
the same ground and loses no sand: `design/save.md`, *A site that is saved mid-job*, with the
site that proves it.

## Tools

*Decided 2026-12-21, step 2b.* A **tool** is a component of an entity with a rigid body
(`gamecraft_world::Tool`; `tool.add`, `tool.set`, `tool.remove`): a cutting **edge**, the two
ends of a straight line in the entity's own frame (0.05 to 16 m apart; for a 1 m bucket whose
edge runs along the front of its bottom, `[[-0.5, 0, -0.5], [0.5, 0, -0.5]]`), and what it
does with the ground it meets. A `bucket` keeps what it cuts as its `load`, up to
`capacity_m3` (1 m³ left out, at most 1e4), and lets it go once it tilts past `dump_deg` (100
left out: the angle between its own up and the world's); a `blade` keeps nothing; a `body`
cuts nothing and carries what is dumped over it (*Bodies that carry*, below, since
2026-12-21). Every field has a default, a unit, bounds and an error that names it; a world
holds at most `MAX_TOOLS` (1024) tools. The mechanism is general: any pack's bucket, blade,
ripper, dumper bed or wagon is an edge, a kind and two numbers.

The running world's side is `gamecraft-sim`'s `tools` (`design/physics.md`, *Tools on
bodies*). Each tick, before the physics steps, for every bucket and blade in id order, then
for every body in id order (*Bodies that carry*):

- **Who moves the edge.** While a drive of the chain the body hangs from goes somewhere (an
  actuator with an axis, or with a target further than half a degree or 5 mm from where its
  joint is; a motor), the edge goes the way the drives send it together; else, when the body
  the chain ends at (a machine driving, a falling body) carries the edge along, it goes as
  that body does; else, in a chain drives hold, it stands still. A chain without a drive goes
  as it is carried or as it falls. (An axis alone did not do: a bucket sent with
  `sim.input`'s `targets` cut nothing and jammed its stick in the ground it was not
  cutting.)
- **Cut.** The edge cuts the samples of its *way*, each down to the lowest of: the band from
  where the edge was to where it ends the tick (to where it began, a descending edge pushed
  into each tick's floor and threw the bucket out of its trench), the strip one cell before
  it, the face before the body and the floor under the body, all at the edge's own height
  where the body has no shape. Loose soil on the way goes first, then the firm ground, by
  `soil_lower`. A tool that moves cuts 2 cm (`TOOL_CUT_CLEARANCE_M`) under what is in the
  ground, and only there: an edge scraping the very floor it cut rang on its hinge and swung
  2° past its target; a tool at rest cuts to its edge and its bottom. A tool that stands
  still has the face before its *facing* cut too, within what it can push with, so a bucket's
  box neither rides up the ground its edge has not passed nor chafes against it while it
  stands in it.
- **The floor under the body** is the body's own bottom: for a box, the lowest point of its
  downward faces straight over each sample, less how far the face's corners descend in the
  tick, and a cell beyond the sides of a face that lies near level (the mesh rises from a
  sample to its neighbour, and a tool whose sides stand where the rise begins is wedged into
  its trench). A face standing near upright is met by few samples: at the end of a curl a
  bucket's bottom stands up from its teeth. (The edge's height under the whole footprint cut
  a block as deep as its edge 3.2 m³ for one scoop; the highest of the faces' planes, a
  bucket's curl short by 6°.)
- **The ground pushes back.** What the edge meets is the soil's `cut_resistance_mpa` over
  the edge's length by the depth of its way below the ground (read at the edge and one cell
  beyond the face; loose soil counts for a sixth). What the tool can push with is read from
  the chain of joints it hangs from, kinematically: each actuated joint's torque (force)
  limit over the moment arm (axis share) with which it moves the edge's midpoint along the
  way, together: a drive going somewhere pushes along the way only when its own motion
  is, and one holding its place with all it has. Within it the way is cut. Above it nothing is cut, the
  actuators are told to hold and the tool is **stalled** after a quarter of a second: a bucket
  pushed into rock stalls, one in sand goes through. A way that comes out of the ground is
  not held (since 2026-12-24): steeper than the plane ground breaks along up to its surface
  when pushed, 45° less half its angle of repose, the tool lifts what lies on it. Where the
  machine presses it down all the same, the ground carries it, pushing up only, and its drives
  stay free. Held by
  the depth it stood at, a bucket sunk half a metre in firm earth met 2 MN with 80 kN of
  boom and never came out again. The joint's impulse is not read instead:
  a cutting edge has no contact to read once the ground ahead of it is cut. A chain no drive
  moves along the way (a blade on a body that falls or is carried) is pushed back by the
  resistance, or by what stops it in a tick, whichever is less; a chain its actuators drive is
  not pushed (`design/physics.md`, *Tools on bodies*: the solver's motors take a steady force
  badly).
- **Where the soil goes.** A bucket's cut goes into its `load`: volume, mass (the taken
  ground's) and soil (the most taken, as a take's), kept in the document and hashed. Past its
  capacity, and for a blade, the cut is set down half a cell beyond the farthest the way
  reaches, as a ridge as wide as the way; the next settle stands it at the soil's angle of
  repose, and the volume is conserved. A full bucket digs no more: the face before it is
  left, and what its edge and body still make room for (a curl that goes on, a lift out of
  the trench) is a ridge before it, as a blade's: taken and set down again as the edge
  advances, so the counters run past the layer's own sums by what was taken back.
- **Coarse cells, and the bodies round a tool** (since 2026-12-21). On Spoilbank's 2 m cells a
  sample stands for a 2 by 2 m column, and a 1 m bucket's way took such columns whole: 9 to
  57 m³ in ten ticks, set down as a ridge under its own undercarriage, which was thrown (once
  to 15 km below the ground). So:
  - *A sample's share.* A tool whose largest face is smaller than a cell takes, of a sample
    beside its box, only the face's area over the cell's of what its way asks in a tick;
    under its box the sample is cut whole to the box's floor. Such a tool has no ring of a
    cell round its footprint: no hole the mesh can make fits it. Where the tool is as wide as
    a cell or wider, nothing changes (the 25 cm scenes kept their hashes).
  - *What a tick may take.* On such cells a bucket takes in a tick at most its fill rate (its capacity
    over `TOOL_DUMP_TICKS`, as fast as it lets go) where it has room, and a tenth of its
    capacity as a ridge (`TOOL_FULL_PUSH_SHARE`); a way that asks more is cut by that share
    of its depth. A full bucket whose way goes on into the ground and would push more is
    held: it cannot carry the ridge, and cuts nothing. Its drives are not told to hold, as
    they are against rock: the ground is not what stops it. One that rises out of the ground is cut to
    the tenth and never held in its trench.
  - *Ground kept off other bodies.* A body that stands on its own (a dynamic body with a
    shape no joint holds: a chassis, an undercarriage, a vehicle on its wheels, a crate)
    keeps the samples within a cell of its footprint (the mesh rises from a sample to its
    neighbours). A ridge, a heap a bucket lets go and the slump pass may not raise them
    faster than `TOOL_GROUND_RISE_MPS` (5 cm a second): a ridge that would goes beside the
    edge instead, either side, as a heap at the soil's angle clear of the edge by the
    dump's gap, foot and skirt (`World::soil_pour_heap`, *Bodies that carry*); with no room
    there either nothing is cut and the tool is held. A dump that would is not let go that
    tick: the load stays in the bucket. The slump pass sends nothing onto those samples
    (`settle_soil_keeping_off`); they still give.
  - *The capacity's moment arm* is at least `TOOL_ARM_FLOOR_M` (0.2 m): an edge passing near
    a hinge's axis read a capacity swinging between 0.3 and 180 MN from tick to tick, and was
    almost never held. `tool.inspect` reports the floored capacity.
  - *A tick that sets nothing down* gives the bucket back what it held: before 2026-12-21
    the ground was restored and the load kept what it had taken.

  The `dig-coarse` scene (`gamecraft-wasmcheck`) is the oracle: the tool dig's excavator on
  2 m cells digs a bucket, swings and loads it into the dump body's truck parked beside it,
  and every tick neither the undercarriage nor the truck moves 5 cm across the ground or
  10 cm up or down, no joint travels faster than twice its drive in ten ticks, and the
  layer's cut less its fill is what the bucket and the truck hold. Its bucket meets nothing
  (on cells twice its width its cut is its contact with the ground). Five buckets, as asked,
  are not yet: they wait for an actuator that holds its target under its load (at the second,
  deeper bucket the stick sags 14° in ten ticks, and on a heavier undercarriage five loaded
  swings creep it 8 cm).
- **Dumping.** A bucket tilted past its dump angle puts a thirtieth of its load down each
  tick for half a second, under its opening, as that tick's share of the cone of the whole
  dump at the soil's angle of repose (`World::soil_pour_heap`, *Bodies that carry*, since
  2026-12-21): the heap grows as a cone and stands at its angle; the volume set down is the
  volume carried, to the rounding of the layer (exact, in the tests). A bucket's walls hold
  its load up to its dump angle, and what it carries above them spills as a body's does
  (*Pressing and spilling*, below).
- **The load's mass** is added to the body (`Physics::weigh`), so a boom feels the bucket
  fill: a bucket that takes 0.06 m³ of sand raises the boom's hinge by 2 m × 96 kg × g.
- **The ground follows.** What was set down is settled over the cells round it, and the
  ground a tick moved is rebuilt in place (`World::reground_soil`: bit-identical to a whole
  rebuild), the terrain collider made again, and the water on the ground reads the moved
  ground again in that tick, under the cells over it and no others (`run-water.md`, *The
  ground moves*; since 2026-12-21): a puddle over a cut stands on the floor the bucket made,
  and water over a heap a blade pushes rides up on it.
- **The hash** carries what each tool keeps (how long it stalled, its load) and the soil
  layer, under a mark of its own, only while there is a tool: every pinned hash of a world
  without tools stayed.
- **Nothing is hidden.** `tool.inspect {entity}` and `sim.state`'s `tools` say where the edge
  is, how it moves and tilts, how deep its way lies, what it met and what it could push with,
  whether it is held or stalled, and what the last tick cut, carried, pushed, dumped and
  spilled, and of a bucket or a body what its walls hold and how the load presses
  (*Bodies that carry*); `entity.get` shows the component and the `load` as any other.

**Oracles** (`gamecraft-sim`'s `tests/it/tools.rs`, on sand of 2.5 MPa at cells of 25 cm; a
1 m tray on a slider at 0.2 m/s): sand passes (a 5 cm cut, 125 kN met, under a 500 kN slider)
and rock stalls (15 times its capacity: nothing cut, the tray 9 nm from where it stood after
five seconds); a drive of half the resistance's strength is held too, from its first tick; a
bucket of 0.06 m³ fills in its first tick, keeps exactly that and, full, pushes a ridge
before it while it digs 0.25 m³ more; a tray on teeth of 5 cm moving over sand
cuts a trench 7 cm deep and one at rest 5; a blade pushes a ridge whose samples stand at the sand's angle (no two
neighbours further apart than their distance times the tangent, plus half a percent) with an
apex under half a metre; the ground a blade moved over 240 ticks is what a whole rebuild makes,
sample for sample; a body weighs its load (a boom of 300 kg with a 100 kg bucket reads 4905
N·m at its hinge at rest, and 1884 N·m more once the bucket holds 0.06 m³ of sand: within a
tenth); a bucket tilted past its angle lets 0.3 m³ go at 0.01 m³ a tick and the heap is the
load to a nanocubic metre, a cone at its foot; a bucket that digs, curls and dumps conserves
volume at each of 200 ticks; the hash follows the tools and only them. An actuator sent
with `sim.input`'s `targets` digs as one with an axis does. The excavator of
`gamecraft-wasmcheck`'s `tool-dig` (loose sand of 0.3 MPa, a 1 m bucket of 0.6 m³ on a
boom, a stick and a bucket hinge of 120 kN·m) digs a bucketful in a curl to -90 (the bucket
full at -60, 0.8 m³ of ridge before it), lifts it with the boom alone, swings 90°
and dumps it where it lets go: the layer's cut is its fill and what was carried, the heap
0.2 m and more, and 50 hashes are pinned and compared with wasm.

**Not here yet.** A bucket's load is one soil (a mix's main one, as a take's). Teeth, wear,
a tool's own weight class. A tool's cut is decided by the drives' limits, not by the force
they happen to give this tick (an actuator near its stall is as strong as one at rest). The
ground holds back an edge that is held or that its machine carries in, but not one its own
drives cut with: there the joint's `load` does not show what the edge met. A boom's actuator
that sinks under a load near its limit takes its bucket down with it, and the bucket digs
deeper as it goes (`design/physics.md`, *Tools on bodies*). A stick ordered in under a laden bucket overshoots
its target by up to 25° and, with the boom, swings 7° short on its own: for the actuators'
owner. Cohesion, layers of ground, compaction and water
stay below.

## Bodies that carry

*Decided 2026-12-21, step 2c.* A **body** is the third kind of a `tool` (`kind: body`): the
same component, the same `load`, and it differs from a bucket only in that it cuts nothing.
A bucket and a truck's bed both hold soil up to `capacity_m3` and let it go past `dump_deg`
through their `edge`; the bucket's edge cuts the ground and is the lip of its opening, the
body's edge is its **tail**, the line its load leaves through. A component of its own was not
made: a body is weighed as a bucket is (`Physics::weigh`), written and read by the same
commands (`tool.add`, `tool.set`, `tool.remove`, `tool.inspect`, `sim.state`), and a pack's
dumper bed, wagon or hopper is an edge, a capacity and an angle. The body needs a `shape`: its
box, on the ground's plane, is the footprint soil can land in.

- **Receiving.** When a bucket lets its load go, the point under its opening (the bucket's own
  place on the ground's plane) that lies in a body's footprint whose base is below the bucket
  is a dump into that body: up to its room the volume goes into the body's `load` (the
  bucket's soil, and the mass the bucket's load weighed for that share: what a cubic metre
  weighed in the bucket weighs the same in the body), and what the body cannot hold falls to
  the ground beyond its tail, a disc clear of the tailgate by `TOOL_DUMP_GAP_M` (0.5 m) and of
  the body's footprint. Without a body under it the heap lies under the opening, as before.
  The body's `received_m3`, in `tool.inspect` and `sim.state` only while it took any, is what
  it took in the last tick.
- **Walls.** A bucket's or a body's load lies on its floor between **walls**: `wall_m`, how
  high they stand above the floor (left out: the height at which they hold `capacity_m3`
  level, over the area of the entity's box on the ground's plane: `Tool::wall_height_m`;
  above 0, at most `TOOL_WALL_MAX_M` (20 m); written only where it is set; a blade has none).
  What the walls hold when the load lies level is the **struck** volume (`Tool::struck_m3`:
  with `wall_m` left out, the capacity); what the load carries above them is a **heap**. A
  body's **tail** is the one side without a wall: its `edge`, the line the load leaves
  through. (Since 2026-12-21; before, a body was a plate with a capacity.)
- **Pressing and spilling** (since 2026-12-21, *loadspill*). The load is loose soil in a
  box that tilts and accelerates. In the body's own frame it lies under an effective gravity:
  gravity less the body's horizontal acceleration as the load feels it, over a tenth of a
  second (`TOOL_PRESS_S`: a steady push is read as it is a few ticks later, and one tick's
  jolt, a laden truck whose tyres touch down, lets nothing go), turned into the body's frame. Its share along the floor over its share across
  it is the **slope** the load lies on: the floor's tilt and the lateral acceleration over
  gravity together (`press_of`: a bed on a slope of 33° and a bed braked at 0.66 g read the
  same). A free surface of loose soil holds while that slope is at most the tangent of its
  angle of repose: the standard approximation of a granular heap, a Coulomb material whose
  friction coefficient is tan of its angle of repose (a heap at rest stands at that angle
  because the friction on a plane through the heap holds exactly that slope). Past it the
  soil slides toward the side of the box the slope points to most (`toward_slope`: the
  slope's share along that side's outward normal; the tail, the front, the left or the
  right):
  - over a **wall**, the heap above the struck volume goes: a thirtieth of the surplus a
    tick (`TOOL_SPILL_TICKS`: the surplus in half a second, and a spill once begun goes on at
    the rate it began with), set down beside that wall, clear of it by `TOOL_DUMP_GAP_M`,
    the heap's foot and `TOOL_HEAP_SKIRT_M` (*The heap*). The struck volume stays behind
    the walls: on a slope with a wall downhill, the whole load stays.
  - past the **tail** (no wall), the whole load goes, as a tip does: `load / 60` a tick over
    a second. With the tail uphill or the slope under the repose, the tail holds.
  A bucket's lip holds its load up to its dump angle whatever the press (it digs with its lip
  low); only its heap can spill.
- **Tipping.** The load leaves when the body tilts past `dump_deg` (35 left out: about the
  angle of repose, at which soil slides) **with the tail the low side**: the tail's midpoint
  below the body's base, as a bed hinged at its tail stands once its front rises. Then
  `load / 60` leaves every tick (`TOOL_BODY_DUMP_TICKS`: a full load in a second, and a dump
  once begun goes on at the rate it began with), into a heap beyond the tail (*The heap*).
  Tipped the other way round, the load stays. The hinge and the actuator are hydraulics'
  (`design/physics.md`, *Actuators*): a `Revolute` about the tail with limits `[0, 60]` and an
  actuator, ordered by `sim.input`'s `targets`.
- **The heap** (since 2026-12-21). What leaves a tail, a wall or a bucket's opening falls
  from its height and piles where it lands, as a **cone at the soil's angle of repose**
  (`World::soil_pour_heap`): each tick's share of the load is laid as that share of the cone
  of the whole load, whose foot is `(3 V / (pi tan θ))^(1/3)`, so the heap grows as that
  cone and, once the last share is down, stands at its angle. Its centre is the middle of
  the tail's edge (the wall, the opening), a gap (`TOOL_DUMP_GAP_M`), the foot and
  `TOOL_HEAP_SKIRT_M` (0.5 m) beyond it, on the ground's plane, so none of it lies under the
  body that dropped it: the soil fell, it was not placed. The slump pass runs over the
  heap's disc each tick and stays the one authority on slopes: what the heap meets (a slope,
  a wall of soil, the ground's rise) it relaxes, and a heap of a few cells' foot, whose
  samples stand coarser than the cone, it flattens a little (a 0.2 m³ spill ends half the
  cone's height; 1.2 m³ at 34° stands 0.7 m, a cone of 0.8). Before, a tip laid a strip
  (`TOOL_DUMP_STRIP_M`) as wide as the tail, 0.45 m for 1.2 m³; the heap is one and a half
  times taller and narrower.
- **Weighing.** The body's rigid body weighs its load from the tick it takes it
  (`Physics::weigh`): a truck of 6.8 t with 1.2 m³ of sand (1920 kg) sits more than 2 cm lower
  on its springs and covers less than 0.9 of the empty truck's distance in the same four
  seconds at the same throttle.
- **Order.** The buckets and blades step in id order, then the bodies: what a bucket lets go
  over a body is in the body's load, and in its reading, in the same tick. A world without a
  body steps as it did.
- **Conserved at every tick.** What the bucket let go is what the body took and what fell
  beside it; what the body tipped is what the ground gained. The layer's cut less its fill is
  what is held, in buckets and in bodies, at every tick of the `dump-body` scene.

**Oracles** (`gamecraft-sim`'s `tests/it/dump_body.rs` and `tests/it/load_spill.rs`, loose
sand at cells of 25 cm): a bucket that dumps 0.3 m³ over a body fills it and nothing reaches
the ground (the body's assembly of 800 kg weighs 480 more); beyond its capacity the rest
falls behind the tail, and a dump beside the body stays on the ground; a bed hinged at its
tail and ordered to 50 lets go between 35.0 and 36.5°, at most a sixtieth of its load a
tick, for exactly 60 ticks, and weighs 800 kg again; with the tail the high side the load
stays. Sand of a repose of 30°, four bodies on slopes of 33°: with its tail downhill a body
lets its whole load go over exactly 60 ticks, with its front wall or its side wall downhill
it keeps all of it, and at 28° the tail holds too. A body heaped with 2 m³ over walls of
1 m³ on a slope of 33° toward its front wall keeps the cubic metre and spills the rest over
that wall in exactly 30 ticks, before the body; at 28° nothing moves. A bed on a slider
that accelerates at 1 g (a brake at 1 g): the surplus goes over the front wall (braked from
forward), the whole load leaves through the tail (braked from reverse), the surplus goes over
the left wall (a turn), and at 0.3 g, under tan 34°, nothing moves; the side it presses on
is named while the slope is past the repose and none is named under it. A tipped heap's apex
is at least one and a half times the strip's height and at most the cone's (plus 2 cm), its
sides at the angle (no two neighbours further apart than their distance times the tangent, a
tenth over), beyond the tail and its gap; a bucket's dump lands as a heap too. Volume and
mass are kept at every tick (the load, the layer's fill and the body's weight). The
`dump-body` scene of `gamecraft-wasmcheck`: the tool dig's excavator digs two bucketfuls at
two places and dumps both over a truck's body, which takes them whole; the truck weighs
1920 kg more, drives 20 m off with its load and tips it out behind itself in a heap: the
ground gains what was loaded, the body is empty, the layer balances, and the hashes are
pinned and compared with wasm.

**Not here yet.** A body's load is one soil. The walls are one height all round (a bed with
a tailgate lower than its sides, or none, is not a thing: the tail is open, the other three
sides stand `wall_m`); what they hold is struck level, never heaped toward one side by the
press itself: the heap slides out, it does not shift within the box. A heap of a few cells'
foot is flattened by the slump more than a cone would be. The heap behind a tipped body is
the slump's shape, not the one a moving tailgate would make. A bump (a vertical jolt) does
not spill: only the horizontal acceleration counts. What a body cannot hold of a dump falls
in one heap beyond its tail, not where it overflowed.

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
  the ground does not hold, a soil that is not, a sample past the cap, a soil's softness out
  of range or not a number: an error naming the parameter; `panic_hunt` stays green.
- **A tyre on loose soil** (`gamecraft-sim`'s `tests/it/loose_soil.rs`,
  `gamecraft-engine`'s `tests/it/soft_ground.rs`). A car set down on a metre of loose sand
  sinks, per wheel, to what Bekker's relation gives under its load for the soil's softness
  (between that and the third more its settling digs), on firm grass and over mud alike; a
  dressing of 4 cm is not felt (no sinkage, no rut); 20 cm counts for `loose_share` of it,
  over grass and over mud; the rut of a heap springs back at the rate the soil's entry names;
  a world's entry is what its heap has; two runs agree to the bit. A loaded truck at full
  throttle crosses a road and a metre of loose earth, sunk 13 cm, and bogs down (less than
  its own length in five seconds) in a metre of `clay` or of fresh `snow`; the default car is
  held to a quarter of the road by a metre of `earth` and stopped by a metre of `sand`. The
  wasmcheck scene `vehicle-loose-soil` (the heap made by `soil.put`) pins the same natively
  and in wasm.
- **A body's load.** What a bucket dumps over a body is the body's and what fell beside it;
  what a tipped body lets go is what the ground gained; the layer's cut less its fill is what
  is held, at every tick (`gamecraft-sim`'s `dump_body`, `gamecraft-wasmcheck`'s `dump-body`).
  What spills over a wall is the surplus over the struck volume, and no more, at every tick;
  the body weighs what it holds (`load_spill`).
- **A heap.** A tipped or spilled load's apex is at least one and a half times the strip it
  used to be laid as, at most the cone's of its volume (`(3 V tan²θ / π)^(1/3)`, plus 2 cm),
  and its sides stand at the angle of repose (`load_spill`).

## What is not here yet

- **The terrain collider per tile** (above): tried on 2026-12-20 and decided against on
  2026-12-21, so it is not open. The one collider is rebuilt whole: a bite rebuilds 40,401
  height samples on a 400 m site, which is cheap next to a physics step; a collider per tile
  puts seams under the characters' capsules (a contact pair per tile where there was one) and
  moves 18 pinned scenarios; a collision bit reserved for the characters' terrain would be a
  protocol change for little gain. It is revisited only if a profile of a long Spoilbank
  session shows the collider's rebuild among the top costs.
- **Cohesion.** A cut in clay stands as dug and a heap of wet sand is as loose as dry: a
  soil's `cut_resistance_mpa` is the one number a tool's edge meets.
- **Layers of ground.** Topsoil over clay over rock: a sample of the firm ground is one soil,
  whatever was cut away above it.
- **Compaction and wetting.** A wheel packs the loose soil it goes through (*Compaction by
  wheels*); nothing settles under its own weight or under rain, a soil has the one share for
  every wheel and rut whatever its depth (the literature's is a range, not a number), and a
  soil does not wet (step 3 wets the ground).
- **Water.** Step 3 (`run-water.md`); since 2026-12-21 the water on the ground follows a dig
  or a fill in the tick it lands (*The ground moves* there).
