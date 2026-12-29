# Development

How to build, test and run GameCraft, and how to work with its VisionCraft dependency.

## Needs

- A recent stable Rust toolchain with `rustfmt` and `clippy` (1.100 at the time of writing).
- The wasm target: `rustup target add wasm32-unknown-unknown`.
- The Windows target, for the check that xtask, its tests too, builds where a release runs it (a
  check needs no linker): `rustup target add x86_64-pc-windows-msvc`.
- For pictures: a GPU that wgpu can use, or a software Vulkan adapter (on Debian and Ubuntu the
  package `mesa-vulkan-drivers`). Everything but pictures works without one.
- For sound natively (optional): `cargo build -p gamecraft --features native-audio` needs
  ALSA's development files on Linux (`libasound2-dev` on Debian and Ubuntu, `alsa-lib-devel`
  on Fedora). The default build needs none and sounds nothing natively (the browser has Web
  Audio). The release binaries and the AppImage are built with it. To test it, use a machine
  with ALSA's development files: `cargo test -p gamecraft --features native-audio`.
- For Windows (optional): on Windows the stable toolchain is `x86_64-pc-windows-msvc`, and the
  build needs the C++ build tools of Visual Studio (the linker) and the Windows SDK (`rc.exe`,
  which the build script of a dependency runs). A release builds the programs for that target on a
  Windows runner (`build-windows`, `docs/releasing.md`); the gate checks the window and xtask
  before that (`cargo xtask windows --app`, below), and only the CLI is first built there. From
  another system `cargo check --locked --target x86_64-pc-windows-msvc -p gamecraft-cli -p
  gamecraft -p xtask` needs the target (`rustup target add x86_64-pc-windows-msvc`) and links
  nothing: the window and xtask check without more, the CLI stops in that build script, which
  looks for `rc.exe` and finds none.

The VisionCraft crates are fetched by Cargo from <https://github.com/Skediaio/visioncraft>.

## Checks

| Tier | Command | When |
|---|---|---|
| T0 | `cargo xtask check` | After every edit round: the lock file, then apply fmt, then clippy. |
| T1 | `cargo xtask ci-fast` | Before a commit: the lock file, fmt check, clippy, non-GPU tests, layers and wasm. |
| T1g | `cargo xtask ci-gpu [--only <binary>...]` | When the diff touches `gamecraft-render`, the window or the CLI's pictures. |
| T2 | `cargo xtask ci` | Full gate, once per integration batch by the orchestrator, never per task. |

`ci --no-gpu-tests` is an alias for T1. `ci-gpu` runs all picture binaries by default;
`--only` selects one or more names, repeated or space-separated. Use `package::binary` to
disambiguate; a bare name selects all matching binaries.

GitHub runs as little as possible, and only on pull requests (owner, 2026-12-16): nothing on a
push. On a pull request, draft or ready, it runs only the light jobs `quick` and `quick-tests`
(formatting, clippy, layers, wasm, the Windows check of xtask and the tests of xtask and of
the crates the pull request changes). The window's Windows check is not among them: GitHub's
minutes are scarce, and `cargo xtask ci` runs it. The full gate is T2, `cargo xtask ci`, on the build server before a merge
(`AGENTS.md`, *Merging*). On GitHub it runs only for a release (`docs/releasing.md`): T1 as the
`check` job, the pictures as `cargo xtask gpu-tests --shard N/M` in sixteen shards
(`SHARD_COUNT` of `xtask/src/gpu_tests.rs`) with
`RUST_TEST_THREADS=2`: two picture tests at a time, the memory of a hosted runner; and what
`cargo xtask ci` does not do: `cargo deny`. Beside the gate a release runs the tests of the
window's sound (`native-audio`, its own job), builds the programs for Windows and plays one of
its pages in a browser. Every job that builds tests on a hosted machine sets
`CARGO_PROFILE_DEV_DEBUG=0` for the whole job (`quick-tests`, `check`, `native-audio`; the
shards do the same through xtask): with line tables the window's and gamecraft-render's test
programs are 370 to 520 MB each and the build directory of a pull request's tests stood at
76 GB, which lost the job its machine (2026-12-27). A test of xtask keeps it so.
A release need not run the gate on GitHub when the build server gated the same tree the day
before: `cargo xtask gate-proof` makes the proof of that, a small file that says every step of
the gate ran on a tree and passed, which the release reads and checks (`docs/releasing.md`, *The
gate proof*). The gate it covers is one list in `xtask/src/gate_proof.rs`, kept equal to the
jobs of `ci.yml` by a test; `cargo xtask ci` covers less than the list (it has no `wasm-hash`
and no `cargo deny`), so the proof is made with `gate-proof run`, in a clean checkout of the
tree, not from a `ci` that passed.
Optionally `cargo xtask ci --nextest` uses [cargo-nextest](https://nexte.st/docs/installation/)
for tests and runs doc tests separately. Install it with `cargo install cargo-nextest --locked`;
it is not required in CI. The `gate` profile limits GPU tests to two at a time; update its
filter in `.config/nextest.toml` along with the GPU list in `xtask/src/gpu_tests.rs`.

The first step of `cargo xtask ci`, of `cargo xtask ci-fast` and of `cargo xtask check` runs
`cargo metadata --locked --format-version 1` to check `Cargo.lock`, and it is the first step of
the `quick` job of a pull request (ci.yml). A lock file out of date refuses every `--locked`
build of a release while fmt, clippy and the tests stay green without it, so nothing may run
before that check (2026-12-28).
The `xtask` alias also uses `--locked`, so Cargo cannot silently update the lockfile before
the check runs. If Cargo reports a stale lockfile, run `cargo metadata` or a build locally
and commit `Cargo.lock`.

```sh
cargo xtask gpu-tests --shard 1/16   # a sixteenth of the picture tests (the release gate's `gpu-tests` job)
cargo xtask gpu-tests --shard 1/16 --dry-run   # its binaries and the seconds expected per shard
cargo xtask gpu-build gpu-artifacts   # build once into a new directory
./gpu-artifacts/xtask gpu-tests --shard 1/16 --prebuilt gpu-artifacts   # run without Cargo
cargo xtask layers    # the layering and dependency rules of AGENTS.md
cargo xtask wasm      # cargo check for wasm32-unknown-unknown, layers L0 to L4 and the window app
cargo xtask windows [--app]   # cargo check --target x86_64-pc-windows-msvc: xtask and its tests (--app: the window too, all its targets); they build for a release's Windows job
cargo xtask wasm-hash [--time]   # the determinism scenarios natively and as wasm in Node, every hash compared; --time also prints each one's time
cargo xtask release-check v0.1.0   # a release tag against the manifest, with its notes
cargo xtask appimage --tag v0.1.0 --out dist   # the AppImage of a release build
cargo xtask export --project examples/skirmish/project --target linux --out dist/skirmish   # a game exported
```

Prebuilt binaries contain absolute paths to fixtures and application executables. Use the same
absolute checkout path to build and run them; the runner refuses a different path. The directory
includes the runner itself, so no compilation is needed on the test machine. CI archives the
executables with `tar` to preserve their permissions and restores the application binaries.

Releases are tags: `docs/releasing.md`.

While iterating, run less: `cargo test -p <crate>`, `cargo test -p <crate> --test <file>`,
`cargo clippy -p <crate> --all-targets -- -D warnings`.
For `gamecraft-sim`, `gamecraft-engine`, `gamecraft-project` and `gamecraft-automation`,
integration tests share the `it` binary; select one module with
`cargo test -p <crate> --test it <module>::`.

`cargo xtask wasm` checks layers L0 to L4 and the window app (`-p gamecraft`) in one cargo
run. The app's page (`apps/gamecraft/src/web.rs`) is compiled for wasm32 only: no native build, clippy or test sees it, and it broke twice
before 2026-11-28 while every gate was green. The step is a check, not a build of the page
(Trunk builds that: `apps/gamecraft/README.md`). On a warm build folder it adds about
nothing (cargo's own run: 0.3 s); the first time, and after `apps/gamecraft` changed, the
app's check took 74 s on the build server (2026-11-28, a loaded machine with a warm
sccache; 217 MiB of check artifacts) where layers L0 to L4 from an emptied wasm folder took
117 s. What it adds is the browser crates the app alone pulls in: `web-sys`, `wasm-bindgen`,
`winit`, `wgpu` and `gilrs` built for the web.

`cargo xtask windows` checks xtask with `--all-targets`, its tests among them. Until 2026-12-27
it checked the program alone, and the tests did not compile for `x86_64-pc-windows-msvc` (17
errors, unix permission bits and symbolic links in tests) while every gate was green: no job
runs xtask's tests on Windows, so only a check can see it. A test of a thing that exists under
unix only (permission bits, symbolic links, a shell script made a program by its mode) is
`cfg(unix)`, with a sentence why; a test that only used a unix way by habit holds on both. A
check needs no linker and runs no test. What the tests add to the step is the test code of
xtask alone, for the crate has no dependency of its own beyond `serde_json`: on the build
server (2026-12-27) the check took 0.18 s for all targets and as much for the program alone
with nothing to do; after an edit of xtask's code 0.68 s, where the program alone took 0.44 s;
and 3.3 s the first time, with the test targets still to check.

**The window too** (`--app`, 2026-12-27). Until that day the first that compiled the window for
`x86_64-pc-windows-msvc` was the release's own Windows runner, after the tag: a fault there cost
a whole release. `cargo xtask ci` ends with `cargo xtask windows --app`, which also runs
`cargo check --locked -p gamecraft --all-targets --target x86_64-pc-windows-msvc` with
`RUSTFLAGS=-D warnings` (the workspace's warnings denied, as the gate's clippy denies them for
every crate; `cargo check` takes no `-D` of its own). All targets: the window's tests share
`gamecraft-cli/tests/common/peers.rs` with the command line's, and the first thing the step
denied was two imports of that file that `hold_up` uses under unix only. The command line stays
out, and the step says so itself: `turso_sdk_kit`'s build script wants a resource compiler
(`rc.exe`), which only Windows has. In a pool slot on the build server (2026-12-27) the step took
2 s warm and 182 s cold (the window's 160 s of it); the xtask check alone, which the job `quick`
of ci.yml keeps to, took 12 s warm and 8 s cold. Nothing measured by time runs beside it.

**Where it runs matters.** `cargo xtask ci`: yes. The job `quick` of ci.yml: no, it keeps to
`cargo xtask windows` (xtask alone) as it did, for it runs on every pull request and GitHub's
minutes are scarce; the comment above the step in ci.yml says the same. A test of `xtask`
(`workflows::the_windows_check_runs_in_the_quick_job_and_in_ci_with_the_window`) holds both
and the reason: `quick` runs the one and not the other, `ci` ends with the other, and the two
texts differ on `--app` alone.

Tests that need a GPU skip themselves, with a line that says so, when no adapter is found. Set
`GAMECRAFT_REQUIRE_GPU=1` to turn a missing adapter into a failure, as CI does. xtask's tests of
the export list skip their engine's part the same way when the target directory holds no
`gamecraft-cli` this tree can use (none, or one older than the tree, as a build folder shared
between checkouts gives); `GAMECRAFT_REQUIRE_CLI=1` turns that into a failure, and `cargo xtask
ci` and `ci-fast` set it, since the gate builds the CLI before its tests. One picture
test (`gamecraft-render`'s `weapon_pose`) dresses a character in the gear of a pack that is not
in this repository; `GAMECRAFT_EXTERNAL_PACKS` names that pack's `packs/` folder (relative to
the repository's root, or absolute), and without it the test skips.

A test binary that needs the GPU makes one device for all of its tests and runs them one at a
time: `gpu()` in `crates/gamecraft-render/tests/gpu.rs` and in
`apps/gamecraft/tests/offscreen.rs` is the pattern; copy it into a new test file. A device per
test, in the harness's parallel threads, is not safe on a software adapter. The offscreen tests,
each on a device of its own, killed their test binary with a SIGSEGV two seconds in, on two
runs of the release gate on GitHub's runner (lavapipe 26.0.8, four vCPUs), while the same binary
passed on the build server and in an `ubuntu:26.04` container with that mesa, and passed on
that runner when the three tests were started by hand. So it is a race between the threads
that each make a device and a renderer, not a fault of one test: the first frame comes fifty
seconds in on that runner, and the crash came at two.

Renderers on one device share their pipelines (`docs/decisions.md`, 2026-12-23): the first
renderer of a process compiles them and the next ones find them, so a picture test file pays
for one renderer whatever its number of tests, as long as they share the file's device. Count
with `WorldRenderer::pipeline_builds` (what this renderer compiled) and
`pipeline_share_stats(device)` (what the device's renderers compiled and found).

Keep one `WorldRenderer` alive at a time in a test: compare the pictures, the statistics and
the counts, then drop the renderer before the next one is made. On the software adapter a
renderer's pipelines hold about 0.7 GB of host memory for as long as it lives (1.4 GB before
2026-12-03), a picture's own pipelines 0.9 GB more, and a process keeps its peak: the
allocator does not hand it back. Three renderers alive at the end of each `far_cache` test
cost 5.5 GB a test and, four at a time, the 16.3 GB that shut a hosted runner down
(`docs/decisions.md`, 2026-12-03). Measure a test binary's peak with `/usr/bin/time -v`
on the test executable, with `LP_NUM_THREADS=4` and `MESA_SHADER_CACHE_DISABLE=true` for a
hosted runner's four cores and empty cache.

What a test binary draws is counted, not guessed: `GAMECRAFT_PICTURE_LOG=<file>` makes every
process write one line per adapter opened, renderer made, world sync, clock advance, pose read
and picture or live frame drawn, with its size, the time it took in microseconds and the
process (`crates/gamecraft-render/src/picture_log.rs`). It is off unless the variable is set.
The picture tests are nearly all of the time of the gate (`docs/releasing.md`), so a test draws
only the pictures it looks at and runs the clock with `WorldRenderer::advance`; before and after
such a change, count:

```sh
GAMECRAFT_REQUIRE_GPU=1 GAMECRAFT_PICTURE_LOG=out/picture.log \
  cargo test -p gamecraft-render --test <file> -- --test-threads=1
```

What a line says of a software adapter (2026-12-07, counted on the picture tests): a clock
advance is under 2 ms, and a picture is about a second when the renderer lives at the quality
a picture is drawn at. A renderer that lives at another quality, as one made with
`WorldRenderer::new` does before a live frame, compiles the still's whole family of pipelines
again at every picture: VisionCraft's `render_still` builds them when the still's quality
differs from the renderer's (`offscreen_pipelines`, `still.rs`) and keeps none. That was 45 to
100 s per picture on the software adapter and 13.5 to 17.8 s on a hosted runner, whatever the
picture's size, and nearly all of the time of the picture tests. So a renderer that only makes
pictures is made with `WorldRenderer::new_for_stills` (the picture tests and the command
line's `serve`), and a test that needs a pose, not pixels, reads it after
`WorldRenderer::advance`. Until VisionCraft keeps a still's pipelines, every `view.render` of
a window's renderer still pays that compile.
A renderer that draws live frames at a quality is made with `WorldRenderer::new_live`, as
`GameView::new` does: `new` followed by `set_quality` compiles every pipeline of the scene
twice, for a live frame uses the full shaders and `new` makes the fast ones
(`docs/decisions.md`, 2026-12-23). What a renderer costs then is its one set of pipelines, on
the calling thread: the software driver translates and optimises the shader again for every
pipeline, so a test binary with many renderers uses one core however many the machine has.
What things cost on a world of 300 000 entities is counted by tests that run with the rest:
`gamecraft-sim`'s `at_scale` (rays, lines of sight, a tick with eight walkers),
`gamecraft-engine`'s `window_cost.rs` (a window tick, by walks of the world) and `tick_walks.rs`
(a hashed tick, a `sim.state`, the game master's overview and a World command on a running
world: by walks, by entities looked at and by pieces of text written again),
`gamecraft-sim`'s `a_change_costs_its_entities_not_the_world` and `gamecraft-world`'s
`an_update_writes_the_pieces_of_what_changed_however_large_the_world` (the take-over of a
change and the text it writes again). They assert the counts, never the times. What the start
of a simulation, a tick and a World command on a running world cost, part by part, is a
release bench that is ignored otherwise:

```sh
cargo test --release -p gamecraft-engine --test it tick_walks:: -- --ignored --nocapture
```

A test that starts a program with a piped standard error reads that pipe to the end
(`apps/gamecraft-cli/tests/common/mod.rs`, `Log::drain`): a pipe nobody reads fills, and a
reader that goes away fails the program's next write to it. The command line says its
diagnostics through `say!` (`apps/gamecraft-cli/src/diag.rs`), which lets a failed write go, so
a server whose standard error nobody reads keeps serving (`net_play`, 2026-12-18): `eprintln!`
panics on a broken pipe, and `net_mcp`'s tests, which read the server's address line and
dropped the pipe, failed on GitHub's four-vCPU runner (the woken reader closed the pipe before
the server wrote its second line: `Connection refused`, in two runs of two) and passed on the
build server's thirty-two cores. A race that shows on a hosted runner and not on the build
server is reproduced there with the runner's userland and CPUs: in an `ubuntu:24.04` container
(`--network=host`, a toolchain of its own, `taskset -c 0-3` on the test binary and its programs)
that test failed 11 of 20 runs with the base and 0 of 20 with the fix (2026-12-18).

The window says its diagnostics the same way (`apps/gamecraft/src/diag.rs`, `say!`; in the
browser on the console): a window whose standard error was a pipe nobody reads died on its
first line with exit 101, on an option it did not know or a world it could not open, and its
usage and its version, on a standard output a shell stopped reading (`gamecraft --version |
head -c 0`), panicked in `println!`. `apps/gamecraft/tests/stderr_pipe.rs` starts the program
with a pipe whose reading end is dropped before the spawn (every write to it fails, on every
machine): the diagnostic is let go and the program ends with 2; the usage and the version end
with 1 and the error told (2026-12-18).

### The AppImage

A release also ships one file that runs the window and the CLI without an install, the AppImage
(`docs/releasing.md`, *The AppImage*). It is packed by the workspace itself, from a release
build:

```sh
cargo build --locked --release -p gamecraft-cli -p gamecraft
cargo xtask appimage --tag v0.1.0 --out dist
```

`cargo xtask appimage` builds the AppDir (the two binaries in `usr/bin`; an `AppRun` that runs
the window, or the command line after a first argument `cli`; a desktop file; the icon of
`apps/gamecraft/icon`; the licences), downloads appimagetool and the AppImage runtime into
`$XDG_CACHE_HOME/gamecraft`, checks both against the sha256 pinned in `xtask/src/appimage.rs`
and runs the tool. The release workflow calls that one command, so CI and a local run pack the
same way. It needs `file`, `desktop-file-validate` (the package `desktop-file-utils`),
`sha256sum`, and `curl` for the first download. `GAMECRAFT_APPIMAGETOOL` and
`GAMECRAFT_APPIMAGE_RUNTIME` name copies of the two downloads instead of the cache; they are
checked the same.

**Moving a pin.** Change the release URL and its sha256 in `xtask/src/appimage.rs` together:
download the new asset, take its hash with `sha256sum`, and confirm it with a second download
or with the project's signature where it publishes one. appimagetool fetches the runtime from
a moving build of its own unless `--runtime-file` names one: that is why the runtime is pinned
here too.

**What is not in it.** No C library, Vulkan loader or graphics driver: they come from the
system, as for the plain binaries. The binaries link `libc`, `libm` and `libgcc_s` alone (the release binaries add `libasound`, for sound), and
open the rest by name when a window opens: `libvulkan` and `libEGL` (wgpu), `libwayland-client`
and `libwayland-egl` (Wayland), `libX11`, `libxcb`, `libXi`, `libXcursor`, `libX11-xcb`,
`libxkbcommon` and `libxkbcommon-x11` (X11). A stock Ubuntu or Fedora desktop has all of them
under Wayland; `libxkbcommon-x11` is the one a bare X11 desktop may lack.

### Exporting a game

`cargo xtask export` makes a game of this repository as something a player opens: an AppImage
for Linux, a zip for Windows, a static folder for the Web (`docs/releasing.md`, *Exporting a
game*). It is Rust in `xtask` too, and needs, over what the AppImage needs:

- **web**: the target `wasm32-unknown-unknown` and the `wasm-bindgen` CLI, the version the
  workspace pins (as `cargo xtask wasm-hash` checks it; `GAMECRAFT_WASM_BINDGEN` names a copy).
  `wasm-opt` is used when it is on `PATH`; without it the wasm is bound as it was built.
- **windows**: the window is built for the toolchain of the machine. On Windows that is the
  host's own, `x86_64-pc-windows-msvc` (Visual Studio's build tools and the Windows SDK), and
  `cargo build --locked --release -p gamecraft` beside the CLI is enough; the release workflow
  does that on a Windows runner (`build-windows`). Elsewhere it is cross-built for
  `x86_64-pc-windows-gnu`, which needs the target (`rustup target add
  x86_64-pc-windows-gnu`) and its linker (`sudo dnf install mingw64-gcc` on Fedora, `sudo apt
  install gcc-mingw-w64-x86-64` on Debian and Ubuntu). The error names both when they are
  missing.
- the release binaries of `gamecraft-cli` and `gamecraft`: built first, unless `--no-build`
  says they are in the target directory. The project is opened and checked with the CLI
  before anything is copied, and the bundle is opened again from inside itself after.

The wasm of a web export is built the way `cargo xtask wasm-hash` builds it, in release, and
bound with `wasm-bindgen --target web`; a browser check of the folder is the page's own smoke
script (`node apps/gamecraft/browser-smoke/smoke.mjs --dist dist/skirmish-web --software-gpu`).
It starts a game that opens with a start menu of its own the way a player does, with the keys, and
then checks it like any other. `apps/gamecraft/browser-smoke/plants-smoke.mjs`, called the same
way on an export of a game with plants, opens it seven times and checks what the browser keeps
of them. Both wait until the page says that it drew the world, as every browser check does from
one module (`apps/gamecraft/browser-smoke/page-wait.mjs`): the loading screen presents frames
too. A release runs both on a page it ships (the `page` job); a pull request runs neither.
With `--zip` a web export is one zip of its folder, as a release attaches it, and
`cargo xtask export --list` checks and prints the games a release exports
(`examples/exports.json`, `docs/releasing.md`, *The games of a release*).

### Several builds at once

Cargo locks its build directory, so two builds of the same checkout wait for each other. An
agent that works beside others gives itself a directory of its own and removes it afterwards:

```sh
export CARGO_BUILD_BUILD_DIR=<scratch>/gamecraft-agent-<name>
export CARGO_TARGET_DIR=<scratch>/gamecraft-agent-<name>/target
```

## The VisionCraft dependency

`visioncraft-render`, `visioncraft-flora` and `visioncraft-core` are git dependencies pinned to one
revision of VisionCraft in the root `Cargo.toml`: a release by `tag`, or between releases a commit
of its `main` by `rev`, and back to a tag with the release that has it. Since 2026-12-29 it is
`rev = "c8a808c..."`, of the branch `release/showcase52` until that is on its `main`: over
`fe256f7` (2026-12-06, the sprites and tile maps of `design/sprites.md`, over the release
`v0.2.7`) it shares the pipelines of a device between renderers, keeps the pipelines of a still
for the next one, walks over the items a scene has, not over those it ever had, compiles a
pipeline when it is first used or when its host asks, turns a particle to the camera wherever that
looks, lets the rain fall in the world whatever the eye does, ends an item where the host's
stand-in draws, moves an item's instances without a change of the scene, and compiles into a
pass's shader only the panes that pass can meet, glass and an interior pane in one call, and
gives shallow water, whose depth is on its vertices, no waves of its own. Only the
crates named in rule 13 of `AGENTS.md` depend on them, `cargo xtask layers` checks that, and
`cargo xtask release-check` refuses three entries that do not pin the same revision.

### Updating VisionCraft

1. Change the `tag` (or `rev`) of the three entries in the root `Cargo.toml` together, and run
   `cargo update -p visioncraft-render -p visioncraft-flora -p visioncraft-core`. `Cargo.lock`
   then names the commit, so a `--locked` build stays on it even if the tag were moved; list
   what else the lock changed, if anything.
2. Run `cargo xtask ci`. What breaks is in `gamecraft-render` or in the engine's `plants`
   module, by construction.
3. Render the worked example of `docs/agent.md` and look at the picture: a renderer change can
   be valid code and a different image. Compare the pictures of the tests with those of the
   previous tag, and change what a test expects only where the difference is one VisionCraft
   made on purpose (name its commit).
4. Say in the commit which VisionCraft release it moves to and what had to follow.

`wgpu` and `glam` must stay on the versions VisionCraft's renderer uses, since its types cross
the boundary; move them in the same change when VisionCraft moves.

### egui

The interface (the HUD of `design/hud.md`, later the inventory screen) is built and painted with
egui 0.38 and egui-wgpu 0.38 (MIT/Apache-2.0) in `gamecraft-render`, headless and with minimal
features (egui's default fonts; no accesskit, no winit in the renderer). egui-wgpu needs the same
wgpu as the renderer (30): move all three together. egui-winit (input) is only for `apps/gamecraft`,
when a screen needs input. `cargo deny check` covers their licences: egui's default fonts (the crate `epaint_default_fonts`) are under the SIL Open Font Licence 1.1 and the Ubuntu Font Licence 1.0, allowed for that crate only in `deny.toml`; a pack font will be a CC0 or CC-BY asset.

## The patched glamx

`glamx` 0.3.1 is built from `vendor/glamx`, a copy of the published crate with one change, through
`[patch.crates-io]` in the root `Cargo.toml` (`vendor/glamx/GAMECRAFT.md` has the patch and the
reason). Its eigensolver, with which parry diagonalizes every body's inertia
(`MassProperties::with_inertia_matrix`), called the platform's `acos` and `cos` in a std build,
which parry's `enhanced-determinism` does not reach: a body of several colliders turned differently
in its last bits natively and in wasm, and the `wasm-hash` job of CI refused `decomposed-crate`
(2026-12-09). The copy is excluded from the workspace: it is a dependency like any other, built
with the workspace's profiles and not checked by `cargo xtask layers`; `rustfmt` is not run on it.

### Dropping the copy

When a release of glamx has the change: delete `vendor/glamx`, the `exclude` and the
`[patch.crates-io]` entry of the root `Cargo.toml`, run `cargo update -p glamx`, and remove the row
in `ATTRIBUTION.md` and this section. The native checkpoints of the scenarios with bodies move
when the release computes other last bits than the copy: re-pin them, natively and in CI, and list
them in the commit.

### Working against a local VisionCraft

When a change is needed on both sides, point Cargo at a checkout beside this one without
touching the manifest. Put this in `.cargo/config.local.toml` (ignored by git):

```toml
[patch."https://github.com/Skediaio/visioncraft"]
visioncraft-render = { path = "../visioncraft/crates/visioncraft-render" }
visioncraft-flora = { path = "../visioncraft/crates/visioncraft-flora" }
visioncraft-core = { path = "../visioncraft/crates/visioncraft-core" }
```

and pass it to the commands that should use it:

```sh
cargo --config .cargo/config.local.toml test -p gamecraft-render
```

Paths in that file are relative to the directory that holds `.cargo`. The change is finished
when VisionCraft has released what it needs and the tag here points at that release; a commit
never depends on the local file. A branch that waits for the release may pin a commit (`rev`) of
VisionCraft's integration branch meanwhile; what is merged into `main` pins a tag
(`docs/decisions.md`, 2026-11-29).
