# Named clips driven by the simulation

A model's clips are found by name and started by what the simulation says happened, at the
simulation's speed: a game's detailed weapon, made in Blender and exported as glTF, brings its
own shot cycle, reloads and selector, and the engine plays each when its launcher does the
thing, stretched to the launcher's own numbers. Nothing of it is simulation: the clip is the
picture's, and the state hash does not move. Built 2026-12-02 (M6, *Named clips driven by the
simulation*; `decisions.md`, *Clips are the picture's, fitted to the simulation's numbers*).
The keyframe maths is `animation.md` (*Weapon animation without a skeleton*).

## The names

A game and the engine agree on these names (`playback::Clip`); a model is free to have any
other clip too, which a host plays by name.

| Clip | Started when | Fitted to |
|---|---|---|
| `fire` | a shot left the launcher (`sim.step` `shots`: `fire`) | `rate_s` |
| `reload_empty` | the magazine ran empty and the reload began (`shots`: `reload`), when the model has this clip | `reload_s` |
| `reload` | the same, when the model has no `reload_empty` | `reload_s` |
| `dry` | the trigger was pulled on an empty magazine (`shots`: `dry`) | nothing |
| `selector_<mode>` (`selector_semi`, `selector_auto`, ...) | a change of fire mode, where the launcher's selector declares a state of the new mode (`shots`: `selector`, `mode`) | nothing |
| `charge`, anything else | a host plays it by name ([`WorldRenderer::play`]) | what the host gives |

- Every model of the entity that has the clip plays it (its own and its attachments): a
  launcher on a mount whose model has `reload_empty` plays that while the weapon under it
  plays `reload`. A model without the clip plays nothing and nothing is said (the rule of
  `animation.md`). On this base the simulation reports a reload only when the magazine ran
  empty, so a reload is always the empty one; a tactical reload (rounds left) would be a
  second event, and the mapping is ready for it (`playback::Shot` gains a variant).
- **A change of fire mode plays `selector_<mode>`.** The simulation puts the selector lever
  at the state of the new mode where the launcher declares the lever with a state of that
  name, and tells the change in `sim.step`'s `shots` (`shot: ["selector"]`, `mode`: an event
  like `dry`, told once), which maps to the name. While the clip plays the picture shows the
  lever turning; from its end on the state holds it (*The selector and the fire mode*).
- `asset.list` lists a model's clips (`animations`: name, duration, channels), its nodes and
  its levels, which is the model check of today.

## The fit rule

A play of what a launcher did carries the launcher's numbers (`playback::Cycle`: `rate_s`,
`reload_s`), and the clip runs under [`playback::fit`]:

- a clip **longer** than the simulation's duration is **sped up** to end with it: a 0.12 s
  `fire` on a launcher of `rate_s` 0.075 runs 1.6 times as fast and is over at 0.075 s; a
  3.0 s `reload` on `reload_s` 2.4 ends at 2.4 s, and the pose at 1.2 s is the authored pose
  at 1.5 s (half the one is half the other);
- a clip **shorter** than the duration plays **as authored** and holds its last key until the
  duration is over (a cycle's last key is its rest pose): a clip is never played slower than
  it was made, which would look wrong and is a data decision if a game wants it;
- without numbers (no launcher on the entity any more, a clip by name) as authored.

So the pose at a time is a function of the clip, the event's tick, the launcher's data and the
clock, and of nothing else: the same events twice, or a replayed journal (whose `shots` are
the same, tick for tick), give the same pose frame by frame to 1e-9 (`playback.rs`,
`tests/clips.rs`). Nothing enters the state hash: the `shots` of `sim.step` never did, and the
clip is read from the model at the time it plays.

## Parts, levels and sockets

- **Keyframes on the part nodes only**, from frame 0: `bolt_carrier`, `charging_handle`,
  `trigger`, `selector`, `port_cover`, `magazine`, `mag_follower`, `round_top`,
  `round_chambered`, `case`, and whatever else the weapon separates into.
- **A `_LOD<n>` suffix is allowed and matched by the base name**: `bolt_carrier_LOD0`,
  `_LOD1`, `_LOD2` are one part. The reader moves a channel on any level of a part to the
  group's finest node, which every coarser level stands in for (`animation.md`), so **one
  channel drives every level**: a clip authored on `bolt_carrier_LOD0` moves `_LOD1` alike,
  with the same translation at the same time, and a clip that targets a node absent from a
  level (a `charging_handle` that only the finest level draws) is fine: nothing moves there.
  A clip with a channel on two levels of one part keeps the first and says so in `problems`.
- **Sockets** are the `socket_<name>` nodes of `attachments.md`, read by name without the
  prefix: `socket_muzzle`, `socket_eject_port` (its +X is the ejection direction),
  `socket_magazine_well`, `socket_sight` (-Z the sight line, as the hold's), empty nodes in
  the model's own axes, never drawn. They are the convention's places, for a pack and its
  scripts: the engine reads `sight` for the hold (`held-weapon.md`), `eject_port` and
  `magazine_well` for the loose parts (*Loose parts*), and lists them with the nodes. A bare
  `muzzle` or `eject_port` node is not a socket: the host reads no socket without the prefix.
- **A named part is a list of its own** ([`Animation::separable`]): the nodes a launcher
  names in its `parts`, `ejects` or `drops` are separated from the model's prims whether a
  clip moves them or not, so a state can hold their pose and a loose part can be drawn on its
  own; their coarser levels stand in for the finest, as for a channel.
- The frame is glTF's: Y up, metres, the barrel along -Z as an entity faces, the origin of a
  part at its pivot.

## The example weapon

`examples/models/example-weapon.glb` is made by `tools/models/example_weapon.py` (headless
Blender 5.2 LTS, the version the build server keeps; the same bytes on every run, checked
with `cmp`): twenty boxes, two levels for the receiver, the barrel, the stock, the grip,
the bolt carrier, the port cover and the magazine, the four sockets (`socket_muzzle`,
`socket_eject_port`, `socket_magazine_well`, `socket_sight`), and the nine clips `fire`
(0.12 s), `dry` (0.15 s), `reload` (0.9 s), `reload_empty` (1.5 s, ending with the bolt held
back), `charge` (0.5 s), `cover_open` (0.08 s), `bolt_back` (0.2 s), `selector_semi` and
`selector_auto` (0.25 s), keyed on `bolt_carrier_LOD0`, `charging_handle`, `trigger`,
`selector`, `port_cover`, `magazine_LOD0` and `case`. No body, no hands. Its tests declare
the cover, the bolt and the selector as parts, and the case and the magazine as loose parts
(`crates/gamecraft-render/tests/parts.rs`). `crates/gamecraft-render/tests/clips.rs`
reads it, lists what `asset.list` says of it, checks that both levels of the bolt carrier
move with one channel and that the top round rides its magazine, and draws it at the start
and the middle of `fire` (33 px of travel for 10 cm at 1 m, `out/render-example-weapon-{rest,middle}.png`).

## The API

- `gamecraft_render::playback::{Clip, Cycle, Fit, Play, Shot, fit}`; `WorldRenderer::shot(entity,
  shot, at_s, muzzle, cycle)` starts a play of what a launcher did, fitted to `cycle`;
  `WorldRenderer::play(Play)` plays any clip by name. The engine keeps a step's `shots` a
  second (`Session::shots`); the window takes each once (`Session::take_shots`,
  `Game::note_shots`) and `view.render` hands the last second's over with every picture
  (`RenderRequest.shots`, *A host without a window*).
- A play starts at the event's time (the tick times the step), never "now", and the picture
  at that time shows what a live frame shows then (`animation.md`).
- The separable parts of a picture come from one place, `gamecraft_engine::parts_state(sim)`
  (`PartsState {held, loose, out}`; `Session::parts()`), filled into the host's `RenderRequest`
  by `commands.rs` and handed over by whoever draws: `WorldRenderer::set_held_parts`,
  `set_loose_parts` and `set_out_nodes` (*Held part states*, *Loose parts*).
- The shots of the steps come to a host without a window the same way (*A host without a
  window*, below): `Session::shots()` fills `RenderRequest::shots`, and whoever draws hands
  each to `WorldRenderer::shot` with every picture.

## Held part states

Built 2026-12-02 (M6, *Separable parts*). A launcher's `parts` declare, per role, a node of
its weapon's model and the states it holds:

- `cover`: `closed` (the rest pose, no clip) and `open` (`cover_open`). **The first shot opens
  the cover**; only `launcher.part` closes it again.
- `bolt`: `home` and `back` (`bolt_back`). **The shot that empties the magazine holds the bolt
  back**, and it stays back through the reload (`reload_empty` ends on that pose) until
  `launcher.charge` sends it home, as a hand racks the charging handle; the next shot that
  empties the magazine holds it back again.
- `selector`: `at_start` and one state per fire mode, each with its clip. **The lever follows
  the fire mode** (*The selector and the fire mode*): each change of mode puts it at the state
  of the new mode, where the launcher declares one; `launcher.part` moves it by hand too.

The simulation keeps the state of every declared part (`gamecraft_sim::parts::PartStates`) and
moves it by what the launcher does; the states are in the state hash, under the mark
`HASH_MARK_HELD_PARTS`, and only while a launcher declares parts: a world without them hashes
as it always did (the 537 pinned hashes of `gamecraft-wasmcheck` do not move). `launcher.part`
sets a state while the world plays; without a running simulation it sets where the selector
starts in the document (`at_start`, one undo step), and refuses the cover and the bolt: they
follow the shots, there is nothing to set.

In the picture, the pose of the weapon is made as before, then `hold_parts` poses each declared
node on the last pose of its state's clip (`Animation::separable` made the node a list of its
own when no clip moves it): the bolt carrier 10 cm back, the cover swung up 110 degrees about
the hinge on its top edge. A play live at the time that keys the node shows instead, so a
state's clip is seen turning before the state holds it (the selector below).
`crates/gamecraft-engine/tests/parts_cmds.rs` covers the commands,
the refusal sentences, the undo step and the journal replay; `crates/gamecraft-sim/tests/parts.rs`
the states and the hash.

## The selector and the fire mode

Built 2026-12-02, when `feat/parts` met `feat/actions` on `integration/s45`: the parts branch
made the lever data a pack sets by `launcher.part`, and the actions branch gave a launcher fire
modes (`fire_modes`, the `fire_mode` press, `docs/decisions.md` 2026-12-02) without a lever.
They meet in the simulation:

- **The lever follows the mode.** Each press of `fire_mode` steps the mode
  (`Settings::next_mode`) and puts the selector at the state of the new mode when
  `launcher.parts.selector` declares a state of that mode's name (`semi`, `auto`, ...). At the
  start of a world the lever is on the launcher's first mode the same way, so `at_start` stands
  only for a launcher without modes or without a state for its first mode. A mode the lever
  has no state for leaves it where it is; a lever already there moves nothing. The
  state is held state as before: in the hash, shown by `sim.state` and `entity.get`, and
  `launcher.part` still moves it by hand. A launcher without parts keeps none of this and
  hashes as it did before (a pinned hash in `crates/gamecraft-sim/tests/parts.rs`).
- **The change is told once, in `shots`.** `sim.step` hands out `{entity, tick, at_s, point,
  shot: ["selector"], mode}` when the lever moved, as a pull on an empty magazine is told:
  not again while nothing else was fired, and never while the lever stands. The window turns
  it into `Shot::Selector(mode)`, every model of the entity with `selector_<mode>` plays it,
  as authored (no cycle to fit to), and from the clip's end on the state holds the lever. A
  model without the clip simply shows the lever where the state holds it.
- **The clip is authored from the rest pose** (`selector_semi`: 0 to 30 degrees in 0.25 s,
  `selector_auto`: 0 to 60), so the lever starts a play at the clip's first frame, not where it
  was. Blending from the pose before is the playback's to do (VisionCraft), not a second set of
  clips per pair of modes.

`crates/gamecraft-sim/tests/parts.rs` has the states, the telling and the hash;
`crates/gamecraft-engine/tests/parts_cmds.rs` the commands and `shots` through `sim.step`;
`crates/gamecraft-render/tests/parts.rs` the picture (`render-parts-selector-{semi,auto,mid}.png`).

## The parts of a carried weapon

Built 2026-12-02, when `feat/weapon-switch` met `feat/parts` on `integration/s45`: the parts
branch gave a `launcher` held parts, and the switch branch gave a character `weapons`, named
slots each with its own launcher, one of them in its hands (`held-weapon.md`, *Carried in
slots*). They meet on one rule:

- **The parts are the launcher in the hands'.** Wherever the simulation reads a launcher's
  parts, it takes the launcher that acts for the character ([`Sim::launcher_of`]): the slot in
  its hands where it carries `weapons`, else its own. So a character with `weapons` keeps held
  state as soon as the slot in its hands declares parts (it kept none before the two met), the
  lever follows the fire mode of the slot in the hands as its own launcher's does, told in
  `shots` the same way, and `launcher.part` and `launcher.charge` act on the slot in the hands
  (refusing a part it does not have). Without a running simulation, `launcher.part` sets
  `at_start` in the launcher of the slot the document puts in the hands (`active`).
- **A switch draws the parts of the slot drawn.** The held parts become those of the slot drawn
  from the tick of the switch: started where its launcher declares they start, as what the slot
  keeps of its magazine says (the cover open where the slot has fired, the bolt back where its
  magazine is empty), and the selector lever at that slot's fire mode: the one an input stepped
  it to, else its first. The parts of the slot put away are not kept: a cover or bolt set by
  `launcher.part` is where it started again once the slot is drawn again. Each slot keeps its
  rounds, its fire mode and its zero (`held-weapon.md`); its cover and bolt follow from those
  and start over: kept per slot is open, below.
- **In the hash** under `HASH_MARK_HELD_PARTS` as before, from the slot in the hands' parts; a
  switch that draws another slot with parts moves it, and a world whose slots declare no part
  hashes as it did without parts.

A loose part leaves the model a picture draws for the launcher (`parts::weapon_of`): the
character's own model or an attachment mounted on it. A slot's `model` is not drawn anywhere
yet (`held-weapon.md`, *Open*), so nothing comes loose from a slot's model until it is.

`crates/gamecraft-sim/tests/weapon_parts.rs` has the lever, the parts of a slot drawn again,
the commands on the slot in the hands and the hash.

## Loose parts

Built 2026-12-02, with the held states. A launcher declares what comes loose:

- `ejects`: `node` (the spent case), `socket` (`eject_port`), `speed_mps` (at most 100),
  `spread_deg` (the cone's half-angle, at most 90), `spin_rps` (at most 7: the physics caps a
  body at a quarter turn a tick), `mass_kg`, `life_s` (at most 600). **Every shot throws a case**
  out of the port, along the socket's +X within the cone, at its speed and spinning about an
  axis drawn from the world's seed and the launcher's shot number: the same shot throws the
  same way on every run.
- `drops`: `node` (the magazine), `socket` (`magazine_well`), `on` (`reload_empty`), `mass_kg`,
  `life_s`. **The shot that starts an empty reload lets the magazine fall** at half a metre a
  second, turning at 1.5 turns a second.

**The case is the round's** where the launcher names ammunition (2026-12-02,
`ballistics.md`, *The round in the shot*): a round of the catalog may declare its own `case`
(an asset and a node in it), and then every shot of that round throws that node of that asset,
when the host measured the asset and the node; otherwise it throws the launcher's `ejects`
node of the weapon's model, as a launcher that names no round always does. A blank throws its
case all the same; an inert round cycled out by a dry pull is ejected whole, drawn as its case
(the case asset stands for the round). A magazine dropped is never the round's. No entity shows
the case's model, so the renderer uploads it with the scene whose launchers, weapon slots and
magazines name its round, and one the scene does not name (the round is in a stowed magazine,
the catalog changed) when its first case flies (2026-12-23; until then it was never drawn).

Both **start with the weapon's own speed**: a walking shooter's case flies on with the walk.
The part leaves the socket where a picture draws the weapon that has it
(`gamecraft_sim::parts::weapon_of`): the launcher's own model, on the entity's frame, else the
first attachment shown on it that has the socket (a character's rifle in its hand, placed as
`attachments.md` places it); the node's frame is where the node stands in the model. In first
person the held weapon is drawn on the eye's frame (`held-weapon.md`), and its parts still
leave the mounted weapon's sockets: the simulation's, unchanged; the picture hands the
viewer's own over from the drawn weapon's port (*The first person*).

A loose part is a rigid body behind the physics adapter, in **a world of its own**
(`gamecraft_sim::parts::LooseWorld`): the main physics is untouched. It holds the parts, a
patch of the terrain's triangles under where the last one was thrown (8 cells), and the solids
within 6 m (at most 256); the body is a cuboid of the node's bounds with the node's mass,
friction 0.6 and restitution 0.2, and it falls, bounces, rolls, sleeps and lives `life_s` in
ticks. At most 64 are loose; the oldest goes. While they live they are in the state hash under
`HASH_MARK_LOOSE`; nothing is kept in a document.

The picture: `set_loose_parts` draws each part as an instance of the node's own list, with its
levels of detail (at most 256 drawn), as large as it is in the model: the scale of its node is
part of its mesh (since 2026-12-23; a scaled node flew at its unscaled size); `set_out_nodes` takes the nodes **out of the weapon's
model** while their parts are in the world: the case's while a case of that launcher is loose,
the magazine's while an empty reload is under way (`Sim::out_nodes`). An out node is shrunk by
`OUT_SCALE` (1e-5) rather than scaled to zero: VisionCraft's instance matrices must be affine.
`sim.state`, `entity.get` and `sim.fire` list what is loose (`loose`) and what is held (`parts`).

### The first person: out of the drawn weapon's port

Built 2026-12-03 (`feat/fp-loose-parts`). The simulation throws a case from the port of the
weapon as the body carries it; a view through the character's eyes draws that weapon on the
eye's frame, somewhere else (at the hip 14 cm right, 20 cm low and 10 cm ahead of where a
chest socket would carry it). So the viewer's own loose parts, and only those, are **handed
over in the picture** (`gamecraft_render::parts`, `decisions.md`, 2026-12-03):

- **At the shot the part is drawn as if it left the port of the weapon as the view holds
  it**: the simulated pose moved by the distance from the port on the body's weapon to the
  port of the drawn weapon, turned as that weapon is turned against the body's. One tick
  after the shot the case is a tick's flight beyond the drawn port, on the drawn weapon's
  side, flying as the simulation flies it. Both ports are taken at the first frame the
  picture sees the part with its weapon held, and kept for the part's life. Over
  [`HANDOVER_S`] (0.12 s) the move eases to nothing, with no slope at either end
  (`parts::handover`); the turn the same way (a slerp). From `HANDOVER_S` on, and for every
  part that is not the viewer's own, the picture is the simulated pose, bit for bit.
- **Only while the two ports are within [`HANDOVER_MAX_M`], half a metre.** That is one
  weapon drawn at two places a hand's width apart: at the hip, aimed, leaning, and since the
  simulation's carried weapon follows the stance (2026-12-08, `decisions.md`) crouched or
  lying too: 14 cm between the two ports for the engine's crouched character and 16 cm for a
  lying one (the example weapon declares no sight, so the view rests its default sight line
  level with the eye and draws its port 9 cm over the simulation's, level with the bore),
  against 14 cm at the hip standing (`held-weapon.md`, *Lying*). Further apart the
  simulation's weapon is not the weapon as drawn (a mount the picture does not know, another
  model): there no handover, the part is where the simulation has it from the first frame.
- **The share follows the simulation's clock.** It is taken from the part's age in the
  simulation's seconds (`age_s`, from `born_tick` and the tick), so a picture (`view.render`)
  and the window draw the same part the same way at the same tick, whatever the frame rate or
  a pause.
- **Nothing moves in the simulation.** Where a part flies, collides and rests is the
  simulation's and in the state hash; the hashes of a run with loose parts that
  `crates/gamecraft-sim/tests/it/parts.rs` pins are of standing bodies and did not move when
  the handover came, nor when the carried weapon's frame followed the stance (2026-12-08). The
  simulation only tells where each part came out of: `Loose::outlet`, the socket's name and its
  frame in the world at the shot, as the body carries the weapon in its posture (`parts_state`
  hands it to the picture with `id`, `entity` and `age_s`).
- **When nothing is drawn on the held frame** (the third person, a view that holds nothing, a
  weapon put away or gone, a drawn weapon of another model that has no such socket): no
  handover, the part is where the simulation has it. Another character's parts are never
  handed over.
- **Asked of the renderer, not only seen** (`WorldRenderer::drawn_loose_parts`): every part's
  drawn pose and how much of the handover is still in it, and the frame of the held weapon
  (`WorldRenderer::held_frame`), for a test or a host.

`HANDOVER_S` is an **estimate** for a play test (`decisions.md`): under the time in which a
part of a held weapon can land (a magazine leaves at 0.5 m/s downwards, from a socket a metre
and more up), and seven frames at sixty a second, with a move of at most 14 cm that is at its
fastest 1.7 m/s in the middle. `crates/gamecraft-render/tests/fp_loose.rs` has the picture
through the eyes (the case 2.3 cm beyond the drawn port the tick after the shot, at the
simulated place once handed over, the same shot as the simulation has it from outside, and
lying as the simulation has it from the first frame) and `render-fp-loose-port.png`.

## The top round

Built 2026-12-02, with the ammunition catalog in the simulation (`ballistics.md`, *The round in
the shot*). The magazine's visible top round, `round_top`, **shows the round the magazine feeds
next**:

- **Variants.** A model may carry a variant node per round, `round_top.<ammo id>` (the `_LOD<n>`
  suffix allowed, matched by base name as for every part): the one of the launcher's next round
  is drawn and the others are out, from the first shot that makes another round the next (the
  window and `view.render` alike, through `Sim::out_nodes`). A next round the model has no
  variant for leaves every variant out and the plain `round_top` as it is.
- **An empty magazine hides them all**: `round_top` and every variant are out from the shot that
  empties it until the reload ends.
- **Without variants** `round_top` is drawn as the model has it, and is tinted with the next
  round's `tip_color` on the node's tip material where the model marks one: open (below).
- A launcher that names no ammunition shows its top round as it always did, and hides it only
  on an empty magazine.

## Looping clips and blends

A clip of a model's nodes can loop, a play that starts over another on the same node blends in,
and a model can play a clip from the start of the world: a windmill whose sails turn, a flag
that waves, a machine at work. All of it is render-side, on the clock of the picture: no state
hash moves (`decisions.md`, 2026-12-08).

### The file

What a clip is, the file says, beside the `speed_mps` a moving clip has there
(`animation.md`, *The file*), in `animations[i].extras.gamecraft`:

```json
{"loop": true, "blend_s": 0.3}
```

- `loop`: whether a play of the clip starts over at its end. A file writes it only when
  true; a clip without it plays once and holds its last key, as before.
- `blend_s`: over how many seconds a play of the clip blends in over what shows under it on
  the same node. A number from 0 (no blend: the clip takes over at once) cut to 10; absent,
  of another kind or negative: the engine's own 0.15 s
  (`gamecraft_render::playback::BLEND_S`).
- `asset.extras.gamecraft.autoplay`: the name of the clip every entity that shows the model
  plays from the start of the world (`"autoplay": "idle"`). A name the file has no clip of
  plays nothing, and is said where the model is read for a picture
  (`gamecraft_render::ModelData::warnings`). The name is as the file gives it, trimmed.

`asset.list` says of each animation whether it loops (`loop`), how long it blends (`blend_s`,
`null` for the engine's own) and which clip the asset autoplays (`autoplay`, `null` for none).
The host's word outranks the file: a play given `looped` (`gamecraft_render::Play::looped`)
loops a clip the file does not.

### The stack

Per entity, per animated node:

- **Layers.** The model's autoplay clip is the bottom layer, from the start of the clock. A
  play (`WorldRenderer::play`, or a shot's clip through `WorldRenderer::shot`) is a layer from
  its `start_s`, for the nodes its clip keys. Layers are ordered by their start, the oldest
  first.
- **Who owns a node.** At time `t` the owner of a node is the newest layer that has started
  and is not over: a play ends when its clip is over and it does not loop; an autoplay clip
  that does not loop ends too, and holds its last key until a play takes over. Layers under
  the owner are what the owner blends from.
- **The blend.** From the instant the owner took the node (its own start, or the end of a
  layer above it that ended while it was under that one) the owner blends in over its
  `blend_s` from the pose that showed at that instant: the layer that showed then, itself
  blended as this rule says, at most 16 deep (`MAX_LAYERS`; deeper, the owner's own pose).
  Translation and scale go linear, rotation by slerp, through the engine's portable maths
  (`pose::blend_trs`): the same numbers natively and in the browser.
- **The pose at an instant is a function of the clock**, never of the frames drawn: a picture
  at `time_s` (`view.render`) and the window's frame at the same time show the same pose.
- **Loops.** A play of a clip the file says loops starts over at its end; the play then never
  ends until another play takes its nodes. A play fitted to a launcher's numbers
  (`WorldRenderer::shot`: `fire`, `reload`, `dry`) never loops by the file: a shot's clip
  ends, and the kick is over in half a second.
- **A finished play is forgotten** when every clip of it is over, unless an older play on one
  of its nodes still loops and is blending back from its last pose (for `blend_s` after the
  end): then it stays until that blend is over, so the pose stays a function of the clock
  while it changes.

Chosen over a blend of weighted tracks, as a skeleton's NLA has: a node animation without a
skeleton has one transform per node, not tracks per bone to weight, and what shows is that
transform.

### A host without a window

The window keeps each `sim.step`'s `shots` (`Game::note_shots`) and hands them to the renderer
with every frame. A host that draws its pictures from the session (`view.render`, the MCP
server) has no such place, so the engine keeps them: the play log remembers the last second of
the shots the steps reported (`Session::shots()`, never hashed), the host puts them in
`RenderRequest::shots` with the launcher's numbers (`ShotState`), and whoever draws hands each
to `WorldRenderer::shot` with every picture, as the window does (`gamecraft-cli`'s `gpu`). A
flash that is kept already is not kept twice (`Playback::flash`), so the same shot in two
pictures changes nothing the second time.

- **The window takes its shots from the same list** (`Session::take_shots`, 2026-12-08): each
  once, read by the function a host reads a report with (`ShotState::of`). Before, the window
  parsed each step's answer itself and the engine kept a list of its own beside it: two
  readings of one shot that could drift apart. A step reported and a shot taken are one list,
  however many windows and hosts ask.
- **A shot by command (`sim.fire`) shows from the moment it is fired.** It fires in the tick
  the world stands on, and the next step reports it; a picture taken between the two is handed
  what the simulation still holds (`Sim::shots_pending`), so `sim.fire` then `view.render`
  shows the flash. The window hears it with the step, as before.
- **The list is bounded**: a second old ([`SHOTS_KEPT_S`]) and at most `SHOTS_MAX` (256), the
  oldest going first.
- **The answer says what was shown**: `view.render`'s `stats.shots` is `{flashes, kicks,
  clips}`, counted on the picture's clock (`Playback::shots_drawn`): the muzzle flashes that
  show, the kicks that hold what fired, the clips of the shots that play. An agent sees a
  still was taken too late without reading the picture.

## Open

- The tint of the top round's tip (`tip_color` of the next round on the material the model
  marks as the tip): the renderer draws a model's items with the asset's materials and has a
  variant per material only for an entity's emissive override; a tip needs a variant per
  launcher of one node's material, and a way for a model to mark it (a material's
  `extras.gamecraft.tip`). Until then a pack gives its rounds variant nodes.
- The held parts of a carried weapon kept per slot, as its rounds, fire mode and zero are:
  today they are those of the slot in the hands, and a slot drawn again starts its cover and
  bolt over from its magazine (*The parts of a carried weapon*).
- A loose part from a slot's `model`: it waits for that model to be drawn (*Open* in
  `held-weapon.md`).
- ~~A carried weapon's frame that follows the stance: the simulation stands it on the
  entity's frame whatever the stance (`parts::weapon_of`), so a crouched or lying body's
  parts leave from where a standing body carries the weapon, 0.6 m to 1.25 m above where the
  picture draws it, in the third person too; the first person hands nothing over there.~~ Done
  2026-12-08 (`decisions.md`): `parts::carried` carries the weapon as the body does, as far
  under its eyes as it stood, and level with the bore when it lies; the first person hands a
  crouched or lying body's parts over as a standing body's. Open after it: the turn of the
  weapon with the stance, and a weapon carried by a sling half a metre under the eye, which a
  crouched body carries at the handover's limit.
- A change of fire mode blending from where the lever was: since 2026-12-08 the lever's clip
  blends in from the pose that showed (*Looping clips and blends*); a clip per pair of modes
  stays the way for a lever that should travel by a longer arc.
- A slower-than-authored clip on request of the data (a `rate` in `extras.gamecraft`), when a
  game asks for it.
