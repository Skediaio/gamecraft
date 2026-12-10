# Water

Where a world has water, how deep it is, what it does to a character, and how it is drawn.
Status: built 2026-11-26 (roadmap item 10); swimming built 2026-12-05 (roadmap M7); a flow that
carries bodies along built 2026-12-08 (roadmap M3, water); a river along a line built 2026-12-08
(roadmap M3, water) and one that widens and narrows 2026-12-09; a river that cuts its bed into
the ground built 2026-12-10 (roadmap M3); diving and breath built 2026-12-08 (roadmap M3, water); sight under water
built 2026-12-09 (roadmap M3, water); the pose in the water and a drowned body at the surface
built 2026-12-09. Decisions in
`decisions.md` (*Water is a component: an outline and a level*, *A `swim` block on the character,
and deep water as ground to it*, *Water with a flow carries what is in it*, *A river is a strip
along a course, with a level per point*, *A river's width per point, and a discharge that is
kept*, *A river can cut its bed into the ground*, *A diver is a swimmer below the level it floats at; the
breath is state, hashed only while it is kept*, *The pose in the water is the picture's, and a
drowned body floats with its chest at the surface*, *A line of sight is shorter under water*).

## The recipe

An entity with a `water` component is an area of water: a flat surface at one level over an
outline of the ground plane, or over everything (the sea out to the horizon). Or it is a river: a
strip along a course, with a level at each of its points and a current that runs along it
(*Rivers*). A water is one of the two, never both.

```json
{"type": "water", "level_m": 0.25, "outline": [[-5, -5], [5, -5], [5, 5], [-5, 5]], "flow": [0.5, 0], "visibility_m": 10}
```

- `level_m`: the height of the surface above the entity's position, metres. Default 0, written
  only when it is not 0.
- `outline`: the outline of the area, `[x, z]` offsets from the entity's position (turned by its
  `rotation_y_deg`, times its scale), as a road's points are: 3 to 64 points, consecutive
  points (the last and the first included) at least 0.01 m apart. Left out: water everywhere.
- `flow`: how the water moves over the ground, `[x, z]` in metres per second on the **world
  axes** (not the entity's frame: a river goes where it goes, however the entity that holds its
  outline is turned or scaled), each within ±20 (`WATER_FLOW_MAX_MPS`). Default `[0, 0]`: still
  water, which carries nothing; written only when it is not that.
- `visibility_m`: how far the eye reaches through this water, metres, 0.1 to 1000
  (`WATER_VISIBILITY_MIN_M`, `WATER_VISIBILITY_MAX_M`): each metre of a line of sight under its
  surface takes `1 / visibility_m` of the range from the line (*Sight under water*). Default 10
  (`WATER_VISIBILITY_DEFAULT_M`), a clear pond; written only when it is not that. An area's and a
  river's alike. Not the weather's `visibility_m` (`gm.sight`, the air): the same name for the
  same question, asked of a water.

`water.add {name, level_m, outline, river, flow, visibility_m, layer}` takes the level as a world
height, the outline in world metres and the flow as it is, and places the entity at the outline's
centre on the surface; with a `river` it places the entity at the source of the course.
`water.set {id, level_m?, outline?, river?, flow?, visibility_m?}` changes any of them (the level
moves the surface, the outline stays in the entity's frame, the flow is on the world's axes) or
gives water to an entity without one. Both answer `flow_mps` and `visibility_m`, and `length_m`
and `fall_m` of a river (`null` for an area).
`entity.add` and `entity.set_component` take the component as given. Water is removed with `entity.remove` or
`entity.remove_component {type: "water"}`.

Nothing else is stored. **A point is under water** when an area covers it (the even-odd rule over
the outline, the renderer's own rule, so the picture and the simulation agree) or a river's strip
covers it, and the ground there lies below the surface; the depth is the surface minus the
ground. Where waters overlap the highest surface counts (a lake in a flooded plain is the lake,
a river through a lake is the lake where the lake is higher), for its flow as for its depth. One
rule says it for every reader: `water_areas(&world)` and its `surface_at` (`gamecraft_world::water`).
All of it is `f64` with `+`, `-`, `*`, `/` and `sqrt` only (`gamecraft_world::water`,
`gamecraft_world::river`).

`environment.sea_level_m` is not a surface: it says how high world y = 0 is above sea level, for
the density of the air projectiles fly through (`ballistics.md`). A map whose ground is in metres
above sea level has its real sea at y = -`sea_level_m`, and that sea is a `water` entity placed
there.

## Wading

The simulation reads the water areas of the running world (in id order, rebuilt when a command
changes them, as the solids are) and, for each character, the depth at its feet
(`gamecraft_sim::water`):

- **Up to 0.5 m** (`WADE_FREE_DEPTH_M`, knee-deep): as fast as on dry land.
- **From 0.5 to 1.5 m**: the share of its speed falls linearly, to **0.4**
  (`WADE_SLOWEST_SHARE`) at **1.5 m** (`WADE_MAX_DEPTH_M`, chest-deep on a 1.8 m character) and
  beyond: `1 - 0.6 * clamp((depth - 0.5) / 1.0, 0, 1)`.
- **Deeper than 1.5 m is refused**: a character on dry or wadeable ground does not step into it,
  as a wall blocks it; the step is not taken. A character that is in it (placed or dropped there,
  or the water rose under it) may move, at the slowest share, and so gets out, spending its
  breath while its head is under the surface (*Diving and breath*, since 2026-12-09). Without
  the `swim` block a character keeps the ground under the water (*Swimming*).

Rays pass through water unchanged; lines of sight did until 2026-12-09 (*Sight under water*) and
projectiles until 2026-12-08 (*Rounds in water*). A world without water moves as before, to the
bit: the wading code does nothing when the running world has no water.

## Swimming

A `character` gets an optional `swim` block. It sits there because that is where the controller
reads its speeds from (`walk_speed_mps`, `run_speed_mps`, `jump_speed_mps`): the swimming speed
is one more of them, and the wading depths are the same for every character.

```json
{"type": "character", "swim": {"enabled": true, "speed_mps": 1.2, "float_depth_m": 1.4, "breath_s": 40}}
```

- `enabled`: default false. Off, or left out, the character does not swim and water deeper than
  1.5 m is refused, as it always was: every world made before behaves as before, to the bit.
- `speed_mps`: its speed over the water plane, 0.1 to 10. Default 1
  (`gamecraft_world::SWIM_SPEED_DEFAULT_MPS`), a steady breaststroke, slower than the walk.
- `float_depth_m`: how deep its body hangs under the surface while it swims, 0.1 to 5 and less
  than the character's `eye_height_m`, so the eye stays over the water while it floats (it goes
  under by the crouch input: *Diving and breath*). Default 1.5 (`SWIM_FLOAT_DEPTH_DEFAULT_M`),
  the deepest water a character wades (`WADE_MAX_DEPTH_M`): its feet are 1.5 m under the
  surface, its eye (1.65 over its feet) 0.15 m over it, and it wades on until it floats,
  without a step in height.
- `breath_s`: how long it holds its breath under water, 0.1 to 3600 s. Left out: 30
  (`SWIM_BREATH_DEFAULT_S`). Read by diving: *Diving and breath*.

Each number is written only where it is not the default, so a document says no more than it
means. A pack sets the numbers; the engine has the mechanism (`gamecraft_world::swim`).

**With the block on**, a character whose feet are in water deeper than it wades floats
(`gamecraft_sim::water`, *Swimming*):

- **It floats from the water it would be refused by**: in water deeper than 1.5 m its height
  follows the surface, not the bed; in shallower water it wades on the bed as anyone does,
  whatever its `float_depth_m`. The water is ground to it at the level its body hangs at.
- **It moves at `speed_mps`** along its facing or its course. What it asks about running or its
  pace does not count; a wound to the legs slows it as it slows a walk.
- **It does not lie down, sprint or fire while it swims.** A stance other than a crouch is
  *ignored*, as for a body on a vault: it stands up as it goes, and the stance it asks for
  counts again on the shore. A crouch takes it under and a jump brings it up (*Diving and
  breath*); at the surface a jump is *refused*, as it is for a body that crouches. A press of
  `fire` does nothing, as on a vault: it keeps its weapon up and fires again on the shore with
  the trigger held. It gives no footsteps.
- **No water is refused to it**: it steps from a bank into deep water whatever the level of the
  surface, and floats up in the tick it enters.
- **It walks out where the water is wadeable again**: the bed takes over from the surface where
  the water is no deeper than 1.5 m (with another `float_depth_m` it comes down the difference),
  and from there it wades ashore. A bank more than a step (0.35 m) above the level it floats at
  is a wall to it: it swims on along the bank to where the shore is low enough to get out, as
  the slope limit holds a walker on a steep bank.
- **A fall into deep water lands on it**: the body lands at the level it floats at, and the
  landing costs by the speed the body entered the water with: nothing up to
  `WATER_SAFE_ENTRY_MPS` (16 m/s, a 13 m drop), and over that the line of a fall on land
  (`falls.md`, *In water*). Water that is not deep enough to swim in does not catch it.
- **It shows.** `sim.state` and `sim.step` say `swimming: true` of it (and `false` while the block
  is there and it is not in deep water); a character without the block has no `swimming` at all.
  The state hash writes who swims, only while the document has the block: every world without
  one keeps its hash. (A world with the block hashes another anyway: the hash counts the
  document, on or off.) A diver's `diving` is said while it keeps a breath: *Diving and
  breath*.

## Diving and breath

Since 2026-12-08 a swimmer goes under the surface by its input and holds its breath there
(`gamecraft_sim::dive`; the M3 item *Diving, breath under water and drowning*), and since
2026-12-09 the breath is every character's whose head is under water, wading as much as
swimming or diving (the M3 item *The breath of a character that wades with its head under
water*). Nothing of it is in the document but `breath_s`: the rest follows from where the
character is and what its input asks, as swimming does.

**A diver is a swimmer whose feet are below the level it floats at.** There the water is ground
to it from the bed up to that level:

- **The crouch input takes it down and the jump input brings it up**, each at `DIVE_SPEED_MPS`
  (1 m/s): a held `stance: "crouch"` (or `stance_adjust` down), and a held `jump`. Both held is
  up, as a `jump` stands a crouched body up.
- **With neither it rises** at `DIVE_BUOYANCY_MPS` (0.5 m/s), a body full of air being buoyant,
  back to the level it floats at, where it is a swimmer at the surface again.
- **It goes no lower than the bed and no higher than the level.** Over the bed it swims on at
  `speed_mps`, as at the surface, and walks out where the water is wadeable, from the bed.
- **A dive begins at the surface.** A body that merely finds itself below the level (placed or
  dropped under water, the water risen under it) is no diver: it floats up to the level in the
  tick, as it always did.
- Where the level it would float at lies under the bed (a `float_depth_m` past the depth of the
  water) it wades, as before: there is nothing to dive in.

A diver's eye is 0.15 m over the water at the level it floats at (a default character: 1.65 m at
the eye, 1.5 m under the surface), so it goes under in the first 9 ticks of a dive.

**A head under water starts the breath.** The head is where the eye is by the character's stance
and size (`Sim::eye`), and from the tick a character's eye is under the surface (`dived`) to the
tick it comes out (`surfaced`), and until its breath is whole again, it keeps a breath. It wades,
swims or dives, with the `swim` block or without:

- Under water it spends a second of breath a second: `breath_s` in all, the block's number, the
  block on or off (left out, or no block: 30 s, `SWIM_BREATH_DEFAULT_S`).
- Out of the water the breath comes back, the whole of it in `BREATH_RECOVER_S` (6 s), however
  long it is: a long breath comes back faster, per second, than a short one.
- **Out of breath it drowns**: it loses `DROWN_DAMAGE_PER_S` (10) health a second through the
  health every wound goes by, and when its health is used up it goes down with `cause:
  "drowning"` in its `down` event (`who` and `target` the character itself, `delayed: true` as
  for one that bled out). A character whose `health` has its `incapacitation` block on lives on
  its clock as after any down; one without it is dead.
- **A character that is down spends no breath and drowns not**: a drowned body rises as any
  body without an input does, at the buoyancy speed, and comes to rest where a body lying in
  the water floats, not where a living one hangs: below.
- **A wader drowns as a diver does** (2026-12-09): a short character in water deeper than its eye
  height, a tall one crouched in waist-deep water and a character dropped into water too deep to
  wade out of spend their breath there, and drowning while wading is the same death. A head that
  stays over the surface costs nothing, however deep the water is at the feet: a default
  character (1.65 m at the eye) wades dry up to 1.5 m, as deep as it wades. The water is never
  asked of a character that is down before its head went under: a body lying in the water keeps
  no breath and says nothing.

**It shows, and it hashes only where it is.** `sim.state`, `sim.step` and `entity.get` give a
character under water, a diver's or a wader's, `diving: {under, eye_depth_m, breath_left_s,
breath_s, share}` from the tick its eye went under until its breath is whole again, and say
nothing otherwise. The state hash counts the
breath that is left and whether the eye is under only while such a record exists, as it counts
the held breath of a shot: a world where nobody goes under water reads and hashes as it did. The
HUD reads it as `breath.share`, `breath.left_s`, `breath.under` and `breath.eye_depth_m`
(`hud.md`, *Bindings*). A trigger or a script waits for the edges, each said once a going under,
with `{"event": "dived", "who"?, "target"?}` and `{"event": "surfaced", "who"?, "target"?}` (`who`
the character, `target` the water area; `control-protocol.md`).

**A drowned body floats with its chest at the surface** (2026-12-09). In deep water the water
is ground to a body that is down at the surface less `DROWNED_FLOAT_DEPTH_M` (0.3 m: a default
character's `radius_m`, an estimate), block or none: the dead do not swim, they are buoyant. The
picture draws such a body lying on its side, the middle of it a radius over its base, so there
its chest is at the surface and its face is in the air where a body hanging at a living
swimmer's depth (`float_depth_m`, 1.5) kept its head a metre and a half under. It rises to that
level from wherever it went down at `DIVE_BUOYANCY_MPS`, never in a tick, and a flow carries it
along as it carries a swimmer; in water too shallow to float in (not deeper than it wades) it
lies on the bed, and on dry land where it fell. Nothing of it is kept or hashed beyond the place
the body comes to rest at: a world without a body that is down in deep water reads and hashes as
it did. (`sim.state` says `swimming` only of a character with the block, as always: a drowned
body without it floats all the same, and is seen to where its position is against the water's
level.) The `gamecraft-wasmcheck` scenario `drowned-float` plays it natively and as wasm.

**The numbers** are the engine's, in `gamecraft_sim`: `DIVE_SPEED_MPS` 1, `DIVE_BUOYANCY_MPS`
0.5, `DROWN_DAMAGE_PER_S` 10, `DROWNED_FLOAT_DEPTH_M` 0.3 (four estimates, to be measured) and
`BREATH_RECOVER_S` 6 (as long as the held breath of a shot takes, `ballistics.md`);
`SWIM_BREATH_DEFAULT_S` 30 is `gamecraft_world`'s. A pack sets `breath_s`; the rest moves when a
pack needs it.

Nothing of it is stored: whether a character swims follows from where its feet are and from the
water there (`Sim::swimming`). The hash counts the block because two runs that ended with one
swimming and one wading at the same place would otherwise be the same state.

## Flow

A `flow` on the water makes it carry what is in it (2026-12-08, `gamecraft_sim::water`,
*Flow*). It is one velocity for the whole area, a constant of its own: it does not follow the
outline, run faster where the area narrows or change over time. At a point it is the flow of the
surface that counts there, as the level is: of two areas that overlap the higher one's, of two as
high the first in id order.

- **A swimming character is carried by the whole flow**: it moves at its swimming velocity plus
  the flow. One that holds still drifts with the water; one that swims across a river lands
  downstream; one that swims against a flow faster than it swims loses ground. Out of the water
  nothing carries it: it stops a pushed step past the edge.
- **A wading character is pushed by a share of the flow that grows with the depth**
  (`WADE_FLOW_SHARE`, 0.5, times the depth over 1.5 m): nothing at the surface, a sixth of the
  flow when knee-deep (0.5 m), a third when waist-deep (1 m), half from 1.5 m on, as its feet
  hold the bed against the rest. The push is part of its step and is not slowed by the water
  (what its legs ask is, as before); so water too deep to wade holds a character without a
  `swim` block on the bank, as a wall does, whatever the flow.
- **A rigid body in the water** (its base under the surface: a dropped item, a crate, a barrel)
  is carried by drag towards the flow's velocity (`Physics::drift`, behind the physics adapter,
  at `FLOW_DRAG_PER_S`): an impulse at its centre of mass that closes a share of what is left
  between its own velocity and the flow's each tick, never more than all of it, so a body never
  overshoots the water. A light ball rolls along with it; a crate on the bed only creeps in a
  slow current, its friction taking most of the drag (0.13 m in 5 s where the water went 2 m),
  and slides in a fast one. A body above the surface is not in the water yet: nothing pushes
  it until its base is under. Flowing water wakes what sleeps in it.
- **Still water changes nothing, to the bit.** A flow is written only where it is not 0, and a
  world without a flowing area takes none of this path: its file and every state hash are as
  they were.

All of it is `f64` with `+`, `-`, `*` and `/` only, in id order, so the state hash is the oracle:
`gamecraft-wasmcheck`'s `water-flow` scenario plays it natively and as wasm.

## Rivers

A `water` component with a `river` instead of an `outline` is a river (2026-12-08, roadmap M3,
water; `gamecraft_world::river`): a strip along a course of the ground plane, of one width or
of a width at each of its points (*A river that widens and narrows*), with a level at each of
its points and a current that runs along it.

```json
{"type": "water", "river": {"points": [[0, 0], [40, 0], [40, 30]], "levels_m": [2, 1.9, 1.8], "width_m": 8, "speed_mps": 1.2}}
```

- `points`: the course from its source to its mouth, 2 to 256 points (`RIVER_POINTS_MAX`) of
  `[x, z]` offsets from the entity's position, turned and scaled as a road's points are;
  consecutive points at least 0.01 m apart.
- `levels_m`: the height of the surface above the entity's position at each point, one per point,
  times the entity's scale in height. The surface never rises along the course: a level is at
  most the one before it, or the river is refused. Between two points it falls in a straight
  line; across the river it is level.
- `width_m`: the width of the strip, 0.1 to 500 m, scaled as a road's width is. Default 6
  (`RIVER_WIDTH_DEFAULT_M`), written only when it is not that.
- `speed_mps`: how fast the water runs in mid-stream, 0 to 20 m/s (`WATER_FLOW_MAX_MPS`).
  Default 0: still water, which carries nothing, bit for bit as before; written only when it is
  not that.
- `widths_m`: a width at each point of the course, for a river that widens and narrows: none
  (the default, not written) or one per point, each 0.1 to 500 m or `null` for a point that
  takes `width_m` (*A river that widens and narrows*).
- `bed`: the bed the river cuts into the ground, `{"depth_m": d, "bank_slope": s?,
  "blend_m": b?}`: none (the default, not written: the ground under the river is whatever the
  terrain and the roads say) or one (*A river cuts its bed*).

**A level per point, not a fall per metre** (`decisions.md`, 2026-12-08): a river follows a
valley, whose fall is not the same everywhere. A steep piece between two close points is rapids,
a level one a pool, and the lip of a weir is where one river ends and a lower one begins. A
constant fall would make every reach alike.

The entity stands at the source, on the surface: `water.add {level_m, river}` puts it there and
keeps `levels_m` as given, above `level_m` (left out, 0: the levels are world heights). A water
is an area or a river, never both: an `outline` beside a `river` is refused, and so are `level_m`
or a `flow` beside one in the component (its level is its points' and its current follows its
course). `water.set {river}` changes the fields it names of a river (the others stay), makes an
area of any entity a river (`points` and `levels_m` both needed) or, with an `outline`, a river
an area: the form it had is forgotten, not merged.

**A point is in a river** when it lies within half the width of the course. Of the piece of the
course it is nearest to (`RiverCourse::place`) the point is said four things (the fourth, half
the width there, is `half_width_m`: half of `width_m` in a river of one width):

- **its level**: that of the piece at the station nearest to the point, between the levels of its
  two ends;
- **its station**: how far along the course it is;
- **the current there**: downstream along the piece, at `speed_mps` times a share that falls from
  the whole in mid-stream to a quarter at the banks (`RIVER_BANK_FLOW_SHARE`): a parabola,
  `1 - 0.75 * (across / half_width)^2` (`flow_profile`).

The ends are round: a point within half the width of the source or of the mouth is in the river,
at the level there. Where two pieces are as near (inside a bend, a course that crosses itself)
the one downstream counts, so a river that crosses itself is its lower reach there. Every reader
of water goes through that one rule with the areas' (`water_areas` and `WaterSurface`): of
several waters that cover a point the highest surface counts.

What the current does is *Flow*, unchanged: a swimmer is carried at the whole of it (one in
mid-stream follows the course round every bend without a stroke), a wader is pushed by a share
of it along the course, a loose body is dragged towards it. `query.ground_height` answers
`water_level_m`, `water_depth_m` and `water_flow_mps` in a river as in an area, `sim.state` says
`water_flow_mps` of a character in it, and the navigation mesh holds a river as water at the
level of its course (`navigation.md`). A round meets the sloped surface where its way comes
through it, and leaves where it comes up through it (*Rounds in water*); the splash lies on the
surface.

**Rapids and weirs are levels, not steps**: the surface falls in a straight line between two
points and never rises. A weir is two rivers.

### A river that widens and narrows

As built 2026-12-09 (`decisions.md`, *A river's width per point, and a discharge that is kept*).
A river may name a width at any point of its course:

```json
{"type": "water", "river": {"points": [[0, 0], [40, 0], [80, 0]], "levels_m": [2, 1.9, 1.8], "width_m": 8, "speed_mps": 1, "widths_m": [null, 4, null]}}
```

- **The width** at a point is the one `widths_m` names there, and `width_m` where it says
  `null`; between two points it goes in a straight line along the piece, as the level does. The
  widths scale with the entity as `width_m` does. A list is one per point or empty; a river
  whose points all take `width_m` is the river of one width, to the bit.
- **Who is in the river**: a point within half the width of a piece *at the station of that
  piece nearest to the point*; of several such pieces the nearest counts, the one downstream of
  two as near. So each piece is the trapezoid between its two cross-sections, the ends are
  round with the width of their point, and the outside of a bend is the slice of the disc of
  the width at the corner. In a river of one width this is the rule above, unchanged.
- **The flow keeps its discharge.** The depth profile is not changed by the width (the level
  is the course's and the bed is the terrain's), so the same water through a narrower
  cross-section runs faster by the ratio of the widths: `speed_mps` is the mid-stream speed
  where the river is `width_m` wide, and where it is `w` wide the water runs at

  `speed_mps * width_m / w`

  in mid-stream (`RiverCourse::speed_at`): half as wide, twice as fast. Across the river the
  profile is the same parabola over the width there, a quarter of that speed at the banks.
  Still water stays still.
- **Refused**, naming the field: a list that is not one per point (`water.river.widths_m`), a
  width out of 0.1 to 500 m (`water.river.widths_m[i]`), and a width so narrow that the water
  would pass 20 m/s there (`WATER_FLOW_MAX_MPS`; the error says the speed and the least width
  that is allowed).
- **Commands**: `water.add` and `water.set` take `river.widths_m` (`[w or null, ...]`, metres);
  `water.set {river: {widths_m: []}}` makes it a river of one width again, and a `water.set`
  that changes the course keeps the widths, so a course of another number of points needs its
  widths given too. `area_m2` is the trapezoids' and the half-discs'.
- **Every reader follows**: depth, wading, swimming, the carry, the ground queries, the
  navigation mesh's water and a round's splash all ask `RiverCourse::place`. The strip of the
  picture is drawn with the same widths (*The picture*).

The maths is `+`, `-`, `*` and `/` on `f64`, as the rest of a river's:
`gamecraft-wasmcheck`'s `river-narrows` scenario plays a river that narrows natively and as
wasm, and a world whose rivers have no `widths_m` keeps its file and every state hash.

All of it is `f64` with `+`, `-`, `*`, `/` and `sqrt` only, in id order, so the state hash is the
oracle: `gamecraft-wasmcheck`'s `river-carry` scenario plays a river natively and as wasm. A
world without a river takes none of the new path: its file and every state hash are as they were.

### A river cuts its bed

As built 2026-12-10 (`decisions.md`, *A river can cut its bed into the ground*). A river may cut
a bed into the ground: the ground under its water is lowered to a profile across its width.

```json
{"type": "water", "river": {"points": [[0, 0], [40, 0], [90, 4]], "levels_m": [2, 1.4, 0.5], "width_m": 5, "speed_mps": 1.2, "bed": {"depth_m": 1, "blend_m": 3}}}
```

- `depth_m`: how deep the water is over the centre line, metres, 0 to 1000
  (`RIVER_BED_DEPTH_MAX_M`), times the entity's scale in height. Required.
- `bank_slope`: how far the bank runs out for every metre it rises, 0.1 to 100
  (`RIVER_BANK_SLOPE_MIN` to `RIVER_BANK_SLOPE_MAX`): 2 is a bank of one in two, 1 one at 45
  degrees. Scaled as the width is against the height. Default 2 (`RIVER_BANK_SLOPE_DEFAULT`),
  written only when it is not that.
- `blend_m`: how far beyond the bank the ground comes back to the terrain, metres, 0 to 1000
  (`RIVER_BED_BLEND_MAX_M`), times the entity's scale across. 0 is a step at the bank. Default
  2 (`RIVER_BED_BLEND_DEFAULT_M`), written only when it is not that.

**The profile.** A sample of the ground `across` metres from the centre line (as the water reads
the point: `RiverCourse::place`, the width at the station of the nearest piece) is lowered to:

- the surface at that station, less the whole `depth_m`, from the centre line out to
  `half_width - depth_m * bank_slope`: the flat floor of the bed;
- from there a straight bank up to the surface, reached exactly at the water's edge (`half_width`
  out). A river too narrow for its banks at that slope (`depth_m * bank_slope` past half the
  width) has no floor: its bed is a V;
- beyond the bank, where the ground stands above the surface, down to the surface over
  `blend_m` with a smoothstep.

`depth_m` is the *least* depth of the middle, never the exact depth of every point: **the cut
takes away and never fills**. Where the terrain already lies below the profile the ground stays
as it is (a river already running in a hollow), and on a slope the cut is in the upper bank only.

**Where rivers meet** the deeper cut counts, of two whose beds reach one sample.

**The order with roads is fixed**: every road that levels the ground is applied first, then the
rivers cut their beds out of the ground the roads made (`gamecraft-world/src/ground.rs`,
`level`). A road that fords the river is cut down to the bed where the water is, and level
elsewhere; a river never lifts what a road lowered, since a cut only lowers.

**Derived, never stored** (`gamecraft-world/src/bed.rs`, `RiverBed`, `Cutter`): as a road's
levelling, the bed is made again with the ground (`World::build_ground`) and follows the river's
entity (turned and scaled with it). A sample's cut height reads that sample alone, so a partial
rebuild is bit for bit the whole build, and the terrain's own field is kept beside the ground
(`gamecraft_world::Ground::natural`) while a road levels or a river cuts. The maths is `+`, `-`,
`*`, `/` and `sqrt` on `f64`: the `river-bed` scenario of `gamecraft-wasmcheck` plays a walker
stopped at the wading depth and a swimmer crossing, natively and as wasm. A river without `bed`
writes nothing, cuts nothing and hashes as before.

**Every reader of the ground sees it**, for they all read the one field: `query.ground_height`
and `query.ground` (the ground is the bed, the water as deep as the bed is below the surface),
a character (wading in over the bank, swimming where the water is deeper than it wades), a
vehicle's wheels, a ray, the navigation mesh (its water is where the bed is below the level: a
walker finds no way across a deep river, a swimmer crosses) and the picture (the terrain mesh is
the ground with the valley in it, the strip of water lies in the valley: *The picture*).

**Commands**: `water.add` and `water.set` take `river.bed` as above; `water.set {river: {bed:
{depth_m: 2}}}` changes the fields it names and keeps the rest (the bank and the blend), as
`water.set` does for a river, and `water.set {river: {bed: null}}` takes the bed away: the
ground is what the terrain and the roads say again. A river made by `water.set` keeps the bed
it had. While a simulation runs the command acts on the running world, and the document waits
until the result is kept.

**Refused**, naming the field: a `depth_m` that is not a finite number from 0 to 1000
(`water.river.bed.depth_m`), a `bank_slope` outside 0.1 to 100 (`water.river.bed.bank_slope`),
a `blend_m` outside 0 to 1000 (`water.river.bed.blend_m`); a `bed` that is not `null` or an
object (`river.bed`), one without `depth_m` or with a field that does not exist (`river.bed`).
**The work is capped**: a river may cut at most `RIVER_BED_WORK_MAX` (16 777 216) terrain
samples over the boxes of its pieces grown by its reach, and `World::validate` refuses more,
naming `water.river.bed`, so a command that would make one changes nothing.

## Asking

- `query.ground {points}` and `query.ground_height {x, z}` say of each point whether the surface
  there is `ground` or `water` (water when the ground is below the surface of an area, or of the
  river whose strip covers it), with `water_level_m`, `water_depth_m` and `water_flow_mps` (the
  flow of the water there: an area's, a river's current at that point of its course; `[0, 0]`
  where it is still; all null on dry land, and without ground): for the generator of a map,
  before anything is simulated.
- `sim.state` and `sim.step` give each character's `water_depth_m` while playing, and
  `water_flow_mps` only while it stands in water that flows (how fast the water carries it,
  along the course where that water is a river;
  absent in still water and on dry land, so a world without a flow lists what it always did),
  `swimming` while its `character` has a `swim` block, and `diving` while it keeps a breath
  (*Diving and breath*), as `entity.get` does of its body.
- `nav.path` says how many metres of a way are swum (`swim_m`) for an agent that swims
  (`navigation.md`, *Swimming*).
- `query.line_of_sight {from, to, plants?}` says of any two points `under_water_m`, the metres of
  the line under the surface of a water, `water`, each water of the way with its metres and its
  `visibility_m`, and the `visibility` the leaves and the water leave (*Sight under water*).
- `gm.sight` gives each character it sees its `under_water_m` with its `visibility`.

## Splashes

Since 2026-12-07 what meets the surface of an area going down is said as a `splash` event, once
a crossing, and the engine raises the water's splash where it met it (`effects.md`, *A splash*):
a projectile whose way in a substep comes down through the level where the ground lies below
it (said before the `ricochet`, the `spent`, the hit or the wound of the same substep when the
surface came first, and not at all when the round stopped before it came that far; what the
water then does to the round is *Rounds in water*; the surface of a river slopes, and the splash
is where its level is at that point of its course), and a character that lands in water faster
than 1 m/s
(`SPLASH_MIN_MPS`), on the surface it floats at or on the bed under it (said with its `fall`
when the landing costs health: `falls.md`, *In water*).
Of several waters that cover the point, the highest surface counts, as for the depth. A rigid
body meets no water: it falls through and nothing is said.

## Rounds in water

Since 2026-12-08 projectiles no longer pass through water unchanged (`ballistics.md`, *In
water*). A substep of a round's way is cut where it meets the surface of the water (of an area at
its level; of a river, whose surface slopes, where its way comes through the level of the course
there, found station by station along the substep), and each stretch flies in its own medium:

- a round that meets the surface under 7 degrees (between its path and the surface) skips
  off, with a `splash` and a `ricochet` whose `target` is the water area, and flies on
  tumbled;
- a steeper one goes in, with a `splash`, and from the surface on the water slows it by its
  own drag in water, times 5 for the tumble of a round there, until it is spent: about a metre
  under the surface for a rifle round, said with a `spent` event and no hit.

A round counts as under water where this file's recipe says so, the same rule `query.ground`
answers by. A round under a river leaves it where its way comes up through the sloped surface. `hit` says `medium: water` under the surface, `sim.state` says it of a round in
flight there. Rays are not changed by water, and a line of sight is since 2026-12-09, as the next
section says.

Since 2026-12-08 a splash is something a scenario and a player can act on and hear
(`sound.md`, *The splash*): a trigger or a script waits for it with `{"event": "splash",
"who"?, "target"?, "min_speed_mps"?, "max_speed_mps"?}` (`who` the shooter or the one who
landed, `target` the water area; the speed tells a landing from a round), and in a world with
`sound` settings it is a sound, by what went in and how fast, naming the water area's
`material` as its surface. A pack gives its sample as the sound events `splash` and
`splash.<material>`: the engine ships none, and the window's own made one sounds without.

## Sight under water

Since 2026-12-09 a line of sight no longer passes through water unchanged (`ballistics.md`,
*Perception*). What a character sees, what a behaviour knows of an enemy and what
`query.line_of_sight` and `gm.sight` say follow one rule: **the metres of a line under the
surface of a water shorten it**.

- **A clear-water distance on the water**: `visibility_m`, metres, 0.1 to 1000; default 10, a
  clear pond. A murky river says less. An area's and a river's alike.
- **Each metre under the surface takes `1 / visibility_m` of the range from the line**, from
  either side of the surface and through several waters one after the other. The **murk** of the
  way is the sum over its stretches under water of the length of the stretch over the visibility
  of its water, and the share of the range left is `clamp(1 - murk, 0, 1)`
  (`gamecraft_world::sight_share`). So, with the leaves as they were:

  ```text
  water = clamp(1 - murk, 0, 1)
  seen when distance <= range * motion * leaves * water
  ```

  each line (eyes, chest) for itself. **Nothing is seen through `visibility_m` metres of a
  water**, whatever the range: 10 m of a clear pond, 2 m of a murky river at `visibility_m: 2`.
  A guard sees a diver 3 m under clear water (0.7 of its range) and not one 15 m under.
- **The path is the same both ways**: a line from above the water to a target under it and the
  reverse count the same metres.
- **Where the way lies under water** is read by the rule of this file's recipe at every point of
  it (`gamecraft_world::under_water`): under the surface that counts there, over ground that
  lies below it. An area's surface is flat, so the way is cut exactly where it comes through the
  level and where it crosses an edge of the outline, and each piece between two cuts is under
  water when its middle is. A river's slopes, so its water is looked for along the way, within
  the river's box, at 0.5 m stations (`WATER_SIGHT_STATION_M`, 4096 at the most) and the stretch
  between the last dry station and the first wet one is halved 32 times (`WATER_SIGHT_HALVINGS`):
  a stretch of a river shorter than a station that lies between two stations is missed. All of
  it is `f64` with `+`, `-`, `*`, `/` and `sqrt` only. A way that misses the box around an
  area's outline, or never comes within half the width of a river's course or lies above its
  highest surface all along, is in none of it by one look at the area: a sight costs the waters
  it can cross, and a world without water pays nothing.
- **The eyes above a shallow pond see across it**: only the metres under the surface count, and a
  line at or above the surface meets no water.
- **A shot reveals its shooter through the murk** as through the leaves, while the water leaves
  anything of the line; through `visibility_m` metres of it not.
- **Rays are not changed.** `query.raycast` passes through the surface, and the terrain, shapes
  and plants still block a line as before: `query.line_of_sight` says `clear: true` of a line
  under water that nothing blocks, and a `visibility` of 0 where the murk is 1 or more.
- **Said, not hidden** (rule 4): `under_water_m` and `water` on `query.line_of_sight`,
  `under_water_m` on each character of `gm.sight`, `Sim::sight_line` for a host.
- **Nothing is stored, and no pinned hash moves.** The share follows from the document, and only
  a behaviour's decisions put it in the state hash; no pinned play has a behaviour looking under
  water. A world without water, and a line that meets none, see as they did, to the bit. The
  oracle: `gamecraft-wasmcheck`'s `sight-water` scenario (a guard over a pond with a diver 3 m
  and one 15 m under water: the lines, `gm.sight`, ten seconds of play and what the guard
  knows) plays it natively and as wasm.

Open still: the light under water (a lamp under the surface, the night), and a line that bends at
the surface: a line of sight is straight.

## The picture

Every area of water is drawn (2026-11-26, VisionCraft rev `41e92ca`), each reflecting as well as
the quality's budget allows (`gamecraft-render/src/water.rs`):

- **water everywhere is the sea** (the first such area in id order): VisionCraft's one `Sea`, a
  level with Gerstner waves, out to the horizon; a second area of water everywhere is not drawn
  and said in one line;
- **every outlined area is a pond**: a flat mesh at its level with a water material, one item per
  area, its outline cut into triangles by ear clipping (`gamecraft_render::mesh::water_polygon`);
  a bow tie is cut into its two lobes, as the simulation's even-odd rule covers it; an outline
  with no surface (every point on one line) is drawn as a fan from its first point, which is
  nothing, and said;
- **every river is a strip along its course** (2026-12-08): a sloped mesh with the water
  material, one item per river, a quad between its banks for each piece of the course at the
  levels of its points and a half-disc at each end
  (`gamecraft_render::mesh::water_strip`); it covers what `RiverCourse::covers` covers and is
  ranked with the ponds for a planar pass. Inside a bend the piece that leaves it gives the
  overlap of the two quads to the piece before (2026-12-09), so that no point is drawn twice
  where the pieces are long enough: VisionCraft blends water over the scene, and water drawn
  twice reads darker. The kite stays at the level of the piece before, where the course counts
  the piece after for the half of it next to the corner: centimetres on a gently falling
  river. A sharper bend, a hairpin or a shorter piece keeps the overlap there.
  A river with a bed (2026-12-10) lies in the valley it cut: the terrain mesh is drawn from
  the ground with the bed in it, and the strip lies at its level over the floor. The strip
  covers the whole width of the river, where the water is and where a bank of the profile
  stands above the surface; the opaque terrain hides it there. The banks are painted as any
  ground is, by its slope (`gamecraft_render::mesh::layer_weights`: all grass to 20 degrees
  and none past 35, rock from 30 and all rock at 45), so a bank of one for one (`bank_slope`
  1) and a blend as steep as the ground beside it is high (`blend_m` 2 up a meadow 2 m above
  the river) read as light rock, and shallow water over that rock is bluer than the meadow
  but brighter (looked at on a software adapter, 2026-12-10). Grass down to the water wants
  gentler ground: a `bank_slope` of 3 or more and a `blend_m` of about three times the height
  of the ground above the river.
  A river that widens and narrows (2026-12-09) is drawn with its widths: each piece is the
  trapezoid between its cross-sections, the half-discs and the slices outside the bends have
  the width at their point. A bend is cut only where the river has one width from the point
  before it to the point after it; where it widens or narrows through a bend the two pieces
  keep their overlap inside it.
  One item has one reflection plane, at the top of what is visible of it, so its planar
  reflections are right (within VisionCraft's 5 cm) only near that height and fall back to the
  screen's or the sky's further down the course; a river's current does not reach the picture,
  as a pond's does not.
- **the reflections are ranked by VisionCraft** (`Quality::water_planes`: low 0, medium 1, high
  2 planar passes a frame): the surfaces with the best score on screen (the share of the view,
  the nearness, the sea preferred by 1.3) get a mirrored pass each (`planar`), the rest reflect
  the opaque scene of the frame (`screen_space`) or the sky's cube (`environment`); the sea
  without a pass takes the sky. What each surface in view got is in `view.render`'s `stats.water`
  (`{entity, name, level_m, tier}`, the sea first when it shows) and in
  `WorldRenderer::water_stats` for a live frame; `stats.water_areas` is how many the world holds;
- the sea's waves follow the wind, as a fully developed sea's (Pierson-Moskowitz: a significant
  wave height of 0.21 U²/g for a wind of U m/s), at most 5 m (WMO sea state 6), with a peak
  wavelength of 39 times the height (at least 3 m); a pond's ripples are the renderer's own (the
  wind's tilt);
- the waves travel with the wind; the colour is open coastal water's deep blue, foam as for the
  sea state;
- **a flow reaches the picture as the sea's** (2026-12-08): the sea's `flow` is passed to
  VisionCraft (`Sea.flow`: it draws a sea that flows as a river); an outlined area that flows is
  drawn as the pond it is, still, because a pond's material has no flow.

## The pose in the water

Since 2026-12-09 a body in the water is drawn as a body in the water (`gamecraft-render/src/
swim.rs`; before, a swimmer stood upright in it with its feet a metre and a half under the
surface, a diver went down feet first, and a drowned body hung there upright, its head under).
The pose is the picture's: nothing of it is hashed and nothing reaches the simulation, and no
state hash moved for it.

The host says of a body that it swims and whether its eye is under water, as it hands the rest
of it over (`BodyMotion::swimming` and `under_water`, from `Sim::swimming` and `Sim::diving`),
and the renderer reads the way up or down off the velocity the simulation reports
(`WaterPose::of`):

- **A swimmer** (afloat, its eye out of the water) lies forward: the whole body is turned by
  `SWIM_TILT_DEG` (75) about the level it floats at, the point `float_depth_m` over its base,
  which stays where it was. Its chest is at the surface, the top of its head is just out of the
  water (it lifts its head by `HEAD_UP_DEG`, 30, where no clip of its own says how it holds it),
  and its legs trail behind it under the surface.
- **A diver going down** (its eye under water, going down) is head down: `DIVE_TILT_DEG` (135)
  from standing, the angle a default body's head clears the bed with. Its feet are over the level
  it turns about, as they leave a diving board.
- **One rising** (under water, going up) is head up, steeply forward: `RISE_TILT_DEG` (25).
- **On the bed under water it stands**, as it always did; faster than `RISE_MPS` (0.1 m/s) up or
  down is a way, and at or under it none.
- **A body that is down is drawn lying on its side, as it always was**, at the depth the
  simulation rests it at: at the surface, its chest in the air (*Diving and breath*). No pose
  of the water is put on it, and the water carries it: it plays no clip of walking, however
  fast a flow takes it.

**Clips first, a turn after.** A model whose file holds a clip named for the pose plays it,
looped, over the idle pose with its chest kept at the level the body floats at: `swim` (or
`surface`) for a swimmer, `dive_down` (or `dive`) for one going down and `dive_up` (or `rise`)
for one rising (`WaterPose::clips`). A model without one is turned whole: the engine's own
mannequin, with its procedural clips, is one of those. A body in the water plays no locomotion
clip and no foot of it is put on ground: its limbs are the idle's, and a stroke is a clip of the
model's. Every change is eased: a clip comes in over `FADE_S` (0.2 s) while the one before plays
on under it, and the turn takes a quarter of a second from standing to swimming and half of one
to a dive (`TILT_RATE_DPS`, 270 a second). The first picture of a body in the water is whole.

The host that draws the pictures (the window, `gamecraft-cli render`, `view.render`) hands the
two flags with the rest of the body (`gamecraft-automation`'s `BodyState`).

**Checked.** `gamecraft-render`'s `swim_pose` tests: without a GPU, on the box mannequin, that
every joint of a body in the water is where a turn of the standing body by the named angle about
the level it floats at puts it, with the swimmer's chest at the surface and its eye out of the
water, and that a model with a `swim` clip plays it with its chest at that level; on a GPU, on
the engine's mannequin, that the renderer draws the same turn (the pelvis and the leg alike,
about the same point), that a swimmer is long and flat in a picture from the side where a
standing body is tall and thin, and that a drowned body lies with the middle of it at the
surface and, carried by the water, is posed as a body standing still. The stills are kept as
`out/render-swim-pose*.png`: `render-swim-pose-water.png` (the
pond: a swimmer, a diver going down, one rising, a drowned body and, for comparison, a body
standing in the water) and `render-swim-pose-poses.png` (the same five without the water).

## Open

- A stroke, a kick and a dive on the models: a model with clips named as above plays them; the
  engine's mannequin has none, and is turned whole.
- Where a diver's eye is in the picture: the simulation has a diver standing in the water, its
  eye `eye_height_m` over its base, and the picture turns the body about the level it floats
  at, so a diver's drawn head is lower than the place the simulation keeps its eye (up to half
  a metre going down), and a first-person camera is not in the drawn head while it dives. The
  simulation's model of a diver would have to change for the two to agree.
- Currents beyond a river's profile (a flow that varies over an area, an eddy behind a rock, a
  flow that changes over time); boats. A river that widens keeps its discharge by its width
  alone: its depth does not enter (a pool is not slower for being deep), and the water does not
  turn towards the narrowing (it runs along the piece). The cut of a bend the river widens
  through (*The picture*).
- The numbers of a dive (1 m/s down and up, 0.5 m/s buoyant, 10 health a second out of breath,
  a drowned body 0.3 m under the surface) are estimates, to be measured.
- A coastline for the sea (VisionCraft's `Sea` has one), and the ground dropping under the
  water; a sea between ponds at other levels (the sea's level is the water's, a pond's its own).
- A sloped river in the picture (*The picture*): VisionCraft gives an item one reflection plane,
  at the top of its visible bounds, so a long river reflects planar only near that height; one
  plane per height band of an item, or per visible cluster, is a feature for VisionCraft. A
  flowing river or outlined area drawn flowing (the sea's flow reaches VisionCraft, a pond's and
  a river's do not), ~~a river that shapes the terrain (a bed cut into the ground)~~ (built
  2026-12-10, *A river cuts its bed*; open still: a bed the flow deepens over time, a river that
  lays down gravel or silt), a coastline for the endless ground, ice as ground
  to walk on; the sound of water beyond a splash (swimming strokes, rain on water, a current: a
  splash itself sounds since 2026-12-08, `sound.md`, *The splash*).
- Numbers of a pack: a tall or a loaded character wades less deep; per-character wading depths
  when a second pack needs them.
