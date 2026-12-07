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
`effect` and the commands' `emitter` all take a `preset` (`smoke`, `dust`, `sparks`, `splash`:
the engine's four, `gamecraft_world::effect::PRESETS`) and any field of the table above over it.
A preset is the emitter of a slow grey column of smoke, a burst of sand-coloured dust that
settles, a shower of short-lived embers added over the scene, and a crown of droplets. A world
file writes an override only when it is set, so `{"type": "effect"}` is whole.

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
   something meets it: the burst a projectile's hit raises, and what wheels rolling on it raise
   when it is not `hard`. `"none"` raises nothing. It is the override of the engine's defaults
   (below): a pack that gives its materials gives their effects; a mod that changes the
   `material` component of an entity changes what a hit on it raises.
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
- **A hit** (`hit` event; `design/ballistics.md`). A round that strikes the terrain or
  something that is not a character raises a burst at the point, along the surface's normal:
  **sparks** where the surface's material is `hard` (steel, concrete, masonry), **dust**
  on a soft material and on the ground when the terrain names none, or whatever the material's
  `effect` says. A wound is another topic: a hit on a character raises nothing.
- **Wheels on soft ground.** A wheel of a vehicle (`design/physics.md`, *Vehicles*) that
  stands on the terrain while the vehicle goes faster than 1.5 m/s raises a rate emitter of
  **dust** at the wheel's contact point, along the ground's normal, when the terrain's material
  is not `hard` or it names none (or whatever that material's `effect` says). It stops 6 ticks
  after the wheel leaves the ground or the vehicle drops under 0.5 m/s, and its particles
  settle. A road has no material of its own: it is the terrain's.

These are the engine's **defaults**, and each is data a pack changes: by the material's
`effect`, or by a scenario script that answers a `hit` with an `effect.burst` of its own (the
default burst is raised as well; a material's `effect: "none"` is how a pack turns it off).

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
- `gamecraft-engine/tests/it/effects.rs`: a standing effect follows its entity; the commands
  and the caps (a rate of 1000 a second is cut to 682.6 and `dropped` counts one that found no
  room); a hit raises dust or sparks by the material, up along the surface, and a round that
  went through a wall one at its entry and one at its exit; a trigger runs the commands and
  the journal replays them; the state hash does not move; a wheel on soft ground raises dust
  that ends when it brakes, and on steel nothing.
- `gamecraft-world`'s tests: a component is a rate, a material's may be a burst, the errors
  name the field and the nearest valid value, and the wind the particles follow blows from
  where it comes.

## Left out, open

- A pack's own named presets (a catalog file, as `ammo.json`): until then a pack gives an
  emitter in full on its entities and materials.
- Hits on water (a splash), ricochets and the contacts of rigid bodies (`BodyHit`) raise
  nothing by default.
- A road or a surface of the terrain by place (its painted layers) has no material of its
  own for effects; the terrain's one material decides.
- The window still draws its emissive impact puffs (`gamecraft_render::effects::Impact`)
  over the particle burst of a hit.
- A vehicle cannot ask for no dust of its own (a rail car): the ground's material decides.
