# glamx 0.3.1, with one change of GameCraft's

This is [glamx](https://github.com/dimforge/glamx) 0.3.1 (MIT OR Apache-2.0, Dimforge) as it was
published, with one change in `src/eigen3.rs`, kept here until a release of glamx has it. It is a
dependency of the workspace through `[patch.crates-io]` in the root `Cargo.toml`, not a crate of
the workspace (`docs/development.md`, *The patched glamx*; `ATTRIBUTION.md`).

## Why

`DSymmetricEigen3::eigenvalues` called `acos` and `cos` as inherent `f64` methods whenever the
crate's `std` feature is on, so the eigensolver used the platform's maths library: glibc natively,
the wasm libm in the browser. parry's `enhanced-determinism` enables this crate's `libm` feature,
which routes *glam's* maths through the Rust `libm` crate but did not reach these two calls.

parry diagonalizes every inertia tensor with this eigensolver (`MassProperties::with_inertia_matrix`):
once for a convex polyhedron whose tensor is not exactly diagonal, and once more for each
`MassProperties::add` of a body with several colliders. A body whose principal inertias nearly
coincide (a square crate) has `r` near +1 or -1, where `acos` is ill-conditioned, so one ulp in
became 1e-14 out: the crate of `decomposed-crate` (`crates/gamecraft-wasmcheck`) turned by that
much more in its first tick in wasm than natively, and the `wasm-hash` job of pull request 33
refused it (AGENTS.md rule 3, 2026-12-09).

## The change

The three calls go through `simba::scalar::ComplexField`, which `simba/libm_force` (enabled by this
crate's `libm` feature) routes to the Rust `libm` crate. With `std` and without `libm_force` that
is the inherent method again, as before. The patch:

```diff
diff --git a/src/eigen3.rs b/src/eigen3.rs
--- a/src/eigen3.rs
+++ b/src/eigen3.rs
@@ -11,7 +11,9 @@
 use glam::Vec3Swizzles;
 use num_traits::float::FloatConst;
 
-#[cfg(not(feature = "std"))]
+// GameCraft (2026-12-09): always through `ComplexField`, so that `simba/libm_force` (enabled by
+// this crate's `libm` feature) gives every platform the same bits. With `std` and without
+// `libm_force` this is the inherent `f64::acos`/`f64::cos` again, as before.
 use simba::scalar::ComplexField;
 
 /// Macro to generate SymmetricEigen3 for a specific scalar type.
@@ -98,12 +100,12 @@ macro_rules! impl_symmetric_eigen3 {
                     } else if r >= 1.0 {
                         0.0
                     } else {
-                        r.acos() / 3.0
+                        ComplexField::acos(r) / 3.0
                     };
 
                     // The eigenvalues satisfy eigen3 <= eigen2 <= eigen1
-                    let eigen1 = q + 2.0 * p * phi.cos();
-                    let eigen3 = q + 2.0 * p * (phi + 2.0 * pi / 3.0).cos();
+                    let eigen1 = q + 2.0 * p * ComplexField::cos(phi);
+                    let eigen3 = q + 2.0 * p * ComplexField::cos(phi + 2.0 * pi / 3.0);
                     let eigen2 = 3.0 * q - eigen1 - eigen3; // trace(mat) = eigen1 + eigen2 + eigen3
                     <$Vec3>::new(eigen3, eigen2, eigen1)
                 }
```

Everything else is the published source. The 2D code (`src/pose2.rs`, `src/svd2.rs`) still calls
the platform's `sin` and `cos`; GameCraft is 3D and never reaches it.

## Dropping it

When a release of glamx has the change: delete this directory and the `[patch.crates-io]` entry
and the `exclude` of the root `Cargo.toml`, run `cargo update -p glamx`, remove the row in
`ATTRIBUTION.md` and the section of `docs/development.md`, and say so in the commit.
