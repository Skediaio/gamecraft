# Falls

What a landing costs a character with health. Status: built 2026-11-29, from the owner's play
test in a real-place map (a jump off a building cost nothing; realism comes first); water and
hit zones built 2026-12-09. Decisions in `decisions.md` (*A landing hurts by its impact speed:
three constants of the engine, not a setting of the world* and *A fall into deep water hurts by
the speed of its entry, and a body with hit zones takes it on the legs*). Damage by
projectiles is `ballistics.md`, *Health and damage*.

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
does not count, a vest stops no landing (boots do: *Hit zones*). Health 0 is `down`, as after
a hit: the character stops, takes no input, and a pack's triggers decide what being down
means; with its `health`'s `incapacitation` block on it is down and alive on a clock, as
after a hit (`ballistics.md`, *Down, revive and die*). A character without a `health` (the
examples) falls as it did: nothing is hurt.

The three speeds are constants of the engine, `gamecraft_sim::falls`: `FALL_SAFE_MPS`,
`FALL_DOWN_MPS` and `FALL_FATAL_MPS`, with `FALL_DAMAGE_PER_MPS` = 100 over the span from the
safe to the down speed. The document says nothing about a fall: every world has the same rule,
every existing file text is unchanged, and a world in which nobody lands faster than 6 m/s,
nor falls into deep water, hashes as it did (health was in the state hash already, and is only
written by a landing that hurts).

Two things change where the rule is asked, each with its section: deep water, by the speed the
body entered it (*In water*), and hit zones, which take the loss on the legs (*Hit zones*).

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
- **A behaviour looks first**: no step of its own takes a character into a landing that costs it
  health by this rule ([`ai.md`](ai.md), *The edge of a drop*; 2026-12-31).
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
landed, how fast (on the ground and in shallow water the speed of the landing, in deep water
that of the entry), and what it lost (never more than it had). A fall that used up the health
gives `down` too, as a hit does, with `who` and `target` both the character: a trigger on
`down` fires for a fall as it does for a shot. The events of a tick come in this order: the
scenario's (enter, leave, interact, time, timer), then the landings in id order of the
characters, then the shots (`heard`, `hit`, `down`). A character that a landing downs does not
fire in that tick: the landings are applied before the launchers fire.

A trigger waits for it with `when` `{"event": "fall", "who"?}` (`who` an id, a name or
`tag:<tag>`): it fires for every landing that costs health and for no other, on the ground and
in deep water. That is the event's own condition, and so the trigger's: a landing nobody feels
changes nothing a scenario could react to (a pack that wants a thud for a soft landing gives it
on `splash`, or on the sound of the step). The event is about its character alone: `$who` is
it, and there is no `$target`. The speed and the damage are in the event for a host or an agent
that reads the events of `sim.step`; an expression of a trigger cannot read them.

```json
{"id": "ouch", "when": {"event": "fall", "who": "tag:player"}, "once": false,
 "do": [{"command": "message.show", "params": {"text": "That will hurt tomorrow.", "to": "$who"}}]}
```

## In water

Built 2026-12-09. Water deep enough to swim in closes over a falling body: the landing costs
by the speed the body **entered** the water with, not by the speed it reaches the bed with.
The entry speed is the vertical speed at the end of the tick in which the feet cross the
surface going down. By it a character with a `health` loses:

| entry speed | drop | what it costs |
|---|---|---|
| up to `WATER_SAFE_ENTRY_MPS` 16 | 13 m | nothing, and no `fall`: a `splash` only |
| 16 to `WATER_FATAL_ENTRY_MPS` 30.5 | 13 to 47 m | `FALL_DAMAGE_PER_MPS` * (`v` - 16): about 41 at 18.3 m/s (a 17 m drop), 100 at 21.5 m/s (24 m), so a soldier is down |
| from 30.5 | 47 m and more | all of it, whatever its health: down at once |

- **Deep is deep enough to swim in**: a water area deeper than `WADE_MAX_DEPTH_M` (1.5 m), or
  any water at all to a body that swims. A swimmer lands on the surface, as it did; anybody
  else sinks and lands on the bed; both are judged by the entry speed. A non-swimmer is too
  since 2026-12-09: before, the bed was ground to it, and a fall into deep water could kill by
  the speed it met the bottom.
- **Shallow water is ground**: up to 1.5 m deep, the landing is on the bed at the bed's speed,
  as it always was (20 m into a metre of water: all of it).
- **The entry is kept from the surface to the landing** (`Sim::water_entry`): `sim.state` and
  `sim.step` list a character's `water_entry_mps` only while it is falling under the surface.
  It is spent by the landing, and dropped when the body leaves the surface or a command writes
  the character (moved by hand, it is in another fall). It is in the state hash only while
  anybody is in such a fall (`HASH_MARK_WATER_ENTRY`), so every world in which nobody falls
  into water hashes as it did.
- **A body with hit zones** takes the loss on the legs as on land (*Hit zones*).

The orders of magnitude, from public sources (the line is a game's, not a clinic's):

- **16 m/s, 13 m: nothing.** The 10 m diving platform is entered at 14 m/s, feet first. The
  speed is the ground's fatal speed on purpose: the fall that kills on land costs nothing in
  water deep enough, which is the way down a player will try by itself.
- **30.5 m/s (100 ft/s), 47 m: all of it.** The critical velocity for surviving a feet-first
  impact on water is about 100 ft/s, by the cases of the FAA's report on high-velocity falls in
  water (Snyder, *Survival of high-velocity free-falls in water*, AM 65-12, 1965); a body
  entering flat is worse off. Far beyond it, a jump from the deck of the Golden Gate Bridge
  (about 67 m up) is fatal about 98 times in a hundred.
- **Between the two: trained cliff divers, not soldiers.** Red Bull's Cliff Diving World
  Series dives from platforms at 27 m (21 m for women) and enters the water feet first at about
  85 km/h, 23.6 m/s: 138 here, so a soldier in kit without the technique is down, and a diver
  who is not flat is hurt.

As built (2026-12-09):

- `gamecraft-sim/src/falls.rs`: `WATER_SAFE_ENTRY_MPS`, `WATER_FATAL_ENTRY_MPS` and
  `lost_in_water`, the same line over the safe entry speed.
- `Sim`: the tick the feet cross the surface going down keeps the entry speed per character
  (`water_entries`), a landing is a `falls::Landing` (the landing's speed, and the entry speed
  in deep water), and `Sim::landed` asks by the entry speed when there is one.
- Tests (`crates/gamecraft-sim/tests/it/falls_water.rs`): 10 m into 3 m of water costs
  nothing, with the one `splash`; 20 m costs the line, swimmer or not, and 30 m leaves a
  soldier down; a 4 m drop into water up to as deep as a character wades is the ground's fall,
  swimmer or not, and just deeper than that costs nothing; 60 m is all of it, and just under
  the fatal entry speed leaves a character with 1000 health up; the entry is kept from the
  surface to the bed, and the same run twice gives the same hash; a character moved by hand
  under the surface is not in that fall any more; a jump in shallow water is a jump; a body
  dropped over the edge of a water area lands by the side it is on, without a complaint. The
  engine's `tests/it/falls.rs` and `gamecraft-wasmcheck`'s `fall-into-water` play it through
  commands, natively and as wasm.

## Hit zones

Built 2026-12-09. A character with hit zones (`ballistics.md`, *Hit zones*: the component, or
plates worn) takes a landing where a landing goes: on the legs. A character without either is
hurt as it always was, and its `down` names no zone.

- **The legs share the loss by what a hit there counts.** The loss is spread over the leg
  zones (the defaults' `leg_left` and `leg_right`, half each; a pack's weights by their
  `damage`), never more of it than the health lost. Each of those limbs then loses that share
  of its function, as a fraction of the health's maximum: after a 4 m drop, 52 of 100, each
  leg is at 0.74; a leg already wounded is wounded further and never bettered. `sim.state`
  lists `limbs` from the first wound on. What a hurt leg does to walking is a pack's (*Open*).
- **Boots are the one armour a landing meets.** A plate whose zone is a leg's and that starts
  at the sole (`from` 0) is a boot, however many legs wear one; then, and only then, the
  `armor` of the health comes off the loss, once, as it comes off a round. A vest, a helmet or
  a shin guard that starts higher up counts for nothing, and from the fatal speed on nothing
  does. A landing is taken all round the lower end of the zone, from no side in particular: a
  plate with a band per side (`ballistics.md`, *Bodies*; 2026-12-09) must start there on every
  side it lies on, by that side's band, and one `all` around on the sole too, by its own band,
  as a round from below meets it. A boot cut away at the bottom on one side is no boot.
- **From the fatal speed the head takes it too**: all of it, and the `down` names the zone
  `head`. Under that speed a fall that uses up the health is `down` with the zone of the leg
  that took most (`leg_left` when both took the same).

As built (2026-12-09): `falls::legs` and `falls::is_boot` (`gamecraft-sim/src/falls.rs`), asked
in `Sim::landed`, the one place a landing hurts. `is_boot` asks
`Plate::worn_from_the_lower_end` (`gamecraft-world/src/body.rs`), which reads a band per side
through `Plate::band`, as the round's way does (`ballistics.md`, *As built: a plate's width and
a band per side*). Tests
(`crates/gamecraft-sim/tests/it/falls_zones.rs`): the same loss with and without zones, on the
legs and not the arms; a 3 to 1 split by `damage`, and the `down` names the right leg; boots
that take 20 off once, a vest or a shin guard nothing; 20 m is the head's, with a thousand of
health too; a second landing takes more off the legs; boots cut away at the bottom on one side
or with a bare sole take nothing, boots brought down to the ankle on both of their sides by
their bands take 20 off, and one without bands is judged as it was.

## As built (2026-11-29)

- `gamecraft-sim/src/falls.rs`: the four constants and what a landing takes (`lost`), pure
  functions of the speed and the health.
- `motion.rs`: `Surroundings::step` answers a `Stepped` (the state, and `landing_mps` when the
  character landed in that tick). `Sim::step` collects the landings and applies them
  (`Sim::landed`) before the launchers fire.
- Tests (`crates/gamecraft-sim/tests/it/falls.rs`): drops of 1.5 m, 4 m, 8 m and 20 m onto flat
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

- **What a hurt leg does** to walking (a limp, a stance) is a pack's, on a `fall` trigger or
  on `limbs`.
- **A trigger on `fall` that waits for a speed or a damage** waits for the pack that needs
  it: the event says both, and an expression cannot read them.
