# Stackfall

A falling-block puzzle and an example game for GameCraft: pieces of three to five blocks
drop into a well ten columns wide and twenty rows high; a full row clears and scores; the
drop quickens as rows clear. Clear five lines and you win; the game is lost when a new piece
cannot enter. The name, the seven pieces, their colours, the scoring and the rules are this
game's own: nothing is taken from an existing game.

```text
        · · · · · · · · · ·      rows 19 to 8: empty
     7  · · · · · · · · · ·
     6  · · · · · · · · · ·
     5  · · · · · ■ ■ ■ ■      a Hook, turned once
     4  · · · · · ■ · · ·
     3  · · · · · · · · ·
     2  · · · · · · · · ·
     1  ■ ■ ■ ■ · · ■ ■ ■
     0  ■ ■ ■ ■ ■ ■ ■ ■ ■      full: this row clears
      ━━━━━━━━━━━━━━━━━━
```

The picture is the well seen square on (an orthographic camera, as data); the HUD beside it
shows the score, the lines and the level.

## Rules

- The seven pieces: **Dash** (three in a row), **Corner** (an L of three), **Step** (a
  zigzag of four), **Block** (a square of four), **Tee** (a T of four), **Plus** (a cross of
  five) and **Hook** (four tall with one beside its top). They come in the order a seeded generator
  gives them (the world's `rng` variable, a Park, Miller generator: the same on every run).
- A piece turns a quarter clockwise in its own box; a turn against a wall or the stack is
  refused (no kick).
- A piece falls one row every 45 ticks less five a level (60 ticks a second), three ticks at
  the least: a row cleared every ten lines raises the level.
- A full row clears: 100 × level × lines², so one line is 100 at level 1, two in one go 400,
  three 900, four 1600. A hard drop scores two a cell. A cleared row's blocks slide down one
  row a tick, then the rows are looked at again (a second full row goes the same way).
- **Win:** five lines. **Lost:** a piece that does not fit where pieces enter.
- The soft drop (held) speeds the fall to about ten rows a second; left and right repeat
  after a hold of a quarter second.

## Controls

| Key | Action |
|---|---|
| Left arrow, right arrow | Move the piece one column |
| Up arrow | Turn the piece a quarter clockwise |
| Down arrow (held) | Soft drop |
| Space | Hard drop |
| Escape | Pause menu |

They are data, `project/controls.json`: five actions of the pack, and the engine's own
actions unbound (a falling-block game has no character to walk or fire), so the pause menu
lists the five and the window's keys (`bound_only`, `decisions.md` 2026-12-05). The look
stays bound as the engine binds it: the fixed camera is a camera the world places and takes
none of it (`docs/design/camera.md`, *Look*), so the list leaves it out too. A
declared action may not bear an engine action's name (`move_right` is the engine's strafe
axis): the file is refused as a whole and the keys do nothing, which
`projects.rs` now checks for every example.

## Screens

The start screen (`project/menus/start.json`) shows the rules and opens while `phase` is 0;
its Play sends `var.set {name: "phase", value: 1}`. Escape opens the pause menu
(`project/menus/pause.json`), which makes the game wait. When the stack reaches the top the
game-over screen (`project/menus/gameover.json`) shows the score and the lines and offers
*Play again* (`restart`: the simulation stops and starts from the document, and its `then`
sets `phase` to 1, so a new stack begins at once). The won screen (`project/menus/won.json`)
does the same after five lines. Each says with `opens` which value of `phase` brings it up,
and with `pause` whether the game waits behind it; the engine opens and closes them as the
variable changes (`docs/design/ui.md`). Their words are in `project/lang/`, English and
Flemish Dutch.

The HUD (`project/hud/stackfall.json`) binds text widgets to the world variables `score`,
`lines` and `level` (`var.score`, ...) and shows the goal and the keys.

## How it is made

Everything is commands and data, nothing is engine code for this game:

- `tools/generate.py` writes `build.json`, the script that builds the world: the well (a
  floor, two walls, a back panel), 200 block entities `b<x>_<y>` (one a cell, hidden until a
  piece fills it), the five blocks `p0`..`p4` of the falling piece, the player's character
  (far to the side and out of the picture: the one whose keys the scripts read), the
  variables, the objective, the triggers and the nine **scripts** that are the rules.
- **The grid lives in world variables, not in entities.** A row is a number with a digit a
  column (0 empty, the piece's kind + 1 filled): a script reads it with
  `variable("r" + text(y))`, divides and takes the rest as whole numbers, and writes a row
  with one `var.set`. A clear moves the rows with at most twenty commands, where moving the
  blocks of every cell would take two hundred (a script may queue 64). The blocks are the
  *view* of those variables: a lock shows at most five, a clear hides ten, and the shift that
  follows brings one row of blocks in line each tick. The scripts, the HUD and the menus all
  read the same variables, so nothing is kept twice.
- The scripts (`docs/design/scenarios.md`, Rhai): `control` (the keys that ask for a turn or
  a hard drop, the soft drop), `gravity` (the fall, the hard drop), `lock` (the piece goes
  into the rows), `check` (a full row goes out, the score), `shift` (the blocks follow, a row
  a tick), `spawn` (the next piece of the seeded order; the piece that does not fit ends the
  game), `rotate`, `key_left` and `key_right`. Input is `sim.input` with the pack's actions,
  whoever sends it: the window's keys, `play --script`, an agent.
- The camera is data: `camera.set {mode: "fixed", projection: "orthographic", height_m: 23,
  position: [0, 10.5, 40], look_at: [0, 10.5, 0]}` (`docs/design/camera.md`).

## Build, play, test

```sh
python3 examples/stackfall/tools/generate.py            # writes build.json
gamecraft-cli run --new '{"name": "Stackfall", "seed": 8}' \
  --script examples/stackfall/build.json --out examples/stackfall/world.gamecraft
bash examples/stackfall/tools/make_project.sh           # the project's world files
python3 examples/stackfall/tools/playthrough.py         # writes playthrough.json
cargo run -p gamecraft -- examples/stackfall/project    # the window, with the pack
```

`playthrough.json` is written by a simulation of the same rules (`tools/playthrough.py`): it
places each piece where the stack stays low, even and without holes, and wins with the 25th
piece. `lose.json` starts the game and touches nothing. `apps/gamecraft-cli/tests/prototypes.rs`
plays both through the built binary (the win with a pinned state hash) and the
`stackfall-playthrough` scenario of `gamecraft-wasmcheck` plays the win natively and as wasm.
`examples/exports.json` lists the game for `cargo xtask export`.

## What the example brought the engine

- A menu says with `pause` that the game waits while it is open and with `opens` which
  condition shows it (a game-over screen a script brings up with `var.set`); its text may
  show a variable (`{"bind": "var.score"}`); `ui.act` has `restart` (`docs/design/ui.md`).
- Expressions and scripts have `whole(x)` (a variable's number as a whole one) and `text(x)`
  (`docs/design/scenarios.md`).
- It is the first game to show its numbers through the HUD's `var.<name>` bindings
  (`docs/design/hud.md`).

## Licence

MIT, like the engine. The example has no assets: everything is shapes and data.
