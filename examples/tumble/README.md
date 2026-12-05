# Tumble

A walled yard with a stone plinth in the middle. On the plinth stands a stack: eleven crates in
three rows (4, 4 and 3) with a plank as a shelf between the rows, and a red beam hangs on a rope
from a gantry in front of it. South of the plinth is a throwing spot with three heavy balls.
Knock every crate off the plinth with those three balls. The level is won when no crate is left
on the plinth, and lost when the last ball has been thrown, five seconds have passed and a crate
still stands.

A physics puzzle: the crates, the planks, the beam and the balls are rigid bodies, the rope is a
joint, and the game's rules are a script and triggers over the simulation. Everything here was
made with engine commands only, nothing else.

| File | What it is |
|---|---|
| `build.json` | The `gamecraft-cli run` script that builds the whole world from nothing: terrain, environment, the camera, the plinth, the gantry, the stack, the beam and its rope (a `distance` joint), the walls, the throwing spot and the balls, and the rules: four variables, the objective, the `judge` script and the triggers |
| `world.gamecraft` | The result of that script (a test checks that building it again gives the same world) |
| `playthrough.json` | A `gamecraft-cli play` script: three `body.impulse` throws, five seconds apart, that bring all eleven crates down. It wins at 11 s |
| `pack.json`, `hud/tumble.json`, `worlds/yard/` | The same world as a pack (`docs/design/projects.md`) with one HUD profile of its own: the balls left, the crates left on the plinth and the bodies that are down, each a `var.<name>` binding to a variable the `judge` script keeps |

## Build

```sh
gamecraft-cli run --new '{"name": "Tumble", "seed": 3}' \
    --script examples/tumble/build.json --out examples/tumble/world.gamecraft
```

## Play in the CLI

```sh
# The scripted player wins: the objective "clear" is "done" and the state line ends with the hash.
gamecraft-cli play examples/tumble/world.gamecraft \
    --script examples/tumble/playthrough.json --seconds 30
# Three soft lobs that land at the foot of the plinth lose: "clear" is "failed".
gamecraft-cli play examples/tumble/world.gamecraft --script lobs.json --seconds 30
```

The project folder plays the same (`gamecraft-cli play examples/tumble --script
examples/tumble/playthrough.json --seconds 30`), to the same hash. The hash is the same on every
run, every machine and in the browser (the tests and the wasm check pin it).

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

is `lobs.json`: a ball counts as thrown once it has left its spot, so a throw must move it.

## Play in the window

```sh
gamecraft examples/tumble
```

The window follows the thrower (the character tagged `player`); the world's camera, fixed high
in the south-east corner over the yard, is what `view.render` draws. The HUD profile `tumble`
is the pack's default: `Balls left`, `Crates on the plinth`, `Bodies off` and a bar of the bodies
that are down.

## What an agent does

Start `gamecraft-cli serve --file examples/tumble/world.gamecraft` (or `gamecraft-cli mcp`), send
`sim.start`, and throw with a command. For the pack with its HUD, start `gamecraft-cli serve` in
the repository's root and send `project.open {"path": "examples/tumble"}` first. An impulse is in
newton-seconds; a ball weighs 10 kg, so this gives it 7.9 m/s up and 15 m/s north:

```json
{"command": "body.impulse", "params": {"entity": "Ball 1", "impulse_ns": [0, 79, -150]}}
```

Then step (`sim.step {"seconds": 5}`), read `sim.state` for the bodies and the objective, and
`hud.state {"profile": "tumble"}` for what the HUD shows. The balls lie 5.5 m south of the stack;
a flat throw hits the plinth's wall and a high one the second row. The three throws of the
playthrough are a starting point: the first takes the left of the stack, the second the
middle, and the third the one crate still standing on the right.

A game master may make it easier or harder while it runs: `entity.set {"id": "Crate 7", "at":
[0, -3]}` takes a crate off the plinth, `entity.add` with a `body` component puts another ball on
the spot (the judge counts the three it knows), and `body.impulse {"entity": "Beam", "impulse_ns":
[0, 0, -90]}` swings the beam into the stack, which takes the top row down. The beam is the
player's own fifth weapon: it hangs on its rope, and an impulse on it is a throw too.
`var.set {"name": "balls_left", "value": 5}` only changes the number on the HUD (the judge counts
the balls by where they lie).

## The rules, as data

The script `judge` runs every sixth tick. It counts a crate as on the plinth while its base is
within half a crate of the top (2.0 m) or above it, a plank or the beam as down once its base is
below the top, and a ball as thrown once it is more than 0.3 m from its rest spot. It keeps four
variables: `crates_on`, `off` (every body that is down), `balls_used` and `balls_left`.

The triggers act on them:

- `welcome`, at the start: "Three balls: knock every crate off the plinth."
- `thrown-two` and `thrown-one`, when the first and the second ball have left their spots: "Two
  balls left." and "One ball left."
- `won`, when `crates_on` reaches 0 while the objective `clear` is open: the objective is done,
  and "Every crate is off: {var:off} bodies down."
- `last-ball`, when the third ball has left its spot: starts the timer `settle` (5 s).
- `lost`, when `settle` ends while `clear` is still open: the objective is failed, and "Out of
  balls. Crates left on the plinth: {var:crates_on}."

The HUD profile binds the variables with `var.balls_left`, `var.crates_on` and `var.off`
(`docs/design/hud.md`, *Bindings*).

## The numbers

Yard: flat terrain 64 m at 1 m cells, seed 3; walls 4.6 m high round a square from x -10 to 10 and
z -8 to 12, so a bounced ball stays in. Plinth: 2.2 x 2.0 x 1.2 m, its top at 2.0 m. Stack on the
plinth's south edge: crates 0.5 m and 5 kg in rows of 4, 4 and 3, planks 2.0 x 0.1 x 0.6 m and
3 kg between the rows, 2 mm apart. Beam: 1.2 x 0.2 x 0.2 m and 6 kg, hanging with its top 1.1 m
under the crossbar (4.2 m up, 1.3 m south of the stack). Balls: 0.4 m across and 10 kg, at
x -0.6, 0 and 0.6, z 6. Everything has friction 0.6; the crates and planks bounce little
(restitution 0.1), the balls a little more (0.3).
