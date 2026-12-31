# Sound

Sound as simulation data: what sounds, how loud it is where, when it reaches the ear and who
hears it, and what the window plays of that. The description an agent can read of what is
audible where, and the rule behaviours and triggers act on; the window turns the same events
into sound. Status: step 1, sound as data, built 2026-11-29; step 2, the first playable cut
(when a sound reaches the ear, a blast with its band, the crack of a supersonic round, playback
in the window, the samples a pack gives, softer steps at a slower pace), built 2026-11-30;
step 3, sound as layers (a pack's sound events mixed at play time: random containers, blend by
distance, switch by environment and first person, the HDR window, audio zones), built
2026-12-01; step 4, music and a mixer (buses, ducks and tracks as data of the world, fades,
crossfades), built 2026-12-04 (roadmap M8); step 5, the flyby of a passing round, surfaces for
steps, ambience by weather and place and arrival times in `sound.audible`, built 2026-12-05
(roadmap M8); the engines and tyres of vehicles (*Engines*), built 2026-12-08; step 6, the
tools and the actuators of a machine (*Tools and actuators*), built 2026-12-21 (roadmap M8,
for Spoilbank); a sound that is somebody's voice, taken by side (*A voice*), built 2026-12-30.
Decisions in `decisions.md` (*Sound travels by
level, and only a world that says so hears it*; *A sound reaches an ear when it does, and a shot
is a blast and a crack*; *Sound output: Web Audio in the browser, cpal behind a feature
natively*; *A launcher names its sound event; the crack keeps the shock wave's law; the HDR
window judges a sound by its loudest layer*; *Music is not simulation state; buses, ducks and
tracks are data of the world*; *A voice is taken by side*).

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
  "impact_db": 85,
  "flyby_m": 10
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

The step starts where the character stands, and **names its surface**: the material of what is
under the foot at that moment, an entity's `material` (`MadeOf`) where the foot is on one, else
the terrain's `material`; a probe from 0.5 m above the feet to 2 m below them finds it (the
character's own entity is not a surface). The `heard` event of a step carries it as `surface`
when the world names a material there, and a pack's step event switches on it (*Layers*). How
far the character has gone since its last step is simulation state, hashed only in a world with
settings.

**An impact** is a projectile's `hit`: `impact_db` (85) at 1 m, starting a centimetre off the
surface that was struck, on the side it was struck from (so the surface it came off is not a
solid in its way, but is one for whoever is behind it). Its source is the shooter.

**A splash** is something meeting the surface of a water area going down (`water.md`,
*Splashes*): a round, or a character that lands in it (*The splash*). Its level at 1 m is by
what went in and how fast it went in: 95 dB for a landing at 5 m/s (a step off a ledge) and
75 dB for a round at 300 m/s, 20 dB more per tenfold speed, at most 120 dB. Stated figures for
the first cut, as the crack's and the flyby's are, to be moved by measurements. A round of
900 m/s is 84.5 dB at 1 m and a body that fell 3 m (7.7 m/s) 98.7: a body moves more water
than a round does. It starts where it met the surface, its source is the shooter of the round
or the character that landed, and it **names its surface**: the `material` of the water area
(`MadeOf`), carried by its `heard` event as `surface`, which a pack's `splash.<material>`
event switches on (*Layers*). The one who landed hears their own splash (they are in the
water); the shooter does not hear their round's, as they do not hear its impact.

**At most 128 sounds start in one tick**, in this order: the shots, then the impacts and the
splashes of rounds, then the steps, then the splashes of landings. Later ones are left out and
counted (`Sim::sounds_dropped`). A crack or a flyby is not a
sound that starts: both are heard from the round's flight, and count against the arrivals
waiting (below).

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
  `heard` trigger fires for it. The journal records its position, which is outside the state hash.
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

## The flyby

A round that passes near an ear is heard going by, sub- or supersonic alike: the hiss of its
wake, a swell and a snap, far softer than a crack (100 dB at 1 m from its path for the
reference round against 140) and falling as a line of sources does. The simulation raises a
**flyby**, a `heard` kind of its own, once per round and listener:

- **Who**: a character or the host's ear within `flyby_m` of the path (`sound.set`, 10 m by
  default, 0 to 1000; 0: none). The shooter never hears its own round's.
- **Where and when**: in the stretch of the round's flight where it is nearest the ear. A
  round that is still coming passes later; one that stops before it is nearest never does
  (what is heard then is its impact); an ear behind the muzzle never hears it. The hiss starts
  where the round is nearest and reaches the ear `miss / 343` seconds later: a round of
  900 m/s passing 3 m from an ear 600 m downrange is heard 9 ms after it passes, a breath
  after its crack.
- **`miss_m`**, the closest approach, and **`speed_mps`**, how fast the round went there.
  **`level_db`**: 100 dB at 1 m from the path for the reference round, by calibre and speed as
  a crack's is, less 10 dB per tenfold miss distance (3 dB a doubling: the noise comes from
  the whole of the passing), less the air and the solids of the way from the path to the ear.
- **In the state hash** only where one was raised, and only while its round flies on (*The
  state hash, the journal*). A behaviour does not search towards it, as for a crack; a `heard`
  trigger fires for it as for any `heard`.

```json
{"tick": 42, "event": "heard", "who": 3, "target": 2, "point": [0.0, 1.65, -600.0],
 "kind": "flyby", "level_db": 95.3, "arrive_tick": 42, "arrive_offset_s": 0.0091,
 "distance_m": 3.0, "direction_deg": 90.0, "miss_m": 3.0, "speed_mps": 899.1}
```

## The splash

What meets the surface of water going down is said once as a `splash` event (`water.md`,
*Splashes*): a round on its way, or a character that lands in it faster than 1 m/s. Since
2026-12-08 the event is two more things:

- **A trigger can wait for it**: `{"event": "splash", "who"?, "target"?, "min_speed_mps"?,
  "max_speed_mps"?}` (`control-protocol.md`, `trigger.add`). `who` is the shooter of the round
  or the character that landed, `target` the water area, both by id, name or `tag:<tag>`; the
  speed bounds, metres a second, are how fast it went in there, which tells a landing (a few
  metres a second) from a round (hundreds): `{"event": "splash", "max_speed_mps": 50}` fires
  for a body that falls in and not for a shot into the pond. The bounds are 0 to 100 000, the
  lowest at most the highest, and `$who` and `$target` are the event's, as for a `hit`.
- **It is a sound** in a world with settings: a source of the kind `splash` (*What sounds*),
  heard by every ear its level reaches as any sound is, and listed by `sound.audible` with the
  water's material as its `surface`. A world without settings stays silent there, as for an
  impact.

A splash is not a thing a behaviour searches towards: it is the fall's or the shot's
consequence, as an impact is a shot's (the one who landed hears it, and knows). A `heard`
trigger fires for it as for any `heard`. Nothing of it is in the state hash: the level rule is
the engine's, not a setting, and what is on its way to an ear follows from what started, which
a journal replays. **The window plays** the pack's `splash.<material>` event by the water's
material, else `splash`, else its own made sample (*The samples a pack gives*). The pack's
event is taken as the splash of a landing at 5 m/s: what the simulation heard under that (a
round's, 20 dB below; a slower landing's) is taken off it, as the solids in the way are, and
a faster landing is no boost (*The mix of layers*).

```json
{"tick": 44, "event": "heard", "target": 7, "point": [7.0, 1.0, 0.0],
 "kind": "splash", "level_db": 70.5, "arrive_tick": 44, "arrive_offset_s": 0.0062,
 "distance_m": 25.0, "direction_deg": 0.0, "surface": "lake"}
```

The host's ear, 25 m south of a character (7) that fell from 3 m into a lake: no `who`. The
splash is the landing's, of tick 40; its sound starts with that tick's sounds and reaches the
ear in tick 44.

## The echo of a sound

A thing that is no weapon sounds because a command says so: **`sound.emit`** starts a sound at
an entity, `height_m` over its position (1 m: the feet of a character, so a carried thing
sounds at hand height), of `level_db` at 1 m (0 to 200: a hand bell about 95, a shouted word
85 at arm's length), and names the pack's sound event the window plays (`event`, as a
launcher's `sound_event` names its shot's). It is a **signal**, a kind of its own, heard by
every ear its level reaches as any sound is: the entity's own included, for a character that
rings a bell hears it. A behaviour searches towards it unless it is its own.

**A burst** (`design/burst.md`, 2026-12-31) sounds at its point with the kind `burst`, the level
and the event its data gives, and moves the AI unless it says `ai_hears: false`; the window plays
the event, or a blast of its own. Its fragments make no crack, no flyby and no impact sound. A
round whose card has an `impact` (`design/ballistics.md`, *The data*) sounds where it hits by the
event that card names for the surface, at the world's `impact_db`.

A sound may also start **at a point** (`at` for `entity`, 2026-12-31): the thunder over a hill,
a far door of a house that is only a shape. It is nobody's: its `heard` events have a null
`target`, and every behaviour that hears it searches towards it. With `ai_hears: false`, at a
point or at an entity, no character with a `behaviour` hears the sound or its echo: a sound for
the players and the window, which moves nobody.

With `echo_rays` (0 to 256) the surfaces around it are sought, in that many directions spread
evenly over the sphere (the golden angle turns each from the one before), each up to
`echo_max_m` (30 m): where a ray meets the ground, a road, a shape or a collider box first,
not a character and not the entity itself. Each surface found **reflects** the sound: an
**echo** comes back, 6 dB under the sound (`ECHO_LOSS_DB`: a stated figure, a wall takes some
of what it is hit by) and by the length of its way there and back (a surface 5 m away is heard
29 ms later, 12 dB under the sound at 1 m). The ear the sound came from hears every surface,
along the ray that found it; another ear hears a surface only with a line to it, and the
solids on that line count as for any sound. A surface whose echo the thing itself would not
notice (under `threshold_db`) is none.

What the echo found is data, and it fades:

- **The answer** of `sound.emit` lists the surfaces: where the sound met each (`point`), the
  normal out of it, whose it is (`entity`, null for the ground), how far from the sound, which
  way (`direction_deg`, as a character's rotation) and the level of the echo that comes back
  to the sound. An agent reads the space around a thing as a sonar reads it.
- **`heard` events** of the kind `echo`, one per surface and listener, with the surface as
  their point, the way's length as their distance, and the pack's event as `sound_event`.
- **Shown surfaces** (`Sim::reveals`): each surface is shown until `reveal_s` after the sound
  (3 s; 0: heard and not shown), as a light that fades straight out, in `color` (a pale blue):
  a point light just off the surface, twice as strong for every 10 dB the echo came back over
  the threshold (0.02 cd at 40 dB: the eye is wide open in the dark, and more reads as a lamp)
  and at most 0.5 cd, over 5 m. The window and a picture draw them
  (`WorldRenderer::set_reveals`); the exposure does not meter them, so an echo brightens the
  walls and not the whole picture. Lights within a metre of each other fold into one, and never
  more than 32 are drawn: a ring in a small room finds more surfaces than a cell of the
  renderer holds. At most 512 surfaces are kept, the oldest go.

Nothing of a sound a command started is in the state hash: it follows from the commands, which
a journal replays (`sound.emit` is recorded). It runs while the world plays only, and needs
sound settings. A trigger's `do` may start it (on a pack's action: a bell rung with a button),
a script, a game master or an agent. The command is the engine's and names no thing; a bell,
a chime and what they open are a pack's (`AGENTS.md`, rule 16).

```json
{"command": "sound.emit", "params": {"entity": "Player", "height_m": 1.2, "level_db": 95,
 "event": "bell.ring", "echo_rays": 32, "echo_max_m": 20, "reveal_s": 3}}
{"tick": 12, "entity": 3, "point": [0.0, 1.2, 0.0], "height_m": 1.2, "level_db": 95.0,
 "event": "bell.ring", "shown_until_tick": 192,
 "echoes": [{"point": [-6.0, 2.1, 0.4], "normal": [1.0, 0.0, 0.0], "entity": 7,
             "distance_m": 6.13, "direction_deg": 90.0, "level_db": 56.7}]}
{"tick": 16, "event": "heard", "who": 3, "target": 3, "point": [-6.0, 2.1, 0.4],
 "kind": "echo", "level_db": 56.7, "arrive_tick": 16, "arrive_offset_s": 0.002,
 "distance_m": 12.26, "direction_deg": 90.0, "sound_event": "bell.ring"}
```

## A voice

A bell is a signal, and so was a cry: every behaviour that heard one searched towards it,
friend and foe, so a character that cried out when hit pulled its own side off its post or
off its order. A voice is a sound that is **somebody's**, and is taken by side (2026-12-30;
`decisions.md`, *A voice is taken by side*).

`sound.emit {entity, kind: "voice", level_db, ...}` starts it. Everything of a sound is the
same for a voice as for a signal: the level at the ear, the air, the solids, the arrival, the
echoes, the host's ear, the mix and the window's playback (the pack's event the command
names, else the chime). `entity` is then **a character**, refused else naming `entity`: a
voice is somebody's. The `heard` events say `kind: "voice"` and, as `target`, the character
the voice came from, so a trigger waits for them by both: `{"event": "heard", "kind":
"voice", "target": "tag:mate"}`.

What a behaviour does with it is decided where footsteps already look at sides
(`Sim::note_sound`), by the sides the sight uses (`ai.md`, *Sides*: the same side, or a pair
the world names `friend`; never a name):

- **A friend's voice moves it not at all**: no search, no pause, no alertness, no stress, no
  order lost. It is **remembered**: the brain keeps the last voice of its side it heard, who,
  where it started and in which tick it reached the ear, and `ai.inspect` says it as `voice:
  {entity, name, point, tick}` while it has one (a behaviour with or without the numbers). A
  later behaviour acts on it: a medic that goes to help.
- **Nobody's own**: a character does not go and look for its own cry, also without a side.
- **Anybody else's is taken as a signal is**: an enemy's (a cry gives a place away, which is
  right), and a neutral's too: a character of no side, or of a side the world does not relate
  to the hearer's, as a neutral's step is heard today. A patrol with the numbers remembers it
  as `patrol.noise` and is wary; one without searches towards it.

The voice's source is a character; whether the hearer is a friend is the hearer's side against
the source's, so a player's character (often of no side) cries to everybody, and hears
everybody's cry as a stranger's. What a friend's voice left is state of the simulation, under
a mark of its own and only while some behaviour remembers one (`ai.md`, *The hash*): no world
without a voice hashes otherwise.

```json
{"command": "sound.emit", "params": {"entity": "Hurt", "kind": "voice", "level_db": 85,
 "event": "hurt.groan", "height_m": 1.5}}
{"tick": 6, "event": "heard", "who": 4, "target": 7, "point": [3.0, 1.5, 0.0],
 "kind": "voice", "level_db": 75.5, "arrive_tick": 6, "arrive_offset_s": 0.009,
 "distance_m": 3.0, "direction_deg": 90.0, "sound_event": "hurt.groan"}
{"voice": {"entity": 7, "name": "Hurt", "point": [3.0, 1.5, 0.0], "tick": 6}}
```

The rifleman 4, of the same side as Hurt 7, hears the groan 3 m east, and `ai.inspect` of
the rifleman says the voice; it walks on to where its order sends it. A trigger on
`{"event": "heard", "kind": "voice"}` fires for the groan and for no step, shot or bell.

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
  browser mixes and resamples); natively the default output device through `cpal` behind the opt-in
  cargo feature `native-audio` (on in the release binaries) (a mixer of the window's own: at most 48 samples at once, each
  resampled linearly; the device's `f32`, `i16`, `u16` or `i32` samples), which on Linux needs
  ALSA's development files to compile (`docs/development.md`). A build without it, no device, an unsupported format and every test use a null
  output that keeps what it was asked to play; a device that goes away later is silence. The console says which output the window has.
- **Volume and mute**: `--volume 0..1` and `--mute` on the command line, `M` (the `mute`
  window action, rebindable as any: `controls.md`) while it runs. The sound is never a reason to
  stop: an output that cannot be opened is told once and the window goes on without it.
- **The browser's rule**: a page's audio waits for the user's first click or key press; the
  window asks the context to resume on every press.
- **The listener's own shot**: the simulation gives a shooter no `heard` event of its own
  shot, so the window plays it from the step's `shots` (the muzzle, the time, the launcher's
  count of shots): the listener is then the first person (*The mix of layers*). A pack with
  only the one sample of the first cut plays its near band at the launcher's level at 1 m.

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
- **`step` and `impact`**: one sample each for the whole pack. A step on a surface the pack has no
  `step.<surface>` event for sounds `step` (*Layers*); an impact by a material the pack has no
  event for sounds `impact`.
- **A splash has no entry here**: the engine ships no splash sample, so none is named. A pack
  gives it as the sound events `splash` and `splash.<material>` under `sounds.events`
  (*Layers*, 2026-12-08); a world whose packs give neither sounds the window's own made one.
- **The window's own**: a pack without samples, or without an entry for a sound, sounds the
  window's: a blast with a thump and a burst, a crack as an N-wave with a hiss, a click for a
  step, a thud for an impact and a plop under a spray for a splash, made from noise and sines
  at load, the same on every run.

Samples are assets like any other: each has its licence, author and source in a
`<file>.license.json` beside it (`projects.md`, *Assets*).

**Through a project's packs** (2026-12-06; `projects.md`, *Layering*): a project's sounds are
those of its packs layered in load order. An event, an ambience layer, a blast (by `model`)
and a crack calibre are overridden by id, whole; the step and the impact by being named; a
file's gain by its path; what a later pack does not name stays, in the order of first
appearance. Every file is read from the pack that has it last in load order, as a model is,
and a pack may name only a file it has or one a pack it depends on has: one in none is an
error of `project.open` naming the file, the field that names it and the packs searched
(`` `assets/sounds/amb_rain.wav` (sounds.ambience[0].files[0]) is in none of the packs: map,
scenario ``). What the packs name together is held to what one pack may (32 ambience layers,
128 events, 64 blasts, 64 crack calibres). `project.info`'s `sounds` says what they hold, with
the pack that declared each ambience layer. The window makes its bank of the whole
(`Host::sound_files`), and an export carries every pack's sound files (`projects.md`,
*Loading and saving*).

## Layers: the sound events of a pack

A shot is not one file: what Wwise and FMOD call random containers, blend by distance, switch
by environment and HDR audio, a pack writes as data under `sounds.events` of its `pack.json`,
beside the first cut's lists (which stay valid as a one-layer shorthand for a launcher that
names no event). A **launcher names its event** with `sound_event`; the window mixes the
event's layers where the shot is heard. The simulation does not change: no `heard` event, no
hash and no rule moves.

```json
"sounds": {
  "events": {
    "rifle.shot": {
      "loudness_db": 164.1, "environment_from_shooter_beyond_m": 150,
      "layers": [
        {"name": "body_close", "files": ["assets/sounds/m4_body_close_a.wav", "..."],
         "distance_m": [0, 0, 15, 80], "pitch_var": 0.03, "gain_var_db": 1.5},
        {"name": "body_mid", "files": [{"file": "assets/sounds/m4_body_mid_a.wav", "gain_db": 0.3}, "..."],
         "distance_m": [15, 80, 100, 500], "design_m": 30},
        {"name": "mech", "files": ["assets/sounds/m4_mech_a.wav", "..."], "balance_db": -8.9,
         "distance_m": [0, 0, 10, 20], "lowpass_beyond_m": 15},
        {"name": "fp", "files": ["assets/sounds/m4_fp_a.wav", "..."], "balance_db": -13,
         "first_person": "only"},
        {"name": "er_street", "files": ["assets/sounds/er_street_a.wav", "..."],
         "balance_db": -12.8, "environment": ["street", "houses"], "design_m": 10},
        {"name": "tail_close_street", "files": ["assets/sounds/tail_close_street_a.wav", "..."],
         "balance_db": 2.3, "distance_m": [0, 0, 300, 600], "environment": ["street", "houses"],
         "stereo_spread": 0.35, "design_m": 10}
      ]
    },
    "crack.5.56": {"loudness_db": 150.7, "layers": [
      {"name": "crack_veryclose", "files": ["assets/sounds/crack556_veryclose_a.wav", "..."],
       "balance_db": 6, "miss_m": [0, 0, 10, 15]},
      {"name": "air_snap", "files": ["assets/sounds/airsnap_a.wav", "..."], "balance_db": -37.1,
       "miss_m": [0, 0, 10, 15], "chance": 0.6, "gain_var_db": 8},
      {"name": "crack_tail_street", "files": ["assets/sounds/cracktail_street_a.wav", "..."],
       "environment": ["street", "houses"]}
    ]},
    "impact.concrete": {"loudness_db": 163.9, "layers": [
      {"name": "impact_concrete", "files": ["assets/sounds/impact_concrete_1.wav", "..."],
       "distance_m": [0, 0, 50, 60]}]}
  },
  "file_gain_db": {"assets/sounds/er_street_a.wav": 0.5}
}
```

- **An event**: `loudness_db`, its level at 1 m (or, by a law on the miss distance, at 1 m of
  miss distance); `environment_from_shooter_beyond_m` (default 150: beyond it the event's
  environment is the source's zone, *Zones*); `crack_event`, the event of this shot's crack
  (else an event named `crack.<calibre in mm>` within a per cent, else the nearest, else the
  first cut's `sounds.crack`); `level_law`, `{from: "distance" | "miss", exponent}`, left
  out: by the distance for a shot, an impact or a step (1/r: 20 dB per tenfold), by the miss
  distance for a crack (the shock wave's three-quarter power: 15 dB per tenfold). At most 128
  events of 32 layers.
- **A layer**: `name` (unique in its event), `files` (each a path under `assets/` or
  `{file, gain_db}`, the gain undoing the loudness the file was normalised to; a file without
  one takes the pack's `file_gain_db` table, else 0: the file's own gain wins), `balance_db`
  (its level against the event's `loudness_db`), `distance_m` or `miss_m` `[fade-in start,
  whole from, whole to, gone at]`, `first_person` (`only` the listener that made the sound,
  `never` that one), `environment` (the tags it is heard in), `lowpass_beyond_m` and
  `design_m` (where the air's low-pass starts: the later of the two; left out, 1 m), `pitch_var`
  (a share of the rate, either way), `gain_var_db`, `chance` (0 to 1), `stereo_spread` (0 to 1:
  two different files panned at minus and plus this, 3 dB down each, a wide bed).
- **What plays an event**: a blast or the listener's own shot, the launcher's `sound_event`; a
  crack, that event's `crack_event`; an impact, `impact.<material>` by the material of the hit
  the window saw nearest the impact (else `impact`, else the first cut's `sounds.impact`); a
  step, `step.<surface>` by the `surface` of the step's event (the material under the foot:
  `step.stone`, `step.grass`), else `step`; a flyby, the event `flyby`, its layers by `miss_m`
  as a crack's are (a law by the miss distance: 10 dB per tenfold for a flyby, 15 for a crack);
  a splash, `splash.<material>` by the `surface` of its event (the material of the water area:
  `splash.mud`, `splash.lake`), else `splash`, else the window's own sample. A pack's splash
  event is heard as the splash of a landing at 5 m/s: what the simulation heard under its
  `loudness_db` at that distance is taken off it, never a boost.
  Every path is under `assets/` and a `.wav` or an `.ogg`; an unknown field is
  refused as the manifest refuses its own, naming it.

## Zones

An `audio_zone` component on an entity is a volume with an environment:

```json
{"type": "audio_zone", "shape": "box" | "polygon", "size": [x, z],
 "polygon": [[x, z], ...], "height_m": 3, "depth_m": 0, "environment": "street", "priority": 2}
```

- **The volume**: a box of `size` turned by the entity's yaw, or a polygon on the ground with
  its corners in the entity's frame, from `depth_m` below the entity's position to `height_m`
  above it, times the entity's scale. Of the zones holding a point the one with the highest
  `priority` names its environment (the lower entity id on a tie).
- **The environment** is a name as the pack's events tag their layers (`street`, `open`,
  `interior_small`): free text between an engine and a pack. Outside every zone it is the
  world's `audio_environment` entry, which also says how the window mixes: `{"environment":
  "open", "hdr_window_db": 40, "hdr_release_s": 1.0}`, the defaults when left out, written
  only where the world says it (so every other world keeps its file).
- **Who picks by it**: the listener's zone picks the layers of a sound within
  `environment_from_shooter_beyond_m`; beyond it the source's zone does (a distant shot's
  tails come from the canyon it was fired in); a crack's always the listener's (the bullet
  passed there). A layer without tags is heard everywhere.
- **The lookup**: the zones of the world on a grid of 32 m cells, built again when the view
  changed and an entity came or went (or every half second): the environment at a point is
  found in constant time however many zones a city has. Zones are the window's: no character
  reacts to one, no rule reads one and no hash moves. The session asks the same rule of the
  world itself for the ambience (`gamecraft_world::environment_at`: every zone in turn, the
  highest priority holding the point, else the world's default).

## The mix of layers

Per sound reaching the listener the window makes the event's voices, in numbers before any
output is asked (so the schedule is asserted on a null output):

- **Which layers**: by first person (the listener is the shooter: the followed character's own
  shot, or a game master's that took a character over; the game master's free camera is not),
  by environment and by the fade's weight at the listener's distance (or the miss distance).
  A weight of 0 is not played; otherwise the gain is by it, linearly.
- **Chance and variety**: a seeded stream per sound and per layer draws whether a `chance`
  layer plays, which file (never the file of the layer's last play in this event), a second
  file for a `stereo_spread` bed, the rate and the level variance. The seed is of the sound
  itself: the kind, the shooter, the point and the arrival (for an own shot the launcher's
  count of shots), so a replay sounds the same and a burst never repeats.
- **The level at the ear**: `loudness_db + balance_db + the file's gain + the variance - the
  law` (20 × exponent dB per tenfold distance or miss distance, from 1 m), and what the
  simulation knows beyond the law: the solids in the way (its `level_db` less what its own
  rule gives at that distance) and what a suppressor takes (`silences_db`). Then the window's
  compression of *The mix* (from 120 dB up a sample plays whole).
- **The air**: a second-order low-pass at the frequency where ISO 9613-1 (15 °C, 30 % humidity)
  takes 3 dB over the metres beyond the layer's design distance; the world's `air_db_per_km`
  scales the spectrum against its default of 10, and 0 is no air. So a body made through
  300 m of air is filtered only by what lies beyond, and a mechanism `lowpass_beyond_m: 15`
  from 15 m on. The browser's filter is a biquad, the native mixer's two cascaded one-poles:
  the same 3 dB point and 12 dB an octave.
- **The HDR window**: with sound events the loudest sound still sounding sets the
  top of a window, 40 dB by default (`audio_environment.hdr_window_db`); a sound whose
  loudest layer lies more than that under the top is not played (a step under close fire), and
  the top falls back by the window's height in `hdr_release_s` (1 s) once nothing loud sounds.
  A sound holds the top while it sounds, by its envelope in 20 ms blocks: a tail of 2 s keeps
  the window open as it decays. A sound is judged by its loudest layer, and all its layers
  play or none together: the layers of one event are the designer's balance.
- **The voice budget**: at most 48 voices at once; the loudest layers of a
  sound take it first and the quietest are left out. An M4 at 15 rounds a second in a street,
  10 m away, asks 5 voices a shot (the close body, the mechanism, the early reflections and
  two for the tail's bed; 6 with the first-person layer for the shooter): the bodies and the
  mechanisms are over in 0.2 s, but the reflections (0.8 s) and the tails (2 s) pile up to
  about 30 tails and 12 sets of reflections sounding together, past the budget: the
  reflections, the quietest, are what gives. The first cut's one-sample packs play as they
  did, without the window or the budget.

## Music and the mixer

A world mixes through buses, plays music from tracks and ducks one bus under another. All of it
is data of the world's `audio` entry, changed by commands, and the window mixes by it. Built
2026-12-04 (roadmap M8, found by comparing with other engines; `decisions.md`, *Music is not
simulation state; buses, ducks and tracks are data of the world*).

```json
"audio": {
  "buses": [{"name": "ambience", "parent": "music", "volume_db": -6}],
  "music": [{"id": "menu", "files": ["assets/music/menu.ogg"], "loop": true, "volume_db": -3}],
  "ducks": [{"bus": "music", "under": "voice", "amount_db": -12, "attack_s": 0.2, "release_s": 1.0}]
}
```

- **Buses.** Every world has `master`, `effects` (every simulated sound: blasts, cracks, steps,
  impacts), `music`, `ui` and `voice`; a world adds its own under any of them (`audio.bus.add`),
  at most 64, each with `volume_db` (-80 to +12, 0 by default) and `muted`. A bus's gain is its
  chain's: the volumes from it up to `master` added (a bus at -6 dB under one at -6 dB gives
  -12 dB), and silence when any of them is muted; `master` has no parent. A chain ends at
  `master` within 16 buses and never loops; a parent that does not exist, a loop and a chain
  too deep are refused naming the bus. Every sound layer of a pack and every track names its
  bus (`bus`: `effects` and `music` by default); a layer whose bus the world does not have plays
  on `effects`. The engine's buses are not in the document until a command sets one: then the
  document lists it with what was set, and it leaves again when it is back at its defaults.
- **Fades.** `audio.bus.set {bus, volume_db?, muted?, fade_s}`: the document has the new volume
  at once, and the window moves from the level that sounds now to the new one, straight in
  decibels, over `fade_s` (0: at once). A fade under way is where the next one starts; silence
  (-80 dB and below, or a mute) is the floor, and from a mute the fade rises from it.
  `audio.bus.list` shows every bus as the document has it and as it sounds now: `level_db` with
  its fade, `gain_db` of its chain (null while silent), `fade` under way, `ducked_by`.
- **Ducks.** `audio.duck {bus, under, amount_db, attack_s, release_s}` turns `bus` down by
  `amount_db` while a sound plays on `under`: down over `attack_s`, back over `release_s` once
  `under` is silent. The window does it, by what it has scheduled on the buses; the simulation
  knows nothing of it. A pack's `voice` bus (speech, a radio call) under the music is the use:
  the music gives 12 dB while someone speaks.
- **Tracks.** `audio.music` lists tracks (`music.add`): an `id`, `files` under the pack's
  `assets/` (`.wav` or `.ogg` Vorbis, 1 to 64, in the order they play, each with its licence
  record as every asset has), `loop` (true by default), `volume_db` and `bus` (`music` by
  default). The window decodes and plays them whole, however long (a sample for a sound is at
  most ten seconds; a track is not a sample).
- **Playing.** `music.play {track, fade_s = 1}` plays a track from its start and crossfades from
  what plays (equal power: the two gains are the cosine and the sine of the same arc, so half
  way both are at 0.707); `music.stop {fade_s = 1}` fades out, and a play of the track that
  plays changes nothing, so a trigger that fires every tick does not restart it. Both run while
  playing only (a game's music starts with the game), from a trigger's `do`, a script or a game
  master, as the timer commands do. `music.state` is `{time_s, track, position_s, fade}` on the
  session's clock, which is the simulation's ticks while playing and the time a host hands over
  otherwise; `position_s` does not wrap when the window loops a track.
- **Not simulation state.** What plays is a listener's ears, not the world: the session keeps
  it beside its debug drawings and its screen, never in the world, so no state hash moves, no
  journal holds it, undo does not reach it and `sim.stop` keeps it; another document stops it.
  Buses, ducks and tracks are data and hash with the world, as `sound` does.
- **The window** mixes by the session's table (`audio.bus.list`, every frame): each bus's
  own gain (its level with its fade, less the ducks that hold it, times the player's volume)
  and the bus it feeds, so a voice passes through every gain of its chain up to `master`, where
  the output is. Natively a mixer of the window sums the voices into the device's blocks (linear
  resampling, equal-power pan, the air's low-pass, at most 48 sample voices beside the music);
  in the browser every bus is a gain node wired into the bus it feeds, and master's into the
  output. A track is decoded ahead of what plays (two seconds, a bounded piece between frames),
  loops as one stream over its files, and ends when it does not loop.
- **The player's volumes.** `audio.player.set {bus, volume}` (0 to 1) is the player's own
  volume of a bus, what the pause menu's four sliders change (master, music, effects, ui); it
  multiplies the world's volume of the bus. Like what plays, it is the session's mixer's and
  never the world's; the window keeps it in the player's own settings, with the controls (their
  file natively, the page's local storage in the browser), and `--volume` over the saved master.
- Without a sound device, and in every test, the schedule is kept, `audio.bus.list` and
  `music.state` tell it, and nothing waits on a device.

## Ambience

A world's background is not one loop: it is layers that come and go with the weather and with
where the listener stands. A pack names them under `sounds.ambience` of its `pack.json`; the
window plays them; the session says which sound at what share. Built 2026-12-05 (roadmap M8;
`decisions.md`, *Ambience is the pack's and the listener's ears'*, with the mixer's decision of
2026-12-04).

```json
"sounds": {
  "ambience": [
    {"name": "rain", "files": ["assets/sounds/amb_rain_a.wav"], "volume_db": -6,
     "bus": "ambience", "weather": {"rain": [0.2, 0.8]}},
    {"name": "wind", "files": ["assets/sounds/amb_wind_a.wav"],
     "weather": {"wind_speed_mps": [2, 8]}},
    {"name": "birds", "files": ["assets/sounds/amb_birds_a.wav"], "fade_s": 4,
     "weather": {"time_of_day_h": [5, 21]}, "environment": ["open", "street"]},
    {"name": "room", "files": ["assets/sounds/amb_room_a.wav"], "fade_s": 1,
     "environment": ["interior_small", "interior_large"]}
  ]
}
```

- **A layer**: `name` (unique among them), `files` (under `assets/`, `.wav` or `.ogg`, played
  one after another and started again, as a track), `volume_db` (-80 to +12, 0), `bus`
  (`effects` by default, or a pack's own, such as a world's `ambience` bus under `music`),
  `fade_s` (how long it takes to come and to go: 2 by default, 0 to 60), and what it is heard
  in, `weather` and `environment`. A layer that names neither is heard everywhere, always. At
  most 32 layers of 16 files; an unknown field is refused as the manifest refuses its own.
- **By the weather** (`weather`, a pair for each): `rain` and `wind_speed_mps` are `[on_at,
  full_at]`: silent below `on_at`, whole from `full_at`, and between the two the share rises
  straight from 0 to 1 (`rain: [0.2, 0.8]` is half at 0.5). `time_of_day_h` is `[from, to]`,
  the hours of the day the layer is heard in, wrapping past midnight when `to` is the earlier
  (`[21, 5]` is the night); the same hour twice is the whole day. The values are the world's
  environment as it stands while the world plays (`environment.set`, the running clock).
- **By the place** (`environment`): the tags of the audio zones the layer is heard in, and the
  world's default outside them (`open` unless the world says other): a layer tagged `open` and
  `street` falls when the listener enters a zone tagged `interior_small`. The zone is the one
  the listener stands in, by the rule of *Zones*.
- **How it sounds in a place** (`by_environment`, 2026-12-06): per environment tag, the
  volume and the low-pass the layer has where the listener stands in a zone of that
  environment, standing in for the layer's own `volume_db` and for the file as it is:

  ```json
  {"name": "birds", "files": ["assets/sounds/amb_birds_a.wav"], "environment": ["open", "street"],
   "by_environment": {
     "open": {"lowpass_hz": 8000},
     "street": {"volume_db": -9, "lowpass_hz": 2500}
   }}
  ```

  Each tag is one of the layer's `environment` (at most 16 tags); a place names
  `volume_db` (-80 to +12) and/or `lowpass_hz` (20 to 20000), and one naming neither is
  refused. A layer heard outside every zone takes the world's default environment (`open`
  unless it says other), so a place for `open` is the outdoors.
- **The share** of a layer is its conditions' shares one times the other. It is crossfaded:
  a share that changes starts a straight crossfade from where it was over `fade_s`, so the
  rain comes up over two seconds and the birds go out over four as the listener steps indoors.
  A layer is silent until it is first asked for (the window asks every frame: a world's
  ambience comes up when it opens).
- **The session reports**: `audio.ambience.state {at?}` is
  `{time_s, at, environment, weather: {rain, wind_speed_mps, time_of_day_h}, layers: [{name,
  gain, target, bus, volume_db, lowpass_hz, fade_s, fade}], why?}` on the mixer's clock:
  `gain` the share now, `target` where it goes, `fade` the crossfade under way
  (`elapsed_s`, `duration_s`, `remaining_s`; null when none is). `volume_db` is how loud the
  layer is now and `lowpass_hz` the cutoff of its low-pass (null: none): the place's where
  the listener stands (`by_environment`), else the layer's own; they move over `fade_s` with
  the share when the listener crosses into a place, the volume straight in decibels and the
  cutoff in octaves. `at` is where the listener is; left out it is the host's
  ear while that is set (`sim.listen`), else no point is known and the environment is the one
  outside every zone. `why` says so when the host handed over no layer (no pack is open, or
  its `sounds` names no `ambience`).
- **The window plays** each layer whose share is above 0 or on its way up as a bed: a voice
  looping its files on its bus, its gain the volume the state gives times the share and
  through the low-pass it gives (a music voice's filter, retuned as it sweeps), following the
  state every frame; at 0 and going nowhere the voice stops. A file that cannot be read is
  told once.
  The window hands the listener's environment over with the point (from its own grid of zones,
  *The lookup*): a frame never walks the world's entities for it, as a command's ask does.
- **Not simulation state.** The layers are the pack's and what sounds is the listener's ears':
  the host hands the layers to the session as it hands the pack's samples to its bank, the
  crossfades are the session's mixer's, no state hash moves, no journal holds it, and
  `ui.state` does not report it (it has the player's volumes).
- **Every host hands them over** (2026-12-05): the window from its bank when its sound is
  set, the control protocol and MCP from the packs they open (`project.open`: the project's
  packs, layered, so a dependency's layer plays when the root pack does not override it
  (2026-12-06); `file.open`: the chain of the world file's pack, or the manifest an export
  wrote beside it; a world without a pack: none), the sounds the window makes its bank of
  (`Host::sound_files`, each file read from the pack that has it). So `audio.ambience.state`
  answers the same over `gamecraft-cli serve` and `mcp` as in a window, and an agent hears
  the weather change the same way. The page of a web export reads the layered sounds from
  the `pack.json` its marker names (`formats.md`, *A bundled game*).
- Out: a blend of more than one file of a layer at once, and a layer per game state or
  screen. A window that opens another project over its control channel keeps the bank it
  started with: the session then reports the new project's layers and the window tells once
  that it cannot play them.

## Engines

A vehicle is not one sample. Its engine is loops recorded at engine speeds: the two nearest the
engine's speed sound together, crossfaded with equal power and each pitched by the speed over
the one it was recorded at; its tyres are loops by the ground under the wheels and the speed;
around them one-shots: a starter, a shutdown, the clunk of a gear change. The vehicle's
`sound` block names them (`vehicle.add` and `vehicle.set` take it, as a document writes it);
the simulation says how fast the engine turns and what it gives (`vehicle.inspect`'s
`drivetrain`); the session says which loop sounds for the listener, at what share and pitch
(`audio.vehicle.state`); the window follows it. Built 2026-12-08 (vehicle sprint D), on the
mixer's decision of 2026-12-04: nothing of it is in any state hash.

```json
{"type": "vehicle", "wheels": [...], "sound": {
  "engine": {
    "loops": [
      {"rpm": 700, "off_load": "assets/sounds/veh/700_off.wav", "on_load": "assets/sounds/veh/700_on.wav"},
      {"rpm": 1500, "off_load": "assets/sounds/veh/1500_off.wav", "on_load": "assets/sounds/veh/1500_on.wav"},
      {"rpm": 2500, "off_load": "assets/sounds/veh/2500_off.wav"},
      {"rpm": 3500, "on_load": "assets/sounds/veh/3500_on.wav"}
    ],
    "starter": "assets/sounds/veh/starter.wav", "shutdown": "assets/sounds/veh/shutdown.wav",
    "shift": "assets/sounds/veh/shift.wav", "position": [0, 1.1, 0]
  },
  "cabin": {"lowpass_hz": 1500, "volume_db": -3},
  "tyres": [
    {"file": "assets/sounds/veh/tyres_gravel.wav", "surface": "gravel", "full_mps": 12},
    {"file": "assets/sounds/veh/tyres.wav"}
  ]
}}
```

- **The block** (`vehicle.sound`): `engine`, `cabin` and `tyres`, each left out as it is not
  used; `{}` is a vehicle that does not sound. A field that is not the block's is refused
  with the nearest, a number out of its range by the document's check, naming the field all
  the way down (`vehicle.sound.engine.loops[1].rpm`). Every file is a path under `assets/` to
  a `.wav` or an `.ogg`.
- **The engine** (`engine`): `loops`, 1 to 16, each `{"rpm": 100 to 20000}` rising, with its
  file on load (`on_load`: the throttle open, the engine working) and off load (`off_load`:
  idling, overrun), at least one of the two. `level_db` (0 to 12, 100) is the level at 1 m on
  load and `off_load_level_db` (85) off load; a loop's own stand in for them. `fade_s` (0 to
  60, 0.2) is how long the crossfades of the speed and of the load take. `starter`,
  `shutdown` and `shift` are one-shots (`starter_level_db` 95 and `shift_level_db` 88 at 1
  m; the shutdown's the starter's). `start_s` (0 to 10, 1) is how long the loops rise under
  the starter. `position` is where the engine sounds from in the entity's own frame, metres
  from its base (`[0, 1, 0]`): a pack gives it where its model keeps the engine, and the
  emitter follows the vehicle's pose. `start` says who starts it: `driver` (the default: the engine runs from the moment a
  driver sits in the driver's seat until the seat is left; without a driver's seat it never
  starts, and `why` says so) or `run` (from the first tick of a run to its last, whoever
  sits in it). `bus` is `effects` or a world's own.
- **By the speed**: of the loops, the two whose recorded speeds are nearest below and above
  the engine's sound together; the share of each is the cosine and the sine of the quarter
  circle the speed is along between them, so their squares sum to 1 (equal power: at 2000 rpm
  between loops of 1500 and 2500 both are at 0.7071). Each is pitched by the engine's speed
  over its own (1.33 and 0.8 for those two), held within 0.5 and 2. Under the first loop or
  over the last that loop carries the whole share, at its pitch. A vehicle needs a
  `drivetrain` block for its engine to have a speed (`design/vehicle-dynamics.md`, *Step 3*).
- **By the load**: the load is the throttle (0 to 1) while the engine gives a torque or
  nothing, and nothing while it brakes (a closed throttle, the limiter's cut, the cut of a
  shift). It crossfades the on-load and the off-load files of each sounding loop the same
  way, over `fade_s`: off the throttle the off-load loops have taken over within the fade
  time. A loop recorded for one only carries the whole share there.
- **The starter and the stop**: as the engine starts, the loops rise from nothing to whole
  over `start_s` under the starter, which sounds once; as it stops they fall over `fade_s`
  under the shutdown. The gear change sounds once as a shift begins (`shifting` in
  `vehicle.inspect`).
- **The tyres** (`tyres`, up to 16): a loop `file` with the `surface` of the ground under the
  wheels it is heard on (`WheelState::surface`: `gravel`, `asphalt`, `grass`...), or without
  one: heard on every surface no other loop names (at most one such). Its share is the wheels
  on the ground on its surface over all the wheels on the ground, times the speed's share of
  `full_mps` (above 0, at most 100; 15): silent at a standstill, whole from that speed, on
  reverse too. `level_db` (85) at 1 m and `bus` as the engine's.
- **Where it sounds from, and how it reaches the ear**: from `position` at the entity's pose
  (the tyres from the vehicle's base), as every sound does (*When it reaches the ear*): the
  level at the ear by the distance, the air and the solids in the way (the vehicle's own and
  the listener's own are not in the way), from its side by where the listener looks, above
  the world's `threshold_db` or not at all. What is heard left the engine `distance / 343`
  seconds ago: the session keeps four seconds of each engine's speed and load, so a listener
  far away hears the speed and the load of then (the gear and the shift of now).
- **The cabin** (`cabin`): what a listener in a seat of the vehicle hears its engine and its
  tyres through: a low-pass at `lowpass_hz` (20 to 20000, 1500) and a volume in decibels
  (-80 to +12, 0), with no distance and no side between.
- **The session reports**: `audio.vehicle.state {entity?, at?, facing_deg?, seated_in?}` is
  `{time_s, listener, vehicles: [{entity, name, point, distance_m, delay_s, solids, inside,
  cabin, running, rpm, load, gear, shifting, speed_mps, loops: [{kind, file, gain, pitch,
  level_db, lowpass_hz, pan, bus}], cues: [{id, kind, file, at_s, level_db, lowpass_hz, pan,
  bus}], why}], why?}` for one listener: every vehicle of the running world whose component
  has a `sound` block, or `entity` alone. `gain` is a loop's share, 0 to 1 (the crossfades'
  shares multiplied, and nothing while it is not heard), `pitch` its rate, `level_db` its
  level at the ear, `lowpass_hz` the cabin's while `inside`, `pan` -1 left to 1 right. `rpm`
  and `load` are as they reach the ear; `cues` are the one-shots on their way, `at_s` the
  moment each reaches the ear on the simulation's clock. `at` is where the listener is (the
  host's ear while that is set), `facing_deg` where it looks, `seated_in` the vehicle it
  sits in; without a point the shares and the pitches are given and no level, side or filter.
  `why` says why an engine does not sound (no `drivetrain` block; no driver's seat), and at
  the top why nothing does (no simulation is running). The clock is the mixer's; the load's
  fade is counted from the tick the engine's load changed, so an ask that comes late finds it
  under way or over.
- **The window plays** every loop the state lists as a loop voice: the file decoded once and
  looping in memory, its gain the share times the gain of its level at the ear, through the
  cabin's low-pass, from its side, at its pitch, all moved every frame (a voice that is
  silent stays, so it does not start over when the engine is heard again); the one-shots are
  cues when the picture shows them reaching the ear. A file that cannot be read is told once.
- **The files** are the world's, as a music track's: read from the pack that has them among
  the project's assets (`Host::sound_files`), and an export with its assets carries them with
  their licence records; one no pack has is in the export's `missing`, with the vehicle that
  names it.
- **Not simulation state.** The crossfades and the one-shots fired are the session's
  mixer's: nothing of it is hashed, no journal holds it, and a query changes nothing. A
  world with `sound` blocks steps as one without: everything the simulation steps is the
  same. (The state hash is taken of the running world's whole text, so two documents differ
  in it by a `sound` block as by any other field.)
- **Proven without a device**: the oracles are the state's (the two loops at 0.7071, pitched
  1.33 and 0.8, at 2000 rpm between recordings of 1500 and 2500; the off-load takeover within
  the fade time; the cabin's filter from a seat; the hash), and the window's mixer renders
  one engine loop for real through the speaker's own path (`backend.rs`). The tests
  synthesize their loops: no CC0 engine loops are in the repository yet, and a pack's are its
  own to record, with each file's licence, author and source recorded.
- Out: a blend of more than one recording per speed by the load (a loop set per gear), a
  transmission whine, a turbo, brakes, damage to the engine heard, the Doppler of a passing
  vehicle, and reverb.

## Tools and actuators

A machine with a working tool sounds like it. A bucket that cuts is a loop by the soil it
meets and the volume it cuts a second; a dump and a spill are one-shots by the volume that
leaves; an empty bucket or a blade coming to rock it does not cut scrapes. An actuator is the
flow of oil through it by how fast it moves over its rated speed, a strain layer that rises
from a share of its limit toward the stall, and a clunk as it comes to a limit of its joint at
speed. The tool's `sound` block and the `actuator_sound` component name the files
(`tool.add`, `tool.set`, `joint.add` and `joint.set` give them, as a document writes them); the
simulation says what the tool cut, carried, dumped and spilled (`tool.inspect`) and how the
actuator moved and what it carried (`joint.inspect`); the session says which loop sounds for
the listener (`audio.tool.state`, `audio.actuator.state`); the window follows them as it does
a vehicle's. Built 2026-12-21 for Spoilbank, on the engines' model and the mixer's decision
of 2026-12-04: nothing of it is in any state hash.

```json
{"type": "tool", "edge": [[-0.5, 0, -0.5], [0.5, 0, -0.5]], "capacity_m3": 0.6, "sound": {
  "cut": [
    {"file": "assets/sounds/excavator/cut_sand.wav", "soil": "sand"},
    {"file": "assets/sounds/excavator/cut.wav"}
  ],
  "dump": {"file": "assets/sounds/excavator/dump.wav"},
  "spill": {"file": "assets/sounds/excavator/spill.ogg"},
  "scrape": {"file": "assets/sounds/excavator/scrape.wav"}
}}
{"type": "actuator_sound", "loop": {"file": "assets/sounds/excavator/hydraulics.wav"},
 "strain": {"file": "assets/sounds/excavator/relief.wav", "from": 0.5},
 "end_stop": {"file": "assets/sounds/excavator/clunk.wav"}, "fade_s": 0.2}
```

- **The tool's block** (`tool.sound`): `cut`, `dump`, `spill` and `scrape`, each left out as
  it is not used; `{}` is a tool that does not sound. A field that is not the block's is
  refused with the nearest, a number out of its range by the document's check, naming the
  field all the way down (`tool.sound.cut[1].file`, `tool.sound.dump.level_db`). Every file is
  a path under `assets/` to a `.wav` or an `.ogg`. A blade sounds too: its cut and its scrape.
- **The cut** (`cut`, up to 16 loops): each `{file, soil?, full_m3s?, level_db?, bus?}` is
  heard on the soil its `soil` names, as a tyre loop names a surface: the soil under the
  middle of the edge (`tool.inspect` meets: the loose soil lying there, else the firm
  ground's), each soil one loop. One loop may name none and is heard on every soil no other
  loop names. Its share is the volume the edge cuts a second over `full_m3s` (above 0, at
  most 100 m³/s; 0.5: a bucket that fills in two seconds), nothing at a sliver, whole from
  there. Its pitch is the square root of the soil's `cut_resistance_mpa` over 1 MPa (the
  loop's recording's): loose sand of 0.3 MPa plays at 0.55, clay of 4 MPa at 2, held within
  0.5 and 2. `level_db` (85) at 1 m and `bus` as an engine's.
- **The dump, the spill, the scrape**: `dump` sounds once as a load leaves a tool, at the
  first tick a bucket tilted past its dump angle or a body tipped lets go, however long it
  lets go over (half a second, a body's a second); `spill` once as the heap above the walls
  lets go over half a second. Their level is the block's for one cubic metre (`level_db` 95
  and 90 at 1 m) and 10 dB more per tenfold volume, counted from 0.01 to 10 m³: the volume
  the tool held before it let go, and the heap over what its walls hold level. `scrape`
  (`level_db` 80) sounds once as a tool that holds nothing comes to lie in ground that holds
  it and cuts nothing that tick (a bucket on rock, a blade on hard pan), and not again until
  it has left that ground.
- **The actuator's sound** is the `actuator_sound` component of the entity whose `joint` has
  the `actuator`: a joint is a small `Copy` record of numbers, so its sound stands beside it,
  not in it (2026-12-21, while the actuators are being changed). `joint.add` and `joint.set`
  give it as the joint's `sound` and hand it back; `joint.remove` takes it with the joint, an
  actuator taken off takes it with it, and the other body of the joint going does too. `{loop?,
  strain?, end_stop?, fade_s?}`, at least one sound; a joint without an `actuator` cannot
  sound. `loop` (`level_db` 85 at 1 m) is heard by the flow: how fast the joint moves over
  the actuator's rated speed, measured tick by tick, 0 at rest and whole at rated speed (and
  pitched by it); nothing under a twentieth of it, as a joint's motor creeps the last
  fraction of a degree to its target. Over the last half second of its stroke at its rated
  speed the valve closes: the flow tapers to nothing as the drive comes within that of its
  target, and at its target it flows nothing, however its load makes it hunt about it. A
  stalled drive's oil still flows, so its flow is whole; a drive that came upon its stop
  with the order into it standing has made its stroke, and flows nothing, whatever the
  stop's spring does to it. `strain`
  (`level_db` 80 at 1 m at the stall) is heard by what the drive carries of its limit (the
  torque or force of the last step over `max_torque_nm` or `max_force_n`): nothing under
  `from` (0 to 1, 0.5), rising straight from there to whole at the stall. `fade_s` (0 to 60,
  0.2) is how long the flow and the strain take to follow what the drive does: each tick they
  close the tick's share of what is left, and are there within half a percent. `end_stop`
  (`level_db` 95) is a one-shot as the drive comes upon a limit of its joint (within two
  ticks' travel at its rated speed) at a tenth of that speed or more, this tick or the one
  before: once an arrival. The arrival is kept while the drive is at the limit or ordered
  into it (its target at the limit or beyond), so a stop that throws the drive back and
  sees it return is no second arrival; ordered off the stop, and off it, it arrives again.
  Every `bus` is `effects` or a world's own.
- **Where it sounds from, and how it reaches the ear**: a tool from the middle of its edge, an
  actuator from its joint's anchor, both at the entity's pose, as every sound does (*When it
  reaches the ear*): the level at the ear by the distance, the air and the solids in the way,
  the machine's own parts aside (every body its chain of joints hangs from), from its side by
  where the listener looks, above the world's `threshold_db` or not at all. What is heard left
  the tool or the actuator `distance / 343` seconds ago: the session keeps four seconds of
  each one's readings.
- **The session reports**: `audio.tool.state {entity?, at?, facing_deg?, seated_in?}` is
  `{time_s, listener, tools: [{entity, name, kind, point, distance_m, delay_s, solids,
  cut_m3s, resistance_mpa, soil, load_m3, loops: [{kind, file, gain, pitch, level_db, pan,
  bus}], cues: [{id, kind, file, at_s, level_db, pan, bus}], why}], why?}`: every tool of the
  running world whose component has a `sound` block, or `entity` alone. `cut_m3s`,
  `resistance_mpa` and `soil` are what the edge cuts and meets as they reach the ear,
  `load_m3` what it holds now; `loops` is the one cut loop heard (nothing while it cuts
  nothing); `cues` the one-shots on their way (`dump`, `spill`, `scrape`). `audio.actuator.state`
  takes the same parameters and is `{time_s, listener, actuators: [{entity, name, point,
  distance_m, delay_s, solids, flow, strain, stalled, position, target, loops: [{kind:
  `loop` or `strain`, ...}], cues: [{id, kind: `end_stop`, ...}]}], why?}`. `gain`, `pitch`,
  `level_db`, `pan`, `at_s`, the listener's parameters and `why` are as the vehicles'
  (*Engines*).
- **Not simulation state.** Which loop sounds, the one-shots fired and the fades are the
  session's mixer's: nothing of it is hashed, no journal holds it, and a query changes
  nothing. A machine with `sound` blocks steps as one without: everything the simulation
  steps is the same. (The state hash is taken of the running world's whole text, so two
  documents differ in it by a `sound` block as by any other field.)
- **Proven without a device**: the oracles are the state's (a digging bucket sounds its
  sand loop at the sand's pitch while it cuts and nothing before; its dump is one cue for
  one dump; a drive's flow is whole while it moves at its rated speed and nothing at rest; a
  laden arm's strain layer is heard, an empty one's is not; one clunk for one arrival at a
  limit; the hash) and closed forms (the share by the rate, the pitch by the resistance, the
  level by the volume, the strain from `from`). The tests name files no pack has: no CC0
  excavator recordings are in the repository yet, and a pack's are its own to record, with
  each file's licence, author and source recorded; until then a pack may synthesize its
  loops as the tests of *Engines* do.
- Out: a blend of more than one recording per soil, the engine's note changing under the
  load a tool puts on it (the vehicle's `sound` block does not hear the tool), the track's
  and the hydraulic pump's own loops (a pack gives a pump as a loop on the head's own
  actuator), the rattle of an empty bucket on hard ground, soil landing as its own sound.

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
  stepped), `point` where the sound started, `kind` one of `blast` (a shot), `crack`, `flyby`,
  `footstep`, `impact`, `splash`, `signal`, `burst`, `echo`, and `level_db` the level at its ear; in a world
  with settings also when
  it arrived, from how far and from where (*When it reaches the ear*), a crack's and a flyby's
  `miss_m` (*The crack*, *The flyby*), a flyby's `speed_mps`, and a step's `surface`, the
  material under the foot, or a splash's, the material of its water area. In a world without
  settings the event is `{who, target, point}` for a shot only, as it always was. Within a tick's events the
  arrivals come last, in the order they arrived. A `heard` trigger fires for each of a
  character's; `who` and `target` filter as before (`control-protocol.md`), and never for the
  host's ear.
- **Behaviours** react as they did to a shot: a behaviour that is not fighting searches
  towards where the sound started. It goes looking for the steps of a character of another
  team, or of no team; the steps of its own team it lets pass (it knows where its own people
  walk), and an impact or a splash, which are a shot's or a fall's consequence, do not move
  it.
- **For agents.** `sound.audible {at: [x, y, z], radius?, at_tick?}` lists what a listener at
  `at` would notice, with when it reaches `at`: the kind, the source, the point, the tick it
  started, the distance, the direction (degrees as a character's `rotation_y_deg`), how many
  solids the line crosses, the level at `at`, `arrive_tick` and `arrive_offset_s` (as a `heard`
  event's), and a step's or a splash's `surface`. Left out `at_tick`: the sounds the last 60
  ticks started, in the order they started, with when each will arrive. With `at_tick`: the sounds that reach
  `at` within 60 ticks either side of it, in the order they arrive, from every sound still on
  its way (a shot 686 m away arrives two seconds later, at the 120th tick after its own); the
  answer then has `at_tick`, `from_tick` and `to_tick`. A sound stays listed until it has
  reached every ear that could notice it in the open (at most 30 seconds: a 200 dB shot, in
  air that takes nothing, to 100 000 km), so an arrival can be asked for after the fact. It is the same rule the characters
  hear by. `world.inspect` shows the settings (`sound`, null without any).

## The state hash, the journal

How far each character has gone towards its next step is part of the state hash, under its own
mark, only in a world with settings: a world without them hashes as it did, always. A
splash's sound is the engine's rule, not a setting: it adds nothing to any hash. The flybys
raised are too, under their own mark: which round, which listeners, and only while that round
flies on after it passed them, so a world where no round passes near a listener hashes as it
did (the host's ear's flyby is nobody's). What is audible (what `sound.audible` keeps) is not
hashed: it follows from what was started, which a journal replays. `sound.set` on a running
world is a recorded world command, like any other. A vehicle's `sound` block, a tool's and an
`actuator_sound` component are the document's and hashed with it; which of their loops sound,
at what share and pitch, is the listener's ears' and the session's mixer's, like the
ambience: no hash moves and no journal holds it (*Engines*, *Tools and actuators*).

## What is left out

Out: a blend by the angle to the muzzle (a shot is louder ahead of it: the far body's design
carries it); the interior of a room by its size (two layers tagged alike, `interior`, play
together: tag a zone `interior_small` or `interior_large` until a zone says its room);
reverb sends; bands of frequency in the simulation's level, so that the air takes more from a
suppressed shot's highs than from a rifle's lows; wind and weather bending the sound that
travels (the ambience follows the weather; a shot does not); ear protection and a threshold
per character; a `heard` trigger that names the kind; a head-related transfer function (the
pan is left and right only, nothing ahead against behind); sample loading from a project in
the browser (the page has no pack to read them from yet). Music: a position
within a track (the window's clock only), a track per game state or screen, a seamless join
between two files of one track (they play one after another), and a stream of a file longer
than the memory wants (a track is decoded whole). `heard` events for
steps grow with the walkers times the listeners within earshot: a crowd of thirty runners is
some thirty events a tick, and each now waits a few ticks on its way. The native mixer's
low-pass has no ear-checked test on a real device yet (`decisions.md`, *Native sound output:
opt-in for development builds*).
