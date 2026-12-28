# gamecraft: the window

A person walks a character through a GameCraft world, natively and in the browser on WebGPU,
with plain winit on wgpu (no UI toolkit; menus and a heads-up display are M10). The session is
the source of truth: the window starts the simulation with `sim.start`, stores the player's
input with `sim.input` when it changes and advances it with `sim.step` at a fixed 60 ticks per
second, at most four ticks per frame; the picture is interpolated between the last two ticks.

## Natively

```sh
cargo run -p gamecraft --release                      # the engine's example valley
cargo run -p gamecraft --release -- my.gamecraft      # a world file
cargo run -p gamecraft --release -- --quality low     # low, medium (default) or high
cargo run -p gamecraft --release -- --shadow-filter pcss --shadow-radius 0.1   # soft sun shadows
cargo run -p gamecraft --release -- --invert-look     # a gamepad's right stick up looks down
cargo run -p gamecraft --release -- --view first PROJECT  # start in the first person
cargo run -p gamecraft --release -- --follow Scout my.gamecraft   # whom the camera follows
cargo run -p gamecraft --release -- --fov 90 PROJECT   # your own field of view, 30 to 120
```

A release (a tag `v*`, `.github/workflows/release.yml`) ships the window next to the CLI:
`gamecraft-<tag>-x86_64-linux`, built for Linux x86_64, with `SHA256SUMS` over the files of
the release (`docs/releasing.md`); it needs a Vulkan driver. The same release has the two in
one file that needs no install, `gamecraft-<tag>-x86_64.AppImage`: double-click it for the
window, or put `cli` first for the command line (`./gamecraft-<tag>-x86_64.AppImage cli --help`).
`gamecraft --version` prints the version without opening a window.

**The device asks the adapter for its buffer limits.** The window's wgpu device is asked for
wgpu's default limits with the three buffer limits (`maxBufferSize`,
`maxStorageBufferBindingSize`, `maxUniformBufferBindingSize`) set to what the adapter reports,
so a large world's buffers bind in one range where the adapter can hold them (a 256 MiB gather
on a desktop GPU); every other limit stays at the default, and an adapter is asked for nothing
it lacks (`docs/decisions.md`, 2026-11-29). In the browser the adapter reports the browser's
default limits, so there the device keeps them.

The first character in id order of the world shown is the player, or the character `--follow`
names (matched without regard to case and spaces around; a name no character has is refused, and
the sentence lists the characters). The window says on stderr whom it follows, before the first
frame (which a large world takes minutes to draw) and again whenever it changes:

```text
The window follows `Resident` (entity 524789), third person.
The window shows the whole world from above: the world `Centre` has no character to follow. Add one (entity.add with a `character` component) and the window follows it.
```

A world without a character is shown from above, whole (with `--follow`, a world whose
followed character is gone: the line then names it); a character added while it runs (a control
line on `--stdin` or `--control`, a trigger) is followed from the next frame. The player is looked
up, not searched for, every frame: a world of half a million entities costs one lookup.

**How the world is seen** is the world's rule (`view` in the document, `view.set`,
`world.inspect`): the view it starts in (`third_person`, the default, or `first_person`), whether
a player may choose the third person (`third_person`, default true), whether the first person
draws a crosshair (`crosshair`, default true) and how wide the player's camera sees
(`fov_y_deg`, 30 to 120, default 70). The window starts in that view, F1 and the pad's
select do nothing where the third person is forbidden (one line says why), and a `view.set` over
`--stdin` while it plays applies at once. `--view first|third` starts in that view instead, at
every start (F6 too), and is refused with a sentence where the world forbids it.
`--fov DEG` (natively) or `?fov=DEG` (browser) is the player's own field of view, in both views,
over the world's for one run; a value outside 30 to 120 is refused. A picture (`view.render`,
`gamecraft-cli render`) is taken from anywhere, with the field of view it is given: the rule
binds the window.

**The controls are data** (`docs/design/controls.md`): every action the window can be asked
for (`jump`, `fire`, `move_forward`, `stance_adjust`, ...) is bound to device inputs by an
action map in three layers, the top one that has an action giving its whole list: the engine's
defaults (the table below), a pack's `controls.json` (a game sets its own: R reloads, Ctrl and
the wheel adjust the stance, Q and E lean), and the user's own overrides. The commands
`input.actions`, `input.bind`, `input.unbind`, `input.reset` and `input.conflicts` read and
change the map over the control channel, for an agent and for the controls menu to come; a
window's keys follow at once. The user's layer is kept in `$XDG_CONFIG_HOME/gamecraft/
controls.json` (else `~/.config/gamecraft/controls.json`), in the browser in the page's local
storage. The default map:

| Action | Input | Does |
|---|---|---|
| `move_forward` | W +1, S -1, left stick up | walk forward / back (`forward`) |
| `move_right` | D +1, A -1, left stick right | strafe right / left (`right`) |
| `run` | Shift, left stick click | run (`run`) |
| `jump` | Space, south button | jump (`jump`) |
| `fire` | left mouse button, right trigger | fire the character's launcher (`fire`) once the pointer is locked; tracers, impact puffs and, in first person, a crosshair are drawn |
| `aim` | right mouse button (a click toggles), left trigger (held) | aim down the sights (`aiming`) once the pointer is locked: a click of the right button (pressed and let go within 200 ms) toggles the aim on its release, the pad's left trigger aims while it is held; in first person what the character carries moves over a quarter of a second from the hip to the eye, its sight on the line of sight, and the view narrows a little; the shots group four times tighter |
| `focus` | right mouse button held (200 ms) | focus while the aim button is held past a click: the view's field of view eases to 0.67 of what it was (what the weapon and its sight declare; an optic may declare no zoom) and the weapon's sway steadies; the aim is not toggled and the simulation hears nothing of it (`docs/design/held-weapon.md`, *Focus*) |
| `raise_held` | B, north button | raise the held item's view of its own (`design/held-weapon.md`, *Held view*): binoculars narrow the field of view and lay their reticle over the picture, a compass swings its card; while raised the character walks and neither fires nor aims; a `toggle` where a controls file binds it so; with a weapon in the hands and no view item it lowers the weapon on a toggle instead (`design/held-weapon.md`, *Lowered on a toggle*): nothing fires until it is up |
| `map` | M, east button | open the map screen (`design/map.md`): the pack's sheet full-screen, panned and zoomed with the mouse, its grid read under the cursor, the held compass laid on it, the tools cycled with `map_tool`; M or Esc closes it; while it is open the character walks and neither fires nor aims |
| `map_tool` | Tab, direction pad right | while the map is open (silent otherwise): the map's next tool: none (a drag pans), ruler, protractor, pencil (draws on the sheet), marker (press, type its text, Enter) |
| `map_erase` | Delete, direction pad left | while the map is open: erase the last line or marker put on the map |
| `mute` | Ctrl+M | mute or unmute the sound (the plain M is the map's) |
| `reload` | nothing by default | reload (`reload`, not yet in `sim.input`) |
| `look_x`, `look_y` | the mouse's movement, the right stick | turn (the input's `yaw_deg`) and look up and down (the camera, and the input's `pitch_deg` for a launcher); click the window to lock the pointer. As far as the camera in use takes it (`docs/design/camera.md`, *Look*: a camera the world places (`fixed`, `follow`, `top_down`) takes none unless its block says `look: "yaw"` or `"free"`, and then the pointer stays free |
| `free_look` | Alt held (200 ms), or Alt double-tapped (300 ms) | free look: the mouse turns the head, not the body (`head_yaw_deg`, `head_pitch_deg`); the view follows the head |
| `crouch`, `prone` | nothing by default | the stance (`stance`: `crouch`, `prone`, and `stand` when let go) |
| `stance_up`, `stance_down` | nothing by default | one stance notch up or down on the press (`stance_adjust`) |
| `stance_adjust` | nothing by default | a stance axis: one notch a tick, in the axis's direction (`stance_adjust`); Ctrl and the wheel in a pack's example |
| `pace_adjust` | the wheel: up a step faster, down a step slower | the walking pace in steps of a quarter, from a quarter of the walk to the whole of it (`pace_adjust`); a pack that wants the plain wheel for something else unbinds it |
| `lean_left`, `lean_right`, `lean_adjust` | nothing by default | lean to that side while held, on from the set lean (`lean_adjust`) |
| `toggle_view` | F1, select | first or third person (nothing where the world forbids the third person) |
| `interact` | E, west button | interact (`sim.input`'s `interact`) |
| `pause` | P, start | pause |
| `quick_save` | F5 | save the running game for the open world in its slot `quick` (`quick.json` in the save root: the project's `saves/<world>/`, else the user's data folder; `sim.saves` lists the root and the slots) |
| `quick_load` | F9 | load the running game from that save |
| `restart` | F6 | restart the simulation from the document, in the starting view again |
| `release` | Esc | release the pointer |

F3 is no action: it says in the window's title what its last frames cost, stage by stage (the
same numbers as `view.stats` over the control channel), and F3 again says nothing. A controls
file that binds F3 has the key.

A binding may carry modifiers (`ctrl+WheelUp`), a trigger (`press`, `release`, `hold`,
`click`, `toggle`, `double_tap`, `long_press`) and, for an axis, a scale. Two actions on one
input are a conflict that `input.conflicts` reports; nothing is overwritten. A `click` of one
action beside a `hold` of another on the same button is no conflict: a press is one or the
other (how the right mouse button aims on a click and focuses on a hold,
`docs/design/controls.md`). A controls file may say how long a hold is (`"hold_ms": 200`).

### The game master's mode

A world turns it on with its `view` rule (`game_master: true`, off by default): F10 then switches
between playing and directing with a free camera, the mouse selecting and ordering characters,
keys for hold, patrol, formation, take-over, placing the world's prefabs and removing. Every move
is a command of the engine (`gm.order`, `prefab.spawn`, `entity.remove_many`, `sim.release`), so
the journal holds it. The keys and the mouse are in `docs/guide/game-master.md`, *The window's
game master*; the mode is the crate `gamecraft-gm`, compiled in by the cargo feature
`game-master` (default on; `--no-default-features` builds the window without it).

### Gamepad

A connected gamepad plays the same character through the same input records as the keyboard
(natively, and in the browser through its Gamepad API: press a button once so the page sees the
pad). The keyboard and the pad may be used together: the last one used owns the walking axes,
and the right stick adds to the mouse's look.

| Pad | Does |
|---|---|
| left stick | walk (radial dead zone of 0.2) |
| right stick | look at up to 150 degrees per second, whatever the frame rate; `--invert-look` (natively) or `?invert_look=1` (browser) flips up and down |
| left stick click | run |
| south button (A, cross) | jump |
| west button (X, square) | interact |
| right trigger | fire |
| left trigger | aim down the sights while it is held (the right mouse button toggles the aim on a click) |
| start | pause |
| select | first or third person (as F1) |

The sun's shadows are filtered by the quality (4 taps at low and medium, 16 over 3 cm at high);
`--shadow-filter hard|pcf4|pcf9|pcf16|pcss` filters them otherwise, with `--shadow-radius M`
(the penumbra in the world, for the 16-tap filters); in the browser
`?shadow_filter=pcss&shadow_radius=0.1`.

New scenario messages and objective changes are printed to stderr, and the newest message is
in the window's title. A project folder (`gamecraft PROJECT`) is opened as `project.open` opens
it, with all its cells, before the window appears; the line about whom it follows is printed
first, so a long open is not mistaken for a window that shows the wrong view. Then one line
says how long the open took, phase by phase (the same phases as `project.open`'s `timings_ms`),
and after the first frame one line says how long that took, in its parts:

```text
GameCraft opened the world `Centre` (300301 entities) in 7157 ms (the files read 61, the cells resolved into a world 7051, the models measured 0, the heightmap none, the terrain cache 44, the document 0, the index none) and started its simulation in 2163 ms (the document validated and hashed, the solids and the spatial index of 250300 members built)
GameCraft: the first frame 11800 ms after the window started to open: model files 100 ms, the scene 7527 ms (built and uploaded), drawn in 59 ms
```

A world file (`gamecraft FILE`) is opened as `file.open` opens it: its models come from the pack
above it, `--pack DIR` or the `assets/` an export wrote beside it, and the ground of its
heightmap from the `terrain/heightmap/` beside it, the same files the page fetches (below).
Without the tiles the world is shown without a simulation, and one line names the missing
tile; the simulation's own error says why nothing plays.

A project the window opened keeps the merged meshes of its far levels in the project's folder
(`worlds/<world>/far-levels/cache/`, derived data, git-ignored): the first frame merges them once
and keeps them, a later open loads each while the cell and the model files are the same, so the
scene is built sooner. Nothing else is written there. Delete the folder at will.

### An agent drives the window: `--stdin`

```sh
gamecraft --stdin < requests.jsonl
```

With `--stdin` the window reads the JSON-lines protocol of `gamecraft-cli serve`
(`docs/control-protocol.md`) on stdin, runs each request through the same session between two
frames, and answers each on stdout (stdout carries nothing else). For example:

```json
{"id": 1, "method": "engine.execute", "params": {"command": "environment.set", "params": {"time_of_day_h": 20}}}
{"id": 2, "method": "engine.execute", "params": {"command": "sim.state"}}
```

The window's automation may not write files, and `view.render` answers that no renderer is
attached: the picture of the window is `view.screenshot` (the frame as the person sees it, as
base64 PNG).

### An agent attaches to the window: `--control`

```sh
gamecraft --control /tmp/gamecraft.sock worlds/valley.gamecraft &
gamecraft-cli mcp --bridge /tmp/gamecraft.sock
```

The window listens on a Unix domain socket at the path `--control` names and answers the same
JSON lines there, one connection at a time, each on its connection. `gamecraft-cli mcp --bridge`
is the MCP server with its tools on the window's session, so an MCP client changes the world
while you walk in it and sees what you see (`doc_render_preview`). The socket file goes with the
window; a file a crashed window left behind is taken over. Everything else is in
`docs/control-protocol.md`, *Control channel*.

## In the browser

WebGPU only, no WebGL. The page is built with [Trunk](https://trunkrs.dev) from the same crate
(`index.html` here):

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked          # Trunk fetches wasm-bindgen 0.2.130 and wasm-opt itself
cd apps/gamecraft
trunk serve --release                 # http://127.0.0.1:8080
trunk build --release                 # or a static build in apps/gamecraft/dist
```

The page takes these query parameters: `?world=<url>` fetches a `.gamecraft` file (same origin,
or one that allows it), otherwise the example world opens; `?quality=low|medium|high`; `?invert_look=1` inverts a gamepad's look; `?fov=DEG` is the player's own field of view, 30 to 120; `?memory=MIB` is the memory budget
the page streams its cells within, in MiB (`?memory=0`: no streaming; the default is an eighth
of what the browser says the device has, 256 MiB when it says nothing: below). Click
the canvas to look around with the mouse (not where the world's camera takes no look:
`docs/design/camera.md`, *Look*); the keys are the same as natively, and messages go to the
browser's console. When the browser offers no WebGPU, the page says so and how to turn
it on.

**What the page loads beside the world file.** A world file keeps its models and its ground
as a project does, in files beside it, and the page fetches them itself before the game starts:

- `assets/`: the files of the world's models, as `project.export` with `with_assets: true`
  writes them (`gamecraft-cli`; `docs/control-protocol.md`). A model that cannot be fetched is
  told on the console and drawn as its stand-in.
- `terrain/heightmap/tile_<tx>_<tz>.bin`: the samples of the terrain's heightmap, which the
  document names but does not keep (real ground imported with `terrain.import`, or baked with
  `terrain.bake`). The page fetches every tile the terrain declares at that path relative to
  the `?world=` file, eight requests in flight at a time (a 1025 x 1025 map has 64 tiles of
  about 66 KB), decodes them with the reader of a project
  (`gamecraft_project::read_tiles`) and hands them to the world before `sim.start`, so the
  browser has the ground the window has from a project. A tile that is missing or bad is told
  on the console with its file, in tile order whatever order the answers came in, the page's
  card says the ground is missing, and the world is shown without a simulation (nothing
  stands on a heightmap without its samples). A world without a heightmap fetches nothing.
  Natively the window takes both from the same folder: `file.open` reads the tiles beside
  the file.

**The page streams within a memory budget** (`docs/design/streaming.md`, *The browser*). A
page has far less memory than a native host, so the window in a browser keeps only the cells
of the ground round the view uploaded, within `?memory=MIB` (a whole number of MiB) or, by
default, an eighth of `navigator.deviceMemory` (what Chromium says of the device, approximate:
32 MiB to 1 GiB; 256 MiB in a browser that says nothing). The radius in force is chosen at
every view as the largest whose round of cells fits the budget, by what was uploaded for each
cell (counted, never timed); the cell the camera stands in always comes in. The decision is
told on the console, and `window.__gcStream` holds what `view.streaming` answers, as JSON
text, for a test or a tool that reads the page. The native window streams only when
`view.streaming` asks for it.

**What a web deployment serves:** the build (`index.html`, the JS shim and the wasm: Trunk
builds the page and nothing else; no step of the engine's own puts a world into `dist/`) and,
for each world, the files `project.export {path, with_assets: true}` wrote: the `.gamecraft`
file, its `assets/` folder (the `.gamecraft-export` marker included) and its
`terrain/heightmap/` folder when the terrain is a heightmap. Keep their paths relative to each
other and point `?world=` at the file (the smoke test below serves such a folder).

Chrome, Edge and Brave on Windows, macOS, ChromeOS and Android work when up to date. On Linux,
Chromium-based browsers may need `chrome://flags/#enable-unsafe-webgpu` and
`chrome://flags/#enable-vulkan` (and `#ignore-gpu-blocklist`); `chrome://gpu` should say
"WebGPU: Hardware accelerated".

### Browser smoke test

After `trunk build --release`, with Node 22 or later and a Chromium:

```sh
node apps/gamecraft/browser-smoke/smoke.mjs --dist apps/gamecraft/dist \
  [--chrome /usr/bin/chromium-browser] [--out out] [--size 1280x720] [--query "quality=low"] \
  [--software-gpu] [--frames 60] [--walk 2000] [--timeout 240]
```

With `--query "memory=64"` the page's memory budget is 64 MiB and the check reads it back from
the page; with `memory=0` it checks that the page streams no cells.

It serves the build, opens it in headless Chromium on WebGPU (`--enable-unsafe-webgpu
--enable-features=Vulkan --use-angle=vulkan --ignore-gpu-blocklist`, and flags that keep a
background page's frames running), waits until the page says it drew the world and then for
60 frames of it, holds W for two seconds, and fails on console errors, WebGPU validation
messages, a panic, the page's error card, a world that is never drawn, a canvas that is not the
window's size, or a walk that changes nothing. A file the page asked for and the build
has not is a console error too (a 404), and the check names the file. It writes
`out/window-browser.png` and `out/window-browser-walked.png`.

**What is waited for is what the page says** (`browser-smoke/page-wait.mjs`, one module for
every script here; `node --test apps/gamecraft/browser-smoke/page-wait.test.mjs`). The page
presents frames while it still loads: its card while it fetches its files, then the loading
screen and the steps of the build, minutes of them where a software adapter compiles the
pipelines. So no script takes a number of frames for the world being there: the wait is for the
console line the page writes when it first drew the world (`GameCraft: the first frame ...`),
and the world's frames are counted from there. Every wait has a limit and ends at once when the
page failed; when the limit comes the check says what the page was doing (its card and how many
files came, its frames, its line of keys, the last it said). After Play on a bundled game's own
start menu the wait is for the page's line of keys at the foot, shown once no menu is open and
nothing loads: Play may begin a loading screen of its own.

`--software-gpu` is for a machine without a GPU, as in CI (the `page` job of
`.github/workflows/release.yml`): Chromium then draws everything with SwiftShader, a frame every
second or two, so CI asks for 640x360, low quality, 20 frames and a walk of 60 seconds. Without
a GPU Chrome offers WebGPU on SwiftShader only, never on lavapipe, and it shows a WebGPU canvas
only when compositing and GL run on SwiftShader too; but it needs one Vulkan device to start
with, which CI gives it through `mesa-vulkan-drivers`.

Three more smoke checks play the page in a network session, with the same flags:

- `net-smoke.mjs` (`--cli target/debug/gamecraft-cli --file examples/hearthward/world.gamecraft`):
  a page with `?world=` and `?net=` joins a served world, is given a seat and walks its
  character (`docs/design/networking.md`).
- `relay-smoke.mjs` (`--cli target/debug/gamecraft-cli --dir out/relay-page`): a page with
  `?relay=` is a peer of a session of peers beside a native peer of the command line, over a
  lossy relay; the seesaw scene must end on its pinned hash on both, and a page that joins late
  on the native peer's hash (`docs/design/rollback.md`, *As built: the page as a peer*). It
  takes the scene files that `cargo test -p gamecraft --test relay_page` keeps in
  `out/relay-page/`: run that test first. The native peer runs with `--pace 2`: a peer that is
  behind the present by more than two ticks gives no input, and a software adapter draws a
  frame every two seconds. The page joins at its twelfth frame and the seesaw's 180 ticks
  take some minutes: `--timeout 900`. For the late join the native peer starts the session
  alone and the page, opened once the relay seated it, joins at its fifteenth frame
  (`?join-at=15`).
- `hearthward-smoke.mjs` (`--dist <an exported web bundle of the game> --cli
  target/debug/gamecraft-cli --file examples/hearthward/world.gamecraft --plans examples/hearthward/plans`):
  two pages, each in its own browser, play the example's round against a served world
  (`docs/design/networking.md`, *As built: the example in two pages and a window*); its pictures
  are `out/hearthward-pages-*.png`.

The first two write their pictures as `out/window-browser-*.png`, once the world is drawn.

## Tests

```sh
cargo test -p gamecraft                                   # input, step, interpolation, cameras, the game loop
GAMECRAFT_REQUIRE_GPU=1 cargo test -p gamecraft --test offscreen
cargo build -p gamecraft-cli && cargo test -p gamecraft --test relay_page   # a page as a peer at a relay
```

The offscreen test plays the example valley for 120 frames with W held through the window's
frame path into a texture, and writes `out/window-third.png`, `out/window-first.png` and a
night walk with a lantern, `out/window-night.png`. Without a GPU it skips, unless
`GAMECRAFT_REQUIRE_GPU=1`. Its three tests share one device and run one at a time, as every
test file with a GPU does (`docs/development.md`, Checks). The `relay_page` tests need no GPU:
they run the window's own frame loop as the page's stand-in with a native peer of the command
line over a real relay, and keep the scene files of the browser smoke in `out/relay-page/`.

What a frame costs is a measurement, not a gate:
`cargo test --release -p gamecraft --test sbframe_bench -- --ignored --nocapture` plays
Spoilbank's playthrough a frame at a time, as the window plays it, and prints what its idle,
digging and driving frames built and what each stage of them took; `GAMECRAFT_BENCH_QUALITY`
(`low`, `medium`, `high`) picks the quality of its frames. F3 and `view.stats` say the same of
the window's own frames while it runs.
