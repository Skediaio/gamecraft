//! Water in the simulation: the water areas of the running world, wading and swimming.
//!
//! A character whose feet are below the surface of a water area wades: it keeps the ground
//! under the water and goes slower, by depth, from [`WADE_FREE_DEPTH_M`] (knee-deep: as fast
//! as on dry land) to [`WADE_MAX_DEPTH_M`] (chest-deep: [`WADE_SLOWEST_SHARE`] of its
//! speed). Water deeper than [`WADE_MAX_DEPTH_M`] is refused, as most engines refuse deep
//! water without swimming: a character does not step into it (the step is not taken, as a
//! wall blocks it); one that is in it (placed there, or dropped into it) wades at the slowest
//! share until it is out. Rays pass through water unchanged (a raycast is not stopped by the
//! surface); lines of sight do not, since 2026-12-09: the length of their way under the
//! surface shortens them (*Sight under water*, below). A projectile does not either, since
//! 2026-12-08: where it lies under the surface it flies through water, which
//! slows it by the drag of its own numbers times the density of water, spends it below
//! [`gamecraft_sim::ballistics::WATER_SPENT_MPS`] and throws a grazing one off its surface
//! ([`gamecraft_sim::ballistics`], *In water*; `docs/design/ballistics.md`).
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
//! - **It lands in it.** A fall into deep water lands on the surface, and costs what
//!   [`crate::falls`] says of a fall into water: by the speed it entered the water with,
//!   nothing up to [`crate::falls::WATER_SAFE_ENTRY_MPS`]. A fall into water too shallow to
//!   swim in is stopped by the bed, as a fall onto the ground is.
//! - **It shows.** `sim.state` and `sim.step` say `swimming: true` of a character in deep
//!   water, and the state hash writes who swims, only while the document has the block: every
//!   world without it hashes as it did.
//!
//! Nothing of it is stored: whether a character swims follows from where its feet are and
//! from the water there. A swimmer floats with its eye above the surface (`float_depth_m` is
//! less than the eye height) and goes under by its input only: diving and the breath it
//! spends there are [`dive`] (*Diving and breath*). A flow of the water carries a swimmer
//! along (*Flow*, below). There is no animation: the pose of a swimming body is work on the
//! models, not here. A pack sets the numbers; the engine has the mechanism
//! (`docs/design/water.md`, *Swimming*).
//!
//! The areas come from the world's `water` components ([`gamecraft_world::water_areas`]) in
//! id order; where several cover a point the highest surface counts. Nothing here has a
//! state of its own: the depth follows from the character's position.

//! # Rivers
//!
//! A water may be a river ([`gamecraft_world::River`], `docs/design/water.md`, *Rivers*): a
//! strip of water along a course whose surface falls from point to point and whose water runs
//! along it, fastest in mid-stream. A river is one more area here ([`Waters`]), asked at a
//! point as every area is ([`gamecraft_world::surface_at`]): its level and flow at the point
//! are those of the nearest piece of its course, and the highest surface still counts where a
//! river meets a lake or the sea. So wading, swimming, the flow, a round's way and a landing
//! read it through the same functions, and nothing in the simulation knows of a course. Only
//! where a round's way is cut at the surface does the shape of the surface matter: an area's
//! is flat and a river's slopes, so a way is looked for the surface of a river station by
//! station ([`gamecraft_world::RiverCourse::crossing`],
//! [`gamecraft_world::RiverCourse::leaving`]).
//!
//! # Flow
//!
//! A `water` component may flow (`flow`, a velocity on the ground plane,
//! [`gamecraft_world::Water::flow`]; `docs/design/water.md`, *Flow*), and the flow carries what
//! is in it. The flow at a point is that of the surface that counts there, as its level is:
//! of two areas that overlap, the highest one's flow, of two as high the first in id order.
//! Still water (`[0, 0]`, the default) carries nothing, and a world without a flow takes none
//! of this path: it moves as it did, to the bit.
//!
//! - **A swimmer is carried by the whole flow**: it moves at its swimming velocity plus the
//!   flow. One that holds still drifts with the water; one that swims against a flow faster
//!   than it swims loses ground.
//! - **A wading character is pushed by a share of the flow that grows with the depth**
//!   ([`wade_flow_share`]): nothing at the surface, [`WADE_FLOW_SHARE`] (half) in water as deep
//!   as it wades, as its feet hold the bed against the rest. The push is part of its step, so
//!   water too deep to wade holds a character without a `swim` block on the bank, as a wall
//!   does, whatever the flow.
//! - **A rigid body in the water** (its base under the surface: a dropped item, a crate, a
//!   vehicle fording) is carried by drag towards the flow's velocity
//!   ([`crate::physics::Physics::drift`], at [`FLOW_DRAG_PER_S`]), applied as an impulse in id
//!   order before every step. A body asleep in flowing water is woken by it, and what the bed
//!   holds back holds back most of it: a crate on the bed only creeps in a slow current and
//!   slides in a fast one, and a ball rolls.
//!
//! Nothing of it is stored: a flow is data of the document, hashed with it only while it is
//! not 0, and where it carried something is in the poses and velocities it wrote.
//!
//! # Splashes
//!
//! What meets the surface going down is said as a `splash` event ([`crate::EventKind::Splash`]),
//! and the effect it raises is the engine's (`docs/design/effects.md`, *A splash*): a
//! projectile whose way crosses the surface of an area, from above, where the ground lies
//! below the level ([`Waters::crossing`]); a character
//! that lands in water, on the surface it floats at or on the bed under it, faster than
//! [`SPLASH_MIN_MPS`] ([`Waters::landing`]). A rigid body meets no water: nothing floats it,
//! so it falls through, and nothing is said of it.
//!
//! # Rounds in water
//!
//! Where a round lies is asked of the same areas: [`Waters::submerged`] says whether a point
//! is under the surface that counts there, over ground that lies below it, as [`Waters::crossing`]
//! does for a way that comes down through it. The flight in water is
//! `gamecraft_sim::ballistics`' (*In water*).
//!
//! # Sight under water
//!
//! A line of sight is shorter under water ([`crate::perception`], `query.line_of_sight`):
//! each metre of its way under the surface of a water takes `1 / visibility_m` of the range
//! from it (`visibility_m` of the `water` component, 10 by default: a clear pond), added over
//! every stretch of the way under water, from either side of the surface, and through several
//! waters one after the other ([`Waters::sight`]). Where the way lies under water is read by
//! the rule of [`Waters::submerged`] at every point of it, in
//! [`gamecraft_world::under_water`]: exact for the flat surface of an area, looked for along
//! the way for the sloped surface of a river. Nothing is seen through `visibility_m` metres of
//! a water, whatever the range. A world without water sees as it did, to the bit.
//! `docs/design/water.md`, *Sight under water*.

use crate::runoff::Runoff;
use gamecraft_world::{EntityId, UnderWater, WaterArea, World, depth_at, under_water};

/// Up to this depth of water, metres, a character walks as fast as on dry land (knee-deep).
pub const WADE_FREE_DEPTH_M: f64 = 0.5;
/// From this depth of water, metres, a character goes at [`WADE_SLOWEST_SHARE`] of its speed
/// (chest-deep on a 1.8 m character), and deeper water is refused, or swum: a character with
/// its `swim` block on floats from this depth.
pub const WADE_MAX_DEPTH_M: f64 = 1.5;
/// The share of its speed a character keeps in water [`WADE_MAX_DEPTH_M`] deep and deeper.
pub const WADE_SLOWEST_SHARE: f64 = 0.4;
/// The share of a water's flow that carries a character wading in water [`WADE_MAX_DEPTH_M`]
/// deep: its feet hold the bed against the other half. In shallower water the share is smaller,
/// in proportion to the depth ([`wade_flow_share`]); a swimmer, whose feet hold nothing, is
/// carried by the whole of it.
pub const WADE_FLOW_SHARE: f64 = 0.5;
/// How fast a rigid body in flowing water takes to the flow's speed: the share of what is left
/// between its own horizontal velocity and the flow's that each tick closes, per second of tick
/// ([`crate::physics::Physics::drift`]): a sixth a tick, so a body nothing holds is within one
/// percent of the flow in half a second, and it never overshoots it.
pub const FLOW_DRAG_PER_S: f64 = 10.0;
/// Slowest landing in water, metres per second downwards, that raises a splash: below it a
/// character steps down rather than falls (a step of the height a character walks off without
/// a jump lands slower, and wading on the bed lands nothing at all).
pub const SPLASH_MIN_MPS: f64 = 1.0;

/// Every water area of the running world, in id order of their entities.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Waters {
    areas: Vec<WaterArea>,
}

impl Waters {
    /// How many water areas there are: the elements a copy copies when it is not shared.
    pub(crate) fn count(&self) -> usize {
        self.areas.len()
    }
    /// How deep the water is at (`x`, `z`) over the ground `ground` (`None`: dry): the deeper
    /// of the water areas' ([`Waters::depth_at`]) and the water on the ground's
    /// ([`Runoff::depth_above`]): what a character wades in. An associated function: it
    /// needs no areas of its own.
    pub(crate) fn depth_with(
        water: &Waters,
        runoff: &Runoff,
        x: f64,
        z: f64,
        ground: f64,
    ) -> Option<f64> {
        let areas = water.depth_at(x, z, ground);
        if runoff.is_empty() {
            return areas;
        }
        let on_ground = runoff.depth_above(x, z, ground);
        if on_ground > 0.0 {
            Some(areas.map_or(on_ground, |depth| depth.max(on_ground)))
        } else {
            areas
        }
    }

    /// The areas as they stand, for what else reads them (the runoff layer).
    pub(crate) fn areas(&self) -> &[WaterArea] {
        &self.areas
    }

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

    /// The area of the entity `id`, when it is water: the river a round lies in, for one.
    #[cfg(test)]
    pub(crate) fn get(&self, id: EntityId) -> Option<&WaterArea> {
        self.areas.iter().find(|area| area.entity == id)
    }

    /// Whether any area flows: only then does a flow carry anything, so a world of still water
    /// (or without water) moves as it did, to the bit. A river that runs flows.
    pub(crate) fn has_flow(&self) -> bool {
        self.areas.iter().any(WaterArea::flows)
    }

    /// How the water flows at (`x`, `z`): the flow of the surface that counts there
    /// ([`gamecraft_world::flow_at`]), `None` where no area covers the point. Still water is
    /// `[0, 0]`.
    pub(crate) fn flow_at(&self, x: f64, z: f64) -> Option<[f64; 2]> {
        if self.areas.is_empty() {
            return None;
        }
        gamecraft_world::flow_at(&self.areas, x, z)
    }

    /// The flow that carries a body whose base is at (`x`, `y`, `z`): the flow of the highest
    /// surface covering (`x`, `z`) when it lies above the body's base; `None` on dry land, over
    /// the water, and in still water. A body is in the water from the first centimetre of it,
    /// as a character's feet are. A river's flow at the point is along its course there.
    pub(crate) fn flow_over(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]> {
        let surface = gamecraft_world::surface_at(&self.areas, x, z)?;
        (surface.level > y && surface.flow != [0.0; 2]).then_some(surface.flow)
    }

    /// The depth of the water over the ground `feet` high at (`x`, `z`): that of the highest
    /// surface covering the point; `None` on dry land.
    pub(crate) fn depth_at(&self, x: f64, z: f64, feet: f64) -> Option<f64> {
        if self.areas.is_empty() {
            return None;
        }
        depth_at(&self.areas, x, z, feet)
    }

    /// Where the way from `from` to `to` crosses the surface of an area going down, with the
    /// area: the first surface below `from`'s height and at or above `to`'s that covers the
    /// crossing and lies over the ground there (`heights`, where there is a terrain: without
    /// one the whole area is water). A river's surface slopes along its course, so the way is
    /// looked for it station by station ([`gamecraft_world::RiverCourse::crossing`]).
    /// `None` when the way meets no surface (it starts under it, ends above it, or crosses
    /// where the ground is at or above the level).
    pub(crate) fn crossing(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        heights: Option<&gamecraft_world::HeightField>,
    ) -> Option<(EntityId, [f64; 3])> {
        if self.areas.is_empty()
            || !from.iter().chain(&to).all(|c| c.is_finite())
            || from[1] <= to[1]
        {
            return None;
        }
        // The highest surface the way comes down through: of areas that overlap, the one that
        // counts at the point ([`gamecraft_world::surface_at`]). The first of the highest, as
        // it chooses.
        let best = self
            .areas
            .iter()
            .filter_map(|area| {
                if let Some(river) = &area.river {
                    return river
                        .crossing(from, to, heights)
                        .map(|point| (area, point, point[1]));
                }
                (from[1] > area.level && to[1] <= area.level)
                    .then(|| {
                        let share = (from[1] - area.level) / (from[1] - to[1]);
                        let point = [
                            from[0] + (to[0] - from[0]) * share,
                            area.level,
                            from[2] + (to[2] - from[2]) * share,
                        ];
                        (area, point, area.level)
                    })
                    .filter(|(area, point, _)| {
                        area.covers(point[0], point[2])
                            && heights.is_none_or(|h| {
                                h.height_at(point[0], point[2])
                                    .is_none_or(|g| g < area.level)
                            })
                    })
            })
            .min_by(|a, b| b.2.total_cmp(&a.2))?;
        Some((best.0.entity, best.1))
    }

    /// What of the straight way from `from` to `to` lies under water
    /// ([`gamecraft_world::under_water`]): the metres under the surface of the waters of the
    /// running world and the murk of the way, what it takes from a sight (*Sight under
    /// water*). `heights` is the ground, where there is a terrain: without one the whole area
    /// is water, as for [`Waters::crossing`]. Nothing without water.
    pub(crate) fn sight(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        heights: Option<&gamecraft_world::HeightField>,
    ) -> UnderWater {
        if self.areas.is_empty() {
            return UnderWater::DRY;
        }
        under_water(&self.areas, from, to, heights)
    }

    /// The water a character landing with its feet at `feet` splashes in: the surface that
    /// counts at (`x`, `z`) when it lies above the feet, with its level. `None` on dry land.
    /// Said too of the feet of a falling body that are under a surface, crossing it or not:
    /// what tells the tick a body entered the water ([`crate::falls`]).
    pub(crate) fn landing(&self, x: f64, z: f64, feet: f64) -> Option<(EntityId, f64)> {
        let surface = gamecraft_world::surface_at(&self.areas, x, z)?;
        (surface.level > feet && surface.level.is_finite())
            .then_some((surface.area.entity, surface.level))
    }

    /// The water a point lies in: the surface that counts at its (`x`, `z`)
    /// ([`gamecraft_world::surface_at`]) when the point lies at or below it and the ground
    /// there lies below the surface (`heights`, where there is a terrain: without one the
    /// whole area is water, as for a [`Waters::crossing`]) and the point is not under that
    /// ground by more than a step: a body at the floor of the world under a pond is in none
    /// of its water (2026-12-28). The rule of `query.ground`, for a point of the air as much
    /// as of the ground: where it says water, a round flies through water. `None` in the air,
    /// under the ground, and for a point that is not finite.
    pub(crate) fn submerged(
        &self,
        position: [f64; 3],
        heights: Option<&gamecraft_world::HeightField>,
    ) -> Option<&WaterArea> {
        if self.areas.is_empty() || !position.iter().all(|c| c.is_finite()) {
            return None;
        }
        let [x, y, z] = position;
        let surface = gamecraft_world::surface_at(&self.areas, x, z)?;
        (y <= surface.level
            && heights.is_none_or(|h| {
                h.height_at(x, z).is_none_or(|ground| {
                    ground < surface.level && ground <= y + crate::STEP_HEIGHT_M
                })
            }))
        .then_some(surface.area)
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

/// The share of a water's flow that carries a character whose feet are in water `depth` metres
/// deep (`None`: dry land): 0 at the surface, growing with the depth to [`WADE_FLOW_SHARE`] in
/// water [`WADE_MAX_DEPTH_M`] deep and beyond. A swimmer is carried by the whole flow, whatever
/// the depth.
pub fn wade_flow_share(depth: Option<f64>) -> f64 {
    // As `wade_share`: a depth that is not a number is no water; an infinite one is deep.
    let Some(depth) = depth.filter(|d| !d.is_nan()) else {
        return 0.0;
    };
    if depth <= 0.0 {
        return 0.0;
    }
    WADE_FLOW_SHARE * (depth / WADE_MAX_DEPTH_M).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(entity: u64, level: f64, outline: Vec<[f64; 2]>) -> WaterArea {
        WaterArea {
            entity: EntityId(entity),
            level,
            outline,
            flow: [0.0, 0.0],
            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
            river: None,
        }
    }

    #[test]
    fn a_sight_is_measured_through_the_waters_that_count() {
        // The pond and the sea of the test below.
        let waters = Waters {
            areas: vec![
                area(1, 0.3, Vec::new()),
                area(
                    2,
                    1.0,
                    vec![[2.0, -20.0], [12.0, -20.0], [12.0, 20.0], [2.0, 20.0]],
                ),
            ],
        };
        // In the pond, from above its surface to a metre under the sea's: the two metres
        // under the pond's surface, 10 m clear.
        assert_eq!(
            waters.sight([7.0, 2.0, 0.0], [7.0, -1.0, 0.0], None),
            UnderWater {
                length_m: 2.0,
                murk: 0.2
            }
        );
        // Outside the pond: the sea's water from 0.3 down.
        let under = waters.sight([20.0, 2.0, 0.0], [20.0, -1.0, 0.0], None);
        assert!((under.length_m - 1.3).abs() < 1e-9, "{under:?}");
        // Without water, nothing.
        assert_eq!(
            Waters::default().sight([0.0, 5.0, 0.0], [0.0, -5.0, 0.0], None),
            UnderWater::DRY
        );
    }

    #[test]
    fn a_point_is_in_the_water_that_counts_at_or_below_its_surface() {
        // A pond 1 m deep from x = 2 to 12, and the sea at 0.3 everywhere. Without a terrain
        // the whole area is water, as for a crossing.
        let waters = Waters {
            areas: vec![
                area(1, 0.3, Vec::new()),
                area(
                    2,
                    1.0,
                    vec![[2.0, -20.0], [12.0, -20.0], [12.0, 20.0], [2.0, 20.0]],
                ),
            ],
        };
        // In the pond: at the surface (the line of `crossing`, which says a way met it
        // there), under it, and as deep as the bed; not above the surface.
        assert_eq!(
            waters.submerged([7.0, 1.0, 0.0], None).map(|a| a.entity),
            Some(EntityId(2))
        );
        assert_eq!(
            waters.submerged([7.0, 0.5, 0.0], None).map(|a| a.level),
            Some(1.0)
        );
        assert_eq!(
            waters.submerged([7.0, -5.0, 19.9], None).map(|a| a.entity),
            Some(EntityId(2))
        );
        assert!(waters.submerged([7.0, 1.5, 0.0], None).is_none());
        // Outside the pond the sea counts; where both cover a point, the highest surface.
        assert_eq!(
            waters.submerged([20.0, 0.2, 0.0], None).map(|a| a.entity),
            Some(EntityId(1))
        );
        assert!(waters.submerged([20.0, 0.31, 0.0], None).is_none());
        // Nothing of the kind without water, or for a point that is not finite.
        assert!(Waters::default().submerged([0.0, 0.0, 0.0], None).is_none());
        assert!(waters.submerged([f64::NAN, 0.0, 0.0], None).is_none());
        assert!(waters.submerged([f64::INFINITY; 3], None).is_none());
    }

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

    #[test]
    fn the_flow_share_grows_with_the_depth_to_half_and_no_further() {
        assert_eq!(wade_flow_share(None), 0.0);
        assert_eq!(wade_flow_share(Some(0.0)), 0.0);
        assert_eq!(wade_flow_share(Some(-1.0)), 0.0);
        assert!((wade_flow_share(Some(WADE_FREE_DEPTH_M)) - WADE_FLOW_SHARE / 3.0).abs() < 1e-12);
        assert!((wade_flow_share(Some(1.0)) - WADE_FLOW_SHARE / 1.5).abs() < 1e-12);
        assert_eq!(wade_flow_share(Some(WADE_MAX_DEPTH_M)), WADE_FLOW_SHARE);
        assert_eq!(wade_flow_share(Some(5.0)), WADE_FLOW_SHARE);
        assert_eq!(wade_flow_share(Some(f64::NAN)), 0.0);
        assert_eq!(wade_flow_share(Some(f64::INFINITY)), WADE_FLOW_SHARE);
    }
}
