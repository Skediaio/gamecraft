# Lamplighter Drift

A short side-on glider game and an example game for GameCraft, and its first one made of
sprites and tile maps: a hang glider drifts east over a small town at dusk on the evening
wind, climbs over the smoke of its chimneys and lights eighteen rooftop lamps before the
night falls. The town is a tile map of pixel-art tiles, the houses behind it and the hills
behind those are two more at another depth, and the glider, the lamps, the chimneys and the
clouds are sprites from sheets. The name, the town, the glider, the colours and the rules are
this game's own: nothing is taken from an existing game.

The camera is data, a side-on orthographic follow camera; the HUD shows the lamps, the oil,
the night's clock and the wind; the start, pause, won and two game-over screens are menus as
data, in English and Flemish Dutch. Everything is commands: the world is built by a script
of engine commands, the rules are seven pack scripts and a trigger, and no engine code is
specific to this game.

## Rules

- **The town** runs west to east (east is to the right), 39 houses in rows of four: a plain
  house, a ridge house with a low lamp on its ridge, a wide slope house with a chimney on
  it, and a tower with a high lamp on its parapet (every other tower a chimney too). Eighteen
  lamps, fourteen chimneys. The street lies below; the glider starts over the west end, a
  little under the first lamp.
- **The lamp** passes for lit when the glider flies through its glass: the lamp shows a warm
  halo, a chime sounds, and `lit` goes up.
- **The flight** is an arcade glider's. The pitch the pilot holds tilts the path by up to
  0.55 rad: a dive gains speed, a climb loses it, and drag settles the speed back at the
  cruise of 8 m/s. Speeds run from 3.5 to 18 m/s; under 4.5 m/s a pulled-up wing stalls and
  drops its nose. The glider holds its height at the cruise.
- **Updrafts:** over a chimney's smoke (2.2 m either side, up to 16 m above its pot) the air
  rises at 6 m/s: fly over a chimney to climb. The world's own wind carries the glider along
  at its speed (`wind()` in the scripts, the same air the smoke and the sounds take).
- **The wind** turns every 24 s: it springs up over 6 s, blows its full 3.5 m/s for 12 s and
  fades over 6 s, then comes from the other side. The HUD's arrow shows where it blows, its
  bar how hard, and the smoke shows it in the world.
- **The night** falls 2:30 after the start. All eighteen lamps lit before that wins the game.
- **Oil:** a crash, flying into a roof, a cornice, a parapet or the street, spills oil and
  puts the glider back up over the same roof at the cruise speed. The third crash ends the
  game.
- **Score:** 100 a lamp and a point per second of evening left; the planned run below scores
  1924 (18 lamps at 25.7 s).

A first play takes two to four minutes. The planned, perfect run takes 25.7 s.

## Controls

| Key | Action |
|---|---|
| Up arrow, W, gamepad left stick up | Pull up (slower) |
| Down arrow, S, gamepad left stick down | Dive (faster) |
| Escape | Pause menu |

They are data, `project/controls.json`: the game declares an axis action of its own, `pitch`,
and binds nothing of a walker's. The start screen shows them and the pause menu's settings
rebind them. The mouse does not turn the camera: it is a camera the world places, which
takes no look (`docs/design/camera.md`, *Look*), so the controls list leaves the look out.

## Screens

The start screen (`project/menus/start.json`) shows the rules and the keys and opens while
`phase` is 0; its Play sends `var.set {name: "phase", value: 1}`. Escape opens the pause menu
(`project/menus/pause.json`), which makes the game wait. The won screen
(`project/menus/won.json`) opens at `phase` 3 with the score. Two game-over screens open at
`phase` 2, by `over_reason`: `project/menus/lost.json` for three crashes (1) and
`project/menus/lost-night.json` for the night (2); both show the lamps that were lit and
offer *Drift again* (`restart`: the simulation starts again from the document, and its
`then` sets `phase` to 1, so the drift begins at once). Each menu says with `opens` which
condition brings it up and with `pause` whether the game waits behind it
(`docs/design/ui.md`). Their words are in `project/lang/`, English and Flemish Dutch.

The HUD (`project/hud/lamplighter.json`) binds text widgets to the world variables `lit`,
`lives` and `clock_text`, a bar to `night_share`, and to the wind an icon (three pictures:
the wind to the east, to the west, calm) and a bar for `wind_speed`, all shown while `phase`
is 1; it shows the game's notices.

## Pictures

All of it is drawn by `tools/make_sheets.py`, pixel by pixel at 16 pixels to a metre, into
PNG sheets with licence records (CC0) in `project/assets/sprites/`:

- `town.png`, sixteen tiles: three bricks with their windows dark and lit, doors, cornices,
  roof tiles and their slopes, a parapet. The town is one wall plane of 246 by 14 cells over
  the street.
- `street.png`: cobbles and pavement under the town; `far.png` and `hills.png`: the houses
  behind the town and the hills behind those, as silhouettes with a few lit windows.
- `glider.png`: four frames of the glider, its wings flexing; `lamp.png` and `lamp-lit.png`:
  the lamp dark, and lit in a soft halo of its own light (a blended sprite); `chimney.png`,
  `cloud.png`: the chimney pot and a cloud in two frames.

The three planes lie at another depth: the town at −1 m, the street, the lamps and the
chimneys at −0.5 m, the glider at 0; the far houses at −40 m and the hills at −80 m move at
half and a quarter of the camera's travel (`layers.rhai`), so the town scrolls past them.

## How it is made

- `tools/generate.py` writes `build.json`, the script that builds the world with engine
  commands: the terrain (flat), the evening's environment, the four tile maps (`tilemap.add`),
  the sheets (`sheet.add`), the houses as data of the ground script,
  the eighteen lamps as two entities each (dark and lit, `entity.set {visible}` swaps them),
  the chimneys with their smoke, the clouds, the glider and the focus the camera follows, the
  pilot (a character far below the town, whose `pitch` action the flight reads), the camera,
  the variables, the objective, the timer, the sound, the music, the trigger and the seven
  scripts. It also writes the project's pack files: `pack.json`, `controls.json`, the HUD,
  the menus and the two languages.
- **The trigger** (`docs/design/scenarios.md`): `night-fell`, the timer of the night (the
  objective fails, `over_reason` 2, `phase` 2).
- **Scripts** (Rhai): `drift` moves the glider every tick through its flight, the wind and
  the updrafts, and moves the glider and the focus; `ground` knows the houses as whole
  metres and ends a flight that meets one (`ground.rhai`, *A crash*); `lamps` lights the lamp
  the glider passes (the two entities swap, `lit` goes up, a chime, a notice); `layers`
  moves the far houses and the hills at their share of the travel; `wind` turns the wind and
  sets the world's; `clock` writes `clock_text` and `night_share`; `phases` (on `phase`)
  starts the clock and the music with the game, ends it by a crash or by the night, and
  makes the score exact at the end. A script shares nothing with another but the world's
  variables, so each holds its own data as constants.
- **A lamp is shown and hidden, never rebuilt:** `entity.set {visible}` on a sprite or a tile
  map draws it or leaves it out without a rebuild of the picture (`docs/design/sprites.md`).
- **The camera is data:** `camera.set {mode: "follow", target: "Focus", projection:
  "orthographic", height_m: 20, offset: [0, 0, 60]}` (`docs/design/camera.md`). Its target
  is an entity of its own, `Focus`, which follows the glider's height a little late, so the
  picture steadies.
- Sound is synthesised by `tools/make_sounds.py` (sines and seeded noise, CC0, each file
  with its licence record): a lamp's chime, a crash, a jingle for a win and one for a loss,
  and a looping piece for the evening air (`music.add` in the build, `music.play` when the
  game starts).

## Build, play, test

```sh
python3 examples/lamplighter-drift/tools/make_sheets.py     # the sheets and their records
python3 examples/lamplighter-drift/tools/make_sounds.py     # the sounds and their records
python3 examples/lamplighter-drift/tools/generate.py        # build.json and the pack files
bash examples/lamplighter-drift/tools/make_project.sh       # world.gamecraft, the project's world
python3 examples/lamplighter-drift/tools/playthrough.py     # plans the winning run
cargo run -p gamecraft -- examples/lamplighter-drift/project   # the window, with the pack
```

`make_project.sh` builds `world.gamecraft` from `build.json`
(`run --new '{"name": "Lamplighter Drift", "seed": 6}'`) and writes `project/worlds/drift`
from it with `project new`; the rest of `project/` is written by the generators. Run cargo on
a build server.

`playthrough.json` is planned with the real engine in the loop: `tools/playthrough.py` opens
the world over `gamecraft-cli serve`, reads the glider's variables, and sends `sim.input` and
`sim.step` line by line, choosing the pitch from five candidates ten ticks ahead: a dive for
speed, a soar over a chimney, a climb to the next lamp. It wins at 25.7 s with all eighteen
lamps and all the oil. `lose-crash.json` dives into the roofs (three crashes: the game over
at 10.0 s); `lose-night.json` flies level from the start and lights no lamp (the night falls
at 150 s). `tools/check.py` replays the three and prints the hashes the tests pin;
`tools/trace.py` prints a trace of a script; `tools/shots.py` renders stills of a game over
the checkout's project, and `tools/export_stills.sh` exports the game as an AppImage and
renders them from that bundle (`tools/shots.sh`), which is what the roadmap asks of an
example: stills of actual play from the exported game, looked at.

`apps/gamecraft-cli/tests/prototypes.rs` rebuilds the world from `build.json` (it must equal
the committed file) and plays the three scripts through the built binary, each with a pinned
state hash (the win with a second run that repeats it); `projects.rs` checks that the project
is the committed world and plays the same game (its hash is its own: a project's file names
the camera's target, `Focus`, where the world file gives its id, and the camera is document
text); `lamplighter_pictures.rs` draws the start screen, games in play and the end screens
over the control protocol; the `lamplighter-playthrough` and `lamplighter-crash` scenarios of
`gamecraft-wasmcheck` play the win and the loss natively and as wasm (the same hashes).
`examples/exports.json` lists the game for `cargo xtask export`.

When a hash changes, the change must be meant (the simulation, the rules or the town
changed): update the pins in `prototypes.rs`, `projects.rs` and
`crates/gamecraft-wasmcheck/tests/scenarios.rs` with `tools/check.py`, and say so in the
commit.
