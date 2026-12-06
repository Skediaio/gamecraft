# Burrow Keeper

A small colony sim seen from above, and an example game for GameCraft: six workers live in a
chamber under a hill. The keeper (the player) marks earth to dig out and open ground to till,
and gives every worker its job; roots sprout on dug ground, haulers bring them to the store,
and the colony eats through four seasons. Dig, and the hill feeds it; do nothing, and it
starves. The name, the hill, the workers, the colours and the rules are this game's own:
nothing is taken from an existing game.

The camera is data, an orthographic view from above; the HUD shows the day, the season, the
store, the workers and the selected worker's job; the start, pause, won and game-over screens
are menus as data, in English and Flemish Dutch; five sounds are played. Everything is
commands: the world is built by a script of engine commands, the rules are eleven pack
scripts over the engine's `task` and `worker` components (`docs/design/tasks.md`), and no
engine code is specific to this game.

```text
          ■ ■ ■ ■ ■          row 0
        ■ ■ ■ ■ ■ ■ ■        row 1
      ■ ■ ■ ■ ■ ■ ■ ■ ■      row 2
      ■ ■ ■ · · · ■ ■ ■      row 3
      ■ ■ ■ ▣ · ⌂ ■ ■ ■      row 4   the store (▣) and the nest (⌂) in the chamber
      ■ ■ ■ · · · ■ ■ ■      row 5
      ■ ■ ■ ■ ■ ■ ■ ■ ■      row 6
        ■ ■ ■ ■ ■ ■ ■        row 7
          ■ ■ ■ ■ ■          row 8
```

## Rules

- **The hill** is a disc of 9 by 9 cells, 2 m each, 60 blocks of earth, higher towards the
  middle (0.7 m, 1.05 m and 1.4 m). The **chamber** in the middle, three by three cells, is
  open; the **store** stands on its west side and the **nest** on its east side.
- **Digging:** mark a block of earth next to open ground (`Space`); a digger walks there and
  digs it out in 4 s. A block with no open neighbour is refused with a notice. A mark on
  open ground **tills** it instead: a farmer comes and tills it in 2 s.
- **Roots** sprout at each dawn on open ground, one chance in five; on tilled ground one in
  two. Nothing sprouts in winter. A hauler walks to a root, pulls it up (1 s), brings it to
  the store and puts it in (1 s).
- **Jobs:** dig, haul, till (farm), rest. The six workers start as haulers; the keeper gives
  each her job. After six works a worker is tired and rests at the nest for 8 s, then takes
  its job again.
- **The year:** a day is 12 s, a season three days, the year four seasons (2 min 32 s).
- **The meal:** at each dawn the colony eats. A root feeds two workers, so six workers eat
  three; **every root the store lacks at the meal costs a worker**. The store starts with
  four roots.
- **Win:** end the year with four workers or more. **Score:** the workers and the roots left.
  **Lose:** fewer than four workers are left, or the last one starves.

The chamber alone grows too little for six: a colony that is left alone loses a worker on
the second day, and the burrow is lost on the fifth (`lose.json`). With the hill dug out and
tilled, the year ends with six workers and 14 roots (`playthrough.json`).

## Controls

| Keys | Gamepad | Does |
|---|---|---|
| `W` `A` `S` `D` | left stick | move the cursor over the hill |
| `Space` | south button | mark earth next to open ground (dig), or open ground (till) |
| `X` | east button | take a mark back |
| `1` | north button | the selected worker digs |
| `2` | | the selected worker hauls roots |
| `3` | | the selected worker tills ground |
| `4` | | the selected worker rests |
| `Tab` or `Q` | right trigger | select the next worker |
| `Esc` | | the pause menu |

The keys are the pack's own actions (`project/controls.json`): `cursor_x`, `cursor_y`,
`mark`, `cancel`, `job_dig`, `job_haul`, `job_farm`, `job_rest` and `next_worker`, read by
scripts from the keeper's input. The engine's own actions are unbound.

## Screens

- **Start:** the six rules, Play, Settings, Quit (`menus/start.json`).
- **Pause:** Resume, the language, the text size, the palette, reduced motion, three volume
  sliders and the pack's controls; Play again and Quit (`menus/pause.json`).
- **Won:** "The year is over" and the score (`menus/won.json`).
- **Game over:** "The burrow is lost", why (the last worker starved, or fewer than four were
  left) and Play again (`menus/gameover.json`, `menus/gameover-few.json`).

## How it is made

- `tools/generate.py` writes everything: `build.json` (the world as 235 engine commands),
  `playthrough.json` (a game won with the keys: two diggers, three haulers, a farmer), the
  project's `pack.json`, `controls.json`, HUD, menus, both languages and the eleven scripts
  (Rhai, one rule each, under 2,000 characters).
- **The world:** a flat meadow of 64 m, the blocks of the hill, the store and the nest (each
  with a repeating `task`: `deliver` and `rest`), six characters with a `worker` component
  (`jobs: ["haul"]`, `reach_m: 2`) that walk the navigation mesh, the keeper out of the
  picture (its input is what the scripts read), the cursor and the halo.
- **The rules** are the engine's tasks and the pack's words for them. A marked block gets a
  `dig` task, a sprouted root a `haul` task, a patch a `farm` task; the simulation walks the
  workers there and raises `task_done`; the `done` script removes the block, counts the root
  and gives the worker its next job. The hill's cells are variables (`s<column>_<row>`), the
  HUD reads the rest (`day`, `food`, `alive`, `sel_*`).
- **Navigation follows the digging:** every block dug out is removed from the world, and the
  navigation marks only the tiles where it stood (`ac427ff`).
- **Sound** (`tools/make_sounds.py`, CC0, summed from sines and seeded noise): a crunch when
  a block is dug out, a pop when a root is stored, a tone that sinks when the store comes up
  short, a jingle for a year won and one for a burrow lost.

## Build, play, test

```sh
cargo build -p gamecraft-cli                         # on a build server
python3 examples/burrow-keeper/tools/generate.py     # writes build.json, the plays, the pack files
python3 examples/burrow-keeper/tools/make_sounds.py  # writes project/assets/audio/
bash examples/burrow-keeper/tools/make_project.sh    # writes world.gamecraft and project/worlds/
```

## Play in the CLI

```sh
# The scripted keeper wins: the objective "year" is done, the hash b5b98cfdeabbf066 at 160 s.
gamecraft-cli play examples/burrow-keeper/world.gamecraft \
    --script examples/burrow-keeper/playthrough.json --seconds 160
# Left alone: the objective "year" is failed on the fifth day, the hash 30b32beefffbc56d at 165 s.
gamecraft-cli play examples/burrow-keeper/world.gamecraft --script examples/burrow-keeper/lose.json --seconds 165
# The project folder plays the same game with the pack's HUD, menus, sounds and keys.
gamecraft-cli play examples/burrow-keeper/project \
    --script examples/burrow-keeper/playthrough.json --seconds 160
# Both plays over the control protocol, the state of the rules printed, a day a line:
python3 examples/burrow-keeper/tools/check.py
python3 examples/burrow-keeper/tools/trace.py playthrough.json --brief
# The stills (a GPU): the start screen in two languages, three games in play, won, game over.
python3 examples/burrow-keeper/tools/shots.py
```

## Performance

`tools/measure.py` steps 240 workers over a flat field of 200 m for 20 000 ticks and prints
what the engine counts (a debug build, 2026-12-06):

| World | Ticks a second | Work |
|---|---|---|
| 240 workers, no tasks | 1328 | nothing built, no way, no look |
| 240 workers, 188 tasks | 242 | 45 tiles built, 10 111 ways, 112 looks a tick, 110 tasks done once |
| 240 workers over 240 used-up tasks, before `OpenTasks` | 84 | 57 600 looks a tick |
| the same, after | 135 | no look |

The busy world, saved at tick 10 000 and loaded again, ends on the hash of the run that was
never interrupted (`9f75f3d483eca7d2` at the save, `a907bd6df9a5ea9b` at the end).

## Tests

- `apps/gamecraft-cli/tests/prototypes.rs`: the world is what `build.json` builds, the
  playthrough wins with hash `b5b98cfdeabbf066` and repeats it, the losing script loses with
  `30b32beefffbc56d`.
- `crates/gamecraft-wasmcheck`: the scenarios `burrow-keeper-playthrough` and
  `burrow-keeper-lost` hash every second natively and in wasm (`cargo xtask wasm-hash`).
- `apps/gamecraft-cli/tests/projects.rs`: every example's controls file is used and binds the
  keys its screens name.
