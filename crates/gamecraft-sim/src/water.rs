//! Water in the simulation: the water areas of the running world, wading and swimming.
//!
//! A character whose feet are below the surface of a water area wades: it keeps the ground
//! under the water and goes slower, by depth, from [`WADE_FREE_DEPTH_M`] (knee-deep: as fast
//! as on dry land) to [`WADE_MAX_DEPTH_M`] (chest-deep: [`WADE_SLOWEST_SHARE`] of its
//! speed). Water deeper than [`WADE_MAX_DEPTH_M`] is refused, as most engines refuse deep
//! water without swimming: a character does not step into it (the step is not taken, as a
//! wall blocks it); one that is in it (placed there, or dropped into it) wades at the slowest
//! share until it is out. Rays, lines of sight and projectiles pass through water unchanged.
//!
//! # Swimming
//!
//! The `swim` block of a `character` component ([`gamecraft_world::Swim`]) switches it on.
//! With the block on (`enabled`, the default is off), a character whose feet are in water
//! deeper than it wades floats at the surface instead of being refused or wading on the bed:
//!
//! - **It floats.** Its feet hang `float_depth_m` under the surface (the water is ground to
//!   it, at that level), so its height follows the water level and not the bed. The default,
//!   1.5 m, is the deepest water a character wades: it wades on until it floats, without a
//!   step.
//! - **It moves at `speed_mps`** over the water plane, along its facing or its course; what
//!   it asks about running or its pace does not count, and a wound to the legs slows it as it
//!   slows a walk.
//! - **It does not crouch, lie down, sprint, jump or fire while it swims.** The stance is
//!   ignored (as for a body on a vault: the character stands up as it goes, and the stance it
//!   asks for counts again on the shore); the jump is refused, as it is for a body that
//!   crouches; a press of `fire` does nothing, as for a body on a vault: it keeps its weapon
//!   up. It gives no footsteps.
//! - **No water is refused to it.** It steps from a bank into deep water whatever the level
//!   of the surface: the surface takes its weight, as the ground takes a step, and it floats
//!   up in the tick it enters.
//! - **It floats from the water it is refused by**, deeper than it wades (1.5 m), whatever
//!   its `float_depth_m`: in shallower water it wades on the bed, as anyone does.
//! - **It walks out** where the water is wadeable again: the bed takes over from the surface
//!   where the water is no deeper than it wades, and from there it wades ashore. A bank more
//!   than a step above the level it floats at is a wall to it: it swims on along the bank to
//!   where the shore is low enough to get out.
//! - **It lands in it.** A fall into deep water lands on the surface at the speed of the
//!   fall, and hurts nobody: a fall is stopped by the ground, and the water there is not the
//!   ground it hit.
//! - **It shows.** `sim.state` and `sim.step` say `swimming: true` of a character in deep
//!   water, and the state hash writes who swims, only while the document has the block: every
//!   world without it hashes as it did.
//!
//! Nothing of it is stored: whether a character swims follows from where its feet are and
//! from the water there. There is no diving (the eye stays above the surface: `float_depth_m`
//! is less than the eye height), no current, no breath (`breath_s` is data for diving, which
//! nothing reads) and no animation: the pose of a swimming body is work on the models, not
//! here. A pack sets the numbers; the engine has the mechanism (`docs/design/water.md`,
//! *Swimming*).
//!
//! The areas come from the world's `water` components ([`gamecraft_world::water_areas`]) in
//! id order; where several cover a point the highest surface counts. Nothing here has a
//! state of its own: the depth follows from the character's position.

use gamecraft_world::{EntityId, WaterArea, World, depth_at};

/// Up to this depth of water, metres, a character walks as fast as on dry land (knee-deep).
pub const WADE_FREE_DEPTH_M: f64 = 0.5;
/// From this depth of water, metres, a character goes at [`WADE_SLOWEST_SHARE`] of its speed
/// (chest-deep on a 1.8 m character), and deeper water is refused, or swum: a character with
/// its `swim` block on floats from this depth.
pub const WADE_MAX_DEPTH_M: f64 = 1.5;
/// The share of its speed a character keeps in water [`WADE_MAX_DEPTH_M`] deep and deeper.
pub const WADE_SLOWEST_SHARE: f64 = 0.4;

/// Every water area of the running world, in id order of their entities.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Waters {
    areas: Vec<WaterArea>,
}

impl Waters {
    /// The water areas of `world`.
    pub(crate) fn of(world: &World) -> Waters {
        Waters {
            areas: gamecraft_world::water_areas(world),
        }
    }

    /// Brings the areas from the entities they were made for to those of `world` for the
    /// entities `ids` (in id order): the same as [`Waters::of`].
    pub(crate) fn renew(&mut self, world: &World, ids: &[EntityId]) {
        self.areas
            .retain(|area| ids.binary_search(&area.entity).is_err());
        for &id in ids {
            let Some(area) = world.entity(id).and_then(gamecraft_world::water_area) else {
                continue;
            };
            let at = self
                .areas
                .partition_point(|other| other.entity < area.entity);
            self.areas.insert(at, area);
        }
    }

    /// Whether the world has no water.
    pub(crate) fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }

    /// The depth of the water over the ground `feet` high at (`x`, `z`): that of the highest
    /// surface covering the point; `None` on dry land.
    pub(crate) fn depth_at(&self, x: f64, z: f64, feet: f64) -> Option<f64> {
        if self.areas.is_empty() {
            return None;
        }
        depth_at(&self.areas, x, z, feet)
    }
}

/// The share of its speed a character keeps with its feet in water `depth` metres deep
/// (`None`: dry land): 1 up to [`WADE_FREE_DEPTH_M`], falling linearly to
/// [`WADE_SLOWEST_SHARE`] at [`WADE_MAX_DEPTH_M`], and that share beyond.
pub fn wade_share(depth: Option<f64>) -> f64 {
    // A depth that is not a number is no water to wade in; an infinite one is deep.
    let Some(depth) = depth.filter(|d| !d.is_nan()) else {
        return 1.0;
    };
    if depth <= WADE_FREE_DEPTH_M {
        return 1.0;
    }
    let over =
        ((depth - WADE_FREE_DEPTH_M) / (WADE_MAX_DEPTH_M - WADE_FREE_DEPTH_M)).clamp(0.0, 1.0);
    1.0 - (1.0 - WADE_SLOWEST_SHARE) * over
}

/// Whether water `depth` metres deep (`None`: dry land) is too deep to step into
/// (deeper than [`WADE_MAX_DEPTH_M`]).
pub fn refused(depth: Option<f64>) -> bool {
    depth.is_some_and(|d| d > WADE_MAX_DEPTH_M)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_falls_with_the_depth_and_stops_at_the_slowest() {
        assert_eq!(wade_share(None), 1.0);
        assert_eq!(wade_share(Some(0.0)), 1.0);
        assert_eq!(wade_share(Some(WADE_FREE_DEPTH_M)), 1.0);
        assert!((wade_share(Some(1.0)) - 0.7).abs() < 1e-12);
        assert!((wade_share(Some(WADE_MAX_DEPTH_M)) - WADE_SLOWEST_SHARE).abs() < 1e-12);
        assert_eq!(wade_share(Some(5.0)), WADE_SLOWEST_SHARE);
        assert_eq!(wade_share(Some(f64::NAN)), 1.0);
        assert_eq!(wade_share(Some(f64::INFINITY)), WADE_SLOWEST_SHARE);
        assert!(!refused(None) && !refused(Some(WADE_MAX_DEPTH_M)));
        assert!(refused(Some(WADE_MAX_DEPTH_M + 1e-9)) && refused(Some(5.0)));
    }
}
