# Effects

Particles (smoke, dust, sparks, splashes) as data, drawn by VisionCraft's particle pass. An
**effect** is an **emitter**: everything needed to let particles out, in metres and seconds.
The world says where emitters stand and what they let out; the engine says when one starts
(a command, a hit, a wheel on soft ground); the **host that draws** steps the particles and
hands them to the renderer. The simulation never reads a particle, no particle is in the world
document, in the state hash or in an undo step (`decisions.md`, 2026-12-06).

## The emitter as data

`gamecraft_world::Emitter` is one struct, every field with a default and a range that
[`World::validate`] and the commands check by name (`effect.size_m[0]`, "it must be a finite
number from 0.01 to 100 metres"):

| Field | Meaning | Range, default |
| --- | --- | --- |
| `shape` | Where a particle is born, in the emitter's frame: `point`, `sphere` (`radius_m`), `box` (`box_m`, centred) or `cone` (the disc of `radius_m` across `direction`). | `point` |
| `direction` | Where its particles go, in the emitter's frame; normalised when it is not a unit vector. | `[0, 1, 0]` (up) |
| `emission` | `{kind: "burst", count}`: `count` particles at its start, then nothing. `{kind: "rate", per_s}`: `per_s` particles a second until it is stopped or `duration_s` is over. | a burst of 100 |
| `duration_s` | How long a rate emitter goes on. | none: until stopped; at most 3600 s |
| `lifetime_s` | Each particle's life, `[min, max]`; the longer end is what a host keeps of an emitter's past. | `[1, 2]`; 0.05 to 60 s |
| `speed_mps` | Each particle's initial speed, `[min, max]`. | `[1, 2]`; 0 to 1000 |
| `spread_deg`, `angle_deg` | Each particle's direction is within `spread_deg` of `direction`; a cone emits within its half-angle `angle_deg` whatever the spread. | 30; 0 to 180 and 0 to 90 |
| `gravity` | A factor of 9.81 m/s2 downwards; negative is buoyant (smoke). | 0; -10 to 10 |
| `drag` | How fast a particle takes the speed of the air it moves in, 1/s. | 0.5; 0 to 50 |
| `wind` | How much of the world's wind (`environment.wind_*`) that air has. | 0; 0 to 1 |
| `size_m` | A particle's size at its birth and at its end, `[start, end]`: it may shrink. | `[0.1, 0.3]`; 0.01 to 100 m |
| `color` | Its colour and opacity over its life: 1 to 16 keys `[r, g, b, a]`, linear, 0 to 1, spread evenly from birth to end. | opaque white |
| `spin_degps` | The most a particle turns, either way. | 0; 0 to 2864 |
| `blend` | `alpha`: over what is behind it, sorted back to front (smoke, dust, water). `additive`: added to it, unsorted (sparks, fire). | `alpha` |
| `sprite` | The generated sprite it is drawn with: `puff` (smoke, dust) or `dot` (a droplet, a spark). No asset. | `puff` |
| `lit` | Lit by the sun and the sky (its colour is an albedo) or shown as it is. | true |
| `seed` | The seed of its chances: the same seed, origin and time give the same particles. | 1 |

An emitter is written as a **preset and its overrides**: the `effect` component, a material's
`effect` and the commands' `emitter` all take a `preset` and any field of the table above over
it. A preset is one of the engine's four (`smoke`, `dust`, `sparks`, `splash`:
`gamecraft_world::effect::PRESETS`): the emitter of a slow grey column of smoke, a burst of
sand-coloured dust that settles, a shower of short-lived embers added over the scene, and a
crown of droplets; or one a pack names in its `effects.json` (*A pack's presets*, since
2026-12-07). A world file writes an override only when it is set, so `{"type": "effect"}` is
whole.

## Three places

1. **The `effect` component** (`gamecraft_world::Effect`) is a **standing emitter** on an
   entity: smoke from a fire, steam from a vent, spray under a waterfall. Its emission is a
   rate (a burst is `effect.burst`: a component that overrides `count` is refused). It stands
   at the entity's position plus `offset_m`, in the entity's frame, and is turned as the entity
   is (yaw, pitch and roll); `direction` is in the entity's frame. It follows its entity as a
   shape does. It is decoration like a `decal` or a `glow`: nothing collides with it, no ray
   or projectile meets it, and the simulation simulates the same with it as without. It goes
   on and comes off with the generic component commands (`entity.add`, `entity.set_component`,
   `entity.remove_component`) and is listed by `component.list`.
2. **A material's `effect`** (`Material.effect`) says what a surface of that material does when
   something meets it: the burst a projectile's hit raises, what a splash on it raises when it
   is the material of a water area, and what wheels rolling on it raise when it is not `hard`.
   `"none"` raises nothing. It is the override of the engine's defaults (below): a pack that
   gives its materials gives their effects; a mod that changes the `material` component of an
   entity changes what a hit on it raises.
3. **Runs** are session state (`gamecraft_engine::EffectRing`): every emitter the world shows
   at the moment, with the tick it started, the tick it was stopped, and **where it stood at
   every tick since** (its origin history). Filled by the commands, by the defaults and by the
   standing components; read by `query.particles` and by a host that draws. Never in the
   document, never hashed, never an undo step; forgotten with the running world at `sim.stop`.
   `effect.emit`, `effect.burst`, `effect.stop` and `effect.clear` are recorded in the journal
   when sent from outside, as `sound.emit` is, and a trigger's `do` may run them.

## What starts an effect

- **A command.** `effect.burst` lets `count` particles out at once at a point or at an entity
  (`at`, or `entity` and `offset_m` in its frame), the frame turned `yaw_deg` about up; the
  emitter's own `direction` (a preset's is up) says where the particles go, and an override of
  it makes a puff rise off a wall. `effect.emit` starts a rate emitter
  there until `effect.stop`, its `duration_s` or the end of the simulation; attached to an
  entity it follows it. `effect.stop` stops a run (its particles live out) or every run;
  `effect.clear` forgets one or every run at once. Each answers the run's `id`.
- **A hit** (`hit` and `penetrate` events; `design/ballistics.md`). A round that strikes the
  terrain or something that is not a character raises a burst at the point, along the
  surface's normal: **sparks** where the surface's material is `hard` (steel, concrete,
  masonry), **dust** on a soft material and on the ground when the terrain names none, or
  whatever the material's `effect` says. A round that went through a wall raises one where it
  went in and one where it came out. A hit on a zone of a vehicle is one of these: the zone
  names no material, so it is the vehicle's own (`material` component), else dust.
- **A hit on a character** (since 2026-12-25) raises a **small dark puff** where the round first
  met the body: the `dust` preset, made small, dark and short (`impact_body`: 12 particles of
  3 to 16 cm that live 0.2 to 0.5 s), one a round however many zones it goes through. A plate
  it wears that is `hard` gives sparks, or what the plate's material says. The character's own
  `material` component changes it (the material's `effect`; it does nothing to how a round goes
  through a body) or switches it off (`"none"`), a prefab's for everyone made of it. What a
  hit raises on the character a picture looks out of is not in that picture
  (`Session::effect_runs_without`): it would stand before the eye, and the HUD tells the player
  that he is hit. The holes in his own body are left out with it (`placed_marks_without`).
- **What a round's card says** (since 2026-12-31; `Ammo::impact`, `design/ballistics.md`, *The
  data*): an `impact` of the card names an `effect` for whatever it strikes, or one per surface
  (`by_surface`, `body` for a character), and that preset is raised in place of the material's;
  `none` raises nothing.
- **A burst** (`burst` event; since 2026-12-31; `design/burst.md`) raises the preset it names at
  its point, once, standing up: the run's `source` is `burst`. A preset with a rate and a
  `duration_s` runs as it is, any other as one burst of particles. The round that burst raises
  no hit of its own, and its fragments leave neither dust nor a hole in what they strike (up to
  512 each); on a body they raise what any round does.
- **A glancing round** (`ricochet` event; since 2026-12-07). A round that bounces off a
  surface raises a **short burst at the glancing point**, turned along the way it flies on
  (its `direction`; a direction that is not usable is up), turned further off the surface as
  far as it takes for the burst's cone to clear it: every particle goes within `spread_deg`
  of the burst's way (40 degrees for the sparks), so a skip of a few degrees would else send
  the better part of its sparks into what it bounced off, where they are not seen (the first
  picture of it showed 4 of 8). The turn is towards the surface's `normal`, in the vertical
  plane of the round's new way, so the sparks still skip off to the side the round flies off
  to; a spread of 90 degrees or more goes straight up. What a hit on the same material
  raises, with a third of its particles (at least 8: `RICOCHET_SHARE`,
  `RICOCHET_COUNT_MIN`) and 60 % of their life (`RICOCHET_LIFETIME_SHARE`). A material whose
  `effect` is `"none"` raises nothing here either.
- **A splash** (`splash` event; since 2026-12-07). A round that meets the surface of a water
  area going down, from above, where the ground lies below the level, or a character that lands
  in one faster than 1 m/s (`SPLASH_MIN_MPS`), raises the water's **splash** where it met it, up: what the
  material of the water area's `effect` says (a burst with its own count, else a burst of the
  count below), else the `splash` preset as a burst of 48 droplets for a round
  (`IMPACT_SPLASH_COUNT`) and 160 for a landing (`LANDING_SPLASH_COUNT`). One event, one
  burst: a round that crosses the surface in a tick that also ends in a hit below splashes
  first and hits after, and a landing is said with its `fall`. A surface below the ground is
  no water and nothing is said. Since 2026-12-08 the event is a trigger event too and, in a
  world with `sound` settings, a sound (`sound.md`, *The splash*).
- **Falling soil** (since 2026-12-25). Soil that leaves a tool (`design/soil.md`): a bucket
  let go, a body tipped through its tail, a heap over a wall, the ridge before a blade. The
  simulation says what left in the tick (`Sim::soil_falls`: how much, over which line, where
  it lands and how wide, which soil, into which body; `tool.inspect` lists it as `falls`), and
  the host shows it, for any tool of any world. A run of **clods** (`soil`) leaves the line, as
  wide as it, out toward where they land, under gravity, and lives as long as the fall takes;
  a fall later a run of **dust** (`soil_dust`) rises where they land, and goes on until the
  last has landed. How many clods and how big follows from the volume a second. Both wear the
  colour of the terrain layer the soil is, or bare earth's (`World::soil_look`, the colour the
  heap is drawn in). A soil says otherwise with its `falls` and `dust` (`soil.define`): an
  effect whose preset gives the look and whose fields go over what follows from the fall, or
  `"none"`. A fall has at most 640 clods in the air (`FALL_PARTICLES_MAX`; past it a clod
  stands for more soil) and 160 puffs of dust; all falling soil together has 4096 particles and
  16 runs (`SOIL_PARTICLES_MAX`, `SOIL_RUNS_MAX`), so that a site full of machines never
  pushes out a world's own fires. What is counted stays the simulation's: the soil is in the
  ground or in the body the tick it leaves, and the heap grows under the clods. Nothing of it
  is stored or hashed.
- **Wheels on soft ground.** A wheel of a vehicle (`design/physics.md`, *Vehicles*) that
  stands on the terrain while the vehicle goes faster than 1.5 m/s raises a rate emitter of
  **dust** at the wheel's contact point, along the ground's normal, when the terrain's material
  is not `hard` or it names none (or whatever that material's `effect` says). It stops 6 ticks
  after the wheel leaves the ground or the vehicle drops under 0.5 m/s, and its particles
  settle. A road has no material of its own: it is the terrain's.

These are the engine's **defaults**, and each is data a pack changes: by the material's
`effect`, by a preset of the pack's own that stands in for one of the engine's (*A pack's
presets*), or by a scenario script that answers a `hit` with an `effect.burst` of its own (the
default burst is raised as well; a material's `effect: "none"` is how a pack turns it off).

## A pack's presets

Since 2026-12-07 a pack names its own presets and changes the engine's, in an optional
`effects.json` at the pack's root (`gamecraft_project::effects`,
`design/projects.md`), as `ammo.json` names its rounds:

```json
{"gamecraft_effects": 1,
 "presets": [
   {"id": "campfire", "preset": "smoke", "per_s": 30, "size_m": [0.4, 1.6]},
   {"id": "embers", "preset": "sparks", "count": 20, "color": [[1.0, 0.3, 0.0, 1.0]]},
   {"id": "sparks", "preset": "sparks", "color": [[1.0, 0.2, 1.0, 1.0]]},
   {"id": "campfire", "removed": true}
 ]}
```

- An entry **builds on a preset that is already there**: its `preset` is always given, one of
  the engine's four or one of the presets before it in the file, in a pack it depends on, or
  in an earlier layer; its other fields are overrides, as an `effect` component writes them.
  So `embers` above is `sparks` with 20 particles in a darker orange, and the entry `sparks`
  **stands in for the engine's** everywhere "sparks" is named from then on: a hit on steel,
  a glancing round, `effect.burst`.
- **Layered by id**, as every card of a pack is (`design/projects.md`): a mod's entry with a
  pack's id builds on the pack's preset and replaces it; `{"id": "...", "removed": true}`
  takes a preset of an earlier layer away (exactly its id and nothing else in the entry; the
  engine's four are never removed: what names them, and every default, must resolve). The
  layers of a project are applied in their order.
- **Checked where it is read.** An unknown field, a field out of range, an id that is not a
  name (letters, digits, `-` and `_`, at most 64: `is_preset_id`; `none` is not one), a base
  that is not there yet, an id twice, more than 128 entries: each is refused naming the file,
  the entry (`presets[2] ("embers")`) and the field. An emitter is not allowed an `offset_m`:
  a preset has no place of its own.
- **Outside the document and the state hash.** The presets are the packs' data, handed to the
  session when a project opens (`session.set_effect_presets`) or by a host that loads packs
  itself; a world file names them and validates against them: an `effect` component, a
  material's `effect` or a command's `emitter` that names a preset nobody gives is refused,
  naming the engine's four and the packs'. The journal of a session keeps the presets it was
  given, so a replay resolves what its entries name. `effect.presets` lists them with their
  origin (`engine`, or the pack's id) and their emitter whole; `query.particles` with a
  `preset` answers its `origin` too.
- A component over a preset that is a burst is still a rate, or refused naming the preset, and
  a field of a component out of range over a pack's preset is refused as over an engine's.
- **A pack's preset decides what the engine's defaults raise** (since 2026-12-27). Where a
  material names no effect, a hit, a splash and a wheel raise one of the engine's defaults:
  sparks of 24 on a hard surface, a low cloud of 36 on a soft one and on bare ground, a small
  dark puff of 12 on a body, 14 puffs a second under a wheel, a splash of 48 (160 for a
  landing). Each is the engine's own numbers over a preset as the world has it. **Where the
  preset is the engine's own, the engine's numbers stand** as they always did. **Where a pack
  replaced the preset** (`dust`, `sparks`, `splash`: an entry of the pack's `effects.json` of
  that id), the pack's numbers win, field by field: a field the pack wrote is drawn as the
  pack gave it, and the engine's default fills only what the pack left as the engine's own
  preset has it. So a pack's `dust` with `"count": 5` gives 5 particles of a hit, in the
  engine's low cloud's lifetime and speed unless the pack wrote those too; a pack's `sparks`
  that wrote only a colour keeps the engine's 24 and the engine's speed in that colour; a
  pack's `splash` with `"count": 7` gives 7 droplets; a wheel on a pack's `dust` of 5 raises 5
  a second, as a material's count is a wheel's rate. The engine tells the two apart by the
  preset's origin (`World::effect_preset`: `pack` `engine` or a pack's id): a host hands over a
  pack's emitter whole and in range, so nothing of it is laid over unless the pack left the
  engine's own number standing there. **What changes for a pack that named a count and never
  got it**: until 2026-12-27 the engine laid its count, lifetime, speed and size over whatever
  a pack wrote for `dust`, `sparks` and `splash`, so a pack's `dust` of 5 raised 36 in the
  engine's cloud and only its colour survived; from now on the pack's count, lifetime, speed
  and size are what is raised. A pack that wants the engine's cloud writes no field but the
  colour, and gets it. Falling soil's dust follows the same rule over the `dust` preset, with
  the soil's own colour over either; a burst asked of a pack's rate is a burst of the
  engine's count.

## Caps

A run asks for room by its **demand**: a burst its `count`, a rate emitter `per_s` times its
longest lifetime, each at most 4096 particles (`EFFECT_BURST_MAX`, and VisionCraft's
`MAX_PER_EMITTER`). At most 16 384 particles are demanded over every run
(`gamecraft_engine::effects::PARTICLES_TOTAL`, VisionCraft's `MAX_TOTAL`): a run that does
not fit is cut to what is left and says `capped`; one that finds nothing is refused by a
command, naming the caps, and dropped by a default (counted in `query.particles` as
`dropped`). At most 64 runs play at once (`RUNS_MAX`, VisionCraft's too): over it, the oldest
that is over goes, else the oldest, with a note. A run is over when it lets nothing more out
and its last particle has died; its origins are kept for its longest lifetime plus 2 s
(`ORIGINS_KEEP_S`), the window in which anything it let out is alive.

## What a host draws

The engine never steps a particle. A host that draws (the window, `view.render`) receives the
runs as plain data (`gamecraft_engine::EffectRun`: the emitter, `start_s`, `stop_s`, and the
origins as `[position, rotation]` with the time of each) and steps them **at the picture's
time**: `gamecraft-render` keeps VisionCraft's particle system (`visioncraft_core::Particles`)
per run and brings it to the clock of the frame. So the same runs at the same time give the
same particles on every platform: a picture repeats, and a film's frames can be rendered in
any order. The state hash does not move: nothing of an effect is simulation state.

- **Origins are kept per tick.** A host that draws every frame steps forward from its last
  frame; a picture taken cold (a command line's `view.render`, a frame of a film) rebuilds
  each run from its origin history. The two give the same particles, particle for particle,
  while the history covers the run from its start; the engine keeps a run's origins for its
  longest lifetime plus 2 s, the window in which anything it let out is alive, so this holds
  for a burst, for a wheel's dust, and for a standing emitter for as long as that after it
  started. An older standing emitter is drawn in a cold picture from its oldest kept origin on:
  the same look and count, not each particle where the window has it. The memory of a
  standing emitter on a still entity is one origin; a trail behind a moving one is as long as
  a particle lives.
- **A picture of a document that does not play** shows its standing `effect` components as
  emitters that have run for 8 seconds (`effects::document_effects`): a developed column of
  smoke, not its first puff, the same in every such picture. In the window they stand still
  at the clock's 0, as wind and water do.
- **A picture while playing** shows the session's runs at the simulation's time; a run
  started in a tick lets its first particles out in the next one. The window draws at the
  time between the last two ticks (`Game::time_s`), so its particles move every frame.
- **A burst needs no stop.** The engine lists a burst with its start for its `stop_s` (it
  lets nothing more out); the stepper gives VisionCraft no stop for a burst, whose count
  comes out in its first step. A rate is stopped when the clock comes to its `stop_s`. A
  stop that lies behind the clock the host drew last (frames skipped while a rate emitter
  started and stopped) cannot be replayed: every run then starts over from what the engine
  kept, which is what a cold picture does (`Stepper::set`).
- **Origins are matched by time**, not by place in the list: the engine forgets a run's
  oldest origins, so the stepper gives VisionCraft the ones after the last time it gave.
- Particles are drawn as camera-facing sprites after the scene's transparents and before the
  rain: alpha ones sorted back to front and lit by the sun and the sky, added ones unlit;
  soft against what they meet; at most 65 536 in a frame (`view.render` answers how many it
  drew under `particles`).

## Proven by

- `gamecraft-render`'s unit tests of the stepper (`particles.rs`): the presets are
  VisionCraft's, field for field; the same runs at the same time give the same particles; the
  window's way (frame by frame, the origin list growing) is a cold picture, for a cart's
  smoke; a burst is drawn cold and warm and gone when it is over; a rate stopped behind the
  clock is a cold picture; a stop ends a run, a run gone is forgotten and the clock back
  starts over.
- `gamecraft-render/tests/particles.rs` (GPU, `out/particles-*.png`): the smoke of an emitter
  that has been going a while is a column over where it stands (81 particles, 19 163 pixels
  changed, its foot at the emitter's pixel and at least 120 pixels of column above it,
  taller than wide); sparks thrown a quarter of a second earlier change the pixels round the
  burst and make them brighter; the same runs at the same clock are one picture, pixel for
  pixel, in a renderer that walked the clock there and in one that started cold; a burst
  whose particles died and no runs change nothing; the smoke of an emitter that travelled is
  far wider than that of one that stood still.
- `gamecraft-render/tests/particles.rs` (GPU, `out/particles-hit-dust-*.png`): the engine's
  own dust of a hit is a small cloud 7 m off (2 687 pixels of a 960 x 540 picture a third of
  a second after the hit, 1 608 two thirds in), and its puffs cover one and a half times what
  their quads stood for from an eye turned away from the axes, as they do from one along them:
  a puff's size is its diameter as seen, now that every quad faces the camera (2026-12-26).
- `gamecraft-engine/tests/it/effects.rs`: a standing effect follows its entity; the commands
  and the caps (a rate of 1000 a second is cut to 682.6 and `dropped` counts one that found no
  room); a hit raises dust or sparks by the material, up along the surface, and a round that
  went through a wall one at its entry and one at its exit; a trigger runs the commands and
  the journal replays them; the state hash does not move; a wheel on soft ground raises dust
  that ends when it brakes, and on steel nothing. Since 2026-12-07: a pack's preset is named
  by a component, a material and the commands, a mod's `sparks` stands in for the engine's,
  the listing tells the origin, bad parameters name the parameter and the presets there, and
  the journal keeps them; a shot into a pond makes one splash at the surface point, of the
  water's material or the preset, and a landing a bigger one where the feet went in, and dry
  land none; a glancing round makes a short burst at the glancing point, turned along the way
  it flies on, a third of what a hit on that material raises.
- `gamecraft-engine/tests/it/effects.rs`: a pack's `dust` with count 5 gives 5 where the
  material names none (a hit, a body, a wheel's rate, and through a session), its size and
  lifetime as it wrote them and the engine's where it did not; a pack's `sparks` keeps the
  speed and colour it wrote and the engine's count; a pack's `splash` of 7 gives 7; a preset
  out of range never gets in, and the engine's stays (2026-12-27).
- `gamecraft-project/tests/it/effects.rs`: the file is read and checked field by field
  (naming the file, the entry and the field); an entry builds on what is there; a mod's entry
  replaces the pack's by id and may remove the pack's, never the engine's; a world's effect
  that names a pack's preset is refused until the catalog is handed over.
- `gamecraft-sim`'s tests (`it/water.rs`, `it/penetration.rs`): the `splash` event is said
  once, where the round crossed the level, before the hit that follows; not outside the
  outline, not over a surface below the ground; a landing in water is said with its fall; a
  ricochet's `direction` is a unit vector off the surface, within its scatter of the mirror
  of its way in.
- `apps/gamecraft/tests/effect_pictures.rs` (GPU, four pictures of 640x360:
  `out/effects-splash-before.png`, `out/effects-splash.png`,
  `out/effects-ricochet-before.png`, `out/effects-ricochet.png`): through the window's frame
  path, the splash changes the pixels round the surface point and the glancing burst those
  round the glancing point, far more than in a patch elsewhere.
- `apps/gamecraft/tests/offscreen.rs` (GPU): a hit on a man 4 m ahead changes the picture there
  and leaves no orange in it; the picture through the eyes of the one who is struck is the calm
  one.
- `gamecraft-world`'s tests: a component is a rate, a material's may be a burst, the errors
  name the field and the nearest valid value, the wind the particles follow blows from
  where it comes, and the presets of packs are resolved, listed and checked as the engine's.

## The window draws no hit of its own

Until 2026-12-07 the window drew every `hit` event itself as an emissive ball, a stand-in from
before the particles, above the burst the engine raised at the same place; until 2026-12-25 it
still did so for what raised no burst: a hit on a character's body or on any zone, a vehicle's
too, and the contact of a rigid body. A player who was hit had a flat orange ball of 30 cm
before his eyes for a second. The ball is gone: every hit shows by the burst the engine raises
(above), the same in the window and in a picture.

## Left out, open

- The contacts of rigid bodies (`BodyHit`) raise nothing by default.
- A road or a surface of the terrain by place (its painted layers) has no material of its
  own for effects; the terrain's one material decides.
- A vehicle cannot ask for no dust of its own (a rail car): the ground's material decides.
