# Spoilbank

A small quarry and a building site are yours: a game for GameCraft and its first one with
heavy machines. A 400 by 400 m piece of land holds a pit 7 m deep with a gravel stockpile on
its floor, a crusher with its hopper and conveyor, a yard with five machines, a dealer's
plate, a building pad with nine stakes and a hollow to fill. You start in the yard, get into
the loader and take jobs from a board: haul 6 m³ of gravel from the stockpile up to the
crusher, level the building pad round its nine stakes, fill the hollow with 20 m³. Every job
done pays, and with the money the dealer sells a better dumper. The ground is the engine's:
the bucket lowers it where it digs and raises it where it dumps, and it stays as you leave
it. The name, the site, the machines and the rules are this game's own.

It is a pack (`pack.json`): terrain built by commands, five vehicles as data, fourteen
scripts in Rhai for the rules, a HUD profile, seven menus, English and Flemish Dutch words and
eleven synthesised sounds. The engine has no code for this game. Two things of a real machine
wait for the engine and are marked in the rules (`docs/design/`, the soil and the hydraulics
steps): the bucket's work is a stand-in (`terrain.sculpt`, a few cubic metres a press), and
the excavator's boom and the dozer's blade do not move yet: those two machines drive, and
their tools say so.

## The site

- **The pit** is in the north-west: level ground drops 7 m over 20 m to a floor 60 m across.
  On the floor stand the stockpile (3 m of gravel) and, in its north-east corner, a pond.
- **The ring road.** A machine cannot reverse under the engine's driver, so the haul road is
  a ring with two halves, each cut into the wall in five straight pieces of the same grade
  (7 to 9.5 %): the descent rounds the pit's south and west, the climb its north-west, north
  and north-east. Between them one leg crosses the floor; the climb's foot is the scoop
  point, with the stockpile 11 m to the right of the way in. A loaded loader drives on and up.
- **The crusher** stands on a pad east of the pit, with its hopper, a conveyor and the pile
  of crushed stone it makes. **The yard** is south-east of it: the loader's place, the
  dumper, the excavator, the dozer and the dealer's yellow plate where the Dumper HD stands
  once it is bought. **The building site** is further east: a pad of 36 m across with nine
  stakes round its middle, and a hollow 1 m deep beside it.
- **The machines** are the engine's vehicle dynamics as they are (`docs/design/vehicle-dynamics.md`):
  a rigid body on four wheels with tyres, springs, anti-roll bars, a diesel with a torque
  curve, an automatic gearbox of four tall gears, limited-slip differentials on both axles
  and between them, and brakes. The loader weighs 14 t, the dumper 12 t, the Dumper HD 19 t;
  the excavator and the dozer are drawn as machines on four wheels (the engine has no tracks
  yet) and are not meant to be driven far.

## Rules

- **The jobs.** The board has three. *Haul 6 m³ of gravel to the crusher* pays €1200: every
  load set down within 12 m of the crusher counts. *Level the building pad* pays €900: with
  an empty bucket on the pad, each press of F brings the ground within 4 m of the machine
  60 % closer to the pad's height, and the job is done when the ground at all nine stakes is
  within 12 cm of it. *Fill the hollow with 20 m³* pays €1800: loads set down within 12 m of
  the hollow count.
- **The bucket** (F) does the work where the machine stands: nothing on board, it scoops at
  the stockpile (within 15 m; the ground sinks 2 m ahead and 5 m to the left, where the
  stockpile is, by the bucket's volume) or levels on the pad; a load on board, it sets it
  down where it is, at the crusher, in the hollow or anywhere else, and the ground rises
  there by what it drops. The loader's bucket holds 3 m³, the dumper's bed 10 m³, the Dumper
  HD's 16 m³. What is dumped away from the crusher and the hollow is lost ground, not a job.
- **The shop.** The dealer sells the Dumper HD for €2000. With less money the shop says so
  (`shop_refused`); bought, the machine is yours to get into (`owned_hd`).
- **A job on hand** can be put back on the board from the board; what was hauled, levelled
  or filled for it is kept. A job done stays done and shows it.
- **Paid.** A job done is paid at once: the paid card opens by itself (`phase` 2) with the
  pay, the cash and how many of the three jobs are done, and offers the board and the way
  back to work. When all three are done the site is done (`phase` 3): the done card says what
  was earned, and the ground stays as it was left.
- **Saving.** The pause menu saves the site by slot (1 to 3) and loads a saved one: the
  world's document, its variables and the simulation's tick, as `docs/design/save.md` has it.
  The start screen lists the saved sites too.

## Controls

| Key | Action |
|---|---|
| W, Up arrow, gamepad left stick up | Throttle |
| S, Down arrow, gamepad left stick down | Reverse |
| A / D, Left / Right arrow, gamepad left stick | Steer |
| Space, gamepad south button | Brake |
| H, Left Shift, gamepad right stick | Handbrake |
| E, gamepad west button | Get in or out |
| F, gamepad north button | Scoop, dump or level |
| J, gamepad east button | The job board |
| K, gamepad left stick press | The shop |
| Escape | Pause menu |

They are data, `controls.json`: the engine's driving actions with the pack's keys over the
engine's, the gears unbound (the gearbox is automatic) and nothing of a walker's or a
shooter's. The camera follows the machine and takes no look; the start screen shows the keys
and the pause menu's settings rebind them.

## Screens

The start screen (`menus/start.json`) shows the rules and the keys, the saved sites, and
opens while `phase` is 0; *Start work* sends `var.set {name: "phase", value: 1}` and the
loader is the player's a second later. The job board (`menus/jobs.json`, J) pauses the game
while it is open (`screen` 1): it lists the three jobs with what is done for the one on
hand, and *Take this job* sets `pick`. The shop (`menus/shop.json`, K, `screen` 2) shows the
cash and the Dumper HD, its price and *Buy the Dumper HD*, or that it is owned. The paid card
(`menus/paid.json`) opens at `phase` 2 with the pay in its tint: gold for the hauling, green
for the levelling, terracotta for the filling. The done card (`menus/done.json`) opens at
`phase` 3. Escape opens the pause menu (`menus/pause.json`) with the language, the HUD
profile and the save slots. Their words are in `lang/`, English and Flemish Dutch
(`nl-BE`).

The HUD (`hud/spoilbank.json`) shows, while `phase` is 1: the cash (top right), the job on
hand and its progress (top left), or that there is none and J opens the board; in a machine
(bottom right) the speed, the gear (`vehicle.gear`) and a bar of the engine's speed; the load
on board (bottom left); and one hint at the foot, by `hint`: *F: scoop a bucket of gravel*,
*F: dump the load here*, *F: level the ground towards the pad's height*, *E: get into a
machine*, or that this machine's tool waits for the hydraulics. The game's notices are shown
too, and the engine's own gear and menu keys are reused.

## Pictures

The machines are drawn from boxes (`tools/machines.py`): a yellow loader with its lift arms
and the bucket on them, and a heap of gravel in the bucket that is shown while it carries a
load (`Loader load`); a dark green dumper with a cab over the steering axle and a bed between
two walls; the Dumper HD the same in burnt orange, longer; a gunmetal excavator with a boom
over its tracks; a yellow dozer with a blade. The crusher, the hopper, the conveyor, the
dealer's plate, the stakes and the markers are boxes too. The trees of the three woods are
the engine's plants and the rocks are scattered boxes; everything else is terrain, water and
sky. The sounds are synthesised (`tools/make_sounds.py`, CC0): a scoop, a dump, a levelling,
cash, a purchase, the engine at three speeds on and off load, the starter, a shift and the
tyres on gravel and on grass.

## How it is made

- `tools/quarry.py` holds the site and the rules' numbers: the pit, the ring road (both
  halves from the same five heights, so every piece has the same grade), the stockpile, the
  scoop point, the pond, the pads, the stakes, the hollow, the yard, the woods, the three
  jobs with their pays and needs, and the reach of every tool. `tools/machines.py` holds the
  five vehicles: their look, their wheels and tyres, their drivetrains and brakes, their
  seats and sounds.
- `tools/generate.py` writes `build.json`, the script that builds the world with engine
  commands (`terrain.set` and a hundred `terrain.sculpt`, the layers and the paint, the two
  roads and the pond, the plants and the scatter, the machines, the markers, the camera, the
  variables, the three objectives and the fourteen scripts), and the pack's files:
  `pack.json`, `controls.json` and `hud/spoilbank.json`. The menus (`menus/`) and the two
  languages (`lang/`) are written by hand; the script leaves them alone.
  `tools/make_sounds.py` writes the sounds.
- **Scripts** (Rhai, `tools/rules/`): `start` seats the player in the loader at `phase` 1 and
  welcomes them; `seated` and `left` keep `machine` and `capacity`; `bucket` is the bucket
  key: a scoop, a levelling, or a request to dump (`var.set {name: "dump_ask"}`); `dump`
  does the dump a tick later (scripts on one event run in id order and a later one sees an
  earlier one's commands, so on the bucket's own event the dump would run on the very tick
  of the scoop: the scoop asks and the dump answers); `pick`, `quit-job` and `buy` are the
  board's and the shop's buttons; `open-jobs` and `open-shop` their keys; `tick` writes the
  hint of where the machine stands, every six ticks; `judge` pays a job that is done, marks
  its objective done and opens the paid card. A script shares nothing with another but the
  world's variables, so each holds its own data as constants (`@STOCKPILE_X@` and the like,
  filled from `quarry.py`), and none is over 1900 characters. A `var` event fires when a
  variable changes only: every script asked by a button or a key sets its ask back to 0 once
  handled (`pick`, `quit`, `buy`, `open_jobs`, `open_shop`), or the second press would not
  fire.
- **The playthrough** (`tools/make_playthrough.py`) is driven with the real engine in the
  loop: it opens the world over `gamecraft-cli serve` and sends `ai.drive` orders and
  `sim.step` line by line. The engine's driver cannot reverse, so the route down the ring
  and up the other side is one way; the descent is driven at 3.5 m/s, the rest at 6 m/s.
  `haul.json` is the first job hauled and paid (253 s): the loader takes job 1, drives down
  to the scoop point, scoops, climbs and dumps at the crusher, twice (6 m³), and the judge
  pays. `playthrough.json` (254 s) is the same two hauls, a refused visit to the shop and
  job 3 taken.

## Build, play, test

```sh
python3 examples/spoilbank/tools/generate.py            # build.json and the pack's files
bash examples/spoilbank/tools/make_project.sh           # world.gamecraft and worlds/quarry
python3 examples/spoilbank/tools/make_playthrough.py    # haul.json and playthrough.json
cargo run -p gamecraft -- examples/spoilbank            # the window, with the pack
```

`make_project.sh` builds `world.gamecraft` from `build.json`
(`run --new '{"name": "Spoilbank", "seed": 21}'`) and writes `worlds/quarry` from it with
`project new`; the rest of the pack is written by the generators. Run cargo on a build
server. `tools/all.sh` does the three of them in order, after building the command line.
`tools/ticks.py` prints the ticks the two playthroughs add up to.

`tools/probe.py` reads the machines and the rules' variables back; `tools/replay_vars.py`
replays a playthrough and prints the rules' variables and the objectives at its end and six
ticks at a time after (when a job is paid); `tools/probe_scoop.py` puts the loader at the
scoop point and presses the bucket key. `tools/drive_debug.py` drives the whole route and
prints the machine every two seconds of every leg, `tools/drive_try.py` puts the loader
somewhere with a heading, orders one drive and prints what it does wheel by wheel, and
`tools/stuck_probe.py` prints everything about a loader that stopped; `tools/ground_map.py`
prints the ground's height and slope along a line; `tools/controls_probe.py` prints which
keys the actions are bound to in a served session; `tools/shots.py` renders the stills of a
play, with the HUD and the menus (`shots/`, not kept in git).

`apps/gamecraft-cli/tests/spoilbank.rs` rebuilds the world from `build.json` (it must equal
the committed file), plays `playthrough.json` through the built binary with a pinned state
hash (a second run repeats it; a project of the pack plays to the same hash), and checks the
pack's keys and the
rules over the control protocol: the variables after the playthrough, the HUD's texts in
English and Flemish Dutch, the paid card and the board, the locked Dumper HD (and the one
bought), a job put back on the board and taken again, and a save by slot loaded back to its
tick and hash. `spoilbank_pictures.rs` draws the screens with the HUD and the menus over
them. The `spoilbank-haul` scenario of `gamecraft-wasmcheck` plays `haul.json` natively and
as wasm (the same hashes, the job paid at 253 s).
`examples/exports.json` lists the game for `cargo xtask export`.

When a hash changes, the change must be meant (the simulation, the rules or the site
changed): update the pins in `spoilbank.rs` and
`crates/gamecraft-wasmcheck/tests/scenarios.rs`, and say so in the commit.
