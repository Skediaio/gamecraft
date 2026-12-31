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
   A reader that reads a file typed and in one pass keeps that pass: a file it cannot read is
   looked at for its version first, so a newer file is still refused by that sentence, never
   as a list of unknown keys (below, *A typed reader refuses by its version first*).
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
   model file, so nothing is dropped. **A card of a pack is refused the same way by every
   reader** (2026-12-07): a round, a marking kind, a widget of a HUD profile, a pane of the
   inventory screen, an item of a menu, an entity of a layer file, a terrain edit, a state of a
   machine, a licence record: the sentence names the file, the card by its place and by its id
   where it has one (`ammo[2] ("ball"): unknown field ...`), the field and the fields that card
   has. One test holds every reader to it (`gamecraft-project`, `tests/it/cards.rs`).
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
   `gamecraft_project::MANIFEST_FORMAT`, and every other `Format` of the table). A typed
   reader brings an older file up through its value path, so the step runs for it too.
3. Keep what the writer does with an unused feature: written only when used, so a world that
   does not use it keeps its text.
4. Re-pin the state hashes: the version line is in the hashed text (rule 7), so they all
   move, on top of what the step changed; say so in the report.

## The formats as built (2026-12-05)

Every reader of a file the engine opens is on the framework; the table says which key, which
version and which `Format`. An engine of before 2026-12-05 met a newer file of the rows that
then had a check of their own with a sentence of its own, and one of the rows that had no key
as an unknown field.

| Document | File | Version today | An older engine meets a newer file | A newer engine meets an older file | Unknown keys |
|---|---|---|---|---|---|
| World document | `*.gamecraft`; the same inside a journal; a project assembles one in memory | `"gamecraft": 1` (`FORMAT_VERSION`), on `DOCUMENT_FORMAT`; may be absent | Refused before any key is looked at, by the sentence of rule 4 (engines before 2026-11-29: `… is 2; this engine reads version 1 only`; a key they do not know: `unknown field …`) | Read in one pass; no older version exists, so there is no step | Refused, and the error says the key may come from a newer engine |
| Project world | `worlds/<world>/world.json` | `"gamecraft_world": 1` (`WORLD_FORMAT`), on `WORLD_JSON_FORMAT`; may be absent | The same sentence, naming the file | The same; the packs' files are merged field by field after each one's version was read | Refused: the key, what a world.json holds, and the hint |
| Pack manifest | `pack.json` | `"gamecraft_pack": 1` (`PACK_FORMAT`), on `MANIFEST_FORMAT`; may be absent | The same sentence, naming the file | The same | Refused, with the hint |
| Layer file | `worlds/<world>/layers/<layer>.json`, `layers/<layer>/<cx>_<cz>.json` | `"gamecraft_layer": 1` (`LAYER_FORMAT`), on `LAYER_FILE_FORMAT`; may be absent | The same sentence, naming the file (before: `` `gamecraft_layer` must be 1 ``, or `unknown field …`) | Brought up by the format's steps on read (there are none); a well-formed file is read typed, in one pass | Refused: `unknown field …`, as it always was |
| Terrain edits | `worlds/<world>/terrain/edits.json` | `"gamecraft_terrain_edits": 1` (`TERRAIN_EDITS_FORMAT`), on `TERRAIN_EDITS_FILE_FORMAT`; may be absent | The same sentence, naming the file (before: `` `gamecraft_terrain_edits` must be 1 ``) | The same | Refused |
| Bake record | `worlds/<world>/bake.json` | `"gamecraft_bake": 2` (`BAKE_FORMAT`), on `BAKE_RECORD_FORMAT`; may be absent, and is then 1 | An engine of before: `` `gamecraft_bake` is not 1 or 2 `` | One step, 1 to 2, that changes no key (below); a record of the first format is written as one again | Extra keys are ignored: derived data, written again by the next bake |
| Journal | `*.journal.json` | `"gamecraft_journal": 1` (`JOURNAL_FORMAT`), on `JOURNAL_FILE_FORMAT`; may be absent | The same sentence (before: `` gamecraft_journal (the format version) is 2; this engine reads version 1 only ``, or `unknown field …`) | The same; the embedded world is read by `World::from_json` | Refused: `unknown field …` |
| A save | the file `sim.save` writes with `path` or with a `slot`, the window's quick save (the slot `quick`) | `"gamecraft_save": 1` (`SAVE_FORMAT`), on `SAVE_FILE_FORMAT`; may be absent | The same sentence (no engine before 2026-12-05 read a save) | The same; the journal inside is read by `Journal::from_json`, with its own version | Refused: `unknown field …` |
| Controls | a pack's `controls.json`, the user's own file | `"gamecraft_controls": 1` (`FILE_VERSION`), on `FILE_FORMAT`; may be absent | The same sentence (before: `` `gamecraft_controls` must be 1 ``, or `unknown key …`) | The same | Refused, with the nearest key |
| Language file | a pack's `lang/<bcp47>.json` | `"gamecraft_lang": 1` (`LANG_VERSION`), on `LANG_FORMAT`; may be absent | The same sentence, naming the file | The same; every message is checked to read in its language | Refused, naming the field |
| The player's settings | the user's `gamecraft/settings.json` in the config folder | `"gamecraft_settings": 1` (`SETTINGS_VERSION`), on `SETTINGS_FORMAT`; may be absent, and an empty file is every default | The same sentence, with the hint; the defaults are taken | The same | Refused, naming the field, with the hint; the defaults are taken |
| Prefab file | `prefabs/<id>.json`; a removal marker is one too | `"gamecraft_prefab": 1` (`PREFAB_VERSION`), on `PREFAB_FILE_FORMAT`; may be absent | An engine of before: `unknown field gamecraft_prefab` | The same | Refused: the prefab as the world document holds it |
| Licence record | `assets/<path>.license.json` | `"gamecraft_asset_record": 1` (`RECORD_VERSION`), on `RECORD_FORMAT`; may be absent | An engine of before: `unknown field …` | The same | Refused |
| HUD profile | `hud/<id>.json` | `"gamecraft_hud": 1` (`HUD_VERSION`), on `HUD_FORMAT`; may be absent | The same sentence, naming the file | The same | Refused, naming the field |
| Inventory layout | `ui/inventory.json` | `"gamecraft_inventory": 1` (`LAYOUT_VERSION`), on `LAYOUT_FORMAT`; may be absent | The same | The same | Refused, naming the field |
| Map notes | a player's notes of a sheet | `"gamecraft_map_notes": 1`, on `NOTES_FORMAT`; may be absent | The same | The same | Refused, naming the field |
| Ammunition catalog | `ammo.json` | `"gamecraft_ammo": 1` (`AMMO_VERSION`), on `AMMO_FORMAT`; may be absent | An engine of before: `unknown field gamecraft_ammo` | The same; read typed, round by round | Refused: `ammo[i] ("id"): unknown field …`. A round's `meta` is known: an uninterpreted JSON object, kept as its own text and compared as the JSON it says (below) |
| Marking catalog | `markings.json` | `"gamecraft_markings": 1` (`MARKINGS_VERSION`), on `MARKINGS_FORMAT`; may be absent | An engine of before: `unknown field gamecraft_markings` | The same; read typed, kind by kind | Refused: `markings[i] ("id"): unknown field …` (2026-12-07; before, serde's line and column alone said where) |
| Effect presets | `effects.json` | `"gamecraft_effects": 1`, on `EFFECTS_FORMAT`; may be absent | An engine of before: `unknown field gamecraft_effects` | The same; read typed | Refused: `presets[i] ("id"): unknown field …` |
| Material catalog | `materials.json` | `"gamecraft_materials": 1`, on `MATERIALS_FORMAT`; may be absent | An engine of before does not read the file: a surface that names one of its materials is refused | The same; read typed, material by material | Refused: `materials.<name>: unknown field …` |
| Vector map file | the file a sheet's `vector` names in `pack.json` | `"gamecraft_map_vector": 1`, on `VECTOR_FORMAT`; may be absent | An engine of before: `` vector.gamecraft_map_vector is not a known field `` | The same | Refused: `` <field> is not a known field `` |
| Joint map | `<model>.joints.json` | `"gamecraft_joint_map": 1`, on `JOINT_MAP_FORMAT`; may be absent. The key sits beside the entries | An engine of before reads the key as an entry, says so and leaves it out | The same | The file is a map of names: every key but this one is an entry |
| A sheet of the manifest | `maps[i]` of `pack.json` | The manifest's: a sheet has no key of its own | The manifest's refusal | The same | Refused: `` maps[0].<field> is not a known field `` |
| Cooked cache (derived) | `.gamecraft-cache/<file>.cooked` | `GCCOOKED`, `format: 4` (`COOKED_FORMAT`; 2 the `road` component, 3 a scale per axis, 4 pitch and roll), `world_format: 1` | Never an error: the cache is ignored and the text read (`of another format (version 5, this engine reads 4)`; `made for version 2 of the world document's format; this engine reads version 1`) | The same: ignored, read from the text, cooked again | Binary |
| Terrain tile cache (derived) | `terrain/cache/tile_<x>_<z>.bin` | `GCTILE1\n`, a key that hashes `KEY_VERSION` | Stale, built again | The same | Binary |
| Heightmap tiles (source, committed) | `terrain/heightmap/tile_<tx>_<tz>.bin` | `GCHEIGHT1\n` | An error naming `GCHEIGHT1`; the project opens without ground | The same: there is one layout | Binary |
| Project index (derived) | `.gamecraft-index/index.db` | None: Turso; the tables are dropped and made anew at every open | Nothing of it is read: the tables are made anew; a file Turso cannot open is an error naming it (`the index cannot open: …`) | The same | Binary |
| An export | `assets/.gamecraft-export` | None: an empty marker that says the folder beside a world file is the engine's | Nothing to read | Nothing to read | None |
| A bundled game | `game.gamecraft.json`, beside the window's program or beside the page | `"gamecraft_game": 1`, on `GAME_FORMAT`; may be absent | The same sentence, naming the file | There is no older version | Refused |

GameCraft reads no game manifest of its own: a game is a pack, with a `pack.json`.

**A typed reader refuses by its version first** (2026-12-05). A layer file, the journal, a save
and the ammunition catalog are read typed and in one pass, which each needs: a layer file's two readers
refuse with the same sentence, serde's line and column included; a round of a catalog keeps its
`meta` as its own text; a journal holds up to a million entries. So such a reader does not parse
the file as a value first. A file it cannot read is looked at for its version before anything
else: when that is what is wrong with it (newer, or not a version), the framework's sentence is
the error and nothing else of the file is reported; when it is older, it goes through the value
path and the steps; else the reader's own sentence, as it always was. A well-formed file pays
nothing. The probe of a typed reader reads an explicit `null` as a value, which is not a version
(`gamecraft_world::format::present`), never as an absent key.

**A card's `meta` is the same object however it is written** (2026-12-07). The typed reader
keeps a round's `meta` as its own text, spacing and order included, and so does the journal
file; a save is a JSON value, where it comes back compact with its keys sorted. Two cards are
compared by what their `meta` says (`AmmoMeta`), never by that text, so the journal of a save
is the beginning of the run's journal whichever way each read its cards. `meta` is in no hash. A save comes as the value
`sim.load` was given, so its reader checks that value's key first, then reads the rest typed
(`gamecraft_engine::save::Save::read`).

**The bake record** is the one file with a step, and the one whose writer does not always write
the current version. Format 1 held the layers and the terrain edits; format 2 adds the `prefabs`
the bake makes. A record of format 1 cannot say which prefabs the bake made, and no step can put
it in: the step changes no key, and only refuses a record of format 1 that has `prefabs`. The
reader keeps what the format does not say: such a record has no prefabs, and the next bake takes
every prefab its script makes again as the last bake's. Since format 2 must say which prefabs the
bake made, the record is written as one of format 1 again (`BakeRecord::to_text`). The bake
command itself only ever reads such a record and writes a fresh one with the prefabs it made.

**A prefab file's key is the file's.** A prefab is the same, without a key of its own, in the
world document, whose text is hashed: the key is written by a wrapper around the prefab
(`prefab_file` in `gamecraft-project/src/project.rs`) and taken off again when the file is
read, before the removal marker is checked (a marker is `{"id", "removed": true}` and may say
the version first).

**Files the engine never writes for a pack**: the ammunition catalog, a sheet's vector file, a
model's joint map and a pack's language files are brought by a pack (an export copies them as
they are, and writes the project's languages layered beside an exported world file,
`design/locale.md`, *A bundle*). Their readers know the key
all the same, so that the day their layout changes the version moves and a step is written, as
for any other file.

**A bundled game** (2026-12-04). `cargo xtask export` writes one marker, `game.gamecraft.json`,
into every export (`docs/releasing.md`, *Exporting a game*), and the window, started without a
world, looks for it beside its program and up to two folders up (the root of a zip one up, the
root of an AppImage's AppDir two up from its `usr/bin`; the nearest marker wins), and in the browser beside the page, which a web export's head names with `<meta name="gamecraft-game" content="game.gamecraft.json">`: the page asks for the marker only when its head names one, so the window's own page, which bundles no game, asks for nothing. It is written by hand, one key by line:

```json
{
  "gamecraft_game": 1,
  "name": "Skirmish",
  "project": ".",
  "world": "village",
  "engine": "0.1.0"
}
```

A web export's marker, which opens a `file`, also names the fonts of the game's interface
(2026-12-05, `design/ui.md`, *Fonts*), when the project's packs name any sound the manifest of
the world's sounds (2026-12-06, `design/sound.md`, *The samples a pack gives*), and when its
packs give any language the language files beside the world file (2026-12-11,
`design/locale.md`, *A bundle*):

```json
{
  "gamecraft_game": 1,
  "name": "Skyllop",
  "file": "climb.gamecraft",
  "engine": "0.1.0",
  "fonts": {
    "body": "fonts/aileron-regular.ttf",
    "title": "fonts/aileron-bold.ttf"
  },
  "sounds": "pack.json",
  "languages": ["en", "nl-BE"],
  "hud": {"profiles": ["hud/climb.json"], "default": "climb"},
  "menus": ["start", "won"],
  "catalogs": ["ammo.json", "loading/default.json", "pack.json"],
  "measured": "measured.bin"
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
without `project` and without `file` is refused, naming the file. `catalogs` goes with a `file`
only (2026-12-24): the `pack.json` beside the world file and the catalogs the export wrote there
(`design/projects.md`, `project.export`), at most 128 `.json` files, each a plain relative path;
the page fetches them all before the world starts, and one it cannot read is told on the
console. `measured` goes with a `file` only: the file with what was measured of the models named
only in play (`design/projects.md`, *Named only in play*), postcard after the 8 bytes
`GCMODELS` and its version, refused by the page when it is of another version. `fonts` goes with a `file`
only: the paths of the font files the pack names, inside the `assets/` beside the world file,
where the export copied them with their records; the page fetches them and the window draws
its screens in them (the engine's fonts without the key). A path that is not a font file of a
pack (`fonts/<name>.ttf` or `.otf`), a key other than `body` and `title`, or `fonts` beside a
`project` is refused, naming the file. `sounds` goes with a `file` only: the manifest the
export wrote beside the world file (`pack.json`: the `sounds` of every pack of the project,
layered, with their files under `assets/`), which the page reads the world's sounds from as
from a pack (`?sounds=` without the parameter); a native host needs no marker for it, since
`file.open` finds that manifest above the file. A path that is not a plain relative path to
a `.json`, or `sounds` beside a `project`, is refused, naming the file. `languages` goes with
a `file` only: the tags of the language files the export wrote beside the world file
(`lang/<tag>.json`: the project's languages, every pack's texts layered), each a valid tag in
the form its file is named by (`nl-BE`), none twice, at most 128; the page fetches them and
the session speaks them, and a native host needs no marker for them, since `file.open` reads
the folder beside the file. A tag that is not one, or `languages` beside a `project`, is
refused, naming the file. `hud` and `menus` go with a `file` only (`design/hud.md`, *A
bundle*): `hud` is what a `pack.json` writes under that key, the profile files the export wrote
beside the world file (`hud/<id>.json`) and the id of the one a window starts with, read by
the same rules; `menus` lists the ids of the menus it wrote (`menus/<id>.json`), plain names,
none twice, at most 128. The page fetches them and draws the game's own HUD and menus; a
native host needs no marker for them, since `file.open` reads the manifest and the `menus/`
beside the file.
