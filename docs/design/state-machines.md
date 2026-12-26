# State machines as data

A character's locomotion is no longer code that decides a state from the simulation's numbers
and blends clips. It is a **state machine**: a document of named parameters, states and the
transitions between them with conditions on the parameters, in a general format that knows
nothing of animation. The engine ships its own locomotion graph in that format, a pack can
replace it or add others, a character's model names the one it runs, and the renderer plays
what the machine says with the clips the file holds. Built 2026-12-04 (M6, *Found by comparing
with other engines*, step 1); decision in `decisions.md` (*State machines are data: the format,
the evaluator and the locomotion graph in it*). `animation.md`, *Clips by name and the
locomotion graph*, has the clips and the blending; this page has the machine.

**Step 2** (behaviours, M7, built 2026-12-04) moves a character's behaviour onto the same
format: the same evaluator, parameters fed from the simulation's facts, states that name what
the character **does** instead of a clip. The engine's own behaviour graph is a file beside the
simulation's module, written to the bit as the code always decided (888 hashes of the wasmcheck
scenarios unchanged); a pack replaces it or adds others, and a behaviour's `graph` names the one
it runs. *A behaviour's graph* below. The format has no animation word in it, on purpose.

## Where things live

| Layer | What |
|---|---|
| L1 | `gamecraft-world::statemachine` | the format ([`Machine`], serde, text in a stable order), the validation, and the evaluator ([`Instance::step`]): pure, no clock, no threads, `f64` time. Nothing of VisionCraft, nothing of the renderer |
| L2 | `gamecraft-project::graphs` | a pack's `graphs/<id>.json` files, layered by id; the engine's own `locomotion` as a file beside the module (`locomotion.graph.json`), included in the binary |
| L2 | `gamecraft-sim::behaviour` | the engine's own behaviour graph (`behaviour.graph.json` beside the module, id `behaviour`), what each state does, and what the simulation feeds it each tick; `Sim::set_behaviour_graphs` takes a project's graphs |
| L3 | `gamecraft-engine::graph_cmds` | `graph.list`, `graph.get`, `graph.check`: the graphs a host handed over, beside the engine's own; `sim.start` hands the packs' graphs to the simulation and so does every change of the running world; `ai.set {graph}` names one, `ai.inspect` shows the one a behaviour runs |
| L4 | `gamecraft-render::locomotion` | what each state plays with the file's clips (a `Clips` for the evaluator), the pose and the picture; `gamecraft-automation` reads a pack's graphs and hands them to the pictures; `graph.state`, which with `graph: "behaviour"` asks the simulation instead |
| L5 | `gamecraft-cli`, the window | the pictures answer `graph.state` from the renderer; the window from its own latest frame, over the host's frame hook (`view.screenshot`'s) |

The evaluator sits in L1 and not in a new crate, because both the renderer (a picture) and the
simulation (a behaviour, step 2) need it and neither may depend on the other: L1 is the lowest
layer with serde, and the machine is a document of a world's packs like a prefab.

## The format

A machine is one JSON object (`gamecraft_world::statemachine::Machine`), written as a pack
writes everything: text, in a stable order, so it diffs and merges. Unknown fields are refused.

```json
{
  "gamecraft_graph": 1,
  "id": "limp",
  "name": "Limp",
  "summary": "A character's locomotion with a limp when wounded.",
  "fade_s": 0.2,
  "start": "idle",
  "parameters": [
    {"name": "speed_mps", "kind": "number", "default": 0, "unit": "mps", "doc": "How fast it moves."},
    {"name": "wounded", "kind": "bool", "default": false, "doc": "Whether it is wounded."}
  ],
  "states": [
    {"id": "idle", "clip": "idle"},
    {"id": "walk", "clip": "walk", "fallback": ["idle"], "last_resort": "none",
     "rate": "speed_over_declared", "band": "stand"},
    {"id": "limp", "clip": "limp", "fallback": ["walk", "idle"], "last_resort": "none",
     "rate": "speed_over_declared", "band": "stand", "min_time_s": 1.5,
     "doc": "A wounded walk; held for a moment once entered."}
  ],
  "transitions": [
    {"from": "*", "to": "limp", "when": [
      {"param": "speed_mps", "op": ">=", "value": 0.05},
      {"param": "wounded", "op": "==", "value": true}], "priority": 5},
    {"from": "*", "to": "walk", "when": [{"param": "speed_mps", "op": ">=", "value": 0.05}]},
    {"from": "*", "to": "idle"}
  ]
}
```

- **`gamecraft_graph`** is the format's version, 1; another version is refused.
- **`id`** is the machine's id and its file's name (`graphs/<id>.json`): a plain name, 1 to 64
  characters. **`name`** is for people, **`summary`** a sentence or two, **`doc`** on anything
  the same.
- **`fade_s`** (0 to 10, 0.2 when left out) is the crossfade a state enters over when its
  transition names none. **`start`** is the state a new instance is in.
- **`parameters`** (at most 64) are what a host feeds the machine each step: a `name`, a
  `kind` of `number` (finite) or `bool`, a `default` of that kind (0 or false when left out),
  an optional `unit` and `doc`. A parameter the transitions never read is not an error: the
  host feeds some for its own use (`move_dir_deg` picks a clip's directional variants).
- **`states`** (1 to 64) each have an `id` unique in the machine and say what the state plays:
  - `clip`: the clip family, by the name a file gives it (with the eight-direction variants
    of `animation.md`); `fallback`: the clips that stand in when the file holds none of
    those before them (at most 8). The format does not say what a clip is: a behaviour graph
    will name a behaviour the same way.
  - `last_resort`: what plays when the file holds none of the chain. `stance` (the default,
    the renderer's stance pose) enters the state all the same; `none` means the state exists
    only with its clip, and **no transition to it is taken** when the file lacks it.
  - `optional`: the file may lack every clip of the chain without a word (a turn, a jump or a
    landing, which most files do not have). Nothing is said for `asset.list` then; a state
    that is not `optional` and lacks its clips is a sentence.
  - `rate`: a number above 0, a constant multiplier of the clip's own rate (1 the default),
    or `"speed_over_declared"`: the host's speed over the speed the clip was captured at,
    clamped by the host (the renderer: 0.5 to 2). A state of that rate is a **gait**: a gait
    that follows a gait starts where the old one was in its cycle.
  - `play`: `loop` (the default) or `once_hold` (once, holding the last key).
  - `band`: the posture its clip is authored for, `stand` (the default), `crouch` or `prone`,
    the bands of the stance ladder.
  - `min_time_s`: the least time before a transition leaves the state, unless the transition
    names its own: a number (0 to 3600; 0 the default) or `"clip"`, the length of its clip.
- **`transitions`** (at most 512) each go `from` a state, or `"*"` for every state, `to` a
  state, and are taken when all of **`when`** holds (at most 16 conditions, and none means
  always): a `param` compared with `op` (`<`, `<=`, `>`, `>=`, `==`, `!=`; a number with a
  number, a bool with `==` or `!=`) against a `value` of the parameter's kind, and optionally
  `was`: the parameter's value at the step before (an edge: `grounded` is true now and was
  false). A transition may name its own `min_time_s` (a number or `"clip"`, in the source
  state; left out, the state's), its own `fade_s`, and a `priority` (a whole number, 0 the
  default).
- **Hysteresis** is two transitions with different thresholds: a turn in place is entered
  above 60 degrees a second and held while it stays above 30 (`turn_l` to `turn_l`, a self
  transition that holds the state, with the higher priority).
- **Caps**: a parameter's name, a clip's name and every text have limits (64, 100 and 200 or
  500 characters); a machine with more than the caps above is refused.

### Validation

`Machine::parse` (text) and `Machine::from_value` (JSON) read and check; `Machine::check` on a
parsed one. Every problem names the machine, the field and the offending value, as a sentence
an author can act on:

- an id that is not plain, the format's version, a fade or a least time out of range, sizes
  over the caps, a rate that is not a number above 0 or `speed_over_declared`;
- a `start`, a `from` or a `to` that is no state: `transitions[1].to `runn`: no state of that
  name; the states are: a and b`;
- a condition on a parameter the machine does not have (`transitions[0].when[1].param `q`: the
  machine has no parameter of that name; the parameters are: p`), a value of another kind than
  the parameter (`bool for a number parameter`), an operator the kind does not take (`<` asks
  a number; a bool parameter is compared with == or !=);
- a fallback chain that stands in for nothing, a state whose `last_resort` is `none` and that
  no transition ever reaches (a cycle that could never play).

What is odd about a valid machine is a **warning**: a state no transition reaches, and a cycle
of transitions without conditions or a least time (bounded at run time to 8 hops a step, and
reported by the step). `graph.check` gives both lists.

## The evaluator

`Instance::step(machine, clips, params, dt_s)` is a pure function of the instance, the machine,
what each state plays (a `Clips`: the length of its clip and whether it loops, and its rate) and
the parameter values. Deterministic: `f64` time, no clock, ordered iteration, the same inputs
give the same bits natively and in the browser. One step:

1. **What plays runs on.** Every state still playing advances its clock by `dt_s` times its
   rate: a looping clock wraps at the clip's length (a loop that ran for days keeps its
   phase), one that plays once stops at the end. Its time since entry grows too. A `dt_s` that
   is not a positive finite number is 0.
2. **Where the parameters lead.** From the state now, the transitions that may be taken are
   those whose `from` is the state or `*`, whose least time has passed in the source state,
   whose target the file can play (`last_resort: none` without a clip: never), and whose
   conditions all hold now (and `was` held at the step before). The one with the highest
   `priority` is taken, the first of equal priority in the file. A transition to the state it
   is in **holds** it: nothing changes. A transition with a least time of 0 may be followed
   from the state it entered in the same step, at most 8 times (a cycle without conditions or a
   least time is cut there and reported); one with a least time ends the step.
3. **The crossfade.** A new state fades in over its transition's fade (else the machine's), over
   all that still played. Its fade begins with the next step: a state entered on a step has
   not begun to fade in at that step's end (its share is 0, as the renderer always had it). The
   shares: the state now by how far its fade has come (0 to 1, and exactly 1 from its fade's
   end), each state under it by what the fades above leave, so the shares sum to one at every
   time. When a state's share is exactly the whole picture the rest is dropped: from then on
   the picture is that state's own, to the bit. At most four states play at once; beyond, the
   oldest goes and the rest are scaled to one again. The first step enters a state without a
   fade and sees no edge: every parameter was what it is now.
4. **What comes back** (`Active`): the states that still play, the oldest first and the last
   the one now, each with its share and its clocks, and the problems of the step.

The renderer adds what is its own: which clips a state plays for a motion (the directional
variants), the rate rule's clamp, and the pose. See `animation.md`, *The graph*.

## The built-in locomotion graph

`gamecraft-project/src/locomotion.graph.json` is the engine's own graph, id `locomotion`,
included in the binary and parsed once (`gamecraft_project::builtin_locomotion`; a test keeps
it valid). It is the graph the renderer's code had, written to the bit: the thresholds are the
`f32` constants of `animation.md` widened (`0.05000000074505806` is 0.05 as an `f32`, so a
picture taken before the graph was data is a picture taken after, to the bit).

- **Parameters** the host feeds from the motion (`gamecraft_render::locomotion::locomotion_params`):
  `speed_mps` (how fast the character moves over the ground), `move_dir_deg` (where it moves
  towards from its facing), `turn_rate_deg` (how fast its facing turns, over a few ticks),
  `upright` (how upright the body is, a share of the standing height), `grounded`, `run`
  (the input asks to run) and, since 2026-12-23, `aiming` (the input holds `aiming`, whatever
  is in the hands; the engine's own states do not use it). The renderer also reads `lean` of the motion for the posture, but
  the graph has no parameter for it: a pack adds `lean` to a graph of its own. **Not exposed
  today**: wounded or bleeding, which the simulation has (a character's `Health`) but the
  host's motion does not carry; a pack graph may declare them and a host feeds them with
  `LocomotionState::step_with`, as the tests do.
- **States**: `idle`, `walk`, `run` (standing), `crouch_idle`, `crouch_walk`, `prone_idle`,
  `crawl`, `turn_l`, `turn_r`, `jump`, `land` and, since 2026-12-23, `sprint`, each with the chain, the band and the rate rule
  of `animation.md`'s table. The idles end in the stance pose; a gait without a clip of its
  chain is never entered, so a crouched body without `crouch_walk` walks with the `walk` clip,
  and one without that either stands in its band's idle. The turns, the jump, the landing
  and the sprint are `optional`.
- **Transitions**: `jump` when off the ground (priority 20, interrupting anything, a landing
  included) and `land` on the edge back onto it (priority 20), both with a least time of 0; the
  turn in place that holds while the rate stays above 30 (priority 10) and is entered above 60;
  then by speed and band: `crawl` below the prone boundary (0.325), `crouch_walk` below the
  crouch boundary (0.725), `sprint` when the input asks to run and the speed is 4 m/s or more
  (3.5 once in it), `run` when the input asks to, `walk`; and the idles, each for its
  band, with `idle` as the fall-through. The landing's own `min_time_s` is `"clip"`: it plays
  for as long as the clip lasts.

### An aimed gait

A pack whose model has a gait for a raised weapon copies the built-in graph (`graph.get`) and
adds a state and the transitions to it, with a priority over the plain walk:

```json
{"id": "aim_walk", "clip": "aim_walk", "fallback": ["walk"], "last_resort": "none",
 "rate": "speed_over_declared", "band": "stand"}
```

```json
{"from": "*", "to": "aim_walk", "priority": 5, "when": [
  {"param": "aiming", "op": "==", "value": true},
  {"param": "speed_mps", "op": ">=", "value": 0.05},
  {"param": "upright", "op": ">=", "value": 0.725}]}
```

The arms are the hold's as ever (`held-weapon.md`): the clip gives the legs, the hips and the
trunk under them. The stride goes on where the walk was, as between any two gaits.

## A pack's graph

A pack gives graphs as `graphs/<id>.json`, small text files read with the rest of the pack
(at most 1 MiB each, 64 a pack). A graph file is named after its machine's id; another name is
refused with both names. **Layering** is by id as everything else is: a later pack's graph of
the same id replaces an earlier one's, and `{"id": "<id>", "removed": true}` removes it
(exactly those two fields). A pack replaces the engine's own `locomotion` by giving
`graphs/locomotion.json`. A broken graph refuses the open of the project, naming the file and
the field, as a broken prefab does.

A character's model names the graph it runs in `asset.extras.gamecraft.locomotion_graph`
(`gamecraft_project::skin::locomotion_graph`): the id of a graph of the open project, or
`locomotion` for the engine's own, which a file that names none runs. The host hands every
graph of the open project to the pictures once, by its path in a pack (`graphs/<id>.json`),
through `Pictures::provide_asset`, as a model's files are handed; the renderer reads the one a
model names when it reads the model (`model::parse_with_graphs`), and the model is read again
when the graph's file changes. A graph that is named and not handed plays the engine's own,
said once in the model's warnings; one that is not valid likewise.

What a state of a pack's graph plays with the file's clips is as for the built-in one: the
first clip of its chain the file holds, with the directional variants; the stance pose when
`last_resort` is `stance`; nothing entered when it is `none`. A state the built-in graph does
not have is said by its id (`limp`), and a built-in one as it always was (`stand walk`).

## A behaviour's graph

A character with a `behaviour` component decides what it does each tick on a state machine in
the same format: the engine's own, or the one the behaviour's `graph` names (built 2026-12-04,
M7; decision in `decisions.md`, *A behaviour's transitions are its graph*). The difference with
a locomotion graph is what a state names: **a doing**, not a clip. The format needed no new
word for it: a state's `clip` is the doing (`idle`, `patrol`, `guard`, `alert`, `engage`,
`search`, `return`: `gamecraft_sim::DOINGS`), `band`, `rate` and `play` mean nothing to a
behaviour, and a state that names no doing the engine has is refused with the nearest name
(`check_graph`). The machine chooses the doing; **the simulation does it**: the code of
`behaviour.rs` still walks, aims, fires, searches and returns as it always did, and still owns
what is not a choice between these seven (fighting from cover, a team's file and overwatch, the
stance of a tag). The graph is the choice, written to the bit as the code made it.

- **The file.** `gamecraft-sim/src/behaviour.graph.json`, id `behaviour`, included in the
  binary and parsed once (`behaviour::builtin_graph`; a test keeps it valid, fed completely,
  and the file's). `graph.get {id: "behaviour"}` gives it to copy into a pack's
  `graphs/<id>.json` and change; a pack replaces the engine's own by giving
  `graphs/behaviour.json`, as for `locomotion`. A behaviour that names no graph (the default)
  runs it.
- **What it is fed**, each tick, before the step, in the code's own numbers
  (`behaviour::FED_FLAGS`, `FED_NUMBERS`; `ai.inspect` and `graph.state` show them):
  `enemy` (it notices an enemy this tick), `spotted` (it fires at it), `same_target` (the one
  its state is about), `alert_left_s` and `search_left_s (**the code's own clocks, a tick less**:
  the wait of an alert and what is left of a search, exactly as the code kept them, so the
  graph compares them with 0 and the result is the code's to the bit; an accumulator of its own
  in the evaluator was not), `reaction_s`, `heard` (a shot since the last tick), `at_home`
  (within a metre of its post), `mode` (0 idle, 1 patrol, 2 guard), `follows` and `overwatch`
  (a follower of a team keeping its place in the file, a member in contact under the team's
  overwatch: then the code does that and the graph's doing is what it was), and for a pack's
  graph to read: `enemy_distance_m`, `health` (0 to 1), `rounds_left`, `stress`, `knows` (the
  best it knows any enemy). A pack's graph reads the ones it names and may lack the rest; one
  it has in the other kind is said once.
- **The states** are the seven doings, the start `idle`; a behaviour starts in the state that
  does its mode's doing. The transitions are the code's, with their priorities: an enemy
  noticed alerts (0); an enemy with no reaction time to wait, spotted, engages at once (1); the
  alert engages when its wait is over (3), holds otherwise (2); the engage goes back on the
  alert when the enemy is no longer spotted, and to the search when it is lost; a shot heard
  while no enemy is noticed searches (1); the search is over when nothing is left of it, and
  returns; the return, home, is the mode's doing. **`search` has `min_time_s: "tick"`**, the one
  least time in the file: a search is never given up on the tick it begins, whatever its
  parameters say then, as the code had it. A state a behaviour enters and may leave in one
  step (a return that is already home) ends where the chain ends.
- **What is kept and hashed.** The state with its data (`BrainState`: the enemy, the wait, the
  point and the time of a search) is kept and hashed as it always was, so a world whose
  behaviours run the engine's own graph hashes to the bit as it did, and every pin and scenario
  of the wasmcheck (888 hashes) is unchanged. A behaviour on a pack's graph keeps, besides,
  where it is in that machine (`GraphRun`: the instance and what it was fed), hashed under its
  own mark `HASH_MARK_GRAPHS` only while it is not the engine's own: a pack's copy of the
  engine's own graph, to the bit and under its name, is the engine's own. The instance of the
  engine's own graph is not hashed: its state is the doing, which the brain's state already
  says.
- **A behaviour put on a graph** (its `graph` set while it plays, or the graphs handed over
  later) keeps doing what it did: it enters the new graph's state that does it, or the start.
  The graphs reach the simulation at `sim.start`, when a host hands them over
  (`Session::set_graphs`) and after every change of the running world
  (`graph_cmds::sync_behaviour_graphs`).
- **Refused.** A behaviour that names a graph that is not there, or that a behaviour cannot
  decide with, runs the engine's own and that is said once: in `problems` of `sim.start` and
  `sim.state`, and in `ai.inspect` (`graph.refused`) and `graph.state`; while editing,
  `ai.inspect` already says which graph it would run and why not the one it names. The
  simulation itself says it for a host that hands no graphs over at its first step.

A pack's graph that is the built-in one with one condition changed is how a game changes a
behaviour: a guard that searches longer, never takes cover (`cover_search_m` stays the code's:
a graph reads `stress` and `knows`, not the cover), or holds its post whatever it sees.

## Commands

Rule 1 and rule 4: a graph is asked for as JSON, checked, and a character's running states are
read. Nothing of a graph is in the world. A journal, and so a save, keeps the packs' graphs of its run
(`journal.md`, *Replay*); a loaded save decides with those, while `graph.list` and `graph.get` give
what the packs say now. The run of a behaviour on a pack's
graph is in the state hash (under its own mark), a picture never is.

| Command | Where | What |
|---|---|---|
| `graph.list` | engine | the graphs there are: the packs' in load order and the engine's own `locomotion` and `behaviour`, with their pack, a summary, counts, and `behaviour`: whether a behaviour's `graph` may name it |
| `graph.get {id = "locomotion"}` | engine | a graph as its document, in a stable order: what a pack writes; `behaviour` is there to be copied |
| `graph.check {id? = "locomotion", machine?}` | engine | a document checked: `errors` as sentences (a document that cannot be read, or every problem of a machine that is not valid), `warnings` for one that is valid. `machine` checks one of one's own before it is written. For a behaviour's graph what is only a warning here (a state nothing reaches, a cycle without conditions, a parameter nothing compares) is refused when a behaviour names it: a behaviour would be stuck, or spin |
| `graph.state {entity, graph?}` | host | what the pictures play for a character at their last picture or frame: the machine, the states still playing with their shares and clocks (the last is the one now), the parameters it was fed, the rate, the crossfade and the step's problems. Needs pictures that pose the character by a graph, or a window's own frames: the command line's renderer has them, and a window answers from its latest frame, asked first where a host has both. With `graph: "behaviour"` the simulation answers instead, without pictures: the machine a behaviour decides with (the engine's own or the one it names; `refused` says why not), the one state it is in, what it was fed and what it found odd |
| `ai.set {graph}` | engine | names the graph a behaviour decides with (`behaviour`: the engine's own) |
| `ai.inspect {entity}` | engine | `graph`: the graph the behaviour names, the one it runs or would run, and while playing its state, what it was fed and what it found odd |

The lines are in `control-protocol.md`.

## Said once per asset

What the renderer says of a file on a graph (`LocomotionClips::sentences`, for `asset.list`) is
as `animation.md` has it: a clip that is not well-formed, a declared speed that is not a
positive number, channels that carry no joint, a looping clip whose root travels, each state
that falls back along its chain (with what plays instead, and whether that is a clip of
another band), a state that is not `optional` and lacks its clips, and a clip that puts the
head far from where the simulation has it in the state's band. Beside those, a named graph
that was not handed over or is not valid.

## Tests

- `gamecraft-sim` (`tests/it/behaviour_graph.rs`): the built-in file parses and is the one
  that runs, valid and fed completely; **parity**: every hash of the wasmcheck scenarios
  (888) is what the code gave before the graph, checked by `cargo xtask wasm-hash` natively and
  in the browser, and a scenario of a behaviour on a pack's graph beside them; a pack's graph
  decides the behaviour that names it and its run is in the state hash; a graph that is not
  there or cannot be run is refused in a sentence and the engine's own runs; a behaviour put on
  another graph keeps doing what it did; a fed parameter of the wrong kind is said once; a
  search is never given up on the tick it begins. `gamecraft-engine`
  (`tests/it/behaviour_graph.rs`, `graph_cmds.rs`): `sim.start` hands the graphs over, graphs
  handed over while playing are taken at once, `ai.set {graph}`, `ai.inspect` and the engine's
  own graph in `graph.list` and `graph.get`. `gamecraft-automation` (`tests/it/graphs.rs`):
  `graph.state {graph: "behaviour"}`.
- `gamecraft-world`: the evaluator by numbers. A transition fires on its condition; `min_time_s`
  holds it and fires on the step the threshold is reached; priority then file order; a self
  transition holds; the fade shares at 0, half and full, summing to one; the four-layer cap and
  a finished fade dropping the rest; an edge holds for one step; a zero-time cycle is bounded
  and reported; validation names the field and the value; the text round-trips.
- `gamecraft-project`: the built-in graph parses and is valid with no warning; its parameters
  are the host's; a file is named after its id; a removal is exactly two fields; nothing in it
  names a host, a home path or a game.
- `gamecraft-render`: **equivalence**. `tests/locomotion_equiv.rs` replays a recorded sequence
  of 718 steps over every state and threshold of the built-in graph (and what is not a number)
  against a fixture the old code path wrote before it was removed (`tests/fixtures/
  locomotion_graph.txt`): the state, the shares, the clock, the rate, the crossfade, and
  digests of the palette and of the head's top, to the bit at every step. The locomotion tests
  of `animation.md` are unchanged. `tests/graphs.rs`: a pack's graph that adds a `limp` with a
  `wounded` parameter is entered and left as written, held for its least time, plays the clip
  of its chain at its rate rule, and reports what it played.
- `gamecraft-engine`: `graph.list`, `graph.get`, `graph.check`, with a pack's graph beside the
  engine's; the errors name the parameter. `panic_hunt` runs the three with adversarial
  parameters.
- `gamecraft-automation`: a pack's graph is read, listed with its pack, given, checked and
  handed to the pictures once; a broken one refuses the open naming the file and the field;
  `graph.state` says what the pictures play, or what a window's latest frame played, and why
  it cannot; a host with both asks its frame first. The window's own tests pose the mannequin
  and ask over its control channel (`apps/gamecraft/tests/offscreen.rs`): before a frame it
  says why it cannot, walking it names the walk with a share and a clock that advances from
  one line to the next, the same as what pictures pose for the same world and time (within the
  graph tests' tolerance), and where the window drew on and the pictures did not, the frame's
  word stands.

[`Machine`]: ../../crates/gamecraft-world/src/statemachine.rs
