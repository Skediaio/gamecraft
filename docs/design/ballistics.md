# Projectiles, ballistics, damage and simple behaviour

The mechanisms prototype P2 (a skirmish: a small map, one rifle, a few enemies) needs, and of
M5's military pack. Status: flight, hits and damage built 2026-11-18 (see *As built*); materials,
penetration and ricochet built 2026-11-29 (*Materials*); hit zones, plates and a round's depth
in tissue built 2026-11-29 (*Bodies*). The rifle, its cartridge and the enemies are pack data;
everything here names no weapon (AGENTS.md rule 16).

## Projectiles

A projectile is a point mass flown by the simulation, not an entity of the document: it lives
only while playing, it is part of the state hash, and `sim.state` lists the ones in flight.

- **Launcher** component on any entity: `launcher {muzzle_velocity_mps, mass_kg, ballistic_coefficient (G7, kg/m2 form: mass / (form factor x reference area)), dispersion_mrad, rate_s, magazine, reload_s, damage_per_joule, muzzle_height_m, max_flight_s, sound_range_m, diameter_mm?, penetrator?}`.
  A pack fills it in for a rifle, a bow, a thrown stone or a mortar. Firing is an input
  (`sim.input {fire: true}`, held fires at `rate_s`) or a command for anything that is not a
  character (`sim.fire {entity, yaw_deg, pitch_deg}`). Dispersion is drawn from the world's
  seeded random stream forked by the launcher's entity id and shot number, so it is
  deterministic.
- **Flight**, per substep of the tick (the tick is cut into `PROJECTILE_SUBSTEPS` so a shot at
  900 m/s moves at most about 2 m per substep):
  - the air: density from the height above sea level (the barometric formula for the
    international standard atmosphere, adjusted by `environment.temperature_c`), and the
    wind as a vector from `environment.wind_direction_deg` and `wind_speed_mps`, stronger with
    height above the ground (a logarithmic profile with a roughness length);
  - drag: `a = -(rho / rho0) * v_rel * |v_rel| * Cd(Mach) / (BC)` with `v_rel` the velocity
    relative to the air and `Cd(Mach)` the G7 reference drag function (a published table,
    interpolated linearly), integrated with a second-order scheme;
  - gravity.
  Rain and mist do not move a projectile; they shorten what characters see (below).
- **Hits**: the segment flown in a substep is tested against the terrain, every shape, every
  model's collider box and every character (a capsule from feet to head). The first hit ends the
  flight and produces a `hit` event `{projectile, shooter, target?, point, normal, speed_mps,
  energy_j, material?, depth_m?, zone?, plate?}`; a projectile that falls below the ground, leaves
  the terrain by more than its size or flies longer than `max_flight_s` ends without one. A
  surface made of a material does not end the flight when the round goes through it or bounces
  off it: *Materials*. A character with hit zones is asked which zone the round entered, and a
  round can leave it and hit the next: *Bodies*.

Oracles: in a vacuum (density 0) the flight is the closed-form parabola; with drag and no
wind the drop and the time of flight at 100 m steps match a published G7 table for one
documented reference projectile within tolerances stated in the test; a crosswind drifts the
shot downwind, more at longer range; a shot fired straight up comes down; same seed, same
hash.

## Health and damage

`health {max, current, armor}`: a hit takes `energy_j * damage_per_joule - armor` (at least 0)
from `current`. Reaching 0 produces a `down` event and the character stops taking input. What
"down" means for a game (respawn, lose, a body that can be looted) is the pack's triggers. A
character with hit zones takes that damage zone by zone, with each zone's share, and a zone's
rule can down it at once: *Bodies*.

## Perception and behaviour

Enough for enemies that patrol and react; navigation proper is M7.

- **Seeing**: a character sees another when it is within `view_range_m`, within its field of
  view, and `query.line_of_sight` from eye to eye (and to the chest) is clear. The range
  shrinks with the light (night, sun elevation), with mist and rain (the same extinction the
  renderer uses for its fog, so what a player cannot see in the picture an enemy cannot see
  either) and with the target's cover in vegetation (later).
- **Hearing**: a shot produces a `heard` event for every character within a range that falls
  with distance.
- **Behaviour** component: `behaviour {mode: "idle" | "patrol" | "guard", route: [[x, z], ...], team, engage_range_m, aim_error_mrad, reaction_s}`.
  A small state machine run by the simulation: patrol walks the route; on seeing a character
  of another team it turns, waits its reaction time and fires at it with its aim error; on
  hearing a shot it turns towards the sound and searches there; it returns to its route when
  it has seen nothing for a while. Its decisions are made from the same input records a player
  uses, so an agent can take over any enemy by sending input.

## Materials

What a surface is made of, and what a round does there: stop in it, go through it or bounce off
it. Built 2026-11-29 (M5 step 2). A world that names no material anywhere writes the text it
always did, keeps its hash, and every round stops at the first thing it meets.

### The data

- **The table.** A `materials` section of the world document, by name (a plain name: letters,
  digits, `-` and `_`, as a layer name), at most 256. The engine defines the fields; a pack gives
  the names and the numbers. Fields left out are the default and are not written.

  | Field | Meaning | Range |
  |---|---|---|
  | `resistance_mpa` (required) | Penetration resistance `R`: the energy a round leaves behind per metre of its path through the material and per square millimetre of its front. A megapascal is a joule per cubic millimetre, so this is joules per square millimetre per metre of path. | above 0, at most 1e6 |
  | `hard` | A round's `penetrator` counts against it (steel, concrete, masonry, where mass per front says more than energy). Soft materials take energy only. Default false. | |
  | `ricochet_deg` | A round that meets the surface at an angle below this, taken between its path and the surface, bounces off instead of going in. Default 0: never. | 0 to 90 |
  | `deflect_mrad_per_m` | How much a round that goes through is turned: the half-angle of the cone it leaves in, per metre of its path through the material (at most 10 degrees whatever the path). Default 0. | 0 to 10000 |
  | `density_kg_m3` | Its density, for what a pack weighs by it (a sandbag, a plate). The simulation does not read it. | above 0, at most 30000 |

  A starting table for a pack (tuning: the figures the sources give, and rules of thumb where
  they give none; `docs/decisions.md`, *A round goes through a material by its energy per front*):

  | Name | `resistance_mpa` | `hard` | `ricochet_deg` | `deflect_mrad_per_m` | `density_kg_m3` | Basis |
  |---|---|---|---|---|---|---|
  | `drywall` (gypsum board, plywood) | 270 | no | 0 | 300 | 800 | a 5.56 ball round through 19 boards of 12 mm and still going |
  | `wood` (pine to oak planks) | 60 | no | 5 | 400 | 600 | tuning |
  | `glass` (a window, a car door) | 120 | no | 8 | 80 | 2500 | tuning |
  | `earth` (packed soil, sandbags; the ground) | 100 | no | 20 | 500 | 1600 | 0.52 m for a 5.56 and 0.57 m for a 7.62 NATO at 100 m |
  | `mud_brick` (adobe) | 200 | yes | 15 | 300 | 1700 | tuning |
  | `concrete_block` (hollow, 190 mm; its air is folded into `R`) | 450 | yes | 20 | 250 | 1700 | an EPR round through the block at 40 m |
  | `concrete` (poured, reinforced) | 700 | yes | 15 | 250 | 2400 | tuning |
  | `sheet_steel` (a car body's 0.8 mm, mild-steel plate; a quarter-inch steel plate is 6.35 mm of it) | 5400 | yes | 20 | 100 | 7850 | a 7.62 ball round stopped by 3.45 mm at 620 m |
  | `ceramic_plate` (a rifle plate of ceramic tiles in a composite, 20 mm) | 5000 | yes | 25 | 60 | 1900 | the reference round of level III body armour (a 7.62 ball round at 847 m/s: 72 J/mm2) stopped by 20 mm, with a margin |
  | `flesh` (a placeholder) | 250 | no | 0 | 100 | 1050 | kept for a pack that wants a wall of it: a body does not take a material, a round goes through tissue by its own depth (*Bodies*) |

- **On an entity**: a `material` component, `{"type": "material", "material": "concrete_block"}`,
  naming an entry of the table (one that must exist: a name the world does not have is an error
  that lists the ones it has, on a file and through `entity.add`, `entity.set_component` and
  friends alike). It covers the entity's shape and its model's collider: the bounding box, and
  each part of the asset's own geometry that names none of its own. It can be set, changed and
  taken off on a running world: the game master turns a wall of drywall into one of concrete
  between two shots.
- **On a node of a model asset**: `extras.gamecraft.material` on a `*_collider` node (or on a
  mesh, for a model without collider nodes), the name of a material. The host reads it with the
  collision parts and hands both to the world (`Session::set_model_parts`); `asset.list` lists
  them (`collider.materials`, in the order of the boxes). A declaration that is not a name is a
  warning that names the node, and that part has none. A name the world's table does not have
  stops the round, as no material would, and the `hit` event says the name.
- **On the terrain**: `material`, the name of what the ground is made of (`terrain.set` takes it
  too; null clears it). The ground has no far side: a round stops in it, and bounces off it at a
  grazing angle when the material says so.
- **On the round**: `launcher.diameter_mm` (its front, `pi d^2 / 4`) and `launcher.penetrator`
  (0 to 100; 1 a lead-core ball round). A round without a diameter stops at everything, as every
  round did before materials. Starting values, fitted to what is published about steel plate
  with a 7.62 NATO ball round as 1: a 5.56 with a steel tip 0.6, a steel-core 7.62x39 1.9, an
  EPR 5.56 2.0, an armour-piercing core 3.

### The mechanism

For a round of front `A` (square millimetres) that meets a layer of a material `R` along a path of
`s` metres (the chord the segment cuts through the solid: a box met at 45 degrees costs 1.41
times its thickness) with the energy `E`:

```text
k     = material.hard ? round.penetrator : 1
e     = E * k / A          specific energy at the entry, J/mm2
cost  = R * s              what the layer takes, J/mm2
```

- `e < cost`: **the round stops**, `e / R` metres in. Its flight ends with a `hit` whose
  `material` is the name and whose `depth_m` is that depth.
- else: **it goes through**, with `E' = E (1 - cost / e)`. The same substep goes on from the exit
  with the length it had left, looking for what comes next: the layer behind, a character, the
  ground. A `penetrate` event `{projectile, shooter, target, point, exit, normal, material,
  thickness_m, entry_speed_mps, entry_energy_j, speed_mps, energy_j}` says where it went in and
  came out and how fast. A layer costs the same energy whatever the round's speed, so each board
  of drywall takes its 83 J from a 5.56 until none is left: nineteen of them at the muzzle still
  let it through, as in the test a magazine ran.

So each layer costs a fixed `R * s * A` joules, and a round's *specific energy* decides how far
it gets: `e / R` metres at most.

**Ricochet.** For a material with `ricochet_deg` above zero, a round whose path meets the surface
at an angle below it (the angle between the path and the surface plane) does not go in. It keeps
its speed along the surface and 0.2 of its speed into it, turned by a seeded cone of 30 mrad (a
bounce is erratic), and its energy follows its speed. The scatter never turns it back into the
surface it just left. A `ricochet` event `{projectile, shooter, target (null for the ground),
point, normal, material, entry_speed_mps, entry_energy_j, speed_mps, energy_j}`. Soft materials
bounce nothing unless their `ricochet_deg` says so; a round that starts inside a solid (a muzzle
pressed into a wall) has already gone in.

**Deflection and upset.** A round that goes through a layer is turned by a seeded cone of
`deflect_mrad_per_m * s` (at most 10 degrees), and the first surface that turns it takes its
stability: it tumbles, and flies on with 0.4 of its ballistic coefficient, which slows it fast.
How many surfaces have turned a round is its `turns`, listed by `sim.state`: the first takes its
stability and each numbers its draws.

**The rest.** A round without `diameter_mm`, a surface that names no material or one the table
does not have, the ground (no far side) and a character without hit zones: the round stops
there. A character with hit zones is walked through its zones and plates (*Bodies*); a plate is
a layer like any other here, and a round without a `diameter_mm` stops at any plate.

**Bounds.** A round meets at most 128 surfaces in one substep and 256 in its flight: the next
stops it, so a round inside a stack of layers cannot loop and its casts are bounded whatever a
pack makes its layers (it is a `hit` on that surface, without a depth). It goes on from a
surface one micrometre outside it. A round that passed keeps flying until it hits
something, leaves the terrain or reaches `max_flight_s`, as ever.

### Determinism, hash and cost

- The rule is four multiplications and two comparisons; the angles go through
  `gamecraft_math::Portable` (one sine per ricochet test, a sine and a cosine per draw), as the
  dispersion does. Every draw comes from the world's seed, forked by a label, the round's id and
  its `turns`.
- The state hash gains the `turns` of the rounds a surface turned, under a mark of its own,
  written only when there are any; the static hash gains what the collision parts of the assets
  are made of, likewise. A world without materials hashes as it did.
- Each layer is one more cast through the spatial index, never a walk over the entities;
  `sim.state` and the session count them (`Sim::layers_crossed`). The wasmcheck scenario
  `penetration-burst` (a burst through a board and a door into a block, a round skipping off a
  plate) is bit-identical natively and in Node.

### What a pack declares

- Its material table in the world's layers: the names above, or its own, with its own numbers.
- A `material` component on every wall, house, vehicle and prop that a round can meet, and on the
  ground (`terrain.material`). A collider node of a model says what its part is: the wall of a
  house `mud_brick`, its door `wood`, a car's body `sheet_steel`.
- On each launcher: `diameter_mm` and `penetrator` of its round, beside `mass_kg` and
  `ballistic_coefficient`. A launcher without them fires rounds that stop at everything.

## Bodies

Where a round hits a character, what it costs there and what its armour does. Built 2026-11-29
(M5 step 3). The concept is the research's (*Damage*, `rb-ballistics-research.md` 6.2): zones,
plates on the currency of *Materials*, and a round's own depth in tissue instead of energy per
front (in gelatin two rounds of equal energy per front stop at 0.23 m and 0.60 m). A character
without a `hit_zones` and without a `plates` component is what it always was: one hit volume,
`energy_j * damage_per_joule - armor`, every hash and every file text unchanged.

### The data

- **`hit_zones`** component, on a character: `{"type": "hit_zones", "zones": [{name, from, to,
  radius, offset?, damage?, down_above_j?, limb?}]}`. The body's zones that replace a default of
  the same name or add one (at most 24 beside the eight). Each is a capsule in the **body's own
  frame**: along the axis its posture gives the body (the capsule a shot is tested against first:
  *Stance*, `design/stance.md`), from the sole (0) to the crown (1), however it stands, crouches,
  leans or lies; `from` and `to` are the band of that length it covers; `radius` and `offset` are
  shares of the body's radius (its width, and how far its axis is to the body's right; `radius +
  |offset|` at most 1, so the zone lies within the body). The capsule that spans the band is
  shorter than the band by its width at both ends; a band shorter than its width is a sphere at
  its middle. Where the body is too short or too thin to hold a zone (a deep crouch), the
  simulation shrinks its radius to what the capsule holds, so no zone ever leaves the capsule.
  `damage` is what a hit there counts, as a multiple of `damage_per_joule` (0 to 100, default 1);
  `down_above_j` downs the character at once when a hit leaves at least that many joules there;
  `limb` (`arm_left`, `arm_right`, `leg_left`, `leg_right`) says a round through it lowers that
  limb's function.

  The defaults (`HitZone::defaults`; a person of 1.8 m with the capsule's default radius of 0.3 m,
  the shares hold for any size; tuning):

  | zone | band | radius | offset | damage | downs above | limb |
  |---|---|---|---|---|---|---|
  | `head` | 0.86 to 1.00 | 0.40 | 0 | 4 | 80 J | |
  | `thorax` | 0.70 to 0.86 | 0.63 | 0 | 1 | 2500 J | |
  | `abdomen` | 0.58 to 0.70 | 0.57 | 0 | 0.9 | | |
  | `pelvis` | 0.50 to 0.58 | 0.57 | 0 | 0.8 | | |
  | `arm_left`, `arm_right` | 0.44 to 0.80 | 0.18 | -0.72, +0.72 | 0.6 | | arm |
  | `leg_left`, `leg_right` | 0.05 to 0.47 | 0.40 | -0.35, +0.35 | 0.6 | | leg |

  Standing, the head is a sphere of 24 cm centred 1.67 m over the feet, the thorax 38 cm wide
  from the ribs to the shoulders, the arms 11 cm wide at the sides, the legs 24 cm each, meeting
  at the middle.
- **`plates`** component, on a character: `{"type": "plates", "plates": [{zone, facing?, material,
  thickness_m}]}`, at most 16. A plate is armour worn over a zone, by name (one of the
  character's zones: the defaults, or what its `hit_zones` says; a name the body does not have is
  an error that lists them), on the sides `facing` says: `front` (the way the character faces),
  `back`, `left`, `right` or `all` (a helmet); default `front`. It is made of a material of the
  world's `materials` (which must exist) and is `thickness_m` thick (above 0 and at most 0.2). A
  character with plates has hit zones. **A plate takes its thickness off the zone it covers**
  (at most half the zone's radius): the zone is its capsule shrunk by the thickest plate over it,
  and each plate is a shell from its own inner surface up to the zone's own capsule, so armour
  never makes the body larger than the capsule a round is tested against.
- **On the round**: `launcher.tissue_depth_m` (above 0 and at most 5): how far it goes through
  tissue, its own depth, measured in gelatin: a 5.56 with a steel tip 0.25, a steel-core 7.62x39
  0.60, a 7.62 NATO ball 0.65. Left out, the round stops in the first zone of a body it enters.

### The mechanism

1. **The capsule, then the zones.** The capsule test a shot always did stays the broad phase
   (`Posture::capsule`: standing, crouched, lying along the facing with its head end ahead,
   leaning; the body's frame is that capsule's axis, its right and its front, which points down
   when it lies face down). A round that enters the capsule of a character with hit zones then
   meets the first zone shape along its way, from the capsule's surface to its far side. The
   capsule's outline alone (over a shoulder, beside the head) is not a hit: the round goes on
   past the body. So a prone soldier presents his head to a round from the front at ankle height,
   where a standing one presents a leg.
2. **Plates first.** A plate's shell is met where the round would meet the zone's capsule, on the
   sides it covers. The material's rule of *Materials* decides: it **stops** `e / R` metres in (a
   `hit` with `material`, `plate` and `depth_m`; the body takes a tenth (`BLUNT_SHARE`) of what
   the round would have done to the zone, with the zone's own share, and no zone rule), it **goes
   through** with what is left (a `penetrate` event with the plate's `material` and the `zone` it
   covers, deflected and upset as through a wall, then the zone), or below the material's
   `ricochet_deg` it **bounces off** (a `ricochet` event whose `target` is the character). A
   round without a `diameter_mm` stops at any plate.
3. **Tissue.** In each zone the round goes straight on and leaves a share of its energy equal to
   the share of its path: `deposited = energy * chord / tissue_depth_m`. It stops where its path
   adds up to its depth (`depth_m` into that zone), or in the first zone when it has no depth. A
   round that leaves a zone meets the next along its way (through an arm into the thorax) or
   leaves the body: a `penetrate` event per zone passed (`zone` instead of `material`, the
   entry and exit points, the energies), and the same substep goes on from the body's far side
   into what is behind: the next soldier. What it has left of its depth it brings there. After
   tissue a round tumbles, as after a wall.
4. **What it costs.** Each zone passed takes `deposited * damage_per_joule * zone.damage`; the
   target's `armor` comes off once. So a round that stops in one zone does what it always did
   where the zone's share is 1. A zone's `down_above_j` downs the character at once (its health
   is 0 from then on) whatever its health was; otherwise it is down when its health is. The
   `down` event names the zone.
5. **Limbs.** A limb's zone lowers that limb's function by the share of the round's depth spent
   there (a round that stops in it, or has no depth, costs it all). The simulation keeps the
   four functions (1 sound, 0 disabled; `sim.state` lists `limbs` while any is below 1; nothing
   raises them yet). The worse arm's loss multiplies the character's dispersion by
   `1 + 2 * (1 - function)` and takes its aim below half: a rifle is held with both hands. The
   worse leg's loss multiplies its speed by `1 - 0.75 * (1 - function)`.

Stated numbers that are tuning: the default table (the shares, 4 for the head, 80 J and
2500 J), `BLUNT_SHARE` 0.1, 2 and 0.5 for the arms, 0.75 for the legs, and at most 16 zones and
plates met in one body before the next stops the round. No bleed-out: a wound costs what the
round left, once.

With the table and the defaults: a 5.56 (M855: 5.7 mm, penetrator 0.6, 0.25 m of depth) at 100 m
(1335 J) is stopped by 6.35 mm of mild steel on the thorax (31 J/mm2 against 34) and by 20 mm of
ceramic (6.3 mm in), and the body takes 7 of the 67 it would have taken; the same round 25 cm
lower, below the plate, leaves 60 in the abdomen. It goes through a 1.5 mm helmet into the head
and downs at once (80 J is little: so does a .22 at 50 m); through a 24 cm head it has a
centimetre of depth to spare, and downs by the rule all the same. Through an arm (11 cm) it
spends 43 % of its depth and goes on; through a leg (24 cm) with 30 cm of depth it keeps 20 % and
stops 6 cm into the leg of the one behind.

### Events

- `hit` gains `zone` (the zone it stopped in) and `plate` (the material of the plate it stopped
  in); both left out for everything else.
- `penetrate` gains `zone`: the zone of a body it went through (then `material` is left out: a
  body is not a material) or the zone a plate it went through covers.
- `down` gains `zone`: the zone of the hit that downed the character.
- `ricochet` off a plate has the character as `target` and the plate's `material`.

Triggers take them as ever (`$target` is the character). The bodies a round went through lose
their health and limbs before the final `hit` is listed; their `down` events come before it too.

### Determinism, hash and cost

- No new function class: the frame is square roots (through `ray::normalize`), the walk is
  additions and comparisons; the two draws are a plate's deflection and a ricochet, from the
  streams *Materials* uses, forked by the round's id and its `turns`. A round meets at most 16
  zones and plates in one body.
- The state hash gains, each under a mark of its own written only when there is any: the
  function of the limbs below sound, and the depth a round in flight has left once it has been
  through tissue. The zone and plate data is document data (in the text of the world).
- The walk runs only for a round that enters the capsule of a character with hit zones: nothing
  is done per tick. The wasmcheck scenario `hit-zones` (a round through one soldier's leg into
  the next, through a helmet into a head, one a plate stops, one into the head of a soldier lying
  down, a wounded arm shooting wide) is bit-identical natively and in Node.

### What a pack declares

- `{"type": "hit_zones"}` on every soldier (the defaults), or with the zones it wants changed:
  a helmet that covers more of the head (`head` from 0.84), a beast with other parts.
- `plates` on each soldier by role: a rifleman `thorax` front and back of `ceramic_plate`
  20 mm and a `head` plate `all` around of `sheet_steel` 2 mm; a heavy one side plates (`left`,
  `right` on `thorax` too); nobody else.
- `tissue_depth_m` on each launcher beside `diameter_mm` and `penetrator`: M855 0.25, M43 0.60,
  M80 0.65. A launcher without it fires rounds that stop in the first zone.

## Open

- Commands to add, change and remove a material of the table while playing (the table is
  document data today: a pack's `world.json` brings it, merged by name across packs;
  `world.inspect` lists it).
- Characters in a cell list for projectiles: the one walk per substep that remains (M5 step 4).
- A hole and dust where a round went through, for the renderer (the `penetrate` event is there).
- Animation of aiming and firing (M6).
- Sound of shots (M8).

## As built (2026-11-18)

- Drag is `a = -rho * Cd_G7(M) / (2 * BC) * |v_rel| * v_rel`, with BC in kg/m2 (mass over form
  factor times reference area; a G7 BC in lb/in2 times 703.07 gives kg/m2, and the usual
  figure times 895.2 gives this formula's value with the reference-area constant folded in).
  Against a published reference trajectory (.308, 168 gr, G7 BC 0.223, 2750 ft/s) the time of
  flight is within 0.5 %, the velocity within 1 % and the path within 6 in at 1000 yd.
- The launcher also carries `max_flight_s` and `sound_range_m`; the behaviour also carries
  `view_range_m`, `fov_deg` and `search_s`.
- Event roles: for `hit` and `down`, `who` is the shooter and `target` the one hit; for
  `heard`, `who` is the listener and `target` the shooter.
- A character's team is its behaviour's `team`, else a `team:<name>` tag; a character without a
  team is never engaged.
- Sight range is `min(view_range * light, 3.912 / (mist + rain extinction))`, with light 0.15 at
  night (sun at or below -12 degrees) and 1 by day (+6 degrees and above), linear between.
- Wind is given at 10 m above the ground and follows a logarithmic profile with a roughness
  length of 0.03 m.
- Every shape stops a shot that is not described for materials, solid or not, as every surface
  stops a round without a `diameter_mm` (since 2026-11-29 a round with one goes through what its
  energy lets it: *Materials*); a shooter cannot hit itself in the first 0.25 s; the shooter's own
  motion is not added to the projectile.
- The ray maths lives in `gamecraft-sim/src/ray.rs`, shared by projectiles, sight and the
  engine's `query.raycast` and `query.line_of_sight`.
