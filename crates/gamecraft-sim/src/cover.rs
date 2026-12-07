//! Cover: where a character can stand so that the threats it knows of cannot see it, neither
//! its eyes nor its chest, and from where it can step out to fire (`query.cover`; a behaviour
//! with `cover_search_m`,
//! `docs/design/ai.md`); and **concealment** (2026-12-04): where the leaves of the plants
//! along the threats' lines of sight take that sight away, for a character that finds no
//! cover.
//!
//! The query is a position picker, deterministic and on a budget:
//!
//! 1. **Candidates**, at most [`MAX_COVER_CANDIDATES`], in this order: where it stands; eight
//!    points [`COVER_CLEARANCE_M`] beyond its radius around every solid shape and solid model
//!    near it (a box's four sides and four corners, eight points around a round solid), the
//!    solids nearest it first and by id among equals (so the cap leaves out the farthest, not
//!    the ones made last; asked for a bound, a solid counts nearer by half of how far it lies
//!    on towards the place to make progress towards, so that the cap keeps the solids ahead
//!    too); for at most [`MAX_PLANT_CANDIDATES`] plants near it whose crown
//!    covers a standing character's chest (a bush, a hedge: not a tree whose leaves begin
//!    above it, nor grass), in the plants' id order, the plant's own position (in it) and a
//!    point clear of its crown on the side away from the first threat (behind it); and two
//!    rings of [`RING_SAMPLES`] points at half and all of the search radius (they find the
//!    relief of the terrain). Only points within the search radius whose circle overlaps no
//!    solid count. A point stands on the terrain (or at the character's height without one).
//! 2. **Protection**: the share of the threats (at most [`MAX_COVER_THREATS`]) that cannot
//!    see the point, as a character is seen ([`crate::perception`]): the lines of sight from
//!    the threat to the point's eyes *and* to its chest are both blocked, by the terrain or
//!    any shape or model ([`ray::line_of_sight_in`], through the spatial index: the same rays
//!    as the simulation's sight and its rounds). A place that hides only the chest (a post, a
//!    wall to the neck, the gap of a lattice at eye height) is no cover: the threat sees the
//!    character there and fires (2026-12-06).
//! 3. **Concealment**, 0 to 1: over the same threats, the mean of what the plants leave of
//!    the threat's sight of the point: `1 - visibility`, the visibility of
//!    [`vegetation::visibility`] on the best of the lines from the threat's point to the
//!    point's eyes and to its chest (as a character's sight counts the leaves), 0 with no
//!    leaf in the way and without a table of species. A character in a bush is seen from
//!    outside only within the small share of the range the leaves leave; it sees out better
//!    than it is seen (the seer's own crown hides little of what it sees outward).
//! 4. **A first score**: `2 * (protection + w * concealment) - 0.5 * distance / radius -
//!    crowding`, with `w` the ask's `concealment_weight` (a behaviour's: 0.5 by default, so
//!    that what hides it fully is worth half a wall), and crowding the sum over the friends
//!    of `1 - distance / FRIEND_SPACING_M` within [`FRIEND_SPACING_M`].
//! 5. **The way there**, for the [`MAX_PATH_CHECKS`] best, and, when the ask names a place
//!    `towards` (a team's bound, [`CoverAsk::towards`]), for as many more among the covers
//!    to bound to that gain the most ground towards it, in steps of
//!    [`crate::teams::BOUND_BAND_M`], of equal step the nearer (the best covers by score are
//!    the nearest ones, and a row of cover ahead never was among them: a team could not bound
//!    through two rows, 2026-12-07): clear at knee height ([`KNEE_HEIGHT_M`], against solids
//!    only), straight or round one or two corners of the solid in the way; the distance is
//!    then the length of that way, and a point it cannot reach scores [`UNREACHABLE_PENALTY`]
//!    less.
//! 6. **A peek**, for the best it can reach among those ([`MAX_PEEK_CHECKS`] at least; with
//!    `towards`, every one of them whose way was checked): the point itself when its eyes see
//!    the first threat over the cover (it stands up to fire), else the first point stepped
//!    sideways by [`PEEK_STEPS_M`] (left, then right) from which they do, tested
//!    [`PEEK_MARGIN_M`] short of it so that it also sees from where it stops; a point with a
//!    peek scores 1 more.
//!
//! Every candidate says which shape protects it ([`CoverPoint::protected_by`]: the solid that
//!    blocks the lines of the most threats it is hidden from; none for the relief of the
//!    terrain, and for a place no threat is hidden from).
//!
//! The candidates come back best first (equal scores keep the order they were made in). A
//! behaviour chooses among them with cover before concealment ([`crate::ai::keep_or_switch`]):
//! the best reachable candidate that protects from any threat, and only without one the best
//! that conceals at least [`MIN_CONCEALMENT`]. A member of a team that bounds chooses among
//! them by what bounding needs ([`crate::behaviour`], *Teams*). A read: nothing of it is in
//! the state hash.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::Portable;
use gamecraft_world::{EntityId, HeightField, World};
use serde::Serialize;

use crate::index::SpatialIndex;
use crate::ray;
use crate::solid::Solids;
use crate::vegetation::{self, PlantSpecies};

/// How far beyond the character's radius the points around a solid lie, metres.
pub const COVER_CLEARANCE_M: f64 = 0.3;
/// Points on each of the two sample rings.
pub const RING_SAMPLES: usize = 12;
/// Most candidates one query makes.
pub const MAX_COVER_CANDIDATES: usize = 64;
/// Most threats one query weighs.
pub const MAX_COVER_THREATS: usize = 4;
/// Most candidates whose way there one query checks.
pub const MAX_PATH_CHECKS: usize = 8;
/// Most candidates whose peek one query looks for.
pub const MAX_PEEK_CHECKS: usize = 8;
/// The sideways steps of a peek, metres, tried in this order.
pub const PEEK_STEPS_M: [f64; 3] = [0.75, 1.5, 2.5];
/// How short of a peek's step its eyes are tested, metres: a character stops within a step's
/// arrival of the point, and must see from there too.
pub const PEEK_MARGIN_M: f64 = 0.25;
/// Within this distance of a friend a point is crowded, metres.
pub const FRIEND_SPACING_M: f64 = 3.0;
/// The height above the feet at which the way to a point is checked, metres (above a step).
pub const KNEE_HEIGHT_M: f64 = 0.5;
/// The search radius of `query.cover` when neither the call nor a behaviour gives one, metres.
pub const DEFAULT_COVER_SEARCH_M: f64 = 15.0;
/// What a point it cannot reach loses of its score.
pub const UNREACHABLE_PENALTY: f64 = 10.0;
/// Most plants one query makes candidates of (two points each: in it and behind it).
pub const MAX_PLANT_CANDIDATES: usize = 16;
/// The concealment a candidate must give to be taken without any cover: the threats' sight
/// of it halved at least.
pub const MIN_CONCEALMENT: f64 = 0.5;
/// Weight of concealment in the score when the ask gives none (a behaviour's default).
pub const DEFAULT_CONCEALMENT_WEIGHT: f64 = 0.5;
/// Weight of protection in the score.
const W_PROTECTION: f64 = 2.0;
/// Weight of the way's length (over the search radius) in the score.
const W_DISTANCE: f64 = 0.5;
/// Weight of crowding in the score.
const W_CROWDING: f64 = 1.0;
/// What a peek adds to the score.
const W_PEEK: f64 = 1.0;

/// Where a candidate comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverSource {
    /// Where the character stands.
    Here,
    /// Around a solid shape or model.
    Solid,
    /// A ring sample.
    Ring,
    /// In a plant, or behind it as seen from the first threat.
    Plant,
}

/// A threat a cover is weighed against: a point it sees from (and is fired at), and the entity
/// it is, which does not block its own view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Threat {
    /// The point, world metres: where a character sees from (its eyes, as `query.cover` takes
    /// an entity), else where it is known to be.
    pub point: [f64; 3],
    /// The entity, `None` for a bare point.
    pub entity: Option<EntityId>,
}

/// What a cover query asks.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverAsk<'a> {
    /// The character looking for cover, which blocks nothing; `None` for a bare position.
    pub me: Option<EntityId>,
    /// Where it stands (its feet), world metres.
    pub feet: [f64; 3],
    /// How tall it is there, metres (its stance's height: what overlaps a solid).
    pub height_m: f64,
    /// The height of its chest above its feet, metres, as its posture puts it.
    pub chest_m: f64,
    /// The height of its eyes above its feet, metres, as its posture puts it.
    pub eye_m: f64,
    /// Its radius, metres.
    pub radius_m: f64,
    /// How far around itself it looks, metres.
    pub search_m: f64,
    /// The threats, most important first.
    pub threats: &'a [Threat],
    /// Where its friends stand (or are going), `[x, z]`.
    pub friends: &'a [[f64; 2]],
    /// How much concealment counts against protection in the score: the behaviour's
    /// `concealment_weight` ([`DEFAULT_CONCEALMENT_WEIGHT`] without one).
    pub concealment_weight: f64,
    /// A place to make progress towards, the next cover of a team's bound looked for (a
    /// threat's last known place): besides the best candidates by score, the way to and the
    /// peek of the [`MAX_PATH_CHECKS`] that gain the most ground towards it among the covers
    /// to bound to are looked for, and the solids ahead count nearer when the candidates are
    /// capped. `None` for the cycle of a character on its own and for `query.cover`.
    pub towards: Option<[f64; 3]>,
}

/// One scored candidate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CoverPoint {
    /// Where to stand (the feet), world metres.
    pub point: [f64; 3],
    /// Where it comes from.
    pub source: CoverSource,
    /// The share of the threats that cannot see it there, neither its eyes nor its chest, 0 to 1.
    pub protection: f64,
    /// What the plants along the threats' lines of sight take away, 0 to 1 (the mean over
    /// the threats of `1 - visibility`); 0 with no leaf in the way.
    pub concealment: f64,
    /// The way there, metres (straight until the way is checked).
    pub distance_m: f64,
    /// The corners the way goes round, in order (none when it is straight).
    pub via: [Option<[f64; 3]>; 2],
    /// Whether it can get there; `None` when that was not checked (outside the budget).
    pub reachable: Option<bool>,
    /// Where it steps to fire at the first threat; `None` when there is no such place or it
    /// was not looked for.
    pub peek: Option<[f64; 3]>,
    /// How crowded the point is with friends.
    pub crowding: f64,
    /// The score; higher is better.
    pub score: f64,
    /// The solid that protects it: the entity whose shape or model blocks the lines of the
    /// most threats it is hidden from (`None` where the terrain does, or no threat is hidden;
    /// before the point is weighed, always).
    pub protected_by: Option<EntityId>,
    /// The solid the point was made around (`source: Solid`); `None` for every other source.
    pub around: Option<EntityId>,
}

/// The unit bearing on the ground from `from` to `to`; `None` for a `to` that is not finite
/// or lies where `from` stands. Progress towards a place is measured along it, not as the
/// distance closed to that place: the distance closed favours every step in on it, and the
/// members of a team converged on the place an enemy was seen at (2026-12-07).
pub(crate) fn bearing(from: [f64; 3], to: [f64; 3]) -> Option<[f64; 2]> {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let d = (dx * dx + dz * dz).sqrt();
    (d.is_finite() && d > 0.0).then_some([dx / d, dz / d])
}

/// How far behind its solid a candidate lies as `threat` sees it: metres along the threat's
/// line to the point, positive where the solid stands between the threat and the point (a
/// point on the solid's far side), negative on its near side, about nought beside its ends.
/// `None` for a point that rings no solid or a threat at the point itself.
pub(crate) fn shelter_m(
    solids: &crate::solid::Solids,
    c: &CoverPoint,
    threat: [f64; 3],
) -> Option<f64> {
    let solid = solids
        .with_owners()
        .find(|(id, _)| Some(*id) == c.around)
        .map(|(_, s)| s)?;
    let [cx, cz] = solid.centre();
    let (vx, vz) = (c.point[0] - threat[0], c.point[2] - threat[2]);
    let len = (vx * vx + vz * vz).sqrt();
    if !(len.is_finite() && len > 0.0) {
        return None;
    }
    let along = ((c.point[0] - cx) * vx + (c.point[2] - cz) * vz) / len;
    along.is_finite().then_some(along)
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The whole query (see the module docs) on a world that is not running: the shapes and
/// models of `world`, an index built for it with the plants of `plants` (a session's table of
/// species: what a simulation is handed), and the concealment they give.
pub fn evaluate_world(
    world: &World,
    heights: Option<&HeightField>,
    plants: &BTreeMap<String, PlantSpecies>,
    ask: &CoverAsk<'_>,
) -> Vec<CoverPoint> {
    let mut solids = Solids::default();
    for entity in world.entities() {
        solids.add(world, entity);
    }
    let index = SpatialIndex::build_with_plants(world, std::sync::Arc::new(plants.clone()));
    evaluate(world, heights, Some(&index), &solids, plants, ask)
}

/// The whole query (see the module docs) with the shapes and models `solids` of the world, its
/// index and the plant species `plants` the engine handed over (empty: nothing conceals).
/// Empty without threats or with a position or sizes that are not finite.
pub(crate) fn evaluate(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    solids: &Solids,
    plants: &BTreeMap<String, PlantSpecies>,
    ask: &CoverAsk<'_>,
) -> Vec<CoverPoint> {
    let threats: Vec<Threat> = ask
        .threats
        .iter()
        .filter(|t| t.point.iter().all(|v| v.is_finite()))
        .take(MAX_COVER_THREATS)
        .copied()
        .collect();
    let sane = ask.feet.iter().all(|v| v.is_finite())
        && [
            ask.height_m,
            ask.chest_m,
            ask.eye_m,
            ask.radius_m,
            ask.search_m,
        ]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0)
        && ask.search_m > 0.0;
    if threats.is_empty() || !sane {
        return Vec::new();
    }
    let solid_ids: BTreeSet<EntityId> = solids.with_owners().map(|(id, _)| id).collect();
    let picker = Picker {
        world,
        heights,
        index,
        solids,
        plants,
        ask,
        threats: &threats,
        solid_ids,
    };
    picker.run()
}

struct Picker<'a> {
    world: &'a World,
    heights: Option<&'a HeightField>,
    index: Option<&'a SpatialIndex>,
    solids: &'a Solids,
    plants: &'a BTreeMap<String, PlantSpecies>,
    ask: &'a CoverAsk<'a>,
    threats: &'a [Threat],
    solid_ids: BTreeSet<EntityId>,
}

impl Picker<'_> {
    fn run(&self) -> Vec<CoverPoint> {
        let mut points: Vec<CoverPoint> = self
            .candidates()
            .into_iter()
            .filter_map(|(xz, source, around)| self.weigh(xz, source, around))
            .collect();
        sort_best_first(&mut points);
        let search = self.ask.search_m;
        let w = self.concealment_weight();
        let checked = self.checked(&points);
        for &i in &checked {
            let Some(c) = points.get_mut(i) else {
                continue;
            };
            let (reachable, via, length) = self.way(c.point);
            c.reachable = Some(reachable);
            c.via = via;
            c.distance_m = length;
            c.score = W_PROTECTION * (c.protection + w * c.concealment)
                - W_DISTANCE * length / search
                - W_CROWDING * c.crowding
                - if reachable { 0.0 } else { UNREACHABLE_PENALTY };
        }
        sort_best_first(&mut points);
        // The peeks, best first, of the candidates whose way was checked and that can be
        // reached: at most [`MAX_PEEK_CHECKS`], and with a `towards` every one of them (the
        // budget of a bound is at most twice the cycle's).
        let mut order: Vec<(f64, usize)> = checked
            .into_iter()
            .filter_map(|i| points.get(i).map(|c| (score_key(c), i)))
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, i) in order {
            let Some(c) = points.get_mut(i) else {
                continue;
            };
            if c.reachable != Some(true) {
                continue;
            }
            c.peek = self.peek(c.point);
            if c.peek.is_some() {
                c.score += W_PEEK;
            }
        }
        sort_best_first(&mut points);
        points
    }

    /// Whether a candidate is a cover to bound to: it rings a solid and lies at least
    /// [`crate::teams::BOUND_BEHIND_M`] behind the solid's centre as `threat` sees it (that it
    /// is protected is asked in the score, and by the member that chooses). A point on the
    /// enemy's side of a wall is protected too where a further row shades it, and by progress
    /// it comes first: a bound there is a bound past the row, into the open.
    fn a_bound_cover(&self, c: &CoverPoint, threat: [f64; 3]) -> bool {
        c.around.is_some()
            && shelter_m(self.solids, c, threat).is_some_and(|s| s >= crate::teams::BOUND_BEHIND_M)
    }

    /// The candidates whose way is checked (and whose peek is looked for when they can be
    /// reached): the [`MAX_PATH_CHECKS`] best by score, and, when the ask names a `towards`
    /// (the next cover of a team's bound), as many more among the covers to bound to
    /// ([`Picker::a_bound_cover`]) that gain the most ground towards it: by step of
    /// [`crate::teams::BOUND_BAND_M`] of progress, of equal step the nearer, then the order
    /// they were made in. The best by score are the nearest: with cover in depth, the row
    /// ahead was never among them, and its way was never checked (2026-12-07).
    fn checked(&self, points: &[CoverPoint]) -> Vec<usize> {
        let mut checked: Vec<usize> = (0..points.len().min(MAX_PATH_CHECKS)).collect();
        let Some(towards) = self.ask.towards.filter(|p| p.iter().all(|v| v.is_finite())) else {
            return checked;
        };
        let Some(bearing) = bearing(self.ask.feet, towards) else {
            return checked;
        };
        let progress = |c: &CoverPoint| {
            (c.point[0] - self.ask.feet[0]) * bearing[0]
                + (c.point[2] - self.ask.feet[2]) * bearing[1]
        };
        // Progress in steps of [`crate::teams::BOUND_BAND_M`]: covers that gain as much count
        // as equals, and the nearest is checked first, as the member chooses (a bound takes
        // the shorter way, the taking of cover the nearest). Not by score: a member's own wall
        // points, crowded by the covers next to them, lost the forward set to the far ones
        // (2026-12-07).
        let band = |p: f64| (p / crate::teams::BOUND_BAND_M).floor();
        let mut forward: Vec<(f64, f64, usize)> = points
            .iter()
            .enumerate()
            .filter(|(_, c)| self.a_bound_cover(c, towards))
            .map(|(i, c)| (band(progress(c)), c.distance_m, i))
            .collect();
        forward.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        for (_, _, i) in forward.into_iter().take(MAX_PATH_CHECKS) {
            if !checked.contains(&i) {
                checked.push(i);
            }
        }
        checked.sort_unstable();
        checked
    }

    /// The candidate points `[x, z]` with their source and, around a solid, that solid, in
    /// the order of the module docs.
    fn candidates(&self) -> Vec<([f64; 2], CoverSource, Option<EntityId>)> {
        let [fx, _, fz] = self.ask.feet;
        let search = self.ask.search_m;
        let mut out = vec![([fx, fz], CoverSource::Here, None)];
        let within = |p: [f64; 2]| {
            let (dx, dz) = (p[0] - fx, p[1] - fz);
            (dx * dx + dz * dz).sqrt() <= search
        };
        let clearance = self.ask.radius_m + COVER_CLEARANCE_M;
        // The solids nearest the character first (equals: the lower id). Where more solids
        // are near than the cap has points for, it is the farthest that go without, not the
        // ones made last (2026-12-07: the last row of a team's three rows of walls was made
        // last, and was never a candidate). Asked for a bound ([`CoverAsk::towards`]), a solid
        // counts nearer by half of how far it lies on towards the place to make progress
        // towards: from behind the second of three rows every wall of the two rows behind and
        // beside was nearer than the row ahead, took the whole cap, and the query never saw
        // the cover to bound to (2026-12-07).
        let bearing = self.ask.towards.and_then(|t| bearing(self.ask.feet, t));
        let mut near: Vec<(f64, EntityId, &crate::solid::Solid)> = self
            .solids
            .with_owners()
            .filter_map(|(id, s)| {
                let [cx, cz] = s.centre();
                let d = horizontal(self.ask.feet, [cx, self.ask.feet[1], cz]);
                let d = match bearing {
                    Some([ux, uz]) if d.is_finite() => d - ((cx - fx) * ux + (cz - fz) * uz) / 2.0,
                    _ => d,
                };
                d.is_finite().then_some((d, id, s))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, owner, s) in near {
            let [cx, cz] = s.centre();
            let (dx, dz) = (cx - fx, cz - fz);
            if (dx * dx + dz * dz).sqrt() > search + s.reach() + clearance {
                continue;
            }
            for p in s.around(clearance) {
                if out.len() >= MAX_COVER_CANDIDATES {
                    return out;
                }
                if within(p) {
                    out.push((p, CoverSource::Solid, Some(owner)));
                }
            }
        }
        // In and behind the plants whose crown covers a chest: concealment (the module docs).
        // A weight of 0 leaves the leaves out of it altogether: the list is the one without a
        // table of species.
        if !self.plants.is_empty()
            && self.concealment_weight() > 0.0
            && let Some(index) = self.index
        {
            let mut plants = 0;
            for id in index.near([fx, fz], search) {
                if plants >= MAX_PLANT_CANDIDATES || out.len() >= MAX_COVER_CANDIDATES {
                    break;
                }
                let Some(e) = self.world.entity(id) else {
                    continue;
                };
                let Some((centre, axes)) = self.bush(e) else {
                    continue;
                };
                plants += 1;
                let mut points = vec![[e.position[0], e.position[2]]];
                if let Some(t) = self.threats.first() {
                    // Behind the crown, as the first threat sees it: just clear of the leaves.
                    let (dx, dz) = (centre[0] - t.point[0], centre[2] - t.point[2]);
                    let d = (dx * dx + dz * dz).sqrt();
                    if d.is_finite() && d > 0.0 {
                        let clear = axes[0] + self.ask.radius_m + COVER_CLEARANCE_M;
                        points.push([centre[0] + dx / d * clear, centre[2] + dz / d * clear]);
                    }
                }
                for p in points {
                    if out.len() >= MAX_COVER_CANDIDATES {
                        return out;
                    }
                    if within(p) {
                        out.push((p, CoverSource::Plant, None));
                    }
                }
            }
        }
        for r in [search / 2.0, search] {
            for i in 0..RING_SAMPLES {
                if out.len() >= MAX_COVER_CANDIDATES {
                    return out;
                }
                let angle = std::f64::consts::TAU * i as f64 / RING_SAMPLES as f64;
                let (s, c) = angle.psin_cos();
                out.push(([fx + r * c, fz + r * s], CoverSource::Ring, None));
            }
        }
        out
    }

    /// The crown of `e` where a character can hide: a plant of a species the table knows whose
    /// crown covers a standing character's chest (it begins at or below the chest and ends at
    /// or above it), as `(centre, semi-axes)`.
    fn bush(&self, e: &gamecraft_world::Entity) -> Option<([f64; 3], [f64; 3])> {
        let known = e
            .plant()
            .and_then(|plant| self.plants.get(&plant.species))?;
        let (centre, axes) = vegetation::crown(e, known)?;
        let chest = e.position[1] + self.ask.chest_m;
        (centre[1] - axes[1] <= chest && centre[1] + axes[1] >= chest).then_some((centre, axes))
    }

    /// The weight of concealment in the score: the ask's, within 0 to 1; a number that is not
    /// one is the default.
    fn concealment_weight(&self) -> f64 {
        let w = self.ask.concealment_weight;
        if w.is_finite() {
            w.clamp(0.0, 1.0)
        } else {
            DEFAULT_CONCEALMENT_WEIGHT
        }
    }

    /// The feet at `[x, z]`: on the terrain, or at the character's height without one.
    fn stand(&self, [x, z]: [f64; 2]) -> [f64; 3] {
        let y = self
            .heights
            .and_then(|h| h.height_at(x, z))
            .unwrap_or(self.ask.feet[1]);
        [x, y, z]
    }

    /// Whether a character standing at `feet` overlaps a solid.
    fn blocked(&self, feet: [f64; 3]) -> bool {
        self.solids.with_owners().any(|(_, s)| {
            s.push(
                [feet[0], feet[2]],
                self.ask.radius_m,
                feet[1],
                self.ask.height_m,
            )
            .is_some()
        })
    }

    /// A candidate with its protection, the shape that gives it, crowding and first score;
    /// `None` where it cannot stand. Two lines are cast per threat (eyes and chest), twice the
    /// rays of the chest alone: a query stays well within its budget ([`MAX_COVER_CANDIDATES`]
    /// candidates, [`MAX_COVER_THREATS`] threats).
    fn weigh(
        &self,
        xz: [f64; 2],
        source: CoverSource,
        around: Option<EntityId>,
    ) -> Option<CoverPoint> {
        let feet = self.stand(xz);
        if !feet.iter().all(|v| v.is_finite()) || self.blocked(feet) {
            return None;
        }
        let chest = [feet[0], feet[1] + self.ask.chest_m, feet[2]];
        let eyes = [feet[0], feet[1] + self.ask.eye_m, feet[2]];
        // Seen as the simulation sees a character: by its eyes or by its chest. What hides
        // one only is no cover. Of a threat it is hidden from, the solid that hides it: the
        // one in the way of the line to its eyes, else the one in the way of the line to its
        // chest.
        let mut hidden = 0usize;
        let mut blockers: BTreeMap<EntityId, usize> = BTreeMap::new();
        for t in self.threats {
            let to_eyes = self.sight(t, eyes);
            let to_chest = self.sight(t, chest);
            // Hidden as `sees` is false: blocked by a solid or by the relief, or a line too
            // far to measure.
            let hidden_from =
                |s: &Option<ray::Sight>| !s.as_ref().is_some_and(|s| s.blocked_by.is_none());
            if !(hidden_from(&to_eyes) && hidden_from(&to_chest)) {
                continue;
            }
            hidden += 1;
            // The solid in the way of the line to its eyes, else of the line to its chest;
            // none where the relief of the terrain blocks.
            let blocker = to_eyes
                .as_ref()
                .and_then(|s| s.blocked_by.as_ref())
                .or_else(|| to_chest.as_ref().and_then(|s| s.blocked_by.as_ref()))
                .and_then(|found| found.entity);
            if let Some(id) = blocker {
                *blockers.entry(id).or_default() += 1;
            }
        }
        let protection = hidden as f64 / self.threats.len().max(1) as f64;
        let protected_by = blockers
            .iter()
            .max_by(|(id_a, a), (id_b, b)| a.cmp(b).then(id_b.cmp(id_a)))
            .map(|(id, _)| *id);
        let concealment = self.concealment(chest);
        let crowding: f64 = self
            .ask
            .friends
            .iter()
            .map(|f| {
                let d = horizontal(feet, [f[0], 0.0, f[1]]);
                (1.0 - d / FRIEND_SPACING_M).max(0.0)
            })
            .sum();
        let distance_m = horizontal(self.ask.feet, feet);
        let score = W_PROTECTION * (protection + self.concealment_weight() * concealment)
            - W_DISTANCE * distance_m / self.ask.search_m
            - W_CROWDING * crowding;
        Some(CoverPoint {
            point: feet,
            source,
            protection,
            concealment,
            distance_m,
            via: [None, None],
            reachable: None,
            peek: None,
            crowding,
            score,
            protected_by,
            around,
        })
    }

    /// The threat's line of sight to `to` ([`ray::line_of_sight_in`]): the solid in the way,
    /// if a shape or model blocks it. The threat and the character itself block nothing.
    fn sight(&self, t: &Threat, to: [f64; 3]) -> Option<ray::Sight> {
        let me = self.ask.me;
        ray::line_of_sight_in(self.world, self.heights, self.index, t.point, to, |id| {
            Some(id) == me || Some(id) == t.entity
        })
    }

    /// Whether the threat sees `to`: a clear line of sight, the threat and the character
    /// itself blocking nothing.
    fn sees(&self, t: &Threat, to: [f64; 3]) -> bool {
        self.sight(t, to).is_some_and(|s| s.blocked_by.is_none())
    }

    /// What the plants take away from the threats' sight of a character standing with its
    /// chest at `chest` (the module docs): the mean over the threats of `1 - visibility`, the
    /// visibility of the better of the lines from the threat's point to its eyes and to its
    /// chest, as a character's sight counts the leaves; 0 without a table of species.
    fn concealment(&self, chest: [f64; 3]) -> f64 {
        if self.plants.is_empty() {
            return 0.0;
        }
        let eyes = [
            chest[0],
            chest[1] + self.ask.eye_m - self.ask.chest_m,
            chest[2],
        ];
        let sum: f64 = self
            .threats
            .iter()
            .map(|t| {
                let seen = [eyes, chest]
                    .into_iter()
                    .map(|to| {
                        vegetation::visibility(self.world, self.index, self.plants, t.point, to)
                    })
                    .fold(0.0, f64::max);
                if seen.is_finite() { 1.0 - seen } else { 0.0 }
            })
            .sum();
        let mean = sum / self.threats.len().max(1) as f64;
        if mean.is_finite() {
            mean.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Whether the way from feet `a` to feet `b` at knee height is clear of solids; else the
    /// entity of the solid in the way, `None` when the line could not be measured.
    fn clear(&self, a: [f64; 3], b: [f64; 3]) -> Result<(), Option<EntityId>> {
        let me = self.ask.me;
        let from = [a[0], a[1] + KNEE_HEIGHT_M, a[2]];
        let to = [b[0], b[1] + KNEE_HEIGHT_M, b[2]];
        let solids = &self.solid_ids;
        match ray::line_of_sight_in(self.world, None, self.index, from, to, |id| {
            Some(id) == me || !solids.contains(&id)
        }) {
            Some(s) => match s.blocked_by {
                None => Ok(()),
                Some(found) => Err(found.entity),
            },
            None => Err(None),
        }
    }

    /// Whether it can walk to `to`, round which corners (one or two of the solid in the way),
    /// and how far that is. The shortest way wins; on a tie the first found.
    fn way(&self, to: [f64; 3]) -> (bool, [Option<[f64; 3]>; 2], f64) {
        let from = self.ask.feet;
        let straight = horizontal(from, to);
        let in_the_way = match self.clear(from, to) {
            Ok(()) => return (true, [None, None], straight),
            Err(None) => return (false, [None, None], straight),
            Err(Some(id)) => id,
        };
        let clearance = self.ask.radius_m + COVER_CLEARANCE_M;
        let corners: Vec<[f64; 3]> = self
            .solids
            .with_owners()
            .filter(|(id, _)| *id == in_the_way)
            .flat_map(|(_, s)| s.around(clearance).into_iter().skip(4))
            .map(|c| self.stand(c))
            .filter(|c| !self.blocked(*c))
            .collect();
        type Way = Option<([Option<[f64; 3]>; 2], f64)>;
        let mut best: Way = None;
        let consider = |best: &mut Way, via: [Option<[f64; 3]>; 2], length: f64| {
            if best.is_none_or(|(_, l)| length < l) {
                *best = Some((via, length));
            }
        };
        let from_ok: Vec<bool> = corners
            .iter()
            .map(|c| self.clear(from, *c).is_ok())
            .collect();
        let to_ok: Vec<bool> = corners.iter().map(|c| self.clear(*c, to).is_ok()).collect();
        for (i, c) in corners.iter().enumerate() {
            if from_ok.get(i) == Some(&true) && to_ok.get(i) == Some(&true) {
                consider(
                    &mut best,
                    [Some(*c), None],
                    horizontal(from, *c) + horizontal(*c, to),
                );
            }
        }
        if best.is_none() {
            for (i, a) in corners.iter().enumerate() {
                if from_ok.get(i) != Some(&true) {
                    continue;
                }
                for (j, b) in corners.iter().enumerate() {
                    if i == j || to_ok.get(j) != Some(&true) || self.clear(*a, *b).is_err() {
                        continue;
                    }
                    consider(
                        &mut best,
                        [Some(*a), Some(*b)],
                        horizontal(from, *a) + horizontal(*a, *b) + horizontal(*b, to),
                    );
                }
            }
        }
        match best {
            Some((via, length)) => (true, via, length),
            None => (false, [None, None], straight),
        }
    }

    /// Where it steps from cover at `p` to see the first threat: `p` itself when its eyes
    /// see it there, else the first point stepped sideways from which the eyes see it, tested
    /// [`PEEK_MARGIN_M`] short of the step (the threat's view of the eyes is the eyes' view
    /// of the threat).
    fn peek(&self, p: [f64; 3]) -> Option<[f64; 3]> {
        let t = self.threats.first()?;
        let eye = |f: [f64; 3]| [f[0], f[1] + self.ask.eye_m, f[2]];
        if self.sees(t, eye(p)) {
            return Some(p);
        }
        let (dx, dz) = (t.point[0] - p[0], t.point[2] - p[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if !(d.is_finite() && d > 0.0) {
            return None;
        }
        let side = [-dz / d, dx / d];
        for step in PEEK_STEPS_M {
            for sign in [1.0, -1.0] {
                let q = self.stand([p[0] + sign * step * side[0], p[2] + sign * step * side[1]]);
                let short = (step - PEEK_MARGIN_M).max(0.0);
                let r = self.stand([p[0] + sign * short * side[0], p[2] + sign * short * side[1]]);
                if !q.iter().all(|v| v.is_finite())
                    || !r.iter().all(|v| v.is_finite())
                    || self.blocked(q)
                    || self.blocked(r)
                    || self.clear(p, q).is_err()
                {
                    continue;
                }
                if self.sees(t, eye(r)) {
                    return Some(q);
                }
            }
        }
        None
    }
}

/// Sorts best first; equal scores (and any score that is not a number, last) keep their
/// order.
fn sort_best_first(points: &mut [CoverPoint]) {
    points.sort_by(|a, b| score_key(b).total_cmp(&score_key(a)));
}

/// A candidate's score as it ranks: a score that is not a number ranks last.
fn score_key(c: &CoverPoint) -> f64 {
    if c.score.is_nan() {
        f64::NEG_INFINITY
    } else {
        c.score
    }
}
