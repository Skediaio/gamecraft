# Sound

Sound as simulation data: what sounds, how loud it is where, and who hears it. No audio is
played: this is the description an agent can read of what is audible where, and the rule
behaviours and triggers act on. Status: built 2026-11-29 (roadmap M8, step 1). Decisions in
`decisions.md` (*Sound travels by level, and only a world that says so hears it*).

## Two rules, and which one a world gets

A world **without `sound` settings** hears as every world did before: a shot is heard by every
character that is not the shooter, is not down and has its eyes within the launcher's
`sound_range_m` of the muzzle. Nothing else sounds. Its file, its hashes and its events are what
they always were.

A world **with `sound` settings** hears everything by level: a character hears a sound when
the level at its ear is above the threshold. `sound.set` gives the settings (the defaults where
none were), changes the fields given, and takes them away with `enabled: false`; on a running
world it acts at once. In the file the settings are one `sound` object, written last and only
where a field is not its default, so `"sound": {}` is the defaults:

```json
"sound": {
  "threshold_db": 40, "air_db_per_km": 10, "solid_db": 6,
  "footstep": {"stride_m": 0.75, "walk_db": 60, "run_db": 75, "crouch_db": 50, "prone_db": 45},
  "impact_db": 85
}
```

## What sounds

Every sound has a kind, a source (who caused it), a point (where it started) and a level at
1 metre, in decibels of sound pressure (dB SPL, peak).

**A shot** starts at the muzzle. Its level is the launcher's `sound_db`, else
`Launcher::DEFAULT_SHOT_DB`, 160, less what every attachment of the launcher's entity silences
(`silences_db`, at every level of the mount tree), never below 0. The figures a pack chooses
are its own; indicative peaks at 1 m from an unplugged barrel:

| Cartridge | dB at 1 m |
|---|---|
| .22 LR, rifle | 128 |
| 9 × 19 mm, pistol | 160 |
| 5.56 × 45 mm, 508 mm barrel | 160 |
| 7.62 × 39 mm | 163 |
| 7.62 × 51 mm | 165 |
| 12 gauge | 160 |
| .50 BMG | 175 |

A suppressor takes 20 to 35 dB off (a mount's `silences_db`, 0 to 60): the engine's default
mount silences nothing, and a pack's suppressor asset is a model on the muzzle socket with the
figure set by `attachment.add` or `attachment.set`. A launcher's `sound_db` is written only
when set; `sound_range_m` stays what it was for worlds without settings.

**A step** is taken by a character on the ground every `stride_m` of its way (0.75 m), counted
from the speed it goes (the wanted speed of its body: wading counts slower, a wall that holds
it back does not stop its steps). A character in the air makes no step. The level is by how
upright the body is and how fast it goes (`stance.md`):

| Posture | At 1 m |
|---|---|
| standing, at its walking speed or slower | `walk_db`, 60 |
| standing, at its running speed (`run_db`, 75); between the two speeds in proportion | 60 to 75 |
| crouched (it does not run) | `crouch_db`, 50 |
| prone | `prone_db`, 45 |

The step starts where the character stands. How far it has gone since its last step is
simulation state, hashed only in a world with settings.

**An impact** is a projectile's `hit`: `impact_db` (85) at 1 m, starting a centimetre off the
surface that was struck, on the side it was struck from (so the surface it came off is not a
solid in its way, but is one for whoever is behind it). Its source is the shooter.

**At most 128 sounds start in one tick**, in this order: the shots, then the impacts, then the
steps. Later ones are left out and counted (`Sim::sounds_dropped`).

## How it travels

```text
level(r) = L1 - 20 log10(max(r, 1 m)) - a r / 1000 - n s
```

- `L1`: the level at 1 m.
- `20 log10(r)`: spherical spreading, 6 dB less per doubling of the distance. Below 1 m the
  level is the one at 1 m.
- `a`: what the air takes, decibels per kilometre (`air_db_per_km`, 10). ISO 961-1 gives about
  1 dB/km at 125 Hz, 5 at 500 Hz, 20 at 1 kHz and 80 at 4 kHz for 10 °C and 50 % humidity; a
  shot's energy lies mostly below a kilohertz, so one stated figure stands in until sound has
  bands.
- `n`: the solids the straight line from the sound to the ear passes through, each entity once
  (a `shape` with `solid`, a model with `solid` and a collider: what blocks a character), and
  the terrain once where the line dips into it; `s` is what one takes off (`solid_db`, 6). The
  candidates come through the spatial index, as a ray's do; the sound's own entity and the
  listener's own are not solids in the way. One value for every solid until solids have
  materials.
- A character hears the sound when the level at its ear, where its posture puts its eye, is
  above `threshold_db` (40: the ambience of a quiet night). The shooter never hears its own
  shot or its impact, nobody hears their own steps, and a character that is down hears nothing.

Every number is `f64` with `+ - * /`, `sqrt` and `log10` through `gamecraft_math::Portable`:
the same bits on every platform (`gamecraft-wasmcheck`'s `sound-heard` scenario).

**What the defaults let be heard** (in the open, no solid in the way):

| Sound | Level at 1 m | Noticed to about |
|---|---|---|
| a rifle shot | 160 dB | 4.7 km |
| the same with a suppressor of 25 dB | 135 dB | 2.7 km |
| a running step | 75 dB | 56 m |
| a walking step | 60 dB | 10 m |
| a crouched step | 50 dB | 3 m |
| a crawl | 45 dB | 1.8 m |
| an impact | 85 dB | 180 m |

A solid costs 6 dB at every distance. How much distance that is depends on how fast the level
falls there: where the air counts for nothing (a step's tens of metres) 6 dB is half the
distance, to within a quarter of a per cent (a doubling is 6.02 dB); at the 4.7 km of a rifle's
range the level falls by only 0.012 dB per metre, and a wall takes about 500 m of it.

## Who hears

- **Events.** Every character that hears a sound gets a `heard` event `{who, target, point,
  kind, level_db}`: `who` the listener, `target` the source (the shooter, the character that
  stepped), `point` where the sound started, `kind` one of `shot`, `footstep`, `impact`, and
  `level_db` the level at its ear. In a world without settings the event is `{who, target,
  point}` for a shot only, as it always was. In the events of a tick the `heard` of the shots
  come first (shots in id order of the shooter), then each `hit` and its `down` followed by the
  `heard` of the impact, then the `heard` of the steps. A `heard` trigger fires for each of
  them; `who` and `target` filter as before (`control-protocol.md`).
- **Behaviours** react as they did to a shot: a behaviour that is not fighting searches
  towards where the sound started. It goes looking for the steps of a character of another
  team, or of no team; the steps of its own team it lets pass (it knows where its own people
  walk), and an impact, which is a shot's consequence, does not move it.
- **For agents.** `sound.audible {at: [x, y, z], radius?}` lists the sounds of the last 60
  ticks that a listener at `at` would notice now, in the order they started: the kind, the
  source, the point, the distance, the direction (degrees as a character's `rotation_y_deg`),
  how many solids the line crosses and the level at `at`. It is the same rule the characters
  hear by. `world.inspect` shows the settings (`sound`, null without any).

## The state hash, the journal

How far each character has gone towards its next step is part of the state hash, under its own
mark, only in a world with settings: a world without them hashes as it did, always. What is
audible (the last 60 ticks) is not hashed: it follows from what was started, which a journal
replays. `sound.set` on a running world is a recorded world command, like any other.

## What is left out

Playback (a later step of M8, and a dependency); surfaces and materials (gravel against grass,
a wall's loss by what it is made of); bands of frequency, so that the air takes more from a
suppressed shot's highs than from a rifle's lows; wind and weather bending the sound; what a
room does to it; ear protection and a threshold per character; a `heard` trigger that names the
kind. `heard` events for steps grow with the walkers times the listeners within earshot: a
crowd of thirty runners is some thirty events a tick.
