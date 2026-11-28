# The physics spike

Throwaway evidence for the proposal `docs/design/physics.md` (the decision *Physics: own or an
existing library*, `docs/decisions.md`). It is its own workspace: not a member of the engine's
workspace, not built or linted by any gate, and no engine crate depends on it or on a physics
library. Delete it when the decision is taken and its scenario lives in `gamecraft-wasmcheck`.

## What it measures

One scene, built with sums, products and square roots only, so that the input is the same bits
on every target: 200 boxes (2000 for the timings) drop onto a bumpy triangle-mesh ground beside
a tilted slab and a block and are stepped for 600 ticks of 1/60 s, four substeps a tick. Every
60 ticks the raw bits of every dynamic body's translation and rotation are hashed (FNV-1a), and
so are the velocities and the sleeping flags. Natively and as wasm32 in Node, the two reports
must agree at every checkpoint. The same scene is also run at 8,192 m and 32,768 m from the
origin, to see what f32 costs far away.

The library is a backend behind one trait (`src/backend.rs`), chosen by cargo features:

| Features | Backend |
|---|---|
| `rapier-f32`, `strict` (the default) | `rapier3d` 0.36.1 with `enhanced-determinism` |
| `rapier-f64`, `strict` | `rapier3d-f64` 0.36.1 with `enhanced-determinism` |
| `rapier-f32` alone | `rapier3d` with its default features: the control, expected to differ |
| `box3d` | `box3d-rust` 0.5.0, f32 |
| `box3d`, `double` | `box3d-rust` in its large-world mode |

## How to run it

In `spikes/physics/`, with a Rust toolchain and the `wasm32-unknown-unknown` target:

```sh
cargo build --release --bin physics-spike                 # the default backend
./target/release/physics-spike report 200 0               # the JSON report, with the step times
./target/release/physics-spike dump 200 0                 # one JSON line per checkpoint
./target/release/physics-spike bench 2000 600             # step times at the origin, no checkpoints
cargo build --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target nodejs --out-dir bindgen target/wasm32-unknown-unknown/release/gamecraft_physics_spike.wasm
cp run.mjs bindgen/
node bindgen/run.mjs bindgen/gamecraft_physics_spike.js report 200 0
python3 tools/compare.py native.json wasm.json            # equal, or the first checkpoint that differs
python3 tools/dumpdiff.py native.jsonl wasm.jsonl         # the first body and component that differ
```

`wasm-bindgen` must be the version of the `wasm-bindgen` dependency in `Cargo.toml` (0.2.130
here), and Node the major of the CI job that runs `cargo xtask wasm-hash` (26). A variant builds
with `--no-default-features --features <...>`; give each variant its own `CARGO_TARGET_DIR`, or
one run picks up another's binary.

## Layout

- `src/scene.rs`: the scene as data in f64 (seed, ground, obstacles, boxes).
- `src/backend.rs`: the trait; `src/rapier_backend.rs`, `src/box3d_backend.rs`.
- `src/lib.rs`: the run, the hashes, the dumps, the report.
- `src/bin/spike.rs`: the native runner. `src/wasm.rs`: the wasm exports. `run.mjs`: the Node driver.
- `tools/compare.py`, `tools/dumpdiff.py`: the comparisons.
