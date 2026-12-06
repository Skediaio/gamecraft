# Saving a running game

`sim.save {}` returns a JSON checkpoint of a playing session at the current command
boundary. `sim.load {"save": ...}` restores it and returns its tick and state hash. A native
host can write or read the same JSON with `path`; `sim.saves` lists the files. In the window,
F5 saves and F9 loads the current world's quick save, which is a file in that root
(`quick-save.json`; in the browser the page's local storage).

## The save root

Every relative `path` of `sim.save`, `sim.load` and `sim.saves` lies in one folder, the same
for every host that asks (the command line, MCP, a script over the window's socket, the
window's own F5): before 2026-12-06 a relative path was inside the automation's write root,
which the window does not have, and the window's quick save lay in its configuration folder
(`decisions.md`, *One root for a save*). The rule, in order:

1. A project that is open: its own folder, `saves/<world>/`. The engine makes the folders
   when something is written there, and writes a `.gitignore` into `saves/` that ignores
   everything below it: saves of play are the player's, never a pack's files.
2. Otherwise a world file or a document without a source: a folder of the user's data,
   `gamecraft/saves/worlds/<key>/`, where `<key>` is 16 hex digits of FNV-1a over the file's
   path, or over the document's name and seed. The data folder is `XDG_DATA_HOME` when it
   names an absolute path, else `$HOME/.local/share` (Windows: `%LOCALAPPDATA%`); a host may
   name another (`Host::set_data_dir`, as tests do).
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
