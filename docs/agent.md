# Driving GameCraft as an agent

GameCraft is a game engine that agents drive with commands. A world is terrain, an environment
(time of day, the sun, weather) and entities with components; you build it as a document with
undo, then play it with a deterministic simulation that the same commands steer while it runs.
Everything is a command with an id and JSON params, the same over MCP (`gamecraft-cli mcp`) and
JSON lines (`gamecraft-cli serve`). The protocol, every command and its parameters are in
[`control-protocol.md`](control-protocol.md).

## Conventions

- **Units.** Metres, seconds, degrees. World positions are numbers in metres; a world can be
  many kilometres wide.
- **Axes.** Y is up; the ground plane is x and z. North is -Z, east is +X (so south is +Z and
  west is -X). A house "north of the pond" has a smaller z.
- **Turning.** `rotation_y_deg` turns an entity about +Y, counter-clockwise seen from above. At 0
  it faces north (-Z); at 90 it faces west (-X); at -90 (or 270) east. `pitch_deg` and
  `roll_deg` (both 0 when left out, -180 to 180) tilt it after that turn: a positive pitch
  raises its front, a positive roll tips its top to its left.
- **Scale.** `scale` is one number, or `[x, y, z]` along the entity's own axes. A prefab's
  children take the instance's scale in the instance's frame: a deck stretched along its length
  keeps its rails thin and its posts short. What has one size (a cylinder's width, a plant)
  takes the middle of the three.
- **Points.** `[x, y, z]` is a point in space (`position`); `[x, z]` a point on the ground
  (`at`, `face`). `at` puts an entity's base on the ground there (`offset_m`: that high above
  it); it is an error where there is no ground. `query.ground {points: [[x, z], ...]}` gives
  the ground (height, normal, slope) at thousands of points in one call, before anything is
  simulated: ask it for every pier and every end of a bridge, then place from its answers.
- **The base of an entity.** An entity's `position` is its base: the point it stands on. A box
  of height 2 at `y = 3` spans from 3 to 5. `entity.snap_to_ground` puts bases on the ground.
- **Spans.** `entity.add` and `prefab.spawn` take `span {from: [x, z], to: [x, z],
  length_m?}` instead of a position: a deck between two ground points, level with its base on
  the higher end's ground, facing `from` to `to`, scaled so that its length spans the ends. The
  answer says where each end stands and how far above its ground (`ends`): place an abutment or
  a pier where `gap_m` is not 0.
- **Ids and names.** Every entity has a numeric id, handed out in order and never reused (not
  after removal, save and load, or undo). Commands take an entity as its id (a number) or its
  name (a string, any case). Names need not be unique; an ambiguous name is an error that lists
  the candidates, and the id always works.
- **Components.** At most one of each type per entity: `shape` (a `box`, `sphere` or
  `cylinder` with a `size` `[x, y, z]`, a `color` `[r, g, b]` and `solid`), `plant` (a `species`
  of the plant library, a `seed`, a `growth` 0 to 1) and `character` (a body that input moves:
  `height_m`, `radius_m`, `walk_speed_mps` 1.6, `run_speed_mps` 5, `jump_speed_mps`,
  `max_slope_deg`; an optional `jump` block makes it a platformer's jump (a grace after an
  edge, other gravities for a rise let go and for a fall: `design/falls.md`, *A platformer's
  jump*); `can` and `max_drop_m` say which off-mesh links it crosses: *Navigation*).
  Fields left out take their defaults. Later pages add `model`, `road`, `water`, `cable` (a wire
  hanging between two entities: `design/cables.md`), `nav_link` (a ladder or a vault for the
  navigation mesh) and the components of play below. A camera is world data too: `entity.add
  {name: "Gate cam", position: [x, y, z], rotation_y_deg: 30, components: [{type: "camera",
  fov_y_deg: 50, pitch_deg: -15}]}` keeps a fixed camera in the world, `view.render {camera:
  {entity: "Gate cam"}}` draws from it, and "the gate cam, 2 m higher" is `entity.set {id,
  position}`; `entity.find {component: "camera"}` lists them, `component.list` their fields.
  A shape or a model can be tilted, for a ramp, a tipped crate or a fallen tree: `entity.add
  {name: "Ramp", at: [x, z], rotation_y_deg: 90, pitch_deg: 12, components: [{type: "shape",
  kind: "box", size: [4, 0.2, 6]}]}` lays a plank with its front raised 12 degrees, east to
  west once the yaw has turned it; `entity.set {id: "Ramp", pitch_deg: 8}` makes it shallower
  and `{id: "Crate", roll_deg: 90}` puts a crate on its side. It is drawn, met by rays and
  solid where the three angles put it (a character walks up the ramp and is stopped by the
  crate), and the children of an instance follow its tilt. A character is never tilted, and a
  road, water or a zone follows the yaw only. Scattered copies lie on their ground with
  `entity.scatter {align: "slope"}` (at most `max_tilt_deg`, 30 unless given, times
  `align_strength`, 1 unless given): each copy leans to the normal of the ground it stands on
  and keeps its drawn yaw as a turn about its own up, so on a slope its `rotation_y_deg` is
  not the number `rotation_range` drew.

- **Errors** are sentences that start with the command id and name the parameter, the value and
  what is allowed; an unknown key or command names the nearest one. Read them and correct the
  call; a failed command changes nothing.

## The working loop

1. **List.** `command_list {"brief": true}` (JSON lines: `engine.commands {"brief": true}`) gives
   every command's id, its params in one line and the first sentence of its summary;
   `{"id": "entity.add"}` gives one command in full: each parameter's type, unit, default,
   allowed values and doc, the result's shape, a tested example, its scope and whether it can
   run now.
2. **Plan in numbers**: the terrain's size and relief, every entity's name, place and
   components, before the first command.
3. **Change.** `command_batch` runs up to 256 steps in order and stops at the first error; with
   `"atomic": true` it is all or nothing, and a batch that succeeds is one undo step. One command
   at a time is `command_run`.
4. **Inspect.** `doc_inspect` (the command `world.inspect`) gives the whole world as JSON: the
   terrain with its height range, the environment and the sun, every entity with its
   components, and whether a simulation runs. Compare it with the plan.
5. **Look.** `doc_render_preview` draws the world (the whole of it, from a `camera` given by
   numbers or a camera of the world, or following an entity) and returns the picture. Look at it: what only a picture shows (a tree
   inside a rock, a character under the ground) is checked there.
6. **Undo, save.** `edit.undo` and `edit.redo` step through the history of the document
   (`{"steps": 3}` takes back three changes at once; the answer names the commands that made
   them and says how many are left); `file.save {"path": "valley.gamecraft"}` writes the
   document when the server was given a write root.

## Two states: editing and playing

**Editing.** The document is the world you build. Each command that changes it is one undo step
(an atomic batch is one step as a whole).

**Playing.** `sim.start` starts a simulation on a copy of the document. From then on the same
world commands (`entity.add`, `entity.set`, `environment.set`, `terrain.set`, ...) change the
running world, not the document: that is the game master's hand. A wall added while a character
walks is in its way on the next tick. `world.inspect`, `doc_inspect` and `view.render` show the
running world. There is no undo while playing (`edit.undo` is refused), and saving writes the
document, never the running world. `sim.stop` throws the running world away; `sim.stop {"keep":
true}` makes it the document, as one undo step.

## How to play

- **Input is a record.** `sim.input {entity, forward?, right?, yaw_deg? | face? | face_entity?,
  run?, jump?, interact?}`
  stores what a character is asked to do: `forward` and `right` from -1 to 1 relative to its
  facing, the facing as `yaw_deg`, as a ground point to `face` or as an entity to
  `face_entity`, `run`, and `jump` (held: it jumps whenever it stands on the ground). `face`
  and `face_entity` are held: the character keeps turning towards them every tick (so
  `forward: 1` walks to the point, and a moving entity is followed), and `face_entity` also
  aims a launcher's pitch at a character's chest; `yaw_deg` replaces them and `face: null`
  clears them. The record holds until it is replaced; fields left out
  keep their last value. Any character can be driven; whoever writes the record does not matter.
  The actions a pack declares go in as `actions: {"name": true | value}` (the whole set at
  once; `design/controls.md`, *A pack's own actions*), a `light` the character carries is
  switched with `flashlight: true`, and a character with `weapons` switches the slot in its
  hands with `weapon: "next" | "previous" | <slot name> | <index>` (`sim.state` lists what it
  carries as `weapons`; `design/held-weapon.md`, *Carried in slots*). A vehicle, an entity
  with a `vehicle` component, takes `throttle`, `steer` and `brake` instead, by its own id
  (*The game master*, *A vehicle*).
- **Steps.** `sim.step {ticks}` or `{seconds}` advances whole ticks of 1/60 s, at most 36 000
  ticks (10 minutes) per call. Nothing moves between calls: the simulation is not tied to a
  clock, and runs as fast as it is stepped.
- **What a step answers.** `{tick, time_s, hash, characters: [{id, name, position,
  rotation_y_deg, heading_deg (the same facing as a compass bearing: degrees clockwise from
  north), pitch_deg, roll_deg (both always 0: a character stands upright), velocity,
  grounded}]}`. `sim.state` answers the same, with the stored inputs,
  at any time (and `{playing: false}` when nothing runs).
- **What a tick did.** `sim.state` also answers `work`: `{solid_tests, character_tests,
  task_looks, cover_rays, cover_weighs, physics: {awake_bodies, sleeping_bodies,
  contact_pairs, touching_pairs, joints, wheel_casts}}`, the counts of the last tick: the
  pushes the characters' steps needed against solids and against other characters' capsules,
  the tasks the workers looked at to find work (`design/tasks.md`, *Choosing at scale*), the
  rays the cover searches of the behaviours cast and the places they weighed
  (`design/ai.md`, *The query*; since 2026-12-11), the rigid bodies the physics stepped and
  those it left asleep, the pairs of colliders it kept and those of them that touch, the
  joints, and the wheels it cast down (four for a car). The same ticks give the same counts
  on every machine. They say what a world costs: a tick is as long as what is awake, a
  sleeping body costs almost nothing, and 1,000 awake boxes at 60 ticks a second is what the
  engine budgets for (`design/physics.md`, *Performance and limits*). A world holds at most
  8,192 bodies, 4,096 joints and 256 vehicles: `body.add` past a cap is refused with the
  limit (`entity 8193: body is one more than the world may hold (8193 with it); a world holds
  at most 8192 rigid bodies (entities with a `body` component); give at most 8192`). The
  second example at the end reads the counts.
- **The state hash.** `hash` (16 hex digits) covers the tick, the running world and every
  character's position, rotation, velocity, ground contact and input. The simulation is
  deterministic: a fixed step, fixed-order updates and maths that gives the same bits on every
  platform. So the same document with the same inputs at the same ticks gives the same hash, on
  every run and every machine. Two runs that end on different hashes did not get the same world
  or the same inputs at the same ticks; compare the step answers to find the first difference.
- **Movement in M0.** A character walks at `walk_speed_mps` (runs at `run_speed_mps`) at once,
  without inertia; gravity pulls it down, it lands on the terrain and on the tops of low solid
  boxes and cylinders, it steps up at most 0.35 m, and it does not climb slopes steeper than its
  `max_slope_deg`. A landing from a fall costs a character with `health` by its speed: nothing
  up to 6 m/s (a jump, a 1.8 m drop), down from 11.5 m/s (a 6.7 m drop, two storeys) and all of
  it from 16 m/s (`design/falls.md`). A solid that holds it back lets it step up onto a step its capsule's edge
  meets when the whole capsule fits there. Solid shapes push it out; plants and other
  characters do not block it.
- **Posture.** A character stands, crouches or lies, with nine notches of height from flat on
  the ground to standing tall; it leans and looks with its head apart from its body
  (`design/stance.md`). It takes time (a crouch 0.38 s, the ground 1.15 s, a lean 0.25 s), so it
  can be seen and countered. Crouched it walks at 0.6 of its speed and shoots steadier, prone it
  crawls at 0.25, shoots steadiest and may not run or jump; the eye, the muzzle and what it
  *sees* follow the posture, and a free look turns what it sees without turning its body. The
  walking pace is a share of the walking speed in steps of a quarter (`pace`, `pace_adjust`;
  the whole walk by default), and `run` overrides it. What a step answers says how it stands
  (`stance`, `stance_height`, `lean`, `head_yaw_deg`, `head_pitch_deg`, `eye`, `pace`).

  ```jsonl
  {"id": 1, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Scout", "stance": "crouch", "lean": 1}, "intent": "crouch behind the wall and lean round it"}}
  {"id": 2, "method": "engine.execute", "params": {"command": "sim.step", "params": {"seconds": 0.5}}}
  {"id": 3, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Scout", "stance_adjust": -1}}}
  {"id": 4, "method": "engine.execute", "params": {"command": "sim.step", "params": {"ticks": 1}}}
  {"id": 5, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Scout", "stance_adjust": 0, "head_yaw_deg": -90}, "intent": "stop at the lowest crouch and look right, without turning"}}
  {"id": 6, "method": "engine.execute", "params": {"command": "gm.sight", "params": {"from": "Scout"}}}
  ```

  On the worked example's world, playing. Line 1 crouches Scout (the middle notch) and leans it
  to the right; after line 2 its eye is 0.91 m over its feet and 0.35 m to the right of them.
  Lines 3 and 4 step one notch down (the lowest crouch: `stance_adjust` moves one notch a tick
  while it is set, so line 5 stops it) and turn its head 90 degrees to the right without turning
  its body or its muzzle. Line 6 lists what it sees now, from that eye, around `looking_deg`. A character with a behaviour keeps standing
  unless `gm.order {stance: "prone"}` tells it otherwise.

## Scenarios

A scenario turns a world into a game that can be steered; it is data in the world, so it is
built, saved and changed with commands like everything else.

- **Components** make entities take part: `zone` (a circle or box volume that gives `enter` and
  `leave` events when characters come in and go out), `interactable` (a character whose input
  `interact` turns true, within `reach_m` of its eye and facing it within 45 degrees, gives an
  `interact` event for the nearest one), `light` (a point light a trigger can switch with
  `entity.set_component`) and `tags` (labels such as `player` or `beacon`).
- **Wires, ropes and chains** are a `cable` component: `{"type": "cable", "from_entity": id,
  "from": [0, 7, 0], "to_entity": id, "to": [0, 7, 0], "sag_m": 1.5}` hangs a tube `sag_m`
  below the line between the two ends (each an entity's position plus an offset in its frame;
  an entity left out is the cable's own) and follows an end's entity that moves. It collides
  with nothing and no ray hits it.
- **Things that fall** are a `body` component: `body.add {entity: "Crate", mass_kg: 20}` makes
  an entity's `shape` (or, without one, its `model`'s bounding box) a rigid body while playing:
  it falls, lands and sleeps on the terrain and on solids, and every tick its position and
  angles are written back into the entity. `body.impulse {entity, impulse_ns: [40, 0, 0]}`
  pushes it, `body.set_velocity {entity, velocity_mps: [0, 0, 3]}` throws it,
  `body.teleport {entity, position}` puts it elsewhere, `body.remove {entity}` stops it; each
  acts between two ticks and is in the journal. A character cannot be a body, and a body is no
  obstacle to a character yet (`design/physics.md`). `body.carry {entity: "Lantern", carry:
  "one_hand"}` (or `carry` in `body.add`) says how a character carries the body once it takes
  it in its hands (`body.pick_up`): `"one_hand"` (the left hand over it; the right keeps a
  weapon) or `"two_hands"` (a hand on each side of its near face); left out, a light small
  body (at most 5 kg and 0.2 m in its bounding radius) is carried in one hand and anything
  else in both. From then on `held` in `sim.state` has `carry {body, style, point, half}`:
  where the simulation holds the body in the character's own frame, the numbers its picture
  poses the arms on (`design/characters.md`, *Carrying a body*).
- **A vehicle** is a `vehicle` component on an entity with a `body`: `body.add {entity: "Car",
  mass_kg: 1200}`, then `vehicle.add {entity: "Car", wheels: [{position: [-0.8, 0, -1.3], steer:
  true}, {position: [0.8, 0, -1.3], steer: true}, {position: [-0.8, 0, 1.3], drive: true},
  {position: [0.8, 0, 1.3], drive: true}], engine_force_n: 4000, drag: 40}` (the wheels in the
  entity's own frame, the steering ones towards its facing). While playing its body rides on
  those wheels. Drive it with `sim.input {entity: "Car", throttle: 1}` (`throttle` -1 to 1,
  `steer` -1 to 1 at the vehicle's `max_steer_deg`, `brake` 0 to 1: held until replaced, as a
  character's input is) and read it with `vehicle.inspect {entity: "Car"}` (its speed, its yaw
  rate, each wheel's contact, suspension and steering) or `sim.state`'s `vehicles`;
  `vehicle.set {entity: "Car", max_steer_deg: 30}` changes it while it plays and
  `vehicle.remove {entity: "Car"}` takes the wheels away. Its speed on the straight is the
  closed form of the engine's force, the drag and the rolling resistance, and its turn the
  bicycle model's radius (`design/physics.md`, *Vehicles*). The wheels are not drawn yet.
- **Seats** are data of the vehicle: `vehicle.set {entity: "Car", seats: [{id: "driver", role:
  "driver", position: [-0.4, 0.1, -0.5], exit: [-1.6, 0, -0.5]}, {id: "passenger", position:
  [0.4, 0.1, -0.5], exit: [1.6, 0, -0.5]}]}` (in the entity's own frame: where a seated
  character's base goes and where it gets out; a seat may carry a `camera` block for the player
  seated there). While playing, `vehicle.enter {entity: "Scout", vehicle: "Car"}` seats a
  character within the vehicle's `enter_reach_m` (3 m) in the nearest free seat, or in the one
  `seat` names; from then it rides with the vehicle, and in the driver's seat
  `sim.input {entity: "Scout", throttle: 1}` drives it (added to the vehicle's own input; a
  passenger's is refused). `vehicle.exit {entity: "Scout"}` puts it on the seat's `exit` point or
  the nearest free ground beside it. A vehicle with a `brakes` block has a parking brake: it
  comes on when the last driver gets out of one that stands still, and the vehicle stays
  where it was left, on a slope and under a swinging arm, until a driver gives throttle or
  works the handbrake, or `vehicle.park {entity: "Car", on: false}` lets it go;
  `vehicle.park {entity: "Car"}` puts it on (`parking_brake` in `vehicle.inspect`; a block
  with `parking_brake: false`, a trailer's, has none).
  A vehicle that lies over is set on its wheels again, with what joints hang on it, by
  `vehicle.right {entity: "Car"}`; `tilt` in a rule says how far one leans.
  `entered` and `exited` are events for triggers, and a seated
  character is `seated` in `sim.state`, whose `weapons` says whether the seat lets it use the
  weapon it carries of its own: `weapons: false` on a seat (true unless set) keeps that weapon
  quiet, and its hands empty in the picture, while the character sits there, its `fire`, `aiming` and `reload` doing nothing to it,
  and `sim.fire` refused naming the seat; it is back the tick the character gets out. `ai.drive {entity: "Scout", to: [40, -60], speed_mps: 8}`
  steers a seated driver's vehicle to a point by pure pursuit and `ai.inspect` shows the order
  (`arrived`, `distance_m`); `to` left out ends it (`design/physics.md`, *Seats*; `design/ai.md`,
  *Driving*).
- **A ring mount** is data of a seat: `{id: "gunner", role: "gunner", position: [0.4, 0.1, 0.2],
  exit: [1.6, 0, 0.2], mount: {ring: "ring", cradle: "cradle", trunnion: [0, 1.1, 0.2], muzzle:
  [0, 1.2, -0.8], launcher: {muzzle_velocity_mps: 800, ballistic_coefficient: 200, magazine:
  100}, traverse: [-120, 120]}}` (the nodes of the vehicle's model that turn, and where the
  cradle's axis and the muzzle are, in the entity's own frame). The gunner seated there aims it
  with its look: `sim.input {entity: "Scout", yaw_deg: 90, pitch_deg: 0, fire: true}` turns ring
  and cradle towards it at their rates (30 and 20 degrees a second), within the sector and the
  cradle's limits, and fires from the muzzle; or `vehicle.aim {vehicle: "Car", at: [40, 1, -60]}`
  gives the look (a point or an entity, or `yaw_deg` with `pitch_deg`), refused with the nearest
  reachable one outside the limits. `query.aim {from: "Scout", to: ...}` solves from the muzzle
  with the vehicle's velocity added, and `vehicle.inspect` shows each seat's `mount`
  (`bearing_deg`, `elevation_deg`, its magazine) (`design/physics.md`, *A ring mount*).
- **A door** is a `door` component on an entity whose solid box `shape` is the panel:
  `door.add {entity: "Door", open_s: 0.6, key: "Brass key"}` (the entity's pose is the closed
  pose; the key is an item). Closed, it blocks walking, sight and shots as its box does; open,
  the way is free, and the navigation mesh places a link through it that a patrol's path
  takes when the door is not locked or the patrol's character holds its key (the patrol
  unlocks it, opens it and walks through). `door.open {entity: "Door", who: "Scout"}` swings
  it open over `open_s` seconds (`who` is a character within 2 m: the events name it), and a
  key holder unlocks a locked door as it opens it (`door_unlocked`); `door.close` swings it
  back (never on a character standing in the doorway: refused, naming the character),
  `door.lock {entity: "Door"}` and `door.unlock {entity: "Door"}` keep it, `door.inspect`
  reads how far the panel has turned, and a character's `interact` toggles it. A door with
  `close_after_s` (`door.add` or `door.set`) closes by itself that long after it stood open,
  never on a character in its sweep (`door.inspect` says `closes_in_s` and who holds it), and
  a behaviour with `close_behind: true` closes the door it opened on its way behind itself
  (`closes_by`). A locked door refuses `door.open` naming its key and raises
  `door_locked_refused`; a trigger can hear `door_opened`, `door_closed`, `door_unlocked` and
  `door_locked_refused` (`$who`, `$target`) and run the door commands
  (`design/navigation.md`, *Doors*).
- **Variables, objectives, messages.** `var.set {name, value | add}` keeps numbers, booleans and
  strings; `objective.add {id, title}` and `objective.set {id, status}` (`open`, `done`,
  `failed`) keep what the players are to achieve; `message.show {text, to?, seconds?, role?}` puts a
  line in `sim.state` while playing, and a notice on the players' HUD (`hud.state {for}` lists
  it with the time it has left; `role` `objective` or `warning` colours it); `to` is a character
  or `tag:<tag>` (`tag:player`), and `sim.state {for: "Player"}` lists only what that player
  sees. In a trigger its `text` may hold `{var:name}`, `{who}` and `{target}`:
  `"{var:enemies_left} left"`. A HUD widget may bind `var.<name>`, so a variable a script sets
  is the game's score on the screen (`design/hud.md`, *Bindings*).
- **Timers.** `timer.add {id, duration_s}` names a countdown; `timer.start {id}` starts it while
  playing and a `timer` event happens when it runs out; `timer.stop {id}` stops it. `sim.state`
  lists each with `remaining_s`.
- **Triggers.** `trigger.add {id, when, if?, do, once?, enabled?}`: when the event happens while
  playing (`enter`/`leave` a zone, `interact`, `time` at `at_s`, a `timer` run out, a `var`
  changed, `start`) and
  the condition holds (`{var, op, value}`, `{objective, status}`, `{all: [...]}`, `{any:
  [...]}`), the commands of `do` run on the running world, exactly
  as you would send them, as one all-or-nothing transaction. In them `"$who"` and `"$target"`
  stand for the entity that caused the event and the zone or target, as the whole value of an
  entity parameter. A `who` filter takes an entity or `"tag:player"`. `once` (the default)
  disables a trigger after it ran.
- **Seeing what happened.** Each `sim.step` answers with the `events` of its ticks and the
  triggers that `fired` (`ok`, or the `error` that stopped one); `sim.state` lists the
  objectives, the timers and the messages showing, and the last trigger errors;
  `scenario.inspect` shows every
  variable, objective, timer and trigger. A trigger that fails changes nothing and the game goes on.
- **Directing a game.** The game master is whoever sends world commands to a running world; see
  *The game master* below. A variable you change between steps fires its `var` triggers at the
  start of the next step.
- **The journal.** Everything you send to a running world that changes it (world commands,
  `sim.input`, `sim.fire`, `sim.release`, `message.show`, `sim.step`) is recorded with the tick
  it took effect at and the state hash after it; queries and the commands of triggers are not.
  `journal.get {from_tick?, to_tick?, limit?}` reads it, `journal.save {path}` writes it with the
  world the simulation started from, and `gamecraft-cli replay FILE --check` runs it again and
  names the first tick where the hash differs (`--to-tick N` stops there to bisect). The journal
  of the last simulation stays readable after `sim.stop`, until the next `sim.start`.

## Generated worlds

A world built by a program is kept in git as the project a bake writes, never as the
program's script; the guideline, with what a re-run replaces, is
[`guide/generated-worlds.md`](guide/generated-worlds.md).

## The game master

A person or an agent directs a running game with the same commands that build it (rule 6), and
three tools of its own; the full guide, with ten worked moves for the Skirmish, is
[`guide/game-master.md`](guide/game-master.md) (MCP: the resource
`gamecraft://guide/game-master` and the prompt `direct_scenario {goal}`).

- **`gm.overview {near?, radius_m?, team?}`**: what is going on, in one compact answer: the tick;
  every character with its team, position, health, `down`, its behaviour's `mode`, `state` and
  `target`, whom it `sees` and whether an agent `taken_over` it; the teams with their characters
  alive and down; the objectives; the last 50 events with their ticks (`names` gives the name
  of every id they mention); the messages showing; the weather with `visibility_m` and `light`;
  the variables. Numbers are rounded to centimetres.
- **`gm.sight {from}`**: who and what a character sees now, with distances, by the simulation's
  own perception (the rules enemies decide by).
- **`gm.order {entity, order, route? | point?, formation?, spacing_m?, facing_deg?, path?}`**: `patrol`
- **`gm.sight {from}`**: who and what a character sees now, with distances and each
  character's `visibility` (the share the plants along the line leave of it, 1 in the open),
  by the simulation's own perception (the rules enemies decide by), and `revealed` (whether
  its own shot of the last two seconds shows it).
- **`gm.order {entity, order, route? | point?, formation?, spacing_m?, facing_deg?}`**: `patrol`
  a route (or the one it has, from its first point), `move` to a point and stay, `hold` where it
  stands, `guard` its post. It changes only the mode and route of the behaviour and keeps the
  rest; `entity` is a character, `tag:<tag>` or a list, so one command moves a squad, in a
  `line`, `wedge` or `column` formation (each to its own place around the point). With
  `path: "nav"` they walk the navigation mesh (*Navigation*): round walls and through gates,
  each with its own radius.

The loop: `gm.overview`, decide, act (`prefab.spawn`, `gm.order`, `environment.set`,
`clock.set` for the time of a world with a date, `message.show {to: "tag:player"}`, objectives,
triggers), `sim.step` a few seconds, again. Give
each command an `intent`. Everything you send is in the journal and replays to the same hash.

## Prefabs

Describe an entity once and place it many times. `prefab.add {id, name?, components,
children?}` keeps a prefab in the world; `prefab.spawn {prefab, at | position | span,
rotation_y_deg?, pitch_deg?, roll_deg?, scale?, name?, overrides?}` places one and answers
`{id, children}`. A
`scale` is the instance's and its children's. The instance's
components are the prefab's, with each component of `overrides` replacing the prefab's of the
same type (or adding a type it lacks): `"overrides": [{"type": "health", "max": 250, "current":
250}]` makes a tougher soldier of the same prefab. `children` (`[{name?, offset: [x, y, z],
rotation_y_deg?, components}]`) are entities of their own placed relative to the instance
(`offset` in its frame: -Z is its forward, +X its right) with the instance as their `parent`:
a house with its door, a beacon with its ring. `entity.set` on the instance moves and turns its
children with it, `entity.remove` removes them too.

- `entity.get` shows an instance's `prefab`, its `overrides`, its `parent` and `children`, and
  its effective `components`; `world.inspect` and `prefab.list` list the prefabs with their
  instances.
- `prefab.set {id, components?, children?, name?}` changes a prefab and every instance with it:
  each keeps its overrides and takes the rest from the new prefab. An instance may lack a
  component of its prefab: `entity.remove_component` on it works as on any entity, the file
  keeps it as `removed_components`, and a changed prefab does not bring it back (since
  2026-12-26). `prefab.remove` is refused while the prefab is placed, and the error names the
  entities.
- `prefab.spawn` works on a running world: the game master's "drop a squad here". What is
  spawned takes part from the next tick.
- Whether it fits: `query.placement {prefab, at | position, yaw_deg?}` answers `{ok: true}`, or
  `{ok: false, reason, message}` with what it met (no ground, deep water, a slope, or what
  stands there, by id and name). `prefab.spawn {..., if_fits: true}` asks the same and places
  nothing where the answer is no.

## Roads

A road is a centre line with a width that lies on the terrain. `road.add {points, width_m?,
name?}` takes the centre line in world `[x, z]` (heights follow the ground) and answers `{id,
tier, length_m}`:

```json
{"command": "road.add", "params": {"name": "High Street", "points": [[-30, 20], [0, 18], [24, 36]], "width_m": 7}}
```

- The engine drapes the surface on the terrain's own triangles, `lift_m` (default 3 cm) above
  them, so it follows the ground exactly on any slope; bends get round joins and the ends are
  round (`ends: "flat"` cuts them square), so two roads that meet end to end at a point, as
  OpenStreetMap ways do, leave no gap. A road is one surface, not a row of boxes.
- Junctions: where roads overlap, the one with the higher `tier` (0 to 7) lies on top, 1 cm
  per tier higher, so two surfaces are never at the same height and nothing flickers.
  `road.add` picks the lowest tier no overlapping road uses; give `tier` to choose (a main road
  over a side street). For roads written as data (a pack's layer files, `entity.add` with a
  `road` component), `road.set {id, retier_all: true}` on any road gives every road a tier again.
- `query.raycast` straight down answers with the road's id where there is a road (`kind:
  "entity"`), else `kind: "terrain"`: the way to ask "is this point on asphalt?". Lines of sight
  and projectiles hit the surface too.
- `query.raycast` and `query.line_of_sight` take `plants: true` to hit plants, for cover and
  lines of sight: a tree's, a conifer's or a palm's trunk (up to its crown), any other plant as
  the cylinder around it, and the answer's `plant` says which. Without the flag those query rays
  pass through plants. A round in flight needs no flag: it stops at the trunk of every standing
  tree (*Hits*).
- Leaves are not a wall but they hide: `query.line_of_sight` also answers `visibility`, 0 to 1,
  the share of a character's sight range the plants along the line leave (exp(-leaf density x
  length inside their crowns); `species.list` gives each species' `leaf_density_per_m`, and a
  plant's own `leaf_density_per_m` takes its place). A character in a bush sees out almost
  unhindered (the first metre inside its own bush is free) and is seen only within that share
  of the enemy's range. In winter (`environment.set` with `leaf_fraction: 0`; 1 is full leaf)
  a bush that drops its leaves hides a tenth of what it did, so the character in it is seen
  from far away; an evergreen hides as before. `query.raycast` with `leaves: true` lists the
  crowns a ray passes through, with the visibility left after each: the way to see why a
  line is or is not hidden.
- A road is one flat colour (`color`) until it has a `material`: `{base: "roads/asphalt.png",
  normal: "roads/asphalt_n.jpg", repeat_m: [4, 7], tint: [0.9, 0.9, 0.8]}`. `base` is a colour
  image and `normal` a normal map, each a file of the pack's `assets/` folder with its licence
  record (import one with `asset.import {file, to: "roads/asphalt.png", license, author,
  source_url}`); the images cover the road in tiles of `repeat_m` metres (left out: 4 m along
  and the road's own width across, so an image's edge lines lie at the road's edges) and are
  multiplied by `tint`. `wear: {strength: 0.3, scale_m: 2}` darkens and smooths the wheel
  tracks, a quarter of the width in from each edge. `road.set {id, material: {...}}` changes
  either on a running world too. The image runs on along the centre line, over bends and round
  ends; it steps only on the inside of a sharp bend. A road whose image no pack provides is
  drawn in its flat colour and `view.render` says so.
- `ruts: {depth_m: 0.08, width_m: 0.6}` sinks and darkens two wheel tracks of a dirt lane
  (`road.add {"points": [[-40, 0], [40, 0]], "color": [0.5, 0.4, 0.26], "lift_m": 0.1, "ruts":
  {"depth_m": 0.08, "width_m": 0.6}}`): a track is `width_m` wide, a quarter of the road's width
  in from each edge, sunk to `depth_m` at its centre. A rut may not sink the surface below the
  ground it lies on, so `depth_m` is at most `lift_m` (3 cm by default: raise it for deeper
  ruts). `query.raycast` meets the sunk surface. `road.set {id, ruts: null}` removes them.
- `road.set {id, points?, width_m?, widths_m?, color?, lift_m?, tier?, flatten?, ruts?}` changes
  only what it is given; `widths_m` gives a width per point (a road that widens at a junction).
  Remove a road with `entity.remove`. Roads work on a running world like every world command.
- `flatten: {shoulder_m: 4, max_cut_m: 2}` levels the ground under the road
  (`road.add {"points": [[-40, 0], [40, 0]], "flatten": {"shoulder_m": 4}}`): across the road's
  width the ground takes the height of the centre line, smoothed along the road, and over
  `shoulder_m` beyond each edge it blends back to the terrain. `max_cut_m` (left out: no limit)
  caps how far the ground moves, so a road across a steep slope keeps part of its slope instead
  of a deep cut. The road's surface, the simulation, `query.raycast` and a picture all stand on
  that ground, and only the tiles the change touches are rebuilt. Where two flattening roads
  meet, the one with the higher `tier` sets the ground; where three or more meet, the ground is
  one level patch, the mean of their heights there (`query.road_junctions {}` lists them).
  `road.set {id, "flatten": null}` lays the road on the terrain as it is again. Characters walk
  on the terrain beneath the surface (a few centimetres higher), levelled or not.
- `flatten: {shoulder_m: 4, profile: "balanced", max_grade: 8}` balances cut and fill along the
  road: the centre line takes the mean height of the ground over `balance_window_m` (default
  100 m) around each station, brought under `max_grade` percent (default 8) as the nearest
  profile that keeps it, so the road no longer follows every bump of the terrain; add
  `wall: {above_m: 0.5}` and where the ground beside the road would stand more than `above_m`
  metres from the road's bed, the terrain keeps its height and a retaining wall stands between
  the two (solid in the simulation, `query.road_walls {id?}` lists them).
  `query.road_profile {id}` gives the profile station by station, with the steepest grade and
  the cut and fill in cubic metres; `shoulder_layer: "dirt"` paints that terrain layer on the
  shoulder. Nothing of this is stored: it all follows from the road.
- A road needs a terrain: without one, or beyond its edge, nothing is drawn or hit. One road
  covers at most 16.7 million terrain triangles; split a longer one.

## Sprites and tile maps

A 2D picture in the world is data (`design/sprites.md`): a **sheet** is an image of the pack cut
into frames, a **sprite** one frame on a quad at an entity's position, a **tile map** a grid of
cells each showing a frame. None of it is gameplay: nothing collides with a sprite or a tile map,
no ray hits it, nothing stands on it. The ground a character walks on is the terrain's and a
wall is a `shape`; the pictures go over them.

```json
{"command": "sheet.add", "params": {"name": "town", "image": "sprites/town.png", "grid": [8, 4]}}
{"command": "entity.add", "params": {"name": "Lamp", "position": [8, 0, 3], "components": [{"type": "sprite", "sheet": "town", "frame": 12, "size_m": [1, 2], "pivot": [0.5, 1], "facing": "cylindrical", "alpha": "cutout"}]}}
{"command": "tilemap.add", "params": {"name": "Ground", "position": [0, 0.02, 0], "sheet": "town", "cells": [32, 24], "cell_m": [1, 1]}}
{"command": "tilemap.set_cells", "params": {"entity": "Ground", "cells": [[0, 0, 3], [1, 0, 3], [2, 0, 3]]}}
```

- The image is an asset of the pack (`asset.import` writes it with its licence record); a
  `grid` of `[columns, rows]` cuts it into frames, numbered in rows from the top-left.
  `sheet.set` cuts it again while things show it (fewer frames than a sprite's `frame` or a
  tile needs is refused, naming the entity), `sheet.remove` is refused while anything shows it.
- A sprite's `pivot` is the image's point at the entity's position (`[0.5, 1]`: its bottom,
  feet on the ground); `size_m` is in metres before the entity's scale. `facing` is `world`
  (a quad in the entity's own plane, turned with it), `cylindrical` (upright, turned to the
  eye: a tree card) or `camera` (flat on the screen). A flip-book is `fps` with its `frame`
  where it starts; it loops on the clock of the picture, so it is no state and changes no
  hash. `tint`, `opacity`, `alpha: "cutout"` (a hard edge, for pixel art), `filter: "nearest"`
  (crisp pixels) and `flip_x`, `flip_y` finish it.
- A tile map's entity is its frame: the position is the corner of cell (0, 0), the turn and
  scale the map's. `plane` is `ground` (flat, read from above with the north up, columns to
  +x and rows to +z) or `wall` (upright, rows down). Every cell is empty (-1) until
  `tilemap.set_cells` fills it: `[[column, row, tile], ...]`, many at once, one undo step.
  `tilemap.update` changes the sheet, the grid or the look; `tilemap.get` reads everything.
- `query.tile {entity, point}` says which cell a world point is on and the tile it shows:
  the way to ask "is this point on water, on a road, on a roof?" when a script needs it.
  `within_m` is how far off the map's plane the point may be.
- All of it works on a running world: a game master changes the tiles under the players, and
  a changed cell costs its chunk of 64 x 64 cells one write. In a picture a sprite follows its
  entity (a character's too, without a rebuild).

## The ground up close

- `terrain.layers {layers: [{name, color, roughness?, material?}]}` paints the ground with
  layers (`terrain.paint` and `terrain.paint_rule` choose where each shows; the first covers
  everything else). Up close a flat colour reads as plastic, so a layer takes a `material`:
  `{"name": "grass", "color": [0.075, 0.13, 0.035], "material": {"base": "terrain/grass.png",
  "normal": "terrain/grass_n.png", "tile_m": 1.5, "strength": 0.6, "fade_m": 25}}`. The images
  are assets of the pack, as a road's (`asset.import {file, to: "terrain/grass.png", license,
  author, source_url}`; `asset.list` names the layers that use one in `used_by_layers`), tiled
  every `tile_m` metres over the layer's colour: at full strength to 0.6 `fade_m` (15 m here),
  gone at `fade_m` (25 m), so the field reads as grass at the eye's feet and is its flat colour
  from afar. Only the image's variation counts (the layer keeps its own brightness), and a
  layer without a `material` is the picture it always was. A layer whose image no pack provides
  is drawn in its colour and `view.render` says so.

## Ground that can be moved

A tool takes soil out of the ground and a heap is set down where it is tipped; what was moved
stays moved, in the world's file (`design/soil.md`). The ground everywhere is one height field:
the terrain, the roads and rivers, and the soil layer over them.

```json
{"command": "soil.take", "params": {"at": [8, -10], "radius_m": 4, "depth_m": 0.5}}
{"command": "soil.take", "params": {"at": [0, 0], "radius_m": 2, "depth_m": 1, "into": "Wagon"}}
{"command": "soil.put", "params": {"at": [40, 40], "volume_m3": 20, "from": "Wagon", "spread_m": 3}}
{"command": "query.soil", "params": {"x": 8, "z": -10}}
```

- `soil.take {at, radius_m or box_m, volume_m3 or depth_m, into?, falloff? = 0}` takes soil out
  of the ground under a disc or a box: the loose soil lying there first, then a cut into the
  firm ground. It answers what it took, soil by soil, and what that weighed; with `into` the
  volume goes into the `load` of that entity (made where there is none), without it the soil
  leaves the world. A depth is the same over the shape; a volume's depth follows from it.
- `soil.put {at, volume_m3, from or soil, spread_m? = 1}` sets soil down over a disc: out of an
  entity's `load` (`from`, which must hold it; the load goes when it is empty), or out of
  nothing with `soil` (a heap a world starts with). Poured at a point (`spread_m` 1) it
  becomes a cone; over a wider disc it keeps its top and gains sides at the angle of repose.
- A heap settles when the command answers: no two neighbours stand further apart than the
  soil's angle of repose allows, and it flows into a cut beside it. `soil.settle {at?, radius_m?}`
  settles again (where a settle ran out of its budget), `soil.inspect {}` says how many samples
  are moved, the volumes cut and filled and the tiles, and `query.soil {x, z}` says at a point
  how deep the ground was cut, how high soil lies loose there and which soils they are.
- The engine knows `earth`, `topsoil`, `sand`, `gravel`, `clay` and `snow` (density, angle of
  repose, resistance to cutting, and how soft each is where it lies loose). `soil.define
  {name, density_kg_m3?, repose_deg?, cut_resistance_mpa?, layer?, soft?}` changes one or
  adds a soil of the world's own (a new name says all three numbers); `layer` is the terrain
  layer the soil wears, so where that layer covers most the firm ground digs up as this soil;
  `soft` says how soft the soil is loose (the `soft` block of a surface: a heap of the soil is
  the ground a wheel finds). `soil.forget {name}` takes the entry away.
- A wheel on loose soil finds it: where soil lies 0.3 m or deeper on the ground, a tyre sinks
  into it as the soil is loose (`vehicle.inspect`: `sinkage_m`, `rut_depth_m`,
  `ground_pressure_pa`, `soil_friction`), between 5 and 30 cm partly, and under 5 cm not at
  all. A loaded truck crosses a heap of `earth` sunk to its tyres' bottoms and bogs down in
  one of `clay` or fresh `snow`; the default car crosses `earth` slowly and is stopped by
  `sand`. `soil.inspect {soft: true}` says of every soil how soft it is loose
  (*design/soil.md*, *Loose soil under a wheel*).
- The commands work while the world plays: dig a trench under a running game and whatever
  stands over it falls in; `query.ground_height`, the navigation mesh, the physics and the
  picture all read the moved ground. A command is refused, naming the parameter, where the
  ground cannot give what is asked or a heap would stand over 100 m deep: spread it wider.

## Navigation

Where a character can walk is worked out from the world: `nav.path {from, to}` answers with the
corners of a path over the navigation mesh (`design/navigation.md`). Both places are `[x, z]`,
`[x, y, z]` or an entity:

```json
{"command": "nav.path", "params": {"from": "Scout", "to": [40, 0], "agent": {"radius_m": 0.4}}}
```

- The answer is `{ok: true, points: [[x, y, z], ...], length_m, ...}`: walk the points in order
  (`sim.input {face: [x, z], forward: 1}` turns a character towards the next one). The first and
  the last point are the places asked for, snapped to the nearest walkable ground within
  `snap_m` (2 m); a point on the way is a corner.
- `{ok: false, reason, nearest}` when there is no path: `reason` says whether a place has
  nothing walkable around it, or a wall, a drop, deep water or a steep slope separates the two;
  `nearest` is the walkable point the search came nearest to `to` with, when it started at all.
- What counts as walkable is the agent's: `agent {radius_m, height_m, max_climb_m, max_slope_deg,
  max_depth_m}` or the id or name of a character (its radius, height and slope). Left out, it is
  the default character: stairs of 0.35 m are climbed, ground up to 45 degrees is walked, water
  up to 1.5 m is waded, the top of a wall or a table is walked on when it is wide enough.
- A character whose `character` has `"swim": {"enabled": true}` swims: `nav.path {agent: "its
  name"}` or `agent {swim: true}` crosses water deeper than 1.5 m, the surface is walkable to it
  where it floats, the answer's `swim_m` says how many metres of the way are swum, and a patrol
  walks into the water and out again by itself (`sim.state` says `swimming: true` meanwhile).
- Water with a `flow` (`water.add {flow: [x, z]}`, m/s) carries what is in it: a swimming
  character at the whole flow, a wading one by a share that grows with the depth, a loose body
  by drag. `query.ground`'s `water_flow_mps`, and a character's own `water_flow_mps` in
  `sim.state` while it stands in flowing water, say how the water moves there
  (`design/water.md`, *Flow*).
- A river is a water with a course: `water.add {name, level_m, river: {points: [[x, z], ...] in
  world metres from the source to the mouth, levels_m: [y above `level_m`, ...], width_m?,
  speed_mps?, widths_m?}}` is a strip `width_m` wide along the line whose surface falls from
  point to point (`widths_m: [null, 4, null]` narrows it to 4 m at its second point, and the
  water runs faster there by the ratio of the widths); its water runs along the course, fastest in mid-stream and a quarter of that at the
  banks, and carries a swimmer round every bend without a stroke. Every ground query,
  `sim.state`, `nav.path` and the picture read it as any water (`design/water.md`, *Rivers*).
- The mesh is derived data, built per tile of 32 m when a path enters it and kept until an edit
  touches that tile. `nav.build {cells, cell_size_m}` does the work ahead of time for cells of
  the project (`{tiles, built, kept, ms}`), `nav.info` says what is kept and each tile's hash.
- Characters walk it themselves with `gm.order {path: "nav"}` (also a `behaviour`'s `path`):
  the engine plans the way from where each one stands to the point of its route, and from each
  point to the next; the answer's `walk` and `gm.overview`'s `walk` say what became of it, and
  an edit on the way plans it again. A patrol with no way holds and says why; without terrain
  they walk straight. With `path: "nav"` on any order, a character that fights, searches or
  returns steers the same way: towards the enemy, the last place it saw one or the shot it
  heard, and home, a new way planned every tick it needs one; with no way it holds and
  `gm.overview`'s `steer.blocked` says why. Characters that walk the mesh give way to each
  other and never walk through one another (`design/navigation.md`, *Local avoidance*).
- A character that is held back by something the mesh does not know (one that stands in its
  way, a vehicle, a crate dropped on its way after the mesh was built) says so after a second,
  walking the mesh or not: `nav.held` in `sim.state`, `entity.get` and `gm.overview` says since
  when, `by` (the entity, or `unknown`), where it stood and how many tries were made, and a
  `nav.held` event is raised (`{"event": "nav.held", "who", "target"}`). A character you drive
  with `sim.input` is held too (2026-12-21) when it makes less than a quarter of the way its
  input asks for, and so is one sent somewhere in a straight line: read `nav.held` to learn
  that it is stuck, and move it elsewhere. For one that walks the mesh the engine gets it
  round by default: a sidestep, then a new way with what holds it kept out; when there is none
  the order fails and `walk.blocked` or `steer.blocked` says by what. For a straight order and
  for your own input nothing is tried and no order fails. `ai.set {held_after_s, held_tries}`
  changes the numbers per behaviour; `held_tries: 0` only reports, for a rule of your own on
  the trigger (`design/navigation.md`, *Held back by what the mesh does not know*).
- A character leaves a surface by a link too (`design/navigation.md`, *Off-mesh links*): it
  jumps down a ledge of at most its `max_drop_m` (2 m; `character.max_drop_m`), and climbs a
  ladder or vaults a fence declared as a `nav_link` component when its `can` names the kind
  (`{"type": "character", "can": ["drop", "ladder", "vault"]}`, default `["drop"]`):
  `{"type": "nav_link", "kind": "ladder", "from": [2.5, 0, 5.5], "to": [1, 1.5, 5.5]}` on an
  entity is a ladder between two points on walkable ground, `both_ways` unless `false`. The
  way may cross such links: `nav.path`'s `links` lists them with their kinds, `nav.links
  {near, radius_m}` lists those of an area and the ones that could not be placed with the
  reason, `nav.info` counts them.

## Debug drawing

Set `debug: true` on `query.raycast` or `nav.path` to see the hit or route in the window
and in `view.render`. To point at a location in your own analysis, run `debug.draw` with
`{"shape":{"kind":"text","position":[0,2,0],"text":"Check here","group":"layout"}}`.
Use `debug.list` for the geometry and IDs, or `debug.clear {"group":"layout"}` once the
notes have served their purpose. Use separate groups for annotations you refresh at
different times. See [Debug drawing](design/debug-draw.md) for all shapes and options.

## Projects, packs and layers

A game on disk is a **project**: a folder of text files you can read, diff and merge
(`design/projects.md`). A pack has `pack.json` (`id`, `name`, `depends`, `worlds`), one
`prefabs/<id>.json` per prefab, and per world `worlds/<world>/world.json` (terrain, environment,
scenario; `default_layer`, `layers` order) and `worlds/<world>/layers/<layer>.json`, one entity
per line with a string `id` unique in its pack. A mod is a pack that depends on the game:
packs load in dependency order and a later one changes an earlier one by id (a prefab file
replaces the prefab, an entity with an existing `id` replaces it, `{"id": "...", "removed":
true}` removes it, `world.json` fields merge one by one, a layer file with `"replace": true`
drops the earlier layer of its name).

- **`project.open {path}`** loads a project and its dependencies into the document. A large
  world saved in cells opens around a view sooner with `near: [x, z]` (and `radius_m`, 2000 m
  unless given): the cells round that place are read first and the answer's `near` says which
  ones and how many files wait; `view.render` draws them at once (name entities by name in it
  until the rest is read), and the next command that is not a picture reads the rest, so the
  project is whole and saves as any other. **`project.info`** lists packs, worlds, layers with
  entity counts, prefabs with their pack, and the files `project.save` would write.
  **`project.new {path, id, name, world?}`** makes a project of the current world.
- **Layers.** `entity.add {layer}`, `entity.set {layer}` and `prefab.spawn {layer}` put an entity
  in a layer (a plain name; `""` or none is the world's default layer); `entity.get` and
  `world.inspect` show it. A layer is a file: put each area or kind in its own (`village`,
  `enemies`, `forest-north`) so an edit touches one small file.
- **`project.save`** writes each change to the file it came from: an edited entity is one line of
  its layer file. A change to something a dependency brought is written into the project's own
  pack as an override (or a removal), so editing the game under a mod makes the mod, never
  changes the game. Saving nothing changed writes nothing.
- **`terrain.import {path, scale_m?, offset_m?, size_m?}`** makes an elevation file (a PGM, rows
  of text, raw 16-bit or 32-bit samples, or a GeoTIFF of one band of heights, inside the read
  root) the terrain's heightmap at full resolution: `world.json` names it by its shape and a
  hash of its content, its samples are tiles in `worlds/<world>/terrain/heightmap/`, and sculpt
  edits and paint lie over it. Without its samples (a missing or bad tile is named by
  `project.open`) there is no ground, and a command that needs it says so. A GeoTIFF (`.tif`)
  that states its sample spacing comes at its true scale and needs no `size_m`; one in degrees
  (a geographic CRS) or with no-data samples is refused, saying why.
- **`terrain.bake {}`** makes the ground as it is (the source with every sculpt edit) the
  terrain's heightmap and takes the height edits away; paint stays, and the ground is the same
  at every sample. In a project, `project.save` then writes the tiles that changed;
  `gamecraft-cli project bake-terrain DIR` does both. One `edit.undo` step; on a running world
  it cannot be undone.
- **`project.query {sql}`** asks the project's index with one `SELECT`: `entities` (`id, key,
  name, layer, pack, prefab, parent, x, y, z, rotation_y_deg, pitch_deg, roll_deg, scale,
  tags, components`),
  `entity_tags (entity_id, tag)`, `entity_components (entity_id, type, data)`, `prefabs (id,
  name, pack, components, instances)`. Every enemy within 100 m of a point:
  `SELECT e.name FROM entities e JOIN entity_tags t ON t.entity_id = e.id WHERE t.tag = 'enemy'
  AND (e.x - 4) * (e.x - 4) + (e.z + 54) * (e.z + 54) <= 10000`. The index is rebuilt from the
  world when it changed; it cannot be written to, and change the world with commands instead.
- `attachment.list` shows the mount trees of a world (`{entity, path, socket, asset, scale,
  draw_distance, position, rotation, sockets, attachments}`; `hidden` of each model the nodes not
  drawn on it, `hides` of each mount what it hides on its model and `covers` the sockets of that
  model it covers while it is mounted: a socket declares them in its glTF node's
  `extras.gamecraft.hides` and `.covers`, and `asset.list` shows a model's `nodes` and what its
  sockets declare), `attachment.add {entity, socket, asset, path?, scale?, draw_distance?}` mounts
  a model on a socket at any depth (its answer says what the mount hides and covers; a covered
  socket is refused, naming the mount that is in the way), drawn as far as its own
  draw distance or, with `draw_distance: "root"` (a vehicle's weapon mount), as far as the
  entity's model; `attachment.set` swaps one and `attachment.remove {entity, path, cascade?}`
  takes one off, which shows the nodes again (`docs/design/attachments.md`).
  `attachment.list` is the document's view; `attachment.posed {entity, sockets?}` says where
  the sockets of a character's model are as a picture drawn now would pose them (the right hand
  on the grip of what it holds, aimed or at the low ready; `weapon` is the frame of what it
  holds), each beside its `rest` frame; it needs a renderer, and nothing is drawn or kept.
- A large project's `asset.list` is asked in parts: `{"kind": "model", "short": true}` for an
  overview, `path`, `pack` and `unused` for a part, `limit` and `after` (the `next` of the answer)
  for a page, then the whole row of one model by its full `path`.
- `asset.list` says of a model its levels of detail: `lods` (`level`, `triangles`, `until_m`,
  one row per level that draws), `draw_distance_m`, `lod_source` and `lod_warnings`. A glTF node
  (or mesh) named `<object>_LOD<n>` is level `n` of its object, and at a level only that level
  is drawn, as in Unity and Unreal: a `body_LOD0` with no `body_LOD1` is drawn at level 0 alone
  and the body is gone from every coarser level. `lod_warnings` names such an object and the
  levels it lacks; fix the file, or drop `_LOD0` from the name to draw the node at every level
  (`docs/design/projects.md`).
- **Fonts.** A pack gives its interface a font with two files: a `.ttf` or `.otf` under
  `assets/fonts/` (CC0 or CC-BY, with its `.license.json` record like any asset) and
  `"fonts": {"body": "<id>", "title": "<id>"}` in its `pack.json`, an id being the file's name
  without its extension. The body's font writes the HUD's lines, the menu rows and the inventory
  screen's texts, the titles' font a menu's title (left out, the body's does both). The font is
  checked at the open: a file that is no font, one over 4 MiB or a missing record is an error
  naming the pack and the file. `project.info` lists the fonts with their licence and use, and
  `asset.list` gives `kind: "font"` with what the file says of itself. A character the font
  lacks is drawn by the engine's own font and told once among a picture's `problems` (a box,
  when no font has it): pick a font that covers the languages of the game
  (`docs/design/ui.md`, *Fonts*). Skyllop's Aileron is the example.
- An optic's dot is its model's to declare: a node at the centre of the lens
  (`extras.gamecraft.reticle`) says the dot's radius in minutes of arc, its colour and brightness,
  and the lens's clear radius; `asset.list` shows a model's `reticles`, with what is broken in a
  declaration among its `warnings`. The first of them is the optic's lens, `lens_m` of its
  `held`: a held weapon is aimed on it (`docs/design/held-weapon.md`). The renderer draws the
  dot through the lens, on the sight's line, for an eye within it, so a world whose optics draw
  their dot needs no crosshair (`view.set {crosshair: false}`;
  `docs/design/attachments.md`, *A reticle*).
- `project.export {path}` writes the resolved world as one `.gamecraft` file, the format for
  tests and exchange; its answer names the pack that has the world's models (`pack`), the files
  it needs of one (`needs`) and the models none has (`missing`). The file draws its models when it
  lies inside that pack or is opened with `--pack DIR`. Read its `warnings`: a script that makes
  up an asset's name is there, and the pack must list what it may be (`named_in_play` in
  `pack.json`, `docs/design/projects.md`). With `with_assets: true` those files are
  also copied into `assets/` beside the file, and the tiles of the world's heightmap into
  `terrain/heightmap/` beside it: one folder to hand over, which `render`, `run`, `play`
  and the window open without a pack, taking the ground of a heightmap from the tiles beside
  the file, as the window's page does in the browser. Without the tiles the file still
  opens: `file.open` answers with `heightmap: {tiles: 0, error}` naming the missing tile,
  and `sim.start` is refused until they are back. `examples/skirmish/project` is the Skirmish as a project;
  `examples/skirmish-night-mod` turns it to night, gives the enemies lanterns and adds a guard.
- A large world streams the cells round the viewer (`docs/design/streaming.md`): the
  simulation always holds the whole world and its state hash never depends on where a viewer
  stands; what streams is what a host keeps drawn and resident. `view.streaming {on: true,
  radius_m: 1500}` makes the renderer draw only the cells of the ground within 1500 m of the
  view (a band beyond the radius keeps a cell at the edge from loading and unloading again and
  again), the nearest first, and answers the cells that are resident and those that wait; a
  picture is always complete for its own eye. Nothing changes in the document, there is
  nothing to undo, and a small world gains nothing from it.

### Exporting a game

A project is played from its folder; to hand it to a player, export it (`docs/releasing.md`,
*Exporting a game*). The export is a command of the repository, not of the engine:

```sh
cargo xtask export --project examples/skirmish/project --world village --target linux --out dist/skirmish
cargo xtask export --project examples/skirmish/project --world village --target web --out dist/skirmish-web
cargo xtask export --project examples/skirmish/project --world village --target windows --out dist/skirmish
```

It opens the project with the checks of `project.open` first (a missing licence record or a
failing pack is an error naming the file, and nothing is copied), copies only what the world
uses (the packs in load order with their assets and records, `credits.txt` from
`asset.credits`), opens the bundle again from inside itself and compares it with the project,
and only then wraps it: an AppImage that opens the game, a zip with `gamecraft.exe`, or a
static folder whose page opens the world file in the browser. The game's name and version are
its root pack's (`pack.json`); `icon` in that file names the AppImage's icon (a PNG under
`assets/`), and `fonts` in it the game's fonts, which the export copies with their records and
a web export's marker names for the page (`docs/design/ui.md`, *Fonts*). The sounds of every
pack are copied with their records, and a web export's `pack.json` beside the world file
names them layered for the page (the marker's `sounds`). The project's languages are written
beside the file too (`lang/<tag>.json`, every pack's texts layered), and the marker names
their tags for the page (`languages`); a world file opened natively speaks them through the
pack it finds (`docs/design/locale.md`, *A bundle*). The HUD profiles and the menus of the
packs go beside the file the same way (`hud/<id>.json`, `menus/<id>.json`; the marker's `hud`
and `menus`), so the page of a web export draws the game's own HUD and menus
(`docs/design/hud.md`, *A bundle*). The marker
`game.gamecraft.json` beside the program, or beside the page (which names it in
its head), is what makes the window start the game instead of the example world
(`design/formats.md`, *A bundled game*).

## Captured motion

A character's clips may come from a motion capture. The engine puts a capture on a skeleton by
the joints' names and keeps a **recipe** (the source file and the numbers given), never a
baked clip, so the clip is rebuilt whenever the model is read (`design/mocap.md`). With a
project open:

- Bring the capture into the pack under a licence record, as an image:
  `asset.import {file: "walk.bvh", to: "motions/walk.bvh", license, author, source_url}`. A
  `.bvh` motion or a `.clip.json` clip file is taken as an image is, and refused unless it
  reads.
- `anim.import {path: "game/assets/motions/walk.bvh", model: "game/assets/models/mannequin.glb",
  name: "walk", to: true}` reads the motion, puts it on the model's skeleton and writes the
  clip list beside the model (`models/mannequin.glb.clips.json`, its source named relative to
  the model). From then on the clip is played in place of the model's own clip of that name,
  in `view.render` and in the window; the world does not change. The answer is the report of
  the retargeting: each joint of the file and the joint it became, what was left out, the
  scale, the speed and the foot contacts.
- A capture that walks in place takes `speed_mps`; a BVH file in centimetres takes `unit_m: 0.01`
  (the default); `anim.check {path, model}` says in sentences whether a clip is well formed,
  on the ground and still where a foot is planted; `anim.get` returns it as it was built and
  `anim.list` says what a file holds.

## Projectiles and behaviour

Fighting is three components and two commands; they name no weapon, a pack fills them in.

- **`launcher`** on any entity fires projectiles: point masses flown with gravity, the G7 drag
  function, the air's density (from `environment.temperature_c` at y = 0 and
  `environment.sea_level_m`, by the standard atmosphere) and the wind (from
  `wind_direction_deg`, `wind_speed_mps` at 10 m above the ground and less below it). Give the
  usual G7 ballistic coefficient in lb/in2 times 895.2 as `ballistic_coefficient` (kg/m2). A
  character fires from its eyes while its input holds `fire` (`sim.input {fire: true,
  pitch_deg}`; `pitch_deg` aims up or down without turning the body), every `rate_s`, with a
  `magazine` and a `reload_s`; anything else fires with `sim.fire {entity, yaw_deg?,
  pitch_deg?}`. With `aiming: true` the character aims down its sights: its shots disperse over
  a quarter of the cone, and a first-person picture shows its weapon at the eye
  (`design/held-weapon.md`). Spread (`dispersion_mrad`) is drawn from the world's seed, so the
  same world and inputs give the same shots. A launcher that declares `fire_modes` and
  `zeros_m` takes `fire_mode: true` (one press steps to the next mode; where its
  `parts.selector` has a state of that mode the lever follows it, and `sim.step` says so in
  `shots`) and `zero_adjust: 1 |
  -1` (one setting a tick); `hold_breath: true` while aiming steadies the shots for a while,
  then spoils them (`design/ballistics.md`). `query.aim {from, to, launcher?}` gives the yaw and pitch that
  hit a point or an entity in the current air and wind (`reachable`, `time_of_flight_s`,
  `drop_m`, `drift_m`); `sim.input {face_entity}` keeps a character facing a target with the
  pitch for the drop.
- **Hits.** A projectile hits the terrain, any shape (solid or not), the collider of a model
  (its box, its parts or the hulls of a `convex` collider), the trunk of every standing tree (a
  column as wide and as long as its trunk, health or no health: cover, since 2026-12-21; the
  `hit` is against the tree and takes its `health` down only when it has one, and the crown
  above the trunk, a shrub, grass and a felled tree are passed through) and characters (a
  capsule from feet to head): a `hit` event `{projectile, shooter,
  target, point, normal, speed_mps, energy_j, material?, depth_m?, zone?, plate?}`; `target` is
  null for the terrain. `sim.step` and `sim.state` list the `projectiles` in flight, with each round's
  `energy_j` and how many surfaces have `turns` it.
  a `down` event `{who: shooter, target, zone?}`; a character that is down stops and takes no
  input. A landing from a fall faster than 6 m/s takes health by the speed alone (`armor` does
  not count): a `fall` event `{who, speed_mps, damage}`, then `down` with `who` and `target` the
  character when its health is used up. A limb's zone may declare a bone (`bone_radius`): a
  round that passes through it breaks it, a `fracture` event `{target, limb, zone, point}`
  comes before the `hit`, the limb is disabled at once and a broken leg keeps the body prone
  however it is asked to stand (`sim.state` lists `limbs.broken`;
  `design/ballistics.md`, *Bodies*).
- **Hearing.** A shot gives a `heard` event `{who: listener, target: shooter, point}` to every
  character within the launcher's `sound_range_m`. A world with `sound` settings (`sound.set`)
  hears by level instead, and when the sound reaches the ear (343 m/s): `{who, target, point,
  kind, level_db, arrive_tick, arrive_offset_s, distance_m, direction_deg}` for a shot's
  `blast` (with its `distance_band`), a supersonic round's `crack` or a passing round's
  `flyby` (with its `miss_m`), a `footstep` (with the material under the foot as `surface`) or
  an `impact`, to every character whose ear is above `threshold_db` (`design/sound.md`);
  `sim.listen {at}` puts an ear of your own at a point (its events have no `who`), and
  `sound.audible {at, at_tick?}` lists what reaches a point and when (a window of 60 ticks
  either side of `at_tick`, by arrival); `audio.ambience.state {at}` says which ambience layers
  of the project's packs sound for a listener, by the weather and the audio zone it stands
  in, and how loud and how dull each is there (`volume_db`, `lowpass_hz`: a layer's
  `by_environment` may give them per environment). A vehicle whose component has a `sound`
  block sounds by itself: `audio.vehicle.state {at, facing_deg, seated_in?}` says which of its
  loops sound for a listener (an engine's two nearest its rpm, on load and off load by the
  throttle, with gain, pitch, level at the ear, side and the cabin's low-pass from a seat) and
  which one-shots are on their way (`design/sound.md`, *Engines*). A pack's sound files come from its own
  `assets/` or from a pack it depends on, like its models. What
  the window *plays* of it is a pack's business: a launcher's `sound_event` names an event of
  the pack's `sounds.events` whose layers the window mixes by distance, by the environment of
  the `audio_zone` the listener or the sound is in, and by whether the listener is the
  shooter; none of that changes an event or a hash (`design/sound.md`, *Layers*).
- **The mixer and music.** A world's `audio` lists buses beside the engine's `master`,
  `effects`, `music`, `ui` and `voice` (`audio.bus.add`, under one of them), each with a volume
  and a mute that `audio.bus.set` changes, at once or over a fade, and ducks (`audio.duck`: the
  music under speech). Tracks are data too (`music.add`: files under `assets/`, with their
  licences); `music.play {track, fade_s}` crossfades to one and `music.stop` fades out, from a
  trigger's `do`, a script or you; `music.state` and `audio.bus.list` tell what sounds without
  a sound device. Music is not simulation state: it changes no hash and is in no journal
  (`design/sound.md`, *Music and the mixer*).
- **Seeing.** A character sees another within its view range, its field of view and a clear
  line of sight (the ray maths of `query.line_of_sight`). The range is
  `min(view_range_m * light, 3.912 / extinction)`: `light` is 1 by day and 0.15 at night (sun
  below -12 degrees, linear up to 6 degrees above the horizon), and the extinction is the
  renderer's own for mist (`3.912 * mist^2 / 120` per metre) and rain (`3.912 / (400 * (0.8 /
  rain)^1.5)`), so a fog of 1 hides everything beyond 120 m.
- **Cover.** The leaves of the plants along the line shorten that range (Beer-Lambert over
  their crowns: a character half a metre inside a shrub is seen within about 14 % of it), a
  target that moves is seen 1.5 times (walking) to 2 times (running) as far, and for two
  seconds after its shot a shooter is seen within 300 m wherever the line is clear.
  `gm.sight` gives the `visibility` of each character it sees and says `revealed`; put a
  character in a bush with the bush's `species` from `species.list` and its density in mind
  (`design/ballistics.md`, *Cover in vegetation*).
- **`behaviour`** `{mode: idle | patrol | guard, route, team, view_range_m, fov_deg,
  engage_range_m, aim_error_mrad, reaction_s, search_s}` makes a character an enemy: it walks
  its route or holds its post; on seeing a character of another team (a behaviour's `team` or a
  tag `team:<name>`; a character without a team is left alone) it turns, waits `reaction_s`, and
  fires with its aim error; when it hears a shot or loses its enemy it searches there for
  `search_s`, then returns. A guard with `search_s` 0 and no `cover_search_m` never leaves its
  post, and none of them steps off an edge into a fall that costs it health. Its state is in `sim.step`, `sim.state` and `entity.get`
  (`behaviour: {state, target?, ...}`). It writes the same inputs a player does: send it
  `sim.input` and you play it, until `sim.release {entity}`. Those steps between idle, patrol,
  guard, alert, engage, search and return are a state machine that is data: `graph.get {id:
  "behaviour"}` gives the engine's own, a pack changes it in `graphs/<id>.json` and `ai.set
  {graph}` names the one a behaviour decides with; `ai.inspect` shows the state it is in and
  what it was fed (`design/state-machines.md`, *A behaviour's graph*).
- **A squad that acts together** is a `team` component on an entity of its own:
  `team.add {name, members: ["tag:squad"], leader?, spacing_m?, share_delay_s?, share_loss?,
  bound_s?, report_moved_m?, report_every_s?, report_down?, formation?}`. Out of contact the members keep their places `spacing_m` apart
  behind their leader (the first member, or `leader`), in a `file` (the default), a `wedge` or
  a `line` abreast, over the navigation mesh when their behaviour walks it, and the leader
  waits for a follower more than 15 m behind its place until it is within 5 m (for at most
  30 s; `team.inspect` says `waiting_for`); what one
  member knows of an enemy is told to the others after `share_delay_s`, less `share_loss`
  (`ai.inspect` says who told: `from`); in contact the team takes cover, then bounds: one half
  moves from cover to cover for `bound_s` while the other holds its cover and fires
  from its peeks, and they swap. A patrol, or a guard, crouches while it is wary or alert
  when its behaviour sets `crouch_when_wary` (`ai.set`). A contact is reported again when it
  changed: an enemy `report_moved_m` (default 50 m) from where it was reported, a count that
  differs, or an enemy down (`report_down`), at most once every `report_every_s` (default 5 s);
  a new enemy never waits.
  `team.set` changes a team, `team.remove` ends it, `team.inspect` shows who leads now, every
  member and the overwatch (`design/ai.md`, *Teams*).
- **Who fights whom** is data: `side.relation {a, b, relation}` says how two sides stand to
  each other, `friend`, `neutral` or `enemy`, the same both ways, from then on. A side is a
  behaviour's `team` or a `team:<name>` tag; two sides nobody named are enemies, as they always
  were, and the document's `sides` section holds the pairs (`world.inspect` shows it, and
  `gm.overview` every pair as `relations`). The command works while the world plays: from the
  next tick a character that sees an enemy reacts, and what it knew of a side it no longer
  fights is gone, so a game master turns an ally into a foe, or ends a battle, with one command
  (`design/ai.md`, *Sides*).
- **Workers do tasks** (`design/tasks.md`): `task.add` marks work at a place (a kind of work, how
  long one work takes, whether it repeats, how many may do it at once), `worker.set` gives a
  character the kinds of work it takes, and the simulation brings each worker to the nearest open
  task and keeps it there for the duration; what a kind of work *does* is yours: triggers and
  scripts on `task_started` and `task_done` (`$who` the worker, `$target` the task's entity).
  `task.set` changes a task (open again), `task.remove` ends it, `task.inspect` says who holds
  what and whether a task is used up or stalled.
- **Scenarios** react with triggers on `hit`, `penetrate`, `ricochet`, `down`, `wounded`, `bleeding`, `treated,
  `heard`, `contact` and `contact_lost` (a team, or a behaviour on its own, first reacts to an
  enemy, and knows none any more for ten seconds: once each; `$who` the member, `$target` the
  enemy), `report` (a member with the AI numbers sees an enemy nobody of its team reported in
  that contact: once per enemy, and again when it changed (`again` is `moved`, `count` or
  `down`; at most once every `report_every_s` of its team); the event says who, how many and
  where, a bearing, a distance and the named place, with its words by key in the language in
  use, `ai.reports` lists the reports of the run, and a trigger's `message.show` with
  `"text": "$report"` relays the words to the players in their own languages; `design/ai.md`,
  *Teams*, *Reporting what was seen*), `vault`, `action` (a pack's own action turned on or off), `lamp` (the `flashlight` switched
  a light), `weapon` (a character switched the slot in its hands; `from` and `to` filter by
  the slots' names), `fall` (a landing after a fall cost a character health, on the ground or
  in water deep enough to swim in: `$who` is the character, and the event says the speed and
  the damage; `design/falls.md`), `splash` (something met the surface of water:
  `max_speed_mps` 50 waits for a body that falls in and not for a round; the splash is a sound
  too in a world with `sound` settings: `design/sound.md`, *The splash*), and `plant_felled`,
  `trunk_landed` and `entity_broken` (a plant was cut down and its trunk is going to fall, the
  trunk came to rest, an entity broke into pieces: `design/physics.md`, *Felling and breaking*),
  and `spawned` (a command, a trigger or a script placed something in the running world: filter
  with a bare `tag` or `prefab`, and fill the crate that arrives with `inventory.spawn` into
  `{container: "$target", slot}`: `design/scenarios.md`, *What arrives*);
  `who` and `target`
  filter by entity or `"tag:<tag>"` (never a tag for what broke: it is gone when the event
  comes). "When the last enemy is down": a trigger on `{"event": "down",
  "target": "tag:enemy"}` that adds 1 to a variable, and one on that variable reaching the count
  that sets the objective done. "When the three oaks on the plot are down": the same two
  triggers on `{"event": "plant_felled", "target": "tag:oak"}`; a trigger on `{"event":
  "trunk_landed", "target": "tag:oak"}` that sets a variable waits for a trunk to lie still
  before a machine is sent in. A tree that has a `health` component can be shot down instead of
  cut: a round stops at its trunk and the one that uses up its health says `plant_felled` with
  the shooter as `who`, so the same triggers fire; a tree without `health` stops the round all
  the same and takes nothing (`decisions.md`, 2026-12-21).

## A running window: the bridge

A person can be in the world while you change it. The native window takes the same commands
between two of its frames, on a control socket; the MCP server reaches it with `--bridge`:

```sh
gamecraft --control /tmp/gamecraft.sock worlds/valley.gamecraft &
gamecraft-cli mcp --bridge /tmp/gamecraft.sock
```

- **You are in the window's session.** `command_run` and `command_batch` change the running
  world the person walks in, from the next frame on. `command_list` says what the window allows
  (`enabled`): it writes nothing (`file.save` is refused: the person saves), and `view.render`
  has no renderer there.
- **Look with `doc_render_preview`.** Over the bridge it is the window's own frame
  (`view.screenshot`): what the person sees, with the window's camera. There is no camera or
  size to choose.
- **The window steps the game itself**, 60 ticks a second while the person plays: do not
  `sim.step` to pass time. Read `gm.overview` or `sim.state` for the tick and the state hash.
  `sim.input` drives a character until the person's own keys replace it: never send it to the
  character the person plays. Direct the game as its game master (the prompt `direct_scenario`,
  the guide `gamecraft://guide/game-master`).
- **One agent at a time** holds the socket. A window that is missing or closed is an error of
  the call that needed it: start it with `gamecraft --control PATH` and ask again; the server
  keeps running meanwhile.
- `--stdin` does the same for a window started as `gamecraft --stdin`, with the replies on its
  stdout.

Everything else is as above: the commands, the units, the errors and the hash.

## Playing in the browser

The window's page is the same window, built for WebGPU: `trunk build --release` in
`apps/gamecraft` (the build lands in `apps/gamecraft/dist`), or a bundled game made with
`cargo xtask export --target web`. It has no control socket, so an agent reaches it through
what the page is given in its address, and reads it through what it lays open beside the
canvas. Serve the build and the files it names over HTTP (any static server; the smoke
scripts under `apps/gamecraft/browser-smoke` bring one) and open the page with:

- `?world=http://HOST/world.gamecraft`: the world it opens. Without more the start menu waits
  for Play; `?play` starts at once. `quality=low` is for a machine without a GPU,
  `memory=<MiB>` streams the ground within that budget, and `lang=`, `palette=`, `fov=` are
  what the native flags are.
- `?script=http://HOST/script.json` and `?ticks=N`: the page follows a script and holds at a
  tick, as a headless peer does with `--script` and `--ticks` (2026-12-19). A script is a
  JSON list of `{"tick": T, "input": {..}}`, the parameters of `sim.input` as you would send
  them, each given before its tick steps; the page plays its own character, so the records
  name no `entity`. The keys are taken again once the script is done.
- `?net=ws://HOST:PORT`: the page joins the server of `gamecraft-cli serve --net` and plays
  the character its seat is given. You drive that world through the server (`serve`'s JSON
  lines, or `mcp --net URL` as a seat whose tools answer from the server); the page is one
  more player there.
- `?relay=ws://HOST:PORT/&seat=K&peers=N&name=X`: the page is a peer of a session of peers at
  `gamecraft-cli serve --relay --world WORLD` (`design/rollback.md`, *As built: the page as a
  peer*): every peer simulates the whole world, the page plays the seat's character, and a
  command line peer (`gamecraft-cli join URL --file WORLD --peers N --seat K`) is in the
  same session. The session has a pace (2 by default, `net.open {pace: N}`, a peer's
  `join --pace N`, 0 for none): a peer that stands more than that ahead of the one furthest
  behind waits for it, so a slow one (a page without a GPU draws a frame every few seconds)
  plays its input for every tick, and `net.state`'s `warning` says when one fell behind all
  the same. The page joins once its frames run steady (`?join-at=K`
  for a test that wants it at a given frame), and says on the page why it could
  not.

What the page lays open: `window.__gcNet` is its network brief as JSON (a peer's `net.state`
under `peer`, the script under `script`), `window.__gcNote` the last line the session said,
and the page's console (`tell`) what it was told. A headless Chromium over the DevTools
protocol reads them and takes a picture, as `smoke.mjs`, `net-smoke.mjs` and `relay-smoke.mjs`
do: `node apps/gamecraft/browser-smoke/relay-smoke.mjs --dist apps/gamecraft/dist --cli
target/debug/gamecraft-cli --dir out/relay-page --software-gpu` plays the seesaw scene with
the page as a peer beside a native peer and writes the pictures in `out/`.

## Known limits of M0

- Shapes are boxes, spheres and cylinders; there are no meshes or scripts yet, and packs hold
  prefabs and worlds but no assets yet. What belongs to an entity (a prefab's children, and
  since 2026-12-08 anything attached to it with `entity.attach`) follows `entity.set`, and
  below a rigid body or a character the simulation's tick carries it along.
- Characters do not collide with each other; spheres block but cannot be stood on; plants are no
  obstacles. Rigid bodies exist since M4 (`body.add`: an entity's shape falls, lands and
  sleeps) but are no obstacle to characters yet, nor characters to them.
- A running world has no history; its journal is how a directed session is kept and replayed.
- `intent` is accepted and checked on commands and batches, but not recorded yet.
- The control socket of the window is Unix only so far; a named pipe is planned for Windows.
- Pictures need a GPU: without one, `view.render` and `doc_render_preview` say a renderer is
  needed, and everything else works.

## Worked example

A new world, a noise terrain, a crate, an oak and a character called Scout. Scout walks north;
two seconds later a wall is dropped in its way while the simulation runs; it walks on until the
wall stops it. Each line is one JSON-lines request; the tests run every line and check that each
succeeds and that Scout moved and stopped short of the wall.

```jsonl gamecraft-example
{"id": 1, "method": "engine.execute", "params": {"command": "file.new", "params": {"name": "Example valley", "seed": 7}, "intent": "start from an empty world"}}
{"id": 2, "method": "engine.execute", "params": {"command": "terrain.set", "params": {"kind": "noise", "size_m": 128, "cell_m": 2, "relief_m": 4, "feature_m": 80, "seed": 7}}}
{"id": 3, "method": "engine.execute", "params": {"command": "environment.set", "params": {"time_of_day_h": 17.5, "cloud_cover": 0.3}}}
{"id": 4, "method": "batch", "params": {"atomic": true, "intent": "a crate, an oak and a character", "steps": [{"command": "entity.add", "params": {"name": "Crate", "at": [-6, 4], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1], "color": [0.55, 0.4, 0.25]}]}}, {"command": "entity.add", "params": {"name": "Oak", "at": [8, -10], "components": [{"type": "plant", "species": "quercus-robur", "seed": 1, "growth": 1}]}}, {"command": "entity.add", "params": {"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}}]}}
{"id": 5, "method": "engine.execute", "params": {"command": "world.inspect", "params": {"limit": 10}}}
{"id": 6, "method": "engine.execute", "params": {"command": "sim.start"}}
{"id": 7, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Scout", "forward": 1, "yaw_deg": 0}, "intent": "walk north"}}
{"id": 8, "method": "engine.execute", "params": {"command": "sim.step", "params": {"seconds": 2}}}
{"id": 9, "method": "engine.execute", "params": {"command": "entity.add", "params": {"name": "Wall", "at": [0, -8], "components": [{"type": "shape", "kind": "box", "size": [6, 2, 0.5], "color": [0.6, 0.6, 0.6], "solid": true}]}, "intent": "drop a wall in Scout's way"}}
{"id": 10, "method": "engine.execute", "params": {"command": "sim.step", "params": {"seconds": 4}}}
{"id": 11, "method": "engine.execute", "params": {"command": "sim.state"}}
{"id": 12, "method": "engine.execute", "params": {"command": "sim.stop", "params": {"keep": false}}}
{"id": 13, "method": "engine.execute", "params": {"command": "world.inspect", "params": {"entities": false}}}
```

What happens:

- Line 1 starts an empty world named "Example valley" with seed 7 and a new history.
- Line 2 makes a 128 m square of gentle hills (4 m from trough to peak) sampled every 2 m; the
  answer has the height range.
- Line 4 adds three entities in one atomic batch (one undo step), each with its base on the
  ground: entity 1 the crate, 2 the oak, 3 Scout.
- Line 6 starts playing. Line 7 asks Scout to walk forward facing north (`yaw_deg` 0); line 8
  steps 2 s (120 ticks): Scout walks at 1.6 m/s and is about 3.2 m north of where it started
  (z about -3.2), on the ground.
- Line 9 runs while the simulation runs: the wall (6 m wide, 2 m high, 0.5 m deep, from z -8.25
  to -7.75) is added to the running world, not to the document.
- Line 10 steps 4 s more. Scout walks on until the wall pushes it back: it stops with its
  0.3 m radius against the wall's south face, at z about -7.45, while its input still asks it to
  walk. Line 11 reads the tick (360), the state hash, Scout's position and its stored input.
  Run lines 1 to 11 again on a fresh server and the hash is the same.
- Line 12 throws the running world away (`keep: false`): line 13 shows the document as built,
  three entities and no wall. With `"keep": true` the wall and Scout's new place would have
  become the document, as one undo step.

To look at it, add `{"command": "view.render", "params": {"follow": {"entity": "Scout"}}}` (or the
MCP tool `doc_render_preview {"follow": {"entity": "Scout"}}`) while playing, on a server with a
renderer.

## A second example: a yard of crates

Crates on flat ground, each a rigid body, and what their ticks cost. Each line is
one JSON-lines request; the tests run every line and check the counts.

```jsonl gamecraft-example
{"id": 1, "method": "engine.execute", "params": {"command": "file.new", "params": {"name": "Crate yard", "seed": 11}, "intent": "a fresh world"}}
{"id": 2, "method": "engine.execute", "params": {"command": "terrain.set", "params": {"kind": "flat", "height_m": 0}}}
{"id": 3, "method": "engine.execute", "params": {"command": "entity.scatter", "params": {"count": 400, "center": [0, 0], "radius_m": 16, "min_distance_m": 1.2, "components": [{"type": "shape", "kind": "box", "size": [0.6, 0.6, 0.6], "color": [0.55, 0.4, 0.25]}, {"type": "body"}]}, "intent": "crates on the ground"}}
{"id": 4, "method": "engine.execute", "params": {"command": "sim.start"}}
{"id": 5, "method": "engine.execute", "params": {"command": "sim.state", "params": {"hash": false}}}
{"id": 6, "method": "engine.execute", "params": {"command": "sim.step", "params": {"ticks": 1}}}
{"id": 7, "method": "engine.execute", "params": {"command": "sim.state", "params": {"hash": false}}}
{"id": 8, "method": "engine.execute", "params": {"command": "sim.step", "params": {"seconds": 2}}}
{"id": 9, "method": "engine.execute", "params": {"command": "sim.state", "params": {"hash": false}}}
{"id": 10, "method": "engine.execute", "params": {"command": "sim.stop", "params": {"keep": false}}}
```

What happens:

- Line 3 asks for 400 crates, each with a `body` component, a metre and a quarter apart at the
  least within 16 m of the origin, each with its base on the ground. The circle has room for
  362 of them (`placed: 362`), and that is what the world gets.
- Line 5 reads the state before the first tick: every count of `work` is 0.
- Line 6 steps one tick. Line 7's `work.physics` says the physics stepped 362 bodies, all
  awake (`awake_bodies: 362`, `sleeping_bodies: 0`), each already in contact with the ground
  (`contact_pairs: 362`, `touching_pairs: 362`); `solid_tests`, `character_tests` and
  `task_looks` are 0, as nobody walks or looks for work.
- Line 8 steps two seconds (120 ticks). Line 9's `work.physics` says `awake_bodies: 0,
  sleeping_bodies: 362`: the crates lie still and sleep, each still in contact with the
  ground, and a tick of this world now costs almost nothing. A `body.impulse` on one of them
  would wake it, and the next `sim.state` would say `awake_bodies: 1`.
- Line 10 throws the running world away, as the first example does.

## A third example: half a stack on the inventory screen

What a person does on the inventory screen is a command first. Scout carries sixty rounds in
one pouch; a command takes thirty of them off into a stack of their own, in the same slot, and
the screen's count entry does the same on one of the halves. Each line is one JSON-lines
request; the tests run every line and check the three stacks.

```jsonl gamecraft-example
{"id": 1, "method": "engine.execute", "params": {"command": "file.new", "params": {"name": "Half a stack", "seed": 3}, "intent": "a fresh world"}}
{"id": 2, "method": "engine.execute", "params": {"command": "terrain.set", "params": {"kind": "flat", "height_m": 0}}}
{"id": 3, "method": "engine.execute", "params": {"command": "prefab.add", "params": {"id": "rounds", "name": "Rounds", "components": [{"type": "item", "mass_kg": 0.01, "volume_l": 0.001, "tags": ["ammo"], "stack_max": 60}]}}}
{"id": 4, "method": "engine.execute", "params": {"command": "entity.add", "params": {"name": "Scout", "at": [0, 0], "components": [{"type": "character"}, {"type": "container", "slots": [{"name": "pouch", "max_count": 120}]}]}}}
{"id": 5, "method": "engine.execute", "params": {"command": "inventory.spawn", "params": {"prefab": "rounds", "count": 60, "into": {"container": "Scout", "slot": "pouch"}}, "intent": "a stack of sixty rounds, item 2"}}
{"id": 6, "method": "engine.execute", "params": {"command": "inventory.move", "params": {"item": 2, "count": 30}, "intent": "half of it becomes item 3, beside it"}}
{"id": 7, "method": "engine.execute", "params": {"command": "ui.open", "params": {"screen": "inventory", "for": "Scout"}}}
{"id": 8, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "split", "item": 3}, "intent": "the count entry opens at half of item 3"}}
{"id": 9, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "split_count", "by": 5}, "intent": "the count goes from 15 to 20"}}
{"id": 10, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "split", "item": 3}, "intent": "the split is made with the entry's count"}}
{"id": 11, "method": "engine.execute", "params": {"command": "ui.state", "params": {}}}
```

What happens:

- Line 5 puts one stack of sixty rounds in Scout's pouch (a prefab's `stack_max` says how many
  units one item may hold): the world's second entity, since Scout is the first.
- Line 6 is the command: `count` units come off the stack into a new item beside it, in its
  own slot. The answer names it (`item: 3`) and where it lies (`to: {container: 1, slot:
  "pouch", index: 1}`); the stack it came off keeps the other thirty.
- Line 7 opens the inventory screen for Scout. Line 8 is a press on the second stack: the
  screen's count entry opens at half of it, and the answer says `split: {item: 3, count: 15,
  of: 30}` while `sent` is empty, since nothing reached the world. Line 9 moves the count to
  20 (its plus and minus keep it from 1 to one less than the stack).
- Line 10 is the second press: the screen sends `inventory.move {who: 1, item: 3, count: 20}`,
  the command of line 6 with `who` (on a world that is not playing it lands at once; while
  playing it is Scout's own move, landed after the slot's access time). Line 11 shows the
  pouch with three stacks: 30, 10 and 20 rounds.
- `count` must be from 1 to one less than the stack: `{"item": 3, "count": 10}` is refused
  naming the nearest valid value, 9, since the whole stack is no split (`to` moves a whole
  stack), and an item on the ground is refused too (give `to`). A refusal is the screen's
  (`refusal` in `ui.state`) as well as the command's error.
