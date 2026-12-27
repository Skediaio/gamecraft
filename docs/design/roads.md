# Roads

What a road is, how the ground is made ready for one, what happens where roads meet, how a
deep cut or a high fill is held, and how all of it is read back. Status: roads, their tiers,
materials and markings built 2026-11-23 to 2026-12-06 (M3); flattening 2026-11-28; junction
patches, the balanced profile, retaining walls and painted shoulders 2026-12-07, the wall set
back from the road's edge 2026-12-08. Decisions in `decisions.md`: *Roads are a component
draped on the terrain, overlaps ordered by a tier*, *A road can level the ground under it*,
*A road's material is images of the pack in tiles*, *Road markings are data of the road*,
*A terrain layer's material ... and a road's ruts are data the drape sinks*, and *Junction
patches are found from the roads ...* (2026-12-07), *A road's image runs on through a bend and
straight over a round end* (2026-12-26).

## The shape of it

A road is a `road` component: a centre line of points in the ground plane, a width, a colour,
a tier and what else the author wants (`gamecraft-world/src/road.rs`). No height is stored.
The surface is the footprint (a trapezoid per segment, round joins, round or flat ends) clipped
against the terrain's own triangles and lifted a little: exactly the ground plus the offset, so
no ridge of the terrain pokes through it. Where two roads overlap the higher tier lies a
tier's step higher, so no two surfaces share a plane and the order is data. `road.add` picks
the lowest free tier, `road.retier` redoes every road.

With a `material` or `wear` the surface has texture coordinates in tiles of the image
(`Road::drape_textured`). Over a straight segment `u` is the distance along and `v` the place
across. Over a round join `u` goes on with the angle, true at two thirds of the half width, and
the road after the bend goes on from there, while `v` stays the distance to the node: the image
runs on through the bend and its bands go round it. A round end takes the plane of its segment,
as if the road went on and were cut round. For that every join of a textured road is cut into
wedges of at most 22.5 degrees (2.5 percent more triangles on a road with four bends); a road
without an image is the mesh it always was.

## The ground is made ready: `road.flatten`

A road without `flatten` lies on the ground as it is. With it the terrain under the road is
levelled to the road's *bed*, a height per station every `ROAD_FLATTEN_STEP_M` (4 m) along the
centre line (`gamecraft-world/src/flatten.rs`, `ground.rs`):

- **The profile** is what the bed is. `profile: "follow"` (the default, not written) is the
  ground smoothed over `ROAD_FLATTEN_SMOOTH_STATIONS` stations. `profile: "balanced"` gives the
  road a profile of its own (`grade.rs`): at every station the mean ground over
  `balance_window_m` (default 100) round it, then the profile nearest to that mean that keeps
  `max_grade` (default 8 percent) everywhere. It starts at the ground at its first station; a
  profile the grade holds at every step is lifted into the middle of the ground, so it cuts
  what it fills. `query.road_profile` shows it, station by station, with the cut and the fill.
- **The shoulder** is the blend: the bed out to the road's half width, and from there the
  ground as it was, joined over `shoulder_m` (0 to 1000). `shoulder_layer` names a terrain
  layer that the blend takes: fully out to half the shoulder, fading to nothing at its end.
- **`max_cut_m`** is the most the ground may be raised or lowered, metres; where the road's
  height is further away than that the ground keeps its slope.
- **In tier order.** Roads are applied lowest tier first, and each reads the ground as it is
  then: a road that crosses the cut of a road below it follows that cut. The levelled ground
  is a layer over the terrain's own field (`Ground::natural`); nothing of it is stored, and it
  is rebuilt whenever a road, the terrain or the ruts change, bit for bit the same whether it
  is rebuilt in place after an edit or built in one go from the saved document.

## Where roads meet

The ends of every flattening road and the points where two of them cross are gathered into
places; points within `ROAD_JUNCTION_TOLERANCE_M` (2 m) are one place, and a road whose centre
line passes that close to a place meets there too. Where three or more roads meet it is a
junction (`gamecraft-world/src/junction.rs`, `World::road_junctions`, at most
`ROAD_JUNCTION_ROADS_MAX` roads): a disc round the centre as a 24-gon (`ROAD_JUNCTION_EDGES`)
that covers every end that meets there, levelled to one height, the mean of its roads'
profiles at the centre, and blended from that level into the ground the roads made over the
widest shoulder among them. It is applied after every road, so every road's flattening passes
under it, and it lies in the zone of every road that meets there: a change to one of them
rebuilds the whole patch.

The patch is drawn with the look of the road that draws on top among them, a tier's step above
every road that meets and above their paint, so the roads pass under its rim: one surface, no
gap. `query.road_junctions` lists the patches with their centre, radius, level and roads.

Two roads that meet end to end keep the tier rule; their round ends already leave no gap.

## A deep cut or a high fill gets a wall

`road.flatten.wall = {above_m, color?, material?}`. Where the ground beside the road would
stand more than `above_m` (0.25 to 1000) above or below the bed, the shoulder is not a slope:
the ground is levelled to the bed out to the wall and keeps its natural height from the wall
on, and the step between the two is a wall. One prism stands per triangle of a terrain cell
between the two grounds (`World::retaining_walls`): a face where the two grounds meet, over it
the ground at the road's side (the top of a fill, the held ground over the face of a cut), and
a side wall where a neighbouring triangle has none. The face of a cut rises from the bed to the
held ground, so the held ground is its own cap: the cap is drawn in the wall's look, a crest
along the cut.

The wall stands a terrain cell's diagonal from the road's edge (`ROAD_WALL_VERGE_CELLS`), not
at it. The ground is a grid of samples and the road's surface is draped on it: a step at the
edge itself raises the road's rim by half the wall's height over the last piece of its width.
So a strip of the bed stands between the road and the wall, and no triangle of the wall holds a
piece of the footprint.

**Drawn** by `gamecraft-render` (`roads.rs`, `road_meshes_over`): the walls are chunks of the
top road's tier, with the `color` or the `material`. The renderer needs both fields for it,
the levelled one and the terrain's own: a host that hands only the levelled field gets no
walls, because the wall is the step between the two.

**Solid** in the simulation (`gamecraft-sim`, `sync_walls`): one fixed triangle mesh per road,
made from the same triangles with the ground's friction. It is not a body and is not in the
state hash, and it is made again only when either field is another field. A crate on the held
ground behind a wall falls into the cut when its weight is over it.

## Reading it back

| Command | Answer |
|---|---|
| `query.road_junctions {}` | every patch: centre, radius, level and the roads that meet |
| `query.road_walls {id?}` | the walls of one road or of every road: bed, ground and the triangle of each |
| `query.road_profile {id}` | a road's profile station by station: height, ground, cut and fill, the options it was made with |
| `query.ground`, `query.ground_height` | the ground as levelled, and the surface a ray or a wheel meets |

A world that leaves the new options out is the world it was, hash for hash.

## Deterministic, bit for bit

The junctions, the profiles and the walls are derived from the document with the same
arithmetic everywhere: ordered iteration, `f64`, the crate's own trigonometry, no thread in
any of it. The profile limiter moves a station by a nanometre or less never (such a move is
no move), so a profile it does not need to change comes back bit for bit. The scenario
`road-junctions` of `gamecraft-wasmcheck` hashes the ground rebuilt in place and built in one
go, the answers of the three queries, and the state of two sessions after three seconds with a
crate over a wall; `cargo xtask wasm-hash` runs it natively and in the browser.

## Measured

- Stations every 4 m; a window of 8 to 10000 m, the default 100 m; the grade 0 to 100 percent,
  the default 8. At 8 percent a 4 m station may rise 0.32 m.
- The limiter needs a few sweeps: single moves and stretch moves alternate, each pass moves
  more of the excess than the one before, bounded by `ROAD_GRADE_CYCLES_MAX`.
- A junction patch is a 24-gon the size of the widest end that meets, blended over the widest
  shoulder: for roads of 4 to 7 m wide with shoulders of 4 to 8 m that is a disc of radius 3.5
  to 6 m and a blend of 8 m, one pass over the terrain samples of that zone.

## What is not here yet

- **The level of a patch is the mean of its roads' profiles.** Where they are close, as on a
  road network at grade, that is the level of all of them. Where one road is cut deep under
  the others (a road that climbs a ridge at the grade, balanced, cut three metres at the top),
  the mean pulls the others down towards it: the picture of 2026-12-08 shows the two roads at
  grade dipping into the patch. The level of the road that draws on top, or the highest of the
  three, would keep them level and make the cut road climb to them; that is a decision to take
  with a picture in hand, not here.
- **A wall is a thin sheet with a cap**, not a body with a thickness: a crate that lands with
  its weight exactly over the crest hangs on it a moment before it tips.
- **A balanced road on ground far steeper than its grade** is half a cutting and half an
  embankment, as the definition says: on a 36 percent slope a 200 m road at 8 percent cuts and
  fills 28 m at its two ends. That ground asks for a tunnel or a bridge, which do not exist.
- Bridges, culverts, roundabouts with an island, and sidewalks are not built.
