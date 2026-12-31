# Projectiles, ballistics, damage and simple behaviour

The mechanisms prototype P2 (a skirmish: a small map, one rifle, a few enemies) needs, and of
M5's military pack. Status: flight, hits and damage built 2026-11-18 (see *As built*); cover in
vegetation, the range a moving target is seen at and the flash of a shot were added 2026-11-28
(see *Cover in vegetation*); materials, penetration and ricochet built 2026-11-29 (*Materials*);
hit zones, plates and a round's depth in tissue built 2026-11-29 (*Bodies*); a round that
breaks up in a body built 2026-12-01 (*Bodies*); a plate that wears, cracks and can fail built
2026-12-03 (*Plates wear*); the spall of a plate and a trigger on `plate_failed` built
2026-12-09 (*Spall*); a plate's width and a band per side built 2026-12-09 (*Bodies*); treatment as data (dressings, splints, heals, a tourniquet taken
off, applications that take time and are interrupted) built 2026-12-05 (*Treatment and
healing*); what a character down and alive looks like, and getting up after a revive, built
2026-12-09 (`animation.md`, *Down and alive, and getting up*). The rifle, its cartridge and the enemies are
pack data; everything here names no weapon (AGENTS.md rule 16).

## Projectiles

A projectile is a point mass flown by the simulation, not an entity of the document: it lives
only while playing, it is part of the state hash, and `sim.state` lists the ones in flight.

- **Launcher** component on any entity: `launcher {muzzle_velocity_mps, mass_kg, ballistic_coefficient (G7, kg/m2 form: mass / (form factor x reference area)), dispersion_mrad, rate_s, magazine, reload_s, damage_per_joule, muzzle_height_m, max_flight_s, sound_range_m, sight_height_m?, zero_m?, diameter_mm?, penetrator?}`.
  A pack fills it in for a rifle, a bow, a thrown stone or a mortar; the last two are its sight
  (`sim.input {fire: true}`, held fires at `rate_s`) or a command for anything that is not a
  character (`sim.fire {entity, yaw_deg, pitch_deg}`). Dispersion is drawn from the world's
  seeded random stream forked by the launcher's entity id and shot number, so it is
  deterministic. A launcher that names ammunition (`ammo`, `loadout`, `pattern`) fires the
  rounds of the pack's catalog, each with its own card: *The round in the shot*.
- **Flight**, per substep of the tick (the tick is cut into `PROJECTILE_SUBSTEPS` so a shot at
  900 m/s moves at most about 2 m per substep):
  - the air: density from the height above sea level (the barometric formula for the
    international standard atmosphere, adjusted by `environment.temperature_c`), and the
    wind as a vector from `environment.wind_direction_deg` and `wind_speed_mps`, stronger with
    height above the ground (a logarithmic profile with a roughness length);
  - drag: `a = -(rho / rho0) * v_rel * |v_rel| * Cd(Mach) / (BC)` with `v_rel` the velocity
    relative to the air and `Cd(Mach)` the G7 reference drag function (a published table,
    interpolated linearly), integrated with a second-order scheme;
  - gravity;
  - water (`water.md`, *Rounds in water*, since 2026-12-08): where a substep's way meets the
    surface of a water area, or a round lies under one, the substep is cut there and each
    stretch flies in its own medium: a grazing round skips off the surface, a steeper one goes
    in, is slowed by the water and spent (*In water*).
  Rain and mist do not move a projectile; they shorten what characters see (below).
- **Hits**: the segment flown in a substep is tested against the terrain, every shape, every
  model's collider (its box, and the triangles of a `trimesh` collider through the placed copy
  the simulation keeps for a model that stands still, since 2026-12-27: *As built: a ray cuts a
  model's mesh through the placed triangles*), the trunk of every standing tree (a column as wide and as long as the
  trunk, health or no health, since 2026-12-21; a tree without `health` takes the hit and
  nothing else, its crown lets a round through: `physics.md`, *Felling and breaking*) and every
  character (a capsule from feet to head; the ones near the segment are found through the cells
  of the tick, see *As built*). The first hit ends the
  flight and produces a `hit` event `{projectile, shooter, target?, point, normal, speed_mps,
  energy_j, material?, depth_m?, zone?, plate?, medium?}` (`medium` is `water` for a hit under
  the surface of a water area, left out in the air); a projectile that falls below the ground, leaves
  the terrain by more than its size or flies longer than `max_flight_s` ends without one, and
  one that is spent under water ends with a `spent` event and none. A
  surface made of a material does not end the flight when the round goes through it or bounces
  off it: *Materials*. A character with hit zones is asked which zone the round entered, and a
  round can leave it and hit the next: *Bodies*.

Oracles of the flight (`crates/gamecraft-sim/tests/ballistics.rs`): in a vacuum (density 0) the
flight is the closed-form parabola; with drag and no wind the drop and the time of flight at
100 m steps match a published G7 table for one documented reference projectile within tolerances
stated in the test; the M855 round falls below 2,500 and 1,900 ft/s where a published trade study
says (within 5 m); the drop of a level bore at 300 m is 67.5 cm for the M855 at 922 m/s and
115 cm for the 7.62x39 M43 at 718 m/s; a crosswind drifts the shot downwind, more at longer
range; a shot fired straight up comes down; same seed, same hash.

Against an open solver (`crates/gamecraft-sim/tests/ballistics_rounds.rs`, built 2026-12-01):
the flights of six service rounds, the 5.56 mm M855, the 7.62x51 M80 and M118LR, the 7.62x39
57-N-231, the 5.45 mm 7N6 and the .338 Lapua Magnum, every 100 m to 1000 m, against the
fixture py-ballisticcalc 3.1.1 computed
(`crates/gamecraft-sim/tests/fixtures/ballistics_rounds.json`, made by
`tools/ballistics/reference.py`: the ICAO standard atmosphere at sea level, the same G7 table
through a cubic spline, no spin drift, no Coriolis; LGPL-3.0, a tool run when the fixture was
made and not a dependency). Each shot is flown by the simulation's own substep: the drop below
the bore line within the larger of 2 cm and 1.5 %, the time of flight and the speed within
0.5 %, the drift in a 5 m/s crosswind within the larger of 2 cm and 3 % (the reference's
constant wind in place of the engine's wind profile). Seen when written: the worst error used
11 % of its tolerance, 0.15 m/s of speed at 700 m for the 7.62x39; no drop further than 2.7 cm
from the reference and no drift further than 2.2 mm. What separates the two is not an error but
two models that differ a little: gravity 9.81 against 9.80665 m/s2, dry air 1.2250 against
1.2255 kg/m3, straight pieces against a spline through the G7 table.

Against published tables (`crates/gamecraft-sim/tests/it/ballistics.rs`, 2026-12-08): a round
whose drag was measured, as a textbook integrates it; a G1 table of an open solver's test suite;
two charts of a public calculator. The speed, and the time of flight where the table has one,
are within 2 % of every row, in G7 and in G1, and a coefficient in the other of its two forms,
or a drag three times as strong, misses them by 11 % and 55 %: *As checked: the drag*.

### Flight table

A pure function `gamecraft_sim::ballistics::flight_table(muzzle_velocity_mps,
ballistic_coefficient, air, step_m, max_range_m) -> Vec<FlightRow>`
(`crates/gamecraft-sim/src/ballistics.rs`) flies one level shot along `-Z` through `air` using
the simulation's own `advance()` substep and samples it at `0.0` and each multiple of `step_m`
up to `max_range_m` (stopping at 60 s or 100,000 rows). Each `FlightRow` holds `range_m`,
`time_s`, `speed_mps` and `drop_m` (positive downwards), linearly interpolated between the two
substeps that bracket each step. Invalid inputs (non-finite values, non-positive muzzle
velocity, ballistic coefficient or `step_m`, `max_range_m < step_m`, or negative air density or
speed of sound) return an empty `Vec`. In sea-level standard air at 900 m/s and G7
coefficient 150 kg/m2, the 100 m row is 0.117 s, 806 m/s and 6.5 cm drop
(`crates/gamecraft-sim/tests/flight_table.rs`).
The `query.flight_table` command exposes these samples for a launcher component or entity in
still standard air or the current world's air at the origin.

### In water

Water is a medium a round flies through, not a surface it passes (`water.md`, *Rounds in
water*, since 2026-12-08). Where a point lies under water is what the engine already had, the
`water` component's rule, as `query.ground` says it: under the level of an area that covers the
point, or of the river whose strip covers it, where the ground lies below the surface. No second
lookup was added.

- **The surface.** A substep of the tick is cut where the round's straight way meets the
  surface going down, and each stretch flies in its own medium. A river's surface slopes: where
  the way comes through it is looked for along the way, station by station, then by halving
  (`RiverCourse::crossing`), and a round under it leaves where its way comes up through it. A round that meets the surface
  under `WATER_RICOCHET_DEG` (7 degrees, taken between its path and the surface) skips off: a
  `splash` event and a `ricochet` event whose `target` is the water (the area, or the river) and
  that names no material. It leaves at `WATER_RICOCHET_TURN` (2) times the angle it came in at, with its
  speed, turned by the same seeded scatter as a ricochet off a hard surface
  (`RICOCHET_SCATTER_MRAD`, forked by the world's seed, the projectile and its turns), and it
  has lost its stability as after any bounce: tumbled, with `TUMBLED_BC_SHARE` of its
  coefficient from then on. A round is turned by at most `MAX_SURFACES_PER_ROUND` surfaces;
  one that has used them up goes in. A steeper round goes in: a `splash`, and the stretch from
  the surface on is flown through water.
- **The drag in water.** The law of the air, `a = -(rho / rho0) * v_rel * |v_rel| * Cd(Mach) /
  (BC)`, with the density of water (`WATER_DENSITY_KG_M3`, 1000 kg/m3) in the place of the
  air's, multiplied by `WATER_TUMBLE_DRAG` (5): a rifle round is not stable in water and
  tumbles within some 10 cm, which multiplies what its drag point-forward gives. A stretch is
  integrated in closed form, quadratic drag over a stretch: the speed after it is
  `v' = (v + g dt) / (1 + k |v| dt)` with `k = rho_w * Cd(Mach) * WATER_TUMBLE_DRAG / (2 BC)`
  (`gamecraft_sim::ballistics::advance_in_water`), because Heun's step at the stiffness water
  brings would not be stable. A round of G7 135 kg/m2 at 922 m/s, the M855, is at 90 m/s
  after 0.49 m.
- **Spent.** A round that ends a stretch under water slower than `WATER_SPENT_MPS` (30 m/s,
  about a thousandth of the energy it left with) is spent: its flight ends there, without a
  hit, with a `spent` event `{tick, event: "spent", projectile, shooter, target (the water
  area), point, speed_mps, medium}`. An M855 fired straight down is spent about a metre under
  the surface: a target two metres down is not hit by a round from the bank. A round fired
  under water (a launcher under the surface) flies the same way, and one that comes up out of
  the water leaves it tumbled.
- **Said where it matters.** `hit` gains `medium: water` under the surface (left out
  elsewhere, so every hit in the air is the JSON it was), `spent` says it, and `sim.state`
  says `medium: water` of a round in flight under the surface
  (`gamecraft_sim::Sim::projectile_medium`). No trigger waits for `spent` yet.
- **What does not change.** Rays pass through water unchanged. Lines of sight did until
  2026-12-09: since then the metres of a line under the surface shorten it (`water.md`, *Sight
  under water*). A world where no round meets water is the same to the bit: a substep without a
  surface in it is flown by the same `advance` as before.

## The round in the shot

A launcher's own numbers are one round. A pack's `ammo.json` describes others (`projects.md`,
*Ammunition*): ball, tracer, armour-piercing, a blank, an inert round for a test of the
action; a launcher's `loadout` or `pattern` says in which order its magazine holds them. Built
2026-12-02: until then the loader checked the catalog and nothing flew by it.

### The data

- `Ammo` gains `fires`: `"projectile"` (the default; not written when it is the default),
  `"blank"` or `"none"`.
  - A projectile round needs its card, `muzzle_velocity_mps`, `mass_kg` and
    `ballistic_coefficient`, each above 0; a catalog without one is refused, naming the round
    and the field (`ammo "tracer".muzzle_velocity_mps is required when fires is projectile (the
    default); give it, or make the round a blank or inert`).
  - A blank and an inert round fly nothing: the card may be absent, and what is there is kept
    as written as long as it is a finite number of 0 or more (the data packs write
    `muzzle_velocity_mps: 0` for both).
  - Every optional field takes `null` as absent: the card's numbers, `tracer`, `case`,
    `sound_event`, `penetrator` (the default, 1), and the members of `meta` that the pack
    reads itself.
  - `tracer` is for a projectile round: a blank or an inert round with one is refused.
  - `burst` and `arm_m: [min, max]` (since 2026-12-31): the round goes off at its first contact
    further from the muzzle than its arming distance, drawn once a shot, and flies no further
    (`design/burst.md`). For a projectile round only, and `arm_m` only beside a `burst`.
  - `impact` (since 2026-12-31): `{effect?, sound_event?, by_surface?: {<material>: {effect?,
    sound_event?}}}`, what a hit of the round raises and which sound event the window plays for
    it, in place of what the material says (`design/effects.md`, `design/sound.md`).
- The world keeps the catalog the host hands over (`World::set_ammo_catalog`, `ammo(id)`,
  `ammo_catalog()`): data of the pack, not of the document, so it is not written to a file
  and not hashed. A round that does not validate is dropped; of two with one id the first
  stands. `project.open` and `file.open` hand over the catalog of the project's packs in load
  order, where a round of a later pack stands in for one of an earlier pack with the same id,
  as an asset does (`Project::ammo_catalog`). `Session::set_ammo_catalog` replaces it in the
  document, in every world of the history and in the running world, without a revision or an
  undo entry. A world that was handed nothing plays as before.

### The mechanism

`crates/gamecraft-sim/src/combat.rs`, `docs/design/projects.md` for the files:

- **What fires.** [`round_at`] says which round a full magazine holds at a shot number, from
  the `loadout`, else the `pattern`, else the one `ammo` names for the whole magazine; a
  launcher that names none fires its own round, as before. The round of the shot is looked up
  in the world's catalog when the trigger is pulled: a projectile round flies with its card
  (speed, mass, coefficient, diameter, penetrator, tissue depth, fragmentation, tracer), and
  everything else stays the launcher's (damage per joule, the flight's limit, dispersion,
  the sight and its zero, the sound's level); a blank is the report of a shot without a
  projectile (heard, it reveals the shooter, the parts cycle and the case is thrown) and takes
  a round of the magazine; an inert round makes the pull a dry one (`Fired::DRY`), the action
  cycles it out, and no sound is made; a round the catalog has no card of is refused by name
  (`sim.fire` answers an error naming the launcher and the round; a held trigger says it once
  as a problem) and the magazine stands until the world is mended.
- **Told.** Every shot says its round: `sim.fire` answers `round`, the shots of `sim.state`
  carry `round`, a projectile in flight carries `round`, and a launcher's `magazine` says
  which round is next (`round`, null when it names none or the magazine is empty).
- **The case** (`clips.md`, *Loose parts*). A shot's spent case is the round's own (`case`:
  the asset, and the node in it) when the host measured that asset and its node; else the
  launcher's `ejects` node of the weapon's model, as before. A magazine dropped on a reload
  is never the round's.
- **The picture.** A round with a `tracer` shows it from `ignite_m` to `burnout_m` from the
  muzzle, in its colour: `Projectile::streak` gives the line the picture draws between two
  ticks (the window, like its other tracers; `view.render`, in a still of a shot in flight),
  the renderer draws a burning head with a short tail (*How a tracer looks*, below). A
  projectile round without a tracer shows nothing; the shot of a launcher that names no round
  keeps the warm streak of before. The sound of a shot the shooter hears is the round's
  `sound_event` where it has one, else the launcher's.
- **Determinism, hash and cost.** The round of a shot changes nothing in the order of a step:
  it is read when the trigger is pulled, and the dispersion's draw is numbered as before. The
  state hash gains a block under its own mark, written only where a launcher names ammunition
  or a projectile in flight was named a round: the next round of each such magazine and the
  round of each such projectile. A world where no launcher names ammunition hashes as it
  did. No cost to speak of: one lookup in a small map per shot.
- **Tests.** `gamecraft-world` (`tests/combat.rs`): a blank and an inert round round-trip
  with `null` where a number would be, a projectile round without its card is refused naming
  the field, a tracer on a blank is refused, the world keeps what it was handed.
  `gamecraft-project` (`tests/ammo.rs`): a catalog of blanks and dummies loads beside
  projectiles. `gamecraft-sim` (`tests/rounds.rs`): a loadout fires its rounds in order and
  each shot says which; a blank hits nothing and is heard; an inert round is a dry pull that
  cycles it out, under a held trigger too; a round with the launcher's own card flies bit for
  bit as the launcher did, and the hash of a world that names no round is the one it was; a
  round of its own flies by its numbers (a dragless card is the vacuum parabola); a round
  without a card is refused by name, once; the tracer's streak runs from its ignition to its
  burnout. `gamecraft-sim` (`tests/parts.rs`): the case is the round's. `gamecraft-render`
  (`tests/tracers.rs`, a GPU): a still by day and one at night, with the numbers;
  (`tests/tracer_side.rs`, a GPU): a tracer crossing the view from the side, at 720p and at
  1440p, by day and at night, from three eyes, in a still and as the eye sums the frames of a
  tenth of a second (*How a tracer looks*, below).

### How a tracer looks

A tracer is a burning point that leaves a tail in the eye, not a beam. Four optional fields of
the `tracer` of a round's card say how it looks; nothing in the simulation reads them, so no
state hash moves with them.

| Field | Unit | Default | Bounds | What it is |
|---|---|---|---|---|
| `length_m` | metres | what the round flies in a fifteenth of a second (57 m at 850 m/s) | 0.1 to 200 | from the burning head to where the tail has faded away |
| `width_m` | metres | 0.03 | 0.001 to 1 | how wide the fire is |
| `brightness_cd` | candela | 500 | 0.1 to 1 000 000 | how bright it burns |
| `min_width_px` | pixels of a picture 720 high | 2 | 2 to 24 | the least width of the fire's core |

A value outside its bounds is an error that names the field (`tracer.length_m`).

- **Head and tail.** The first quarter of the streak burns, from a lightened core into the
  tracer's colour; the rest fades to nothing.
- **Metres, between two bounds of pixels.** The width follows the distance, but the core is
  never thinner than 2 nor thicker than 6 pixels of a picture 720 high (more in a taller one):
  a tracer a kilometre off is still seen, one that passes the eye is no bar. `min_width_px`
  raises the least of the two, for a game that wants thicker tracers than `width_m` can make
  them far off (a metre is less than a pixel at 800 m): a round's core is never thinner than
  it, and where it is over the most, near by, it is drawn that wide, the bar it asks for.
- **Brightness against the exposure.** The candela over the area the fire is drawn on give a
  luminance, and how many doublings that is over what the exposure shows as white gives the
  glow round the head (20 pixels at most) and how far the core goes to its lightened colour. So
  the same round is a small point in its colour by day and has a halo at night.
- **What hides it.** The glow is tested against the scene's depth as the rest is: ground or a
  wall in front of its lower half cuts it there.
- **Seen from the side, in a window.** A still shows a tracer of one tick's flight as a clear
  line, at every distance, size and hour (2026-12-27, `tests/tracer_side.rs`: 131 of 143
  pixels of a streak crossing 50 m off stand out of the ground by day, the most by 134 of
  255). A window is not a still. Each frame draws the streak where the round is, and the next
  frame draws it a frame's flight on, and the eye sums what it is shown over about a tenth of
  a second (Burr, *Motion smear*, Nature 1980): a point of the picture is lit only while the
  streak passes over it. A streak of one tick passes a point for a sixtieth of that tenth, so
  by day it was seen at a sixth of its contrast, under the grass it crossed: six faint dashes
  a frame apart at 60 frames a second (15 of 143 pixels by 24 of 255) and nothing at all at
  144 (0 of 146). At night the head's glow stood out all the same. So the fault was none of
  too thin, too faint or hidden: it was the streak's length against the eye's own.
  The default is now what the round flies in a fifteenth of a second (four ticks: 57 m at
  850 m/s), two thirds of the eye's tenth: in the sum of the frames the streak stands out
  along its whole length by 12 of 255 and over its burning head by 24, at 60 and at 144
  frames a second, from a raised eye and from a standing one (the same test). Seen from the
  side the streaks of four ticks overlap, so no gap shows between two pictures, as before.
  A round that goes straight away stays a point: no bar. A game that wants the shorter line
  says `length_m`.
- The streak of a launcher that names no round is drawn the same way, in the warm colour of
  before, with the defaults.

## The barrel: the round's speed at the one that fires it

A card's `muzzle_velocity_mps` is a number *at a barrel*. The same round leaves a 0.51 m barrel
at 922 m/s and a 0.37 m one at about 880: the powder burns while the bullet is still in the
barrel, and a shorter one lets the pressure out sooner. Built 2026-12-07 (game request 97):
until then every launcher fired a round at the number of its card, whatever its barrel.

### The data

- A card (`Ammo`) gains two optional fields, written only when set: `reference_barrel_m`, the
  barrel `muzzle_velocity_mps` is given at (above 0, at most 20 m), and
  `velocity_per_barrel_m`, how much the speed changes per metre of barrel from there, signed
  (at most 10 000 m/s per metre either way). A reference alone changes nothing; a change
  without a reference is refused, naming both fields.
- A launcher (`Launcher`) gains `barrel_m`, the length of its rifled barrel (above 0, at most
  20 m), and the same two fields for *its own round*. A field left out is as if it never was: a
  card or a launcher without them flies and hashes as it did, bit for bit.
- `barrel_m` is the rifled length. A suppressor, a flash hider or a muzzle brake adds none:
  they sit where the pressure is already spent. A part that lengthens the barrel is the barrel.

### The mechanism

`crates/gamecraft-world/src/barrel.rs` (the sum and the validation),
`crates/gamecraft-sim/src/combat.rs` (the card of the shot):

- **The sum.** `gamecraft_world::velocity_at_barrel`: the card's number plus its change times
  the barrel's distance from the reference, where the card says a reference and a change and
  the launcher a barrel; the card's own number, its bits, anywhere else. At the reference
  barrel the sum is that number, bit for bit.
- **Whose card.** A launcher that names ammunition fires the round's card, the round's
  reference and the round's change, at the launcher's `barrel_m`; a launcher that names none
  fires its own card at its own barrel. A launcher without `barrel_m` is at the card's
  reference barrel. The card of a shot is `combat::Card` (`Sim::next_card`); its speed is what
  `query.aim` solves with and answers, what `sim.state` says of a character's next shot and
  `sim.fire` of the shot (`muzzle_velocity_mps`), and what the window takes for the sound of
  a crack.
- **A round that would leave at nothing** (a change larger than the card's number over the
  barrel's distance from the reference) is refused. A launcher whose own round would is
  refused as it is added, `launcher.barrel_m` naming the field and the sentence giving the
  numbers; a named round is refused when it is pulled (`sim.fire` answers an error, a held
  trigger says it once as a problem) and when `query.aim` is asked for it, both naming the
  round and the barrel. The magazine stands.
- **The zero** of a launcher is solved for its own round at its barrel, as a behaviour's
  allowance is. Where a launcher names a round of another card, the zero stays its own
  round's, as since 2026-12-02: `query.aim` subtracts the elevation the simulation will
  apply, so its answer is right for the shot as it flies.
- **Determinism, hash and cost.** One multiplication and two additions where the card of the
  shot is looked up; nothing is kept, nothing is drawn, no order changes. A world where no
  card and no launcher says a barrel hashes as it did. No cost to speak of.
- **Tests.** `gamecraft-world` (`tests/combat.rs`): the fields round-trip and are written only
  when set; the sum in closed form (922 at 0.51 m, 880 at 0.37 m, 952 at 0.61 m; the card's
  bits without a barrel); the refusals naming the card and the field, from a weapon slot too.
  `gamecraft-sim` (`tests/barrel.rs`): the same round from two barrels leaves at the two speeds
  of its card; the drop at 300 m is as the flight time says (a dragless card is the vacuum
  parabola at each speed); a launcher of before flies the same bits, with a barrel alone and at
  the reference barrel; a round leaving at nothing is refused, once; the
  zero of a launcher's own round at its barrel; the barrel of a `weapons` slot.
  `gamecraft-engine` (`tests/barrel_velocity.rs`): `query.aim` answers the speed and a shot
  fired as it says passes within 3 cm of the point aimed at, where the other barrel's speed
  misses by more; the document and tick 0 agree; `sim.state` and `sim.fire` say the speed of a
  loadout's rounds and nothing for a blank; the refusals; `component.list`. The
  `barrel-velocity` scenario of `gamecraft-wasmcheck` hashes all of it, natively and in the
  browser.

## The sight: its height over the bore and its zero

A real launcher's sight line does not run along its bore: it passes a few centimetres over it,
and it is set, zeroed, so that the shot crosses it again at a chosen range, the far zero. The
launcher carries both as data (`decisions.md`, 2026-11-29). Each field acts on its own, and each
left out leaves that part of the shot as it was, so every world without them keeps its text,
its hashes and its hits:

| Field | Meaning | Typical |
|---|---|---|
| `sight_height_m` | Height of the sight line over the bore, 0 to 1 m: the shot leaves this far below the point the launcher aims from (a character's eyes; anything else: `muzzle_height_m` up). Left out: the bore is that point | 0.065 for a rifle's iron sights or a red dot on its rail; 0.029 for a red dot 2.9 cm over the bore |
| `zero_m` | The far zero, above 0 and at most 2000 m: the range at which the shot crosses the sight line again in still standard air (15 C at sea level, no wind). Left out: the bore follows the look, raised by nothing | 300 (the battlesight zero of the M16 and M4 series) |

**The geometry.** The look (an input's `yaw_deg` and `pitch_deg`, or `sim.fire`'s) is the sight
line: a ray from the aim point. The bore is the aim point lowered by `sight_height_m`, and it
points along the look raised by the elevation of the zero. So a player who puts the reticle on
a target at `zero_m` hits it with no allowance to make; nearer, the shot passes a little high,
farther a little low. With the M855 round (922 m/s, G7 135 kg/m2), a sight 6.5 cm over the bore
and a 300 m zero:

| Range | 25 m | 50 m | 100 m | 150 m | 200 m | 300 m | 400 m | 500 m |
|---|---|---|---|---|---|---|---|---|
| Path over the sight line, cm | -0.7 | +4 | +12 | +16 | +16 | 0 | -41 | -115 |

The near zero comes for free (a centimetre at 25 m); a point target at 500 m needs about 2 mils
of hold-over. Without the fields the same shot is 67 cm low at 300 m: the bore was the sight
line.

**The elevation** belongs to the round and the sight, not to the weather. It is solved once per
launcher, in still standard air, from the four numbers it depends on (muzzle velocity, ballistic
coefficient, sight height, zero range): trial flights of the simulation's own substep
(`gamecraft_sim::aim::zero_elevation_deg`), the first one the vacuum's allowance, until one
passes within 2 mm of the sight line at the zero range (0.07 mrad there; the 2 cm of `query.aim`
would leave 27 cm at 400 m). For the M855 at 300 m it is 8.5 minutes of arc; for the M43, 13.9.
The simulation keeps it by those numbers (`aim::Zero`, at most `ZERO_CACHE_MAX_ENTRIES`
entries): derived data, never hashed, and a simulation that solved it and one that did not give
the same state hash. A zero the round cannot reach, even at the steepest pitch searched (45
degrees), raises nothing. A change of temperature, altitude or wind moves the point of impact
as it does outdoors: the elevation is set, the flight is not.

**Who aims.** Every pitch given to a launcher is a look, so whatever computes a pitch for the
*bore* takes the elevation back off before it is given as one: a behaviour's allowance for the
drop (the vacuum allowance from the bore, less the elevation: half a centimetre under a chest at
100 m, as without a zero, where a double allowance passes 24 cm over it), the held facing
`face_entity` with `face_pitch` (`sim.input`), and `query.aim`, which solves from the bore in
the current air and wind and answers the sight line's pitch.

**The picture.** A first-person view draws an optic's sight line through the eye
(`held-weapon.md`); the simulation knows only `sight_height_m`. A pack that draws a weapon with
an optic states the height of that optic over the bore (a carbine whose red dot sits 0.029 m
over the socket of its muzzle, say), or the picture and the hit disagree by the difference. Until
a host hands the measured height to the session, the document is the only source.

Oracles: in a vacuum (density 0) the flight is the closed-form parabola; with drag and no
wind the drop and the time of flight at 100 m steps match a published G7 table for one
documented reference projectile within tolerances stated in the test; a crosswind drifts the
shot downwind, more at longer range; a shot fired straight up comes down; same seed, same
hash; and the zero of a real sight is the one py-ballisticcalc solves
(`crates/gamecraft-sim/tests/ballistics_rounds.rs`, 2026-12-01): for the M855 with a sight
6.5 cm over the bore zeroed at 100 m, the engine's elevation is within 0.0002 mrad of the
library's, the shot crosses the sight line within 2 µm at 100 m, and the path over the sight
line from 25 to 300 m is within 0.1 mm of the library's.

### Fire modes and zeroes

A launcher declares what its trigger and its sight can do, as data; each left out leaves the
launcher as every launcher was (fires while `fire` is held, one fixed zero), so no world moves
and no hash moves:

| Field | Meaning | Typical |
|---|---|---|
| `fire_modes` | 1 to 4 of `safe`, `semi`, `burst`, `auto`, each once, in the order the `fire_mode` action steps through them; the launcher starts on the first. `safe` fires nothing, `semi` one shot for each press of `fire` (a hold gives one), `burst` its `burst_shots` for each press at `rate_s`, `auto` while `fire` is held | `["safe", "semi", "auto"]` for a modern rifle; a machine gun `["safe", "auto"]` |
| `start_mode` | The mode the launcher starts on: one of `fire_modes`, so a list may keep the selector lever's own order (safe first) and the character still fires in the mode it is meant to. Left out: the first of `fire_modes`. The declared lever ([`clips.md`](clips.md), *The selector and the fire mode*) starts there too | a player's rifle `"semi"`, a machine gun `"auto"`, with the list in the lever's order |
| `burst_shots` | Shots of one press in `burst`, 1 to 1000. Left out: 3 | 3 |
| `zeros_m` | 1 to 32 settings of the zero, metres, each above 0 and at most 2000 and further than the one before: the `zero_up` and `zero_down` actions step through them, and the bore is raised over the aim by the elevation of the one chosen. A character starts on the setting that is its `zero_m` when the list has it, else on the first. Left out: `zero_m` alone, fixed | `[100, 200, 300]` for iron sights; an optic `[100, 300, 500, 800]` |

The **trigger** of a launcher with modes is kept from the first tick `fire` is held: whether
`fire` was held the tick before, and the shots a burst still has to fire. A press during a
burst adds nothing; let go or not, the burst runs out; a press after it is a new burst. The
launcher's **setting** of the zero is kept from the first tick `zero_adjust` is set. Both are
simulation state, and part of the state hash only from the moment they are kept: a world that
never holds `fire` on a launcher with modes, and never steps a zero, hashes as before.
`sim.state` says a character's `fire_mode` (its launcher declares modes) and `zero_m` (the
setting it aims with); `query.aim` and every shot use the elevation of the setting in use.

The impact moves by the range times the difference of the two settings' tangents: between the
100 m and the 300 m setting of the M855 with a sight 6.5 cm over the bore, a screen at 100 m is
hit 4.2 cm higher with the far setting, and one at 300 m 12.5 cm higher (the drop is the same
shot; `crates/gamecraft-sim/tests/weapon_settings.rs` checks it to 2 cm and 2 percent).

**The rate keeps the fraction of a tick.** A shot is due `rate_s` after the one before it,
and the simulation steps whole ticks: the wait after a shot is the rate less the fraction of
a tick the cycle before ran over ([`gamecraft_sim::combat::next_wait_s`]), so a published rate
is the rate on the field. A rate of 0.092 s is 652 rounds a minute and one of 0.086 s 698,
where six whole ticks gave 600 for both (`crates/gamecraft-sim/tests/it/recoil.rs` checks 650,
800 and 950 a minute over a second). Before 2026-12-06 every wait was a whole number of ticks.

### The sway of the sight line

A character that holds a launcher has a sight line that **wanders**: a slow, seeded drift of
its aim, by stance, that every shot leaves along and the window puts its dot and its view on
([`held-weapon.md`](held-weapon.md)). It is not the dispersion (the cone a shot is drawn in
around the aim) and not the kick (*Recoil*): it is where the aim itself stands this tick. The
data is the character's, with **estimates** to be matched by a play test:

| Field of `character.sway` | Meaning | Default |
|---|---|---|
| `stand_mrad`, `crouch_mrad`, `prone_mrad` | The amplitude of the wander in each stance, milliradians, 0 to `DISPERSION_MAX_MRAD` | `SWAY_STAND_MRAD` 2, `SWAY_CROUCH_MRAD` 1.2, `SWAY_PRONE_MRAD` 0.5 |
| `after_run` | What the amplitude comes to at most once a run has gone on long enough, as a factor, 1 to `SWAY_AFTER_RUN_MAX` (10) | `SWAY_AFTER_RUN` 2.5 |
| `fade_s` | Over how many seconds the run's share builds up while the character runs and wears off once it stops | `SWAY_FADE_S` 10 |
| `moving` | What the amplitude comes to at the walking speed, as a factor, 1 to `SWAY_MOVING_MAX` (10); below the walk, in the share of the walking speed moved at (since 2026-12-23) | `SWAY_MOVING` 1: a walk sways as standing does |

A character without the block sways by the engine's numbers; a block of zeros is a rifle
fixed in a rest. Each field is written only when it is not the engine's own.

The **mechanism** (`gamecraft_sim::sway`): the offset of the sight line from the look, `[pitch,
yaw]` in milliradians, is a function of the time and of nothing that is kept. On each axis it
is the sum of two sines of incommensurate periods (4 s, a breath at rest, and 1.3 s at 0.4 of
the first, so the pattern does not repeat in a breath), phased by the world's seed and the
character's id (`LABEL_SWAY`), so two characters do not wander alike and the same character
wanders the same every run. The amplitude is the stance's number, times the share of the
dispersion the character's breath leaves ([`Breath::spread`](#hold-breath): 0.4 while a breath
is held, 1.6 once it is spent), times what the load it carries does to its aim
([`inventory.md`](inventory.md)), times the run's factor in the share of it the character
still carries: the share rises by a `fade_s`'s worth a tick while it moves on the ground
faster than it walks and falls by the same once it stops. A block that says `moving` has one
factor more, `1 + (moving - 1) x share`, where the share is the speed on the ground over the
walking speed (its load's, 0 to 1: a run counts as a walk here, and `after_run` is on top of
it), eased from standing to the walk over `sway::MOVING_EASE_S` 0.2 s, twelve ticks, and back,
so that a step does not jump the line. Off the ground, swimming, on a vault, on a ladder or in
a seat the share goes to nothing. Since 2026-12-08 it is also
multiplied by what the mounts of the weapon in its hands leave of it (`sway_scale` on an
attachment, [`attachments.md`](attachments.md), *What an attachment changes about its
weapon*): a 0.5 mount halves the wander exactly, and without such a mount, or with one of 1,
the amplitude is what it was, to the bit. The offset follows the amplitude, so the window's
camera is on the narrowed line as the rounds are.

**Nothing of the wander is kept**: the offset follows from the tick, so no state hash moves
but through the rounds that fly along it; only the run's share is state, and it is hashed only
while it is not nothing (`HASH_MARK_WIND`), so a world where nobody ran hashes as it did. The
walk's share is state too, kept and hashed (`HASH_MARK_WALK_SHARES`) only for a character whose
block says a `moving` other than 1.
Every shot, a character's or a behaviour's, leaves along the look turned by the offset of its
tick and the kick. `query.aim` takes the kick off its answer (`recoil: false`) but never the
wander: a launcher's zero is solved for the look. `sim.state` says `sway_mrad: [pitch, yaw]`
while the character has a launcher and any sway, and `Sim::sway_at` gives the window the same
function between two ticks, so the dot and the camera are on the line the rounds take, at the
hip as much as aimed.

Before 2026-12-06 the simulation had no wander: the window's own sway was the picture's and a
shot left along the look wherever the dot stood.

### Recoil

Every shot of a launcher with a `recoil` block **kicks** the aim of whoever fired it, a
character or a behaviour: the next shot leaves along the look turned by the kick, and the kick
comes back towards the look. The numbers are the weapon's (**estimates** from the free-recoil
method, to settle in play); nothing here names one:

| Field of `launcher.recoil` | Meaning | M4A1, M16A4 (M855) | AKM (M43) |
|---|---|---|---|
| `up_min_mrad`, `up_max_mrad` | The kick up of one shot, drawn uniformly between the two, milliradians, 0 to `RECOIL_MAX_MRAD` (100: about 6 degrees) | 1.0, 2.0 | 1.5, 2.5 |
| `side_mrad` | How far sideways a shot kicks, milliradians, 0 to `RECOIL_MAX_MRAD`: the radius of a uniform draw to either side | 0.6 | 0.9 |
| `recovery_s` | How long the kick takes to come back to nothing, counted from the latest shot, above 0 and at most `LAUNCHER_TIME_MAX_S` | 0.25 | 0.25 |

A launcher without the block kicks nothing, as every launcher did before 2026-12-06.

The **mechanism** (`gamecraft_sim::weapon`, `Kick`): each shot draws its kick from the world's
seeded stream, forked by the label `LABEL_KICK`, the shooter and the number of its shot, like
the dispersion, so the same shot of the same world kicks the same on every platform. The kick
up is a pitch and the kick sideways a yaw, positive up and to the left. A shot's kick **adds to
what is left** of the kicks before it, and the whole comes back to nothing linearly over
`recovery_s` from the latest shot: a burst climbs, and fire faster than the recovery climbs to
a steady kick (a shot every 0.1 s, each kicking 2 mrad back over 0.25 s: a shot reads 0, 1.2,
1.92, 2.352 ... mrad and settles at 3, one and a half kicks). A stacked kick never takes an
axis past `RECOIL_MAX_MRAD`. Since 2026-12-08 the kick of a shot is multiplied by what the
mounts of the shooter's weapon leave of it (`recoil_scale` on an attachment,
[`attachments.md`](attachments.md), *What an attachment changes about its weapon*) where it is
stacked, after the draw: the same shot of the same world is drawn the same, a 0.7 mount
leaves 70 % of every kick to the bit and a burst climbs by the same closed form with the
smaller kick, the recovery stays the launcher's, and without such a mount, or with one of 1,
every kick and every hash is what it was.

The kick is simulation state, in the state hash only while any is left (`HASH_MARK_KICK`): a
world whose launchers declare no `recoil` hashes as before. `sim.state` says it as `kick_mrad:
[up, side]`; `query.aim` takes it off its answer unless `recoil` is false (the look that hits
when nothing kicked the aim, for a gun test). The window's camera turns with it, always, since
it is where the next round goes; the picture's own kick of the held model (2 degrees up, 5 cm
back; [`held-weapon.md`](held-weapon.md)) stays and is still dropped by reduced motion.

### A rested weapon

A launcher with a `rest` block kicks and sways less while whoever holds it is still in one of
the block's stances: a machine gun fired prone from its bipod (since 2026-12-23, the sandbox
game's request 108).

| Field of `launcher.rest` | Meaning | Range |
|---|---|---|
| `stances` | The stances it is rested in, any of `stand`, `crouch`, `prone`, each once | 1 to 3 of them, required |
| `recoil_scale` | The share of the launcher's `recoil` a shot gives at rest | `MOUNT_FACTOR_MIN` 0.1 to `REST_FACTOR_MAX` 1, left out 1 |
| `sway_scale` | The share of the sway of the sight line that stays at rest | the same |

`{"stances": ["prone"], "recoil_scale": 0.4, "sway_scale": 0.3}` is a bipod under a machine gun
(an **estimate**, to settle in play). A launcher without the block handles in every stance as it
did.

- **At rest** (`Sim::rested`) is on foot on the ground, in one of the stances, at no more than
  `REST_SPEED_MPS` (0.05 m/s) over it: not crawling, swimming, on a vault, on a ladder or in a
  seat. A gunner serving a ring mount shoots the mount's launcher, whose `rest` is not read: the
  cradle holds it. It follows from the document and the body, so nothing of it is kept and
  nothing is hashed but the shots it changes. The stance is the body's own, so a character on
  its way down is rested from the tick its posture is that stance.
- **With the weapon's mounts** (`recoil_scale` and `sway_scale` of an attachment,
  [`attachments.md`](attachments.md)) the shares multiply, and the product stops at a tenth
  (`Rest::share`): a foregrip of 0.8 on a gun rested at 0.4 leaves 0.32 of the kick, and two
  shares of 0.2 leave 0.1, not 0.04. Mounts that alone leave less than a tenth keep what they
  leave: a rest never makes a weapon worse. `attachment_factors` in the state stays what the
  mounts say.
- **The state says it**: `sim.state` has `rested`, true or false, for a character whose
  launcher has a `rest`, and nothing for any other.
- **Left for later: a deliberate deployment.** The engine does not look for what the weapon
  stands on, and nothing is pressed: the stance is the whole rule. A bipod set down by an input,
  on a wall or a sill, with a limited arc, is a field of its own beside `stances` in this block
  (`deploy`), which the parser refuses today, so a document of now keeps its meaning then.

### A reload

`sim.input {reload: true}` is a press, spent in the tick it is tried. It reloads whatever
launcher acts for the character:

- a **held fed weapon** (an item with a magazine well) takes the fullest magazine of the
  container's `reload_from` slots, in `reload_s` plus the source slot's `access_s`
  ([`inventory.md`](inventory.md), *Weapons*), as before;
- a **plain `launcher`**, a `weapons` slot, or a held weapon **without a well** is refilled in
  `reload_s` with rounds left (the magazine is topped up), and after its last round in
  `reload_empty_s` (the launcher's own when it sets one, else `reload_s`), never less than
  `rate_s`.

Nothing fires until it is done; `sim.state` says how far it is (`reload: {done, total_s, left_s,
empty}`, as an item launcher's). A press changes nothing while a reload is under way, while a
switch is, or when the magazine is full; a character that is down reloads nothing. Rounds come
from what the carrier has: without an inventory, as many as the magazine takes. The window's
held model plays its reload motion for all of them. Before 2026-12-06 a plain launcher refilled
by itself 2.5 s after its last round, at one time for empty and part-full, and refused the
press.

### Hold breath

A character that holds its breath (`hold_breath`, a held button) **while it aims** shoots
steadier for a limit, then worse until the breath is back. The simulation knows nothing of the
window's focus (`held-weapon.md`): what steadies is the aiming, so a hold at the hip does
nothing. The share of its launcher's dispersion a character shoots with (`Breath::spread`),
with **estimates** to be matched by a play test:

| Moment | Share | Constant |
|---|---|---|
| Nothing held, nothing to recover | 1 | - |
| Easing in over the first 0.3 s | 1 to 0.4, linearly | `BREATH_EASE_S` 0.3 |
| Held, up to the limit | 0.4 | `BREATH_STEADY` 0.4, `BREATH_LIMIT_S` 8 s |
| Held past the limit | 1.6 (worse than before) | `BREATH_SPENT` 1.6 |
| Let go after a whole breath: recovering | 1.6 easing back to 1 over 6 s | `BREATH_RECOVER_S` 6 s |
| Let go **before** the limit | 0.4 easing back to 1 over half a second: it costs nothing | `BREATH_PAUSE_S` 0.5 |

The recovery takes in proportion to what was used: a tenth of the limit, a tenth of the time.
A breath let go before its limit is a breath in its natural pause: nothing was spent, the
steadiness eases out over `BREATH_PAUSE_S` and nothing is kept once it has (so the hash of the
world returns to the one of a world where nothing was held). Holding again while the pause
eases out starts from the steadiness there is: nothing jumps. Holding again while a spent
breath recovers steadies nothing, and the recovery waits until the breath is let go. A
character that is down holds nothing. The breath (how long held, how long before it is back,
the steadiness left from a pause) is simulation state, hashed only while something of it is
kept; `sim.state` says it as `breath {held_s, recover_s, spread}` while it holds its breath or
gets it back, and the window's picture of the held weapon sways with the same share (the lag
`steadied` gives, times the share; `held-weapon.md`), as does the wander of the sight line
(*The sway of the sight line*).

## Health and damage

`health {max, current, armor}`: a hit takes `energy_j * damage_per_joule - armor` (at least 0)
from `current`. Reaching 0 produces a `down` event and the character stops taking input. What
"down" means for a game (respawn, lose, a body that can be looted) is the pack's triggers. A
character with hit zones takes that damage zone by zone, with each zone's share, and a zone's
rule can down it at once: *Bodies*. A landing from a fall takes health the same way, by its
impact speed alone (`falls.md`): a `fall` event, and `down` when it used up the health. A `health` may carry an `incapacitation` block: then 0 is
down and alive on a clock, to be revived, instead of dead at once (*Down, revive and die*).

## Perception and behaviour

Enough for enemies that patrol and react; navigation proper is M7.

- **Seeing**: a character sees another when it is within its range, within its field of view,
  and `query.line_of_sight` from eye to eye (or to the chest) is clear. The eyes are the
  simulation's one point for them ([`physics.md`](physics.md), *Seats*, since 2026-12-09): of
  a character in a seat that says where they are, where the seat puts them, and its chest as
  far from them as a standing body's. The range shrinks with
  the light (night, sun elevation), with mist and rain (the same extinction the renderer uses
  for its fog, so what a player cannot see in the picture an enemy cannot see either) and with
  the leaves along the line; a moving target is seen farther, and for a while after its shot a
  shooter is seen whatever the leaves (*Cover in vegetation*, below).
  What it costs (since 2026-12-24): side, range and field of view are asked before any line; the
  line stops at the first thing in its way, begins with what stopped it the tick before and
  looks at the ground last (`ray.rs`, `is_blocked`), with the answer of `query.line_of_sight`.
  `perception::sight_work` counts pairs, lines and entities looked at for the tests.
- **Hearing**: a shot produces a `heard` event for every character within a range that falls
  with distance, measured to its ear: where its posture puts its eye, and the eyes themselves
  of a character in a seat that says where they are (`physics.md`, *Seats*, since 2026-12-09). In a world with `sound` settings the range is not a number but follows from
  the shot's level, the distance, the air and the solids between (`sound.md`).
- **Behaviour** component: `behaviour {mode: "idle" | "patrol" | "guard", route: [[x, z], ...], team, engage_range_m, aim_error_mrad, reaction_s}`.
  A small state machine run by the simulation: patrol walks the route; on seeing a character
  of another team it turns, waits its reaction time and fires at it with its aim error; on
  hearing a shot it turns towards the sound and searches there (and, in a world with `sound`
  settings, hearing the steps of another team: `sound.md`); it returns to its route when
  it has seen nothing for a while. Its decisions are made from the same input records a player
  uses, so an agent can take over any enemy by sending input. How good a soldier is (the
  numbers of its behaviour, what it knows of each enemy, its alertness, the stress of near
  misses, the aim that settles, and fighting from cover) is [`ai.md`](ai.md), built
  2026-12-04.

## Cover in vegetation, movement and the flash of a shot

Built 2026-11-28 (`gamecraft-sim/src/vegetation.rs` and `perception.rs`; the numbers in the
table below).

A plant is no wall to a line of sight: its leaves take visibility away, as the mist does. The
simulation takes every plant as a **crown**: an ellipsoid standing on the entity's position, as
wide as the species' mature width and as tall as its mature height above the point where its
leaves begin (the ground for a bush, grass and ground cover; the top of the trunk for a tree, a
conifer or a palm), sized by the plant's growth and the entity's scale as the renderer sizes
it. A trunk hides nobody: it is only what a ray hits with `plants: true`.

Along the line from the seer's eye to the target's eye, and to its chest:

```text
visibility = exp(-sum over the crowns the line crosses of density * length inside) * water
seen when distance <= range * motion * visibility        (the eye line or the chest line)
motion = 1 still;  1 + 0.5 * min(speed / walk_speed, 2) when the target moves
range = min(view_range * light, visibility of the air)   (as above)
water = clamp(1 - murk, 0, 1)     (the metres of the line under water: water.md, since 2026-12-09)
```

**Water shortens the line too** (2026-12-09, `water.md`, *Sight under water*). Each metre of
the line under the surface of a water takes `1 / visibility_m` of the range from it (the
`water` component's clear-water distance, 10 m by default), from either side of the surface:
the murk of the way over its waters is `sum of length / visibility_m`, and the share left is
`clamp(1 - murk, 0, 1)`. Nothing is seen through `visibility_m` metres of a water; the eyes
above a shallow pond meet none. `query.line_of_sight` says `under_water_m` and `water`. A world
without water sees as it did, to the bit.

- **The seer's own bush hides little of what it sees outward.** A line that starts inside a
  crown does not count its first metre (`OWN_CROWN_FREE_M`) inside *that* crown. A character
  half a metre inside a bush sees out as if it stood in the open, and is seen from outside only
  within the share of the seer's range the half metre of leaves leaves. A line that starts
  outside every crown counts every leaf: a hedge between two characters hides both ways.
- **A hedge is a wall of leaves** (2026-12-08). Plants of a species the library grows as a
  hedge (`PlantSpecies::hedge`) that stand within `HEDGE_GAP_M` (2 m) of the next are one
  hedge: for each of them, a line takes the slab from the ground to the top of its crown, as
  thick as the crown is wide, from the plant half way to the next, and not its ellipsoid,
  which thins towards its ends. So a chest behind the gap between two segments a metre and a
  half apart is behind 0.6 m of leaves at 6 per metre (`exp(-3.6)`, 8 m of sight at 300 m),
  where the two crowns alone left it in the open; a line along the top of the row too. At a
  joint, where two slabs lie over each other, it is one plant's leaves, not both. A plant of
  a hedge kind on its own, and two three metres apart, are crowns as before; a table of
  species without a hedge kind sees what it always saw.
- **Movement shows.** A target faster than 0.05 m/s (`MOVING_SPEED_MPS`) is seen farther: 1.5
  times as far at its walking speed and twice from its running speed on, linear in between
  (`MOTION_RANGE_FACTOR`), the same shares by which it shoots worse when it moves.
- **A prone target in grass is seen less** because the lines to its eyes (0.33 m up, ahead of
  its feet) and to its chest lie in the tufts, where a standing character's lie above them:
  geometry alone, so on bare ground the posture hides nothing.
- **A shot shows the shooter.** For 2.0 s (`REVEAL_S`) after a shot of its launcher the shooter
  is seen within 300 m (`REVEAL_RANGE_M`, and no farther than the mist and the rain let one
  see) wherever the line is clear and the target is in the field of view: the flash, whatever
  the light and the leaves, and through water while it leaves anything of the line (since
  2026-12-09). `gm.overview` and `gm.sight` say `revealed`. It is not in the state
  hash: it follows from the shots, which the journal replays.

How thick the leaves are, per metre, by kind of plant (`species.list` says it of every species,
`leaf_density_per_m`, with where its crown begins, `crown_base_m`):

| kind | density (1/m) | half the visibility gone after | what it hides |
|---|---|---|---|
| tree | 0.8 | 0.87 m | a crown from 3 m up: whoever is looked down on through it |
| conifer | 1.5 | 0.46 m | a dense canopy; the mountain pine a cover 1.5 m high |
| palm | 0.5 | 1.39 m | little: open fronds, high up |
| shrub | 4 | 0.17 m | a character inside it or behind it |
| hedge | 6 | 0.12 m | everyone behind the row, both ways, across the gaps between its segments too |
| grass | 2 | 0.35 m | what lies in it: a prone character |
| perennial | 1.5 | 0.46 m | a crouched or lying character in a border |
| fern | 2 | 0.35 m | the same |
| ground cover | 4 | 0.17 m | nothing that stands: it lies too low |
| climber | 4 | 0.17 m | a character seen through a green wall |

With the default view range of 300 m, by day: in the open a character is seen at 300 m; half a
metre inside a shrub at 41 m (`exp(-2)` of the range); a metre inside at 5.5 m; behind a hedge
0.6 m thick at 8 m; walking in the open at 450 m, running at 600 m (a patrol with a view range
of 120 m: 180 m and 240 m). A simulation that was not handed the species (a `Sim` on its own)
sees through every plant.

**A plant's own density, and the season** (2026-12-06). A `plant` component's
`leaf_density_per_m` (0 to 100 per metre, written only when set; null is its kind's own) takes
the place of the table's for that one plant: a hedge clipped thin, a see-through bush. The
environment's `leaf_fraction` (`environment.set`, 0 to 1; null, the default: in full leaf) is
the share of its leaves a plant that drops them carries (`species.list` says `deciduous`: the
library's own word, so a grass, which keeps its blades, is not thinned, and an evergreen is
not either). A crown out of leaf keeps a tenth of its density (`BARE_CROWN_SHARE`: its
branches and twigs), a tenth more of the rest for every tenth of leaves, and all of it at 1,
where the numbers are those of the table again, to the bit. A plant's own density is thinned
the same way. So in winter a character half a metre inside a shrub is seen at 246 m
(`exp(-0.2)` of 300 m) instead of 41 m, and what a character sees follows the share at once,
on a running world too. `query.raycast` with `leaves: true` lists the crowns along its way up
to its hit (or `max_m`): where the ray enters each, the length inside it that is counted, the
density it was taken at and the visibility left after it, and `visibility`, what is left at
the end, the number `query.line_of_sight` gives over the same way. The share is a field of the
document, in its text and its static hash as the time of day is; what it does to a line of
sight is hashed by nothing of its own.

**The leaves are cover where there is no wall** (2026-12-04, replacing the decision of
2026-11-28 that vegetation was no cover; [`ai.md`](ai.md), *Concealment*). `query.cover` and a
behaviour with `cover_search_m` take the place in a plant whose crown covers a standing chest,
and the point behind it away from the threat, as candidates: their **concealment** is the mean
over the threats of `1 - visibility` of the better of the lines to the eyes and to the chest,
as above. A candidate scores `2 * (protection + concealment_weight * concealment)`, so a wall
that hides scores twice what a bush that hides fully does at the default weight of 0.5: hard
cover first, the leaves only where none is in reach. Hidden in the leaves, a character holds
its fire beyond `concealed_fire_range_m` (20 m) because a shot shows its shooter (above), and
is not drawn out by a shot it hears or by an enemy it still knows but cannot see.

Not yet: what the wind does to the leaves; and the picture, which draws every plant in full
leaf whatever `leaf_fraction` says, so a crown that hides a tenth in the simulation is drawn
with all its leaves. VisionCraft's flora grows a plant for a calendar month, not for a share
of leaves (`generate_in_season`: bare from December to March, 0.55 in April, 0.3 in November,
with autumn tints and flowers in bloom), so only 0 and 1 have a month, and a month brings
colours the share does not mean; what the renderer passes, and when, is an open decision
(`decisions.md`, 2026-12-06).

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
  | `wear` | How a plate of it degrades with the hits it takes, written only when present: a block `{radius_m, loss_m_per_j, fails_after_j?}` (*Plates wear*). A material without it stops every round the same way, as it always did. | |
  | `spall` | What a plate of it throws off its back face when a round stops in it or goes through it, written only when present (since 2026-12-09): a block `{fragments, mass_kg, speed_mps, cone_deg, depth_m}` (*Spall*). A material without it throws nothing. | |

  A starting table for a pack (tuning: the figures the sources give, and rules of thumb where
  they give none; `docs/decisions.md`, *A round goes through a material by its energy per front*).
  None of it declares `wear` or `spall`: *Plates wear* and *Spall* give the blocks a pack
  adds to let its plates degrade and throw fragments, beside these names or as its own.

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

- **The commands** (2026-12-07, *As built: the table while the world plays*): `material.set
  {name, resistance_mpa?, hard?, ricochet_deg?, deflect_mrad_per_m?, density_kg_m3?, wear?,
  spall?, effect?}` adds a material by name or changes the one that has it (only the fields
  given change; a null takes `density_kg_m3`, `wear`, `spall` or `effect` off; `resistance_mpa` is required for a
  material the world does not have), and `material.remove {name}` takes one out, refused while
  the ground, an entity's `material` component, a plate or a model's collider part still names
  it. Both work on a running world: from the next tick a round meets the new numbers.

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
  warning that names the node, and that part has none. A name that neither the world's
  table nor a pack has stops the round, as no material would, and the `hit` event says the name
  (*Materials of a pack* says who warns).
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
  dispersion does. Every draw comes from the world's seed, forked by a label, the round's
  shooter, its shot number and its `turns`: never by the round's id, which counts the rounds of
  the whole world, so a shot far away changes no round here (2026-12-23).
- The state hash gains the `turns` of the rounds a surface turned, under a mark of its own,
  written only when there are any; the static hash gains what the collision parts of the assets
  are made of, likewise. A world without materials hashes as it did.
- Each layer is one more cast through the spatial index, never a walk over the entities;
  `sim.state` and the session count them (`Sim::layers_crossed`). The wasmcheck scenario
  `penetration-burst` (a burst through a board and a door into a block, a round skipping off a
  plate) is bit-identical natively and in Node.

### What a pack declares

- Its materials in `materials.json` (*Materials of a pack*): the names above, or its own, with
  its own numbers. A world may have its own table over them.
- A `material` component on every wall, house, vehicle and prop that a round can meet, and on the
  ground (`terrain.material`). A collider node of a model says what its part is: the wall of a
  house `mud_brick`, its door `wood`, a car's body `sheet_steel`.
- On each launcher: `diameter_mm` and `penetrator` of its round, beside `mass_kg` and
  `ballistic_coefficient`. A launcher without them fires rounds that stop at everything.

### Materials of a pack

Since 2026-12-31 a pack gives materials with its models: a `materials.json` beside `pack.json`,

```json
{"gamecraft_materials": 1, "materials": {
  "canvas": {"resistance_mpa": 5, "density_kg_m3": 500}}}
```

a table by name with the fields of the world's own (*The data*), at most 256. So a piece of a
pack stops the same rounds in every world it is placed in, also in one that never heard of its
materials.

- **Layered by name.** A later pack's material stands in for an earlier one's of that name; none
  is taken away. The world's own entry of a name stands over them all: `material.set` on a
  pack's name gives the world an entry of its own, starting from the pack's numbers, and
  `material.remove` takes that entry off again, back to the pack's. `material.list` lists the
  packs' own in `from_packs`. An `effect` may name a preset of the packs.
- **A name is all a world keeps.** A world saved in its project (`project.save`) holds the names
  only and follows its packs: another figure in the pack is another figure in the world. The pack
  must be there, as for its models: a project whose pack is missing does not open, and a surface
  (a `material` component, a plate, the ground) with a name that neither the world nor a pack
  has is refused, naming the ones there are.
- **A file that leaves its packs behind takes them along.** `file.save`, `project.export` and
  `project.new` write the packs' materials that the world has no entry of its own for into its
  `materials`: the file opens without the packs and stops what it stopped. From then on they are
  the world's own, and a later change in the pack does not reach that file. A material's `effect`
  that names a pack's preset is written as the same effect over one of the engine's.
- **A run keeps what it began with.** The journal and a save hold the packs' materials
  (`materials`, only when there are any, so older files read as they did). They are data of the
  packs, as the rounds are, and not in the state hash: peers of one session need the same packs.
- **An unknown name is said.** What a part of a model says it is made of
  (`extras.gamecraft.material`) and what a `breakable` breaks into are not checked with the
  document, and a name that neither the world nor a pack gives stops every round. It is a warning
  now that names the entity, the asset, the material and the nearest name there is: in the
  `warnings` of `project.open`, `file.open`, `entity.add` and `prefab.spawn`, and in `unknown` of
  `material.list` for the whole world at any time.

## Bodies

Where a round hits a character, what it costs there and what its armour does. Built 2026-11-29
(M5 step 3). The concept is the ballistics research's of that day: zones,
plates on the currency of *Materials*, and a round's own depth in tissue instead of energy per
front (in gelatin two rounds of equal energy per front stop at 0.23 m and 0.60 m). A character
without a `hit_zones` and without a `plates` component is what it always was: one hit volume,
`energy_j * damage_per_joule - armor`, every hash and every file text unchanged.

### The data

- **`hit_zones`** component, on a character: `{"type": "hit_zones", "zones": [{name, from, to,
  radius, offset?, damage?, down_above_j?, down_after_s?, down_after_above_j?, limb?,
  bone_radius?, fracture_above_j?, bleed_ml_per_min?, bleed_above_j?}]}`. The body's zones that replace a default of the same name
  or add one (at most 24 beside the eight). Each is a capsule in the **body's own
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
  `down_after_s` (above 0 and at most 3600) is a clock: a hit that leaves at least
  `down_after_above_j` (0 to 1e9 joules; left out: 0, any energy at all) in the zone downs the
  character that many seconds later, and until then it fights on as the wound left it
  (*A wound's clock* below); `down_after_above_j` without `down_after_s` is refused. A zone may
  have all three: `down_above_j` downs at once and wins, the clock is for what the rule let live.
  `limb` (`arm_left`, `arm_right`, `leg_left`, `leg_right`) says a round through it lowers that
  limb's function. On a limb's zone only, `bone_radius` (a share of the zone's radius, above 0
  and at most 1) puts a **bone** in it: a capsule on the zone's axis that wide (0.25: a femur
  3 cm across in a thigh 12 cm wide), which a round that passes within it breaks; and
  `fracture_above_j` (0 to 1e9) says how much energy, joules, the round must still carry when
  it reaches the bone (left out: 0, any round that reaches it). Both are written only when
  set, `bone_radius` is refused without `limb` and `fracture_above_j` without `bone_radius`,
  each naming the field. `bleed_ml_per_min` (0 to 2000; *Bleeding* below) is how fast a
  character hit there bleeds, millilitres per minute: a hit that leaves at least
  `bleed_above_j` there (0 to 1e9 joules; left out: 0, any energy at all) opens a wound of
  that rate. Both are written only when set, and `bleed_above_j` is refused without
  `bleed_ml_per_min`, naming both.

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

  No default declares a bone: a world that says nothing about bones plays and hashes as it
  did (below, *What a pack declares*).

  Standing, the head is a sphere of 24 cm centred 1.67 m over the feet, the thorax 38 cm wide
  from the ribs to the shoulders, the arms 11 cm wide at the sides, the legs 24 cm each, meeting
  at the middle. None of the defaults has a clock: a world that sets none of the two fields
  keeps its file text and its hashes. What a realistic pack puts on them is under *What a pack
  declares*. None of them bleeds.
- **`health`** component, on a character: `{"type": "health", "max", "current", "armor",
  "blood_volume_ml"?, "bleed_down_share"?}`. The blood a character loses through its wounds
  (*Bleeding* below): `blood_volume_ml` (above 0 and at most 1e6 millilitres; left out: 5000,
  an adult's) is how much it has, and `bleed_down_share` (0.05 to 0.9; left out: 0.35) the
  share of it it loses before it goes down. Both are written only when set, and only mean
  something on a character with hit zones: a hit volume takes damage, it does not bleed.
- **`plates`** component, on a character: `{"type": "plates", "plates": [{zone, facing?, material,
  thickness_m, from?, to?, width_m?, bands?}]}`, at most 16. A plate is armour worn over a zone, by name (one of the
  character's zones: the defaults, or what its `hit_zones` says; a name the body does not have is
  an error that lists them), on the sides `facing` says: `front` (the way the character faces),
  `back`, `left`, `right` or `all` (a helmet), or a list of them (`["left", "right"]`: side
  plates; `all` stands alone, and each side once); default `front`, and one side is always
  written as the name. It is made of a material of the world's `materials` (which must exist)
  and is `thickness_m` thick (above 0 and at most 0.2). It covers a band of the zone, `from` and
  `to`: shares of the zone's own band, from its lower end (0) to its upper end (1), `to` above
  `from`; left out, the whole zone, and `from` 0 and `to` 1 are not written (since 2026-12-01).
  **`width_m`** (since 2026-12-09, above 0 and at most 2 metres) is how wide the plate is across
  the zone's axis, centred on each side it lies on: a point of the zone's surface is under it
  when it lies on that side's half of the zone and no further than half the width from the
  plane through the zone's axis and that side's axis (a front or back plate's width is
  measured along the body's right, a side plate's along its front). So a SAPI 24 cm wide
  (`0.24`) on the 38 cm chest covers 12 cm either side of the axis and leaves the flanks
  open, and a plate wider than its quadrant wraps round into the flank. Left out, each side
  is its quadrant, as before; refused with `all`, which has no side to be centred on.
  **`bands`** (since 2026-12-09) is a band per side: `{"left": {"from": 0.8}, "right":
  {"from": 0.8}}`, keyed by the sides the plate lies on (with `all`, any of `front`, `back`,
  `left`, `right`), each `from` or `to` left out being the plate's own. On a side it names
  the plate covers that band instead of its own: one helmet, cut high over the ears. Both
  are written only when given; a bad value names its field
  (`components.plates[0].width_m`, `components.plates[0].bands.left.from`).
  A character with plates has hit zones. **A plate takes its thickness off the zone it covers**
  (at most half the zone's radius): the zone is its capsule shrunk by the thickest plate over it,
  whichever band that plate covers, and each plate is a shell from its own inner surface up to
  the zone's own capsule, so armour never makes the body larger than the capsule a round is
  tested against. So the part of a zone no plate covers is thinner by that much. Whether and
  how a plate wears with the hits it takes is its material's `wear` (*Plates wear*, since
  2026-12-03); a plate of a material without it is the same at every hit.
- **On the round**: `launcher.tissue_depth_m` (above 0 and at most 5): how far it goes through
  tissue, its own depth, measured in gelatin: a 5.56 with a steel tip 0.25, a steel-core 7.62x39
  0.60, a 7.62 NATO ball 0.65. Left out, the round stops in the first zone of a body it enters.
- **On the round, optional**: `launcher.fragmentation`, written only when present:
  `{"reliable_above_mps", "none_below_mps", "after_depth_m", "fragments", "point_share",
  "spread_m", "fragment_depth_m"}` (2026-12-01). A round with it breaks up in a body, as a
  small-calibre service round does: `reliable_above_mps` and `none_below_mps` are the speeds
  at its entry into the body from where on it always breaks and below which it never does
  (above 0 and at most 3000; from 0 up to the first); between the two the chance rises
  linearly. `after_depth_m` is how much tissue it goes through first, over the zones of that
  one body (above 0 and at most 5). `fragments` is how many pieces its base becomes (1 to 16),
  `point_share` the share of its energy the point keeps (above 0 and below 1; the fragments
  share the rest), `spread_m` how far from the round's path the fragments end up at the end of
  their way (above 0 and less than `fragment_depth_m`), and `fragment_depth_m` how far a
  fragment goes through tissue (above 0 and at most 5). A bad value names its field. Left out,
  the round holds together, as every round did before.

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
   sides it covers and where that point lies in its band: the point's height along the body's
   axis as a share of the zone's own band (a point beyond the band's ends is at that end), from
   the plate's `from` up to its `to`. A side is read from the surface's outward way at that
   point: the point is on the side its way points to most, within 45 degrees of that side's
   axis (`all` is every side). So a front plate covers the front of a zone and not its flanks,
   and side plates the flanks and the temples, not the face. A plate with a `width_m` reads
   each of its sides as that side's half of the zone within the width instead of its
   quadrant, and a plate with `bands` reads the band of the side the point is on (of the
   sides it is on, the first whose band holds it; a plate `all` around reads the four
   quadrants, and the crown and the sole, on no side, by its own band). A way within
   `PLATE_SIDE_EPSILON` (a billionth) of the plane between two sides is on both, and one that
   points straight up or down on none but `all`: a round from straight behind meets the back,
   never also a side by rounding.
   Where the plate does not cover, the shell is not in the round's way and it meets the zone as
   if the character wore nothing there. Two plates may cover one zone, each over its own band
   (a helmet and a visor below its rim); of two that cover the same spot the one listed later
   is met first, and a round that goes through it meets the other's remainder. **A shell
   within a zone's chord** (2026-12-01): the shell is met wherever the round enters it from
   outside, also inside the stretch of tissue the round has ahead in a zone it is in. The walk
   looked for a plate from where it last searched, past the exit of the zone it was in, so a
   shell the round crossed inside that zone's own chord was crossed without being met: a round
   from the side at 1.15 m crosses the abdomen's outline 9 mm before it leaves the arm that
   hangs over it, and a side plate over the abdomen's flank took nothing from it. Now a shell
   entered within that stretch (up to the zone's exit, or to where the round's depth runs out)
   ends the stretch there: the zone is paid for the piece up to the shell (a `penetrate` whose
   `exit` is the plate's `point`) and the plate is met at its shell as from outside, with the
   energy the round has after that piece, by the rules below, on the sides and over the band
   it covers. So a steel side plate 6.35 mm and a ceramic one 20 mm over the abdomen stop the
   side shot through the arm. A round without a depth stops in the first zone as it did. A
   round that crossed a shell where the plate does not cover it and is in the shell, or under
   it, where it does, is not stopped by it: a plate is met where its shell is entered from
   outside. The material's rule of *Materials* decides: it **stops** `e / R` metres in (a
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
   **Overlapping zones** (2026-12-01). The walk is in one zone at a time, and zones may overlap:
   the default arms hang over the trunk's zones, and a round from the side at 1.15 m leaves the
   right arm 9 mm inside the abdomen. A round that leaves a zone at a point another zone's
   capsule holds is entered in that zone *there*: its entry is that point (the `penetrate`'s
   `point` is the `exit` of the zone before, and its `normal` faces back along the round's way,
   as for a ray that starts inside a shape), its chord runs from there to the zone's own exit,
   and every rule of a zone applies from there, to the depth the round has left when it enters
   (energy by path, a limb by the share of that depth spent there, `down_above_j`, a clock, the
   bone from there on). Of the zones that hold the point the round leaves the first comes first
   (ties by the zone's place in the body), and it is entered before anything that lies ahead of
   the point. The zone it just left does not hold the point (its exit is the point), so nothing
   is entered twice at one hand-over; a zone it left before that holds it is entered again
   (below). So every stretch of the way is paid for once, and a round that stops there is
   reported as entered at that point (`hit.point`, with `depth_m` from it).
   **One rule: the zone it leaves first** (2026-12-01). Wherever a round is put among zones,
   it is in **the zone it leaves first of the zones that hold the point it is at**, ties by
   the zone's place in the body: where it leaves a zone (above), where it starts inside the
   body (after a plate turned it, where it broke up; before, it took the first of them in the
   body), where a fragment starts and wherever a fragment leaves a zone (item 6), and where it
   comes upon the entry of another zone while in one.
   **A zone inside a zone's chord** (2026-12-01). The hand-over is made wherever the round
   comes upon a surface inside the stretch it has ahead in a zone, not only where it leaves
   it: a plate's shell entered from outside (item 2) or the entry of a zone the round is in
   from there ends the stretch. So a zone whose entry lies within the chord of the zone the
   round is in is entered at its entry when the round leaves it before that zone (a small
   vital zone inside the thorax);
   one it leaves after (the abdomen, whose outline a side shot at 1.15 m crosses 9 mm before
   the arm that hangs over it ends) does not end the stretch and is entered where the round
   leaves the arm, as above. Of zones entered at one point the round is in the one it leaves
   first. The zone it was in is paid for the piece up to that entry (a `penetrate` whose
   `exit` is the next one's `point`), the inner zone by every rule of a zone from its entry to
   its exit, to the depth the round has left, and where the round leaves the inner zone it is
   in the outer one again, since that point is one the outer zone's capsule holds: outer,
   inner, outer, each piece by the depth rule, so the pieces cost what the one chord would
   have, and a round that stops in the inner zone is reported there. A zone of the thorax's own
   shape is never entered beside it: its entry is the thorax's entry, not within its chord,
   and its exit is the thorax's exit, which no zone holds. Of two zones of one shape the first
   in the body is the one entered, once.
4. **What it costs.** Each zone passed takes `deposited * damage_per_joule * zone.damage`; the
   target's `armor` comes off once. So a round that stops in one zone does what it always did
   where the zone's share is 1. A zone's `down_above_j` downs the character at once (its health
   is 0 from then on) whatever its health was; otherwise it is down when its health is. The
   `down` event names the zone whose rule downs it, and the last zone the round was in when
   its health does (since 2026-12-01; it was always the last zone, the thorax after a small
   zone inside it had downed the character). A hit that downs by either of these ends the
   matter: no clock starts for it.
5. **Limbs.** A limb's zone lowers that limb's function by the share of the round's depth spent
   there (a round that stops in it, or has no depth, costs it all). The simulation keeps the
   four functions (1 sound, 0 disabled; `sim.state` lists `limbs` while any is below 1; nothing
   raises them yet). The worse arm's loss multiplies the character's dispersion by
   `1 + 2 * (1 - function)` and takes its aim below half: a rifle is held with both hands. The
   worse leg's loss multiplies its speed by `1 - 0.75 * (1 - function)`.
6. **Bones** (2026-12-01). A limb's zone with `bone_radius` has a bone on its axis, that share
   of the zone's own width (never wider than the zone as the body holds it). A round whose way
   through the zone passes within the bone, and that reaches it with at least
   `fracture_above_j` left, **breaks** it. The energy it has that far in is what it carried
   into the zone less what it spent on the way, evenly over its depth (a round with no depth
   of its own keeps all it has until it stops). A broken limb's function is gone at once,
   whatever share of its depth the round spent there, and the bone stays broken (nothing mends
   it yet):
   - **A broken leg carries no weight.** The character is prone at once, at the prone notch
     (`stance: "prone"`: up on the elbows, where it can still crawl and shoot), not at the
     stance's own pace; it rises no further while the bone is broken, whatever its input asks
     (`stance: "stand"`, `stance_adjust`, a press of `jump`: held at the notch, not refused, so
     an input that keeps asking to stand loses nothing else), it cannot run or jump, and it
     crawls at the leg-wound rule: a quarter of the walking speed for the prone notch and a
     quarter of that for the leg with no function left (0.10 m/s for the default character).
     A splint changes that for the rise and the walk only (*A splint*, 2026-12-31): the leg
     never runs or jumps while the bone is broken, splinted or not.
   - **A broken arm cannot hold a rifle**: the aim is taken and the shots widen, exactly as for
     an arm a round disabled without a bone. The body stands.

   A round that passes outside the bone leaves it whole and costs the limb its share of depth,
   as before: a leg spent to 0 by flesh wounds is not a broken one, and the character stands
   and shuffles on it. That is the research's point (the research, *armour and wounds* 2.3): a rifle
   bullet that hits a long bone comminutes it, handgun bullets far less reliably, and no
   per-bone energy threshold is published, so *bone hit* is its own fact beside *energy
   deposited*. A `fracture` event says it.

6. **A round that breaks up** (2026-12-01). A round with a `fragmentation` block that enters
   the body at `v` m/s breaks up after `after_depth_m` of tissue in that body (over the zones
   it passed, counted afresh in each body), with the chance `(v - none_below_mps) /
   (reliable_above_mps - none_below_mps)`, kept to 0 to 1: one seeded draw (the world's seed,
   forked by the label of fragmentation, the round's shooter, its shot number and its `turns`, like the other
   ballistic draws), made where the break would fall, at most once in a round's flight. It
   breaks only inside a zone it still has tissue to go in; it leaves what it leaves up to
   there. From where it broke:
   - Its base becomes `fragments` fragments, each with `(1 - point_share) / fragments` of the
     energy the round had left, each turned by a seeded direction (its own fork of the same
     stream, by its number) in a cone that is `spread_m` wide at `fragment_depth_m` of its
     way, and each walked through the zones it meets from there for at most
     `fragment_depth_m` (its zones by the one rule of *Tissue*: where it starts, and wherever
     it leaves a zone, it is in the zone it leaves first of the zones that hold that point,
     2026-12-01; before, its first was the first in the body. A zone wholly inside another
     along a fragment's way it does not enter: it stays in the zone it is in to that zone's
     exit or the end of its depth), by the round's rule for energy (since 2026-12-01; before,
     a fragment that left a zone with depth to spare kept part of its energy to itself): each
     zone takes
     the share of its path of the depth the fragment has left there, all of it where its depth
     runs out. A fragment stays in the body: it stops where its depth runs out, where no zone
     lies further along its way, or at the body's capsule, and meets no plate. What it still
     has where its way so ends outside a zone is not left in a zone: it is the fragment's
     `exit_j` on the event, so what the zones took of each fragment and what it carried out
     add up to what it started with. A zone a fragment passes takes its share of
     the damage, its `down_above_j` rule applies to what the fragment leaves there, and a
     limb's zone loses the share of the *fragment's* depth spent there; so a fragmenting round
     through an arm costs the arm more than one that holds together.
   - The point goes on from there as the round it was, with `point_share` of the energy and
     the depth it had left (less the `after_depth_m` it spent): the same rule, the same events
     (a `penetrate` for each zone it passes from where it broke, the `hit` where it stops:
     `point` is where it broke, `depth_m` how far the point went on). The break is not counted
     as a surface that turned it: a point that leaves the body tumbles after tissue as any
     round.

   Nothing changes outside bodies: no fragment becomes a projectile in flight. What a break
   makes different is where the energy stays: more of it in the body where the round broke
   (the fragments' share), less in what is behind.

### A wound's clock

Built 2026-12-01 (a realism pack's top body-model request). In real wounding a hit does not take a man
out when it lands: with his heart or aorta destroyed he keeps some 10 to 15 seconds of
voluntary action (the oxygen his brain still holds), a liver or spleen hit gives him tens of
minutes, and only a hit in the brainstem or the high spinal cord is instant. So a zone may
carry a clock.

6. **The clock.** A hit that leaves at least `down_after_above_j` in a zone with `down_after_s`
   starts one: the character is down from the tick `ceil(down_after_s / DT)` after the tick of
   the hit, and until the start of that tick it acts as the wound left it (it moves, aims and
   fires with the health and the limbs it has). A character keeps at most one clock, the
   earliest: a later hit with a shorter one brings its down forward, a longer one changes
   nothing. At its tick the character goes down exactly as a hit that used up its health leaves
   it (its health is 0, it takes no input), with a `down` event that names the zone of the hit
   that started the clock and says `delayed: true`. If it went down earlier by any other cause,
   a round, a fall or a command, the clock is dropped and gives no second `down`. Whole ticks
   only, a division and a rounding up: the same bits on every platform. `sim.state` lists a
   character's `down_at_tick` while its clock runs.

   Of one round through several zones it is the shortest clock that is kept, and a plate that
   stops a round starts none (the blow of a stopped round has no zone rule). A bleeding puts
   the tick its loss downs the character in the same slot (*Bleeding* below): of a zone's
   clock and a bleeding the earliest wins, and there is one `down`.

Stated numbers that are tuning: the default table (the shares, 4 for the head, 80 J and
2500 J), `BLUNT_SHARE` 0.1, 2 and 0.5 for the arms, 0.75 for the legs, at most 16 zones and
plates met in one body before the next stops the round (and as many for each of its
fragments), and for bones a quarter of the zone and 50 J (below). The recommended bands below
are tuning on the research's numbers.

With the table and the defaults: a 5.56 (M855: 5.7 mm, penetrator 0.6, 0.25 m of depth) at 100 m
(1335 J) is stopped by 6.35 mm of mild steel on the thorax (31 J/mm2 against 34) and by 20 mm of
ceramic (6.3 mm in), and the body takes 7 of the 67 it would have taken; the same round 25 cm
lower, below the plate, leaves 60 in the abdomen. It goes through a 1.5 mm helmet into the head
and downs at once (80 J is little: so does a .22 at 50 m); through a 24 cm head it has a
centimetre of depth to spare, and downs by the rule all the same. Through an arm (11 cm) it
spends 43 % of its depth and goes on; through a leg (24 cm) with 30 cm of depth it keeps 20 % and
stops 6 cm into the leg of the one behind.

### Bleeding

Built 2026-12-01 (a realism pack's second body-model request, after the clock). Of the
soldiers who died of wounds they could have survived, nine in ten died of haemorrhage
(Eastridge, *Death on the battlefield*, 2012), and the wound that kills is usually not the one
that downs at once: a round through a thigh without the bone opens a hole that loses blood
for minutes, and whether a tourniquet goes on in time is the whole decision (Kragh). So a
zone may bleed, and a character has blood.

1. **A wound.** A round that leaves at least `bleed_above_j` in a zone with `bleed_ml_per_min`
   opens a bleeding wound there, of the zone's rate: a `bleeding` event says it. One wound per
   round per zone, the first time the round leaves that much there (its fragments included, so a
   round that breaks up opens no more than the round it was); a second round in the same zone
   opens a second wound. A plate that stops a round opens none, and a hit that downs the
   character itself opens none. A character's wounds add up: its rate is the sum of their rates.
2. **Blood.** Every tick costs each wound its rate: the character's `blood_volume_ml` is
   emptied at `rate * DT / 60` millilitres a tick, and `sim.state` lists `blood_lost_ml` and
   `bleed_ml_per_min` while it bleeds. The tick a wound opens in counts as a whole one, as a
   clock's does: by the end of the tick of the hit it has cost a tick's worth, and a minute of
   ticks at 200 mL/min is 200 mL. **Whole numbers:** the simulation keeps a rate in whole
   microlitres per minute and the loss as the sum over the ticks gone by of the rate of each
   tick (microlitres times ticks per minute, of which 3600 is a minute), so nothing is rounded
   away between ticks however slow the wound and nothing drifts: the same integers on every
   platform. (`bleed_ml_per_min` is taken to the nearest microlitre per minute; a rate of 0
   opens nothing.)
3. **The down.** When the loss reaches `bleed_down_share` of `blood_volume_ml` (1750 mL of
   5000 by the defaults) the character goes down as a hit that used up its health leaves it:
   health 0, no input, a `down` event that is `delayed` and says `cause: "bleed"`, naming the
   zone that bled most by then and whose round opened that zone's first wound. The tick is
   **computed where the rate changes**, not waited for: between two hits the loss is a straight
   line, so a wound computes `ceil((share * volume - lost by the tick before) / rate)` ticks
   from the tick of the hit, in whole microlitres, and puts that tick in the pending slot with
   the cause `bleed`. There the rule of *A wound's clock* holds: the earliest of a character's
   clocks stands, a zone's or the bleeding's, a later wound can only bring it forward, and a
   down by any other cause (a round, a fall, a command) drops the clock and ends the bleeding
   without a second `down`. From its tick the character bleeds no more: its record goes, as a
   spent clock does.
4. **The arithmetic** of the first test: a thigh at 200 mL/min, 5000 mL, a share of 0.35. The
   loss that downs is 1750 mL; at 200 mL/min that is 8.75 minutes, 525 seconds, 525 / DT =
   31500 ticks; a hit in tick 1 downs in tick 31501, with exactly 1750 mL lost. A second
   wound of 100 mL/min in tick 601 has 600 ticks of the first to account for, 600 * 200 / 3600
   = 33.3 mL: (1750 - 33.3) / 300 = 343.3 s = 20600 ticks, so tick 21201.
5. **A tourniquet on a limb's zone** (2026-12-01, after the bleeding). A treatment is an
   input, as a stance is: `sim.input {entity, treat: {target, zone, kind: "tourniquet",
   duration_s}}`. `entity` applies it, itself allowed (self-aid); `duration_s` (0 to 600) is
   how long the application takes and is the game's number, from its own item data (the engine
   has no items). It takes `ceil(duration_s / DT)` whole ticks. While it is applied nothing
   changes: the zone keeps bleeding. One application per treater at a time: a new `treat` of
   the same treater replaces it (`treatment_dropped`, `replaced`); if the treater or the
   target goes down, or one of them leaves the running world, it is dropped (`down`,
   `removed`) and nothing is applied. **When it is done**, at the start of the tick
   `start + ticks`: the zone's rate leaves the character's, the blood already lost stays lost
   (the credit is kept), and the zone is **marked**: a later wound there opens no bleeding
   wound, because the tourniquet sits above it; wounds on other zones still do. The down tick
   of what still bleeds is computed again where the rate changes, as a wound computes it:
   `tick + (down_at - what was lost by the tick before).div_ceil(rate)`, in whole
   microlitres; it replaces the pending slot that counted the bleed, and when nothing bleeds
   any more that slot goes. A slot a zone's clock (`down_after_s`) holds is not touched: it
   was the earlier, and the bleeding only comes later now. A down due in the same tick comes
   first. Refused, naming the field: a kind there is not, a zone the target does not have, a
   zone without a `limb` (truncal: no tourniquet reaches it), a target that is down or has no
   health (nothing to stop), a treater that is down, and a zone that has a tourniquet on
   already or is being tied one by another character. A tourniquet goes on a sound limb too:
   the mark is state, in the hash under a mark of its own with the applications in progress,
   and from then a wound there opens nothing. The record of blood lost stays from the first
   bleeding wound or the first tourniquet until the character goes down: `sim.state` lists
   `blood_lost_ml` and `bleed_ml_per_min` (0 under tourniquets), its `tourniquets` and, under
   the one treated, the application as `treating`. (Since 2026-12-05 this by-kind form is the
   one treatment without an item; everything else is an item's `treatment`: *Treatment and
   healing*, which also took the stillness and the reach into the rule.)
6. **The arithmetic of a tourniquet.** Test 1: the thigh at 200 mL/min from tick 1 (down due
   in 31501), self-aid asked for at tick 601 with `duration_s` 30: 1800 ticks, done at the
   start of tick 2401. Ticks 1 to 2400 bled, 2400 of them: 2400 * 200,000 = 480,000,000 in
   the unit of the credit, / 3600 = 133,333 µL: the credit of 133.333 mL. From tick 2401
   nothing bleeds: the slot goes, `treated` says `down_at_tick: null`, and no `down` ever
   comes. Test 2: the thigh at 200 from tick 1 and the abdomen at 250 from tick 301, a
   tourniquet on the thigh done at the start of tick 2401. By the tick before,
   2400 * 200,000 + 2100 * 250,000 = 1,005,000,000 (279.166 mL) were lost. At the 250 mL/min
   that remain, (6,300,000,000 - 1,005,000,000) / 250,000 = 21180 ticks exactly: down in tick
   23581 with exactly 1750 mL lost, naming the abdomen (5,820,000,000 against the thigh's
   480,000,000) and its shooter. Without the tourniquet the two wounds would have downed the
   character in tick 14168.

### Treatment and healing

Built 2026-12-05 (roadmap M5, healing and treatment). A tourniquet is one treatment, and its
numbers were the game's to pass with each command. The others a realism pack needs are
treatments too, with numbers of their own: a dressing that stops most of a wound's bleeding
where no tourniquet reaches, a splint that lets a broken limb carry weight, a medkit that
gives blood and health back. So what treating with an item does is **data of the item**, a
pack's, and applying any of them takes time during which the treater is busy.

1. **The data.** An item's `treatment` component: `kind` (`tourniquet`, `dressing`, `splint`
   or `heal`), `applies_to` (the sites of a body it goes on, each once: `limb`, a zone with a
   `limb`; `junctional`, a zone a pack marks so; `truncal`, a zone without a `limb` that is not
   junctional; left out only for a heal, which is for the whole body), `duration_s` (0 to 600,
   whole ticks rounded up) and the effect of its kind: a dressing `stop_share` (above 0, at
   most 1), a splint `function_share` (above 0, at most 1), a heal `health_per_s` (0 to 10000),
   `blood_ml_per_s` (0 to 1000) and `up_to` (the share of `max` health it restores to, above 0,
   at most 1; left out: all of it). A field of another kind is refused, naming it; a
   tourniquet cannot name `truncal` (there is no limb to tie it to) and a splint names `limb`
   only. A zone gets `junctional: true` for the groin, the axilla or the neck (written only
   when set, so no world text moves); a dressing made for those sites is the only thing that
   stops them in time. `component.list` documents it as the other components.
2. **Applying.** `sim.input {entity, treat: {target, zone?, item}}`: the item, by its
   prefab's id or its name, is one the treater carries (in a slot of a container it carries);
   when the application is done one unit of it is used up. **The item is got out of its slot
   first** (2026-12-09): the application takes the slot's `access_s` (the seconds a character
   needs to take one item out of it; 0 when left out), in whole ticks rounded up, and then its
   own `duration_s`, so the whole takes the two added. A slot without `access_s` takes the
   item's time only, as before, and such a world plays and hashes as it did. Until the item is
   out it must still be where it was found, within what the treater carries: gone from there
   before then (taken out, moved or removed, by a command or a change of the running world),
   the application is **dropped** (`treatment_dropped`, reason `item`) and nothing is used;
   from the tick it is out the item is not looked at any more, and one unit is used up wherever
   it is then. The item is not moved in the document when it comes out: it stays in its slot
   until it is used up, so an application that ends before then leaves everything as it was.
   The by-kind form `{target, zone,
   kind: "tourniquet", duration_s}` stays as it was (2026-12-01), for a game that keeps no
   items, and takes no access time; `remove: true` with it **takes a tourniquet off**, in the
   seconds given. The two
   forms are not mixed. Self-aid needs no reach; another character is treated within the
   treater's `reach_m` (2 m by default) of its eye to the treated body's axis. Of a body that
   lies the axis is where it lies, along its whole length, so a medic reaches it by its back
   or its head as by its feet (since 2026-12-28, for a body down without a box of fall and
   one prone by will; a body in its box of fall was met so before), and never farther than
   the same body standing at its feet was. A treater
   whose input moves, jumps, vaults or fires, or that is in the air, treats nobody: the
   command is refused, and an application in progress is **interrupted**. A target at health 0
   is refused, as since the tourniquet, unless its `health` has its `incapacitation` block on:
   then it is down and alive and takes every treatment, and a revive besides (*Down, revive
   and die*). A prone, wounded character that is alive is treated like a standing one.
3. **A dressing** stops its share of what the zone's wounds bleed when it is applied, in whole
   microlitres: a wound opened later in the zone bleeds in full. The zone keeps three things
   apart: its wounds, what a dressing stops and the tourniquet's mark. So a dressing goes
   under a tourniquet (nothing changes until it comes off), and **a tourniquet taken off**
   gives the zone what remains: its wounds less what the dressing stops. A new wound there
   opens a bleeding wound again, which under the tourniquet it did not. The down tick of what
   still bleeds is computed again at each change, as a wound computes it, and what was left
   with no clock at all (everything stopped) gets one again when something bleeds.
4. **A splint** raises the limb's function to its share; a limb that works at the share already
   keeps what it has (nothing to splint). The bone is not mended: `broken` still names it. But
   a splinted broken leg carries weight again: asked to stand, the body rises, where an
   unsplinted broken leg keeps it prone (*A broken bone*). Since 2026-12-11 the share is judged
   on what the limb's wounds leave it: a tourniquet on the limb goes on taking its share of
   that (*Ischaemia*), and a limb lost to one is refused, naming it. **A splint is for the
   fracture** (2026-12-31): a break is among what the wounds leave the limb (the bone costs it
   all its function at once), so a splint has work on a broken leg that bleeds nothing, named
   or chosen by a press with nothing named (*Treatment by one key*); and what it does not mend
   stays: the bone stays broken, a later round costs the limb again, and the leg never runs or
   jumps while the bone is broken, splinted or not (`Limbs::may_run`). A splint holds a limb
   at a walk, as one does in first aid; it does not make the bone whole.
5. **A heal** needs no zone. From the tick after it is asked for (after the item is out of its
   slot, for an item in a slot that has an `access_s`) to its last it restores a
   tick's worth at a time: health by a closed form from where the heal started (so the cap is
   reached on the tick the numbers say, whatever they are; when anything else moved the health
   meanwhile, a round or a command, it restores from what there is now), up to `up_to` of
   `max` and never beyond `max`; blood never beyond what the character lost. The down tick of
   its bleeding counts at the rate that remains after the heal, and at the whole rate again
   when the heal is done. It is done early, with `treated`, when the health is at its cap and
   no blood is left to give back, and not before the item is out.
6. **Interrupted.** At the end of a tick in which the treater moved (its stored input moves,
   jumps or vaults, or it left the ground), fired, was hit (a round that stopped in it or went
   through it) or hurt by a fall, or the treated got out of its reach, the application ends: a `treatment_interrupted` event says why
   (`moved`, `fired`, `hit`, `reach`) and **the progress is lost**: nothing is applied, the
   item is not used up, and the next `treat` starts over. A trigger waits for it with
   `{"event": "treatment_interrupted", "who"?, "target"?}`. The treated may be moved: only
   losing it ends the application. The same holds for the access part: an application ended
   while the item is still in its slot, interrupted or dropped, uses nothing and leaves the item
   and the wound as they were, and the next `treat` gets the item out from the beginning.
7. **The state.** `sim.state` lists, while a character keeps a record of blood, its `wounds`
   (`[{zone, ml_per_min, lost_ml, tourniquet, dressed, splinted?}]`: what each zone bleeds
   now, 0 under a tourniquet and the part a dressing leaves under one, and `splinted: true`
   while its limb is), its `dressings` (`[zone, ...]`, while it has one), under its `limbs`
   the `splinted` limbs (while any), and `treating` as
   `{treater, zone, kind, started_tick, out_at_tick, done_at_tick, progress, left_s, phase,
   remove?}`: `out_at_tick` is the tick the item is out of its slot at the start of
   (`started_tick` at once when there is nothing to get out), `phase` is `"access"` until then
   and `"application"` from that tick, `left_s` the seconds until it is done, and `progress`
   0 to 1 by the end of the last tick, the access part included; `remove: true` for a
   tourniquet being taken off. On the treater itself what it applies is `applying`
   (`{target, ...}` the same), and since 2026-12-09 `entity.get` of either character says the
   same two. A heal's `zone` is `""`.
8. **The arithmetic** of the tests (`gamecraft-sim/tests/it/healing.rs`). A dressing: the
   thigh at 200 mL/min from tick 1, nine tenths stopped by a dressing done at the start of
   tick 841. The minute after costs 20.000 mL where the undressed minute costs 200.000 mL, to
   the microlitre (840 * 200,000 + 3600 * 20,000 against 840 * 200,000 + 3600 * 200,000), and
   the down moves from 31,501 to 307,441 ((6,300,000,000 - 168,000,000) / 20,000 after 841).
   A tourniquet off: on at once at tick 601, taken off from tick 1801 in 30 s, done at the
   start of 3601: the thigh bleeds its 200 mL/min again, the line runs from the 33.388 mL of
   tick 601, down in 34,500, and a new round there opens a second wound (400 mL/min). A
   splint: a round through the femur at tick 1 leaves the leg at 0 and the body prone; a
   splint of one half done at the start of 1081 raises it to 0.5, the bone still broken, and
   asked to stand the body gets up. A heal: from 40 of 100 health at 10 a second up to three
   quarters reaches exactly 75.0 at the start of tick 811, 210 ticks after it was asked for at
   601, and is done there (it could have run to 1201); its 100 mL/s gives the thigh's blood
   back from the first tick (31.777 mL lost by the end of tick 602: the tick's own 0.055
   again), so the line after it runs from 0. And one does not get beyond the maximum: 95 at
   10 a second is 100.0 after 30 ticks and done. The access part (2026-12-09): the same
   dressing in a slot of 1.5 s, asked for at tick 601, is out of the slot at the start of 691
   and done at the start of 931; by the end of tick 930, 930 * 200,000 = 186,000,000 were lost,
   and the down moves to 306,631 ((6,300,000,000 - 186,000,000) / 20,000 = 305,700 after 931).
   In a slot of 2 s, the medic asked to walk at tick 661 with 60 of the 420 ticks gone: nothing
   is used, the wound bleeds on and the down stays at 31,501. A heal with no cap in a slot of
   1.5 s, from 40 of 100 at 10 a second: the health stands at 40.0 through tick 691 and is
   100.0 at the start of 1051 (601 + 90 + 360), where it is done; in a slot without `access_s`
   it would be done at 961.
9. **The same inputs give the same events and hashes**; a world where nobody treats writes
   nothing new and hashes as it did (*Determinism, hash and cost*), and so does a world where
   no slot says `access_s`: the tick the item is out is written only where there is one to get
   out.

### Ischaemia

Built 2026-12-11 (roadmap M5; in *Open* until then as "a limb under a tourniquet does not
suffer (about two hours, then the limb is lost)"). A tourniquet stops the bleeding of a limb
and stops its blood with it. The engine has the rule and a pack has the numbers: how long a
limb bears that is **data of the limb's zone**, as what treating with an item does is data of
the item (AGENTS.md rule 16).

1. **The data.** An optional `ischaemia` block on a hit zone that has a `limb`:
   `{suffers_after_s, lost_after_s}`, seconds above 0 and at most a day (whole ticks, rounded
   up), the second at least the first. Written only when given, so no world's text moves.
   Refused, naming the field: a number that is not finite, not above 0 or over a day; a
   `lost_after_s` under `suffers_after_s`; and the block on a zone without a `limb` (a junction,
   the trunk: a tourniquet there is on no limb to starve). `component.list` documents it. Left
   out, as in every world before it, a limb under a tourniquet loses nothing.
2. **The count.** While a tourniquet is on a zone of the limb and that zone has the block, the
   simulation counts the limb's whole ticks without blood, in whole numbers: the tick the
   tourniquet goes on in counts as a whole one. The count of a limb is added up over the
   tourniquets on it and kept when one comes off, so one on the same limb again goes on where
   it was: off and on again does not give the limb its time back. Two zones of one limb tied,
   each with a block: the block of the first tied counts.
3. **The line.** The limb keeps a share of what its wounds leave it: 1 until the count reaches
   `suffers_after_s`, then a straight line down to 0 at `lost_after_s`. What a round cost it
   and what a splint gives it are **kept apart** from that share: the function the simulation
   uses (walking, aiming, standing) is the one times the other. So a splint on a starved limb
   raises what the wounds left and no more, a tourniquet taken off gives the limb all of what
   its wounds leave it back at once, and a round into a starved limb costs it its share of
   what was left.
4. **Lost for good.** At `lost_after_s` the limb is lost: it works at 0 from then on, whatever
   comes off or goes on, and a lost leg carries no weight: from that tick the body is on the
   ground, as a broken leg puts it, and asked to stand it stays there. Nothing splints a lost
   limb: refused, naming the zone, the limb and the time it was without blood. Said once, with
   `limb_lost`.
5. **The state.** `sim.state` lists, per character, `ischaemia:
   [{limb, zone, without_blood_s, function, lost}]`, one per limb that was ever without blood
   under a tourniquet, in `arm_left, arm_right, leg_left, leg_right` order: the limb; the
   first zone of it with a block; how long it has been, to the end of the last tick; the share
   of its function the ischaemia leaves it (0 once it is lost); and whether it is lost. Under
   `limbs`, `lost` names the limbs lost (while any); the four functions there are what the
   simulation uses, wounds and ischaemia together. Both only while there is any, so every
   other report reads as it did. A character down and alive goes on starving while it lies
   there.
6. **The event.** `limb_lost`: `{tick, event: "limb_lost", target, limb, zone,
   without_blood_s}` when a limb is lost: `target` the character (`$target`), `limb` as its
   zone names it (`leg_right`), `zone` the zone the tourniquet that starved it is on,
   `without_blood_s` how long it had been. It has no `who`. A trigger waits for it with
   `{"event": "limb_lost", "target"?}`.
7. **The arithmetic** of the tests (`gamecraft-sim/tests/it/ischaemia.rs`). A block of 60 s and
   180 s (3600 and 10800 ticks), a tourniquet that takes no time, on from the start of tick 1:
   by the end of tick t the limb was t ticks without blood. 1.0 at 3600, `1 - 1/7200` at 3601,
   0.5 at 7200, 0.25 at 9000, `1/7200` at 10799, lost at 10800. Taken off at 7200: the whole
   of what its wounds leave it in 7201, the count kept at 7200; on again at 9001:
   `1 - 3601/7200`, 0.25 at 10800, lost at 12600, not at 19800. With a femur broken in tick 11
   (the leg at 0) and a splint of the whole done at the start of 7211: 0 at 7210 (nothing of
   nothing), 0.5 at 7211 (the splint's 1 times the line's 0.5), 1.0 once the tourniquet is
   off, the bone still broken. A block of 2 s and 6 s: lost at 360, the body on the ground
   from that tick, the splint refused. Without a block, 21000 ticks under a tourniquet cost
   the leg nothing.
8. **The same inputs give the same events and hashes**; a world where no limb ever starves
   writes nothing new and hashes as it did (*Determinism, hash and cost*).

### Reperfusion

Built 2026-12-11 (roadmap M5; in *Open* until then as "taking a tourniquet off after hours
can kill by reperfusion (hyperkalaemia, acute kidney injury; the same review), which costs
nothing here"). Blood that comes back to a limb that was
long without it washes out what the limb built up without oxygen (potassium, acid,
myoglobin), and a casualty can drop or die at the moment a tourniquet comes off. The engine
has the rule and a pack has the numbers, as for the ischaemia itself; **the literature gives
no dose**: no measured function of a casualty's health against the time its limb was without
blood (*As built: reperfusion*, the sources), only bands of time and the outcomes of
casualties who were treated. So the block is a shape with a pack's numbers, not a fit.

1. **The data.** An optional `reperfusion` block inside the `ischaemia` block of a limb's
   zone: `{above_s, worst_at_s, takes}`. `above_s`: how long the limb is without blood before
   a release costs the body anything. `worst_at_s`: from when it costs all it can, at least
   `above_s`. Both seconds above 0 and at most a day, whole ticks, rounded up. `takes`: the
   share of the body's `max` health a release takes from `worst_at_s` on, above 0 and at most
   1. Written only when given. Refused, naming the field
   (`zones[i].ischaemia.reperfusion.<field>`): a number that is not finite or out of its
   range, a `worst_at_s` under `above_s`, a field the block does not have. `component.list`
   documents it. Left out, as in every world before it, a release costs nothing.
2. **The load.** Per limb the simulation counts the whole ticks it has been without blood
   **since the blood last came back to it**, while the block that starves the limb (the one
   of the first tied zone, *Ischaemia* 2) has a `reperfusion`: the limb's *load*. It is apart
   from the limb's own count, which adds up over the tourniquets and is kept (*Ischaemia* 2):
   the load starts over at every release, so a tourniquet put back for a moment and taken off
   again costs nothing more. The load of a lost limb goes on growing: the body pays for a
   limb that is lost already. A limb the blood comes back to in any other way (its zone's
   block leaves the running world while it is tied) is unloaded.
3. **The release.** When a tourniquet comes off (`remove: true`, the application done) and
   **no other** tourniquet on a zone of the same limb with an `ischaemia` block is left, the
   blood is back and the body loses at once what the zone's block makes of the load:
   **nothing up to `above_s`, a straight line up to `takes` of the `max` health at
   `worst_at_s`, and no more after** (`gamecraft_sim::release_damage`). Health points off
   `health.current`, never below 0. A tourniquet off while another still starves the limb is
   no release: nothing is paid and the load stays. The price is that of the zone whose
   tourniquet came off last.
4. **Down and die.** A character up that loses its last health to a release goes down as one
   that bled out does: a `down` event with `delayed: true` and `cause: "reperfusion"`, `who`
   the character itself, `zone` the zone of the tourniquet; down and alive where its `health`
   has the `incapacitation` block on, dead at once without it. A character down and alive is
   judged as a hit on it is: a release above its `die_above_damage` finishes it (`died`, `who`
   itself, `cause: "reperfusion"`, `zone` the tourniquet's), a lighter one loses it nothing
   more (its health is 0 and stays 0). What was still being applied to a character the
   release brought down is dropped in that tick (`treatment_dropped`), as after any down.
5. **The state.** `sim.state` lists, per character, `reperfusion: [{limb, zone,
   without_blood_s, damage}]`, one per limb that carries a load, in `arm_left, arm_right,
   leg_left, leg_right` order: the limb; the first zone of it with a `reperfusion` block; the
   load, to the end of the last tick; and what a release now would take off the health (0
   until the load passes `above_s`), so an agent can decide whether to take it off. Only
   while any limb carries a load. What a release took is in `health.current` after it.
6. **The event.** `reperfused`: `{tick, event: "reperfused", who, target, limb, zone,
   without_blood_s, damage}`, in the tick the tourniquet came off in, after its `treated`:
   `who` the character that took it off (`$who`; itself for self-aid), `target` the character
   (`$target`), `limb` as its zone names it, `zone` the zone the tourniquet was on,
   `without_blood_s` the load, `damage` what the block made of it, whatever health there was.
   Said only when it took something. A trigger waits for it with `{"event": "reperfused",
   "who"?, "target"?}`.
7. **The arithmetic** of the tests (`gamecraft-sim/tests/it/reperfusion.rs`). A block of
   `above_s` 60 s, `worst_at_s` 120 s and `takes` 0.5, a body of 100, a tourniquet that takes
   no time, on from the start of tick 1 and off after `t` ticks (done at the start of tick
   t + 1): the load is t, and the cost is `0.5 * 100 * min(t - 3600, 3600) / 3600` once t is
   above 3600: 0 at 3600, `1/72` at 3601, 12.5 at 4500, 50 at 7200 and at 10800. On again
   for 600 ticks: the load 600 and nothing to pay, the limb's own count 7800. Two zones of
   one leg tied, the thigh's block first: the thigh's tourniquet off leaves the limb starved
   (nothing paid, the load kept); the shin's off a tick later is the release, by the shin's
   block. With 30 of 100 left and a cost of 50: down in the tick of the release; with the
   `incapacitation` block on: down and alive, finished by a release above `die_above_damage`
   (`1/72` with it left out, not with it at 10, where 50 does). Without the block, 7200 ticks
   tied and the tourniquet off cost the body nothing, and no load is counted.
8. **Left to a pack**: every number; and what the engine does not model at all: kidney
   failure over days, a compartment syndrome, the slow recovery of a limb, a staged release
   (the minute or two a conversion takes) and treating the reperfusion itself. A pack plays a
   conversion as the sequence of commands the engine has (*Treatment and healing*), and buys
   the time back with the `above_s` it trusts.
9. **The same inputs give the same events and hashes**; a world where no limb carries a load
   writes nothing new and hashes as it did (*Determinism, hash and cost*).

### Down, revive and die

Built 2026-12-05 (roadmap M5; in *Open* until then as "what a downed body returns to"). A
character at health 0 was dead for every treatment and for the game: nothing brought it back,
and a medic stood over a body it could not help. In a fight most of the men who go down are
not dead: they are shocked or unconscious, and they die of their wounds in the minutes after
unless somebody stops the bleeding. So a character's `health` may say that it is **down and
alive** instead of dead at once, on a clock; and one treatment more, a revive, stands it up.

1. **The data.** An optional `incapacitation` block on `health`:
   `{enabled, bleed_out_s, revive_health, die_above_damage?}`. `enabled` (default false: with
   it off the block does nothing, and no world without a block plays or hashes otherwise);
   `bleed_out_s` (above 0, at most 3600): how long it has before it dies of its clock;
   `revive_health` (above 0, at most 1): the share of its `max` health it comes back with;
   `die_above_damage` (0 to 1e9, left out: 0): a hit on it while it is down that hurts more
   than this, in health points, finishes it at once. Written only when set, so no world text
   moves. A treatment's `kind` gains `revive`, with `revive_health` (above 0, at most 1; left
   out: the character's own): for the whole body, as a heal (`applies_to` left out). Either
   is refused on the other's fields, naming the field. `component.list` documents both.
2. **Down and alive.** When the health of a character with the block on reaches 0, by a hit, a
   fall, the clock of a wound or of a bleeding, or a command, its `down` event is as it always
   was and it lies where it fell and takes no input: but it is not dead. The simulation keeps
   a **record**: the tick it went down in, who caused it (the shooter, or the character itself)
   and the zone its `down` named; the tick it dies at the start of (the tick it went down in
   plus `bleed_out_s` in whole ticks, rounded up) and, once it died, when and of what. State of
   the simulation, not of the document: the document says the health is 0 (down) and its block
   says it is alive; the tick and the death follow from the play, which the journal replays.
3. **It dies** at the start of the tick its clock names (`cause: "clock"`), or at once when a
   hit on it hurts more than its `die_above_damage` (`cause: "damage"`; a lighter hit only
   moves its limbs, as before, and opens no new wound): a `died` event either way. From its
   death nothing is applied to it, as to a character that died at once, and the refusal of a
   treatment says when and of what it died.
4. **It goes on bleeding**, so that there is something to dress: the record of what it bled
   stays and grows while it is down and alive, and goes when it dies. It takes every treatment
   a standing one takes, within reach as ever. While it is down a heal gives it blood back but
   no health (nothing stands it up but a revive) and is done when the blood is back. **What a
   treatment does to the clock:** a heal, a dressing and a tourniquet that are done on it buy
   it `bleed_out_s` again from the tick they are done in; and when after a dressing or a
   tourniquet nothing of its wounds bleeds any more it is **stabilised**: its clock stops and
   it does not die of it until something bleeds again (a tourniquet taken off, which starts
   the clock anew from that tick). A splint changes nothing to the clock. A treatment on it is
   dropped as `dead` when it dies meanwhile; a character that goes down while a treatment runs
   on it keeps it, where one that went down and died at once is dropped as `down`, as ever.
5. **A revive** is applied by another character within reach for the item's `duration_s`, and
   is interrupted like any application (the progress is lost). Done, the character is up from
   that tick with `revive_health` of its `max` health (the item's, else its block's), its
   record goes, and a `revived` event says how much health it came back with. Its bleeding
   counts again from what it lost: with more lost than its `bleed_down_share` it goes down
   again at the next tick, on a clock of its own, unless the bleeding is stopped or blood is
   given back. Refused, naming `treat.target`: on a character that is up, on one that is dead
   (when and of what it died is said), with a zone (it is for the whole body), and by a
   character that is down, as any treatment.
6. **A command** that takes a character's health to 0 while the world plays starts its clock
   without an event (the character itself its cause); one that gives a character that is down
   its health again, dead or alive, ends it without an event: the document's word is followed.
   A world that begins with a character at 0 and the block on starts its clock at tick 0.
7. **The state.** `sim.state` lists a character that is down and alive with `down_since_tick`,
   `downed_by` and `down_dies_in_s` (how long it has before it dies; `null` while it is
   stabilised), and once it died with `died: {tick, cause}`. One that came back up, by a
   revive or by a command that gave it its health, is listed with `up_since_tick` while it is
   up again and for half a minute after (2026-12-09: for a picture that blends its getting
   up, `animation.md`, *Down and alive, and getting up*; in no hash). `health.down` is true
   for both;
   `gm.overview` lists the same fields of its characters, and the HUD's `health.dead` and
   `health.down_dies_in_s` (`design/hud.md`) tell them apart: the built-in profile says
   "YOU ARE DOWN" with the clock for the one and "YOU ARE DEAD" for the other, and the game
   master's panel "down, bleeds out in N s" (or "down, stabilised") and "dead".
8. **The arithmetic** of the tests (`gamecraft-sim/tests/it/revive.rs`). Down in tick 1 with
   ten seconds: dead at the start of tick 601, `dies_in_s` 10.0 at tick 1. A revive of six
   seconds asked for in tick 1: up at the start of tick 361 with 30 of 100; interrupted in
   tick 182 by walking off and asked for again in 183: done in 543, before the clock. The
   thigh at 200 mL/min from tick 1 and down in tick 2: a dressing done at the start of tick
   302 leaves 20 mL/min and moves the death from 602 to 902; a tourniquet on at once
   stabilises it (no death) and one taken off, done in 2300, runs the clock to 2900. A
   revive after a bleeding downs the body in tick 31,501 (it lost 1750 mL) stands it up in
   31,861 and it goes down again in 31,862, on a clock of its own.
9. **The same inputs give the same events and hashes**; the records are hashed under a mark
   of their own, written only where there is any, so a world without the block hashes as it
   did (*Determinism, hash and cost*). The wasmcheck scenario `revive-downed` pins it.

### Plates wear

Built 2026-12-03 (a realism pack's body-model request: a plate that takes several hits wears,
cracks and can fail). Until then a plate stopped or slowed every round the same way however
often it was hit. A real plate does not. A ceramic tile is destroyed around the hit: the cone
and radial cracks of the strike leave comminuted ceramic that keeps only a small fraction of
the intact strength (the Johnson–Holmquist model of a ceramic gives its failed material a few
per cent of the intact strength), which is why the standard that certifies body armour puts
its fair hits at least 51 mm (2.0 in) apart, centre to centre (NIJ Standard-0101.06, 7.6.2:
a shot closer would strike the damage of the one before). A steel plate loses little locally,
but spreads and bulges under repeated impacts, and a thin plate tears at the rim of an earlier
hole (Qiang and Zhang, *Multiple ballistic impacts of thin metallic plates: numerical
simulation*, Proc. IMechE Part C: J. Mech. Eng. Sci. 2022, doi 10.1177/09544062221080139;
Shen et al., *Multiple ballistic damage of segmented SiC/BN laminated ceramic composite
armor*, Ceramics International 2022, doi 10.1016/j.ceramint.2022.08.192; both read as
abstracts). So a plate keeps what its hits cost it, and a material says in data how it
degrades; the numbers below are tuning, not theirs.

**The data.** A block `wear` on a material of the table (*Materials*), written only when present:

  | Field | Meaning | Range |
  |---|---|---|
  | `radius_m` | The radius of the area one hit damages around where it landed: a later hit within it meets less of the plate, one outside it the whole plate. Ceramic cracks over a tile's width; steel only around the crater. | above 0, at most 0.5 |
  | `loss_m_per_j` | The effective thickness the plate loses per joule a round leaves in it, within that area. | above 0, at most 0.001 |
  | `fails_after_j` | The energy the plate takes in all, over every hit, before it fails and protects no more. Left out: it never fails as a whole. | above 0, at most 1e9 |

Three fields, and why no more. *Where* a hit damages is one length (`radius_m`): a disc
around the hit is what the standards and the ceramic literature describe, and it is all the
walk needs. *How much* is one rate (`loss_m_per_j`): the energy a round leaves in the plate
is what breaks it, and a rate per joule makes a round that is barely stopped take more off
than one that goes through with most of its energy. *When it is over* is one total
(`fails_after_j`): a composite plate fails as a plate, not only where it was hit, once it has
taken enough, and a game wants that said once (`plate_failed`). A fourth field was wanted by
the brief, `spall` of a steel plate (fragments forward of the plate into the zone behind it):
the fragment mechanism breaks a round's base up *in* a body and gives each fragment a depth in
tissue from a point, while spall is material of the plate leaving its back with the round's
energy. It was left for *Open* rather than made a field nothing would read; since 2026-12-09
it is the material's own block, not a field of `wear` (*Spall*), because a plate throws
whether or not it wears.

A starting block for a pack (tuning: the sources give the mechanisms, not these numbers):

| Material | `radius_m` | `loss_m_per_j` | `fails_after_j` | Basis |
|---|---|---|---|---|
| `ceramic` (a rifle plate of ceramic tiles in a composite, 20 mm) | 0.025 | 0.00001 | 6000 | half the 51 mm fair-hit distance: a tile is destroyed around the hit, so a rifle round at 10 m (1670 J) takes 16.7 mm of the 20 mm off there, and the plate fails after about four rounds stopped at fresh spots |
| `steel` (a 6.35 mm plate of mild steel) | 0.004 | 0.0000002 | left out | the crater of a 5.56 in steel is about its own diameter, and a round takes a third of a millimetre off there: steel loses little and does not fail as a whole |

`ceramic_plate` and `sheet_steel` of the starting table in *Materials* declare none, so every
plate of them stops every round as it did, and every hash and file text is unchanged.

**The mechanism.** A plate of a material with `wear` keeps, in the simulation and not in the
document (as a limb's wound): how many rounds it took, the energy they left in it, whether it
failed, and **where** each landed with what it took off there, at most 32 spots (a hit on a
plate that has that many adds what it lost to the nearest). Where a hit landed is said in the
body's own frame: its height along the body's axis as a share of its length, and its distance
from the axis in metres to the body's right and to its front; so the damage follows the plate
whether its wearer stands, crouches or lies down between two hits.

A round that meets the plate lands somewhere: within `radius_m` of the spots of earlier hits
it meets what they left. The share left is `1 - lost / thickness`, with `lost` what was set
everywhere (a game master, below) plus what each spot within `radius_m` took off, never below
0. The walk runs the rule of *Materials* on the chord through the plate times that share, so
the round stops `e / R` metres into *what is left*, or goes through with `E (1 - R s' / e)`
for the shortened path `s'`; the `penetrate` event gives `s'` as its `thickness_m`. What the
round lost in the plate (`E - E'`, or all of `E` when it stopped) is added to what the plate
absorbed, and `loss_m_per_j` of it to the spot it made. A ricochet takes nothing off. When the
absorbed energy reaches `fails_after_j` the plate **fails**: a `plate_failed` event says it
(before the `hit` of a round it stopped, after the `penetrate` of one it let through), and
from then on a round does not meet that plate at all: it goes on to the zone under it at its
own size, or to a plate behind it, until the plate is replaced.

One data example, the test's: a plate of `ceramic` 20 mm over a thorax, an M855 at 10 m
(1670 J, a penetrator of 0.6, 25.5 mm2 of front: 39 J/mm2). The first round is stopped 7.9 mm
in and takes 16.7 mm off where it landed: its `hit` says `plate_wear: 0.84`. The second, at
the same spot, meets the 3.3 mm that are left: they cost 16.5 J/mm2, and it goes through with
about 990 J into the thorax, where its 25 cm of tissue run out; the plate has nothing left
there (`wear: 1`). A third, 4 cm beside the first, meets the whole 20 mm and is stopped, and
it is the hit by which the plate has taken 3340 J: with `fails_after_j: 2500` it fails by it.
A fourth meets the thorax as if the soldier wore nothing.

**A game master.** `plate.set_wear {entity, zone, plate? = 0, wear}` takes the share `wear` of
the plate's thickness off everywhere and forgets what rounds did to it (a plate set to 0 is
fresh); `plate.replace {entity, zone, plate? = 0}` puts a fresh plate in its place. Both act
between two ticks, are recorded in the journal, touch no document (`sim.stop` with `keep`
writes none of it), and are refused, naming the parameter, for a plate whose material declares
no `wear`. `entity.get` and `sim.state` list a character's plates that took something as
`plates: [{index, zone, material, thickness_m, wear, uniform, hits, absorbed_j, failed, spots:
[{along, right, front, lost_m}]}]`: `wear` is the greatest share of its thickness lost
anywhere, 0 to 1.

**Determinism, hash and cost.** The share left is one projection of the hit into the body's
frame and one distance per earlier spot of that plate, compared with `radius_m`; the record
is written after the passage. No draw. The state hash gains the wear of every plate whose
material declares it, under a mark of its own, written only while any plate took something: a
world without a `wear` block, and one whose plates were never hit, hashes as it did. The
wasmcheck scenario `plate-worn` (a plate worn through at one spot, stopped beside it, failed,
unprotected: *As built*) is bit-identical natively and in Node.

### Spall

Built 2026-12-09 (the brief's fourth plate request, left open by *Plates wear*): behind-armour
debris. A steel plate does it: one that stops a rifle round bulges and petals at the back, and
one that is gone through throws a spray of its own around the hole, into the body the plate
covers. A ceramic tile in a composite with a fabric backing does not: the backing catches what
the strike loosens. So a material says in data whether and how it spalls, and a plate of it
throws fragments off its back face when a round stops in it or goes through it. The numbers
below are tuning, not measurements: the standards limit the debris of a certified plate by
what reaches a witness panel behind the clay, not by a count.

**The data.** A block `spall` on a material of the table (*Materials*), written only when
present, its own block and not a field of `wear`:

  | Field | Meaning | Range |
  |---|---|---|
  | `fragments` | How many fragments the plate throws | 1 to 16 |
  | `mass_kg` | The mass of one fragment | above 0, at most 1 |
  | `speed_mps` | The speed of a fragment where it leaves the back of the plate | above 0, at most 2000 |
  | `cone_deg` | The half-angle of the cone the fragments leave in, about the round's direction (90: a hemisphere forward of the plate) | above 0, at most 90 |
  | `depth_m` | How far a fragment goes through tissue | above 0, at most 5 |

**The mechanism.** A round stops in a plate or goes through it, and so leaves energy in it. If
the plate's material declares `spall`, `fragments` pieces leave the back of the plate at the
point where the round's way meets it, each with the mass and the speed of the block, so the
energy `1/2 m v^2`; **never more in all than the round left in the plate**: where the block
says more than the round spent there, the pieces share what it spent (a round that barely
slowed, through a thin plate, takes little material with it, and `speed_mps` on the event is
under the block's). Each piece is turned by its own draw in the cone, about the round's
direction, and is walked from the back of the plate through the zones of the body for
`depth_m` of tissue **as a fragment of a round that broke up is** (*Bodies*): the zone behind
the plate takes its share, and so does whatever lies further along its way, by every rule of a
zone (a limb's function, a wound's clock, bleeding, a bone), and it meets no plate. The wound
is the round's: what the fragments left is added to the damage of the same round's hit, by the
launcher's `damage_per_joule`, so the body loses it and the state hash moves through that.
Nothing is kept of it.

**A game master.** `material.set` with a `spall` block (or `null`) makes a plate spall from
the next round on, or stop throwing, while the world plays (*As built: the table while the
world plays*).

**Determinism, hash and cost.** One stream of its own (`LABEL_SPALL`), forked by the round's
id and its turns and then per fragment: the same function class as a break-up, an arc sine and
a tangent per fragment. At most 16 fragments a round, each meeting at most 16 zones. No state
of its own: a world without a `spall` block hashes as it did, and the spall is in the hash
only through the health, the limbs, the clocks and the bleeding it caused.

A starting block for a pack (tuning: a count, a mass and a speed that the tests can see, a
fortieth of what a stopped rifle round leaves in a body):

| Material | `fragments` | `mass_kg` | `speed_mps` | `cone_deg` | `depth_m` |
|---|---|---|---|---|---|
| a steel plate that spalls (a face-hardened plate without a catching backing) | 8 | 0.0005 | 150 | 20 | 0.05 |

### Events

- `hit` gains `zone` (the zone it stopped in) and `plate` (the material of the plate it stopped
  in); both left out for everything else. Since 2026-12-03 it gains `plate_wear` (how worn
  that plate is after this hit, 0 to 1) and `plate_failed` (whether it failed by this hit or an
  earlier one) when it stopped in a plate whose material declares `wear`; both left out
  otherwise, so every other `hit` is the JSON it was (*Plates wear*).
- `plate_failed` (2026-12-03): `{tick, event: "plate_failed", projectile, shooter (the
  shooter), target (the character), zone, plate (its material), absorbed_j (all the plate took
  in its life), fails_after_j}` when a hit made a plate take the last of the energy its
  material names (*Plates wear*): before the `hit` of a round it stopped, after the
  `penetrate` of one it let through. Said once a plate, until a game master replaces it.
  Since 2026-12-09 a trigger waits for it with `{"event": "plate_failed", "who"?, "target"?}`
  (`$who` the shooter of the round that made it fail, `$target` the character).
- `penetrate` gains `zone`: the zone of a body it went through (then `material` is left out: a
  body is not a material) or the zone a plate it went through covers.
- `down` gains `zone`: the zone of the hit that downed the character; and `delayed: true`
  when a clock ran out (left out for every other down); and `cause: "bleed"` when the
  character bled out (left out for every other down, so their JSON is as it was), its `zone`
  then the zone that bled most and `who` the shooter of that zone's first wound; and (since
  2026-12-11) `cause: "reperfusion"` when the blood coming back to a limb used up its health
  (*Reperfusion*), `delayed: true`, `who` the character itself and `zone` the zone of the
  tourniquet that came off.
- `wounded`: `{tick, event: "wounded", who (the shooter), target, zone, down_at_tick}` when a
  hit starts a clock: `zone` is the zone of this hit, `down_at_tick` the tick the character
  will go down in, the earliest of its clocks. One per hit that starts one, also when an earlier
  hit had started a longer one. A trigger waits for it with `{"event": "wounded", "who"?,
  "target"?}`.
- `bleeding` (2026-12-01): `{tick, event: "bleeding", who (the shooter), target, zone,
  ml_per_min, down_at_tick}` when a hit opens a bleeding wound (*Bleeding*): `zone` the zone
  of the wound, `ml_per_min` its rate (the zone's `bleed_ml_per_min`), `down_at_tick` when the
  character will go down, the earliest of its clocks, a zone's or the bleeding's. One per wound
  the hit opened. Not for a wound in a zone that has a tourniquet on: it opens none.
  A trigger waits for it with `{"event": "bleeding", "who"?, "target"?}`.
- `treating` (2026-12-01): `{tick, event: "treating", who (the treater), target, zone, kind,
  done_at_tick}` when a character starts applying a treatment (*Bleeding*): the treater is
  `who`, the character treated `target` (itself for self-aid), `done_at_tick` the tick the
  application is done at the start of. Said at once, between the ticks, with the tick that
  just ended. `treated`: `{tick, event: "treated", who (the treater), target, zone, kind,
  down_at_tick | null}` when it is done (a tourniquet is on): `down_at_tick` is the tick the
  character will still go down at, the earliest of its clocks (a zone's or its remaining
  bleeding), `null` when nothing will down it later any more. A trigger waits for it with
  `{"event": "treated", "who"?, "target"?}`. `treatment_dropped`: `{tick, event:
  "treatment_dropped", who (the treater), target, zone, kind, reason}` with `reason` `down`
  (the treater or the target went down), `removed` (one of them left) or `replaced` (the
  treater started another treatment): nothing was applied. Since 2026-12-05 (*Treatment and
  healing*) `kind` is any treatment's, `remove: true` stands in the three when a tourniquet
  is being taken off, was taken off or was not, and `treatment_interrupted` is `{tick, event:
  "treatment_interrupted", who (the treater), target, zone, kind, remove?, reason}` with
  `reason` `moved`, `fired`, `hit` or `reach`: the application ended before it was done and
  nothing was applied. Since 2026-12-05 (*Down, revive and die*) `reason` is `dead` too: the
  character treated died while it was down and alive.
- `died` (2026-12-05): `{tick, event: "died", who, target, zone?, cause}` when a character
  that was down and alive died (*Down, revive and die*): `who` the character that downed it
  (the shooter of the round, or itself for a fall, a clock of its own or a command), or the
  shooter of the round that finished it; `zone` the zone its `down` named, or the one the
  finishing round was in; `cause` `clock` (its `bleed_out_s` ran out), `damage` (a hit above
  its `die_above_damage`) or (since 2026-12-11) `reperfusion` (a release of a limb above its
  `die_above_damage`: `who` is the character itself and `zone` the tourniquet's;
  *Reperfusion*). A character that died at once has no `died`: its `down` is
  its death, as ever. `revived`: `{tick, event: "revived", who (the treater), target, health}`
  when a revive stands one up, `health` what it came back with. A trigger waits for either
  with `{"event": "died", "who"?, "target"?}` or `{"event": "revived", "who"?, "target"?}`.
- `fracture`: `{target, limb, zone, point}`, when a round broke the bone of `target`'s `limb`
  in the zone `zone` of its body, at `point` (where it met the bone, world metres). It comes
  before the round's final `hit`, with the other events of the body, and before the
  `penetrate` of the zone it left. It has no `who`: the shooter is the `hit`'s.
- `limb_lost` (2026-12-11): `{tick, event: "limb_lost", target, limb, zone,
  without_blood_s}` when a limb of `target` is lost for good, having been that long without
  blood under a tourniquet on `zone` (*Ischaemia*). It has no `who`. Said once a limb. A
  trigger waits for it with `{"event": "limb_lost", "target"?}`.
- `reperfused` (2026-12-11): `{tick, event: "reperfused", who, target, limb, zone,
  without_blood_s, damage}` when a tourniquet `who` took off the `zone` of `target` let the
  blood back into its `limb`, which had been `without_blood_s` without blood since the blood
  last came back to it, and that took `damage` of its health at once (*Reperfusion*). Said
  only when it took something: where that used up the health a `down` follows in the same
  tick, or a `died` where it finished a character down and alive. A trigger waits for it with
  `{"event": "reperfused", "who"?, "target"?}`.
- `ricochet` off a plate has the character as `target` and the plate's `material`.
- `fragment` (2026-12-01): a round broke up in a body. `projectile`, `shooter` (`$who`),
  `target` (the character, `$target`), `point` (where it broke), `zone` (the zone it broke
  in), `fragments` (how many), `entry_speed_mps` (its speed at the entry into the body: what
  the chance was drawn for), `speed_mps` (its speed at the break), `zones`: for each
  fragment, in order, the zones of the body it went through (the zone of the break first),
  and `exit_j` (since 2026-12-01): for each fragment, in the same order, the energy, joules,
  it still had where its way ended outside a zone of the body, so did not leave in one (0
  for a fragment whose depth ran out in a zone; a fragment that left a zone with depth to
  spare used to keep that energy to itself).
  One event per break, so the volume stays bounded: at most `fragments` lists of at most 16
  names.
- `spall` (2026-12-09): a plate threw fragments off its back face into the body behind it
  (*Spall*). `projectile`, `shooter` (`$who`), `target` (the character, `$target`), `point`
  (on the back of the plate, where the round's way meets it), `zone` (the zone the plate
  covers), `plate` (its material), `stopped` (the round stopped in the plate; false: it went
  through), `fragments`, `mass_kg`, `speed_mps`, `energy_j` (of one fragment: never more than
  its share of what the round left in the plate), and `zones` and `exit_j` as on a `fragment`
  event. Before the `hit` of a round the plate stopped, after the `penetrate` of one it let
  through. One event a round that met a plate whose material declares `spall`, and none for
  any other plate. A trigger waits for it with `{"event": "spall", "who"?, "target"?}`.

Triggers take them as ever (`$target` is the character). The bodies a round went through lose
their health and limbs before the final `hit` is listed; their `down` events come before it too.

### Determinism, hash and cost

- No new function class: the frame is square roots (through `ray::normalize`), the walk is
  additions and comparisons; the draws are a plate's deflection, a ricochet, (since
  2026-12-01) whether a round breaks up and where its fragments go, and (since 2026-12-09)
  where the spall of a plate goes, from the streams *Materials* uses (their own labels for
  fragmentation and for spall), forked by the round's shooter, its shot number and its `turns`. A round meets at
  most 16 zones and plates in one body, and so does each of its fragments. The cone of the fragments is one arc sine and one tangent per break. A plate's
  band (2026-12-01) is one more comparison, on the hit point's height along the axis; its
  sides are read from the same way made unit. A zone a round is inside already when it leaves
  another (2026-12-01) is found by two comparisons per zone on the same cuts; only its entry's
  normal is one more `ray::normalize`, of the round's way. A plate's shell within a zone's
  chord (2026-12-01) is found by the plate's own cut, made once more on the same ray, and the
  same comparisons as the search past the zone. A zone entered within a stretch (2026-12-01)
  is two short passes over the zones' cuts on the same ray, bounded to the stretch (the
  nearest entry, then of the zones entered there and the one the round is in, the first it
  leaves), by exits and places only. The wear of a plate (2026-12-03) is one projection of
  the hit into the body's frame and one distance per earlier spot of that plate (at most 32),
  and the record is written once the passage is known.
- The state hash gains, each under a mark of its own written only when there is any: the
  function of the limbs below sound, the broken bones (a leg spent to 0 and a leg broken are
  not the same state: the second keeps the body prone), the depth a round in flight has left
  once it has been through tissue, whether a round in flight has broken up (it does not break
  again), the clocks still running (per character: its tick, the zone of the hit, the
  shooter), what every character that bleeds has lost (its rate, its loss, and per zone the
  name, the rate, the loss and the shooter; the cause only where a slot counts a bleeding),
  (2026-12-01) the treatments in progress and the zones a tourniquet is on (the mark
  says what a later wound there does, which a rate of 0 alone would not), (2026-12-05) what
  each dressing stops and on which wounds (per zone, under a mark written only where any
  is), the zones a splint is on (likewise) and, of an application in progress, its six
  fields where it is not a plain tourniquet (a world that only ties those hashes as it did),
  (2026-12-05) the characters down and alive (per character: the tick it went down in, who,
  its zone, its clock or that it is stabilised, and its death), under a mark written only
  where there is any, and (2026-12-03)
  the wear of every plate whose material declares it (per plate: the share set everywhere, the
  hits, the energy, whether it failed, and per spot where it landed and what it took off
  there), and (2026-12-11) the whole ticks each limb was without blood under a tourniquet and
  the limbs lost to that (per character: four counts, four flags), under a mark written only
  where any limb remembers: a count that cost nothing yet is state all the same, and what it
  cost is in the limbs' function; and (2026-12-11) the load of every limb that carries one
  (per character: four counts), under a mark written only while any does: what a release
  cost is in the health, which the hash writes as ever. The
  zone, plate, fragmentation, bone and ischaemia data is document data (in the text of the
  world). So
  every world that sets no clock, declares no bone, sets no rate, fires no round that breaks
  up, ties no tourniquet and starves no limb hashes as it did. The loss changes every tick while a character bleeds, so the hash moves
  every tick then, as positions do.
- The walk runs only for a round that enters the capsule of a character with hit zones: nothing
  is done per tick. The wasmcheck scenario `hit-zones` (a round through one soldier's leg into
  the next, through a helmet into a head, one a plate stops, one into the head of a soldier lying
  down, one from the side through an arm, the abdomen under it and the other arm (since
  2026-12-01: the hand-over between zones that overlap), a wounded arm shooting wide) is
  bit-identical natively and in Node.

### What a pack declares

- `{"type": "hit_zones"}` on every soldier (the defaults), or with the zones it wants changed:
  a helmet that covers more of the head (`head` from 0.84), a beast with other parts.
- `plates` on each soldier by role: a rifleman `thorax` front and back of `ceramic_plate`
  20 mm and a combat helmet, two plates on `head` of `sheet_steel` 2 mm (the bands below); a
  heavy one side plates too (`facing: ["left", "right"]` on `thorax`); nobody else.
- `tissue_depth_m` on each launcher beside `diameter_mm` and `penetrator`: M855 0.25, M43 0.60,
  M80 0.65. A launcher without it fires rounds that stop in the first zone.
- `treatment` on the items a medic carries (*Treatment and healing*): a tourniquet
  (`applies_to: ["limb"]`), a dressing for limbs and junctions (`stop_share` 0.9 or so, the
  haemostatic kind nearer 1), a splint (`function_share` 0.5), a medkit (`health_per_s`,
  `blood_ml_per_s`, `up_to`); and `junctional: true` on the zones that are a junction (the
  defaults' `pelvis` stands in for the groin until a pack splits it).
- `ischaemia` on the zones of the limbs (*Ischaemia*): `suffers_after_s` 3600 to 7200 and
  `lost_after_s` 10800 to 21600 (one to two hours before the limb loses function, three to
  six before it is lost); `{"suffers_after_s": 7200, "lost_after_s": 10800}` is the
  "about two hours, then the limb is lost" of the old open item. Why these bands: under 2 h
  of warm ischaemia is low risk, 2 to 6 h intermediate and over 6 h a high risk of a limb
  that will not survive and of systemic complications, with muscle necrosis described from
  the third hour (Lammers et al., *Prolonged tourniquet use in extremity trauma: what you
  need to know*, J Trauma Acute Care Surg 2026;101(5):711–722, doi:10.1097/TA.0000000000005108),
  and nerve palsy is the most prevalent complication of prolonged use (Xacur-Trabulce et
  al., *Tourniquet-related complications in extremity injuries: a scoping review of the
  literature*, World J Emerg Surg 2025, doi:10.1186/s13017-025-00625-3). The defaults declare
  none: a world that does not ask for it plays as it did. No example pack sets it yet.
- `reperfusion` inside those `ischaemia` blocks (*Reperfusion*) where a pack wants a release
  after hours to cost the body. A shape to choose, since no measured dose exists. What the
  sources fix: nothing under two hours (so `above_s` 7200 or thereabouts, the floor of a
  field manual's bands), the worst from six hours on; and of 74 casualties tied four hours or
  more 6.7 % died of it and 70.8 % needed dialysis (Lukiianchuk et al., *As built:
  reperfusion*), so `takes` is a share well under 1, of a body's health, not a certainty.
  Between those every number is a pack's guess, to be played with. The defaults declare
  none: a release costs nothing, as in every world before it.
- `spall` on the materials of the plates that throw fragments off their back (a steel plate
  without a catching backing), and on no other (*Spall*): `ceramic_plate` and `sheet_steel`
  of the starting table declare none.
- `fragmentation` on the launchers whose round breaks up in a body, and on no other. The
  recommended blocks (the speeds and the 12 cm are the literature's, the rest is tuning):

  | round | `reliable_above_mps` | `none_below_mps` | `after_depth_m` | `fragments` | `point_share` | `spread_m` | `fragment_depth_m` |
  |---|---|---|---|---|---|---|---|
  | 5.56 M193 | 823 | 762 | 0.12 | 4 | 0.6 | 0.07 | 0.08 |
  | 5.56 M855 | 823 | 762 | 0.12 (a later yaw, 13 to 20 cm, is claimed and disputed) | 4 | 0.6 | 0.07 | 0.08 |
  | 5.45 7N6 | 950 | 800 | 0.12 | 2 | 0.75 | 0.05 | 0.06 |
  | 7.62x39 M43, 7.62x51 M80, 9 mm FMJ | no block | | | | | |

  Why these: in gelatin the M193 flies point-forward for about 12 cm, yaws to 90 degrees,
  flattens and breaks at the cannelure; its base fragments spread to some 7 cm radially and
  the point keeps about 60 % of the mass (Fackler, *Patterns of military rifle bullets*;
  *Wound ballistics: a review of common misconceptions*, JAMA 1988). The usual figures,
  reliable above 2,700 ft/s (823 m/s) and unreliable below 2,500 ft/s (762 m/s), are a rule of
  thumb quoted by gel-test series, not a measured limit: Fackler's distance series has the
  M193 break into two large fragments from 100 m on and stop breaking beyond 200 m. The M855
  gives a "very similar"
  profile in Fackler's comparison; a later gel series puts its yaw onset at 13 to 20 cm
  because of the steel tip, which Fackler disputes. The 5.45 7N6 is the weaker fragmenter:
  in one X-ray series the M193 fragmented in 57 % of extremity hits against 18 % for the 7N6
  (Fackler's AK-74 study, as the 5.45x39mm literature summarises it); the block above is a
  starting point, not a measurement: it lets the 7N6 break only near its muzzle speed (a
  chance of at most one half, within about 100 m) and into two pieces. The 7.62 M43 and M80
  yaw but stay intact, and a 9 mm FMJ does not fragment: no block.

### Recommended bands (2026-12-01)

On the default zones of a 1.8 m body (the shares hold for any height; the heights here are to
see where a rim lies). The armour-and-wounds part of the ballistics research, 1.5 and 1.6,
is the source of what a helmet and a plate cover.

- **A combat helmet (PASGT, LWH, ACH, 6B47): two plates on `head`.** The default `head` is
  the band 0.86 to 1.00: 1.548 to 1.80 m on a 1.8 m body, a capsule 24 cm wide whose axis is
  1.2 cm long, its surface from the chin (1.548 m) to the crown (1.80 m). On that body the
  brow is at about 1.70 m, the eyes at 1.66 to 1.68 m, the openings of the ears at 1.66 m and
  their lobes at 1.62 m. A real helmet's front rim sits at the brow and it reaches lower at
  the sides and the back, and one band cannot do both: `all` from 0.45 puts the rim at the
  eyes, `all` from 0.6 leaves the ears and the occiput open under the brow line. So:
  **the front plate, `facing: "front"`, `from` 0.6, `to` left out** (its rim at 1.699 m, the
  brow: from the eyes down the face is open, and the temples belong to the sides); **the
  sides and the back, `facing: ["back", "left", "right"]`, `from` 0.45** (their rim at
  1.661 m, the openings of the ears and the occiput: the lobes of the ears and the nape are
  open). A point of the head is on the side its surface faces most, so at the height of the
  eyes the face is open and a round to the temple, 10 cm beside the axis, meets a side plate.
  Of the head's silhouette (24 by 25 cm, the capsule's) that covers 43 % from the front, 54 %
  from a side and 56 % from behind: below the research's 55 to 65 % from the front, which
  counts a shell wider than the skull with its covers hanging beside the head's frontal
  silhouette; on this zone a rim at the brow leaves the upper 10 cm of a 25 cm head, 37 %,
  and the temples 6 more. **A high-cut helmet for headsets** (FAST, IHPS): the same front
  plate, the sides from 0.55 (their rim at 1.687 m, over the openings of the ears), the back
  from 0.45: 39 % from the front, 45 % from a side. Since 2026-12-09 a helmet is one plate
  with a band per side: `head`, `facing: "all"`, `from` 0.6, `bands: {"left": {"from":
  0.55}, "right": {"from": 0.55}, "back": {"from": 0.45}}`, which covers what the two or
  three plates covered and keeps one record of wear.
- **A visor under the helmet's rim: `head`, `facing: "front"`, `from` 0.2, `to` 0.6**: 1.598
  to 1.699 m, the eyes and the nose, with the mouth and the chin still open; with the helmet
  above it that is three plates over one zone, and the zone shrinks by the thickest.
- **Front and back plates: `thorax`, `facing: "front"` and `"back"`, `from` and `to` left out,
  unless worn low.** The default `thorax` is 0.70 to 0.86: 1.26 to 1.548 m, a band of 28.8 cm,
  a capsule 37.8 cm wide: the band is shorter than its width, so it is a sphere of 37.8 cm
  centred 1.404 m, its surface from 1.215 to 1.593 m. A medium SAPI is 24.1 cm wide and 31.8 cm
  tall (S 22.2 by 29.8, L 26.0 by 33.7): taller than the band, so centred on the zone it
  covers the whole band, and nothing is gained by a `to`. Worn where an IOTV carries it, its
  top two fingers' breadth under the sternal notch (about 1.45 m), it covers the thorax from
  1.26 m up to there and the upper 10 cm of the zone, the front of the clavicles, stays open:
  `to` 0.66. Its lower 13 cm (1.13 to 1.26 m) lie over the `abdomen` (0.58 to 0.70: 1.044 to
  1.26 m), which it does not cover, a plate belonging to one zone: to armour that too, a
  second plate on `abdomen` with `to` 0.40.
- **Side plates: `thorax`, `facing: ["left", "right"]`**, 15 by 20 cm (ESBI), over the whole
  band: left out. A side is the quadrant of the zone's surface that faces it (45 degrees
  either way from its axis), so on the 38 cm sphere a side plate covers the middle 27 cm of
  the flank's depth and a front plate the middle 27 cm of the chest's width. Since
  2026-12-09 a plate says its own: `width_m` 0.241 on the front and back plates (a medium
  SAPI; S 0.222, L 0.260) and 0.15 on the side plates (an ESBI) leave the flanks and the
  axillae open, as they are in reality.
- **Bones**, for a realistic pack: `bone_radius` 0.25 and `fracture_above_j` 50 on the thigh
  (`leg_left`, `leg_right`) and the upper-arm (`arm_left`, `arm_right`) zones, each row
  repeating its default. The share is anatomy (a femur 2.5 to 3 cm across in a thigh of about
  15 cm; a humerus likewise in an upper arm), and 50 J is a floor that lets any rifle round
  that reaches the bone break it. **No per-bone threshold is published** (the outcome depends
  on where along the bone the hit lands, on the bone and on the round's attitude), so the
  number is tuning: a pack that wants pistol rounds to leave a bone whole, as they mostly do
  (a 9 mm at 50 m reaches a thigh's bone with about 400 J, a 5.56 at 100 m with about 850 J,
  at 300 m with about 500 J), sets `fracture_above_j` near 400. The tibia and the forearm are
  not zones of the default body; a pack that splits a leg into thigh and shin gives the shin
  its own row and a higher threshold.
- `down_after_s` on the zones where a wound takes its victim out after seconds rather than at
  once, when the pack wants that realism. The defaults leave it out on purpose, so no world
  moves; the ballistics research's *armour and wounds*, Part 2.2, is behind these values, for a
  pack to choose from. A zone of the component replaces a default of the same name as a whole,
  so the pack repeats the default's row and adds the clock:

  ```json
  {"type": "hit_zones", "zones": [
    {"name": "thorax", "from": 0.70, "to": 0.86, "radius": 0.63, "down_above_j": 2500,
     "down_after_s": 12, "down_after_above_j": 300},
    {"name": "abdomen", "from": 0.58, "to": 0.70, "radius": 0.57, "damage": 0.9,
     "down_after_s": 600, "down_after_above_j": 400}]}
  ```

  A `wounded` event of that body: `{"tick": 1, "event": "wounded", "who": 3, "target": 7,
  "zone": "thorax", "down_at_tick": 721}`; the `down` it announces: `{"tick": 721, "event":
  "down", "who": 3, "target": 7, "zone": "thorax", "delayed": true}`.

  | zone | `down_after_s` | what the research says |
  |---|---|---|
  | `thorax`, central (heart, aorta, vena cava) | 10 to 15 | a man keeps 10 to 15 s of voluntary action after his heart is destroyed; death in minutes |
  | `thorax`, the lung around the hilum | 60 to 300, or none | minutes to tens of minutes; most penetrating chest wounds need no surgery |
  | `abdomen` (liver, spleen, mesentery) | 300 to 3600, or leave it to a later bleed-out | tens of minutes to hours |
  | `head` | none: `down_above_j` 80 J downs at once | a brainstem or high-cord hit is instant; a cortical hit can leave seconds of action, which a second zone from 0.86 to 0.93 would carry |

  The engine's thorax is one zone, so a pack that wants the heart's 10 seconds without the
  lung's minutes adds a zone (`heart`, a small one centred on the band) with the short clock
  and leaves `thorax` at none; the round meets the first zone along its way, as with an arm
  before the thorax. The sources: Wakeman, *Handgun wounding* (the 10 to 15 s of brain
  oxygen); *Factors affecting mortality after penetrating cardiac injuries*, Am J Surg 2017;
  *Evaluation of penetrating abdominal trauma* (SGO-IASGO); the US Marine Corps' *Tactical
  Combat Casualty Care* student handout (thoracic trauma); *Emergency War Surgery*, chapter 1.
- `bleed_ml_per_min` on the zones a wound makes bleed, with `bleed_down_share` 0.35 and
  `blood_volume_ml` 5000 on the `health` of every soldier (the defaults; a pack sets them to
  be explicit, or to make a beast of another size bleed by its own volume). The defaults leave
  the rate out on purpose, so no world moves. Each row repeats its default and adds the rate:

  ```json
  [{"type": "hit_zones", "zones": [
    {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.40, "offset": 0.35, "damage": 0.6,
     "limb": "leg_right", "bleed_ml_per_min": 200, "bleed_above_j": 150},
    {"name": "abdomen", "from": 0.58, "to": 0.70, "radius": 0.57, "damage": 0.9,
     "bleed_ml_per_min": 250, "bleed_above_j": 400}]},
   {"type": "health", "max": 100, "current": 100, "armor": 0, "blood_volume_ml": 5000,
    "bleed_down_share": 0.35}]
  ```

  | zone | `bleed_ml_per_min` | what the research says |
  |---|---|---|
  | `leg_left`, `leg_right` (the thigh and groin: femoral, junctional) | 100 to 300 | a femoral artery wound is exsanguination in minutes; survival depends on control before shock, not on the wound: a tourniquet before shock 90 %, after it 18 % (Kragh, *Battle casualty survival with emergency tourniquet use*) |
  | `abdomen` (liver, spleen, mesentery) | 200 and more | haemorrhage, tens of minutes to hours (*Evaluation of penetrating abdominal trauma*, SGO-IASGO); two thirds of the preventable bleeding deaths are truncal, where no tourniquet reaches (Eastridge, *Death on the battlefield*, 2012) |
  | `thorax` | 150 to 300 | haemothorax, minutes to tens of minutes; with a `down_after_s` clock on the same zone it is usually the clock that wins (Wakeman, *Handgun wounding*) |
  | `arm_left`, `arm_right` (brachial) | 50 to 150 | a brachial artery wound bleeds like a femoral one, but a tourniquet reaches it (Kragh) |
  | muscle only (a shin, a calf, a shoulder: a pack's own zones) | 0, or no rate | loss of function, not of life (Fackler, *Wound ballistics: a review of common misconceptions*) |

  A threshold (`bleed_above_j`) keeps a graze from opening a wound a zone's rate describes:
  a limb's zone takes a through-and-through of the muscle as well as one of the
  vessel, and a pack says in joules where a hole counts (150 J on a thigh lets any rifle
  round through it bleed and a slow pistol round not). Down at 0.35 of 5000 mL, 1750 mL, is
  in the research's band of 30 to 40 % of the blood volume lost, 1500 to 2000 mL (Eastridge;
  Kragh): a man who has lost that much cannot fight on.

  A `bleeding` event of that body: `{"tick": 1, "event": "bleeding", "who": 3, "target": 7,
  "zone": "leg_right", "ml_per_min": 200.0, "down_at_tick": 31501}`; the `down` it announces:
  `{"tick": 31501, "event": "down", "who": 3, "target": 7, "zone": "leg_right", "delayed":
  true, "cause": "bleed"}`. `sim.state` for character 7 between the two: `"blood_lost_ml": 200.055,
  "bleed_ml_per_min": 200.0` beside `"down_at_tick": 31501`; all three gone once it is down.

## Open

- ~~Commands to add, change and remove a material of the table while playing~~ (done
  2026-12-07: `material.set` and `material.remove`, *As built: the table while the world plays*).
  A pack's `world.json` still brings the table, merged by name across packs.
- ~~Characters in a cell list for projectiles: the one walk per substep that remains (M5 step
  4)~~: done 2026-11-29 (*As built*, *Who a substep tests*); closed for good 2026-12-09, when
  a body that a round dropped while the tick's rounds fly was found to lie outside the list
  (*As built: the cells cover the whole tick*).
- ~~Spall of a steel plate that a round goes through or stops in (fragments forward of the
  plate into the zone behind it), and a trigger on `plate_failed`~~ (done 2026-12-09: the
  material's own `spall` block, walked by the fragment mechanism from the plate's back, and
  `{"event": "plate_failed"}` as a trigger; *Spall*, *As built: spall, and a trigger on
  `plate_failed`*).
- ~~A plate's width (a SAPI is 24 cm wide on a 38 cm chest: the flanks and the axillae are
  open in reality, covered here) and a band per side (a high-cut helmet covers less at the
  sides than in front)~~ (done 2026-12-09: a plate's `width_m` and `bands`, *Bodies*; *As
  built: a plate's width and a band per side*).
- ~~Marks on characters and rigid bodies: left out of *Impact marks* (a wound is another
  topic; a mark on a body that moves would stay behind in the air). That holds for the scuff of
  a ricochet too (*As built: a scuff where a round glanced off*): none off a plate a character
  wears, none off a rigid body.~~ (done 2026-12-11: a mark is kept in the frame of what it hit,
  a body's or an entity's, and placed where that is now; *As built: marks on characters and
  rigid bodies*. Still open: a projected decal onto a skinned mesh, a VisionCraft feature).
- Animation of aiming and firing (M6).
- Sound of shots (M8): the simulation side is built (2026-11-29, `sound.md`: levels,
  propagation and who hears, without playback).
- A bone is not mended over time: a splint raises a broken limb (*Treatment and healing*,
  2026-12-05; by a press with nothing named too since 2026-12-31), nothing more. The window
  has no key for a treatment: it is a command only.
- ~~A limb under a tourniquet does not suffer (about two hours, then the limb is lost)~~
  (done 2026-12-11: the `ischaemia` block of a limb's zone, the count, the line and the limb
  lost for good, *Ischaemia*; *As built: ischaemia*). What it leaves open: the straight line
  between `suffers_after_s` and `lost_after_s` is an **estimate**, for the literature gives
  bands (under 2 h, 2 to 6 h, over 6 h) and no measured function against time; a lost limb
  is lost with certainty where a limb after hours is sometimes saved; and ~~the limb pays
  only, not the body: taking a tourniquet off after hours can kill by reperfusion
  (hyperkalaemia, acute kidney injury; the same review), which costs nothing here~~ (done
  2026-12-11: the `reperfusion` block of the `ischaemia`, the load of a limb and the price
  of a release at once, *Reperfusion*; *As built: reperfusion*). What that leaves open: **no
  measured dose exists**, so the shape of the block is the engine's choice and every number
  a pack's guess; kidney failure over days, a compartment syndrome and the slow recovery of
  a limb are not modelled. A
  tourniquet conversion is a sequence of commands the engine has: dress under the tourniquet,
  then take it off.
- ~~What a character down and alive looks like (it lies as one that fell; nothing shows that
  it breathes, and getting up after a revive is a change of stance from one tick to the
  next): animation, M6.~~ (done 2026-12-09: `animation.md`, *Down and alive, and getting
  up*, and *As built* below.) Built otherwise: *Down, revive and die* (2026-12-05).
- A launcher or a round card that says which standard projectile its `ballistic_coefficient` is
  a figure of. Most sporting bullets are published with a G1 figure, and no one number turns
  it into a G7 one (the form factor changes with the Mach number). The engine has the G1 table
  (`gamecraft_sim::ballistics::G1`, flown by `advance_by`) and flies every projectile by G7;
  a field that chooses is a decision to take when a pack needs it (2026-12-08, *As checked:
  the drag*).

## As built (2026-11-18)

- Drag is `a = -rho * Cd_G7(M) / (2 * BC) * |v_rel| * v_rel`, with BC in kg/m2 (mass over form
  factor times reference area; a G7 BC in lb/in2 times 703.07 gives kg/m2, and the usual
  figure times 895.2 gives this formula's value with the reference-area constant folded in).
  Against a published reference trajectory (.308, 168 gr, G7 BC 0.223, 2750 ft/s) the time of
  flight is within 0.5 %, the velocity within 1 % and the path within 6 in at 1000 yd.
- The launcher also carries `max_flight_s`, `sound_range_m` (the rule of a world without
  `sound` settings) and, since 2026-11-29, `sound_db` (the level at 1 m in one with them:
  `sound.md`); the behaviour also carries
  `view_range_m`, `fov_deg` and `search_s`.
- Event roles: for `hit` and `down`, `who` is the shooter and `target` the one hit; for
  `heard`, `who` is the listener and `target` the shooter.
- A character's team is its behaviour's `team`, else a `team:<name>` tag; a character without a
  team is never engaged.
- Sight range is `min(view_range * light, 3.912 / (mist + rain extinction))`, with light 0.15 at
  night (sun at or below -12 degrees) and 1 by day (+6 degrees and above), linear between;
  since 2026-11-28 also times what the leaves along the line leave of it, and 1.5 to 2 times
  for a target that moves (*Cover in vegetation*).
- Wind is given at 10 m above the ground and follows a logarithmic profile with a roughness
  length of 0.03 m.
- Every shape stops a shot that is not described for materials, solid or not, as every surface
  stops a round without a `diameter_mm` (since 2026-11-29 a round with one goes through what its
  energy lets it: *Materials*); a shooter cannot hit itself in the first 0.25 s; the shooter's own
  motion is not added to the projectile.
- The ray maths lives in `gamecraft-sim/src/ray.rs`, shared by projectiles, sight and the
  engine's `query.raycast` and `query.line_of_sight`.
- **Who a substep tests.** Characters move every tick, so the static spatial index does not
  hold them. Once per tick that flies a projectile, the simulation lists them by cell
  (`gamecraft_sim::cells`): each character's capsule as its posture puts it that tick, in every
  cell of an 8 m grid over the ground plane that the capsule's footprint touches (grown by a
  centimetre, so rounding at a cell line never leaves a character out). A substep's segment
  visits only the cells its ground projection crosses (a grid walk) and tests the capsules in
  them; a cell also knows the heights its characters reach, so a shot over their heads tests
  none, and each capsule its box, so a round that flies past a squad tests only those whose
  box the box of its substep touches (since 2026-12-31: until then everybody in the cell,
  which with 500 fragments among 100 characters was a quarter of the tick). The hit is the one a walk over every character gave: the candidates come in id order,
  through the same capsule test and the same choice (the nearest, ties to the lowest id).
  Since 2026-12-09 the list also holds the capsule of where a round drops a body in that tick,
  and the substep tests the posture of the moment (*As built: the cells cover the whole tick*).
  `Sim::set_character_lookup` with `Walk` brings the walk back as the reference: the battle
  oracle of `tests/projectile_cells.rs` plays a seeded fight both ways and compares every hit,
  every `down` and the hash of every tick. Before this (2026-11-29) every substep of every
  round walked every character and computed its capsule again: at 200 rounds in flight over
  1000 characters that was 1600 x 1000 capsule tests a tick and 374 ms per tick (release, the
  build server); with the cells it is 0.08 capsules per substep and 2.6 ms per tick
  (`Sim::character_tests` counts them). What still walks the characters once per tick, not per
  substep: hearing (once per shot) and a character with a behaviour looking for an enemy.
- **What a substep's ray is held against besides the ground.** The spatial index gives the
  entities of the cells it crosses whose box it meets, and everything it finds everywhere,
  characters among them. Those have no surface unless they have a shape or a model, yet until
  2026-12-31 every ray of every substep looked at each. Now the list of what is found everywhere
  is made once for the rounds of a tick, without the characters that are only a body and with
  the box of every other (`SpatialIndex::standing_for_rounds`): the same strike, and
  `Sim::round_entity_tests` counts the entities asked. `Walk` asks each again, and the oracle
  compares the two over a crowd that wears shapes among walls.

## As built: the sight (2026-11-29)

- `launcher.sight_height_m` (0 to 1) and `launcher.zero_m` (above 0 and at most 2000) are
  written only when set; `component.list` documents them. A bad value names its field.
- The bore is `gamecraft_sim::combat::muzzle`: the aim point, lowered by the sight height. The
  `heard` event's point and the flash's point (`sim.step`'s `shots`) are the bore's too.
- The elevation is `gamecraft_sim::aim::zero_elevation_deg`: bracketed trial flights, to
  `ZERO_TOLERANCE_M` (2 mm), bounded like `query.aim` by 40 trials and 2,000,000 substeps. A
  short trial with nothing known to cross widens the pitch (doubled and 0.25 degrees); one with
  something known to cross bisects; a trial that crosses above the sight line is corrected by
  the angle it is high. Not solved to the tolerance, the closest crossing stands; none, 0.
- Tests (`crates/gamecraft-sim/tests/zeroing.rs`): the path over the sight line against
  computed values (12 cm high at 100 m, 16 at 150 to 200 m, 0 at 300 m within 2 mm, 41 cm low
  at 400 m, 1.15 m at 500 m; the M43 24, 29 and 75 cm), the bore at the aim point less the sight
  height, the elevation (8.5 and 8.1 minutes of arc; 0 beyond reach and for nonsense), a
  behaviour and a held facing hitting as close as without a zero, the elevation never hashed,
  and a new zero on a running world taking effect at the next shot. The `zeroed-shot` scenario
  of `gamecraft-wasmcheck` hashes the elevation itself, bit for bit, natively and in the
  browser.

## As built: a plate covers a band of its zone (2026-12-01)

- `Plate` gains `from` and `to` (shares of its zone's own band; `facing` one name or a list,
  `PlateSides`); both are written only where they leave the default (0 and 1), so a plate that
  says none of it writes the text it did. Refused, naming the field: `from` or `to` outside
  0 to 1, `to` at most `from`, a list of sides that is empty, that names `all` beside another
  or a side twice.
- In the walk (`gamecraft-sim/src/zones.rs`) a plate's shell is met on a covered side and
  within its band, read from the hit point's height along the body's axis; elsewhere the round
  meets the shrunk zone. The side is the one the surface's way, made unit, points to most,
  with `PLATE_SIDE_EPSILON` 1e-9 at the plane between two: a plate that names one side covers
  that quadrant of the surface where it covered the hemisphere before (the review of the same
  day: a list of two opposite sides would have covered all but the median planes, and a
  helmet's side plates the face). A plate over the whole band skips the band test, and every
  pinned shot meets a plate within 45 degrees of its axis, so the wasmcheck `hit-zones` hash
  and the golden hashes
  are unmoved.
- Tests (`gamecraft-sim/tests/hit_zones.rs`): the recommended two-plate helmet leaves the
  eyes open and covers the temples, the sides and the back; a side is the quadrant the
  surface faces most (side plates stop a round 14 cm beside the axis, not one 5 cm beside it);
  a helmet `all` from 0.45 (the mechanism) is met in the forehead
  and the temple, not in the face nor the nape, where the head's rule downs; the same helmet
  over the whole band covers the face, as before; a plate `[front, left, right]` stops those
  three and not the back; a helmet and a visor on one zone are each met where they lie; the
  same shots give the same hash at every tick. Through commands
  (`gamecraft-engine/tests/hit_zones.rs`): the same helmet on a running world, its band as
  `entity.get` lists it, a list of sides as it was given, and each refusal's field.

## As built: a round that leaves a zone inside another is entered there (2026-12-01)

- In the walk (`gamecraft-sim/src/zones.rs`, `nearest_zone`) a zone that holds the point where
  the round left the zone before is entered at that point before anything ahead of it: the cut
  of the same ray says so as its entry (its normal is the round's way, reversed, as
  `ray::cut_capsule` gives a ray that starts inside), and of the zones that hold the point the
  one whose exit comes first is taken first, ties by the zone's place in the body. A walk that
  crosses no overlap computes what it did, bit for bit: the same cuts, distances and energies;
  only the choice of the next zone gained a case (`decisions.md`, the overlap).
- Tests (`gamecraft-sim/tests/zones_overlap.rs`): the side shot at 1.15 m through the default
  body goes right arm (10.8 cm), abdomen (33.3 cm, from the arm's exit) and left arm (9.9 cm,
  from the abdomen's exit), each `penetrate` entered to the bit where the one before left, the
  three shares of the depth summing to what the round lost, the arms losing what they spent and
  the health being what the three took; with 25 cm of depth the round stops in the abdomen,
  entered at the arm's exit; two overlapping spheres over the legs' band are both paid, in
  order; with three spheres the one the round leaves first comes first, whatever the body's
  order; two spheres with a gap give the energies and the health they gave before, to a
  billionth (pinned); a round that breaks up in the arm has its point stop in the abdomen and
  its fragments go on out of the arm into it; the same shot twice is the same events and hash.
  Before the fix six of the seven were red: the abdomen, or the second sphere, was crossed
  without an event; the test with a gap was green before and after, with the same numbers.
- No wasmcheck scenario shoots through an overlap, so none moved: the native report is
  identical before and after, 21 scenarios and 537 hashes. A scenario that does would prove the
  new branch bit-identical in Node too.

## As built: a plate's shell inside a zone's chord is met (2026-12-01)

- In the walk (`gamecraft-sim/src/zones.rs`, `within`) the stretch a round has ahead in the
  zone it is in (up to the zone's exit, or to where its depth runs out) is searched for the
  first plate's shell the round enters from outside, on a side and in a band the plate covers:
  the plate's own cut, made once more on the same ray, with the comparisons of the search
  past the zone. The stretch ends there, the zone is paid for the piece up to the shell (its
  `penetrate` has the shell's point as `exit`), and the plate is met from there as a plate is
  met from outside (`nearest`): by its material's rule, with what the round has after that
  piece. A round without a depth (it stops in the first zone) and a round out of surfaces do
  not search. Nothing else changed: a plate met from outside is found as it was, and a walk
  that meets no shell in a chord computes what it did.
- Tests (`gamecraft-sim/tests/body_walk.rs`): a steel side plate 6.35 mm and a ceramic one
  20 mm over the abdomen's flanks stop the side shot at 1.15 m that comes out of the right
  arm: the arm is paid for its 9.9 cm (x 0.270 to the abdomen's outline at 0.171; 1670.1 J in,
  1394.5 J at the plate), the plate is met at that point with those 1394.5 J and stops the
  round 6.07 mm (steel) or 6.56 mm (ceramic) in, the body takes the arm's share and the
  plate's blow (health 85.5; 41.0 with no plate met). A ceramic plate over the thorax is met
  inside the abdomen's chord at 1.25 m (the arm's 10.8 cm, then the abdomen from its outline
  to the thorax's shell, 3.2 cm; health 80.6). A shot from 30 degrees off the right that
  passes beside the arm meets the steel plate from outside as it always did, with the same
  numbers to a billionth (pinned: 1670.14 J in, 211.64 J out of the plate, health 94.77).
  Before the fix the three side shots were red: they went through both arms and the trunk
  with no plate event.
- No wasmcheck scenario shoots through an overlap or at a plate under an arm, so none moved:
  the native report is identical before and after (21 scenarios, 537 hashes) and wasm is
  bit-identical to it.

## As built: a zone inside a zone's chord is entered (2026-12-01)

- In the walk (`gamecraft-sim/src/zones.rs`, `within`) the search for a plate's shell inside
  the stretch a round has ahead in a zone also takes the first zone entered strictly within
  that stretch, when the round is in it from there: of the zones entered at that point and
  the zone the round is in, the one it leaves first (`leaves_first`: by the exit, of one exit
  by place in the body), which is the rule of the hand-over of the overlap. The stretch ends
  there, the zone is paid for the piece up to that entry, and the inner zone is looked for
  from that point like anything ahead; where the round leaves the inner zone, the rule of the
  overlap enters it in the outer zone again at that point. So a zone inside another along the
  way is outer, inner, outer, each piece by the depth rule. A zone the round only passes into,
  which it leaves after the one it is in (the abdomen under the arm, the other leg where the
  legs meet), does not end the stretch: it is entered where the round leaves that zone, and
  the pins of the overlap are the same. A zone of the same shape as the one the round is in
  is not within its chord (the same entry) and does not hold its exit, so it is never entered:
  of two of one shape, the first in the body is entered, once.
- `combat::wound_body` names the zone whose rule downed the character in the `down` event
  (the zone of `down_above_j`), and the last zone the round was in only when its health downed
  it. It named the last zone always: the thorax, after a small zone inside it had downed the
  character.
- Tests (`gamecraft-sim/tests/body_walk.rs`): a sphere 6 cm wide at the thorax's centre that
  downs above 1 J downs a round straight in from the front (thorax 15.9 cm, the sphere 6 cm,
  thorax 15.9 cm, each entered to the bit where the one before left; the sphere takes 167 J;
  the `down` names the sphere; before: through the thorax, no `down`); a zone with the
  thorax's own shape that would down at a joule changes no event and no health (green before
  and after); two spheres 12 cm wide on the right leg's axis where the legs meet, listed in
  either order: the right leg's 6 cm, the sphere listed first (12 cm), the right leg's 6 cm,
  then the left leg from where the round leaves the right leg (21 cm), which it had entered
  3 cm before, inside the right leg's chord (before: the two legs, no sphere). The tests of
  the overlap (`zones_overlap.rs`) keep their numbers.

## As built: a fragment's energy is fully accounted (2026-12-01)

- In the fragment walk (`gamecraft-sim/src/zones.rs`, `walk_fragment`) each zone took the
  share of its path of the fragment's *whole depth* out of what the fragment had left, so a
  fragment whose depth ran over two zones deposited `1 - (1 - p1 / D)(1 - p2 / D)` of its
  energy, and a fragment that left its last zone with depth to spare (out of the arm's side,
  into a part of the capsule no zone holds) kept the rest: four fragments crossing an arm
  and an abdomen kept a fifth of theirs (22 J of 112 each); one that leaves the arm sideways
  keeps a third. Now a zone takes the share of its path of the depth the fragment *has left*
  there, the round's rule, and where the depth runs out it leaves all it has. What a
  fragment still has where its way ends outside a zone (out of the capsule, no zone further
  along, or the bound of 16 zones) is the fragment's `exit_j` on the `fragment` event: the
  zones' take and the exit add up to what it started with. The event gains `exit_j` (one
  number per fragment); no other event changed.
- Tests: `gamecraft-sim/tests/zones_overlap.rs`, the break in the arm, now finds every
  fragment's energy in the arm and the abdomen (it pinned the fifth kept). In
  `gamecraft-sim/tests/body_walk.rs` a round that breaks 1 cm into the arm, its fragments 12
  cm deep in a cone 45 degrees wide: for one fragment on its own, and for four, what all the
  zones took (each counting once; read from the health, less the piece before the break and
  the point's, which its own events tell) and what the fragments carried out (`exit_j`) add
  up to what they started with, to a billionth.

## As built: one rule where a round or a fragment starts among zones (2026-12-01)

- `nearest_zone` (`gamecraft-sim/src/zones.rs`) took, at the point where a round was put
  among zones, only zones entered before that point as holding it, and a ray that starts
  inside a shape reports its entry at 0: so where a round started inside the body (after a
  plate turned it, where it broke up) and where a fragment started, the zones it started in
  were met as anything ahead, all at one point, and the first in the body was taken. Now the
  point a round starts at (0) is a point it is put among the zones that hold it, like the
  point where it leaves one: of the zones that hold it, the one it leaves first
  (`leaves_first`). `meet` starts its search inside the body with that point, and
  `walk_fragment` at every step. So a point that goes on from a break, and every fragment,
  take the zones that hold the break by the exit, as the round would have, and a round that
  passed a side plate under an arm is in the arm for the few millimetres it has left there
  before the abdomen.
- Test (`gamecraft-sim/tests/body_walk.rs`): three spheres as the tests of the overlap have
  them (the pelvis 36 cm wide, listed first; the left one 30 cm, listed second; the right one
  30 cm, which ends 12 cm inside the other two). A round that breaks 20 cm into the right
  sphere, where all three hold it: the four fragments (straight on, 20 cm deep) go right
  sphere 10 cm, left sphere 10 cm, where their depth runs out; the point goes right sphere
  10 cm, left sphere 18 cm, pelvis 3 cm, each entered where the one before left, and out of
  the body (health 24.01: the piece before the break, the fragments' all and the point's, to
  a billionth). Before: every fragment and the point took the pelvis alone (31 cm), the first
  in the body.

## As built: a plate wears where it is hit and can fail (2026-12-03)

- `wear` on a material (`gamecraft-world/src/material.rs`): `radius_m`, `loss_m_per_j` and
  the optional `fails_after_j`, validated by the world (as `materials.<name>.wear.<field>`),
  not written when absent, so no file text moves. A plate of a material without it is met as
  before, bit for bit: the wasmcheck scenarios `hit-zones`, `penetration-burst` and
  `zeroed-shot` are pinned at their hashes of before
  (`gamecraft-wasmcheck/tests/scenarios.rs`).
- `gamecraft-sim/src/wear.rs`: `Worn` (a plate's hits, absorbed joules, failure and spots) and
  `WornPlates` (per character, by the plate's place in its component), kept by `Sim` and
  brought in line with the world once per tick and at every take-over (a plate another took
  the place of starts fresh; a record nothing happened to goes). `zones::meet` skips a failed
  plate, scales the chord by the share left where the round lands (`Spot::of`), and writes the
  hit into the record after the passage; the `hit` carries `plate_wear` and `plate_failed`,
  and a `plate_failed` event is pushed next to the round's own event.
- Tests: `gamecraft-sim/tests/it/plate_wear.rs` (closed form: the loss equals the round's, a
  hit outside the radius meets the whole thickness, the second at one spot goes through, a
  plate fails by the energy its material names and protects no more, a material without
  `wear` keeps no record and its JSON is as it was, the same shots give the same hash and the
  wear set between two ticks is hashed), `gamecraft-engine/tests/it/plate_wear.rs` (the
  commands through a session: the examples, `entity.get` and `sim.state`, the ordinal, every
  refusal names its parameter and changes nothing, a journal replays the wear to the same
  hash), and the wasmcheck scenario `plate-worn`.

## As built: spall, and a trigger on `plate_failed` (2026-12-09)

- `spall` on a material (`gamecraft-world/src/material.rs`: `Spall`): `fragments`,
  `mass_kg`, `speed_mps`, `cone_deg` and `depth_m`, all five required and no other field
  taken, validated by the world (as `materials.<name>.spall.<field>`), not written when
  absent, so no file text moves and every pinned hash stays: the wasmcheck scenarios
  `hit-zones`, `penetration-burst`, `zeroed-shot` and `plate-worn` are at their hashes of
  before, natively and in Node. No new maths: the fragments are turned by the cone a
  break-up uses, so there is no wasmcheck scenario of its own.
- `gamecraft-sim/src/zones.rs`: where a round stops in a plate or goes through it
  (`zones::meet`), a plate whose material declares `spall` throws its fragments from the
  back of the plate, each turned by its own draw (`penetrate::LABEL_SPALL`, the round's shooter,
  shot number and turns, the fragment's number) in the cone about the round's way and walked by
  `walk_fragment` from just past the plate's back: the existing fragment path, so the zone
  behind the plate and what lies beyond it along the way take their share by every rule of a
  zone. The energy of one is `1/2 m v^2` of the block or its share of what the round left in
  the plate, whichever is less. A `spall` event (`EventKind::Spall`) says it, before the
  `hit` of a round that stopped, after the `penetrate` of one that went through.
- `When::PlateFailed` and `When::Spall` (`gamecraft-world/src/scenario.rs`,
  `gamecraft-engine/src/triggers.rs`): a trigger waits for `{"event": "plate_failed", "who"?,
  "target"?}` as for any other event. `plate_failed` was said once a plate already
  (*Plates wear*); the trigger fires once with it.
- `material.set` gains `spall` (a block; `null` takes it off; left out, what it was) and
  answers it; `material.list` lists it. Works on a running world: a plate can be made to
  spall, or to stop, between two shots.
- Tests: `gamecraft-sim/tests/it/spall.rs` (closed form: a steel plate that spalls wounds the
  zone behind it when a round stops in it, by eight times 5.625 J on top of the blow; one
  whose material says nothing does not; a round that goes through throws spall from where it
  came out; the spall never carries more than the round left in the plate; the same shots give
  the same hash; a bad block is refused by name), `gamecraft-engine/tests/it/spall.rs` (the
  commands through a session: the block is data, a trigger on `spall` and on `plate_failed`
  fire once, by character or by shooter; the block taken off between two shots; every refusal
  names its parameter; a journal replays the shot to the same hash), and the world's
  (`gamecraft-world/src/tests/`: the block round-trips, each field's range, no unknown
  field; the triggers round-trip).

## As built: a hole and dust where a round hit or went through (2026-12-03)

Where a round hits or goes through something, the picture shows it: a small dark hole on the
surface, sized by the calibre and turned to the surface's normal, and a short puff of dust in
the colour of the material, at the entry and, where the round went through, at the exit. No
hit marker and no UI aid: a mark a player would see in the world. The simulation and the state
hash did not change.

- **Derived from events.** `gamecraft-engine/src/marks.rs`: `MarkRing` takes the `hit` and
  `penetrate` events of every `sim.step` tick (`play_cmds.rs`, `note_marks`) and keeps the last
  `MARKS_MAX` = 256 (oldest dropped: a firefight leaves its latest holes, each one instance).
  A `hit` gives an entry mark; a `penetrate` an entry mark at `point` and an exit mark at
  `exit`, whose normal is the entry's reversed (a layer's far side faces away; the event does
  not carry the exit's own normal, and for a wall or a plate that is exact). The ring lives in
  the play log (`Session::impact_marks`): empty when nothing plays, forgotten by `sim.start`,
  `sim.stop` and a new document; never in the world document (rule 2: a transient effect of
  play), never hashed.
- **Calibre.** The events do not carry it. The engine reads the `diameter_mm` of the round from
  the projectiles in flight before the tick (a round that hits is gone by the time its event
  is out), else after it (one that flew on); a round that hits in the tick it was fired, or a
  launcher that names none, takes `DEFAULT_CALIBRE_MM` = 7.62. Held within 1 to 120 mm.
- **Skipped.** Characters (a `hit` with a `zone`, a `penetrate` with a `zone`, a target that is
  a character) and rigid bodies (they move) were left out until 2026-12-11: a wound is another
  topic, and a mark on a moving thing would stay behind in the air. Since then both are marked,
  in the frame of what was hit (*As built: marks on characters and rigid bodies*); what stays
  skipped is dust on a character. A point that is not finite, a normal with no length, and
  a calibre that is not a number draw nothing (`push` drops the first two; the third is the
  default). A ricochet leaves a scuff since 2026-12-09 (*As built: a scuff where a round
  glanced off*).
- **Ages from the tick.** The host works out `age_s = (tick now - tick of the hit) / 60` from
  the simulation's tick (`ImpactMark::age_s`), never from a clock: the same tick gives the same
  picture. The window (`Game::effects`) and `view.render` (`RenderRequest::marks` and `tick`)
  hand the same marks to `Effects::marks` and draw them from the same code.
- **Drawn** (`gamecraft-render/src/marks.rs`, `renderer.rs`): the hole is a flat disc
  (`unit_cylinder` scaled to `HOLE_THICKNESS_M` = 2 mm), `HOLE_PER_CALIBRE` = 2.5 times the
  round's diameter across (19 mm for a 7.62 mm: a crater a little wider than the bore), 1.6
  times that at an exit (`EXIT_HOLE_SCALE`: the exit tears more), near black. It lies on the
  surface lifted by `decals::lift_m` for the camera's distance (the decals' depth rule; beyond
  `decals::DRAW_M` not drawn), and stays until the ring drops it. The dust is six soft puffs per
  mark (`DUST_PUFFS`: fixed offsets and sizes, so a mark looks the same every time),
  `DUST_LIFE_S` = 0.6 s long. Each puff is a camera-facing quad (`decal_quad`, turned to the
  camera's right and up in the same pass for a frame and a picture) whose image is white with
  an alpha that falls smoothly to nothing at the rim (`marks::puff_alpha`, a smoothstep with no
  slope at the edge, so there is no edge), tinted by the surface's colour. It grows from 0.3
  of its radius to `DUST_RADIUS_M_PER_MM` x calibre (12 cm for 7.62 mm; fast at first, as a
  burst does), drifts `DUST_DRIFT_M` = 25 cm along the normal, spreads, and fades out linearly
  from `DUST_ALPHA` = 0.6 to nothing. A blended material has one opacity for all its instances
  (VisionCraft has no per-instance alpha), so the fade is `FADE_STEPS` = 8 items per surface, a
  puff going to the step of its opacity (never fainter than it should be by more than a step,
  about 7% of the peak). Blended materials cast no shadow and take no occlusion (opaque spheres
  had darkened the wall under them), which is what dust wants. At an exit it rises on the far
  side. One item for the holes and 48 for the dust (6 surfaces x 8 steps), made with the
  renderer; an unchanged set uploads nothing.
- **Colour.** The world's `materials` table says how a round meets a material, not what it
  looks like, so the dust takes a colour from a small named palette by the words in the
  material's name (`marks::surface_of`): earth (ground, sand, soil, gravel, clay, and no
  material at all), wood, plaster (drywall, gypsum), concrete (masonry, brick, block, stone),
  metal (steel, iron, plate), other. A pack that wants another look names its material by what
  it is; a colour field in `Material` is the next step if one is ever needed.
- **Pictures say what they drew.** `view.render`'s `stats.marks` is `{holes, scuffs,
  dust_puffs}` (`scuffs` since 2026-12-09).
- **Tests.** CPU: the ring (bounded, ordered, entry and exit, none for a character, hostile
  numbers, ages from ticks) and the geometry (`marks::tests`); engine `impact_marks` (a wall,
  a character, the ground; the hash equal with and without anybody asking). GPU
  `gamecraft-render/tests/impact_marks.rs` (still `out/impact-marks.png`): the hole's pixels
  are dark and small at the mark's pixel, the dust changes far more pixels within its life, has no hard edge (along a line out of the
  middle no step is more than a quarter of the change; measured 2 to 5 of 57), fades out (its
  strongest change at 95% of its life is at most a quarter of that at 5%), and is gone after
  it (diff 0), a hole stays, an exit hole is wider and hidden behind the wall from the
  front, hostile marks draw nothing, and the same marks give the same picture.

## As built: a scuff where a round glanced off (2026-12-09)

A round that ricochets off a surface that stays where it is leaves a mark of its own kind: a
scuff, a flat grey smear that is long along the way the round went on, narrower, smaller and
lighter than a hole. It is one more mark of *Impact marks*: the same ring, the same limit, the
same order, the same renderer path. The simulation and the state hash did not change.

- **Derived from the `ricochet` event.** `MarkRing::note` (`gamecraft-engine/src/marks.rs`)
  takes a `ricochet` that names a material and pushes one `ImpactMark` at its `point`, with its
  `normal` and `material`, whose new field `along` is `Some`: the part of the event's
  `direction` (the way the round flies on) that lies in the surface, as a unit vector. The way
  in and the way out of a bounce have the same heading along the surface (the bounce mirrors
  the part into it; the seeded scatter turns it by at most 30 mrad), so the event needs no
  field for the way in. `along` is `None` for a hole, and `ImpactMark::is_scuff` says which it
  is; a `hit` and a `penetrate` leave holes as before, never a scuff, and a ricochet leaves no
  hole. `note_marks` (`play_cmds.rs`) finds the round's calibre as it does for the others (the
  round flies on, so it is still among the projectiles).
- **The same ring.** A scuff is a mark like any other: it counts towards `MARKS_MAX` = 256, is
  kept in the order of the events, is dropped oldest first with the holes, is forgotten by
  `sim.start`, `sim.stop` and a new document, is never in the world document and never hashed.
- **Skipped.** A skip off water (a `ricochet` that names no material: its surface keeps no
  mark, the `splash` beside it is what shows), and a way that is not finite or has no direction
  in the surface (straight along the normal: `push` drops it, as it drops a normal with no
  length). A bounce off a plate a character wears and off a rigid body was skipped until
  2026-12-11 and leaves its scuff since (*As built: marks on characters and rigid bodies*).
- **Drawn** (`gamecraft-render/src/marks.rs`, `scuff_matrix`; `renderer.rs`, `place_holes`):
  the same `unit_cylinder` as a hole's disc, stretched to an ellipse whose middle is the
  glancing point: `SCUFF_LENGTH_PER_CALIBRE` = 4 times the round's diameter along the way and
  `SCUFF_WIDTH_PER_CALIBRE` = 1 across it (30 mm by 7.6 mm for a 7.62 mm round: the round slid
  along on its side and never went in; two thirds of the area of its 19 mm hole),
  `SCUFF_THICKNESS_M` = 1 mm thick, `SCUFF_RGB` scraped grey (about seven times a hole's
  near-black in linear light, still darker than any wall's dust). One more item beside the
  holes' (the same mesh, its own matte material, no shadow), lifted off the surface by the same
  `decals::lift_m` in the same pass, and it stays until the ring drops it. The renderer
  projects the way onto the surface again, so a host may hand over any vector.
- **No dust of its own.** A ricochet already raises a burst along the new way (`effects.md`:
  what a hit on the same material raises, made short, unless the material's effect turns it
  off), so `dust_puffs` is empty for a scuff and a bounce is not drawn twice.
- **Pictures say what they drew.** `view.render`'s `stats.marks` gained `scuffs`
  (`WorldRenderer::scuffs_drawn`); `holes` and `dust_puffs` count what they counted.
- **Tests.** CPU: the ring (`marks::tests`: one scuff at the point along the path's part in
  the surface, holes for a hit and a penetration, none for water, a body or a way with no
  direction, the limit and the order shared with the holes), the geometry
  (`gamecraft-render` `marks::tests`: long along the way, narrow across it, smaller than a
  hole, no dust, hostile numbers), engine `impact_marks` (a round fired ten degrees down into
  ground that bounces below twenty leaves exactly one scuff at the event's point, level, on the
  heading of the event's `direction`, and the hash is the same whether anybody reads the marks;
  a shot through a wall leaves two holes and no scuff). GPU
  `gamecraft-render/tests/impact_marks.rs` (still `out/impact-marks-scuff.png`: three scuffs at
  three headings, a hole of the same round and the scuff of a 12.7 mm round on a plaster wall):
  the scuff's changed pixels are at least twice as long as wide along x for a way along x and
  along y for a way up the wall, fewer than a hole's, darker than the wall and lighter than a
  hole at its middle, the same fresh and old (no dust), and a way with no direction in the
  wall draws nothing.

## As built: marks on characters and rigid bodies (2026-12-11)

A mark stays on what it hit. The ground keeps its marks as points of the world, as before;
anything else can move or turn while the world plays, so a hole in a character's chest rides
the body through a move, a turn, a crouch and lying down, and a hole in a crate rides the crate
as the physics tumbles it. The simulation and the state hash did not change: the ring is a
picture's (rule 2), and nothing of it is in the world document.

- **Kept in the frame of what it hit** (`gamecraft-engine/src/marks.rs`, `Anchor`). An
  `ImpactMark` gains `on`. The ground's is `None`: its `point` is where it is. A character's is
  `Anchor::Body { entity, spot, along }`: a `gamecraft_sim::BodySpot` in the frame of the
  capsule the simulation says its body is (`gamecraft-sim/src/zones.rs`, `Frame::of`, public
  since 2026-12-11): how far between the ends of its axis the point is (a share), which way off
  the axis and how far in radii, so that it is the same place on the body however the capsule
  shortens, tilts or thins. Any other entity's is `Anchor::Entity { entity, point, normal,
  along }`: the point, the normal and a scuff's way in the entity's own axes, from its base.
- **Read at the hit** (`anchored`, which `note_marks` in `play_cmds.rs` asks of every `hit`,
  `penetrate` and `ricochet` that names a target). A character's frame is its body as it stands
  at the end of the tick, or as it stood before the tick when only that capsule holds the point
  (within `FRAME_TOLERANCE_M` = 2 cm): a leg the round broke put the body on the ground after
  the round met it. The engine lists the postures that are not standing tall before every tick
  (`note_postures`), from the simulation's own list of bodies, so the world is not walked and
  the tick's work oracle holds (`tick_walks`, `window_cost`). A round that met a zone under the
  skin leaves its mark on the skin over it: the `point` of a `hit` on a `hit_zones` character is
  where it entered the zone (13 cm inside the capsule for a level 5.7 mm round at the
  shoulder), so the mark is brought out to one radius, the way the point lies off the axis, and
  the way out of it is square to the body there (`Frame::place`). A round that stopped in what
  a character wears ahead of its capsule leaves its mark there, at most `MAX_AHEAD_M` = 0.25 m
  off the skin. A body that cannot be measured keeps the mark in the entity's frame. A target
  that is gone, or a number that is not finite, leaves nothing, as before.
- **Nothing stays in the air** (2026-12-26). What is taken out of the world takes its marks with
  it. A character that is down stops no round where it stood, so none is left there. A tree that
  is felled takes the marks on its trunk down (`Anchor::after_felling`): the plant is its stump
  from then on, and the trunk an entity of its own.
- **Placed at every picture** (`ImpactMark::in_world`, `in_world_shown`, `picture`). A host asks
  where each mark is now, with the entity as the world it draws has it and the body as it
  stands; the window (`Game::effects`) asks with its poses between two ticks, so a hole rides a
  walking soldier as smoothly as the soldier walks. `Session::placed_marks` and
  `MarkRing::pictures` give `PlacedMark`s (where, the normal, a scuff's way, the material, the
  calibre, the age, `on_body`, `follows`): all a picture needs and nothing of the simulation.
  `view.render` hands them over (`RenderRequest::marks`, no longer the ring's own marks), and
  the CLI and the window draw them through one door, `gamecraft_render::marks::Mark::placed`.
- **No dust on a body** (`on_body`): the burst the engine raises shows the hit (`effects.md`).
  A picture through the eyes of a character leaves out the marks on that character (since
  2026-12-25): its body is not drawn, and its holes hung before the eye as black dots. A scuff raises none, as before;
  a hole in a rigid body raises its dust as a wall's does.
- **Pictures say what they drew.** `stats.marks.followed` (`WorldRenderer::followed_drawn`):
  the marks drawn that stay on what they hit and move or turn with it. `holes`, `scuffs` and
  `dust_puffs` count what they counted.
- **Known limit.** The capsule is what the mark lies on. VisionCraft's renderer (fe256f7) has
  no projected decal onto a skinned mesh, so on a character with a model the hole lies on the
  capsule's surface, a few centimetres ahead of a narrower mesh (a chest, a limb); on the
  mannequin's capsule it is exact. A projected decal is a VisionCraft feature, not an engine's.
- **Tests**, red before green (the red is the run with the ring still skipping characters and
  bodies: `a character is marked: []`, `one hole in the crate: []`, `one scuff: []`, three of
  six of engine `impact_marks`). Sim `zones::tests::a_spot_of_the_body_is_the_same_point_again_whatever_the_posture`
  (a chest, a side and a crown spot are the same points again at every upright share down to
  prone, their ways out from the axis; an inside spot placed as it is and brought to the skin; a
  spot beyond the body held at its edge; hostile numbers). Engine `marks::tests` (the ring:
  a character and a rigid body leave marks that stay on them, a hit and a penetration on a
  character an entry and an exit, the anchor read at the hit, the pre-tick posture, the way out
  to the skin, `MAX_AHEAD_M`, a mark on a body following posture and facing, one in an
  entity's frame following turn and move); `tests/it/impact_marks.rs` through the commands:
  `a_shot_at_a_character_leaves_a_mark_on_its_body_that_follows_it_and_the_hash_is_the_same`
  (a `hit` in a zone: one mark on the body, on the skin over where the round entered, the same
  place on the body after `entity.set` moved it 5 m and turned it a half turn, and the hash the
  same whether anybody reads the marks),
  `a_shot_at_a_crate_that_is_a_rigid_body_leaves_a_mark_that_follows_a_teleport`
  (`body.teleport` 5 m on and a quarter turn: the hole's offset turned with the crate, its face
  looking east), `a_round_that_glances_off_a_steel_plate_leaves_a_scuff_that_stays_on_the_plate`
  (a rigid steel plate: one scuff with its way, turned with the plate). Automation
  `render::a_picture_is_handed_the_marks_on_a_body_where_the_body_is_now` (`view.render`'s
  request). GPU `gamecraft-render/tests/body_marks.rs`, counted: a hole in a soldier's chest
  from 1.2 m is 60 dark pixels at its own pixel and no puff (`marks_drawn` is `(1, 0)`,
  `followed_drawn` 1), the same picture an hour later; the soldier moved 4 m and turned, the
  same mark is 60 pixels again seen from its new front, and nothing is left where it stood; a
  hole in a crate is 91 pixels with its dust (2484 more at a faint threshold), 60 without it,
  and 60 on the face after the crate moved and turned. The stills are `out/body-marks.png`,
  `out/body-marks-moved.png` and `out/body-marks-crate.png`.

## As built: treatment as data, and an application that takes time (2026-12-05)

- `treatment` on an item (`gamecraft-world/src/treatment.rs`): the component of
  *Treatment and healing*, validated by the world field by field (a field of another kind is
  refused, naming the kind it belongs to); `Component::Treatment`, the 26th kind.
  `HitZone.junctional` (written only when set) and `When::TreatmentInterrupted`.
- `gamecraft-sim/src/treat.rs`: `Treat {target, zone?, item? | kind?, duration_s?, remove}`
  resolved against the running world (the item among what the treater carries, by prefab id
  or name); `Treatment` keeps the application, its start and end ticks, the item and a heal's
  point of departure. `bleed.rs` keeps a zone's wounds, what a dressing stops and the
  tourniquet apart (`dress`, `untourniquet`, `restore`); `zones.rs` gives `Limbs` its
  splints. `Sim::check_treat_with` judges the stillness on an input about to be stored, which
  `sim.input` uses: a character asked to walk in the same command treats nobody.
- Tests: `gamecraft-sim/tests/it/healing.rs` (the arithmetic of 8 above, a dressing under a
  tourniquet and the tenth that bleeds after it comes off, a junctional zone where a limb's
  dressing does not go, the four interruptions and the progress lost, a prone target treated
  within reach and refused out of it, self-aid of a prone character, every refusal naming its
  field, the same inputs giving the same events and hashes and a treated world hashing apart,
  the events' JSON), `gamecraft-sim/tests/it/tourniquet.rs` (the by-kind form as it was, the
  medics within reach, self-aid refused on the move), `gamecraft-engine/tests/it/healing.rs`
  (the items through `entity.add`, the four treatments through `sim.input`, `sim.state`, a
  trigger on `treatment_interrupted`, a journal replay to the same hash, `component.list`,
  every refusal) and the wasmcheck scenario `treat-wounds`.

## As built: down, revive and die (2026-12-05)

- `health.incapacitation` (`gamecraft-world/src/combat.rs`): the optional block of *Down,
  revive and die*, validated by the world field by field, written only when set;
  `Health::incapacitation` (the block while it is `enabled`). `TreatmentKind::Revive`, added
  after `Heal` so no value moves, with `Treatment.revive_health`; `When::Died` and
  `When::Revived`.
- `gamecraft-sim/src/incapacity.rs`: `Downed` (the record), `DeathCause`, the mark of its
  own in the state hash, and on `Sim`: `downed` and `is_dead`, the clock that expires at the
  start of a step, what a treatment does to it, the revive, and the take-over that follows
  the document. A hit on a character that is down goes through the same module.
  `EventKind::Died` and `EventKind::Revived`; `DropReason::Dead`. `bleed.rs` keeps what a
  character down and alive lost, `recheck_bleed_slot` never puts a `down` in the past.
- The engine: a revive through `sim.input`'s `treat.item`, the clock of a character down and
  alive in `sim.state`, `died` and `revived` in the triggers, the block and the kind in
  `component.list`.
- Tests: `gamecraft-sim/tests/it/revive.rs` (the arithmetic of 8 above, the clock to the
  tick, a hit above the threshold, a revive within reach and out of it, interrupted, every
  refusal naming its field, a treatment on a character down and alive, the take-over, a
  world without the block unchanged), `gamecraft-engine/tests/it/revive.rs` (the commands,
  the state, a trigger on `died` and on `revived`, the catalog, every refusal, the same
  hash twice) and the wasmcheck scenario `revive-downed`. The pins of every other scenario,
  `treat-wounds` among them, did not move.

## As built: recoil, the sway of the sight line, the breath's pause, a rate's fraction and a plain launcher's reload (2026-12-06)

- `launcher.recoil {up_min_mrad, up_max_mrad, side_mrad, recovery_s}` and
  `character.sway {stand_mrad, crouch_mrad, prone_mrad, after_run, fade_s}` are data,
  validated with an error that names the field; `start_mode` on a launcher and `select` with
  `shot_interval_s` on a behaviour ([`ai.md`](ai.md), *The fire mode by range*).
- `gamecraft-sim/src/weapon.rs` (`Kick`, `kick_of`, `Breath`, `Magazine::wait`),
  `gamecraft-sim/src/sway.rs`, `Sim::reload_magazine`, `Sim::kick`, `Sim::sway_mrad`,
  `Sim::sway_at`, `Sim::after_run`; `gamecraft-engine`: `kick_mrad` and `sway_mrad` in
  `sim.state`, `recoil` on `query.aim`.
- `gamecraft-sim/tests/it/recoil.rs`, each red with the kick or the wander turned off: a burst
  climbs by the closed form of the stacking kicks and is back within `recovery_s`, the same
  burst the same hash; a kick is drawn inside its bounds from its shooter's and shot's own
  stream; a round leaves exactly along the swayed sight line of its tick; the sway is greater
  after a run and wears off; a rate of 650, 800 and 950 rounds a minute is that rate; the
  reload of a plain launcher with rounds left and when it is empty; a jump that asks for a
  vault and jumps where there is none; a breath let go before the limit costs nothing and
  nothing jumps when it is taken again; a launcher starts on its `start_mode`; a behaviour
  puts its selector where its rules say and fires as the mode asks.
- The tests of dispersion, stance, pace, wounds, zeroing and the hit lookup give their
  shooters a sight line in a rest (`common::at_rest`): they measure their own mechanism. The
  pinned hashes of a fight, of the fixed scenario and of the loose parts changed, as every
  firing world's does: its rounds leave along a sight line that wanders by default.

## As built: the barrel (2026-12-07)

- `Ammo.reference_barrel_m` and `Ammo.velocity_per_barrel_m`; `Launcher.barrel_m`,
  `Launcher.reference_barrel_m` and `Launcher.velocity_per_barrel_m`; written only when set.
- The sum is `gamecraft_world::velocity_at_barrel`; the card of a shot `combat::Card`
  (`Sim::next_card`), its speed `Sim::shot_velocity_mps`.
- `query.aim`, `sim.state` and `sim.fire` say `muzzle_velocity_mps`; `query.flight_table`
  flies the launcher's own round at its barrel.
- Tests: `crates/gamecraft-world/src/tests/combat.rs`, `crates/gamecraft-sim/tests/barrel.rs`,
  `crates/gamecraft-engine/tests/barrel_velocity.rs` and the `barrel-velocity` scenario of
  `gamecraft-wasmcheck`.

## As built: a round's penetration card (2026-12-08)

- `Launcher.penetration_mm` and `Launcher.penetration_ref_mps`, and the same two on `Ammo`:
  a card in millimetres of rolled homogeneous armour equivalent at a reference speed, both
  together or neither (the document refuses a half by name); written only when set.
- `gamecraft_world::Penetration::at(speed)`: `mm x (speed / ref_mps)^2`, the simplest published
  law (de Marre's, 1886, the first, puts the exponent on the speed at 1.43 for full-calibre
  steel shot; the square is the brief's choice and the energy rule a material's layer follows
  here). The card is flown with the round (`combat::Card::penetration`,
  `Projectile::penetration`) and read where a round meets the armour of a vehicle's hit zone
  (`design/physics.md`, *Vehicle damage*); against a material nothing changed: a layer goes by
  the round's energy per front and the material's resistance, as before.
- Tests: `crates/gamecraft-world/src/tests/combat.rs`, the sim's `vehicle_damage` tests.

## As built: the table while the world plays (2026-12-07)

`material.set` and `material.remove` (*The data*, the commands; `decisions.md` of that day).
Both are World commands, so on a running world they do what every world command does (AGENTS.md
rule 6): the session takes the changed copy over, and from the next tick a round meets the new
numbers. Nothing is cached: the simulation looks a material up by name where a round meets it
(`penetrate`, the zones of a body, a plate that wears) and the engine where a hit raises its
burst. The table is part of the running world's text, so the state hash moves with a
`material.set` with no tick; the journal records the command and a replay ends on the same hash;
`sim.undo` gives a turn back with the change in it; `sim.stop` without `keep` throws it away,
with `keep` it is the document.

- **`material.set` changes only the fields given.** A material the world does not have needs
  `resistance_mpa`; one that is there keeps whatever is left out, and a null `density_kg_m3`,
  `wear` or `effect` takes the field off. The answer is the material with every field and
  `created`.
- **`material.remove` refuses while a surface names the material**, and names each: the ground,
  an entity's `material` component, a plate with its zones, a collider part of a model asset
  that an entity shows with the `mesh` collider (the asset's node says it, which the document's
  validation cannot check: without this a command would make a round stop in that part as no
  material would, on a running world, with nothing said).
- **Oracles** (`gamecraft-engine`'s `material_live`): a board of drywall 12 mm thick lets a
  round through and it loses `R · s · A` (the event's own `entry_energy_j`, path and front);
  after `material.set {name: "drywall", resistance_mpa: 5400, hard: true}` the next round
  stops at `e / R`, with `e = E · k / A`; back at 270 it goes through with the energy of the
  first. A plate a soldier wears stops a round at 5000 MPa and, at 1500, lets it into the
  thorax by the closed form. The ground bounces a round at five degrees once its material has
  `ricochet_deg`. A hit raises the burst of the material's `effect` as it stands. A removal is
  refused naming each surface, and works when none names the material, while the world plays.
- **A changed table costs what it changed**: `World::changes_since` lists a material that came
  or changed as a change that touched no entity; only a material that went is looked at as a
  whole, since only it can leave a reference dangling.
- The wasmcheck scenario `material-live`: the range with a board of drywall, a soldier in a
  plate of ceramic beside it and ground of earth; the board, the plate and the ground are
  shot, the table is changed between the shots through the commands, and a removal is
  refused and one goes through; hashed after each.

## As checked: the drag (2026-12-08)

A note of 2026-12-07, written while *The barrel* was built, read that a 922 m/s round of G7
135 kg/m2 loses 16 m/s in its first tick (about 980 m/s2) and takes 0.395 s to 300 m where a
real round of that coefficient was said to take 0.35 s, and feared the drag about three times
too strong. Every link was checked against published tables before anything was touched. None
was wrong, so nothing in the law, the air or the step changed, and no hash moved: what was
wrong is the figure the note compared with.

**The law.** The engine flies `a = rho v^2 Cd_G7(M) / (2 BC)` with `BC = m / (i A)`, `A` the
circle of the calibre. The handbooks write the coefficient as a sectional density over a form
factor, `C = m / (i d^2)`, and their law is `a = (pi/8) rho v^2 Cd_G7(M) / C`. The two are one
law: `BC = 4 C / pi` (the circle over the square of the calibre), so one coefficient in both
forms gives one flight, bit for bit. The launcher's 135 for the M855 is 0.151 lb/in2 rounded:
against the book's figure exactly (135.17 in the launcher's form) the flight differs by 0.4 ms
and 0.5 m/s at 500 m.

**The conversion.** One lb/in2 is 703.07 kg/m2 in the handbooks' form and 895.2 in the
launcher's. The M855's 0.151 lb/in2 is a sectional density of 0.176 lb/in2 (62 gr over the
square of 0.224 in) over a G7 form factor of 1.172, McCoy's Table 6.11, and the launcher's 135
is that times 895.2. A coefficient of one form in the law of the other is 27 % of drag: 11 %
of the speed at 300 yd.

**The air.** 1.2250 kg/m3 at 15 C and 1013.25 hPa, dry: the ICAO's. Army Standard Metro, the
atmosphere of the textbook tables, is 1.6 % thinner (0.0751 lb/ft3), which is 0.1 % of a speed
at 600 yd.

**The Mach column.** `M = v / c` with `c` 340.3 m/s at 15 C; the 84 points are the BRL's G7
table, point for point what py-ballisticcalc 3.1.1 tabulates (`TableG7`). Straight pieces
against the spline of another solver move the coefficient by 1 to 2 % where the curve bends
most, near Mach 1.

**The step.** Heun's at 1/480 s: 0.001 cm of drop at 300 m against a fourth-order
Runge-Kutta (*Flight*).

**Where the coefficient enters.** A projectile is made with the card of its shot
(`combat::Card`: the launcher's own numbers or the round card's), and `combat::substep` hands
its `ballistic_coefficient` unchanged to `advance` (0.4 of it once the round has tumbled in a
layer or a body, *Materials*).

**The tables.** Public ones; the tests hold their rows as literals and compute nothing they
compare against.

| Source | The round | The engine's flight against it |
|---|---|---|
| R. L. McCoy, *Modern Exterior Ballistics*, 2nd edition (Schiffer, 1999), Example 6.3, Table 6.7: the 7.62 mm Ball M80 at 2810 ft/s, integrated with the bullet's own zero-yaw drag coefficient, measured in spark-range firings; the book then fits its G7 coefficient, 0.200 lb/in2 (form factor 1.105), over that flight (Table 6.11) | G7 0.200 lb/in2 | the speed at 100 to 600 yd within 0.5 % |
| py-ballisticcalc 3.1.1, `tests/test_trajectory.py`, `test_path_g1` (LGPL-3.0) | a .308 of 168 gr, G1 0.223, 2750 ft/s | the speed within 0.9 %, the time within 0.6 %, the height within 11 in, at 1000 yd |
| ShootersCalculator.com, its ballistic trajectory chart (read 2026-12-08): the International Standard Atmosphere at sea level, a level bore, no wind | G7 0.151 lb/in2 at 3051 ft/s (930 m/s); G1 0.462 lb/in2 at 2700 ft/s | the speed within 1.6 % and 0.8 %, the time within 1.4 %, at 100 to 500 yd |
| Already tests: `test_path_g7` of the same suite; the fixture of six service rounds (RK4 and a spline, py-ballisticcalc 3.1.1); the trade study of *Flight* | | within their tolerances: 1 % and 0.5 %; 5 m |

A drag three times as strong would put the 62 gr round at 986 ft/s at 300 yd where the chart
says 2175, and a coefficient of the handbooks' form in the engine's law at 1940: the tests say
so too, so they cannot pass by accident.

**What the note compared with.** 0.35 s is the time that round takes to 300 *yards* (274 m): it
is the 300 yd row of the chart above. At 300 m (328 yd) it takes 0.39 s, and at 922 m/s the
engine's 0.395 s is that. Flown at 930 m/s in still standard air the round is at 100 m after
0.114 s at 825 m/s, at 300 m after 0.391 s at 634 m/s and at 500 m after 0.758 s at 469 m/s.
At 922 m/s it loses 105 m/s in its first 100 m, and 16.4 m/s in its first tick, which is the
996 m/s2 the law gives at the muzzle. (One way to arrive at "three times": the delay the drag
adds over a vacuum is 69 ms here, and a real 0.35 s implies 25 ms. With the true 0.39 s the
two are one.)

**The zeroed-shot scenario.** Its screens stood 15 m up, and a shape's base is the bottom of
its position: they spanned y 15 to 45 while the shots left 1.435 m up, so every shot passed
under them and came down 540 m out, off the range, without a hit. Each `hit at N m` held
whatever `hit` came first in the steps: the guard's, on the enemy. The screens stand on the
ground now (y 0 to 30, a centimetre thick) and come one at a time while the world is played,
the farthest first, since a level look always flies the same path and a nearer screen would
take every shot. Each shot's own hit is told by its projectile and checked to be on its
screen, and a shot that lands anywhere else fails the scenario (`gamecraft-wasmcheck`; its
`tick 0`, its four hit hashes, its three state hashes and its `guard's first hit` moved,
re-pinned natively on 2026-12-08: the last is the guard's first hit now, where before the
checkpoint held the first hit after the shots).

**Built.** `gamecraft_sim::ballistics::G1` (the BRL's G1 table, 79 points, as py-ballisticcalc
tabulates it), `drag_coefficient(table, mach)` and `advance_by(flight, bc, air, table)`, with
`advance` as it was, by G7: the flight of every projectile, bit for bit. Tests:
`crates/gamecraft-sim/tests/it/ballistics.rs` (`a_round_of_measured_drag_matches_its_textbook_table`,
`a_g1_round_matches_a_published_g1_table`, `two_rounds_match_a_public_calculator`,
`a_wrong_form_of_the_coefficient_or_a_triple_drag_misses_the_table`).

## As built: rounds in water (2026-12-08)

Built as *In water* says, in `gamecraft-sim`: `Waters::submerged` (the lookup of the `water`
component, beside the `crossing` the splashes used), `Surface` and the stretches of
`combat::fly`, the constants `WATER_DENSITY_KG_M3`, `WATER_TUMBLE_DRAG`, `WATER_SPENT_MPS`,
`WATER_RICOCHET_DEG` and `WATER_RICOCHET_TURN`, `ballistics::advance_in_water` and
`advance_for`, `penetrate::skip`, the `Medium` enum, the `spent` event, and `medium` on a
`hit` and on a projectile of `sim.state`. The engine raises no burst of its own for a ricochet
off water (the splash beside it is what it throws up), and a `ricochet` names no material
there. The decisions and their sources: `decisions.md`, 2026-12-08.

Tests, red before green (`crates/gamecraft-sim/tests/it/water.rs`): a round 10 degrees down is
splashed where it crosses (2.84 m along its way) and spent between 0.7 and 1 m under the
surface; a round fired straight down into 3 m of water is spent 0.7 to 1.4 m down, slower
than 30 m/s, and hits nothing; a target 2 m under the surface is not hit by that round, and
is hit and hurt by the same shot on dry ground; a round 5 degrees down skips off with a
`splash` and a `ricochet` at the surface (5.7 m along its way), leaving at more than twice
its angle in, with 97 % of its speed or more, tumbled (`turns` 1, coefficient 54), and the
round 10 degrees down goes in; a round fired under water is spent within a metre of its
muzzle; water over the whole world spends a round at a finite place and never panics; the same
shot twice ends on the same hash; and a shot that meets no water gives the same projectiles
and events, tick by tick, to the bit, in a dry world and in one with a pond beside its way. The unit
tests of `ballistics.rs` hold the closed form to its numbers (90.5 m/s and 0.485 m for the
M855) for service numbers and for hostile ones, and `advance_for` to `advance` for a whole
substep, bit for bit. The engine's test that a burst is raised where a round hits now finds
none under the pond (`crates/gamecraft-engine/tests/it/effects.rs`).

## As built: the cells cover the whole tick (2026-12-09)

The list of 2026-11-29 (*As built*, *Who a substep tests*) held one capsule per character: as
its posture put it when the flight began. But a round changes a body while the tick's rounds
are still flying: a wound that breaks a leg puts the body on the ground at once
(`combat::wound_body`, *Bodies*), and from the next substep on the walk over every character
(the reference, `Sim::set_character_lookup`) tests the body **where it lies**, while the cells
tested the capsule frozen at the rebuild. The two lookups disagreed, and with them the hits and
the hash, two ways: a round at the height of a standing body's chest, passing where the body
had stood, hit the soldier that lay there (the test of 2026-12-09 says so, red before green);
and a round that met the lying body ahead of its feet, where the standing footprint does not
reach, was hit by the walk and missed by the cells. Nothing pinned had met it: the scenarios
with bones fire one round at a time, and a round ends at its own hit.

- **The list is a list of capsules, not of characters** (`gamecraft_sim::cells`). For a
  character whose `Posture::dropped()` is another posture (standing, crouching; not one already
  prone) it holds two: the capsule of its posture where it stands, and the capsule of where a
  broken leg puts it. Each lies in the cells of its own footprint, grown by a centimetre, and
  has its own heights. Those two are every capsule a substep of the tick can test: the
  characters move before the projectiles fly and nothing writes a position while they fly;
  the one thing a round writes is that posture, and `dropped` of `dropped` is `dropped`.
- **A substep tests the posture of the moment** (`combat::impact`): one test per character for
  both lookups, the capsule computed from the posture the body has when the substep tests it,
  as the walk always did. So the narrow phase is the same test by construction, and the cells
  only have to offer the walk's candidates: a superset, in id order, through the same choice
  (the nearest, ties to the lowest id). The walk was not changed instead: what a run did before
  the cells existed is what the walk does, and that is what the cells must give.
- **The lying capsule is cheap to offer.** It is low (the collider of the prone notch: 0.36 m
  for a body of 1.8 m, as thin as 0.18 m) and reaches 1.2 m ahead of the feet, so it touches
  one to four cells, beside those of the standing capsule; and because each capsule has its
  own heights, a round at the height of a standing body's chest is not offered the body that
  lies in a cell it crosses, so the count below did not move. No cap and no constant was
  added: `MAX_CHARACTER_CELLS` and the margin apply to each capsule as they did to one.
- **Never panics.** A capsule whose footprint is not finite (a body at a place that is not a
  number) or lies beyond any cell (a place like 1e300 m) is found in every cell, as a giant
  is; zero characters offer nothing; a segment of no length takes its own cell; the cell cap
  is per capsule.
- **The work, counted** (rule 18; `tests/projectile_cells.rs`,
  `fifty_rounds_over_two_hundred_characters_test_every_character_by_the_walk_and_a_few_by_the_cells`).
  A scene of 200 bystanders with hit zones in a 600 m square and 50 gunners 100 m south of
  its edge, whose rounds go through tissue (5 m, the most the document allows), so that no
  round ends at a character; counted over 20 ticks after the shooters' grace, while all 50
  rounds are among the crowd and none has landed: 8,000 substeps. By the walk over every
  character 2,000,250 capsule tests: the 250 characters (bystanders and gunners) on each of
  8,001 asks (a substep asks once more for the body its round went through), 250.0 per substep.
  Through the cells as they were on 2026-12-08: 127, 0.016 per substep, one in 15,752 of the
  walk. Through the cells of this day, both capsules in the list: 127 again. The rounds of
  this scene leave at 1.5 m and nobody drops in it, so a lying capsule (0.37 m at most) is
  never offered; what the second capsule costs is a few more tests where rounds fly low among
  bodies that fall, and never a lost hit. Timings were not taken again (no build server for
  this change); those of 2026-11-29 stand.

Tests, red before green (`crates/gamecraft-sim/tests/it/projectile_cells.rs`):
`a_body_a_round_drops_while_the_tick_flies_is_hit_as_the_walk_hits_it` plays three posts
firing at once at a soldier facing north with bones in its thighs: the first round breaks its
right leg in the sixth substep of the tick, the round behind it at the height of a standing
chest passes over it and ends on the ground, and the round from the north meets it ahead of its
feet, all in that tick; every event and the hash of every tick are the walk's, to the bit (on
2026-12-08 the second round hit the soldier that lay there). The unit tests of `cells.rs`:
a segment is offered every capsule of the tick it meets, standing or lying, over two hundred
bodies, a hundred of them at a random posture; a body a round drops is found where it lies,
over a cell line its standing footprint does not cross, and not at the height of a standing
chest; a character where no cell is is found everywhere. The unit test of `combat.rs`,
`the_cells_give_the_first_hit_the_walk_gives_over_a_whole_tick`, is the property: over 200
random scenes (72,000 segments, a shooter left out of one in three, a character out of this
world in one scene in three), with a share of the bodies dropped where they stand between one
round and the next, every segment's first hit is the walk's, to the bit, and the walk tests
every character but the one left out.

## As built: a ray cuts a model's mesh through the placed triangles (2026-12-27)

Until 2026-12-27 every ray that met a `trimesh` collider placed the mesh again from the
document for that cast and tested every one of its triangles (`ray::cut_mesh`): a round in
flight on each of its eight substeps a tick and once more for every surface it goes through,
every line of sight and of cover, every way a sound takes to an ear, the ground under a
character's feet, `query.raycast` and `query.line_of_sight`. Beside a wall of 65,522 triangles
one cast cost about 3 ms (`tests/it/collapse_cost.rs`, `a_ray_through_a_great_mesh`: 2,964 µs
into it, 3,278 µs along it), so a round's tick through a great room 27.6 ms; and in a fight of
thirty against thirty in a street of eleven great walls, counted (`tests/it/ray_mesh.rs`,
`a_fight_of_thirty_against_thirty_in_a_street_of_great_walls`), it was the sight that paid
most: 23 casts a tick, 1.5 million triangles a tick at mean, 9.8 million and 150 meshes placed
again in the worst tick. Only the lines a wall blocks and the rounds that meet one cast at a
mesh: the spatial index offers a ray the entities whose box and a centimetre its way passes
through, so a wall beside a ray costs nothing in either way (the same fight along the street,
a quarter of a metre from the faces: 16 casts in 600 ticks, all from rounds).

- **The placed triangles are kept once.** `solid::Fixed.meshes` holds, for every model with a
  `trimesh` collider on an entity that is neither a body, a character nor a door, its collision
  mesh placed on the world axes as the world places it (`gamecraft_sim::placed::PlacedMesh`),
  made where the solids are made: at a take-over (`sim.replace_world`: `entity.set`, a dig,
  cells that stream in and out), never in a tick of play. A copy of a simulation shares them
  and copies nothing of them. A solid model keeps its triangles once: its solid and the placed
  copy share them. A mesh that moves (a body's, a character's, a door's) has no placed copy and
  is placed again as before, counted in `placed::ray_meshes_placed`; so is a model with
  attachments, as its mounted boxes are not in the copy.
- **A grid over the triangles** (`placed::Grid`): cubic cells about the size of the mesh's
  triangles (their mean extent), at most 256 along an axis, 262,144 in all and 8 × 65,536
  entries, made coarser by halvings until it fits. A triangle is filed in every cell its box
  meets, grown by how far the crossing test still accepts a crossing outside it
  (`MESH_EDGE_TOLERANCE` of its edges); the grid's box lies `GRID_MARGIN_M` (0.1 mm) beyond
  every triangle's box, so no cell boundary lies within rounding of one. A ray walks the cells
  its way leads through (Amanatides and Woo) and tests their triangles; the walk ends when the
  cut's entry and exit are found and the way is past the exit, or at the reach of the cast when
  nothing lies within it.
- **The same cut, to the bit.** The crossing test is the whole scan's (`ray::cross`:
  Möller–Trumbore with the edge tolerance), the crossings are sorted by distance and then by
  the index of their triangle, which is the order the whole scan's stable sort gave over
  crossings gathered in index order (`ray::cut_of`), and the cut is taken from them as before:
  the entry with its normal facing the ray, the exit past `CUT_SAME_POINT_M`, else
  `MESH_SURFACE_M` on. `ray::cut_mesh` is the whole scan over the same two functions (the way
  of a mesh that moves), and the old scan itself is kept for the tests
  (`ray::cut_mesh_the_old_way`, `placed::use_placed_meshes(false)`, under the `profile`
  feature).
- **Oracles** (`tests/it/ray_mesh.rs`). 130,000 seeded rays over a floor, a wall, a house,
  stairs and a statue of 65,000 and of 1,000 triangles and the great wall of 65,522, in ten
  families meant to miss (aimed through the box, any way, at a point of a triangle from either
  side and from a hundredth of a millimetre to 300 m, through a corner, along a shared edge,
  grazing within 1e-12 to 1e-3 m of a triangle's plane, from a point on the surface, and scan
  lines along each axis over the mesh's own grid lines and a hair aside): the cut through the
  grid, the whole scan of today and the old scan are the same to the bit, and so is the cut
  asked within a reach (0, 0.05, 1 and 10 m, and for ever) and the yes or no of
  `PlacedMesh::hit_within`. Over the great meshes the grid tested 39.7 million triangles where
  the whole scans tested 1,947 million. Whole scenes, the old way against the new: 1,062 ticks
  with the state hash after every tick and every event the same (a death between two great
  walls, six rounds through a great room for two ticks and a half each, sixty-five deaths at
  once, a death beside each kind of mesh). Counted: the tick a round flies between two great
  walls tests 16 triangles and places no mesh (`RAY_MESH_LOOKED_A_ROUND_MAX`, 256; it was
  65,522), a death 16 to 40, sixty-five at once 1,011, a round's tick through the great room
  180 to 200 in 19 casts. The placed meshes follow the world (`entity.set`, a dig, a cell in
  and out) and a copy of a simulation copies nothing of them.
- **Cost**, measured 2026-12-27 in a release build on one shared build server of 32 cores
  under other work (load 11 to 31), medians (`collapse_cost.rs`,
  `a_round_beside_great_meshes_the_old_way_and_the_new`; the old way first): one round's tick
  through a great room 27,609 µs and 81 µs, over a standing tick of 28; one death between two
  great walls 5,292 and 2,227 µs; sixty-five at once 277,308 and 69,894 µs. The shot alone
  between the walls 121 µs (`the_tick_of_the_shot_alone`); the flights of sixty-five deaths
  1.0 to 1.8 ms of a tick of 92 to 157 ms (`the_stages_of_the_death_tick`). To keep: a great
  wall of 65,522 triangles is placed with its grid in 16.5 ms, once at a take-over; its
  triangles take 4.7 MB (72 bytes a triangle, shared with the solid of a solid model) and its
  grid 1.97 MB (56,448 cells and 435,973 entries, a `u32` each: 30 bytes a triangle, 6.7
  entries a triangle). In the fight of thirty against thirty the placed meshes test 354
  triangles a tick at mean (4,555 at most) in 52 cells.
- **What is left to chance.** A ray that runs within about a nanoradian of a triangle's plane
  from far away: the crossing test's own rounding may then accept a point millimetres beside
  the triangle, outside its box, where the grid does not look. No seeded sweep met one, and a
  whole scan's answer there is itself a rounding. Not in this change: a ray in the frame of a
  mesh that moves (the placing of its corners changes the numbers, so it would not keep the cut
  to the bit), and the physics tree, which answers only the library's own question (the first
  hit within a time) and cannot give the cut (`docs/decisions.md`, 2026-12-27).

## As built: a body that is down is hit where it lies (2026-12-25)

The picture has always drawn a character at health 0 on its left side, its feet at its position
(`animation.md`, *Down and alive, and getting up*); a round met the capsule of its last posture,
upright.

- **One turn** (`gamecraft-sim/src/stance.rs`, `on_its_side`): the capsule the posture gives
  (standing, crouched, prone, leaning; a character that is down keeps the posture it had), turned
  a quarter about the way the body faces and lifted by `radius_m`. It is the transform of the
  picture; a test of the renderer holds the two together for every stance. A body of 1.8 m lies
  from its feet to 1.8 m to the left of where it faced, 0.6 m high.
- **Who reads it.** The rounds (`combat::impact`, the cells of the tick), the walk through the
  zones and plates (`Frame::of_body`: the axes turn with the body, so the right leg is the upper
  one), the marks on a body, `query.raycast`, `query.shape_cast` and `query.overlap`, and the
  capsule the rigid bodies meet (`physics::CharacterCapsule`).
- **A character falls at the end of the tick** (`Field::down`): the rounds of the tick that downs
  it meet it standing, all of them, so the order of the rounds decides nothing. A broken leg still
  puts the body on the ground at once (above).
- **A mark of the round that downed it** is read in the frame of the standing body (`anchored`,
  `fell`: the tick's events hold its `down`), and lies with the body from then on.
- **Not asked.** Whether a wall, a slope or a door leaves the body room: it lies through them, as
  it is drawn.

Tests, red before green: `crates/gamecraft-sim/tests/it/down_capsule.rs`; engine
`marks::tests::a_mark_on_a_body_that_is_down_lies_with_it`; renderer
`a_body_that_is_down_is_met_where_it_is_drawn`. The property of the cells
(`the_cells_give_the_first_hit_the_walk_gives_over_a_whole_tick`) has bodies that are down in
its scenes.

## As built: an item is got out of its slot before it is used (2026-12-09)

- `gamecraft-sim/src/treat.rs`: `Treatment.out_at_tick` (`started_tick` plus the slot's
  `access_s` in whole ticks) and `found_in` (the container and the slot the item was found in);
  `Treating.out_at_tick`, `Treating::phase` (`TreatPhase::Access` until that tick,
  `TreatPhase::Application` from it) and `Treating::left_s`; `DropReason::Item` for an
  application whose item is gone from the slot it was found in before it is out
  (`Sim::item_gone`, looked at where the broken ones are dropped). A heal's point of departure
  is the tick the item is out.
- `hash_treatments` writes `out_at_tick` after a treatment's record, only where it differs from
  `started_tick`.
- The engine: `treating` and `applying` in `sim.state` say `out_at_tick`, `left_s` and `phase`
  (`play_cmds::treating_json`), and `entity.get` of the one treated and of the treater says
  the same.
- The events are as they were: the `treating` event's `done_at_tick` includes the access part.
- Tests, red before green (`crates/gamecraft-sim/tests/it/healing.rs`; the red is the run
  48286627750 of the pull request, on the code before the change):
  `a_treatment_with_an_item_takes_the_access_time_of_its_slot_first_and_then_its_own` (the
  arithmetic above, the phases and the time left, the same hashes twice),
  `an_item_in_a_slot_without_access_s_takes_the_time_it_always_took` (left out, and 0; a
  tourniquet by kind),
  `an_application_interrupted_while_the_item_is_in_its_slot_uses_nothing_and_leaves_the_wound`,
  `the_item_gone_before_the_treater_got_it_out_ends_the_application_and_nothing_is_used`
  (taken out, removed, put in another slot; and once out: no look at the item any more),
  `a_heal_with_an_item_restores_nothing_until_the_item_is_out_of_its_slot`, and
  `a_world_whose_slot_has_no_access_s_hashes_as_it_did`: two checkpoints of a dressing in
  progress out of a slot without `access_s`, hashed on the code of before the change (printed
  by the red run) and pinned. `crates/gamecraft-engine/tests/it/healing.rs`:
  `the_state_shows_the_phase_of_an_application_and_the_time_left` (`sim.state`, `entity.get`,
  a journal replay to the same hash).

## As built: down and alive, and getting up (2026-12-09)

The open item closed: `animation.md`, *Down and alive, and getting up*, has the design.

- `gamecraft-render/src/downpose.rs` (the renderer only; nothing is hashed and nothing reaches
  the simulation): `Life` (`up`, `down_alive`, `dead`, `getting_up {since_s}`) and what a
  picture does with it (`shows`: as it is, it breathes, it rises; the world's word over the
  record); the breath (`BREATH_HZ` 0.25, `BREATH_RISE_M` 0.02: the ribcage turns about the
  body's forward axis through the middle of the spine), the small movements (`FIDGET_PERIOD_S`
  7, `FIDGET_S` 1.4, `FIDGET_HEAD_DEG` 7, `FIDGET_HAND_DEG` 10: hashed from the entity's id and
  the number of the period, never a random source), a clip named `down` by name, and the
  getting up (`GET_UP_S` 1.5: `Skeleton::rises`, the joints blended and the pelvis carried by
  one screw motion, `screw`). In `renderer.rs`: a body the world shows down and that is not
  down and alive is stepped with no time (it lies still, its animated `prone_idle` included);
  the pose it last lay in is kept per character to get up from. `BodyMotion::life` carries
  what the host says.
- `gamecraft-sim/src/incapacity.rs`: `Sim::up_since_tick`, the tick a character came back up
  in (a revive, or a command that gave a character down and alive its health), kept
  `UP_SINCE_KEPT_TICKS` (half a minute) and in no state hash. Gone when it goes down again,
  never made for the dead a command raises.
- The hosts: `BodyState {down_alive, up_since_tick}` (`gamecraft-automation`), filled from the
  simulation for `view.render`; the window (`apps/gamecraft/src/game.rs`) and the CLI's
  pictures (`apps/gamecraft-cli/src/gpu.rs`) fill `BodyMotion::life`.
- The state: `sim.state`, `sim.step` and `gm.overview` list `up_since_tick` (7 above).
- Tests, red before green: `crates/gamecraft-render/tests/down_pose.rs` (the chooser, the
  numbers, the pose on the box mannequin and on the engine's mannequin, on the CPU; the
  stills on the full gate's GPU shard: `down-dead.png`, `down-alive-breath-bottom.png`,
  `down-alive-breath-top.png`, `down-get-up-halfway.png`),
  `gamecraft-sim/tests/it/revive.rs` and `gamecraft-engine/tests/it/revive.rs` (the tick kept
  half a minute, to the tick), the unit test of `incapacity.rs` (the record in no hash). The
  tests were committed before what makes them pass: the engine's failed on the missing field,
  the others did not compile without the module. No state hash moved: the wasm-hash job of
  the full gate says so, natively and in wasm. One pin of a state's text did, on purpose:
  `revive-downed`'s "the revived and the dead" is the `sim.state` of the two, which lists
  `up_since_tick` (re-pinned 2026-12-09).

## As built: a plate's width and a band per side (2026-12-09)

- `gamecraft-world/src/body.rs`: `Plate.width_m` (`Option<f64>`) and `Plate.bands`
  (`BTreeMap<PlateFacing, PlateBand>`, `PlateBand {from?, to?}`), both written only when
  given; `Plate::band(side)` gives the band of a side, each value a band leaves out the
  plate's own. `Plates::validate` refuses a width that is not finite, not above 0 or above
  `PLATE_WIDTH_MAX_M` (2), a width on a plate `all` around, a band keyed `all` or by a side the
  plate does not lie on, and a band out of 0 to 1 or whose `to` is not above its `from`, each
  naming the field. `PlateFacing` is ordered (front, back, left, right, all), the order a
  plate's `bands` are written in.
- `gamecraft-sim/src/zones.rs`: `PlateShape::covers` takes the path it always took, by the
  same arithmetic, for a plate without `width_m` and without `bands`; otherwise it walks the
  plate's sides (the four quadrants for `all`): with a width a point is on a side when its
  surface's way points to that side (`faces`) and it lies within half the width of the
  side's axis plane (`across`), without one when it is in the side's quadrant as before; it
  is covered when it is on a side whose band holds it (`banded`, now of a band given). A
  plate `all` around covers the crown and the sole, on no side, by its own band.
- No hash moved: a plate without the fields walks the code it walked; the wasmcheck
  scenarios pinned with plates (`hit-zones`, `plate-worn`, `material-live`) are the oracle.
- Tests, red before green (the red is the run 48338511561 of the pull request, on its first
  commit, whose walk did
  not read the fields): `crates/gamecraft-sim/tests/it/hit_zones.rs`
  `a_plate_24_cm_wide_covers_10_cm_beside_the_axis_and_leaves_the_flank_open` (at the
  thorax's centre, 1.404 m, where its sphere is 18.9 cm across and the front's quadrant ends
  at 13.4 cm: 10 cm meets the plate, 12.5 cm meets it without a width and the zone with 24 cm,
  15 cm is the flank; 36 cm wraps round to it), `side_plates_with_a_width_cover_the_middle_of_the_flank`
  (15 cm side plates at 1.50 m: 5 cm before the axis the plate, 10 cm the zone, which the
  quadrant covers), `a_high_cut_helmet_stops_a_round_at_the_brow_and_lets_one_to_the_temple_through`
  (`all` from 0.6, the sides from 0.8: the brow at 1.72 m is 0.68 of the head's band; the
  temple from the side at that height goes through to the head and downs; the back keeps
  0.6), `the_same_shots_at_a_plate_with_a_width_and_a_band_per_side_give_the_same_hash`;
  `crates/gamecraft-world/src/tests/hit_zones.rs`
  `a_plate_s_width_and_bands_per_side_are_written_only_when_set_and_read_back` and
  `a_bad_width_or_band_per_side_names_the_field`; the wasmcheck scenario `plate-width` (four
  shots at 10 m: on the plate, beside it, on the helmet, under it).
- Read outside the round's way (2026-12-09, later that day): a reader of a plate's `from` and
  `to` outside this path takes the band of the side it concerns through the same
  `Plate::band`. Validation aside there is one: the fall's boot test (`falls.rs`, `falls.md`,
  *Hit zones*), which read `from` alone. A landing is taken all round the lower end of the
  zone, so `Plate::worn_from_the_lower_end` asks it of every side the plate lies on, and of
  the sole of one `all` around, by the plate's own band there. No hash moved: a plate without
  `bands` is judged as it was, and no example or scenario wears one with.

## As built: ischaemia (2026-12-11)

The open item closed: *Ischaemia* above has the design. The rule is the engine's; the numbers
are a pack's (AGENTS.md rule 16): the engine has no table of how long a limb bears a
tourniquet, only the `ischaemia` block of a zone.

- `gamecraft-world/src/body.rs`: `HitZone.ischaemia` (`Option<Ischaemia>`, written only when
  given), `Ischaemia {suffers_after_s, lost_after_s}` validated field by field against
  `ZONE_ISCHAEMIA_MAX_S` (a day: `limits.rs`), `lost_after_s` at least `suffers_after_s`, and
  the block only on a zone with a `limb`. `When::LimbLost` (`scenario.rs`), the one event
  about a character with no `$who`.
- `gamecraft-sim/src/ischaemia.rs`: `Sim::starve_limbs`, once a tick after the applications
  of the tick are applied: per character with a tourniquet on or a limb starved short of
  lost, the block that starves each limb and one tick of its count; `share_of`, the line in
  whole ticks. `zones.rs`: `Limbs` keeps what the wounds leave a limb (`wound`), the ticks
  without blood, the share and the lost flags apart from the four functions it always had,
  which stay what the simulation uses; `starve` and `feed` write them; `rise_ceiling` counts
  a lost leg. `treat.rs`: a splint is judged on what the wounds leave the limb, and refused
  on a lost one. `EventKind::LimbLost`; `HASH_MARK_ISCHAEMIA` in `Sim::hash_ischaemia`.
- The engine: `ischaemia` and `limbs.lost` in `sim.state` (`play_cmds.rs`), `limb_lost` in
  the triggers, the block in `component.list`.
- Tests, red before green: `crates/gamecraft-world/src/tests/hit_zones.rs` (the round trip,
  a world without the block writing what it did, every refusal naming the field),
  `crates/gamecraft-sim/tests/it/ischaemia.rs` (the arithmetic of 7 above, the wound's
  function kept apart from the ischaemia's, lost for good and a lost leg carrying no weight,
  a junction starving no limb, a character down and alive starving on, the same inputs giving
  the same events and hashes), `crates/gamecraft-engine/tests/it/ischaemia.rs` (the block
  through `entity.add` and `entity.set_component`, `sim.state`, a trigger on `limb_lost`, a
  journal replay to the same hash, every refusal naming the field) and the wasmcheck
  scenario `limb-ischaemia`. No pinned hash of any other scenario moved: the native report
  of the base and of this change are the same scenario for scenario (`treatment-report.md`,
  in the handover briefs).
- **The sources of the numbers, and what is missing.** A tourniquet in time is worth it:
  applied before shock 90 % survived, after it 18 % (Kragh, *Recommended bands*), and the
  Israeli Defence Forces' four years of them went on within 15 minutes in 88 % of 91 cases
  with almost no complications (Lakstein et al., *Tourniquets for hemorrhage control on the
  battlefield: a 4-year accumulated experience*, J Trauma 2003;54(5 Suppl):S221–S225). The
  cost is paid by the one left on: of prehospital tourniquets 10 % to 75.4 % were
  unnecessary, in one setting with long evacuations 75.4 %; under 2 h is low risk, 2 to 6 h
  intermediate, over 6 h a high risk of nonviability, with muscle necrosis from the third
  hour; and conversion is a slow release over 1 to 2 minutes with 2 minutes of direct
  pressure on a dressed wound (Lammers et al., J Trauma Acute Care Surg 2026). Nerve palsy
  is the most prevalent complication (Xacur-Trabulce et al., World J Emerg Surg 2025). In
  Ukraine, 74 casualties with a tourniquet on for 4 hours or more (mean 7.1 ± 2.9 h) all had
  a compartment syndrome, 36.3 % needed a delayed amputation, 70.8 % dialysis and 6.7 %
  died of reperfusion (Lukiianchuk et al., *Morbidity and mortality associated with
  ischemia-reperfusion injury after prolonged tourniquet use*, J Trauma Acute Care Surg
  2025;99(3S):S79–S85). **What the literature does not give is a curve**: no measured
  function of a limb against the time without blood. The engine's straight line between
  `suffers_after_s` and `lost_after_s` is an estimate between the bands; so is losing the
  limb with certainty at `lost_after_s`, where in that Ukrainian series 36.3 % lost the limb
  after a mean of 7 hours and the rest kept it. A pack gives the bands it trusts; the engine
  gives the rule.

## As built: reperfusion (2026-12-11)

The last open item of the ischaemia closed: *Reperfusion* above has the design. The rule is
the engine's; the shape of the block and every number are a pack's, because the literature
gives none.

- `gamecraft-world/src/body.rs`: `Ischaemia.reperfusion` (`Option<Reperfusion>`, written only
  when given), `Reperfusion {above_s, worst_at_s, takes}` with `deny_unknown_fields`,
  validated field by field: `above_s` and `worst_at_s` against `ZONE_ISCHAEMIA_MAX_S` (a day),
  `worst_at_s` at least `above_s`, `takes` above 0 and at most 1. `When::Reperfused`
  (`scenario.rs`), with a `$who` and a `$target`.
- `gamecraft-sim/src/ischaemia.rs`: `Limbs.load` (`zones.rs`), four counts: `carry` while the
  block that starves the limb has a `reperfusion`, `unload` at a release or when the blood is
  back another way; `release_damage`, the closed form; `Sim::reperfuse`, called by
  `finish_treatments` (`treat.rs`) after `untourniquet` and before the `treated` is said: the
  health off, the `down` through `goes_down`, and a character down and alive judged by
  `hit_downed` (`incapacity.rs`), which takes the cause since this change
  (`DeathCause::Reperfusion`; `combat.rs` passes `Damage`). A target the release brought
  down is treated no further in that tick (`treatment_dropped`, `down` or `dead`).
  `EventKind::Reperfused`, `Cause::Reperfusion`; `HASH_MARK_REPERFUSION` in
  `Sim::hash_reperfusion`, written only while any limb carries a load.
- The engine: `reperfusion` in `sim.state` (`play_cmds.rs`), `reperfused` in the triggers,
  the block in `component.list`.
- Tests, red before green: `crates/gamecraft-world/src/tests/hit_zones.rs` (the round trip, a
  block without it writing what it did, every refusal naming the field),
  `crates/gamecraft-sim/tests/it/reperfusion.rs` (the arithmetic of 7 above, the load since
  the blood last came back, two tourniquets on one limb, down and finished, a lost limb
  costing too, a block without `reperfusion` costing nothing, the same inputs twice),
  `crates/gamecraft-engine/tests/it/reperfusion.rs` (the block through `entity.add` and
  `entity.set_component`, `sim.state`, a trigger on `reperfused` with `$who` and `$target`, a
  journal replay to the same hash, every refusal naming the field) and the wasmcheck
  scenario `limb-reperfusion`. No pinned hash of any other scenario moved: the native
  wasmcheck report of this change is the base's for every other scenario.
- **The sources, and what is missing.** Under two hours a tourniquet is safe and its removal
  has minimal systemic metabolic consequences; two to six hours is a risk of ischaemic and
  reperfusion complications that grows, beyond six a significant danger (Weinrauch, Higgs
  and Holley, *Combat tourniquets and the prevention of iatrogenic limb ischaemia in modern
  warfare*, J Mil Veterans' Health 2026, online before print, jmvh.org; Koch, Andersen,
  Barbee et al., *Standardizing tourniquet reassessment and conversion across TCCC tiers:
  TCCC guidelines proposed change 25-2*, J Spec Oper Med 2026;26(1)). At the release the
  blood coming back is cold and acidaemic, with high concentrations of potassium and
  myoglobin, and "immediate hypotension should be anticipated upon limb tourniquet
  conversion, even in the absence of further blood loss" (Weinrauch et al.): so it happens at
  once, and a casualty in shock is the one it fells. In Ukraine, of 74 casualties whose
  tourniquet was on for four hours or more (mean 7.1 h) every limb had a compartment
  syndrome, 70.8 % needed dialysis, 36.3 % a delayed amputation and 6.7 % died, and the
  longer times meant more dialysis and more deaths (Lukiianchuk, Aarabi et al., *Morbidity
  and mortality associated with ischemia-reperfusion injury after prolonged tourniquet use: a
  wartime single-center treatment algorithm*, J Trauma Acute Care Surg 2025;99(3S Suppl
  1):S79–S85, PMID 40492819). TCCC says a conversion that fails does not reset the clock: a
  brief loosening and a re-tightening open no new window. The one dissenting measurement is
  old and from operating theatres: in monkeys and anaesthetised patients "the acidotic
  blood from the ischaemic limb produces little systemic effect" (Klenerman, Biswas, Hulands
  and Rhodes, *Systemic and local effects of the application of a tourniquet*, J Bone Joint
  Surg Br 1980;62-B(3):385–388, doi:10.1302/0301-620X.62B3.7410473): a rested, ventilated
  patient is not a casualty who bled. **What the literature does not give is a dose**: no
  health lost against the time without blood. The engine's shape (nothing, a straight line,
  a ceiling) is a choice and every number is a pack's, to be played with; so is that the
  cost is paid by the health alone and at once.
- **What is not modelled.** Kidney failure over the days after (the dialysis of the series), a
  compartment syndrome, the slow recovery of a limb that is not lost (it has all of what its
  wounds leave it back at once, as before), the minute or two a conversion takes, and a
  treatment of the reperfusion itself: a pack's trigger can give health back on `reperfused`.

## As built: treatment by one key (2026-12-30)

Asked by a game session: the mechanism was there (`sim.input {treat}`, the times, the refusals,
the events), but `treat` needs its `zone`, and a trigger may not run a play command through the
input, so no key, no action and no script could start one. Now `body.treat` stands beside the
input's `treat` as `body.take` stands beside `grab`: a world command a trigger runs inside the
tick, so a pack binds a key to an action and a trigger on that action runs
`body.treat {by: "$who"}`. The same treatment starts, with the same events
(`treating`, `treated`, `treatment_interrupted`, `treatment_dropped`) and the same refusals; the
command's refusals name the command's own parameters (`kind`, `item`, `zone`, `by`).

**A zone or an item left out** is chosen by the simulation, in one place
(`gamecraft_sim::Sim::default_treat`, read by the input, the command and an AI alike):

1. **The zone is the worst wound the kind can treat**, ranked by what the kind mends
   (`TreatmentKind::ranks_by`, beside `applies_to`): a tourniquet and a dressing by what leaves
   the zone now (`ml_per_min` of `sim.state`), a splint by what its limb's wounds leave it
   (`Limbs::wound_function`, the number the named zone judges too: the lowest first, and
   bleeding plays no part). The candidates are the zones the treatment goes on where it has
   work, by the rule the named zone is judged by: a tourniquet where none is on and something
   bleeds, a dressing where something is open to it and no tourniquet is on, a splint on a
   limb that works below the share it raises to and is not lost. So a round through a thigh
   costs that leg its function, whatever it does to the health, and a splint by default goes
   on the leg its wounds cost most. A broken bone is a limb that works at 0 (the break costs
   it all its function at once, `Limbs::fracture`), so it ranks with a leg its wounds spent;
   the first of a tie in the order of the body's zones (until 2026-12-31 this page said a
   broken bone was no wound share and kept its share of 1: it never did, the tie decided;
   *As built: a splint on a broken bone*). A kind that takes no zone (a heal, a
   revive) ignores the rule. Nothing qualifies and the sentence says what the kind
   needed and what the body has ("entity 7 has nothing a tourniquet can treat: no zone a
   tourniquet goes on (limb) bleeds without one on already; its wounds are leg_right at 0 mL/min,
   under a tourniquet"). So a second press goes to the next wound, never to a zone under a
   tourniquet.
2. **The item comes from one search** over the items the treater carries and the zones of the
   target (`Sim::search`): every (item, zone) where the item has work, the zones in the order
   of the body and on each the items in slot order, a zone named limiting the zones. With no
   item and no kind named, **the worst wound comes first**: the worst zone where a carried
   **tourniquet or dressing** has work, by what it bleeds now, is the zone treated (where
   nothing bleeds that one of them treats, **a splint goes on** instead, since 2026-12-31: on
   the limb that works worst below its share, a broken bone included, as in point 1), with a
   tourniquet when a carried one goes on it and it bleeds **heavy**, `HEAVY_BLEED_DOWN_MIN`
   (10): alone it would lose the down share of the blood within ten minutes, counted as a
   wound counts its down tick (175 mL/min for the default body: the 200 mL/min thigh of the
   tests is heavy, 100 is not); any other zone gets a dressing. Where only a tourniquet goes
   on the worst zone and it bleeds light, the dressing goes on the worst zone where one has
   work. So a trunk that gushes gets the dressing before a heavy thigh gets the tourniquet,
   and a second press goes to the thigh; a trunk 1000 open and a thigh at 300 is the test's
   row for it. Of the kind on its zone, the first item in slot order **with work on that
   zone** is the one taken: a dressing for limbs only in the first slot is passed over for a
   torso, and the one in the second slot is taken. With `kind` and no `item`, the first of
   the kind with work on the zone the kind ranks first by what it mends (the most bleeding
   for a tourniquet and a dressing, the lowest function for a splint: the same comparison
   the zone by itself is chosen by). A sentence for what
   has no default: nothing to treat, nothing carried that has work (naming what is
   carried), and a light bleeding with a tourniquet only, which says `kind: "tourniquet"`
   forces one.
3. **A target left out** is the treater itself (self-aid), in the command and in the input.
4. **Determinism.** The defaults are resolved in the simulation from the state at the moment
   of the `treat`, so a treatment by default is the one asked for by name, to the bit: the same
   hash after the command and the same events to the end (`gamecraft-sim`
   `tests/it/treat_defaults.rs`). The defaults are in the hash and in a rollback only through
   the input or the command they came from: a journal keeps `{by, target}` as it was sent, and
   every peer of a session of peers runs the trigger's `body.treat` from the same state.
   `HEAVY_BLEED_DOWN_MIN` is a game's number, not a measured one; a pack cannot change it yet.

**Seen.** The HUD binds `wounds.count`, `wounds.untreated`, `wounds.worst`,
`wounds.worst_ml_per_min`, `wounds.worst_dressed`, `wounds.blood_lost_ml`,
`applying.kind|zone|progress|left_s|target`
(what the player does) and `treating.kind|zone|progress|left_s|by` (what is done to the player),
the numbers of `sim.state` from the simulation's own record (`hud.md`, *Bindings*). Expressions
read the same: `worst_zone(e)`, `worst_bleeding(e)`, `blood_lost(e)`, `wounds(e)`,
`zone_treated(e, "zone")`,
`treating(e)`, `treating_kind(e)`, `treating_zone(e)`, `treating_progress(e)`, `applying(e)`,
`applying_kind(e)`, `applying_zone(e)`, `applying_progress(e)` (`scenarios.md`), and a menu's
`when` is an expression. Triggers wait for `treating` and `treatment_dropped` (new) and
filter `treated`, `treating`, `treatment_interrupted`, `treatment_dropped` and `bleeding`
by `zone`, the four first by `kind` too.

**The network** (`rollback.md`, *Limits and open*): the input's `treat` stays refused in a
session of peers, and the host's `body.treat` is refused by the gate like every command of a
player; a key treats all the same, since the action travels with the record and the trigger runs
the command inside the tick on every peer (`gamecraft-net` `tests/rollback_treat.rs`).

**Not here.** A tourniquet to take off has no default zone (it names the ones that have one on);
a character down and alive gets no default (nothing bleeds: `kind: "heal"` or `"revive"` names
what it needs); the heavy threshold is not a pack's; a game master's command still does not
travel with a tick. The refusal of a press that finds nothing still speaks of the dressing the
rule wanted first (what is carried is named): it does not say that a splint was looked for
and had no work (2026-12-31).

## As built: a splint on a broken bone (2026-12-31)

Found 2026-12-30 by the card *treatment by one key*: with nothing named, a press on a soldier
whose leg a round broke, in a thigh that bled nothing, was refused, though the medic carried a
splint. The rule only looked for work of a tourniquet or a dressing, and nothing bled.

**What was already so.** A break is a state of its own (`Limbs::broken`, hashed under its own
mark) *and* it costs the limb all its function at once (`Limbs::fracture` calls
`Limbs::wound(limb, 1.0)`), so what the wounds leave the limb is 0: a splint named by its
zone, by its item or by its kind had work on a broken leg that bled nothing, and raised it to
its share; the body rose when asked to stand (*A splint*). The page's sentence that a broken
bone was no wound share was wrong: the leg broken and the thigh a gushing round spent were both
at 0, and the body's zone order decided the tie.

**What was not.** Two things, both built here:

1. **The press with nothing named never chose a splint.** Now, where no carried tourniquet or
   dressing has work anywhere (or on the zone named), the rule looks for the work of a carried
   splint, as it does when `kind` is `splint`: the limb that works worst below its share, a
   broken bone included, the first of a tie in the order of the body's zones, and of the
   splints the first in slot order with work there. Bleeding still comes first: a thigh that
   gushes gets its tourniquet, and the press after that, nothing bleeding any more, is the
   splint. A splint without a `function_share` would keep doing what it did (nothing: its share
   is 0), but no document accepts one, so no such item exists.
2. **A splinted broken leg ran and jumped.** The run and the jump were the stance's to allow
   (standing), and a splinted leg stands. Now `Limbs::may_run` says no while a leg's bone is
   broken, splinted or not: the character walks at the leg-wound rule (`1.6 × 0.625 = 1.0 m/s`
   for the default character with one leg splinted to one half), does not jump, and its weapon
   is not lowered by a run. The same `may_run` is asked by the step of a character, by the
   avoidance that foresees it, by the held-back detection that measures its progress and by the
   weapon's gate, so they agree. The throw's charge (`throw.rs`, another card's code) still
   reads the posture's run alone: a splinted leg there is taken to run.

**No hash moved** (`gamecraft-wasmcheck`'s pinned scenarios, native and wasm): the one scenario
that declares a bone, `treat-wounds`, names its zones, never presses with nothing named and
never runs or jumps. No default zone declares a bone.
