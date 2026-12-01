# The world clock

A world has a date and a time that run while it plays; the sun, the moon and the stars follow
from the clock and the map's place on Earth. Status: built 2026-11-30 (`decisions.md`, *A world
has a clock only when it has a date*). The renderer does not draw the moon or the stars yet:
VisionCraft v21 (`set_moon`, `set_stars`, `set_ambient_floor`) is not tagged.

## The clock in the document

`environment` has four fields more, all with a default and all written only when they are not
the default, so a world that says nothing about them keeps its file text byte for byte:

| Field | Meaning | Range, default |
|---|---|---|
| `date` | a Gregorian date, `YYYY-MM-DD` | 0001-01-01 to 9999-12-31; absent |
| `longitude_deg` | where the map is on Earth, east positive | -180 to 180; 0 |
| `utc_offset_h` | the time zone `time_of_day_h` is given in, hours ahead of UTC | -12 to 14; 0 |
| `time_scale` | game seconds per real second while the world plays | 0 to 3600; 1 (0 freezes) |

`time_of_day_h` stays the local time: local solar time without a date, the clock time of the
time zone with one. **The date wins over `day_of_year`**: with a date the day of the year is what
the date gives, `environment.set` and `clock.set` write it, and the simulation keeps it current
when the date rolls over.

**A world without a date is the world of before.** Its sun is the one it always had (Cooper's
declination of the day of the year and the hour angle of the local solar time), to the bit; its
time stands still while it plays; nothing of the clock is written into its file or its hash
(`tests/clock_cmds.rs` of the engine pins the text and the hash of a document of before, and
`cargo xtask wasm-hash` every pinned scenario). Its moon and stars are computed anyway, from a
nominal instant: the day of the year read as one of the year 2000 (a leap year) and the time as
UT.

## What runs

The clock runs while the world plays **when the world has a date, or a `time_scale` other than
1** (`Environment::clock_runs`). In every other world nothing moves.

- Each tick moves the time by `1/60 s * time_scale`. The clock is whole ticks of game time
  counted from where it was set: `now = base + round((tick - set_tick) * time_scale)`, one
  multiplication and one rounding, never a sum of rounded steps. So sixty ticks at 60 are a
  minute to the bit, and 6000 ticks in one call equal 600 calls of 10.
- Midnight rolls the date, as the calendar says (29 February of a leap year, 31 December into
  1 January). A clock without a date wraps the time of day at 24 and keeps the day of the year.
- At the last second of 9999-12-31 the clock stops: it never overflows and never writes a date
  that does not exist.
- The time lives where everything already reads it: the running world's `environment`. The
  simulation writes `time_of_day_h` at the end of every tick and the date (with the day of the
  year) when the day changes. So perception (how far one sees at night), the sun of a picture,
  `world.inspect`, `gm.overview`'s weather and `sim.state` show the running time without any
  plumbing of their own. The window's picture follows the clock in steps of one minute of game
  time (`gamecraft-render`, `picture_key`): the sun, the sky and the water are set again when
  the minute of the clock changes, not every frame (the sun moves a quarter of a degree in a
  minute); a world without a running clock is set again only when its environment is changed,
  as before.
- `clock.set {date?, time_of_day_h?, time_scale?}` is a World command: on the document it is one
  undo step; while playing it changes the running world, the journal records it with its tick,
  and a game master sends it like any other command. A change of the running world that moves
  the date, the time or the time scale sets the clock to the new time at that tick and it runs
  on from there; any other change (a wall added, the weather) leaves the clock running. A new
  time scale alone does not move the time.
- `sim.stop {keep: true}` makes the time it stopped at the document's.

Commands: `clock.set`, and `environment.set {date, longitude_deg, utc_offset_h, time_scale}`
(`control-protocol.md`). `sim.state` has `clock: {date, time_of_day_h, time_scale}`; the answers
of `clock.set` and `environment.set`, and `world.inspect`, have the sun, the moon (`azimuth_deg`,
`elevation_deg`, `direction`, `above_horizon`, `illuminated`, `waxing`, `phase_angle_deg`) and
`sidereal_deg`.

## What is hashed

The state hash writes the clock **only where it runs**: `HASH_MARK_CLOCK`, then `now` as whole
ticks since 1970-01-01 00:00 local time (an `i64`). Nothing is written for a world without a
clock, so every world made before the clock hashes as it did: the golden hash of
`gamecraft-sim`'s `determinism.rs`, the pinned hashes of `gamecraft-wasmcheck` (checked natively
and in wasm by `cargo xtask wasm-hash`) and the pinned engine tests do not move.

Two plays of one dated world that differ only in their clock give other hashes at the same tick
(`tests/clock.rs` of the simulation: a clock set back to the document's time against one that ran
on), and the same history gives the same hash, also through a journal with `clock.set` in it.
The static hash (the running world's text) carries the environment as it was at the last
take-over, as it did before.

## The sky

All of it is in `gamecraft-world/src/sky.rs`: pure functions of the moment, through
`gamecraft_math::Portable`, so the same instant gives the same angles on every platform. No
dependency; `cargo deny check` is unchanged. `ATTRIBUTION.md` has the sources.

**The sun** (`solar`): the NOAA Global Monitoring Laboratory's *General Solar Position
Calculations*: the geometric mean longitude and anomaly, the equation of the centre, the apparent
longitude, the declination with the corrected obliquity, and the equation of time; the hour angle
follows from the true solar time (clock time, equation of time, four minutes per degree of
longitude east, less the time zone). The elevation is geometric (no refraction). Measured against
JPL Horizons (below): within 0.01 degree.

**The moon** (`lunar`): the lunar orbit of Duffett-Smith's *Practical Astronomy with your
Calculator*, in the shape of John Walker's public-domain `moontool.c` (release 2.5): mean
elements from 1980 January 0.0, the evection, the annual equation and a correction term that move
the anomaly the equation of the centre is taken of, the variation, the sun's eccentricity on the
node. The parallax is taken off in the equatorial frame (a spherical Earth of radius 6378.14 km,
the observer at `sea_level_m`). Measured against JPL Horizons over 2003 to 2006, every fifth day:
mean 0.12 degree, worst 0.20 degree in the sky. The illuminated fraction `(1 - cos elongation)/2`
is within 0.3 % of Horizons's over two lunations; the instants of new and full moon within about
half an hour. `waxing` when the moon's ecliptic longitude is 0 to 180 degrees east of the sun's;
`phase_angle_deg` is the angle sun-moon-earth (0 full, 180 new).

*Schlyter's method* ("How to compute planetary positions") was prototyped first, exactly as
published, and refused: against the same Horizons sample its mean error was 1.1 degrees and its
worst 3.9 degrees, although its page promises one to two arc minutes. Meeus's 60-term tables
(chapter 47) were not typed from memory.

**The stars** (`gmst_deg`): the local mean sidereal time, Meeus's 12.4 (within 0.001 degree of
the worked example 12.a), plus the longitude. A star of right ascension `ra` stands at hour angle
`sidereal_rotation - ra`.

## The reference numbers

JPL Horizons (`https://ssd.jpl.nasa.gov/api/horizons.api`), solar system model DE441, queried on
2026-11-30: `COMMAND='10'` (the sun) or `'301'` (the moon), `EPHEM_TYPE='OBSERVER'`,
`CENTER='c@399'` with `SITE_COORD='43.78,33.35,0.05'` (the desert site) or `'4.35,50.85,0.1'`
(Brussels), `QUANTITIES='1,2,9,10,19,20,24,30'`, airless apparent places. The azimuth and
elevation are the topocentric apparent right ascension and declination turned by the
hour-angle formula with Meeus's mean sidereal time; the illuminated fraction and the
sun-moon-earth angle are the geocentric ones (`CENTER='500@399'`). The tests are in
`gamecraft-world/src/tests/clock.rs`.

| When (local) | Sun az, el | Moon az, el | Lit | Sun-moon-earth |
|---|---|---|---|---|
| Desert site (33.35 N, 43.78 E, UTC+3), 2004-11-08 22:00 | 297.368, -60.520 | 28.309, -49.800 | 17.39 % | 130.70 |
| Desert site, 2004-11-09 03:00 | 81.148, -44.138 | 88.455, 1.098 | 15.74 % | 133.24 |
| Brussels (50.85 N, 4.35 E, UTC+2), 2004-06-21 12:00 | 133.851, 55.960 | | | |

Topocentric right ascension and declination as Horizons gave them: sun 224.24909/-16.83400 and
224.46139/-16.89365, moon 179.22910/3.14101 and 182.21789/1.89454 (desert site), sun
90.39315/23.43901 (Brussels). For the phase: the full moon of the eclipse 2004-10-28 03:00 UT
99.999 % lit, new moon 2004-11-12 14:11 UT 0.021 % lit and 178.34 degrees, 2004-11-17 20:00 UT
34.38 % lit and 108.21 degrees, waxing. The night of 8 to 9 November 2004 had a waning crescent
that set in the afternoon and rose in the east before dawn.

## Not yet

- Drawing it: the moon's disc and light, the stars turning with `sidereal_rotation` and the
  ambient floor of a moonlit night wait for VisionCraft v21.
- Refraction of the sun at the horizon (0.57 degree at the horizon, 0.14 at 10 degrees).
- A time zone by name (`Europe/Brussels`) with its daylight saving time, instead of a fixed
  `utc_offset_h`.
