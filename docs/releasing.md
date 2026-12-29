# Releasing

A release is a tag. `v0.1.0` releases the manifest's version `0.1.0`; `v0.1.0-rc.1` and
`v0.1.0-showcase.8` are pre-releases of it. A tag is annotated, and its message is the release
title. Below 1.0 a MINOR bump may break; a PATCH never does.

## Cutting a release

1. **The manifest names the version.** `[workspace.package] version` in the root `Cargo.toml`
   equals the tag without its `v`. A pre-release of that version needs no bump:
   `v0.1.0-showcase.8` is a pre-release of `0.1.0`. A new version is set with `Cargo.lock` and
   committed before anything is tagged.
2. **Look first.** `cargo xtask release-check v0.1.0` checks the name against the manifest of
   `HEAD` and prints the notes of the release: the Conventional Commits since the previous
   `v*` tag, breaking changes first, then features, fixes and performance changes, the rest
   counted, and the VisionCraft pin. A tag that does not exist yet is checked as the tag of
   `HEAD`.
3. **Tag and push**, each with the owner's go:

   ```sh
   git tag -a v0.1.0 -m "GameCraft v0.1.0"
   git push origin v0.1.0
   ```

   A release (no hyphen in the tag) must be on `main`: its commit is checked to be an ancestor
   of `origin/main`. A pre-release may be on any branch.

   Before the tag, when the last commit of the batch is the one the build server gated, make
   the proof of its tree and put it on its ref (*The gate proof*): the release then skips the
   gate on GitHub.

The push of the tag starts the `release` workflow (`.github/workflows/release.yml`).

## What the pipeline checks

| Job | What it does |
|---|---|
| `verify` | `cargo xtask release-check` on the tagged commit: the tag is `v` and a semantic version, it is the manifest's version or a pre-release of it, it is annotated, and a release is on `main`. It writes the notes. |
| `proof` | Does a proof of the full gate stand for the tree of the tagged commit? It fetches `refs/gate-proofs/<tree>` and runs `cargo xtask gate-proof check` on the file of that ref (`.github/scripts/gate-proof.sh`). Good: the proof is named in the summary, and `gate` is skipped. Missing, or wrong in any way: `gate` runs in full, as before. (*The gate proof*.) |
| `gate` | The `ci` workflow on the tagged commit, without build caches: every job of the full gate (`check`, `gpu-build` and `gpu-tests` in sixteen shards, `wasm-hash`, `deny`); only `quick` and `quick-tests`, the jobs of a pull request, are skipped. `gate` fails when any of them fails. It is skipped only when a good proof stood for the same tree. |
| `native-audio` | The window's sound: clippy, the command line, and the window's tests with the feature `native-audio` (ALSA). Always run, beside the gate: a proof stands in for the gate, never for it. |
| `build` | `gamecraft-cli` and `gamecraft` for Linux x86_64, in release mode, their AppImage, and `SHA256SUMS` over all of them. It runs beside the gate, after `verify` alone: the gate is the same commit, checked in parallel. |
| `build-windows` | `gamecraft-cli` and `gamecraft` for Windows x86_64, in release mode, built on a Windows runner with its own toolchain (`x86_64-pc-windows-msvc`, the linker of Visual Studio's build tools), and every game of `examples/exports.json` that lists the windows target as a Windows zip around that window (*The games of a release*). It runs beside the gate too, after `verify` alone. It is the one place where the programs and `xtask` are compiled for Windows. |
| `export-games` | Every game of `examples/exports.json`, checked with the engine as an export checks a project, then exported for web and linux around the binaries `build` made; the Windows zips of `build-windows` are taken in. Then `SHA256SUMS` is written, over all of it. |
| `page` | The web zip of one game (`skirmish`), checked against `SHA256SUMS`, unpacked and played in headless Chrome: `smoke.mjs` and `plants-smoke.mjs` of `apps/gamecraft/browser-smoke`. It is the file that is published, and nothing is built for the check. Every web export of a release holds the same window. |
| `publish` | One GitHub release with every file, the games and the notes; a pre-release when the tag has a hyphen. It needs `native-audio`, `build`, `build-windows`, `export-games` and `page`, and the gate passed or a good proof stood in for it, so it runs only when the binaries and the games of the three targets were made, the page's check and the window's sound passed, and the gate is green or stood in for: a tag never yields half a release, and a failed gate publishes nothing although the binaries were built. |

The jobs run as far apart as their inputs allow: `verify` first; then the gate, the window's
sound, `build` and `build-windows` at the same time (the gate only when no good proof stood for
the tree); `export-games` when the Linux binaries and the Windows zips are there, whatever the
gate is doing; `page` after it; `publish` last, when the gate passed or its proof stood in. A
release is as long as the longer of the gate and of the two builds, `export-games` and `page`,
plus the minute of `publish`: not the sum of them.

GitHub's rules about a job with `needs` make the conditions what they are: a job whose need was
skipped is skipped too, unless its `if` names a status function and looks at the needs itself; a
condition without a status function runs only after every need succeeded. So `gate`,
`native-audio` and `publish` say `!cancelled()` and name every job they need, and `publish`
demands "the gate succeeded, or the proof job succeeded and its proof is good" beside every
build and the page's check. A test of `xtask` evaluates those conditions as GitHub does, under
every run a release can be (`workflows.rs`).

The `ci` workflow runs nothing on a push. A pull request's next push, or its being marked ready,
cancels its run before it. In a workflow that is called the `github` context is the caller's, so
the jobs of the full gate run on "not a pull request": `ci.yml` has no other trigger, and only
the `gate` of the `release` workflow calls it, from a pushed tag or by hand (a test of `xtask`
keeps both so). The gate of a release has a concurrency group of its own, named after the tag; it
is never cancelled.

### Pull requests

A merge reaches main as a pull request (`AGENTS.md`, *Merging*): an epic's branch
`epic/<name>`, or a branch of a single fix. On GitHub a pull request, draft or ready, runs only
the two light jobs of the `ci` workflow, to load GitHub as little as possible (owner,
2026-12-16): `quick` (the lock file's check, `cargo fmt --all --check`, clippy over the workspace and over the window
with `native-audio`, `cargo xtask layers`, `cargo xtask wasm` and the tests of `xtask`, among
them the list of picture binaries against `.config/nextest.toml`) and `quick-tests` (the tests
of the crates the pull request changes). About a quarter of an hour, without the GPU shards.

The full gate is not run on GitHub for a merge: it is `cargo xtask ci` on the build server,
before the merge, and on GitHub only in a release (above), which also runs what `cargo xtask
ci` does not: the tests of `native-audio`, `deny`, the build for Windows and the check of the
page. Main moves to the pull request's head by a fast-forward once that gate is green; GitHub
then sees the pull request merged.

The gate splits the tests so that no hosted job nears the six hours GitHub allows it: the
integration test binaries that draw pictures on a software Vulkan adapter are nearly all of the
time, so `cargo xtask ci --no-gpu-tests` (the `check` job) leaves them out. The `gpu-build`
job builds the listed binaries once with `cargo test --no-run`, and the `gpu-tests` jobs (sixteen:
`SHARD_COUNT` of `xtask/src/gpu_tests.rs`; a test of `xtask` keeps the matrix of `ci.yml` equal
to it) download the archive (built without debug information, packed with zstd) and each run a shard without compiling. They use `RUST_TEST_THREADS=2`:
two picture tests at a time, the memory of a hosted runner. Locally,
`cargo xtask gpu-tests --shard N/16` still builds its own binaries; `--dry-run` lists them and
the seconds expected of each shard.
Every integration test file of `gamecraft-render`, `gamecraft` and
`gamecraft-cli` is listed in `xtask/src/gpu_tests.rs`, as GPU (with a weight: the seconds its
tests take on a typical hosted runner, so the shards take about the same time; a binary heavier
than the mean of a shard fills one alone). A test draws only the pictures it looks at, and a
renderer that only makes pictures is made with `WorldRenderer::new_for_stills`: until
2026-12-07 a picture of a renderer at another quality compiled the pipelines again, which was
nearly all of the time of the gate (`docs/decisions.md`). No binary is over 25 minutes by
weight (the last ones, `skinned_clips` and `gear_worn`, ran a clock with pictures until
2026-12-07; the second is three files since), and a unit test of `xtask` keeps it so: split a
heavier test file by subject. A file is listed as GPU or as CPU-only; a
unit test of `xtask` fails for a file in neither list, so a new test file must
be added there and every test binary runs in exactly one place. `cargo xtask ci` without a flag
still runs everything. To re-measure the weights, read each binary's `finished in Ns` line from
the `gpu-tests` job logs of a release gate and of the ci runs before it, and take the median.
Before a binary's first gate its weight is counted from what `GAMECRAFT_PICTURE_LOG` says it
does, as the comment above the list says (`docs/development.md`).

A failed check says what to do: the tag to use, or the version to set in the manifest. Every
action the workflows use is pinned to the commit its version resolves to; to move one, change
the SHA and the version in the comment together.

## The gate proof

A release run repeated on GitHub the whole gate (the `check`, `gpu-build`, `gpu-tests`, `wasm-hash`
and `deny` jobs: about 280 of 450 job minutes) that the build server had run on the same tree the
day before. A proof stands in for it: a small text file that says "every step of the gate ran on
this tree, and passed", made by the build server and read by the release
(`docs/decisions.md`, 2026-12-27).

**What the gate is** is one list, in xtask: `cargo xtask gate-proof list` names the steps of the
jobs of `ci.yml` that are not a pull request's, as ci.yml runs them. A test keeps the list equal
to the file, as it keeps the shard count, so a step added to one side only fails. The picture
tests are four steps of the proof, `gpu-tests-1` to `gpu-tests-4`, each `--shard N/4`: a shard
is a way to spread the same tests over machines, so the proof's split need not be ci.yml's, and
a test keeps that the four together hold every picture binary of the list exactly once. The
window's sound (`native-audio`) is not in the list: it needs ALSA's development files, stays a
job of the release, and always runs there.

**Making a proof**, on the build server, in a checkout whose `HEAD` is the commit to release:

```sh
cargo xtask gate-proof run --out gate-proof.txt
```

It refuses a dirty tree (a proof is of a tree as it is committed) and a Rust that is not the
version the workflows pin. It checks the tree out clean, with `git archive`, into the target
directory (`target/gate-proof/<tree>/`), so nothing of the checkout but the tree is tested, and
runs every step there: `cargo xtask ci --no-gpu-tests` with `GAMECRAFT_REQUIRE_GPU=1` and
`GAMECRAFT_REQUIRE_CLI=1`, the picture binaries and the picture tests in four steps, `cargo
xtask wasm-hash`, and `cargo deny` with the arguments the cargo-deny action gives it. Every step runs
and its result is kept even when one fails; a step that follows a failed one is not run. The
programs of the picture steps run with `--show-output`: the test harness captures what a passing
test prints, and the adapter a test opens is printed, so only with the flag is its name in the log
of the step. A step that skipped itself for lack of an adapter, a tool or a file is a failure of
the proof, never a pass: the tests fail instead of skipping, a proof with no tests where tests are
due is refused, and one of which a picture step's log names no adapter, or two name different
ones, too. `--jobs N` runs independent steps side by side (the default
is 1), and each chain of steps builds in a target directory of its own inside the clean checkout
(`target/<chain>`, set as `CARGO_TARGET_DIR`): on one machine `check` would otherwise link the
command line again with another profile while a picture test starts it by its path. Where a step
builds is not in the hash of the list, which says what runs. The log of every step is kept beside
the checkout.

The file is written only when every step passed and the proof passes the same `check` the
release runs. **What it says:** the format version, the id of the tree, the commit, the date, the
toolchain, the adapter the picture tests ran on (the one name in the logs of every picture step),
the hash of the list, and a line a step with its exit code and the tests that ran, failed and were
ignored. It names no host, no path, no user and no job. It says what was run, not what was found:
a test that passed on the build server is taken to pass on GitHub.

**Putting it where the release reads it.** The proof lives on a ref of its own, one a tree:

```sh
cargo xtask gate-proof publish gate-proof.txt
```

prints the git commands that make one commit of the file (with no parent, on no branch) and push
it to `refs/gate-proofs/<tree>`; it runs nothing, the push is yours, with the owner's go. Run
them in a clone of the repository. A proof made again for the same tree replaces the one on the
ref with `--force`. Check a proof wherever it is: `cargo xtask gate-proof check <file> --tree
<id>` says a sentence a fault (another tree, another list, another format, a missing step, a
failed or skipped one, no tests where tests are due, a toolchain that is not the pinned one, a
file that is not text or far too large) and ends 1, or says what the proof is and ends 0. The
file is hostile input: it never panics, and a test of xtask feeds it every fault and mangled
bytes.

**What the release does with it.** The `proof` job, after `verify`, fetches the ref of the tagged
commit's tree and runs the check. Good: `gate` is skipped and the run's summary names the proof.
Anything else, missing, wrong, or the job itself failing: `gate` runs in full, as before, and
`publish` demands it passed. So a release is never weaker than it was, and a proof is a saving
only when it is good.

**What it does not say.** The proof has the trust of a push and no more: who can push a ref can
make a proof, and who can push can change the workflow too, so a signature would protect little
that push access does not (`docs/decisions.md`, 2026-12-27). It guards against honest mistakes: a
gate claimed and not run, run on another tree, or run with a step skipped. One gate on one tree:
the last commit of a batch is the one that is gated, and the proof of its tree is the one that
stands.

## A dry run

Push the tag, then start the workflow by hand (Actions, *Run workflow*) with the tag as its
input. With `dry_run` on, the default, it verifies, checks, builds and exports, and leaves
what the release would publish as artefacts of the run: `gamecraft-<tag>-release`, the
binaries, the AppImage, the games and `SHA256SUMS` over all of them (and `gamecraft-<tag>`,
the engine's files alone; `gamecraft-<tag>-windows`, the Windows zips before they are summed),
and the notes. They are kept five days, as every artefact of a release is. Nothing is published. To publish what a dry run built, run it again with
`dry_run` off: the same jobs run, and the last one publishes.

## The AppImage

A release has one file that runs the window and the CLI without an install:
`gamecraft-<tag>-x86_64.AppImage`, built in the `build` job by `cargo xtask appimage`
(`docs/development.md`, *The AppImage*). It holds the two Linux x86_64 binaries, a starter
and an icon, and nothing of a system: no C library, no Vulkan loader, no graphics driver. So,
like the plain window binary, **it needs a Vulkan driver** (on Debian and Ubuntu
`mesa-vulkan-drivers`, or the driver of the GPU), and it runs where the plain binaries run.
It holds no C library, so **it needs glibc 2.35 or newer** (Ubuntu 22.04, Debian 12, Fedora
36 and later): the `build` job runs on the `ubuntu-22.04` image for that reason, and its step
*The glibc the binaries need* fails a release whose binaries ask for a newer one. The games'
AppImages hold the same binaries, so the same floor holds for them.

Started from a file manager, without a terminal, the window's messages go to
`$XDG_STATE_HOME/gamecraft/last-run.log` (`~/.local/state/gamecraft/last-run.log`), and a start
that fails shows the end of that log in a dialog (`zenity`, `kdialog` or `notify-send`, whichever
the desktop has). From a terminal everything is printed there, as before.

1. Make it executable, once: `chmod +x gamecraft-v0.1.0-x86_64.AppImage`.
2. Double-click it, or run it: the window opens the engine's example world. A world file or a
   project folder is an argument: `./gamecraft-v0.1.0-x86_64.AppImage my.gamecraft`.
3. The command line is behind `cli`, the first argument; everything after it goes to
   `gamecraft-cli` unchanged:

   ```sh
   ./gamecraft-v0.1.0-x86_64.AppImage cli --help
   ./gamecraft-v0.1.0-x86_64.AppImage cli render my.gamecraft --out my.png
   ./gamecraft-v0.1.0-x86_64.AppImage cli mcp
   ```

   A shell alias is shorter: `alias gamecraft-cli='/path/to/gamecraft-v0.1.0-x86_64.AppImage cli'`.
   `cli` is reserved as the first word: a world of your own called `cli` is given as a path,
   `./cli`. `--version` and `--help` are the window's, before any `cli`.

The file is mounted through FUSE when it starts, which needs the `fusermount` program (the
package `fuse3` on Debian, Ubuntu and Fedora). Where FUSE is missing or not allowed, extract
and run instead:

```sh
./gamecraft-v0.1.0-x86_64.AppImage --appimage-extract-and-run
```

In an X11 session the window needs xkbcommon's X11 library (`libxkbcommon-x11-0` on Debian and
Ubuntu, `libxkbcommon-x11` on Fedora), which KDE and most X11 desktops install; in a Wayland
session it does not.

## Exporting a game

A release of the engine is one thing; a **game made with it** is exported on its own, as
something a player opens (`docs/roadmap.md`, M11):

```sh
cargo xtask export --project examples/skirmish/project --world village --target linux --out dist/skirmish
cargo xtask export --project examples/skirmish/project --world village --target windows --out dist/skirmish
cargo xtask export --project examples/skirmish/project --world village --target web --out dist/skirmish-web
```

`--project` is the game's project folder, the one with its `pack.json`; its dependencies are
read where `project.open` reads them. `--world` is the world the game opens (the project's
first when left out). `--out` is a new or empty folder. The command is Rust in `xtask`, like
the AppImage; it builds the release binaries first unless `--no-build` says they are there.

**What every export is.** The same bundle of files, made once and checked before a target
wraps it:

- `game.gamecraft.json`, the marker that names the game: its `name` from the project's
  `pack.json` (the folder's name when it gives none), the world, the project's folder in the
  bundle, and the engine's version. The window, started without a world, looks for it beside
  its program and one folder up, and opens the game (`design/formats.md`, *A bundled game*).
  It lies where that search finds it: the AppImage's root, above `usr/bin`; the zip's `game/`,
  beside `gamecraft.exe`; the page's folder.
- the game itself, only what the world uses: the project's packs in load order, each where it
  was relative to the others (so a mod's `../skirmish/project` still resolves), with their
  prefabs, language files, menus and graphs, without the caches (`terrain/cache`,
  `far-levels/cache`), and every asset with its licence record. A
  licence record that is missing, or a pack that fails a project open, is an error that names
  the file: the project is opened with the release `gamecraft-cli` first, with the checks of
  `project.open`, and nothing is copied before it passes.
- `credits.txt`, from `asset.credits`: the text of the CC-BY records, the packs with their
  licences and authors, and the assets under other licences with what each asks for.
- **The check.** The bundle is written apart, opened again with the engine from inside it,
  and its answer compared with the project's: the packs, the world, the entity count, the
  document byte for byte, and the languages the packs give (a web export: those its world
  file finds beside it, against the project's `locale.list`), and the menus and the HUD
  profiles (a web export: those its world file lists, by id, against the project's
  `menu.list` and `hud.list`). A file the world uses that was
  not copied fails here.

**The targets.**

- **linux**: `<id>-<version>-x86_64.AppImage`, the engine's AppImage with the game in it:
  the marker and the credits at its root, the packs under `game/`. The window in it opens the
  game; the desktop entry and the icon are the game's (`icon` in `pack.json`, a PNG under
  `assets/`; else the engine's). `cli` runs the command line, and `cli` alone shows the game's
  project: `./skirmish-0.1.0-x86_64.AppImage cli`. It needs what the engine's AppImage needs
  (a Vulkan driver, FUSE).
- **windows**: `<id>-<version>-x86_64-windows.zip` with one folder, `game/`: `gamecraft.exe`
  beside the marker, the credits and the packs. Unzip it anywhere and run
  `game/gamecraft.exe`. The window is built for the toolchain of the machine that exports: on
  Windows the host's own, `x86_64-pc-windows-msvc` (the build tools of Visual Studio link it,
  and the Windows SDK gives `rc.exe`, which the build script of a dependency runs), which is
  what the release's `build-windows` job has; elsewhere it is cross-built for
  `x86_64-pc-windows-gnu`, which needs the target (`rustup target add x86_64-pc-windows-gnu`)
  and a linker for it (`mingw64-gcc` on Fedora, `gcc-mingw-w64-x86-64` on Debian and Ubuntu).
  The error names what is missing. What the zip needs of a Windows system is not known yet:
  no release has run the job.
- **web**: a static folder. `index.html`, the page's JS and wasm under names with their
  hash (`gamecraft-<hash>.js`, `gamecraft-<hash>_bg.wasm`, so a new export is never served
  from a cache), the marker, which the page names in its head (`<meta name="gamecraft-game">`,
  so the window asks for it), `credits.txt`, and the world as one file, `<world>.gamecraft`,
  with its `assets/` and its ground (`project.export {with_assets: true}`), which the page
  opens. The game's fonts are among the assets, and the marker names them (`fonts`), so the
  page fetches them and the screens are written in them (`docs/design/ui.md`, *Fonts*). The
  sounds of every pack are among the assets too, and `pack.json` beside the world file names
  them layered (the marker's `sounds`), so the page plays the world's sounds
  (`docs/design/sound.md`, *The samples a pack gives*; a project that names no sound has
  neither). The project's languages are written beside the file too, one `lang/<tag>.json` a
  language with every pack's texts layered, and the marker names their tags (`languages`), so
  the page speaks the game's words: its messages by key and its HUD
  (`docs/design/locale.md`, *A bundle*; a project whose packs give no language has no `lang/`).
  Its HUD profiles and its menus are written beside the file as well (`hud/<id>.json`,
  `menus/<id>.json`, layered by id), the `pack.json` beside the file names the profiles and
  the one a window starts with, and the marker names both (`hud`, `menus`), so the page draws
  the game's own HUD and opens its own menus (`docs/design/hud.md`, *A bundle*).
  Its map sheets, loading screens, controls, rounds, road markings, effect presets, state
  machines and inventory are beside the file too, and the marker lists them (`catalogs`).
  What the game names only while it is played is among the assets; a name a script makes up is
  printed as a warning that names the script (`docs/design/projects.md`, *Named only in play*),
  and `measured.bin` beside the file (the marker's `measured`) lets the page collide with a
  model that comes late.
  It is served by any static server and needs WebGPU in the browser; there is no
  server code. The wasm is built by the export (`wasm-bindgen --target web`, the CLI version
  the `wasm-bindgen` dependency pins; `wasm-opt` when it is on `PATH`).

The same project gives the same bytes: the files are sorted, the zip stores fixed times and
the AppImage is built with a fixed `SOURCE_DATE_EPOCH`.

Two options of the command serve the release:

- `--zip`, with `--target web`, writes the folder as one `.zip` file instead: `--out` is the
  new file (`dist/skirmish-web.zip`), and it holds the page in a folder named as the zip
  (`skirmish-web/`), so two zips unzipped together do not mix their pages. The same sorted
  files with fixed times, so a release can attach it.
- `--list` checks and prints the games a release exports, one line each (the id, the project,
  the world and the targets, tabs between), and exports nothing. Every game is opened with the
  engine as an export does before it copies anything, so the error is the export's own, naming
  the file. It uses the release `gamecraft-cli` when it is built, else the debug one; a CLI
  older than the newest file it is built from is refused, naming the binary, the file and the
  build (a build folder shared between checkouts holds the CLI of whichever tree built there
  last), and with none built the games are checked without the engine.

## The games of a release

A release also ships the example games, each as something a player opens. Which examples are
games is data, `examples/exports.json`: one entry per example that is a project folder or a
pack with a world, with its `id`, its `project` folder, the `world` it opens and its
`targets`. The `export-games` job reads the list (`cargo xtask export --list`), which checks
every game with the engine, and exports each for **web** and **linux** around the binaries
`build` made: a game's AppImage holds the window and the CLI of the release, with the window's
sound, the same bytes as the engine's own AppImage. The `build-windows` job reads the same
list on a Windows runner and exports each game that lists the windows target. The files of the
release:

- `<game>-<tag>-web.zip`: the static folder of the web export, in a folder named as the zip.
  Unzip it and serve it (WebGPU in the browser, as for any web export).
- `<game>-<tag>-linux.AppImage`: the game's AppImage, which opens the game.
- `<game>-<tag>-windows.zip`: the Windows export, made by `build-windows` on a Windows runner
  with its own toolchain (`x86_64-pc-windows-msvc`) around the window it built there. A game
  that lists the windows target has its zip or the job fails, and `publish` needs the job: a
  release ships the Windows zip of every game or is not published (since 2026-12-06; until
  2026-12-05 the zips were cross-built on Linux and could be missing). The job is untested
  until a release has run it.

`<game>` is the entry's `id`, the example's folder; `<tag>` the release tag. `SHA256SUMS` is
written again over everything, and `publish` checks every file against it before the release
is made.

**Adding a game to the releases.** Make the example a project, a folder with a `pack.json`
(itself, or its `project/`), with a world, and add an entry to `examples/exports.json`:

```json
{
  "id": "my-example",
  "project": "examples/my-example/project",
  "world": "village",
  "targets": ["web", "linux", "windows"]
}
```

`id` names the files of the release (1 to 64 letters, digits, `-` and `_`; the example's
folder), `project` is the folder under `examples/` that has the `pack.json`, `world` the world
the game opens, and `targets` holds `web` and `linux` always and `windows` when the game is
exported for Windows too (every example of the repository is: the same window is zipped with
every game). Then, from the root, `cargo xtask export --list`: it opens every game with the
engine and prints one line each (`cargo build -p gamecraft-cli` first when no CLI is built;
a CLI older than the tree is refused).
A test of xtask (`cargo test -p xtask`) fails when an example with a pack and a world is not in
the list, and when an entry does not open; CI's `check` job runs it. Its engine's part needs
the CLI of this tree in the target directory (`cargo build -p gamecraft-cli` first): with none
built, or with one older than the tree (a build folder shared between checkouts holds the CLI
of whichever tree built there last), that part is skipped, saying why, and the rest of the
check runs all the same, unless `GAMECRAFT_REQUIRE_CLI=1` says so; `cargo xtask ci` sets it,
since the gate builds the CLI first: there it is a failure. A folder that only holds assets, or
a single `.gamecraft` file (`examples/lantern`, `examples/sound-range`), is not a game: an
export opens a project folder, and the window opens those files directly.

## Verifying a download

Every file of a release, the games too, is listed in `SHA256SUMS`. Put the files next to it
and run:

```sh
sha256sum -c SHA256SUMS
```

Every line must say `OK`. The window `gamecraft` and the AppImage need a Vulkan driver;
`gamecraft-cli` does not.
