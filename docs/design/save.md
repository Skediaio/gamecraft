# Saving a running game

`sim.save {}` returns a JSON checkpoint of a playing session at the current command
boundary. `sim.load {"save": ...}` restores it and returns its tick and state hash. A host
can write or read the same JSON with `path`, or keep it **by slot** (below); both lie in one
folder, the save root. `sim.saves {}` names that folder and lists the slots. In the window,
F5 saves and F9 loads the slot `quick` of the current world's saves.

## The save root

Every save of the running game lies in one folder, the same for every host that asks (the
command line, MCP, a script over the window's socket, the window's own F5), whichever door it
comes through: a slot (`<slot>.json` in the root) or a relative `path`. Before 2026-12-06 a
relative path was inside the automation's write root, which the window does not have, and the
window's quick save lay in its configuration folder (`decisions.md`, *One root for a save*).
The rule, in order:

1. A project that is open: its own folder, `saves/<world>/`. The engine makes the folders
   when something is written there, and writes a `.gitignore` into `saves/` that ignores
   everything below it: saves of play are the player's, never a pack's files.
2. Otherwise a world file or a document without a source: a folder of the user's data,
   `gamecraft/saves/worlds/<key>/`, where `<key>` is 16 hex digits of FNV-1a over the file's
   path, or over the document's name and seed. The data folder is `XDG_DATA_HOME` when it
   names an absolute path, else `$HOME/.local/share` (Windows: `%LOCALAPPDATA%`); a host may
   name another (`Host::set_data_dir`, as tests do). Saves are data, not settings: they lie
   here, not in the configuration folder the settings use.
3. An exported game's window names its root itself (`Host::set_save_root`):
   `gamecraft/saves/games/<pack id>/<world>/` for a bundle that opens a project, and
   `gamecraft/saves/games/<key of the game's name>/<file>/` for one that opens a world file.
   The bundle is never written: an AppImage is mounted read-only, and at another path at
   every start, so where the bundle is says nothing about which game it is.

An absolute path is where it always was: inside the host's write root (`sim.save`), or its
read root (`sim.load`); a host without one refuses it. No root is needed for a relative path.
Refused, each naming `path`: an empty path, `..` anywhere in it, another extension than
`.json`, a folder that is not there to read from, and a link whose target leaves the root.

The command line's own file arguments (`--file`, `--from`, a journal's path) are relative to
the folder it runs in, as every command line's are; they are not saves' `path`.

## Slots

A save a player comes back for is kept by slot (2026-12-06): `sim.save {"slot": "1"}` writes
the checkpoint as `1.json` in the save root and answers `{slot, tick, hash}`, replacing what
the slot held; `sim.load {"slot": "1"}` loads it and answers `{tick, hash}`; `sim.saves {}`
answers `{root, saves}`, the root as above (null where there is none: a page's local storage)
and the slots that hold a save, the latest written first (at most 64), as `{slot, tick,
time_s, hash, saved_at}` (`saved_at`: when it was written, seconds since the epoch, null where
the host has no clock). A slot is a plain name (`1`, `quick`), so a save by relative `path`
with a plain name is a slot from then on, and loads by both: the two doors lead to the same
file. A path may name a subfolder of the root (`runs/quick.json`); such a save is no slot and
loads by its path. An empty slot, a broken save and a name that is no slot's are refused
naming `slot`, and an empty slot names the slots that hold a save; `slot` goes neither with
`path` nor with `save`. A rejected checkpoint leaves the session as it was, as with `save`.

Where a host keeps them is behind `gamecraft_automation::saves::SaveSlots`
(`crates/gamecraft-automation/src/saves.rs`):

| Host | Store |
|---|---|
| The window | The host's save root (`FolderSlots`): the open project's `saves/<world>/`, else the user's data folder, an exported game's under its id, where the command line and an agent find the same files; the page's local storage in the browser (`apps/gamecraft/src/game/quick_save.rs`). The quick save is the slot `quick` of the same store, so the Load list shows it. A window that keeps no files (a test's, a game made headless) keeps them in memory for the session (`MemorySlots`). |
| `gamecraft-cli serve`, the MCP server, an embedder's host | A store handed over with `Host::with_saves`; else the host's save root (`FolderSlots`): with a project open its own `saves/<world>/`, else the user's data folder. |
| A host with neither (a page without a store) | Answers `sim.saves` with no root and none, refuses `slot`, saying so, and takes a checkpoint by value. |

A file of a slot that is no checkpoint is left out of the list; loaded by its slot it is
refused as broken. Menus reach the slots as data (`ui.md`, *Menus as data*): a button whose
`act` is `{"op": "command", "command": "sim.save", "params": {"slot": "1"}}`, and a `saves`
item that lists them, a row a slot and a click `sim.load` with it. The host hands the list to
the session whenever a save or a load may have changed it (`Host::sync_menu_saves`), so a menu
shows what is kept now.

## Format version 1

The top-level object contains `gamecraft_save`, `world`, `tick`, `time_s`, `inputs`,
`hash` and `journal`. The world is the document as it stands at the saved tick. The
journal is the versioned command history through that tick, including the initial
world and what the packs gave the run: the ammunition catalog, the effect presets, the materials, the kinds of
road marking and the state machines, and, since 2026-12-28, what the run's scripts read of the
player's records (below). The simulation derives its random draws from the world
seed and deterministic counters such as the tick, shot and projectile IDs.
Object keys have a stable order.

The file is on the one framework of every file the engine reads (`formats.md`): the key
`gamecraft_save` says its version and is written first; a file without the key is version 1,
and a file of a newer version is refused whole, before anything else of it is read, by the
sentence that names the version found, the newest version this engine reads and the engine
itself (`gamecraft_engine::save::SAVE_FILE_FORMAT`). The journal inside is a journal file,
with its own `gamecraft_journal` version.

Version 1 reconstructs the running state from the journal. This restores such things
as velocities, contact history, projectiles, reloads, behaviour state and timers
through the same simulation path as uninterrupted play. Load checks stored hashes
and compares the reconstructed tick, world, inputs and elapsed time before replacing
the running session. A schema version this engine does not read, or a value that is not a
version, is refused by the framework's sentence. A
truncated journal or one extending beyond the ten-hour tick limit cannot be saved.
Loading takes time proportional to the history and world work. A host must keep its
pack data equivalent throughout the run. A changed ammunition catalog prevents saving, and so do
changed materials and changed state machines. A pack may change between a save and its load: the run plays on with the
rounds, presets, materials, markings and state machines it had, also after a further save, and a new run takes
the pack's present ones. The models are the exception: they are measured again at the load, so a
model with another collision shape or other hit zones can make a save diverge.

A save written before 2026-12-26 holds no state machines and no markings. It is
played with the graphs the packs give now, and when it does not play as recorded with those,
without any, as before; when neither does, the refusal says that the save does not hold the graphs
and that a pack may have changed since.
The catalog of a save is compared with the run's card by card, by what each card says:
a save is a JSON value, where a round's `meta` is not the text the pack wrote
(`decisions.md`, 2026-12-07).

The file excludes derived terrain, meshes, navigation and physics data. The host
provides the original external heightmap samples and measured model assets when the
world needs them. The session's cache of the navigation mesh is not in the file either,
and not started over: the replay is play, so the session keeps the cache the replay
built (its tiles, the edits it counted, when each walk was planned), and a walk is
planned again after a load exactly when the uninterrupted play would plan it again. Editor history and window settings are outside the checkpoint. The journal includes
the host's listening position because it shares the sound arrival queue.

Use `gamecraft-cli replay JOURNAL --from SAVE --check` to verify the entries after
a checkpoint. With external terrain or model assets, give `--file WORLD` (a world
file or project folder) and optionally `--pack DIR`. The saved prefix must match
the journal: its world, its ammunition catalog and its first N entries must be the
journal's own, else the save is refused as no checkpoint of that journal, in a sentence
that says so and names both files. Its entry count identifies
the boundary even if several commands were recorded at the same tick.
`journal.get` reports `started_from` after a load, and the journal retains the prefix
so it can also replay from the beginning.

## A site that is saved mid-job

A save of a running game loses nothing of a site whose job is under way (2026-12-21). The
proof is one site made of data alone (`gamecraft-engine`'s `tests/common/save_site.rs`; the
engine's tests, the automation's and the `save-site` scene of `gamecraft-wasmcheck`, which
hashes alike natively and as wasm, run the same one): a soil layer with a heap and a hollow
and loose sand under everything, an excavator's bucket on a hinge chain with its ring
swinging, a dumper with a load on four tyres in its ruts, rain, and a body spilling its
surplus over a wall. It is saved at a tick in the middle of all of that, by both doors:

- **A checkpoint** (`sim.save`, by value, by slot or by path, and `sim.load`) keeps
  everything, because it is the journal (above): the copy replays it and is the run at that
  tick, with the bodies' velocities, each actuator's way to its target, what the tools keep
  of a spill half done, the ruts with how fast each springs back, and the ground's wetness.
  The copy and the run play on to the same state hash at every tick under the same orders;
  `sim.state`, `tool.inspect`, `soil.inspect`, `query.soil`, `query.ground_height` and
  `query.water_depth` with its ledger read the same at the end; and a save of the copy is the save, byte for byte. A slot's file is
  that checkpoint, so a host that never saw the site loads the slot or the path and plays on
  to the same hashes.
- **A kept document** (`sim.stop` with `keep`; `project.save` or a host that writes the text
  `world.json` answers then writes it) keeps what the ground and the machines *are*: the soil
  layer (the cuts, the fills, the heaps), what each tool carries and its tool's kept state,
  every part's pose, the ruts with their depth, their pressure and how fast each springs
  back, the ground's wetness, the rain and the clock. A run started from it reads the same
  ground at its first tick and goes on losing no sand: the spill finishes, the bucket dumps,
  the loads stay. It is a new run, not the old one. It starts at tick 0, at rest
  (`physics.md`, *Who owns the poses*), with no input, so a host sends the orders again; its
  hash is not the run's; a spill that was under way begins again at the rate of what is
  left; an actuator that was on its way starts from where it stands. Who wants the same tick
  resumes from a checkpoint.

How fast a rut springs back is of the ground the wheel stood on, and until 2026-12-21 the
document did not keep it: a rut pressed on snow or on a ploughed field sprang back at the
engine's mud's rate in the next run (`vehicle-dynamics.md`, *The layer*). It is written now,
per cell, only where it is not the mud's, so every document of before reads as it did.

## Records

The records of the player's runs beside the world (`design/records.md`: a best time, a score)
are not saves: a host keeps the store of them in its own file beside the saves of the world
(`records.json` in the folder of the world, above) and hands it back when the world is opened
again. A load does not change that store, and the ticks after a load read it as it is then.

**What a run read of a record is part of the run** (2026-12-28). A save holds, in its
journal, what its triggers and scripts read of the records that said something new, with the
entry it was made in: the record's name, the value read (`null` when there was none) and where
in the entry a change applies (`after`), and nothing else (a record the run never read is not
in the save, nor anything a record does not hold). A rule that reads the same record every tick
keeps one read, so a save of half an hour's play is 10 KB and not 21 MB. The load replays the
journal as ever and gives the scripts what they read then, not what the store says now: a run
whose script read a record at the start and again in the middle, after the record changed,
loads with the two values it read; and so does one whose record another session changed
between the save and the load. Before, such a run could not be loaded: the replay read no
record at all, and the state hash diverged at the first entry that read one.

A save written before 2026-12-28 holds no reads. It loads as far as it did: its scripts read
no record, or none that was there. When they read one that was there, `sim.load` refuses it
with the sentence of the divergence and, at its end, which record the replay read where the
save holds no read of it.
