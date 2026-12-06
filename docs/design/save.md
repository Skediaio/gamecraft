# Saving a running game

`sim.save {}` returns a JSON checkpoint of a playing session at the current command
boundary. `sim.load {"save": ...}` restores it and returns its tick and state hash. A host
can write or read the same JSON with `path`, or keep it **by slot** (below). In the window,
F5 saves and F9 loads the slot `quick` of the current world's saves.

## Slots

A save a player comes back for is kept by slot (2026-12-06): `sim.save {"slot": "1"}` writes
the checkpoint among the game's saves and answers `{slot, tick, hash}`, replacing what the
slot held; `sim.load {"slot": "1"}` loads it and answers `{tick, hash}`; `sim.saves {}` lists
the slots that hold a save, the latest written first (at most 64), as `{slot, tick, time_s,
hash, saved_at}` (`saved_at`: when it was written, seconds since the epoch, null where the
host has no clock). A slot is a plain name (`1`, `quick`). An empty slot, a broken save and a
name that is no slot's are refused naming `slot`, and an empty slot names the slots that hold
a save; `slot` goes neither with `path` nor with `save`. A rejected checkpoint leaves the
session as it was, as with `save`.

Where a host keeps them is behind `gamecraft_automation::saves::SaveSlots`
(`crates/gamecraft-automation/src/saves.rs`):

| Host | Store |
|---|---|
| The window | The user's saves folder of the game, a folder of the world's key (`FolderSlots` under `<config dir>/gamecraft/saves/<world key>/`) on a desktop, the page's local storage in the browser (`apps/gamecraft/src/game/quick_save.rs`). The quick save is the slot `quick` of the same store, so the Load list shows it. A window that keeps no files yet (a test's, an example world) keeps them in memory for the session (`MemorySlots`). |
| `gamecraft-cli serve`, the MCP server, an embedder's host | A store handed over with `Host::with_saves`; else, with a write root, `saves/<slot>.json` under it (`FolderSlots`). |
| A host with neither | Answers `sim.saves` with none, refuses `slot`, saying so, and takes `path`. |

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
the journal. Its entry count identifies
the boundary even if several commands were recorded at the same tick.
`journal.get` reports `started_from` after a load, and the journal retains the prefix
so it can also replay from the beginning.
