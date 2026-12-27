//! What a ray did with the triangle meshes it met, counted.
//!
//! A ray meets the triangles of a `trimesh` collider ([`crate::ray::cut_mesh`]). Until
//! 2026-12-27 every ray placed the mesh again from the document for every cast and tested
//! every one of its triangles: beside a wall of 65,000 triangles that was 1.5 ms a cast,
//! eight casts a tick for one round in flight. What a ray looked at is counted here
//! ([`ray_meshes_placed`], [`ray_mesh_triangles_tested`]): a measure for tests that assert a
//! cast costs what it answers and not what stands beside it (AGENTS.md rule 18). It never
//! affects a world and is not part of any state.

use std::cell::Cell;

thread_local! {
    /// Meshes the rays of this thread placed again since it started, scanned whole.
    static PLACED: Cell<u64> = const { Cell::new(0) };
    /// Triangles of meshes the rays of this thread tested since it started.
    static TESTED: Cell<u64> = const { Cell::new(0) };
}

/// How many meshes the rays of this thread placed again since it started, and scanned whole.
/// A measure for tests (AGENTS.md rule 18). It never affects a world and is not part of any
/// state.
pub fn ray_meshes_placed() -> u64 {
    PLACED.with(Cell::get)
}

/// How many triangles of meshes the rays of this thread tested since it started.
pub fn ray_mesh_triangles_tested() -> u64 {
    TESTED.with(Cell::get)
}

/// Counts a mesh a ray placed again and scanned whole: its `triangles` tested.
pub(crate) fn count_scanned(triangles: usize) {
    PLACED.with(|placed| placed.set(placed.get().saturating_add(1)));
    TESTED.with(|tested| tested.set(tested.get().saturating_add(triangles as u64)));
}
