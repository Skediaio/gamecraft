# Hearthward

A networked game for two keepers and a warden. Dusk on a heath: the warden (a game master,
a person or an agent) sets a glowing ember down somewhere on the heath, and the two keepers must
bring it to the hearth on the east side before it goes cold, two minutes after it was set down.
The hearth takes the ember only from the second pair of hands: one keeper takes it, carries it
to the flat handing stone in the middle and puts it down (or throws it), and the other takes it
on and carries it into the hearth. The round is won when a keeper who was handed the ember walks
into the hearth with it in their hands, and lost when the two minutes run out first.

It is the networked example of the roadmap (*Versatile engine*, the fifth example; it tests M9):
the server runs the world and its rules, each keeper's client shows it and predicts its own
character, and the warden's commands act on the running world (AGENTS.md rule 6). Everything
here was made with engine commands only.

| File | What it is |
|---|---|
| `build.json` | The `gamecraft-cli run` script that builds the world from nothing: a flat heath of 64 m, a dusk sky, the warden's stone, the handing stone, the hearth (a zone and a light that is off), two cairns, the two keepers (characters with a `throw` block, tagged `player`), and the rules: five variables, the objective, two timers, the `picked` script and six triggers |
| `world.gamecraft` | The result of that script (a test checks that building it again gives the same world) |
| `plans/warden.json`, `plans/first-keeper.json`, `plans/second-keeper.json` | A seat's plan each: what an agent playing over the network does (`gamecraft_net::plan`), carried out against what its own client shows. The warden sets the ember down by the cairns; the first keeper takes it, carries it to the handing stone, puts it down and watches; the second waits by the handing stone, takes it on and carries it into the hearth |
| `project/` | The same world as a pack (`docs/design/projects.md`, `worlds/commons/`) with a HUD profile, two languages and three menus |
| `tools/make_project.sh` | Writes `world.gamecraft` and `project/worlds/` from `build.json` |

## The rules

- **The ember** is a small rigid body of 2 kg with a light, tagged `ember`. The warden places it
  with `entity.add` and says so with `var.set {"name": "placed", "value": 1}`, which starts the
  two-minute clock (the `round` timer) and tells the keepers. A warden who places nothing within
  fifteen seconds of the start is stood in for: the `warden` trigger sets the ember down by the
  warden's stone.
- **Taking it.** A keeper takes the ember with `body.pick_up {"entity": "Ember", "by": <their
  character>}`, or by looking at it and pressing E. The `picked` script remembers who holds it
  (`carrier`) and who held it last (`last_carrier`): a keeper who takes it from someone else's
  last hold counts a hand-off (`passes`). Putting it down (`body.put_down`, E) or throwing it
  leaves `carrier` empty.
- **The hearth** is a zone of 2 m around its stones. A keeper who walks in carrying the ember
  after at least one hand-off wins the round (`hearth` done, `phase` 3, the hearth's light comes
  on); one who walks in with an ember that was never handed on is told to hand it on.
- **Lost** when the `round` timer runs out with the objective still open (`phase` 2).
- **Rights.** A keeper is a player: it may take bodies with its own character only, and put
  down or throw only what its own character holds. A command for the other keeper's character,
  or for the ember in the other's hands, is refused by the server with a sentence that names the
  command and the seat. The warden is a game master: it may place, move and remove anything,
  and tell the keepers what it likes (`message.show`).

## Play it over the network

```sh
gamecraft-cli serve --file examples/hearthward/world.gamecraft --net 127.0.0.1:7000
# on another terminal, two keepers: agents following their plans, or `--walk YAW` to stroll
gamecraft-cli join ws://127.0.0.1:7000/ --file examples/hearthward/world.gamecraft \
    --name ana --plan examples/hearthward/plans/first-keeper.json --ticks 4800
gamecraft-cli join ws://127.0.0.1:7000/ --file examples/hearthward/world.gamecraft \
    --name bo --plan examples/hearthward/plans/second-keeper.json --ticks 4800
```

The warden is whoever writes on the server's standard input (the JSON-lines protocol), for
example:

```json
{"id": 1, "method": "engine.execute", "params": {"command": "entity.add", "params": {"name": "Ember", "position": [-8.5, 0, 1], "components": [{"type": "shape", "kind": "box", "size": [0.3, 0.3, 0.3], "color": [0.95, 0.42, 0.12]}, {"type": "body", "mass_kg": 2.0}, {"type": "tags", "tags": ["ember"]}]}}}
{"id": 2, "method": "engine.execute", "params": {"command": "var.set", "params": {"name": "placed", "value": 1}}}
```

Each `join` prints, when its plan is done, its client's `net.state`, the plan's log, the
scenario's variables and objectives as the server sent them, and every entity it shows.

## In the window

The window's own host and join (`net.host`, `net.join`) and the browser's `?net=` link are the
rest of M9's step 5 and are not built yet: until then the window plays the world alone, with
one keeper and the warden's stand-in (`gamecraft examples/hearthward/project`). The start menu
says the rules and the keys; the HUD counts the hand-offs and says when the ember is in your
hands.

| Action | Keys | Gamepad |
|---|---|---|
| Walk | W A S D | Left stick |
| Look | Mouse | Right stick |
| Take, put down | E | West button |
| Charge, release to throw | Left mouse button | Right trigger |
| Pause | Escape | Start |

## Build

```sh
bash examples/hearthward/tools/make_project.sh   # world.gamecraft and project/worlds/
```

## Tests

- `crates/gamecraft-net/tests/hearthward.rs`: the round played in one process over a server and
  three clients on lossy links (latency, jitter, 10 % loss, 5 % duplicates), each seat following
  its plan; the round is won on the server and on every client, every replica a client holds is
  the server's of its tick, the server's journal replays to its hash, and a keeper's commands
  for the other's character or the body the other holds are refused.
- `apps/gamecraft-cli/tests/net_hearthward.rs`: the same round over sockets, with `serve --net`,
  the warden on the server's standard input and two `join --plan` clients.
- `apps/gamecraft-cli/tests/hearthward.rs`: the world is what `build.json` builds.
