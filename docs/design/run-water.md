# Water that runs

Where water goes that is put on the ground: by a source, by the rain or by a command. It runs
downhill over the height field, gathers in puddles and ponds, soaks into the ground and dries,
and wets the ground, which changes what a tyre finds there (`surfaces`) and how soft ground
gives way, and it follows the ground a dig moves (*The ground moves*). Status: built
2026-12-20 (roadmap item 12, Spoilbank, step 3); the moved ground read again in place since
2026-12-21; the flow over every face, both ways, since 2026-12-21. Decisions in
`decisions.md` (*Water that runs is a layer of cells over the height field, stepped as storage
cells*, *Rain ponds where the ground cannot take it, and a running world's document keeps no
puddle*, *The water on the ground runs downhill in every direction*).

It is not the water of `water.md`: that is a surface at a level, placed by hand over an
outline or along a course, and it never moves. This is the water nobody placed. The two meet
where a puddle runs into a lake (*Lakes, rivers and the sea*).

## The recipe

A **source** is an entity with a `runoff_source` component. Water comes out of it onto the
ground under the entity, wherever the entity stands (a spring at the foot of a face, a pipe, a
tank that leaks as it drives).

```json
{"type": "runoff_source", "rate_m3_per_s": 20.0}
```

- `rate_m3_per_s`: how much water comes out, cubic metres a second, above 0 and at most
  [`RUNOFF_SOURCE_RATE_MAX_M3_PER_S`]. A fire hose gives 0.05, a tank truck emptying 1, a burst
  main 5.

The layer's own numbers are a section of the document, written only where the world sets them:

```json
"runoff": {
  "cell_m": 4,
  "rain_m_per_s": 0.00002,
  "evaporation_mps": 0.00005,
  "soil_store_m": 0.002,
  "cells": [{"cell": [12, -3], "depth_m": 0.05, "wetness": 0.8}]
}
```

- `cell_m`: the side of a cell of the layer, metres, [`RUNOFF_CELL_MIN_M`] to
  [`RUNOFF_CELL_MAX_M`]. Default 4 ([`RUNOFF_CELL_DEFAULT_M`]).
- `rain_m_per_s`: how deep the rain falls per second at `rain` 1, metres. Default
  [`RAIN_M_PER_S_DEFAULT`] (7.2 cm an hour: a heavy shower). `rain` 0.2 is a fifth of it.
- `evaporation_mps`: how fast standing water dries into the air, metres a second, while it does
  not rain. Default [`EVAPORATION_MPS_DEFAULT`]: a puddle 5 cm deep is gone in seventeen
  minutes. The engine's clock is the game's, not the weather's: real evaporation is millimetres
  a day.
- `soil_store_m`: how much water, in metres of depth, the ground under a cell takes before it
  is soaked. Default [`SOIL_STORE_M_DEFAULT`] (2 mm: the top of the soil, on the game's
  clock: a loam is soaked by a puddle in two minutes, mud in seven).
- `cells`: the water standing on the ground and how soaked it is, as a run leaves it when
  `sim.stop` keeps the result, or as `water.pour` writes it on a document. A running world's
  document keeps none (*What the document keeps*).

`runoff.set {cell_m?, rain_m_per_s?, evaporation_mps?, soil_store_m?}` sets the numbers,
`water.pour {at, volume_m3}` puts a volume on the ground at a point, `water.source {at,
rate_m3_per_s, name?}` places a source, and `query.water_depth {points}` asks what stands
there (*Asking*). `entity.add` and `entity.set_component` take the component as given; a
source stops with `entity.remove` or `entity.remove_component {type: "runoff_source"}`.

How wet a cell makes the ground of a material is in the world's `surfaces` table, with the
grip (`surface.set`): `soak_mps`, how fast the material takes water once soaked, and
`manning_n`, its roughness to a sheet of water (*Grip and footing*).

## The model

A **height field of cells**: the ground is a raster of square cells, [`RUNOFF_CELL_DEFAULT_M`]
to a side, counted from the origin as the ruts' cells are (`deformation.md`'s rule:
`floor(x / cell_m)`), over the terrain's square and nowhere else. A cell holds a volume of
water standing on the ground at its centre, and a wetness: how full the store of the soil under
it is. Water moves between neighbours because the **water surface** (ground plus water) of one
cell is higher than its neighbour's. Over the face between two cells the water goes from the
higher surface to the lower, whichever side of the face it is on, so water runs downhill in
every direction and a world turned or mirrored gives the same water.

Three families of model were considered, all from the public literature:

- **The shallow-water equations** (Saint-Venant 1871; Barré de Saint-Venant, *Théorie du
  mouvement non permanent des eaux*, 1871): depth and a two-dimensional velocity per cell.
  They give waves, and they need a velocity state, a CFL time step and a scheme that copes with
  wet and dry cells. A game needs none of that here: a puddle has no waves worth a state, and
  the water that runs over a quarry is thin and slow.
- **Virtual pipes** (Šťava, Beneš, Brisbin and Křivánek, *Interactive Terrain Modeling Using
  Hydraulic Erosion*, SCA 2008): cells are vessels joined by pipes, and each pipe carries a flux
  that changes with the head difference and keeps its momentum from step to step. The flux is a
  second state per pipe, doubled in each direction, and its momentum needs a relaxation factor
  the scene sets.
- **Storage cells** (Bates and De Roo, *A simple raster-based model for flood inundation
  simulation*, Journal of Hydrology 236, 2000): the diffusive-wave form of the shallow-water
  equations. A cell holds a depth only; the flow to a neighbour follows from the difference of
  the two water surfaces through a uniform-flow law, with no flux state. Horritt and Bates
  (*Effects of spatial resolution on a raster based model of flood flow*, Journal of Hydrology
  253, 2001) let no cell give more than half of what would level it with its neighbour, which
  makes the scheme stable at any step.

The storage cells are the choice. The state is one volume per cell, the flux is a function of
the state alone (so a replay that ends on the same cells ends on the same hash, whatever road
it took), every transfer is computed once and taken from one cell and given to the other (so
water is conserved by construction), and the half-that-levels limit makes it unconditionally
stable without a CFL step. What is lost is inertia: a puddle settles rather than slops, which
is what standing water on a quarry floor does.

The uniform-flow law is Manning's (Manning, *On the flow of water in open channels and pipes*,
1891), as the storage-cell model uses it: a sheet `h` deep on a slope `S` runs at
`(1/n) h^(5/3) sqrt(S)` per metre of width, with `n` the roughness. This engine takes
`h^(3/2)` for `h^(5/3)`: a power is not exact where `sqrt` is, and the last bits of a
transcendental power differ by platform (`architecture.md`, *Determinism*). The two agree at
[`MANNING_REFERENCE_M`], 5 cm, and differ by `(5 cm / h)^(1/6)` elsewhere: at a millimetre the
sheet runs twice as fast as Manning says, at half a metre half as fast. Within the roughness,
which is data, that is the same law at another depth scale.

## The step

The layer steps every [`RUNOFF_STEP_TICKS`] ticks (20 times a second), in one pass, in this
order:

1. **Sources.** Every entity with a `runoff_source`, in id order, gives `rate_m3_per_s` times
   the step to the cell under its position. A source over a lake, a river or off the terrain
   gives to the lake or to nothing (*Lakes, rivers and the sea*).
2. **Rain.** *Rain.*
3. **Flow.** Over every face between two neighbouring cells, from the state as it stands at
   the start of the step: the water goes from the higher water surface to the lower, whichever
   side of the face it is on, and no cell gives more than it holds. Every transfer is found
   before any is made, so nothing a cell receives in the step is given on in that step.
4. **Soak and dry.** Every cell, in the same order: the ground under standing water takes some,
   the store keeps it or it drains; standing water and soaked ground dry.
5. Cells left with neither water nor wetness leave the layer.

All of it is `f64` with `+`, `-`, `*`, `/` and `sqrt`, and nothing else.

**The flow.** A cell `A` with `volume_A` of water over ground `ground_A`, and its neighbour
`B` over one of its four faces, held by the layer or not:

- `depth_A = volume_A / area`, `head_A = ground_A + depth_A`. For `B` held by the layer the
  same; for `B` on the terrain and dry `head_B = ground_B`; for `B` off the terrain or under a
  water, `head_B = ground_A - LIP_DROP_M` (the edge is a drop a metre deep the water runs
  over, with no ground of its own: as down a steep bank, not over a level lip).
- **The higher surface gives**, whichever side of the face it is on: `A` when `head_A` is above
  `head_B`, `B` when `head_B` is above `head_A`, and neither when they are equal. Water whose
  way downhill lies west or north runs as it does east and south, and the same world turned or
  mirrored gives the same water. (Until 2026-12-21 a cell gave to its east and to its south
  neighbour only, from its own surface only: water behind a wall that lay west or north of it
  never moved, and a pit shaped like an L never levelled. *decisions.md*, 2026-12-21.)
- Nothing flows when the giver is less deep than [`FILM_M`] (a film 2 mm deep is held by the
  ground and only soaks or dries), or when the ground under it has a roughness that is not
  above 0.
- Otherwise `Q = cell_m * C * h * sqrt(h * d / cell_m)` cubic metres a second, with `d` the
  higher surface less the lower, `h` the mean of the two depths, `C = CHEZY_PER_MANNING /
  manning_n` of the ground under the giver (`CHEZY_PER_MANNING` is `MANNING_REFERENCE_M^(1/6)`,
  0.607 0: Chézy's coefficient of a sheet 5 cm deep of Manning's `n`, as `C = h^(1/6) / n`),
  and over the step `V = Q * dt`, never more than half of what would level the two
  (`d / 2 * area`).
- **No cell gives more than it holds.** What a cell would give over its faces is added up;
  where that is more than `volume_A`, each face carries its share of `volume_A`, alike. A
  puddle on a post splits its water four ways and a deep one by a drop does not pour the same
  water into the drop and over its other sides.
- **Every transfer is found before any is made**, from the state at the start of the step. So
  nothing a cell receives in the step is given on in that step (water moves at most one cell a
  step), and the order the cells are gone through changes no number: each transfer depends on
  the state at the start of the step alone. The cells are gone through in the order of their
  index and the faces of a cell from west round by east and north to south, so every sum is
  made in one order on every run. A face between two held cells is looked at once, by the cell
  with the lower index; a face to ground the layer holds no cell of, by the cell beside it.
- The giver loses `V`. `B` gains it: a cell the layer did not hold is made on the ground found
  for it, unless the layer is at its cap, when that face carries nothing; or, off the terrain
  or under a water, it is **spilled**: the ledger counts it and the water is gone.

**Soak and dry.** The ground under a cell takes water at the rate `K_s * (1 + (1 - wetness))`,
`K_s` the material's `soak_mps` (0.000015 m/s a loam, on the game's clock: 0.0001 sand and
gravel, 0.000005 mud, nothing asphalt): a dry soil sucks, a soaked one only conducts (Green and Ampt,
*Studies on soil physics, 1: The flow of air and water through soils*, Journal of Agricultural
Science 4, 1911, have the rate fall as the ground wets; Horton, *An approach toward a physical
interpretation of infiltration-capacity*, 1940, has it tend to a final value). Of what it takes, the
store keeps up to `soil_store_m * area * (1 - wetness)`, which raises the wetness; the rest
**percolates** away and is gone. Asphalt, concrete and ice take nothing (`soak_mps` 0). While
it does not rain, standing water **evaporates** at `evaporation_mps * area * dt`, and a cell's
wetness dries towards the rain's own wetness at the environment's `drying_rate_per_s`, as the
whole ground's does (`vehicle-dynamics.md`, *Step 2*); what leaves the store is counted as
evaporated.

**The ledger.** The layer counts, in cubic metres: `in_m3` all it was given (sources, pours,
rain), `soaked_m3` what went into the ground, `percolated_m3`, `evaporated_m3` and
`spilled_m3` what left, and `refused_m3` what a source or the rain offered past the cap and it
did not take. At any tick:

```
in_m3 = on_grid_m3 + in_soil_m3 + percolated_m3 + evaporated_m3 + spilled_m3
```

with `on_grid_m3` the sum of the cells' volumes and `in_soil_m3` the sum of
`wetness * soil_store_m * area`, to within the rounding of the sums (`tests`: one part in
10^9). The ledger is not hashed: it is the past, and two runs that end on the same water are the
same state.

## The ground moves

A cell keeps the ground under its centre (`ground_m`) and what that ground's material does to
water (`soak_mps`, `manning_n`), read when the cell was made; the flow compares the cells'
grounds without reading the height field again. Ground that moves must be read again, and is,
on the tick the change lands, before the layer's next step:

- **All of it** on a whole take-over; when the terrain, the painted layers, the surfaces or
  the waters changed (a respaved ground, a `water` that came, moved or left); and when the
  cells are re-gridded (`runoff.set`).
- **The moved ground alone** when ground is all that moved: a command that moves it while the
  world plays (`soil.take`, `soil.put`, `soil.settle`), and a tool's tick (its cut, what a
  bucket sets down, the ridge a blade pushes, the slump: all change the soil layer, and the
  ground is rebuilt in place once a tick). `gamecraft-world` names where it moved
  ([`HeightField::moved_from`]): for each tile computed again ([`Ground::tiles`]) the bounding
  rectangle of the samples whose height or weights differ between the field before and the
  one after, grown by one cell, for a sample carries the four facets round it. The layer
  ([`Runoff::ground_moved`]) looks its cells up by their index over those rectangles and
  reads only those: the work is the cells over the moved ground, not the cells the layer
  holds (a rectangle over more cells than the layer holds is gone through in the layer's own
  order instead). Such a rectangle never misses a cell whose ground is another; round one
  sample it may name three cells more than changed (the other half of a facet's square).
  [`Runoff::ground_rereads`] counts every cell read again since the layer was made: the
  proof, in the tests, that a dig reads the cells it moved and no other.

What a cell reads again it keeps: its water stays, as deep as it was, and stands on the ground
as it is now. Water over a hollow just dug is a metre lower and runs on from there; water
over a hollow just filled rides up on the fill and, standing above the ground round it, runs
off to the neighbours: moved, never buried and never spilt. Spilt is only a cell that left
the terrain or came under a water, as on a take-over.

## The grid and its caps

- **Cells:** at most [`RUNOFF_CELLS_MAX`] (32 768: a square of 724 m at 4 m, 1.4 km at 8 m).
  Past it a new cell is refused: a source's or the rain's water is counted in `refused_m3` and
  not given. A cell that dries whole makes room again. The cap is the bound on the work: a step
  is at most `RUNOFF_CELLS_MAX` cells, each with its four faces looked at (a face between two
  held cells once), a soak and a dry, with lists kept from step to step, so a step allocates
  nothing.
- **A full layer makes room for water that is placed** (since 2026-12-27; `RUNOFF_DRAWN_M`,
  `RUNOFF_GIVE_WAY_MAX`). When the layer is full and a cell is needed by a pour, a source or
  the document's cells at a take-over, the cell that holds the least water under the drawn depth
  gives way (ties to the lower index): its water, and what its soil held, count as `evaporated_m3`,
  and the ledger closes. At most `RUNOFF_GIVE_WAY_MAX` (256) cells give way in a step, never the
  cell a source stands on nor one the step gave to, and the candidates are found in one pass over
  the cells a step. The flow makes room the same way for a cell it makes out of water that holds
  the drawn depth or more, and only for a cell that receives the drawn depth or more: a puddle
  spreading shows where it goes, a film smearing into its neighbours by micrometres does not
  push a film out. The rain's visits, and the flow out of a cell under the drawn depth, are
  refused as before: films do not push out films. A cell that gives way receives nothing in
  the step it leaves, and nothing that decides which cell gives way outlives the call that
  decides. Where nothing under the drawn depth is left a pour is an error that says so. The
  number is the world's, and the renderer takes it from there: the simulation may not depend
  on the renderer.
- **The rain:** at most [`RAIN_VISITS_PER_STEP`] cells a step (*Rain*, *The sheet*).
- **The sheet:** at most [`SHEET_CELLS_MAX`] cells, over a map with more cells than the layer
  may hold (*The sheet*).
- **Sources:** entities, so at most `MAX_ENTITIES`, each one lookup a step.
- **The cell size:** data, 1 to 64 m. The work grows with the square of the resolution, and a
  pack chooses it: 4 m for a site, 8 for a valley. The cells of a document that are kept are
  re-gridded when `runoff.set` changes the size, each into the cell that holds its centre; a
  running layer the same way.

The layer exists only where there is a terrain; a world without one has no runoff, and a pour
is refused.

## Rain

The rain is the environment's `rain` (0 to 1) and it does what it always did: the ground's
wetness follows it over time, and a tyre's grip reads that (`vehicle-dynamics.md`, *Step 2*).
Every world made before this layer behaves as it did, to the bit: the rain makes no puddle until
the ground cannot take it.

**The ground cannot take the rain** when the rain falls faster than the ground under it takes
water, `rain * rain_m_per_s > soak_mps * (1 + (1 - ground_wetness))`: Horton's infiltration
excess. Sand takes any shower; asphalt takes none, so any rain at all ponds on a road; loam
takes a shower once it is wet. On a cell where it holds, the rain ponds: the cell enters the
layer with the rain of the whole sweep on it.

**The sweep.** On a map the layer can hold whole (its cells at most `RUNOFF_CELLS_MAX`) the
terrain has too many cells to visit each step, and under a long shower all of them pond. So
the rain visits at most `RAIN_VISITS_PER_STEP` cells a step, in the order of
a strided sweep: every cell of the terrain's square exactly once per sweep, as the nth visit
goes to cell `(n * stride) mod cells`, the stride near 0.618 of the count (the golden ratio's
share, so consecutive visits scatter over the terrain) and sharing no factor with it. Integers
only, no state (n is the step's count of visits), no table and no random draw: a sweep of 256
cells is done in a step, one of 4 km at 4 m in 4000 steps (three minutes). A visit gives the
rain of one whole sweep, `rain * rain_m_per_s * dt * cells / RAIN_VISITS_PER_STEP`, to a cell
that is on the terrain, not held, under no water and not past the cap. A cell the layer holds gets the rain on it every step directly, as a pond
does, whether the ground could take it or not: water already standing is not going to soak
away a shower. Rain that finds no cell (a dry ground that takes it) is the ground's wetness, as
before, and not in the ledger. A larger map has a sheet (*The sheet*): there the sweep goes
over the sheet's cells, and a held cell is rained on every step.

## The sheet

The sweep above gives a cell the rain of a whole sweep at once, and a sweep of a large map is
long: 977 steps on 2 km, 16,384 on 8 km at 4 m. A visit gave 16 mm to one cell there, the
layer was at its cap within seconds, and from then on it refused nearly all the rain: after
600 s 0.08 mm stood over 8 km where 10.6 mm stood over 512 m, and 99 % of the rain was lost
(`docs/decisions.md`, 2026-12-28). So where the terrain has more cells than the layer may
hold ([`RUNOFF_CELLS_MAX`]: over 724 m at 4 m), the rain stands on a **sheet** of its own:

- **Its cells**: the smallest whole multiple `k` of the layer's cell that covers the terrain's
  cells with at most [`SHEET_CELLS_MAX`] (16,384) of its own: 8 m on 1 km, 16 m on 2 km, 32 m
  on 4 km, 64 m on 8 km, 128 m on 16 km at 4 m. Every cell of it is held from the start, over
  the whole terrain (a cell whose centre lies under a `water` is not), so a step of it is
  bounded on every map, and so is its hash. Whether anything stands on it is read from
  the cells once after each thing that changes them, and kept: every character asks it
  several times a tick, and until 2026-12-31 each read all the cells of a dry sheet to hear
  that it was dry (`tests/it/runoff_sheet.rs` counts the cells read).
- **Its ground** is the mean of the terrain's samples in its square, in the order of the field:
  the mass and the slope of the water over it are right. A narrow valley's mean is above its
  floor (a 32 m valley 4 m deep stands at −3 m on a 16 m cell), so the valley's water runs
  along the mean and not in the floor: the join into the fine cells at a hollow is its own
  card (`rainpools`).
- **The rain**: every cell the layer holds gets the rain of its own area every step, as a pond
  does, and the sheet gets none for that area. The sweep goes over the cells of the sheet, a
  visit giving the rain of one sweep of the sheet, 64 steps on every map (a twentieth of a
  millimetre), to the cell the sweep names where its ground cannot take it (Horton, as above).
  So the rain falls evenly, cell for cell, and nothing is refused: `refused_m3` stays 0 for the
  rain.
- **The step** is the layer's: the same code over a grid of any cell size, its cells, its area,
  its cap and whether its empty cells leave being the grid's data (`gamecraft_sim::runoff`).
  The sheet flows over its faces by the flow law, soaks and dries by the rules of a cell, with
  a weather of its own (a wider cell evaporates and stores more), and runs off the terrain's
  edge as the layer does.
- **On a slope** the water stands as deep as the rain's kinematic wave says, whatever the
  cell: `h(X, t) = min(r t, (r X n / (C sqrt(S)))^(2/3))`, the depth growing with the distance
  `X` below the top until the flow carries what falls, then the rain's own depth; `n` is the
  ground's own (asphalt 0.012). The width of a cell is not in it: a step moves `q = cell (C/n)
  h^1.5 sqrt(dh / cell)`, so per metre of width `(C/n) h^1.5 sqrt(S)`; the length of the slope
  is. Measured on a 5 % plane after 600 s of 72 mm/h (`tests/it/runoff_sheet.rs`, the mean over
  bands of rows spread over the slope, over the middle quarter of the columns), against the
  wave at the band's own middle: the layer on 4 m over 512 m stands 3.68, 5.87 and 7.71 mm at
  128, 256 and 384 m against the wave's 3.71, 5.90 and 7.73; the sheet on 16 m over 2 km 3.04,
  4.28, 5.87, 9.33, 12.00 and 12.00 at 96 to 1,536 m against 3.07, 4.31, 5.90, 9.36, 12.00 and
  12.00; the sheet on 64 m over 8 km 7.56, 11.76 and 12.00 at 384, 1,024 and 2,048 m against
  7.73, 12.00 and 12.00. **Within 2.2 % everywhere, layer and sheet alike, two-sided.** Two
  places stand off, and both are the form's own: at the top of the slope, where the wave is
  under 2.5 mm, the film ([`RUNOFF_FILM_M`], below which a cell gives nothing) holds the row at
  2.0 mm over the wave's 1.2 to 1.7; and at the form's kink, where `r t` meets the equilibrium
  (743 m after 600 s), a grid rounds it off (8 km: −6.8 % at 640 m on 64 m cells). Over an hour
  on 2 km every row but the last two stands within 2.0 % of the closed form at ten minutes,
  1.6 % at twenty, 0.6 % at sixty, and within 4.3 % at the kink. The measure is the middle
  quarter of the columns: the form is for a plane of endless width, and the map's outer
  columns spill over its side edges, drawing the column beside them in (one column, 64 m on
  2 km, after an hour). Within a row the cells stand within a visit's depth (11.98 to 12.03 mm
  on 2 km).
- **The lip's ripple** (`lipripple`, mended on the sheet): with the mean of both depths in
  the flux the last rows before the terrain's edge alternated deep and shallow, a standing
  wave two cells long (20.5 and 3.2 mm over 2 km after 600 s, 41 beside 4 after twenty
  minutes, reaching 440 m inland): the flow over a face went with the sum of the two cells'
  depths, so "every cell alike" and "two cells alternating" carried the same flux, and the
  film held the alternating state fast where the lower cell sat at it. The sheet now takes
  the giver's depth in its flux (`Grid::upstream`), a deep cell giving more than a shallow
  one; the steady depth of the closed form is the same. The layer of 4 m keeps the mean and
  the ripple, damped (10.0 and 7.6 mm over 512 m).
- **The edge**: the last row before the foot stands deeper than the slope behind it, 16.9 mm
  against 11.85 on 8 km (5 mm on a cell of 64 m), 10.8 against 11.7 on 2 km: the edge drops
  [`LIP_DROP_M`] (1 m) over the cell's width, on 64 m a grade of a fifty-sixth where the slope
  is a twentieth, so the last cell gives less per millimetre than the slope brings and piles
  until it does. The outermost columns give out over the side edges as well and stand at 4.1 mm
  against 12 (8 km), 2.0 (2 km, the film). A player sees it at the map's rim only, as a slight
  swell of the film along the edge. `edgepile`, open.

- **Not in this card: the join**, the sheet's water going into fine cells at a hollow. Placed
  water, pumps, a burst dam: the layer, as now. `depth_at` is the fine cell's where held, else
  the sheet's.
- **Mass**: fallen = soaked + percolated + dried + standing (the layer's and the sheet's) + run
  off + refused, within the roundings of a cell's volume over the steps (6e-5 m³ on 50,000 m³
  after 4,200 steps on 2 km).
- **The picture**: the sheet's film is drawn by what draws the layer's, interpolated between
  its cells so that no square shows (`gamecraft-render`, `runoff`). **A film is draped**: a
  cell of the sheet whose water is less than the ground's relief within it (the most less the
  least of the terrain's own samples over an 8 by 8 grid through the cell, [`relief_m`]) is a
  film, and its surface at every sample is the real ground there plus the depth there (the
  depth interpolated between the cells around the sample), so no bank shows dry where the
  depth is a film's and no hollow is hidden under a level that is not there (measured on the
  valley of the stills: 4.2 million vertices within 2e-6 m of the ground plus 12 mm, 115,000 of
  them on the banks). Only the fine layer's cells, and water of the sheet deeper than the
  relief within its cell, lie level as before; the layer keeps its shore.
- **What a frame of it costs** (`tests/rain_sheet.rs`, counted): the film takes the terrain's
  own level of detail ([`film_divisions`]: read at the terrain's samples, nowhere finer; the
  terrain has one mesh a chunk of its samples and no distance levels, so the film takes that
  same level at every distance and cannot sink into the ground), and a film under 5 mm makes
  no mesh ([`DRAW_AT_M`]). A picture from a standing eye on 2 km draws 119,296 triangles of
  terrain in view and 42,008 of film (35 % of the terrain's); from 200 m up 157,824 and
  62,680 (40 %); on 8 km from the eye 813,184 and 217,688 (27 %), from above 881,792 and
  217,688 (25 %). A tile is made again only when a cell of it moved by more than
  [`REDRAW_DEPTH_M`] or 2 % of its depth from what the tile was drawn with: 600 s of rain
  from dry on 2 km make 1,526 tiles (the sheet's 64, each again some 24 times as the film
  grows from 5 to 12 mm) and upload 3.25 million triangles in all, none while the layer
  rests, none in the ten seconds after the rain stops.
- **The walk** (`renderer/water_layer.rs`, `follow_runoff`): a renderer that follows a running
  world walks the layer's tiles and then the sheet's, from the first cell's tile to the last
  cell's (the sheet's cells start and end anywhere in a tile: 9 by 9 tiles over 128 cells), a
  bounded part at a frame (the cells' bound held before a tile is read: at most 2,194 cells
  looked at a frame on 2 and 8 km, one tile of the sheet made a frame once its film is drawn),
  and asks at most as many times as the layer's and the sheet's tiles can be, so a tile given
  again can never hang a frame. Every tile gets its turn within a bounded number of frames:
  level in 139 frames once the sheet stands still, drawn as the renderer that makes it at
  once draws it (81 tiles, 15,861 cells). The first walk of the sheet took 8 tiles to a side
  and never drew the last eight cells of a row or column: a dry strip of 128 m along two sides
  of every map with a sheet, from the renderer's first sheet (`7905200`) to this; and it gave
  a column's last tile again for ever, which hung a frame.
- **The film's waves**: until card `filmwater` (`docs/decisions.md`, 2026-12-28) a film is
  drawn with deep water's waves: the layer is VisionCraft's flat water, whose surface has the
  wind's waves whatever its depth, so a centimetre of rain over a large map looks like a sea
  from a standing eye, with a band of specks where the waves pass under a pixel. The measure
  is taken (`tests/rain_sheet.rs`: neighbouring pixels' spread of brightness under the
  horizon 9.3 wet against 1.0 dry on a slope); the cure is the renderer's, in VisionCraft.

## Lakes, rivers and the sea

A `water` component is the truth where it stands: a cell whose centre lies under the surface of
an area or of a river's strip (the rule of `water.md`, `surface_at`) is not held by the layer.
Water that flows into it is spilled into the water, and a source over it feeds the water and
not the layer. A lake does not rise: the level is the document's, and what runs into it is
gone, as a river to the sea is. A cell at the edge of the terrain spills its water off the
edge.

## Grip and footing

How wet a cell is, is `max(the ground's wetness, the cell's wetness)`: the rain's own wetting
is everywhere, and a puddle's soak is where it stands. A cell is **dry** under
[`WET_AT`] (0.1), **wet** from there, and **mud** where the ground is soft and the wetness is
at least [`MUD_AT`] (0.5), or where water stands deeper than [`STANDING_GRIP_DEPTH_M`] over
soft ground. `query.water_depth` says which.

A **tyre** on the terrain reads the cell under its wheel (`gamecraft-sim`, `physics.rs`):

- **Friction** is the surface's own, times `1 - 0.3 * wetness` as under rain
  ([`Surface::wet`]), and water standing on the cell over the film a cell holds
  ([`RUNOFF_FILM_M`], 2 mm) takes more: times `1 - STANDING_GRIP_LOSS * min(1, standing /
  STANDING_GRIP_DEPTH_M)`, a quarter of the grip under 2 cm beyond the film. Rolling resistance
  grows by `STANDING_ROLLING * min(1, standing / STANDING_ROLLING_DEPTH_M)`: 0.02 through 10 cm
  beyond it. In no more than the film the tyre keeps the wet ground's grip to the bit: the film
  is the ground being wet under a shower (a hundred seconds of the default rain on asphalt),
  not a puddle, and the oracles of the wetness (`tyre_grip`, `surface-dries`) stay exact under
  a shower shorter than that.
- **Soft ground** (`soft`, Bekker's and Mohr-Coulomb's numbers of `vehicle-dynamics.md`, *Step
  4*) is weakened by the cell's wetness: `k_c`, `k_phi` and the cohesion times
  `1 - softening * wetness`, by the ground's own `softening` (*How much a soaked ground gives
  way*). A wet clay lets a wheel in deeper and holds it less, as wet ground does. Only the
  cell's wetness softens: the rain's own wetting does not, so no world without a source or a
  pour changes how its wheels sink, to the bit.

A **character** wades in runoff water as it wades in a pond: the depth rule of `water.md`,
*Wading* (its full speed to 0.5 m, slower to 1.5 m, refused or swum beyond), by the deeper of
the water under its feet. A cell without water, soaked or not, has no level to stand in: its
ground is a mean, and lies over the feet of whoever stands on its low side (until 2026-12-31
a dry cell of the sheet read as water there). A wet ground does not make it slip, as nothing does: a character has
no inertia. It does not splash in runoff, and a round does not fly through it (*Open*).

### How much a soaked ground gives way

`softening` is a field of a surface's `soft` block (`surface.set`): the share of its strength
the ground loses when a cell soaks it, 0 to [`SOFT_SOFTENING_MAX`]. Until 2026-12-21 one
constant halved every soft ground, whatever it was made of, and Ridgeback Run's rain lap had
to be driven more slowly for the mud of its hollow (`decisions.md`). A gravel road drains and
barely loses strength when wet, where mud and clay lose about half: the ground says it itself
([`SoftGround::softened`]). The engine's kinds:

| Kind | `softening` | Keeps soaked | The ground |
|---|---|---|---|
| `sand` | 0.1 | 0.9 | Dry sand |
| `ploughed_field` | 0.4 | 0.6 | A firm loam, tilled |
| `mud`, `deep_mud` | 0.5 | 0.5 | A damp and a saturated loam: what every ground lost until 2026-12-21 |
| `snow` | 0.6 | 0.4 | A snow road |
| `gravel`, `grass`, `asphalt`, `concrete`, `ice` | firm | 1 | A wheel does not sink into them, dry or soaked: no strength to lose |

The numbers start from the literature; where it gives a direction and a size rather than a
constant of Bekker's, they are the engine's choice within it:

- **Sand and gravel** are coarse: their strength is friction, which water changes by a few
degrees, and the capillary cohesion it takes is one only moist sand has. Akram and Azam,
  *Effect of Sample Preparation on Saturated and Unsaturated Shear Strength of Cohesionless
  Soils*, Geotechnics 3(2), 2023, measure 44.5 degrees saturated against 48 dried, with no
  apparent cohesion in either: eleven per cent of the shear strength. A tenth. The engine's
  gravel is firm, so none of it softens; a pack whose gravel gives way writes `soft` with
  `softening` 0.1.
- **A loam** collapses between damp and soaked. In the table the engine's rows come from
  (`vehicle-dynamics-research.md`, *4.4*, after Wong 2008) the same sandy loam at 15 % and at
  22 % moisture has `k_phi` 1515 and 43 kPa/m^(n+2). The whole of that loss would stop every
  car in the first puddle, and `deep_mud` is that saturated row; the engine takes two fifths
  for the tilled loam and half for its damp one.
- **Clay** loses about half of its bearing capacity on soaking, and can lose far more: the
  CBR of an expansive clay unsoaked is one and a half to twice its CBR soaked (Gunnam Sanijya,
  Bala Murugan R and Samatha Chowdary P, *Sustainable stabilization of native subgrade soil for
  low-volume roads using copper slag and cementitious materials*, Research on Engineering
  Structures and Materials, 2025), and a remolded clay has about 170 kPa of undrained strength
  at its plastic limit and 1.7 kPa at its liquid limit (Wroth and Wood, *The correlation of index
  properties with some basic engineering properties of soils*, Canadian Geotechnical Journal
  15(2), 1978). Half, then: `mud` and `deep_mud` keep the engine's number, and a world's own
  clay, whose `soft` block leaves `softening` out, takes the block's default,
  [`DEFAULT_SOFTENING`].
- **A snow road** under water is melting. Dry snow keeps its strength to about 6 % of water
  by volume and goes past the pendular–funicular transition, about 8 % (Brun and Rey, *Field
  study on snow mechanical properties with special regard to liquid water content*, IAHS
  Publication 162, 1987; Bhutiyani, *Field investigations on meltwater percolation and its
  effect on shear strength of wet snow*, Snowsymp 1994; Kattelmann, *Wet slab snow
  instability*, ISSW 1984); its shear strength falls as an exponential function of the water
  content (Yamanoi and Endo, *Dependence of shear strength of snow cover on density and water
  content*, SEPPYO 64(4), 2002), and half of it left a melt-freeze crust in under twenty
  minutes (Trautmann, Lutz, Birkeland and Custer, *Relating wet loose snow avalanching to
  surficial shear strength*, ISSW 2006), as Techel's review of them reports (*The influence of
  water on snow: micro-structural measurements and wet snow stability assessment*, MSc
  thesis, University of Bern, 2010). Soaked snow is on its way to slush, which holds nearly
  nothing: 0.6, more than mud's.

The sinkage exponent, the angle of internal friction, the slip sinkage and the recovery are
not strength and do not change. A world that does not set it keeps its kind's; a `soft` block
that leaves it out keeps 0.5, the engine's damp loam's, as every other field of the block takes
the mud's.

## What the document keeps

- **The document** keeps the sources (entities), the numbers (`runoff`), the surfaces' `soak_mps`
  and `manning_n`, the `softening` of their soft ground, the environment's rain and rates, and
  the `cells` a document is given: by
  `water.pour` while nobody plays, by hand, or left by a run that `sim.stop` kept. A run that is
  kept also writes the sheet it leaves (`runoff.sheet`, its cells, and `runoff.sheet_cell_m`),
  and the next run takes it over as it takes the cells.
- **A running world keeps no cell.** The layer is state of the run (AGENTS.md rule 6): the
  simulation takes the document's cells into the layer when it starts and empties the
  document's; `sim.state` and `query.water_depth` read the layer; `sim.stop` with `keep` hands
  the layer back as the document's cells, without `keep` the document is as it was. A
  `water.pour` while the world plays is taken over as water given to the layer and forgotten by
  the document.
- **The state hash** writes the layer under `HASH_MARK_RUNOFF`, and only while it holds a cell:
  the count, then every cell in the order of its index with its two indices, the bits of its
  volume and the bits of its wetness. The sheet follows under `HASH_MARK_SHEET`, and only while
  any of its cells holds water or soak: the cells that do, in the order of their index, the
  same way. The ground heights, the materials and the ledger are not written: the first two
  follow from the document, the last is the past. A world whose layer holds nothing, and whose
  sheet is dry or that has none, hashes as it always did.
- **Derived, never stored:** the ground height under each cell and its material's `soak_mps`
  and `manning_n`, read when a cell enters and read again when a take-over changes the terrain,
  the surfaces or the waters.

## Asking

- `water.pour {at, volume_m3}`: `at` is `[x, z]` on the ground plane, `volume_m3` above 0 and
  at most 1 000 000. On a document: the cell's water in `runoff.cells`. While the world plays:
  given to the layer at once, spread from the next step. Answers `{at, volume_m3, cell, cell_m,
  depth_m}`, and while the world plays `on_grid_m3` too. Refused naming `at` off the terrain, in
  a world without one, where the water of a `water` component stands (that water is not the
  layer's), more than would stand 50 m deep in the cell, and past the cap.
- `water.source {at, rate_m3_per_s, name? = "Source"}`: an entity with a `runoff_source`
  standing on the ground at `at`; answers `{entity, name, at, rate_m3_per_s}`.
- `runoff.set {cell_m?, rain_m_per_s?, evaporation_mps?, soil_store_m?}`: the numbers, `null`
  a default back; answers `{runoff: {cell_m, rain_m_per_s, evaporation_mps, soil_store_m}}`.
  Works on a running world: a changed cell size puts the water on the new cells at once.
- `query.water_depth {points?, ledger? = false}`: `points` is `[[x, z], ...]`, at most 256;
  left out, every cell that holds water or a soaked ground, the layer's and the sheet's. Answers
  `{cell_m, sheet_cell_m?, cells, water: [{at, cell, depth_m, wetness, state}]}`:
  `sheet_cell_m` only on a map with a sheet; per point its cell `[ix, iz]` (null off the
  terrain), at the size it was read at (the layer's, or the sheet's for a cell of the sheet), the runoff water standing there (`depth_m` 0 where none stands), the cell's
  wetness, and `state` `dry`, `wet` or `mud`, what a tyre's grip and a wading character read
  there. The water of a `water` component is not in it: `query.ground_height` says that, and
  since 2026-12-20 also `runoff_depth_m` and `runoff_wetness` per point (`query.ground` too).
  With `ledger: true` the answer adds `ledger: {given_m3, soaked_m3, percolated_m3,
  evaporated_m3, spilled_m3, refused_m3}`: what became of all the water the running world was
  given, whose sum is `given_m3` (null while nobody plays).
- `sim.state` lists `runoff: {cells, on_grid_m3, cap}` and in `work` `runoff_cells` and
  `runoff_visits`, only while the layer holds a cell, only in a tick that stepped it; since
  2026-12-28, on a map with a sheet, `runoff` is listed while the sheet holds water too, with
  `sheet_cells`, `sheet_cell_m` and `sheet_cap` beside the rest.
- `vehicle.inspect` says each wheel's `water_m`, `wetness` and `ground` (`dry`, `wet`, `mud`) as
  the physics found them, and the `grip` they gave.
- `world.inspect` says the document's `runoff: {cell_m, rain_m_per_s, evaporation_mps,
  soil_store_m, cells, on_grid_m3}` when the document keeps the section.

## The picture

Two things over the ground, as the ruts are drawn (`WorldRenderer::set_runoff`,
`crates/gamecraft-render/src/runoff.rs`), in square tiles of 16 cells (*Tile by tile*, below).
Both end where what they draw meets the ground or crosses a bound, so a pond has a shoreline
and a soaked rim a curved edge, not the squares of the layer's cells:

- **Water:** every cell with 5 mm or more standing is covered by a sheet whose surface is the
  water's level, read over the cell as the ruts' corners are not: at the cell's corners the
  mean of the levels of the cells that hold water around them, under its centre the cell's own
  level, and in between the surface through both (a cell's own datum weighed in by a tent that
  is all at the centre and nothing along the sides, so neighbouring cells meet without a
  step). A pond's cells share one level, so the pond is one surface without a seam. A cell
  that lies wholly under that surface (read at its corners, its centre and the terrain's
  samples inside it) is one quad, as before. Where the ground rises over the surface inside a
  cell, the cell is cut into sub-cells [`SHORE_SAMPLE_M`] wide (at most
  [`SHORE_MAX_DIVISIONS`] to a side, however wide the cell) and the sheet is the part under
  the surface, found by marching squares on the ground at the samples: the waterline is the
  straight crossing inside each sub-cell, and a crossing on an edge is found from that edge's
  two samples alone, so sub-cells and cells meet without a gap. **The shore:** a dry cell
  beside a wet one gets the part of the wet cell's surface that crosses it and joins its water
  through the side they share, when the dry cell is a bank (its centre is over the surface
  beside it); a pond's waterline runs through those cells. A cell that holds a film too thin
  to draw by itself is the edge of the open water beside it: its water is read like any cell's.
  A dry cell whose centre is under the surface beside it has not received the water that would
  stand there (a pond still filling, a film kept to its course), and gets none: the picture
  does not invent water. The sheet lies [`LIFT_M`] over whichever is higher, the surface or
  the ground, so it clears the terrain's triangles; where the ground pokes through a quad the
  terrain hides the sheet. The pond's water material: translucent, smooth, the sky in it, the
  ground seen through it. One mesh a tile. **The depth at every vertex:** each vertex of the
  water's mesh carries the depth of the water over the ground under it, in metres, as its
  texture coordinate's `x`, and the material says so (VisionCraft's
  `Material::water_depth_in_u`). A film's is the depth there; level water's is its level less
  the ground under the vertex; where the sheet meets the ground it is 0. So VisionCraft gives
  a film (2 cm and less) no waves of its own and the ground is seen through it, from above as
  from a standing eye; whole waves from 10 cm, smooth between; water from the whole depth on
  is drawn as before. A pond or a river the document places (`water.rs`) carries no depth: its
  picture stays (2026-12-28).
- **Damp ground:** every cell whose ground is soaked from a tenth (a cell with water included)
  darkens the ground, in two bands: from a tenth light, from half dark. The soak is read over
  a cell as the water's level is (the mean of the soak of the cells the layer holds around
  each corner, the cell's own under its centre) and a band ends where it crosses the band's
  bound; the bands are read over every held cell, so a band runs a little into the cells
  beside the soaked ones. The bands lie one over the other, so the ground under both is as
  dark as [`DAMP_ALPHAS`] says and each band is drawn with the share that the stack lacks
  ([`damp_material`]). One mesh per band and tile, on the ground's surface at the cell's
  corners.

A cell under 5 mm of water is damp ground in the picture and water to a tyre. A cell whose
centre lies off the terrain is not drawn; one at the edge is drawn whole, its corners off the
terrain at the height of its centre. Where a road lies under a cell's centre (lifted less than
a metre: not a bridge) the water lies on the road's surface, as a puddle on a tarmac does. The
hosts hand the layer to the renderer as they hand the ruts: the window each frame,
`view.render` and the CLI with the picture's request; where the host hands none the document's
`runoff.cells` are drawn, so a kept run's puddles are in the picture of its file.

**Why the crossing is found, not faded** (2026-12-20). The other way considered was to run
the sheet one cell further out at the water's level and fade each vertex by its depth. It
moves the staircase out by a cell and hides it behind a fade whose outer edge is still the
cell's border; the fade needs a per-vertex alpha, which VisionCraft's water material does not
have (and a renderer feature is built there, not here); and the extended quads of neighbouring
cells overlap, so the translucent water is blended twice along every seam. A flat sheet left
to the depth buffer to clip would need no crossing, but a film on a slope has to follow the
ground (a flat sheet over convex ground is hidden in patches) and a low corner of a dry cell
would fill although no water joins it. Finding the crossing costs work only where the shore
runs: a cell wholly under the surface is still one quad.

### The step's cost

A step of the layer works on its cells in the order of their index, as arrays
(`Runoff::step`): the four neighbours of each are found by one pass over that order
(`neighbours`), the flow is done on the arrays, and they are written back in one pass, so the
map of cells is asked only for the rain's visits, for the cells a step makes, and for the
cells given to since. What a face to ground the layer holds no cell of finds there (the
ground's height, or that it is off the terrain or under a water) is kept with the cell
(`Beside`) and let go when a world is taken over and, near ground that moved, when the ground
moves: derived, never hashed, compared, written or sent.

- **The arrays are kept from step to step** (`Arrays`). A step whose cells are those of the
  step before takes them as they are: the map is not copied out and the neighbours are not
  found again. A layer at its cap under rain is so at every step, since the rain makes no
  cell and none leaves. The sources, the rain, a pour and the document name the cell they
  gave to, and the step looks each up once. A take-over, ground that moved, a regrid, or a
  step that made or emptied a cell lets the arrays go, and the next step copies out and links
  as before.
- **The flow looks at the cells that can run only**: those that hold the film or more, and
  those beside one that does. A cell with less gives nothing over a face, and is given
  nothing by a neighbour that holds less than the film too; it soaks and dries as before.
  After the rain, as the films fall below the film one by one, the flow's work falls with
  them.
- **The empty cells leave as they are written back.** The pass that writes the cells back
  notes those left with neither water nor soak, and they are removed by their index;
  nearly always there are none, and the map is not gone through again.
- **A visit of the rain on ground the layer is too full for is refused where it stands**, as
  `offer` would find it after reading the ground again; the ledger and the revision count
  it as before. A face known to be ground is left alone when the layer is full, before its
  place is worked out; a drop still spills.
- **A flux is small**: what a cell gives and where it goes, 32 bytes, where it carried the
  cell it made and was 128. A step of a full layer of films finds 26,000 of them.

`Work::lookups` and `Work::probes` count what is left of asking the map and the ground,
`Work::passes` the cells gone through in passes over the whole layer, and `Work::flowed` the
cells the flow looked at. At a full layer under rain they are 256, 0, the cells once and all
but those under the film (`tests/it/runoff_pins.rs`, which pins the step bit for bit against
the way it was, and `tests/it/runoff_cost.rs`, which counts and times the case of the films).

That brought a step of a full layer from about 108 ms to about 10 ms in a test build on one
machine (2026-12-26), and passing over its cells once instead of four times, with the rest
above, from about 6 to about 4.5 ms in the same build on the same machine while it was
measured (2026-12-27; under a heavier load both read half as much again). What is left is
the faces: 26,000 between cells of 2 to 5 mm, each a square root and a thimbleful, then the
write back and the transfers. Most of the layer is films too thin to draw; letting those
sleep is a change of results and is not made (`docs/decisions.md`, 2026-12-27).

### Tile by tile

Under rain the simulation hands another layer at every step, twenty times a second, and for
minutes nearly all of what it holds are films too thin to draw; after a long shower every one
of its 32,768 cells holds a puddle that rises a micrometre a step. Made whole at each step
(until 2026-12-25) that was every cell read, with the ground under it, to draw the few that
show, and then half a second of meshes a step. So the layer is drawn in square tiles of
[`TILE_CELLS`] cells, centred on the origin, each one item
(`crates/gamecraft-render/src/renderer/water_layer.rs`):

- **A cell draws from itself and the eight beside it** (the surface and the soak at its
  corners are means with them, and its shore is joined through its sides), so a tile is made
  from its own cells and the ring of cells around it, and the tiles together are the layer's
  meshes triangle for triangle.
- **A tile is listed when something is drawn in it or beside it**: a cell with 5 mm of water
  or soaked to a tenth. The films of a shower on a road list no tile and are looked at once.
- **A tile is signed by the cells it reads**; one whose signature is that of what stands is
  left alone, whatever the layer's revision.
- **A bounded part at a sync.** A renderer that draws live frames makes the tiles that are
  out of date again nearest the eye first, until [`REDRAW_CELLS_PER_SYNC`] cells were read
  or [`REDRAW_TILES_PER_SYNC`] tiles made, or [`REDRAW_HEIGHTS_PER_SYNC`] heights asked of
  the ground, or [`REDRAW_TRIANGLES_PER_SYNC`] triangles made (always one tile); what waits
  keeps the meshes it has. The last two bound the time: a cell is a poor measure of it (*What
  a tile costs*, below). A puddle that runs is a tile or two and is level at every sync. A renderer that only
  makes pictures makes every tile at once: a picture is always of the whole layer.
- **A running world's layer is walked, not handed over** (`WorldRenderer::follow_runoff`).
  Full rain on ground that takes none of it fills the layer to its 32,768 cells within
  seconds, all over the map, and the simulation moves it at every step. A copy of it and a
  cut into tiles at each step is work in proportion to the layer, however little of it
  draws. The renderer walks the layer instead, tile after tile in the order of the tiles'
  indices, at most [`LOOK_CELLS_PER_SYNC`] cells and [`LOOK_TILES_PER_SYNC`] tiles a frame:
  the next tile that holds a cell and the cells its meshes read are found by lookups in the
  layer (`Runoff::read_between`), a fixed number of them a tile. A walk begins when the
  layer moved since the last began; the walk after the layer came to rest leaves what is
  drawn level with all of it. A frame's cost does not depend on what the layer holds; what
  it holds decides how soon a change far from the eye shows (a full layer of scattered
  films is walked in a few seconds, a pond in a few frames).
- **Only what shows is made again.** A tile of a layer that is followed is made again when
  other cells are in it, a cell began or ended to draw or went into another band, a depth
  moved by more than [`REDRAW_DEPTH_M`] (a millimetre) or [`REDRAW_DEPTH_SHARE`] of itself,
  or a soak by more than [`REDRAW_WETNESS`]: measured against what the tile was made from,
  so small steps add up until they show (`runoff::shows`). Under rain every depth moves by
  micrometres a step; signed by the bits of its cells, every tile that draws was made again
  at every step. A layer handed whole (`set_runoff`: pictures, the document's water) keeps
  the signature, so a picture never depends on what was drawn before.
- **Only what is drawn counts.** Of a tile that shows another picture by that rule, what
  moved must also be read by something drawn (`runoff::remakes`): a depth within two cells of
  a cell drawn as water, a soak within two cells of one in another band. A film with no
  water by it draws nothing, and ground that is soaked further inside its band is as dark as
  it was. A shower soaks the whole map from dry to full, fifty steps of [`REDRAW_WETNESS`],
  and each made every tile again with the very meshes it had.
- **What a tile costs** is the heights it asks of the ground and the triangles it makes. The
  roads over a tile are laid out once for all its heights (`gamecraft_world::RoadSurfaces`,
  only the pieces over the tile), a ray is cast only where a road holds the point, and a
  height is found once for the four cells around a corner. On a town of 640 m with 120 streets
  (`tests/rain_cost.rs`, 2026-12-31) the 121 tiles asked 328,278 heights and cast a ray at
  327,429 of them, each laying out every road near it: 2,837 ms, of which 74 ms were not the
  roads'. They ask 59,861 heights and cast 12,239 rays now: 175 ms on the same machine. The soak of
  that map made its tiles 6,814 times and makes them 1,220 times.
- **Tiles have no draw distance.** Each is drawn however far it is. What one would save is
  in `docs/decisions.md` (2026-12-26); it is not built.
- **The water is drawn over the soaked ground**: a tile's item has the bands as its first
  parts and the water as its last, and the renderer draws the blended parts of one item in
  their order.
- **A build of the scene and a change of the ruts** leave the tiles drawn and put them all
  out of date: they are made again on the new ground, after the ruts, by the same rule.

`WorldRenderer::runoff_tiles_made`, `runoff_cells_read`, `runoff_cells_looked`,
`runoff_heights_asked`, `runoff_triangles_uploaded` and `runoff_tiles_waiting` count the work,
and `view.stats` says it of a frame (`water_tiles`, `water_heights`, `water_triangles`,
`water_waiting`).

## Tests

- **Conservation** (`gamecraft-sim`, `runoff`): sources, pours, rain on soaked ground, a slope
  off the edge and a lake next door, stepped for minutes: the ledger's identity to one part in
  10^9, at every hundred steps and at the end.
- **A bowl fills flat:** a flat-floored bowl of 4 x 4 cells two metres deep, 16 m³ poured
  into one corner cell: after 30 s every cell's level is within a millimetre of every
  other's, and nothing came over the rim. (The bowl was half a metre deep until 2026-12-21:
  the pour stands a metre deep in the cell it lands on, and once the flow looked west and
  north too it slopped over that rim on those sides as well.)
- **Closed form:** the same bowl after 60 s: every level is `floor + volume / (16 * area)`
  within 2 mm, as no water left and none soaked (asphalt).
- **A slope drains:** 32 m³ of water on a uniform 5 % slope: within 60 s every cell holds no
  more than the film, and the ledger's `spilled_m3` is more than 80 % of what was poured (the
  rest is the film, over the cells the sheet spread to).
- **A dam holds:** a bowl behind a ridge 10 cm above its floor: a volume that fills it to 5 cm
  leaves the far side dry for 60 s; a volume that fills it to 15 cm crosses within 10 s.
- **Rain ponds where the ground cannot take it:** on sand no rain ponds; on asphalt any rain
  does; the sweep visits every cell of a small terrain within a sweep.
- **Grip** (`gamecraft-engine`, `it`): a wheel over a puddle has less grip in `vehicle.inspect`
  than the same wheel on the dry cell beside it; mud softened by a soak sinks a wheel deeper.
  `surface.set` takes a `soft` block's `softening`, writes it only where said, and refuses one
  out of range by its field.
- **Softening by ground** (`gamecraft-world`, `gamecraft-sim`): soaked, sand keeps nine
  tenths of its strength, a ploughed field three fifths, mud and deep mud half and a snow road
  two fifths, and a `soft` block that leaves `softening` out half; a parked car's ruts on
  soaked sand and on a soft gravel of a world at 0.1 grow by less than a seventh, on a soaked
  clay by a fifth at least, and on the engine's gravel not at all, soaked or dry. Under the
  rain alone the layer holds no cell on sand and the ruts are the dry ones within a per cent.
- **A character wades** in runoff water and is refused in deep runoff.
- **The commands:** their examples, bad parameters naming the parameter, `panic_hunt`.
- **The hash:** a `run-water` scene in the wasm scenarios (a spring that gives 10 m³ and is
  removed, a pour, the cells re-gridded, five seconds of rain over 256 cells, the run kept and
  the next taking the cells over), pinned natively and equal as wasm; its ledger closes to a
  thousandth and the kept volume to a billionth. No other pin moved but `surface-dries`,
  re-pinned because its shower now ponds on the asphalt (*decisions.md*). The three scenes
  with water on the ground (`run-water`, `surface-dries`, `wet-dig`) and the rain lap of
  Ridgeback Run were pinned again on 2026-12-21 for the flow over every face
  (*decisions.md*).
- **The picture** (`gamecraft-render`, GPU): a puddle with a soaked rim and a film is drawn,
  stays through a rebuild, is made again on another revision and goes when the layer is
  emptied; the document's cells are drawn where no running world is handed.
- **Tile by tile** (`gamecraft-render`, unit and GPU, `tests/rain_cost.rs`): the tiles'
  meshes are the layer's, triangle for triangle; a tile is listed for what is drawn in it and
  signed by the cells it reads; a shower on asphalt reads the puddle's tiles and not the ten
  thousand films around it; a flood of every cell that rises at every step is made again a
  bounded part at a sync and is whole once it rests; a renderer that works a part at a sync
  ends on the picture of the layer made at once, to the pixel; a shower that soaks a town asks
  a bounded number of heights and makes a bounded number of triangles at a sync, asks the
  streets only where they lie and makes a tile again only for what it draws.
- **The shoreline** (`gamecraft-render`, unit and GPU): a pond in a bowl filled to a known
  level is one disc: its sheet covers everything a metre inside the waterline, nothing beyond
  it, every vertex at the level, and the same reach in every direction; drawn from above, the
  pixels its water changed lie within the waterline (before the crossing was found: 552 of
  them beyond it and 335 dry ones inside). A cell half on a bank draws its wet half and ends
  where the ground rises over the level; a film's cell ends inside it, and the dry cells
  beside it, whose centres are under its level, get no water; a film beside open water is the
  pond's edge, a film on its own draws no water. The bands of the soaked rim nest and end
  where the soak crosses their bounds; the stack of bands is as dark as `DAMP_ALPHAS` says.
  A cell is at most 8 x 8 sub-cells of four triangles, a dry cell beside a wet one the same.
- **Work counted:** a step at the cap is at most `RUNOFF_CELLS_MAX * 4` faces and
  `RAIN_VISITS_PER_STEP` visits; a step over ground that holds nothing does no flow work; a
  step of a layer whose cells are those of the step before passes over them once, and looks
  at no cell under the film beside none over it (`tests/it/runoff_cost.rs`, which also counts
  and times the full layer of films, under rain and through its drying).
- **Placed water is never kept out by a film** (`gamecraft-sim`, `it/runoff_placed`): on 8 km
  of asphalt under full rain, the layer full, a pour of 50 m³ and a spring of 1 m³/s on dry
  ground 2 km out both stand as a pond that spreads, and the ledger closes; the rain and the
  films push no cell out; a thousand springs at once make no more than `RUNOFF_GIVE_WAY_MAX`
  cells give way in a step; a layer where every cell holds the drawn depth refuses a pour and
  says why; two runs from a snapshot in between are one hash; a source's cell never gives way
  for another; the same layer sent and taken as a joiner (made anew from the kept world after
  every step of the layer, 180 pours between the steps and springs) is the same to the bit
  after every step; and the pond lies flat as the oracle's, the same pour and spring on the
  same ground with the layer not full, measured in the test. And the arrays the step keeps
  are laid against arrays made again before every tick (`tests/it/runoff_twin.rs`): three
  thousand things from a seed, three seeds, one state hash, ledger and revision after every
  tick; and a full layer on a slope where the flow makes films give way, where after every
  step every held cell's ground is the terrain's height at its middle.
- **Downhill in every direction** (`gamecraft-sim`, `it/runoff_dirs`; the unit tests of
  `runoff`). A plane tilted 5 % down to the west, to the north, to the east and to the south,
  with a rim 5 m high along its high edge and its two side edges, takes a pour of 16 m³ two
  cells from the high edge to its low edge: on every plane within 600 steps of the layer (a
  kinematic wave of the law runs at `1.5 * C * sqrt(S) * sqrt(h)`, 2.7 m/s at 2.5 cm of
  water, 52 m in 19 s), the four within one step of their mean; one volume has run off the low
  edge and one is left on the ground after a minute, each within a part in 10^6 of the others'
  mean; the same sheet stands on the cells of one plane as on the cells they mirror to on the
  others, within a micron where either holds the film; and no water ever stood on the three
  rimmed edges, so what ran off ran off the low edge. An L-shaped pit (a row of three cells
  and an arm turning north) filled at its west end with 4 m³ levels to a millimetre in a
  bounded time: four times what the law takes to level one face from 25 cm of difference to a
  millimetre over 5 cm of water (the square root of the difference falls by
  `2 * C * h * sqrt(h / cell_m) * dt / cell_m` a step), and it stays level, the rim dry. The
  ledger closes at every tick of both. A cell on level ground gives alike to its four sides,
  to the bit; 3 m of water on a pillar a metre up, which the law would drain four times over
  in a step, give exactly what it holds, a fourth to a side; and in a step the water moves
  one cell.
- **The ground moves** (`gamecraft-sim`, `it/wet_dig`; `gamecraft-engine`, `it/runoff`;
  `gamecraft-world`, `terrain`). A puddle beside a pit a dig cuts between two ticks runs
  into it within the steps the flow law allows (named from the cell and the law: the inverse
  square root of its depth grows by `C * sqrt(drop * cell) * dt / (2 * sqrt(8) * area)` a step
  at the slowest) and settles in the pit to a millimetre; a dig under part of a puddle is
  found by the rest of it; a put that fills a pond's hollow pushes its water out and buries
  none, the ledger closing at every step; a bucket's cut and a blade's ridge are read in the
  tick they land, the water on the ridge is carried up with it and runs off when the blade
  stops; a dig reads the ground again under the cells it moved only (`ground_rereads`: one
  of sixteen puddles, none for a dig under dry ground); `moved_from` names a moved sample by
  the rectangle round it, a weight alone, tile by tile, and nothing outside it. The same two
  scenes through the commands (`soil.take`, `soil.put`, `query.water_depth`,
  `query.ground_height`). The `wet-dig` scene of the wasm scenarios (a cloudburst on
  asphalt, ten seconds of rain, a pit of three cells dug by `soil.take` while the world plays,
  ten seconds more) is pinned natively and equal as wasm: the rain's puddles stand on the new
  floor at once, as deep as they were; the pit fills with more than the rain alone gives it
  and lies at one level; the ledger closes to a thousandth; and the dig reads the ground again
  under its three cells and no other. No other pin moved.

## Open

- A splash, a round through it, a line of sight shortened and a swimmer's pose in runoff water:
  the rules of `water.md` read the `water` components only.
- A rut holds no water: the layer reads the height field, not the ruts.
- Roughness and soaking per painted layer of the terrain rather than per material, and a
  roughness that follows the plants.
- Erosion: the water does not carry soil (`roadmap.md`, Spoilbank, step 1, is where ground
  moves).
- Waves and a current within a puddle, and water that runs along a road's camber.
- The picture of a soaked road: a road's look is not darkened by the layer, only the ground
  around it.
- The rain fills the cap in seconds on a large impermeable map (a visit gives the rain of a
  whole sweep, 16 mm on 8 km of asphalt; from 2 s in, 92 % of it is refused): the card
  `rainlumps`. A rule that lets films sleep was weighed on 2026-12-27 and refused
  (`decisions.md`).
