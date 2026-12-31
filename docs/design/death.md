# Death: a body that falls, and a ragdoll

A design of 2026-12-25 for M6. **Built: the simulation of step 1** (2026-12-25; its gate green
2026-12-26; *As built*, below it), **its picture** (2026-12-26) and **its network**
(2026-12-27: `design/networking.md`, *As built: a body that falls*). Step 2 is not. A character
whose health is used up should fall the way it was hit, stop at what is solid, and come to lie on
the ground. Two steps, each shippable alone: **deathfall** (a fall clip and a corpse that is one
rigid box) and **ragdoll** (the same corpse as eleven jointed parts).

Statements about today's engine marked *(read)* were read in the code or the documents on that
date. Those marked *(inferred)* follow from what was read and were not run. Costs marked
*(estimate)* must be measured by the first commit of their step.

## What is wrong today

- **The picture turns the body 90 degrees in one frame** *(read)*. `character_pose` in
  `gamecraft-render/src/renderer.rs` draws a character at health 0 with `lying`: the pose it had,
  turned on its left side about its feet, always to the left of where it faced. Nothing looks at
  the world, so 1.8 m of body goes through whatever is there: a railing, a closed door. It lies
  level on any slope.
- **The simulation keeps the body upright** *(read)*. Going down changes the health and the
  record of `incapacity.rs`; the posture stays (`dropped` is called for a broken leg only). The
  capsule a round meets is that posture's (`combat.rs`, `Posture::capsule`). So a man shot
  standing leaves a standing capsule: rounds stop at an invisible upright body and pass through
  the body that is drawn. This is a fault of its own, whatever is decided about the rest.
- **It also keeps its place in the physics** *(read)*: `place_character_colliders` gives every
  character that is not seated an upright kinematic capsule, down or not, which pushes light
  bodies.
- **The dead player's view stays at standing height** *(inferred)*: the first-person camera takes
  the eye from the same posture.

## What exists to stand on

| What | State | Use here |
|---|---|---|
| The physics library, `rapier3d-f64` 0.36.1 with `enhanced-determinism`, behind `gamecraft-sim/src/physics.rs` | in use, pinned *(read)* | the corpse and the ragdoll |
| Joints: `Physics::set_joint` with fixed, revolute, prismatic, spherical with a cone, distance | in use; the scene `joints-hinge-rope-chain` gives the same bits natively and in wasm *(read)* | the ragdoll. The adapter's cone limits the swing only; a twist limit on the free third axis is missing. The library solves an uncoupled angular limit beside a coupled pair *(read in its source; the two together are untested here)* |
| A small physics world beside the main one: `parts::LooseWorld` for spent cases, with a patch of ground and the solids within 6 m | in use, hashed, dropped when empty *(read)* | the pattern for the corpses' world |
| Sleeping | the library's own, 5 cm/s for half a second. A tick of 1,000 sleeping boxes takes 0.15 ms, of 1,000 awake ones 6 to 8 ms *(read, `physics.md`)* | rest |
| Copying a simulation | `Physics::clone` copies bodies, colliders and joints field by field and steps on to the bit; rollback clones every tick *(read)* | rollback works without new code, at a cost |
| Save | a checkpoint is the journal, replayed; `sim.stop {keep}` writes state into the document (`character.seated` is the precedent) *(read)* | the same two doors |
| Clip facts in the simulation | the host hands over each model's clips by name, length and loop (`World::set_model_clips`); `anim.play` times a play by them *(read)* | the simulation can choose a fall |
| Clips with moments | `get_up`, `get_up_supine` with `interruptible_s` and `weight_bearing_s` in `extras.gamecraft` or a recipe *(read)* | the same way to name a fall |
| Getting up | from the pose last drawn lying, face down or on the back read from the shoulder line *(read)* | goes on working from a new lying pose |
| Hit zones | the `down` event names the zone; the round's velocity is known where it hits, but not kept *(read)* | direction must be recorded at the hit |
| `body.carry` | how a character holds a rigid body; a character may not have a `body` *(read)* | does not carry a corpse. Dragging one is later work |

## What a corpse is for the simulation

| Question | Today *(read, but where marked)* | Deathfall | Ragdoll |
|---|---|---|---|
| Blocks a walking character | no, characters never collide | no | no |
| Blocks a crate or a vehicle | its upright capsule pushes bodies up to 100 kg | no: the capsule is taken out | no |
| Can be shot | yes, as an upright capsule | yes, where it lies: a capsule along the box, the zones on it from sole to crown | yes, one capsule per part, each part a zone |
| Hides or stops a look | no *(inferred)*; it is not seen as an enemy | no | no |
| Is cover | no; cover comes from solids | no. A round that meets it does lose its energy there | the same |
| Holds a closing door | yes, by an upright disc at its feet | yes, by its box | yes, by its parts |
| Looted, treated, revived | yes, by reach to its position | yes, by reach to the nearest point of its axis | the same |
| Seated in a vehicle | stays in the seat *(inferred: nothing on the way down clears it)* | stays; it falls once it is taken out | the same |
| In deep water | floats at 0.3 m under the surface | unchanged | unchanged at first |

A corpse is never something characters can stand on or be stopped by. A pile of them in a doorway
would block a match, and moving people through moving bodies is a source of stuck players.

**A body that is down and a vehicle** (2026-12-31). A body that is down
*without* a `collapse` block keeps its capsule in the physics, lying where it lies, and a
vehicle is nothing to it as it is nothing to a vehicle: the vehicle rides over or past it
with **no bump at all**, its line does not turn by it, and the body stays where it lay or is
dragged a little, never thrown or carried along. One rule for everything that moves:

- A body that is down is pushed out of **what stands still only**: a wall, a closing door, as
  before (`Surroundings::push_out_of_still` for its own step, `Surroundings::after_bodies`
  with its `down` for the pass after the bodies moved). A moving body, a vehicle's hull or a
  crate, that comes onto it passes over it and makes room for nothing. Until this rule the
  hull pushed the body out ahead of it every tick, by both passes, and a game saw a man
  carried 70 m ahead of a bumper at 7 m/s. What the body lies on carries it, as it carries a
  crate.
- **The casts of a vehicle's wheels do not meet its capsule**: the tyre gives, the body does
  not. Until this rule a wheel's cast read the capsule's top, 0.6 m up, as the ground, and a
  five-tonne vehicle with the wheels of one side over a man who lay across the road rolled
  onto its roof at 8.4 m/s: its middle rose 1.7 m. The filter of the casts leaves the
  capsules of the characters that are down out (`Physics::step_vehicles`); a body on its feet
  is met as it was, by the casts and by the hull.
- Its capsule still stops a body light enough to push (up to 100 kg), as any character's
  does; rounds and queries still meet it where it lies.
- A body that fell (`collapse`) is as it was: no capsule in the physics, its box in the
  corpses' world, where a hull that comes onto it moves it a little (0.3 m measured by the
  game at 7.7 m/s) and the car's speed and line do not change.
- **The damage of being run over is no rule of the simulation today.** A body that is down and
  alive, run over at 5, 15 and 25 m/s, takes nothing: no `fall`, no wound, no bleeding, no
  `died`, its clock as it stood, before these rules and after
  (`tests/it/down_vehicle.rs`, *the run-over hurts nobody today*). Open.

The oracle (`gamecraft-sim`, `tests/it/down_vehicle.rs`): a straight drive over a body at 5,
15 and 25 m/s, left and right alike, along the road and across it under the wheels of one
side, with and without `collapse`, a car of 1.2 and one of 5 tonnes, against the same drive
with nobody on the road: the body moves less than 0.5 m, the heading less than 1 degree, the
middle's height within 2 cm, the tilt under 5 degrees, the speed lost under 0.1 m/s, and no
wheel stands on the body; two peers step the drive alike over a rollback.

**A character down and alive falls the same way.** The fall belongs to going down
(`Sim::goes_down`), not to dying: which of the two it is shows only later, on its clock. One that
dies while it lies there does not fall again.

**Down from the first tick** (a game asked for it, 2026-12-26). A falling character is down from
the tick it went down in, the whole fall long, whatever its stage: it is no target for anybody's
behaviour (a squad that aimed at it picks its next target in the tick after, as it does when
nobody falls), it is on nobody's side in a fight (a team's count has it among its down from that
tick, never among its able), and it is counted once (one `down` event; the fall and its coming to
rest add none). What it carries on with is the speed it had before that tick, however it went
down: a round keeps the step it was taking, and a command, a clock or a bleeding, which downs it
before the tick's step, keeps the speed of the tick before.

## The parts both steps share

### The record

`Sim::fallen: BTreeMap<EntityId, Fallen>`, in a new module `collapse.rs`. It is made where a
character goes down, and goes when it is up again or leaves the world.

- `since_tick`, the fall chosen (its clip's name, or the engine's own), the heading its head goes
  to, how it lies (`prone`, `supine`, `side`), the size of its box;
- its stage: `falling`, `settling`, `resting` or `floating`;
- the **frame**: where its sole is and how sole-to-crown and its front are turned;
- its velocity, and whether it sleeps.

The entity itself keeps no pitch or roll: a character has none in the document, and that rule
stays. Its `position` follows the frame's sole, its yaw stays as it was.

### The box

One box stands for the body in every stage: sole to crown along its length, the front of the body
along its thickness. Upright on its end it is the standing man; laid down it is the corpse. For
the engine's own fall it is `height_m` long, twice `radius_m` wide and `CORPSE_THICKNESS_M`
(0.25 m) thick. For a clip it is the box around the canonical joints in the clip's last key, with
`LIMB_RADIUS_M` (0.08 m) added, measured by the host in `f64` when it reads the file and handed
over with the clip's other facts. So arms that lie wide make a wide box, and what is drawn at rest
is inside what the simulation tested.

A box, not a capsule, because a capsule rolls down every slope.

### The corpses' world

The bodies live in a physics world of their own, `FallWorld`, made as `LooseWorld` is. It holds
patches of the terrain's triangles, by tile, and the solids within 4 m of a corpse that is not at
rest; trunks of standing trees as cylinders; doors and moving bodies as solids whose pose is
written again every tick. It exists only while something settles.

*Read, and to be avoided:* `LooseWorld` adds a solid once and never moves it, so a case that lies
by a door meets the door where it was first seen.

Why not the main world, where doors and vehicles already are:

1. The main world builds its fixed colliders only while it has a dynamic body: 36 MB for a large
   terrain. The first death in a world without bodies would build all of it in one tick.
2. Inserting bodies changes the solver's order, and a parked vehicle could wake.
3. Parts would count against the world's caps on bodies and joints.

The price is that contact goes one way: a crate or a car moves a corpse, a corpse moves neither.
Corpses do not collide with each other: a pile keeps itself awake and costs the most.

The shapes of the solids are shared, not copied, and built once per entity: a mesh wall may have
65,536 triangles.

**The edge of the world** (2026-12-27). The terrain ends at its last cell, and the fall's world
lays no tile beyond it. A box whose middle went over the edge had nothing under it and fell to
`FALL_FLOOR_M`: 857 ticks of settling, a kilometre down, before the floor ended it; and one that
hung at the rim swung under the ground, a corner a metre and a half below it. A walking
character's centre stays inside the terrain square (`motion.rs`, `clamp_horizontal`), and a body
does too now: the choice of a fall and its swing refuse a place any corner of whose box lies
beyond the square, and along a border within reach of a body that is not at rest a wall stands
just outside the ground in the fall's world (`fall_world.rs`), 0.1 m thick, from a metre under the
lowest sample to two metres over the highest, its corners closed. Nothing of the ground is read
for it before a border is within reach, and the range is read once a ground: a corpse in the
middle of a map of 2049 by 2049 samples reads none (before: four million samples a gather, 11 ms
a tick for one death). A death at each of the four edges and the corner, on flat ground and on a
slope down to the edge, rests on the ground within 45 to 95 ticks, no part of it deeper than one
well inside the map (`tests/it/edge_fall.rs`). A settling is bounded besides:
`collapse::SETTLING_TICKS_MAX` (600) from the tick the body was let go, it rests where it is and
costs nothing more. The tick is the record's (`Fallen::settling_since`) and in the state hash
while the body settles only, so a resting body hashes as it did. Loose things and vehicles
stop at the floor of the world too, since 2026-12-27 (`docs/design/physics.md`, *The edge of
the world*). A body that comes to that floor under the terrain (the people of a vehicle that
stopped there, a character that fell past the ground) lies on it since 2026-12-28: the swing
reads the ground within reach of a body at the floor, not the terrain a kilometre over it, whose
sole it was put on before, at the rim (`collapse.rs`, `Room::read_for`; `docs/decisions.md`,
2026-12-28). The choice and the swing still keep its box inside the square, and the fall's
world lays the floor of the world itself under a body at it, with the walls below the ground
(`fall_world.rs`, `lay_the_floor`), so it comes to lie on the floor, not sunk into it.

### The switch

`character.collapse`, a block like `throw` and `swim`:

```json
{"type": "character", "collapse": {"style": "clip", "mass_kg": 80, "push": 1.0}}
```

`style` is `clip` (step 1) or `ragdoll` (step 2). `mass_kg` is 10 to 300. `push` multiplies the
momentum of the round, 0 to 50, default 1. Without the block everything is as today, to the hash.

## Step 1: deathfall

### Choosing the fall

A pack names its falls in the model's file. A clip called `fall_back`, `fall_front`, `fall_left`
or `fall_right` is one; the name says which way the head goes. `extras.gamecraft.fall`, or the
same keys in a clip list's recipe, says more:

```json
{"stance": ["stand"], "hit_from": ["front"], "moving": false, "head": "back", "lies": "supine",
 "down_s": 0.9}
```

`down_s` is when the body has reached the ground: the clip's length when absent, held to 0.2 to
3 s. `hit_from` defaults to the side opposite the head, `stance` to standing, `moving` to either.

The choice is made once, at the end of the tick the character went down in, by the simulation:

1. **What happened.** The quarter the hit came from: the horizontal way of the round, turned into
   the body's axes. Its stance, from how upright it is. Moving: over 1 m/s in the tick of the hit.
   A death without a direction (a clock, bleeding, a landing, a command) counts as moving ahead
   when it moved, and has no quarter otherwise.
2. **The order.** Falls that match all three, then those that miss `moving`, then the direction,
   then the stance. Equal ones are ordered by a draw from the world's seed, the entity's id and
   the tick.
3. **Room.** For each of the first eight in turn, the heading as it is, then turned by 30 and 60
   degrees either way: the box is placed at five tilts from standing to lying and tested against
   what is solid. The first with room is taken; the body turns to that heading over the fall. A
   void has room: a man at an edge may fall over it. What he stands on is not asked: to the
   choice it is the ground, and its edge is for the settling to find.
4. **No room anywhere:** the body slumps where it stands, on a box as wide as its own disc and at
   most half its height. That is where it stood, so it fits.

At most `FALL_PROBES_A_TICK` (4,096) boxes are tested in a tick; past it, falls slump. The count
is listed in `sim.state`'s `work`.

### The stages

- **Falling.** The box swings from standing to lying about its sole, by an eased function of the
  ticks since `since_tick`, ending on the slope found under sole and crown. A body that was moving
  carries on through the ordinary walk step while its speed falls to 0 over 0.4 s, so walls stop
  it as they stop a walker. Every tick the next place of the box is tested; when it is blocked,
  by a wall or by a door that swung in, the box stays at its last free place and goes to the next
  stage early. A body off the ground (on a ladder, in a jump) starts in the next stage.
- **Settling.** The box is a dynamic body in the corpses' world, with the velocity it had,
  friction 0.8 and no bounce. It tips off an edge, slides along a wall and lies on a slope.
- **Resting.** It sleeps, or it has moved less than 5 cm in the last 2 s. Its frame is kept, its
  body leaves the physics, and it costs the solver nothing. It settles again when what it lies on
  goes, moves or opens, or when the ground under it changes: the record keeps up to four supports.
  The event `came_to_rest {who, position}` is raised once per fall.

At most `SETTLING_MAX` (64) settle at once. Beyond that a corpse goes from falling straight to
rest on the slope it found.

### The picture

The clip plays from `since_tick` on the simulation's clock and is held on its last key. It is
drawn relative to the box: the file's own swing is taken out and the record's frame is put in. In
an undisturbed fall that is the clip as authored; afterwards the pose is carried by the box.

**Without a clip** the engine makes the fall from the canonical joints, as it makes the breath and
the get-up: the knees give, the trunk goes to the heading, the arms follow, through three poses
with small differences per body. It ends inside the default box. A model without a known skeleton
is turned as a whole with the box.

**The eye** goes with the box, at the height of its head end, so the player's own view falls with
the body; its roll is held to 30 degrees, and it turns freely once the body rests. A box end by a
wall keeps the eye on the free side of it.

Getting up starts from the pose last drawn, as now. The simulation stands the revived character
on the nearest free ground to its sole, by the search a seat's exit uses.

**Every fall ends in its own pose.** The last key of the fall that was chosen is the pose of the
corpse: held, never followed by another, and what getting up starts from. So a pack may let each
of its falls end differently, and nothing asks for one lying pose they share.

- **The `down` clip does nothing while the character has a fall** (a record, from the tick it went
  down until it is up again), with a clip or with the engine's own. Today that clip loops over the
  whole body of a character that is down and alive, so after a fall it would swap the pose for its
  own, and the body would jump. A character that is down and alive breathes over its fall's last
  key, by the engine's own breath; a dead one lies still. The clip keeps its work for a character
  without `collapse`.
- **`anim.play` on a character that is down is refused**, as it is now, with `collapse` or without,
  and a play that runs when it goes down ends in that tick. The simulation chooses the fall, times
  it and lays the box by it; a second clip over it would draw a body where no round meets it.

### State and picture

| What | Where | Why |
|---|---|---|
| that it fell, when, which fall, the heading, the box | simulation: hashed, saved, sent | rounds, doors and hands act on it; two viewers must see one corpse in one place |
| the frame, velocity, stage and supports | simulation: hashed (supports are not: they follow) | the same |
| bodies in the corpses' world | simulation: derived; pose, velocity and sleep are hashed, solver caches are not | the rule rigid bodies follow |
| every joint's rotation | picture only | nothing in the simulation reads a finger, and it follows from the record and the clip |
| the crossfade from the stance into the clip | picture only | it depends on what was drawn |

The hash has a mark of its own, written only while the record holds anybody.

**Dead before the viewer came near:** the picture at rest is a function of the record alone, the
clip's last key on the frame. Whoever arrives later sees the bits the others see, and no fall is
played. A character at health 0 when a run starts is laid down and settled from the first tick.
`sim.stop {keep}` writes `character.lies` (the fall, the frame, the box), as a kept seat is
written, and the next run begins from it without settling.

**In a shared game** the server decides. A replica already carries three angles and a velocity, so
the frame travels in it while the body moves, with a new flag for lying. The fall, its tick and the
rest pose travel in the entity's own record, reliably: once at the fall and once at rest. A client
plays the clip on the time it shows and never runs the corpses' world. In a rollback session every
peer simulates the fall; a hit that is taken back takes the fall back with it, and the picture
snaps, as it does for any correction.

### Cost

Measured 2026-12-26 (`gamecraft-sim`, `tests/it/collapse_cost.rs`, a release build; the scenes
`corpse-pile` and `dead-pile` of `gamecraft-wasmcheck` under `cargo xtask wasm-hash --time`, and
seven times over in Node's engine) on one shared build server of 32 cores that carried other work:
medians, so a guide and not a promise.

| | Per body | Measured |
|---|---|---|
| choosing | once, at most 200 box tests (8 falls, 5 headings, 5 tilts) and the slump | 29 µs with room at the first heading (5 box tests; 64 deaths in a tick: 320 tests, under the cap) |
| falling | one box test a tick, for about a second | 1.1 µs a tick |
| settling | about 10 µs a tick | 3.7 µs a tick through the simulation (31 ticks); a box alone in the physics: 10.5 µs among 64, 14.5 among 8, 31 alone |
| resting | a comparison of its supports a tick, about 200 bytes | nothing a tick that a tick of 64 shows (56 µs against 70 for the same dead without the block, whom the step of a character still takes); a record 432 bytes |
| drawing | as a standing character; a clip's last key | counted, not timed (`gamecraft-render`, `tests/collapse_picture.rs`, `WorldRenderer::fallen_posed`, `fallen_placed`): 60 standing and 40 dead at rest, one picture in which no box moved: 0 poses made again, 0 lists placed again, 0 instances written. Before 2026-12-26 every picture made the 40 poses again and placed every character group again (`1, 40, 0`) |
| the pile | | 65 bodies over 15 s: 158 ms natively against 144 for the same dead without the block (0.23 µs a body a tick); in wasm 206 ms against 185 ms (0.35 µs): about one and a half times as much |

What a box test costs: 2.8 µs against a box wall it meets and 0.6 µs when it misses; 25 µs against
the ground it meets; **3.7 µs against a mesh of 65,536 triangles it meets** (1,421 µs until
2026-12-27), 0.2 µs when it misses. Such a mesh is built in 172 ms, once, where a body first falls
near it in a world whose physics holds none (a world that holds it is copied in 13.3 µs); a patch
of 16 by 16 cells of ground is built in 661 µs.

**Why a mesh cost a millisecond and a half.** The library's contact test of a composite shape
walks every leaf of the mesh's tree whose bounds meet the probe's, asks its triangle test of each,
and keeps the *deepest* contact: right for a contact, wrong for a yes or a no, which is all a
box test of a fall asks. Measured by counting (`tests/it/collapse_cost.rs`,
`a_box_test_against_meshes_by_count`, 2026-12-27), a box 2 cm into a wall of 65,000 triangles:
every triangle whose bounds met the box's was asked. Now `Physics::overlapping` walks the tree
itself (`physics::mesh_overlaps`): a triangle the probe lies clear of, by its bounds or by the
separating axes of the box and the triangle, is not asked, and the walk stops at the first that
overlaps. The same box test: 1 triangle looked at, 1 asked, 23 nodes. Half way through a fall
(the box turned, its bounds a fat box that reaches far into the wall): 217 looked at, 1 asked.
What the choice of one death looks at beside two great walls: 3,319 triangles, 5 asked of the
library (bound: `FALL_MESH_ASKS_A_DEATH_MAX`, 8; `tests/it/fall_mesh.rs`).

The answer is the library's, to the bit: over 96,000 box tests at seeded places beside a floor,
a wall, a house, stairs and a statue of 65,000 triangles, the old way and the new agree on every
one (36,092 met the mesh), and over 160 deaths the chosen fall, the record and the state hash
after resting are the same (`the_box_test_answers_the_same_the_old_way`,
`the_fall_chosen_is_the_same_the_old_way`; the old way is kept for them under the `profile`
feature, `physics::ask_every_triangle`). Early exit changes nothing because the deepest contact
mattered only when two triangles are both within rounding of the probe, and then both answers are
the same yes.

Two more asks that were not needed, found by the same counting: the fall's own world took a
solid's mass from its mesh each time it stood a body there (the library computes a collider's
mass from its shape when a body takes it on; 4.5 ms a wall of 65,000): the mirrored body is
fixed, so it has no mass now (`Physics::mirror`). And a circle's question to a mesh footprint
asked every triangle of its cell ([`crate::solid`]`::Mesh::touch`), where the cells of a thin
great wall hold 1,800: a circle that does not reach the triangle's box is answered at once.

A death beside great meshes, then (the tick the round lands in, less a standing tick; one build
server of 32 cores under other work, load 20 to 45 for the first two columns and 11 to 31 for the
third, medians of five):

| | 2026-12-26 | 2026-12-27, the box test | 2026-12-27, the ray too |
|---|---|---|---|
| one death between two walls of 65,522 triangles | 17,886 µs | 4,869 µs | 3,352 µs |
| sixty-five at once between them | 770,033 µs | 212,341 µs | 70,308 µs |
| one beside a house of 65,000 | | 3,805 µs | 1,402 µs |
| one on stairs of 65,000 | | 3,612 µs | 2,173 µs |
| one beside a dense statue of 65,000 | | 5,220 µs | 5,226 µs |

Of the 4.9 ms, the choice was about 0.7 ms (31 probes, 14,545 nodes of the trees at about 50 ns a
node) and the settling the rest of the fall's 1.6 ms. **The other 2.2 ms was the flight of the
round that kills**, which is not the fall's: on each of its eight substeps the round's ray went
through `ray::cut_mesh` for every great mesh near it, which placed the mesh's triangles again
from the document and tested every one (about 3 ms a ray through a wall of 65,522). Since
2026-12-27 the ray cuts through the placed triangles the simulation keeps once for each fixed
mesh, over a grid (`ballistics.md`, *As built: a ray cuts a model's mesh through the placed
triangles*; `docs/decisions.md`, the same day): the cut is the same to the bit over 130,000
seeded rays and 1,062 ticks of scenes, the old way against the new. The shot alone, into a man it
cannot down, now costs 0.12 ms between the walls (2.3 ms before) and 0.16 without them
(`the_tick_of_the_shot_alone`). For sixty-five at once (`the_stages_of_the_death_tick`, three
seeds, load 11 to 31): the tick 92 to 157 ms, of which the flights 1.0 to 1.8 (they were 110 to
118 of 184 to 211) and the rest the falls. The flight's own count: 16 triangles a death's tick,
1,011 for sixty-five (`tests/it/ray_mesh.rs`), where every ray tested every triangle of every
great mesh near it.

`FALL_PROBES_A_TICK` bounds the count of box tests, not their time. A death near a great mesh
meets it at most once a heading (the first tilt that meets ends the heading), so at most 40 such
tests, and each costs what one triangle costs. No bound on the triangles is needed: the count
is the tree's, and `collapse.inspect` says the probes (`probes`); the counters
`physics::mesh_triangles_looked`, `mesh_triangles_asked` and `mesh_nodes_visited` say the rest to
a test.

### Changes

- **Data:** `character.collapse` and `character.lies`; `extras.gamecraft.fall` and the recipe
  keys; `ModelClip` gains `fall` (what the file says and the box of the last key).
- **Commands:** none is needed to die. `collapse.inspect {entity, from_deg?}` lists the falls in
  their order, with what stood in the way of each heading and the one chosen: without it an agent cannot tell
  why a man fell sideways. `sim.state`, `sim.step`, `entity.get` and `gm.overview` list `fallen`.
  `asset.list` and `model.check` list the falls; `model.check` says when the box of a last key
  could not be measured and when a fall is longer than 3 s.
- **Reads that change for a fallen body:** the shot capsule and its cells, the zones' frame, the
  marks of rounds, `query.raycast`, `query.overlap`, the door's sweep, the reach of hands, the eye.

### Tests

Oracles in the simulation, on a flat floor unless said:

1. A table of stance, direction and movement gives the named fall; the mirrored hit gives the
   mirrored fall.
2. **Never beyond a wall:** 0.4 m from a wall, hit from each of 16 directions, no corner of the
   box is ever more than 0.05 m past its face, in any tick. The same for a railing of thin boxes
   on a bridge, a closed door, a mesh wall and a corner. Two of them in the layout a game met them
   in: a railing 6 cm thick 0.6 m from the feet on a deck above water, where the head ended 1.2 m
   outside it; and a shop front 0.75 m from the feet with its door closed, where only the feet
   showed.
3. **Never through the ground:** over 200 seeded places on rough terrain, no corner of the box is
   more than 0.05 m under the ground.
4. **At rest:** on slopes up to 20 degrees, resting within 300 ticks of the hit; the box's normal
   is within 2 degrees of the slope's.
5. Off a ledge: the time to land is the closed form of a free fall, within two ticks.
6. A door that closes on it stops, naming it; one that opens onto it moves it and leaves no
   overlap over 0.05 m.
7. The support removed under a resting corpse: it settles again and lands.
8. A round through the drawn body hits its zone; one where it stood upright hits nothing.
9. The same run twice, a copy stepped beside its original, and a save resumed: equal hashes every
   tick. A `gamecraft-wasmcheck` scene `corpse-falls` (ledge, slope, door) natively and in wasm,
   with `corpse-pile` and `dead-pile` beside it (test 11).
10. Every pinned hash of a world without the block stays.
11. Sixty-five deaths in one tick: the counts stay within the caps, and nothing panics.
12. **Down from the first tick:** a squad that shoots a man picks its next target, and fires at it,
    at the same ticks with `collapse` as without it; nobody aims at him after the tick he went
    down in, he goes down once, and his team's count has him down while his body still falls.

In the picture: at rest every joint is inside the box and 0.05 m of it; the engine's own fall ends
in its box for all stances and headings; a picture from a fresh host equals one from a host that
watched. Stills to look at: a bridge railing, a doorway, a slope, stairs.

### As built

The simulation, 2026-12-25 (`gamecraft-sim`: `collapse.rs`, `fall_world.rs`; the clip facts:
`gamecraft-project`, `clip_falls.rs`; the command: `gamecraft-engine`, `collapse_cmds.rs`).

- The picture still draws a body that fell as it did before: on its left side at its position.
  Until it follows the record, what is met and what is drawn differ for a character with
  `collapse`.
- The box of a clip is measured from its last key by the canonical joints, the crown 0.2 m over
  the head's. A clip built from a recipe is not built yet when the clips are handed over: it
  lies in the engine's own box, as does one whose joints have other names.
- Solids are asked with the box less 3 cm (`SKIN_M`), the ground with its corners.
- A rigid body under 40 kg passes through a fallen one; heavier ones move it.
- `character.lies` is written by `sim.stop {keep}` and read by a start. While the world plays the
  record is the simulation's, so an item transfer reaches to the sole as before; a treatment
  reaches to the nearest point of the body.
- The weapon stays in the hands. That it leaves them and lies beside the body is not designed.

Proven and repaired, 2026-12-26 (the gate below it):

- **What the body stands on is not in its way** to the choice (`FallWorld::blocked`). The box of
  a swing about the sole carves the edge of what it pivots over when the head goes below the
  feet: asked of it, a man 0.2 m from a ledge had no room towards it and fell away from the edge.
  The swing itself still stops there, as at a wall, and the settling carries the body over.
- **A speed that is not a number carries nobody on**, and a body's momentum that is not neither
  ([`Sim::going`]): the fall goes on without a drift, and nothing of the record is not a number.
- **The box of the engine's own fall is never under 2 cm any way** (`FALL_BOX_MIN_M`) and never
  thicker than long. A character 1 mm tall had a box a quarter of a metre thick, which the
  physics let through the ground: it fell for good.
- **A body downed by a command, a clock or a bleeding keeps the speed of the tick before** (the
  step of a body without input stops it at once), and the record says from the first tick what it
  carries on with.
- `character.lies.fall` keeps the name of the engine's own fall too: where the head lies may be
  another way than the one it went once the body settled. A file that keeps no name has the
  engine's own, named again by where the head lies.
- `measured.bin` is of format 2: a clip's measurements carry its `fall`.

The picture, 2026-12-26 (`gamecraft-render`: `collapse_pose.rs`, the fall's place in
`renderer.rs`; the hosts: `BodyMotion::fall`, `BodyState::fall`; `CameraView::rolled`;
`gamecraft_sim::stance::Laid::eye_roll_deg`). The picture still draws a body that fell on its
left side at its position no longer: it follows the record.

- **The record and the clock to a pose, pure**: `collapse_pose`. With a clip of the pack it is
  played from `since_tick` on the simulation's clock and held on its last key, the file's own
  swing taken out (`swing(share).frame⁻¹`) and the record's frame put in; the box the host
  measured in that key is the box the body ends in. Without one, the engine's own fall: three
  poses made from the skeleton with small differences per body (the knees give, the trunk goes to
  the heading, the arms follow), from the stance the body stood in, ending in the record's box.
  A model without a known skeleton is turned as a whole with the box.
- **The instance of everything on a fallen body is the box** (`Fall::instance`): the body's, the
  gear on its skeleton's and what its sockets place. The palette is the fit times the pose, in the
  box's coordinates. One function says so (`posed_instance`), for the lists and for all that a
  joint of the pose is multiplied with; what no skeleton of the engine's poses takes another
  (`whole_instance`): a model turned as a whole in the box, its feet at the sole end, and a rigid
  item on it stays where it sits on that model, as does one on a socket under no joint. (From
  2026-12-29 until 2026-12-31 the joints took the second: a helmet lay at the hips.) Placed again from the bodies of a picture (`place_fallen`) when a box moved,
  and only then: a host coming fresh, or one that hands the bodies over after the sync, draws the
  body in one frame and not in two; a picture in which no box moved makes no list again, and a
  body on its feet, one up in its seat and one that lies by the document's word alone never make
  one (until 2026-12-29 every body did: the first picture after a sync made every list again,
  and a still of the first person drew no weapon, the list having put it back on the body's
  socket). The lists are placed again before the held weapon is put in the viewer's hands.
- **Between two ticks the box moves with the picture**, as every other body does: the window
  takes it and its turn from the posture as the display interpolates it (`Fall::at`,
  `pose::laid_between`: sole and size along the line, the axes turned and square again), the rest
  from the record, and the pose from the clock with the alpha in it. Settling and a body carried
  on go the same way: both are in the laid box. The CLI and `view.render` stand on a tick.
- **A body that lies still keeps its pose** (`fallen_poses`: the record, the scale and what came
  of them): a dead body at rest is made once, not per picture; one down and alive is made every
  picture and breathes over it.
- **A fall begins in the stance the record says**, not in the posture of the body that lies: two
  read-only accessors, `Fallen::began_prone()` and `Fallen::began_in()`. The host hands the
  posture of one that lies (`upright` 0) with the record, and the picture took that for the
  start, so a body that stood was stood up from a crouch.
- **The feet**: on its back they fall outwards, face down the toes come in and the heels out
  (the box's left is the body's right then). Every bone keeps its length through the fall.
- **The eye** goes with the box, at the height of its head end (the simulation's `Posture::eye`
  already puts it there): its roll follows the shoulder line, held to 30° (`EYE_ROLL_HELD_DEG`)
  while the body moves and level once it rests, in the window and in `view.render` alike. A box
  end by a wall keeps the eye on the free side (`collapse_pose::eye_off_the_wall`, fed by the
  engine's ray through `eye_off_the_wall_in`; a ray that finds nothing within its reach is that
  much room): in the window's first person. `view.render` has no wall to ask yet: it gives the
  eye of an entity as the simulation has it, without the layers of a running world.
- **The `down` clip does nothing while the character has a fall**; down and alive the body
  breathes over the fall's last key (`stirs`), dead it lies still. `anim.play` is refused while
  the record is there and a running play ends in that tick, as before.
- Getting up starts from the pose last drawn (`downpose::Lying` keeps it with the box).

Proven by `collapse_pose`'s unit tests (the oracle for every heading and stance, the feet, the
bones, the clip's frame), and through a real simulation by `tests/collapse_picture.rs` (the six
headings at rest inside their boxes; a fresh host draws what a watching host draws to the pixel;
a resting body does not move and costs no instance writes; a character without the block as
before; the eye; the card's scenes) and `tests/collapse_fall.rs` (one fall in six moments with a
weapon and gear).

What it is not, said with its numbers: the engine's own fall is a straight, stiff body, more a
mannequin at rest than a person, and its differences per body are modest; the weapon stays in the
hands and the gear follows the body; the eye off the wall is drawn in the window, not in a picture
of `view.render` (no layers of a running world there).

The network, 2026-12-27 (`gamecraft-net`: `fall.rs`, the replica's flags and box, the session's
`note_falls` and the client's record; `gamecraft-sim`: the falls given; the window:
`game/net.rs`). The server decides; a client's simulation makes no fall of its own and holds what
its host wrote from the server's word. What travels and what it costs is in
`design/networking.md`, *As built: a body that falls*; here what it means for a body:

- **While the body moves** its replica carries the frame of its box (position, three angles,
  three flag bits); a client shows it on the line between two states as every body, within the
  interpolation. **At rest** the replica is a character's again, and the pose travelled once,
  reliably, with the fall and its tick: a client at rest is the server's within a millimetre
  and a step of a turn, on nothing lost, a tenth lost and 150 ms each way.
- **A joiner and whoever comes near** see the body at rest at once, from one word: nothing is
  played. A body out of a seat's sight is nothing to it, through the knowledge filters too.
- **The picture plays the fall on the clock the client shows.** A window that predicts steps
  its own simulation every frame while the tick it shows may stand still, so the tick the fall
  began at on that clock is settled once, when the word comes, and kept (`FallWord::shown_from`,
  `Fall::begun_at`); the swing and the rest follow on that clock. A client's own character that
  goes down is shown by the server's word, not predicted: the picture and the eye go with the
  head, and its prediction is not compared with the word once that came (the word's millimetres
  are not the server's bits). Proven in `net_pictures` with three stills side by side: in the
  swing the eye is down with the head (1.18 m from 1.65 standing) and the view rolled; at rest
  it lies on the ground (0.125 m), level, and nothing moves again.
- **A body whose head goes over the edge of the world** has no ground to lie on and goes on
  falling in its settling: the settling has no floor under the world. Seen in a test world at
  its edge, not fixed here.

### Size and risks

The simulation took 57 files, 9 of them new: `collapse.rs` and `fall_world.rs` in
`gamecraft-sim`; `gamecraft-world` (the character, its limits, `ModelClip`, the measured file of
format 2); the clip facts in `gamecraft-project` (`clip_falls.rs`, `skin.rs`, the retargeting
recipes); `gamecraft-engine` (`collapse_cmds.rs`, the readings, the catalogue); two scenes of
`gamecraft-wasmcheck`; tests and documents. The picture (`collapse_pose.rs`, the renderer, the
rig) and the network (the replica and its flag) are not begun. It divides into the simulation
(first), the picture, and the network.

- **A rigid box on stairs or a kerb looks like a plank.** Accepted here; it is what the ragdoll is
  for.
- During the swing an arm may enter a wall the box does not reach. Only the rest pose is promised.
- A clip whose feet travel gets a large box. `model.check` says so; packs should author in place.
- Mesh walls near many deaths: a box test that meets 65,536 triangles costs 3.7 µs since
  2026-12-27 (*Cost*), and 172 ms to build the shape once. The round that kills
  no longer costs beside them: its ray cuts through the placed triangles the simulation keeps
  (the same day;
  the flight of a death 16 triangles, of sixty-five at once 1.0 to 1.8 ms; *Cost*). What
  remains is the fall's own choice beside a dense mesh (5.2 ms beside a statue: 45,328
  triangles looked at).
- The engine ships no captured fall. The default character uses the engine's own until a licensed
  capture is found (open in `decisions.md`).

## Step 2: ragdoll

`style: "ragdoll"` starts as step 1 does and hands over to parts. Where a ragdoll cannot run, the
body falls as in step 1, so step 1 is its fallback and not thrown away.

### The parts

Eleven capsules and boxes from the canonical joints: pelvis, chest, head, two upper arms, two
forearms with the hand, two thighs, two shins with the foot. Ten joints. Masses are shares of
`mass_kg` from published body-segment tables. The lengths come from the model's joints at the
character's height.

| Joint | Kind | Limits, degrees (first numbers) |
|---|---|---|
| waist | cone and twist | swing 35, twist 25 |
| neck | cone and twist | swing 45, twist 50 |
| shoulders | cone and twist | swing 85, twist 45 |
| elbows | hinge | 0 to 140 |
| hips | cone and twist | swing 60, twist 30 |
| knees | hinge | -135 to 0 |

A cone's middle need not be the rest pose: a hip bends further forward than back, so its cone is
tilted forward by 35. Joints have a small friction, as a hinge motor at zero speed; the adapter's
cone gets the twist limit and the same friction per axis. Jointed neighbours do not collide.
The parts do not collide with each other at first.

### From the clip to the parts

The simulation needs a start pose, and it cannot take the picture's: that is `f32`, lives in the
renderer and depends on a crossfade. So the host hands over, with the clip facts, where the eleven
parts are at the fall's `handover_s` (default 0.25 s) and one tick before. The parts start there,
on the record's frame, with the speeds the two poses give, the body's own velocity, and the
round's push on the part it hit. The clip at `handover_s` is that same pose, so the picture has
almost nothing to blend: 0.1 s takes up the rest. Without a fall clip the parts start in the tick
after the hit from the stance's pose, measured from the file the same way.

A part that would start in a wall sends the body back to step 1's box.

**The round's push is small, and that is right.** Four grams at 900 m/s is 3.6 N·s: 0.045 m/s for
a man of 80 kg. A round turns a head or an arm; it does not throw a body. Running at 5 m/s is
400 N·s, so his own speed shapes the fall. `push` lets a game that wants more ask for it.

### Rest and the cap

It rests when all parts sleep, or after 600 ticks when every part is slower than 0.2 m/s: small
twitching must not keep it awake. The record then keeps the pelvis and ten rotations, and the
parts leave the physics. It settles again for the reasons of step 1; a round that hits a resting
ragdoll wakes it when a slot is free.

`physics.ragdolls_max` in the document, 0 to 32, default 8, is how many run at once. A death over
the cap falls as in step 1. A running ragdoll is never cut short for a new one: a visible body
would freeze. The cap is data of the world, not of a player's settings, because it changes the
hash.

### State and picture

| What | Where | Why |
|---|---|---|
| the parts' poses, velocities and sleep | simulation: hashed while they move | rounds hit them, doors stop for them, an agent can read them |
| the ten rotations at rest | simulation: hashed, kept by `character.lies`, sent | a body must not lie differently for whoever comes later |
| fingers, twist joints, spine between the parts, the blend | picture only | nothing acts on them |

**In a shared game** the server runs it. While it moves, clients within 50 m get the ten rotations
at ten a second beside the replica, 32 bits each: about 400 bytes a second per ragdoll, outside
the reliable channel. Eight at once are 3.2 of the 24 kB/s a client is given. Clients further away
see the clip on the moving frame. The rest pose goes to everyone in the entity's record, and the
picture blends to it over 0.2 s. In a rollback session every snapshot holds the parts; peers of
small sessions should set a low cap until the copy is measured.

**Dead before the viewer came near:** the rest pose from the record, nothing played.

### Cost

100 to 200 µs a tick for each running ragdoll natively and about 2.6 times that in wasm
*(estimate: eleven awake bodies, ten joints, about fifteen contacts)*. Eight are then 0.8 to
1.6 ms natively and 2 to 4 ms in the browser, of a tick of 16.7 ms. The default cap must follow
the measurement. At rest: about 500 bytes, and no solver.

### Changes

- **Data:** `style: "ragdoll"`, `physics.ragdolls_max`, `handover_s` in a fall, the ten rotations
  in `character.lies`; clip facts with the parts at the handover and in the stances.
- **Adapter:** a twist limit and joint friction for cones. `joint.add` may offer the twist
  (`twist_deg`), since it is a general capability.
- **Commands:** `collapse.push {entity, impulse_ns, part?}`, for a blast and for tests;
  `collapse.inspect` lists the parts, joints and angles; `physics.set` takes the cap. `work`
  counts ragdolls running and refused.

### Tests

1. All oracles of step 1 for every part, with 0.05 m.
2. **Joints hold:** in every tick the anchors are within 0.02 m of each other, and every angle
   within 5 degrees of its limits, over 100 seeded deaths and a fall of 10 m.
3. At rest within 600 ticks on flat ground, slopes up to 20 degrees and stairs.
4. Momentum: in the first tick without contact, the parts' momentum is the body's plus the
   round's, within 1 %.
5. No energy from nowhere: on flat ground no part rises above where the head began.
6. Handover: the parts' poses equal the clip's at `handover_s` within 1 mm.
7. Nine deaths with a cap of eight: eight ragdolls and one box, the same nine every run.
8. A pile of eight in a corridor, a door closing on one, a vehicle over one: finite, at rest.
9. Equal hashes: run twice, copied, saved, rolled back eight ticks; a scene `ragdolls` natively
   and in wasm.
10. A client's rest pose equals the server's, quantised, with 10 % loss.

### Size and risks

About 25 files, 3 or 4 new *(estimate)*, most of them those of step 1. The first commit is a
measurement: eight ragdolls natively and in wasm, with equal hashes. If it fails, the design
stops there and step 1 stands.

- **Jitter against limits** is the usual trouble. Four solver iterations may be too few; the
  corpses' world can have its own count without touching any other world.
- **Cone with twist** is untested on both targets. Fallback: a joint with three separate limits.
- Thin railings: a forearm at 5 m/s moves 8 cm a tick. The parts need the library's continuous
  collision, also untested for determinism here.
- Rollback copies grow by eleven bodies per ragdoll per snapshot.

## Rejected

| Alternative | Why not |
|---|---|
| **The ragdoll in the picture only**, on each player's machine | What most engines do, since their solver differs between machines. Here it does not. Each viewer would see another corpse, a round would miss the body on the screen, a still or an agent could not see where it lies (*Nothing is hidden*), and the renderer may not use the physics library |
| Only a clip, no physics | It cannot respect an edge, a slope or a door |
| Only a ragdoll, no clips | It hangs on the hardest step, has no fallback over the cap, and a body without any muscle drops like a sack |
| The room test in the renderer | Two hosts would choose two falls, and the shot capsule could not follow |
| A corpse as an ordinary `body` entity | A character may not be a rigid body; a second entity would split its name, inventory and health |
| The main physics world | *The corpses' world*, above |
| A physics world per corpse | The solids would be built again for each |
| The library's multibody joints | They cannot stretch, but nothing here uses them, and their determinism between targets is unproven. The first thing to try if jitter wins |
| A pushed-up impulse per round by default | Wrong by two orders of magnitude; a game can ask for it |
| Removing corpses after a time | A game's choice, by a trigger on `came_to_rest`. The engine's cost at rest is close to nothing |

Where determinism makes us differ from common practice: the choice of the fall and the ragdoll are
in the simulation, the start pose comes from the file and not from what was drawn, and the cap is
data of the world and never follows the frame rate.

## Order of work

1. The shot capsule of a character that is down follows how it is drawn, on its side, in every
   world, with `collapse` or without (done 2026-12-25; it moved the hash of worlds with a
   character that is down, each cause named with its pin).
2. Deathfall: simulation, then picture with the engine's own fall, then clips, then network.
3. The measurement of eight ragdolls in both targets.
4. Ragdoll: the adapter's joints, simulation, picture, network.

Later: dragging a corpse, parts that collide with each other, a ragdoll that floats, a shoved
living character that stumbles.
