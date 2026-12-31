# AI: how good a soldier is

Skill as a few numbers of a `behaviour` component, and what the simulation makes of them: a
behaviour that sets any of them **knows its enemies gradually**, keeps an **alertness**, feels
the **near misses** that miss it, **settles its aim** and, asked to, **fights from cover**.
Teams that act together were added on 2026-12-05 (M7): a `team` component, **a leader and a
file**, **knowledge shared** within the team and **bounding overwatch**. Status: built
2026-12-04 in the simulation (M7), ported from the first AI of 2026-11-21 into the state
machine of [`ballistics.md`](ballistics.md), *Perception and behaviour*.

The rule that shaped all of it ([`decisions.md`](../decisions.md), 2026-12-04): **a behaviour
that sets none of these numbers decides exactly as it always did, and a world that sets none
of them keeps every state hash.** The state machine (Idle, Patrol, Guard, Alert, Engage, Search
and Return) stays; the numbers change *when* it reacts and *how well* it fires, never *what*
the states are. The code is `gamecraft-sim/src/ai.rs` (knowledge, alertness, stress, the
settling aim), `gamecraft-sim/src/cover.rs` (the cover query) and `gamecraft-sim/src/teams.rs`
(what a team does); the behaviour uses them in `behaviour.rs`.

Since 2026-12-04 the state machine itself is data
([`state-machines.md`](state-machines.md), *A behaviour's graph*): the transitions between
the seven states are the engine's own graph, a file beside the simulation's code, written to
the bit as that code always decided; a behaviour's `graph` names another (`ai.set {graph}`),
whose states name the same seven doings and whose transitions read what the simulation feeds
each tick, among them `knows` and `stress`. The numbers below decide the feed and how well
the doing is done, never the choice of doing; the cover, a team's file and the overwatch stay
the code's, whatever graph runs.

## Sides

Who is an enemy is **data of the world**, not a rule of the simulation (2026-12-19; until then
two sides were always enemies). A character's **side** is what its behaviour's `team` says, else
the first of its `team:<name>` tags (`Entity::side`); a character without a side is on none.
The document's `sides` section says how two sides stand to each other:

- `default`: how two sides stand whose pair is not named: `enemy`, the rule every world had,
  so a world without the section reads and hashes as before; else `neutral` or `friend`.
- `pairs`: each pair once, the side that sorts first first, with its relation: `friend`,
  `neutral` or `enemy`. The same both ways.

What a relation means in the simulation (`gamecraft-sim`'s `behaviour`: `stand_of`, `enemy_of`,
`friend_of`):

- **`enemy`**: seen on sight, fought, tracked and known; a shot heard is a shot at it, and a
  near miss of it is known.
- **`friend`**: never fought; fire is held for a friend who crosses the line of fire
  (`Mind::friend_in_the_line`), friends walk in a formation together (`Mind::friends`), a
  friend's footsteps are heard as a friend's, a friend's voice moves the behaviour not at all
  and is remembered (*A voice of its side*), and a friend's shot near a friend is no reason to
  know them.
- **`neutral`**: neither. Not seen as an enemy and never engaged; not a friend either (no
  formation, no held fire). A neutral's shot that misses close *is* known, like anyone's but a
  friend's: who fires close is worth knowing, though not fighting; a neutral's step and a
  neutral's voice are searched towards, as a stranger's.

A side always stands as a **friend to itself**. A character without a side stands to everyone,
and everyone to it, as `neutral`: nobody's friend, nobody's enemy, and it cannot be named by
the command.

**A running world takes the same command** (AGENTS.md rule 6). `side.relation {a, b, relation}`
sets a pair on the document (one undo step) and on the running world (journaled; the document
is untouched until the run is kept). From the next tick a behaviour that sees an enemy reacts;
and what it knew of a side it no longer fights is dropped at once (`Sim::forget_non_enemies`:
the knowledge, the aim it was settling on them, and a fight it was in ends as a lost enemy's
does, a search where they were and a return to the post), where otherwise it would fade over
`calm_s`. A world that sets no relation is as it always was: no state hash moves.

The game master's sides panel shows every pair as a segmented control (friends, neutral,
enemies) that sends the command (`game-master-ui.md`, *The sides panel*); `world.inspect` shows
the section as `sides` and `gm.overview` every pair as `relations`.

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
| `concealment_weight` | – | 0 to 1 | 0.5 | How much the leaves of the plants count against a wall in its choice of a cover (*Concealment*); 0: it never hides in vegetation |
| `concealed_fire_range_m` | m | 0 to 10000 | 20 | From how close to an enemy it fires out of concealment, or once the enemy engages it |
| `wounded_below` | – | 0 to 1 | 0.3 | The share of its health below which it stays down behind its cover (*It stays down*); 0: never, 1: from the first wound |
| `close_fight_m` | m | 0 to 10000 | 20 | How close an enemy it sees from behind its cover is for it to stay and fight there (*Seen at its cover*), and how near one it hears must be for it to turn to him (*An enemy who comes round it*) |
| `cover_tries` | – | 0 to 10, whole | 2 | How many times in a row it leaves a cover where it is seen for a better one |
| `wary_at` | – | `safe`, `aware`, `combat` | `aware` | The alertness from which a patrol is wary (*A patrol and its alertness*) |
| `alert_at` | – | `wary_at` to `combat` | `combat` | The alertness from which a patrol leaves its route to search |
| `wary_pace` | – | 0.25 to 1 | 0.5 | The pace of a wary patrol, a share of its walking speed |
| `wary_pause_s` | s | 0 to 3600 | 2 | How long a wary patrol stands at each corner of its route, and on hearing a shot |
| `wary_s` | s | 0 to 3600 | 15 | How long a patrol remembers a shot it heard |
| `held.after_s` | s | 0.1 to 60 | 1 | How long a character makes less than a quarter of its way, walking the mesh, straight or by input, before it says it is held back by something the mesh does not know ([`navigation.md`](navigation.md), *Held back by what the mesh does not know*) |
| `held.tries` | – | 0 to 10 | 2 | How many times a character that walks the mesh is got round what holds it (a sidestep, then a new way) before its order fails; 0: it only says so. One that walks straight, or by input, is only said to be held |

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

## A voice of its side

A sound a command starts at a character is a **voice** (`sound.emit {kind: "voice"}`,
`sound.md`, *A voice*; 2026-12-30): a cry, a shout, a word on the radio. Every ear hears it as
it hears a signal. What a behaviour does with it is decided in `Sim::note_sound`, where a
footstep of its own side is already let pass, by the sides above:

- **A friend's voice moves it not at all.** It is not a sound to search towards (`heard` is
  not fed to the graph), not a shot for a patrol (`patrol.noise` stays empty, no pause, no
  alertness) and no reason to leave an order: a move, a patrol or a post is kept through any
  number of them. The brain **remembers** the last voice of its side it heard until it hears
  another: who, where the voice started, and the tick it reached the ear. `ai.inspect` says it
  as `voice: {entity, name, point, tick}` while it has one, for a behaviour with the numbers
  and one without. Nothing acts on it yet: a behaviour that goes to help (a medic) is a
  later card's.
- **Nobody's own**: a character does not search towards its own cry, with a side or without.
- **Anybody else's voice is taken as a signal is**: an enemy's, and a neutral's too (a
  character of no side, or of a side the world does not relate to the hearer's). A behaviour
  that is not fighting searches towards it; a patrol with the numbers remembers it as
  `patrol.noise` and is wary, as for a shot.

The rule looks at the hearer's side against the voice's source, never at a name or a team's
members. A trigger is not a behaviour: a `heard` trigger filters on the kind and on whose
voice it was (`{"event": "heard", "kind": "voice", "target": "tag:mate"}`), whatever the
sides.

## Alertness

Every tick the behaviour's alertness is **derived**, never stored as a decision:

- **combat** while it reacts to an enemy (its state is Alert or Engage) or its stress is at
  0.3 or above;
- else **aware** while it searches, knows an enemy, is stressed or heard a shot;
- else **safe**;
- and never below the `alertness` of its component: a behaviour put in `aware` by a scenario
  reports `aware` from its first tick.

The level maps *from* the state machine; one rule now hangs on it: a **patrol** follows its
alertness (*A patrol and its alertness*), and a scenario reads it (`ai.inspect`) to steer a
story. A guard says what it sees to its team as a report (*Teams*, *Reporting what was
seen*, 2026-12-11); that its alertness changes what it does beyond its stance is not built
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
cone around the firing solution, as it always was. Since 2026-12-06 the kick of its shots
moves its aim as it moves a player's ([`ballistics.md`](ballistics.md), *Recoil*), and its
sight line wanders like any character's (*The sway of the sight line*).

## The fire mode by range

A launcher starts on its `start_mode`, else on the first of its `fire_modes`
([`ballistics.md`](ballistics.md), *Fire modes and zeroes*), and a behaviour never touched the
selector: it held `fire`, whatever the mode. Since 2026-12-06 a behaviour may say how it
chooses, in two fields of the `behaviour` component:

| Field | Unit | Range | Default | What it does |
|---|---|---|---|---|
| `select` | – | at most `SELECT_RULES_MAX` (4) rules | none | How it chooses the fire mode by the range to what it fires at |
| `shot_interval_s` | s | 0 to 3600 | none | Seconds between the presses of `fire` when it selects (0: as fast as the launcher cycles) |

A rule is `{mode, within_m?}`: `mode` is one its launcher has (`safe`, `semi`, `burst`,
`auto`), and `within_m` the range it holds in, metres, above 0 and at most
`BEHAVIOUR_RANGE_MAX_M` (10000). The **first rule whose `within_m` covers the range** names
the mode; a rule without `within_m` (which only the last may leave out) covers any range. The
range is to the enemy it fires at, or to the one its state tracks before it fires: an alert
guard already selects for what it has in view. So a list reads from near to far:

```json
"select": [{"mode": "burst", "within_m": 50}, {"mode": "semi", "within_m": 200}, {"mode": "auto"}]
```

The behaviour **steps the selector** with `fire_mode` until its launcher is on the mode the
rule names, and **fires nothing until it is**; a launcher without modes, or one that has none
of the modes its rules name, is left alone and the behaviour fires as it always did. On the
mode, it fires as the mode asks:

- `auto`: as it decided to, `fire` held while it has the target;
- `semi`: one aimed shot a press: `fire` for one tick, again when `shot_interval_s` has passed
  and the launcher is ready (left out: the launcher's own `rate_s`);
- `burst`: a burst a press, `fire` for one tick, the next press after `shot_interval_s` (left
  out: a burst's time and one shot's, `rate_s * (burst_shots + 1)`);
- `safe`: nothing.

A behaviour without `select` never touches the selector and holds `fire`, as every behaviour
did before, and its hash does not move. With rules, the tick of its last press is kept
(`HASH_MARK_RHYTHM`, in `lib.rs`) and hashed only while some behaviour has rules: a world whose
behaviours select none of the modes keeps every hash.

## Cover

With `cover_search_m` above 0, a behaviour in a fight (alert, engaging or searching with a
threat known) fights from cover: it asks the simulation where to stand so that the threats it
knows of cannot see it, neither its eyes nor its chest, runs there, stays down, steps out to
fire long enough to spot, react and shoot, and goes back down.
Where no such cover is in reach, the leaves of the plants are the next best thing
(*Concealment*).

### The query

`query.cover` is the same query, for a character or a point and threats of the caller's choice
(`control-protocol.md`; an entity as a threat is judged from its eyes, where the simulation's
sight starts, a point as given; a behaviour gives where it last knew each enemy, plus how far
above that place the enemy's eyes are: a standing character's, and the seated eyes of one in a
seat that says where they are, since 2026-12-09, `Sim::eye_rise`; [`physics.md`](physics.md),
*Seats*). A character seated in such a seat is weighed where it sits as it sits, by its seated
eyes and chest; every other candidate as the standing body it would be there. It is a position picker, deterministic and on a budget; the caps are
named constants of `cover.rs`:

1. **Candidates** (at most 64), in this order: where the character stands; eight points 0.3 m
   beyond its radius around every solid shape and solid model within the search radius (a
   box's sides and corners, eight points around a round solid), the solids nearest the
   character first and by id among equals (since 2026-12-07: before, by id alone, and where
   more than seven solids were near, the cap left out the ones made last, whoever stood
   beside them). Asked for a bound, a solid counts nearer by half of how far it lies on
   towards the place to make progress towards (2026-12-07: from behind the second of three
   rows, the eight walls of the two rows beside and behind it were all nearer than the row
   ahead, took the whole cap, and the cover to bound to was never a candidate); for the 16
   nearest plants of a species the table knows whose crown covers a standing
   chest, the plant's own place and the point behind it, away from the first threat, just
   clear of the leaves (`source: "plant"`; none with a `concealment_weight` of 0; a plant
   that stands in a hedge is left out here, it has its places just below); for at most 16
   places behind every lying trunk within the radius (a solid cylinder shape tipped within
   45° of the ground), a metre apart along it (`source: "trunk"`, *A fallen trunk*); for at
   most 24 places behind every hedge within the radius (plants of a species the library
   grows as a hedge, each within 2 m of the next): the point behind every plant of the row
   and, where the gap to the next one is over a metre, the middle of the gap (the next one:
   a row planted tighter than a metre has no such gap, and a plant two along is not the next
   one where one stands between them; until 2026-12-09 those gaps gave every second place
   twice) (`source: "hedge"`, *A hedge is a wall*; none with a weight of 0); and two
   rings of 12 points at half and at all of the search radius, which find the relief of the
   terrain. A point counts when it lies within the radius, its circle overlaps no solid, and
   it stands on the terrain. A standing trunk hides nobody; the leaves hide (*Concealment*,
   the decision of 2026-12-04, which replaces that of 2026-11-28).
2. **Protection**: the share of the threats (the four it knows best) that cannot see the
   point, as a character is seen ([`ballistics.md`](ballistics.md), *Perception*): the lines
   of sight from the threat to the point's eyes **and** to its chest are both blocked, by the
   terrain or by any shape or model, through the spatial index. The rays are the same ones
   the simulation's sight and its rounds take (`ray.rs`: every shape by its own geometry, a
   box turned any way by its corners), so a lattice of bars is as open to the query as it is
   to a round: a line through a gap is clear for all three, a line into a bar is blocked for
   all three. A place that hides the chest only (a post, a wall to the neck, a gap at eye
   height) is no cover: the threat sees the character there and fires (2026-12-06). Where
   the terrain hides the place, the lines must be blocked from the highest ground within
   0.35 m of it as well (`ARRIVAL_SLACK_M`, the cover cycle's `COVER_ARRIVE_M`; 2026-12-11):
   a character stops that far from the place it was bound to, on a slope that raises or
   lowers it, and dead ground by a hand's breadth is no cover to hold. Two more rays per
   threat, only where that ground is higher.
   **Concealment**: the mean over the threats of `1 - visibility` of the better of the
   lines from the threat's point to the point's eyes and to its chest, through the leaves as
   a character's sight counts them ([`ballistics.md`](ballistics.md), *Perception*); 0 with
   no table of species, and reported whatever the weight.
3. **A first score**: `2 * (protection + concealment_weight * concealment) - 0.5 * distance /
   radius - crowding`, with the crowding the sum over its friends within 3 m of `1 -
   distance / 3`: a squad spreads out over the cover it has. A wall that protects from every
   threat scores 2; a bush that hides fully scores 1 at the default weight: hard cover
   first, and a bush only where there is none in reach.
4. **The way there**, for the eight best, and, when a team's bound asks the query with the
   place to make progress towards (`CoverAsk::towards`, *Teams*), for as many more among the
   covers a bound can go to (*Teams*: sheltered by the solid they ring, or hidden by the
   relief of the terrain, 2026-12-11) that gain the most
   ground towards it, in steps of `BOUND_BAND_M` (2 m), of equal step the nearer, never the
   better by score (2026-12-07: so a member's own wall, crowded in the score by the covers
   next to it, is checked too): clear at knee height
   (0.5 m) against the solids, straight or round one or two corners of the solid in the way;
   the distance is then the length of that way, and a point it cannot reach scores 10 less.
   The best by score are the nearest: with cover in depth every point between the rows is
   protected (a far row's wall shades the ground south of it), so the eight were all in the
   first row and the row ahead was never checked.
5. **A peek**, for the eight best it can reach (every one of those checked, for a bound): the
   point itself when its eyes see the first threat over the cover (it stands up to fire), else
   the first point 0.75, 1.5 or 2.5 m sideways (left, then right) from which they do, tried
   0.25 m short of it so that it also sees from where it stops; a point with a peek scores 1
   more.
6. **The shape that protects** (`protected_by`, 2026-12-07): the entity of the solid that
   blocks the lines of the most threats the point is hidden from (the one in the way of the
   line to its eyes, else to its chest); null where the relief of the terrain hides it, or
   nothing does.

The candidates come back best first; equals keep the order they were made in. A read: nothing
of the query is in the state hash. A character on its own takes the best reachable that
protects (*The cycle*); a member of a team that bounds chooses by what bounding needs
(*Teams*).

**The work of the query is counted** (2026-12-11, AGENTS.md rule 18). A **weigh** is a place
weighed for one body: a candidate each, one more for every place around a low wall that a
standing body is seen at (crouched; and standing first where a body that is down is asked
for), and up to three a fallen trunk's. A **ray** is one line the query casts through the
spatial index: of sight to the eyes and to the chest of every threat a place is weighed
against, again from the highest ground within the arrival slack where the relief hides it,
through the leaves for concealment (two a threat, where a table of species is handed over),
the way to a place at knee height (one when it is straight; one, four, four and up to twelve
more round the corners of the solid in the way) and a peek (one, and up to twelve more for one
that steps sideways). What the behaviours' queries did in the ticks is the tick's work
(`sim.state`'s `work`: `cover_rays` and `cover_weighs`) and the sums of the run
(`Sim::cover_rays`, `Sim::cover_weighs`); a `query.cover` of a caller's is a read and counts
nowhere. The counts are in no hash, and the same on every machine for the same ticks.

**What a line is, and what it asks** (2026-12-26). `Sim::cover_work` and `Sim::tick_cover_work`
count the same work count by count (`cover::CoverWork`), beside the two a tick's `work` lists
(those two a wasmcheck scenario pins, so they stay as they are): the searches; every line by
the question it asks, which add up to the lines — `sight` (the line that names what stands
between a threat and the eyes or the chest of a place), `relief` (from the highest ground
within the arrival slack), `leaf` (through the leaves), `way` and `peek` (whether the way, or
the eyes from a peek, are clear) and `seen` ("does it see me" where the character stands); and
what the lines look at — `looked`, the entities they are tested against, `met`, those they go
into, and `boxed`, the boxes they ask whether the line passes through them before any entity
is tested: every member of every cell of the grid the line crossed, and everything the index
finds everywhere (the characters). The last is what a line costs before it looks at anything:
in a town a line asks 110 to 150 boxes and tests 1 to 2 entities, in the open none. A bare
field with one low wall and one threat, searched 10 m around, is 41 weighs: 33 candidates, and
the wall's eight places weighed again crouched; and 82 rays of sight besides those of the ways
and the peeks (`cover_work.rs`). Over a run: a guard behind a low wall for 20 s (`ai-low-wall`)
5 170 rays and 989 weighs; four soldiers bounding over three crests for 150 s (`ai-relief-bound`)
82 174 and 5 650; four guards bounding through three rows of walls for 50 s (`ai-bound-depth`)
43 137 and 4 835, where it was 30 657 and 3 253 before the low wall and the relief bound, for
the same run.

**What a query costs is what lies around it** (2026-12-24). Which solids lie near and whether a
place is free of them it asks the spatial index (`Solids::ringed`, `Standing::any_in`); the
solids it looks at are counted too (`CoverWork::solids`, `Sim::cover_solids`). Until then it
walked over every solid of the world for every place it weighed, which no count showed: in a
town of 13 300 solids one question looked at 1 755 406 and now at 4 508, the same as in a
tenth of that town, with the same answer to the bit (`cover_load.rs`, and a test of `cover.rs`
that compares the two ways over strewn solids of every kind). And a place whose eyes a threat
sees is no cover, whatever hides the chest: the line to the chest is cast only where the eyes
are hidden (214 lines became 181 for that question, the answer the same). The counts of runs
above are from before that.

**The searches of a tick share its lines** (2026-12-24, `ai::COVER_RAYS_PER_TICK`, 1200). Many
men who come under fire at once would all search in one tick. A search begins while any of the
tick's lines are left and is then done whole, so a tick casts at most those and one decision's
more (the looks of *Seen at its cover*, one or two lines a threat, are not held back). It is a
count and never a time: the same world gives the same state on every machine. Who finds none
left **waits its turn** (`Ai::cover_waits_since`, the tick it asked in): those who wait decide
before those who ask anew, the longest waiting first and the lowest id among equals, and every
tick lets at least one search, so nobody waits for ever. With a cover it goes on with that one
meanwhile; without one it fires back at an enemy it sees in range, and else goes down on a knee
and faces the first threat, where it is. The turn is state of the simulation: copied, undone
and rolled back with the rest, and in the hash while somebody waits. `ai.inspect` says it
(`waits_for_cover_since`). One man on his own never waits.

### A hedge is a wall

Plants of a species the library grows as a hedge (`species.list` says the category `hedge`;
`PlantSpecies::hedge` in the table the engine hands the simulation) that stand within
`HEDGE_GAP_M` (2 m) of the next are one hedge (2026-12-08). The library's hedge segments are
1 m long and tile end to end; two planted a little loose are still one line of leaves, and
three apart are two shrubs with a way between them. To a line of sight the hedge is a wall of
leaves, from the ground to the top of the crown and as thick as the crown is wide, from each
plant half way to the next ([`ballistics.md`](ballistics.md), *Cover in vegetation*): the
ellipsoid of a crown thins towards its ends, and between two segments it left a chest in
view. To the query the places behind the row are one cover, as the places behind a wall are:
scored as concealment, never as protection (the leaves take the sight away; a round goes
through), and the place behind the gap between two segments hides as fully as the one behind
a segment. A plant of a hedge kind that stands on its own is a bush like any other. A world
whose table lists no hedge kind sees what it always saw.

### A fallen trunk

A solid cylinder shape tipped so that its axis lies within `TRUNK_TILT_MAX_DEG` (45°) of the
ground is a fallen trunk (2026-12-08); an upright cylinder is a post, a box on its side is a
crate. It stops a round, but only up to its height, so the query weighs the places behind it
with the body that fits under it, and each says which in `stance`: standing where the trunk
hides a standing character (taller than a man: a wall); else the better of **crouch**, close
behind the wood, and **prone**, with its head end at the wood and its feet as far behind it
as the body is long (`height - 2 * radius`). The body is the one the simulation puts there:
`stance.rs`'s chest, eyes and head end of the notch a name asks for. A behaviour that takes
the place goes down into that stance when it hides there, keeps it on its way to the peek
and rises at the peek to fire: it rises to look before it sees, for from down behind the wood
nothing is in view (until 2026-12-09 it rose only for an enemy it saw, and so never rose); a
body that was ordered lower (`gm.order` with a `stance`) stays where it was ordered, at the
peek too, and the crouch of a wary behaviour (`crouch_when_wary`) does not stand up a
body a cover asked to lie. Every other candidate says `stance: "stand"` but a place behind
a low wall, which says `crouch` (*A low wall*).

### A low wall

A solid lower than a character's standing eyes and higher than its crouched ones is cover for
a crouched body (2026-12-11). The places around a solid are weighed with the body as it is;
where a threat sees that body at one of them, the place is weighed again for the same body
crouched, where the simulation puts its chest and its eyes (`stance.rs`), and when that body
is the better hidden there the candidate says `stance: "crouch"`. The heights are the
character's own, against the top of the solid: no height of a wall is assumed, so the same
wall is no cover for a soldier that stands, cover crouched, and no cover at all for one who
sees over it crouched; a wall lower than a crouched body hides nobody, and offers no place
prone (a wall is no fallen trunk). A character asked with its body down (ordered into a stance, or on
its way into one) gets the same answer: a place is cover standing where it hides the body
standing tall, and the crouch's where only a crouched body is hidden there, so a soldier on
its way down behind its wall is not led off it. A behaviour that takes the place goes down
into the crouch to hide, out of the threat's sight, keeps it on its way to the peek and stands
up at the place itself to fire: its standing eyes see the first threat over the wall, so the
peek is the point itself and it steps nowhere. The query casts at most two more lines per
threat for a place a standing body is seen at; a world where no behaviour with the cover
numbers has such a wall in reach hashes as it did.

### The cycle

The behaviour asks for the best **reachable** candidate with some protection every 30 ticks
(multiplied by the time factor), and only without one for the best that conceals
(concealment 0.5 at least; never with a `concealment_weight` of 0); it asks so while it peeks
neither. It keeps its cover unless the best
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
| **hide** | Goes back to the point itself, facing the threat, and stays down there; it does not fire (*Seen at its cover*, below) | 2 s, × the time factor, and the way back from the peek |
| **peek** | Steps sideways to the peek point, eyes on the threat, and fires from there | What it takes to spot, react and fire (`peek_s`, below); cut short, back to hiding, when it stays down (below) |

How long a peek lasts is data with names (`gamecraft-sim/src/ai.rs`, 2026-12-06): the step
out to the peek point at its walking speed (else 1 m/s, `PEEK_STEP_SPEED_MPS`), plus the time
to know the enemy fully from what it knows of it already (what it was told counts) where the
peek point looks at it, by the perception numbers (the spot time at that range and light:
`(1 - knowledge) * spot_time_s * time factor / spot gain`), plus its reaction time unless it
has waited it, plus `PEEK_FIRE_S` (2 s) of fire. The sighting (spotting and reaction) is at
most `PEEK_SIGHT_MAX_S` (6 s): an enemy it cannot spot in that time it ducks back from. An
enemy beyond its view range from the peek point is one it cannot see at all: the peek is the
step out and its reaction, nothing to fire at. A soldier that spots its enemy at the peek
fires there for `PEEK_FIRE_S` before it ducks, whatever is left of the peek. Until 2026-12-06 a peek was a fixed 2.5 s, of which the step
out took a second: with the regular's numbers (known in 2 s at half the range, reaction
1 s) that was too little to spot and react, so a soldier in cover never fired.

A place is cover only where the threats see neither its eyes nor its chest (2026-12-06), of
the body that would stand there: a soldier that stands behind a wall of 1.5 m is seen over
it, so that is no cover for a standing body. It is cover crouched (*A low wall*), as the
places behind a fallen trunk are weighed with the body that fits under them (*A fallen
trunk*), and the behaviour goes down into that stance there and rises at its peek to fire. A
behaviour that finds no cover for any of them in reach holds and fires where it is.

**It stays down** (2026-12-23) from a stress of 0.6: while the rounds keep coming, until they
stop and its stress has fallen back below (at 0.1 a second: a few seconds after the last near
miss). So does one whose launcher is empty, until the reload is done or for good when it has
nothing to reload from, and one with less than 0.3 of its health (`wounded_below`, 2026-12-25). One
that stays down keeps its cover for as long as it knows an enemy at all (`calm_s`), also when its
search is over: it does not walk back to its post through the enemy's sight.

**Seen at its cover** (2026-12-23). Whether a cover hides it is judged by sight and not by a
distance: the lines from where it last knew each threat to its own eyes and chest, the ones the
query casts for a place. It looks when it is down at the point (at once when it sees an enemy
from there, else every 30 ticks) and when its pause ends; on its way back nothing is cast. The
cover's `protection` becomes the share of the threats that the look found not to see it. When
one does see it, it goes to the best reachable cover that hides it from more of them, at most twice in a row
(`cover_tries`, counted anew once a cover hid it); not when an enemy it sees is within
20 m (`close_fight_m`), one that walked round the wall: it would have that one at its back.
Without a better cover, and always as a member
of a team in contact, which keeps the cover its bound gave it, it fights the enemy it sees from
where it is, as anyone without cover does, and never walks to and fro between two places that
do not hide it. In the leaves nothing changed: what hides it there is not a wall
(*Concealment*).

**An enemy who comes round it** (2026-12-25). Down behind its cover it faces the first of the
threats it knows, and what comes from its side or its back it does not see. It hears it: a sound
an enemy makes nearer than `close_fight_m` and outside its field of view while it faces that
threat turns it to where the sound came from. It stays down and turned there, and does not step
out to its peek, until `ai::EXPECT_S` (4 s) after the last such sound, or it sees an enemy, whom it
fights as above. A member of a team in contact turns too, but its step of the bound goes on. In a
world with `sound` settings a step gives him away before he fires; in one without them only a shot
is heard. An enemy who comes round within its field of view it sees as it did.

Until 2026-12-23 it fought from where it stood whenever it saw its enemy from within 0.7 m of
the point, and a peek point is often nearer than that: once it had stepped out it stayed in the
enemy's sight for the rest of the fight. That rule came with the longer peek of 2026-12-06,
which is what makes a man in cover fire; the peek is as long as it was.

**A stance that was ordered** (`gm.order`, `gm.group`) is the stance at rest, in cover and on
every other way. On the way to a cover in contact, out of a team and in a bound, the character
stands up and runs as it would without the order, and takes the stance again when it is there
(2026-12-23: made to crouch it walked there at a crouch's pace, under fire). `stay_low: true`
beside the stance (a tag `stay_low`) keeps it down on that way too. `crouch_when_wary` is the
behaviour's own and holds on the way as it did.

`ai.inspect` says which of the threats it knows see it now (`seen_by`) and why it moves or stays
(`why`):

| `why` | What it does |
|---|---|
| `to_cover` | On its way to the cover it chose |
| `step_back` | Going back to the cover point after a peek, or the last step of the way there |
| `pause` | Down until its pause is over |
| `suppressed`, `no_rounds`, `wounded` | Stays down, and for which of the three |
| `expects` | Down, turned to an enemy it heard come round its cover |
| `no_peek` | Down: there is nowhere to step out to from here |
| `in_leaves` | Hidden in vegetation, waiting |
| `nothing_hides_it` | Seen at its cover with no better one in reach: fights from where it is |
| `step_out`, `at_peek` | Stepping out; looking and firing |

### Concealment

A character whose cover protects from no threat and hides it in the leaves (concealment 0.5 at
least; `ai.inspect` says `concealment`) is **concealed**, and acts differently:

- It does not step out to peek: it waits in the leaves.
- It holds its fire at an enemy farther than `concealed_fire_range_m`, because a shot shows
  its shooter for two seconds (*Perception*); it fires at one within that range, and at
  whatever engages it: an enemy revealed by its own shot, one whose trigger is held, or one
  whose near miss stresses it.
- A shot it hears does not send it searching, and an enemy it still knows but cannot see
  from the leaves does not draw it out: it stays hidden while what it knew of that enemy
  has not faded (over `calm_s`). Once it knows no enemy out of sight, it searches where it
  last saw it, as anyone does; a guard then returns to its post.
- Hard cover wins: in a bush, any protecting wall in reach is taken; behind a wall, it never
  leaves for a bush.

Without the numbers of concealment (all at their defaults, or a weight of 0 for the query
and the choice) a behaviour takes cover exactly as before: a world without plants, or with
behaviours that set none of the numbers, hashes as it did. A hedge is concealment too: its
places are scored with what the leaves of the slab between two plants leave, so a line of
riflemen behind a hedge row is hidden wherever it stands along the row, and not only behind
every second segment.

## A post is held

Since 2026-12-31 a guard that is set to stay stays: `mode: "guard"` with `search_s: 0` and
`cover_search_m: 0` (its default). It turns, changes stance and fires from where it stands, and
nothing it sees or hears moves it:

- a shot it hears, or an enemy it loses (one it saw only because its shot showed it, two
  seconds long), turns it that way for the tick its search lasts. Until then it also ran
  towards the place in that tick, 8 cm at a time; a return ends within a metre of the post, so
  nothing brought it back, and a guard near the edge of a roof went over it;
- an enemy farther than `engage_range_m` it aims at and waits for, where any other behaviour
  runs towards it.

One that is pushed more than a metre off its post still walks back to it, and a guard with a
search time or a cover radius leaves its post as it always did.

## The edge of a drop

Since 2026-12-31 no step of a behaviour's own (a patrol's, a fighter's, a search, a way to
cover, a follower's, a worker's, with the course avoidance chose for it) takes a character off
the ground into a landing that would cost it health. It stands at the edge instead, and a
character that stands there is held back as at a wall (`nav.held`, by nothing).

- **What hurts** is what a landing costs by the rule of [`falls.md`](falls.md), for this
  character: its health, its boots, deep water below. One without a `health` is hurt by no
  fall, so it goes on over the edge as before.
- **Where it is looked at**: where the movement takes the step (`motion.rs`,
  `a_drop_that_hurts`), when the ground under it lies more than a step (`STEP_HEIGHT_M`) lower.
  One look ahead tells a crack it comes over before it has fallen a step from a street, and a
  sill it would fly past from a floor. A step that stays on the ground costs no look; one at an
  edge costs two, the look ahead and the ground where it stands instead.
- **What still goes over**: a jump down, a vault, a ladder or a door its way means (an off-mesh
  link), a character something pushes, one a player or an agent drives.

## A patrol and its alertness

A **patrol with the numbers** (any of the table above) walks its route by its alertness. Its
**mode** is derived every tick from what it knows, what it hears and what it remembers
(`ai.inspect`, `patrol.mode`):

| Mode | When | What it does |
|---|---|---|
| **calm** | below `wary_at` | Walks its route at its walking speed |
| **wary** | from `wary_at` (default `aware`): it heard a shot, knows an enemy it cannot see, or is stressed, or was put in that alertness | Walks at `wary_pace`; stands `wary_pause_s` at each corner of its route, once per corner, looking towards the enemy it knows best or the last shot it heard; turns to look at a shot the moment it hears it and stands `wary_pause_s` |
| **alert** | from `alert_at` (default `combat`), or an enemy it reacts to without seeing it | Leaves its route to search where it last knew that enemy or heard that shot, for `search_s` counted from leaving, and returns to the corner of its route it was walking to; once per place, until it is calm again |

A shot heard is remembered for `wary_s`, then forgotten. A patrol that lost sight of an enemy
it saw leaves at once (a seen enemy is combat alertness), searches where it last knew it,
once per place, and returns to the corner it was walking to; where before it searched the
same place as often as it lost the enemy. What it remembers (the shot, the pause, the corner
it paused at, the place it searched) is state of the simulation, written to the hash under its
own mark and only while some patrol remembers something (*The hash*).

The state machine chooses the state as for every behaviour
(`design/state-machines.md`); what it chose is then ruled by the leaves and by the patrol's
alertness for a behaviour with the numbers (`behaviour.rs`, `Mind::kept_or_left`): one hidden
in vegetation keeps its state, a patrol on its route stays there and remembers the shot
instead of searching it, and a patrol that lost an enemy searches once or returns. Where the
rule decides otherwise, the machine is put back in the state of what the brain does, so a
graph of a pack's gets the same rule. A patrol without the numbers searches towards a shot as
it always did, and guards are not touched by any of this.

**A stance from alertness** (2026-12-08). A patrol with the numbers can be told to take its
stance from its mode: `crouch_when_wary` (a flag of the behaviour, `ai.set`, default off).
While its mode is wary or alert, every input it writes asks for the crouched stance, walking,
standing, looking and fighting alike and in whatever state it is (a wary patrol that walks on
crouches, so does one that searches where it last knew an enemy, and one that fires from
cover); once it is calm again it asks for what it asked before. A stance ordered with
`gm.order` wins: one ordered to stand or lie keeps that. The flag alone is one of the AI
numbers (the mode is derived from what the patrol knows, which needs the knowledge), so a
behaviour that sets only it knows its enemies gradually and has a patrol's mode; a world
where nobody sets it, or where nobody is ever wary, hashes as it did, since the stance is
what the input asks for and nothing is kept. A cover that names a stance owns the body's (a
fallen trunk's, a low wall's): it goes down into it to hide and up from it to fire, and the
crouch of wariness does not stand it up over the wood or the wall.

**A guard takes the same flag** (2026-12-11). It has no route to leave and keeps no shot of
its own (one it hears it searches for, as any behaviour does), so its mode is its alertness
alone: while that is `wary_at` or higher it asks for the crouch, and alert from `alert_at` or
while it reacts to an enemy it does not see. A guard that hears a shot crouches from it until
it is calm again, on its way to look and back at its post; one that fights crouches from the
tick it engages on for as long as the fight lasts; calm at its post it stands. Without the
flag nothing changes, and an order to stand or lie wins as it does for a patrol.

## Teams

A **team is data**: a `team` component on an entity of its own (made by `team.add`) that lists
its members by entity id, names a leader and gives a spacing, with what a told knowledge is
worth and the step of the bounds. It names no thing in a game world: a squad, a section or a
pack is what a pack calls it. The members are characters of one side (a behaviour's `team` or
a `team:<tag>`), none in two teams; a member without a behaviour gets one with the defaults,
except the player's own character and a leader the data names (below). The rules of rule 7
hold: a member removed, down or no character any more is left out of
everything, and nothing goes through an id that is not there.

| Field | Default | Range | Meaning |
|---|---|---|---|
| `leader` | the first member by id | a member, or null | Who leads while it is there and standing |
| `members` | (required) | 1 to 32, none twice | The squad, by entity id |
| `spacing_m` | 3 | 1 to 100 | How far each follower keeps behind the one in front of it |
| `share_delay_s` | 2 | 0 to 3600 | Seconds after a member first knew an enemy before the others are told |
| `share_loss` | 0.2 | 0 to 1 | What a told knowledge loses (0.2: told at 80 %) |
| `bound_s` | 20 | 1 to 3600 | Seconds one half moves in the bounding overwatch before they swap |
| `formation` | `file` | `file`, `wedge`, `line` | The shape the followers keep out of contact |

**Who leads is derived, never stored twice.** The members that can act (there, a character
with a behaviour, not down) are ranked by id, and the leader named counts with a behaviour or
without: a player leads by its own input (2026-12-06). The leader named leads while it is
among them; when it is removed, goes down or is taken out of the team, the next member by id
leads, round the file, and with no leader named the first member by id does. A member an
agent took over (`sim.input`) still counts: a squad follows a player who leads it.

**A leader without a behaviour.** `team.add` and `team.set` give no behaviour to the leader
the command names, to a character tagged `player`, or to one an agent drives while playing
(an input stored by `sim.input`, or taken over): given a default one, its behaviour would
decide over its player's input from the next tick (a player made the leader of its fire team
turned and fired without any input). Such a leader's side may be left out: a player with no
`team` of its own leads a team of one side. Left out, the first member leads and gets a
behaviour as any member does; `team.set` never gives the leader one.

**The formation** (2026-12-08). Out of contact every follower keeps its place behind the
leader, the way the leader faces (rank 1 is the first follower by id), and walks to it, in a
straight line or over the navigation mesh as its own behaviour asks (`path`), giving way to
the others as it walks. Within 2 m of its place it walks, from farther it runs. The leader
acts on its own behaviour: a patrol leads the file along its route, a guard stands with the
file behind it. A member without a behaviour that decides holds still. The place is
`teams::offsets(formation, rank, spacing_m)`: so far back and so far out to the leader's
right, on the leader's height:

| `formation` | Back | Out | Shape |
|---|---|---|---|
| `file` (default) | `rank * spacing_m` | 0 | Each follower behind the one in front of it |
| `wedge` | `k * spacing_m` | `±k * spacing_m` | Pairs behind the leader: pair `k` (`k` is `(rank + 1) / 2`) a spacing farther back and farther out |
| `line` | 0 | `±k * spacing_m` | Pairs beside the leader on its line, each a spacing farther out |

Of a pair the follower with the lower id (an odd rank) is on the leader's **right**, the
forward turned a quarter clockwise seen from above (`teams::place`). `WEDGE_BACK_SHARE`,
`WEDGE_SIDE_SHARE` and `LINE_SIDE_SHARE` (1 each) are the named constants the offsets are
shares of. The line of a team is centred on its leader; the `line` of `gm.order` centres the
whole line on the point, with its first member at an end. `team.add` and `team.set` take
`formation` by name (`column` is the game master's word for the file, and is taken too);
`team.inspect` shows it. In contact the formation is left for the bounding overwatch, as the
file was.

**A leader that waits** (2026-12-08). Out of contact, when a follower that falls in (not a
guard on its post, not one taken over) is further than `WAIT_FOR_M` (15 m) behind its place,
counted along the leader's facing (a follower beside its place is not behind), the leader
stands until that follower is within `WAIT_UNTIL_M` (5 m) of its place, or is no follower that
falls in any more, or `WAIT_MAX_S` (30 s) passed: then the leader goes on, and waits for that
follower no more until it has been near its place once, so a member that a wall, a door or an
order holds up never freezes the team. A leader without a behaviour that decides (a player's,
one taken over) waits for nobody. `team.inspect` says `waiting_for`: the follower, since which
tick and how many seconds the leader waits at most from now on; null while it leads on. What a
leader waits for is simulation state, hashed under the teams' mark only while a leader waits
or gave a follower up: a world where no leader ever waits hashes as it did.

**A follower with a post keeps it** (2026-12-06). A member whose behaviour is `guard` was
set to watch from where it stands (a roof, a gate): when the team forms up it does not fall in
behind the leader, but keeps its post and its facing until the team is in contact and bounds.
A leader who wants it along changes its mode (`ai.set {mode}`), as it changes any other
order.

**Shared knowledge.** What a member with the skill numbers knows of an enemy is told to every
other member that decides, once it has known that enemy for `share_delay_s`: at
`knowledge * (1 - share_loss)`, with where the telling member last knew the enemy. The member
told keeps the better of its own knowledge and the told one, and remembers who told it
(`ai.inspect`: `from`, null when it sees the enemy itself). A member that is down or taken
over tells nothing and is told nothing; an enemy that is down or gone is not told about. Told
knowledge raises no state by itself: it is a threat a cover is weighed against, it makes the
member aware, and it puts the team in contact. One telling per enemy and per tick: the member
that knows it best tells (equals: the lower id).

**Contact as an event** (2026-12-08). A game master and a game's scripts need to know when a
team meets the enemy and when the fight is over, without reading every brain. So the tick a
team, or a behaviour on its own (in no team), first **reacts to an enemy it can name** (alert,
engaging, or searching for one it lost) is said once as a `contact` event of `sim.step`:
`{tick, event: "contact", team, entity, enemy, position}`: `team` the entity with the
component (left out for a behaviour on its own), `entity` (`$who`) the member that first knew
the enemy (the one that sees the enemy it reacts to, else the first by id that reacts, else
the first that knows one), `enemy` (`$target`) the enemy it reacts to, else the one it knows
best, and `position` where that member last knew the enemy. While any member reacts or knows
any enemy at all the contact lasts, and whom it is about follows the best informed; once
nobody knows any enemy any more for `CONTACT_LOST_S` (10 s), that is said once as
`{tick, event: "contact_lost", team, entity, enemy, position}`: the member that knew an enemy
last, the enemy and where it last knew it. A contact that returns within the time is the same
contact (nothing more is said); a new one after a loss is a new `contact`. What is known of an
enemy fades over `calm_s` before that, and a search for a lost enemy counts as knowing, so a
peek at a cover, a bound and a search for what was lost are one fight. A contact in which
nobody can name an enemy (a behaviour without the numbers that only heard a shot) says
nothing: it is said when one of them can. Triggers wait for both like for any event
(`{"event": "contact", "who"?, "target"?}`, `{"event": "contact_lost", ...}`), with the member
and the enemy as `$who` and `$target`. What is kept to say it is a report of the state, never
a decision: it is in no hash, and a trigger on it changes nothing until it runs.

**Reporting what was seen** (2026-12-11). A team that meets the enemy says what it sees, in
words an agent reads, as a soldier reports over the radio: who, what, how many, where and
when. The tick a member with the AI numbers (a behaviour that sets none of them knows an
enemy too little to report one) **first sees, by its own eyes, an enemy it has noticed**
(knowledge `REACT_KNOWLEDGE`, 0.25) **that nobody of its team reported in this contact**, it
says once what it sees as a `report` event of `sim.step`:
`{tick, event: "report", team, entity, enemy, position, count, bearing_deg, distance_m,
place, again?}`:

- **Who**: `entity` (`$who`), the member that reports: of the members with something to
  report, the lowest id. A member that is only told of an enemy never reports it: `seen` is
  perception's own.
- **What and how many**: `enemy` (`$target`) is the nearest enemy it sees that nobody
  reported (the lower id of equals); `count` is how many enemies it sees now.
- **Where**: `position` is where it sees the enemy (its chest); `bearing_deg` and
  `distance_m` are from the reporter to the enemy, the bearing clockwise from north as the
  map's ruler; `place` is the smallest named `zone` the enemy stands in (the porch of a
  yard, not the yard), absent in the open.
- **When**: the tick.

Each enemy is reported once a contact; a lost contact arms the reports again; a member says
at most one report a tick, and one report covers every enemy its reporter is the first to
tell of. A behaviour on its own reports too, with `team` left out.

**Reported again when it changed** (2026-12-11). One report per enemy a contact is too
little for a fight that moves and too much is noise, so the contact is reported **again when
it changed**, and never more often than the team's numbers allow. The numbers are data of
the `team` component, written only when they differ from their defaults and refused naming
the field:

| Field | Range | Default | What it says |
|---|---|---|---|
| `report_moved_m` | 1 to 1000 m | 50 | How far from where it was reported last an enemy must stand to be reported again |
| `report_every_s` | 0.1 to 3600 s | 5 | The least time between two reports of the team |
| `report_down` | on or off | on | Whether an enemy the team reported going down is reported |

A behaviour on its own goes by the defaults. The event is the same `report` event, with the
same words by key, and says why it was said again in `again` (left out for a first sighting,
so that the JSON of a first sighting is as it was):

- **`moved`**: an enemy the team reported in this contact is seen `report_moved_m` or farther
  from where it was reported last, by a member that sees it: the report says where it is
  now, and the move is measured from that report the next time (a soldier working his way
  along a wall is a report every 50 m, not every second).
- **`count`**: a member sees a number of enemies that differs from the `count` it said last
  (from the team's last report, for a member that said nothing yet): said about the nearest
  enemy it sees, with how many it sees now. A count is what the reporter sees, so one that
  changed and changed back says nothing; and it is judged per member, so two members with a
  different view (one behind a wall) do not answer each other for ever.
- **`down`**: an enemy the team reported in this contact went down, and `report_down` is on:
  said by the member that saw it go down (else the first by id with the numbers), where it
  lies, once; nothing more is said of that enemy. With `report_down` off the count, which
  changed, is still said, but the enemy that went down is not named.

What keeps it bounded, so a reader is never flooded: a repeat is said only when the team's
last report is `report_every_s` old, at most one a tick and one a `report_every_s`, and only
what still holds then (an enemy that moved and moved back before the clock was up says
nothing: a report of the state, not of a history); a move is said once per place and a down
once; at most 64 enemies of a contact are kept as reported (the lowest id is forgotten
first). And **a new enemy is news**: it never waits for the clock, and its report starts the
clock over. So a member says at most one report a tick, a repeat never comes in the tick of
news, and besides its news a team says at most one repeat every `report_every_s`, however
many members and enemies there are. A team that wants it all sets `report_every_s` to a tenth; a game master who wants
quiet sets it to an hour and hears only the news.

**The words.** The engine holds no English: the event carries its words by key and the
language files give them ([`locale.md`](locale.md)). `direction` is the point of the compass
the bearing lies in (eight of 45°, each centred on its own bearing); `key` is
`report.sighting.<direction>`, or `report.sighting_at.<direction>` where the enemy stands
in a named place; `args` are `who` (the reporter's name, its id when nameless), `count`,
`distance` (rounded to ten metres, never less) and `place`; `text` is the key resolved in the
language in use. The engine's own `en` and `nl-BE` files hold the words (`gamecraft-project`)
and a pack's files override them. A trigger waits for it (`{"event": "report", "who"?,
"target"?}`) and relays it with a `message.show` whose `text` is `$report`: the words by key,
so that every player reads them in their own language; elsewhere `$report` is refused by
`trigger.add`. A script reads `event.key` and `event.args`. `ai.reports` lists the reports of
the run, oldest first, for a character, for a team or for all.

Everything of it is what the simulation already knew, kept beside the contact's own report
and in no hash (the book of what was said is a report of the state too: the same world steps
to the same hash with the repeats said or hushed): nothing of a decision depends on whether a
report was said.

**Contact and the bounding overwatch.** A team is in contact while any member that decides
reacts to an enemy (alert, engaging, or searching for one it lost) or knows one well enough
to react to it (knowledge 0.25, seen or told). Then, before the behaviours decide:

1. **Taking cover** (at most 15 s, the cover cycle's own limit): every member with
   `cover_search_m` goes to a cover, kept or changed as out of a team, but for a team a
   cover is a place **behind a solid that shelters it**: the candidate rings that solid, and
   the point lies at least `BOUND_BEHIND_M` (0.5 m) behind the solid's centre as the first
   threat sees it (2026-12-07). Among those it can reach that protect from at least
   `BOUND_MIN_PROTECTION`, it takes **the nearest that no team mate stands on or is going
   to** (`BOUND_FRIEND_M`), of equal length of the way the better protecting and the better
   by score; where a friend is on every one, the nearest all the same (2026-12-07: by score,
   whose crowding is soft, a member that was told of the enemy last found the wall next to
   it taken and walked ten metres along the row to an uncrowded point). Chosen, a cover is
   kept while it protects as a bound needs; one that is not a cover of the team (where the
   soldier stands in the shade of a far row, a bush) is left for one as soon as the team has
   one in reach, and where none is, the cycle's own choice among all. A holder without a
   cover takes one the same way. A member
   still reacting has not settled, nor has one that knows no enemy yet: the team is in
   contact, so it is told within `share_delay_s` and takes cover then (2026-12-07; before it
   counted as settled in the open, and the bounds began with it standing there). The bounds
   wait for the others to be down behind a cover.
2. **Bounding**: the members by id alternate between two halves (even and odd rank). Each step
   of `bound_s` one half moves from cover to cover towards the threat while the other half
   holds its cover and peeks from it, firing at what it sees. Then they swap.
   **The next cover of a bound** (2026-12-07) is chosen among the covers to bound to of the
   query: sheltered by the solid they ring, as for taking cover (a point on the enemy's side
   of a wall is protected too where the row beyond shades it, and by progress comes first,
   but a bound there is a bound past the row into the open; one beside the end of a wall is
   sheltered by it, but is no place of the row), or **hidden by the relief of the terrain**
   (2026-12-11: dead ground behind a rise as the threat sees it, `protected_by` null; where
   no solid is in reach the team bounds along the relief, from fold to fold, and before this
   a member without a solid ahead held behind the cover it had for the rest of the fight);
   that the member can reach, that protect
   from at least half the threats it knows (`BOUND_MIN_PROTECTION`), that lie at least a
   metre on towards the first threat, and that no team mate stands on or is going to
   (`BOUND_FRIEND_M`, 2 m), nor whose peek is where a team mate stands or is going (within
   `COVER_ARRIVE_M`: the peek is where its holder stands to fire; two covers 4 m apart have
   peeks 1.5 m apart and are two covers). Progress is measured along the bearing to the
   threat and counted in steps of `BOUND_BAND_M` (2 m): of the covers that gain as much,
   **the one with the shorter way** (the length of the way is the exposure of a bound:
   nothing hides between two covers), of equal length the better score (2026-12-07: as the
   distance closed to the place the enemy was seen at, and to the decimetre, a diagonal
   bound of 15 m beat one straight ahead of 10 m, and the members closed in on that place
   and chose walls beside each other). A place the relief hides must also close on the threat
   by at least half the length of its way (2026-12-11): dead ground runs along a fold, and by
   progress alone a member shuttled from one end of the last fold to the other for a metre
   and a half of bearing. The query is asked with the threat as the place to make progress towards, so that
   the way to and the peek of the covers that lie towards it are looked for (*The query*).
   At each it hides 2 s, then peeks as out of a team: steps out, spots, fires, ducks, and
   goes on when the peek is over, or at once when the cover has nothing to peek from (before,
   it hid there for ever). Without a cover ahead, it holds where it stands when that still
   protects as a bound needs (it peeks from there as a holder does, and asks again in turn),
   else it takes the best protecting cover it can reach that is not where it stands; where
   nothing protects, what it has.
   **A holder** keeps the cover it has and chooses no other (without one it takes a cover,
   as above); one on its way when its half's step ends goes on to the cover it is bound for
   (a bound once begun is finished, not stopped in the open: before 2026-12-07 it stood
   where the step caught it until its turn came again); on its way it keeps the cover of its
   bound while it still protects from as many threats as a bound needs, and for nothing
   else: the cycle, asked as out of a team, sent it back every 30 ticks to the nearest point
   that protected, which with cover in depth is the ground it had just left, in the shade of
   the row ahead, and it walked 2 m to and fro for ever (found by logging). A member without
   the cover numbers holds where it is and fires.
3. **Holding fire for a comrade** (2026-12-07): nobody of a team fires while a team mate that
   is not down has its chest within `HOLD_FIRE_ANGLE_DEG` (5°) of the line from its bore to
   its target's chest, or within `HOLD_FIRE_CLEARANCE_M` (0.5 m: a body is wider than that
   cone at a few metres) of it, and nearer along that line than the target; nor while a
   team mate's chest is within `HOLD_FIRE_BESIDE_M` (1 m) of its bore at all: there the
   friend's arms and what it holds reach the line of any shot (two soldiers that share a
   point stand this close, and the first round took the friend's arm). It aims on and
   holds its trigger until the friend is past, from cover, from a peek or in the open, with
   the skill numbers or without: whoever has a team. A character without a team holds for
   nobody. Holding the trigger is decided every tick, and a shot the behaviour asked for
   earlier is not kept for it: a character whose behaviour decides its input fires only when
   the behaviour pulls the trigger in that tick and its weapon is up. Before 2026-12-07 a
   soldier that asked to fire while it ran to its cover (weapon down) fired that shot in
   the tick the weapon came up, beside the team mate it was then holding its fire for
   (`held-weapon.md`: a player's asked shot is kept, and still is).

A cover is a place no threat sees, neither its eyes nor its chest, so nobody fires from
behind one without stepping out: in a team too, the fire comes from the peeks (2026-12-06;
before, a chest behind a low wall counted as cover, and the members fired over it). A low
wall is cover for a crouched body (*A low wall*, 2026-12-11): standing up over it is that
cover's peek.

Everything is in id order, `f64` and without a random number. The entities with a team are
found when the world is taken over, so a tick never walks the world for them.

## The commands

- **`team.add`** makes a team: a new entity with the component, where the leader stands (or
  `at`), its members by id, name or `tag:<tag>`; `team.set` changes only the fields given
  (`members` replaces the list, `leader: null` clears the leader), `team.remove` takes the
  component and the entity when it carries nothing else, and `team.inspect` shows the teams:
  who leads now, every member with whether it is there, down or taken over, its rank in the
  formation and its half, and, while playing, whether the team is in contact, its overwatch
  and the follower its leader waits for (`waiting_for`). `formation` names the shape the
  followers keep (above). All four work on the running world as on the document (rule 6);
  every refusal names the parameter. The `leader` given gets no behaviour when it has none:
  it leads by its own input (above).
- **`ai.set`** sets the numbers, on the document and on the running world (rule 6): a
  character by id or name, `tag:<tag>` or a list of those (a squad in one command), and a
  character without a behaviour gets one with the defaults. The rest of the behaviour (team,
  mode, route, ranges) stays. The numbers of concealment and of a patrol's alertness
  (`concealment_weight`, `concealed_fire_range_m`, `wary_at`, `alert_at`, `wary_pace`,
  `wary_pause_s`, `wary_s`) are set the same way, as are the numbers of its `held` block
  (`held_after_s`, `held_tries`), and so is `crouch_when_wary`, the stance from alertness
  (above; one of the numbers, and `ai.inspect` shows it); `alert_at` below `wary_at` is refused,
  naming `behaviour.alert_at`. `graph` names the state machine it decides with (a graph of
  `graph.list` with `behaviour: true`, or `behaviour` for the engine's own): whether it is
  there and can be run is said when the simulation starts, in its problems. Refused, naming
  the number, for one outside its range; refused with nothing to set.
- **`ai.drive`** gives, changes or ends the order that drives a seated driver (*Driving*):
  `to` and `speed_mps` while it drives, either left out (or `to: null`) to end it. Play scope.
- **`ai.inspect`** shows what a character's behaviour is made of, the times and the aim error
  they make now, and, while playing, its state, its alertness, its stress, what it knows of
  every enemy (with who told it of it, `from`, when it did not see it itself) and the cover
  it chose with its phase, the seconds left, its protection and its concealment; for a
  patrol, `patrol`: its mode, the seconds left of its pause and where the shot it remembers
  was heard (`noise`, null without one). `squad` is the team it is a member of, with its
  role and rank; `graph` is the state machine it decides with: the one it names, the one
  it runs or would run (`refused` says why not the one it names), and while playing its state,
  what it was fed and what it found odd. A read.
- **`ai.reports`** lists the reports of the run (*Teams*, *Reporting what was seen*), oldest
  first: every `report` event with its words by key and `text` resolved anew in the language
  in use; `entity` keeps those of a character or of a team. A read.
- **`query.cover`**: the query above, best first, for a character or a point and threats
  given as points or entities, or left out for the ones the character's behaviour knows of;
  every candidate says `protection` and `concealment`, a plant's point has `source:
  "plant"`, and `protected_by` names the solid that protects it (2026-12-07; null for the
  relief of the terrain or without protection). The weight is the character's
  `concealment_weight` (0.5 for a point). A read.

## Driving

An **order that drives** is `ai.drive {entity, to, speed_mps?}` for a character seated in a
driver's seat (`physics.md`, *Seats*): the vehicle of its seat is steered towards the ground
point `to` at `speed_mps` (0 to 50, 8 by default). The controller is **pure pursuit**, in the
simulation's own arithmetic (sums, square roots and a portable arc tangent: the same bits
natively and in wasm):

- The point aimed at is on the straight line from the vehicle to `to`, a **look-ahead** ahead of
  it: 4 m at least, and the distance it covers in 0.8 s at the speed it goes. The steering is
  `wheelbase x atan(2 wheelbase sin(alpha) / lookahead) / max_steer`, `alpha` the angle between
  the vehicle's facing and the point aimed at, the wheelbase the distance between its steering
  and its driven wheels (0.1 m at least), clamped to -1 to 1.
- The throttle holds the speed: the error to the speed wanted (0 below 0.5 m/s of it), times
  0.3 per m/s, plus a share of the brakes at 0.25 per m/s when it goes too fast; the brakes
  also come on towards the point (a stop from `2 x speed^2 / distance` away, at 2 m/s^2) so that
  it arrives at a walking pace. The stop is planned at what the vehicle's brakes can give now
  (`braking_mps2`): one that brakes with less than twice the plan, a laden 30 t dumper on
  gravel at 1.7 m/s^2, is planned at half of what it has and braked in proportion to that, and
  so stops within reach of its point; planned at the 2 it has not, it rolled 3 m past, turned
  round and came back at speed, time after time (2026-12-21).
- The order is **over** (`arrived`) within 2 m of the point at 0.5 m/s or slower, and **given
  up** (`gave_up`) when 30 s passed without coming nearer than before. Both stay in the order,
  and the simulation drops the order: the vehicle keeps the last input it was given until
  another comes.

The order is kept per driver (hashed under a mark of its own, only while one has one) and ends
when the driver gets out or gives an input of its own (`sim.input` with `throttle`, `steer` or
`brake`), when the driver goes down (since 2026-12-28: from the tick a driver is down its seat
asks nothing, as an empty seat, and nothing brakes the vehicle; the order ends with its reason
among the simulation's problems, and `ai.drive` is refused for a driver that is down until it
is up again; `physics.md`, *Seats*), when the vehicle or its seat goes, and when `ai.drive`
comes with `to` left out or null. `ai.inspect` shows it (`drive`: `to`, `speed_mps`, `arrived`,
`gave_up`, `since_tick`, `distance_m`, `vehicle`, `seat`). A character that sits in no driver's
seat is refused, by name, with the way out (`vehicle.enter`). No road network and no navigation
mesh for vehicles: the order drives straight across the ground the physics gives it, and a wall
is not gone around (*What is not here yet*).

Proven by: the sim's controller reaching a point 20 m off within its tolerance to the tick, the
order of a driver that goes down ending without a brake (the sim's `dead_driver` tests), the
engine's `ai.drive` and `ai.inspect` and their refusals, and the `vehicle-seats` scene of
`gamecraft-wasmcheck` (50 m north, natively and in wasm).

## The hash

The knowledge, the alertness, the stress, the settling and the cover are state of the
simulation, not of the document. They are written to the state hash after their own mark, and
only while any behaviour in the world sets one of the numbers: every other world hashes as it
did (checked by `cargo xtask wasm-hash`: the scenarios that set none of them are
bit-identical). What is hashed, in order: the alertness, the stress, the enemy the aim
settles on and for how long, every known enemy with its knowledge, its last known place and
whether it is seen, and the cover (point, protection, corners passed, phase and time left);
and under a mark of its own, only while a cover did not hide some behaviour, that it fights in
the open there and how many such covers it left in a row.

The sounds a character heard since it last decided are hashed by who heard each and where it
started. *Whose* sound it was is written under a mark of its own (`HASH_MARK_HEARD_FROM`), and
only for a listener that searches for cover (2026-12-26): its decision is the only one that
asks whose sound it heard (*An enemy who comes round it*), so two states that heard another
source there act apart and hash apart. Every world where nobody behind a cover hears anything,
or where no behaviour searches for one, hashes as it did.

The teams have a mark of their own (`teams::HASH_MARK_TEAMS`), written only while a team has
a member that acts: what each team knows (who told what, and since which tick), its
overwatch and, only while it is so, the follower its leader waits for and the one it gave up.
Who told is left out of the knowledge of the mark above, so telling changes no hash where no
team acts; a world without teams hashes as it did. What is kept to say `contact` and
`contact_lost` is in no hash.

The patrols have a mark of their own (`patrol::HASH_MARK_PATROL`), written only while some
patrol remembers something: the shot it heard and for how long, the seconds left of its
pause, the corner it last paused at and the place it last left its route to search. A patrol
that remembers nothing writes nothing: a world hashes as it did until a patrol with the
numbers hears a shot, pauses at a corner or leaves its route to search. So `ai-teams`, whose
two leaders are patrols with the numbers, hashes differently from its first contact on, with
the same states, moves and outcomes as before.

The graph a behaviour decides with has a mark of its own too (`behaviour::HASH_MARK_GRAPHS`),
written only while a behaviour runs a pack's graph: where it is in that machine and what it
was fed. The engine's own graph is not hashed: its state is the doing, which the brain's state
already says, so every world on it hashes as it did.

The rhythm of a behaviour that selects its fire mode has a mark of its own
(`HASH_MARK_RHYTHM`, in `lib.rs`), written only while a behaviour has rules: the tick of its
last press of `fire`. A world without rules keeps every hash.

The voice of its side a behaviour remembers has a mark of its own (`ai::HASH_MARK_VOICE`),
written only while some behaviour remembers one: who, where it started and the tick it reached
the ear. A world where nobody hears a voice of its side hashes as it did (*The hash* of
`sound.md`: nothing of a sound a command started is in the hash but what a behaviour keeps
of it).

## Proven by

- `gamecraft-sim/tests/it/recoil.rs`: a launcher starts on its `start_mode` and else on the
  first of its modes; a behaviour puts its selector on the mode its rules choose by range
  (over `safe` from `auto` to `semi`: nothing leaves the muzzle before it is there), fires
  aimed shots half a second apart in `semi`, bursts of three half a second apart in `burst`,
  and at the launcher's rate in `auto`.
- `gamecraft-sim/tests/it/ai.rs`: the knowledge rises to 1 in `spot_time_s` under full
  visibility and never above, and decays to 0 in `calm_s`; an enemy behind a wall is never
  spotted; a near miss raises the stress and the stress decays; a behaviour that sets none of
  the numbers keeps the hash of before; the aim settles and widens with stress.
- `gamecraft-sim/tests/it/cover.rs`: the picker's candidates, protection, score, way and
  peek; the cycle of moving, hiding, peeking and going back down; a cover kept while the
  enemy is however little known, and given up for one a new threat cannot see; two friends on
  one point, the higher one moving; suppression keeping it down; hashes that change only for a
  behaviour with the numbers; a soldier in cover fires from its **first** peek within 14 s
  against an exposed enemy 150 m away, at the same tick every run (2026-12-06).
- `gamecraft-sim/tests/it/roof_edge.rs` (2026-12-31): a guard set to stay, half a metre from
  the edge of a roof, twenty shots from 175 m: it hears them, or sees an enemy out of range, and
  stands on its post to the bit; one that searches stops at the edge of a 6 m drop, goes down
  1.5 m, walks over a crack of 0.3 m and not over a sill or a street; a link, a push and a
  player still go down.
- `gamecraft-sim/src/ai.rs` (`peek_s`): the step out, the spotting at range and light, the
  reaction and the fire, with the cap on the sighting.
- `gamecraft-sim/tests/it/cover_lines.rs` (2026-12-08): two hedge plants close together hide
  a chest in the gap between them and three apart do not, the top of the crown included; the
  places behind a hedge are one cover, concealed and protecting nothing, behind every segment
  and every gap of a row planted 1.6 m apart and behind every segment only of one planted
  0.8 m apart (none twice), the same on the document and in the running world; a lying
  trunk's places are for a lying body (a thicker one for a crouched body, a tall one
  standing), a post is no trunk; a guard takes a log from the alert, engages once it has
  spotted its enemy, lies down behind the wood, is out of sight there, rises at its peek,
  fires standing and hits, the same fight the same hash; an order to stay prone wins over
  the crouch a trunk asks for, at the peek too; a guard that starts in the open in front of a
  hedge goes behind it and is never known well enough to be reacted to from 54 m.
- `gamecraft-engine/tests/it/queries.rs`: a truss of upright and rolled bars is the same to
  `query.line_of_sight`, to the shooter's behaviour and to its round (a line through a gap is
  clear for all three, a line into a bar is blocked for all three and is cover); a wall to the
  neck is no cover: seen by the eyes, fired at, `query.cover` says 0 (2026-12-06).
- `gamecraft-sim/src/ai.rs` (`keep_or_switch`): the best reachable candidate that protects,
  a cover kept against a better one under the margin, a move over the margin and a move from a
  point seen into, a cover missing from the list judged by what it was chosen with; cover
  before concealment and concealment before the open, a bush never taken under a weight of 0.
- `gamecraft-sim/tests/it/cover_plants.rs`: the query reports concealment in and behind a
  bush and the document agrees with the running world; hard cover comes before concealment and
  a weight of 0 gives the list of a world without plants; a guard without hard cover hides in
  a bush where a distant enemy never gets to know it (counted over 15 s) while with a weight
  of 0 it does; hidden, it holds its fire beyond 20 m, answers when the enemy engages it,
  holds again, and fires within 20 m; a heard shot draws a character out of cover but not out
  of concealment, and it goes to look once what it knew faded.
- `gamecraft-sim/tests/it/reports.rs` and `gamecraft-sim/src/reports.rs` (2026-12-11): a
  contact is reported again when an enemy moved farther than the team's `report_moved_m`,
  measured from the last reported place; a repeat waits for `report_every_s` and a new enemy
  does not; a count that changed is said once the clock is up if it still holds, and two
  members with a different view do not answer each other for ever; an enemy that went down is
  reported once, and not named with `report_down` off; a behaviour on its own goes by the
  defaults; and the same world steps to the same state hash with the repeats said or hushed
  (`src`, a unit test). And a
  member reports once what it sees, by a bearing and a distance, the tick after it first saw
  and noticed the enemy, and not again; it waits until the enemy is noticed; the place is the
  smallest named zone the enemy stands in; a member that is only told reports nothing and one
  without the numbers never does; the bearing is clockwise from north, each point of the
  compass is 45° wide, a zone holds the point in its footprint, turned and to scale, and the
  distance of the words is rounded to ten metres.
- `gamecraft-engine/tests/it/teams.rs` and `tests/it/reports.rs` (2026-12-11): the numbers of
  the reports are taken by `team.add` and `team.set`, written only when they differ from the
  defaults, refused out of range naming the field, shown by `team.inspect` and documented by
  `component.list`; a repeat reaches `sim.step` and `ai.reports` as the same `report` event
  with `again` and its words in English and in Flemish.
- `gamecraft-engine/tests/it/reports.rs` (2026-12-11): the event carries `direction`, `key`,
  `args` and `text` in the language in use, in English and in Flemish, with the plural for two
  enemies; a named place is in the words; a trigger on `report` relays `$report` as a message
  by key, shown to its recipients in each language; a script relays `event.key` and
  `event.args`; `trigger.add` refuses `$report` in a trigger on another event, in another
  parameter and nested; `ai.reports` lists by character and by team and refuses an unknown
  entity naming the parameter. The wasmcheck scenario `ai-report` pins it natively and in
  wasm: the report of one enemy at tick 2 and the one that counts two at tick 5, their words
  in English and in Flemish, a radio trigger that is not `once` relaying both to the player
  as notices, its count, and 60 ticks of the world.
- `gamecraft-sim/tests/it/patrol.rs` and `gamecraft-sim/src/patrol.rs`: a patrol that hears
  a shot is wary (stands and looks, walks at its pace, pauses once at a corner, remembers
  the shot for `wary_s`); without the numbers it searches as before; the thresholds and the
  times are data; a patrol that lost sight of an enemy leaves its route once, searches 4 s
  from leaving and comes back to its corner; the same run gives the same hash.
- `gamecraft-sim/tests/it/teams.rs::a_team_bounds_through_three_rows_of_cover_to_the_last_row`
  (2026-12-07): three rows of walls between a team of four and the enemy; every soldier is
  down behind a cover of the first band, then the second, then the last (each from the cover
  before it), all four behind the last row within 50 s, nobody down, no round of a friend
  hitting home, the same run giving the same hash. The wasmcheck scenario `ai-bound-depth`
  pins it natively and in wasm.
- `gamecraft-sim/tests/it/relief_bound.rs` (2026-12-11): rolling ground built from a
  control grid whose profile is a triangle wave, level across the line of advance, so that a
  line of sight over it is closed form (lowest at a node of the grid), and the enemy on a
  plateau beyond. A crest is seen and every valley is dead ground, as the closed form says;
  where the character stands in a valley the query answers cover by the relief, with nothing
  to peek from, and every candidate agrees with the closed form; asked for a bound, the dead
  ground 15 m straight ahead has its way looked for although more than eight candidates
  score better (before 2026-12-11 it was never checked). A team of four that takes cover
  behind the first crest bounds from valley to valley, every cover it ever has dead ground by
  the closed form and hidden by the relief alone, down at each of them it is hidden from both
  enemies every tick, all four behind the last fold within 180 s, nobody down, no round of a
  friend hitting home, then nobody leaves the last fold and in the last five seconds nobody
  moves a metre; the same run gives the same hash. Before 2026-12-11 a member without a
  solid ahead held behind the cover it had. The wasmcheck scenario `ai-relief-bound` pins a
  bound over three crests natively and in wasm: every soldier down behind the folds south of
  the first crest, in both valleys and under the plateau's edge, all four behind the last
  within 120 s, nobody seen at its cover by either enemy, the halves swapping four times at
  least, and the cover queries' work of the 150 s.
- `gamecraft-sim/tests/it/teams.rs::a_soldier_holds_its_fire_while_a_team_mate_crosses_its_line`
  (2026-12-07): a friend walking across the line 10 m ahead is fired over before and after,
  and not on while its chest is within the cone or the clearance; a friend beyond the target
  is no reason to hold. `in_contact_the_team_takes_cover_then_bounds_one_half_at_a_time_and_both_halves_fire`
  gives the soldiers their health of 100 and no round of a friend hits home (before, both
  sides could not go down because a holder fired through a bounding friend).
- `gamecraft-engine/tests/it/ai_cmds.rs`: the three commands, on the document and on the
  running world, and every refusal naming its parameter.
- `gamecraft-sim/tests/it/contact.rs` (2026-12-08): a team says `contact` once when it first
  reacts, by the member that reacts first, with where it knew the enemy, and `contact_lost`
  once, ten seconds after nobody knows an enemy; a contact that returns within the time is
  the same contact; a behaviour on its own says both without a team. A leader waits for a
  follower a wall holds back, for thirty seconds, then goes on and waits for it no more, the
  same run giving the same hash; it goes on once the follower is within 5 m of its place and
  the file holds again; it waits for nobody near its place, on a post or driven, and a leader
  removed while it waits is replaced. A wedge and a line put the followers at their places. A
  patrol with `crouch_when_wary` asks for the crouch from the shot it hears until it is calm
  again, in the state it is; without the flag, or ordered to stand, it does not; so does a
  guard (2026-12-11), from a shot it hears until it is back at its post, and from the tick it
  engages on for as long as it fights, the same run giving the same hash.
- `gamecraft-sim/tests/it/low_wall.rs` (2026-12-11): on the document and in the running
  world the place behind a wall of 1 m is offered for a crouched body, protected by the wall
  and with the place itself as its peek, and no other place around the wall is cover; behind
  a wall of 2.2 m the place is cover standing and nothing crouches; one who sees over the
  wall crouched, and everybody behind a wall of 0.5 m, gets no cover; asked with its body on
  its way down or all the way down, the place is the same (crouched behind the low wall,
  standing behind the tall one). A guard 3 m behind a low wall takes it from the alert, is
  out of a standing enemy's sight while it is down, stands up at the place to fire and hits,
  the same fight the same hash; behind a taller wall it hides standing, every tick of twelve
  seconds. The wasmcheck scenario `ai-low-wall` pins it natively and in wasm: the place on the
  document, and 20 s of the cycle hashed every half second with the guard's stance at each,
  fifteen half-seconds down and out of sight behind the wall and fifteen up at its peek and
  seen, the wall taken within the first half second, and the cover queries' work of the run.
- `gamecraft-sim/tests/it/cover_fresh_simulation.rs` (2026-12-22): a simulation started from
  a document answers the cover query as the document does (`cover::evaluate_world`),
  candidate for candidate: on walls, a low wall, a tipped box, a post, a fallen trunk, hedges
  and shrubs, a rigid body, a closed door, rolling ground with prisms on it (a flat bottom
  and one that follows the ground), and models with their parts, a hull and a box; from
  fourteen places each, against one, two and four threats, standing and with its body down,
  and asked for a bound. And where a door stands open (its own test there, and ten doorway
  scenes: hinged on either edge, into the front or the back, half way, wide, turned and
  scaled, one that closes by itself): the document poses the panel at its closed pose and its
  `open` says where it stands, and until 2026-12-22 only a simulation swung it there, so 35
  of the 112 answers of the doorway scene differed (73 for a document as the format defines
  it); the queries of a document meet the panel where it stands open now, by the same
  function the simulation reads (`docs/decisions.md`, 2026-12-22), and 0 of 112 differ. Both
  tests are the proof behind the decision of that day not to answer `query.cover` while
  editing from the kept simulation (its cost), and the second behind the one to pose a
  standing door for the queries.
- `gamecraft-engine/tests/it/cover_edit_cost.rs` (2026-12-22): while nothing plays,
  `query.cover` gathers the shapes and models of the document once between two changes
  (`Session::cover_builds`): ten questions gather once, and the nine after the first walk the
  world once each (its friends), never as a gather does. Every answer is held against the
  first answer of a session that sees the document for the first time: by entity and by
  position, with a wall, a low crate and a bush, with a hedge and a fallen trunk, after an
  edit, `edit.undo`, `edit.redo`, the editor's undo and redo, a kept run, a failed
  transaction and a copy of the session; and what was gathered goes with an edit, a run, the
  heightmap's samples (a ridge then hides the slope), a model's parts (the facade then
  protects and its doorway lets the threat see), twelve hand-overs, and a run shown through
  the session (`swap_running`, `take_running_from`).
- The wasmcheck scenario `ai-skill`: a skilled and an unskilled team under the same seed,
  hashed every 10 ticks; it stops unless the skilled team knows more at tick 30, has chosen
  cover by then, and hits first.
- `gamecraft-world/src/tests/team.rs`: the component round-trips, refuses a member twice, a
  spacing or a step out of range, and derives who leads when the leader is gone.
- `gamecraft-sim/tests/it/teams.rs`: followers keep the file behind a patrolling leader for
  150 s and ask for a way over the mesh to their place; knowledge is told after the delay and
  not before, with the loss and with who told; a delay of 0 tells at once and a loss of 1
  nothing; a member that is down tells no more; a leader removed is replaced by the next
  member by id, and a team removed is kept nowhere; a team in contact takes cover, then bounds
  one half at a time, each from the peeks of its cover; a team without the cover numbers
  holds; a
  follower that is a guard keeps its post when the team forms up, and ordered off it joins the
  file; a leader without a behaviour leads the file on its input (2026-12-06).
- `gamecraft-engine/tests/it/teams.rs`: the four commands on the document and on the running
  world, every refusal naming its parameter, `ai.inspect` with who told, a squad following
  its leader round a wall over the navigation mesh, and the overwatch through `team.inspect`;
  the player, tagged `player` or named `leader`, gets no behaviour and still leads while
  playing (2026-12-06); `formation` by name (2026-12-08), `waiting_for` through the commands,
  and `contact` and `contact_lost` running triggers with the member and the enemy as `$who`
  and `$target`. `gamecraft-engine/tests/it/ai_cmds.rs`: `crouch_when_wary` through `ai.set`
  and `ai.inspect`, and the stance the patrol asks for; the same for a guard (2026-12-11),
  on the document and while playing, a value that is not a boolean refused by name. `gamecraft-engine/tests/it/triggers.rs`: a `once` trigger is armed
  again by a second `sim.start` and by a `sim.stop` with `keep`, and stays spent over a
  resumed save.
- The wasmcheck scenario `ai-teams`: two teams of four on a small map with walls of 2.2 m and
  a gap in the middle (2026-12-06; before, low walls that hid the chest only), hashed every
  30 ticks for 50 s; it stops unless every follower is in the file at tick 150 with nobody in
  contact, both teams are in contact with an overwatch at tick 840, and each team hit the
  other.

## What is not here yet

- **Driving on roads**: the order that drives goes straight to its point over the ground; a
  road network, a navigation mesh for vehicles, going around what stands in the way, reversing
  out of a corner, and a convoy are not here.
- **More than the file, on the move**: keeping the wedge's intervals on broken ground.
  Formations and a leader that waits are built (2026-12-08, *Teams*), and a bound along the
  relief where there is no cover (2026-12-11, *Teams*).
- **Reporting**: what was seen in words is built (2026-12-11, *Teams*, *Reporting what was
  seen*): who, how many, and where as a bearing, a distance and a named place, by key; and a
  contact is reported again when it changed (*Reported again when it changed*): an enemy that
  moved, a count that differs, an enemy down, by the team's numbers. Not here: what the enemy
  is and carries, what it does (moving, loading, a casualty, beyond a down), the words as
  sound (a voice on the radio), and a report by a member without the AI numbers.
- **Firing from behind a low wall without standing up**: crouching behind a wall is built
  (2026-12-11, *A low wall*), and the soldier stands up over it to fire, in the enemy's sight
  for the length of its peek. Not here: a knee, a rest for the weapon on the wall, and a
  lean. The stance from alertness is built for a patrol (2026-12-08) and for a guard
  (2026-12-11).
- **Peeking by a lean** ([`stance.md`](stance.md)) instead of a sidestep. A hedge as a wall
  and a fallen trunk are built (2026-12-08, *Cover*); a round that goes through leaves and
  loses its way, a log shape kind of the plant library, and a hedge that is not of the
  library's hedge kinds (a pack's own species marked so) are not.
- **Moving on under fire**: a grenade thrown back and smoke. Holding the fire while a
  friend bounds across the line is built (2026-12-07, *Teams*), and a bound along the relief
  where there is no cover (2026-12-11).
- **A look over a crest**: behind a rise a holder peeks as behind a wall, by a sidestep: back
  up the slope where that lets its eyes over the crest, or to a point the query finds on top
  of a cliff at the foot of which it stands (a sidestep of 2.5 m along the foot lies on the
  plateau): the query tests a peek against the solids, not against the slope of the ground.
  A crawl to the crest and a look over it are not built.
- **The numbers of a pack**: a scenario or a game's data that gives a family of soldiers
  their numbers at once (a layer over the world; [`projects.md`](projects.md)).
