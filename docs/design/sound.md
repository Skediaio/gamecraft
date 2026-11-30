# Sound

Sound as simulation data: what sounds, how loud it is where, when it reaches the ear and who
hears it, and what the window plays of that. The description an agent can read of what is
audible where, and the rule behaviours and triggers act on; the window turns the same events
into sound. Status: step 1, sound as data, built 2026-11-29; step 2, the first playable cut
(when a sound reaches the ear, a blast with its band, the crack of a supersonic round, playback
in the window, the samples a pack gives, softer steps at a slower pace), built 2026-11-30
(roadmap M8). Decisions in `decisions.md` (*Sound travels by level, and only a world that says
so hears it*; *A sound reaches an ear when it does, and a shot is a blast and a crack*;
*Sound output: Web Audio in the browser, cpal behind a feature natively*).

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

**The pace** (`stance.md`, *The pace*): a standing character at its walking speed or slower, and
a crouched one, step softer as it goes slower by the pace of its input: the stance's level less
`20 log10(pace)`, 6 dB at half the walking speed and 12 dB at a quarter. The run above the
walking speed keeps its level, and a prone body its own. A character made slower by anything
else (wading, a wall) steps as loudly: only the pace counts. So a crouched character at half
pace is 44 dB at 1 m, which a standing ear 1.65 m up does not hear: creep up close.

The step starts where the character stands. How far it has gone since its last step is
simulation state, hashed only in a world with settings.

**An impact** is a projectile's `hit`: `impact_db` (85) at 1 m, starting a centimetre off the
surface that was struck, on the side it was struck from (so the surface it came off is not a
solid in its way, but is one for whoever is behind it). Its source is the shooter.

**At most 128 sounds start in one tick**, in this order: the shots, then the impacts, then the
steps. Later ones are left out and counted (`Sim::sounds_dropped`). A crack is not a sound that
starts: it is heard from the round's flight, and counts against the arrivals waiting (below).

## When it reaches the ear

Sound travels at **343 m/s** (air of 20 °C; a stated figure, as the rest of the rule is). In a
world with settings a `heard` event is given out when the sound reaches the ear, not when it
starts: a rifle shot 686 m away is heard two seconds later, at the 120th tick after the shot's,
and the event says so:

```json
{"tick": 121, "event": "heard", "who": 3, "target": 2, "point": [0, 1.5, 0],
 "kind": "blast", "level_db": 97.4, "arrive_tick": 121, "arrive_offset_s": 0.0166,
 "distance_m": 686.0, "direction_deg": 180.0, "distance_band": "far"}
```

- **When a sound starts**: with the tick a step's events are stamped with (the round of a shot
  flies from there, at age 0), and now for `sim.fire` between two ticks. It arrives
  `distance / 343` seconds later: `arrive_tick` is the tick during which it arrived (the tick of
  the event) and `arrive_offset_s` how far into that tick, from 0 at its start to a whole tick
  (16.7 ms) at its end.
- **`distance_m`**: from where the sound started to the ear. **`direction_deg`**: where it
  started as seen from the ear, degrees counter-clockwise from north as a character's
  `rotation_y_deg` (90 west); absent when the ear is at the point itself.
- **`distance_band`** (a blast): `near` within 50 m, `middle` within 500 m, `far` beyond: three
  samples per launcher for a pack. 500 m is the launcher's default `sound_range_m`, beyond which
  a world without settings hears nothing.
- **The host's ear**: `sim.listen {at: [x, y, z]}` puts a listener without a body at a point; it
  hears what a character there would, in `heard` events without a `who`. The window uses it
  while it follows nobody (the game master's camera, the framing view). `at: null` takes it
  away. The ear is nobody's: nothing sounds from it, no behaviour acts on what it hears, no
  `heard` trigger fires for it, it is in no state hash and in no journal.
- **Who hears, and when**: a character that went down, or left the world, before the sound
  reached it hears nothing; the shooter still never hears its own shot, nobody their own steps.
  A behaviour reacts when the event comes, at the arrival.
- **What waits**: at most 100 000 sounds are on their way to ears with the events waiting
  (`MAX_PENDING_EVENTS`); one that does not fit is dropped and counted like an event
  (`dropped_events`). What is on its way is not part of the state hash: it follows from the
  shots and the flight, which a journal replays. In a tick's events the arrivals come last, in
  the order they arrived.

A world without settings hears a shot as it is made, within `sound_range_m`, and its events
have none of these fields: the event, the file and the hashes are what they always were.

## The crack

A round faster than sound trails a shock wave, a cone whose surface makes the Mach angle
`asin(c / v)` with the path. An ear the cone sweeps over hears a **crack**: a short, sharp
snap, coming from above and beside, long before the muzzle report when the shooter is far. The
simulation finds it from the round's flight, tick by tick, for every character and the host's
ear:

- **Who**: a round at or above the speed of sound at the stretch of flight (`v > 343 m/s`
  there); a subsonic round gives none, and a round that went subsonic before it passed gives
  none. An ear within **50 m** of the path (`CRACK_CUTOFF_M`): farther, the crack is lost in
  what else there is to hear. The shooter never hears its own round's crack.
- **Where it comes from**: the point of the path where the cone through the ear left it, before
  the closest approach by `miss * c / sqrt(v^2 - c^2)` metres (2 m for a round of 900 m/s
  passing 5 m away). It is the point whose sound reaches the ear first, which is also where the
  round's speed away from the ear grows past the speed of sound: a flight sweeps each ear once,
  in one tick's stretch of it.
- **When it reaches the ear**: the time the round passed that point plus the cone's way to the
  ear (`miss * v / c` metres). A round of 900 m/s passing 5 m from an ear 600 m downrange is
  heard 13 ms after it passes, 0.68 s after the shot; its blast arrives at 1.75 s.
- **`miss_m`**: how far the round passed from the ear at its closest. **`distance_m`**: from
  the point the crack came from. **`level_db`**: an engineering rule for the first cut, to be
  moved by measurements: 140 dB at 1 m from the path for a 5.56 mm round at Mach 2.6, plus
  15 dB per tenfold calibre and 20 dB per tenfold speed (a 7.62 at 800 m/s: 141), less 15 dB
  per tenfold miss distance (a shock wave's pressure falls with the three-quarter power of the
  distance: 129.5 dB at 5 m, 120 at 20 m), less the air and the solids of the crack's way as
  for any sound. A launcher that names no `diameter_mm` has the calibre of its round's mass
  (35.5 mm per cube root of a kilogram: 5.56 at 4 g, 7.62 at 9.5 g).
- A crack is the shot's consequence, like an impact: a behaviour does not search towards it
  (the blast was heard or was not), and a `heard` trigger fires for it as for any `heard`.

```json
{"tick": 42, "event": "heard", "who": 3, "target": 2, "point": [0.0, 1.66, -597.94],
 "kind": "crack", "level_db": 129.5, "arrive_tick": 42, "arrive_offset_s": 0.0138,
 "distance_m": 5.41, "direction_deg": 112.4, "miss_m": 5.0}
```

## Playback

The window plays what its listener hears: the followed character's `heard` events, or the host's
ear's while it follows nobody. Each becomes a cue: the sample a pack gives for it (below), at
the level, from its direction, played when the picture shows it reaching the ear. None of it is
part of any state hash, and the simulation never knows a device.

- **The mix**: the simulation's levels run from 40 to 160 dB, 120 a speaker does not have. The
  window compresses them: the level's distance from 120 dB times 0.6 is the gain in decibels,
  so 40 dB is -48 dB, a walking step -36 dB, an impact at arm's length (85) -21 dB, and from
  120 dB up a sample plays whole. A sound's direction against where the listener looks is a pan
  between the left and the right ear (equal power); the distance is in the level already.
- **Timing**: the window steps one tick at a time and interpolates the picture between the last
  two. A sound's clock is the picture's time: a cue plays when the picture reaches the moment
  the sound arrived, within a tick. Nothing waits for a device: a cue that is already past plays
  at once.
- **Where the sound comes out**: in the browser Web Audio (through `web-sys`: a buffer per
  sample, a source, a gain and a stereo panner per cue, started on the context's clock; the
  browser mixes and resamples); natively the default output device through `cpal` behind the
  cargo feature `native-audio` (a mixer of the window's own: at most 48 samples at once, each
  resampled linearly), which on Linux needs ALSA's development files to compile and is opt-in
  as the gamepad is. A build without it, and every test, uses a null output that keeps what it
  was asked to play. The console says which output the window has.
- **Volume and mute**: `--volume 0..1` and `--mute` on the command line, `M` (the `mute`
  window action, rebindable as any: `controls.md`) while it runs. The sound is never a reason to
  stop: an output that cannot be opened is told once and the window goes on without it.
- **The browser's rule**: a page's audio waits for the user's first click or key press; the
  window asks the context to resume on every press.

## The samples a pack gives

A pack names its samples in its `pack.json`, under `sounds` (an optional key: a pack without
it keeps its file). Every path is under the pack's `assets/` and is a `.wav` (PCM of 8, 16, 24
or 32 bits, or floats) or an `.ogg` (Vorbis): both are decoded by the window, on every target.
A file that cannot be read is told once and the window's own sample sounds in its place.

```json
"sounds": {
  "blast": [
    {"model": "assets/models/weapons/m4.glb",
     "near": "assets/sounds/m4/blast_near.wav", "middle": "assets/sounds/m4/blast_middle.ogg",
     "far": "assets/sounds/m4/blast_far.ogg"},
    {"near": "assets/sounds/shot_near.wav", "middle": "assets/sounds/shot_middle.wav",
     "far": "assets/sounds/shot_far.wav"}
  ],
  "crack": [
    {"diameter_mm": 5.56, "samples": [
      {"miss_m": 1, "file": "assets/sounds/556/crack_1m.wav"},
      {"miss_m": 5, "file": "assets/sounds/556/crack_5m.wav"},
      {"miss_m": 20, "file": "assets/sounds/556/crack_20m.wav"},
      {"miss_m": 50, "file": "assets/sounds/556/crack_50m.wav"}]},
    {"samples": [{"miss_m": 5, "file": "assets/sounds/crack.wav"}]}
  ],
  "step": "assets/sounds/step_gravel.wav",
  "impact": "assets/sounds/impact_dirt.wav"
}
```

- **`blast`**: per weapon, the launcher's weapon being the first model mounted on a character's
  own model (`held-weapon.md`) or a launcher's own model when it is no character. A `heard`
  event of kind `blast` picks the entry of that model, else the entry without a `model`, and
  the sample of its `distance_band`.
- **`crack`**: per calibre (`diameter_mm`, or the calibre from the mass). A crack picks the
  entry of its calibre (within a per cent), else the entry without one, else the nearest
  calibre's; and of it the sample whose `miss_m` is nearest to the crack's as a ratio. Four
  miss distances cover the cutoff of 50 m well (1, 5, 20, 50).
- **`step` and `impact`**: one sample each for the whole pack, until surfaces and materials
  have their own.
- **The window's own**: a pack without samples, or without an entry for a sound, sounds the
  window's: a blast with a thump and a burst, a crack as an N-wave with a hiss, a click for a
  step and a thud for an impact, made from noise and sines at load, the same on every run.

Samples are assets like any other: each has its licence, author and source in a
`<file>.license.json` beside it (`projects.md`, *Assets*).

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
  stepped), `point` where the sound started, `kind` one of `blast` (a shot), `crack`, `footstep`,
  `impact`, and `level_db` the level at its ear; in a world with settings also when it arrived,
  from how far and from where (*When it reaches the ear*). In a world without settings the
  event is `{who, target, point}` for a shot only, as it always was. Within a tick's events the
  arrivals come last, in the order they arrived. A `heard` trigger fires for each of a
  character's; `who` and `target` filter as before (`control-protocol.md`), and never for the
  host's ear.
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

Playback in the window is a first cut (*Playback*): the flyby (the hiss of a round passing, its
own sample by miss distance), impacts by material and echo come later, and the design stays
open for them: a `heard` event's kind and fields take a new kind, and a pack's `sounds` a new
list. Also out: surfaces and materials (gravel against grass, a wall's loss by what it is made
of); bands of frequency, so that the air takes more from a suppressed shot's highs than from a
rifle's lows; wind and weather bending the sound; what a room does to it; ear protection and a
threshold per character; a `heard` trigger that names the kind; a head-related transfer
function (the pan is left and right only, nothing ahead against behind); steps and impacts by
surface; sample loading from a project in the browser (the page has no pack to read them from
yet); `sound.audible` by arrival time (it lists what started in the last second). `heard`
events for steps grow with the walkers times the listeners within earshot: a crowd of thirty
runners is some thirty events a tick, and each now waits a few ticks on its way.
