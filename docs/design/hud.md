# The HUD as data

What the player sees laid over the world (ammunition, stance, a compass, a prompt, a hit marker,
the screen turning red) is not code of the window. It is a **profile**: a JSON file of a pack that
lists widgets, each bound to a named value of the player character. A pack ships profiles, the
player or the window chooses one, and a picture (`view.render {hud}`) draws exactly what the
window draws. The engine ships one profile of its own, `builtin`.

A widget may also be bound to a **world variable** (`var.score`) and show a number or words a
pack's script put there, and a `notices` widget shows the **notices** a script, a trigger or a
game master gives the players (`message.show`): the interface reads what the scenario does, and
nothing of it is a second store (*Bindings*, *Notices*).

## Where things live

| Layer | What |
|---|---|
| `gamecraft-project` (L2) | the profile types, parsing and validation (`hud.rs`), the evaluation of widgets against binding values (pure), the built-in profile (`hud_builtin.json`), the `hud` key of `pack.json` |
| `gamecraft-engine` (L3) | the bindings (`hud_cmds.rs`: the character's state by name), what the HUD remembers of the last seconds, the commands `hud.list`, `hud.set`, `hud.state`, `hud.check` |
| `gamecraft-render` (L4) | `hud.rs`: paints the evaluated widgets with egui over the frame and draws the screen effects as full-frame sprite quads under them; `ui.rs`: the small egui layer the HUD and the inventory screen share: a context per frame, pack images as textures, egui-wgpu painting into a live frame or a picture |
| the window, `view.render` | hand the renderer `HudFrame` (profile + what each widget shows) every frame or picture |

The chosen profile and the memory of the bindings are **outside the world, the state hash and the
journal**: they are the window's (the session's), like the camera. No world changes its hash.

## The pack

`pack.json`:

```json
"hud": {"profiles": ["hud/sparse.json", "hud/assisted.json"], "default": "sparse"}
```

A later pack replaces a profile of the same id. A pack without profiles gets `builtin`.
`view.set {hud_profiles: ["sparse"]}` narrows the profiles a world allows (empty allows all);
`hud.set` refuses another one and names the allowed ones. The profile in use is the choice if
allowed, else the default if allowed, else the first allowed, else `builtin`.

## A bundle

An exported game carries its interface, its HUD profiles and its menus (`design/ui.md`), as it
carries its languages (`design/locale.md`, *A bundle*; 2026-12-16):

- **Linux and Windows** mirror the project's packs, each with the profile files its manifest
  names and its `menus/` folder, and the window opens the project.
- **The Web** is one world file. `project.export {with_assets: true}` writes the project's
  interface beside it: each profile as `hud/<id>.json` and each menu as `menus/<id>.json`,
  layered by id (a later pack's profile or menu is the one written), with the text the file has
  in its pack; the engine's own menus and the built-in profile are left out because every host
  has them. The manifest beside the file (`pack.json`, the pack `export`, which also names the
  sounds) lists the profiles and the one a window starts with as its `hud`; the images a
  profile names are copied into `assets/` with their records. The answer's `interface` is
  `{manifest, profiles, default, menus, written}`. The bundle's marker names them for the page
  (`hud`, as a `pack.json` writes it, and `menus`, the ids): the page fetches each file beside
  the world file and hands the session one catalog of profiles and one of menus, the pack's
  over the engine's own, before its first frame; a start menu that is open is opened again, so
  the game's own `start` is the one shown. When a file cannot be fetched or read, that is told
  on the console and the page keeps the engine's HUD and menus whole.
- **A world file finds its interface through its pack** (`file.open`: the window, `run`,
  `render`, `play`): the pack given, the host's own or the one above the file gives its
  profiles and its menus as a project's packs do, and so does the manifest an export wrote
  beside the file (a folder with menus and no manifest, found `beside`, gives its menus).
  `file.open`'s `pack.hud` and `pack.menus` name them; `hud.list` and `menu.list` of an
  exported world file list what the project's do, under the pack `export`. A profile or a menu
  that cannot be read is an error naming the file, as it is for a project; `pack: null` and a
  new world have the engine's own.

The loading screens go the same way (2026-12-24): `loading/<id>.json` beside the world file with
their images in `assets/`, named by the marker's `catalogs` (`design/formats.md`, *A bundled
game*), so the page and the native window show the game's own.

The export is checked: what the exported world file lists is compared with the project's by id
(menus, profiles, map sheets, state machines, road markings, effect presets, actions), and its
languages with how much each says.

## A profile file

```json
{"gamecraft_hud": 1, "id": "sparse", "name": "Sparse", "inventory_rounds": false,
 "widgets": [ {"kind": "text", "anchor": "bottom_right", "offset": [-0.02, -0.03],
               "size": 0.022, "bind": "weapon.mode", "format": "{upper}"} ]}
```

Every widget has `kind`, `anchor` (`top_left`, `top`, `top_right`, `left`, `center`, `right`,
`bottom_left`, `bottom`, `bottom_right`), `offset` `[x, y]` and `size`, **as shares of the frame's
height** (so the HUD scales with the picture), `bind` (a binding name), `when` (a condition),
`views` (`first`, `third`). The widget leans on its anchor: a right anchor puts its right edge
there.

| Kind | Draws | Own fields |
|---|---|---|
| `text` | the bound value as words | `format`, `bands`, `color`, `role`, `backing` |
| `icon` | a pack image picked by the value | `images` (value to path), `image`, `color`, `role` |
| `bar` | a share as a filled bar | `range`, `length`, `vertical`, `color`, `role`, `back_color` |
| `compass_tape` | a strip of headings with the heading under a mark | `span_deg`, `length`, `labels`, `color`, `role` |
| `prompt` | the bound key's name in a frame and the bound words | `key_action`, `image` (a key frame image behind the key name), `color`, `role` |
| `marker` | a hit marker fading over `fade_s` | `image`, `fade_s`, `color`, `role` |
| `arc` | (since 2026-12-05) a dotted line **in the world** through the points of its binding: where the body in the character's hands would go if it left now, hidden behind whatever stands between it and the eye, as the body would be; its `size` (0.006) is a dot's thickness, its alpha fading to 0.65 of the colour's at the far end; only `throw.arc` feeds it | `color`, `role` |
| `screen_effect` | `vignette`, `veil`, `desaturate`, `blur`, `flash` over the frame | `effect`, `color`, `role`, `curve` |
| `notices` | the notices showing for the character, the newest first, at most `lines` of them, each fading out over `fade_s` before it goes; reads no binding | `lines` (1 to 8, 4), `fade_s` (0 to 60 s, 0.5), `color`, `role`, `backing` |

**`format`**: `{}` the value, `{upper}`, `{0}` to `{6}` the value with that many decimals
(a number that rounds to zero has no sign: a parked vehicle reads `0 km/h`, never `-0`),
`{name}` another binding, `{{` and `}}` braces. Or a text **by key**: `{"key": "hud.dead",
"args": {"partly": {"bind": "weapon.pouch.partly"}}}` (`design/locale.md`), resolved in the
language in use with the bound value as `{value}` and each argument a value or a binding's; a
band's words and the profile's `name` take the same. The built-in profile names keys only, so it
speaks every language the engine ships. **`role`**: what the colour is for, `friend`, `foe`,
`warning`, `objective` or `health`; under a palette other than the default the palette's colour
for the role replaces the pack's (`design/locale.md`, *The palettes*). **`bands`**: `[[from, "words"], ...]` the first
band whose lower bound the number reaches (for "magazine by feel"). **`curve`**: points
`[[value, strength], ...]` the bound number is mapped through, linearly between points.
**`when`**: `{bind, op, value}` (`==`, `!=`, `<`, `<=`, `>`, `>=`) or `{all: [...]}` or
`{any: [...]}`, compared as scenario conditions are (null equals null).

A widget bound to a binding that reads `null`, or whose `when` fails, or whose view is not the
camera's, is not drawn.

Profile files are hostile input: every error names the file, the widget index, the field and the
valid values. Caps: 16 profiles, 64 widgets, 256 KiB a file, 16 bands, 32 images, 128 characters
of text.

## Bindings

| Binding | Reads |
|---|---|
| `weapon.name`, `weapon.mode` | the weapon in the hands (`null` without `weapons` or a launcher), its fire mode |
| `weapon.magazine.rounds`, `.capacity`, `.share`, `.round_top` | the magazine the weapon in the hands fires from: a fed weapon's is the item in its well (`rounds` what is left, a chambered round included; `capacity` the magazine's own, `null` with an empty well, and then no `share`); a plain launcher's or a weapon slot's is its own; `round_top` the next round's ammunition |
| `weapon.reloading`, `weapon.switching`, `weapon.checking` | booleans; `checking` is true for 3 s after `hud.check` |
| `weapon.recent` | true for 3 s after a shot, reload, mode change or check (what the old HUD used to show the ammunition) |
| `stance` | `stand`, `crouch`, `prone` |
| `health.share`, `health.down`, `health.bleeding` | 0 to 1; bleeding is the rate over 500 ml/min, 0 when not bleeding |
| `health.dead`, `health.down_dies_in_s` | dead is health 0 without a record of being down and alive (`design/ballistics.md`, *Down, revive and die*: a world without the `incapacitation` block, a death while down, the document while editing); the clock is how long a character down and alive has before it bleeds out, whole seconds rounded up, `null` when it is stabilised or not down and alive. The built-in profile says "YOU ARE DOWN" with the clock (or that it is stabilised) for the one, "YOU ARE DEAD" for the other |
| `heading_deg` | 0 to 360, north 0, clockwise |
| `interact.prompt` | the prompt of the interactable the character would reach and face now, the one `interact` acts on: an `interactable`'s own, a lootable body's `loot_prompt`, an item on the ground's `pickup_prompt` (`design/inventory.md`); `null` when there is none |
| `hit.marker_s` | seconds since a shot of this character hit something |
| `damage.flash_s` | counts down 0.4 s after the character was hit |
| `death.killer`, `death.killer_m`, `death.s` | who brought the character down, how far, and seconds since |
| `breath.share`, `breath.left_s`, `breath.under`, `breath.eye_depth_m` | (since 2026-12-08; any character's whose head is under water since 2026-12-09, a wader's as a diver's) the breath of a character under water (`design/water.md`, *Diving and breath*): the share of its breath it has left (0 to 1) and how many seconds, whether its eye is under the surface and how deep it is in metres; `null` while the character keeps no breath (out of the water and whole), and then a widget bound to one is not drawn |
| `held.body`, `throw.charge`, `throw.arc` | (since 2026-12-05) the rigid body in the character's hands (`design/physics.md`, *Pick up and throw*): its name (or `entity <id>`), how far a throw is charged (0 to 1), and the arc the body would fly as a list of points `[[x, y, z], ...]` in metres (the first where it is held, the last where it lands: the same maths as the simulation's step, so a `view.render` shows the body land where the dots end). All three read `null` with empty hands, so their widgets are not drawn |
| `record.<name>` | (since 2026-12-07) the record `name` of the player's runs beside the world (`record.set`, `design/records.md`): a number; `null` until it is set and after `record.remove`, and then a widget bound to it is not drawn |
| `vehicle.speed_mps`, `vehicle.speed_kmh`, `vehicle.gear`, `vehicle.engine_rpm` | (since 2026-12-07) the vehicle the character is seated in (`vehicle.enter`, `design/vehicle-dynamics.md`): how fast it moves in m/s and in km/h, the gear in use (a negative one is reverse) and the engine's turns per minute; `null` on foot, and the last two for a vehicle without a drivetrain. The built-in profile
(since 2026-12-08) has a dashboard at the bottom left: `{0} km/h` bound to `vehicle.speed_kmh`
and the gear in words bound to `vehicle.gear` (`hud.gear_forward`, `hud.gear_neutral`,
`hud.gear_reverse`: "Gear 3", "Neutral", "Reverse"), drawn only while the character sits in a
vehicle; in a picture whose camera follows the vehicle, of the character seated in it (*Pictures and `hud.state`*) |
| `wounds.count`, `wounds.untreated`, `wounds.worst`, `wounds.worst_ml_per_min`, `wounds.worst_dressed` | (since 2026-12-30) the wounds of the character (`design/ballistics.md`, *Treatment by one key*): how many of its zones bleed now, how many of those have neither a tourniquet nor a dressing on, the zone that bleeds most now and how fast, in mL/min, and whether a dressing is on it. The numbers are `sim.state`'s `wounds`, read from the simulation's record; `wounds.worst*` read `null` while no zone bleeds, and then a widget bound to one is not drawn |
| `wounds.blood_lost_ml` | (since 2026-12-30) what the character has lost to its wounds so far, in mL, as `sim.state` says it (`blood_lost_ml`): the number the down tick is counted from; 0 while it does not bleed |
| `applying.kind`, `applying.zone`, `applying.progress`, `applying.left_s`, `applying.target` | (since 2026-12-30) the treatment the character applies itself, as `sim.state` lists it under `applying`: the kind (`tourniquet`, `dressing`, `splint`, `heal`, `revive`), the zone (`""` for a heal), how far it is (0 to 1, the time to get the item out of its slot included), the seconds until it is done, and for whom (the name of the one treated, or `entity <id>`: the character itself for self-aid). All read `null` while it applies none |
| `treating.kind`, `treating.zone`, `treating.progress`, `treating.left_s`, `treating.by` | (since 2026-12-30) the treatment applied to the character, as `sim.state` lists it under `treating`: the same four, and `by` the treater's name (or `entity <id>`). `null` while none is; for self-aid both sets are drawn. A menu's `when` reads the same through the expressions `treating(e)`, `treating_kind(e)` and their kin (`design/scenarios.md`) |
| `var.<name>` | (since 2026-12-05) the world variable `name` of `vars` (`design/scenarios.md`): a number, a boolean or a text, as a rule counts into it (`var.set`, a script, a trigger), read from the running world while it plays and from the document otherwise; `null` until it is set and after `var.remove`, and then the widget is not drawn |
| `weapon.chambered`, `weapon.pouch.full`, `weapon.pouch.partly`, `load.counted_kg`, `held.item`, `held.view` | **read `null` until the mechanisms exist** (chamber, pouch by feel, counted load, held item: items and containers, slice 1 and 5) |

**An aim arc** is a pack's choice, off until its profile has the widget:

```json
{"kind": "arc", "bind": "throw.arc", "size": 0.008, "color": [1.0, 0.45, 0.15, 0.95]}
{"kind": "bar", "bind": "throw.charge", "range": [0, 1], "length": 0.2, "anchor": "bottom", "offset": [0, -0.08]}
```

The line is drawn by the renderer among its world lines (depth-tested), not by egui over the
frame: a picture from `view.render` has it too. A bar bound to `throw.charge` shows how far the
throw is charged while the primary action is held.

**A world variable** is read as any binding is, in the document when nothing is played and in the
running world while it is: a widget bound to `var.score` is not drawn until the variable exists,
and shows its value then (a text as words, a number with `{}` or `{N}` decimals, a bar as a
share, an icon by the value's reading). A variable may hold any of the three kinds, so every kind
of widget takes one; while it holds a kind the widget cannot draw (a text where a bar wants a
number) the widget is not drawn. A `when`, a `{var.other}` of a `format` and a `{"bind":
"var.other"}` argument of a text by key read one too. The name is the variable's as the world
names it (at most 200 characters, one that is not a space); `var.` alone or `var.   ` is
refused naming `bind`. So a pack's script counts (`emit("var.set", #{name: "score", add: 1})`)
and the HUD shows the score: there is no counter of the HUD's own.

A world that is not played reads the document: the document's launcher and health, no memory of
shots or hits, no interactable. For a character with weapon slots the document's weapon in its
hands is read too: the well's magazine as written (its rounds over its capacity).

## Notices

A **notice** is a line a script, a trigger or a game master shows the players: `message.show
{text, to?, seconds?, role?}` (`design/scenarios.md`, *Messages*), the one command there is; a
script emits it (`emit("message.show", #{text: "Level 2.", seconds: 3, role: "objective"})`), a
trigger's step or the game master sends it. `role` is what the line is for, `objective`,
`warning`, `friend`, `foe` or `health`, and colours it: the palette's colour for the role under
every palette, the default's too (`design/locale.md`, *The palettes*), so a warning is orange
whatever the profile's words are. A line without a role has the widget's colour.

A `notices` widget shows them for its character: the messages addressed to it (to it, to a tag
it has, or to everyone) that still show, the newest first, at most `lines` of them, each with a
backing when the widget names one, fading out over the last `fade_s` seconds before it goes
(`fade_s: 0`: it goes at once). The block leans on its anchor as any widget does: a top anchor
stacks the lines downward from it, a bottom anchor upwards to it; each line is centred on a
`top` or `bottom` anchor and flush left on a `top_left` one. A line too wide for the frame is
cut after a whole glyph with `...` (at most 256 characters are laid out). Its `when` and `views`
hold as for any widget.

Notices are **presentation, outside the world, the state hash and the journal**, as the HUD's
memory is: a message is kept in the session's play log with the tick it goes at, thrown away
with the log when the simulation stops, and the state hash (the simulation's) never walks it. A
message an agent sends is journaled as before (`journal.md`), so a replay shows it again; a
message a script or a trigger shows is derived from the journaled tick, as every emitted command
is. The messages of a script that counts are not: the count is a variable, the world's, hashed.

## Pictures and `hud.state`

`hud.state {for?, profile?, view?}` answers, per widget, its kind, binding, value, text, image,
strength, key, the `lines` of a `notices` widget (`{text, text_key?, role, left_s}`) and whether
it is **drawn**: it is the oracle tests read, and what the renderer draws is exactly this list.
`notices` lists every notice showing for the character, oldest first, as `message.show` answers
it with `left_s`, how long it still has in seconds (0 at the tick it goes). `view.render {hud:
"<id>"}` draws that profile for the followed character and answers `hud: {profile, for, drawn}`.

**Whose HUD a vehicle's camera shows** (2026-12-08). A HUD is always a character's, so a camera
that follows a vehicle (`follow` of the vehicle, or a world camera's `target`) shows the HUD of
the character seated in it that the view belongs to: the player's character (the world's first
character in id order, the one the window follows) when it sits in this vehicle, else the
occupant of the driver's seat, else that of the first occupied seat in seat order. A vehicle
nobody sits in (a document's, one whose seats are free or that has none) shows the player's
character on foot: no dashboard, no error; a world without a character shows nobody's. One rule
in the engine (`Session::hud_character_of`), which `hud.state {for: <vehicle>}` answers and the
window and the picture draw by, so they cannot drift apart. A speed or an engine speed that is
not a finite number reads `null` and draws nothing.

The key name on a prompt comes from the host's controls (`ActionMap::key_label`): `interact`
bound to `KeyE` shows `E`.

## egui

The widgets are painted with egui (0.38; MIT/Apache-2.0), not a toolkit of our own. `ui.rs` runs
an `egui::Context` headless (no window, no input) for one frame at one point to the pixel, and
`egui-wgpu` paints the result over the live frame or over a picture's pixels; egui blends
in gamma space, so a still is painted through a non-sRGB view of its texture, and egui-wgpu
converts in its shader on the window's sRGB surface. The window and `view.render` run the same code. The window feeds the
inventory screen through its own pointer path, not egui-winit (`design/ui.md`). Screen effects stay renderer
passes.

## Approximations

- `desaturate` is drawn as a grey veil: it lowers colour and contrast, it does not convert to
  luminance.
- `blur` is drawn as a haze with a soft edge; the frame is not filtered.
- `vignette`, `veil` and `flash` are drawn as they say (the vignette is nested edge strips).
- The text is the pack's font when its pack names one (`design/ui.md`, *Fonts*), else egui's
  default font (every glyph, lower case included); a character the pack's font lacks is drawn
  by egui's and told. A text widget's `size` is the height of its capitals as a share of the
  frame's height; the font's em size is 1.4 times that.

## Input actions

`check_magazine` (calls `hud.check`) and `inventory` (opens and closes the inventory screen,
`design/ui.md`) are bindable actions in the controls (`design/controls.md`), with
no default key.

## Built-in profile

`builtin` reproduces the old window HUD by its design: fire mode, magazine and pouch by feel
(shown for 3 s after a shot, reload, mode change or check), the empty and reloading warnings, the
hit vignette, the death screen (veil, "YOU ARE DEAD", killer and distance, restart line), and the
notices top centre (four lines, fading over half a second). The
base this slice was built on no longer held the old hard-coded drawing, and the letters are
egui's now, so the profile follows its design and thresholds and the tests check **layout and
content** (`hud.state` values; positions and sizes of the painted shapes within a tolerance; the
text), not pixels against the old drawing.

## Loading screens

(2026-12-22.) What the window shows while a world opens, a save loads, a start menu's Play
opens a world, a session is joined, or the scene is built whole again. Before, the first frame
built the whole scene and the window showed nothing for as long as that took (about 20 s for
Spoilbank on a fast desktop: the plan of the far levels and its 560 plants). Now the window
keeps pumping its events, draws a loading screen with a bar that only moves forward, the stage
in words and a count, and builds the scene from what the slices made.

**The window opens first** (2026-12-26; `apps/gamecraft/src/opening.rs`). A large project takes
seconds to read, and the window used to open only after it. Now a native window opens at once and a
thread of its own reads the game (`game::ReadGame`): first the *cover*
(`gamecraft_automation::cover`), the small files that say what the loading screen looks like (each
pack's `pack.json`, `loading/`, `lang/` and `world.json`, the fonts and the screen's own images; a
few milliseconds), then the project, which moves to the window's thread as plain data
(`Host::detach`). The window draws the loading screen of a game without a world. It has the engine's
look until the cover is read, and the first picture waits up to 150 ms for that, so that a pack's
own screen is as a rule the first thing there is to see. The player's language, settings and full
screen hold from the first picture on. The stage `project` counts the files parsed and the models
measured (`gamecraft_project::steps`); the pictures come at the pace of a loading's slices (below), to
leave the reading the machine, and the pipelines every frame needs are compiled meanwhile.
The loading that follows goes on under the same screen and the same bar.
What is wrong with a project is told on that screen, under its own look (written smaller where the
sentence is long, the files by their paths from the game's folder on), with a **Close** button (a
click on it, Escape or Enter), and on the standard error; the program ends with 2, as it did. A
window that is driven through `--stdin` or `--control` closes at once instead: nobody may be
looking. Control lines wait until the game is there. A path that is not there, or an option that is
wrong, still ends the program before a window opens.

**How the window loads** (`apps/gamecraft/src/loading.rs`). A frame whose sync would build the
scene whole (`WorldRenderer::foretell` says `scene`) begins a *preparation* instead
(`WorldRenderer::begin_preparation`): the plants of which the build would make the farthest
level (for the plan of the far levels) or the own mesh because the renderer's caches do not hold
it. Each is read from the project's cache folder where it is kept, else generated by the
machine's threads, both levels off one skeleton, and kept (`design/projects.md`). A frame hands
recipes to the threads and takes what they made for a slice (`prepare_some`), draws the loading
screen and goes back to the event loop. A slice is `SLICE_MS` (12 ms), and in a native window longer
where a picture of the screen costs more than a twentieth of it, up to `LONG_SLICE_MS` (100 ms), so
that the pictures take about 5 % of the window's own work (`GameView::slice_ms`, 2026-12-26); while
it only waits for threads, they follow one another freely. In the browser, which has no threads, it
generates the plants itself for `SLICE_MS`, and one plant more. When every plant is made, the next frame's sync builds the scene from the caches: it generates no plant, and what it
draws is a whole build's to the pixel, because the caches hold the same plants from the same
recipes and the build asks for each again in its own order (`tests/loading_screen.rs` compares
the counts and the bytes of the picture). Models, the ground and the rest of the build stay in
the build itself: they are a small part of it. On the first open the `files` stage counts the
world's model files in, and the scene is built when they are all there, so a window opens on the
whole picture.
The count moves with each file that was read, though the view is given a batch whole, and a later
loading counts its own files alone (2026-12-25; it stood at 0 until the last file was in).

**While cells are streamed** (2026-12-25; `design/streaming.md`; a page always does), the screen
stays until what the player sees at the start is there: the ground and what stands in the cells
round the camera. The view is placed there first and the preparation makes the plants of those
cells alone. When a world opens they are every cell of the round, as the first picture always had
them; before, that build held the page in one frame, with no screen. When a game starts, and the
player may be far from where its menu looked, they are the cells within `START_NEAR_M` (500 m on
the ground, `apps/gamecraft/src/loading.rs`; a smaller radius or a memory budget holds); what is
farther comes in while the game is played, by the frames' budgets. A loading waits for the files
the world names, on a page also those a start came to name, but not for ever: when none came in for
`FILES_PATIENCE_MS` (20 s) the game goes on without the missing ones, says so, and shows them when
they come. A page counts a file as missing when the server has not begun to answer after 30 s.
A page also loads between its frames: after the first one the browser gives none for seconds, while
its graphics process compiles the pipelines, and the plants are made meanwhile.

A page has fetched most of its files before there is a window to draw a loading screen in. Its
card shows them meanwhile (2026-12-25; `apps/gamecraft/src/files_bar.rs`): the words of the `files`
stage in the player's language, the count and a bar, a step for each file, had or not. The world
and the game's marker name most files at once; a model names its textures when it is there, which
makes the total grow. So a step moves the bar by an even share of what it has left: more files make
it slower, and never move it back. The card's title is the game's name, as the loading screen's is.
Until the files are counted its bar has no end and there are no words. The files fill the bar to
`files_bar::SHARE` (a half), and the loading screen's bar goes on from there.

**Start** (2026-12-24; `apps/gamecraft/src/game/starting.rs`). Play on the start menu, `--play` and
a restart show the same screen. `sim.start` runs every trigger that waits for the start, and in a
game that places its units there that is seconds of work: the window begins it
(`Session::start_begin`) and goes on for a slice at each frame (`Session::start_some`), one of
the triggers' commands at a time, so one command is the longest a frame waits. The frame after the
press shows the screen with the stage `start`, which counts those commands. What starts is what
`sim.start` makes in one go, to the bit, and any command that comes in between finishes the start
first. Then the scene is prepared as at an opening, and no tick runs before the player sees the
world. A restart that takes less than 80 ms shows no screen. Keys, the pointer and the pads do
nothing until the screen is gone (`Game::behind_the_screen`, below), so none opens a menu behind
it; a start has no Back, as an opening has none. The window that hosts or joins a session starts in
one go. The screen's own picture and the pack's fonts are read ahead of every other file, so its
first frame has them.

**Whose the keys are** (2026-12-26; `apps/gamecraft/src/game/starting.rs`, `Game::behind_the_screen`).
While the screen is over a world the player has not seen yet, keys, the pointer and the pads are
nobody's: one that opens, a session that is joined, a game that starts, from the first frame of the
screen to the one that shows the menu or the world. Before, only a start's commands and its scene
were. A click behind an opening's screen reached the menu under it: a row of the pause menu had
opened another world, Quit asked its question behind the screen, and one more click closed the
window. P or the pad's Start during a first game's screen brought it up paused, before its start
menu was seen. One question answers for a start and for an opening now: what the view says of its
screen (`GameView::loading_unseen`, said once a frame with `Game::hold_input`) and the start's own.
A click that comes meanwhile is nobody's: it is not kept for when the screen is gone. Closing the
window is the window's own, a control line is the host's and Back on a failed loading is the
window's and the view's; none of them comes through the game's input, and all work as before. A
whole rebuild of a world that is shown already is not one of these: its old picture stays and the
player goes on under it.

**Held when the screen comes** (2026-12-26). A release that arrives behind the screen is nobody's
with the press, so what was held when the screen came would stay down: the left button went down
on a row that opened another world, came up behind the screen, and the game still held it (a
weapon fired at once); a movement key held while the world opened stayed down the same way. So
when the screen comes all that is held is let go, once, as when the window loses the keyboard
(`Game::hold_input`, `Game::release_keys`, `Game::release_mouse`): the keys, the buttons, the
menu's pressed row and dragged slider, the map's drag and the inventory's press. A key still held
then does not come back by itself: the platform's repeat of it is not a press.

**A join's way out** (2026-12-26). A server can take a connection and its handshake and then say
nothing: the link's reader waits for ever (the socket sets no read timeout once the handshake is
done) and nothing clocks the hello or the first state, so the join's screen would stand for ever,
with every key nobody's behind it. Escape is Back on a join's screen, through the way a failed
loading already uses (`GameView::loading_back`): the window leaves the session and the screen
goes. Enter is Back only on a loading that failed, whose button it presses. An opening and a
start have no Back. A join asked at once after the game is read (`--net` with a project, *The
window opens first*) has the join's screen from its first frame on, with the same way out: the
reading's screen gives way to it and its bar goes on from where the reading stood.

**The pipelines** (2026-12-25; `apps/gamecraft/src/pipelines.rs`). A graphics driver that has not
seen the scene's shaders compiles them, a minute of one core on a small machine at the first start
of a game. The window makes none of them before its first picture: the screen itself needs one
small pipeline of the interface. The others are compiled from the first frame on, beside the other
stages, on every thread of the machine but one; in a browser one at a time, the next
when the browser's graphics process is through with the one before. The list is what the world can
**come to need**, not what its first scene shows: what stands in it, and what its model files (those
of prefabs that are not placed too), its water, the weather, effects and blended marks can bring.
The scene that is built gets one more frame under the screen, for what characters hold and how
they stand, and a menu that comes from under it is whole at once, without its fade.
When the scene is built the stage `pipelines` counts how many of the list are compiled, and the
world is drawn when the last one is there. A change of quality shows the same stage: the scene
draws with other pipelines then. What a played world turns out to lack all
the same (a model file, or the first water, that nothing named at the start) is counted in
`view.stats` (`pipelines.late`): what stands in the world is never left out of the picture, so its
frame compiles what it needs and comes late, and only smoke, rain and other particles wait for a
thread to do it. A picture (`view.render`) is always whole.

**The stages**, in order: `project` (a native window's game read, above), `connect` and `snapshot` (a session is joined: the connection, then
the server's first state), `start` (what waits for the start of a game runs), `files` (the world's files read), `plan` (the plants of which
only the farthest level is wanted: those that do not stand; left out of the bar where there are
none), `plants` (those that stand, at both levels, and the textures of
every species), `scene` (the models, the terrain layers, the road materials and the images uploaded and
the far levels merged and uploaded, one after another and counted, then the build), `pipelines` (below), `done`. Each weighs a share of the
bar (`Stage::weight`; the plan and the plants are the dear ones) and the bar never moves back
(`Tracker`). A game that starts in a world that is built has the start's commands alone for its
bar (`Loader::start_alone`), which says what the count says; when a build follows all the same, it
goes on from where that bar was and fills the rest. A first open or a join shows the screen at
once; a whole rebuild of a world that is shown keeps the old picture for `SHOW_AFTER_MS` (250 ms) and shows the screen only when it takes
longer. A failure (a join refused, a bug while the plants are made) shows its sentence on the
screen with a **Back** button: a click on it, Escape or Enter, or `view.loading {back: true}`.
Back leaves a failed join, and builds a failed preparation's scene at once, as before.

**Readable by command** (rule 4). `view.loading` answers `{loading, stage, done, total, fraction,
elapsed_ms, error, cause, shown, slices, longest_slice_ms, screen, problems}` over the control
channel and MCP; after a loading it says the last one's end with `loading` false. A host without
a window loads nothing and says `window: false`. `view.render {loading: {screen?, stage?, done?,
total?, fraction?, error?, title?, elapsed_s?}}` draws a loading screen alone at any progress,
without loading anything: the preview of a screen while it is made.

### A loading screen file

A pack's loading screen is `loading/<id>.json`, in the HUD's vocabulary:

```json
{"gamecraft_loading": 1, "id": "default",
 "background": {"color": [0.1, 0.08, 0.05], "image": "ui/loading.jpg"},
 "tips": ["Dig where the soil is soft.", {"key": "mygame.tip.dump"}],
 "tip_s": 6,
 "widgets": [ {"kind": "bar", "bind": "loading.fraction", "anchor": "bottom", ...} ]}
```

| Field | What |
|---|---|
| `id` | the file's name; `default` is the one the window shows |
| `background` | `color` (0 to 1, the default a dark grey) and `image`, a PNG or JPEG inside the pack's `assets/`, drawn to cover the whole picture (cut, never stretched) |
| `tips` | at most 32, each words or `{"key": ...}`; one shows at a time, in turn, every `tip_s` seconds (1 to 120, 6) |
| `widgets` | HUD widgets exactly as a profile's (*A profile file*): `text`, `icon`, `bar`, ...; anchors, offsets, sizes, colours, roles, `when`, words by key |

The widgets bind to the loading's values by name:

| Binding | Value |
|---|---|
| `loading.title` | the game's name (the bundled game's, else the world's) |
| `loading.stage`, `loading.stage_id` | the stage in the language in use ("Generating plants"), and its id (`plants`) |
| `loading.done`, `loading.total`, `loading.count` | how much of the stage is done of how much, and "212 / 560" (`null` for a stage that is not counted) |
| `loading.fraction`, `loading.percent` | the whole's share done, 0 to 1 and 0 to 100, never moving back |
| `loading.elapsed_s` | seconds since loading began |
| `loading.tip` | the tip showing now; `null` without tips |
| `loading.failed`, `loading.error` | whether loading failed, and the sentence |
| `loading.leave` | how this screen can be left, as the names of the key and of the pad's button that are Back on it (`Escape`, or `Escape / Pad B` when a pad is in use; since 2026-12-27); `null` while it cannot be left (an opening, a start) and on a failure, whose button says so |

On the HUD they read `null`, so a HUD widget bound to one is never drawn. The failure's sentence
and the Back button are the engine's own panel, drawn over the screen's widgets whatever the
file says (in the lower middle, from 46 to about 72 percent of the height, so a title above it
stays readable), so a failure can always be read and left; a widget can show `loading.error`
too, and one with `when` `loading.failed == false` (the default's bar, stage, count and tip)
steps aside. While the screen says how it can be left (`loading.leave` set) the engine's own
screen shows no tip (`loading.tip` is `null`): its tips speak of the game ("Escape opens the
pause menu."), which is not true behind a join's screen, and under a line of the same key the
two read wrong (2026-12-27). A pack's own tips stay, whatever the screen says.

**A join's screen says how to leave it** (2026-12-27). The screen of a session being joined can
be left at every stage of the join (connecting, receiving the world, and after it failed), by
Escape and by the pad's Back button (the east button, B on most pads), to where the player came
from: the start menu they joined from, or the world that played. Before, only Escape got out,
and nothing on the screen said so; a player on a pad was stuck. The hint is not drawn beside the
screen but in its own document: the engine's `default` screen has a text widget bound to
`loading.leave`, at the bottom under the tip's place (which it has to itself while it is
shown, see the tip rule above), with the words by key `loading.leave` (*{value} leaves
this screen.*, `{value}` the binding's names); a pack that keeps the default's widgets keeps the
hint, and one that restyles its screen says it its own way or leaves the widget out. The pad's
button is named only once the platform dated an event of a pad, so a keyboard-only player never
reads of a pad. The window answers the press in `App::frame`: a new press of the pad's Back button
while the screen has a Back (`GameView::loading_has_back`) leaves it as Escape does
(`GameView::loading_back`); behind the screen the pad is nobody's otherwise
(`Game::behind_the_screen`). `view.render` shows the hint with `"leave": "Escape / Pad B"` in
its `loading` parameters.

The engine's own screen, `default`, is a file of this format
(`crates/gamecraft-project/src/loading_default.json`), read as a pack's is: a pack's
`loading/default.json` replaces it, and a pack may give up to 8 screens (`view.render {loading:
{screen}}` draws any of them). A file is hostile input: one that cannot be read is a sentence
naming the file and the field (`mine/loading/default.json: widgets[0].anchor: ...`), kept in
`view.loading`'s `problems`, and the screen before it (the engine's) is shown. A loading screen
never fails a project.

### Make your own loading screen

1. Put a file `loading/default.json` in your pack:

   ```json
   {
     "gamecraft_loading": 1,
     "id": "default",
     "background": {"color": [0.12, 0.1, 0.07], "image": "ui/loading.jpg"},
     "tips": ["Hold Shift to run.", "The dumper tips with T."],
     "widgets": [
       {"kind": "text", "anchor": "top_left", "offset": [0.05, 0.05], "size": 0.06,
        "bind": "loading.title", "color": [1, 0.9, 0.6, 1]},
       {"kind": "bar", "anchor": "bottom", "offset": [0, -0.08], "size": 0.012, "length": 1.5,
        "range": [0, 1], "bind": "loading.fraction", "color": [1, 0.75, 0.2, 1],
        "back_color": [0, 0, 0, 0.5], "when": {"bind": "loading.failed", "op": "==", "value": false}},
       {"kind": "text", "anchor": "bottom_left", "offset": [0.05, -0.11], "size": 0.022,
        "bind": "loading.stage"},
       {"kind": "text", "anchor": "bottom_right", "offset": [-0.05, -0.11], "size": 0.022,
        "bind": "loading.percent", "format": "{0} %"},
       {"kind": "text", "anchor": "top_right", "offset": [-0.05, 0.05], "size": 0.02,
        "bind": "loading.tip"}
     ]
   }
   ```

   (`ui/loading.jpg` is `assets/ui/loading.jpg` of the pack, with its licence record as every
   asset has.)
2. Look at it without loading anything, at any stage, in both languages:

   ```json
   {"command": "view.render", "params": {"path": "loading.png", "width": 1280, "height": 720,
     "loading": {"stage": "plants", "done": 212, "total": 560}}}
   ```

   and with `"error": "The session closed."` to see the failure's panel. The answer's
   `loading.drawn` counts the widgets drawn.
3. Open the world in the window. `view.loading` says what it loads; `problems` says what is
   wrong with the file if the engine's screen is shown instead.
