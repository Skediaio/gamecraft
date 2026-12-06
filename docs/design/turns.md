# Turns: worlds that step on their input, and taking moves back

How a game played in turns runs on a simulation made of ticks of 1/60 s, and how a move is
taken back. Status: built 2026-12-06 for example game 7 (`roadmap.md`). The mechanism is
general: it names no game. A puzzle on a board, a tactics game and a card table all need the
same two things, *nothing passes until a player acts* and *the last moves can be taken back*;
what a move does to the world is the pack's rules (`scenarios.md`).

## The rule

A world says in its view that it is played in turns: `"view": {"turn_based": true}` in a
document, `view.set {turn_based: true}` as a command (a mod's `world.json` may say it too, as
the other keys of the view). The default is false, and a world that says nothing about it is
what it was: the key is not written, the answers of `view.set`, `world.inspect` and
`sim.state` have no new field, and no state hash moves.

The rule is read from the running world at each step, so a mod may turn it on for a world of
its own and a game master may turn it off and on while the world runs.

## A step

**While a turn-based world plays, the simulation advances a tick only for a move, and never
by the clock.**

- A **move** is an input record sent with a control on: a button pressed, an axis moved, an
  action of the pack on, a vehicle's share off 0 (`Input::is_idle` says which). What is not a
  move: an idle record (a button let go), a look alone (`yaw_deg`, `pitch_deg`, the head's
  angles: looking is free), and the levels a record keeps (`stance`, `stance_height`, `pace`).
  What a host sends is what counts: a host sends a held button once (the window does), and
  sends it again for a new move; a host that sent the same record every frame would make a
  move a frame. `sim.input` is a patch of the stored record: a command that names no control
  keeps what is held and is no move, and one that leaves an idle record (a button let go, a
  look alone) is none either.
- `sim.input` stores the record as in any world. `sim.step` then gives **one tick at the most**:
  one when a move was sent since the last tick, none otherwise. `ticks` or `seconds` above
  one tick are refused with the way out (`send sim.input, then sim.step for each move`). A
  step of no tick is still a step: the rules of the variables changed since the last step run
  (`var` events), so a menu's `var.set` is answered without a move.
- After the tick everything runs as after any tick: the events of the tick, the triggers, the
  `tick` scripts that are due. A `tick` script with `period_ticks: 1` thus runs once per move:
  that is where a turn-based pack reads the input (`input(...)`, the actions that are on) and
  changes the world.
- A **window** asks the session for a step once a frame instead of by the clock
  (`apps/gamecraft/src/game.rs`, `frame`). It sends the player's record when it changes, as
  in any world, so a press gives a tick and a release gives none; after an undo or a load the
  stored record is the earlier turn's, and a press sent again is a move as any other.
- A **host that steps by time** (`gamecraft-cli play --seconds`) sends `sim.step` in blocks;
  over one tick is refused in a turn-based world. Such a host steps with `--ticks 0` and a
  script, or one `sim.step` after each `sim.input`.

What a host sends between moves changes the running world without a turn: a world command
(`var.set`, `entity.set`, ...) acts on it at once, as in any world. It is undone with the
turns after it (below).

**A turn is one tick.** A motion of the simulation that takes ticks of its own (a walk of a
metre, a stance gone to, a vault, a reload) does not finish in one; a turn-based pack does
such things in its rules, in the tick of the move (a piece is placed, not walked), or in the
picture. A turn of more ticks is open (below).

## Taking moves back

Each tick of a turn-based world is a move, so the session keeps **the simulation as it stood at
the end of each of its last 256 turns**, and, always, **as it stood when the run started**
(`gamecraft_engine::TURN_HISTORY_LIMIT`; over it the oldest end goes, the start stays). The
kept states are simulations whole: the running world with its variables and the state of its
triggers, the tick, every character's body and input record, the timers, the projectiles, the
rigid bodies. A run that was already playing when the rule was turned on keeps as its start
the state the rule was first stepped in.

`sim.undo {turns}` (default 1) makes the state `turns` moves back the running one. The state,
the tick and the state hash are those that turn **ended with, exactly** (the hash `sim.state`
gave then), as if the moves after it had not been made, and the same move made again from
there gives the same hash. The ends after it are dropped. The answer is `{tick, hash, turns}`.
`sim.state` says under `turns` how many can be taken back (the field is there in a turn-based
world only); the whole number leads back to the start of the run, or to the oldest end kept.
Refused, with a sentence that names the way out:

- without a simulation;
- in a world that steps by the clock;
- for more turns than are kept (`turns` 0 is allowed and changes nothing).

What was changed since that turn goes with the turns after it: a `var.set` that waited for its
rules, a record sent and not stepped, a world command of a game master between two moves. The
state kept is the turn's.

**Why the end of a turn, and not the state before the next tick.** The state hash mixes every
character's input record, and the record of the next move is stored before that tick begins:
the state before a tick hashes differently from the turn before it, where the hash `sim.state`
gave is the one a host compared replays by. The end of a turn is what a player saw.

**Why the engine does it, and not a pack's script.** The tick is the first field of the state
hash, so no command that only changes the world can give back "the hash of the earlier turn,
exactly": only the simulation as it stood can. And a rule that is a command (`rule 1`) must
be the same command in the window, from the CLI and over MCP.

**Why a snapshot, and not stepping backwards.** The simulation has no inverse: friction,
settling and a round's flight are not undone by running them the other way. A saved state
before each tick is exact by construction, costs a copy of the simulation per tick (a world
with a board and a few dozen entities: small), and is bounded by the limit. The history is
one allocation shared by the session and its transactions (copy-on-write), so a transaction
that rolls back keeps the turns it had.

What is for the picture only is not taken back: the marks and dust of the ticks (`MarkRing`),
the sounds heard, the notes the HUD and the interface took of the events. They are in no state
hash.

## The journal, saves and replays

- `sim.undo` is recorded in the journal as any play command, with its result. A **replay**
  runs the undo as it ran and ends on the same hash (`journal.md`).
- **`sim.save` and `sim.load`** replay the whole journal, so a save made after an undo loads
  to the same state, and the loaded run keeps the turns its replay rebuilt: it can still undo.
  A load that starts over (`sim.stop`, `sim.start`) has none.
- A replay **stopped at a tick** (`replay --to-tick`, `replay_from {to_tick}`) stops where the
  run *first* reaches the tick. In a journal with an undo that is not a place of the run: the
  tick was reached twice. Save and load are the exact way back to such a state.

## Limits and open

- **256 turns, and the start.** Enough for a board's moves between two restarts; a world that wants more
  changes the constant.
- **A turn is one tick** (above). A turn that lasts until the world is at rest, for a bounded
  number of ticks, is the way to let the simulation's own motions take their time in a
  turn-based game; not built, no example needs it.
- **An idle tick is a turn.** A move that changes nothing (a press the rules ignore) is kept
  and counted: taking back "the last move that did something" is the pack's to know, or the
  player's to see.
- **The window** steps once a frame in a turn-based world. It does not yet offer a key for
  `sim.undo` of its own: a pack's menu does (`ui.md`, a `command` button).
