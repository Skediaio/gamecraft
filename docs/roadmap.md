# Roadmap

What is planned, in order. Updated 2026-12-21. Nothing here is a promise of a date. A milestone
is done when its *Done when* holds and `cargo xtask ci` is green; one with something to see is
done when it also runs in Chromium on WebGPU.

The order follows the three promises of `AGENTS.md`: first a world an agent can build and play
(M0, M1), then a running game that can be steered (M2), then size, depth and mods.

GameCraft is a general engine, in the way Unity and Unreal are: any kind of game can be built
from a pack, from a small arcade game to a large military sandbox. The features such a sandbox
needs (a game master in the window, stance, ballistics, navigation AI, vehicles) are optional
extensions a game turns on; a game that does not turn them on pays nothing for them
(*Extensions*, below; `decisions.md`).

### Found by comparing with a general open engine (2026-12-31)

A second comparison, feature by feature, each read in our source and in the other engine's
documentation; nothing was run or measured. In the order proposed:

**First, small and felt by everybody**
- *(planned)* **The third person's camera keeps out of walls** (M1): its boom asks for the
  ground's height alone, so a house does not stop it. A sphere cast against what is solid.
- *(planned)* **A gamepad in the desktop game** (M10): the code is there, the feature
  `native-gamepad` is off in what is released and exported.
- *(planned)* **A page on https joins a server** (M9): `wss://` is refused, and a secure page may
  open nothing else. With it a link that invites.
- *(planned)* **A picture of the pack's own on a particle** (M3): two generated sprites today; then
  ribbons, and particles that stop at the ground.
- *(planned)* **Scripts that say what they do** (M5): a trace of which rule ran, which did not and
  why, and a `log` that is in no state hash.

**Then, the look outdoors and in** (M3)
- *(planned)* **What the renderer already has and no world can ask for**: ground cover grown on the
  graphics card, clouds with volume, light shafts, colour grades. To decide first: whether
  grass hides somebody from the AI, and what it costs over kilometres.
- *(planned)* **Lamps that cast shadows**: a few of the most important ones, by a budget per
  quality; today a torch lights the next room through the wall.
- *(planned)* **Light that bounces indoors**: the renderer's volume of sky and room light, derived
  per cell and never stored in the document.
- *(planned)* **Nothing drawn behind a wall**: first counted in a town, then left out.

**Then, making a game**
- *(planned)* **Scripts beyond one expression** (M5): files in a pack, functions, lists and maps
  with bounds, state per entity.
- *(planned)* **More than one world in a game** (M2, M11): a rule that goes to another world with
  what is carried over, and an export that holds them all.
- *(planned)* **A front door** (M10): a start screen with the recent projects and templates, and
  "keep this world" for what a game master changed. The commands stay the way to build.
- *(planned)* **A game packed without a compiler** (M11): around the released programs.
- *(planned)* **Movement as data** (M6): a tween of a value over ticks, in the state hash, then
  sequences of timed commands and camera keys.
- *(planned)* **Screens a game fills itself** (M10): lists and grids for a shop, cards, a choice in
  a talk. Then touch, and a list of mods that a player switches on and off (M11).
- *(planned)* **Animation for more than people** (M6): blending by one and two values, layers that
  add, and blend shapes, which the living face needs too.
- *(planned)* **The floor of a 2D game**: tiles that are solid, a body held in a plane.
- *(open)* **Materials a maker writes**: a bounded graph as data; raw shader text can hang the
  graphics card of whoever plays a mod, so that is the developer's to decide.

## Current focus

**The engine's roadmap comes first** (the developer, 2026-12-04). GameCraft becomes a complete,
general engine, M1 to M11, so that a game built on it no longer waits on "the game needs X, the
engine builds X". The large military sandbox finishes only the engine work already running for
it (its requests 45 to 60, in the order given) and then builds on what the engine has. Every
milestone below has a *Done when*. The order:

1. **Bodies and scripts**, which every example needs: M4 step 5 (characters and dynamic bodies)
   and M5 step 2 (statements, a `scripts` list, a budget per tick, a `tick` event), both being
   built on branches not yet merged; then what is left of M4's vehicles (its joints, queries
   and collision layers are done, and the vehicle itself with its component, input and commands
   since 2026-12-05).
2. **The example games** (*Versatile engine*, below), now a main track: each is an original game
   of our own that tests another part of the engine and is played by an agent to a pinned hash.
   Next among them: **Spoilbank** (2026-12-20), heavy machinery on ground that can be moved;
   since 2026-12-21 a game master's sculpt of that ground reaches every client of a served
   world as strokes, and is one hash across rollbacks in the peer mode.
   Its window built the scene whole at every frame; since 2026-12-22 the shapes of bodies follow
   them and the generated plants stay from one whole build to the next, so an idle, digging or
   driving frame builds nothing (`decisions.md`, 2026-12-22; `apps/gamecraft/tests/sbframe_bench.rs`
   measures it, `view.stats` and F3 say it in the window).
   Since 2026-12-23 the models of bodies follow them too (a vehicle whose body is a file, with
   its wheels, its mount and what is mounted on it): a driving frame builds nothing
   (`decisions.md`, 2026-12-23; `crates/gamecraft-render/tests/moving_models_bench.rs`).
   Since 2026-12-24 what moves is written where it is in its item's list, and a frame no
   longer walks the world for its vehicles, and a character that walks within its ground
   cell is written in place too (`decisions.md`, 2026-12-24, both entries). Since 2026-12-25
   what leaves its ground cell is a move to the renderer, not a change of the scene
   (`decisions.md`, 2026-12-25).
   Its machines never rested, so every frame gave nine instance lists again and drew every
   shadow map again; since 2026-12-22 a vehicle that rests may sleep and an actuator that
   holds wakes nothing. Idle, a tick wrote 11 poses, cast 16 wheels and told 2.8 actuators;
   from tick 240 on it does none of it, and a frame gives the renderer no list (5 before
   and 0 after for two of the machines). The shadow pass is not spared yet: the renderer
   draws its near cascades at every frame, 48 draws before and after in that scene, which is
   VisionCraft's to change (`decisions.md`, 2026-12-22;
   `crates/gamecraft-sim/tests/it/body_sleep.rs` and
   `crates/gamecraft-render/tests/body_rest.rs` hold it).

   Opening it generated its 560 trees (560 recipes) twice, one by one; since 2026-12-22 the
   plants a build will ask for are made ahead of it, side by side and both levels off one
   skeleton, and kept in the project's cache folder (`decisions.md`, 2026-12-22, *The plants of
   a world are made ahead*). Release, on the build server's software adapter: the plants' part
   of the first build 121 s and 114 s before; 12 to 22 s after without a folder; 4.6 to 5.0 s
   from the kept files, where nothing is generated (1,120 levels read, 413 MB).
   The capabilities they need (cameras as data, 2D, interface from scripts) are built for them.
3. **M9, many players**: the model is decided and its first four steps built (2026-12-09);
   then the six other steps of `design/networking.md`, proven by the networked example. For
   small sessions (2 to 4 peers) the second mode, rollback, is built headless (2026-12-19,
   `design/rollback.md`) and over sockets the same day: peers meet at a relay, are refused
   with a sentence when their world, build, delay or seat differs, join late on a snapshot and
   the confirmed records, and play to one hash over a lossy relay; the browser's page is a
   peer of it too (`?relay=`, 2026-12-19); its first game is
   **Kindle Isle** (2026-12-19, `examples/kindle-isle`), two players carrying lanterns to the braziers
   of their side, played by two windows, by two headless agents over a relay and as wasm to one
   hash (Tidecourt tests the server model, `decisions.md`, 2026-12-16); the players type their
   names on the start menu's Host and Join screens since 2026-12-20 (`decisions.md`). Since
   2026-12-20 the peers are paced in the session, so every host plays at the pace of the
   slowest: a slow peer gives an empty record for a tick it stepped without input, and the
   ticks a peer stepped on a repeat of its last record are counted per peer and said in
   `net.state`. A window tells the first warning of each session of peers it is in, also
   after one that ended with its warning on (2026-12-21). A late joiner of a round whose
   scripts change the world reaches the opener's hash since 2026-12-21 (the replay steps its
   ticks nested, as a step's do), and since the same day the engine refuses a tick or a
   trigger that would run from outside any command, naming the path and the depth: the audit
   of every path that steps a tick found none wrong but that replay, and the refusal keeps
   it so (`design/rollback.md`, *Every tick steps inside a command*). A record that was
   lost and sent again never parts the peers silently since 2026-12-22: the rollback a late
   record asked for outlives a frame the barrier refused (two peers over 120 ms with 5 % loss
   parted at tick 300 in 330 ticks, seed 1), and a record beyond the window and a parting are
   said at once (`decisions.md`).
4. **What is open in M3, M6, M7, M8 and M11**, in the order the examples run into it,
   with the gaps below.
5. **Realistic people** (the developer, 2026-12-30; M6, *People as recipes*): a person is a
   recipe over one base body, so an agent or a player makes any adult and as many variants as
   it wants, with what must stay the same locked.

The two decisions that blocked general use are taken: physics is Rapier behind one module
(2026-11-28) and scripting is Rhai behind a facade (2026-11-29; `decisions.md`).

What is left, per milestone (the details are in each section):

| Milestone | State | What is left |
|---|---|---|
| M0 Foundation | done 2026-11-18 | |
| M1 Walk | almost done; its diagnostics survive a standard error nobody reads (2026-12-18) | a real native window tried by a person |
| M2 Direct | done 2026-11-28; save and resume a running game with quick save and load (2026-12-05), saves by slot from a data menu with the list of the saved games, and one save root for slots and relative paths (2026-12-06) | |
| M3 World | in progress | the open lists of the showcase block and of the large map |
| M4 Physics | steps 1 to 7 done (step 7, joints, 2026-12-05); step 8, vehicles: the component, the input, the commands and the oracles on flat ground, seats with getting in and out, a camera per seat and `ai.drive`, a ring mount a gunner traverses and fires from a seat, with `vehicle.aim` and its nodes drawn where the simulation has them (2026-12-07), a slope (`vehicle-slope`, the limit 18.95 degrees in closed form), a vehicle model's glTF conventions checked at import, wheels drawn where the simulation has them; vehicle dynamics step 1, suspension and tyres that hold air (2026-12-05), step 2, tyre forces from slip and grip per surface (2026-12-06) and step 3, the drivetrain and the brakes as a torque with a bias (2026-12-06); step 4, soft ground: a wheel sinks by Bekker's relation under its load, the soil caps its grip, its rut is a resistance, the ruts are a layer of the running world that a kept run leaves in the document and the ground queries and the renderer read, and the self-aligning moment is read (2026-12-06); vehicle dynamics step 8, a steering that is a state the tyres' self-aligning moment moves when the driver lets go, and a handbrake turn (2026-12-09); a wet surface that dries: the ground's `wetness` follows the rain at the world's rates while it plays, and every tyre reads it (2026-12-09); a character picks up, charges and throws a body (2026-12-05); any entity can belong to another and the tick carries a mover's children: `entity.add` below a `parent`, `entity.attach`, `entity.detach` (2026-12-08); step 9, performance and limits: the counts of a tick in `sim.state`'s `work`, the budget measured, the caps (2026-12-06); step 10, the documents (2026-12-06); the vehicle sprint (2026-12-08): a heavy 4x4 as data drives and turns within its oracles, and a player drives it from the window (the driving keys, seats with doors, a seat's eye and the vehicle's orbit as cameras, a dashboard on the built-in HUD (since the same day over a picture whose camera follows the vehicle too: `view.render`'s `hud` shows the seated character's), and since the follow-up of the same day a seated pose made from the skeleton and the seat's eye as the simulation's); a vehicle takes hits by zone, with armour from data, a flat tyre, a dead engine, a leaking tank and `vehicle.repair` (2026-12-08); a seat's `weapons` says whether the one in it may use the weapon it carries of its own (2026-12-09); a body's `centre_of_mass_offset_m` moves its centre of mass, and so a vehicle's, to tune its pitch under braking, its dive measured against the springs' closed form while the car rolls (2026-12-09); tracks, step 1: a `tracks` block, two bands over road wheels with a grip law of their own (Coulomb friction over a shear displacement), skid steering as a speed difference between the bands, the brakes on the sprockets, and the oracles on firm ground: pressure, no pivot under three quarters of `mu W L / 4`, a straight line, a skid turn at speed, a 20 degree slope held and a 30 degree climbed or refused, and a pinned wasm scene (2026-12-22) | vehicle dynamics step 5, a game that shows it: Ridgeback Run, one lap on gravel, grass and mud, dry and in the rain, its laps bit-exact natively and as wasm (2026-12-08); the rest of step 8 as the example games ask for it |
| M5 Gameplay and scripts | expressions, event scripts (step 2), inventories, ballistics, treatment and healing (2026-12-05; the time to get an item out of its slot before it is used, 2026-12-09; ischaemia, the cost of a tourniquet left on, and reperfusion, the cost of taking it off after hours, 2026-12-11) done | rules a pack writes as scripts (reviving a character that is down done 2026-12-05) |
| M6 Characters and animation | skinning, poses, clips, weapon slots, foot IK on uneven ground (2026-12-05), state machines step 1 (the locomotion graph as data), the glTF import guarantees (2026-12-05; an emissive texture and the file's tangents 2026-12-06) and retargeted mocap as a recipe beside a model, with `anim.import`, `anim.list`, `anim.get` and `anim.check` (2026-12-06) and a planted foot pinned by the leg on a capture of other proportions (`anim.import`, 2026-12-07), and the `name` of a recipe renaming the clip of a clip file (2026-12-11) built; the commands that play a clip by name, `anim.play`, `anim.stop` and `anim.playing`, a layer over the locomotion on the simulation's clock (2026-12-07), and the carried weapon's frame following the stance (2026-12-08); what a character down and alive looks like, a breath and now and then a small movement made from the skeleton with a dead body lying still, and getting up over 1.5 s after a revive from the tick the simulation keeps out of every hash (2026-12-09, `design/animation.md`, *Down and alive, and getting up*); getting up from a pack's clip named `get_up` or `get_up_supine`, with its moments `interruptible_s` and `weight_bearing_s` read from the file or its recipe, played on the picture's clock from the tick it came up and cut by what the character does, the engine's own 1.5 s swing as the fallback to the bit (2026-12-11, *Getting up from a clip*); a character carrying a body shows the carry pose its `body` names, one hand or both, each wrist on the body where the simulation holds it, over its walk, run and crouch (2026-12-19, `body.carry`, *Carrying a body* in `design/characters.md`), the two hands gripping the body's sides with the palms facing each other and the fingers forward, a narrow body held from under (2026-12-20); a weapon that says where each hand holds it and how the fingers close, and a reload the body plays by a clip the weapon names, over whatever the legs do and with the magazine in the hand (2026-12-23, `design/held-weapon.md`); a character that is down is met by rounds, queries and the physics where it is drawn, on its side (2026-12-25, `decisions.md`) | a capture under a licence the engine may ship for the default character's clips (open in `decisions.md`), a get-up clip among them; death in two steps, designed 2026-12-25 (`design/death.md`): **deathfall** (its simulation built 2026-12-25 and proven 2026-12-26 behind `character.collapse`: the fall chosen, the body stopped by walls, railings and doors, over edges and on slopes, natively and in wasm to the bit, down for everything from the first tick; its picture built 2026-12-26, following the record with the eye in the box; its network built 2026-12-27: the server alone decides a fall, a client's simulation makes none and shows the server's on its own clock, the frame in the replica while the body moves and the fall and its rest pose once each over the reliable channel, 319 bytes a second a falling body and nothing at rest, proven over the loopback at 0 %, 10 % and 150 ms and across rollbacks), a fall clip chosen by stance, hit direction and movement with a fall made from the skeleton where a pack has none, and a corpse that stops at walls, railings and doors, slides off edges and lies on the slope; then **ragdoll**, jointed parts that start from the clip, carry the body's momentum and come to rest, with a cap on how many run |
| M7 Navigation and AI | mesh, paths, steering, avoidance, the AI numbers, off-mesh links and avoidance for patrols, teams that act together (2026-12-05), concealment as cover and patrols that follow their alertness (2026-12-05), behaviours on the state-machine format (state machines step 2, 2026-12-05), swimming, doors that open, close by themselves or behind a behaviour, and a key holder that unlocks (2026-12-05), a peek long enough to fire from cover, cover that hides the eyes too, guards that keep their posts and leaders without a behaviour (2026-12-06), a team bounding through cover in depth, a holder finishing its bound, nobody firing over a crossing comrade and a candidate of `query.cover` that says which shape protects (2026-12-07), a character held back by what the mesh does not know says so and gets round it (2026-12-06), contact as an event, a leader that waits, a stance from alertness and formations (2026-12-08), a hedge as a wall and a fallen trunk as cover (2026-12-08), crouching behind a low wall and a stance from alertness for a guard (2026-12-11), a bound along the relief where there is no cover (2026-12-11), reporting what was seen in words (2026-12-11), a contact reported again when it changed (2026-12-11) and what a held character costs a tick, counted and bounded (2026-12-22) built | |
| M8 Audio | five steps built (step 5 2026-12-05: flyby, step surfaces, ambience, arrival times), the echo of a commanded sound (`sound.emit`, 2026-12-05); a pack's sound files through the layered catalog, an export carrying every pack's sounds, and an ambience layer's volume and low-pass per environment (2026-12-06), the engines and tyres of vehicles by rpm, load, ground and speed (2026-12-08, `design/sound.md`, *Engines*), and the tools and the actuators of a machine by the soil cut, the volume that leaves, the speed and the load (2026-12-21, `design/sound.md`, *Tools and actuators*) done | |
| M9 Many players | the model decided; steps 1 to 4 and 6 to 10 of ten built and the native half of step 5: the replication core, the session over it, a client's world, prediction, a headless server and client over WebSocket, rights and game masters, late join, return, epochs and the interest hash, events and lag compensation, the spatial grid, the networked example Hearthward played to its end headless, in one process and over sockets (2026-12-09, `design/networking.md`), and messages and a seat's role reaching the clients (2026-12-10), a player's readings answering only of what its client holds (2026-12-10), and step 5's rest: the window's `net.host`/`net.join`/`net.leave`/`net.profile`, the page's `?net=` over a WebSocket and `mcp --net` as a seat (2026-12-10), and Hearthward's round played by two joined windows and one that serves and watches, through the window's own code, with a window following a plan (`?plan=`, `--plan`) and the oracles counted at sixty frames a second and at one a second (2026-12-11), and `serve` keeping serving when its standard error is a pipe nobody reads, what it prints there being diagnostics (2026-12-18); and a second mode for small sessions, rollback (2026-12-19, `design/rollback.md`): 2 to 4 peers that exchange input records only, predict the late ones and step again from a snapshot, the hash of every confirmed tick compared, with the host commands `net.open`, `net.join` at a seat, `net.peer.joined`, `net.peer.left`, `net.send` and `net.receive`, the loopback's oracles and the wasm scenario `rollback-seesaw`, and over sockets (2026-12-19): a relay (`serve --relay`) that seats peers and refuses what differs with a sentence, a late join on a snapshot and the confirmed records, a peer that is behind catching up before it plays, the window and the CLI as peers, three peers to one hash over a lossy relay and the seesaw to its pinned hash; the browser's page as a peer (2026-12-19): the page's WebSocket behind the net crate's `Transport`, the join `?relay=ws://host:port/&seat=K&peers=N&name=X` with the same handshake and refusals shown on the page, `?script=` and `?ticks=` as the CLI peer's `--script` and `--ticks`, the seesaw played by a page and a command line peer in headless Chromium to the same pinned hash, and a page joining late on the head's hash (`design/rollback.md`, *As built: the page as a peer*); and the first game on the peer mode, Kindle Isle (2026-12-19, `examples/kindle-isle`): two windows made peers by the start menu's own buttons, two headless agents over a lossy relay to the hash of one session, the wasm scenario `kindle-isle-round`, and a fumble as a capability of the `throw` block (`drop_on_jump`, `drop_on_bump_mps`); and the pace in the session (2026-12-20, `design/rollback.md`, *As built: the session's pace and the empty record*): `net.open {pace: N}`, 2 by default and 0 for none, by which a peer steps only while no other is more than N ticks behind, on the CLI (`join --pace`), in the window and in the page alike; each host says with `sim.step {frame_ticks}` how many ticks of time its frame took, so the peers share one clock; a peer that steps a tick without input gives an empty record for it, a later real record replaces a repeat and rolls back, and `net.state` counts per peer the ticks stepped on a repeat with a sentence to act on; and moved ground and tools in both modes (2026-12-21, `design/networking.md`, *As built: moved ground and tools*): the soil layer's change travels as a difference of samples, reliably and in order with the document, cut to a seat's cells, at most every fifteen ticks and at once for a command, a tool's load in its record, the bytes counted; a dig and a compaction write reach the clients whose cells hold them and their ground is the server's to the bit, and a dig over the peer mode ends on one hash with a late joiner; and a peer's record is what its host gave (2026-12-21, `design/rollback.md`, *As built: a record is what the host gave*): kept as the simulation stores it, so a record given again is no change (the dig's twelve records, where 169 went out), and a look the host did not give is the character's facing when the tick steps, so two peers' dig is the one session's to the hash; and a lost record never parts the peers silently (2026-12-22, `decisions.md`, `design/rollback.md`, *As built*): the rollback a late record asked for outlives a frame the barrier refused (two peers over 120 ms with 5 % loss parted at tick 300 in 330 ticks, seed 1), the window stays 8 ticks, and a record beyond the window and a parting are said at once in `warning`, in `net.state` and as an event to the host; seeds 1 to 8 at 120 ms with 5 % loss and at 200 ms with 10 % loss end on the hash of a lone replay of the log; and sculpted ground in both modes (2026-12-21, `design/networking.md`, *As built: sculpted ground*): a game master's `terrain.sculpt` in a served world reaches every client, whatever its cells, as a difference of the strokes with the recipe under them when it moved, never samples; the clients rebuild the ground and it answers as the server's, a late joiner's from its join edit; looked at at every sync, for a rule may sculpt inside a tick; and a sculpt made by a rule is one hash across rollbacks in the peer mode | Hearthward's stills in a person's browser |
| M10 Interface | HUD and inventory screen done; localisation and accessibility done; menus as data with key bindings and the interface from scripts (variables on the HUD, notices, 2026-12-05) done; the controls' labels and key lists whole at every text size up to 150 % (2026-12-05), a menu's text wrapped and a line that cannot fit a problem of the picture, every menu of the example games whole at 100 % and 150 % in both languages (2026-12-05) done; pack fonts, the body's and the titles', checked whole with per-glyph fallback (2026-12-06) done; a container inside a container folded on the inventory screen, unfolded on a press (2026-12-06) done; a column that does not fit scrolls by blocks, a button's label wraps, a text cut at the foot says how many lines are left, and a menu's `saves` item with Save and Load buttons as data (2026-12-06) done; a pane's scroll on the inventory screen kept to its own list and the rows the pane shows, one rule for `ui.act`, the wheel and the picture (2026-12-08) done; a slot the layout draws in a box scrolls its own list, with signs of what it leaves out, and a stack splits on the screen through a count entry into `inventory.move {who, item, count}` without `to` (2026-12-08) done; menus with clear feedback (hover, pressed, focus ring, busy, result lines, confirms, notices, cues, fades) and styles as data, asked for on 2026-12-22 (2026-12-22) done |
| M11 Mods and distribution | format versions of every reader and every listed example exported in the release (2026-12-05), a game's own assets, the engine's AppImage and `cargo xtask export` (web, linux, windows) done; a Windows build on a runner with its linker in the release workflow (2026-12-06; untested until a release ran it); a bundle carries the game's languages (2026-12-11: beside the world file for the Web, named in the marker, and a world file speaks those of the pack it finds) and its HUD profiles and menus (2026-12-16: `hud/<id>.json` and `menus/<id>.json` beside the world file, the profiles and the default in the manifest there, both named in the marker; the page and a window of the file draw the game's own interface) | the browser place |
### Found by comparing with other engines (2026-12-04)

A comparison of GameCraft with general engines (about 80 features scored must, should or later)
found these gaps, now part of the milestones named:

- **Save and resume a running game** (M2): today a kept world drops what only the simulation
  holds (velocities, timers, what is in flight), and a journal replays only from the start. A
  save of the running state, loaded to the same state hash as the run it came from, and a
  journal that replays from such a save (**done 2026-12-05**). **One root for a save (done
  2026-12-06):** every save of the running game, by slot as by relative `path` (`sim.save`,
  `sim.load`, `sim.saves`), lies in one folder for every host, the open project's
  `saves/<world>/`, else one of the user's data for the open world, an exported game's under
  its pack's id and never in its bundle; the window's quick save is the slot `quick` there
  (`design/save.md`, *The save root*; `decisions.md`). Fixed 2026-12-07: a save of a pack whose
  cards carry a `meta` replays from its save (`replay --from` compared the text of the `meta`,
  which a save does not keep).
- **A game's own assets** (M11): **done 2026-12-04.** A licence record takes any SPDX id, a
  `LicenseRef-` of the game's own, or `proprietary` (whose source may be empty); the record
  stays required for every asset. `asset.credits` keeps its credit lines and lists every other
  licence under `other`. This repository's own records are checked by a test to be CC0-1.0,
  CC-BY-4.0 or OFL-1.1 (`decisions.md`, *A game's own assets*; `design/assets.md`).
- **2D** (*Versatile engine*): cameras as data are done (2026-12-04), including orthographic,
  fixed side and top-down follow views ([world cameras](design/camera.md)). A camera that the
  world places (`fixed`, `follow`, `top_down`) is not turned by the mouse or by a stick's look
  (**done 2026-12-06**): the camera's block says how much look it takes (`look`: `none`, `yaw`
  or `free`, `none` for a placed camera by default; `decisions.md`, 2026-12-06), so a pack no
  longer unbinds `look_x`, `look_y` and `free_look` to keep a fixed view still. Sprites in the
  world and tile maps still need VisionCraft support.
- **Effects** (M3): **done 2026-12-06.** Particles (smoke, dust, sparks, splashes) as data, drawn
  by VisionCraft: an `effect` component (a standing emitter), a material's `effect` (what a hit
  and wheels raise), `effect.emit`/`burst`/`stop`/`clear` while the world plays and
  `query.particles`; the engine keeps runs and never a particle, nothing of it is in the state
  hash, and a window and an offscreen picture of one tick show the same particles
  ([design](design/effects.md)). **The rest done 2026-12-07:** a pack's own named presets
  (`effects.json`, layered by id over the engine's four; `effect.presets`), splashes on water
  (a `splash` event where a round or a landing meets the surface, the burst raised there),
  ricochets (a short burst at the glancing point, along the new way) and the window's old
  emissive impact puffs kept only where no burst draws the hit. **Done 2026-12-08:** a `splash`
  is a trigger event (`{"event": "splash", "who"?, "target"?, "min_speed_mps"?,
  "max_speed_mps"?}`) and, in a world with `sound` settings, a sound by what went in and how
  fast, naming the water's material; a pack gives its sample as the events `splash` and
  `splash.<material>`, the engine ships none ([design](design/sound.md), *The splash*).
- **Debug drawing** (M1, done 2026-12-04): session annotations shown in the window and in
  `view.render`, including optional overlays for raycasts and navigation paths
  ([design](design/debug-draw.md)).
- **State machines as data**: an animation graph (M6) and behaviours as states and transitions
  (M7), both in pack files. **Step 1 done 2026-12-04:** a state machine format and a
  deterministic evaluator in `gamecraft-world`, the locomotion graph in it (a picture to the
  bit with the code graph's), a pack's `graphs/<id>.json` layered by id, a model naming its
  graph, `graph.list`, `graph.get`, `graph.check` and the host's `graph.state`
  (`design/state-machines.md`). **Step 2 done 2026-12-04:** a behaviour's transitions are the
  engine's own graph, a file beside the simulation's code written to the bit as the code always
  decided (888 hashes unchanged), or a pack's that the behaviour's `graph` names; `ai.set
  {graph}`, `ai.inspect` and `graph.state {graph: "behaviour"}` say what it runs
  (`design/state-machines.md`, *A behaviour's graph*). A window answers `graph.state` from its
  own latest frame (done 2026-12-05).
- **Music and a mixer** (M8): **done 2026-12-04.** A world lists buses beside the engine's
  five, ducks and music tracks as data (`audio.bus.*`, `audio.duck*`, `music.add`); the
  session plays and crossfades music on its own clock (`music.play`, `music.stop`,
  `music.state`: in no state hash and no journal, a trigger may run them), the window mixes by
  the buses through Web Audio and its native mixer, and the pause menu has the player's own
  volumes (`audio.player.set`), kept in the player's settings
  (`decisions.md`, *Music is not simulation state*; `design/sound.md`, *Music and the mixer*).
- ~~**Localisation and accessibility** (M10)~~: done 2026-12-04. Text by key in language
  files, a text size, colour-blind palettes and reduced motion for the HUD and the menus
  ([design](design/locale.md)).
- **Exports** (M11): **done 2026-12-04** as `cargo xtask export --project <dir> --world <id>
  --target <web|linux|windows> --out <dir>` (`releasing.md`, *Exporting a game*): one checked
  bundle (a marker that names the game, the credits, only the files the world uses), wrapped
  as a static folder, the AppImage of the game or a zip with `gamecraft.exe`. What was open
  under M11 is built: every example is exported in the release workflow (2026-12-05), and the
  Windows zips are made on a Windows runner with its linker (`build-windows`, 2026-12-06;
  untested until a release ran it).
- **Vehicle dynamics** (M4, the developer, 2026-12-05): vehicles that drive like real ones,
  with the body still rigid. Our own wheel model at a faster substep inside the tick, so springs
  and dampers take real numbers (bump and rebound, bump stops, anti-roll bars); tyres that hold
  air, deflect under a landing and strike the rim when soft; tyre forces from slip ratio and slip
  angle with grip per surface; an engine, a clutch, gears, differentials that lock and four-wheel
  drive; soft ground in which a wheel sinks, leaves ruts and gets stuck. Five steps, the last an
  example game: `design/vehicle-dynamics.md`. Bodies that deform: *Cars that crumple* below.
  **Step 1, suspension and tyres that hold air, is done (2026-12-04)**: our own wheel model stepped eight times in a tick, springs and dampers
  with real numbers behind a fence that refuses by name, bump stops, anti-roll bars, the wheel's
  mass, tyres as springs of air that squash by their pressure and strike the rim when soft, a
  body that holds still at rest to the bit, the library's ray-cast controller retired, and the
  oracles of `design/vehicle-dynamics.md` (*As built*) in tests, in the engine's commands and in
  the `vehicle-suspension-drop` scene, equal natively and in wasm.
  **Step 2, tyre forces from slip, is done (2026-12-04)**: each wheel's spin and stored slip
  as state, the lengthways and sideways force from the Magic Formula of the literature at the
  tyre's load (six numbers a direction, any wheel's, refused by name), combined slip on the
  friction ellipse, a relaxation length and damping so that a parked car is bit-identical and
  holds on a hill, the library's grip retired, the slip and the forces read by `vehicle.inspect`
  and `sim.state`, and the oracles in tests (`design/vehicle-dynamics.md`, *Step 2*, *As
  built*), the four scenes with a car re-pinned natively and in wasm; **grip per surface**
  (2026-12-04): the world's `surfaces` table by the name of a material, the engine's for
  asphalt to ice, wet under rain, read by every wheel. Open of it: none: ~~the limit circle~~ (an
  oracle since 2026-12-09: on ice the car ends at its tyres' circle within 1 per cent and a
  stop in a turn stays inside it; on asphalt it lifts its inside wheels at 0.88 g, where the
  closed form puts the lift, within 4 per cent. The oracle found the step moving 1.42 times
  the load a turn moves, and what caused it (the struts were stepped before the tyres' grip
  was known; fixed 2026-12-10); `design/vehicle-dynamics.md`, *Step 2*, *As built*); a
  wet surface that dries is done (2026-12-09, below). Steps 3 and 4 are done (2026-12-06:
  the M4 row above).
  **Vehicle dynamics step 8, the steering's own state and the handbrake turn, is done
  (2026-12-09)**: the two items step 2 left open. With a `steering` block, `steer` 0 lets the
  steering go and the self-aligning moment of its tyres (`pneumatic_trail_m`, a wheel's field)
  brings it back towards straight as the vehicle rolls, against the block's `inertia_kg_m2`
  and `damping_nm_s`; a wheel the handbrake holds slides as a whole, so a car at speed swings
  its tail; no pinned hash moves; the scene `handbrake-turn` pins it natively and in wasm
  (`design/vehicle-dynamics.md`, *Step 8*).
  **The parking brake is done (2026-12-22)**, for Spoilbank's excavator that turned under its
  own swings once its driver got out: a `parking_brake` flag of the `brakes` block, on unless
  written off; the brake comes on when the last driver leaves a vehicle that stands still and
  the step holds the vehicle where it is, on a slope and under the swing of an arm over it;
  it goes with a driver's throttle or the handbrake, and `vehicle.park` sets it; in the state
  hash under its own mark, so no pinned hash moves (`design/vehicle-dynamics.md`, *The
  parking brake*). **It holds only while its tyres can (2026-12-22)**: over what its locked
  tyres give, on a steep slope or on ice, a parked vehicle slides on its locked wheels at the
  speed of a handbrake slide and is held again where it stops
  (`design/vehicle-dynamics.md`, *The slide of a parked vehicle*). **A braked tyre holds its
  place (2026-12-23)**: a vehicle on its brakes stands on its tyres alone, whatever it weighs,
  gives under a swing over it and comes back, and the parking brake no longer puts it back at
  every tick (`design/vehicle-dynamics.md`, *A braked tyre holds its place*). **A machine
  swings a full bucket and stands (2026-12-24)**: the ground no longer throws a machine that
  tips onto its bucket, and a slewing ring stops at its order on tyres that reckon with what
  they move (`design/vehicle-dynamics.md`, *What a push moves*).
  **A wet surface that dries is done (2026-12-09)**: the `wetness` of the ground, one number
  of the world's environment that every wheel's grip reads in place of the rain, stepped on
  the fixed tick towards the rain at a wetting and a drying rate (the world's data; a minute
  to soak, ten minutes to dry); a world loads as wet as it rains, a change of rain while it
  plays is followed over time, and the wetness is in the state hash only while the ground is
  not as wet as the rain; `environment.set` takes the wetness and the rates, `sim.state`,
  `world.inspect` and `gm.overview` say it; the oracles in tests and the scene
  `surface-dries` natively and in wasm (`design/vehicle-dynamics.md`, *Step 2*, *As built*
  of that date; `decisions.md`).
  **Step 5, a game that shows it, is done (2026-12-08)**: Ridgeback Run
  (`examples/ridgeback-run`, example 4), a time trial whose car is these four steps as they
  are, on three of the engine's surfaces, dry and in the rain; what it asked of the engine is
  in `design/vehicle-dynamics.md`, *Step 5*.
- **Many players** (M9): decided 2026-12-09 for replicating state by relevancy under an
  authoritative server, with prediction of what a player plays; lockstep and rollback of the
  whole world, which the engine's determinism makes possible, do not reach the target's scale
  (`decisions.md`). For small sessions, 2 to 4 peers, the second mode with rollback was decided
  and built headless on 2026-12-19 (`design/rollback.md`), and over sockets the same day: a
relay that seats the peers, the handshake, a late join over the records of the confirmed
ticks, and the window and the CLI driving it as they drive the server mode. The page in the
browser is a peer of it since the same day: its WebSocket is the transport, the join is a
page's address, and a page and a command line peer play the seesaw to its pinned hash in
headless Chromium (`design/rollback.md`, *As built: the page as a peer*). batch22 (2026-12-19)
merged that page with the mode's first game, Kindle Isle: its two windows are peers over the
same `PeerSession` on every target, at a relay told the world with `serve --relay --world`.
Since 2026-12-20 the pace is the session's (`net.open {pace: N}`, 2 by default), not the CLI's:
each host says with `sim.step {frame_ticks}` how many ticks of time its frame took, so the peers
share one clock, and a peer that steps a tick without input gives an empty record for it
(`design/rollback.md`, *As built: the session's pace and the empty record*). batch24 (2026-12-20)
merged the pace with Kindle Isle's Host and Join screens (the players' names, the host's relay
address), the seats a kept world keeps and a vehicle's wear and flat tyres (M4, below), and
Spoilbank's roadmap item (12, under *Versatile engine*). Since 2026-12-21 the window tells the
first warning of each session of peers it is in, also after one that ended with its warning on
(batch24's observation; `tests/peer_warning.rs`). Since 2026-12-21 a peer that joins a round
whose scripts change the world late replays to the opener's hash: the replay steps its ticks
nested, as a step's do, so the gate of the session does not refuse what a tick's scripts emit
(`design/rollback.md`, *A late join*; Kindle Isle's late join stood on another hash from the
first tick its judge was due, `apps/gamecraft/tests/kindle_late.rs`). The same day's audit of
every path that steps a tick found no other one outside a command, and both funnels of the
engine, a tick stepped and triggers fired, refuse to run there with a sentence that names the
path and the depth (`design/rollback.md`, *Every tick steps inside a command*).
2026-12-21:
`relay_page`'s hold test gives its frames in real time; the 120 frames it gave after the long
one stood for a frame or two and passed in 26 ms on a fast desktop, before the peer's packets
it waited for came (5 of 5 failed there, on main too).

## M0: Foundation (done 2026-11-18)

One path works end to end, from the command line and over MCP: a command edits the world, the
simulation steps it deterministically, commands change the world while it runs, a picture is
drawn with VisionCraft's renderer.

| Part | Status |
|---|---|
| Workspace, rules, layers, CI (`cargo xtask layers`, `wasm`, `ci`) | done 2026-11-18; the wasm step covers the window app since 2026-11-28 (its page is wasm-only code); CI guards the lockfile since 2026-12-04; a release is quicker since 2026-12-05 (the binaries and the games built beside the gate, twelve GPU shards balanced by measured times, a push cancelling the ci run it supersedes; `decisions.md`); the three heaviest picture test files are split by subject since 2026-12-06 (no picture binary over 25 minutes by weight; `skinned_clips`, the last, runs its clock without drawing since 2026-12-07; since that evening the picture tests draw only what they look at and their renderers are made for stills, a picture having been a pipeline compile, and their weights are counted with `GAMECRAFT_PICTURE_LOG`: the total went from 46 037 s to 14 873 s, `decisions.md`); `debug_assert!` and its `eq` and `ne` variants are kept out of every crate, tests included, by clippy's `disallowed_macros` since 2026-12-21: they panic in every debug build, so the seven that stood in non-test code became errors to return, comments on what is true by construction, or tests (`AGENTS.md`, *Never crash*) |
| `gamecraft-math`: portable maths, seeded randomness, noise, state hash | done 2026-11-18 |
| `gamecraft-world`: the document, its JSON format, validation, the height field, the sun | done 2026-11-18 |
| `gamecraft-sim`: fixed step, input, a character that walks, falls and is stopped by solids; taking over a changed world between ticks | done 2026-11-18 |
| `gamecraft-engine`: session, command specs, world commands on the document and on a running world, queries, undo, play commands | done 2026-11-18; `edit.undo` and `edit.redo` are the engine's own commands since 2026-12-11, with `steps`, and the answer names the commands that went (`edit_cmds.rs`); `side.relation` sets how two sides stand to each other since 2026-12-19, on the document and on a running world (`side_cmds.rs`) |
| `gamecraft-render`: terrain, shapes, plants, sky and weather through VisionCraft; PNG out | done 2026-11-18 |
| `gamecraft-automation`: JSON lines, MCP, host commands (`file.*`, `view.render`; `edit.undo` and `edit.redo` were host commands until they moved into the engine, 2026-12-11) | done 2026-11-18 |
| `gamecraft-cli`: `run`, `play`, `info`, `render`, `commands`, `new`, `serve`, `mcp` (`docs/guide/command-line.md`) | done 2026-11-18 |
| `docs/agent.md` with a worked example that a test runs | done 2026-11-18 |

**Done when:** an agent with only the MCP server builds a small valley with trees and a
character, walks the character across it by input, drops a wall in its way while it walks, reads
its position and the state hash, gets the same hash on a second run, and looks at a picture of
the result.

## Prototypes: two small games that test the engine

The developer wants the engine's reach tested early with two games, built as packs outside the
engine's crates (`examples/`), each playable by an agent over MCP and checked by a state hash.
They run alongside the milestones and pull work forward where they need it.

- **P1, something simple and of our own.** *Lantern*: at night in a small valley, a character
  carries the only light and must find and light a handful of beacons before the mist closes
  in; a game master (the agent) moves the mist and the wind. It needs only what M0 and M2
  give: terrain, weather, a character, zones, objectives, triggers. No weapon, no enemy.
- **P2, a skirmish.** A small map, one rifle, a few enemies that patrol and react. It needs
  projectiles as a mechanism of the engine: gravity, drag, and the wind and weather of the
  world acting on the flight (rain and mist shorten sight, wind bends the shot), hits on
  shapes and characters, health as data of a pack, enemies moved by routes and simple
  behaviour. The rifle, its cartridge and the enemies are things of the pack.

Status: the scenario mechanism of P1 (zones, interaction, variables, objectives, triggers whose
actions are commands, messages; `docs/design/scenarios.md`) is done 2026-11-18, with a miniature
of Lantern as its test (`crates/gamecraft-engine/tests/lantern.rs`). Lights are drawn since 2026-11-18.

The mechanisms of P2 (projectiles with G7 drag, air density and wind; health; sight reduced by
night, mist and rain; hearing; patrol and engage behaviour; `docs/design/ballistics.md`) are done
2026-11-18, with a miniature skirmish as their test (`crates/gamecraft-engine/tests/skirmish.rs`).
Tracers, impacts, downed characters, a crosshair and firing with the mouse are drawn since
2026-11-19 (live frames; not yet in `view.render` pictures).

Both games exist as `examples/lantern` and `examples/skirmish` (2026-11-18): built only with
commands (`build.json`), won by a scripted player (`playthrough.json`) with pinned hashes.
What they found awkward in the engine, and what follows from it:

- `sim.input {face}` turned once instead of tracking the point: now a held facing, also of an
  entity (`face_entity`), done 2026-11-19.
- Messages were static text and trigger conditions read only variables: `{var:name}`,
  `{who}`, `{target}` in trigger messages and `{objective, status}` conditions, done 2026-11-19.
- No way to ask for a ballistic aim: `query.aim`, flown with the simulation's own model, done
  2026-11-19.
- Scatter could not keep areas clear: `exclude` circles, done 2026-11-19 (names were already
  numbered).
- Scripts cannot react (a player script is a fixed list): scripting, M5. Triggers compute
  since 2026-11-29 (`design/scenarios.md`, *Expressions*); statements are step 2.
- Characters get stuck on solids without waypoints: navigation. A path is `nav.path` since
  2026-11-28 (roadmap item 4 of the large maps), and `gm.order {path: "nav"}` walks it (M7).

**Done when:** an agent plays each from start to finish over MCP, a second run gives the same
state hash, and a picture of each exists.

## M1: Walk (in progress)

Done 2026-11-18: `apps/gamecraft`, the window on winit and wgpu, native and in the browser
(Trunk), with a fixed-step loop and interpolated display, keyboard and mouse to input records,
first- and third-person cameras, lights drawn, and `--stdin` so an agent drives the window a
person watches; a headless Chromium smoke test walks in the browser. Gamepads since 2026-11-19 (in the browser always; natively behind the feature `native-gamepad`,
which needs the system's libudev development files). The hash is proven equal natively and in wasm (`cargo xtask wasm-hash`, 20 scenarios, in CI)
since 2026-11-19. The smoke test runs in CI since 2026-11-27 (the `browser-smoke` job: a Trunk build walked in headless Chrome on SwiftShader, its two pictures kept).
The control channel since 2026-11-28: `gamecraft --control PATH` (a Unix domain
socket that takes the control protocol between two frames, as `--stdin` does, and wakes for a line
when the window is hidden), `view.screenshot` (the window's frame, for any agent at the window) and
`gamecraft-cli mcp --bridge PATH` (the MCP tools on the window's session); a headless integration
test drives the socket through the window's own code path and replays its journal to the window's
hash. Open: a real native window tried by a person, by hand with the bridge.

The canvas keeps the window's size since 2026-11-27: a resize that arrives before the GPU exists is kept and given to
it when it does, and every frame compares the surface with the window's size (`Screen` in
`apps/gamecraft/src/app.rs`). Before, about half the browser runs stayed at 1×1 and showed one stretched pixel, which
failed the `browser-smoke` job.

The window's lines on standard error go through `say!` (`apps/gamecraft/src/diag.rs`) since 2026-12-18: `eprintln!` panics when the write fails, so a window whose standard error was a pipe nobody reads died on its first line with exit 101, an option it did not know or a world it could not open. Now the line is let go; the usage and the version, on a standard output a shell stopped reading, end with 1 and the error told instead of a panic in `println!`; and `apps/gamecraft/tests/stderr_pipe.rs` starts the program with such a pipe, so every write fails on every machine alike.


A person and an agent are in the same world, in a window and in the browser.

- `apps/gamecraft`: the window on wgpu, native and `wasm32-unknown-unknown`, with the game loop
  (fixed simulation step, interpolated display).
- Input devices mapped to input records: keyboard and mouse first, then gamepad.
- First-person and third-person cameras that follow a character.
- The control channel: an agent drives the window the developer is watching
  (`gamecraft-cli mcp --bridge`), and takes its screenshot. Done 2026-11-28.
- The state hash proven equal natively and in wasm, in CI.
- A browser smoke test in headless Chromium, in CI.

**Done when:** the M0 valley is walked with the keyboard in Chromium, and an agent changes the
world over MCP while the developer walks in it.

## M2: Direct (done 2026-11-28)

Done 2026-11-19: the journal (every command and input of a session with its tick and hash;
`journal.get`, `journal.save`, `gamecraft-cli play --journal` and `replay --check` that names the
tick where a run diverges) and prefabs (describe once, place many, with overrides and children;
`prefab.spawn` works on a running world). Done earlier for P1 and P2: zones, objectives,
triggers, characters that patrol and engage. Done 2026-11-19: the game master's tools
(`gm.overview`, `gm.sight`, `gm.order` for one character or a squad by tag, messages to a tag,
the MCP prompt `direct_scenario` and `docs/guide/game-master.md` with ten moves that a test runs),
and a scripted game master who directs the skirmish into a loss for the player, saved as a
journal that replays to the same hash. Done 2026-11-27: the window tells the player it follows only
the messages addressed to it (to it, to a tag it has, or to everyone); the journal and
`gm.overview` keep them all.

Done 2026-11-28, the two gaps of the audit: timers as scenario data (`timer.add`,
`timer.start`, `timer.stop`, a `timer` event for triggers, the countdown in the state hash and
the journal) and `gm.order` with a formation (line, wedge, column; each character gets the place
of its slot around the point, or around every point of a patrol's route). And the done-when as a
test: `examples/gm-scenario`, a scripted game master that places twelve characters in two squads
and moves them in a wedge and a column, opens and closes objectives as a walking player reaches
their zones (a trigger starts a timer, another stops it), turns the weather, speaks to the player
and takes a character over; its journal replays to the same hash
(`apps/gamecraft-cli/tests/m2_done`). Open, for later milestones: a squad ordered in a formation
arrives in shape but does not march locked together on the way (navigation, M7).

Done 2026-12-16, the steering half of "the game master's mode does not feel finished yet"
(`guide/game-master.md`): orders that wait (`gm.order {queue: true}`, a queue in the behaviour
that the engine advances when a move arrived), `gm.waypoint` (shift or take off one order),
`gm.group` (a group as tags, with the formation and the stance it keeps), and in the window:
Shift queues, the waypoints of the selection drawn as one chain a group, dragged and taken off
with the mouse, groups made with a key and seen as one mark from high up, an inspector and a
world panel as rows that change through commands, drawn in the picture. Since card 4 of the
game master's screen (below) the inspector renames and is a panel of controls a row of which is
clicked; it says how many rounds a magazine holds when it is full, not how many are in it. Open:
a hold for a time and "get in the vehicle" as queued orders, the live round count of a magazine.

Designed 2026-12-18, the visual half of the same wish (`design/game-master-ui.md`; of its five
cards, all five are built: 1, the frame, and 2, the badges, 2026-12-18: the strips, the chips,
the journal line and the left panels as rows, and the badges over the characters in view that
stay out of the screen's rectangles; 3, the orders, is built, 2026-12-18: `query.plan` answers
what an order would do without doing it, the order bar springs from a held right button, the
preview draws the places and the ways with a refused place in the warning role and its reason at
the cursor, waypoints carry numbers and chevrons, the cursor card names a character under its
badge, and the `gm_badges` action and its chip hide the badges while the strip counts those not
marked; 4, the controls, is built, 2026-12-18: the inspector and the world panel as controls
with a focus ring (a slider dragged sends one command when let go, a field typed into silences
the mode's keys, the keys panel scrolls), and the rest of card 4, 2026-12-19: the head of the
left panel (the panels as segments with their keys, the open one lit), the selection's queue as
rows with a cross that takes an order off, the sides panel, quick moves from a pack's
`menus/game-master.json` (the Skirmish example gives noon and storm) and the foot line; 5,
Placing, is built, 2026-12-18: `prefab.picture`, the catalog as tiles with the pictures the
window draws of them, the ghost's bold front third and arrowhead, and the reason a place is
refused at the cursor): the screen as data the mode lays out and the renderer paints, two
strips, chips and a journal line at the edges, panels with controls at the left, the world clear
in the middle; badges over every character that read from 25 m and from 150 m up (side, order
state, health, group); an order bar at the cursor on a held right button, the formation and its
ways previewed before the click (`query.plan`, new); the inspector and the world panel as
sliders, segmented controls, buttons and a dial, each with its key; a catalog of tiles with a
picture the engine renders (`prefab.picture`, new), a ghost whose heading reads from the side,
and the reason a place is refused at the cursor. The panels are grown from
`gamecraft_render::panel`, not from the menu system's layout. In five cards, in that file's
*The steps*. Card 5, Placing (2026-12-18): `prefab.picture` (the engine describes a prefab alone on a plate, a host with a
renderer draws it, the window on a stills renderer of its own, one tile a frame, kept by prefab
and content hash), the catalog as tiles with those pictures and the glyph of a kind until they
are there, the ghost's bold front third and arrowhead (a box: its turned rectangle), no post, the
height and the heading in a cursor card, and from the moment the ghost is red the reason at the
cursor (`gm.place.blocked`) with the blocker's footprint ringed; stills in `gm_placing_pictures`.
The five cards met in batch18 (2026-12-18) with `edit.undo` and `edit.redo` as the engine's own
commands (above): every take-back of the window, Z, Y and the chips, sends them by id, also in
play once the mode's own edits are gone, where the engine refuses them and the journal line says
in the player's words that a control's change is not taken back while the world plays
(`gm.take_back.playing`); while the order bar is open its keys are the bar's before the panels',
and while the catalog is shown its search takes them. batch19 (2026-12-19) merged the rest of
card 4 (`feat/gm-panels`: the head of the left panel, the queue rows, the sides panel, the
quick moves and the foot line) and fixed what its review found: the left panel scrolls when its
rows do not fit, by the wheel over it and with the focus ring, so that an inspector with a
queue keeps Stance and Group reachable; the head's buttons are as tall as the band's chips and
stand apart; and a relation of two sides names both with their swatches, shortly where the
pair is long, and is never cut. Since 2026-12-19 how two sides stand to each other is data of
the world (`sides`, `side.relation`, `design/ai.md`, *Sides*), and the relation rows of the
sides panel are segmented controls that send the command, on a running world too. batch20
(2026-12-19) merged that (`feat/side-relations`) with the rollback peer mode
(`design/rollback.md`), and fixed what the review of the first found: a relation row is the
pair again, each a swatch and its name, with the segmented control under it, and its chips are
smaller than a segmented control's, so that the three share one line at 960 x 540 and at
640 x 360. Since 2026-12-19 (`feat/gm-readouts`) no word of the screen is cut: every row is
measured with the fonts that draw it (the renderer's measure, handed to the mode by the window
as the menus'), so a readout wraps onto a second line, a value goes under its label where the
two do not fit, a segmented control stacks its chips where they do not share a line, and
nothing is drawn under nine pixels at 640 x 360 (the relation chips were 7.2); the foot line
shows whole sentences and, under the pointer, takes up to three lines off the rows; the
inspector's entity line, the queue's orders and the empty inspector's hint are whole in nl-BE
too, and a test paints every state of the screen in both languages at 960 x 540, 640 x 360 and
200 % to say so. batch21 (2026-12-19) merged it, with the rollback peer mode over sockets
(`design/rollback.md`, *As built over sockets*), and dated the lines above on the day that
screen was built.

Scenarios, and the game master who steers them.

- The journal: every command and input of a session with its tick, so a directed session is
  saved, replayed to the same state hash and bisected.
- Prefabs: an entity described once and placed many times, with overrides; `prefab.spawn` on a
  running world.
- Scenario data in the world: zones, objectives, timers and triggers whose actions are commands.
- Characters that move without a player: follow a route, go to a place, keep a formation.
- The game master's view: commands to list what is happening (who is where, which objectives
  are open), to take over and release a character, to speak to players.
- An agent as game master: an MCP prompt that briefs it on a scenario, and a guide.

**Done when:** an agent runs a scenario for a walking player: it places and moves a dozen
characters, opens and closes objectives as the player reaches them, changes the weather, and
the saved journal replays to the same hash.

## M3: World (in progress)

Done 2026-11-19: projects and packs as directories (`docs/design/projects.md`): a manifest,
worlds split into layer files with one entity per line, prefab files, packs layered by id so a
mod changes a game, saves that write each change back to the file it came from (and edits to a
dependency into the mod), `project.*` commands and `gamecraft-cli project`, and the Turso index
with read-only SQL (`project.query`). Example: `examples/skirmish/project` and the mod
`examples/skirmish-night-mod`. Terrain editing (2026-11-19): sculpting (raise, lower,
flatten, smooth, ramp, noise) and painted material layers with slope and height rules, as edits
over the recipe that rebuild only the tiles they touch, a binary tile cache in projects, terrains
of 4 km at 2 m (built in about 2 s, a crater in 45 ms). Large worlds (2026-11-23): a prefab
instance's children are derived data in the `.gamecraft` file (only changed or removed children
are written; prefabs inside prefabs), the world-file cap is a host setting (512 MiB default),
and a project's layers can be split into spatial cells (`cell_size_m`, `project.cells`,
`project.open {cells}`), and a world file loads from a cooked binary cache when it is current.
Roads (2026-11-23): a `road` component (a polyline with a width) whose surface is draped on
the terrain's triangles, junctions ordered by a tier so no two surfaces are coplanar, drawn per
terrain chunk, hit by rays, lines of sight and projectiles with the road's id (`road.add`,
`road.set`; `decisions.md`, *Roads are a component*); since 2026-11-27 drawn with a `material`
(images of the pack in tiles) and `wear` (`decisions.md`, *A road's material is images of the
pack in tiles*). Flattening under a road (2026-11-28): a road with `flatten` levels the ground
across its width and blends back over a shoulder, a layer derived over the terrain's own field
and rebuilt tile by tile, bit for bit the whole build (`road.add`, `road.set {flatten}`;
`decisions.md`, *A road can level the ground under it*). Open: streaming cells near the viewer
(step 2, below), derived children in layer files, cooking projects. After the
flattening (2026-12-07), done: junction patches where three or more roads meet, cut and fill
balanced along a road, a retaining wall at a deep cut, and the shoulder painted as dirt by the
flattening itself. Where three or more flattening roads meet the ground is one level patch,
found from the roads and drawn with the look of the road on top; `flatten.profile = "balanced"`
gives a road the window mean of the ground under `max_grade`, as much cut as filled;
`flatten.wall` keeps the ground beside a deep cut or a high fill with a wall, solid in the
simulation; `flatten.shoulder_layer` paints the shoulder (`query.road_junctions`,
`query.road_walls`, `query.road_profile`; done 2026-12-07, the wall set back from the road's
edge 2026-12-08; `design/roads.md`; `decisions.md`, 2026-12-07).
Streaming cells near the viewer, step 1 (2026-12-10): the simulation stays authoritative over
the whole document (a state hash never depends on where a viewer stands), and streaming decides
what a host keeps drawn and resident. The rule is `gamecraft-project`'s, beside the cells it
names: a cell enters within a radius of the view and leaves only beyond a band past it, nearest
first (ties by x, then z), a live frame bringing in a budget of cells and a picture every one
within the radius. The renderer draws a view of the world holding only the entities (plants
are entities) of the resident cells and only the terrain chunks they touch, from the command
line's pictures and the window; the followed character, the environment, the lights, the sea
and the endless ground stay whole; `view.streaming` sets and reports it, and a small project's
picture is the same streamed and not. Since 2026-12-11 the scene is built in parts: a cell that
enters adds its own (the items of the entities that stand in it and the terrain chunks it
touches), a cell that leaves drops it, what moves or is whole over the view is built again at
each change, and a live frame's budget is in bytes (`budget_bytes`), counted before anything is
uploaded; the report says what the last change cost. Since 2026-12-21 what is whole over the
view (a vehicle with wheels, a character that walks, whatever has a cable) draws every look of
its entities from the list a cell's part draws with, so none is lost between the two: until
then a vehicle drawn by a shape had wheels and no body in a streamed picture, and a walking
character no lamp. Also 2026-12-11, step 2: a project split
in cells opens from the cells round a view (`project.open` with `near`): their files are read
first, nearest first, and loaded, so that a picture is drawn without reading the rest of the
world; before any other command the rest is read and the project is whole, with the world a
whole open gives, and it saves (a save round trip is byte-identical to a whole open, and the
pinned state hash of the opened town holds); nothing but a picture runs on the part, and a
picture names no entity by id until the rest is read. Also 2026-12-11, a network client's
resident set: a client's document is a view of the cells round its view points, by the
streamer's rule, over what the server sends (the records of a cell come with the cell and go
with it, an edit is cut to the cells, and a seat that looked at nothing holds everything until
its first view); relevancy and residency are checked to agree, so a mover a seat is shown
stands on ground it holds; and a client's streamed picture is a whole build of its document,
bit for bit. Also 2026-12-11, the browser: the page streams within a memory budget, an eighth
of what the browser says the device has (256 MiB by default, `?memory=<MiB>` over it), and
the radius in force is chosen at every view as the largest whose round of cells fits it, by
what the host was told each cell holds, counted and never timed; the view's own cell alone
comes in over the budget, and `view.streaming` sets `memory_bytes` for any host and reports
the choice. Also 2026-12-16, the window: a world saved in cells records where its start view stands
(`start` in `world.json`, written by `project.save`: the player's character, else the camera the
world names), `project.open {at_start}` reads the cells round it first, and the window opens a
project that way and says how many cell files it read first (`decisions.md`, *A world in cells
records where it starts*). Reading off the frame (2026-12-16): the native window reads the files of
the models a world shows on threads of its own and reads the models there too, a live frame takes
what is in and neither reads nor waits, a hand-over arrives whole and in the order asked whichever
read finished first, and a model read ahead is used only when the renderer holds the very files it
saw, so the picture is the one a window that reads on its frames draws, byte for byte; a picture on
demand and a window's first frame wait for the reader. Also 2026-12-16, the cells a camera's frustum
meets: with `frustum_far_m` the streamer takes where the camera looks (the renderer says it at every
frame and picture) and wants the cells of the round ahead of the camera before those behind it, then
the cells the frustum meets beyond the radius up to that distance, within the same budgets in cells,
bytes and memory; the round stays the floor, a cell the frustum meets stays until it is beyond the
far distance and the band or out of a wedge 15 degrees wider, and `view.streaming` sets and reports
it (`frustum`). Off by default. Also 2026-12-21, the footprint of a camera that looks steeply
down: a look pitched by more than half its field of view up the picture takes only ground, and
the streamer wants the cells of what the four sides of its picture cut from the plane of the
lowest ground, round the point under the view and as far as the far distance on the ground, so a
picture from high above (an overview, a site camera, a game master looking down, a strategy
view) no longer needs a radius that reaches what it shows, with a small round; a camera straight
down holds a rectangle round the point under it; the wedge stays for a look that takes the
horizon; a resident cell stays in the footprint of a field of view 15 degrees wider; and
`view.streaming` says which form was taken and the footprint's corners. Open in it: the window
turning it on by itself (`design/streaming.md`, *The cells a camera's frustum meets*).
Open: a frame of the window drawn from the part while the rest is read on a thread (its first frame
still waits for the whole), the cells' own files and a model's images read off the frame, a page
that fetches a project's cells, and the browser fetching while frames are drawn, a budget for the
records of the cells that come in and what a player may read under residency (`design/streaming.md`;
`decisions.md`, *Streaming keeps the picture resident, never the
simulation*, *A client keeps the records of its resident cells*, *A page chooses its
streaming radius from a memory budget*, *A world in cells records where it starts*, *A
window reads its models' files on threads of its own*).
A road that starts or stops flattening, in a running world too, marks the tiles of the
navigation mesh under its zone stale since 2026-11-29 (`design/navigation.md`), so a way planned
there is planned over the ground as it is. Effects (2026-12-06, `design/effects.md`): particles
as data and a host's. An effect is an emitter (a preset of VisionCraft's, smoke, dust, sparks or
splash, with fields over it); the `effect` component is a standing one on an entity and a
material's `effect` says what a projectile's hit and wheels rolling on it raise (dust where it is
soft, sparks where it is hard, `"none"` for nothing: the engine's defaults, a pack's to change).
While the world plays the engine keeps *runs*, an emitter with where it stood at every tick, when
it started and stopped, outside the document and outside the state hash; `effect.emit`,
`effect.burst`, `effect.stop` and `effect.clear` start and end them (a trigger or a script may
run them, the journal replays them), `query.particles` lists them, and the window and
`view.render` step them into particles on the simulation's clock with VisionCraft's stepper, so
two pictures of one tick are the same picture. The caps are VisionCraft's (4096 particles in a
run, 16 384 over all, 64 runs), and a run that finds no room says so. Since 2026-12-07 a pack
names its own presets in `effects.json`, layered by id over the engine's four; a `splash` event
of a round or a landing in a water area and a `ricochet` raise a burst where they happen; the
window's own puff draws a hit only where the engine raises none (gone since 2026-12-25: the
engine raises one for every hit). Geodata (2026-12-05): `geodata.import` and
`gamecraft-cli project import-geodata` make a project of cells from a digital elevation model
(a GeoTIFF in WGS 84 / UTM) and an OpenStreetMap extract, with roads, buildings as prisms
over their own outline since 2026-12-06 (boxes before, and where an outline is refused),
water and a record of each source under the licence the user gives; `geodata.to_world`
projects longitude and latitude into that world (`design/geodata.md`).


Worlds of real size, made of reusable parts, by anyone.

- ~~Entities get full orientation~~ done 2026-11-28: `pitch_deg` and `roll_deg` beside
  `rotation_y_deg`, yaw then pitch then roll; a world without them writes and hashes as before
  (`decisions.md`). Layers.
- Packs: a directory of text files (worlds, prefabs, resources, a manifest) in the engine's own
  formats. A game is a list of packs plus its own data, and a mod is one more pack layered on
  top (`decisions.md`, *Engine, packs, games*).
- Resources: glTF models and textures brought in by command, with licence, author and source
  recorded: done 2026-11-19 (`model` component, `asset.import`, `asset.list`, `asset.credits`,
  solid models in the simulation, PBR materials in the renderer; `examples/assets-demo`).
- The first pack, "nature": terrain materials, skies and props from VisionCraft's asset library,
  and the plant species moved out of the engine. Not built yet.
- A second example game, a small puzzle of GameCraft's own design that loads no pack: the guard
  that the engine assumes no genre: *Stackfall* (*Versatile engine*), done 2026-12-05
  (`examples/stackfall`).
- Generators as document entries: forests and scatter by area, density and slope; roads and
  rivers along splines that shape the terrain (roads that lie on the terrain: done 2026-11-23;
a road levels the ground under it with `flatten`: done 2026-11-28; a river cuts its bed into
the ground with `river.bed`: done 2026-12-10).
- Terrain: sculpting as edits over the source, painted material layers, tiles streamed and
  refined by distance, positions relative to the camera.
- Water: sea level, lakes, rivers, through VisionCraft's water: the sea and lakes as `water`
  entities since 2026-11-26, a `flow` that carries swimmers, waders and loose bodies along since
  2026-12-08 (`design/water.md`); a character swims since 2026-12-05 and dives, holds its breath
  and drowns since 2026-12-08 (`design/water.md`, *Swimming*, *Diving and breath*), and since
  2026-12-09 so does a character that wades with its head under water, with the `swim` block or
  without; a river along a line since 2026-12-08 (`design/water.md`, *Rivers*), which widens and
  narrows by a width per point since 2026-12-09 (*A river that widens and narrows*) and cuts its
  bed into the ground, `river.bed`, since 2026-12-10 (*A river cuts its bed*); a line of
  sight shortened by its metres under the surface, by a clear-water distance on the water, since
  2026-12-09 (`design/water.md`, *Sight under water*); the pose in the water (a swimmer, a diver)
  and a drowned body at the surface since 2026-12-09 (`design/water.md`, *The pose in the water*);
  several surfaces in one picture are open.
- The renderer adapter updates only what changed; plants as instanced items with levels of
  detail and impostors.

### Light that is real: flares, lamps, flashes (2026-12-31)

The developer: light effects as real as in the best outdoor sandboxes, "look at a flare". A flare
over a dark forest, seen from among the trees, shows all of it at once, so it is the test scene
(the developer, the same day): hundreds of trunk and branch shadows that sweep together over the
ground as it drifts and sinks, patches of light that move under the crowns, leaves that glow
against it, shafts in the mist, and real black outside the light. Lamps already carry real units
(candela, lumens) and fall off with distance; what is missing is what the eye believes:

- (a) *(planned)* **Lamps that throw shadows.** The strongest few lamps of a picture (a flare, head
  lamps, a torch, a flash) throw shadows of terrain, plants, buildings and people; from a flare
  that drifts and swings they sweep over the ground. Which lamps get one is chosen by what they
  light in the picture, without flicker when the choice changes, and has a counted cost.
- (b) *(planned)* **Smoke, dust and mist in the light.** Particles are lit by lamps as by the sun,
  a flare lights its own trail of smoke from within, and a beam shows in mist and dust.
- (c) *(planned)* **The light source itself**: too bright to look at, with a glare that grows as it
  is brighter against what is around it, a flicker with a cause (burning, not noise on a lamp),
  and nothing drawn through a wall.
- (d) *(planned)* **Eyes that get used to it.** By night the picture opens slowly, a flare or a
  flash blinds for a moment, and when it burns out the night is darker than before. By how much
  and how fast is data of the world.
- (e) *(planned)* **A flare as a thing of the world**: a burning body as a component, with its light
  over its burning time, how fast it falls under a parachute, the wind that carries it, smoke and
  sound. It is state, the same for every player; a round, a hand and a game master can place it.
- (f) *(planned)* **Who is seen in it.** Characters that look for others see by the light that falls
  on a body, lamps and flares as well as sun and moon, so a flare gives a patrol away.
- (g) *(planned)* **Short light**: muzzle flashes, bursts, tracers and fires light what stands near
  them for as long as they last, with (a) to (d).
- (h) *(planned)* **A light on what is held.** The switch for a carried light also reaches the
  `light` of the held item and of what is mounted on it. It shines from a socket along the barrel,
  so it follows stance, pitch and a weapon drawn back from a wall, and it stays with the item when
  that is dropped. A beam may have a second, wider cone: a hot spot and its spill.
- (i) *(planned)* **Exposure by what is seen.** A lamp counts by the light it brings to the eye from
  the surfaces in view, at the distance its beam really meets one, not at a fixed 10 m; a lamp that
  points elsewhere does not darken the picture. Goes with (d).
- (j) *(planned)* **Characters that use a light**: they notice one that is on (part of (f)), and
  their behaviour says when they switch on their own.
- (k) *(planned)* **Night vision** as a capability of a worn item: gain, a round field of view, a
  tint, noise, one eye or both, an exposure of its own that a lamp bleaches; and lights in the
  infrared that only it shows.

Judged on pictures and on a film of a flare from ignition to dark; measured against closed forms
(illuminance under a source at a height, the fall, the drift).

### Ground that gives: snow, mud, slides and debris (2026-12-31)

The developer: mud that flows and debris that moves with it, avalanches, and above all walking
through snow as the best open worlds do it. What is there to build on: soil that can be dug, dumped
and heaped and that settles at its angle of repose (`design/soil.md`), wheels that sink, leave ruts
and pack the ground, water that runs over the terrain, and rigid bodies. All of it is coarse, a cell
of the terrain or of a rut, and only a wheel or a tool presses the ground. Missing:

- (a) *(planned)* **Snow as a layer of its own** on the ground: its depth, how hard it is packed and
  how wet, over what lies under it. It falls with the weather, drifts to the lee side, melts and
  freezes; it is the document's or the run's, never paint only.
- (b) *(planned)* **Whoever walks through it leaves a trail.** Feet, knees, a crawling or a fallen
  body, an animal, a wheel and a thing dragged press the layer: a hole with a raised rim and
  crumbs, not a dark patch, fine near the eye and coarse farther off, filled again by new snow. The
  same mechanism takes mud, sand, ash, dry leaves and high grass, each with its own numbers.
- (c) *(planned)* **It works back on who walks.** Deep snow and mud slow down, tire, wet the feet
  and change the gait: high knees, a foot pulled out, a hand for balance. Snow sticks to legs and
  clothes and melts there (with wet characters); each step sounds as what it treads.
- (d) *(planned)* **Others read the trail.** How old, how deep and which way it goes can be asked
  for, so a character that searches can follow it, and a trail shared by many players is the same
  for all of them.
- (e) *(planned)* **Mud that flows**: wet ground that creeps, piles against a wall, fills a hole and
  runs through a doorway; thick or thin by how much water it holds. Rain turns soil into it.
- (f) *(planned)* **Slides**: a slope of snow, mud or rubble that is loaded, wetted, shaken by a
  burst or cut at its foot breaks loose, runs down, spreads and comes to rest as ground one can walk
  on. An avalanche has its cloud of powder and its roar. It carries, buries and pushes over; a game
  master can set one off, and whoever is buried can be dug out.
- (g) *(planned)* **Debris that takes part**: branches, planks, stones and wrecks float in the flow,
  jam at a bridge, dam it up and are left behind on the bank; what breaks leaves pieces that lie
  there, can be stood on and are cleared away.

In this order: (a) with (b), which is the most seen for the least work, then (c) and (d), then (e),
(f) and (g) on one shared model of a flow over the height field. What decides where a body can walk
or what it is buried by is simulation, deterministic and counted; crumbs, powder and spray are the
picture's. The test scene is one valley in winter: a walk through knee-deep snow in low sun, then the
slope above it comes down. Judged on films; measured by volume kept to the bit, the angle at rest,
the run-out against a closed form for a flow on a slope, and a budget per tick.

### Cars that crumple (2026-12-31)

The developer: a car that hits a wall, a post or another car should crumple as real ones do. Vehicles
drive like real ones already (springs, tyres, drivetrain, soft ground) but their body is rigid. The
study is `design/soft-body-vehicles.md`; what it leaves open is settled by measuring.

- (a) *(planned)* **Measure first**: one generated body of about 150 nodes and 900 beams, natively
  and in wasm, by the scenario and the oracles of the study (its §8).
- (b) *(planned)* **Ends that crumple**: a cage of nodes and beams, front, rear, sides and roof, on
  the rigid chassis. It yields, stays bent and takes up the energy of the crash, so a post cuts in
  deep and narrow, a wall presses flat, and a slow bump leaves a dent. The cabin holds longest.
- (c) *(planned)* **It counts for driving**: a bent mount pulls the car to one side, a wheel rubs or
  jams, a pierced radiator ends the engine after a while. A repair puts it back.
- (d) *(planned)* **Parts of their own**: a bonnet that folds and flies open, bumpers, doors, lamps
  and wheels that hang by one hinge and then come off as bodies that lie on the road.
- (e) *(planned)* **Glass, splinters, airbags**: a windscreen that crazes and sags, side windows that
  burst, crumbs and pieces on the ground, airbags that fill and go limp.
- (f) *(planned)* **Who sits in it** is thrown against belt, airbag or glass: wounds follow from how
  hard the cabin was stopped, by the same treatment as other wounds.
- (g) *(planned)* **What it hits gives too**: posts, fences, walls and trees bend or break by the
  same energy.
- (h) *(planned)* **For everybody**: the same wreck for all players and after a saved game; far and
  crowded traffic takes a cheaper form of the same damage.

In this order. If (a) shows that a cage does not fit in a tick, (b) becomes dents drawn on impact, and
the rest stands. The test scene is a crash yard: a wall, a wall met with half the front, a post, two
cars head-on and a roll-over, at three speeds. Judged on films; measured by the energy taken up, the
length of the crumple against published crash tests, the cabin's deceleration, equal hashes natively
and in wasm, and a budget per tick.

### Open: found by building one showcase block (2026-11-24)

One 100 × 100 m courtyard-house block was built with the current engine and no engine work.
What it still lacks, in the order it hurts the picture (details, commands and proposals:
the project's `ENGINE-WISHLIST.md`):

- ~~**Decals** for dirt, stains, bullet pocks, posters: walls read freshly built without
  them.~~ Done 2026-11-27, first version: a `decal` component is a flat quad showing an image
  of the pack, lit like the surface it lies on, lifted off it by what the depth buffer resolves
  at the distance it is seen from (`decisions.md`, *Decals are a component*). Done 2026-12-07:
  ~~decals at range beyond 200 m~~ (the lift is sized by the reversed-Z buffer, eight of its
  steps at the distance with no cap, and a decal is drawn as far as a model of its size: a
  metre square until 331 m, 10 m until 3.3 km; checked on the GPU on a wall at 50, 400 and
  1 500 m; `decisions.md`, *The lift of a decal is eight steps of the reversed-Z buffer*) and
  ~~tiling stains along a wall base~~ (`repeat_m`, the size of one repeat of the image in
  metres, the name a road's material already uses; `decisions.md`, *A decal repeats its image
  along the quad*). Open: projected decals that wrap round edges and curved surfaces (a box
  projection, which needs a pass in VisionCraft).
- **Road and terrain surface detail:** a road's `material` is done (2026-11-27): images of the
  pack (a colour image, a normal map) in tiles of metres with a tint, and `wear` in its wheel
  tracks (`road.add`, `road.set`, `asset.import` of an image; `decisions.md`, *A road's material
  is images of the pack in tiles*). Done 2026-12-06: markings by id (a road's `markings` name
  kinds of road marking (`marking.list`; the engine's centre line, dashed centre line, lane
  divider and edge lines, a pack's `markings.json` adds and replaces), the paint is derived on
  the road and drawn a lift above its surface, cut where a road lies on top, and it follows the
  road's ruts (`decisions.md`, *Road markings are data of the road, the paint is derived* and
  *Paint follows the ruts*)); a terrain layer's `material` (images of the pack as VisionCraft's
  detail of the layer, tiled in metres, faded out by `fade_m`: `terrain.layers`, `asset.list`'s
  `used_by_layers`; `decisions.md`, *A terrain layer's material is images of the pack as the
  layer's detail*); and a road's `ruts` (`{depth_m, width_m}`: two wheel tracks sunk and
  darkened by the drape, rays following; `road.add`, `road.set`), with the pictures
  `terrain-detail-*.png`. Open: the terrain's own texture maps (a base map per layer at every
  distance, for a close third-person camera).
- ~~**Ambient occlusion** (SSAO or baked per-vertex)~~: done 2026-12-06 as far as the pinned
  renderer allows. Screen-space ambient occlusion was on all along, through the presets (8 taps
  at `medium`, 16 with contact shadows at `high`, every picture at the highest); GameCraft now
  sets it by its own quality, a world switches it with `environment.set {ambient_occlusion}`,
  and a GPU test measures the ground at a wall and at a gate a fifth darker in the shade, the
  open ground unchanged (`decisions.md`, *Ambient occlusion follows the quality*). Open: the
  radius (0.6 m) and the strength are VisionCraft's constants at v0.2.6, so lane corners at the
  scale of metres and the ground under a wide car keep reading flat until the renderer exposes
  them (then they become data of the environment), or sky visibility is baked per cell.
- ~~**Shared textures between model assets**~~: done 2026-11-25. `asset.import` moves a model's
  images into the pack's texture store (`assets/textures/<content hash>`), each with its own
  licence record, listed once by `asset.list` and `asset.credits` (`docs/design/projects.md`).
  Since 2026-11-27 the renderer also uploads an image once however many models show it, and the
  browser fetches a shared texture once.
  2026-11-27: `asset.reimport` brings the models a pack already held into the store in place
  (`gamecraft-cli asset reimport DIR`, `--dry-run` to measure first); running it on the showcase
  pack is the developer's call.
- Pack bitmap fonts can record `OFL-1.1` for held views and map sheets, with copyright notices
  in `asset.credits`: done 2026-12-03.
- **A large map sheet opens without a frozen frame**: done 2026-12-25. The sheet is read and
  halved by a thread (on a page, a slice a frame) from the loading screen on and uploaded at
  most 8 MiB a frame, the features' quads are kept for a zoom, and what is out of view is not
  drawn (`design/map.md`, *What a frame costs*). Open: a sheet in several resolutions read by
  view, and a JPEG sheet on a page, which is still one long frame.
- ~~**Distance LOD and culling for models**~~: done 2026-11-25. A glTF model's levels
  (`_LOD<n>` names, `MSFT_lod`) are drawn by distance and the model is culled beyond a draw
  distance, both from the file (`asset.extras.gamecraft`, `MSFT_screencoverage`), the
  `model` component (`lod_distances_m`, `draw_distance_m`) or a rule from its size;
  `asset.list` lists the levels and `view.render` reports what each model drew per level
  (`docs/design/projects.md`; `decisions.md`). 2026-11-28: a `_LOD<n>` name with no coarser
  twin is drawn at its own level only, near and in the far levels, and `lod_warnings` names
  the levels it lacks. No mesh is simplified yet; plants still have
  one level in the adapter for their own items (VisionCraft's application gives them levels and
  impostors), and their farthest level, `Lod2`, is what a cell's far level merges (2026-12-07).
- ~~**Model collision finer than the bounding box**~~: done 2026-11-26: a model with the collider
  `mesh` collides with its own geometry (a box per `*_collider` or `*-collider` node of its
  file, else per mesh), so recessed doorways are walked through and balconies stood on.
- ~~**A raycast can hit plants**~~: done 2026-11-27: `query.raycast` and
  `query.line_of_sight` take `plants: true`; a tree's, a conifer's or a palm's trunk (up to
  its crown, from the species' parameters), any other plant as the cylinder around it, sized by
  growth and scale (`decisions.md`). Off by default; characters are not hit yet. Since
  2026-12-21 a round in flight stops at the trunk of every standing tree, health or no health
  (`decisions.md`).
- ~~**Wires and cables as splines**~~: done 2026-11-27 as a `cable` component: two ends, each an
  entity's position plus an offset in its frame, and a sag; drawn as a tube hanging in a
  parabola that follows the entities it hangs from (`design/cables.md`).
- ~~**Emissive windows** and a cheap interior suggestion for dusk~~: done 2026-12-06.
  2026-11-27: `emissive` on the `model` component makes one placed model glow with a colour and
  strength, in place of its asset's (`docs/design/projects.md`, *Emissive*). 2026-12-05: the
  glow stays through a model's levels of detail and in the merged mesh of its far cell, and a
  `glow` component is an emissive quad of its own (no collider, never read by the simulation).
  2026-12-06: `glow.interior {depth_m, seed}` is drawn as a room behind glass with VisionCraft's
  interior surface, over an atlas the engine makes from the seed
  (`docs/decisions.md`, 2026-12-06; its gate is `gamecraft-render/tests/glow.rs`).
- ~~**Export that carries assets**~~: done 2026-11-26 as far as one file can: `project.export`
  says which pack has the world's models and which files it needs, and the exported file draws
  its models from inside that pack or with `--pack DIR`. 2026-11-27: `with_assets` copies the
  files into `assets/` beside the exported file (same paths, licence records, a
  `.gamecraft-export` marker), and `render`, `run`, the window and `file.open` find that folder
  on their own. A bundle in one file is M11.
- ~~**Cameras as world data**~~: done 2026-11-27 as a `camera` component on an entity (at its
  position, looking where it faces, with a pitch and a field of view); `view.render` takes a
  picture from it with `camera: {entity}`, and it is moved and changed with the entity commands.
- ~~**Prefab children that can be overridden per instance**~~: done 2026-11-23 (`decisions.md`,
  *A prefab instance's children are derived data in the file*): the entity commands on a child
  entity (`entity.set`, `entity.set_component`, `entity.remove`) change or remove it in that
  instance only, the file keeps only the difference and `prefab.set` keeps it (checked through
  the commands 2026-11-27, `gamecraft-engine/tests/prefab_children.rs`).
- `entity.scatter` with a layer parameter, and plants for dry regions (a true date palm, dry
  scrub). The scatter's `layer` parameter is done (2026-11-27): every copy goes on that layer,
  as `entity.add` places an entity. The scatter's rotation bias is done (2026-11-27):
  `rotation_range` draws each copy's turn from a range of degrees. `align: "slope"` (a copy
  laid on the normal of its ground, its yaw a turn about its own up) is done (2026-11-28),
  with `max_tilt_deg` (30 unless given) and `align_strength` (1 unless given);
  `decisions.md` has the choice. Its oracle is the scenario `scatter-slope` of
  `gamecraft-wasmcheck`.

### Open: found by building a large real-place map (2026-11-25)

A game built an 8 km map at 4 m from a DEM and an OpenStreetMap extract (about 62 000 entities,
295 000 with prefab children, 288 000 instances and 38 M triangles in a wide view). What it needs
from the engine, as mechanisms with no game in them, in the order they are scheduled:

1. ~~**Generated worlds are stored as cells, not as scripts.**~~ Done 2026-11-25: the guideline
   `guide/generated-worlds.md` (commit the generator and its sources, and the cells; the
   generated build script is a build artefact) and `gamecraft-cli project bake`, which runs a
   script and saves the result as a celled project in one step, replacing only what the script
   owns on a re-run (`decisions.md`).
2. ~~**Far levels of detail for groups (HLOD):**~~ Done 2026-11-25, in memory: the static shapes
   and models of a cell of 128 m merged into one mesh per material (models at their coarsest
   level), drawn beyond the cell's own items' draw distances and rebuilt only for the cells an
   edit touches; `view.render`'s `stats.hlod` says what they drew (`decisions.md`). 2026-11-27:
   one item per cell, a colour one material for the whole world, and a near cell no draw (the
   item has its instance only where the cell takes over); and a horizon level of one item per
   block of 4 by 4 cells beyond 2 km, whose merged meshes are made the first frame a block takes
   over, not at the sync (2026-11-27). 2026-11-27: VisionCraft's stage 1 is pinned
   (`cf8993a`): the parts of an item draw without binds between them, and a far level casts only
   into the cascades that end at or beyond where it takes over (`set_item_shadow_cascades`;
   `decisions.md`). 2026-11-29: a copy of each level in the project's cache
   (`worlds/<world>/far-levels/cache/`), loaded at the next open while its key matches (what the
   level is merged from, and the model files' bytes); the picture is the same cold and warm
   (`decisions.md`). 2026-12-07: a cell's far level and the horizon level merge their plants
   too, each at its farthest level (a mesh per species' material; no wind in a merged mesh),
   rebuilt only for the cells an edit of a plant touches, and `stats.hlod` counts the plants
   they drew with their triangles (`decisions.md`); a forest of 300 plants beside a house, from
   3 km: 119 draws and 625 instances before, 68 and 13 after. 2026-12-26: a cell's own items end
   by the switch that shows its merged mesh, so no quality leaves a band in which neither draws
   (`decisions.md`). Open: VisionCraft
   refreshing the cascades itself when an item's first cascade is set (today every live frame
   draws every cascade again, because the shadow distance is set each frame).
3. ~~**Terrain from a DEM at full resolution:**~~ Done 2026-11-25: a heightmap in tiles of 128 cells
   is a terrain source named in `world.json` by its shape and content hash, its samples files of
   the project (`worlds/<world>/terrain/heightmap/`), read by `terrain.import` from a PGM, text or
   raw 16/32-bit file, with sculpting, paint and rules over it as over any terrain
   (`decisions.md`). GeoTIFF added 2026-11-27: one band of 16-bit unsigned, 16-bit signed or
   32-bit float heights, uncompressed, LZW or Deflate, in strips or tiles, read by a decoder of
   our own at the raster's true scale when it states its sample spacing; a geographic CRS and
   no-data samples are refused (`decisions.md`). Baking a world's edits into its heightmap: done
   2026-11-27 (`terrain.bake`, the CLI's `project bake-terrain`; `decisions.md`). In the browser
   2026-11-28 (a skirmish tried there had no ground and `sim.start` refused): `project.export`
   with `with_assets` copies the tiles into `terrain/heightmap/` beside the exported file, and
   the page fetches them there through the same reader as a project (`read_tiles`) before the
   simulation starts; a bad tile names its file on the console and on the page's card.
   Natively the same day: `file.open` (so `gamecraft FILE` and `gamecraft-cli run`, `render`,
   `play`) reads the tiles beside the file through that reader, and its answer's `heightmap`
   (`{tiles, error}`) names a missing or bad tile.
4. ~~**A navigation mesh per cell**, built from solids and terrain, rebuilt for the cells an edit
   touches~~ done 2026-11-28, the querying by the simulation open: `gamecraft-nav` (L2) builds
   a navigation mesh per tile of 32 m (16 to 128), in integers, from the terrain, solid shapes,
   the collider boxes of solid models and water: walkable surfaces voxelised at 0.25 m, eroded
   by the agent's radius, regions, rectangles linked by portals across the tiles
   (`design/navigation.md`). `nav.build {cells}` builds tiles ahead of time, `nav.path {from,
   to, agent}` answers the corners of a path (A\* over the polygons, then the funnel) or why
   there is none, `nav.info` lists the tiles with their hash; an edit marks only the tiles it
   touches dirty and a path builds the tiles it enters. The agent (radius, height, climb, slope,
   depth) is data given with each command; the same tile gives the same hash everywhere.
   Characters walk it since 2026-11-28 (`gm.order {path: "nav"}`, `design/navigation.md`, *Who
   walks the mesh*) and steer towards what moves on it since 2026-11-29 (M7). A solid with its
   base under the ground (a wall laid out along a slope) was invisible to the mesh until
   2026-11-29, when a patrol on a large map stood against one for good: the raster counts
   every span that crosses a surface. The same day: a tile border listed its edges by
   rectangle, and the pairing with the border across the line skipped pairs, so walkable
   ground on both sides of a tile line had no way between them; the edges are listed by
   place. A character held back by something the mesh does not know (a character, a vehicle,
   a crate dropped on its way after the tile was built) says so since 2026-12-06 and is got
   round it; one that walks straight, or is driven by input, says so since 2026-12-21: M7,
   *Held back by what the mesh does not know*. Open: merging rectangles into
   larger polygons; a region counted over the tiles it crosses; a copy of the mesh in a
   project; jumping down and ladders (off-mesh links).
5. ~~**A generic geodata importer** (optional): a DEM and an OpenStreetMap extract to a pack
   (frame, terrain, roads, building footprints, water, licence records); rules of a place stay in
   the game.~~ Done 2026-12-05: `geodata.import` (a command of the host) and
   `gamecraft-cli project import-geodata` make a new project of cells from a projected GeoTIFF
   in WGS 84 / UTM and an `.osm` extract: the terrain from a window of the DEM, roads by class,
   buildings standing on the ground (oriented boxes until 2026-12-06, prisms over their own
   outline with their holes since: item 22), water at the median height of its shore,
   each element named by its `name` tag, and a record of each source beside the licence the user
   gives (`design/geodata.md`, `decisions.md`). `geodata.to_world` projects longitude and
   latitude into that world. 2026-12-07: ~~OSM PBF~~: `geodata.import` and `project
   import-geodata` read `.osm.pbf` with a reader of our own, to the same project as the
   `.osm` of the same extract (`design/geodata.md`, *The extract*). Open: other projections.
6. ~~**A ground-height query while building**, and spans (decks) whose ends snap to the
   ground,~~ done 2026-11-25: `query.ground {points}` gives the ground (height, normal, slope)
   at up to 65 536 points in one call, from the document as it is being built; `at` takes an
   `offset_m`; `entity.add` and `prefab.spawn` take `span {from, to, offset_m?, length_m?}`,
   which places a deck level on the higher end's ground, facing `from` to `to`, scaled to span
   the ends, and says in `ends` how far each end is above its ground (`decisions.md`). Open: a
   span scales uniformly until item 7; it stands upright (tilt it after with `entity.set`).
7. ~~**Non-uniform scale for prefab instances**~~ done 2026-11-25: `scale` is a number or
   `[x, y, z]` along an entity's own axes (`entity.add`, `entity.set`, `prefab.spawn`); shapes,
   models and a prefab's children take it in the instance's frame, a child turned a right angle
   included; what has one size takes the middle of the three; one number in a file when the
   three are equal, so no file or hash moved. A span stretches the length only (`decisions.md`).
   A child turned by another angle keeps the scale along its own axes; the rule stayed with the
   full orientation of 2026-11-28 (`decisions.md`).
8. ~~**Raycasts and simulation at scale:**~~ done 2026-11-26: a uniform grid over the ground
   plane of what a ray or a character can meet (`gamecraft_sim::index`), built once and updated
   for the entities a change touches, used by rays, lines of sight, projectiles, behaviours,
   the game master's sight and character collision, in the simulation and in the queries
   before any simulation. On 300 000 entities over 8 km (release): a kilometre of ray 0.6 ms
   (44 ms before, 215 entities looked at instead of 260 000), a line of sight of 300 m 0.5 ms
   (43 ms), a tick with eight walkers 7 ms (52 ms, 66 solids tested instead of millions);
   the same hits to the bit (`decisions.md`). Roads are entered by their segments (the review
   fix of the same day): 300 roads crossing that world take a ray from 215 entities looked at
   to 225, where found everywhere they took it to 515.
   **No walk per tick, and none per answer** (done 2026-11-27, `decisions.md`): step P
   (2026-11-26) took the walks out of a window frame; the hashes (`sim.step` and `sim.state`
   with `hash`, the journal) and `gm.overview` still searched the world for its entities with
   health and its characters, and `sim.start` validated the world twice and walked it sixteen
   times. The simulation now keeps the entities with health as a list the state hash reads,
   `gm.overview` takes the characters from the bodies, the take-over is one pass over the
   world and the static hash is taken of a world validated once. On the town of
   `tick_walks.rs` (300 336 entities, eight runners, sixteen zones; release, the build
   server, one sitting): the `sim.step` command 27.5 to 0.06 ms, `sim.state` 14.4 to
   0.07 ms, `state_hash` 13.6 ms to 0.002 ms; `sim.start` 1.59 to 0.97 s, of which the
   validation 0.25 s, the text the static hash is taken of 0.41 s and the spatial index
   0.33 s.
   **A World command on a running world costs what it changed** (done 2026-11-27,
   `decisions.md`): the take-over is for the entities the change touched (validated, hashed
   and gathered for those), and the same state to the bit as a whole take-over. On that town:
   `entity.set` 0.82 to 0.10 s, `entity.add` 0.70 to 0.09 s, `entity.remove` 1.32 to
   0.12 s. Open: the static hash still reads the whole text (54 ms of 43.9 MB
   there: FNV-1a over it; an incremental hash moves every pinned hash), ~~`gm.sight` while
   editing starts a simulation of the document for one answer~~ (done 2026-12-21, the next
   paragraph), and the index's own build.
   **A question while editing builds one simulation between two changes** (done 2026-12-21,
   `decisions.md`): `gm.sight` reads the simulation's own perception, and while editing it
   built a simulation of the whole document for every question. The session now keeps one
   for the game master's questions (`Session::perception_world`), built by the first and let
   go by every edit, undo, redo, hand-over of the host and the start of a run; it is never
   stepped, so every answer is the one a build per question gave. Counted on the town of
   `tick_walks.rs` (300 337 entities; `gm_sight_cost.rs`): ten questions built ten
   simulations and walked the world 390 times (39 a question); now one build and 57 walks
   (2 a question after the first). In an optimized build on the build server, one sitting:
   2.5 s a question to 52 ms, the first keeping its build (2.6 s).
   **`query.cover` while editing gathers the shapes of the document once between two changes**
   (done 2026-12-22, `decisions.md`): while nothing plays the query walked every entity for
   its shapes and models and built a spatial index of the whole document for every question.
   The session now gathers them once (`Session::cover_world`) and the question reads them with
   the document's index the session already keeps for its queries; let go by every edit, undo,
   redo, hand-over of the host and the start of a run, as the simulation of `gm.sight` is,
   and the answer is the one of a gather for the question alone (`cover_edit_cost.rs` holds
   every answer against a session that sees the document for the first time). Counted on the
   same town: ten questions gathered ten times and walked the world 30 times (3 a question);
   now once and 12 walks (1 a question after the first: its friends). In a release build on
   the build server, one sitting: 272 ms a question to 61 ms, the first question after an edit
   265 ms to 107 ms. Reading the simulation `gm.sight` keeps was not taken
   (`cover_fresh_simulation.rs`): it answers the same on every scene tried (where a door
   stands open too, since the next paragraph), and it costs a simulation of the document
   after every change (1.2 to 2 s on that town).
   **The queries of a document meet a door where `open` says it stands** (done 2026-12-22,
   `decisions.md`): the document poses the panel of a door at its closed pose, always, and
   while nothing plays `query.raycast`, `query.line_of_sight`, `query.cover` and `gm.sight`
   met it there, where a running world met it where it stands open (35 of the 112 answers
   of the doorway scene of `cover_fresh_simulation.rs` differed, 73 for a document as the
   format defines it). One function now says where a door stands (`Door::standing_angle`),
   read by the simulation and by the session, which hands its queries the document with
   every door that stands open posed there: 0 of 112 in every doorway scene, and
   `gamecraft-engine/tests/it/door_queries.rs` holds the answers of the document against a
   running world's and a fresh session's, closed, open, after every command that moves a
   door, and back through undo and redo. The document itself does not change for it.
   **A question walks the world never** (done 2026-12-22, `decisions.md`): the two walks a
   question still made while editing (its characters from a search of the document, its
   things from a walk of the kept simulation's world) and the one it made while playing (its
   things) are gone: the characters are the simulation's bodies and the things a list of the
   simulation (`Sim::things`), the same answers. Counted on the town: 57 walks for ten
   questions (2 a question after the first) to 39, the build alone. In a release build on the
   build server, with other work running there: 83 ms a question to 37 ms. What is left is
   the list itself: 260 028 things looked at for their distance.
   **A question looks at the things around the eye** (done 2026-12-22, `decisions.md`): the
   simulation keeps its things by cell (`Sim::things_near`), and a question visits the cells
   its range covers; what the ticks moved since the last take-over it takes as it stands, so
   nothing that moves an entity has to tell the cells. The same answers, as JSON. Counted on
   the town (`perception::things_visited`): 260 028 things looked at per question to 1 597
   (1 084 of them within the guard's 300 m). In a release build on the build server, with
   much other work running there: 65.6 ms a question to 12.9 ms; in one sitting, finding the
   things within the range took 37.9 ms over every thing and 0.26 ms over the things of the
   cells. What is left of a question is the sight lines to the things in range.
   **A copy of a simulation shares what it derives** (done 2026-12-22, `decisions.md`): the
   lists a simulation derives at a take-over (the things, the characters, the solids made
   once, the spatial index, the children, ...) are behind an `Arc`, copy-on-write: a copy of
   a simulation is a pointer a list, and a list is copied only by a simulation that changes
   something in it. Counted on the town (`gamecraft-sim`'s `copies.rs`): a copy copied 1 280
   309 elements (260 000 things, as many members of the index, 520 000 solids with their
   owners, 240 000 lists of children), now none; sixty ticks with a copy kept copy nothing, as
   before. In a release build, one machine and one sitting: a copy of the town 47 ms to
   0.01 ms; with a dynamic body in the world 59 ms to 29 ms, the rest being the physics,
   whose world is cloned collider by collider. A change pays for it once while a copy exists:
   a box moved by hand with a copy kept makes the three lists it is in its own (159 ms against
   108), a runner moved the characters and the index (146 against 104); with no copy kept,
   nothing more than before. A peer of the rollback mode still makes two copies a tick (the
   snapshot its command takes and the one the ring keeps), a client's predictor one and a
   request of the automation host one; none of them copies a list. Open: the physics of a copy
   in a world with a dynamic body; a tick that moves a body or a carried child copies the
   index once while a copy exists.
   **A copy of a world shares what the host measured** (done 2026-12-23, `decisions.md`): the
   measures of the model assets and the catalogs of the packs are one piece a kind behind an
   `Arc` (`gamecraft-world`'s `measured.rs`), and the prefabs, the triggers and the scripts
   are copy-on-write lists: a copy of a world copies none of them and a world is told equal
   to its copy without reading them. A game whose packs hold a million collision triangles
   copied 36 MB with every copy, several times a frame and six times a world command.
   Counted (`world_copies`, `measured_bytes_written`, `measured_bytes_compared`): a run, a
   world command, a hand-over and a window's frame write and read none of it. In a release
   build on a town of 13 900 entities with a million triangles: a copy 45 ms to 0.002 ms, a
   world command on the running world 155 ms to 49 ms, a start with 60 trigger commands 9.9 s
   to 3.5 s. A menu's text is found key by key, without the table of its language. Open: what
   a world command on a large running world costs beside its copies (49 ms there).
   **A take-over costs what the command changed** (done 2026-12-24, `decisions.md`): the
   49 ms were the simulation's take-over, measured apart: the static hash's text put
   together and read whole, every collision triangle compared in the spatial index, and
   four walks over the entities. The static hash is taken when it is asked for (its value
   is the same to the bit), its text is kept in parts and written for what changed, the
   index asks whether the measured pieces are the same pieces, and the walks look at the
   entities that differ. Equal to the whole take-over over a run of every kind of command
   (`take_over.rs`). Counted (`entity_walks`, `text_bytes_written`, `static_bytes_hashed`):
   a variable set, a trigger switched and an entity moved walk no entity and read no text
   for the hash, where each walked four times and read all of it. In a release build on the
   town: a take-over of one variable set 37.6 ms to 0.75 ms, a start with 60 trigger
   commands 2.7 s to 0.41 s. A window reads the prefabs for their assets when a prefab, a
   sheet, a round or a marking kind changed, not with every frame. Open: the hash itself, when
   asked (a journal that hashes every entry asks with every command); instances with children;
   the session's look for the characters told to walk.
   **A frame in which nothing changed asks the world for nothing** (done 2026-12-25,
   `decisions.md`): measured on the window's frame over the town and over the town with 60
   armed soldiers. The stages of a frame are parts of it (they added up to 130 %). The
   nodes out of the weapons' models are asked of the armed the simulation keeps, the ground
   under the feet of its characters, the audio zones are built again when a zone changed,
   the built-in HUD profile's text is read once, and the session's look for the characters
   told to walk and for the standing emitters asks those it concerns. Counted: an idle
   frame walked the entities 2.2 times and walks them never; a variable set on a running
   world walked them twice and walks them never. Open: the world's own looks for what
   refers to an entity that moves (1 walk) or goes (14), which want an index.
   **A tick with bodies that move does not walk the bodies** (done 2026-12-22,
   `decisions.md`): the town itself has no body that moves, and there a tick was cheap
   already; with four cars in it every tick went through the body of every house three
   times (the settling of the poses, the answer's hash, the journal's). The physics now
   keeps the dynamic bodies as a list and writes on each body whose it is. On the town of
   `tick_walks.rs` with twenty characters and four cars (300 352 entities; release, the
   build server, 600 ticks of the `sim.step` command, before to after): the cars standing
   62 to 718 ticks per second (16.07 to 1.39 ms a tick), the cars driving 41 to 525 (24.15
   to 1.91 ms); the simulation alone 4.04 to 0.42 ms and 8.66 to 0.59 ms a tick;
   `state_hash` 3.30 to 0.009 ms and 7.29 to 0.010 ms. By stage, the cars driving: the
   settling of the poses 8.12 to 0.12 ms, the answer's hash 7.12 to 0.05 ms, the journal
   7.01 to 0.03 ms; unchanged are the answer 0.71 and 0.65 ms, the wheels 0.39 and
   0.40 ms, the physics' step 0.16 and 0.15 ms, the characters 0.16 and 0.12 ms. Without
   the cars nothing changed: idle 1502 and 1496 ticks per second, twenty walking 1399 and
   1423. No hash moved. Open: the answer of `sim.step` is now the largest part of every
   tick (0.44 ms of 0.67 idle: some thirty fields per character, each tick), and four
   cars' wheels cost 0.4 ms. Since 2026-12-25 also the
   question before the frame (the foretelling looks at the entities that changed: 3
   walks a frame, now none) and a menu over its scene (the rays under the feet go through
   the index of the document's queries: 108 360 entities looked at in 30 frames, now 30). And
   the tick of a world in which nothing happens: the notices read their messages without
   a `sim.state` each frame (two commands a frame, now one), and the mixer keeps the line
   of a machine's sound to the ear while what it reads is the same (asked again of an
   unchanged world: as many lines again, now none). Open: machines on their wheels never
   come to rest, so each tick rewrites their parts (41 entities in the bench's town). And a
   look-up by name (`World::find`, every command and script that names an entity) reads
   the names the store keeps and follows what changed, where it walked over every entity:
   in the town's 600 ticks the scripts walked 100 times, now never.

   **A picture of a document shows a door where it stands** (done 2026-12-22,
   `decisions.md`): since the paragraph above the queries met a door that stands open where
   it stands, but `view.render`, the window while editing and its streamed cells still drew
   the panel across the doorway, from the document's closed pose. The engine now hands a
   renderer the world a picture shows (`Session::picture_world`): the running world while one
   plays, and while nothing plays the document as its queries read it.
   `apps/gamecraft-cli/tests/door_pictures.rs` holds the picture of a doorway while editing
   against the running world's at its first tick (33 667 pixels of 230 400 differed, all
   round the doorway; now none, and the stills are one file), and the same with the cells
   streamed; `crates/gamecraft-automation/tests/it/door_picture.rs` and
   `gamecraft-engine/tests/it/door_queries.rs` hold the world handed, after every change of a
   door, and its cost: one walk of the document for the first picture, none after, and the
   spatial index is made by the first query, never by a picture.
9. ~~**Filtered shadows** (PCF, soft edges) instead of stair-stepped shadow edges at eye level.~~
   Done 2026-11-26: VisionCraft's shadow filter (`Quality::shadow_filter`, pinned rev
   `41e92ca`): low and medium filter with 4 taps as before, high with 16 taps over 3 cm in the
   full shaders (live frames and the window's `--quality high`); pictures are drawn at the
   highest quality and take a filter of their own: `view.render`'s `shadow_filter`
   (`hard`, `pcf4`, `pcf9`, `pcf16`, `pcss`) and `shadow_radius_m`, `gamecraft-cli render
   --shadow-filter --shadow-radius`, and in the window `--shadow-filter pcss --shadow-radius M`
   (the browser: `?shadow_filter=pcss&shadow_radius=0.1`); the answer's `shadow` says what was
   used (`decisions.md`). No pinned state hash moved; no picture hash is pinned in the tests;
   the example valley's pictures before and after were looked at (`step9-report.md`): the
   same scene, the shadow edges a little softer with PCSS.
10. ~~**Water as a surface kind in the simulation**~~: done 2026-11-26: a `water` component (an
    outline and a level, or the sea everywhere), `water.add`/`water.set`, `query.ground` and
    `sim.state` saying where it is water and how deep, a character wading by depth and refused
    beyond 1.5 m, and the renderer's water for one surface (`design/water.md`). Rounds in water
    since 2026-12-08 (`design/water.md`, *Rounds in water*: slowed, spent, a grazing one skips
    off). A `flow` on the water that carries what is in it along, a swimmer at the whole flow, a
    wader by a share of it, a loose body by drag, with `water_flow_mps` in the ground queries and
    `sim.state`: done 2026-12-08. Swimming 2026-12-05 and diving, breath under water and drowning
    2026-12-08 (`design/water.md`, *Swimming* and *Diving and breath*). The breath of a character
    that wades with its head under water, the block on, off or none, and the same death by
    drowning: done 2026-12-09 (`design/water.md`, *Diving and breath*). A river along a line, a
    `river` on the `water` component: a strip along a course with a level per point and a current
    that runs along it, read by every rule that reads an area, drawn as a sloped strip: done
    2026-12-08 (`design/water.md`, *Rivers*). A river that widens and narrows, `river.widths_m`
    with a width per point: who is in it and its strip follow the width, and it keeps its
    discharge (half as wide, twice as fast): done 2026-12-09 (`design/water.md`, *A river that
    widens and narrows*). A river that cuts its bed into the ground, `river.bed`: the ground
    under the water is lowered to a profile across the river's width (a flat floor, a bank up
    to the water's edge, a blend beyond), with the width at each point, derived as a road's
    levelling is (never stored, cut after the roads, the same bits natively and as wasm) and
    read by every reader of the ground, the ground queries, a wading or swimming character, a
    vehicle's wheels, the navigation mesh and the picture: done 2026-12-10 (`design/water.md`,
    *A river cuts its bed*). Sight under water: `visibility_m` on the water (10 m
    by default), each metre of a line of sight under its surface takes `1 / visibility_m` of the
    range from the line, from either side of the surface, for what a character sees, what a
    behaviour knows and `query.line_of_sight`: done 2026-12-09 (`design/water.md`, *Sight under
    water*). The pose of a swimmer and of a diver, and a drowned body floating with its chest at
    the surface: done 2026-12-09 (`design/water.md`, *The pose in the water*). Open: several
    surfaces in one picture.
11. ~~**Collision from a model's own geometry**~~: done 2026-11-26: the `mesh` collider takes a
    box per node named `*_collider` or `*-collider` in the glTF (not drawn), else a box per mesh
    of the finest level; the host measures them as the bounds, the spatial index holds them, and rays, lines
    of sight, projectiles and character collision use them (`decisions.md`). With it, a shape
    with `visible: false`: a collision helper drawn nowhere; and (2026-11-26, after a game found
    it refused) a model with `visible: false`, by `entity.set {visible}` on an entity whose only
    component is a model, on a running world too. The `convex` collider (2026-12-07): the
    convex hull of each collision mesh, built by the engine's own quickhull from the vertices
    where the node places them (a mesh turned in its file is met at its faces, not at the box
    around it), for a character's circle, rays, projectiles, swept shapes and rigid bodies; a
    model with `body` and one hull is a body of that hull. A collider left out is `auto`: the
    default its file declares in `asset.extras.gamecraft.collider`, else `box`
    (`decisions.md`). The `trimesh` collider (2026-12-08): every triangle of each collision
    mesh, placed where the entity places it, for models that never move (with `body` it is
    refused, naming `convex`): a character's circle, rays, lines of sight, projectiles, swept
    shapes and rigid bodies meet the triangles from either side, and an L-shaped wall leaves
    its inner corner free (`decisions.md`, `design/physics.md`; the oracle across targets is
    `trimesh-walls` of `gamecraft-wasmcheck`). A file may declare it for its models. The
    `decomposed` collider (2026-12-09): every collision mesh split into convex parts by the
    library's V-HACD, behind the physics adapter, for a model with `body` that is not convex: a
    body is one rigid body with one collider per part, so a crate keeps its hollow where the
    `convex` hull had a lid; the simulation makes the parts from the triangles handed over for
    `trimesh`, the same on every platform (`decisions.md`, `design/physics.md`; the oracle
    across targets is `decomposed-crate` of `gamecraft-wasmcheck`). Open: the parts reach half
    a voxel past the mesh (a body floats that far above the ground) and a cut face about two
    voxels past it, and a shape that needs more parts than its cap is merged, which may fill
    a hollow; and vaulting over a mesh wall. ~~A slope of a mesh as a walkable way to the
    navigation mesh (a block, as a tipped box is).~~ Done 2026-12-21: within the agent's
    `max_slope_deg` a sloped triangle of the collider is a surface at the height of its own
    triangles, column by column, and a steeper one the block it was (`design/navigation.md`,
    *What is an obstacle*).
12. ~~**A world finds its pack's assets**~~: done 2026-11-26: a world file finds the nearest
    `pack.json` above it (as engines find the project a scene belongs to), `--pack DIR` /
    `file.open {pack}` names another and the window, `run`, `info`, `render`, `play`, `serve`
    and `mcp` take it; the pack's assets are measured and handed over like a project's, and a
    world without one is told in one sentence. `project.export` says which pack and files its
    world needs (`decisions.md`); with `with_assets` (2026-11-27) it copies them into `assets/`
    beside the file, which every command then finds on its own. Open: a bundle in one file (M11).
13. ~~**Weapon animation without a skeleton:**~~ done 2026-11-27 (`design/animation.md`): the
    glTF node animations (translation, rotation, scale) are read and played, the triangles under
    an animated node as an item of their own that VisionCraft turns in place
    (`Renderer::set_instance`, pinned rev `cf8993a`). Clips are started by events: `fire` on a
    launcher's shot, `reload` on the reload its last shot starts, `dry` on a trigger pulled on an
    empty magazine; the simulation tells them in `sim.step`'s `shots` (never hashed). Recoil is
    a short kick on what fired and on the first-person camera, on a damped spring. Muzzle flash
    is a light and an emissive quad for one or two frames. All of it is render-side: no pinned
    hash moved. Done 2026-12-08 (`design/clips.md`, *Looping clips and blends*): a clip loops
    and blends where its file says so (`loop`, `blend_s` in `extras.gamecraft`), a model
    autoplays a clip (`asset.extras.gamecraft.autoplay`), a play starting over another on the
    same node blends in from the pose that showed over 0.15 s (per clip in the file), and a
    host without a window (`view.render`, MCP) is handed the steps' shots by the session
    (`Session::shots`), from the list the window takes them from too (`Session::take_shots`),
    a shot `sim.fire` fired in the standing tick included; the answer's `stats.shots` says
    what the picture showed (`decisions.md`); no pinned hash moved. Open: the first-person
    camera of a picture does not take the picture's spring kick of the player's own shot
    (`Game::camera_kicked`, with reduced motion); a play seen in a cell's far level; a play's
    own blend time from a host (today the file's or the engine's); skinned characters stay in
    M6.
14. ~~**Attachments as separate models on sockets**~~: done 2026-11-26: a model's mount points
    are glTF nodes `socket_<name>` (position and full rotation), measured by the host as the
    bounds are; an attachment is a model of its own on the `model` component (`attachments`, a
    tree readably nested, at most 8 levels and 64 per entity, written only when there is one),
    placed by the composed transform and drawn as its own item at the socket's full rotation,
    following its entity between ticks. `attachment.add`, `.set`, `.remove` (refuses while the
    attachment holds any, or `cascade`) and `.list` (`design/attachments.md`). The simulation
    treats an attachment as part of its root entity: since 2026-12-06 one may declare a
    collider and a mass of its own (`attachment.add` and `.set`, `collider` and `mass_kg`), which
    are the root's: its collision (a character stops at a bayonet's tip; a round and
    `query.raycast` name the mount they hit, `attachment`), its body's mass and centre of mass
    (a 200 kg rack tips a car), and what a character carries; merged into its cell's far level
    with its root when it is drawn as far (`design/attachments.md`, *A mount's collider and
    mass*). A suppressor's `silences_db` is built (2026-11-29: `design/sound.md`), and since
    2026-12-08 a mount declares what it changes about its weapon: `recoil_scale`, `sway_scale`
    and `aim_zoom` (a share of the kick of its shots, of the sway of its sight line, and a
    magnification of the aim while the shooter aims), the factors of the weapon's tree
    multiplying in the order of the tree, read live by the simulation, by the window and by
    `view.render`, and said combined by `sim.state` and `entity.get`
    (`design/attachments.md`, *What an attachment changes about its weapon*). Open: what else
    an attachment changes besides its silencing, its collider, its mass and its factors (its
    accuracy, its zero, a bipod's stance rule), when the first pack needs it.
    A socket declares the nodes a mount on it hides (2026-11-27, after a game asked for it): its
    glTF node's `extras.gamecraft.hides`; left out at every level of detail and in the far
    levels, drawn again when the mount comes off. `asset.list` names a model's nodes (`nodes`)
    and what each socket hides (`hides`); `attachment.list` says what is hidden on each model
    (`hidden`) and what each mount hides (`hides`) (`decisions.md`). A socket also declares the
    sockets a mount on it covers (2026-11-28, after a game found two attachments on one covered
    rail stretch): its glTF node's `extras.gamecraft.covers`; `attachment.add` refuses on a
    covered socket and on a socket with a mount on one it covers, naming the mount
    (`decisions.md`).
15. ~~**Several water surfaces drawn in one picture:**~~ done 2026-11-26 on VisionCraft's
    integration rev (`41e92ca`, with item 9): water everywhere is the sea (one per scene), every
    outlined area a pond, a flat mesh item at its level with a water material; VisionCraft ranks
    the surfaces for the planar reflections (`Quality::water_planes`: low 0, medium 1, high 2)
    and `view.render`'s `stats.water` says of every surface in view how it was reflected
    (`planar`, `screen_space`, `environment`), by entity and level. An outline is cut into
    triangles by ear clipping (a bow tie into its two lobes, as the simulation's even-odd rule
    covers it). The sea's `flow` is passed to VisionCraft since 2026-12-08 (a flowing sea is
    drawn as a river). Open: a coastline for the sea, the ground dropping under the water, a
    flowing outlined area drawn flowing (a pond's material has no flow).
16. ~~**The time to open a large project, measured per phase:**~~ done 2026-11-26.
    `project.open` answers `timings_ms` (`packs`: the files read, `cells`: the cells resolved
    into one world, `assets`: the models measured, `heightmap`, `terrain`: the tile cache,
    `document`, `index`, `total`; a phase a project does not have is null) and the window prints
    the phases in one line, then its simulation's start (the validation, the hash, the solids
    and the spatial index) and, after the first frame, that frame's parts (the model files
    read, the scene built and uploaded, the draw). On a generated project of 300 301 entities in
    cells (release, the build server): the open 7.1 s, of which the cells 7.0 s, the files 0.06 s
    and the terrain cache 0.04 s; the simulation's start 2.2 s; the first frame 10.9 s, of which
    the scene 7.5 s. The largest cost that could be cut safely was cut: the resolved world was
    written as 84 MB of JSON and parsed again (2.8 s); it is now read from the value it is
    assembled into (`World::from_value`), 8.1 to 8.6 s before, 7.1 s after, the same world. Done
    2026-11-29, the typed read: each line is parsed once, straight into its entity, and the world
    is assembled typed (`World::from_document`), no JSON value per entity; a file with a removal
    or a wrong line is read again as values, so no refusal changed. Measured with the CLI on the
    same generated project (it opens with an indexer; release, the build server under a load of
    17 to 41, ten interleaved runs each): the `cells` phase 9.1 s at the median before (6.7 s at
    the least), 5.5 s after (4.3 s at the least); the whole open 18.1 s before, 15.1 s after, of
    which the index 8.0 s and 8.4 s. What the 5.5 s of the cells phase is (a temporary profiling,
    the same runs): reading the files typed 1.0 s, the cells merged 0.2 s, the layering 1.0 s,
    the world placed and validated 1.1 s, the root pack's files normalised against the loaded
    world (`own_of`) 1.1 s. The index is kept while it is current (done 2026-11-29: keyed by the
    content of the files, reused by the next open of the same files, brought up to date by
    writing only the rows that differ; on the same project and machine the index phase 7.2 s
    became 0.1 s and the open 13.3 s became 5.8 s; numbers in `docs/design/projects.md`, *The
    index*; the decision in `docs/decisions.md`). Open, in order: `own_of` (could wait for the
    first save); the two more copies of every entity between its line and its world (the cells
    merged and the layering, 0.4 s);
    the first scene build (7.5 s here, 19.5 s on the play test's project of 525 000 entities);
    the simulation's start (the state hash serialises the whole world once).
    Done 2026-11-29, the rest of the cells phase, without changing a byte that is read, written
    or hashed: a layer split into cells is read through its cells and no longer copied into one
    list; the layering keeps its index of string ids for the parents and the root pack's files,
    which each built their own; each line's id is looked up once; the root pack's lines are kept
    as they are written and a line is made anew from the world only where the world says more
    than the line does (a line without `components`, an instance whose overrides are its
    prefab's own or in another order), so a project the engine wrote is not normalised at all;
    `World::from_document` puts the entities straight into the world's map instead of into a
    sorted map first; and every check makes the name of a field only when there is an error to
    name it in (six formatted names per entity were made on the way in). Measured the same way
    (the CLI, release, the build server under a load of 17 to 56, seven interleaved runs each):
    the `cells` phase 4.8 s at the median before (4.4 s at the least), 2.4 s after (2.2 s at
    the least); the whole open 12.8 s before, 10.2 s after, of which the index about 7 s either
    way. Per sub-phase (a temporary profiling, two quiet runs each): the files read typed 1.0 s
    (not changed); the cells merged 0.2 s, gone; the layering 0.9 s to 0.6 s (the id index
    0.25 s and the copy of each line into its slot 0.2 s); the world placed and validated 1.2 s
    to 0.5 s (the parents 0.1 s, the id index 0.3 s gone; `World::from_document` 0.7 s to
    0.3 s: the insert into the entity map 0.08 s instead of a sorted map and a second walk,
    the checks 0.4 s to 0.15 s); the provenance 0.15 s; `own_of` 1.3 s to 0.03 s. Open, in
    order: the index (dropped and rebuilt in full at every open, 7 s here; a fingerprint of
    the files would let an unchanged project keep it); the typed read of the files (1.0 s, in
    serde_json); the layering's id index and the copy of each line into its slot (0.45 s: the
    copy is what the world is built from while the root pack's lines are kept for a save);
    the first scene build (7.5 s here, 19.5 s on the play test's project); the simulation's
    start.
17. ~~**The window follows the player of a project, and says whom**~~: done 2026-11-26 (a play
    test saw the framing view of a project that was believed to hold one character). The window
    frames the whole world only when the world it opened has no character, or the player's
    camera is not valid; it now prints which character it follows (name, id, first or third
    person) before its first frame and whenever that changes, or why it frames. The player (the
    first character in id order) is looked up, not searched for, every frame: one lookup
    against a world of half a million entities. Checked: a project folder with one character,
    one added through the commands and saved, a character added or removed while playing, F5.
    Done 2026-11-27, from the play test's next remarks: the world says how it is seen (`view` in
    the document: the starting view, whether the third person may be chosen, the crosshair;
    `view.set`; `decisions.md`), the window honours it (F1 does nothing where the third person is
    forbidden, `gamecraft --view first|third` is refused then), and `--follow NAME` picks the
    character in a world with several (an unknown name is refused, listing the characters).
18. ~~**The exposure of the picture: a compensation in stops on top of the automatic one**~~ done
    2026-11-27. A dark albedo (2 to 5 %) in direct sun rendered mid-grey to beige, so what is
    black read khaki in the sun. VisionCraft (pinned rev `41e92ca`, and its main) has a manual
    camera exposure (`Renderer::set_exposure`) and AgX as its only tone map; it has no tone-map
    operator to choose and nothing in `Quality`, the sky, the photo or the `Lens` (`decisions.md`,
    2026-11-27). So `environment.set {exposure}` is a compensation in stops on top of the
    automatic exposure (-8 to 8; +1 one stop brighter, -1 darker, 0 the automatic exposure
    alone), written only when it is not 0, so a world without it keeps its text and its hash
    (pinned). The window and every picture follow it; `view.render {exposure}` takes one of its
    own for a picture, and its answer's `exposure` says what was used. Checked in a picture:
    a box of 3 % albedo in the noon sun, at 0 and at -1 stop, is measurably darker (the GPU
    test `a_lower_exposure_darkens_a_dark_box_in_the_sun` writes
    `out/exposure-box-before.png` and `out/exposure-box-after.png`). Open: VisionCraft's `Look`
    (neutral, natural, vivid: a daylight lift, contrast and saturation on top of AgX) can be
    exposed the same way when a world wants it; a tone-map operator waits for VisionCraft.
19. ~~**The dot of a red-dot sight**~~ done 2026-11-28, from the owner's remark that a
    realism-first game has no crosshair and then nothing to aim with. A node of an optic's glTF
    declares its reticle in `extras.gamecraft.reticle`: the dot's radius in minutes of arc, its
    colour and brightness, and the lens's clear radius (else the node's scale); the node is the
    centre of the lens and its -Z the sight's line. Read with the sockets, listed by
    `asset.list`, in nothing of the state hash. The renderer draws the dot where the sight's line
    meets the far distance, for an eye within the lens: it stays on the same far point however
    the eye moves behind the lens, is hidden by what stands between the eye and the lens, and is
    not there out of the lens or in front of it (`design/attachments.md`, *A reticle*;
    `decisions.md`). Checked on the GPU through a test optic (`crates/gamecraft-render/tests/reticle.rs`,
    `out/render-reticle.png`). The first-person view model that brings the eye to the
    lens when the player aims is the held weapon (M10, done the same day). Open: the dot added
    to the light of the scene instead of blended, and cut to the lens's silhouette (both wait
    for VisionCraft's overlay).
20. ~~**The first scene of a large project, measured per phase and cut**~~ done 2026-11-29. On
    the probe project of item 16 with its far levels cached (300 301 entities, 50 000 prefab
    houses of five boxes, 300 roads of 8 km, a flat 8 km at 4 m; release, the build server, a
    software adapter, `gamecraft-cli serve`, one `view.render` of 64 by 36), with temporary
    clocks around the phases of the scene's sync (`view.render`'s `scene_ms`): of 10 s (8.1 to
    8.6 s on a quiet machine) the roads take 5.5 (the drape of 2 400 km of road over 2.6 million
    visits of terrain cells 2.9; the upload of their 992 chunk meshes 2.1), the far levels 1.5
    (the upload of their 11 746 meshes 0.56; placing the 250 000 entities 0.26; reading the
    4 172 files 0.2; decoding them 0.17), the terrain 1.3 (1 025 chunk uploads 0.85; their
    meshes built on the CPU 0.4), and about 1.4 s of per-entity work (the scene's key 0.3, the
    shapes' items 0.23 to 0.35, the plan 0.23, fifteen walks of the entities 0.35, the blocks'
    placing 0.1, the scene's box 0.09). Cut with the same picture and the same hashes: a
    road's drape skips the terrain cells its pieces only touch (a quarter of those it visited:
    a separating-axis test says so before anything is sampled or clipped), a road's polygons
    join the chunk mesh written last without a lookup per polygon, and the far levels' plan
    keeps one map per cell and a hash map by entity id instead of five trees. Both versions
    side by side in one process: the drape 3.0 to 2.8 s, the plan 0.22 to 0.16 s. End to end,
    the old and the new binary alternating on a loaded machine, ten undisturbed pairs: 11.4
    to 8.9 s at the median, the new one faster in all ten. Open, in order of what it would
    give: (1) VisionCraft's mesh arena starts at 65 536 vertices and doubles, copying all it
    holds at every doubling: 2.0 to 2.8 s of the scene (measured with it starting at 33 million
    in a scratch copy; its `pack_mesh`'s byte-wise appends are nothing, measured); reserve it
    or grow it without copying (a VisionCraft change). Both came with VisionCraft v0.2.1 (an
    arena grows by copy only up to 2 Mi vertices; `Renderer::reserve_meshes`), and from the pin
    of v0.2.2 (2026-11-30) GameCraft asks for the room of a project's models before it uploads
    them (`decisions.md`, *mesh room reserved on open*); the roads', the terrain's and the far
    levels' meshes are not reserved yet, and the scene was not timed again. (2) Each static
    entity is placed twice for the far levels (0.36 s) after the plan's walk had it at hand. (3)
    `far_cache::load` resolves the whole path of every file (0.2 s). (4) Fifteen walks of the entities (0.35 s):
    one. (5) The drape's polygons keep their own vertices (3.6 million for 5.65 million
    triangles). (6) A camera at street level gets every far level and terrain chunk of the map
    at its first scene: loaded per frame by distance, as the horizon blocks are merged.
    Outside `scene_ms`, `WorldRenderer::new` compiles VisionCraft's pipelines: 40 to 76 s on
    the software adapter, most of the time to a first picture there.
21. ~~**A real night: the moon and the stars of the world's clock, a dark night, and an exposure
    that follows the light and adapts like an eye**~~ done 2026-12-01, from the first game's
    wish (a valley at night) and a night battle in a real place (`design/clock.md`, *The
    night*; `decisions.md`, 2026-12-01). The moon of `environment.moon()` is drawn and lights
    the ground with `moon_illuminance` through the air of its elevation; the stars turn with
    the sidereal time and come out between civil and astronomical twilight; a world without a
    clock keeps the sky it had. `environment.dark_night` (on where the clock runs, off
    otherwise, written only when set) leaves out the night sky's floor, so a moonless night is
    black but for the lamps. The exposure follows the sun by day and in a dark night the moon
    (full EV -3, quarter -4), the starlit sky (-2.5) or a lamp by what it lights (0.8 for a
    lantern in the hand, 5.8 for a weapon light's wall; 1 to 3 at the eye until 2026-12-02),
    and the window's adapts as an eye does (half the way into the dark in 3 s, into the light
    in a quarter of a second: estimates). With it the near plane through the eyes became 1 cm
    with no far plane, on VisionCraft's reversed-Z buffer (v0.2.4), and a rifle at a cheek weld
    is drawn to its rear face (below; `decisions.md`, 2026-11-30 done). Checked in stills of
    the valley at full-moon midnight and at moonless midnight, by their numbers
    (`crates/gamecraft-render/tests/night.rs`). The lift of the decals followed on 2026-12-07:
    sized by the reversed buffer, eight of its steps at the distance (`decisions.md`, *The lift
    of a decal is eight steps of the reversed-Z buffer*). Followed up 2026-12-02 for lamps: a lamp is metered by the
    ground it lights, a spot's strength is candela along its beam or lumens in its cone (a spot
    in candela drew `4 pi` over its cone's angle times too bright), checked in stills of a
    weapon light, a torch and a lantern on a moonless night
    (`crates/gamecraft-render/tests/lamp_metering.rs`; `decisions.md`, 2026-12-02).
  - ~~**Warm bounce in the shade**~~ done 2026-12-03: `environment.ground_albedo` (optional
    `[r, g, b]`, linear, written only when given; `environment.set`, running worlds too) is the
    albedo VisionCraft's `set_bounce_albedo` gets, so shade takes the colour of sand instead of
    only the sky's blue (`design/clock.md`, *The bounce*;
    `crates/gamecraft-render/tests/ground_bounce.rs`). Worlds without it draw as before.
22. ~~**What a lens shows far away, and the eyepiece that stayed over the view**~~ done
    2026-12-06, from a look through a 4x sight: a character 300 m away was drawn at 78 % of its
    height because its worn items were culled at a draw distance in metres (trousers at 271 m,
    a head wrap at 161 m), and a third-person picture after a look through the scope had the
    scope's black disc over it. A view's field of view now scales every distance of detail as
    it magnifies, from the rule's reference view of 60 degrees (`culling::field_scale`, told to
    VisionCraft as its view distance and multiplied into what the renderer chooses itself;
    `decisions.md`, 2026-12-06): through a 4x lens a character 300 m away wears what it wears
    75 m away through the aimed eye, and beyond the lens's reach the cap stays. The lens frame
    belongs to the view that looks through it alone. Checked on the GPU
    (`crates/gamecraft-render/tests/lens_lod.rs`, pictures `lenslod-*.png`;
    `apps/gamecraft-cli/tests/sights.rs` through the protocol). Open: the distances of plants
    (VisionCraft's own rule) do not follow the field.
23. ~~**Buildings keep their footprint**~~ done 2026-12-06: the `shape` kind `prism`, an
    outline with holes extruded over `height_m` (`entity.add`, `entity.set`,
    `entity.set_component`, prefab children; `decisions.md`, *A prism keeps a building's
    footprint*). The rings are checked with named limits (3 to 256 points a ring, 16 holes, 512
    points together, 0.01 m between points, 0.01 m2 of area; a ring that crosses, touches or
    holds another is refused naming its field), read whichever way round they are written and
    stored the one way round (one given the other way is reversed; `entity.add` says so in
    `notes`); a prism without a `body` stands upright unless it is below a parent, which
    tilts it as it carries it (2026-12-19). Characters are pushed out by its walls and
    round its inner corners, a ray is cut through its walls, roof and floor (wall by wall, so a
    courtyard measures the wall it is in), a line of sight and a projectile meet it, the
    physics holds its surface as a fixed triangle mesh a body rests on, the navigation raster
    takes its rings as spans, and the renderer draws its walls and flat roof (near: merged per
    cell and colour; far: into the levels of a cell). `geodata.import` places a building as a
    prism over its own outline with its courtyards as holes, a box only where the outline is
    refused. A world without a prism keeps every hash: the kind is the last of the enum, the
    three fields are written only when set, the far levels write a prism's rings only for a
    prism, and the physics inserts its collider only for one (`prism-footprint` is the
    wasmcheck oracle; no hash moved). ~~Open: a prism that is a rigid body, a prism tilted or
    swept along a slope.~~ Done 2026-12-08 (`decisions.md`, *A prism with a convex outline is a
    rigid body*): a prism with a `body` is the hull of its extrusion (a convex outline of
    at most 128 points, no holes: the document refuses the others, naming the corner, the
    holes, the count or the base), it tilts as it tumbles and a ray, a character, the raster
    and the index meet it turned; `shape.base` `terrain` takes a standing prism's walls down
    to the ground under each corner from one function (`Shape::bottoms_on`) for the physics,
    the rays, the characters' solids, the raster and the renderer, and the collider follows a
    change of the ground under a running world. `prism-body` is the wasmcheck oracle; a flat
    prism and a world without one keep every hash.

**Done when:** an agent builds a world of at least 4 km from commands alone (edited terrain,
forests, roads, a town of prefabs), saves it as a project with a mod layered over it, loads it
again to the same state hash, and pictures at ground level and from above show no holes and no
popping inside the stated distances of detail.

## M4: Physics

Rigid bodies, colliders from shapes and models, ray and shape casts, joints, then vehicles. All
deterministic. Decided 2026-11-28: Rapier (`rapier3d-f64`, pinned, `enhanced-determinism`)
behind one module of `gamecraft-sim` (`decisions.md`); the ten steps are in `design/physics.md`.

Step 1, the dependency, the adapter and the oracle, is done (2026-11-28). `rapier3d-f64` 0.36.1
is pinned in the root manifest with `enhanced-determinism`, and only `gamecraft-sim` depends on
it, behind `src/physics.rs` (AGENTS.md rule 19): bodies by entity id, fixed cuboids and
triangle-mesh grounds, dynamic cuboids and balls with a mass, a tick of four substeps, poses and
velocities read back and a state hash per dynamic body, everything checked before it enters. The
spike's scene is the scenario `physics-600-ticks` of `gamecraft-wasmcheck`, hashed every 60 ticks
of 600: its native hashes are pinned, and `cargo xtask wasm-hash` and CI compare them with wasm.
`Sim` steps no body yet, no command exists, and no pinned hash moved.

Step 2, orientation in the document, is done (2026-11-28). An entity has `pitch_deg` and
`roll_deg` beside `rotation_y_deg`: -180 to 180 each, 0 unless given, written only when they
are not 0, so a world file without them is byte for byte what it was. The order is yaw about
+Y, then pitch about the entity's own +X, then roll about its own +Z, and the quaternion is
glTF's and VisionCraft's (`decisions.md`, `gamecraft_math::Orientation`). `entity.add`,
`entity.set` and `prefab.spawn` take them, `entity.get`, `world.inspect`, `sim.step` and
`sim.state` report them; the renderer draws a tilted shape, model, plant, cable or decal turned;
rays, the solids and the spatial index meet a tipped box by its corners (a ramp is walked, a
rolled wall stops a walker where it stands); the children of an instance follow its tilt. An
upright entity takes the code paths it always did, to the bit: no pinned hash moved, and
`cargo xtask wasm-hash` is bit-identical for all seven scenarios. A character stands upright
(a tilt on it is refused). The scatter lays its copies on a slope (`entity.scatter {align:
"slope"}`, 2026-11-28). Not yet: the solids of a tipped cylinder are its box.

Step 3, the static colliders, is done (2026-11-29). While a world has a dynamic body, the
terrain, the solid shapes and the solid models are colliders of the physics behind the adapter,
turned by the full orientation: the terrain as the library's height field with every cell cut
along the engine's own diagonal (a status bit of the library; no triangle mesh is needed), so
the library's ground under a ray equals `query.ground_height` at three points of every cell of
the example world within 1e-6 m; a shape as a cuboid, a cylinder or a ball; a model as its
boxes. Characters keep the M0 solids and index (a body's shape is no solid to them until
step 5). A world without a body keeps none of it and
steps no physics, so no world before this step pays anything, and no pinned hash moved.

Step 4, the dynamic bodies, is done (2026-11-29). The `body` component
(`mass_kg`?, `friction`?, `restitution`?, written only when set; defaults 500 kg/m3 of the
shape's volume, 0.5, 0) makes an entity's shape, or its model's bounding box, a rigid body of
the physics: one step a tick after the characters have moved, and each body's position and
three angles written into its entity, only when they changed. `body.add` and `body.remove` are
World commands on the component; `body.set_velocity`, `body.impulse` and `body.teleport` act
between two ticks and are recorded in the journal, which replays them. The state hash gains
every body's pose, velocity and sleeping flag, written only when there is a body.
Oracles: a cube falls the closed-form distance, one dropped from 2 m sleeps within 300 ticks,
one pushed at 4 m/s slides about the Coulomb distance and stops, a change taken over is the
whole take-over to the bit with bodies after ticks, a journal with every body command replays,
and `bodies-600-ticks` of `cargo xtask wasm-hash` (fourteen bodies thrown onto a terrain by
the world's seed and driven by the body commands) is bit-identical
natively and in wasm with its native hashes pinned. No pinned hash of a world without bodies
moved. A world with more solids than the physics world's cap (65 536) leaves the rest out,
named in `problems`. Steps 3 and 4 and their review fixes merged on 2026-11-30.

Step 5, characters and bodies, is done (2026-12-04). Walkers meet the current shape of moving
bodies, climb tilted boxes and ride their supports. Kinematic capsules contact bodies of up to
100 kg, and a blocked step can apply a bounded push. The command tests cover climbing a ramp,
riding a crate, pushing 20 kg and stopping against 2000 kg, with journal replay. The
`character-body-lanes` scenario checks a one-metre crate's footing and compares checkpoints
natively and in wasm.

Step 6, the queries and the collision layers, is done (2026-12-04). `physics.set` gives a world
up to 16 collision layers; a `collision` component puts an entity on one and names those it
collides with, and two colliders meet only when each lets the other through (bodies, solids,
the terrain, a character's capsule and a walking character's circle alike). While a simulation
runs, `query.raycast` meets the rigid bodies and the characters, `query.shape_cast` sweeps a
box, a sphere or a capsule, `query.overlap` lists what a placed shape overlaps, and
`query.contacts` says what touches a body; each takes `layers` except the last. A body with
`events: true` raises a `hit` event when a contact begins. In a world nothing moves in the
queries answer from the document's own shapes. No pinned hash moved.

Step 7, joints, is done (2026-12-04). A joint is a component, document data beside the `body`
it needs: `fixed`, `revolute` (with limits and a motor), `prismatic`, `spherical` (a cone) and
`distance` (a rope has no minimum), from an entity to another or to the world, with an anchor
in each. `joint.add`, `joint.set` and `joint.remove` edit it and the running world takes the
change over from the next tick; `joint.inspect` reads a joint's angle, offset, swing, length
and the force and torque it carries. A joint is made where the bodies stand, so nothing snaps,
and what a hinge measures stays from one change to the next while its anchor, axis and other
do. `docs/design/physics.md`, *Joints*. The `joints-hinge-rope-chain` scenario (a door on a
hinge pushed open at its limit, a pendulum on a rope, a chain of three boxes, a `joint.set`
while it plays) is pinned natively and compared in wasm; no earlier pinned hash moved. A
motor-driven hinge matches its closed form to a tenth of a degree. Next are vehicles.

A character takes a body in its hands and throws it, done (2026-12-05), for Tumble, whose
balls nobody could throw by hand. A `throw` block on a `character` (the heaviest body it takes,
20 kg by default; 5 to 18 m/s over a second of charge and 10 degrees up over where it looks)
lets it take the light dynamic body it reaches and faces: a press of `interact` or
`body.pick_up`, carried in front of it, out of every collision group and brought to its hands
after every tick; a press of `interact` with something in its hands puts it down; the primary
action held charges and lets go to throw, as `body.throw` does for a script. What it
holds and how far the charge is are in the state hash only while it holds something, so no
world that takes nothing up moves; the events `picked_up`, `put_down` and `thrown` reach the
triggers, `held(e)` and `id(e)` its conditions. The HUD gains an `arc` widget over
`throw.arc`: the dotted path of the throw, from the simulation's own maths, drawn depth-tested
where the body would go (`design/physics.md`, *Pick up and throw*; `design/hud.md`). Oracles: a
throw leaves at the speed of its charge and lands where ballistics says within a few
centimetres; `tumble-person` is pinned natively and compared in wasm.

Step 8, vehicles: **the vehicle itself is done (2026-12-05).** A vehicle is a component on an
entity with a `body`: its wheels are data (a position in the entity's own frame, a radius, a
spring's rest length, stiffness and damping per kilogram of body, a grip, `drive` and
`steer`), with the lock, the engine's and the brakes' force, the rolling resistance and the
drag. The library's ray-cast controller sits behind the physics adapter, stepped after the
library's step in id order; its springs are handed the velocity the body moved with, so a
vehicle sags by exactly `g / (wheels x stiffness)`. Driving is input by the vehicle's own id:
`sim.input {entity, throttle, steer, brake}`, held until replaced (seats are left for later).
`vehicle.add`, `vehicle.set` and `vehicle.remove` edit the document and the running world takes
the change over; `vehicle.inspect` and `sim.state` read the speed, the yaw rate, the input and
each wheel's contact, suspension, steering, force, spin, its tyre's slip and forces, and the
impulses. The oracles on flat
ground are tests: a straight line at the closed-form speed (the engine's force against the
drag and the rolling resistance), a turn of the bicycle radius, a stop within the braking
distance, the sag, a change while playing equal to the whole take-over. The
`vehicles-straight-turn-stop` scenario (a drive, a turn at half lock, the lock narrowed with
`vehicle.set` while it plays, a stop, the vehicle taken off) is pinned natively and compared
in wasm; no earlier pinned hash moved. `docs/design/physics.md`, *Vehicles*; `decisions.md`,
2026-12-05. **What is left of step 8** is the rest of this list, built as the example games
ask for it.

Step 9, performance and limits, is done (2026-12-06). What a tick did is counted, as
`Sim::solid_tests` counts pushes, and `sim.state` reports it as `work`: awake and sleeping
bodies, contact and touching pairs, joints and the wheel casts of the tick, taken from the
library's own state after the step, the same on every run and in no hash (`decisions.md`,
2026-12-06: there is no `sim.stats` command). The budget is the plan's start, 1,000 awake boxes
at 60 ticks a second headlessly on the build server, and it holds with a margin of two at the
least: the pile of 1,000 boxes costs 3.6 to 5.3 ms a tick while it lands and 6 to 8 ms while
it lies awake, 0.15 ms asleep, against 16.7. The gate is the count (a lattice of 1,000 boxes is
counted tick by tick, the same in two runs); the clock is an ignored release test that prints
the table, and `cargo xtask wasm-hash --time` says what each scenario costs natively and in
Node. A profile of the pile says the library is a quarter to a third of a tick and the engine's
bookkeeping of a moving body the rest; a cheap way out was measured to nothing and dropped.
The caps are 8,192 bodies, 4,096 joints and 256 vehicles, refused by the validation of the
world with the entity that tipped the count and the limit. The scenario `physics-pile` (the
pile through the simulation, the counts in the labels of its hashes) is pinned natively and
compared in wasm; no earlier pinned hash moved. `docs/design/physics.md`, *Performance and
limits*.

Step 10, the documents, is done (2026-12-06): `architecture.md` (the order of a tick, the
hash, the boundary, the counts and the caps), `control-protocol.md`, `agent.md` (what a tick
did, and a second worked example, the crate yard, that the tests run) and this file.

Step 8, vehicles, is wider than the wheels of `design/physics.md`. It also covers what a player
needs from one, so that a game can make its vehicles drivable without engine code of its own:

- the `vehicle` component: wheels with radius, suspension, drive and steering, a mass and a
  centre of mass, and a top speed (**done 2026-12-05**, the mass and the centre of mass being
  the body's and the top speed what the forces give; since 2026-12-09 the body's
  `centre_of_mass_offset_m` moves that centre from where its colliders put it, with the same
  mass and inertia, so a pack lowers a vehicle's centre to make it dive less under braking:
  `design/physics.md`, *The centre of mass*; and since the same day the braking oracle measures
  the dive while the car rolls, 0.95 to 0.97 of the springs' closed form, and at the peak of
  the stop, 1.16 of it: `design/vehicle-dynamics.md`, *Step 1*, *As built*);
- seats with roles (driver, gunner, passenger), entering and leaving by an action, a seated
  character carried with the vehicle and hit inside it (**done 2026-12-08**: by `interact`,
  into the nearest free seat with a door, out by the seat's door, and `seat_next`/`seat_previous`
  inside; and a round through the cabin goes on into the seated characters; since the
  follow-up of the same day the one seated is drawn sitting, a pose made from its skeleton,
  and the seat's eye is where the simulation has the player's eyes; since 2026-12-09 a seat's
  `weapons` (true) says whether the one in it may use the weapon it carries of its own: false
  keeps it quiet while the character sits there and the picture draws it lowered, a seat's
  mount is served as ever, and no hash changes; `design/physics.md`, *Seats*; and since
  2026-12-09 a seat's `cushion` and `feet` fit the seated pose to the seat, the hips on the
  cushion and the legs folded to the floor, knees up on a low seat and the head under the
  roof, with the occupant's eyes and its own shots over the cushion, and `posture: "stand"`
  puts a gunner standing in its ring; since a follow-up of the same day perception, cover and
  sound take those eyes from where the seat puts them, through `Sim::eye`, and `entity.get`
  and `vehicle.inspect` report them as `eye_m`; seats without them are as before, no hash moved;
  and since 2026-12-23 a seat names a `clip` of its occupant's own, points for its `hands` on the
  vehicle, its mount or its `steering_wheel`, which turns with the wheels, and a still's gait
  follows from the ticks, `animation.md`);
- a wheel with parts of its own (**done 2026-12-23**): everything under a `wheel_<i>` node (a
  rim, a hub cap) is drawn with the wheel in the vehicle's own row, at every level of detail,
  and `model.check` names what hangs there and is never drawn; a mount's flash stands at the
  mount's muzzle in the first person, and no two flashes of a burst are one star
  (`design/animation.md`, `design/physics.md`). Open: a coarser level whose node has a scale of
  its own is drawn at that scale twice;
- hit zones with armour from data (**done 2026-12-08**): each wheel, the engine, the fuel tank
  and the cabin, a round's penetration card against the armour along its path, a flat tyre that
  pulls to its side, a dead engine that coasts, a tank that leaks, `vehicle.repair`, the events
  `vehicle_hit` and `vehicle_disabled` (`design/physics.md`, *Vehicle damage*; fire is open);
- partial damage of a zone and the damage kept in a saved world (**done 2026-12-20**): an
  `engine` zone's `torque_at_health` curve makes the engine's torque fall with its health
  (the force model and the drivetrain, against the closed forms of the top speed), a tyre's
  `puncture_below` and `leak_kpa_per_s` lose its air until it is flat, its spring following,
  and `health_now`, a tank's `fuel_l` and a punctured tyre's `tyre_pressure_kpa` are written by
  `sim.stop` with `keep` and read back to the bit (`design/physics.md`, *Partial damage*);
- the event of a tyre that runs out of air and the kept-wear scene (**done 2026-12-20**):
  `vehicle_tyre_flat {target, zone, wheel}`, said once on the tick a punctured tyre's last of
  air goes (the tick the closed form of the leak names), again after a repair and a new
  puncture, with no `who`, for triggers and scripts; and the `vehicle-wear` scene of the wasm
  check: an engine hurt to its curve's share and a punctured tyre, the run kept, the kept world
  started again and driven on until its tyre runs out, the same bits natively and as wasm
  (`design/physics.md`, *Vehicle damage*);
- a kept world keeps who sits in which seat (**done 2026-12-20**): `sim.stop` with `keep`
  writes each seated character's seat into its `character` (`seated {vehicle, seat}`, by id,
  nothing where nobody sits) and `sim.start` seats the character there again, posed and seen
  from the seat as before and driving at once, from rest; a vehicle that is gone, a seat the
  vehicle has not and two characters in one seat are refused by name, and a save slot made
  with characters seated loads them seated (`design/physics.md`, *Seats*);
- `steer`, `throttle` and `brake` in `sim.input` (**done 2026-12-05**, by the vehicle's id), and
  the controls for them in the controls file (**done 2026-12-08**: the driving mode's layer, W,
  S as the back pedal, A and D with a steering rate, Space the handbrake);
- a camera for each seat: the driver's view, a gunner's optic, a view from behind where the
  world's `view` rule allows it (**done 2026-12-08**: a seat's `eye` in the first person, an
  orbit around the vehicle in the third);
- AI and game-master orders that drive (`gm.order` with a vehicle), after M7's steering;
- the sound of a vehicle (**done 2026-12-08**, vehicle sprint D): a `sound` block of its
  `vehicle` component with engine loops recorded at engine speeds (the two nearest the rpm
  crossfaded with equal power, each pitched by the rpm over its own, on load and off load by
  the throttle and the torque), tyre loops by the ground under the wheels and the speed, a
  starter, a shutdown and a gear change as one-shots, a cabin's low-pass from a seat; the
  session reports what sounds for a listener (`audio.vehicle.state`) and the window follows
  it; in no state hash (`design/sound.md`, *Engines*);
- oracles: a straight line at a known speed, a turn of a computed radius, a stop within a
  braking distance (**done 2026-12-05**), a vehicle that climbs a stated slope and not a
  steeper one. **The vehicle sprint (2026-12-08)**, `design/vehicle-dynamics.md`: a generic
  heavy 4x4 as data passes 0 to 100 km/h in 23.4 s, a top speed of 115 km/h, 80 km/h to rest in
  38.8 m, a turning circle of 15.5 m, a lane change at 60 km/h without lifting a wheel, a 20
  degree gravel slope, and the same car driven through the commands by input records and from
  the window's keys; the launch (an open clutch until the engine reaches its launch speed) is
  what it needed to start on a hill.

Vehicles follow the *Extensions* pattern: their own crate, a cargo feature, and a rule the game
turns on.

The vehicle models are the game's, not the engine's. What the engine asks of a vehicle's glTF
file, whatever tool made it: the parts the simulation moves as named nodes (each wheel and
its hub, road wheels and sprockets, a turret and a gun's cradle, doors and hatches), the
seats and camera points as sockets, and the collision shapes as their own named nodes. Step 8
documents those names and checks them at import, as M6 does for a skeleton.

**Done when:** a character stands on a crate and pushes it, a ray and a shot hit a body, a door
swings on a joint, and a four-wheeled vehicle passes the oracles of step 8 (a straight line, a
turn's radius, a braking distance, a slope), each deterministic natively and in wasm with pinned
hashes, and the physics example and the vehicle example play to the end.

## M5: Gameplay and scripts

Game rules as data and code that a pack can bring: inventories, damage, equipment, the game
mode. The scripting model is decided (`decisions.md`, 2026-11-29, *Scripting*): Rhai behind a
facade, a script is a rule that answers events with commands, and it keeps no state of its
own. With it, the first "military" pack: weapons, ballistics, damage.

Step 1, **expressions in triggers**, done 2026-11-29: the `if` of a trigger and the numeric
parameters of its commands take `{"expr": "..."}`, evaluated against the running world through
GameCraft's own portable maths (`design/scenarios.md`, *Expressions*; `expr.check`; the
`expressions` scenario of `cargo xtask wasm-hash`).

Step 2, **event scripts**, done 2026-12-04: statements and loops, a world `scripts` list
edited with `script.add`, `script.remove` and `script.list`, a shared operation budget per
tick and periodic `tick` events. Scripts queue commands as one transaction and replay from
the journal (`design/scenarios.md`, *Scripts*; the `tick-scripts` scenario of
`cargo xtask wasm-hash`).

**Inventories, asked for on 2026-12-03** (the sandbox game's contract *Inventory, looting and a
HUD as data*, its engine requests 33 to 37; the owner wants them fast): the engine holds the
mechanisms, a pack the things. In six slices, each a showcase release:

1. **Items and containers**, done 2026-12-03 (`design/inventory.md`): the `item`, `magazine`
   and `container` components, item prefabs, named slots with accept rules on tags and
   capacities in count, volume and mass, nesting at most four deep without cycles, the
   carried mass summed in a fixed order, `inventory.get`, `inventory.spawn`, `inventory.move`
   and `inventory.remove` for a game master; `entity.get` tells where an item is. An
   ammunition card may give `cartridge_mass_kg`.
2. **Several weapons and switching**, done 2026-12-03 (`design/inventory.md`, *Weapons*): the
   launcher on the held item and its magazine well, weapon slots on keys, switching with
   draw and holster times, reload from named slots, the round order per shot, a round in the
   chamber; a world of today keeps its hashes. The renderer draws the held item in the hands,
   first and third person, done 2026-12-03 (`design/held-weapon.md`, *Which weapon*).
3. **Transfer, loot and weight**, done 2026-12-03 (`design/inventory.md`, *Transfer*): moves
   by a character with reach, time and a queue, pick up,
   drop, find, a down body as a lootable container, events and trigger patterns, and the
   carried load as a curve on speed, sway and fatigue.
4. **The HUD as data** (M10): see there.
5. **The inventory screen** (M10): see there.
6. **A dropped item falls**, done 2026-12-07 (`design/inventory.md`, *A dropped item falls*):
   a dropped or thrown item is a rigid body at the hand's pose, of its mass, a cube of its
   volume, that falls, tumbles, slides off a slope, rests on a table and sleeps; asleep it is
   an item on the ground again, the same id. `inventory.throw`, `item_thrown` and
   `item_landed`, `sim.state` lists the loose items, a character passes what weighs less than
   `physics.loose_items.pass_over_kg` and meets the rest; the `item-tumble` scenario of
   `cargo xtask wasm-hash`.

Open: bleeding, which a HUD binding can read once wounds exist (a binding reads null until
then); ~~a dropped item rests on the ground where it lands, without tumbling, in these
slices~~: it falls, tumbles and rests as a rigid body since 2026-12-07 (slice 6).

Pulled forward on 2026-11-29 for the play tests (realism first; the ballistics research of that
day):

- ~~**Step 1, zeroing**~~: done 2026-11-29 (`design/ballistics.md`, *The sight*): a launcher's
  `sight_height_m` and `zero_m`, the bore under the sight line, raised by the elevation of the
  zero; behaviours and `query.aim` told about it.
- ~~**Step 2, materials, penetration and ricochet**~~: done 2026-11-29
  (`design/ballistics.md`, *Materials*). A `materials` table in the world document, a `material`
  component, the ground's `material` and `extras.gamecraft.material` on a model's collider nodes;
  a launcher's `diameter_mm` and `penetrator`; a round goes through a layer by its energy per
  front, stops in it with a depth, bounces off a grazing surface, is turned and tumbles after a
  layer; `penetrate` and `ricochet` events and triggers on them; a wasmcheck scenario.
  ~~`material.set` and `material.remove` while playing~~ (done 2026-12-07: `material.set` adds or
  changes a material, `material.remove` takes one out and is refused while a surface names it,
  both on the document and on a running world; `design/ballistics.md`, *As built: the table while
  the world plays*; the wasmcheck scenario `material-live`); ~~a hole and dust in the renderer
  where a round went through~~ (done 2026-12-03: `design/ballistics.md`, *As built: a hole and
  dust where a round hit or went through*); ~~a scuff where a round glanced off~~ (done
  2026-12-09: a ricochet off a surface that stays leaves a scuff, long along the round's way,
  in the same ring of marks and drawn by the same path; `design/ballistics.md`, *As built: a
  scuff where a round glanced off*); ~~marks on characters and rigid bodies~~ (done 2026-12-11:
  a mark is kept in the frame of what it hit, a body's or an entity's, and placed where that is
  now in the window and in `view.render`; no dust on a character; `design/ballistics.md`, *As
  built: marks on characters and rigid bodies*. Open in VisionCraft: a projected decal onto a
  skinned mesh).
- ~~**Step 3, bodies**~~: done 2026-11-29 (`design/ballistics.md`, *Bodies*). A `hit_zones`
  component (eight default zones as capsules in the body's frame, where the posture puts them; a
  pack replaces by name or adds), a `plates` component (a material of the table with a thickness
  over a zone, front, back, left, right or all around: a plate takes its thickness off the zone),
  a launcher's `tissue_depth_m`: a round walks the zones, meets a plate first, leaves energy in
  tissue in proportion to its path and can go through one body into the next; each zone has a
  share of the damage and may down at once above an energy; a limb's zone lowers that limb's
  function (a wounded arm shoots wide and cannot aim, a wounded leg slows); `hit`, `penetrate`
  and `down` name the zone, `hit` names the plate; a wasmcheck scenario. A character without
  both components is hit as it always was. 2026-12-01: a launcher's `fragmentation` block, a
  round that breaks up in a body by a probability ramp over its entry speed (the fragments
  stay in the body, the point goes on; a `fragment` event; `decisions.md` of that day). Bones
  added the same day: a limb's zone may declare a bone (`bone_radius`, `fracture_above_j`) that
  a round passing within it breaks; the limb is disabled at once, a broken leg puts the body
  prone and keeps it there, a `fracture` event says it; the defaults declare none. A clock
  too (`down_after_s`, `down_after_above_j`; the defaults none): the character fights on until
  the tick it counts to, then goes down `delayed`; a `wounded` event and trigger,
  `down_at_tick` in `sim.state` (*A wound's clock*). Bleeding the same day: a zone's
  `bleed_ml_per_min` with `bleed_above_j`, a `health`'s `blood_volume_ml` and
  `bleed_down_share`; the rates of the wounds add up in whole microlitres, and the tick the loss
downs the character is computed where the rate changes and goes through the same pending slot
(`cause: bleed`); a `bleeding` event and trigger, `blood_lost_ml` and `bleed_ml_per_min` in
  `sim.state` (*Bleeding*). A tourniquet the same day: the `treat` of `sim.input` makes a
  character apply one to the zone of a limb over the ticks a game says it takes; from the
  tick it is done the zone bleeds no more and a later wound there opens none, the blood lost
  stays lost and the down tick of what still bleeds is computed again; `treating`, `treated`
  and `treatment_dropped` events, a trigger on `treated`, `tourniquets` and `treating` in
  `sim.state` (*Bleeding*). 2026-12-03: a material's `wear` block (`radius_m`,
  `loss_m_per_j`, `fails_after_j`), a plate that keeps what its hits cost it as state of the
  simulation and meets a round with what it has left where the round lands, fails after the
  energy its material names and is met no more (`plate_failed`; `hit`'s `plate_wear` and
  `plate_failed`); `plate.set_wear` and `plate.replace` while playing, `plates` in
  `entity.get` and `sim.state`, hashed only while a plate took something; a wasmcheck scenario
  (`plate-worn`) (*Plates wear*). 2026-12-09: a material's `spall` block (`fragments`,
  `mass_kg`, `speed_mps`, `cone_deg`, `depth_m`): a plate of it throws fragments off its back
  face into the zone behind it when a round stops in it or goes through it, by the fragment
  path and never with more energy in all than the round left in the plate; a `spall` event
  and trigger, a trigger on `plate_failed`, `material.set` sets it while playing, nothing kept
  and no pinned hash moved (*Spall*). 2026-12-09: a plate's `width_m` (how wide it is across
  its zone's axis, centred on each of its sides: a SAPI 24 cm wide leaves the flanks open) and
  `bands` (a band per side: a high-cut helmet is one plate), a wasmcheck scenario
  (`plate-width`), no pinned hash moved (*Bodies*); the fall's boot test reads a band per side
  the same day, on every side the plate lies on (`design/falls.md`, *Hit zones*). ~~**Open:** a
  way to heal, taking a tourniquet off, a dressing for
  junctional and truncal wounds~~ (closed 2026-12-05: *Treatment and healing*). **Open:**
  nothing mends a bone; the visible pose of a wound (M6).
- **Treatment and healing**, done 2026-12-05 (`design/ballistics.md`, *Treatment and
  healing*): what treating with an item does is the item's data, and applying it takes time
  during which the treater stands still. 2026-12-09: a treatment with an item takes the
  `access_s` of the slot the item is in first (the time to get it out of a pouch or a pack),
  then the item's own time; ended before the item is out, it uses nothing and leaves the wound;
  `sim.state` and `entity.get` show the phase (`access`, then `application`) and the time left;
  a slot without `access_s` keeps the time and the hashes it had. 2026-12-11: **ischaemia**,
  the cost of a tourniquet left on (`design/ballistics.md`, *Ischaemia*): the `ischaemia`
  block of a limb's zone, a pack's numbers, says how long the limb is without blood before it
  loses function (a straight line) and before it is lost for good; the ticks are counted in
  whole numbers and add up over the tourniquets on a limb; what the wounds leave the limb is
  kept apart from what the ischaemia takes; a lost leg carries no weight and nothing splints a
  lost limb; a `limb_lost` event and trigger, `ischaemia` and `limbs.lost` in `sim.state`,
  hashed only while a limb remembers, so no pinned hash moved; a wasmcheck scenario
  (`limb-ischaemia`). The line between the literature's bands is an estimate: that is what
  stays open there. **Reperfusion**, the cost of taking the tourniquet off after hours
  (`design/ballistics.md`, *Reperfusion*): the `reperfusion` block of the `ischaemia`, a
  pack's numbers (`above_s`, `worst_at_s`, `takes`), says what the blood coming back costs
  the body; per limb the ticks since the blood last came back are the load, apart from the
  limb's own count; the last tourniquet off makes the body pay at once (nothing, a straight
  line, a ceiling); a character that loses its last health to it goes down with `cause:
  "reperfusion"` and one down and alive is finished by it as by a hit; `reperfusion` in
  `sim.state` (what a release would cost now), a `reperfused` event and trigger, hashed only
  while a limb carries a load, so no pinned hash moved; a wasmcheck scenario
  (`limb-reperfusion`). The literature gives no dose: the shape is the engine's and every
  number a pack's, which stays open there.
  2026-12-31: **a splint on a broken bone** (`design/ballistics.md`, *As built: a splint on a
  broken bone*): a press with nothing named splints a leg a round broke though nothing bleeds
  (where no carried tourniquet or dressing has work, the carried splint goes on the limb that
  works worst, a break included; bleeding still comes first), and a leg with a broken bone
  never runs or jumps, splinted or not; no pinned hash moved.
- ~~**Step 4**~~: done 2026-11-29 (`design/ballistics.md`, *As built*): the characters a
  substep may hit come from the cells of the tick (`gamecraft_sim::cells`; `Sim::set_character_lookup`
  keeps the walk over every character as the reference the battle oracles compare against), and
  the work is counted (`Sim::character_tests`, `Sim::layers_crossed`). What still walks the
  characters once per tick, not per substep: hearing (once per shot) and a behaviour's search
  for an enemy. 2026-12-09: the list holds a body's capsule as it lies where a round that
  breaks its leg drops it in the tick too, and a substep tests the posture of the moment, so
  the cells give the walk's hit wherever a body falls while rounds fly; the last line of
  *Open* in `design/ballistics.md` is closed (*As built: the cells cover the whole tick*).

- **Bursts**, slice 1, done 2026-12-31 (`design/burst.md`): something goes off at a point by
  pressure and by fragments: `burst.set_off`, a `fuze` on an item (a thrown grenade), and
  `burst`, `arm_m` and `impact` on a round. A hit names its round (`hit.round`), and
  `sound.emit` takes a point of no entity. **Open:** slices 2 and 3 of the design; the full
  queue of 1,024 fragments costs more than a tick; a window that is a client shows the bursts
  a server sends.

Begun 2026-11-29 out of turn, from the ballistics research: a launcher's sight height and far
zero (`design/ballistics.md`, *The sight*): the bore below the sight line, raised by the
elevation of the zero, behaviours and `query.aim` told about it.

**Done when:** a pack brings its rules as scripts (statements, events, a budget per tick) that the
journal replays to the same hash, natively and in wasm, and the falling-block example and the
top-down example keep their rules in their scripts and are played to the end by an agent.

## M6: Characters and animation

Skinned models, animation clips and blending, a locomotion graph, inverse kinematics for feet on
terrain. Needs skinning in VisionCraft's renderer.

Begun 2026-11-29 out of turn: glTF skins are read by `gamecraft-project` (joints, inverse bind
matrices, joints and weights per vertex), a skinned mesh is measured in its bind pose, a socket
under a joint says so, and `asset.list` shows a model's skeleton and animations
(`design/characters.md`). The pose maths (`design/animation.md`, *The pose of a skeleton*) is
pure on the CPU and proven against the simulation's posture at every notch: a skeleton and its
palette, blending, a two-bone solver and the stance pose (scaled to the character, the head
where the simulation says, feet planted, a lean, a look). The **canonical skeleton**, one
human skeleton every character and every piece of gear is made for (74 joints, the common
mannequin joint names, an A-pose, facing -Z with Y up; `design/skeleton.md`, with its bone
sockets, body regions and gear slots), is specified since 2026-11-29, and a body made by
a script uses it (`examples/characters/mannequin.glb`, made in Blender since 2026-12-03, with
its stance clips; the generated `base-body.glb` before it). Gear (helmets,
vests, uniforms) is modelled against that body and skinned to the same joints, so it follows
any pose the body takes. Then the locomotion graph (`design/animation.md`, *Clips by name and
the locomotion graph*), pure on the CPU too: a file's clips found by name with fallbacks,
blends over eight directions, a crossfade between states, the playback rate from the clip's
declared speed, and the posture of the stance pose on top (merged 2026-11-30). **The graph is
data since 2026-12-04** (`design/state-machines.md`): the engine's own locomotion graph is a
state machine document, run by a deterministic evaluator, replaced or extended by a pack's
`graphs/<id>.json` and named by a model; the picture is the old code path's to the bit.
**Drawn since 2026-12-01**, on VisionCraft v0.2.2's linear-blend skinning (`feat/skinned-draw`, the first
playable cut): a skinned mesh is uploaded with its joints and weights and drawn by a skinned
item; the stance roles are filled by the canonical names (or a skin's name map); the window and
`view.render` hand the simulation's body of each character over as plain numbers; the renderer
takes the stance pose or steps the locomotion state per character and gives every skinned item
its instances' palettes each frame; and the body has procedural locomotion clips (`idle`,
`walk`, `run`, `crouch_idle`, `crouch_walk`; `tools/characters/README.md`), so a character in it
walks, runs, crouches and lies as the simulation has it (`design/characters.md`, *Drawing*).
**Built 2026-12-19: a character carrying a body shows a carry pose.** A character that holds
a dynamic body (`held` in `sim.state`) carries it as its `body` says (`body.carry`: one hand
or both; a light small body in one hand by default), each wrist on the body where the
simulation holds it, over its walk, run and crouch: only the arms change
(`design/characters.md`, *Carrying a body*; `gamecraft-render/src/carry.rs`); `held` says how
(`carry {body, style, point, half}`). The hand point moved the same day from the body's
bounding radius to its reach towards the character (`HOLD_AHEAD_M` 0.25 to 0.10 m,
`design/physics.md`), so a crate hangs where the arms reach it; Tumble's person playthrough
was re-pinned for it. **Built 2026-12-20: the two hands grip the sides.** Each wrist goes to
one of the body's side faces, a third of the way up from its bottom and a little ahead of
its near face, the palms facing each other, the fingers forward, the forearm taking its share
of the wrist's twist; a body narrower than 8 cm on each side is held from under its near
lower edge. Until then the wrists rested on the near face with the forearms straight, which
read as pushing. The hand point and every hash stay as they were; the bottom of a narrow
body taller than 16 cm is beyond a straight arm at the hand point's height, which is left to
the hold point. batch23 (2026-12-20) merged the carry pose and its grip with the text field of
data menus (M10): the hold point and the let-go point stay apart (`decisions.md`), and Kindle
Isle's round is the same tick for tick (its lantern hangs 0.26 m nearer while it is carried, in
both hands by the default rule, and its end hash does not move). Since feat/kindle-name
(2026-12-20) the lantern's prefab says `carry: "one_hand"`: the left hand by its handle, the
right free; the round is the same tick for tick and the hash moved once, every pin re-pinned
(`decisions.md`).
**Open:** gear bound by name to the wearer's skeleton and rigid gear on bone sockets that
follow their joint (the palette remap by name is ready), the hidden-under-layer rules, the
feet on uneven ground, retargeted mocap for the clips, and `anim.*`. The retargeting and
its four mocap commands are done since 2026-12-06 (next); the `anim.*` that play a clip
(`anim.play`, `anim.stop`, `anim.playing`) are done since 2026-12-07; the hidden-under-layer
rules since 2026-12-08 (*Layers hide what they cover*, `design/characters.md`: a worn item's
`hides` are not drawn in the body nor in any lower layer, by the region of each triangle, and
`entity.get`'s `gear` and `view.render`'s `covered_triangles` say what was left out).

**People as recipes** (the developer, 2026-12-30): realistic people, wholly customisable, with
nothing said twice. A person is a short list of values over one base body (CC0), not a model of
its own; a recipe inherits from another, and a variant is a seed with the parts that stay the
same locked (twenty people of one skin colour and build, each with another face). All of it is
data of a pack and commands; the editor is a screen on the same commands. Adults only, never
drawn unclothed. In this order:

1. *(planned)* The recipe, the shapes of body and face, inheritance and seeded variants, drawn
   on the canonical skeleton with every clip, socket and piece of gear that exists.
2. *(planned)* Skin and eyes.
3. *(planned)* Hair and beards of every kind and style (the developer, 2026-12-31: "much better,
   all kinds and styles"): a style is data (length by zone, parting, hairline, density, curl from
   straight to coily, clumps, volume, colours, grey), grown on the skin so that it fits every
   head: loose, tied, braided, cropped, shaved, beards. Cards first, strands near by; later it
   moves, blows and lies flat under a helmet.
4. *(planned)* Clothes that follow every body, and the editor's screen.
5. *(planned)* A face that moves (below).

**A face that lives** (the developer, 2026-12-31: expressions, speech, tan, sunburn). One body,
one set of face units (CC0, made for the topology we use), and data that says who moves them:

- (a) *(planned)* **By itself**: blinking, eyes that look at what the character looks at, breath.
- (b) *(planned)* **Expressions**: pain, fear, anger, effort, relief, tiredness, as named mixes of
  face units with a strength. The simulation's state drives them (stress, a wound, being out of
  breath), a script or a game master may set one; wrinkles come with the fold that makes them.
- (c) *(planned)* **Speech**: a voice line carries mouth shapes with their times, made ahead from
  sound and text by a tool, never guessed while playing; without them the jaw follows the
  loudness. A shout and a radio word move the face too. Needs teeth, gums and a tongue, which
  the body has not yet.
- (d) *(planned)* **Skin as two amounts, pigment and blood** (with step 2), so that states are
  values and not textures: tan is pigment, with pale skin where the clothes were; sunburn is
  blood, on what faces up (nose, forehead, ears, neck), and later peels; blushing, effort, cold
  and loss of blood are the same second value. Freckles, scars, sweat, dirt and stubble lie on
  top. How much a sunburn shows depends on the pigment, so every skin colour is right.
- (e) *(open)* Tan and sunburn that grow from the hours in the sun while a world plays, beside the
  recipe's own values: a mechanism any game may leave off.

- (f) *(planned)* **Nobody is flawless** (the developer, the same day: flaws, spots, veins, botox).
  Marks are data of the recipe, each with a place, a size and a strength, or drawn from the
  seed with an amount: moles, freckles, age spots, spots and acne scars, birthmarks, vitiligo,
  broken veins, scars, dark rings, red eyes; veins under the skin of temples, neck, forearms
  and hands, stronger with age, low fat and effort; an uneven face, a broken nose, worn teeth.
  A drawn person always gets a few, fitting the age: a skin without any looks made.
  Cosmetic work is values too: fuller lips or cheeks, a smoother brow, and a **stiffness** per
  region that holds the expressions back, so a treated forehead hardly moves in anger.
  A mark that matters (a scar by which somebody is known) is locked like any other value.

- (g) *(planned)* **The body as much as the face** (the developer, the same day: "on the body too,
  and muscles, fat"). Skin with pigment, blood, marks and veins on neck, arms, hands and legs,
  with nails, knuckles, elbows and knees; body hair as a painted shade with hairs near by.
  Muscle and fat, today one value each, also get a **place**: fat on belly, hips, chin or
  limbs, muscle by group (arms, shoulders, chest, back, legs). Muscle that shows (relief,
  tendons, veins) follows from much muscle with little fat, never from muscle alone. Then
  movement: a muscle swells as its joint bends, soft parts follow a step late and settle.
  Age shows below the neck as well: thinner, looser skin, hands first. The shirt and trousers
  follow every such shape; what they cover has no skin at all.

- (h) *(planned)* **Wounds, cuts and scars** (the developer, the same day). The simulation already
  knows which part was hit, by what and how it bleeds, and marks already stay on a moving
  body; they get the look of skin: graze, cut, burn, bruise, bullet wound, blood that runs down
  and dries, blood through the cloth, a bandage where one was put. A wound that was treated
  closes over the days of the world into a scab and a scar; a recipe may also start with a scar.
  How much is shown is a setting of the game (none, little, all), and never changes a hash.

- (i) *(planned)* **People from everywhere** (the developer, the same day: ethnicity). Where
  somebody's family is from is a mix of shares in the recipe, never a fixed type. The body's
  source knows three broad groups, which is too coarse: between them the face is said by its own
  values (fold of the eyelid, bridge and wings of the nose, lips, cheekbones, jaw, brow), and
  skin colour, eye colour and the form of the hair (straight, wavy, curly, coily) are values of
  their own, so that every combination can be made and drawn. A pack may give named recipes for
  the people of its region. Every sheet of pictures shows several skin colours and hair forms, and
  skin, eyes and hair are judged on each: a look that is right only on pale skin is not done.
- (j) *(planned)* **Hair that moves** (the same day: wind in the hair). Hair follows the head a
  step late, falls with gravity when somebody bends or lies down, and blows with the world's own
  wind, its strength, direction and gusts. Long hair moves by a few guide lines each lock follows,
  short hair and beards only tremble, coily hair keeps its volume; a helmet or a hood holds it,
  rain makes it hang. It stays off the face, the neck and the shoulders. The number of guides
  drops with distance, and far away nothing is reckoned. Drawn only: it changes no state hash.
- (k) *(planned)* **Wet people** (the developer, 2026-12-31: people and their clothes wet from
  sweat or rain, "hair and skin too"). The simulation keeps how wet a character is, in a few
  parts (head, chest, back, arms, legs, feet) and with sweat apart from water: rain wets what
  faces the sky and is not under a roof, water wets to the height a character stood or swam in
  it, effort, heat and heavy gear bring sweat, and sun, wind and warmth dry it. It is state: in
  the hash, in a save, sent to every player, read with a query, set by a command and by a game
  master. The picture follows from it. Skin: a sheen, then beads and runs, sweat first on the
  forehead, the nose, the upper lip and the neck. Cloth: darker and smoother, heavier in its
  folds, sweat first at the armpits, the back, the chest and the collar, under straps and a
  pack, with a pale rim where it dried; the fabric says how much it drinks, a rain jacket beads
  and drips. Hair: darker, in strands that cling together, hanging, with less of the wind (j).
  Wet clothes stay opaque: they never show what they cover. Clothes that carry no such data get
  wet as a whole, so it works for every existing model.

Expressions and speech are drawn and change no state hash; what a wound, stress or wetness is
stays the simulation's.

**Realism first** (the developer, 2026-12-30, on the first pictures: "more realistic"): the look
of a head (skin, eyes, brows, lashes, hair) is worked out from now on beside step 1, not after
it, and is judged on pictures drawn by the engine itself.

**The bar** (the developer, 2026-12-31): people as real as in the best looking open-world games
of today, not "good for a generated person". So two levels of one recipe: a **near** person, for
a talk, a mirror or the first person's hands (light under the skin, pores and wrinkles that move
with the face, wet eyes, hair as strands), and a **crowd** person of the same recipe for
everybody farther away. What the renderer lacks for it is built in VisionCraft. The faces that
move (5) belong to this bar and are not an extra: a face that stands still never looks alive.

*Done when* an agent makes twenty people of one build and skin colour with twenty faces in one
command, they walk about in Chromium at the frame rate the mannequin has, and a person tells
them apart.

**Done 2026-12-03: (a) gear on the wearer and (e) the weapon pose** (`design/characters.md`,
*Gear on the wearer* and *The weapon pose*): the worn list `model.wears`, skinned gear on the
wearer's palette, rigid gear on its socket, layers, `hides`, `covers`, variants,
`first_person`; a soldier holds his weapon by its grip, low and aimed in every stance, the
support hand on `socket_handguard`. Left of this paragraph: (b), (c), (d).

**Done 2026-12-04: the feet on uneven ground** (`design/animation.md`, *Feet on uneven
ground*; `feat/foot-ik`): after the stance pose or the locomotion clip, each foot is moved onto
the ground the host hands over as data (the window casts a ray down under the feet of the
picture before every frame; `view.render` poses the bodies once, casts the same rays and draws
the picture at the same instant): the ankle to the ground's height keeping the clip's own lift,
the foot turned to its normal by at most 30 degrees, the pelvis lowered by the larger drop, the
leg solved by two bones and never stretched; the correction fades out for a foot in its swing,
in the air and prone, and is nothing on level ground, to the bit. The stills of the mannequin
on a slope and on a step, before and after, are the evidence.

**Fixed 2026-12-17: a bent knee keeps its own rotation through the two-bone solve** (a report
of the sandbox game: in `crouch_idle`, a knee bent 127 degrees, both shins lay about 9 degrees
off the thighs once the feet were put on ground, their ends 0.47 m forward and 0.55 m up from
the ankles, and the boots stretched from the ground to the knees, for every character).
`pose::two_bone` gave the lower joint the upper's rotation, which is right only for a leg that
is straight in its pose; it now takes the knee's current rotation and keeps its turn, and every
solve hands it over: the stance's planted legs, the feet on uneven ground, a seat's legs and
arms, and the arms of the weapon pose. A unit test bends a chain 120 degrees under a turned
hip; `tests/foot_ik.rs` checks that the shin, drawn from the knee by the knee joint's rotation,
ends on the ankle for the box mannequin and for the mannequin crouched on the slope (the stills
`out/foot-ik-evidence/crouch-slope-*.png`).

**Done 2026-12-04: the first-person body** (asked for by the sandbox game, requests 47 and
53; `design/held-weapon.md`, *The body in the first person*): the character the view looks
through draws its own body without its head and neck, back faces culled, posed by the weapon
the held view drew, both hands on it at the hip and aimed; a helmet, skinned or rigid, draws
nothing in its own view. The third person's pictures are byte-identical to the commit before.

**Checked 2026-12-06: a rigid item worn on a bone socket follows its joint** (a report of a
helmet floating over a head that aims low, and a second of the player's helmet over its
walking head in a third-person picture of a headless session). Its frame is the joint's row of
the palette over the socket's rest frame, the one a vertex of the head bound to the joint
gets, in the frame that drew the picture and in the picture itself: `gamecraft-render`'s
`gear_worn`, `helmet_look` and `gear_poses` (one file, `gear_worn`, split by subject on
2026-12-07) ask it of a soldier bare, the weapon at the hip, aimed and crouched, looked 45
degrees down, level and up, of a squad of four sharing one item, and of one walking under
gear whose own file carries a rig; the CLI's `gpu` tests ask it through the protocol
(`sim.input`, `sim.step`, `attachment.posed`, `view.render`), through an aim and a look, and
of a walking player seen by a third-person `follow` and by a camera at its place. Neither
reported picture came out of this code on the integration branch, nor of the release the
sandbox game pins with its own project walked, in first-person frames and out of them; what
was ruled out is in the reports of that day.

**Fixed 2026-12-06: a first person is right wherever its character stands** (the sandbox
game's request 85: a `view.render` through a character beside a bridge, aimed, drew the
weapon back across the view or left of it, the eye inside the receiver). The weapon the held
view drew was handed to the body's pose in the world's axes while the pose works in the
model's, so away from the origin or turned the arms reached for a weapon as far off again,
and the weapon was then drawn once more at the hand the arm ended on. The pose now gets the
weapon in the body's own axes and the viewer's weapon is drawn by the held view only
(`design/held-weapon.md`, *The body in the first person*). Red before green: 160 m off,
22.9 % of the picture differed from the same player at the origin, and the hands missed the
weapon by 1.9 m on a box 2.5 m up; now at most 890 of 921 600 pixels (0.097 %), and 0.0000 m
at five places, standing, walking and turned.

**Done 2026-12-04: the cheek weld** (the sandbox game's request 60; `design/characters.md`,
*The weapon pose*, *The cheek weld*): aimed, the right shoulder shrugs and the head rolls 40
degrees towards the stock and tucks its chin, the sight over the right eye, and the relief is
the one that puts the stock's butt in the shoulder pocket: within 5 cm standing, measured
on the mannequin for three stocks; crouched and prone are stated looser. Since 2026-12-09
the relief goes as far as a long stock needs (up to 0.35 m, or the weapon's own eye relief),
not 0.18 m: a sight 0.30 m and more ahead of the butt keeps the butt in the pocket.
**Done 2026-12-09:** in the third person the right shoulder no longer shrugs (it read as a
shoulder hunched to the ear): it stays down behind a stock set high in the pocket, and the
trigger elbow hangs 45 degrees below the shoulder's horizontal (`AIM_ELBOW_BELOW_DEG`) on
any rig; the first person is unchanged.

**Done 2026-12-06: retargeted mocap and `anim.import`, `anim.list`, `anim.get`,
`anim.check`** (`design/mocap.md`; `decisions.md` of that date; `feat/mocap-retarget`): a BVH
motion or a glTF animation is put on the canonical skeleton, or on a model's own, by the
joints' names (five naming schemes and a map as data), with rest-pose alignment, the scale by
the legs, the root's travel as the clip's speed, the facing found from the travel or the
format, the lowest foot on the ground and the feet low and still as the contacts. Nothing is
baked: a recipe in `<model>.clips.json` beside a model rebuilds the clip wherever the model is
read, in front of the file's own clips (a clip of their name in their place), and `model.check`
reports the list. Since 2026-12-11 the recipe's `name` is the clip's name for a clip file too:
one clip file listed twice gives two clips (`decisions.md` of that date). The four host commands
import, list, get and check, over the read root;
`asset.import` takes a `.bvh` or a `.clip.json` under a licence record. Proved on a synthetic
walk of known numbers (31 frames, 1.2 m/s, a planted foot still to a micrometre) as a BVH file
and as the same walk in a GLB on another rig, and drawn: the stills `mocap-walk-*.png` under
`out/mocap-evidence/`. **The default character keeps its procedural clips:** no capture found
may be shipped under rule 15 (CMU is not CC0 or CC-BY; Cesium Man, CC-BY, is in place on 19
joints); which capture replaces them is open in `decisions.md`. The two it left are done (next).

**Done 2026-12-07: a planted foot pinned by the leg, and `anim.play`, `anim.stop`,
`anim.playing`** (`feat/anim-play`; `decisions.md` of that date): retargeting pins a planted
foot by a two-bone solve of the leg, on the contacts found in the capture itself; on the wide
walk a planted foot that wandered 1 cm and slid 7 cm/s now stays within 5 mm and under 1
cm/s (`design/mocap.md`). A character plays a clip of its model by name while the world is
played, once or looped, as the whole body or as a layer over the locomotion that goes on
underneath (the upper body, the arms, the clip's own channels), faded in and out in seconds:
the simulation keeps the play and is its clock, the picture blends the clip over the
locomotion's pose by the play's weight, and a `clip_ended` event (ended, stopped or replaced)
feeds triggers and scripts (`design/animation.md`, *Playing a clip by name*). Proved by the
simulation's and the engine's tests (the hash of a replay, the journal, `panic_hunt`) and
drawn: `pose_crouch` as the body is the crouch, and `run` as the upper body leaves the legs
standing (`tests/anim_play.rs`).

**Next, aimed at a showcase release on 2026-12-05** (asked for by the sandbox game on
2026-12-03, which builds its soldiers' bodies and gear on the canonical skeleton against that
date): (a) gear skinned to the wearer's skeleton by joint name, rigid gear on bone sockets
that follow their joint, and ~~the hidden-under-layer rules~~ done 2026-12-08
(`design/characters.md`, *Layers hide what they cover*: the region of a triangle by the joints
that weigh most on it, a higher layer's `hides` leaves it out of every lower layer, equal
layers both draw, the slot's usual layer where an item sets none; `entity.get`'s `gear` and
`view.render`'s `covered_triangles`); ~~(b) a rig checked against the
canonical skeleton at import, refused or mapped by name~~ done 2026-12-03 (`design/skeleton.md`,
*A rig checked at import*: joints matched by name after a joint map beside the file, weighted
extra joints follow their nearest canonical ancestor, a rig without a canonical root or with
less than half its weighted joints matched is the magenta box with its reason); ~~(c) levels
of detail of skinned meshes~~ done 2026-12-03 (`design/characters.md`, *Levels of detail of
skinned meshes*: the `_LOD<n>` convention, the rigid distances and hysteresis, one palette per
character, no rebuild on a change; the mannequin's second level is built in a test, not yet by
its Blender script); ~~(d) the model check command~~ done 2026-12-03 (`model.check`,
`gamecraft-cli model check FILE`); (e) an upper-body weapon pose (at the hip, raised when
aiming, following the simulation's aim pitch and the stance) with the weapon in the right hand
by its grip and the support hand placed by the two-bone solver on the weapon's
`socket_handguard`; a weapon without that socket is held in the right hand only and the
picture's `problems` says so. Agreed with the game on 2026-12-03: `socket_handguard` is the
centre of the left palm cupping the handguard from below (fingers along -Z across to the
weapon's +X, knuckles +Y along the bore, the palm +X facing up); an optional `socket_grip_r`
marks where the centre of the right fist goes, in the frame of `socket_hand_r`, so a weapon
whose origin is not in its grip (an origin where the grip meets the receiver, which every
mount of the weapon is placed from) is held right without moving that origin; without the
node the origin is the grip. Today a rifle on a body hangs from `socket_hand_r` of an arm in its rest pose, so it
points down through the body in the third person.

### Open: models made in a general 3D tool and exported as glTF (2026-12-01)

A game moved its weapons, characters and gear to a general 3D modelling tool that exports
glTF, and keeps buildings, maps and simple props in the engine's own modelling path. The engine
follows the same split for its own models since 2026-12-01 (`decisions.md`, *Complex models are
made in Blender, simple ones in 3DCraft*): the mannequin and an example weapon made by
versioned headless `bpy` scripts are the first files every item below is tested on. What the
engine already does for such a file: `.glb` and `.gltf` with external `.bin` and PNG/JPEG
images load; named nodes are listed by `asset.list`; the triangles under an animated node move
with its clip; clips are found by name; skins are read, measured and summarised (`asset.list`
`skeleton`); an unreadable model is drawn as a small magenta box with its reason in `problems`.
Open, in this order:

- **The engine's own Blender models**: the canonical mannequin remade by a headless `bpy`
  script on the canonical skeleton (replacing the generated base body's path, same joints,
  sockets, regions and stance clips), and one example weapon with separable parts (bolt,
  trigger, magazine, a case) and the clips `fire`, `reload`, `dry`; both in the repository as
  scripts, their glTF built from them, with a test that the script's output matches the file.
  ~~The example weapon~~ done 2026-12-02: `tools/models/example_weapon.py` (headless Blender
  5.2 LTS, the same bytes on every run) makes `examples/models/example-weapon.glb` with the
  parts, two levels, the sockets and the nine clips of `design/clips.md` (the port cover, the
  cover and bolt clips and the `socket_` names of the sockets came with the separable parts);
  its tests read the
  committed file (`crates/gamecraft-render/tests/clips.rs`).
  ~~The mannequin by script, and a test that regenerates the file where a Blender is~~ done
  2026-12-03: `tools/characters/mannequin.py` (headless Blender 5.2 LTS, the same bytes on
  every run) makes `examples/characters/mannequin.glb` on the base body's joints (the table's
  `rest`) with the 16 regions, the sockets, the stance clips and the locomotion clips; the body
  tests read it (`crates/gamecraft-render/tests/base_body.rs`, the `skinned_*` tests,
  `apps/gamecraft/tests/frame_bench.rs`) with their thresholds unchanged,
  `the_committed_file_is_what_the_script_makes` regenerates it where `GAMECRAFT_BLENDER` names
  a Blender (never in CI), and `the_mannequin_stands_where_the_base_body_stood` prints the
  joints' deviation (0 m). The base body and its script stay in the repository for now
  (`tools/characters/README.md`).
- ~~**Import guarantees**~~ (first, because every later item stands on them): state and test what
  is assumed (Y up, metres, -Z forward, no conversion); read `KHR_texture_transform`, emissive
  textures and `KHR_materials_transmission` instead of ignoring them silently; read the file's
  `TANGENT` attribute for normal maps (the exporter writes MikkTSpace tangents) and generate
  MikkTSpace tangents when it is missing; a warning that names the file, the mesh and the
  feature for anything left out (an unread extension, a `data:` URI, WebP/KTX2, Draco or
  meshopt), never a silent grey or placeholder result.
  Done 2026-12-05, with the last two pieces on 2026-12-06: the conventions stated and tested
  (`design/projects.md`,
  *What a glTF file may assume*), `KHR_texture_transform` applied, `KHR_materials_transmission`
  drawn as thin glass, and one pass over a file (`gamecraft_project::features`) that `model.check`,
  `asset.list` and a picture's `problems` share, naming the mesh, material, texture and feature
  left out or approximated. The last two pieces, 2026-12-06, on VisionCraft's emissive map
  and its tangents per vertex (`decisions.md`, *VisionCraft's emissive map and tangents are
  pinned*): a material's `emissiveTexture` is its emissive map and a primitive's `TANGENT` is
  the frame of its normal map where the set is whole (`design/projects.md`, *What a glTF file
  may assume*); `model.check` reports both as read (the `emissive` texture of the material, its
  `tangents`), each has a picture test on a GPU, and no existing picture or hash moved.
  MikkTSpace tangents are not generated where a file has none: the renderer builds that frame
  per pixel.
- ~~**A model check command**~~ done 2026-12-03: `model.check {path, picture?}` (a host
  command, native only) and `gamecraft-cli model check FILE [--picture PNG]` load a single
  model file headlessly and report what the engine will do with it: nodes, sockets, clips,
  levels, each skin against the canonical skeleton (missing, extra and re-parented joints, a
  bind pose that is not the rest pose, vertices without weights, weights that do not sum to
  one, more than four influences, counted per mesh), the materials and textures, the
  extensions read and left out, `problems` and a verdict (`ok`, `drawn_with_problems`,
  `refused`), and a picture of it worn by a character where a renderer is.
- ~~**Skinned import on the canonical skeleton**~~ done 2026-12-03: the canonical names are
  checked at import by the code `model.check` runs (`design/skeleton.md`, *A rig checked at
  import*), a rig that does not match is refused (the magenta box with its reason) or mapped
  by name through `<file>.joints.json`, and the two agree on every test fixture.
- ~~**Named clips driven by the simulation**~~ done 2026-12-02 (`design/clips.md`): a play
  names any clip of the model (`WorldRenderer::play`); a launcher's events map to the agreed
  names (`fire`; `reload_empty` when the model has it, else `reload`; `dry`;
  `selector_<mode>` when the fire mode changes, since `feat/actions` met `feat/parts`); a clip
  longer than the simulation's duration is sped up to end with it (`rate_s` for a shot,
  `reload_s` for a reload) and never slowed; the pose is a function of the clip, the event's
  tick, the launcher's data and the clock, so a replayed journal gives the same poses and
  nothing enters the hash. One channel on the finest level of a part drives every `_LOD<n>`
  level of it. Open: a part moved by the simulation's state between clips (the next item).
- ~~**Separable parts**~~ done 2026-12-02 (`design/clips.md`, *Held part states* and *Loose
  parts*): `launcher.parts` holds, by simulation state, the node of a cover (opened by the
  first shot), a bolt (held back on an empty magazine, through the reload, until
  `launcher.charge`) and a selector (it follows the fire mode, `launcher.part` by hand;
  *The selector and the fire mode*); `launcher.ejects`
  throws the spent case out of `eject_port` on every shot, with the weapon's own speed, and
  `launcher.drops` lets the magazine fall on an empty reload, as rigid bodies of their own
  small physics world (the terrain under them, the solids within reach) for `life_s`; the
  weapon's model hides the node while its part is loose; the states and the parts are in the
  state hash only where a launcher declares them. The example weapon declares all of them in
  the engine's tests. The selector follows the fire mode since 2026-12-02, when `feat/actions`
  met `feat/parts` (`design/clips.md`, *The selector and the fire mode*). ~~Open: loose parts
  from the held weapon's frame in the first person.~~ Done 2026-12-03 (`feat/fp-loose-parts`,
  `design/clips.md`, *The first person*): a picture-only handover. On a body that stands the
  viewer's own loose part is drawn as the simulation flies it, out of the drawn weapon's port
  (its simulated pose moved by the distance between the two ports), and the move eases away
  over `HANDOVER_S` 0.12 s (an estimate); nothing in the simulation or in a hash moved (three
  hashes of a run with loose parts are pinned in `crates/gamecraft-sim/tests/it/parts.rs`).
  ~~Open after it: the simulation's weapon frame follows the stance, so that a crouched or
  lying body's parts leave from where the picture draws the weapon (a hash change;
  `decisions.md`, *Open*).~~ Done 2026-12-08 (`feat/weapon-stance`, `decisions.md`):
  `parts::carried` carries the weapon as the body does, as far under its eyes as it stood and
  level with the bore when it lies, from `Posture::eye`, `Posture::lying` and
  `sight_height_m` (no height written twice: `rig::lying` is `Posture::lying`); a body standing
  tall is bit for bit as it was and the pinned hashes do not move; the first person hands a
  crouched or lying body's parts over from the drawn weapon's port
  (`render-fp-loose-crouched.png`, `render-fp-loose-lying.png`). A run that fires from a body
  that is not standing tall ends on another hash than before, on purpose.
- ~~**The ammunition catalog in the simulation and the picture**~~ done 2026-12-02
  (`design/ballistics.md`, *The round in the shot*; `design/clips.md`, *The top round*): a
  launcher that names ammunition (`ammo`, `loadout`, `pattern`) fires the round its magazine
  feeds next from the catalog the host hands the world (`project.open` merges the packs'), each
  with its own card; `fires` says whether anything flies (`projectile`, a `blank` heard without
  a projectile, `none`: an inert round a dry pull cycles out); every optional field of a round
  takes `null` as absent; each shot tells its round (`sim.fire`, `shots`, the `heard` event, a
  projectile in flight, the magazine's next round), a round without a card is refused by name,
  the round enters the state hash only where a launcher names ammunition, the spent case is the
  round's own where it declares one, a round's tracer burns in its colour from its ignition to
  its burnout in the window and in `view.render` (a round without one shows nothing), and the
  model's `round_top.<ammo id>` variants follow the next round. Open: the tint of the top
  round's tip (`tip_color`) without variants; what a host hands over is not in a journal
  (`Journal::replay_in` for a host that has it).

**Done when:** a character from a glTF file on the canonical skeleton walks, runs, crouches, goes
prone, holds, raises, lowers and reloads a weapon with blended clips, its feet on uneven ground, in
the first and the third person; and a character from an unrelated rig is checked at import and
refused or mapped, with the reason said.

## M7: Navigation and AI

Navigation data derived from terrain and solids, path finding, steering, behaviours; characters
driven by an agent outside the engine through the same input records as a player. Begun
2026-11-28 out of turn, for the large maps (`design/navigation.md`): the navigation mesh per
tile, `nav.build`, `nav.path` and `nav.info`; and characters that walk it: `gm.order {path:
"nav"}` and a behaviour's `path` make a patrol plan its way over the mesh from where it stands,
round walls and through gates, planned again when an edit touches the way, holding and saying
why when there is no way (the same day). Steering towards what moves and local avoidance
between characters are built (2026-11-29) and merged (2026-11-30): steering towards what
moves (a behaviour with `path: "nav"` that engages out of range, searches or returning has
its way planned between the ticks, at most four a tick, again when the goal moved 3 m or it
was pushed off the way; it holds and says why when there is no way) and local avoidance
(characters that steer give way: right of way to who does not steer, then the lower id; they
never walk through each other and pass a doorway in order; nobody else is ever moved, so no
hash moves where nobody steers on the mesh). Open: off-mesh links (what they need:
`design/navigation.md`, *What is not here yet*); a patrol pushed off its way by a moving
obstacle; avoidance for a patrol and a player's character.

The AI numbers are done (2026-12-04, `design/ai.md`): skill, precision, spot time, settling
aim, courage, cover search, calm and alertness as optional fields of `behaviour`; knowledge of
an enemy that builds up, derived alertness, stress from near misses, cover with a hide and peek
cycle; `ai.set`, `ai.inspect` and `query.cover`; the `ai-skill` scenario. A behaviour that
sets none of them decides as before, and no hash moved.

Teams that act together are done (2026-12-05, `design/ai.md`, *Teams*): a `team` component on
an entity of its own (members by id, a leader, a spacing, the delay and the loss of a told
knowledge, the step of the bounds) with `team.add`, `team.set`, `team.remove` and
`team.inspect`; out of contact the members keep a file behind their leader, over the mesh
when their behaviour walks it; what a member knows of an enemy is told to the others after
the delay (`ai.inspect` says who told); in contact the team takes cover, then bounds: one
half from cover to cover while the other holds its cover and fires from its peeks
(since 2026-12-06, when cover began to hide the eyes too), swapping every `bound_s`. A removed
or down leader is replaced by the next member by id; a world without teams hashes as it did;
the `ai-teams` scenario pins it natively and in wasm. Its three open items, formations, a
leader that waits and contact as an event, are done (2026-12-08, below).

Concealment as cover and a patrol's alertness are done (2026-12-05, `design/ai.md`,
*Concealment* and *A patrol and its alertness*): the cover query takes the place in a bush
and behind it as candidates that conceal (what the leaves take away from the threats' sight),
scored below a wall that protects, and a behaviour without hard cover in reach hides there;
hidden, it holds its fire until the enemy is within 20 m or engages it, and is not drawn out
by a shot it hears or by an enemy it cannot see. A patrol with the numbers follows its
alertness: calm it walks, wary (`wary_at`) it slows, pauses at the corners and looks towards
the last shot or the enemy it knows, alert (`alert_at`) it leaves its route once per place to
search there and returns. Seven optional numbers with defaults that keep every hash;
`ai.set`, `ai.inspect` (`patrol`, `cover.concealment`) and `query.cover` (`concealment`,
`source: "plant"`); the `ai-vegetation` scenario. Open: nothing of it. A stance from
alertness for a patrol is done (2026-12-08, below).

A hedge as a wall and a fallen trunk as cover are done (2026-12-08, `design/ai.md`, *A hedge
is a wall* and *A fallen trunk*): plants of a hedge kind within 2 m of the next are one line
of leaves to every line of sight (from the ground to the top of the crown, as thick as the
crown is wide, across the gaps between the segments), `query.cover` offers the places behind
the row as `source: "hedge"` and scores them as concealment; a solid cylinder tipped within
45° of the ground is a trunk whose places (`source: "trunk"`) are weighed with the body that
fits under it and say the `stance` they ask for; a behaviour takes that stance to hide, keeps
it on its way to the peek and rises to fire. `ai.inspect` says `source` and `stance` of such
a cover only. Every hash of before is kept: the `ai-hedge-trunk` scenario pins the new one
natively and in wasm.

Five fixes from a game built on the engine are done (2026-12-06, `decisions.md` of that
date): a peek lasts what the step out, the spotting, the reaction and the fire take
(`ai::peek_s`), so a soldier in cover fires (before, a fixed 2.5 s gave too little sight to
spot and react); `query.cover` counts a threat as seeing a place when it sees its eyes or its
chest, as the simulation does, so a post that hides the chest only is no cover, and a lattice
of bars is the same to the queries as to sight and to rounds (tested); a follower that is a
guard keeps its post when the team forms up; `team.add` and `team.set` give no behaviour to
the leader given, to a character tagged `player` or to one an agent drives, and it still
leads; a `once` trigger a run disabled is enabled again by a `sim.stop` with `keep`, as a new
start from the document arms it (a resumed save keeps it spent).

**A soldier goes back behind his cover between his bursts** (2026-12-23, `design/ai.md`, *The
cycle*; two requests of a game built on the engine): he fires from his peek and never in his
pause, goes back to the place itself, and sight says whether it hides him; an ordered crouch no
longer slows his run to cover, and `stay_low` keeps him down there too. Measured over seeds
(`gamecraft-sim/tests/it/cover_cycle.rs`). And two fights far apart no longer touch each other: a
round is turned at a surface by a draw of its shooter and shot number, not of the world's count
of rounds (`far_groups.rs`; `design/ballistics.md`). Open: his thresholds as data of a behaviour,
an enemy who comes round the cover, and the cover search spread over several ticks.

Bounding through cover in depth is done (2026-12-07, `design/ai.md`, *Teams*,
`decisions.md` of that date): the cover query is asked for the covers that lie towards the
threat (`CoverAsk::towards`), so the way to and the peek of a row ahead are looked for (by
score alone the nearest covers took the budget, and a team could not bound through two rows);
the next cover of a bound is chosen by what bounding needs (protection from at least half the
threats known, a metre on at least, not where a team mate stands or is going nor whose peek
is: the most progress in steps of 2 m on the bearing to the threat, then the shorter way),
the taking of cover by what taking it needs (the nearest cover of the team that no team mate
stands on or is going to, kept while it protects), and for a team a cover is a point sheltered
by the solid it rings (`BOUND_BEHIND_M`), so that neither the taking of cover nor a bound
ends in the shade of a far row, in front of a wall or beside its end; a mover keeps the cover of its bound while it
still protects; a mover with nothing to peek from goes on, a member on its
way when its half's step ends finishes its bound instead of stopping in the open, a member
that knows no enemy yet is not settled in the open, a mover without a cover ahead holds behind
the one it has, and the solids of the query are taken nearest first (the cap left out the
ones made last; asked for a bound, a solid counts nearer by half of how far it lies towards
the place to make progress towards, since from behind the second row the rows beside and
behind took the whole cap). Nobody of a team fires while a team mate is within 5° of its line
to the target and nearer along it (`HOLD_FIRE_ANGLE_DEG`) or beside its bore
(`HOLD_FIRE_BESIDE_M`), and a character whose behaviour decides its input fires only when the
behaviour pulls the trigger in that tick (a shot asked for while it ran was fired by the
raise, beside the team mate it was holding its fire for); `query.cover` says
which solid protects a candidate (`protected_by`). Oracles: `gamecraft-sim/tests/it/teams.rs` (three rows
of walls, every soldier down behind a cover of each band in turn, all behind the last row
within 50 s, no friendly hit, the same hash for the same run; a friend crossing the line) and
the `ai-bound-depth` scenario, natively and in wasm. Open after it: a bound along the
relief where there is no cover (built 2026-12-11, below; crouching behind a low wall too).

**Teams report contact, wait for stragglers and crouch when wary, in a formation** (2026-12-08,
`design/ai.md`, *Teams* and *A patrol and its alertness*; `decisions.md` of that date): a team,
or a behaviour on its own, says `contact` once as an event the tick it first reacts to an enemy
it can name (`{tick, event, team, entity, enemy, position}`: the member, the enemy, where it
last knew it), and `contact_lost` once after nobody knows any enemy for 10 s; a contact that
returns within the time is the same one; triggers wait for both with the member and the enemy
as `$who` and `$target`. Out of contact a leader waits for a follower more than 15 m behind
its place until it is within 5 m, for at most 30 s, then goes on and waits for it no more
(`team.inspect`: `waiting_for`), so a wall never freezes a team. `formation` on the team is
`file` (the default, as before), `wedge` or `line`, the places named constants. A patrol with
`crouch_when_wary` (a flag of its behaviour, `ai.set`, default off) asks for the crouch while
its mode is wary or alert. Nothing of it is in a hash where nobody sets the flag and no leader
ever waits; what a leader waits for is hashed only while it does. Oracles:
`gamecraft-sim/tests/it/contact.rs`, `gamecraft-engine/tests/it/teams.rs` and `ai_cmds.rs`.
Open: a bound along the relief where there is no cover, and reporting what was seen in words
(both done 2026-12-11, below).

**Crouching behind a low wall, and a stance from alertness for a guard** is done (2026-12-11,
`design/ai.md`, *A low wall* and *A stance from alertness*; `decisions.md` of that date): the
cover query weighs the places around a solid again for the character's own crouched body
wherever a threat sees it standing, and a place where that body is hidden is offered with
`stance: "crouch"`: its own eyes and chest against the top of the solid, no height of a wall
assumed, so a wall taller than its standing eyes stays cover standing, one it sees over even
crouched is no cover, and one lower than a crouched body hides nobody. A behaviour that takes
the place goes down into the crouch to hide, out of the threat's sight, and stands up at the
place itself to fire; asked with its body already down (an order, or on its way into a
stance), a character gets the same answer, so one on its way down behind its wall is not led
off it. A guard takes `crouch_when_wary` as a patrol does: its mode is its alertness, so it
crouches from a shot it hears until it is calm again, and from the tick it engages on for as
long as it fights; default off. Every hash of before is kept (`cargo xtask wasm-hash`: the
scenarios and the examples set no wall of that height where a behaviour with the cover
numbers looks). Oracles: `gamecraft-sim/tests/it/low_wall.rs` (the query on the document and
in the running world, by the character's own heights; a guard behind a wall of 1 m down and
hidden, up to fire, hitting, the same fight the same hash; behind a wall of 2.2 m hiding
standing), `gamecraft-sim/tests/it/contact.rs` (a guard with the flag crouches from the shot
it hears and in its fight; without the flag, or ordered to stand, it does not) and
`gamecraft-engine/tests/it/ai_cmds.rs` (`ai.set` takes the flag for a guard, on the document
and while playing, and refuses a value that is not a boolean by name); and the wasmcheck
scenario `ai-low-wall` pins the wall of 1 m natively and in wasm (the place on the document,
20 s of the cycle hashed every half second with the guard's stance at each, down and out of
sight fifteen half-seconds, up at its peek and seen fifteen).

**A bound along the relief where there is no cover** is done (2026-12-11, `design/ai.md`,
*The query* and *Teams*; `decisions.md` of that date): a place the relief of the terrain
hides, dead ground behind a rise as the threat sees it (`query.cover`: `protection` above 0
and `protected_by` null), is a cover to bound to as a place behind a solid is. Before, only
a solid's places had their way looked for when a team's bound asked the query, and with more than eight candidates hidden the dead ground ahead was never among the eight best by score
(the nearest ones), so a member without a solid ahead held behind the cover it had for the
rest of the fight. Now the query looks for the way to the covers to bound to that gain the
most ground towards the threat, hidden by the relief included, and a member ranks them by
what bounding needs (protection, progress in steps, the shorter way); a place the relief
hides must close on the threat by at least half the length of its way, since dead ground
runs along a fold and by progress alone the team shuttled along the last fold. Where the
relief hides a place, the query asks it of the highest ground within 0.35 m too
(`ARRIVAL_SLACK_M`): the soldier stops that far short of the place, and on a slope a place
hidden by a hand's breadth showed it (found by the test: a holder 0.3 m from its point was
seen). Taking cover behind a solid is as it was. No hash moved: no scenario and no example
has a behaviour with the cover numbers on broken ground without solids (`cargo xtask
wasm-hash`, and the native wasmcheck report byte-identical to the base). Oracles:
`gamecraft-sim/tests/it/relief_bound.rs`: ground whose profile is a triangle wave with the
sight over it in closed form, a team of four on the first crest and the enemy on a plateau
beyond; the query's candidates agree with the closed form, the dead ground 15 m ahead has its
way looked for when asked for a bound, and the team bounds from valley to valley, every
cover dead ground, hidden at each of them every tick, all behind the last fold within 180 s,
no round of a friend hitting home, then nobody leaves the last fold and in the last five
seconds nobody moves a metre; the same run the same hash; and the wasmcheck scenario
`ai-relief-bound` pins a bound over three crests natively and in wasm (every soldier down
behind both valleys and behind the last fold within 120 s, nobody seen at its cover). Not
here: a look over a crest (`design/ai.md`, *What is not here yet*).

**Reporting what was seen, in words** is done (2026-12-11, `design/ai.md`, *Teams*,
*Reporting what was seen*; `decisions.md` of that date): the tick a member of a team, or a
behaviour on its own, with the AI numbers first sees, by its own eyes, an enemy it has noticed
(knowledge 0.25) that nobody of its team reported in that contact, it says once what it sees
as `{tick, event: "report", team, entity, enemy, position, count, bearing_deg, distance_m,
place}`: who (`entity`, `$who`), which enemy (`enemy`, `$target`: the nearest it sees that
nobody reported) and how many it sees, where (the enemy's chest, a compass bearing clockwise
from north and the distance from the reporter, and the smallest named `zone` the enemy stands
in), and when. Each enemy is reported once a contact, a lost contact arms the reports again,
a member that is only told never reports, and nothing of it is in a hash. The engine holds no
English: the event carries its words by key (`key` `report.sighting.<direction>` or
`report.sighting_at.<direction>`, `args` `{who, count, distance (rounded to 10 m), place?}`,
`text` in the language in use; the engine's `en` and `nl-BE` files hold them and a pack's
files override them). A trigger waits for `{"event": "report", "who"?, "target"?}` and
relays it with a `message.show` whose `text` is `$report` (refused by `trigger.add` anywhere
else), a script reads `event.key` and `event.args`, and `ai.reports {entity?}` lists the
reports of the run, by character or by team. Oracles: `gamecraft-sim/tests/it/reports.rs`
and `gamecraft-engine/tests/it/reports.rs`; the wasmcheck scenario `ai-report` pins a report
of one enemy and the one that counts two natively and in wasm, with the words in English and
in Flemish, a radio trigger that is not `once` relaying both, and its count. Not here: what
the enemy is and does, and the words as sound (`design/ai.md`, *What is not here yet*).

**A contact reported again when it changed** is done (2026-12-11, `design/ai.md`, *Teams*,
*Reported again when it changed*; `decisions.md` of that date): a `report` event is said again
when an enemy the team reported stands `report_moved_m` or farther from where it was reported
last, when a member sees a count that differs from the one it said last, or when a reported enemy
went down (`report_down`); `again` says which (`moved`, `count` or `down`). At most one repeat
a `report_every_s` of the team, only what still holds then, and a new enemy never waits. The
three numbers are data of the `team` component (written only when not the defaults: 50 m, 5 s,
on), taken by `team.add` and `team.set`, shown by `team.inspect`; a behaviour on its own goes
by the defaults; nothing of it is in a hash and the 18 hashes of `ai-report` are as they were.
Oracles: `gamecraft-world/src/tests/team.rs`, `gamecraft-sim/tests/it/reports.rs` and
`src/reports.rs`, `gamecraft-engine/tests/it/teams.rs` and `reports.rs`. Not here: what the
enemy is and does, and the words as sound.

**The work of the cover queries is counted** is done (2026-12-11, AGENTS.md rule 18;
`design/ai.md`, *The query*): a cover query says how many places it weighed and how many rays
it cast (`cover::CoverWork`): a weigh is a place weighed for one body, a ray a line the query
casts through the spatial index (of sight to the eyes and the chest of a threat, from the
highest ground within the arrival slack, through the leaves, of the way and of a peek). What
the behaviours' queries did in a tick is the tick's work (`TickWork::cover_rays`,
`TickWork::cover_weighs`; `sim.state`'s `work` lists both) and the sums of the run are
`Sim::cover_rays` and `Sim::cover_weighs`; `Sim::cover_counted` gives a query's own work,
and a caller's `query.cover` is a read that counts nowhere. Nothing of it is in a hash. One
pinned hash moved on purpose: `held-back`'s `scout arrived` is the text of `sim.state`'s
answer, which lists the two counts now (repinned; the state hash at every second is what it
was). Measured on `ai-bound-depth` (four guards bounding through three rows of walls, 50 s):
before the low wall and the relief bound (`local/batch4`, the counters ported) 30 657 rays
and 3 253 weighs, after 43 137 and 4 835 (14.4 rays and 1.6 weighs a tick), for five per
cent more wall time; the counting itself costs nothing measurable (the same scenario with and
without the counters, interleaved: medians 0.76 s and 0.78 s). Oracles:
`gamecraft-sim/tests/it/cover_work.rs` (one query's counts by a closed form on a bare field;
a tick's work and the sums of the run) and `gamecraft-engine/tests/it/play_cmds.rs`
(`sim.state` lists both counts, 0 before the first tick).

**Held back by what the mesh does not know** is done (2026-12-06,
`design/navigation.md`, *Held back by what the mesh does not know*; `decisions.md` of that
date): a character that walks the mesh and makes less than a quarter of the progress it set
out to make for `after_s` (a `held` block on its behaviour, `ai.set`; 1 s by default) is held:
a `nav.held` event is raised and `sim.state`, `entity.get` and `gm.overview` say since when,
by what (`by`, or `unknown`), where, and how often it was tried. One that waits for a
character still on its way is held by it and nothing is planned against it (a queue files
through a doorway); the first try is a sidestep with the footprints of what holds it kept out
of the tiles the detour meets, every later try a new way to the same goal, and after `tries`
(2 by default) the order fails and says by what; `tries: 0` only says so, for a script on the
`nav.held` trigger. A world where nobody is held back hashes as it did. Since 2026-12-21 a
character that does not walk the mesh is held too: one that walks straight (an order without
`path: "nav"`, a guard going back to its post) and one driven by input (a player's character,
an agent's) says so after the seconds of its behaviour's `held` block (the engine's without a
behaviour), by what the collision names; the engine only says so, nothing is sidestepped,
replanned or failed (`decisions.md` of that date). Open: a rejoin of the sidestep chosen on
the way itself rather than at fixed distances beside it.

**What a held character costs a tick is counted** (2026-12-22, `design/navigation.md`, *Held
back by what the mesh does not know*; AGENTS.md rule 18). 1, 10 and 100 characters pushing
into the walls of a world full of walls (a lattice of 100 rooms) for 600 ticks: the held check
(`nav.held`) walked every character of the world for each that made no progress, 1, 10 and 100
looks a held character a tick; since the characters are listed by cell once a tick, 2 a
character a tick whatever their number, and the last 60 ticks cost exactly what the first 60
did. The step of a held character costs 24 to 136 solid tests a tick (the walls the index
finds in the 32 m cells around it: what any blocked step costs there), the check 17 to 68
members of the index and solids, nothing of the entity store and nothing of the physics;
`nav.held` is raised once a hold. The counts are `TickWork::held_looks` and
`TickWork::held_solid_tests`; `held_cost.rs` of the simulation's `it` suite holds the bounds,
and `held_cells.rs` checks the list against the walk, hold by hold and hash for hash.

**Done when:** a group of characters crosses a town to a goal over the navigation mesh, uses
off-mesh links (a jump, a ladder, a door), gives way to each other and to a moving obstacle, and an
agent outside the engine drives one character by the same input records as a player; the top-down
example uses it.

## M8: Audio

Positional sound, ambience that follows weather and place, with a description an agent can read
of what is audible where.

Step 1, sound as simulation data, built 2026-11-29 (`design/sound.md`): a world with `sound`
settings (`sound.set`) hears by level at the ear, a shot by its launcher's `sound_db` less what
its mounts silence, a step by speed and stance, an impact at a stated level; spherical
spreading, the air's loss per kilometre and a loss per solid between, through the spatial
index; `heard` events with the kind and the level, `sound.audible` at a point, deterministic
natively and in wasm. A world without settings keeps the rule of `sound_range_m`.
Step 2, the first playable cut, built 2026-11-30 (`design/sound.md`, *When it reaches the
ear*, *The crack*, *Playback*): in a world with settings a sound is heard when it reaches the
ear (343 m/s: `arrive_tick`, `arrive_offset_s`, the distance and the direction), a shot as a
`blast` with its band (near, middle, far), a supersonic round passing within 50 m as a `crack`
before the blast, with its miss distance; the host's ear (`sim.listen`) hears the same; steps
are softer at a slower pace. The window plays it: a pack's samples by weapon, calibre, band and
miss distance (`pack.json`'s `sounds`) or the window's own, through Web Audio in the browser
and through `cpal` natively (the opt-in feature `native-audio`, on in the release binaries since 2026-12-03, `decisions.md`),
with a master volume and mute; `examples/sound-range` fires at a listener from 600 m.
Step 3, sound as layers, built 2026-12-01 (`design/sound.md`, *Layers*, *Zones*, *The mix of
layers*): a pack's `sounds.events` (random containers, blend by distance or miss distance,
switch by environment and first person, per-file gains), a launcher's `sound_event`, the
crack's event, impacts by material; audio zones (`audio_zone`, the world's `audio_environment`)
on a grid; the window's mix with a seeded variety that replays the same, the air as a low-pass
beyond each layer's design distance, the HDR window and a voice budget, the first person's own
shot; the first game's draft loads as it is. Open: the flyby (the simulation has no flyby
event), ~~sound in the release binaries~~ (done 2026-12-03; development builds opt in), surfaces for steps, bands, ambience that follows
weather and place, arrival times in `sound.audible`.
Step 4, music and the mixer, built 2026-12-04 (`design/sound.md`, *Music and the mixer*):
buses as data of the world (`audio.bus.add/set/remove/list`, beside the engine's `master`,
`effects`, `music`, `ui` and `voice`), fades, ducks under a bus that sounds (`audio.duck`),
tracks as data (`music.add/remove`); the session plays music with an equal-power crossfade
(`music.play/stop/state`) on its own clock, in no state hash and no journal, from a trigger's
`do` too; the window mixes every voice through its chain of buses up to master (Web Audio in
the browser, a native mixer behind `cpal`), decodes a track ahead and loops it as one stream,
applies the ducks, and the pause menu has the player's own volumes (`audio.player.set`), kept
in the player's settings with the controls.
A pack's sounds through the layered catalog, built 2026-12-06 (`design/sound.md`, *The
samples a pack gives*, *Ambience*; `design/projects.md`, *Layering*; `decisions.md`,
2026-12-06): the `sounds` of a project's packs are layered by id as its models are, every
sound file is read from the pack that has it, and a dependency's ambience plays when the
root pack does not override it; a file no pack has refuses the open, naming the file and the
packs searched; an ambience layer may sound as its place says (`by_environment`: a volume and
a low-pass per environment, reported by `audio.ambience.state` and played by the window); an
export with its assets carries the sound files of every pack and the manifest beside the
world file, which the exported file and a web export's page read its sounds from.
The engines and tyres of vehicles, built 2026-12-08 (`design/sound.md`, *Engines*; vehicle
sprint D): a `sound` block of the `vehicle` component, loops by rpm and load and by the ground
and the speed, reported by `audio.vehicle.state`, in no state hash.
The tools and the actuators of a machine, built 2026-12-21 (`design/sound.md`, *Tools and
actuators*; for Spoilbank): a `sound` block of the `tool` component (a cut loop per soil by the
volume cut a second and pitched by the soil's resistance to cutting; a dump, a spill and a
scrape as one-shots, the first two by the volume) and an `actuator_sound` component beside a
joint's actuator (a flow loop by the speed over the rated one, a strain layer by the load
toward the stall, a clunk at a limit), given by `tool.add`/`tool.set` and
`joint.add`/`joint.set`, reported by `audio.tool.state` and `audio.actuator.state`; the window
follows them as it does a vehicle's. Open: no pack records them yet (a pack's own CC0 or CC-BY
recordings, with their licence records), the engine's note under a tool's load.

**Done when:** a world's sounds play in the window, natively and in the browser, with ambience that
follows weather and place, and an agent reads what is audible where (`sound.audible`, with arrival
times) for every sound the window plays.

## M9: Many players

A headless authoritative server, replication of entities and components by relevancy,
prediction on the client, joining from a browser; several game masters and many players in one
world. The target (2026-12-09): a large open world with up to about 64 to 128 players and game
masters, late joins and returns, native and browser clients in one session.

**Done when:** a headless server runs a world for two players in browsers and a game master;
entities and components replicate to the clients they are relevant to, and every replica a
client holds equals the server's quantised state of its tick; each client predicts its own
character, and its prediction agrees bit for bit with the server's state at each acknowledged
input; a player joins late and one who dropped comes back; the networked example plays to the
end. (Reworded 2026-12-09 with the model: a client no longer holds the server's whole state,
so it cannot compare the server's state hash; `decisions.md`, *The network model*.)

The model is decided (2026-12-09, `design/networking.md`): an authoritative server sends each
client the state of what is relevant to it, as acknowledged differences within a byte budget;
a client predicts its own character and vehicle with the same simulation code; the document
travels as journaled commands on a reliable channel; one link of datagrams, WebSocket first.
Ten steps:

- ~~**Step 1, the replication core without a socket**~~: built 2026-12-09
  (`crates/gamecraft-net`, L4). Quantised replicas read off a running simulation, relevancy
  with hysteresis, a priority accumulator within a byte budget, per-entity baselines moved by
  acknowledgements, and a loopback link whose latency, jitter, loss and duplication are data.
  A server and two clients in one process: every replica a client holds equals the server's
  of its tick, with and without loss; the bytes a tick for 128 players are pinned
  (`design/networking.md`, *As built*).
- ~~**Step 2, the session over the core**~~: built 2026-12-09 (`gamecraft-net`'s `NetServer`
  and `NetClient`, `net.state`). Seats and the handshake with the engine version and the
  project's fingerprint; a reliable channel over the same datagrams; the document stream as
  the records each journaled command changed, in journal order, and the records of moving
  entities with their replicas; the binary input record repeated until acknowledged and
  buffered by tick; a silent seat goes absent. Over lossy links a game master's commands reach
  both players in journal order, their documents equal the server's for what they hold, and
  every input acts in its tick (`design/networking.md`, *As built: step 2*).
- ~~**Step 3, a client's world**~~: built 2026-12-09 (`gamecraft-net`'s `view`). The states a
  client received kept by tick; the others shown `interp_ticks` (6) behind the newest,
  interpolated and never extrapolated; `NetClient::shown_world` is a `World` an engine session
  answers `entity.get` over and a renderer draws. Over lossy links the shown pose is the
  server's of the render tick, exactly where its state arrived (`design/networking.md`,
  *As built: step 3*).
- ~~**Step 4, prediction and reconciliation**~~: built 2026-12-09 (`gamecraft-net`'s
  `predict`, `Sim::set_character_state`). The server sends each seat the exact state of what it
  plays; the client steps its own character on its own input at once in a session of its own,
  keeps a ring of copies and, when the server's state differs, writes it and steps again. At
  100 ms each way every prediction equals the server's to the bit; a move the client cannot
  foresee is corrected within a round trip; the sweep reports the ticks stepped again. Open:
  the steering of the lead, the smoothing of a correction, the cost of a copy in Node (its
  lists are shared by the copies since 2026-12-22, `decisions.md`; the physics is still
  cloned whole) (`design/networking.md`, *As built: step 4*).
- **Step 5, sockets**: the native half built 2026-12-09. WebSocket framing in
  `gamecraft-net` (pure), `gamecraft-cli serve --net ADDR` (a world played at sixty ticks a
  second and served, stdin still taking the protocol) and `gamecraft-cli join URL` (a headless
  client): two clients join a served world over sockets, walk and see each other, and an agent's
  command on the server reaches both. ~~Open: the window's `net.host`/`net.join`, the browser's
  link and `?net=`, `mcp --net`, and the picture of a window and a page that see each other.~~
  The rest built 2026-12-10: the four commands on a window's own session (one `Serving`, the
  host keeping its own character from the seats), a joined window that shows the prediction
  by lending its simulation to the predictor, the page's WebSocket behind the same `Link`
  (`?net=`), `mcp --net URL` as a seat whose tools answer from the server, and the picture test
  of both windows (`design/networking.md`, *As built: step 5, the rest*). The example's round
  followed (2026-12-11): a window that serves and watches (`net.host {play: false}`), the warden
  at its control channel, two windows that follow the keepers' plans (`Game::follow_plan`,
  each decision a tick of the prediction), won at sixty frames a second and at one a second, and
  two real pages in the browser smoke test (`design/networking.md`, *As built: the example in
  two pages and a window*). Open: a record applied in place instead of a start over and `wss://`.
  How far ahead a slow page may steer was decided 2026-12-16: the lead stays capped
  (`decisions.md`).
- ~~**Step 6, rights and game masters**~~: built 2026-12-09 (`gamecraft-engine`'s `rights`,
  `gamecraft-net`'s `rights` and `NetServer::run_requests`, `net.role`, `net.kick`). Every
  command has a right derived from its scope in one place (`anyone`, `own`, `game_master`,
  `host`, `local`), published by `engine.commands`; the server checks each seat's command
  against it and refuses with a sentence naming the command and the seat; the seats' commands
  of a tick run in seat order; a game master or spectator gives view points of a free camera
  (`net.view`); the host gives roles and sends seats away. A hello that asks to be a game master
  is refused unless the server opens that seat. ~~Open: a player's queries are answered from
  the whole world, not only what is relevant to it~~ (answered only of what its client holds
  since 2026-12-10: a reading that names a moving entity outside a seat's relevancy is refused
  with a sentence, lists are cut down to it and never say how many were left out, a ray
  through it met nothing; `gamecraft-net`'s `knowledge`, one place deciding by the shape of
  the JSON; `design/networking.md`, *As built: what a player may read*); ~~`mcp --net` (an
  agent as a master over a socket) comes with the rest of step 5~~ (built 2026-12-10,
  `design/networking.md`, *As built: step 5, the rest*).
- ~~**Step 7, late join, return and the long run**~~: built 2026-12-09 (`gamecraft-net`'s
  `interest` and `AbsentRule`, epochs of the engine's journal, `journal.epoch`, `net.save`,
  `serve --epoch-dir`). A join at tick 100,000 costs the ticks and bytes of one at tick 1,000;
  a dropped player returns by its token to its character, which the absent rule stopped; an
  absent seat is given up after its keep; a difference put into a client's replicas is found
  by the interest hash and repaired; a run past the journal's cap is cut into epochs that replay
  to its hash (`design/networking.md`, *As built: step 7*).
- ~~**Step 8, events and lag compensation**~~: built 2026-12-09 (`gamecraft-net`'s `lagcomp`,
  `NetEvent`, `projectile.place`). Shots and sounds go once to the clients within their reach;
  a shot aimed at what a client's screen showed is rewound to it within a cap of 400 ms and
  hits, the same shot without the rewind misses, and one beyond the cap is not rewound
  (`design/networking.md`, *As built: step 8*).
- ~~**Step 9, scale**~~: built 2026-12-09 (`gamecraft-net`'s `grid`, `Server::work`). With
  128 clients and 5000 walking entities the server tests 2.2 % of the pairs, every packet
  stays within its 1200-byte budget, and the work of a packet tick is counted; the bytes of
  the earlier measurement did not move. Per-entity radii, the far ring, dormancy and
  WebTransport are left for when a game needs them.
- **Step 10, the networked example**: built headless 2026-12-09 (`examples/hearthward`,
  `gamecraft-net`'s `plan`, `network.set`). Hearthward (planned as Relay): a warden sets an
  ember down, one keeper takes it with `body.pick_up` and puts it down at the handing stone,
  the other carries it into the hearth, whose trigger ends the round; played to the end in one
  process over lossy links and over sockets (`serve --net`, the warden on standard input, two
  `join --plan` clients). The scenario's variables and objectives travel with the document; a
  player's right for `body.pick_up` is checked on its `by` character and for `body.put_down`
  and `body.throw` on the holder; the absent rule is the world's (`network.set`); a server
  without `--epoch-dir` says it drops epochs and counts them (`design/networking.md`, *As
  built: step 10*). Messages over the network and the telling of a role change: built
  2026-12-10 (`Session::messages_since`, `NetServer::note_messages`, `Message::Notice` and
  `Message::Seat` on the reliable channel; `design/networking.md`, *As built: messages and a
  seat's role*). The same round by two windows that joined and one that serves and watches,
  in the window's own code, with the warden at the host's control channel: built 2026-12-11
  (`design/networking.md`, *As built: the example in two pages and a window*). A seat the server
  lets go is told why and its socket is closed; a page joins once its frames run steady and
  returns to its seat with its token, and its plan goes on (2026-12-11). The stills of its
  exported bundle's own page, in two browsers on a software adapter, were looked at and
  described, and the round plays to its end there (2026-12-11). Open: the same on a GPU. An
  export carries the game's languages since 2026-12-11 (`design/locale.md`, *A bundle*): the
  page of Hearthward's bundle shows the welcome text where it showed the key.
  It carries the game's HUD profiles and menus since 2026-12-16 (`design/hud.md`, *A bundle*):
  the page draws the pack's own HUD and opens its own menus, where it drew the engine's.
- ~~**Step 5 (the rest)**: the window's and the page's link~~ (built 2026-12-10); WebTransport
  *(planned, step 9's transport)*; ~~then the networked example in two pages and a window~~
  (2026-12-11).

## M10: Interface

Menus and a heads-up display described as data, drawn in the window, readable and operable
through commands. The first-person view of a held weapon: a view model of its own and a camera
that goes to the optic when the player aims, so that the dot an optic declares (roadmap item 19)
is what is aimed with; a world that draws its optics needs no screen crosshair.

**Loading screen with stages and progress, asked for on 2026-12-22**: done 2026-12-22. The
window keeps pumping its events while a world opens, a session is joined or the scene is built
whole: the dear part of the build (the plants' levels) is made in slices of a frame, and the
window draws a loading screen with a bar that only moves forward, the stage in words (en and
nl-BE), a count and tips. A loading screen is a pack file `loading/<id>.json` in the HUD's
vocabulary (the engine's `default` is one); `view.loading` reads it, `view.render {loading}`
previews one (`design/hud.md`, *Loading screens*). Since 2026-12-24 the start of a game shows it
too (Play, `--play`, a restart that takes a while): what waits for the start runs in slices
(`decisions.md`, 2026-12-24). Since 2026-12-26 a native window opens before its project is read and
shows the screen meanwhile, also when the project cannot be opened (`decisions.md`, 2026-12-26).
Open: the scene's build is still one frame.

**The HUD and the inventory screen as data, asked for on 2026-12-03** (slices 4 and 5 of the
inventories in M5): HUD profiles as pack files with widgets (text, icon, bar, compass tape,
prompt, marker, screen effect) on anchors, bound by name to the player character's state, a
built-in profile equal to today's HUD, `hud.list`, `hud.set`, `hud.state`, `view.render`'s
`hud`, and a world that may narrow the profiles (`view.set`'s `hud_profiles`); then a generic
two-pane inventory screen whose every action is an `inventory.*` command, with `ui.open`,
`ui.close`, `ui.state` and `view.render`'s `ui`, its layout from the pack. Both are drawn with egui
(`decisions.md`, 2026-12-03).

- ~~**Slice 4, the HUD as data**~~: done 2026-12-03 (`design/hud.md`). Profiles in packs
  (`pack.json`'s `hud`, `hud/<id>.json`), bound by name to the player character (bindings whose
  mechanism does not exist yet read `null`: `weapon.chambered`, `weapon.pouch.*`,
  `load.counted_kg`, `held.item`, `held.view`), the built-in profile, `hud.list`, `hud.set`,
  `hud.state` (the oracle), `hud.check` (and the input actions `check_magazine` and `inventory`,
  the latter opening the screen of slice 5), `view.set`'s `hud_profiles` and `view.render`'s `hud`.
  The widgets are painted with egui (the layer in `gamecraft-render/src/ui.rs` the inventory
  screen reuses); the screen effects are renderer passes, `desaturate` and `blur` approximated.
  Two generic example profiles in `examples/hud-demo`. The window's text input is a menu item
  since 2026-12-20 (merged in batch23): a `field` of a data menu, typed into in the window and
  set by `ui.act` with `type`, read by a `command` button (`{"bind": "field.<id>"}`);
  `design/ui.md`, *A text field*, and `examples/hud-demo`'s score card (`menus/scorecard.json`)
  shows it. Kindle Isle's start menu uses it since 2026-12-20 (feat/kindle-name): a Host screen
  and a Join screen, each with a field for the player's name and for the relay's address (the
  joiner's at first, the host's too since feat/host-addr the same day), bound into `net.open`
  and `net.join`; `view.render {ui, screen}` pictures one screen
  of a menu; a session's button that is refused leaves the window waiting, the screen up.
- ~~**Slice 5, the inventory screen**~~: done 2026-12-03 (`design/ui.md`). Two panes, the own
  container tree and the other (an opened container, else the ground within reach); `ui.open`,
  `ui.close`, `ui.state` (the oracle) and `ui.act` (the screen's operations as a command),
  `view.render`'s `ui`, `for` and `other`. Every move, take and drop becomes the
  `inventory.move`, `inventory.pickup` or `inventory.drop` an agent sends, `who` the screen's
  character, journaled as sent: the same entries and state hash. The layout is the pack's
  `ui/inventory.json` (pane backgrounds, slot boxes as shares of a pane, colours, a text size,
  refusal texts), validated by `gamecraft-project`; without one the panes are plain lists. The
  window opens it with `inventory` or `interact` on a container, closes it with the action,
  Escape, or when the other goes out of reach, is gone or may no longer be taken from; the character
  stands still meanwhile and the simulation runs on. Magazines show by feel (the HUD profile's
  bands) unless the profile's `inventory_rounds`. Example pack `examples/inventory-demo`.
  **Open:** egui-winit (the window feeds the screen through its own pointer path,
  `design/ui.md`). (A long slot in a box and a split of a stack on the screen were open here
  until 2026-12-08; see the bullet below.)
- ~~**Folded containers on the inventory screen**~~: done 2026-12-06 (`design/ui.md`,
  `decisions.md`, 2026-12-06). An item that holds items and sits in a slot is one row, with a
  mark, its name and a count of what it holds, until a press unfolds it in place (the key bound
  to `inventory_fold`, the right mouse button on its row, or `ui.act {op: "fold", item}`) and
  folds it again; the layout's row budget counts it as one row, so a kit of seven items no
  longer pushes the containers around it behind `+N more`. The fold is the window's state, per
  item id: in `ui.state` (`folded`, `holds`, `folded`), never in the world, the hash or the
  journal. A container starts folded unless its item kind says `starts_folded: false`. The
  example pack's kit (`examples/inventory-demo`, `evidence-fold.json`). **Open:** unfolding
  near the bottom of a full list does not scroll its rows into view.
- ~~**A long slot and a split of a stack on the inventory screen**~~: done 2026-12-08
  (`design/ui.md`, `decisions.md`, 2026-12-08). A slot the layout draws in a box is a list of
  its own: the box shows as many item rows as it is tall (`box_rows`, one rule for the engine,
  the window and a picture), the wheel over it and `ui.act {op: "scroll", pane, slot, by}`
  scroll it, bounded to the slot's items, `ui.state` says what it shows (`window`), and a sign
  above and below its name counts what is left out. A stack splits through a count entry (the
  key `inventory_split`, Shift with the left button: half the stack, a plus and a minus, a
  *Split* button, Escape) into `inventory.move {who, item, count}` without `to`, which takes
  the units off the stack into a new item beside it; refusals name `count` and the nearest
  valid value. Tests: `gamecraft-engine`'s `tests/it/inventory.rs`,
  `tests/it/ui_screen.rs`, the renderer's, the window's, and a still of each in
  `gamecraft-cli`'s `gpu.rs` (`out/inv-split-evidence/`).
- ~~**Pack fonts**~~: done 2026-12-05 (`design/ui.md`, *Fonts*; `decisions.md`, 2026-12-05). A
  pack names two fonts by id in `pack.json` (`fonts: {body, title?}`), TrueType or OpenType
  files under `assets/fonts/` with their licence records (CC0 or CC-BY in this repository), and
  the window's egui layer draws its HUD, its menus and its inventory screen in them: the body's
  font in front of egui's, the titles' in a family of their own. A font is checked whole at the
  open (`gamecraft_project::fonts::check`: the SFNT structure and a Unicode character map, 4 MiB
  at most), since epaint panics on a file it cannot parse; an error names the pack and the file.
  A character the pack's font lacks is drawn by egui's own per glyph and told once, a box when
  no font has it: the localisation keeps working. `asset.list` gives them `kind` `font`,
  `project.info` lists them with their licence and use, `project.export` with `with_assets`
  and `cargo xtask export` carry them, and a web export's marker names them for the page. The
  Skyllop example uses Aileron (Sora Sagano, CC0): regular and bold. **Open:** `asset.import`
  of a font file, a third place (a HUD's numbers), right-to-left layout.
- ~~**Localisation and accessibility**~~: done 2026-12-04 (`design/locale.md`). A pack gives
  `lang/<bcp47>.json`: a flat map from a key to its text, with named placeholders and a plural
  form (a small ICU-like subset, the categories of CLDR); the engine ships its own strings as
  `en` and `nl-BE`; later packs override earlier keys and the engine is the lowest layer. A HUD
  profile's words, a layout's refusals and `message.show`'s text take `{"key", "args"}`; a
  missing key falls back to the language alone, then to `en`, then to the key itself, is
  remembered once and never panics. The language is the player's setting, else the system's
  (`LC_ALL`/`LC_MESSAGES`/`LANG`, in the browser `navigator.language`), else `en`; the window
  takes `--lang`, the page `?lang=`. The player's settings (the language, the text size
  0.75 to 2, the palette, reduced motion) are kept beside the controls' bindings
  (`gamecraft/settings.json`, the page's local storage), changed in the pause menu (`ui.act`)
  or by `ui.setting`, and never in the world. A widget's colour may name a role (friend, foe,
  warning, objective, health), which a palette remaps; the palettes keep 3:1 between friend and
  foe and between warning and health under the Machado 2009 simulation. Commands:
  `locale.list`, `locale.get`, `locale.check`, `ui.setting`; `ui.state` and `hud.state` report
  the language, the settings and the words by key. **Open:** right-to-left layout (a script
  egui's default font lacks is covered by a pack's own font since 2026-12-05, *Pack fonts*).

Pulled forward on 2026-11-28 (the owner wants controls as rich as a military simulator's):

- ~~**Stance, adjustable stance height, lean and free look in the simulation**~~: done
  2026-11-28 (`design/stance.md`). Nine notches from prone to standing tall, moved through at a
  limited pace; `sim.input` takes `stance`, `stance_adjust`, `lean`, `lean_adjust`,
  `head_yaw_deg` and `head_pitch_deg`; the eye, the muzzle, the hit volume, the speed and the
  steadiness of a shot follow; `gm.order` gives behaviours a stance; hashed only when a character
  is not at the default. Added 2026-11-30 at the owner's request: the **walking pace** (`pace`,
  `pace_adjust`: a share of the walking speed in steps of a quarter, the whole walk by default;
  the plain wheel steps it; `design/stance.md`, *The pace*), hashed only when it is not the
  default. The model's visible crouch and prone pose is drawn since 2026-12-01 (see M6;
  `design/stance.md`, *The picture*). **Open:** a lying body's length as a collider.
- ~~**Vaulting over walls and onto blocks, the eye kept out of what is solid, jump stands a
  crouched or prone character up**~~: done 2026-11-29 (the owner's play test,
  `design/vault.md`, `design/stance.md`). A press of `vault` (V in the window, an action of
  the map) finds the obstacle along the facing within 0.8 m, up to 1.3 m, and moves the
  character over it or onto it in 0.6 to 1.2 s along a fixed path; a `vault` event for
  triggers; hashed only while it lasts; the window follows the arc and lowers what it holds.
  A lean and a rise stop 12 cm from a solid or the ground (beyond the near plane), so the eye
  never enters a wall. `jump` while crouched or prone asks for standing tall instead. Since
  2026-12-06 `jump` asks for the same vault first and jumps where there is none (one key), and
  the reach, the highest top and the room beyond are the character's (`vault` block;
  `decisions.md`, 2026-12-06).
- ~~**Vegetation hides, movement shows**~~: done 2026-11-28 (`design/ballistics.md`, *Cover in
  vegetation`). The leaves of every plant along a line of sight take visibility away by
  Beer-Lambert (densities per kind of plant in `species.list`); the seer's own bush leaves the
  first metre free, so a character in a bush sees out and is seen only near; a moving target is
  seen 1.5 to 2 times as far, a prone one in grass less; a shot shows the shooter for two
  seconds within 300 m. `query.line_of_sight` says `visibility`, `gm.sight` and `gm.overview`
  say `revealed`. Nothing in the state hash. The three points left open then are closed
  2026-12-06: a plant's own `leaf_density_per_m`; the season, as `environment.set`'s
  `leaf_fraction` (a crown out of leaf keeps a tenth of its density, an evergreen keeps its
  leaves, a grass is not thinned; `decisions.md`, 2026-12-06); and `query.raycast` with
  `leaves: true`, which lists the crowns along its way and the visibility left. **Open:** the
  picture, which draws every plant in full leaf.
- **Tiled map images** (2026-12-03): a sheet can span multiple textures while keeping
  its calibration, grid and player tools in one pixel space.
- **Map detail at every zoom** (2026-12-03, `design/map.md`): mipmapped sheet images,
  optional world-space vector features, grid clipping to a sheet body and a per-sheet zoom limit.
- ~~**The map screen: a paper map of the pack**~~ (#22): done 2026-12-02
  (`design/map.md`). A pack declares sheets in its `pack.json` (`maps`: an image, its transform
  from world metres to image pixels, a grid of its own in metres); the window's `map` key (M,
  the pad's east button) opens the first one full-screen over a dark table: panned and zoomed
  with the mouse, the grid reference under the cursor in the carried item's font, the held
  compass laid on the sheet and turning with the heading, and the private tools (`map_tool`:
  ruler, protractor, pencil, marker with short text; `map_erase`) whose notes are the player's
  own state outside the project. `map.list` names the sheets, `view.render {follow: {map}}`
  takes a picture of the screen. Nothing says where the player is (a decision). The sound's
  `mute` moved to Ctrl+M. Open: a key for the other sheets of a pack, the pad's pan and zoom,
  the engine's own text.
- ~~**A map grid in its own frame and richer font glyphs**~~: done 2026-12-02
  (`design/map.md`). A two-point similarity rotates and offsets a grid independently of the
  sheet; a sheet may supply its own readout font, and fonts accept spaces and degree signs.
- **Controls as data** (actions, bindings, layered defaults; the window's keys and the gamepad):
  in progress, another branch.

Pulled forward in part (2026-11-28, play tests):

- ~~**The first-person weapon is held, follows the look, and aims down its sights**~~: done
  2026-11-28 (`design/held-weapon.md`): what a character carries is drawn relative to the eye
  (a model declares its hold in its file; stated defaults), at the hip and, while the `aim`
  action is held (the right mouse button or the pad's left trigger by default), on its sight
  line; `sim.input {aiming}` narrows the dispersion and is the only part the simulation hears.
  From the next play test (2026-11-29): the shooter's own muzzle flash is a small flash at the
  held weapon's muzzle (the engine's quad 62 cm from the eye filled the view behind the
  optic), and running bobs the weapon by a quarter more than walking at 1.4 times its cadence
  (it swung twice as far, three times as fast); the camera itself does not bob.
  Open: a visible pose of
  the arms, a second hold for a sidearm. An optic's field of view while the aim button is held
  is the focus's, its own view is its held view's (both 2026-12-01, below).
- ~~**The held weapon stays out of the walls, and lies on the ground**~~: done 2026-11-29,
  from the owner's play test (walking into a wall drew the optic and the receiver through its
  face; lying split the weapon, its lower part under the terrain)
  (`design/held-weapon.md`, *Out of the walls and off the ground*). Each frame the window
  casts a ray from the eye along the weapon against the simulation's solids (read through its
  index: nothing in a hash) and draws the weapon back and turns it up until its muzzle is its
  clearance in front of the wall, smoothly; while a solid is there the aim is let go, an
  input the player could give anyway. Lying, the weapon rests at the height of its sight and
  its muzzle stays over the ground; since 2026-12-08 a picture rests it there too (the lie
  share is the simulation's `Posture::lying`, handed to a renderer by `RenderRequest.lying`;
  before, only the window worked it out and a still of a lying character drew its weapon 20 cm
  under the eye). Since 2026-12-23 `view.render` keeps it out of a wall too while a simulation
  runs, by the window's own rule, and says so as `held` (the next item).
- ~~**The held weapon's handling, four requests**~~ (the sandbox game's requests 106 to 109):
  done 2026-12-23 (`decisions.md` of that date). A picture keeps the held weapon out of a solid
  as the window does (`design/held-weapon.md`, *A picture*); `character.sway.moving` widens the
  wander at a walk and `launcher.rest` narrows the kick and the wander while the shooter is
  still in one of its stances, with `rested` in `sim.state` (`design/ballistics.md`);
  `component.list` names every field of a launcher and a character, held to the parser by a
  test. Open: a deliberate deployment of a bipod (`rest.deploy`), with an input and an arc.
- ~~**The eye was inside the own body while the stance changed**~~: done 2026-12-24
  (`design/held-weapon.md`, *The body in the first person*): the viewer's own body goes with the
  eye until the new stance is reached, in a window and in a still. Open: a still through a
  character's eyes never pitches, a look down shows no legs, and one foot leaves the ground for a
  few ticks on the way up from a crouch.
- ~~**A model, an image or a sound a game names while it plays is there**~~: done 2026-12-23
  (`design/streaming.md`; `decisions.md` of that date). What an entity names of a pack is said
  in one place, component by component, for the renderer, the browser's page, the export and the
  licence check; a weapon given in play, its attachments and the spent case of its round reach
  the renderer, and a page fetches them without waiting. Open: a page measures no model that
  comes late, so such a model does not collide there; and the page fetches no images of
  terrain layers.
- ~~**A window made its pipelines twice**~~: done 2026-12-23 (`decisions.md` of that date): a
  view's renderer is made for the quality it draws at, one family of pipelines where it made
  two. Open: the pipelines shared by the renderers of one device, which is VisionCraft's.
- ~~**The magnified picture of an optic draws the shooter's own front sight**~~ (a game's
  request 101): done 2026-12-08 (`design/held-weapon.md`, *Magnification*;
  `decisions.md`). Since the held model was built, aiming through a 4x prism sight drew the
  rifle's front sight post sharp and magnified in front of the objective, over the lower
  half of the lens, where the release before the held model had shown the lens alone. A lens
  that magnifies (its `magnification` over the aimed view above 1,
  `gamecraft_render::held::lens_magnifies`) leaves the viewer's whole held model out of its
  picture: the weapon and its attachments, the hands, the body and what it wears, each drawn
  into a point at the eye; a red dot or a 1x tube keeps them, its picture being the eye's
  own. Checked on the GPU (`crates/gamecraft-render/tests/held.rs`,
  `a_magnified_sight_leaves_the_viewer_s_own_weapon_out_of_its_picture`, pictures
  `render-held-scope-own-*.png`): red before green, the rifle's grey over the lower half of
  the lens view before, the world to empty hands now; the window's frame and the still
  agree. The same with the mannequin, the gloves and the example weapon, a 4x optic on the
  weapon's sight, in an id picture (`crates/gamecraft-render/tests/first_person_body.rs`,
  stills `fp-scope-4x.png` and `fp-scope-dot.png`). Open: a faint, defocused silhouette of
  the weapon in its place, as data on the optic (off by default).
- ~~**An arsenal: a container whose stock does not run out**~~ (the sandbox game's request
  102): done 2026-12-08 (`design/inventory.md`, *Endless stock*; `decisions.md`,
  2026-12-08). `stock: endless` on a `container`: a take out of it, by a character or the
  game master, lands a copy of the item and of everything it holds (a weapon's magazine with
  its rounds, a pouch's contents, a prefab's children), every entity under a fresh id in a
  fixed order, and the original stays in its slot, so the crate's contents and their order
  are stable for a loot screen. A container inside it is endless only if it says so. A copy
  is at most 256 entities (`too_large`), putting in stores as any container does, and
  `inventory.get` and `entity.get` show `stock`. No hash moved. Open: the inventory screen's
  layout has no words for `too_large` (the engine's sentence is shown); the arsenal crate,
  its look and its loot prompt are the game's.
- ~~**Focus zoom: a click of the aim button toggles the aim, holding it focuses the view**~~:
  done 2026-12-01, from a play test (`design/controls.md`, *A click and a hold on one button*;
  `design/held-weapon.md`, *Focus*). A `click` trigger beside the `hold` on one button: the
  aim toggles on the release of a short press, a press held past `hold_ms` (200 ms, data of the
  controls file) is the window's `focus` action, and the simulation hears only the toggled
  `aiming`. While focused the view's field of view eases (0.2 s) to the `focus_zoom` of what
  is carried (0.67 by default, an estimate for the play test to match; 1.0 for a red dot that
  should not zoom), declared by a weapon's hold and by an optic's reticle, and the weapon's
  sway is steadied by `focus_steady` (the hook for a stamina limit later; none now). The same
  play test's two faults were fixed with it: a long press on the stance latched nothing (the
  tick after asked the crouch back), and a held Alt did nothing for free look in the native
  window on some desktops (the window now takes the modifier keys from the platform's word
  too). Open from the same play test's requests:
  - **A held view**: a key raises a held item's view (binoculars, a compass) with its own
    field of view and a full-screen overlay; the heading or position it shows is bindable, for
    a needle or a dial.
  - **A map screen**: full screen, the pack's image with a world-to-image transform, pan and
    zoom, the held compass laid on the sheet, a ruler and a protractor, drawing and markers
    with text, the grid reference under the cursor; private markers first, no own-position
    marker.
- **A fall hurts** (the owner's play test of 2026-11-29: a jump off a building cost nothing):
  done 2026-11-29 (`design/falls.md`). A character with `health` that lands faster than
  6 m/s (a 1.8 m drop) loses health by the impact speed, is down at 11.5 m/s (a 6.7 m drop, two
  storeys) and loses all of it from 16 m/s; a `fall` event, and `down` as a hit gives it. No
  document field and no pinned hash moved. Water and hit zones done 2026-12-09
  (`design/falls.md`, *In water* and *Hit zones*): a fall into water deep enough to swim in
  costs by the speed of the entry (nothing up to 16 m/s, a 13 m drop; all of it from 30.5 m/s,
  100 ft/s), shallow water stays ground; a body with hit zones takes a landing on its legs, and
  boots are the one armour it meets; a trigger waits for `fall` by `who`; the entry speed is
  state, hashed only while somebody is in such a fall. Open: what a hurt leg does to walking
  (a pack's).
- ~~**A held item's view of its own: binoculars, a compass**~~ (a game's request): done
  2026-12-01 (`design/held-weapon.md`, *Held view*). An attachment declares a `held_view`:
  `fov_deg` or `zoom`, an `overlay` image over the picture, `raise_s`, a compass `needle` that
  follows the character's heading (a damped second-order follow, exact at any frame rate,
  settled within half a degree in `settle_s`), `readouts` (heading in degrees and in 6400-mil
  mils, position) in a bitmap `font` of the pack. The `raise_held` action (B, the pad's north
  button; a toggle where a controls file says so) raises it in the first person while the hands
  are free and the character is not down; while raised the character walks and neither fires,
  aims nor runs; the simulation hears nothing and no pinned hash moved. The card and readouts
  are a *face* a screen lays with a transform (for the map screen); `view.render` with
  `follow.held_view: "raised"` makes a picture of it; `sim.state` gives `heading_deg`.
- **Map screen** (done 2026-12-02, `design/map.md`): full screen on a key, a pack image with
  a world-to-image transform, pan, zoom, the held compass laid on the sheet (the held view's
  face, `gamecraft_render::held_view::face`), ruler and protractor, drawing and markers with
  short text, the grid reference under the cursor, private markers first (shared later with
  multiplayer), no marker of the player's own position; later: a map-reading pose. The grid
  reference is the sheet's own grid in world metres, without a georeference
  (`decisions.md`, 2026-12-02).

Begun 2026-11-28 out of turn, at the owner's request: **the controls are data**
(`design/controls.md`, `decisions.md`). Named actions (buttons, held axes, relative axes) with
bindings (a device input by its physical name, modifiers, a trigger, a scale), layered as the
engine's defaults, a pack's `controls.json` and the user's own overrides; a resolver tells a
hold, a click, a toggle, a double tap and a long press apart (the hold's time is the file's
`hold_ms`, 200 ms; a click and a hold of two actions on one button are how one button does two
things, 2026-12-01), and Ctrl and the wheel adjust the stance
while the plain wheel steps the walking pace (`pace_adjust`, bound by default since 2026-11-30;
nothing was on the plain wheel before). The host commands `input.actions`, `input.bind`,
`input.unbind`, `input.reset` and `input.conflicts` read and change the map; the window's
`Controls` reads it instead of matching keys. Wired into the integration branch 2026-11-29:
`aim` is an action (the right mouse button and the pad's left trigger, which no longer runs),
and the window turns the stance's, the lean's and the free look's actions into the fields
`sim.input` has (`stance`, `stance_adjust`, `lean_adjust`, `head_yaw_deg`, `head_pitch_deg`;
`design/controls.md`, *From the actions to the simulation's fields*). Done 2026-12-04:
an unbound `stance_cycle` action lets a pack bind one key for the whole stance, with taps
and holds using `hold_ms` (`design/controls.md`, *A click and a hold on one button*). Open:

- the controls menu, drawn in the window and operated through the same commands;
- `reload`: no field of `sim.input` yet, so the window holds its value and passes none on;
- in the browser, a pack's `controls.json` beside a fetched world (today only a project or a
  world file with a pack brings one), and something that changes the map there (the menu).

Added 2026-12-02: **a pack declares its own actions, four engine actions, and a flashlight**
(`design/controls.md`, *A pack's own actions* and *The flashlight*; `design/ballistics.md`,
*Fire modes and zeroes* and *Hold breath*; `decisions.md`, 2026-12-02). A controls file
declares actions under `actions` (name, kind, label, group, bindings; never an engine action's
id), listed by `input.actions` with `owner: "pack"` and bindable like any action; what is on
reaches `sim.input` as `actions {name: value}` and is simulation state, hashed only while any
is on, with an `action` event for triggers and `action()` / `action_went_on()` in expressions.
The engine actions `fire_mode` (through a launcher's `fire_modes`: safe, semi, burst, auto),
`zero_up` / `zero_down` (through its `zeros_m`, one setting a tick) and `hold_breath` (steadier
while it aims for 8 s, then worse until recovered; estimates) are fields of `sim.input`, hashed
only when used; `flashlight` (L) switches the `light` the character carries, simulation state
hashed only where it differs from the document, drawn as a spot along the look when the light
declares `cone_deg`. Open: the held-breath numbers to be matched by a play test, the window's
picture of a spent breath beyond the sway (a sound, a blur), `reload` as a field of `sim.input`
(above).

Added 2026-12-02: **carried weapons switch in the simulation** (`design/held-weapon.md`,
*Carried in slots*; `design/controls.md`, *Carried weapons*; `decisions.md`, 2026-12-02). A
character's `weapons` component (named slots, each with a launcher, a model and sockets;
`switch_s`, an estimate) is played: the slot in the hands acts wherever the simulation read a
launcher, each slot keeps its own rounds, fire mode and zero, `sim.input`'s `weapon` (next,
previous, by name or index) switches in `switch_s` during which nothing fires and a reload of
the slot put away is cancelled, state hashed only once a switch moved the slot off the
document's `active`, a `weapon` event for triggers, `sim.state`'s `weapons`, the journal
replaying it, and the held parts of the launcher in the hands following a switch
(`design/clips.md`, *The parts of a carried weapon*); the engine actions `weapon_switch` (`KeyQ`), `weapon_previous` and
`weapon_slot_1` to `weapon_slot_8` (the number keys) deliver it from the window. Open:
`switch_s` to be matched by a play test.

Added 2026-12-03: **the picture of carried weapons** (`design/held-weapon.md`, *Carried in
slots*; `decisions.md`, 2026-12-03). The selected slot's model is held and the others are
stowed at their sockets; switches lower and raise them and play their authored clips. The
window and `view.render` follow the live selection and its visible part states.

Added 2026-12-06: **recoil and the sway of the sight line in the simulation, a launcher's
start mode and a behaviour's selector, the fraction of a cyclic rate, a breath let go in its
pause, the reload of a plain launcher, a `tap` trigger and a rule of the controls**
(`design/ballistics.md`, *The sway of the sight line*, *Recoil*, *A reload* and *Hold breath*;
`design/ai.md`, *The fire mode by range*; `design/controls.md`, *Bindings* and *A rule:
an action that means another*; `decisions.md`, 2026-12-06). Every shot of a launcher
with a `recoil` block kicks its shooter's aim, stacking and coming back over `recovery_s`,
hashed only while any is left; every character's sight line wanders by stance (2, 1.2 and
0.5 mrad, ×2.5 after a run: estimates), steadied by a held breath, a function of the time
that no hash keeps, and the window's camera and dot follow it, so they are on the line the
rounds take; `sim.state` says `kick_mrad` and `sway_mrad`, `query.aim` has `recoil: false`. A
launcher starts on `start_mode`; a behaviour with `select` rules steps its selector by range
and fires as the mode asks, `shot_interval_s` apart. A rate keeps the fraction of a tick. A
breath let go before its limit costs nothing. `reload` refills a plain launcher, a slot or a
held weapon without a well. A `tap` fires once on a short release beside a `hold` on the same
key. A rule `{while: "aiming", action: "run", means: "hold_breath"}` of a controls file makes
the run key hold the breath on the sights. Open: the recoil and sway numbers to be matched by
a play test; the kick not scaled by a support (a bipod, a rest) the engine does not have yet;
one state for a rule; a spent breath's picture beyond the sway.

Added 2026-12-07: **the muzzle velocity comes from the weapon's barrel and the round together**
(`design/ballistics.md`, *The barrel*; `decisions.md`, 2026-12-07). A round card states the
barrel its `muzzle_velocity_mps` holds at (`reference_barrel_m`) and how much the speed changes
per metre of barrel (`velocity_per_barrel_m`, signed); a launcher states `barrel_m`, and the
same two of its own round. The shot leaves at the card's speed at the launcher's barrel: the
same round at 922 m/s from a 0.51 m barrel and 880 m/s from a 0.37 m one; `query.aim`'s drop
and time of flight follow, and a shot fired as it says passes within 3 cm of its point where
the other speed misses. `query.aim`, `sim.state` and `sim.fire` say `muzzle_velocity_mps`;
`query.flight_table` flies the launcher's own round at its barrel. A suppressor adds no rifled
length. A card or a launcher without the fields flies and hashes as it did. Bad values are
refused naming the card and the field, and a round that would leave a barrel at nothing is
refused naming the round and the barrel. Open: the zero of a launcher that names a round of
another card is still its own round's; a table for a card whose speed curves with the barrel.

Checked 2026-12-08: **the drag of a round is the published one** (`design/ballistics.md`, *As
checked: the drag*; `decisions.md`, 2026-12-08). A note of the day before feared it three
times too strong; every link was checked against published tables and none was wrong: the
law, the launcher's form of the coefficient, the air, the Mach column and the step stand, and
no hash moved. The oracles are literals now, in G7 and in G1 (a round of measured drag from a
textbook, an open solver's table, a public calculator's charts), within 2 %, and a G1 table
is in the engine for them; no document field chooses it yet (open). The `zeroed-shot`
scenario's screens stand on the ground, so its hits are on them (re-pinned).

Found in the owner's first-person play test (2026-11-29), in order of priority. Most of it is
done since, and described above: vaulting, the weapon kept out of walls, the hold when prone,
the eye kept out of walls, falls and the reload's simulation (its picture is being built).

- **Vaulting and climbing over walls**: a movement action (Arma's `V`) that, in front of an
  obstacle up to about chest height, lifts the character over or onto it at a limited pace, in
  the simulation (hashed only when used), with its own speed and noise; behaviours may use it
  later. Needs the obstacle's height along the facing from the colliders.
- **The held weapon does not pass through walls**: when the muzzle of what the eye carries would
  enter a solid within its length, the weapon is pulled back and raised (as military simulators
  do) instead of drawn inside the wall; aiming is blocked while it is, and a shot leaves from the
  bore as before. Drawing only, unless the simulation must refuse the shot (decide then).
- **The held weapon when prone**: the hold of a lying character puts the weapon on the shoulder
  at the eye's height, never into the ground in front of it.
- ~~**The receiver of the held rifle is cut at a cheek weld** (the sharp wedges at the sights'
  base): the near plane of a view through the eyes is 10 cm and a cheek weld puts the
  receiver's rear 5 to 10 cm from the eye.~~ Done 2026-12-01 with the real night (item 21
  above): the buffer is reversed-Z since VisionCraft v0.2.4, the near plane through the eyes
  is 1 cm with no far plane, and `a_rifle_at_a_cheek_weld_is_drawn_to_its_rear_face` in
  `tests/held.rs` passes (`decisions.md`, 2026-11-30 and 2026-12-01). The decal lift by the
  reversed quantum is done too (2026-12-07).
- **Space stands up from prone or crouch**, as in military simulators, instead of jumping.
- **The eye never enters a wall**: a lean (and a raised stance) stops where the head would
  touch a solid, with a margin of at least the camera's near distance (today the view can look
  through a wall at its end).
- **Fall damage**: a landing faster than a survivable speed costs health by the impact speed
  (a jump from one storey hurts, from three storeys downs), legs first once hit zones exist.
- **Reload**: a `reload` field of `sim.input`, a magazine's state in the launcher, the time it
  takes, and an animation of the view model (with M6's clips). ~~The animation~~ done
  2026-12-04 for every reload, in both persons (`design/held-weapon.md`, *A visible reload*):
  the simulation's reload drives a sequence by hand or the weapon's own clip, fitted to the
  reload's time; the rest was done with the inventories on 2026-12-03.
- ~~**The weapon lowered on a toggle**~~ (the owner's play test of 2026-12-04, item 54: a key
  that lowers the weapon, as military simulators have): done 2026-12-04. With a weapon in the
  hands `raise_held` is the simulation's toggle (`sim.input`'s `raise_held`), nothing fires
  until the weapon is up, and the pose is drawn in both persons
  (`design/held-weapon.md`, *Lowered on a toggle*). Open from it: the pose's numbers are
  estimates for the play test.
- ~~**The weapon down while it runs**~~ (the same play test, item 55: a runner carries its
  weapon across its chest): done 2026-12-04. The simulation puts a running character's weapon
  down (`sim.state`'s `weapon_down`), nothing fires until the run stops and the weapon is up,
  and both persons draw the pose (`design/held-weapon.md`, *The run pose*).

- **Menus with clear feedback, asked for on 2026-12-22** (the owner: menus and loading screens
  must give feedback; a developer must make their own menus without Rust): ~~hover, pressed,
  selected (a focus ring) and disabled rows in the style's colours; keyboard and pad
  navigation; a busy row while its command runs; the line under a row that failed; confirm
  dialogs as data; notices ("Saved in slot 2"); `ui.click` and `ui.hover` sound cues a pack
  binds; fades that honour reduced motion; every state in `ui.state` and driven by `ui.act`~~
  done 2026-12-22 (`design/ui.md`, *Feedback*). ~~A menu's style as a file of the menus folder,
  layered by id, `default` for every menu, bad fields a sentence and never a refusal;
  `view.render`'s `menu_state` to preview any menu in any state; *Make your own menu*~~ done
  2026-12-22 (*A menu's style*), with Spoilbank restyled through data alone. ~~Menu files
  reloaded while the window runs~~ done 2026-12-23 (below). Open: a `ui` bus of its own
  for the cues, the loading screen behind `Game::loading_begins` (its own card).
- ~~**The player's settings and the controls in a menu**~~: done 2026-12-23. `choice` and `slider`
  name the settings of the view, the mouse and the picture (`design/locale.md`), kept with the
  player and outside the hash; `bindings` shows a named set of actions, keys by their names in the
  player's language, an axis as its keys. Open: `plants` waits for a detail of its own in
  VisionCraft; no window mode was tried on a real display yet.
- ~~**A start menu's row changes the game it begins**~~: done 2026-12-24 (`decisions.md`;
  `docs/menus.md`). The simulation starts first and the row's command changes the running world,
  so the document stays as it was; `restart` takes `then`, and Play again of the examples goes
  straight into play. Open: the same row over a window's control socket.
- ~~**Menus that explain themselves, with tabs and pictures**~~: done 2026-12-23
  (`design/ui.md`, *Tabs*, *What a row means*, *A row with its value*, *Pictures in a menu*,
  *See what you write*): a `help` on every row and where a screen shows it, a setting as one row
  with its value, the colours of the words under the pointer and on the selected row, a row of
  tabs by pointer, keys and pad that Escape leaves as one, a dialog and a notice with a fill of
  their own, an image as an item and a backdrop per screen that covers any shape of window, a
  title that is cut said by `menu.check`, and the menu files read again while the window runs.
  `examples/spoilbank`'s settings use them; `docs/menus.md` builds such a menu from nothing and
  is run by a test.

**Done when:** a pack's menus (start, pause, settings, key bindings), HUD and inventory are data,
drawn with egui in the window and headless, every element operable through commands, and every
example uses them for its score and its menus.

## M11: Mods and distribution

Packaging a game and its mods, a web export, versioning and migration of the formats; a place
in the browser where a person describes a game and plays what an agent built.

Versioning and migration of the formats is done (2026-11-29): every document says its format
version, a file without the key is version 1, an older file is brought up step by step on read
and a newer one is refused naming both versions and the engine (`design/formats.md`,
`decisions.md`). No state hash moved. Open under M11: a version key for the other readers
(layer files, terrain edits, the bake record, the journal, controls), on the same framework,
and one for prefab files when their layout changes.

Next under M11 (2026-11-29): every release ships an **AppImage** of the window app beside the
plain binaries, one file to double-click on a Linux desktop, which also runs the command-line
tool (`GameCraft-<tag>-x86_64.AppImage cli <args>`). It needs a Vulkan driver from the system
and bundles no GPU driver. The packaging is a Rust command, `cargo xtask appimage`, and the
release workflow only calls it, so a local run and CI build the same file. Project tooling in
general lives in `xtask`, not in scripts in other languages; the one exception is an offline asset
generator that wraps a library only Python has (`tools/characters/base_body.py`, over Anny), whose
output is committed and which neither the engine, the tests nor CI run.

**Exporting a game** (2026-12-04): `cargo xtask export --project <dir> --world <id> --target
<web|linux|windows> --out <dir>` makes a game of a project as something a player opens
(`releasing.md`, *Exporting a game*; `decisions.md`, 2026-12-04). The project is opened with
the checks of `project.open` through the release CLI first; the bundle is the marker
`game.gamecraft.json` (which the window reads beside its program, or beside the page, and
which gives the game its name, version and icon from the root pack), `credits.txt` from
`asset.credits`, and only the files the world uses: natively the packs mirrored under `game/`
in load order, so a mod's relative paths still resolve; for the Web the world as one file
with its assets and its ground. The bundle is opened again from inside itself and compared
with the project before a target wraps it: a static folder (WebGPU in the browser), the
engine's AppImage with the game in it, or a zip with `gamecraft.exe`: on Windows built
there for the host's toolchain (`x86_64-pc-windows-msvc`), elsewhere cross-built for
`x86_64-pc-windows-gnu`, which needs that target's linker where the export runs.

**A Windows build on a runner with its linker (2026-12-06):** the release workflow has a sixth
job, `build-windows`, on a Windows runner: it builds `gamecraft-cli` and the window for the
runner's own toolchain and zips every game of the list around that window; `export-games`
takes the zips in before `SHA256SUMS` is written and `publish` needs it, so a release ships the
Windows zip of every game or is not published. The mingw cross-build, allowed to fail, is gone.
`ci.yml` checks the programs and xtask for `x86_64-pc-windows-msvc` on every run
(`check-windows`). Two paths that the file system of Windows refuses were found by reading and
fixed with a test each: a dependency's `..` behind the verbatim path of `canonicalize`
(`read_packs` of the automation, `select::packs` of xtask), and `--out` compared by spelling
with the project. The job is complete but untested: no release has run it. Open under M11: the
browser place.

**An exported game is the whole game** (2026-12-25; `releasing.md`, *Exporting a game*,
`design/projects.md`): an export carries everything its packs give (maps, loading screens with
their images, controls, graphs, effects, markings, ammunition, the inventory's screen, credits),
the models only a prefab, a trigger's command or a script names, and a warning that names the
script where a name cannot be known. The page of a web export reads the same files, and
`measured.bin` gives it the measurements of the models that come late, so a page and a native
window agree on them from the first tick. A test exports a project with one of everything and
compares what both answer. Open: the page has not the clips a list beside a model adds.

**Done when:** a game and a mod are packaged, a release ships the binaries, an AppImage and a web
export of every example, every reader carries a format version, and a person in the browser
describes a small game and plays what an agent built.

## Extensions: optional features a game turns on

Decided 2026-11-29. A feature that only some games need is an extension:

1. its own crate (`crates/gamecraft-<feature>`), at the layer its dependencies put it, which
   nothing below the app may depend on;
2. a cargo feature on the app that compiles it in (default on), so the app also builds and runs
   without it;
3. a rule in the world document that turns it on while playing (default off), so a game that
   does not ask for it shows nothing of it.

The pattern is written in `architecture.md` with the first extension.

- **Game-master mode in the window** (`gamecraft-gm`; built 2026-11-30 on `feat/gm-mode`,
  merged into the integration branch the same day): the same `gm.*` commands as M2, now with the
  mouse and keys. A key switches between playing and directing; a free camera flies
  over the map; click and drag to select characters, right-click to send them (over the
  navigation mesh), keys for hold, patrol and formation; a list of the pack's prefabs with a
  ghost under the mouse to place one; take over a character and play it; a small text HUD. Every
  action is the existing command, so the journal records and replays it.
  - **Placing and arranging with the mouse** (built 2026-12-16 on `feat/gm-place`): the list
    of prefabs is a catalog drawn in the picture, a panel of rows grouped by what a prefab is
    (vehicles, characters, items, objects, lights, zones) with a search over id, name and
    tags; a click on a row takes the prefab. Its ghost is green where it can stand and
    red and crossed where the ground is too steep or something stands in the way; a click
    there is refused with the reason. The wheel turns the ghost by 15 degrees, a click places
    it and Shift and a click places again. A selected entity is dragged over the ground,
    turned (R), duplicated (Ctrl and D) and removed, on the running world, with `entity.set`,
    `prefab.spawn`, `entity.add` and `entity.remove_many`; Z and Y take the game master's
    own edits back and do them again, by the command that reverses each (a running world has
    no history of its own). Open: whether a prefab can stand is the window's check, not yet a
    query an agent can ask; a removed entity comes back under a new id, a plain entity
    without its children; a prefab has no picture in the catalog.
- **Vehicles** (M4 step 8): their own crate, as above.
- **Later**, from an extensions design: move the features that exist today into extensions in
  the same way: the `gm.*` commands, stance, ballistics and wounds, navigation AI.

## Versatile engine: small games that show the range

Decided 2026-11-29; a main track since 2026-12-04 (the developer: GameCraft must be usable for
more than the sandbox, with real examples). Each example is an original game of our own (its
name, its look and its rules), a pack under `examples/` built only with commands, played to the
end by an agent over MCP with a pinned state hash, and with a picture. Each tests another part
of the engine:

**What done means for an example (the developer, 2026-12-05).** The first exported AppImages
all opened the engine's example valley instead of their game (fixed the same day: the window
now finds the marker at the root of an AppImage), and the developer found the examples did
practically nothing. An example is a real, small, playable game, not a tech demo: a goal, a
score or a clear win and lose state, a start and a pause menu with the controls shown, and an
understandable first 30 seconds. It is done only when it is exported, its exported bundle opens
its own world, and at least three stills of actual play (start, mid-game, win or lose) were
rendered from that bundle and looked at by a reviewer; a passing bundle check is not enough.
Besides the list below, two or three more small original games in other genres are wanted (a
top-down arcade game, a racer on the vehicles, a short platformer). The platformer is
**Skyllop**, done 2026-12-05 (`examples/skyllop`): a side-on hop over floating slabs to a
beacon, with a platformer's jump (`design/falls.md`) and menus that pause and open by a
condition.

1. **Stackfall**, a falling-block puzzle: pieces of three to five cells drop into a well, a
   full row clears, the drop quickens as rows clear. Tests pack scripts (M5 step 2), a grid
   kept in the world, an orthographic camera as data, a score and menus (M10), keys.
   **Done 2026-12-05** (`examples/stackfall`).
2. **Tumble**, a physics puzzle: knock a stack of crates and planks off a plinth with a few
   thrown balls. Tests bodies, queries and joints (M4 steps 5 to 7). **Done 2026-12-05**
   (`examples/tumble`). Playable by a person the same day: the thrower takes a ball and throws
   it by hand (M4, *takes a body in its hands*), an aim arc, start, won and lost menus in `en`
   and `nl-BE`, sounds, and `playthrough-person.json` wins with `sim.input` only.
3. **Courier**, a top-down game: carry parcels across a small town past patrols that
   search for you. Tests a top-down camera, navigation and behaviours (M7), triggers, the HUD.
   **Done 2026-12-05** (`examples/courier`); the end of a shift is a menu since the same day
   (won, caught three times, the last parcel lost, the clock: `menus/won.json`,
   `caught.json`, `lost.json`, `time-up.json`, in `courier_pictures`), and its controls list
   has no mouse look.
4. **Ridge**, a vehicle game: a time trial over hills in a four-wheeled vehicle. Tests
   vehicles, seats and the vehicle's camera (M4 step 8). **Done 2026-12-08**
   (`examples/ridgeback-run`, Ridgeback Run): one lap of 1.2 km across a generated ridge,
   through eight gates in order and before four minutes, on gravel, grass and the soft mud of
   a hollow, dry and in the rain; the car is the engine's vehicle dynamics as they are and
   the course is terrain built by commands; the rules are five pack scripts and a trigger (the
   reset key runs `body.teleport`), the best time of each weather a record; the laps of
   `tools/drive.py` (94.0 s dry; 122.7 s in the rain since the afternoon of 2026-12-21, when
   the driver began to brake for the jump on the ground run-water soaks and left the hollow
   to its corners: 125.8 s that morning, braking for both; 116.6 s before) replay
   to one state hash natively and
   as wasm; stills of its play over the control protocol, looked at.
5. **Relay**, a networked game: two players in browsers and a game master in one world,
   carrying a token between them. Tests M9. **Built headless 2026-12-09** as **Hearthward**
   (`examples/hearthward`): a warden sets an ember down on a heath at dusk and two keepers
   bring it to the hearth before it goes cold, handing it on at least once; played to the end
   by plans over lossy links and over sockets; a page joins a served world in headless Chromium
   and walks its seat's character (2026-12-10, `browser-smoke/net-smoke.mjs`); the round by
   two pages and a window, and the stills of its exported bundle, whose page speaks the game's
   languages (2026-12-11).

Later examples, each for what the first five do not test (the order follows the engine):

6. **Lamplighter Drift**, a side-view glider: ride updrafts from chimneys and light rooftop
   lamps before night falls, in the world's own wind. Tests 2D sprites, parallax and a side
   camera. **Done 2026-12-06** (`examples/lamplighter-drift`): the town, its street and the
   houses and hills behind as tile maps of sheets the pack draws by script, the glider, the
   lamps and the chimneys as sprites; a lamp shown and hidden with `entity.set {visible}`;
   an orthographic side camera; two game-over menus by the reason, and stills from its
   exported bundle.
7. **Mirror Garden**, a turn-based optics puzzle on a hex grid: turn mirrors and prisms until
   the coloured beams reach their crystals, levels made from seeds. Tests turn-based input,
   undo per move and generated levels. **Done 2026-12-06** (`examples/mirror-garden`): a
   turn-based world steps on its input and `sim.undo` takes its turns back
   (`design/turns.md`); its rules are scripts over world variables, with a Python twin. Its
   open points closed 2026-12-07: a move is also a menu button's command (`move: true`) or a
   turn a script asked for (`request_turn()`), so after *Next level* and after Play the board
   is lit with no key pressed, and the window's turn loop is tested (no tick without a move,
   one a move, one for a button's move).
8. **Hollow Bell**, first-person exploration of a dark cave where sound shows the space (a bell
   you ring, its echoes). Tests audio as play: reverb zones, music, the mixer. **Done 2026-12-05** (`examples/hollow-bell`).
9. **Tidecourt**, a two-player versus game in the browser: each side drops weighted blocks on a
   see-saw island, and whoever tips it into the sea loses. Tests rollback over the engine's
   determinism, with physics.
10. **Burrow Keeper**, a small colony sim: dig tunnels, give workers their jobs, last the
    seasons. Tests many agents at once, long sessions, and saving and resuming. **Done
    2026-12-06** (`examples/burrow-keeper`): seen from above (an orthographic top-down camera);
    the engine's `task` and `worker` components (`design/tasks.md`) carry the jobs and the
    navigation follows the digging; 240 workers step 242 ticks a second in a debug build, and
    20 000 ticks with a save and a load in between end on the same hash.
11. **Kindle Isle**, a two-player versus game on the rollback peer mode: lanterns appear on a stone
    one at a time, each of two players carries them to the three braziers of their side, and the
    first with three lit wins; a jump or a bump makes the carrier drop one. Tests the peer mode
    as a game is played: two seats, a round that begins by itself, the same inputs by windows,
    by headless peers and by one session. **Done 2026-12-19** (`examples/kindle-isle`): the island
    at dusk built by commands, the judge's five scripts, menus with *Play*, *Host a game* and
    *Join a game* (two screens of the start menu where each player types a name and, since
    2026-12-20, the relay's address) and
    *Two seats on this machine*, a HUD in `en` and `nl-BE`, eight sounds; the agents'
    round (3 to 1 at 23 s) to one state hash natively, as wasm and over a lossy relay; stills
    with the HUD looked at.
12. **Spoilbank**, a heavy-machinery sandbox (the developer, 2026-12-20): a small quarry and a
    building site where one to four players take jobs (dig a trench, level a pad, fill a hollow,
    haul gravel to a crusher), earn money and buy better machines: a wheel loader, a dumper, an
    excavator and a dozer. The ground stays as the players leave it. An original game of our own,
    its name, look, map and machines ours. Tests ground that is moved, machines with working
    tools, water that runs and saving a changed world. The game is not built yet: the pack is
    built as far as the engine goes (step 5, part a, 2026-12-20: `examples/spoilbank`), and
    the engine work comes first, each step a capability in its general form with closed-form
    oracles. batch25 (2026-12-21) merged the engine work so far, steps 1, 3 and 4 below with
    the felling events and the trunks that stop a round, and the pack's part a. batch26
    (2026-12-21) merged the rest of the engine work approved that day: the actuators of step 2
    and the tools that dig (parts a and b), the loose soil a wheel finds and the compaction it
    makes (step 1), and the batch's fixes. The steps:
    1. ~~**Ground that can be moved** (M3/M4): a tool takes a volume of soil out of the terrain,
       the volume is carried (in a bucket, a bed) and set down as a pile that settles to its
       angle of repose; the volume taken equals the volume set down (an oracle), the change is
       an edit of the document so a saved world keeps it, and it stays deterministic and equal
       natively and in wasm. Soil types as data (density, angle of repose, how hard a blade
       bites), layered as the painted material layers are.~~ Done 2026-12-20 (`design/soil.md`):
       a soil layer of the document (per sample how deep the firm ground was cut and how high
       loose soil lies on it), six soils and a world's own, a `load` component, `soil.take`,
       `soil.put`, `soil.settle`, `soil.define`, `soil.forget`, `soil.inspect` and `query.soil`;
       a heap settles to its angle of repose by a deterministic slump pass that runs where the
       terrain is cut, into it and at its edge; the volume taken is the volume set down, the
       ground is rebuilt in the tiles that changed, on a running world too, and the
       `soil-dig-dump` scenario (a tool takes ground away, a wagon carries it and a heap grows
       where it is tipped) hashes alike natively and as wasm. The follow-up of 2026-12-20
       redraws a dig per chunk: the terrain chunks over the changed samples and a ring round
       them, their road chunks and the apron where it is touched, are replaced in place and the
       rest of the scene stays (a bite on the 400 m site is 1 chunk and 8,192 triangles where a
       whole build is 17 and 89,600; counted by the renderer). The terrain collider per tile was
       tried the same day and not taken: characters are pushed differently across a tile's
       border and the pinned hashes move (`design/soil.md`). Since 2026-12-21 a dig beside a
       building whose walls stand on the ground redraws the chunk and that building's item, not
       the scene, and its picture is a whole rebuild's to the pixel.
       A tyre on the loose soil finds the soil's softness, not the surface's, since 2026-12-21,
       and a wheel packs what its rut goes through: the sample lies lower and denser with the
       same mass, the next pass sinks less and never below the firm ground, and the ruts are
       written into the document every half second where they settled a millimetre
       (`design/soil.md`, *Compaction by wheels*; the `vehicle-loose-soil` and
       `vehicle-compaction` scenarios). A soil says how much of its volume it keeps since
       2026-12-21 (`packed_volume_share`, 0.8 for every soil the engine knows, a world's own
       by `soil.define`; no pinned hash moved), and a compacted track is drawn a little darker
       and smoother than the loose soil round it, read from the soil layer.
       A ground rebuilt in place is a whole build's, to the bit, since 2026-12-22: moved soil
       in one tile was laid on twice, or dropped, by the next change in another
       (`decisions.md`, *One ground*).
    2. **Machines with working tools** (M4): hydraulic joints driven by input (an excavator's
       boom, stick and bucket, a loader's arms, a dumper's tipping bed, a dozer's blade) on the
       joints and vehicles that exist, the tool's contact with the ground calling step 1, and
       the load's mass on the vehicle's dynamics. **Part a done 2026-12-20**
       (`design/physics.md`, *Actuators*): an actuator on a hinge or a slider
       (`{speed_dps, max_torque_nm}`, `{speed_mps, max_force_n}`), driven toward its target by
       `sim.input` (`targets`, `axes`) and by a seat's `controls`; it reaches its target at its
       speed and stops there without swinging past, stops at its limits, holds under its load
       and stalls above it, and what it carries is read back in `joint.inspect`,
       `vehicle.inspect`, `sim.state` and `body.assembly` (a vehicle's mass and centre of mass
       follow its tools). The `hydraulics` scenario (an excavator that swings its arm round and
       lifts a crate, a dumper that tips one out at `tan phi = mu`, a loader, a dozer, a crane
       that stalls) hashes alike natively and as wasm. **Part b done 2026-12-21**
       (`design/soil.md`, *Tools*; `design/physics.md`, *Tools on bodies*): a `tool` component
       on a body, a bucket's or a blade's cutting edge, with `tool.add`, `tool.set`,
       `tool.remove` and `tool.inspect`. Each tick the edge cuts the ground its way goes
       through, as far as the chain's drives can push (their limits over the chain's kinematics,
       not a contact's impulse: a cutting edge has no contact to read once the ground ahead of
       it is cut), and a bucket pushed into rock stalls while one in sand goes through. A bucket
       keeps what it cuts as its `load` up to `capacity_m3` and lets it go when it tilts past
       `dump_deg`; a blade and a full bucket push a ridge before them; a body weighs its load, so
       the boom feels it. Taken from the ground equals carried plus set down at every tick, and
       the `tool-dig` scene (the excavator digs a bucket of sand, swings and dumps it) hashes
       alike natively and as wasm. Not yet: a load of more than one soil, teeth and wear, and
       the stick's overshoot under a laden bucket (the actuators' owner).
       **Part c done 2026-12-21** (`design/soil.md`, *Bodies that carry*): the third kind of
       tool, a body, holds what a bucket dumps over it and tips it out through its tail past
       its angle, and weighs it, so a laden truck sits lower and accelerates less; the
       `dump-body` scene loads a truck with two bucketfuls, drives it 20 m off and tips a
       heap, hashed alike natively and as wasm.
       **Saving a changed world proven 2026-12-21** (`design/save.md`, *A site that is saved
       mid-job*): a site made of data alone (a soil layer with a heap and a hollow, a bucket on
       a hinge chain with its ring swinging, a laden dumper in its ruts, rain and a spill under
       way) saved mid-job by `sim.save`, by value, by slot and by path, plays on from
       `sim.load` to the same hash at every tick as the run it came from; a kept document
       round-trips and starts a run that reads the same ground and loses no sand; a rut keeps
       how fast it springs back over a keep since then; the `save-site` scenario hashes alike
       natively and as wasm. **What a bucket or a body holds is drawn,
       2026-12-21** (`design/soil.md`, *A load is drawn*): a mound of the soil over the
       carrier's opening, as large as the share it is full, in the colour of the ground the
       soil wears; one item and a draw in each pass that draws it, only while there is a
       load, and no hash moves. **Coarse cells 2026-12-21** (`design/soil.md`, *Tools*, *Coarse
       cells, and the bodies round a tool*): on Spoilbank's 2 m cells a digging excavator is no
       longer thrown: a tool narrower than a cell takes a share of a sample, a tick takes at most a
       bucket's fill rate and a tenth of it as a ridge (a full bucket that cannot carry its ridge is
       held), ridges, dumps and the slump pass keep off the bodies that stand on their own, and the
       capacity's moment arm has a floor of 0.2 m; the `dig-coarse` scene digs a bucket and
       loads it into a truck parked beside the excavator with nothing parked moving more than a
       few centimetres and the volume kept every tick. Not yet: its five buckets, which wait for an
       actuator that holds its target under its load; a solid bucket's collider on cells
       wider than it (the scene's bucket meets nothing), and ground cut from under a resting body is
       not limited as rising ground is.
       **The pit's ring road is climbed** (2026-12-21, `gamecraft-sim`'s `ramp_climb` test, from
       the pack's numbers): the dumper, empty and laden with 12 m3, drives a 1 in 12 ramp of
       80 m under `ai.drive` on firm gravel and on loose soil and stops at the top within its
       time bound (the way over the speed of the order, plus three times the work over the
       rated power: 37 s empty, 64.8 s laden; it takes 31 to 64 s). Two engine causes stood in
       the way and are fixed: a tyre resting on the ground read the seams of flat ground as
       tilts (`design/vehicle-dynamics.md`, step 1), which cost the laden dumper its pull on
       loose soil, and the order planned its stop with more brake than a laden dumper has
       (`design/ai.md`, *Driving*). On the pack's tyres the rut of the loose ramp takes 11 kN of
       the 36 kN its first gear pulls; let down from 250 to 120 kPa it takes 3.6 kN.
       **The jointed load is carried** (2026-12-21, `gamecraft-sim`'s `joint_load` test): a
       third engine cause, found by a check of the ring road's open numbers. The wheel model
       counted the chassis body alone, so the dumper's bed and its load weighed on its tyres
       and in none of its sums: the struts settled 28 kN under them and the rolling resistance
       was a third of what it should be. The copy of the chassis is now the chassis with every
       dynamic body a joint holds to it (`design/vehicle-dynamics.md`, *A vehicle's jointed
       bodies*); a vehicle with nothing jointed to it steps to the bit as it did. Counted
       whole, the laden dumper takes 6 to 7 s longer over the ramp road (arrived at 49.3 s on
       gravel, 61.4 on loose soil, 63.5 let down, inside the same bounds), and what holds it
       on the loose ramp is 41 kN against its first gear's 36, let down 34. The drive it lost
       on tyres let down is the friction of its own chassis' rear edge on the ground, the
       pack's geometry: named for the pack in `decisions.md`, 2026-12-21, with the numbers to
       look at again.
    3. ~~**Water that runs** (M3): water that flows downhill over the terrain into puddles and
       ponds and wets the ground, which changes grip (the surfaces table) and how soil
       behaves.~~ Done 2026-12-20 (`design/run-water.md`): a layer of storage cells over the
       height field, state of the running world, stepped every third tick; water from a source
       (`water.source`), a pour (`water.pour`) or the rain runs downhill, gathers in puddles,
       soaks in, dries, and a tyre's grip, the rolling resistance and the soft ground's
       strength follow it (`vehicle.inspect`, `query.water_depth`, `query.ground_height`);
       the `run-water` scene is bit-equal natively and in wasm. The shoreline 2026-12-20
       (`design/run-water.md`, *The picture*): a pond's sheet ends where its level crosses the
       ground and runs into the dry bank beside it, so its outline is the ground's and not the
       cells'; the soaked rim's bands end where the soak crosses their bounds. Since 2026-12-21
       how much a soaked soft ground gives way is the ground's own (`soft.softening`: sand 0.1,
       a ploughed field 0.4, mud 0.5, a snow road 0.6, a world's per surface; no longer one
       constant for all; `design/run-water.md`, *How much a soaked ground gives way*). Since
       2026-12-21 the water follows the ground a dig moves in the tick it lands
       (`design/run-water.md`, *The ground moves*): a command's dig or fill in play and a
       tool's cut, dump, ridge and slump name the rectangles the ground moved in
       (`HeightField::moved_from`), the layer reads its cells over them again and no others
       (`Runoff::ground_rereads` counts them), and water over a dug hollow runs into it, over
       a filled one rides up and runs off, never buried; the `wet-dig` scene is bit-equal
       natively and in wasm. Since 2026-12-21 the water runs downhill in every direction
       (`design/run-water.md`, *The flow*): over every face it goes from the higher surface to
       the lower, whichever side it is on, and a step is found before it is made, so a plane
       tilted down to the west, the north, the east or the south takes a pour to its low edge
       in one time and one volume (until then water ran east and south only, and an L-shaped
       pit never levelled); the `run-water` and `wet-dig` scenes are pinned again for it, as
       wasm too. Not yet: the picture of it where a host draws no water layer, a current in a
       puddle. The lumps of the sweep and the lost rain on large maps 2026-12-28
       (`design/run-water.md`, *The sheet*; `decisions.md` of the same day): where the terrain
       has more cells than the layer may hold, the rain stands on a sheet of coarser cells (16 m
       on 2 km, 64 m on 8 km), all held, their ground the mean of the samples in them, stepped
       by the layer's own code over a grid of any cell size; every cell the layer holds is
       rained on every step, the sweep goes over the sheet's cells and no visit gives a lump;
       after 600 s the same rain stands 11.5 mm over 2 km and 11.8 mm over 8 km where 1.5 and
       0.08 mm stood, nothing refused, a step of it at most half as much again as the full
       layer's and no give-way pass; on a slope the water stands as deep as the rain's
       kinematic wave says (99 % of it over 7 km of a 5 % plane on 8 km), with no stripe
       across it. Not yet of it: the join into fine cells at a hollow (`rainpools`), and the
       pile before the terrain's edge, which the layer has too.
    4. ~~**Felling and breaking**~~: done 2026-12-20 (`design/physics.md`, *Felling and
       breaking*): `plant.fell` cuts a tree and its trunk falls about its stump's edge as a
       body, in the time its equation gives, and lies; `entity.break` breaks a `breakable` into
       pieces whose volumes add up to its own, the same from the same seed; both are edits of
       the document, both act on a running world, and the `felling-and-breaking` scenario of
       `cargo xtask wasm-hash` pins them natively and in wasm. Since 2026-12-20 they are
       events too (`plant_felled`, `trunk_landed`, `entity_broken`; `decisions.md`), so a
       trigger can wait for a tree to go down or a crate to break. Since 2026-12-21 a round
       stops at the trunk of every standing tree, health or no health (a trunk is cover), and
       the one that uses up a tree's `health` fells it, by the shooter (`decisions.md`).
    5. **The game** (a pack): jobs, money, a shop of machines, a menu and HUD, co-op over M9.
       *Part a done (2026-12-20)*: `examples/spoilbank`, one player: the site built by commands
       (a pit 7 m deep with a ring road of a twelfth cut into its wall, a crusher, a yard, a
       building pad, a hollow), the loader and the dumper as vehicles (the excavator and the
       dozer drive, their tools wait for step 2), three jobs on a board (haul 6 m³ to the
       crusher, level the pad within 12 cm, fill the hollow), money, a shop with a better
       dumper, saving by slot, six menus, a HUD, `en` and `nl-BE`, eleven sounds, and an
       agent's playthrough of the first job to a pinned hash natively and as wasm. The bucket's
       work stands in with `terrain.sculpt` (marked in the rules) until the pack takes step 1,
       which landed on 2026-12-20 (above). The co-op's engine side is proven (2026-12-21,
       `design/networking.md`, *As built: moved ground and tools*): a dig, a heap and a
       compaction write reach the clients whose cells hold them as a difference of the samples
       that moved, a tool's load travels in its record, and two peers of which one digs end
       on one hash over a lossy link, a late joiner too. And a sculpt of the ground
       (2026-12-21, *As built: sculpted ground*): a game master's `terrain.sculpt` in a
       served world reaches every client as the strokes that changed, never samples, a late
       joiner too, and the strokes a rule makes inside a tick are one hash across rollbacks. Open: steps 1 to 4 in the game, the
       co-op in the game itself, two to four players.
       *The machines stand (2026-12-24)*: the excavator is a real one's by its maker's page, all
       four stand on their wheels from the first second, and a crane sets up one that lies over
       (`vehicle.right`). *The site is won with them (2026-12-25)*: the recorded play does all
       three jobs, the dozer's pass over the pad included; a bucket ordered up comes out of
       ground it cannot cut; the HUD warns while the excavator drives with its arm out to the
       side. *Soil is seen falling (2026-12-25)*: off a bucket, a body, a wall and a blade's
       ridge, with dust where it lands, by the engine. Open: the excavator's seat is on
       its undercarriage, so its driver's eyes do not turn with the house; and a dumper set up
       against a person who stands there does not come to rest: the wheel on their side loses
       the ground now and then until they step away.

Cameras as data (orthographic, top-down and side) are done (2026-12-04). 2D sprites and tile
maps are done as a capability of the engine (2026-12-06: the world's `sheets`, `sprite` and
`tilemap` components, `tilemap.*` and `query.tile`, drawn through VisionCraft's sprite and tile
pass; `design/sprites.md`). What the examples still need beyond the milestones: interface from
scripts, and audio playback (with M8). The examples that exist,
`examples/lantern` and `examples/skirmish` (*Prototypes*, above), stay and keep their hashes.
An editor and the game-master mode as an extension are under *Extensions*.
