# Development

How to build, test and run GameCraft, and how to work with its VisionCraft dependency.

## Needs

- A recent stable Rust toolchain with `rustfmt` and `clippy` (1.100 at the time of writing).
- The wasm target: `rustup target add wasm32-unknown-unknown`.
- For pictures: a GPU that wgpu can use, or a software Vulkan adapter (on Debian and Ubuntu the
  package `mesa-vulkan-drivers`). Everything but pictures works without one.

The VisionCraft crates are fetched by Cargo from <https://github.com/Skediaio/visioncraft>.

## Checks

```sh
cargo xtask ci        # fmt, clippy, tests, layers, wasm: the gate
cargo xtask layers    # the layering and dependency rules of AGENTS.md
cargo xtask wasm      # cargo check for wasm32-unknown-unknown, layers L0 to L4 and the window app
```

While iterating, run less: `cargo test -p <crate>`, `cargo test -p <crate> --test <file>`,
`cargo clippy -p <crate> --all-targets -- -D warnings`.

`cargo xtask wasm` checks layers L0 to L4 and the window app (`-p gamecraft`) in one cargo
run. The app's page (`apps/gamecraft/src/web.rs`) is compiled for wasm32 only: no native build, clippy or test sees it, and it broke twice
before 2026-11-28 while every gate was green. The step is a check, not a build of the page
(Trunk builds that: `apps/gamecraft/README.md`). On a warm build folder it adds about
nothing (cargo's own run: 0.3 s); the first time, and after `apps/gamecraft` changed, the
app's check took 74 s on the build server (2026-11-28, a loaded machine with a warm
sccache; 217 MiB of check artifacts) where layers L0 to L4 from an emptied wasm folder took
117 s. What it adds is the browser crates the app alone pulls in: `web-sys`, `wasm-bindgen`,
`winit`, `wgpu` and `gilrs` built for the web.

Tests that need a GPU skip themselves, with a line that says so, when no adapter is found. Set
`GAMECRAFT_REQUIRE_GPU=1` to turn a missing adapter into a failure, as CI does.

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
cargo test --release -p gamecraft-engine --test tick_walks -- --ignored --nocapture
```

### Several builds at once

Cargo locks its build directory, so two builds of the same checkout wait for each other. An
agent that works beside others gives itself a directory of its own and removes it afterwards:

```sh
export CARGO_BUILD_BUILD_DIR=<scratch>/gamecraft-agent-<name>
export CARGO_TARGET_DIR=<scratch>/gamecraft-agent-<name>/target
```

## The VisionCraft dependency

`visioncraft-render` and `visioncraft-flora` are git dependencies pinned to one rev in the root
`Cargo.toml`. Only the crates named in rule 13 of `AGENTS.md` depend on them, and
`cargo xtask layers` checks that.

### Updating VisionCraft

1. Change the `rev` of both entries in the root `Cargo.toml` to the new commit, and run
   `cargo update -p visioncraft-render -p visioncraft-flora`.
2. Run `cargo xtask ci`. What breaks is in `gamecraft-render` or in the engine's `plants`
   module, by construction.
3. Render the worked example of `docs/agent.md` and look at the picture: a renderer change can
   be valid code and a different image.
4. Say in the commit which VisionCraft commit it moves to and what had to follow.

`wgpu` and `glam` must stay on the versions VisionCraft's renderer uses, since its types cross
the boundary; move them in the same change when VisionCraft moves.

### Working against a local VisionCraft

When a change is needed on both sides, point Cargo at a checkout beside this one without
touching the manifest. Put this in `.cargo/config.local.toml` (ignored by git):

```toml
[patch."https://github.com/Skediaio/visioncraft"]
visioncraft-render = { path = "../visioncraft/crates/visioncraft-render" }
visioncraft-flora = { path = "../visioncraft/crates/visioncraft-flora" }
```

and pass it to the commands that should use it:

```sh
cargo --config .cargo/config.local.toml test -p gamecraft-render
```

Paths in that file are relative to the directory that holds `.cargo`. The change is finished
when VisionCraft's side is on its `main` and the rev here points at it; a commit never depends on
the local file.
