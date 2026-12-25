# Ridgeback Run

A short off-road time trial and an example game for GameCraft, and its first one on wheels: a
car, the Ridgeback, drives one lap of a 1.2 km dirt course across a generated ridge, through
eight gates in order, before the four minutes are over. The course leaves the pit straight,
drops into a hollow of mud, fords a stream, climbs the ridge and jumps a dip in the road, and
comes back through a wood. Dry, a lap takes about a minute and a half. In the rain the same
lap is slower: the ground is wet, the tyres find less of it, and the water that soaks the
mud of the hollow lets the wheels in deeper (the gravel road is firm, and it drains). The
name, the car, the course and the rules are this game's own: nothing is taken from an
existing game.

The car is the engine's vehicle dynamics as they are (`docs/design/vehicle-dynamics.md`): one
rigid body of 1350 kg on four wheels of the engine's tyre, spring and damper model, an
engine with a torque curve, an automatic gearbox of five gears, a locked transfer box and a
lockable rear differential. Its brakes put 0.86 of their torque on the front and its tyres
hold 150 kPa, a gravel pressure (`tools/car.py`): braked in a corner on gravel, the car runs
wide instead of spinning. The ground is the engine's surfaces: grass, gravel and mud, and
all of them hold less in the rain. The engine has no code for this game:
the course is terrain built by commands, the rules are five pack scripts and one trigger, and
the HUD, the menus and the words are data.

## Rules

- **The course** is a loop of 1.2 km from the pit straight, 7 m wide, built as a spline of
  waypoints that `tools/course.py` smooths and samples every 3 m; the ground follows it (cut
  and fill), and a layer of gravel is painted over it. The whole world is grass, so leaving
  the road costs grip: grass holds 0.45 of the tyre's friction
  where gravel holds 0.6. The mud of the hollow holds as well as gravel, but it is soft
  ground: the wheels sink into it.
- **Eight gates**, flagpoles and a banner across the road, are taken in order. The HUD names
  the next one; a gate passed out of order, or not passed at all, costs **10 seconds** and
  the count moves on.
- **The clock** starts with the race and stops at the last gate. The limit is **4:00**: over
  it, the race is lost.
- **Rolled:** on its side or its roof for ten seconds, the car has lost the race.
- **Reset:** R puts the car back on the road, at the last gate it took, standing still and
  on its wheels (it gets a car that lies on its side or its roof back on the road too), and
  costs **10 seconds** of penalty. A reset takes nothing else away: the lap goes on. The car
  is left in gear at the idle, where the engine's drivetrain gives neither creep nor drag: on
  a slope it rolls gently down the road until the driver drives.
- **Weather:** *Drive* starts on a dry course, *Drive in the rain* in the rain. The best time
  is kept per weather (`records.json`, beside the saves): the HUD shows the best of the
  weather the player drives in.

A first lap takes two to four minutes. The planned laps take 94.0 s dry and 122.7 s in the
rain.

## Controls

| Key | Action |
|---|---|
| W, Up arrow, gamepad left stick up | Throttle |
| S, Down arrow, gamepad left stick down | Reverse |
| A / D, Left / Right arrow, gamepad left stick | Steer |
| Space, gamepad south button | Brake |
| H, Left Shift, gamepad right shoulder | Handbrake |
| G | Lock or unlock the rear differential |
| R, gamepad west button | Back on the road (10 s) |
| Escape | Pause menu |

They are data, `project/controls.json`: the engine's driving actions with the pack's keys
over the engine's, the gears unbound (the gearbox is automatic) and nothing of a walker's or
a shooter's. The mouse does not turn the camera: the camera behind the car turns with the car
and takes no look (`docs/design/camera.md`, *Look*). The start screen shows the keys and the
pause menu's settings rebind them.

## Screens

The start screen (`project/menus/start.json`) shows the rules and the keys and opens while
`phase` is 0; *Drive* sends `var.set {name: "phase", value: 1}`, *Drive in the rain* sets
`wet` to 1 first. Escape opens the pause menu (`project/menus/pause.json`), which makes the
game wait. The won screen (`project/menus/won.json`) opens at `phase` 3 with the time and the
penalties. Two game-over screens open at `phase` 4, by `lost_reason`:
`project/menus/lost-rolled.json` for a rolled car (1) and `project/menus/lost-time.json` for
the clock (2); both offer *Drive again* (`restart`: the simulation starts again from the
document, which puts `phase` back to 0 and the start screen back up, where the weather is chosen). Their words are in
`project/lang/`, English and Flemish Dutch.

The HUD (`project/hud/ridgeback.json`) binds text widgets to the world variables `time_text`,
`gate`, `count`, `best_text` and `rolled_text`, a number to the speed the engine reports for
the seated driver's vehicle (`vehicle.speed_kmh`), the gear (`vehicle.gear`) and a bar to the
engine's speed (`vehicle.engine_rpm`), all shown while `phase` is 1; it shows the game's
notices.

## Pictures

The car is one model, `project/assets/models/ridgeback.glb`: an original design of a small
four-wheel drive coupé with a flat, high deck at the back (its ridge back), 1560 triangles,
written by `tools/make_car.py` from boxes and prisms and recorded as CC0. The driver is a
character without a model and not drawn (`visible: false`): the engine has no pose for a
seated character yet, and the car is what the player sees. The gates are flagpoles (shapes)
with a banner, the trees of the wood are the engine's plants, and everything else is
terrain, water and sky.

## How it is made

- `tools/course.py` holds the course: the waypoints, the gates, the features of the ground
  (the hollow with its mud, the ford, the ridge with the jump, the wood) and the rules' numbers.
- `tools/generate.py` writes `build.json`, the script that builds the world with engine
  commands: the terrain (seed 12, a relief of 34 m), the layers of grass, the road and the
  mud and the paint over the line, the water of the stream, the gates, the resets, the trees,
  the car and its driver, the camera behind the car, the variables, the objective, the timer,
  the trigger and the five scripts. It also writes the project's pack files: `pack.json`,
  `controls.json`, the HUD, the menus and the two languages.
- **The trigger** (`docs/design/scenarios.md`): the `reset` action, a press, runs the `reset`
  script.
- **Scripts** (Rhai): `race` starts the race with `phase` 1, seats the driver and starts the
  clock; `clock` writes `time_text` and counts the race's time; `gates` takes the eight gates
  in order and counts a missed one as a penalty; `reset` puts the car back on the road with
  `body.teleport {still: true}`, facing the course and level with the road there (the world
  keeps the heading, the pitch and the roll of every reset spot: `tools/slopes.py` measured
  the road under the car's wheels when the world was built), and counts the penalty;
  `weather` makes the `wet` start a rainy one. A script shares nothing with another but the
  world's variables, so each holds its own data as constants.
- **Surfaces are commands** (`docs/design/vehicle-dynamics.md`, *Step 4*; the rows of
  `material.set`, `surface.set` and `terrain.paint` in `docs/control-protocol.md`): a terrain
  layer says what it is made of, `material.set` names the three surfaces of the course,
  `terrain.paint` lays them over the line, and the ground queries and the wheels read them.
- **Records** (`docs/design/records.md`): `best_dry_s` and `best_wet_s` with `keep: "min"`.

## Build, play, test

```sh
python3 examples/ridgeback-run/tools/make_car.py            # the car and its record
python3 examples/ridgeback-run/tools/generate.py            # build.json and the pack files
bash examples/ridgeback-run/tools/make_project.sh           # world.gamecraft, the project's world
python3 examples/ridgeback-run/tools/drive.py --out examples/ridgeback-run/playthrough.json
cargo run -p gamecraft -- examples/ridgeback-run/project   # the window, with the pack
```

`make_project.sh` builds `world.gamecraft` from `build.json`
(`run --new '{"name": "Ridgeback Run", "seed": 12}'`) and writes `project/worlds/course`
from it with `project new`; the rest of `project/` is written by the generators. A reset
stands the car level with the road, and that slope is the engine's to measure: after a first
build `tools/slopes.py` asks `query.ground` under the car's wheels at every reset spot and
writes `slopes.json`; `tools/generate.py` reads it into `build.json`, and the script builds
the world again when a measurement changed (so the committed `build.json` alone rebuilds the
committed world). Run cargo on a build server.

`playthrough.json` is driven with the real engine in the loop: `tools/drive.py` opens the
world over `gamecraft-cli serve`, reads the car's state and the road's samples, and sends
`sim.input` and `sim.step` line by line: a pure-pursuit driver on a bicycle model that
brakes for the corners from the curvature of the road ahead, holds the throttle back when a
wheel slips, and reverses when it faces the wrong way. It wins in 94.0 s; `--wet` starts in
the rain and wins in 122.7 s (`playthrough-wet.json`). In the rain it also brakes for the
jump before gate 5 as for a corner, from its take-off at 6 m/s to its landing
(`--wet-zones`): at the pace of the dry lap the driver's car leaves the road in the dip
after gate 4. The rain's water runs over the ground, stands in its hollows and soaks what is
soft (the engine's runoff, `docs/design/run-water.md`): a wheel on the soaked mud of the
hollow stands on ground half as strong, and sinks 2 to 4 cm into it; the gravel road is
firm and loses nothing. The rain lap was recorded again on 2026-12-21: in the morning with
the driver slowing for the hollow too (125.8 s; 116.6 s before run-water, when nothing
softened), and in the afternoon with the hollow taken at its corners' speed, which the
driver manages with the engine in the loop (122.7 s). `tools/plays.py` writes the scripts
that lose and the ones that test the rules: `lose-rolled.json` rolls the car and leaves it
there (lost at 13 s), `lose-clock.json` never touches the throttle (lost at 242 s),
`miss-gate.json` drives past a gate's radius and `reset.json` presses R. `tools/trace.py`
replays a fixed script and prints the car after every step, to see why it rolls, sticks or
lands wrong. `tools/check.py` replays them and prints the hashes the tests pin
(`tools/pin.py` writes them into the tests when they changed on purpose); `tools/shots.py`
renders stills of a game over the checkout's project, and `tools/export_stills.sh` exports
the game as an AppImage and renders them from that bundle (`tools/shots.sh`), which is what
the roadmap asks of an example: stills of actual play from the exported game, looked at.
`tools/ground.py` draws the generated terrain to design the course on, and
`tools/check_model.py` what the engine reads of the car's model.

`apps/gamecraft-cli/tests/prototypes.rs` rebuilds the world from `build.json` (it must equal
the committed file), plays the four scripts through the built binary, each with a pinned
state hash (the win with a second run that repeats it, and the win in the rain with a hash
of its own), and checks the rules over the control protocol: a missed gate is a penalty, R
is a penalty and the car back on the road, the best times are kept per weather.
`projects.rs` checks that the project is the committed world and plays the same race (its
hash is its own: a project's file names the camera's target, `Car`, where the world file
gives its id, and the camera is document text); `ridgeback_pictures.rs` draws the start
screen, the race in play, the end screens and the pause menu over the control protocol; the
`ridgeback-run-playthrough` and `ridgeback-run-roofed` scenarios of `gamecraft-wasmcheck`
play the win and the loss natively and as wasm (the same hashes). `examples/exports.json`
lists the game for `cargo xtask export`.

When a hash changes, the change must be meant (the simulation, the rules or the course
changed): update the pins in `prototypes.rs`, `projects.rs` and
`crates/gamecraft-wasmcheck/tests/scenarios.rs` with `tools/check.py`, and say so in the
commit.
