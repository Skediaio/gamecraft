//! What a physics library does for the spike: one scene in, one step at a time, the bits of
//! every body out. A backend is Rapier (`f32`, `f64`) or Box3D.

use crate::scene::Scene;

/// One dynamic body as the library keeps it: the raw bits of its state, by creation index.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyState {
    /// The library's index of the body: a handle's or an id's.
    pub index: u64,
    /// The bits of the translation `(x, y, z)` and the rotation `(x, y, z, w)`, each zero-extended.
    pub pose: [u64; 7],
    /// The bits of the linear and the angular velocity, each zero-extended.
    pub velocity: [u64; 6],
    /// Asleep.
    pub sleeping: bool,
    /// The linear speed in metres per second, decoded by the library's own scalar.
    pub speed_mps: f64,
}

/// How deep the bodies interpenetrate at the end of a run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Penetration {
    /// Contact pairs tracked.
    pub pairs: usize,
    /// Contact points in them.
    pub contacts: usize,
    /// The deepest, metres.
    pub max_m: f64,
    /// The mean of the penetrating ones, metres.
    pub mean_m: f64,
}

/// A physics library under test.
pub trait Backend: Sized {
    /// Its name for the report: the crate.
    const LIBRARY: &'static str;
    /// Its scalar: the type of a position.
    const SCALAR: &'static str;
    /// How it keeps the same bits on every target, for the report.
    const DETERMINISM: &'static str;
    /// Its sub-steps per tick, as the engine would step it.
    const SUBSTEPS: u32;

    /// Its version, from the crate.
    fn version() -> &'static str;

    /// Builds the scene: ground, obstacles, boxes, at rest of the clock.
    fn build(scene: &Scene) -> Result<Self, String>;

    /// Advances one tick of [`crate::TICK_HZ`].
    fn step(&mut self);

    /// Every dynamic body, by creation index.
    fn bodies(&self) -> Vec<BodyState>;

    /// The interpenetration at this moment, when the library tells.
    fn penetration(&self) -> Option<Penetration>;
}
