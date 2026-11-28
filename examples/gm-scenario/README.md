# A directed scenario

Milestone M2 of `docs/roadmap.md` is done when *an agent runs a scenario for a walking player:
it places and moves a dozen characters, opens and closes objectives as the player reaches them,
changes the weather, and the saved journal replays to the same hash*. This is that scenario.
The world is a flat field, 256 m across, in daylight, with one character: you are the player
(tagged `player`), standing at `[0, 60]`. Everything else happens while the game runs.

Everything here was made with engine commands only, nothing else.

| File | What it is |
|---|---|
| `build.json` | The `gamecraft-cli run` script that builds the world: flat terrain, daylight, the player |
| `world.gamecraft` | The result of that script (a test checks that building it again gives the same world) |
| `direct.json` | The whole game as one command script: the game master's commands and the scripted player's inputs, in order. It places twelve characters from one prefab (`walker`) and moves them in two squads, a wedge and a column; opens an objective and closes it when the player reaches its zone, which opens the next one and starts a timer; turns the weather; speaks to the player; takes a character over and releases it. A test plays it (`apps/gamecraft-cli/tests/m2_done.rs`) |
| `directed.journal.json` | The journal of that run. `gamecraft-cli replay examples/gm-scenario/directed.journal.json --check` |

## What happens

- 0 s: the game master adds a timer `bell` (40 s), the objective "Cross the gate", a zone
  `Gate` at `[0, 30]` and its trigger, a zone `Square` at `[0, -30]` and two triggers: one
  closes the next objective and stops the bell when the player reaches the square, one fails
  it when the bell rings first. It places two squads of six and orders them: the west squad
  (`squad-a`) into a wedge facing north at `[-10, 20]`, the east squad (`squad-b`) into a
  column headed north at `[15, -25]`. The player starts walking north.
- 10 s: mist and rain come down, the afternoon ends (`environment.set`).
- 12 s: the game master takes the wedge's apex over for two seconds (it faces the player),
  then releases it.
- About 16 s: the player enters the gate: the trigger closes "Cross the gate", opens "Reach
  the square before the bell rings", starts the bell and sends a message.
- About 52 s: the player enters the square: the trigger closes the objective as done and stops
  the bell.
- 55 s: the end. Both objectives are `done`, the bell is `idle`, the squads stand in their
  formations.

## Build

```sh
gamecraft-cli run --new '{"name": "Field", "seed": 7}' \
    --script examples/gm-scenario/build.json --out examples/gm-scenario/world.gamecraft
```

## Play in the CLI

```sh
# The whole directed game, and its journal.
gamecraft-cli play examples/gm-scenario/world.gamecraft \
    --script examples/gm-scenario/direct.json --seconds 0 --journal /tmp/directed.journal.json
# The journal replays to the same state hash.
gamecraft-cli replay /tmp/directed.journal.json --check
gamecraft-cli replay examples/gm-scenario/directed.journal.json --check
```

To direct it yourself, start a server on the world (`gamecraft-cli serve --file
examples/gm-scenario/world.gamecraft`), send `sim.start`, and type the game master's commands of
`direct.json` one by one, stepping a few seconds between them: `docs/guide/game-master.md`.
