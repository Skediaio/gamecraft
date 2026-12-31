# Physics: rigid bodies for M4

A proposal of 2026-11-28 for the open decision *Physics: own or an existing library*
(`decisions.md`). The owner decided on 2026-11-28 (the list is at the end), and steps 1 to 4
of the migration plan below are in the engine: step 1 since that day (the dependency, the
adapter `gamecraft-sim/src/physics.rs` and the oracle scenario of `gamecraft-wasmcheck`), step
2 on 2026-11-28 (the orientation in the document) and steps 3 and 4 on 2026-11-29 (the static
colliders and the dynamic bodies: the `body` component and the `body.*` commands); steps 5 to 8
between 2026-12-06 and 2026-12-05 (`roadmap.md`), step 9 and the documents of step 10 on
2026-12-06 (*Performance and limits*). The evidence remains the spike in `spikes/physics/`,
outside the workspace, whose scene the oracle scenario repeats.

## The recommendation

**Wrap a library, and write none of it: Rapier, behind one module of `gamecraft-sim`.**

- `rapier3d-f64` 0.36.1 (Apache-2.0), or `rapier3d` if the owner prefers f32 (*f32 or f64*,
  below), with its `enhanced-determinism` feature and without `parallel` and `simd8`. The version
  is pinned exactly and moves on purpose, as VisionCraft's release tag does.
- One adapter module, `gamecraft-sim/src/physics.rs`, the only file that names a Rapier type.
  It speaks the engine's terms (an entity's shape or model, a pose in metres and degrees, a
  tick), answers `SimError` sentences where the library would panic, and refuses what the library
  must not see: stale handles, a number that is not finite, counts beyond a cap.
- The spike's scene becomes a scenario of `gamecraft-wasmcheck`. From the first commit with
  physics, `cargo xtask wasm-hash` and CI prove that native x86_64 and wasm32 give the same bits,
  and the golden hashes move only when the Rapier version moves.
- Character movement stays GameCraft's own. A rigid body becomes a moving solid to it.

Why a library: the scope of M4 is a collision library and a constraint solver with a long tail
of stability cases; the two credible candidates have it, bit-identical natively and as
wasm32 in Node in the spike, and neither costs a year of engine work that scripts, characters,
navigation and networking are waiting for.

Why Rapier: six years of releases, one company behind it, a set-and-builder API with no ECS of
its own that maps onto `Sim`, every shape and joint M4 lists, a kinematic character controller
and a ray-cast vehicle controller to borrow from, f32 and f64 from one source, and snapshots. Its
cross-platform determinism is a maintained contract with tests on every target of its CI, which
the spike confirms for the pair GameCraft needs.

Why not Box3D's Rust port today: it is the better idea on paper (deterministic by construction:
serial, scalar, its own trigonometry) and it passed the same spike, but the port is five months
old, one porter's work with a C-mirror API, on top of an engine that is itself five months old.
It is the named alternative: re-evaluate it at the start of M4 and at each step of the plan
below; the adapter keeps the switch small and the spike makes it an hour's work.

## The candidates

Facts below are from crates.io, the repositories and the crate sources on 2026-11-28.

| | Licence | wasm32 | Deterministic mode | Since | Fit |
|---|---|---|---|---|---|
| Rapier `rapier3d`, `rapier3d-f64` | Apache-2.0 | yes, `no_std` core | `enhanced-determinism` | 2020 | sets and builders, no ECS: good |
| Avian `avian3d` | MIT OR Apache-2.0 | yes, with Bevy | `enhanced-determinism` | 2022 | a Bevy plugin: excluded |
| Box3D `box3d-rust` | MIT | yes | by construction | 2026 | a C mirror: usable |
| parry `parry3d` and our solver | Apache-2.0 | yes | `enhanced-determinism` | 2020 | collision only: the solver is ours |
| Writing our own | MIT | ours to keep | ours to keep | — | full control, and a year |

### Rapier

[rapier3d](https://crates.io/crates/rapier3d) and
[rapier3d-f64](https://crates.io/crates/rapier3d-f64) 0.36.1 (2026-10-10) by Dimforge,
[Apache-2.0](https://github.com/dimforge/rapier/blob/master/LICENSE), rust 1.86; 6.1k stars,
2.3M and 4.6M downloads; ten releases in the first ten months of 2026. **wasm32:** the
crates are `no_std` with an `alloc` core and a `std` feature, list `wasm` as a category,
ship official JavaScript bindings and a browser testbed, and the spike builds `rapier3d` for
`wasm32-unknown-unknown` in under two minutes and runs it in Node. **Deterministic mode:**
`enhanced-determinism` is `simba/libm_force` and `parry3d/enhanced-determinism`: every
transcendental function goes through the Rust `libm` crate, glam's scalar core replaces its
SIMD one, hash maps become insertion-ordered `IndexMap`s, some iterator orders are pinned,
and stored impulses canonicalise signed zeros (0.35.0). The solver is always four lanes wide
over the `wide` crate (SSE on x86_64, scalar where the target has no SIMD: wasm32 without
`simd128`); since 0.35.0-beta.0 the crate tests that the lanes are bit-identical to the
portable reference, op by op (`tests/simd_backend_parity.rs`) and end to end with a golden
hash that CI runs on every target (`tests/simd_backend_determinism.rs`); `simd8` with it is
a compile error. The [user guide](https://rapier.rs/docs/user_guides/rust/determinism/)
states the contract: by default the library is deterministic on one machine only; across
machines it needs the feature, targets that comply with IEEE 754-2008 ("most modern
mainstream processors as well as WASM targets"), and inputs computed with its own
transcendental functions, not the platform's. Found and patched 2026-12-09: `glamx`'s own
eigensolver, with which parry diagonalizes every inertia tensor, still called the platform's
`acos` and `cos` in a std build, so a body of several colliders turned differently in its last
bits natively and in wasm; GameCraft builds it from a copy with those calls through `libm`
(`docs/development.md`, *The patched glamx*). The CHANGELOG of 0.35.0-beta.0 adds that
`parallel` may be combined with it ("results bitwise identical for any thread-pool size")
and that "cross-platform reproducibility still requires matching numeric features
(`block-solver`, f32 vs f64)". **Maintenance:** active, with breaking releases: 0.36.0 moved
`ContactPair::manifolds` and made older snapshots unloadable. Determinism bugs were fixed
over the years (0.3.1, 0.6.1, 0.7.1, issue 868, the signed zeros of 0.35.0), which is what a
contract in use looks like. The README says AI assistance is used for documentation,
changelogs, tests and CI, with human review. **API fit:** `PhysicsWorld` holds
`RigidBodySet`, `ColliderSet`, `ImpulseJointSet`, `MultibodyJointSet`, a broad phase, a
narrow phase and islands; bodies and colliders are built from builders and keyed by handles.
Shapes: ball, cuboid, capsule, cylinder, cone, convex hull, convex mesh, triangle mesh,
height field, voxels, compound, and round (dilated) variants. Joints: fixed, revolute,
prismatic, spherical, rope, spring, a generic joint, and reduced-coordinate multibody joints
with motors. `control` has a kinematic character controller, PID and PD controllers and a
ray-cast vehicle controller. `serde-serialize` snapshots a whole world. Rapier is 73k lines
over parry's 80k.

### Avian

[avian3d](https://crates.io/crates/avian3d) 0.8.0 (2026-10-20), MIT OR Apache-2.0, 3.3k stars.
An ECS-driven engine that is a Bevy plugin: its ordinary dependencies are `bevy` 0.20,
`bevy_heavy`, `bevy_math`, `bevy_curve` and `bevy_shape`; collision detection comes from parry
(`parry-f32` by default), the solver is its own, with XPBD joints. **wasm32:** yes, wherever Bevy
runs. **Deterministic mode:** `enhanced-determinism` routes Bevy's maths through `libm` and is
described as improving determinism across architectures; there is an `f64` feature. **API fit:**
none without Bevy. AGENTS.md rules out "Bevy, Godot, Unity or other engine, in any form", and
Bevy's ECS, maths, curve and shape crates in layer L2 would break the layering that keeps the
core headless and small. It is listed because it is the other large pure-Rust engine, not as a
candidate.

### Box3D and its Rust port

[Box3D](https://github.com/erincatto/box3d) is Erin Catto's 3D physics engine for games: C17,
[MIT](https://github.com/erincatto/box3d/blob/main/LICENSE), repository created 2026-05-10,
6.8k stars. Convex hulls, capsules, spheres, triangle meshes and height fields, several shapes
per body, continuous collision detection, contact events, ray casts, shape casts and overlap
queries, a sensor system, a character mover, a soft-step rigid-body solver, island sleep,
revolute, prismatic, distance, motor, weld and wheel joints with limits, motors, springs and
friction, recording and replay; "extensive multithreading and SIMD" and "cross platform
determinism". [box3d-rust](https://crates.io/crates/box3d-rust) 0.5.0 (2026-10-22), MIT, by
Lars Brubaker: a pure-Rust port with no dependencies at all (100k lines, 22k of them tests),
serial and scalar by design (the task scheduler and the SIMD paths of the C engine are not
ported), with Box3D's own trigonometric approximations ported bit for bit. **wasm32:** the
demonstration site runs the port in the browser. **Deterministic mode:** none needed: the
crate's tests pin golden hashes of the C scalar reference for both precision modes, and the
spike agrees natively and in Node. A `double-precision` feature is the large-world mode: world
positions in f64, rotations and velocities in f32, the split Jolt uses. **Maintenance:** five
months old, one porter, 27 stars, the upstream engine at 0.1, no release beyond this port's
own. **API fit:** a direct mirror of the C API (definition structs, free functions, ids);
`World::step(dt, sub_steps)`; usable, not idiomatic, and the ergonomic layer would be ours.

### parry with a solver of our own

[parry3d](https://crates.io/crates/parry3d) 0.31.1 (Apache-2.0, Dimforge) is the collision
library under Rapier and Avian: shapes, broad-phase structures, narrow phase (GJK, EPA, SAT,
contact manifolds), ray casts, shape casts and point queries, with its own
`enhanced-determinism`. Writing the dynamics on top of it (islands, a sequential-impulse or a
soft-step solver, joints, sleeping, continuous collision detection) is the middle road: the
geometry is done and the solver is the best-documented part (Catto's *Iterative Dynamics with
Temporal Coherence*, the Box2D and Box3D sources under MIT, Guendelman, Bridson and
Fedkiw's *Nonconvex Rigid Bodies with Stacking*, SIGGRAPH 2003), but it is months of work with
the same long tail as writing everything, and it makes us the maintainers of a solver while
keeping parry's
API churn. It is where to go if Rapier has to be replaced and Box3D's port has not survived.

### The other pure-Rust crates

A search of crates.io on 2026-11-28 found no third engine of the same standing:

- `nphysics3d` 0.24.0 (2021) is unmaintained ("being superseded by Rapier"); `bevy_xpbd_3d` is
  deprecated in favour of Avian.
- `symtropy-physics` 0.3.0 (Apache-2.0 OR MIT; N-dimensional rigid bodies with GJK and EPA,
  continuous collision detection, joints; first release April 2026, 2 stars),
  `he3d-physics` 0.4.0 (MIT; `no_std`, sequential impulses; 118 downloads) and `gizmo-physics-rigid`
  0.11.0 (part of one engine) are one author's work of a few months.
- `impetus` 1.4.0 is GPL-3.0 and `alice-physics` 3.1.0 is AGPL-3.0 or commercial: out for an
  MIT engine. The second is worth a look for its idea alone, 128-bit fixed-point rigid bodies
  with bit-exact replay.
- `bullet3-rs` 0.1.0 (Zlib OR MIT OR Apache-2.0) is a two-month-old port of Bullet 3;
  `nexus_rbd3d` 0.7.0 (Dimforge) runs rigid bodies on the GPU, where results depend on the GPU.
- Bindings to C++ engines (`orrin-jolt` 0.2.0 for Jolt Physics, and PhysX or Bullet through
  FFI) are not pure Rust and do not build for `wasm32-unknown-unknown`: out by AGENTS.md.

### Writing our own

The scope the roadmap gives M4, rigid bodies, boxes, spheres, capsules, convex hulls, static
trimeshes, joints and then vehicles, is: shapes and mass properties; a broad phase (sweep and
prune or a BVH, kept up to date incrementally); a narrow phase for every pair of shape families
(SAT with reference-face clipping for boxes, GJK and EPA for convex pairs, face contacts for
triangle meshes and height fields, contact persistence and warm starting); a solver (sequential
impulses with split impulses, or soft steps; friction as a cone; four substeps at 60 Hz);
islands and sleeping; time of impact for fast bodies; joints as rows of constraints with limits
and motors; a ray-cast vehicle; and ray and shape casts for the rest of the engine. That is the
bulk of Box3D (100k lines of Rust, 22k of tests) or of Rapier and parry together (150k lines),
and the hard part is not the first version but the piles that jitter, sink or pop after a
minute of play. The reason to do it anyway would be full control of determinism and of crash
safety; both are cheaper to get by pinning a library and wrapping it.

## The spike

`spikes/physics/` is its own workspace, so the root `Cargo.toml` does not change and no gate
looks at it. One scene, built with sums, products and square roots only (a seeded splitmix64,
value noise with smooth-step interpolation, a tilt from a literal and a square root), so that
the input is the same bits on every target and a difference says something about the solver:

- a bumpy ground: a triangle mesh of 8,192 triangles over 128 m by 128 m in 2 m cells, rising
  and falling by 1.2 m;
- a slab tilted by 30 degrees and a block, both fixed;
- 200 boxes of 0.25 to 0.5 m half extents in ten columns of ten, two layers high, each with a
  random orientation, a push, a spin, friction 0.5 to 0.9 and restitution 0 to 0.3; 2000 for
  the timings, in twenty columns of twenty, five layers high;
- 600 ticks of 1/60 s, the engine's `DT`; four substeps a tick (Rapier's default, and what
  Box3D's own determinism scenes use);
- a checkpoint every 60 ticks from tick 0: FNV-1a over the raw bits of every dynamic body's
  translation and rotation, in creation order (the task's hash), and a second one over the same
  with the velocities and the sleeping flags.

Natively the runner is a binary; for wasm32 the same code is a `cdylib` with three
`wasm-bindgen` exports, bound with `wasm-bindgen --target nodejs` (the CLI 0.2.130 on the build
server) and run in Node 26.13.1, the major CI's `wasm-hash` job uses. Both ran on the build
server: a Xeon E5-2670 (Sandy Bridge: SSE4.2 and AVX, no FMA), 32 threads, shared with other
work. A dump mode writes every body's bits at every checkpoint on both sides, so a difference
is found body by body.

### Is it deterministic across native x86_64 and wasm32?

| Build | Native, run against run | Native against wasm32 in Node | Every body's bits, every checkpoint |
|---|---|---|---|
| `rapier3d`, f32, `enhanced-determinism` | 11 of 11 | 11 of 11 | same |
| `rapier3d-f64`, `enhanced-determinism` | 11 of 11 | 11 of 11 | same |
| `rapier3d`, f32, default features (the control) | 11 of 11 | **1 of 11: differs from tick 60** | tick 60: body 2's x by 9 ulps; 1,378 components differ |
| `box3d-rust`, f32 | 11 of 11 | 11 of 11 | same |
| `box3d-rust`, large-world mode | 11 of 11 | 11 of 11 | same |

The same scene also agrees between the two targets at 8,192 m and at 32,768 m from the origin,
for every deterministic build. The control is the proof that the spike can see a difference:
without the feature, the native build and the wasm build part within the first second, while
two native runs agree with each other. That is the engine's worst case, a game tested headless
on a server and played in a browser. The wasm build without the feature gives the same bits as
the wasm build with it; only the native one moves: there `wide`'s SSE lanes use polynomial
approximations of the trigonometric functions, where the feature routes every lane through
`libm` (the note in Rapier's own parity test).

What this does not cover: other processors (ARM64 phones, AVX2 and FMA desktops), other wasm
engines than V8, threads (neither build has any), and other scenes (joints, vehicles, soft
contacts between curved shapes). Rapier's CI runs its golden hash on its own targets; an ARM64
runner and more scenarios of ours close the rest, step 1 of the plan.

### How fast, and how well it settles

Milliseconds a tick, one thread, release build, the least of three interleaved rounds on the
shared build server (every variant in every round, so the load is the same for all): natively
the process's CPU time, in Node the wall time of the call, the scene's build and V8's
compiling included. The ratios mean more than the absolutes. "Falling" is the first 120 ticks
of the 2000 boxes, while all of them fall and collide; "600 ticks" is the mean of the whole
run; "asleep" is how many of the 2000 sleep within it.

| Build | 200 boxes: native, Node | 2000 falling: native, Node | 2000 over 600 ticks: native, Node | Asleep of 2000 |
|---|---|---|---|---|
| `rapier3d` f32, `enhanced-determinism` | 0.48, 1.18 | 12.7, 20.0 | 12.5, 21.5 | 199 |
| `rapier3d-f64`, `enhanced-determinism` | 0.60, 1.12 | 15.1, 25.3 | 18.7, 28.8 | 183 |
| `rapier3d` f32, default features | 0.52, 1.08 | 12.5, 21.4 | 13.3, 24.6 | 195 |
| `box3d-rust` f32 | 0.77, 1.16 | 26.1, 34.3 | 11.8, 17.9 | 2,000 |
| `box3d-rust` large-world mode | 0.72, 1.47 | 25.9, 33.2 | 11.0, 16.0 | 2,000 |

`enhanced-determinism` costs nothing that three rounds can see, natively or in Node, as
Rapier's changelog says; f64 costs a quarter more on hundreds of bodies and a fifth to a half
more on piles, in both builds. The libraries differ in how they settle: Box3D puts all 2000
boxes to sleep within ten seconds, so its later ticks are cheap; Rapier, with its default
parameters, leaves about nine in ten of them awake and creeping (a top speed of 7 cm/s, 9,410
contact pairs, the deepest penetration 17 mm, the mean 0.6 mm), so its cost stays at its
falling cost. Nothing was tuned: the sleep thresholds and the number of solver iterations are
the libraries' own.

### Far from the origin

AGENTS.md rule 8 wants worlds tens of kilometres wide. The same 200 boxes at the origin and
moved along +X and +Z:

| Build | At the origin | 8,192 m from the origin | 32,768 m from the origin |
|---|---|---|---|
| `rapier3d` f32 | 175 asleep, top speed 0.073 m/s, deepest penetration 8.0 mm | 170, 0.092 m/s, 8.4 mm | 98, 0.119 m/s, 49 mm |
| `rapier3d-f64` | 184, 0.099 m/s, 8.0 mm | 164, 0.099 m/s, 7.8 mm | 177, 0.048 m/s, 8.0 mm |
| `box3d-rust` f32 | 200 asleep by tick 360, at rest | 200, at rest | 198, 0.026 m/s |
| `box3d-rust` large-world mode | 147, 0.00005 m/s | 200, at rest | 196, 0.028 m/s |

In f32 a position at 8 km is exact to a millimetre and at 32 km to four, and the pile shows it:
at 32 km half of it never comes to rest and the deepest penetration is six times deeper. At
8 km, the edge of a 16 km square, the damage is small. f64 does not degrade, and Box3D's f32
did not in this scene. Two ways follow from that: f64 everywhere (`rapier3d-f64`, at the cost
in the table), or f32 and a rule that keeps the played part of a world near the origin (cells
streamed around the player, the physics origin moved with them: a command, so a replay makes
the same moves). The second does not exist yet.

## How it plugs into the simulation

### Who owns the poses

While a simulation runs, the physics state lives in the library's own sets inside `Sim`
(`gamecraft_sim::Physics`, built by the adapter): poses, velocities, sleeping flags, and the
library's caches. It is not document data. It is derived and mutable, rebuilt from the document
at `sim.start` and thrown away at `sim.stop`, as a character's `Body` is; a replay rebuilds it
from the document, the journal's inputs and commands and the ticks (rule 2), so nothing of it is
ever saved. Bodies are created in id order of their entities, and inserted and removed in the
order the commands came, so the library sees the same sequence on every target.

Every tick, after the step, the adapter copies each body's pose into the running world's entity:
its `position` and its orientation. Everything that reads entities, `entity.get`, `sim.state`,
the renderer, the spatial index, rays and queries, then sees bodies where they are without
knowing the library (rule 4). No command edits those copies directly: a body is moved by the
physics commands (an impulse, a velocity, a teleport). **As built (2026-11-29):** a body's
frame is its entity's (the position is the base and the collider sits at `at` above it), so
the pose is copied as it is; a pose is written only when it differs from the one written
before, so a body that never moves keeps the document's own numbers; the pitch and the roll
are read back with solver noise below `ANGLE_NOISE_DEG` (1e-4 degrees: a micron over a
metre) as 0, so a box resting on a face is written without a tilt of a millionth of a
degree. A World command that touches a body's
entity starts the body again at rest where the new world puts it; the other bodies go on
flying (after a whole take-over, those whose entity and model bounds are the very ones they
were built from).

`sim.stop` with `keep` writes the poses into the document, and the velocities with them only if
the owner wants a kept world to go on moving (the list at the end); with characters the kept
world starts at rest, and that is the recommendation. **As built:** the kept world's bodies
start at rest, as was decided.

With `rapier3d` the library's scalar is f32 and the document keeps f64 (rule 8). The document
hands a position to the library rounded to an f32 (a body starts where the document says, within
6 cm at a thousand kilometres and 0.06 mm at a kilometre) and the library hands f32 back, which
f64 holds exactly: a kept document reloads to the same f32 and replays to the same hash. What
it costs is elsewhere: the kept document's positions change their text (3.14159265 becomes
3.1415927), and the precision falls with the distance to the origin (*Far from the origin*).
`rapier3d-f64` has neither: one scalar from the document to the body and back.

### What a moving body costs a frame (2026-12-22)

The renderer builds the scene from the document and brings it level with the world as shown at
every sync. A body moves at every tick the simulation moves it, so what it draws must follow it
without a build, or every frame builds the scene. It does when the entity draws nothing in its
own place but a shape with a unit mesh (a box, a sphere or a cylinder): the instance of the
shape follows the body between syncs, and what hangs on the body (a child, a part on a joint)
follows it the same way, as a character's body follows the character. Such a shape takes no
part in a cell's far level: its own item draws at every distance. A body with a model is built
where it stood, and builds the scene again when it moves (`docs/decisions.md`, 2026-12-22,
open).

A body that sleeps costs a frame nothing: its pose is not written, so no list is given again
and the shadow maps are kept (*Bodies that rest*, below).

### Bodies that rest (2026-12-22)

A body at rest costs a tick and a frame nothing. Measured first, on Spoilbank left alone for
600 ticks (four machines: eleven bodies on seven actuated joints and sixteen wheels): every
body's pose changed in every tick and none ever slept. Three of the machines stood and shook
(the heavy dumper's base went 0.3 mm in five seconds along a path of 1.4 mm, the dozer's
1.3 mm along 12.7 mm), and the excavator crept, 45 mm in five seconds, all of it one way. Two
things kept them awake, and neither was the ground or a tool:

- **the wheels.** A vehicle was woken at every tick it had a wheel on the ground, because
  asleep it is not stepped;
- **the actuators that hold.** An actuator holding its place tells its motor what it holds
  with whenever that moves by more than a band, and every telling woke its two bodies and
  every body jointed to them: 837 tellings in 300 ticks, 2.8 a tick.

What is built:

- **A vehicle rests** in a tick in which it is asked nothing new (the same input as the tick
  before, no throttle, no brake pedal, no gear), every wheel that stands on anything stands
  on something that does not move, on firm ground (a wheel may hang in the air, as one of a
  machine across a hollow does), nothing of it leaks, its engine holds its speed (it changes
  by less than `ENGINE_REST_RAD_S_A_TICK`, so one that spins down to its idle is awaited), the
  ground is as wet as the tick before, and its
  body is slower than `VEHICLE_REST_SPEED_MPS` (2 cm/s) and `VEHICLE_REST_TURN_RAD_S`. After
  `VEHICLE_REST_TICKS` (30, half a second) of that in a row it is no longer kept awake; one
  that anything woke, pushed or loaded rests anew.
  A handbrake held is no reason to stay awake; a brake pedal is. Nor is the parking brake,
  while it holds the vehicle where it stands (`docs/design/vehicle-dynamics.md`, *The parking
  brake*): one past its locked tyres' grip slides, however slowly it sets off, and never sleeps.
  A vehicle at rest is put back each tick, which the library takes for a change and
  begins its wait anew; so the engine counts a parked one's wait itself, as long as the
  library's.
- **An actuator that holds wakes nothing.** One that goes somewhere (an axis given, or a
  target further off than `ACTUATOR_ARRIVED_DEG`, half a degree, or `ACTUATOR_ARRIVED_M`)
  wakes its chain when its motor is told; one that holds its place is told without waking.
- **The library decides the rest**, as for any body: a vehicle and everything jointed to it
  are one island, which sleeps once each body has been under the library's own thresholds
  (5 cm/s at its farthest point, half a second) and wakes as one. Nothing was tuned there.
- **Asleep, nothing is stepped.** The vehicle's wheels are not cast and its wheel model does
  not run; its actuators are not looked at, their joints not touched and nothing of what they
  keep is counted on; what the wheels gave in the last tick awake stays on the body as a
  force, so whatever wakes it within a step finds it held up and not falling a tick's worth.
  What the simulation keeps of a sleeping machine is the same to the bit, tick after tick:
  poses, velocities (none), the wheels' springs and slip, the actuators' targets and loads.
- **What wakes it**: another input than the one it fell asleep with, or one that asks; an
  actuator's axis or another target (told at once, however near); a push, an impulse, a load
  that changes its weight, a hit on one of its zones; anything that touches it (the
  library's own waking, across the island); a change to its entity (its body is made again);
  a collider one of its wheels stood on that goes; the terrain made again with another height
  within `VEHICLE_WAKE_REACH_M` (half a metre) of where a wheel stands, as a dig or a sculpt
  under it does and one elsewhere does not; the document's surfaces, soils or materials;
  the ground wetting or drying; water running where it stands. A vehicle stands on its
  wheels' casts, not on contacts, so the ground is the simulation's to tell it of
  (`Physics::wake_vehicles_where`).
- **A slide is not a rest.** A vehicle that rolls off down a slope is over the rest speed in a
  tick or two and never sleeps; one that its handbrake holds on the slope sleeps there, and
  rolls off when the brake is let go. Below the rest speed for half a second a vehicle is
  taken to stand: one that gains less than 4 cm/s in a second from a standstill (a slope a
  quarter of a degree over what its rolling resistance holds) stops there, as under a little
  static friction.
- **Not on soft ground, and not in the rain.** A vehicle whose wheel stands in soft ground or
  keeps a rut stays awake, as before: the rut under it is kept by the wheel that presses it at
  every tick. So does one on a ground that wets or dries.
- **Counted** (rule 18): `TickWork::poses_written` (the poses the tick wrote into entities)
  and `TickWork::actuator_commands` (the motors it told), in `sim.state`'s `work` when not 0,
  beside the bodies awake and asleep and the wheel casts. Idle Spoilbank: 11 poses, 16 casts
  and 2.8 tellings a tick before; all of them 0 from tick 240 on (the machines settle for two
  seconds, rest for half a second, and the library takes its half second).
- **The hash.** The bodies' sleeping flags and velocities are in it, as ever, so a world with
  a vehicle that comes to rest hashes otherwise from the tick it sleeps; a world whose
  vehicles keep moving hashes as before. How long a vehicle has rested is not hashed, as the
  library's own count of a body's stillness is not.

### The edge of the world (2026-12-27)

The terrain ends at its last cell. A character that goes beyond it falls to `FALL_FLOOR_M`
(1,000 m under the sea) and lands there as on any ground (`design/death.md`, *The edge of the
world*: a corpse too stays inside the square). A loose thing, a vehicle, a trunk or a piece had
no end at all: it fell, a step every tick, its position without bound, and nobody was told.
Measured before the rule (`gamecraft-sim`, `tests/it/edge_things.rs`): a crate pushed over
the edge was at −15,777 m after a minute and at −231,752 m after ten minutes, one body awake,
46 µs a tick; a dumper driven over it with a driver and a passenger at −194,686 m after ten
minutes, two bodies awake, 217 µs a tick, its people still in their seats, never down.

- **What passes the floor stops there.** In the tick a body's middle passes the floor it is
  put with its lowest point on the floor, taken out of the physics and of the solids, and
  its entity lies there at rest and keeps its `body`: a body the world may move again. It
  costs nothing more (no body awake, no pose written), and `came_to_floor` says it once, with
  the entity and its place. The list of the bodies at the floor is in the state hash,
  under a mark of its own and only while any is, so a world where nothing fell off hashes as
  before. There is no clock in it: a save, an undo and a late joiner's replay end on the
  same tick and hash (`gamecraft-engine`, `tests/it/edge_floor_state.rs`).
- **The floor is where there is no ground.** A terrain may lie anywhere down to 1,000,000 m:
  on a flat terrain at −1,200 m a crate lies there, a body as any other, and is not said to
  come to the floor. The floor is a function of the ground as it is now, nothing of it
  remembered (so a tool that digs and a ground command that digs give the same answer, and no
  hot path reads the whole field):
  1. it is asked only for a middle at or under `FALL_FLOOR_M`; nothing is read otherwise;
  2. the ground is the terrain's height at the point nearest to the middle in x and z, clamped
     into the terrain's square: one sample; without a terrain it is `FALL_FLOOR_M`;
  3. that ground above `FALL_FLOOR_M`: the floor is `FALL_FLOOR_M`, as in every ordinary world
     and as for a character (a terrain at 0 with a pit of 5 m stops its crate at −1,000 m).
     Else it is the ground less `FLOOR_UNDER_TERRAIN_M` (1,000 m): a crate pushed over the
     edge of a terrain at −1,200 m stops at −2,200 m, and one that sank under a terrain it is
     above in x and z (it fell for ever before) stops there too.
- **A command that puts the thing back makes it move again as before**: `entity.set` of its
  place, `body.teleport`, a game master's hand. The body is built again where the world puts
  it, with the ground and the fixed colliders a world keeps while it has a dynamic body, which
  went when the last one stopped at the floor. A whole take-over (another terrain, other
  measured assets) that puts the entity elsewhere builds it again too; one that kept the
  entity leaves it at the floor, and says no more (since 2026-12-28) that its vehicle or its
  joint was not made: a thing at the floor is out of the physics on purpose, and both are
  made at the take-over after a command moves it. A thing that is removed, or whose `body` is
  taken off, leaves the list (and the hash) at the next take-over.
- **A world without a terrain has no ground** (2026-12-28). A take-over (`Sim::replace_world`,
  `replace_world_whole`) to a world without a terrain takes the ground away with it: the height
  fields, the ruts pressed into it and the soil its wheels packed; the water that lay on it is
  read again all over and spilled. What stood on it falls from the next tick, each as it does
  off the edge of the world (a character leaves the ground in that tick and moves from the one
  after; a corpse rests where its own rule says), and a terrain after none is ground again, as
  a start builds it. Until then the take-over kept the ground it had, and the simulation walked
  on a ground the document did not have (`edge_things.rs`).
- **Said once in a play.** A save made after the stop loads on the same hashes and says the
  floor no more in the ticks after the load (the load replays the journal from tick 0, and that
  replay says it once, as the play it repeats did). A kept world started again (`sim.stop
  {keep: true}`, `sim.start`) has the thing as a body of the document at its place above the
  floor, out of the list: it falls its box's height and is said once more. A new play says it
  once more; the same play never.
- **The people in a vehicle** meet what a character at that floor meets: when the vehicle
  stops they stand where their seats left them, above the floor, and fall the rest; they land
  on it with the speed of the fall (1,000 m: 134 m/s), the landing is a `fall` of the whole of
  their health, and they go down. Their body is then the collapse's, and it lies on the floor
  where they landed. Until 2026-12-28 they landed at y = 0, on the ground a kilometre over the
  floor, and their bodies lay at the rim: the step and the swing both read the terrain as a
  ground however far over the feet it was.
- **What is put under the ground comes up; what falls past the ground falls on**
  (2026-12-28, `docs/decisions.md`). A character in the air under the terrain is *beneath*
  the ground (`motion.rs`, `Surroundings::beneath`) only when its feet are near the floor of
  the world (5 m) or it falls faster than 10 m/s, asked once, at the start of the tick, for
  where the body was (clamped into the square). What is put under the ground at rest reads
  the surface (`Surroundings::surface`), the terrain however high, and comes up on the
  ground, as it ever did; so does a character that stands on the ground and rises with it
  (the 5 m count for one in the air only), a body thrown fast into a steep bank, a jumper at
  a bank, a swimmer's bank ahead. What is beneath reads the ground within reach
  of it only (`Surroundings::ground`: the terrain, like the solids, at most `STEP_HEIGHT_M`
  over its feet, else the floor of the world under the point), lands on the floor where it
  fell, and is in no water over the terrain. The fall's swing reads the one or the other as
  the body does (`collapse.rs`, `Room::read_for`). A terrain below `FALL_FLOOR_M` is ground
  as any other: a body under its floor comes up to it, 1,000 m under its ground. The fall's
  world lays that floor under a body at it, and the walls below the ground (`fall_world.rs`,
  `lay_the_floor`), so its body lies on the floor, inside the square. The floor is laid once,
  at the first body's floor: a second body elsewhere under a terrain at or below
  `FALL_FLOOR_M` finds that one (a known limit).
- **No wall for them.** A car may drive off the world: that is the level's business. The
  walls the fall's world lays are for the bodies of characters only (`design/death.md`).
- **Not here**: a level's own kill plane as data, which takes a thing away or moves it
  somewhere. A trigger on `came_to_floor` can do both today.

### Units, axes and orientation

Metres, seconds, Y up, the ground plane x and z, as in both libraries (Box3D's default gravity
is 10, so the adapter sets 9.81). Degrees at the command surface, a quaternion inside. An
entity's orientation is `rotation_y_deg` (the yaw), `pitch_deg` and `roll_deg` (step 2,
2026-11-28; `decisions.md`): 0 and omitted when 0, applied as yaw about +Y, then pitch about
the entity's +X, then roll about its +Z, so every world of before keeps its meaning and a
document stays readable and diffable (three numbers of a few digits against four of seventeen).
The conversion goes through `gamecraft_math::Portable` (`libm`), the same transcendental
functions the library uses under `enhanced-determinism`, so a document gives the same quaternion
on every target; it is glTF's `[x, y, z, w]`, what VisionCraft takes. Step 4 reads the library's
quaternion back into the three angles with `Orientation::of_quaternion` (yaw in 0 to 360, pitch
in -90 to 90, roll in -180 to 180): a body that tumbles past a pitch of 90 degrees is written
with the equivalent triple, which is the same rotation. (Done so, 2026-11-29.) A character has no pitch and no roll
(refused by validation): it stands upright, and its state hash per tick stays what it was.

### The fixed step and the order of a tick

One step of the library per tick, `dt = DT`, with four substeps; a frame rate never reaches it.
After behaviours decide, characters move in entity id order against the current body poses.
Blocked movement can queue a push. The simulation applies the pushes in character id order,
places the kinematic capsules at the characters' new positions, and records the bodies
supporting their feet. After physics steps, it writes back the body poses, refreshes the moving
solids, carries riders by their supports' translation and resolves new overlaps before launchers
and projectiles advance. Replay uses the same order. A world without dynamic bodies skips the
physics step and keeps no kinematic capsules.

### The hash

`Sim::state_hash` gains, for every dynamic body in id order, its position, its orientation, its
linear and angular velocity and its sleeping flag, written only when the world has a dynamic
body, so a world without physics hashes as before (the rule that carried every milestone so
far). Impulses and forces are consumed within their tick and are not state; a joint's limits and
motor targets are document data. The library's caches (its broad phase, solver graph, warm-start
impulses) are not hashed: given the same history they give the same results, and GameCraft never
restores a library snapshot mid-run; it replays from tick 0. A copy of the simulation (what a
trigger's transaction keeps to undo its commands, [`Sim::clone`]) copies the physics world
field by field, caches and all, and steps as its original, to the bit. **As built
(2026-11-29):** the
bodies are written under their own mark after the characters, from the library's own state
(`Physics::write_state`: the pose of the entity's frame, both velocities, the sleeping flag),
and a body in the static text is at the origin and unturned, as a character is. The take-over
of a change reaches the library with the same operations, in the same order, as the whole
take-over of the same change, so both give the same state to the bit after any number of
ticks (the test of `take_over` with bodies).

### Colliders from shapes and models

- A `shape` component (box, cylinder, sphere) is a cuboid, a cylinder or a ball; a convex
  prism is the hull of its extrusion (below). With `solid` and no `body` component it is a
  fixed collider.
- **A prism that stands still (2026-12-06)** is a fixed triangle mesh, the triangles of its
  surface: walls, roof and floor, met as a box's faces are. **One on the terrain
  (`base: "terrain"`, 2026-12-08)** has its walls taken down to the ground under their
  corners and is that mesh still: the corners come from the one function every reader asks,
  `Shape::bottoms_on` (the entity's rings turned and placed, the ground under each corner
  less the entity's base; a corner off the terrain stands on the base, a corner under ground
  above the roof is buried to the roof), so the collider, a ray (`ray::cut_prism_on`), a
  walking character's solid (from its lowest corner up), the navigation raster and the
  picture are the same walls. A wall's bottom is straight between the ground under its two
  ends, so a dip within the length of a wall (the detail of a cell) is not followed: put
  corners where the ground turns. When the ground is another field under a running world
  (another terrain, or a road that starts or stops levelling it) the collider and the solid
  are made again, every fixed collider in id order (`Sim::sync_footing`,
  `Solids::set_ground`), after a whole take-over as after one kept to what the change
  touched (a whole one keeps the collider of an entity it finds unchanged): both step to the
  same hash. The still is `prism-slope.png`, of `prism_slope` in
  `gamecraft-render`: a block on its base floats over the slope at its low wall, one on the
  terrain meets it.
- **A prism with a `body` (2026-12-08)** is the convex hull of its extrusion: the scaled
  outline at the base and at the height (`Shape::extrusion`), the same quickhull a model's
  mesh gets, as the library's `ConvexPolyhedron` in the entity's own frame with the mass of
  the hull's volume. It rests, slides, is pushed, tumbles about an edge and comes to lie on a
  face. The document refuses the outline the hull would misdescribe, before the simulation
  sees it: a concave outline (naming its inner corner), holes (the hull would fill the
  courtyard), more than 128 outline points (the hull has twice the corners; the library caps
  them at 256), and `base: "terrain"` (a rigid prism has a flat bottom). A decomposition of a
  concave outline into convex parts stays open. A tilted prism is what a ray cuts as that
  hull (`ray::cut_convex`) and what a character is pushed out of as out of a tipped box (the
  facets of the placed hull, `solid.rs`); the navigation raster takes the upright prism
  around the turned hull's corners, as it does a model's hull. The spatial index takes the
  box around the corners of both caps, turned, and builds no hull for a moving body's cell.
- The terrain is one height-field collider per cell of the project (the sample grid of the
  chunk), from the same `HeightField` the renderer and the characters read, so the ground a
  box lands on is the ground in the picture and under the character's feet. If the library's
  diagonal in a cell differs from the engine's two triangles, a triangle mesh of exactly those
  triangles replaces it: decided in step 3 of the plan, with a test that compares heights.
  **Decided (2026-11-29): the library's own height field, every cell cut along the engine's
  diagonal.** The library cuts a cell along the other diagonal by default; a status bit per
  cell (`ZIGZAG_SUBDIVISION`) makes it cut each one from sample (col, row) to sample (col + 1,
  row + 1), the engine's two triangles exactly, so no triangle mesh is needed: the library's
  ground under a ray equals `query.ground_height` at the middle of every cell of the example
  world and in each of its two triangles, within 1e-6 m (the placement of a sample rounds).
  The collider takes the library's `FIX_INTERNAL_EDGES`, so a box sliding over the cells does
  not catch on their edges, and the friction of the physics spike's ground, 0.5. One collider
  covers the whole height field of the `Sim` (the engine has one field per world today); the
  collider per cell of a project comes when cells stream.
- **When the fixed colliders exist (2026-11-29):** only while the world has a dynamic body.
  A world without one keeps none, so the tick of every world before this step costs what it
  did, and a large terrain (a field of 2049 samples on a side is 36 MB as the library's
  collider) is built only for a world that drops something on it. They are made the moment the
  first body exists and taken out when the last is gone; afterwards a change renews those of
  the entities it touched, and a new ground makes the terrain again. A body that is taken
  out in a tick is, from that tick on, what its entity is without the component: a solid
  shape or model is a fixed collider where the entity was left, made at once. (Review fix,
  2026-11-29: before, only a whole take-over made it, so the listed and the whole take-over
  of the next change left different fixed colliders, and the state hashes split.)
- A `model` component with the `box` collider is its asset's bounding box; with `mesh` it is one
  box per `*_collider` node or per mesh part, as today; with `convex` (2026-12-07) one convex
  polyhedron per collision mesh, the hull the engine builds from the mesh's vertices
  (`gamecraft-world`'s `hull.rs`, handed over as derived data by `World::set_model_hulls`), so
  a body, a ray, a projectile and a swept shape meet its faces and not the box around them. The
  library meets each hull as its `ConvexPolyhedron`: GJK and EPA against every other convex
  shape (a character's capsule, a ball, a cuboid, another hull). A dynamic model whose collider
  is `convex` and has exactly one hull is a body of that hull, in its own frame, with the mass
  of the hull's volume: a triangle mesh has no volume to give a mass. A model whose collider is
  `auto` takes the collider its file declares (`asset.extras.gamecraft.collider`,
  `World::set_model_defaults`), else its box. A mesh with no hull (flat, a line) leaves the
  model its bounding box, and `sim.state`'s `problems` say which entity and mesh.
- What a hull costs is the count of its triangles (AGENTS.md rule 18). A ray meets one plane
  per triangle, after its direction is normalised once: 6 for the box the model had, 8 for a
  wedge, 76 for a ball of 40 corners, about 45 ns a plane (measured 2026-12-07: 290 ns a box,
  325 ns a wedge, 3.6 µs the ball). A character's circle is pushed out of the outline of the
  hull's corners on the ground plane, and what it stands on is found over the triangles above
  it. The library's GJK and EPA scan the corners for a support point, which is why a hull is
  capped at 256 corners and a dense mesh is decimated before it is hulled; thirty balls
  falling onto a slab cost the same a tick as a box (0.06 ms). The oracle across targets is
  `convex-hulls` of `gamecraft-wasmcheck`: two walkers stopped a radius from a face of a
  wedge, a ball rolled off a ramp, three rays, hashed every second for ten seconds, its
  native checkpoints pinned.
- A `model` component with the `trimesh` collider (2026-12-08) is the triangles of each of its
  asset's collision meshes (the meshes of the finest level, or of the `*_collider` nodes when
  the file has them), placed where the entity places them: the host reads them from the file
  (`gamecraft-project`) and hands them over as derived data (`World::set_model_meshes`, with
  what each mesh is made of), as it hands over the boxes and the hulls. It is a collider for
  models that never move: the document refuses `body` together with `trimesh`, naming
  `model.collider` and the `convex` collider to take instead, and the simulation keeps the
  same fence (`decisions.md`, 2026-12-08). The library meets it as one fixed `TriMesh` collider
  per mesh, met from both sides, with the edges its triangles share mended (the library's
  `FIX_INTERNAL_EDGES_TWO_SIDED`; a prism's surface has none of that): the contact at such an
  edge takes both faces into account, as the terrain's does. A rigid body and a swept shape
  meet the triangles there.
  The rest is the engine's own maths on the triangles, as for a prism. A ray, a line of sight
  and a sound's way are cut by every triangle (Möller–Trumbore) from either side; the entry's
  normal faces the ray, and the exit is the next crossing past it, its normal on along the ray
  (as the outward normal of the face a box is left through), or a tenth of a metre on
  (`MESH_SURFACE_M`) where the mesh gives a surface no far side. A character's circle is pushed off the shadow a wall throws on the ground plane, from
  the wall's foot up to its top; a floor, a ramp or a deck is the ground under the point it
  covers, however it slopes; a surface between a step above the feet and the head pushes the
  circle out, as a low roof does, and one over the head as it stands stops a rise. The mesh has
  no inside: nothing is carried out of a courtyard, off the far side of a wall drawn once or
  from under a bridge, and an L-shaped wall leaves its inner corner free where its box filled
  it. The triangles of the assets a world collides as are in the state hash, only when there
  are any, so a world without a `trimesh` model hashes as it did. Caps, with a sentence that
  names the entity and the mesh: 65 536 triangles a mesh, 262 144 an asset; a mesh with no
  triangles, a vertex that is not finite or a triangle naming a vertex that does not exist is
  refused before anything is inserted, and a triangle without area is skipped. A model with
  the collider whose meshes were not handed over collides as its bounding box, and
  `sim.state`'s `problems` say which entity and why. Not yet: a character does not vault over
  a mesh wall.
- What a mesh costs is the count of its triangles (AGENTS.md rule 18). A ray meets every
  triangle of a mesh until the nearest crossing is known (Möller–Trumbore: 65 536 for the most
  a mesh may hold, once per ray, never per tick of a body). A character is looked at through
  a grid of at most 64 by 64 cells over the box around the mesh, cells of a quarter of a metre
  at the least, so a walk stops where a wall is whether it is drawn with two triangles or
  sixty-five thousand (`the_cost_of_a_mesh_next_to_a_box` of `gamecraft-sim`). The oracle
  across targets is `trimesh-walls` of `gamecraft-wasmcheck`: three walkers (one resting in the
  inner corner of an L, one through an arch's opening), a ball driven at the wall of a second
  L and held a radius from it, two rounds and four rays, hashed every second for ten seconds,
  its native checkpoints pinned.
- **A `model` component with the `decomposed` collider (2026-12-09)** is every collision mesh
  of its asset split into convex parts: a body of it is one rigid body with one collider per
  part, so a crate with an open top keeps its hollow where the hull had a lid (*Convex
  decomposition*, below).
- **The colliders of a model's attachments are the model's (2026-12-06).** An attachment may
  declare a box and a mass (`design/attachments.md`, *A mount's collider and mass*). A fixed
  model is one fixed cuboid per box, its own first and then one per attachment that declares
  one, each where its socket puts it, whatever the model's own collider is: beside the hulls
  of a `convex` model the mounted boxes are colliders of the same fixed body, after the hulls
  (a mount's collider is a box; a hull is never made for it), and a mount's box is added to
  the box of a `mesh` or `auto` model's parts. A dynamic model is one rigid body with one collider per
  box, its own shape's (a cuboid's, a ball's, a cylinder's or the hull's of a `convex` model
  with one hull) first: the library sums the mass properties of a body's colliders, so the body's mass and
  centre of mass are the root's with every mount's `mass_kg` where its box lies, with no
  second bookkeeping of our own; `Physics::mass_properties` hands them to `sim.state`. A mount
  without a mass gives its collider none (it collides, it weighs nothing). The body is rebuilt
  when a command changes the model's attachments while the world runs, as when its `shape`
  changes. A ray or a sweep of the physics that meets a mounted collider says which: the
  collider's handle is numbered per body (`Strike::mounted`, 0 for the first mount of the
  model in the order the file lists them) and `Sim::attachment_path` names its path; a body
  holds at most 64 (`MAX_MOUNTED`), more than a document allows an entity.
- Water, plants and lights are no colliders, as they are no solids today.
- Every count is capped by validation (a world of a million bodies is an error that names the
  limit, not an afternoon of stepping). **As built:** a solid beyond the library world's cap
  (`MAX_BODIES`, 65 536 colliders and bodies together, the terrain with them) is left out with
  one sentence in `problems` that names the limit and the first entity refused; the dynamic
  bodies come first. **The rule for what was left out (review fix, 2026-11-29):** a solid
  without a collider waits and is tried again at every take-over, as what the change touched
  or whole, in id order, so room freed anywhere (a body lost in a tick, a change that removes
  bodies or solids) goes to the first of them in both paths alike. One refused again as it was
  is not said twice; one refused for the first time is said once. Before, only a whole
  take-over tried again. A change with no room to give does not walk the waiting list (a
  world over the cap has thousands waiting): it costs what it touched
  (`Sim::takeover_colliders` counts it, as `Sim::takeover_reads` does the rest); with room
  the list is walked once, until the room is gone.

### The centre of mass (2026-12-09)

The library derives a body's centre of mass from its colliders: the middle of a homogeneous
shape, moved by what the model's attachments weigh. A body that is not homogeneous says so
with one field of its component, `centre_of_mass_offset_m: [x, y, z]`: metres along the body's
own axes (x right, y up, z back, as the entity's), **added** to the centre the library
derives. A vehicle is its body, so this is how a pack tunes a vehicle's pitch under braking
and its roll in a bend: `[0, -0.3, 0]` lowers the centre by 0.3 m.

- **An offset, not an absolute centre** (`docs/decisions.md`, 2026-12-09). The derived centre
  moves when an attachment with a mass is put on or taken off; an offset keeps its meaning
  then ("the engine sits low"), and `[0, 0, 0]` is the body every world had before the field
  existed. An absolute centre would have to be given again after every change of what the
  body carries, and would need a second word for "the derived one".
- **Through the library's mass properties.** `Physics::shift_centre_of_mass` gives every
  collider of the body that weighs its own mass properties again: the mass and the inertia
  it had, its centre moved by the offset as the collider's frame sees it. The library sums
  the colliders as it always does, so the body has the same mass, the same inertia about its
  centre and that centre `offset` further, and it stays so whenever the library sums again.
  Nothing of ours keeps a second centre: `sim.state`'s `centre_of_mass`, the wheel model
  (which counts its mounts from the centre of mass) and an impulse without a point all
  read the library's. The inertia about the centre does not change: the body
  is the same body weighing somewhere else, as the tools of other engines have it, and a
  pack that wants another inertia gives the body another shape or mass.
- **Zero is no offset.** A body whose offset is `[0, 0, 0]` or left out is not touched at
  all, so every state hash of a world without the field is what it was, and the field is
  written to the document only when it is not zero.
- **Limits.** Each number is finite and at most 100 m either way
  (`BODY_CENTRE_OFFSET_MAX_M`); the document refuses anything else, naming
  `body.centre_of_mass_offset_m[i]`. The simulation knows the colliders, so it checks what the
  document cannot: the centre asked for may lie at most 1 m
  (`BODY_CENTRE_BEYOND_BOUNDS_MAX_M`) outside the box around the body's colliders, along each
  of the body's axes, which leaves room for a keel or a ballast under a floor. Beyond it the
  body is left out, as one that could not be built, and `problems` say why once: the field,
  the axis, where the colliders reach and the nearest offset the body can have. A centre far
  outside what collides turns every contact into a lever.
- **While the world runs** the field is changed with `body.add` (or `entity.set_component`),
  as every field of the component: the take-over makes the body again with what the component
  says now, at rest where it is, and a vehicle on it keeps how far its wheels are compressed.
- **Oracles** (`crates/gamecraft-sim/tests/it/centre_of_mass.rs`): the body reports the centre
  its offset asks for with the mass it had, turned with the body and added to the centre of
  all it carries; a plank on a support 0.2 m wide stays with its centre 0.05 m from its
  middle and tips to the side of its centre at 0.3 m; a car of 1200 kg braking with 6000 N
  from 10 m/s dives less in proportion to how far its centre is lowered: while it still has
  half its speed its nose is 1.19, 0.98, 0.77 and 0.49 degrees down with the centre 0.868,
  0.718, 0.568 and 0.368 m above the ground, 0.95 to 0.97 of the `a h / (30 L^2)` radians
  the springs give (`L` the wheelbase, 30 their stiffness per kilogram, `h` the height), the
  springs' moment answering the tyres' at the ground to within 0.3 %, and the peak, in the
  last ticks of the stop as the wheels near rest, 1.15 to 1.16 of it (2026-12-09, measured
  from a level the car rolls at: `design/vehicle-dynamics.md`, *Step 1*, *As built*); two
  runs agree on every hash. The `centre-of-mass` scenario of
  `gamecraft-wasmcheck` plays planks and a tumbling cube natively and as wasm.

### Convex decomposition (2026-12-09)

A `model` component with the `decomposed` collider is every collision mesh of its asset (read
as the `trimesh` collider reads it) split into convex parts, for a model that moves: a body
of it is one rigid body with one collider per part (`Shape::Decomposed`), each a
`ConvexPolyhedron` as a hull is, so a crate with an open top keeps its hollow where the hull
of its mesh had a lid. A fixed model meets as the parts too.

**The parts are derived data the simulation makes itself** (AGENTS.md rule 2), through the
physics adapter (`gamecraft_sim::physics::decompose`, the only file that names the library),
from the triangles the host hands over for `trimesh`: once for an asset and a group of
settings, when a model of the asset first takes the collider. They are handed to the world
(`World::set_model_decompositions`), kept while the triangles are the same, made again when
they change, and a host may hand them over ready-made. A document names only the settings
and refuses one outside its range, naming the field: `resolution` (voxels along the longest
side of a mesh, 8 to 64, 32 left out) and `max_parts` (1 to 32, 8 left out).

**The split** is the library's V-HACD (its port of Mamou's *Volumetric Hierarchical
Approximate Convex Decomposition*, in the pinned `parry3d-f64`: no dependency added). The
triangles are voxelised on the grid and the inside is flooded from them (a hollow that opens
upwards stays air); the volume is cut by axis-aligned planes, weighed as Mamou weighs them,
until a part is nearly convex (a concavity of a hundredth of the whole) or the tree has 128
leaves, whatever cap was asked for, so a crate comes apart into its floor and its walls
before anything is merged. Each part is then the engine's own quickhull of the corners of its
surface voxels, and over the cap the smallest part is merged into the neighbour it fits best
(the hull that adds the least volume), so two halves of a wall go back together before a part
grows into a hollow. A cut falls between voxels and a merge joins what differs by a voxel, so
the hulls come with steps and slopes of a voxel; a part that is a box but for those (its box
adds at most a sixth to its volume) is therefore given as its box. A curve, a notch or a
hollow worth its name keeps its hull. The rule is not cosmetic: the library met a crate of
500 kg whose floor was such a bevelled hull with a tilt when it landed from half a metre, and
the ground being a mesh it then sank to one side, resting on the line where the ground
crossed its floor (17 degrees, found 2026-12-09); the same parts as boxes land flat.

**The same triangles and settings give the same parts on every platform** (rule 3): the
triangles are sorted and their winding is not read, the split is arithmetic on the grid in a
fixed order, every function beyond the four operations goes through the library's `libm` (the
physics' `enhanced-determinism`), and the quickhull sorts its points. The library asserts
where the engine returns an error; its panic is caught and is a refusal like the others.

**What cannot be split is refused by name:** a mesh with no triangle, a vertex that is not
finite, one that is flat or on a line, a corner a million metres away, or more than 16 384
triangles (a quarter of the most a collision mesh holds). The model then collides as its
bounding box, or as the parts of its other meshes, and `sim.state`'s `problems` say which
entity and mesh. Until the triangles are handed over the model is its box.

**What meets the parts:** the library meets each as a convex shape (a character's capsule, a
ball, a hull); the solids of a moving body are one per part, so a character stands on the
floor of a crate and is held by its walls; a ray or a line of sight is cut by a part's faces;
and the spatial index grows over every part's corners. The parts a model meets are in the
static hash under a mark of their own, only when there are any: a world without them hashes
as it did. `entity.get` says `collider_parts`, and a body's JSON its `parts`
(`decisions.md`, 2026-12-09).

**What a decomposition costs** (AGENTS.md rule 18): voxels proportional to the cube of the
resolution (66 by 66 by 66 at the most), for every node of a tree of at most seven levels
about fifty passes over the node's voxels (one per cutting plane tried), and one hull per
leaf of at most 4096 points; all of it once for an asset and a group of settings, when a
model of it first takes the collider, never in a tick. Measured on 2026-12-09, in the test
suite's debug build on a CI runner (a release build takes less): a crate of 2 m on the
default grid a quarter of a second (0.23 s, 8 parts) and on the finest grid 1.2 s (8 parts);
an L-shaped beam of 3 m 0.03 s (3 parts); a torus of 16 380 triangles, the most that are
split, on the finest grid 0.6 s (14 parts). So the default costs a crate a quarter of a
second once, and the finest grid five times that. A body then carries one
collider per part (8 by default, 32 at the most), each capped at 256 corners as any hull is.
The parts reach half a voxel past the mesh (the corners of the surface voxels), so a body
floats that far above the ground: 3 cm for a 2 m crate on the default grid; and a face the
split cuts along is met on the grid, up to about two voxels past the mesh: a ball in that
crate rests 9 cm above the floor the mesh names. The oracle across
targets is `decomposed-crate` of `gamecraft-wasmcheck`: a crate open on top met at the parts
of its mesh, a ball at rest on its floor, a character stopped a radius from a second, turned
crate's wall, and two rays, hashed every second for ten seconds, its native checkpoints
pinned.

### Characters stay ours

The M0 movement is GameCraft's own, deterministic in f64. Dynamic bodies supply moving solids
from their current poses. Boxes and model bounds use the same tilted-box footprint and
surface columns as static boxes. Balls and upright cylinders use their round footprints. A
tipped cylinder uses its oriented bounding box for character movement. A rider follows the
body's translation while grounded, and the surface beneath its new position gives its support
height.

**A circle resting on a body is not in it** (2026-12-30, `decisions.md`). After the bodies
moved, a character's circle that a body overlaps by more than the rounding of a push
(`solid.rs`, `RESTING_ON_A_BODY_M`, 1 nm) is made room for: by the push off that body where
that place is clear of every solid, else by the nearest side of the body's box that is; clear
of every solid is asked of each solid around the place by itself (`Surroundings::
clear_of_every_solid`), for a push pass has no answer where two solids leave no room: it
alternates between them and ends on the last one's push. A
circle that rests on the body, a rounding short of touching it (`-2.3` less `-2.0` is
`0.2999999999999998`), is left where it is. Until this rule such a circle read as moved into,
its own correction left it where it was, and the way out by the box's sides carried a
character that walked straight into a car's nose 0.8 m to the car's side in one tick, and
back to the nose every few ticks along the side (`tests/it/noseslip.rs`: every side and
corner of the car, a box and a turned box, at 16 angles, walking and running).

**A body that is down is pushed out of what stands still only** (2026-12-31,
`death.md`, *A body that is down and a vehicle*). Both passes, the circle's own step
(`Surroundings::push_out_of_still`) and the one after the bodies moved
(`Surroundings::after_bodies`), leave a moving body out of the way of a character that is
down: a vehicle's hull or a crate that comes onto it passes over it and does not carry it along;
until this rule a car carried a man who was down 70 m ahead of its bumper. A wall or a door
pushes it as it did, and what it lies on carries it. A body on its feet is pushed out of
everything, as ever (`noseslip.rs` keeps its oracle). Its kinematic capsule stays in the
physics, lying where it lies, and still meets bodies light enough to push.

**Decision (2026-12-04).** Each character has a position-based kinematic capsule sized for its
current posture. The walking controller blocks against bodies of any mass. The capsule only
contacts bodies of up to 100 kg, so walking cannot impart a solver impulse to heavier bodies.
A blocked step can also impart an explicit horizontal impulse to a body of up to 100 kg,
applied at its centre of mass. **As built (2026-12-04, with the collision layers):** a body
over `CHARACTER_PUSH_MASS_KG` (100 kg) is put on the upper copy of the layer bits and a
capsule's filter names the lower half only, so the two never form a pair: nothing is pushed,
nudged or woken. (Solver groups with a hook on pair creation were tried first and removed: the
library adds and removes a pair when a filter changes, and that wakes bodies.) It brings the body toward the requested movement speed with a
per-character limit of 250 N for that tick. Capsules are placed once per tick, with a separate
budget of 65 536 capsules in entity id order. The walking controller still checks moving
solids for characters beyond that budget.

### Loose parts: a world of their own (2026-12-02)

The spent cases a launcher ejects and the magazines it drops are Rapier bodies too, behind the
same adapter, but not in the main world: `gamecraft_sim::parts::LooseWorld` exists only while
a part is loose and holds the parts, a patch of the terrain's triangles under where the last one
was thrown (8 cells) and the solids within 6 m of it, rebuilt when the patch moves. A body is a
cuboid of the node's bounds with the node's mass, friction 0.6 and restitution 0.2; it starts
at the socket's frame on the weapon as a picture draws it, with the weapon's own speed plus the
throw, and lives `life_s` in ticks (at most 64 parts, the oldest goes). While they live their
poses are in the state hash under their own mark; a world whose launchers declare none has no
such world and hashes as before. The main world's colliders, bodies and hash are untouched.
`design/clips.md`, *Loose parts*.

### Commands, queries and events

Every new behaviour is a command (rule 1), in a new module of the engine, each with a runnable
example, a test of what it does, a test that bad parameters name the parameter and a line in
`docs/control-protocol.md`:

- ~~`body.add {id, mass_kg?, lock_rotation?: [x, y, z], ccd?, gravity_scale?, damping?}`: the
  entity's shape or model becomes a dynamic body at the next tick; `body.remove {id}`.~~ **Done
  2026-11-29, as built:** `body.add {entity, mass_kg?, friction?, restitution?}` and
  `body.remove {entity}` are World commands: they put the `body` component on the entity or take
  it off, in the document (one undo step) and in the running world, where the take-over makes
  the body between two ticks. The component is `{"type": "body", "mass_kg"?, "friction"?,
  "restitution"?}`, each field written only when set, with stated defaults: the mass of the
  shape's volume at 500 kg/m3 (dry wood: a box of 1 m is 500 kg), friction 0.5, restitution 0;
  a `mass_kg` is 0.001 to 1e9, a friction 0 to 2. A body is the entity's `shape` (a box, a
  cylinder, a sphere, as the characters see it) or, without one, its `model`'s bounding box
  (whatever the model's collider; a model whose asset is not measured yet becomes a body once
  the host hands the box over). A character cannot be a body, nor a prefab's child (it is
  moved by its parent). A body may have children: while the world plays the tick carries
  them at their place in its frame (`hierarchy.rs`, *Any entity's parent* in the journal,
  2026-12-08). What is refused, on the entity the body is given to and naming the child, is
  a child that holds a collider (a solid child became a fixed collider inside the body and
  shoved it: the review fix of 2026-11-29, kept) or, below a rigid body, a character; and
  `prefab.spawn` refuses an instance that would be one, the `body` being the prefab's or an
  `overrides`'.
  `lock_rotation`, `ccd`, `gravity_scale` and `damping` wait for a pack that needs them.
- ~~`body.set_velocity {id, velocity_mps?, angular_velocity_dps?}`, `body.impulse {id, impulse_ns?,
  torque_nms?, at?}` (applied in the next tick), `body.teleport {id, position?, pitch_deg?,
  yaw_deg?, roll_deg?}`, `body.wake {id}`.~~ **Done 2026-11-29, as built:** `body.set_velocity
  {entity, velocity_mps?, angular_velocity_dps?}`, `body.impulse {entity, impulse_ns?,
  torque_nms?, at?}` and `body.teleport {entity, position?, yaw_deg?, pitch_deg?, roll_deg?}`,
  Play commands recorded in the journal. They act at once, between two ticks, and the body
  moves with the change from the next tick: an impulse is not kept for the tick (there is
  nothing pending in the state to hash). Each wakes the body, each keeps what a left-out field
  was, and each is refused before anything changes when it would make the body faster than
  400 m/s or turn it quicker than a quarter turn in a tick (2700 deg/s): the adapter works
  the impulse out with the library's own sums (the inverse mass and the inverse inertia of
  the body as it stands) before applying it. `body.wake` is not a command: every other one
  wakes.
- `joint.add {a, b, type: fixed | revolute | prismatic | spherical | rope, anchors?, limits_deg?,
  motor?: {target, max_force}}`, `joint.set`, `joint.remove {id}`.
- `vehicle.add {entity, wheels: [{position, radius_m?, suspension_m?, stiffness?, damping?,
  friction_slip?, drive?, steer?}], max_steer_deg?, engine_force_n?, brake_force_n?,
  rolling_resistance?, drag?, drivetrain?, brakes?}`, `vehicle.set`, `vehicle.remove {entity}`,
  `vehicle.inspect {entity}`; `throttle`, `steer` and `brake`, and since vehicle dynamics step 3
  `handbrake`, `clutch`, `gear_up`, `gear_down` and `diff_lock`, as fields of `sim.input` given by
  the vehicle's own id (rule 5). **As built (2026-12-05):** *Vehicles* below.
- `query.shape_cast {from, to, shape}` and `query.contacts {id}` beside `query.raycast`, all
  reaching bodies at the pose of the tick; `sim.state` lists each body's pose, velocity and
  sleeping flag, and what touches it. **As built (2026-11-29):** `sim.start`, `sim.step` and
  `sim.state` list `bodies` (id, name, position, the three angles, `velocity_mps`,
  `angular_velocity_dps`, `sleeping`) and `problems` (what could not be done, each sentence
  once, at most 100; `problems_omitted` counts the rest). **Done 2026-12-04:** `query.raycast`
  meets the rigid bodies and the characters while a simulation runs (`layers`, *Queries*
  below), `query.shape_cast {from, to, shape, rotation?, layers?}`, `query.overlap {at, shape,
  rotation?, layers?}` and `query.contacts {entity}` exist, and a body with `events: true`
  raises `hit` events (*Queries*).

During play they act on the running world between two ticks (rule 6): the adapter inserts and
removes at tick boundaries, in journal order. A body's contacts raise `hit` events as projectiles
do, for a pack that wants a sound or damage.

### Collision layers (2026-12-04)

The table is document data, like the sound settings: `physics.set {layers?, enabled?}` writes
`physics: {layers: [names]}` and the running world takes it over at once. `default` is always
the first layer and bit 0; up to 15 names follow in their order, each the next bit. A
`collision` component, `{layer?, collides_with?}`, puts an entity's colliders on one layer and
names those they collide with; without one an entity is on `default` and collides with every
layer. **Two colliders meet only when each lets the other through:** the library's rule,
`(A.memberships & B.filter) != 0 && (B.memberships & A.filter) != 0`. It holds for bodies
against bodies, solids and the terrain, for a character's capsule against a body, and for the
walking controller: a body the layers keep from a character is no obstacle for its circle, so
the character neither stops at it nor pushes it (`Sim::walked_through`, which leaves those
bodies out of the solids for that character's step only). Queries are not bodies: `layers`
asks what a collider is on, never what it lets through.

**What a character's collisions pass over is one public rule** (2026-12-05):
`gamecraft_sim::collisions_pass_over(world, layers, character, id)`. The walk decides by it
(`Sim::walked_through` for the bodies among the solids), and so does a host that asks on the
character's behalf, the ground under its feet (`design/animation.md`, *Feet on uneven
ground*) and a held weapon's ray, so the two cannot disagree. Passed over: the character
itself, another character (characters do not collide with each other), anything that is no
collider at all (a `shape` that is not solid, a `nav_link`, a trigger, a zone, a model without
boxes), a body whose `collision` component and the character's do not let each other through,
and what is not in the world. Met: a body on a layer they share, and a fixed solid whatever
its layer: the walk's circle stops at a solid shape as the solids hold it, whether or not the
capsule's pairs would let it through (`bodies.rs`, *one rule*).

- **Sixteen layers, not thirty-two.** The library's groups are 32 bits. The lower 16 are the
  layers; the upper 16 carry a heavy body's copy (above). `MAX_LAYERS` is 16, and
  `physics.set` says so.
- **The hash.** The table and the `collision` components are text of the document, so they are
  in the running world's text (and the state hash) while they are there, like the triggers.
  A world that names no layer anywhere hashes as it did before this step: every pinned hash
  stayed.
- **Validation.** A layer is 1 to 64 ASCII letters, digits, `-` and `_`. A component may name
  layers of the table only (an unknown one is refused naming the ones there are);
  `collides_with: []` collides with nothing (a ghost). A layer an entity still names cannot
  go: the error names the entity and the field.

### Queries (2026-12-04)

`query.raycast`, `query.shape_cast` and `query.overlap` answer while a simulation runs from
the physics' own colliders, `query.contacts` from the solver's manifolds after a step:

- **Candidates.** The spatial index gives what is around the query (a box for a sweep or an
  overlap, the ground projection for a ray); every rigid body and every character is added
  (the index does not hold a character, and a body teleported between two steps is where it
  stands now, not where the index last put it). They are visited in id order and the first
  hit wins a tie, so the lowest id does, and an entity wins one with the terrain: the same
  world and the same question give the same answer everywhere.
- **Poses.** A body is asked at the pose it has at this moment (`Physics::standing`), a
  character as the capsule of its stance where it stands, a solid as the collider the physics
  holds for it.
- **A world nothing moves in.** The physics holds no collider while a world has no dynamic
  body (*When the fixed colliders exist*), and the queries still answer: solids from the
  shapes the document gives them (`Physics::sweep_standing`, `overlaps_standing`: what
  `add_fixed` would have inserted, to the bit) and the terrain from a copy kept apart from
  the physics world (`Sim::keep_spare_terrain`), never inserted in it. Inserting there on a
  query would give the colliders another order than the replay of the same history without
  the query, and the solver's order is the bits.
- **A sweep that starts inside.** The library's cast is not to be relied on for shapes that
  overlap at the start (it answers one way and not the other), so the probe is tested against
  the collider first (`contact`, prediction 0): overlapping is a hit at once, the point where
  the probe stands and the normal the way back out. Otherwise the cast stops when they touch,
  and the point and the normal come from the collider's own frame (its surface, the normal out
  of it). The same `contact` test is the overlap: the plain intersection test has no pair for
  a height field.
- **Contacts.** `Physics::touching` walks the contact pairs after the step. A contact point
  counts when the solver gave it an impulse or the two overlap; one at a distance without an
  impulse is only predicted. Per pair: how far they overlap, the whole normal impulse summed
  over the points (a body at rest on the ground: its weight over a tick, `m x g / 60`), and
  the point and the push of the deepest. The library's manifold normal points from the first
  collider towards the second, the way the second is pushed. Bodies and solids only: the
  capsules of characters are left out, since they are not bodies.
- **Events.** `body.add {events: true, events_above_impulse_ns?}`: on the tick a contact of
  the body begins (it did not touch after the tick before), one `hit` event per body of the
  pair that asks, when the impulse is at least the bar (50 N.s by default), with `who` the
  body, `target` the other entity or null for the terrain, the point, the normal, the depth
  and the impulse. What touched after the tick before is remembered; a resting contact is
  not a new one. The event is a `hit` as a projectile's is, told apart by its `impulse_ns`.

### Joints (2026-12-04)

A joint is a component, document data like the body it needs: `{"type": "joint", "kind": ...}`
holds the entity's `body` to the `body` of `other` (an id) or, without `other`, to the world.
The kinds are `fixed`, `revolute` (`axis`, `limits_deg`, `motor`), `prismatic` (`axis`,
`limits_m`), `spherical` (`cone_deg`, `axis`) and `distance` (`min_m`, `max_m`: a rope has no
`min_m`). `anchor` is the joint's point in the entity's own frame and `other_anchor` the same
point in the other's, or in the world. `joint.add`, `joint.set` and `joint.remove` edit the
document (and the running world, from the next tick); `joint.inspect` reads what a joint
measures and carries. Angles in degrees at the commands, radians in the adapter.

- **Made where the bodies stand.** The simulation makes a joint the first time it sees it:
  satisfied at the poses of that moment, its second frame derived from the first
  (`frame2 = R2^-1 R1 frame1`), so nothing snaps and a hinge's angle, a slider's offset and a
  cone's swing are 0 there. `other_anchor` left out (`null` in the document, as a component
  writes an optional field it has not) is the point that meets `anchor`. The library counts
  body 2 relative to body 1, so the joint's own entity is its second body and the other (or
  the world) its first: a door's angle and its motor's turn are the door's, relative to what
  holds it.
- **The world is a fixed body.** This version of the library has no joint to the world
  (`ImpulseJointSet::insert` takes two handles), so the adapter makes one fixed body at the
  origin, without a collider, when the first joint to the world is, and every such joint holds
  on to it. It is one of the cap's bodies.
- **Limits.** A hinge's and a slider's are the library's `JointLimits` on the frame's x. A cone
  is two coupled angular axes (x and y of a frame whose z is the cone's middle): the library's
  coupled limit is the angle between the frames' z, a true cone. A rope is the three linear
  axes coupled with `[min, max]`: the distance between the anchors.
- **The motor.** A hinge's motor is force-based: its damping and its maximum are the
  document's newton-metres, whatever the mass it drives, so `max_torque_nm` means what it
  says. The closed form (clamped at the maximum until the error is a radian per second, then an
  exponential approach with `tau = I / max_torque_nm`) is a test to a tenth of a degree.
- **What it measures stays.** A change to a body's entity starts the body again at rest where
  it stands (the rule for bodies), and the library takes a body's joints with it. The
  simulation remembers each joint's frames from one take-over to the next while its anchors,
  axis and `other` stay the same, and hands them back when the joint is made again: a limit
  given to a swinging door counts from where it was hinged. With another anchor, axis, kind or
  other the joint is made again satisfied where the bodies stand. The take-over of a change is
  the whole take-over to the bit.
- **The hash.** A joint is text of the document: it enters the state hash as such, and through
  the poses of the bodies it moves. A world without a joint hashes as before: every pinned
  hash stayed. The scene `joints-hinge-rope-chain` of `gamecraft-wasmcheck` (a door on a
  hinge pushed open, a pendulum on a rope, a chain of three boxes, a `joint.set` while it
  plays) is the oracle that joints give the same bits natively and in wasm.
- **What is read back.** `joint.inspect`: the angle (-180 to 180 as the library counts it), the
  offset, the swing, the distance between the anchors, and the force and the torque the joint
  carried in the last substep: the library runs its four solver iterations as substeps of
  `dt / 4` and keeps a joint's impulses of the last one, so the force is that impulse over
  `dt / 4`. A body hanging at rest from a joint to the world reads its weight.
- **What the library does to a pin.** A body already moving when it is jointed is pinned where
  it stands: a door spun about its own centre while hinged at its edge keeps
  `I / (I + m r^2)` of its spin after the first step, as a real pin takes the rest. To swing a
  hinged body, push it with `body.impulse` at a point off the hinge. A limit is not infinitely
  stiff: a door slammed at 6 rad/s goes under a degree past 90 and comes back.
- **Validation.** The entity needs a `body`, and so does `other`; `other` is not the entity
  itself; an axis is a unit vector (within 1e-6; the nearest one is named); limits are -360 to
  360 degrees with the second above the first; a motor's speed is -2700 to 2700 degrees per
  second and its torque above 0; a cone is 0 to 180 and goes with its axis. The adapter checks
  the same at its fence. An entity that goes takes the joints that held on to it along, and a
  body that is lost takes its own joint and those that held other bodies to it, so the running
  world stays one a document may hold.
- **Doors.** A door a character opens is not a body on a hinge: it is the `door` component,
  whose panel the simulation turns by its own animation, a fixed collider that is moved
  (`design/navigation.md`, *Doors*; `docs/decisions.md`, 2026-12-04). A joint makes a door a
  physical thing that is pushed, swung and slammed, as the scene's door is; an entity has
  either a `body` with a `joint` or a `door`, never both.
- **Open.** A joint's zero pose is not in the document: a kept world's joints start again at
  zero where the bodies then stand. A document-level reference pose (or writing the derived
  frames into the document at `sim.stop {keep}`) is a decision for the orchestrator.

### Actuators (2026-12-20)

An actuator is a joint driven toward a target by input, as a hydraulic cylinder or a slewing
ring is driven: the boom, the stick and the bucket of an excavator, the arms and the tilt of a
wheel loader's bucket, the bed of a tipper, the blade of a dozer. It is optional data of the
joint it is on (`joint.add` and `joint.set`): a hinge's `actuator {speed_dps, max_torque_nm,
accel_dps2?}`, a slider's `{speed_mps, max_force_n, accel_mps2?}`. A joint without one is as it
was, and a world without
one hashes as it did. Not with a `motor`: a hinge has one drive, a motor that turns toward a
speed of the document or an actuator that goes where input sends it.

- **What it does.** It moves toward its target on a ramp, at its speed once there, no faster;
  it slows down on a ramp too, so nothing lying loose on what it drives is started or stopped
  in a tick (2026-12-21, `docs/decisions.md`); it pushes with at most its torque (force); it
  holds its target under a load that takes less, and yields under one that takes more: it is
  then *stalled*. The range is the joint's `limits_deg` (`limits_m`):
  the target is brought within them and the joint stops at them, as any hinge's does.
- **How.** Each tick, before the physics steps, the simulation works out the speed that closes
  on what is left of the way in a tenth of a second, `(target - position) / (6 dt)`, clamped
  to the actuator's speed: the last three degrees (at 30 degrees a second) are run on a
  curve, so it arrives without swinging past and back, which a load near its limit would
  make of a stop asked in one tick. And no more than it can stop from: from speed *v* it needs
  *v*² / (2 *a*) of the way for an acceleration *a* it can hold, a fifth held in reserve
  (`BRAKE_MARGIN`). What it can hold is its ramp's acceleration, or its limit over the inertia
  of all that hangs from the joint where that is less (`Physics::driven_inertia`, since
  2026-12-24), or less once it showed less at its limit: at its limit while it changes its
  speed toward its target (coming up to speed, or slowing down), the change it managed is kept,
  half the last step's and half what was kept, never taken under its speed in two seconds (a
  floor that only keeps a joint from being asked a crawl). A slewing ring of 1000 N·m under a
  long arm comes up to its speed over a second and, gravity helping it none, needs as long to
  stop: asked the curve alone it swung 9 degrees past its target and rang (measured
  2026-12-20); it is now asked to slow down in time and never passes its target by half a
  degree. What it showed is not enough alone: a joint that comes up to speed while its base
  gives way under it shows more than it has. An excavator's ring with a full bucket went 1 to 4
  degrees past its order on a base that does not give, and up to 18 on its tyres. **Where the
  two meet:** close to its target the joint is asked the straight run, `error / (6 dt)`, from
  the point where that asks the same braking as the stop: before 2026-12-24 it was handed over
  at twice that. The same ring now stops within 0.03 degrees of its order on a base that does
  not give, with its arm in or out, and sooner. On its tyres, its arm out, the machine rocks
  and takes it 4 degrees past (`design/vehicle-dynamics.md`, *What a push moves*). **The
  ramp.** The speed asked of the joint then moves from the last one asked by at most the
  actuator's acceleration over a tick, up and down alike: `accel_dps2` (`accel_mps2`) of the
  joint, or twice its speed when the joint gives none (`ACTUATOR_RAMP_S`: half a second to it).
  Before the ramp the command was a step and the motor gave its whole torque until the joint
  was within a creep of it, so a 100 kg bucket was at full speed in a tick and a crate on it
  was thrown when the arm's joints were ordered together (the `hydraulics` scene, 2026-12-20);
  two joints with the same speed and acceleration ordered together now move alike from the
  first tick, and a bucket counter-rotating against its boom stays level. The library's motor
  is force-based on the joint's axis with that speed as its target and the actuator's limit as
  its maximum; its damping is the limit over a *creep speed* (half a degree a second for a
  hinge, a millimetre a second for a slider), so it gives its whole torque at that much speed
  error. The motor is a spring on the speed error with a finite gain (about a hundred times the
  inertia it drives, in newton-metres per radian per second), so under a load the joint trails
  the speed it is asked by the load over that gain: about 4 degrees a second of 30 under half
  the limit. The simulation measures that droop each tick (what was asked, less what moved) and
  adds its running estimate to every speed it asks from then on, so the actuator moves at its
  speed and rests at its target whatever it carries; stalled, nothing can be told and the
  estimate drains. At the target the speed asked is the droop alone, and the motor carries the
  load without saturating (the drift oracle: less than 0.1 degree in 3 s under 43 % of the
  limit); above the limit the motor saturates and the load has its way. `stalled` is read once
  it has pushed at its limit for 15 ticks in a row (a quarter of a second) without gaining a
  creep's worth on its target: a heavy swing that is still coming up to speed under all it has
  comes closer every tick and is not stalled (a boom of the sim's tests with 5000 N·m under its
  4414 comes up to speed at its limit for half a second, slower than its ramp, and is not
  stalled); a jib that yields under its load is. The joint is asked again whenever the ramp
  carried the speed asked, and else only when it changes by more than a quarter of the creep
  speed, so a joint at rest is left alone and its bodies may sleep (a ramp slower than that
  band would never move: the joint was told only outside the band, and stayed where it was;
  found 2026-12-21 with a ramp of 6 degrees a second squared).
- **What drives it.** Two ways, summed and clamped to -1 to 1. (1) `sim.input` by the id of the
  body the actuator hangs from: `axes: {<actuator>: -1..1}`, held, moves the target at the
  actuator's speed every tick; `targets: {<actuator>: deg | m}` sends it there now, within the
  joint's limits (outside them is refused, the limits named). (2) A seat's `controls:
  [{actuator, axis}]`: the value of the occupant's action `axis` (`actions` of its `sim.input`,
  a pack's declared action; `docs/design/controls.md`, *A pack's own actions*) moves that
  actuator's target at its speed every tick. So a player binds keys to the actions and drives
  the boom from the seat, and an agent drives the same vehicle with `axes` and `targets`. In a
  session of peers an input is a record a character carries: `axes` and `targets` are refused
  there, and the seats' `controls` go through the driver's record.
- **What it hangs from.** The body at the top of the chain of joints that hold the actuator's
  entity (`World::actuator_head`): the bucket hangs from the stick, the stick from the boom,
  the boom from the slew, the slew from the undercarriage, and all are driven by the id of the
  undercarriage. A chain
  is at most 32 joints long and may not loop. A seat's `controls` may only name actuators that
  hang from the seat's own vehicle, and only while the vehicle is jointed below nothing (the
  check is the world's, at every change).
- **Take-over.** An actuator is made when the simulation first sees its joint: its target is 0
  from the pose the joint was made at, or the end of its limits nearest that. It is kept from
  one take-over to the next while the joint keeps its actuator, going where it was going; a
  joint that loses it forgets its target and its axes; `joint.set` that keeps the actuator
  keeps the target. The axes of a body are kept while their actuators are.
- **The hash.** What an actuator keeps (its target, the speed last asked, its droop estimate,
  its stall count, what it showed of its braking) is in the state hash under a mark of its
  own, written only while there is one, and the axes only
  while any is on: every pinned hash of a world without actuators stayed. The load it pushes
  with is not hashed: it follows from the poses and the targets, which are.
- **What is read back.** `joint.inspect` (`actuator`, null without one), `vehicle.inspect`
  (`actuators`: every one below the vehicle, in id order) and `sim.state` (`actuators`: those
  that hang from a body that is no vehicle): `{kind, position, target, speed, accel, limit,
  load, axis, stalled}` in the kind's units (degrees and newton-metres, metres and newtons;
  `accel` the acceleration it ramps at, its own or twice its speed). The
  `load` is the motor's impulse in the last substep over that substep, positive the way a
  positive speed turns or slides: what it carries when it holds still, its limit when stalled.
  The `axis` is what the body was last given with `sim.input`; what seats add is in the
  occupant's input, which `sim.state` lists.
- **What hangs together weighs together.** `body.assembly {entity}` (the `assembly` of
  `vehicle.inspect` too) is the body with every body jointed below it and what it carries, as
  the last step left them: `parts` (the
  head, then the rest in id order), their `mass_kg` and `centre_of_mass`, and `carried`, the
  dynamic bodies a part pushes up with at least a third of its push on them (more than a ramp
  of 20 degrees) that move with the part (within 0.5 m/s). A crate in a raised bucket is
  carried; a crate the bucket rests on is not. A vehicle's centre of mass follows its tools,
  which is what tips a loader with a full bucket back onto its heels.
- **Oracles.** `gamecraft-sim`'s unit tests: a boom free of load reaches 30 degrees at 30
  degrees a second in the closed form (a second, less the start), never faster (half a degree a
  tick); the same boom under its weight (981 N·m) holds 30 degrees with 2000 N·m (drift under
  0.1 degree in 3 s, carrying 850 N·m, not at its limit), stalls under the same load with 500
  N·m (pushing with its limit, never rising), stops at its limits; a slider lifts 100 kg with
  2000 N and stalls with 500 N. `gamecraft-sim`'s `tests/it/actuators.rs`: a 300 kg boom on an
  undercarriage ramps to its 30 degrees a second in half a second (a sixth of a degree in its
  tenth tick, a quarter in its fifteenth, 7.5 degrees of the way in its thirtieth where a
  step start covers 15), with an acceleration of its own ramps at it, and reaches 40 degrees
  within half a degree in the closed form and the arrival (98 to 114 ticks: 30 of ramp, 46
  at its speed, 37 of slowing down), settles within a tenth of a degree a quarter of a
  second later and carries its load there; a stalled one is said so 15 ticks on and recovers
  when given its torque back, and one that comes up to speed at its limit is never said so;
  a slewing ring of 1000 N·m
  under a boom, ordered round 60 degrees, is never more than half a degree past its target
  and is within half a degree of it in 120 to 260 ticks, where the curve alone took it 9
  degrees past;
  an axis moves the target at the speed and it is kept where it is let go; a chain hangs from
  its top; a take-over keeps and forgets; the hash, the refusals by name, a seat's controls
  through its occupant's actions, and the assembly's weights. `gamecraft-engine`'s
  `tests/it/actuators.rs`: the same through the commands. The dumper of
  `gamecraft-wasmcheck`'s `hydraulics` scene tips a crate out at `tan phi = mu`, and states
  the slope that would tip the dumper backwards from its centre of mass before the bed rises
  and with it up: the raised, loaded bed brings it down by more than half a degree. The
  excavator of that scene (ring, boom, stick and bucket, each pin 5 cm inside the end of the
  part it hangs from, so the boxes meet in every pose) swings its arm round by the ring and
  lifts its crate in three stages, the boom and the bucket ordered together and then the
  stick and the bucket: the bucket's tilt in the world, the sum of the arm's three joint
  angles read every tick, is at most 0.7 degrees while the boom rises and 0.5 while the stick
  comes in (2.8 for a moment as the arm wakes at the ring's start, back within a second),
  and `body.assembly` carries the crate through all three. Before the ramp the same orders
  threw the crate (2026-12-20).
- **Open.** On a base that does not give, an arm of three driven joints with a full bucket
  does not come to rest: its stick sways 0.35 to 0.5 degrees to either side of its order, twice
  a second, for as long as it is watched (measured 2026-12-24, the same before that day's
  changes; the cause is not traced). On its own tyres it rests within 0.03 degrees.
  A kept world's actuators start again at 0 where the bodies then stand (as every
  joint's zero pose is not in the document). The soil a tool on an actuator's body meets is
  *Tools on bodies* below (2026-12-21), with what was found there about a hinge under a load
  near its limit. And a limitation of the library's
  motors, the document's `motor` as much as an actuator: the motor counts the two bodies of
  its own joint only, so a body that carries a heavier one *bolted* to it behind a second
  (fixed) joint does not come up to speed: a 150 kg arm with a 400 kg blade bolted to its
  end stands still under 20 000 N·m, the motor unsaturated (measured 2026-12-20,
  `gamecraft-sim`'s physics tests, the dozer of the `hydraulics` scene before its blade was
  welded into its arm). Weld the pair into one body, or hang the load on a hinge, as a real
  bucket or shovel hangs; whether the solver can count what is bolted behind a joint is the
  library's question (`docs/decisions.md`).

### Tools on bodies (2026-12-21)

A tool is a cutting edge on a rigid body (`docs/design/soil.md`, *Tools*: the component, the
commands and the oracles). This is the physics of it, `gamecraft-sim`'s `tools`, which runs
each tick before the physics steps, after the actuators are told their speeds and before the
bodies are stepped.

- **Who moves the edge.** The edge is a segment of the body, so it moves as the body does;
  what decides whether it digs is *who* moves it, and that is read from the chain of joints
  the body hangs from (`World::actuator_head`, at most 32 links), not from the solver's
  velocities alone: (1) while a drive of the chain goes somewhere (an actuator with an axis,
  or with a target further than half a degree or 5 mm from where its joint is, or a motor;
  on the first tick of an order, when its speed is still zero, the sign of the way to its
  target), the edge goes the way the drives send it together, each drive's commanded speed
  through its joint's kinematics (a hinge's turn of the edge about its axis through its
  anchor, a slider's axis); (2) else, when the body the chain ends at (the head:
  a machine driving, a falling body) accounts for more than a tenth of the edge's measured
  speed, it goes as that body does; (3) else, in a chain drives hold, it stands still: what
  the solver reads of such a chain's speed is its settling (a boom gives a few millimetres
  under a load), and taken for a way it finds capacity the chain has not (found 2026-12-21:
  a bucket at rest under a boom was held by its own settling and the boom, told to hold, sank
  until its edge had dug 20 cm). A chain without a drive goes as it is carried or as it
  falls, by what is measured.
- **The resistance** is the soil's `cut_resistance_mpa` over the edge's length by the depth of
  the edge below the ground, read along the edge and on a line one cell beyond the face (the
  ground the face is about to reach); loose soil on the way counts for a sixth, for it is
  broken already.
- **The capacity** is what the chain can push with along the way, read from the drives'
  limits and the chain's kinematics: for every actuated joint, its torque (force) limit over
  the moment arm with which a unit of its own motion moves the edge's midpoint along the way,
  and together: a drive going somewhere pushes along the way only when its own motion is,
  and one holding its place with all it has (the least of them held a bucket at the end of
  its curl by 9 kN with a stick that could push with 140, and both, told to hold, stayed
  stalled for good). Not the joint's impulse and not a contact impulse: a cutting edge
  has no contact once the ground ahead of it is cut, and a joint's impulse says what the
  load *was*, not what the drive *can* hold. So the cut is decided by the drive's limit,
  whatever it gives this tick.
- **Cut or hold.** Within the capacity the way is cut and the body's collider meets ground
  already lowered to the edge. Above it nothing is cut, every actuated joint that moves the
  edge along the way is told to hold (its motor's target 0, its commanded speed 0, so the
  actuator's controller does not drive it on), and the tool is *stalled* after a quarter of a
  second. **What the ground gives back** (since 2026-12-24): the edge is held back by the
  resistance where the tool is held, and where something else than its own drives carries it
  in (a blade that falls or is driven, a bucket whose machine tips over). A chain whose own
  drives cut is not held back; they are taken to have the push.
  `Physics::resist_at` is dry resistance over one step: against the way the edge *really*
  moves (its drives may be asked another), and at most what stops it. The library solves it
  with the joints, as a motor to rest between the world and the edge with that much force, for
  what stops an edge depends on the whole chain: a bucket free on its pin gives way to a push
  that hardly slows its machine.

  Before, it was a force, at most what stopped the *whole chain* in a tick, along the way the
  drives were asked, and none at all on a held tool. That threw machines: an excavator of 25 t
  that tipped over its front wheels with 2.25 t in its bucket got up to 1.6 MN on the lip of a
  bucket that weighs 3.5 t, downwards while its drives lifted, and won 1.5 MJ in six ticks
  (its bucket went from -10 to 92 degrees against its limit) and 2.7 to 48.6 m of height. Now
  it wins 3 kJ, which is within the reading, and stands on its bucket until it rolls back onto
  its wheels. A steady force on a joint driven to a speed goes wrong the same way: nine tenths
  of a slider's limit against a 50 kg body on it drove the body *forward* at 7 m/s (measured
  2026-12-21).
- **The load's mass** is an additional mass on the body (`Physics::weigh`, the library's
  `set_additional_mass`, which scales the inertia with it): the assembly is heavier by it and
  a joint above carries it (a hinge reads a hanging bucket's load to the newton-metre while
  it holds). It is set at every take-over for a body whose document gives it a load, and
  every tick a tool's load changes; a body that carries nothing is never touched (set to 0
  on every body at a take-over, it moved the pins of `bodies-600-ticks`: the library makes
  a body's mass properties whole again, and a world of bodies that roll is not bit for bit
  the same after it). What holds a point back over one step is `Physics::resist_at` (above).
- **The hash.** What each tool keeps and the soil layer are hashed under a mark of the
  tool's own, only while there is one.
- **Found on the way, and open** (for the actuators' owner; all with a boom of 300 kg hinged
  to the world at one end, its actuator's limit 40 000 N·m): a slow actuator, 2 degrees a
  second, rests 2.09 degrees below its start under the boom's own weight, and a quick one, 30
  degrees a second as the tests' actuators are, at 0.00; at rest a hinge reads its load exactly
  up to some way under its limit (a bucket of 420 kg at 2 m: 11 181 N·m read, 11 183 looked
  for) and above it (640 kg: 17 462) the boom sinks to -4.42 degrees whatever the load, the
  island sleeps there and the reading is worth little (-5607). So a boom that holds a bucket
  digging under it takes the bucket down when the load grows past that share, and the bucket
  digs deeper as it goes; the tests keep a boom's load under it. A box of a jointed chain
  resting *exactly on* the terrain surface is not held still in the solver's first ticks (a
  bucket on a slider under a boom's end was 1.68 m away after one tick, the same with its box
  5 cm under the surface); the same box 5 cm up is (a world-anchored slider on the same box
  is, buried or not). The excavator's bucket hangs clear of the ground it cuts by the length
  of its teeth. A stick ordered in under a laden bucket swings up to 25 degrees past its
  target and, with the boom, creeps 7 degrees short on its own (a motor counts only its own
  joint's two bodies). At the end of a curl a bucket's hinge met the friction of its edge
  scraping the floor it had just cut: the actuator's droop estimate grew and it swung 2
  degrees past its target (hence the clearance a moving tool cuts under what is in the
  ground). A boom told to lift a bucket that is held in the ground must not be told to hold
  with it: a drive pulling back along the way is left going.

### Vehicles (2026-12-05; the wheel model of step 1, 2026-12-04)

A vehicle is a component on an entity with a `body`, document data like the joint:
`{"type": "vehicle", "wheels": [...]}`; the entity's shape or model is its chassis. A wheel is
data: its `position` in the entity's own frame, `radius_m`, `suspension_m` (the spring's rest
length), `stiffness` (newtons per kilogram of body per metre of compression), `damping` (per
metre per second), `friction_slip` (unread since step 2), `drive` and `steer` and, since step 1 of
`design/vehicle-dynamics.md`, the strut's own numbers (`spring_n_per_m`, `bump_n_s_per_m`,
`rebound_n_s_per_m`, `travel_m`, `bump_stop_m`) and the tyre (`wheel_mass_kg`, `tyre_pressure_kpa`,
`tyre_width_m`, `tyre_sidewall_m`, `tyre_damping_n_s_per_m`), each left out as today's. The
vehicle has `max_steer_deg`, `engine_force_n`, `brake_force_n`, `rolling_resistance`, `drag`,
`wheel_substeps` (1 to 32, 8) and `anti_roll` (bars, each two wheels and `n_per_m`); since
step 2 the tyre's grip (`peak_friction`, `load_sensitivity`, `reference_load_n`,
`cornering_stiffness_n_per_rad`, `slip_stiffness`, `relaxation_length_m`, `lateral_shape`,
`lateral_curvature`, `longitudinal_shape`, `longitudinal_curvature`), any wheel's, with a
tyre or without; since step 3 a `drivetrain` block (an engine with its torque curve, a clutch,
a gearbox and the differentials of the axles and between them) and a `brakes` block (a brake
torque per wheel, the front's share, a handbrake, and a parking brake since 2026-12-22:
`parking_brake`, true unless written off, on from the tick the last driver leaves a vehicle
that stands still and holding it where it is until a driver gives throttle or works the
handbrake or `vehicle.park` lets it go; `design/vehicle-dynamics.md`, *The parking brake*),
each left out: without them the wheels with
`drive` true are pushed by the engine force and the brake is a force, as before, and every
such world keeps its hash (`design/vehicle-dynamics.md`, *Step 3*). `friction_slip` is no longer read (the tyre's peak friction is
`peak_friction`, times its load): it is kept so that a world written before still opens.
`vehicle.add`, `vehicle.set` and `vehicle.remove` edit the document (and the running world, from
the next tick); `vehicle.inspect` reads what the last step left; `sim.state` lists the
`vehicles`. Driving is input: `sim.input {entity, throttle, steer, brake}` names the vehicle
itself, with a drivetrain `handbrake`, `clutch`, `gear_up`, `gear_down` and `diff_lock` beside
them: off they are nothing, on they are refused, by name, where there is nothing to act on.

- **The wheel model.** Our own, in `gamecraft-sim`'s `vehicle_dynamics` module: no library type
  in it, the body still the library's. One per vehicle, made by the adapter at the first
  take-over and again when the body or the component changes. A wheel is cast from its position
  along the entity's -y: without tyre fields a ray of the rest length plus the radius, today's
  wheel, whose sag is read from the ground each tick; with them a cylinder of the tyre's width,
  which rides a kerb's edge instead of dropping into a crack. The hit is a plane for the whole
  tick. Per wheel a spring (`stiffness x compression`, per kilogram of the body unless the
  spring's own number is given: every vehicle sags `g / (wheels x stiffness)`), a damper with a
  rate each way, travel limits, a progressive bump stop over the last 5 cm, the anti-roll bar's
  share, the wheel's own mass and, with a tyre, the tyre as a spring of air in series (its
  stiffness from the pressure and its patch, the rim a stiff stop, a counter of rim strikes).
  The wheels are stepped `wheel_substeps` times in the tick together with a copy of the chassis,
  dampers, stops and rims linearly implicit, the springs symplectic; the mean force and torque
  are held on the library's body over its next step. The library's ray-cast vehicle controller,
  its `WheelTuning`, the gravity kick of the old adapter and the caps of 2000 and 100 were
  retired with it. The axle is the entity's +x, so a wheel rolls towards the facing (-z) and a
  positive steer turns left, as a positive yaw. The casts leave the chassis's own collider out,
  and nothing of a body that is down (2026-12-31: the capsule of a character that is down is
  under the tyre, not a kerb; a wheel that read its top, 0.6 m up, as the ground rolled a
  car onto its roof; `death.md`, *A body that is down and a vehicle*). A body on its feet
  is met by the casts and by the hull as it was.
- **The order of a tick.** The library's step of the tick first; then the wheels of every
  vehicle, in id order: each cast meets the world as the step left it, the model steps, and
  what it gives moves the body in the next step. f64, on no thread: the same bits natively and
  in wasm.
- **The landing.** The library's body and the copy are stepped under the same mean force. Where
  they part (bounded: 1 cm and 0.01 rad) the difference is lent to the body as an impulse for
  that one step and taken off after it, so a landing ends where the wheels say and nothing else
  sees it.
- **The tyre forces, from slip (2026-12-04, step 2 of `vehicle-dynamics.md`).** Each wheel
  keeps its spin (rad/s), stepped in the substeps from the engine's torque, the brake's and
  the tyre's force on its moment arm, and a stored slip, lengthways and sideways: the slip
  velocity wound into a spring over the tyre's relaxation length and relaxed as the tyre rolls,
  so the force builds up over the first part of a metre and a standing car holds. From them
  the slip ratio (the rim's speed over the contact's) and the slip angle; the lengthways and
  the sideways force are the Magic Formula of the literature at the stored slip, each a curve
  of the load (peak `peak_friction x load`, less `load_sensitivity` for each unit the load is
  over `reference_load_n`; slope `slip_stiffness x load` and `cornering_stiffness_n_per_rad`,
  greatest at the reference load), blended towards the curve at the slip of the moment when
  the contact slides, scaled onto the friction ellipse when both ask more than the peak, damped
  with the slip velocity while they adhere, and applied at the contact point. The load is the
  tyre's force, the tyre's deflection under it (step 1). On a surface the whole curve is
  times the share of its grip the surface leaves: the world's `surfaces` by the name of the
  material under the wheel (the entity's `material`, else the ground's), the engine's table
  for asphalt, concrete, gravel, grass, mud, sand, snow and ice, a material of neither
  leaving the whole; under rain `1 - 0.3 rain` of it, read from the environment each tick.
  The library's grip, the side friction stiffness, the roll influence and the halved forward
  impulse are retired; `friction_slip` is kept as data so that old worlds open, and is no
  longer read.
- **Rolling resistance and drag.** `rolling_resistance x m g` along the facing while a wheel is
  on the ground (the vehicle's own, or the mean over the wheels on the ground of what the
  `surfaces` under them name), and `drag x speed^2` against the motion, as one impulse each tick at the centre
  of mass, never more than what stops that motion. The steady speed is `sqrt((F - c m g) / drag)`:
  9.78 m/s for 4000 N, 0.015, 1200 kg and 40.
- **Soft ground: sinkage, ruts and the rut's resistance (2026-12-06, step 4 of
  `vehicle-dynamics.md`).** Where the surface under a wheel is soft (the world's `surfaces` with
  a `soft` block), each tick the casts hand the wheel model the cell of the deformation layer
  the wheel's mount is over and how deep the layer has it. The model sinks the wheel by Bekker's
  relation under what its strut gives (a round or a flattened tyre, at most its radius), lowers
  the plane it stands on by it, caps its grip by the soil's shear strength and shears the soil
  where it gives way before the rubber does, and answers with the rut under each wheel, the
  pressure and the depth the layer is to be pressed to. The work of a rut is a force on a wheel
  that rolls over fresh ground: the adapter gives it as one impulse at the centre of mass
  (`compact`), against the way the body rolls as the step left it and never more than what stops
  it, and scales what the wheels read to what was applied. The layer (`gamecraft_sim::Ruts`:
  cells of 0.25 m, at most 65 536, the cell stood in longest ago making room, each springing back
  at its ground's rate and kept by a wheel that stands in it) is the simulation's, hashed under
  a mark of its own while it has cells; `Sim::into_world` writes it into the document's
  `deformation`, each cell with how fast it springs back where that is not the engine's mud's
  (since 2026-12-21), and a run starts from what the document has. A body on soft ground is not held
  at rest for `SOFT_SETTLE_TICKS` (120) after one of its wheels sank further, so that it finds
  its rest in the rut first. On firm ground none of this runs: no cast, no hash and no bit
  moved.
- **Awake, and still at rest.** A body on its springs is held up by a force every tick; asleep,
  it would not be stepped until something touched it, so a vehicle is kept awake while a wheel
  touches anything or its input asks something, until it has rested for half a second: then it
  may sleep, and is woken by whatever would move it (*Bodies that rest*, 2026-12-22). What the wheels give never cancels gravity to
  the last bit, so a body stepped forever crept at under a nanometre a second and its state
  never held still. A vehicle that stands on all its wheels and is still before the step, after
  it and after what the step gave it (under a micrometre a second, 1e-5 rad/s) is put back where
  the step found it, to the bit: the physics' state of a settled car is bit-identical 600 ticks
  on, on the flat with its brakes on or off. A push, a touch, the engine and the brakes are
  thousands of times over those bounds. The slip of a contact that moves under a tenth of a
  micrometre a second is taken as none (`SLIP_VELOCITY_STILL_MPS`): at a standstill the stored
  slip has nothing to relax it, and the round-off of a tick would wind the tyres up otherwise.
  On a slope the hold catches the car on most ticks, not all, and it creeps by some hundredths
  of a micrometre a second (a micrometre in five seconds: the oracle says so); why not on
  every tick is not yet found.
- **A change while playing.** Any edit while playing makes the body again at rest where it
  stands. How far each wheel's spring has compressed, how fast, its rim strikes and how far it
  rolled, its spin and its stored slip wait for the vehicle made on the new body when it has as
  many wheels, so a tyre's `tyre_pressure_kpa` changes while the car is driven without a jolt. A spring, a damper or a
  wheel mass too strong for what it acts on at the vehicle's `wheel_substeps` is refused by
  name with the way out, the least mass or the least substeps; a steering too light for the
  aligning moment of its tyres is refused the same way, naming `steering.inertia_kg_m2` with
  the least that stands (vehicle dynamics step 8, `vehicle-dynamics.md`); while playing that is
  a problem sentence in `problems`, and the body goes on without wheels until the vehicle is
  set right.
- **The hash.** A vehicle is text of the document and moves through its body's pose; its input is
  hashed under a mark of its own, only while a vehicle has one, and what its wheels keep (the
  substeps, each spring's compression and rate, the rim strikes, each wheel's spin and stored
  slip since step 2, the angle of a `steering` block's wheels and, since vehicle dynamics
  step 8, how fast they turn, only while they do, and since step 4 a wheel's sinkage, its rut
  cell, the fresh ground left in it and its load, under a mark of their own and only while a
  wheel sank, the deformation layer under its own while it has cells) under the body's, so a
  world without vehicles or on firm
  ground hashes as before: every
  pinned hash stayed when the vehicles came; when step 1 came the two vehicle scenes moved, and
  when step 2 came the four with a car (`vehicles-straight-turn-stop`, `vehicle-seats`,
  `vehicle-suspension-drop`, `vehicle-slope`), re-pinned in the same change (`decisions.md`).
  The scenes `vehicles-straight-turn-stop` and `vehicle-suspension-drop` of `gamecraft-wasmcheck`
  (a car settling, driving straight, turning at half lock, its lock narrowed with `vehicle.set`
  while it plays, braking to a standstill, its vehicle taken off; and a car on tyres landing,
  taking a quarter of the pressure while it stands, dropping onto its rims, getting the pressure
  back, taking a strip at speed, turning and braking) are the oracle that vehicles give the same
  bits natively and in wasm.
- **What is read back.** `vehicle.inspect` and `sim.state`: `speed_mps` along the facing
  (negative in reverse), `yaw_rate_dps`, `sleeping`, `substeps`, `problem` (why the wheels were
  not stepped in a tick, null), `input`, and each wheel's `cast` (`ray` or `cylinder`),
  `contact`, `on` (the entity it stands on, null for the terrain), `point`, `normal`,
  `suspension_m` (the rest length less the compression), `compression_m`, `rate_mps`,
  `steer_deg`, `force_n` with the spring's, the stop's, the bar's and the damper's share of it,
  `slip_mps` (sideways along the axle), `spin_deg`, `skid` (the share of its grip it kept), the
  impulses of the last step along the rolling direction and along the axle, and since step 2
  `spin_rad_s`, `slip_ratio` (0 rolling, negative under the brakes, positive in a wheelspin),
  `slip_angle_deg` (negative in a turn to the left), `longitudinal_force_n` and
  `lateral_force_n` (the tyre's forces of the last step, positive forward and to the left; a
  wheel without tyre fields has a grip all the same, on its spring's load), `surface` (the
  material under it, null where none is named) and `grip` (the share of its grip that surface
  leaves it, the rain included); and for a tyre its
  `tyre_deflection_m`, `tyre_pressure_kpa`, `tyre_stiffness_n_per_m`, `rim_strikes` and `on_rim`.
- **Closed forms, as tests.** The sag; the speed after a second (`v_inf tanh(drag v_inf t / (m +
  112 kg))`, the spin of four 35 kg wheels included, within 10 %) and the steady speed (within
  5 %); `a = F / (m + the wheels' spin)` without resistance; the bicycle radius `L / tan(steer)`
  at 5 m/s and 20 degrees (within 12 %); the braking distance `m v^2 / (2 F)` within a tick's
  travel (with the wheels' spin when they roll); and the oracles of step 2 (`gamecraft-sim`'s
  `tyre_grip` tests and the module's `grip_tests`): the curve by hand and its slope, the ellipse
  scaled, a steady turn whose sideways forces are `m v (turning rate)` within 5 % and whose slip
  angles give the steering angle as the bicycle model says, a locked stop at `v^2 m / (2 F)`
  within 5 % at 0.63 of the peak, a car that holds to the bit at rest and within a micrometre
  on a hill until let go, wheelspin read as a slip ratio, two runs equal; a change while playing equal to the whole take-over, to the bit;
  two runs equal; and the oracles of `vehicle-dynamics.md`, *Step 1*: the quarter car's two
  frequencies, its decay, the pressure model, a drop bounded and at rest in two seconds, the
  rim at a quarter of the pressure, a bump softer on soft tyres, a state at rest that holds
  still.
- **What a tyre's grip does to a car.** It holds up to about `peak_friction g` sideways, the
  friction ellipse sharing it with a brake or an engine that asks at the same time, and slides
  past that at 0.63 of its peak (the curve at a slip of 1). The default brakes, 10 kN over four
  wheels, are more than the rear tyres' peak under braking's nose dive: full brake locks the
  rear, and the car stops a third longer than `v^2 m / (2 F)` (the oracle in `gamecraft-sim`'s
  `tyre_grip` tests); a brake of 40 kN locks all four within a quarter of a second. Brakes
  sized and proportioned for the tyre are a decision still open (`decisions.md`). On ice
  (a tenth of its grip) the same locked stop is 8.5 times longer, and a wheel spun on ice
  reads a slip ratio near one; asphalt under full rain stops 1.4 times longer. A wheel the
  handbrake holds slides as a whole (vehicle dynamics step 8, `vehicle-dynamics.md`): its
  sideways force is the sliding friction along the way its contact slides, not the ellipse's
  share, so a car at speed with the handbrake and the steering swings its tail: at 15 m/s
  with the wheel at a third it leads the same turn without by more than 60° within two
  seconds, its rear wheels at full longitudinal slip from the first ticks
  (`gamecraft-sim`, `tests/it/drivetrain.rs`; `design/vehicle-dynamics.md`, *Step 8*).
  A wheel the service brakes lock keeps the ellipse's share, as before.
- **Validation.** The entity needs a `body`; 1 to 32 wheels; `radius_m` and `suspension_m` 0.01
  to 50; `stiffness` above 0 to 10000; `damping` 0 to 500; `friction_slip` above 0.1 to 100
  (kept, unread); `peak_friction` 0.01 to 5 (1), `load_sensitivity` 0 to 1 (0.1),
  `reference_load_n` 100 to 1e6 N (4000), `cornering_stiffness_n_per_rad` 100 to 1e7 (46000),
  `slip_stiffness` 0.1 to 500 (20), `relaxation_length_m` 0.01 to 5 m (0.2), `lateral_shape`
  and `longitudinal_shape` 1 to 2 (1.3 and 1.65), `lateral_curvature` and
  `longitudinal_curvature` -5 to 0.9 (0), `pneumatic_trail_m` 0 to 5 m (0.08 of the wheel's
  radius); the `steering` block's `inertia_kg_m2` 0.05 to 1000 (4.29) and `damping_nm_s` 0 to
  1e5 (200);
  `max_steer_deg` 0 to 90; the forces 0 to 1e8 N; `rolling_resistance` 0 to 1; `drag` 0 to 1e4;
  `wheel_substeps` 1 to 32; a spring above 0 and at most 1e8 N/m, the dampers 0 to 1e6 N·s/m,
  the travel above 0 and at most 50 m, the bump stop above 0 and within the travel, a wheel 1 to 2000 kg, a tyre 0 to 1500 kPa, 0.05 to 2 m wide, a sidewall of 0.02 to
  1 m below the radius, 0 to 5000 N·s/m; a bar joins two different wheels that are on no other
  bar, 0 to 1e8 N/m. Each refused by name (a wheel's as `vehicle.wheels[i].field`, a bar's as
  `vehicle.anti_roll[i].field`) with the nearest valid value; the adapter checks the same at its
  fence, and the fence the grip's springs too: a stored slip too stiff for the wheel's spin or
  for a corner at the vehicle's `wheel_substeps` is refused naming `slip_stiffness` or
  `cornering_stiffness_n_per_rad` with the most it takes, or the substeps; the least wheel mass
  a strut needs counts the tyre's stored slip on the wheel's spin (a share of 0.8 of its mass
  over the radius squared is the spin's inertia). The stiffness and the damping were capped at 2000 and 100, where the impulse scheme
  rang: the substep of the wheel model is what holds now. A body lost takes its vehicle and its
  input along; an entity that goes takes its vehicle along.
- **Decision: the input by the vehicle's id.** `sim.input` names the vehicle itself. It is the
  simplest that keeps driving data (rule 5) and needs no seat; a character given `throttle`,
  `steer` or `brake`, or a vehicle given a character's field, is refused saying which is whose.
  Seats came in the next step (*Seats*): a character in a driver's seat takes the three beside
  its own fields, and the vehicle's own input stays as it was.
- **A slope (2026-12-05).** The closed form of what the oracle car climbs, from a standing
  start at full throttle on a ramp of `theta`. Along the ramp the engine's force `F` pushes,
  cut to what the tyres of the driven wheels hold: since step 2 a driven tyre holds its peak,
  `mu N`, `mu` its peak friction at the load (about 1.03 under a rear wheel of the default car,
  a little less under more) and `N` its load (`force_n`: the static load at a standing start);
  until step 2 the grip kept from the library's controller held `2 mu N` with `mu` 10.5, the
  halved forward impulse of `FORWARD_SHARE` made whole again; on the ramp the rear axle carries
  `m g (cos theta / 2 + sin theta h / L)`, the centre of mass `h` over the contact points
  and `L` the axle base. What holds the car is the share of its weight along the ramp,
  `m g sin theta`, and the rolling resistance `c m g` (the weight, in this model, not the
  load on the slope); the drag is nothing at a standing start. So it climbs while

  ```text
      min(F, mu m g (cos theta / 2 + sin theta h / L))  >  m g (sin theta + c)
  ```

  Two roots come out and the limit is the smaller: the engine's force gives `sin theta = F /
  (m g) - c`, the grip gives `acos(c / r) + phi` with `r = sqrt(mu^2 + (2 mu h / L - 1)^2)`
  and `phi = atan2(2 mu h / L - 1, mu)`, which with the default tyre's peak of about 1.03 is
  61 degrees (the tyres hold 6 kN against the engine's 4 kN at a standing start), and until
  step 2, with the grip of 10.5, lay past the vertical (115 degrees). The limit of the oracle
  car is the engine's root either way, 18.95 degrees (`sin theta` = 4000 / (1200 x 9.81) -
  0.015 = 0.32479); a probe of the scene on the wheel model of step 1 agreed to the half
  degree (it moved 4.6 m up an 18.5-degree ramp in twelve seconds and stood on one of 19.0),
  as the controller's did; the probe was not run again on the tyres of step 2, whose grip is
  no tighter at a standing start. The scenario `vehicle-slope` of `gamecraft-wasmcheck` plays the car twice on a
  terrain ramp cut on a 2 m grid, facing up it, held on its brakes for a second (under the
  brakes it creeps a few centimetres while the springs settle) and then at full throttle for
  twelve: on 12 degrees it reaches the plateau at the top (its base 4 m past the edge at
  tick 600; on the wheel model within the twelve seconds up to 14 degrees) and rests on it;
  on 25 degrees it never comes within 4 m of the edge and slides back to the foot. Each
  reading is asserted, each checkpoint pinned natively and compared in wasm; the pins moved
  once, when the scene came onto the wheel model (`decisions.md`).
- **The model of a vehicle (2026-12-05).** The vehicle models are the game's; what the engine
  asks of the file, whatever tool made it, is a few names, as M6 asks a skeleton's:
  - **Wheels.** Wheel `i` of the component's `wheels` (from 0, in the document's order) is
    the node `wheel_<i>`: the wheel proper, its origin at the wheel's centre (where the
    component has the wheel at rest: under its `position` by the spring's rest length) and
    its axle along the vehicle's own x, as the component's wheel hangs on that axle. The
    picture turns it by the wheel's steer and spins it by its rolling (`vehicle.inspect`'s
    `steer_deg` and `spin_deg`). What the wheel hangs in, a steering knuckle or the lower
    end of a spring, is `hub_<i>`: a node at the same origin (under `wheel_<i>` or beside
    it), turned by the steer and never spun. A hub is optional: a wheel without one steers
    and spins as one. Everything under either node goes with it, at any depth, parts with
    levels of detail of their own included (`rim_0` over `rim_0_LOD0..2`); a part under both
    goes with the nearer. Either may be there as its levels alone (`wheel_0_LOD0..2`). A wheel
    without its node is drawn as a plain wheel of the component
    wheel's radius (the width is the picture's: a share of the radius, since the component
    has no width).
  - **Seats and cameras** are sockets, in the notation every model uses for them
    (`attachments.md`): the seat `id` is `socket_seat_<id>`, where a seated character's base
    sits, its turn the seat's facing; the eye of its camera is `socket_camera_<id>`. A camera
    socket is optional (a seat's camera is otherwise the component's own point).
  - **Collision shapes** are their own nodes, as for every model with the `mesh` collider:
    `chassis_collider`, `turret_collider`, ... (`*_collider` or `*-collider`, in any case).
    Without any, the vehicle's body collides as the model's bounding box.
  - **Checked at import.** `model.check {path, vehicle}` and `asset.import {..., vehicle}`
    take the `vehicle` component the model is for (only its wheels and its seats' ids are
    read) and check the file against it: a wheel without its node and a seat without its
    socket are problems, in a sentence that names the file, the node and the fix; a node or
    socket that looks like one and is none (`wheel_fl`, `Wheel_1`, `wheel_4` for four wheels,
    `socket_seat_gunner` when nobody sits there) is a problem naming the nearest valid name
    (`wheel_0`, `wheel_1`, `wheel_3`, `socket_seat_driver`); a missing hub, a missing camera
    socket and a model without collision nodes are notes. A node with a mesh under a wheel or
    a hub that is not drawn with it is a problem too, named with the reason: it hangs under one
    level of detail and is drawn at none, its mesh has no triangle, or it is bound to a skin. With `model.check` the verdict is
    `drawn_with_problems` while there is any problem. A model without the vehicle's nodes is
    still a model: never refused for it, imported as it is, and drawn with cylinders for
    wheels. The report's `vehicle` lists what was found, wheel by wheel and seat by seat.
  - **Later.** Road wheels and sprockets of tracks, a turret and a gun's cradle, doors and
    hatches get their names when the simulation moves them (`roadmap.md`, M4 step 8).
- **Wheels drawn (2026-12-05).** `gamecraft-render` draws the wheels of every vehicle of
  the world: before, a vehicle was its box. What the simulation says of each wheel
  (`vehicle.inspect`: `suspension_m`, `steer_deg`, `spin_deg`) is handed to the renderer by
  the host with every frame and picture (`WorldRenderer::set_wheels`, as `set_bodies` and
  `set_hands` are; `RenderRequest.wheels` carries the simulation's `WheelState`s): the
  wheel's centre is under its `position` by the length of its spring, it is turned by its
  steer about the entity's up (a positive steer turns left, as a yaw) and spun about its
  axle by the distance it rolled (forward rolling turns the top of the wheel forward). A
  vehicle the simulation says nothing of, and a wheel beyond what it says, is drawn as the
  document has it: at rest, straight, unrolled. Nothing is rebuilt for a pose of a wheel:
  the wheels' items follow between syncs, as a cable's ends do. `crate::wheels` is the
  GPU-free half (the frames, with their tests); a wheel that has no node of its own is
  [`crate::mesh::wheel`]: a tyre three fifths of its radius wide, a dark well, five spokes
  and a hub cap, one item for all such wheels of the world. The wheel and hub nodes of a
  vehicle's model are moved in the entity's own row, as a clip moves a door's node, with
  everything under them (since 2026-12-23: before, an item of its own drew the first node of
   the name and what hung beside it was drawn by nothing, `decisions.md`), so nothing is drawn
   twice, a wheel is at the level of detail of its vehicle, and at rest the picture is the
   plain model's. A part is written to the renderer only where its place changed since the
   time before (since 2026-12-26: before, every frame put the parts back at the file's rest and
   wrote them where they were, moved or not, `decisions.md`), so a parked vehicle's wheels
   cost a frame nothing. A model that was resident before its entity became a vehicle is read again with
  the nodes as parts. The wheels are not merged into the far levels: far away, a vehicle
  with a shape is its box and one with a model rests on the wheels its file has. Proven by
  `gamecraft-render`'s `tests/wheels.rs` on a GPU (steered, spun by a spoke's share and half
  of one, sunk under the ground, restored; a model's nodes at rest and steered), with the
  pictures in `out/render-wheels*.png`.
- **Open.** Two vehicles on one
  another's wheels are untested (the casts see the other chassis, a dynamic body, and the
  library resolves against it). The steering's moment comes from the pneumatic trail only:
  a steering axis that leans (caster) and its mechanical trail, the steering column and its
  ratio are not modelled (`vehicle-dynamics.md`, *Step 8*). A vehicle on a character's capsule pushes it as a body does.
  No nav mesh for vehicles (`decisions.md`, *Seats*).

### Vehicle damage (2026-12-08)

A vehicle takes hits by zone: the `vehicle` component lists `zones: [{name, wheel | box: {at,
size} | node, on?, opens?, part?, armour_mm?, faces_mm?, ricochet_deg?, health?,
torque_at_health?, puncture_below?, leak_kpa_per_s?, capacity_l?, leak_l_per_s?, health_now?,
fuel_l?, tyre_pressure_kpa?}]`,
at most 32, in the entity's own frame (the format is `control-protocol.md`, `vehicle.add`). A
zone is a wheel's tyre (`wheel`: its place in `wheels`, a cylinder of the wheel's radius about
its axle, standing where the component hangs it at rest), `box` {at, size} (a box, metres
before the entity's scale, as its `shape`) or `node` (a named node of the entity's model,
`engine` or `engine_collider` where it follows the convention of its collision nodes: the box
the host measured around its triangles, [`NodePart`], placed as the model is; a node the asset
does not have gives no shape to meet), exactly one of the three. Its `name` is how the events
and `vehicle.repair` name it.
`part` says what it is for: `engine`, `fuel` or `crew` (a pack may name its own, understood no
further): the engine gives no torque at no health, a tank at no health leaks `leak_l_per_s`
(0.1 l/s) of the `capacity_l` litres it starts full with, and a round that goes through the
cabin goes on into it; a zone with a `wheel` is a tyre whatever its `part`.

- **Meeting a zone.** A vehicle with zones is no wall to a round: the chassis is left out of
  what a round meets (`combat::Field::zoned`), and the round meets the zones instead, the
  nearest face first, as it meets surfaces ([`penetrate::segment`]): each face it enters. The
  face it leaves a hollow zone (`crew`, or an opening, `opens`) through is no meeting: a round
  inside the cabin pays nothing to get out, and goes on from just inside the wall it came in
  by (the same face is not met twice). Where there is no zone the round passes, out of the far side or into
  whatever is behind. Inside the cabin it meets the seated characters as it meets any body
  (their hit zones, or a body without zones). A round that starts inside a zone (a muzzle in
  the cabin) pays nothing to enter.
  Zones may touch or share a face: a round that leaves one through the face it shares with
  another is not inside that one yet, and meets it there as it would a millimetre on; so is an
  armoured zone flush with the face of a hollow one around it, whichever is first in the list
  (`vehicle_damage::next`).
- **A zone under a mount's node (2026-12-26).** `on` hangs a box or a node zone under the node
  of a seat's mount it names, the `ring` or the `cradle` ([`RingMount`], *A ring mount*): the
  zone's shape is as the model rests, and it turns as that node does while the mount is served.
  The ring carries it with its bearing about its axis ([`RingMount::on_ring`]), and under the
  `cradle` the elevation raises it about the trunnion first ([`RingMount::carried`], the
  products of `muzzle_at`); then the entity's own orientation and position place it, so the
  vehicle's pitch and roll are in it. A gunner's shield on the ring's pintle hangs under `ring`
  and does not tip with the gun; the gun's receiver hangs under `cradle`. The mount stands
  where the last step left it (`mounts.rs`), and a round flies after the vehicles moved and
  the mounts turned (`Sim::step`): it meets the zone where the picture drew its node that
  tick, the face's armour read in the zone's own frame as it rests ([`vehicle_damage::meet`]).
  One node of one mount of the vehicle, never with `wheel`: refused naming
  `vehicle.zones[i].on` with the nodes the mounts name, without any mount, or where two seats'
  mounts name the same node; and a change that leaves a zone under a node no mount names (a
  mount taken away by `vehicle.set`) is refused, so the running world keeps it. A document
  that slipped through meets the zone at its rest, as the hull's (`vehicle_damage::turned_of`
  gives nothing). A zone without `on` is the hull's and every path of it is the old one, to
  the bit: no pinned hash moves. `vehicle.inspect` and `sim.state` show `on` where it is set.
- **An opening in a wall (2026-12-27).** `opens` makes a box or a node zone an opening in the
  wall of the zone it names, one other zone of the vehicle: a windscreen in a cab's wall, a
  port in a gun shield. Where a round crosses a face of that wall at a point that lies in the
  opening, the wall's armour is not paid and the opening's own is, once, whichever way the
  round goes, in or from inside out ([`vehicle_damage::in_opening`], `next`, `meet`). Two
  things must hold where the round crosses the face. The point lies in the opening: the
  opening's box is on the normal of the face through that point, within
  [`vehicle_damage::OPENING_IN_WALL_M`] (5 cm) of the face on either side, so the opening may
  be flush with the wall, a hair proud of it or sunk in it, as a windscreen is set in a frame
  within the thickness of a vehicle's wall. And the round's own line meets the opening's box
  within the wall: from that point, forward or back, no further along its path than the slant
  makes of `OPENING_IN_WALL_M`, that is `OPENING_IN_WALL_M / cos(angle)` (review of
  2026-12-27). The footprint alone was not enough: a slanted round that crossed the face
  within it and passed the sunk glass beside its edge went in for nothing, free armour for
  every slanted round, a slit round every windscreen; and where a pane reached to the edge of
  the cab, the strip of the side wall beside its thickness was a hole for a round from the
  side. Both pay the wall now, once. The line alone is not enough either: a round that leaves
  a pane standing proud of the wall through its side crosses the wall's plane beside the pane,
  where the wall is whole, and pays it. Further than a hand's width from the face an opening
  is a sheet standing before the wall or inside the zone, not an opening in it.
  The face is crossed for nothing: a `vehicle_hit` with `outcome` `through` and a `damage` of
  0, nothing turned, nothing lost, and what is behind takes what the round has left. An
  opening is hollow whatever its `part`: the round that goes through it goes on into the zone
  with the share of its energy the opening's armour left, turned by the seeded cone as any
  armour turns it, and the wall it then leaves the zone through is no meeting, as the cabin's
  way out. An opening wins a face it shares with its wall, so a pane flush with the wall is
  met first (`next`). An opening that is disabled, shot out, keeps its place as a hole: a
  round through it pays nothing, and nothing of the wall, and a light round that glass stops
  goes through the hole; `vehicle.repair` puts the glass back. Outside the opening the wall is
  what it was, right up to its edge: a round that crosses the face 2 mm beside a pane pays the
  wall, 2 mm within it the pane alone. A round that enters a pane sunk in the wall aslant and
  leaves it through its side into the zone has paid the pane once, along its path through the
  glass, and nothing of the wall, which it crossed within the opening. A sunk pane passed
  aslant: the round crosses the face 8 mm within the glass's footprint and passes the glass
  3 mm beside its edge, and pays the wall once, along its slanted path (17 / cos 20 mm), the
  glass untouched; from inside out the same line is the cabin's way out, and pays nothing, as
  any way out of the cabin does. A pane that reaches to the cab's side: the strip of the side
  wall behind its thickness is paid once by a round from the side, the glass untouched, with
  the pane shot out and repaired alike; a round from the side through the glass's thickness
  itself meets the glass first, on the face it shares with the side wall (an opening wins a
  face it shares with its wall), and pays it along its thickness, once, the wall behind being
  crossed in the opening. A round that enters a pane standing proud of the wall aslant,
  leaves it through its side before the wall's plane and crosses that plane beside the pane
  pays the pane and then the wall, which is whole there. The wall is met where a mount turned it when both hang under its node (`on`).
  Refused, naming `vehicle.zones[i].opens` and the names there are: on a tyre; a name that is
  no zone of the vehicle; the zone itself; a chain, a pane in a pane or a loop of them; a tyre
  as the wall; and more than one zone of that name. A change that renames the wall or takes
  it away is refused as any invalid document is, so an opening never points at nothing. A
  vehicle without `opens` is met as before, to the bit: no pinned hash moves.
  `vehicle.inspect`, `sim.state` and `vehicle.repair` show `opens` where it is set.
- **The rule of the armour.** A round meets the armour of the face it enters: `armour_mm`
  (0), or what `faces_mm` says of that face ({front, back, right, left, top, bottom}; front is
  -z, right +x). Along its path the armour is thicker as the path is more oblique:
  `armour_mm / cos(angle)`, the cosine rule of every armour manual (a path within about 1
  degree of the surface never goes through). The round goes through what its card lets at its
  speed: `penetration_mm x (speed / penetration_ref_mps)^2`, the launcher's or its round's
  (`Launcher::penetration_mm`, `Ammo::penetration_mm`; `design/ballistics.md`, *As built:
  a round's penetration card*): a card in millimetres of rolled homogeneous armour equivalent
  at one speed, scaled by the square of the speed, the simplest published law and the one a
  card gives for free (de Marre's law of 1886, the first of them, puts the exponent on the
  speed at 1.43 for full-calibre steel shot; the square is the brief's choice, and it is the
  energy rule a material's layer follows in this design). A round without a card goes through
  no armour, but none at all. Below `ricochet_deg` (20; 0: never) between its path and the
  surface it bounces off, as off a material (`RICOCHET_RESTITUTION`, the seeded scatter), and
  flies on; else, where it does not go through, it stops there. Through, it comes out with the
  share of its energy the armour left (`(penetration - armour) / penetration`), turned by a
  seeded cone of 2 mrad per millimetre it went through (at most
  `penetrate::MAX_DEFLECTION_MRAD`), and from then on it tumbles as after any surface. What
  it left in the zone is its damage: all it had where it ends (a solid zone: the round's flight
  ends there, `hit` says the vehicle and the zone), the share the armour took where it goes on
  (the cabin, an opening): `energy x damage_per_joule`, off the zone's health.
- **What a hurt zone does** (`vehicle_damage::VehicleDamage`, kept by the entity's vehicle, not
  its body: it outlives a body made again by `vehicle.set` while the zones are the same, and
  goes with the component). A zone at no health is disabled, until `vehicle.repair` mends it:
  - a wheel's tyre is flat: it stands at `FLAT_RADIUS_SHARE` (0.75) of its radius from the next
    tick, keeps `FLAT_GRIP_SHARE` (0.6) of what the surface under it leaves of its grip, and
    drags back with `FLAT_DRAG_SHARE` (0.06, four times a tyre on tarmac) of its load, as an
    impulse at its wheel against the way the vehicle moves, never more than what stops it: a
    wheel on one side turns the vehicle to its side (a flat front-left tyre pulls it left by
    more than a metre in fifty);
  - an engine gives no torque: the throttle is not read (0 to the wheels and to the
    drivetrain), so the vehicle coasts;
  - a tank leaks `leak_l_per_s` a second; at 0 litres the engine gives no torque as well, and
    nothing more comes out.
- **Partial damage (2026-12-20).** A zone that still has health may already have lost
  something, by data of the zone (`vehicle_damage.rs`, *Wear*):
  - **An engine's torque falls with its health** where an `engine` zone has `torque_at_health`:
    1 to 16 points of `[health, torque]`, each a share 0 to 1 (of the zone's whole health, and
    of the torque the engine keeps there), the health rising with the points; between two
    points the share is linear, below the first a zone gives what it gives there, at a whole
    zone the whole torque (the curve passes through [1, 1] whether or not a point says so: a
    point at health 1 must say torque 1). The points are read in any order and kept by rising
    health. Where the engine has more than one `engine` zone with a curve, the least of them
    sets it. Without a curve nothing changes: the engine gives the whole torque until the zone
    has no health (`engine_runs` above), and a world without the field drives and hashes as
    before, to the bit. With the engine as a force the force is the throttle's share of
    `engine_force_n` times the share; with a `drivetrain` block the engine's curve is worth
    that share (`Drive::power`): the throttle's part of it is less, the engine's braking, its
    idle and its limiter are its own, so the clutch, the launch and the gearbox decide as
    ever, and the closed forms of the top speed hold with the engine's power times the share.
  - **A tyre punctures** where the zone of a wheel with a tyre has `leak_kpa_per_s` (above 0 to
    1500): below `puncture_below` (0 to 1 of its whole health; 1, any loss) its tyre loses that
    many kilopascals a second, and at none it is flat as a zone at no health is (the rule
    above: the radius, the grip, the drag), while the zone keeps its health. The tyre's spring
    follows its pressure: its stiffness is the tyre's law (*Step 1*) at the pressure it has,
    its rim's stop with it, and `vehicle.inspect` reads both on the wheel. `tyre_pressure_kpa`
    is read on the zone too. A tyre whose zone has no leak never runs out of air, and a zone
    without `wheel` cannot puncture. The tick the last of its air goes is said once, as
    `vehicle_tyre_flat` (*Events*).
  - **What a run leaves is kept in the document.** Each zone may say `health_now` (0 to its
    `health`), a tank `fuel_l` (0 to `capacity_l`) and a punctured tyre `tyre_pressure_kpa` (0
    to 1500): the simulation starts the zone there, and `sim.stop {keep: true}` writes them as
    the run left them (`Sim::into_world`), each the number the simulation kept, so a kept world
    reads back to the bit, and none of them where the zone is whole, whatever the document
    said before (`vehicle.repair` first, and nothing of the wear is left). The health of a zone
    at no health is 0, not a guess from the damage it took. A start from a document that says
    a tank is less than full counts its litres gone again from the capacity (`leaked_l`): equal
    to the last of them, not to the bit. While the world plays, `vehicle.set` that says else of
    `health_now`, `fuel_l` or `tyre_pressure_kpa` (or of the wheel's own `tyre_pressure_kpa`)
    than the document did is heard from the next tick; what it says as before stays the run's,
    and zones that are not the same as before are taken as the document says.
  - **Proven by** (`gamecraft-sim`, `tests/it/vehicle_wear.rs`; the unit tests of
    `vehicle_damage`; `gamecraft-world`'s `vehicle_wear`; the engine's `vehicle_wear`): a heavy
    round leaves an engine at more than half and less than four fifths of its health, the curve
    (nothing just above no health, 60 % at half of it) says the share of its torque, the car
    is within a tenth of the closed form's speed after a second and settles at the closed
    form's top speed for that share of its force, within five percent, and with the default
    drivetrain within three percent of `drivetrain.rs`'s closed form with the engine's power
    times the share; a zone
    hurt without a curve drives at the whole engine's top speed; a tyre under half its health
    loses 20 kPa a second to the bit until none is left, then is flat while its zone keeps its
    health, and its spring is the tyre's law at each pressure; a tyre below 80 % only leaks
    under 80 %; the same shots and drive on zones with the wear's data and without them hash
    the same while whole; a run hurt in the engine, a tyre and the tank and stopped writes
    `health_now`, `tyre_pressure_kpa` and `fuel_l` into the document, the text round-trips,
    and a new start reads the same health, litres and pressure to the bit, leaks on at the
    same rate, reaches the same speed in three seconds as the run that was not stopped (within
    two percent), starts twice to one hash, while a whole car of the same model pulls away
    more than a tenth faster;
    a repair empties the fields again; a `replace_world` saying else is heard.
    The event: a punctured tyre is said once, on the tick the closed form names (the first
    tick of the leak plus 220 kPa / 20 kPa/s, in ticks, less one: 660 ticks of leak after the
    round was booked, to the tick), with the pressure the closed form leaves the tick before
    and none on it, not again in the three seconds after, again after a repair and a second
    round on the tick the same form names from the wheel's pressure; a tyre whose zone has no
    leak is never said, killed by a round or not (`vehicle_disabled` says it, once); a kept
    world with air left is said on the tick the form names from what the document kept, and
    one kept with no air never (`gamecraft-sim`, `tests/it/vehicle_wear.rs`). The engine's
    `vehicle_wear`: a trigger on `vehicle_tyre_flat` counts it (once in the 760 ticks after the
    round, with `once: false`), a game master's trigger mends the tyre in the tick it is said, a `who`
    filter of its trigger and a `$who` in its `do` are refused by name, and the journal
    replays it all to the same hash, the rule and the mending re-derived.
- **Commands and state.** `vehicle.add` and `vehicle.set` take `zones` (null takes them away);
  `vehicle.repair {entity, zone?}` is a play command (journaled, allowed in a trigger's `do`)
  that mends one zone by name or every one: health whole again, a tank full, a punctured tyre
  inflated to its wheel's pressure and an engine's curve leaving it the whole torque. Refused,
  naming `zone` and the nearest, for a zone the vehicle does not have. `vehicle.inspect` and
  `sim.state` list `zones` (each its `name`, `part`, `wheel`, `flat`, `health`, `health_max`,
  the `torque` an `engine` zone's curve leaves it (null without a curve), and for a tank
  `fuel_l` and `leaked_l`, for a tyre that can puncture `tyre_pressure_kpa`), `engine_runs`,
  and each wheel's `flat`. The state hash
  writes what is hurt, only while anything is (`HASH_MARK_VEHICLE_DAMAGE`): a vehicle whose
  zones are whole moves as one without zones, to the bit (their state hashes differ in the
  world's own text alone, which lists the zones).
- **Events.** `vehicle_hit {projectile, shooter, target, zone, point, normal, speed_mps,
  energy_j, penetrated, damage, outcome: ricochet | stopped | through}` for every face of a
  zone a round meets, and
  `vehicle_disabled {who, target, zone}` when a zone reaches no health, after that round's
  `vehicle_hit`; a trigger waits for either (`scenario.md`). And (since 2026-12-20)
  `vehicle_tyre_flat {target, zone, wheel}` on the tick a punctured tyre's last of air goes,
  said once a running-out: not again while it stays flat, and again after `vehicle.repair`
  and a new puncture, or when a `vehicle.set` gives it air it loses again. It is the
  vehicle's doing and nobody's (`$target` the vehicle, and no `$who`: the round that opened
  the tyre may have landed long before, or in a run that was kept), and a trigger waits for
  it with `{"event": "vehicle_tyre_flat", "target"?}`. A kept world that starts with no air
  in a tyre is not said: it ran out in another run, and what it reads is `flat`. A tyre that
  went flat because its zone has no health is said by `vehicle_disabled` alone: it kept its
  air, and had none to lose.
- **Proven by.** The sim's `vehicle_damage` tests: a pistol-class round (a card of 10 mm at
  360 m/s) does not go through 10 mm at 50 m and a heavy machine gun's ball round (20 mm at
  800 m/s) does at 100 m, losing what the armour took; a round along the chassis outside every
  zone passes through the vehicle; a round at 10 degrees off the cabin's flank bounces off; a
  round through the cabin goes on into the driver seated there; a dead engine coasts to rest
  under an open throttle and drives again once repaired; a flat front-left tyre pulls the
  vehicle more than a metre left in fifty where the whole one holds its line; a dead tank
  leaks its rate, the engine stops at 0 litres, and a repair refills it; the same shots give
  the same hash and a whole-zoned vehicle drives to the same place as one without zones, to
  the bit. The unit tests of `vehicle_damage`: the card's rule at its speeds, never a number
  that is not finite, a card that fits no damage, a tank's leak, and a zone that is a named
  node of the model met where the same box is, from every side. The engine's
  `vehicle_damage` tests: the refusals by name (a field that is not a zone's with the nearest,
  a wrong shape, the document's check, a half-given card), `vehicle.inspect` and `sim.state`
  before and after, `vehicle.repair` by name and all, its refusals, a trigger on
  `vehicle_hit` and one whose `do` repairs, the journal and its replay. The `vehicle-wear`
  scene of `gamecraft-wasmcheck` (2026-12-20): an engine hurt to its curve's share and a
  tyre punctured, two seconds of driving, the run kept, the kept world started again and
  driven by its driver (seated by the document the start reads: a kept world keeps its
  seats, *Seats*) until its tyre runs out, said
  once on the tick the closed form names from the air the document kept; the kept document's
  text, every second of both runs and the readings hashed, the same bits natively and as
  wasm. An opening in a wall (`tests/it/pane_zones.rs` of the sim, and the unit sweep of
  `vehicle_damage`): a windscreen of 17 mm in the front wall of a cab of 17 mm; a heavy round
  whose card goes through 17 mm and not through 34 pays the windscreen and crosses the cab
  for nothing, from outside in and from inside out, and what is behind takes what one wall
  leaves (800 x sqrt(0.32), about 450 m/s); a light round that goes through neither stops in
  the windscreen; a windscreen shot out is a hole that a heavy and a light round go through
  for nothing, and stops the light one again once repaired; beside it the wall is paid up to
  2 mm from its edge and the pane alone is paid 2 mm within it; a pane entered aslant and
  left through its side is paid once, along 18 mm of glass, and the wall nothing; a proud
  pane's slanted round that crosses the wall beside it ends in the wall, as a wall is met; a
  pane and its wall under a ring's node turn with it and the left gun's round pays the pane
  where the ring turned it; a sunk pane passed aslant pays the wall, and from inside out is
  the cabin's way out; a pane to the cab's side pays the side wall to a round from the side,
  the glass whole, shot out and repaired alike; and over a sweep of 471 seeded rounds through
  the whole simulation, and of 3,492 seeded rays through the walk itself (three depths of the
  pane, two cards, from outside and from within), what is met is what the geometry of the two
  boxes says by hand, each zone paid at most once, never two walls and never none: a round
  that went in through the wall as through a hole and went on, having paid nothing, is
  counted, and there are 0; the rays that come within 4 mm of the pane's edge are left out as
  too close to call. The engine's
  `pane_zones`: `opens` in `zones` by `entity.add`, `vehicle.add` and `vehicle.set`, shown
  by `entity.get`, `vehicle.inspect`, `sim.state` and `vehicle.repair`; every refusal by
  name; the wall not renamed nor taken away while the world plays; the round naming the
  windscreen and then the cab with no wall paid twice; a kept world keeps `opens`.
- **Open.** Fire: a tank at no health leaks, and whether it burns is an event and a point a
  game decides (a `vehicle_disabled` is what a trigger has today). No spall behind armour, no
  overpressure, no cumulation: a shaped charge's card would be a number at one speed like any
  other, but the rule of a hollow charge is not a round's. A round's
  deflection in armour is a seeded cone, not a function of the obliquity. A vehicle without a
  dynamic body (a static
  prop with a `vehicle` component) keeps a chassis that stops rounds: the zones are met only
  of a vehicle the physics drives. An opening is a box in the wall of a box: a hollow shape
  that is not a box, a pane drawn broken once it is shot out, and armour per face of a wall
  instead of per zone wait for a pack that needs them (`decisions.md`, 2026-12-27). *(Closed
  2026-12-20: partial damage of an engine, less torque by `torque_at_health`, and of a wheel,
  a slow puncture by `puncture_below` and `leak_kpa_per_s`; and a kept world keeps
  `health_now`, `fuel_l` and `tyre_pressure_kpa`.)*

### Seats (2026-12-05)

A seat is data of the `vehicle` component: `seats: [{id, role, position, exit, yaw_deg?, door?,
weapons?, posture?, cushion?, feet?, eye?, camera?}]`, at most 16, in the entity's own frame (the format is
`control-protocol.md`, `vehicle.add`). `id` names the seat (`driver`), `role` says what it is
for (`driver`, `gunner` and `passenger` are understood, a pack may name its own; only a `driver`
drives), `position` is where a seated character's base goes, `exit` where it gets out, `yaw_deg`
its facing apart from the vehicle's, and `camera` a camera block for the one seated there
(`camera.md`, *A camera per seat*). Since 2026-12-08 `door` (true) says the seat is reached from
beside the vehicle, and since 2026-12-09 `weapons` (true) whether the one in it may use the
weapon it carries of its own (*A seat's `weapons`*, below), and
`eye` is where the seated player's eyes are, in the entity's frame: the first-person camera of
the window stands there, and so does the simulation have them (`Sim::eye`, `Sim::seat_eye`),
so every host that asks it for the eyes of the character it follows (`view.render`'s first
person) stands there too; left out, a standing eye above the seat, as before. The vehicle also says how far away a
character may get in (`enter_reach_m`, 3 m) and what the window says beside it
(`enter_prompt`).

- **Getting in and out.** `vehicle.enter {entity, vehicle, seat?}` seats a character up and on
  foot in the seat it names, or the free seat with a door nearest to it; the seat must be
  within `enter_reach_m` of the character. `vehicle.exit {entity}` puts it on the seat's
  `exit` point, or the nearest free ground beside it: rings of 0.5 m outwards from the vehicle's base through
  the exit point, 2.5 m at most, 0.5 m to either side, each point one a character stands on (a
  step of at most 0.35 m up, a drop of at most 3 m down, not inside a solid, with a way to it
  from the vehicle a slim capsule of 0.1 m clears). Both are play commands: journaled, allowed in
  a trigger's `do`, and nothing of them is a crash: every refusal is a sentence naming the seat,
  the distance or the seats that are free. The player's `interact` beside a vehicle with seats
  gets in, and gets out again while seated (since 2026-12-08 the window's `interact` is E, F
  or the pad's west button: the same key acts on foot, and beside a vehicle it gets in). Since
  2026-12-25 it reaches as `vehicle.enter` does: the nearest free seat with a door, along the
  ground, within `enter_reach_m`, and faced when that seat or the vehicle's middle is within 45
  degrees of where the character looks. Until then both were measured to the middle, so that at
  the cab of a long truck the key did nothing. The prompt is the same reach
  (`Sim::reached_prompt`): it shows when the press gets in, and not beside a full vehicle.
- **Doors and changing seats (2026-12-08).** A seat with `door` false (a gunner's on the roof)
  is not entered from beside the vehicle: the unnamed `vehicle.enter` passes it by, and naming it
  is refused with the free seats that have a door. Inside, a press of `seat_next` or
  `seat_previous` in the input of anybody seated moves the character to the next or the previous
  seat round the list, the first free one, keeping the vehicle's speed and facing the new seat's
  way; the button is hashed only while the press is on (`HASH_MARK_SEAT_BUTTONS`, only then),
  and refused for a character on foot or down, a vehicle of one seat and when every other seat
  is taken.
- **The back pedal (2026-12-08).** A seated driver may send `brake` with a negative `throttle`:
  the pedals it gets are a function of its speed alone (`PEDAL_STOP_MPS`, 0.5 m/s): above it the
  brake holds and the throttle is 0, under it the reverse throttle passes and the brake is 0.
  A forward throttle with the brake is the brake alone, however fast and whichever way it
  goes: a brake held is held, and a car asked to drive and to brake brakes. A throttle alone,
  or a brake alone, is read as before, so every input a world gave before drives as it did.
  The window's S key sends the two together (*Controls*, *Driving*).
- **A seated character.** It moves with the vehicle: its base and facing follow the seat every
  tick, after the vehicles step; it has no capsule in the physics until it stands again, so it
  never collides with its own vehicle; it cannot walk, jump or vault; a treatment it was
  applying is interrupted (`moved`). A seat that is gone, or has another id, after a
  `vehicle.set` stands the character where the seat put it last; a vehicle or a character that
  goes takes its riders off or frees its seat. The state hash carries who sits where, and what a
  driver asks, only while anybody sits (`HASH_MARK_SEATS`), so every world without seats hashes
  as before.
- **A kept world keeps its seats (2026-12-20).** Who sits where is the run's while the world
  plays, and a run kept with `sim.stop {keep: true}` writes it into the document: every
  character the run left in a seat gets `seated {vehicle, seat}` on its `character` component,
  the vehicle and the seat by id (never the seat's place in the list, which `vehicle.set` may
  change), and nothing is written where nobody sits, so a world without it is the text and the
  hash it always was. A start reads it: the character begins the run seated in that seat,
  posed by it as `vehicle.enter` poses, seen from the seat's `eye` or `cushion` and with its
  camera, and its input drives at once; it is at rest, as the vehicle is (the velocities, the
  engine's rpm and the suspension start from rest, as ever), and no `entered` event is raised,
  for nobody got in. From the start on the running document has none of it again (the seat is
  the run's), and the next keep writes it afresh. A kept seat is checked with the document: a
  vehicle that is gone, an entity that is no vehicle, a seat the vehicle has not (renamed or
  taken out under its occupant) and two characters in one seat are refused, naming
  `character.seated.vehicle` or `character.seated.seat`, the seat and the way out (take
  `seated` off the character); a character that goes frees its seat. A save slot (`save.md`)
  is a checkpoint of the running session, bodies and seats included: a save made with
  characters seated loads them seated, at the saved tick and hash, as before this change.
- **A seat's `weapons` (2026-12-09).** A seat says whether the one in it may use the weapon it
  carries of its own: `weapons`, true unless the document says else, for a driver, a passenger
  and a gunner alike. False keeps that weapon quiet from the tick the character sits there:
  its input's `fire` fires nothing (`Sim::may_use_own_weapon`, read where a shot would leave),
  `aiming` is no aim (nothing is steadied for a shot that cannot leave, and no breath is held),
  a `zero_adjust` moves no zero, and `sim.fire` is refused naming the seat. The weapon stays
  held as it was in the simulation (`weapon_down` with `by` `seat`, up the moment it stands),
  and since 2026-12-25 a picture and the window draw **nothing in the hands**: a slot's model is
  where it is stowed, a weapon mounted on the hand is left out
  (`gamecraft_automation::empty_handed`, as for hands on the vehicle; until then it was drawn
  lowered, upright before the eyes of a driver); a reload, a switch of slot and a fire mode were never a seated character's
  to begin with. Nothing of it is simulation state or an event, and nothing new is hashed:
  who sits where is hashed as before, and a seat that says nothing of `weapons` is the text it
  always was, so every hash of every world written before the field exists is as it was (the
  still world's hash is taken of the document's text: a seat that says `weapons: false` is
  another document, as after any edit). It says nothing of
  the seat's ring mount, which its gunner traverses and fires as ever (*A ring mount*): a
  gunner's own weapon is simply quiet too. It is read back by `vehicle.enter`,
  `vehicle.inspect`, `entity.get` (`seated`) and `sim.state` (`seated.weapons`), and
  `sim.input` notes when the weapon fields it gives act on nothing. Leaving the seat gives the
  weapon back: a `fire` or an `aiming` still held counts from the next tick.
- **A driver's input.** In a `driver` seat the character's `sim.input` takes `throttle`, `steer`
  and `brake`, and since vehicle dynamics step 3 the handbrake, the clutch and the gearbox's
  and the differentials' buttons, beside its own fields. Each tick the drivers of a vehicle are summed (in id order,
  each share clamped to its range) and added to the vehicle's own input, clamped again; one
  driver's throttle is bit-identical to the vehicle's own (a test). A passenger's is refused, by
  name. The three go when the character gets out, and an input of the driver's own ends an order
  that drives it (`ai.md`, *Driving*). **A driver that is down asks nothing (2026-12-28).**
  From the tick the one in a seat is down, dead or down and alive, its seat asks nothing, as
  an empty seat asks: no throttle, no steering, no brake, no handbrake, no clutch and no
  button reaches the vehicle, no actuator moves through the seat's `controls`, and a gunner's
  presses are not its mount's; the engine's drag and the ground slow the vehicle, no brake and
  no parking brake come on for it (the parking brake is for a driver who gets out of a vehicle
  that stands still). At the start of each tick the seats of the characters that are down let
  go of what they held (`Sim::seats_of_the_down_let_go`): the record becomes the released one
  (`Input::released`, every control off), and the presses made between two ticks are dropped;
  a record given while the character is down does not stay either, so who comes round again
  holds the wheel by a new input only. An order that drives ends with its reason among the
  simulation's problems (`sim.step`'s `problems`), and `ai.drive` is refused, by name, for a
  driver that is down. Found by the lying-and-rest audit of 2026-12-26 (row V4): a driver
  shot at the wheel with the throttle held drove on. A world where nobody in a seat goes down
  is not touched: its records, its orders and its hashes are as they were.
- **Events.** `entered {who, target, seat}` and `exited {who, target, seat, at}` for triggers
  (`scenario.md`): the same as the commands say.
- **Proven by.** The sim's `seats` tests: the nearest free seat and a named one, out of reach
  naming the reach, a full vehicle naming the count, the exit point and the nearest free ground
  (a box on the exit point), the driver's throttle equal to the vehicle's own to the bit, a
  passenger's refused, the hash with and without a rider, a body gone freeing its seat; since
  2026-12-08 the nearest free seat with a door and a doorless one refused from outside and
  reached from inside, the seat buttons once a press and hashed while held, the back pedal
  from 60 km/h to a stop and into reverse. The
  engine's `seats` tests: the commands' refusals by name, the state and `vehicle.inspect`, a
  trigger on `entered` and `exited`, a trigger that seats a character, the journal and its
  replay. The window's: the walking keys drive through the driving mode's layer, the view turns
  with the seat, a camera per seat; since 2026-12-08 F beside the vehicle and F, R and T inside,
  Space the handbrake, S the back pedal, and the seat's eye and the vehicle's orbit as cameras;
  since the follow-up of the same day the seat's eye in the world as the vehicle is turned, on
  foot and in a seat without one a standing body's eyes, and asking for the eye no simulation
  state; since 2026-12-09 the sim's `seat_weapons` tests: the default fires as before and is
  the same text, so the same hash, as a seat that says nothing of it, a seat with `weapons`
  false fires nothing, aims nothing and
  is refused by `sim.fire` naming the seat, its mount is fired as ever, and the weapon is back
  the tick after `vehicle.exit`; the engine's: the refusals and the fields of `entity.get`,
  `sim.state`, `vehicle.enter` and `sim.input`'s note; the world's: the field read with its
  default and written only when false; the kept seats (2026-12-20): the world's `seat_keep`
  (the field written only when given and read back; a vehicle that is gone or no vehicle, a
  seat the vehicle has not and two characters in one seat refused by name; a change that takes
  the vehicle or the seat away refused where one that leaves them is not), the sim's
  `seat_keep` (a driver and a gunner kept under way and started again in the same seats at
  tick 0, posed and seen from the seat's eye as before, at rest, no event, the running
  document without the field, the input driving at once, two starts to one hash and another
  than the same characters on foot; a run that leaves nobody seated writing no field; a
  character that joins a running world taking the seat its document names), the engine's
  `seat_keep` (`entity.get` on the kept document, the new start seated at tick 0 and driving
  at once, a save and its load, and `entity.remove` and `vehicle.set` refused by name on a
  kept document), the automation's `seat_keep` (a save slot of one host loaded by another,
  both seated at the saved tick and hash) and the kept-wear scene of `gamecraft-wasmcheck`
  (its driver seated across the keep, the same bits natively and in wasm).
  The scene `vehicle-seats` of `gamecraft-wasmcheck` (both
  getting in, three seconds of the driver's throttle at the speed the forces predict, an order
  that brings the car 50 m north within its tolerance, the driver out at its exit point) is the
  oracle that seats give the same bits natively and in wasm. Since 2026-12-28 the sim's
  `dead_driver` tests: a driver shot dead in its seat at 15 m/s with the throttle held lets go
  and its car coasts at the speed of one whose driver's record was let go, to the bit; one
  down and alive holds nothing, drives nothing of a record given while it is down, and drives
  again by a new input once a medic brings it round; an order that drives ends with its
  reason and no brake, and is refused afterwards; the same on a tracked vehicle and on the
  4x4 with its drivetrain (the engine drags, no wheel is braked, no parking brake comes on,
  a press while down is not the vehicle's); a tool's operator moves its actuator no more; a
  gunner that is down asks nothing of its mount. The engine's `seats` tests: the refusal of
  `ai.drive` by name and the reason among `sim.step`'s `problems`; its rollback tests: a
  driver that goes down inside a tick of a session of peers lets go on every peer, and the
  replay of the log ends on the same hash.
- **Sitting (2026-12-08).** A seated character is drawn sitting, a pose the engine makes from
  its skeleton (`animation.md`, *Sitting*): the hands towards the wheel in a driver's seat, on
  the thighs in any other.
- **A seat fitted to its body, and a standing occupant (2026-12-09).** A seat may say where the
  seated body's hips rest, `cushion` (the point between the hips' joints, in the entity's own
  frame, a hand over the cushion's top), and where its feet rest, `feet` (the point on the
  floor between the soles; left out, the floor at `position`'s height, ahead of the hips as far
  as the legs fold). The pose is then solved from them (`animation.md`, *Sitting*): the hips go
  on the cushion, each leg folds with the two-bone solver to its foot, knees up on a low seat,
  and the head ends where the cushion puts it, so a cab's roof the seat's numbers fit is over
  it. The cushion stands over the floor by more than 0 and at most `SEAT_CUSHION_MAX_M` (1.5 m)
  and at most `SEAT_FIT_REACH_M` (1.5 m) from `position` along the floor, the feet at most that
  from the cushion; anything else is refused naming the field. A seat may say its occupant
  stands, `posture: "stand"` (default `sit`; `decisions.md`, 2026-12-09): a gunner in a ring
  is drawn standing on the floor at `position`, with no clip walking it while the vehicle
  carries it, and has neither `cushion` nor `feet`. **What the simulation sees.** The eyes of a
  cushioned seat's occupant stand over the cushion by `seated_eye_rise` (its `eye_height_m`
  less `SEAT_HIPS_SHARE`, 0.52, of its `height_m`: a standing body's eyes less what its legs
  were), turned and moved with the vehicle (`Sim::eye`, `Sim::seat_eye`; an `eye` given wins),
  and the weapon it carries of its own fires from there (`Sim::bore`, `Sim::fitted_seat_eye`):
  that is simulation state, and only a seat with a `cushion` has it. A standing occupant's eyes
  are a standing body's over the seat's floor, where its own weapon already fired from. A seat
  without the new fields is posed, seen from and fired from as before, and the fields are
  written only when given, so no world written before them hashes otherwise. The host is told
  how to pose a body by `Sim::seat_pose` (the seat's role, whether it stands, and the cushion
  and feet in the occupant's own frame, `Seat::fit`). Proven by the world's tests (read with
  defaults, written only when given, refused by name), the sim's `seat_poses` (the eye over the
  cushion and a shot leaving from it, a standing gunner's eye at standing height over the
  floor, a plain seat as before) and the render crate's `seated` (below).
- **A clip of its own, hands on the vehicle and a steering wheel (2026-12-23).** A seat may
  name the clip of its occupant's model that poses it (`clip`), where its palms go (`hands`:
  `left` and `right`, each a point `at` in the entity's own frame with every part at rest and
  the part `on` which it is carried: `vehicle`, the default, `ring` or `cradle` of the seat's
  `mount`, or `steering_wheel`), and the steering wheel (`steering_wheel`: `at` its centre,
  `axis` out of it towards the driver, `turn_deg` its turn at full lock, 360, and the `node` of
  the model that turns). A point is at most 4 m from `position`; one on a part the seat does
  not have is refused, naming the field. `Sim::seat_place` says where the points are now, in
  the occupant's own frame. They are the picture's alone: nothing of them is simulated or
  hashed, and they are written only when given.
  `{"id": "gunner", "role": "gunner", "position": [0, 0.6, 0.4], "exit": [1.6, 0, 0.4],
  "posture": "stand", "hands": {"left": {"at": [-0.12, 1.95, -0.1], "on": "cradle"}, "right":
  {"at": [0.12, 1.95, -0.1], "on": "cradle"}}, "mount": {...}}`.
- **What the simulation uses for a standing gunner (2026-12-23).** The body the picture draws: a
  standing capsule over the floor at `position`, its height the character's, its eyes a standing
  body's. What of it is over the vehicle is hit, seen and aimed at there; what is inside is
  covered by the vehicle's own collider and armour. `clip` and `hands` do not move that body, so
  a clip that crouches or leans is drawn so and hit as standing. Proven by the sim's
  `seat_poses`: rays and a round at the legs, the chest and the head.
- **What a seated body sees, is seen from and hears from (2026-12-09).** The eyes of the one
  in a seat are one point, `Sim::eye`: the seat's `eye`, else over its `cushion` by
  `seated_eye_rise`, else a standing body's over the seat's base. Every reader of a
  character's eyes in the simulation asks it. **Perception** (`perception.rs`) measures from
  eyes to eyes and tries the lines to the other's eyes and to its chest from there; the chest
  of a seated body is as far from its eyes as a standing one's (the torso is rigid:
  `Sim::seated_body`), so a low seat hides its occupant behind a wall that leaves a standing
  body over the same base in view, and it sees nothing over that wall itself, while a high
  seat's `eye` sees over one that hides a standing body. **Cover** (`cover.rs`): `query.cover`
  hides from a threat that is an entity where its eyes are; a behaviour adds a seated enemy's
  rise to where it last knew it (`Sim::eye_rise`), and the candidate where a seated character
  sits is weighed as it sits (`CoverAsk::seated`: its seated eyes and chest), every other
  candidate as the standing body it would be there. **Sound** (`sound.rs`): a sound reaches
  the ear of a seated character at its eyes. **A behaviour** seated in a cushioned seat aims
  from the bore its round leaves from, as `Sim::bore` puts it. **Reported**: `entity.get`
  (`seated.eye_m`) and `vehicle.inspect` (the `eye_m` of a seat while it is taken) say where
  the eyes are, as `sim.state` already did of the character; `gm.sight` looks from there. A
  seat with neither an `eye` nor a `cushion` is seen from, heard from and aimed from as it
  always was, and nothing of it is hashed, so every world without them keeps every hash.
  Proven by the sim's `seat_eye_readers` (each of these, each against a wall or a bore that a
  standing body's eyes over the seat's base would get other) and the engine's `seat_eye`.
- **A body in a seat, up or down (2026-12-28).** Who goes down in a seat slumps in it: the
  body stays where the seat puts it until it is up again or something takes it out
  (`vehicle.exit`, a pack's trigger). The engine does not decide that bodies leave cars. Its
  capsule, up or down, is the seated one: upright over the seat's base, along the vehicle's
  own up, to `SEATED_CAPSULE_OVER_EYE_M` (0.2 m) over its eyes in a seat it sits in, and to its
  standing height in a seat it stands in; never longer than `SEATED_CAPSULE_MAX_HEIGHTS` (3)
  standing heights, whatever a seat's `eye` says (an `eye` at the world's edge is nonsense, and
  the body stays a body at the seat). **One place decides that a body is in a seat**
  (`seats::place_of`, `BodyPlace`), and every reader of a body asks it: what a round meets and
  the cells a round finds it by (`combat`, `cells`), `query.raycast` and `query.overlap`
  (`CharacterCapsule::met`), the zones and plates a round walks through (`zones::Frame`),
  the eye (`Sim::eye`), the chest others aim at (`Sim::aim_point`), what hears (`Field::ear`),
  a medic's reach (`treat`), a closing door (`doors`), a walker's avoidance (`avoid`) and a
  mark that stays on the body (`marks`). **The head of one that slumps is lower:** its eye is
  `SLUMPED_HEAD_DROP_M` (0.35 m) under the eyes of one that sits up in the same seat, straight
  down the seat's up; its chest `SLUMPED_CHEST_SHARE` (half) of that. A seat with an `eye` of
  its own keeps it for a living body. **What it moves.** A living body in a seat is hit as one
  that sits too: until this day it was met as a body standing on the seat, to its full height,
  and one down in a seat as a body lying on its side from the seat's base, through the wall of
  the car, most of it outside. No state hash moves: a capsule is read where a body is, not
  kept. The hashes of the pinned scenes are those they were, and a world without seats steps as
  it did to the bit. A character that goes down in a seat has no fall (`collapse::going`), as
  before: a fall begins once it is out of the seat. Proven by the sim's `slumped` tests: a
  round through the door at the height of the seated chest meets a dead driver, and the same
  round where the lying body stuck out of the car meets nobody; the eye and the chest drop and
  come back; a medic beside the car reaches the body in its seat and one standing where a body
  on its side would end does not; a living driver is hit to its crown and not over it. The
  engine's rollback test: two peers and a joiner that comes late, with a script shooting a
  driver that slumps, end on the hash of the log's replay, the round having met the body in its
  seat on each. **On foot nothing changes:** every reader gets `BodyPlace::OnFoot` there, the
  flag it always had.
- **Open.** A seated character in a seat without a `cushion` still fires what it holds from
  where it stands in the seat when its seat lets it (`weapons`): the simulation has no sitting
  body there, only the seat's base and its `eye` for a host that asks; so in a seat with an
  `eye` and no `cushion` it sees from the seat's `eye` but its own shots still leave from a
  standing body's eyes over the base, and a behaviour aims from there. What a seated body
  reaches with `interact` and what it throws are still a standing body's over the seat's base
  (its hit volume, its chest as an aim point, its eye and the reach of a medic are the seated
  body's since 2026-12-28). Carrying a body out of a car is a card of its own. A seat's `weapons` speaks only of the weapon the character
  carries of its own: a treatment, a throw and the seat's mount are not its business. No
  seat belts, no refusing to get out of a moving vehicle. A `vehicle.set` on a vehicle under way zeroes its speed (the take-over makes the
  controller again: so it was for part 1).

### A ring mount (2026-12-07)

A ring mount is the weapon a gunner traverses and fires from a seat: a ring that turns about
the vehicle's own up and a cradle on it that raises and lowers the weapon. It is data of the
seat it belongs to, `mount` (`control-protocol.md`, `vehicle.add`): `{ring, cradle, trunnion,
muzzle, launcher, ring_axis?, traverse?, elevation?, traverse_deg_s?, elevation_deg_s?}`. `ring`
and `cradle` name the nodes of the vehicle's model that turn, each with the triangles of its own
and of every node under it (what the ring's node carries beside the cradle, a shield or a
pintle, turns with the ring); `trunnion` is the cradle's pivot and `muzzle` where a round leaves
at rest, both in the entity's own frame; `ring_axis` (since 2026-12-22) is a point on the axis
the ring turns about, its x and z counting: a roof ring whose weapon stands on a pintle ahead of
the ring's centre turns about that centre, and carries the trunnion round it. Left out, the ring
turns about the vertical through the trunnion, a weapon on the ring's own axis; `launcher` is a launcher as every other is (`ballistics.md`), so its rate,
magazine, reloads, zero, dispersion and fire modes are the ones already built. `traverse` is the
sector the ring moves in, degrees `[from, to]` in the vehicle's own frame (0 forward, positive
to the left; the front arc `[-120, 120]`, the rear arc `[100, 260]`); left out, the ring goes
round. `elevation` is `[min, max]` up from level, `[-10, 60]` by default; `traverse_deg_s` 30 and
`elevation_deg_s` 20 by default (a ring turned by hand, a cradle cranked). Every fault is a
sentence naming `vehicle.seats[i].mount.<field>` and the nearest valid value.

- **The gunner's look drives it.** A character seated in a seat with a mount aims as a
  character on foot does: its `sim.input` says `yaw_deg` and `pitch_deg` in the world. Each tick,
  after the vehicles moved, the ring and the cradle turn towards that look at their rates and
  within their limits: the sight lags the mouse, by a third of a second over a quarter turn on
  a manual ring. The gunner's body turns with the ring. A look outside the sector or past the
  limits brings the target to the nearest point inside: the mount goes as far as it can.
- **`vehicle.aim`.** An agent gives the look itself: `vehicle.aim {vehicle, seat?, yaw_deg?,
  pitch_deg?, at?}` with the world look (`yaw_deg`, `pitch_deg`, as `sim.input` names them) or a
  point to look at (`at`: `[x, y, z]` or an entity, from the mount's muzzle). A look outside the
  limits changes nothing and is refused with the nearest the mount reaches, in the vehicle's own
  frame. The gunner's input is set to that look, so the mount keeps going there while the input
  says the same; a driving vehicle turns under the ring, and the ring follows the look. Nobody
  seated: refused, naming the seat.
- **Nothing is hidden.** `vehicle.inspect` and `sim.state` say of each mount its `bearing_deg`
  (the vehicle's own frame, -180 to 180), `elevation_deg`, where it is going
  (`target_bearing_deg`, `target_elevation_deg`) and its magazine; `vehicle.aim` needs no
  arithmetic of its own: `query.aim {from: <gunner>}` solves from the mount's muzzle with the
  vehicle's velocity added, and its answer is the look to give.
- **It fires through the ballistics.** `fire` held in the gunner's input fires the mount's
  launcher from its muzzle along its bore: a normal projectile, with hits, events and sounds,
  the launcher's rate, magazine and reloads (a press of `reload`, of `fire_mode`, and
  `zero_adjust` are the mount's while the gunner sits there), its dispersion from the cradle
  alone (a mount's shot is as steady as a character's standing still and aiming: `aiming`
  narrows it further), and its zero raising the bore over the look. **The vehicle's velocity is
  added to the round**, as it is to everything on the vehicle; `query.aim` solves with it. The
  gunner's own launcher stays quiet while it serves the mount (`sim.fire` on the gunner is
  refused, naming the mount). **A weapon in its hands is down while it sits there** (since
  2026-12-22): the mount is the weapon the seat's `fire` acts on, whatever the gunner holds, as
  in most engines with mounted guns; its own weapon is lowered (`weapon_down.by` `"seat"`) and
  stays in its slot, and is up again the moment it leaves the seat. `sim.state` says which
  weapon acts (`seated.active_weapon`: `"mount"`). A gunner with a body in its hands fires
  nothing, and a gunner that is down asks nothing of its mount (since 2026-12-28 its presses
  of `reload`, `fire_mode` and `zero_adjust` are not the mount's either; *Seats*). (Before
  2026-12-22 a gunner with a weapon in its hands fired neither.)
- **The recoil.** The cradle takes the kick: a mount's aim is never kicked, nothing sways, and
  **nothing of a shot moves the vehicle**: no impulse is given to its body. A mount's
  `launcher` has no `recoil`, `parts`, `ejects` or `drops` read for it: nothing is thrown.
- **The state hash.** What a mount keeps (where it stands, where it is going, its magazine, its
  settings) is in the hash from the tick its gunner first sits there, under `HASH_MARK_MOUNTS`;
  a mount left by its gunner stays where it was put. A world where nobody serves a mount hashes
  as it did before mounts existed. The scene `ring-mount` of `gamecraft-wasmcheck` (natively
  and as wasm, its hashes pinned) turns the ring by the look, refuses what is outside by name
  and hits a character 100 m ahead with a burst fired as `query.aim` says.
- **Drawn.** The picture turns the `ring` node by the bearing about the ring's axis and the
  `cradle` node by the elevation about the `trunnion`, as the simulation has them, as it turns
  the `wheel_<i>` nodes: whatever the nodes' origins, the muzzle the picture draws is the muzzle
  the round leaves. Everything under the ring's node turns with it, also a part drawn apart from
  the node's own triangles (a shield whose levels of detail hang under a node without a mesh,
  beside a `ring_LOD0` that the file puts first: before 2026-12-22 such parts were left out).
  The mount's shot shows the engine's muzzle flash (`animation.md`, *The flash*: a hot body
  with tongues of flame, not a square). A
  vehicle without a mount is drawn as before; a mount on a vehicle without a model draws
  nothing (open: a plain ring and barrel for it). The gunner's first-person camera rides the
  cradle (`camera.md`, *A gunner's camera*).

### Pick up and throw (2026-12-05)

A character with a `throw` block on its `character` component takes a light rigid body in its
hands and throws it: the mechanism of a crate pushed onto a plate, a ball thrown through a
ring, a barrel lobbed over a wall. The block is data:

```json
{"type": "character", "throw": {"max_mass_kg": 20, "min_speed_mps": 5, "max_speed_mps": 18,
                                 "charge_s": 1.0, "up_bias_deg": 10}}
```

`max_mass_kg` (0.1 to 100, 20) is the heaviest dynamic body it lifts; `min_speed_mps` to
`max_speed_mps` (0.1 to 60, 5 to 18) is the speed a throw leaves at, for a tap and after the
whole `charge_s` (0.05 to 10, 1 s) of holding; `up_bias_deg` (0 to 89, 10) raises the throw
over the look, so a level aim lobs the body a little and a player does not throw into the
ground at their feet. `{}` takes every default. A character without the block takes nothing, as
every character did before.

**The same three actions as the controls use**: a press of `interact` (the key or the pad's
west button) with nothing to act on in reach takes the nearest body it reaches and faces; with a
body in its hands the same press puts it down where it is. The primary action (`fire`), held
with a body in the hands, charges a throw; letting it go throws the body along the look raised
by `up_bias_deg`, at `min_speed_mps` to `max_speed_mps` over `charge_s`, with the thrower's own
velocity added (a running throw goes further). While it holds a body its launcher fires
nothing, as while it vaults. The commands are the same three: `body.pick_up {entity, by}`,
`body.put_down {entity}` and `body.throw {entity, charge?}`, recorded in the journal, refused
with a sentence for every case (too heavy: the mass and the limit; too far: the distance and
the reach; in another's hands; held by a joint; a vehicle; a character seated, swimming, down or
without the block).

**What can be taken**: a dynamic body of the rigid-body world (`sync_rigids`), within the
character's `reach_m` (2 m) from the eye to the body's centre less its bounding radius, within
45 degrees of its facing, not jointed, not a vehicle, light enough for the block. The nearest
such body is the one a press takes.

**A held body stays a dynamic body** whose collision groups are set to none (`Groups::NONE`: it
meets nothing while held) and which is teleported to the hand point every tick, after the
physics step, with zero velocity: along the look yaw, ahead by the capsule radius, 0.1 m
(`HOLD_AHEAD_M`) and the body's reach towards the character along that way as it is turned
(its bounding radius until 2026-12-19, which hung a crate further than the arms reach;
`characters.md`, *Carrying a body*), 0.4 m under the eye and never below 0.15 m over the feet;
the entity's pose is written from it. An item that is let go of (a drop or a throw from a
slot, never in the hands as a body) still appears at arm's length, 0.25 m ahead by the radius
of the smallest ball round it (`LET_GO_AHEAD_M`; `inventory.md`, *A dropped item falls*). Keeping it a dynamic body keeps every bookkeeping whole
(`is_dynamic`, `write_state`, `sync_rigids`): a kinematic or removed body would have needed a
second notion of "has a rigid body".

**A throw** sets the body's velocity to the thrower's velocity plus the speed times
`direction(yaw, pitch + up_bias clamped to ±89°)`, restores its groups and lets it meet the
world again from the next tick. The charge is the ticks held over `round(charge_s * 60)`, at
most 600; at least one, so a tap gives `min_speed_mps` plus a sixtieth of the range.

**A fumble** (2026-12-19) is a carrier letting go without a command: `drop_on_jump` makes it
put the body down on the tick its jump begins, and `drop_on_bump_mps` (0.5 to 30) when another
character charges it: one that asks to move towards the carrier at that speed or more, on its
level (their feet within a metre) and touching its capsule or the ball round the body in its
hands (the two radii and 5 cm). The charge is what the charger's input asks for, its own course
and speed, not what the collision made of it: characters do not collide with each other, so a
runner that is stopped by a held body a metre short of the carrier goes on counting. Only the
charger's motion counts, so a carrier that runs into somebody keeps what it holds, and two
carriers that run into each other both let go. Either way the body is put down where it is, as
`body.put_down` does, and the `put_down` event says so. The speed is the game's: the engine's
own walk is 1.6 m/s and its run 5, so 3 makes every run a charge and no walk one
(`examples/kindle-isle`). Left out, nothing changes.

**State and hash**: what is held is simulation state, hashed only while any character holds a
body (`HASH_MARK_HOLDING`: who, the body, the ticks, whether it charges): a world in which
nobody picks anything up hashes as it did. `sim.state` lists a character's `held` (`{body,
ticks, charge, speed_mps, direction}`) only while it holds one. Events `picked_up`, `put_down`
and `thrown` fire triggers and play sounds; `held(who)` in an expression gives the body's id, 0
for empty hands. A command that touches the entity of a held body (a world command that
rebuilds it, `body.impulse`, `body.teleport`, `body.set_velocity`) is refused until it is let
go, or, for an edit, lets it go (a `put_down` event).

**The aim arc** is a HUD widget (`arc`, bound to `throw.arc`: `design/hud.md`, *Bindings*): the
same pure function the simulation uses, `gamecraft_sim::throw::arc`, integrated with the
physics' own step (four substeps of semi-implicit Euler a tick, gravity as the world's), sampled
every 0.3 m up to 128 points and 5 s, ended where the body's centre comes to the ground. It
lands within 2 cm of the closed form and of where a thrown body lands in the simulation.

**A loose item** (2026-12-07) is an item a character dropped or threw: a rigid body of its
mass from the same hand point until it sleeps, then a plain item on the ground again
(`design/inventory.md`, *A dropped item falls*). A character passes one that weighs less than
`physics.loose_items.pass_over_kg`: its body is kept from the characters' capsules while it is
loose, so the walk steps over it instead of meeting it. The passed-over loose items leave the
solids once around each pass over the characters in a tick and come back after it, never once a
character: 200 characters that each dropped one cost 3.9 ms a tick while they fall.

### Dragging a body (2026-12-29)

A comrade is hit at the wheel and slumps there; another walks up, takes hold of the body,
drags it out of the car and away over the ground, and lets go for a medic to treat it there.
The same for a body that lies on the ground. Until this day nothing took a body: `throw` took
dynamic rigid bodies only, and `vehicle.exit` was the only way out of a seat for one that is
down. The mechanism is general (no thing of one game in it): `gamecraft_sim::drag`.

**The block** is `{"type": "character", "drag": {}}` (`gamecraft_world::Drag`). Left out, the
character takes hold of nothing, as every character did before, to the bit. Two numbers, both
left out in `{}`: `speed_share` (the share of its walking speed it keeps while it drags, 0.1
to 1, default 0.5) and `slack_m` (how far the body's shoulders may be from the holder before
the hold ends, 0.5 to 10 m, default 3: a body at the edge of reach lying with its head the
other way has them that far off).

**Who takes what.** The holder is on its feet (not down, seated or swimming), has the block
and empty hands (no rigid body in its hands, no body dragged). The body is a character that
is down (dead, or down and alive), on foot or in a seat of a vehicle, dragged by nobody and
not floating in deep water. Reach and facing are the existing readers', nothing new: the
distance from the holder's eye to the nearest point of the body as `treat` measures it
(`Sim::reach_distance`, through `BodyPlace`) within `character.reach_m`, and the horizontal
way to the body's chest within 45 degrees of the way the holder looks. The nearest such body
(the lowest id on a tie) is what a press takes. Out of a seat the body leaves by the search
of `vehicle.exit` (`Sim::exit_place`: the exit point, else the nearest free ground within
2.5 m), and comes to lie with its chest at a place and its feet a chest's length on in the
first of a fixed order of directions with room for the whole body (`Sim::lying_taken`). The
chest's places, each until one direction has room: the holder's hands, when the exit ground
is not behind it (straight on from the holder through the chest; along the vehicle's side,
the way the body's own feet pointed in the seat first, then the other; halfway between the
first and either); as far from the holder as the hands reach, but along the vehicle's side
(a holder close to the car stands between the body and the car, so straight on from the
hands would lay the body under it); and the exit ground itself, the side ways first. Room is
what the step asks: the lying capsule meets no solid with the posture's collider height, and
the surface under its feet is at most a step above the exit ground and no further below it
than a body may be let down (a car on a floor or a bridge: the body lies on the floor).
Nowhere, and the hold is refused before the body leaves its seat, with a sentence. Known
limit: a holder close to the car, with the body lying beside it, walks a circle around it,
for every step turns it towards the body again. No free place at all, or a vehicle faster
than the holder's walk, and the hold is refused and the body stays, with a sentence. One
holder per body and one body per holder: the step
reads the characters in id order, so of two who grab in one tick the lower id wins whatever
order the records came in.

**The press of its own.** `interact` beside a body that is down already means three things
(a lootable body is an interactable, a vehicle beside it is `vehicle.enter`, a light rigid
body is taken in the hands), so a drag that came before those would keep a medic from a body
to search and a player from a seat, and after them it could never take the driver out of a
car. So `Input.grab` is a press: with a body in hold it lets go, else it takes the nearest
body it reaches (`body.take {by, entity}`, `body.release {entity}` are the commands). It is
spent in its tick like `vault`, written only while true (never in the hash: the drag itself
is), and travels in the record as every field does: a player, an agent, the network and a
replay do the same. The protocol version is 5: a peer of another version is seated and its
packets are not read (`design/networking.md`, *The handshake*).

**The drag.** The holder faces the body and walks backwards, bent over, both hands at its
shoulders; the record's `forward` is the way the body travels (1 backs the holder away from
the body). Each tick, before anyone moves, the body's shoulders (`Posture::body_chest` through
`BodyPlace`) are pulled towards the point `DRAG_HANDS_AHEAD_M` (0.35 m) beyond the front of the holder's
capsule along its facing, at the holder's drag speed (its walk times `speed_share`) plus
`DRAG_CATCH_UP_MPS` (1 m/s), so they come to the hands and stay there: a pull, never a
teleport, at most that speed for a tick. In a steady drag the body goes at the holder's speed
exactly (closed form: `a_straight_pull_carries_the_body_at_the_closed_form_speed_of_the_drag`).
The body moves through its own step (`Surroundings::step` with the pull in place of an
input: the slope limit, the solids, the step up, the ground), so it never goes through a
wall or under the ground; on a slope steeper than the walk limit it stays (dead weight
climbs no wall). **The body turns with the pull**, a tractrix: the shoulders go to the hands,
the feet keep their place but for the length of the body, so the new long axis runs from the
old feet to the new shoulders about the world's up; the turn follows from the way and needs
no speed of its own, feet last. A body whose fall made it a box (`collapse`) is moved and
turned as a box and settles where it is put (`Sim::drag_fallen`), so on a slope it lies on
the slope (`deathfall`); one without lies as `lyingrest` has it. The turn is refused where
the turned body would meet what is solid, and then it slides as it lies. Measured on the
construction from across the way (the worst case): the axis is 19 degrees off the way after 2
body lengths, 10 after 3.4, 3 after 4.1; the oracle is within 6 after 4.8 m. Standing still
turns nothing.

**The holder while it drags** walks at `speed_share` of its walk and never runs
(`Sim::loaded_for_a_drag`); `jump`, `vault` and `run` in its record are ignored; its
launcher fires nothing (both hands on the body; a one-handed shot while dragging is a card);
it treats nobody and takes nothing in its hands.

**The hold ends** by `body.release`, a second press of `grab`, the holder going down, sitting,
swimming, holding a rigid body or leaving, the body getting up again, leaving or floating, or
the body's shoulders further than `slack_m` from the holder (a door closed between them, a
fall). Each end is a `body_released` event with its reason; a start is `body_taken`. A body
taken out of a seat says its own `exited`.

**State.** `Sim::dragging` (holder to body, in id order), read by `Sim::drag(who)`,
`Sim::dragging_of(body)` and `Sim::drags()`; in the state hash under a mark of its own only
while there is any; `sim.state` and `entity.get` show `dragging {body, shoulders, point}` on
the holder and `dragged_by` on the body; `sim.stop {keep: true}` writes `character.dragging`
(the body's id) and a start reads it, as `seated` and `lies` are kept and read; the document
refuses one that names no character, itself, or a body two drag. A late joiner replays the
records and steps the same drag.

**Not here.** A behaviour does not use it: a medic AI would need, in its graph, a step to the
body (it knows where the down are through `sees`), `grab` on for a tick within reach and in
front, a course away from harm while it drags (its walk is `speed_share` of its own, and it
backs along its facing, so a plan's corners must be walked backwards), and `grab` again to
let go; and a rule to treat where it stopped. A scenario trigger on the two events. A client
of a server does not learn who drags whom: the replica carries that a body lies and where it
goes, not the hold, which the sessions of the peers and the local window read.

### Felling and breaking (2026-12-20)

A tree that is cut falls as a body, and a crate that breaks is cubes that fly: two document
edits (`plant.fell`, `entity.break`), each of which the running world takes over at once, and
the rest follows from the physics. Spoilbank's step 4 (`roadmap.md`).

**The felling is a record.** `plant.fell` changes the plant and adds its trunk: the plant keeps
its recipe and records `felled: {direction_deg, trunk, hinged}` in its `plant` component, its
`shape` becomes a stump (a solid cylinder as wide as the trunk, at least 0.3 m high, or its
radius and 0.1 m when that is more), and the trunk is a new entity, a cylinder as long and as
wide as the trunk was (the species' `crown_base_m`, growth and scale applied), with a `body` of
its volume at the world's wood density (`physics.felling.wood_density_kg_m3`, 700 kg/m3), in
the plant's layer, named `<plant> trunk`. Nothing else is stored: the fall follows from the
document, so a saved world keeps a felled tree and a simulation of it hinges the trunk again
where it stands. A felled plant has no crown and no trunk column any more: it hides nobody,
gives no cover and is hit as its stump only (`Entity::standing_plant`).

**The hinge.** While `hinged` is true the simulation keeps the trunk on its stump: after every
take-over a revolute joint to the world is made satisfied where the trunk stands, its axis
horizontal and at right angles to the fall direction, through the rim of the trunk's base on
the side it falls to (where the notch of a face cut closes). The trunk is made a finger's width
(`BASE_CLEARANCE_M`, 1 cm) clear of the stump's top: a rim exactly on it met the stump as it
tipped and the fall went wrong. The trunk is kept from falling asleep while it hangs (one
leaning a few degrees starts slower than the library's sleep threshold). After every step the
trunk's lean from upright is read off its pose; once it is past 90 degrees the felling is
released: `hinged` is set false in one change taken over, the hinge goes and the trunk flies on
as a free body. `sim.state`'s `fellings` lists the ones still hanging, with their lean.

**The oracle.** A solid cylinder of length `L` and radius `r` turning about a transverse axis
through a point of its base's rim: `theta'' = g ((L/2) sin theta - r cos theta) / (L^2/3 + 5
r^2/4)`, `theta` the lean from upright; in balance up to `atan(2 r / L)`, so the trunk is made
leaning `start_lean_deg` = 5 degrees, or 1 degree past its balance when that is more (the
example world's oak has a trunk 3 m long and 1.4 m wide, and starts at 25.6 degrees). The time
to horizontal is the integral of its energy; the tests of `gamecraft-sim` work it out and the
simulation's fall is within 5 % of it: a 10 m trunk 0.3 m wide takes 3.92 s from 5 degrees, 235
ticks, for three directions of fall, and a trunk twice as long takes the longer time the
equation says. (A first hinge on the rim away from the fall was tried:
its base then dipped into the stump as it tipped, which is also why a real tree pivots on the
notch, not on the hinge wood.)

**It lies still.** A perfect cylinder on the ground's mesh creeps at a roll faster than the
library lets a body sleep, and one that lands off its plane rolls on forever (a 2 t oak rolled
across the valley at 1.25 m/s). So for at most 300 ticks after its release, until it sleeps, a
trunk's spin about its own axis and the speed it rolls with are damped at `ROLL_DAMPING_PER_S`
(4 per second), and stopped outright under `ROLL_STICK_RADPS` (0.1 rad/s): the bark and the
branch stubs a real trunk has. The ground's grip turns a slide back into a roll, so both go
together. `Physics::slow_down` sets a body's velocity without waking it or setting its sleep
back, as `set_velocity` would. A trunk a machine pushes later is a cylinder like any other.

**Events (2026-12-20).** A felling, a trunk at rest and a breaking are events a trigger can
wait for (`control-protocol.md`, *Events*), each said once and never again: `plant_felled
{target, trunk, direction_deg, who}`, on the tick of the cut; `trunk_landed {target, trunk}`,
on the tick the physics puts the trunk to sleep; `entity_broken {target, name, pieces, who}`,
on the tick of the breaking. `target` is the plant or what broke, `who` the character that did
it (the command's `who` or the shooter), absent when nobody did; a trunk at rest is nobody's
doing, as a limb lost, so it has no `who`. They are said on the tick of the cut, not of the
impact: what a trigger wants is to know that the tree is going down while it goes down, and a
round that uses up a plant's `health` says it after that round's `hit`, in the tick of the hit.
A state a document brings is never an event: a saved world with a felled tree opens without a
word, and a trunk the document brings lying says nothing; a trunk it brings still hanging
(from a world saved mid-fall) says its landing in the run that brings it to rest, because that
happens in that run. The simulation keeps the list of trunks it may still speak for: a felling
it made or a hinge it opened, each with its plant, until the trunk has slept once (so the tick
does not walk the world to find the plant) or the trunk or its stump is gone. A breaking's
`target` is an entity that no longer exists when the event comes: the event keeps the `name`
what broke had, and a trigger's `target` matches the id or that name, never a tag (the
document's validation refuses one, saying why). The events are not state: they are found the
same way on every target and no pinned hash moved.

**A round meets the trunk of every standing tree (2026-12-20 for a plant with `health`; every
tree since 2026-12-21).** The trunk a felling makes a body of is also what a round stops at,
for as long as the tree stands: the projectile's cast (`gamecraft-sim/src/combat.rs`, `impact`)
gives every standing plant that has a trunk of its own its trunk column, the one
`query.raycast` reports with `plants: true` (`trunk_of`: the species' trunk radius and crown
base, by growth and scale), health or no health, and nothing of any other plant. *Why:* a
trunk is cover. Most engines and every realistic shooter stop a round at a tree's trunk, and
Salvo's rule is realism first (`decisions.md`, 2026-12-21). Each round the trunk stops is a
`hit` against the plant, with no material and no depth, as in the ground. A plant with a
`health` takes the hit by the rule of every hit (its energy times `damage_per_joule`, less
`armor`, off the `health`), and the round that brings the health to 0 fells the tree on its own
tick, the way the round was going, and says `plant_felled` with the shooter as `who`, after
that round's `hit` and the `down` any entity brought to no health says: so a tree is shot down
by sustained fire where a pack gives it a health. A plant without `health` (every tree of every
example) takes the hit and is not damaged: the `hit` is all that is said, the tree stands, and
nothing is queued for it (`Sim::at_stake` notes only what has a `health`). What a round still
passes through: the crown above the trunk's top, a shrub, grass and a hedge (no trunk of their
own), a plant of a species the simulation was not handed, and a felled tree, whose stump is hit
as its `shape` and whose trunk as the body it became. The rays of sight and hearing are not
part of it: they pass through every plant as before, and what a crown takes from a line of
sight is the vegetation's (`design/ballistics.md`, *Perception*).
*Why a `hit` against the plant and no new kind of event:* while the tree stands its trunk is
not an entity but a column derived from the plant's species and growth, and the trunk entity
exists only once the felling made it; the engine does the same for a breakable (a round on the
crate is a `hit` against the crate, then `entity_broken`), and one queue finds both
(`Sim::at_stake`). *The pins:* none moved and none was re-pinned: no scene of an example or of
`gamecraft-wasmcheck` has a round that meets a trunk (the Skirmish playthrough's rounds cross
no trunk, and Lantern fires none), which the run of 2026-12-21 checked by counting each
scene's `hit` events on a plant (`decisions.md`, 2026-12-21).

**Breaking.** A `breakable` component (`count` 1 to 64, default 8; `seed`, default 0;
`material`, optional) on an entity with a `shape` that is a box, a sphere or a cylinder, never
on a character. `entity.break`, or a hit that brings its `health` to 0, replaces it: the
entity goes and its pieces stand in its place, each a cube with a `body`, in its layer, its
colour and its turn, laid out biggest first over the cells of a grid with as many cells per
axis as it takes, shuffled by the seed, with 2 cm between cells. The volumes are shared out by
weights of 0.5 to 1.5 from the seed, biggest first, and the smallest is last as the rest: so
the volumes added up one by one are the volume of what broke to the bit (Sterbenz: what comes
before the last piece is between half the volume and all of it, over which the subtraction is
exact). A unit test checks it for every count and 400 seeds; the oracle an agent can ask for is
`sum(pieces.volume_m3) == volume_m3`. A piece weighs its volume at the density of its
`material` when the world has it, else as a body without a mass (500 kg/m3). In play the
pieces are thrown from the middle of what broke, outwards at 1.5 m/s and up at 1 m/s, with a
spin of at most 90 degrees per second; the engine's `entity.break` throws them in the `after`
of its take-over (`Sim::throw_pieces`), as `Sim::break_entity` does in one.

**What a tick looks for.** A tick never walks the world for what damage brought about: a hit
notes the entity it hit, when that is a `breakable` or a standing plant with a `health`
component, and a change taken over notes the same among the entities it touched; the tick
breaks and fells among those, in the order of their ids, and the list is spent. A world command
on a running world costs what it changed, and says what it brought about: each felling and
breaking of the tick raises its event, in the order of the ids, after the round's `hit` and
its sounds (`EventKind::PlantFelled`, `EventKind::EntityBroken`), and the tick says
`EventKind::TrunkLanded` for each trunk of its list that first sleeps.

**The hash.** Both are text of the document (a record, a stump, a trunk, pieces) and the bodies
they become: a world without a felled tree or a broken crate hashes as before, and every
pinned hash stayed. The scene `felling-and-breaking` of `gamecraft-wasmcheck` (an oak cut with
`plant.fell` towards -x and read tick by tick while it hangs; a boulder broken with
`entity.break` twelve seconds later) is the oracle that the fall, the release, the settling and
the layout from the seed give the same bits natively and in wasm; its checkpoints are saved and
resumed in the middle of the pieces' flight to the same hash (`save-resume`, as every long
scene's); since 2026-12-20 it also pins the events the scene says, each with its tick (the cut
on tick 0, the trunk at rest on the tick the physics sleeps it, the breaking on tick 720). The take-over of a felling is the whole take-over to the bit. A released trunk's
settling is not state of its own: the replay of the commands brings its list back, and what is
damped is the bodies' velocities.

**Open.** A trunk is a smooth cylinder between its release and its rest, without a crown's
drag or a real trunk's taper; a breaking's pieces are cubes; the damage a tree takes before it
falls is the `health` component a pack puts on it (no species gives one), while its trunk stops
a round whatever its health (2026-12-21). A trunk a round stops in names no material, so no
round goes through it or bounces off it.

### Performance and limits (2026-12-06)

**What a tick did is counted, as `Sim::solid_tests` counts pushes**, and `sim.state` reports it
as `work` (there is no `sim.stats` command: `decisions.md`, 2026-12-06):

```json
"work": {"solid_tests": 0, "character_tests": 0, "task_looks": 0, "cover_rays": 0,
         "cover_weighs": 0,
         "physics": {"awake_bodies": 1000, "sleeping_bodies": 0, "contact_pairs": 1000,
                     "touching_pairs": 1000, "joints": 0, "wheel_casts": 0}}
```

`gamecraft_sim::TickWork` is the last tick's counts, with the physics' part,
`gamecraft_sim::physics::Work`, taken from the library's own state at the end of the step:
`awake_bodies` the dynamic bodies its islands left awake, and so stepped; `sleeping_bodies`
the other dynamic bodies (the two are every body); `contact_pairs` the pairs the narrow phase
holds and `touching_pairs` those of them that touch; `joints` every joint, solved or not;
`wheel_casts` the down casts of the vehicles' wheels over the tick (four for a car), counted
where the vehicle step makes them. `task_looks` counts the tasks the workers looked at
(`tasks.md`, *Choosing at scale*); `cover_rays` and `cover_weighs` (2026-12-11) the lines the
cover queries of the behaviours cast and the places they weighed (`ai.md`, *The query*). No order is involved, so the counts are the same on every
run of the same ticks, natively and in wasm, and the tests hold them to piles of a known
shape: a lattice of 1,000 boxes is 1,000 awake and 1,000 contact pairs a tick from the moment
it lands until it sleeps, and 1,000 asleep after; the same pile twice gives the same counts
tick for tick; a door on a hinge and a car give one joint and four casts a tick, with the door
asleep and the car awake. The counts are not in the state hash: they describe the work, not
the state, and no pinned hash moved when they were added.

**The budget** is the start the plan named: 1,000 awake boxes step at 60 ticks a second
headlessly on the build server (16.7 ms a tick), and faster than real time in the browser's
engine. What a release build does on the build server (2026-12-06; a shared machine, so the
native figures are ranges over a dozen runs; the wasm ones are of a single run):

| | ms a tick |
|---|---|
| the pile's first second: 1,000 boxes falling and landing, 1,000 contact pairs | 3.6 to 5.3 |
| the pile landed and still awake: every box touches and creeps, so every pose is written | 6 to 8 |
| the same boxes in the library alone, where the lattice starts them | 1.9 to 2.2 |
| the pile asleep: 1,000 sleeping boxes | 0.15 |
| a world at the cap: 8,192 boxes, every one awake (its first second) | 31 to 45 |
| the same world asleep | 1.4 to 2.4 |

The budget holds with a margin of two at the least. The library's solver is a quarter to a
third of a tick of the pile: the rest is the engine's own work for a body that moves, its pose
written into its entity, its moving solid and its cells in the spatial index made again
(about 3 µs a body a tick, the turned box computed twice). That bookkeeping, not the solver,
is the first place to look the day the budget is tightened; one cheap way out was tried and
measured to nothing (not entering a body again in the index while it stays in the same cells),
so nothing was changed for it. In Node on the same machine (`--time`) the scenario
`physics-pile` takes 4.5 s against 1.6 s natively, the world built and started and five state
hashes included: five seconds of the pile in 4.5 s, as it sleeps after 3.2. Its awake ticks
cost about 18 ms there (the library alone is 2.6 times slower in wasm: 1,210 against 471 ms
for `physics-600-ticks`), so 1,000 bodies wide awake are about real time in the browser's
engine, not faster; that half of the budget is met by a pile as it plays, not by a pile kept
awake, and Chromium with `simd128` is still not measured. A world at the cap is valid and
starts in 80 ms;
with every body awake it runs at 22 to 32 ticks a second, asleep it costs almost nothing,
which is why the cap is a cap on bodies and the budget one on awake bodies.

**The gate is the count, not the clock.**
`a_pile_of_a_thousand_boxes_is_counted_the_same_way_in_two_runs` (`gamecraft-sim`) runs in
every build and asserts the counts tick by tick; the clock is only read by the ignored
`a_thousand_awake_boxes_step_within_the_budget_in_a_release_build`, which prints the table's
lines and holds the pile's first second to ten times the budget and the cap asleep to the
budget, so a shared build server cannot fail it:

```sh
cargo test --release -p gamecraft-sim --test it a_thousand_awake_boxes -- --ignored --nocapture
```

`cargo xtask wasm-hash --time` prints, beside the report it always prints, how long each
scenario took natively and in Node: a number for this table, never compared. The scenario
`physics-pile` of `gamecraft-wasmcheck` is the pile through the simulation (1,000 boxes on
flat ground, five seconds, the state hash every second), and each label after the first
carries the work of its tick, so native and wasm compare the counts too. It is pinned
natively; no earlier pinned hash moved.

**The caps** are named constants of `gamecraft_world::limits`: `MAX_RIGID_BODIES` (8,192),
`MAX_PHYSICS_JOINTS` (4,096) and `MAX_VEHICLES` (256). The validation of the world refuses a
world over one, as a document and on every command, while editing and while playing, so that a
world never grows until its ticks run late. A change names the entity whose component tipped
the count: `entity 8193: body is one more than the world may hold (8193 with it); a world
holds at most 8192 rigid bodies (entities with a `body` component); give at most 8192`. A
whole validation cannot know which came last and names the count: `bodies is a count of 8193;
a world holds at most 8192 rigid bodies (...)`. A change that adds no body, joint or vehicle
is not counted: a world at the cap edits and plays as any other. The adapter's own cap,
65,536 bodies in the library's world, fixed colliders included, stays behind it for a world of
more solids than that (`problems` names it).

### Never crash

The library is not written under the golden rules: lookups by handle panic on a stale handle,
meshes with degenerate triangles are refused by a `Result`, a body given a huge impulse goes
very fast. The adapter is the fence: handles are kept in a `BTreeMap` keyed by `EntityId` and
looked up with `get`; every number is checked finite before it enters; speeds are capped by the
integration parameters (Rapier's default is 400 m/s) and by the adapter; and after each step the
poses are checked: a body whose pose is not finite is removed with an error in `problems`, never
written into the world. The last-resort guard around command dispatch stays where it is.
**As built (2026-11-29):** a pose that is not a finite place within the world's coordinate
limit (±1e6 m) takes the body out for good: of the physics, of the simulation's lists and of
its entity's components, which keeps its last pose; the sentence is in `problems`. From that
tick on the entity is what it is without the component: a solid shape or model is a fixed
collider, made at once, so the listed and the whole take-over of the next change agree. A body
that cannot be built when the world is taken over (a model without bounds, a world over the
cap) is left out with a sentence, not a refusal of the take-over: the host may hand the
bounds over later, and the body is made then. **The rule for retries (review fix,
2026-11-29):** a body that could not be built is tried again at every take-over, as what the
change touched or whole, whether or not its entity was touched (room may have been freed in a
tick, by a body that left the world, or by a change elsewhere); the same rule holds for a
solid left without a collider (*Colliders from shapes and models*). One whose entity and model
box are the very same fails as it did, to the sentence said when it was first tried: it is not
said twice and not counted again; one that fails anew is said. Before, a listed take-over
tried again only the entities it touched, so after room was freed the two paths gave the same
world different bodies and colliders, and the whole one counted the dropped sentences again at
every change.

## Migration plan for M4

Each step is a piece of work with its tests first, its oracle and its gate, and leaves the tree
releasable. A world that uses nothing of a step keeps its file text and its hash.

1. **The dependency and the oracle: done 2026-11-28.** `rapier3d-f64 = "=0.36.1"` in
   `[workspace.dependencies]`, and only `gamecraft-sim` depends on it. The features are the
   spike's: default features off, then `std`, `dim3` and `f64` (two of the crate's own defaults,
   which have to be named once the rest is off) and `enhanced-determinism`; `block-solver`, a
   default too, stays off, as it was when the settling and speed tables above were measured.
   The adapter `gamecraft-sim/src/physics.rs` with the API the steps below need and nothing
   more. The spike's scene as the scenario `physics-600-ticks` of `gamecraft-wasmcheck` (hashes
   every 60 ticks of 600), with its native hashes pinned by that crate's test;
   `cargo xtask wasm-hash` and CI compare them with wasm from this commit on. `cargo xtask
   wasm` covers L2 with the library in it. AGENTS.md has its rule 19: physics stays behind the
   adapter, as VisionCraft does, and `cargo xtask layers` refuses the dependency elsewhere.
2. **Orientation in the document: done 2026-11-28.** `pitch_deg` and `roll_deg` on entities:
   `entity.add`, `entity.set`, `prefab.spawn` and `entity.get`, validation (-180 to 180; a
   character upright), the renderer, and the colliders of shapes and models turned by the full
   orientation (a ray in the box's own frame, a tipped box by its corners for a walker and the
   spatial index); a file with only a yaw reads and hashes as before, and so does every pinned
   hash (`decisions.md`).
3. **Static colliders: done 2026-11-29.** The terrain, the solid shapes and the solid models
   become colliders through the adapter, turned by the orientation of step 2: the terrain as
   the library's height field cut along the engine's diagonal, the shapes as a cuboid, a
   cylinder or a ball, a model as its boxes (its bounds, or each part of its own geometry with
   the `mesh` collider). Characters keep the M0 solids and index (a body's shape is no solid
   to them, nor to a ray, until step 5 makes a body a moving solid), and the golden hashes do
   not move. A test compares the library's ground under a ray with `query.ground_height` on the
   example world, cell by cell (three points a cell, within 1e-6 m). **What was chosen:** the
   colliders exist only while the world has a dynamic body, and a world without one steps no
   physics (*Colliders from shapes and models*, above); a world of more solids than the
   library world's cap says so once in `problems`.
4. **Dynamic bodies: done 2026-11-29.** The `body` component; `body.add`, `body.remove`,
   `body.set_velocity`, `body.impulse`, `body.teleport`; the step in the tick; the poses
   copied to the entities; the state hash; `sim.state`; the journal replays it. Oracles: a
   cube falls the closed-form distance before it lands (within one substep of lead), a cube
   dropped from 2 m comes to rest and sleeps within 300 ticks and not before tick 38, a cube
   pushed at 4 m/s slides between 1.0 m and 2.5 m (Coulomb friction says 1.63 m) and sleeps,
   the take-over of a change is the whole take-over to the bit with bodies after ticks, a
   journal with every body command replays without divergence, and the scenario
   `bodies-600-ticks` of `gamecraft-wasmcheck` gives the same hash natively and in wasm
   (fourteen bodies thrown onto a terrain by the world's seed, the body commands between
   ticks, hashed every 60 ticks; native hashes pinned). **What was chosen:** a body stands on
   its entity's base; a body that cannot be built is a problem, not a refusal; impulses act at
   once; a body's frame keeps the document's numbers until it moves (*Who owns the poses*,
   *Commands*).
5. **Characters and bodies: done 2026-12-04.** Bodies act as moving solids with the
   current pose and carry grounded walkers by their translation. Walkers climb tilted boxes;
   their kinematic capsules contact light bodies and blocked steps impart bounded pushes.
   Command tests cover ramp and crate supports, obstruction and push by mass and journal replay.
   The `character-body-lanes` scenario checks the feet against a one-metre crate and hashes
   the boarding, pushing and blocking lanes natively and in wasm.
6. **Queries.** `query.shape_cast` and `query.contacts`; `query.raycast` reaches bodies.
7. **Joints.** The `joint` component and its commands; a door that stops at its limit, a
   pendulum with the period of its length, a drawer that slides.
8. **Vehicles: done 2026-12-05.** The `vehicle` component with its wheels as data and its
   commands, `throttle`, `steer` and `brake` in `sim.input` by the vehicle's id; a straight
   line at the closed-form speed, a turn of the bicycle radius, a stop within the predicted
   distance, the sag of its springs, all as tests; the `vehicles-straight-turn-stop` scenario
   hashes a drive, a turn, a narrowing and a removal natively and in wasm (*Vehicles*).
9. **Performance and limits: done 2026-12-06.** The work of a tick is counted as
   `Sim::solid_tests` counts pushes and reported by `sim.state` as `work`: awake and sleeping
   bodies, contact and touching pairs, joints and wheel casts from the library's own state,
   the same on every run, in no hash. The budget is as named here (1,000 awake boxes at 60
   ticks a second headlessly on the build server) and is kept with a margin of two at the
   least; the gate is the count, the clock an ignored release test and
   `cargo xtask wasm-hash --time`. The counts are capped in validation: 8,192 bodies, 4,096
   joints, 256 vehicles, refused with the limit. The scenario `physics-pile` is pinned.
   *Performance and limits*, above.
10. **The documents: done 2026-12-06.** `architecture.md` (the order of a tick, the hash, the
    boundary, the counts and the caps), `control-protocol.md` (`sim.state`'s `work`, the caps
    in the rows of `body.add`, `joint.add` and `vehicle.add`), `agent.md` (what a tick did,
    and a second worked example, the crate yard, that the tests run) and `roadmap.md`.

## Risks

- **The determinism contract is Rapier's, and recent.** The SIMD parity it rests on dates from
  August 2026 and the bug list before it is long. Pinning the version and running our own
  native-and-wasm oracle in CI gives the same protection the engine has for its own code; what
  it does not give is a proof for processors and engines not in the oracle (an ARM64 runner, a
  browser other than V8).
- **API churn.** A breaking release every few months; snapshots of one version do not load in
  the next. Only the adapter changes, and only on purpose. GameCraft has no use for the
  snapshots.
- **Precision in f32, cost in f64.** The tables above: f32 fails slowly beyond a few tens of
  kilometres from the origin, f64 costs a quarter more on hundreds of bodies and up to a half
  more on piles. The adapter makes the scalar a one-line choice with new golden hashes.
- **Speed in the browser.** The wasm build takes about twice the native time: 200 boxes in
  1.2 ms a tick in Node (more than 800 ticks a second) and a falling pile of 2000 in 20 ms
  (50 ticks a second, real time), on an old shared server. Chromium and WebAssembly SIMD
  (`simd128`, which Rust enables for wasm32 with `-C target-feature=+simd128`) are not
  measured; the second would widen `wide`'s lanes in the browser and needs the parity test to
  hold there.
- **Weight.** Rapier brings parry, glam (already ours), nalgebra, simba, wide and a dozen small
  crates: 2.5 MB of wasm against 0.7 MB for Box3D's port, before compression.
- **Settling.** Out of the box, Rapier left the spike's deep pile creeping where Box3D put it
  to sleep. That is tuning (solver iterations, contact softness, sleep thresholds). Measured
  for step 9 (2026-12-06), nothing tuned: the lattice of 1,000 boxes on flat ground is wholly
  asleep by tick 194 (3.2 s), and 362 crates scattered on the ground within a second; the spike's
  2,000 tumbling boxes on bumpy ground remain the worse case, and a game of scattered props
  never sees it.
- **Box3D's port may not last**, and if we choose Rapier, Box3D's may become the better engine
  unchosen. The re-evaluation points in the plan keep that cheap to correct.

## What the owner decided (2026-11-28)

1. **A library or our own:** a library.
2. **Which:** Rapier 0.36.1, pinned, with `enhanced-determinism`, behind the adapter.
   `box3d-rust` stays the alternative to weigh again if Rapier falls short.
3. **f32 or f64:** `rapier3d-f64`, for one scalar from the document to the body and no cliff far
   from the origin.
4. **Orientation in the document:** three angles in degrees.
5. **A kept world's velocities:** dropped, as with characters.
6. **When M4 starts:** after the open merges of the showcase.
