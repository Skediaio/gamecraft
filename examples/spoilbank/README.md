# Spoilbank

A small quarry and a building site are yours: a game for GameCraft and its first one with
heavy machines that work as machines do. A 400 by 400 m piece of land holds a pit 7 m deep
with a gravel stockpile on its floor, a crusher with its hopper and conveyor, a yard with a
dealer's plate, a building pad with nine stakes and a hollow to fill. You start in the
excavator on the pit's floor and take jobs from a board: haul 6 m³ of gravel up to the
crusher, level the building pad round its nine stakes, fill the hollow with 20 m³. Every job
done pays, and with the money the dealer sells a bigger dumper. The ground is the engine's
soil layer: the excavator's bucket digs it, a dumper's body carries it and tips it, the
dozer's blade pushes it, and it stays as you leave it. The name, the site, the machines and
the rules are this game's own.

It is a pack (`pack.json`): terrain and loose soil built by commands, four machines as data
(bodies, hydraulic joints, tools), sixteen scripts in Rhai for the rules, a HUD profile, seven
menus, English and Flemish Dutch words and eleven synthesised sounds. The engine has no code
for this game: the machines are its vehicles, joints with actuators and tools
(`docs/design/soil.md`, *Tools* and *Bodies that carry*), and the jobs read the world through
its expressions (`load`, `loose_soil`, `ground`).

## The site

- **The pit** is in the north-west: level ground drops 7 m over 20 m to a floor 60 m across.
  On the floor lies the stockpile, 90 m³ of loose gravel in a heap 15 m across, and in its
  north-east corner a pond. The stockpile's gravel is a soil of its own, loose and easy to
  dig (0.12 MPa: a bucket a foot into it meets 70 kN, what the arm pushes with); the pit's
  floor under it cuts as a broken gravel bank does (0.8 MPa).
- **The ring road.** The engine's driver does not reverse, so the haul road is a ring with
  two halves cut into the wall in five straight pieces of the same grade (7 to 9.5 %): the
  descent rounds the pit's south and west, the climb its north-west, north and north-east.
  A dumper comes down the descent and drives on into the floor to the loading place, facing
  the way it came, so it leaves forwards for the climb.
- **The loading place.** The excavator stands on the floor beside the dumper, facing the
  stockpile 10 m ahead: it digs ahead and swings a quarter turn left to the dumper's body.
- **The crusher** stands on a pad east of the pit, with its hopper, a conveyor and the pile
  of crushed stone it makes. **The yard** is south-east of it, with the dealer's yellow plate
  where the Dumper HD stands. **The building site** is further east: a pad of 36 m across
  with nine stakes round its middle, three of them (the north-south line) under heaps of
  spoil, and a hollow 1 m deep north of it. The dozer waits west of the pad.

## The machines

They are the engine's vehicles (`docs/design/vehicle-dynamics.md`) with parts on hydraulic
joints (`docs/design/physics.md`, *Actuators*) and tools (`docs/design/soil.md`, *Tools*),
drawn from boxes (`tools/machines.py`):

- **The excavator** (24.6 t): an undercarriage of 7.6 t on tracks, drawn round four stiff
  wheels under the tracks' ends with brakes on all four (the rear two turn as one, the front
  two through a limited-slip differential: so it neither scrubs through a bend nor runs away
  on a slope with its arm out to the side), a house of 12.5 t on a slewing ring
  with the cab and the counterweight, a boom (5.7 m, 2.4 t), a stick (2.9 m, 1.2 t) and a
  bucket (1 t, 1.3 m³), each on a hinge driven by an actuator. Its hull rides 47 cm over the
  ground. The boom starts and stops softly: braked within half a second, a full bucket on its
  way down over the side threw the machine over. The boom's drive lifts a full bucket at full reach with a third to spare and no
  more: with more, raising a full bucket tipped the machine over its side. Seated, the
  operator works it parked: the pack's rule puts its parking brake on as the player sits
  down, so its tracks hold under the swings of its house, and the throttle lets it go to
  drive. The bucket's edge is the front of its floor: driven through the gravel it digs (the
  soil's resistance against what the arm's actuators can push with), raised it keeps what it
  holds, and tipped past 100 degrees it lets it go under itself; over a dumper's body, the
  body takes it.
- **The dumper** (12 t, a body of 12 m³) and **the Dumper HD** (19 t, 20 m³, bought at the
  dealer's): a body hinged at its tail to the chassis, between the axles, and tipped by a
  ram strong enough for a full body. Loaded, the body weighs what it holds and the truck
  sits lower on its springs (stiffer than a car's, for a load as heavy as the truck); tipped
  past 35 degrees the load slides out over the tail as a heap behind the truck. Its engine
  pulls it up the ring road laden and its brakes stop it there. The tyres sink into loose
  soil as the soil layer says, and pack it.
- **The dozer** (22.7 t): a blade on a slider at its front. Lowered to the ground and driven,
  its edge cuts what lies above it and pushes it on as a ridge.

### Where the machines' numbers come from

Facts from the makers' published pages, looked up on 2026-12-24; the machines themselves are
the pack's own and look like nobody's.

| Number | Value | Page |
|---|---|---|
| Excavator: whole weight 24.6 t (long undercarriage, boom 5.7 m, stick 2.9 m, bucket 1.3 m³, shoes of 600 mm, counterweight 5.4 t) | 24,600 kg | [A], *Weights* |
| ... undercarriage: base frame with rollers 4470 kg and track shoes 3080 kg | 7550 kg | [A], *Major Component Weights* |
| ... boom 2010 kg with its cylinders' 340; stick 1200 kg; bucket 960 kg | as listed | [A], *Major Component Weights* |
| ... house: what is left of the whole | 12,540 kg | reckoned from [A] |
| ... ground clearance, track gauge, length to the centre of the rollers, track length | 0.47, 2.38, 3.65, 4.45 m | [A], *Dimensions*; [B] has 0.44 and 3.655 m |
| ... tipping load over the side, which puts the house's centre 1.8 m behind the ring | 4350 kg lifted at 7.5 m, three quarters of what tips it | [A], *Lift Capacities* |
| ... greatest travel speed, drawbar pull (0.84 of the weight) | 5.7 km/h, 203 kN | [A], *Drive* |
| ... swing torque | 82 kN·m | [A], *Swing System* |
| Dozer: whole weight, blade with push arms | 22,740 and 2827 kg | [C], *Configuration Tables* (30 in shoes) |
| ... ground clearance, gauge, length of track on the ground, shoe | 0.361, 2.08, 2.964, 0.76 m | [C], the same table |
| ... speeds in its three gears | 3.6, 6.5, 11.7 km/h | [C], *Travel Speed* |

[A]: <https://s7d2.scene7.com/is/content/Caterpillar/CM20220922-a569b-2ce04>,
[B]: <https://www.komatsu.com/content/dam/komatsu/websites/oceania/documents/brochures/excavators/pc210lc-11.pdf>,
[C]: <https://www.hawthornecat.com/wp-content/uploads/2021/03/Technical-Specs-D6-and-D6-XE-Dozers.pdf>.

Not a maker's: how softly the boom starts and stops (15 degrees a second squared) and both
dumpers. The smallest rigid dumper found
(<https://www.mmtitalia.it/macchine_edili/marchi/terex/pdf/Depliant-Terex-dumperrigidi-SERIETR.pdf>:
23.7 t empty, a heaped body of 19.4 m³, 0.5 m of clearance, a wheelbase of 3.4 m) stands between
the pack's two; their clearance is that page's.

## Rules

- **The jobs** read the ground, not a counter. *Haul 6 m³ of gravel to the crusher* pays
  €1200: the loose soil lying within 12 m of the crusher's marker counts
  (`loose_soil(x, z, 12)`). *Level the building pad* pays €900: done when the ground at all
  nine stakes (`ground(x, z)`) is within 12 cm of the pad's height. *Fill the hollow with
  20 m³* pays €1800: the loose soil lying within 12 m of the hollow's marker counts.
- **The shop.** The dealer sells the Dumper HD for €2000. With less money the shop says so
  (`shop_refused`); bought, the machine is yours to get into (`owned_hd`).
- **A job on hand** can be put back on the board from the board; what was tipped stays where
  it lies. A job done stays done and shows it.
- **Paid.** A job done is paid at once: the paid card opens by itself (`phase` 2) with the
  pay, the cash and how many of the three jobs are done, and offers the board and the way
  back to work. When all three are done the site is done (`phase` 3): the done card says what
  was earned, and the ground stays as it was left.
- **A machine that lies over** (30 degrees or more) is set up again by the crane: beside it or
  in it the HUD offers key B, and 6 seconds later the machine stands on its wheels where it
  lay or beside it, its arm or body as it was delivered and empty (`vehicle.right`). The crane
  asks €150, or what there is in cash, and nothing where it finds no room. An agent presses the same key (`sim.input`'s `actions: {crane: 1}`) or
  sends `vehicle.right` itself.
- **The arm along the machine.** The excavator travels with its arm in line with its tracks,
  before it or behind it. Out to the side it leaves the haul road's bend and stands on the
  bank, or goes over, as a real one does. The start screen says so, and the HUD warns while it rolls with its house more than 30
  degrees off that line (`arm_out`).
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
| Left Shift, gamepad right stick press | Handbrake |
| R / F, gamepad right stick up and down | Boom (excavator), body (dumper) or blade (dozer) up and down |
| T / G | The excavator's stick out and in |
| Y / H | The excavator's bucket open and curled |
| Z / X, gamepad right stick left and right | Swing the excavator's house left and right |
| Mouse | Look round (the right stick works the arm) |
| E, gamepad west button | Get in or out |
| B, gamepad north button | Call the crane, by a machine that lies over |
| J, gamepad east button | The job board |
| K, gamepad left stick press | The shop |
| Escape | Pause menu |

They are data, `controls.json`: the engine's driving actions with the pack's keys over the
engine's, four axes of the pack's own (`tool_lift`, `arm_reach`, `bucket_curl`, `swing`) that
the machines' seats hand to their actuators (`vehicle.set`'s `controls`), the view on the
mouse alone (the right stick is the arm's), the gears unbound (the gearbox is automatic), as
are the differential's lock and the keys to another seat (their G, R and T work the arm here),
and nothing of a walker's or a shooter's. A key held moves its
joint at the actuator's speed; let go, the joint holds where it is. The start screen shows
the keys and the pause menu lists and rebinds them.

## Screens

The start screen (`menus/start.json`) shows the rules and the keys, the saved sites, and
opens while `phase` is 0; *Start work* sends `var.set {name: "phase", value: 1}` and the
player sits in the excavator a second later. The job board (`menus/jobs.json`, J) pauses the game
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
(bottom right) the speed, the gear (`vehicle.gear`) and a bar of the engine's speed; what the
machine's tool reads (bottom left): in the excavator how full its bucket is, in a dumper what
its body holds and how far it is tipped, in the dozer how high its blade stands over the
ground; and one hint at the foot, by `hint`: the keys of the machine the player sits in, or
*E: get into a machine*. The game's notices are shown too, and the engine's own gear and
menu keys are reused.

## Pictures

The machines are drawn from boxes (`tools/machines.py`): a gunmetal excavator with its
tracks, its house, boom, stick and bucket; a dark green dumper with a cab over the steering
axle and a body between two walls; the Dumper HD the same in burnt orange, longer; a yellow
dozer with a blade. What a bucket or a body holds is the engine's load, drawn as a heap in
it. The crusher, the hopper, the conveyor, the dealer's plate, the stakes and the markers
are boxes too. The trees of the three woods are the engine's plants and the rocks are
scattered boxes; everything else is terrain, water and sky. The sounds are synthesised
(`tools/make_sounds.py`, CC0): a scoop, a dump, a levelling, cash, a purchase, the engine at
three speeds on and off load, the starter, a shift and the tyres on gravel and on grass.

The player sees a machine from behind and above, by its seat's camera. A first-person picture
(`view.render`, `follow` with `view: "first_person"`) stands before the glass of its cab; the
excavator's seat is on its undercarriage, so that view does not turn with the house. What
a bucket, a body or the blade lets go is seen falling in the ground's colour, with dust where
it lands: the engine's own (`docs/design/effects.md`, *Falling soil*).

## How it is made

- `tools/quarry.py` holds the site and the rules' numbers: the pit, the ring road (both
  halves from the same five heights, so every piece has the same grade), the stockpile, the
  scoop point, the pond, the pads, the stakes, the hollow, the yard, the woods, the three
  jobs with their pays and needs, and the reach of every tool. `tools/machines.py` holds the
  four machines: their look, their wheels and tyres, their drivetrains and brakes, their
  seats and sounds.
- `tools/generate.py` writes `build.json`, the script that builds the world with engine
  commands (`terrain.set` and a hundred `terrain.sculpt`, the layers and the paint, the two
  roads and the pond, the plants and the scatter, the machines, the markers, the camera, the
  variables, the three objectives and the sixteen scripts), and the pack's files:
  `pack.json`, `controls.json` and `hud/spoilbank.json`. The menus (`menus/`) and the two
  languages (`lang/`) are written by hand; the script leaves them alone.
  `tools/make_sounds.py` writes the sounds.
- **Scripts** (Rhai, `tools/rules/`): `start` seats the player in the excavator at `phase` 1
  and welcomes them; `seated` and `left` keep `machine` and `kind` (the tool the HUD reads),
  and put the player out of a Dumper HD not yet bought; `pick`, `quit-job` and `buy` are the
  board's and the shop's buttons; `open-jobs` and `open-shop` their keys (`jobs-key`,
  `shop-key`); `tick` reads the machine's tool six times a second (`load`, `tilt`, the
  blade's height over `ground`) and writes the hint; `judge` reads the ground for the jobs
  (`loose_soil` round the crusher and the hollow, `ground` at the stakes), pays a job that is
  done, marks its objective done and opens the paid card. A script shares nothing with
  another but the world's variables, so each holds its own data as constants
  (`@CRUSHER_X@` and the like, filled from `quarry.py`). A `var` event fires when a variable
  changes only: every script asked by a button or a key sets its ask back to 0 once handled
  (`pick`, `quit`, `buy`, `open_jobs`, `open_shop`), or the second press would not fire.
- **The playthrough** (`tools/make_playthrough.py`) is played with the real engine in the
  loop: it opens the world over `gamecraft-cli serve` and works the machines as a player
  does, with the commands a host sends. The excavator's joints are driven by `sim.input`'s
  `targets` (what its keys do through their axes), each move until the joints are there,
  the bucket is full or the ground holds it; each bucket is dug where the heap stands
  highest within reach, and swung and aimed over the dumper's body by where the bucket and
  the body are in the world. The player walks to the dumper and drives it with `ai.drive`
  orders, passing each point of the route within 5 m and stopping at the last.
  The excavator's pour is aimed by its arm's geometry: the stick held level, the boom at the
  angle whose reach puts the pour over the body, corrected by where the bucket was.
  `haul.json` is the first job hauled and paid (213 s): six buckets into the dumper, the
  climb out of the pit and the tip at the crusher, and the judge pays. `playthrough.json`
  (1352 s) goes on: a refused visit to the shop, job 3's two loads tipped at two places in
  the hollow and paid (3000 in all), and job 2: the player walks from the hollow to the
  dozer, drives it round to the pad and pushes the three heaps of spoil flat in one pass, the
  blade held to grade. The third job is paid (3900 in all) and the site is done.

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

`tools/probe.py` reads the machines' tools and joints and the rules' variables back;
`tools/replay_vars.py` replays a playthrough and prints the rules' variables and the
objectives at its end and six ticks at a time after (when a job is paid);
`tools/ground_map.py` prints the ground's height and slope along a line;
`tools/controls_probe.py` prints which keys the actions are bound to in a served session;
`tools/shots.py` renders the stills of a play, with the HUD and the menus (`shots/`, not
kept in git): the start screen in both languages, the site, the excavator digging, the
dumper laden, its tip at the crusher, the paid card, the shop, the board, the dumper tipping
into the hollow, the dozer at the start of its pass and the done card (set by hand).

`apps/gamecraft-cli/tests/spoilbank.rs` rebuilds the world from `build.json` (it must equal
the committed file), plays `playthrough.json` through the built binary with a pinned state
hash (a second run repeats it; a project of the pack plays to the same hash), and checks the
pack's keys and the rules over the control protocol: the variables after the playthrough
(jobs 1 and 3 won, job 2 under way),
the HUD's texts in English and Flemish Dutch (the bucket filling, the laden body), the paid
card and the board, the locked Dumper HD (and the one bought), a job put back on the board
and taken again, and a save by slot loaded back to its tick and hash. `spoilbank_pictures.rs`
draws the screens with the HUD and the menus over them. The `spoilbank-haul` scenario of
`gamecraft-wasmcheck` plays `haul.json` natively and as wasm (the same hashes, the job paid
at 215 s).
`examples/exports.json` lists the game for `cargo xtask export`;
`tools/bundle_shots.sh` renders the same stills with the command line inside an exported
AppImage, over the project folder it carries, and they are the checkout's to the byte.

When a hash changes, the change must be meant (the simulation, the rules or the site
changed): update the pins in `spoilbank.rs` and
`crates/gamecraft-wasmcheck/tests/scenarios.rs`, and say so in the commit.
