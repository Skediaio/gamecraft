# Mirror Garden

A turn-based optics puzzle and an example game for GameCraft: a garden of hexagons seen from
above, three lamps that shine red, green and blue light along the edges of the cells, mirrors
that bend a beam sixty degrees and prisms that split it in two. Turn the mirrors and the prisms,
one move at a time, until every crystal receives exactly the colour it asks for. The levels come
from the world's seed and are always solvable: the generator grows them from a solution and then
scrambles the pieces. The name, the rules and the look are this game's own.

```text
            · · · · R · · · ·        R: the red lamp, on the rim, shining west
           · · · / · · k · ·        /: a mirror, turned once
          · · · · · · · · · ·       k: a crystal that asks red (its pip)
         · · · · · · · · · · ·      \: a mirror in the cursor, the gold ring
        · · · · · · · · · · · ·     G: the green lamp
         · · · · · · · ( \ ) G      ·: a cell; a lit edge shows a bar in its colour
          · · · · · · · · · k
           · · · · · · · · · ·
            · · · · · · · · ·
```

The picture is the board seen square on (an orthographic camera, as data); the HUD shows the
level, the moves and the keys.

## Rules

- **The board** is a hexagon of radius 4: 61 cells, pointy-top. A cell is one number,
  `(q + 5) * 11 + (r + 5)` on the axial grid, and its variable `c<i>` says what it holds.
- **Light** leaves a lamp along one of the six cell directions. It crosses the edges between
  the cells: a lit edge shows three thin bars, red, green and blue, side by side, and a bar
  shows only while its colour travels over that edge. Colours add: a beam may be red and green
  at once.
- **A mirror** has two faces, two neighbouring sides of its cell (its orientation): a beam
  that enters through one leaves through the other, turned sixty degrees.
- **A prism** has one face (its orientation): a beam that enters through it goes straight on
  and a copy leaves two sides further, so it splits in two; a beam that enters elsewhere is
  sent out through that face. Two beams that meet in a prism leave it as one.
- **A crystal** asks for one or more colours, shown by pips at its foot, red, green, blue from
  left to right. Its gem takes the colour of the light that reaches it (dark when none does),
  with pips behind it for what it receives. It is lit when that is exactly what it asks for.
  The pips' places name the colours, so a player who cannot tell red from green reads the
  board the same way.
- **Win:** every crystal lit. The won screen offers the next level, the same level again, and
  quit. A move can be taken back, one at a time, back to the level's start (`sim.undo`).
- **Levels** grow with their number: two lamps at level 1 and three from level 2, prisms from
  level 2 (at most two), up to eight mirrors and five crystals to place (over 240 levels of
  four seeds a level uses one to ten pieces and one to five crystals), and beams that run
  further (at most 4 + level cells, seven from level 3). What a level holds comes from the
  world's seed and its number.

## Controls

| Key | Action |
|---|---|
| Left arrow, Right arrow | Choose the previous or the next piece (the gold ring) |
| Up arrow | Turn the piece one step clockwise |
| Down arrow | Turn the piece one step counter-clockwise |
| Escape | Pause menu |

They are data, `project/controls.json`: four actions of the pack (`select_prev`,
`select_next`, `turn_cw`, `turn_ccw`), and the engine's own actions unbound (nobody walks).
Choosing a piece is not a move: **Moves** counts the turns.

The game is **turn-based** (`view.set {turn_based: true}`, `docs/design/turns.md`): the
simulation steps only for an input record with a control on (a press is a turn; a key let go
is not), and whoever sends the input plays: the window's keys, `play --script`, an agent over
the control protocol.

## Screens

The start screen (`project/menus/start.json`) shows the rules and opens while `phase` is 0;
its Play sends `var.set {name: "phase", value: 1}`. Escape opens the pause menu
(`project/menus/pause.json`), which makes the game wait and has **Take back the last move**
(`sim.undo`) and **Play this level again** (`again`: the level is grown again from the same
seed, so it is the same level). The won screen (`project/menus/won.json`) opens while `phase`
is 3 and offers *Next level* (`next`) and the same level again. *Next level* and *Play this
level again* are a move of the game (`move: true` in the button's `act`, `docs/design/ui.md`):
the host sends the command and then `sim.step {move: true}`, so the won screen closes by its
rule and the tick comes with the click, in a world that steps on its input
(`docs/design/turns.md`). Each screen says with `opens` which value of `phase` brings it
up (`docs/design/ui.md`). Their words are in `project/lang/`, English and Flemish Dutch.

The HUD (`project/hud/mirror-garden.json`) binds text widgets to `var.level`, `var.moves` and
`var.phase` (the goal, the keys); its goal line has the role `objective`, so it takes the
engine's colour under a colour-blind palette (`ui.setting {palette}`, `docs/design/locale.md`).
That palette recolours the HUD and the menus only; the board's own cue is the pips.

## How it is made

Everything is commands and data, nothing is engine code for this game:

- `tools/garden.py` is the rules written once: it writes the 34 **scripts** that are the game
  (Rhai, `docs/design/scenarios.md`) and `build.json`, the script that builds the world: the
  soil, the 61 tiles, 156 edges with three hidden bars each (`b<cell>_<side><colour>`), the
  pool of eight mirrors, three prisms, five crystals (a gem and six pips each), three lamps and
  the cursor, the player's character (out of the picture: the one whose keys the scripts read),
  the variables, the objective and the triggers. The same file is the **twin** of the scripts:
  its `Level` grows a level with the same draws as they do and its `moves()` plays it, so the
  two are compared level by level.
- **The grid lives in world variables.** A cell is a number (`c<i>`: 0 empty, and for a piece
  the pool number and its orientation in the last digits), a lit cell a **stamp** (`s<i>`: the
  trace's number and six sides of three bits, red 1, green 2, blue 4), an edge the colours on
  it (`y<e>`). A script queues its commands until it ends, so a script keeps local copies of
  what it writes (its random stream, its board, its light) and emits once at the end.
- **The generator grows a level from its solution**: it walks beams from the lamps over empty
  cells, puts a piece where a beam turns and closes a crystal where it ends, so the solved
  board replays that light; then it turns every piece away (the scramble). A level whose light
  is too long to trace is grown again, at most three times; one that opens already lit is
  turned once more, every piece one step, and grown again when it is lit still. The random
  stream is a Park, Miller generator over the world's `seed` and the level's number: the same
  on every run, natively and as wasm.
- **Tracing** is three scripts (`trace0` to `trace2`, one per lamp) with a stack of at most
  four frames (cell, side, colour), and **drawing** is thirteen scripts that share one flag
  `dr` (rules may nest 32 deep; one flag is one hop whatever their number). Each of the thirteen
  owns five cells and reads a cell only when this trace or the one before touched it (a
  bitmask `msk0`..`msk2` and the previous one `pv00`..`pv12`), so a pass costs what the light
  is, not what the board is.
- The other scripts: `gen0`, `gp`, `g0`..`g3`, `gc`, `gh0`..`gh2` (a level is grown and the
  pieces of the one before are put away), `gs`, `gd` (the pieces are placed and turned, the
  crystals' pips set), `check` (the crystals, the `solved` flag), `fin` (turn or grow again a
  level that opens lit, or give the level free), `keys` (the four actions), `next` and `again`.
- **A level is built over two ticks.** The engine's scripts have a budget of 40 000 operations
  a tick, and growing the largest level, lighting it and drawing it do not fit in one: so the
  growth runs on the step a level starts on (the one *Next level* brings, or `sim.start` for
  the first), the light of the level before is hidden at its end, and its last script asks for
  the next turn (`request_turn()`, `docs/design/turns.md`): the tick that places the pieces,
  turns them, lights them and draws them, with a budget of its own and no key pressed. Before
  2026-12-07 the player's first press brought that tick, so the garden stood empty until then.
  `a-light` is the rule that runs first on every tick and starts that pass; a level that has to
  be turned or grown again asks for its next tick in `fin`. (One the budget cut short is ended
  on the next tick (`pend`): a press brings it, for the script that would ask was refused; no
  level of the four seeds' 24 needs it.)
- **Undo is the engine's** history (`sim.undo`), not a stack of the pack: a turn-based world
  keeps the simulation as it stood at the end of its last turns, and taking one back gives the
  earlier state hash exactly. The pack only sends the command.
- The camera is data: `camera.set {mode: "fixed", projection: "orthographic", height_m: 15.4,
  position: [0, 24, 9], look_at: [0, 0, 0]}` (`docs/design/camera.md`).

## Build, play, test

```sh
python3 examples/mirror-garden/tools/garden.py   # build.json, the playthroughs, levels.json
bash examples/mirror-garden/tools/build.sh       # world.gamecraft and the project's world folder
cargo run -p gamecraft -- examples/mirror-garden/project
cargo run -p gamecraft-cli -- play examples/mirror-garden/world.gamecraft \
  --script examples/mirror-garden/playthrough.json --ticks 0
```

`playthrough.json` wins three levels, one press and one tick at a time (24 presses, 24
turns); `playthrough-24.json` wins 24. `levels.json` is what the twin grows for four seeds and
24 levels each, the codes of every board. `apps/gamecraft-cli/tests/prototypes.rs` rebuilds
the world from `build.json`, plays both playthroughs through the built binary (a pinned state
hash each; the long one with the won screen after every level), grows every board of
`levels.json` in the engine and compares, checks that every edge's bars are the colours the
stamps give them, and plays `first-move.json` and `undo.json`. `gamecraft-wasmcheck`'s
`mirror-garden-playthrough`, `mirror-garden-24-levels` and `mirror-garden-undo` scenarios do
the same natively and as wasm. `mirror_garden_pictures.rs` renders the stills with a GPU and
reads them; `tools/shots.sh` renders them for a person (`tools/from-bundle.sh` from an
exported bundle). `examples/exports.json` lists the game for `cargo xtask export`.

`tools/play_agent.py` plays the game in the engine as an agent does, level after level of
any seeds (it reads the state over `serve`, waits for a level to be built and presses the
twin's solution): 96 levels of four seeds are grown as the twin grows them, built and won.

To look into a game: `tools/show_state.py` prints a `play` answer's board in text;
`tools/probe.py` and `tools/show_probe.py` play a script over `serve` line by line and print
every refusal, every trigger error and the board (each tool's first lines say the pipes);
`tools/rhai_probe.py` checks in the engine what its Rhai allows that the rules rely on.

## What the example brought the engine

- **A turn-based world** (`view.set {turn_based: true}`): it steps on its input and not on the
  clock, and **`sim.undo`** takes its turns back (`docs/design/turns.md`).

## Licence

MIT, like the engine. The example has no assets: everything is shapes and data.
