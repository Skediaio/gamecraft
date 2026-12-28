//! The help texts.

pub const HELP: &str = "\
gamecraft-cli: the command line of GameCraft

Usage: gamecraft-cli <subcommand> [options]
       gamecraft-cli <subcommand> --help
       gamecraft-cli --version | --help

Subcommands:
  commands   List every command: id, parameters, summary
  run        Open or create a world, run commands and scripts, save with --out
  info       Print a world file's (or a project's) state as JSON
  render     Draw a world file (or a project) to a PNG (needs a GPU)
  play       Play a world file (or a project) for a while and print the state hash (nothing
             is changed)
  replay     Run a journal of a play session again and compare its state hashes
  new        Write an empty world file
  project    Make, open, describe, export and query a project folder (packs, layers, mods)
  asset      Move a project's embedded model images into its texture store (reimport)
  model      Check one model file: what the engine will do with it (model check)
  serve      JSON-lines server on stdin and stdout, for scripts; with --net, a network server
  join       A headless network client of a server (serve --net)
  mcp        Model Context Protocol server on stdin and stdout, for agents
  help       This text; `help <subcommand>` explains one

Global option (any subcommand, anywhere on the line):
  --max-world-mb N   Read world files (and project pack files) of up to N MiB; the default
                     is 512, a safety net against a file that would exhaust memory. The
                     environment variable GAMECRAFT_MAX_WORLD_MB sets it too; the flag wins.

Results go to stdout as JSON, diagnostics to stderr.
Exit codes: 0 success, 1 a command or file failed, 2 a mistake in the command line.";

pub const COMMANDS: &str = "\
Usage: gamecraft-cli commands [--filter TEXT] [--json]

Lists the commands, one block each: id, parameters and summary. These are the ids that
`run --cmd`, `serve` and `mcp` accept.

Options:
  --filter TEXT   Only commands whose id or label contains TEXT (any case)
  --json          The list as JSON, as the method engine.commands gives it";

pub const RUN: &str = "\
Usage: gamecraft-cli run [FILE] [--new JSON] [--cmd ID [--params JSON]]... [--script FILE]...
                         [--out FILE] [--keep-going] [--pack DIR]

Opens the world FILE (a .gamecraft file, or a project folder) or, with --new, starts a world with the parameters of
file.new (without either, an empty world), runs the steps in the order given, prints one line of
JSON per result, and saves the document with --out. It stops at the first step that fails, saves
nothing and exits 1. Play commands work inside one run: sim.start, sim.input, sim.step,
sim.state, sim.stop.

Options:
  --new JSON      Parameters of file.new, e.g. '{\"name\": \"Valley\", \"seed\": 7}'. Not with FILE
  --cmd ID        A command to run; may be repeated
  --params JSON   The parameters of the --cmd right before it, a JSON object
  --script FILE   A JSON list of steps, [[\"id\", {params}], ...] or
                  [{\"command\": \"id\", \"params\": {...}}, ...]; may be repeated and mixed with --cmd
  --out FILE      Save the document afterwards (a .gamecraft file; replaces an existing one)
  --keep-going    Carry on after a failing step: its line is
                  {\"failed\": id, \"step\": n, \"error\": text}, --out still saves, exit code 1
  --pack DIR      With a world FILE: the pack whose assets/ holds its models (a folder with a
                  pack.json), instead of the nearest pack.json above the file or the assets/
                  beside it

Example:
  gamecraft-cli run --new '{\"name\": \"Valley\"}' \\
      --cmd terrain.set --params '{\"kind\": \"noise\", \"size_m\": 128, \"cell_m\": 2, \"relief_m\": 8}' \\
      --out valley.gamecraft";

pub const INFO: &str = "\
Usage: gamecraft-cli info FILE [--pack DIR]

Prints the state of a .gamecraft file, or of a project folder (its world layered from its
packs), as JSON, as the command world.inspect gives it (at most 1000 entities). --pack DIR,
with a world file, is the pack whose assets/ holds its models (default: the nearest pack.json
above the file, else the assets/ beside it that `project export --with-assets` wrote).";

pub const RENDER: &str = "\
Usage: gamecraft-cli render FILE --out PNG [--size WxH] [--camera JSON]
                            [--follow ENTITY [--view first|third] [--distance M]] [--pack DIR]
                            [--shadow-filter hard|pcf4|pcf9|pcf16|pcss [--shadow-radius M]]

Draws the world to a PNG on the GPU and prints what the renderer says (the camera it used, what
it drew, problems) as one line of JSON. Without a camera the whole world is framed. Without a GPU
it fails (exit 1) and says so; everything else works without one. A world file's models come from
the nearest pack above it, or from the assets/ beside it (`project export --with-assets` wrote
it); without one they are magenta boxes and `problems` says, in one sentence, what is missing.
The ground of a heightmap is the terrain/heightmap/ beside the file (the same export wrote
it); without it a line on stderr names the missing tile.

Options:
  --out PNG        The picture to write (replaced if it exists)
  --pack DIR       With a world FILE: the pack whose assets/ holds its models (a folder with a
                   pack.json), instead of the nearest pack.json above the file or the assets/
                   beside it
  --size WxH       Pixels, 16 to 3840 wide and 16 to 2160 tall (default 960x540)
  --camera JSON    '{\"position\": [x, y, z], \"target\": [x, y, z], \"fov_y_deg\": 60}', metres,
                   or '{\"entity\": NAME or ID}': a camera kept in the world (a camera component)
  --follow ENTITY  Through the eyes of an entity (id or name) or behind it
  --view V         With --follow: first (the character's eyes; its own body is left out of the
                   picture) or third (the default)
  --distance M     With --follow and the third person: metres behind the entity (default 6)
  --shadow-filter F  How the sun's shadows are filtered, over the preset's: hard, pcf4, pcf9,
                   pcf16 (16 taps over --shadow-radius metres, 0.03 by default) or pcss (soft
                   shadows: a penumbra that grows with the distance to the occluder, at most
                   --shadow-radius metres, 0.15 by default)
  --shadow-radius M  With --shadow-filter pcf16 or pcss: the penumbra's radius in the world,
                   metres from 0 to 1";

pub const PLAY: &str = "\
Usage: gamecraft-cli play FILE [--script FILE] [--seconds S | --ticks N]
                          [--out-state FILE] [--picture PNG] [--journal FILE] [--pack DIR]

Starts the simulation of the world FILE, runs the script (steps as for run, typically sim.input
and sim.step), steps on until the total time given is reached, and prints sim.state as one line
of JSON, the state hash included. Two runs of the same arguments print the same hash. The file is
never changed.

Options:
  --script FILE    Steps to run after the simulation starts
  --seconds S      Total simulated time, in seconds of 60 ticks each (stepping stops at the
                   script's own end when that is later)
  --ticks N        The same in ticks
  --out-state FILE Also write the state to FILE as JSON
  --picture PNG    Draw the last state to PNG (needs a GPU); the state line gets a \"picture\" key
  --journal FILE   Also write the journal of the run (every command with its tick and the state
                   hash after it; docs/design/journal.md), for `gamecraft-cli replay`
  --pack DIR       With a world FILE: the pack whose assets/ holds its models, so solid ones
                   collide (default: the nearest pack.json above the file, else the assets/
                   beside it)

The ground of a world file's heightmap is the terrain/heightmap/ beside it (`project export
--with-assets` wrote it); without it sim.start is refused and a line on stderr names the
missing tile.";

pub const REPLAY: &str = "\
Usage: gamecraft-cli replay JOURNAL [--from SAVE] [--to-tick N] [--check]
       gamecraft-cli replay EPOCH0 EPOCH1 ... [--check]

Runs a journal (written by `play --journal` or the command journal.save) again from the world it
embeds: sim.start, then every recorded command at its tick, comparing the state hash after each
with the recorded one. Prints one line of JSON: {tick, hash, entries, entries_run, hashes_checked,
final (the journal's), matches, caveat: null | \"ticks only, no state hashes checked...\" (when
the journal has no hash), divergence: null | {entry, tick, message}}. The first divergence names
the tick where the hash first differs.

Several journals are the epochs of one run, in order (written by journal.epoch, net.save or
`serve --epoch-dir`): each replays from where the one before it ended, which must be the tick and
hash it says it starts on. The line adds `epochs`.

Options:
  --from SAVE   Resume from a sim.save checkpoint in the journal and check the remaining entries
  --file WORLD  With --from: supply heightmap tiles and model assets from a .gamecraft
                file or project directory
  --pack DIR    With --file: model pack for a .gamecraft file
  --to-tick N   Stop when the simulation reaches tick N, before the commands recorded at it (a
                step that crosses it is cut short), and print sim.state there instead, with a
                \"replay\" key ({tick, entries_run, hashes_checked, divergence}); halve N to
                bisect a bug
  --check       Exit 1 when the replay diverges, naming the tick (with --to-tick: up to N)";

pub const NEW: &str = "\
Usage: gamecraft-cli new FILE [--name NAME] [--seed N]

Writes an empty world (no terrain, the default environment, no entities) to FILE, a .gamecraft
file that must not exist yet, and prints {path, bytes, name, seed}.";

pub const ASSET: &str = "\
Usage: gamecraft-cli asset reimport DIR [--path P] [--dry-run]

Takes the images a project's models kept for their own (embedded in each .glb, or beside a .gltf)
into the pack's texture store (assets/textures/<content-hash>.<png | jpg>), as asset.import
does for a new model: the command asset.reimport over the root pack of the project in DIR. The
models are rewritten in place to refer to the store and draw exactly as before; a model whose
images are in the store already, or that has none, is left byte for byte. Nothing is written
while a model cannot be rewritten. The answer is the command's: {pack, dry_run, models, textures,
files, removed, bytes_before, bytes_after, bytes_saved}. Try it with --dry-run first, or on a copy:
git sees every rewritten model as a changed file. As project open does, it writes the project's
index into DIR/.gamecraft-index.

Options:
  --path P     Only this model of the pack, by its path inside assets/ (models/crate.glb)
  --dry-run    Answer only: say what would be written, removed and saved, and change nothing";

pub const MODEL: &str = "\
Usage: gamecraft-cli model check FILE [--picture PNG] [--size WxH]

Loads one model file (.glb, or .gltf with its files beside it) headlessly and prints what the
engine will do with it, the command model.check's JSON: its nodes, sockets, clips and levels of
detail, each skin against the canonical skeleton (joints missing, extra and under another
parent, a bind pose that is not the rest pose, vertices without weights, weights that do not sum
to one, more than four influences, per mesh), its materials and textures, the extensions read and
left out, problems in sentences and a verdict: ok, drawn_with_problems or refused (what a
character wearing it is drawn as; refused is the magenta box). A joint map beside the model
(FILE.joints.json, {\"their_name\": \"canonical_name\"}) is applied first.

Options:
  --picture PNG   Draw the model on a character too and write the picture there (needs a GPU;
                  without one the answer says the picture was skipped)
  --size WxH      The picture's size (default 640x480)";

pub const SERVE: &str = "\
Usage: gamecraft-cli serve [--automation-read-root DIR] [--automation-write-root DIR]
                        [--file FILE [--pack DIR]] [--net ADDR [--ticks N] [--epoch-dir DIR]]
       gamecraft-cli serve --relay --world WORLD [--net ADDR] [--seats N] [--start-wait N]
                        [--delay N] [--jitter N] [--loss P] [--dup P] [--ticks N]

The JSON-lines protocol on stdin and stdout: one request per line, one reply per line
({\"id\", \"method\", \"params\"}; docs/control-protocol.md). Without --net nothing listens on a
network port. With --net the world plays, sixty ticks a second, and is served to the clients
that join it over WebSocket (gamecraft-cli join, the window, a page with ?net=); stdin still
takes the protocol between two ticks, so a game master steers the world being played.
Files are touched only inside the roots given: file.open reads inside --automation-read-root,
file.save and view.render with a path write inside --automation-write-root. Without them there
is no file access.

Options:
  --automation-read-root DIR   Where file.open may read
  --automation-write-root DIR  Where file.save and pictures may write
  --file FILE                  Start with this world open (its path is not remembered: file.save
                               needs a path). A world file's models come from the nearest
                               pack.json above it, or from --pack DIR
  --pack DIR                   With --file: the pack whose assets/ holds the world's models (a
                               folder with a pack.json), for the start and for every world file
                               opened later without `pack`
  --net ADDR                   Serve the world to network clients on ADDR (HOST:PORT, or a PORT
                               alone for 127.0.0.1; port 0 picks one). The address is printed on
                               stderr as ws://HOST:PORT/. Plain ws:// only: end TLS in a proxy
  --ticks N                    With --net: stop after N ticks (else it serves until killed)
  --epoch-dir DIR              With --net: write the server's journal epochs (net.save) into DIR
                               inside the write root, every ten minutes and before the journal
                               is full; `gamecraft-cli replay` runs them again in order. Without
                               it a journal that fills is cut into a new epoch and the old one
                               dropped, so the run never stops recording

With --relay the server process is a relay of a session of peers (docs/design/rollback.md,
*The relay*) instead: it binds ADDR (default 127.0.0.1:0), checks each peer's hello (the
world, the engine build, the peers count, the seat, the input delay) and refuses one that
differs with a sentence, starts the session once every seat said hello, forwards the peers'
packets between the seats and hands a late joiner the records of the confirmed ticks. It
simulates nothing: a browser cannot accept connections, and every peer simulates the whole
world itself. Peers join it with `gamecraft-cli join ws://HOST:PORT/ --file WORLD --peers N
--seat S`, from a window with net.open {relay} or net.join {url, seat, peers}. Its address is
printed on stderr as ws://HOST:PORT/, then one line per event; with --ticks its net.state is
printed as JSON when it stops.

  --relay                      Be the relay, not a server of clients (no --file)
  --world WORLD                With --relay: the world the session plays, the file every peer
                               opens (--file, a page's ?world=); the relay reads its fingerprint
                               and refuses a peer of another world before it is seated, whichever
                               hello comes first. It simulates nothing
  --seats N                    How many peers the session has, 2 to 4 (default 2)
  --start-wait N               Start with the peers present once N ticks passed after the first
                               hello, instead of waiting for every seat (default 600: ten
                               seconds); the absent seats are told left, and a peer may join
                               late
  --delay N                    Every forwarded frame takes at least N ticks (default 0)
  --jitter N                   And up to N more, drawn per frame (default 0)
  --loss P                     Of a thousand forwarded frames, P are lost (default 0): a peer's
                               records come with its next packet, so what was lost is repaired
  --dup P                      Of a thousand frames not lost, P arrive twice (default 0)
  --ticks N                    Stop after N ticks (else it relays until killed)";

pub const JOIN: &str = "\
Usage: gamecraft-cli join ws://HOST:PORT/ --file FILE [--pack DIR] [--name NAME]
                       [--role player|spectator|game_master] [--ticks N]
                       [--walk YAW | --plan FILE]
       gamecraft-cli join ws://RELAY:PORT/ --file FILE --peers N --seat S [--pack DIR]
                       [--name NAME] [--ticks N] [--settle N] [--pace N] [--walk YAW | --script FILE]
                       [--log FILE] [--token N]

A headless client of a server started with `serve --net`: it opens the same world file (the
server refuses another world or another engine build, saying so), takes a seat, plays for
--ticks ticks at sixty a second and prints what it knows as one JSON object: the client's
net.state, the plan's state, the scenario's vars and objectives as the server sent them, and
every entity of the world it shows, the others where it shows them.

With --peers and --seat it is a peer of a session of peers instead (docs/design/rollback.md),
at the relay started with `serve --relay`: seat 0 opens the session and the others join it,
each simulates the whole world itself, they exchange input records through the relay (which
simulates nothing), and a session that runs already is joined late by replaying its confirmed
ticks. The peer plays for --ticks ticks once the relay says start, then keeps pumping the
link for --settle frames so the last ticks are confirmed, and prints one JSON object: the
peer's net.state, the state hash of its world at the end (the oracle: every peer and one
session of the same records end on it), and `ended` when the relay refused it or the
connection went. A refused peer is exit code 1.

Options:
  --file FILE      The world the server plays (both open it)
  --pack DIR       Where its models come from, as for serve
  --name NAME      The name of the seat (default player)
  --role ROLE      player (default), spectator or game_master
  --ticks N        How long to play (default 600: ten seconds)
  --walk YAW       Walk forward, facing YAW degrees (0 faces north, -Z), the whole time
  --plan FILE      Follow a seat's plan, a JSON list of steps carried out against what this
                   client shows: {\"walk_to\": [x, z] | NAME, \"within_m\", \"run\"},
                   {\"take\": NAME} (body.pick_up), {\"put_down\": NAME}, {\"wait\": TICKS},
                   {\"wait_near\": NAME, \"to\": [x, z] | NAME, \"within_m\"},
                   {\"request\": COMMAND, \"params\": {...}}; each may give \"max_ticks\".
                   It stops when the plan is done; a failed plan is exit code 1
                   (examples/hearthward/plans)
  --peers N        Of a peer at a relay: how many peers the session has, 2 to 4
  --seat S         Of a peer at a relay: its seat, 0 (the peer that opens the session) or more
  --token N        Of a peer at a relay: the token its welcome gave the holder of the seat
                   (net.state of the peer's first session does not show it; the window keeps
                   it), to come back on the seat it left as a late joiner after a lost line
  --settle N       Of a peer: frames the link is pumped after the last tick (default 12)
  --pace N         Of a peer: how many ticks it may stand ahead of the peer furthest behind
                   before it steps nothing for a frame (the session's pace, default 2): beside a
                   slow peer, a page on a software adapter, the session plays at that peer's pace
                   and the peer's input is never let go. 0 steps on regardless; a slow peer then
                   catches up without input, giving the empty record (net.state says so)
  --wait N         Of a peer: frames to wait for the relay to start the session (default 1800:
                   half a minute); a peer that is not started by then ends, saying so
  --script FILE    Of a peer: the records it gives its characters, a JSON list of
                   {\"tick\": T, \"input\": {...sim.input's parameters...}}: each is given with
                   sim.input before the tick T is stepped, the same on every peer that plays
                   the world alone (the oracle of docs/design/rollback.md)
  --log FILE       Of a peer: write the records the session's confirmed ticks stepped on, of
                   every peer, a JSON list of {\"tick\": T, \"records\": [{\"entity\": ID,
                   \"input\": {...}}]} with a tick for each change: what was really played,
                   the empty records of a peer that fell behind included";

pub const MCP: &str = "\
Usage: gamecraft-cli mcp [--automation-read-root DIR] [--automation-write-root DIR]
                      [--file FILE [--pack DIR]]
       gamecraft-cli mcp --bridge PATH
       gamecraft-cli mcp --net ws://HOST:PORT/ --file FILE [--pack DIR] [--name NAME]
                      [--role player|spectator|game_master] [--ticks N]

The Model Context Protocol server (JSON-RPC 2.0, one message per line) on stdin and stdout, over
the same commands as serve. The flags are those of serve.

With --bridge PATH the tools run in the window that listens on PATH (`gamecraft --control
PATH`): every tool call goes to the window over its control socket and its answer comes back,
so the model changes the world a person is walking in, and doc_render_preview is the window's
own frame (view.screenshot). Nothing else is given with --bridge: the window brings its world
and writes nothing. A window that is missing or closes is said in the tool call that needed it.

With --net URL this server is a seat of the session a server serves (`serve --net ADDR`, or a
window's net.host): it opens the same world file, joins as a client, and every tool call that
is a world's command goes to the server over its socket, the answer being the server's own,
even its refusals. engine.commands, net.state, net.profile and net.leave run here. What the
seat may ask for follows its role: a player's own commands (sim.input, body.pick_up, ...),
everything once the host makes it a game master (net.role); a game master is seated at the
door only when the server's configuration opens it, else it is refused with a sentence. Until
the server gives the seat, a world's command says to try again in a moment. Standard input
ending leaves the session; a server that refuses the seat or disappears ends this process with
exit code 1.

Options:
  --bridge PATH                The window's control socket (an absolute path is safest)
  --net URL                    The server to join (ws://HOST:PORT/); with an address (HOST:PORT
                               or a port) it is serve that runs a server
  --name NAME                  With --net URL: the name of the seat (default agent)
  --role ROLE                  With --net URL: player (default), spectator or game_master
  --ticks N                    With --net URL: how long to stay a seat, in ticks of a sixtieth
                               (default: until standard input ends)
  --automation-read-root DIR   Where file.open may read
  --automation-write-root DIR  Where file.save and pictures may write
  --file FILE                  Start with this world open. A world file's models come from the
                               nearest pack.json above it, from the assets/ beside it (project
                               export --with-assets), or from --pack DIR
  --pack DIR                   With --file: the pack whose assets/ holds the world's models (a
                               folder with a pack.json), for the start and for every world file
                               opened later without `pack`";

pub const PROJECT: &str = "\
Usage: gamecraft-cli project new DIR --id ID [--name NAME] [--world W] [--from FILE]
                                   [--cell-size-m M]
       gamecraft-cli project open DIR [--world W]
       gamecraft-cli project info DIR [--world W]
       gamecraft-cli project export DIR --out FILE [--with-assets]
       gamecraft-cli project query DIR \"SELECT ...\" [--limit N]
       gamecraft-cli project bake SCRIPT --into DIR [--cell-size-m M] [--id ID --name NAME]
                                                           [--world W]
       gamecraft-cli project bake-terrain DIR [--world W]
       gamecraft-cli project import-geodata --dem FILE [--osm FILE] --into DIR --id ID
                                             [--name NAME] [--world W] [--cell-size-m M]
                                             [--window-m M] [--origin LON,LAT | --origin-utm E,N]
                                             [--building-height-m M] [--road-width CLASS=M ...]
                                             [--layer KIND=NAME ...] --dem-licence ID
                                             --dem-author TEXT --dem-source URL [--dem-title T]
                                             [--dem-changes T] [--dem-copyright T]
                                             [--osm-licence ID --osm-author TEXT
                                              --osm-source URL [--osm-title T] ...]

A project is a folder of text files: pack.json, prefabs/<id>.json and
worlds/<world>/{world.json, layers/<layer>.json}, layered over the packs it depends on
(docs/design/projects.md). run, play, info and render take a project folder wherever they take
a .gamecraft file; the folder that holds the project is where its dependencies are looked for.

Actions:
  new      Make the project DIR (new or empty) from FILE (a .gamecraft file) or an empty world:
           the pack ID with world W (default main), one file per layer and per prefab; with
           --cell-size-m M each layer is a folder of cells of M metres (layers/<layer>/<cx>_<cz>.json)
  open     Open the project and its dependencies and print what was loaded (packs in load
           order, world, entities, the index)
  info     Print project.info: packs, worlds, layers with their entity counts, prefabs, warnings
  export   Write the project's world as one .gamecraft file. With --with-assets, the files its
           models need are copied into assets/ beside the file (same paths, licence records
           included) and the tiles of its heightmap into terrain/heightmap/ beside it: render,
           run, play and the window then draw its models from there, with no pack, and take
           the ground from the tiles (the window's page in the browser too). The export only
           replaces files it wrote itself (assets/ holds a .gamecraft-export marker); a
           different file in any other folder is an error
  query    Run one read-only SQL SELECT on the project's index (kept in DIR/.gamecraft-index):
           tables entities, entity_tags, entity_components, prefabs; at most 1000 rows
  bake     Run the script SCRIPT (the JSON list of steps run --script takes, read one step at a
           time) and save the result as the project DIR in one step, its layers in cells of M
           metres (default 512). A new project needs --id and is written once every step
           succeeded; in an existing one the bake replaces only what the script owns (the layers
           its steps add entities to, the prefabs its steps make and the terrain edits it added,
           recorded in worlds/<world>/bake.json), so hand edits in other layers and hand-made
           prefabs survive. The same script gives the same files; a failing step names its line
           and writes nothing.
  bake-terrain  Bake the project's terrain edits into its heightmap and save, in one step
                (terrain.bake, then project.save): the ground as it is becomes the world's
                heightmap, one sample per node of the height field, and the sculpt edits go;
                paint stays; the ground is the same at every sample, and only the tiles an edit
                touched are rewritten. Prints what both answer.
  import-geodata  Make the project DIR (new or empty) from a digital elevation model, a
                GeoTIFF in WGS 84 / UTM (EPSG 32601-32660, 32701-32760; any other CRS is an
                error that names its EPSG code), and an OpenStreetMap extract, .osm (XML) or
                .osm.pbf (PBF, ten times smaller; a PBF compressed with anything but zlib:
                convert it with osmium cat --pbf-compression=none): the terrain is the DEM (x east, z south,
                the world's origin its centre sample, or the centre of a window --window-m
                metres wide around --origin longitude,latitude or --origin-utm easting,northing),
                roads from highway ways (a width by class, --road-width CLASS=M for one),
                buildings from building areas as prisms over their own outline (a box where
                the outline cannot be one) on the lowest ground under their footprint
                (--building-height-m M for those that say neither height nor
                building:levels), water from water areas, in the layers roads, buildings and
                water (--layer KIND=NAME for one). Each source gets a record in the pack beside
                the licence record you give: the DEM's with --dem-licence, --dem-author and
                --dem-source (its id, author and source; OpenStreetMap's extract is ODbL-1.0,
                credited to OpenStreetMap contributors, with --osm-licence, --osm-author and
                --osm-source); the importer assumes no licence, and the rules of a place (what
                a building is in a game) stay in the game. Prints what geodata.import answers
                (docs/control-protocol.md, docs/design/geodata.md).";
