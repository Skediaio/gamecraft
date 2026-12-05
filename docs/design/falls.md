# Falls

What a landing costs a character with health. Status: built 2026-11-29, from the owner's play
test in a real-place map (a jump off a building cost nothing; realism comes first). Decision
in `decisions.md` (*A landing hurts by its impact speed: three constants of the engine, not a
setting of the world*). Damage by projectiles is `ballistics.md`, *Health and damage*.

## The rule

A character that falls lands in the tick its feet reach the ground, at the vertical speed `v`
it has at the end of that tick, in metres per second downwards. A character with a `health`
loses, by that speed alone:

| landing speed `v` | drop (`v^2 / (2 g)`) | what it costs |
|---|---|---|
| up to `FALL_SAFE_MPS` 6 | 1.8 m | nothing, and no event: a jump, a table, a wall |
| 6 to `FALL_DOWN_MPS` 11.5 | 1.8 to 6.7 m | `FALL_DAMAGE_PER_MPS` * (`v` - 6): 18.18 health per m/s, 100 at 11.5, so a character with the default health is down |
| 6 to `FALL_FATAL_MPS` 16, a character with more health | up to 13 m | the same line on past 100, until its health is used up |
| from `FALL_FATAL_MPS` 16 | 13 m and more | all of it, whatever its health: down at once |

The line does not stop at 11.5 m/s: a character with more health than the default 100 loses the
same as a soldier there (about 119 at 8 m) and goes down when its health is used up, or at 16 m/s
whichever comes first. Nobody walks away from four storeys.

The loss is taken as a hit takes it (`ballistics.md`): from `current`, never below 0; `armor`
does not count, a vest stops no landing. Health 0 is `down`, as after a hit: the character
stops, takes no input, and a pack's triggers decide what being down means; with its `health`'s
`incapacitation` block on it is down and alive on a clock, as after a hit
(`ballistics.md`, *Down, revive and die*). A character without
a `health` (the examples) falls as it did: nothing is hurt.

The three speeds are constants of the engine, `gamecraft_sim::falls`: `FALL_SAFE_MPS`,
`FALL_DOWN_MPS` and `FALL_FATAL_MPS`, with `FALL_DAMAGE_PER_MPS` = 100 over the span from the
safe to the down speed. The document says nothing about a fall: every world has the same rule,
every existing file text is unchanged, and a world in which nobody lands faster than 6 m/s
hashes as it did (health was in the state hash already, and is only written by a landing that
hurts).

## The speed

`v` is the vertical speed at the end of the tick in which the feet reach the ground. The
movement integrates gravity with semi-implicit Euler (the velocity first, then the position),
so for a drop of `h` metres from rest `v` is the closed form `sqrt(2 g h)` within half a tick of
gravity (0.08 m/s) either way: a test holds it to that, not to the closed form itself.

- **A jump** on level ground: the default `jump_speed_mps` 4.5 lands at 4.5 to 4.7 m/s. Nothing.
  A jump is the first that hurts when it lands about 0.8 m lower than it left, at 6 m/s.
- **Ground is ground**, wherever it is: the terrain, the top of a solid box or cylinder (a
  roof, a wall), a step. The 4 m drop onto a roof costs the 4 m drop.
- **Following the ground down is not a fall**: a grounded character follows a drop of at most
  `STEP_HEIGHT_M` per tick (a slope, stairs) without landing; one that walks off a ledge higher
  than that falls from the next tick on and lands at the speed of that fall.
- **Down already**: a character that is down and lands again loses nothing more and gives no
  event.

The orders of magnitude, from public sources (the line is a game's, not a clinic's):

- **6 m/s, 1.8 m**: the landing of a military round canopy, 19 to 23 ft/s for the T-10C (USMC,
  *Static Line Parachuting Techniques and Training*, MCWP 3-15.7), which trained paratroopers
  take on their feet jump after jump: a landing nobody feels.
- **11.5 m/s, 6.7 m (22 ft), two storeys of a flat-roofed house**: the field-triage line of
  2011. An adult who fell more than 20 ft, "one story = 10 feet", went to a trauma centre (ACS
  and CDC, *Guidelines for Field Triage of Injured Patients*); the National Guideline of 2021
  lowered it to 10 ft (3 m, 7.7 m/s here: hurt, about a third of the health) for all ages.
- **16 m/s, 13 m (43 ft), four storeys**: the LD50 of a vertical fall as the trauma literature
  has long cited it, four storeys; the authors who re-examined it note that earlier studies
  had no survivor from six storeys (Smith, Amberger and Edwards, *Trauma*, 2017).
- The owner's brief (2026-11-29): nothing below about 6 m/s, down at 11 to 12 m/s (a 6 to 7 m
  drop), at once from about 16 m/s.

## The event

Every landing that took health gives `{tick, event: "fall", who, speed_mps, damage}`: who
landed, how fast, and what it lost (never more than it had). A fall that used up the health
gives `down` too, as a hit does, with `who` and `target` both the character: a trigger on
`down` fires for a fall as it does for a shot. The events of a tick come in this order: the
scenario's (enter, leave, interact, time, timer), then the landings in id order of the
characters, then the shots (`heard`, `hit`, `down`). A character that a landing downs does not
fire in that tick: the landings are applied before the launchers fire.

There is no trigger on `fall` itself yet (*Open*): a host or an agent reads it from the events
of `sim.step`.

## As built (2026-11-29)

- `gamecraft-sim/src/falls.rs`: the four constants and what a landing takes (`lost`), pure
  functions of the speed and the health.
- `motion.rs`: `Surroundings::step` answers a `Stepped` (the state, and `landing_mps` when the
  character landed in that tick). `Sim::step` collects the landings and applies them
  (`Sim::landed`) before the launchers fire.
- Tests (`crates/gamecraft-sim/tests/falls.rs`): drops of 1.5 m, 4 m, 8 m and 20 m onto flat
  ground (nothing, hurt, down, down at once); a jump on flat ground, repeated, hurts nobody; a
  soldier running off a 7 m roof is down; landing on a roof counts; no health, no event; down
  already, no event; `armor` does not count; ten times a soldier's health survives 8 m and not
  20 m; the same run twice gives the same hash every tick; the event is about `who` alone.
- `gamecraft-wasmcheck`, scenario `hurting-fall`: four soldiers dropped from 1.5, 4, 8 and 20 m,
  the state hash every second for three seconds, the `fall` and `down` events and the health at
  the end hashed as JSON: the same bits natively and in the browser.

## A platformer's jump

Built 2026-12-05 for the platformer example (`examples/skyllop`, *Versatile engine*). A
character jumps as it always did: a grounded character with `jump` gets `jump_speed_mps`
upwards, under the world's gravity, and `jump` held jumps again whenever it stands. For a game
of running and leaping that is not enough: a press a moment after the edge is a fall, a tap
and a held button jump alike, and a floaty fall slows the game down. So a `character` may carry
a **`jump` block**, data of the pack, and nothing else changes:

| Field | Allowed values | Left out |
|---|---|---|
| `coyote_ticks` | 0 to 60 | 0: a jump only while grounded |
| `rise_gravity_mps2` | 0.1 to 200 | the world's gravity (9.81) |
| `fall_gravity_mps2` | 0.1 to 200 | the world's gravity |

- **The grace** (`coyote_ticks`, *coyote time*): a press of `jump` within that many ticks after
  the feet left the ground by walking off an edge still jumps, once; a jump spends the grace,
  so it is never a second jump in the air. The simulation counts the ticks off the ground for a
  character that has a grace (`gamecraft_sim::Body::off_ground_ticks`); the count is 0 on the
  ground and is part of the state hash only while it is not 0.
- **A rise let go**: while the body rises with the button not held it slows by
  `rise_gravity_mps2`; with the button held it rises under the world's gravity, as any jump
  does. So a tap is a short hop and a held button the whole jump, and how high depends on when
  the player lets go.
- **A fall**: while the body falls it speeds up by `fall_gravity_mps2`. A fall faster than the
  rise is the usual tuning of a platformer: the jump reads as one arc, and the character is
  back on its feet sooner.

**Nothing counts without the block.** A character without it, with an empty block, or with
gravities alone (no grace) moves as it did before, to the bit, and its state hash is the one it
always had: the grace's count exists only for a character with a grace above 0, and a gravity
left out is the world's own number in the same operation.

**Closed forms** (`crates/gamecraft-sim/tests/it/jump.rs`). The movement is semi-implicit Euler
(the velocity first), so after `k` ticks of a held jump `v_k = v0 - k g dt` and the height is
`dt (k v0 - g dt k (k+1) / 2)`; the rise ends at the last `k` with `v_k` above 0, and the jump
lands on the first tick where the place is not above the ground (`2 v0 / (g dt) - 1`, rounded
up). A fall from rest of `h` metres under `g_f` lands after the first `j` with
`h - g_f dt² j (j+1) / 2` not above 0. The tests hold the simulation to these, a tap below
four tenths of the held jump, the fall under its own gravity shorter than under the world's,
and a press `coyote_ticks - 1` ticks after the edge a jump, `coyote_ticks` ticks after it none.

## Open

- **Hit zones.** When a character has hit zones (plates, tissue; `ballistics.md`, the
  research's step 3), a landing puts its damage on the legs: each leg's zone takes the fall's
  damage, capped by the zone and by the health, with the boots' armour of that zone the only
  one that counts against it; from the fatal speed the head takes it too, which is what "down
  at once" then means. `Sim::landed` is the one place to ask for it.
- **A trigger on `fall`**: `when` `{"event": "fall", "who"?}`, five small edits (`When::Fall`,
  its match in the engine's triggers, `trigger.add`'s text, this document and the protocol's).
- **Water** does not soften a landing yet: deep water is ground under the surface.
- **What a hurt leg does** to walking (a limp, a stance) is a pack's, on a `fall` trigger.
