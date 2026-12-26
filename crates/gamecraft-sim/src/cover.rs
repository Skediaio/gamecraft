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
//!    covers a standing character's chest (a bush: not a tree whose leaves begin above it,
//!    nor grass), in the plants' id order, the plant's own position (in it) and a point clear
//!    of its crown on the side away from the first threat (behind it), a plant that stands in
//!    a hedge excepted (it has its places just below); for at most [`MAX_TRUNK_PLACES`]
//!    places behind every lying trunk near it (a solid cylinder on its side), a
//!    [`LINE_PLACE_STEP_M`] apart along it; for at most [`MAX_HEDGE_PLACES`] places behind
//!    every hedge near it (a row of plants of a hedge kind, joined within
//!    [`vegetation::HEDGE_GAP_M`]): behind each plant as the first threat sees it, and across
//!    the gap to the next one where over a metre (a plant standing over the gap makes it no
//!    gap: a row planted tighter than the step has a place behind every plant only); and two
//!    rings of [`RING_SAMPLES`] points at half and all of
//!    the search radius (they find the relief of the terrain). Only points within the search
//!    radius whose circle overlaps no solid count. A point stands on the terrain (or at the
//!    character's height without one).
//! 2. **Protection**: the share of the threats (at most [`MAX_COVER_THREATS`]) that cannot
//!    see the point, as a character is seen ([`crate::perception`]): the lines of sight from
//!    the threat to the point's eyes *and* to its chest are both blocked, by the terrain or
//!    any shape or model ([`ray::line_of_sight_in`], through the spatial index: the same rays
//!    as the simulation's sight and its rounds). A place that hides only the chest (a post, a
//!    wall to the neck, the gap of a lattice at eye height) is no cover: the threat sees the
//!    character there and fires (2026-12-06). Where the terrain hides the place, the lines are
//!    blocked from the highest ground within [`ARRIVAL_SLACK_M`] of it as well (2026-12-11): a
//!    character stops that far from the place it was bound to, on a slope that raises or
//!    lowers it, and dead ground by a hand's breadth is no cover to hold.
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
//!    through two rows, 2026-12-07), among the covers to bound to: behind a solid, or hidden
//!    by the relief of the terrain ([`CoverPoint::hidden_by_the_relief`], 2026-12-11: where
//!    more than eight candidates were hidden, the dead ground ahead was never among the eight
//!    best by score, its way was never looked for, and a team could not bound along it): clear
//!    at knee height ([`KNEE_HEIGHT_M`], against solids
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
//! **A hedge is a wall of leaves** (2026-12-08). Plants of a species the table marks as a
//! hedge kind ([`PlantSpecies::hedge`]) that stand within [`vegetation::HEDGE_GAP_M`] of each
//! other are one line of leaves to sight ([`vegetation`]), and to the query one cover
//! (`CoverSource::Hedge`): the places behind the row, as behind a wall, scored as concealment
//! and not as protection (the leaves take the threat's sight away; a round goes through),
//! each with what the leaves between the plants give it, so that a place behind the gap
//! between two segments hides as well as one behind a segment, and better than a lone bush.
//! A plant of a hedge kind that stands on its own is a bush like any other.
//!
//! **A fallen trunk** is a solid cylinder shape lying on its side (its axis within
//! [`TRUNK_TILT_MAX_DEG`] of the ground): wood that stops a round, but only up to its height.
//! The query offers the places behind it for the body that fits under it
//! (`CoverSource::Trunk`, [`CoverPoint::stance`]): standing where the trunk hides a standing
//! character, crouched close behind it where that hides a crouched one, lying where only a
//! lying one is (its head end at the wood, so its feet lie as far behind it as the body is
//! long). The place is weighed with that body, and a behaviour that takes it goes down into
//! the stance when it hides there, and up again to fire.
//!
//! **A low wall** (2026-12-11) hides a crouched character and not a standing one. The places
//! around a solid are weighed with the body as it is; where a threat sees it there, the place
//! is weighed again with the same body crouched, and when that body is the better hidden
//! there the candidate says `crouch` ([`Picker::behind_a_wall`]): the character's own crouched
//! eyes and chest against the top of the solid, no height of a wall assumed. A character that
//! is asked with its body down (ordered into a stance, or on its way into one) gets the same
//! answer: a place is cover standing where it hides the body standing tall, and the crouch's
//! where only a crouched body is hidden there. A behaviour that takes the place goes down into
//! the crouch to hide and rises where it is to fire.
//!
//! **A seated character** (since 2026-12-09) is asked with its body where it sits
//! (`CoverAsk::seated`: the eyes and the chest its seat gives it, `docs/design/physics.md`,
//! *Seats*): the candidate where it is is weighed as it sits, by those; every other candidate
//! is a place it goes to on foot, weighed as its posture puts it. A threat that is an entity
//! sees from where the simulation has its eyes, seated or not (`Sim::eye`), and a behaviour
//! adds a seated enemy's rise to where it last knew it (`Sim::eye_rise`).
//!
//! **The work is counted** ([`CoverWork`], 2026-12-11): a query says how many places it
//! weighed and how many rays it cast; what the behaviours' queries did is the tick's work
//! (`sim.state`, `work.cover_rays` and `work.cover_weighs`).
//!
//! The candidates come back best first (equal scores keep the order they were made in). A
//! behaviour chooses among them with cover before concealment ([`crate::ai::keep_or_switch`]):
//! the best reachable candidate that protects from any threat, and only without one the best
//! that conceals at least [`MIN_CONCEALMENT`]. A member of a team that bounds chooses among
//! them by what bounding needs ([`crate::behaviour`], *Teams*). A read: nothing of it is in
//! the state hash.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::Portable;
use gamecraft_world::{Character, Entity, EntityId, HeightField, ShapeKind, World};
use serde::Serialize;

use crate::SeatedBody;
use crate::index::{SpatialIndex, Standing};
use crate::ray;
use crate::solid::{Solid, Solids};
use crate::stance::Stance;
use crate::vegetation::{self, PlantSpecies};

/// How far beyond the character's radius the points around a solid lie, metres.
pub const COVER_CLEARANCE_M: f64 = 0.3;
/// How much farther than a character's radius the solids are looked for that it may overlap,
/// metres: more than the rounding of a box's edge.
const TOUCH_MARGIN_M: f64 = 0.01;
/// Points on each of the two sample rings.
pub const RING_SAMPLES: usize = 12;
/// Most candidates one query makes.
pub const MAX_COVER_CANDIDATES: usize = 64;
/// Most threats one query weighs.
pub const MAX_COVER_THREATS: usize = 4;
/// How far from the place it was bound to a character may stop when it arrives there
/// ([`crate::ai::COVER_ARRIVE_M`]). Where the relief of the terrain hides a place, the
/// character must be hidden from the highest ground within this of the place too (2026-12-11):
/// it does not stand on the point but within this of it, and on a slope that raises it. The
/// dead ground a team bounds along is judged as the threat will see the soldier that arrives.
pub const ARRIVAL_SLACK_M: f64 = crate::ai::COVER_ARRIVE_M;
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
/// Most places one query makes behind hedges.
pub const MAX_HEDGE_PLACES: usize = 24;
/// Most places one query makes along lying trunks.
pub const MAX_TRUNK_PLACES: usize = 16;
/// How far apart, along a hedge or a lying trunk, the places behind it are offered, metres.
pub const LINE_PLACE_STEP_M: f64 = 1.0;
/// How far from the ground plane the axis of a cylinder shape may tilt for the shape to be a
/// fallen trunk (`query.cover`): 45 degrees. An upright cylinder is a post.
pub const TRUNK_TILT_MAX_DEG: f64 = 45.0;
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
    /// Behind a hedge: a row of plants of a hedge kind, joined into one line of leaves, as the
    /// first threat sees it.
    Hedge,
    /// Behind a fallen trunk (a solid cylinder lying on its side), for the stance it names.
    Trunk,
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
    /// How upright the character's body is (its posture's `upright`, a share of its standing
    /// height): with `height_m`, `chest_m` and `eye_m` the upright share of its standing
    /// sizes, it says how tall it stands when it stands tall, as the place behind a fallen
    /// trunk asks ([`CoverAsk::standing_upright`]). 1 for a character asked for by `position`.
    pub upright: f64,
    /// How its body is where it is, when it does not stand there as its posture says: the
    /// eyes and the chest, world metres, of a character seated in a seat that says where its
    /// eyes are ([`crate::Sim::seated_body`]). The candidate where it is (`CoverSource::Here`)
    /// is weighed by them, as it sits; every other candidate is a place it goes to on foot,
    /// weighed as its posture puts it. `None`: over `feet`, as `height_m`, `chest_m` and
    /// `eye_m` say.
    pub seated: Option<SeatedBody>,
}

impl CoverAsk<'_> {
    /// How upright the character is when it stands tall, worked back from its posture: its
    /// `upright` where that is a number above 0, else 1 (a character that was never measured).
    pub fn standing_upright(&self) -> f64 {
        if self.upright.is_finite() && self.upright > 0.0 {
            self.upright
        } else {
            1.0
        }
    }
}

/// One scored candidate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CoverPoint {
    /// Where to stand (the feet), world metres.
    pub point: [f64; 3],
    /// Where it comes from.
    pub source: CoverSource,
    /// The stance the place was weighed in and asks for: [`Stance::Stand`] for every place
    /// but a fallen trunk's or a low wall's, which hide a character only down in the stance
    /// it names.
    pub stance: Stance,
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
    /// The solid the point was made around (`source: Solid`, and a trunk's: the trunk);
    /// `None` for every other source.
    pub around: Option<EntityId>,
}

impl CoverPoint {
    /// Whether the relief of the terrain hides it (2026-12-11): it protects, and no solid
    /// blocks the lines of the threats it is hidden from, the most of them at least
    /// (`protected_by` is null: what `query.cover` calls the relief of the terrain). The
    /// height field blocks the lines to the eyes and to the chest as the threat sees it, by
    /// the rays the query casts for every candidate, from the place and from the highest
    /// ground within [`ARRIVAL_SLACK_M`] of it: dead ground behind a rise, and a cover to
    /// bound to where no solid is, where the bound closes on the threat ([`crate::teams`],
    /// *Teams*).
    pub fn hidden_by_the_relief(&self) -> bool {
        self.protection > 0.0 && self.protected_by.is_none()
    }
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

/// A fallen trunk as the cover query takes it: a solid cylinder shape lying on its side, from
/// one end of its axis to the other, and its radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Trunk {
    /// Where its axis begins (the entity's position: the base of the cylinder).
    pub from: [f64; 3],
    /// Where its axis ends.
    pub to: [f64; 3],
    pub radius: f64,
}

/// The trunk `e` is: a solid cylinder shape on an entity that is neither a character nor a
/// body, tipped so that its axis lies within [`TRUNK_TILT_MAX_DEG`] of the ground (a fallen
/// trunk: an upright cylinder is a post, and no trunk), of a positive finite length and
/// radius. `None` for anything else.
pub(crate) fn trunk(e: &Entity) -> Option<Trunk> {
    let shape = e.shape()?;
    if shape.kind != ShapeKind::Cylinder
        || !shape.solid
        || e.character().is_some()
        || e.body().is_some()
    {
        return None;
    }
    let orientation = e.orientation();
    if orientation.is_upright() || !orientation.is_finite() {
        return None;
    }
    // Scaled as the simulation's solid is: along the entity's own axes, a round shape by the
    // middle of the three scales.
    let [_, sy, _] = e.scale.times(shape.size);
    let round = e.scale.middle() * shape.size[0];
    let axis = orientation.turn([0.0, sy, 0.0]);
    let from = e.position;
    let to = [from[0] + axis[0], from[1] + axis[1], from[2] + axis[2]];
    let [ax, ay, az] = axis;
    let length = (ax * ax + ay * ay + az * az).sqrt();
    let radius = round / 2.0;
    // Lying: its axis no steeper than 45 degrees (the sine of that is 1 / sqrt 2).
    let lying = ay.abs() <= length * std::f64::consts::FRAC_1_SQRT_2;
    (length.is_finite()
        && length > 0.0
        && radius.is_finite()
        && radius > 0.0
        && from.iter().all(|v| v.is_finite())
        && to.iter().all(|v| v.is_finite())
        && lying)
        .then_some(Trunk { from, to, radius })
}

/// How far behind its solid a candidate lies as `threat` sees it: metres along the threat's
/// line to the point, positive where the solid stands between the threat and the point (a
/// point on the solid's far side), negative on its near side, about nought beside its ends.
/// `None` for a point that rings no solid or a threat at the point itself.
pub(crate) fn shelter_m(
    world: &World,
    solids: &Solids,
    c: &CoverPoint,
    threat: [f64; 3],
) -> Option<f64> {
    let (owner, solid) = c
        .around
        .and_then(|id| solids.of_owner(id).next().map(|solid| (id, solid)))?;
    let [mut cx, mut cz] = solid.centre();
    // A lying trunk is asked of its axis: the nearest point of it to the place.
    if c.source == CoverSource::Trunk
        && let Some(t) = world.entity(owner).and_then(trunk)
    {
        let (ax, az) = (t.from[0], t.from[2]);
        let (ex, ez) = (t.to[0] - ax, t.to[2] - az);
        let len2 = ex * ex + ez * ez;
        let k = if len2 > 0.0 {
            (((c.point[0] - ax) * ex + (c.point[2] - az) * ez) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        cx = ax + ex * k;
        cz = az + ez * k;
    }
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

/// The work of a cover query (AGENTS.md rule 18): what one query did, as counts a machine
/// can check on every target.
///
/// A **weigh** is a place weighed for one body ([`Picker::weigh`] that got as far as the
/// threats): one a candidate, and up to two more a place around a low wall (crouched where a
/// standing body is seen; standing first where a body that is down is asked for), three a
/// fallen trunk's. A **ray** is one line the query casts through the spatial index: of sight
/// to the eyes and to the chest of every threat a place is weighed against, again from the
/// highest ground within [`ARRIVAL_SLACK_M`] where the relief hides it, through the leaves
/// for concealment, the way to a place at knee height, and a peek.
///
/// What the behaviours' queries did in the ticks is the tick's work
/// ([`crate::TickWork::cover_rays`], [`crate::TickWork::cover_weighs`]) and the sums of the
/// run ([`crate::Sim::cover_rays`], [`crate::Sim::cover_weighs`]); a query of a caller's
/// ([`crate::Sim::cover_counted`]) is a read and counts nowhere. In no hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoverWork {
    /// The lines asked: the six questions below added up.
    pub rays: u64,
    /// The places weighed.
    pub weighs: u64,
    /// The solids looked at to say which lie near the character and whether a place is free:
    /// what a query costs beside its rays, and what must not grow with the size of the world.
    pub solids: u64,
    /// The searches: one a query that came to weigh a place.
    pub searches: u64,
    /// The lines that name what stands between a threat and a place: to its eyes, and to its
    /// chest where the eyes are hidden ([`Picker::sight`]). The threat looks for the nearest
    /// hit, to say which solid gives the cover.
    pub sight: u64,
    /// The yes-or-no lines from the highest ground within [`ARRIVAL_SLACK_M`] of a place the
    /// relief hides ([`Picker::weigh`]).
    pub relief: u64,
    /// The lines through the leaves, for the concealment of a place.
    pub leaf: u64,
    /// The yes-or-no lines of the way to a place, straight or round a corner.
    pub way: u64,
    /// The yes-or-no lines of a peek.
    pub peek: u64,
    /// The yes-or-no lines of "does it see me" where the character stands
    /// ([`sees_body`]).
    pub seen: u64,
    /// The entities the lines were tested against: what a line costs, and what must not grow
    /// with the size of the world. The ground is not an entity.
    pub looked: u64,
    /// Of those, the entities the lines met: a line whose box an entity lies on without being
    /// hit is looked at for nothing (`looked - met`).
    pub met: u64,
    /// The boxes the lines asked whether they pass through them, before any entity was tested
    /// ([`crate::index::Reach::met_by`]): every member of every cell a line crossed, and
    /// everything found everywhere. What a line costs before it looks at an entity, and what
    /// the grid's cells decide.
    pub boxed: u64,
    /// The lines asked before in the same tick by the same character ([`LineMemory`]).
    pub again: u64,
    /// The lines another character asked before in the same tick, and had the same answer.
    pub shared: u64,
    /// The lines another character asked before in the same tick, and had another answer.
    pub clash: u64,
    /// The lines spent on places that could not have been the best by score, whatever their
    /// way and their peek: what a search that stopped early would have saved.
    pub thrown: u64,
}

/// The questions a line of a cover query asks ([`CoverWork`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// The threat's line to the eyes or the chest of a place, naming what is in the way.
    Sight,
    /// Whether the threat sees a place from the highest ground within the arrival slack.
    Relief,
    /// What the leaves leave of the threat's sight of a place.
    Leaf,
    /// Whether the way to a place is clear.
    Way,
    /// Whether the eyes see the threat from a peek.
    Peek,
    /// Whether a threat sees the character where it stands.
    Seen,
}

impl CoverWork {
    /// The work of nothing.
    pub const ZERO: CoverWork = CoverWork {
        rays: 0,
        weighs: 0,
        solids: 0,
        searches: 0,
        sight: 0,
        relief: 0,
        leaf: 0,
        way: 0,
        peek: 0,
        seen: 0,
        looked: 0,
        met: 0,
        boxed: 0,
        again: 0,
        shared: 0,
        clash: 0,
        thrown: 0,
    };

    /// One weigh.
    const WEIGH: CoverWork = CoverWork {
        weighs: 1,
        ..CoverWork::ZERO
    };

    /// One search.
    const SEARCH: CoverWork = CoverWork {
        searches: 1,
        ..CoverWork::ZERO
    };

    /// One line of the question `line`.
    const fn ray(line: Line) -> CoverWork {
        // A match, not `==`: comparing is not allowed in a constant function.
        let (sight, relief, leaf, way, peek, seen) = match line {
            Line::Sight => (1, 0, 0, 0, 0, 0),
            Line::Relief => (0, 1, 0, 0, 0, 0),
            Line::Leaf => (0, 0, 1, 0, 0, 0),
            Line::Way => (0, 0, 0, 1, 0, 0),
            Line::Peek => (0, 0, 0, 0, 1, 0),
            Line::Seen => (0, 0, 0, 0, 0, 1),
        };
        CoverWork {
            rays: 1,
            sight,
            relief,
            leaf,
            way,
            peek,
            seen,
            ..CoverWork::ZERO
        }
    }

    /// So many lines of the question `line`.
    const fn rays(line: Line, rays: u64) -> CoverWork {
        let one = Self::ray(line);
        CoverWork {
            rays,
            sight: one.sight * rays,
            relief: one.relief * rays,
            leaf: one.leaf * rays,
            way: one.way * rays,
            peek: one.peek * rays,
            seen: one.seen * rays,
            ..CoverWork::ZERO
        }
    }

    /// What the lines looked at.
    const fn looked_at(looked: ray::Looked) -> CoverWork {
        CoverWork {
            looked: looked.tested as u64,
            met: looked.met as u64,
            boxed: looked.boxed as u64,
            ..CoverWork::ZERO
        }
    }

    /// One line of the question `line`, and what it looked at.
    const fn line(line: Line, looked: ray::Looked) -> CoverWork {
        Self::ray(line).plus(Self::looked_at(looked))
    }

    /// So many solids looked at.
    fn solids(count: usize) -> CoverWork {
        CoverWork {
            solids: u64::try_from(count).unwrap_or(u64::MAX),
            ..CoverWork::ZERO
        }
    }

    /// The two added, count by count (saturating: a query never overflows).
    pub const fn plus(self, other: CoverWork) -> CoverWork {
        CoverWork {
            rays: self.rays.saturating_add(other.rays),
            weighs: self.weighs.saturating_add(other.weighs),
            solids: self.solids.saturating_add(other.solids),
            searches: self.searches.saturating_add(other.searches),
            sight: self.sight.saturating_add(other.sight),
            relief: self.relief.saturating_add(other.relief),
            leaf: self.leaf.saturating_add(other.leaf),
            way: self.way.saturating_add(other.way),
            peek: self.peek.saturating_add(other.peek),
            seen: self.seen.saturating_add(other.seen),
            looked: self.looked.saturating_add(other.looked),
            met: self.met.saturating_add(other.met),
            boxed: self.boxed.saturating_add(other.boxed),
            again: self.again.saturating_add(other.again),
            shared: self.shared.saturating_add(other.shared),
            clash: self.clash.saturating_add(other.clash),
            thrown: self.thrown.saturating_add(other.thrown),
        }
    }

    /// `other` taken away, count by count (saturating at nothing): what was done since.
    pub fn minus(self, other: CoverWork) -> CoverWork {
        CoverWork {
            rays: self.rays.saturating_sub(other.rays),
            weighs: self.weighs.saturating_sub(other.weighs),
            solids: self.solids.saturating_sub(other.solids),
            searches: self.searches.saturating_sub(other.searches),
            sight: self.sight.saturating_sub(other.sight),
            relief: self.relief.saturating_sub(other.relief),
            leaf: self.leaf.saturating_sub(other.leaf),
            way: self.way.saturating_sub(other.way),
            peek: self.peek.saturating_sub(other.peek),
            seen: self.seen.saturating_sub(other.seen),
            looked: self.looked.saturating_sub(other.looked),
            met: self.met.saturating_sub(other.met),
            boxed: self.boxed.saturating_sub(other.boxed),
            again: self.again.saturating_sub(other.again),
            shared: self.shared.saturating_sub(other.shared),
            clash: self.clash.saturating_sub(other.clash),
            thrown: self.thrown.saturating_sub(other.thrown),
        }
    }

    /// What a line of the question `line` cast `rays` times looked at in all.
    pub(crate) fn lines(line: Line, rays: u64, looked: ray::Looked) -> CoverWork {
        Self::rays(line, rays).plus(Self::looked_at(looked))
    }
}

/// What the lines of the cover queries of one tick were asked and what was answered. The
/// world does not move while the decisions of a tick are made ([`crate::Sim::step`]: they are
/// all made from the world as the tick began, and applied after), so a line asked twice in a
/// tick has the same answer the second time, whoever asks it, unless the one who asks stands
/// on it himself (each passes through his own body). One for the tick, dropped with it: no
/// state, in no hash, and a copy of a simulation starts without it.
#[derive(Debug, Default)]
pub(crate) struct LineMemory {
    /// Every line asked in the tick, with the threat it came from and who asked it.
    asked: std::cell::RefCell<BTreeSet<AskedLine>>,
    /// The answer of whoever asked a line first, by line and threat.
    first: std::cell::RefCell<BTreeMap<ThreatLine, Answer>>,
}

/// A line as the memory knows it: where it comes from and where it goes, each coordinate as
/// its bits (the same line twice is the same bits).
type LineKey = [u64; 6];
/// A line and the threat entity it was cast from.
type ThreatLine = (LineKey, Option<EntityId>);
/// A line, its threat, and the character that asked it.
type AskedLine = (LineKey, Option<EntityId>, Option<EntityId>);
/// What a line said: whether something stands in the way, and which entity it was.
type Answer = (bool, Option<EntityId>);

/// Whether a line was asked before in the tick ([`LineMemory::asked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// First time anybody asked it.
    New,
    /// The same character asked it before.
    Again,
    /// Another character asked it before, and had the same answer.
    Shared,
    /// Another character asked it before, and had another answer.
    Clash,
}

impl Asked {
    /// The count it is in.
    const fn work(self) -> CoverWork {
        match self {
            Asked::New => CoverWork::ZERO,
            Asked::Again => CoverWork {
                again: 1,
                ..CoverWork::ZERO
            },
            Asked::Shared => CoverWork {
                shared: 1,
                ..CoverWork::ZERO
            },
            Asked::Clash => CoverWork {
                clash: 1,
                ..CoverWork::ZERO
            },
        }
    }
}

impl LineMemory {
    /// Notes that `me` asked the line from `from` to `to`, of the threat `threat`, and that
    /// `answer` is what it got: whether something stands in the way, and which entity.
    fn asked(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        threat: Option<EntityId>,
        me: Option<EntityId>,
        answer: Answer,
    ) -> Asked {
        let line = [
            from[0].to_bits(),
            from[1].to_bits(),
            from[2].to_bits(),
            to[0].to_bits(),
            to[1].to_bits(),
            to[2].to_bits(),
        ];
        let by_place = (line, threat);
        if !self.asked.borrow_mut().insert((by_place.0, by_place.1, me)) {
            return Asked::Again;
        }
        let first = self.first.borrow_mut().get(&by_place).copied();
        match first {
            Some(first) if first == answer => Asked::Shared,
            Some(_) => Asked::Clash,
            None => {
                self.first.borrow_mut().insert(by_place, answer);
                Asked::New
            }
        }
    }
}

/// The shapes and models of a world that is not running, gathered as [`evaluate_world`]
/// gathers them, for the cover questions asked of that world while nothing of it changes
/// ([`evaluate_kept`]). A door's panel is not among them, open or closed: as in a
/// simulation's, it is kept apart from the shapes made once ([`Solids`]), and cover rings no
/// door. Gathering them walks every entity once; a host that answers many
/// questions between two edits of a document keeps this and lets it go when the document
/// changes under it or a host hands over what it reads (the models' colliders). Shared, so a
/// copy of the one keeping it (an engine session's, every tick) copies a pointer. Derived
/// data (AGENTS.md rule 2): never written into the document, never in a hash, and whether
/// anybody asks changes nothing.
#[derive(Clone)]
pub struct CoverWorld {
    solids: std::sync::Arc<Solids>,
}

impl CoverWorld {
    /// Gathers the shapes and models of every entity of `world`, in id order. Give it the
    /// world as its queries read it: a document with a door that stands open where its panel
    /// stands ([`crate::world_with_doors_standing`]), as [`evaluate_world`] gathers it.
    pub fn of(world: &World) -> CoverWorld {
        let mut solids = Solids::default();
        for entity in world.entities() {
            solids.add(world, entity);
        }
        CoverWorld {
            solids: std::sync::Arc::new(solids),
        }
    }
}

/// The whole query (see the module docs) on a world that is not running: the shapes and
/// models of `world`, an index built for it with the plants of `plants` (a session's table of
/// species: what a simulation is handed), and the concealment they give. **A door that stands
/// open is met where its panel stands open**, as a simulation started from `world` meets it
/// at its first tick ([`crate::world_with_doors_standing`]); the document's own pose of the
/// panel, its closed one, says where it would block were it closed.
pub fn evaluate_world(
    world: &World,
    heights: Option<&HeightField>,
    plants: &BTreeMap<String, PlantSpecies>,
    ask: &CoverAsk<'_>,
) -> Vec<CoverPoint> {
    let doors = crate::doors_standing_open(world);
    let standing = crate::world_with_doors_standing(world, &doors);
    let read = standing.as_ref().unwrap_or(world);
    let kept = CoverWorld::of(read);
    let index = SpatialIndex::build_with_plants(read, std::sync::Arc::new(plants.clone()));
    evaluate_kept(&kept, read, heights, &index, plants, ask)
}

/// [`evaluate_world`] asked of the same world again: with its shapes and models `kept`
/// ([`CoverWorld::of`]) and its spatial index `index`, built for that world with the same
/// `plants` ([`SpatialIndex::build_with_plants`]) or brought up to date for its changes
/// ([`SpatialIndex::update`]). The answer is [`evaluate_world`]'s: the same picker over the
/// same shapes and the same index, without walking the world again. `world` is the world as
/// its queries read it, the one `kept` and `index` were made for: a document with every door
/// that stands open where its panel stands ([`crate::world_with_doors_standing`]), as
/// [`evaluate_world`] makes it.
pub fn evaluate_kept(
    kept: &CoverWorld,
    world: &World,
    heights: Option<&HeightField>,
    index: &SpatialIndex,
    plants: &BTreeMap<String, PlantSpecies>,
    ask: &CoverAsk<'_>,
) -> Vec<CoverPoint> {
    let mut work = CoverWork::ZERO;
    evaluate(
        world,
        heights,
        Some(Standing {
            index,
            everywhere: &index.standing_everywhere(world),
        }),
        None,
        &kept.solids,
        plants,
        ask,
        &mut work,
    )
}

/// The whole query (see the module docs) with the shapes and models `solids` of the world, its
/// index and the plant species `plants` the engine handed over (empty: nothing conceals),
/// adding what it did to `work` ([`CoverWork`]). `lines` is what the cover queries of the tick
/// asked before ([`LineMemory`]); without one every line is cast. Empty without threats or
/// with a position or sizes that are not finite.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate(
    world: &World,
    heights: Option<&HeightField>,
    standing: Option<Standing<'_>>,
    lines: Option<&LineMemory>,
    solids: &Solids,
    plants: &BTreeMap<String, PlantSpecies>,
    ask: &CoverAsk<'_>,
    work: &mut CoverWork,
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
    crate::profile::mark("think: what it does");
    // A seated body that is not numbers weighs nothing: the character is weighed as it stands.
    let seated = ask
        .seated
        .filter(|body| body.eye.iter().chain(&body.chest).all(|v| v.is_finite()));
    let picker = Picker {
        world,
        heights,
        index: standing.map(|s| s.index),
        standing,
        solids,
        plants,
        ask,
        threats: &threats,
        seated,
        stopped: Cell::new(None),
        // The search itself, then what it did.
        work: Cell::new(CoverWork::SEARCH),
        lines,
    };
    let found = picker.run();
    crate::profile::mark("cover: the rest");
    *work = work.plus(picker.work.get());
    found
}

struct Picker<'a> {
    world: &'a World,
    heights: Option<&'a HeightField>,
    index: Option<&'a SpatialIndex>,
    /// The index as the lines of this query ask it.
    standing: Option<Standing<'a>>,
    /// What the cover queries of this tick asked of the lines before, if this is one of them
    /// ([`LineMemory`]); `None` for the query of a caller.
    lines: Option<&'a LineMemory>,
    solids: &'a Solids,
    plants: &'a BTreeMap<String, PlantSpecies>,
    ask: &'a CoverAsk<'a>,
    threats: &'a [Threat],
    /// The character's body where it sits, for the candidate where it is ([`CoverAsk::seated`]).
    seated: Option<SeatedBody>,
    /// What the last line of [`Picker::sees`] that was blocked stopped at: the next one, a step
    /// aside, often stops there too.
    stopped: Cell<Option<EntityId>>,
    /// What the query did so far ([`CoverWork`]); the picker only reads its world, so the
    /// counts are kept apart from it.
    work: Cell<CoverWork>,
}

/// A candidate before it is weighed: a point to stand at, or the place along a lying trunk
/// that is weighed for the body that fits behind it ([`Picker::trunk_place`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seed {
    /// A point on the ground, its source and, around a solid, that solid.
    Point {
        xz: [f64; 2],
        source: CoverSource,
        around: Option<EntityId>,
    },
    /// The place on the ground at `at` (on the trunk's axis), with the trunk and its entity.
    Trunk {
        at: [f64; 2],
        trunk: Trunk,
        owner: EntityId,
    },
}

/// The body a candidate is weighed as: where its chest and its eyes are over its feet, how
/// tall it is (what overlaps a solid), and the stance it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Body {
    height_m: f64,
    chest_rise: f64,
    eye_rise: f64,
    /// How far the chest and the eyes lie ahead of the feet (a lying body: its head end).
    chest_ahead: f64,
    eye_ahead: f64,
    stance: Stance,
    /// Where its eyes and chest are, world metres, when it is not a body over its feet
    /// ([`CoverAsk::seated`]).
    at: Option<SeatedBody>,
}

impl Body {
    /// The character as it is (`ask`: the heights of its posture), straight over its feet.
    fn as_asked(ask: &CoverAsk<'_>) -> Self {
        Body {
            height_m: ask.height_m,
            chest_rise: ask.chest_m,
            eye_rise: ask.eye_m,
            chest_ahead: 0.0,
            eye_ahead: 0.0,
            stance: Stance::Stand,
            at: None,
        }
    }

    /// The character as it sits where it is: the body the simulation gives it in its seat
    /// ([`CoverAsk::seated`]), as tall as `ask` says for what it overlaps.
    fn as_seated(ask: &CoverAsk<'_>, seated: SeatedBody) -> Self {
        Body {
            height_m: ask.height_m,
            chest_rise: 0.0,
            eye_rise: 0.0,
            chest_ahead: 0.0,
            eye_ahead: 0.0,
            stance: Stance::Stand,
            at: Some(seated),
        }
    }

    /// The character in `stance`, as a command asks for it by name ([`Stance::posture`]), with
    /// its standing sizes worked back from `ask` (`height_m` and `eye_m` are the upright share
    /// of them): the body the simulation puts there, its chest, eyes and head end where it
    /// puts them ([`crate::stance::Posture`]).
    fn in_stance(ask: &CoverAsk<'_>, stance: Stance) -> Self {
        let upright = ask.standing_upright();
        let posture = stance.posture();
        let character = Character {
            height_m: ask.height_m / upright,
            radius_m: ask.radius_m,
            eye_height_m: ask.eye_m / upright,
            ..Character::default()
        };
        let reach = posture.reach(&character);
        Body {
            height_m: posture.collider_height(&character),
            chest_rise: posture.chest([0.0; 3], 0.0, &character)[1],
            eye_rise: posture.eye_height(&character),
            chest_ahead: reach * 0.8,
            eye_ahead: reach,
            stance,
            at: None,
        }
    }

    /// Its chest over `feet`, looking along `face` (a unit vector on the ground); where it
    /// sits when it is a seated body.
    fn chest(&self, feet: [f64; 3], face: [f64; 2]) -> [f64; 3] {
        if let Some(at) = self.at {
            return at.chest;
        }
        [
            feet[0] + face[0] * self.chest_ahead,
            feet[1] + self.chest_rise,
            feet[2] + face[1] * self.chest_ahead,
        ]
    }

    /// Its eyes over `feet`, looking along `face`; where it sits when it is a seated body.
    fn eyes(&self, feet: [f64; 3], face: [f64; 2]) -> [f64; 3] {
        if let Some(at) = self.at {
            return at.eye;
        }
        [
            feet[0] + face[0] * self.eye_ahead,
            feet[1] + self.eye_rise,
            feet[2] + face[1] * self.eye_ahead,
        ]
    }
}

impl Picker<'_> {
    /// Adds `done` to the query's work ([`CoverWork`]).
    fn count(&self, done: CoverWork) {
        self.work.set(self.work.get().plus(done));
    }

    fn run(&self) -> Vec<CoverPoint> {
        let candidates = self.candidates();
        crate::profile::mark("cover: candidates");
        // Beside every candidate, while it is sorted with it: the score it had before its way
        // was looked for (the most it can gain from there is a peek), and the lines its
        // weighing spent. They say at the end what was spent on places that could not win.
        let mut beside: Vec<(f64, u64)> = Vec::new();
        let mut points: Vec<CoverPoint> = candidates
            .into_iter()
            .filter_map(|seed| {
                let rays_before = self.work.get().rays;
                let found = match seed {
                    Seed::Point { xz, source, around } => {
                        // Where it sits, it sits: a seated body is weighed as it sits there.
                        let body = match (source, self.seated) {
                            (CoverSource::Here, Some(seated)) => Body::as_seated(self.ask, seated),
                            _ => Body::as_asked(self.ask),
                        };
                        match around {
                            // Behind a solid: the place for the body that fits behind it (a low
                            // wall hides a crouched body where it sees a standing one).
                            Some(owner) => self.behind_a_wall(xz, source, owner),
                            None => self.weigh(xz, source, None, &body),
                        }
                    }
                    Seed::Trunk { at, trunk, owner } => self.trunk_place(at, trunk, owner),
                };
                beside.push((
                    found.map_or(f64::NAN, |c| c.score),
                    self.work.get().rays.saturating_sub(rays_before),
                ));
                found
            })
            .collect();
        sort_best_first_with(&mut points, &mut beside);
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
        sort_best_first_with(&mut points, &mut beside);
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
            // It stands up to fire: behind a trunk, where it hides crouched or lying, its eyes
            // in the peek are a standing character's.
            let eye_m = if c.stance == Stance::Stand {
                self.ask.eye_m
            } else {
                Body::in_stance(self.ask, Stance::Stand).eye_rise
            };
            c.peek = self.peek(c.point, eye_m);
            if c.peek.is_some() {
                c.score += W_PEEK;
            }
        }
        sort_best_first_with(&mut points, &mut beside);
        // In hindsight: the lines spent on places that could not have been the best by score,
        // even with a peek and a straight way ([`CoverWork::thrown`]).
        let best = points.first().map_or(f64::NEG_INFINITY, score_key);
        let thrown: u64 = beside
            .into_iter()
            .filter(|(could, _)| *could + W_PEEK < best)
            .fold(0u64, |sum, (_, spent)| sum.saturating_add(spent));
        self.count(CoverWork {
            thrown,
            ..CoverWork::ZERO
        });
        points
    }

    /// The place at `xz` by the solid `owner` for the body that fits behind it (the module
    /// docs), `None` where it cannot stand. Weighed as the character is, the place is what it
    /// always was while that body is fully hidden there and stands tall. A body that is down
    /// (ordered into a stance, or on its way into one: a character is asked with the posture
    /// it has) is hidden where a standing one is seen, so the place is weighed again for the
    /// body standing tall, and where that one is hidden it is cover standing, as for anybody.
    /// Where the standing body is seen there, the place is weighed for the crouched body
    /// ([`Body::in_stance`]) and is the crouched body's when that is hidden there at least as
    /// well as the character is (a low wall); else it is the place as it was, in the stance
    /// the character is in. A fallen trunk says the stance of its places by its own rule
    /// ([`Picker::trunk_place`]) and the places around it are left as they were.
    fn behind_a_wall(
        &self,
        xz: [f64; 2],
        source: CoverSource,
        owner: EntityId,
    ) -> Option<CoverPoint> {
        let found = self.weigh(xz, source, Some(owner), &Body::as_asked(self.ask))?;
        if self.world.entity(owner).and_then(trunk).is_some() {
            return Some(found);
        }
        let down = self.ask.upright.is_finite() && self.ask.upright < 1.0;
        if found.protection >= 1.0 && !down {
            return Some(found);
        }
        if down {
            // A wall, whoever asks: standing where it hides a standing body.
            let standing = self.weigh(
                xz,
                source,
                Some(owner),
                &Body::in_stance(self.ask, Stance::Stand),
            );
            if let Some(s) = standing.filter(|s| s.protection >= 1.0) {
                return Some(if found.protection >= 1.0 { found } else { s });
            }
        }
        match self.weigh(
            xz,
            source,
            Some(owner),
            &Body::in_stance(self.ask, Stance::Crouch),
        ) {
            // Hidden as it is and crouched, a body that is down has the crouch's place: it
            // rises to fire from it as a standing body does.
            Some(c) if c.protection > found.protection || (down && found.protection >= 1.0) => {
                Some(c)
            }
            _ => Some(found),
        }
    }

    /// Whether a candidate is a cover to bound to: a place that rings a solid and lies at
    /// least [`crate::teams::BOUND_BEHIND_M`] behind the solid's centre as `threat` sees it
    /// (that it is protected is asked in the score, and by the member that chooses), or a
    /// place the relief hides ([`CoverPoint::hidden_by_the_relief`], 2026-12-11: before, only
    /// a solid's places had their way looked for for a bound, and where more than eight
    /// candidates were hidden the dead ground ahead was never among the eight best by score,
    /// so it could not be reached). A point on the enemy's side of a wall is protected too
    /// where a further row shades it, and by progress it comes first: a bound there is a
    /// bound past the row, into the open.
    fn a_bound_cover(&self, c: &CoverPoint, threat: [f64; 3]) -> bool {
        c.hidden_by_the_relief()
            || (c.around.is_some()
                && shelter_m(self.world, self.solids, c, threat)
                    .is_some_and(|s| s >= crate::teams::BOUND_BEHIND_M))
    }

    /// The candidates whose way is checked (and whose peek is looked for when they can be
    /// reached): the [`MAX_PATH_CHECKS`] best by score, and, when the ask names a `towards`
    /// (the next cover of a team's bound), as many more among the covers to bound to
    /// ([`Picker::a_bound_cover`]: behind a solid, or hidden by the relief) that gain the
    /// most ground towards it: by step of [`crate::teams::BOUND_BAND_M`] of progress, of
    /// equal step the nearer, then the order they were made in. The best by score are the
    /// nearest: with cover in depth, the row ahead was never among them, and its way was
    /// never checked (2026-12-07).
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

    /// The candidates, in the order of the module docs.
    fn candidates(&self) -> Vec<Seed> {
        let [fx, _, fz] = self.ask.feet;
        let search = self.ask.search_m;
        let mut out = vec![Seed::Point {
            xz: [fx, fz],
            source: CoverSource::Here,
            around: None,
        }];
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
        let around = match self.index {
            Some(index) => self.solids.ringed(index, [fx, fz], search, clearance),
            None => self.solids.with_owners().collect(),
        };
        self.count(CoverWork::solids(around.len()));
        let mut near: Vec<(f64, EntityId, &Solid)> = around
            .into_iter()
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
        let mut trunks = 0usize;
        let mut trunk_done: BTreeSet<EntityId> = BTreeSet::new();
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
                if self.within(p) {
                    out.push(Seed::Point {
                        xz: p,
                        source: CoverSource::Solid,
                        around: Some(owner),
                    });
                }
            }
            // A lying trunk: the places along its axis, each weighed for the body that fits
            // behind it ([`Picker::trunk_place`]). A solid is listed once per part, and a
            // shape is one part: the trunk is taken once.
            if trunks >= MAX_TRUNK_PLACES
                || out.len() >= MAX_COVER_CANDIDATES
                || !trunk_done.insert(owner)
            {
                continue;
            }
            let Some(t) = self.world.entity(owner).and_then(trunk) else {
                continue;
            };
            let (ax, az) = (t.from[0], t.from[2]);
            let (ex, ez) = (t.to[0] - ax, t.to[2] - az);
            let length = (ex * ex + ez * ez).sqrt();
            if !length.is_finite() {
                continue;
            }
            let steps = (length / LINE_PLACE_STEP_M).ceil().max(1.0);
            for k in 0..=steps as usize {
                if trunks >= MAX_TRUNK_PLACES || out.len() >= MAX_COVER_CANDIDATES {
                    break;
                }
                let share = k as f64 / steps;
                out.push(Seed::Trunk {
                    at: [ax + ex * share, az + ez * share],
                    trunk: t,
                    owner,
                });
                trunks += 1;
            }
        }
        // In and behind the plants whose crown covers a chest: concealment (the module docs).
        // A weight of 0 leaves the leaves out of it altogether: the list is the one without a
        // table of species.
        if !self.plants.is_empty()
            && self.concealment_weight() > 0.0
            && let Some(index) = self.index
        {
            let hedges = vegetation::has_hedges(self.plants);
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
                // A plant that stands in a hedge is one line of leaves with its neighbours:
                // its places are the hedge's, below.
                if hedges
                    && !vegetation::hedge_neighbours(self.world, self.index, e, self.plants)
                        .is_empty()
                {
                    continue;
                }
                plants += 1;
                let mut points = vec![[e.position[0], e.position[2]]];
                if let Some(t) = self.threats.first() {
                    // Behind the crown, as the first threat sees it: just clear of the leaves.
                    if let Some(p) = self.behind([centre[0], centre[2]], axes[0], t) {
                        points.push(p);
                    }
                }
                for p in points {
                    if out.len() >= MAX_COVER_CANDIDATES {
                        return out;
                    }
                    if self.within(p) {
                        out.push(Seed::Point {
                            xz: p,
                            source: CoverSource::Plant,
                            around: None,
                        });
                    }
                }
            }
            // Behind the hedges near it, as behind a wall: behind each plant of the row as
            // the first threat sees it, and across the gap to the next one, where the leaves
            // of the two are taken as one slab (the module docs). Each gap once, from its
            // plant of the lower id.
            if hedges {
                let mut places = 0usize;
                for id in index.near([fx, fz], search + vegetation::HEDGE_GAP_M) {
                    if places >= MAX_HEDGE_PLACES || out.len() >= MAX_COVER_CANDIDATES {
                        break;
                    }
                    let Some(e) = self.world.entity(id) else {
                        continue;
                    };
                    let neighbours =
                        vegetation::hedge_neighbours(self.world, self.index, e, self.plants);
                    if neighbours.is_empty() {
                        continue;
                    }
                    let Some((centre, axes)) = self.bush(e) else {
                        continue;
                    };
                    places += 1;
                    let Some(t) = self.threats.first() else {
                        break;
                    };
                    let own = [e.position[0], e.position[2]];
                    let mut points = Vec::new();
                    if let Some(p) = self.behind([centre[0], centre[2]], axes[0], t) {
                        points.push((p, 0usize));
                    }
                    // Where the other plants of the hedge stand.
                    let row: Vec<(EntityId, [f64; 2])> = neighbours
                        .iter()
                        .filter_map(|&n| {
                            self.world
                                .entity(n)
                                .map(|o| (n, [o.position[0], o.position[2]]))
                        })
                        .collect();
                    for &(n, at) in row.iter().filter(|(n, _)| *n > e.id) {
                        let (dx, dz) = (at[0] - own[0], at[1] - own[1]);
                        let gap = (dx * dx + dz * dz).sqrt();
                        if !(gap.is_finite() && gap > LINE_PLACE_STEP_M) {
                            continue;
                        }
                        let Some(other) = self.world.entity(n) else {
                            continue;
                        };
                        // No wider than the narrower crown of the two.
                        let width = other
                            .plant()
                            .and_then(|p| self.plants.get(&p.species))
                            .and_then(|s| vegetation::crown(other, s))
                            .map_or(axes[0], |(_, a)| axes[0].min(a[0]));
                        // The gap to the next plant of the row only: a plant two along is a
                        // neighbour too, but where one stands over the slab between the two (a
                        // row planted tighter than the step) the middle of that "gap" is that
                        // plant's own place, made above. Until 2026-12-09 it was made a second
                        // time, and a long tight row spent its places on doubles.
                        let stands_over = |between: [f64; 2]| {
                            crate::ai::segment_distance(
                                [own[0], 0.0, own[1]],
                                [at[0], 0.0, at[1]],
                                [between[0], 0.0, between[1]],
                            ) <= width
                        };
                        if row.iter().any(|&(o, at_o)| o != n && stands_over(at_o)) {
                            continue;
                        }
                        let steps = (gap / LINE_PLACE_STEP_M).ceil();
                        for k in 1..steps as usize {
                            let share = k as f64 / steps;
                            if let Some(p) =
                                self.behind([own[0] + dx * share, own[1] + dz * share], width, t)
                            {
                                points.push((p, 1usize));
                            }
                        }
                    }
                    for (p, cost) in points {
                        if places >= MAX_HEDGE_PLACES || out.len() >= MAX_COVER_CANDIDATES {
                            break;
                        }
                        if self.within(p) {
                            out.push(Seed::Point {
                                xz: p,
                                source: CoverSource::Hedge,
                                around: None,
                            });
                            places += cost;
                        }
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
                out.push(Seed::Point {
                    xz: [fx + r * c, fz + r * s],
                    source: CoverSource::Ring,
                    around: None,
                });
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

    /// The highest ground on the ring of `within` around `feet`, eight points, when it is
    /// higher than the ground `feet` stands on: where a character that stops short of a place
    /// may stand instead. `None` on ground as high or lower, and without a terrain.
    fn highest_ground_within(&self, feet: [f64; 3], within: f64) -> Option<[f64; 3]> {
        let heights = self.heights?;
        let mut highest = feet;
        for step in 1..8 {
            let angle = f64::from(step) * (core::f64::consts::FRAC_PI_2 / 2.0);
            let (dx, dz) = (within * angle.pcos(), within * angle.psin());
            let at = [feet[0] + dx, feet[2] + dz];
            if at.iter().any(|v| !v.is_finite()) {
                continue;
            }
            if let Some(y) = heights.height_at(at[0], at[1])
                && y > highest[1]
            {
                highest = [at[0], y, at[1]];
            }
        }
        (highest[1] > feet[1]).then_some(highest)
    }

    /// Whether a character `height_m` tall standing at `feet` overlaps a solid.
    fn blocked(&self, feet: [f64; 3], height_m: f64) -> bool {
        let [x, y, z] = feet;
        let mut looked = 0;
        let mut meets = |s: &Solid| {
            looked += 1;
            s.push([x, z], self.ask.radius_m, y, height_m).is_some()
        };
        let blocked = match self.standing {
            Some(standing) => {
                let wide = self.ask.radius_m + TOUCH_MARGIN_M;
                standing.any_in(
                    [x - wide, y, z - wide],
                    [x + wide, y + height_m, z + wide],
                    |id| self.solids.of_owner(id).any(&mut meets),
                )
            }
            None => self.solids.with_owners().any(|(_, s)| meets(s)),
        };
        self.count(CoverWork::solids(looked));
        crate::profile::mark("cover: is the place free");
        blocked
    }

    /// Whether a point on the ground lies within the search radius of where the character
    /// stands.
    fn within(&self, p: [f64; 2]) -> bool {
        let (dx, dz) = (p[0] - self.ask.feet[0], p[1] - self.ask.feet[2]);
        (dx * dx + dz * dz).sqrt() <= self.ask.search_m
    }

    /// The unit bearing on the ground from a point `[x, z]` towards the first threat; `None`
    /// where the threat is not a finite point or stands exactly there.
    fn facing(&self, xz: [f64; 2]) -> Option<[f64; 2]> {
        let t = self.threats.first()?;
        let (dx, dz) = (t.point[0] - xz[0], t.point[2] - xz[1]);
        let d = (dx * dx + dz * dz).sqrt();
        (d.is_finite() && d > 0.0).then_some([dx / d, dz / d])
    }

    /// The point clear of a crown of half-width `clear_of` whose centre on the ground is `at`:
    /// on the side of it away from the threat `t`, just clear of the leaves (behind it as the
    /// threat sees it). `None` where the threat stands in the crown.
    fn behind(&self, at: [f64; 2], clear_of: f64, t: &Threat) -> Option<[f64; 2]> {
        let (dx, dz) = (at[0] - t.point[0], at[1] - t.point[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if !(d.is_finite() && d > 0.0) {
            return None;
        }
        let clear = clear_of + self.ask.radius_m + COVER_CLEARANCE_M;
        Some([at[0] + dx / d * clear, at[1] + dz / d * clear])
    }

    /// The place by a lying trunk, on its axis at `at`, for the body that fits behind it (the
    /// module docs): standing where the trunk hides a standing character (taller than a man:
    /// a wall); else the better of crouched close behind the wood and lying with its head end
    /// at it, where that hides anything; `None` where neither is a place it can stand within
    /// the search radius.
    fn trunk_place(&self, at: [f64; 2], trunk: Trunk, owner: EntityId) -> Option<CoverPoint> {
        let face = self.facing(at)?;
        let back = [-face[0], -face[1]];
        let clear = trunk.radius + COVER_CLEARANCE_M;
        let beside = |from_axis: f64| [at[0] + back[0] * from_axis, at[1] + back[1] * from_axis];
        let near = beside(clear + self.ask.radius_m);
        let lying = Body::in_stance(self.ask, Stance::Prone);
        // Lying, its head end as far ahead of its feet as the body is long: the feet that far
        // behind the wood.
        let far = beside(clear + lying.eye_ahead + self.ask.radius_m);
        let standing = self
            .within(near)
            .then(|| {
                self.weigh(
                    near,
                    CoverSource::Trunk,
                    Some(owner),
                    &Body::in_stance(self.ask, Stance::Stand),
                )
            })
            .flatten();
        if standing.as_ref().is_some_and(|c| c.protection >= 1.0) {
            return standing;
        }
        let crouched = self
            .within(near)
            .then(|| {
                self.weigh(
                    near,
                    CoverSource::Trunk,
                    Some(owner),
                    &Body::in_stance(self.ask, Stance::Crouch),
                )
            })
            .flatten();
        let prone = self
            .within(far)
            .then(|| self.weigh(far, CoverSource::Trunk, Some(owner), &lying))
            .flatten();
        match (crouched, prone) {
            (Some(c), Some(p)) => Some(if p.protection > c.protection { p } else { c }),
            (c, p) => c.or(p),
        }
    }

    /// A candidate with its stance, protection, the shape that gives it, crowding and first
    /// score, the character's body being `body`; `None` where it cannot stand. A line is
    /// cast per threat to the eyes, one to the chest where the eyes are hidden, and two more per
    /// threat the relief hides it from, from the highest ground within [`ARRIVAL_SLACK_M`]
    /// when that is higher than the place: a query stays well within its budget
    /// ([`MAX_COVER_CANDIDATES`] candidates, [`MAX_COVER_THREATS`] threats).
    fn weigh(
        &self,
        xz: [f64; 2],
        source: CoverSource,
        around: Option<EntityId>,
        body: &Body,
    ) -> Option<CoverPoint> {
        let feet = self.stand(xz);
        if !feet.iter().all(|v| v.is_finite()) || self.blocked(feet, body.height_m) {
            return None;
        }
        self.count(CoverWork::WEIGH);
        // A lying body lies along the way to the threat: its head end towards it.
        let face = self.facing(xz).unwrap_or([0.0; 2]);
        let chest = body.chest(feet, face);
        let eyes = body.eyes(feet, face);
        // Seen as the simulation sees a character: by its eyes or by its chest. What hides
        // one only is no cover. Of a threat it is hidden from, the solid that hides it: the
        // one in the way of the line to its eyes, else the one in the way of the line to its
        // chest.
        let mut hidden = 0usize;
        let mut blockers: BTreeMap<EntityId, usize> = BTreeMap::new();
        // The threats the relief hides it from (no solid in the way), one bit each.
        let mut by_relief = 0u32;
        for (i, t) in self.threats.iter().enumerate() {
            // Hidden as `sees` is false: blocked by a solid or by the relief, or a line too
            // far to measure.
            let hidden_from =
                |s: &Option<ray::Sight>| !s.as_ref().is_some_and(|s| s.blocked_by.is_none());
            // Seen by the eyes it is no cover, whatever hides the chest: no line to that.
            let to_eyes = self.sight(t, eyes);
            if !hidden_from(&to_eyes) {
                continue;
            }
            let to_chest = self.sight(t, chest);
            if !hidden_from(&to_chest) {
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
            } else if let Some(bit) = u32::try_from(i).ok().and_then(|i| 1u32.checked_shl(i)) {
                by_relief |= bit;
            }
        }
        // Dead ground is where the arriving character is hidden, not the point alone: from
        // the highest ground within the arrival slack, the lines the relief blocked must be
        // blocked still (2026-12-11).
        if by_relief != 0
            && let Some(short) = self.highest_ground_within(feet, ARRIVAL_SLACK_M)
        {
            let eyes_short = body.eyes(short, face);
            let chest_short = body.chest(short, face);
            for (i, t) in self.threats.iter().enumerate() {
                let Some(bit) = u32::try_from(i).ok().and_then(|i| 1u32.checked_shl(i)) else {
                    continue;
                };
                if by_relief & bit != 0
                    && (self.sees(t, eyes_short, Line::Relief)
                        || self.sees(t, chest_short, Line::Relief))
                {
                    hidden = hidden.saturating_sub(1);
                }
            }
        }
        let protection = hidden as f64 / self.threats.len().max(1) as f64;
        let protected_by = blockers
            .iter()
            .max_by(|(id_a, a), (id_b, b)| a.cmp(b).then(id_b.cmp(id_a)))
            .map(|(id, _)| *id);
        // The leaves, from the eyes over the chest as the character's sight counts them;
        // for a body that lies along the ground, from where its eyes are.
        let concealment = if body.eye_ahead == 0.0 {
            self.concealment(chest, None)
        } else {
            self.concealment(chest, Some(eyes))
        };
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
            stance: body.stance,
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
    /// if a shape or model blocks it. The threat and the character itself block nothing. The
    /// line is named in the memory of the tick, if this is one of its queries
    /// ([`LineMemory`]): whether it was asked before says how many lines a tick shares.
    fn sight(&self, t: &Threat, to: [f64; 3]) -> Option<ray::Sight> {
        let me = self.ask.me;
        let (sight, looked) = ray::line_of_sight_standing_counted(
            self.world,
            self.heights,
            self.standing,
            t.point,
            to,
            |id| Some(id) == me || Some(id) == t.entity,
        );
        self.count(CoverWork::line(Line::Sight, looked));
        if let Some(lines) = self.lines {
            // What the query reads of the line: whether something stands in the way, and
            // which entity gives the cover.
            let answer = sight.as_ref().map_or((true, None), |s| {
                (
                    s.blocked_by.is_some(),
                    s.blocked_by.as_ref().and_then(|f| f.entity),
                )
            });
            let asked = lines.asked(t.point, to, t.entity, me, answer);
            self.count(asked.work());
        }
        crate::profile::mark("cover: rays of sight");
        sight
    }

    /// Whether the threat sees `to`: a clear line of sight, the threat and the character
    /// itself blocking nothing. A yes-or-no line of the question `line`: done at the first
    /// thing in the way.
    fn sees(&self, t: &Threat, to: [f64; 3], line: Line) -> bool {
        let Some(standing) = self.standing else {
            return self.sight(t, to).is_some_and(|s| s.blocked_by.is_none());
        };
        self.count(CoverWork::ray(line));
        let me = self.ask.me;
        let skip = |id| Some(id) == me || Some(id) == t.entity;
        let mut stopped = self.stopped.get();
        let (open, looked) = is_open(
            self.world,
            self.heights,
            standing,
            [t.point, to],
            &skip,
            &mut stopped,
        );
        self.stopped.set(stopped);
        self.count(CoverWork::looked_at(looked));
        crate::profile::mark("cover: rays of sight");
        open
    }

    /// What the plants take away from the threats' sight of a character with its chest at
    /// `chest` (the module docs): the mean over the threats of `1 - visibility`, the
    /// visibility of the better of the lines from the threat's point to its eyes and to its
    /// chest, as a character's sight counts the leaves; 0 without a table of species. The eyes
    /// are `eyes` where they do not stand over the chest (a lying body), else a standing
    /// body's over it.
    fn concealment(&self, chest: [f64; 3], eyes: Option<[f64; 3]>) -> f64 {
        if self.plants.is_empty() {
            return 0.0;
        }
        let eyes = eyes.unwrap_or([
            chest[0],
            chest[1] + self.ask.eye_m - self.ask.chest_m,
            chest[2],
        ]);
        let sum: f64 = self
            .threats
            .iter()
            .map(|t| {
                let seen = [eyes, chest]
                    .into_iter()
                    .map(|to| {
                        let (seen, looked) = vegetation::visibility_counted(
                            self.world,
                            self.index,
                            self.plants,
                            t.point,
                            to,
                        );
                        self.count(CoverWork::line(Line::Leaf, looked));
                        seen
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
        let skip = |id: EntityId| Some(id) == me || self.solids.of_owner(id).next().is_none();
        // Without the index as the lines of a moment ask it, the whole question is asked: the
        // way is a line of this query all the same.
        let (sight, looked) =
            ray::line_of_sight_standing_counted(self.world, None, self.standing, from, to, skip);
        self.count(CoverWork::line(Line::Way, looked));
        match sight {
            Some(s) => match s.blocked_by {
                None => Ok(()),
                Some(found) => Err(found.entity),
            },
            None => Err(None),
        }
    }

    /// Whether [`Picker::clear`] finds the way clear, without what is in it: done at the first
    /// solid. `stopped` is as [`is_open`] has it.
    fn is_clear(&self, a: [f64; 3], b: [f64; 3], stopped: &mut Option<EntityId>) -> bool {
        let Some(standing) = self.standing else {
            return self.clear(a, b).is_ok();
        };
        self.count(CoverWork::ray(Line::Way));
        let me = self.ask.me;
        let skip = |id| Some(id) == me || self.solids.of_owner(id).next().is_none();
        let line = [a, b].map(|p| [p[0], p[1] + KNEE_HEIGHT_M, p[2]]);
        let (open, looked) = is_open(self.world, None, standing, line, &skip, stopped);
        self.count(CoverWork::looked_at(looked));
        open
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
            .of_owner(in_the_way)
            .flat_map(|s| s.around(clearance).into_iter().skip(4))
            .map(|c| self.stand(c))
            .filter(|c| !self.blocked(*c, self.ask.height_m))
            .collect();
        type Way = Option<([Option<[f64; 3]>; 2], f64)>;
        let mut best: Way = None;
        let consider = |best: &mut Way, via: [Option<[f64; 3]>; 2], length: f64| {
            if best.is_none_or(|(_, l)| length < l) {
                *best = Some((via, length));
            }
        };
        // What stood in the way of the whole way stands in that of most to its corners.
        let mut stopped = Some(in_the_way);
        let mut open = |a: [f64; 3], b: [f64; 3]| self.is_clear(a, b, &mut stopped);
        let from_ok: Vec<bool> = corners.iter().map(|c| open(from, *c)).collect();
        let to_ok: Vec<bool> = corners.iter().map(|c| open(*c, to)).collect();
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
                    if i == j || to_ok.get(j) != Some(&true) || !open(*a, *b) {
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
    /// of the threat), with its eyes `eye_m` above its feet.
    fn peek(&self, p: [f64; 3], eye_m: f64) -> Option<[f64; 3]> {
        let t = self.threats.first()?;
        let eye = |f: [f64; 3]| [f[0], f[1] + eye_m, f[2]];
        if self.sees(t, eye(p), Line::Peek) {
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
                    || self.blocked(q, self.ask.height_m)
                    || self.blocked(r, self.ask.height_m)
                    || !self.is_clear(p, q, &mut None)
                {
                    continue;
                }
                if self.sees(t, eye(r), Line::Peek) {
                    return Some(q);
                }
            }
        }
        None
    }
}

/// Whether nothing stands on the line `[from, to]` but those `skip` names: yes or no, done at the
/// first thing it stops at ([`ray::is_blocked`]). `stopped` is what a line like it stopped at,
/// asked first, and is left as what this one stopped at. With what the line looked at.
fn is_open(
    world: &World,
    heights: Option<&HeightField>,
    standing: Standing<'_>,
    [from, to]: [[f64; 3]; 2],
    skip: &dyn Fn(EntityId) -> bool,
    stopped: &mut Option<EntityId>,
) -> (bool, ray::Looked) {
    let between = ray::Between {
        skip,
        everywhere: standing.everywhere,
        last: *stopped,
    };
    let (blocked, by, looked) = ray::is_blocked(world, heights, standing.index, from, to, &between);
    if by.is_some() {
        *stopped = by;
    }
    (!blocked, looked)
}

/// Whether the threat `t` sees a body with its eyes and its chest where they are given, as the
/// query weighs a place: a clear line to either, the threat and `me` itself blocking nothing;
/// and the work of the lines it cast to say so (one when it sees the eyes, else two).
pub(crate) fn sees_body(
    world: &World,
    heights: Option<&HeightField>,
    standing: Standing<'_>,
    me: EntityId,
    t: &Threat,
    [eyes, chest]: [[f64; 3]; 2],
) -> (bool, CoverWork) {
    let skip = |id| id == me || Some(id) == t.entity;
    let mut stopped = None;
    let mut looked = ray::Looked::default();
    let mut sees = |to| {
        let (open, found) = is_open(world, heights, standing, [t.point, to], &skip, &mut stopped);
        looked = looked.plus(found);
        open
    };
    if sees(eyes) {
        return (true, CoverWork::line(Line::Seen, looked));
    }
    (sees(chest), CoverWork::lines(Line::Seen, 2, looked))
}

/// Sorts best first; equal scores (and any score that is not a number, last) keep their
/// order. The search sorts with [`sort_best_first_with`]; the reference does with this.
#[cfg(test)]
fn sort_best_first(points: &mut [CoverPoint]) {
    points.sort_by(|a, b| score_key(b).total_cmp(&score_key(a)));
}

/// [`sort_best_first`], with `beside` (one entry a candidate) sorted along.
fn sort_best_first_with(points: &mut Vec<CoverPoint>, beside: &mut Vec<(f64, u64)>) {
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&a, &b| {
        let key = |i: usize| points.get(i).map_or(f64::NEG_INFINITY, score_key);
        key(b).total_cmp(&key(a))
    });
    *points = order
        .iter()
        .filter_map(|&i| points.get(i).copied())
        .collect();
    *beside = order
        .iter()
        .filter_map(|&i| beside.get(i).copied())
        .collect();
}

/// A candidate's score as it ranks: a score that is not a number ranks last.
fn score_key(c: &CoverPoint) -> f64 {
    if c.score.is_nan() {
        f64::NEG_INFINITY
    } else {
        c.score
    }
}

/// The search as it was before its lines were made fewer and cheaper: for the tests only,
/// the reference [`evaluate`] is held against, answer for answer.
#[cfg(test)]
#[path = "cover_reference.rs"]
pub(crate) mod reference;

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Rng;
    use gamecraft_world::{Component, EntityDraft, Shape};

    /// 400 solids of every kind strewn over 300 m: upright and turned boxes, columns, balls,
    /// long thin beams and logs that lie, and boxes tipped.
    fn strewn(seed: u64) -> World {
        let mut world = World::new("strewn", seed);
        let mut rng = Rng::new(seed);
        for i in 0..400 {
            // A round solid is as wide along z as along x, a ball as tall too.
            let (wide, long) = (rng.range(0.5, 9.0), rng.range(3.0, 40.0));
            let (kind, size, pitch_deg) = match i % 6 {
                0 => (ShapeKind::Box, [wide, 2.5, 0.4], 0.0),
                1 => (ShapeKind::Cylinder, [wide, 3.0, wide], 0.0),
                2 => (ShapeKind::Sphere, [wide; 3], 0.0),
                3 => (ShapeKind::Cylinder, [0.7, long, 0.7], 90.0),
                4 => (ShapeKind::Box, [1.0, long, 1.0], 80.0),
                _ => (ShapeKind::Box, [2.0, 1.0, 2.0], 20.0),
            };
            world
                .add_entity(EntityDraft {
                    name: format!("solid {i}"),
                    position: [rng.range(-150.0, 150.0), 0.0, rng.range(-150.0, 150.0)],
                    rotation_y_deg: rng.range(0.0, 360.0),
                    pitch_deg,
                    components: vec![Component::Shape(Shape {
                        kind,
                        size,
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world
    }

    /// The solids found through the index are those a walk over all of them finds: the answer
    /// is the same to the bit, and a question looks at a part of them only.
    #[test]
    fn the_index_and_a_walk_over_every_solid_give_one_answer() {
        for seed in 1..=4 {
            let world = strewn(seed);
            let kept = CoverWorld::of(&world);
            let index = SpatialIndex::build(&world);
            let mut rng = Rng::new(seed + 100);
            for _ in 0..12 {
                let feet = [rng.range(-140.0, 140.0), 0.0, rng.range(-140.0, 140.0)];
                let threats = [Threat {
                    point: [feet[0] + rng.range(-60.0, 60.0), 1.6, feet[2] + 45.0],
                    entity: None,
                }];
                let ask = CoverAsk {
                    me: None,
                    feet,
                    height_m: 1.8,
                    chest_m: 1.17,
                    eye_m: 1.6,
                    radius_m: 0.3,
                    search_m: rng.range(5.0, 25.0),
                    threats: &threats,
                    friends: &[],
                    concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
                    towards: (seed % 2 == 0).then_some(threats[0].point),
                    upright: 1.0,
                    seated: None,
                };
                let asked = |index: Option<&SpatialIndex>| {
                    let mut work = CoverWork::ZERO;
                    let none = BTreeMap::new();
                    let everywhere = index.map(|i| i.standing_everywhere(&world));
                    let index = index.zip(everywhere.as_deref());
                    let index = index.map(|(index, everywhere)| Standing { index, everywhere });
                    let found = evaluate(
                        &world,
                        None,
                        index,
                        None,
                        &kept.solids,
                        &none,
                        &ask,
                        &mut work,
                    );
                    (found, work)
                };
                let ((through, work), (walked, all)) = (asked(Some(&index)), asked(None));
                assert_eq!(through, walked, "seed {seed}, {feet:?}");
                assert_eq!((work.rays, work.weighs), (all.rays, all.weighs));
                assert!(work.solids < all.solids, "{work:?} against {all:?}");
            }
        }
    }
}
