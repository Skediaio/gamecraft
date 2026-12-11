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
| `build.json` | The `gamecraft-cli run` script that builds the world from nothing: a flat heath of 64 m, a dusk sky, the warden's stone, the handing stone, the hearth (a zone and a light that is off), two cairns, the two keepers (characters with a `throw` block, tagged `player`), and the rules: five variables, the objective, two timers, the `picked` script and seven triggers |
| `world.gamecraft` | The result of that script (a test checks that building it again gives the same world) |
| `plans/warden.json`, `plans/first-keeper.json`, `plans/second-keeper.json` | A seat's plan each: what an agent playing over the network does (`gamecraft_net::plan`), carried out against what its own client shows. The warden sets the ember down by the cairns; the first keeper takes it, carries it to the handing stone, puts it down and watches; the second waits by the handing stone, takes it on and carries it into the hearth |
| `project/` | The same world as a pack (`docs/design/projects.md`, `worlds/commons/`) with a HUD profile, two languages and three menus |
| `tools/make_project.sh` | Writes `world.gamecraft` and `project/worlds/` from `build.json` |

## The rules

- **The ember** is a small rigid body of 2 kg with a light, tagged `ember`. The warden places it
  with `entity.add` and says so with `var.set {"name": "placed", "value": 1}`, which starts the
  two-minute clock (the `round` timer) and tells the keepers. A warden who places nothing within
  fifteen seconds of Play is stood in for: the `warden` trigger sets the ember down by the
  warden's stone. The fifteen seconds count from Play (the `played` trigger starts the timer
  when `phase` becomes 1), not from the simulation's start, so a server can wait for its
  players: a server plays its world from its boot, and a round whose clock ran while the pages
  were still opening was lost before they were seated (2026-12-11).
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

## In two pages and a window

The same round with two browser pages and a native window (`docs/design/networking.md`, *As
built: the example in two pages and a window*). The window hosts the game and watches: it serves
the world and keeps no character, so the pages play both keepers. An agent at its control
channel is the warden.

```sh
# the warden's window: hosts, watches, and takes the warden's commands on --control
gamecraft examples/hearthward/project --control /tmp/hearthward.sock
#   engine.execute {"command": "net.host", "params": {"port": 7000, "play": false}}
#   then Play and the warden's commands: var.set {"name": "phase", "value": 1}, entity.add ...
# two pages from an exported web bundle, served by any static server with plans/ beside it,
# each following a keeper's plan against what it is shown
#   index.html?quality=low&net=ws://127.0.0.1:7000/&plan=plans/first-keeper.json
#   index.html?quality=low&net=ws://127.0.0.1:7000/&plan=plans/second-keeper.json
# natively, the same with a window that joins
gamecraft examples/hearthward/project --net ws://127.0.0.1:7000/ \
    --plan examples/hearthward/plans/first-keeper.json
```

A page's plan decides each tick of its prediction from where the prediction has its character,
so it walks to its mark in the prediction's time however slow the frames are. A frame takes at
most the lead (a hundred ticks, 1.7 s) to steer every tick: a page slower than that leaves the
ticks beyond it to the server's last input. `window.__gcNet.plan` says where a page's plan
stands. A page joins once its frames run steady (on a software adapter, after its shader
compilation), and when the server lets its seat go for not hearing from it (one frame longer
than ten seconds) it is told why and returns to its seat with its token, three times in a row
at most. The browser smoke test is `apps/gamecraft/browser-smoke/hearthward-smoke.mjs`.

## In the window

Alone, the window plays the world with one keeper and the warden's stand-in
(`gamecraft examples/hearthward/project`): the `warden` trigger sets the ember down fifteen
seconds after Play, and the keeper cannot win alone (the hearth takes the ember only from the
second pair of hands). With `net.host` the window serves the world to pages and other windows
(*In two pages and a window*); with `net.join` (`--net`) it plays in another's. The start menu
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
- `apps/gamecraft/tests/hearthward_pages.rs`: the round in the window's own code, as a native
  window and two pages run it: a window that serves and watches (`net.host {play: false}`), the
  warden at its control channel and two joined windows that follow the keepers' plans
  (`Game::follow_plan`), at sixty frames a second and at one frame a second (a software
  renderer's); the oracles are counted.
- `apps/gamecraft/browser-smoke/hearthward-smoke.mjs`: two real pages (the exported bundle's
  own, with `?net=` and `?plan=`) in headless Chromium on a software adapter, each in its own
  browser, against `gamecraft-cli serve --net`; the warden on the server's standard input. It
  exits 2, not judged, when the machine framed too slowly for a page to steer.
- `apps/gamecraft-cli/tests/hearthward.rs`: the world is what `build.json` builds.
