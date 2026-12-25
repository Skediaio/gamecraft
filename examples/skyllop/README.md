# Skyllop

A short side-on 3D platformer and an example game for GameCraft: a small hopper runs and
jumps east across thirteen slabs that float above a sea of clouds, gathers tokens, rides a
lift and a ferry, jumps over two sweeping red bars and reaches the beacon before the clock
runs out. The name, the hopper, the course, the colours and the rules are this game's own:
nothing is taken from an existing game.

The camera is data, a side-on follow camera; the HUD shows the tokens, the score, the clock
and the lives; the start, pause, won and game-over screens are menus as data, in English and
Flemish Dutch. Everything is commands: the world is built by a script of engine commands,
the rules are four pack scripts and a set of triggers, and no engine code is specific to
this game.

## Rules

- **The course** runs west to east (east is to the right). Every slab is a coloured base with
  a pale cap; a fall below the clouds costs a life. A **lift** (a slab that rises and sinks
  every 5 s) takes the hopper up to the checkpoint, and a **ferry** (a slab that glides across
  the longest gap and back in 4.8 s) carries it east: a hopper standing on it goes with it.
- **Tokens:** twelve gold gems along the course. Walking through one takes it. The **beacon
  lights at eight**: with fewer, reaching it only says so.
- **Red bars** sweep two of the slabs, back and forth (4 s a round trip). Touching one costs a life
  and brings the hopper back to the last pad. Each bar leaves a safe end on both sides of its
  slab: wait there and jump over the bar as it comes.
- **Lives:** three. A fall or a bar costs one and puts the hopper back on the start pad, or on
  the **checkpoint** pad after the lift once it was touched. The third one ends the game.
- **The clock:** 2:30. Running out of time ends the game.
- **Win:** reach the beacon with eight tokens or more. **Score:** 100 a token and a point per
  tenth of a second left; the winning playthrough below scores 2360 with all twelve tokens.
- A jump goes higher the longer Space is held; a press just after walking off an edge still
  jumps (a grace of 8 ticks), so a late jump is not a fall.

A first play takes two to four minutes. The planned, perfect run takes 34.4 s.

## Controls

| Key | Action |
|---|---|
| D, right arrow, gamepad stick right | Run east |
| A, left arrow, gamepad stick left | Run west |
| Space (hold for a higher jump) | Jump |
| Escape | Pause menu |

They are data, `project/controls.json`; the start screen shows them and the pause menu's
settings rebind them. The mouse does not turn the camera: it is a camera the world places,
which takes no look (`docs/design/camera.md`, *Look*), so the controls list leaves the look
out.

## Screens

The start screen (`project/menus/start.json`) shows the rules and the keys and opens while
`phase` is 0; its Play sends `var.set {name: "phase", value: 1}`. Escape opens the pause menu
(`project/menus/pause.json`), which makes the game wait. The won screen
(`project/menus/won.json`) opens at `phase` 3 with the score. Two game-over screens open at
`phase` 2: one for three lives lost (`project/menus/gameover.json`, `over_reason` 1), one for
the clock (`project/menus/gameover-time.json`, `over_reason` 2); both show the score and offer
*Play again* (`restart`: the simulation starts again from the document, and its `then` sets
`phase` to 1, so the climb begins at once). Each menu says with `opens` which condition brings
it up and with `pause` whether the game waits behind it (`docs/design/ui.md`). Their words
are in `project/lang/`, English and Flemish Dutch.

The HUD (`project/hud/skyllop.json`) binds text widgets to the world variables `tokens`,
`score`, `clock_text` and `lives` (`var.<name>`), shows the goal as a hint at the bottom (the
beacon's rule until it is lit, then "reach it"), and the game's notices.

## How it is made

- `tools/generate.py` writes `build.json`, the script that builds the world with engine
  commands: the slabs (a base, a cap and a round keel each), a few drifting pebbles, the lift and
  the ferry as prefabs, the two sweepers (a red shape over a zone), the twelve tokens (a zone
  with a gem and a light, one prefab placed twelve times), the checkpoint, the beacon, the
  player's character, the camera, the variables, the objective, the timer, the music, the
  triggers and the scripts. It also writes the project's pack files.
- **Triggers** (`docs/design/scenarios.md`): twelve token triggers (`enter` of the token's
  zone: the gem goes out, `tokens` goes up, a sound, a notice), `beacon-lit` (at eight tokens
  the flame shows and the halo goes), `checkpoint`, `goal` (the beacon's zone with eight
  tokens or more: the objective is done, `phase` 3, the clock stops), `goal-shut` (a hint
  with fewer), `time-up` (the clock's timer: `phase` 2, `over_reason` 2) and two hazard
  triggers (the bars' zones set `hurt`).
- **Scripts** (Rhai, a tick each): `movers` moves the bars, the lift and the ferry along
  triangle waves of `event.tick`, the same on every run, and carries a hopper that stands on
  the ferry with it (`entity.set` of its position); `clock` writes `clock_text` as m:ss and
  the score, and ends a fall (`y < -4`) through `hurt`; `respawn` (on `hurt`) takes a life,
  sounds, and puts the hopper back on the pad, or ends the game at the third; `phases` starts
  the clock with the game and makes the last score exact at the end.
- **The jump is the engine's**, improved for a platformer in a general form
  (`docs/design/falls.md`, *A platformer's jump*): the character's `jump` block holds
  `coyote_ticks` (8), `rise_gravity_mps2` (34) and `fall_gravity_mps2` (24), so a held jump is
  2.44 m high and 7.00 m long at a run of 6 m/s, a tap a short hop, and the fall is quicker
  than the rise.
- The prefabs are defined in the order of their ids (`ferry`, `lift`, `token`). A project keeps
  them as files named by id, in that order, and the state hash is taken of the world's text,
  prefabs included: in another order the project and the lone world file hash differently from
  the first tick.
- The camera is data: `camera.set {mode: "follow", offset: [0, 0, 12.5], follow_height_m: 1.6,
  turn_with_entity: false}` (`docs/design/camera.md`).
- Sound is synthesised by `tools/make_sounds.py` (sines and seeded noise, CC0, each file with
  its licence record): a token, a hit, the checkpoint, the beacon, a win, a loss, and a
  looping tune of four chords.

## Build, play, test

```sh
python3 examples/skyllop/tools/generate.py       # build.json, the losing scripts, the pack files
bash examples/skyllop/tools/make_project.sh      # world.gamecraft and the project's world files
python3 examples/skyllop/tools/make_sounds.py    # the sounds
python3 examples/skyllop/tools/playthrough.py    # plans the winning run: playthrough.json
cargo run -p gamecraft -- examples/skyllop/project   # the window, with the pack
```

`make_project.sh` builds `world.gamecraft` from `build.json`
(`run --new '{"name": "Skyllop", "seed": 11}'`) and writes `project/worlds/climb` and
`project/prefabs` from it with `project new`; the rest of `project/` is written by the two
generators. Run cargo on a build server.

`playthrough.json` is planned with the real engine in the loop: `tools/playthrough.py` opens
the world over `gamecraft-cli serve`, reads the hopper's state and the movers' places, and
sends `sim.input` and `sim.step` line by line, jumping each gap from the engine's own jump
profile and waiting for each bar and for the ferry. It wins at 34.4 s with all twelve tokens
and three lives. `lose.json` runs east and never jumps (three falls: the game over at 5.8 s),
`lose-time.json` stands still until the clock runs out. `tools/check.py` replays the three
and prints the hashes the tests pin; `tools/trace.py` prints a trace of a script;
`tools/shots.py` renders the stills.

`apps/gamecraft-cli/tests/prototypes.rs` rebuilds the world from `build.json` (it must equal
the committed file) and plays the three scripts through the built binary, the win with a
pinned state hash that a second run repeats; `projects.rs` checks that the project is the
committed world and plays the same; `skyllop_pictures.rs` draws the start screen, games in
play and the end screens over the control protocol; the `skyllop-playthrough` scenario of
`gamecraft-wasmcheck` plays the win natively and as wasm (the same hash). `examples/exports.json`
lists the game for `cargo xtask export`.

When a hash changes, the change must be meant (the simulation, the rules or the course
changed): update the pins in `prototypes.rs` and `crates/gamecraft-wasmcheck/tests/scenarios.rs`
with `tools/check.py`, and say so in the commit.
