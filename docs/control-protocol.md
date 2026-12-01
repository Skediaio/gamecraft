# Control protocol and MCP

How agents and scripts drive GameCraft: a JSON-lines protocol (`gamecraft-cli serve`) and an MCP
server (`gamecraft-cli mcp`), both over one host (`gamecraft_automation::Host`: a session, the
open file, the folders it may touch and, with a GPU, pictures). Both run the same commands: the
engine's and the host's own, in one namespace. A window that is open takes the same lines while
a person walks in it, on its control socket (`gamecraft --control PATH`), which the MCP server
reaches with `--bridge` (*Control channel*).

This is VisionCraft's control protocol (itself 3DCraft's), with the same envelope, method
names, tool names, limits and error conventions, on GameCraft's commands. Where GameCraft
differs it says so under *Differences from VisionCraft and 3DCraft* at the end. The guide for an
agent that uses GameCraft, with a worked example, is [`agent.md`](agent.md).

## Envelope (JSON lines)

Each request is one JSON line; each reply is one JSON line with the same `id`:

```json
{"id": 1, "method": "engine.execute", "params": {"command": "world.set", "params": {"name": "Green valley"}}}
{"id": 1, "ok": true, "result": null, "ms": 0.1}
{"id": 2, "method": "engine.execute", "params": {"command": "world.sett", "params": {}}}
{"id": 2, "ok": false, "error": "unknown command `world.sett`; did you mean `world.set`?", "ms": 0.0}
```

- A request has exactly `id`, `method` and `params`; any other key is refused. `params` of a
  method, and of a command, must be an object or absent (`null` counts as absent).
- `ms` (only in an `engine.execute` reply, ok or not) is the wall-clock milliseconds the command
  took, to a tenth; it is the only part of a reply that differs from run to run (`null` in a
  browser).
- Errors are sentences an agent can act on. A command's error starts with its id and names the
  parameter, the value and what is allowed:
  `entity.add: bad parameters: unknown parameter \`positon\`; did you mean \`position\`? The
  parameters are: name, position, at, rotation_y_deg, scale, components`. An unknown command
  or key names the nearest one.
- Invalid JSON gets `{"id": null, "ok": false, "error": "the request is not valid JSON: ..."}`,
  as does a line over the request limit or not UTF-8, and the next line is still read. Blank
  lines are skipped. No line makes the server stop or panic: a command that panics (a bug) is
  caught and answered with `<command>: internal error (a bug): ...`.

## Methods

| Method | Params | Result |
|---|---|---|
| `engine.execute` | `{command, params?, intent?}` | the command's result |
| `engine.commands` | `{filter?, id?, brief? = false}` | `{commands: [...]}` (below) |
| `batch` | `{steps: [{command, params?, intent?}], stopOnError? = true, terse? = false, atomic? = false, intent?}` | `{completed, failed, results: [{ok, result \| error, ms}], ms}`; terse: `{completed, failed, errors: [{step, error, ms}], last: {step, result, ms}, ms}`; with `atomic` also `rolledBack` |
| `methods` | `{}` | `{methods: [{name, params, summary}], limits: {requestBytes, replyBytes, batchSteps}}` |

**A batch runs as in 3DCraft and VisionCraft**: in order, checked as a whole (its shape, at most
256 steps, every step an object with known keys) before the first step runs; `failed` counts
the commands that returned an error and `stopOnError` (default true) stops at the first. **Not a
transaction**: steps that ran stay applied, each its own undo step.

**`atomic: true`** makes a batch all or nothing, inside one engine transaction
(`Session::transaction`): the first step that fails stops it and takes back every step; the
document, the history, the play state and the open file are as before (`rolledBack: true`). An
atomic batch that succeeds and changes the document is **one** undo step. `file.new`,
`file.open`, `project.new`, `project.open`, `pack.add_dependency`, `edit.undo` and `edit.redo`
cannot be part of one (the batch is refused before
anything runs). Files a step wrote (`file.save`, `view.render` with a path) stay written either
way.

**`intent`**: why the agent runs the command, in a short sentence; accepted on
`engine.execute`, `batch` and each batch step (MCP: `command_run`, `command_batch` and its
steps). It must be a string; it is not recorded yet.

### The command list

`engine.commands` (MCP: `command_list`) gives per command, from the engine's command specs
(`Session::specs()`) and the host's own:

```json
{"id": "sim.step", "label": "Step",
 "params": "{\"ticks\": integer = 1, \"seconds\": number (s) = not set}",
 "summary": "Advances the simulation by whole ticks of 1/60 s: ...",
 "parameters": [{"name": "ticks", "type": "integer", "unit": null, "required": false, "default": "1", "allowed": [], "doc": "Ticks to advance, 0 to 36000."}, "..."],
 "openParams": false, "result": "{tick, time_s, hash, characters: [...]}", "example": {"seconds": 0.5},
 "undoable": false, "scope": "play", "enabled": false,
 "disabledReason": "no simulation is running; start one with sim.start"}
```

- `params` is 3DCraft's notation (`"name": type (unit) = default`, `= not set` for an optional
  parameter without a constant default, `"a"|"b"` for allowed values, `...` for open params);
  `parameters` is the same as data. A parameter's `type` is one of `string`, `number`,
  `integer`, `boolean`, `point2` (`[x, z]`), `point3` (`[x, y, z]`), `color` (`[r, g, b]`),
  `entity` (an id or a name), `object`, `array`, `any`; `default` is JSON text.
- `example` runs: the engine tests every engine example on its example world, and this crate
  runs every example through the protocol.
- `scope` is `world` (changes the document, or the running world while playing), `query` (reads
  only), `play` (starts, steps, feeds or stops the simulation) or `host` (files, history,
  pictures).
- `enabled` and `disabledReason` say whether the command can run now: `edit.undo` with nothing to
  undo, `sim.step` while nothing plays, `view.render` without a renderer, `file.open` without a
  read root are disabled, with the reason.
- `brief: true` gives `{id, params, summary (its first sentence), enabled}`; `filter` is a
  case-insensitive part of the id or label; `id` picks one command (an unknown id is an error
  with the nearest).

Every command's parameters are checked against its spec before it runs: unknown keys are
refused with the nearest name (unless `openParams`), required keys must be there, values must
have their type and be among the allowed ones.

## Commands

The rows below follow the specs (a test compares the parameter names of every row with its
command's spec). `?` marks an optional parameter, `= v` its default. Positions are metres, angles
degrees, times seconds; an entity is its id or its name.

### World

| Command | Params | Result |
|---|---|---|
| `world.set` | `{name?, seed?}` | `null`; renames the world or changes its seed |
| `view.set` | `{start?, third_person?, crosshair?, game_master?}` | `{view: {start, third_person, crosshair, game_master}}`; how the world is seen when it is played in a window: `start` is the view it starts in (`"first_person"` or `"third_person"`, the default), `third_person` whether a player may choose the third person (F1, the window's `--view third`; default true; a world that forbids it starts in the first person), `crosshair` whether the first person draws one (default true), `game_master` whether the window has the game master's mode (F10 then switches between playing and directing; default false, so a world that says nothing about it has none; a window built without the extension ignores it; `docs/guide/game-master.md`, *The window's game master*); only the fields given change; the window honours it as it stands (at the next frame), a picture (`view.render`) is taken from anywhere |
| `terrain.set` | `{kind? = "noise", size_m? = 256, cell_m? = 2, height_m? = 0, seed?, relief_m? = 40, feature_m? = 200, octaves? = 5, roughness? = 0.5, cols?, rows?, heights?, content?, material?}` | `{cols, rows, min_height_m, max_height_m, material?}`; a square centred on the origin, `flat` (`height_m`), seeded `noise` (the other keys), real ground as a control `grid` (`cols`, `rows` and `heights`, at most 513 per side, row-major from the north-west corner, interpolated bilinearly) or real ground at full resolution as a `heightmap` (`cols`, `rows` and `content`, the hash of its samples; `{cols, rows, samples}`): its samples are too many for a command, the host hands them over (`terrain.import`, which names and feeds it in one go) and until then there is no ground; keys of the other kinds are refused (`cols` and `rows` are shared by `grid` and `heightmap`); entities are not moved; `material` is the name of a material of the world's `materials` the ground is made of (the ground stops every round, and bounces one off at a grazing angle when the material says so: `design/ballistics.md`): left out keeps what it was, null clears it, and the answer names it when the ground has one |
| `terrain.clear` | `{}` | `null`; no ground (the layers, paint rules and edits go with it) |
| `terrain.sculpt` | `{op, center?, radius_m?, strength_m?, strength?, falloff? = 0.5, height_m?, iterations? = 1, from?, to?, width_m?, from_height_m?, to_height_m?, feature_m? = 8, seed?}` | `{index, edit, edits, tiles_rebuilt, tiles_total, tiles, min_height_m, max_height_m}`; appends one edit: `raise`/`lower` (`center`, `radius_m`, `strength_m`), `flatten` (`height_m`, else the ground's at the centre), `smooth` (`strength`, `iterations`), `ramp` (`from`, `to`, `width_m`, end heights else the ground's), `noise` (`strength_m`, `feature_m`, `seed`); an op's foreign keys are refused; the ground is rebuilt in the tiles it touches; works on a running world |
| `terrain.paint` | `{layer, center, radius_m, strength? = 1, falloff? = 0.5}` | as `terrain.sculpt`; appends a paint edit that moves the layer weights towards `layer` (one of `terrain.layers`) |
| `terrain.layers` | `{layers}` | `{layers, tiles_rebuilt, ...}`; sets the painted layers `[{name, color, roughness?}]`, at most 8, the first under everything; a layer still painted or ruled cannot go; `[]` back to shading by slope |
| `terrain.paint_rule` | `{layer, slope_min_deg?, slope_max_deg?, height_min_m?, height_max_m?}` | `{index, rule, paint_rules, ...}`; appends an automatic rule (soft edges of 4 degrees, 4 m), applied before the paint edits |
| `terrain.remove_paint_rule` | `{index}` | `{removed, paint_rules, ...}` |
| `terrain.edits` | `{}` | `{size_m, cell_m, source, layers, paint_rules, edits: [{index, op, ...}], ops, tiles, samples}`; the terrain recipe in full |
| `terrain.bake` | `{}` | `{source_before, cols, rows, content, cell_m, edits_baked, edits_kept, edits, tiles, tiles_changed, samples, samples_differing, max_difference_m, min_height_m, max_height_m, undo}`; the ground as it is becomes the terrain's heightmap (one sample per node of the height field) and the height edits go; paint stays; the same ground at every sample; one undo step, none on a running world; `project.save` writes the tiles that changed |
| `terrain.remove_edit` | `{index}` | `{removed, edits, tiles_rebuilt, ...}`; later edits move up one; works on a running world |
| `environment.set` | `{time_of_day_h?, day_of_year?, latitude_deg?, date?, longitude_deg?, utc_offset_h?, time_scale?, wind_direction_deg?, wind_speed_mps?, cloud_cover?, mist?, rain?, temperature_c?, sea_level_m?, exposure?}` | `{environment: {time_of_day_h, day_of_year, latitude_deg, date, longitude_deg, utc_offset_h, time_scale, wind_direction_deg, wind_speed_mps, cloud_cover, mist, rain, temperature_c, sea_level_m, exposure}, sun: {azimuth_deg, elevation_deg}, moon: {azimuth_deg, elevation_deg, direction, above_horizon, illuminated, waxing, phase_angle_deg}, sidereal_deg}`; only the fields given change; `date` is a Gregorian date `YYYY-MM-DD` (0001 to 9999; null clears it) and gives the world a clock that runs while it plays (`clock.set`, *design/clock.md*): the date rolls over at midnight, `day_of_year` is then what the date gives, and the sun (exact to 0.01 degree), the moon (0.2 degree; `illuminated` is the lit fraction of the disc, `waxing` whether it grows, `phase_angle_deg` the angle sun-moon-earth) and `sidereal_deg` (the local sidereal time, the right ascension on the meridian) follow from the date, `time_of_day_h` (the clock time of the time zone `utc_offset_h`, -12 to 14 hours ahead of UTC), `latitude_deg` and `longitude_deg` (-180 to 180, east positive); without a date the sun is the simple one of the day of the year and the local solar time, as before; `time_scale` (0 to 3600) is game seconds per real second while the world plays: 1 the default, 0 freezes the clock, and a world without a date runs its clock only when this is not 1 (its time of day then moves, no date rolls over); `temperature_c` (at world y = 0, default 15) and `sea_level_m` (the height of y = 0 above sea level, default 0) give the air density projectiles fly through; `exposure` is the exposure compensation of the window and of every picture in stops on top of the automatic exposure (which follows the sun), -8 to 8: +1 one stop brighter, -1 one stop darker; 0 (the default) is the automatic exposure alone, and a world at 0 writes no `exposure` |
| `clock.set` | `{date?, time_of_day_h?, time_scale?}` | `{clock: {date, time_of_day_h, time_scale}, sun: {azimuth_deg, elevation_deg}, moon: {azimuth_deg, elevation_deg, direction, above_horizon, illuminated, waxing, phase_angle_deg}, sidereal_deg}`; sets the clock of the world, on the document or, while playing, on the running world (the clock then runs on from the time given: the game master's move for `design/clock.md`); only the fields given change, at least one is needed; `date` is `YYYY-MM-DD` (null clears it) and `day_of_year` follows it; `time_of_day_h` is the local time (at least 0 and below 24) and `time_scale` the game seconds per real second while the world plays (0 to 3600; 0 freezes) |
| `sound.set` | `{enabled? = true, threshold_db?, air_db_per_km?, solid_db?, impact_db?, stride_m?, walk_db?, run_db?, crouch_db?, prone_db?}` | `{sound: {threshold_db, air_db_per_km, solid_db, footstep: {stride_m, walk_db, run_db, crouch_db, prone_db}, impact_db} \| null}`; gives the world sound settings and changes the fields given: from then on a sound is heard where its level at the ear is above `threshold_db` (40 by default, a quiet night): a shot is the launcher's `sound_db` at 1 m (else 160) less what its mounts silence, a step is `walk_db` to `run_db` by a standing character's speed, `crouch_db` crouched, `prone_db` prone, every `stride_m` of the way on the ground, an impact `impact_db`; the air takes `air_db_per_km` (10) and each solid between `solid_db` (6: a wall costs what a doubling of the distance does). `enabled: false` takes the settings away: a shot is then heard within its launcher's `sound_range_m` and nothing else sounds, as in a world that never had them; refused together with other parameters. A world that never had them is given the defaults by any other call. While playing it acts on the running world at once (`design/sound.md`) |

### Entities

| Command | Params | Result |
|---|---|---|
| `entity.add` | `{name? = "", position?, at?, offset_m?, rotation_y_deg? = 0, pitch_deg? = 0, roll_deg? = 0, scale? = 1, span?, layer?, components? = []}` | `{id, position, span?}`; give `position` (`[x, y, z]`), or `at` (`[x, z]`, the base on the ground, `offset_m` above it), or `span` (`{from: [x, z], to: [x, z], offset_m? = 0, length_m?}`: a deck between two ground points, level with its base on the higher end's ground plus `offset_m`, facing from `from` to `to`, scaled so that its length along its forward axis spans the ends; the length is `length_m`, else the box's along z, a cylinder's or a sphere's diameter; the answer's `span` is `{from, to, length_m, scale, ends: [{point, ground_m, gap_m}, {…}]}`, where each end stands and how far above its ground), never two of them, and `span` sets the scale and the turn itself (it stretches the length only: `scale` `[1, 1, n]`); `scale` is one number or `[x, y, z]` along the entity's own axes, which a prefab's children take in the instance's frame; `pitch_deg` and `roll_deg` (-180 to 180) tilt it after the yaw, in this order: the yaw about +Y, then the pitch about its own +X (positive raises its front), then the roll about its own +Z (positive tips its top to its left); a shape, a model with its attachments, a plant, a cable's points and a decal are drawn and met turned, and a prefab's children follow it, while a road, a water surface and a zone follow the yaw only and a character is upright (a tilt on one is an error naming the field); `layer` is a plain name (1 to 64 letters, digits, `-`, `_`; in a project the file `layers/<layer>.json`), `""` or left out the world's default layer |
| `entity.set` | `{id, name?, position?, at?, offset_m?, rotation_y_deg?, pitch_deg?, roll_deg?, scale?, visible?, layer?}` | `{id, position}`; only the fields given change; the entities that belong to it (a prefab's children) move, turn and scale with it, and go to the same `layer` (`""`: the default layer); `at` with `offset_m` stands the base that high over the ground; `visible` shows or hides what the entity shows: its model when it has one (with its attachments; a shape beside a model is a collision helper and is left as it is), else its shape (what is hidden is drawn nowhere and still collides; an error with neither) |
| `entity.remove` | `{id}` | `null`; removes the entities that belong to it too (a prefab's children); the ids are never handed out again |
| `entity.remove_many` | `{ids}` | `{removed}`; every entity of `ids` and the entities that belong to them go: an id or a name that no entity has is an error naming it (at most ten ids), and nothing goes; one undo step, checked once, for a layer, a selection or a generated set (1 to 1000000 of them) |
| `entity.set_component` | `{id, component}` | `null`; adds a component or replaces the one of its type |
| `body.add` | `{entity, mass_kg?, friction?, restitution?}` | `{entity, body: {mass_kg, friction, restitution}}` (a field at its default is null); makes the entity a rigid body: it gets the `body` component, so while a simulation runs the physics moves its `shape` (a box, a cylinder or a sphere) or, without one, its `model`'s bounding box, and every tick its position and three angles are written back into the entity; a field left out keeps what the component had, else its default (the mass of the shape's volume at 500 kg/m3, friction 0.5, no bounce); refused for a character, a prefab's child, an entity with children (they would not follow the physics), and an entity with neither a `shape` nor a `model`; on the running world the body is made between two ticks and moves from the next |
| `body.remove` | `{entity}` | `{entity, removed}`; takes the `body` component off the entity: the physics no longer moves it and it keeps the pose it has; `removed` is false for an entity that is not a body |
| `entity.remove_component` | `{id, type}` | `null`; `type` is a component type (`component.list`) |
| `entity.snap_to_ground` | `{id?}` | `{moved, skipped}`; one entity, or all when `id` is left out |
| `road.add` | `{points, name? = "", width_m? = 6, widths_m? = [], color? = [0.05, 0.05, 0.055], lift_m? = 0.03, ends? = "round", tier? = "auto", layer?, retier_all? = false, material?, wear?, flatten?}` | `{id, tier, length_m, position}`; a road: an entity at the first point with a `road` component; `points` `[[x, z], ...]` in world metres (2 to 4096, consecutive ones at least 0.01 m apart), kept as offsets in the entity's frame; its surface is draped on the terrain's triangles `lift_m` above them, drawn, and hit by `query.raycast` and `query.line_of_sight` with the road's id; `material` is `{base?, normal?, repeat_m?, tint?}` (images of the pack's assets on the surface, in tiles, with a tint: the component's `material`; `asset.import` adds an image) and `wear` is `{strength, scale_m}` (the component's `wear`); `tier` 0 to 7 or `"auto"` (the lowest tier no overlapping road uses; each tier 0.01 m higher, so overlapping roads are never coplanar); `retier_all` gives every road its tier again in id order afterwards; `flatten` is `{shoulder_m, max_cut_m?}` (the component's `flatten`: the ground takes the height of the centre line across the road's width, smoothed along the road, and blends back to the terrain over `shoulder_m` metres; `max_cut_m` caps how far the ground moves; the surface, the simulation and the queries stand on that ground; where two such roads meet the higher tier wins); characters walk on the terrain beneath it |
| `water.add` | `{name? = "", level_m? = 0, outline?, layer?}` | `{id, level_m, area_m2, position}`; water: an entity with a `water` component standing at the outline's centre on the surface, `level_m` high in the world, over `outline` (`[[x, z], ...]` in world metres, 3 to 64 points; left out or `[]`: everywhere, the sea). A character whose feet are under the surface wades, slower by the depth (its full speed up to 0.5 m, 0.4 of it from 1.5 m), and deeper water is refused; rays and projectiles pass through it. The renderer draws one water surface (everywhere, else the largest area) and names the others in `problems` (`design/water.md`) |
| `attachment.list` | `{entity?}` | `{entities: [{entity, name, asset, sockets: [names], hidden: [names], under_joint: {socket: joint}, attachments: [{path: [socket, ...], socket, asset, scale, draw_distance: "own" \| "root", position, rotation: [x, y, z, w], world_scale: [x, y, z] \| null, sockets: [names], hidden: [names], under_joint: {socket: joint}, hides: [names], covers: [names], attachments: [...]}]}]}`; the mount trees of the world shown (the running world while playing), of one entity (answered with an empty `attachments` when nothing is mounted on it) or of every entity with a model and attachments: each attachment with its `path` (the chain of socket names from the entity's model), its model, its scale, how far it is drawn (`draw_distance`: `own`, its own draw distance, or `root`, as far as the entity's own model), where it landed (`rotation` is the entity's yaw and the sockets' turns; `world_scale` is `null` when the entity is scaled per axis and a socket of the chain turns by another angle than a right angle: its frame is skewed then, and has no single scale along its own axes), the sockets its own model has and what is mounted on those, and `under_joint` which of that model's sockets lie under a joint of its skeleton, by socket with the joint's name (`asset.list` shows the skeleton; nothing follows the joint yet, `design/characters.md`); `hides` is what the mount hides on the model it is mounted on (the names its socket declares: not drawn at any level of detail while it is mounted, drawn again once it comes off), `covers` the other sockets of that model the mount covers while it is mounted (its socket's declaration: `attachment.add` refuses on those) and `hidden` the nodes hidden on that model now (the entity's entry: on its own model). Without `entity`, an entity with a model but no attachments is not listed |
| `attachment.add` | `{entity, path? = [], socket, asset, scale? = 1, draw_distance? = "own", silences_db?}` | `{entity, path: [socket, ...], socket, asset, scale, draw_distance, silences_db?, position, rotation: [x, y, z, w], world_scale: [x, y, z] \| null, hides: [names], covers: [names]}`; mounts a model on the socket `socket` of the attachment at `path` (the entity's own model when `path` is empty; at most 8 names, and nothing mounts on the deepest): `position`, `rotation` and `world_scale` say where it landed (as `attachment.list` gives them), and `hides` the nodes of the model it is mounted on that are not drawn from now on (its socket's declaration; `asset.list` shows what each socket declares, and they are drawn again once the mount comes off), and `covers` the other sockets of that model the mount covers while it is mounted (its socket's declaration too). The socket must be one the parent's model has (a glTF node `socket_<name>`; the error lists the sockets) and free (swap a mounted one with attachment.set), and not covered: refused, naming the mount that is in the way and its path, when a mount already sits on a socket that declares it covers this one or on one this one covers (a carry handle over the whole top rail; `design/attachments.md`, *What a mount covers*); `socket` is the part after `socket_` (`rail_top`) or the node's own name (`socket_rail_top`), and so is every name of a `path`, here and in attachment.set and attachment.remove; the sockets of an asset the host did not measure (a world opened alone, without its pack, or a model no open pack provides) are an error saying so, the sentence attachment.set gives when it refuses such a model. A mount tree is at most 8 levels deep and an entity carries at most 64 attachments. `draw_distance` says how far it is drawn: `own` (its file's, else the rule from its size, never beyond its root's) or `root`, as far as the entity's own model (a vehicle's weapon mount); anything else is refused, naming the parameter. It changes level where the entity's own model does either way |
| `attachment.set` | `{entity, path, asset, scale?, draw_distance?, silences_db?}` | the same shape as `attachment.add`; swaps the model (and the scale, the draw distance and the silencing, when given) of the attachment at `path`; what it holds on its own sockets stays, so the new model must have their sockets: refused, naming the sockets it lacks and listing those it has, when it has them not, and when its sockets were not measured |
| `attachment.remove` | `{entity, path, cascade? = false}` | `{entity, path, removed}`; takes the attachment at `path` off its socket. Refused while it holds attachments of its own (remove those first), unless `cascade` takes them along: `removed` counts them all |
| `water.set` | `{id, level_m?, outline?}` | `{id, level_m, area_m2, position}`; only the fields given change: `level_m` moves the surface (and the entity's height), `outline` (world metres) is kept in the entity's frame; an entity without water gets some (then `outline` is required: `[]` for everywhere). Remove water with `entity.remove` or `entity.remove_component {type: "water"}` |
| `road.set` | `{id, points?, width_m?, widths_m?, color?, lift_m?, ends?, tier?, retier_all? = false, material?, wear?, flatten?}` | `{id, tier, length_m, position, changed_tiers?}`; only the fields given change (`widths_m: []`: one width again; `material: null`, `wear: null` and `flatten: null` remove them, a `material` or `flatten` replaces the whole of the old one; the ground is rebuilt where a flattening road changed); new `points` (world metres) are kept in the entity's frame, the entity stays; an entity without a road gets one (then `points` is required); the tier stays unless `tier` is given (`"auto"` picks it again). Remove a road with `entity.remove` or `entity.remove_component {type: "road"}` |
| `prefab.add` | `{id, name? = "", components? = [], children? = []}` | `{id}`; an entity described once to place many times; `children` (at most 64) are `[{name? = "", offset? = [0, 0, 0], rotation_y_deg? = 0, prefab?, components? = []}]`, placed relative to each instance (`prefab`: the child is an instance of that prefab, its `components` its overrides; 8 levels at most, never a loop); the file does not store children, it places them again from the prefab and writes only changed or removed ones on their instance (`offset` in metres in its frame: -Z its forward, +X its right); the id must be new |
| `prefab.set` | `{id, name?, components?, children?}` | `{id, instances: [ids]}`; only the fields given change, each as a whole; every instance keeps its overrides and takes the rest from the new prefab; its children follow the same rule, recognised by name (by index when names repeat): an edited child keeps its edits, a child the prefab lost is removed unless edited or with entities of its own below, a child it gained is placed in every instance, a removed child stays removed |
| `prefab.remove` | `{id}` | `null`; refused while entities are placed from it, naming them |
| `prefab.spawn` | `{prefab, position?, at?, offset_m?, rotation_y_deg? = 0, pitch_deg? = 0, roll_deg? = 0, scale? = 1, span?, name?, layer?, overrides? = []}` | `{id, children: [ids], position, span?}`; the instance and its children go to `layer` (left out: the default layer); an entity with `prefab` set, whose components are the prefab's with `overrides` replacing those of the same type (or adding a type the prefab lacks), and one entity per child with the instance as `parent`; refused, placing nothing, when the instance would have a `body` above children (the prefab's or an `overrides`'), as a `body` on an entity with children is; `name` defaults to the prefab's; works on a running world too; the instance and its children stand at the instance's `scale`; `span` places a deck between two ground points as for `entity.add`, its length measured from the prefab's children (shapes, and models whose asset has bounds, nested and turned ones included) when `length_m` is left out |
| `entity.scatter` | `{count, components, seed?, name? = "", layer?, center?, radius_m?, exclude? = [], min_distance_m? = 0, max_slope_deg? = 90, scale_range? = [1, 1], random_rotation? = true, rotation_range? = [0, 360], align? = "up", max_tilt_deg? = 30, align_strength? = 1, vary_seed? = true}` | `{placed, requested, first_id, last_id}`; up to `count` (1 to 5000) copies of the template `components` on the terrain's ground, in a circle (`center` `[x, z]` and `radius_m`) or over the whole terrain, skipping points steeper than `max_slope_deg`, inside a circle of `exclude` (`[{center: [x, z], radius_m}]`, at most 256) or closer than `min_distance_m`; names get a number from 1 (`Oak 1`, `Oak 2`, ...); every copy belongs to `layer` as an entity of `entity.add` does (left out or `""`: the world's default layer); each copy is turned about +Y by an angle drawn evenly from `rotation_range` (`[min, max]` degrees within a full turn either way, taken into [0, 360); only with `random_rotation`, false faces them all north) and stands upright, or with `align` `"slope"` leans to the normal of the ground it stands on: at most `max_tilt_deg` (0 to 90; on steeper ground it leans that many degrees, straight downhill) times `align_strength` (0 to 1: 0 upright, 1 flush on the ground), its yaw being a turn about its own up, so on a slope `rotation_y_deg` is not the number drawn from `rotation_range`; on flat ground such a copy is upright, to the bit. Not for a template with a `character` (it stands upright); the two limits go only with `"slope"`; each plant its own seed with `vary_seed`; the same parameters give the same entities; one undo step |

Components, as in the file format (fields left out take their defaults):
`{"type": "shape", "kind": "box" | "sphere" | "cylinder", "size": [x, y, z], "color": [r, g, b], "solid": true, "visible": true}` (`visible: false` is a collision helper inside a model: drawn nowhere, still colliding and hit by rays; written only when false),
`{"type": "plant", "species", "seed", "growth"}` (a species of the plant library, growth 0 to 1),
`{"type": "character", "height_m", "radius_m", "eye_height_m", "walk_speed_mps", "run_speed_mps", "jump_speed_mps", "max_slope_deg"}`,
`{"type": "zone", "shape": "circle" | "box", "radius_m", "size": [x, z], "height_m"}`,
`{"type": "interactable", "reach_m", "prompt"}`,
`{"type": "light", "color": [r, g, b], "intensity_cd", "range_m", "on"}`,
`{"type": "tags", "tags": ["..."]}`,
`{"type": "launcher", "muzzle_velocity_mps", "mass_kg", "ballistic_coefficient", "dispersion_mrad", "rate_s", "magazine", "reload_s", "damage_per_joule", "muzzle_height_m", "max_flight_s", "sound_range_m", "sight_height_m"?, "zero_m"?, "diameter_mm"?, "penetrator"?, "tissue_depth_m"?, "sound_db"?, "fragmentation"?: {"reliable_above_mps", "none_below_mps", "after_depth_m", "fragments", "point_share", "spread_m", "fragment_depth_m"}}` (the ballistic coefficient is G7, in kg/m2: the usual lb/in2 figure times 895.2; `sound_range_m` is how far a shot is heard in a world without `sound` settings and `sound_db` its level at 1 m in one with them, 0 to 200, else 160; `silences_db` on a mount takes off the latter; `sight_height_m` is the height of the sight line over the bore, 0 to 1 m: the shot leaves that far below the point the launcher aims from, a character's eyes; `zero_m` is the far zero, above 0 and at most 2000 m: the range at which the shot crosses the sight line again in still standard air, reached by raising the bore over the look by an elevation solved once per launcher; each on its own, written only when set, and left out the shot is as it always was; `design/ballistics.md`, *The sight*; `diameter_mm` is the round's front and `penetrator` how well it gets through hard materials: a round with them goes through what its energy lets it and bounces off a grazing surface, written only when set; `design/ballistics.md`, *Materials*; `tissue_depth_m` is how far it goes through a body before it stops (0.25 a 5.56 with a steel tip, 0.60 a steel-core 7.62x39): with it the round goes through a limb or a body and on into what is behind, without it it stops in the first zone of a body it enters; written only when set; *Bodies*; `fragmentation` says the round breaks up in a body (written only when set): `reliable_above_mps` and `none_below_mps` are the speeds at its entry into the body from where on it always breaks and below which it never does (the chance rises linearly between the two), `after_depth_m` how much tissue it goes through first, `fragments` how many pieces its base becomes (1 to 16), `point_share` the share of its energy the point keeps (above 0 and below 1), `spread_m` how far from its path the fragments end up at the end of their way and `fragment_depth_m` how far a fragment goes through tissue; the fragments stay in the body and the point goes on; a `fragment` event says where; a bad value names its field; design/ballistics.md, *Bodies*),
`{"type": "health", "max", "current", "armor", "blood_volume_ml"?, "bleed_down_share"?}` (the blood a character with hit zones loses through its wounds: how much it has, 5000 mL left out, and the share of it, 0.35 left out, it loses before it goes down; each written only when set; `design/ballistics.md`, *Bleeding*),
`{"type": "material", "material"}` (what the entity's surfaces are made of where a projectile meets them: its shape and its model's collider, each part of the asset that names none in `extras.gamecraft.material`; `material` names an entry of the world's `materials` table, which must exist; on an entity without a shape or a model it does nothing; `design/ballistics.md`, *Materials*),
`{"type": "behaviour", "mode": "idle" | "patrol" | "guard", "route": [[x, z], ...], "path"?: "straight" | "nav", "team", "view_range_m", "fov_deg", "engage_range_m", "aim_error_mrad", "reaction_s", "search_s"}` (`path` is how the character walks to the points of its route, and towards what moves when it fights, searches or returns: `straight`, the default and left out of the file, or `nav`, over the navigation mesh; `design/navigation.md`),
`{"type": "road", "points": [[x, z], ...], "width_m", "widths_m": [...], "color": [r, g, b], "lift_m", "tier", "ends": "round" | "flat", "material"?: {"base"?: path, "normal"?: path, "repeat_m"?: [along, across], "tint"?: [r, g, b]}, "wear"?: {"strength", "scale_m"}, "flatten"?: {"shoulder_m", "max_cut_m"?}}` (points are offsets from the entity's position, turned by its yaw and times its scale; `entity.add` and `entity.set_component` take the tier as given, `road.add` picks a free one; `material` puts a colour image and a normal map, each an asset inside a pack's `assets/` folder (PNG or JPEG; a texture of the store `textures/<hash>.<ext>` does too), on the surface in tiles of `repeat_m` metres (0.05 to 1000; left out `[4, the road's width]`, so one tile spans the road and the image's edge lines lie at its edges), multiplied by `tint` (linear, default `[1, 1, 1]`); without a base image the road's `color` is the surface, tinted; `wear` darkens and smooths two bands a quarter of the width from each edge, patchy on the scale of `scale_m` (0.05 to 1000), strongest at `strength` (0 to 1), repeating with the image's tile; a road with neither keeps the flat colour it always had; `flatten` levels the ground under the road: `shoulder_m` (0 to 1000) is how far beyond each edge the ground blends back to the terrain, `max_cut_m` (0 to 1000, left out: no limit) the most the ground may be raised or lowered, and the ground takes the height of the centre line, read every 4 m and smoothed along the road, applied from the lower tier to the higher where such roads meet; a road without it is not written; the texture runs on along the centre line and across from edge to edge, and steps only on the inside of a bend, where two segments overlap),
`{"type": "water", "level_m"?, "outline"?: [[x, z], ...]}` (an area of water at one level, or everywhere without an outline; `level_m` is above the entity's position and `outline` in its frame; `water.add` takes a world height and world points; `design/water.md`),
`{"type": "cable", "from_entity"?, "from", "to_entity"?, "to", "sag_m", "radius_m", "color"}` (a thin tube hanging between two points: each end is an entity's position plus the offset in its frame, an entity left out being the cable's own; it hangs `sag_m` below the line between the ends, follows an end's entity that moves, collides with nothing and is hit by no ray; an end's entity that is not in the world is kept, not drawn, and named in `problems`; `design/cables.md`),
`{"type": "model", "asset", "scale"?, "solid"?, "collider"?: "box" | "mesh" | "none", "visible"?, "lod_distances_m"?, "draw_distance_m"?, "emissive"?: {"color": [r, g, b], "strength": number}, "attachments"?: [{socket, asset, scale?, draw_distance?: "root", silences_db?, attachments?: [...]}]}` (a model's `attachments` are models mounted on its sockets, each with what is mounted on its own: a tree readably nested, written only when there is one; `draw_distance` is written only when it is `root`, drawn as far as the entity's own model; `attachment.add` builds it; `design/attachments.md`; `visible: false` hides the model with its attachments, drawn nowhere while it still collides, written only when false; `emissive`, written only when set, makes every material of that one entity glow with the colour and strength, in place of the asset's: `design/projects.md`, *Emissive*).
`{"type": "camera", "fov_y_deg"?, "pitch_deg"?, "exposure"?}` (a fixed camera on the entity's position, looking where the entity faces, tilted by `pitch_deg` in degrees: `view.render` takes a picture from it with `camera: {entity}`; `exposure` in stops is kept and listed until pictures take one; `entity.find` with `component: "camera"` lists the world's cameras; a camera entity carries nothing drawn, since what stands at its position is in front of its lens),
`{"type": "body", "mass_kg"?, "friction"?, "restitution"?}` (a rigid body: while a simulation runs the physics moves the entity's `shape`, or without one its `model`'s bounding box, and every tick its position and three angles are written back into the entity; `mass_kg` is 0.001 to 1e9 kilograms and left out the shape's volume at 500 kg/m3, `friction` 0 to 2 and left out 0.5, `restitution` 0 to 1 and left out 0; each written only when set; not on a character, which stands upright, nor on a prefab's child, nor on an entity with children; `design/physics.md`),
`{"type": "decal", "image", "size_m": [w, h], "offset"?: [x, y, z], "normal"?: [x, y, z], "rotation_deg"?, "tint"?: [r, g, b], "opacity"?, "blend"?: "alpha" | "cutout"}` (a flat image on a surface: a stain, a poster, a bullet pock; `image` is an asset of the pack with its licence record, `decals/dirt.png`, not one of the texture store; `size_m` in metres before the entity's scale; `offset` is in the entity's frame, turned by its yaw and times its scale; `normal` is the side it faces in the entity's frame, `[0, 1, 0]` on the ground, `[0, 0, 1]` on a wall facing +Z; `rotation_deg` turns the image about the normal, right-handed; `tint` is linear RGB, `opacity` 0 to 1; it follows its entity, is drawn until 200 m away, and collides with nothing: no ray, line of sight or projectile hits it and nothing stands on it; fields left out take their defaults and are not written; `decisions.md`, *Decals are a component*).

### Playing

| Command | Params | Result |
|---|---|---|
| `sim.start` | `{}` | `{tick: 0, hash, characters: [ids], bodies: [ids], problems, events, fired}`; plays a copy of the document; the entities with a `body` component become its rigid bodies; `problems` is a list of sentences for what could not be done (a body whose model has no bounds yet, a solid beyond the physics world's cap), each said once; the `start` triggers run; refused while the terrain names a heightmap that has no samples yet (there is no ground to stand on) |
| `sim.input` | `{entity, forward?, right?, yaw_deg?, face?, face_entity?, run?, jump?, interact?, pitch_deg?, fire?, aiming?, stance?, stance_adjust?, lean?, lean_adjust?, head_yaw_deg?, head_pitch_deg?, pace?, pace_adjust?, vault?}` | `{entity, forward, right, yaw_deg, pitch_deg, run, jump, interact, fire, aiming, face, face_entity, face_pitch, stance, stance_height, stance_adjust, lean, lean_adjust, head_yaw_deg, head_pitch_deg, vault, pace, pace_adjust}`: the stored input; it holds until replaced, fields left out keep their value; one of `yaw_deg`, `face` (`[x, z]`) and `face_entity`; `face` and `face_entity` are held: every tick, before anybody moves, the character turns towards the point or the entity (a character's chest), and with `face_entity` and a launcher also aims the pitch at it, allowing for the drop in a vacuum from the bore, less the elevation of the launcher's zero (`face_pitch`; a `pitch_deg` given takes the pitch back); `yaw_deg` replaces a held facing, `face: null` or `face_entity: null` clears it; `interact` held interacts once, when it turns true; `pitch_deg` (-89 to 89) is where the character aims; `fire` held fires its launcher every `rate_s`; `aiming` held aims down the sights: the shots disperse over a quarter of the cone its posture and motion leave (`design/held-weapon.md`), and a first-person view draws what the character holds up to its eye; the posture (`design/stance.md`) goes where `stance` (`"stand"`, `"crouch"` or `"prone"`: the notch it is asked for by name), `stance_adjust` (-1, 0 or 1: one notch a tick while set, nine notches from prone flat to standing tall), `lean` (-1 left to 1 right), `lean_adjust` (-1, 0 or 1: held, leans on from `lean`; let go and it returns to `lean`), `head_yaw_deg` (free look, -100 to 100 standing or crouched, -60 to 60 prone) and `head_pitch_deg` (-89 to 89) ask, at its own pace (a crouch in 0.38 s, the ground in 1.15 s, a lean in 0.25 s): the eye, the muzzle, the hit volume, the speed (crouched 0.6 of the walk, prone 0.25, neither runs nor jumps) and the steadiness of its shots follow; the walking pace (`design/stance.md`, *The pace*) is `pace` (a share of the walking speed, 0.25 to 1; 1 is the whole walk, the default) and `pace_adjust` (-1, 0 or 1: one step of the ladder a tick while set, as far as its ends): the speed is the walk times the stance's share times the pace, `run` overrides the pace while held, and the pace stays until replaced; a lean and a rise stop where the eye would come within 12 cm of a solid or the ground; `jump` while the stance asked for is crouched or prone asks for standing tall instead and does not jump; a character whose leg bone a round broke stays prone however it is asked to stand (its `limbs` in `sim.state` say `broken`; `design/stance.md`); `vault` true is a press: the character vaults over the obstacle along its facing or climbs onto it in 0.6 to 1.2 s, the tick that tries it clears the field, and while it lasts nothing fires (`design/vault.md`); a character with a behaviour is taken over until `sim.release`; a character that is down takes no input |
| `sim.fire` | `{entity, yaw_deg?, pitch_deg?}` | `{entity, projectile, magazine: {left, shots, ready_in_s, reloading}}`; fires the entity's launcher now (anything with a `launcher`, a character too); `yaw_deg` defaults to its rotation, `pitch_deg` (-90 to 90) to a character's input pitch, else 0; both are the sight line's: the shot leaves the bore, `sight_height_m` below the aim point when the launcher has a sight, raised over them by the elevation of its zero (`design/ballistics.md`, *The sight*); refused while the launcher is not ready (it says how long to wait) or the entity is down |
| `sim.release` | `{entity}` | `{entity, released, behaviour}`; hands a character an agent took over back to its behaviour |
| `sim.listen` | `{at?}` | `{at, tick}`; puts the host's ear at `at` `[x, y, z]`: a listener without a body that hears, as a character there would, what reaches it in a world with `sound` settings, in `heard` events without a `who` (a shot's `blast` with its `distance_band`, a round's `crack` with its `miss_m`, steps and impacts, each with the tick it arrives); `at: null` or left out takes the ear away. The ear is nobody's: nothing sounds from it, no behaviour acts on what it hears, no `heard` trigger fires for it, and it is in no state hash and no journal. The window uses it while it follows nobody (`design/sound.md`, *When it reaches the ear*) |
| `body.set_velocity` | `{entity, velocity_mps?, angular_velocity_dps?}` | `{entity, body: {id, name, position, rotation_y_deg, pitch_deg, roll_deg, velocity_mps, angular_velocity_dps, sleeping}}`; gives the rigid body of the entity another velocity between two ticks (metres per second, degrees per second, on the world axes); it moves with it from the next tick and wakes; a field left out keeps its value; refused beyond 400 m/s or 2700 deg/s (a quarter turn in a tick), and for an entity without a body; `body` is null when the entity is not a body of the running simulation |
| `body.impulse` | `{entity, impulse_ns?, torque_nms?, at?}` | `{entity, body: {id, name, position, rotation_y_deg, pitch_deg, roll_deg, velocity_mps, angular_velocity_dps, sleeping}}`; gives the rigid body of the entity an impulse between two ticks: its velocity changes at once (newton-seconds over the mass) and it moves from the next tick; `torque_nms` spins it (newton-metres-seconds); `at`, a world point in metres, makes a push off the centre of mass turn it as well; give at least one of the two; refused when it would make the body faster than 400 m/s or turn it quicker than 2700 deg/s, beyond 1e9 on an axis, and for an entity without a body |
| `body.teleport` | `{entity, position?, yaw_deg?, pitch_deg?, roll_deg?}` | `{entity, body: {id, name, position, rotation_y_deg, pitch_deg, roll_deg, velocity_mps, angular_velocity_dps, sleeping}}`; puts the rigid body of the entity somewhere else at once, between two ticks: its base at `position`, turned by the entity's angles (yaw about +Y, then pitch about its own +X, then roll about its own +Z; the tilts -180 to 180); each left out stays as it is; its velocity stays and it wakes; the entity's pose is written now; give at least one |
| `sim.step` | `{ticks? = 1, seconds?, hash? = true}` | `{tick, time_s, hash?, characters: [{id, name, position, rotation_y_deg, pitch_deg, roll_deg (both always 0: a character stands upright), velocity, grounded, water_depth_m, health, behaviour, magazine, stance, stance_height, lean, head_yaw_deg, head_pitch_deg, eye, pace}], projectiles: [{id, shooter, position, velocity, speed_mps, age_s}], shots: [{entity, tick, at_s, point, shot: [fire?, reload?, dry?]}], events: [{tick, event, ...}], fired: [{trigger, tick, event, ok, error?}]}`; whole ticks of 1/60 s, at most 36000 per call; the triggers run after each tick; refused while the terrain names a heightmap that has no samples yet (there is no ground to stand on); `shots` are what the launchers did in the steps, at most the latest shot of each (`fire` with the `reload` it starts when it empties the magazine) or else its pull on an empty magazine (`dry`), for the picture only: never hashed; at most 1000 events and 1000 fired listed (`events_omitted`, `fired_omitted` count the rest); `health` is `{max, current, armor, down}`, `behaviour` `{state, target?, wait_s?, point?, left_s?, waypoint, taken_over}` and `magazine` `{left, shots, ready_in_s, reloading}`, each null without the component, and `stance` (`"stand"`, `"crouch"`, `"prone"`), `stance_height` (0 to 1), `lean`, `head_yaw_deg`, `head_pitch_deg` and `eye` (`[x, y, z]`, where its eyes and muzzle are) say how it stands (`design/stance.md`), and `pace` (0.25 to 1, a share of the walking speed) how fast it walks; `limbs?` (`{arm_left, arm_right, leg_left, leg_right}`, 1 sound to 0 disabled, only while a limb is wounded), `down_at_tick?` (the tick a wound's clock will down the character in, only while one runs: a zone's clock or its bleeding) and `blood_lost_ml?` with `bleed_ml_per_min?` (what its bleeding wounds cost so far, to the end of the last tick, and how fast it bleeds; only while it bleeds) say what rounds did to it (`design/ballistics.md`, *Bodies* and *Bleeding*); `characters` come from the simulation's bodies, so the work follows the characters, not the entities; `hash: false` leaves `hash` out of the answer (the hash visits every entity that has health, which a window that steps every frame does not pay) |
| `sim.state` | `{for?, hash? = true}` | `{playing: false}` or `{playing: true, tick, time_s, hash?, characters: [...] (as `sim.step` lists them, `down_at_tick` while a wound's clock or a bleeding counts, `blood_lost_ml` and `bleed_ml_per_min` while it bleeds), bodies: [{id, name, position, rotation_y_deg, pitch_deg, roll_deg, velocity_mps, angular_velocity_dps, sleeping}], problems, problems_omitted?, projectiles: [...], inputs: [{entity, forward, right, yaw_deg, pitch_deg, run, jump, interact, fire, aiming, face, face_entity, face_pitch, stance, stance_height, stance_adjust, lean, lean_adjust, head_yaw_deg, head_pitch_deg, vault, pace, pace_adjust}], objectives, timers: [{id, duration_s, state, remaining_s}], messages: [{text, to, recipients, shown_at_s, until_s}], trigger_errors: [{trigger, tick, error}], clock: {date, time_of_day_h, time_scale}}`; the timers with how long they have left; the last 20 trigger errors; the clock of the running world, its date (`YYYY-MM-DD`, null without one), its time of day and the rate it runs at (`clock.set`: a world with a date, or a `time_scale` other than 1, has a clock that runs with the ticks, `design/clock.md`); with `for` (a character) only the messages that character sees, as its player would: those for everyone, for it, or for a tag it has; `hash: false` leaves `hash` out, as in `sim.step` |
| `sim.stop` | `{keep? = false}` | `{tick, kept}`; throws the running world away, or with `keep` makes it the document as one undo step; the journal stays readable until the next `sim.start` |
| `journal.get` | `{from_tick?, to_tick?, limit? = 1000}` | `{recording, world, entry_count, matched, entries: [{index, tick, command, params, end_tick?, hash}], final: {tick, hash} \| null, truncated}`; the journal of the running (or last) simulation: every world command, `sim.input`, `sim.fire`, `sim.release`, `message.show`, `timer.start`, `timer.stop`, the play commands of the rigid bodies (`body.set_velocity`, `body.impulse`, `body.teleport`) and `sim.step` sent from outside, with the tick it took effect at and the state hash after it (`end_tick` for a step); queries and the commands of triggers are not recorded; entries whose tick is in `from_tick..=to_tick`, at most `limit` (1 to 10000); before the first `sim.start` `recording: false` and no entries |

While a simulation runs, the World, Entities and Scenarios commands change the running world
(with the same checks) and leave the document alone; `hash` is the state hash, 16 hex digits.
The world's clock runs with the ticks where it has a date, or a `time_scale` other than 1
(`clock.set`, `environment.set`; `design/clock.md`): each tick moves the time of day by
`1/60 s * time_scale`, midnight rolls the date, `clock.set` moves the clock while playing, and
`sim.stop {keep: true}` makes the time it stopped at the document's. The state hash covers the
clock only where it runs, so every world made before the clock hashes as it did.
How a character stands, leans and looks is in `design/stance.md`: nine notches from prone to
standing tall, `stance_adjust` a notch a tick, a lean that goes back to `lean` when let go, and
a head that turns apart from the body (what it sees follows the head; the body and the muzzle do
not). The posture is simulation state, hashed only when it is not the default. The walking pace
is there too (*The pace*): `pace` is a share of the walking speed in steps of a quarter (the
whole walk by default) and `pace_adjust` a step a tick, hashed only when it is not the default.

What is audible is in `design/sound.md`: a world with `sound` settings (`sound.set`) hears every
sound by level at the ear (a shot, a step by speed and stance, an impact: spherical spreading,
the air's loss per kilometre, a loss per solid between, against `threshold_db`), a world without
them hears a shot within the launcher's `sound_range_m` as it always did. A character that hears
gets a `heard` event with the kind and the level, when the sound reaches its ear (`sim.listen`
puts an ear of the host's somewhere else); a behaviour that is not fighting searches towards
it; `sound.audible` lists at a point what the last 60 ticks left audible there.

What the launchers did in the steps is in `sim.step`'s `shots`: the window plays a weapon's
clips on them (a model's glTF node animations: `fire`, `reload`, `dry`), kicks what fired and
lights a muzzle flash; render-side only, so no hash moves (`design/animation.md`).

### Scenarios

| Command | Params | Result |
|---|---|---|
| `var.set` | `{name, value?, add?}` | `{name, value, previous}`; `value` a number, boolean or string, or `add` a number to a number variable (a missing one counts from 0); not both |
| `var.remove` | `{name}` | `{name, previous}` |
| `objective.add` | `{id, title, status? = "open", hidden? = false}` | `{id, title, status, hidden}`; `status` is `open`, `done` or `failed` |
| `objective.set` | `{id, title?, status?, hidden?}` | `{id, title, status, hidden}`; only the fields given change |
| `objective.remove` | `{id}` | `null` |
| `trigger.add` | `{id, when, if?, do, once? = true, enabled? = true}` | the trigger; every command of `do` is checked against its spec now (world commands, `message.show` and `timer.start` and `timer.stop` only; `$who` and `$target` only as the whole value of an entity parameter of an `enter`, `leave`, `interact`, `hit`, `down`, `wounded`, `bleeding`, `heard`, `penetrate`, `ricochet` or `vault` trigger); `if` is `{var, op, value}`, `{objective, status}` (`open`, `done` or `failed`), `{all: [...]}`, `{any: [...]}` or `{expr: "..."}`; an `if` of `{expr}` and an `{expr}` where a parameter takes a number, a boolean or any value are checked now as `expr.check` does |
| `trigger.set` | `{id, when?, if?, do?, once?, enabled?}` | the trigger; only the fields given change, then the whole trigger is checked again |
| `trigger.remove` | `{id}` | `null` |
| `message.show` | `{text, to?, seconds? = 5}` | `{text, to, recipients, shown_at_s, until_s}`; while playing only; `to` is a character (id or name) or `tag:<tag>` for every character with that tag (some character must have it), everyone when left out; `recipients` are the characters it reaches now (null for everyone); listed in `sim.state` until it expires; the window tells it only to the player it follows (what `sim.state {for}` lists for that character); inside a trigger `{var:name}` in `text` becomes the variable's value and `{who}` and `{target}` the names of the event's entities, when the step runs; a placeholder without a value stays as written and is reported once in `trigger_errors` |
| `timer.add` | `{id, duration_s}` | `{id, duration_s}`; adds a timer to the scenario, at the end of the list: a named countdown that `timer.start` starts while playing, giving a `timer` event each time it runs down to zero; on the running world too |
| `timer.remove` | `{id}` | `null`; a countdown it was running stops without an event |
| `timer.start` | `{id}` | `{id, state: "running", remaining_s, ends_at_s}`; starts the timer again from its whole `duration_s` (above 0 and at most 86400 s, rounded to whole ticks); a running timer starts over, an elapsed or stopped one runs again; its countdown is part of the state hash and of the journal, and is not kept by sim.stop; only while playing |
| `timer.stop` | `{id}` | `{id, state: "idle", remaining_s: null}`; the timer counts no longer and gives no event; stopping one that does not run changes nothing; a trigger may start and stop timers |
| `gm.order` | `{entity, order, route?, point?, formation?, spacing_m? = 3, facing_deg?, stance?, path?}` | `{ordered: [{id, name, mode, route, path, stance?, walk?}]}`; changes the mode and route of behaviours and keeps the rest (team, ranges, aim): `order` is `patrol` (walk `route` `[[x, z], ...]`, or the route it has, from its first point), `move` (walk to `point` `[x, z]` and stay: a patrol of one point), `hold` (stand where it is: mode `idle`) or `guard` (back to its post); `entity` is a character, `tag:<tag>` or a list of these (at most 256), so one command moves a squad; with `formation` (`line`, `wedge` or `column`; `move` or `patrol` with `route`) each character gets the place of its slot around the point, or around every point of the route (`spacing_m` between neighbours, `facing_deg` its heading, by default the direction the squad is sent in): the first of the list takes the point itself, a line is centred on it; they walk there each on their own and keep the formation once they arrive; a character without a behaviour gets one with the defaults; one that fights or searches finishes first; on the running world as on the document. With `stance` (`"crouch"`, `"prone"`; `"stand"` takes it off) the characters also keep that stance, walking, standing and fighting alike: it is a tag `stance:<name>` on each, which its behaviour reads every tick (`design/stance.md`). `path` (any order) is `straight` (default) or `nav`: over the navigation mesh, with each character's own radius, height and slope, round walls and through gates. A patrol's or a move's way is planned when the simulation starts, when the order is given and again when an edit touches the way; while playing `walk` in the answer says what became of it (`{ok, stretches, corners, length_m}` or `{ok: false, reason}`, `{straight: true, reason}` without ground), a patrol with no way holds and `gm.overview` says why (`walk.blocked`). A character that fights, searches or returns steers the same way: its way towards the enemy, the last place it saw one or the shot it heard, and home is planned between the ticks (at most four a tick, the lowest ids first; again when the goal moved 3 m or it was pushed off the way), it gives way to other characters, and with no way it holds (`gm.overview`: `steer.blocked`) |
| `scenario.inspect` | `{}` | `{playing, tick, vars, objectives, timers: [{id, duration_s, state, remaining_s}], triggers: [{id, when, if?, do, once, enabled, fired}], messages, trigger_errors}`; while playing `state` is `idle`, `running` or `elapsed` (`remaining_s` for a running one), null while editing |
| `objective.list` | `{}` | `{objectives: [{id, title, status, hidden}], open, done, failed}` |

A trigger: `when` is `{"event": "enter" | "leave", "zone", "who"?}`, `{"event": "interact",
"target"?, "who"?}`, `{"event": "time", "at_s"}`, `{"event": "var", "name"}`, `{"event":
"start"}`, `{"event": "hit" | "down" | "wounded" | "bleeding" | "penetrate" | "ricochet" | "fragment", "who"? (the shooter),
"target"? (the entity hit, downed, started on a clock by a wound or made to bleed, gone through,
bounced off or whose body the round broke up in)}` or `{"event": "heard", "who"? (the
listener), "target"? (the one whose sound was heard: the shooter, or in a world with `sound`
settings the character that stepped)}` or `{"event": "vault", "who"? (the character), "target"?
(the obstacle)}` (`zone`, `target` and `who` are entity ids or names, or
`"tag:<tag>"`); `if`
is `{"var", "op": "==" | "!=" | "<" | "<=" | ">" | ">=", "value"}`, `{"objective", "status"}`,
`{"all": [...]}`, `{"any": [...]}` or `{"expr": "..."}`, the text of an expression that gives
`true` or `false`; `do` is `[{"command", "params"?}]`, and where a parameter of a command
takes a number, a boolean or any value, `{"expr": "..."}` there is an expression evaluated
when the step runs (`design/scenarios.md`, *Expressions*; `expr.check` checks a text). Events in a step's answer: `{tick, event:
"enter" | "leave", who, zone}`, `{tick, event: "interact", who, target}`, `{tick, event: "time",
at_s}`, `{tick, event: "var", name}`, `{tick, event: "start"}`, `{tick, event: "hit", projectile,
shooter, target (null for the terrain), point, normal, speed_mps, energy_j, material?, depth_m?,
zone?, plate?}`
(`material` when the surface is made of one, `depth_m` how far the round went into it before it
stopped, `zone` the zone of a character's body it stopped in and `plate` the material of the
plate it stopped in: `design/ballistics.md`, *Bodies*), `{tick, event: "penetrate", projectile,
shooter, target, point, exit, normal, material?, zone?, thickness_m, entry_speed_mps,
entry_energy_j, speed_mps, energy_j}` (a round went through a
layer and flies on: in at `point`, out at `exit`, its speed and energy coming out; `target` is
the entity it went through; `material` is left out for a zone of a character's body, which
`zone` then names, and `zone` names the zone a plate it went through covers), `{tick, event:
"ricochet", projectile, shooter, target (null for
the ground), point, normal, material, entry_speed_mps, entry_energy_j, speed_mps, energy_j}`
(`design/ballistics.md`, *Materials*; a plate's `target` is the character wearing it), `{tick,
event: "fragment", projectile, shooter, target, point, zone, fragments, entry_speed_mps,
speed_mps, zones}` (a round broke up in the body of `target` at `point`, in `zone`: `fragments`
pieces left its base, `zones` lists for each of them the zones it went through in order, the
point went on; `entry_speed_mps` is its speed at the entry into the body, what the chance of
the break was drawn for, and `speed_mps` its speed at the break; `design/ballistics.md`,
*Bodies*), `{tick,
event: "fracture", target, limb, zone, point}` (a round broke the bone of `target`'s `limb`
in the zone `zone` of its body at `point`: the limb's function is gone at once and a broken
leg keeps the body prone; it comes before the round's `hit` and has no `who`;
`design/ballistics.md`, *Bodies*), `{tick,
event: "down", who, target, zone?, delayed?, cause?}` (`zone`: the zone of the hit that downed a character with
hit zones; `delayed: true` when a wound's clock ran out, ten seconds or minutes after the hit
that started it: `design/ballistics.md`, *A wound's clock*, or when the character bled out, which
`cause: "bleed"` says, with `zone` the zone that bled most: `design/ballistics.md`, *Bleeding*),
`{tick, event: "wounded", who
(the shooter), target, zone, down_at_tick}` (a hit started such a clock: the character will be
down from `down_at_tick` unless it goes down earlier; `zone` is the zone of this hit), `{tick,
event: "bleeding", who (the shooter), target, zone, ml_per_min, down_at_tick}` (a hit opened a
bleeding wound in `zone` of `target`'s body, at `ml_per_min` millilitres per minute; the wounds
add up and the character goes down in `down_at_tick`, the earliest of its clocks, unless it goes
down earlier), `{tick, event: "heard", who?, target, point, kind?, level_db?, arrive_tick?,
arrive_offset_s?, distance_m?, direction_deg?, distance_band?, miss_m?}` (in a world with
`sound` settings the event comes when the sound reaches the ear and `kind` is `blast` for a
shot, `crack` for a supersonic round passing within 50 m, `footstep` or `impact`, with the
level at the listener's ear, the tick it arrived in and how far into it, from how far and from
where; `distance_band` names a blast's (`near`, `middle`, `far`) and `miss_m` a crack's; `who`
is absent for the host's ear (`sim.listen`); in a world without settings a shot is heard as it
is made, within `sound_range_m`, with neither `kind` nor `level_db`: `design/sound.md`),
`{tick, event: "vault", who,
target, kind: "over" | "onto", height_m}` and `{tick, event: "fall", who, speed_mps, damage}`
(a landing from a fall that cost `who` health, `design/falls.md`; it gives `down` too when it used
the health up, with `who` and `target` the same character). A trigger's commands run as one
all-or-nothing transaction on the running world; a failure is reported (`fired` with `ok:
false`, `trigger_errors`) and changes nothing. Triggers fired by triggers nest at most 32 deep.

### Queries

| Command | Params | Result |
|---|---|---|
| `expr.check` | `{source}` | `{ok: true, functions: [names it calls], names: [$who, $target and the variables it reads]}` or `{ok: false, error}`; parses the text of an expression of a trigger without running it and lists what it uses; an error names the line and the column and, for a mistyped function, the nearest one (`design/scenarios.md`, *Expressions*) |
| `world.inspect` | `{entities? = true, limit? = 200, offset? = 0}` | below |
| `prefab.list` | `{}` | `{prefabs: [{id, name, components, children, instances: [ids], instance_count}]}`; in the order given |
| `entity.get` | `{id}` | `{id, name, position, rotation_y_deg, pitch_deg, roll_deg, scale, prefab, overrides, parent, prefab_child, children, layer, components, ground_height_m, height_above_ground_m, body, input, health, behaviour, magazine}`; `prefab` (the prefab's id or null), `overrides` (its components that differ from its prefab's), `parent` (an id or null), `prefab_child` (which child of its parent's prefab it is, or null) and `children` (ids), `layer` (its layer, null for the default one); `components` are the effective ones; `body` (`{velocity, grounded}`) and `input` while playing, for a character, else null; `health` (`{max, current, armor, down}`) with a `health` component; `behaviour` (its state) and `magazine` (its launcher's) while playing |
| `entity.find` | `{name?, component?, tag?, near?, radius_m?, limit? = 50}` | `{total, entities: [{id, name, position, components, distance_m?}]}`; part of the name in any case, a component type, a tag (exactly), a horizontal circle round `near` (`[x, z]`); by distance with `near`, else by id |
| `query.ground_height` | `{x, z}` | `{x, z, height_m, normal, slope_deg, surface, water_level_m, water_depth_m}`; the terrain only, nulls outside it; `surface` is `ground`, or `water` where a `water` component covers the point above the ground (then `water_level_m` is the surface's height and `water_depth_m` how deep the ground is under it; both null on dry land) |
| `query.ground` | `{points}` | `{points: [{x, z, height_m, normal, slope_deg, surface, water_level_m, water_depth_m}, ...]}`; `query.ground_height` for a list of `[[x, z], ...]` (1 to 65536), one answer per point in the given order, nulls outside the terrain; for the generator of a large map, before anything is simulated |
| `query.raycast` | `{origin, direction, max_m? = 1000, plants? = false}` | `{hit: false}` or `{hit: true, kind: "terrain" \| "entity", entity?, name?, plant?: {species, cylinder: "trunk" \| "bounding cylinder"}, point, normal, distance_m}`; the nearest of the terrain, every road surface (`entity` is the road's id: "is this point on asphalt?") and every shape, solid or not; decals never (a ray passes through them); with `plants: true` the plants too, each as an upright cylinder standing on its position: its trunk where the species has one (a tree's or a conifer's stem up to its crown base, a palm's up to its crown, from the species' own parameters), else the cylinder around the whole plant (as wide and tall as the mature plant), sized by the plant's growth and the entity's scale; characters are not hit yet; a ray that starts inside a shape hits at distance 0; only the entities whose footprint the ray's ground projection crosses are looked at (the spatial index): on a world of 300 000 entities about 200 a kilometre of ray, 0.6 ms |
| `query.line_of_sight` | `{from, to, plants? = false}` | `{clear, distance_m, visibility, blocked_by?: {kind, entity?, name?, plant?, point, distance_m}}`; the same hits as `query.raycast` (plants with `plants: true`), between two points, through the spatial index; `visibility` (0 to 1) is what the leaves of the plants along the line leave of it, as a character's sight counts them (the first metre inside a crown the line starts in is free): 1 with none |
| `query.aim` | `{from, to: [x, y, z] \| entity, launcher?}` | `{yaw_deg, pitch_deg, time_of_flight_s, drop_m, drift_m, reachable, miss_m, from, target}`; the firing solution of the launcher of `from` (or of `launcher`, fired from `from`'s bore: a character's eyes, `sight_height_m` lower with a sight) at a point or an entity (a character's chest), in the current air and wind: trial shots flown with the simulation's own flight model until one passes within 2 cm, at most 40; `pitch_deg` is the sight line's, the bore's solution less the elevation of the launcher's zero, so fired as it says the shot passes through the target; the low solution only (pitch at most 45 degrees); `reachable: false` beyond the projectile's flight; obstacles, dispersion and the target's motion are not considered |
| `nav.build` | `{cells?, cell_size_m? = 512, tile_m? = 32, agent?}` | `{tile_m, agent: {radius_m, height_m, max_climb_m, max_slope_deg, max_depth_m}, tiles, built, kept, cells, polygons, ms}`; builds the navigation mesh ahead of time (`design/navigation.md`): the tiles that meet `cells` (`[[cx, cz], ...]` of the project's grid of `cell_size_m`), or every tile over the terrain; a tile is built when it is missing or an edit marked it dirty (`built`), a current one is kept (`kept`); `cells` is how many tiles the cells named, null without them; `tile_m` is 16, 32, 64 or 128 and another one drops every tile; `ms` is null until a host hands the session a clock; an edit marks only the tiles it touches dirty, and a path builds the tiles it enters by itself, so this is for doing the work before it is asked for |
| `nav.path` | `{from, to, agent?, snap_m? = 2}` | `{ok: true, agent, points: [[x, y, z], ...], length_m, corners, from: {position, snapped_m, tile, polygon}, to: {...}, polygons, tiles, expanded, ms}` or `{ok: false, agent, reason, nearest, nearest_m, expanded, tiles, ms}`; how an agent walks from `from` to `to` over the navigation mesh: the corners of a path, as few as possible, the two places included. Each place is `[x, z]`, `[x, y, z]` or an entity (its id or name); it snaps to the nearest walkable point within `snap_m` (the edge of a wall's shadow counts), and where layers lie above each other (a bridge over a street) the one nearest the given `y`, else the ground. `agent` is `{radius_m?, height_m?, max_climb_m?, max_slope_deg?, max_depth_m?}` (defaults: the default character's, 0.3 m, 1.8 m, 0.35 m, 45, 1.5 m) or a character; the mesh is kept per agent. Without a path `reason` says why (nothing walkable near a place; not connected: a wall, a drop, deep water or a steep slope between), and `nearest` is the walkable point the search came nearest to `to` with. Works on the running world while playing |
| `nav.info` | `{agent?}` | `{tile_m, agent: {...}, tiles, dirty, polygons, vertices, cells, built_ms, list: [{tile, dirty, polygons, cells, regions, ms, hash}]}`; what the session keeps of the navigation mesh for an agent: the tiles (at most 10 000 listed, the lowest ids first), how many an edit left dirty, their polygons and walkable columns, how long they took to build (`ms`, null without a clock), and each tile's hash (the same tile gives the same hash on every platform) |
| `species.list` | `{filter?, category?, limit? = 100}` | `{total, species: [{id, common_name, botanical_name, category, mature_height_m, mature_width_m, evergreen, crown_base_m, leaf_density_per_m}]}`; the plant library; `crown_base_m` is where the leaves begin above the base of a mature plant and `leaf_density_per_m` how thick they are against a line of sight (visibility after `d` metres in them: `exp(-leaf_density_per_m * d)`) |
| `gm.overview` | `{near?, radius_m? = 100, team?}` | `{playing, tick, time_s, hash, characters: [{id, name, team, position, health, down, mode, stance, state, target?, sees, taken_over, revealed, walk?, steer?}], characters_omitted?, teams: [{team, alive, down}], objectives, timers: [{id, duration_s, state, remaining_s}], events, names: {id: name}, messages, weather: {time_of_day_h, sun_elevation_deg, cloud_cover, mist, rain, wind_direction_deg, wind_speed_mps, temperature_c, light, visibility_m}, vars, projectiles}`; the game master's view: every character (at most 200; `near` `[x, z]` with `radius_m` and `team` narrow the list, the teams count everyone) with its behaviour's state and target, whom it sees (the simulation's perception), whether an agent took it over and whether a shot of it was fired less than two seconds ago (`revealed`: until then it is seen within 300 m, leaves or no leaves); the route over the navigation mesh it was handed (`walk`: `to`, `corner`, `corners`, `stretches`, `blocked`) and its way towards what it heads for when it fights, searches or returns over the mesh (`steer`: `goal`, `corner`, `corners`, `blocked`), when it has either; the last 50 events with their ticks; numbers rounded to centimetres; while editing the document, with `tick`, `state` and `sees` null |
| `gm.sight` | `{from}` | `{from, name, eye, facing_deg, looking_deg, range_m, fov_deg, light, visibility_m, revealed, characters: [{id, name, team, enemy, down, distance_m, visibility}], entities: [{id, name, kind, distance_m}], entities_omitted?}`; who and what a character sees now, by the simulation's perception (view range shortened by night, mist and rain, times what the leaves along the line leave of it, farther for a moving target and for one whose shot was fired less than two seconds ago: `design/ballistics.md`), field of view, a clear line; `visibility` of each character seen is the share the leaves leave of its best line, `revealed` says whether the looker's own shot shows it now; `entities` are shapes, zones, interactables and lights whose middle it sees, nearest first, at most 100 `eye` is where its stance and lean put its eyes and `looking_deg` where its head looks (its facing turned by its free look): the field of view lies around that |
| `sound.audible` | `{at, radius?}` | `{at, tick, threshold_db, sounds: [{kind: "shot" \| "footstep" \| "impact", source, point, tick, distance_m, direction_deg, solids, level_db}], why?}`; what a listener at `at` `[x, y, z]` would notice now of the sounds of the last 60 ticks of the running simulation, in the order they started: the shots (where the muzzle was), the impacts (where the projectile struck) and the steps of characters on the ground, each with who caused it (`source`: the shooter, the character that stepped), where it started, how far away, in which direction (degrees as a character's `rotation_y_deg`), how many solids the line from it crosses and its level at `at` (to a hundredth of a decibel); only what is above the world's `threshold_db` (sound.set), and within `radius` metres when given. The rule the characters hear by (`design/sound.md`). While no simulation runs or the world has no settings nothing is listed and `why` says so |
| `component.list` | `{}` | `{components: [{type, summary, fields: [{name, type, unit, default, doc}], example}]}`; every component type with its fields and defaults |

`world.inspect` (MCP: `doc_inspect`, and the resource `gamecraft://world`) describes the current
world, the running world while playing: `{name, seed, revision, playing, tick (null when not
playing), terrain: null | {size_m, cell_m, source, cols, rows, min_height_m, max_height_m,
material?}, materials?: {name: {resistance_mpa, hard, ricochet_deg, deflect_mrad_per_m,
density_kg_m3}}, environment, sun: {azimuth_deg, elevation_deg, direction, above_horizon}, moon:
{azimuth_deg, elevation_deg, direction, above_horizon, illuminated, waxing, phase_angle_deg},
sidereal_deg, view: {start, third_person, crosshair}, sound: null | {threshold_db, air_db_per_km, solid_db, footstep:
{stride_m, walk_db, run_db, crouch_db, prone_db}, impact_db}, entity_count, vars, objectives, trigger_count, prefabs: [{id, name, components, children, instances,
instance_count}], entities: [{id, name, position, rotation_y_deg, pitch_deg?, roll_deg? (only when they are not 0, as in the file), scale, prefab?, parent?,
components}], truncated, history: {can_undo, can_redo}}`. An entity placed from a prefab shows
`prefab` and its effective components (the prefab's with its overrides); a prefab's child shows
its `parent`. Entities are listed in id order, `limit` (1 to 1000) at a time from
`offset`; `truncated` says whether more follow; `entities: false` leaves the list (and
`truncated`) out. `source` is the terrain's recipe as in the file format; `components` are as
in the file format; the terrain's `material` is the name of the material its ground is made of,
when it names one, and `materials` is the world's table with every field, when it has one
(`design/ballistics.md`).

### The host's commands

| Command | Params | Result |
|---|---|---|
| `file.new` | `{name? = "Untitled", seed? = 0}` | `{name, seed}`: an empty world, a new history, any simulation stopped, the open file forgotten |
| `file.open` | `{path, pack?}` | `{path, name, entities, terrain, cache, pack, heightmap}` (`terrain`: whether the world has one; `cache`: `{used, path, ignored, written, source_bytes, ms}`, the cooked cache `.gamecraft-cache/<file>.cooked` beside the file, used when made from the very same bytes, else ignored with the reason and written again where the host may write; never an error; `pack`: `null`, or `{path, id, packs, found, assets}` of the pack the world's models come from, `found` being `given`, `default`, `above` or `beside`; `heightmap`: `null`, or `{tiles, error}` when the terrain is a heightmap: a world file never keeps its samples, so they are read from `terrain/heightmap/` beside the file, where `project.export` with `with_assets` writes them, through the same reader as a project's folder; `tiles` is how many were handed over, and when one is missing or bad the open still succeeds, `tiles` is 0, `error` names it (``tile (tx, tz) (`tile_<tx>_<tz>.bin`): ...``) and the world has no ground until the tiles are back: `sim.start` is refused, as for any heightmap without its samples); a `.gamecraft` file inside the read root, at most 512 MiB by default (a safety net the host raises: `gamecraft-cli --max-world-mb N`, `GAMECRAFT_MAX_WORLD_MB`, `Access::max_world_bytes`; the error names the cap and how to raise it); a new history, any simulation stopped. **The pack of a world file:** the models of a world file are assets of a pack, found as most engines find the project a scene belongs to: the folder `pack` names, else the host's own (`gamecraft-cli --pack DIR`, `Host::with_pack`), else the nearest `pack.json` above the file, searched up to the read root, else the `assets/` folder beside the file that `project.export` wrote with `with_assets` (it holds a `.gamecraft-export` marker and stands for a pack without a `pack.json`, id `export`: what `render FILE`, `run FILE` and the window find on their own); `pack: null` wants none. That pack and the packs it depends on are read for their assets only, each through the licence gate (a broken one is an error naming the file, and the session stays as it was), the models are measured and their bounds reach the session, so a solid model collides and a picture draws it |
| `file.save` | `{path?, overwrite? = false}` | `{path, bytes, cache_bytes}`; also writes the cooked cache of what it wrote (`cache_bytes`, or `{error}`, never fatal); writes the document (never the running world) as `.gamecraft` inside the write root; without `path` the open file; an existing other file needs `overwrite` |
| `edit.undo`, `edit.redo` | `{}` | `{can_undo, can_redo}`; refused while a simulation runs and when there is nothing to undo or redo |
| `journal.save` | `{path, overwrite? = false}` | `{path, bytes, entries, final: {tick, hash}}`; writes the journal of the running (or last) simulation as a `.json` file inside the write root: `{gamecraft_journal: 1, world, entries, final}` (`docs/design/journal.md`); an existing file needs `overwrite`; `gamecraft-cli replay FILE --check` runs it again |
| `view.render` | `{path?, width? = 960, height? = 540, camera?, follow?, time_s?, shadow_filter?, shadow_radius_m?, exposure?}` | `{mime: "image/png", base64, width, height, renderer, camera, stats, shadow: {filter, radius_m} \| null, exposure, problems}`, or with `path` `{path, bytes, width, height, renderer, camera, stats, shadow, exposure, problems}`; `shadow_filter` (`hard`, `pcf4`, `pcf9`, `pcf16`, `pcss`) filters the sun's shadows of this picture over the highest quality's 9 taps, `shadow_radius_m` (0 to 1 metres, 0.03 for `pcf16` and 0.15 for `pcss` unless given) is the penumbra's radius in the world and needs one of the 16-tap filters; `shadow` says what the picture used; `exposure` (stops, -8 to 8) is this picture's exposure compensation in place of the world's (`environment.set`: +1 one stop brighter, -1 darker), and the answer's `exposure` says what the picture used, its own or the world's; `stats` is `{triangles, draws, instances, forward_triangles, models}` (see *Pictures*); when models of the world have no pack that provides their files, `problems` carries one sentence naming them, why and what to do (see *Pictures*); `follow` with `view: "first_person"` leaves the followed character's own body out of the picture, as the window does (the camera is inside it), and draws what it holds relative to the eye: at the hip, or aimed when the character's stored input holds `aiming` (the view is then narrowed too; `design/held-weapon.md`); `camera: {entity: id or name}` takes the picture from a camera of the world, an entity with a `camera` component (see *Pictures*) |
| `view.screenshot` | `{}` | `{mime: "image/png", base64, width, height, view, followed, time_s}`; the window's latest frame as the person at the window sees it: its camera (`view` is `first_person`, `third_person`, `framing`, or `game_master` for the game master's free camera), the poses between the last two ticks, its crosshair and effects, at the window's own size (`width`, `height`); `followed` is the character the camera follows, `time_s` the animation clock. Only a window has one (`gamecraft --stdin` or `--control`, and the MCP bridge to it): the window draws the frame again into a texture it can read back, so the picture is taken before the command runs and every `view.screenshot` of one line or batch shows the same moment; a host without a window has it disabled (`view.render` draws the world there, when there is a renderer); the document does not change |
| `project.new` | `{path, id, name, world? = "main", cell_size_m?}` | `{path, id, world, files, index}`; a new project folder inside the write root (new or empty) from the document: `pack.json`, `worlds/<world>/world.json`, one `worlds/<world>/layers/<layer>.json` per layer (entities without a layer in `main`), one `prefabs/<id>.json` per prefab; with `cell_size_m` (16 to 16384 m) each layer is a folder of cells `layers/<layer>/<cx>_<cz>.json` instead; the project is then open, with nothing to save |
| `project.open` | `{path, world?, cells?}` | `{path, root, world, worlds, packs, entities, cell_size_m, cells, warnings, index, terrain, timings_ms}`; `timings_ms: {packs, cells, assets, heightmap, terrain, document, index, total}` are the milliseconds of each phase of the open (the files read, the cells resolved into one world, the models measured, the heightmap's tiles, the terrain cache, the document, the index), a phase a project does not have being null; with `cells` (`[[cx, cz], ...]`) only those cells of layers split into cells are loaded (layers of one file load whole) and the project refuses to save; `index: {location, rebuilt, reused, entities, prefabs, written, removed, anew, warning?, ms}` says what became of the project's index (kept from an earlier open when its rows are what these files load as; else brought up to date, writing only what differs, or made anew), the terrain is built from the tile cache (`worlds/<world>/terrain/cache`, git-ignored; `terrain: {tiles, from_cache, built, written, cache, problem, ms}`), and a heightmap's samples are read from `worlds/<world>/terrain/heightmap/` (`terrain.heightmap: {tiles, content, from, written, error}`; a missing or bad tile is named there and the project opens without ground, `terrain.error`); `far_levels: {cache, writable, files}` names the folder of the cooked far levels (`worlds/<world>/far-levels/cache/`), whether this host keeps them and how many files it holds: the renderer loads them when it builds the scene, and `view.render`'s `stats.far_levels` says what became of them; the project folder inside the read root and its dependencies (a dependency's `path` relative to the pack naming it, else `packs/<id>` in the project), layered into one world that becomes the document (a new history, any simulation stopped); `packs` in load order; a missing pack or a cycle is named with its chain (`mod -> game -> nature`) |
| `project.save` | `{cell_size_m?}` | `{path, written, removed, unchanged, terrain_tiles_written, heightmap_tiles_written}`; with `cell_size_m` the layers are from now on saved in cells of that size (each entity in the cell of the entity at the top of its parents), 0 for one file per layer, the old files removed; refused for a project opened with only some `cells`; writes what changed in the document since the project was opened or saved, each change to its file in the root pack (an edited entity is one line of its layer file, the terrain's edits `terrain/edits.json`), and the tiles of the cache whose recipe changed; a change to what a dependency brought becomes an override or a removal in the root pack, never an edit of the dependency; needs the project folder inside the write root |
| `project.export` | `{path, overwrite? = false, with_assets? = false}` | `{path, bytes, entities, pack, needs, missing, assets, heightmap}`; the open project's world (the document) as one `.gamecraft` file inside the write root, entities with their `layer`. The file refers to its models by their paths inside a pack's `assets/` folder: `pack` is `{path, id, packs}` of the pack that has them, `needs` the files the models and decal images need of a pack (`assets/models/crate.glb`, `assets/decals/dirt.png`, the textures of the store, each with its licence record) and `missing` the ones no pack has. The exported file draws its models when it lies inside that pack or is opened with `--pack DIR` (or `file.open` `pack`). With `with_assets` those files are also copied, at the same paths, into `assets/` beside the file (a `.gamecraft-export` marker included), and `assets` is `{dir, files, written}` instead of `null`: opened there, the file finds them on its own (`file.open` `found: "beside"`). With it too, the tiles of the world's heightmap (`terrain/heightmap/tile_<tx>_<tz>.bin`, as the project keeps them beside `world.json`) are copied into `terrain/heightmap/` beside the file and `heightmap` is `{dir, files, written}` instead of `null` (a terrain that is no heightmap gives `null`): the window's page in the browser takes its ground from them; refused, nothing written, while the terrain names a heightmap whose samples are not loaded. An export replaces only files it wrote itself: a different file in a folder without the marker is an error and nothing is written; in its own folder it needs `overwrite` |
| `project.info` | `{}` | `{path, root, world, worlds, default_layer, packs, layers: [{name, entities, default}], prefabs: [{id, pack, instances}], entities, changes: {entities_added, entities_changed, entities_removed, prefabs_changed, world_fields_changed, terrain_edits_changed, files, removes}, warnings, index}`; `changes.files` are the files `project.save` would write |
| `pack.add_dependency` | `{id, path}` | `{id, path, packs, entities}`; the root pack depends on the pack `id` in the folder `path` (relative to the root pack); writes `pack.json` and opens the project again; refused with unsaved changes, and when the pack is missing, has another id or makes a cycle (`pack.json` stays as it was) |
| `project.cells` | `{min?, max?, center?, radius_m?, cell_size_m?}` | `{cell_size_m, count, cells: [[cx, cz]]}`; the cells that intersect the area from `min` to `max` (`[x, z]`) or the square around `center` reaching `radius_m`; the cell size is the open project's or `cell_size_m`; at most 65536 cells |
| `project.query` | `{sql, limit? = 1000}` | `{columns, rows, truncated, index}`; one read-only `SELECT` on the open project's index (brought up to date first when the world changed; `index` is its report); anything else is refused; at most 1000 rows; native only (in the browser an error says so) |
| `input.actions` | `{}` | `{revision, actions: [{id, label, group, kind: "button" \| "axis" \| "relative", output: "input" \| "window", source: "default" \| "pack" \| "user" \| "mode", bindings: [{input, modifiers: [names], trigger, scale, source}]}]}`; every action of the controls with its bindings and where each comes from (`docs/design/controls.md`); for each action the top layer that has it gives its whole list; `mode` is the layer of a mode of the window that the world turns on (the game master's, bound only while `view.game_master` is true: group `game_master`, output `window`) |
| `input.bind` | `{action, binding, replace? = false}` | `{action, changed, source, bindings: [{input, modifiers, trigger, scale, source}], conflicts: [{input, modifiers, actions: [{action, source}]}]}`; binds an input to the action in the user's own overrides, added to its bindings or with `replace` as its only one; `binding` is the short form (`KeyR`, `ctrl+WheelUp`) or `{input, modifiers, trigger, scale}`; the list starts as a copy of the one below the first time; a conflict is reported, never overwritten |
| `input.unbind` | `{action, binding?}` | as `input.bind`; takes the bindings of that input and modifiers off the action in the user's overrides, or every binding when `binding` is left out |
| `input.reset` | `{action?}` | `{reset: [ids], actions: [{action, source, bindings, conflicts}]}`; forgets the user's own overrides of `action`, or of every action: the pack's or the default bindings give them again |
| `input.conflicts` | `{}` | `{conflicts: [{input, modifiers, actions: [{action, source}]}]}`; every input with modifiers that two actions are bound to: both act when it is pressed |
| `terrain.import` | `{path, format?, cols?, rows?, scale_m? = 1, offset_m? = 0, size_m?, cell_m?}` | `{path, format, cols, rows, content, min_height_m, max_height_m, tiles, stored, tiles_written, tiles_removed}` (a GeoTIFF adds `sample_format`, `compression`, `spacing_m`, `cell_m`, `size_m` and `crs`); replaces the terrain with real ground read from an elevation file in the read root: a PGM (`.pgm`), rows of text (`.txt`), 16-bit integers (`.u16`), 32-bit floats (`.f32`) or a GeoTIFF (`.tif`, `.tiff`: one band of 16-bit unsigned, 16-bit signed or 32-bit float heights, uncompressed, LZW or Deflate, in strips or tiles; `decisions.md`); `format` left out, the extension says; `cols` and `rows` for `.u16` and `.f32`; `scale_m` and `offset_m` for the raw formats, a GeoTIFF's 16-bit samples included (height = number * scale_m + offset_m); the result names the heightmap (`content`) and the engine gets its samples; with a project open inside the write root they are written to `worlds/<world>/terrain/heightmap/` (`stored: "project"`), else they live in the session only (`stored: "session"`: make or save a project to keep them); size, cell size, layers, paint rules and edits stay, except that a GeoTIFF stating its sample spacing (ModelPixelScale) comes at its true scale, (cols - 1) x that spacing with one cell a sample, and a `size_m` or `cell_m` that differs is refused; its no-data samples (GDAL_NODATA) are refused with their place, and so is a geographic CRS (degrees: reproject it first); a file that is not what it claims changes nothing |
| `asset.import` | `{file, to, license, author, source_url, title?, changes?, textures?}` | `{asset, pack, files, record, license, bytes, triangles, bounds: {min, max}, textures: [{path, bytes, stored, record}]}`; imports a `.glb` (or a `.gltf` with the buffers and images it refers to), or a `.png`, `.jpg` or `.jpeg` image, from the read root into the open project's root pack as `assets/<to>` and writes `assets/<to>.license.json`; an image (`to` a path of its own with the extension of its file, such as `decals/dirt.png` or `roads/asphalt.png`, its first bytes checked as a PNG's or a JPEG's) is copied as it is under its own record, for a road's `material` or a `decal` (`textures` is not read then, and the answer has no `triangles` or `bounds` and an empty `textures`); a `.gltf`'s buffers go beside it in its own folder (one anywhere else is refused: move the file beside the model), and a model that names `EXT_meshopt_compression` or an extension that refers to buffers is refused (export it uncompressed); the images go into the pack's texture store `assets/textures/<content-hash>.<ext>`: an image the pack has already is reused when the file's bytes are that image (nothing is stored again, its record stays; any other bytes under that name are an error), a new one is stored with `textures` as its record (`{license, author, source_url, title?, changes?}`; its licence, author and source left out are the model's), and the stored model refers to them, so it draws exactly as before; `license` is `CC0-1.0` or `CC-BY-4.0`; the model is read first (a broken one is refused, nothing written), an existing `to` is refused; solid models that use it collide from then on; needs the project folder inside the write root; native only |
| `asset.reimport` | `{path?, dry_run? = false}` | `{pack, dry_run, models: [{path, changed, reason, bytes_before, bytes_after, textures: [{path, bytes, stored, record}], files, removed}], textures: [{path, bytes, stored, record}], files: [paths written], removed: [paths deleted], bytes_before, bytes_after, bytes_saved}`; takes into the pack's texture store the images its models kept for their own, as `asset.import` does for a new model: for the model `path` (its path inside `assets/`, as `asset.list` gives it), or for every `.glb` and `.gltf` model of the pack whose assets are open (the open project's root pack, or the pack of the open world file; never a dependency's), in path order; each image once under its content hash with a licence record of its own (the model's licence, author and source), an image the pack has reused when its file holds that image, and any other bytes under that name refused; the models are rewritten in place to refer to the store and draw exactly as before (a model reads the same after the run, so the bounds, the parts and the sockets the session holds stay right, and the renderer is handed the rewritten models again); a model whose images are in the store already, or that has none, is `changed: false` with the `reason` and is left byte for byte; an image file beside a `.gltf` that no model reads any more is `removed` (its bytes are in the store; one with a record of its own, or one a model still reads, stays); every model is read before anything is written, so one that cannot be rewritten, or a file of the store that holds other bytes than the image it is named after, refuses the run and nothing changes; `files` are written as a whole (every file first as a temporary file beside its target, then renamed); `bytes_before` and `bytes_after` count what changes (the rewritten models' own files and the removed files before; the rewritten models' own files and the new textures with their records after) and `bytes_saved` is their difference, negative when the records outweigh the images moved; with `dry_run` the answer is the same and nothing is written; the document does not change; needs the pack folder inside the write root; native only |
| `asset.list` | `{}` | `{assets: [{path, pack, kind, license, author, source_url, title, changes, bytes, files, triangles, bounds: {min, max}, collider: {source, parts, boxes: [{center, half}], materials: [name | null], note}, sockets: [names], nodes: [names], hides: {socket: [names]}, covers: {socket: [names]}, held: {hold: {hip_m, hip_deg, eye_relief_m, sight_m} | null, lens_m: [x, y, z] | null}, reticles: [{node, shape, radius_moa, color_srgb, brightness, aperture_m, position, axis}], skeleton: {skins: [{name, joints, root, depth, refused: sentence \| null}], joints, root, depth, names: [names], influences, bind_is_rest, warnings: [sentences]} | null, animations: [{name, duration_s, channels, joints}], lods: [{level, triangles, until_m}], draw_distance_m, lod_source, lod_warnings, warnings: [sentences], problem, used_by}], textures: [{path, pack, bytes, license, author, source_url, title, changes, used_by}], missing: [{asset, entities}]}`; the assets of the open project's packs, or of the pack of the open world file (a later pack's replaces an earlier one's of the same path; nothing, and every model of the world under `missing`, for a world file without a pack), models measured (metres, the asset's own axes) and how many entities of the world shown use each (a model's, mounted as an attachment or not, a decal image's; a model's `bytes` are its own files; a shared texture is counted once, as its own; a road counts for each image its `material` names); a model's levels of detail `lods`, finest first (`triangles` of each and `until_m`, where it ends as the file says, else by the rule from its size; the last end is `draw_distance_m`; a component's `lod_distances_m` and `draw_distance_m` are its entities' own), `lod_source` `names`, `MSFT_lod` or `MSFT_lod+names` (null for one level) and `lod_warnings` about a broken set (a coarser level with more triangles, a level named twice, an object of which the file has one level only: it is drawn at that level alone, `design/projects.md`), `warnings` all that is wrong with the file (its `lod_warnings` and the `note` of its `collider`), while `triangles` counts the finest level; the textures of the packs' store apart, each once, `used_by` the models that refer to it and `used_by_roads` the roads that name it; and the assets the world names that no pack has (its models, its roads' images and its decal images); `collider` is what the `mesh` collider takes of a model (`source` `colliders`: one box per `*_collider` or `*-collider` node of its file that its scene reaches; `meshes`: one box per mesh of the finest level; `box`: the bounding box, with a `note`, when there are too many, or when the file's collider nodes are all outside its scene (they are not read: the `note` names them and says how to put them in the scene); some outside and some in: those in are the parts and the `note` names the others; `parts` how many; `boxes` their centres and half extents in the asset's axes; `materials` what each box is made of, as its node names in `extras.gamecraft.material`, null where it names none) its `sockets` (the names of its glTF nodes `socket_<name>`, where attachments mount), its `nodes` (the names of its glTF nodes, each once, in the order of the file; a node without a name goes by its mesh's name) and its `hides` (per socket that declares one, the names of the nodes a mount on it leaves out: the socket node's `extras.gamecraft.hides`; a name also hides the levels of detail of its object, `<name>_LOD<n>`, and what lies below them) and its `covers` (per socket that declares one, the other sockets of the model a mount on it covers while it is mounted: the socket node's `extras.gamecraft.covers`; `attachment.add` refuses on a covered socket), its `held` (`{hold: {hip_m, hip_deg, eye_relief_m, sight_m} | null, lens_m: [x, y, z] | null}`: what it declares for the first person, `design/held-weapon.md`; `lens_m` is the `position` of the first of its `reticles`, the centre of the lens; null when it has none that can be drawn), and its `reticles` (one per node that declares one in `extras.gamecraft.reticle`, an optic's dot: the node, the `shape` (`dot`), the radius in minutes of arc, the colour, the brightness, the clear radius of the lens `aperture_m`, and where the lens is, `position`, and which way the sight looks, `axis`, in the asset's own axes; a field left out is the default and a broken one a warning that names it; a reticle that cannot be drawn is a warning and not listed; `design/attachments.md`, *A reticle*); its `skeleton` (`design/characters.md`: the file's skins, each with its joints, its root and why it was refused or `null`; over the skins that were read the joints, their root, the levels of joints, the first 64 names, the most influences a vertex has (four are kept), whether the bind pose is the rest pose, and the warnings; a skinned primitive is measured in its bind pose, and a refused skin makes its primitives rigid ones; `null` for a file without skins) and its `animations` (the node animations of its file: the name, the duration in seconds, the channels and how many joints each moves; empty for a file without); `kind` is `model`, `image` (a road material's or a decal's image), `texture` or `file`; native only |
| `asset.credits` | `{}` | `{text, assets: [{path, kind, title, author, license, source_url, changes}]}`; the attribution a game must show: one line per CC-BY asset (`"Title" by Author, CC BY 4.0 (url), from source.`) of the open project or of the open world file's pack, models and textures alike, each once; empty without one; native only |

- **Files.** A relative path is inside the root, an absolute path must lie inside it. Refused,
  each with a sentence that says why: no root set (the sentence names the flag,
  `--automation-read-root DIR` or `--automation-write-root DIR`), `..` anywhere in the path, a
  path or a link that leads out of the root (the existing parent folder is resolved with its
  links), a folder that does not exist, an extension other than `.gamecraft` (`.png` for
  pictures, `.json` for journals). A save writes a temporary file beside the target and renames it, so a failed save
  never leaves half a file. A file that cannot be read, is too large, is not UTF-8 or is not a
  valid world is an error, and the session stays exactly as it was.
- **The pack of a world file.** A world file refers to its models by their paths inside a pack's
  `assets/` folder. `file.open` finds that pack as most engines find the project a scene belongs
  to: the folder `pack` names, else the host's own pack (`gamecraft-cli --pack DIR`,
  `Host::with_pack`), else the nearest `pack.json` above the file, searched up to the read root;
  `pack: null` wants none. Its assets, and those of the packs it depends on, are read as an open
  project's are (the licence gate included) and belong to the host until the next `file.new`,
  `file.open` or `project.open`: `asset.list` and `asset.credits` list them, the renderer is
  handed their files (the models' and the images the roads' materials name), the models'
  bounds reach the session, and `asset.reimport` takes the pack's own models into its texture
  store (the project's root pack only, never a dependency's).
- **Pictures.** `view.render` draws `current_world` (the running world while playing) with its
  height field. `camera` is `{entity: id or name}`, a camera of the world: an entity with a
  `camera` component, at the entity's position, looking where it faces, tilted by the
  component's `pitch_deg`, with its `fov_y_deg` (5 to 150 degrees); the entity must carry the
  component, so a camera is placed, raised and turned with the entity commands (`entity.find`
  with `component: "camera"` lists them); or `{position: [x, y, z], target: [x, y, z],
  fov_y_deg? = 60}` (1 to 179 degrees, target not equal to position), a camera given by
  numbers that is not kept. `follow` is `{entity, view: "first_person" |
  "third_person" = "third_person", distance_m? = 6}` (0.5 to 1000 m, third person only), the
  entity by id or name; the first person is taken from the eye of a running character, where its
  stance and lean put it, looking where its head looks (`design/stance.md`), and of one in a
  document from its `eye_height_m`, looking where it faces; at most one of the two, and neither frames the whole world. Width and
  height are 16 to 4096 pixels. `time_s` (at least 0) is the animation clock of wind and water:
  the simulation's time while playing, else 0. The picture is exposed as the world says
  (`environment.set`'s `exposure`, in stops on top of the automatic exposure), unless the
  request has an `exposure` of its own: `{"command": "view.render", "params": {"exposure": -1}}`
  draws it one stop darker than the world, for that picture only. `info` is what the renderer
  says about the picture (the camera it used, counts, problems), merged into the answer. A model
  changes level with its distance and is not drawn beyond its draw distance (one mounted as an
  attachment at its root's switch distances, never beyond its root); `stats` says what was
  drawn: `triangles`, `draws` and `instances` over all passes, `forward_triangles` of the view
  alone, and `models`, one row per model item (an asset as entities with the same distances
  and scale show it, in order of asset path and then of the first entity that shows one):
  `{asset, instances, drawn, culled, until_m: [where each level ends, the last the draw
  distance], levels: [{level, instances, triangles}]}` (`level` is the level's number in the
  file; a level without geometry is left out), counted again by the renderer's rule on the
  CPU (exact for a picture). A character that `follow` names is never culled by distance.
  `stats.water` lists the water surfaces in view, the sea first, each `{entity, name, level_m,
  tier}`: `planar` (a mirrored pass about its plane), `screen_space` or `environment` (the
  sky's cube) is how it was reflected, as many planar passes as the quality allows; a pond is an
  item of the scene, matched by its item; `stats.water_areas` is how many areas the world holds.
  `stats.hlod` is `{cells, drawn, triangles}`: the cells of 128 m of the ground whose static
  shapes and models are merged into far levels of detail, how many of them drew (farther than
  their own items' draw distances) and the triangles their merged meshes submitted.
  `stats.far_levels` is `{loaded, merged, written, damaged}`: of the project's cooked far levels
  since the renderer was given their folder, how many levels were loaded from a file, merged
  (no file, or one of another content), kept for the next open, and damaged (merged again and
  said of in `problems`). All zero without a project or a folder. `scene_ms` is how long the
  scene's sync took before the picture (the first scene of a world is the dear one), null when
  the scene stood as it was. A picture with `path`
  is a `.png` inside the write root and may replace an earlier one. A model whose files no pack
  provides is a small magenta box with a problem line of its own, and a decal whose image no
  pack provides is not drawn with a problem line of its own; `problems` then also carries one
  sentence of the host for the models and one for the images, naming them, why (no `pack.json`
  above the file and none given, or the pack has no such file) and what to do (`--pack DIR`,
  `file.open` `pack`, or `asset.import`). A road whose material's image no pack provides, or
  that cannot be read, is drawn in its flat colour with a problem line naming the image. The
  models mounted as attachments are handed over and named as the entities' own are, from the
  first picture on and again when one is mounted after a picture: a model no pack provides is
  a stand-in on its socket. Without a renderer the answer is an error that says a renderer is
  needed.
- **Dirty.** The host knows whether the document changed since it was opened, saved or
  started (`Host::is_dirty`).
- **Controls** (`docs/design/controls.md`). The controls are data: named actions, bindings
  (a device input, modifiers, a trigger, a scale) layered as the engine's defaults, a pack's
  `controls.json` and the user's own overrides. `input.actions` lists them; `input.bind`,
  `input.unbind` and `input.reset` change the user's layer (natively kept in the config
  folder, in the browser in the page's local storage); `input.conflicts` reports two actions
  on one input. The map is the host's: never in a world, never hashed.
- **Projects** (`docs/design/projects.md`). A project is a folder of text files: a pack
  (`pack.json`), its prefabs (`prefabs/<id>.json`) and worlds (`worlds/<world>/world.json` and
  `worlds/<world>/layers/<layer>.json`, one entity per line with a string `id` unique in its
  pack), layered over the packs it depends on. Later packs change earlier ones by id: a prefab
  file replaces the prefab, an entity replaces the entity with its id, `{"id", "removed": true}`
  removes one, a layer file with `"replace": true` drops the earlier layer of its name, and
  `world.json` fields merge field by field. A file of a pack that is a link leading out of its
  folder, a path with `..`, truncated JSON, an id used twice in one pack, a missing pack and a
  cycle are refused with a sentence that names the file or the chain. `file.new` and `file.open`
  close the project. The index lives in `.gamecraft-index/` inside the project folder when that
  is inside the write root (in memory otherwise); deleting it loses nothing. It is kept from
  one open to the next while its rows are what the project's files load as (`index.reused`:
  true when an open found them so), brought up to date with only what differs when the files
  changed (`index.written`, `index.removed`), made anew when the layout is another
  (`index.anew`), and brought up to date after `project.save` and before a `project.query`
  when the world changed (`project.new`, `project.open` and `pack.add_dependency` cannot be
  part of an atomic batch). `index` of an open answers `{location, rebuilt, reused, entities,
  prefabs, written, removed, anew, warning?, ms}` (the counts and `anew` when it rebuilt; a
  `warning` when the index could not be read and was made anew).

## MCP

`gamecraft-cli mcp` speaks the Model Context Protocol over stdio: JSON-RPC 2.0, one message per
line, revisions `2025-11-25` (offered first), `2025-06-18`, `2025-03-26` and `2024-11-05`
(`initialize` echoes the client's when it is one of these). Server name `gamecraft`. Methods:
`initialize`, `ping`, `tools/list`, `tools/call`, `resources/list`,
`resources/templates/list` (none), `resources/read`, `prompts/list`, `prompts/get`.
Notifications (no `id`) and responses get no reply. JSON-RPC batches (arrays) are refused.

Two kinds of error, as in 3DCraft: a request the server cannot act on (an unknown method,
`-32601`; an unknown tool, an unknown or ill-typed argument, `-32602`; invalid JSON, `-32700`;
not a JSON-RPC 2.0 request, `-32600`) is a JSON-RPC error, raised before anything runs; a
command that ran and failed is a result with `isError: true` and the message as text, so the
model reads it and corrects itself.

### Tools

| Tool | Arguments | Does |
|---|---|---|
| `command_list` | `{filter?, id?, brief? = false}` | `engine.commands`, as text |
| `command_run` | `{id \| command, params?, intent?}` | runs one command; the result as text (a picture of `view.render` without a path as an image block plus the rest as text); `_meta.ms` the wall-clock milliseconds |
| `command_batch` | `{steps: [{id \| command, params?, intent?}], stop_on_error? = true, terse? = false, atomic? = false, intent?}` | `batch`; a batch with a failed step is `isError`, with the report as its text |
| `doc_inspect` | `{entities? = true, limit? = 200, offset? = 0}` | `world.inspect`, as text |
| `doc_render_preview` | `{width? = 640, height? = 360, camera?, follow?}` | `view.render` without a path: an image block (`image/png`) and the renderer's info as text; at most 5 MB of PNG |

### Resources and prompt

| URI | Type | Holds |
|---|---|---|
| `gamecraft://world` | `application/json` | `world.inspect` of the current world |
| `gamecraft://guide` | `text/markdown` | the agent guide, [`agent.md`](agent.md) |
| `gamecraft://guide/game-master` | `text/markdown` | the game master's guide, [`guide/game-master.md`](guide/game-master.md) |

The prompt `build_world {description}` briefs an agent to build the described world with the
commands (plan in numbers, atomic batches), check it with `doc_inspect`, look at it with
`doc_render_preview`, try it by playing and save it. The prompt `direct_scenario {goal}`
briefs an agent to direct the running scenario towards `goal` as its game master: read
`gm.overview` every few seconds of game time, decide, act with world commands, `prefab.spawn`,
`gm.order`, `environment.set`, `clock.set` and `message.show`, step, keep it fair and fun, and
give each command an `intent`.

## Limits

| Limit | Value |
|---|---|
| A request line | 1048576 bytes (1 MiB); a longer line is answered with an error and skipped |
| A reply line | 8388608 bytes (8 MiB); a larger reply is an error that says to ask for less |
| Steps in one batch | 256 |
| A world file to open, a file of a project's pack | 512 MiB by default, set by the host (`--max-world-mb`); a project at most 512 MiB together, or the host's cap when it is higher |
| A model or texture asset | 64 MiB |
| A picture | 16 to 4096 pixels a side; a preview's PNG at most 5 MB |
| Entities in one `world.inspect` | 1000 (`limit`), paged with `offset` |
| Ticks in one `sim.step` | 36000 (600 s) |
| Colliders and rigid bodies in one physics world | 65536 (the terrain, the solid shapes and models, the bodies): a solid beyond it is left out and named once in `problems` |
| Problems kept | 100 sentences, each once; `problems_omitted` counts the rest |
| An expression of a trigger (its `if`, or a command parameter) | 2000 characters; nested 64 levels (31 calls in a row); 10 000 operations; a string of 8192 bytes |
| Connections of a window's control socket | one at a time; a client that does not read its replies loses its connection after 30 s |

`methods` lists the first three as `limits: {requestBytes, replyBytes, batchSteps}`.

## Control channel

A window that is open is driven while a person walks in it. Natively the window takes the
JSON-lines protocol on stdin (`gamecraft --stdin`, replies on stdout) and on a **control
socket**:

```sh
gamecraft --control /tmp/gamecraft.sock worlds/valley.gamecraft &
gamecraft-cli mcp --bridge /tmp/gamecraft.sock
```

- **The socket** is a Unix domain socket at the path `--control` names (native and Unix; a named
  pipe is planned for Windows, `decisions.md`). It takes the same lines as `serve` and as
  `--stdin`: one request per line, one reply per line on the same connection, the same limits and
  the same errors. A blank line gets no reply. Nothing listens on a network port: the socket is a
  file, and who may connect to it is who may open that file. The window says the path on stderr
  when it starts; an absolute path is safest, as the bridge may start from another folder.
- **One connection at a time.** The window answers whoever is connected, in the order the lines
  arrive; a second client waits until the first disconnects. A client that stops reading its
  replies loses its connection after 30 s: the window never waits on a client. A script can be
  that client too, with the lines of this protocol (for example `socat -
  UNIX-CONNECT:/tmp/gamecraft.sock`).
- **Between two frames.** Each line runs on the window's own session between two of its frames,
  which is a tick boundary: the journal records it with its tick (`journal.get`), and a replay
  of that journal ends on the state hash the window answers. The `--stdin` lines run the same
  way. A line wakes the window, so a window that is hidden still answers.
- **The window's host.** Commands run with what the window allows, and the listing's `enabled`
  says so for each: its automation writes nothing (`file.save`, `journal.save` and `view.render`
  with a path are refused), reads a world file or a project only in the folder of the one that is
  open, has no second renderer (`view.render` is disabled: the window's frame is
  `view.screenshot`) and no index. `sim.stop` stops the window's play (F5 starts it again) and
  `edit.undo` is refused while it plays.
- **A stale socket file** (a window that crashed) is taken over by the next window on the same
  path; a window that listens there already is not, and the new window says so and stops.

**The bridge**, `gamecraft-cli mcp --bridge PATH`, is the MCP server with its tools on the
window's session. `initialize`, `tools/list`, the prompts and the guides are its own (its
instructions tell the model it is in a window); every other call goes to the window over its
socket and the answer comes back unchanged: `command_list` is `engine.commands` there,
`command_run` is `engine.execute`, `command_batch` is `batch`, `doc_inspect` and the resource
`gamecraft://world` are `world.inspect`. Over the bridge `doc_render_preview` is the window's own
frame (`view.screenshot`): `camera`, `follow`, `width` and `height` are refused with a sentence.
The window steps the simulation itself while the person plays, so `sim.step` is rarely needed.
The bridge connects at its first call, and again after a connection broke: a window that is
missing or was closed is an error of the call that needed it, naming the path and
`gamecraft --control`, and the server carries on, so the window can be started in the meantime.
Nothing else is given with `--bridge`: the window brings its world and its folders.

## Differences from VisionCraft and 3DCraft

- **The commands are GameCraft's**: a world of terrain, environment and entities with
  components, and play commands (`sim.*`) whose world commands steer a running simulation.
  Every listed command has a `scope` (`world`, `query`, `play`, `host`), and a parameter's
  `type` is a one-word name (`point3`, `entity`).
- **Host commands are specs too**: `file.*`, `edit.*` and `view.render` are checked and listed
  exactly as the engine's commands, with the same error sentences.
- **No agent log.** `intent` is accepted and checked, not recorded; there is no `agent.log`
  command.
- **No `stopOnBreak`** (a GameCraft world has no features that break); a batch takes
  `stopOnError`, `terse`, `atomic` and `intent`.
- **`engine.commands` with an unknown `id`** is an error naming the nearest id, not an empty
  list; `command_list` has no `enabled_only`.
- **`command_run` and MCP batch steps** take the command as `id` (as VisionCraft) or as
  `command` (as the JSON-lines protocol); not both.
- **Tools.** `doc_inspect` runs `world.inspect`; `doc_render_preview` takes a picture size, a
  `camera` (given by numbers, or a camera of the world by its entity) or a `follow` (no quality
  or photo settings); there is no window tool
  `control_call`. Resources are `gamecraft://world`, `gamecraft://guide` and
  `gamecraft://guide/game-master`; the prompts are `build_world` and `direct_scenario`.
- **Paths** need a root: there is no unrestricted mode, and the existing parent folder is
  resolved with its links before the check.
- **The control channel is a Unix domain socket** of the window (`--control`), one connection at
  a time, with `mcp --bridge` for an MCP client; there is no window tool `control_call`, and the
  window's frame is the command `view.screenshot`.
