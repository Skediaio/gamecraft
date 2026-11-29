# Projectiles, ballistics, damage and simple behaviour

The mechanisms prototype P2 (a skirmish: a small map, one rifle, a few enemies) needs. Status:
built 2026-11-18 (see *As built*); cover in vegetation, the range a moving target is seen at
and the flash of a shot were added 2026-11-28 (see *Cover in vegetation*). The rifle, its cartridge and the enemies are pack data; everything here
names no weapon (AGENTS.md rule 16).

## Projectiles

A projectile is a point mass flown by the simulation, not an entity of the document: it lives
only while playing, it is part of the state hash, and `sim.state` lists the ones in flight.

- **Launcher** component on any entity: `launcher {muzzle_velocity_mps, mass_kg, ballistic_coefficient (G7, kg/m2 form: mass / (form factor x reference area)), dispersion_mrad, rate_s, magazine, reload_s, damage_per_joule, muzzle_height_m, sight_height_m?, zero_m?}`.
  A pack fills it in for a rifle, a bow, a thrown stone or a mortar; the last two are its sight
  (below). Firing is an input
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
- **Hits**: the segment flown in a substep is tested against the terrain, every shape and every
  character (a capsule from feet to head; the ones near the segment are found through the cells
  of the tick, see *As built*). The first hit ends the flight and produces a `hit`
  event `{projectile, shooter, target?, point, normal, speed_mps, energy_j}`; a projectile that
  falls below the ground, leaves the terrain by more than its size or flies longer than
  `max_flight_s` ends without one.

Oracles of the flight (`crates/gamecraft-sim/tests/ballistics.rs`): in a vacuum (density 0) the
flight is the closed-form parabola; with drag and no wind the drop and the time of flight at
100 m steps match a published G7 table for one documented reference projectile within tolerances
stated in the test; the M855 round falls below 2,500 and 1,900 ft/s where a published trade study
says (within 5 m); the drop of a level bore at 300 m is 67.5 cm for the M855 at 922 m/s and
115 cm for the 7.62x39 M43 at 718 m/s; a crosswind drifts the shot downwind, more at longer
range; a shot fired straight up comes down; same seed, same hash.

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
hash.

## Health and damage

`health {max, current, armor}`: a hit takes `energy_j * damage_per_joule - armor` (at least 0)
from `current`. Reaching 0 produces a `down` event and the character stops taking input. What
"down" means for a game (respawn, lose, a body that can be looted) is the pack's triggers.

## Perception and behaviour

Enough for enemies that patrol and react; navigation proper is M7.

- **Seeing**: a character sees another when it is within its range, within its field of view,
  and `query.line_of_sight` from eye to eye (or to the chest) is clear. The range shrinks with
  the light (night, sun elevation), with mist and rain (the same extinction the renderer uses
  for its fog, so what a player cannot see in the picture an enemy cannot see either) and with
  the leaves along the line; a moving target is seen farther, and for a while after its shot a
  shooter is seen whatever the leaves (*Cover in vegetation*, below).
- **Hearing**: a shot produces a `heard` event for every character within a range that falls
  with distance.
- **Behaviour** component: `behaviour {mode: "idle" | "patrol" | "guard", route: [[x, z], ...], team, engage_range_m, aim_error_mrad, reaction_s}`.
  A small state machine run by the simulation: patrol walks the route; on seeing a character
  of another team it turns, waits its reaction time and fires at it with its aim error; on
  hearing a shot it turns towards the sound and searches there; it returns to its route when
  it has seen nothing for a while. Its decisions are made from the same input records a player
  uses, so an agent can take over any enemy by sending input.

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
visibility = exp(-sum over the crowns the line crosses of density * length inside)
seen when distance <= range * motion * visibility        (the eye line or the chest line)
motion = 1 still;  1 + 0.5 * min(speed / walk_speed, 2) when the target moves
range = min(view_range * light, visibility of the air)   (as above)
```

- **The seer's own bush hides little of what it sees outward.** A line that starts inside a
  crown does not count its first metre (`OWN_CROWN_FREE_M`) inside *that* crown. A character
  half a metre inside a bush sees out as if it stood in the open, and is seen from outside only
  within the share of the seer's range the half metre of leaves leaves. A line that starts
  outside every crown counts every leaf: a hedge between two characters hides both ways.
- **Movement shows.** A target faster than 0.05 m/s (`MOVING_SPEED_MPS`) is seen farther: 1.5
  times as far at its walking speed and twice from its running speed on, linear in between
  (`MOTION_RANGE_FACTOR`), the same shares by which it shoots worse when it moves.
- **A prone target in grass is seen less** because the lines to its eyes (0.33 m up, ahead of
  its feet) and to its chest lie in the tufts, where a standing character's lie above them:
  geometry alone, so on bare ground the posture hides nothing.
- **A shot shows the shooter.** For 2.0 s (`REVEAL_S`) after a shot of its launcher the shooter
  is seen within 300 m (`REVEAL_RANGE_M`, and no farther than the mist and the rain let one
  see) wherever the line is clear and the target is in the field of view: the flash, whatever
  the light and the leaves. `gm.overview` and `gm.sight` say `revealed`. It is not in the state
  hash: it follows from the shots, which the journal replays.

How thick the leaves are, per metre, by kind of plant (`species.list` says it of every species,
`leaf_density_per_m`, with where its crown begins, `crown_base_m`):

| kind | density (1/m) | half the visibility gone after | what it hides |
|---|---|---|---|
| tree | 0.8 | 0.87 m | a crown from 3 m up: whoever is looked down on through it |
| conifer | 1.5 | 0.46 m | a dense canopy; the mountain pine a cover 1.5 m high |
| palm | 0.5 | 1.39 m | little: open fronds, high up |
| shrub | 4 | 0.17 m | a character inside it or behind it |
| hedge | 6 | 0.12 m | everyone behind it, both ways |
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

Not yet: a density of a single plant (a sparse hedge) other than its kind's; the season (a
deciduous crown out of leaf); what the wind does to the leaves; `query.raycast`, which reports
a hit, not the leaves along its way.

## Open

- Penetration of thin shapes, ricochets, materials (later, with physics, M4).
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
  night (sun at or below -12 degrees) and 1 by day (+6 degrees and above), linear between;
  since 2026-11-28 also times what the leaves along the line leave of it, and 1.5 to 2 times
  for a target that moves (*Cover in vegetation*).
- Wind is given at 10 m above the ground and follows a logarithmic profile with a roughness
  length of 0.03 m.
- Every shape stops a shot, solid or not; a shooter cannot hit itself in the first 0.25 s; the
  shooter's own motion is not added to the projectile.
- The ray maths lives in `gamecraft-sim/src/ray.rs`, shared by projectiles, sight and the
  engine's `query.raycast` and `query.line_of_sight`.
- **Who a substep tests.** Characters move every tick, so the static spatial index does not
  hold them. Once per tick that flies a projectile, the simulation lists them by cell
  (`gamecraft_sim::cells`): each character's capsule as its posture puts it that tick, in every
  cell of an 8 m grid over the ground plane that the capsule's footprint touches (grown by a
  centimetre, so rounding at a cell line never leaves a character out). A substep's segment
  visits only the cells its ground projection crosses (a grid walk) and tests the capsules in
  them; a cell also knows the heights its characters reach, so a shot over their heads tests
  none. The hit is the one a walk over every character gave: the candidates come in id order,
  through the same capsule test and the same choice (the nearest, ties to the lowest id).
  `Sim::set_character_lookup` with `Walk` brings the walk back as the reference: the battle
  oracle of `tests/projectile_cells.rs` plays a seeded fight both ways and compares every hit,
  every `down` and the hash of every tick. Before this (2026-11-29) every substep of every
  round walked every character and computed its capsule again: at 200 rounds in flight over
  1000 characters that was 1600 x 1000 capsule tests a tick and 374 ms per tick (release, the
  build server); with the cells it is 0.08 capsules per substep and 2.6 ms per tick
  (`Sim::character_tests` counts them). What still walks the characters once per tick, not per
  substep: hearing (once per shot) and a character with a behaviour looking for an enemy.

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
