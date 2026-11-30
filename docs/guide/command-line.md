# The command line

*Everything an agent does through MCP you can do from a shell: run commands and scripts, look at a
world, play it and draw it, with `gamecraft-cli`.*

`gamecraft-cli` runs in a terminal (on Windows: Command Prompt or PowerShell) and needs no window.
Only pictures need a GPU. An agent with a shell uses it directly; a tool without a shell uses the
same commands over [MCP](../control-protocol.md) (`gamecraft-cli mcp`). `gamecraft-cli --help`
lists the subcommands, `gamecraft-cli <subcommand> --help` explains one.

| Subcommand | What it does |
|---|---|
| `commands` | Lists every command: id, parameters, summary |
| `run` | Opens or creates a world (a file or a project folder), runs commands and scripts, saves |
| `info` | Prints a world file's (or a project's) state as JSON |
| `render` | Draws a world file (or a project) to a PNG (GPU) |
| `play` | Plays a world file (or a project) for a while and prints the state hash |
| `replay` | Runs a journal of a play session again and compares its state hashes |
| `new` | Writes an empty world file |
| `project` | Makes, opens, describes, exports and queries a project folder (packs, layers, mods), and bakes a script into one as cells |
| `asset` | Moves a project's embedded model images into its texture store (`reimport`), with a dry run to measure first |
| `serve` | The JSON-lines protocol on stdin and stdout |
| `mcp` | The MCP server on stdin and stdout |

Results go to stdout as JSON, diagnostics to stderr.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | A command or a file failed: the error is a sentence on stderr that names the thing, the value and what is allowed. A missing, unreadable or invalid file is such an error, never a crash |
| 2 | A mistake in the command line (unknown subcommand or flag, a missing argument, JSON in `--params` that does not parse): the usage is on stderr |

## Listing the commands: `commands`

```sh
gamecraft-cli commands --filter sim
gamecraft-cli commands --json > commands.json
```

One block per command with its parameters in a one-line notation and its summary; `--filter` keeps
the commands whose id or label contains the text. `--json` prints what the protocol method
`engine.commands` gives: every parameter with its type, unit, default and allowed values, the
result's shape and a tested example.

## Running commands: `run`

```sh
gamecraft-cli run --new '{"name": "Green valley", "seed": 7}' \
    --cmd terrain.set --params '{"kind": "noise", "size_m": 128, "cell_m": 2, "relief_m": 6}' \
    --cmd world.inspect --params '{"entities": false}' \
    --out valley.gamecraft
gamecraft-cli run valley.gamecraft --cmd environment.set --params '{"time_of_day_h": 17.5}' --out valley.gamecraft
gamecraft-cli run valley.gamecraft --cmd view.set --params '{"start": "first_person", "third_person": false}' --out valley.gamecraft
```

`run` opens a file (or starts a world with `--new`, the parameters of `file.new`; with neither, an
empty world), runs the steps in the order given, prints one line of JSON per result, and saves the
document with `--out`. It stops at the first step that fails, saves nothing and exits with code 1.
With `--keep-going` it carries on, prints `{"failed": id, "step": n, "error": text}` for a failed
step (`n` counts from 0), saves what was built and still exits with code 1.

The last line is how a game says it is played through its characters' eyes only: `view.set`
writes the world's `view` (the view the window `gamecraft` starts in, whether the third person may
be chosen, the crosshair), which the window honours at its next start. It changes no picture:
`render` takes one from anywhere.

Play commands work inside one run: `sim.start`, `sim.input`, `sim.step`, `sim.state`, then
`sim.stop`. `--out` saves the document, never the running world.

`run` may read the folder of its FILE and write the folder of its `--out`, and nothing else.

A world file refers to its models by their paths inside a pack's `assets/` folder. It finds that
pack as most engines find the project a scene belongs to: the nearest `pack.json` above the file.
`--pack DIR` names another one (a folder with a `pack.json`): `gamecraft-cli run valley.gamecraft
--pack ../valley-pack --cmd asset.list`. The folder that holds the pack may be read too. The same
flag is on `info`, `render`, `play` and the servers.

> **Quotes on Windows:** in PowerShell and Command Prompt the JSON in `--params` needs other
> quoting (in Command Prompt, double quotes doubled or escaped as `\"`). A script file (below)
> avoids the problem altogether.

## Scripts

A script is a JSON list of steps, `[["id", {params}], ...]`, the format of 3DCraft's scripts. The
form `[{"command": "id", "params": {...}}, ...]` is accepted too. `--script` may be given several
times and mixed with `--cmd`; the steps run in the order of the command line.

```sh
gamecraft-cli run --new '{"name": "Meadow"}' --script meadow.json --out meadow.gamecraft
```

A step that is not an array or an object, an unknown key in an object, or a file that is not JSON,
is an error (exit code 1) before the first step runs.

## Looking inside a file: `info`

```sh
gamecraft-cli info valley.gamecraft
```

Prints the whole state of the file as JSON, as `world.inspect` gives it: the terrain with its height
range, the environment and the sun, and up to 1000 entities with their components.

## Pictures: `render`

```sh
gamecraft-cli render valley.gamecraft --out valley.png --size 1280x720
gamecraft-cli render valley.gamecraft --out scout.png --follow Scout --view third --distance 8
gamecraft-cli render valley.gamecraft --out eyes.png --follow Scout --view first
gamecraft-cli render valley.gamecraft --out top.png --camera '{"position": [0, 120, 40], "target": [0, 0, 0], "fov_y_deg": 50}'
gamecraft-cli render valley.gamecraft --out soft.png --shadow-filter pcss
gamecraft-cli render valley.gamecraft --out wide.png --shadow-filter pcf16 --shadow-radius 0.3
gamecraft-cli render valley.gamecraft --out gate.png --camera '{"entity": "Gate cam"}'
```

Draws the world to a PNG on the GPU and prints what the renderer says: the camera it used, what it
drew (`stats`) and `problems`, for example an unknown plant species. `--camera` takes a camera as
JSON: a position and a target, or `{"entity": "Gate cam"}`, a camera kept in the world (an entity
with a `camera` component, standing where the entity stands and looking where it faces). Without a
camera the whole world is framed. `--follow` takes an entity's id or name: `--view third` (the default) looks at it
from behind, `--view first` through a character's eyes (its own body is left out of the picture,
as in the window; what it holds stays drawn). `--shadow-filter` filters the sun's shadows of the
picture over the preset's: `hard` (one tap, the sharpest edge), `pcf4`, `pcf9` (fixed grids a few
shadow texels wide), `pcf16` (16 taps over `--shadow-radius` metres in the world, 0.03 by
default) or `pcss` (soft shadows: a penumbra that grows with the distance to the occluder, at
most `--shadow-radius` metres, 0.15 by default); the answer's `shadow` says what was used.
Without a GPU it fails with code 1 and says
so; everything else works without one. A world file's models come from the nearest `pack.json`
above it, from the `assets/` folder beside it (`project export --with-assets` wrote it), or from
`--pack DIR`; without any they are magenta boxes and `problems` says, in one sentence, which
models are missing and what to do.

## Playing: `play`

```sh
gamecraft-cli play valley.gamecraft --script walk.json --seconds 6 --out-state state.json --picture end.png
```

Starts the simulation of the file, runs the script (steps as for `run`, typically `sim.input` and
`sim.step`), steps on until `--seconds` (or `--ticks`) of simulated time in total have passed, and
prints `sim.state` as one line of JSON: the tick, the **state hash** and where the characters are.
Two runs of the same arguments print the same hash, on every machine. `--out-state` also writes the
state to a file; `--picture` draws the last state (the state line gets a `picture` key);
`--journal FILE` writes the journal of the run (below). The file is never changed.

## Replaying a session: `replay`

```sh
gamecraft-cli play valley.gamecraft --script walk.json --seconds 6 --journal walk.journal.json
gamecraft-cli replay walk.journal.json --check
gamecraft-cli replay walk.journal.json --to-tick 180
```

A journal holds the world a simulation started from and every command that changed it while it
ran (world commands, `sim.input`, `sim.fire`, `sim.release`, `message.show`, `sim.step`), each
with the tick it took effect at and the state hash after it (`docs/design/journal.md`). `play
--journal` writes one, and so does the command `journal.save` over the protocol or MCP.
`replay` starts the embedded world, sends every command again at its tick and compares the
hashes. It prints `{tick, hash, entries, entries_run, hashes_checked, final, matches, caveat,
divergence}`; `caveat` says "ticks only, no state hashes checked" when the journal has no hash to
compare (`matches` then speaks of the ticks alone); `divergence` names the entry and the first tick where the hash differs. With
`--check` a difference exits 1 with that sentence on stderr. `--to-tick N` stops when the
simulation reaches tick N, before the commands recorded at it, and prints `sim.state` there
(with a `replay` key): halve N until the tick where things go wrong is found.

## Making a world file: `new`

```sh
gamecraft-cli new empty.gamecraft --name Empty --seed 3
```

Writes an empty world and prints `{path, bytes, name, seed}`. It does not replace an existing file.

## Projects: `project`

A game bigger than a test valley lives in a **project**: a folder of text files
([`design/projects.md`](../design/projects.md)). `pack.json` names the pack and what it depends
on, `prefabs/<id>.json` holds one prefab each, and a world is `worlds/<world>/world.json` (terrain,
environment, scenario) plus `worlds/<world>/layers/<layer>.json`, one entity per line, each with a
string `id`. A mod is a pack that depends on the game and changes it by id; editing a game you
depend on and saving writes the change into your own pack, never into the game.

```sh
# The Skirmish as a project, and its night mod layered over it.
gamecraft-cli project info examples/skirmish/project
gamecraft-cli project open examples/skirmish-night-mod
# Make a project from a world file (one file per layer and prefab).
gamecraft-cli project new my-skirmish --id my-skirmish --name "My skirmish" --world village \
    --from examples/skirmish/world.gamecraft
# One .gamecraft file of what a project resolves to.
gamecraft-cli project export examples/skirmish-night-mod --out night.gamecraft   # says what it needs
# The same, with the files its models need in assets/ beside it: one folder to hand over, which
# render, run and the window draw without a pack.
gamecraft-cli project export examples/skirmish-night-mod --out handover/night.gamecraft --with-assets
# Ask the index: every enemy within 100 m of the houses.
gamecraft-cli project query examples/skirmish/project \
    "SELECT e.name, e.x, e.z FROM entities e JOIN entity_tags t ON t.entity_id = e.id
     WHERE t.tag = 'enemy' AND (e.x - 4) * (e.x - 4) + (e.z + 54) * (e.z + 54) <= 100 * 100"
```

A **generated** world (an importer's output, a script of thousands of commands) is kept in
git as the cells `project bake` writes, never as the script: see
[`generated-worlds.md`](generated-worlds.md).

```sh gamecraft-example
mkdir -p build
cat > build/gen.json <<'EOF'
[["terrain.set", {"kind": "flat", "size_m": 256, "cell_m": 4}],
 ["entity.add", {"name": "Well", "layer": "main", "position": [0, 0, 0],
   "components": [{"type": "shape", "kind": "cylinder", "size": [2, 1, 2], "color": [0.5, 0.5, 0.5]}]}]]
EOF

gamecraft-cli project bake build/gen.json --into village --id village --cell-size-m 128

gamecraft-cli project bake build/gen.json --into village
```

`project bake SCRIPT --into DIR [--cell-size-m M] [--id ID --name NAME --world W]` runs the
script (the JSON list of steps `run --script` takes, read one step at a time, so a hundred
thousand steps cost no more than one) and saves the result as the project DIR in one step, its
layers in cells of M metres (16 to 16384, 512 by default; 0 for one file per layer). A project
that does not exist yet needs `--id` and is written once every step succeeded; in an existing
one the bake replaces only what the script owns (the layers its steps add entities to, the
prefabs its steps make and the terrain edits it added), so a layer edited by hand and a prefab
made by hand survive. The same script gives the same files, so a re-run shows only real changes
in `git diff`; a failing step names its line, the command and what is wrong, and writes nothing.
Progress goes to stderr every 5 000 steps; the answer on stdout says the steps, the entities,
the layers, the prefabs, the files written and the seconds.
The folder that holds the project is the read root and the write root of the commands the
script runs.

**Real ground** comes in the same way: `terrain.import` reads an elevation file (a PGM, which every
GIS tool exports, rows of text, or raw 16-bit or 32-bit samples) and makes it the terrain's
heightmap at full resolution. `world.json` names it by its shape and a hash of its content; the
samples are tiles in `worlds/<world>/terrain/heightmap/`, beside the cells. Sculpt edits and paint
lie over it as over any terrain.

```sh gamecraft-example
cat > build/dem.txt <<'EOF'
40 41 42 43
41 44 46 43
42 46 48 44
43 44 44 45
EOF
cat > build/valley.json <<'EOF'
[["terrain.import", {"path": "build/dem.txt", "size_m": 256}],
 ["entity.add", {"name": "Hut", "layer": "main", "at": [0, 0],
   "components": [{"type": "shape", "kind": "box", "size": [4, 3, 4], "color": [0.6, 0.4, 0.2]}]}]]
EOF

gamecraft-cli project bake build/valley.json --into valley --id valley --cell-size-m 128
gamecraft-cli run valley --cmd query.ground_height --params '{"x": 0, "z": 0}'
```

`terrain.import` takes `scale_m` and `offset_m` for files whose numbers are raw (height = number x
scale + offset), `cols` and `rows` for raw files (which do not say), and `size_m` and `cell_m` for
the terrain (left out: the terrain's own, else 256 m and 2 m). Over `serve` and `mcp` the command
writes the samples into the open project when its folder is inside the write root; in a plain
world file (`run --out x.gamecraft`) they live in the session only, so keep a heightmap in a
project.

`run`, `play`, `info` and `render` take a project folder wherever they take a `.gamecraft` file
(`gamecraft-cli play examples/skirmish/project --script examples/skirmish/playthrough.json`); the
folder that holds the project is where its dependencies are found (`"path": "../skirmish/project"`
in the night mod's `pack.json`). The index is a Turso database in `.gamecraft-index/` inside the
project folder, rebuilt from the files and ignored by git; `project query` takes one `SELECT` on
the tables `entities` (`id, key, name, layer, pack, prefab, parent, x, y, z, rotation_y_deg, scale,
tags, components`), `entity_tags` (`entity_id, tag`), `entity_components` (`entity_id, type,
data`) and `prefabs` (`id, name, pack, components, instances`), and refuses anything else. Over
`serve` and `mcp` the same is `project.new`, `project.open`, `project.save`, `project.export`,
`project.info`, `pack.add_dependency` and `project.query`.

## A pack's old models: `asset reimport`

A pack from before the texture store keeps a copy of every image in each of its models (a
`.glb` with its JPEGs embedded). `asset.import` now stores each image once, under its content
hash, in `assets/textures/`; `asset reimport` does the same to the models a project already
holds, in place:

```sh
# What it would do, and how many bytes it saves: nothing is written.
gamecraft-cli asset reimport my-game --dry-run
# Every .glb and .gltf of the project's root pack, or one model.
gamecraft-cli asset reimport my-game
gamecraft-cli asset reimport my-game --path models/house.glb
```

The models are rewritten to refer to the store and draw exactly as before; a model whose images
are in the store already, or that has none, is left byte for byte; nothing is written while one
model cannot be rewritten. The answer is the command's (`asset.reimport` in
[control-protocol.md](../control-protocol.md)): per model whether it changed and why not, the
textures stored or reused, the files written and removed, and the bytes before and after. Run it
on a copy or with `--dry-run` first: git sees every rewritten model as a changed binary file.
Over `serve` and `mcp` the same is `asset.reimport` (the pack folder inside the write root).

## Servers: `serve` and `mcp`

```sh
gamecraft-cli serve --automation-read-root worlds --automation-write-root out
gamecraft-cli mcp --automation-write-root out --file worlds/valley.gamecraft
gamecraft-cli mcp --bridge /tmp/gamecraft.sock
```

`serve` speaks the JSON-lines protocol and `mcp` the Model Context Protocol, one message per line
on stdin and stdout ([`control-protocol.md`](../control-protocol.md)). Nothing listens on a network
port. `mcp --bridge PATH` is the MCP server with its tools in the window that listens on that
socket (`gamecraft --control PATH`): the world is the window's, the one a person is walking in. Files are touched only inside the roots given: `file.open` reads inside
`--automation-read-root`, `file.save` and `view.render` with a `path` write inside
`--automation-write-root`. With no root there is no file access, and the error names the flag that
grants it. `--file` starts with a world open (read once; its path is not remembered, so `file.save`
needs a `path`). A world file's models come from the nearest `pack.json` above it, searched up to
`--automation-read-root`, or from `--pack DIR`: the start and every world file opened later
without `pack` use it.

World files of up to 512 MiB are read by default. That cap is a safety net against a file that
would exhaust memory; raise it with the global `--max-world-mb N` (any subcommand, anywhere on the
line) or the environment variable `GAMECRAFT_MAX_WORLD_MB`.

Opening a world file writes a cooked cache beside it (`.gamecraft-cache/<file>.cooked`, binary,
derived data, ignored by git), and later opens of the unchanged file read that instead of the
text, about twice as fast for a large world. Edit the text and the cache is ignored and made
again. Delete the folder at will; `GAMECRAFT_NO_CACHE=1` stops the command line from writing it.

A project keeps two more derived caches inside its own folder, both git-ignored: the terrain's
tiles (`worlds/<world>/terrain/cache/`) and the cooked far levels
(`worlds/<world>/far-levels/cache/`), the merged meshes of the distant cells of the world as it
stands. A picture of a project merges each far level once and keeps it; the next open loads it
while the cell (and the model files) are the same. `view.render`'s `stats.far_levels` says how
many were loaded and how many merged. Delete a cache folder at will: its content is built again.

## An example: a small valley

A world with a hilly terrain, a stand of oaks and a character, built with `run`:

```sh gamecraft-example
gamecraft-cli run --new '{"name": "Green valley", "seed": 7}' \
    --cmd terrain.set --params '{"kind": "noise", "size_m": 128, "cell_m": 2, "relief_m": 6, "feature_m": 60, "seed": 7}' \
    --cmd environment.set --params '{"time_of_day_h": 17.5, "cloud_cover": 0.3}' \
    --cmd entity.scatter --params '{"count": 25, "name": "Oak", "min_distance_m": 6, "seed": 3, "components": [{"type": "plant", "species": "quercus-robur", "growth": 1}]}' \
    --cmd entity.add --params '{"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}' \
    --out valley.gamecraft
```

Look at what was built, and at the picture (the picture needs a GPU):

```sh gamecraft-example
gamecraft-cli info valley.gamecraft

gamecraft-cli render valley.gamecraft --out valley.png --size 960x540
```

Make Scout walk north for two seconds with a script, and play on to six seconds in total:

```sh gamecraft-example
cat > walk.json <<'EOF'
[["sim.input", {"entity": "Scout", "forward": 1, "yaw_deg": 0}], ["sim.step", {"seconds": 2}]]
EOF

gamecraft-cli play valley.gamecraft --script walk.json --seconds 6 --out-state state.json
```

The last line prints the state, with the same hash on every run:

```json
{"playing":true,"tick":360,"time_s":6.0,"hash":"...","characters":[{"id":26,"name":"Scout","position":[...],"grounded":true}],"inputs":[...]}
```
