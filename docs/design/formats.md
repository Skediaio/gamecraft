# File formats and their versions

Every file GameCraft reads says which format it is and which version of that format, so that
an older engine refuses a newer file with a sentence instead of a crash or a silent loss, and
a newer engine reads an older file and brings it up to date (`decisions.md`, 2026-11-29).

## The rules

1. **One version key per document kind, written first.** An integer that starts at 1:
   `"gamecraft": 1` in a `.gamecraft` document, `"gamecraft_world": 1` in a project's
   `world.json`, `"gamecraft_pack": 1` in a `pack.json`, and one per other text file (the
   table). Binary files carry their version in a header after a magic number.
2. **A file without the key is version 1.** Every file of version 1 without the key is a
   valid file of version 1; this engine always writes the key. An existing file keeps its text
   until the user saves it.
3. **An older file is migrated on read, step by step.** One pure function per step, `vN` to
   `vN+1`, run in order (`gamecraft_world::format::Step`); each has tests. The document in
   memory is then of the current version, and it is saved in that version only when the user
   saves. Nothing is rewritten by a read.
4. **A newer file is refused whole.** The version is read before anything else, so nothing of
   the file is read in part and no key is dropped. The sentence names the version found, the
   newest version this engine reads, and this engine's version, and says what to do:
   `gamecraft (the format version of the world document) is 2; this engine reads version 1
   only (GameCraft 0.1.0), so a newer engine wrote the file: update GameCraft to read it`.
5. **A new optional key does not move the version.** A key with a default, written only when
   it is not the default (`timers`, `view`, a component's `visible`), keeps version 1: a world
   that does not use the feature keeps its text and its state hash. An earlier engine refuses
   the file on the unknown key, and since this change its error adds that the key may come
   from a newer engine. **The version moves when a document of the old layout would be
   misread**: a key renamed, removed or given another meaning, a structure changed. Then the
   writer writes the new version and a step is written for the old one. That price is why the
   version moves rarely: every saved document then carries the new version line, and since the
   state hash is over the text, every pinned hash moves with it (rule 7).
6. **Unknown keys are refused in every text document GameCraft writes** (the table says where
   each lists what it holds), so nothing is lost by a save. A derived file (a cache, the bake
   record) is made again rather than saved, so there an extra key is ignored. Data inside a
   model's glTF `extras` is the exception, by glTF's rule: it is read key by key, a key this
   engine does not know is reported as a warning and ignored, and the engine never writes a
   model file, so nothing is dropped.
7. **The version lives in the file, not in the world.** `World` has no version field: the
   state hash is taken over the text this engine writes, whose version line is a constant of
   the engine. A world read from a file without the key, from a compact file, or from an older
   version brought up by a step is the same world and hashes the same as one read from the
   file this engine writes.

## How a version is moved

When a change to a document cannot be an optional key (rule 5):

1. Write the step `vN -> vN+1` as a pure function of the document (`serde_json::Map`), with a
   test of a document of `vN` and what it must become. Its error says what in the document
   cannot be brought up.
2. Add it to the format's `steps` and raise its `current` version
   (`gamecraft_world::DOCUMENT_FORMAT`, `gamecraft_project::WORLD_JSON_FORMAT`,
   `gamecraft_project::MANIFEST_FORMAT`); the other readers of the table move onto
   `gamecraft_world::format::Format` when they next change.
3. Keep what the writer does with an unused feature: written only when used, so a world that
   does not use it keeps its text.
4. Re-pin the state hashes: the version line is in the hashed text (rule 7), so they all
   move, on top of what the step changed; say so in the report.

## The formats as built (2026-11-29)

| Document | File | Version today | An older engine meets a newer file | A newer engine meets an older file | Unknown keys |
|---|---|---|---|---|---|
| World document | `*.gamecraft`; the same inside a journal; a project assembles one in memory | `"gamecraft": 1` (`FORMAT_VERSION`), on [`DOCUMENT_FORMAT`]; may be absent | Refused before any key is looked at, by the sentence of rule 4 (engines before this one: `… is 2; this engine reads version 1 only`; a key they do not know: `unknown field …`) | Read in one pass; no older version exists, so there is no step | Refused, and the error says the key may come from a newer engine |
| Project world | `worlds/<world>/world.json` | `"gamecraft_world": 1` (`WORLD_FORMAT`), on `WORLD_JSON_FORMAT`; may be absent | The same sentence, naming the file | The same; the packs' files are merged field by field after each one's version was read | Refused: the key, what a world.json holds, and the hint |
| Pack manifest | `pack.json` | `"gamecraft_pack": 1` (`PACK_FORMAT`), on `MANIFEST_FORMAT`; may be absent | The same sentence, naming the file | The same | Refused, with the hint |
| Layer file | `worlds/<world>/layers/<layer>.json`, `layers/<layer>/<cx>_<cz>.json` | `"gamecraft_layer": 1` (`LAYER_FORMAT`), required; own check | `unknown field …` or `` `gamecraft_layer` must be 1, the layer format this engine reads `` | Own check, same outcome: refused | Refused |
| Prefab file | `prefabs/<id>.json` | None: a bare prefab, or `{"id", "removed": true}` | `unknown field …` | Nothing to bring up | Refused. Open: a version key, written only from then on, the day the prefab layout changes in a way rule 5 cannot express |
| Terrain edits | `worlds/<world>/terrain/edits.json` | `"gamecraft_terrain_edits": 1` (`TERRAIN_EDITS_FORMAT`), required; own check | `` `gamecraft_terrain_edits` must be 1 … `` | Own check | Refused |
| Bake record | `worlds/<world>/bake.json` | `"gamecraft_bake": 1` (`BAKE_FORMAT`), required; own check | `` `gamecraft_bake` is not 1 `` | Own check; derived: a bake makes it again | Extra keys are ignored: derived data, written again by the next bake |
| Journal | `*.journal.json` | `"gamecraft_journal": 1` (`JOURNAL_FORMAT`), required; own check | `` gamecraft_journal (the format version) is 2; this engine reads version 1 only `` | Own check; the embedded world is read by `World::from_json` | Refused |
| Controls | a pack's `controls.json`, the user's own file | `"gamecraft_controls": 1` (`FILE_VERSION`), required; own check | `` `gamecraft_controls` must be 1 … `` | Own check | Refused, with the nearest key |
| Language file | a pack's `lang/<bcp47>.json` | `"gamecraft_lang": 1` (`LANG_VERSION`), required; own check | `` gamecraft_lang (the format version of a language file) is 2; this engine reads version 1 only `` | Own check | Refused, naming the field |
| The player's settings | the user's `gamecraft/settings.json` in the config folder | `"gamecraft_settings": 1` (`SETTINGS_VERSION`), required; own check | `` gamecraft_settings (the format version of a settings file) is 2; this engine reads version 1 only ``; the defaults are taken | Own check | Refused, naming the field; the defaults are taken |
| Asset record | `assets/<path>.license.json` | None | `unknown field …` | Nothing to bring up | Refused |
| Cooked cache (derived) | `.gamecraft-cache/<file>.cooked` | `GCCOOKED`, `format: 4` (`COOKED_FORMAT`; 2 the `road` component, 3 a scale per axis, 4 pitch and roll), `world_format: 1` | Never an error: the cache is ignored and the text read (`of another format (version 5, this engine reads 4)`; `made for version 2 of the world document's format; this engine reads version 1`) | The same: ignored, read from the text, cooked again | Binary |
| Terrain tile cache (derived) | `terrain/cache/tile_<x>_<z>.bin` | `GCTILE1\n`, a key that hashes `KEY_VERSION` | Stale, built again | The same | Binary |
| Heightmap tiles (source, committed) | `terrain/heightmap/tile_<tx>_<tz>.bin` | `GCHEIGHT1\n` | An error naming `GCHEIGHT1`; the project opens without ground | The same: there is one layout | Binary |
| Project index (derived) | `.gamecraft-index/index.db` | None: Turso; the tables are dropped and made anew at every open | Nothing of it is read: the tables are made anew; a file Turso cannot open is an error naming it (`the index cannot open: …`) | The same | Binary |
| An export | `assets/.gamecraft-export` | None: an empty marker that says the folder beside a world file is the engine's | Nothing to read | Nothing to read | None |
| A bundled game | `game.gamecraft.json`, beside the window's program or beside the page | `"gamecraft_game": 1`, required; own check | Refused: `` `gamecraft_game` is 2; this engine reads version 1 only `` | There is no older version | Refused |

GameCraft reads no game manifest of its own: a game is a pack, with a `pack.json`.

**A bundled game** (2026-12-04). `cargo xtask export` writes one marker, `game.gamecraft.json`,
into every export (`docs/releasing.md`, *Exporting a game*), and the window, started without a
world, looks for it beside its program and one folder up (an AppImage's `usr/bin`, the root of
a zip), and in the browser beside the page. It is written by hand, one key by line:

```json
{
  "gamecraft_game": 1,
  "name": "Skirmish",
  "project": ".",
  "world": "village",
  "engine": "0.1.0"
}
```

`name` is shown in the title; `project` is the game's project folder relative to the marker's
own, which `project.open` reads with world `world` (natively the packs are mirrored, each
where it was relative to the others: an AppImage keeps them under `game/` and its marker at
the root, above `usr/bin`, so its `project` is `game`, or `game/<mod>` for a mod; a Windows
zip keeps everything in `game/`, `gamecraft.exe` beside the marker, so its `project` is `.`,
or the mod's folder); or `file` is a world file relative to the marker (a web export:
`<world>.gamecraft` with its `assets/` and its ground beside it, which the page opens as
`?world=`). `engine` is the version that exported it; it is information, not a check. A marker
without `project` and without `file` is refused, naming the file.
