# Decisions

Decisions taken, newest first, each with its reason; then the open ones. The developer steers the
product and the architecture and leaves how it is built to the orchestrator (2026-11-18): an
implementation decision is taken by the orchestrator, written down here with its reason, and
stands until the developer overrules it. A fork in the architecture or the product goes to the
developer as a recommendation.

## Taken

### 2026-12-21, afternoon: Ridgeback Run's driver brakes for the jump only; the lap is 122.7 s in the rain

The card *softening by ground* (`design/run-water.md`, *How much a soaked ground gives way*)
let the driver of the example be tried again without the slow zones of the morning
(`tools/drive.py --wet-zones`), with the real engine in the loop. The engine's change moves
no pin of the example: its gravel road is the engine's firm gravel, with no soft ground to
soften, and the mud of its hollow keeps the 0.5 it had. Measured on that engine:

- slowing nowhere (`none`): the car leaves the road in the dip after gate 4, at 64.8 s;
- the jump only (`jump`, 6 m/s at the take-off): won in 122.7 s, all eight gates, no penalty;
- the hollow only (`hollow`, 10 m/s through it): won in 119.5 s: the car comes at the take-off
  at 12 m/s and flies over the dip;
- both, the morning's driver: 125.8 s.

Decided within the card, as its brief asked (keep a zone only where the lap is not won
without it):

- **The jump's zone stays; the hollow's goes.** The jump is what fails. The hollow is taken at
  its corners' speed with the wheels 2 to 4 cm deep in soaked mud. The hollow's zone won the
  faster lap, but through the speed it leaves the car at the take-off, which depends on the
  whole run before it; the jump's zone was measured in the morning to hold at every speed
  through the hollow.
- `playthrough-wet.json` is the jump-only drive; `RIDGEBACK_WET_HASH` is re-pinned
  (`tools/pin.py`) and the play ends at 125 s. The dry lap, the two lost races, the play from
  the project and the two wasmcheck scenarios keep their hashes. Rain is still the slower
  lap: 122.7 s against 94.0 s dry.
- **The orchestrator may overrule this**: the morning's driver is one switch away
  (`--wet-zones both`) and its playthrough is in the history (84065d9).

Why: rule 3 (the pin moves once, with the reason: the driver changed, not the plant), rule 11
(the race is won, not the test weakened).

### 2026-12-21: The water on the ground runs downhill in every direction, and a step is found before it is made

The flow of `design/run-water.md` (*The flow*) went, in a step, from every held cell to its
east neighbour and then to its south neighbour, in place, and only from the cell's own higher
surface. No cell looked west or north. So water whose way downhill lay west or north never
moved, a puddle spread east and south only, and a pit shaped like an L, or any hollow whose low
cell lay north or west of a wet one, never levelled: the result depended on how the map was
turned. Wet dig found it on the way (`briefs/2026-12-11/wetdig-report.md`, *Remember*: an
L-shaped pit stays uneven, and a "settles flat" oracle needs a west-to-east row). The card
`runoffdirs` (branch `fix/runoff-dirs`) fixes it. Decided by the orchestrator (2026-12-21):

- **The exchange over a face is the same both ways.** For every face between two neighbouring
  cells the water goes from the higher water surface to the lower, whichever side of the face
  it is on. The law is as it was: Chézy of the giver's ground, the mean depth to the power
  three halves, the half-that-levels cap, the film, the lip and spill and `RUNOFF_CELLS_MAX`.
- **A step is found before it is made.** Every face's transfer is computed from the state at
  the start of the step; what a cell would give over its faces is limited to what it holds,
  each face carrying its share; then every transfer is made. Nothing a cell receives in a step
  is given on in it, so water moves at most one cell a step (before, what a cell had received
  from the west and the north was given on east and south in the same step). A face between
  two held cells is looked at once, by the cell with the lower index, and each transfer depends
  on the start-of-step state alone, so the order of the cells changes no number: the sums are
  made in one order on every run.
- **The work doubles at most.** A step is at most `RUNOFF_CELLS_MAX` cells with their four
  faces (two a cell between held cells), and its lists are kept from step to step.
- **Chosen over** a second and a third sweep (west and north after east and south), whose
  result depends on the order of the sweeps and of the cells in each; over Gauss-Seidel in four
  directions, which is the same fault; and over a flux state per face (virtual pipes: a second
  state in the hash and a relaxation factor the scene sets).
- **Pins moved once, with their reason, in a commit of their own.** `run-water`: 30 of its 32
  hashes, from tick 60 on, and its reading of the water on the ground at tick 1560 (15.151 m³
  before, 14.676 m³ now: the spring's water and the pour spread west and north too and run off
  every edge of the terrain). `wet-dig`: 20 of its 22 hashes, from tick 120 on (the first
  checkpoint after the rain's water is over the film and flows between cells the sweep visited
  one visit apart), and its readings: 4.676 m³ in the pit (2.625 before), its surface 87 mm
  up (45), 291.826 m³ on the ground (309.348: 17.5 m³ more ran off the west and the north
  edges too). No other pin moved: `surface-dries` lies at one depth over its 256 cells (one
  sweep a step), and in the rain lap of Ridgeback Run no cell reaches the film (mud takes
  5e-6 m/s once soaked and grass 1.5e-5, so two minutes of the heaviest rain leave under
  2 mm), so nothing flows there: `RIDGEBACK_WET_HASH`, the test of the rules, the dry laps and
  the wasm scenarios of the example are as they were, and the lap was not driven again.
- **One oracle of before measured the one-way flow, and one scene of before is deeper.** The
  pond's oracle counted 1.7 of 2 m³ in the pond in thirty seconds, which the cell poured on
  sent half of at once by giving east and south only: it says more than half (1.40 m³
  measured), as its comment always did. The bowl of the two levelling oracles is two metres
  deep instead of half a metre: sixteen cubic metres at once stand a metre deep in the cell
  poured on, half a metre over the old rim, and once the flow looked west and north too they
  slopped over it. The oracles keep their one pour and all they said, rather than pour a
  cubic metre at a time. Nothing else was weakened: the flatness, the closed form, the dam,
  the slope, conservation, the bounds of the wet-dig oracles and the scenes through the
  commands are as they were and pass.

Why: rule 3 (the step's result follows from the state alone, in the same bits on every run,
natively and as wasm: nothing in it depends on an order of cells or of sweeps), rule 11 (the
oracle is the physics: a mirrored world gives the same water; the oracles that measured the
one-way flow are restated with their reason, not deleted), rule 18 (the work is counted: four
faces a cell at most, and no allocation in a step).

### 2026-12-21: The water on the ground reads the ground a dig moved again, under the cells over it and no others

Spoilbank's step 3 left one thing open: water in a moved terrain's new hollows did not follow
a deformation. The layer of `design/run-water.md` keeps the ground under each of its cells,
and read it again only all over, on a take-over that rebuilt the ground. So a command's dig
(`soil.take`, `soil.put`) was followed the same tick, at the price of a read under every held
cell; and a tool's tick, which moves the soil layer in place (`World::reground_soil`) and
never takes the world over, told the layer nothing: a bucket's cut and a blade's ridge went
unseen until something else refreshed the layer, and the water stood in the air or was
walled in on paper. Decided by the orchestrator (2026-12-21):

- **`gamecraft-world` names where the ground moved.** `HeightField::moved_from` compares the
  field before with the one after, tile by tile over the tiles computed again
  (`Ground::tiles`), and gives the bounding rectangle of the samples whose height or weights
  differ, grown by one cell: a sample carries the four facets round it. The same two fields
  both paths already hold; nothing is kept from one tick to the next.
- **The layer reads its cells over those rectangles, by their index.** `Runoff::ground_moved`
  looks up the cells whose centres lie in each rectangle and reads only those: the work is
  the cells over the moved ground, not the cells the layer holds. A whole read stays for a
  whole take-over, a changed terrain, respaved surfaces and a `water` that came, moved or
  left, where nothing can say where to look.
- **A cell that is read again keeps its water**, as deep as it was, on the ground as it is
  now: dug under, the water runs on from the new floor; filled under, it rides up and runs
  off. Spilt is only what left the terrain or came under a water, as before.
- **The count is the proof.** `Runoff::ground_rereads` says how many cells were read again
  since the layer was made: one for a dig under one of sixteen puddles, none for a dig under
  dry ground, three for the pit a cloudburst stood on (`wet-dig`). It is in no hash and in the
  state of nothing, so no pinned hash moved; the `wet-dig` scene pins the new path natively
  and in wasm.
- **Chosen over** reading every held cell each time a tool digs (the cap's work, 32 768
  cells, sixty times a second for one bite), dirty flags on the height field (the field is
  shared between a session and its simulation, and a flag per sample is a second field to
  keep in step), and a take-over per tool tick (it would make and unmake every body).

Why: rule 2 (the ground is derived from the document and the layer follows it, never the
other way round), rule 18 (work counted: the reads are the cells over the moved ground),
rule 3 (nothing in the state changed, so every pin stayed).

### 2026-12-21: A character that walks straight or is driven by input is held back too, and the engine only says so

M7's open point of *Held back by what the mesh does not know* (`design/navigation.md`;
2026-12-06): the finding was made only in a character that avoidance gives its course, so one
that walks straight (an order without `path: "nav"`, a guard going back to its post), a
player's character and an agent's stood against a wall or a parked machine for ever without a
word: rule 4. In `gamecraft-sim` the finding (`held_back.rs`, with one measure more); in the
engine nothing new: `held.rs` leaves them alone.

- **One measure serves every way of walking.** What a character that does not walk the mesh
  set out to do is the velocity its input asks for, as the posture it reached in the tick, its
  load and the water it stands in leave it (`motion::Stepped::wanted`), without the flow that
  carries it along: a body that only stands in a stream set out to do nothing. The progress it
  made along it is held against a quarter of it, tick by tick, as for the mesh. For a straight
  walk that velocity points at the goal (`Mind::go` turns the input towards it), so it is the
  progress along the line to the goal; for input it is what the stick asks for. Chosen over a
  second measure along the line to the goal: it is the same number.
- **The rule is the behaviour's `held` block, else the engine's second**: a character without
  a behaviour is held at the sixtieth tick without progress. `tries` counts for a character
  that walks the mesh only.
- **By what**, as for the mesh: the character with the right of way whose disc touches its
  own, else the first solid its step was pushed out of, else nothing (`unknown`: deep water it
  cannot swim in, a slope too steep, the edge of the terrain).
- **The engine only says so, for a straight order as for a player's input.** `nav.held` is
  raised and `sim.state`, `entity.get` and `gm.overview` say it, with `tries` 0; nothing is
  sidestepped, replanned or failed. The brief left two choices for a straight order: to follow
  the tries rule, or to say so and fail per `tries`. Neither was taken. A straight order
  promises no way (a straight line, pushed out of solids) and has no plan in hand to plan
  again, over a mesh it did not ask for. Failing would stop patrols and guards that get round
  by themselves today: a straight walker often slides along what it touches for longer than a
  second before it is past it, which the finding cannot tell from standing for good. A player
  decides for a player's character. The event and the reports give a script or the game master
  what it needs to order again with `path: "nav"`, or somewhere else; the reason of a failed
  order would also belong in `gm.order`.
- **`walks_the_mesh` is not hashed.** The hold says whether it was found in a character that
  walks the mesh, and the engine reads it. It follows from the behaviour's `path` and from what
  the character set out to do in the tick, so it is not in the state hash, and the four pins
  of the engine's `held.rs` stand. A world where nobody is held back hashes as it did.
- **One list of pins moved, on purpose**: `trimesh-walls` of `gamecraft-wasmcheck`, from its
  third second (9 of its 11 native pins), because two of its three walkers, driven by input,
  walk into the walls of an L and go on walking: held by the Ruin from a second after they
  reached it. The scenario now checks that, natively and in the browser. Nothing else moved:
  the simulation's suite, the engine's (`hash_pins` and `held.rs` among them), the rest of
  `gamecraft-wasmcheck` (its playthroughs included) and the CLI's `prototypes`, `projects`
  and `tumble`.
- **Proven by** `held_back.rs` of the simulation's `it` suite (on open ground and standing by
  choice never held; held by the wall after the engine's second, at the sixtieth tick without
  progress; a straight walk held after its rule's seconds, 0.5 and 1; a hold over after as
  many good ticks as it took to begin) and three tests of the engine's `held.rs` (a straight
  order and a player's character held by a wall, a `nav.held` trigger hearing of it; no plan
  handed, no order failed; two hashes pinned).

Why: rule 4 (nothing is hidden: an agent playing a character learns from the state that it is
stuck), rule 6 (a running world takes the same commands: a game master reads it in
`gm.overview` and orders again), rule 3 (nothing moves where nobody is held).

### 2026-12-21: Ridgeback Run's rain race is driven again for run-water's soaked mud; the engine's rule stays

The merge of feat/run-water (batch25) left two tests of `apps/gamecraft-cli/tests/prototypes.rs`
red: the recorded lap in the rain was no longer won (`ridgeback_run_is_won_in_the_rain_by_its_own_playthrough`,
`ridgeback_run_s_rules_are_a_penalty_a_reset_and_a_time_per_weather`). The cause is in the
commits, not in the merge: run-water's `aa06106` makes every tyre read the runoff cell under
it, and soft ground that the cell soaks is half as strong (`SoftGround::softened`: `k_c`,
`k_phi` and the cohesion times `1 - SOIL_SOFTENING * wetness`, 0.5), where before the rain
only lowered the friction and nothing sank deeper. It is what `design/run-water.md`, *Grip
and footing*, says, and the README of the example always said the rain race is harder. The
road of Ridgeback Run is gravel and the hollow between gates 2 and 3 mud, under a rain of 1.0:
the recorded car, driven at the pace of the lap of 2026-12-10, ran wide out of the hollow and
off the road, and the driver as it was then went off after the landing of the jump. Decided
by the orchestrator (2026-12-21):

- **The engine's rule stays; the example adapts.** `tools/drive.py --wet` brakes for the mud
  of the hollow and for the jump before gate 5 as for a corner, at 10 m/s through the hollow
  and 6 m/s at the take-off (`WET_HOLLOW_MPS`, `WET_JUMP_MPS`), and for nothing else. Measured
  on the merged engine: through the hollow at 10 m/s the lap is won at every speed at the
  take-off from 4.5 to 6.5 m/s, and from 7 m/s the car lands on its side or roof in the dip;
  at 6 m/s there it is won at every speed through the hollow from 8 to 20 m/s.
- **Recorded again, and re-pinned once.** `playthrough-wet.json` is driven with the real
  engine in the loop, the same driver: won in 125.8 s with all eight gates and no penalty, for
  116.6 s before. `RIDGEBACK_WET_HASH` is written by `tools/pin.py` and the play ends at 128 s.
  The dry lap, the two lost races, the play from the project and the two wasmcheck scenarios
  keep their hashes. Rain is still the slower lap: 125.8 s against 94.0 s dry.
- **Chosen over** weakening the rule, changing the ground or the rain of the course, and
  leaving the two tests red. A gravel road should drain and barely soften where mud and clay
  do: that softening by ground type is a later card, not this one.
- **Left for the developer:** whether a player's lap in the rain is fair at the jump, where
  the driver now lands in the dip from 6 m/s at the take-off and rolls from 7 m/s.

Why: rule 3 (the pins move once, with the reason: a changed plant means a changed lap, as on
2026-12-10; nothing moved that the plant does not explain), rule 11 (nothing weakened: the
race must be won, not the test), rule 16 (the mechanism is the engine's, the lap is the
example's).

### 2026-12-21: The trunk of every standing tree stops a round, health or no health

The rule of 2026-11-27 (*A ray hits a plant as a trunk, and only when asked*: the simulation's
own rays never hit plants, so the hashes stay) is lifted for **rounds in flight**, and the
opt-in of 2026-12-20 below (a plant opts in by its `health`) with it; the question that entry
left for the developer is answered: every trunk. Decided by the orchestrator (2026-12-21;
`design/physics.md`, *Felling and breaking*; the card `alltrunks`):

- **A trunk is cover.** A round stops at the trunk of every standing plant that has a trunk of
  its own (`felling::trunk_of` gives one: a tree, a conifer, a palm), health or no health, the
  column `query.raycast` reports with `plants: true` and the body a felling makes. Why:
  realism; most engines and every realistic shooter do it, and Salvo's rule is realism first.
- **The hit is against the plant; damage only where there is a `health`.** A plant without
  `health` (every tree of every example) takes the hit and is not damaged: a `hit` event with
  the plant as `target`, no material and no depth, and nothing else (no `down`, no
  `plant_felled`; `Sim::at_stake` notes only what has a `health`). One with a `health` is as on
  2026-12-20: the hit takes its health down, and the round that uses it up fells it, by the
  shooter.
- **Unchanged.** The crown above the trunk's top, leaves, shrubs, grass and hedges (no trunk of
  their own) and a plant of a species the simulation was not handed let a round through; a
  felled tree is hit as its stump's `shape` and as the body its trunk became. The rays of sight
  and hearing pass through every plant as before (what a crown hides is the vegetation's), and
  the queries still hit plants only with `plants: true`.
- **No pinned hash moved, so none was re-pinned.** Every pin whose scene has rounds among trees
  was checked for a round that ends on a trunk: none does. The Skirmish playthrough fires at
  characters along lines no trunk crosses (0 `hit` events on a plant, 60 s), the directed
  Skirmish journal and the gm-scenario journal likewise, and Lantern fires no round at all
  (no launcher in its world). The wasmcheck scenes, the engine's and the sim's pins stand.
  Why the hashes moved for 679db0e and not now: its trunks also blocked characters and sight
  and entered the state hash; a trunk that stops a round changes nothing until a round meets
  one.

### 2026-12-21: An actuator ramps its speed, half a second to it unless the joint gives an acceleration, up and down alike

Hydraulics (Spoilbank's step 2, part a) first drove a joint by commanding its speed in one
tick. The library's force-based motor then gave its whole torque until the joint was within a
creep of that speed, so a light joint was at full speed in a tick and whatever lay loose on it
was thrown: in the `hydraulics` scene a crate left a flat bucket whenever the arm's joints were
ordered together, and a stick between the boom and the bucket swung the bucket 14 degrees at the
boom's stop (measured 2026-12-20), which is why the scene had lost its stick. The orchestrator
decided that actuators get an acceleration limit, as engines give theirs (`design/physics.md`,
*Actuators*).

- **The data.** `accel_dps2` on a hinge's actuator, `accel_mps2` on a slider's: optional, above
  0 and at most the top speed in one tick (`JOINT_ACTUATOR_ACCEL_MAX_DPS2`,
  `JOINT_ACTUATOR_ACCEL_MAX_MPS2` in `limits.rs`). Left out, the actuator ramps to its speed in
  `ACTUATOR_RAMP_S` (half a second): twice its speed, in degrees (metres) per second squared.
  Written to the document only when set.
- **The law** (`gamecraft-sim`'s `actuators`). The speed asked of the joint moves from the last
  one asked by at most the acceleration over a tick, up and down alike. What the ramp moves
  toward is what closes on the target in six ticks, at most the actuator's speed, and no more
  than it can stop from in the way left: from speed *v*, `v² / (2 a)` for an *a* that is the
  lesser of the ramp and what the joint showed at its limit, a fifth held in reserve. The
  braking bound of 2026-12-20 stays as the floor for a joint that cannot follow its ramp (a ring
  of 1000 N·m under a 3 m boom: its test is unchanged). The speed last asked is kept from tick
  to tick and is in the state hash. A joint is told whenever the ramp carried the speed asked:
  told only outside the band, a ramp slower than the band never moved (found with 6 degrees a
  second squared).
- **Measured** (2026-12-21). A 300 kg boom with 6000 N·m under its load of 4414: 10 degrees a
  second in its tenth tick, 30 in its thirtieth, 7.5 degrees of the way by then (15 before); it
  reaches 40 degrees within half a degree at tick 98 to 114 (94 before). The `hydraulics` scene's
  excavator has its stick back: with the boom and the bucket ordered together the bucket's tilt
  is at most 0.7 degrees, with the stick and the bucket 0.5, and 2.8 for a moment as the arm
  wakes at the ring's start; the crate stays on the bucket through the swing, the lift and the
  curl. The scene's pins moved with it and were re-pinned in one commit; no merged pin moved,
  actuators being on this branch only.
- **The cost.** Every arrival is later by the ramp (half a second to the speed, and the slowing
  down over the way left); the timing oracles say so, and a machine that must start more gently
  gives its joints a smaller acceleration, as data.

Why: rule 3 (the speed last asked is state and is hashed), rule 8 (the ramp time and the ceilings
are named constants), rule 11 (the oracles: the closed-form arrival, the bucket's tilt read every
tick), rule 16 (the mechanism is general and on any joint; the machines are data), rule 17 (the
picture from beside the arm was looked at).

### 2026-12-21: An actuator holds under its load: the chain is counted, the motor's row is bounded, and the load is asked on top of the speed

Two defects of the day before (the tool-dig excavator, `tests/it/actuator_hold.rs`): a stick
ordered on under a laden bucket swung up to 25 degrees past its order, and with the boom
moving alone crept 16 degrees short. Both came from the library's motor row counting the two
bodies of its own joint only, each about its centre, and from how the servo was built on it:
a stiff damper (the limit over the creep) whose impulse grew from one substep to the next by
the warm start, and a running estimate of the speed lacked that was added to the speed asked.
The brief offered two ways (`briefs/2026-12-11/actuators.md`): count the chain's effective
inertia, or drive a position target with a speed limit and a deceleration ramp. The
orchestrator took the first, with the load fed forward; the ramp and the curve of 2026-12-21
stay.

- **The row's damping** is `own / substep` (`JointInertia::row_damping`): the impulse's fixed
  point is `own × error` and each of a tick's four substeps moves half of what is left, so the
  row gives three quarters of it over a tick (`ROW_REACH`) and nothing accumulates. With the
  limit over the creep it rang on every chain lighter than 1250 kg·m² for 150 kN·m.
- **The chain** is weighed every tick (`Physics::joint_inertias`): the bodies below the joint
  as one piece, what gives way above within a tick (every body about its own joint's anchor: at
  one iteration a substep a locked axis gives like a pivot), in series (`effective`); and the
  same over many ticks (`long`, nothing above giving but a free joint). The speed asked of the
  row is scaled by `0.5 × effective / own`, at most 8 (`SUBSTEP_GAIN`, `TARGET_SCALE_MAX`), so
  the chain closes three quarters of what it lacks in a tick, laden or empty.
- **The load** is asked on top of the speed, each as the speed the motor sags by under it:
  the chain's weight (`Physics::joint_gravity`) and the integral of the speed lacked
  (`Kept::push`: a tenth of what the row gives for the lack a tick in, four times that out
  when the joint goes faster than asked, kept at the limit). The integral is in the state hash
  in the place of the droop estimate.
- **The curve** closes on the target in `APPROACH_TICKS × sqrt(long / effective)` ticks
  (`Kept::approach`): the row's gain is bounded by what it moves in a tick, so the loop is
  damped in proportion; 6 ticks for a boom on a slew, 36 for the tool-dig boom.
- **Way round.** A hinge more than half a turn from its order goes the way that reaches it:
  inside its limits when they are narrower than a turn, the shorter way when it has none, and
  the positive way within a hundredth of a degree of half a turn (`WAY_TIE_DEG`: the solver
  rests a hinge at -90.0004).
- **Measured** (2026-12-21). The stick holds within 0.5 degrees while the boom lifts under
  the laden bucket and for two seconds after; within 0.5 through the dig; within 1 degree as
  the boom tears the bucket out of its ridge, the boom within a degree of its order; a stick
  ordered 60 to 100 under the load ends within 0.5 and never passes by more than one. Every
  actuator test of 2026-12-20 and 2026-12-21 stands unchanged. Rejected the same day, each
  measured: a flat scale for every joint (the bucket's row shakes the arm from 4), the chain
  counted whole with nothing above giving (the tool-dig boom at scale 8: its speed reads
  ±150 degrees a second while it moves 30), the integral at half the row's give (half a degree
  every 45 ticks), an estimate of the load fed from the motor's own output (settles where the
  output equals the load and the joint never picks up its curve), and a lower integral gain
  with the curve unsoftened (the lift's overshoot of 1.9 degrees becomes a swing of 3, then 5,
  every 80 ticks). The hydraulics and tool-dig pins moved and were re-pinned in one commit.
- **The cost.** A heavy chain comes in more slowly (36 ticks of time constant for the
  tool-dig boom against 6 for a boom on a slew), and the motor is told again when the load's
  estimate moves its target by more than the band, not only when the order does.

Why: rule 3 (the integral is state and hashed; the rest follows from the bodies), rule 11 (the
oracles: the stick's angle read every tick through a lift, a dig and a release), rule 18 (the
chain is weighed from the bodies the solver already holds; no extra iteration), rule 19 (all of
it in the adapter's `joint_inertias` and the simulation's `actuators`; the library is
unchanged).

### 2026-12-20: A round meets the trunk of a plant that has a `health` component; every other plant stays as it was

The felling events left it open whether a round should meet a standing tree's trunk: the
projectile's cast passed every plant through (`ray::strike_in` with `no_plants`), so a tree as
the flora draws it could not be shot down, only a plant given a `shape` of its own. The card
that closed it opened from "a trunk stops a round today", citing 679db0e; that was found wrong
before anything was built: the trunk blocking of 679db0e was on purpose not taken back into the
integration line (the merge 2da0a29, by the decisions of 2026-11-27 and 2026-11-28 below), so
a round passes through every trunk. Decided by the orchestrator (2026-12-20;
`design/physics.md`, *Felling and breaking*):

- **A plant opts in by its `health`.** A round stops at the trunk of a standing plant that has
  a `health` component: the hit is against the plant, by the rule of every hit, and the round
  that brings its health to 0 fells it (`plant_felled` with the shooter as `who`). The trunk is
  the column `query.raycast` reports with `plants: true` and the body a felling makes
  (`felling::trunk_of`).
- **A plant without `health` is passed through by rounds as it always was.** The decision of
  2026-11-27 stands, with the one exception above. Why: no world without such a plant changes,
  so no pinned hash moved (no example and no wasmcheck scene gives a plant a `health`); and a
  tree that can be shot down and a tree that stops bullets are one opt-in, which a pack gives
  with a health a round can use up. A tree is felled by sustained fire only where the pack
  gives it a low health: data, not an engine default. **Superseded 2026-12-21:** every trunk
  stops a round, health or no health (*The trunk of every standing tree stops a round*, above).
- **A trunk hit is a `hit` against the plant, not a new kind of event.** While the tree stands
  its trunk is not an entity but a column derived from its species and growth; the engine does
  the same for a breakable (a `hit` against the crate, then `entity_broken`).
- **Left for the developer:** whether every trunk should stop a round, health or no health
  (cover behind trees, realism). That reverses the decision of 2026-11-27 for projectiles and
  moves the Lantern and Skirmish golden hashes and the directed Skirmish journal, as 679db0e
  did; it is a card of its own.

### 2026-12-20: A felling and a breaking are events, said on the tick of the cut; a trunk at rest is a third

The approved felling and breaking (`design/physics.md`, *Felling and breaking*) left one thing
open: a trigger could not wait for a tree to go down or a crate to break. Decided by the
orchestrator:

- **`plant_felled` is said on the tick of the cut, not of the impact.** A trigger wants to
  know that the tree is going down while it goes down (to clear the road, to start the
  scream, to count the day's trees); the landing is a moment of the physics, seconds later
  and not the same tick on every trunk. A round that uses up a plant's `health` says it after
  that round's `hit`, in the tick of the hit.
- **`trunk_landed` is an event of its own, and has no `who`.** A trunk comes to rest by the
  physics, nobody's doing (as a limb lost); it is said on the tick the trunk first sleeps, once:
  the list a felling or a hinge fills in the simulation holds each trunk with its plant until
  then, so the tick never walks the world to find the plant of a body. A state a document
  brings is never an event; a trunk a saved world brings still hanging says its landing in the
  run that brings it to rest, because that happens in that run.
- **`entity_broken` keeps the `name` of what broke.** The entity is gone when the event comes,
  and a trigger's `target` is an entity reference: the document's validation refuses a `tag:`
  reference for it (it cannot name what no longer exists), and the match takes an id or the
  kept name, never an error.
- **`plant.fell` and `entity.break` take an optional `who`**, the character that does it (else
  the game master), as a shot's event carries its shooter. A `who` that is no character is
  refused, naming it.

### 2026-12-20: A kept world keeps who sits in which seat, as a field of the character

Roadmap M2/M4 (`design/physics.md`, *Seats*). The orchestrator's decision, after the tyre-flat
and vehicle-wear work each found a driver of a kept world standing beside the car. Decisions:

- **`seated {vehicle, seat}` on the `character` component, written by `sim.stop {keep: true}`
  and read by `sim.start`.** A seat was run state only (`Body::seated`), so a kept or saved
  world began with nobody seated; engines keep occupancy in a save. Chosen over a field on the
  seat (an `occupant`): the document then could not say a vehicle or a seat was gone, the two
  faults a hand edit makes, and the `character` component already carries what a run leaves
  (`transfers`) and travels with every format (layers, prefabs' overrides, the cooked form)
  where a field of the entity itself does not. The seat is named by id, never by its place in
  the list (rule 7).
- **While the world plays the running document has none of it.** The seat is the run's from the
  start on: a `vehicle.set` that takes a seat from under its occupant stands it where it was,
  as ever, and is not refused for a stale field; `entity.get`'s `seated` is the simulation's.
  The field is taken out of the document at a take-over, before the still hash is taken, so a
  kept world hashes as the same world without the field and no pinned hash of any scene that
  keeps nobody moves. A character whose body a take-over makes (everybody at a start, a
  character that joins a running world) takes the seat its document names; one the running
  world already has keeps the seat the run gave it.
- **No `entered` event, and at rest.** Nobody got in: the seat is where the run left the
  character, posed as `vehicle.enter` poses and seen from the seat's `eye` or `cushion`. The
  velocities, the engine's rpm and the suspension start from rest, as any kept world's do
  (the wear work's rule 4).
- **The `vehicle-wear` wasm scene no longer seats its driver again after the keep.** Its pins
  moved once, in the commit that made the scene so, with the reason: the kept document has the
  seat, the kept world's tick 0 has its rider, and its run has one event fewer.

Why: rule 2 (the document keeps the result of a run where the session says so, and a seat is
part of where the run left the world), rule 4 (a kept seat is asked for as any field is,
`entity.get`), rule 6 and rule 12 (a hand-edited seat is refused by name: a vehicle that is
gone, a seat the vehicle has not, two characters in one seat; never a panic).

### 2026-12-20: A tyre that runs out of air is an event about the vehicle, said once on the tick it happens, with nobody acting

Roadmap M4, the follow-up of the vehicle wear (`design/physics.md`, *Vehicle damage*,
*Events*). Decisions:

- **`vehicle_tyre_flat {target, zone, wheel}`, and no `who`.** `vehicle_disabled` keeps its
  meaning (a zone reached no health): a punctured tyre goes flat while its zone keeps its
  health, so a trigger had nothing to wait for. The round that opened the tyre is not named:
  it may have landed minutes before, or in a run that was kept, and the shooter may be gone.
  Chosen over naming the shooter of the last `vehicle_hit` on the zone: that would be a guess
  from history the simulation does not keep, and wrong for a kept world. Like `limb_lost`, the
  event has a `$target` and no `$who`; the trigger's form is `{"event": "vehicle_tyre_flat",
  "target"?}`, and a `who` filter or a `$who` in its `do` is refused by name.
- **Said once a running-out, not once while flat.** The simulation keeps no flag for it: the
  vehicles' step sees a tyre with air before the tick and none after it (`VehicleDamage::has_air`
  around `step`) and hands it to the simulation (`Physics::take_flat_tyres`), which says it in
  that tick, before the landings of the tick. So nothing enters the state hash and no pinned
  hash moves; a repair, a `vehicle.set` that gives the tyre air, and a kept world that starts
  with air each set up the next running-out, and a kept world that starts with no air is not
  said: it ran out in another run, and `flat` says what it is. A tyre that went flat because its
  zone has no health kept its air and had none to lose: `vehicle_disabled` alone says it.
- **The oracle is the closed form of the leak.** The event comes on the tick the leak's first
  tick plus the air over the rate, in ticks, less one: 220 kPa at 20 kPa/s is 660 ticks of
  leak, the event 660 ticks after the round was booked (the leak starts the tick after the
  booking). The stepping arithmetic (a subtraction of the rate a tick) reaches none on that
  tick too, to the bit, natively and as wasm: the sim test states it, and the `vehicle-wear`
  scene of the wasm check pins it with the air a kept world starts with.

Why: rule 1 (a running world raises what a rule can act on: a game master or a pack mends a
tyre, or a mission notices it, the tick it happens), rule 4 (nothing is hidden: the running-out
is an event as the disabling of a zone is), rule 3 (no state added, so no hash moves), rule 7
(the event names the vehicle by id and the zone by name, and the wheel as the component does,
by its place in `wheels`).

### 2026-12-20: Water on the ground is a layer of storage cells over the height field, state of the run, and the rain comes only through its sweep

Spoilbank step 3, the brief `runwater` (`design/run-water.md`). In `gamecraft-world` the data
(the `runoff` section, the `runoff_source` component, `soak_mps` and `manning_n` of a surface,
their ranges and defaults), in `gamecraft-sim` the layer (the module `runoff`), in the engine
`water.pour`, `water.source`, `runoff.set` and `query.water_depth`, in `gamecraft-wasmcheck`
the scene `run-water`.

- **Storage cells, not the shallow-water equations or virtual pipes.** One volume and one soil
  wetness per cell of a grid counted from the origin (`cell_m`, 4 m by default, 32 768 cells
  at most); each cell gives to its east and its south neighbour by Manning's uniform flow from
  the state of the moment, never more than half of what would level the two (Bates and De Roo
  2000; Horritt and Bates 2001), so a step is a sum per cell in a fixed order, conserved by
  construction and stable without a Courant limit. Chosen over virtual pipes (Šťava et al.
  2008), which need an iterative solver a tick cannot bound, and over a solver of the shallow
  water equations, which is neither portable nor bounded. What is lost: waves, momentum and a
  current in a puddle.
- **`h^(3/2)` for Manning's `h^(5/3)`.** The flux is `cell_m * (Chezy / n) * h * sqrt(h * dh /
  cell_m)`: powers are the one transcendental the deterministic core refuses, a square root it
  has; the two agree at 5 cm of water (`CHEZY_PER_MANNING`, the reference depth 5 cm), and a
  puddle of centimetres flows a little slower than Manning says. The limits are Horritt and
  Bates's half-that-levels rule.
- **The rain comes only through the sweep.** At most 256 cells are visited a step, in a strided
  order that is a permutation of the terrain's cells (every cell once per sweep, consecutive
  visits scattered by a stride near 0.618 of the count), and a visit gives the rain of a whole
  sweep: to a cell the layer holds as on a pond, to dry ground only where the ground cannot
  take it (Horton's infiltration excess, by the material's `soak_mps` and the ground's
  wetness). A first build rained on every held cell every step *and* through the sweep, and
  counted 47 % too much; the `run-water` scene and `gamecraft-sim`'s sweep test now check that
  a sweep gives exactly the rain's depth over the terrain.
- **The layer is state of the running world** (AGENTS.md rule 6): hashed under
  `HASH_MARK_RUNOFF` only while it holds water or a soaked ground; the document keeps cells
  only where nobody plays (`water.pour`, a hand, a kept run), and a running world takes the
  document's cells over at once and clears them. The ledger (`given = on grid + in soil +
  percolated + evaporated + spilled + refused`) is not hashed: it is the past.
- **A cell under a `water` component is not held**, and water that reaches it is spilled: the
  water component is the truth where it stands (wading, swimming, sight, rounds). The
  terrain's edge and such a cell are a drop a metre deep (`LIP_DROP_M`), so water runs off an
  edge as down a bank and not as over a level lip, which left a film of a centimetre standing
  after a minute.
- **The defaults are the game's clock.** A soil store of 2 mm (a loam is soaked by a puddle in
  two minutes, mud in seven), a loam at 0.000015 m/s, sand and gravel 0.0001, mud 0.000005,
  nothing on asphalt, concrete and ice; evaporation 0.00005 m/s; the rain 0.00002 m/s. With a
  2 cm store and a loam at 0.00001 the ground dried faster than a puddle soaked it, and no
  soil ever read wet.
- **Only a cell's soak softens the ground.** The rain's own wetting costs a tyre its quarter
  (as since 2026-12-09) and changes how nothing sinks, to the bit; a cell's soak weakens
  Bekker's and Mohr-Coulomb's numbers by half at soaked. So a world without a source or a
  pour drives as before, to the bit, until its rain ponds.
- **The film a cell holds is the ground being wet, not a puddle.** The layer keeps up to 2 mm
  in a cell without flowing it (`RUNOFF_FILM_M`); water costs a tyre grip (a quarter from 2 cm
  beyond the film) and rolling resistance only beyond that. A first build took grip from the
  first tenth of a millimetre: a shower of five seconds made `tyre_grip`'s closed form
  (0.7, to `1e-12`) read 0.69958. Chosen over isolating those tests from the layer: the film
  is the layer's own residual, a tyre in it is on wet ground, and a shower shorter than a
  hundred seconds on asphalt (the default rain) leaves a wet road, as it did before.
- **The `surface-dries` scene re-pinned.** The shower of that scene is rain on its asphalt:
  from the tick the rain comes on the layer holds it, so its hashes move from tick 120 on
  (the cells' volumes are in the hash); its grip and its stops are as before, within the
  film. The other 101 scenarios and the example playthroughs hash as before.

### 2026-12-20: Kindle Isle's players type their names on two screens of the start menu; `view.render` pictures one screen of a menu

The first game use of the text field (the decision below), built in local mode (the brief
`kindlename`). Decided by the orchestrator:

- **Host and Join are screens of the start menu**, not menus of their own: the window starts the
  world at a button of the *start menu* that opens a session (`at_start_menu`), so a menu of
  their own would leave the world waiting. Each has a `field` for the player's name (16
  characters at most; "Liese" and "Senne" are the defaults) and one for the relay's address (64;
  the shipped `ws://127.0.0.1:7100/`; the host's since the follow-up `feat/host-addr` the same
  day: at first the host's `relay` stayed the file's, so a host whose relay runs elsewhere had to
  change the file). The buttons' `name` is a bind (`{"bind": "field.name"}`), the addresses
  too (`net.open`'s `relay`, `net.join`'s `url`). The name is the peer's at the relay (every
  peer's `net.state` shows it); the characters stay Liese and Senne, as the rules' scripts, the
  seats' entities and the playthrough name them: a name is who plays, not whom. The window
  shows no relay address of its own for the host to read out: it never starts a relay (the
  server process does, `gamecraft-cli serve --relay`, and says the address on its first line);
  `net.open` dials one.
- **A session's button that is refused leaves the window as it was** (the window's `menu_act`).
  The world is started before `net.open` or `net.join` is sent, since the engine refuses them
  while nothing plays; refused (a name left empty, a relay nobody runs), it used to play on
  behind the screen, and the round began alone two seconds later, when the start menu's
  condition ended. Now the world stops at once: the screen stays, with the refusal in its foot.
- **`view.render {ui, screen}`**: a picture could show a menu's first screen only, so the two
  screens could not be looked at (rule 17). `screen` names the screen by the id `ui.state`
  gives it, drawn with what the open menu remembers when it is that menu on that screen (a
  typed name, the focus); left out, the first screen. An unknown screen is refused naming
  `screen` and the screens there are; `screen` goes with a menu's `ui` only.
- **The lantern is carried in one hand**: the carry-pose decision of this day says it, below.

### 2026-12-20: A text field of a menu keeps its value in the session, and a button reads it as a bind

The open point of M10 slice 4, "the window's text input" (a pack's menu could not ask for a
name: Kindle Isle's start menu hard-codes "Liese" and "Senne"). Decided while building it, in
local mode (the brief `textinput`):

- **A text field is an item of a data menu** (`kind: "field"`, 2026-12-20), not a widget of
  the window: a person types into it in the window and an agent sets it with the same
  operation, `ui.act {op: "type", field, value}` (rule 1: everything is a command). The kind
  is `field`, not `text`: `text` is the wrapping label since 2026-12-05.
- **Its value is the session's**, as the scroll and the rebind are: in neither the world, the
  state hash nor the journal, and remembered for the menu, its screen and the item until the
  menu closes, another screen or menu opens, or the menus are handed over again. Not chosen:
  a world variable per field; it would move the state hash on every keystroke and journal a
  `var.set` a character.
- **The window sends the whole value for each character typed**, within the field's
  `max_chars` (1 to 64): a host keeps no key state, and an agent's `type` is the same op.
- **A `command` button reads a field by a bind**: a parameter that is `{"bind": "field.<id>"}`
  and nothing else, checked when the menu is read (the field must be on the same screen, in a
  column or the foot), and replaced at the click by the text, or the number the command's
  parameter takes when it takes one. Not chosen: an expression (`{"expr": ...}`, Rhai): more
  than "the value of that field" needs, and the menu could not check it when it is read.
- **The ops name the field with `field`**, not `item`: `ui.act`'s `item` is an entity, which
  the engine resolves against the world before the handler runs.
- **Proved** by `gamecraft-project` (`menu::tests`, the five text-field tests), the host
  (`gamecraft-automation`, `menus::a_text_field_is_set_by_ui_act_shown_by_ui_state_and_read_by_a_command_button`),
  the window (`gamecraft`, `tests::a_text_field_of_a_data_menu_is_typed_into_in_the_window_and_read_by_a_button`)
  and the stills of `scorecard_pictures` (`gamecraft-cli`).

### 2026-12-19: Kindle Isle is the first game on the peer mode; a fumble is a capability of the engine, and the start menu's buttons make peers

The rollback mode of the decision below had no game. **Kindle Isle** (`examples/kindle-isle`,
its README; called Lanterns until the afternoon of this day, when it was renamed, hash-neutral,
because main already had `examples/lantern` and `lamplighter-drift`: a third lantern game
confused) is an original two-player game on it: an island at dusk with six dark braziers, a
lantern that appears on a stone in the middle, and two players who carry lanterns to the
braziers of their side; the first with three lit wins, a round lasts three minutes, and the
next begins by itself ten seconds after. Decided by the orchestrator:

- **A fumble is a capability, not a script.** A carrier that jumps, or that another character
  runs into, lets go of what it holds: `character.throw.drop_on_jump` (a flag) and
  `drop_on_bump_mps` (0.5 to 30, the speed of the run that makes the carrier let go) are data
  of the block, and the simulation drops the body after every character has moved
  (`design/physics.md`, *A fumble*). A bump is the **charger's asked velocity** (what its input
  asks for, from the stance and the pace), not its realized one: a runner stopped by the held
  body has realized nothing and would never make anybody drop. The carrier's own running into
  somebody drops nothing. Chosen over a script that tests positions: the scripts see positions
  after the tick, cannot know who ran into whom, and every pack would write it again.
- **The rules are the pack's five scripts**, under the source limit of 2000 characters each,
  in a fixed order, every sixth tick; a script counts a score by hand in the tick it queues
  the variable (what a run queues is not committed until it ends). The round begins by the
  world's own clock, two seconds after `phase` 1: a session of peers starts stepping with
  nobody pressing Play, and a start menu whose condition still holds would open again over the
  wait, so the window skips its menus until the relay says start.
- **The start menu's buttons make the peers**: *Host at a relay* is `net.open` and *Join a
  relay* `net.join {seat: 1, entities: ["Senne"]}`, and the window starts the simulation when
  such a button is pressed, since a session of peers opens on a world that plays at tick 0.
  (Since the text field, the same day: *Host a game* and *Join a game* on the start menu's Host
  and Join screens, with the typed name: the decision above.)
  Each window follows the character its seat plays (`follow_own`): seat 1 would otherwise
  follow the first character by id, which is the other player's.
- **The oracles:** the agents' round (3 to 1 at 23 s) played by one session ends on a state
  hash pinned natively and as wasm (`kindle-isle-round` of `gamecraft-wasmcheck`); the same
  inputs as the records of two headless peers over a relay with three to five ticks of delay, a
  tenth of loss and a fiftieth of duplication end on that hash, with rollbacks; two windows
  become peers by the menu's own buttons and see the round begin
  (`apps/gamecraft/tests/kindle_isle_peers.rs`); stills with the HUD, before and after the round
  and with a lantern in the hands (`kindle_isle_pictures`). A peer's record is written two ticks
  before the tick it is for, the input delay (`tools/make_playthrough.py` writes both files).
- **The players are the engine's mannequin in the colour of their side** (the polish of the
  same day): `examples/characters/mannequin.glb` (CC0) with its one material split in four,
  the shirt of each player in the colour of the side with a faint glow of it, the mesh, the
  skin and the clips the mannequin's byte for byte. The character system has no carry pose, so
  the lantern hangs at the hand: a follow-up of that system, not a pose of this game.
- **Rematch is a pressed action, not a variable set** (the same polish). The result's
  *Rematch* is a button whose `act` is `{"op": "press", "action": "rematch"}`: the declared
  action goes on in the record of the player's character, and every peer carries that record,
  so two windows begin the next round alike. A `var.set` button is the game master's to send,
  and a session of peers refuses it (`design/rollback.md`, *What a command is*). The result
  itself is a card in the winner's colour with the score as lit braziers: general menu
  mechanisms (a `card`, a `tint`, a `score` item and an item's `when`), not things of this
  game (`design/ui.md`, *Menus as data*).
- **A relay listens on the address it is given.** `serve --relay --net ADDR` parsed `--relay`
  as a flag with a value until this day, so it swallowed `--net` and every relay listened on a
  port of the system's choice; the start menu names `ws://127.0.0.1:7100/`, so the flag is a
  switch now and a test holds the address (`net_relay.rs`).
- **Not chosen:** a thrown lantern that lights a brazier in flight (it must lie still, so a
  throw is a risk and a set-down is sure); a HUD that shows more than the clock, the scores
  and the throw (the braziers' light is the score a player sees across the arena). The players'
  model was open at first (the capsules); it was chosen the same day, above.

### 2026-12-19: Small sessions play peer to peer with rollback; the server stays for the large world

The engine has a second network mode beside the authoritative server of `design/networking.md`
(2026-12-09): **for small sessions (2 to 4 peers, a world small enough that each peer simulates
all of it) a session can be a session of peers that exchange inputs only.** Each peer predicts
the others' missing inputs (the record of the tick before), keeps a ring of snapshots, and on a
late input rolls back to that tick and steps again; the state hash of a confirmed tick is
compared between the peers to detect a desync (`design/rollback.md`). The server model stays
the one for the large world (64 to 128 players, tens of kilometres): a session chooses one mode,
and nothing of the server's changes.

- **Why.** The server was chosen over an input journal with rollback *for that target*: the
  cost of a rollback grows with the work of a tick, and a world of that size cannot be stepped
  again several times a frame. A board, an arena or an island can: every player's own input acts
  in the next tick whatever the latency, nobody waits for the slowest, and what the others do
  arrives a round trip late and is corrected, not waited for. The public record documents the
  model at 2 to 8 players (GGPO was made for two; Fiedler counts on 2 to 4; Cannon: "2-4 players
  at most"). It was first planned as what the ninth example, **Tidecourt** (`roadmap.md`),
  tests, over the engine's determinism, with physics; that example was put on the server model
  on 2026-12-16 (*Tidecourt tests physics under replication*), and this mode stands on its own
  (its first game is Kindle Isle, the decision above).
- **What the mode asks, the engine has:** a deterministic simulation whose state hash is its
  oracle (`cargo xtask wasm-hash`), input as data, and a snapshot of the running simulation that
  goes back exactly (`design/turns.md`). The rollback reuses that snapshot: the simulation
  whole, physics solver included, in a ring of ten.
- **The transport is the host's.** The engine (L3) holds the session of peers and the packets;
  no socket is below L4. As built the host commands carry the packets (`net.send`,
  `net.receive`) and `gamecraft-net` has the `Peer` over a `Link` (the loopback of the tests);
  a socket for the mode, and a game on it, are follow-ups.
- **Not chosen:** one mode for every size (the server does not give every player the next tick;
  rollback does not scale to the large world); a rollback of a part of the world (the state hash
  is the oracle of the whole, and a part would need its own); repairing a desync (between
  equals there is no authority to repair from: it is reported, and the session ends).
- **Proved** by the oracles of `design/rollback.md` (*As built*): two peers over the loopback at
  0 ms and at 120 ms with jitter and 5 % loss end on the hash of one session that plays both
  characters; a forced late input rolls back and still ends on it; a lying hash is a desync at
  the tick it names; the seesaw scenario `rollback-seesaw` pins the hashes natively and as wasm.

### 2026-12-18: A badge stays out of the game master's screen: the strips and the open panel are in its way, and what finds no room is counted

Card 1 of the game master's screen (the frame: the strips, the chips, the left panels) and
card 2 (the badges) were built at the same time on two branches. Merged, the renderer paints
the screen over the badges and a press on a strip or on a panel is the panel's
(`Gm::pointer_on_panel`), so a badge under one was half hidden and its click went to the
screen. The batch's brief said the badges must stay out of the frame's rectangles. Decided for
the release line `local/batch16` by the batch's worker and marked UNSURE in its report:

- **The screen's rectangles are in the way before any badge is** (`crates/gamecraft-gm/src/badges.rs`:
  what a badge must not overlap starts with the rectangles of `Gm::panels`, grown by the room a
  click has). A badge steps over a strip or a panel as over another badge, with its stem to
  its head; a character behind the left panel, or under the top strip, finds no room above
  and is counted as not marked (`Gm::not_marked`), never drawn under the screen. A name line
  is as wide as its text there, as it is between badges: a selected character just to the
  right of the left panel can lose its badge where its name line would reach under the panel.
- **Proved** by `no_badge_enters_the_screen_s_strips_or_panels` (`gamecraft-gm`): 448 views
  (nothing, the inspector, the world panel and the keys panel open; every pitch from straight
  down to nearly level near, and from 150 m up beside the characters far), and no badge's
  click room shares a pixel with the screen.

Not chosen: leaving a badge under a panel, hidden (a silent cut, and its click the panel's);
stepping sideways (the design's rule is up, with a stem, `design/game-master-ui.md`, §2).

### 2026-12-18: The game master's lines of text stand to the right of the catalog while it is shown

Both halves of the sprint put their panel at the left of the picture: the steering its lines
of text, a HUD frame of the window's own in the place of the player's HUD, and the placing its
catalog, a panel of rows. Each alone was as meant; merged, the lines ran through the catalog's
rows and neither could be read. Decided for the release line `local/batch15` by the batch's
worker and marked UNSURE in its report (where a finished interface puts them is the visual
layer's):

- **The lines move; the catalog stays.** The catalog is laid out in shares of the picture and
  hit-tested on the same rectangles (a click chooses a row), so it stays where it is. The
  lines are drawn by the HUD and nothing clicks them: while a catalog is shown (the list open,
  or a ghost under the cursor) they start one `PANEL_LEFT` to the right of its right edge, and
  at the left otherwise (`Game::gm_text_left`, `apps/gamecraft/src/game/gm.rs`).
- **Proved** by the window's test `the_panel_of_words_stands_to_the_right_of_the_catalog`
  (`apps/gamecraft/tests/gm.rs`) and by the stills of `gm_pictures`.

Not chosen: hiding the lines while the catalog is open (the help and the selection would be
gone exactly while a person places); moving the catalog (its layout and its hit-tests are one).

### 2026-12-18: In the game master's mode one key is one action: C groups, and the duplicate is Ctrl and D

The sprint's two halves each bound C: `feat/gm-direct` its `gm_group` and `feat/gm-place` its
`gm_duplicate`. The rule stands (`design/controls.md`, *Bindings*): two actions on one key
both act at one press and nothing is overwritten, so one C would have made the selection a
group and placed it again beside itself. Decided for the release line `local/batch15` by the
batch's worker and marked UNSURE in its report (the other way round is one line):

- **`gm_group` keeps C.** It merged first, its picture test and its reviewed stills press C to
  group, and the plain tap stays the act that adds nothing to a running world.
- **`gm_duplicate` is `ctrl+KeyD`**, the duplicate's chord in the usual editors. A binding with
  its modifier wins over the plain `KeyD` of the camera's `move_right`, and the mode reads Ctrl
  already (Ctrl and a right-click takes a waypoint off).
- **A test keeps them apart:** `no_two_of_the_mode_s_actions_share_a_key` (`gamecraft-gm`,
  `controls.rs`) fails on any two of the mode's actions on one key. The conflict with
  `interact` on `KeyE`, below the mode, stays what it was.

Not chosen: the other way round, the duplicate on C and the group elsewhere (it moves a
reviewed picture test, and gives the steering's core the weaker key); a plain letter for the
duplicate (C was the one that read as it, and the catalog's search takes the letters while it
is open).

### 2026-12-16: The game master's panels are rows laid out by the mode and drawn by the renderer; its undo on a running world is the reversing command

The window's game master had its list of prefabs only as text on the console and in the
page's corner, and nothing it placed could be taken back while the game ran. Decided by the
orchestrator's agent for `feat/gm-place`:

- **A panel is data, not a menu.** `gamecraft_render::panel` draws a `PanelFrame`: panels of
  placed rows (a heading, a line, a field, a row that takes a click). The mode lays the rows
  out in shares of the picture's size without egui and hit-tests the same rectangles, so the
  window's pixels and the picture's agree. A panel does not dim or cover the world, and the
  HUD stays under it. Not chosen: the catalog as a menu of `menus/<id>.json` (a menu is
  centred, covers the world one places in, and its view carries the settings and bindings).
- **The catalog groups by what the components say.** A prefab's kind is the first of
  vehicle, character, item, object, light and zone that its own components, its children's
  or a nested prefab's make it; the search also reads its `tags`. No new field in a prefab.
- **Whether a prefab can stand is measured by the window** (`gamecraft_gm::standing`): the
  rise of the ground round its reach (at most 0.7 m per metre) and the entities a click could
  meet within 0.8 of its reach, plants aside. The command stays `prefab.spawn`, which an
  agent may still send anywhere. Open: the same check as a query (`query.overlap` and
  `query.ground` answer its two halves today).
- **A plain click places once; Shift and a click keeps the ghost.** Before, every click
  placed and the ghost stayed until Tab or Esc.
- **Undo on a running world is the mode's own.** `edit.undo` is the document's and is
  refused while a simulation runs. The mode keeps its last 64 edits and reverses one with a
  command: what it placed is removed, what it moved or turned is set back
  (`entity.set {position, rotation_y_deg}`), what it removed is placed again from its
  components (`prefab.spawn` with them as `overrides`, or `entity.add`). The entity comes
  back under a new id, and the edits kept follow it. The journal holds every step, so a
  replay ends on the same hash. While nothing plays the same keys send `edit.undo` and
  `edit.redo`. Not chosen: a history of whole worlds in the running session (the size of a
  world per step, and a rewind would take the players' moves back too).

### 2026-12-16: A window reads its models' files on threads of its own, a hand-over arrives whole and in its order, and a model read ahead is used only when the renderer holds the files it saw

A window read the files of every model a world shows, and read the models from them, on the
frame that first needed them. Decided by the orchestrator's agent, as most engines load
assets (a worker reads and decodes, the main thread uploads):

- **The threads are the window's** (`apps/gamecraft/src/asset_reader.rs`, layer L5; two of
  them, joined when the game ends). Nothing below L5 got a thread. The host only *lists*
  what it would hand over (`Host::wanted_assets`: where each file lies, in the order of the
  hand-over); `Host::hand_over_assets` is that list read on the spot, as before, for the
  command line's pictures.
- **A hand-over arrives whole, and hand-overs arrive in the order asked**, whichever read
  finished first. So the renderer goes through the states a window that reads on the spot
  goes through, only later: a model is never seen without the files that came with it (a
  state machine graph it names, a texture of the store). Not chosen: file by file as each
  finishes, which is sooner but lets a model be read without a graph that comes a frame
  later, and makes the picture depend on which read won.
- **A live frame neither reads nor waits; a picture on demand waits.** `view.screenshot`
  waits for the reader, so it never depends on how far the reading is, and so does the first
  frame of a window, which opens on the whole picture as it did. A model whose file is not
  in yet is not drawn yet.
- **The model is read on the thread too** (`gamecraft_render::read_model_ahead`, plain data
  in and out, no GPU), and the renderer takes that read in the place of its own **only when
  every file the read asked for is, in what the renderer holds, the bytes the read saw** (or
  absent, as the read saw). Otherwise the build reads the model itself. A read ahead is the
  same function over the same bytes, so the picture cannot differ. Not chosen: a hash of the
  files (a collision would draw the wrong model); trusting the order of arrival.
- **What it costs:** a model's files are held twice between its read and its upload (the
  read ahead keeps what it saw, to be compared); at most 256 reads ahead wait at a time.
- **Not done:** the images of a model are still decoded by the build that uploads it; a
  model with nodes left out or with parts is read by its build; the browser fetches every
  file before its first frame, as before (no frame of a page reads a file, and none is read
  ahead there); the cells' own files (`project.open` with `near`) are still read by the
  command that needs them.

### 2026-12-16: A queue of orders is data of the behaviour and the engine advances it; a group is tags; the game master's panels are rows of commands

The owner (2026-12-16): the game master's mode does not yet feel finished. The steering half
of the answer (`guide/game-master.md`, *A queue of orders*, *Groups*, *The window's game
master*). Decided by the orchestrator's agent, as most engines do where they have the feature:

- **The queue is in the document, the simulation does not read it.** `Behaviour::queue` holds
  the orders that wait (a mode and a route each, at most 32; written only when there is one,
  so no file and no pinned hash moves). `gm.order {queue: true}` adds one. The engine takes
  the first between the ticks (`order_queue::sync`, every sixth tick, beside the planning of
  the ways over the mesh), because it is the engine that plans a new route over the
  navigation mesh; the tick it does so follows from the world alone, so a journal replays to
  the same hash (a test runs a queued game twice). Not chosen: a queue inside the simulation's
  brain (the walk over the mesh is the engine's, and the brain would need the planner), and a
  queue kept by the window (an agent and a second game master would not see it: rule 4).
- **Only a move ends.** It is done within 1.5 m of its point (`QUEUE_ARRIVE_M`, wider than the
  simulation's own arrival so two characters sent to one point both arrive). A hold, a guard
  and a patrol have no end: queued behind the order followed they replace it at once, and
  nothing is queued behind one of them (refused, naming `queue`). Open: a hold for a time, and
  "get in the vehicle" as a queued order (`vehicle.enter` seats at once and only in reach).
- **`gm.waypoint`** moves (`by`) or takes off (`remove`) one order by its index, for the
  characters named: what a dragged or deleted waypoint sends. A shift keeps a formation's shape.
- **A group is the tag `group:<name>`**, with `formation:<name>` and `stance:<name>` beside it,
  written by `gm.group`: every command that takes `tag:` orders a group, with nothing new to
  save, replicate or hash. Not chosen: a group entity with members (the `team` component is a
  side with a leader and reports; a game master's group is lighter and crosses sides).
- **The panels are rows.** The inspector and the world panel are lists of `{label, value, less,
  more, act}` where the three are commands (`entity.set_component`, `ai.set`, `gm.order`,
  `gm.group`, `environment.set`, `objective.set`, `timer.start`, `timer.stop`): the mode adds
  no rule, the journal holds every change. They are drawn as text lines of a HUD frame of the
  window's own, in the place of the player's HUD while the free camera is up. Not chosen for
  now: a menu of `menus.json` (a menu's panel covers the picture, and a game master must see
  the world); the rows are data already, so a side panel of the menu system can take them.
- **Keys:** four new actions of the game master's layer (`gm_panel` I, `gm_less` and `gm_more`
  the left and right arrows, `gm_group` C); Shift on an order makes it wait; Ctrl and a
  right-click takes a waypoint off; a waypoint is dragged with the left button.

### 2026-12-16: The cells a camera's frustum meets are wanted beside the round, never in its place, and the frustum is a wedge on the ground

M3's open item was the cells a camera's frustum meets. Decided by the orchestrator's agent,
as engines do it (a view-direction priority over a distance floor):

- **Beside the round, not in its place.** `frustum_far_m` adds the cells the frustum meets
  beyond the radius and orders the round by them; the round of the radius stays resident
  whole and comes first. A viewer who turns round then never looks at ground that is not
  there, and what a player may stand on and collide with in a client's document does not
  depend on a camera. Not chosen: the frustum instead of the round (an about-face would show
  empty ground for the frames the cells take to come in).
- **The order is round ahead, round behind, then beyond.** Not chosen: every frustum cell
  before the cells behind the camera (far cells would then take a frame's budget and a
  memory budget before the ground a few metres behind the viewer).
- **A wedge on the ground, not six planes.** Cells are squares on the ground and the
  streamer never looks at height, so the frustum is taken as its footprint seen from above:
  a wedge as wide as the picture's middle row and as long as the far distance. It needs one
  tangent and one arc tangent a look, through `Portable`, and the clipping of a square by two
  half planes; no matrix crosses into `gamecraft-project`. What it costs: a camera that looks
  steeply down has no wedge and keeps the round alone.
- **Under a memory budget the radius is chosen from the round alone**, as before, and the
  cells beyond it use what is left; they leave, farthest first, when the round at a new view
  needs their room.
- **Off by default, and in no pinned hash**: a setting of the host's streamer, as the radius
  is (`None` in `StreamingSettings::default`), so every picture and test of before is
  unchanged. A server's `Residency` refuses it: it has no camera.

Why: rule 3 (nothing of it is in a document or a hash; the order is `total_cmp` and
coordinates), rule 4 (`view.streaming` reports the heading and what is resident for it),
rule 9 (pure, in `gamecraft-project`). `design/streaming.md`, *The cells a camera's frustum
meets*.

### 2026-12-16: A world in cells records where it starts, and a window opens from the cells round that place

A window that opens a project in cells should read the cells round its start view first
(`design/streaming.md`, *A window opens at the world's start*), but the start view is found
from entities, and the entities are in the cell files. **Decided by the orchestrator, as
engine practice** (a start point in the part of a level that is always loaded, the rest
streamed round it):

- **What the start view is.** The player's character, which is the first character in id
  order (whom a window follows); else the place of the camera the world names
  (`view.camera.position`); else nothing. The world model has no spawn point, so there is no
  third source, and a world with neither is opened whole. A spawn point, when a game needs
  one, becomes the first source of this list.
- **Where it is kept.** A save of a world in cells writes the place as `start: [x, z]` in the
  root pack's `world.json`, a key of the project like `cell_size_m`: in no document and no
  state hash, derived from the document at every save, left out for a world in one file per
  layer. It decides the order files are read in and nothing else, so a stale one costs time
  only: the player is found again from the whole document.
- **How it is used.** `project.open {at_start: true}` is `near` at that place; the window
  opens a project with it at the streamer's default radius and reads the rest before its
  game starts, since a game plays the whole document.

Rejected: reading cell files in id order until the first character is found (it reads an
unknown share of the world before the first picture, all of it in a world without a
character); asking the derived index (native only, and absent in a fresh checkout); a start
the author must write by hand (forgotten, then stale).

### 2026-12-16: A slow page never steers further ahead: the lead stays capped, and the server corrects

Closes *Networking: how far ahead a slow page may steer* (open since 2026-12-11). A joined
window's prediction runs a lead ahead of the server: two ticks, the round trip and its last
frame, at most a hundred ticks (`MAX_LEAD_TICKS`, 1.67 s), and the server keeps a seat's
inputs 120 ticks ahead. **Decided by the orchestrator, as engine practice: the lead stays
capped at what it is.** A page whose frame takes longer than the cap steers the ticks of the
lead and is corrected by the server for the rest; it never steers further ahead, and no
client predicts or rewinds further for its sake. The options not taken were a higher cap
with a longer look-ahead on the server (every client would predict and rewind further) and
a script of inputs beyond the lead applied by the server tick by tick. A page that slow is
not playable in any case, and the browser smoke test sizes its pictures so that its frames
stay under the lead (`design/networking.md`, *As built: the example in two pages and a
window*).

### 2026-12-16: GitHub runs only the light jobs on a pull request, and the full gate only for a release

The owner does not want GitHub loaded any further: its runners are used as little as possible.
Decided by the owner:

- **`ci.yml` has no `push` trigger**, not for main and not for a `gate/<name>` branch. On a
  pull request, draft or ready, only `quick` and `quick-tests` run. The full gate before a
  merge is `cargo xtask ci` on the build server; on GitHub it runs only in the release
  workflow, which calls `ci.yml` on the tagged commit as before. A test of `xtask` keeps the
  triggers and the condition of every job.
- **What that costs:** the GPU shards, the browser smoke test, the Windows check
  (`check-windows`) and `deny` run for a release only: a change that breaks one of them is
  seen at its gate. `cargo xtask ci` has no Windows check, so a change that breaks Windows is
  first seen by a release.
- Not chosen: the full gate on a ready pull request, as before 2026-12-16 (a full gate per
  merge was the load to remove), and `paths-ignore` for a pull request that changes
  documentation only (where a status check is required, a run that never starts keeps the merge
  waiting).

### 2026-12-16: An exported game carries its HUD profiles and its menus beside its world file, named by the manifest there, and a world file draws those of the pack it finds

The page of a web bundle drew the engine's built-in HUD and menus: Hearthward's hand-offs
counter and its end menus were in the project and not in the bundle (found 2026-12-11). The
choices:

- **Files beside the world file, not in the world document.** As for the languages: the
  interface is the window's, outside the world and its hash (`design/hud.md`), so the document
  stays as it is and `hud/<id>.json` and `menus/<id>.json` are written beside it, layered by id,
  with the text each file has in its pack (no writer of profiles or menus is needed, and a
  file in the bundle is the file its author wrote).
- **The manifest beside the file names the profiles and the default.** A `pack.json` is the
  one place that says which profile a window starts with, and the export already writes one
  for the sounds (the pack `export`). It is now written when the packs give a profile too. A
  consequence: such an exported file finds its pack `above` (the manifest in its own folder),
  where a project without sounds and without profiles is still found `beside` by its
  `assets/` marker. The export's check and one test of `file.open` say so.
- **Every world file takes its pack's interface,** not only an exported one: `file.open` hands
  the session the profiles and the menus of the pack it finds, as it hands it the languages. A
  world file inside a pack now opens with that pack's HUD and menus, and a broken profile or
  menu of that pack is an error of `file.open` (`pack: null` opens without).
- **The marker names them for the page** (`hud`, in the form of a `pack.json`'s, and `menus`),
  since a page cannot list a folder. When one file fails, the page keeps the engine's interface
  whole: half a game's menus could have a button that opens a menu that is not there.

Not done here: the layout of the inventory screen (`ui/inventory.json`) and the state machine
graphs of a pack are not carried by a web bundle; an image a menu names is not copied (a
profile's is).

### 2026-12-11: `edit.undo` and `edit.redo` are engine commands, with `steps`, and the answer names what went

`edit.undo` and `edit.redo` existed only in the automation host, which called `Session::undo()`
and `Session::redo()` itself, and the window's game master did the same: two actions of the
engine were not commands, against AGENTS.md rule 1. Decided by the worker of the handover's
`undo` task (`feat/edit-undo`):

- **Two commands of the engine** (`crates/gamecraft-engine/src/edit_cmds.rs`, scope `play`,
  right `host`), each with `steps` (1 to `MAX_EDIT_STEPS`, 100, the most steps the history
  keeps): the whole history goes in one command, and more than it holds is an error naming
  `steps` and the nearest valid value. The host's special case is gone: the host says in the
  listing whether the command can run now, as for every command, and never sends the history
  to a server, which does not hold it (the history is the session's own).
- **The answer names what went.** The history keeps whole documents (snapshot undo,
  `architecture.md`), which say nothing of what changed; since this decision each step also
  keeps the ids of the commands that made it (one, or all of a transaction's), and the answer
  is `{steps, changes: [command], can_undo, can_redo, undo_left, redo_left}`. Not kept: the
  parameters (a `tilemap.set_cells` of 262144 cells is megabytes, and a hundred such steps
  gigabytes). Not chosen: a diff of the two documents (what changed, not which command made
  it, and work in proportion to the world).
- **While a simulation runs they are refused**, as before: a running world has no history
  (`sim.stop` first); the game master's own placing is taken back with commands while the
  world plays (2026-12-16, above).
- `Session::undo()` and `Session::redo()` stay for the engine's callers and the tests and tell
  their errors with their own name in front (`undo: there is nothing to undo`); the commands'
  errors carry their id, as every command's does.

### 2026-12-11: An exported game carries its languages beside its world file, as it carries its sounds, and a world file speaks those of the pack it finds

The open item of the same day (below, closed): a page of Hearthward's exported bundle showed
`hearthward.msg_welcome` where a window of the project shows the sentence, because a web
export is one world file and nothing handed its languages to the session, and `file.open`
itself never gave a world file its pack's language files. Decided by the orchestrator for the
developer:

- **A bundle carries its languages the way it carries its fonts and its sounds.** Not (a), the
  texts in the world file: nothing of a language is in the document (`design/locale.md`), and
  the texts are a pack's as its menus are. Linux and Windows already mirror the packs with
  their `lang/`; the Web gets the languages beside the world file.
- **`project.export {with_assets: true}` writes them**: one `lang/<tag>.json` a language with
  every pack's texts layered (a later pack's key over an earlier one's; the engine's own
  strings stay in the engine), the same format a pack's file has, so the reader is one. The
  answer's `languages` is `{dir, files, written}`. A layered language beyond a file's limits
  (4096 messages, 256 KiB) refuses the export, naming it: nothing is written.
- **The marker names the tags** (`languages`, with a `file` only): the page cannot list a
  folder, so it fetches what the marker names and hands the tables to the session as one
  layer over the engine's own. A native host needs no marker: `file.open` reads, with the
  assets and the sounds, the `lang/` of the pack it finds (the folder an export wrote beside
  the file stands for a pack), so a world file inside a pack, or an exported one opened by the
  window, `run`, `render` or `play`, speaks the pack's words too. Its `pack.languages` says
  which.
- **The export is checked**: the languages the exported world file finds are compared with the
  project's `locale.list`, as its sounds are; an export that lost a language file is refused.

Why: the page fetches by URL and a chain of packs is not there to walk; the engine's own
strings are compiled in and never a file's; and a message by key (`message.show`) is in the
world document, so a world file needs its pack's languages wherever it opens.

### 2026-12-11: The lead of a joined window covers its last frame, and a plan acts on where the server has its character

Built for Hearthward in two browser pages (`design/networking.md`, *As built: the example in
two pages and a window*).

- **The lead is two ticks, the measured round trip (at least the window's last frame) and that
  frame, at most a hundred** (`LEAD_TICKS`, `MAX_LEAD_TICKS`). It was two ticks and the round
  trip. A page reads the server and answers its echoes once a frame, so its round trip is
  about its frame: the two ticks were all the room its next burst had, and at frames of half a
  second, steady, the older half of every burst came after its tick (measured in Chromium on
  a software adapter: 1672 inputs applied, 1700 missing). Two frames close together once
  measured no round trip, and that stood for the next half second with the lead down to two
  ticks. With the frame in the lead a window of a frame a second applies every tick's input
  (3323, none late; 57 were late before). Chosen over a fixed margin: a window of sixty frames
  a second gains one tick, and nothing changes for it.
- **A `walk_to` step ends when the server's character is at the mark too, and a `take` walks
  on while the server's character is far from the body** (`NetClient::server_position`). The
  prediction leads the server and the server acts on its own present: ending a step on the
  prediction alone put the ember down a lead short of the handing stone, out of the second
  keeper's reach, and had the second keeper stand within reach in its prediction, 2.89 m from
  the ember on the server, asking in place until the step ran out. Chosen over a smaller lead:
  the lead is what makes a slow page steerable.
- **A plan is ticked on the server's clock only**, never on the window's joined ticks before
  the first session packet: a page joins a server thousands of ticks on, and its first step
  had "not finished in 3600 ticks" at its second tick.

### 2026-12-11: Getting up is a pack's clip by name, with its moments read from the file; the engine's own swing stays as the fallback

Roadmap item M6, *getting up as it really goes, from a pack's clip* (`design/animation.md`,
*Getting up from a clip*). The decision of 2026-12-09 left it open: the engine's get-up is one
swing up about the feet, and no clip under a licence the engine may ship has a get-up. Decisions:

- **The clip is the pack's, by name.** `get_up` for a body that lies face down or on its side,
  `get_up_supine` for one on its back, as `down` and `idle` are named (rule 16: the mechanism
  here, the clip in a pack), whether in the model's file or in a clip list beside it. The
  engine ships none: the decision of 2026-11-29 on captures stands, and the mannequin's tests
  use a clip made for them (CC0, `ATTRIBUTION.md`).
- **The clip carries its own length and two moments**, in its `extras.gamecraft` or in the
  recipe of a clip list: `interruptible_s`, from when what the character does may cut it
  short, and `weight_bearing_s`, from when the body bears its weight again (the feet are put on
  the ground and a weapon is held over the clip's pose). Chosen over fixed shares of the clip:
  a get-up from a kneel bears weight long before one from a roll, and only the pack knows. A
  value of another kind is as good as one absent; one beyond the clip is its length: the file
  is input (rule 12), never a panic and never a guess beyond what it says.
- **On the picture's clock, in phases**, with the engine's own blend at both ends: in over
  0.2 s from the picture the body lay in (so at 0 it is that picture, to the bit), the clip
  as a locomotion clip stands (in place, scaled, nothing shifted), out over the last 0.2 s to
  the stance as the corrections left it. Chosen over playing the clip alone: the lying picture
  is one the player saw (a breath, a small movement), and a cut from it to a clip's first key
  would jump; and over moving the instance: a clip with root motion would need the simulation
  to follow it, which is a mechanism for when a pack brings such a clip (2026-12-09).
- **A cut depends on the frames a host drew**, and is the one thing here that does: from
  `interruptible_s`, at the first picture on which the character acts, the clip stops where it
  is and the same crossfade takes the body to the stance; on the first picture of the rise with
  the action under way, the cut is the moment itself. Chosen over cutting at a fixed share of
  the clip on a host that saw no frame: it would show the clip long after the character walked.
  Nothing of it is hashed (rule 3 on the picture's side, as the breath).
- **Which clip: by where the belly turns in the lying picture**, more than 30 degrees towards
  the sky being on its back. The engine's own fall lays a body on its side with its axis
  lifted a little: numerically its belly turns up by a few degrees, so "above horizontal"
  would have read it as supine and found no clip (found by the drawn test on its first run).
- **The fallback is unchanged to the bit** (no clip, crouched or prone, a seat, water): the
  drawn test of 2026-12-09 still passes with its numbers, and its halfway still is the same
  file as the base's.

Why: rule 1 (nothing new to command: the clip is data, `asset.list` says what the model's file
names), rule 3 (nothing in a hash moves: the native wasmcheck report is the base's), rule 4
(`asset.list`'s `get_up`), rule 9 (the renderer reads the clip and the record the host hands
over), rule 11 (red before green, counted poses), rule 12 (a clock, a clip or a picture that
is not a number draws nothing of the clip: the stance, never a panic), rule 16, rule 17 (the
stills were opened and looked at: all fours, both knees, rising over the feet).

Out, and left open (`animation.md`, *Not yet*): a get-up clip under a licence the engine may
ship for the default character; a sequence of poses for a pack that has no clip; a get-up
that ends in a crouch. Since the recipe rename (below), a recipe of a clip file renames its
clip to the recipe's `name` (`mocap.md`), so a pack can list one clip file twice, as `get_up`
and as `get_up_supine`.

### 2026-12-11: The `name` of a recipe renames the clip of a clip file, as an engine's import settings do

A recipe of a clip list beside a model (`<model>.clips.json`, `design/mocap.md`) gives `name`:
the clip's name, as the locomotion graph and a host name it. For a motion file that was
always so, since the clip is built under the recipe's name; for a clip file the clip kept the
name its own file has. So a pack that wanted one edited clip under two names had to copy the
file and rename the clip in the copy (`gettingup-report.md`, in the handover briefs, *Open
questions*), and two
readers of the same list disagreed on what the model holds: `anim.play` takes the names of the
list, the renderer took the file's. Decisions:

- **The recipe's `name` is the clip's name, whatever its source.** The clip a clip file holds
  is played under the name of its recipe, in front of the file's own clips as before: a
  recipe named like one of them takes its place, and one clip file listed twice gives two
  clips under two names. Chosen over keeping the file's name because it is what an engine's
  import settings do (the clip's name is given at import), because it is one rule for both
  kinds of recipe, and because the list's names were already what `anim.play` and `asset.list`
  said of the model.
- **The file's own name is not lost:** the report says it in a note (`notes`), which the
  renderer prints when the model is loaded and `anim.get` and `model.check` answer. The clip
  as `anim.get` gives it under `full: true` carries the recipe's name too, so what is saved
  reads back as what plays. A clip file read by itself keeps the name its file has: the list
  is what renames.
- Nothing of it is in a hash: a clip is the picture's, as every clip is.

Oracles: `gamecraft-project` (`retarget/tests.rs`: one file under two names, keys and all,
both names in the note), `gamecraft-automation` (`tests/it/anim.rs`: `anim.get`, `anim.check`,
`anim.list`, `model.check` and the file by itself) and `gamecraft-render`
(`tests/skinned_parse.rs`: the file's clip in the place of the file's own `walk`, the file's
name no clip of the model).

### 2026-12-11: A contact is reported again when it changed: an enemy that moved, a count that differs or an enemy down, at most once every `report_every_s` of the team, by numbers of the `team` component

Roadmap M7, the open item of *What was seen is an event* (above): report again when the enemy
moved far enough or the count changed, without flooding the reader. Decisions:

- **The thresholds are data of the `team` component**, as its other numbers are:
  `report_moved_m` (1 to 1000 m, default 50), `report_every_s` (0.1 to 3600 s, default 5) and
  `report_down` (default on). Written to the file only when they differ from their defaults,
  so no document of before changes and no pinned hash moves; refused out of range naming the
  field. `team.add` and `team.set` take them, `component.list` documents them and
  `team.inspect` shows them. Why 50 m and 5 s: about the width of a slice of ground in a fire
  fight and long enough that a count that flickers is not said; a behaviour on its own reports
  by the same defaults. Chosen over a per-world setting: a team is who reports, and a pack
  sets it per team (`design/ai.md`, *Teams*, *Reported again when it changed*).
- **Three reasons, one event.** The same `report` event, with the same words by key, says why
  it was said again in `again`: `moved` (an enemy `report_moved_m` or farther from where it
  was reported **last**: the next move is measured from there, so a soldier working a wall is
  a report every 50 m, not every second), `count` (a member sees a number of enemies that
  differs from the `count` it said last, judged per member so that two members with a
  different view do not answer each other for ever) and `down` (a reported enemy went
  down, said once, by the member that saw it; with `report_down` off the count is said but the
  enemy is not named). `again` is left out of a first sighting, so that JSON is as it was.
  Chosen over events of their own: a trigger, a script and `ai.reports` read one event.
- **The clock is the team's, and news does not wait.** A repeat is said only when the team's
  last report is `report_every_s` old, at most one a tick, and only what still holds then (an
  enemy that moved and moved back says nothing: a report of the state, not of a history). A
  **new** enemy is news: it is said at once and starts the clock over. So a member says at
  most one report a tick, a repeat never comes in the tick of news, and besides its news a
  team says at most one repeat every `report_every_s`, however many members and enemies there
  are. Chosen over a clock per enemy: ten enemies moving are
  one sentence every five seconds, not ten.
- **Nothing of it is in a hash.** The book of what was said (`Said`: where each enemy was
  reported last, whether it was reported down, the tick and the count of the last report) is
  kept beside the contact's own report, out of the state: the same world steps to the same
  hash with the repeats said or hushed. The team's numbers are in the static hash as any
  document text is (as `spacing_m` is), which is why the proof is the unchanged
  `ai-report` scenario (the native wasmcheck report byte-identical to the base) and not a
  world with other numbers.

Oracles: `gamecraft-world` (`tests/team.rs`: the defaults, the file and the refusals),
`gamecraft-sim` (`tests/it/reports.rs`: a move measured from the last report, the clock and
the news, a count that still holds and is judged per member, a down once and not named, a
behaviour on its own;
`src/reports.rs`: the cap, the clock and the hash with the repeats hushed) and
`gamecraft-engine` (`tests/it/teams.rs`: the commands; `tests/it/reports.rs`: the event and
`ai.reports`).

### 2026-12-11: A page chooses its streaming radius from a memory budget: an eighth of what the browser says the device has, 256 MiB by default, counted and never timed

The last bullet of step 2 of `design/streaming.md`, *The browser*. A page has far less memory
than a native host. Decisions:

- **The budget is a setting, `memory_bytes`, with a named default** (256 MiB,
  `DEFAULT_MEMORY_BYTES`), held by the streamer's settings and set by `view.streaming` like
  the others; not by a project's document, as none of the streamer's settings are (rule 3).
  With one, `radius_m` is the cap. Chosen over a budget of the renderer's own: one rule, in
  `gamecraft-project`, for any host.
- **The radius in force is the largest whole number of cells whose round fits the budget**,
  chosen again at every view; one cell (the cap below one cell) when not one cell's round
  fits. Chosen over shrinking the radius only when the budget is passed: a view that moves
  into heavier cells would then always overshoot first.
- **What a cell holds is what the host was told it uploaded** (`Streamer::held`), and a cell
  never told of is taken to hold the largest told of (8 MiB before any): the first view is
  cautious, and the radius grows as cells are found lighter. The budget remembers 4096 cells
  and forgets the farthest quarter. Counted, never timed (rule 18): nothing is measured by
  the clock, and no simulation hash moves (rule 3).
- **The view's own cell comes in whatever it holds; no other cell passes the budget**, in a
  live frame and in a view that is not one alike. Chosen over a strict limit: the cell the
  camera stands in must be drawn, and a frame already over brings nothing in until cells
  leave.
- **The page takes an eighth of `navigator.deviceMemory`** (`DEVICE_MEMORY_SHARE`): the one
  number a browser says of the device, approximate (a power of two, 8 GiB at the most,
  Chromium only, secure contexts), so 32 MiB to 1 GiB; nothing said, the default.
  `?memory=<MiB>` overrides it and `?memory=0` streams not at all. Chosen over a budget read
  from the adapter or the page's heap: no browser tells a page what it may allocate.
- **The page starts its streamer with the budget and places it at the first frame's camera
  before the first sync**, so the whole world is never built in parts; the native window
  streams only when `view.streaming` asks, as before. The page publishes the report as
  `window.__gcStream` for its smoke test.
- **A server's residency refuses a budget**: nothing tells it what a cell holds. Chosen over
  ignoring the setting silently: a seat would be sent more than the budget allows and nothing
  would say so (rule 4).

Why: rule 3 (nothing of it is in a document or a hash), rule 4 (`view.streaming` reports the
radius in force, what the resident cells hold and the budget's choice as JSON),
rule 8 (bytes and metres, named constants), rule 11 (the radius is the largest that fits by
a closed form over a table of what cells hold; the resident bytes stay within the budget
along walks; two streamers with one budget choose alike; on the GPU one byte leaves the own
cell alone and a gigabyte reaches the cap), rule 18 (counted, never timed), and the browser
smoke test stays green.

### 2026-12-11: A client keeps the records of its resident cells, an entity stands in the cell of its root, and relevancy never reaches past residency

The step-2 bullet *A client's resident set* of `design/streaming.md` is built: a network
client's document is a view of the cells round its view points, over what the server sends.

- **The rule is the streamer's, with several view points** (`Residency`, in
  `gamecraft-project`, beside the streamer): a cell is resident within `radius_m` of any view
  point and leaves beyond `radius_m + band_m` of all of them. With one view point it is the
  host's set. Chosen over a rule of its own for the network: one rule at both ends of a link
  and of a picture, as decided the day before.
- **An entity stands in the cell of its root**, or of its container when it sits in a slot:
  the rule of the cells' files, so that what a host loads round a view and what a server sends
  for the same cells are the same records. The renderer's view still judges an entity by its
  own place: open, for a child whose own place is in another cell than its root's.
- **Relevancy may never reach past residency.** `enter_m` within `radius_m` and `leave_m`
  within `radius_m + band_m` are checked where the two meet (`check_agreement`): a server
  widens the streamer's defaults to its replication, and explicit settings that disagree are
  refused. Chosen over letting them disagree: a mover a seat is shown would stand in a cell
  whose ground that seat does not hold, and nothing would say so.
- **A seat that looked at nothing holds everything**, as every client did before, until its
  first view point; then its document is made a view once (`drop_rest`). Chosen over sending
  such a seat nothing: a game master and a spectator read the whole world, and a client that
  opens the whole project already has it.
- **The records of a cell travel whole, 256 a message, with no budget.** Chosen for this step
  over a budget in bytes: the cells that come in at a walk hold few entities, and a cell of
  plants is the case to measure first.

Why: rule 3 (nothing of it is in the document the server simulates, in the journal or in the
hash: a client's view is its own), rule 4 (`net.state` says each seat's cells, records and
changes, and the rule in force), rule 7 (records are cut by the cell of an entity's root, so
an id means the same on both ends), rule 11 (the cells and the records round a running view
are the rule's own statement at every packet tick, counted; 45 cells and 45 records at the
join; the picture bit for bit a whole build), rule 12 (a hostile resident message is an
error), rule 18 (cells, records, enters and leaves are counted, never timed).

### 2026-12-11: A tourniquet left on costs the limb it is on: the rule is the engine's, the times are a block on the limb's zone, the count is whole ticks, and the limb is lost for good at `lost_after_s`

Roadmap M5, the open item *a limb under a tourniquet does not suffer (about two hours, then
the limb is lost)* of `design/ballistics.md` (`*Ischaemia*`). Decisions:

- **The rule is the engine's, the numbers are the limb's zone's.** A hit zone with a `limb`
  takes an optional `ischaemia {suffers_after_s, lost_after_s}` block; the engine has no
  table of how long a limb bears a tourniquet. Left out, as in every world before it, the
  limb loses nothing. Why: starving under a tourniquet is a capability (AGENTS.md rule 16)
  and how long a body bears it is a thing of the body, a pack's; and a block nobody sets
  moves no hash and no world's text.
- **The count is whole ticks, counted on and kept.** The tick a tourniquet goes on in counts
  as a whole one; the count of a limb adds up over the tourniquets on it and is kept when one
  comes off, so one on the same limb again goes on where it was. Why: rule 3, an integer has
  no rounding to differ by platform; and a limb does not get its minutes back because the
  tourniquet was off for a while (the literature counts the ischaemia, not the dressings).
  Where two zones of one limb with a block are tied, the block of the first tied counts: one
  rule, in the order the tourniquets went on.
- **A straight line between two bands, and lost for good at the second.** The limb keeps 1 of
  what its wounds leave it until `suffers_after_s`, a line down to 0 at `lost_after_s`, and
  at 0 the limb is lost. Why: the literature gives bands (under 2 h of warm ischaemia is low
  risk, 2 to 6 h intermediate, over 6 h a high risk of nonviability: Lammers et al., J Trauma
  Acute Care Surg 2026) and no measured function against time. A cliff at
  `suffers_after_s` would hide the cost until it is paid; a curve would claim a knowledge
  nobody has; a line is the simplest estimate and a closed form a test checks against (rule
  11). Lost for good, not a chance of salvage: the series that saved most limbs after a mean
  of 7 hours did so with a protocol, dialysis and surgery (Lukiianchuk et al., J Trauma Acute
  Care Surg 2025), none of it the simulation's; a pack that wants limbs to bear more sets
  `lost_after_s` higher. The line being an estimate is written in the *Open* of
  `ballistics.md`.
- **The wound's function and the ischaemia's share are kept apart.** What the simulation uses
  is what the wounds and splints leave the limb times the share the ischaemia leaves of
  that. Why: a splint should give what it gives and a tourniquet take what it takes, and the
  order of the two must not change the result: splinted while starved and then unstarved is
  the same limb as unstarved and then splinted. So a splint is judged on what the wounds
  leave, and nothing splints a lost limb.
- **A limb, not the body.** A lost leg carries no weight, as a broken one, from the tick it
  is lost; and the cost stops at the limb: the reperfusion that kills after hours
  (hyperkalaemia, acute kidney injury) is not built, so taking a tourniquet off costs
  nothing. Why: the engine models what a body's state can say with the components it has;
  the systemic cost is a model of its own (blood chemistry), a decision for when a pack
  asks for it. It stays in the *Open* of `ballistics.md`.
- **In the state hash under a mark of its own, only while a limb remembers** (its ticks and
  whether it is lost): what it costs is in the limbs' function already, and a count that
  cost nothing yet is state all the same (a replay that unties a tick earlier must part
  from one that does not). Why the mark and the guard: no pinned hash of any other world
  moves (rule 3), as every mark since the first.
- **`limb_lost` is an event about a character with nobody acting**: `$target` and no `$who`,
  the first of its kind in the triggers, so `When::has_target` says so for it alone.

No hash moved: the native wasmcheck report of this change is the base's for every other
scenario, and `limb-ischaemia` is pinned natively (`treatment-report.md`, in the handover
briefs). Oracles: `gamecraft-sim/tests/it/ischaemia.rs` (the line to the tick, the count kept
and added up, the wound's function apart, lost for good, a junction starving no limb, a
character down and alive starving on, the same inputs twice) and
`gamecraft-engine/tests/it/ischaemia.rs` (the commands, the state, the trigger, a journal
replay, every refusal).

### 2026-12-11: The body pays for the blood coming back, by a rule of the engine and numbers of a pack

The ischaemia's last open item: a tourniquet off after hours can kill by reperfusion. Decided:

- **The rule is the engine's, every number a pack's**, as for the ischaemia itself (rule 16).
  The literature gives bands of time and the outcomes of casualties who were treated, and no
  dose: no health lost against the time a limb was without blood. So the engine builds the
  mechanism with a block of three numbers a pack sets, and says in *Open* that the shape is
  a choice.
- **The shape: nothing, a straight line, a ceiling.** `reperfusion {above_s, worst_at_s,
  takes}` in the `ischaemia` of a zone: the simplest closed form with a floor (under two
  hours a removal is safe), a ceiling (nobody loses more than all of `takes`) and one line
  between; it can be made a step (`worst_at_s` just above `above_s`) or a long ramp. A
  pack that finds a better curve asks for a field.
- **Two counts per limb.** The limb's own count adds up over the tourniquets and is kept
  (the limb does not get its time back); the body's load starts over at every release (the
  blood that came back was cleared). So a tourniquet put back for a moment and taken off
  again costs the body nothing more, where TCCC's "a failed conversion does not reset the
  clock" is about the limb, which is kept. A tourniquet off a limb another still starves is
  no release.
- **It happens at once, off the health**, as the hypotension of a conversion does; a
  character up that loses its last health to it goes down as one that bled out (`cause:
  "reperfusion"`), and one down and alive is judged by the rule a hit is judged by
  (`die_above_damage`), with its own `DeathCause`. Kidney failure over days, a compartment
  syndrome and the limb's slow recovery are not modelled: a model of their own, for when a
  pack asks for it.
- **The load in the state hash under a mark of its own, only while any limb carries one**:
  two plays that untie at different loads must part, and no world without the block writes
  anything, so no pinned hash moves (rule 3).
- **`reperfused` has a `$who`** (the character that took the tourniquet off, itself for
  self-aid), where `limb_lost` has none: something is done here.

Oracles: `gamecraft-sim/tests/it/reperfusion.rs` (the closed form at the floor, one tick past
it, half-way, at the ceiling and beyond; the load since the blood last came back; no release
while another tourniquet starves the limb; down as one that bled out, dead without the
block, down and alive with it, finished above `die_above_damage` and not under it; a lost
limb costing too; a block without `reperfusion` costing nothing; the same inputs twice) and
`gamecraft-engine/tests/it/reperfusion.rs` (the commands, the state, the trigger, a journal
replay, every refusal). No hash moved: the native wasmcheck report of this change is the
base's for every other scenario, and `limb-reperfusion` is pinned natively.

### 2026-12-11: The work of the cover queries is counted in a tick's work, in no hash, and a caller's query counts nowhere

AGENTS.md rule 18 (performance is a feature: count work where a test can, and record before
and after when a hot path changes) for the cover query, whose rays and weighs the low wall
and the relief bound made more. Decisions:

- **A weigh is a place weighed for one body; a ray is one line the query casts through the
  spatial index.** Counted where the query does it (`cover::CoverWork`): at the threats of a
  weigh, at each line of sight (to the eyes and to the chest, again from the highest ground
  within the arrival slack), through the leaves, of the way and of a peek. Chosen over timing
  the query: a time is a machine's, a count is the query's own, the same on every target for
  the same ticks, and it says what to make cheaper.
- **The behaviours' queries are the tick's work; a caller's `query.cover` is a read.** What
  the minds' cover searches did in a tick is `TickWork`'s (`cover_rays`, `cover_weighs`, in
  `sim.state`'s `work` beside `solid_tests` and `task_looks`) and the sums of the run are
  `Sim::cover_rays` and `Sim::cover_weighs`; `Sim::cover_counted` hands a query's own work to
  whoever asks, and the command's query adds to nothing. Why: the work of a tick is what the
  simulation did to the world (rule 4: whatever the engine knows, an agent can ask for), not
  what somebody asked about it.
- **In no hash** (rule 3), like the rest of `work`.

No state hash moved (`cargo xtask wasm-hash`, 95 scenarios native = wasm; the native
wasmcheck report of the base byte-identical but for one). One pinned hash moved on purpose:
`held-back`'s `scout arrived` is the hash of the text of `sim.state`'s answer, which lists
the two counts now; repinned with the reason. Measured on `ai-bound-depth` (four guards
through three rows of walls, 50 s): 30 657 rays and 3 253 weighs before the low wall and the
relief bound (`local/batch4` with the counters ported), 43 137 and 4 835 after, for five per
cent more wall time; the counting itself costs nothing measurable. Oracles:
`gamecraft-sim/tests/it/cover_work.rs`, `gamecraft-engine/tests/it/play_cmds.rs`, and the
counts the scenarios `ai-low-wall` and `ai-relief-bound` pin.

### 2026-12-11: What was seen is an event with its words by key: the simulation says who, how many and where, the language files give the words, and nothing of it is in a hash

Roadmap M7, the item *reporting* of `design/ai.md` (*What is not here yet*). Decisions:

- **The simulation raises the report; it writes no sentence.** A `report` event of the
  simulation says what a member sees (who, which enemy, how many, the enemy's position, a
  bearing and a distance from the reporter and the named zone it stands in), as `contact`
  does. The words are the language files': the event carries a `key` and `args`, and `text`
  is the key resolved in the language in use. Why: the engine holds no English (rule 16: a
  pack's language files override the engine's), the same words serve a trigger, a script,
  a HUD and an agent, and a text resolved once would be in one language for everybody.
- **A member reports what it sees by its own eyes, having noticed it, once per enemy per
  contact.** `seen` is perception's own and knowledge 0.25 is the `REACT_KNOWLEDGE` a member
  reacts from, so a member that is only told never reports and one does not report what it
  has not made out. Once per enemy per contact, and armed again by a lost contact: a report
  for every tick an enemy is in sight is noise an agent cannot read, and a fight that starts
  again is news. Chosen over reporting from told knowledge too: the member told did not see
  it, and the one that did is the lowest id away from saying it in the same tick.
- **A member without the AI numbers does not report.** A behaviour that sets none of the
  numbers keeps the hash of a world without it (`design/ai.md`, *Proven by*), notices an
  enemy too gradually to tell of it in time, and has no cover, no alertness and no stress to
  tell of either (`ai.inspect` reads null). The report itself is in no hash, so this is a line drawn for
  one rule: the numbers are what makes a soldier a soldier.
- **Where is a bearing, a distance and a named place.** A compass bearing clockwise from
  north, as the map's ruler, in eight points of the compass of 45°, and a distance rounded
  to ten metres: what a soldier says on a radio, and words a language file can pluralise.
  The place is the smallest named `zone` that holds the enemy (the porch of a yard, not the
  yard), so a scenario names the places its world wants heard; a zone without a name is no
  place, and in the open the key is `report.sighting.<direction>` without one.
- **`$report` is the words by key, and only in a `message.show` of a trigger on `report`.**
  The message is shown by key, so every player reads it in their own language; `trigger.add`
  refuses the placeholder in a trigger on another event, in another parameter and nested,
  naming the step. A script has `event.key` and `event.args` for the same. Chosen over a
  resolved string: it would be in one language, and the placeholders `$who` and `$target`
  are ids for the same reason (the words are made where the language is known).
- **`ai.reports` lists the reports of the run, outside the world and the hash**, as the
  messages are: the last 64, with `text` resolved anew when listed (rule 4: nothing is
  hidden, and an agent that was not listening to the events of a step still reads what was
  said).

No hash moved: a report is raised from what the tick already knew, through the events a step
hands out, and what is kept of it (`ContactReport::reported`) is beside the contact's own
report, in no state (`cargo xtask wasm-hash`; the native wasmcheck report byte-identical to
the base). Oracles: `gamecraft-sim/tests/it/reports.rs` and
`gamecraft-engine/tests/it/reports.rs` (*Proven by* of `design/ai.md`).

### 2026-12-11: Dead ground is a cover to bound to, judged where the soldier stops and worth its way; a team bounds along the relief where there is no cover

Roadmap M7, the item *a bound along the relief where there is no cover* of `design/ai.md`
(*Teams*, *What is not here yet*). Decisions:

- **Relief is what the query already measures: no second definition of dead ground.** A
  candidate is hidden by the relief of the terrain where it protects and no solid blocks the
  lines (`CoverPoint::hidden_by_the_relief`: `protection` above 0 and `protected_by` null),
  by the rays `query.cover` casts for every candidate, to the eyes and to the chest as the
  threat sees it. Chosen over a slope or a curvature test of the height field: it is the same
  sight the simulation and its rounds use, on any terrain, with no number of its own. The
  fault was not the measure but the budget: only a solid's places had their way looked for
  when a bound asked the query, and the dead ground ahead was never among the eight best by
  score (the nearest places), so it could not be reached. Now a place the relief hides is a
  cover to bound to as well (`Picker::a_bound_cover`, `Mind::choose_team_cover`), and the
  query looks for the way to the covers that gain the most ground towards the threat.
- **Dead ground is where the arriving soldier is hidden, not the point.** Where the relief
  hides a place, the lines must be blocked from the highest ground within `ARRIVAL_SLACK_M`
  (the cover cycle's `COVER_ARRIVE_M`, 0.35 m) of it too. Why: a character stops that far
  from the place it was bound to, and on the 0.6 slope of the test's ground a place the point
  was hidden at by 12 cm had the holder seen 0.3 m short of it. Chosen over a taller target
  point (the top of the head): near a crest the blocking rise is within a step of the place,
  and raising the target changes the line there by a few millimetres, while a step back up
  the slope changes the soldier by the slope times the step. It costs two rays per threat,
  only where that ground is higher, and nothing on flat ground or behind a solid.
- **A place the relief hides closes on the threat by at least half the length of its way.**
  For a solid's place the rule of 2026-12-07 stands (a metre of bearing at least, the most
  progress in steps of 2 m, the shorter way). Why: dead ground runs along a fold, and with
  the enemy straight ahead a 15 m bound along the last fold still gained a metre and a half
  of bearing on one side of it and four on the other, and the team shuttled from one end to
  the other (found by the test: 14.7 m moved in the last five seconds). A bound along a
  wall gains a place to fire from; a bound along a fold gains nothing unless it closes.
- **Taking cover is as it was**: a team takes cover behind a solid, and where there is none
  the cycle's own choice among all candidates, which is how the team comes to stand in dead
  ground in the first place. A member without dead ground ahead holds behind the cover it
  has, as one without a row ahead does.
- **A look over a crest is not here.** Behind a rise a holder peeks by a sidestep as behind a
  wall, back up the slope where that lets its eyes over the crest; the query tests a peek
  against the solids and not against the slope, so from the foot of a cliff it can offer a
  point on top of it. Left as it is: it is the peek's rule on any steep ground, not the
  bound's, and the holder at the foot is hidden all the while.

No hash moved: the AI scenarios and the examples are flat or behind solids (`cargo xtask
wasm-hash`; the native wasmcheck report byte-identical to the base). Oracles:
`gamecraft-sim/tests/it/relief_bound.rs` (*Proven by* of `design/ai.md`).

### 2026-12-11: A low wall is cover for a crouched body, weighed with the character's own heights; a guard takes its stance from its alertness

Roadmap M7, the two open items of `design/ai.md` left by *Cover* and *A stance from
alertness*: crouching behind a low wall, and a stance from alertness for a guard. Decisions:

- **A place a threat sees a standing body at is weighed again for the same body crouched,
  and is the crouch's where that body is hidden there.** `Picker::behind_a_wall`
  (`gamecraft-sim/src/cover.rs`), for the places around every solid that is not a fallen
  trunk. Why: the character's own eyes and chest against the top of the solid decide, so no
  height of a wall is assumed, nothing is data a pack sets, and the body is the one the
  simulation puts there (`Body::in_stance`, as a trunk's places are). The place keeps its
  score and gains the peek of a place the standing eyes see over: the behaviour hides down
  and rises at the place itself to fire, as it does behind a trunk (`hide_stance`). Chosen
  over a fixed "a wall below eye height is cover" (a 1.5 m wall was called cover while the
  enemy saw the soldier over it, 2026-12-06) and over a stance the query would ask a pack
  for.
- **A body that is down gets the answer a standing one would.** A character is asked with the
  posture it has, so a soldier on its way into the crouch asked with a body that was hidden
  in every place behind the wall, ring points included, while the place at the wall came back
  as standing cover without a peek: it scored below a ring point and the soldier left its
  wall for it. Now a place around a solid is cover standing where it hides the body standing
  tall, and the crouch's where only a crouched body is hidden, whoever asks; the other places
  are weighed as the body is, as before. The places the standing body is hidden at are the
  same bits as before.
- **A guard's mode is its alertness.** `patrol::guard_mode`: alert from `alert_at` or while it
  reacts to an enemy it does not see, wary from `wary_at`. Why: `Patrol::mode` is a patrol's,
  made of what it remembers (the shot, the corner, the place it searched), and a guard keeps
  none of that and must not (it would be hashed under the patrols' mark, and it has no route
  to stay on); what it is wary of is what the simulation already says. So the flag costs a
  guard nothing until it is set, and nothing new is hashed: the stance is what the input asks
  for, and the cover is hashed as it was (point, protection, phase), by where it is.
- **A cover that names a stance is the body's, before the flag.** `in_its_stance` leaves the
  crouch of wariness to a cover that asks for one (a trunk's, a low wall's), as it already
  left a body the cover asked to lie.

Every hash of a world that sets none of it holds: no scenario and no example has a wall that
hides a crouched body and not a standing one where a behaviour with the cover numbers looks
(`cargo xtask wasm-hash`). Oracles: `gamecraft-sim/tests/it/low_wall.rs`, `contact.rs` and
`gamecraft-engine/tests/it/ai_cmds.rs` (*Proven by* of `design/ai.md`).

### 2026-12-10: A river can cut its bed into the ground, as a layer derived over the ground the roads made

Roadmap M3 (`design/water.md`, *A river cuts its bed*): the ground under a river was whatever
the terrain said, so a river lay over a meadow like a film of water and was as deep
everywhere. Built as the levelling of a road is (`gamecraft-world/src/bed.rs`, `ground.rs`;
`water.add` and `water.set` take `river.bed`). Decisions:

- **An option of the river, off by default.** `river.bed = {depth_m, bank_slope?, blend_m?}`
  on the component (`water.add`, `water.set`; `null` takes it away). Left out it is not
  written, so no document, file text or state hash changes. `depth_m` is required: a bed says
  how deep the water is over the centre line. Chosen over terrain edits generated from the
  river, as for a road's levelling: those would be results kept in the document and would
  follow a moved river only through a script.
- **What one river does.** A sample of the ground is lowered to the surface at the nearest
  station of the course less `depth_m` over a share that falls from the whole at the centre
  line to nothing at the bank: the whole depth out to `half_width - depth_m * bank_slope`
  (the flat floor), a straight bank up to the surface, reached exactly at the water's edge,
  and beyond the bank, over `blend_m`, the ground that stands above the surface comes down
  to it with a smoothstep. A river too narrow for its banks at that slope has a V for a bed.
  The width is the one at that station, so a river that widens and narrows cuts a bed of the
  width there. `bank_slope` is metres out per metre up (2 by default: one in two).
- **Never a fill.** The cut takes away and never adds: where the terrain already lies below
  the profile it stays (a river in a hollow of the terrain's own), and on a slope the cut is
  in the upper bank only. So `depth_m` is the least depth of the middle. Chosen over setting
  the height: a river that built ground up would raise a road that fords it.
- **Where rivers meet, the deeper cut counts**, of two whose beds reach one sample.
- **After the roads.** Every road that levels the ground is applied before any river cuts: a
  river cuts its bed out of the ground the roads made. A road that fords the river is cut
  down to the bed where the water is and level elsewhere. Chosen over the other order: a
  road's levelling sets the height, so a road applied last would fill the bed in.
- **One ground, nothing stored, exact by tile.** The bed is made again with the ground
  (`World::build_ground`, `rebuild_ground`), in the one field every reader is handed: the
  queries, the simulation (wading, swimming, wheels, rays), the navigation mesh and the
  picture. A sample's cut height reads that sample alone, so a rebuild computes again only
  the tiles the change touches (the zones of the rivers that went, came or changed) and is
  bit for bit the whole build; the terrain's own field is kept beside the ground while a
  road levels or a river cuts. The maths is `+ - * /` and `sqrt` on `f64`. A river's speed
  is no part of its cut: changing it moves no ground.
- **With the entity.** The depth scales with its height, the blend across, and the bank's
  slope as the width against the height; the course is turned and scaled as the water's is.
- **Capped, and refused by name.** `depth_m` 0 to 1000 m, `bank_slope` 0.1 to 100,
  `blend_m` 0 to 1000 m, each refused naming `water.river.bed.<field>` with the value and
  the range; a `bed` that is no object, one without `depth_m` or with a field that does not
  exist is refused naming `river.bed`. A river may cut at most `RIVER_BED_WORK_MAX`
  (16 777 216) terrain samples under its course, grown by its reach; `World::validate`
  refuses more, naming `water.river.bed`, so a command that would make one changes nothing.
- **The same while playing.** `water.set` with a bed acts on the running world: the running
  ground takes it and the document waits until the result is kept.
- **The water's edge is dry ground.** Where the bank comes up to the surface the ground equals
  the level, and water is where the ground lies below the surface, as it was for an area: so
  the last sample of the bank is ground.

Why: rule 1 (a block of the component, set by two commands, also while playing), rule 2 (data
in the document, nothing derived kept), rule 3 (the same bits natively and in wasm: the
`river-bed` scenario of `gamecraft-wasmcheck`, a walker stopped at the wading depth and a
swimmer crossing), rule 4 (`query.ground_height` says the bed), rule 8 (three fields with
ranges and units), rule 11 (the profile in closed form at the samples, never a fill on a
slope, the deeper cut where two rivers cross, a road levelled first, a rebuild the bits of the
whole build, two runs one hash), rule 12 (a hostile bed is refused by name; `panic_hunt`),
rule 17 (the GPU test that draws `render-water-river-bed.png`, the valley with the river in it
against the same river buried under the meadow; looked at on 2026-12-10 on a software
adapter: the water, its edge and the rock of the banks are where the profile says, and a bank
at 45 degrees is rock, as any ground that steep is).

### 2026-12-09: The wetness of the ground is state that follows the rain over time, a world loads as wet as it rains, and it is in the hash only while the ground is not as wet as the rain

Vehicle dynamics step 2's second open item (`design/vehicle-dynamics.md`, *Step 2*: a wet surface
that dries). In `gamecraft-world` the data (`wetness`, `wetting_rate_per_s` and
`drying_rate_per_s` of `environment`, their ranges and defaults; the text of the static hash
without the wetness), in `gamecraft-sim` the model (the module `wetness`: one number, stepped
at the end of every tick), in the engine the commands and the readings, in
`gamecraft-wasmcheck` the scene `surface-dries`.

- **One number for the whole world.** `environment.wetness`, 0 to 1, is how wet the ground is,
  and every wheel's share of its grip is `share x (1 - 0.3 wetness)`: the same 0.7 at 1 as the
  rain gave at once until today. Chosen over a wetness per surface or per tile (as the ruts
  are): a tyre reads one lookup, nothing is allocated, the hash writes one number, and no
  world says anything new. What is lost: a road under trees dries as fast as the open field.
  A second number comes when a game asks for it.
- **A straight line, at the end of the tick, at the rates the world names.** Up by
  `wetting_rate_per_s` while the rain is heavier than the ground is wet, down by
  `drying_rate_per_s` once it is lighter, clamped at the rain: a sum and a clamp per tick in
  a fixed order, so the oracle is the closed form `min(rain, w0 + rate x t)` and
  `max(rain, w0 - rate x t)`, and the bits are the same natively and in wasm. Chosen over an
  exponential approach: the brief's times (about a minute of wetting, ten of drying) are exact
  with a line and only asymptotes with an exponential, and the corner where the ground reaches
  the rain is not visible in a tyre's grip. The step is the last thing a tick does, so the
  wheels of a tick read the ground as the tick before left it: a reading is a tick behind,
  which the tests allow for; and the rounding of 36 000 small steps leaves a soaked or a dry
  ground a tick or two late.
- **The defaults: 1/60 and 1/600 a second; the range above 0 to 1.** A minute from dry to
  soaked and ten minutes from soaked to dry, in a straight line; above 1 a second the ground
  would jump in a tick. The rates and the wetness are written only when set.
- **A world loads as wet as it rains.** `wetness` null (the default) is the rain's own value:
  every world of steady rain drives as it did, to the bit. A document may say otherwise (a
  road still dry under a shower that has just begun: `"wetness": 0.0`), a value that is the
  rain's own is nothing (a run settles it), and a run a session keeps writes the wetness only
  while the ground is not as wet as the rain. Chosen over starting every world dry: that
  would have moved the hash of every wet play (Ridgeback Run in the rain) for a state nobody
  asked for.
- **The rain a world is given before its first tick is the weather it starts in.** No tick has
  passed: the command is the document's, as a start menu's choice or a scenario's opening is,
  and the ground is as wet as the new rain, at once. Chosen over following it there too: the
  wet race of Ridgeback Run turns the rain on at tick 0 from its rules, and its driver's
  recorded lap (115.5 s on a soaked road) would have started on a road that wets under it and
  not won. From the first tick on, a change of the rain is a change while the world plays.
- **A rain that moves while the world plays is followed, not copied: the ground keeps the
  wetness it had.** The take-over of `gamecraft-sim` carries it over, whatever path changed
  the rain (a command, a script, a game master), and the ground wets or dries towards the new
  rain over the minutes the rates say. `wetness` given soaks or dries the ground at once, and
  `wetness` null together with a new rain is that rain's value at once. A document that is
  not played keeps only what it says: an editor's `rain: 0` is a dry world. `environment.set`
  does the same itself, so its answer says the truth the same tick.
- **In the hash, and in a kept run, only where it differs from the rain.** The tick writes
  `wetness` into the running world's environment only while the ground is not as wet as the
  rain; the state hash writes it then and only then, under its own mark; and the text the
  static hash is taken of leaves the wetness out, as it leaves a character's place out, so two
  runs whose grounds start apart hash alike once both are as wet as the rain. `sim.state`
  lists `wetness` on the same condition; `world.inspect`, `environment.set` and `gm.overview`
  always say how wet the ground is, with the rates in force.
- **Hashes: no scene and no pinned play moves; two committed journals are written again, with
  the reason.** A world of steady rain hashes as before (the wetness is in the hash only while
  the ground is not as wet as the rain, and the text of the static hash leaves it out): the 92
  scenarios of `gamecraft-wasmcheck`, Ridgeback Run in the rain included (its rain is set
  before the first tick), the engine's `hash_pins` and every pinned hash of the simulation's
  and the CLI's playthroughs stayed, to the bit. The two directed games turn the rain on while
  the world plays: the game master of `gm-scenario` at 10 s (a drizzle, 0.4) and the fog bank
  of the Skirmish at 43.5 s (1.0). Their committed journals (`examples/gm-scenario/directed.journal.json`
  and `examples/skirmish/directed.journal.json`) are written again with `GAMECRAFT_BLESS`:
  from the tick of the command on the ground wets over a minute where it was wet at once, and
  the hashes in between are others. The end of the `gm-scenario` game (tick 3300) is not moved,
  `dccf3d3e36dc3707`: its ground is as wet as its drizzle by then. The end of the Skirmish
  game moved, `8e65dacad9eefe70` to `c24364ee019be538`: 11 s after the fog bank the ground is
  a fifth wet. The commands, the ticks and the game master's moves are the same; only hashes
  changed.
- **Not in this step, and said so in the design.** The picture: `view.render` and the window
  draw the rain's own look (`rain`) and no puddles that follow the wetness (the picture's key
  ignores the wetness, so a drying ground does not set the sun, the sky and the water again
  every frame); a wetness per surface or per place.

Why: rule 3 (the step is a sum per tick in a fixed order, and the state hash is the oracle:
pinned natively and in wasm), rule 4 (`sim.state`, `world.inspect` and `gm.overview` say the
wetness; a refusal names its field and the nearest valid value), rule 6 (a game master turns
the rain on a running world and the ground follows; `wetness` acts at once), rule 8 (the rates
have ranges and named defaults), rules 11 and 12 (each behaviour has a test that failed before;
a hostile number is refused or ignored, never a panic).

### 2026-12-09: The breath under water is every character's whose head is under, a wader's as a diver's, with the `swim` block or without

Roadmap M3 water, *The breath of a character that wades with its head under water*
(`design/water.md`, *Diving and breath*). It takes back the decision of 2026-12-08 below that
the breath was a swimmer's only. Decisions:

- **The water is asked of the head of every character on its feet**, where its eye is by its
  stance and size (`Sim::eye`), and of every character that keeps a breath, so that what it
  spent comes back; never of a body that was down before its head went under. Wading,
  swimming and diving are one rule, as the roadmap item asks: a character standing on the bed
  of deep water with its head under it was the odd one out. A head over the surface costs
  nothing, however deep the water is at the feet: a default character wades dry up to 1.5 m,
  as deep as it wades.
- **The capacity is the `swim` block's `breath_s`, the block on or off**, else
  `SWIM_BREATH_DEFAULT_S` (30 s): the number lives in the block, and `enabled` only says
  whether it swims.
- **A wader that goes down keeps its record and spends nothing**, as a diver that is down
  does, and drowning while wading is the same death: `cause: "drowning"`. In deep water such
  a body floats with its chest at the surface, as any body that is down does (2026-12-09,
  *The pose in the water*); where the simulation then puts its eye over the surface it is
  said to surface, and its breath comes back though it is down, as for a diver.
- **The record, the events and the hash are as they were**, so a world where no head goes
  under water keeps every hash. A character on the bed of deep water keeps a breath from now
  on, and the checkpoints of such a scenario move with it.
- **Per-character wading depths stay open** (a pack's numbers).

### 2026-12-09: A plate's width is `width_m` in metres across its zone's axis, and a band per side is a `bands` map that overrides the plate's own

M5, the last plate item of `design/ballistics.md`, *Open*. A plate covered the quadrant of each
of its sides over one band of its zone, so a SAPI on a 38 cm chest covered the flanks and a
high-cut helmet needed two or three plates (one record of wear each). Decisions:

- **A width in metres, not an arc in degrees.** Armour is sold and measured by its width (a
  medium SAPI 24.1 cm, an ESBI 15 cm), so a pack copies the number from the specification and
  the meaning does not change with the zone it lies on; an arc would have to be worked out
  again for every zone and every body. It is measured square to the side's axis and the
  zone's axis, the plate's silhouette seen from its side: a round so many centimetres beside
  the axis meets it or not, a closed form a test can check. With a width a side is that side's
  half of the zone within the width, not its quadrant, so a plate wider than its quadrant
  wraps round into the flank; a plate `all` around has no side to be centred on and is
  refused one.
- **A band per side is a map of overrides, not a new type for `from` and `to`.** `bands:
  {"left": {"from": 0.8}}` names only the sides that differ, and a value left out is the
  plate's own, so a high-cut helmet is the helmet with one line more. Making `from` and `to`
  a number or a map would have changed the type of two fields every reader of a plate uses
  (the fall's boots among them); a separate map leaves them as they were. The keys are the
  sides the plate lies on, and `all` is refused as a key: the plate's own band is that.
- **Absence is the old path, not an equal one.** A plate without `width_m` and without `bands`
  goes through the code it went through, so no hash can move by a rounding of a new formula.
  The written text of such a plate is unchanged too (both are left out when not given).

Why: data names the thing as its maker measures it (AGENTS.md rule 8, units are not assumed),
the document keeps a stable, diffable text (rule 2), and the state hash of every world without
the new fields stands (rule 3).

### 2026-12-09: a body's centre of mass is moved by an offset added to the derived centre, not set as an absolute centre

A pack tuning a vehicle asked for a way to lower its body's centre of mass, to tune the pitch
under braking. The `body` component takes `centre_of_mass_offset_m: [x, y, z]`, metres along
the body's own axes, added to the centre the physics library derives from the body's
colliders (`docs/design/physics.md`, *The centre of mass*).

- **An offset** because the derived centre is not fixed: an attachment with a mass moves it,
  and it is taken on and off while a world runs. An offset says the same thing before and
  after ("this body is heavy low down"), composes with what the body carries, and its zero is
  exactly the body every world had, so no hash of a world without the field moves. An
  absolute centre would silently undo the attachments' weight, or have to be given again at
  every change.
- **The mass and the inertia about the centre stay.** The offset says where the body weighs,
  not how it is spread; this is what the centre-of-mass setting of the common engines does,
  and it keeps the field to one meaning. Each collider that weighs gets its own mass
  properties back with its centre moved, so the library's own sum is the body's and nothing
  of ours keeps a second centre.
- **Two limits, by who can know.** The document checks what it can see: finite, at most 100 m
  either way. The simulation knows the colliders and refuses a centre more than 1 m outside
  the box around them, naming the field and the nearest offset; the body is left out and
  `problems` say so, as for any body that cannot be built. A metre leaves room for ballast
  under a floor; more makes every contact a lever.
- **Changed with `body.add`** on the document and on a running world, where the body is made
  again at rest, as for its mass. A change that keeps the body's motion can come when a game
  needs it.

### 2026-12-09: A seat fits its seated pose with a `cushion` and `feet` point, says a standing occupant with `posture`, and only a cushioned seat moves the simulation's eye

Roadmap M4, step 8, vehicles, and M6, animation (`design/physics.md`, *Seats*;
`design/animation.md`, *Sitting*; a pack's request: a crewman on a low seat with his head
through the roof, and a gunner who should stand in his ring). Decisions:

- **Points in the entity's frame, as `position` and `eye` are.** `cushion` is the point
  between the hips' joints, `feet` the point on the floor between the soles, both optional.
  Rejected: a cushion height and a leg room as numbers relative to `position` (a seat's
  cushion is not always over its base: a bench's is behind it), and a whole seat pose asset
  (the engine makes the pose from the skeleton, as for every seat so far). The joint, not the
  cushion's top, is the point: the closed form a test can check, and a pack measures it as a
  hand over the cushion. `position` stays the floor and the body's base, so nothing else of a
  seat (exit, hit, hash) changes meaning.
- **`posture: "sit" | "stand"`, default `sit`, written only when `stand`.** A text, not a
  boolean, so a later posture (kneeling, lying in a bunk) is one more value and no new field;
  a role does not imply it (a pack's gunner may sit at a remote sight). A standing seat with a
  `cushion` or `feet` is refused, naming the field.
- **The simulation sees the eye only of a cushioned seat.** The eyes of its occupant stand over
  the cushion by its eye height less 0.52 of its height (`SEAT_HIPS_SHARE`, the hips' joint of
  a standing body, as people measure; the skeleton of the picture is not the simulation's),
  for its camera and for the shots of its own weapon (`Sim::bore`), because a shot from a
  standing body's eyes over a low seat leaves through the roof. Perception, cover and sound
  still take a standing body's eyes over the base (open in *Seats*): that changes what others
  see, a larger change of its own. A standing occupant already had a standing body's eyes over
  the seat's floor, so `stand` changes the picture only. An `eye` given wins over the
  cushion, for the camera and the shots alike. Every world written before the fields hashes as
  it did: the fields are written only when given, and nothing is read from a seat without them.
- **Every reader of a character's eyes asks `Sim::eye` (the same day, later).** The open point
  above is built: perception, cover and sound now take the eyes of the one in a seat with a
  `cushion` or an `eye` from where the seat puts them, through that one function, and its
  chest is as far from them as a standing body's (a rigid torso); a cover query hides from a
  seated threat where its eyes are and weighs the place a seated character sits as it sits;
  `entity.get` and `vehicle.inspect` report it as `eye_m`. Chosen: the one function over a
  rule per reader, because three readers each held a copy of a standing eye. Still open in
  *Seats*: its own shots in a seat with an `eye` and no `cushion`, what it throws, what
  others aim at. No hash moves for a seat without the fields: nothing is read from one.
- **The renderer gets the fit through the seat it already had.** `Seat::Fitted(SeatFit)` and
  `Seat::Stand` are variants of the render crate's `Seat` (and `SeatState` of the automation),
  so no body motion grew a field; the host makes them from `Sim::seat_pose`, which turns the
  points into the occupant's own frame (`gamecraft_world::Seat::fit`). The legs are solved with
  the leg solver of the feet on uneven ground under any shift, not only a vertical one
  (`plant_leg_by`); the seat of today goes through the same code with a vertical shift and
  keeps its bits.

### 2026-12-09: The network model: an authoritative server that replicates relevant state, clients that predict what they play, and the seven forks closed

M9. The developer gave the target on 2026-12-09 and left the model to whoever builds it: one
open world tens of kilometres wide with AI, vehicles and props, up to about 64 to 128 players
and game masters, late joins and returns over sessions of hours, native and browser clients
together, and a player's own character and vehicle that answer at once at 50 to 200 ms. The
proposal of 2026-12-05 (every client simulates the whole world from the server's journal, with
rollback) was written before that target and is replaced; `design/networking.md` is rewritten
to the model below, with its sources. The seven forks of *Networking model* (*Open*) are
closed:

1. **The model: an authoritative server with state replication by relevancy, and prediction of
   the player's own entities.** The server alone simulates the world; each client is sent the
   quantised state of the entities relevant to it, as acknowledged differences, most urgent
   first, within a byte budget; a client predicts its own character and the vehicle it drives
   with the same simulation code and corrects itself against the server's exact answer.
   *Rejected:* the proposal's input-authoritative journal with rollback (the client's work
   grows with the world and is redone on every correction, at a cost of the latency in ticks;
   the public record has it at 2 to 8 players and nothing near 64; a join pays for the
   session's length; every client holds everything), and plain lockstep (the same, plus a
   round trip of input delay and a wait for the slowest peer).
2. **The whole world on every client: no.** A client holds the static document and the moving
   entities relevant to it, and nothing else. *Rejected:* accepting that a browser can read the
   whole world, which the proposal itself ruled out for play against strangers; a server for
   128 people is that.
3. **Behaviours are simulated by the server alone.** A client receives what they do, as state,
   document edits and events. *Rejected:* behaviours on every client, which need every input
   they read, the whole world again.
4. **The transport: one link of datagrams; WebSocket first, WebTransport second, WebRTC not.**
   The protocol treats every packet as one that may be lost, repeated or late, and builds its
   own small reliable channel for what must arrive, so the same packets run on a WebSocket
   (every browser, never lost, sometimes stalled) and on WebTransport datagrams (Chrome 97,
   Firefox 114, Safari 26.4; Baseline since March 2026), which a client tries first once the
   link exists and falls back from. *Rejected:* a protocol that needs TCP's order (it would
   keep head-of-line stalls for good), WebTransport alone (older browsers, networks that block
   UDP), and WebRTC data channels (ICE, STUN, TURN and a signalling channel for a client and a
   server that need none).
5. **The snapshot at join: the document and the neighbourhood, never a replay.** A joining
   client receives what the server's document differs by from the project both opened, as one
   compacted document, then the relevant entities whole, nearest first, as any client without
   baselines does. Its cost does not grow with the hours played. *Rejected:* a save replayed
   with ten-minute epochs (it bounds the replay instead of removing it, and needs the whole
   world on the client), and a binary snapshot of the whole simulation (the same). Epochs
   stay, as the persistent server's own saves.
6. **An absent player's character: a neutral input by default**, with `hold`, `release` and
   `remove` as the document's other choices, after 10 seconds without a packet; the seat is
   kept 300 seconds for its token. *Rejected as the default:* holding the last input (a
   character that walks on and keeps firing with nobody there).
7. **The bind address: `127.0.0.1` by default**, opened on purpose by the host. *Rejected:*
   listening on every address by default (a server nobody meant to publish).

What goes with them:

- **Determinism is kept and is no longer what carries a session.** The server's journal, its
  saves and its state hash are as they are; the client's predictor is the simulation itself,
  so a prediction is wrong only when something it could not know touched it; and a server
  with its clients over the loopback is a pure function of its seeds. A client has no state
  hash of the server to compare, so three exact oracles replace it: a replica equals the
  server's quantised state of the tick it is labelled with (built, step 1); a hash over the
  replicas a client acknowledged (step 7); and the predicted character against the server's
  unquantised state at each acknowledged input (step 4). M9's *Done when* is reworded to
  them.
- **State is quantised to integers on the server** (a millimetre, a 65536th of a turn, a
  centimetre a second), so equality is exact and a difference is small integers. A millimetre
  holds over the whole range: distance from the origin costs bytes in a first record, never
  precision.
- **Baselines are per entity, not per snapshot**, moved by the acknowledgement of the packet
  that carried the state. With a byte budget not every entity is in every packet, so a
  snapshot both sides hold whole does not exist.
- **The server is the only authority.** No client owns a body or decides a hit; shared
  authority is documented as fit for co-operative play only.
- **Lag compensation rewinds what the shooter saw, capped at 250 ms**, and a game may change
  the cap or turn it off.
- **The numbers are a start, each a named constant or a field of the configuration**: 20
  packets a second, 1200 bytes a packet (192 kbit/s a client at the worst), relevant within
  1000 m and until 1100 m, 100 ms of interpolation delay. Step 9 revisits them by measurement.
- **Ten steps**, each for one worker with a *Done when* a machine checks; step 1, the
  replication core without a socket (`crates/gamecraft-net`, L4), is built with this
  decision.

Why: the target is the scale at which the public record has one model and not the other
(`design/networking.md`, *Why not the proposal of 2026-12-05* and *Sources*); a browser client
must do work that does not grow with the world; and rules 3, 4 and 11 are kept by oracles
that fit a client that holds a part: exact where the model promises exactness, and said where
it does not.

### 2026-12-09: `glamx` 0.3.1 is built from a patched copy, so that the eigensolver of every body's inertia goes through `libm`; the copy goes when upstream has the change

Pull request 33: CI's `wasm-hash` job refused `decomposed-crate`, the first scenario whose
body has an inertia tensor that the eigensolver of `glamx` diagonalizes with trigonometry. A
temporary loupe of the physics (the parts, the mass, the centre of mass, the principal
inertias, the contact pairs, each hashed on its own) named where the two targets part: the
parts, the mass and the centre of mass were the same natively and in wasm, and the body's
principal inverse inertias and their frame differed in their last bits.

- **The cause is in `glamx`:** `DSymmetricEigen3::eigenvalues` calls `acos` and `cos` as
  inherent methods of `f32` and `f64` whenever its `std` feature is on; it imports
  `simba::scalar::ComplexField` only without `std`. parry diagonalizes every inertia tensor
  with it (`MassProperties::with_inertia_matrix`), and parry's `enhanced-determinism`, which
  routes the library's own maths through Rust's `libm`, does not reach those two calls. A
  tensor whose `r` lies just under 1, where `acos` is ill-conditioned, so took glibc's result
  natively and the wasm libm's in the browser. The tensor of a box or a ball in the frame of
  its body is diagonal, which the solver reads without trigonometry: the bodies of the
  scenarios before this one agreed on every target.
- **The fix is three calls, upstreamable:** `ComplexField::acos(r)`, `ComplexField::cos(phi)`
  and `ComplexField::cos(phi + 2.0 * pi / 3.0)`, unconditional (`vendor/glamx/GAMECRAFT.md` has
  the patch). With `libm_force` on they go through `libm`; with plain `std` they are the
  inherent methods again, so nothing changes for a user of the crate without that feature. The
  published crate is copied to `vendor/glamx` with that one change and patched in with
  `[patch.crates-io]`: a dependency like any other, excluded from the workspace, so rule 19
  (the physics library is named in one file) and rule 13 stand. Chosen over an eigensolver of
  our own (parry calls its own, inside the adapter, for every collider), over canonicalising
  the parts (they were already the same) and over waiting for upstream (the state hash is the
  oracle of rule 3 for every body of several parts, and a release that changes those last bits
  again would move every native checkpoint a second time).
- **The native checkpoints moved once**, for every scenario whose body takes that path: the
  native run now computes `libm`'s bits, the ones the wasm run gave all along. They are
  re-pinned natively, in CI, and each old and new value is listed in the pull request.
- **The copy is dropped** when a release of `glamx` has the change: delete `vendor/glamx`,
  the `exclude` and the `[patch.crates-io]` entry of the root `Cargo.toml`, run
  `cargo update -p glamx`, and remove the row of `ATTRIBUTION.md` and the section of
  `docs/development.md` (`docs/development.md`, *Dropping the copy*).

### 2026-12-09: The cells of a tick hold every capsule a substep can test, and a substep tests the posture of the moment

M5 step 4, the last line of `design/ballistics.md`, *Open* (the cells themselves date from
2026-11-29). Auditing them against that line found that a round changes a body while the
tick's rounds still fly: a wound that breaks a leg drops it at once, and from the next substep
on the walk over every character tested the lying body where the cells tested the standing one.
The two lookups gave different hits, and a different hash. Decisions:

- **The list is a list of capsules, not of characters.** Each character is in it with the
  capsule of its posture where it stands, and with the capsule of where `Posture::dropped`
  puts it when that is another capsule; each in the cells of its own footprint, with its own
  heights. Those two are every capsule a substep of the tick can test: the characters move
  before the projectiles fly, nothing writes a position while they fly, and the one thing a
  round writes is that posture, of which `dropped` is idempotent. A third posture would need
  a third capsule: whoever adds one to the flight adds it to `cells::rebuild`, where the
  oracle of the tick (`tests/projectile_cells.rs`) will say so.
- **Both lookups go through one test, on the posture of the moment.** `combat::impact` computes
  the capsule from the posture the body has when the substep tests it, as the walk always did;
  the cells only have to offer the walk's candidates, a superset in id order. The walk was not
  frozen at the rebuild instead: what a run did before the cells existed is what the walk does,
  and no hash may move.
- **No new cap and no new constant.** A lying capsule touches one to four cells beside the
  standing one's, so `MAX_CHARACTER_CELLS` and the margin serve each capsule as they served
  one. That the footprint grows is paid for with a per-capsule height: a round at the height
  of a standing body's chest is not offered the body that lies where it crossed a cell, so
  the count of the scene below did not move.
- **The work is counted, not timed.** The scene is 200 characters with 50 rounds in flight,
  counted after the shooters' grace: by the walk 250 characters on every ask (the 250 of the
  world: a multiple of the count is the oracle), through the cells 0.016 tests per substep,
  the day before the change and the day itself alike (`design/ballistics.md`, *As built: the
  cells cover the whole tick*). A release timing was not taken: no build server for this
  change.

Why: the walk is the reference by design, so the cells must give its hit wherever the two can
meet (`CharacterLookup`), and the state hash is the oracle of that (AGENTS.md rules 3 and 11);
and the engine keeps counting what it does (rule 18).

### 2026-12-09: The pose in the water is the picture's, from what the host hands over; a drowned body floats with its chest at the surface, and no hash moved

Roadmap M3, water: the two open items of `design/water.md` (*The pose in the water*). Decisions:

- **The pose is the picture's.** A swimmer stood upright in the water and a diver went down
  feet first because the simulation knows a character in the water by its base, the level it
  floats at and its velocity, and nothing of a pose. The host now says of a body that it swims
  and whether its eye is under water (`BodyMotion::swimming`, `under_water`, from
  `Sim::swimming` and `Sim::diving`), and the renderer reads the way up or down off the
  velocity the simulation reports. Chosen over new state in the simulation or a `pose` field
  in the document: a pose is derived, the same inputs give the same picture, and nothing is
  hashed (rule 2). No new command or parameter was needed.
- **The whole body is turned by named angles about the level it floats at**: a swimmer 75
  degrees forward (`SWIM_TILT_DEG`: its chest at the surface, the top of its head out of the
  water), a diver going down 135 (`DIVE_TILT_DEG`: head down, the angle a default body's head
  clears the bed with), one rising 25 (`RISE_TILT_DEG`). The point it turns about is
  `float_depth_m` over the base, which stays where it was: the point the simulation keeps at
  the surface. Chosen over a pose made limb by limb, as sitting is: a body in the water has no
  ground to plant anything on, and a stroke is a capture's.
- **Clips first, a turn after.** A model whose file holds a clip named `swim`, `dive_down` or
  `dive_up` (or `surface`, `dive`, `rise`) plays it looped, its chest kept at the level the body
  floats at; one without, the engine's mannequin among them, is turned whole, its limbs the
  idle's (it plays no locomotion clip in the water and no foot of it is put on ground). The
  names are the locomotion clips' own style, lower case with an underscore, and what a capture
  is called is the retargeting's business (`mocap.md`): the names are looked up after it.
- **Every change is eased**, and the first picture is whole: a clip comes in over 0.2 s while
  the one before plays on under it, the turn at 270 degrees a second.
- **A body that is down floats with its chest at the surface.** The water is ground to it in
  deep water at the surface less `DROWNED_FLOAT_DEPTH_M` (0.3 m, a default character's
  `radius_m`: an estimate), block or none: the dead do not swim, they are buoyant. It rises
  there from wherever it went down at the buoyancy speed, never in a tick, and a flow carries
  it along. It is drawn lying on its side as it always was: at that depth the middle of it is
  at the surface and its face in the air. Chosen over a deeper lying depth for every floating
  body or a new document field: only a body that is down changes, so every world without one
  keeps its hashes, and nothing is stored. `gamecraft-wasmcheck`'s `drowned-float` scenario
  plays it natively and as wasm.

Open after this: a stroke and a dive on the models, and where a diver's eye is in the picture
(the simulation has a diver standing in the water; a first-person camera is not in the drawn
head while it dives).

### 2026-12-09: A model with a `body` takes the `decomposed` collider: its meshes split into convex parts by the library's V-HACD, behind the physics adapter

Item 11's open point: a crate, an L-shaped beam or a chair that moves is a body whose hollow
stays open, where the `convex` hull of its mesh had a lid over it.

- **`collider: "decomposed"`**, or `{"shape": "decomposed", "resolution": 48, "max_parts":
  8}`: every collision mesh of the asset (as the `trimesh` collider reads them) is split into
  convex parts, and a body of the model is one rigid body with one collider per part, each a
  `ConvexPolyhedron` the library meets as it meets a hull. A fixed model with the collider
  meets as the parts too (a character, a ray, a projectile). Chosen over a triangle mesh for
  a moving body (which has no inside: refused with `trimesh`, as before) and over the hull
  (which fills a hollow).
- **The split is the library's own V-HACD** (its port of Mamou's *Volumetric Hierarchical
  Approximate Convex Decomposition*, in the pinned `parry3d-f64`): no dependency is added and
  it stays behind the adapter (`gamecraft_sim::physics::decompose`, the only file that names
  the library). The tree is cut until a part is nearly convex, in at most 128 leaves however
  few parts are wanted, so a crate comes apart into its floor and its walls; the cap is kept
  by merging, where the smallest part goes into the neighbour whose hull with it adds the
  least volume, so two halves of a wall go back together before a part grows into a hollow.
  Each part is the engine's own quickhull of the corners of its surface voxels (it refuses
  where the library asserts; a panic of the library's is caught and is a refusal). A cut
  falls between voxels and a merge joins what differs by a voxel, so hulls come with steps and
  slopes of a voxel: a part that is a box but for those (its box adds at most a sixth to its
  volume) is given as its box, since the library met a crate whose floor was such a bevelled
  hull with a tilt when it landed, and on the mesh ground it then sank to one side
  (`design/physics.md`); the same parts as boxes land flat.
- **The parts are derived data** (AGENTS.md rule 2): the simulation makes them, once for an
  asset and a group of settings, from the triangles the host hands over for `trimesh`, when
  a model of the asset first takes the collider, and hands them to the world
  (`World::set_model_decompositions`); a host may hand them over ready-made. A document names
  only the settings; nothing of the parts is written to a file. They are kept while the
  triangles are the same and made again when they change.
- **The same triangles and settings give the same parts on every platform** (rule 3): the
  triangles are sorted and their winding is not read, the split is arithmetic on the voxel
  grid in a fixed order, every function beyond the four operations goes through the library's
  `libm` (the physics' `enhanced-determinism`), and the quickhull sorts its points. The parts
  a model meets are in the static hash under a mark of their own, only when there are any:
  no hash made before moves. The oracle across targets is `decomposed-crate` of
  `gamecraft-wasmcheck`.
- **Caps, named constants of `gamecraft-world`** (`limits.rs`): 8 to 64 voxels along the
  longest side of a mesh, 32 left out (a 31st of the crate's 2 m); 1 to 32 parts a mesh, 8
  left out; a mesh of more than 16 384 triangles (a quarter of the most a collision mesh
  holds) is not split. The document refuses a setting outside its range, naming the field.
  A mesh that cannot be split (no triangle, a vertex that is not finite, flat or on a line, a
  corner a million metres away, too many triangles) is refused with a sentence that names
  the mesh: the model then collides as its bounding box, or as the parts of its other meshes,
  and `sim.state`'s `problems` say which. Until the triangles are handed over the model is
  its box.
- **`entity.get` says `collider_parts`** and a body's JSON its `parts`: how many colliders
  the model's own collider is made of, as rule 4 asks.
- **Open, written down as such:** the parts of a voxel grid reach half a voxel past the mesh
  (a body floats that far above the ground: 3 cm for a 2 m crate on the default grid), and a
  face a cut runs along is met on the grid, up to about two voxels past the mesh (a ball in
  that crate rests 9 cm above its floor); a mesh with more than 32 parts' worth of shape is
  merged, and what that fills is not said.

### 2026-12-09: A seat says whether the one in it may use its own weapon: `weapons`, true unless the document says else, read where a shot would leave

Roadmap M4, step 8, vehicles (`design/physics.md`, *Seats*; a game's request: a passenger
seat from which nobody shoots, without taking the weapon away). Decisions:

- **The field is `weapons`, a boolean of the seat, true by default and written only when
  false.** It sits beside `door`: data of the document, not simulation state, read where an
  input reaches the weapon the character carries of its own. A boolean, not a list of what
  a seat allows: the request is a yes or a no per seat, and a list is a pack's business; if a
  second, unrelated pack needs more, that is a decision of its own.
- **Nothing is kept and nothing new is hashed for it.** Who sits where is hashed already
  (`HASH_MARK_SEATS`), and a seat that says nothing of `weapons` is the text it always was, so
  every hash of every world written before the field exists is as it was (the still world's
  hash is taken of the document's text, so a document that sets `weapons: false` is another
  document, as after any edit). With the default the gate `Sim::may_use_own_weapon` is true
  wherever anybody is.
- **The refusal is where the shot would leave, and in `sim.fire`.** `Sim::may_use_own_weapon`
  keeps a shot from leaving (`shoot`), steadies no aim and holds no breath for it (`breathe`)
  and moves no zero (`adjust_zeroes`); `sim.fire` is refused naming the seat, as it is for a
  gunner serving a ring mount. The input's values are stored as ever: a `fire` still held when
  the character gets out fires from the next tick. No event and no `problems` line: it is a
  rule of the seat that stands while the character sits, not something that happens.
- **What was already so stays so.** A seated character never reloaded, switched slot or
  changed a fire mode: those presses are the walk loop's, which skips anybody seated. So
  `weapons` false changes firing, the aim, the breath and the zero, nothing else.
- **The picture draws the weapon lowered, as a toggle puts it.** `Sim::weapon_down` says
  `by: "seat"` as a read (`lower::DownBy::Seat`), for the weapon of its own in the hands;
  the window and the automation's `DownState` draw the toggle's pose, and it is up the moment
  the character stands (no raise is animated: the sitting and the standing pose are different
  rigs). `sim.state` says `weapon_down` as for any other cause.
- **A seat's mount is not its own weapon.** A gunner serves the ring mount whatever `weapons`
  says (the request); the gunner's own weapon is quiet as in any other seat.
- **Said where it is read.** `vehicle.enter`, `vehicle.inspect`, `entity.get` (`seated`) and
  `sim.state` (`seated.weapons`) carry it beside the seat's role: it is the seat's fact, and a
  character on foot has none. `sim.input` notes when the weapon fields it gives act on
  nothing. Rejected: a `can_fire` field of the character (true for a hundred reasons and false
  for a hundred more, and this one is a document's), and a command to holster (a command
  causes something; here the document does).

### 2026-12-09: A fall into deep water hurts by the speed of the entry, a body with hit zones takes it on the legs, and a trigger waits for `fall`

Roadmap, *A fall hurts* (`design/falls.md`, *In water*, *Hit zones* and *The event*): the three
items it left open. Decisions:

- **Water deep enough to swim in costs by the speed of the entry**, not of the landing: the
  vertical speed at the end of the tick the feet cross the surface going down. Nothing up to
  `WATER_SAFE_ENTRY_MPS` (16, a 13 m drop: the speed at which ground kills outright, so the fall
  that kills on land costs nothing in water); `FALL_DAMAGE_PER_MPS` * (`v` - 16) from there; all
  of it from `WATER_FATAL_ENTRY_MPS` (30.5, 100 ft/s: the critical velocity for surviving a
  feet-first impact on water, Snyder, FAA report AM 65-12, 1965). Chosen over "the bed is
  ground" and over "deep water never hurts": the first killed by the speed of a bottom that may
  be tens of metres down, the second made water a safe way down from any height. It supersedes
  the sentence "a fall into deep water lands on the surface and nobody is hurt" of 2026-12-05,
  and since today a non-swimmer is judged by the entry speed too.
- **Shallow water stays ground.** Up to `WADE_MAX_DEPTH_M` (1.5 m) the landing is on the bed at
  the bed's speed, as before.
- **The entry speed is state, hashed only while it is kept.** `Sim::water_entries` holds it per
  character from the surface to the landing, and drops it when the body leaves the surface or a
  command writes the character; the hash writes it only while anybody is in such a fall, so no
  pinned hash moved, and `sim.state` lists `water_entry_mps` only then.
- **A body with hit zones takes a landing on its legs.** The loss is spread over the leg zones
  by what a hit there counts (`damage`: half each by default), and each leg loses that share of
  its function over the health's maximum. A plate from the sole over a leg zone is a boot: the
  `armor` of the health comes off once, as off a round, and only for a boot, never from the
  fatal speed on. From the fatal speed the `down` names `head`; under it the leg that took
  most. A character without hit zones is hurt as it always was. `Sim::landed` stays the one
  place a landing hurts. No limb is broken by a fall: a broken leg is a round's, and a pack
  that wants one asks on `fall`.
- **The trigger on `fall` fires for every landing that costs health, and for no other.** The
  event exists only for those, and a landing nobody feels changes nothing a scenario reacts to.
  Chosen over "every landing over a named speed": that is a second rule beside the event's own,
  for a filter no pack has asked for (rule 16), and the event says the speed and the damage. It
  is about `$who` alone, like `action` and `clip_ended`.

Why: what an agent can see and hash it can test (rules 4 and 11); the mechanism is the
engine's and its numbers are named constants until a pack measures them (rule 16); the
`fall-into-water` scenario of `gamecraft-wasmcheck` plays it natively and as wasm.


### 2026-12-08: A hedge is a species flag and a slab of leaves; a fallen trunk is a lying cylinder, and a cover says the stance its place was weighed in

Roadmap M7, *Cover that knows a hedge as a wall and a fallen trunk* (`design/ai.md`, *A
hedge is a wall* and *A fallen trunk*). Decisions:

- **A hedge is a kind of plant, not a placement.** `PlantSpecies` has `hedge` (off by
  default; the engine sets it from the plant library's `hedge` category), and plants of such
  a kind within `HEDGE_GAP_M` (2 m) of the next are one hedge. Why: the library sells hedges
  as 1 m segments that tile end to end, and a hedge is what one plants; a pack that wants its
  own species read as a wall of leaves says so in its table.
- **To a line of sight a hedge is a slab, from the ground to the top of the crown and as
  thick as the crown is wide, from each plant half way to the next.** Why: the crown's
  ellipsoid thins towards its ends, so between two segments a chest was in the open and along
  the top of the row a line skimmed over the leaves; a hedge planted a little loose is still
  a hedge. The crown sum keeps its order (the hedge leaves are added after it, in id order),
  so a world without a hedge kind hashes as it did.
- **A fallen trunk is a solid cylinder shape tipped within 45° of the ground.** Why: a world
  has no "fallen plant" state, and the log shape kind was not wanted in this item; an upright
  cylinder stays a post. Its places behind it are weighed with the body that fits under the
  wood (`CoverPoint.stance`, `CoverAsk.upright`): standing where the trunk is taller than a
  character, else the better of crouching close behind it and lying with the feet as far back
  as the head end is long. A behaviour goes down into that stance to hide and rises at the
  peek to fire; an order to stay lower wins.
- **`ai.inspect` says `source` and `stance` of a cover only where they are not the old
  defaults** (`hedge` or `trunk`, a stance other than standing), appended to the object; every
  pinned hash of the scenarios and the examples stays. `query.cover`, which nothing pinned,
  says `stance` of every candidate.
- **A low wall is still no cover for a standing soldier.** Its places are weighed with a
  standing body; crouching behind a wall stays an open item (`ai.md`, *What is not here
  yet*), to be taken with a lean.
- **A gap of a hedge is the gap to the next plant only, and a body behind a trunk rises at
  its peek before it sees its enemy** (2026-12-09, when the tests of `cover_lines.rs` ran
  for the first time). A plant two along is a neighbour too (2 m against segments a metre
  apart), and the middle of that gap is the plant between them: its place was made twice,
  and a long tight row spent its 24 places on doubles, so a place is made across a gap only
  where no plant of the hedge stands over it. A lying body behind a log half a metre thick
  sees nothing over the wood, and the peek rose only for an enemy in view: it never rose.
  At the peek point it rises now into the stance it was ordered to, and fires from there;
  ordered lower it stays down. No world before had a hedge kind or a trunk, so no hash
  moves but the one of the scenario `ai-hedge-trunk`.

### 2026-12-08: A split of a stack is `inventory.move` without `to`, and a slot in a box is a list of its own

Two open points of the inventory screen (a rucksack of forty items showed a handful and
nothing else; a stack of sixty rounds could not be halved to give some away). Decisions:

- **No second command: `inventory.move {item, count}` without `to` splits a stack in its own
  slot.** A command of its own (`item.split {item, count}`) was considered and dropped: a
  split already was a move with `count`; only the place was missing. Without `to` the units
  become a new item beside the stack, for the game master's hand at once and, with `who`, as
  the character's timed move, checked and landed by the same code (`World::split_in_place`
  names the slot; the slot must hold the stack whole, which a split leaves as it was in units,
  volume and mass). One rule for the three callers: the engine's hand, `plan_transfer` and
  the screen. Refused naming `count` and the nearest valid value: the whole stack, none, more
  than it has, a single unit, an item on the ground, and a stack out of endless stock (a copy
  would land and grow the stock).
- **The screen's count entry is window state, the split is the command.** A press on a stack
  (`ui.act {op: "split", item}`, the key `inventory_split`, Shift with the left button) opens
  the entry at half; its plus, minus, the wheel over it and `split_count` only move a number
  in the session; a second press, the entry's button or the key makes the split, which is
  journaled as `inventory.move {who, item, count}`, entry for entry what an agent sends. Text
  input is open, so the entry is half with a plus and a minus, not a field. It lies on the band
  of the moves under way (one move row fewer while it is open): the refusal's line below it is
  at 0.935 of the picture, where a second row would not fit at a text size of 2.
- **A slot the layout draws in a box is a list of its own, by one rule.** `box_rows` counts the
  rows of a box from its height, the layout's text size and the player's, as `rows_shown` does
  for a pane; the engine keeps a scroll per box (`ui.act {op: "scroll", pane, slot, by}`, the
  wheel over the box), bounded to the slot's items, and says it in `ui.state` as
  `window: {first, total, fits}`; the picture draws from it and shows a sign with a count above
  and below the box's name. Chosen over counting a box's items in the pane's list (the pane's
  scroll is kept to its own rows, 2026-12-08) because a box is where a long slot *is*: the pane
  cannot show it, and the box can scroll inside itself without moving anything else.

Why: rule 1 (what the screen does is a command first, so an agent can do the same) and rule 4
(nothing hidden: the scroll of a box and the count of an entry are in `ui.state`, never only
in pixels). The state hash of a world nobody splits in does not move: nothing in the document
or the simulation changed, `to` only became optional, and `ui.state` and `ui.act` gained
fields (`window`, `split`) beside the ones they had.

### 2026-12-08: A prism with a convex outline is a rigid body as the hull of its extrusion, and a prism on the terrain has its walls taken down to the ground

Roadmap M3, item 22, the open line *a prism that is a rigid body, a prism tilted or swept
along a slope* (the decision of 2026-12-06 left it open). An agent that gives a block, a wedge
or a kerb a `body` expects it to fall and tumble like the box next to it, and a building
placed on a hillside at anything but the lowest ground floats over its low corner. Decisions:

- **A rigid prism is the convex hull of its extrusion, and nothing the hull would misdescribe
  is taken.** The outline at the base and at the height, hulled by the engine's own quickhull
  (`Shape::extrusion`), as a model's one hull is a body; the mass is the hull's volume at the
  material's density, as every shape's is. The document refuses, naming the fault: a concave
  outline (`shape.outline[3] is [2,2]`, the inner corner the hull would fill), holes (the hull
  would fill the courtyard), more than 128 outline points (the hull has twice the corners; the
  library caps a polyhedron at 256), and `base: "terrain"` (a rigid prism has a flat bottom).
  The check builds the very hull the simulation builds and refuses one the library could not
  meet, so the document never holds a body the simulation cannot make. Chosen over a dynamic
  triangle mesh (the library has none: a mesh has no volume and no inside) and over keeping
  the refusal of 2026-12-06. A decomposition of a concave outline into convex parts stays
  open: it is derived data with a solver of its own, for outlines an agent rarely gives a body.
- **A prism that stands still stays upright, and one with a `body` is tilted as it tumbles.**
  The upright rule of 2026-12-06 now holds only without a `body`. Turned, a prism is what a
  ray cuts as its hull (`ray::cut_convex`, as a model's hull), what a character is pushed out
  of as out of a tipped box (the facets of the placed hull), what the navigation raster takes
  as the upright prism around the turned corners, and what the spatial index boxes around the
  corners of both caps. Upright, every cut, solid and collider is built as before, to the bit.
  Below a parent the rule does not hold either (2026-12-19): the simulation carries a child
  in its parent's frame, orientation included, so a lantern's iron frame is written with the
  tilt of the body it belongs to while it is carried, and a document with it must still be
  one the engine reads (Kindle Isle's round could not be saved at its midpoint: `sim.save`
  refused the frame for a thousandth of a degree of pitch).
- **`base: "terrain"`: the bottom follows the ground under each corner, the roof stays at
  `height_m`, the walls stay vertical.** A sheared prism: each wall runs from its corner's
  bottom, the ground there less the entity's base, up to the roof. Chosen over tilting the
  whole prism to the slope (a wedge of gap under one side, the roof tilted, a courtyard's floor
  sloped) and over the import's rule of the lowest ground (right for a building, which is
  buried where the ground rises; wrong for a prism an agent places at the mean or the high
  ground, which would float). A corner off the terrain stands on the entity's base; a corner
  under ground above the roof is buried to the roof and its wall triangles are left out. A
  wall's bottom is straight between its ends' ground, so the detail of the ground within a
  wall's length is not followed (a corner goes where the ground turns). The world must have
  a terrain (`shape.base` is refused, naming it), and the prism must stand still.
- **One function gives the corners to every reader**: `Shape::bottoms_on`. The collider (the
  triangle mesh of that surface), a ray (`ray::cut_prism_on`), a walking character's solid
  (from the lowest corner up), the navigation raster and the renderer all ask it, so they
  meet and draw the same walls.
- **The collider and the solid follow the ground.** The ground changes under a running world
  by another terrain (a whole take-over) and by a road that starts or stops levelling it (a
  take-over kept to what the change touched). Neither makes the collider of a prism on the
  terrain again by itself: a whole take-over keeps the collider of an entity it finds
  unchanged, and the other renews only what was touched. So whenever the field is another
  one, every fixed collider is made again, in id order (`Sim::sync_footing`), and the solids
  of the prisms on it too (`Solids::set_ground`): the library holds the same colliders in the
  same order after either, and both step to the same hash. A world without a prism on the
  terrain makes none again.
- **The renderer never merges a prism on the terrain into a far level.** What it draws follows
  the ground, which a cell's content hash does not hold, so a cached level could be stale
  after a sculpt; its own item draws at every distance, as a cable's does. A flat prism is
  merged as before. (Chosen over hashing the ground into every cell: the far cache's keys are
  files on disk, and a field is megabytes.)
- **No hash moved.** `base` is written only when it is `terrain`, the kind stays last of the
  enum, and a world without a prism, or with flat ones, serialises, hashes and steps as
  before. The oracle across targets is `prism-body` of `gamecraft-wasmcheck`: a character and
  a ray meet a wall down to the ground under its base, a rigid prism pushed high up tips over
  and lies on a side face, and the ground is made steeper under them while the world plays.
- **The import keeps flat bottoms.** `geodata.import` stands a building on the lowest ground
  under it, which is the same picture as walls taken down to the ground there, so it leaves
  `base` out.

### 2026-12-08: A diver is a swimmer below the level it floats at; the breath is state, hashed only while it is kept

Roadmap M3, *Diving, breath under water and drowning* (`design/water.md`, *Diving and
breath*). Decisions:

- **The crouch input dives and the jump rises**, at one named speed (`DIVE_SPEED_MPS`,
  1 m/s), down to the bed and up to the level the body floats at; with neither a diver
  rises more slowly (`DIVE_BUOYANCY_MPS`, 0.5 m/s). The inputs exist in every harness
  (rule 1) and a swimmer ignored them until now, so no new input, command or parameter was
  needed. The water stays ground to the swimmer, from the bed up to the level: the motion is
  the motion's own and nothing of the dive is kept.
- **A dive begins at the surface.** A body that finds itself below the level (placed or
  dropped under water, the water risen under it) floats up in the tick as it always did:
  whether one is a diver follows from having been asked to go down, or from its eye being
  under while it swims. Chosen so that every world with the `swim` block made since
  2026-12-05 plays as it did unless somebody crouches in deep water.
- **The eye going under starts the breath; only a swimmer's.** `breath_s` (the block's number,
  left out `SWIM_BREATH_DEFAULT_S`, 30 s) is spent a second a second under water and comes
  back whole in `BREATH_RECOVER_S` (6 s, as the held breath of a shot). A character that only
  wades, block or none, drowns not whatever its head is under: the wading depths are one
  rule for every character, and a short character in chest-deep water must not start dying
  the day the block exists (*Open* of `design/water.md`). (Taken back 2026-12-09: the breath
  is a wader's too, see above.)
- **It drowns through the health it has**, `DROWN_DAMAGE_PER_S` (10) a second once the breath
  is spent, and goes down by the path every down takes, with `cause: "drowning"` (`who` and
  `target` the character itself, `delayed: true`): a character with the `incapacitation`
  block lives on its clock, one without it is dead. A character that is down spends no breath
  and drowns not.
- **The breath is state of the simulation, and the hash writes it only while a record
  exists** (`HASH_MARK_DIVER`), as the held breath of a shot is written: every world where
  nobody goes under water keeps its hash, and a run that dived is the same state as one that
  did not once the breath is whole. `sim.state`, `sim.step` and `entity.get` say `diving`
  only then, and the HUD reads `breath.share`, `breath.left_s`, `breath.under` and
  `breath.eye_depth_m`.
- **The edges are events**, `dived` and `surfaced` (`who` the character, `target` the water
  area), said once a dive, that a trigger or a script waits for: a pack makes a splash of
  air, a countdown, a gasp at the surface, a rule that drowns faster in cold water.

Why: the engine has the mechanism and a pack the numbers (rule 16); what an agent can see and
hash it can test (rules 4 and 11); and the three estimates (1 m/s, 0.5 m/s, 10 health a
second) are named constants, as `WADE_MAX_DEPTH_M` is, until a pack measures them.

### 2026-12-08: A layer hides what it covers: the regions of the body as one table, the region of a triangle by the joints that weigh most on it, and the slot's usual layer where an item sets none

The roadmap's characters item left "the hidden-under-layer rules" open: where a layer covers
another, the one under it poked through when the skin moved (a shirt's chest through a vest
at a shoulder, in a crouch), because the two are weighted to different joints and the vest
could only hide the body's own nodes by name (`design/characters.md`, *Layers hide what they
cover*). Decisions:

- **The regions an item covers are its `hides`**, the field it had since 2026-12-03 ("the
  body regions it hides fully"), not a new `covers`: `covers` is the list of sockets whose
  lower items are dropped, and a garment saying what it covers in one word for the body and
  for the layers under it is one rule, not two. The list is the sixteen of `skeleton.md`
  (`gamecraft_world::gear::REGIONS`, every canonical joint in exactly one, held to
  `tools/characters/canonical-humanoid.json` by a test) and the mannequin's region nodes are
  named by it, so a garment's `hides` hides the body's nodes by name as before *and* the
  triangles of every lower layer by their region.
- **A triangle's region is where its corners weigh most**, summed per region over the three
  corners, the lowest region on a tie: the rule of `tools/characters/base_body.py`, so a body
  the script split and the same body's triangles at run time agree. A palette row counts for
  the canonical joint it follows (the rig check's name: a joint map applied, an extra joint
  under its nearest canonical ancestor). A rigid part, a triangle the lists do not hold
  whole, a weight that is not a number and a joint the table does not name are of no region
  and are drawn. One function decides ([`Regions::hides`]), in `gamecraft-world`, with no
  GPU; the renderer filters each skinned prim's indices through it in a variant of the model.
- **Only a higher layer hides; equal layers both draw.** For each worn item the regions of
  the items above it are left out of its triangles; the body is under everything (the union,
  as before). An item hides nothing of itself.
- **An item whose `layer` is 0 takes the usual layer of its slot** (the *Layer* column of the
  gear table: `uniform_top` 20, `armour` 40, ...), so a pack that names slots and no layers
  gets clothing under a vest under plates. Chosen over keeping 0: the brief's "base clothing
  1, vest 2, plates 3, pouches 4" is the table's own order, and an explicit layer still wins.
  The order within the list is unchanged for any list that set layers, as every example did.
- **A `hides` entry that is no region is refused** by the world's validation, naming the
  field, the value and the nearest region: it was a silent no-op before (nothing was hidden),
  and rule 4 asks for a sentence. A list that never went through validation resolves without
  a panic and hides nothing by such a name.
- **Nothing hidden, nothing hashed.** `entity.get` answers `gear` with each item's layer, the
  regions it hides, those a higher layer hides of it and by which; `view.render`'s model rows
  carry `covered_triangles`. It is all render-side: `wears` is data as before, the
  `postcard` form of the component does not change, and no pinned hash moves (the full gate's
  wasm-hash job names none).
- **Not done:** a partial cover (a short sleeve, a low-cut vest) still needs the lower item's
  `deflated` variant or a finer split of the regions; a gear attachment on a socket (the
  older path) hides the body by its file's declaration and has no layer; the regions are the
  canonical body's.

Evidence: `gamecraft-world`'s `gear::tests` (the triangle's region from its weights, a vest
over a shirt hiding the shirt's torso and not its sleeves, equal layers both drawing, the
nearest region), `gamecraft-engine`'s `tests/it/models.rs` (`entity.get`'s `gear`, the
refusal), and the GPU test `gear_worn::a_vest_hides_the_shirt_under_it` with its stills
`gear-layers-before.png` and `gear-layers-after.png`, crouched.

### 2026-12-08: Water with a flow carries what is in it: a swimmer at the whole flow, a wader by a share that grows with the depth, a loose body by drag

The roadmap's water item left "rivers with a flow" open. Water can flow now, and it carries
what is in it, while nobody plays and while everybody does (`design/water.md`, *Flow*): a `flow`
on a `water` component, `[x, z]` metres per second, set with `water.add` and `water.set` and by
a game master on a running world. Decisions:

- **The flow is one velocity of the area, on the world's axes, at most 20 m/s**
  (`WATER_FLOW_MAX_MPS`). Chosen over a flow that follows the outline or a spline: a river reach
  is one area with one flow today, and a flow along a line can be built over it later, as areas
  in sequence. It is not turned or scaled with the entity, as a road's points are: the water
  goes where it goes.
- **Of overlapping areas the highest surface's flow counts**, as its depth does, so one rule
  says of a point both how deep the water is and how it moves (two as high: the first in id
  order).
- **A swimmer is carried at the whole flow, a wader by a share that grows with the depth**
  (`WADE_FLOW_SHARE`, 0.5, times the depth over 1.5 m). The wader's feet hold the bed against
  the rest. The push is part of the step, so water too deep to wade still holds a character
  without a `swim` block on the bank, whatever the flow: a river cannot push a wader into the
  deep.
- **A loose rigid body is dragged behind the physics adapter** (`Physics::drift` in
  `gamecraft-sim/src/physics.rs`, the one file that names Rapier; `FLOW_DRAG_PER_S`, 10): an
  impulse that closes a share of what is left between the body's velocity and the flow's each
  tick, so a body never goes faster than the water and never overshoots it. Chosen over a
  buoyancy model: the body is not lifted, only carried; floating is open.
- **Still water changes nothing, to the bit.** The flow is written only where it is not 0, a
  world without a flowing area takes none of the new path, and the state hash does not change:
  no pinned hash moved, and `sim.state` lists a character's `water_flow_mps` only where the
  water flows, so no hashed answer of a still world changed either. All of it is `f64` with
  `+`, `-`, `*` and `/` only, in id order;
  `gamecraft-wasmcheck`'s `water-flow` scenario plays it natively and as wasm.
- **The picture gets the sea's flow only.** The render adapter hands `flow` to VisionCraft's
  `Sea.flow` (a sea that flows is drawn as a river). An outlined area that flows is drawn as the
  pond it is, still: VisionCraft's pond material has no flow. A renderer feature the game needs
  is built in VisionCraft, not copied here (`AGENTS.md`, rule 13).

Open after this: a river along a line, currents that vary over an area or over time, floating
bodies, a flowing pond in the picture.

### 2026-12-08: A river is a strip along a course, with a level per point and a current along it

The roadmap's water item left "a river along a line" open. A `water` component with a `river` is
one now (`design/water.md`, *Rivers*): a polyline of 2 to 256 points with a level at each, a
width and a speed, read by every rule that reads an area and drawn as a sloped strip. Decisions:

- **A river is a form of the `water` component, not a component of its own** (`river` beside
  `outline`; one of the two, never both). Depth, wading, swimming, the flow's carry, the splash,
  rounds in water, the ground queries and the navigation mesh were all written over "the surface
  that covers a point": one more kind of surface goes through the same door. A new component
  would have doubled each of them.
- **A level per point (`levels_m`), not a fall per metre.** A river follows a valley, whose fall
  is not the same everywhere: a steep piece between two close points is rapids, a level one a
  pool. A constant fall makes every reach alike, and a slope that changes would have needed
  breakpoints anyway. The surface never rises along the course (refused), and falls in a
  straight line between two points.
- **One width for the whole river** (`width_m`), one strip with round ends. A river that widens
  is two rivers, as a weir is (a step in the surface is refused). (Since 2026-12-09 a river may
  name a width per point: *A river's width per point, and a discharge that is kept*.)
- **The water is found from the nearest piece of the course**, and the piece downstream counts
  where two are as near, so a course that crosses itself is its lower reach there. Every reader
  goes through one function (`water_areas`' `surface_at`), as for an area: of several waters the
  highest surface counts.
- **The current runs along the piece, at `speed_mps` times a share that falls from the whole in
  mid-stream to a quarter at the banks** (`RIVER_BANK_FLOW_SHARE`; a parabola). It is the area's
  `flow` at the point: what a flow does (*Flow*) needed no change. The share at the banks is not
  0, so nothing that floats is stuck at an edge where two pieces meet. `speed_mps` 0 is a river
  that carries nothing, and the path is skipped bit for bit as still water is.
- **The entity stands at the source, on the surface;** points are offsets in its frame, as a
  road's are (turned and scaled), levels times its scale in height, the width as a road's width.
  `water.add` and `water.set` take the form; the answers gain `length_m` and `fall_m`.
- **The picture is one sloped strip per river** (`gamecraft_render::mesh::water_strip`), with the
  pond's water material: an item with a reflection plane at the top of what is visible of it, so
  a long river's planar reflections are right only near that height. One plane per height band
  of an item is a VisionCraft feature, to ask for there (rule 13); a river's current does not
  reach the picture, as a pond's does not.
- **Crossings of a sloped surface are searched along the way** (8 stations, then 32 halvings:
  `RiverCourse::crossing` and `leaving`). Flat areas keep their exact old arithmetic, so no
  world without a river moved a hash. All of it is `f64` with `+`, `-`, `*`, `/` and `sqrt`
  only; `gamecraft-wasmcheck`'s `river-carry` scenario plays it natively and as wasm.

Open after this: a river that shapes the terrain (a bed cut into the ground), a river that
widens (built 2026-12-09, below), a sloped river's reflections in the picture.

### 2026-12-09: A river's width per point, and a discharge that is kept

`design/water.md` left "a river that widens and narrows: its width is one number" open. A river
may now name a width at each point of its course (`river.widths_m`; `design/water.md`, *A river
that widens and narrows*). Decisions:

- **A list beside `levels_m`, one per point, with `null` for a point that takes `width_m`.**
  The course is a list of `[x, z]` pairs with its levels in a list beside it, and a road has
  `widths_m` beside its points too: the same shape and the same name. A road's list has no
  `null`; a river's has, because most of a river has its one width and a narrows is one point
  of it. An empty list is a river of one width, and so is one whose points all take `width_m`:
  such a river is read by the arithmetic it always had, to the bit, so no world without widths
  moves a hash or a pixel.
- **The width goes in a straight line between two points,** as the level does: a piece is the
  trapezoid between its cross-sections. A point is in the river when a piece holds it, within
  half the width at its station of that piece; of several the nearest counts, downstream of two
  as near. "The nearest piece of all, if it is near enough" (the rule of one width) would call
  a point dry that a wider piece further off covers; in a river of one width the two rules are
  the same rule.
- **The discharge is kept by the width alone**: `speed_mps` is the mid-stream speed where the
  river is `width_m` wide, and where it is `w` wide the water runs at `speed_mps * width_m / w`.
  Narrower is faster by the ratio of the widths, and the depth profile is unchanged. Chosen
  over a speed per point: one number says how much water the river carries
  and the narrows follow from it, which is what a narrows is. The depth does not enter: the
  surface is the course's and the bed the terrain's, and the simulation has no cross-section.
- **A width that would make the water pass 20 m/s is refused** (`WATER_FLOW_MAX_MPS`), naming
  `water.river.widths_m[i]` with the speed it would give and the least width allowed, rather
  than clamped: a clamped speed would break the rule the document states. A course built by
  hand (not through a document) is clamped to the limit and covers nothing when a width is not
  a positive number.
- **`water.set` keeps the widths with the rest** when the course changes, so a course of
  another number of points is refused until its widths are given (or `[]`), as its levels are.
- **The picture draws the same trapezoids** (`water_strip`), with the half-discs and the
  slices outside the bends at the width of their point. The cut that draws the inside of a bend
  once is made only where the river has one width through the bend: it is the cut of two strips
  of one width.

Open after this: the cut of a bend the river widens through; a current that turns towards a
narrowing; a depth that enters the speed.

### 2026-12-08: A clip of a model's nodes loops and blends where its file says so, a model may autoplay a clip, and a host without a window is handed the steps' shots

M3's item 13 left two things open (`roadmap.md`): looping clips and blends, and a host other
than the window handing shots to `view.render`. Both are built (`design/clips.md`, *Looping
clips and blends*). Decisions:

- **`loop` and `blend_s` are said by the clip**, in `animations[i].extras.gamecraft`, beside
  the `speed_mps` a moving clip already has there: how a clip was captured is the file's to
  say, as its speed is, and a second model of the same windmill says it once. Chosen over a
  component of the world (a per-entity `looped`): an entity that wants another blend or no
  loop will take it in the play, which the host already outranks the file with (`Play::looped`
  loops a clip the file does not). A `blend_s` is a number from 0 (no blend) cut to 10 s;
  anything else is as good as absent.
- **The engine's own blend is 0.15 s** (`playback::BLEND_S`): short enough that a shot's clip
  does not look late (a lever's clip lasts a quarter of a second), long enough that a
  hand-over between two loops does not jump a frame. A play fitted to a launcher's numbers
  never loops by the file: a shot's clip ends.
- **The blend is per node, over a stack of layers**: the model's autoplay clip at the bottom,
  the plays above it, oldest first; the newest layer that started and is not over owns the
  node and blends in from the pose that showed when it took over. Translation and scale
  linear, rotation by slerp, through the portable maths. Chosen over weighted tracks as a
  skeleton's NLA blends: a node animation has one transform per node, nothing to weight per
  bone.
- **The autoplay clip is said once per asset**, `asset.extras.gamecraft.autoplay`: "a
  windmill turns from the start of the world" is the model's, not an entity's. An entity that
  should stand still gets a model without it, or a play over it. A name the file has no clip
  of is a warning and nothing plays.
- **All of it is render-side, a function of the clock**: the pose at a time is folded from the
  plays that started, never from the frames drawn, so `view.render` at a time and the window
  at the same time show the same pose, and no pinned hash moved (the scenario pins stayed as
  they were).
- **A host without a window gets the shots from the session.** The engine's play log keeps the
  last second of what `sim.step` reported (`Session::shots`, never hashed), the host fills
  `RenderRequest::shots` with the launcher's numbers, and whoever draws hands each to
  `WorldRenderer::shot` with every picture, as the window does with each step. Chosen over a
  JSON field a host would parse: the window's way is one call, and the shots are plain data
  already (`Shots`). The same flash twice is one (`Playback::flash`), so pictures in a row
  change nothing the second time. One second, because the kick is over in half a second and a
  picture is taken within that of the steps it draws.

### 2026-12-08: A picture's answer says what it showed of the shots; the window takes its shots from the engine's list; a shot fired in the standing tick shows before its step

Three additions to the day's entry above (a host without a window is handed the steps' shots):

- **The window takes its shots from the same list** (`Session::take_shots`), each once, read
  by the function a host reads a report with (`ShotState::of`). Before, the window parsed
  each step's answer itself while the engine kept a list of its own for the pictures: two
  readings of one shot, free to drift apart. One list serves the window, `view.render` and
  MCP, so a picture and the window play the same shot with the same clip fitted to the same
  numbers. Chosen over the window keeping its way: a second reading is a second place to be
  wrong.
- **A shot by command (`sim.fire`) shows from the moment it is fired.** It fires in the tick
  the world stands on and the next `sim.step` reports it; a picture taken between the two is
  handed what the simulation still holds (`Sim::shots_pending`). An agent's `sim.fire` then
  `view.render` is the plainest way to look at a shot, and it showed nothing before. The
  window hears it with the step, as before; nothing is kept twice (the pending shot is the
  one the step reports, and it is in one list only until then).
- **`view.render`'s `stats.shots` is `{flashes, kicks, clips}`**: what the picture shows at
  its clock of the shots it was handed (`Playback::shots_drawn`), in the style of
  `stats.marks`. A flash lives two frames: an agent that stepped too far to see one is told,
  instead of reading a still and guessing.
- The list is bounded by age and by count: a second ([`SHOTS_KEPT_S`], the window's own
  window) and at most 256 shots (`SHOTS_MAX`), the oldest going first.

No state hash moved: nothing of it is simulation state. Open, and written down
(`design/animation.md`): the first-person camera of a picture does not take the picture's
spring kick of the player's own shot; the weapon's kick, the flash and the clips do.

### 2026-12-08: A team reports contact as an event, its leader waits for a follower left behind, a patrol takes a stance from alertness, and a team has a formation

M7's three open items of `design/ai.md` (*What is not here yet*), built in one go. Decisions:

- **Contact is an event, said once, by the rule of the team's contact.** `contact` is raised
  the tick a team, or a behaviour on its own, first reacts to an enemy it can name (alert,
  engaging or searching: `teams::in_contact`, the rule that starts the bounding overwatch),
  as `{tick, event, team?, entity, enemy, position}`: the member that sees the enemy it reacts
  to (equals: the lower id), else the first that reacts, the enemy and where it last knew it.
  `contact_lost` follows once nobody knows any enemy for `CONTACT_LOST_S` (10 s), naming the
  member, the enemy and the place of the last knowing. Chosen over a per-member "spotted"
  event (the event says *the team* met the enemy, which is what a game master and a script
  need, and `$who`/`$target` fit the triggers as they are) and over a shorter loss (what is
  known fades over `calm_s` first, and a search counts as knowing: a peek, a bound and a
  search are one fight, not three contacts). A contact that returns within the time is the
  same contact. A contact nobody can name an enemy of (a behaviour without the numbers that
  only heard a shot) says nothing. What is kept to say it is a report of the state, in no
  hash: the event is a consequence of the simulation, never an input.
- **A leader waits for a follower further than 15 m behind its place, for at most 30 s.**
  Counted along the leader's facing, so a follower beside its place is not behind; the leader
  goes on at 5 m, or when the follower is no one to wait for (down, gone, taken over, a guard
  on its post), and after the time it waits for that follower no more until it has been near
  its place once. The bound keeps a stuck member from freezing a team, which was the point:
  without it a follower behind a wall would have held its leader for ever. A leader without a
  behaviour that decides (a player's) waits for nobody. `WAIT_FOR_M`, `WAIT_UNTIL_M` and
  `WAIT_MAX_S` are the engine's constants, not data of the team: nothing in a world's file
  moves. What a leader waits for is hashed, only while it waits, under the teams' mark.
- **The stance from alertness is a flag of the behaviour, `crouch_when_wary`, and it counts as
  one of the AI numbers.** A patrol's mode is derived from what it knows, which needs the
  knowledge; a behaviour that set only the flag and kept no numbers would never be wary. The
  crouch is what the input asks for, in any state the patrol is in while wary or alert (a
  wary patrol walking on crouches, so does one fighting from cover); nothing is kept, so a
  world where nobody sets the flag hashes as it did, and so does one where nobody is ever
  wary. An order of `gm.order` (`stance:<name>`) wins, as an order should over a habit.
- **A formation is one field of the team, with the file as the default.** `formation` is
  `file`, `wedge` or `line`; the place of a follower is `teams::offsets` (how far back, how
  far out), a wedge of 45 degrees in pairs (the lower id of a pair on the leader's right, as
  the wedge of `gm.order` has it) and a line centred on the leader. Written only when it is
  not the file, so no document changes; `column` is taken as the file, the game master's
  word. One field rather than a table of offsets per rank: three shapes cover what a squad
  does on the move, and a table would be data nobody can read. The bounding overwatch leaves
  the formation, as it left the file.

Why: a game's scripts and a game master must know when a team meets the enemy without reading
every brain; a team that walks round a wall loses a member for good if nobody waits; and a
wary patrol that walks upright was the most visible gap between the alertness a patrol has
and what it does with it. Every hash of a world that sets none of it holds: nothing of it is
written unless a flag is set, a leader waits or a formation is named.

### 2026-12-08: A picture rests a lying body's weapon by the simulation's own lie share, as the window does; and the built-in HUD's magazine is full only when it is

Picture parity, two gaps found on 2026-12-08 ("a picture shows what the window shows").
Decisions:

- **The lie share is the simulation's: `gamecraft_sim::Posture::lying`.** The window worked
  it out in its own rig and `view.render` did not pass it at all, so a still of a character
  lying on the ground drew its weapon 20 cm under the eye, its lower half under the ground
  (`design/held-weapon.md`, *Lying*). The function moved to the simulation, where `reach`
  already grew by the same share, and both the window's rig and the host take it from there:
  `RenderRequest.lying` of a first-person request that follows a character of a running
  world, 0 otherwise. One function, so the two cannot drift apart again.
- **`MAGAZINE FULL` says so only of a full magazine.** The built-in profile's magazine by
  feel held every share from 0.75 up in its top band, so the first shots of every magazine
  read `MAGAZINE FULL`, in the window and in a picture after `sim.fire`. The band is
  `nearly_full` from 0.75 up (`hud.magazine.nearly_full`), and `full` from 1. Chosen because
  the words are a person's reading of a share an agent reads as a number (`hud.state`'s
  `value`), and a magazine a round short is not full. A pack's own profile keeps its bands.

Why: the same world is shown the same way to a person at the window, a picture and an agent,
and whatever the engine knows an agent can ask for (rule 4): the share is the truth, the words
of a HUD are a reading of it.
### 2026-12-08: A model's `trimesh` collider is the triangles of its collision meshes, for models that never move

Item 11's last open point: a ruin, an arch, a cave mouth or an L-shaped wall that collides with
its own triangles, as most engines let a static model do.

- **`collider: "trimesh"`** is every triangle of each collision mesh (the `*_collider` nodes
  when the file has them, else each mesh of the finest level, read as the `convex` collider
  reads its vertices and placed as its node places it). A character's circle stops at a wall,
  stands on a deck and is stopped by a low roof; a ray, a line of sight, a sound's way, a
  projectile (its ricochet and penetration as today) and a swept shape are cut by the
  triangles from either side; a rigid body lands on them and comes to rest against them. The
  mesh has no inside: an L-shaped wall leaves its inner corner free, where its box and a
  convex decomposition filled it. Chosen for what `convex` could not do (a wall with a
  doorway, a courtyard) and over convex decomposition (a solver and derived data to rebuild;
  and a decomposition still fills what is open).
- **It is a collider for models that never move.** `body` together with `trimesh` is refused
  by the document (`model.collider`), naming the `convex` collider (the hull of the mesh) or
  `box` to take instead, and the simulation keeps the same fence: a moving triangle mesh has
  no inside for anything to be pushed out of, as in Rapier and most engines.
- **The triangles are derived data** (AGENTS.md rule 2), as the boxes and the hulls are: read
  by `gamecraft_project::inspect` (the mesh's vertices where its node places it, as triangles
  whatever the file's mode: triangles, strip or fan), handed to the session
  (`Session::set_model_meshes`: the document, the history and the running world), never
  written into a document. The library meets them behind the physics adapter as one fixed
  `TriMesh` per mesh, met from both sides, its internal edges mended (the library's
  `FIX_INTERNAL_EDGES_TWO_SIDED`: a contact at an edge two triangles share takes both faces
  into account, as the terrain's do). The rest is the engine's own maths on the triangles, as
  for a prism, so a walk gives the same result natively and in the browser. The static hash writes
  the triangles of an asset's meshes under a mark of their own, only for models that collide
  as them: no hash made before moves.
- **Caps, with a sentence that names the model and the mesh.** At most 65 536 triangles a mesh
  and 262 144 an asset (`gamecraft-world`'s `trimesh.rs`): a mesh over the first is left out
  by the host with a note, an asset over the second loses the meshes at the end of its list
  with a note, and the physics refuses what it is handed over the caps. A mesh with no
  triangles, a vertex that is not a finite number or a triangle naming a vertex that does not
  exist is refused before anything is inserted; a triangle without area is skipped by the
  rays and by the character's solids. Until the host hands the meshes over, or when it could
  not, the model collides as its bounding box and the simulation's `problems` say which
  entity and why.
- **A file may declare it**: `asset.extras.gamecraft.collider` takes `trimesh` for a model
  that says `auto`, as it takes `convex`.
- **Open, written down as such:** a character does not vault over a mesh wall (the vault reads
  a solid's span, which a mesh has not). A slope of a mesh was a block to the navigation
  mesh, as a tipped box is, until 2026-12-21: within the agent's `max_slope_deg` it is a
  surface at the height of its own triangles (`design/navigation.md`, *What is an obstacle*).

### 2026-12-08: A container with endless stock copies an item when it is taken out, and the original never leaves its slot

The sandbox game asked for an arsenal (game request 102): a crate the game master places with
every weapon, magazine and attachment, to take from in play without ever running empty. It is
`stock: endless` on a `container` component (`design/inventory.md`, *Endless stock*).
Decisions:

- **Copy on take; the original never leaves.** A take out of an endless container, by a
  character or the game master, lands a copy in the target and leaves the item in its slot.
  Chosen over refilling the crate afterwards (putting a fresh copy back when a slot empties):
  the crate's contents and their order stay as they are, so a loot screen that lists the crate
  shows the same rows before and after a take, an id the screen holds on to stays valid, and
  nothing has to be put back when the target refuses the move as it lands. The cost is one
  copy per take, bounded by the cap below.
- **It is a capability of the engine, not a thing of a pack.** Any game's supply depot or shop
  uses it (`AGENTS.md`, rule 16). The crate itself, its look and its loot prompt are the game's.
- **The copy is everything the item is.** The entity with its components, what it holds at any
  depth (a weapon's magazine with its rounds, its attachments, a pouch's contents) and what
  belongs to each of them (a prefab's children), each under the next free id of the world, in
  a fixed order (the item, its children, what it holds, depth first), so the state hash stays
  the oracle (rule 3). A copy made once is an item like any other: the next take out of it
  moves it.
- **The container decides, not the item.** A box inside an endless crate is endless only when
  its own `stock` says so. The alternative, "everything inside an endless container is
  endless", would have made a looted box taken from the crate endless too, in every container
  after that.
- **A copy is at most 256 entities** (`STOCK_COPY_MAX_ENTITIES`). A kit is a few dozen entities
  at the most; the cap keeps a bad document (a crate holding a crate holding a crate) from
  copying the world on one take. A larger one is refused with `too_large`, naming the item,
  and nothing changes.
- **Every landing goes through two functions**, `World::move_into` (into a slot) and
  `World::take_out` (onto the ground), so a character's timed transfer, the game master's
  move, a drop, a throw and a reload's magazine behave the same. A reload out of an endless
  pouch puts a copy in the well and keeps the pouch full.
- **`stock` is written only when it is `endless`.** A world without it is byte for byte as
  before and keeps its hashes; the field is not in the hash pins.

### 2026-12-08: A splash is a trigger event and a sound; its level is the engine's rule by what went in and how fast, and no splash sample ships

Roadmap M3, *Effects* (`design/sound.md`, *The splash*; `design/water.md`, *Splashes*). The
`splash` event existed since 2026-12-07 as a drawn burst. Decisions:

- **A trigger waits for a splash as for a hit.** `{"event": "splash", "who"?, "target"?,
  "min_speed_mps"?, "max_speed_mps"?}`: `who` is the shooter of the round or the character
  that landed, `target` the water area, `$who` and `$target` as for a `hit`. The speed bounds
  (0 to 100 000 m/s, the lowest at most the highest) are what tells a landing, at a few metres
  a second, from a round, at hundreds: a scenario wants one or the other, never both. An
  unknown field is refused by name, as every `when` is.
- **The level is by what went in and how fast**: 95 dB at 1 m for a landing at 5 m/s and
  75 dB for a round at 300 m/s, 20 dB more per tenfold speed, at most 120 dB. A body moves more
  water than a round does, and the same tenfold law as the spreading holds a splash to one
  line. Stated figures for the first cut, as the crack's and the flyby's are, to be moved by
  measurements. They are the engine's constants, not `sound` settings: no world's file or
  hash moves, and a world without settings stays silent there, as for an impact.
- **It is a consequence, not a thing to search towards.** A behaviour does not go looking
  for a splash, as it does not for an impact: the shot or the fall was heard or was not. The
  one who landed hears their own splash; the shooter does not hear their round's.
- **The water's material is its surface.** The `heard` event carries the `material` of the
  water area as `surface`, as a step carries the material under the foot, and the window
  plays `splash.<material>`, else `splash`.
- **No splash sample ships.** The window's own is made from noise and a sine at load, as its
  other stand-ins are. A pack gives the real thing as the sound events `splash` and
  `splash.<material>` under `sounds.events`, layered by id through the catalog and CC0 or
  CC-BY with its licence file like every asset. The pack's event is heard as the splash of a
  landing at 5 m/s: what the simulation heard under that is taken off it (a round's is 20 dB
  below), never a boost, as the solids in the way are taken off any sound.
- **Why not a setting per kind**: a second kind of what goes in (a stone, a vehicle) would each
  ask for a figure, and a pack's event `loudness_db` already is the place a game sets how loud
  its water sounds. The simulation keeps one rule for all.

### 2026-12-08: A pane's scroll ends where its last row is the last one the pane shows, by one rule for `ui.act`, the wheel and the picture

A game asked (request 100): `ui.act {op: "scroll", pane: "own", by: 1000}` on the inventory
screen answered `scroll {own: 45}` where the own list had 25 rows and the other 21. The engine
clamped by the pane's rows less one, counting every slot, the ones a layout draws in boxes
included, which the list does not show; the wheel and the picture each had a clamp of their
own. Decisions (`design/ui.md`, *One rule for the end of the scroll*):

- **The end is the scroll that puts the last row at the bottom of the pane**, not the one that
  makes it the first row drawn (the rule of 2026-12-04): a list that fits does not scroll.
  Chosen because it is where the wheel already stopped, and a scroll past it leaves the pane
  blank below its last row for nothing.
- **The rows are the pane's own, as the picture counts them**, boxes left out: what a person
  sees is what an agent is answered.
- **How many rows a pane shows is a property of the text, not of the picture** (the pane's
  room and a row are both shares of the picture's height): `rows_shown(text_size, ui_scale)`
  and `scroll_max(total, fits)` live in `gamecraft-project` (`inventory_ui`), the lowest layer
  both the engine and the renderer reach. The renderer takes the panes' geometry from there
  too and keeps only a cap in pixels for a picture too small for its text; it works out no
  limit of its own.
- **A scroll a shrunken list left behind is kept lazily** (`ScreenView::scroll_kept`): the
  stored scroll stays as it is and every reader (the answer of `ui.act`, `ui.state`, the view
  a picture draws, the next scroll) keeps it to the list, so the wheel, which sends `by` from
  the row it draws, goes on from where the list is now.

### 2026-12-08: The drag of a round stands: the law is the published one, the launcher's kg/m2 stays the circle's form, and a G1 table joins the engine for the tests only

A note of 2026-12-07 feared the drag about three times too strong (`design/ballistics.md`,
*As checked: the drag*). Checked link by link against published tables before anything was
touched: the law, the conversion, the air, the Mach column, the step and the path of the
coefficient into the flight are right, and the figure the note compared with (0.35 s to 300 m)
is the time to 300 yards. Decisions:

- **Nothing is tuned.** A fix would have been a law that matches published tables; the law
  does: the M80 of a textbook table integrated with its measured drag (speed within 0.5 %), a
  G1 table of py-ballisticcalc's test suite (0.9 %), two charts of a public calculator
  (1.6 %), beside the oracles that stood. A fitted factor would have made it wrong.
- **The launcher's form of the coefficient stays** (mass over the form factor times the circle
  of the calibre: 895.2 kg/m2 to one lb/in2), as every world since 2026-11-18 carries it, and
  its doc says where it comes from. The handbooks' form (703.07) in the engine's law is 27 %
  of drag: a test says so, so the two forms are never mixed unnoticed.
- **A drag function is a table, and G1 is in the engine** (`ballistics::G1`,
  `drag_coefficient`, `advance_by`): the oracles need it, since the most published figures are
  G1 and the engine's substep flies by it. No document field chooses a table: every
  projectile flies by G7 as before, bit for bit, and no hash moved. A launcher or a card that
  says which standard projectile its figure is of is *Open* in `design/ballistics.md`, for
  when a pack needs it.
- **An oracle is a literal.** The tests hold the rows of the public tables and compute nothing
  they compare against; each says its source and what was seen when written.
- **The `zeroed-shot` scenario's screens stand on the ground.** They stood 15 m up, above
  every shot, and its `hit at N m` checkpoints held the guard's hits on the enemy. Now the
  screens come one at a time while the world is played, the farthest first (a level look
  always flies the same path), each shot's own hit is told by its projectile and checked to be
  on its screen. Its `tick 0`, its four hit hashes, its three state hashes and its `guard's
  first hit` (the guard's first hit now, not its first after the shots) moved and were
  re-pinned natively (2026-12-08); no hash of any other scenario or example did.

### 2026-12-07: A ring mount is data of a seat, the gunner's look turns it at its rates, an agent aims it with `vehicle.aim`, and its round carries the vehicle's velocity

Vehicle sprint B (`design/physics.md`, *A ring mount*; `design/camera.md`, *A gunner's
  camera*): `mount` on a seat of the `vehicle` component, the ring and the cradle turned by the
gunner's look, `vehicle.aim`, `query.aim` for the mount, the round from the cradle's muzzle, the
nodes drawn where the simulation has them and the gunner's camera on the cradle. Decisions:

- **The mount is data of the seat, not of the vehicle.** One seat serves one mount; a vehicle
  with several seats has several mounts, each with its own limits and launcher, and a seat
  without one is as before. Chosen over a list on the vehicle that seats would name by index:
  no second reference to keep stable (rule 7), and the fault of a mount is named where it
  stands, `vehicle.seats[i].mount.<field>`.
- **The gunner's look is the target, the mount moves towards it.** `sim.input`'s `yaw_deg` and
  `pitch_deg` are the look in the world, as for a character on foot; each tick the ring and the
  cradle step towards it at their rates and stop at their limits, and the gunner's body turns
  with the ring. The sight lags the mouse, as a ring turned by hand does, and the same input
  serves a player and a script (rule 5). Chosen over a bearing an input would give directly:
  a player has a mouse, not a bearing, and an agent has `vehicle.aim`.
- **`vehicle.aim` is a play command that sets the gunner's input**, after checking the look
  against the limits; it is refused with the nearest reachable look in the vehicle's own frame,
  and changes nothing. It is recorded in the journal, so a replay turns the mount again.
- **A sector is `[from, to]`** in the vehicle's own frame, `to` above `from`, at most a turn
  wide; the rest need not be inside it, and a mount whose sector does not hold its rest swings
  to the end nearest its rest when its gunner first sits. The ring always takes the shortest
  way to its target, as `wrap_deg_signed` says.
- **The round is a normal projectile with the vehicle's velocity added** (`Shot.inherit`): the
  ballistics, the hits, the events and the sounds are the ones built; `query.aim` solves with
  `solve_moving` from the mount's muzzle. Nothing is inherited: bit for bit the shot of before.
- **The cradle takes the kick.** A mount's aim is never kicked and nothing sways; a mount's
  `launcher` has no `recoil`, `parts`, `ejects` or `drops` read for it, and **no impulse reaches
  the vehicle's body**: a ring mount light enough to turn by hand does not move a vehicle of
  tonnes, and an impulse would put the vehicle's hash in the hands of its gunner's rate of fire.
  Open: a heavy mount's recoil as a force on the body, when a game asks for it.
- **Hashed only once a gunner has sat**, under `HASH_MARK_MOUNTS`: every pinned hash stayed;
  `ring-mount` is the wasmcheck oracle, with a hit on a character 100 m ahead.
- **The gunner's camera rides the cradle** in the window: the view looks where the bore points,
  so the player feels the lag and the limits; the controls face the bore when the player first
  sits, so the ring does not slew. Nothing of the camera is simulation state.
- **Drawn through the wheels' machinery**: the `ring` and `cradle` nodes are parts of the
  model, turned about the trunnion by the same orientation the simulation gives the bore, so
  the muzzle the picture draws is the muzzle the round leaves. A vehicle without a model draws
  no mount (open: a placeholder ring and barrel for a mount on a shape).

### 2026-12-07: The materials table is edited by commands, on the document and on a running world; a material goes only when no surface names it

M5 step 2 left the table as document data (2026-11-29, *No command for the table yet*). Wanted:
a game master changes what a wall stops between two shots (AGENTS.md rule 6), and a pack's
script tunes a material while the world plays. Decisions (`design/ballistics.md`, *As built: the
table while the world plays*):

- **`material.set` is an upsert with the fields given.** It adds a material by name or changes
  the one that has it; only the parameters given change, a null `density_kg_m3`, `wear` or
  `effect` takes the field off, and `resistance_mpa` is required only for a material the world
  does not have. Chosen over taking a whole entry (the file's shape, as `entity.set_component`
  takes a whole component) because a game master changes one number of a material the pack
  numbered, and over `material.add` beside `material.set` (as the sheets have) because one verb
  is enough for a table of 256 whose key is the name.
- **`material.remove` refuses while a surface names it**, as decided on 2026-11-29, and names
  every surface: the ground, an entity's `material` component, a plate a character wears with
  its zones, and a collider part of a model asset that an entity shows with the `mesh`
  collider. The last is the asset's to say and the document's validation cannot check it; a
  command that removed such a material would make a round stop in that part as no material
  would, on a running world, with nothing said. Chosen over the fallback the design has for a
  typo in a file (the event says the name) because that is for a mistake, not for something a
  command does on purpose.
- **Both are World commands**, so everything rule 6 promises comes with the session and no
  mechanism was added: the copy of the running world is taken over, the change is seen from
  the next tick, the state hash moves with the world's text (the table is in it), the journal
  records the command and a replay ends on the same hash, `sim.undo` gives a turn back with it,
  and the document is untouched until the session keeps the result. The simulation reads a
  material at hit time and the engine its effect at event time; neither keeps a copy.
- **A material that came or changed is a change that touched no entity.** `World::changes_since`
  sent every change of the table down the whole take-over (every entity read again, the static
  hash's text written whole) because a material that went can leave a reference dangling; one
  that came or changed its numbers cannot, and nothing an entity is checked against reads a
  material's fields. From today only a material that went is a whole take-over, and
  `material.set` costs the table and the frame of the text (rule 18).
- **`world.inspect` lists a material's `effect`**, which it left out although it says every
  field.

### 2026-12-07: A renderer that only makes pictures is made for stills, because a picture of a renderer at another quality compiled the pipelines again

The picture tests are nearly all of the time of the gate, and what a picture cost was not
its pixels. VisionCraft's `render_still` builds the still's pipelines when the still's
quality differs from the renderer's and keeps none (`offscreen_pipelines`, its `still.rs`); a
picture is always drawn at the highest quality and a renderer made with `WorldRenderer::new`
lives at the live view's, so every picture of such a renderer compiled the whole family
again: 45 to 100 s per picture on the software adapter, whatever its size (a picture of
64 x 64 as much as one of 1280 x 720), and 13.5 to 17.8 s on a hosted runner. Counted with
`GAMECRAFT_PICTURE_LOG` (`docs/development.md`) on the same file and the same pictures:
`first_person_place` 55 to 95 s a picture against 0.7 to 1.4 s, `first_person_body` 90.5 s
against 0.6 s, `first_person_view` 69 s against 0.7 s.

- **`WorldRenderer::new_for_stills`** is `new` with the scene's pipelines made for the
  quality a picture is drawn at. Every renderer of the picture tests that only makes pictures
  (all but those that draw a live frame or change the quality) and the command line's
  `serve` are made with it. The pictures are the same to the byte (`tests/stills_first.rs`).
  A live frame at another quality compiles its own set then.
- **A pose is read, not drawn.** `WorldRenderer::advance` and `attachment.posed` run the
  clock without a picture, and a test draws the pictures it looks at. That was cut first, on
  the same day: it was the smaller half.
- **A renderer made costs what it did**: 14 to 43 s on the software adapter, its one set of
  pipelines, and its first sync of a world with models 8 to 27 s. With a picture at a
  second those are what is left, so a renderer per test is the next thing to share.
- **What stays slow**: a window's `view.render` compiles at every picture until VisionCraft
  keeps a still's pipelines, and the tests that change the quality (`lod`, `far_cells`,
  `ssao`, ...) keep renderers made with `new`.
- **The weights of the shards are counts now** (`xtask/src/gpu_tests.rs`): 20 s a renderer,
  1 s a picture, 8 s a sync with models uploaded and 30 s a binary for the rest, from what
  `GAMECRAFT_PICTURE_LOG` says each binary does, until the next gate times them. The total of
  the picture tests went from 46 037 s to 14 873 s, and no binary is over 25 minutes by
  weight; sixteen shards stay until a gate has timed the counted weights.

### 2026-12-07: The gear of a wearer is three picture test files, split from `gear_worn` by subject

`gear_worn` took 4965 s on a hosted runner, more than any other binary and the floor of the
gate, and its cost was not in the clock pictures that had just been cut. It is split by
subject into three of about the same cost: `gear_worn` (the gear on the wearer: the vest, the
helmet on the head socket, `third_only`, a model that does not fit, and a bare soldier's
helmet through a look), `helmet_look` (the helmet of a soldier with a weapon, at the hip and
aimed, standing) and `gear_poses` (the crouched soldier's helmet, the squad and the gear with
a rig of its own). A rigid helmet followed through a look drew two thirds of the file's
pictures (four per stance and pitch, with and without the helmet, from two views), so that
test's four soldiers are shared out over the three, by `helmet_follows_the_head` in
`tests/common/gear.rs`; every assertion stays, each run once. Each is listed with a third of
the weight until the gate weighs it by its own hosted time (by pictures counted they are about
equal: 19, 24 and 26, with four, one and three renderers).

### 2026-12-08: Through a magnified sight the viewer's own weapon is out of the picture, drawn into a point at the eye

A game's request (its number 101): since the first-person held model was built, the lens view
of a magnified optic (a 4x prism sight) drew the rifle's own front sight post sharp and
magnified in front of the objective, over the lower half of the picture, where the release
before the held model had shown the lens alone (`design/held-weapon.md`, *Magnification*).
Decisions:

- **"Magnified" is the lens's magnification over the aimed view**: `magnification` with
  `field_of_view_deg` as the field of view is computed from them
  (`gamecraft_render::held::lens_magnifies`, the magnification the picture is drawn at being
  above 1). Not `is_telescopic` (a `reticle_image` or an `eyepiece_diameter_m` declared): that
  says the optic is looked through and gets an eyepiece drawn, and a telescope at 1x is
  looked through with both eyes open and shows the weapon as the eye does. So a red dot and a
  1x tube keep the held model; anything above 1x leaves it out.
- **The whole first-person held model of the viewer goes, not the front sight alone**: the
  weapon with its attachments, the hands, the body and what it wears. What the eye sees
  behind a magnified optic focused at range is the lens's picture; which part of the weapon
  would still show depends on the mount, the eye relief and the sight's height, none of which
  the engine knows for a game's models. (A real prism sight shows a blurred shadow of the
  housing at the edge; open, below.)
- **Left out means drawn as nothing, by its list, not removed from the scene.** Each rigid
  item keeps its instance and its dot's frame; its matrix becomes `left_out(eye)`, a
  translation to the eye times a scale of `LEFT_OUT_SCALE` (1e-5), and a skinned body's
  palette becomes that of every joint (`Skeleton::palette_left_out`), in the axes of the
  instance that draws the body. The model lands in a point at the eye: nearer than the near
  plane of every view through the eyes (1 cm) and too small for a shadow's texel, so it draws
  nowhere. Why not taken out of the lists (a `drawn` flag, or an empty instance buffer): the
  frame after puts back, item by index, what a play or a kick moved, the held pass reports
  the weapon's frame from them for the muzzle flash and the loose parts, and the reticle
  dots are placed from them. Why not moved far away, as the optic's own model was (10 km below
  the world until today): `set_instance` marks the item moved and the scene's bounds grow to
  include it, and the bottom of those bounds is the floor the shadow maps are cast down to.
- **A body the instance cannot place is drawn as the viewer's body always was** (without its
  head and neck): the palette shrinks the body into a point at the eye in the instance's own
  axes, so it needs the instance's matrix to be invertible; a zero scale has none. Gear
  skinned on that body goes with its palette; a rigid item worn on a bone socket gets the
  point's matrix too.
- **Left out, like the hidden head, is per character, not per model.** Characters drawn
  with one model share its character group and its palette list; the viewer's own row is
  the one changed. Until today the row was chosen for the whole group when the hidden
  character was in it: the character the camera follows has a group of its own, so the
  window's first person never showed it, but a character hidden without being followed had
  every other character of its model in its group, and those stood headless; and left out
  per group would have emptied the lens of the viewer's squad mates too. Measured on a
  squad mate (`first_person_body.rs`, followed and not followed), a second bug of the same
  picture came out and is fixed with it: the renderer keeps the instances of a skinned
  item sorted by ground cell, and a palette sent on its own went to the list's place, not
  the sorted one, so two characters of one group in different cells took each other's pose
  from the second frame on.
- **The same in a window and in a still**: both paths place the held weapon, skin the bodies
  and draw the eyepiece from one `ScopeFrame`, which now says whether the lens magnifies.
  Measured (`crates/gamecraft-render/tests/held.rs`,
  `a_magnified_sight_leaves_the_viewer_s_own_weapon_out_of_its_picture`): before, 4 995
  pixels of the rifle's grey in the 4x picture; now none where it stood, and the world there
  is the picture to empty hands, pixel for pixel; through the red dot the rifle is still
  drawn; the window's own frame shows the same. With the mannequin, the gloves and the
  example weapon, a 4x optic on the weapon's sight (`first_person_body.rs`): before, 3 177
  pixels of the gear and 1 602 of the weapon inside the eyepiece (the front sight post
  over the lower half, the receiver, a glove); now none, and through the optic as a red
  dot all of them are drawn.

Open: a faint, defocused silhouette of the weapon instead of nothing, as data on the optic
(off by default). It is a blur of the model over the lens's edge, a pass of its own; nothing
asks for it yet.

### 2026-12-07: A test runs the renderer's clock without drawing

### 2026-12-07: The PBF reader of extracts is our own, the format is told by the file's first bytes, and a PBF yields what the XML yields

Roadmap *Open: found by building a large real-place map*, item 5, what was open after
2026-12-05 (`design/geodata.md`, *The extract*): real extracts come as `.osm.pbf`, ten to
twenty times smaller than XML. Decisions:

- **The reader is our own**, `gamecraft_project::geodata::osm::pbf`, as the XML reader and the
  GeoTIFF decoder are: a protobuf or an OSM library is a new dependency, most of what they
  hold is of no use here, and the wire format is three things (a varint, a run of bytes,
  fixed 32 or 64 bits). The reader is in L2, pure, and builds for wasm. Written from the
  public descriptions alone: the OpenStreetMap wiki's *PBF format*, the reference
  implementation's `.proto` schema and the Protocol Buffers wire format; no code is ported
  (`ATTRIBUTION.md`).
- **Both readers feed one bookkeeping** (`osm::State`: ids seen, duplicates, references
  resolved by index, what is dropped and counted), so a PBF yields what the `.osm` of the
  same elements yields and nothing of the import changed. The oracle is the project: the
  same world file, byte for byte, and the same state hash after the same ticks, for an
  extract written both ways.
- **The format is told by the file's first bytes**, not by its name (a PBF file starts with
  the length of a block header, so with a zero byte): a PBF named `.osm` and an XML file
  named `.osm.pbf` read. The host takes the extensions `.osm` and `.pbf` (so `.osm.pbf` too)
  and refuses any other by name. Chosen over dispatch by name: a user's file is often
  misnamed, and guessing wrong gives a confusing error where the bytes decide in one read.
- **What is refused, by name**: a required feature the reader does not support. `OsmSchema-V0.6`
  and `DenseNodes` are read; `HistoricalInformation` is refused as a file of the map's history
  (old versions and deleted elements are not a map); anything else names the feature. A blob
  compressed with anything but zlib or none is refused with the command that rewrites it
  (`osmium cat --pbf-compression=none`): all writers must support zlib and none, says the
  format, and a second decoder per compression is not worth its while. A block of another
  type is skipped without being looked at, as the format asks.
- **Nothing a block says about itself is trusted**: the block header's `datasize` and the
  blob's `raw_size` are capped (64 KiB and 32 MiB, as the format says) before a byte is
  read; a zlib blob inflates through our own `inflate`, to exactly `raw_size` bytes, with its
  zlib header and Adler-32 checked; parallel arrays (keys and values, roles, member ids and
  types, the three columns of a dense group) must agree; every index into a string table is
  checked; a varint is at most ten bytes and 64 bits. Stricter than a protobuf decoder in two
  places, both on data no real file holds: a tag index that does not fit in 32 bits is an
  error where protobuf would truncate it, and a raw blob whose `raw_size` disagrees with its
  bytes is an error.
- **The fixture is a writer of our own** (`tests/fixtures/extract.rs`, shared through
  `#[path]` by the readers' unit tests, the host's and the CLI's): no extract under ODbL is
  committed, and every byte of the test file is known. It writes dense or single nodes,
  several blocks, raw blobs or zlib streams of stored blocks (valid zlib, which the reader's
  inflate walks), and the knobs a hostile test needs. A mutated-bytes test (24 000 seeded
  mutations of three files) proves that no byte sequence panics the reader and that every
  error names the file.
- **Not read, on purpose**: metadata (`Info`, `DenseInfo`: versions, timestamps, users) and
  the optional feature `LocationsOnWays`; the importer needs none, and a way's nodes are in
  the file anyway. Open: other projections than UTM.
- **The cap on an element's tags is 16 384, not 256** (both readers): the first real extract
  read (Geofabrik's Luxembourg, 48 MB, 4 265 629 nodes, 615 022 ways, 7 289 relations) was
  refused at its block 613 for a boundary relation of 280 tags; five of its relations hold
  more than 256 (the most 506: TMC location codes). A cap that refuses a country is wrong;
  the memory it bounds is two string indices a tag, and the importer reads a handful of keys.
  The same read then agreed with libosmium's counts, element for element.

### 2026-12-07: Junction patches are found from the roads, a road may balance cut and fill under a grade, a deep cut or a high fill gets a wall, and a road's shoulder may be painted

The flattening of 2026-11-28 left four things open, all of them in the way of a road network
that looks built: where three or more roads met, each went its own way with a step between
them; a road over a hill climbed the hill as it was; a road cut deep into a slope left a wall
of ground at the steepness of the terrain; and the ground beside a road stayed grass up to its
edge. Decisions:

- **Junction patches are found from the roads, never stored, and need no road graph.** The
  ends of every flattening road and the points where two of them cross are gathered into
  places (points within 2 m of one another are one place, and a road whose centre line passes
  within 2 m of the place's centre meets there too). Where three or more roads meet at one
  place it is a junction (`World::road_junctions`, `gamecraft-world/src/junction.rs`): a disc
  round the centre that covers every end that meets there, levelled to one height, the mean of
  its roads' profiles at the centre, and blended from that level into the ground the roads made
  over the widest shoulder among them, after every road is applied (`crate::flatten`). The
  patch is drawn with the look of the road that draws on top among them, a tier's step above
  every road that meets and their paint, so the roads pass under its rim: one surface, no gap,
  no two surfaces in one plane. Two roads that meet keep the tier rule. Chosen over a road
  graph (a thing kept in the document, which a moved road would stale) and over blending the
  profiles (kinks where three roads meet): the roads are the truth, and the patch follows from
  them bit for bit. The patch and its blend lie in the zone of every road that meets there, so
  a change to one of them rebuilds the whole patch and is the whole build again.
- **A road may balance cut and fill.** `road.flatten.profile = "balanced"` (default `follow`,
  not written) gives the road a profile of its own: at every station the mean ground over
  `balance_window_m` (default 100, 8 to 10000) centred there, the ground mirrored beyond the
  ends, so what is cut within the window balances what is filled; then brought under
  `max_grade` (default 8 percent, above 0 to 100): of the profiles that keep the grade, the one
  nearest to that mean (`gamecraft-world/src/grade.rs`), found as the one answer of a convex
  problem, with whole stretches moved before single increments so a few sweeps reach it. A hill
  is cut at the top and filled on its flanks, the same on both sides, as much cut as filled; a
  road over ground that keeps the grade is the mean itself. The profile starts at the ground at
  its first station, so the flats round a hill stay; a profile the limit holds at every step (a
  road that climbs or falls at the grade from end to end, touching the ground nowhere) is
  lifted into the middle of the ground, so that it cuts what it fills. Chosen over a profile
  free at both ends (2026-12-07): that one spreads a hill's surplus as a fill over every flat
  of the road, a lift of the whole ground for the sake of the least squares. Both options are read only with this profile and refused
  with `follow`. Nothing is stored, and a world that leaves them out is the world it was.
- **A retaining wall stands in for a deep cut or a high fill.** `road.flatten.wall = {above_m,
  color?, material?}`: where the ground beside the road would stand more than `above_m` (0.25
  to 1000) above or below its bed, the shoulder is not a slope: the ground is levelled to the
  bed out to the wall and keeps its natural height from the wall on, and the step between the
  two is a wall: one prism per triangle of a terrain cell between the two grounds
  (`World::retaining_walls`), a face where they meet and over it the ground at the road's side
  (the top of a fill, the held ground over the face of a cut), drawn with the `color` or the
  `material` (as a road's material names images), with a fixed triangle mesh for a collider
  per road. Left out, a slope everywhere as before. The wall stands a terrain cell's diagonal
  from the road's edge, not at it (`ROAD_WALL_VERGE_CELLS`, 2026-12-08): the ground is a grid
  of samples, and the road's own surface is draped on it: a step at the edge itself would
  raise the road's rim by half the wall's height over the last piece of its width. So the
  road runs level to its side, a strip of its bed stands between it and the wall, and no
  triangle of the wall holds a piece of the footprint.
- **The shoulder may be painted.** `road.flatten.shoulder_layer` names a terrain layer
  (`terrain.layers`); the ground beside the road takes it fully out to half the shoulder and
  fading to nothing at the shoulder's end. The weight is derived with the others when the
  ground is built; a layer the terrain does not have paints nothing.
- **Read, not hidden.** `query.road_junctions`, `query.road_walls` and `query.road_profile` show
  the patches, the walls and a road's profile with the ground under it as JSON.

### 2026-12-07: A clip played by name is a layer over the locomotion on the simulation's clock, and a planted foot is pinned on the capture's contacts

`skinned_clips` drew a picture every 1/60 s only to move the animation clock, which made it the
floor of the CI gate (5001 s by weight, over two hours on a hosted runner).
`WorldRenderer::advance(camera, time_s)` now poses the scene at a time exactly as a picture
would (the clips, the bodies, what they hold) and draws nothing; a test draws only the stills it
looks at. The entries above that keep twelve shards because of `skinned_clips` hold for other
reasons now: no picture binary is over the 25-minute target.

The same day the runners were measured again and the gate moved:

- **The weights are that day's hosted times** (runs 47785629405 and 47790062849). Most
  binaries took about 1.7 times their weight of 2026-12-05; a few had grown far more
  (`gear_worn` 383 to 4965 s, `offscreen` 285 to 1977 s). With the old weights shard 3 took
  111 minutes against 31 planned.
- **Sixteen shards, not twelve.** The tests are some 40 000 s on a hosted runner; the shards
  start only when `gpu-build` ends, by when the short gate jobs are done, so sixteen fit in the
  twenty jobs a free plan runs at once.
- **The binaries travel stripped and packed with zstd.** The plain tar was 5.8 GB: eight
  minutes to upload and six in every shard to fetch and unpack. A failing test still names
  its file and line without debug sections.
- **Five binaries are over the 25-minute target** and named in the test that keeps that list
  (`gear_worn`, `gamecraft-cli`'s `gpu`, `first_person_stills`, `skinned_poses`, `offscreen`):
  they are the floor of the gate until each draws less.

### 2026-12-07: Linux release binaries need glibc 2.35, built on the oldest hosted image, and a failed start without a terminal is shown in a dialog

A player on a current Fedora could not start a game's AppImage of v0.1.0-showcase.29: the
binaries, built on `ubuntu-latest`, asked for `GLIBC_2.43`, newer than the player's system. And
started from the file manager, nothing at all was shown. An AppImage holds no C library, so the
glibc the binaries were linked against is the oldest one they run on.

- **The floor is glibc 2.35**, the glibc of Ubuntu 22.04, the oldest image GitHub still hosts;
  Debian 12 and Fedora 36 have it or newer. The release's `build` job runs there; it builds
  every Linux binary of the release, and the games' AppImages take the same binaries. A step
  reads the newest `GLIBC_` symbol version each binary needs (`objdump -T`) and fails the
  release above the floor. Chosen over a container with an older glibc or `cargo zigbuild`
  (a new tool) because it needs nothing new: when GitHub retires the image, the floor moves to
  the next oldest image, or to a container then.
- **Every AppRun shows a failed start.** Without a terminal on stderr, the window's messages go
  to `$XDG_STATE_HOME/gamecraft/last-run.log`, and an exit other than 0 (127 is the loader's,
  for a missing library or symbol) shows the end of the log in `zenity`, else `kdialog`, else
  `notify-send`. From a terminal the window runs in the script's place, as before.

### 2026-12-07: In a world played in turns a move is also a host's step, a menu button's command and a turn a script asked for; `sim.undo` takes each back as a turn

The example game's won screen showed a gap of the day before: after *Next level* the next board
was grown and stood empty until the player pressed a key. A tick came only after a move, a move
was only a `sim.input` naming a control, a menu button cannot send one (a screen's operation
is a command, `design/ui.md`) and a script may not (`sim.input` is refused from a script). A
game's own rules and its screens had no way to make a move. Three were added, each where its
maker is (`design/turns.md`, *A move that is no player's control*), all in the engine's general
form (AGENTS.md rule 16: to pass a turn is a capability, not a thing of a game).

- **`sim.step {move: true}` is a host's move**: the tick comes though no record has a control
  on. One parameter on the command every host already sends, rather than a new command
  (`sim.pass`, `sim.turn`): a step *is* how a tick is asked for, and in a world that steps by
  the clock it means nothing, so a host need not know which world it drives. A game master and
  a host that lets the rules run on use it as it is.
- **A menu button makes a move by `"move": true` in its `act`, next to `op`, `command` and
  `params`** (not an operation of its own, and not a field of the item). The host sends the
  command and, once it went through, `sim.step {ticks: 1, move: true}`. Chosen so because a
  click sends its row's `act` to `ui.act` as it is (`ui.state` gives it, the window sends it):
  the flag travels with the command and nothing in the window knows of turns. In the `act`
  and not on the item: an item has one door, its operation; a second field that changes what
  a click does would be a second. The step is sent by the host, not asked of the window as
  `restart` is: a step needs no presentation reset, and a host without a window (the CLI, the
  MCP server) must give the same tick. Two things come with it that the game needed: the
  rules of the command run on that step (so the rule that leaves the won screen runs, and the
  screen closes while it holds the window's ticks), and the tick comes under a screen that
  makes the game wait. A refused command sends no step.
- **A script asks for a turn with `request_turn()`**, a statement beside `emit`; not in an
  expression (the `if` of a trigger has no side effects). Chosen over letting a script
  `emit("sim.input", ...)`, which stays refused: input is a player's or a host's record, with
  everything a record means (a character taken over, a behaviour stopped). Chosen over an
  `emit` the script marks as a move (`emit(..., move: true)`): the request is not tied to a
  command, a script may ask and change nothing (the example game's last growth script asks,
  then its draw rule runs), and one function reads as one thing. **The next tick that has not
  begun is the turn**: a rule of what changed since the last tick runs before the tick of a
  step, so its request is in time for that step; a rule of a tick's events runs after its tick
  began, so its request is for the next step. Nothing is queued or counted: one flag, set or
  not (`Sim::move_pending`, as for a record). A script that failed or was stopped by the
  budget asks nothing, since its commands were not applied either: a half-made move is no
  move. The step's answer says it under the script's `fired` entry (`turn: true`), so an agent
  sees why a tick came (rule 4).
- **All three are a turn, and `sim.undo` takes each back as one.** The alternative, to keep
  only the player's turns and let a host's or a script's tick stand, was not taken: the
  session keeps the simulation as it stood at the end of a tick, whoever asked for the tick,
  and a turn that cannot be taken back would break "the same move made again from there gives
  the same hash". The request a turn's own rules made is in the kept state (`move_pending` is
  part of the simulation, never of the state hash), so after an undo the next step gives that
  turn again, to the same hash. What a turn *means* is the pack's: the example game counts a
  turn in `moves` only when a piece was turned.
- **Determinism is kept** because nothing of this reads a clock or a host's timing: the host's
  step is in the journal with its parameters, and a replay derives a script's request as it
  derives its commands. `cargo xtask wasm-hash` pins the scenarios natively and as wasm.
- **A window begins the game when a pack's own start menu closes and nothing plays.** Found on
  the way: the window began it for `resume` only, so the four example games whose Play is a
  `command` (`var.set` for the phase the screen opens on) stayed stopped until F6. Now the
  condition is the menu's, not the operation's.
- **Not built:** a button that closes its menu and sends a command (two operations in one
  `act`), so a pause menu's *Play this level again* rebuilds the level under the menu and the
  player resumes; and a key of the window's own for undo.

### 2026-12-07: A card is compared by the JSON its `meta` says, not by the text it keeps; every card reader of a pack names the card it refuses

### 2026-12-07: A dropped or thrown item is a rigid body until it lies still, a throw is a command of its own, and what a character passes over is data

Roadmap M5's item *a dropped or thrown item falls, tumbles and rests as a rigid body*
(`feat/item-tumble`; `design/inventory.md`, *A dropped item falls*):

- **A loose item is a rigid body, and asleep it is an item again.** When its transfer lands,
  the item gets a `body` of what it weighs, at the hand's pose; the physics moves it; the
  tick it sleeps, the `body` goes and it is a plain item on the ground again: the same id,
  pickable, its resting pose kept, said with `item_landed`. Chosen over keeping the body:
  everything of an item on the ground (the pick up prompt, `interact`, the screen,
  `entity.find`) worked for an item without one, and a document may not hold a `body` in a
  slot. An item held by a joint is refused every move, pick up, drop and throw (`attached`).
- **Its collider is a cube of its volume**, a side from 1 cm to 2 m, when it has neither a
  `shape` nor a `model`: with either, that is its collider. A `body` on an item that gives no
  mass weighs the item.
- **It is let go at the hand, not on the ground.** A drop on a document still places the item
  on the ground at once. In a running world the item leaves the hand where `body.pick_up`
  holds a body, aimed in closed form to come down on `at` (the hand's own vertical motion
  kept); a throw adds `speed_mps` toward a point. The first implementation released it at the
  ground under the table it was dropped on.
- **`inventory.throw` is a command of its own**, not a `throw_mps` of `inventory.drop`: a
  throw needs a direction and a running simulation, a drop works on a document too. It is a
  World command on the running world, as rule 6 says (refused on a document: *needs a running
  simulation*), checked and queued like a move. Chosen over a Play command like `body.throw`:
  the queue, the reach and the journal are the inventory's, and a pack's script triggers on
  `item_thrown` as on `item_picked`.
- **Picking up a moving item is allowed**, out of the air too; it then never lands. Chosen
  over a refusal: an agent that sees in `sim.state` the magazine it needs should be able to
  take it, and a refusal would need a rule for "near enough to be still".
- **What a character passes over is data**: `physics.loose_items.pass_over_kg`, 0 to 100, 5
  unless the world says so. A loose item without a `collision` component up to that weight is
  kept from the characters' capsules, a step and not an obstacle; a heavier one is met. Chosen
  over "every loose item blocks": a dropped magazine under foot must not stop a walk, while
  the request asks that a crate does. The limit is read again while items move
  (`physics.set {pass_over_kg}`).
- **The loose items are in the state hash behind a mark of their own, only while any is
  loose**, so every world without one hashes as it did. The pinned scenarios did not move
  natively; `item-tumble` is pinned (`crates/gamecraft-wasmcheck/tests/scenarios.rs`).
- **Found on the way:** a world without a dynamic body kept no fixed colliders, and the
  change that gave it its first one made a fixed collider again only for the entities it
  touched, so that body fell through every table. The take-over that finds none kept now
  makes every entity's, as a whole take-over does.
- **A loose item leaves the solids once around a pass over the characters, not once a
  character.** The walk took every body the layers kept from a character out of the solids
  and made it a solid again for each character on its own: with loose items that is every
  light dropped item in the world times every character. Measured with 200 characters that
  each let go of a magazine: 60 ms a tick while they fell (the solids made and unmade
  120,000 times a tick) against 1 ms for the same bodies with nobody near them. Each of the
  three passes over the characters in a tick (the walk, placing the capsules, the carry) now
  takes the loose items out once before and puts them back once after: 3.9 ms a tick for
  that world, 0.3 ms once they lie still. The clock is looked at, never asserted (2026-12-06);
  the test counts 200 loose and awake, then 200 landed and no body left. What remains is
  older: `walked_through` still walks every rigid body for every character (200 by 200 is
  about 3 ms a tick); a world of many characters and many bodies pays it with or without
  loose items.

### 2026-12-07: A clip played by name is a layer over the locomotion on the simulation's clock, and a planted foot is pinned on the capture's contacts

A report from a game built on the engine (showcase 29): a project whose `ammo.json` holds
cards with a `meta` object opens and plays, but `gamecraft-cli replay JOURNAL --from SAVE`
refused every save with "its journal is not a prefix of the replay journal", even where no
launcher named one of those cards. The field was not unknown: a round's `meta` is data of the
pack that the engine carries and never reads (`design/projects.md`, *Ammunition*).

- **The cause was the text of a known field, read two ways.** The catalog is read typed, and a
  card keeps its `meta` as its own text, spacing and order included (`AmmoMeta`; the tests of
  the first catalog say so, and so does the journal file, which writes it as it stands). A
  save is a JSON value (`sim.save` answers one, a host writes and reads it as such): the
  `meta` of each card comes back compact with its keys sorted, which is another text. The
  journal of the save was compared with the journal of the run card by card, by that text, so
  for a pack whose `ammo.json` is laid out over several lines, as a hand or a tool writes it,
  no save was ever its own run's. `sim.load` itself worked, which is why the project played.
- **Two cards are the same card when their `meta` says the same JSON** (`AmmoMeta::eq`: the
  same text, or the same value). Each keeps the text it read: a journal file still writes a
  card's `meta` as it stands, and a save still writes it as the value it is. `meta` is in no
  hash and nothing in the engine reads it, so no state hash moves. Chosen over canonicalising
  a `meta` on read (the text the pack wrote would be lost on the way through the engine,
  against the round trip the catalog's tests hold) and over refusing a `meta` at `project.open`
  (it is the pack's own data, by design).
- **The sentence that refuses a save which is no checkpoint of a journal says what was
  compared**: the world, the ammunition catalog or the first N entries, and which journal to
  replay instead. `gamecraft-cli replay --from` no longer calls every problem of the save "the
  journal cannot start": it names the journal and the save.
- **Every card reader of a pack refuses an unknown field of a card the same way** (rule 6 of
  `design/formats.md`; one test of `gamecraft-project` checks every reader): the file, the card
  by its place and by its id where it has one, the field, and the fields that card has. This was
  already so everywhere but for the name of the card in `markings.json`, which names its kind
  since this change as `ammo.json` names its round (`markings[0] ("zebra"): unknown field
  ...`); before, only serde's line and column said where.

### 2026-12-07: A clip played by name is a layer over the locomotion on the simulation's clock, and a planted foot is pinned on the capture's contacts
Roadmap M6's last two items, *the commands that play a clip by name* (stage 10) and *a planted
foot pinned by the leg* (`feat/anim-play`; `design/animation.md`, *Playing a clip by name*,
and `design/mocap.md`):
- **The simulation keeps no pose; it keeps what plays.** A play is a record on the character:
  the clip, its layer, whether it loops, the fades, the tick it began and the tick it ends. The
  clip's time is the simulation's (ticks times the step), so the same commands give the same
  clip time and the same `clip_ended` events on every machine, natively and as wasm, and a
  replay ends on the same hash. The records are part of the state hash from the moment a clip
  plays, so a world where none plays hashes as before. Chosen over a clock of the renderer or
  of the host: a picture must show what the simulation says, and a headless world must know
  when a clip ends.
- **A played clip is a layer over the locomotion, not a state of its graph.** `layer` says
  which joints it takes: `body` (the whole character), `upper_body` (the hips' subtree without
  the legs: a wave keeps walking), `arms` (the shoulder chains) or `channels` (the clip's own
  channels). The picture samples the clip and blends it over the locomotion's pose by the
  play's weight; the procedural corrections on a covered joint (feet on the ground, hands on a
  weapon) count for what is left of the weight. The graph goes on underneath, so nothing has
  to find its way back into step when the clip ends, and a one-shot is not tied to the graph's
  data. Chosen over a state the graph enters and leaves: that needs a transition back with
  phase matching for every clip, and a pack could not play a clip without editing the graph.
- **One clip plays on a character at a time.** A new `anim.play` cuts the one it played
  (`clip_ended`, reason `replaced`); `anim.stop` fades it out over the play's `blend_out_s`
  (`stopped`); a clip of known length ends on a whole tick (`ended`). Without a length it is
  a pose that holds until stopped and gives no event. A character that goes down loses its
  play.
- **The host hands the model's clips over as derived data** (`Session::set_model_clips`): the
  project's readers give the file's animations (their length, and whether they loop, from the
  clip's extras) and the clips the list beside the model rebuilds (a recipe has no length
  before it is built, so its plays hold until stopped). With them a clip's name is checked and
  the nearest is named, and length and loop are the defaults; without them (a headless host, a
  test) the play takes `duration_s` or holds. Nothing of it is in the document (rule 2).
- **Triggers and scripts play and stop clips.** `clip_ended {who?, clip?, reason?}` is an
  event pattern as the others (`scenarios.md`); `anim.play` and `anim.stop` are play commands
  a trigger's `do` and a script's `emit` may send, and the journal records them.
- **A planted foot is pinned by the leg, on the contacts of the capture.** Which frames a foot
  is planted come from the capture itself (low and still in the source's own travel), not from
  the retargeted clip, so the pin cannot depend on what it is meant to fix. The pin is a
  two-bone solve from the hip to the landing place, moved back at the clip's speed while the
  body passes over it; the lower joint keeps its own rotation, and the frame after a run is
  left alone (a soft toe-off). Measured on the wide walk: without it a planted foot wanders
  1 cm and slides 7 cm/s; with it the foot stays within 5 mm (`PIN_TOLERANCE_M`) and slides
  under 1 cm/s.

### 2026-12-07: The lift of a decal is eight steps of the reversed-Z buffer, and a decal is drawn as far as a model of its size
The showcase block's wishlist asked for decals at range (2026-11-24): a decal was drawn until
200 m and no further, so a stain on a wall seen across a valley vanished while the wall stayed;
and its lift was still sized for the standard depth buffer (`4 x 2^-24 x distance² / near`,
capped at 0.2 m: 20 cm at 200 m), a formula for the buffer the engine stopped using on
2026-12-01. Two rules replace the old ones. Neither needed a VisionCraft change: it has no
depth bias per material, and a bias in depth units would have to be recomputed per distance
anyway, which is what the lift does in metres.
- **The lift is a closed form of the depth buffer.** VisionCraft's buffer is reversed-Z on
  `Depth32Float` (v0.2.4): 0 at the far plane and 1 at the near one, so a surface `d` metres
  away lies at `near / d`, and one step of the float there is `2^-24 x d` metres, whatever the
  near plane (1 cm through the eyes, 5 cm for a camera inside the scene) and whatever the far
  one (an infinite far plane; a finite one resolves a little better still,
  `2^-24 x d x (1 - d / far)`). A decal is lifted along its normal by **eight** of those quanta
  at the distance the camera is from its **farthest corner** (`gamecraft-render/src/decals.rs`:
  `LIFT_QUANTA`, `sight`, `lift_m`). The holes a hit leaves share the rule.
- **Eight, and not one.** The real step at a depth is up to twice the closed form's, by the
  depth's exponent; and the quad's corners reach the GPU as `f32` and are projected in `f32`,
  which takes a few more (a model of the interpolation, then the unit test *after f32
  rounding*). Eight leaves three to five real steps at every distance and at every place in
  the world; four leaves one.
- **The lift is also eight `f32` units of the decal's largest coordinate.** A corner 2 km from
  the origin is rounded to a quarter of a millimetre before it is projected, and a smaller lift
  is rounded away: hence `max(distance to the farthest corner, largest coordinate of a corner)`.
- **It is rounded up a ladder of `sqrt(2)` steps from a micrometre**, so a decal's instance
  changes when it crosses a step and not with every frame the camera moves.
- **There is no cap and no distance at which a decal is left out for its lift.** A decal 2 m
  away lies a micrometre off its surface, one 50 m away 32 micrometres, one 1 500 m away
  0.7 mm, one 20 km away a centimetre; a pixel at 1 500 m is 1.6 metres in a 60-degree picture of
  1080 lines. `NEAR_FLOOR_M`, `LIFT_MAX_M` and `DRAW_M` are gone.
- **How far away a decal is drawn is a screen-size rule, the one a model's level of detail ends
  by**, so the limit is named and is data, not a number of metres: the decal's diagonal must
  span `DRAW_COVERAGE` of the view's height (four of 1080 lines,
  `gamecraft_project::lod::distance_for`), and the quality's share of the level distances and
  the view's field scale it as they scale every model (`draw_distance_m`). A decal a metre
  square is drawn until 331 m, one of 10 m until 3.3 km, a bullet pock of 3 cm until 10 m, a
  tide mark 40 m long and 0.6 m tall until 9.35 km. Chosen over a fixed range in metres: it is
  what the culling of everything else already does, nothing is drawn that is too small to see
  (which also keeps a sub-pixel blend from dotting), and a world's quality scales it. One item
  per image, blend, tint, opacity and repeat count is drawn until the distance of its largest
  decal, through VisionCraft's `add_lod_item` distance.

Measured on a software Vulkan adapter (llvmpipe; `gamecraft-render/tests/decals.rs`, *a decal
on a wall is seen at 50, 400 and 1 500 m without fighting and lies on it at 2 m*): a wall
100 x 60 m with a blended disc and a cut-out one, 30 m across, side by side on its face, in
pictures of 960 x 720 pixels. On the wall, with the camera moved a centimetre, and the same
discs floated 5 cm off it: at 50 m 107 282 / 107 282 / 107 374 blended and
102 612 / 102 613 / 102 735 cut out; at 400 m 1 672 / 1 676 / 1 672 and 1 624 / 1 624 / 1 624;
at 1 500 m 120 / 122 / 120 and 122 / 122 / 122. Nothing flickers and nothing is lost to the
wall. From 2 m, 60 degrees off the wall, the edge of the cut-out disc lies where a decal lifted
a millimetre has it (720 pixels differ) and not where one floated 5 cm has it (13 008: an
18-pixel shift). A stain 60 m square is drawn from 150 and 260 m (4 428 and 1 466 pixels), a
decal 4 m square from 230 m (44 pixels) and not from 1 500 m (none), by the rule above.

### 2026-12-07: A decal repeats its image along the quad by `repeat_m`
The same wishlist wanted stains that tile along a wall base: dirt rising from the ground, a
tide mark, moss, running for tens of metres. One image stretched over 40 m is a blur; what is
wanted is the image every metre or so along the wall and once from the ground up.
- **The field is `repeat_m: [rw, rh]`**, the size in metres of one repeat of the image along the
  quad's width and height, before the entity's scale (as `size_m` is). Chosen over `tile` or
  `tile_m`: a road's `material.repeat_m` is the same thing, `Option<[f64; 2]>` along and across
  the road, and `tile_m` is the size of a navigation mesh's tile (`nav.build`), so one word
  keeps one meaning across the engine's surfaces.
- **The count is `size_m` over `repeat_m`, per axis** (`Decal::repeats`): a stain `size_m`
  `[30, 0.6]` with `repeat_m` `[1, 0.6]` shows its image 30 times along the wall's foot and once
  up. A last repeat that does not fit shows the part of the image that falls on the quad (30 m
  over 1.2 m is 25 repeats; 30 over 12 is two and a half). Without `repeat_m` the image is shown
  once, as before, and the field is neither written nor read unless set.
- **It is checked as `size_m` is**: each part a finite number from 0.01 to 1000 metres, and at
  most 4096 repeats along a side (`DECAL_REPEATS_MAX`: a cap on what one quad samples); the
  error names `decal.repeat_m[axis]` and, for the count, the least repeat that passes.
- **It is the mesh's, not the instance's.** An instance is a transform; the texture coordinates
  are the item's. So a decal key holds the repeat count too (`DecalKey::repeats`, rounded to a
  256th of a repeat: the edge of a last partial repeat lands within a quarter of a per cent of
  a tile of where it belongs), and every key has its own quad, whose coordinates span the image
  that many times (`mesh::decal_quad_repeating`). An image is uploaded to repeat outside 0..1
  when some decal tiles it and to clamp otherwise, and again when that changes
  (`upload_decals`). Road markings never tile.
- **It changes no simulation**: no ray, line of sight or projectile sees a decal, tiled or not,
  and the state hash moves only through the world's text, as for any decal.

Measured on the same adapter (`gamecraft-render/tests/decals.rs`, *a tiled decal repeats its
image along a wall base*): a decal 40 x 1 m at the foot of a wall 40 m long, `repeat_m [2, 1]`,
shows twenty bars 0.5 m wide, one every 2 m (twenty runs in the middle row of the picture,
3 436 pixels over the band), where one stretched image would be one bar 10 m wide. A plain
stain of the same image beside it is a second item over the same texture, and with the tide
mark removed the image is uploaded again to clamp. In the engine's tests a world with the tide
mark and one without step a walker to the same characters and events, and two equal worlds with
it land on the same hash tick for tick.

### 2026-12-07: A cell's far level merges its plants at their farthest level, without wind, and an impostor is never merged

A cell's far level merged its static shapes and models, not its plants: a plant's own items
never ended by distance, so a forest was drawn plant by plant from anywhere (300 instances of
a 7000-triangle level from 3 km) while the houses beside it were one merged mesh. A plant is
merged now as a shape is: its entity takes part in the plan of its cell (a plant alone gives its cell a
far level; a planter with a shrub merges both), the cell's meshes hold its triangles beside the
shapes' and the models', and the horizon level of a block merges them once more. They are
rebuilt only for the cells an edit of a plant touches, and `view.render`'s `stats.hlod` says
how many plants the merged meshes drew and their triangles (`plants`, `plant_triangles`).
Measured on the oracle's forest of 300 plants beside a house, from 3 km (`tests/hlod_plants.rs`):
before 119 draws, 625 instances and 2172166 view triangles; after 68 draws, 13 instances and
992032, the forest one merged item beside the house's.

- **The level is VisionCraft's `Lod2`**, the farthest of a plant ("a few large cards and a
  simplified trunk", 3000 triangles for an oak against 12000 for `Lod0` and 7000 for `Lod1`),
  as each model is merged at its coarsest level. It is generated by `visioncraft-flora` as the
  near levels are: nothing of the plant's mesh is GameCraft's own.
- **No wind in a merged mesh.** The near levels are bent by the wind, a material's effect on
  the vertex attribute the plant generator writes; a merged mesh has no wind. A tree that
  stands still in the far is the same trade a model's coarsest level makes.
- **An impostor is not merged.** VisionCraft bakes an impostor per item into an atlas on the
  GPU, over the frames after it is placed: a merged static mesh of a cell cannot come from
  it. (Said here so it is not tried again: the impostor is a level of an item, not a mesh.)
- **The cache keys hold the recipe.** A level's key hashes a plant as (species, seed, growth,
  `plants::GENERATOR_VERSION`); the last is a constant of GameCraft's, bumped when the
  VisionCraft pin changes what the generator makes, since the flora crate has no version of its
  own to ask. Leaf density plays no part (a near level's). The farthest levels themselves are
  kept in memory by (species, seed, growth), at most 512: a generation costs about 70 ms.
- **The world keeps a species' textures and materials** as it keeps a colour's material: made
  the first time a build asks for the species (the plants' own items or a far level), let go
  of when nothing shows it. The cooked far level names a plant's part by (species, kind of
  part, foliage tint): file part kind 3 (`far_cache.rs`).
- **A plant of a cell over the vertex cap** keeps its own items and never ends by distance, as
  no plant did before: a forest never vanishes.

### 2026-12-06: An attachment's collider and mass are its root's, one collider per mount on the root's body, named by its path when hit

Roadmap item 14 left open "a collider and a mass of its own" for an attachment. Decisions:

- **Both are fields of the attachment, written only when set**: `collider: {size, offset?}` and
  `mass_kg` (`collider.offset` only when it is not zero). Chosen over a separate component and
  over deriving a collider from the mount's asset: the tree of the `model` component is where an
  attachment already is, a world without them keeps its text and its hash, and the host measures
  no second bounds for a mount (a pack declares the box it wants, which is also how a suppressor
  longer than its model, or a roof rack around a load, is said).
- **The root's collision is the union**, through the one place every model collider already
  comes from (`World::model_parts_described`; `World::model_boxes_described` for what meets
  boxes only): own parts first, then one box per mount with a collider, each with its path.
  Chosen over a collider of the attachment's own as a thing apart: an attachment is part of
  its root entity (2026-11-26), it moves as the root moves, and the ray, the navigation mesh,
  the sound and the index needed no rule of their own. The path is what a hit names
  (`attachment` in `query.raycast`, `query.shape_cast` and the `hit` event). Since the merge
  with the `convex` collider (2026-12-07) the own parts are whatever the root's collider is
  (`box`, `mesh`, `convex`, or what `auto` resolves to): a convex root keeps its hulls, and the
  mounts' boxes are colliders of the same fixed body, or of the hull body, after them.
- **The mass rides on a collider of the root's rigid body.** The physics library sums the mass
  properties of a body's colliders (checked in its source: `RigidBody::insert_collider` adds
  them), so one extra collider per mounted box gives mass, centre of mass and the vehicle's
  handling with no bookkeeping of our own and nothing to keep equal across platforms. A mount
  with a mass and no collider weighs nothing on a body (a mass needs somewhere to hang); what a
  character carries sums the masses regardless (`Model::carried_mass_kg`), through the load
  curve that existed.
- **A mount in a cell's far level is merged with its root only when it is still drawn where the
  far level takes over.** An attachment keeps its own draw distance near (2026-11-26), so the
  merged mesh shows what the picture showed just before: a mount that ended earlier is not put
  back far away, and one drawn as far as its root (`draw_distance: "root"`) is in it. The cell's
  content hash says the mounts it merged, so `attachment.add`, `.set` and `.remove` build the
  level again.
### 2026-12-06: Sheets are a table of the world, a sprite and a tile map are components, and a flip-book runs on the clock of the picture

The roadmap's *Versatile engine* wants 2D sprites and tile maps, drawn by VisionCraft (rule 13),
for the example games (Lamplighter Drift's side view). VisionCraft v0.2.7's successor on its
`main` draws them (`feat/sprites-tiles`: a sprite pass and a tile pass, depth-tested against
the scene); GameCraft pins that commit and builds the data and the commands around it. The
names follow the engine's: a **sheet** is an image cut into frames, a **sprite** one frame on a
quad, a **tile map** a grid of cells.

- **A sheet is a table of the world, by name, as `materials` and `surfaces` are.** `sheet.add`,
  `sheet.set`, `sheet.get`, `sheet.list`, `sheet.remove`; a sprite or a tile map names its sheet.
  Chosen over an image path per component: one place says how an image is cut, many entities
  share it, a recut (`sheet.set`) changes them all, and `sheet.remove` can be refused while
  something shows it. A sheet whose frames grew or stayed makes the world check no entity again;
  one that shrank or went makes it check them all (`World::validate_change`).
- **A sheet's image is an asset of a pack with its licence record, never of `textures/`.** The
  licence gate and the renderer's hand-over treat it as a decal's image (`assets.rs`): listed,
  credited, copied by an export, and a line of `view.render` when no pack has it.
- **A sprite is a component** (there is no `sprite.add`): `entity.add`, `entity.set_component`
  and `entity.remove_component` drive it, `component.list` documents it, `entity.find` finds
  it. Chosen as for a `decal` and a `glow` (2026-11-27, 2026-12-04): it is decoration at an
  entity's pose.
- **The type in a file and in a command is `tilemap`**, one word as the commands are named
  (`tilemap.add`), not the variant's `tile_map`.
- **A flip-book runs on the clock of the picture, never on the simulation's.** The frame shown
  is `frame + floor(clock * fps)` around the sheet, with the clock of `view.render` or of the
  window's frame. Chosen as the particles' placement is (2026-12-06, *Particles*): a frame is
  no state, a replay does not depend on it, and the state hash never holds one.
- **A tile map is a component whose entity is its frame.** The entity's position is the corner
  of cell (0, 0), its turn and scale the map's; there is no offset field. Chosen over a world
  table of maps: a map follows its entity, is found, moved and layered as one, and a prefab can
  carry one. A world holds at most 64. Its own commands (`tilemap.add`, `tilemap.update`,
  `tilemap.set_cells`, `tilemap.get`, `tilemap.remove`) change the cells while the world plays
  (rule 6): `set_cells` sets many at once, checked once, one undo step. `query.tile` says which
  cell a world point is on; what is drawn is what it answers for (a cell's centre is
  `TileMap::cell_centre`, turned and scaled the same way).
- **An empty cell is -1** in the world (VisionCraft's is `u32::MAX`): a whole number a person
  writes, read as "shows nothing". A cell is a frame of the sheet, by number.
- **Both are read from the frame's front.** A `ground` map is read from above with the north up
  the picture (columns to +x, rows to +z), as a plan; a `wall` map and a `world` sprite stand
  upright with columns to +x and rows down, read from the entity's +z side, which is behind an
  entity that faces north. So a side view puts its camera south of the level and every sprite
  and wall is the right way round; a sprite lies flat through its entity's `pitch_deg: -90`.
  Chosen over facing the entity's front: the three then disagree (a ground map has no front),
  and a level's entities all face the same way as it is.
- **A changed cell costs its chunk alone, never a rebuild.** The scene's key holds a map without
  the content of its tiles (`sheets::head`); every sync that rebuilt nothing brings the tiles up
  to date cell by cell (`refresh_tiles`), and the renderer uploads the 64 x 64 chunks touched,
  one write each. A sprite follows its entity at every sync without a rebuild (`move_sprites`).
- **Both are decoration.** No ray, line of sight or projectile hits them, nothing stands on
  them, the simulation never reads one; the state hash moves only through the world's text, as
  a decal's does (`tests/it/sprites.rs`, *takes no part in the simulation*).
- **The VisionCraft pin moves from tag v0.2.7 to the commit of its `main` that has sprites and
  tile maps** (`fe256f7`, the merge of `feat/sprites-tiles` over v0.2.7), as `development.md`
  allows between releases. Every picture test of before stays green.

Measured on the Intel Iris Xe (`gamecraft-render/tests/sprites2d.rs`): a 4 x 3 ground map seen
from above and a 4 x 3 wall seen from the side show every cell in its frame's colour; three
cells changed in three chunks cost three queue writes and no rebuild; 65536 sprites are
handed over and the 65537th is left out and said.

### 2026-12-06: Ambient occlusion follows the quality, a world may switch it off, and its radius and strength stay the renderer's

The showcase block's open items said (2026-11-24) that facade recesses, lane corners and the
ground under cars and gates read flat, and asked for ambient occlusion. At the pinned renderer
(VisionCraft v0.2.6) screen-space ambient occlusion was on all along: the presets the adapter
hands the renderer carry it (medium: 8 taps at half the resolution; high: 16 taps with the
sun's contact shadows), and `view.render` draws at the highest quality, so the window above
`low` and every picture had it. Measured on an integrated GPU (`gamecraft-render`'s `ssao`
test): the ground 10 cm from a 4 m wall is 17 % darker in the shade than in the same picture
without it, 19 % at a gate pier's inner face, 6 % beside a 1 m box; in the sun 2 % and 1 %,
because there the sky is a small share of the light; the open ground and the ground 1.5 m from
the wall do not change (no halo). What reads flat is beyond the effect's reach: the renderer
darkens within a radius of 0.6 m only.

- **On above `low`, by GameCraft's own word.** The adapter sets the occlusion from GameCraft's
  quality instead of inheriting whatever a preset carries (`with_ambient_occlusion` in
  `gamecraft-render/src/renderer.rs`):
  none at `low`; the medium preset's amount at `medium`; the high preset's at `high`, contact
  shadows included; a picture the high preset's. A preset of a later release moves the amounts
  only where these levels say so, and a unit test pins the mapping.
- **The world's word is data of the environment: `ambient_occlusion`, null, true or false.**
  `environment.set` takes it; null (the default, written only when set, so no file and no hash
  moves) lets the quality decide, true draws it at every quality, false at none, for a flat
  look or a picture that shows what the occlusion contributes. Pictures only: no tick writes
  it. It is one setting of the picture, as `turbidity` and `ground_albedo` are, not a
  component.
- **A picture without the occlusion is a photo's single sample.** `render_still` is fixed at
  the highest quality; the only still the pinned renderer draws at a quality of its own is a
  photo's, which GameCraft already used for a picture with a shadow filter of its own. So that
  picture keeps the finest levels of plants twice as far, as those do.
- **Not strength and radius: the pinned renderer keeps them.** `AO_RADIUS` (0.6 m) and
  `AO_INTENSITY` (1.5) are constants of `visioncraft-render`; a quality says the taps, whether
  they are taken at the full resolution, and the contact shadows, nothing more. Data GameCraft
  could not honour would break *nothing is hidden*, so a world that wants a lane's corners
  darker at the scale of metres, or the ground under a wide car, waits for the renderer:
  **VisionCraft must expose the occlusion's radius in metres and its strength** (a setter on
  `Renderer`, or fields of `Quality`; the defaults stay 0.6 m and 1.5), **and a still at a
  quality of its own**, so a picture takes them without the photo's path. Then they become
  `ambient_occlusion` as an object (`radius_m`, 0.1 to 5, and `strength`, 0 to 4, with those
  defaults) beside the boolean, which stays its short form. Baked sky visibility (the
  renderer's grid over a plot) is the other way to the lanes, and wants a grid per cell.
- **The cost is three draw calls a frame** (the pass and its two blurs; no triangles of the
  scene). In a live frame of 1280x720 on the integrated GPU the pass took 0.24 to 0.33 ms at
  `medium` and 0.58 to 0.73 ms at `high` (three runs), 0.19 to 0.25 ms at `low` where a world
  asks for it; the forward pass, which reads its result, took 0.4 to 0.7 ms more with it on.
  Nothing changed for a world that says nothing: the presets already drew it. More taps or the
  full resolution were not taken: they sharpen the band, they do not widen it.

### 2026-12-06: A room behind a `glow` is drawn with VisionCraft's interior surface over an atlas the engine makes from the seed; there are 64 rooms

The drawing half of *A room behind a `glow`* (2026-12-05), on VisionCraft's `Surface::Interior`
(pinned since 2026-12-06 at VisionCraft's release `v0.2.7`). Decisions:

- **The pane's frame is the room's.** `mesh::glow_quad` gets texture coordinates that span the
  quad once: `u` to the viewer's right seen from the front, `v` down from its top. So the
  room's box is as wide and high as the pane and `depth_m` deep, one cell per pane, and a pane
  that stands upright in the world has an upright room, its ceiling up and its floor down. A
  room wider than its window (a cell of a storey's size) would need the pane's place in that
  cell per instance, and an item's instances carry a transform each: not taken.
- **The atlas is data, made from the seed, and there are 64 rooms.** `gamecraft-render/src/
  interior.rs` draws the 3 by 2 atlas VisionCraft reads (the ceiling, the back wall and the
  floor; the left and the right wall; a spare cell) from the seed with the engine's own `Rng`:
  a paint, a wooden or a tiled floor, a white ceiling with a lamp, a skirting board and one
  thing against the back wall (a painting, a doorway, shelves or nothing), a painting on a
  side wall for some; each face is lit by the lamp with the square of its distance, and a dark
  room (about a third of the seeds) has its lamp off. A texel is a share of the glow's own
  `color` and `strength` (white is the plain pane), so no number was added to the data and a
  world with a room is drawn as it was written. The seed names one of `ROOMS` (64) rooms by its
  remainder: what a world can ask a renderer to upload is bounded (64 atlases of 192 by 128, 8
  MB at most) and the picture is a function of the world, never of the order a host first drew
  its rooms in. An upload is kept for the renderer's life: a rebuild, or a window's seed
  changed and changed back, uploads nothing again.
- **Fixed at the pin.** Before `v0.2.7` a side wall, the floor and the ceiling of a room each
  showed the far edge of its cell, flat (VisionCraft's `room_hit` started every hit's depth at the
  back wall). VisionCraft fixed it in its shader, with a regression test there, and read the room
  with its own anisotropy so a software adapter draws it alike; `v0.2.7` has both.
- **A room is of the glow's key.** Glows that share a colour, a strength, their sides, a depth
  (as an `f32`, the renderer's) and a room are one item with an instance each: a street of
  windows that glow alike and show one room is still one draw, and 13 rooms are 13 items. The
  item casts no shadow, is drawn until the far plane and follows a walking entity, as before.
- **The pane is clear glass** (roughness 0.06): VisionCraft adds its reflection of the sky, the
  sun and the lamps over the room, as it does for `Glass`.
- **The problem line is gone, and the oracle is the gate.** The parallax oracle the first
  worker wrote and ignored is red on the pin alone (it sees the fallback's line) and green with
  the adapter: an interior window's halves differ between a front view and a 40-degree view
  where a plain pane's do not, two seeds read differently, and the same seed is the same
  picture, byte for byte. An atlas that cannot be uploaded (the renderer's error) leaves the
  glow a plain glow, and one line names the glows and the error (`glow::atlas_not_uploaded`).
- **Open**: a room lights nothing but its pane (a `light` at the pane where a room should light
  the street); the room is as wide as its window; the atlas is the engine's, not a pack's.

### 2026-12-06: An effect is data, its particles are the host's, and the simulation never sees them

Roadmap M3, *Effects*: particles (smoke, dust, sparks, splashes) as data, drawn by VisionCraft's
particle pass (`design/effects.md`). The drawing is built in VisionCraft, not here (rule 13):
this branch pins its commit with the particles by `rev` until a release tag has it.

- **An effect is an emitter as data, and the world only says where one stands and what it lets
  out.** One struct, in metres and seconds, with the engine's four presets (`smoke`, `dust`,
  `sparks`, `splash`) under every override; the same numbers as VisionCraft's presets, kept here
  so that GameCraft's files, answers and checks name no VisionCraft type. A standing emitter is
  an `effect` component (a rate: a burst is a command), through the generic component commands
  as a `glow` is. Decoration: no collider, no ray, not simulated.
- **The engine never steps a particle; the host that draws does.** Particles are derived (rule
  2) and belong behind the renderer's adapter: the session keeps **runs** (which emitter, from
  which tick, stopped when, and where it stood at every tick) as session state, and the host
  steps them at the picture's time with VisionCraft's system. So the same runs at the same tick
  give the same picture on every platform, a film's frames render in any order, and the state
  hash does not move. Chosen over stepping particles in the simulation: nothing would be read
  of them there, they would cost a fixed-step budget on every platform, and f32 sprite maths
  would enter the deterministic core for the sake of a picture.
- **Origins are kept per tick.** A trail behind a moving emitter is particles left where they
  were born, so a picture taken cold needs the way the emitter went: the engine keeps each
  run's origin for its longest lifetime plus 2 s (one origin for a still entity), and a host
  that draws every frame steps forward instead of rebuilding. Chosen over a callback a host
  makes after every tick: a picture must not depend on which frames were drawn before it.
- **The defaults are rules by surface, overridable per material.** A hit raises sparks where
  the material is `hard`, dust where it is not and on ground that names none; a wheel on the
  terrain raises dust unless the ground's material is `hard`. A material's `effect` (a preset
  and its overrides, or `none`) is the override: a pack that gives its materials gives their
  effects, and a mod changes an entity's `material` to change what a hit on it raises. Chosen
  over a world-level rules block, which only the game's own world could set and a layer file
  never could.
- **Caps on what a run demands, not on what is alive.** The engine does not know how many
  particles are alive (it never steps them), so a run asks for room by its demand (a burst's
  count, a rate times its longest lifetime): 4096 a run, 16 384 over all, 64 runs; what does
  not fit is cut and says `capped`.
- **VisionCraft's pin moves to a commit, by `rev`, and `gamecraft-render` depends on its
  `visioncraft-core` too**, where the emitter and its system live; `cargo xtask layers` allows
  it there only. Rule 13 and `development.md` are updated to say so.

### 2026-12-06: Motion capture is retargeted onto a skeleton by the joints' names and kept as a recipe beside a model; the default clips stay

Roadmap M6 asked for retargeted mocap for the clips and `anim.*`. Decisions
(`design/mocap.md`):

- **The mechanism is the engine's and a pack's captures are its own.** Retargeting is a
  capability (rule 16), so it lives in the engine, pure and deterministic in
  `gamecraft-project::retarget`; a game brings the captures it may use (rule 15: CC0 or CC-BY
  with licence, author and source recorded). The engine ships no capture (next to last bullet).
- **The bones are mapped by name**, through a naming scheme (`canonical`, `cmu`, `mixamo`,
  `vrm`, `biped`: the one that maps the most joints when none is given) and a map as data in
  the form of the `<model>.joints.json` a rig is checked by. Chosen over a retargeting script
  or an automatic matching by position: names are what every capture has, the canonical names
  are the engine's contract (`skeleton.md`), and a rig that had to be mapped by hand is mapped
  the same way a second time. A capture that moves none of the joints a locomotion clip needs
  is refused by name.
- **The poses are the capture's, taken from its rest pose to the skeleton's**, joint for
  joint: how far a joint is turned from its rest in the world turns the skeleton's joint on
  an aligned rest pose. The clip is scaled by the legs, the root's travel becomes the clip's
  speed and is taken out, the lowest foot is put on the ground, and the feet that are low and
  still for 0.1 s or more are the contacts. Measured on a walk of known numbers: a planted
  foot stays on the ground to a micrometre at every frame and slides 7 cm/s (the rig's hips
  sit elsewhere than the skeleton's and the pelvis twists). Pinning a planted foot with the
  two-bone solver is left for later.
- **A capture in place takes its speed; nothing guesses it from the step length.** A wrong
  speed shows at once: `anim.check` says a low foot slides in the world, or a planted one
  slides, naming the clip's speed.
- **A clip is never baked: a recipe rebuilds it.** `<model>.clips.json` beside a model, as
  `<model>.joints.json` (rule 2): the source file, the scheme or the map, the numbers that
  were given. The renderer builds the list when it reads the model and puts its clips in
  front of the file's own (the first of a name is played, as it always was), so a capture
  replaces a clip by its name and nothing inside the model changes. A recipe that does not
  build is a sentence and the file's own clip plays: a list never refuses a model. A path is
  relative to the model's folder, `..` included as a stored `.gltf` refers to `../textures/`.
- **Four host commands, native only** (`anim.import`, `anim.list`, `anim.get`,
  `anim.check`), over the read root, as the file commands are; `anim.import {to: true}` writes
  the recipe into the open project's pack and the renderer is handed the list from then on.
  `asset.import` takes a `.bvh` or a `.clip.json` as it takes an image, under its own record.
  The commands that play a clip by name (`anim.play` and the rest, stage 10) are not these.
- **The default character keeps its procedural clips.** No capture under a licence the engine
  may ship fits: the CMU database is free for research, education and personal use only, and
  Cesium Man (CC-BY-4.0) is the only walk under such a licence that was found, in place, on a
  rig of 19 joints. Replacing the `walk` the tests pin is the developer's decision
  (*Retargeted mocap: which capture replaces the default walk and run*, open).

### 2026-12-06: A menu is a list of blocks that scroll, a button's label wraps, and save and load are a menu's data over slots

Three things a menu could not do, found together. A button's label was one line, cut by egui
at the column's edge while a text item next to it wrapped; a column with a list whose items did
not all fit showed its top and nothing else, the wheel moving only the bindings; and saving was
a key (F5) and a host file, which a menu of a pack could not reach. Decided:

- **A button's label wraps as a text item's does** (a padding of 0.6 capitals at each side;
  one row when it fits a line). The engine never shrinks words and never cuts a label.
- **A column that does not fit scrolls by blocks**, with a list or without. The lists give way
  first as they always did (a list under its `min_rows` is dropped); when even that does not
  fit from the top, the items are blocks (a block starts at the first item and at each item
  with a heading, which stays over what it names), and the menu's one scroll counter moves them
  up to the first block from which all the rest fit. Chosen over a scroll bar (the window's menu
  is driven by the wheel and by `ui.act {op: scroll}`, which an agent sends as a person scrolls)
  and over a per-column scroll (one counter, one state: `ui.state`'s `scroll`). Chosen also over
  making every button its own block: the settings column's four sliders under one heading are
  one thing, and a heading that scrolls away from what it names is worse than a group that
  needs a heading more to scroll. The first block that does not fit is drawn one by one as far
  as the foot, so a column is never empty; what such a block leaves below the foot no scroll
  reaches, and the picture says so, naming the items.
- **A text cut at the foot ends with `+N more lines`** (`menu.more_lines`) and keeps its
  sentence in the picture's `problems`. A count is said where the cut is visible, the sentence
  where an agent reads; neither is a silent cut.
- **A save is kept by slot**, behind `SaveSlots` in `gamecraft-automation`: in the save root,
  the one folder of every save of the running game (*One root for a save*, below), so the open
  project's `saves/<world>/`, else a folder of the user's data for the world; the page's local
  storage in the browser; an embedder's host where it is told to. `sim.save {slot}`,
  `sim.load {slot}` and `sim.saves` are commands, so a menu reaches them as data: a `command`
  button with the slot, and a `saves` item whose rows send `sim.load`. The quick save (F5, F9)
  is the slot `quick` of the same store, so the Load list shows what the player saved with the
  key. Chosen over a menu operation of its own (`op: "save"`), which would be a second door to
  the same thing and one a menu file could not change.
- **The window's saves lie in the user's data directory, not its configuration folder**
  (the owner, 2026-12-06, when this was merged with *One root for a save*; the first draft
  put the slots under `<config dir>/gamecraft/saves/<world key>/`). A save is what a player
  made, as a screenshot or a recording: data, not a setting. It belongs with the rest of the
  game's data (`XDG_DATA_HOME`, else `~/.local/share`; `%LOCALAPPDATA%` on Windows) and goes
  when that goes, while the settings stay. So the window's store is the host's save root, the
  same folder an agent and the command line find.
- A block too tall for a column at 200 % (a text of many lines) is cut with its count, never
  shrunk: the text size is the player's.

### 2026-12-06: A world played in turns steps on its input, and the session keeps its turns for `sim.undo`

Example game 7 (a puzzle on a board) needs two things no command offered: nothing passes until
a player acts, and the last moves are taken back one at a time. Both are capabilities, not
things of a game (AGENTS.md rule 16: to play in turns, to take a move back), so they are built
in their general form in the engine, and what a move does to the world stays in the pack's
rules (`design/turns.md`).

- **The rule is a key of the view, `turn_based`** (default false, written only when true). A
  world that says nothing about it keeps its text, its answers and its hashes. Chosen over a
  key of the document itself: the view already says how a world is played (through whose eyes,
  with a crosshair or not, with the game master or not), a project's `world.json` patches it as
  its other keys, and the change touches two files instead of the document, the format
  readers and the project's field lists.
- **A move is a `sim.input` that names a control and leaves a record that is not idle**
  (`Input::is_idle`: a button pressed, an axis moved, an action of the pack on; a look alone is
  none). `sim.step` gives such a world one tick at the most, and one only when a move is
  pending; the window asks for a step once a frame instead of by the clock. A first draft
  ticked for any change of the stored record. In the window that made a second tick when the
  player let go (two turns a move), and after an undo the earlier turn's record was stored
  again, so the same press was "no change". What a host sends is what counts: a host sends a
  held button once (the window does), and sends it again for a new move. A command that names
  no control keeps the held record (`sim.input` is a patch) and is no move.
- **A turn is one tick.** The simulation's own motions that take ticks (a walk, a stance, a
  reload) do not finish in one: a turn-based pack does such things in its rules, in the tick of
  the move. A turn of several ticks, until the world is at rest, is open.
- **The session keeps the simulation as it stood at the end of each turn, and where the run
  started** (at most 256 ends, the oldest out; the start stays, so the whole limit leads back
  to it). `sim.undo {turns}` makes one of them the running simulation: the state, the tick
  and the state hash are those the earlier turn ended with, exactly. A first draft kept the
  state *before* each tick: its hash was not the hash the earlier turn ended with, because the
  state hash mixes every character's input record and the next move's record was stored
  already. The end of a turn is what a player saw. One copy of a simulation a move: small for
  a board, bounded by the limit.
- **Exact by construction, not by running the simulation backwards**: it has no inverse
  (friction, settling, a round's flight). And by the engine, not by a pack's script: the tick
  is in the state hash, so no command that changes the world can give the earlier hash back.
- **The journal records `sim.undo` as any play command**, so a replay and a save made after an
  undo are exact, and a loaded run keeps the turns its replay rebuilt. A replay stopped at a
  tick is not (the tick was reached twice): written in `design/turns.md`.
- **What was changed since that turn without a step goes with the turns after it** (a menu's
  `var.set` that waited for its rules): the state kept is the turn's.
- **Not built:** an undo for commands sent to a clock-stepped world (as before), and a key of
  the window's own for undo (a pack's menu sends `sim.undo`).

### 2026-12-06: A camera the world places is not turned by the look; the camera's block says how much look it takes

The owner (2026-12-06): in the example games with a fixed camera, turning with the mouse
feels wrong. Until now Courier, Skyllop and Stackfall unbound `look_x`, `look_y` and
`free_look` in their `controls.json` to stop it: a workaround every pack had to know (and a
refused controls file undid, so the mouse turned again: 2026-12-05, *A game's controls list
names what the game uses*). Most engines let the camera decide. Decisions (`design/camera.md`,
*Look*):

- **A field on the world camera, `look`, with three values, over a boolean.** `none` turns
  nothing; `yaw` takes the heading only (the character's facing, and a `follow` or `top_down`
  camera that `turn_with_entity`; the head's while free look is held) and drops the tilt, so
  the aim is not touched; `free` is every look, as the player cameras always took it. A boolean
  would have made a pack choose between a chase camera that tilts the aim with every vertical
  mouse motion and one that cannot be steered at all: the heading-only camera is the common
  one (a game seen from behind or from above, aimed with keys or not at all), and `free` stays
  for a placed camera that wants the player's whole look. Written only where supplied, as
  `turn_with_entity` is; null in a layer takes a pack's off.
- **The defaults are by mode, so no file and no hash moves for a world that says nothing:**
  `free` for `first_person` and `third_person`, `none` for `fixed`, `follow` and `top_down`.
  (A block that sets `look` is document text, hashed as every camera field is.) A pack opts a
  placed camera in and a player rig out with the same field.
- **The window applies it before anything else hears the look.** What the camera does not take
  is dropped where the mouse and the stick's look axes are read: it turns no view, no body, no
  head and no aim, whether or not `free_look` is held. The pointer is not locked when no look
  applies (the keys and the mouse's buttons work as ever). The camera in use decides: the game
  master's free camera takes every look, else the block of the player's seat, else the world's
  camera, else (no block) the player's rig.
- **Where it takes no look, the window does not own the facing.** Its record carries the facing
  the simulation keeps the character at, so nothing the window sends turns the character back
  after a script or a seat turned it; the record sent before is brought in line, so this alone
  stores nothing.
- **Input as data is unchanged.** `sim.input` takes `yaw_deg`, `pitch_deg`, `head_yaw_deg` and
  `head_pitch_deg` as ever, they move the character, its head and its aim, and every hash stays
  where it was. The answer adds a `note` when the look fields it was given are ones the world's
  camera does not take (never an error), so an agent that wonders why its picture did not turn
  is told. Chosen over ignoring the values: an agent may well want a character to face somewhere
  in a fixed-camera game.
- **A top-down game whose character faces the mouse changes nothing here.** The window gives no
  cursor position to the simulation today and cursor aiming is not built; a pack turns its
  character with `sim.input` as before, and the look does not get in its way.
- **A menu's controls list follows the camera.** A list that says `bound_only` leaves out
  `look_x` and `free_look` when the camera takes no heading and `look_y` when it takes no tilt,
  though the mouse stays bound (`input.actions` says so): the list is what the game uses, as
  decided on 2026-12-05, and the camera now says whether the look is used.
- **The three examples drop their unbindings** of `look_x`, `look_y` and `free_look`, and
  `projects.rs` checks that the look is bound in each and left out of each pause menu's list.

### 2026-12-06: VisionCraft's emissive map and tangents are pinned: a glTF material's emissive texture and a primitive's `TANGENT` go through the adapter

Both `visioncraft-*` entries of the root `Cargo.toml` move from the tag `v0.2.6` to the commit
`f173fb0` of VisionCraft's main (five commits on v0.2.6: `Material::emissive_map` and
`Mesh::tangents`, with VisionCraft's decision of 5 December 2026). A commit, not a tag: the
branch waits for VisionCraft's release, and what is merged into `main` pins the tag
(2026-11-29). The last two pieces of the M6 import guarantees follow.

- **What broke:** nothing. `vc::Mesh` gained `tangents` (`None` by default; the three literals
  of `gamecraft-render` name it) and `vc::Material` gained `emissive_map` (`None` by default;
  every literal spreads `Default`). Besides the two crates the lock moved four Windows-only
  `windows-sys` edges (errno, rustix, tempfile and winapi-util to 0.59.0): a relabel by
  `cargo update`, as at the earlier moves, not a bump (561 packages before and after).
- **An emissive texture is the material's emissive map** (`Role::Emissive`: sRGB, its
  sampler's repeat as every texture, uploaded once and shared as they are): the surface emits
  `emissiveFactor * emissiveStrength * texel`, in cd/m2 as the factor alone did. glTF's default
  factor is black, so a texture over no factor shows nothing: a note of `model.check`, never a
  problem. An entity's `emissive` override replaces the colour and the strength and **keeps
  the file's map**, so the entity glows with the override's colour where the file glows; chosen
  over dropping the map, which would turn a model of lit windows into a block that glows
  everywhere under an override. Glass takes no glow, as before: its emissive texture is left
  out with its glow, a problem.
- **A primitive's `TANGENT` is the frame of its normal map** where the set is whole: an
  accessor with a vertex each and finite values. `xyz` goes through the node's matrix as a
  position difference does (a tangent lies on the surface, where a normal takes the inverse
  transpose), `w` is turned where the node mirrors (as the winding is), and a skinned primitive
  keeps them in bind space as the file has them. A list of triangles keeps its tangents only
  where every triangle of it came with a whole set, the rule VisionCraft's own loader follows;
  a set that is not whole counts as none and is said, and the file still loads (chosen over
  refusing it: without the file's frame a normal map is drawn as every normal map was until
  today). No MikkTSpace tangents are generated where a file has none: the frame the renderer
  builds per pixel from screen-space derivatives is that frame.
- **`model.check` reports both as read**: the material's `emissive` texture (listed since
  2026-12-05, drawn since today) and, for a normal-mapped material, `tangents: {file,
  derivatives}`, the meshes whose `TANGENT` it reads and those it leaves to the frame built per
  pixel. The sentences that called them left out are gone; `asset.list` and a picture's
  `problems` agree, as they share the pass.
- **Known, and left:** beyond an entity's own draw distances the merged far level of its cell
  shades a normal-mapped model in the frame built per pixel (the merged meshes carry no
  tangents), as an impostor does in VisionCraft: at that size nothing of it shows.

**Checked** (the branch `feat/emissive-tangents`, 2026-12-06): on a GPU (the laptop's Intel
Iris Xe, Mesa) and on llvmpipe, `gamecraft-render`'s `import` tests read their pictures: at
midnight a cube with an emissive texture shows its white stripe as bright as the same factor
alone and its black as dark as a cube without a glow; a normal-mapped quad with the file's
`TANGENT` gives the picture it gives without them (byte-identical on the GPU, one level apart
at most on llvmpipe), while the frame turned, mirrored or reversed moves its leaned half by 22
to 53 levels of 255 and leaves the flat half within 0.7. Before the change the same tests
failed: the texture "not read", every frame the same picture. The other picture tests (`gpu`,
`offscreen`, `glow`, `emissive`, the CLI's `gpu`) keep their counts and, but for the lamp's
night picture that now glows through its texture, their bytes; the native hash report of the
52 scenarios is the baseline's, entry for entry (1829); `cargo xtask ci --no-gpu-tests` and
`panic_hunt` pass.

### 2026-12-06: A prism keeps a building's footprint: a `shape` kind, a fixed triangle mesh, cut by slabs

Roadmap M3, *Open: found by building a large real-place map*, item 22; the open point of
2026-12-05 (*a footprint shape*). A building from OpenStreetMap is an L, a U or a ring round a
courtyard, and the least rectangle around it filled the corner again. Decisions:

- **A prism is a kind of `shape`, not a component of its own.** `kind: "prism"` with
  `outline`, `holes` and `height_m`: it is a simple solid standing on the entity's position
  like the box, drawn with the colour, `solid` and `visible` of the shape, scaled by the
  entity's scale (x and z by their own, the height by y) and placed by every command that
  places a shape. Chosen over a `polygon` component (one more thing for every reader,
  command, the far levels and the GM to know) and over a model (a file for what is three
  numbers). The three fields are written only when set and the kind is the last of the enum,
  so no file or hash of a world without a prism moved.
- **The rings are checked once, in `gamecraft-world`, with named limits**: 3 to 256 points a
  ring, 16 holes, 512 points together, 0.01 m between consecutive points, 0.01 m2 of area,
  within ±10000 m; no edge crosses or touches another of its own ring, a hole lies inside the
  outline and touches neither it nor another hole. A fault names its field
  (`shape.outline[3]`, `shape.holes[1][2]`, `shape.holes`), the value and the nearest valid
  thing, as every refusal does. A ring written the other way round is not refused
  (OpenStreetMap has both): it is validated as given, so that an error names the point as
  written, and then stored the one way round (the outline counter-clockwise as the algebra
  counts it in (x, z), every hole clockwise), so the document of a prism is the same however
  it was drawn and diffs and merges; `entity.add` says in `notes` when it reversed a ring. A
  prism stands upright (a pitch or a roll is refused) and is never a `body`.
- **It is a fixed triangle mesh in the physics, never a convex decomposition.** Rapier's
  `trimesh` collider takes the surface (walls, roof, floor) as the renderer draws it; a body
  rests on the roof, a projectile and a swept shape meet the walls. Chosen over convex
  decomposition (a solver and a dependency for what Rapier already collides with exactly,
  and a decomposition is derived data that has to be rebuilt and kept) and over one convex
  hull (which fills the courtyard and the missing quadrant). A prism with a `body` is refused
  by the document: a dynamic trimesh is not a shape the engine has a use for yet (open).
- **The caps are cut into triangles by slabs, not by ear clipping.** The outline and its holes
  are cut into trapezoids, one slab from each distinct x to the next, the crossings of the
  rings with the slab's middle paired even-odd, and each trapezoid closed by a sweep over the
  corners of its two sides. Ear clipping needs a bridge from every hole to the outline, and
  a bridged ring of two holes that share a bridge corner is weakly simple: it has no valid
  ear to cut (found with a probe, 2026-12-06), so the cut stalled. The slabs
  always end, in O(n² log n) at worst for n points, give triangles inside the material only
  (checked: every triangle's middle lies in the solid, the areas add up to the ring's), and
  need no library. The surface is derived data, built where it is read (the physics, the
  renderer), never stored.
- **Characters are pushed by the walls, rays are cut wall by wall.** A character's circle is
  pushed off the nearest wall, a push a wall for a corner (at most eight passes); a ray is cut
  by every wall, the roof and the floor, and its exit is the first surface ahead of its entry,
  so a ray through a courtyard measures the wall it is in, not the building. The navigation
  raster takes the rings themselves (a courtyard is walkable), and the index keeps the box
  around them. The floor is drawn nowhere (it is under the ground); the walls and the roof are
  merged per cell and colour near, into the far levels of a cell as the other shapes are.
- **The importer places the outline itself.** The ring is thinned to what the engine takes
  (Douglas–Peucker to 256 points), the 16 largest holes of a multipolygon are kept, the
  engine's check decides, and where it refuses the outline the least rectangle is placed as a
  box, counted by reason (`buildings_as_boxes_crosses`, `..._points`, ...) and said in a
  warning for that building. Chosen over refusing the building (a map loses a
  house for a knot in the data) and over always placing a box (the thing this closes).

### 2026-12-04: A door closes by itself on its own time, a behaviour closes it behind itself on its own habit, and a key holder is planned through its locked door

Roadmap M7, *doors that close* (`design/navigation.md`, *Closing by itself* and *Closing
behind*): `close_after_s` on the door, `close_behind` on the behaviour, the `door_unlocked`
event, and the planner's `opens` takes the character. Decisions:

- **The time is the door's, the habit is the behaviour's.** `close_after_s` is a field of the
  door: a spring that closes it, whoever opened it. `close_behind` is a field of the behaviour:
  the one who walks through decides, and the same door is left open by a character without the
  habit. Chosen over `close_behind` on the door, which would make a player's character and
  every patrol close it too, and over a time on the behaviour, which is not whose it is.
  Both are off by default and written only when set: every hash stayed.
- **Never on a character, and never in the face of the one who opened it on its way.** A door
  that is due waits for a character in its sweep (`held_by`), and its time waits for a
  behaviour that opened it on its way until it is through and clear, or gone. A character that
  merely stands in the open doorway is not waited for by the time: the panel is held instead,
  since a door that waited for everybody standing there would never close.
- **The countdown is hashed only while there is one**, after a mark of its own under
  `HASH_MARK_DOORS`: a world without a closing door keeps its hashes (`door-close` is the
  wasmcheck oracle).
- **A key holder unlocks as it opens**, from a behaviour at the door, `interact` or
  `door.open` with `who`: `locked` is cleared in the running world and `door_unlocked` is
  raised before the swing's `door_opened`. The planner's `opens` takes the character the way
  is for and holds to the rule `check_move` holds to at the door; `nav.path` and the link list,
  asked for an agent without a character, still pass *not locked*. Chosen over planning around
  every locked door (a guard with a key could not walk its post) and over a `can_open` flag on
  the agent (the key is data the world has, and the plan follows it).

### 2026-12-05: The far levels keep a model's glow, and a `glow` is a component that is a quad

The open point of 2026-11-27 is closed and the wish list's emissive window that is no model is
built (`docs/design/projects.md`, *Emissive* and *A `glow` component*).

- **A merged mesh has a part per (material, override).** The merged mesh of a cell merges what
  is alike; a model with the `emissive` override is not alike its dark neighbour, so its
  triangles of each material go to a part of their own, drawn with the variant material the
  model's own item uses (kept per build, as the world's colour materials are). Chosen over
  giving every merged part per-instance material data, which the pinned VisionCraft has no
  slot for. A cell that holds only dark models merges as before, to the bit: its file key and
  its content hash are unchanged. A cell that holds a glowing model writes its override into
  the key (so a changed override merges again) and as a part of kind 2 into the cache file
  (three colours and a strength after the material's own bits); the format version stays 1,
  and an older engine that reads such a file sees a damaged part and merges the cell again.
- **A `glow` is decoration, like a `decal`.** It is a component (`{size_m, color, strength,
  two_sided?}`) with the generic component commands, no `glow.*` commands, no collider and no
  part in the simulation: a ray, a line of sight, a projectile and a walking character pass
  through it. The state hash is the hash of the world's text, so adding one moves it as a
  decal does; every world without glows keeps its hash. Its strength is in the unit of the
  model's `emissive` (1 is 1000 cd/m2), so a pane and a model can be made to agree.
- **It is centred on the entity, with no offset of its own.** A window, a lamp or a sign is an
  entity of its own where it belongs (a prefab's child, in the wall's frame); an offset field
  would be the `decal`'s over again for the few cases where an entity must carry both a body
  and a pane. If a second, unrelated case asks for it, the component grows an `offset`.
- **One item per colour, strength and sides, drawn to the far plane, casting no shadow.** An
  opaque quad in front of a wall would shade the wall by its shadow; a lit pane lights
  nothing (that is a `light`), so it casts none. It is one item with an instance per glow
  because a hundred windows of a street are one draw.

### 2026-12-05: A room behind a `glow` is a field of the glow; its data is complete and its drawing waits for the renderer

The roadmap's "cheap interior suggestion for dusk" (`docs/roadmap.md`, M3, *Emissive windows*):
a lit window reads as a room behind glass and not as a flat bright pane, with no room modelled.
The technique is interior mapping (Joost van Dongen, *Interior Mapping: A New Technique for
Rendering Realistic Buildings*, 2008: per fragment the eye's ray is cast into a virtual box of
rooms behind the facade, and the pixel takes the colour of the wall, floor or ceiling it
meets), worked from the paper and public descriptions only.

- **The room is a field of the `glow`, not a component of its own.** `interior: {depth_m,
  seed}` (`GLOW_INTERIOR_*` in `gamecraft-world/src/limits.rs`: the depth 0.1 to 100 metres,
  default 4; any seed, default 0), written only when it is set, its fields only when they are
  not the defaults. A room behind a pane means nothing without the pane: it is how the pane is
  drawn. The pane's own `color` and `strength` are the room's light, so they are not repeated;
  one entity, one component, no pair to validate (a room without a pane) and no new kind in the
  catalog, the queries and the protocol. A world without the field keeps its text and every
  hash (`wasm-hash`); the simulation never reads it.
- **The drawing waits for VisionCraft, and every picture says so.** The pinned VisionCraft
  (v0.2.6) offers no way to draw a room behind a surface from an item: its `Material` has no
  custom fragment path and no emissive map (an emissive is one colour and one strength per
  material, so a textured pane cannot be lit), its parallax occlusion runs on upward-facing
  triplanar surfaces only (a relief of the ground; `Mesh` carries no tangents), and there is no
  projective texturing. So a `glow` with an `interior` is drawn as the plain glow of its colour
  and strength, at every distance (a glow is its own item to the far plane, never a merged
  mesh), and every picture carries one problem line that names those glows and says why
  (`gamecraft-render/src/glow.rs`, `room_not_drawn`). The picture's gate, the parallax oracle
  (the halves of an interior window differ more between a front view and a side view than a
  plain pane's halves do), is written and ignored in `gamecraft-render/tests/glow.rs`, to be
  taken off the ignore when the room is drawn. Chosen over drawing nothing (a window that
  vanishes is worse than a flat pane) and over a geometric room (that is modelling rooms, and
  it needs a hole in every facade).
- **What the renderer must offer** is written under *Open* in `docs/design/projects.md`: a
  surface model in the spirit of `Glass` and `Water` that casts the eye's ray into a box behind
  the quad and lets the hit pick the room's colours from a map, emitted as light. A custom
  fragment hook would do as well, but it puts shader code in this repository (rule 13); a
  surface model keeps the renderer's. GameCraft's side is then data: texture coordinates on the
  quad, an atlas per seed, and the two numbers.

### 2026-12-05: The geodata importer reads WGS 84 / UTM only, its rules are a table in data, and a building is a box until a shape carries a footprint

Roadmap *Open: found by building a large real-place map*, item 5 (`design/geodata.md`):
`geodata.import`, `geodata.to_world` and `gamecraft-cli project import-geodata`. Decisions:

- **UTM only, by the EPSG codes of WGS 84 / UTM** (32601 to 32660 and 32701 to 32760), or a
  user-defined CRS that says WGS 84 and a transverse Mercator projection. A raster in another
  projection is reprojected first with the GIS tool the user already has (`gdalwarp`): the
  engine does not become a projection library. The vertical datum is not read; the numbers are
  metres as the file holds them.
- **The projection is Krueger's series to the sixth order as Karney (2011) gives it**, written
  from the paper in `gamecraft-math` through `Portable`, not taken from a library: the rule of
  no new dependency and of deterministic maths on every platform, and UTM is one projection
  with a closed form that a zone wide is exact to a millimetre. Its tests hold GeoConvert's
  points to a millimetre.
- **The origin is a sample of the DEM and a window an even number of intervals wide**, so the
  centre is a sample with the same room on every side; the frame's extent is the square of the
  samples, where the terrain gives ground, not the outer edge of the pixels.
- **The reader of `.osm` is our own, streamed**, as the GeoTIFF reader is: OSM XML is plain
  elements with attributes. PBF is refused with the command that converts it. A reference to a
  node the file does not hold is a skip that is counted, not an error, so one gap in an
  extract does not stop a map; a coordinate that is not a number is an error.
- **The rules are a table in data** (`ImportRules`): the width of a road by `highway` class,
  3 m a storey, a default height of 7 m, the names of the layers; the command takes what
  differs. What a building *is* in a game (its prefab, its material, whether it can be
  entered) stays in the game (rule 16).
- **A building is an oriented box**: the least rectangle around the hull of its footprint,
  standing on the lowest ground under its corners. No component carries a polygon today (a
  `shape` is a box, a sphere or a cylinder), and a new component is the developer's to decide.
  Open: a footprint shape; the importer then places it and keeps the holes of a multipolygon.
  Closed 2026-12-06: the `shape` kind `prism` (*A prism keeps a building's footprint*); the
  importer places it and keeps the holes, the box only where the outline is refused.
- **Water is one flat surface at the median height of its shore** (the `water` component is
  flat): robust against one wrong shore sample; a lake on a slope is a step at one side.
- **The licences are parameters; the importer assumes none.** A record of each source goes
  into the pack as an asset beside the licence record the user gives, as `asset.import` writes
  them. ODbL is not one of the three licences the engine writes the credit line of (2026-12-04),
  so `asset.credits` lists the extract in `other`; whether the engine learns ODbL is open.
- **An element's `name` tag names its entity** (at most 200 characters), so a player or an
  agent finds a road or a lake by name; no other tag is kept in the world.

### 2026-12-05: A game's controls list names what the game uses: the pack unbinds the rest, and its menus' lists say `bound_only`

The examples' polish, after the stills of Courier and Skyllop showed "Look left and right
(pixels right)" in the controls of games with a fixed camera (`design/ui.md`, *Menus as data*).
A pack can leave an action out of its controls list in two ways: by unbinding it in its
`controls.json` (the layer replaces the engine's default with no binding) or by a menu's
`bindings` item listing only the actions that have a binding (`bound_only: true`). Both are
used, for different reasons:

- **Unbinding is the truth of the game, not of the list.** An action a game has no use for is
  not bound: the key does nothing, `input.actions` says so, and no menu shows it as something
  to press. Listing only chosen actions while the key still works would be a lie. So Courier
  unbinds the mouse look (its camera is fixed), the map actions (the pack has no sheet) and the
  weapons, as Skyllop unbinds what a hopper does not do. Chosen over an item naming the
  actions it shows (an `only` list): that would be a second list to keep in step with the
  first, and the controls file already is the game's list.
- **`bound_only` is for the "not bound" rows.** The engine's defaults bind some sixty actions;
  a game that unbinds most of them would show most of its controls list as "not bound", which
  tells a player nothing. A game's `bindings` items say `bound_only`, so the list is what the
  game uses. The engine's own menus keep every action: a world of the engine uses most of
  them, and a "not bound" row is where a player binds one from the menu.
- The labels of the look axes lost their "(pixels right)": the units are the binding's, not
  the player's (`action.look_x`, `action.look_y` in the engine's languages).
- **Found on the way, and why the list lied in two games:** a controls file with one wrong
  entry is refused as a whole (a warning of `project.open`, the defaults play). Skyllop's named
  `move_back` and Stackfall's declared `move_right`, an engine action: in the window A and D
  moved the hopper the wrong way and the mouse looked, Stackfall's arrow keys and Space did
  nothing, while every test (which sends `sim.input`) stayed green. The packs are fixed, and
  `apps/gamecraft-cli/tests/projects.rs` opens every example and fails when its controls file is
  not used or a key its start screen names is not bound. The refusal stays whole (a half-used
  file would bind the player's keys by accident); a game's keys are proven from its pack, not
  from its scripts.

The trade-off: with `bound_only` an action the game leaves unbound cannot be bound from that
menu. That is the pack's choice to make: a player who wants a key the game does not use is
editing the game, and `input.bind` and the user's controls layer are for that.

### 2026-12-05: A menu's text wraps at the column's width, and a line that cannot fit is a problem of the picture

Skyllop's start screen cut its longest rule after 64 characters ("... A fall costs a life
to"): a text item was drawn as one line of at most 64 characters, and the column was wider
than the line needed only below 100 %. Decided (`design/ui.md`, *One layout*): a text item is
laid out by the renderer's fonts at its column's width and wraps at a word, over as many lines
as it needs, whatever its length; a row is as tall as its lines. When the lines do not fit
above the foot, the picture's `problems` say which menu, screen and item, how many lines it
takes and how many pixels were left, and the items after it are not drawn: never a silent cut.
Chosen over shrinking the text to fit (the engine never shrinks words: a player's text size
is the player's) and over cutting with an ellipsis (a rule the player cannot read is a rule
the game does not have). The example games' lines are written to fit one line at 150 % in a
16:9 or a 16:10 window, and a test lays out every menu of the three games at 100 % and 150 %
in both languages.

### 2026-12-05: Tumble as a game a person plays: the camera is the third-person rig, the menus open by a variable, the sounds play on the events, and a person's winning playthrough was searched

The same item, the example (`examples/tumble`, its README). Decisions:

- **The camera is the engine's third-person rig**, behind the thrower and above it, turning
  with it: the stack is in view when it aims. The rig's boom is longer than the room the old
  yard left behind the thrower (its south wall stood where the camera ends), so the wall moved
  4 m south rather than the rig shrinking; the thrower stands 1.2 m behind the balls, so every
  ball is within its reach from the start.
- **The won and lost menus open by a variable** (`phase`: 0 the start menu, 1 playing, 2 lost,
  3 won), as Stackfall's do. Play again is the engine's `restart`: the world is rebuilt and the
  start menu opens again. The pause menu is the engine's own; Tumble ships no second one.
- **The counts are in the menus and on the HUD, not in the messages.** A message shown by its
  key takes plain values for its arguments (it is resolved in each player's language), and a
  trigger's parameters take an expression only at the top level, so the won and lost messages
  are sentences; the menus' lines bind `var.off` and `var.crates_on`.
- **The sounds are played by triggers on the events**: `thrown` by the tag `player`, a change
  of `off`, and inside the `won` and `lost` triggers. The WAVs are made by a script (CC0).
- **A person's playthrough was searched, not hand-made**: `tools/person.py` plays candidate
  throws through the game itself (a beam search over aim, pitch and charge) and writes
  `playthrough-person.json`; two throws win, the first takes nine crates off. It is pinned
  natively and in wasm as the scenario `tumble-person`, with `sim.input` records only.
- **The arc was made legible after looking at the stills**: from the thrower's own camera the
  arc runs away along the line of sight, so its dots were made thicker (0.006 of the frame's
  height by default, 0.008 in Tumble), redder (the pack's colour) and slower to fade (0.65 of
  its alpha at the far end).
- **A rule of a pack's menu is one line.** A `text` item of a menu is cut at its column, not
  wrapped, so each line of the start menu is short enough in both languages.

### 2026-12-05: A held body stays a dynamic body that meets nothing; the throw reuses `interact` and the primary action; the aim arc is a HUD widget

Roadmap item t114, the engine's *pick up and throw* (`design/physics.md`, *Pick up and throw*):
a `throw` block on the `character` component, `body.pick_up`, `body.put_down` and `body.throw`,
the `picked_up`, `put_down` and `thrown` events, `held(who)` in an expression and the HUD's
`held.body`, `throw.charge` and `throw.arc`. Decisions:

- **A held body stays a dynamic body** of the rigid-body world, with collision groups that
  meet nothing, teleported to the hand point after each physics step with zero velocity. Chosen
  over a kinematic body or taking it out of the world for a tick: both need a second notion of
  "has a rigid body" in `is_dynamic`, `write_state` and `sync_rigids`, and an entity rebuilt
  while held would have come back as the wrong kind. The cost is a teleport a tick per held
  body, which is bounded by the number of characters.
- **No new control actions.** A press of `interact` takes the nearest light body in reach when
  nothing else is there to act on, and puts a held body down; the primary action, held, charges
  a throw and lets go of it, and the launcher fires nothing meanwhile (as while it vaults).
  Chosen over `interact` plus a second button: the brief allows "interact", and every extra
  action is a key and a pad button that a pack's bindings must find room for.
- **The throw's numbers are the block's**: mass limit, slowest and fastest speed, charge time
  and an upward bias of the look (10 degrees by default), so a level aim lobs a little instead
  of driving the body into the ground at the thrower's feet.
- **Hashed only while somebody holds something**, under a mark of its own, as seats and actions
  are: a world in which nobody picks anything up hashes as it did, and every pinned hash
  outside the Tumble example stayed.
- **The aim arc is a HUD widget** (`arc`, bound to `throw.arc`), drawn by the renderer among
  its depth-tested world lines from the points the engine works out, off until a pack's profile
  has it. Chosen over a field of the `view` settings: it is an aid a pack or a player chooses,
  it follows the HUD's rules (a profile, a palette, a language, `hud.state`), and a picture
  from `view.render` has it too. Its maths is the simulation's own `gamecraft_sim::throw::arc`,
  the same four substeps of semi-implicit Euler a tick, so it lands where the body lands.
- **Triggers do not run the three commands**: they act on the simulation between two ticks, as
  `body.impulse` does, and stay with the agent and the journal. A pack plays a sound on the
  events instead.

### 2026-12-05: Seats are data of the vehicle, a driver's input drives it beside the vehicle's own, an order that drives is pure pursuit, and the walking keys drive in a mode's layer

Roadmap M4 step 8, part 2 (`design/physics.md`, *Seats*; `design/ai.md`, *Driving*;
`design/camera.md`, *A camera per seat*; `design/controls.md`, *Driving*): `seats` on the
`vehicle` component, `vehicle.enter` and `vehicle.exit`, a driver's `sim.input`, `ai.drive`, the
`entered` and `exited` events, a camera per seat and the window's driving keys. Decisions:

- **A seated character has no capsule.** It follows its seat each tick, after the vehicles
  step, and is left out of the character controller and the colliders until it stands again, so
  it never collides with its own vehicle and costs nothing while it rides. Chosen over a
  kinematic capsule carried by the vehicle, which the vehicle's rays would have seen.
- **The driver's input adds to the vehicle's own.** Each tick the drivers of a vehicle are
  summed, clamped, and added to the input the vehicle was given by its own id, clamped again:
  part 1's way of driving stays as it was (rule 5), a driver's throttle is bit-identical to the
  vehicle's own, and a vehicle may be driven by a script and a player at once. A passenger is
  refused the three, by name. An input of the driver's own ends its order that drives.
- **Who sits where is hashed only while anybody sits**, under a mark of its own, and an order
  too, only while one has one: every pinned hash stayed; `vehicle-seats` is the wasmcheck
  oracle.
- **The seat's exit point, else the nearest free ground outwards.** Rings of 0.5 m from the
  vehicle's base through the seat's `exit` point, 2.5 m at most, a step up or a drop of at most
  3 m down, a way to it a slim capsule clears; nothing free is a refusal that says so, never a
  character inside a wall or under the ground.
- **The order that drives is pure pursuit**, the look-ahead 4 m at least and 0.8 s of travel,
  the speed held by the throttle's error and the brakes before the point, over within 2 m at a
  walking pace, given up after 30 s without progress. Chosen over a spline or a behaviour-graph
  state: one closed form, no road network, the same bits in wasm. No nav mesh for vehicles in
  this step (open). Amended 2026-12-04 with the tyres of vehicle dynamics step 2: a car past
  its point and within the 2 m of the arrival stops there (the stop's curve reads no way
  left) instead of speeding up again for the way back, which left a car that had rolled a
  little past circling its point at a metre a second or more.
- **A seat's camera block follows the vehicle when it names no target**, the one case of the
  camera format where `target` may be left out; the other modes are as for a character on foot.
  Without a block the player's usual camera stands at the seat (a seated pose is open).
- **The walking keys drive, in a mode's layer.** `throttle`, `steer` and `brake` are engine
  actions of a group *vehicles* that the defaults leave unbound; the window installs the driving
  mode's layer (W and S, A and D, Space, and the pad's stick and south button) while the
  character it plays sits in a driver's seat and takes it off when it gets out, as the game
  master's mode does. Chosen over default bindings on the walking keys (a standing conflict in
  `input.conflicts`) and over unbound actions only (nobody could drive out of the box). While
  the mode is on the shared keys are reported, as the game master's `KeyE` is: both act, and
  nothing comes of walking while seated. The view turns with the seat: the body's facing is the
  seat's and the mouse turns the head apart from it.

### 2026-12-05: A vehicle is driven by its own id, its resistance is data, and the springs see the velocity the body moved with

Roadmap M4 step 8 (`design/physics.md`, *Vehicles*): the `vehicle` component, the library's
ray-cast controller behind the physics adapter, and `vehicle.add`, `vehicle.set`,
`vehicle.remove` and `vehicle.inspect`. Decisions:

- **The input names the vehicle, not a seat.** `sim.input {entity, throttle, steer, brake}` is
  given for the entity with the `vehicle` component, by its own id, and holds until replaced as
  a character's does (rule 5: anything can be driven by data). Chosen over a sitting character
  because it is the simplest that drives at all: no seat, no getting in and out, no second
  record to hash. Those are a later step when a pack needs them. A character given one of the
  three, or a vehicle given a character's field, is refused saying which is whose.
- **The library's controller, stepped after the library's step.** One ray-cast vehicle
  controller per vehicle, made at the first take-over and again when the body or the component
  changes; its impulses of a tick move the body in the next. The controller has no rolling
  resistance and no drag, so the component carries them as data (`rolling_resistance` as a
  share of the weight, `drag` in newtons per (m/s)^2) and the adapter applies them: the steady
  speed is a closed form a test can check. The brake of the document is a force; the library's
  is an impulse cap, so the adapter gives each wheel `F dt / wheels`.
- **The damper sees the mean velocity of the step.** The controller reads the chassis's velocity
  at the end of the step, which carries the whole tick's gravity while the body moved with the
  mean of the step. Handed that mean (the velocity less `(S - 1) / 2S` of the tick's gravity),
  the springs sag by exactly `g / (wheels x stiffness)` and a resting vehicle is not pushed
  down by its own rolling resistance. Without it the sag was 12 % past the closed form and the
  resistance acted on gravity.
- **The stiffness and the damping are per kilogram of body**, as the library multiplies them by
  the chassis's mass, so one default spring fits every vehicle; capped at 2000 and 100 because
  the impulse scheme rings above.
- **The wheels are not drawn yet.** `vehicle.inspect` gives each wheel's `steer_deg` and
  `spin_deg` for a pack that draws them; the engine draws the chassis alone. No slip curve, so
  no handbrake turn: the tyre is a spring along the axle, as in the library.
- **A world without vehicles hashes as before.** The inputs are hashed under a mark of their
  own, only while a vehicle has one; every pinned hash stayed, and
  `vehicles-straight-turn-stop` is the wasmcheck oracle for the vehicle itself.

### 2026-12-05: A save file has its own format version, on the framework of every file the engine reads

Found when the save-and-resume branch was merged into the integration line, where every
reader of a file had been put on `gamecraft_world::format` (`design/formats.md`): the
branch's `sim.load` checked `gamecraft_save` by hand. Decisions:

- **The save file is a format of the framework**, `SAVE_FILE_FORMAT` in
  `gamecraft-engine/src/save.rs`: key `gamecraft_save`, version 1, no steps. A file without
  the key is version 1; a newer one is refused whole, before anything else of it is read, by
  the framework's sentence naming both versions and the engine. Chosen over the branch's own
  sentence so every file the engine reads refuses the same way.
- **The checkpoint envelope lives in the engine, not in `gamecraft-sim`.** It embeds a
  journal, which the engine owns, and the simulation exposes what is its own (`tick`,
  `time_s`, `inputs`, `state_hash`, `world`); so `gamecraft-sim` keeps JSON as a dependency
  of its tests only. The brief had said "the crate that owns the state"; with a save that is
  the world, a boundary and a journal, that is the engine.

### 2026-12-05: A `swim` block on the character, and deep water as ground to it

Roadmap M7, *Swimming* (`design/water.md`, *Swimming*; `design/navigation.md`, *Swimming*).
Decisions:

- **The block is on `character`, not a component of its own.** The controller reads its
  speeds from `character` (`walk_speed_mps`, `run_speed_mps`, `jump_speed_mps`): the swimming
  speed is one more of them, and the wading depths are the same for every character. `swim
  {enabled? = false, speed_mps? = 1, float_depth_m? = 1.5, breath_s?}`; every default is
  skipped on write, so a document says no more than it means.
- **Off, or absent, is the old world to the bit.** The character never floats, is refused by
  water deeper than 1.5 m as it always was, `sim.state` has no `swimming` for it, the state
  hash writes nothing, and every pinned scenario keeps its hash.
- **A swimmer floats from the water it would be refused by.** Where the water is deeper than
  `WADE_MAX_DEPTH_M` its height follows the surface at `float_depth_m` under it, whatever that
  number is: `float_depth_m` says how deep the body hangs (the eye stays over the surface:
  it is checked against `eye_height_m`), not where it starts to float. In shallower water it
  wades as anyone does, so it wades into the pond and floats without a step in height.
- **The surface is ground to it.** No water is refused: the surface takes its weight as the
  ground takes a step. A bank more than a step above the float level is a wall: it swims on
  along the bank. A fall into deep water lands on the surface and nobody is hurt (a fall is
  stopped by the ground, and this is not the ground it hit); water too shallow to swim in
  still hurts.
- **It swims upright, and it does not fight from the water.** The stance it asks for is
  ignored while it swims, as for a body on a vault (not refused: it counts again on the
  shore), the jump is refused, and `fire` does nothing while it swims. A stroke, and a body
  level with the surface, are animation (M6).
- **The state hash writes who swims, only while the document has the block** (`HASH_MARK_SWIM`):
  a replay that ended with one swimming and one wading at the same place must not be the same
  state. A world without the block keeps every hash it had.
- **On the mesh the float level is a surface**, a swum polygon, at `surface - float_depth_m`,
  where the bed lies deeper than the agent wades; a step between it and the ground is at most
  `max_climb_m` up, either way. The cost of a swum stretch is data of the agent (`cost` 1.6:
  walk 1.6 m/s, swim 1 m/s), so a pack can make its water dear. Tiles with a swum polygon
  are `GCNAV03`; every other tile keeps its `GCNAV02` bytes and hash.
- **Not built** (*Open* of `design/water.md`): diving (`breath_s` is data for it and nothing
  reads it), currents, boats.

### 2026-12-05: A character that goes down is down and alive on a clock when its `health` says so, and a revive stands it up

Roadmap M5, *Reviving a character that is down* (`design/ballistics.md`, *Down, revive and
die*). Decisions:

- **The rule is a block on `health`, off by default.** `incapacitation {enabled, bleed_out_s,
  revive_health, die_above_damage?}`. Chosen over a flag or a block on `character`: health is
  where being down lives (`current` 0 is down), and the block only changes what 0 means. With
  the block absent or off nothing changes: no record, nothing in the state hash, the same
  refusals word for word, and every pinned scenario is as it was (`cargo xtask wasm-hash`).
- **Down and alive is state of the simulation, not of the document.** The document says the
  health is 0 and the block says the character is alive; the tick it went down in, its clock
  and its death follow from the play, which the journal replays. The `down` event keeps its
  meaning (health 0: it stops); a `died` event says how it ended, a `revived` event that it is
  up again, and a trigger waits for either.
- **A revive is a treatment of an item.** `kind: "revive"` with its `duration_s`, applied by
  another character within reach and interrupted like any application; it stands the character
  up with a share of its `max` health, the item's `revive_health` or its block's. The engine
  has no number for how long a revive takes or how much health it gives: a pack's item has. A
  revive by kind alone is refused, as every kind but the tourniquet.
- **While it is down it goes on bleeding and takes every treatment.** So a medic can stop the
  bleeding of a character it cannot stand up yet. A heal, a dressing and a tourniquet buy the
  clock again; with nothing bleeding it is stabilised (no clock) until something bleeds
  again. A heal gives it blood, never health: nothing stands it up but a revive. It dies of
  its clock (`cause: clock`) or of a hit above `die_above_damage` (`cause: damage`).
- **In the state hash under a mark of its own, only where there is any** (per character down
  and alive: since when, who, its zone, its clock, its death). `TreatmentKind::Revive` was
  added after `Heal`, so no value moves.
- **Not built** (*Open*): what a character down and alive looks like (animation, M6), and
  getting up after a revive as a move.

### 2026-12-05: Treatment is an item's data; an application takes time, needs a still treater within reach, and is interrupted

Roadmap M5, *Healing and treatment* (`design/ballistics.md`, *Treatment and healing*). The
tourniquet of 2026-12-01 was the one treatment, with its seconds passed by the game on every
command. Decisions:

- **What a treatment does is data of the item.** A pack's item carries a `treatment`: its kind
  (`tourniquet`, `dressing`, `splint`, `heal`), the sites it goes on (`limb`, `junctional`,
  `truncal`), how long it takes and its effect. The engine has no table of how fast a medkit
  gives blood back: a realism pack has, and the numbers are the pack's. `sim.input {treat:
  {target, zone?, item}}` names the item the treater carries; one unit is used up when the
  application is done. The by-kind form `{kind: "tourniquet", duration_s}` stays for a game
  that keeps no items (every journal, test and pinned hash of 2026-12-01 is as it was); the two
  forms are not mixed, and a kind but the tourniquet by name is refused: its numbers are an
  item's.
- **A zone keeps its wounds, what a dressing stops and the tourniquet apart.** So a dressing
  goes under a tourniquet, and a tourniquet taken off (`remove: true`) gives back what remains
  of the zone's bleeding instead of all of it; a wound opened after a dressing bleeds in full;
  a wound opened under a tourniquet opens nothing until it comes off. Chosen over one rate per
  zone because the three facts have different lifetimes and each changes what the next command
  does. A zone a pack marks `junctional` (the groin, the axilla, the neck) is the site between
  a limb's and the trunk's: a limb's tourniquet does not go there, a junctional dressing does.
- **An application takes time, and the treater is busy.** A treater whose input moves, jumps,
  vaults or fires treats nobody: the command is refused (on the input it is about to store,
  not the one stored: `sim.input` builds the whole input first), and an application in progress
  is **interrupted**, by moving, firing, being hit or hurt by a fall, or by the treated getting
  out of reach. The progress is **lost**: the simplest rule, nothing is applied until it is
  done, and the next `treat` starts over. The treated may be moved (carried, dragged); only
  losing it ends the application. Reach is the character's `reach_m` (2 m), from the treater's
  eye to the treated body's axis; self-aid needs none.
- **A splinted broken leg carries weight.** The bone is not mended (`broken` still names it);
  the limb's function is raised to the splint's share, and the rise no longer counts a
  splinted broken leg: asked to stand, the body rises. A limb that works at the share already
  is not splinted (refused).
- **A heal is a closed form from a base.** Health is restored at `health_per_s` from where the
  heal started, up to `up_to` of `max` and never beyond `max`, so the cap is reached on the tick
  the numbers say (40 at 10 a second up to three quarters is exactly 75.0 after 210 ticks), not
  one tick late by the drift of 210 additions. When anything else moved the health meanwhile
  (a round, a command) the heal restores from what there is now. Blood is given back at
  `blood_ml_per_s`, never beyond what was lost, taken from the zones in the order they were
  opened; the down tick counts at the rate that remains. A heal is done early, with `treated`,
  when nothing is left to restore.
- **A target at health 0 stays refused** (the orchestrator's decision of 2026-12-05): the
  brief's "a downed one" means a prone, wounded character that is alive, which is treated as a
  standing one. Reviving a character at health 0 (what it returns to: stance, clocks, the
  `down` event) is its own feature: *Down, revive and die* (the entry above).
- **In the state hash only where there is any**: what each dressing stops and on which wounds,
  the zones a splint is on, and the six fields of an application that is not a plain
  tourniquet; the event JSON of the three treatment events gains `remove` only when true. So
  every world that ties a plain tourniquet or nothing keeps its hashes (`cargo xtask
  wasm-hash`: the pinned scenarios are as they were).
- **Not built** (*Open*): a bone mended over time, a limb under a tourniquet (two hours), the
  time of taking an item out of its slot, and a key of the window.

### 2026-12-04: A door is a component whose panel the simulation swings by its own animation, a link on the mesh, and a command each

Roadmap M7, *doors that open* (`design/navigation.md`, *Doors*): the `door` component, the
swing in the simulation, the door as a way for a path, and `door.add`, `door.set`,
`door.remove`, `door.open`, `door.close`, `door.lock`, `door.unlock` and `door.inspect`.
Decisions:

- **The hinge is an animated angle, not a joint.** The simulation turns the panel a constant
  number of degrees a tick and writes its pose into the running world; the panel is a fixed
  collider that is moved, never remade, so a listed take-over and a whole one hash the same.
  Chosen over a `body` on a revolute `joint` with a motor because a rigid door is pushed open
  by whoever walks into it, needs a motor, a limit and a spring per door to close again, and a
  joint is made satisfied where its body stands: a door left open and taken over would be
  hinged there. Both are deterministic; this is the one a game master can command by state.
  An entity has a `door` or a `body` with joints, never both.
- **A component of its own, not an extension of `nav_link` or `interactable`.** A door is
  something an entity is: a panel that blocks and swings. The mesh link and the interaction
  follow from it: the tile places a `door` link through every door, `interact` within 2 m
  toggles it and the HUD prompt says `Open door`, `Close door` or `Locked`.
- **The document's pose is the closed pose.** `open` is data; where the panel stands while it
  plays is the simulation's, hashed under a mark of its own (`HASH_MARK_DOORS`). A world
  without doors hashes as before.
- **A door never closes on a character.** A closing panel stops at the first character its
  next turn would meet and `door.inspect` names it; `door.close` is refused while one stands
  in the sweep.
- **The planner opens what is not locked.** A path takes a door's link when the door is not
  locked, at 2 m of walking; whether a character holds the key is not the planner's to know
  yet (it is since *A door closes by itself* of the same date: for the character the way is
  for). A behaviour at the door asks, waits facing it until the swing is 70 % through, and
  walks on; a locked door on a route blocks the stretch with the reason.
- **A refused try is still an event.** `door.open` with a `who` on a locked door fails, naming
  the key, and the running world raises `door_locked_refused` anyway: a trigger waits for the
  try, not for the command's success (`Edit::raise_even_when_failed`).

### 2026-12-04: A tyre's force comes from its slip by the Magic Formula over a stored slip, and the library's grip is retired

Roadmap M4, vehicle dynamics step 2 (`design/vehicle-dynamics.md`, *Step 2* and *As built*;
`design/physics.md`, *Vehicles*): the lengthways and sideways forces from the slip ratio and
the slip angle, the load from the tyre's deflection. Decisions:

- **The Magic Formula, six numbers a direction, from the load.** Over a brush model: it is the
  literature's curve with published road-car coefficients, smooth and closed form, and with the
  peak and the slope as data times the load a tyre's grip scales with its size. Chosen over the
  library's grip (a cap of `friction_slip` on the contact's impulse), which made a tyre a spring
  along the axle and stopped a car at full lock within a second. The library's controller being
  retired already, the last of it went: the grip, the side friction stiffness, the roll
  influence, the halved forward impulse. `friction_slip` stays as data, unread, so that a world
  written before opens.
- **A stored slip, a spring over the relaxation length.** The slip ratio read from the rim's
  speed is `-1` for any braked wheel that stands still: a force read from it jumps in a tick,
  and a parked car never holds still to the bit. Each wheel keeps a slip that the slip velocity
  winds into a spring over the relaxation length (0.2 m sideways, 0.05 m lengthways) and the
  rolling relaxes, exact in closed form in the substep, damped by the slip velocity (10 kN·s/m,
  fading over the first metre a second), never wound past the adhesion limit. The oracles: a
  parked car bit-identical with its brakes on or off, on a hill within a micrometre in five
  seconds, a steady turn within 5 % of `m v` times its turning rate, a locked stop within 5 %
  of `v^2 m / (2 F)`.
- **A contact that moves under a tenth of a micrometre a second is still** (1e-7 m/s): at a
  standstill nothing relaxes the stored slip, and the round-off of a tick wound the tyres up
  until the state hash never settled.
- **Every wheel has grip, also one without tyre fields.** Its load is its spring's. An old
  world's car thus brakes by its tyres and gains its wheels' spin: 112 kg for four 35 kg wheels,
  a twentieth of the default car's mass. Four scenes with a car moved and were re-pinned natively
  and in wasm with that reason; every other hash stayed.
- **The defaults are a road tyre; the default brakes are too strong for their rear.** Full brake
  (10 kN) locks the rear wheels of the default car under the nose dive (about 1.6 kN on a rear
  tyre, 4.4 kN on a front one) and stops it a third longer than the closed form. The brakes are
  left as they are until the drivetrain (step 3) sizes a brake with an engine; see *Open*.
- **An order that drives stops once it is past its point, within reach of it.** The controller
  of `ai.drive` read the stop's curve from the distance alone, so a car that had rolled 0.9 m
  past its point was asked for 1.2 m/s again and drove off to turn round: the order's test of
  the engine (`seats.rs`) arrived by a hair on the library's grip and no more on tyres, whose
  wheels' spin makes a car a twentieth slower to speed up and to stop. Within the 2 m of the
  arrival a standstill is the arrival, so the curve reads no way left there; further back the
  car still turns round. A unit test of the controller says both (`drive.rs`). The window's
  test of the seat's view held the body's facing equal over a frame to a billionth of a
  degree, which a car that never turned by a hair made true; it now holds the body to the
  car's own turning over that frame, to a millionth.
- **Grip per surface is the world's `surfaces`, by the name of a material, with the engine's
  table for eight names.** Chosen over a block inside `materials` (which is a pack's
  ballistics, and would make a surface that stops no round carry a resistance to be named)
  and over a per-wheel field (a surface is where a wheel is, not what a vehicle is). A world's
  entry replaces the engine's whole; a material of neither keeps the whole of its grip, so
  every world without drives as it did and no hash moved. On a surface of the share `s` the
  tyre's whole curve is `s` times itself: the simplest statement, and the slip at which it
  slides stays, so the adhesion fence holds. Rain is read from `environment.rain` at the tick
  (`1 - 0.3 rain`), with no wetness that builds up or dries: that is state, and waits for a
  weather that keeps it. The rolling resistance is the mean over the wheels on the ground.
  No command edits the table, as none edits `materials`: a pack's `world.json` is where it
  lives (`gamecraft-project` writes and merges it by name).
- **Open after step 2:** the self-aligning moment (a steering that is itself a state), the
  limit circle and the handbrake turn as oracles (the latter wants a handbrake input), a
  wetness that builds up and dries, and why the hold at rest catches a car on a slope on most
  ticks but not all.

### 2026-12-04: The wheels are our own model stepped inside the tick, and the library's vehicle controller is retired

Roadmap M4, vehicle dynamics step 1 (`design/vehicle-dynamics.md`, *Step 1* and *As built*;
`design/physics.md`, *Vehicles*; `design/vehicle-dynamics-research.md`, *For step 1*): the
wheel model, the tyre fields, the substeps, the anti-roll bars, the fence and the rest. Decisions:

- **Our own wheel model, the body still the library's.** A module of `gamecraft-sim`
  (`vehicle_dynamics`) resolves, checks and steps the wheels with a copy of the chassis
  `wheel_substeps` times a tick (8, so 480 Hz) and hands the adapter one mean force and torque.
  Chosen over tuning the library's ray-cast controller: its impulse scheme rang above a
  stiffness of 2000 and a damping of 100, it has no wheel mass, no stop and no tyre, and step 2
  (slip) needs the wheel's own state. The library's controller, its `WheelTuning`, the gravity
  kick of the old adapter and the caps of 2000 and 100 are retired; the caps are 10 000 and
  500, and what bounds a spring is the fence.
- **An old file drives as it did.** A spring left out is `stiffness x` the body's mass, a damper
  `damping x` the body's mass each way. A wheel without tyre fields is a ray, without tyre
  spring and without wheel mass, its sag read from the ground each tick: today's closed forms
  hold and no file's text changes. Any of the tyre fields gives the wheel a tyre.
- **One cast per wheel per tick, a plane over the tick**, over a cast per substep: four casts
  for a car instead of 32, counted and reported (`casts`). An edge met mid-tick is seen up to a
  tick late; the cylinder and the tyre soften it. A second cast at the predicted end of the tick
  is the way out if a bump oracle ever depends on where in the tick the bump falls.
- **The landing.** The library's body and the copy are stepped under the same force; where
  they part, bounded to 1 cm and 0.01 rad, the difference is lent for that one step and taken
  off after. Chosen over applying the copy's pose: a collision or a command is never corrected
  away, and nothing else sees the lent velocity.
- **The tyre forces of today are carried through one function**, sized at the contact and
  applied towards the centre of mass with the library's roll influence, so the old oracles pass
  and step 2 replaces one function. Known and written down: they feed the roll of a vehicle
  without damping.
- **A change while playing keeps the wheels' state.** Any edit while playing makes the body
  again at rest where it stands; the springs' travel, their rates, the rim strikes and the roll
  wait for the vehicle made on the new body when it has as many wheels. Chosen over starting
  the springs at rest, which slammed a driven car 60 mm at 1.6 m/s when a tyre's pressure
  changed.
- **Still at rest.** What the wheels give never cancels gravity to the last bit, so a body
  stepped forever crept at under a nanometre a second and its state never held still. A vehicle
  on all its wheels, still before the step, after it and after what the step gave it, is put
  back where the step found it, to the bit. Chosen over letting the body sleep (asleep it takes
  nothing from its wheels: it would stand in the air when the ground under a wheel went) and
  over hashing rounded numbers (a limit cycle under the rounding would hide). A push, a touch,
  the engine and the brakes are thousands of times over the bounds; the first version of the
  hold put the engine's own impulse back to zero, which the engine's drive test caught.
- **A spring too strong for its steps is refused by name**, with the least mass or the least
  substeps that would do, at the command and at the adapter's fence. While playing it is a
  problem sentence and the body goes on without its wheels until it is set right: never a
  crash, never a ring.
- **Hashes.** The 18 checkpoints of `vehicles-straight-turn-stop` and the 19 of `vehicle-seats`
  moved on purpose: their cars are stepped by the wheel model and hold still at rest. Re-pinned
  natively and equal in wasm (45 scenarios, 1284 hashes). The new scene `vehicle-suspension-drop`
  pins 21. No hash of a world without a vehicle moved. On 2026-12-05 the branch came onto
  `integration/s57` with the slope oracle of `vehicle-rest`: the 30 checkpoints of
  `vehicle-slope` moved for the same reason (its car is the wheel model's now) and were
  re-pinned; its closed form is unchanged at 18.95 degrees, since the model keeps the
  controller's grip and the engine's force is the limit (`design/physics.md`, *A slope*).

### 2026-12-04: A passing round is heard going by, a step names its surface, `sound.audible` tells arrivals, and ambience follows weather and place

Roadmap M8, step 5 (`design/sound.md`, *The flyby*, *What sounds*, *Who hears*, *Ambience*).
Decisions:

- **The flyby is simulation state, hashed only where it was raised.** A round, sub- or
  supersonic, that passes within `flyby_m` of a listener (10 m by default, 0 to 1000, a field
  of the sound settings) is heard going by, once per round and listener, in the stretch of its
  flight where it is nearest: a `heard` kind of its own with `miss_m` and `speed_mps`. What is
  hashed is which rounds passed which listeners, only while such a round flies on, under a mark
  of its own; so a scenario where no round passes near a listener keeps its hashes (the
  `sound-crack` scenario's listener lies 5 m from the path and hears one from the crack's tick
  on: its hash moves there and only there). The host's ear's flyby is nobody's.
- **A flyby falls as a line of sources does**: 100 dB at 1 m from the path for the reference
  round, by calibre and speed as a crack's is, less 10 dB per tenfold of the miss distance,
  where a crack keeps the shock wave's 15. The window's default law for a `flyby` event follows
  the simulation's; a pack names another with `level_law`. Both figures are engineering ones
  until measured.
- **A step's surface is a name.** The `heard` event of a step carries `surface`, the material
  of what is under the foot: an entity's `material`, else the terrain's. The pack switches on
  it (`step.<surface>`), and falls back to its one `step` event; the engine names no surface
  where the world names no material. The surface comes from a ray of the simulation's own
  from above the feet to below them, not from the solver's contacts: it asks nothing of the
  physics adapter, and it finds a floor under a character at the rim of a ledge.
- **`sound.audible` lists arrivals.** Each entry says when it reaches the point (`arrive_tick`,
  `arrive_offset_s`, as a `heard` event's), a sound is kept until it has reached every ear that
  could notice it in the open (at most 30 seconds), and `at_tick` asks for a window of 60 ticks
  either side of a tick in the order of arrival. The answer without `at_tick` keeps its fields.
- **Ambience is the pack's and the listener's ears', not the world's.** A pack names its layers
  under `sounds.ambience` (files in a loop, `volume_db`, `bus`, `fade_s`, the weather each is
  heard in and the environments of the zones it is heard in); the host that opened the pack
  hands them to the session as it hands the pack's samples to a window's bank; the session
  keeps each layer's crossfade on the mixer's clock, as it keeps what music plays (2026-12-04);
  `audio.ambience.state` says per layer its share now and where it goes; the window plays each
  as a bed and follows that state every frame. No state hash moves and no journal holds it.
  `ui.state` is left as it was: it reports the player's volumes, not the mixer. The weather is
  the world's environment as it stands (`rain`, `wind_speed_mps`, `time_of_day_h`): none was
  invented, and a crossfade counts from the moment a change is first seen, which the window
  sees the frame it happens.

Why: the state hash is the oracle (rule 3), so what never happens in a play may not move its
hash, and a listener's ears are not the world (the mixer's decision); whatever the engine knows
an agent can ask for (rule 4): arrivals, shares; a world command acts on a running world (rule
6): `environment.set` moves the ambience at once; a mechanism is the engine's and the things
are a pack's (rule 16): the engine gives the rule, the pack its layers. Whether a headless
host (the control protocol, MCP) hands a pack's layers to the session too was left to the
developer; **closed 2026-12-05: it does.** `project.open` hands the layers of the project's
root pack and `file.open` those of the world file's pack to the session as it opens it, a
world without a pack hands none: the pack whose `pack.json` the window reads its bank from,
so `audio.ambience.state` answers the same headless as in the window, on the same clock. A
dependency's layers are not read, in a window no more than here: one pack's file is the
bank's. **Changed 2026-12-06:** the sounds of every pack in load order are the session's and
the bank's (the decision of that day, *The sounds of a project are layered as its models
are*).

### 2026-12-04: Text is by key in language files a pack layers, and the language, the text size, the colours and the motion are the player's settings

The orchestrator's decision (roadmap M10, *Localisation and accessibility*;
`design/locale.md`). A pack gives its words as `lang/<bcp47>.json`: a flat map from a key to
its text, with named placeholders and a plural form (a small subset of ICU MessageFormat, the
categories of CLDR); a later pack's key overrides an earlier one's, and the engine's own `en`
and `nl-BE` are the lowest layer. A key the language in use lacks falls back to the language
alone, then to `en`, then to the key itself, and is reported once. The engine's own words (the
HUD by feel, the menus, the inventory's refusals, the notices) are keys too, so the built-in
profile speaks every language the engine ships; wherever a pack's file or a command took a
literal, it takes `{"key", "args"}` (in a HUD profile an argument may be another binding's
value; in `message.show` the arguments are plain values, or an expression of a text in a
trigger). The language, the text size (0.75 to 2), the colour palette (the default, three for
colour blindness, a high-contrast one) and reduced motion are a person's own, as the controls'
bindings are: kept by the host beside them, never in the document, the state hash or the
journal, changed while the world runs by `ui.setting`, and the pause menu's rows are that
command. A widget's colour may name its role (friend, foe, warning, objective, health), which a
palette remaps; the colour-blind palettes leave the menus' chrome to the packs, the
high-contrast one replaces it too. The palettes keep 3:1 between friend and foe and between
warning and health under the colour-blindness each is made for (Machado, Oliveira and Fernandes
2009, `ATTRIBUTION.md`), and the tests check the numbers.

Why: the document is the source of truth and holds recipes, and what follows from it is derived
(rule 2): a player's language and size are not the world's and may never enter the hash (rule
3); whatever the engine knows, an agent can ask for, so `ui.state` and `hud.state` report the
language and the words by key (rule 4); a mechanism belongs in the engine and the things in
packs (rule 16): the engine gives the format, the fallback and the commands, a pack gives its
words. The ICU subset rather than the whole of MessageFormat: a plural and a named placeholder
are what a HUD, a menu and a notice need, and a file that uses more is refused, naming the key,
rather than half understood. Left to the developer: pack fonts for scripts egui's default font
lacks, and a right-to-left layout.

Added 2026-12-05, on merging the mixer (the entry below): **the player's volumes are a block
of the settings column too.** Their labels are the engine's keys (`menu.volume`,
`menu.volume.master`, `.music`, `.effects`, `.ui`), resolved by the engine in the language in
use, so the menu's words speak every language it ships; a click or a drag on a slider is
`audio.player.set`, as an agent would send it. The panel is 8 % in from each side and its
columns are 30, 40 and 30 %, for a slider needs a label, a track and a value side by side; the
settings column fits at every text size of the menu but 200 %, where each slider takes two
lines and the menu's `scroll` moves the column.

### 2026-12-04: The ground under the feet is data the host hands over, and the leg is solved onto it

Roadmap M6, *Feet on uneven ground* (`design/animation.md`, *Feet on uneven ground*). Decisions:

- **The renderer never queries the simulation.** A host hands over, per character, the height
  and the normal of the ground under where each foot stood in the picture before
  (`FootGround`), found with the engine's own queries (a ray down through the terrain and the
  solids, as `query.raycast` casts one): the window every frame, `gamecraft-cli`'s stills after
  a pose pass without drawing (`WorldRenderer::pose_picture`). So the renderer stays a drawer
  of data, a game can hand ground the queries do not know (a moving platform, a pack's own
  surface), and nothing of it is hashed: the correction is for the picture, like the pose.
- **Two bones, never a stretch.** The ankle goes to the ground, keeping the clip's own lift; the
  knee bends in the plane of the clip's leg (a straight leg bends forward); the pelvis comes
  down by the larger drop so that the lowest foot keeps its leg's length and the other knee
  folds; the foot turns to the normal by at most 30 degrees. The alternative, scaling a leg to
  reach, makes a body that walks over a slope look made of rubber; the drop makes it bob as a
  person does.
- **A swing foot follows the ground until the clip lifts it clear.** The correction fades out
  from 3 cm to 12 cm of the clip's own lift, so a walking foot keeps a clearance over the
  slope it crosses and a planted foot is on it within 1.5 cm; nothing in the air, nothing
  prone. Retargeted mocap may change those numbers; they are constants with a name.
- **One frame of lag in the window.** The ground is found under the feet of the picture before,
  not of a pose pass of the picture at hand: at 60 ticks a foot moves a few centimetres a
  frame and the correction changes smoothly, where a second skinning of every character per
  frame is the cost the stills pay because they are single pictures.

### 2026-12-04: Music is not simulation state; buses, ducks and tracks are data of the world

Roadmap M8, *Found by comparing with other engines*: every engine has a mixer and music. Decisions:

- **Buses are data of the world.** A world's `audio` lists buses (`name`, `parent`, `volume_db`,
  `muted`) beside the engine's five (`master`, `effects` for every simulated sound, `music`,
  `ui`, `voice`), so a document diffs and merges, a pack ships a bus and an agent can ask for
  every one (`audio.bus.list`). A bus's gain is its chain's up to `master`; a parent that does
  not exist, a loop and a chain deeper than 16 are errors naming the bus, as the world validates
  every other reference. Ducks (one bus down while another sounds) are data for the same reason.
- **Music is not simulation state.** A listener's ears are not the world: which track plays,
  how far it is and what crossfade runs move no state hash, are in no journal, are not undone,
  and `sim.stop` keeps them. A replay that ends on another hash is a bug, and a music command
  must never be one. The session keeps it beside its debug drawings, on the session's clock
  (simulation ticks while playing, the host's wall time otherwise). The consequence: `music.play`
  and `music.stop` run while playing only, from a trigger's `do`, a script or a game master
  (AGENTS.md rule 6), like `timer.start`; a trigger that fires every tick does not restart the
  track it plays.
- **Tracks are data**: `audio.music` lists them (`id`, `files` under `assets/` with their licence
  records, `loop`, `volume_db`, `bus`), so `music.play {track}` needs no path in a script and
  a pack ships its music as it ships its sounds. A track is decoded whole, however long: the
  ten-second cap is a sound sample's, not a track's.
- **Fades are the window's.** `audio.bus.set {fade_s}` writes the document at once (the
  command is one transaction, undoable) and the session remembers the fade from the level that
  sounded; `audio.bus.list` shows both. So an agent sets what it means and still sees what a
  player hears mid-fade.
- **Not built now** (`design/sound.md`, *What is left out*): a position within a track, a
  seamless join between files and streaming. (A player's own volume slider was left out here
  at first; it came in the same day as `audio.player.set` and the menu's sliders, above.)

### 2026-12-04: World cameras inherit the world's perspective field of view

A perspective camera uses its own `fov_deg` when supplied, then `view.fov_y_deg`,
then 70 degrees. A player's `--fov` or `?fov=` takes precedence for perspective
`first_person` and `third_person` cameras. Fixed, follow, top-down and orthographic
views keep the authored projection so a player's preference preserves the game's framing.
`view.render` uses the field of view supplied for the picture.

### 2026-12-04: A running checkpoint reconstructs simulation state from its journal

Save schema 1 stores the current world, the boundary tick and hash, the held inputs,
and the complete journal. Loading reconstructs the session and compares the boundary
before publishing it. Replaying restores solver contacts and generated state through
the same code as uninterrupted play and avoids making the solver's internal layout
part of the file format. Load cost grows with play time. See [Saving a running game](design/save.md).

### 2026-12-04: The world's field of view is a key of its view rule, and a player's own is a flag of one run

Found when `main`'s ten commits of 2026-11-21 and 22 were merged into the integration line: `main`
had a world's `fov_y_deg` and the player's `--fov` and `?fov=`; the integration line's window saw
70 degrees, a constant of its rig (`apps/gamecraft/src/rig.rs`), with nothing for a world that
wants another. Decisions:

- **It is a key of the view rule**, `view {fov_y_deg}` of the document (30 to 120, default 70,
  written only where it is not the default: read by `View::read`, checked by `World::validate`),
  `view.set {fov_y_deg}`, and shown by `view.set` and `world.inspect` only where a world sets it,
  as `hud_profiles` is. Chosen over a setting of the window alone (a game rule is the game's to
  set, as `start` and `crosshair` are: 2026-11-27, below) and over a field of the `camera`
  component (that is a camera an entity carries; the player's camera is the rig's).
- **It binds the window, not a picture**: `view.render` and the CLI's `render` take the field of
  view they are given, as with the rest of the rule. In the window it is what the aim and the
  focus narrow, in both views; the game master's free camera keeps its own.
- **A player's own field of view is a flag of one run**: `--fov DEG` natively and `?fov=DEG` in
  the browser, 30 to 120, over the world's at every start, like `--view`; a bad value is refused
  natively and told on the console in the browser, where the world's is then used.
- **No file and no state hash move** for a world that does not set it.

### 2026-12-04: A game's own assets may carry any licence; the engine's repository holds only free ones

- **The developer's rule**: GameCraft is the foundation and stays royalty-free. What people
  build with it is theirs, under any licence they choose; GameCraft itself carries no
  proprietary, purchased or royalty-bearing material, in its assets, its examples or its
  dependencies (`deny.toml` keeps the dependencies to permissive licences).
- **The loader** accepts a licence record with any SPDX id or `proprietary` in any pack. Every
  asset still needs its record (`assets/<path>.license.json`), and `asset.credits` lists it with
  its licence, author and source.
- **This repository** (the engine, its tests, `examples/`) holds only CC0, CC-BY and, for bitmap
  fonts, OFL. A test over the repository enforces it, no longer the loader.
- This closes the licence part of the open *A game's own assets*; streaming and attachment points
  stay open there.
### 2026-12-04: A lens magnifies through the tangent, is declared in its reticle, and is looked through; a key nobody reads is a note; `model check` follows a link

The orchestrator's decision for a game's four requests (*Fourteenth batch* of its engine
requests: sights in the first person, quiet extras, linked models), built 2026-12-04
(`design/held-weapon.md`, *Magnification* and *An aperture sight*; `design/attachments.md`, *A
key nobody reads is a note*).

- **The rule of the magnification is the tangent's.** The field aimed through a lens of
  magnification `m` is `2 atan(tan(half the aimed field) / m)`, so an object spans `m` times the
  pixels it spans in the same aimed view at 1x, whatever its distance; `m` is met along the
  aim's way (nothing at the hip), and the focus's `focus_zoom` narrows what is left, as it
  narrows the plain view. A lens that declares `field_of_view_deg` shows exactly that field on
  the sights. Why not the focus's share (`field x zoom`): a share is the same for every lens
  and says nothing of an object's pixels; a game asks for 4x and measures pixels. Why the
  tangent and not the angle (`field / m`): a lens magnifies angles by their tangents (an object
  of angular size `a` is seen at `atan(m tan a)`), so `field / m` would be 5 % off at 4x over
  60 degrees. 
- **The telescope is declared in the reticle** (`extras.gamecraft.reticle`: `magnification`,
  `field_of_view_deg`, `reticle_image`, `eyepiece_diameter_m`, `eye_relief_m`), not in the
  hold: the hold is the weapon's, a lens is the optic's, a weapon carries whatever optic is
  mounted on it, and the reader of the reticle already refuses a broken field there. A broken
  field is a warning naming it and the field is left out (not the default), so a typo never
  turns a red dot into a 4x scope; a lens with nothing usable declared is no telescope.
- **Looking through it:** while the eye is on the sight line of a telescopic lens (a reticle
  image or an eyepiece declared) the optic's own model is not drawn (the eye would be inside
  its eyepiece); the reticle image is drawn in the first focal plane, its height the lens's
  true field against the picture's, and outside the disc of the eyepiece the picture is black,
  not blurred: a blur costs a pass over the whole picture and shows nothing the black does not.
  The HUD and a held view stay on top.
- **The eye relief is the weapon's, per weapon**, in its hold (`eye_relief_m`, default 0.2 as
  before); an optic may declare its own in its reticle. A lens-less sight at a relief of 0.10 m
  or less (a weld) is looked through: the near plane of the view goes past the rear sight, to
  the relief and 2 cm, so the rear sight is drawn around the view, not over it. A per-node
  `hides` would have needed the model to say which node is the rear sight; the near plane is
  what the declared relief already means.
- **A key nobody reads is a note.** The other keys of a socket node's `extras.gamecraft` are
  the pack's own (the hand a socket is for, where its numbers came from): `model check` says
  once, under the node, that the engine does not read them, and nothing else does (no picture,
  no window, no `asset.list` warning). A misspelling of `hides` or `covers` within one letter
  still warns, with the nearest name: a pack that writes `hide` meant `hides`.
- **`model check` follows a link inside the read root**: a pack's `assets` may be a link to a
  folder elsewhere, and the game reads through it, so the check does too; the link's own place
  must be inside the root, and `..`, an absolute path outside it and a folder outside it are
  refused as before. A link is no licence to write: writes still go through the root check.
### 2026-12-04: Event scripts share a tick budget and emit command transactions

A script runs with a 10 000-operation cap and shares 40 000 operations with the other scripts
in its tick. The two limits keep both an individual loop and a chain of responding scripts
from consuming the whole tick. A single tick event is emitted after the other events when
at least one periodic script is due. Earlier triggers keep their order and the matching
scripts follow in id order for each event.

The world stores the source and event pattern. Each invocation queues commands against a
read-only view of the world. The session applies that queue as a transaction and re-derives
it on replay from the journal's initiating command. Project `world.json` files carry the
list through the existing field merge rules. Importing separate script files remains open.

### 2026-12-03: The HUD and the inventory screen are drawn with egui

The developer's decision: the heads-up display and the inventory screen are drawn with
[egui](https://github.com/emilk/egui) (MIT or Apache-2.0), not with a UI toolkit of our own.
egui 0.38 with egui-wgpu 0.38 draws on wgpu 30 and egui-winit 0.38 reads winit 0.30, the
versions the engine already uses, natively and on WebGPU. The engine keeps everything that is
data and state: the profile files, the bindings, `hud.*`, `ui.*` and `inventory.*` are headless
and know nothing of egui; only the drawing uses it. egui builds and paints in `gamecraft-render`
(which already owns wgpu), so `view.render`'s `hud` and `ui` draw the same picture headless as
the window does, and `egui-winit` turns input into egui's only in the window
(`apps/gamecraft`). Text goes through egui's font system (its default font, a pack's fonts
later), so every glyph a pack writes is drawn; the full-frame screen effects stay passes of the
renderer. Why: a HUD and an inventory screen need text, layout, images, drag and drop and
keyboard focus, which egui has and a toolkit of our own would take long to reach; the contract
with the game (profiles, bindings, commands) does not change with it.

### 2026-12-03: egui's bundled fonts may come under the font licences

egui draws its text with the fonts its crate `epaint_default_fonts` bundles (Hack, Ubuntu
Light, Noto Emoji and an emoji icon font), under the SIL Open Font Licence 1.1 and the Ubuntu
Font Licence 1.0. `deny.toml` allows those two licences for that one crate only. They are
permissive font licences that allow fonts to be bundled with software, and the fonts come with
a dependency; nothing is committed to this repository. Fonts and assets committed here stay CC0
or CC-BY (AGENTS.md rule 15). A pack's own font, when packs can name one for the HUD and the
screen, takes their place in that pack's interface. Why: the HUD needs text now, and switching
egui's fonts off would mean shipping a CC0 or CC-BY font that covers the same glyphs, which we
do not have yet.

### 2026-12-03: The engine's mannequin is made by a Blender script on the base body's joints; the base body stays for now

The orchestrator's decision, in the split of 2026-12-01. `tools/characters/mannequin.py`
(headless Blender 5.2 LTS) makes `examples/characters/mannequin.glb`: a neutral, smooth
mannequin that looks clothed, in the shirt-and-trousers shapes the engine's gear is designed
against, on the canonical skeleton. Decided:

- **Its joints are the base body's.** The 74 rest places the generated body had are now data,
  `rest` in `tools/characters/canonical-humanoid.json`, and the script builds on them, so every
  socket rule, every stance clip and every piece of gear modelled against the base body keeps
  its place. A test prints the deviation (0 m) and refuses it above a centimetre.
- **Its clips are the base body's maths.** The stance poses and the procedural gaits come from
  `base_body.py`'s pure-numpy `Rig`, `stance_clips` and `locomotion_clips`, on the mannequin's
  own soles, and the same gates measure them on the mannequin's mesh. So the clips keep their
  names, their key counts and their declared speeds, and no test's threshold moved (the crouch
  walk folds the trailing knee to 4 cm over the ground: the knee's ball is 5.2 cm wide for it).
- **Blender makes the model; the script writes the conventions.** Blender's glTF exporter
  samples armature animation at whole frames, orders joints by bone name and writes bones
  under Blender's axes. The script exports the still model (bones 1 cm long, straight up, no
  roll: identity rest rotations) and then names the joints, checks every one against the table,
  writes the inverse bind matrices, hangs the sockets under their joints, orders the nodes as
  the base body's file did (joints, sockets, meshes) and writes the clips as the base body's
  writer does. The file is the same bytes on every run.
- **The tests read the mannequin.** `base_body.rs`, the `skinned_*` tests (`skinned_parse.rs`
  and the picture tests beside it) and `frame_bench.rs` point at
  `mannequin.glb`; a test makes the file again and compares the bytes, but only where
  `GAMECRAFT_BLENDER` names a Blender (the build server's), never in CI.
- **The base body stays, for now.** `base-body.glb` and `base_body.py` remain in the repository
  as the record of where the joints came from and for the comparison test; the mannequin's
  script imports the gait maths from `base_body.py` without Anny (it is imported lazily). What
  the base body had and the mannequin lacks: a face, bare hands, UVs. Those come with textures
  and other bodies, not by going back.

### 2026-12-03: OFL records for pack bitmap fonts

A bitmap font derived from an OFL font retains the font licence. Packs can record
`OFL-1.1` for bitmap atlases used by `BitmapFont.image` in held views and map sheets.
The pack checker sees glTF resource URIs, and the project loader sees the effective
map and world references after resolving pack layers, so each checks the references it
can resolve. GameCraft's own committed assets follow AGENTS.md rule 15.

### 2026-12-02: A map grid may have its own similarity frame

Two corresponding world and grid points define a grid's rotation, uniform scale and offset;
the axis-aligned origin remains the alternative. A projected grid is locally conformal, so a
similarity suffices without the shear and independent axis scales of a full affine transform.
The scale is limited to 0.9 through 1.1 because both frames are in metres.

### 2026-12-02: A lamp is metered by what it lights, and a spot's strength is candela along its beam or lumens in its cone

The first game asked for lamps that read right on a moonless night: a weapon light of 60 to
80 lumens in a tight spot that lights a doorway 10 m away at about street-light brightness,
a hand torch of the same class, and a lantern of 60 cd with a warm pool of three to four
metres' radius, black beyond. Measured first (`crates/gamecraft-render/tests/lamp_metering.rs`,
still of flat ground on the moonless night of 12 November 2004), two faults were found and
both are undone here. Everything is in `gamecraft-render/src/light.rs` (the maths without a
GPU) and `gamecraft-world` (`Light`); `design/clock.md`, *The night*, and
`design/controls.md`, *The flashlight*, say it in the guide's words.

- **A spot's `intensity_cd` is its candela along the middle of its beam; `lumens` is its flux
  inside the cone.** Until now the renderer handed VisionCraft `intensity_cd x 4 pi` as the
  flux of every light, and VisionCraft spreads a spot's flux over its cone's solid angle: a
  spot drew `4 pi / Omega` times too bright (1053 times in a cone of 10 degrees, 1755 in one of
  8), and the 65 lm weapon light was clipped white (254.6/255) with the exposure stopped down
  to EV -0.95 for it. A light now gives its strength one way, `intensity_cd` or `lumens`, never
  both (refused, naming the field), and a spot's candela are its flux over
  `gamecraft_world::cone_solid_angle`, the renderer's own angle (inner half the outer, the edge
  squared: 0.012 sr for 10 degrees, so 65 lm is 5400 cd; 0.0077 sr for 8, 8500 cd). Chosen over
  a field for a spot's flux only because flux is how lamps are sold (lumens) and candela how
  beams are aimed (throw): both are one number a person knows. A document that does not use
  `lumens` is written as it was.
- **A lamp is metered by the ground the eye reads, not by the lamp.** The meter was a grey card
  facing the lamp 2 m from the eye: a lantern in the hand (60 cd, 0.8 m away) read 15 lux and
  EV 2.6, and its pool was two metres wide with the picture black around it (a still of the
  valley: 0.99/255 mean). A point light is now read on the ground two paces from it
  (`LAMP_METER_NEAR_M`): a ground of 12 % (`LAMP_METER_GROUND_ALBEDO`) at its grazing angle to
  a lamp a metre up (`LAMP_METER_GRASS_COS`, 0.447), 4.5 lux for that lantern, **EV 0.8**. A
  spot is read on what its beam lights 10 m along it (`SPOT_METER_M`), a surface of 30 %
  (`SPOT_METER_ALBEDO`) facing it: the weapon light's 8500 cd are 141 lux there, **EV 5.8**, so
  its hot spot is about mid grey; a spot is read where its beam lands, which for one carried is
  as far ahead of the eye, and for one standing further off by the eye's distance to that
  place. Chosen over metering at the eye (1/d², which makes a carried lantern black out the
  world) and over a fixed allowance because the eye's pupil follows the ground it looks at,
  and a lantern's ground is seen at a grazing angle. The 12 % and 0.447 are estimates.
- **Measured after**, the same stills: the weapon light and the torch, 65 lm in an 8 degree
  cone on a wall 10 m away: EV 5.8, the hot spot 127.6/255 and 1.10 m across at half its peak
  (was 254.6 and 1.35 m, clipped). The lantern, 60 cd a metre over the ground: EV 0.84 (was
  2.58), the pool within 3 m 118.6/255 (was 67.9), the ground by ring of distance 171, 113, 61,
  27, 8, 1.5 and 0.2 (was 114, 59, 21, 4, 0.7, 0.2 and 0: a pool of three metres' radius, now
  four), the figure 2 m from it 204/255 on its lit side (was 152), the ground beyond 5 m black
  in every pixel. The flashlight's plate (`tests/flashlight.rs`, 400 cd in 40 degrees on a wall
  6 m away) reads its patch at 0.60, where it was 0.77 with the eye stopped down to EV 5.6 for
  it; the eye still stops down three stops (the sky 0.044 against 0.357).
- **What does not move:** the sun's, moon's and starlit rows, `lamp_ev` (where lamps shine the
  dusk and the night stay 0.8 to 2 EV darker for their pools), a world's own `exposure`, the
  night stills of the valley without lamps, and the file text and hash of every world that
  does not say `lumens`.
- Open: the bloom of a bright pool at night (none measured on these stills: VisionCraft's
  bloom of 0.025 left the ground beyond the pool at 0), and the window's adaptation curve,
  an estimate still.

### 2026-12-03: Map vectors use world metres and labels stay constant on screen

A sheet can combine mipmapped raster imagery with areas, lines, labels and symbols drawn at
screen resolution. World coordinates keep features aligned with the grid, tools and notes
across scans and zoom levels. Labels keep a fixed screen size, using integer multiples of
bitmap glyphs for legibility. The body boundary clips the grid clear of sheet margins and
legends. Sheets can specify maximum scale in screen pixels per world metre, so the closest
view is independent of the raster's source resolution.

### 2026-12-03: Large map sheets use a rectangular tile mosaic

A sheet can refer to multiple textures so it can exceed the 8192-pixel limit of one texture.
The calibration and tools retain a single whole-sheet pixel space. Cap the mosaic at 256 tiles
and 512 MiB of nominal RGBA8 pixels because the sprite cache can load all of them on first draw.

### 2026-12-02: The map screen: a pack's sheet with its own grid in world metres, no georeference, and nothing says where the player is

A paper map is a sheet of the pack (`pack.json`'s `maps`: an image, a similarity transform
from world metres to image pixels, and a grid of `square_m` squares from an `origin_m` with 4,
6, 8 or 10 figures), not a georeferenced product: no datum, no UTM zone, no real-place name,
nothing a game would have to be true to the earth for. The grid reference counts squares at
the figures' resolution and wraps every 100 km; up the image is the world's north unless the
sheet's two points turn it.

**Why.** A game world is its own place; a georeference would either be a lie or a commitment
to real data in every pack. The transform is all a renderer and a grid need, and it is data
that diffs.

**Nothing says where the player is**: no own-position marker on the sheet, in the window or in
a picture, ever. The player reads the grid like a soldier does, from the terrain and the
compass; an agent that wants a position asks `sim.state`. The notes (lines, markers) are the
player's private state outside the project, never hashed.

**The keys.** `map` is M (and the pad's east button), the Arma key for it; `mute` moved to
Ctrl+M (a binding with its modifier wins over the plain key). `map_tool` is Tab, `map_erase`
is Delete, Esc closes what is open, the typing of a marker first.

**Where things live.** The sheets in the manifest (layered by name, as assets are), the images
inside `assets/` (handed to the renderer like a model's files), the notes in the config folder
(`gamecraft/maps/<project>--<sheet>.json`) or the page's local storage. Readouts only in a
carried item's bitmap font: the window draws no text of its own (M10's text is not built). The
layout is `gamecraft-render`'s, GPU-free, so the window and `view.render` give the same pixels
for the same frame.

### 2026-12-01: The night of a world is drawn: the moon and the stars of its clock, a dark night, an exposure that follows the light and adapts like an eye, and the near plane through the eyes at 1 cm

A game asked for a real night (the first prototype, a valley at night; a night battle in a real
place): the moon and the stars of the date, a moonless night that is black, and moonlight one
can see by. VisionCraft v0.2.4 has the knobs (`set_moon`, `set_stars`, `set_ambient_floor`;
checked present at the tag `3976346`); its exposure is manual, so the policy is GameCraft's.
Everything here is in `gamecraft-render/src/light.rs`, the maths without a GPU, and
`design/clock.md` (*The night*) says it in the guide's words. **ESTIMATES** are marked.

- **The moon is `environment.moon()`'s**: direction, lit fraction and waxing, and a light on the
  ground of `moon_lux`: VisionCraft's `sky::moon_illuminance` for the lit fraction (0.27 lux
  for a full moon at the zenith, an eleventh at the quarter, 7e-5 at the new moon) through the
  air of the moon's elevation relative to the zenith (`sky::Sun::from_angles`: Kasten & Young's
  air mass and the optical depths of a clear day; 0.84 of the zenith at 30 degrees, 0.46 at
  10, 0.056 at 2). `None` below the horizon. Chosen over VisionCraft's `Moon::sunlight()`
  (the colour and a dimming of its own) so that one air-mass model serves the sun and the moon
  and the zenith is `moon_illuminance` to the bit. A world without a date has the nominal moon
  it reports, drawn where it stands, as its sun is.
- **The stars turn with the local sidereal time** where the world's clock runs: the field's
  pole star on the celestial pole (over north, raised by the latitude: `[0, sin φ, -cos φ]` in
  world axes), the field turned about it by the sidereal angle,
  `Quat::from_rotation_y(θ) * Quat::from_rotation_arc(pole, +Y)` for VisionCraft's "a world
  direction d shows the field's star at rotation * d"; the sign is pinned by a test (an
  equatorial star culminates at sidereal time 0, is at the west horizon at 90 degrees and at
  the east horizon at 270). Brightness is a smooth step from none at the end of civil twilight
  (the sun 6 degrees down) to all at the end of astronomical twilight (18 degrees down). A
  world without a clock keeps the field as it was always drawn: fixed and whole (the day sky
  and the exposure hide it), so no plate of such a world moves for the stars. The field is
  procedural: the motion is right, the constellations are not real.
- **`environment.dark_night`** (`true`, `false`, or absent): a dark night has no floor of
  night-sky light under it (`set_ambient_floor(0)`; the floor was 0.057 lux, a quarter of a
  full moon), so with the moon down and no lamp the night is black but for the stars. Absent
  follows the clock: on where it runs (`clock_runs`: a date, or a time scale other than 1),
  off in a world without one, whose night keeps the faint light of the sky it always had. An
  `Option<bool>`, written only when set, so no world's file text or hash moves (`cargo xtask
  wasm-hash`: 21 scenarios, 537 hashes, unmoved); `environment.set {dark_night}` sets it and
  `null` takes the world's word back. Chosen over "dark in every world" because a world
  without a clock is the world of before, whose look stays; chosen over a switch in the
  renderer because the night is world data (rule 2), reported with the rest.
- **The exposure follows the light of the scene** (`light::scene_ev`), calibrated to the numbers
  VisionCraft measured for its renderer and **estimated** elsewhere:
  - by day and in twilight the sun's curve, as before; the night of a world that is not dark
    keeps it too, the sky's floor under it, the moon or not (its light is simply added);
  - in a dark night the rows of the night take over where the sun's curve falls through them,
    about 10 degrees under the horizon: the **full moon EV -3** (its ground 54/255 of the
    display), a **quarter moon -4** (7/255), a stop of exposure per 3.5 stops of the moon's
    light (0.29 per stop: **an estimate**, chosen to hit these two), and no darker than -4 for
    a thinner crescent (below EV -4 the stars of the field grow into a grey veil, VisionCraft:
    below -5); a low moon is darker, its light being that of its elevation;
  - with the moon down, the **starlit sky EV -2.5**: black but for the stars, which show as
    points from there;
  - **a lamp's light at the eye** is metered as it is, wherever it is more than the row: each
    light's candela over the square of its distance within its range, EV `log2(E / 2.5)`, so
    a lamp of 100 cd three metres away is EV 2 (lamps carry a night at 1 to 3); a lantern in
    the hand is counted from two metres, the ground ahead of it (never nearer: at 0.8 m a
    60 cd lantern would be 94 lux, EV 5.3, and black out everything but its own pool); never
    more than noon. The renderer's lamps are physical, so no correction: a calibration probe
    (a 100 cd lamp 2.95 m over a box of albedo 0.5, read at EV 0, 2 and -2 on the software
    adapter, through the renderer's AgX and the natural grade inverted) gave 1.96 cd/m² at each
    of the three against `E x albedo / π` = 1.83, a tenth of a stop; its unlit box at EV -2.5
    read 0.08 lux against the night sky's 0.058 (the night vision's lift of blue). A lantern of 8 m range therefore lights a pace or two of
    ground and the night beyond it is black, as its still shows. A lamp far away changes
    nothing, and where lamps shine the dusk and the night stay darker for their pools, as
    before (`lamp_ev`: 2 EV in the blue hour, 0.8 at night).
  - The world's `exposure` in stops is on top; a picture's own replaces it.
  Chosen over metering the moon as a 0.27 lux sun with the night floor under it (a full moon
  would be EV -0.5, its ground mid grey: not what VisionCraft's renders show readable), and
  over an auto-exposure in VisionCraft (rule 13 keeps the renderer's exposure manual; what a
  game shows is the game's).
- **Like an eye**: the window's exposure approaches its target on the picture's clock, half the
  way into the dark in 3 s and into the light in a quarter of a second (**estimates**: a real
  eye takes minutes, which a game does not wait for). A picture (a still) takes its target at
  once and leaves the window's adaptation alone.
- **The near plane through the eyes is 1 cm, and such a view has no far plane**: the entry of
  2026-11-30 below is done. `NEAR_EYE_M` 0.01 and `Mat4::perspective_infinite_rh` for a view
  through the eyes (VisionCraft's recommendation once the near plane is under 5 cm); every
  other camera keeps its finite planes and its picture bit for bit. GameCraft reads no depth
  buffer back: the six `copy_texture_to_buffer` of the tree (the render tests `gpu.rs` and
  `reticle.rs`, the window's `offscreen`, `far_levels` and `gm_pictures`, and its own picture)
  copy colour targets, and `Depth32Float` is named in comments only; the host's own matrix
  serves picking, raycasts and culling (`culling::outside` handles the infinite projection, as
  a test says). The far world's depth tests hold with it (`tests/depth.rs`): the reversed
  buffer resolves `2^-24 x distance` at any near plane. The figure the pin entry corrected,
  2.4 cm at 400 m, is 0.024 mm by that rule; `projection::depth_resolution` measures 0.029 mm
  through the eyes at 400 m (the step of an f32 at depth 0.01 / 400, between 2^-24 and 2^-23 of
  the distance). The picture of a rifle at a cheek weld is no longer ignored and shows the
  receiver's rear face, 6 cm from the eye. The shadow cascades of a first-person view start at
  1 cm instead of 10 (their splits move by about a metre: the first-person plates move at their
  edges and in their shadows). **Open:** the lift of the decals, still sized for the standard
  buffer (`decals.rs`: `2^-24 x distance² / 0.05`, twenty times the reversed buffer's quantum
  at a metre and more beyond, so more than enough until it shrinks).
- **Checked** in stills of the valley of the first prototype, at the place of its file and
  midnight: the full moon of 28 October 2004 (99.99 % lit, high in the south) and the moonless
  night of 12 November 2004 (`crates/gamecraft-render/tests/night.rs`, by its numbers: the
  mean luminance and the share of near-black pixels of each still, and the moon's disc where
  its direction projects).

### 2026-12-01: VisionCraft stays the renderer

The developer's decision, asked after models moved to Blender: VisionCraft stays the engine's
renderer. It is the same family's project and close to complete. The move to Blender changes
how models are made, not how they are drawn: the engine uses only `visioncraft-render` and
`visioncraft-flora`, behind `gamecraft-render`, and reads glTF whatever made it. When the
engine needs something of the renderer, it is built in VisionCraft as a change of its own,
reviewed and released there, and then pinned here, rather than waited for or forked.

### 2026-12-01: Complex models are made in Blender, simple ones in 3DCraft

The developer's decision. Every model the engine ships or uses as an example follows one split:

- **Blender** (headless `bpy` scripts, versioned in the repository, exported as glTF binary)
  for everything that is not simple: the canonical mannequin and other characters, example
  weapons, gear, and organic or rounded shapes.
- **3DCraft** for the simple objects it does well: boxes and blocks, stairs, walls, simple
  props, and parametric building parts (exported as OBJ and converted, as before).

Why: a game that uses the engine made the same split for its weapons, characters and gear.
When the engine's own mannequin and an example weapon come out of Blender, the engine's tests
read exactly the kind of file such games deliver (skins on the canonical skeleton, separable
parts by node name, named clips), so the roadmap's glTF items (M6, *Open: models made in a
general 3D tool*) are proven on the engine's own files first. The engine itself stays
tool-neutral: it reads glTF, whatever made it. A model is never hand-edited after export; its
script is the source, and a change is a change to the script.

### 2026-12-01: One button, a click and a hold: the aim toggles on the release of a click, a hold focuses, and the focus's numbers are the pack's

A play test asked for the aim button to do two things: a click toggles the aim, holding the
button zooms the view a little and steadies the weapon (*focus*). What was built:
`design/controls.md`, *A click and a hold on one button*; `design/held-weapon.md`, *Focus*.

- **Two triggers on one input, not a state machine in the window.** A new `click` trigger
  (a press let go within the hold's time flips the action on its **release**) beside the
  existing `hold`, bound to two actions: `aim` on a click, a new window action `focus` on a
  hold, both on the right mouse button. Chosen over one action with a click-or-hold level of
  its own: the resolver stays a thing of bindings and triggers that a file can rebind (a pack
  may put the focus on a bumper, or the aim on a plain press), and the record's `aiming` is
  simply the action's level, which is the toggled state. The pad's left trigger stays a plain
  press: it aims while it is held, as before.
- **The aim toggles on the release, never on the press.** On the press a click cannot be told
  from a hold yet; toggling there would aim and un-aim within one long press. On the release
  the press is known to have been a click. The cost is that aiming starts when the button comes
  up, 100 to 200 ms after the press began, which the play test did not notice.
- **One threshold for both: `hold_ms`, 200 ms, data in the controls file.** The click's window
  is the hold's time, so every press is exactly one of the two. It is the first setting of a
  controls file beside its bindings (`"hold_ms": 200`), layered like an action, because a
  game that wants a twitchier aim click must be able to say so; `input.actions` reports it, no
  command changes it yet (the controls menu, M10). A `click` of one action beside a `hold` of
  another is not a conflict: a press never acts on both.
- **The focus is the picture's alone, and its numbers are declared where the picture's numbers
  are.** The field of view while focused and the steadiness of the weapon are read from the
  model files, not from the world document: a weapon's `hold` declares `focus_zoom` and
  `focus_steady` (at the hip, and through its own iron sights), and an optic's `reticle`
  declares them for the sight picture through it. Chosen over fields on the `launcher`: the
  simulation never hears of the focus (no field of `sim.input`, no hash, the wasm hash did not
  move), an optic is a model of the pack that any weapon can mount (per sight, not per
  weapon), and this is where the hold, the eye relief and the lens already are. A value out of
  range or not a number is refused and the default used, with a warning naming the field.
- **`focus_zoom` defaults to 0.67, an estimate.** 0.67 of the field of view is a zoom of 1.5
  times: enough to see the difference, not a scope. The number is an estimate to be matched by
  a play test and is stated as such in the docs; a red dot the game decides should not zoom
  declares 1.0. `focus_steady` defaults to 1 (no change) and is the hook for a stamina limit
  later; there is no stamina now. The final field of view is the base times the aim's share
  (`AIM_FOV_SHARE`, as before) times the focus's, both eased on the window's clock.
- **What a tap or a long press asked of the stance stands.** The same play test found that
  holding the crouch key past the long press's time asked prone and the character sprang back
  to the crouch one tick later: the window compared the stance's buttons with those of the tick
  before, and the long press's one-tick pulse counted as a button that was let go. The window
  now takes those buttons as the tick has left them, so a tap or a pulse that is over is no
  change. The long press itself was already a hold-once trigger; no resolver rule moved.
- **The modifier keys are taken from the platform's word too.** In the same play test (KDE
  Plasma, native window) neither a held Alt nor a double tap did anything for free look, while
  the resolver handles a lone Alt in its tests: the key's own event is what did not arrive.
  The window now presses a modifier the controls do not see held when the platform says it is
  held (winit's `ModifiersChanged`, by the left key, as the event does not say which), and
  lets one go when the platform says it is not; with both events the second is no new press
  (`apps/gamecraft/src/keys.rs`). Whether the desktop, its input method or the compositor kept
  the key could not be told without the desktop: the fix makes the window not depend on it.

### 2026-12-01: VisionCraft v0.2.4 is pinned: a reversed-Z depth buffer, occlusion by the material, a real night's knobs and a still's skinned pipelines

Both `visioncraft-*` entries of the root `Cargo.toml` move from `v0.2.2` to `v0.2.4` (a light tag
on `3976346`; `v0.2.3` in between). **What broke:** nothing. `Material` gained `orm_ao` and
`occlusion_strength`, and the ten `Material { .. }` literals of `gamecraft-render` already spread
`Default`, whose values (the red channel read, strength 1) are the shading of v0.2.2
(`orm.r x ao_map`, as VisionCraft's own test says); with the tag and the lock alone the whole
workspace checks with every target. Besides the two crates the lock moved five lines, Windows-only
`windows-sys` edges (errno, rustix, tempfile and winapi-util to 0.52.0, nu-ansi-term to 0.59.0): a
relabel by `cargo update`, as at the earlier moves, not a bump (533 packages before and after).
What each change of VisionCraft is, and how it was followed:

- **v17, reversed-Z.** GameCraft reads no depth buffer back: the six `copy_texture_to_buffer` of
  its code (the readbacks of the render tests `gpu.rs` and `reticle.rs`, of the window's
  `offscreen`, `far_levels` and `gm_pictures`, and the window's own picture in `app.rs`) copy
  colour targets, and `Depth32Float` is named only in comments. The host still passes a standard
  projection to `set_camera`, so picking, raycasts and culling do not change. What the engine
  computes *about* the buffer is written for the standard one and stays, which is now more than
  needed: the near planes of `camera.rs` (10 cm through the eyes), the decal lift (`decals.rs`:
  the quanta of a standard buffer at 5 cm of near plane) and the formula's tests of
  `src/tests.rs`. They are what the entry of 2026-11-30 lists as the changes *then*: unblocked
  now, a task of their own, and the picture of a rifle at a cheek weld stays ignored with its
  reason until it. (The table of that entry said 2.4 cm at 400 m for a reversed buffer; it is
  0.024 mm: 400 m x 2^-24; `projection::depth_resolution` measures 0.029 mm there.) Both are
  done the same day: the entry *The night of a world is drawn*.
- **v22, glTF occlusion.** The fix is in VisionCraft's own loader (`apps/visioncraft`,
  `material_of`), which GameCraft does not use; its renderer gained the two knobs. GameCraft's
  parser already does what the fix asks of the red channel of a metallic-roughness map
  (`model::orm_from_metal_rough`: 1 unless the occlusion image is that image) and reads
  `normalTexture.scale`. It does not read `occlusionTexture.strength` (drawn as 1, as before):
  the one piece to follow, with a test; it moves the pixels of models whose file sets it under 1,
  so not in the pin.
- **v21, a real night.** Three opt-in settings (`set_moon`, `set_ambient_floor`, `set_stars`);
  the defaults change no pixel. Not used here: a task of its own.
- **v23, imported objects in headless pictures.** VisionCraft's automation and CLI draw their
  own imported objects in a still; GameCraft's `view.render` reads its models through its host
  and never goes there. Nothing to do.
- **v24, a still's skinned pipelines.** A still or a photo with a skinned item now draws with
  skinned pipelines of the picture's own quality, so the workaround of the skinning's entry
  (*A picture takes the live quality's place for a picture*) is removed: `WorldRenderer::render`
  no longer sets the picture's quality for the picture and the live one back after it, which
  cost two pipeline sets a picture with a skinned character. Proven both ways with the test
  that needs it, `the_base_body_draws_as_its_rigid_twin_in_its_bind_pose` (four stills of the
  highest quality over a live view of another sample count, two with a skinned item): with the
  swap gone at v0.2.2 the first still fails ("Render pipeline targets are incompatible with
  render pass: Incompatible sample count"), at v0.2.4 it passes, and the `skinned` suite with
  it.

**Checked:** the 134 pictures the suites write (79 through `GAMECRAFT_OUT_DIR`, 55 in `out/`),
the same tree before (at v0.2.2) and after the pin: 17 byte-identical, 117 moved, none gone or
new. Of the 117, 98 differ by one to six levels on up to 5.3 % of their pixels (edges, the
dithered sky, shadows: the reversed buffer and its pixel rays; 5.3 % is the depth plate of
2 km, 49 125 of its 921 600 pixels, by at most 6 levels); 19 have 1 to 237 pixels that change
by more, at the edges where a face meets another face or the ground (the cube of
`render-model-shown.png`: 209 pixels, the largest delta 100; `skirmish-fight.png`: 237, 35;
`render-walker.png`: 178, 75). The cube's plate shows what it is: in the lowest rows of its lit
face the ground's colour (118, 134, 80) now shows where before the face's grey (185, 184, 180)
did, the ground beside the cube being (118, 134, 79): the plane's depth against a face standing
on it resolves differently under the reversed buffer. Small, at contact lines only, and
VisionCraft's to judge (its decision of v17 says faces that coincide resolve in the other order,
so its pictures are checked again). No plate shows a model whose ORM map changed shading, as
expected above. The simulation did not move: `cargo xtask wasm-hash` finds 21 scenarios, 537
hashes, natively and in wasm bit-identical, and the native report before and after the pin is
the same. Every suite passes on the pinned tree without the swap: the render crate's 31
binaries 306 passed (the `skinned` suite 17), the window's 139, the CLI's 80, the crates that do
not draw 1783.

### 2026-12-01: A small-calibre round breaks up in a body by a probability ramp, and its fragments stay in the body

The first game's body model wants the biggest difference between a 5.56 hit at 50 m and at 400
m: fast enough, the round yaws after some 12 cm of tissue and breaks at its cannelure, and its
base spreads; slower, it goes through as one piece. What was built: `design/ballistics.md`,
*Bodies*.

- **A `fragmentation` block on the launcher, seven numbers, and nothing without it.** The
  speeds between which the chance rises, the depth of tissue before the break, how many
  fragments, the point's share of the energy, and the fragments' spread and depth. Written
  only when present: a launcher without it prints as it did, and every document, hash and
  event stayed (the golden tests and the wasm hash did not move). Chosen over a world-wide
  table of rounds: how a round wounds is the round's, as its `tissue_depth_m` is.
- **The break is a probability ramp, not a switch.** The research's words for the quoted
  speeds ("reliable above 823 m/s, unreliable below 762 m/s"): use it as a probability curve.
  The chance rises linearly between the two, for the speed at the entry into the body, by one
  seeded draw keyed like the other ballistic draws (the label of fragmentation, the round's id,
  its `turns`), at most once in a round's flight. A threshold would make 790 m/s the same as
  820; the ramp says 46 %.
- **Fragments stay in the body; the point flies on.** Each fragment is walked through the
  zones from where the round broke, for its own depth, by the round's rule, and stops at the
  body's capsule: it becomes no projectile in flight. Chosen over spawning projectiles: a
  projectile in flight changes what happens outside bodies (the next soldier, the ground, the
  order of events, the hash), needs a mass and a coefficient per fragment and multiplies what
  a burst costs; what the break changes is where the energy stays, and that is in the body.
  The point keeps the depth it had left with `point_share` of the energy, so the leading piece
  goes where the round would have gone, weaker, and brings what is left into what is behind.
- **The zones each fragment went through ride on the `fragment` event.** One event per break
  with, per fragment, its list of zones (at most 16 names each), rather than a `penetrate` per
  fragment per zone: four to sixteen full events per hit that could not be told from the
  point's, for the same information. The point's own passes stay `penetrate` events.
- **A round that broke is hashed by a flag, under its own mark.** What flies on is a point and
  does not break again: that is state the next body sees, so it is in the state hash, written
  only when any round in flight broke. The block itself is document data.
- **A plate is met from inside its shell only.** Found while building this: from the tissue a
  round was "in" every plate whose side it was on, at no thickness (a vest of plates on two
  sides, hit diagonally: a second `penetrate` of 0 mm and a `turns` too many). A plate found at
  distance 0 now counts only when the round is in its shell. No pinned hash moved.
- **Stated numbers that are tuning:** 4 fragments, the point's 0.6, 7 cm and 8 cm for a 5.56;
  the 7N6's block; at most 16 zones for each fragment.
### 2026-12-01: A plate covers a band of its zone, on the sides it names, and it may name several

Realism first, and the first game's body model (its item 2): a plate covered its whole zone on
the sides its `facing` named, so a helmet (`all` on `head`) armoured the face, where most hits
on the head land (the armour-and-wounds part of the ballistics research, 1.5, 1.6 and 3.4 item
6: head and neck 21 to 30 % of wounds, mostly through the open face). Wanted: armour that
covers part of a zone, for any
game (a helmet, a plate that leaves the lower chest open, a groin protector, a side plate over
part of a flank). Decisions (`design/ballistics.md`, *Bodies*):

- **A band along the body axis, as shares of the zone's own band.** `from` and `to` on a plate
  (0 the zone's lower end, 1 its upper end, `to` above `from`), left out: the whole zone, as
  before; a point beyond the band's ends is at that end. A round that meets the zone's surface
  outside the band meets the zone as if it wore nothing. Chosen over a band in metres (a zone
  is stated in shares of the body, and a plate follows its zone), over a second zone for the
  face (a pack would need a zone per armour item, and the head's damage rule would have to be
  copied) and over a cut by the surface's normal (a helmet's rim is a height; the eyes and the
  ears are heights).
- **The sides are a list, and a side is a quadrant.** `facing` takes one name or a list of them
  (`["left", "right"]` for side plates); `all` stands alone; each side once; one side is
  written as the name, so no file text moves. A point of the zone's surface is on the side its
  outward way points to most, within 45 degrees of that side's axis; exactly between two, on
  both; straight up or down, on none but `all`; against `PLATE_SIDE_EPSILON` 1e-9, so a round
  from straight behind meets the back and never also a side by rounding (the first rule, any
  positive part along the side, was a hemisphere for one side and, for a list, covered all but
  the median planes: `["left", "right"]` armoured the face, which the review of the same day
  found when it put the helmet's rim at the brow).
- **Two plates may cover one zone**, each a shell over its own band (a helmet's front from 0.6
  and its sides and back from 0.45; a visor `front` from 0.2 to 0.6). The shrink stays per
  zone: the thickest plate over a zone comes off the whole zone, whether or not it covers the
  spot, so an uncovered part of the zone is thinner by that much (at most half its radius). Of
  two plates that cover the same
  spot the one listed later is met first, and a round that goes through it meets the other's
  remainder.
- **Recommended values, in `ballistics.md`:** a combat helmet is two plates on `head`: the
  front from 0.6 (its rim at the brow, 1.699 m on a 1.8 m body: the eyes and the face open) and
  the sides and the back from 0.45 (1.661 m: the openings of the ears and the occiput, the
  lobes and the nape open), since one band cannot sit at the brow and lower at the sides; a
  high-cut helmet has its sides from 0.55. That covers 43 % of the head's silhouette from the
  front, 54 % from a side and 56 % from behind, where the research counts 55 to 65 % from the
  front for a shell wider than the skull with its covers beside the head's silhouette; a
  single band `all` from 0.45 (the first recommendation, withdrawn) put the rim at the eyes
  and would have armoured them. A visor `front` from 0.2 to 0.6; a SAPI covers the whole
  default `thorax` (its band, 28.8 cm, is shorter than the plate), worn low `to` 0.66 with a
  second plate on `abdomen` `to` 0.40; side plates `["left", "right"]` over the whole band.
- **What exists.** A plate without `from`/`to` and with one side serializes as it did. The
  quadrant narrows a plate that names one side, from the hemisphere it covered to the quadrant
  that faces it: a front plate is as wide as a SAPI and leaves the flanks to side plates,
  which is what the plate carrier does; every pinned shot meets a plate within 45 degrees of
  its axis, so the golden hashes and the wasmcheck `hit-zones` hash are unmoved.
- **Not in this step:** a plate's width (a SAPI is 24 cm wide on a 38 cm chest; the flanks are
  open in reality and covered here) and a band per side (a high-cut helmet covers less at the
  sides). Both are *Open* in `ballistics.md`: a plate would have to be more than a band of
  its zone.
### 2026-11-30: VisionCraft v0.2.2 is pinned; a project's models get their mesh room reserved on open

Both `visioncraft-*` entries of the root `Cargo.toml` move from `v0.1.1` to `v0.2.2` (tag commit
`efba507`). **What broke:** one thing. `Mesh<'a>` gained a field, `skin: Option<MeshSkin<'a>>`
(v0.2.0's GPU skinning), so the four `Mesh { .. }` literals of `gamecraft-render` (a plain mesh,
a model's prim, a variant's prim, a plant's part) say `skin: None`. Nothing public was removed or
renamed between the two tags, and with that change alone the whole workspace checks with every
target (`cargo check --workspace --all-targets` on the pin commit). The rest is additive, for the
skinning that follows (`add_skinned_item`, `set_skinned_instances`, `set_instance_palette`,
`take_palette_error`, `shadow_cascades_drawn`), or behaviour-only (v0.2.1: arenas that grow by
copy only while small; v0.2.2: cascades sealed by a planar reflection): the 132 pictures the test
suites write are byte-identical to those at `v0.1.1`, the reserve included. The simulation does
not depend on VisionCraft: the native reports of the wasmcheck before and after the move are
byte-identical (20 scenarios, 527 hashes), and `cargo xtask wasm-hash` finds them bit-identical
in wasm. Besides the two crates the lock moved four lines, the Windows-only `windows-sys` edges
of errno, rustix, tempfile and winapi-util (0.52.0 to 0.59.0): a relabel by `cargo update`, as at
the two earlier moves, not a bump (519 packages before and after).

**Reserve on open.** v0.2.1 brought `Renderer::reserve_meshes(vertices, indices)`: a hint of how
much is still coming. When the last arena's free room is short of it, arenas sized to the request
start before anything is uploaded, so that no arena doubles by copy while a scene's meshes come
in (VisionCraft's `docs/decisions.md` of 30 November 2026, which names GameCraft's town: about
3.5 s of its 8.9 s first scene in mesh upload, most of it the arena's doubling). GameCraft calls
it where the renderer first learns a project's meshes: `WorldRenderer::rebuild` uploads the models
the world shows that are not on the GPU yet, each asset once and once more per set of nodes a
mount hides (a variant). Before the first of those uploads it now reads each model as its upload
will read it, sums the vertices and indices they take (`missing_room` in
`gamecraft-render/src/renderer.rs`) and asks for that room once. A world without models asks for
nothing, so does a build with nothing new to upload, and a model that cannot be read counts for
nothing: its upload fails as before. `WorldRenderer::reserved_meshes` says what the last build
asked for; the demo yard's crate and fence are 120 vertices and 180 indices, a mounted launcher
with its variant and its suppressor 324 of each.

**Why this shape.** Room nobody takes stays allocated (an over-estimate costs its whole
difference), so the sum is of what the uploads take, and each model is read by the code that
uploads it. That reads the models twice, once to count and once to upload: a project's distinct
assets are few (the probe project's 50 000 houses are five boxes), and the other way, keeping
every missing model's data until its upload, would hold all of a project's distinct models in
memory at once. Roads, terrain chunks and the far levels' merged meshes are in the same arenas and
are not reserved: their sizes are known only as each is built, later in the rebuild. The first
scene was not timed again for this change (`roadmap.md`, item 20).
### 2026-11-30: A world has a clock only when it has a date, and the moon is a pocket calculator's

For a night battle in a real place, and for every game: the world has a date and a time that
run while it plays, and the sun, the moon and the stars follow from the clock and the map's
place on Earth
(`design/clock.md`). What was decided:

- **The clock is data of the document and state of the simulation.** `environment` gains `date`
  (`YYYY-MM-DD`), `longitude_deg`, `utc_offset_h` and `time_scale`, every one with a default and
  written only when it is not the default. The date wins over `day_of_year`: with one the day is
  what the date gives. While the world plays the simulation writes the time into the running
  world's `environment` every tick, so the sun of a picture, perception at night, `world.inspect`
  and `sim.state` read it where they read the time already.
- **A world without a date is exactly the world of before**: the same sun to the bit, a time that
  stands still while it plays, the same file text and the same hashes. Its clock runs only when
  its `time_scale` is not 1, and then the time of day moves without a date rolling over. Chosen
  over a clock that runs in every world: the static hash is taken of the running world's text,
  which carries the environment, so after any world command during play every pinned hash would
  have moved. A designer who wants the sun to move gives the world a date.
- **The state hash covers the clock only where it runs** (`HASH_MARK_CLOCK`, the time in whole
  ticks): `cargo xtask wasm-hash`, the golden hash of the simulation and the pinned engine tests
  stay where they are, and two plays of a dated world that differ only in their clock differ in
  their hash.
- **The clock is whole ticks of game time from where it was set**, `base + round(gone *
  time_scale)`, never a sum of rounded steps; the same history gives the same time and the same
  hash on every platform. At the last second of 9999-12-31 it stops.
- **`clock.set {date?, time_of_day_h?, time_scale?}` is a World command**, one of the game
  master's: it changes the document (one undo step) or the running world, the journal records it
  with its tick, and the clock runs on from the time given. `environment.set` takes the four
  fields too. `sim.stop {keep: true}` keeps the time it stopped at. Chosen over a play command
  (`sim.clock`): the time is world data, and rule 6 says what a command can do to a document it
  can do to a running world.
- **The sky is low-precision published arithmetic in `gamecraft-world`, with no dependency.**
  The sun is NOAA's (0.01 degree), the sidereal time Meeus's; the moon is Duffett-Smith's lunar
  orbit as John Walker's public-domain `moontool.c` has it, measured against JPL Horizons over
  2003 to 2006: 0.12 degree mean, 0.20 worst, the lit fraction within 0.3 %. Schlyter's method
  was prototyped first, exactly as published, and refused: 1.1 degree mean, 3.9 worst on the
  same sample. Chosen over Meeus's 60-term tables (660 constants from a book that was not at
  hand, to be typed from memory) and over an ephemeris crate (a dependency to pin and to check
  for the licence, for two functions of a game). The reference numbers and the query are in
  `design/clock.md`.
- **The moon and the stars are reported, not drawn.** `world.inspect`, `environment.set` and
  `clock.set` answer the moon and `sidereal_deg`; the renderer waits for VisionCraft v21
  (`set_moon`, `set_stars`, `set_ambient_floor`), which is not tagged.

### 2026-11-30: Enfusion-style features are optional modules a game turns on

The owner wants what Enfusion does well in GameCraft, the game master first, while the engine
stays general like Unity or Unreal: a game that does not turn such a feature on pays nothing
for it (2026-11-29, `roadmap.md`, *Extensions*). What was decided, as the general rule
(`architecture.md`, *Extensions*):

- **An extension is its own crate**, at the layer its dependencies put it, which nothing below
  the window may depend on: the game master's mode is `crates/gamecraft-gm` (L4), and
  `cargo xtask layers` refuses it anywhere but in the window.
- **A cargo feature of the window** compiles it in, on by default: `gamecraft` builds and runs
  without `game-master` (`--no-default-features`), and `cargo xtask wasm` checks the page with
  and without it.
- **A rule of the world turns it on while playing**, off by default: `view.game_master`. A
  world that says nothing about it shows no game master at all, binds none of its keys and pays
  nothing at run time either. The rule can change while the world plays (`view.set`), and the
  window honours it at the next frame.
- **The mode adds no rule of the simulation.** It is the window's mode *around* commands that
  exist already (`gm.order` with its formations and `path: "nav"`, `prefab.spawn`,
  `entity.remove_many`, `sim.release`): whatever a person does with the mouse is one of them,
  so the journal records it and replays it. Its keys are actions of the engine's controls
  (`game_master`, `gm_hold`, `gm_take_over`, ...), bound by a layer the window installs under a
  pack's `controls.json` and the user's overrides only while the rule is on, so a game and a
  player rebind them like any other key (`design/controls.md`, *A mode's layer*).
- **Chosen over** a mode built into the window (nothing could switch it off, and every later
  Enfusion-like feature would have grown the app) and over moving the `gm.*` commands into the
  crate now (they are M2's; the scenarios, the tests and the MCP prompt use them where they
  are). Moving them is a later step of the extensions design.

### 2026-11-27: A re-bake owns the prefabs its script makes

`project bake` into a project that already holds prefabs was refused (`prefab.add: a prefab with
the id ... exists`), so a generated world with prefabs could only be baked into a clean project,
and that lost the hand layers: against *A bake replaces what the script owns* the day before.
The record `bake.json` now lists the prefabs the script makes (format 2; 1 had none):

- **A prefab the last bake made is made again by replacing it.** The step runs as `prefab.set`
  with what it says: the same content leaves everything as it is, changed content replaces the
  prefab, and what was placed from it follows, also in a hand layer (the rule of `prefab.set`,
  overrides kept). Chosen over removing the prefab before the script runs (refused while a hand
  layer places it) and over making `prefab.add` replace by itself (its id must be new: that is
  what keeps a hand prefab from being overwritten by a command of a script).
- **A prefab the script no longer makes is removed when nothing places it**: no entity is placed
  from it and no prefab has it as a child. One a hand layer still places stays, and is no
  longer the bake's: a later bake that makes it again is refused, since a bake never replaces
  what the last one did not write. So a script makes every prefab it places.
- **A prefab made by hand is never replaced**, also not when the script makes one of the same
  id: the step fails as it always did, naming the script's line.
- **A record of the first format makes every prefab the script makes again the bake's.** The
  records written before this day do not list prefabs, and a bake into a project holding a
  prefab of an id it makes was refused; so every prefab there with such an id is the last
  bake's, unless one was made by hand since with that id, which nothing can tell. Chosen over
  refusing (the projects baked before this day could not be baked into again: the case that
  was reported) and over removing them by hand first (`prefab.remove` is refused while a hand
  layer places the prefab).

### 2026-11-30: A held weapon waits for a reversed-Z depth buffer to be drawn nearer than 10 cm

From the owner's play test of the first person (2026-11-29): at a real cheek weld the receiver
of his rifle was cut (the sharp wedges at the sights' base are where the 10 cm plane cuts the
upper receiver). At a cheek weld the rear of the receiver is 5 to 10 cm from the eye, and the
near plane of a view through the eyes is 10 cm (2026-11-27), where it keeps a box 12 cm inside
a wall hidden at 400 m. The wish: draw what is held to about 1 cm from the eye (and the
first-person body later) and lose nothing in the far world.

**Measured** (2026-11-30, `crates/gamecraft-render`):

- VisionCraft `v0.1.0`'s buffer is `Depth32Float`, depth 0 to 1, `Less`/`LessEqual` in every
  pass: not reversed-Z. One `render` draws a whole frame from one camera (shadow cascades,
  depth pre-pass, occlusion and contact shadows, reflections, the forward pass, the post), and
  the API has no second projection, no depth range per item and no depth bias.
- The projection is glam's `perspective_rh` in f64, rounded to f32 (`camera.rs`); the depth at
  `d` is `far / (far - near) x (1 - near / d)`, so two surfaces are told apart from
  `2^-24 x d^2 / near` on. The formula is the real projection's to within half a percent
  (`src/tests.rs`).
- On the test GPU (llvmpipe), through a character's eyes, a box behind a wall's face shows
  through up to about 2.3 to 4 times the formula (`tests/depth.rs` bounds it): with 10 cm of
  near plane, 2 micrometres at 1 m, 14 mm at 100 m, 1.6 m at 1 km and 59 m at 5 km.

The formula, metres, at four distances:

| distance | near 10 cm | near 1 cm | reversed-Z, any near |
|---|---|---|---|
| 1 m | 0.0006 mm | 0.006 mm | 0.00006 mm |
| 100 m | 6 mm | 6 cm | 0.006 mm |
| 400 m | 9.6 cm | 96 cm | 0.024 mm |
| 1 km | 0.6 m | 6 m | 0.06 mm |
| 5 km | 15 m | 149 m | 0.3 mm |

- The far world's tests through the eyes (`tests/depth.rs`): with 10 cm the box 12 cm inside a
  wall stays hidden at 400 m, and so does a new test's room 7 m behind a facade at 2 km, seen at
  30 degrees. With the near plane set to 1 cm for the measurement, both fail: the box shows
  through the wall in stripes, 128 of its 256 pixels at 400 m and 882 of 3044 at 2 km. At 5 km
  the buffer is at its limit today: with 10 cm the first pixels of a room 45 m behind a facade
  already show through (102 of 1980 in that scene at 1280 x 720), and with 1 cm most of it does
  (561 of 694, a probe at 320 x 180). (A probe with faces at 7 degrees puts the first leaking
  pixel 2.5 times nearer at 100 m and 1 km with 1 cm than with 10 cm; the stripes of the tests
  are what a player sees.)

So:

- **A near plane of 1 cm through the eyes, with this depth buffer: refused.** It resolves ten
  times less everywhere in the far world, in the view a game is played in: a door, a window
  frame or a collision box 12 cm inside a wall shows through from a few hundred metres on,
  which is the defect the near plane of 2026-11-27 was chosen to end. The decals, lifted for
  the smallest near plane (5 cm), would need five times the lift and would end at 92 m instead
  of 200 m.
- **A separate pass for what is held, with its own projection (near 1 cm, far 5 m) over a
  cleared or a partitioned depth range: not built here.** It is a pass in VisionCraft (rule
  13): the held weapon must be lit by the frame's shadow cascades, occlusion and haze, and
  tested against the world's own depth (a wall it is pulled back from must hide it), which one
  camera per frame cannot give it.
- **Taken: the near plane through the eyes stays at 10 cm, and a hold keeps an eye relief that
  leaves what the model shows beyond it (0.2 m by default), until VisionCraft's depth buffer
  is reversed-Z; then it becomes 1 cm.** Reversed-Z is what the decision of 2026-11-27 already
  names as what remains, and it is the better of the two ways: one depth mapping for every
  camera, `2^-24 x distance` at any near plane (better than today's beyond 10 cm), and the
  lifts of the decals and the roads can shrink. A weapon layer keeps two projections whose
  shadows, occlusion and depth-tested overlay (the reticle's dot) must agree, and gains no
  other camera.
- **What it costs in VisionCraft:** every depth compare and clear flips, the resolve to
  linear depth, the overlay's depth test and the shafts' read of the depth change formula, the
  near and far planes are read from a flipped matrix (`shadow::near_far`), and faces that
  coincide resolve in the other order, so its pictures are checked again.
- **What changes here then:** `NEAR_EYE_M` to 0.01; the decal lift (`decals.rs`: `NEAR_FLOOR_M`
  and the ladder) by the reversed quantum; the resolution formula and its tests (`camera.rs`,
  `src/tests.rs`); the shadow cascades' splits, read from the projection, which should keep
  starting where they do; and the picture of a rifle at a cheek weld in `tests/held.rs`, which
  is kept ignored with its reason until then.
- **Done 2026-12-01** (VisionCraft v0.2.4 is reversed-Z): the near plane through the eyes is
  1 cm with no far plane, the cheek-weld picture passes, the depth tests of the far world hold
  and the resolution is measured by `projection::depth_resolution`; all of it in the entry
  *The night of a world is drawn* of that day. The decal lift by the reversed quantum followed
  on 2026-12-07 (*The lift of a decal is eight steps of the reversed-Z buffer*).

### 2026-11-29: Rigid bodies stand on the entity's base, exist only where a body is, and are a problem when they cannot be built

M4's steps 3 and 4 (`design/physics.md`): the static colliders and the dynamic bodies, built
by a worker on 2026-11-29. The plan left how to build them open; these are the choices, each
tested:

- **The terrain is the library's height field with every cell cut along the engine's
  diagonal.** The library cuts a cell along the other diagonal by default; one status bit per
  cell makes it cut from sample (col, row) to (col + 1, row + 1), the two triangles the
  renderer draws and `HeightField::height_at` answers for. So no triangle mesh is built: the
  library's ground under a ray equals `query.ground_height` at three points of every cell of
  the example world within 1e-6 m. The collider takes the library's `FIX_INTERNAL_EDGES` (a
  box sliding over the cells does not catch on their edges) and the friction of the spike's
  ground, 0.5. One collider covers the whole height field of the simulation today; a collider
  per cell of a project comes when cells stream.
- **The fixed colliders exist only while the world has a dynamic body, and a world without
  one steps no physics.** A large terrain is 36 MB as the library's collider and a large world
  has tens of thousands of solids; no world before M4's bodies should pay for them at every
  `sim.start` (rule 18). They are made when the first body appears and dropped when the last
  is gone; between, a change renews those of the entities it touched. The take-over of a
  change gives the library the same operations in the same order as the whole take-over of
  that change, so both leave bodies in the same state to the bit, ticks later included.
- **A body's frame is its entity's: the position is the base, the collider sits above it.**
  The pose the physics hands back is the entity's, written into the world as it is. It is
  written only when it changed, so a body that never moves keeps the document's own numbers;
  a pitch or a roll below `ANGLE_NOISE_DEG` (1e-9 degrees: solver noise on a face at rest)
  is written as 0. The state hash takes the library's own quaternion, not the angles.
- **A body is the entity's shape, or its model's bounding box; a body that cannot be built is
  a problem, not a refusal.** A model whose asset the host has not measured becomes a body
  once the bounds arrive (the take-over retries it); a world with more solids than the
  library world's cap (65 536) says so once in `problems` and steps the bodies it has; a
  body whose pose is not a finite place within the world is taken out for good and said. A
  character cannot be a body (it stands upright), nor a prefab's child (it moves with its
  parent). A body with children was allowed at first, as a walking character is; **refused
  since the review of 2026-11-29**: its children do not follow the physics, and a solid child
  became a fixed collider inside the body, shoving it. The document refused the component on
  an entity with children, and `prefab.spawn` an instance that would be one. From 2026-12-08
  a body rides its children again, under rules that keep the review's finding: the tick
  carries them, and below a body a child holds no collider (*A body rides its children*,
  below).
- **`body.add` and `body.remove` are World commands on the component; the other three are
  play commands that act at once.** The component (`mass_kg`?, `friction`?, `restitution`?,
  written only when set) is document data, so adding it is one undo step while editing and a
  take-over while playing, and the journal records it as any world command. `body.set_velocity`,
  `body.impulse` and `body.teleport` change the body between two ticks, are recorded in the
  journal, and wake it; an impulse is applied at once rather than kept for the next tick (no
  pending state to hash), and is refused before anything changes when it would pass the caps
  (400 m/s, a quarter turn in a tick), worked out with the library's own inverse mass and
  inertia. Defaults: 500 kg/m3 for a mass left out (dry wood: a box of 1 m is 500 kg), friction
  0.5, no bounce; a mass is 0.001 to 1e9 kg, a friction 0 to 2.
- **Bodies and characters do not meet yet.** A body's shape is no solid to the characters and
  no ray hits it, until step 5 makes a body a moving solid (the M0 solids are renewed at
  take-overs only, so a body in them would stop a walker where it was); a character is no
  collider to the physics. `query.raycast` does not reach bodies either (step 6).
- **The parameter is `entity`**, as every play command names it (`sim.input`, `sim.fire`),
  not `id` as the sketch in `design/physics.md` had it.

### 2026-11-29: One canonical humanoid skeleton, with Unreal-style names, in an A-pose

Gear made for one body must fit every body, and a clip made for one must move every one: the
plan for a realistic soldier (skinned gear bound by joint name, rigid gear on bone sockets,
body regions gear hides) needs one skeleton written down before any uniform, vest or clip is
made on it. What was decided: `design/skeleton.md`, with the joints as data in
`tools/characters/canonical-humanoid.json` and a base body that uses them
(`examples/characters/base-body.glb`).

- **74 joints, made from Anny's default 104-bone rig.** Fingers kept (a rifle grip and a
  trigger finger need them), no face (nothing needs one yet; a face is extra joints under
  `head` later), toes folded into one `ball` joint per foot, MakeHuman's pelvis halves and
  shoulder bones folded into `pelvis` and `clavicle`, one `eyes` joint for the stance's eye
  role and the camera. Twist bones are leaves under their limb joint, not links of the chain,
  so that hip-knee-ankle and shoulder-elbow-wrist are straight chains for the two-bone solver
  (`pose.rs` checks the leg). Chosen over Anny's rig as it is (its twist bones break the leg
  chain, and 30 of its joints are toes and pelvis halves) and over MakeHuman's 163 bones (a
  face nobody uses). 4 736 palette bytes per character, well under the 256-joint palette.
- **Unreal Engine's mannequin names** (`pelvis`, `spine_01`, `thigh_l`, `calf_l`, `ball_l`,
  `upperarm_l`, `lowerarm_l`, `hand_l`, `index_01_l`), lower snake case with `_l`/`_r`, and the
  VRM 1.0 humanoid name of each joint written beside it. Chosen over VRM's camel-case names and
  over MakeHuman's: they are what most game animation tools and humanoid libraries already
  map, so a name map from those is short.
- **An A-pose, facing -Z, Y up, metres, feet on y = 0, every joint's rest rotation the
  identity.** The MakeHuman mesh is made and weighted in an A-pose; a T-pose would bake
  skinning artefacts into the mesh every garment is made on. Identity rotations leave no bone
  roll to get wrong between tools: a joint's frame is the model's at rest.
- **Sockets under joints keep the body's axes** (`socket_chest`, `socket_back`, the hips, the
  head, the eyes), not the rail rule's outward +Y: gear modelled around the base body then
  needs only a translation. The hand sockets are a grip frame: the bore along the hand, up
  along the knuckle row.
- **Sixteen body regions**, the research's list and `body_neck`: a collar or a balaclava
  covers the neck while a shirt and a helmet do not.
- **A file whose joints carry the canonical names is a canonical humanoid and needs no
  table**; another skeleton declares a name map in its skin's `extras.gamecraft.humanoid`,
  from canonical names to its own. The map lives in the model file, as its `hold` does.
  This closes the joint-name part of the open *A game's own assets*; its licence and streaming
  parts stay open.
- **The base body is made by a script, with no Blender**: Anny (Apache-2.0 code) over the
  MakeHuman assets of its wheel (CC0-1.0), installed as `anny[examples]` only, never
  `anny[smpl]` or the `smplx` topology (non-commercial). The body is CC0-1.0.
- **Not yet:** the reader that builds a stance skeleton from a file by these names, sockets
  that follow their joint, gear binding, slots and layers (a specification in
  `design/skeleton.md`, built in later stages of M6).

### 2026-11-29: The project index is kept while it is current; its key is the content of the files

- **An index on disk is not dropped at every open.** `project.open` of the generated town of
  300 301 entities spent 8 s of its 15 s in rebuilding the index, which the open before it had
  thrown away (`gamecraft-index`: `DROP TABLE`, then 300 000 inserts). The rows are derived, but
  so is the world, and that is not made again from nothing when nothing changed.
- **The key is the content, never the time or the size of a file.** The host hashes every file
  it read for the project (each pack's `files` in path order), with the root pack, the world
  and the cells it was loaded with, into one 64-bit number (`index_content` in
  `gamecraft-automation`: FNV-1a, the engine's own content hash); `gamecraft_index::key` adds
  the layout (`FORMAT`) and the engine's version. An index whose `meta.key` is that text is
  current and is reused; anything else is brought up to date. A file rewritten with the same
  content is no change; one byte anywhere is. Times can be kept by tools that copy a folder,
  sizes match by chance, and a test that rewrites a file within a tick would pass or fail at
  random: content is the only honest key.
- **A rebuild writes what differs.** Each entity's row has a print (the `print` column of
  `entities`: FNV-1a of everything the rows hold, beside them so that it costs no row of its
  own, since every row written in order costs about 12 µs in Turso whatever it holds), so a
  rebuild compares the world with the prints and writes the rows of the entities whose print
  differs, removes those the world lost (together, through the `stale` table: one by one each
  would search a whole table, for want of an index on `entity_id`) and keeps the rest. A row
  written among others costs far more than one written in order, so past 2 000 entities, or
  one in 16 of the index, the tables are made anew instead. The tables are made anew too when
  the layout is another or the rows cannot be compared. A renamed entity in one cell is one
  row written; the same world again is none.
- **Rows are the files' only while the world shown is the one they loaded as.** A session that
  changed the world, or plays it, has its index brought up to date for the world shown, with an
  empty key: the next open does not take those rows for the files' and brings them up to date
  with the files (the difference of one session's edits). After `project.save` the key is left
  empty too: the number of the saved files is not computed there, and a reopened world may give
  its entities other runtime ids than the session did.
- **One process at a time, and a bad file is never an error.** A rebuild is one `BEGIN
  IMMEDIATE` transaction and the prints are read inside it. Turso locks the file exclusively
  from the moment a process opens it for writing (a non-blocking `fcntl` lock in its unix I/O),
  so a second process on the same project answers that the index is locked and has none for
  that command, as before this change: commands on one project run one after the other, or
  share one `serve` session. Such an index is never taken for corrupt: only one that cannot be
  opened or whose tables cannot be made is removed and made anew, and the open's
  `index.warning` says so. The index is not simulation state: no pinned hash moves with it.
- **When a row's content changes, `FORMAT` moves.** A layout or row change without it would
  leave an older index current for files it answers differently about, since the version number
  of the workspace does not move with every change. The old index (no `meta` table) is another
  layout and is made anew.

### 2026-11-29: Every document says its format version; an older one is brought up on read, a newer one refused

M11 asks for "versioning and migration of the formats". The audit (`design/formats.md`) found
that every text document already had a version key at 1, each with a check and a sentence of
its own, and no way to bring an older file up: an engine refused every file that was not of
its version, whatever its age. A pack baked by one build wrote a `timers` key into its
`world.json` that the build of a week before refused on the unknown key.

- **One framework** (`gamecraft-world/src/format.rs`): a `Format` names a document kind, its
  version key, the version this engine writes and its steps, one pure function `vN -> vN+1`
  each, run in order when a document is read and never when it is written, so a file is saved
  in the current version only when the user saves it. The world document, `world.json` and
  `pack.json` are on it; the other readers keep their own check, with the same outcome, and
  move onto it when they next change.
- **A file without the key is version 1.** Every file of version 1 without the key is valid as
  it is, and refusing it gained nothing: an agent writing a pack by hand left a key out and was
  told to add it. This engine always writes the key, and a file keeps its text until the user
  saves it.
- **A newer file is refused whole**, before any key is looked at, naming the version found, the
  newest version this engine reads and this engine's own version (`GameCraft 0.1.0`, the
  workspace version), so the sentence says that a newer engine wrote the file and what to do.
  Never a crash, never a key dropped.
- **A new optional key does not move the version.** That is what the engine did so far
  (`derived_children`, `timers`, `view`, a model's `visible`: written only when used), and it
  stays the rule, for the state hash: the hash is over the text this engine writes, and a world
  that does not use a feature keeps its text and its hash. The cost is that an earlier engine
  refuses such a file on the unknown key; from now on that error says that the key may come
  from a newer engine, which is as clear as a version error and costs no hash. The version
  moves when a document of the old layout would be *misread*: a key renamed, removed or given
  another meaning. Then a step brings the old files up, and the state hashes are re-pinned:
  the version line is in the hashed text, so they all move. That price keeps the version where
  it is for an optional key.
- **The version lives in the file, not in the world.** `World` has no version field, so no state
  hash moves with this change: a world is the same, and hashes the same, read from a file with
  the key, without it, compact, or brought up by a step (`gamecraft-sim/tests/format.rs`).
- **Cooked files keep their own `COOKED_FORMAT`**: a cache is ignored when it does not fit,
  never an error, and its check of the world's format now names both versions.

No migration exists yet: every file ever written is version 1. The chain is tested with a
test-only one (`gamecraft-world/src/tests/format.rs`).

### 2026-11-29: Sound travels by level, and only a world that says so hears it

A suppressed shot, a footstep on gravel, a prone crawl, a wall between a shot and a listener:
none of them changed who heard what. Every character but the shooter within `sound_range_m` of
the muzzle heard every shot, and nothing else sounded. Roadmap M8 asks for positional sound
with a description an agent can read of what is audible where. Decisions:

- **Sound is data and a rule of the simulation, with no playback.** A sound is a kind (a shot,
  a step, an impact), who caused it, where it started and its level at 1 m in decibels. How loud
  it is at an ear follows from spherical spreading (20 log10 of the distance: 6 dB per
  doubling), a stated loss of the air per kilometre and a stated loss per solid the line
  crosses, through the spatial index. A character hears it when the level at its ear, where its
  posture puts its eye, is above a threshold. Every operation is `f64` with `log10` through
  `gamecraft_math::Portable`, so it is the same in the browser (`gamecraft-wasmcheck`,
  `sound-heard`).
- **A world opts in.** `sound` settings of the world, absent in every world made before: a shot
  is then heard within its launcher's `sound_range_m`, bit for bit as it was, and nothing else
  sounds. *Why not the new rule for every world:* the skirmish tests, the directed journals and
  the wasm scenarios pin hashes that depend on who hears a shot, the prototypes were balanced
  on a 500 m range, and a world that does not use a new feature keeps its file text and its
  hashes (AGENTS.md). `sound.set` gives the settings, also on a running world.
- **Three sources, each stated.** A shot: the launcher's `sound_db`, else 160 (a rifle of
  5.56 to 7.62 mm; the table of other calibres is in `design/sound.md` for a pack to choose
  from). A step: every `stride_m` (0.75) of the way on the ground, by speed and stance
  (standing 60 dB walking and 75 running, in proportion; crouched 50; prone 45). An impact:
  85 dB, starting a centimetre off the surface it struck. The threshold is 40 dB, the air 10
  dB per kilometre, a solid 6 dB: a rifle is noticed to about 4.7 km, the same with a
  suppressor of 25 dB to 2.7 km, a run to 56 m, a crawl to 1.8 m.
- **A suppressor is a field of the mount** (`silences_db`, taken off the launcher's level for
  every attachment of its entity), not of the launcher: the mount is what is put on and taken
  off, which is what the attachment design left open (*what an attachment changes*).
- **A solid is what blocks a character**: a `shape` with `solid`, a model with a solid
  collider, and the terrain; each entity once, whatever the number of its boxes the line
  crosses. One value until solids have materials.
- **Behaviours search towards what they hear, as they did towards a shot**, with two limits:
  the steps of its own team a behaviour lets pass (a patrol walking beside its own would
  otherwise never leave its search), and an impact does not move it (the shot was heard or
  not; the place a bullet landed is not where to look).
- **At most 128 sounds start in a tick**, the shots first, then the impacts, then the steps:
  a cap on the work, since every sound is tried against every character. The rest is counted.
- **For agents:** `sound.audible {at, radius?}` lists the sounds of the last 60 ticks audible at
  a point (kind, source, distance, direction, solids, level), by the same rule the characters
  hear by; the `heard` events carry the kind and the level.
- **What is left out, on purpose:** playback (a dependency, a later step of M8), surfaces and
  materials, bands of frequency (one figure for the air), wind and weather, rooms, a threshold
  per character, and a `heard` trigger that names the kind. Each is a small addition on this
  ground once a pack asks for it.

### 2026-11-30: A sound reaches an ear when it does, and a shot is a blast and a crack

M8, step 2: the first playable cut of sound (`design/sound.md`, *When it reaches the ear*,
*The crack*, *Playback*). Decisions:

- **A `heard` event comes at the arrival, in the tick it arrives.** A sound starts when the
  round does (with the tick a step's events are stamped with; now for `sim.fire` between two
  ticks) and travels at 343 m/s; the event carries `arrive_tick` and `arrive_offset_s`, the
  distance and the direction. Chosen over an event at the start with an arrival time on it:
  a behaviour, a trigger and a window all want to act when the sound is there, and none should
  redo the arithmetic; the window only needs the offset to place the cue within the tick.
  *Why 343 and not the air's own speed of sound:* the propagation rule is stated figures (10
  dB per kilometre, 6 dB per solid); one more keeps the rule readable and the tests exact.
- **What waits is not hashed.** The sounds on their way follow from the shots and the flight,
  which a journal replays, as what is audible and the revealed shooters do. The state hash
  moves only where step 1's events already made it move (what a behaviour heard and not yet
  acted on), so every pinned hash of a world without settings, and every world at pace 1,
  stays. A world without settings keeps its events bit for bit: no kind, no arrival.
- **A shot is heard as a `blast`, with a band.** Near within 50 m (deafening: the blast
  itself), middle within 500 m (the launcher's default `sound_range_m`: the edge of the old
  rule), far beyond. Three samples per launcher cover what a pack records; the level says how
  loud to play the one chosen. The source stays a `shot` for `sound.audible`.
- **A crack is found from the flight, not predicted at the shot.** Each tick's stretch of a
  round's flight is tested against every ear: the stretch in which the round's speed away from
  the ear grows past the speed of sound sweeps it, once per flight, and the closed form of the
  cone gives the point it comes from and the arrival. Chosen over solving the whole path at the
  shot: a round that stops, slows below sound or is turned must not crack where it never goes,
  and the cost is a dot product per round and ear per tick. The cutoff is 50 m of miss: beyond
  it a crack is lost in what else there is to hear (and a game has much to hear).
- **The crack's level is an engineering rule**: 140 dB at 1 m for a 5.56 mm round at Mach 2.6,
  15 dB per tenfold calibre and 20 dB per tenfold speed (a shock's pressure goes with the
  dynamic pressure and the three-quarter power of the calibre), 15 dB per tenfold miss (the
  three-quarter power of the distance, Whitham's far field). It is stated so a pack can rely
  on it and measurements can move it; it names no weapon.
- **The host has an ear, and it is nobody's.** `sim.listen` puts a listener without a body at a
  point; the window uses it while it follows nobody. Chosen over extending `sound.audible`
  with arrivals and cracks: the window then needs a second path of its own (polling, telling
  new sounds from heard ones), and the ear's events are exactly a character's, without a `who`.
  Its events fire no trigger and are in no hash and no journal: the ear is not in the world.
- **A slower pace steps softer.** `walk_db + 20 log10(pace)` for a standing or crouched
  character at or below its walking speed, on top of the stance's level; the run keeps its
  rule. Nothing is hashed by it: the level was never hashed, and the strides count the way,
  not the speed.
- **Left for the next cut**: the flyby (a sample by miss distance of the round passing), impacts
  by material, echo, surfaces for steps, arrival times in `sound.audible`.

### 2026-11-30: Sound output: Web Audio in the browser, cpal behind a feature natively, no library on top

The window plays what its listener hears (`design/sound.md`, *Playback*). Decisions:

- **No game audio library.** `kira` (MIT/Apache-2.0) brings a synthesizer and sampler stack
  (through `symphonia`, MPL-2.0, which `deny.toml` allows for `smartstring` only) and has no
  Web Audio path of its own; `rodio` and `web-audio-api` ride on `cpal`'s web backend, a
  `ScriptProcessorNode` or an `AudioWorklet` with JS glue. What the window needs is one-shot
  samples, placed in time, at a gain, panned: a cue computed before any output is asked, so the
  schedule can be asserted on a null output.
- **In the browser, Web Audio directly** through `web-sys`: the browser mixes, resamples a
  buffer of its own rate and starts a source on its clock, sample-accurately; nothing runs per
  sample in wasm. A context waits for the user's first press, as browsers insist; the window
  resumes it on every press.
- **Natively, `cpal` (Apache-2.0) with a mixer of our own**: the default output device at its
  own format, voices resampled linearly and summed in the stream's callback, at most 48 at
  once. On Linux `cpal` needs ALSA's development files to compile, which the development machines
  and the CI image lack, so the output is the cargo feature `native-audio`, opt-in as
  the gamepad is; the build without it, and every test, sound nothing through a null output.
  *Done 2026-12-03:* the code compiles; on in the release binaries (*Native sound output:
  opt-in for development builds*, below).
- **Decoders in Rust on every target**: WAV is read by the window (PCM of 8 to 32 bits and
  IEEE floats), OGG Vorbis through `lewton` (MIT/Apache-2.0). `symphonia` would read both and
  is MPL-2.0.
- **A pack names its samples in its `pack.json`** (`sounds`, an optional key): a blast per
  weapon model at three bands, a crack per calibre at miss distances, a step and an impact. The
  window makes its own samples from noise and sines where a pack gives none, so a play test
  hears where a sound comes from and when before a pack has recorded anything.
- **The mix is the window's, not the simulation's**: the level at the ear compressed (120 dB of
  simulation into the 40 dB a speaker has, 0.6 of the distance from 120 dB in decibels), the
  direction a pan against where the listener looks, a master volume and mute. None of it is in
  any hash or file.

### 2026-12-01: A launcher names its sound event; a crack keeps the shock wave's law; the HDR window judges a sound by its loudest layer

Sound as layers (`design/sound.md`, *Layers*, *Zones*, *The mix of layers*): a shot plays 7 to
9 layers at once, mixed by the window from a pack's data, as Wwise and FMOD do it. The
simulation does not change: no `heard` event, no hash and no rule moves. Decisions:

- **A launcher names its event with `sound_event`**, not its weapon model's entry as the first
  cut's `sounds.blast` does: two launchers of one model can sound differently (a suppressed
  variant, a different round), and a name is exact where matching a calibre to a name is not.
  A crack is the shot event's `crack_event`, else the event named `crack.<calibre in mm>`
  within a per cent (the convention a game's draft already used), else the first cut's one
  sample. A pack's draft loads as it is but for its paths: a pack's files live under `assets/`.
- **A layer's files carry their own gain, or take a pack-level table**, the file's own winning:
  a tool that normalises every category of files to one loudness writes the one number per file
  that undoes it, inline or in `file_gain_db`; both are read so the tool decides.
- **The level of a layered sound comes from the pack** (`loudness_db`, its law, the layer's
  balance, the file's gain), not from the simulation's `level_db`, which was made for AI
  hearing with one figure for a whole spectrum; the simulation still decides whether the event
  is heard at all, and what it knows beyond the law is added: the solids in the way and what a
  suppressor takes. The law of a crack is the shock wave's by default, 15 dB per tenfold miss
  distance, as the simulation's is.
- **The air is a low-pass, not a level**: ISO 9613-1's spectrum at the frequency where it takes
  3 dB over the metres beyond a layer's design distance (the files were made through the rest),
  scaled by the world's `air_db_per_km`. A second-order filter, the same 3 dB point in the
  browser's biquad and in the native mixer's two cascaded one-poles.
- **The HDR window judges a sound by its loudest layer and plays its layers together**: an
  event is one sound to the ear, and its quiet layers (an air snap 37 dB under the crack) are
  the designer's balance, not noise under a window. The window (40 dB, 1 s release) and the
  budget (48 voices, the quietest layers left out first) apply to packs with events only: a
  pack of the first cut's one-sample lists plays as it did.
- **Audio zones are a component and a world entry**, read by the window only: `audio_zone` (a
  box or a polygon with a height range, an environment tag and a priority) on a grid of 32 m
  cells, and `audio_environment` (the environment outside every zone, the window's HDR numbers).
  The simulation ignores both, so no hash moves for any world, and a world that says nothing
  keeps its file.
- **The first person is the followed character**, including a game master's that took a
  character over; the game master's free camera is not (owner, 2026-12-01). The simulation
  gives a shooter no `heard` event of its own shot, so the window plays it from the step's
  `shots`; in the first cut the player's own shot was silent.

### 2026-11-29: The stance pose is fitted to the simulation, and a lean rolls about the ground under the pelvis

M6, the maths of a skinned character's pose (`gamecraft-render/src/pose.rs`), built on the CPU
until VisionCraft skins (`design/animation.md`, *The pose of a skeleton*).

- **The simulation is authoritative, and the pose is fitted to it.** A character's file gives
  a stand, a crouch and a prone pose as one-key clips; the posture picks and blends between
  them, and the body is then scaled to the character's height, shifted so that the top of the
  head is `upright` times the height over the feet, and its legs are solved back to the feet
  the clip planted. Chosen over trusting the clips as they come: a hit volume and a visible
  body that disagree is a visible bug and a fairness one, and so the oracles tie the two at
  each of the nine notches (within 3 cm) whatever an artist authored. The shift goes up only
  as far as the legs reach (never a floating body), down as far as they fold, and no further
  down as the body lies; what cannot be reached is in a report, and said once at load beyond
  0.2 m.
- **The top of the head is a sphere.** A point on the head's axis is its height standing and
  loses it when the head tilts or the body lies; the centre and the radius, carried by the
  head's joint, give a top in every pose.
- **A fourth clip, `pose_prone_flat`, is optional.** The plan's three clips cannot show both
  prone notches: flat and up on the elbows differ by the body's posture, not by a shift (a
  shift down would sink the body into the ground). With the clip both notches are exact;
  without it prone flat is drawn from `pose_prone`, 0.18 m higher than the simulation says,
  under the warning.
- **How far the body lies is read off the pelvis, not off a threshold.** The simulation's
  `reach` begins at the lowest crouch; switching the rules for a lying body on there would make
  a body pop half a metre along the facing as its stance passes the notch. The pelvis of the
  blended pose says how far it lies (0 upright, 1 flat), and the eyes going to the simulation's
  `reach`, the body not sinking and the lean fading all follow that share.
- **A lean rolls the body about the ground under the pelvis, and the head stays level.** The
  simulation moves the shoulders and the eye 0.35 m sideways without dropping them. A roll at
  the waist, the plan's first thought, would lower the head 27 cm at a full lean standing tall,
  where straight legs cannot make it up; a roll about the ground under the pelvis lowers it
  8 cm there and not at all at the other notches, shifts the pelvis as a leaning person's does,
  and the legs are solved back to the planted feet (the body comes 3 cm lower so that the foot
  of the raised hip reaches). The shoulders move no more than 60 % of their height, so a lying
  body hardly leans.
- **The feet are planted on the line between two key poses' ankles.** Legs blended joint by
  joint between prone and crouching swing through the ground; the knees then follow a two-bone
  solve, and a knee that would still go through the ground bends the other way.
- **Nothing is hashed, and the renderer still does not see the simulation.** The pose is a
  function of the clips and of the posture handed over as plain numbers (`Motion`); a run that
  poses every tick hashes as one that never does. `gamecraft-sim` is a dev-dependency of
  `gamecraft-render` for the oracles only: one line in `Cargo.lock`, no root manifest change,
  and `cargo xtask layers` does not count dev-dependencies.
- **Not yet:** drawing it (VisionCraft's palettes), the renderer evaluating the pose per
  frame, the joint names a pack declares, the feet on terrain (stage 7).

### 2026-11-29: A character's locomotion clips are found by name, with eight directions and a declared speed

M6, stage 5 (`gamecraft-render/src/locomotion.rs`), pure on the CPU until VisionCraft skins
(`design/animation.md`, *Clips by name and the locomotion graph*). What the plan left open,
chosen so a pack's files can be written against it:

- **The clips are named by what they are** (`idle`, `walk`, `run`, `crouch_idle`,
  `crouch_walk`, `prone_idle`, `crawl`, and optionally `turn_l`, `turn_r`, `jump`, `land`), as a
  weapon's `fire` and `reload`. A missing clip falls back along a chain and is said once per
  asset; the last resort is the stance pose, never a clip of another band's posture unless the
  plan's chain says so (`crouch_walk` to `walk`). Chosen over a declared list in the file: a
  file that names its clips this way needs no other declaration, and an agent reading
  `asset.list` sees at once what a character can do.
- **The eight directions are suffixes**: `walk`, `walk_forward_left`, `walk_left`,
  `walk_back_left`, `walk_back`, `walk_back_right`, `walk_right`, `walk_forward_right`. The
  plan named three of them; the diagonals follow the same words. The body faces where the
  simulation faces it, so these are strafes and back-steps, and one clock per clip family keeps
  the directions in step.
- **What the file says of a clip is in `extras.gamecraft`**: `speed_mps`, the speed it was
  captured at (the playback rate is the simulation's speed over it, clamped to 0.5 and 2), and
  `loop`. A clip without them plays at its own rate. The reader reads no extras yet; the host
  hands them over.
- **Clips are in place, and the root is never followed.** The simulation moves the character.
  A looping clip whose root travels is said, not corrected: making a clip in place is the
  asset pipeline's job, and a linear strip would guess at the sway.
- **The graph has a state per band and mode, bridged by a crossfade of 0.2 s** (the plan's 0.15
  to 0.25); a still character turns in place above 60 degrees a second and goes on to 30;
  0.05 m/s is still (the simulation's own `MOVING_SPEED_MPS`); the bands are the simulation's
  own. Walking and running are two states, so the crossfade is the speed axis of the plan's
  two-dimensional blend and a sprint does not pop.
- **The posture goes on top of a clip, planting nothing.** A walking leg cannot be pinned, so
  the stance pose's shift and leg solve are not applied to a clip's pose; its lean, look,
  lying shift and height are (`Skeleton::in_posture`), and how far the clip's head then is from
  where the simulation has it is said at load. Nothing is hashed.

### 2026-11-29: The far levels of a project are cooked to its cache

The merged meshes of the far levels (a cell's, a block's of the horizon level; *A far cell is one
item*) were built in memory at every open: a share of the first scene's cost, not most of it (in
release on a software adapter, on a generated project of 300 000 entities the first scene is
9.4 s cold and 8.1 to 8.6 s warm with the cache; on the bench town of 300 000 boxes 2.5 to 3.4 s
and 2.1 s: the rest is the uploads, the near items, the roads and the terrain, not the merge).
They are derived data, so a host that has a folder keeps each level as a
file and the renderer loads it instead of merging again (`gamecraft-render/src/renderer/far_cache.rs`
for the format and the key, `gamecraft-automation/src/far_cache.rs` for the folder).

- **The folder** is `worlds/<world>/far-levels/cache/` in the root pack's folder, beside the
  terrain tile cache, with a `.gitignore` of `*`: `cell_<x>_<z>.bin` for a cell of 128 m and
  `block_<x>_<z>.bin` for a block of 4 by 4 cells (its coordinates on the grid of blocks). Files
  are kept when the project's folder is inside the write root or the host owns its files (the
  command line, unless `GAMECRAFT_NO_CACHE=1`), and by a window that opened the project folder
  itself (`gamecraft PROJECT`): it owns the project, while its automation writes nothing else
  there. A world file (no project) and the browser keep nothing. Deleting the folder loses
  nothing: the levels are merged again.
- **The key of a level is a hash of what it is merged from**: every entity of the level as it is
  placed for the merge (a shape's matrix, kind and colour; a model's matrix, asset and the nodes
  its mounts hide) and a hash of the bytes of every model file handed over. An edit in the cell,
  another colour, a reimported model or another set of hidden nodes is another key: the file is
  ignored and the level merged again and kept again. Chosen over the content hash of `hlod.rs`:
  that one mixes in the assets revision, a count of one run, and is made before anything is
  placed; the placed sources are exactly what the merge reads, so nothing can change a merged
  mesh without changing the key. The take-over distance is no part of it: it says when the meshes
  draw, not what they are.
- **A file is used only when it is whole**: its magic, its format version, the level it names
  and its key, its lengths against its bytes, finite numbers and indices that point at its
  vertices. A missing file or one of another content is no event (an edit makes it so); a damaged
  one is merged again and said of among the renderer's problems. There is no checksum over the
  meshes: the host writes a file whole (a temporary file and a rename), and a bit that rots in a
  position shows in one far cell until that cell's content changes. A file over 1 GB is neither
  read nor kept.
- **A model's part is named by its asset and the material's place among that model's materials**
  (one per prim of its file): the renderer's material ids are of one run.
- **Nothing is read that no frame needs.** The renderer asks for a level's file just before it
  would merge it: the cells' at the sync, a block's the first frame it takes over, as the lazy
  merging stands; a cached block is simply made sooner. Nothing reaches a simulation, and the
  picture is the same without the cache, cold and warm, byte for byte
  (`gamecraft-render/tests/far_cache.rs`).
- **The format** is little-endian: the 8 bytes `GCFARLVL`, the format version (u32, now 1), the
  kind (u8: 0 a cell, 1 a block), x and z (i64), the key (u64), the number of parts (u32), then
  each part: its kind (u8: 0 a colour, then its bits as three u32; 1 a model's material, then the
  asset's byte length (u32) and name, and the material's place (u32)), its vertices and indices
  (u32), and the positions, normals, texture coordinates and indices as f32 and u32. A file of
  another version is not read. Plain arrays, no serde: the cooked world's postcard is for data
  that describes itself; this is the GPU's own layout, read straight into vectors.
- `project.open` answers `far_levels: {cache, writable, files}` and `view.render`'s
  `stats.far_levels` says `{loaded, merged, written, damaged}`: what became of them. A window
  does not say it in a line; its first frame's time is the sum.

### 2026-11-29: A body has hit zones, plates take their thickness off the zone, and a round goes through tissue by its own depth

Realism first (the owner: "as real as possible"): until now a character was one scalar health
with a flat `armor`, a hit anywhere the same, and no plate stopped a round. Wanted: zones,
plates on the currency of *Materials* and a tissue rule, as the ballistics research of that day
proposes at concept level. Decisions (M5 step 3, `design/ballistics.md`, *Bodies*):

- **Two components, opt-in, so nothing that exists moves.** A `hit_zones` component and a
  `plates` component; a character with either has hit zones, one with neither is hit as one
  volume with the damage it always took, to the bit: every pinned hash and every file text stay.
  Chosen over fields of `character` (46 full struct literals in 30 files for a field of
  `shape`; the same for `character`) and over making zones the default (the brief's own rule: a
  zone that always applies would move every hash, and that is a re-pinning milestone).
- **Zones are capsules in the body's own frame, by the posture.** The capsule a shot is tested
  against first stays the broad phase (`Posture::capsule`: standing, crouched, lying along the
  facing, leaning); a zone is a band of the body's length (sole to crown) with a radius and an
  offset as shares of the body's radius. The simulation follows r10's posture and never the
  drawn skeleton (M6). Where the body is too short or too thin for a zone its radius shrinks to
  what the capsule holds. **The capsule's outline alone is not a hit**: over a shoulder or beside
  the head the round goes on (a miss, as it would be), where a character without zones is hit
  there as before.
- **Eight default zones**, stated with shares, multipliers, two thresholds and four limbs: head
  (x4, down above 80 J), thorax (x1, down above 2500 J), abdomen (x0.9), pelvis (x0.8), arms
  (x0.6) and legs (x0.6). A pack replaces a default by name or adds a zone. The thresholds are
  tuning: 80 J downs by the head's rule where health alone (100, x4) would need 500 J.
- **A plate is a shell of a material over a zone, and it takes its thickness off the zone.**
  `facing` is front, back, left, right or all around (a helmet); the material's rule of
  *Materials* says stop, through or ricochet, with pn's draws. A stopped round costs a stated
  tenth of the damage (`BLUNT_SHARE`), no zone rule, no limb. That the plate comes off the zone
  rather than sitting outside it keeps the body the size of its capsule in every posture, so
  the broad phase never misses a plate.
- **Tissue by the round's own depth, linear in the path.** `launcher.tissue_depth_m` (M855 0.25,
  M43 0.60, M80 0.65: the gelatin depths): a round leaves `energy * path / depth` in each zone it
  passes, stops where the paths add up to its depth, and brings what is left into the next body
  (the depth left is state of the projectile, hashed only once it is less than the depth). Energy
  per front is the wrong currency for tissue (the research: two rounds of equal energy per front
  stop at 0.23 m and 0.60 m); Poncelet is the extension to take if play says a heavy slow round
  should go deeper than a light fast one. A round without a depth stops in the first zone. After
  tissue a round tumbles, as after a wall.
- **Limbs, and the worse one decides.** A limb's zone lowers that limb's function by the share of
  the round's depth spent there; the worse arm multiplies the dispersion by `1 + 2 * loss` and
  takes the aim below half (a rifle is held with both hands), the worse leg multiplies the speed
  by `1 - 0.75 * loss`. The functions are simulation state, hashed under a mark written only when
  a limb is wounded; `sim.state` lists them only then. Nothing raises them yet.
- **Events name the zone.** `hit` gains `zone` and `plate`, `penetrate` gains `zone` (one per
  zone passed through a body; `material` is left out there: a body is not a material), `down`
  gains `zone`. Triggers take them as ever. No bleed-out in this step: a wound costs what the
  round left, once.
- **Stated numbers that are tuning:** the default table, 0.1 for the blunt share, 2 and 0.5 for
  the arms, 0.75 for the legs, 16 zones and plates met in one body, 0.2 m for the thickest plate.

### 2026-11-29: A round goes through a material by its energy per front; the ground and a body stop it

Realism first (the owner: "as real as possible"): until now the first thing a round met ended its
flight, so a board of drywall stopped a rifle round like concrete. Wanted: what a wall, a door, a
car door and a sandbag do to a round, with numbers a pack can tune. Decisions (M5 step 2,
`design/ballistics.md`, *Materials*, from the ballistics research of that day):

- **One number does the work: a penetration resistance in megapascals.** The energy a round
  leaves behind per metre of its path and per square millimetre of its front, the strength term
  of the classic penetration equations taken alone. `e = E * k / A` against `R * s`: four
  multiplications and two comparisons, no transcendental function, the same bits on every
  platform. Chosen over per-class tables ("penetration power against class", as Squad and Tarkov
  do: cheap but opaque, and they cannot say that a car door is not cover while a sandbag is) and
  over Poncelet with its inertial term (better for soil and tissue, but it needs `exp` and `ln`:
  the extension to take if the sand numbers feel wrong in play, with a density as its second
  field; a material's `density_kg_m3` is carried for it and for what a pack weighs, and nothing
  reads it yet).
- **A per-round `penetrator` for hard materials.** Against steel, mass per front says more than
  energy per front: the light 5.56 does no better against plate than the heavier 7.62 although it
  carries more energy per front. One factor per round, 1 for a lead-core ball round, fitted to
  what is published about steel plate. A pack may later give the factor per material.
- **Energy is the wrong currency for tissue.** In gelatin two rounds of equal energy per front
  stop at 0.23 m and 0.60 m. A body is not a material here: a round stops in a character as it
  always did. M5 step 3 gives bodies hit zones, plates as materials on the same currency and a
  round's own depth in tissue.
- **Materials are document data, not a field on every shape.** A `materials` table by name; a
  `material` component on an entity (chosen over a field of `shape` and `model`: one declaration
  covers both, and `entity.set_component` changes what a wall is made of on a running world);
  `extras.gamecraft.material` on a collider node of a model asset, handed over with the parts
  (as their boxes are); `material` on the terrain. A world that names none writes the text it
  always did and keeps its hash: the table is skipped when empty, the fields are written only
  when set, and the round's `turns` and the parts' materials enter the hashes under marks of
  their own, only when there are any. A name the world does not have is an error that lists the
  ones it has (a typo in a layer file), except on an asset's node, which is not the document's
  to check: there the round stops as no material would and the event says the name.
- **The chord is the path through the solid.** The ray that finds the hit also says where it
  leaves (`Cut`): a box met at 45 degrees costs 1.41 times its thickness, a sphere or cylinder
  by its two roots. The round goes on from the exit in the same substep, with the length it had
  left. At most 128 surfaces in one substep and 256 in a flight, the next stops it: a bound, not
  a loop, and a round's casts are capped whatever a pack makes its layers.
- **Ricochet by the angle between path and surface, deflection and upset after a layer.** Below
  a material's angle the round keeps its speed along the surface and a fifth of the rest, turned
  by a seeded cone; the scatter is mirrored so it never turns back into the surface. A round
  that went through a layer is turned by `deflect_mrad_per_m` times the path (at most 10
  degrees) and tumbles from then on with 0.4 of its ballistic coefficient (a tuning value; the
  usual guess). The draws are forked by a label, the round's id and its number of turns.
- **No command for the table yet.** The table comes with a world's layers or a prefab and
  `world.inspect` lists it; `material.set` and `material.remove` are a small follow-up, with the
  check that no surface names a material still in use. (Done 2026-12-07: the decision of that
  day, *The materials table is edited by commands*.)

### 2026-11-29: The window asks the adapter for its real buffer limits

The top view of a real-place map of 528 000 entities failed on the showcase machine: `In
Device::create_bind_group, label = 'gather': Buffer binding 2 range 268435456 exceeds
max_*_buffer_binding_size limit 134217728`. The window asked for `..Default::default()`
limits, which are wgpu's (a 128 MiB storage binding) on every adapter. The bind group is
VisionCraft's, which binds its gather buffer in one range; its fix (binding in ranges) is asked
from VisionCraft. GameCraft's part:

- **The window asks the adapter for its real buffer limits.** `wanted_limits`
  (`apps/gamecraft/src/app.rs`) starts from `wgpu::Limits::default()` and sets `max_buffer_size`,
  `max_storage_buffer_binding_size` and `max_uniform_buffer_binding_size` to what the adapter
  reports (`wgpu::Adapter::limits`), and nothing else. Each is taken as the adapter has it,
  above the default or below: an adapter is asked for nothing it lacks, so it still gives a
  device (the rule of `wanted_features`). The larger of the default and the adapter's value was
  not taken: on an adapter below a default it asks for what the adapter lacks, and the window
  gives no device, as before.
- **Every other limit stays at the default.** The renderer's bind group layouts, its texture
  sizes and its workgroup sizes are built against the defaults; limits followed per machine (8
  bind groups on Vulkan, 32 768-pixel textures) would let a world pass on one and fail on the
  next.
- **In the browser nothing changes yet.** wgpu's WebGPU backend sends no `requiredLimits` to
  `requestAdapter`, so the adapter reports the browser's default limits and the device keeps
  them. Raising them there is a request to the adapter before the device, not taken here.
- **The headless device is VisionCraft's.** `headless_gpu()` calls `vc::headless_device()`,
  which takes no limits and asks for the defaults: a picture of a large world drawn offscreen
  keeps the 128 MiB binding until that API takes limits (asked from VisionCraft with the bind
  group).

### 2026-11-29: A character held back steps up onto the step its circle meets, and keeps that edge

A two-storey house of a real-place map failed its walk at five of six places along a street.
The first floor's slab stood one capsule radius beyond the face of the last tread but one:
three risers above the tread the walker stood on, so a wall from there, and two risers above
the next tread, so a step from there. The walker was lifted onto a step only once its centre
was over it, so the slab held it exactly at the next tread's face, and the rounding of each
placement decided whether it climbed. Decisions:

- **The step-up is tried when a solid holds a grounded character back.** The push out of the
  solids comes first, as before. When it moved the character and the circle at the place the
  character wanted to go meets a step (a box or a cylinder above its feet and at most
  `STEP_HEIGHT_M` above them, whose body the character overlaps where it stands), the character
  is lifted onto the lowest of them. As the step-up of the engines that sweep a capsule: tried
  when the move is blocked (`design/physics.md`, *Characters stay ours*).
- **The clearance is the whole capsule's, after the lift.** A step counts only when no solid
  pushes the circle once the character stands on it. A ceiling over the step, or the solid that
  held the character when it is still a wall from up there, refuses the lift: the character
  stays where the push left it.
- **A character is not lowered off the top its circle still rests on into what pushes below.**
  The ground under the centre is what it was; it would lower the stepped-up character back to
  the tread it came from while its circle is on the step's edge and a solid is in the way below.
  It stays on that edge until its circle leaves it or the ground under its centre comes up to it.
- **Why not lift a character as soon as its circle meets any step.** That is nearer to a swept
  capsule, but every walk onto a low box would start up to a radius earlier and walk beside a
  kerb would climb it, and every pinned hash of such a walk would move. Here only a character
  that was held back changes its course: a world without such a step keeps its hashes
  (`gamecraft-sim`, `tests/stair.rs`).

### 2026-11-29: GameCraft pins VisionCraft by release tag

`visioncraft-render` and `visioncraft-flora` are pinned to one release tag of VisionCraft in the
root `Cargo.toml`: `tag = "v0.1.0"` (its first release) from this day, `tag = "v0.1.1"` from
2026-11-30; before, they were pinned to a commit of its integration branch, `rev = "cf8993a"`,
from 2026-11-18. One tag for both crates, moved on purpose, as the rev was
(`docs/development.md`, *Updating VisionCraft*). The move to the first release is the occasion;
the rule stands for the next ones.

**Why.** A release has a name that a person finds again and GameCraft's release notes can
cite (the release pipeline reads the pin from the manifest for them). A commit of an
integration branch is neither. Reproducibility does not rest on the tag staying where it is:
`Cargo.lock` records the commit the tag pointed at when the lock was written
(`?tag=v0.1.0#2e435e64`), a `--locked` build uses that commit, and nothing moves until the pin
is changed and the lock regenerated. Between two releases VisionCraft goes on changing on its
branch: GameCraft takes the releases, not every commit, so each move is one gate and one
comparison of the test pictures with those of the release before.

**What follows.** A branch that needs a VisionCraft change which is not released yet may pin a
commit (`rev`) of VisionCraft's integration branch meanwhile; what is merged into `main` pins a
tag. The move to `v0.1.0` changed no line of Rust in GameCraft: every API change between the two
revisions is additive (`TerrainLayer::detail` with `TerrainDetail`; five `PalmParams` fields,
whose defaults keep every existing species as it was; `FlowerShape::Bunch`,
`BarkPattern::LeafBases`; new species). What the lock changed besides the two crates is in the
commit that moved the pin.

### 2026-11-29: Scripting: Rhai behind a facade; a script is a rule that answers events with commands

**Decided by the orchestrator for the developer** (who delegated the implementation decisions
on 2026-11-29; the three forks below were his to settle and are taken as the research
recommended):

1. **The language family is Rhai's** (Rust-like), for people who write rules by hand; agents
   write it as well as any. Lua was the alternative: through `mlua` it is C, and in the
   browser it needs a WASI runtime and Wasm exceptions in the page, which fails "a milestone
   with something to see is done when it runs in Chromium".
2. **A pack carries no compiled code in M5**: no WebAssembly module. Text files are the
   source (2026-11-18); a compiled module would need a reproducible build, a content hash in
   the document and a licence record before the first one lands. The WebAssembly tier stays
   an option for hot code, only if measured need (step 4 of the scripting model).
3. **The trust model**: a mod is untrusted code that runs in the game's process behind a work
   limit, data caps and a registered API, not behind an operating-system boundary.

**The engine's standards for it:**

- **A script is a rule that answers events with commands**, and it keeps no state of its own.
  It runs where triggers run, never in `gamecraft-sim`: in the session, after a tick, for
  each event in order, among the triggers of that event in id order. It sees the event, the
  variables and read-only functions over the running world; it answers with commands that run
  as one transaction, reported as a trigger is (`fired`, `trigger_errors`). Its memory is
  variables and components of the document, so the static hash covers it, a pack can layer it
  and the journal replays it without recording it.
- **Step 1 is expressions** (`design/scenarios.md`, *Expressions*): the `if` of a trigger and
  the parameters of its commands take the text of an expression, through one facade
  (`gamecraft-engine`, `src/expr.rs`). Rhai's maths package is left out: its sines, powers
  and logarithms call the platform's library, against rule 3; every transcendental function
  of the facade is one call of `gamecraft_math::Portable`, `**` is refused, and a
  `gamecraft-wasmcheck` scenario (`expressions`) pins the bits natively and in the browser.
- **The limit is work, never time**: a number of operations with a name
  (`MAX_EXPR_OPERATIONS`), a depth, a string size and a count of items; over a limit is an
  error that names the trigger and the expression, never a hang. The source is capped by the
  file format (`MAX_EXPR_CHARS`).
- **Errors are sentences** that name the trigger, the expression and the place (line and
  column); `expr.check` parses a text and lists what it uses before a tick runs it;
  `trigger.add` refuses one that does not parse. A result that is not finite is refused at
  the boundary. Never crash: the last-resort guard stays around dispatch, and `panic_hunt`
  runs hostile expressions while playing.
- **One exact version of the dependency**: `rhai = "=1.27.0"` in the root `Cargo.toml`,
  without its default features (no runtime random source for its hash seed, so the browser
  build is deterministic) and without functions, modules, closures, the clock or custom
  syntax; a bump is a deliberate change, as the VisionCraft release tag is, and re-pins the
  scenario.
- **Out of step 1**, for the steps after: statements and loops, a `scripts` list in the
  document, an operation budget per tick shown in `sim.state`, a `tick` event, and script
  files of a pack brought into the document when the project opens.

**Why not the alternatives.** Rules as data only cannot react beyond what a comparison sees;
scripts in the simulation would put a runtime on every target, let a mod change what moves
next behind the tick, and make the journal record script calls.

### 2026-11-28: A scattered copy lies on its ground with its yaw about its own up; the lean is capped, then scaled

`entity.scatter {align: "slope"}` existed since 2026-11-27 and was refused, because an entity
could only turn about the vertical. With the full orientation (the decision below) rocks,
debris and bushes can sit flush on a hillside.

- **The lean is the ground's; the yaw is the copy's.** A copy's +Y is put along the normal of
  the terrain triangle it stands on, and its drawn yaw (`rotation_range`) is then a turn about
  that axis, as a yaw is a turn about +Y for an upright copy. So the lean does not depend on
  where the copy faces: two copies at one spot with different yaws sit alike on the ground and
  differ by a spin only, and with `random_rotation: false` the copies on one triangle of the
  ground have the same three angles, to the bit. **Consequence:** on a slope `rotation_y_deg`
  in the file is the yaw of the turned copy as `Orientation::of_quaternion` reads it (the turn
  about +Y that comes first in the document's order), not the number drawn from
  `rotation_range`; turned back into the frame of the ground (`Orientation::relative_to`),
  the copy has that drawn yaw and nothing else. The alternative, a yaw about world up first
  and the lean in the copy's own frame (the heading stays and `rotation_y_deg` keeps the
  drawn number), was not chosen: there the pitch and the roll that express one lean change
  with the heading, and it is a yaw about world up, not the turn about the normal that was
  asked for. It would be a small change in `Orientation::leaning` (the up axis read in the
  yawed frame: a pitch and a roll from two `atan2`).
- **Two limits.** `max_tilt_deg` (0 to 90, 30 unless given) is the most a copy leans from
  upright: on steeper ground it leans that many degrees, straight downhill (the horizontal
  part of the normal points downhill). `align_strength` (0 to 1, 1 unless given) is how much
  of that lean it takes: 1 flush, 0.5 half the slope, 0 upright. The cap comes first and the
  strength scales what is left: on a 20 degree slope, a cap of 10 and a strength of 0.5 lean
  5 degrees. With `align` "up" or none, the two are refused, as `rotation_range` is with
  `random_rotation: false`: they would be ignored without a word.
- **Where the normal comes from.** The same four corner heights the slope limit already reads
  (`Edit::ground_or_none` of the world before the command, the triangles of the height field),
  so whatever levels the ground is followed without a second source, and a copy never leans
  to another ground than the one it stands on. A template with a `character` is refused with
  `"slope"`: a character stands upright.
- **How it is computed.** The lean angle is `min(tilt, max_tilt_deg) * align_strength`, the
  tilt `atan2` of the normal's horizontal part against its y; the leaning up axis is
  `cos(lean) * up + sin(lean) * downhill`; the lean is the shortest arc from +Y to it and the
  yaw a turn about it, two quaternions whose product is read back as the three angles. `+ - *
  /`, `sqrt`, `hypot`, `atan2` and `sin_cos` through `Portable`, nothing else. The scenario
  `scatter-slope` of `gamecraft-wasmcheck` hashes the three angles of every copy (flush,
  capped and half, upright, and on flat ground), natively and in wasm bit-identical.
- **Flat ground is upright, to the bit.** A lean of 0 gives `Orientation::yaw` of the drawn
  yaw, with no pitch and no roll in the file, so `align: "slope"` on flat ground is `align:
  "up"` and no pinned hash moved.
- Chosen over the smoothed vertex normals (a copy would float over a break of slope),
  skipping the spots steeper than the cap as `max_slope_deg` skips them (the cap asks for a
  lean, not for an empty spot), and a strength that blends the vectors (half the tilt is the
  angle halved, not the sine).

### 2026-11-28: Controls are data: actions, bindings, layered defaults

The owner asked for controls as rich as a military simulator's, all rebindable (M10, pulled
forward). The window's keys were hard-coded (`Key`, `Action`, `Controls` matching key codes).
Decisions (`design/controls.md`):

- **Named actions, bound in a map.** An action is a button, a held axis or a relative axis,
  with a label, a group and who acts on it (`sim.input` or the window). A binding is a device
  input by a physical name (`KeyW`, `F1`, `WheelUp`, `PadSouth`), optional modifiers, a
  trigger (`press`, `release`, `hold`, `toggle`, `double_tap`, `long_press`) and, for an axis,
  a scale. A binding with modifiers wins over the same input without them, and two actions on
  one input are a conflict that is reported, never overwritten.
- **Three layers, the top one that has an action giving its whole list.** The engine's
  defaults (today's keys, so nothing moves), a pack's `controls.json` (a game sets its own),
  the user's own overrides. The first time the user touches an action its list starts as a
  copy of the one below: one binding moves nothing else, and a list the user touched is
  theirs as a whole until they reset it. The alternative, additions and removals over the
  layers, keeps a pack's later changes flowing through, at the price of a file that says less
  plainly what an action is bound to; a game's own menu reads better from whole lists.
- **Pure data and logic in the engine (L3), the files and the commands in the host (L4).**
  `gamecraft-engine::controls` holds the actions, the layers, the file and the resolver that
  turns device events and a time into levels, edges and values: no device, no file, no clock,
  so every trigger is tested with a fake clock. The map is the *host's*, not the document's
  (how a person at this host plays): never written into a world, never hashed, never in a
  journal. So `input.actions`, `input.bind`, `input.unbind`, `input.reset` and
  `input.conflicts` are host commands like `file.*` and `view.render`, and they reach a window
  over its control channel; engine commands would have had to live in the session, where they
  do not belong, or to grow a scope of their own.
- **New actions are in the map before the simulation knows them.** `reload`, `crouch`,
  `prone`, `stance_up`, `stance_down`, `stance_adjust`, `lean_left`, `lean_right`,
  `lean_adjust` and `free_look` are actions now; their values are passed to `sim.input` only
  when its spec lists the field, so this step works on its own and the simulation (r10) adds
  the fields when it implements them.
- **The user's layer is kept by the window**: natively in the config folder
  (`$XDG_CONFIG_HOME/gamecraft/controls.json`), in the browser in the page's local storage; a
  file that cannot be used is told once and the defaults stand for it. No new dependency for
  the config folder: the two environment variables are read directly.

### 2026-11-28: A red dot is a collimated reticle drawn on the sight's axis; no screen crosshair is needed

Found while playing (2026-11-28): a realism-first game switches the screen crosshair off
(`view.crosshair: false`), and then the red-dot sight on the rifle shows no dot at all, so nothing
can be aimed. Wanted: the dot of the optic itself, where a real one is. Decisions:

- **The model declares it**, in `extras.gamecraft.reticle` on one node at the centre of the lens
  whose -Z is the sight's line: the dot's shape, its radius in minutes of arc, its colour and
  brightness, and the clear radius of the lens (else the node's scale). Chosen over a component on
  the entity (the dot is a property of the optic's model and travels with the attachment; nothing
  of it is world data a command edits) and over a convention without a declaration (a radius and a
  colour cannot be read off the geometry).
- **It is drawn data.** Nothing moves in the simulation for it and nothing of it enters the state
  hash. It is read with the sockets in the walk over the model, listed by `asset.list`, and a bad
  field is a warning that names it, as a broken socket declaration is.
- **It is collimated.** The dot appears where the sight's line meets the far distance, for any eye
  within the lens: the eye moving behind the lens does not move the dot (no parallax), and out of
  the lens it is gone. Chosen over a dot painted on the lens (it would slide over the target with
  the eye) and over a ray from the camera (it would aim where the player looks, not where the
  weapon points).
- **It is hidden as the lens is.** The point is depth-tested on the lens's plane: what stands
  between the eye and the lens hides it, what is behind the lens does not.
- **The crosshair stays a rule of the world.** A game whose optics draw their dot needs none; one
  with iron sights only may keep it.

### 2026-11-28: An entity's orientation is three angles in degrees: yaw, then pitch, then roll

Migration step 2 of M4 (`design/physics.md`): dynamic bodies tip and roll, and a tipped crate or
a ramp a game master places needs the tilt in the document before anything can move it.

- **Two fields beside the yaw.** `pitch_deg` and `roll_deg` after `rotation_y_deg` on an
  entity: -180 to 180 each, default 0, written only when they are not 0. A world file without
  them reads, writes and hashes exactly as before, and every pinned hash stayed (the seven
  `wasmcheck` scenarios, 247 hashes, bit-identical natively and in wasm). A character stands
  upright: pitch and roll on an entity with a `character` component are refused, naming the
  field.
- **The order is intrinsic: yaw, then pitch, then roll.** A turn about +Y by the yaw (0 faces
  north, -Z; counter-clockwise seen from above, as it always was), then a turn about the
  entity's own (turned) +X by the pitch, then a turn about its own (twice turned) +Z by the
  roll, each positive by the right-hand rule. So a positive pitch raises the front, and a
  positive roll tips the top towards the entity's left. This is the order of glTF tools and of
  `glam::DQuat::from_euler(EulerRot::YXZ, yaw, pitch, roll)` (angles in radians), and it keeps
  what every world of before means: with no pitch and no roll it is the yaw alone.
- **The quaternion.** q = q_y(yaw) · q_x(pitch) · q_z(roll), with q_a(θ) = (axis · sin θ/2,
  cos θ/2), the product applied to a point from the right: q_z first. Written out, with c_a =
  cos(a/2) and s_a = sin(a/2): x = c_y s_x c_z + s_y c_x s_z, y = s_y c_x c_z − c_y s_x s_z,
  z = c_y c_x s_z − s_y s_x c_z, w = c_y c_x c_z + s_y s_x s_z. That `[x, y, z, w]` is what a
  glTF node's `rotation` holds and what VisionCraft's instance transform takes, as the
  renderer's `placement` builds it: scale along the entity's own axes, then this turn, then a
  move to the base. GameCraft computes it in `gamecraft_math::Orientation` through
  `Portable` (libm), so a document gives the same bits on every platform; an upright entity's
  quaternion is exactly `DQuat::from_rotation_y(yaw)`, the one the renderer always used.
- **One type, two paths.** `Orientation { yaw_deg, pitch_deg, roll_deg }` turns points, gives
  the quaternion, composes with a child's relative turn and reads angles back from a
  quaternion (yaw in 0 to 360, pitch in -90 to 90, roll in -180 to 180; at a pitch of exactly
  90 the yaw and the roll are one turn and the roll reads as 0). An orientation without a pitch
  or a roll takes the sines-and-cosines paths every consumer had before (the same products, to
  the bit): the solids, the rays, the spatial index, the colliders of models, the outlines of
  roads and water, the cable points, the entity's model frame, the renderer's placement and the
  cell hash of the far levels. Only a tilted entity takes the quaternion paths.
- **What follows the tilt.** A shape, a model with its attachments, a plant, a cable's points
  and a decal are drawn and met where the three angles put them. A ray is cut by a box turned
  any way, in the box's own frame; a tipped box is solid by its eight corners: its outline on
  the ground is the convex hull of their x and z, the push of a character's circle is circle
  against that outline, and the column of the box under a point (its lowest and highest surface
  there) decides what is a step (at most `STEP_HEIGHT_M` above the feet, and then the character
  stands on that surface, so a ramp is walked up) and what is a wall (part of step 5 came
  early, because a rolled wall had to stop a walker where it stands). The index takes the
  smallest box around the corners. A cylinder or a sphere turned by a tilted entity is met by
  its own turned shape for rays and, for a cylinder, by the box around it for a walker; a
  sphere is the same ball wherever its centre is turned. A prefab's children follow the tilt of
  their instance (a derived child stays derived: its world angles are the instance's turn
  composed with the prefab child's yaw, placed again to the bit on reading); a child edited in
  its tilt writes `pitch_deg` or `roll_deg` in its `child_edits`.
- **What stays on the yaw.** A road, a water surface and a zone lie on the ground and follow
  the yaw only, as before; a `camera` component looks where the entity faces with its own
  pitch; a plant is hit by the engine's rays as the upright cylinder at its position; a
  character is upright by validation, and the simulation writes only its yaw, so the state
  hash per tick is byte for byte what it was.
- **Where else the two numbers go.** The cooked format is 4 (a `None` byte for each when 0);
  a project's layer files write them as a world file does, and its index has the columns
  `pitch_deg` and `roll_deg` beside `rotation_y_deg`; the content hash of a far level's cell
  takes them only when they are not 0. `entity.add`, `entity.set` and `prefab.spawn` take
  them, `entity.get`, `world.inspect` (as the file: only when set) and `sim.step`/`sim.state`
  report them. The project index and the `project.query` documentation list them.
- Chosen over a quaternion in the document (four numbers of seventeen digits against two of a
  few: a file would no longer read or diff), a matrix per entity (likewise, and it hides a
  scale), extrinsic x-y-z (not what modellers write, and a yaw would no longer come first),
  and letting a yaw be replaced by the general path everywhere (every pinned hash would move).

### 2026-11-28: A road can level the ground under it, as a layer derived over the terrain's own field

A road lay on the terrain as it was: across a slope its surface was a ledge, and on rough ground
it followed every bump, where every engine with a road tool levels the ground across the road's
width and blends back over a shoulder. Decisions:

- **An option of the road, off by default.** `road.flatten = {shoulder_m, max_cut_m?}` on the
  component (`road.add`, `road.set`; `null` takes it away). Left out it is not written, so no
  document, file text or hash changes. Chosen over terrain edits generated from the road (a
  `ramp` per segment): those would be results kept in the document, would follow a moved road
  only through a script, and a ramp has no cross-section.
- **One ground, two recipes.** The terrain builds its own field as before (`Terrain::build`);
  the roads that flatten are applied over it, in a fixed order, into the same height field
  (`World::build_ground`; `gamecraft-world/src/flatten.rs`, `ground.rs`). The simulation, the
  queries, the draped road surface and the renderer all read that one field, so they agree.
  Nothing of it is stored.
- **What one road does.** Its centre line is read every 4 m on the terrain's own ground and
  smoothed along the road (a triangular mean over 16 m each way, the ground mirrored beyond the
  ends, so a road that climbs keeps its slope to its end and two roads that meet end to end
  meet at one height). Across, the ground is exactly that height inside the footprint and blends
  back to the terrain over `shoulder_m` with a smoothstep; `max_cut_m` caps how far any sample
  moves. `+ - * /` and `sqrt` only: the same bits natively and in wasm.
- **Junctions by the tier.** The roads are applied from the lower tier to the higher, in id
  order on a tie: the road that draws on top also sets the ground, and its shoulder blends from
  what the roads below it made. Chosen over blending the profiles (kinks where three roads meet)
  and over junction patches (which need a road graph).
- **Rebuilds stay exact, tile by tile.** A session and a simulation keep the terrain's own field
  beside the ground, and only while a road flattens (`gamecraft_world::Ground`). A profile reads
  it at the centre line's stations wherever they are, so an edit makes dirty only the tiles the
  terrain's change touches and the zones of the roads that went and came, never a whole network
  of connected roads; a partial rebuild is bit for bit the whole build, which the state hash
  needs. A project's tile cache stays the terrain's own and a host levels a loaded field with
  `Ground::over`. A bake bakes the terrain's own field: the levelled ground would be levelled
  twice.
- **The work is capped where the grid is known.** A road may level at most
  `ROAD_FLATTEN_WORK_MAX` samples over its segments on the terrain's grid; `World::validate`
  refuses more, so a command that would make one changes nothing. An entity alone cannot know
  the grid.

### 2026-11-28: Releases are tags; the pipeline re-runs the gate

A release of GameCraft is an annotated tag `vMAJOR.MINOR.PATCH`; `vMAJOR.MINOR.PATCH-<label>.<n>`
is a pre-release. The tag equals `[workspace.package] version`, or is a pre-release of that
version (`v0.1.0-showcase.8` of `0.1.0`). The `release` workflow runs on the pushed tag:
`cargo xtask release-check` matches the tag to the manifest of the tagged commit and writes the
notes from the Conventional Commits since the previous `v*` tag, the gate of the `ci` workflow
runs again on that commit and without build caches, the binaries are built with a
`SHA256SUMS`, and one GitHub release is published only when all of that passed. A release tag
must be on `main`; a pre-release may be on any branch (`docs/releasing.md`).

**Why.** A tag is what another project can pin and a person can find again; a binary built
from a branch is neither. The gate that ran on a branch does not prove the tagged commit: the
tag may sit on a merge that no run checked. Running `ci.yml` again, as a reusable workflow
rather than a copy of its steps, keeps one definition of the gate. The tag equals the
manifest's version so that `gamecraft-cli --version`, the MCP server and the release's name
agree. Below 1.0 a MINOR bump may break and a PATCH never does.

**What follows.** The manifest's version is set and committed before a release is tagged.
Creating or pushing a tag and publishing a release are outward actions, each with the owner's
go; a dry run of the workflow (a dispatch with `dry_run`) builds and packages without
publishing. Every action the workflows use is pinned to a commit.

### 2026-11-28: Image paths are lowercase, as model paths are

Recorded when the owner accepted the doubtful resolutions of the merges into
`integration/showcase-small`: `feat/road-material` and `feat/decals` each defined
`is_image_path`, with opposite rules for the case of the extension, so one had to go.
Decisions:

- **One `is_image_path`, beside `is_model_path`** (`gamecraft_world::model`): a valid asset path
  whose extension is one of `IMAGE_EXTENSIONS` (`png`, `jpg`, `jpeg`), compared as it is written.
  `roads/asphalt.jpg` is an image path; `roads/asphalt.JPG` is not. The two definitions and
  their two re-exports of `IMAGE_EXTENSIONS` from one crate root were a compile error together;
  decals' stays.
- **As the model paths are.** `is_model_path` has taken `glb` and `gltf` in lowercase only since
  M0, and a pack's paths are part of its documents, which must open on every host. Chosen over
  road-material's rule of any case: a pack made on a system that matches file names without
  case (Windows, macOS) would name an image that a case-sensitive host (Linux, the browser's)
  cannot open, and nothing would say so until a picture lacked it.
- **The tests say the rule.** road-material's valid material names `roads/N.JPEG`, which only its
  own rule took, are `roads/n.jpeg` (`gamecraft-world`, `tests/road.rs`); decals' test that
  `a/b/c.JPEG` is not an image path (`tests/decals.rs`) stands as it was.

### 2026-11-28: An image asset's kind is `image`

Recorded with the decision above, from the same merges: decals' `PackAsset::kind()` was kept by
the textual merge and road-material's test pinned `file` for a road's image. Decisions:

- **`PackAsset::kind()` answers `image` for any image asset**, a road material's as a decal's:
  an asset that is neither a model nor a file of the texture store and whose path is an image
  path. `texture` stays for the files of `textures/`, `model` for a model and `file` for the
  rest.
- **Why.** A road's images are assets in their own right, as a decal's are: a file of their own
  under `assets/` with a licence record, counted by the entities that name them (`used_by`); the
  texture store's files are the models' shared images, counted by the models that refer to
  them. A listing has one kind per asset, and `asset.list`'s row said `model`, `image`,
  `texture` or `file` already. Chosen over `file` for a road's image: the same file was an image
  to a decal and a file to a road.
- road-material's test `a_road_s_images_are_assets_like_a_model_s_textures` now expects
  `image` (`gamecraft-automation`, `tests/assets.rs`).

### 2026-11-28: The engine plans a route over the mesh, the simulation walks it

M7 asked how a character gets from where it stands to the point of an order over the
navigation mesh (`design/navigation.md`, *Who walks the mesh*). Decisions:

- **The engine plans, the simulation walks.** The simulation and `gamecraft-nav` are both L2 and
  a crate depends only on lower layers, and the tiles live in the engine's cache; a path found
  per tick through a host would make the simulation depend on the host and on how it steps. A
  behaviour's `path: "nav"` asks for it; the engine hands the simulation stretches of corners
  after `sim.start`, after an order, and after an edit that touches the way; the simulation
  follows them corner after corner and hashes them, so a replay gives the same state.
- **Opt-in, with a straight line as the fallback.** A world that does not ask keeps its text,
  its walking and its hashes; without ground there is nothing to plan over and the character
  walks straight; a patrol with no way holds and says why.
- **Corners are reached within 0.25 m.** The corners of a path lie where the mesh kept the
  character's disc just clear; arriving at a corner from a metre away would cut it into the
  wall. A point of a route counts as reached within a metre, as a straight patrol's does.

### 2026-11-29: Steering towards what moves is asked for by the simulation, planned between the ticks

M7 asked for steering towards what moves and local avoidance (`design/navigation.md`, *Steering
towards what moves* and *Local avoidance*). Decisions:

- **Asked for by the simulation, answered by the engine, a tick at a time.** A fighter's goal
  moves every tick, so a route planned once per command is stale within a `sim.step`. The
  simulation still never sees the mesh (both are L2): it lists what it wants (`Sim::wanted`,
  not hashed), the engine plans after each tick and hands the way over (`Sim::set_steer`,
  hashed under its own mark). The same commands over the same ticks give the same plans, so a
  journal replays and wasm matches.
- **A budget of four plans a tick, the lowest ids first.** A plan costs what the tiles it enters
  cost to build; a battle must not spend a second of planning a second. The others go on as
  they did and are served next tick.
- **Planned again at 3 m and off the way at 1 m.** A fighter follows its way until the enemy
  moved 3 m (at a run, about every second while the enemy flees) or it was pushed a metre off
  the corners; the old way takes it as far as it leads meanwhile, so it never walks into a
  wall waiting for a plan.
- **Only characters that steer avoid, and nobody else is ever moved by them.** Local avoidance
  changes every step of two characters that come near each other; the skirmish, the lantern and
  every world with a straight `path` keep their hashes to the bit, and so does a patrol on the
  mesh that does not fight, search or return. The cost is stated: a patrol walks through a
  colleague standing on its route, as before.
- **Right of way: who does not steer, then the lower id.** A stated tie-break that cannot
  oscillate: the yielder steps aside, and stops stepping forward when it cannot clear the
  other in time, so a doorway is passed in order of id instead of by pushing. The enemy a
  fighter closes on is never given way to.
- **`path` on any order.** `gm.order {path: "nav"}` was for patrol and move; a guard that
  fights must be able to ask for the mesh too.

### 2026-11-28: A socket declares the sockets a mount on it covers, and covering is mutual

A game's builder found that a carry handle mounted over the whole top rail of a weapon did not
stop a second attachment from going on the rail's own socket: two mounts on one covered stretch.
Decisions:

- **The declaration is the socket node's**, in the glTF, in the form `hides` already uses:
  `extras.gamecraft.covers` on the node `socket_<name>` names the other sockets of the model that
  a mount on it covers while it is there. For the same reasons as `hides` (the model knows what
  its mounts take up; whoever mounts should not repeat it), and derived data in the same way: in
  no file of the world, and a world without it keeps its text and its state hash.
- **Covering is mutual.** A socket refuses while a mount sits on a socket that declares it covers
  this one, and while a mount sits on a socket this one covers, whichever was filled first.
  Chosen over the one-way rule (only the socket that is named refuses): with that, mounting the
  small sight first and the handle after it puts both on one stretch, the same fault in another
  order.
- **A model that declares nothing mounts as before.** No command measures the overlap of
  geometry: bounds say nothing about where a clamp reaches, so the declaration is the pack's.
- **A name must be another socket of the model**, at most 32; the rest of a declaration is a
  warning of the model and is left out.
- **What the engine knows is asked for**: `asset.list` says what each socket covers (`covers`);
  the answer of `attachment.add` and `.set` and each mount of `attachment.list` say what the
  mount covers (`covers`). The error of a refusal names the mount that is in the way and its
  path.

### 2026-11-28: A `_LOD<n>` name with no coarser twin is drawn at its own level only

A large building of a pack in the making drew more triangles at its far level than at its
finest: 453 of its objects were named with their finest level only (`..._LOD0`, no `_LOD1`),
and the reader took a name with one level as ordinary geometry, drawn at every level. So the
finest geometry of every object that lacked a twin stayed in the coarse levels and in the merged
far levels of cells. The pack worked around it by giving every such object a `_LOD1` node.

- **At level `n` only level `n` is drawn**, the rule of the LOD groups of Unity and Unreal. A
  node (or a mesh) named `<object>_LOD<k>` whose object has no other level in the file is that
  object's level `k` and no other: it is drawn at level `k` alone and the object draws nothing
  at every other level. It does not fall back to a finer level: a missing twin has to be seen
  to be fixed. Chosen over drawing it at every level (the far levels then draw the finest
  geometry of whatever lacks a twin: the defect), over falling back to the finest level where
  the coarser one is missing (the far levels would cost the finest triangles of every such
  object and nothing would tell the pack), and over dropping the object from every level (its
  geometry is right up close). A name with one level is a warning of the model (`lod_warnings`
  of `asset.list`, a problem line of a build) that names the levels the object lacks and the
  way out: give them, or drop `_LOD<n>` from the name.
- **What does not change.** A model without a `_LOD` name, and every node without a level in
  its name, is drawn at every level as before. A model whose `_LOD` names all have one level,
  the finest, has one level and draws as a model without levels, without a warning. A set that
  skips a number (`_LOD0` and `_LOD2`) keeps its order of numbers and its warning: in the
  renderer's item the coarse mesh starts where the fine one ends either way. The box and the
  collision parts are those of the finest level that draws; the lone names of every model
  measured for this decision were finest ones, so no state hash moved.
- **The model has at least `k + 1` levels** when a lone name says `_LOD<k>`: the level it names
  exists and the object is drawn there, from its distance on. Chosen over drawing such a node
  nowhere: a lone `_LOD1` in a model of no other levels would vanish whole, where it now leaves
  an empty level 0, which is left out as any empty level is, and the model draws as one level.
  A lone name past the eighth level (a model draws at most eight) and one whose nodes are all
  outside the scene are not drawn, and are said.
- **Every reader follows**, as all share the one walk of `gamecraft_project::lod`: `inspect`
  (the `lods` and `lod_warnings` of `asset.list`), the renderer's parse, the variants that leave
  hidden nodes out, and the merged far levels of cells and horizon blocks, which merge the
  coarsest level that draws.

### 2026-11-28: A navigation mesh of integer voxels, built in the engine

M3's open item 4 asked for a navigation mesh per cell and left open whether to write it or to
take a crate. Decisions (`design/navigation.md`):

- **Written here, in `gamecraft-nav`.** No crate does what the engine needs as it stands:
  `navmesh-rs` and `rerecast` port Recast and Detour (Recast is zlib, not MIT or Apache) and
  bring thread pools (`rayon`) and a clock with them, which the deterministic core cannot take
  (rule 9); `polyanya` and `navmesh` find paths over a mesh that something else must build.
  A raster of integer voxels, regions, rectangles and the funnel algorithm are a few hundred
  lines each, so the engine owns them and they build for wasm like everything below L4.
- **Integers everywhere a result depends on them.** Heights in millimetres, columns, regions,
  rectangles and portals by index order, path corners as voxel corners times 1024. The same
  world gives the same bytes and the same hash on every platform, which no float raster with
  hash maps promises.
- **Rectangles, not simplified contours.** Recast's contour simplification cuts corners by up
  to its error and its polygons need a triangulation that handles holes. A region's columns cut
  exactly into rectangles: nothing is approximated, a path stays inside what the raster found
  walkable, and the tiles still stitch by the portals of their common line. Merging rectangles
  into larger convex polygons is left for when a path through organic boundaries costs measurably more.
- **Derived, lazy and per tile.** The mesh is never written or hashed; a query builds the tiles
  it enters and an edit marks only the tiles it touches dirty, like the terrain's tiles and the
  spatial index. The agent is data given with each command and the mesh is cached per agent.
  What follows from the ground under a flattening road goes stale by the same zones the ground
  computes again (`World::flattening_zones_changed`, `flattening_zones_over`, 2026-11-29).

### 2026-11-28: The window's control channel is a Unix domain socket, one connection at a time; Windows gets a named pipe

M1 needs an agent in the window a person walks in. Decisions:

- **A socket in the file system, not a network port.** `gamecraft --control PATH` listens on a
  Unix domain socket: local by construction (nothing to open in a firewall, no port to pick and
  no token to hand over), and access to it is access to the file. Chosen over a localhost TCP
  port with a token, which needs both of the last two for the same reach. The window takes over
  a stale socket file a crashed window left behind, and refuses a path another window listens on.
- **The same protocol as `serve` and `--stdin`**, so there is nothing new for an agent to learn:
  a line is `rpc::handle_line` on the window's own host, between two of its frames, which is a
  tick boundary (the journal records it with its tick, and a replay ends on the state hash the
  window answers). One connection at a time: a window is one person's, and a second client waits.
  The reader thread never touches the session, and a client that stops reading its replies loses
  its connection after 30 s, so the window never waits on a client. A line wakes the window.
- **The bridge is the MCP server with its tools elsewhere.** `gamecraft-cli mcp --bridge PATH`
  keeps `initialize`, `tools/list`, the resources and the prompts of its own and runs every tool
  call on the window through the socket. It connects at its first call and again after a
  connection broke; a missing or closed window is an error of the call that needed it, and the
  server carries on so that the window can start in the meantime. Over the bridge
  `doc_render_preview` is the window's own frame.
- **`view.screenshot` is a window-only command**, fed by a `Frame` the window gives its host: the
  frame path draws the game again into a texture that can be copied, and reads it back, so the
  picture is what the person sees (the window's camera, the poses between two ticks, the
  crosshair and the effects) at the window's size. It comes back as base64, as `view.render`
  without a path does, because the window writes nothing. A host without a window has the command
  disabled.
- **Windows gets a named pipe**, when the window runs there: the same shape (a path in a
  namespace, local, access by the user), so `--control PATH` and `--bridge PATH` keep their
  meaning; a TCP port with a token was not chosen, for the reasons above. Until then both say on
  Windows that they are not supported there.

No pinned state hash moved: the channel changes where a command comes from, not what it does.

### 2026-11-27: A World command on a running world costs what it changed

After the lists (the decision below), a World command of the game master on a running world
still took the world over whole: validated again, its text written again for the static hash,
its lists and solids made again. On the town of `tick_walks.rs` (300 336 entities; release, the
build server, one sitting) an `entity.set` took 0.82 s, an `entity.add` 0.70 s and an
`entity.remove` 1.32 s (the session checked the whole world after any tick, and the spatial
index was built again for a removal).

- **The change is listed** (`World::changes_since`: the entities it changed and those it
  drove out, in id order; `None` when that cannot be, as before) and the simulation is
  brought up to date for them: validated as a change of the running world
  (`World::validate_change`), which is valid of itself (it starts from a world that passed
  and the steps keep it so), so after ticks the check still starts from it; the lists, the
  solids, the water, the spatial index and the assets that collide for those entities; and
  the text of the static hash in pieces, one per entity written on its own
  (`gamecraft_world::Text`), of which only the pieces of the entities that differ from the
  world the text is as are written again: the change's and those the ticks moved or hurt
  since, the instance it belongs to included. A removal is checked by what referred to it: the
  entities whose chain of parents passes through the one that is gone, found with a walk over
  the entities (the one walk a removal still makes, in the session and in the simulation),
  and the index takes the removed ones out instead of being built again.
- **What cannot be listed is a whole take-over** (`Sim::replace_world_whole`): a prefab
  changed, an entity got another parent, the terrain or the bounds or the parts of the assets
  changed. The two give the same state to the bit: `gamecraft-sim`'s and `gamecraft-engine`'s
  `take_over.rs` run the same worlds and the same commands both ways and compare the state
  hash, the index (`SpatialIndex::holds`) and the lists after each one and after the ticks
  between them.
- **The hash of the text stays the hash of the whole text.** FNV-1a is taken of the bytes one
  after the other and starts with the text's length, so one changed piece moves everything
  after it: it cannot be updated for one entity without changing what it hashes, which moves
  every pinned hash. That is what remains of the whole world's work in a command: 54 ms for
  43.9 MB on that town. An incremental hash (a sum or a tree over per-entity hashes) is a new
  hash: the developer's decision.
- **Step P's change list stays** (`World::changed_entities_since`: the changed entities, and
  `None` when one was removed, as before) for what is made again rather than brought up to
  date, as a renderer's scene is; it is [`World::changes_since`] without the removed.
- The same town after: `entity.set` 0.10 s, `entity.add` 0.09 s, `entity.remove` 0.12 s; the
  simulation looked at one entity for each (and the runners the ticks had moved). The text is
  kept: 44 MB of it on that town, beside the plan of which entities are written inside their
  instance.
- **The work is counted** (`Sim::takeover_reads`, `Sim::takeover_pieces`), and
  `a_world_command_on_a_running_world_costs_what_it_changed` (the engine),
  `a_change_costs_its_entities_not_the_world` (the simulation) and
  `an_update_writes_the_pieces_of_what_changed_however_large_the_world` (the world) assert it.

### 2026-11-27: Nothing that runs per tick or per answer searches the world; a start validates once and walks four times

Step P (2026-11-26) took the walks out of a window frame. Counted with its `entity_walks()` on a
town of 300 336 entities with eight runners and sixteen zones (`gamecraft-engine`'s
`tick_walks.rs`, release, the build server), what still searched the world: the state hash, for the
entities with health (twice per `sim.step` command, its answer and its journal entry; once per
`sim.state`), and `gm.overview`, for its characters (its hash, the teams, the list and who each
of the eight runners sees: eleven walks). A `sim.step` command took 27.5 ms and a `sim.state`
14.4 ms with nothing moving but eight runners; `sim.start` validated the world twice and walked
it sixteen times, 1.59 s.

- **The entities with health are a list of the simulation** (`Sim::healths`), and the state hash
  reads it: the same entities in the same id order as the search gave. The hash is still computed
  from the world on every call: no cached or incremental hash, for step P's reason (a second source
  of truth for the oracle of determinism). Only the search for what to read is gone, so no pinned
  hash moves.
- **The take-over is one pass over the world**: the characters with their bodies and inputs, the
  entities with health, the zones, the interactables, the solids, the magazines and the brains are
  gathered together (`Solids::add`, `Watch::times_of_triggers`); the water, the spatial index and
  the text of the static hash are the other three walks.
- **The static hash is taken of a world validated once.** `World::to_json` validates first, so the
  hash of a validated world paid the validation again (0.25 s here). `World::to_json_unchecked` is
  the same text without the check, for a caller that validated the world just before, or a copy of
  it that differs in nothing a validation looks at; a host writes a file with `to_json`, never with
  it. The four walks of the hash are one.
- **The game master's overview takes the characters from the bodies**, as step P's answers, messages
  and window do, and who each of them sees likewise: one private helper, no second list beside
  `Sim::bodies`. `gm.sight`'s characters too; its "things" still walk the world once per call (until
  2026-12-22, when they became a list of the simulation: see below), and while editing it still
  builds a simulation for one answer (until 2026-12-21, when the session began to keep one between
  two changes of the document: see below).
- **The work is counted with step P's counter**: `a_tick_does_not_walk_the_world` and
  `gm_overview_does_not_walk_the_world` assert no walk for a hashed tick, a `sim.state` and an
  overview; `SpatialIndex::near_counted` says how many members a lookup looked at, and
  `what_is_around_a_place_looks_at_few_members` keeps step P's `everywhere` set honest.

Before and after in one sitting (the same machine, load 2 to 8): `sim.step` 27.5 to 0.06 ms,
`sim.state` 14.4 to 0.07 ms, `state_hash` 13.6 ms to 0.002 ms, `sim.start` 1.59 to 0.97 s (the
validation 0.25 s, the text of the static hash 0.41 s, the spatial index 0.33 s). Timings on that
machine swing by half with its load: the same "before" gave 76 ms a tick and a 2.9 s start at
load 28. A World command on a running world still took it over again whole, 0.7 to 1.3 s a
command on that town (the decision above).

### 2026-11-27: Weapon animation without a skeleton: keyframes played by the simulation's shots

Roadmap item 13. A model's parts move on the glTF file's node animations; nothing is skinned
(M6). Decisions (`design/animation.md`):

- **The simulation tells, the renderer plays.** A play, a kick and a flash are a function of
  the clock the picture is drawn with, started at the time of the event; the event is the
  simulation's to give. `sim.step` answers `shots` (each launcher's latest shot of the steps,
  with the reload it starts, or else its pull on an empty magazine; the tick, the time, the
  muzzle): for the picture only, never hashed, and asking or not changes nothing. So no pinned
  hash moved.
- **The triangles under an animated node are an item of their own**, in the model's own axes at
  rest; VisionCraft's `Renderer::set_instance` turns them while a clip plays (how far the play
  moved the node and every animated node above it). The rest pose is exactly the picture
  before, and a model without animation draws as it did.
- **Clips by name**: `fire` on a shot, `reload` when the magazine runs empty, `dry` on a pull
  on an empty magazine; a model without the clip does nothing. Only the entity that fired
  plays, every model of it (its own and its attachments).
- **The kick** turns what fired up 2 degrees and back 5 cm on an under-damped spring (8 Hz,
  damped by half; at rest from half a second on), what a character holds and a non-character's
  own model; a first-person camera adds it to its pitch. **The flash** is a light of 6 000 lm
  and a glowing quad facing the camera for two frames at 60 a second; 16 at once. Caps as
  VisionCraft's playback: 256 plays (a later shot of the same clip replaces the play), 256
  flashes kept, all forgotten with the world.
- **No dependency on VisionCraft's playback module**: it lives in `visioncraft-core`, which
  depends on 3DCraft's crates. The keyframe maths is ported (`keyframes.rs`, MIT,
  `ATTRIBUTION.md`). A malformed animation is dropped with a sentence, never a panic.
- VisionCraft's known gap, a shadow cache rebuilt every frame while a clip plays, costs
  GameCraft nothing extra: its `aim` drops the caches every frame already (see the far levels'
  cascades).
- Open: a host other than the window handing shots to `view.render` and MCP; looping clips,
  blends; a play in a cell's far level.

### 2026-11-27: A far level casts into no cascade that ends before it takes over

VisionCraft's stage 1 (pinned rev `cf8993a`) brings `Renderer::set_item_shadow_cascades(item,
first)`: an item casts into the cascades from `first` on only. A far level (the merged meshes of
a cell, or of a block beyond the horizon) is drawn only where its cell's own items have ended,
and those own items still cast into every cascade, so the far level needs no shadow in a cascade
that ends before the distance at which it can first be shown. Decisions:

- **`first` is the first cascade whose far split lies at or beyond the level's take-over
  distance less the renderer's metre of hysteresis, as the frame scales it**: 1 for a picture,
  the live quality's share for a live frame (at low quality a far level shows from 40 percent
  of its distance and casts there). The splits are VisionCraft's own (`shadow::split_distances`),
  made for every frame from the projection's near plane and the shadow distance: a cell 300 m
  away is in no cascade that ends under 299 m, a block's (2 km) in none of a shadow distance
  under 2 km.
- **Told before the item's first frame**, when the scene is built, and **again for every far
  item when the splits move**: `aim` compares each frame's cascades with the last.
- **The refresh.** VisionCraft keeps a cascade it has already drawn, and the call does not drop
  the caches (its own refresh comes with a later pin). GameCraft's `aim` hands
  `set_shadow_distance` every frame, which drops them unconditionally, so every frame draws its
  cascades as they were last told. That same call is why no live frame reuses a cached cascade
  though the camera stands still: an open saving.
- Checked on the numbers, red first (`tests/far_shadows.rs`): a live frame of one far cell had
  8 draws in the shadow pass and a picture 21; 7 and 20 after, the far level's cluster having
  left the first cascade's map. BENCH_SENTENCE

### 2026-11-27: Decals are a component, a flat quad lifted off its surface by what the depth buffer resolves

Wish list item 2: dirt along wall bases, oil stains, posters, bullet pocks, the layer that makes
a facade read lived-in. Before, the only tools were `terrain.paint` (soft colour on the terrain
only) and stains baked into a model's textures (then every copy of the model shares them).

- **A component, decoration only.** A decal is an entity's `decal` component: an image of the
  pack, a size, where its centre lies (`offset`, in the entity's frame) and the side it faces
  (`normal`; +Y on the ground), a turn about that normal, a tint, an opacity and `alpha` or
  `cutout`. It gets ids, names, layers, undo, prefabs and `entity.find` for free, and it follows
  its entity as a shape does (a walking character's without a rebuild). It takes no part in the
  simulation: no collider, no ray, no line of sight, no projectile and no ground sees it, so a
  world's hash and its simulation are the same with decals as without. Chosen over a list on the
  surface's own component (a `stains` field on a model), which could not be placed by id, undone
  or found.
- **A flat quad in the scene, not a projected decal.** The first version draws a quad on a flat
  surface: one mesh, one item per image, blend, tint and opacity, an instance per decal, with
  VisionCraft's own blended or cut-out materials, so it is lit, shadowed and hazed like the
  surface under it. A box projection that wraps round edges and curved surfaces needs a pass
  VisionCraft does not have; it stays open (`roadmap.md`).
- **The lift is computed, per decal, per frame.** VisionCraft has no depth bias or polygon
  offset per material or item, and its depth buffer is `Depth32Float`, not reversed: two faces
  are told apart from about `2^-24 x d^2 / near` metres, in practice three times that when their
  vertices differ (measured on this machine's GPU, 2026-11-27: 1 mm between two faces fights at
  14 m from above, 3 mm does not). Each quad is lifted
  along its normal by four of those quanta at the distance the camera is from it, for the
  smallest near plane the cameras have (5 cm), so it is enough for every camera; and by four
  `f32` units of its largest coordinate, since the corners reach the GPU as `f32`; rounded up to
  steps of `sqrt(2)` so that a moving camera re-uploads a decal item only when a decal crosses
  a step. So a decal 2 m away lies 25 micrometres off its surface, one 50 m away 12.5 mm and one
  200 m away 20 cm (about a pixel there, in a 60-degree picture of 1080 lines); beyond 200 m it
  is not drawn, since the lift it would need could be seen. Roads keep their fixed 3 cm: they are drawn until far away, and a
  per-frame lift for 55 000 of them is not worth it yet. **Superseded 2026-12-07:** the buffer
  is reversed-Z, the lift is eight of its quanta at the distance with no cap, and a decal is
  drawn as far as a model of its size, no longer until a distance in metres (*The lift of a
  decal is eight steps of the reversed-Z buffer*).
- **The image is an asset of the pack.** `image` names a `.png`, `.jpg` or `.jpeg` under
  `assets/`, of its own, with its licence record: `asset.import` writes it, `asset.list` lists
  it (`kind` `image`) with how many entities show it, `asset.credits` credits it when it is
  CC BY, and a pack that opens refuses it without a record. Not one of the texture store
  (`textures/`), whose files are the models' shared images and are counted by the models that
  refer to them. Chosen so that what a decal shows is always recorded and credited, and so the
  hand-over of files to the renderer is one list (`assets.rs`: the models and the decal images
  the world shows).

Measured on the Intel Iris Xe (`gamecraft-render/tests/decals.rs`): a poster on a wall, face-on
from 2 m and 50 m and 60 degrees off from 12 m and 60 m, and a stain on the ground from 2 m and
50 m, change as many pixels as the same decals floated 5 cm off their surface (96 068 against
101 101 at 2 m, where the floated one is 5 % nearer; 152 against 153 at 50 m): nothing of them
is lost to the surface. With no lift at all the face-on poster happens to hold as well (where
their vertices agree, the depth buffer rounds both to one value, and the blend pass lets an
equal depth through), but the stain on the ground throws dark stripes at 50 m, where its depth
in the shadow map fights the ground's.

### 2026-11-27: A road's material is images of the pack in tiles, its wear baked into them

The wish list of the showcase block asked for asphalt with grain, patches, cracks and faded edge
lines, and for dirt lanes that read as wheel tracks: `road.add {color}` gave one flat colour.
Decisions:

- **Images are assets, as a model's textures are.** `road.material` names a colour image and a
  normal map by their path inside a pack's `assets/` folder (PNG or JPEG; a texture of the store
  does too). The licence gate already refuses any file under `assets/` without a record, so a
  road's image has one without a new rule; `asset.import` copies an image in under its record
  (checked by its signature: nothing decodes it in the host, the renderer says when it cannot),
  `asset.list` counts the roads that use an asset, `asset.credits` credits it, an export takes it
  along, and the host hands it to the renderer with the models' files. Chosen over a "road
  texture" kind of its own: one notion of an asset, one gate, one credit text.
- **Tiles, in metres.** `repeat_m` is the size of one tile along and across the road; left out it
  is 4 m along and the road's own width across, so an image's edge lines lie at the road's edges
  however wide it is. VisionCraft's material has no UV transform at the pinned rev, so the
  renderer divides the road's coordinates by the tile when it builds the mesh (`gamecraft-world`
  gives them in metres along and 0 to 1 across). A per-material transform would save nothing:
  the meshes are built once per change.
- **The texture follows the centre line.** `u` is the distance walked along it, `v` the place
  across, both at the foot of the perpendicular onto the centre line. So the image runs on from
  one segment to the next, around the outer side of a bend and over the round ends (where it fans
  out from the node). The one step is on the inside of a bend, where the two segments' trapezoids
  overlap: at most the half width times the sine of the turn. A strip mesh with mitred
  cross-sections (what most road tools build) stretches the outside of a bend instead and never
  steps, but it is another footprint than the trapezoids, sectors and caps that rays and overlap
  tests share: that is for when a road is drawn from a spline of its own.
- **Wear is baked, not shaded.** `wear` darkens and smooths two bands a quarter of the width from
  each edge, patchy (value noise of `scale_m` features under one seed: the same on every run),
  and nothing at the edges. At the pinned rev VisionCraft has no second map in coordinates other
  than a material's UVs (its own `aging` is world-space), so the wear is multiplied into a copy
  of the base image, in linear light, and into an occlusion-roughness-metallic map: one baked
  pair per distinct material, kept from one build of the scene to the next as models are, and
  made again when one of its files changes. A wear shaded from a second map in metres along and
  across the road is what VisionCraft would need to draw it without a copy: one adapter change
  when it has it. The wear lives in the image's tile, so with a `repeat_m` across it repeats with
  the tile.
- **Nothing moves for a road without them.** No `material` and no `wear`: the file text, the mesh
  bytes and the picture are what they were (a test pins the digest of a flat road's meshes to the
  code before this change), and the state hash leaves both out as it leaves out a model's
  distances: they change a picture only.

### 2026-11-27: A pack's old models are brought into the texture store in place

Showcase step 1 stored a new model's images in the pack's texture store but left the models a
pack already held as they were: a pack from before (the 29-model showcase block, 21 MB, the same
12 JPEGs in each model) kept its embedded copies on disk until someone imported every model
again, by hand, with the source files at hand. `asset.reimport` now does it in place. Decisions:

- **In place, not from the sources.** The command runs the same import (`textures::import`) on
  each model of the pack where it lies, and writes the rewritten model, a rebuilt buffer file and
  the new textures back under their own names. Chosen over re-running `asset.import` (it needs
  the source files and a new `to`, and writes a new asset instead of changing the old one: every
  entity referring to the old path would need editing) and over converting when the pack loads
  (the copies would stay on disk, which is the cost being removed).
- **"An image of its own" is the import's rule, not the file extension.** An image in a buffer
  view, a `data:` URI or a file beside a `.gltf` moves; a model whose every image already names
  the store, or that has none, is left byte for byte (`textures::has_embedded_images`). So a
  second run is a no-op, and a dry run's answer can be compared with the run's.
- **The store's rules are an import's.** The same content hash; a texture new to the pack is
  stored with the model's licence, author and source (as `asset.import` writes them without
  `textures`: a model's title and changes stay the model's); an image the pack has is reused once
  its file holds that very image and has its record; any other bytes under that name are refused.
  The run is planned whole before anything is written, so one bad model, or a collision, changes
  nothing; then the files are written as a whole (each first as a temporary file beside its
  target, all renamed once every one is there).
- **The root pack only**: the models of the open project's root pack, or of the pack a world file
  found, never a dependency's. `asset.import` writes into the root pack too, and a dependency is
  another pack's to change.
- **An image file beside a `.gltf` goes once nobody reads it.** Its bytes are in the store, and
  without a record of its own the pack would no longer open with it (the licence gate). It stays
  when it has a record of its own (an asset) or when a model out of scope still reads it. Chosen
  over writing a record for the orphan (an asset nothing uses) and over leaving a pack that does
  not open.
- **A dry run answers first.** `dry_run` gives the same answer, with `bytes_before`,
  `bytes_after` and `bytes_saved` over what changes, and writes nothing: the command changes
  binary files under version control, so an agent looks before it leaps. The showcase block was
  measured with it before anyone lets the command at it.
- **The document, the hash and the picture do not move.** The import refuses a model that would
  not read the same (triangles, bounds, counts), so the bounds, parts and sockets the session
  holds stay right and are not handed over again; the renderer is handed the rewritten models
  again. A GPU test compares a picture before and after byte for byte (after one warm-up picture:
  the first picture a renderer draws differs by one step of 8-bit colour). The test found that
  the CLI's pictures synced the scene on the world's revision only, so a model rewritten on disk
  (or imported after entities named it) was not drawn until the document changed: they sync
  now when files were handed over an open renderer too (`gamecraft-cli/src/gpu.rs`).
- **The command line gets `asset reimport DIR [--path P] [--dry-run]`.** It had no asset commands,
  and `run` cannot write into a pack (its write root is the `--out` folder), so the command is
  shaped as `project <action> DIR`: the project folder opened, the root pack's models reimported,
  the command's answer printed.

### 2026-11-27: An image is one GPU texture, shared by every model that shows it

The texture store (2026-11-24) keeps each image of a pack once on disk, but the renderer still
uploaded a copy per model: three models with the same image held three textures with their mip
chains, so a district of house variants saved disk and spent graphics memory instead. VisionCraft's
renderer lets many materials use one texture, so `WorldRenderer` keeps the textures of its models
in a cache (`gamecraft-render/src/renderer.rs`, `TextureCache`): a model takes a texture in use
when it is uploaded and gives it back when it is freed (its file or a file it refers to changed,
or it could not be uploaded whole), and a texture no model uses is removed.
`WorldRenderer::texture_uploads` and `WorldRenderer::texture_bytes` count it for tests.

Keyed by the content of the encoded image (the FNV-1a hash the store names its files by, and the
bytes compared, so a collision is another texture, never a wrong one) and by how it is used (base
colour, normal, metallic-roughness packed, occlusion; repeating or clamping). Not by the file's
path in the store: a pack from before the store embeds the same JPEG in each of its `.glb`s, and
those copies share one texture too. Not by the image's name: names collide and change. Chosen
over deduplicating inside VisionCraft: which models share an image is GameCraft's knowledge, and
the lifetime belongs to the models GameCraft frees. Measured on llvmpipe: three models with one
image upload one texture where they uploaded three, and draw the same picture pixel for pixel. A
texture that cannot be decoded is left out of the model as before.

The browser loads the same way: `apps/gamecraft/src/assets.rs` fetches each file a model refers to
once however many models use it (a `.gltf`'s buffers, the textures of the store) and measures each
model as a native host does; only the fetching itself is the browser's (`web.rs`), so the loading
is tested natively.

Seen again on this pass: the store keeps FNV-1a, 64 bits, not a cryptographic hash (a new
dependency, and every file of every existing store would be renamed), and a `.glb` stays a `.glb`
with URIs to the store rather than becoming a `.gltf` with a `.bin` (two files per model and new
paths for existing packs). A pack from before the store keeps its embedded images, and a project
that does not import again keeps its files and its hashes.

### 2026-11-27: A socket declares the nodes a mount on it hides; they are left out at every level of detail

A game's builder asked for it: a suppressor on `muzzle_thread` must make the weapon's muzzle
compensator disappear, at every distance, and come back when it is taken off.
Decisions:

- **The declaration is the socket node's**, in the glTF: `extras.gamecraft.hides` on the node
  `socket_<name>` is the list of the names a mount on it hides. Chosen over a field of the
  attachment in the world document (the model knows which of its own parts a mount replaces; the
  same suppressor on another weapon hides other parts, and whoever mounts should not repeat what
  the asset knows) and over `entity.set` on the visibility of a node (a second notion of hidden,
  per entity, to repeat on every copy, to keep in the state hash and to undo when the mount comes
  off). Like the socket's frame it is derived data: the host measures it with `inspect`, it is in
  no file of the world, and a world without it keeps its text and its state hash.
- **A name hides its object at every level**: the node so named (or named on its mesh),
  `<name>_LOD<n>` and everything below them. So a hidden part stays hidden when the level
  switches, and a parent node hides a whole group, by names or by `MSFT_lod`. A socket hides at
  most 32 names; a broken declaration is a warning of the model and hides nothing, as a broken
  set of levels is.
- **The renderer draws a model with nodes hidden as another item of the same asset**: its file
  is read again without them and the parts that are left are uploaded with the model's own
  materials and textures, once per asset and set of names (two launchers of one asset, one with
  a suppressor, each draw their own parts). Chosen over separate uploads per set (the textures
  again for each) and over a draw per node (a draw call per part of every model, for a feature a
  weapon uses). The merged far level of a cell follows.
- **What the engine knows is asked for**: `asset.list` names a model's nodes (`nodes`) and what
  each socket declares (`hides`); the answer of `attachment.add` and `.set` says what the mount
  hides (`hides`); `attachment.list` says of each model what is hidden on it now (`hidden`).

### 2026-11-26: A model has `visible` as a shape has; `entity.set {visible}` goes to the model first

A game builder found that `entity.set {visible: false}` was refused on an entity whose only
component is a model ("has no shape to show or hide"), although a shape's `visible: false` was made
for collision helpers inside exactly such entities (below). Decisions:

- **`visible` is a field of the `model` component** under the rule of the shape's: default true,
  written only when false (a world that never hides a model keeps its text and its state hash; the
  hash of a test world is pinned), drawn nowhere when false (no item, no stand-in for a missing
  asset, no attachments, no far level of a cell), and colliding and hit by rays as before. Hiding
  is a world command like any other, on a running world too: the state hash follows it, as it
  follows a hidden shape, so a replay or another player's copy that missed it is told.
- **The command goes to the model when the entity has one, else to the shape.** A shape beside a
  model is its collision helper: showing the model must not draw the helper, hiding the model must
  not touch it. Chosen over setting both (showing a truck would draw the box about it) and over a
  flag of the entity (a second notion of hidden where the shape already has one, and another field
  in every file). A character, a plant or a light alone is still an error, as before; a character
  whose model is hidden draws nothing, no capsule in its place.

### 2026-11-27: How a world is seen when it is played is a rule of the document

A play test (2026-11-26) found the window always in the third person, with F1 the only switch. A
realism-first game wants to start in the first person, to forbid the third, and to hide the
crosshair. Decisions:

- **It is the world's rule**, `view {start, third_person, crosshair}` of the document: a field of
  `world.json` (merged key by key like its other fields, so a mod changes one key) and of a
  `.gamecraft` file, changed by the command `view.set` and shown by `world.inspect`. Chosen over a
  setting of the pack manifest (a pack has several worlds, and nothing merges a manifest) and over
  a preference of the window (a game rule is the game's to set, and an agent that builds a world
  sets it with a command as everything else).
- **The defaults are yesterday's behaviour**, written only where a file differs from them: a world
  that says nothing about it keeps its text and its hash.
- **A world that forbids the third person starts in the first person.** The document is refused
  otherwise, so no file says two things.
- **The rule binds the window, not a picture.** F1 and the pad's select do nothing where the third
  person is forbidden (the window says why), and `gamecraft --view third` is refused; `view.render`
  and `gamecraft-cli render` take a picture from anywhere, because a developer or an agent looking
  at a world is not playing it.
- **`--view` and `--follow` hold for one run of the window.** The flag's view is the start of every
  start, F5 included; the followed character is looked up by name again whenever the world changes,
  so it is followed again when it is back, and while it is gone the whole world is shown and said
  why. Of several characters with one name, the first by id is followed.
- **A change while playing applies at once**: a `view.set` over a control line that forbids the
  third person puts the window in the first person at its next frame, and the crosshair follows the
  rule as it stands.

### 2026-11-27: The exposure is a compensation in stops on top of the automatic one; the tone map stays AgX

Found while building a game (reported 2026-11-27): a dark albedo of 2-5 % in direct sun renders
mid-grey to beige, about 2.7 times the albedo on a lit face, so what is black in the sun reads
khaki, and black only in the shade. Wanted: an exposure or a filmic tone map on the environment,
used by the window and every picture. What VisionCraft offers at the pinned rev `41e92ca` (and
on its main): a manual camera exposure (`Renderer::set_exposure`, EV100) and AgX as its only
tone map (`tonemap.wgsl`), with a look on top (`set_grade`: a contrast power and a saturation; a
project's `Look` is neutral, natural or vivid), colour grades and white balance. No operator to
choose, and no exposure in `Quality`, the sky, the photo or the `Lens`.

- **`environment.exposure` is a compensation in stops**, +1 one stop brighter, -1 one stop
  darker, -8 to 8, on top of the automatic exposure the renderer already derives from the sun,
  as VisionCraft's studio's `exposure` and its `view.render`'s `exposure_offset_ev` are. Chosen
  over an absolute exposure value (VisionCraft's project `exposure_ev`): a game master turns the
  time while the world plays, and a fixed value goes black at dusk; one number on top of the
  automatic curve keeps day, dusk and night readable, darker or brighter as the world says.
- **The window and every picture follow the world**: the renderer sets the exposure whenever it
  syncs a changed environment. `view.render {exposure}` takes a compensation of its own for one
  picture, in place of the world's, and the answer's `exposure` says what the picture used.
- **No tone-map setting**: VisionCraft has one operator, and a tone mapper is not written here
  (AGENTS.md rule 13). A `tone_map` field waits for an operator in VisionCraft; its `Look`
  (neutral, natural, vivid) can be exposed the same way when a world wants it.
- **Default 0, written only then**: a world without the setting keeps its file text and its
  state hash (a test pins the hash of a world written before the setting, taken on the tree
  without it). The setting is in the world's JSON, so changing it moves the hash of a running
  world, as the time of day does.
- **Checked in a picture**: a box of 3 % albedo in the noon sun is measurably darker at -1 stop
  (a GPU test, `a_lower_exposure_darkens_a_dark_box_in_the_sun`), the same through the world's
  setting and through the picture's own.

### 2026-11-27: The near and far planes come from what a camera is for, not from the distance to its target

A box placed a few centimetres inside a wall showed through the wall's face (reported from
about 14 m). The near plane was 0.2 % of the distance to the point looked at, clamped to 5 cm
to 2 m: a first-person camera, whose target is 10 m ahead, carried 5 cm however far it saw, and
an overview 2.7 km away carried 2 m. VisionCraft's depth buffer is `Depth32Float` in 0 to 1, and
two surfaces are told apart only from about `2^-24 x distance^2 / near` on: 0.23 mm at 14 m,
19 cm at 400 m and 21 cm at 2.7 km. On the engine's test GPU nothing shows through at 14 m from
3 mm on (`crates/gamecraft-render/tests/depth.rs`); a box 12 cm inside a wall showed through
from 400 m in first person and from 2.7 km in an overview, in stripes.

- **Through a character's eyes** (the view that leaves its own body out,
  `WorldRenderer::set_hidden_character`): near 10 cm. What the character holds starts lower and
  further than that.
- **Any other camera inside the scene's box**: 5 cm, as before. Anything may be right in front
  of it: a third-person boom is pulled in to 0.4 m and clears the shoulder it looks at by 9 cm.
- **Outside the scene**: half the way to the scene's box and to the endless ground or the sea,
  whichever is nearer, never less than 5 cm. An overview from kilometres away so resolves
  millimetres where the distance to its target gave centimetres.
- **The far plane**: twice the distance to the box's farthest corner, at least 20 km, so the
  ground runs to the horizon as before. The far plane of a float depth buffer hardly matters
  for its resolution.
- **The scene's box** is the terrain and the entities' extent (`camera.rs`), grown at each
  rebuild by the box of every model whose file is resident: how tall a model is, is in its file.
  What moved since is the margin the half way leaves.

Pictures from cameras inside the scene change only in the splits of their shadow cascades,
which start at the near plane. What remains is VisionCraft's: a reversed-Z depth buffer (depth
cleared to 0, `Greater`/`GreaterEqual` in every pass, the projection's depth flipped), whose
resolution grows with the distance instead of its square: `2^-24 x distance`, 0.06 mm at 1 km
where 5 cm of near plane gives 1.2 m today. It would also let the roads' lift shrink (below).

### 2026-11-27: A cable is two ends and a sag, drawn as a parabola tube that follows its ends

The wish list asked for wires that sag pole to pole, service drops and laundry lines. What
existed: fixed-length models of wire bundles, so a diagonal drop or a corner needed a new
model. The smallest thing that makes all of them (`design/cables.md`):

- **A `cable` component with two ends and a sag.** An end is an entity's position plus an
  offset in that entity's frame (`from_entity` + `from`, `to_entity` + `to`); an entity left out
  is the cable's own. Chosen over points in world metres on the cable entity alone (a road's
  model): a wire hangs *from* something, and what it hangs from moves. So a cable follows an
  end's entity, as an attachment follows its model, and a game master who moves a pole takes
  its lines along. Chosen over a spline with handles (Bezier, Catmull-Rom): a hanging wire has
  one shape parameter, its sag, and nothing to bend by hand; a rope bridge with a walkable deck
  is a road.
- **A parabola, not a catenary.** A uniform cable hung by its own weight is a catenary, whose
  parameter is the horizontal tension, not the sag: fitting one to a given sag is an
  iteration. The parabola is its approximation for shallow hangs (and the exact shape of a
  span uniformly loaded along the horizontal, as an iced line is), it is closed-form, and its
  middle sits exactly `sag_m` below the middle of the chord, which is what a person sets. The
  two differ by about a hundredth of the sag when the sag is a tenth of the span, and matter
  from about a third.
- **24 straight pieces of an 8-sided tube, instanced.** A cable is a few pixels wide, so
  nothing finer is seen: 768 triangles a cable, where the shapes' 32-sided cylinder would cost
  3072. One item per colour, without an end distance, so the far levels of the cells never
  take over from it. The polyline follows its ends between rebuilds, as a character's body
  follows the character.
- **The world places the ends, the renderer bends the curve.** `Cable::placed` is `f64` with
  one portable sine and cosine; the curve and its matrices are render-side and never a
  simulation result. The simulation does not read a cable: it collides with nothing and no ray
  hits it, as a `light` blocks nothing. A world without cables keeps its text and its hash.
- **A missing end is kept, not refused.** A pole removed while its line stays, a cable in one
  layer naming a pole in a cell a partial open did not read: the document keeps the cable, it
  is not drawn, and the renderer names it in its problems. Chosen over refusing it as a
  `parent` is checked (a child cannot exist without its parent): a cable outlives its pole, and
  the files of a project are read one by one.

### 2026-11-27: A camera is world data: a component on an entity, and a picture can be taken from it

The wishlist asked for "cameras as world data": the fixed cameras of a place registered in the
world, reviewable and movable by command, so a review can ask for "gate cam, 2 m higher" without
touching files. What existed: `view.render` took a camera as parameters only (`position`,
`target`, `fov_y_deg`), and nothing was kept; a game kept its cameras in a file of its own, by
convention. So the smallest addition that uses what an entity already is:

- **A `camera` component on an entity.** The entity's transform is the camera's: it stands at
  the entity's position and looks where the entity faces (`rotation_y_deg`); the component adds
  `pitch_deg` (-85 to 85, on top of the facing; a fixed camera on a pole looks slightly down),
  `fov_y_deg` (5 to 150, the renderer's range, default 60) and an `exposure` in stops (optional,
  -8 to 8). Chosen over a `world.cameras` list and over a `target` point in the component: an
  entity gets an id, a name, layers, undo, prefabs and the project index for free, "2 m higher"
  is a plain `entity.set` of the position, and finding them is `entity.find {component:
  "camera"}`, as for any other component. A second, unrelated need (a camera that tracks
  something) adds an optional target or a followed entity later; nothing here is in its way.
- **`view.render` with `camera: {entity: id or name}`**, one spelling for both, over a separate
  `camera_id` parameter: it reads the same as `follow: {entity}`, and the error of an entity
  without the component says how to add one. The parameter form (`position`, `target`,
  `fov_y_deg`) stays as it was, and resolves to the same view, number for number (the CLI's
  `camera_for` makes both the same `gamecraft_render::Camera`, tested).
- **`exposure` is a placeholder**: kept by the document, checked and listed, used by no picture
  until a picture takes an exposure; it is in stops, the unit `view.render`'s exposure uses.
- **Nothing is hidden for a stored camera.** The renderer leaves out only a character the camera
  is inside (first person); a camera entity that carries something drawn (a model prop) has it in
  front of its lens. The rule for now: a camera entity carries the component alone. A picture
  that leaves out the entity it is taken from is a follow-up if props with cameras are wanted.
- **Nothing else changes**: the component is data the simulation never reads, so the state hash
  needs nothing new; a world without cameras keeps its file text, byte for byte, and its hashes
  (the example document's source hash is pinned in the tests, computed from the text as it was
  before the change). The new variant is the last of `Component`, so nothing before it moves.

### 2026-11-27: A world's height edits are baked into a heightmap, which is the ground itself

Roadmap item 3 left one thing open: a heightmap is a source, sculpting is edits over it, and
the 1 024 edits are for a game master, not for what a survey or a generator already holds.
`terrain.bake {}` closes it: the ground as it stands becomes the terrain's source and the height
edits go. Decisions:

- **What is baked is the height field, sample for sample.** The field is the ground: the
  simulation, the queries and the renderer answer for the triangles through its `f32` samples.
  The bake takes them as they are, one heightmap sample per node, `cell_m` apart, so the ground
  after the bake is the ground before **to the bit**, and everything derived from it with it (the
  normals, the rays, the layer weights, where a character stands). The command builds the terrain
  after and counts what differs: `samples_differing` and `max_difference_m`, 0 as a rule. They
  are not always 0, and here is why: a node's position is worked out in `f64`
  (`(x + size_m / 2) / size_m * cells`), and with a cell size that is not a binary fraction
  (0.3 m, or 0.25 m over 100 m) it lands a few ulps off its sample, so the bilinear lookup mixes a
  hair of the neighbours in: at most about 2e-12 of the drop to a neighbour (the engine measures
  2.8e-11 m over 100 m at 0.25 m cells, where samples of 0 m alternate with samples of 1000 m).
  Snapping the lookup to the node was
  considered and left: it would change what heightmap and grid worlds build today, and a world
  that does not use a feature keeps its hash.
- **Not the edits worked again at a finer heightmap's own samples.** A heightmap may be finer
  than the field (samples 4 m apart on a field of 8 m cells). Baking at the heightmap's
  resolution would keep detail the field does not hold, but nothing reads that detail except
  through the field, and a `smooth` reads its neighbours on the grid it runs on, so the same edit
  on a finer grid is another edit and the ground would move. The bake is at the field's resolution
  and says so (`cols`, `rows`, `cell_m`); to keep such detail, lower `cell_m` to the heightmap's
  spacing first (`terrain.set`), which always fits the 2 049 samples a side.
- **A procedural terrain gets a heightmap; it is not refused.** The field is the ground there
  too, so nothing is lost, and a heightmap source is what frees the edit list. A refusal would
  only send the user through `terrain.import` of a file made from the same numbers.
- **Paint stays.** Paint edits, layers and rules are over the heights, not in them: a rule reads
  the final heights, which do not change, and a paint edit reads a place. They stay as they are,
  in their order, and the weights are the same to the bit.
- **One undo step while editing, none on a running world.** The samples ride in the terrain
  (behind their `Arc`, as after an import), so the snapshot before the bake names the old content
  with the old samples, and `edit.undo` gives the recipe back whole. A running world has no
  history: there the answer says `undo: "none"`, as it does when nothing changed (a heightmap
  without height edits, baked again).
- **The command writes no file.** The document on disk names its own content until it is saved;
  tiles of another content would open without ground. `project.save` writes the document and
  with it the samples it holds, comparing bytes, so only the tiles an edit touched are rewritten
  (a stroke over a tile border: both tiles). `gamecraft-cli project bake-terrain DIR` does the
  bake and the save in one step. The derived tile cache goes stale with every tile (the source is
  in its key) and is built once at the next open.
- **Open after this**: a `project bake SCRIPT` into the same folder refuses after a
  `terrain.bake`, as after hand edits. Its record names a range of edits that no longer exists,
  and a re-run would stack the script's terrain edits on ground that holds them already; bake
  into another folder until the record knows a bake.

### 2026-11-27: A far cell is one item, and a colour one material for the whole world

A profile of the play test's city view (about 525 000 entities, on the desktop, after the step
that made a frame work in proportion to what moves) showed the frame bound by draw calls, each with
its own buffer binds: the far levels were about 9 600 items (one per cell and colour), and every
near cell drew an empty first level per colour in every pass. Decisions:

- **A far cell is one item with a part per colour (or per material of a model)**, its merged meshes
  drawn until 20 km as before. A colour has one material for the whole world, shared by the shapes
  near and far, a character's body and the stand-in of a model that cannot be drawn; a colour
  nothing shows any more is let go of at the end of a build.
- **The empty first level is gone.** A cell's item has its instance only where the cell is far
  enough for its merged meshes to take over, by the renderer's own rule for a level (the cell's box
  farther than its take-over distance and within 20 km, at the quality's share), which GameCraft
  decides before every frame: settled for a picture, with the renderer's metre of hysteresis in a
  live frame. Without an instance the renderer draws nothing of the cell, in any pass. Chosen over
  keeping the empty level until VisionCraft skips parts without triangles (its stage 1): the draw
  call is the cost, and this needs no change in VisionCraft. Two things change with it: the merged
  meshes appear at the take-over at once, not dissolved over sixteen frames (they appear inside the
  cell's own items, which draw on for a cell's diagonal past it); and a far cell casts its merged
  meshes' shadows into every cascade that contains it, where before only a cascade taller than the
  take-over distance drew them.
- **A second level stands over the cells for the horizon: blocks of 4 by 4 cells (512 m)**,
  merged the same way into one item with a part per colour. Where a block is farther than 2 km
  its merged meshes draw and none of its cells'; a cell's draw from their own take-over while
  their block is nearer. Chosen because the pinned VisionCraft draws every part of an item by
  itself, with its own binds: one item per cell cut the items seven times over but left the
  draw calls as they were (8 575 a pass for 1 225 cells of seven colours), and a block's seven
  parts replace sixteen cells' (8 575 to 1 932 a pass in the view measured). The geometry is the same, so the picture is; a block's parts are submitted
  whenever any of its 512 m is in view, so the GPU gets more triangles at the horizon. The
  take-over is decided by the distance to the block's box, so that no far corner of a block
  loses its cells before the block shows. A block too dense for merged meshes (sixteen times a
  cell's cap) has no level, and its cells draw to the far plane.
- **A block's merged meshes are made the first frame it takes over, not at the sync**
  (2026-11-27). Made for every block at the sync, they merged the cells' geometry once more:
  the sync of 300 000 shapes took 0.9 s longer and the far levels took twice the memory.
  Chosen over merging them from the cells' merged meshes: the block's would still be a second
  copy on the GPU, and a cell kept from the build before has no meshes left on the CPU to
  merge from. A sync now keeps a block's entities placed and gives it an item without a part; a picture makes every block it looks at from beyond the horizon,
  a live frame the first such block and then as many as one frame's budget of vertices allows
  (65 536), the rest in the frames after. Until a block is made its cells' merged meshes draw
  on: the same triangles, so the picture is; only the draw calls are the cells' for some frames
  more. A block that cannot be merged says so when it is first needed.
- **Far cells stay out of the near shadow cascades through VisionCraft's
  `set_item_shadow_cascades`** when its stage 1 is pinned: the item gets it where it is made, with
  the first cascade whose far end lies beyond the cell's take-over distance.
- **The window's device asks for `INDIRECT_FIRST_INSTANCE`** when the adapter has it, beside BC
  compression: VisionCraft's batched draws will point the first instance of an indirect draw into
  their instance pool. An adapter without it still gives a device.

No pinned state hash moved: both changes are render-side.

### 2026-11-26: Every area of water is drawn: the sea, and a pond item per outlined area

VisionCraft's integration branch (rev `41e92ca`) draws several water surfaces in one frame: the
sea (`Sea`, one per scene) and ponds, mesh items with a water material, ranked against each other
for the planar reflections (`Quality::water_planes`: low 0, medium 1, high 2 passes a frame; the
rest reflect the screen or the sky; the sea is preferred by 1.3 and takes the sky without a pass).

- **GameCraft maps its `water` entities onto them one to one**: the first area of water
  everywhere in id order is the sea (a second is not drawn, and said in one line); every outlined
  area is one item, a flat mesh at its level, matched with VisionCraft's statistics by the item's
  index. Chosen over merging areas at one level into one item: an entity's area is found again in
  the statistics, in a rebuild and in a pack's edits; the ranking merges what lies at one level
  anyway (its planes are by height).
- **The outline is cut into triangles by ear clipping** (`gamecraft_render::mesh::water_polygon`),
  with no new dependency: a simple polygon's interior is what the simulation's even-odd rule
  covers, a bow tie becomes its two lobes (the same area), and an outline with no surface (every
  point on one line) is drawn as a fan, which is nothing, and said.
- **The tiers are reported per area**: `view.render`'s `stats.water` and
  `WorldRenderer::water_stats` (live frames) give `{entity, name, level_m, tier}` for every
  surface in view, the sea first, and `stats.water_areas` how many the world holds. A pond that
  is not in view has no row: that is not a problem, so the old "not drawn" line names only what
  the renderer cannot draw at all.
- **The inland waves and freezing of the old sea-outline path are gone**: VisionCraft's pond
  material ripples by the wind itself; the freezing of still inland water in a cold winter is open
  again (it was drawn by the sea's `freezes`).

### 2026-11-26: The sun's shadows are filtered per preset, PCSS on request

The roadmap promised "filtered shadows (PCF, soft edges) instead of stair-stepped shadow edges".
VisionCraft's renderer (pinned rev `41e92ca`, the integration branch) filters the sun's cascaded shadow maps by
`Quality::shadow_filter`: one hard tap, PCF with 4, 9 or 16 taps (the 16-tap disk over a radius in
the world), or percentage-closer soft shadows (a penumbra that grows with the distance between a
receiver and its occluder, at most a radius in the world).

- **The presets keep their pictures where they were, and high gets the soft edge.** Low and medium
  filter with 4 taps (what their `soft_shadows: false` was); high filters with 16 taps over 3 cm
  with the full shaders (it filtered softly with 9 taps before, under `soft_shadows: true`). The
  presets' `fast_shading` shaders compile the 9- and 16-tap filters as 4 taps, and they left holes
  in surfaces on Intel's Mesa driver, so live frames never use them: the soft edges are real.
- **PCSS is an opt-in over the quality**, for live frames (`--shadow-filter pcss
  --shadow-radius M` in the window) and for a picture (`view.render`'s `shadow_filter` and
  `shadow_radius_m`, `gamecraft-cli render --shadow-filter --shadow-radius`), with the 16-tap disk
  and the harder filters. Chosen over a fourth quality: a filter is one setting, not a preset of
  twelve, and an agent asks for it per picture.
- **A picture with a filter of its own is a photo of one sample through a pinhole** (VisionCraft's
  `photo_begin` with `Lens::SHARP`): the only still it draws with a quality of its own. Its plants
  keep their finest levels twice as far. A picture without one is drawn by `render_still` at the
  highest quality, as before. The answer's `shadow` says what was used.
- **A radius needs a 16-tap filter** (`pcf16`, `pcss`): the 4- and 9-tap grids are texel-sized and
  ignore it, so `shadow_radius_m` with any other filter is an error that names both, and the range
  is 0 to 1 metres (VisionCraft sanitises it so).
- No pinned state hash moved: the filter is render-side. No picture hash is pinned in the tests
  (pictures are checked by their pixels); the pictures of the example valley were rendered before
  and after and looked at (`docs/roadmap.md`, item 9).

### 2026-11-26: A window frame does work in proportion to what moves, not to the entities

A play test of a world with about 525 000 entities and one character ran at 1.5 frames per second:
91 % of the main thread went to about 28 walks of every entity per frame (a slow frame runs four
ticks). Decisions:

- **The state hash is a choice of the caller.** `sim.step` and `sim.state` take `hash` (default
  true) and leave it out of the answer when false; the hash visits every entity that has health, so
  a window that never reads it does not pay. The default keeps every pinned answer. Chosen over a
  cached or incremental hash (a second source of truth for the oracle of determinism, to keep in
  step with every command that changes health).
- **The journal hashes only when the session says so.** `Session::set_journal_hashes(false)` (the
  window sets it) records a hash only every 600 ticks and hashes `final` when the journal is read, saved
  or the simulation stops, so a replay still compares state; the file format is unchanged, and
  `replay` says "ticks only" when a journal has no hash to compare. Sessions that do not opt out
  record as before.
- **Characters come from the simulation's bodies**, one per character in id order, for the answers
  of `sim.step` and `sim.state`, the window's poses and its player. While nothing plays, the
  window lists characters once per revision of the view.
- **The renderer syncs from a change list.** `WorldRenderer::sync` keeps the world of its last sync
  (a copy is one reference count) and asks `World::changed_entities_since` which entities differ;
  the geometry key, the lights and the water plan look at those only. An unchanged world costs
  O(1); a moved character O(characters); a removal (the one case the change list cannot give) falls
  back to one full pass. Lights are kept per entity so a lantern that walks costs one update.
- **The asset hand-over does the same** against the world it last looked at, and forgets that world
  wherever the host's catalog of assets changes.
- **The spatial index keeps the members found everywhere as a set.** Every query adds them, and
  it used to find them by visiting every member: one walk of the world per solid test, about a
  millisecond a tick at 300 000 entities.
- **The terrain's lists are shared between copies of a world** (`Shared<T>`, copy on write for
  `layers`, `paint_rules` and `edits`): the window copies the world every frame, and each copy
  cloned every edit's strings.
- **`entity_walks` counts every walk over the entity store** (`World::entities`, validation,
  serialisation), not only `World::entities`.
- **Messages name their recipients from the bodies** too (`sim.state` lists them every frame).
- **Tests count walks, not milliseconds.** `gamecraft_world::entity_walks()` counts calls of
  `World::entities` on the thread; a test asserts a window tick, a game frame and a renderer sync
  make none, in a small and a large world.

### 2026-11-26: Attachments are a tree on the model component, placed through sockets the host measures

Roadmap item 14 asked for attachments as separate models on nested sockets, with the full rotation
of a socket applied on the render side only. Decisions:

- **The recipe is data of the `model` component**: `attachments: [{socket, asset, scale?,
  attachments: [...]}]`, a tree readably nested, written only when there is one, so a world without
  attachments keeps its text and its hash. Chosen over entities of their own (an attachment is not
  a thing an agent places or finds: it is part of its root entity, moves with it and is removed with
  it; ids, layers and undo for every screw would be noise) and over a flat list with parent
  references (a tree reads as it mounts, and the file is the format people edit).
- **A socket holds one attachment**, so a path (the chain of socket names from the entity's model)
  names one attachment, and a command can act at any depth. `attachment.add` to a mounted socket is
  refused, with the command that swaps; a file with two on one socket is refused.
- **Sockets are derived data** like the bounds: the glTF nodes `socket_<name>` of a model (position
  and full rotation in the asset's axes) are measured by `gamecraft_project::inspect` and handed to
  the session (`Session::set_model_sockets`). The world document never reads the asset. An asset
  whose sockets were not measured (a world opened alone, without its pack) gives no place, and
  `attachment.add` says so instead of guessing.
- **Where an attachment lands** is composed in `f64` through `glam`'s `libm` maths, operation for
  operation, on every platform: the entity's frame (position, yaw, scale and the model's scale), then
  for each attachment of the chain the socket's frame and the attachment's scale. An attachment's
  origin meets its socket and its axes are the socket's: +Y is the outward normal, +Z runs along the
  parent's length.
- **Removing one that holds attachments refuses** unless `cascade` is given: the safe default is the
  one that loses nothing by surprise; an agent that means to take a branch off says so.
- **The simulation treats an attachment as part of its root entity**: no collider, no mass, nothing
  it changes yet; the state hash covers the document, so a world with attachments hashes as it
  reads. The renderer draws each as its own item at the socket's full rotation, following its
  entity between ticks as the entity's own model does; on a downed character it lies with the
  character's model. A hidden character (a first-person view's own body) keeps its attachments: they
  are what the player holds.
- **An attachment changes level where its root entity's model does** (2026-11-27, from a play
  test: a mounted gun went to its coarse level at 5.8 m while its vehicle kept its finest). Its
  switch distances are the root's (the root component's `lod_distances_m`, else the root file's,
  else the rule from the root's size), as many of them as it has changes of level; its draw
  distance stays its own (its file's, else the rule's for its size), never beyond the root's.
  Chosen over the distances of the attachment's own extent (what is mounted is seen at the size
  of what carries it, never larger) and over drawing it as far as its root whatever its size (a
  small part without levels would then be drawn for kilometres: it keeps the rule's four pixels).
  A pack that wants it anyway says so per attachment, `draw_distance: "root"` (2026-11-27, a
  game's builder: a vehicle's weapon mount is drawn while the vehicle is): the attachment's draw
  distance is then its root's. Written only when it is `root`, so a world that does not use it
  keeps its text and its hash.
  A level the root has no distance for (an attachment with more levels than its root) keeps its
  own. With all its ends given in metres, an attachment's item is kept where it is nearer where
  a cell's merged mesh takes over, as one without levels always was; before, an attachment with
  levels was stretched to that take-over whatever its root did, and could outdraw a root that
  stops nearer.

### 2026-11-26: Collision from a model's own geometry by `*_collider` nodes or a box per mesh, and hidden shapes

A model collided as its bounding box, so a doorway in a building model was cosmetic. Most
engines let the asset say what it collides with (Unreal's `UCX_`/`UBX_` meshes, Godot's `-col`
suffix, Unity's colliders per mesh) and otherwise take each mesh as a box or a convex hull.

- **The collider is the component's choice**: `collider: "box"` (as before), `"mesh"` (new) or
  `"none"`. Chosen over finer collision for every model automatically: a world that does not use
  the new collider keeps its file text and its hash, to the bit, and a tree of leaf cards or a
  vehicle's mirrors keep their one box. A file may later carry a default for its asset
  (`asset.extras.gamecraft.collider`), as the levels of detail do.
- **`*_collider` nodes when the file has them** (`is_collider_name`: the suffix in any case, on
  the node or on its mesh; the node and everything below it is never drawn, counted or measured
  in the bounds): one box per node. **Both spellings of the suffix are read, `_collider` and
  `-collider`** (the orchestrator's decision: packs already use both, and refusing one would
  make a pack's collision helpers drawn and its colliders the whole box without a word).
- **Collider nodes count in the scene** (the default scene, else the first), where both readers
  of a model walk: one so named outside it is not read, and the bounding box stays the collider,
  as it was (2026-11-27, after a play test found a pack whose colliders all stood outside the
  scene and nothing said so). Chosen over reading them where they stand in the file (outside the
  scene a node has no place in the model) and over a box per mesh behind the file's back (the
  file says it has colliders, and other parts would move the hash of a world that uses the
  model): the file is fixed, not guessed around. `asset.list` says it, naming the nodes and the
  fix (`collider.note`, and the model's `warnings`).
- **Else a box per mesh of the finest level that draws**, axis-aligned in the entity's frame: the
  simplest deterministic thing (the same `f64` products as the bounds, on every platform), cheap
  for the spatial index (boxes are what it holds) and enough for a building made of wall, floor
  and lintel meshes. Chosen over convex hulls (a hull needs a new dependency or a solver, and a
  hull of an L-shaped wall fills the corner again) and over trimesh collision (character against
  triangles is M4). A mesh turned in its file gets the box around it there, so collider nodes
  are best drawn as axis-aligned boxes. More than 256 parts fall back to the bounding box with a
  sentence, and until the host hands the parts over the model collides as its bounding box:
  never less collision than before.
- **The parts are derived data** like the bounds: measured by `gamecraft_project::inspect`,
  handed to the session (`Session::set_model_parts`: the document, the history and the running
  world), placed by the entity's yaw and scale, one solid per part, in the index with the
  entity's footprint, hit by rays as the nearest part. The static hash writes them (a mark of
  their own) only for models with the `mesh` collider, so no hash made before moves.
- **A shape with `visible: false`** is a collision helper: written only when false (so no file
  or hash moves), drawn nowhere (items, far levels), and kept by everything that collides or
  casts. It takes `entity.add`, `entity.set`, `entity.set_component` and prefab children like
  any field of a shape. Chosen over a separate "collider" component (a shape already is the
  collider: only its drawing is unwanted).

### 2026-11-26: Water is a component, an outline and a level; wading slows by depth and deep water is refused

The roadmap promised "water: sea level, lakes, rivers, through VisionCraft's water". What
existed: `environment.sea_level_m`, which is a datum (how high world y = 0 is above sea level,
for the density of the air projectiles fly through), not a surface; VisionCraft's renderer draws
one water surface per scene, a level with an optional outline of 64 points; its own world model
has one sea per project, with a knee-deep limit where walking stops. So the smallest addition
that uses all of it:

- **A `water` component**: an entity is an area of water, a flat surface at `level_m` over an
  `outline` (3 to 64 points in the entity's frame) or everywhere. Chosen over one water surface
  per world (VisionCraft's model): an entity gets ids, names, layers, undo, prefabs, replication
  and pack overrides for free, the simulation and the queries can know any number of areas (a
  town's river and its lakes), and the game master adds a pond with `entity.add`. The renderer
  draws one surface, as it can: the sea when there is one, else the largest area, and names the
  others in every picture's problems. When VisionCraft draws several, the component is ready.
- **`water.add` and `water.set`** take a world height and world points, as `road.add` and
  `road.set` do, and keep them in the entity's frame (the entity stands at the outline's centre
  on the surface). `entity.add` takes the component as given.
- **Wading, by depth**: full speed up to 0.5 m (knee-deep), falling linearly to 0.4 of it at
  1.5 m (chest-deep on a 1.8 m character). **Deeper water is refused**: a character does not
  step in (the step is not taken, as a wall blocks it), and one that is in it moves at the
  slowest share until it is out. Chosen over VisionCraft's flat stop at 0.6 m (a soldier fords
  a river chest-deep; slowing by depth reads well and keeps a map traversable) and over
  swimming (buoyancy, a third state of a body: M4 and M6). A speed share that reached zero
  would trap a character dropped in deep water, so the slowest share stands and the refusal is
  a one-way door.
- **Nothing else changes**: rays, lines of sight and projectiles pass through water; the depth
  follows from positions, so the state hash needs nothing new; a world without water takes the
  same code path as before, to the bit (the wading code returns early without water).
- **The waves follow the wind** (Pierson-Moskowitz's fully developed sea, capped at sea state 6);
  an outlined area is inland water with little fetch (waves under 1 m), as in VisionCraft's own
  model. Constants with names in `gamecraft-render/src/water.rs`; a first rule, to be replaced
  by per-water data when a pack needs it.

### 2026-11-26: A world file finds the pack above it, and an export says what it needs

`view.render` of a world file inside a pack drew magenta boxes for every model: nothing told the
host where the pack's `assets/` folder was. A world file refers to its models by their paths
inside a pack (`models/crate.glb`), so it needs the pack, and the question was where that comes
from.

- **The nearest `pack.json` above the file**, as most engines find the project a scene belongs
  to (Godot finds `project.godot` by walking up from a scene given on its command line; Unity
  and Unreal find the project by the folder the scene is in). Chosen over a world that records
  its pack (a path inside a document goes stale when either file moves, and a file sent to
  someone else points at a folder they do not have) and over always naming the pack (a world
  file inside its pack should just work). The climb stops at the host's read root, so automation
  reads nothing it was not given; the command line and the window, which were given the file
  itself, widen their reach to the folder that holds the pack, where its dependencies lie
  (`../game`).
- **The pack given wins**: `file.open {pack: DIR}` and `gamecraft-cli --pack DIR` (the host's
  pack, for every world file opened later without `pack`) come first, and `pack: null` wants
  none even above a pack. The command line refuses `--pack` on a project folder, which brings
  its own assets.
- **Only the assets are read**, not the worlds: a pack of 60 000 entities in cells opens a
  world file as fast as a small one. Each pack of the chain passes the licence gate as for a
  project; a broken one is an error naming the file, and the sentence says the world opens
  without it with `pack: null`. The models are measured and their bounds reach the session with
  the world, so a solid model collides from the first tick; the renderer is handed their files;
  `asset.list` and `asset.credits` list the pack's assets as a project's.
- **A world without a pack is said in one sentence**: the renderer names each model it cannot
  draw; the host adds one sentence naming them all, why (no `pack.json` above the file and none
  given, or the pack has no such file) and what to do. An agent reads `problems`; one sentence
  with the remedy is what it can act on.
- **An export says what it needs, and carries its assets only when asked** (changed
  2026-11-27). `project.export` writes one `.gamecraft` file; its answer names the pack that has
  the world's models (`pack`), the files it needs of one, licence records included (`needs`),
  and the models no pack has (`missing`). The file draws its models when it lies inside that
  pack or is opened with `--pack DIR`. With `with_assets: true` the files of `needs` are also
  copied into `assets/` beside the file, at the same paths, and a `.gamecraft-export` marker
  makes that folder an export's own: opened, the file takes its models from it as from a pack
  (id `export`), through the same licence gate, last after the pack given, the host's and the
  one above. The same flag carries the ground (2026-11-28, after a skirmish in the browser
  found a world without any): the tiles of the world's heightmap are copied into
  `terrain/heightmap/` beside the file, at the paths a project has under `worlds/<world>/`,
  and the window's page reads them there with the reader of a project (`read_tiles`: one
  reader, so the browser cannot get other samples than the window) before the simulation
  starts. The samples are not a pack's files and no licence question: the bytes are the
  document's own. Natively the same since 2026-11-28: `file.open`, which every native entry
  point opens a world file through (the window's `gamecraft FILE`, `gamecraft-cli run`,
  `render`, `play` and the servers), reads the tiles beside the file with that reader when
  the document names a heightmap and holds no samples, and its answer says what it got in
  `heightmap` (`{tiles, error}`): a missing or bad tile is named and the world opens anyway,
  without ground until the tiles are back (nothing stands on it; `sim.start` says why), as a
  project opens with a bad tile. One code path, not a reader in the window and one in the
  command line: the page's own path was the one no native test could see, and it was the one
  that broke. Until 2026-11-27 this carried nothing, because copying a pack's files beside a
  loose world file would make a second, half-pack on disk that the licence gate does not know;
  the folder is now known to the gate (it is read as a pack), written only on request and read
  only when marked, which answers that. An export writes over files only in its own folder
  (with `overwrite`): a pack's or a hand-made `assets/` is never changed, a different file
  there is an error and nothing is written. Still chosen over embedding models in the world
  file (the document is copied by every command and every undo step). A bundle in one file is
  distribution (M11, "packaging a game and its mods").

### 2026-11-26: A uniform grid over the ground plane for what a ray or a character can meet

On a world of 300 000 entities (boxes and prefab instances with their children over 8 km) a
ray walked every entity: 44 ms a kilometre of ray and 43 ms a line of sight of 300 m in
release, and a tick with eight walkers tested millions of solids (52 ms against 16.7). The
spec asked for well under a millisecond and a tick well under its step.

- **A uniform grid of 32 m cells** (`gamecraft_sim::index`, `SpatialIndex`): every entity with
  a shape, a model's collider box or a road is a member of each cell its footprint touches
  (the smallest box around what the simulation collides with and the renderer draws). A road
  is a member of the cells its own segments touch: the box of each segment widened on every
  side by the larger of the half widths at its ends, so that a road crossing a whole town is
  looked at only where it runs (2026-11-26, on a review of the first version, where the box
  around a road's whole line touched more cells than the grid holds and every ray tested
  every road). A ray walks the cells its ground projection crosses (Amanatides and Woo) and
  tests only their members; a character takes the members of the cells around it. Chosen over
  a BVH (a grid is rebuilt and updated in place far more simply, and the world is flat: two
  dimensions are enough) and over trees of bounding boxes per entity (the same). 32 m because
  a kilometre of ray then crosses some 40 cells and holds about 215 entities on that world
  (225 with 300 roads crossing it), and a character's square touches one to four.
- **What the index cannot place is found everywhere**: a shape's or collider's footprint over
  more than 256 cells, a road over more than 16 384 cells (none of a place: a straight road of
  ten kilometres is some three hundred), a character, a footprint without a box. All are few.
  A ray that would cross more cells than there are members to look at looks at every member
  instead (a small world).
- **It changes no result.** The candidates are a superset of what a walk hits, each is tested by
  the same code, and the two places where order decided something are settled as the walk in
  id order settled them: a ray keeps the first of equal distances, which was the lowest id;
  the solids around a character are sorted by id before they push (a push depends on the
  order). A character carried by a push out of the square its solids were gathered in (placed
  deep inside something large) is pushed again from the same start with the square grown as
  far as it was carried, which is complete again, and after four tries over every solid, which
  is the old computation. Tested to the bit: 800 random rays and 400 lines of sight over a
  mixed world, with skips; every existing suite of positions, hashes and combat.
- **Built once, updated for what changed.** The simulation builds it with its solids when the
  world is taken over and updates it from the world's own list of changed entities
  (`World::changed_entities_since`: the shared-subtree diff of the entity map); when that
  list cannot be made (something was removed, a prefab changed) it is built again. The
  session keeps one for the document the first time a query needs it and updates it the same
  way, including through undo and redo; while playing the queries use the simulation's.
  Derived data: it is never written, hashed or undone.
- **Characters are a list, not cells**: they move every tick. The code that looked for them by
  walking every entity (a projectile's hits and `heard`, a behaviour's enemy, the game master's
  sight) walks the list.
- **The work is counted**, not only timed: `ray::cast_counted` says how many entities were
  looked at, `Sim::solid_tests` how many solids the steps tested; `at_scale.rs` asserts the
  counts and prints the times.

### 2026-11-25: A scale per axis, one number in the file when the three are equal

One deck prefab for every span length (roadmap item 7) needs an instance stretched along its
length and nothing else: with a uniform scale a 10 m deck made 40 m long is four times as wide
and thick, and its posts four times as tall.

- **`Scale`** (`gamecraft_world::scale`): `x`, `y` and `z` along the entity's own axes, each
  0.001 to 1000. In a file, and in every answer, one number when the three are equal to the bit,
  else `[x, y, z]`; three equal numbers read as one scale and are written back as one. So every
  world made before has the text it had, and the state hash it had, since the hash covers the
  text: the pinned examples did not move. The cooked form keeps an enum (format 3: older caches
  are ignored and built again).
- **Shapes, models and children take it along their own axes.** A box stays a box: the renderer's
  placement takes a size per axis, and so do the collider box, the rays and the solids. A
  prefab's children take the instance's scale **in the instance's frame**, as most engines do:
  each offset is scaled axis by axis before it is turned, and a child's own scale is the
  instance's turned into the child's frame. A child turned by a right angle (or any multiple of
  it) has the instance's x and z swapped; turned by any other angle it keeps the scale along its
  own axes as it is, since a box scaled across a skew turn is not a box. Full orientation
  (2026-11-28) keeps this rule: a child's own scale under a tilted instance is still turned by
  the yaw of its relative turn, the one frame a scale per axis has there. `entity.set {scale}`
  rescales what is below the entity the same
  way: a derived child to the bit, an entity with a scale of its own by the ratio in its own
  frame. A span stretches the length only now (`[1, 1, scale]` along its own z) and stands
  upright. `entity.scatter {align: "slope"}` tilts a copy to the ground with the full
  orientation (done 2026-11-28; its own decision, above).
- **What has one size takes the middle of the three** (`Scale::middle`): the width of a cylinder
  or a sphere (a cylinder's height is the y scale), a plant, a character's model body, a road's
  width (its points follow x and z), the height of a light's spot over a box and of a framed
  camera. Stretching something along one axis leaves those as they were; scaling it on two or
  three takes them along. The simulation and the renderer use the one rule, so what is drawn is
  what is collided with; a sphere is never drawn as an ellipsoid.
- **Level of detail and the index take the largest of the three**: a model's extent across grew
  most, and `WHERE scale > 1` in the project index should find a stretched deck.
- Chosen over scaling the children only at spawn (`entity.set {scale}` would leave them), a full
  matrix per entity (a turn is three angles, not sixteen numbers), refusing a per-axis scale
  (a deck's posts are cylinders, and the middle rule is what a modeller expects), and always
  writing `[x, y, z]` (every file and every hash would change).

### 2026-11-25: The ground is asked for while building, and a span is placed from two ground points

A generator of a large map had to copy the engine's sculpt maths to put bridge ends and pier
feet at the right height, which breaks with every sculpt op the engine adds. So the engine
answers the question itself, and places what depends on it.

- **`query.ground {points: [[x, z], ...]}`** is `query.ground_height` for up to 65 536 points in
  one call, from the document's own height field (a recipe or a heightmap, with the sculpt
  edits, the paint and the rules), before any simulation runs, in a script and over MCP. One
  answer per point, in the order given, nulls where there is no ground, exactly what the
  single-point query says for that point (one function answers both). Chosen over a raster
  answer (a generator has a list of places, not a window) and over batching in the protocol
  (a script is a fixed list of steps and cannot join many answers into one).
- **`at` takes `offset_m`** on `entity.add`, `entity.set` and `prefab.spawn`: the base stands
  that high over the ground. Refused without `at`, never ignored.
- **A span is `{from, to, offset_m?, length_m?}`**, on `entity.add` and `prefab.spawn`. What it
  places stands level at the midpoint, its base on the **higher** end's ground plus the offset
  (a deck never sinks into the ground it spans; over sloped ground the lower end is left above
  its ground, and the answer's `ends` say how far, so the generator can place an abutment or a
  pier), it faces from `from` to `to`, and it is scaled so that its length along its forward
  axis spans the two ends. The length is `length_m`, or measured: an entity's box along z (a
  cylinder's or a sphere's diameter), or a prefab's smallest box around its children's shapes
  and models with bounds, nested and turned children included. A thing whose geometry is not
  centred on its origin is still centred on the span: its origin goes past the midpoint.
  Chosen over a tilted span (entities turn about the vertical axis only until M3), over the
  mean of the two heights (it buries one end), and over guessing a length for a model without
  bounds (the span asks for `length_m` instead).
- **Uniform for now.** A span scales the whole thing, its width and height with it, since an
  entity's scale is one number; per-axis scale (roadmap item 7) makes a span stretch its
  length only.
- **A prefab instance's scale reaches its children.** It did not: a scaled instance's children
  stayed where the prefab put them, at scale 1. Each child now stands at its offset times the
  instance's scale, at that scale; `entity.set {scale}` rescales everything below the entity;
  an unedited child stays derived data, to the bit. No example of this repository has a scaled
  instance, so no pinned hash moved; a world made before, with scaled instances, shows its
  children scaled from now on.

### 2026-11-25: A heightmap at full resolution is a source, named by its content

The control grid (2026-11-21) carries the landforms at 30-60 m; a game built an 8 km map at 4 m and
needed the ground itself at that resolution. `TerrainSource` gains `heightmap`: `cols` x `rows`
samples (2 to 2049 a side; 1-4 m is usual), interpolated over the square exactly as the grid is,
with the sculpt edits, the paint and the rules on top as before.

- **The document names the samples and does not hold them.** `world.json` says `cols`, `rows` and
  `content`, the hash of the samples; a kilometre at 2 m is half a million numbers, too many for
  text and for the copy of the world every command works on. The host hands them to the engine
  (`Session::set_heightmap`), which takes only what the document names: other samples, or another
  shape, are an error that says both. The text, the revision and the history do not move: the
  samples are not an edit.
- **A source is a file of the project**, committed with it: `worlds/<world>/terrain/heightmap/
  tile_<tx>_<tz>.bin`, tiles of 128 cells (129 x 129 samples, neighbours sharing a border row), in
  the shape of the derived field's cache (`GCHEIGHT1`, the tile's place, f32 samples). Not the
  cache: that is thrown away at will, this is made only by importing again. A tile that is missing,
  cut short, a link out of the pack or of another content than the document names is said when
  the project opens, and the project opens without ground; the derived cache is not used either,
  since the next sculpt would rebuild from nothing.
- **`terrain.import` reads what needs no new dependency**: a PGM (P5, 8 or 16 bits, which every
  GIS tool exports), rows of text, raw 16-bit integers and raw 32-bit floats (little-endian);
  `scale_m` and `offset_m` turn raw numbers into metres (height = number x scale + offset). The
  square is centred on the origin as every terrain is, of side `size_m`. A georeference (origin,
  projection) is the importer's business, not the engine's; of a GeoTIFF the engine reads what
  sets the scale and what would make a height wrong (the next decision), nothing else.
- **GeoTIFF is read by a small decoder of our own, not by the `tiff` crate** (2026-11-27). The
  crate builds for `wasm32-unknown-unknown`, but it is a new dependency the engine's rule does
  not allow, and most of it (other compressions, bit depths, colour spaces, BigTIFF) is of no
  use to a height raster. `gamecraft-project::geotiff` reads exactly what elevation rasters
  come in: a classic TIFF in either byte order, one band of 16-bit unsigned, 16-bit signed or
  32-bit float samples, uncompressed, LZW or Deflate, in strips or tiles, with horizontal
  differencing (Predictor 2). Everything else is refused by a sentence that says how to save
  the raster again. From the georeference the decoder keeps three things. The sample spacing
  (ModelPixelScale) sets the terrain's scale: the raster's width, (cols - 1) x the spacing, with
  one cell a sample, and a `size_m` or `cell_m` that differs is refused naming both values, so
  real ground is never imported at a wrong scale by accident (a raster wider than a terrain is
  cropped or resampled first). The no-data value (GDAL_NODATA) is refused where a sample holds
  it: the raw importer has no rule for gaps either. A geographic CRS is refused with a sentence
  saying to reproject, because its spacing is in degrees; a projected one in feet is refused
  too, and a raster without georeference is read as the raw formats are.
- **Until the samples arrive there is no ground**, and whatever needs it says so (`terrain.set`
  with kind `heightmap` names one; `terrain.import` names it and hands the samples over in one
  step). A running world takes the samples between ticks as any change. `sim.start` and
  `sim.step` refuse meanwhile, with that sentence: without ground every character falls
  forever, silently (a review fix of the same day).
- **Nothing is lifted for edits**: what the survey already holds belongs in the file (bake it
  there), the 1 024 edits are for what a game master changes over it. Open: a command that bakes
  a world's edits into its heightmap.
- **The samples are plain numbers**, so the simulation's determinism is not touched: no
  trigonometry, a `BTreeMap` for the tiles, no file and no clock below the host. The state hash
  covers the document, so two worlds that name one content hash the same; for the samples the
  host is trusted, as for a model's triangles.

### 2026-11-25: A cell's static geometry is merged for the distance, in memory

Per-model levels (the decision below on levels of detail) still draw every instance: a district
of 300 000 instances is 300 000 instances to submit whatever their level. So the ground is cut in
cells of 128 m and each cell's **static** shapes and models (characters excluded: they move) are
merged into one mesh per material, every model at its coarsest level, as most engines do offline
for their far levels (Unreal's HLOD, clusters and impostors). The merged mesh takes over where the
cell is farther than the largest draw distance of its own items (at least 300 m) and draws until
20 km, the far plane of a view. Chosen 128 m because a cell of a project (512 m) can hold a whole
district, and 64 merged meshes for a kilometre squared are few enough; chosen per cell, not per
block within it, for the same reason.

- **No hole at a cell's corner, and no flicker where both draw.** The renderer measures an item's
  distance to the box of its cluster of instances (8 m) and the merged mesh's to the cell's box: a
  cluster at a cell's far corner is up to a cell's diagonal farther than the cell. So the cell's own
  items draw until a diagonal past the take-over distance, and every merged entity is pulled
  towards its own origin by 0.25 % a side, or 2 cm on an axis longer than 8 m, so where both
  draw the copy stays inside the real geometry. (At first every axis lost 0.25 %: half a
  percent of a 200 m wall is half a metre, and beyond the band its merged copy showed a gap
  where it met a block; a review fix of the same day, checked on pictures.) The depth buffer
  cannot tell the copy from the real one 300 m away on a thin shape, so in the band their
  faces fight faintly; that is for a reversed-Z depth in VisionCraft, as for roads. A
  VisionCraft item's first level starts at distance 0, so the near level of a merged item is
  an empty mesh.
- **A take-over follows the cell's farthest-drawing item**, so a landmark that draws to 3 km holds
  its whole cell at full detail until then: the items are grouped per asset, distances and
  take-over distance, not per cell, so a cell cannot cut one of its items short and an item draws
  on only where merged meshes take over (a cell with a landmark in it does not hold every copy of a
  model in the world). The distances of the size rule are the cell's to move; a distance given in
  metres (the component's, the file's) stays where it is when it is nearer: what a file says to
  stop drawing is not drawn, merged or not. Chosen over per-cell items (an item per cell per
  asset: many more items for the near field) and over cutting a user's `draw_distance_m`.
- **Built again only where something changed.** A cell's content is hashed (its entities' ids,
  poses, shapes or models, and the assets revision); a rebuild makes a cell's merged mesh again only
  when its hash, its assets or its take-over distance changed, and keeps the rest as uploaded. The
  meshes are in memory, and a copy of each is in the cooked cache of the project when a host has a
  folder for it, keyed by a hash of what the level is merged from and loaded at the next open
  (2026-11-29, *The far levels of a project are cooked to its cache*).
- Not merged: plants (items per species, seed and growth; a district's trees matter as much as its
  buildings), roads and terrain; a cell over 4 M vertices keeps its own items and says so.

### 2026-11-25: A bake replaces what the script owns, and the result is kept, not the script

A game that generates a large world (62 000 entities from an OpenStreetMap extract, 295 000
with prefab children) kept its script: one file, unreadable diffs, a full rebuild on every
change. `gamecraft-cli project bake SCRIPT --into DIR` now runs such a script and saves the
result as a project of cells in one step. The script is a build artefact (`.gitignore`); the
generator and its sources and the cells are committed (`guide/generated-worlds.md`).

- **What a re-run replaces: the layers the script writes, and its own terrain edits.** Chosen
  over replacing the whole world (hand edits in other layers, prefabs and assets would be lost
  every time) and over tracking every entity a script made by an id of its own (a new id scheme
  for one command). The bake writes what it owns in `worlds/<world>/bake.json`: the layers
  (every layer a step names, the default layer, the layers of the previous bake) and the places
  of the terrain edits it added. A re-run removes those entities and those edits, then runs the
  script; when the terrain was sculpted by hand after the last bake it refuses, since a re-run
  would stack its edits.
- **The same script gives the same files.** That needed one change in the project's save: the
  string id of an entity of the root pack that is gone is free again (the ids of dependencies'
  entities stay taken, for their removal lines). Before, a re-bake moved every entity to a new
  id (`box-0` became `box-0-2`) and rewrote every cell. In cells the runtime ids follow the
  order of the cells, so a script run directly hashes the same as its bake only with one file
  per layer.
- **Nothing is written while a step can still fail.** A new project is made after the whole
  script ran; an existing one is saved after. A failing step names the script line, the step
  and the command.
- **The script is read one step at a time** (a reader over the bytes between the brackets of
  the JSON list, with the line of every step), so a hundred thousand steps cost no more than
  one: 100 000 entities bake in about 14 s and 580 MB.
- **`entity.remove_many {ids}`** (one pass, checked once) because `entity.remove` per entity
  walks the world once (a removal makes the session validate every entity, and
  `World::remove_entity` scans for children): removing a layer of a hundred thousand one by one
  took over an hour; in one command it takes seconds. An id or a name that no entity has is an
  error naming it: an id used to be skipped in silence, so a typo in a generated list removed
  nothing and said nothing (a review fix of the same day). The bake passes ids it has just
  read from the document, so a re-run never meets one that is gone.

### 2026-11-25: Models change level per ground cell, at distances from the file, the component or their size

One 100 x 100 m block drew 360-430 k triangles per view; a district must not scale linearly.
The mechanism was already in VisionCraft's renderer (`add_lod_item`): the parts of an item
that end at the same distance form one level, the instances of an item are grouped in cells
of 8 m on the ground, each cell takes the level for the distance from the eye to its box (1 m
of hysteresis, a dissolve between two levels), a cell beyond the last distance is not drawn,
and cells and items are culled against the six clip planes. GameCraft's adapter handed every
model one level with an infinite distance. What was missing was the content and the distances.

- **Which geometry is which level** is read from the file by two conventions: names ending in
  `_LOD<n>` (Unity, Unreal, most exporters) and the `MSFT_lod` extension. Both are found by one
  walk in `gamecraft-project::lod` that the host's `inspect` and the renderer's parse share,
  so `asset.list` reports the levels the renderer draws, to the bit. Chosen over one
  convention (files in the wild use either) and over a way of GameCraft's own to mark levels
  (nothing should have to be added to a model by hand). Every level of a group is drawn where
  the group's finest node in the scene stands, since that node is the one the author placed; a
  level's own transform is ignored. What is broken (a coarser level with more triangles, a
  missing level, an id that points nowhere) is a warning naming the asset, never an error:
  the model is drawn as well as it can be.
- **The distances** come from three places, each winning over the next: the `model` component
  (`lod_distances_m`, `draw_distance_m`), the file (`asset.extras.gamecraft` with the same two
  fields, else `MSFT_screencoverage`), and a rule from the model's size. For the file's
  distances, glTF `extras` was chosen because it is the standard place for what an
  application adds to a file: the artist's distances travel with the artist's model, through
  `asset.import` and mods, and the browser build reads them from the model itself. A file of
  its own beside the model would have needed a place in the licence gate; the licence record
  is a licence record.
- **The rule** is a screen-size rule at a reference view, 1080 pixels high at 60 degrees: a
  level ends where the model's extent across (the diagonal of its box) spans a quarter of the
  view's height for the first change, and a quarter of the previous share for each next one;
  the model is drawn while its extent spans 4 pixels. In metres: 3.5, 14, 55, ... times its
  extent, drawn to 234 times its extent (a crate 0.9 m on a side to 364 m, a house 15 m
  across to 3.5 km). Chosen over distances that follow the picture's size and field of view:
  the renderer takes one distance per level per item, a scene is not rebuilt when a window
  resizes, and an agent's numbers should not change with the size of its pictures. Pictures
  are always drawn at the highest quality, where the metres are as written; a live frame at a
  lower quality switches sooner, as it does for everything in the renderer (40 % at low,
  50 % at medium).
- **No mesh is simplified** (it would need a new dependency): a model without levels keeps one
  level and is still culled beyond its draw distance. Automatic levels are the next step if
  the packs' models turn out not to carry any.
- **What was drawn**, per model and per level, is counted again on the CPU by the renderer's
  own rule (`gamecraft-render/src/culling.rs`) and comes with every picture (`view.render`'s
  `stats.models`): the renderer's own statistics are frame totals. An agent cannot look at
  pictures; numbers are how it checks. The count of a picture is exact, since a picture starts
  settled (no hysteresis, no dissolve); a live frame differs for the few frames a hand-over
  dissolves over.
- **A character the camera follows is never culled by distance**: it has an item of its own
  without an end, built again when the followed character changes.

The review round of the same day settled the rest:

- **Scattered copies share items by buckets of scale.** A `scatter` with `scale_range` gives
  every copy a scale of its own; one item per copy would have put a thousand draws in every
  pass and shadow cascade. Entities that show an asset with the same component distances now
  share one item per bucket of scale (steps of 1.25) wherever a distance follows the scale
  (the rule's, or the file's screen coverage); an item's distances are computed for its
  bucket's upper scale, so no copy disappears early. Distances given in metres, on the
  component or in the file, do not follow the scale: every scale then shares one item.
- **A live view is counted at its quality.** The renderer divides every distance by the live
  quality's share (40 % low, 50 % medium, 100 % high); `count_models` and `frame_stats` do the
  same, and a picture, always drawn at the highest quality, counts at 1.
- **A level without geometry is left out.** As the last level of a file (common with
  `MSFT_lod`, whose last id is often a node without a mesh) it means "draw nothing from
  here": the model ends where that level would have started. In any other place the level
  after it starts where it would have. A problem line names the asset either way; left in,
  the empty level would have shifted the renderer's levels.
- **A coarser level keeps its own rotation and scale** and loses only its translation, since
  a modelling tool lays the levels out side by side.
- **The box of a model is its finest level's**, measured over every vertex of that level,
  strips and fans included, by the host's reader and the renderer's alike (one size for both):
  what most engines collide with. So the collider bounds of an asset with levels differ from
  a box over every level's vertices, and a journal recorded with such an asset before this
  change replays to another hash. None of the pinned examples uses an asset with levels: the
  CLI's golden hashes did not move (`cargo xtask ci`). `lod_distances_m` and `draw_distance_m`
  change a picture, not what moves next, and are left out of the simulation's static hash.
- `MSFT_screencoverage` is kept as the file gives it and turned into metres for the size the
  model has in the world, as the rule is.
- **Strips and fans are drawn**, as the triangles they stand for (a strip's every second
  triangle wound the other way, as the format says). Before, the host counted them and the
  renderer dropped them, so a level made of a strip was listed and never drawn.
- **The live counts are the live frames' own.** The renderer writes its statistics in the
  frame path that a picture also goes through, so the adapter keeps the counts of the last
  live frame itself (`frame_stats`); a picture leaves them as they were.
- What the distances say of an asset is said once, however many items its entities fill.

### 2026-11-24: Shared textures are files of the pack, named by their content hash

Every imported glTF model embedded its own copy of every image: a pack of 29 models sharing four
texture sets was 20.6 MiB, 18 of them the same 12 JPEGs, and a district of house variants would
have grown with its variants for no visual gain. `asset.import` now takes a model's images into
a pack-level texture store, `assets/textures/<content-hash>.<ext>`, one file per distinct
image, and rewrites the model so that each image refers to it by a relative URI
(`../textures/<name>`), as glTF files refer to files beside them and as engines share images
between materials (Unity's and Godot's textures are assets of their own that materials
reference; glTF tooling deduplicates textures by content into a folder). A model without images
is stored as it came; models with embedded images, from before, load as before.

Chosen over a registry file that maps hashes to files (the file name is the registry, and the
licence gate already checks files); over converting every model to `.gltf` with a `.bin` (two
files per model and new paths for existing packs, where the format lets a `.glb` refer to
images outside it); over keying the store by image name (names collide and change, bytes do
not). The hash is FNV-1a, 64 bits, the workspace's own `gamecraft_math::StateHasher`: a pack
holds a few hundred textures at most, where a collision's odds are negligible, and an import
checks an existing file of the store against its name, so one is refused rather than reused.
A cryptographic hash (`blake3`) is the upgrade should packs ever be merged from untrusted
sources; the names would change with it.

A texture is an asset with a licence record of its own, so `asset.credits` names it once
however many models use it, and its record may differ from a model's (a CC-BY texture set on
CC0 models): the first import of an image writes it, a later one keeps it. The URIs climb with
`..`, so the gate and the renderer resolve a URI against the model's folder inside `assets/`
(`gamecraft_project::model::resolve_uri`) instead of refusing `..` outright; the rule that a
model refers to nothing outside `assets/` stands. A failed model keeps the list of files it
waited for, so a texture that arrives later (the browser fetches one by one) wakes it.

The views that held only images leave the model, and only those: a buffer that loses a view is
rebuilt from the views it keeps (a `.glb`'s chunk, a `.gltf`'s buffer file alike), one that keeps
none goes, one that loses nothing is copied as it came. Renumbering buffer views is safe only
where the engine knows every reference: a rewritten model is refused when its document names
`EXT_meshopt_compression` (compressed geometry the engine cannot read), when an extension object
anywhere names a buffer, or when anything but the accessors and the images names a buffer view,
with a sentence, not guessed at. A model's buffers must live in its own folder, where the gate
lets its record cover them: an import refuses one anywhere else instead of writing a file the
next open would refuse the pack for. A buffer file's `byteLength` is touched only when the import
rewrites that file. The licence gate lets a model's record cover the files it names inside its
own folder only: a `..` reference reaches the texture store (records of their own) or a file
that must bring its record, so a model cannot cover a folder it does not live in. A model's
`bytes` are its own files: a texture shared by many is counted once, as its own asset.

### 2026-11-23: Roads are a component draped on the terrain, overlaps ordered by a tier

A real-city pack laid its streets as about 55 000 yaw-only boxes; on slopes every box was a step,
and where boxes met their tops sat centimetres apart and the renderer showed dark lines and
stripes. What most engines do instead is a road as a polyline (or spline) with a width, turned
by the engine into one mesh draped on the terrain (`gamecraft-world/src/road.rs`).

- **A component, not a world-level list.** A road is an entity with a `road` component: it gets
  ids, names, layers, undo, prefabs, `entity.find`, replication and pack overrides for free.
  Its points are offsets in the entity's frame (position, yaw and scale apply), so `entity.set`
  moves a road; `road.add` takes world points and makes the offsets.
- **The surface is derived, exactly.** The footprint (a trapezoid per segment, a sector on the
  outer side of each bend, round ends) is clipped against the terrain's own triangles and every
  clipped polygon is lifted by the road's offset, so the surface is the ground plus the offset
  everywhere, with no sampling density to tune and no ridge poking through. Never stored;
  rebuilt from the recipe and the height field, deterministic to the bit.
- **Junctions by a tier, kept in the document.** Overlapping roads get different tiers (0 to 7,
  1 cm each), so no two surfaces are coplanar. `road.add` picks the lowest free one,
  `retier_all` redoes all of them in id order, and an author can set it (main road over side
  street), as decals and road splines have a sort priority in most engines. Chosen over junction
  patches (trimming roads and building a junction polygon: robust only with a full road graph,
  which OSM ways do not give) and over a tier computed on the fly (it depends on every other
  road, so each ray would need the whole network); with the tier in the document a ray only
  looks at the roads near it.
- **Rays meet the surface as drawn.** The ground lifted by a road's offset is raycast (exact on
  the triangles) once per distinct offset, and the hit counts where it lies in a footprint: no
  mesh, cache or index is kept, and the sim, `query.raycast`, lines of sight and projectiles all
  see roads through `gamecraft_sim::ray::cast`.
- **A ray hits a plant as a trunk, and only when asked** (2026-11-27). `query.raycast` and
  `query.line_of_sight` take `plants: true`; a plant is then an upright cylinder standing on
  its position: the trunk the species' own parameters give (a single-stemmed tree's or a
  conifer's stem, as wide as its trunk radius ratio and up to its crown base; a palm's, up to
  its crown as its generator places it), else the cylinder around the whole plant. Sized by
  the plant's growth and the entity's scale, as the renderer sizes the plant. Off by default
  so that the rays that must pass through leaves (the sun on a facade, a shot through a
  canopy) keep doing so, and the simulation's own rays (projectiles, perception) never hit
  plants: the hashes stay. The crown is not hit: leaves are see-through to a ray, and a
  bounding cylinder around a tree would be a wall. **Since 2026-12-21** a projectile stops at
  the trunk of every standing tree (*The trunk of every standing tree stops a round*, at the
  top); the rays of perception still never hit a plant.
- **Drawn per terrain chunk and colour,** so thousands of roads are a few dozen items the renderer
  culls by chunk; roughness 0.85, puddles when wet. Roads cast and receive shadows like the
  ground: a 3 cm lift shades a strip a few centimetres wide beside the road's sunny edge.
- **Characters walk on the terrain** beneath the road: the lift is at most a few centimetres, and
  a second ground would add a step at every road edge.

Left for later: flattening the terrain across a road (a terrain edit derived from roads would
make the height field depend on entities; it belongs with the generators of M3, "roads and
rivers along splines that shape the terrain"); road markings by id (a `material` with images of
the pack and `wear` came on 2026-11-27, the entry above); a per-material
depth bias or reversed-Z depth in VisionCraft, which would let the lift shrink (with a standard
depth buffer and a near plane of 5 cm, 3 cm of lift separates road and ground to about 150 m;
beyond that a distant road can flicker into the ground; in first person the near plane is 10 cm
since 2026-11-27, and twice that).

### 2026-11-23: A prefab instance's children are derived data in the file

A real-city world (47 612 courtyard lots from 10 prefabs, 287 015 entities) was 137.6 MB because
every child of every instance was written with all its components, and the engine could not
reopen what it had built. The children follow from the prefab and the instance's placement, so
by rule 2 they are not stored: the file keeps the instance (prefab, placement, overrides) and only
the children that were changed or removed, as modifications by the child's index in the prefab,
which is what scene files of most engines do with a prefab instance (`docs/design/journal.md`,
*Children are derived data*).

Ids: the children keep the consecutive ids `prefab.spawn` reserves (the instance's id plus 1, 2,
... depth first), so the common case writes no id at all; an instance whose children are not at
those ids writes the list. Chosen over always writing a list (about 45 bytes per instance for 6
children at six-digit ids, a third of what a lot costs now) and over ids derived from a hash
(collisions, and ids that mean nothing in a diff). The format version stays 1, with a document
field `derived_children: true`, so worlds without prefab children keep their text and their
state hash; an earlier engine refuses a new file instead of dropping children.

`prefab.set` brings children along by the rule of components, recognising a child by its unique
name before its index. Prefabs may now contain prefabs (8 levels, 4096 entities per instance).
Project layer files still write every child as an entity with its string id: their pack overrides
work by string id, and deriving children there is the next step for the cell files.

### 2026-11-23: A cooked binary cache of a world, as derived data

Text stays the source; a compact binary form is "cooked" from it for fast loading and can always
be rebuilt (`gamecraft-world/src/cooked.rs`). `file.open` hashes the bytes of the `.gamecraft`
file (FNV-1a) and uses `.gamecraft-cache/<file>.cooked` beside it when it was made from exactly
those bytes by this format version; a missing, stale, damaged or other-version cache is ignored
and the text read, never an error, and the cache is written again where the host may write
(inside the write root, or beside any file for the command line; `GAMECRAFT_NO_CACHE=1` turns
that off). `file.save` cooks what it wrote. The cache folder holds a `.gitignore` of `*`: cooked
files are derived and never committed to a pack; deleting them costs one slow load.

Format: postcard (MIT/Apache-2.0, no_std and wasm-safe, a stable wire format; bincode is no
longer maintained), the developer's choice. Components are internally tagged in serde, which a
format that does not describe itself cannot read, so each distinct component is stored once as
JSON and entities refer to it by index, and a prefab child that is exactly what its prefab
places is stored as its id, parent and index. A world of 297 535 entities (66.3 MB of minified
text) cooks to 12.3 MB and reads in about 0.37 s instead of 0.7 s, to the same state hash.
Projects are not cooked yet: their load also builds where every entity came from.

### 2026-11-23: A large world is stored in cells

A big map is divided into a regular grid of cells, each cell a file of its layer
(`layers/<layer>/<cx>_<cz>.json`), as large outdoor engines store their worlds: files stay small
and diffable, an edit touches the cells it changed, and a streamer can load the cells near a
player. The cell size is data (`cell_size_m` in `world.json`, default constant 512 m, usual for a
map of several km). The entity at the top of an entity's parents decides its cell, so a prefab
instance stays in one file. Loading reads every cell for now (the authoritative simulation needs
the whole world); `project.open {cells}` and `project.cells` are what a streamer needs, and
streaming in the renderer is M3 work (`roadmap.md`). Cells were chosen over one file per entity
(hundreds of thousands of files) and over splitting by count (files that change when anything
before them changes).

### 2026-11-23: The world-file cap is a safety net the host sets

`file.open` refused files over 64 MiB, a cap meant for assets that also stopped the engine
reading its own worlds. The world-file cap (and the cap on a file of a project's pack) is now
512 MiB by default and set by the host: `gamecraft-cli --max-world-mb N` on every subcommand,
`GAMECRAFT_MAX_WORLD_MB`, or `Access::max_world_bytes`. It protects against a file that would
exhaust memory; it is not a design limit (the world bounds itself: a million entities). Models
and textures keep their 64 MiB cap. The error names the cap and how to raise it.

### 2026-11-21: Real ground enters as a control grid, not as a bitmap

A map of a real place needs real elevation, and `TerrainSource` had only `flat` and `noise`. It
gains `grid`: a rectangular control grid of heights carried in the document itself (at most
513 × 513), interpolated bilinearly over the square, with the sculpt edits on top as before.
Reasons: it keeps a world text — diffable, mergeable, no loader change, the same in wasm and over
MCP — and a control grid at 30-60 m spacing carries every landform a map of 2-16 km needs, while
street-level detail belongs to buildings and not to the ground. Binary terrain tiles stay what the
2026-11-18 decision made them: the *derived* height field and painted weights of a large world,
streamed by distance. Importing a 4 m DEM as text would have been 4-16 MB for detail the engine
cannot use anyway.

### 2026-11-18: Text files are the source; a database only as a cache or on a server

The source of a project stays text files plus binary tiles and assets, not a database: they go
into git (history, diff, review, branches, pull requests), two people or agents can merge their
work, a mod is a directory layered over another (a database cannot be layered that simply), an
agent reads and writes them with any tool, and they need nothing compiled in C, which keeps the
browser build simple. A database has two places:

- **An index, derived and thrown away at will** (rule 2): when a project is large, the engine
  builds an embedded store (pure Rust, chosen when needed) next to it for what scanning files
  would make slow: finding entities by name, tag or area across all layers, which prefab is used
  where, which asset is referenced by what. Deleting it loses nothing.
  Chosen: Turso (MIT), the pure-Rust, SQLite-compatible database, because agents and developers
  already speak SQL, it needs no C code (so the browser build stays simple) and the developer
  trusts the team behind it. Its 0.7 release (July 2026) dropped the beta label but is not 1.0;
  for a derived index that is enough, since a broken index is rebuilt from the files.
  As built: `default-features = false`; one piece of C remains (`simsimd`, Apache-2.0, vector
  kernels that Turso turns on and a user cannot turn off). Accepted, since the index is native
  only and the browser build does not compile it. Not SurrealDB: its Business Source
  Licence does not fit an MIT engine whose games anyone must be free to ship.
- **Persistent servers** (M9): a world that runs for weeks with many players keeps its live state
  and the players' progress in a server database, and writes snapshots and journals. That is
  operational data, not the game's source.

### 2026-11-18: One JSON file is M0's format, not the game's

A single `.gamecraft` JSON file is fine for a test valley and wrong for a large game: one change
rewrites the whole file, two people (or agents) editing different places conflict, and loading
means parsing everything. The format for M3 and later:

- **A project is a directory**, and a pack is one too. A world is split into **layers** (one
  file per area or per kind: `layers/village.json`, `layers/forest-north.json`), each a list of
  entities, so an edit touches one small file and diffs and merges stay readable.
- **Bulk data is binary, beside the text**: terrain heights and painted layers as tiles
  (`terrain/tile_x_z.bin`, a few hundred kilobytes each, loaded by distance), models and textures
  in their own formats (glTF, KTX2). Text files refer to them by path.
- **Recipes over results** (rule 2): a forest of 100 000 trees is one generator entry with a seed
  and an area, not 100 000 entities; the trees exist only in memory and on the GPU.
- **At runtime nothing is JSON**: the engine holds compact structures in memory, streams tiles in
  and out, and the simulation never touches a file.
- **Saved games are not the world file**: a save is the base world's identity plus the changes
  made while playing (and later the journal), in a compact binary form.
- **Distribution** packs a project or a pack into one bundle file.

What has to change in the code before worlds grow (also under *Structural debt* in
`architecture.md`): undo keeps whole copies of the world and must keep changes instead; a live
command copies the running world and must apply a change set; the renderer rebuilds on change
and must update what changed.

### 2026-11-18: The command line is the main door, MCP the second

An agent with a shell drives GameCraft through `gamecraft-cli`, as with 3DCraft's
`craft3d-cli`: `run` with `--cmd` and `--params` or a script of steps, one line of JSON per
result, `info`, `render`, `play`, exit codes 0, 1 and 2. MCP stays for tools that have no shell.
Both run the same commands through the same host, so nothing can be done in one that cannot be
done in the other. Reason: the developer asked for it; a command line is scriptable, testable
and visible in a terminal log, and needs no client configuration.

### 2026-11-18: Engine, packs, games: mechanisms in the engine, things in packs

Two games as far apart as a military sandbox and a falling-block puzzle must both be buildable,
and the puzzle must not carry rifles. So there are three layers. The **engine** (this
repository) holds mechanisms that name no theme: entities and components, the simulation,
collisions, input, audio, networking, running scripts, scenarios and triggers, the game master.
A **pack** holds content and rules for a family of games: models, materials, sounds, prefabs,
scripts (a "nature" pack with terrain materials and plant sets; a "military" pack with weapons,
ballistics, damage, vehicles). A **game** is a list of packs plus its own data, scripts and
scenarios. Packs, games and mods are the same thing technically: a directory of data in the
engine's own formats with a small manifest, layered over the ones below it. A pack holds no
Rust and is no codebase of its own; a single-file bundle of one is for distribution, later.

The test for where something goes: does it name a *thing in a game world* (a weapon, a soldier,
a block) or a *capability* (to collide, to hear, to replicate, to trigger)? Things go into a
pack, capabilities into the engine. A mechanism moves from a pack into the engine only when a
second, unrelated pack needs it. The engine therefore reaches up to and including the layering
of packs and the running of scripts, because packs must be able to bring behaviour.

What this means for VisionCraft: its renderer and its plant generator are mechanisms and are
used by the engine; its asset library (models, materials and skies under CC0) is content and
becomes the first pack, built with import commands modelled on VisionCraft's asset tool. One
exception stands for now: the plant species are compiled into the generator and so come with
the engine; they can move to the nature pack when packs exist (M3).

A small puzzle game of GameCraft's own design is kept as a second example beside the outdoor
one: the day it needs terrain or a weapon to start, something has leaked into the engine.

### 2026-11-18: Three promises: anyone builds, everything mods, a running game is steered

The developer's aim is the experience of the large military sandbox games (he named the Arma
series and its engine, Enfusion): highly customisable through mods, but such that *anyone* can
build a game in it, and with what those games do best, scenarios steered live by people, "which
can provide total mayhem". So three promises outrank other wishes: anyone can build (every
action is a command, so an agent does the building for a person who describes it), everything
can be changed (games and mods are layers of data and scripts), and a running game can be
steered (a game master, person or agent, changes the live world). The last one is why world
commands act on a running simulation from M0 on (rule 6), and why scenarios and the game master
come right after the first walkable window in the roadmap.

### 2026-11-18: An engine, not one game

GameCraft is a platform (rule 16). The reference class is the engine behind large outdoor
sandbox games: big terrains, entities and prefabs as data, an authoritative simulation for many
players, mods, and a workbench. The developer named Enfusion as the example of that class. What
is taken from that class is the list of problems to solve; every design here is GameCraft's own
(rule 14).

### 2026-11-18: The workbench is a set of commands

Where such engines have editors with windows, GameCraft has commands with JSON parameters,
reachable from the CLI, a JSON-lines channel and MCP, exactly as 3DCraft and VisionCraft do it.
A window comes second and is thin. Reason: the first user of the engine is an agent.

### 2026-11-18: VisionCraft as git dependencies behind an adapter

`visioncraft-render` and `visioncraft-flora` are used directly, pinned to one rev, and only the
crates of rule 13 may touch them. Reason: it is the fastest start, and VisionCraft is changing
quickly, so the surface that can break is kept to one adapter. Pulling the shared parts into a
repository of their own waits until it is clear which parts the engine really uses. The pin is a
release tag since 2026-11-29 (the first entry above); the adapter stays.

### 2026-11-18: Own world model, no engine framework, no ECS crate

Entities and components are GameCraft's own data types. Reason: the document must be
serialisable, inspectable, ordered and deterministic by construction, and those are properties
of the storage itself.

### 2026-11-18: Determinism from the first line

Fixed step, `f64`, portable maths, ordered iteration, seeded randomness, a state hash. Reason:
it is what lets an agent test a game without a person (replay, compare, bisect), and it cannot
be added afterwards.

### 2026-11-18: The never-crash lints of 3DCraft

`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable` and
`indexing_slicing` are denied in non-test code. Reason: an engine runs other people's data.

### 2026-11-18: MIT, public on GitHub

The repository is `github.com/Skediaio/gamecraft`, public, MIT, as VisionCraft.

### 2026-11-27: A model entity glows with an override that replaces, not multiplies

The wish list wanted a way to light one placed model (a window behind the shutters, a lit
shopfront) without a variant asset. The `model` component got `emissive: {color, strength}`,
which takes the place of the emissive colour and strength of every material of that one entity
(`docs/design/projects.md`, *Emissive*).

- **It replaces the file's emissive rather than multiplying it.** Most materials have no
  emissive of their own (a factor of 0), and a product with 0 is 0: a multiplicative override
  could tint and boost a model that already glows, never light one that does not, which is the
  case the wish list named. A pack that wants a model's own glow kept beside the override
  lights it in the asset.
- **One item per distinct override.** An item's materials are one set, so an entity that glows
  has an item of its own, with a variant of each of the asset's materials made per build;
  entities that glow alike share it. Chosen over per-instance material data, which the pinned
  VisionCraft has no slot for.
- **Not in the far levels yet.** A cell's merged mesh has the asset's materials: where it takes
  over, the glow goes out. Closing it is a part per (material, override) in the merged meshes
  with a variant material each; it waits until the far-cell code is free to change. (Closed
  2026-12-05: *The far levels keep a model's glow*.)
- **It lights nothing around it.** Light on what stands beside it is a `light` component.

### 2026-11-28: Stance is a ladder of nine notches, moved through continuously

The owner wants posture as military simulators have it: standing, crouching and prone with the
height adjusted in steps between them, leaning, and a head that looks apart from the body. It is
simulation state (`gamecraft-sim/src/stance.rs`, `design/stance.md`), driven by optional fields of
`sim.input`.

- **Nine notches, not a free height.** As in Arma 3: two prone, three crouched, four standing,
  each an upright share of the character's height. A stance named by `stance` goes to its usual
  notch (standing tall, the middle crouch, prone up on the elbows) and `stance_adjust` moves one
  notch a tick. Chosen over a continuous height because a player and an agent both reason in
  steps (Ctrl+wheel a notch), and a step is a number an order or a binding can name.
- **The body moves through the ladder, it never jumps.** The upright share moves at 2.0 shares
  per second above the highest crouch and 0.45 below it: bending to a crouch takes 0.38 s, going
  to the ground 1.15 s, getting up 1.18 s. Two rates because one rate gives either a sluggish
  crouch or a far too quick drop to the ground. A change of mind half way is followed from where
  the body is.
- **The stance label is the nearer band.** Between two stances the body counts as the one it is
  nearer to (prone below 0.325, stand from 0.725) and the height is clamped to that band's edge:
  a character half way up from prone may run only once it is more standing than crouching.
- **A lean is a set value and a held lean on from it.** `lean` stays until replaced; holding
  `lean_adjust` leans progressively on from it, and letting go returns to the set lean, not to 0
  (the owner: "als je loslaat keer je terug naar de ingestelde lean"). The eye, the shoulders and
  the muzzle move 0.35 m at a full lean; the feet and the collider stay.
- **Free look is a rate-limited head.** The head turns +-100 degrees from the facing (60 prone)
  at 400 degrees per second: perception, `gm.sight`, the first-person camera and a first-person
  picture follow it; the body, the feet and the muzzle do not. A character in cover looks around
  without showing more of itself.
- **Prone lies along the facing.** Below the lowest crouch the body's head end moves ahead of
  the feet (its length without head and feet, 1.2 m for the default character): the eye and the
  muzzle are there, and the hit capsule runs from the feet to it, as thin as half the body's
  height. The collider stays the circle under the feet: a lying body's length is not a collider
  yet (written in the design doc's *Not yet*).
- **The hash keeps every world that never bends.** The posture and what is asked for go under
  their own mark, only for a character not at the default; the standing capsule, the muzzle and
  the speed are computed by the same expressions as before for the default posture, so every
  pinned hash stayed (the full test run proved it).
- **A ceiling never pushes down.** Rising stops where the head would come under the lowest solid
  above the character; nothing lowers a body (a game master's slab dropped onto a standing
  character is left to the push, as before).
- **A behaviour's stance is a tag.** `gm.order {stance}` sets `stance:<name>`, as `team:<name>`
  gives a team: document data, so it is in the world text and its hash, works on a document and
  on a running world alike, and needs no field in the `behaviour` component. A behaviour without
  it keeps standing.
- **Not yet:** the model's visible pose (the instance is placed by position and facing only), a
  lean stopped by a wall, and a downed character dropping to the ground.

### 2026-11-28: Vegetation hides by Beer-Lambert over crowns, a moving target is seen farther, and a shot shows the shooter

The owner: from inside a bush you should see out without being seen, without having to move.
Perception (`gamecraft-sim/src/perception.rs`) said "cover in vegetation is not counted yet".
The model is in `design/ballistics.md`, *Cover in vegetation*.

- **Leaves attenuate, they do not block; a trunk is not cover.** Every plant is a crown, an
  ellipsoid as wide and tall as its species above the point where its leaves begin; each metre
  a line of sight spends inside it takes `exp(-density)` of its visibility away (Beer-Lambert,
  as the mist already does: the range shrinks). Chosen over blocking, because a bush one stands
  in is not a wall, and over per-leaf geometry, because it must cost nothing per tick and be
  the same natively and in the browser. The trunk stays what only `query.raycast` hits with
  `plants: true` (2026-11-27): too narrow to hide a character.
- **The seer's own crown leaves its first metre free, and only that.** A line that starts
  inside a crown does not count its first metre inside *that one* crown. Chosen over a blanket
  free metre from the eye (the first wording of the task), because that would let anybody
  standing against a hedge see through it while nobody could see them back; as built, a
  character half a metre inside a bush sees out as if in the open, and a hedge hides both ways.
- **The densities are the plant library adapter's table, per kind of plant** (the engine's
  `plants.rs`: tree 0.8, conifer 1.5, palm 0.5, shrub 4, hedge 6, grass 2, perennial 1.5,
  fern 2, ground cover 4, climber 4 per metre), handed to the simulation with the species
  (`Sim::set_plant_species`, which replaces `set_plant_sizes`: the same table now carries the
  mature size, the crown base and the density). The world document does not change, and a
  `Sim` that was handed nothing sees through every plant, as before. `species.list` says
  `leaf_density_per_m` and `crown_base_m` of each species, so an agent can choose its cover.
  A density of one plant (a sparse hedge) is not built: the kinds suffice for now.
- **Nothing of it is in the state hash.** What is seen is computed from the world each time.
  A world without plants decides as before, unless a target moves while it is seen: then the
  new factor applies (a moving target is seen 1.5 times as far walking, twice running, the
  shares of the dispersion). The reveal of a shot is state (who fired, until which tick) that
  is deliberately not hashed, as the task set: it follows from the shots, which the journal
  replays, so a replay reproduces it; a snapshot hash alone cannot tell a shooter just
  revealed from one long quiet. A divergence in the reveal logic itself would still show at the
  next differing decision.
- **A shot shows the shooter for two seconds within 300 m**, the light and the leaves aside,
  the mist not: a flash at night. The line of sight must still be clear and the target in the
  field of view.
- **Reported, not hidden:** `query.line_of_sight` says `visibility` beside `clear` (a plant's
  cylinder still blocks `clear` only with `plants: true`); `gm.sight` gives every character it
  sees its `visibility` and says whether the looker is `revealed`; `gm.overview` says `revealed`
  of every character. The same numbers while editing as while playing (the document's
  `gm.sight` builds its simulation with the species).
- **Pinned hashes:** none moved (the full gate on the committed tree: the skirmish and lantern
  prototypes, M2, wasmcheck, the golden hashes). The skirmish has oaks and moving patrols, so
  the gate is what proves it, not an argument.

### 2026-11-28: A first-person view holds what the character carries relative to the eye

From a play test: in the first person the rifle was drawn where the body carries it, right in
front of the eye (the model's socket puts the optic's axis at the eye's height), it never
turned with the look, and there was no hip and no aiming. Realism first: there is no screen
crosshair, so aiming happens through the sight. What was built: `design/held-weapon.md`.

- **The picture is the picture.** What a character carries is drawn relative to the eye
  (turned with the look, at the hip, aimed on its sight line, with a lag and a bob) and the
  simulation knows none of it: a shot leaves along the look from the simulation's muzzle. The
  one thing the simulation hears is the input field `aiming`, which narrows the cone of
  dispersion. Chosen over moving the muzzle with the drawn weapon: the simulation must not
  depend on a model's file, and a hidden-body view is one way of looking, not another world.
- **A model declares how it is held** (`extras.gamecraft.hold`: the hip offset and turn, the
  eye relief, its sight node), an optic declares its lens (the reticle's node), and every
  number has a stated default: the glTF axes at the eye, the weapon 14 cm right, 20 cm below
  and 20 cm ahead, aimed 0.2 m behind the sight point. Chosen over a component on the entity:
  it is a property of the model, measured with its sockets, and it changes no file and no
  hash. The eye relief is twice the near plane of a view through the eyes, so a sight's rear
  end is not cut open.
- **The sight line is the model's forward through the lens, the declared sight node, or the
  bore raised 7 cm**, in that order: the lens's node gives where the optical axis is, its turn
  does not matter (a modeller turns a disc to face forward). The lens is the first reticle the
  walk over the model lists, read once (2026-11-29, found where the reticle and the held
  weapon met: the hold's reader took the lens from any node with a `reticle` object, the
  reticles' reader only from those it can draw, so a broken reticle still gave a lens).
- **A red dot magnifies nothing**: the view narrows to 0.88 of itself while aimed, a stated
  constant until a pack needs an optic that magnifies. The move takes a quarter of a second.
- **`aiming` is hashed only while true**: every script and world that never sends it keeps its
  hashes. Hip fire is four times as wide as aimed fire.
- **The shooter's own flash is a small flash at the held weapon's muzzle, or no quad**
  (2026-11-29, play test: aimed through a red dot while firing, the engine's quad of 0.35 m
  62 cm from the eye filled the view behind the optic). Seen from behind the quad spans what
  the engine's spans at 4 m, 5 degrees, and is depth-tested like everything else; the light is
  the same 6 000 lm as any flash; with no muzzle known (no socket, no box) there is no quad at
  all, where before the quad at the simulation's muzzle, a few centimetres under the eye,
  was worse still. Chosen over a textured or soft-edged flash: the engine draws every flash
  as the same bare quad, and a flash texture would be an asset to licence.
- **Running bobs the weapon by a quarter more than walking, at 1.4 times its cadence**
  (2026-11-29, the same play test: with the bob and its rate proportional to the speed, running
  swung the weapon twice as far and three times as fast). A runner's cadence is about 1.4
  times a walker's; the stride takes the rest. The camera itself never bobbed or rolled: the
  eye follows the interpolated pose only.

### 2026-11-29: A launcher's sight height and zero are two fields of its own

From the ballistics research for M5: the flight was already a point mass with the G7 table,
validated against published tables, but a shot left along the look from the eye: no bore under
the sight and no zero, so a player who put the reticle on a target 300 m away printed 67 cm low
with a 5.56 mm round. What was built: `design/ballistics.md`, *The sight*.

- **Two optional fields, each on its own.** `launcher.sight_height_m` (0 to 1 m) lowers the
  bore under the point the launcher aims from; `launcher.zero_m` (above 0, at most 2000 m)
  raises it over the look by the elevation that makes the shot cross the sight line at that
  range in still standard air. Left out, each leaves its part of the shot as it was, bit for
  bit, and is not written: every existing document, hash and hit stayed (the golden tests and
  the prototypes' playthroughs). Chosen over one `zero` object with the sight height inside it:
  a sight without a zero (the bore lowered, not raised) and a zero without a sight height (the
  bore on the sight line, raised) are both coherent, and a field refused at 0 (`zero_m` is)
  cannot double as the unset default.
- **The elevation is a property of the round and the sight, solved once, and never hashed.**
  Four numbers (muzzle velocity, coefficient, sight height, zero range) give it, by trial
  flights of the simulation's own substep in still standard air to within 2 mm at the zero
  range. It is kept by those numbers as derived data, so asking for it changes no hash and a
  game master's `entity.set_component` with a new zero takes effect at the next shot. Chosen
  over solving in the current air: a real zero is set once, in some weather, and the flight
  (which does use the current air) then misses as it would outdoors. A zero beyond what the
  round reaches raises nothing, rather than the steepest pitch: no rifle should fire at 45
  degrees because a pack asked for the moon.
- **The simulation reads the height from the document, never from the model.** The first-person
  view draws the optic's sight line from the model's lens or sight node (2026-11-28); the
  simulation gets a number a pack states, so it still depends on no model file. A pack whose
  drawn optic sits at another height than it states misses by the difference: its own to fix,
  and a later step lets the host hand the measured height over as it hands sockets.
- **Who computes a pitch for the bore takes the elevation back off.** Behaviours, the held
  entity facing and `query.aim` solve for the bore and answer a look; otherwise a zero would be
  a double allowance (24 cm over a chest at 100 m for a 300 m zero). The behaviours keep their
  allowance for the drop in a vacuum (15 to 30 cm short at 300 m): moving them to `query.aim`'s
  exact solve changes every input they write, so it moves every pinned hash of a fight and
  belongs to a milestone that re-pins.
- **Not yet:** the measured height handed over by the host; penetration, ricochet and
  materials; hit zones, plates and tissue (the research's steps 2 and 3).

### 2026-11-29: A landing hurts by its impact speed: three constants of the engine, not a setting of the world

From the owner's play test in a real-place map: a jump off a building cost nothing, and realism
comes first. What was built: `design/falls.md`.

- **A line over a safe speed, and all of it from a fatal speed.** Nothing up to 6 m/s (a 1.8 m
  drop, a jump); `FALL_DAMAGE_PER_MPS` * (`v` - 6) from there, 100 health at 11.5 m/s (a 6.7 m
  drop: two storeys), so a character with the default health is down; everything from 16 m/s
  (13 m: four storeys, the LD50 of the trauma literature), whatever the health. Between the two
  the line goes on: a character with more health than 100 loses the same and stays up until it
  is used up. Chosen over a curve in the kinetic energy (`v^2`): pinned at the same three
  speeds the two differ by little, and a line in `v` is what the brief asked for and what a
  test checks by hand.
- **The speed is the tick's end speed**, the one the movement already computes (semi-implicit
  Euler): the closed form of the drop within half a tick of gravity. No second integration, no
  contact query: a landing is where the feet reach the ground, on the terrain or on the top of a
  solid, as the movement already finds it.
- **Constants of the simulation (`gamecraft_sim::falls`), no `falls` setting of the world.** A
  setting is a field of the document, a command, its validation and its place in the hash; no
  pack needs another curve, and by rule 16 a knob waits for the second pack that asks. Added
  then, it is written only when set, as the sight's two fields are, and moves no hash. So no
  document changes: a world in which nobody lands faster than 6 m/s keeps its text and every
  pinned hash (health was hashed already; only a landing that hurts writes it).
- **`armor` does not count.** A vest stops no landing: the loss comes off `current` alone.
- **`fall {who, speed_mps, damage}`, and `down` as a hit gives it.** A trigger on `down` fires
  for a fall as for a shot, so "when the last enemy is down" needs no change. No trigger on
  `fall` itself yet: five small edits (`When::Fall` and its matches), left for the pack that
  wants a hurt leg without a down. Hit zones, when they come, put the loss on the legs
  (`design/falls.md`, *Open*).

### 2026-11-29: A vault is a press and a fixed path, the eye keeps clear of what is solid, and jump stands a body up

The owner's play test of the stance work: a character should get over a wall it could step
over with its hands, leaning at a wall's end looked through the wall, and Space did nothing
for a character on the ground (`design/vault.md`, `design/stance.md`). All of it is state of
the simulation; nothing of it is in the document.

- **A press, spent on its tick.** `sim.input {vault: true}` is tried by the tick that sees it
  and cleared then, vault or none, so nothing stays in the state hash of a refused press and
  an agent gives `true` again for another. Chosen over a held field with an edge: the window
  already taps a button for one tick, and a held press would need per-character state only to
  say it was seen.
- **Over it when there is standing room within 1.5 m beyond, else onto its top; refused prone,
  in the air, by a top more than 1.3 m up or by anything standing in the way up to it.** A
  crouch may vault: the body stands up as it goes, since that is what a player behind cover
  asks for. Higher walls wait for a ledge grab, which is not built.
- **The path has a take-off and a crossing, in the maths crate's own cosine.** The feet rise to
  0.25 m over the top while the body moves no further than the obstacle's near side, then the
  body crosses at an even pace and the feet come down. Chosen over one symmetric arc because a
  wall touched must still be cleared without the eye entering it, and over physics because the
  move must be the same bits on every platform and end exactly on its landing. The time grows
  with the height, 0.6 s to 1.2 s.
- **Hashed only while it lasts.** The vault in progress is written under its own mark; a world
  where nobody vaults keeps its hash.
- **The eye keeps 0.12 m from what is solid, beyond the first picture's near plane (0.1 m).**
  Only solids the collider does not already govern count (a ceiling over the circle stops the
  head within a centimetre, the eye lower still), so the stance hashes and the ceiling tests
  stay where they were. A posture's step is taken only if the eye can go on from there to the
  whole of what is asked for, rising first or leaning first, and a lean is backed off when
  nothing goes on: a greedy limit wedged a body under a shelf that was asked to crouch and to
  lean at once. The margin is a named constant of the simulation because L2 cannot read the
  renderer's; a test of the window keeps the one at least the other.
- **`jump` while the stance asked for is crouched or prone asks for standing tall, by the path
  `stance: "stand"` takes.** In the simulation, so every host gets it; the jump itself waits
  for a body that stands. The window also mutes the key until it is let go and turns a toggled
  crouch or prone off, so for a player the press stands up and never jumps.

### 2026-11-30: The walking pace is a ladder of four quarters of the walking speed, set by the input

The owner asked for it: the player sets how fast the character walks with the wheel, in steps,
as military simulators do. It is a mechanism of the engine, so any game binds it
(`design/stance.md`, *The pace*). State of the simulation, like the posture: nothing of it is in
the document.

- **A ladder of quarters, 0.25 to 1, and the whole walk is the default.** Four steps are enough
  to feel (a stroll, half, a quick walk, the full walk) and few enough to cross by wheel in
  three notches from either end. Chosen over a free speed or a slider because a player and an
  agent both reason in steps, and a step is a number a binding or an order can name, as the
  nine notches of the stance are. Nothing below a quarter: the slowest crouch or crawl would
  be a standstill for the eye. The default being today's walk is what keeps every pinned hash
  where it is.
- **`pace` is a share, and any value from 0.25 to 1 is kept; `pace_adjust` steps from the
  nearest step.** Half way between two steps counts as the higher one, as a notch does for
  `stance_adjust`. A script may ask for 0.9 and gets it: the pace is not a second ladder to
  validate, and the hash writes the share it was given.
- **It multiplies the stance's share, and `run` overrides it.** Speed = walking speed x the
  stance's share x the pace, so everything that already follows the real speed follows the
  pace with no new rule: a shot is steadier, a step comes less often, and a slower mover is
  seen less far. A step is not softer at a lower pace: the footstep rule has no slope below the
  walking speed (`design/sound.md`) and none was added; `run` stays the run, whatever the pace.
- **Hashed under its own mark, only when it is not the default**, as the posture is: a journal
  replays it to the same hash, and a world that never changes pace keeps its hash (the pinned
  plays and `wasm-hash` stayed green).
- **The plain wheel is the pace's binding by default.** Nothing in the engine's defaults was on
  the plain wheel (`stance_adjust` is bound to nothing there; Ctrl and the wheel is a pack's
  example), so the defaults stay conflict-free. A pack or a user who wants the plain wheel for
  something else takes the pace off it first; while both are bound they both act, and
  `input.conflicts` says so.

### 2026-12-01: A broken bone is its own fact beside the energy a round leaves, and a broken leg holds the body prone

The body model of hit zones (2026-11-29) lowers a limb's function by the share of a round's
depth spent in its zone, so a round that stops in a thigh leaves the leg with no function and
the character standing on it at 0.4 m/s; and nothing said whether the bone was hit
(`design/ballistics.md`, *Bodies*). The ballistics research is clear that these are different
wounds: a rifle bullet that hits a long bone directly comminutes it, a handgun bullet far less
reliably, and **no per-bone energy threshold is published**, so a simulation must not infer a
fracture from the energy deposited.

- **A bone is a capsule on the zone's axis, `bone_radius` of the zone's width; a round whose
  way through the zone passes within it, and that reaches it with `fracture_above_j` left,
  breaks it.** Chosen over a threshold on the energy deposited in the zone: the research says
  *bone hit* is a flag of its own. The energy is checked where the round meets the bone, not
  where it enters the zone, because a round spends its energy on the way. 0.25 of the zone
  (a femur 3 cm across in a thigh 12 cm wide) is anatomy; 50 J is a floor that lets any rifle
  round that reaches the bone break it, tuning, and a pack that wants pistol rounds to leave
  the bone whole sets it near 400 J.
- **The defaults declare no bone; a pack gives the thighs and upper arms theirs.** Chosen over
  bones in the default body so that no world's file text, no pinned hash and the wasmcheck
  `hit-zones` scenario stay as they were: a fracture is a pack's realism setting (a realism pack), not
  a change every game takes unasked.
- **Broken is a flag of the simulation beside the limb's function, under its own mark in the
  state hash, written only when any bone is broken.** A leg spent to no function by flesh
  wounds and a leg broken are both 0.0, and only the second keeps the body prone: without the
  flag the stance rule could not tell them apart, and a hash that did not carry it would let
  two worlds with different futures replay to one value.
- **A broken leg drops the body at once, at the prone notch, and holds it there; the input is
  clamped, not refused.** At once, as a fall would drop it, because a leg that carries no
  weight does not lower itself over a second; at the prone notch up on the elbows because the
  character can still crawl and shoot. Clamped rather than refused because the window's record
  always carries `stance: "stand"` and the behaviours write their inputs inside the
  simulation: a refusal would turn every later input of a wounded character away, its crawl
  too. `sim.state` shows the body as `prone` and `limbs.broken` says why.
- **The `fracture` event has no `who` and no trigger yet.** It says what broke and where; the
  shooter is the `hit`'s. A `When::Fracture` waits for a pack that wants a scenario to react
  to it.
- **Nothing mends a bone or raises a limb's function** (no medic): *Open*.

### 2026-12-01: A wound can down after a clock, per zone; the defaults set none

A realism pack's top request for the body model: a hit enemy may keep fighting for a moment before he
goes down, as real wounding works (a destroyed heart leaves 10 to 15 seconds of voluntary
action, a liver hit tens of minutes, a brainstem hit none; `design/ballistics.md`, *A wound's
clock*). Built engine-generic, for any game.

- **A clock per zone, two fields: `down_after_s` and `down_after_above_j`.** A hit that leaves
  the threshold's joules in a zone with a clock downs the character that many seconds later.
  Chosen over a damage-over-time or a "wound severity" value on the character because the
  research's times are per region (heart, lung, liver), which is what a zone names, and
  because a zone is document data: a pack sets the table once, the simulation keeps no new
  document state. The threshold exists because a zone is large: the same abdomen takes a
  through-and-through of the mesentery and a clip of the muscle of the flank, and a pack that
  wants only the first to start a clock says in joules where one ends and the other begins.
- **The earliest clock stands; a down by any other cause drops it.** One slot per character,
  the soonest down, so the state is one tick per character and the `down` event is one. A
  later, longer clock changes nothing, a shorter one brings the down forward (the `wounded`
  event of that hit says the tick it will be down at, the earliest). A round, a fall or a
  command that downs first ends it without a second `down`.
- **Whole ticks, from the start of the tick it counts to.** `ceil(down_after_s / DT)` after
  the tick of the hit; on that tick the character is down before anything moves, so it does
  not fire once more on the tick it falls, and "goes down at tick + 600" is exact. No f64
  time left in the state: one `u64` per character.
- **Hashed only while one runs**, under a mark of its own, with the zone and the shooter the
  `down` will name: a replay that gets the tick, the zone or the shooter wrong diverges.
- **The defaults are unchanged on purpose.** `HitZone::defaults` carries no clock, so every
  world keeps its file text and every pinned hash (the engine's and the wasm check's) stays
  where it was; the design doc gives the table a realistic pack chooses from (thorax central
  10 to 15 s, abdomen minutes to an hour), and a game picks its own values.
- **It will compose with a bleed-out.** Bleeding, when built, will start clocks of its own
  from blood loss through the same pending slot (the earliest stands), so a limb wound can
  down a man in minutes with the same `down` event and the same hash, and a tourniquet or a
  heal clears the slot. The delayed down of a zone is the first user of that slot, not a
  second mechanism.
- **A `wounded` event, and a trigger on it.** Named for what a pack reacts to (the man is hit
  and will go down), with `who` the shooter and `target` the character, as `down` has them;
  `down` gains `delayed: true` for the tick the clock runs out, written only then, so every
  existing test of a `down` event's JSON stays as it is. A trigger `{"event": "wounded"}` is
  what lets a scenario or a game master act on it without reading every step's events.

### 2026-12-01: Skinned meshes are drawn by skinned items, posed per instance

From M6 stage 3 (the first playable cut for a game's developer: characters drawn skinned,
standing, crouching and lying as the simulation has them), on VisionCraft v0.2.2's linear-blend
skinning. What was built: `design/characters.md`, *Drawing*.

- **The file is read once, by the host's reader.** The renderer's parse calls
  `gamecraft_project::skin::read` as `inspect` does: a skinned primitive keeps the positions of
  the file (its node's transform is not applied, the glTF rule), carries its four joints and
  weights, is a list of its own per skin and moves with no animated node. Chosen over a second
  reader: one walk for both readers was stage 1's rule, and the bind pose of a vertex is the
  same bits for the bounds the simulation collides with and for the picture.
- **A character's skinned prims are VisionCraft skinned items; a static model's are parts of
  its plain item.** A skinned item has one level and no cull distance in v0.2.2, so it is made
  only where a pose is worth that: a character's model. A static skinned model (a statue) is
  drawn in its bind pose with the levels, the draw distance and the far levels of any part.
  The rigid prims of a character's model stay in its level-of-detail item: a helmet, a weapon,
  a rigid part keeps its cull distance.
- **A model is posed only on the canonical skeleton.** The stance fit scales a model to the
  character's height and shifts it by its head: right for the canonical humanoid, wrong for a
  dog. So a rig is built (the roles by name, a name map in the skin's extras) only when every
  stance role is found and the file has its stance clips; every other skinned model is drawn in
  its bind pose, said once with what it lacks.
- **The host hands the simulation's body over as plain numbers, the renderer does the
  maths.** `WorldRenderer::set_bodies` takes a `BodyMotion` per entity (posture, reach,
  velocity, turn rate, grounded, run); the renderer adds the character's measures and facing
  from the world, makes the `Motion`, keeps the `LocomotionState` per character and steps it by
  the time since the picture before (at most 0.25 s: a pause runs no clips on). Chosen over the
  host keeping the state, as `animation.md` first wrote it: the clips and the skeleton are the
  renderer's (they come from the model's file), the window and `view.render` would each keep a
  copy of the graph, and `gamecraft-automation` cannot name the renderer's types (same layer).
  The automation crate passes `BodyState`s in its `RenderRequest`; the host that draws turns
  them into motions.
- **Matrices and palettes together when the list changed, each palette in its place
  otherwise.** VisionCraft re-sorts an item's instances by ground cell and matches a palette
  given apart by the instance's matrix, so a walking character would flash to its bind pose:
  `set_skinned_instances` carries both. A frame that moved nobody sends only the palettes that
  changed (`set_instance_palette`; the same palette is a no-op). A palette is remapped joint by
  joint by name into an item's own skin order, so gear on the wearer's skeleton can share it
  (the next stage). One crowd update per item per frame: it drops every shadow cache, as the
  moved instance list of a walking group already did.
- **A picture takes the live quality's place for a picture.** VisionCraft v0.2.2 makes the
  skinned pipelines for the live quality only, and a picture draws at the highest: with a
  skinned item in the scene `render` sets the picture's quality before the still and the live
  one back after it. A workaround, said for VisionCraft (`offscreen_pipelines` should make the
  skinned twins too); it costs two pipeline sets per picture with a skinned character.
  **Removed the same day**, with VisionCraft v0.2.4, which makes a still's skinned pipelines
  itself (*VisionCraft v0.2.4 is pinned*).
- **Checked:** a skinned plank and the base body draw as their rigid twins in the bind pose
  (78 of 4 453 covered pixels differ); the palette handed over is the maths', to the bit; the
  top of the head is drawn within 4 pixels of where the maths puts it; the base body crouched
  is lower and prone is long and flat; the 132 plates of the drawing suites and the 527 hashes
  of the wasm check are those of before.

### 2026-12-01: The base body's locomotion clips are a procedural gait, measured as the engine draws them

The first cut that draws locomotion needs clips to play, and the base body had only its
stance clips. Built in `tools/characters/base_body.py` (`tools/characters/README.md`).

- **Procedural, in place, by name.** `idle`, `walk`, `run`, `crouch_idle` and `crouch_walk`,
  the names the locomotion graph looks for (`design/animation.md`), each a plain gait on the
  canonical joints: the feet on paths (a stance sweep, a swing with a lift, the heel rising at
  the toe-off), the legs by the two-bone solver, the pelvis bobbing twice a cycle and turning
  with the stride, the spine leaning, the head looking forward, the arms hanging and swinging
  against the legs. Chosen over waiting for retargeted mocap: a developer's first playable cut
  asks for a body that walks today, the clips are the same bytes on every run, and mocap
  replaces them file for file, as the graph finds clips by name.
- **Made for the simulation's own speeds.** The walk is a 0.75 s cycle for 1.6 m/s (steps 0.6 m
  apart, the pelvis 5 cm lower than standing so that the leg reaches), the run 170 steps a
  minute for 5 m/s, the crouch walk 0.4 m steps for 0.96 m/s; each declares its speed in
  `extras.gamecraft`, so the graph plays them at rate 1 for the default character.
- **Measured, not looked at.** The body is an unclothed one, and no picture of it is opened
  (the lane's rule); the generator skins every key of every clip with the palette `G · IBM`
  over the mesh, as the engine draws it, and exits when the lowest vertex is under the ground
  (the sole's real profile is used to raise the ankle under a pitch) or a leg is asked past its
  length. The head's top per clip is reported: the walk keeps it within 7 cm of standing, the
  run 16 cm (the engine warns at 20 cm).
- **Not yet:** prone clips (`prone_idle`, `crawl`: the stance pose plays, still, and the two
  fallbacks are said at load; authored 2026-12-04, below), directional variants, turns, jumps
  and landings, arm twist, a run without foot sliding, and all of mocap.

### 2026-12-01: Gear is an attachment whose model is skinned on the wearer's skeleton

How a uniform, a vest, boots and a helmet are worn without a new component
(`design/characters.md`, *Drawing*; `design/attachments.md`, *Gear on a character*).

- **The attachment tree is the slot mechanism.** A garment is an attachment on any socket of
  the body's model; its file is skinned on the canonical skeleton, and that is what makes it
  gear: it is drawn in the wearer's frame (the socket names only who wears it) and takes the
  wearer's palette, remapped joint by joint by name. Chosen over a `gear: [{model, layer}]`
  component: the document, the hash, `attachment.add` and `attachment.list` stay as they are,
  a game's packs mount gear with the commands of today, and a rigid item (a helmet on
  `socket_head`) is the mount it always was. A socket holds one item: the slots and layers of
  the research wait for a second pack to need them.
- **Hiding comes from the gear's file.** A socket's `hides` is the socket's, shared by
  whatever mounts there; what a garment covers is the garment's, so it is declared in the
  garment (`asset.extras.gamecraft.gear.hides`) and applied to the wearer's body through the
  existing hiding of a model's nodes. Layers, `covers` and variants are not built.
- **A rigid mount follows its joint by the joint's motion, not by its frame.** The posed
  frame of an attachment on a bone socket is the socket's rest frame in the body, moved by
  `G_pose[j] · G_rest[j]⁻¹` and by the stance fit: the socket's measured frame (`Socket.local`)
  needs no pose of its own, and a chain past the first socket composes as before.
- **The hidden character's gear is posed with its body.** The first-person view leaves the
  body out of the instance list, but its palette is kept, so what it wears is drawn where the
  body would be.

### 2026-12-01: A walk's stride is the engine's step, and an arm is asked where its bones end

Two flaws of the procedural gait, seen in clothed stills of the first cut and found in numbers
before anything changed (`tools/characters/base_body.py`, `tools/characters/README.md`);
`examples/characters/base-body.glb` regenerated, its body, skin, sockets and three stance
clips the same bytes.

- **The walk took no stride.** Its feet were asked 0.3 m ahead and behind for a stance of 0.6
  of a 0.75 s cycle: 0.6 m of sweep where the body travels 0.72 m (so the feet slid), and
  0.51 m between the heels at the widest stance where the cycle's step is 0.6 m; the still
  had sampled the passing pose (0.3 s into the cycle), where the feet are together in any
  walk. Now the walk's step is the engine's own, 0.75 m (`stride_m` of the footsteps in
  `design/sound.md`, `BOB_STRIDE_M` of the held weapon's bob in `design/held-weapon.md`), so
  its footfalls match both: a 0.9375 s cycle at 1.6 m/s, a sweep of 0.825 m in a stance of
  0.55 (no sliding), the heel rising to 45 degrees at the toe-off, the pelvis at 0.885 m when
  both feet are down and 5 cm higher as the stance leg straightens; the heels 0.77 m apart at
  the widest. The run's heels are 0.99 m apart at the touchdown (0.65 before) with a 65-degree
  toe-off, the crouch walk's 0.41 m (0.33 before: a foot further back sinks the knee, folded
  as deep as a crouch folds it, under the ground). 33 keys a cycle instead of 17: between two
  keys a leg folds faster than its rotations interpolate, and at 16 keys the run's heel sank
  a centimetre.
- **The crouch held its hands beside its head.** `hang_arms` asked the elbow 0.14 m under a
  0.28 m upper arm and the wrist 0.07 m under that. A target nearer than its bone is only a
  direction to the solver, so the elbow landed a whole upper arm below the shoulder, under
  the wrist asked of it, and the forearm turned up. The arms are now asked where their bones
  end; the crouch (its stance clip and both crouch clips) rests its forearms forward, the
  hands by its knees, never near the ground (an arm is longer than a crouched shoulder is
  high).
- **Two signs of the arms**, found in the stills' numbers once the hands were where they
  should be: the arms swung with the legs (the left arm forward when the left heel struck)
  where the docstring said against them, and the forearm's "0.04 ahead" was 0.04 back (the
  model faces -Z). Both turned: the arms swing against the legs, and the hanging hands are a
  little ahead of the elbows, as intended.
- **Gates, measured as the engine skins it**, at each key and between the keys: the heels
  `STRIDE_M` apart at a moving clip's widest stance, no hand's lowest vertex over its own
  shoulder, no wrist over its own elbow. The hand rule alone does not catch the crouch as it
  was (its fingertips hung 5.6 cm under the shoulder while its wrist was 0.24 m over the
  elbow); the wrist rule does. The prone clips' forward reach keeps to both (the hands on the
  ground ahead of elbows below the shoulders), so no clip is excepted.

### 2026-12-01: A character bleeds out by its blood volume, per zone, through the pending slot; the defaults set no rate

A realism pack's second body-model request, built engine-generic for any game: of the soldiers who
died of wounds they could have survived, nine in ten died of haemorrhage (Eastridge, *Death on
the battlefield*, 2012), and a limb hit should be a decision (treat it, or go down in minutes),
not a number of damage (`design/ballistics.md`, *Bleeding*).

- **A rate per zone, two fields: `bleed_ml_per_min` and `bleed_above_j`.** A hit that leaves the
  threshold's joules in a zone with a rate opens a wound of that rate. Chosen for the same
  reason as the clock: how fast a wound bleeds is anatomy, which vessel the round crossed,
  which is what a zone names; and it is document data, a table a pack sets once. The threshold
  exists because a limb's zone takes a through-and-through of the muscle as well as one of the
  artery: a pack says in joules where a hole counts.
- **The blood on the `health` component, per character: `blood_volume_ml` and
  `bleed_down_share`.** Chosen over a setting of the world because the `health` is what a hit
  takes away and bleeding takes the same character down: the two belong together, and a beast
  of another size (a prefab) brings its own volume without a second table. The defaults are an
  adult's, 5000 mL and 0.35 (1750 mL): the research's band of 30 to 40 % of the blood volume.
- **Whole microlitres, not floating point.** The simulation keeps positions in `f64` and adds a
  tick's worth each tick, which is right where the sum is never compared with an exact number.
  Here it is: "down after exactly 1750 mL" and the same tick on every platform and in wasm, and
  a sum of 31500 fractions of a tick is not exactly 1750 in binary. So a rate is kept in whole
  microlitres per minute (the document's value to the nearest) and the loss as the sum over the
  ticks gone by of the rate of each tick, in microlitres times ticks per minute; the volume is
  that over 3600, rounded down. Nothing is rounded away between ticks (a tick of a 1 µL/min
  wound is 0.28 µL), and the integers are the same bits everywhere.
- **The down tick is computed where the rate changes, not accumulated towards.** Between two
  hits the loss is a straight line, so a wound computes `ceil((share * volume - what was lost by
  the tick before) / rate)` ticks from the tick of the hit, once, and puts that tick in the
  pending slot. The slot holds an exact tick, as it does for a zone's clock; no tick-by-tick
  comparison can be off by one. The tick of the hit counts as a whole one, as a clock's does.
- **Through the pending slot, with a cause.** The slot of the delayed down (2026-12-01, above)
  gains what counts down: a zone's clock or the bleeding. The earliest of a character's clocks
  stands, whichever started it; a later wound only brings the down forward; a down by any other
  cause drops both without a second `down`. One mechanism, one `down` event, one place in the
  state hash. The `down` of a bleed says `delayed: true` (the hit came earlier) and
  `cause: "bleed"`, written only then, so every existing `down` JSON is as it was; its zone is
  the one that bled most by that tick, by loss rather than by rate (a slow early wound can
  outrun a fast late one), and `who` the shooter of that zone's first wound.
- **One wound per round per zone, its fragments included.** A round that breaks up in a thigh
  leaves energy there several times (the point, each fragment); at the zone's full rate each
  time, a fragmenting round would open five wounds where the round it was opens one, by default
  from a few joules. The round is the wound; a second round is a second wound.
- **A `bleeding` event of its own, not a field of `wounded`.** `wounded` means a zone's clock
  started; a scenario that reacts to it (a man will drop in ten seconds) should not fire for a
  bleed that takes minutes unless it asks to. Both carry `down_at_tick`, the earliest of the
  character's clocks, so either says when the character goes down whatever started it. It has
  `who` (the shooter) as every combat event, and a trigger waits for it. `sim.state` lists
  `blood_lost_ml` and `bleed_ml_per_min` while a character bleeds.
- **In the state hash only while anybody bleeds**, under a mark of its own: the rate and the
  loss, per zone too. The loss changes every tick, so a bleeding character moves the hash every
  tick, as a walking one does.
- **The defaults are unchanged on purpose.** No default zone has a rate, and a `health` without
  the two fields writes what it did: every world keeps its file text and every pinned hash (the
  engine's and the wasm check's) stays where it was. The design doc gives the table a realistic
  pack chooses from (thigh 100 to 300, abdomen 200 and more, thorax 150 to 300, arm 50 to 150,
  muscle 0).
- **The seam for treatment is the record, and treatment was not built with it** (*Open* at
  the time; the tourniquet is the decision below, of the same day). A character's bleeding
  keeps each zone's rate and loss with the shooter of its first wound: a tourniquet on a
  limb's zone subtracts that rate and clears the slot when nothing bleeds any more. The
  record goes when the character goes down, as a spent clock does, so the state after a down
  does not depend on how it got there.

### 2026-12-01: A tourniquet is an input with a duration the game supplies; it stops its zone's bleeding and any new wound there, and truncal zones are refused

The treatment of the bleeding (above), built the same day, engine-generic for any game
(`design/ballistics.md`, *Bleeding*): whether a tourniquet goes on in time is the whole
decision of a limb wound (Kragh), so it is what a player, an agent or a script does with a
wounded character.

- **An input, with a duration the game supplies.** `sim.input {entity, treat: {target, zone,
  kind, duration_s}}`, as a stance or a press of `vault` is an input: whoever writes a
  character's input makes it treat, a keyboard, a script, an agent or the network, and a
  journal replays it. Chosen over a world command because treating is something a character
  does with its hands and its time, like walking or vaulting, not something the game master
  does to the document: it is refused the same way (a character that is down does nothing),
  and it goes with the character. The engine has no items and no table of how long tying a
  band takes; a realism pack has. So the number comes with each command, bounded (0 to 600
  s), and the engine makes whole ticks of it, rounded up. The application lives in the
  simulation, not in the stored input: `treat` is a press that starts an application at once,
  as `vault` starts a move, and the stored input (which is `Copy`, and carries no names)
  keeps nothing of it.
- **One application per treater, dropped when either side is out.** A treater has one pair of
  hands; a new `treat` of the same treater replaces the one in progress. When the treater or
  the target goes down, or one of them leaves the running world, the application is dropped
  and nothing is applied: a `treatment_dropped` event says why. A down due in the tick the
  application would have been done comes first.
- **The zone's rate goes, its loss stays, and the zone is marked.** A tourniquet sits above
  the wound: it stops what bleeds below it now and anything opened below it later, so a later
  wound in that zone opens no bleeding wound (it still costs health and a limb as any round
  does), while wounds on other zones bleed as before. The blood already lost is not given
  back: the credit stays in the record, so the down tick of what still bleeds is computed
  from it as a new wound computes it, and the pending slot that counted the bleed is replaced
  or, when nothing bleeds, cleared. A zone's clock (`down_after_s`) is not touched: it was
  the earlier, and the bleeding only comes later now. The record stays while a tourniquet is
  on (it keeps the mark), so `sim.state` lists what was lost and a rate of 0.
- **Truncal zones are refused.** A zone without a `limb` (the head, the thorax, the abdomen
  and the pelvis by the defaults) has no limb to put a band round: those wounds are treated
  another way, which is not built (*Open*). The sentence names the zone and lists the zones
  that have a limb. A tourniquet on a zone that does not bleed is allowed: the engine does
  not know what a game wants of a sound limb, and the mark is all it sets.
- **In the state hash only while there is any**, under a mark of its own: the applications in
  progress and the zones a tourniquet is on, since the mark decides what a later wound there
  does, which the rate of 0 alone would not say. So every world that ties none keeps its
  pinned hashes.
- **Not built** (*Open*): taking one off, what a limb does under one, a dressing for
  junctional and truncal wounds, a medic, and a key of the window.

### 2026-12-01: A round that leaves a zone inside another is entered in it where it leaves the first

The body model's walk (`design/ballistics.md`, *Bodies*) is in one zone at a time and, after
a zone, looked for the next only from just beyond that zone's exit. The default arms hang over
the trunk's zones, so a round from the side at abdomen height went through the right arm, left
it 9 mm inside the abdomen, crossed the abdomen without leaving anything there and went on
through the other arm: found by the worker who built the wound's clock. A pack that gives a
zone of the trunk a clock or a threshold never saw a side shot through an arm start it, and
the energy a side shot leaves in the trunk was lost.

- **A zone that holds the point where the round leaves another is entered at that point.** Its
  entry is that point, its chord runs to its own exit, and every rule of a zone applies from
  there, to the depth the round has left when it enters. Chosen over moving the round's origin
  past each zone (how the fragments walk) because every cut would then be made from another
  origin and compute other bits, the pinned hashes included; chosen over walking together the
  zones a round is in because one stretch of tissue would be paid for several times. A walk
  that crosses no overlap is the same operations as before, bit for bit.
- **Of the zones that hold the point the round leaves the first comes first** (ties by the
  zone's place in the body); a zone it already walked is not entered again, and it is entered
  before anything that lies ahead of the point. Nothing is sorted by name: the same bits on
  every platform.
- **Nothing else moved.** The pins of a shot through two zones with a gap (the energies and the
  health, to a billionth) are what they were, and the native report of the wasmcheck is
  identical per scenario before and after (21 scenarios, 537 hashes; wasm and native
  bit-identical): no scenario shoots through an overlap (`hit-zones` shoots a leg along its
  line, a helmet from the front, a plate from the front, a lying body's head from the north
  and an arm along its axis, where the round stops). No golden hash was re-pinned.
- **Left as it is, found while testing.** The walk hands a round over only where it leaves a
  zone. So a zone that lies wholly inside another along the round's way is not entered: a
  6 cm zone in the thorax that downs above 1 J never downs a round through the middle, and a
  second zone with the thorax's own shape is never entered either. And the plate over the
  second zone is not met by a round that comes out of the first: a steel side plate 6.35 mm
  and a ceramic one 20 mm over the abdomen's right flank take nothing from a side shot through
  the arm (the round is inside the shell or under it when the arm lets it go), while the same
  steel plate is met by a shot from 30 degrees off the right that passes beside the arm. Both
  need a hand-over in the middle of a zone's chord, to a plate or to a zone it is inside: a
  change of the walk's plate rule (a plate is met from outside its shell only), which is its
  own decision. Until then a pack that wants an inner zone's rule gives the zone a shape the
  round meets first, and armour on a flank under an arm does not stop a shot through the arm.
- **Two facts of the fragment walk, unchanged.** It moves its origin past each zone, so it
  already entered a zone it was inside, but of the zones that hold its start it takes the first
  in the body, not the one it leaves first. And each zone takes the share of its path of what
  the fragment has left, so a fragment whose depth runs over two zones keeps part of its energy
  to itself (four fragments crossing an arm and an abdomen: a fifth of theirs).

### 2026-12-01: The walk's one rule is the zone a round leaves first; a fragment's energy is fully accounted

The four facts the entry above left, closed in `fix/body-walk-2`, each its own commit with its
tests red before and green after (`docs/design/ballistics.md`, the *As built* sections of that
day). Decided by the orchestrator's brief; built by a worker.

- **One rule, wherever a round is put among zones: it is in the zone it leaves first of the
  zones that hold the point it is at** (ties by the zone's place in the body; nothing is sorted
  by name). It was the rule of the hand-over of the overlap only. Now it is also the rule where
  a round starts inside the body (after a plate turned it, where it broke up) and where a
  fragment starts and leaves a zone: those took the first zone in the body, as anything ahead
  at one point. And it is the rule inside a zone's chord: the entry of a zone the round is in
  from there (one it leaves before the zone it is in) ends the stretch there. A zone the round
  only passes into, which it leaves after the zone it is in (the abdomen under the arm, the
  other leg where the legs meet), does not end the stretch: it is entered where the round
  leaves that zone, as the entry above has it, so its pins and its walk are unchanged.
- **A plate's shell inside a zone's chord is met** where the round enters it from outside, also
  within the stretch of a zone it is in: the shell of a side plate over the abdomen lies in the
  9 mm where the arm hangs over the abdomen. The zone is paid for the piece up to the shell
  and the plate is met as from outside. The plate rule itself is kept: a plate is met from
  outside its shell only. So a steel side plate 6.35 mm and a ceramic one 20 mm over the
  abdomen stop the side shot through the arm (health 85.46 against 41.0 without one); a shot
  from 30 degrees that passes beside the arm gives the numbers it always did, to a billionth.
- **A zone wholly inside another along the way is entered at its entry**: outer, inner, outer,
  each piece by the depth rule, so the pieces cost what the one chord would have, and the
  round is in the outer one again where it leaves the inner one. A 6 cm zone at the thorax's
  centre that downs above 1 J now downs a round straight in from the front (it takes 167 J). A
  zone of the thorax's own shape is never entered beside it; of two of one shape, the first
  in the body is entered, once.
- **A fragment's energy is left in the zones it went through or carried out of them.** A zone
  took the share of its path of the fragment's whole depth out of what the fragment had left,
  and one that left its last zone with depth to spare kept the rest: a third of a fragment that
  leaves an arm sideways was lost, a fifth of four crossing an arm and an abdomen. Now each
  zone takes the share of its path of the depth the fragment has left there, the round's rule,
  and all of it where its depth runs out; what it still has where its way ends outside a zone
  is the fragment's `exit_j` on the `fragment` event. Chosen over stopping the fragment in its
  last zone (a fragment in a part of the capsule no zone holds would then wound a zone it is
  not in) and over a new event per fragment (the volume: at most 16 per break).
- **The `down` event names the zone whose rule downs the character** (its `down_above_j`), and
  the last zone the round was in only when its health does. It named the last zone always: the
  thorax, after a small zone inside it had downed the character. Found by the test of the inner
  zone; no scenario has a round that downs a character and goes on into another zone.
- **Hashes.** The native report of the wasmcheck is identical per scenario before and after
  the first four commits (21 scenarios, 537 hashes; wasm and native bit-identical each time):
  none shoots at a plate under an arm, through an inner zone, at a start among zones or at a
  fragment. The fifth commit adds to `hit-zones` the shot the entry above suggested, a side
  shot at 1.15 m from a gun ten metres east of a soldier standing west of it (a new soldier
  and gun, twenty metres north of the others, fired at tick 100): right arm 10.8 cm, abdomen
  33.3 cm (entered where the round leaves the arm), left arm 9.9 cm, out of the body. So that
  scenario's hashes move, by that shot alone:
  | hash of `hit-zones` | before (`f570a8e`) | after |
  |---|---|---|
  | tick 0 | `08ed477a6bc4723f` | `f69696edb2be3199` |
  | tick 60 | `fc13d447410f4777` | `bc396bd805ed3a82` |
  | tick 120 | `f6494018d7142a18` | `b8a4440f8fb8b185` |
  | tick 180 | `bee83390b986ce9b` | `3c85de72694183a2` |
  | tick 240 | `4567e1f0b5bac018` | `2d4b96fede4a64cc` |
  | events | `a51a4d3b04ef738c` (9 events) | `6dfd42093bd63b84` (13 events) |
  | limbs | `11bc027cfafc60d1` | `11bc027cfafc60d1` (unmoved) |

  The gun and the soldier are in the world from tick 0, so every checkpoint moves; the shot
  adds four events (three `penetrate`, the ground's `hit`). Nothing of the other twenty
  scenarios moved.
  Every other scenario is identical before and after, and wasm is bit-identical to native on
  the overlap branch in Node. No golden hash was re-pinned (none pins `hit-zones`).
- **Left as it is, found on the way.** (1) Zones whose surfaces touch exactly along a round's
  way (the exit of one is the entry of the next) are not entered by the hand-over: the next
  is looked for from just past the exit. The defaults have none (their spheres overlap), and
  no pack has asked for them. (2) A fragment does not enter a zone wholly inside the one it is
  in: it stays in that zone to its exit or the end of its depth (the round does enter it);
  the defaults have no inner zone. (3) `Launcher::default()` has a dispersion: a scratch shot
  without `dispersion_mrad: 0.0` lands 1.8 mm off the line at 10 m.

### 2026-12-01: A held item's view is the item's data; the compass follows the character's heading; mils are 6400 to the turn

A game asked for binoculars and a compass in the first person (roadmap M10): things a character
holds up and looks through. Built engine-generic (`design/held-weapon.md`, *Held view*).

- **The item's data, not a gadget type.** There is no `binoculars` component and no `compass`
  component: the first model mounted on a character's model, the item the held-weapon system
  already draws relative to the eye, declares a `held_view` on its attachment: a field of view
  or a zoom, an overlay image, a raise time, an optional compass card and readouts in a bitmap
  font. Chosen over fixed gadget types because the engine's rule is *mechanisms in the engine,
  things in packs* (2026-11-18): what makes binoculars binoculars is a picture and four numbers,
  all the pack's, and a third thing to look through (a scope that magnifies, a map reader) then
  needs no engine change. Chosen over the hold's place in the glTF `extras` because none of it
  depends on the model's geometry, all of it is pack content an agent should set with a command
  (`attachment.add {held_view}`), and the browser, which cannot mount a hold yet, draws it
  from the document alone. Written only when set: a world without one keeps its text and its
  hash. The window raises it and the simulation is not told: while raised the window sends no
  `fire`, no `aiming` and no `run`, the player's hands as for a weapon kept out of a wall, so
  no input field and no pinned hash moved.
- **The heading is the character's, not the camera's or the head's.** A compass in a hand
  turns with the body that holds it: `heading_deg` is the facing of the body (`rotation_y_deg`
  the other way round, clockwise from north), whatever free look does with the head and
  whatever the camera does with its pitch. `sim.state` gives it beside `rotation_y_deg`, for a
  script or an agent. The card turns the other way (`-heading`), so its north mark points at
  the world's north.
- **The card's follow is exact per frame.** A damped second-order follow (0.6 of critical: it
  swings past and comes back) stepped exactly over each frame's time, so the same seconds give
  the same card at any frame rate; `settle_s` (0.6 s) is the time a full turn is within half a
  degree by.
- **Mils are 6400 to the turn**, the compasses of the same armies the engine's other
  conventions come from (NATO), not the 6000 of some and the 6300 of others: 1600 to a right
  angle, about 17.78 to a degree. `heading_mils` rounds to the nearest.
- **Readouts are a bitmap font of the pack.** The window draws no text of its own (the
  versatile engine track's text drawing is not built); a row of glyph cells is content a pack
  has anyway, needs no font engine and renders the same on every GPU.
- **The overlay keeps its aspect and stretches its edge.** An overlay image is shown as large
  as fits, and the rest of the picture shows the image's edge pixels: a black-rimmed optic
  gives black bars and a transparent rim gives none, with no letterbox colour to choose.

### 2026-12-02: Clips are the picture's, fitted to the simulation's numbers, and are named by convention

Decided by the orchestrator's brief of 2026-12-02 for M6's *Named clips driven by the
simulation* (`feat/sim-clips`); built by a worker. `docs/design/clips.md` has the whole.

- **The names.** A game's detailed weapons (made in Blender, exported as glTF) bring their own
  clips, and the engine and the game agree on their names: `fire` (one shot cycle), `dry`,
  `reload`, `reload_empty`, `charge`, `selector_<mode>`, with keyframes on the part nodes from
  frame 0 (`bolt_carrier`, `charging_handle`, `trigger`, `selector`, `port_cover`, `magazine`,
  `mag_follower`, `round_top`, `round_chambered`, `case`; a `_LOD<n>` suffix is allowed and
  matched by the base name). The engine's events map to them: a shot plays `fire`; a reload
  plays `reload_empty` when the model has it and the magazine ran empty (the only reload the
  simulation reports today), else `reload`; a pull on an empty magazine plays `dry`. A missing
  clip is silently not played, as it always was. Fire modes are not on this base: the
  `selector_<mode>` name is agreed and nothing starts it yet.
- **Fitted, never slowed.** A clip longer than the simulation's duration is sped up to end
  with it: `fire` to the launcher's `rate_s`, a reload to `reload_s` (a 0.12 s `fire` on
  `rate_s` 0.075 is over at 0.075 s; a 3.0 s `reload` on `reload_s` 2.4 at 2.4 s, and the pose
  at half the one is the pose at half the other). A clip shorter than the duration plays as
  authored and holds its end: a slower-than-authored play is not the engine's default (it
  looks wrong, and is data when a game wants it). Chosen over stretching both ways, which would
  slow every short clip down.
- **Nothing enters the state hash.** The `shots` of `sim.step` never did; the clip and the
  launcher's numbers are read when the play poses, and the pose is a function of the clip, the
  event's tick, the numbers and the clock. The same events twice, or a replayed journal, give
  the same poses frame by frame (to 1e-9). The wasm-hash report is the base's own bytes.
- **One channel, every level.** A clip's channel on any level of a part is read on the group's
  finest node, which every coarser level stands in for (`animation.md`), so a clip authored on
  `bolt_carrier_LOD0` moves `_LOD1` alike. Chosen over a channel per level, which would have
  every animator key the same motion twice; a clip keyed on two levels keeps the first channel
  and says so.
- **The example weapon** is an engine-owned file made by a versioned headless `bpy` script
  (`tools/models/example_weapon.py`, Blender 5.2 LTS, the same bytes on every run), committed
  with its script as a test asset: boxes for a receiver, a bolt carrier, a charging handle, a
  trigger, a selector, a magazine with its top round, a case and the sights, two levels for the
  big parts, the four sockets (`muzzle`, `eject_port` with +X the ejection direction,
  `magazine_well`, `sight`) and the six agreed clips plus `dry`. Engine-generic: no game's,
  product's or real place's name in it.

### 2026-12-02: A pack declares its own actions as input, hashed only while on; fire mode, zeroing, held breath and the flashlight are engine actions; a lamp is simulation state

A game's control layout needs about twenty actions the engine had none for (radio, voice,
inventory, inspect weapon, low ready, a watch, ...). Two questions, decided once, engine-generic.

- **A controls file declares actions; the engine's actions keep engine meaning.** A declared
  action (`actions` in a pack's or the user's `controls.json`: name, kind, label, group,
  bindings) is input like any action: the window turns its bindings into the record, `sim.input`
  carries what is on as `actions {name: value}`, and the simulation keeps it as state, with an
  `action` event on every turn and `action(e, "name")` / `action_went_on(e, "name")` in the
  expression language, so a game reacts without engine code. Chosen over "a pack's script
  handles its keys" because the engine's rule is that everything is a command and input is
  data: an agent, a replay and the journal must see a pack's action as they see `jump`. A
  declared action's name can never be an engine action's id (refused), so a pack cannot shadow
  the engine, and the top layer's declaration of a name wins.
- **Input, hashed only while on.** What is on is simulation state (everybody in a shared world
  sees the same), and part of the state hash only while any declared action is on for any
  character, like the posture and the pace: every world, script and journal without them keeps
  its hashes, and a world where all are turned off hashes as one that never had one. The
  binding (a key, a hold, a toggle) is the host's, never the document's, never hashed.
- **The four with engine meaning are engine actions, each hashed only when used.** `fire_mode`
  steps a launcher's declared `fire_modes` (the trigger of a launcher with modes is state from
  the first tick `fire` is held); `zero_up`/`zero_down` step its declared `zeros_m` (`zero_adjust`
  one setting a tick; the setting is state from the first step); `hold_breath` is a held button
  whose breath (held time, recovery) is state only while something of it is kept. `weapon_switch`
  is not built: the engine has one held weapon today (one `launcher` on the character), so the
  action is left out of the map until a character can carry several.
- **A flashlight is simulation state, drawn by the renderer.** The `flashlight` press switches
  the `light` the character carries; the document's `on` is the start value and the simulation's
  word stands over it from the first press, hashed only where it differs, so a replay and every
  player see the same lamp. A `light` with `cone_deg` is a spot along the character's look
  (VisionCraft's spot light); where it points is derived (the host hands the look of the
  character it follows), never state.
### 2026-12-02: Separable parts are held by simulation state, and come loose in a physics world of their own

Decided by the orchestrator's brief of 2026-12-02 for M6's *Separable parts* (`feat/parts`),
built on `feat/sim-clips`; built by a worker. `docs/design/clips.md` has the whole.

- **Held by state, not by an event.** A launcher's `parts` declare a node and its states per
  role: `cover` (`closed`, `open`), `bolt` (`home`, `back`) and `selector` (`at_start`, a fire
  mode each). The simulation keeps the state and moves it by what the launcher does: the cover
  opens at the first shot; the bolt goes back on the shot that empties the magazine; the
  selector only by `launcher.part`. A state names the clip whose last pose the part holds, and
  a node a launcher names is separable (its prims a list of their own), so the pose holds
  between clips. Chosen over posing from the events of `shots`, which know a shot and a reload
  but not "still open".
- **The bolt stays back through the reload, until `launcher.charge`.** The brief said "until
  `launcher.charge` (stays back through the reload)": `reload_empty` of the example weapon ends
  on the held pose, and only the command (a hand racking the charging handle) or a kept world
  sends the bolt home. A first version that released the bolt at the end of the reload was
  dropped the same day for that reason.
- **Hashed only where declared.** The held states and the loose parts are in the state hash
  under two marks, and only for a launcher that declares them: a world without parts hashes as
  before (the 537 pinned hashes of `gamecraft-wasmcheck` are the same bytes).
- **A physics world of their own.** A loose part (a spent case on every shot, the magazine on
  an empty reload) is a Rapier body behind the adapter, in a small world that holds the parts,
  the terrain's triangles under where the last one was thrown and the solids within 6 m. It
  starts with the weapon's own speed. Chosen over bodies in the main world: a world that never
  declares parts pays nothing, and the main world's colliders and its hash are untouched.
- **It leaves the socket where a picture draws the weapon.** The frame is the entity's own
  model's, or the first attachment shown on it that has the socket (a character's rifle in its
  hand, placed as attachments are), never "the muzzle over the bore": a first version stood the
  model on the bore, and a still through the CLI showed the case leave 75 cm from the drawn
  port. Open: the first person, where the held weapon is drawn on the eye's frame.
- **The sockets are `socket_<name>` nodes.** The host reads no socket without the prefix of
  `attachments.md`, so the example weapon's `muzzle`, `eject_port`, `magazine_well` and `sight`
  were renamed `socket_muzzle`, `socket_eject_port`, `socket_magazine_well` and `socket_sight`
  (and the docs of the clips decision above say bare names). The engine still names them
  without the prefix.
- **An out node is shrunk, not zeroed.** The weapon's model hides the node whose part is loose
  by an instance matrix scaled by 1e-5: a zero matrix is not affine and VisionCraft refuses it.
- **Engine-generic.** A cover, a bolt, a selector, a case and a magazine: no game's, product's
  or real weapon's name in the engine's code or example model.

### 2026-12-02: The selector lever follows the fire mode, and its change is told like a shot

Decided when `feat/parts` and `feat/actions` met on `integration/s45` (showcase.14): the parts
branch built the lever as data a pack sets by `launcher.part`; the actions branch gave a
launcher fire modes (`fire_modes`, the `fire_mode` press) without a lever.
`docs/design/clips.md`, *The selector and the fire mode*, has the whole.

- **The lever follows the mode, where the launcher declares it.** Each change of fire mode puts
  the selector at the state of the new mode when `launcher.parts.selector` has a state of that
  name; a mode it has no state for leaves it, and so does a launcher without parts (which
  hashes as before: a pinned hash of three presses in `gamecraft-sim/tests/parts.rs`).
  `launcher.part` still moves it by hand, and at the start the lever is on the launcher's
  first mode where it has a state for it. Chosen over "the lever is the pack's to move": a
  lever that says `semi` while the simulation fires automatic is a lie in the picture, and
  nothing else knows the mode but the simulation.
- **The change is told like a pull on an empty magazine: once, in `shots`.** `sim.step` hands
  out `shot: ["selector"]` with `mode` when the lever moved, not while it stands; a play of
  `selector_<mode>` is the picture's, as authored, and never in the hash. The clip is authored
  from the rest pose, so the lever starts it at the clip's first frame rather than where it
  was: blending from the pose before is VisionCraft's playback's to do, not a second set of
  clips here.

### 2026-12-02: Lamp stills are read through a median: the software adapter's speckle at the lamp

Found when `feat/lamp-metering` was merged on `integration/s45`: its test failed on the
build server's software adapter and passed on the Intel GPU it was written on, with the same
exposure and the same falloff along the row through the hot spot (131 at the centre, 118, 96,
61 and 12 at 0.19, 0.24, 0.29 and 0.34 m from it on the GPU; 132, 117, 93, 55 and 4 on
llvmpipe).

- **The fact.** On llvmpipe, when the eye is at the lamp (a torch carried at a character's
  eyes, a weapon light at the eye), about a fifth of the lit pixels of the wall 10 m away are
  black, in a pattern that is the same at every run and mirror-symmetric about the beam's
  axis; an eye 5 cm beside the lamp shows four such pixels, one 50 cm behind or 2 m to the
  side none, and the same scene by day is clean. A compute probe on the same adapter finds
  `inverseSqrt`, `normalize` and the spot's cone factor exact (to 1e-4) and `pow` of a
  negative base finite, so the lighting arithmetic is not it: the cause is in VisionCraft's
  forward pass and is open there. A scan along one row stops at the first black pixel, which
  read the 1.1 m pool as 0.43 m.
- **The decision.** `gamecraft-render/tests/lamp_metering.rs` reads the hot spot and its width
  through a 5 x 5 median and a disc's median, counts the isolated black pixels and prints the
  count with the numbers, and asserts the same thresholds on every adapter: it is not skipped
  on software, because the release gate's picture tests run on llvmpipe and the pool's
  geometry is the same there. A renderer that drops a fifth of its lit pixels is a defect to
  fix at VisionCraft, not a number to test for here.

### 2026-12-02: Aimed, the eye follows a share of the weapon's sway, so a red dot drifts

Decided by the orchestrator's brief of 2026-12-02 (`feat/dot-drift`), from a play test: aimed
through a red dot, the dot sat on the middle of the view, because the camera and the sight turned
together. A collimated dot shows where the weapon points, which is only worth anything if the
weapon can point somewhere else than the eye looks.

- The weapon's sway (the lag behind a turn, a small walk sway, scaled by the focus and by the
  breath's share of the dispersion) turns the weapon about the eye by its whole angle; aimed,
  the camera follows `AIM_EYE_FOLLOW` of it times the aim's amount. The dot's offset from the
  middle is `1 - AIM_EYE_FOLLOW` of the sway; hold breath shrinks it to 0.4 and a spent breath
  grows it to 1.6, as the dispersion does.
- The reticle is unchanged (2026-11-28): drawn on the sight's axis at infinity. Nothing of the
  simulation moves: a shot leaves along the simulation's aim, and nothing new is hashed.
- **Estimates, to be tuned by play:** `AIM_EYE_FOLLOW` 0.6 (a lag of 4 degrees drifts the dot
  1.6 degrees: clearly visible, small) and `WALK_SWAY_DEG` 0.3 degrees at a walk.

### 2026-12-02: The window's own tracers start at the drawn muzzle and converge onto the true path over 15 m; the flash follows the kick

A first-person weapon is drawn at the hip, about 10 cm right and 6.5 cm under the eye's axis,
while the simulation's bore is the eye's axis lowered by the sight height. A play test
measured the gap on a 960x540 frame at the hip: the tracer started about 65 pixels left of
and 43 above the drawn muzzle. Decided (rendering only, as other engines do for a view
model): the streaks of the projectiles the view's own character fired
(`Effects::own_tracers`, from `Game::effects`) are drawn from the muzzle of the weapon as
drawn this frame (`WorldRenderer::held_muzzle`), and each point of the streak is moved by the
gap between that muzzle and the simulation's launch point, linearly less with its distance
from the launch point, none from `TRACER_CONVERGE_M` = 15 m on: the streak leaves the drawn
muzzle and from 15 m on is the true path exactly, the gap only shrinking along the flight.
The launch point is the straight line back along the velocity over the projectile's age,
which is exact where the gap is not zero (the first 15 m). Other characters' streaks, and
every streak when no weapon is held, are the simulation's. The simulation, its hashes and its
hit points do not change. The muzzle the flash shows at now includes the kick of the shot
that lit it, as the weapon is drawn (it did not, and a kick of 2 degrees moves a muzzle half
a metre ahead by 2 cm).

### 2026-12-02: Carried weapons switch in the simulation: the slot in the hands acts, each slot keeps its own state, hashed only when used; `switch_s` is an estimate; three engine actions

Part 1 gave a character `weapons` (named slots, each with a launcher). Decided once,
engine-generic:

- **The slot in the hands acts, and each slot keeps its own state.** Wherever the simulation
  read a character's launcher it now takes the launcher of the slot in its hands
  (`Sim::launcher_of`): shots, magazine and reload, fire mode, zero, `query.aim`, the flight of
  a shot. A slot's magazine, trigger and zero are its own (`slot_magazines`, `slot_settings`),
  so switching away and back keeps the rounds left; a reload of the slot put away is cancelled
  and starts again once that slot is drawn empty. A character with a plain `launcher` keeps
  its maps and its behaviour unchanged. Chosen over "one launcher entity per weapon" (the
  alternative noted on 2026-12-02 above) because the data of part 1 is one component and the
  simulation then needs no second entity to find; the state per slot is a map keyed by
  (character, slot), kept only while it is not what the document gives.
- **Hashed only when used.** The slot in the hands is the simulation's word, hashed only for a
  character with `weapons` and only once a switch moved it off the document's `active`; a
  switch under way is state from its first tick; what a slot keeps is state from its first
  shot or press. Every existing world keeps its hash (none carries `weapons`), and a
  character back on its document's slot with nothing fired hashes as one that never switched.
  The `weapon` press itself is never hashed: what it set is. The lamp of 2026-12-02 is the
  pattern.
- **`switch_s` is an estimate** (0.8 s, the slot drawn's; a sidearm faster than a rifle), to be
  matched by a play test like the breath's numbers. During it nothing fires and `sim.fire`
  waits, saying how long; the tick the switch ends in is the first that may fire.
- **Three engine actions, each one `weapon` ask of `sim.input`**: `weapon_switch` (next, `KeyQ`
  by default: the wheel is the pace's, and Q is where layouts keep the last-weapon key),
  `weapon_previous` (nothing by default) and `weapon_slot_1` to `weapon_slot_8` (the number
  keys). Chosen over one action with a parameter because an action is a button and the record
  maps one id to one field (`crouch`/`prone` name `stance` the same way); the window takes one
  ask a tick, a slot's press first. A `weapon` event (who, from, to) is a trigger's `when`
  with `from`/`to` filters, and the journal replays it.
- **The picture is not in this step.** The renderer's instances are an entity's own model or
  an attachment by path; a slot's model at a socket is a third kind of source through the
  items, the character groups, `place_held`, the shadows and the far levels. Written up as
  open in `design/held-weapon.md` with the design; the sound of a shot already takes the slot
  in the hands.

### 2026-12-02: The held parts of a carried weapon are those of the launcher in the hands, and a switch starts the parts of the slot drawn

Decided when `feat/weapon-switch` met `feat/parts` on `integration/s45` (showcase.17): the
switch branch made the slot in the hands the launcher that acts; the parts branch gave a
launcher held parts and loose parts, read from the entity's own `launcher` only.
`docs/design/clips.md`, *The parts of a carried weapon*, has the whole.

- **One rule, everywhere.** Wherever the simulation read a launcher's parts it takes the
  launcher that acts for the character (`Sim::launcher_of`): the slot in the hands where it
  carries `weapons`, else its own. The held state, the lever that follows the fire mode, the
  nodes that come loose, `launcher.part` and `launcher.charge` (and, without a simulation, the
  `at_start` of the slot the document puts in the hands) all follow it. Chosen over "a
  character with `weapons` has no parts until its slot's model is drawn": the simulation's
  state must not depend on what a picture can show.
- **A switch starts the parts of the slot drawn; they are not kept per slot.** Drawn, a slot's
  parts start where its launcher declares, as what the slot keeps of its magazine says (the
  cover open where it has fired, the bolt back where it is empty), and the lever at that
  slot's fire mode. The parts of the slot put away are not kept, so a cover or bolt set by
  hand starts over when the slot is drawn again. Chosen as the small cut for the merge: a map
  of held parts keyed by (character, slot), as the magazines and the settings are, is the
  follow-up (`clips.md`, *Open*). The states hash as held state as before; a world whose
  slots declare no part hashes as it did.
### 2026-12-02: The simulation flies the round the magazine names; the catalog is the pack's, handed to the world, and enters the hash only where a launcher names ammunition

`ammo.json` existed since the projects milestone as data the loader checked (`loadout` ids
against the catalog) while every shot flew the launcher's own numbers. Decided with
showcase.15 (the ammo catalog in the simulation and the picture);
`docs/design/ballistics.md`, *The round in the shot*, has the whole.

- **A round is a card, and `fires` says whether anything flies.** `projectile` (the default,
  and not written) needs the card; `blank` is the report of a shot without a projectile; `none`
  is an inert round the action cycles out on a dry pull. Every optional field takes `null` as
  absent, because the data packs write a blank with `muzzle_velocity_mps: 0` and the rest
  `null`, and a catalog that must be rewritten before it loads is a catalog nobody loads.
  Chosen over "inert rounds are removed from the catalog at load": the simulation is where
  the magazine's count and the action's cycle are known.
- **The catalog is data of the pack, handed to the world by the host, not document data.** A
  world keeps it (`World::set_ammo_catalog`) and does not write it: a document that embeds a
  pack's catalog could not follow a pack's update, and every entity of it would be an edit to
  merge. `project.open` merges the packs' catalogs in load order. Chosen over "entities carry
  their round's card inline": a card copied into every launcher is a second copy of the pack.
- **A round without a card is refused by name, and the magazine stands.** Not skipped, not
  fired as the launcher's own: a shot that silently flies other numbers than the pack wrote is
  a bug nobody can see, and a trigger that quietly eats a round is worse. `sim.fire` answers
  an error naming the launcher and the round; a held trigger says it once as a problem.
- **The hash gains a block under its own mark, written only where a launcher names ammunition
  or a projectile in flight was named a round.** The alternative, hashing the round of every
  shot unconditionally, would have moved every pinned hash in the repository for a feature
  those worlds do not use. The block holds the next round of each magazine that names
  ammunition and the round of each named projectile: two runs that load the same magazine
  differently end on different hashes, and a blank or an inert round changes the count of the
  magazine as a shot does.
- **The tracer is the round's, and a round without one shows nothing.** Before, every
  projectile drew the same warm streak. Chosen over "the streak stays unless the round says
  otherwise": a ball round that draws a tracer lies about what is in the air, and the catalog
  is where a pack says it. A launcher that names no ammunition keeps the streak of before.
  The window draws it on the camera's time as its other tracers; `view.render` draws it in a
  still of a shot in flight (`RenderRequest::tracers`, through `Projectile::streak`, the one
  geometry for both).
- **The case is the round's** where the round declares one and the host measured its asset and
  node; else the launcher's own node. A picture that drew every case as the weapon's would
  show a brass case where the pack wrote a steel one.
- **The top round is shown by variant nodes of the model, `round_top.<ammo id>`, and put out
  by the simulation** (`Sim::out_nodes`, as the case and the magazine are). Chosen over "the
  renderer tints the tip by the round's `tip_color`": the renderer has no per-launcher material
  variants, and a node per round is what a pack can model today. A model with the plain
  `round_top` only shows it whatever the round (the tip's tint is an open point), and goes out
  with an empty magazine. The renderer reads those nodes as parts of the model, and reads the
  node rig of a model that has no clips when it has parts: before, a part of such a model
  could be neither posed nor put out.
- **A journal embeds the document only; a host that hands more replays through
  `Journal::replay_in`.** The journal's own copy of the document keeps what the host handed
  the session (the catalog with it), so a replay in the session is the recorded one; from the
  file the catalog is gone, and a bare replay diverges where a shot is refused. Chosen over
  embedding host data in every journal: a project's models and catalogs are the project's,
  not the record of a run.

### 2026-12-03: A plate wears where it is hit, can fail, and keeps its damage as state of the simulation

Realism first, and the realism pack's body model (its item 3): a plate stopped or slowed every
round the same way however often it was hit. Real plates do not: a ceramic tile is destroyed
around a hit and a round nearby meets comminuted ceramic (hence the 51 mm fair-hit spacing of
NIJ Standard-0101.06, 7.6.2; the Johnson–Holmquist model gives failed ceramic a few per cent
of its intact strength), steel spreads and tears under repeated impacts (Qiang and Zhang 2022;
Shen et al. 2022). Wanted: a plate that takes several hits wears, cracks and can fail, as data,
engine-generic. Decisions (`design/ballistics.md`, *Plates wear*):

- **Three fields on a material, in a `wear` block.** `radius_m` (where a hit damages: a disc
  around it), `loss_m_per_j` (how much effective thickness a round takes off there per joule
  it leaves in the plate) and the optional `fails_after_j` (when the plate fails as a whole).
  Chosen over a damage field per spot of the plate (a document cannot hold it and a game does
  not want to: it is state, like a limb's wound), over a count of hits (energy is what breaks
  a plate, and a round that is barely stopped should take more off than one that passes), and
  over a crack pattern (far beyond what a round's walk can read). The brief's fourth, spall
  of steel through the fragment mechanism, is left in *Open*: those fragments start in a body
  with a depth in tissue, spall starts at a plate's back with the round's energy. (Decided
  2026-12-09: the material's own `spall` block, thrown from the plate's back through the same
  fragment walk; the last entry of this file.)
- **State of the simulation, hashed only while any plate took something.** Per plate: its
  hits, absorbed joules, whether it failed, and per hit where it landed in the body's own
  frame and what it took off there (at most 32 spots). The body's frame, so the damage follows
  the plate through postures. A material without `wear` keeps no record, is met bit for bit as
  before and changes no hash: three wasmcheck scenarios of plates are pinned at their hashes.
- **The walk scales the chord.** The share of the thickness left where the round lands is
  `1 - lost / thickness`, and the rule of *Materials* runs on the chord times that share, so a
  worn spot lets a round through with most of its energy and a fresh spot beside it stops it.
  A failed plate is not met at all: the zone under it, at its own size, or the plate behind it.
- **Said and steered.** `hit` gains `plate_wear` and `plate_failed`; a `plate_failed` event
  (no trigger on it yet; ~~a trigger on it~~ since 2026-12-09, the last entry of this file);
  `entity.get` and `sim.state` list `plates`; `plate.set_wear` and `plate.replace` are play
  commands of the game master, recorded in the journal, touching no document. **Open:** ~~spall;
  a trigger on `plate_failed`~~ (both 2026-12-09); what the renderer does with a worn plate.

### 2026-12-03: Carried weapon models follow their slots

The renderer treats a slot model at a character socket as its own source, identified by slot
index even when slots share an asset. The selected model is held and other models are stowed
where declared; a slot without a model is invisible. The picture lowers the outgoing model
and raises the incoming one over a switch, sampling their authored `holster` and `draw` clips
when present. The outgoing part states are retained for the first half of the switch, then the
incoming states take over. This keeps the picture aligned with the visible model while the
simulation selects the incoming slot at the start; plain launchers retain their mounted path.

### 2026-12-03: A renderer's pipelines are made once, for the quality it starts with; the far-cache tests keep one renderer alive at a time

Decided with `perf/far-cache-memory` (integration/s48, showcase.17.1). The release gate's
`far_cache` binary was shut down on a hosted runner at 16.3 GB with four picture tests at a
time (run 14's shard 2, again in 16.1), so since 16.2 every GPU shard runs two at a time
(`RUST_TEST_THREADS=2`), which still peaks at 10.9 GB for that binary. Measured on the build
server (lavapipe 26.1.8, `LP_NUM_THREADS=4` as on a four-core runner,
`MESA_SHADER_CACHE_DISABLE=true` as on a fresh runner, `/usr/bin/time -v` on the test
executable; the four tests of a row ran at once, as did the whole-file rows):

| `far_cache` | peak RSS before | peak RSS after |
|---|---:|---:|
| `a_folder_that_may_not_be_written_is_only_read`: one renderer, no picture | 1.59 GB | 0.83 GB |
| `a_live_frame_loads_a_cached_block_instead_of_merging_it`: three renderers | 4.91 GB | 2.08 GB |
| `a_stale_or_damaged_file_is_merged_again_and_the_picture_still_matches` | 5.75 GB | 1.94 GB |
| `the_pictures_are_the_same_without_the_cache_cold_and_warm` | 5.72 GB | 1.94 GB |
| the file, two tests at a time | 10.86 GB | 3.59 GB |
| the file, four at a time | 16.46 GB | 5.70 GB |

- **The gigabytes are pipelines, in the driver.** A `WorldRenderer::new` left 1.43 GB in the
  process and a first picture 0.9 GB more; a sync a few MB, a picture's pixels 0.3 MB, and
  VisionCraft's estimate of every texture and render target after a picture 92 MB (80 of them
  the shadow maps; `WorldRenderer::texture_memory`). The 1.43 GB moved with none of the
  driver's knobs: 1429, 1428 and 1435 MB at 1, 4 and 32 rasterizer threads, 1421 MB with
  rasterization off (`LP_NO_RAST=1`), 1450 MB with a cold shader cache. It moved with the
  pipelines: 1.43 GB for two sets of 57, 0.70 GB for one, about 12 MB a pipeline. A pipeline
  costs lavapipe at its creation, in proportion to its shader and never mind a draw: 0.2 MB
  for a trivial fragment shader, 0.7 MB at sixteen unrolled steps, 1.8 MB at 128, 5.8 MB at
  512. A process keeps its peak (the allocator hands nothing back), but a dropped renderer's
  pipelines are freed for the next one: a fifth renderer, made after four were dropped, took
  1 MB more.
- **Made once.** `WorldRenderer::new` made VisionCraft's renderer at `Quality::HIGH` and set
  `LOW` a line later. VisionCraft keeps the pipelines of each shading and sample count it was
  asked for, for a change back (`other_pipelines`, `other_sampled`), so every renderer carried
  the high set beside the low one for as long as it lived, and made 57 pipelines nobody drew
  (the test of it took 37.5 s before, 13.5 s after, on the software adapter). It starts with
  `with_quality(LOW)` now: one set, the same pipelines the live view and the pictures drew
  before (`WorldRenderer::pipeline_builds` is 1; `a_new_renderer_compiles_its_pipelines_once`,
  red at 2). A renderer that changes to the high quality makes that set then, as it already
  made the high quality's sampled pipelines then.
- **One renderer alive at a time.** The tests of `far_cache.rs` compare pictures, statistics
  and counts, never renderers; each drops its renderer once they are taken
  (`docs/development.md`). `far_cells` (7.9 GB at four tests, 6.2 GB after) keeps several
  renderers alive the same way and is the next to take in hand.
- **Open, for VisionCraft.** A still makes a set of 57 pipelines on every call and drops it
  (`offscreen_pipelines`: the live shading is the fast one, a still's the full one): 0.9 GB
  and seconds on the software adapter, a driver's compile time on a GPU, where the renderer
  already keeps a set of that shading. That is VisionCraft's to change (`render_still`,
  `photo_begin`).
- **`RUST_TEST_THREADS`.** At four tests at a time `far_cache` now peaks at 5.7 GB,
  `far_cells` at 6.2, `far_items` at 3.1 and `far_shadows` at 3.4: under a hosted runner's
  16 GB. The other binaries ran four at a time until 16.1 without a shutdown; their peaks
  can be taken the same way before the limit goes back up.

### 2026-12-03: A loose part of the held weapon is handed over in the picture only, by the distance between the two ports over 0.12 s

Decided in `feat/fp-loose-parts` (from `integration/s50`), built by a worker for the open item
of *Separable parts*. `docs/design/clips.md`, *The first person*, has the whole.

- **The simulation does not move.** A case leaves the port of the weapon as the body carries
  it, as before: where it flies, lands and rests is the simulation's and in the state hash,
  and nothing here changes a hash (three hashes of a run with loose parts are pinned in
  `crates/gamecraft-sim/tests/it/parts.rs`). Chosen over throwing from a first-person port in
  the simulation: the simulation has no eye frame (the held frame is sway, bob, aim and lag,
  the window's clock, none of it state), and a replay, a picture and an agent must see the
  same parts at the same places.
- **The picture hands the viewer's own parts over.** For a view through the eyes of the
  character that threw the part, with its weapon held, the part is drawn as the simulation
  flies it, **moved by the distance from the port on the body's weapon to the port of the
  weapon as the view draws it** (both taken at the first frame the picture sees the part,
  kept for the part's life), and the move eases to nothing over `HANDOVER_S`, with no slope
  at either end; the part is turned as the drawn weapon is turned against the body's, by the
  same share (a slerp). Built first, and dropped: the part drawn **at** the drawn port, eased
  onto the simulated pose from there (the brief's first reading; a fixed offset was thought
  the poorer of the two). The simulation steps a part in the tick it is thrown in, so the
  first frame the picture sees the case it is a tick's flight (5 cm at 3 m/s) out from a seat
  2 cm inside the port: at the port itself the case sat inside the receiver and did not show
  (the GPU test found no pixel of it), and eased on from there it stood still at the shot
  and gathered speed as the share fell. Moved by the ports' distance it flies as the
  simulation flies it, out of the drawn weapon: one tick's flight beyond the drawn port,
  2.3 cm, on the drawn weapon's side. The share is a function of the part's **age in the
  simulation's seconds**, never of the renderer's clock: a picture (`view.render`) and the
  window draw the same tick the same way, and a pause holds nothing back.
- **`HANDOVER_S` is 0.12 s, an estimate** for a play test. Below it: the time a part can take
  to land. A magazine leaves at 0.5 m/s downwards and lands within 0.12 s only from a socket
  under 13 cm over the ground; the simulation stands a carried weapon on the entity's frame,
  whatever the stance, its sockets a metre and more up (a chest socket), so no part of a held
  weapon lands that soon. Above it: seven frames at sixty a second. The move is at most the
  distance between the two ports (14 cm at the hip, 13 cm aimed), at its fastest in the
  middle 1.5 times that distance over the time (1.7 m/s), beside a case that leaves at
  3 m/s; the first frame after the shot keeps 95 % of the move, the second 81 %. Whether the
  eye sees the move on a tumbling case: the play test, in the window.
- **Only while the two ports are within `HANDOVER_MAX_M`, half a metre.** The handover hides
  that one weapon is drawn at two places a hand's width apart on a body that stands: at the
  hip, aimed, leaning (the eye shifts up to 35 cm sideways with a lean; the body's socket
  does not). Further apart the simulation's weapon is not the weapon as drawn: the
  simulation stands a carried weapon on the entity's frame whatever the stance
  (`gamecraft_sim::parts::weapon_of`), and for a character with its eyes at 1.65 m and the
  weapon on a chest socket 1.5 m up, a crouched body draws it 0.6 to 1.0 m lower and a lying
  one 1.25 m (`held-weapon.md`, *Lying*; measured in `fp_loose.rs`). A part moved that far in a seventh of a
  second would be seen to jump, so there it is where the simulation has it from the first
  frame, as before. That mismatch is the simulation's to solve (*Open*: a weapon frame that
  follows the stance, a hash change).
- **Only what is drawn on the held frame.** The third person, a view that holds nothing, a
  weapon put away or gone, a drawn weapon without the socket: the part is where the
  simulation has it. Another character's parts are never handed over.
- **The simulation tells where a part came out of.** `Loose::outlet` is the socket's name and
  its frame in the world at the shot (not hashed: it follows from the shot), and
  `parts_state` hands it to the picture with the part's number, its owner and its age. What is
  drawn is asked of the renderer (`WorldRenderer::drawn_loose_parts`, `WorldRenderer::held_frame`),
  not only seen: rule 4.

### 2026-12-03: Native sound output: opt-in for development builds, on in the release binaries

`native-audio` (`cpal` 0.18) stays an opt-in cargo feature of `apps/gamecraft`; it is not a
default feature. The development machines have no ALSA
development files and must keep building and testing the default build, so the default build
stays ALSA-free; what a person who downloads a release gets is another matter. Decisions:

- **Opt-in for development builds**: `cargo build -p gamecraft --features native-audio`.
  `cpal` is a dependency of the non-wasm target table only, so no wasm build sees it and
  nothing below L5 depends on it. Without the feature the window has the null output and the
  console says why.
- **On in the release binaries and the AppImage**: `release.yml` installs `libasound2-dev` and
  builds with `--features gamecraft/native-audio`, so a downloaded window is heard. The binary
  links `libasound.so.2` dynamically (every desktop has it).
- **Built and tested where ALSA is**: a development machine with ALSA's development files
  and a GitHub CI job (`native-audio`: `libasound2-dev`, clippy with `-D warnings` and the
  tests of `gamecraft` with the feature), so the feature cannot rot. `cargo xtask ci` and the
  wasm check stay ALSA-free.
- **Written against cpal 0.18 and compiled.** The device's own format: `f32`, `i16`, `u16`
  and `i32` are mixed and converted (NaN is silence, the rest clamped); another format is an
  error that names it.
- **Never a crash, never a hang.** No output device, an unsupported format, a device that
  cannot be opened or played, a panic inside the host library (caught around opening it):
  `make()` returns the reason, the window tells it once and goes on silent. A stream error
  later (the device went away, an xrun) is told once and the stream goes on, silent until the
  device is back; a poisoned mixer lock gives silence. The callback does not allocate once its
  scratch buffer has grown.
- **Tests.** The conversions and a block through the mixer, including a poisoned lock, run
  without a sound card; no test opens a device.

### 2026-12-04: The weapon's states in the picture are read from the simulation

From the owner's play test of 2026-12-04 (the weapon reloaded without anything moving; the
weapon should lower on a toggle; a run should have its pose). Decisions:

- **The reload is the simulation's, read.** A picture plays a reload over the reload's own
  time from `Sim::reload_of` (`done`, `total_s`, `empty`): the weapon slots' reload
  (`reload_s` or `reload_empty_s` plus the slot's `access_s`) or a plain launcher's, which
  the simulation already kept and hashed. Nothing is kept twice, so no hash moved for it.
  `sim.state` lists it as `reload` only while one is (`design/held-weapon.md`, *A visible
  reload*).
- **The sequence, or the weapon's own clip.** Without a clip the picture plays a sequence by
  hand: the weapon tilted about its grip and brought in, the support hand to the well, the
  magazine drawn, carried to the pouch, back and seated, and the charging handle pulled for a
  weapon that ran empty; the magazine's and the handle's nodes move with it. A file with a
  clip `reload` (or `reload_empty`) plays that, fitted to the reload's time as a shot's clip
  is to its cycle. The window no longer starts the reload clip from the shot that began the
  reload: it follows the phase, so `view.render` at any tick shows the reload as it is.
- **The numbers are estimates** (the tilt, the pull towards the body, how far the magazine is
  drawn, the hand's turn on the magazine), stated as such in the docs, to be matched by a
  play test and by the stills of `tests/weapon_states.rs`.
- **Lowered on a toggle is the simulation's.** `sim.input {raise_held: true}` is a press that
  lowers the weapon in the character's hands, the next press raises it over the launcher's
  `raise_s` (a new optional field, 0.25 s by default, in whole ticks). A window-only pose
  would have let a script fire from a lowered weapon and would not have been the same over
  the control channel, and the point of the key is that nothing fires until the weapon is up:
  a trigger clicked or held while it is down is a shot asked for, made once in the tick it is
  up. The state (who is down, coming up, asked) is hashed after its own mark, only while any
  is: a world that never lowers a weapon keeps every hash (`design/held-weapon.md`, *Lowered
  on a toggle*). The key was the held view's; with a view item in the hands it stays that, so
  one key does both by what the character carries.
- **The run's pose is the simulation's too.** A character that runs has its weapon down by
  the run, under the same rule: nothing fires until the run stops and the weapon is up, so
  the first shot after a run waits 0.25 s. This moved the hashes of three scenarios whose
  characters fire right after a run (`example-600-ticks`, `skirmish-playthrough`,
  `steer-the-mesh`) from the first such shot on, and no other; a new scenario
  `weapon-downed` pins the toggle and the run (`design/held-weapon.md`, *The run pose*).
- **The poses' numbers are estimates** (how far down and across, the grip's move, the first
  person's drop and turn), stated as such, for the play test; the stills of
  `tests/weapon_states.rs` show them in both persons.

### 2026-12-04: A slot's model with its mounts, posed sockets, prone clips

Three engine requests from a game built on the engine, each its own commit. Decisions:

- **A weapon slot's model is drawn with what is mounted on it (request 46), through the one
  code path that draws an entity's mounts.** `WeaponSlot.attachments` is the same tree as a
  model component's, at most two levels under the slot, each mount validated and placed as
  `attachment.add` would: an optic on the slot model's top rail is the rifle's sight, so a
  red dot's reticle is drawn in the first person and the held frame and muzzle are those of a
  plain `launcher` character with the same mounts on its own model. A slot without a model
  holds what the character's own model mounts at the slot's `held_socket` (`hand_r` by
  default), nothing when nothing is mounted there. The weapon pose follows the selected
  slot's model: a launcher's for a launcher. A red dot was drawn once more on every rebuild
  of the scene because its reticle rows were never cleared with the scene's rows; they are.
- **`attachment.posed` is a host command (request 48), beside `view.render`.** Only a
  renderer poses a body (the animation, the weapon pose), and the engine knows nothing of
  it, so the command asks the host's `Pictures::pose`, whose default refuses, as a host
  without a renderer does. The body is posed by the smallest picture there is (16 by 16,
  drawn for its pose and kept by nobody); every socket asked for is answered with its
  `posed` frame, world axes, beside its `rest` frame from the document (the new
  `World::socket_place`, `place` without the mount's own scale), and `weapon` is the frame
  of what the character holds. `attachment.list` stays the document's view. A socket under
  no joint of the body, or of a model that is not skinned on the canonical skeleton, has
  its rest frame as the posed one. The document does not change.
- **The mannequin's prone clips are authored in its maths (request 49).** `prone_idle` is a
  breath, 4 s: the chest rises a centimetre and settles, the head with it. `crawl` moves the
  diagonal pairs together (the left forearm with the right knee, then the other two), 2 s a
  cycle for 0.32 m/s (a fifth of the walk), the body rolling 2 degrees with each reach, the
  legs keeping 96 % of their reach so a knee never locks; the prone height of the stance is
  bisected from the lowest skinned vertex, 4 mm over the ground, through a callback so the
  stance maths stays usable without the mesh. The file is rebuilt on the build host, twice
  into the same bytes; `base-body.glb` is not rebuilt (its generator needs the Anny body and
  torch, which the build host has not, and nothing reads its clips).

### 2026-12-04: A switch lowers the weapon about its own origin; only a vault turns it about the stock's end

From the release gate of `integration/s57` (2026-12-04): three GPU tests that passed at
showcase.25 failed once the weapon states and the sights were merged. Decisions:

- **A switch of slot lowers the weapon in the hands about its own origin**
  (`Held::switching`), as at showcase.25: dropped `LOWER_M`, its muzzle down `LOWER_DEG`, in
  the first person as in the third, out of the view at the half of the switch and in it until
  well on, so the `holster` and `draw` clips are seen. The vault's lowering (`Held::lower`)
  alone turns about the end of its stock (`LOWER_PIVOT_M`), as the fix of the stock in the eye
  decided: a switch is the hands carrying the weapon down, not a shouldered weapon pivoting.
  Lowered about the stock's end, the weapon had left the view by a fifth of the switch, so
  `tests/slots.rs` found no weapon at a quarter (`switching_lowers_the_weapon_in_the_hands`)
  and no clip of a part (`switch_animation_of_a_part_parent_keeps_the_held_part_state`).
- **The third person's `held::lowered` had a wrong pivot.** Turned about a "stock's end"
  counted from the parent's origin instead of the mount's, it swung a model at a socket 1.7 m
  up (a helmet at a head) more than a metre away from where it was: `tests/skinned.rs` saw
  none of its clip (`bone_mounted_slot_keeps_its_authored_animation_and_part_state`, 0
  pixels). It lowers about the weapon's own origin again, wherever it is mounted; unit tests
  of `held.rs` pin both lowerings.

### 2026-12-04: How good a soldier is, is nine optional numbers of its behaviour; a world that sets none keeps every hash

The first AI (2026-11-21) was rebuilt in the state machine of the integration line
(`design/ai.md`). Decisions:

- **Skill is data on the behaviour, not a new component.** `skill`, `precision`,
  `spot_time_s`, `aim_settle_s`, `aim_error_floor_mrad`, `courage`, `cover_search_m`,
  `calm_s` and `alertness` are optional fields of `behaviour`, each with a unit, a range and
  an error that names it, written to the file only when set. A scenario sets them with
  `ai.set` on the document and on the running world, for a character, a squad by tag or a
  list; `ai.inspect` shows what the behaviour is made of and what it knows and feels.
- **A behaviour that sets none of them decides exactly as before, and a world that sets none
  keeps every state hash.** The state that comes with the numbers (knowledge, alertness,
  stress, the settling of the aim, the cover) is kept only for a behaviour that uses them
  and is hashed under its own mark only while any does: `cargo xtask wasm-hash` shows the
  scenarios that set none bit-identical, and the new `ai-skill` pins a fight between a
  skilled and an unskilled team.
- **The numbers scale what is given, they do not replace it.** `skill` multiplies the
  reaction and spot times (at 0 twice as long), `precision` the aim error (at 0 four times
  as large), `courage` the stress of a near miss (at 0 all of it). The two numbers that were
  already there (`reaction_s`, `aim_error_mrad`) stay the ones a world gives.
- **Knowledge is a level per enemy, built from the perception that exists.** It rises by the
  range the light, mist and rain leave, the distance, the leaves, motion and a shot (the
  reveal after a shot still applies), and fades over `calm_s`. A behaviour reacts from a
  quarter and engages only once the enemy is spotted. A spot time of 0 knows at first sight,
  as before.
- **Alertness is derived every tick, never stored as a decision**: combat while it reacts or
  is stressed, aware while it searches, knows, is stressed or heard a shot, else safe, and
  never below the level the behaviour gives. The level maps from the state machine and does
  not drive it; what a level makes a behaviour do beyond it is open (`design/ai.md`).
- **A near miss is a round of someone else that passes within 3 m of the chest, once a
  round.** It stresses by its closeness and the courage, and makes the shooter known where it
  stands. The stress is derived again after the rounds of a tick, so a character an agent
  took over feels it too.
- **Cover is the simulation's own query, on a budget** (`query.cover`): candidates around
  every solid within the search radius and on two rings, protection as the share of the
  four threats known best whose line of sight is blocked by the terrain or a solid, the way
  there round at most two corners, a peek point; at most 64 candidates, 8 ways and 8 peeks.
  Vegetation was no cover (2026-11-28; since 2026-12-04 the leaves are cover where no wall
  is, see below). A behaviour with `cover_search_m` moves there, hides
  2 s, peeks 2.5 s and goes back down; from a stress of 0.6 it stays down. It keeps its cover
  while it remembers any enemy at all, changes it only for one 0.5 better or when a threat
  it came to know sees it, and two friends on one point have the higher id move (they
  swapped in step for ever otherwise). A close cover used to be dropped before the first
  peek because what it knew had faded below the quarter: found by a test, fixed the same
  day.
- **A wasmcheck scenario with an outcome.** `ai-skill` stops unless the skilled team knows
  more at tick 30, has chosen cover by then and hits first, so the hashes alone are not the
  only oracle.

### 2026-12-04: A game is exported as a bundle that is checked, then wrapped for a target

The roadmap's M11 gap of 2026-12-04 (a web export, an AppImage and a Windows build of a game
made with GameCraft, not only of the engine's own apps). Decisions:

- **One bundle, three wrappings.** `cargo xtask export --project <dir> --world <id> --target
  <web|linux|windows> --out <dir>` makes the same files every time: a marker that names the
  game (`game.gamecraft.json`, a new format `gamecraft_game` 1), the credits of its assets
  from `asset.credits`, and the game itself. The target only wraps them: a static folder for
  the Web, the engine's AppImage with the game in it for Linux, a zip for Windows. The same
  project gives the same bytes (sorted files, fixed times in the zip and the AppImage).
- **The window finds the game by the marker, not by an argument.** Started without a world,
  the window looks for the marker beside its program and one folder up (an AppImage's
  `usr/bin`), and in the browser beside the page. A player double-clicks; an agent's `cli`
  remains the command line. The engine has no new command: the export drives the release
  `gamecraft-cli` over `serve` (`project.open`, `asset.credits`, `project.export`), so the
  export cannot know a rule the engine does not.
  In the browser the page says so itself (2026-12-05): a web export puts `<meta
  name="gamecraft-game" content="game.gamecraft.json">` in the page's head, and the window asks
  for the marker only when the page names one. Until then the window's own page asked every
  time for a marker beside it, which a plain build does not have: the browser logged the 404 as
  a console error, and the `browser-smoke` job of the release gate of `v0.1.0-showcase.28`
  failed on it. A marker the page names and the server does not have is a broken bundle, told
  as an error naming the file.
- **Checked before and after.** The project is opened with the checks of `project.open`
  before anything is copied; a missing licence record or a failing pack is an error naming
  the file. The bundle is then written apart, opened again with the engine from inside it,
  and compared with the project: the packs, the world, the entity count, and the document
  byte for byte. A file the world uses that was not copied fails there, not at a player's.
- **Natively the packs are mirrored, not merged.** The project's packs are copied in load
  order, each in the folder it had relative to the others (their common ancestor is the
  bundle's `game/`), so a mod's `../skirmish/project` still resolves and the engine reads the
  bundle exactly as it reads the project. Only the files the world uses go: `pack.json`, the
  prefabs, the assets with their records, the world's layers and terrain edits, the HUD
  profiles and map sheets the manifest names, `ammo.json`, `controls.json`,
  `ui/inventory.json`; not the caches. A merge into one document would have lost the layering
  a mod depends on.
- **For the Web the world is one file.** The page in a browser cannot read a project folder
  as the host does, so a web export ships `project.export {with_assets: true}`: the world
  file with its models, their records and its ground beside it, which the page opens through
  its `?world=` reader (the bundled file is kept as the page's world URL). Its models are
  missing from every pack (`missing`), the export refuses: the page would draw stand-ins.
- **The game's name, version and icon are its root pack's.** `pack.json` has a new optional
  `icon` (a PNG under `assets/`); the name falls back to the project folder's name, the icon
  to the engine's. No second manifest: a game is a pack.
- **Windows is cross-built**, for `x86_64-pc-windows-gnu`, where the export runs; the error
  names the target and the linker when they are missing. The release workflow does not export
  the examples yet: the pool has no linker for Windows, and a Windows build per example waits
  for a runner that has one (roadmap, M11).

### 2026-12-04: State machines are data: the format, the evaluator and the locomotion graph in it

Decided by the orchestrator's brief of 2026-12-04 for M6's *Found by comparing with other
engines* (`feat/state-machines`, step 1); built by a worker. `design/state-machines.md` has the
whole.

- **A general format in L1.** A machine is named parameters (number or bool, with a default),
  states that name what they play (a clip, a fallback chain, a rate rule, loop or once, a last
  resort, a band) and transitions with conditions on the parameters, a least time, a crossfade
  and a priority (the file's order breaks ties); hysteresis is two transitions with different
  thresholds. It has no animation word in it beyond what a locomotion state needs, so a
  behaviour (step 2) is a document of the same shape. The format and the evaluator live in
  `gamecraft-world::statemachine`, not in a new crate: both the renderer and the simulation
  need the evaluator and neither may depend on the other, and L1 is the lowest layer with
  serde. Chosen over an animation graph in the renderer (which a behaviour could not share)
  and over a new crate (one more registration in the layers for a module's worth of code).
- **The evaluator is a pure step in f64:** the same machine, clips, values and `dt_s` give the
  same bits on every platform, natively and as wasm. The crossfade is as the renderer's was
  (four layers, shares that sum to one, a state at share one drops the rest exactly, a gait
  that follows a gait keeps the cycle's phase), so no picture moves; the hops of one step are
  bounded to eight and a cycle without conditions or a least time is reported, never spun on.
- **The built-in locomotion graph is a file in the engine**, `crates/gamecraft-project/src/
  locomotion.graph.json`, included in the binary with `include_str!` and parsed once. Chosen
  over a loose file under `assets/` (which a host would read from disk, in the browser
  fetch, and a pack could not replace byte for byte) and over a `const` JSON string broken
  over lines (which an author could not copy into a pack as it is). Its thresholds are the
  renderer's `f32` constants widened, written out, so a picture taken before is a picture
  taken after: `tests/locomotion_equiv.rs` replays 718 recorded steps against a fixture the
  old code path wrote before it was removed, to the bit, and the locomotion tests are
  unchanged. Only the idles end in the stance pose; a gait without a clip is never entered,
  as the code had it.
- **A pack layers graphs by id** as it layers prefabs, and a model names its graph in
  `asset.extras.gamecraft.locomotion_graph`. The host hands every graph of the open project to
  the pictures through `provide_asset` by its path in a pack, as a model's files are handed,
  rather than adding a method to `Pictures`: the graph is a file a model is read from, so a
  new version of it reads the model again by the rule every other file follows, and the
  window's hand-over needed no change of its own. A named graph that was not handed or is not
  valid plays the engine's own, said.
- **`optional` on a state** says the file may lack its clips without a word (the turns, the
  jump, the landing): the old code decided that by the kind of state, which a document cannot.
  A parameter no transition reads is not a warning: the host feeds some for its own use
  (`move_dir_deg` picks the directional variants).
- **What is exposed today:** `speed_mps`, `move_dir_deg`, `turn_rate_deg`, `upright`,
  `grounded`, `run`. Wounded and bleeding are the simulation's but not on the host's motion;
  a pack graph declares them and a host feeds them through `step_with`, until step 2 puts
  them on the motion. Nothing of a graph is in the world, the state hash or the journal.
- **`graph.state` answers from `Pictures`** (the command line's renderer); a window's own
  frames did not answer it at first, which needed the frame hook `view.screenshot` has.
  **Done 2026-12-05:** the frame hook (`gamecraft_automation::Frame`) says what the window's
  latest frame played for a character, and the control asks the window for it right before a
  line that runs the command, as it takes a frame for `view.screenshot`; one method
  (`LocomotionReport::to_json`) makes the JSON, so a picture and a frame cannot drift apart.
  The report is a snapshot of the frame before the line, not a pose per command: a window
  draws for itself, and `graph.state` never makes it draw. **A host in a window asks its frame
  first** (2026-12-05), over pictures it may also have: the frame is what the person saw, and
  a picture's renderer poses apart, so its answer could be of another frame; a frame that
  knows nothing is not answered over by the pictures. The window's test proves it with
  pictures that stayed behind while the window drew on.

### 2026-12-04: A behaviour's transitions are its graph: the engine's own, written to the bit, or a pack's the behaviour names

Decided by the orchestrator's brief of 2026-12-04 for M7, *State machines as data*, step 2
(`feat/state-machines-2`); built by a worker. `design/state-machines.md`, *A behaviour's
graph*, has the whole.

- **The graph chooses the doing; the simulation does it.** A state of a behaviour's graph
  names one of seven doings in `clip` (`idle`, `patrol`, `guard`, `alert`, `engage`, `search`,
  `return`) and the code of `behaviour.rs` does it, as it always did. The cover, a team's file
  and overwatch and the stance of a tag stay in the code: a graph has no notion of a cover
  query, a formation or a stance, and the roadmap item asks for the transitions, not for a
  rewrite of the actions. Chosen over leaving the transitions in code (a pack could change
  nothing) and over moving the actions in (no format carries them).
- **Parity outranks purity.** The built-in graph decides exactly as the code did: all 888
  hashes of the wasmcheck scenarios are unchanged, natively and as wasm. So the code's own
  clocks (what is left of an alert's wait and of a search) are fed as numbers a tick less and
  compared with 0, where an accumulator of its own in the evaluator was not bit-identical (24
  of 639 984 decisions differed in a trial); the search has the least time `"tick"`, so it is
  never given up on the tick it begins; and `follows` and `overwatch` are fed as flags that
  the code acts on after the choice.
- **What is hashed.** The brain's state with its data is kept and hashed as it always was, so
  every world on the engine's own graph hashes as it did. A behaviour on a pack's graph has
  its run (the instance and what it was fed) hashed under `HASH_MARK_GRAPHS`; a pack's copy of
  the engine's own graph, to the bit and under its name, is the engine's own. Chosen over
  hashing every run (every hash would change) and over hashing none (a replay on a pack's
  graph would not say where it was).
- **`"tick"` joins the least times** of the format in L1 (with seconds and `"clip"`): one step,
  however long the clip, which a host whose states do not crossfade needs.
- **The file lives in `gamecraft-sim`**, `behaviour.graph.json` beside `behaviour.rs`, not in
  `gamecraft-project` beside the locomotion graph: the simulation is its only reader and may
  not depend upwards; a pack replaces it with `graphs/behaviour.json` as for `locomotion`,
  and `graph.get {id: "behaviour"}` gives it to copy. Parsed once; a machine without
  transitions stands in for a broken file, which a test keeps from being.
- **Refused, not blocked.** A behaviour that names a graph that is not there, or that a
  behaviour cannot decide with, runs the engine's own, and that is said once: in the
  simulation's problems, in `ai.inspect` (`graph.refused`) and in `graph.state`. `sim.start`
  is not refused for it: a running world takes every command (rule 6), and a change a game
  master makes during play could not be refused after the fact either. What is a warning of
  `graph.check` is a refusal for a behaviour's graph (a state nothing reaches, a cycle without
  conditions: a character would be stuck, or spin).
- **`graph.state` has two sources:** the host's pictures for a locomotion, and with
  `graph: "behaviour"` the simulation, headless, through `ai.inspect`. `graph.list` lists the
  engine's own `behaviour` too and says with `behaviour` whether a behaviour may name a graph;
  the count assertions of its tests changed on purpose.

### 2026-12-04: Off-mesh links are a kind per edge, found at ledges or declared as a `nav_link`; the simulation carries the climb

A character reached a surface only by walking. It now jumps down a ledge, climbs a ladder and
vaults a fence on its way over the mesh (`design/navigation.md`, *Off-mesh links*). Decisions:

- **A link is a directed edge with a kind: `drop`, `ladder` or `vault`.** A jump down is found
  by the raster at every ledge of more than `max_climb_m` and at most the agent's `max_drop_m`
  (a sixth number of the agent, 2 m by default, 0.01 to 10). A ladder and a vault are data: a
  `nav_link` component (kind, two world points at most 64 m apart, `both_ways`, default
  true), like a `cable`. `kind: "drop"` is refused: the mesh finds jumps itself, so a
  declared one could disagree with the geometry.
- **Links are placed per tile, for every agent; `can` is decided by the search.** The tile of
  a link's start places it (both ends snapped to the ground within 1 m, the end within 1 m of
  its height) and a link that cannot be placed is kept as *rejected* with its reason, listed
  by `nav.links`: a bad link never stops a plan. An agent crosses a kind only when its `can`
  names it (`character.can`, default `["drop"]`), so two agents that differ only in `can`
  share their tiles. A link across a tile border is placed by the tile of its start and lands
  in the tile of its end, snapped the same way on the way.
- **The cost is the length times a factor per kind**, in metres of walking: a jump down 2, a
  ladder 3, a vault 2. So a ledge is taken when walking round costs more, a ladder when
  nothing else goes up, and a character that cannot cross takes the long way or has no way.
- **A link is a portal of no width in the search**; the funnel runs per stretch of walking
  between two links, and both points of a link are corners of the path, one after the other
  (`nav.path`'s `links` names the first).
- **The walk carries the kind and the landing per corner; the behaviour crosses.** A drop is
  walked off (the fall is the simulation's), a vault holds `vault` (the vault mechanic takes
  it), and a ladder is the smallest climb: the body moves along the link at 1 m/s and waits
  0.5 s at the top (`gamecraft_sim::climb`), hashed only while somebody is on a ladder. A
  link not crossed in 3 s (a ladder: its length plus 2.5 s) blocks the stretch with the
  reason and the `path: "straight"` hint; the behaviour re-plans as for a blocked way.
- **Patrols give way too.** Any character that walks the mesh (a patrol or one that steers)
  avoids; a character crossing a link is committed to it and does not; a player's character
  is never moved by avoidance but is avoided. Every hash is unchanged except where patrols
  walk near each other, and the tiles' (their bytes are `GCNAV02`, with the links).
- **A wasmcheck scenario, `steer-offmesh`**, pins the paths, the links listed and a patrol
  over a ledge and up a ladder, natively and in the browser.

### 2026-12-04: The leaves are cover where no wall is, and a patrol follows its alertness

The roadmap item *AI vegetation* (M7). Decisions (`design/ai.md`, *Concealment* and *A patrol
and its alertness*; `design/ballistics.md`, *Cover in vegetation*):

- **Concealment is a second kind of cover, scored below protection.** The cover query takes
  the place in a plant whose crown covers a standing chest, and the point behind it away from
  the first threat, as candidates. Their concealment is the mean over the threats of `1 -
  visibility` of the better of the lines to the eyes and to the chest, as a character's sight
  counts the leaves. A candidate scores `2 * (protection + concealment_weight * concealment)`
  with a default weight of 0.5: a wall that hides is worth twice a bush that hides fully, so
  a behaviour in a bush takes any protecting cover in reach and never leaves a wall for one.
  Only without any protecting cover in reach does it take one that conceals, 0.5 at least.
  This replaces the decision of 2026-11-28 that vegetation is no cover: a trunk still hides
  nobody; the leaves do.
- **Hidden in the leaves, it behaves as one who is hidden does.** It does not step out to
  peek, it holds its fire beyond `concealment_fire_range_m` (20 m) until the enemy is that
  close or engages it (a shot reveals its shooter for two seconds), and neither a shot it
  hears nor an enemy it still knows but cannot see draws it out of the bush. Once what it
  knew faded over `calm_s` it searches where it last saw the enemy, as anyone does. A test
  found the first version too eager: a guard that glimpsed an enemy for three ticks, turned
  to run for the bush and lost it from view went to look at once, because what it knew of it
  had faded below the quarter while it ran. It now stays while it knows the enemy at all.
- **A patrol with the numbers follows its alertness**, the hook the alertness was left with
  on 2026-12-04 (above). Calm, it walks its route. Wary (`wary_at`, aware by default: it
  heard a shot, knows an enemy it cannot see, or is stressed), it walks at `wary_pace`, stands
  `wary_pause_s` at each corner of its route, once, and looks towards the enemy it knows best
  or the last shot it heard, which it remembers for `wary_s`; where before a heard shot made
  it search the muzzle at once. Alert (`alert_at`, combat by default: it saw an enemy, or is
  put in combat), it leaves its route to search where it last knew that enemy or heard that
  shot, for `search_s` from leaving, and returns to the corner it was walking to; once per
  place, so a patrol that keeps hearing shots is not sent to the same spot for ever. Since
  state machines step 2 the graph chooses the state; this rule and the leaves' follow that
  choice for a behaviour with the numbers (`behaviour.rs`, `Mind::kept_or_left`) and put the
  machine back in the state of what the brain does.
- **A patrol without the numbers is not touched**, and neither is any other mode. The seven
  numbers are optional fields of `behaviour` with defaults that keep every hash: what a patrol
    remembers is simulation state, hashed under `patrol::HASH_MARK_PATROL` only while some
  patrol remembers something. One hash moves in `ai-skill`: the label that hashes the cover
  `ai.inspect` reports gained the field `concealment`. The tick hashes of `ai-teams` move from
  its first contact on (tick 750 of 1500): its two leaders are patrols with the numbers, and
  from there each remembers the place it left its route to search, which is hashed. Their
  states and moves are those of before (the search is the one every behaviour made), and so
  are the ticks of contact, of the first hits and who leads: the labels at the end are
  unchanged.
- **A wasmcheck scenario with an outcome, `ai-vegetation`**: a patrol that hears a shot is
  wary and has not left its route, a guard without hard cover is in the bush and the enemy
  that would have spotted it in the open has not; it stops unless both hold.

### 2026-12-06: A picture test file is split by subject before it outweighs a shard, and the weight of a split is its parent's time by its share of the pictures

The gate runs the picture tests in twelve shards, and three test files of `gamecraft-render`
each filled a shard on their own: `skinned` (5791 s on a hosted runner), `pose_gear` (2838 s)
and `first_person_arms` (2709 s), against a mean of 1950 s. They are split by subject into
eleven files, ten of them in the GPU list and `skinned_parse` (the reader's numbers, no
picture) in the CPU list: tests and helpers moved unchanged, the helpers the files shared into
`tests/common/skinned.rs`, `soldier.rs` and `first_person.rs`, and every picture is
byte-identical before and after. A unit test of `xtask` now refuses a GPU binary over 1500 s
(25 minutes) unless it is named with why. One is: `skinned_clips` (5001 s), whose single test
advances the renderer's clock by rendering, a picture a frame.

- **Why that is not faster as well:** the floor of the GPU phase is that one test now (about
  84 minutes, from 97). It renders 366 pictures at 320x240 and four stills to reach five
  moments of clip time. Making it cheap is a renderer question (a clock that advances without
  a picture, or a picture a few pixels wide to advance it), left open.
- **The weight of a split** is the parent's measured seconds by the share of its pictures (a
  1280x720 picture is 17.8 s on a hosted runner and a small one 13.5 s: the three parents'
  times fit those two, with nothing over for the renderers their tests build). A development
  machine's own times were not used: it ran the same binary in 209 s and in 498 s within ten
  minutes (other work on its cores), and on it a fresh renderer costs about thirty pictures,
  which a hosted runner does not show. The first gate replaces the ten weights with what it
  measures.
- **Twelve shards stay.** More shorten nothing while `skinned_clips` fills one alone, and
  twenty hosted jobs are the free plan's: five gate jobs, twelve shards, `build` and
  `export-games`.

### 2026-12-06: A view's field of view scales every distance of detail, and the eyepiece of a lens belongs to the view that looks through it

Found through a magnified lens: a character 300 m away, seen through a 4x sight, was drawn at
78 % of its height, because its worn items were culled by a draw distance in metres (a pair of
trousers at 271 m, a head wrap at 161 m), as if the eye looked at them from 300 m, while the
lens showed them four times as large. Built on `fix/lens-lod`.

- **The distances are the reference view's, and a view's field scales them.** On 2026-11-25
  (*Models change level per ground cell...*) the rule was made a screen-size rule at a
  reference view of 1080 pixels and 60 degrees, and distances that follow the picture's size
  and field were set aside, because the renderer took one distance per level per item. What
  VisionCraft selects by is now a multiple of them, set per frame and per picture without a
  rebuild of the scene (`Renderer::set_view_distance`), so the field of the view counts
  (`gamecraft-render/src/culling.rs`, `field_scale`): the tangent of half the reference field
  over the tangent of half the view's. A model covers as many pixels of the picture's height
  at `d` metres in the view as at `d / scale` in the reference view, and changes level and
  stops drawing there.
- **What that comes to.** The reference view itself, a third-person camera, keeps every
  distance: 1.0. A first-person view (70 degrees) 0.82: a model is a fifth shorter there than
  in the reference view, and its switches are a fifth nearer. A 4x lens over the aimed eye
  (61.6 degrees narrowed to 16.95) exactly 4.0, as its magnification is defined, so what a
  lens shows at 300 m is what the eye shows at 75 m; a lens that declares its true field
  scales by what that field comes to. A framing camera (40 degrees) 1.59. The size of the
  picture in pixels still does not count: an agent's numbers do not change with the size of
  its pictures, as before. A plan or an elevation (orthographic) keeps the reference view's
  distances.
- **Everywhere a distance chooses.** VisionCraft's rigid items (the view distance), the
  skinned bodies' levels, the far levels of cells (their take-over, and the cascades they cast
  into), and the counts of `stats.models` and `count_models`, which follow the rule on the CPU,
  all have the field multiplied in beside the quality's share. The cap stays: an item is still
  culled beyond its own draw distance, at `d / scale` metres; only the lens's reach moved.
- **Clamped** to what VisionCraft takes for a view distance, 0.05 to 20: the narrowest field a
  camera takes (5 degrees, 13.2) and the widest (150 degrees, 0.15) are inside it.
- **Not scaled:** the distances of plants, which VisionCraft keeps by their own rule; the
  shadow distance, which follows what the camera looks at; the terrain's detail.
- **Why not scale by the lens alone:** the same picture is had from a camera of a narrow field
  (`camera.fov_y_deg`, a `camera` component, a photo), and the field is the one number every
  view has. The magnification of a lens is over the aimed eye's field, so the pair "a lens at
  300 m, the aimed eye at 75 m" is the lens's own definition.
- **The eyepiece belongs to the view.** `WorldRenderer::place_held` clears the lens frame of
  the view before it places anything. Before, the frame stayed on the renderer until a
  view looked through a lens again, so a third-person picture after a look through a scope
  had the scope's black disc over it, in a still and in the window alike.
### 2026-12-06: The sounds of a project are layered as its models are, an ambience layer sounds as its place says, and an export's folder is a pack

Roadmap M8 (`design/sound.md`, *The samples a pack gives*, *Ambience*; `design/projects.md`,
*Layering*; `design/formats.md`, *A bundled game*). Decisions:

- **A pack's sound files resolve through the layered asset catalog**, as its models and
  textures do (`gamecraft_project::SoundCatalog`, `pack_layer`). The `sounds` of the packs
  are layered in load order: a sound event, an ambience layer, a blast and a crack calibre
  are overridden by id, whole, as a prefab is; the step and the impact by being named; a
  file's gain by its path; what a later pack does not name stays. Every file they name is
  read from the pack that has it last in load order. A pack's reference must resolve in its
  own `assets/` or in a pack it depends on (earlier in load order); one that is in none is an
  error of the open naming the file, the field that names it, the pack and the packs
  searched. Every field that names a file that plays is covered: the blast bands, the crack
  samples, the step, the impact, the layers of the events and the ambience.
- **The layered whole is held to what one pack may name** (32 ambience layers, 128 events,
  64 blasts and 64 crack calibres), with an error of the open. Why: a host's bank holds the
  layered whole as a window's bank holds one pack's, and the manifest an export writes (below)
  must parse again as one pack's.
- **An ambience layer may sound as its place says**: `by_environment` maps the tag of an
  audio zone's environment to a `volume_db` and a `lowpass_hz`, which stand in for the layer's
  own volume and for the file as it is; the tags are those of the layer's `environment`, at
  most 16, each name and each range checked where the manifest is. `audio.ambience.state`
  gives each layer's `volume_db` and `lowpass_hz` as they sound now, and they move with the
  share over the layer's `fade_s` when the listener crosses into the place: the volume
  straight in decibels, the cutoff in octaves. The window follows them as it follows the
  share: a music voice takes a low-pass (natively the filter is retuned keeping what it
  holds, so a crossfade sweeps; in Web Audio a biquad node per voice). This is the smallest
  honest form: the weather already has its share, and a place is where the listener's ears
  are muffled. Out: more than one filter, a place per weather, a place per bus.
- **An export's folder with sounds is a pack.** `project.export {with_assets: true}` carries
  the sound files of every pack with their licence records and the files of the world's music
  tracks, and when the packs name any sound it writes the layered sounds as `pack.json`
  beside the world file (the pack `export`, without worlds). `file.open` finds that manifest
  above the file, as a world file inside a pack finds its pack, so the exported file plays
  its sounds again; the marker of a web export names it (`sounds`), and the page reads the
  world's sounds from it as from a pack; `cargo xtask export` compares the sounds the
  exported file finds with the project's. Without the flag the files are named still
  (`needs`, and `sounds.files`) and no manifest is written (`sounds.manifest` is null). Why:
  the page fetches by URL and a chain of packs is not there to walk, and a manifest under
  `assets/` would be an asset through the licence gate, which it is not.

Why: a scenario pack that depends on a map pack had to copy every ambience file to sound at
all, while its models and textures already came through the catalog; whatever the engine
knows an agent can ask for (rule 4): the place's figures are in the state, and `project.info`
and `file.open` say what the sounds hold; the world document stays the source of truth
(rule 2): the layered sounds are derived from the manifests and thrown away with them. No
state hash moves: ambience was never simulation state (2026-12-04).

### 2026-12-06: One root for a save: a project's `saves/<world>/`, else the user's data; an exported game never writes its bundle

Found by the roadmap item *One root for a save's relative path* (2026-12-06). A relative
`path` of `sim.save` and `sim.load` was inside the automation's write root
(`--automation-write-root`), which a window does not have; the window's quick save (F5) kept
its own file in the user's configuration folder, under a key of its own
(`<config>/gamecraft/saves/<key>.json`). One game had two roots for the same thing: an agent
over the window's socket could neither find the person's quick save nor write one, and a
journal written beside a save (`gamecraft-cli serve`) did not lie beside it any more once a
project was open.

- **The rule, in order** (`design/save.md`, *The save root*; `gamecraft-automation/src/saves.rs`).
  A project that is open: its own folder, `saves/<world>/`, made when something is written
  there, with a `.gitignore` in `saves/` (saves of play are the player's, never a pack's
  files). Otherwise a world file or a document without a source: `gamecraft/saves/worlds/<key>/`
  under the user's data folder (`XDG_DATA_HOME`, else `$HOME/.local/share`; `%LOCALAPPDATA%` on
  Windows), `<key>` being 16 hex digits of FNV-1a over the file's path, or the document's name
  and seed. A host may name the root (`Host::set_save_root`) or the data folder
  (`Host::set_data_dir`).
- **Decided by what an exported game can write:** nothing of its bundle. An AppImage is mounted
  read-only and at another path at every start, so neither can the bundle hold saves nor can
  its path say which game it is. The window of a bundle names its root itself:
  `gamecraft/saves/games/<pack id>/<world>/` for one that opens a project,
  `gamecraft/saves/games/<key of the game's name>/<file>/` for one that opens a world file.
  A project under development does keep its saves in the project: its folder is written anyway,
  and the developer finds a play's checkpoints beside the game.
- **One list, merged with saves by slot** (2026-12-06, *A menu is a list of blocks that
  scroll*, above). A slot is `<slot>.json` of the save root and a relative `path` names a file
  of the same folder: the two doors lead to the same file, and a save by path with a plain
  name is a slot from then on. `sim.saves {}` answers `{root, saves: [{slot, tick, time_s,
  hash, saved_at}]}`: the root and the slots that hold a save, the latest written first, as
  a menu lists them. The refusals hold for both doors: `..`, another extension than `.json`
  for a path, a name that is no slot's, and a link that leads out of the root.
- **Absolute paths stay** where they were: inside the write root (`sim.save`) or the read root
  (`sim.load`), refused where there is none. A relative path needs no root: the window, which
  writes nothing of the project, saves a checkpoint of the running game as its F5 does.
  `..` anywhere in a path, another extension than `.json` and a link out of the root are
  refused, naming `path`.
- **The window's F5 and F9 go through the same commands** (`sim.save {slot: "quick"}`,
  `sim.saves`, `sim.load {slot: "quick"}`, and by path `quick.json`): one code path writes the
  file, and an agent finds the person's quick save. In the browser the page keeps its saves in
  local storage, as before: it has no files. The command line's own file arguments (`--file`,
  `--from`, a journal's path) stay relative to the folder it runs in.

## Open

### An exported game's languages (closed 2026-12-11)

A page of Hearthward's exported bundle showed the key `hearthward.msg_welcome` where a window
of the project shows the sentence: a web export is one world file and carried no language
(`locale.list` of the bundle's world file counted 166 keys a language, the project's 187).
The proposal was (a), the texts in the world file. **Closed 2026-12-11** (*An exported game
carries its languages beside its world file*, above): (b), as the fonts and the sounds are
carried, since nothing of a language is in the world document.

### Brakes and tyres: the default brake locks the rear wheels

Since vehicle dynamics step 2 (2026-12-04) the default `brake_force_n` of 10 kN over four wheels
is more than the rear tyres' peak under braking's nose dive: full brake locks the rear and the
car stops a third longer than `v^2 m / (2 F)`. The engine's and the brake's defaults were sized
for the library's grip. **Proposed:** size and proportion the brake with the engine when the
drivetrain of step 3 gives a brake a torque and a balance (`design/vehicle-dynamics.md`), until
then the oracles say what the defaults do. The developer decides whether the default car is
meant to lock its rear under full brake. **Decided 2026-12-06 by the orchestrator: not meant
to.** A vehicle takes a `brakes` block since that date, a torque per wheel with the front's
share: 900 N·m and 0.65 by default, and the car with it brakes with every wheel rolling, in
gear or out. The force model's 10 kN is left as it is for the worlds that have it, so that
they keep their hash; a pack moves its cars to the block (*The drivetrain is two blocks*,
below).

### Vehicle damage: fire, spall, overpressure, a zone's partial damage (open since 2026-12-08)

A vehicle takes hits by zone since 2026-12-08 (`design/physics.md`, *Vehicle damage*): a
round goes through what its card lets at its speed, a flat tyre pulls, a dead engine coasts, a
tank leaks, and `vehicle.repair` mends. **Proposed, for the developer:** a tank at no health
burns as an event a pack decides on (a trigger has `vehicle_disabled` today); nothing behind the
armour (spall, overpressure) and no shaped charge; a zone's health is one number, so an engine
does not lose torque gradually and a tyre does not leak slowly; a round's turn in armour is a
seeded cone, not a function of the obliquity; a vehicle without a dynamic body (a prop) keeps a
chassis that stops rounds. Each is a rule of its own when a pack needs it.

### Physics: own or an existing library (blocks M4)

Writing rigid-body physics is a large work of its own; a pure-Rust library with a deterministic
mode exists and builds for wasm. Using one means a dependency at the heart of the simulation and
proving that its determinism holds across targets. The character movement of M0 is GameCraft's
own and does not depend on this.

**Decided 2026-11-28 by the owner: Rapier, `rapier3d-f64` 0.36.1**, pinned exactly, with
`enhanced-determinism`, behind one module of `gamecraft-sim`; orientation in the document as
three angles in degrees; a kept world drops its velocities; M4 starts after the open merges of
the showcase. The proposal (`design/physics.md`): wrap Rapier behind one
module of `gamecraft-sim`, with its `enhanced-determinism` feature and the version pinned. The
spike in `spikes/physics/` steps 200 boxes onto a trimesh ground for 600 ticks and hashes every
body's bits every 60: Rapier and Box3D's Rust port give the same bits natively (x86_64) and as
wasm32 in Node at every checkpoint, and Rapier without the feature parts within the first
second. Box3D's Rust port stays the alternative to weigh again if Rapier falls short.

### Scripting: how game rules are written (blocks M5)

Candidates: rules as data only (triggers and actions that are commands); WebAssembly modules
with a narrow host interface (sandboxed, deterministic, any source language, runs in the browser
too); an embedded scripting language. An agent writes any of them; what matters is sandboxing,
determinism, hot reload and what a mod may do.

**Decided 2026-11-29 by the orchestrator for the developer** (above, *Scripting: Rhai behind a
facade*): the embedded language Rhai behind a facade of GameCraft's own functions, a script as
a rule that answers events with commands, no compiled code in a pack in M5, and a mod as
untrusted code behind a work limit. Step 1, expressions in triggers, is built; the entry above
stays here until M5 is done.

### Networking model (blocked M9; closed 2026-12-09)

Closed 2026-12-09 (*The network model*, above): an authoritative server that replicates the
state relevant to each client, clients that predict what they play, one link of datagrams
with WebSocket first, a join that costs the document and the neighbourhood, a neutral input
for an absent player and `127.0.0.1` as the bind address. The proposal of 2026-12-05 (an
input-authoritative journal every client simulates, with rollback) was not taken; what of it
is kept is listed in `design/networking.md`.

### A game's own assets, and attachment points (blocks the first game outside this repository)

The engine repository holds only the small example packs that test it (rule 16), under CC0 or
CC-BY (rule 15). A real game lives in a repository of its own, with its own art. Open:

- ~~The loader refuses every asset that is not CC0 or CC-BY, in *every* pack.~~ Closed
  2026-12-04 (*A game's own assets may carry any licence*, above).
- Equipment made of parts (a scope on a rail, a part swapped for another) needs attachment
  points kept from a model's nodes and a slot mechanism in the engine (M5); today the glTF
  reader merges the nodes away.
- **Closed 2026-11-29: the names of a character's joints.** A pack's characters, gear and
  clips use the canonical humanoid skeleton's names, or declare a name map in the model file
  (*One canonical humanoid skeleton*, above; `design/skeleton.md`). The licence and streaming
  parts of this decision stay open.
- Terrains of several kilometres a side need streaming of terrain, vegetation and entities; no
  milestone plans it yet.

### Toolchain pin

VisionCraft follows stable Rust without a pin; 3DCraft pins a version. A pin keeps new clippy
lints from breaking CI at random; no pin keeps the setup simple.

### A shared automation crate

The command spec, the JSON-lines protocol and the MCP server exist three times now (3DCraft,
VisionCraft, GameCraft), ported each time. One shared crate would end that, at the price of a
dependency between the projects.

### A carried weapon's frame follows the stance (open since 2026-12-03; decided 2026-12-08)

~~The simulation stands a character's carried weapon on the entity's frame whatever the stance
(`gamecraft_sim::parts::weapon_of`: the entity's own frame, or the attachment's place on it),
and so throws its cases and drops its magazines from where a body that stands tall carries
it. A picture of a crouched or lying body draws the weapon lower, on its rig and (in the first
person) on the eye: for a character with its eyes at 1.65 m and the weapon on a chest socket
1.5 m up, 0.6 to 1.0 m lower crouched and 1.25 m lying. So those parts leave from the air above
the drawn weapon, in the third person too, and the first person hands nothing over there
(2026-12-03, `HANDOVER_MAX_M`).~~ Decided 2026-12-08 by the orchestrator, the last entry under
*Taken*: the simulation's weapon frame takes the posture, the first person hands a crouched or
lying body's parts over as a standing body's, and a run with loose parts fired from such a body
ends on another hash than before, on purpose.

### 2026-12-05: Fonts committed here stay CC0 or CC-BY

The developer decided that the rule for assets (AGENTS.md rule 15) holds for fonts too: no
exception for the SIL Open Font Licence in this repository. A pack may name a font of its own
for its interface; a pack outside this repository records whatever licence its font has. Why: one
rule for every committed asset, and the licence records stay simple.

### 2026-12-05: A pack names two fonts by id, the body's and the titles'; a font is checked whole before egui reads it

Roadmap M10, *pack fonts* (`design/ui.md`, *Fonts*). The developer's decision above left how a
pack names its fonts to the build. Decisions:

- **`fonts: {body, title?}` in `pack.json`, by id.** An id is the name of the file under
  `assets/fonts/` without its extension, as a menu's id is the name of its file: the same rule
  as the rest of a pack, and a sentence can name a font (`aileron-regular`) without a path. The
  last pack in load order that names fonts gives them all, as the inventory layout does: a mod
  replaces the game's look whole, it does not mix two typefaces.
- **Two places, no more: the body's font and the titles'.** The body's writes every word of the
  body (HUD lines, menu rows and headings, the inventory's texts), the titles' writes a screen's
  title; without a second font the body's does both. Chosen over the engine's one font for
  everything (a title set apart by its weight is what every free family offers as two files)
  and over a font per widget or a style sheet (the HUD profile and the menu files hold content
  and layout, not typography; a third place comes when a screen needs one). One family in two
  weights is what a free foundry publishes as a matter of course.
- **A font is checked whole, purely, before the renderer sees it** (`gamecraft_project::fonts::
  check`: the SFNT structure, the tables every font has, a Unicode character map, 4 MiB at
  most). epaint panics on a font it cannot parse, and the engine never crashes on a file
  (AGENTS.md, *Never crash*): so what reaches epaint was read first by a reader that refuses
  with a sentence naming the pack and the file. The renderer tries the file on a context of its
  own as a last guard. Chosen over letting epaint's panic be caught by the last-resort guard.
- **The pack's font goes in front of egui's, never in place of them.** A character the pack's
  font lacks is drawn by egui's own per glyph: a pack localised in a language its font does not
  cover keeps working, and each lacking character is told once (a box, when no font has it, is
  told as the box it is). Chosen over tofu for a missing glyph and over a chain of pack fonts.
- **The Skyllop example uses Aileron** by Sora Sagano (dotcolon.net; CC0 1.0 Universal, as its
  README and the fontain.org distribution state, and "No Rights Reserved" in the file's own
  name table): regular for the body, bold for the titles, 38 KB each, Latin-1 and the
  punctuation of the screens covered. The example records author, source URL and licence as
  every asset does.

### 2026-12-05: A release is made faster without being made less strict

The developer chose three changes to the release workflow: the release binaries and the
exported games are built beside the gate (nothing is published before the gate passed), the
GPU picture shards are balanced by measured times and raised in number, and a push to a branch
cancels the ci run of the push before it (never a release's gate). Not chosen: skipping the
gate when main already passed the same commit (a release is checked from a clean checkout), and
a runner with a real GPU in the workflow. Why: a release took about three hours, most of it
waiting on two slow shards and on jobs that could run side by side.

### 2026-12-05: Every reader is on the one format framework; a typed reader refuses by version first

M11's open item, "a version key for the other readers". The audit of every file the engine
opens (`design/formats.md`, the table) found five readers already on the framework and absent
from the table (HUD profiles, inventory layouts, map notes, the bundled-game marker, beside the
three documents), five with a check of their own (layer files, terrain edits, the bake record,
the journal, controls) and five without a key (prefab files, licence records, `ammo.json`, a
sheet's vector file, a model's joint map). Localisation is not on the integration branch of the
day, so there is no locale file; graphs and music are fields of `world.json`.

- **All of them are on `gamecraft_world::format::Format`.** A file without the key is version 1,
  a newer one is refused with the framework's sentence, and the writers write the current
  version. No state hash moved: the key of a prefab file is the file's, written by a wrapper
  around the prefab and never by `Prefab`, which the hashed world document holds.
- **A typed reader refuses by its version first.** A layer file, the journal and the ammunition
  catalog are read typed and in one pass, which each needs (serde's line and column in a layer
  file's refusals, a round's `meta` as its own text, a million journal entries), so they are not
  parsed as a value first. A file the typed reader cannot read is looked at for its version
  before anything else: when that is what is wrong with it (newer, or not a version), the
  framework's sentence is the error and nothing else of the file is reported; when the file is
  older, it goes through the value path and the steps; else the reader's own sentence, as it
  always was. A well-formed file pays nothing.
- **An explicit `null` is not an absent key** (`gamecraft_world::format::present`): a typed
  reader's probe reads it as a value, which the framework refuses as not a version. The world
  document's own probe still reads it as an absent key; it is left as it was, to keep this
  change out of the hashed document's reader. Open.
- **The bake record keeps its two formats and gains the step it never had.** Format 1 held the
  layers and the terrain edits; format 2 adds the `prefabs` the bake makes. A record of format 1
  cannot say which prefabs the bake made, and no step can put it in: the step changes no key and
  only refuses a record of format 1 that has `prefabs`. The reader keeps what the format does
  not say (such a record has no prefabs, and the next bake takes every prefab its script makes
  again as the last bake's), and since format 2 must say which prefabs the bake made, a
  first-format record is written as one again. It is the one writer that does not write the
  current version: format 2 cannot say "not tracked" except by a text the engine of the day
  before refuses.
- **A joint map's key sits beside its entries.** The file is a bare object of names, and a file
  without the key is version 1. An engine of before this change reads the key as an entry, says
  so in its problems and leaves it out.
- **A prefab file gets version 1 with no step**: no prefab layout change was pending, so there
  is nothing to bring up.
- **Readers without a writer** (`ammo.json`, a vector file, a joint map: the engine never writes
  them, a pack brings them) have no round trip; they know the key so that the day their layout
  changes the version moves and a step is written, as for any other file.
- **The two readers the localisation work added to the integration branch the day before**
  (a pack's language file, `LANG_FORMAT`; the player's settings, `SETTINGS_FORMAT`) were written
  on the framework from the start. Their rows of the design table still said "required; own
  check", as the form of 2026-11-29 did; they say now what the code does, and tests say it too
  (green from the start, since nothing moved).
- **The unknown-key hint is not added** to the refusals of the journal, a layer file and a
  controls file in this change (rule 5 of `design/formats.md`): their sentences stay as they
  are. Open.

### 2026-12-06: The Windows export is built on a Windows runner, and a release needs it

The roadmap's M11 item "a Windows build on a runner with its linker". Until now the Windows
zip of a game was cross-built on Linux for `x86_64-pc-windows-gnu`, with a mingw step of the
release workflow that was allowed to fail: a release without its Windows zips was still a
release, and the zips were never made on a Windows system. Decisions:

- **A sixth job of the release, `build-windows`, on a Windows runner.** It builds
  `gamecraft-cli` and the window for the runner's own toolchain (`x86_64-pc-windows-msvc`: the
  linker of Visual Studio's build tools, and `rc.exe` of the Windows SDK for the build script
  of a dependency), and zips every game of the list around that window with
  `cargo xtask export --target windows`. `export-games` takes the zips in before `SHA256SUMS`
  is written and `publish` needs it: a release ships the Windows zip of every game that lists
  the target, or is not published. The mingw cross-build is gone from the workflow; the export
  keeps it for a machine that is not Windows. Not chosen: a mingw cross-build on Linux made
  strict (the zips would still never have run on the system they are for), and a Windows job
  allowed to fail (a release would still be half a release).
- **The export names the toolchain of its machine.** On Windows the window of a Windows export
  is the host's own build, beside the CLI; elsewhere it is the cross-build's, under
  `target/x86_64-pc-windows-gnu/`. The program of a build is `gamecraft-cli.exe` there.
- **`ci.yml` checks the programs for Windows on every run** (`check-windows`): a `cargo check`
  for `x86_64-pc-windows-msvc` of `gamecraft-cli`, the window and xtask, with the window's
  sound, linked to nothing. A change that breaks Windows is seen before a release builds it.
- **Paths the file system of Windows refuses are fixed in the crates.** `canonicalize` answers
  on Windows with a verbatim path (`\\?\D:\...`), and the file system refuses `..` behind
  that prefix. A pack's folder is such an answer, so a mod's `../skirmish/project` could not be
  looked up: the folder of a dependency is now resolved by its components before the file
  system sees it (`read_packs` in the automation, the same walk of xtask's export). An `--out`
  is compared with the project as the file system spells both, not by their spelling.

Why: the build hosts have no linker for Windows, and a cross-build on mingw was never tried
on the system it is for; GitHub's Windows runner has the toolchain, and the export is one
command that runs there as on Linux. The job is complete but untested: no release has run it.

### 2026-12-06: The work of a tick is reported by `sim.state`, the budget is a gate on counts, and a world's bodies, joints and vehicles are capped

Step 9 of M4 (`design/physics.md`, *Performance and limits*), with the documents of step 10.

- **The counts of a tick go into `sim.state`, as `work`; there is no `sim.stats` command.**
  `sim.state` is what an agent reads after a step to see the tick and the hash, and "what did
  this tick do" belongs to that answer: a second command would describe a later tick, or need
  the same snapshot kept. Rule 1 holds as ever (`sim.state` is the command; its spec names the
  fields) and rule 4 too (nothing of it is only on a screen). `work` is `{solid_tests,
  character_tests, physics: {awake_bodies, sleeping_bodies, contact_pairs, touching_pairs,
  joints, wheel_casts}}`: the two counters `Sim` kept all along, per tick, and the physics'
  counts taken from the library's own islands and narrow phase after the step. They are
  ordered by nothing, so they are the same on every run of the same ticks, natively and in
  wasm, and they are in no hash: they describe the work, not the state. No pinned hash moved.
- **The step's time is not in `sim.state`.** Nothing below L4 reads a clock, and a time would
  be the one number of that answer that differs between two runs of the same ticks. The plan's
  "the physics step's time next to the rest of the tick" is read where a clock is allowed: the
  ignored release test steps the same boxes in the library alone next to the simulation (2 ms
  against 4 to 8 ms a tick), and `cargo xtask wasm-hash --time` prints each scenario's time on
  both sides. The profile behind the table was taken with temporary timers, which are not in
  the tree.
- **The budget is a gate on counts; the clock is looked at, never asserted tightly.**
  `a_pile_of_a_thousand_boxes_is_counted_the_same_way_in_two_runs` runs in every build and
  asserts awake and sleeping bodies and contact pairs tick by tick for a lattice of 1,000
  boxes, the same in two runs. The wall clock is read by one ignored release test
  (`a_thousand_awake_boxes_step_within_the_budget_in_a_release_build`), which prints the table
  of the design document and holds itself to ten times the budget, and by `cargo xtask
  wasm-hash --time` (new: the per-scenario time on both sides, beside the report it always
  printed, compared by nothing). Why: a shared build server fails any tight clock assertion
  now and then (the same pile measured 3.6 to 5.3 ms a tick over a dozen runs), and a test
  that fails without a regression teaches everyone to rerun it.
- **The caps are 8,192 rigid bodies, 4,096 joints and 256 vehicles** (`gamecraft_world::limits`),
  checked by the validation of the world: whole for a document, and for a change only when an
  entity of the change gained the component, so a world at the cap edits as any other. Why
  these: 8,192 is eight times the budget's 1,000 awake bodies, and measured it is still a world
  that starts in 80 ms and steps in 1.4 to 2.4 ms once asleep (31 to 45 ms with every body
  awake); a joint needs a body of its own, and a vehicle casts a ray per wheel and stays awake.
  The adapter's cap (65,536 in the library's world, fixed colliders included) stays behind it.
  A change names the entity that tipped the count and the limit; a whole validation, which
  cannot know which came last, names the count and the limit.
- **What the profile said, and what was not changed.** A tick of the pile landed and still
  awake (6 to 8 ms) is a quarter to a third library and the rest the engine's bookkeeping of a
  moving body: the pose written into its entity, its moving solid and its index cells made
  again, about 3 µs a body. Not entering a body again in the index while it stays in its cells
  was tried, interleaved with the old code in one process: no difference (6.6 against 7.0 ms a
  tick, inside the noise), so it was dropped. The solver's defaults were not touched (every
  hash would move); the pile of 1,000 boxes sleeps by itself at tick 194.
- **A second worked example in `agent.md`** (the crate yard) reads the counts; its block is
  tagged like the first, and `gamecraft-automation`'s test runs both.

### 2026-12-06: A plant says its own leaf density, the season is a share of leaves, and a bare crown hides a tenth

The task: close the three points the decision of 2026-11-28 left open, a density per plant,
the season and `query.raycast` reporting the leaves along its way. The model is in
`design/ballistics.md`, *Cover in vegetation*.

- **A density per plant is a field of the `plant` component**, `leaf_density_per_m`, 0 to 100
  per metre (`LEAF_DENSITY_MAX_PER_M`), written only when set; null is the species' own. A
  number rather than a few named kinds, because a hedge clipped thin and a see-through bush are
  the same species at different densities; 100 per metre (half the visibility gone after 7 mm)
  is thicker than any leaves the library has (a hedge is 6), and it hides nothing at 0.
- **The season is a share of leaves, not a named season.** `environment.leaf_fraction`, 0 to 1,
  null (the default, written only when set): in full leaf. Chosen over `season: "winter"` or a
  date, because the simulation needs a share, not a name: a world in April can be bare or in
  leaf, and a game ties the share to its own calendar (`clock.set`) or weather if it wants
  one. Which plants drop their leaves says the plant library (`species.list`'s `deciduous`:
  the library's own word, so a grass, which keeps its blades, is not thinned, and an evergreen
  is not either).
- **A crown out of leaf keeps a tenth of its density** (`BARE_CROWN_SHARE`), a tenth more of
  the rest for every tenth of leaves, all of it at 1. The design doc asks that a crown out of
  leaf take away little. The tenth is an estimate, not measured here (a search for the wood
  area index of leafless crowns found nothing to quote on the day): it puts a bare shrub at
  0.4 per metre, under every kind in leaf but a palm (0.5), so a character half a metre
  inside it is seen at 246 m of a 300 m range instead of 41 m. The constant is the one number
  to change when a measured one is wanted. At full leaf the density is the plant's or the
  species' own number, to the bit, so no state hash of a world that says nothing about the
  season moves.
- **A share the document refuses is not used as it is**: the simulation counts one outside
  0 to 1 as its nearest end, and one that is not a number as full leaf.
- **`query.raycast {leaves: true}`** lists the crowns along the way up to the hit (or
  `max_m`), in id order: where the ray enters each, the length inside it that is counted, the
  density it was taken at and the visibility left after it, and `visibility` at the end. It is
  the sum `query.line_of_sight` makes over the same way, in the same order, so both give the
  same number to the bit. Opt-in: the answer of a plain raycast is what it was.
- **The share is a field of the document, so it is in the world's text and its static hash**,
  as the time of day is; what it does to a line of sight is hashed by nothing of its own
  (computed from the world each time, as before). So the season changes what characters
  decide, and a hash moves only because the document did. The `leaves-and-season` scenario of
  `gamecraft-wasmcheck` runs a guard that engages a character in a bush once the leaves fall,
  natively and as wasm.
- **Not yet: the picture**, which draws every plant in full leaf: GameCraft asks VisionCraft's
  flora for its peak display and hands it no season. Flora's `generate_in_season` takes a
  calendar month (bare from December to March, 0.55 in April, 1 from May to September, 0.9 in
  October, 0.3 in November, with autumn tints and flowers in bloom; `SeasonState`, which holds
  the share, is not public), not a share of leaves: only 0 and 1 have a month, and a month
  brings colours and bloom the share does not mean. **Open, for the developer:** draw `leaf_fraction`
  0 as a bare January and the rest as the peak (honest for winter, blind to a spring or an
  autumn share), or pick the month with the nearest share (which tints and blooms), or wait
  for flora to grow a plant at a share. No flora code is copied here.

### 2026-12-06: The drivetrain is two blocks of the vehicle and its own model; a world without the blocks keeps its hashes

Vehicle dynamics step 3 (`design/vehicle-dynamics.md`), built in `gamecraft-world`'s
`drivetrain` module (the data), `gamecraft-sim`'s (the model) and the engine's commands.

- **Data first, the model after.** A `drivetrain` block (an engine with its torque curve, its
  idle and its limiter, the flywheel, a clutch, a gearbox and the differentials of the axles
  and between them) and a `brakes` block (a torque per wheel, the front's share, the handbrake)
  are the vehicle's, validated where they are by member path, every number with a named
  default so that `{}` is a small car's. Chosen over fields on the wheel (an engine is the
  vehicle's and a differential an axle's) and over the force on the contact as before.
- **A world without the blocks keeps the force model and every hash.** `engine_force_n` split
  over the wheels with `drive` true, `brake_force_n` split evenly, the handbrake on the wheels
  furthest back: a world written before opens and drives as it did. What a drivetrain keeps
  from tick to tick is hashed under a mark of its own, and only while the vehicle has the
  block, so no scene without it moved.
- **The brake counts in the clutch's lock.** Whether the clutch holds is decided against what
  holds the wheels back, the tyre and the brake together. The first version left the brake out
  of it and braked on a locked rear in the sim's own oracle. So a stop in gear is 5 percent
  longer than one with the clutch down (the flywheel is mass) and a handbrake in gear meets the
  flywheel's resistance: the handbrake-turn oracle is with the clutch down, and the flywheel
  has an oracle of its own.
- **A closed throttle never stalls.** Under its idle the engine's torque comes back over a
  quarter of the way down, whatever the throttle. Chosen over a stall: there is no starter
  button, and a car that dies at a junction is a dead end for an agent driving it. A stall can
  come with an ignition as a command.
- **Shifts are rev-matched, and the shift points move together.** A shift cuts the throttle and
  brings the engine to the new gear's input speed over its second half, so the clutch meets
  the wheels in step instead of at its capacity, which made a car lurch at every shift. The
  down-shift point is a share of the way between the idle and the up-shift point, and the
  up-shift point lies further along the more the throttle is open: with the two fixed, a car
  cruising just under its up-shift point shifted up and, the engine under the down-shift point
  in the new gear, straight down again, a gear a second; with the pair moving together the
  gear it has just shifted down into is never past its up-shift point.
- **The defaults: 900 N·m, 0.65 to the front, a handbrake of twice the torque.** At 1500 N·m
  the fronts exceeded the ground under any load; at 0.5 the rear locked under the nose dive.
  The rear's 485 N·m keeps an 11 percent margin on the unloading it gets in a stop. Twice the
  torque on the handbrake locks both rear tyres on dry ground however the turn loads them. The
  front wheels are those the block names or those that steer, and the handbrake holds the
  wheels it names or the wheels furthest back: the block left to its defaults is the default
  car's brakes, complete.
- **Off pedals are nothing; a press between two ticks counts.** `handbrake`, `clutch`,
  `gear_up`, `gear_down` and `diff_lock` are refused, by name, only where one is on and there is
  nothing to act on (no drivetrain, a gearbox that shifts by itself, no axle marked lockable):
  a window sends zeros for them with every record of a seated driver, whatever the car. The
  three buttons are levels that act once each time they turn true, as a window holds a key; a
  button let go and pressed again between two ticks is noted when the input is replaced and
  reaches the next tick once, so an agent needs no tick of its own for a press.
- **The driving layer's keys.** H the handbrake (the pad's right stick pressed), X the clutch,
  the arrow keys and the pad's cross the gears, G the differential lock: the letters and the
  arrows are free in the defaults and in the game master's layer. The clutch and the lock get
  no pad button by default; a pack or a player binds them where its cars need them.
- **Open after step 3:** soft ground (step 4); the self-aligning moment of step 2; a stall with
  an ignition; a torque converter for the automatic (it is a clutch that slips on a launch
  here); what the window shows of it (a tachometer, the gear in hand) is not built.

### 2026-12-06: A container inside a container is folded on the inventory screen, and the fold is the window's

The orchestrator's decision (a roadmap item of the same day): an item that holds items and sits
in a slot (a kit, a pouch, a box) is drawn as **one row** on the inventory screen, with a count
of what it holds, until a press unfolds it in place; a press folds it again. Before, every item
it held was a row of its own, so a kit of seven items pushed the containers around it and the
ground list behind `+N more` at 1280 x 720.

- **The fold is the window's state, per item id**, as the scroll is: how a person looks, not
  what the world is. It is in neither the document, the state hash nor the journal, is
  forgotten when the screen closes, and says itself in `ui.state` (each item's `folded` and
  `holds`, and `folded`, the ids shown folded). Why not a command of the `inventory.*` family:
  those change the world and are journaled; the screen's own operations go through `ui.act`,
  which is not journaled, as its scroll does. `ui.act {op: "fold", item}` toggles; the engine
  action `inventory_fold` (no default binding: a key, a mouse button or a pad button, as the
  screen's other keys) and the window's right button do the same on the row under the pointer.
- **What is inside a folded container is not on the screen**: `ui.state` lists no slot of it, a
  picture draws none, and a screen operation on an item inside is refused naming `item`. Why:
  the renderer draws exactly what `ui.state` says (rule 4), and a person cannot act on what is
  not drawn either. `entity.get` and `inventory.get` still say where the item is, and an
  agent's own `inventory.move` reaches it as before.
- **Whether a container starts folded is data.** The engine's default is folded, and an item
  kind says otherwise with `starts_folded: false` on its `item` component (written only when
  set; nothing in the state hash). Why there: it is a property of the thing as shown, like its
  `icon`, set per kind by the pack, not per instance and not per screen. A pack lays out a
  vest or a rig with a few pouches to start unfolded, where seeing the pouches is the point;
  a kit starts folded. The engine names no item: it folds whatever has a non-hidden slot.
- **The layout's row budget counts a folded container as one row**, so `+N more` comes only
  when the screen is really full, and a scroll after an unfold counts the rows it added.
- A container whose slots are all hidden (a weapon's well) has nothing to fold; one on the
  ground is a plain row, as the ground list never showed slots.
- **Open:** unfolding a container near the bottom of a full list does not scroll to show its
  rows (the wheel does); a pack may not set the default for a whole screen, only per kind.

### 2026-12-06: Road markings are data of the road, the paint is derived, and it is drawn blended a lift above the road

M3's open item, "markings by id". A road carries its markings as data: a list of kinds by id
with a place across the road (`offset_m`) and a stretch along it (`from_m`, `to_m`), in the
`road` component, written only when the list is not empty. A kind is data too: what the paint
looks like (a solid or dashed line of a width and a colour, or an image of the pack tinted by a
colour; wear) and where it runs by default (its offset from the centre line or an edge, how far
it stops before a road lying on top). The engine ships five general kinds (`centre`,
`centre-dashed`, `lane-dashed`, `edge-left`, `edge-right`); a game's own kinds belong in a pack's
`markings.json` (rule 16), which adds kinds and replaces an engine kind of the same id. A host
hands a project's catalog to the session (`Session::set_marking_catalog`): it is data of the
pack, outside the document, the state hash and the journal, like the ammunition catalog.

- **The paint is derived, never stored** (rule 2). `Road::drape_markings` builds it on the
  terrain from the road's centre line and the kinds: strips along the road's mitred path, sliced
  per terrain cell, wedges on the outer side of every bend so a line leaves no gap there, each
  piece clipped to the road's own footprint (the paint never leaves its road), a dashed kind
  counted from the road's first point in closed form, wear as a fixed hash that leaves a share of
  patches out (the same on every run). A marking stops where a road of a higher tier lies on top
  (bisected to a tenth of a millimetre), `stop_m` before it when the kind says so. The work is
  capped (`MARKING_PIECES_MAX`, `ROAD_DRAPE_WORK_MAX`): a road that would take more is an error
  naming `road.markings`, never a slow picture.
- **It is drawn through the road-mesh path, not the decal path.** A decal is a quad with a lift
  that follows the camera; a marking is hundreds of small polygons that follow the ground and the
  road's bends, so it is a mesh of its own per terrain chunk and look (`roads::marking_meshes`),
  drawn with one material per look. No VisionCraft feature was needed (rule 13).
- **The lift is 4 mm** (`MARKING_LIFT_M`), above the road's own surface (its `lift_m` and tier)
  and under the 1 cm tier step, so that at a junction the upper road hides the lower road's
  paint. The depth buffer tells two surfaces apart by about 2^-24 of their distance (VisionCraft's
  reversed-Z, v0.2.4), so a 4 mm lift stops resolving at some 60 m.
- **So the paint is a blended material, with alpha 1 for flat paint.** The transparent pass tests
  depth with greater-or-equal: the nearer paint wins every tie with its road, where opaque paint
  in the forward pass (a strict test) would speckle from that distance on. A blended material
  casts no shadow, which paint this thin should not. An image marking is blended as decals are
  (soft edges), with the mesh's texture coordinates: 0 to 1 across the line, along it every
  `length_m` of an unbroken line or once over a dash.
- **Where two of the road's pieces overlap, at a bend, the paint is handed twice**, as the road's
  own surface is: harmless for a flat colour, a darker edge for an image with alpha in a sliver
  at a sharp bend. Not worth a union clip.
- **A kind the world does not know paints nothing** and is no error in a document (the pack that
  has it may not be open); `road.add` and `road.set` refuse one, naming the entry and the nearest
  kind. A station beyond the road's length is refused with the length as the nearest valid value.
- **A road without markings is the file and the mesh it always was**; no pinned state hash or
  mesh digest moved (`tests/roads.rs`), and the journal and the simulation do not see markings.

### 2026-12-06: A peek lasts what spotting takes, cover hides the eyes too, a guard keeps its post, a player leads without a behaviour, and a spent `once` trigger belongs to the run

Five problems a game built on the engine reported (requests 74 to 78), each fixed in the
engine's general form (rule 16). Not named here: the game, its world and its files.

- **76, fire from cover: the peek is as long as the spotting, the reaction and the fire.** A
  peek was a fixed 2.5 s (`PEEK_S`), of which the step out took about a second; with the
  regular's numbers (known in 2 s at half the range, reaction 1 s) a soldier needed 3.4 s of
  sight, so it ducked back before it could shoot and never fired: a soldier with cover in
  reach was no threat beyond about 40 m. Now `ai::peek_s` gives the length of a peek from the
  engine's own numbers: the step out at the walking speed (`PEEK_STEP_SPEED_MPS` without one),
  the time to know the enemy fully from what it knows already (told knowledge counts) at that
  range and light (`spot_time_s`, the time factor, the spot gain of a still enemy), the
  reaction time unless it has waited it, and `PEEK_FIRE_S` (2 s) of fire; the sighting is at
  most `PEEK_SIGHT_MAX_S` (6 s). A soldier that spots its enemy at the peek fires there for
  `PEEK_FIRE_S` before it ducks. Named constants, as `HIDE_S` is, not fields of the behaviour:
  nothing a pack sets, the perception numbers are. Oracle: `gamecraft-sim/tests/it/cover.rs`,
  a soldier in cover and an exposed enemy at 150 m (spot time 2 s, reaction 0.6 s, skill 0.5:
  3 s of sight and 0.9 s of reaction) fires from its **first** peek within 14 s, at the same
  tick every run. The hashes that moved are those of scenes where a soldier fights from cover.
  An enemy beyond the view range from the peek point gives a peek of the step and the reaction
  only: nothing to spot, nothing to fire at (measured on the old `ai-teams` map: 6 s of cap
  and 2 s of fire spent looking at an enemy 30 m away with a view of 20 m).
- **78, a lattice is the same to the queries as to the simulation; cover hides the eyes too.**
  Measured in the engine (`queries.rs`, a truss of upright and rolled bars): a line through a
  gap is clear to `query.line_of_sight`, seen by the shooter's behaviour and taken by its
  round; a line into a bar is blocked for all three. The queries and the simulation already
  shared the rays (`ray.rs`: a shape by its own geometry); what made a place "false cover"
  was that `query.cover` judged one line, the threat's to the chest, while a character is seen
  by its eyes **or** its chest (*Perception*): a post, a wall to the neck or a gap at eye
  height hid the chest and was called protection 1.0 while the threat saw the character there
  and hit it. Protection now counts a threat as seeing the point when either line is clear, as
  the simulation does, from where the threat's eyes are (`query.cover` takes a character as a
  threat by its eyes; before, its chest, half a metre lower). Two rays per threat instead of
  one, well within the query's budget. So a wall of 1.5 m is no cover for a soldier that
  stands (it was called one while the enemy saw it over the top): a behaviour that finds no
  cover in reach holds and fires where it is. Crouching behind a low wall is not built (a
  stance from alertness is open in the roadmap). A behaviour judges from where the enemy
  sees too (`ai::eye_rise`: its eyes above the chest where it last knew it). In a team this
  ended the "firing position" behind a low wall: a cover is a place no threat sees, so nobody
  fires from behind one without stepping out. The bounding overwatch peeks as out of a team
  (hide, step out, spot, fire, duck: at each cover of a bound, and again and again for a
  holder); it takes cover as the cycle does, keeps a cover while it still protects instead of
  choosing a new one every second on the way, and `settled` counts a member at its peek. The
  team tests' walls are 2.2 m, and so are those of the `ai-teams` scenario: four per side with
  a gap in the middle, the leaders' routes ending 13 m apart, within view. Its walls of
  1.5 m "hid" the chest and let both teams fire over them from "cover"; with real cover the
  teams lost sight of each other standing 29 m apart (a view of 20 m) and the scenario stopped
  on "the red team never hit". The map moves; what the scenario claims stays: the file, the
  overwatch, the telling, and each team hitting the other. Not built: a candidate saying
  which shape protects (asked by the game; nothing needs it yet).
- **75, a follower that is a guard keeps its post.** A team is a file: out of contact every
  follower walked to its place behind the leader, so watchers set on roofs and gates were led
  off them. A member whose mode is `guard` was set to watch from where it stands: it keeps its
  post and its facing when the team forms up (`behaviour::follows_the_file`), shares what it
  knows and goes to cover with the team in contact. A leader who wants it along changes its
  mode (`ai.set {mode}`), as any other order. No field of `team` for it: the mode is the
  order, and one more switch saying the same thing would be stored twice.
- **74, a leader without a behaviour.** `team.add` gave every member without a behaviour a
  default one, the player included: made the leader of its fire team, the player turned and
  fired without any input, because a behaviour decides over a character from the next tick and
  the window stores no `sim.input` until the controls change. Now `team.add` and `team.set`
  give none to the `leader` given, to a character tagged `player`, and to one an agent drives
  while playing (an input stored, or taken over). Such a leader still leads: the leader named
  counts among the members that can act with a behaviour or without (`Team::acting`), the file
  forms up behind where its input takes it, and its side may be left out (a player with no
  team of its own leads a team of one side; a follower is still held to the side). Left out,
  the first member leads and gets a behaviour as any member does (as before); `team.set` never
  gives the leader one.
- **77, a `once` trigger that has run belongs to the run.** The document is untouched while a
  run lasts, so a second `sim.start` after a plain `sim.stop` already armed the trigger again
  (tested: two starts in a row). What kept it spent was `sim.stop {keep}`: the running world,
  trigger disabled, became the document. `keep` is a document to start again from, and a new
  start is a new run: `keep` now enables again every `once` trigger the run disabled (a
  trigger the document had disabled from the start stays so), as it keeps nothing of the
  timers' running state. A save resumed is the same run going on: there the trigger stays
  spent. Test: `triggers.rs`, two starts in a row, a kept world, a resumed checkpoint.

### 2026-12-06: A terrain layer's material is images of the pack as the layer's detail, and a road's ruts are data the drape sinks

The roadmap's *Road and terrain surface detail* had left terrain layers a colour and a
roughness, and lanes without ruts. Decisions:

- **A layer's images are VisionCraft's terrain detail, through the adapter.** A layer gains
  `material` `{base?, normal?, tile_m = 1, strength = 0.5, fade_m = 30}`. At the pinned rev
  VisionCraft has a `TerrainDetail` per terrain layer (a colour map and a normal map, one tile
  in metres, a strength and a fade distance), and its terrain shader fades it with
  `strength x (1 - smoothstep(0.6 fade, fade, distance to the eye))`. So no shader was written
  here (AGENTS.md rule 13): `gamecraft-render/src/terrain_surface.rs` decodes the two images
  (averaged down to 512 px, repeated; sRGB for the colour, linear for the normal map) and
  `set_terrain_layers` hands them over with the layers. Chosen over the layer's own texture
  maps (VisionCraft's `TerrainLayer` has those too): they replace the layer's colour at every
  distance, where the wish was a field that reads as grass at the eye's feet and is its flat
  colour from afar, which is what a detail does. Nothing was blocked on VisionCraft.
- **The image only modulates; the colour stays the layer's.** VisionCraft takes the map
  relative to its own mean (the top mip), clamped to 0..4, so a bright image does not brighten
  the layer (its lightest squares gain only what the picture's tone mapping leaves of them,
  measured: the mean light of the checkered ground is the plain ground's to within a sixth)
  and the weights, the heights and the hashes do not move. A layer without a
  `material` is written without it and drawn as before, to the pixel (`terrain_detail`'s
  pictures from 8, 24 and 160 m).
- **The distances are said and tested.** Defaults: one tile a metre, strength a half, faded
  out at 30 m, at full strength to 18 m. The picture test measures the luminance spread of one
  ground from three heights: full at 8 m, half at 24 m (the middle of the fade), and at 160 m
  the picture without a material, pixel for pixel; and from eye height every row farther than
  30 m is the picture without one.
- **The images are assets as a road material's are**: the same paths (inside a pack's
  `assets/`, or a texture of the store), `asset.import`, `asset.credits`, the needs of an
  export, the licence gate (an OFL image is refused outside fonts, as everywhere), and the
  host hands them to the renderer. No entity uses them, so `asset.list` says which layers do
  (`used_by_layers`), a missing one is listed with no entities, and the hand-over that walks
  the entities changed since the last picture also looks at the terrain when its layers
  changed: without that, the test is red (an image a layer names after a picture was never
  handed over, since a layer is no entity).
- **Ruts are data, sunk by the drape.** `Road.ruts` `{depth_m, width_m}`: two tracks a quarter
  of the width in from each edge, where `wear` darkens too. `drape` cuts the road's polygons
  along each track's edges, sinks their vertices to the depth at the centre of a track and
  back to the lift at its edges, tilts the walls' normals, and the colour is darkened with the
  depth (to 55 % at 10 cm). It is derived on every build and stored nowhere (rule 2), so no
  texture is baked: a lane has no image, and a rut is geometry as much as shade. A road without
  ruts keeps the mesh it always had (the digest test of `gamecraft-render`).
- **A rut may not sink below the ground**: `depth_m` is at most `lift_m`. The surface lies
  `lift_m` above the terrain and the terrain is drawn under it, so a deeper rut would show the
  ground through its floor and a ray would hit the ground first (seen in the engine's test:
  the ray answered `terrain`). The world refuses it, naming `road.ruts.depth_m` and `lift_m`;
  a dirt lane with 8 cm ruts is lifted 10 cm.
- **Rays follow the sunk surface.** `query.raycast` meets a rutted road where the surface is,
  the deepest sinking of the roads that overlap there; a ray that points down by less than a
  tenth is not followed into a groove (it would meet a wall, which the ray does not model).

### 2026-12-06: Paint follows the ruts: a road's markings are cut out of the triangles of its own surface

The merge of ruts (`feat/terrain-detail`) into the integration branch that had markings by id
(`feat/road-markings`) raised what a line of paint does where it crosses a rut. Decisions:

- **The paint is on the road, so it follows the sunk surface.** A marking that crosses a rut
  goes down into it and up its far wall, as paint on a rutted road does. It is never drawn flat
  over the groove (a bridge of paint across it, a band hanging in the air from a low camera),
  and never under it (hidden by the road: the line breaking at every rut). A road keeps every
  field of both branches, `material`, `wear`, `ruts` and `markings`, and `road.add` and
  `road.set` take all of them: a default that is not given is not written, so no file text or
  hash of a road without one moves.
- **How: over a rutted road the paint is cut out of the road's own triangles.** Over a road
  without ruts the paint is draped on the terrain's triangles as its road is
  (`road::drape_pieces`): both are planes over the same triangle, so the paint lies exactly
  [`MARKING_LIFT_M`] above the surface. Over a rutted road that no longer holds. The road's
  pieces are cut into the ruts' bands, and on a round join a band is a flat polygon over a
  surface that is really a cone (the sinking grows with the distance to the node): the road's
  mesh is a fan of flat triangles, up to 9 mm off the cone in a 22.5-degree sector of a 7 m road
  with 8 cm ruts (the slope, 0.08 m over 0.3 m, times a chord's sag, 1.75 m x (1 - cos 11.25
  degrees)). Paint clipped by the band alone, with vertices of its own, approximates the same
  cone differently: a vertex of paint in the middle of one of the join's chords (every cut of a
  dashed line, every cell-long slice) sits on the cone, 9 mm under the road's triangle there,
  where the road would hide it: a line clipped by the band alone would break at every bend. So
  `road::paint_over_ruts` builds the road's surface as the
  renderer gets it and clips every piece of paint against each of its triangles: every vertex
  of paint lies on its triangle, with the height and the normal interpolated from the
  triangle's own, a lift above it. The paint is parallel to the mesh it is drawn on, everywhere.
- **What it costs.** The surface is draped a second time for the paint (the first draping made
  the road's meshes), and a piece of paint becomes as many polygons as road triangles it
  crosses: capped at [`MARKING_PIECES_MAX`] as the pieces are, with the same error, and
  nothing is emitted on an error (the paint is kept until all of it is cut). A road with ruts
  and no markings pays nothing; a road with markings and no ruts takes the path it had, to the
  bit: the digest test of `gamecraft-render` does not move.
- **Where two of a road's pieces overlap (the inside of a bend) the paint is handed twice**, as
  the road's surface is: each over its own surface. The higher one is seen, as the higher road
  is, since each lies the same lift above its own.
- **Rays do not see the paint**: `query.raycast` meets the rutted surface of a road whether it
  is marked or not (the engine's test).
- **Proved** in geometry, on a rutted road that widens and bends: every vertex of paint lies
  [`MARKING_LIFT_M`] above the triangle of its road's mesh under it (`gamecraft-world`), the
  same of the meshes the renderer builds (`gamecraft-render`, `tests/roads.rs`), and on a GPU
  the paint in a rut is seen from above nearly as bright as on the flat middle of its road
  (`terrain_detail`, `terrain-detail-ruts-markings.png`).

### 2026-12-07: A team bounds through cover in depth, a holder finishes its bound, and nobody fires over a crossing comrade

The open of the fire-from-cover round of 2026-12-06, found by logging what the cover query
gave a bounding team in a field of three rows of walls, and fixed in the engine's general
form. Not named here: the game that asked.

- **The row ahead was never checked.** `query.cover` weighs up to 64 candidates and looks for
  the way to the 8 best by score; the score falls with the distance, and with cover in depth
  nearly every point between the rows is protected (a far row's wall shades all the ground
  behind it from a distant threat), so the 8 were always the nearest points of the row the
  team stood at. The row ahead had `reachable: null` and was never a bound's target. The query
  now takes a place to make progress towards (`CoverAsk::towards`: the first threat, asked by
  a member whose half bounds) and looks for the way to, and the peek of, as many more
  candidates that lie most towards it among the covers a bound can go to (below): the budget
  of a bound is at most twice the cycle's, and the cycle of a character on its own is
  unchanged to the bit.
- **What a cover of a team is.** Protected is not cover. A point on the enemy's side of a
  wall is protected where the row beyond shades it, and by progress it comes first; one
  beside the end of a wall is sheltered by it but is no place of the row; and the ground a
  team stands on in the open is protected too by the far rows. So for a team in contact a
  cover is a point that rings a solid and lies at least `BOUND_BEHIND_M` (0.5 m) behind the
  solid's centre as the first threat sees it (that the solid it rings is the one that
  protects it was asked at first too, and dropped: from 60 m off at an angle only the middle
  of the back of each wall was, and four soldiers had three covers); which solid protects a
  point the query tells apart (`protected_by`, the entity that blocks the lines of the most
  threats it is hidden from). The next cover of a bound is chosen among them: reachable,
  protecting from at least half the threats known (`BOUND_MIN_PROTECTION`), a metre on at
  least, not where a team mate stands or is going (`BOUND_FRIEND_M`, 2 m), nor whose peek
  is; then the most progress, of equal progress the shorter way (the length of the way is
  the exposure of a bound), of equal length the better score.
- **The taking of cover goes to the nearest, not to the best score** (2026-12-07). The
  first run let the members choose by score among the covers of the team, as the cycle
  does. The soldier on the flank sees no enemy through the far rows and is told last; when
  it chose, the soldier next to it had taken the middle of *its* wall, the points of that
  wall scored lowest of all (crowding counts friends' covers within 3 m), and by score it
  walked ten metres along the row to an uncrowded point behind another's wall, while the
  corner of its own stood free. A member now takes the nearest cover of the team that no
  team mate stands on or is going to, of equal length of the way the better protecting, the
  better by score; and keeps it while it protects.
- **The cap starved the row ahead** (2026-12-07). With the forward set the query checked
  the row ahead, from the first row. From behind the second row it did not: the eight walls
  of the two rows beside and behind were all nearer than the four of the row ahead, and
  their 64 points were the whole list of candidates. Asked for a bound, a solid now counts
  nearer by half of how far it lies on towards the place to make progress towards.
- **"The most progress", to the decimetre** (2026-12-07). Progress was the distance closed
  to the place the enemy was seen at, later its projection on the bearing to it: a diagonal
  bound of 15 m towards the enemy's line beat one straight ahead of 10 m by three
  decimetres, and the members closed in on that place and chose walls beside each other.
  Progress is now counted in steps of `BOUND_BAND_M` (2 m): of the covers that gain as
  much, the one with the shorter way; the same step orders the forward set, and within a
  step the nearest first, not the better score: by score, a member's own wall points,
  crowded by the covers next to them, lost the forward set to points ten metres off (seen
  in a still of a member that was told of the enemy last: it ran along the row).
- **The peek is part of a cover** (2026-12-07). Two soldiers chose two points behind one
  row, 2.1 m apart: free by the rule. The first one's peek was the second one's cover
  itself, and when the first stepped out to fire they stood 0.36 m apart. A cover is free
  only when its peek is not where a team mate stands or is going, within arrival distance
  (`COVER_ARRIVE_M`; not the 2 m of the cover itself: two covers 4 m apart have peeks
  1.5 m apart, and are two covers).
- **A bound, once begun, is kept.** (1) A mover on its way asked the cycle every 30 ticks,
  as out of a team, and the cycle's best was the nearest protected point: the ground it had
  just left, in the shade of the row ahead. It walked 2.5 m, arrived there, went on, and was
  sent back: 50 s to and fro. A mover now keeps the cover of its bound while it still
  protects from as many threats as a bound needs (a threat it came to know may see it) and
  for nothing else. (2) A mover that reached a cover whose peek had not been looked for hid
  there for ever: the cycle only went on after a peek. Now it goes on at once; a holder
  hides again. (3) A mover whose half's step ended while it was on its way stopped where the
  step caught it, in the open, until its turn came again (one stood 6.5 s between two rows);
  it goes on to the cover it is bound for. A holder without a cover takes one. (4) With more
  than seven solids in reach the cap of 64 candidates was spent in the solids' id order, so
  the walls made last (the third row) were no candidates at all for the soldiers beside them;
  the solids are taken nearest first, by id among equals. (5) A member that saw no enemy
  counted as settled in the open and the bounds began with it standing there: the taking of
  cover waits for a member that knows no enemy yet, as for one still reacting (it is told
  within `share_delay_s`). Without a cover ahead, a mover holds where it stands when that
  still protects (before, it took the best protecting cover that was not where it stood, and
  shuffled along the last row).
- **Holding fire for a comrade.** Nobody of a team fires while a team mate that is not down
  is within `HOLD_FIRE_ANGLE_DEG` (5°) of the line from its bore to its target's chest, or
  within `HOLD_FIRE_CLEARANCE_M` (0.5 m) of it (its chest or its eyes: a round passes over
  the chest of a crouching friend and reaches its head), and nearer along that line than the
  target; nor while a team mate's chest is within `HOLD_FIRE_BESIDE_M` (1 m) of its bore at
  all: there its arms and what it holds reach the line of any shot (two soldiers that share a
  point stand this close, and in the first run without the crutch the first round took the
  friend's arm, 0.09 m from the shooter's eye). It aims on and holds its trigger until the
  friend is past, from cover, from a peek or in the open, with the skill numbers or without
  (whoever has a team; a character without a team holds for nobody, and the engine's own
  graph is not touched: the trigger is held where every aim is written). The team test of
  2026-12-06 gave both sides a health nothing brought down because a holder fired through a
  bounding friend; the soldiers have their 100 again and the test stops on any round of a
  friend hitting home. With the trigger held, a round still went home on a friend 0.58 m
  from the bore: the shot had been asked for while the soldier ran to its cover with its
  weapon down, and the raise fired it (`held-weapon.md`) in the tick the weapon came up,
  beside the team mate, whatever the behaviour decided that tick. A character whose
  behaviour decides its input now fires only when the behaviour pulls the trigger in that
  tick and the weapon is up; a player's asked shot is kept as before.
- **A candidate says which shape protects it** (`query.cover`'s `protected_by`, asked by the
  game): the entity of the solid that blocks the lines of the most threats the point is
  hidden from; null for the relief of the terrain or without protection.
- **Oracles.** `gamecraft-sim/tests/it/teams.rs`: three rows of walls between a team of four
  and the enemy; every soldier down behind a wall of the first row, then of the second, then
  of the last, all four behind the last row within 50 s with a step of 20 s, nobody down, no
  friendly hit, the same hash for the same run; a friend walking across the line 10 m ahead
  is fired over before and after and not on while within the cone; the firefight test with
  the soldiers' health of 100. The wasmcheck scenario `ai-bound-depth` pins the three rows
  natively and in wasm. The hashes that moved, and why, are in the report of that day.

### Retargeted mocap: which capture replaces the default walk and run (open since 2026-12-06)

The retargeting is built (`design/mocap.md`) and proved on a synthetic walk; the default
character still plays the procedural clips its Blender script makes, because none of the
captures found may be shipped under rule 15. The developer chooses:

1. **Keep the procedural clips** until a capture exists that may be shipped: nothing to do.
2. **An own recording**, released as CC0 by its makers and cut to the canonical skeleton's
   joints: `asset.import` it, `anim.import {to: true}` beside a copy of the mannequin, and the
   test that pins the procedural `walk` pins the new one. Recommended when there is one: a
   real walk has what the gait lacks (arm twist, a run without sliding feet).
3. **Cesium Man as an example**, not as the default: CC-BY-4.0 (© 2017 Cesium, attributed in
   `asset.credits`), a walk in place of 2 s whose speed nobody knows (so `speed_mps` is a
   guess), on 19 joints (no twist joints, simple fingers: they follow their parents). It shows
   the mechanism on a file from outside; it does not make a better default.

### 2026-12-06: Soft ground is a soil's constants in the surfaces, a rut is paid for once over fresh ground, and the layer is the running world's until a run is kept

Vehicle dynamics step 4 (`design/vehicle-dynamics.md`, *Step 4* and *As built*), built in
`gamecraft-world` (`surface.rs`'s `SoftGround`, `deformation.rs`), `gamecraft-sim`
(`vehicle_dynamics.rs`, `ruts.rs`, `physics.rs`), the engine's commands and the renderer.

- **Data first: the soil, in the surface.** A surface of the world's `surfaces` takes a `soft`
  block with Bekker's `n`, `k_c_pa` and `k_phi_pa`, the soil's `cohesion_pa` and
  `friction_angle_deg`, and `slip_sinkage_m` and `recovery_mps`, each with its default and its
  range. Chosen over a separate soil table that surfaces would name: a tyre finds a surface,
  and that is the one place its constants belong. A world's entry for `mud` with no block is
  firm ground, as it was: a pack chooses whether its mud is soft.
- **The engine's rows are chosen in the simulation, not from the table alone.** The rows of the
  literature are plate tests under off-road tyres at low pressure; which one the engine's `mud`
  is was decided by what the default car does on it: it drives on mud (a damp loam, 2.5 to
  3.9 cm of rut, slower than on a road), sand, a ploughed field and a snow road, and bogs down
  in deep mud. A saturated clay tried first had so little shear strength beside what its rut
  costs that the car could not move at all. With that a soft surface's `friction` names no
  less than its soil's shear strength (mud 0.6, deep mud 0.8, sand 0.55, a ploughed field 0.75,
  a snow road 0.4: before, mud and sand named 0.35), and its `rolling_resistance` only what
  the tyre pays of its own in a rut (0.02; deep mud 0.03; a snow road 0.015: before, mud and
  sand named 0.2, a stand-in for the sinkage that is modelled now). No pinned scene drove on
  mud or sand, so no hash moved for it.
- **Tyre pressure moves the sinkage only where the tyre is the softer of the two.** A round
  tyre's sinkage is the ground's answer to the load alone; a flattened one's, where the ground
  bears less than the inflation pressure and the carcass's part, is the pressure's. Chosen over
  a pressure term in the round mode's relation: it would have made a lower pressure sink less
  on any ground, which the literature does not say and a test on sand would have faked.
- **The rut's work is a force over fresh ground, paid once.** `b k' z^(n+1) / (n+1)` (round) or
  `b p z` (flat), from the depth a cell had when the wheel came into it, over the length of the
  cell as the wheel rolls over it; a wheel that follows in a rut pays only what it sinks beyond
  it, and one that stands and spins nothing. Chosen over paying it while a cell is first
  pressed: at speed a cell lasts a tick and a half, and three quarters of the resistance went
  unpaid (the car crossed deep mud at 10 m/s); and over a force at any speed, a standing wheel
  included: a car braked on fresh ground would have shivered on its rut for good, the impulse
  capped by the step before. The impulse is capped by the body's forward momentum as the step
  left it, and what the wheels read is what was applied.
- **The ground's answer and the spring that asks for it are a loop, stepped once a tick.** A
  wheel closes at most half the loop's gain (the sinkage a newton buys there, times the
  stiffness the strut answers a sinkage with) of its distance to the answer in a tick, and
  1 m/s at most; within a tenth of a micron of the answer it stands still. Chosen after a car
  on deep mud rocked from its bump stops, tick by tick, and was launched: the loop's gain is
  three on that ground and seventy on a bump stop, and an explicit step is at rest only under
  two. A slower fixed rate alone would have held the car back from its rut for seconds on any
  ground.
- **The layer belongs to the running world.** `Ruts`: cells of 0.25 m, at most 65 536 (the cell
  stood in longest ago makes room; `sim.state` says how many went), each springing back at its
  ground's rate, hashed under a mark of its own while it has cells, written into the document's
  `deformation` by `sim.stop` with `keep` and read back by the next run (AGENTS.md rule 6).
  Chosen over cells in the terrain document while playing: the terrain is compared whole for a
  rebuild, and a rut a tick would have rebuilt it every tick. The terrain itself is not
  displaced: the ground queries answer the rut and the renderer draws it as a dark band per
  depth over the ground. Chosen over displacing the height field: a cell is 0.25 m against the
  field's metres, and a rut is a mark of the run, not of the world.
- **The self-aligning moment is read, not applied.** `vehicle.inspect` gives each wheel's
  `aligning_torque_nm` from its pneumatic trail (8 % of the radius, shrinking with the slip to
  the peak of the sideways force). Applying it would move every turning car's hash and needs a
  steering model with compliance first (step 8).
- **Hard-ground worlds keep their hashes bit for bit.** The sinkage, the rut cell, the fresh
  ground left and the load are hashed under a mark of their own only while a wheel sank; the
  layer under its own only while it has cells; on firm ground no cast is made for it. A new
  scene, `vehicle-soft-ground` of `gamecraft-wasmcheck`, pins the step natively and in wasm.
- **Not in this step, and said so in the design.** A second pass over the same mud sinks as
  deep as the first (it pays no new rut); a differential lock does not get a car out of deep
  mud, whose soil has grip to spare: the rut holds it. A tow (step 7), letting air out by a
  command and a pass that packs a soil further are what would show them.

### 2026-12-06: Recoil and the sway of the sight line are the simulation's, with numbers of their own; a world that declares no recoil keeps its hash, and every world's sight line wanders

Eight engine requests from the first game's play tests, built together because they touch one
picture: the line a round leaves along (`design/ballistics.md`, *The sway of the sight line*,
*Recoil*, *Hold breath*, *A reload*; `design/vault.md`; `design/ai.md`, *The fire mode by
range*; `design/controls.md`, *A rule*). In `gamecraft-world` the data, in `gamecraft-sim` the
model, in the engine the commands, in the window the picture.

- **The kick is the aim's, not the picture's.** Each shot of a launcher with a `recoil` block
  kicks the aim of its shooter, a character or a behaviour, and the next shot leaves along the
  kicked look. The kick adds to what is left of the kicks before it and the whole comes back
  linearly over `recovery_s` from the latest shot, so a burst climbs to a steady kick (one and
  a half kicks at ten shots a second and 0.25 s); it never takes an axis past
  `RECOIL_MAX_MRAD`. Chosen over replacing the kick with each shot (no climb) and over a
  recovery that is a share of the kick a second (a never-ending tail: a hash that never comes
  back). The kick is hashed only while any is left: a world without `recoil` keeps every hash.
  `query.aim` has `recoil: false` for a gun test, since the zero is solved for the look.
- **The wander is a function of the time, kept nowhere.** Two sines of incommensurate periods
  on each axis, phased by the seed and the character's id, times the amplitude: the stance's
  number, the breath's share, the load's, and the run's factor. Chosen over state that is
  stepped: nothing can drift between platforms, the window samples the same function between
  two ticks (`Sim::sway_at`), and no hash moves but through the rounds. Only the share a run
  leaves is state, hashed while it is not nothing.
- **Every character wanders by default: 2, 1.2 and 0.5 mrad, ×2.5 after a run.** The estimates
  the request names, to be matched by a play test; a `sway` block replaces them, and a block of
  zeros is a rifle in a rest (the tests of dispersion, stance, pace and wounds give theirs
  one). Chosen over a default of nothing: the request asks for the simulation to have the
  wander the window pretended to, and a character that declares nothing is a person holding a
  weapon, not a rifle in a rest. The cost is paid once: every world in which somebody fires
  hashes differently from 2026-12-06 on (the pinned fights, the fixed scenario, the loose
  parts and the directed journal were written again, each checked against what it measures).
  The orchestrator may still turn the defaults to zero before the merge; then only those four
  pins go back.
- **The window draws where the rounds go.** The camera turns with the wander and the kick,
  hip or aimed, reduced motion or not; the window's own sway of walking (2026-12-02), which put
  the dot where no shot went, is removed from the renderer. The picture's sway (the lag behind
  a turn, the bob) stays the picture's.
- **A breath let go before its limit costs nothing.** The steadiness eases out over
  `BREATH_PAUSE_S` 0.5 s and nothing is kept once it has; the penalty follows a breath held to
  its end, as before. Taken again in the pause, the hold starts from the steadiness there is.
- **A rate keeps the fraction of a tick.** The wait after a shot is the rate less what the
  cycle before ran over. A whole-tick rate fires as it did.
- **One key jumps and takes what is ahead.** `jump` asks for a vault first, in the simulation
  where what is in reach is known; none, and it jumps. Chosen over a rule of the controls
  (`vault` when it can): a controls file knows a button and a state of the character, not what
  stands ahead of it. The numbers of a vault are the character's (`vault` block).
- **A rule of the controls is `{while, action, means}`.** One state, `aiming`, and buttons the
  simulation acts on; the window applies it where it builds the record. Chosen over giving
  `hold_breath` the run key by default: a player who binds `run` elsewhere keeps his keys, and
  the same rule says anything of the kind later (a state is one enum entry, a button any field
  of `sim.input`). The engine ships no rule: a pack or a player declares it.
- **A `tap` is a trigger**, beside a `hold` or a `long_press` of another action on one input
  without a conflict, since a press is one or the other by its time.
- **A behaviour selects its fire mode by range**, by rules, and fires as the mode asks with a
  shot interval of its own; a launcher starts on its `start_mode`. Chosen over default rules
  for every behaviour: a behaviour without rules fires as it always did and keeps its hash.

### 2026-12-07: A pack names effect presets in `effects.json`, layered by id over the engine's; a splash and a glancing round raise a burst; a hit is drawn once

Roadmap M3, *Effects*, the open items of 2026-12-06 (`design/effects.md`, *A pack's presets*,
*What starts an effect*, *The window's puffs*).

- **A pack's own presets are a catalog file, as `ammo.json` and `markings.json` are**, at the
  pack's root: `effects.json`, `{"gamecraft_effects": 1, "presets": [...]}`. An entry builds on
  a preset that is already there (its `preset`, always written: one of the engine's four, or
  one before it in the file, in a pack it depends on or in an earlier layer) with the fields of
  an emitter over it; an entry with the id of an engine preset **stands in for it** wherever it
  is named from then on (a hit's sparks on steel, a glancing round, a command's `emitter`). A
  mod's entry replaces a pack's by id, `{"id", "removed": true}` takes an earlier pack's away,
  and the engine's four are never removed: every default and every file that names them must
  resolve. Chosen over full emitters on every entity and material (what a pack had to do
  before): a named preset is written once and changed in one place, the same reason ids layer
  prefabs, markings and rounds. Chosen over putting presets in `world.json`: a pack that is
  not a game (a mod, an asset pack) gives them too, to every world of the project.
- **The presets are the packs' data, outside the document and the state hash.** A host hands
  them to the session (`session.set_effect_presets`; a project open does), the world resolves
  `preset` through them (`World::resolve_effect`), and a world file is checked against them:
  a name that nobody gives is refused, naming the engine's and the packs'. The entity alone
  cannot know them, so an `effect` that is none of the engine's passes the entity's check and
  is refused by the world's, where the packs are known. The journal keeps the presets it was
  given (its `presets` field), so a replay resolves what its entries name; nothing of them is
  hashed. `effect.presets` lists every preset with its `origin`.
- **A round or a landing that meets the surface of a water area going down is a `splash`
  event**, said once where it crossed the level (before the hit below or the fall of the same
  tick), and the engine raises the water's splash there: the material of the water area's
  `effect`, else the `splash` preset as a burst of 48 droplets for a round and 160 for a
  landing. The event is in the simulation because only it knows where the surface was crossed
  inside a tick (a round flies 15 m a tick); the burst is raised in the engine, as a hit's is,
  and nothing of it is in the state hash. A surface below the ground is no water and nothing
  is said.
- **A glancing round raises a short burst at the glancing point**, along the way it flies on
  (the `ricochet` event's `direction`, new): what a hit on the same material raises, a third of
  it (at least 8) with 60 % of its life. A full burst at a bounce read as a hit; a short one
  along the new way reads as a skip. The burst is turned off the surface until its cone clears
  it (every particle goes within the spread of the burst's way): the first picture of a skip
  of 5 degrees showed 4 of its 8 sparks, the rest inside the sheet; the turn is towards the
  normal, in the vertical plane of the new way, so it still reads as a skip.
- **A hit is drawn once.** The window drew every `hit` itself as an emissive puff, above the
  particle burst the engine raises at the same place since 2026-12-06. Its puff now stays out
  of every hit the engine draws (a projectile's hit on anything but a body, a glancing round, a
  splash) and is kept for what raises no burst: a hit on a character's body or on a plate over
  one of its zones, and the contact of a rigid body (`BodyHit`, by `impulse_ns`). Chosen over
  removing the puff whole: a body's hit has no burst (a wound is another topic) and would
  otherwise show nothing where it struck.

### 2026-12-07: A model's `convex` collider is the hull of its mesh, built by the engine itself, and a file says what its models collide as

Item 11's open points: a turned mesh got the box around it, and a default collider in the file.

- **`collider: "convex"`** is one convex hull per collision mesh (the `*_collider` nodes when
  the file has them, else each mesh of the finest level, as the `mesh` collider's boxes), or
  with `{"shape": "convex", "from": "<mesh>"}` the one it names (a node's or mesh's name
  without its `_LOD<n>` suffix). A character's circle stops at its faces, a ray, a projectile
  and a swept shape meet them, and a body lands on them: a ramp is walked up and rolled off,
  where the box stopped everything at its nearest face. A mesh with no hull (its points in one
  plane or on one line) leaves the model its bounding box, and the simulation's `problems`
  say which entity and which mesh. Chosen over convex decomposition (an L-shaped wall fills its
  corner again: `mesh` with `*_collider` nodes is the tool for that) and over a triangle mesh
  (a body needs a volume, and character against triangles is the prism's path).
- **The hull is the engine's own quickhull**, in `gamecraft-world` (`hull.rs`), from the
  paper: the points are sorted first and every sum is a plain `f64` product, so the same mesh
  gives the same hull natively and in the browser, where the hull decides where a character
  stops and so the state hash. The library's `convex_hull` is behind the physics adapter and
  comes back as its own mesh; here the library gets the hull as a `ConvexPolyhedron` and meets
  it with GJK and EPA, as it does a cuboid. A hull is derived data (AGENTS.md rule 2):
  measured by `gamecraft_project::inspect` (each mesh's vertices where its node places them,
  the bind pose for a skinned one), handed to the session (`Session::set_model_hulls`: the
  document, the history and the running world), never written into a document.
- **Caps.** At most 4096 points are hulled, one per cell of a grid over the mesh's box (the
  farthest from the centre, so what lies on the outside is kept, and every corner of the hull
  a corner of the mesh); a hull of more than 256 corners is refused, and a dense mesh is then
  decimated to a quarter of the cells again until it fits (`ConvexHull::of_mesh`): a coarser
  hull, never none for its size alone. The quickhull is bounded in its work (one face claimed
  per corner at most) and never panics.
- **A collider left out is `auto`**: the collider the asset's file declares in
  `asset.extras.gamecraft.collider` (a glTF extra, not a sidecar: one file per model, it
  travels with the asset as the levels of detail's `lod_distances_m` do, and a host that
  measures the model reads it in the same walk), else `box`. A value that is not a collider is
  a warning in `asset.list` and ignored. Chosen over keeping `box` the default: a pack should
  say once what its rock is, not every entity that places one. **No text the engine wrote
  moves**: every document it wrote had `"collider": "box"` in it (the default was always
  written), and a `box` read is a `box` written, to the bit; only a hand-written document that
  left the collider out now writes `auto`. The static hash writes the hulls and the defaults
  under marks of their own, only for models that use them, so no hash made before moves.
- **A model with `body` and one hull is a body of that hull**, in its own frame, its default
  mass the volume of the hull at the default density; with more hulls, or none handed over yet,
  it is the box, as before.

### 2026-12-07: A round's speed is its card's number at the barrel that fires it, by a slope; a launcher without a barrel is at the card's reference, and a world that says no barrel keeps its hash

Game request 97 of the first game: one round, two weapons, two speeds. Built as a general
mechanism (`AGENTS.md`, rule 16): a card and a launcher say numbers, no weapon is named
(`design/ballistics.md`, *The barrel*).

- **A slope, not a table.** A card states `muzzle_velocity_mps` at `reference_barrel_m` and,
  in `velocity_per_barrel_m`, how much the speed changes per metre of barrel from there; the
  speed at a barrel is the sum. Chosen over a table of barrel lengths and speeds: one signed
  number, which a pack author gets from two published figures (a manual's muzzle velocity and
  the maker's figure per inch of barrel), where a table needs a measurement at every length; a
  straight line is within a cartridge's own spread over the barrels one family of weapons
  spans (0.2 to 0.7 m), and curves away only beyond them. A table can come as another field
  when a pack needs it. At the reference barrel the sum is the card's number, bit for bit.
- **A reference alone changes nothing; a change needs a reference.** A change without the
  barrel it counts from is refused, naming both. A launcher without `barrel_m` fires the card
  at its reference barrel, so a launcher of before fires the card's number, bit for bit, and
  every hash of a world that says no barrel is the one it was.
- **The launcher's own card gets the same two fields.** A launcher's own numbers are one round
  (*The round in the shot*), and a prefab family can vary the barrel on an instance. A
  launcher that names ammunition fires the round's card at the launcher's `barrel_m`, and
  never its own reference.
- **`barrel_m` is the rifled length.** A suppressor or a muzzle device adds none: the pressure
  is spent where they sit. So the suppressor of the request leaves the speed, and a part that
  lengthens the barrel is the barrel.
- **A round that would leave at nothing is refused**, not clamped: a launcher whose own round
  would is refused as it is added; a named round when it is pulled (`sim.fire` an error, a
  held trigger one problem) and when `query.aim` is asked for it, each naming the round and
  the barrel. The catalog is the host's and launchers change while the world plays, so the
  named round cannot be checked earlier.
- **The zero stays the launcher's own round's.** Where a launcher names a round of another
  card, its zero (and a behaviour's allowance) is solved from the launcher's own card at its
  barrel, as since 2026-12-02; `query.aim` subtracts the elevation the simulation applies, so
  it is right for the shot as it flies. Solving the zero from the named round's card would be
  truer and would move the hashes of packs that give such a launcher a zero; nothing in this
  repository does, and it is left to a request.
- **Hashes.** No state hash moves: every pinned tick of the wasmcheck scenarios stands. What
  moves is the text of two answers, hashed whole by two pinned tests of `gamecraft-wasmcheck`
  (re-pinned natively on 2026-12-07): `query.aim`'s answer, which gains `muzzle_velocity_mps`
  (`zeroed-shot`, and the `query-aim` scenario), and a character's `sim.state` entry, which
  says it while a launcher acts (`recoil-and-sway`: its "kick and sway" checkpoints). The
  other scenarios' checkpoints are state hashes and stand.

### 2026-12-06: A character held back by what the mesh does not know says so after a second, is got round by a sidestep and then a new way, and its order fails naming what held it

M7's last open point of the mesh (`design/navigation.md`, *Held back by what the mesh does
not know*): the mesh is built from solids, so a character, a vehicle, a body carried somewhere
and a shape an edit added before its tile was rebuilt are not in it, and a patrol that stood
against one did so without a word. In `gamecraft-sim` the finding (`held_back`), in the
engine the reaction (`held.rs`), in `gamecraft-world` the rule (`held_rule.rs`) and the
`nav.held` trigger.

- **The simulation finds it, every tick; the engine acts between the ticks.** Chosen over
  finding it in the planner, which only sees a character when it plans: who set out to move
  and what came of it is known where the bodies step. A character that walks the mesh and is
  given its course by avoidance made less than a quarter (`HELD_SHARE`) of the progress it set
  out to make, along that course: a tick without progress. Standing and turning on the spot
  (under 0.05 m/s) is none. After `after_s`, in whole ticks rounded up, it is **held**: the
  hold is runtime state, hashed under its own mark, and over after as many ticks of good
  progress.
- **Waiting is no progress.** A character that gives way (it stepped aside or stopped) makes no
  headway where it goes. Chosen over counting only a push: a yielder would stand against a
  queue for ever without a word. With the hold says whether the one it waits for is **on its
  way** (`blocker_on_its_way`, re-read every tick): the engine plans nothing against it, so a
  queue files through a doorway, while a character faced with one that stands is got round.
- **The rule is a `held` block on a behaviour: `after_s` 1, `tries` 2 by default**, set by
  `ai.set` (`held_after_s` 0.1 to 60, `held_tries` 0 to 10). A second: a crowd that crosses
  is past by then, and a wait of a second is worth a word. Two tries: a sidestep and a new
  way; more is a loop against a wall. `tries: 0` only says so, on purpose: a script or the
  game master decides, on the `nav.held` event.
- **`nav.held` in every report**: `sim.state` (a character), `entity.get` and `gm.overview`
  say `since_s`, `by` (the entity, or `unknown`), `at`, `tries` and `blocker_on_its_way`;
  the event is `{"event": "nav.held", "who", "target", "at"}`. The field is left out while
  nobody is held, so a report reads as it did.
- **The first try is a sidestep, the next a new way.** A detour over the mesh from where the
  character stands, past what holds it, back to where its plan was going, rejoined 2 m past
  the blocker's far side and at most 16 m ahead, of at most 12 corners, its way to the rejoin
  one and a half times that distance long at most, and the whole detour adding no more than
  that to the way that remains: longer is a way round the block (found in a corridor: one
  that stood near the end sent the other out by it and back along the outside, twice the way
  it had to go). Chosen over planning the whole way again at once: the sidestep keeps the rest of the route and costs two short searches; a
  sidestep that finds nothing changes nothing, and the next try (a new way to the same goal)
  comes after the rule's seconds. A new way that finds none fails the order at once.
- **What holds it is kept out of the tiles of that plan only.** The tiles a detour or a new
  way meets are built with the blocker's footprint as an extra solid and cached no longer
  than the plan (`TileMesh::build_without`); the mesh the world sees is unchanged, as the
  document is the source of truth and a character's place is not in it. A character is an
  upright cylinder from its feet to the top of its standing height whose top is no surface to
  stand on (the raster would make a step of its head); anything else is what the raster sees
  in it.
- **Each hold counts its own tries, nothing is retried before the rule's seconds, and the
  order fails only while the character still makes no progress.** Found the hard way: a new
  way handed over on the last try was failed on the next tick, while it was already getting
  the character round, and the character stood for good. What was tried is kept with the plan
  in hand (`Chain`); a plan handed over for any other reason starts over. The reason of a
  failed order names what held it: `held back by the character `Guard` (id 7): no way round it
  with it kept out (...)`.
- **No hash moves where nobody is held.** The holds and the chains are hashed under marks of
  their own and written only while they are not empty. The stalls are not hashed: a count of
  ticks without progress is bookkeeping that every good tick resets, and a character that
  waits a few ticks in a crowd is no state a replay has to pin; the hold it may grow into is
  hashed from its first tick. The four `held` tests of the engine's `it` suite pin their
  hashes. Three pins of the examples moved, and were pinned again on purpose. In the Burrow
  Keeper playthrough three workers are each held once by one that stands where the next one
  goes (Worker 3 by Worker 5, Worker 6 by Worker 3, Worker 2 by Worker 5), each is got
  round, and the year is won as before (`a1436b7b88982d48` at 160 s;
  `apps/gamecraft-cli/tests/prototypes.rs`, `gamecraft-wasmcheck`). In the Courier
  playthrough Patrol Main is held twice, by Patrol West and then by the house it was pushed
  against, and goes on (`74662e7c2dd26ec1` at 290 s for the world, `2733bb7699a7a5fd` for
  the project; `prototypes.rs`, `projects.rs`).
- **Open, on purpose:** a hold is found only in a character that avoidance gives its course
  (one a player drives and one that walks straight stand as before); one that stands in a
  corridor too narrow to pass is got round by the corridor's end, however long that is, and
  waiting until it moves is not a try; in a corridor of 1.5 m one with the right of way
  pushes the other along the wall (avoidance, not new); and one that avoidance pushed into
  the wall beside an opening is held by that wall, not by the character in the opening (the
  second hold of the Courier playthrough).

### 2026-12-08: A vehicle takes hits by zone, the zones are data of its component, and a round goes through what its card lets at its speed

Vehicle sprint C (`design/physics.md`, *Vehicle damage*; `design/ballistics.md`, *As built: a
round's penetration card*). In `gamecraft-world` the zones and the card, in `gamecraft-sim`
the meeting and the rule (`vehicle_damage.rs`, `penetrate.rs`, `physics.rs`), in the engine the
`zones` parameter, `vehicle.repair` and what the state shows.

- **The zones are data of the `vehicle` component**: each wheel's tyre, a box in the entity's
  own frame, or a named node of the entity's model (the box the host measured around it, as a
  launcher's loose parts are measured), with a `part` (engine, fuel, crew, or a pack's own),
  armour in millimetres RHA, per face where a pack says so, health, a tank's litres and leak.
  Chosen over deriving the zones from the model's `*_collider` nodes alone: a component that
  is data works for a vehicle drawn from primitives, diffs and merges as text, and a round
  needs no model to be loaded; the node is one of the three shapes, so a pack that follows the
  convention writes `node` and gets the measured box. A vehicle with zones is no wall to a
  round: its chassis is left out of what the round meets and it meets the zones, nearest face
  first; where there is none the round passes.
- **The card is millimetres at one speed, and the law is the square of the speed**
  (`penetration_mm x (speed / penetration_ref_mps)^2`). Chosen over de Marre's law (1886,
  exponent 1.43 on the speed) and over an energy ratio with a material's resistance: a card
  with one reference speed is what a round's data gives for free, and the square is the
  energy rule a material's layer follows in this design. Along the path the armour is
  `thickness / cos(angle)`; below the zone's `ricochet_deg` (20) between path and surface the
  round bounces as off a material.
- **A solid zone ends the round and takes all it had going in; the cabin is hollow** and the
  round goes on with the share the armour left, turned by a seeded cone, into the seated
  characters; the way out of a hollow zone is no meeting (a round that went through the cabin's
  wall was first met by the same wall again until it stopped: fixed 2026-12-08, with the test).
  Chosen over one number of damage per zone type: `energy x damage_per_joule` is what a body
  takes, so a pack tunes a vehicle with the healths it gives its zones.
- **What is hurt is runtime state** (`Physics.damage`, kept by the entity's vehicle, outliving a
  body made again while the zones are the same) and is written into the state hash **only while
  anything is hurt**, so every world without a hurt vehicle keeps its hash, and the document
  never holds a wound. A flat tyre stands at 0.75 of its radius with 0.6 of its grip and a drag
  of 0.06 of its load; an engine at no health or an empty tank gives no torque; a tank leaks
  its rate.
- **`vehicle.repair {entity, zone?}` is a play command**, journaled as a hand's command is and
  allowed in a trigger's `do` (not recorded there, as no trigger command is): a game master
  mends from a rule of the world on `vehicle_disabled`.
- **Open, on purpose** (*Vehicle damage*: fire, spall, overpressure, partial damage, the
  obliquity, a prop's chassis): each waits for a pack that needs it.

### 2026-12-08: A vehicle's engine sounds by its speed and its load, from loops a pack records; what plays is the listener's, never the world's

Roadmap M4 step 8, vehicle sprint D (`design/sound.md`, *Engines*). Decisions:

- **The `sound` block is the document's; what it plays is the listener's ears' and the
  session's mixer's.** A vehicle's component names its engine loops (each recorded at one
  engine speed, a file on load and/or off load), a starter, a shutdown and a gear change's
  one-shots, a cabin's low-pass and volume, and its tyre loops by surface; the block is
  document data, checked as a document checks it, and hashed with the text of a vehicle at
  rest like any of its fields. Which loops sound for a listener, at what share and pitch, is
  kept by the session on the mixer's clock, as the ambience is (2026-12-04): no state hash
  moves for it and no journal holds it. The oracle is that the same drive with and without a
  block steps the same simulation, whole (`sim.state` without its hash), and that asking
  moves no hash. Two documents never share a hash by design (the static hash, *Still*, covers
  the text of what is at rest), so "a block moves no hash" is not the oracle.
- **Two loops, equal power, each at its pitch.** Of the loops, the two whose recorded speeds
  are nearest below and above the engine's sound together: the share of each is the cosine
  and the sine of the quarter circle the speed is along between them, so their squares sum to
  1; each is pitched by the speed over its own, held within 0.5 and 2; under the first or over
  the last one loop carries the whole share.
- **The load is the throttle while the engine gives, nothing while it brakes.** It crossfades
  the on-load and off-load files of each sounding loop the same way. The fade counts from the
  tick the session first sees the load changed (0.2 s by default), so a window that asks every
  frame and an agent that asks late find it under way or over; the first ask takes the target.
- **Who starts an engine is data**: `driver` (the default: it runs from the moment a driver
  sits in the driver's seat until the seat is left; the starter then, the shutdown as it
  stops; never for an engine the run meets already running) or `run` (the first tick of a run
  to its last). The loops rise under the starter over a second and fall at a stop over the
  fade time.
- **The tyres sound by the ground and the speed**: a loop names the `surface` of the wheels it
  is heard on or none (the one heard on every surface no other loop names); its share is the
  wheels on the ground on its surface over all, times the speed's share of `full_mps`.
- **Where it sounds from is data**: `position` in the entity's own frame (a metre up by
  default); the place of a named node of the model is not resolved here, and follows the node
  resolver of the hit zones when both are merged. The rule of every sound applies from there
  (distance, the air, the solids in the way, above the world's threshold), and what is heard
  left the engine `distance / 343` seconds ago: four seconds of each engine's speed and load
  are kept. From a seat inside, the engine and the tyres pass through the cabin's low-pass, at
  its volume, with no distance and no side between.
- **The state is asked, not pushed**: `audio.vehicle.state {entity?, at?, facing_deg?,
  seated_in?}` lists every vehicle of the running world with a `sound` block, each loop's
  gain, pitch, level at the ear, low-pass, side and bus, and the one-shots on their way with
  the moment each reaches the ear. A window follows it every frame; a headless agent reads
  it; the tests need no audio device. The window plays each loop as a voice that stays while
  it is silent, so it does not start over when the engine is heard again.
- **The files are the packs'**: read through the layered sound catalog as a music track is,
  and an export with its assets carries them with their records. The repository holds no
  engine loops: the tests synthesize theirs, and a pack records its own, CC0 or CC-BY, with
  each file's licence, author and source recorded (2026-11-18).

Why: the state hash is the oracle (rule 3) and a listener's ears are not the world (the
mixer's decision); whatever the engine knows an agent can ask for (rule 4); units are not
assumed (rule 8): rpm, metres per second, decibels at 1 m, seconds; mechanisms in the engine
and things in packs (rule 16): the crossfade, the load and the arrival are the engine's, the
recordings are a pack's.

Out, and left to a game that asks for it: a blend of more than one recording per speed by
the load, a transmission whine, a turbo, brakes and damage heard, the Doppler of a passing
vehicle, reverb.

### 2026-12-07: A rule may run `body.teleport`: the reset key of a pack's game is a script

Ridgeback Run (`examples/ridgeback-run`, the game of M4 vehicle dynamics step 5) puts the car
back on the road when the player presses R: at the spot before its last gate, standing still,
for ten seconds of penalty. That is a rule of the game, so it is a trigger on the `reset`
action whose script does it, and the script needed one command no rule could run:
`body.teleport {still: true}`.

- **`body.teleport` joins the commands a rule may run** beside world commands
  (`TRIGGER_PLAY_COMMANDS` of `triggers.rs`: messages, timers, animations, music, sounds,
  effects, `vehicle.enter`, `vehicle.exit`, `ai.drive`, the records). Chosen over a command of
  its own for a reset (`vehicle.reset`): where the car goes, how it faces and what it costs are
  the pack's to say, and the teleport already did what is needed between two ticks. What stays
  out is the flow of the session itself: starting and stopping the simulation, saving and the
  files.
- **One list names them twice.** The same list says what a trigger's `do` may run at run time
  and writes the sentence with which `script.add` refuses a step (`rule_commands()`). Before,
  the sentence was written by hand (`scenario_cmds.rs`), so it could name other commands than
  the check allowed: a command added to the list was still refused by the sentence meant to say
  what a rule may run.
- **A document keeps its text.** Nothing changes for a world that runs no teleport from a
  rule: no hash moves.

### 2026-12-07: A character can be hidden: the unseen driver of a car

A character without a model is drawn as a capsule. The driver of Ridgeback Run sits in a car,
and the engine has no pose for a seated character (`design/physics.md`, *Seats*): a capsule
standing in the car where a head should be was worse than no driver in the picture.

- **`visible` on the character** (`Character.visible`, true by default and written only when
  false, as the other `visible` flags are), and `entity.set {visible}` sets it for an entity
  that has neither a model nor a shape. Before, the command refused such an entity: it had
  nothing to show or hide. Chosen over a model for the driver (it needs the seated pose the
  engine lacks) and over a tag or a layer for "not drawn" (a flag of the component is what the
  other pictures have, and the renderer asks one place).
- **Hidden is not gone.** A hidden character walks, collides, sits in its vehicle, is followed
  by the camera and is the HUD's player: only the picture leaves it out. A character with a
  model is not touched: its model's `visible` is what hides it, as before, and no capsule takes
  the model's place.
- **No hash moves**: a document that hides nobody keeps its text, and the flag is not state the
  simulation hashes.

### 2026-12-08: Any entity can belong to another; a body and a character carry their children, and below them a child holds no collider

**Decided 2026-12-08 by the orchestrator** (roadmap item *any entity can belong to another,
and moves with it while the world is played*; it lifts part of the refusal of 2026-11-29
above, *Rigid bodies stand on the entity's base*). Until now only a prefab's child had a
`parent`: `entity.add` could not place an entity below one, no command made an entity that
exists belong to another, and the simulation never moved a child. So a body above children
was refused, and a walking character left its children where they stood.

- **The rules of a prefab's child are the rules of any child.** `entity.add {parent}` places
  in the parent's frame (`position` as a child's `offset`: -Z forward, +X right, metres, the
  parent's scale; `at`, `span` and `offset_m` are errors with it).
  `entity.attach {id, parent, keep_world? = true}` makes an entity that exists belong to
  another: it keeps its world pose, or with `keep_world: false` takes its `position` and
  turn as its place in the parent's frame. `entity.detach {id}` makes it stand on its own,
  where it is. It moves with `entity.set`, is removed with its parent, is at most 16 levels
  below the root, is never below itself, and leaves a slot before it is attached. Each is
  one undo step, and on the running world a whole take-over (a parent changed is no change
  of a listed field).
- **While a simulation runs, a mover carries its children.** A mover is an entity with a
  `body` or a `character`. After the movers of a tick stepped, and before the launchers
  fire, every child of a mover is placed at its place in the parent's frame, level by level
  and in id order, with the document's own maths (`gamecraft_world::hierarchy`), so the tick
  and `entity.set` agree to the bit. A child that moved itself keeps what it walked, on the
  platform. A prefab's child that stands where its prefab puts it is carried as that child
  and stays derived data. A door is no mover: its children stay, as before.
- **What a child of a mover may be.** A rigid body is never a child (as before: the physics
  moves it). Below a rigid body or a character a child holds no collider: a solid `shape` or
  a solid `model` would be a collider where the mover is moved, and would shove the body or
  stop the character (the review's finding, kept). Below a rigid body a child is no
  character: it rides in a seat or stands on the body. The rules are checked on the entity a
  command changes (`entity.attach`, `entity.add`, `body.add`, `prefab.spawn` with a body),
  the sentence names the mover and the child and says what to take off.
- **The state hash gains a section of its own.** After the doors' section the carried
  children are hashed under their own mark (`HASH_MARK_CARRIED`): a world without a child
  below a mover hashes as before, and no pinned hash moved. The document is untouched while
  the world plays, as for anything else the simulation moves.
- **One tick late for what met before.** The carry runs after the bodies and before the
  shots of the tick, so a ray or a round of this tick met a carried solid where it stood
  after the tick before. Carrying before the bodies instead would have moved a child of a
  body the body was about to move again.

Why: rule 6 (a running world takes the same commands, and what belongs to an entity belongs
to it while it plays), rule 2 (the parent is the document's; a child's place is derived from
it and the parent's pose) and rule 3 (id order, level by level, the document's maths; the
hash is the oracle). The refusal of 2026-11-29 was right about the collider and went further
than it needed to: a child that holds nothing the simulation meets has no reason to stop a
body above it.

Out, and left to a game or a pack that asks for it: a child with a dynamic body of its own
that follows a parent by a joint (`joint.add` between two bodies), a collider that is
carried (a lift's platform is a body of its own with a joint), the pitch and roll of a
character's children, a door that carries its children, and a carried child seen by the
queries of the same tick.

### 2026-12-08: A carried weapon's frame follows the stance: where the body carries the weapon, and level with the bore when it lies

Decided by the orchestrator, closing the item open since 2026-12-03; built in `feat/weapon-stance`.
`design/stance.md`, *What the posture changes*; `design/held-weapon.md`, *Lying*;
`design/clips.md`, *The first person*. Realism first: the parts leave where the weapon is drawn.

- **The weapon keeps its place relative to a standing body's eyes.** `parts::carried` starts
  from the frame the entity gives the weapon (`parts::weapon_of`: its own, or the attachment's
  place on it), where a picture draws a body standing tall, and moves it by how far the
  posture's eye is from that body's (`Posture::eye`). A body crouched, on a lower notch or
  leaning carries its sockets as low, or as far sideways, as its eyes; its turn is not changed.
  The shot's origin already did so (`combat::muzzle`); the ports now agree with it.
- **A body that lies brings the port level with its bore.** By the share it lies
  (`Posture::lying`: 1 from prone's highest notch down, 0 from crouch's lowest notch up, by
  `upright` between), the frame is lifted from the socket's height to the bore's the shot
  leaves from (`combat::lower_to_bore`: the eye, `sight_height_m` lower with a sight). Chosen
  over keeping the height under the eye: a lying body rests its weapon with the sight at the
  eye, as the first person's picture does (`held-weapon.md`, *Lying*), and a port kept at a
  standing body's height under a lying body's eyes would be under the ground.
- **The socket the part leaves from, not the model's origin.** A model's origin is where its
  maker put it (on the grip, on the ground under a stand); the port is a hand's width from the
  bore of any weapon, so the port is brought to the bore's height.
- **A body standing tall is bit for bit as it was.** The default posture (standing tall, not
  leaning, the head straight) gets its frame back untouched, and what is not a character (a
  launcher on a mount) never moves. The four hashes of a run with loose parts pinned in
  `crates/gamecraft-sim/tests/it/parts.rs` are of standing bodies and do not move.
- **One place for the numbers.** No height of the crouch or of lying is written twice: the
  frame is worked out from `Posture::eye`, `Posture::lying` and the launcher's
  `sight_height_m`. The window's `rig::lying` (the share its first person lifts a lying body's
  weapon by) is `Posture::lying` since this day, where it was the same sum written again.
- **The frame moves continuously.** It is a function of the posture, which moves at its
  bounded rates, so it never jumps. For the engine's character going from standing tall to
  prone the port moves at most 5.5 cm a tick while the body is more upright than the highest
  crouch (its eye at `RISE_FAST_PER_S`), and below that its eye 1.2 cm, its reach 3.6 cm and
  the lift 1.5 cm a tick.
  `the_carried_frame_follows_the_body_down_without_a_jump` shoots every few ticks on the way
  down: the first case leaves from the standing port, the last from a lying body's, and no two
  cases in a row leave more than half a metre apart.
- **The handover reaches a body that crouches or lies.** `HANDOVER_MAX_M` stays half a metre
  and keeps its meaning: one weapon at two places a hand's width apart. With the two frames
  agreeing, the port of the weapon as the first person draws it and the port where the
  simulation has it are 14 cm apart for the engine's crouched character and 16 cm for a lying
  one, against 14 cm at the hip standing (measured on the GPU the tick after the shot); before,
  0.6 m to 1.25 m. The lying 16: the example weapon declares no sight, so the view rests its
  default sight line, 7 cm over its origin, level with the eye, and draws its port 9 cm over
  the simulation's, which is level with the bore; a weapon that declares its sight 18 cm over
  its origin has its port 2.5 cm under the eye, 14 cm (`held-weapon.md`, *Open*: the held
  view's sight line). So the case is drawn out of the drawn weapon's port for a crouched or
  lying body too (`render-fp-loose-crouched.png`, `render-fp-loose-lying.png`, 2.4 as wide as
  high: beside the eye the weapon hides the case until it is at the edge of a picture 16 by
  9). Further apart than half a metre is what it always meant: not the weapon as drawn. A
  pack whose socket sits as low as a real sling carry (half a metre under the eye) puts a
  crouched body's two ports at that limit; the engine's example puts its chest socket at the
  eye.
- **Hashes.** A loose part's pose is in the state hash, so a run that fires from a body that
  is not standing tall, or drops its magazine there, ends on another hash than before this
  day: on purpose, and the reason the item was the developer's to settle. No scenario the
  repository pins fires from such a body, so no pinned hash moves.

Why: the world document is the source of truth and the stance is in it (rule 2); the same
world and the same inputs give the same parts (rule 3: the frame is a pure function of the
posture, `f64`, no new map); whatever the engine knows a picture and an agent see the same
way (rule 4): before this day a third-person picture showed a crouched body's cases leaving
the air above its weapon; units are not assumed (rule 8): metres, from the document's own
heights. Out, and left to a game that asks for it: a turn of the weapon with the stance (the
simulation keeps nothing that says how the hands hold it), and a pose per stance of the third
person's rig read back into the simulation.

### 2026-12-08: Water is a medium to a round: the air's drag law in the density of water times a tumble, spent under 30 m/s, and off the surface under 7 degrees

The open item of `design/water.md`, *projectiles slow down and lose their way in water*, built
in `gamecraft-sim` (`design/ballistics.md`, *In water* and *As built: rounds in water*).

- **Where a round is under water is the `water` component's rule, and no second one.** Under
  the level of an area that covers the point, where the ground lies below the surface: what
  `query.ground` answers, as `Waters::submerged` says it of a round, beside the `crossing`
  the splashes already used. A substep of a round's way is cut where it meets the surface, and
  each stretch flies in its own medium. Chosen over a lookup of the sea level or of the
  renderer's water: the document is the source of truth (rule 2), and a world where no round
  meets water flies by the same `advance` as before, to the bit.
- **The drag is the air's law with 1000 kg/m3 in the place of the air's density, times
  `WATER_TUMBLE_DRAG` (5).** A rifle round is not stable in water: it tumbles within some
  10 cm, which is several times the drag of its point. With the drag of the point alone an
  M855 at 922 m/s would still go at 325 m/s after its first substep, and be spent 6 m down
  (the M80, 8); with 5 the round of G7 135 kg/m2 is spent 1.0 m under the surface and the
  7.62 mm M80 (G7 179) in 1.4 m (a probe of the closed form at the engine's step,
  2026-12-08). Public sources put a .30-06 M2 ball, fired straight down, as spent and safe
  within 3.5 to 4 ft of water and within 2.5 ft at 30 degrees (Hatcher's *Notebook*, as
  frfrogspad.com quotes it), so 5 is the low end of what the reality gives, a band and not a
  measurement of one round, chosen so that a swimming character is out of a rifle's reach from
  the bank and a round is never seen to drift on for minutes under water. A pack that needs
  a round of its own tumble may name one later.
- **A stretch in water is integrated in closed form**, quadratic drag over a stretch
  (`v' = (v + g dt) / (1 + k |v| dt)`, the way covered `ln(1 + k |v| dt) / k`), because Heun's
  step is not stable where `k v dt` is 9 at the muzzle. In the air nothing changed: the
  substep is the same function as before, bit for bit.
- **Spent under `WATER_SPENT_MPS` (30 m/s)**: a round slower than that, at the end of a
  stretch under water, ends its flight there with a `spent` event and no hit. 30 m/s is about
  a thousandth of the energy an M855 leaves with: a round of a few grams carries no more than
  a couple of joules there. Chosen over letting the
  round sink on: it would fly at the pace of its fall for as long as `max_flight_s`, in a
  place nobody sees, for a hash that moves on a round that is out of the fight.
- **The critical angle on water is 7 degrees** (`WATER_RICOCHET_DEG`, between the path and the
  surface): Burke and Rowe, *Bullet Ricochet: A Comprehensive Review*, Journal of Forensic
  Sciences 37(5), 1992, give 6 to 7 degrees for water. Under it a round skips off with its
  speed, turned by the same seeded scatter as a ricochet, and leaves at
  `WATER_RICOCHET_TURN` (2) times the angle it came in at: Di Maio, *Gunshot Wounds*, gives
  two to three times the impact angle. What the splash it throws costs the round is not a
  number the sources give, so the engine keeps all of its speed; it has lost its stability,
  as after any bounce, which costs far more. A round that has been turned by as many surfaces
  as a round may be turned by goes in.
- **Said, not hidden** (rule 4): `spent` `{projectile, shooter, target (the water area),
  point, speed_mps, medium}` after the `splash`; `medium: water` on a `hit` under the surface
  and on a round in flight under it in `sim.state`; a `ricochet` off water has the water area
  as its `target` and names no material, and raises no burst of its own in the window: the
  splash beside it is what it throws up.

Why: the state hash is the oracle (rule 3: the same shot into water ends on the same hash),
whatever the engine knows an agent can ask for (rule 4), units and named constants (rule 8),
and a capability belongs in the engine, in its general form (rule 16): no round is named.

Out, on purpose: sight under water (rays and lines of sight pass through it unchanged), a
spent round that sinks or rises by its buoyancy, a round that yaws in water by a number of its
own card, the sound of a round under water, and a mark where one skipped off.

### 2026-12-08: An attachment declares three factors of its weapon (recoil, sway, aim zoom); they multiply in the order of the tree, a world without them keeps its hashes, and the zoom goes through the tangent

Roadmap M3 item 14 (`design/attachments.md`, *What an attachment changes about its weapon*).
Decisions:

- **Three factors, each where the simulation already computes one thing.** `recoil_scale`
  (0.1 to 10: the kick of each shot of the launcher of the entity it is mounted on),
  `sway_scale` (0.1 to 10: the wander of the sight line of whoever shoots that launcher) and
  `aim_zoom` (1 to 50, a lens's range: the magnification of the aim while the shooter aims).
  Why no more: anything else a mount changes (its accuracy, its zero, a bipod's stance rule)
  has no single place in the simulation yet and would be a second mechanism per mount; each
  comes when a pack needs it, built there.
- **Factors multiply, in a fixed order.** Each mount, then what is mounted on it, in the order
  of the file, starting from 1 (`gamecraft_world::Factors::of`): the bits of a product depend
  on its order, and the state hash is the oracle (rule 3). `silences_db` stays a sum of
  decibels, as it was. A declared number that is not finite or not above 0 is skipped, so a
  world built in code cannot poison a shot; the document refuses it by field name, the
  commands by parameter.
- **Scaled after the draw, in the amplitude, never below 5 degrees.** The kick is multiplied
  where it is stacked, after the draw of `kick_of`, and the sway in its amplitude: `x * 1.0`
  is `x`, so no pinned hash of a world without such a mount moves and the recovery stays the
  launcher's. The zoom narrows the aimed field through the tangent (`2 atan(tan(half) / (1 +
  (zoom - 1) x aim))`), as a lens's magnification does (2026-12-04), over the field the aim, a
  lens and the focus left, and never under `FOV_MIN_DEG`. "A quarter as wide" is a quarter of
  the tangent (16.95 degrees of the 61.6 an aim leaves: an object four times the pixels), not
  a quarter of the degrees (15.4 would magnify 4.55x at the centre).
- **Whose weapon.** The tree is that of the launcher that acts (`Sim::launcher_of`'s rule):
  the mounts on the shooter's own `model`, those on the `weapons` slot in its hands, or those
  on the `model` of the kit item it holds; a gunner serving a ring mount has none.
  `Sim::weapon_factors` reads the document every time it is asked: a mount added, swapped or
  taken off while the world plays counts from the next shot, the next tick's sway and the next
  frame. No state, nothing to hash.
- **Answers.** `sim.state` and `entity.get` carry `attachment_factors {recoil_scale,
  sway_scale, aim_zoom}` only while a mount declares a factor; `entity.get` says of a weapon
  asked by its own id what the mounts on its model declare, combined, playing or not.
  `attachment.add` and `attachment.set` take the three (`null` on `.set` takes one off), every
  answer about a mount says what it declares, and the file writes them only when set.

Why: rule 3 (the same world and inputs give the same bits: the order is fixed and a factor of
1 changes none), rule 4 (whatever the engine knows an agent can ask for: the combined factors
are in `sim.state` and `entity.get`), rule 6 (the same commands on a running world: read
live), rule 8 (shares and a magnification, named with their ranges), rule 11 (each behaviour
has a test, red before green).

Out, and left open (`attachments.md`, *Open*): a suppressor on a kit weapon's model or on a
`weapons` slot does not silence today (`sound::shot_level_db` reads the shooter's own `model`
only); the eyepiece's picture through an `aim_zoom` mount whose model declares no lens.

### 2026-12-09: A steering is a state the tyres' self-aligning moment moves once the driver lets go, a wheel the handbrake holds slides as a whole, and no pinned hash moves

Vehicle dynamics step 8 (`design/vehicle-dynamics.md`, *Step 8*): the two items step 2 left
open. In `gamecraft-world` the data (a wheel's `pneumatic_trail_m`, the `steering` block's
`inertia_kg_m2` and `damping_nm_s`), in `gamecraft-sim` the model (`SteeringModel`, the slide
of a contact the handbrake locks), in the engine the commands and the catalog.

- **`steer` 0 with a `steering` block means *let go*; until today it meant *back to the centre
  at the block's rate*.** The angle of the steering wheels and how fast it changes are the
  steering's state, moved every substep by the moment of each steering wheel's tyre (its trail
  times its sideways force) against the block's `inertia_kg_m2` and `damping_nm_s`. Chosen over
  keeping the block's return rate and adding the moment on top: two models of one motion
  cannot both be right, and a driver who lets go of a wheel gets the tyres' moment and nothing
  else. What is lost: a steering that centred itself at a standstill; a driver who wants the
  wheels straight asks for it. A vehicle without the block is as it was, to the bit.
- **The defaults: a trail of 0.08 of the wheel's radius, 4.29 kg·m², 200 N·m·s, 5 N·m of
  friction.** The trail is a wheel's field now (0 to 5 m), and its default is where step 4 put
  it: an estimate of this repository, of the order public references give a road tyre (35 mm
  at small slip angles); that it is greatest at no slip and falls to nothing at the peak of the
  sideways force is Milliken and Milliken's (1995, chapter 2). The inertia is two of the
  default wheels as discs. The damping is about critical for the default car (2.5 kN·m per
  radian of steering on 4.29 kg·m²: 205), so it comes home without weaving; on the sprint's
  5.5 t 4x4 (13 kN·m per radian) it leaves a damping ratio of 0.4: its steering is home in a
  second and a half and no more than half a degree past the centre. A pack tunes it. The
  friction is there so that a steering that drives straight with the hand off keeps its hash
  to the bit and one that has come home stays there.
- **Under walking pace a steering let go of stands.** Below 2 m/s over the ground the tyres'
  moment does not move it, in angle or in rate. A settled tyre keeps the sideways wind-up of
  its body's bounce until it has rolled a relaxation length or two, and that wind-up (200 to
  400 N on each front tyre of the 4x4 at rest) turned the released steering all the time the
  car stood: it ended at 3.8°, crept and veered. The moment grows with the square of the
  speed and is little at a crawl, where a driver turns the wheel by hand.
- **A wheel the handbrake holds slides as a whole, and only that wheel.** Step 2's friction
  ellipse left a locked wheel 0.79 of its load to hold a turn with (measured), so the
  handbrake barely swung the nose: a turn at 15 m/s with the wheel at a third went 68° in a
  second and a half with the steering alone and 73° with the handbrake (a Python twin of step
  2's model). A locked tyre's force is the sliding friction
  along the way its contact slides, so a wheel the handbrake holds, whose rim turns under a
  quarter of its contact's speed, and whose contact slides faster than 0.5 m/s, gives the
  curve's force at full slip times the sideways share of its slide (0.09 of the load when it
  slides lengthways; all it had when it slides sideways only); its lengthways force is as it
  was. Chosen over the same rule for every locked wheel: the driver of Ridgeback Run's pinned
  lap brakes in its corners (53 of 933 input records, 41 of them steering), and a general rule
  moved its hashes for a change that scene never asked for. The two floors are there for a car
  parked on a slope with its handbrake on: a tyre that hardly moves holds as a spring does,
  and under a tenth of a millimetre a second exactly so, or the car does not hold to the bit.
- **The fence is the spring's.** The aligning moment of the tyres is a spring on the steering's
  inertia and the damping a damper; a steering too light for them at the vehicle's
  `wheel_substeps` is refused naming `steering.inertia_kg_m2`, the least inertia that stands
  and the substeps that would do, as a strut too stiff is (2026-12-05).
- **The name stays `aligning_torque_nm`.** The brief's `aligning_moment_nm` was not adopted:
  the reading has had its name since step 4 and renames break readers for nothing.
- **Hashes: none moves.** The steering's rate is hashed under the steering's mark, and only
  while it turns: a world without a `steering` block, or with one whose wheels stand still,
  hashes as before; no pinned play uses the handbrake. A new scene, `handbrake-turn` of
  `gamecraft-wasmcheck` (two cars turn for a second and a half, the one on the handbrake
  further by 48.6°; the other car's steering comes home once let go, within 3°, and reads
  0.03°; both stop), pins the step natively and in wasm.
- **Not in this step, and said so in the design.** Caster's mechanical trail, which a real
  steering leans on at full lock where the tyre's own moment is small; the steering column and
  its ratio; a wheel the service brakes lock, which keeps the ellipse's sideways force.

Why: rule 3 (the step is a fixed order of sums and portable powers, and the state hash is the
oracle: pinned natively and in wasm), rule 4 (`steer_deg`, `aligning_torque_nm` and the tyre's
trail are read; the refusal names its field and the way out), rule 6 (the block is set while
playing, and the fence speaks in `problems`), rule 8 (the trail, the inertia and the damping
have ranges and named defaults), rules 11 and 12 (each behaviour has a test that failed before;
a hostile number is refused or ignored, never a panic).

### 2026-12-09: A body down and alive breathes and a revived one gets up on the picture's clock; the simulation keeps the tick it came up in, out of every hash, and a dead body's clock stands still

Roadmap item M6, *What a character down and alive looks like, and getting up* (the open item
of `design/ballistics.md`; `design/animation.md`, *Down and alive, and getting up*). A
character at health 0 looked the same whether it was dead or down and alive on its clock, and
a revived one was upright again in one tick. Decisions:

- **Made by the engine from the skeleton, not an asset.** A breath is one turn of the ribcage
  (about the body's forward axis through the joint at the middle of the spine, from the
  shoulder line down to the pelvis: `spine_03` on the canonical body), by the angle that lifts
  the base of the shoulder line 2 cm at the character's size, fifteen times a minute; a small
  movement is a forearm's swing from its elbow or a turn of the head, one every seven seconds
  of 1.4 s. Why no clip of the engine's own (the decisions of 2026-11-29 on captures stand):
  the pose of a seat is made the same way, and no file under a licence the engine may ship has
  a wounded breath. A file may say it with a clip named `down` instead, read by name and
  played looped over the whole body; the engine's mannequin has none, so that road is
  untested in a picture.
- **Which body moves, how and when is a hash of the entity's id and the time**
  (`gamecraft_math::noise` at a lattice node: the id for where a body's breath starts, the
  number of the period for its movement), never a random source: the same body at the same
  time always moves the same, and two bodies down together do not move as one. Rule 3 on the
  picture's side: nothing is hashed and nothing reaches the simulation; the clock is the
  picture's (`time_s` of the frame), so a still at a time and the frame at it agree.
- **The host says which it is** (`BodyMotion::life`: up, down and alive, dead, or up again
  since a time), from the simulation's record (`Sim::downed`, alive while it is not dead in
  it) and the world (`Entity::is_down`), never the renderer asking the simulation: rule 9, as
  the seat is handed over. The world's word stands over the record: a character the world
  shows up does not breathe, one it shows down does not get up. So a revive done in the tick
  of the down (the world shows it down that frame) lies one frame and rises the next, and a
  world without the block, where 0 is dead at once, reads as dead.
- **A dead body does not play on.** Until today the mannequin's `prone_idle` (animated: its
  spine and head sway over four seconds) played on a corpse. The renderer now steps the
  locomotion of a body the world shows down, that is not down and alive, with no time: the
  pose it had is held, bit for bit from frame to frame. A body down and alive keeps its clock:
  its prone idle plays under the breath. Chosen over a still stance pose because a pack's
  prone idle is where its own lying is, and a corpse frozen in the pose it died in is right.
- **Getting up is one screw motion**, over `GET_UP_S` (1.5 s), eased in and out: every joint's
  local transform blends from the pose the body was last drawn lying in to the stance it is in
  now, and the pelvis is carried from where it lay to where it stands by the one helical
  motion that takes the one frame to the other, which for a body on its side is a swing up
  about a line by its feet (the turn that rolls it off its side and the turn that stands it
  up are one, about a diagonal). Why not a line (the instance's place lerped): a body is
  rigid; the line would stretch the legs' bones or slide the feet, the screw keeps every
  length and keeps the feet by where they were. Why not a clip: no `get_up` clip exists under a licence the
  engine may ship, and one with root motion needs the instance to follow it, which is a
  mechanism for when a pack brings such a clip. The 1.5 s is the picture's own lag behind the
  simulation, which has the character up from the tick of its revive: short, so that the two
  are not long apart (a shot at it in that second and a half lands on a body still rising).
- **The simulation keeps the tick a character came back up in** (`Sim::up_since_tick`), made
  by a revive and by a command that gives a character down and alive its health again, kept
  half a minute, gone when it goes down again, never made for the dead a command raises (they
  did not get up from lying alive). Why in the simulation and not read from the events: a
  host that joins late, or a window that did not see the event, would have nothing to go by.
  **In no state hash:** nothing in the simulation acts on it, the `revived` event and the
  journal say the tick, and a record in the hash would move every pinned hash of a revive for
  a picture's sake. A unit test clears the record and finds the same hash; the wasm-hash job
  of the full gate found every state hash the same, natively and in wasm. One pin of a
  state's *text* moved on purpose: the wasmcheck scenario `revive-downed` hashes the
  `sim.state` of the revived and the dead, which lists the tick (re-pinned 2026-12-09).
  `sim.state`, `sim.step` and `gm.overview`
  list it as `up_since_tick` while it is kept (rule 4: whatever the engine knows, an agent
  can ask for).
- **The first frame of getting up restarts the character's locomotion.** The blend goes to
  what the locomotion draws, and nothing of a state plays on the step it is entered (0.2 s to
  fade in, a picture's step cut at a quarter of a second): the full gate of 2026-12-09 found
  a revived body still lying three quarters of a second after it came up, in a still whose
  host had drawn no frame between. A restart leaves the stance alone from the first step; a
  crossfade asked for later, into a walk, is not cut short. Chosen over blending to the stance
  pose regardless of the locomotion: at 1 the get-up hands over to what the locomotion draws,
  and that must be the same pose.
- **What a still can do.** The renderer keeps the pose a body down and alive was last drawn
  in; a picture that never drew it lying (a still asked between the down and the revive, with
  no frame between) has nothing to get up from and shows the stance. Reconstructing the lying
  pose afterwards was not built: it would guess at a pose the picture never had.

Why: rule 3 (the same inputs give the same bits, here of the picture; no hash moves), rule 4
(`up_since_tick` in the state), rule 5 and 6 (an agent's still and a running world draw the
same), rule 8 (every rate, amplitude and time a named constant), rule 9 (the renderer reads
what the host hands over), rule 11 (red before green: the tests were committed first and were
red), rule 12 (no skeleton, a revive in the tick of the down, a time that is not a number:
nothing panics, nothing changes), rule 16 (a capability in the engine; a game's own `down` or
`get_up` clip is its pack's), rule 17 (the stills are the evidence of the full gate).

Out, and left open (`animation.md`, *Not yet*): getting up as it really goes (a roll on to a
knee, a push off a hand) is a clip or a sequence of poses for a pack to bring; a `get_up` clip
by name is not read; a still between the down and the revive shows the stance.

### 2026-12-09: A line of sight is shorter under water, by a clear-water distance on the `water`; nothing is seen through `visibility_m` of it, and no pinned hash moves

Roadmap M3 water (`design/water.md`, *Sight under water*; the open item of the water decision of
2026-11-26 and of *Rounds in water*). Decisions:

- **A field on the water, not on the seer**: `visibility_m` of the `water` component, metres,
  0.1 to 1000, default 10 (a clear pond; a murky river says less), an area's and a river's
  alike. Chosen over a turbidity per world or per character: clarity is a property of the
  water, one pack's river is another's pond, and a character needs no number to see through
  it. Written only when it is not the default, so every document made before is the text it
  was.
- **The metres of the way under the surface shorten the line, linearly**: each metre of a
  stretch under a water takes `1 / visibility_m` of the range from the line; the murk of the
  way is the sum over its waters; the share left is `clamp(1 - murk, 0, 1)`, multiplied into
  the visibility the leaves leave, per line (eyes, chest), for what a character sees, what a
  behaviour knows, `query.line_of_sight` and `gm.sight`. So nothing is seen through
  `visibility_m` metres of a water, whatever the range, and the eyes above a shallow pond meet
  no water. Chosen over an exponential extinction as for leaves and mist (a diver at 15 m in a
  clear pond is not half seen: a limit a player and an agent can reason with) and over a wall
  at the surface (a diver 3 m down is seen from the bank).
- **The same path both ways**, above to under and under to above, by one function over the
  waters of the running world (`gamecraft_world::under_water`) that reads where the way lies
  under water by the rule every reader already had (`surface_at`: the highest surface, over
  ground below it): exact for the flat surface of an area, station by station and by halving
  for a sloped river, as a round's crossing is. No second geometry.
- **Rays are not changed**: `query.raycast` passes through the surface, and the terrain, shapes
  and plants block a line as before.
- **A shot reveals its shooter through the murk** as through the leaves, while the water leaves
  anything of the line. Kept from the rule of 2026-11-28, where the flash is seen whatever the
  leaves: a flash is a light, and only water that lets nothing through hides it.
- **Hashes: none moves.** Nothing of it is stored, and only a behaviour's decisions can put it
  in the state hash: no pinned play has a behaviour looking under water (the water scenes of
  `gamecraft-wasmcheck` have none). A world without water, and a line that meets none, see as
  they did, to the bit. A new scene, `sight-water` of `gamecraft-wasmcheck` (a guard over a
  pond with a diver 3 m and one 15 m under water), pins it natively and in wasm. Tests: the
  metres and the murk in closed form in `gamecraft-world`, a
  guard and a diver at 3 m and at 15 m, a behaviour that notices the one and not the other, and
  two sessions of one play under water that hash the same, in `gamecraft-sim` and
  `gamecraft-engine`.
- **Not in this step, and said so in the design:** the light under water (a lamp, the night) and
  a line that bends at the surface.

Why: rule 3 (the share is `+`, `-`, `*`, `/` and `sqrt` over the document, and the state hash is
the oracle), rule 4 (`under_water_m` and `water` are read on `query.line_of_sight`,
`under_water_m` on `gm.sight`), rule 8 (a range and a named default), rules 11 and 12 (each
behaviour has a test that failed before; a bad value is refused naming `water.visibility_m`),
rule 16 (a capability of the engine, no water of a game named).

### 2026-12-09: A material says whether a plate of it spalls; the fragments leave the back of the plate by the fragment path, never with more energy than the round left in it, and a trigger waits for `plate_failed`

The brief's fourth plate request, left in *Open* by the entry of 2026-12-03: spall of a steel
plate, fragments forward of the plate into the zone behind it, and a trigger on `plate_failed`
(`design/ballistics.md`, *Spall*).

- **`spall` is the material's own block, not a fourth field of `wear`.** A plate throws off
  its back whether or not it wears: a steel plate that spalls loses little thickness per hit
  and does not fail as a whole, and a ceramic tile in a composite wears without throwing. Five
  fields, all required: a count (`fragments`), the mass and the speed of one piece, the
  half-angle of the cone about the round's direction (`cone_deg`) and how far a piece goes
  through tissue (`depth_m`). Chosen over a probability and a distribution: one block of
  tuning numbers an agent can read and set, as `wear` and `fragmentation` are.
- **The existing fragment path does it.** A piece starts just past the back of the plate,
  where the round's way meets it, is turned in the cone by the draw a fragment of a break-up
  uses (its own stream's label, forked by the round's id and its turns and the piece's
  number), and is walked by the same `walk_fragment`: the zone behind the plate and whatever
  lies beyond it take their share by every rule of a zone, and a piece meets no plate. That is
  what was missing on 2026-12-03 (fragments started in a body): a start point on the plate's
  back and an energy of their own. No new function class, so no wasmcheck scenario of its own;
  the scenarios of plates are pinned where they were.
- **Never more energy in all than the round left in the plate.** A piece has `1/2 m v^2` of
  the block or its share of what the round left there, whichever is less. Chosen over the
  block's numbers whatever the round: a round that barely slowed through a thin plate took
  little material with it, and a slow round through a tenth of a millimetre of steel should
  not throw 45 J of steel off 23 J of loss. The energy is not taken off the round's own
  account: what a round leaves in a plate is already lost to it (`E - E'`, or all of it when
  it stopped), so the spall is a share of *that*, and the body behind the plate takes it on
  top of the blow (stopped) or of the round that goes on (through).
- **Nothing is kept.** No state, no mark in the hash: a world without the block is met bit for
  bit as before, and the spall is in the hash only through what it cost the body. A `spall`
  event says it (once a round that met a spalling plate), before the `hit` of a round that
  stopped and after the `penetrate` of one that went through, as the events of the body come
  before the round's own.
- **A trigger waits for `plate_failed`, and for `spall`.** `{"event": "plate_failed", "who"?,
  "target"?}`: `who` fired the round that made the plate fail, `target` wears it. `plate_failed`
  was said once a plate already, so the trigger fires once. `spall` gets a trigger too, by the
  rule that whatever the engine knows is a condition a scenario can wait for.
- **`material.set` sets it, also while playing.** A game master makes a plate spall, or stop,
  between two shots; the document is untouched until the result is kept.
- **The starting table declares none**, so every file and hash is as it was; a pack's steel
  plate that spalls brings the block.

Why: rule 1 (a command sets the block, a trigger and an event read it), rule 2 (data in the
document, nothing derived kept), rule 3 (seeded draws from a labelled stream, a fixed order,
the same bits natively and in wasm), rule 4 (`spall` is an event with its numbers), rule 6 (set
while playing), rule 8 (five fields with ranges and units), rule 11 (closed-form tests: eight
pieces of 5.625 J on top of the blow of a stopped round; the cap binds on a plate a tenth of a
millimetre thick), rule 12 (a bad block is refused by name; a world built in code with one
throws nothing rather than dividing by zero).

### 2026-12-10: A wheel's strut is stepped once the tyres' grip is known; the load a turn or a stop moves is the closed form's, a car lifts its inside wheels where the closed form says, and the pins of four vehicle scenes move

The limit circle as an oracle (`gamecraft-sim`: `tests/it/limit_circle.rs`, 2026-12-09) found
the default car running wide on asphalt at 0.74 g with 1.42 times the rigid load on its outer
wheels. The cause is in vehicle dynamics step 2 (`design/vehicle-dynamics.md`, *Step 2*, *As
built*): in `VehicleModel::step_inner` the body's acceleration and its angular acceleration,
which every strut's equation takes for the wheel's mount, were summed from the forces and the
torques gathered before the tyres' grip was added.

- **The grip first, then the struts.** In a turn or a stop the grip is most of what the body
  feels sideways and lengthways, so each mount seemed to accelerate in a roll or a pitch that
  was not there, and its wheel took that for a force along its strut: `m_w (m_b h / I) (t/2)
  a`, 80 N per m/s^2 on each of the default car's wheels (464 N at 0.60 g). The wheel loop
  now runs after the grip loop, on the body's true acceleration. Nothing else in the order
  moved: the grip loop reads only the slip and the spin it writes itself, and the strut loop
  reads no steering.
- **What the step gives now.** The load a steady turn moves is `m (a + g sin(roll)) h / (2 t)`
  within 1 per cent above 1 m/s^2 (it was 1.19 to 1.21 times it), on asphalt and on ice; in a
  steady stop the front gains `m a h / (2 L)` within 1 per cent. On asphalt the car lifts its
  inside wheels at 8.64 m/s^2 (0.88 g) where the closed form puts the lift at 8.97, and at
  8.03 with wheels of 8 kg where it puts 8.23; before, it was wide at 7.26 (0.71 of the
  closed form), and the light wheels, with less of the false force, went further than the
  heavy ones, which the statics do not allow. On ice nothing visible moved: 1.12 m/s^2 against
  a closed form of 1.11.
- **The bands go.** `ASPHALT_REACHED` and `LIGHT_REACHED`, kept on 2026-12-09 for the
  limitation, are replaced by the oracle: the highest steady lateral acceleration is the
  closed form's within ten per cent on both surfaces, and the transfer has an oracle of its
  own (red at 21 per cent off, green within 2).
- **Hashes: four scenes move, pinned anew here, natively.** `vehicle-suspension-drop`,
  `vehicle-soft-ground` (one reading with them: a millimetre more of rut under the fourth
  wheel where it stopped, 30 for 29), `vehicle-drivetrain` and `handbrake-turn`. Only the pin
  of tick 0 is that of before in each; every reading they assert still holds.
  `vehicles-straight-turn-stop`, `vehicle-seats`, `vehicle-slope` and `vehicle-damage` kept
  their hashes. The two plays of Ridgeback Run move as well, and the recorded laps of its car
  no longer won: a stop now dives as it should, and the driver of those laps brakes in its
  corners (53 of its 933 input records, 41 of them steering, as counted on 2026-12-09), so on
  gravel the rear lets go: the recorded dry lap spun in the braking turn into the hollow (its
  heading swung 338 degrees where the road turns 27), took 16 s backing out, and was still
  open at 97 s.
- **The car of Ridgeback Run is retuned, and its laps recorded again with the same driver**
  (`tools/drive.py`, pure pursuit and slowing for the corners ahead): brake bias 0.6 to 0.86
  and the tyres 190 to 150 kPa, the pack's numbers in `tools/car.py`, not the engine's
  defaults; 94.0 s dry and 116.6 s in the rain, for 95.0 and 115.5, all eight gates and no
  penalty. On the review of the fix: an example a player drives should not spin under
  ordinary trail braking, and the laps first recorded again on the untuned car (117.5 s dry,
  139.3 s in the rain) spun in the hollow. Measured with 26 s of the same driver through the
  hollow: the heading swings 28.2 degrees there dry and 23.7 in the rain, under the 30 asked
  (the road's own turn is 27; the spinning lap: 338), and so does it for every neighbour of
  the tune (bias 0.84 to 0.88, 140 to 170 kPa), which matters because the driver's on-and-off
  control either catches this car in that bend or does not: a bias alone passes from 0.78
  dry but slides at 0.84 and runs off the road from 0.88, and in the rain it slides up to
  0.85. The tyre is a second spring of air, and the softer one keeps its patch on the bumps
  of the descent; the front now locks first, so the car runs wide, which a driver catches.
  A bias of 0.70 on the same tyres also passes the hollow but runs off the road further on,
  in the dry lap. The plays end at 97 s and 118 s; the pins of the two plays, of the clock
  lost and of the rolled loss (`tools/pin.py`) move with them.
- **Chosen over** leaving the order and subtracting the grip's share in the strut's equation:
  the same numbers, two places to keep equal.

Why: rule 3 (the same order of sums everywhere, the state hash the oracle: the pins move once,
with the reason), rule 11 (the oracle stayed an oracle: the bands it could not explain were
kept until the cause was found, then replaced by the closed form), rule 12 (no path was added:
the loops were reordered).

### 2026-12-10: Streaming keeps the picture resident, never the simulation

The roadmap's *streaming cells near the player in the renderer and the simulation* is split in
two, and the simulation's half is closed: **the simulation stays authoritative over the whole
document** (`design/streaming.md`). It was settled before the first step was built, and the
step follows it.

- **Nothing of streaming reaches the document, the journal or the state hash.** The same
  world and the same inputs hash the same on every host, wherever a viewer stands and whether
  anybody looks. A server holds everything: it has no viewer. A world too large for that is
  not made playable by streaming, and how it could be is not decided here.
- **Streaming decides what a host keeps drawn and resident.** Step 1 (built): the renderer's
  scene holds only the entities (plants are entities) of the cells within a radius of the view
  and only the terrain chunks they touch; the followed character, the environment, the lights,
  the sea and the endless ground stay whole. Step 2: a client's resident set, built
  2026-12-11 (*A client keeps the records of its resident cells*, above).
- **The rule lives in `gamecraft-project`, beside the cells it names**, not in the renderer
  and not in the simulation: a cell enters when its nearest point is within `radius_m` (2000 m)
  of the view and leaves only beyond `radius_m + band_m` (200 m more), nearest first and as
  near as each other by x then z, with `cells_per_frame` (16) a live frame and every cell at
  once for a picture. Chosen over an entity's distance from the view (the rule the network's
  relevancy uses): the files are cells, a client's resident set will be cells, and one rule
  for both ends of a picture and of a link. Chosen over the cell's centre: with the nearest
  point nothing within the radius is ever missing.
- **A host that never says where it looks never streams**: before the first view everything is
  resident, as it always was, and no existing host changes behaviour.
- **A change of the resident cells is a whole build of the scene** in step 1. Accepted for
  now: at a walk it is one build per cell crossed; making a build incremental is step 2.

Why: rule 3 (the hash is the oracle, and a hash that moved with a viewer would make a replay
a different run), rule 4 (`view.streaming` reports the resident cells and what the last build
kept, as JSON), rule 6 (the command works while a world plays, and touches no document), rule
8 (metres, named constants with ranges), rule 11 (the resident set of a camera path against a
closed form; a small project's picture the same streamed and not), rule 13 (no VisionCraft type
in the streamer's interface), rule 18 (work counted: a frame costs at most one build, a
character that walks costs no walk of the world).

### 2026-12-11: A project opens in two steps, and the host takes the second itself

The step-2 bullet *Opening from the cells' files* of `design/streaming.md` is built as two
steps of one open (`project.open` with `near: [x, z]` and `radius_m`, 2000 m). The simulation's
half of streaming stays closed as decided the day before: a host that plays still needs the
whole document, and the document is the small part of a world.

- **The cells round the view are read first, nearest first, by the streamer's own rule.**
  `cells_round` is `Streamer::update`'s entering half with no band, so what is drawn and what
  is read follow one rule, in `gamecraft-project`. Which world opens and the side of its cells
  are known from the `pack.json` and `world.json` files alone (`Project::opening`), so the
  grid is known before any cell is read. Chosen over reading the files in the order they lie
  on disk: the first picture would wait for every cell.
- **The rest is read before any command but a picture, and the host does it, not the caller.**
  A picture (`view.render`, `view.screenshot`, `view.streaming`) is drawn from the cells read
  so far; every other command first reads the rest and opens the project whole
  (`Project::load`), then runs. Chosen over a world that stays partial until the caller says
  `project.complete` (as `cells` does): a caller that forgot would play or save a part of the
  world, and the pin of that error is a state hash that depends on what was read.
- **Nothing but a picture runs on the part.** So no edit is made on it, nothing is lost when
  the whole replaces it, and a save of the completed project is byte-identical to a whole
  open's (a test). A runtime id is an entity's place in the resolved order and the cells unread
  hold places, so a picture taken from the part refuses an entity named by id, naming the
  parameter: by name is right, as it always is (rule 7). The SQL index waits for the whole.
- **A failure leaves the part as it was.** A command that replaces what is open drops the rest
  when it succeeds only. A cell file of the rest that cannot be read, or is no layer file, is
  checked as it is read (`check_layer_file`) and fails every command but a picture, naming the
  file, until it is mended. Chosen over a cached parse of each cell in the pack (it would be
  the same work once, but a public field of `PackSource`): the rest is parsed twice, counted,
  and the round once.
- **`cells` stays what it was**: those cells only, never the rest, for a host that looks at an
  area and saves nothing; it refuses to save, and the sentence names `near`. The two are not
  given together. A world not saved in cells opens whole with a warning.
- **Not yet: the window.** Its start view is found from the document (the character it follows,
  or the world camera), which is not there before the cells are read; a start place in the
  world file is a decision for the developer. Reading the rest on a thread while frames are
  drawn comes after that.

Why: rule 3 (the document never depends on where a viewer stands: the opened town's pinned
state hash holds, and the whole is the world a whole open gives), rule 4 (the open, the picture
and `project.info` say in JSON what was read first and what waits), rule 6 (a running world
takes the same commands: nothing changes for a world already whole), rule 7 (by name until the
ids are the whole's), rule 12 (a bad file is an error naming it, never a panic), rule 18 (the
order of the files on disk is counted in a test, and so is what a load parses).

### 2026-12-20: A body in the hands hangs where the arms hold it, an item let go of appears at arm's length, and the two points stay apart

The carry pose (`characters.md`, *Carrying a body*) needed the held body where the arms reach
it, so the simulation's hand point moved on 2026-12-19. The worker left open whether the point
an item is let go of should move with it; the orchestrator decided it should not (recorded in
`carrypose-review.md`, written here as batch23 merges the carry pose and its grip).

- **The hold point is the arms'.** `HOLD_AHEAD_M` is 0.10 m from the capsule to the near face
  of the body in the hands, by the body's reach towards the character along its turn as it is
  turned (`gamecraft-sim`'s `colliders::reach_along`). Until 2026-12-19 it was 0.25 m by the
  radius of the
  smallest ball round the body, which hung a 0.6 m crate 27 cm beyond a mannequin's wrists.
  The carry pose puts the wrists on the body it finds there (`gamecraft-render/src/carry.rs`).
- **The let-go point is arm's length.** `LET_GO_AHEAD_M` is 0.25 m from the capsule to the
  near face of an item that is let go of, by that ball's radius: a dropped or thrown item of a
  slot (`crate::loose`), never a body in the hands. It is where the hand is when it opens.
- **The two stay apart**, as engines keep a hold socket and a drop point apart. Chosen over one
  point for both: the hold point moved for the arms' sake and the let-go point has no reason
  to, while moving it would move the 24 pins of `item-tumble` (its 22 tick hashes, its events
  and its at-rest) and of every scenario whose items start at the hand point, for no gain.
- **A fumble lets go where the body is** (`physics.md`, *A fumble*): a carrier that jumps or
  is charged puts the body down at the hold point, as a `body.put_down` does; only an item of
  a slot appears at the let-go point.
- **What moved, and what did not.** Tumble's person playthrough, the one pinned run that
  holds a body, was re-pinned with its reason (`24f3d7e1fc62b76e` to `1af3104fe5794b3f`, in
  feat/carry-pose). Kindle Isle's round holds a lantern as a body: its hash differs on each of
  the 577 ticks of 1440 that a lantern is in a player's hands or rests where it was put down
  (the lantern hangs 0.26 m nearer than before), and the round is the same tick for tick (lit
  at 438, 738, 1068 and 1410, 3 to 1), so its end hash at tick 1440, `b669103ba0c9cfae`, stays:
  no lantern is left there. No other pin moved (`cargo xtask wasm-hash`, batch23's gate).
- **The lantern of Kindle Isle is carried in one hand** (2026-12-20, feat/kindle-name): its
  prefab's `body` says `carry: "one_hand"`, the lantern by its handle in the left hand, the right
  free for a throw's charge. Left out, the engine chose two hands for it: the glass box reaches
  0.223 m from its centre, over `CARRY_ONE_HAND_MAX_M` (0.2), whatever it weighs. The word is in
  the document, so the hash moved (`b669103ba0c9cfae` to `ffc5f1ef97436f5b`, every pin in one
  commit: this file, `rollback.md`, the CLI test, the wasm scenario, the example's README) while
  the round is the same tick for tick (the same four lit ticks, the same eight takings and
  put-downs, the same poses on all 1440 ticks): the way a body is carried changes what the window
  draws from `held.carry`, not a step of the simulation.

Why: rule 3 (the hash is the oracle: a point in the simulation is a named constant, and a pin
that moves is re-pinned in one commit with its reason), rule 8 (metres, named constants with
their range in `limits.rs`), rule 11 (the trace of a round tick by tick is the evidence that
a moved point changed the picture and not the game).

### 2026-12-20: A zone keeps the health it has now and a tyre the air it has, as data of the document; the engine's torque and the tyre's spring follow, and a world without it hashes as before

- **The kept health of a zone is `health_now`**, the health it has now (0 to its `health`),
  absent where the zone is whole; not a `damage` the zone took. A document holds `health`, and
  health minus a damage in floating point does not come back as the same bits; the health
  itself does. A kept run writes it beside what a tank has (`fuel_l`) and what a punctured
  tyre has (`tyre_pressure_kpa`), and a start reads the three (`design/physics.md`, *Partial
  damage*).
- **A curve is points of shares, in any order.** `torque_at_health` is 1 to 16 points of
  `[health, torque]`, each a share 0 to 1 of the zone's whole health and of the torque the
  engine keeps there, read in any order and kept by rising health; between two points the share
  is linear. The weakest engine zone with a curve sets the engine's power. With the engine as a
  force the throttle's force is scaled; with a `drivetrain` block only the engine's curve is
  (`Drive::power`), never its braking, its idle or its limiter, so the clutch and the gearbox
  decide as ever and the closed forms of the top speed hold with the engine's power times the
  share. Chosen over a curve keyed on damage: a zone that is hurt without a curve drives as
  before, to the bit, and a pack writes a curve in the units it thinks in.
- **A slow puncture is a rate and a threshold.** `puncture_below` (a share of the health, 1
  where nothing is said: any loss) with `leak_kpa_per_s` (above 0 to 1500) on a wheel's tyre;
  the tyre loses that much air a second below the threshold and is flat at none, while its zone
  keeps its health. Its spring is the tyre's law at the pressure it has, in every tick and as
  `vehicle.inspect` reads it before the first and after a repair.
- **What a run leaves is the document's, heard again.** `sim.stop {keep: true}` writes the
  three; `vehicle.set` that says else of them than the document did is heard from the next
  tick while the world plays, and what it says as before stays the run's; a `vehicle.repair`
  empties them. A start from a document whose tank is less than full counts its litres gone
  again from the capacity: equal to the last of them, not to the bit, as the incremental leak
  arithmetic stays so no pinned hash moves.
- **Proven by** the tests of `vehicle_wear` (`gamecraft-world`, `gamecraft-sim`,
  `gamecraft-engine`) and of `vehicle_damage`: the closed forms of the top speed within
  percent of the simulation, the leak to the bit, a kept world read back to the bit and one
  hash on two starts, and a world without the fields driving and hashing as before.

Why: rule 2 (the document is the source of truth and holds only what cannot be recomputed:
what a run left), rule 3 (the hash is the oracle, and nothing moves for a world without the
data), rule 4 (nothing is hidden: the torque left and the air left are in `vehicle.inspect`),
rule 8 (shares and kilopascals, limits in `limits.rs`), rule 16 (a mechanism: any pack's
engine, tyre and tank).

### 2026-12-22: A rollback a late record asked for outlives a refused frame, the window stays 8 ticks, and a parting is said at once

Two peers over a link of 120 ms (7 ticks), a tick of jitter and 5 % loss parted at tick 300
in 330 ticks (seed 1; found by the sculptnet work, `design/rollback.md`, *As built*), and
nothing said so until the hash of a confirmed tick differed. The cause was neither the window
nor the re-send: the walker's record for tick 300, lost and sent again, reached the other peer
in a frame that the barrier refused (it stood at the window, waiting for the walker's inputs),
and the rollback the record asked for was dropped with the refusal's error. Every packet that
followed repeated the record, which was then no longer new, so nothing asked again and tick
300 was never stepped with it.

- **The ask stands until the rollback runs.** A late record that differs from what its tick
  stepped with asks for a rollback (`Rollback::asked`, the earliest tick asked for), and the
  ask is kept over a frame the barrier refused: the inbox is read before the barrier, and the
  next step that runs rolls back first. A frame of no tick (`sim.step {ticks: 0}`) runs it too.
  While an ask waits, no tick from its own on is confirmed, hashed, told or compared. Chosen
  over re-asking on every repeat of a record: a repeat that says the same as the tick stepped
  with is no ask, so "new again" cannot be told from "the same as before" without the ask.
- **The window stays 8 ticks, and no third scheme was added.** The two mechanisms rollback
  netcode uses were built already and are kept as they are: (1) the barrier: a peer steps no
  further than the window past the tick a peer's inputs are final to (`waiting_for`), so it
  waits rather than predicts beyond what it can still correct, and never confirms a tick whose
  input it has not seen; (2) the re-send: every packet carries the records the other did not
  acknowledge (up to `MAX_INPUT_TICKS_PER_PACKET` ticks back), so one lost packet costs no
  record. A record is sent first by the packet whose `final_tick` is its tick or more, and a
  peer stands at most the window past that tick, so a record that comes back stands at most 7
  ticks behind the present: inside the window (measured: tick 300 with the peer held at 307,
  the worst case of the profile; seeds 1 to 8 at 120 ms with 5 % loss and at 200 ms with 10 %
  loss end on the hash of a lone replay of the log, `gamecraft-net` `tests/rollback.rs`). A
  wider window would only cost more ticks stepped again (rule 18), and the delay no gain.
- **A record beyond the window is said at once** (`beyond_window`, `records_beyond_window`,
  the first thing `warning` says, and `PeerEvent::BeyondWindow` to a host, once): the ring no
  longer resimulates from that tick, the tick stays as it was stepped and the peers part at
  it. On a link a session steps on the barrier keeps every new record within the window, so
  this means a peer of another build or a bug, and it is not left to the hash of the tick to
  say so later. A record beyond the window that is what the tick stepped with is nothing.
- **A parting is said at once too.** `desync` was a field of `net.state` only; it is now the
  first thing `warning` says (naming the peer, the tick and both hashes), and a host is told
  of it once (`PeerEvent::Desync`, a line the window shows and the CLI prints). The session is
  not ended by the engine: its peers are equals and the host decides (`net.leave`).
- **What moved, and what did not.** No pinned hash moved (`gamecraft-engine` `tests/hash_pins`,
  the wasm scenarios `rollback-seesaw` and `kindle-isle-round`): the change is a frame that was
  refused with a late record in its inbox, which none of the pinned runs has.

Why: rule 3 (the hash is the oracle: a replay that ends on another hash is a bug, and the fix
is proved by runs that ended apart and end on one hash), rule 4 (nothing is hidden: a parting
is an event, a field and a sentence, never a silent difference), rule 11 (the tests that were
red are kept and green: `a_record_that_came_in_a_frame_the_barrier_held_...` and
`long_runs_over_lossy_links_end_on_one_hash`), rule 18 (the window is not widened: the work
of a frame is counted, not its wall-clock time).

### 2026-12-21: A tyre that rests on the ground reads the face under its centre, and an order that drives plans its stop with the brake the vehicle has

A Spoilbank engine check (`gamecraft-sim`'s `ramp_climb`: the pack's dumper, empty and laden,
up a 1 in 12 ramp of 80 m under `ai.drive`, on firm gravel and on loose soil) found the laden
dumper stopped on the loose ramp. The pack's numbers did not explain it; two engine causes
did.

- **The face under the centre.** A wheel with a tyre is cast as its cylinder. Once it rests
  on the ground the cast starts inside it, and the library answers with the contact of its
  manifold: for a tyre squashed by a third of its radius the tread meets several triangles of a
  height field at once, and the normal is that of an edge or a vertex between two of them. On
  flat ground a wheel read `n_z` of -0.17 to +0.28 (16 degrees) on 79 of 360 ticks, its load
  fell from 106 to 75 kN and its pull swung by 30 kN each way. Now, when the cast starts
  penetrating, `physics.rs` casts a ray from the mount down the strut into the collider the
  cylinder met and takes that face's point and normal (`face_under`,
  `RESTING_TYRE_FACE_MIN_COS`): a ray meets a triangle inside it. The cast's normal stands
  where the two lie more than 30 degrees apart (an edge or a wall the centre is not over),
  when the ray meets nothing, and where the two lie within half a degree of each other: the
  cast read that face, the library's normal of it a few parts in a hundred million off, and
  keeps it to the bit. Taken whenever it lay within the 30 degrees, the face moved the
  golden hashes of the `suspension` scene to the bit, a car whose tyres squash 4 cm. The
  tyre-less wheel's ray did the same already (a ray back up out of what it starts in).
- **What it changed.** The laden dumper climbs the loose ramp on the pack's own tyres: the
  rut's mean on the ramp fell from 16.1 to 11.2 kN and its sinkage is Bekker's depth within 3
  per cent (7.8 cm against 7.6). No pin moves: the 1006 other tests of `gamecraft-sim`,
  the 106 scenes of `gamecraft-wasmcheck` and `cargo xtask wasm-hash` are as they were.
- **The stop's plan.** `ai.drive` plans a stop at 2 m/s^2 from `2 x speed^2 / distance` and
  asks for brake in proportion to the speed's error, which needs about twice that at full
  brake. A laden 30 t dumper brakes at 1.7 m/s^2: its order let it roll 3 m past its point,
  turn round and come back at speed, time after time. `drive_ask` now takes what the brakes
  can give (`Physics::braking_mps2`); below `DRIVE_BRAKE_NEEDED_MPS2` the plan is half of it
  and the brake's gain `DRIVE_BRAKE_MPS2 / brake`. A vehicle with enough brake is asked
  exactly as before (unit test), so no pin moved.
- **Left as it is, with the numbers.** (1) A vehicle's model takes the chassis body's mass
  for its own, so a load that rides on a jointed body is not in the copy that steps the
  struts: on the laden dumper the struts settle 28 kN under what the tyres press, the same at
  250 and at 120 kPa, and the body is in equilibrium all the same. (2) On tyres let down to
  120 kPa the laden dumper loses 9 of the 28 kN its wheels pull with on the flat, with no
  contact in the world (both colliders off: the same), its struts carrying 270 kN of its 294:
  cause not found in the time of the check; it does not keep it from the top (57.6 s within
  the 64.8 s bound). (3) `resist` scales the rolling resistance with the chassis body's mass,
  not with the weight on the tyres: 2.1 kN for the laden dumper where 5.9 would be right.

Why: rule 3 (the state hash is the oracle: a change in the physics is taken only with its
test and its pins accounted for), rule 11 (a red test before each fix: the seam normals were
0.2785 before `face_under` and 0 after; the laden dumper stopped 66 m from its goal before and
arrives at 53.5 s after), rule 16 (the mechanism is general: any tyre on any collider, any
vehicle under `ai.drive`).

### 2026-12-21: A vehicle's wheel model carries the bodies jointed to its chassis, and the drive the laden dumper lost on tyres let down went under the tail of its chassis

The ring road's check (the entry above) left three things as they were, with their numbers. A
check of its own (`gamecraft-sim`'s `joint_load`, brief `jointload.md`: the same dumper, 12 m3
in a hinged bed, against the same mass bolted to the chassis, on the same springs) found the
first and the third in one fault of the wheel model and the second in the geometry of the
pack. The fault is fixed (`design/vehicle-dynamics.md`, *A vehicle's jointed bodies*).

- **What it was.** The wheel model stepped a copy of the chassis that was the chassis body
  alone. The library hands the weight of the bed and of its load on to the chassis over the
  hinge and the struts hold all of it, but the copy they pushed on weighed 10.5 t of the
  dumper's 30: pushed up by struts that held the whole vehicle, it accelerated at 15 m/s2 and
  the springs settled 28 kN under the tyres in the ring road's reading (265 kN over a launch
  here, against the 294 they carry; the wheels 324 kN standing for a dumper of 305 with its
  wheels). `resist`, `drag_flats` and
  `compact` scaled what they may stop with the chassis body's mass in the same way: on gravel
  a rolling resistance of 2.6 kN where 7.4 is the share of 30 t, so the laden dumper coasted
  from 6 to 5 m/s in 13.4 s where the same mass on its chassis took 4.7.
- **What is built.** The copy is the chassis with every dynamic body a joint holds to it, as
  one rigid body: their masses, centres of mass and inertias about the common centre, at the
  poses the step left them. The walk goes from the chassis over its enabled impulse joints, a
  joint further each round, at most `ACTUATOR_CHAIN_MAX` away, each body once, and stops at the
  chassis of another vehicle, which has a copy of its own. What the wheels give is applied to
  the chassis body at its own centre with the torque about it, and the landing is lent with
  the mass and the inertia of all it carries.
- **Decisions taken.** (1) A spring and a damper given for each kilogram stay scaled with the
  mass of the chassis body (`VehicleModel::resolve`): their rate is the vehicle's as it was
  built, and a load swung on a hinge does not stiffen them. So the same mass bolted on is
  another vehicle, on springs three times stiffer; the test gives the bolted dumper the
  hinged one's springs. (2) A vehicle with nothing jointed to it steps as it did, to the bit:
  the copy is `stood_of` of its body and every impulse is the same expression. (3) The way the
  body travelled, for the rolling resistance and the drag of a flat tyre, is read from the
  body's own centre: read from the common centre of all it carries, the first build of the
  fix threw the dumper 200 m up. (4) A body carried whose inertia has no inverse, or a sum
  that is not finite, leaves the chassis carried alone. (5) A cycle of joints is carried once
  round, not refused: it closes where it closes, each body once, as the mass the brakes stop
  does; to refuse it would leave such a vehicle with the fault this fixes. The brief asked
  for a refusal; it is taken otherwise, for that reason.
- **What it measured.** The tyres carry 305 kN for a dumper of 305 with its wheels, within
  0.3 percent of the mass bolted on, axle by axle (the rear axle 223.6 against 224.0 kN;
  before: 324 kN, the rear axle 241), and the centre of mass stands within two centimetres of
  the bolted one's. The laden dumper coasts 6 to 5 m/s in 4.66 s against 4.67, the empty one
  on tyres let down to 120 kPa in 4.49 against 4.49. On the pack's tyres nothing of it
  touches the ground but the tyres, and over a launch the pull of its wheels is the momentum
  it gains and its rolling resistance to within a kilonewton (40.7 kN: 34.2 and 7.4).
- **Where the drive went.** The open item was 9 of 28 kN lost at full throttle on the flat,
  tyres let down to 120 kPa, laden. The budget of the same launch, printed every half second,
  closes without the joint: at 250 kPa nothing is missing; at 120 kPa 10 to 12 kN go under the
  tail. Let down, the laden dumper squats four degrees nose-up and the rear edge of its
  chassis box rests on the ground, 23 kN standing and 16 to 44 kN over a launch, and the
  friction of that edge is what the launch loses. The same mass bolted on rests on the same
  edge and loses the same (11 kN): the geometry of the pack, not of the joint. A probe of
  the same launch with the chassis made to collide with nothing, before and after the fix,
  balanced both times (40.1 kN of pull, 38.1 of momentum and the 2.0 of 10.5 t; 42.4, 35.0
  and 7.4): the check above ruled contacts out with both colliders off, which this says was
  not so, or read the momentum otherwise. Before the fix the hinged dumper even outlaunched
  the bolted one (1.017 against 0.929 m/s2), its rolling resistance being 4.8 kN too small;
  now 0.949 against 0.929.
- **What moved, and what did not.** One pinned scene has vehicles with jointed bodies:
  `dump-body`, whose excavator swings an arm of three jointed parts over a truck whose bed
  hinges to tip its load. 143 of its 146 pins moved, from the first checkpoint after the
  start; `tick 0`, `stick in` and the numbers of `the truck laden` stand. Re-pinned in a commit of its own, with this
  cause; native and wasm agree (`cargo xtask wasm-hash`). Nothing else moved: the 1011 tests
  of sim's `it` and its 316 unit tests, the 1098 of the engine's `it` with its panic hunt, the
  other 105 of wasmcheck, and the CLI's `prototypes` (17) and `projects` (40), Ridgeback's laps
  included. Every vehicle without a jointed body is to the bit what it was.
- **The ring road, measured again.** The closed form of what holds the laden dumper on the
  ramp (`ramp_climb`'s `holding_n`) scaled its rolling resistance with the chassis body too;
  it now takes the whole mass. With the pack's tyres on loose earth the rut, the grade and the
  rolling come to 41 kN against the 36 kN of the first gear (37.7 before): the dumper crawls
  the ramp with its clutch slipping, as it did, and slower: at the top at 56.0 s, arrived at
  61.4 (48.9 and 53.4 before). Let down to 120 kPa the ramp takes 33.9 kN (30.0 before) and
  the margin of letting down shrinks from 6 kN to 2: at the top at 57.4 s, arrived at 63.5,
  1.3 s inside the bound of 64.8 (52.5 and 57.6 before). Laden on gravel it arrives at 49.3 s
  (42.5): gravel's rolling resistance over 30 t is 7.4 kN, not 2.6. Empty it is as it was,
  arrived at 30.6 and 31.7 s (30.4 and 31.6). The ruts are the same (10.9 and 3.6 kN; 11.2
  and 3.5).
- **Left as it is, with the numbers.** (1) The tail: at 120 kPa laden the rear edge of the
  chassis box is on the ground on the flat; nose-up on a grade it is nearer still (not
  measured). The test names it and the pack owns the box. (2) Standing on that edge the ground reads 314 kN for a dumper of
  305 with its wheels (its tyres 291 and the edge 23), hinged and bolted alike: 3 percent over
  its weight, meaned over a second, within the 5 the test allows where the edge rests; not
  looked into further. (3) A body that rests on a part of a vehicle without a joint (a crate
  in the bed; `body.assembly` counts such in its `carried`) weighs on the struts and not on
  the copy: not measured here.
- **For Spoilbank to look at again** (named, not tuned: the pack is being tuned elsewhere).
  The dumper's chassis box (`6.4 m long, 2.6 wide, 1.3 high`): laden on tyres let down, its
  rear edge drags on the flat. The first gear's pull and the
  clutch, with the rolling resistance of the surfaces now over the whole dumper: 41 kN holds
  it against 36 on the loose ramp, letting down leaves 2 kN where the pack's question assumed
  6, and laden on gravel the dumper takes 7 s longer over the ramp road. The spring rate for
  each kilogram of the chassis, now that the struts hold the load: the laden dumper squats 3.7
  degrees nose-up on the pack's tyres and 4.1 let down. The bounds of `ramp_climb` (37.0 and
  64.8 s) hold as they are.

Why: rule 3 (the hash is the oracle: the one pinned scene with jointed vehicles moved and is
re-pinned with its cause; a vehicle without a jointed body keeps its bits), rule 11 (four red
tests before the fix, on the old engine with the tests as they stand: 13.4 s against 4.7,
324 kN against 305, 1.017 against 0.929 m/s2, and the tail on the ground; green after), rule
16 (the mechanism is general: any vehicle with anything jointed to its chassis, not a
Spoilbank case), and the rule to bound recursion (the walk is at most 32 joints, each body
once, and a world without a joint makes no walk at all).

### 2026-12-21: While nothing plays, the session keeps one simulation of the document for the game master's questions

- **`gm.sight` reads the simulation's own perception** (`Sim::sees`, `Sim::sight_line`, the
  eye of a seat, the index and the ground). While a world plays it reads the running
  simulation; while editing it built one of the whole document for every question: a clone, a
  validation and a build, 39 walks of the world, each time a game master hovered over a guard.
- **One is kept, by the session** (`Session::perception_world`): built from the document with
  the session's ground and plant species by the first question that needs it, handed out for
  the next ones as long as the document keeps its revision, and let go by every edit, undo,
  redo, replaced document, failed transaction, hand-over of the host (the heightmap's
  samples, the models' colliders, sockets, clips and nodes, the ammunition, the markings,
  the effects) and the start of a run. Read through `&Sim` and never stepped: each answer is
  the one a build per question gave, the same JSON (`gm_sight_cost.rs` pins what came before).
- **Counted, not timed**: `Session::perception_builds` says how often the session built it.
  Ten `gm.sight` between two edits on the town of `tick_walks.rs` (300 337 entities) built
  ten simulations and walked the world 390 times; now one build and 57 walks. In an optimized
  build on the build server, one sitting: 2.5 s a question to 52 ms, the first keeping its
  build. What is left of a question is its own two walks of the document (its characters and
  its things), until 2026-12-22 (see below).
- **Derived data**: never in the document, in a hash or in the journal, and whether anybody
  asks changes nothing. Kept in an `Arc`, so a copy of the session (a client's predictor,
  every tick) does not copy it; one at most, and never while a world plays.

Why: rule 2 (what follows from the document is derived and rebuilt at will), rule 3 (nothing
of it is stepped or hashed: no pinned hash moves), rule 4 (the answers are the sentences of
before), rule 18 (the work is counted), rule 9 (kept in the session: no file, clock or
thread).

### 2026-12-22: While nothing plays, `query.cover` gathers the shapes and models of the document once between two changes, and reads the session's index

- **`query.cover` while editing asked the document for every question.** While a world plays
  the query is the running simulation's (`Sim::cover`). While editing it called
  `cover::evaluate_world`, which walked every entity for its shapes and models and built a
  spatial index of the whole document each time: with the character's friends three walks of
  the world a question, 344 ms on the town of `tick_walks.rs` (300 337 entities).
- **One gather is kept, by the session** (`Session::cover_world`, `cover::CoverWorld`): the
  shapes and models of the document, gathered as `evaluate_world` gathers them, by the first
  question that asks for them; handed out for the next ones as long as the document keeps its
  revision; let go by `perception_stale()`, the same call and the same places that let the
  simulation of `gm.sight` go (every edit, undo, redo, replaced document, failed transaction,
  the host's hand-overs of the samples and the models' colliders, the start of a run, and the
  two ways a host shows another session's run, `swap_running` and `take_running_from`). The
  question reads them with the document's spatial index the session already keeps for its
  queries (`with_index`, built once and brought up to date for what a change touched)
  through `cover::evaluate_kept`.
- **The answer is `evaluate_world`'s by construction**: the same picker over the same shapes
  and the same kind of index. `cover_edit_cost.rs` holds every answer against the first
  answer of a session that sees the document for the first time: by entity and by position,
  with a wall, a low crate, a bush, a hedge and a fallen trunk, after edits, `edit.undo`,
  `edit.redo`, the editor's own undo and redo, a run, a kept run, the heightmap's samples,
  a model's parts, twelve hand-overs, a failed transaction, a run shown through the session
  and a copy of the session. `evaluate_world` is now the same function with a gather and an
  index of its own, so nothing changed for the tests that call it.
- **Found on the way, and settled the same day** (the next entry): for the same reason
  `query.cover` while editing met a door that stands open where its closed pose is, and so
  did every ray of the document's queries: the answers of a running world and of the document
  were not the same around such a door (rule 6). Until then a simulation started from a
  document answered as the document does on every scene tried but that one (35 of the 112
  answers of the doorway scene differed; the document's best place for a character at the
  origin was one the panel hides where the document poses it, the simulation's one the wall
  beside the doorway hides). The answers while editing had to stay what they were on every
  scene where they already agreed, so that settled the choice between the two.
- **Chosen over reading the kept simulation** (`Session::perception_world`, `Sim::cover`),
  which was possible: a simulation started from a document answers as the document does on
  every scene tried (`it/cover_fresh_simulation.rs`: walls, plants, hedges and a trunk, a
  closed door, a door standing open, rolling ground with prisms on it, models with their
  parts, a hull and a box; from fourteen places each, against one, two and four threats,
  standing and with its body down). Not taken because it needs a whole simulation of the
  document after every change, which is what `gm.sight` pays: 1.2 to 2 s and 39 walks on the
  town, against one walk and about 0.1 s for the gather, so an agent that asks once per edit
  would pay four to six times what the question cost before; because the simulation refuses documents the query
  answers (its take-over builds physics the query does not need); and because the answer while
  editing would follow every later change of the take-over, where the document's own gather
  follows only the document.

### 2026-12-22: The queries of a document meet a door where `open` says it stands

- **The document poses the panel of a door at its closed pose, always, and its `door`
  component's `open` says where it stands.** A simulation swings the panel there: at its
  take-over a door that stands open stands at its `swing_deg`, and it writes the entity's
  pose every tick it moves. The document's queries (`query.raycast`, `query.line_of_sight`,
  `query.cover` and `gm.sight` while nothing plays) gathered the shapes of the document as it
  is written, so they met the panel across the doorway while a running world started from the
  same document met it where it stands open: the answers of a document and of a running world
  were not the same around such a door (rule 6). Found on 2026-12-22 behind the cover query
  (`it/cover_fresh_simulation.rs`): 35 of the 112 answers of the scene of that proof differed,
  73 for a document as the format defines it, 69 to 78 for seven more doors standing open
  (hinged on either edge, into the front or the back, half way, wide, turned and scaled, one
  that closes by itself); every closed door agreed.
- **One function says where a door stands** (`Door::standing_angle(open, swing_deg)` in
  `gamecraft-world`, the crate both read): its `swing_deg` when it stands open, 0 when it is
  closed. The simulation reads it at its take-over (`DoorMind::standing`), for the target of
  `door.open` and `door.close` and after a change of a running world's document
  (`sync_doors`), where each worked the angle out for itself before.
- **The session hands its queries the document as a simulation reads it**
  (`Session::with_query_world`, `DocumentQueries`): while nothing plays, a copy of the
  document with every door that stands open posed where it stands
  (`gamecraft_sim::world_with_doors_standing`, `Door::standing_pose`: the pose the simulation
  writes at its take-over, by the same function) and the spatial index built for that copy;
  while a world plays, the running world and its index, as before. `query.cover`'s kept
  gather (`Session::cover_world`) is gathered from that copy. The copy shares what it does not
  change with the document, and after every change it is brought up to date for the entities
  the change touched (`World::changes_since`, `SpatialIndex::update`), as the document's own
  index is; let go by the same places that let the cover gather go.
- **Derived data.** Nothing of it is in the document, in a hash or in the journal: `entity.get`
  and `world.inspect` answer the closed pose, a saved file is the one of before, the static
  hash sees the door where the document puts it, and whether anybody asks changes nothing.
  Rule 2 (the pose of a standing door follows from `open` and the closed pose), rule 3 (no
  pinned hash moves), rule 4 (every answer elsewhere is what it was), rule 6 (a document and a
  running world answer the same), rule 9 (kept in the session).
- **Proof.** `it/cover_fresh_simulation.rs`: a simulation started from a document answers the
  cover query as the document does, candidate for candidate, on every scene, the ten doorway
  scenes included: 0 of 112 answers differ where 35 did, and the document's entity is still at
  its closed pose. `gamecraft-engine/tests/it/door_queries.rs`: `query.raycast`,
  `query.line_of_sight` and `query.cover` of the document are a running world's for a door
  closed, standing open, swinging into its back, after `door.open`, `door.close`, `door.set`,
  a door moved and turned, `door.remove`, `entity.remove`, a door added, a wall moved, and
  back through undo and redo: each answer is a fresh session's and the running world's; a
  panel on its way is answered where the tick puts it, which is neither.
- **Chosen over posing the panel in the document** (`door.open` moving the entity): then the
  pose is data, and undo, replication, saving and every hash of a playthrough move for it,
  where `open` and the closed pose already say all there is to know about a door that stands
  (rule 2). **Chosen over a shape that answers where the panel stands** (a door asked by each
  ray, cover and sight test): the same thing with the pose logic spread over every reader;
  one pose function and the document as the queries read it is the smaller change, and the
  one the simulation already makes.
- **A document has no swing.** `open` says where the panel stands, so a document answers a
  door at its standing angle and never half way. While a world plays, the running world's own
  pose is answered: a panel on its way is where the last tick put it.
- **Counted, not timed**: `Session::cover_builds` says how often the session gathered them.
  Ten `query.cover` between two edits on the town gathered ten times and walked the world 30
  times; now once and 12 walks (3 for the first question, which also builds the index, 1 for
  each of the nine: its friends). In a release build on the build server, one sitting: 272 ms
  a question to 61 ms; the first question after an edit 265 ms to 107 ms. What is left of a
  question is one walk of the document: the friends of the character.
- **Derived data**: never in the document, in a hash or in the journal, and whether anybody
  asks changes nothing. Kept in an `Arc`, so a copy of the session (a client's predictor,
  every tick) copies a pointer; one at most, and never while a world plays. The spatial
  index is not kept a second time for it.
- No answer changes: `control-protocol.md` is as it was, and no pinned hash moves.

Why: rule 2 (what follows from the document is derived and rebuilt at will), rule 3 (nothing
of it is hashed: no pinned hash moves), rule 4 (the answers are the sentences of before),
rule 18 (the work is counted), rule 9 (kept in the session: no file, clock or thread).

### 2026-12-22: `gm.sight` walks the world never: its characters are the bodies and its things a list of the simulation

- **While editing a question still walked the world twice.** With one simulation of the
  document kept between two changes, each question searched the document for its characters
  (`characters_of`) and walked the kept simulation's world for its things: two walks, 52 ms a
  question on the town. While playing the characters came from the bodies, but the things were
  a walk of the running world per question too (the entry of 2026-11-27 left it so).
- **The characters are the simulation's bodies in both modes** (`gm_cmds::bodies_of`, the
  overview's helper while playing). A take-over gives every entity with a `character`
  component a body (`gather`), in id order: the same entities, field for field, as a search of
  the document gives. Proven through the session's kept simulation on a document with every
  kind of character, on the example valley, after edits, undo and redo, and on the town
  (`gm_cmds.rs`, `gm_sight_cost.rs`). One difference, which the answer does not read: a
  character a kept run left seated has `character.seated` in the document, and the simulation
  takes it off before it seats the body again; where the character stands and where it faces
  are the seat's in both.
- **The things are a list of the simulation** (`Sim::things`): the entities with a shape, a
  zone, an interactable or a light and no `character` component (`perception::thing_kind`,
  the rule the answer already used, now in the simulation beside the list). Gathered at every
  take-over as the characters, the entities with health, the zones and the interactables are,
  in id order, and the same after a change taken over for what it touched as after a whole
  one. An item in a slot stays listed: that it has no place in the world is asked of the
  world when the question is put. Never in the state hash, so no pinned hash moves.
- **Counted, not timed.** On the town of `tick_walks.rs` (300 337 entities) ten questions
  between two edits walked the world 57 times around one build (2 a question after the first);
  now 39, the build alone. A question while playing walked the world once; now never
  (`gm_sight_does_not_walk_the_world`). The pinned answers of `gm_sight_cost.rs` and the
  hashes of the wasm scenarios do not move. Timed, in a release build on the build server on
  a day other work ran there: 83 ms a question before (three other jobs of the pool running)
  to 37 ms after (a one-minute load of 8 before and 23 after, on 32 cores); the first keeps
  its build (2.5 s).
- **What is left of a question** is its own work on the list: on the town it looks at 260 028
  things for their distance. An index of the things by cell, as the spatial index is for what
  a ray can meet, would leave it the few around the eye.

Why: rule 18 (the work is counted), rule 4 (the answers are the sentences of before), rule 3
(the list is derived and never hashed), rule 9 (kept in the simulation: no file, clock or
thread).
