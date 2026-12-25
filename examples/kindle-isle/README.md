# Kindle Isle

A walled arena on an island at dusk, the sea round it. Six braziers stand along the west and
the east wall, three each, all dark. In the middle lies a stone, and on it a lantern appears,
one at a time. Two players, Liese in the west and Senne in the east, each with three braziers of
their own side, run to the stone, take the lantern and set it down on one of their braziers: it
lights. The first with three lit braziers wins the round. A round lasts three minutes; whoever
has more lit when the time is up wins it. A carrier who jumps, or whom the other runs into at a
run, drops the lantern. A lantern that ends up in the sea is lost, and another appears. The
result stands ten seconds, then the next round begins; **Rematch** starts it at once and
**Menu** goes back to the start menu with the island as it was.

Until 2026-12-19 the game was called Lanterns (the branch `feat/lanterns`); main already had
`examples/lantern` and `lamplighter-drift`, and a third lantern game confused.

A two-player game on the engine's rollback peer mode (`docs/design/rollback.md`): two windows
or two headless peers, each a seat that plays one character, step the same world to the same
state hash over a relay with delay and loss. The whole game was made with engine commands only:
the island, the braziers, the players, the judge's five scripts, the triggers, the menus, the HUD
and the sounds. The players are the engine's mannequin (`examples/characters/mannequin.glb`)
in the colour of their side, so they stand, walk and run with its clips; the lantern is a
prefab of the engine's primitives, a glass box in an iron frame with a handle; every brazier
is a bowl on a post.

| File | What it is |
|---|---|
| `build.json` | The `gamecraft-cli run` script that builds the whole world from nothing (`tools/make_build.py` writes it): the island, the sea, the walls, the stone, the six braziers (an iron post with a bronze bowl and a hidden flame over it), the `lantern` prefab, the two players (characters with a `throw` block that makes them drop the lantern on a jump or a bump, drawn with their model), twenty variables, the objective `match`, the judge's five scripts, the triggers that light a brazier and play the sounds, and the messages |
| `world.gamecraft` | The result of that script (a test checks that building it again gives the same world) |
| `worlds/island/` | The same world as the project's (`project.new`; `tools/make_project.sh` writes it) |
| `pack.json`, `hud/kindle-isle.json`, `controls.json` | The pack: eight sound events, the HUD profile (the clock and its bar, both scores as three small braziers each that light one a point and small digits, what is held, the charge bar, the aim arc, the notices), and one declared action, `rematch` (Enter, the pad's east button) |
| `menus/start.json`, `menus/result.json` | The start menu, of four screens: the first (the rules, the keys, **Play**, **Host a game**, **Join a game**, **Two seats on this machine**, Settings, Quit), *Two seats on this machine* (how to start a relay), and the **Host** and **Join** screens, where each player types a name and the relay's address in text fields (`field`) and the button passes them to `net.open` and `net.join` through binds (`{"bind": "field.name"}`, `{"bind": "field.address"}`; `design/ui.md`, *A text field*; 2026-12-20, the host's field for the address the same day); and the result, a card centred on the picture in the winner's colour (`tint`), the score as lit braziers (`score`, the pack's own icons), the line of the win or of the draw (`when`), and **Rematch** / **Menu** (`design/ui.md`, *A card, a tint and a score*). The pause menu is the engine's own (Escape) |
| `prefabs/lantern.json` | The lantern as a project keeps a prefab: a file beside the worlds (the world document holds the same prefab). Without it the judge's `prefab.spawn` fails and no lantern appears |
| `assets/characters/liese.glb`, `senne.glb` | The two players: the engine's mannequin (CC0) with its one material split in four, the shirt of each in the colour of their side with a faint glow of it; the mesh, the skin and the clips are the mannequin's byte for byte (`tools/make_players.py` writes them; a licence record beside each) |
| `assets/icons/brazier-dark.png`, `brazier-lit.png` | The HUD's and the result's marks: a bowl on a post, dark or with a flame in a halo (`tools/make_icons.py`, standard library only; CC0) |
| `lang/en.json`, `lang/nl-BE.json` | Every word of the menus, the HUD and the messages, in English and in Flemish Dutch |
| `assets/audio/*.wav` | Eight sounds, made by `tools/make_sounds.py` (CC0; a licence record beside each) |
| `playthrough.json` | A `gamecraft-cli play` script: the round as two agents play it in one session. Senne lights his middle brazier, Liese her three: 3 to 1 at 23 s, the result from then. `tools/make_playthrough.py` writes it |
| `plans/seat0.json`, `plans/seat1.json` | The same inputs as the records of the two peers (Liese's and Senne's), two ticks earlier each: the input delay every peer's own record has. Two peers over a lossy relay end on the hash of the one session |
| `tools/` | `make_build.py`, `make_project.sh`, `make_players.py`, `make_icons.py`, `make_sounds.py`, `make_playthrough.py`, `shots.py` and `bundle_shots.sh` (the stills, from the checkout or from an exported bundle) |

## Play in the window

```sh
gamecraft examples/kindle-isle
```

The game opens on its start menu. **Play** closes it, the simulation starts and the round
begins two seconds later by the world's own clock (a peer session starts the same way, with
nobody pressing Play).

| Action | Keys | Gamepad |
|---|---|---|
| Walk, run | W A S D, Shift | Left stick |
| Look | Mouse | Right stick |
| Take, set down | E | West button (the pad's action for `interact`) |
| Charge, release to throw | Left mouse button | Right trigger (the pad's action for the primary action) |
| Jump | Space | South button |
| Pause | Escape | Start |

Stand a step and a half from the lantern, look at it and press E: it is in your left hand, by
its handle, in front of you, and lights the ground round you; the right hand stays free (the
prefab's `body` says `carry: "one_hand"`). Press E again to set it down; hold the left mouse button
and the charge climbs for 0.6 s, let go and the lantern leaves along the look, 15 degrees up over
it, at 4 m/s for a tap and 12 m/s for a full charge. A lantern only lights a brazier when it
lies still within 0.8 m of the brazier's centre, so set it down from a metre and a fifth away,
facing the brazier, or throw it there. A runner who comes nearer than a metre and a half pushes
the lantern along instead of stopping short of it.

The HUD shows the clock with its bar, and at the top left Liese's three braziers beside her
name in small digits, at the top right Senne's: a dark brazier for a point not yet scored, a
burning one for a lit brazier. Under it, what you hold, the charge bar, and a dotted orange arc
where a throw would go. The braziers themselves are the score a player sees across the arena:
every lit one is a flame over its bowl, a pool of warm light.

- The start menu: the rules in four lines, the keys, and how to play two players. **Host a
game** and **Join a game** open two screens of the same menu, each with a text field for your
name (Liese and Senne by default) and one for the relay's address (`ws://127.0.0.1:7100/` as
shipped, on both screens since 2026-12-20), and **Host the game** / **Join the game** pass
them to `net.open` / `net.join`. Click a field to type in it, Enter leaves it; a name left
empty is refused naming it, and so is a relay that does not answer, naming its address, under
the screen.
- "Take the lanterns to your own braziers. Three lit wins." at the start, "Go!" when the round
  begins, "Liese lights a brazier: 1 to 0." at every brazier, "The lantern went into the sea.
  Another appears." when one is lost.
- The round over: "Liese lights three braziers!" (or "Time is up: ... has more lit."), then
  the result: a compact card in the winner's colour, each player's score as three braziers,
  "Liese wins the round." (or, on a draw, "A draw: neither lights a third brazier."), and
  **Rematch** (the next round at once) and **Menu** (the start menu, the island as it was).
  Left alone, the next round begins after ten seconds.
- Sounds: a take, a put-down, a landing, a whoosh on a throw, a chime when a brazier lights, and
  a fanfare, a low tone or an even one when the round is won, lost or drawn. The volumes are in
  the mixer of the pause menu.

## Two players

The two players are two seats of one session of peers: every seat simulates the whole world,
they exchange input records only, and the hash of every confirmed tick is compared
(`docs/design/rollback.md`). A relay forwards the packets.

**Two seats on one machine.** Open a terminal and start a relay, told the game both windows
open (`--world`: the relay refuses a peer of another world before it seats it):

```sh
gamecraft-cli serve --relay --world examples/kindle-isle --net 127.0.0.1:7100
```

Open the game twice (`gamecraft examples/kindle-isle`). This relay listens on the shipped
address, so leave the field **Address of the relay** as it is on both screens. In the first
window choose **Host a game**, type a name on the Host screen (Liese by default) and press **Host
the game**: it opens the session as seat 0 and plays Liese. In the second choose **Join a game**
(also at the end of **Two seats on this machine**), type a name (Senne by default) and press
**Join the game**: seat 1, Senne. The relay logs each peer by the name typed
(`Peer 0 (`Liese`) is seated`). Once both said hello the relay starts the session; each window
follows its own character, and the round begins by itself. Close the relay with Ctrl-C.

**Over a network.** Either player, or a third machine both reach, runs the relay, told the
game's folder every window opens and listening on every address of its machine:

```sh
gamecraft-cli serve --relay --world examples/kindle-isle --net 0.0.0.0:7100
```

Then **both players type the same address**: that machine's address on the network with the
relay's port, say `ws://192.168.1.20:7100/`, over the default of the field **Address of the
relay**, the host on the Host screen and the joiner on the Join screen. The relay's first line
says it relays `on ws://0.0.0.0:7100/`: that is every address of its machine and not one to
type. Whoever runs it looks the machine's address up (`ip a` on Linux) and gives it to the other
player. Bound to that one address instead (`--net 192.168.1.20:7100`), the relay prints the
address to type as it is. The default `ws://127.0.0.1:7100/` is only for a window on the relay's
own machine, and with a relay that listens on every address: `127.0.0.1` is the machine the
window runs on, so the other player, on another machine, types the relay machine's address.

**Headless**, with the records of the agents' round:

```sh
gamecraft-cli serve --relay --world examples/kindle-isle/world.gamecraft --net 127.0.0.1:7100 &
gamecraft-cli join ws://127.0.0.1:7100/ --file examples/kindle-isle/world.gamecraft \
    --peers 2 --seat 0 --name Liese --ticks 1440 --settle 60 --script examples/kindle-isle/plans/seat0.json &
gamecraft-cli join ws://127.0.0.1:7100/ --file examples/kindle-isle/world.gamecraft \
    --peers 2 --seat 1 --name Senne --ticks 1440 --settle 60 --script examples/kindle-isle/plans/seat1.json
```

Each prints its end: `hash`, and `net` with the rollbacks, the hashes that matched and no
desync. The hash is the one a single session of the same inputs ends on (below).

## Build

```sh
python3 examples/kindle-isle/tools/make_players.py      # the two players from the engine's mannequin
python3 examples/kindle-isle/tools/make_icons.py        # the brazier icons
python3 examples/kindle-isle/tools/make_build.py        # writes build.json
bash examples/kindle-isle/tools/make_project.sh         # world.gamecraft from it, and worlds/island/
python3 examples/kindle-isle/tools/make_sounds.py       # the eight sounds (rarely)
python3 examples/kindle-isle/tools/make_playthrough.py  # playthrough.json and the two seats' records
```

`make_project.sh` runs `gamecraft-cli run --new '{"name": "Kindle Isle", "seed": 11}' --script
examples/kindle-isle/build.json --out examples/kindle-isle/world.gamecraft`, then makes the project's
world files over the control protocol. Run it on a build server: it builds with cargo.

## Play in the CLI

```sh
# One session, both characters: the round ends 3 to 1 and the objective "match" is "done".
gamecraft-cli play examples/kindle-isle/world.gamecraft \
    --script examples/kindle-isle/playthrough.json --ticks 1440
```

The state hash at tick 1440 is `ffc5f1ef97436f5b`, the same on every run, every machine
and in the browser (`apps/gamecraft-cli/tests/kindle_isle.rs`, the `kindle-isle-round` scenario
of `gamecraft-wasmcheck`), and the same for the two peers over the relay. It is taken over the
world's text too, so any change to the world, even a comment in a script, moves it: it was
`89dc7a18364c3f6f` until 2026-12-19, when the world got the players' models, the lantern
prefab, the braziers' bowls and flames and the rematch action (the round itself plays tick for
tick as before: the test file says how that was checked), and `b669103ba0c9cfae` until
2026-12-20, when the lantern prefab said it is carried in one hand (`carry` of its `body`).
The way it is carried is a read of the simulation, in no state on its own: the round is the same
tick for tick (the braziers are lit at 438, 738, 1068 and 1410, every lantern taken and put
down at the same tick, the players on the same poses), and only the document's text differs.

The round as the agents play it: a run is a twelfth of a metre a tick, so the ticks come from
the geometry. Senne runs to the stone (70 ticks), takes the first lantern at 5 s, brings it to
his middle brazier and sets it down at 6.75 s. Liese waits by the stone; the second lantern
appears two seconds after the first brazier is lit, and she takes each one at a round tick (10
s, 15.3 s, 20.4 s) and brings it to her middle, south and north brazier. The third of hers is
lit at 23 s: the round is over.

## What an agent does

Start `gamecraft-cli serve --file examples/kindle-isle/world.gamecraft` (or `gamecraft-cli mcp`),
send `sim.start`, and play with `sim.input`. For the pack with its HUD, start `gamecraft-cli
serve` in the repository's root and send `project.open {"path": "examples/kindle-isle"}` first.

```json
{"command": "sim.input", "params": {"entity": "Liese", "forward": 1, "run": true, "face": [0, 0]}}
{"command": "sim.input", "params": {"entity": "Liese", "forward": 0, "face": [0, 0]}}
{"command": "sim.input", "params": {"entity": "Liese", "interact": true}}
{"command": "sim.input", "params": {"entity": "Liese", "interact": false}}
{"command": "sim.input", "params": {"entity": "Liese", "face": [-11, 0], "fire": true}}
```

`face` turns the character towards a point every tick (the run goes straight at it), `interact`
takes the nearest lantern it reaches and faces, and the primary action (`fire`) held with a
lantern in the hands charges a throw. Then step (`sim.step {"ticks": 60}`), read `world.inspect`
for the variables (`phase`, `score_w`, `score_e`, `lit_w1` to `lit_e3`, `lantern`, `time_left`,
`winner`), `sim.state` for the state hash and `hud.state {"profile": "kindle-isle"}` for what the
HUD shows.

A seat of a session of peers does the same over the relay: `sim.start`, then
`net.open {"relay": "ws://127.0.0.1:7100/", "peers": 2, "name": "Liese", "entities": ["Liese"]}`
(seat 0) or `net.join {"url": ..., "seat": 1, "peers": 2, "name": "Senne", "entities": ["Senne"]}`,
`sim.input` for its own character every frame and `sim.step {"ticks": 1}`. A record is for the
tick two ahead of the frame it is given in, the input delay; `tools/make_playthrough.py` writes
the peers' files two ticks earlier than the one session's for that reason.

A game master may change the round while it runs: `var.set {"name": "lit_e1", "value": 1}`
lights a brazier by the rules (the judge and the triggers count the variables),
`entity.set {"id": "Lantern 2", "at": [0, -6]}` moves the lantern in play, and
`var.set {"name": "round_ticks", "value": 10795}` makes the time run out within six ticks:
the side with more lit wins, or the round is a draw.

## The rules, as data

Five scripts run every sixth tick, in the order of their ids, and see what the ones before them
committed in the same tick:

- `judge-1-clock`: `phase` 0 counts two seconds down to the round (`phase` 1, the message
  "Go!"); in the round `round_ticks` counts up and `time_left` (whole seconds) and `time_text`
  (`m:ss`) follow it; at 180 s the round ends.
- `judge-2-spawn`: while no lantern is in play, `quiet` counts the ticks since the last one lit
  a brazier or was lost; after two seconds the next appears a metre and a half over the stone
  and drops on it (`Lantern N`, a 2 kg box with a light and a glow). A lantern in play whose
  base drops below the shore or that leaves the arena is removed, and another comes. The
  lantern is the prefab `lantern`: a glass box 0.22 by 0.32 by 0.22 m of 2 kg that glows, in
  an iron frame (four posts, a base and a top) with a handle over it, its children.
- `judge-3-light`: a lantern that lies still, is held by nobody and is within 0.8 m of a dark
  brazier's centre lights it: `lit_wN` or `lit_eN` becomes 1, the lantern is gone (the brazier
  keeps its flame), the message says the score, and the brazier's trigger shows its flame,
  lights it and plays the chime.
- `judge-4-end`: keeps `score_w` and `score_e`; when a side has three, or the time is up, the
  round is over: `winner` (a name, or `none` for a draw), `phase` 3 (the result menu opens),
  the objective `match` done or failed, the fanfare or the low tone, and a message.
- `judge-5-rematch`: after `phase` 3 has stood ten seconds (`result_ticks`), or as soon as
  a player asks for the next round (the pack's `rematch` action in a record: the result's
  **Rematch** button presses it for the window's player, and so does Enter or a press of
  the pad's right stick), the braziers go dark again (their lights, flames and embers off), the players are put back where they began,
  the scores and the lit flags are cleared, `round` counts up, the objective is opened again,
  and `phase` 1 starts the next round.

The triggers act on the events and the variables: `picked_up`, `put_down` and `thrown` (with
`who` the tag `player`) play the take, the put-down and the whoosh at the character;
`item_landed` (with `item` the tag `lantern`) plays the landing at the lantern; `lit_wN` and
`lit_eN` turning 1 light the brazier (its light on, its flame shown, embers over it, the chime).

The menus open by `phase`: the start menu while it is 0, the result at 3. **Play** starts the
simulation; **Host the game** (on the start menu's Host screen) and **Join the game** (on its
Join screen) do too and open the session, for `net.open` and `net.join` need a world that plays
at tick 0. They are screens of the start menu, not menus of their own, because the window
starts the world at a button of the start menu that opens a session. Each screen has a text
field for the name (16 characters at most) and one for the relay's address (64; the host's since
2026-12-20); the buttons' parameters are binds (`{"bind": "field.name"}`,
`{"bind": "field.address"}`) that the host replaces by what the fields hold when the button is
pressed: `net.open` gets them as `relay` and `name`, `net.join` as `url` and `name`. The name is the
peer's at the relay (`net.state` of every peer shows it); the characters stay Liese and Senne. The result does not pause: the
next round starts by itself, or at once on **Rematch** (`press`, `design/ui.md`: the pack's
`rematch` action in the player's record, which a session of peers carries as every record
does, so two windows make the next round alike; `controls.json` binds it to Enter and to a
press of the pad's right stick; the east button is the map's). **Menu** is the engine's `restart`, the document again; in a session of
peers the window keeps the network's simulation (it says so, and `net.leave` gives it back). The HUD profile binds the variables
with `var.time_left`, `var.time_text`, `var.score_w`, `var.score_e` and the six `var.lit_*`
(icons by value), what is held with `held.body`, the charge with `throw.charge` and the arc
with `throw.arc` (`docs/design/hud.md`, *Bindings*).

## The numbers

Island: a 9 by 9 grid of heights (1.2 m on top, 0 at the shore, −4 the floor of the sea, −9
deeper out), 128 m across, seed 11; walls 14 m long, 1.6 m high and 0.5 m thick round a square
from x −14 to 14 and z −14 to 14. Braziers: an iron post 0.14 m across and 0.95 m high at
x ±11 and z −4, 0 and 4, a bronze bowl 0.8 m across and 0.2 m deep on it, the light (450 cd,
13 m) 1.25 m over the ground, and a flame of 0.34 m hidden over the bowl; nothing of it
collides. Stone: a slab 1.4 m across, 0.08 m high, at the origin; a lantern appears 1.4 m above
it. Lantern: a glass box 0.22 by 0.32 by 0.22 m, 2 kg, a light of 110 cd and a glow, in an iron
frame 0.27 m across and 0.33 m high with a handle up to 0.44 m; carried in one hand (the left)
by its handle, as its `body` says (`carry: "one_hand"`: left out, the engine would give a box
that reaches 0.223 m from its centre to both hands). Players: Liese at [−7, 0]
facing east and Senne at [7, 0] facing west, the mannequin 1.8 m tall (Liese in sea blue, Senne
in ember red, each shirt with a 150th of its colour as a glow), a run of 5 m/s, a jump of
4.5 m/s; they take bodies up to 5 kg, throw
at 4 to 12 m/s over 0.6 s of charge, 15 degrees up over the look, and drop what they hold when
they jump or when the other runs into them at 3 m/s or more (`character.throw`). Dusk: 18.3 h
on the 290th day at 50.85 degrees north.

## Tests

- `apps/gamecraft-cli/tests/kindle_isle.rs`: the world is what `build.json` builds; the playthrough
  ends the round 3 to 1 on the pinned hash, twice, and the project folder too; the variables of
  the end; the HUD; the HUD lights a brazier a point and the result is a card (the tint, the
  score as lit braziers, the line of the win and of a draw, **Rematch** starting the next round
  with the island as it was, **Menu** asking for the restart); the lantern is carried in one hand
  (the script, the world, the prefab file and the simulation over the control channel); the Host
  and Join screens pass the typed names and relay addresses to `net.open` and `net.join` as an
  agent sends them, and a blank name is refused naming it; the players are the mannequin in two
  colours; the
  icons are the pack's own pictures; and two headless peers over a relay with delay, jitter,
  loss and duplication end on that hash (`net.relay`).
- `apps/gamecraft-cli/tests/kindle_isle_pictures.rs`: the stills with the HUD, before and after
  the round, the result menu, a lantern in the hands with the arc and the charge, and the
  fumble (Senne runs into Liese at a run: she lets go 91 ticks after he starts, the lantern
  lies on the ground a step before her, and the HUD no longer says she holds it); the Host
  screen with a typed name and then a typed address (each on the picture: the screen differs
  from the picture before it under the title) and in Flemish Dutch at 100 % and 150 %, and the
  Join screen in Flemish Dutch at 100 % and 150 % (`view.render {ui, screen}`).
- `apps/gamecraft/tests/kindle_isle_peers.rs`: two windows that become peers by the start menu's
  own screens and buttons (a click on the fields, the keys, the button: the name, and the
  relay's address on both screens), the relay knowing each by the name typed, play their own
  characters and see the round begin, at a relay bound in the test; the same at the relay of the
  command line above, told the game's folder, the host and the joiner typing its address into
  the field of their screen: it seats both windows and they check each other's hashes; the
  host's `net.open` gets the address it typed, or names the one nobody listens at; a name left
  empty and a relay nobody runs are refused naming them, and the screen stays; and
  a window that joins the way a page does (`?relay=`): the start menu closes, nothing shows
  over the wait for the relay's start.
- `crates/gamecraft-wasmcheck`: the scenario `kindle-isle-round`, the same hash natively and as
  wasm.

The stills, to look at: `python3 examples/kindle-isle/tools/shots.py` renders fourteen into
`examples/kindle-isle/shots/` (the start menu in English and in Flemish Dutch, the Host screen
with a typed name, then in Flemish Dutch with a typed address at 100 % and 150 %, the Join
screen in Flemish Dutch, the island before, a lantern in the hands,
the charge climbing, the fumble, the island with both scores, the result card in both
languages); it needs a built CLI and a GPU. From an exported bundle, with
the command line inside it, `bash examples/kindle-isle/tools/bundle_shots.sh <AppImage>` renders
the same pictures and so proves the exported game opens its own world.
