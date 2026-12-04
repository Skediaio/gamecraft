# AI: how good a soldier is

Skill as a few numbers of a `behaviour` component, and what the simulation makes of them: a
behaviour that sets any of them **knows its enemies gradually**, keeps an **alertness**, feels
the **near misses** that miss it, **settles its aim** and, asked to, **fights from cover**.
Status: built 2026-12-04 in the simulation (M7), ported from the first AI of 2026-11-21 into
the state machine of [`ballistics.md`](ballistics.md), *Perception and behaviour*.

The rule that shaped all of it ([`decisions.md`](../decisions.md), 2026-12-04): **a behaviour
that sets none of these numbers decides exactly as it always did, and a world that sets none
of them keeps every state hash.** The state machine (Idle, Patrol, Guard, Alert, Engage, Search
and Return) stays; the numbers change *when* it reacts and *how well* it fires, never *what*
the states are. The code is `gamecraft-sim/src/ai.rs` (knowledge, alertness, stress, the
settling aim) and `gamecraft-sim/src/cover.rs` (the cover query); the behaviour uses both in
`behaviour.rs`.

## The numbers

Fields of the `behaviour` component ([`control-protocol.md`](../control-protocol.md),
`catalog.components`), each optional, validated with an error that names it, and written to the
file only when it is not the default:

| Field | Unit | Range | Default | What it does |
|---|---|---|---|---|
| `skill` | – | 0 to 1 | 1 | Scales the times: the reaction time and the spot time, and how often it looks for cover again |
| `precision` | – | 0 to 1 | 1 | Scales the aim error only |
| `spot_time_s` | s | 0 to 3600 | 0 | How long an enemy in plain view at half its view range takes to be fully known; 0: known at first sight |
| `aim_settle_s` | s | 0 to 3600 | 0 | Over how long, the same enemy kept in view, the aim error falls to `aim_error_floor_mrad`; 0: it never settles |
| `aim_error_floor_mrad` | mrad | 0 to `aim_error_mrad` | 0 | The error of a settled aim |
| `courage` | – | 0 to 1 | 1 | How little the near misses that miss it stress it |
| `cover_search_m` | m | 0 to 100 | 0 | How far around it looks for cover in combat; 0: it fights in the open |
| `calm_s` | s | 0 to 3600 | 30 | How long what it knew of an enemy out of sight takes to fade |
| `alertness` | – | `safe`, `aware`, `combat` | `safe` | The alertness it is put in and never reports below |

Two numbers of the behaviour that were already there take part, and `ai.set` sets them too:
`reaction_s` (seconds between seeing an enemy and firing, 0.6 by default) and `aim_error_mrad`
(the radius of a uniform cone, 3 by default).

`skill`, `precision` and `courage` scale what is given, they do not replace it:

```text
time factor   = 1 + (1 - skill)          multiplies reaction_s and spot_time_s
aim error     = aim_error * (1 + 3 * (1 - precision)) * (1 + 2 * stress)
```

so at skill 0 everything takes twice as long, at precision 0 the cone is four times as wide,
and at full stress (courage 0 under fire) three times as wide again.

## Knowledge

A behaviour with the numbers keeps, for every enemy it noticed, a **knowledge** from 0 to 1:
where it last knew the enemy to be (its chest), whether it sees it now, and how well it knows
it. While it sees the enemy (by the perception of [`ballistics.md`](ballistics.md): within the
range the light, the mist, the rain and the leaves leave, in its field of view, on a clear
line, or revealed by a shot) the knowledge rises each tick by

```text
gain * dt / (spot_time_s * time factor)
gain = clamp(range / 2 / distance, 0.25, 4) * moving * firing
range  = the view range as the light, the mist and the rain leave it
moving = 1.5 while the enemy moves faster than a walk (it is easier to spot)
firing = 2 while the enemy holds its trigger (the flash of a shot)
```

and falls each tick out of sight by `dt / calm_s` (at once when `calm_s` is 0). So an enemy in
plain view at half the range, still, finger off the trigger, is known in `spot_time_s`; at a
quarter of the range or closer four times as fast; at the edge of sight, where perception
only just lets it be seen, slower in proportion. A spot time of 0 knows an enemy at first
sight, as a behaviour without these numbers does. Examples with `skill` 1:

| Enemy (gain) | `spot_time_s` 0.5 | `spot_time_s` 2 | `spot_time_s` 2, `skill` 0.5 |
|---|---|---|---|
| Still, at a quarter of the range or closer (4) | 0.125 s | 0.5 s | 0.75 s |
| Still, at half the range (1) | 0.5 s | 2 s | 3 s |
| Still, at the edge of sight (0.5) | 1 s | 4 s | 6 s |
| Running and firing, at a quarter of the range (12) | 0.042 s | 0.167 s | 0.25 s |

What it does with it:

- It **reacts** to an enemy it sees from knowledge 0.25: it turns to it and waits its reaction
  time (`reaction_s * time factor`). Before that it has not noticed it.
- It **engages** (fires) only once the enemy is **spotted**: knowledge 1.
- Out of sight, the enemy stays known while the knowledge fades; the behaviour searches where
  it last knew it, as it always did. An entry that reaches 0 is dropped, and so is one of an
  entity that is gone or down. Every enemy known at all, however little, is a threat a cover
  is weighed against.
- A round of an enemy that passes close (**a near miss**, below) makes it know the shooter at
  least at 0.25, where it stands: the shooter is from then on a threat its cover hides from,
  and the first glance at it has the behaviour react without the build-up. Out of sight it is
  otherwise as a shot heard: the behaviour searches towards it, as it always did.

At most 32 enemies are kept; a full list takes no more.

## Alertness

Every tick the behaviour's alertness is **derived**, never stored as a decision:

- **combat** while it reacts to an enemy (its state is Alert or Engage) or its stress is at
  0.3 or above;
- else **aware** while it searches, knows an enemy, is stressed or heard a shot;
- else **safe**;
- and never below the `alertness` of its component: a behaviour put in `aware` by a scenario
  reports `aware` from its first tick.

The level maps *from* the state machine, it does not drive it: a scenario reads it
(`ai.inspect`) to steer a story, and it is the hook a later rule hangs on (a patrol that walks
slower while aware, a guard that reports contact to its squad). Nothing of the sort is built
yet (*What is not here yet*).

## Stress and near misses

A **near miss** is a round of someone else that passes within 3 m of the character's chest
during a tick, counted once per round however the ticks fall. Each adds

```text
stress += 0.35 * (1 - courage) * (1 - distance / 3 m)      (capped at 1)
```

and the stress recovers at 0.1 a second. So a round that misses by a metre costs a soldier
without courage 0.23; with `courage` 1 nothing does. Stress does three things: from 0.3 it
makes the behaviour **combat** alert however little it knows; it widens the aim (above); and
from 0.6 it keeps it **down in cover** (below), which is what suppression is. The stress is
also derived again after the rounds of a tick have flown, so a character an agent took over
(`sim.input`) gets it from the near misses it suffers all the same.

## The aim that settles

While the behaviour keeps reacting to the same enemy, its aim error falls linearly from
`aim_error_mrad` to `aim_error_floor_mrad` over `aim_settle_s`; a lost enemy starts it over.
With the defaults (3 mrad, floor 0, 0 s) nothing settles and every shot is as wild as the
first. Precision and stress scale the error of the moment (above). The error is a uniform
cone around the firing solution, as it always was.

## Cover

With `cover_search_m` above 0, a behaviour in a fight (alert, engaging or searching with a
threat known) fights from cover: it asks the simulation where to stand so that the threats it
knows of cannot see its chest, runs there, stays down, steps out to fire and goes back down.

### The query

`query.cover` is the same query, for a character or a point and threats of the caller's choice
(`control-protocol.md`). It is a position picker, deterministic and on a budget; the caps are
named constants of `cover.rs`:

1. **Candidates** (at most 64), in this order: where the character stands; eight points 0.3 m
   beyond its radius around every solid shape and solid model within the search radius (a
   box's sides and corners, eight points around a round solid), in the order of the solids'
   ids; and two rings of 12 points at half and at all of the search radius, which find the
   relief of the terrain. A point counts when it lies within the radius, its circle overlaps
   no solid, and it stands on the terrain. Vegetation is no cover: a trunk hides nobody and
   leaves only take visibility away ([`ballistics.md`](ballistics.md), *Cover in
   vegetation*: the decision of 2026-11-28).
2. **Protection**: the share of the threats (the four it knows best) whose line of sight to
   the point's chest is blocked by the terrain or by any shape or model, through the spatial
   index.
3. **A first score**: `2 * protection - 0.5 * distance / radius - crowding`, with the
   crowding the sum over its friends within 3 m of `1 - distance / 3`: a squad spreads out
   over the cover it has.
4. **The way there**, for the eight best: clear at knee height (0.5 m) against the solids,
   straight or round one or two corners of the solid in the way; the distance is then the
   length of that way, and a point it cannot reach scores 10 less.
5. **A peek**, for the eight best it can reach: the point itself when its eyes see the first
   threat over the cover (it stands up to fire), else the first point 0.75, 1.5 or 2.5 m
   sideways (left, then right) from which they do, tried 0.25 m short of it so that it also
   sees from where it stops; a point with a peek scores 1 more.

The candidates come back best first; equals keep the order they were made in. A read: nothing
of the query is in the state hash.

### The cycle

The behaviour asks for the best **reachable** candidate with some protection every 30 ticks
(multiplied by the time factor), and not while it peeks. It keeps its cover unless the best
new one scores 0.5 more, or the one it has lost its protection (a threat it came to know sees
it: a shooter whose round missed it, an enemy that walked round the wall). The point it
stands on scores best of all once it is there (no distance), which never has it move. It
keeps the cover, and the cycle, as long as it remembers any enemy at all: what it knows
fades over `calm_s`, and a guard that reached its point in two steps would otherwise forget
the enemy before its first peek and walk off. Friends keep apart: where they stand and the
covers they chose count against a candidate within 3 m, and two of them on one point have the
higher id move (counted for both, they would give the point up together and take the next one
together, for ever). Then:

| Phase | What it does | How long |
|---|---|---|
| **move** | Runs to the point, round the corners of the solid in the way; on the mesh when its behaviour walks the mesh | Gives the cover up after 15 s without arriving |
| **hide** | Stands down at the point, facing the threat; steps back to it sideways when it drifted within 3 m | 2 s, × the time factor |
| **peek** | Steps sideways to the peek point, eyes on the threat, and fires from there | 2.5 s; cut short, back to hiding, from a stress of 0.6 |

From a stress of 0.6 it does not peek at all: it stays down while the rounds keep coming, and
comes up when they stop and its stress has fallen back below (at 0.1 a second: a few seconds
after the last near miss). It fights from where it stands whenever it sees its enemy from the
cover or the peek point, and only walks on to the peek point while it does not.

## The commands

- **`ai.set`** sets the numbers, on the document and on the running world (rule 6): a
  character by id or name, `tag:<tag>` or a list of those (a squad in one command), and a
  character without a behaviour gets one with the defaults. The rest of the behaviour (team,
  mode, route, ranges) stays. Refused, naming the number, for one outside its range; refused
  with nothing to set.
- **`ai.inspect`** shows what a character's behaviour is made of, the times and the aim error
  they make now, and, while playing, its state, its alertness, its stress, what it knows of
  every enemy and the cover it chose with its phase and the seconds left. A read.
- **`query.cover`**: the query above, best first, for a character or a point and threats
  given as points or entities, or left out for the ones the character's behaviour knows of. A
  read.

## The hash

The knowledge, the alertness, the stress, the settling and the cover are state of the
simulation, not of the document. They are written to the state hash after their own mark, and
only while any behaviour in the world sets one of the numbers: every other world hashes as it
did (checked by `cargo xtask wasm-hash`: the scenarios that set none of them are
bit-identical). What is hashed, in order: the alertness, the stress, the enemy the aim
settles on and for how long, every known enemy with its knowledge, its last known place and
whether it is seen, and the cover (point, protection, corners passed, phase and time left).

## Proven by

- `gamecraft-sim/tests/it/ai.rs`: the knowledge rises to 1 in `spot_time_s` under full
  visibility and never above, and decays to 0 in `calm_s`; an enemy behind a wall is never
  spotted; a near miss raises the stress and the stress decays; a behaviour that sets none of
  the numbers keeps the hash of before; the aim settles and widens with stress.
- `gamecraft-sim/tests/it/cover.rs`: the picker's candidates, protection, score, way and
  peek; the cycle of moving, hiding, peeking and going back down; a cover kept while the
  enemy is however little known, and given up for one a new threat cannot see; two friends on
  one point, the higher one moving; suppression keeping it down; hashes that change only for a
  behaviour with the numbers.
- `gamecraft-sim/src/ai.rs` (`keep_or_switch`): the best reachable candidate that protects,
  a cover kept against a better one under the margin, a move over the margin and a move from a
  point seen into, a cover missing from the list judged by what it was chosen with.
- `gamecraft-engine/tests/it/ai_cmds.rs`: the three commands, on the document and on the
  running world, and every refusal naming its parameter.
- The wasmcheck scenario `ai-skill`: a skilled and an unskilled team under the same seed,
  hashed every 10 ticks; it stops unless the skilled team knows more at tick 30, has chosen
  cover by then, and hits first.

## What is not here yet

- **Teams that act together**: shared knowledge, a leader, bounding overwatch (the open item
  of M7 in [`roadmap.md`](../roadmap.md)). The crowding term already keeps friends apart.
- **Alertness that changes behaviour** beyond the state machine: a slower patrol while aware,
  reporting contact, a stance from alertness.
- **Cover that knows vegetation** (a hedge, a fallen trunk) and **peeking by a lean**
  ([`stance.md`](stance.md)) instead of a sidestep.
- **Moving on under fire**: from cover to cover, a grenade thrown back, smoke.
- **The numbers of a pack**: a scenario or a game's data that gives a family of soldiers
  their numbers at once (a layer over the world; [`projects.md`](projects.md)).
