# Projects, packs and layers

How a game lives on disk once it is bigger than one test valley, and how mods change it.
Status: designed 2026-11-19 for M3 (`roadmap.md`); decisions in `decisions.md` (*Engine, packs,
games*; *One JSON file is M0's format*; *Text files are the source*).

## Method

### A pack is a directory

```text
skirmish/                      a pack (a game is a pack too)
  pack.json                    the manifest
  ammo.json                    optional ammunition catalog and named loadouts
  markings.json                optional kinds of road marking
  effects.json                 optional named effect presets
  materials.json               optional materials of its models
  worlds/
    village/
      world.json               terrain recipe, environment, view, sound settings, scenario (vars, objectives, triggers, timers), materials, sides
      layers/
        terrain-features.json  one layer: a list of entities
        village.json
        enemies.json
      terrain/                 sculpted and painted terrain, binary tiles (later in M3)
  prefabs/
    soldier.json               one prefab per file
    house.json
  assets/                      models, textures, sounds, each with a .license.json beside it
    fonts/                     the fonts of its interface (fonts/<id>.ttf or .otf), when it names any
  scripts/                     (M5)
```

`pack.json`:

```json
{"gamecraft_pack": 1, "id": "skirmish", "name": "Skirmish", "version": "0.1.0",
 "depends": [{"id": "nature", "version": ">=0.1"}],
 "worlds": ["village"], "license": "MIT", "authors": ["..."]}
```

A **game** is a pack with `worlds`. A **mod** is a pack that depends on the game and changes it.

### Ammunition

An optional `ammo.json` holds `{"ammo": [...], "loadouts": {...}}`. Each ammunition entry
has an `id`, `name` (1–64 characters), `calibre` (1–32 characters), projectile data and
optional `meta` (an uninterpreted JSON object of at most 4096 bytes). The catalog holds at
most 256 unique ids. An optional `case` gives `asset`, a pack-relative GLB path, and optionally
`node`, a 1–64 character node name in that GLB. A named loadout contains either `loadout` or `pattern`, a list of
`{"ammo": "ball", "n": 4}` runs referencing this pack's catalog. Prefab launchers, including
those on children, also refer to their own pack's catalog; missing ids prevent the pack loading.

`fires` says what a round does when fired (2026-12-02, `ballistics.md`, *The round in the
shot*): `"projectile"`, the default and not written when it is the default, needs the card
(`muzzle_velocity_mps`, `mass_kg`, `ballistic_coefficient`, each above 0); `"blank"` is the
report of a shot without a projectile and `"none"` an inert round the action cycles out, and
both may leave the card out. Every optional field takes `null` as absent. The simulation flies
the round the launcher's magazine names from the catalog the host hands the world: opening a
project merges the catalogs of its packs in load order, a round of a later pack standing in
for one of an earlier pack with the same id.

`reference_barrel_m` and `velocity_per_barrel_m` say of a card at which barrel its
`muzzle_velocity_mps` holds and how much the speed changes per metre of barrel from there,
signed (2026-12-07, `ballistics.md`, *The barrel*): each written only when set, and a change
without its reference is a card that does not validate, so it is dropped. A pack's launcher
says its own `barrel_m`.

### Road markings

An optional `markings.json` holds `{"markings": [...]}`: kinds of road marking, each with an
`id` (1–64 ASCII letters, digits, `-` and `_`), and what the paint looks like and where it runs
by default (`pattern` `{dash_m, gap_m}` for a dashed line, `width_m`, `color` in linear RGB,
`image` a path inside `assets/` shown tinted by the colour, `length_m` how long the image is
along an unbroken line, `wear` `{strength, scale_m}`, `offset_m` and `offset_from`
(`"centre"`, `"left"` or `"right"`), `stop_m` how far before a road lying on top it stops).
The engine's own kinds are `centre`, `centre-dashed`, `lane-dashed`, `edge-left` and
`edge-right`; a pack's kind of the same id replaces one, another adds one. At most 256 kinds. A
road's `markings` name kinds by id (`road.add`, `road.set`); `marking.list` shows the kinds
there are. The paint is derived on the road and never stored
(`decisions.md`, *Road markings are data of the road, the paint is derived*, 2026-12-06).
Opening a project merges the packs' catalogs in load order, a later pack's kind standing in for
an earlier one's with the same id.

### Effect presets

An optional `effects.json` holds `{"gamecraft_effects": 1, "presets": [...]}`: named presets
of particle effects (2026-12-07, `design/effects.md`, *A pack's presets*). An entry has an
`id` (1–64 ASCII letters, digits, `-` and `_`; not `none`), its `preset` (the one it builds
on: one of the engine's `smoke`, `dust`, `sparks` and `splash`, or one that is already there)
and any field of an emitter over it; `{"id": "...", "removed": true}` takes a preset of an
earlier pack away. The engine's four are never removed. At most 128 entries. Opening a
project merges the presets of its packs in load order and hands them to the session; a
component's, a material's or a command's `preset` may name any of them (`effect.presets`
lists them with their origin).

### Materials

An optional `materials.json` holds `{"gamecraft_materials": 1, "materials": {name: {...}}}`: what
the pack's models are made of (2026-12-31, `design/ballistics.md`, *Materials of a pack*), each
with the fields of a world's own `materials`, at most 256. A later pack's stands in for an earlier
one's of the same name, and the world's own entry over both.

### A large world is stored in cells

A layer may be split into a regular grid of cells, one file per cell, so no file holds the whole
world, an edit touches the files of the places it changed, and a streamer can later load the
cells near a player (`gamecraft-project/src/cells.rs`):

```text
worlds/city/
  world.json                 {"gamecraft_world": 1, "cell_size_m": 512.0, ...}
  layers/
    town/                    the layer `town`, split into cells
      -6_-3.json             cell (cx, cz) = (-6, -3): a layer file, one entity per line
      -6_-2.json
    markers.json             a layer that is still one file
```

- `cell_size_m` in `world.json` (16 to 16384 m; `DEFAULT_CELL_SIZE_M` is 512) turns cells on for
  the root pack's layers; without it each layer is one file. Cell `(cx, cz)` covers
  `cx * size <= x < (cx + 1) * size`, and the same for z. A cell file is an ordinary layer file;
  its name is written plainly (`3_-2.json`, never `+3_02.json`). A layer is one file or a folder
  of cells, never both.
- **An entity goes to the cell of its root**, the entity at the top of its chain of parents, so a
  prefab instance's children are in their instance's file. A removal marker goes where the
  removed entity stood.
- **Loading reads every cell** and joins them in cell order (x, then z), each cell's lines in
  their order: the authoritative simulation needs the whole world. A large world is opened in
  two steps though (`project.open` with `near`, 2026-12-11; `design/streaming.md`, *Opening
  from the cells' files*): the cells round the view are read first, nearest first, and loaded
  with `Project::load_cells`, so that a picture is drawn without the rest; before any other
  command the rest is read and the project is opened whole, with the same world and ids as a
  whole open, and it saves. `Project::load_cells` with `cells` only (`project.open` with
  `cells`) loads those cells and never the rest, for a host that looks at an area; such a
  project refuses to save. `Project::opening` says which world opens and the side of its cells
  from the `pack.json` and `world.json` files alone, and `cells_round` lists the cells within
  a radius of a place in the order they are read. `cells_in_area` (`project.cells`) lists the
  cells an area touches.
- **A world in cells records where it starts**: a save writes `start: [x, z]` in the root
  pack's `world.json`, the place of the world's start view (the player's character, else the
  camera the world names; `design/streaming.md`, *A window opens at the world's start*), so
  that a host reads the cells round it first without reading a cell to find it
  (`project.open` with `at_start`). It is a key of the project, in no document and no hash.
- **Saving** splits each layer by cell, writes the cells whose text changed and removes the files
  of cells that became empty; `project.save {cell_size_m}` switches between one file per layer
  and cells (0 for one file), removing the files of the old layout. The same world saves to the
  same bytes, and reopening a saved project gives the same world, ids included.
- The cap on a file of a pack applies to each cell file; at 512 m a cell of a dense city holds a
  few thousand entities, well under it.

Known limits: the runtime ids of a project come from the order of its lines, so an entity that
moves to another cell gets another id at the next open (as a new entity in an earlier layer does
today), and layer files still write every child of a prefab instance in full (the `.gamecraft`
file derives them; `docs/decisions.md`).

### Layering

Packs are loaded in dependency order; a later pack overrides an earlier one by **id**:

- a prefab file with the same id replaces the prefab (a mod rebalances the soldier);
- a layer file with the same path in the same world replaces that layer, and a new layer path
  adds one (a mod adds a layer `more-enemies.json`);
- an entity in a later layer with an `id` that already exists replaces that entity, and
  `{"id": "...", "removed": true}` removes it;
- `world.json` fields are merged field by field (a mod changes only the weather);
- the `sounds` of the packs are layered the same way (2026-12-06, `design/sound.md`, *The
  samples a pack gives*): an event, an ambience layer, a blast and a crack calibre by id,
  the step and the impact by being named; every sound file is resolved through the asset
  catalog like a model, from the pack that has it last in load order, and a file no pack of
  the chain has refuses the open, naming the file and the packs searched. So a scenario pack
  that depends on a map pack plays the map's ambience without copying a file;
- the effect presets of `effects.json` are layered by id (2026-12-07): a later pack's entry
  builds on the preset of an earlier one and replaces it, also one of the engine's; a
  removal takes an earlier pack's away, never an engine's.

Entities in pack files carry **string ids** that are unique within their pack (`"village/house-3"`);
the engine maps them to its numeric runtime ids when the world loads, and keeps the mapping so
saving writes every entity back to the layer file it came from. New entities go to the layer the
command names (`entity.add {layer}`), or to the world's default layer.

### Loading and saving

- `project.open {path}` loads a pack and its dependencies from a search path (the project's own
  `packs/` directory, then the engine's built-in packs), resolves the layering into one `World`,
  and remembers where each entity, prefab and world field came from. Its answer times each phase
  in `timings_ms` (2026-11-26): `packs` (the files read), `cells` (the cells resolved into one
  world), `assets` (the models read and measured), `heightmap` (the sample tiles),
  `terrain` (the tile cache read or built), `document`, `index` and `total`; a phase a project
  does not have is null. `far_levels: {cache, writable, files}` names the folder of the cooked
  far levels, whether this host keeps them and how many files it holds (2026-11-29). The window
  prints the same phases in one line when it opens a project, then the parts of its first frame.
- How a project is read (2026-11-29): each layer file is read once. A first pass finds the
  lines by skipping their JSON text; every line that is a plain entity with an id a file may
  have is read straight into its typed form, and no JSON value is made of an entity. Any other
  file (one with a removal, or with a wrong line, a number no parser reads or a nesting too
  deep) is read again as values, so every refusal keeps the sentence it always had, with its
  line and column. The layered world is assembled typed: the merged `world.json` fields are
  read once from their small JSON and the entities are moved into a `gamecraft_world::Document`
  (`World::from_document`, the checks and errors of `World::from_json`). The tests read the
  same files both ways, typed and through values, and require the same world, the same
  document text and the same refusals; a project opened by the host must keep the state hash
  it had through the value-based reader.
- What an open keeps (2026-11-29): the root pack's files as they are on disk, line by line and
  cell by cell, for a save to compare with. A line stays as its file holds it unless the world
  says more than the line does: an entity whose line has no `components` (the world gives it
  `[]`), an instance whose overrides are its prefab's own components or are not in the order of
  those components. Only such a line is kept as the world holds the entity; an entity the
  world no longer has (a replaced layer, a removal) stays as it was. The tests count the lines
  made anew (none for a project the engine wrote) and compare what is kept with a reading that
  made every line anew. The layering's index of string ids is built once and shared by the
  parents and the root pack's files; an id has one line in a pack, whether that line is an
  entity or a removal.
- `project.save` writes only what changed, each change to the file it belongs to, in the
  owning pack; changes to things that came from a dependency go into the project's own pack as
  overrides (so editing a game you depend on produces a mod, never edits the game).
- **Named only in play** (2026-12-24). An export with its assets also carries the files that a
  prefab, an item's icon, a menu, the parameters of a trigger's command or a text in a script
  names, although no entity shows them at the start. A script can also make a name up
  (``models/rocks/${n}.glb``), which no export can know: `project.export` says so in its
  `warnings`, naming the script. The pack then lists what it may be in its `pack.json`, files or
  whole folders (at most 256, a folder ends in `/`), and the warning goes:

  ```json
  "named_in_play": ["assets/models/rocks/", "assets/models/wreck.glb"]
  ```

  A name in the list that no pack has is a warning as well. What was measured of the models
  that only play names (bounds, collision parts and meshes, sockets, holds, nodes, clips) goes
  beside the world file as `measured.bin` (the answer's `measured`; binary, every number to the
  bit). A page fetches such a model's file when the game names it, and collides with it from
  the first tick it is there, as a native host does: they play in one session on one hash. The
  models the world and its prefabs name are not in it: the page measures those before it
  starts. A model that only a made-up name leads to, and that no pack lists, has no collision
  on a page.
- Files are pretty-printed with a stable order, one entity per line in layer files, so diffs show
  exactly what changed.
- `project.export {path}` writes the resolved world as one `.gamecraft` file (M0's format), which
  stays the format for tests, examples and exchange. The file refers to its models by their paths
  inside a pack's `assets/` folder, and the answer says what it needs: `pack` (the pack that has
  them), `needs` (the files) and `missing` (the models no pack has). It draws its models when it
  lies inside that pack or is opened with `--pack DIR` (`file.open` `pack`): a world file finds
  its pack as most engines find the project a scene belongs to (*As built*, *Assets*). With
  `with_assets: true` the files of `needs` are also copied into `assets/` beside the exported
  file, at the same paths and with their licence records, and a `.gamecraft-export` marker says
  the folder is an export's: opened there, the file finds them last of all (after the pack given,
  the host's and the one above), as the pack `export`, through the same licence gate. The
  document is the same file with or without the flag. With the flag the tiles of the world's
  heightmap go beside the file too, into `terrain/heightmap/` (the paths a project has under
  `worlds/<world>/`; the bytes are the samples the document holds, which are the ones it
  names), and the answer's `heightmap` is `{dir, files, written}`. The sounds of every pack
  go beside the file too (2026-12-06): the sound files the layered `sounds` name and the
  files of the world's music tracks, with their records, each from the pack that has it; a
  file of a track no pack has is in `missing` with its track. When the packs name any sound
  the layered sounds are written as `pack.json` beside the world file (the pack `export`,
  without worlds), which `file.open` finds above the file before the marker's pack: the
  exported file plays its sounds again, and the page of a web export reads its bank from
  it. The answer's `sounds` is `{manifest, files, packs}` (`manifest` the path written, null
  without the flag) or null when no pack names a sound; `assets.files` does not list the
  manifest, which is no asset. The languages of every pack go beside the file too (2026-12-11,
  `design/locale.md`, *A bundle*): one `lang/<tag>.json` a language with the packs' texts
  layered, which `file.open` reads through the folder that stands for a pack, so the exported
  file speaks them; the answer's `languages` is `{dir, files, written}` or null when the packs
  give no language. The HUD profiles and the menus of every pack go beside the file as well
  (2026-12-16, `design/hud.md`, *A bundle*): `hud/<id>.json` and `menus/<id>.json`, layered by
  id, and the manifest beside the file names the profiles and the default, so it is written
  when the packs give a profile even if they name no sound; the answer's `interface` is
  `{manifest, profiles, default, menus, written}` or null when the packs give neither.
  What else the packs give goes beside the file as well (2026-12-24), layered, each at the path
  a pack has it: the map sheets (in the manifest, a vector sheet's file at its path),
  `ammo.json`, `markings.json`, `effects.json`, `materials.json`, `controls.json`, `ui/inventory.json`,
  `graphs/<id>.json` and `loading/<id>.json`, with the images they name in `assets/`; the
  answer's `catalogs` is `{manifest, files, written}` or null when the packs give none of them.
  So the file beside its manifest is the project's packs as the one pack `export`, and
  `file.open` reads it with the reader of any pack. Models and other files that nothing in the
  world names yet, but that the game names while it is played, are written too: *Named only in
  play*, below. An export is the same bytes every time. Opened as a world file
  (`file.open`: the window, `run`, `render`, `play`) and by the window's page in the browser,
  the file takes its ground from them through the reader of a project (`read_tiles`), so an
  exported world has the same ground everywhere. A heightmap whose
  samples the document does not hold (a project opened with a bad tile) makes the export with
  the flag refuse, saying why: the file would have no ground. An export writes
  over files only in its own folder (with `overwrite`); a different file in any other folder
  is an error and nothing is written.

### The index

When a project opens, the engine builds a Turso database beside it (`.gamecraft-index/`, ignored
by git) with one row per entity, prefab and asset: id, name, tags, components, layer, pack,
position. `project.query {sql}` runs a read-only SQL query against it, so an agent asks "every
enemy within 100 m of the village" in one line. It is kept from one open to the next while it is
current: the rows are made for a key of the project (the content of every file the host read,
the world and the cells, the layout of the index and the engine's version), the next open of the
same files reuses them, and other files bring only what differs up to date. Deleting it loses
nothing: it is made anew.

## As built

Built 2026-11-19 (M3): `gamecraft-project` (L2, pure: maps of path to text in, a `World` and its
provenance out, and back), `gamecraft-index` (L4, native only, Turso), the host commands
`project.new`, `project.open`, `project.save`, `project.export`, `project.info`,
`pack.add_dependency` and `project.query` in `gamecraft-automation`, `gamecraft-cli project
new|open|info|export|query` (and `run`, `play`, `info`, `render` take a project folder), and
`examples/skirmish/project` with the mod `examples/skirmish-night-mod`.

What the files are, where it differs from the method above or adds to it:

- **A layer file with the same path merges by id; `"replace": true` replaces the layer.** The
  method says the same path replaces the layer. Then a save could not write an override of a
  game entity into the mod's layer of the same name without dropping the rest of the game's
  layer, and the override would have to move to another layer. So a layer file of a later pack
  adds, replaces (by `id`) and removes (`{"id", "removed": true}`) entities of the layer of the
  same name, and `{"gamecraft_layer": 1, "replace": true, "entities": [...]}` first drops what
  earlier packs put in that layer. An entity's layer is the file it was last defined in.
- **Layer files** are `{"gamecraft_layer": 1, "entities": [...]}`, one compact entity per line:
  `{"id", "name", "position", "rotation_y_deg", "pitch_deg"?, "roll_deg"? (as in a world file: only when not 0), "scale" (one number, or `[x, y, z]`), "prefab"?, "parent"?, "components" |
  "overrides"}`, the `.gamecraft` entity with a string `id` (1 to 200 ASCII letters, digits,
  `-_./:`, no `..`) and the parent by string id. A prefab's children are lines of their own (a
  layer file does not spawn children). Ids are unique within a pack for each world (checked
  across its layers). A new entity gets an id from its name when saved (`Oak 3` -> `oak-3`,
  `-2`, `-3`, ... when taken).
- **`world.json`** is `{"gamecraft_world": 1, ...}` with the world's fields (`name`, `seed`,
  `terrain`, `environment`, `view`, `sound`, `vars`, `objectives`, `triggers`, `timers`, `materials`,
  and `scripts`, `audio_environment`, `audio`, `physics`, `soils`, `soil` and `runoff` where the
  world has them (the soils table by name, merged like the materials; the moved ground's list of
  samples, replaced by a layer's list: `design/soil.md`; the water layer's numbers and the water
  standing on the ground where nobody plays, only where the layer says something:
  `design/run-water.md`, since 2026-12-31); the name
  defaults to the folder; the materials are written only where the world has some, so a pack's
  file adds to a pack below's table by name: `design/ballistics.md`, *Materials*; `sides` too,
  only where the world sets a relation or another default than `enemy`: how two sides stand to
  each other (`design/ai.md`, *Sides*), merged pair by pair)
  and two of the project: `default_layer` (default `main`) and `layers`, the order the layers
  load in (those not listed follow by name). Packs merge it as a JSON merge patch (RFC 7386);
  a save writes the root pack's `world.json` as the patch from what the dependencies give to the
  current world, so a mod's file holds only what it changes. Its version key is read first; a
  file without it is version 1, as in every document (`design/formats.md`).
- **The view** (2026-11-27; `decisions.md`, *How a world is seen when it is played is a rule of
  the document*): `"view": {"start": "first_person" | "third_person", "third_person": bool,
  "crosshair": bool, "fov_y_deg": number}` in `world.json` or a `.gamecraft` file, each key
  written only where it is not the default (the third person, allowed, a crosshair, 70 degrees),
  so a world that says nothing about it keeps its files and its hash. It is checked when the file is read, so a wrong key, a wrong
  value or a world that forbids the third person yet starts in it is refused naming the file; a
  mod changes one key of it as any other field of `world.json` (merged key by key), and a save
  writes the root pack's keys back, with `null` for those of a pack below that it undoes.
  `view.set` changes it by command and `world.inspect` shows it.
- **Prefab files** are named after the prefab's id (`prefabs/<id>.json`, the id ASCII letters,
  digits, `-_.`); `{"id", "removed": true}` removes the prefab of an earlier pack.
- **`pack.json`** takes `{"gamecraft_pack": 1, "id", "name", "version", "depends": [{"id",
  "version"?, "path"?}], "worlds", "license"?, "authors"?, "sounds"?, "icon"?,
  "fonts"?, "named_in_play"?, "settings"?}` (`settings`: what the player's settings are in this
  game until the player chooses, `locale.md`, *A game's own defaults*, 2026-12-26; `named_in_play`: the files a script names in a way no export can
  read, *Named only in play* above, 2026-12-24; `sounds`: the samples a
  pack gives: one sample per blast band, crack miss distance, step and impact, its sound
  events as layers and its ambience layers, `design/sound.md`, *The samples a pack gives*,
  *Layers* and *Ambience*, 2026-11-30;
  written only when there are any; `icon`: a PNG inside `assets/`, an asset with its licence
  record like any other, which `cargo xtask export` gives the game's AppImage and desktop
  entry, 2026-12-04; `fonts`: `{"body": "<id>", "title"?: "<id>"}`, the font files under
  `assets/fonts/` its screens are written in, assets with their records like any other,
  checked whole at the open, `design/ui.md`, *Fonts*, 2026-12-05) (the version key may be left out:
  it is version 1, `design/formats.md`). The search path: a dependency's
  `path` relative to the pack that names it, else `packs/<id>` in the project. There are no
  built-in packs yet. Versions are not checked (*Open*).
- **Runtime ids** follow the load order: packs in dependency order, layers in `layers` order,
  entities in file order; an entity replaced by a later pack keeps its place. The Skirmish's
  `layers` keep the order of `world.gamecraft`, so its project resolves to the same world with
  the same ids (a test compares them).
- **Provenance** (`Project::provenance`): every entity's string id, pack and layer, every
  prefab's pack, and the pack that set each top-level `world.json` field last. `project.save`
  plans the files from it (`Project::plan_save`): an entity of the root pack is rewritten in its
  line, in place; an entity of a dependency that changed (or moved layer) becomes an override
  line in the root pack's layer of its name, one that was removed a removal line; a changed
  prefab is written whole; a removed one is deleted, or removed by a marker when a dependency
  brings it. What is compared is the file form against what the files hold, so a hand-written
  file in another layout is not rewritten by a save that changes nothing in it. Output is
  stable and pretty; the committed Skirmish files are byte for byte what a save writes (a
  test).
- **Hostile files.** Truncated JSON, an id used twice in a pack, a path with `..` (and a layer,
  world or prefab file whose name is not a plain name), a `default_layer` that is not one, a
  parent that does not exist, a missing pack and a cycle (both named with their chain, `mod ->
  game -> nature`) are errors that name the file; a file or folder of a pack that is a link
  out of the pack, and a dependency outside the read root, are refused by the host. Every
  truncation of every file of a project is an error, never a panic (a test).
- **The entity's `layer`** (`Entity::layer`, `EntityDraft::layer`, `Spawn::layer`): a plain name
  of 1 to 64 ASCII letters, digits, `-` and `_` (it becomes a file name), `None` for the world's
default layer. `entity.add`, `entity.set` (with the entity's children), `prefab.spawn`,
  `road.add`, `water.add` and `entity.scatter` (every copy) take it, `entity.get` and
  `world.inspect` show it, and the `.gamecraft` format keeps it. A loaded   entity carries the
  name of its layer file, except in the project's default layer: an entity   of that file is on
  the default layer and has no layer, whatever the file is called (`main`,   or the
  `default_layer` a project or a mod names), exactly as an entity a command adds without   one,
  and a save puts it back in that file. So `entity.get` answers `layer: null` on the   default
  layer in a project too (2026-11-27; it answered the file's name, and a script baked   without
  naming a layer hashed otherwise once opened than run directly). A command that names   the
  default layer itself (`layer: "main"`) is saved to the same file and loads as no layer.
- **The index** has the tables `entities(id, key, name, layer, pack, prefab, parent, x, y, z,
  rotation_y_deg, pitch_deg, roll_deg, scale, tags, components)` (`scale`: the largest of an entity's scales along its
  axes), `entity_tags(entity_id, tag)`,
  `entity_components(entity_id, type, data)` and `prefabs(id, name, pack, components,
  instances)` (assets later), a `print` column on `entities` (a 64-bit FNV-1a of everything
  the entity's rows hold, of no use to a query: it says whether the row changed) and a table
  `meta(key, value)`: the key the rows were made for and the layout they have. It is brought
  up to date when a project
  opens, after `project.save`, and before a `project.query` when the world shown changed since
  (the world's view revision), rather than after every command: a full rebuild of 10 000
  entities takes about 600 ms on the build server (a tag query over them about 3 ms), too long
  for every `entity.set` of a batch, and the answer is the same. **Kept while it is current**
  (2026-11-29; `docs/decisions.md`): the host hashes every file it read for the project, with
  the root pack, the world and the cells it was loaded with, into one 64-bit number
  (`index_content`, FNV-1a; the files' times and sizes play no part), and the index adds its
  layout (`gamecraft_index::FORMAT`) and the engine's version: that text is the key. An open
  finds the rows current for its key (`index.reused: true`, nothing written; on the generated
  town of 300 301 entities the index phase of the open went from 7.2 s to 0.1 s and the whole
  open from 13.3 s to 5.8 s); otherwise the rows are brought up to date by comparing each
  entity's print with the one kept: only the rows that differ are written (`index.written`,
  `index.removed`; an entity renamed in one cell is one row, 1.4 s; 2 104 rows renamed in
  thirty cells, 2.4 s; the floor is the comparison itself, about 1 s on 300 000 entities), and the tables
  are made anew (`index.anew`) when the layout is another, nothing can be compared, or more
  than a share of the world differs (2 000 entities, or one in 16 of the index): a row written
  among others costs far more than one written in order, and the rows that differ are removed
  together (through the `stale` table) since `entity_id` has no index. So a save that adds an
  entity before others shifts the runtime ids of all behind it, and the next open makes the
  tables anew; a rename, a move or a few hundred edits are the quick way.
  Rows made from a world a session changed, or while it plays, are for no files (their key is
  empty): the next open brings them up to date with the files. A rebuild is one `BEGIN
  IMMEDIATE` transaction, and Turso locks the file while a process holds it: a second process
  on the same project answers that the index is locked (`index.error`) and has none for that
  command, as before. A file that is no database, or is cut short, is removed and made anew
  with a warning (`index.warning`), never an error. It lives in
  `.gamecraft-index/index.db` (with a `.gitignore`) when the project folder is inside the write
  root, in memory otherwise (then nothing is kept). `project.query` takes
  one `SELECT` (no `;` outside quotes and comments, no `load_extension`) and runs it on a
  connection set to `query_only`; at most 1000 rows.
- **Turso** 0.8.3 with `default-features = false`: no full-text search (tantivy), no mimalloc.
  The `aegis` cipher builds as pure Rust (`pure-rust-crypto`, on by default in Turso's SDK kit).
  One piece of C remains: `simsimd` (Apache-2.0, `c/lib.c`, vector distance kernels for
  Turso's vector functions), enabled by `turso_core`'s default feature `simd`, which the
  `turso` crate turns on and a user of it cannot turn off. Turso's API is async; a local
  database needs no runtime, but a step that waits for its file returns `Pending` after doing
  the I/O itself, and nothing in Turso's API promises that the waker is called then. So the
  index polls again with a no-op waker until the future is ready (`native::block_on`, capped)
  rather than use `pollster`, which parks the thread until a wake-up.

- **A bake** (2026-11-25): `gamecraft-cli project bake SCRIPT --into DIR` runs a script of
  commands (the steps of `run --script`, read one at a time) and saves the result as a project
  of cells in one step; a new project is written once every step has succeeded. In an existing
  project the bake replaces only what the script owns: the entities of the layers its steps name,
  of the default layer and of the layers the previous bake owned; the prefabs the previous bake
  made (one made again is replaced, one the script no longer makes is removed when nothing
  places it); and the terrain edits the previous bake added. What a bake owns is in
  `worlds/<world>/bake.json` (`gamecraft_project::BakeRecord`): `{gamecraft_bake: 2, layers:
  [names], prefabs: [ids], terrain_edits: [before, after]}` (format 1 has no `prefabs`: there
  every prefab the script makes again is the bake's), a file of the project like any other.
  The same script gives the same
  files: the id of an entity of the root pack that is gone is free again, so entities removed
  and added again by a bake take their old ids and their cells are not rewritten. The guideline
  is `guide/generated-worlds.md`; `decisions.md`, *A bake replaces what the script owns* and
  *A re-bake owns the prefabs its script makes*.
- **Far levels of detail** (2026-11-25; `decisions.md`, *A cell's static geometry is merged for the
  distance*): the static shapes and models of a cell of 128 m of the ground are merged into one
  item per cell, a mesh per colour or material (each model at its coarsest level), drawn where
  the cell is farther than the largest draw distance of its own items, at least 300 m, until
  20 km; the cell's own items end by that same switch and not by distances of their own, so no
  quality and no field of view leaves a distance at which neither draws (since 2026-12-26). A cell's merged meshes are
  made again only when its content (a hash over its entities and the assets revision) or its
  take-over distance changes, and a colour has one material for the whole world (2026-11-27;
  `decisions.md`, *A far cell is one item*). A second level stands over the cells for the
  horizon: one item per block of 4 by 4 cells, whose merged meshes draw where the block is
  farther than 2 km instead of its cells'. They are made the first frame the block takes over
  (2026-11-27; `decisions.md`, *A block's merged meshes are made the first frame it takes
  over*): until then the block's cells' merged meshes draw on, the same triangles. A host that has
  a folder keeps each level in the project's far-level cache (below) and the renderer loads it
  at the next open while its key matches (2026-11-29; `decisions.md`, *The far levels of a project
  are cooked to its cache*). What they drew is in `view.render`'s `stats.hlod` (`{cells, drawn,
  triangles}`) and what became of the cache in its `stats.far_levels`.
- **`entity.remove_many {ids}`** removes a set with its children in one pass, checked once:
  per entity `entity.remove` walks the world once, which a layer of a hundred thousand cannot
  afford.

### Terrain

Built 2026-11-19 (M3): sculpting and painting as edits over the terrain's recipe
(`gamecraft_world::sculpt`), tiles and their binary cache (`gamecraft_world::tiles`), the
commands `terrain.sculpt`, `terrain.paint`, `terrain.layers`, `terrain.paint_rule`,
`terrain.remove_paint_rule`, `terrain.edits` and `terrain.remove_edit`
(`gamecraft-engine/src/terrain_cmds.rs`), the files of a project, and the painted layers in the
renderer.

- **The recipe.** `Terrain` keeps its source (`flat` or `noise`) and gains `layers` (at most 8
  `{name, color, roughness, material?}`, the first under everything; a layer's `material` names
  a colour image and a normal map of the pack, drawn as the layer's detail near the eye, since
  2026-12-06), `paint_rules` (`{layer,
  slope_min_deg?, slope_max_deg?, height_min_m?, height_max_m?}`, soft edges of 4 degrees and
  4 m, applied in order) and `edits`, an ordered list: `raise`, `lower` (`center`, `radius_m`,
  `strength_m`, `falloff`), `flatten` (`height_m`, `strength`), `smooth` (`strength`,
  `iterations` 1 to 8, a 3 x 3 mean per pass), `ramp` (`from`, `to`, `width_m`,
  `from_height_m`, `to_height_m`: a straight slope with round ends, for roads), `noise`
  (`strength_m`, `feature_m`, `seed`) and `paint` (`layer`, `strength`). A brush is full
  strength inside `radius_m * (1 - falloff)`, a smoothstep down to nothing at `radius_m`;
  nothing changes at or beyond it. The three lists are left out of a file when empty, so a world
  without them writes the same text and hashes the same.
- **Every edit is explicit.** A flatten without `height_m` and a ramp without its end heights
  take them from the ground when `terrain.sculpt` runs, and the edit keeps the numbers (the
  brief allowed "to the height at the centre" as a live reading). So an edit reads only the
  sample it changes (a smooth its neighbours within `iterations`), removing an earlier edit
  never moves a later flatten's level, and the order still matters where it should (a raise
  after a flatten lifts the level, before it is flattened away; raises and lowers commute).
- **Heights, then weights.** The height of a sample is the source plus the height edits in
  order, in `f64`, stored as `f32`; the weights are the rules over the final heights (the slope
  from central differences, as the renderer's normals) and then the paint edits in order, as
  shares that sum to 1 and become bytes summing to 255 exactly (largest remainder). Only
  `+ - * /`, `sqrt`, `floor`, the noise and `patan`: the same bits everywhere.
- **Tiles.** The field is cut in tiles of 128 cells (129 x 129 samples, neighbours sharing their
  border samples). Any rectangle evaluates exactly: going backwards through the edits it grows by
  `iterations` for every smooth that reaches it, the source is sampled over that, and the edits
  run forwards. `Terrain::rebuild(previous, field)` finds the edits between the lists' common
  start and common end, spreads their squares through later smooths, and recomputes only the
  tiles they touch (weights: one sample further, for the slope); a different size, cell or
  source builds everything. A sculpt, a removal, undo, redo, a live command and the simulation's
  takeover of a changed running world all rebuild that way; tests compare every rebuild with a
  full build bit for bit (40 random rounds of inserts and removals) and count the tiles (a small
  crater in a 4 x 4 grid rebuilds one).
- **In a project** the edits are text: `worlds/<world>/terrain/edits.json`,
  `{"gamecraft_terrain_edits": 1, "edits": [...]}` one edit per line, beside `world.json`, which
  keeps the rest of the terrain recipe (layers and rules included). A later pack's file
  replaces the edits of earlier packs as a whole; a save writes the root pack's file when the
  edits differ from what the files give. Edits for a world without terrain, a bad op, a number
  out of range or a layer that is not one are errors that name the file.
- **A heightmap's samples** are files of the project too, a source and not derived:
  `worlds/<world>/terrain/heightmap/tile_<tx>_<tz>.bin` in the root pack's folder, tiles of 128
  cells: the 10 bytes `GCHEIGHT1\n`, the tile's x and z (i32), then 129 x 129 heights (f32),
  little-endian, row-major from the north-west corner, neighbours sharing a border row.
  `world.json` names them (`cols`, `rows`, `content`: the hash of the samples). `project.open`
  reads them; a missing, cut-short or foreign tile is named in `terrain.heightmap.error` and the
  world opens without ground. One reader, `read_tiles`, gives them to every host: a project's
  folder when it opens, and `terrain/heightmap/` beside a world file (`project.export` with
  `with_assets` writes them there) when `file.open` opens it natively and when the window's
  page loads it in the browser. Every native entry point opens a world file through
  `file.open` (the window, `run`, `render`, `play`, the servers), so there is one code path;
  its answer's `heightmap` is `{tiles, error}`, `null` for a terrain that is no heightmap:
  the tiles handed over, or the sentence naming the one that is missing or bad (a project's
  says `terrain.heightmap.error`). `terrain.import` writes them for the open project when its folder is
  in the write root, `project.new` for a session that holds samples, `project.save` the samples
  the document holds and the folder lacks. `terrain.bake` makes the heightmap from the ground
  itself (the source with its height edits); the save after it rewrites only the tiles that
  changed (`gamecraft-cli project bake-terrain` does both).
- **The tile cache** is binary and derived: `worlds/<world>/terrain/cache/tile_<x>_<z>.bin` in
  the root pack's folder with a `.gitignore` of `*`. A file is the 8 bytes `GCTILE1\n`, a key
  (u64), the tile's x and z, its columns and rows and the number of layers `n` (u32 each), then
  the heights (f32) and `n` weights per sample (u8), little-endian. The key is a hash of the
  grid, the source, the layers and rules and the edits that reach the tile (with their places),
  so a tile is stale exactly when its content would change. `project.open` reads the current
  tiles, builds the missing, stale or broken ones (a truncated file, another key, a NaN, weights
  that do not sum to 255) and writes them when the folder is in the write root; `project.save`
  writes the tiles whose key changed. Its answer says how many tiles came from the cache.
- **The far-level cache** is binary and derived too: `worlds/<world>/far-levels/cache/` in the
  root pack's folder with a `.gitignore` of `*`, `cell_<x>_<z>.bin` per cell of 128 m and
  `block_<x>_<z>.bin` per block of the horizon level, the merged meshes of the far levels of the
  world as it stands. Each file names its level and a key: a hash of what the level is merged
  from (its entities as placed, and the bytes of the model files). The renderer asks for a
  level's file just before it would merge the level (the cells' at the first scene, a block's the
  first frame beyond the horizon) and loads it when the key matches; otherwise it merges the level
  and hands the file to the host, which keeps it when the project's folder is in the write root,
  the host owns its files, or a window opened the folder itself. A missing or stale file is no
  event; a damaged one (not whole: another version, lengths that do not fit, a number that is not
  finite) is merged again and said of. `project.open` answers `far_levels: {cache, writable,
  files}` and `view.render`'s `stats.far_levels` says `{loaded, merged, written, damaged}`. In the
  browser nothing is kept. `docs/decisions.md` has the format.
- **The plants are kept in the same folder** (2026-12-22): `plant_<hash>_<level>.plant`, a file
  per recipe (species, seed, growth; the hash of the three in sixteen hexadecimal digits) and
  level (1 the middle one, which a plant's own items draw; 2 the farthest, which the far levels
  merge): the generated meshes, bit for bit. Its head names the recipe, the level and the
  version of the plant generator, so a file of another plant or generator is generated again
  without a word, and a damaged one (cut short, lengths that do not fit, a number that is not
  finite, an index past its vertices) is generated again and said of. A large tree is about
  0.8 MB in its two files. `view.render`'s `stats.plants` says `{loaded, generated, written,
  damaged}`. `docs/decisions.md` has the format and the numbers.
  The textures of a species (its leaf atlas and its bark) are kept beside them since 2026-12-25,
  `plant_<hash>_textures.plant`, some 4.5 MB each: read or drawn with the plants under the
  loading screen, not in the frame that builds the scene. On a page they are the first to go
  when a world's plants need the place.
- **A page keeps its plants in the browser** (2026-12-25): the same files in one uncompressed
  blob, a record of IndexedDB per page address, world and version of the plant generator,
  read before the world is built and written after it. At most 64 MB: a world with more keeps
  nothing, and the console says so once. No storage, a full one, a private window that refuses
  it, one that does not answer in five seconds, a damaged record: the plants are generated,
  never an error. Records of older generators are removed. The far levels are merged at every
  visit, as before.
- **Size.** The sample limit stays 2049 per side, which is what a 4 km terrain at 2 m and an 8
  km terrain at 4 m need (the limit already allowed both; nothing was lifted). Measured on the
  build server (one thread): a 4096 m terrain at 2 m (2049 x 2049, 256 tiles) with noise, a
  200 m raise, a 3 km ramp, two layers and a slope rule builds in about 2 s (1.9 s optimised,
  2.3 s in the test profile), a crater rebuilds its one tile in 45 ms, and loading it from a
  full cache (25.6 MB in 256 files) takes 0.1 s; the field holds 17 MB of heights and 34 MB of
  weights, and the test's peak resident memory, with two fields and the cache files in memory,
  is 198 MB. Building the edits is capped at 2^28 sample updates (`TERRAIN_EDIT_WORK_MAX`),
  next to the hostile-size checks of the grid, the edit count (1024), the layer count (8) and
  the rule count (64).
- **Queries and the simulation** read the edited field without change: `query.ground_height`,
  `query.raycast`, the characters' ground and slope and scatter's slope test all use the one
  `HeightField`. `sim.start` takes the document's field instead of building it again.
- **The renderer** draws painted layers through VisionCraft's terrain layers: each layer's
  colour and roughness, the field's weights per vertex, the apron fading to the first layer,
  the ground plane in the first layer's colour. A terrain without layers is shaded by slope
  (grass, earth, rock) as before. Added 2026-12-06: a layer's `material` `{base?, normal?,
  tile_m = 1, strength = 0.5, fade_m = 30}` is VisionCraft's detail of the layer
  (`gamecraft-render/src/terrain_surface.rs`): the images (assets of the pack, as a road
  material's; `asset.list`'s `used_by_layers`) over the layer's colour at full strength to 0.6
  `fade_m` and gone at `fade_m`, modulating it (the layer keeps its brightness); a layer
  without one is the picture it was, and one whose image is missing is its flat colour, said by
  `view.render`.

### Assets

Built 2026-11-19 (M3): the `model` component, licence records with the gate when a pack loads,
`asset.import`, `asset.list` and `asset.credits` (`gamecraft-automation/src/assets.rs`), models
drawn with their PBR materials and textures (`gamecraft-render/src/model.rs`), solid models in
the simulation, `examples/assets-demo` (a pack with a generated crate and fence) and three crates
as cover in the Skirmish's village. Added 2026-11-24: the **texture store**, the images the
models of a pack share stored once (`gamecraft-project/src/textures.rs`;
`decisions.md`, *Shared textures are files of the pack*). Added 2026-11-27: `asset.reimport`,
which brings a pack's models from before the store into it where they lie
(`gamecraft-automation/src/reimport.rs`; `decisions.md`, *A pack's old models are brought into
the store in place*).

- **The component.** `{"type": "model", "asset": "models/crate.glb", "scale"?: 1, "solid"?:
  false, "collider"?: "box" | "none", "lod_distances_m"?: [number, ...], "draw_distance_m"?:
  number, "emissive"?: {"color": [r, g, b], "strength": number}}` (the last three are written
  only when set; *Levels of detail* and *Emissive* below): `asset` is a path
  inside a pack's `assets/` folder (1 to
  200 ASCII letters, digits, `-_./`, no `.` or `..` parts) ending in `.glb` or `.gltf`; the
  asset's origin stands on the entity's position, turned by its yaw and sized by `scale` times
  the entity's scale. With the collider `box` rays hit the asset's bounding box (solid or not,
  as they hit any shape), and with `solid` characters are blocked by it like a solid shape box
  (steps included). With the collider `mesh` the asset's own geometry is the collider
  (2026-11-26; `decisions.md`, *Collision from a model's own geometry*): the host measures it
  (`gamecraft_project::model::Collider`) as one box per node named `*_collider` or `*-collider`
  in the file (both spellings, the letters in any case, the name on the node or its mesh; never
  drawn, counted or measured in the bounds), else one box per mesh of the finest level that
  draws, in the entity's frame;
  more than 256 fall back to the bounding box with a sentence. A collider node the scene does
  not reach (the default scene, else the first) is not read: the file has collider nodes, so
  no box per mesh either, and the bounding box is the collider, as before; a sentence names the
  nodes and says how to put them in the scene. The parts are derived data like
  the bounds ([`World::set_model_parts`]), placed by the entity's yaw and scale as its box is,
  held by the spatial index with the entity's footprint, and used by rays, lines of sight,
  projectiles and character collision. Until the host hands them over (or for a model opened
  alone) the model collides as its bounding box. `asset.list` says what each model's are
  (`collider`, with a `note` when they are not as the file meant them) and `warnings` gathers
  all it says of a model's file.
- **Bounds are derived data of the world.** The simulation needs each asset's local bounding
  box and must not read files or glTF. So `World` carries `model_bounds` (asset path to
  `ModelBounds {min, max}`), never written to a file and not part of the document's text:
  the host measures every model of the open project's packs when it opens
  (`gamecraft_project::inspect`, in `f64` over the node transforms with plain multiplications
  and additions, so the same bits everywhere), sets them on the world before it becomes the
  document, and after `asset.import` hands the new set to `Session::set_model_bounds`, which
  sets them on the document, every world in the undo history and the running world (derived
  data: no revision, no undo step). A world is cloned into undo steps, a running simulation and
  every command's copy, so the bounds travel with it. The static part of the state hash covers
  the bounds of every asset a `box` collider uses (only when there are any, so other worlds hash
  as before). The browser measures the models it fetches the same way. A `.gamecraft` file
  finds its pack (`file.open`, 2026-11-26; `decisions.md`, *A world file finds the pack above
  it*): the folder `pack` names, else the host's own (`gamecraft-cli --pack DIR`, the window's
  `--pack DIR`, `Host::with_pack`), else the nearest `pack.json` above the file, searched up to
  the read root (the command line and the window read from the folder that holds the pack, so a
  dependency beside it is found too); `pack: null` wants none. That pack and the packs it depends
  on are read for their assets only, through the licence gate as a project's are; the bounds
  reach the session, the files go to the renderer, and `asset.list` and `asset.credits` list them.
  A world file without a pack has no assets: its models have no bounds (they do not collide), are
  drawn as magenta boxes, and `view.render` says so in one sentence.
- **Licence records.** `assets/<path>.license.json`: `{"license": <an SPDX id | "LicenseRef-<id>" |
  "proprietary">, "author", "source_url", "title"?, "changes"?, "copyright"?}` (author not empty;
  source not empty unless the licence is `proprietary`, since made or bought art has no public
  source to name; texts at most 2000 characters; a licence id at most 128 characters).
  **A game's own assets may carry any licence** (`decisions.md`, 2026-12-04): the loader takes
  any SPDX id (`MIT`, `GPL-3.0-only`, `CC-BY-NC-4.0`), a `LicenseRef-<id>` of the game's own or
  `proprietary`, and keeps the id as the record writes it. The engine knows three, `CC0-1.0`
  (no credit), `CC-BY-4.0` and `OFL-1.1` (bitmap font images), and writes their credit line;
  `asset.credits` lists every other asset apart, in `other`, as written, and a game shows what
  those licences ask. **This repository holds only the three** (`AGENTS.md`, rule 15): the test
  `this_repository_holds_only_free_assets` of `gamecraft-project` reads every `*.license.json`
  under the repository's root (`examples/`, the fixtures with records; a build's folders are
  skipped) and fails naming each record under another licence or that is not a record. It is
  that test, no longer the loader, that keeps the engine's own assets free. Loading a pack
  refuses, naming the file: an asset without a record, a record whose `license` is not a licence
  id (empty, whitespace, a character outside SPDX's set, `LicenseRef-` alone, too long; the error
  names the file, the field and what is allowed), a record without an author or, unless it is
  proprietary, a source, a record that is not a record, a record whose asset does not exist, a
  file name that is not a plain asset path, a model that refers to a file that is missing, is
  not a plain path,
  or climbs out of `assets/`. A URI of a glTF document is against the document's folder
  (`models/`), with `..` resolved (`gamecraft_project::model::resolve_uri`): a model in
  `models/` names a texture of the store as `../textures/<name>`, and one at the top of
  `assets/` as `textures/<name>`. The files a model refers to inside its own folder (a `.gltf`'s
  buffers and images beside it) belong to it and need no record of their own; the textures of
  the store and any file elsewhere (`../sounds/x.ogg`) need one, how a model came to name it. A later pack's asset replaces an earlier one's of the same path (`Project::assets`).
  The host lists `assets/` recursively (16 folders deep at most, links out of the pack refused)
  and reads for the gate the records, the `.gltf` documents and the JSON chunks of the `.glb`
  files (only the chunk, `glb_json_len`) as text, and the font files (`assets/fonts/`) whole
  (the project checks them at the open); the other binary files are read when measured and
  when a renderer needs them.
- **Map sheets.** A pack's `maps[].image` accepts a licensed PNG or JPEG path or an object
  with `tiles` (rows of those paths) and `tile_px` (the nominal tile width and height).
  Each path is resolved through the layered asset catalog and is a sheet image for licence
  checks. See [the map design](map.md#a-sheet) for edge sizes and limits.
- **Bitmap font licences.** Packs can record a bitmap font image as `OFL-1.1`. Its references
  may be a held view's `font.image` or a map sheet's `font.image`. The pack asset check rejects
  glTF URIs using OFL assets, and project loading checks the resolved world, prefabs and effective
  map sheets against the layered asset catalog. `asset.list` and `asset.credits` also check the
  current world after edits. Include the font's copyright notice in the optional `copyright`
  field. `asset.credits` includes it, the title, author, source, licence name and licence URL.
  Ship the original copyright notice and OFL licence text with the font.
- **The texture store.** `assets/textures/<content-hash>.<png | jpg>`, one file per distinct
  image. Every glTF model used to embed its own copy of every image: a pack of 29 models was
  20.6 MiB, 18 of them the same 12 JPEGs. `textures::import` now takes a model's images, however
  they come (a buffer view of a `.glb`, a file beside a `.gltf`, a buffer file, a base64 `data:`
  URI), stores each once keyed by the hash of its bytes, and rewrites the document so each image
  is a URI to the store. The views that held only images leave the model: a buffer that loses a
  view and whose bytes the import has (a `.glb`'s binary chunk, a buffer file) is rebuilt from the
  views it keeps and its accessors point at their new indices; a buffer that keeps no view at all
  goes (a `.gltf`'s buffer file that held only images is not written, a `.glb` that held only
  images in its chunk loses the chunk); a buffer that lost nothing is copied as it came.   A
  rewritten model is refused when its document names what the engine cannot read or renumber:
  `EXT_meshopt_compression` in `extensionsUsed` or `extensionsRequired` (compressed geometry),
  an extension object anywhere with a `buffer` key, or a key that names a buffer view outside
  the accessors and the images. The sentence says what and where, and to export the model
  uncompressed. A `.glb` stays a `.glb` (a JSON chunk only, when nothing is left for a binary chunk). The
  file that comes back reads exactly as the one that went in (checked by the import: same
  triangles, bounds and counts), so a model draws as before, and a model without images is stored
  as it came. The hash is FNV-1a, 64 bits, the workspace's own `gamecraft_math::StateHasher`:
  enough to tell a pack's few hundred textures apart, and an import compares an existing file of
  the store byte for byte with the image (a file replaced or renamed by hand, or another image
  whose hash collides, is an error, never a reuse). A texture is an asset with a record of its
  own: `asset.import` writes it from its `textures` parameter (the model's licence, author and
  source for one left out), the first import of an image sets it and a later one reuses it. A
  model's `bytes` are its own files (itself and the files beside it); the textures it refers to
  are counted once, as the textures' own. Models with embedded images, imported before the store
  existed or written by hand, load as before, and `asset.reimport` brings them into the store in
  place (2026-11-27): it runs the same import on each model of the pack where it lies
  (`textures::has_embedded_images` says which models still keep an image of their own: a buffer
  view, a `data:` URI or a file beside a `.gltf`), writes the rewritten model, a rebuilt buffer
  file and the new textures with their records back, and removes an image file beside a `.gltf`
  once no model reads it and it has no record of its own (the pack would not open with it: a file
  without a record). A picture of the world is the same before and after, pixel for pixel, and
  the document does not change. Limits: the gate checks references pack by pack, so
  a mod's model that shares a base pack's texture gets its own copy in the mod (cross-pack
  sharing is not wanted now); a model at the top of `assets/` has that whole folder as its own,
  so its record still covers any non-model file there, as before the store.
- **Commands.** `asset.import {file, to, license, author, source_url, title?, changes?,
  textures?}` reads and measures the model before it writes anything (a broken one is refused),
  refuses a `to` that exists or lies under `textures/`, takes the images into the store (a new
  one with its record, one the pack has reused once its bytes are the image's and it has its
  record), copies the file and a `.gltf`'s buffers beside it (from inside the read root, under
  their path inside `assets/`, inside the model's own folder or the import refuses it with a
  sentence that says to move the file beside the model, and never a model's path, a record's
  name or a place in the store; a buffer the import rebuilt is written as rebuilt) and writes
  the record. The answer lists each texture with
  `stored` (new or reused). `changes` is an addition to the brief's parameters: CC BY asks for
  it. `asset.list` lists the store apart (`textures`, each once with the models that refer to
  it) and `asset.credits` names a texture once however many models use it, as in
  `control-protocol.md`; the assets under any other licence than CC0, CC-BY and OFL it lists
  apart, in `other`, with their licence as written. `asset.import` takes any licence id too
  (`decisions.md`, 2026-12-04) and refuses one that is not an id, naming `license`.
  `asset.reimport {path?, dry_run? = false}` does the same to the
  models a pack already holds: over the one `path` names, or every `.glb` and `.gltf` of the pack
  whose assets are open (the open project's root pack, or the pack of the open world file; never
  a dependency's), in path order. It plans the whole run before it writes: every model is read
  through the import, the store is checked (an image the pack has is reused once its file holds
  that very image and has its record; other bytes under that name, or a record without its file,
  refuse the run), and a model that cannot be rewritten refuses it too, with nothing written. A
  texture it stores gets the model's licence, author and source, as an import without `textures`
  writes them. Then the files are written as a whole (each first as a temporary file beside its
  target, all renamed once every one is there), the image files nobody reads are removed, and the
  catalog is read again from the files, through the licence gate. The answer says, per model,
  whether it changed and why not, its own bytes before and after, its textures and the files
  written and removed for it; and over the run `files`, `removed`, `bytes_before`, `bytes_after`
  and `bytes_saved` (negative when the records outweigh the images moved). With `dry_run` it is
  the same answer and nothing is written. The bounds, the parts and the sockets are not handed
  over again: the import refuses a model that would not read the same. `gamecraft-cli asset
  reimport DIR [--path P] [--dry-run]` runs it on a project folder. The four commands are native
  only.
- **Rendering.** The renderer is handed the bytes (`WorldRenderer::provide_asset(path, bytes)`,
  paths inside `assets/`: a model, a `.gltf`'s buffers beside it, the textures of the store;
  `..` in a path is resolved): `view.render` makes the host hand the files of the models shown
  to its `Pictures` first (each once per opened project, and again with their new bytes after
  `asset.reimport` rewrote them; `Pictures::provide_asset`), the window's
  game does the same before every frame (`gamecraft PROJECT` opens a project folder), and the
  browser fetches them from `?assets=<url>` or the `assets/` folder beside `?world=<url>`
  (the files a `.glb` refers to too, each fetched once however many models use it;
  `apps/gamecraft/src/assets.rs` lists what to fetch and measures each model, tested natively,
  and `web.rs` only fetches). A model's URIs are resolved against its folder and looked
  up among the handed files (`resolve_uri`). A model is read once per asset (`gltf`, opened through `gamecraft_project::model::open`, which
  splits the GLB itself and checks the indices and accessors the `gltf` crate's reader would
  otherwise panic on), its PNG and JPEG textures decoded with `image` (at most 8192 pixels a
  side; triangle lists, strips and fans are drawn, a strip or a fan as the triangles it stands
  for), one mesh and one material per glTF material, and drawn as one item per asset with an
  instance per entity; it is uploaded again only when a file it was read from changes. An image
  is one texture on the GPU however many models show it, whether it is a file of the store or
  embedded in each of their files (a pack from before the store): the same encoded bytes used the
  same way (a base colour, a normal map, a metallic-roughness or an occlusion map; repeating or
  clamping) are uploaded once, taken in use by a model when it is uploaded and removed when no
  model shows it (`decisions.md`, *An image is one GPU texture*). glTF
  PBR maps onto VisionCraft's material: base colour (sRGB), metallic-roughness as the packed
  occlusion-roughness-metallic map (red set to 1 unless the occlusion texture is the same
  image), a separate occlusion map, the normal map with its scale (in the frame of the file's
  `TANGENT` where the mesh carries a whole set, else in one built per pixel from screen-space
  derivatives), emissive (a glTF emissive of 1 is 1000 cd/m2; glTF has no unit; the material's
  emissive texture multiplies it), alpha modes (mask cut out, and lit as leaves when
  double-sided, as VisionCraft does; blend blended), double-sided; a material named like glass
  is the renderer's thin glass. What a file may rely on, what is approximated and what is left
  out with a sentence is the next item, *What a glTF file may assume*; a texture transform and a
  transmission are read since 2026-12-04, an emissive texture and the file's tangents since
  2026-12-06, `data:` URIs are not (an import turns data: images into files of the store). A missing or broken model, or one whose buffer or texture was not handed, is a
  small magenta box (0.5 m times the scales) at each entity and one problem line naming the
  asset, the file and the entities; it is read again when a file it waited for arrives.
- **What a glTF file may assume** (2026-12-04). What a model exported by a general 3D tool may
  rely on when the engine reads it, in one list, and what it is told when it relies on more.
  One pass over the file finds it (`gamecraft_project::features`), made by every reader, so
  `model.check` (its `materials`, `extensions`, `problems` and `notes`), `asset.list` (a
  model's `warnings`) and the renderer (a picture's `problems`) say the same of one file. Every
  sentence names the mesh, the material, the texture or the image and the feature, never the
  place an image lives (a buffer view, a file beside the model, the texture store), so a model
  reads the same before and after its images move to the store. Nothing is left out silently.
  - **The conventions.** The file is Y up, in metres, with -Z forward, exactly as the engine
    is: nothing is converted, scaled or turned. A node 1 m up and 1 m forward of its parent is
    1 m up and 1 m forward of it in the engine, and a metre is a metre. A test of both readers
    pins it (`gamecraft-project`'s bounds and the vertices the renderer uploads,
    `tests/it/features.rs` and `tests/import.rs`). A Blender glTF export with its defaults
    (+Y up) needs no setting changed; an export in Z up or in centimetres is drawn on its back
    and a hundred times too big, as any glTF viewer draws it.
  - **Read as they are**: `KHR_materials_emissive_strength` (with the emissive factor and the
    emissive texture, 2026-12-06), `MSFT_lod`, and a primitive's `TANGENT` (below). A file may
    *require* `KHR_materials_emissive_strength`,
    `KHR_texture_transform` and `KHR_materials_transmission`, the three the `gltf` crate is
    built with; a file that requires any other extension, `MSFT_lod` included, the crate
    refuses as not glTF, before the engine reads it.
  - **Read as a stated approximation**, said per material:
    - `KHR_texture_transform`: `uv' = offset + R(rotation) * (scale * uv)` (a rotation of the
      UVs, counter-clockwise, in radians) is applied to the texture coordinates once, per
      vertex: an affine map is the same before and after interpolation. The extension's
      `texCoord` is read where it is 0. One texture coordinate set serves every texture of a
      material: a transform every texture of the material shares is applied; where textures
      have transforms of their own, the base colour texture's (else the first texture's) is
      applied to all, and every other texture is a problem saying which it got instead of its
      own. A texture on `TEXCOORD_1` or higher is mapped with `TEXCOORD_0`, a problem. A
      transform that is not well formed is left out, a problem naming its field, except on a
      slot the `gltf` crate types itself (the base colour, the metallic-roughness and the
      emissive texture): there the file is not glTF and is refused as such. The workspace
      builds `gltf` with the extension on, because the crate refuses a file that requires an
      extension it is built without, as exporters write this one.
    - `KHR_materials_transmission`: the factor makes the material the renderer's thin glass,
      whatever its name: its base colour is the tint and its opacity what is not transmitted
      (0.9 transmits: opacity 0.1; the coverage of a blended material multiplies it). A
      transmission texture is not read (a problem: the whole material is glass of the factor),
      and glass's textures and glow are left out, a problem. Its `alphaMode` stays; a `MASK`
      on glass is left out, a problem.
  - **An emissive texture** (2026-12-06) is the material's emissive map: the light a surface
    emits is `emissiveFactor * emissiveStrength * texel`, the texel read as sRGB with the
    material's texture coordinates (one set, transformed as every texture of the material is).
    glTF's default factor is black, so a texture over no factor shows nothing: a note of
    `model.check` says so and nothing is a problem. Glass takes no glow, as before: its
    emissive texture is left out with its glow, a problem. An entity's `emissive` override
    replaces the colour and the strength and keeps the file's map, so the entity glows with the
    override's colour where the file glows.
  - **Left out, a problem that says so**: morph targets (not played); a primitive drawn as points or lines (triangle lists, strips and
    fans are drawn); an image that is not PNG or JPEG (WebP, KTX2: drawn without it; its
    format is read from its bytes, its MIME type and its file name's extension); every other
    extension in `extensionsUsed`, by name, with what it loses where the engine knows it
    (`KHR_materials_unlit` is drawn as a lit material, `KHR_lights_punctual` lights nothing:
    a `light` component does).
  - **Not drawn at all**, refused by every reader with the reason (on a character: the magenta
    box): the file requires an extension the engine does not read (export it without); a mesh
    is in `KHR_draco_mesh_compression` or `EXT_meshopt_compression` (the meshes are named:
    export without compression); an image is a `data:` URI (save as `.glb`, with its images as
    files beside it, or import the model into a pack: its texture store takes such images).
  - **Tangents** (2026-12-06). A primitive's `TANGENT` is read where it is whole: an accessor
    with a vertex each and finite values. Its normal map is then shaded in the frame it gives,
    as glTF 2.0 defines it (`xyz` the tangent along +u, `w` the bitangent's sign:
    `cross(normal, tangent) * w`), through the node's matrix as a position difference is, the
    sign turned where the node mirrors (as the winding is), in bind space for a skinned
    primitive. Where a mesh has none the frame is built per pixel from screen-space derivatives,
    as it always was: plants, terrain and most library meshes need none. A set that is not
    whole counts as none, said with its reason, and the file still loads. A list of triangles
    keeps its tangents only where every triangle of it came with a whole set (a material's
    triangles of one node merge into one list). `model.check` reports it per normal-mapped
    material (`tangents`: the meshes whose `TANGENT` it reads under `file`, the others under
    `derivatives`) and says it once in `notes`. MikkTSpace tangents are not generated where a
    file has none: the frame from the derivatives is that frame. Beyond an entity's own draw
    distances the merged far level of its cell draws the model as a mesh without tangents (the
    frame per pixel), as an impostor does in VisionCraft: at that size nothing of it shows.
- **Levels of detail** (2026-11-25; `decisions.md`, *Models change level per ground cell*). A
  glTF model may carry lower-detail versions, read by `gamecraft_project::lod` from the file
  itself: by names ending in `_LOD0`, `_LOD1`, ... (a node's or its mesh's, anywhere in the
  file: the nodes of one object name are its levels by their numbers), or by the `MSFT_lod`
  extension (the finest node carries `extensions.MSFT_lod.ids`, the indices of the coarser
  nodes, usually left out of the scene). Every level of a group is drawn where the group's
  finest node in the scene stands, keeping its own rotation and scale but not its
  translation (the finest node's own rotation and scale are not on it); geometry without a level in its name is drawn at every level; a level without
  geometry is left out (as the last one: nothing is drawn beyond where it would have started);
  a group's node may hold groups of its own. A number named twice cannot be told apart: only
  the finest level is drawn and the rest is left out, with a warning. **A name with one level**
  (2026-11-28; `decisions.md`, *A `_LOD<n>` name with no coarser twin is drawn at its own level
  only*): `<object>_LOD<k>` with no other level of that object in the file is that object's
  level `k` and no other. It is drawn at level `k` alone and nothing of the object at the other
  levels, near and in the merged far levels, as a LOD group of Unity or Unreal draws only the
  renderers of the level of the moment; it does not fall back to a finer level. So a
  `body_LOD0` with no `body_LOD1` is gone from every coarser level: give the object its coarser
  levels, or drop `_LOD0` from the name to draw it at every level. The model has at least
  `k + 1` levels then; a model whose `_LOD` names all have one level, the finest, draws as a
  model without levels. A warning names the object, the levels it lacks and the way out; the
  merged far levels of cells follow, as they merge the coarsest level that draws. Each level
  ends at a distance from the camera and the last end is the draw distance: what the component
  says (`lod_distances_m`, `draw_distance_m`), else the file (`asset.extras.gamecraft` with the
  same two fields, else `MSFT_screencoverage`, read as shares of the view's height), else the
  rule from the model's extent across, at a reference view 1080 pixels high at 60 degrees:
  level `k` ends where the extent spans a quarter of the height to the power `k + 1` (3.5, 14,
  55, ... times the extent) and the model is drawn while it spans 4 pixels (234 times: a
  crate 0.9 m on a side to 364 m, a house 15 m across to 3.5 km). Those are the reference
  view's metres: a view of another field keeps the detail as far as it magnifies, by the
  tangent of half the reference field over the tangent of half its own
  (`gamecraft-render/src/culling.rs`, `field_scale`; `decisions.md`, 2026-12-06), so through
  a 4x sight a model changes level and stops drawing four times as far away as the eye would
  draw it, and beyond that the cap stays. The extent is the finest
  level's, over every vertex, strips and fans included; it counts the model's scale and the
  entity's, and the coverage follows it as the rule does. A model mounted as an attachment
  changes level at the switch distances of its root entity's model, and is drawn to its own
  draw distance or its root's, whichever is nearer, or to its root's alone with
  `draw_distance: "root"` (`design/attachments.md`).
  The distances given are metres as
  written, at the quality pictures are drawn at (the highest; a lower live quality switches
  sooner, and `count_models` counts a live view at that quality's share). Entities that
  differ only in scale share an item per bucket of scale (steps of 1.25) where a distance
  follows the scale, computed for the bucket's upper scale so nothing disappears early; with
  every distance given in metres, every scale shares one item. A model whose draw distance is
  given in metres, by the component or the file, is not drawn beyond it: where it ends before its
  cell's merged mesh takes over (300 m, or the farthest draw distance in the cell) the merged
  mesh leaves it out, so since 2026-12-26 it no longer comes back there. The renderer
  draws each cell of 8 m of instances at the level for its distance, culls cells against the
  view, and lets a cell that crosses the draw distance dissolve rather than pop. What each
  model drew is counted again by the same rule on the CPU and comes with every picture
  (`view.render`'s `stats.models`: per model item `asset`, `instances`, `drawn`, `culled`,
  `until_m` and `levels`, each with the number of its level in the file,
  the picture's `stats.detail_scale` the factor its field stretches `until_m` by), from
  `WorldRenderer::count_models` for a live view and `frame_stats` for its last frame. A broken
  set (a coarser level with more triangles, a missing level, an id that points nowhere) is a
  problem line naming the asset; the model is drawn all the same. `asset.list` shows a
  model's `lods` (`level`, `triangles`, `until_m`), `draw_distance_m`, `lod_source` (`names`
  or `MSFT_lod`) and `lod_warnings`, one row per level that draws; its `triangles` and its
  bounding box are those of the finest level that draws, the box the simulation collides
  with. A character the camera follows has an item that is never culled by distance. Not
  read: material-level `MSFT_lod`; no mesh is simplified.
- **Emissive** (2026-11-27). A glTF material glows by `emissiveFactor` (a linear colour) times
  `KHR_materials_emissive_strength` (1 when absent); glTF gives no unit, and the renderer takes
  a colour of 1 at strength 1 as 1000 cd/m2 (a lit window a few units, a lamp tens). Since
  2026-12-06 its `emissiveTexture` multiplies them too (*What a glTF file may assume*). So a
  pack lights a model in the asset itself, where its texture is bright. To light one placed
  model without a variant asset, the `model` component has `emissive: {color, strength}`:
  every material of that one entity then glows with that colour and strength in place of the
  file's (glass included; the file's emissive texture stays, so the entity glows where the
  file glows), so a window, a lamp or a shopfront is lit where it stands and the
  same asset on the entity beside it stays dark. The entity has an item of its own for it (a
  variant of each of the asset's materials, made per build): a hundred entities that glow
  alike share one item, a hundred that glow each their way are a hundred. Its attachments keep
  their own materials. It lights nothing around it: that is a `light` component. The glow stays
  where the model is small (2026-12-05): at every level of detail of its own item, and where
  the merged mesh of its cell takes over (the far levels, beyond the entity's own draw
  distances) the merged mesh has a part per glowing material beside the asset's own, drawn with
  the same variant (a model that glows like another shares it; the merged mesh of a cell is
  keyed by what it holds, override included). So a lit window is a point of light as far as it
  is in view.
- **A `glow` component** (2026-12-05). A quad that glows and is no model: `{size_m: [w, h],
  color, strength, two_sided?}`, with the ranges and defaults of `gamecraft_world::limits`
  (`GLOW_*`). It is drawn as an emissive quad centred on the entity's position, stretched by
  the entity's scale along its own x and y, turned as the entity is, showing its front to the
  entity's front (`-z`; `two_sided` from behind too): the same unit of `strength` as the
  model's `emissive`. One draw item per colour, strength and sides with an instance per glow,
  following its entity (a walking character's without a rebuild), drawn as far as the far
  plane, casting no shadow (a lit pane is no wall) and lighting nothing around it. It takes no
  room: no collider, no ray, line of sight or projectile meets it, nothing stands on it, and
  the simulation never reads it. It is decoration like a `decal`, with the generic component
  commands (`entity.add`, `entity.set_component`, `entity.get`): no `glow.*` commands.
  With `interior: {depth_m, seed}` (written only when set) the pane has a room behind it,
  varied by its seed and lit by the glow's own colour and strength, so that a lit window
  reads as a room behind glass (`decisions.md`, *A room behind a `glow`*): drawn with
  VisionCraft's interior surface over an atlas the engine makes from the seed (one of 64
  rooms: the walls' paint, a floor, a ceiling lamp that is lit or off, a painting, a doorway
  or shelves), one item per colour, strength, sides, depth and room, casting no shadow and
  lighting nothing around it.
- **Weapons, their parts and their clips** (2026-12-02; `design/clips.md`). A detailed weapon
  comes from a modelling tool as one glTF file and is imported as any model; what the engine
  asks of it is a convention of names, checked by `asset.list` and never by a refusal: the
  parts that move are **nodes of their own**, named `bolt_carrier`, `charging_handle`,
  `trigger`, `selector`, `port_cover`, `magazine`, `mag_follower`, `round_top`,
  `round_chambered`, `case`, with a `_LOD<n>` suffix where the part has levels (one channel on
  the finest level drives every level); the **sockets** are the `socket_<name>` nodes of
  `attachments.md`: `socket_muzzle`, `socket_eject_port` (+X the ejection direction),
  `socket_magazine_well` and `socket_sight`, read by name without the prefix (the engine reads
  `sight` for the hold and `eject_port` and `magazine_well` for the loose parts); the **clips**
  are `fire`, `dry`, `reload`, `reload_empty`, `charge` and `selector_<mode>`, keyframes on the
  part nodes from frame 0, and the engine plays each when the launcher does the thing, fitted
  to `rate_s` and `reload_s`. What the launcher **separates** it declares in its data: `parts`
  (the cover, the bolt, the selector: a node and the states it holds), `ejects` (a spent case
  out of the port on every shot) and `drops` (the magazine on an empty reload), with the clips
  of the states (`cover_open`, `bolt_back`); `clips.md`, *Held part states* and *Loose parts*. The file is Y up, in metres, the barrel along -Z, a part's origin at its pivot;
  the exporter's defaults (Blender's glTF exporter, +Y up) need no conversion. The engine's own
  example is `examples/models/example-weapon.glb`, made by `tools/models/example_weapon.py`.

## Open

- A room behind a pane, further (2026-12-06): the room is drawn (`decisions.md`, 2026-12-06)
  as a box as wide and high as its pane, from an atlas the engine makes. Open: a room lights
  nothing but its pane (a `light` at the pane where a room should light the street); a room
  wider than its window, which needs the pane's place in a bigger cell per instance; a pack's
  own room pictures in place of the engine's atlas (an asset kind and a texture set per room).

- Asset kinds beyond models (sounds; images for a terrain layer's material are done,
  2026-12-06); assets in the project index.
- Version ranges and conflicts between two mods that change the same thing (last one wins, with a
  warning naming both).
