# Tumble

A walled yard with a stone plinth in the middle. On the plinth stands a stack: eleven crates in
three rows (4, 4 and 3) with a plank as a shelf between the rows, and a red beam hangs on a rope
from a gantry in front of it. South of the plinth is a throwing spot with three heavy balls.
Knock every crate off the plinth with those three balls. The level is won when no crate is left
on the plinth, and lost when the last ball has been thrown, five seconds have passed and a crate
still stands.

A physics puzzle a person plays: the thrower on the spot takes a ball in its hands, aims and
throws it; the camera sits behind and above it, so the stack is in view. The crates, the planks,
the beam and the balls are rigid bodies, the rope is a joint, and the game's rules are a script
and triggers over the simulation. Everything here was made with engine commands only, nothing
else.

| File | What it is |
|---|---|
| `build.json` | The `gamecraft-cli run` script that builds the whole world from nothing: terrain, environment, the camera, the plinth, the gantry, the stack, the beam and its rope (a `distance` joint), the walls, the throwing spot with its three balls, the thrower (a character with a `throw` block, tagged `player`), and the rules: five variables, the objective, the `judge` script, the timers and the triggers |
| `world.gamecraft` | The result of that script (a test checks that building it again gives the same world) |
| `playthrough.json` | A `gamecraft-cli play` script for an agent: three `body.impulse` throws, five seconds apart, that bring all eleven crates down. It wins at 12 s |
| `playthrough-person.json` | The same game won as a person plays it, with `sim.input` records only: the thrower takes a ball with `interact`, aims with `face` and `pitch_deg`, charges with the primary action and lets go. Two throws are enough (the first takes nine crates off, the second the last two); it wins at 9.2 s |
| `pack.json`, `hud/tumble.json`, `worlds/yard/` | The same world as a pack (`docs/design/projects.md`) with a HUD profile, four sounds, two languages and three menus |
| `menus/start.json`, `menus/won.json`, `menus/lost.json` | The start menu (the goal, the controls, Play, Settings, Quit) and the menus that open when the game is won or lost (Play again, Quit). The pause menu is the engine's own (Escape) |
| `lang/en.json`, `lang/nl-BE.json` | Every word of the menus, the HUD and the messages, in English and in Flemish Dutch |
| `assets/audio/*.wav` | Four sounds, made by `tools/make_sounds.py` (CC0; a licence record beside each) |
| `tools/` | `make_project.sh` (the world file as the project), `make_sounds.py`, `person.py` (tries, searches and writes a person's playthrough), `shots.py` and `bundle_shots.sh` (the stills, from the checkout or from an exported bundle) |

## Play in the window

```sh
gamecraft examples/tumble
```

The game opens on its start menu. **Play** closes it and the simulation starts.

| Action | Keys | Gamepad |
|---|---|---|
| Walk | W A S D | Left stick |
| Look | Mouse | Right stick |
| Pick up, put down | E | West button (the pad's action for `interact`) |
| Charge, release to throw | Left mouse button | Right trigger (the pad's action for the primary action) |
| Pause | Escape | Start |

Stand by a ball, look at it and press E: the ball is in the thrower's hands, in front of it. Hold
the left mouse button and the charge climbs for one second; let go and the ball leaves along the
look, ten degrees higher than it looks (a level look carries), at 5 m/s for a tap and 18 m/s for
a full charge. Press E again to put it down. While a ball is held the HUD says so under the
charge bar, and a dotted orange arc shows where it will go: the simulation's own maths for the
throw, from the hands to where the ball would land.

The HUD, top left, counts the balls left, the crates on the plinth and the bodies that are down,
with a bar of the latter. The look matters as much as the charge: the first throw of
`playthrough-person.json`, three quarters of a charge with the look 10 degrees up, takes nine
crates off, and the second, a full charge at 6 degrees, the last two.

What a person sees of the rules:

- The start menu: the goal in four lines and the controls, in the language of the settings.
- "Three balls: knock every crate off the plinth." at the start, "Two balls left." and "One ball
  left." as they are used, each for a few seconds.
- Won: "Every crate is off the plinth!", then the won menu with how many bodies came down and
  **Play again** (the world is rebuilt and the start menu opens) and **Quit**.
- Lost: "Out of balls, and crates are still standing.", then the lost menu with how many crates
  are left on the plinth.
- Sounds: a whoosh on a throw, a thud whenever a body comes down, a chime when the game is won
  and a low tone when it is lost. The volumes are in the mixer of the pause menu.

The camera is the world's (`camera.set {"mode": "third_person", "fov_deg": 70}`): behind the
thrower and a little above it, turning with it.

## Build

```sh
gamecraft-cli run --new '{"name": "Tumble", "seed": 3}' \
    --script examples/tumble/build.json --out examples/tumble/world.gamecraft
bash examples/tumble/tools/make_project.sh     # the same world as the project worlds/yard/
```

## Play in the CLI

```sh
# The agent's playthrough wins: the objective "clear" is "done".
gamecraft-cli play examples/tumble/world.gamecraft \
    --script examples/tumble/playthrough.json --seconds 30
# A person's playthrough wins the same way, with `sim.input` only.
gamecraft-cli play examples/tumble/world.gamecraft \
    --script examples/tumble/playthrough-person.json --seconds 30
# Three soft lobs that land at the foot of the plinth lose: "clear" is "failed".
gamecraft-cli play examples/tumble/world.gamecraft --script lobs.json --seconds 30
```

The project folder plays the same (`gamecraft-cli play examples/tumble --script
examples/tumble/playthrough-person.json --seconds 30`), to the same hash. The hash is the same on
every run, every machine and in the browser (the tests and the wasm check pin both playthroughs).
It is taken over the world's text too, so any change to the world, even a comment in a script,
moves it.

`lobs.json` loses:

```json
[
  ["sim.step", {"ticks": 60}],
  ["body.impulse", {"entity": "Ball 1", "impulse_ns": [0, 60, -20]}],
  ["sim.step", {"ticks": 300}],
  ["body.impulse", {"entity": "Ball 2", "impulse_ns": [0, 60, -20]}],
  ["sim.step", {"ticks": 300}],
  ["body.impulse", {"entity": "Ball 3", "impulse_ns": [0, 60, -20]}]
]
```

A ball counts as used once it has left its spot and is in nobody's hands, so a throw must move
it.

The second throw of `playthrough-person.json`, as the window plays it:

```json
[
  ["sim.input", {"entity": "Thrower", "face": [0.0, 6.0]}],
  ["sim.step", {"ticks": 6}],
  ["sim.input", {"entity": "Thrower", "interact": true}],
  ["sim.step", {"ticks": 1}],
  ["sim.input", {"entity": "Thrower", "interact": false}],
  ["sim.step", {"ticks": 1}],
  ["sim.input", {"entity": "Thrower", "face": [0.6, 0.2], "pitch_deg": 6.0, "fire": true}],
  ["sim.step", {"ticks": 60}],
  ["sim.input", {"entity": "Thrower", "fire": false}],
  ["sim.step", {"ticks": 300}]
]
```

`face` turns the thrower towards a point, `pitch_deg` raises its look, `interact` takes the
nearest ball it reaches and faces, and the primary action (`fire`) held for 60 ticks is a full
charge. `tools/person.py` found the two throws with a beam search over the game itself:

```sh
cargo build -p gamecraft-cli
python3 examples/tumble/tools/person.py try -0.6,10,45:0.6,6,60   # plays them, prints the judge's counts
python3 examples/tumble/tools/person.py write -0.6,10,45:0.6,6,60 # writes playthrough-person.json
```

Each throw is `aim_x,pitch_deg,ticks`: look at the point `[aim_x, 0.2]`, `pitch_deg` up, the
action held for `ticks`.

## What an agent does

Start `gamecraft-cli serve --file examples/tumble/world.gamecraft` (or `gamecraft-cli mcp`), send
`sim.start`, and throw with a command. For the pack with its HUD, start `gamecraft-cli serve` in
the repository's root and send `project.open {"path": "examples/tumble"}` first.

As the thrower does: aim it with `sim.input`, then take the ball and throw it with a charge from
0 (a tap, 5 m/s) to 1 (18 m/s):

```json
{"command": "sim.input", "params": {"entity": "Thrower", "face": [-0.6, 0.2], "pitch_deg": 10}}
{"command": "body.pick_up", "params": {"entity": "Ball 1", "by": "Thrower"}}
{"command": "body.throw", "params": {"entity": "Ball 1", "charge": 0.75}}
```

`body.pick_up` answers `{by, body, held}` and refuses a body that is too heavy for the thrower
with the mass and the limit, or one out of its reach; `body.put_down {"entity": "Ball 1"}`
puts it back where it is; `body.throw` answers `{who, body, from, velocity_mps, speed_mps}` and
throws along the thrower's look, ten degrees up over it. While a character holds a body,
`sim.state` lists it under the character as `held` and the events `picked_up`, `put_down` and
`thrown` reach the triggers; `held("Thrower")` and `id("Ball 1")` compare them in a condition
(`docs/control-protocol.md`).

Or give a ball an impulse directly, in newton-seconds; a ball weighs 10 kg, so this gives it
7.9 m/s up and 15 m/s north:

```json
{"command": "body.impulse", "params": {"entity": "Ball 1", "impulse_ns": [0, 79, -150]}}
```

Then step (`sim.step {"seconds": 5}`), read `sim.state` for the bodies and the objective, and
`hud.state {"profile": "tumble"}` for what the HUD shows, the arc's points included. The balls lie
5.5 m south of the stack; a flat throw hits the plinth's wall and a high one the second row. The
three throws of the agent's playthrough are a starting point: the first takes the left of the
stack, the second the middle, and the third the one crate still standing on the right.

A game master may make it easier or harder while it runs: `entity.set {"id": "Crate 7", "at":
[0, -3]}` takes a crate off the plinth, `entity.add` with a `body` component puts another ball on
the spot (the judge counts the three it knows), and `body.impulse {"entity": "Beam", "impulse_ns":
[0, 0, -90]}` swings the beam into the stack, which takes the top row down. The beam is the
player's own fifth weapon: it hangs on its rope, and an impulse on it is a throw too.
`var.set {"name": "balls_left", "value": 5}` only changes the number on the HUD (the judge counts
the balls by where they lie).

## The rules, as data

The script `judge` runs every sixth tick. It counts a crate as on the plinth while its base is
above 1.75 m (the top is at 2.0 m), a plank or the beam as down once its base is below the top,
and a ball as used once it is more than 0.3 m from its rest spot and not in the thrower's hands.
It keeps four variables: `crates_on`, `off` (every body that is down), `balls_used` and
`balls_left`. A fifth, `phase`, says where the game is: 0 on the start menu, 1 playing, 2 lost,
3 won.

The triggers act on them:

- `welcome`, at the start: "Three balls: knock every crate off the plinth."
- `thrown-two` and `thrown-one`, when the first and the second ball have been used: "Two balls
  left." and "One ball left."
- `throw-sound`, whenever the player throws (the event `thrown`, `who` the tag `player`): the
  sound `tumble.throw` at the thrower.
- `off-sound`, whenever `off` changes: the sound `tumble.crate` at the plinth.
- `won`, when `crates_on` reaches 0 while the objective `clear` is open: the objective is done,
  "Every crate is off the plinth!", `phase` 3 (the won menu opens) and the sound `tumble.won`.
- `last-ball`, when the third ball has been used: starts the timer `settle` (5 s).
- `lost`, when `settle` ends while `clear` is still open: the objective is failed, "Out of balls,
  and crates are still standing.", `phase` 2 (the lost menu opens) and the sound `tumble.lost`.

A trigger cannot run a command that plays (`body.throw` here), so nothing is thrown for the
player: the sounds are played on the events.

The menus open by `phase`: the start menu while it is 0, the lost menu at 2, the won menu at 3;
each pauses the game, and **Play** there sets `phase` to 1. The HUD profile binds the variables
with `var.balls_left`, `var.crates_on` and `var.off`, what the thrower holds with `held.body`, the
charge with `throw.charge` and the arc with `throw.arc` (`docs/design/hud.md`, *Bindings*).

## The numbers

Yard: flat terrain 64 m at 1 m cells, seed 3; walls 4.6 m high round a square from x -10 to 10 and
z -8 to 16, so a bounced ball stays in and the camera behind the thrower stays inside. Plinth:
2.2 x 2.0 x 1.2 m, its top at 2.0 m. Stack on the plinth's south edge: crates 0.5 m and 5 kg in
rows of 4, 4 and 3, planks 2.0 x 0.1 x 0.6 m and 3 kg between the rows, 2 mm apart. Beam: 1.2 x
0.2 x 0.2 m and 6 kg, hanging with its top 1.1 m under the crossbar (4.2 m up, 1.3 m south of the
stack). Balls: 0.4 m across and 10 kg, at x -0.6, 0 and 0.6, z 6. Thrower: at [0, 7.2], so every
ball is within its reach; it takes bodies up to 20 kg and throws at 5 to 18 m/s over a second of
charge, 10 degrees up over its look (the `throw` block's defaults). Everything has friction 0.6;
the crates and planks bounce little (restitution 0.1), the balls a little more (0.3).
