# Scenarios: zones, interactions, variables, objectives, timers, triggers

How a world becomes a game that can be steered. Status: built 2026-11-18 for prototype P1
(`roadmap.md`); timers since 2026-11-28 (M2); expressions in triggers since 2026-11-29 (M5,
step 1). The journal is built (`journal.md`); who may send which command is open (M9).

## Method

A scenario is data in the world document, not code. It has five parts, all mechanisms that
name no theme (AGENTS.md rule 16):

- **Components** that make entities take part:
  - `zone {shape: "circle" | "box", radius_m | size: [x, z], height_m}`: a volume standing on the
    entity's position (a cylinder or a box turned by the entity's yaw). It produces `enter` and
    `leave` events for characters.
  - `interactable {reach_m = 2, prompt = ""}`: a character whose input asks to interact, and whose
    eye is within reach and facing it (within 45 degrees), produces an `interact` event for the
    nearest such entity.
  - `light {color, intensity_cd, range_m, on}` (or `lumens` instead of `intensity_cd`;
    `cone_deg` makes it a spot: `design/controls.md`, *The flashlight*): a light that the
    renderer draws and that a trigger turns on and off. On a character it moves with it.
  - `tags ["..."]`: free labels that triggers and queries filter by (`team:red`, `beacon`).
- **Variables**: `vars`, a map of names to numbers, booleans or strings in the world. Commands set
  them; conditions read them.
- **Objectives**: `objectives`, a list of `{id, title, status: open | done | failed, hidden}`.
  Players and the game master read them; triggers change them.
- **Timers**: `timers`, a list of `{id, duration_s}`: named countdowns. `timer.start {id}` starts
  one again from its duration while playing; it runs down with the ticks and a `timer` event
  happens when it reaches zero. `timer.stop {id}` stops it without an event. Where each stands
  (`idle`, `running` with `remaining_s`, or `elapsed`) is in `sim.state`, `gm.overview` and
  `scenario.inspect`: it is state of the simulation, not of the document, part of the state hash
  from the moment it is started, and not kept by `sim.stop {keep}`.
- **Triggers**: `triggers`, a list of `{id, when, if?, do, once = true, enabled = true}`:
  - `when` is one event pattern: `{event: "enter" | "leave", zone, who?}`,
    `{event: "interact", target?, who?}`, `{event: "time", at_s}` (simulated time since start),
    `{event: "timer", timer}` (a timer ran down to zero), `{event: "var", name}` (a variable
    changed), `{event: "start"}`, `{event: "action", "name", "on"?, "who"?}` (an action a pack
    declares turned on or off for a character, `controls.md`, *A pack's own actions*; `on`
    picks the turn), `{event: "lamp", "on"?, "who"?, "target"?}` (the `flashlight` action
    switched a light) and `{event: "weapon", "who"?, "from"?, "to"?}` (a character switched the
    `weapons` it carries: `from` and `to` keep only the switches out of and into the slots of
    those names; `held-weapon.md`, *Carried in slots*) and `{event: "picked_up" | "put_down" |
    "thrown", "who"?, "target"?}` (since 2026-12-05: a character took a rigid body in its
    hands, let go of it or threw it; `who` the character, `target` the body;
    `physics.md`, *Pick up and throw*) and `{event: "clip_ended", "who"?, "clip"?, "reason"?}`
    (since 2026-12-07: a clip a character plays with `anim.play` came to its end, was stopped
    or was replaced by another play; `who` the character, `clip` and `reason` (`ended`,
    `stopped` or `replaced`) keep only those; `animation.md`, *Playing a clip by name*). `zone`
    and `target` are entity
    references; `who` filters the acting entity by reference or by tag (`"tag:player"`).
  - `if` is an optional condition over variables: `{var, op: "==" | "!=" | "<" | "<=" | ">" | ">=", value}`,
    `{objective, status}`, `{all: [...]}` and `{any: [...]}` of those, or `{expr: "..."}`, the
    text of an expression (*Expressions*).
  - `do` is a list of **commands**, exactly as an agent sends them (`environment.set`,
    `entity.set_component`, `objective.set`, `var.set`, `entity.add`, `timer.start`,
    `body.teleport`, ...), and `message.show`. Inside them the strings `$who` and `$target` stand for the entity that
    caused the event and the entity it was about; in a trigger on a `report` event the `text`
    of a `message.show` may be `$report`, the report's words by key (`design/ai.md`, *Teams*,
    *Reporting what was seen*).
- **Messages**: `message.show {text, to?, seconds?, role?}` puts a line on the players' screens
  (a notice of the HUD, `design/hud.md`, *Notices*) and in `sim.state`; it is how a scenario, a
  script and a game master talk to players. `role` (`objective`, `warning`, `friend`, `foe`,
  `health`) colours the line on the HUD. A screen is one player's: the window that follows a
  character shows only the messages addressed to it (to it, to a tag it has, or to everyone), as
  `sim.state {for}` and `hud.state {for}` list them. A message is presentation, kept by the
  session while it plays: never in the world or the state hash.

Because a trigger's actions are commands, there is one way to change a world: what a trigger
can do, an agent can do, and the other way round (rules 1 and 6).

## Expressions

Since 2026-11-29 (M5 step 1; `decisions.md`, *Scripting*) a rule may compute: the `if` of a
trigger, and a parameter of a command of its `do` where a number, a boolean or any value is
expected, may be the text of an expression instead of a value.

```json
{"id": "warn-when-badly-hit", "when": {"event": "hit"},
 "if": {"expr": "health($target) > 0 && health($target) <= 20"},
 "do": [{"command": "message.show", "params": {"to": "$target", "text": "You are badly hit"}},
        {"command": "var.set", "params": {"name": "last_loss", "value": {"expr": "max(0, 100 - health($target))"}}}]}
```

- **Where.** `if: {"expr": "..."}` beside the other forms, inside an `all` or an `any` too;
  it must give `true` or `false`. In a step's `params`, a top-level parameter whose spec takes
  a number, a whole number, a scale, a boolean or any value takes `{"expr": "..."}`, and the
  result must be of that kind: a whole number for an integer; a number, a boolean or a text
  for `var.set`'s `value`. An object with another key, or a value of another shape, is not an
  expression and is refused as a value of the wrong type.
- **The language** is [Rhai](https://rhai.rs)'s (1.27.0, pinned in the root `Cargo.toml`), an
  expression only: no statement, no loop, no function, no `eval`, nothing printed. Whole
  numbers and reals, `+ - * / %`, the comparisons, `&& || !`, texts in quotes with `+`,
  indexing (`position(e)[1]`), the constants `PI` and `E`. Reals compare as Rhai does, equal
  within a relative `f64::EPSILON`, so `0.1 + 0.2 == 0.3` holds and `health(e) > 0` is false
  at zero.
- **The functions** are GameCraft's, behind one facade (`gamecraft-engine`, `src/expr.rs`),
  never Rhai's maths package, whose sines and powers call the platform's library: `pow`,
  `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2(y, x)`, `hypot`, `ln`, `exp`,
  `to_degrees`, `to_radians`, `min`, `max`, `clamp(x, lo, hi)`, `floor`, `ceil`, `round`,
  beside Rhai's exact `abs`, `sign`, `is_zero`, `is_odd` and `is_even`. A variable's number
  is a real: `whole(x)` makes it a whole one (an error names it when it is not whole or too
  large; a whole divided by a whole truncates, so `whole(7) / whole(2)` is 3), `text(x)` makes
  a number, a boolean or a text a text, and texts join with `+`: `"r" + text(3)` is `"r3"`,
  a variable's name by index. The transcendental
  ones are one call of `gamecraft_math::Portable` each, so the same expression gives the same
  bits natively and in the browser (`cargo xtask wasm-hash`, the scenario `expressions`, whose
  hashes depend on
  `sin(1.1) * cos(2.2) + pow(1.01, 0.37) + atan2(3.0, 7.0) + hypot(3.0, 4.0)`). `**` is
  refused (in Rhai it is the platform's `powf`): write `pow`.
- **What it reads.** `$who` and `$target` are the event's entities, as in a step's
  parameters (one that the event has no entity for, such as the target of a hit on the
  terrain, is an error that names it); `variable("name")` is a variable; `health(e)`,
  `position(e)` (as `[x, y, z]`), `distance(a, b)` (two entities, two points, or one of
  each), `ground(x, z)`, `wind()` (the world's wind as `[x, y, z]` in m/s, the way the air moves: the
vector the effects and the ballistics take, read again at each tick, so a rule moves what it
moves in the air the picture shows), `count("tag")` (the characters with the tag), `action(e, "name")`
  (the value of an action a pack declares for the character: 1 for a button that is on, an
  axis's value, 0 when off), `action_went_on(e, "name")` (1 in the tick it turned on, else
  0; `controls.md`, *A pack's own actions*) and `held(e)` (since 2026-12-05: the id of the
  rigid body the character holds in its hands, 0 for empty hands; `physics.md`, *Pick up and
  throw*), `id(e)` (the entity's id, to compare with `held(e)`; an error names an entity there
  is not), `speed(e)` (since 2026-12-07: how fast the entity's rigid body moves, in m/s; 0 for
  an entity without a body and while nobody plays), `tilt(e)` (how far it leans from upright, in
  degrees: 0 upright, 90 on its side, 180 upside down), `facing(e)` (the way its front
  points as `[x, y, z]`, a vector of length 1: `[0, 0, -1]` points north, `[1, 0, 0]` east),
  `load(e)` (since 2026-12-21: the cubic metres of soil the entity's `load` holds, a
  bucket's or a dumper body's; 0 when it holds none) and `loose_soil(x, z, radius_m)` (the
  cubic metres of loose soil lying on the ground within `radius_m` of `[x, z]`, as the soil
  layer has it: a heap tipped there; `soil.md`, *Where the moved soil lives*; 0 on a world
  without terrain, an error for a radius below 0 or a number that is not finite),
  `worst_zone(e)` (since 2026-12-30: the zone of the character that bleeds most now, as its
  body names it; `""` while no zone bleeds),
  `worst_bleeding(e)` (how fast that zone bleeds, in mL/min), `blood_lost(e)` (how much blood
  the character has lost to its wounds, in mL, as `sim.state` says it: `blood_lost_ml`; 0
  while it does not bleed), `wounds(e)` (how many zones bleed
  now), `zone_treated(e, "zone")` (1 when a tourniquet or a dressing is on the zone, 0
  otherwise), `treating(e)` (the id of the character applying a treatment to `e`, 0 while none
  is), `treating_kind(e)`, `treating_zone(e)`, `treating_progress(e)` (what is applied to `e`,
  where, and how far, 0 to 1), and `applying(e)` (the id of the character `e` applies a
  treatment to, 0 while it applies none), `applying_kind(e)`, `applying_zone(e)`,
  `applying_progress(e)`: what `sim.state` lists under `treating` and `applying`;
  `ballistics.md`, *Treatment by one key*),
  `record("name")` (since 2026-12-07: the value of a record of the player's runs beside the
  world, `design/records.md`; an error when there is none) and `has_record("name")` (1 when
  it is there, 0 when it is not) read the running
  world, read-only, as it is when the expression is evaluated: the condition when the event is
  handled, a parameter when its step runs. An entity is given by its id or its name, resolved
  as the commands resolve it. An expression writes nothing: it answers with a value, and the
  commands do.
- **The limits** are named constants (`src/expr.rs`). The text is at most 2000 characters
  (`MAX_EXPR_CHARS`, a limit of the file format); it nests at most 64 levels
  (`MAX_EXPR_DEPTH`: 31 calls or parentheses in a row, or about 60 terms of a sum); it costs
  at most 10 000 operations (`MAX_EXPR_OPERATIONS`, also used as the per-run limit for scripts); a string it builds is at most 8192 bytes
  and an array or a map has at most 64 items. Over a limit is an error, never a hang.
- **Errors** are sentences that name the trigger and the expression, with the place in line
  and column as Rhai counts them: ``trigger `warn-when-badly-hit`, expression
  `health("Nobody") > 0`: no entity has the id or name "Nobody" in the running world;
  candidates: 1 "Shooter", 2 "Target" (line 1, column 1)``. An expression that fails is a
  trigger that fails: it is reported in `fired` and `trigger_errors`, and the whole trigger is
  rolled back. A result that is not finite (`1.0 / 0.0`, `sqrt(0.0 - 1.0)`) is refused, and
  so is a result of another kind than its parameter takes.
- **Before a tick runs it.** `trigger.add` and `trigger.set` refuse an expression that does
  not parse, calls an unknown function, reads an unknown name, has `**`, or names a `$who` or
  `$target` its event cannot have; `expr.check {source}` makes the same check for any text
  and lists the functions and names it uses. A file that holds a bad one still opens (the
  world checks its shape); the error comes when the trigger runs.

Everything else is as for any trigger: it runs after the tick, among the triggers of its
event, as one transaction, deterministically (the same world and inputs give the same values
and so the same hash).

## Scripts

A world document can hold `scripts`, a list of rules with an `id`, a `when` event pattern
and Rhai `source`. Use `script.add`, `script.remove` and `script.list` to edit and inspect the
list in the document or in the running world. A project's `world.json` can hold the list too.
A pack that sets the list replaces the list inherited from its dependencies.

Scripts can use local variables, statements and loops. They read the event and the running
world through the same read-only functions as expressions. The `event` map has the same
fields as the event in the command response. Locals last for one invocation.
Use a world variable through `var.set` to carry state into the next invocation.

**The interface reads what a script does.** A world variable is not only for the next
invocation: a HUD widget may be bound to `var.<name>` (`design/hud.md`, *Bindings*) and shows
the number, the boolean or the text the script left there, so a pack's script counts its game's
score (`emit("var.set", #{name: "score", add: 1})`) and the HUD shows it, with no counter of its
own. And a script talks to the players with `emit("message.show", #{text: "Level 2.", seconds:
3, role: "objective"})`: a notice on their HUD, listed by `hud.state` for its duration, never in
the state hash.

```json
{"id": "pulse", "when": {"event": "tick", "period_ticks": 3},
 "source": "emit(\"var.set\", #{name: \"pulses\", add: 1});"}
```

After the simulation advances and delivers its other events, it emits a single `tick` event
when at least one tick script is due. A tick script is due at each positive multiple of its
`period_ticks`. In a world played in turns (`turns.md`) a tick comes only for a move, so a
`tick` script is the rules of a move; a rule that must answer something that is not a move (a
menu's choice, a `var.set`) waits on that event instead, because no tick follows it (unless a
script asks for one: `request_turn()`, below). Scripts can also subscribe to the event patterns available to triggers.
For each event the triggers run in document order, then the matching scripts run in id order.
Call `emit(command, params)` to queue world commands, `message.show`, `anim.play`,
`anim.stop`, `timer.start` or `timer.stop`, and the other commands of play a rule may run, as a
trigger's `do` may (`control-protocol.md`, `trigger.add`): music, sound, effects,
`vehicle.enter`, `vehicle.exit`, `vehicle.repair`, `vehicle.park`, `vehicle.right`, `ai.drive`, `record.set`,
`record.remove` and `body.teleport` (the reset of a car that rolled, `examples/ridgeback-run`, with `still: true`). In a world
played in turns a script may also call `request_turn()` (2026-12-07, `turns.md`): when the
script ran whole and its commands were applied, the next tick that has not begun is a move, so
a build that needs another tick asks for it and no key is pressed; the script's entry under
`fired` says `turn: true`. It is a statement, not a function of an expression. The script reads
the world before its queued
returns successfully, the session runs the queued commands in order as one transaction.
The journal records the command or tick that caused the script to run, so replay derives
the emitted commands in the same order.

Each script invocation has the expression limit of 10 000 operations. Scripts share a
budget of 40 000 operations for the current tick, including scripts invoked by events raised
within that tick.
`sim.state` reports `script_budget: {limit, used, remaining}`. A script stopped by either
budget discards its queued commands and emits `script_budget_exceeded` with its id. The
`fired` and `trigger_errors` reports identify scripts by their `script` field.

## Running

The simulation delivers its events in order (by tick, then time events by `at_s`, then timers
by id, then by the acting entity's id, then by the zone's or target's id). The session runs them after the
tick, before the next one: each matching, enabled trigger whose condition holds runs its
commands in order on the running world, as one all-or-nothing transaction; a trigger with
`once` is disabled when it has fired. That it has run is state of the run, not of the
document (2026-12-06): the document is untouched while the run lasts, a new `sim.start`
from the document arms the trigger again (a host's restart, Play again), and `sim.stop` with
`keep` enables again in the document it makes every `once` trigger the run disabled, as it
keeps nothing of the timers' running state. A save resumed (`sim.save`, `sim.load`) is the
same run going on: there the trigger stays disabled. A failing command stops that trigger,
leaves the world as it was before it, and is reported in `sim.state`'s `trigger_errors` and
in the step's answer.
Triggers fired by commands of triggers are run in the same pass, at most 32 deep; deeper is an
error that names the chain. Everything is deterministic: same world, same inputs, same events,
same hash.

`sim.step` answers with the events of the steps it ran and the triggers that fired, so an agent
that plays or directs sees what happened without polling.

## What arrives

Since 2026-12-31 a rule can wait for a thing that enters the running world: `{"event":
"spawned", "tag"?, "prefab"?, "who"?}`. `tag` and `prefab` are bare names (`"crate"`, not
`"tag:crate"`): only what carries the tag, only an instance of that prefab. `$target` is what
arrived; `$who` is the character it was placed for, when the command named one with its `who`,
and only then can a filter on `who` match.

- **What says it.** The commands whose work is to place something: `entity.add`,
  `prefab.spawn` and `inventory.spawn`, run by a game master, a trigger or a script alike, a
  `start` rule's too. One event a placing: an instance of a prefab is its root, and `children`
  of the event lists the entities directly below it (`entity.get` goes on from there).
- **What does not.** Whatever stands in the world when it starts: a `start` trigger is for
  that. Nor the many of `entity.scatter`, `sprites.fill` and `road.add`, a stack that is split,
  a magazine that is dropped, the trunk of a felled tree and the pieces of what broke, which
  have events of their own.
- **When.** The rules answer after the next tick of the simulation, so a crate placed between
  two ticks is filled when that step's answer comes; the event's `tick` is the tick the thing
  was placed at. The event waits in the simulation until then. That is what makes it the same
  everywhere: a server, a peer that steps a tick again, a replay and a save made in between
  carry it with the rest, and a rule that fails takes back the events of what it had placed.
  A peer that joins late replays what happened and is told of nothing twice. What was removed
  again before the tick is said, and answered by nobody.
- **It ends.** A rule may place things in answer to `spawned`, and so answer itself. Such a
  chain runs a tick for each link and ends where every chain of rules does, 32 deep, with the
  same error. And what rules that answer rules place is at most 1024 things a tick, so a rule
  that places two for each one is refused, with a sentence, before it fills the world. Give
  `when` a `tag` or a `prefab` that what the rule places does not have.

A crate that comes with its things is a rule:

```json
{"id": "fill", "once": false, "when": {"event": "spawned", "prefab": "crate"}, "do": [
  {"command": "inventory.spawn", "params": {"prefab": "grenade", "name": "Grenade 1",
    "into": {"container": "$target", "slot": "inside"}}}]}
```

`$who` and `$target` may stand as the `container` of such a slot in every trigger that has them.
Give each thing a `name`: `inventory.throw`, as every command, takes an item by its name only
when no other entity has it, and instances of one prefab all have the prefab's. Two crates
filled by one rule hold two of each name; give the items of a second crate others, or name the
item by its id (`inventory.get`). A prefab cannot carry its items itself: the slots of a
container hold entities of the running world, and the children of a prefab are parts of it,
never items in its slots.

## The game master

The game master is whoever sends world commands to a running world. What makes it practical
is a view and a few orders: `gm.overview` (every character with team, health, behaviour state
and whom it sees; objectives, recent events, weather), `gm.sight` and `gm.order` (patrol, guard,
hold, move, for one character or a squad by tag, in a line, wedge or column formation), messages
to a character or a tag, and the
events in each step's answer. The guide is `docs/guide/game-master.md`. An agent directing a
scenario loops: read the state and the events, decide, send commands, step.

A timer puts a clock on a task: `timer.add` names it, `timer.start` starts it (a trigger
may, when the player crosses a line), and a trigger on the `timer` event fails the objective
when its condition `{objective, status: open}` still holds.

## Open

- Who may send which command once there are players (M9): a game master's role.
