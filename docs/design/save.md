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
world and ammunition catalog. The simulation derives its random draws from the world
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
pack data equivalent throughout the run. A changed ammunition catalog prevents saving.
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

## Records

The records of the player's runs beside the world (`design/records.md`: a best time, a score)
are not saves and not in a save: a host keeps them in their own file beside the saves of the
world (`records.json` in the folder of the world, below) and hands them back when the world is
opened again. A save loaded again starts with the records the player has now.
