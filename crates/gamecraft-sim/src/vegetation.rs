//! Vegetation as cover: what the leaves along a line of sight take away from it
//! (`docs/design/ballistics.md`, *Perception*).
//!
//! A plant of the document is a **crown** to a line of sight: an ellipsoid standing on the
//! entity's position, as wide as its species' mature width and as tall as its mature height
//! above where its leaves begin (the ground for a bush, a tuft of grass or ground cover; the
//! top of the trunk for a tree, a conifer or a palm), centred on that position and sized by
//! the plant's growth and the entity's scale, as the renderer sizes it. The trunk is no cover:
//! too narrow to hide a character; it is a ray's to hit (`query.raycast` with `plants: true`),
//! and a round's, health or no health ([`crate::combat`]).
//!
//! Every crown a line crosses takes visibility away by Beer-Lambert's law, as the mist and the
//! rain do: the share left is `exp(-density * length inside)`, over the crowns of the line
//! together, each with its density: its kind's ([`PlantSpecies::density_per_m`]: the table of
//! the design doc) unless the plant says its own (`Plant::leaf_density_per_m`), and thinned
//! when the crown is out of leaf ([`PlantSpecies::density_for`]: a species that drops its
//! leaves under the world's `leaf_fraction` keeps [`BARE_CROWN_SHARE`] of it at 0, all of it
//! at 1, linear between). [`leaves_along`] lists the crowns a ray passes through, for a query
//! that says what it went through. **The seer's own crown hides little of what it sees
//! outward**: a line that
//! starts inside a crown does not count its first [`OWN_CROWN_FREE_M`] metres inside that
//! crown. So a character half a metre inside a bush sees out as if it stood in the open, and
//! is seen from outside only within the small share of the seer's range the leaves leave.
//! Nothing of this counts for a line that starts outside every crown: a hedge in between hides
//! both ways.
//!
//! A **hedge** is a row of plants of a species the table marks as a hedge kind
//! ([`PlantSpecies::hedge`]), each within [`HEDGE_GAP_M`] of the next: its plants are not three
//! shrubs to the eye but one wall of leaves. Where two of them stand close enough
//! ([`hedge_neighbours`]) a line of sight takes the slab between them as leaves, from the
//! ground to the top of the crown, as wide as the crown, and not the plant's ellipsoid, which
//! thins towards its ends and leaves the way between two plants open
//! (`docs/design/ai.md`, *Concealment*).
//!
//! The engine hands the species over ([`crate::Sim::set_plant_species`]); a simulation without
//! them sees through every plant. Pure `f64` maths in a fixed order (the plants in id order),
//! and nothing of it is in the state hash: what is seen is worked out from the world each time.

use std::collections::BTreeMap;

use gamecraft_math::{Orientation, Portable, rad_to_deg};
use gamecraft_world::{Entity, EntityId, Plant, World};

use crate::index::SpatialIndex;
use crate::ray;

/// The first metres of a line that starts inside a crown which are not counted, metres.
pub const OWN_CROWN_FREE_M: f64 = 1.0;

/// A species of the plant library as the sight of a character takes it: what the engine hands
/// a simulation ([`crate::Sim::set_plant_species`]) and an index is built with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantSpecies {
    /// The mature size of the plant, `[width, height]` in metres.
    pub size_m: [f64; 2],
    /// How far above the plant's base the leaves begin, metres, for a mature plant: 0 for a
    /// bush, a tuft of grass or ground cover; the top of the trunk for a tree, a conifer or a
    /// palm: the length of the trunk a felling makes a body of ([`crate::felling`]).
    pub crown_base_m: f64,
    /// The radius of the trunk at the base, metres, for a mature plant; `None` for a plant
    /// without a trunk of its own (a shrub of several stems, grass, a hedge, a climber, a
    /// perennial), which cannot be felled.
    pub trunk_radius_m: Option<f64>,
    /// How thick the leaves are: the extinction of a line of sight per metre inside the crown
    /// (the share left after `d` metres is `exp(-density * d)`). 0 hides nothing.
    pub density_per_m: f64,
    /// Whether it drops its leaves in winter (the library's own word for it, `deciduous`: a
    /// grass, which keeps its blades through the winter, does not): the world's `leaf_fraction`
    /// then thins its crown.
    pub deciduous: bool,
    /// Whether it is a hedge kind (the library's hedge segments): planted in a row, each
    /// within [`HEDGE_GAP_M`] of the next, its plants are one line of leaves to a line of
    /// sight and one cover to the cover query ([`hedge_neighbours`]). Off by default: a bush,
    /// a tree and a tuft of grass stand alone whatever their neighbours are.
    pub hedge: bool,
}

/// How far apart, centre to centre, two plants of a hedge kind may stand to be one hedge
/// ([`hedge_neighbours`]). The library's hedge segments are 1 m long and tile end to end; two
/// planted a little loose, with a gap no wider than a segment, are still one line of leaves,
/// and three apart are two shrubs with a way between them.
pub const HEDGE_GAP_M: f64 = 2.0;

/// The share of its leaves a crown keeps when it is out of leaf: its branches and its twigs,
/// which take away little of a line's visibility. An estimate, chosen so that a bare crown
/// hides little, as the design doc asks: a tenth of a shrub's 4 per metre is 0.4, under every
/// kind in leaf but a palm (0.5), so a character half a metre inside a bare shrub is seen at
/// 246 m of a 300 m range instead of 41 m. Not measured here; the one number to change when
/// a measured one is wanted.
pub const BARE_CROWN_SHARE: f64 = 0.1;

impl PlantSpecies {
    /// How thick the crown of `plant` is against a line of sight, per metre: the plant's own
    /// density where it gives a usable one (finite and 0 or more: what the document accepts),
    /// else the species'; and for a species that drops its leaves, thinned by the share of
    /// leaves it carries ([`BARE_CROWN_SHARE`] of it at 0, all of it at 1, linear between). In
    /// full leaf, and for a species that keeps its leaves, the number is the plant's or the
    /// species' itself, to the bit: a world that says nothing about the season sees what it
    /// always saw. A share that is not a number counts as 1; one outside 0 to 1 as its
    /// nearest end.
    pub fn density_for(&self, plant: &Plant, leaf_fraction: f64) -> f64 {
        let full = plant
            .leaf_density_per_m
            .filter(|d| d.is_finite() && *d >= 0.0)
            .unwrap_or(self.density_per_m);
        let leaves = if leaf_fraction.is_finite() {
            leaf_fraction.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if !self.deciduous || leaves >= 1.0 {
            full
        } else {
            full * (BARE_CROWN_SHARE + (1.0 - BARE_CROWN_SHARE) * leaves)
        }
    }
}

/// A crown a ray passes through ([`leaves_along`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaf {
    /// The plant.
    pub entity: EntityId,
    /// Where along the ray it enters the crown, metres from the origin; 0 when the ray starts
    /// inside it.
    pub enter_m: f64,
    /// The length of the ray inside the crown that is counted, metres: not the first
    /// [`OWN_CROWN_FREE_M`] of a ray that starts inside it, nor anything beyond the ray's end.
    pub length_m: f64,
    /// The density the crown was taken at, per metre: the plant's own or its species', thinned
    /// when it is out of leaf ([`PlantSpecies::density_for`]).
    pub density_per_m: f64,
    /// The leaves met in it: its density over its length.
    pub depth: f64,
}

/// The crown of a plant entity of a species the table knows: the centre and the semi-axes
/// (`x`, `y`, `z`) of its ellipsoid, world metres. `None` for an entity without a plant, for a
/// felled one (its trunk lies or falls: what stands is a stump, which hides nobody), for one
/// of a species the table does not list, and for a crown that is not a positive finite size.
pub fn crown(e: &Entity, species: &PlantSpecies) -> Option<([f64; 3], [f64; 3])> {
    let plant = e.standing_plant()?;
    let [width, height] = species.size_m;
    let size = plant.growth * e.scale.middle();
    let radius = width / 2.0 * size;
    // The leaves never begin above the top of the plant.
    let base = species.crown_base_m.min(height) * size;
    let half = (height - species.crown_base_m.min(height)) / 2.0 * size;
    let [x, y, z] = e.position;
    if !(radius.is_finite()
        && radius > 0.0
        && half.is_finite()
        && half > 0.0
        && [x, y, z].iter().all(|v| v.is_finite()))
    {
        return None;
    }
    Some(([x, y + base + half, z], [radius, half, radius]))
}

/// Where a line is inside an ellipsoid: the parameters along the unit direction where it
/// enters and leaves (the entry is behind the origin when the line starts inside, or on the
/// surface).
#[derive(Clone, Copy)]
struct Inside {
    enter_m: f64,
    leave_m: f64,
    starts_inside: bool,
}

/// The length of the line that lies inside an ellipsoid, up to `reach` metres along it, without
/// the first [`OWN_CROWN_FREE_M`] metres when the line starts inside it: 0 when it misses or
/// lies beyond `reach`.
fn chord(inside: Inside, reach: f64) -> f64 {
    let free = if inside.starts_inside {
        OWN_CROWN_FREE_M
    } else {
        0.0
    };
    let length = (inside.leave_m.min(reach) - inside.enter_m.max(free)).max(0.0);
    if length.is_finite() { length } else { 0.0 }
}

/// Whether the line from `from` along the unit `dir` is inside the ellipsoid of `centre` and
/// `axes` somewhere: where it enters and leaves. `None` when it misses.
fn inside_ellipsoid(
    centre: [f64; 3],
    axes: [f64; 3],
    from: [f64; 3],
    dir: [f64; 3],
) -> Option<Inside> {
    // In the ellipsoid's own space it is the unit sphere.
    let o = [
        (from[0] - centre[0]) / axes[0],
        (from[1] - centre[1]) / axes[1],
        (from[2] - centre[2]) / axes[2],
    ];
    let d = [dir[0] / axes[0], dir[1] / axes[1], dir[2] / axes[2]];
    // |o + t d|^2 = 1: a t^2 + 2 h t + c = 0.
    let a = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let h = o[0] * d[0] + o[1] * d[1] + o[2] * d[2];
    let c = o[0] * o[0] + o[1] * o[1] + o[2] * o[2] - 1.0;
    let starts_inside = c <= 0.0;
    let disc = h * h - a * c;
    if !(a.is_finite() && a > 0.0 && disc.is_finite() && disc >= 0.0) {
        return None;
    }
    let root = disc.sqrt();
    let enter = (-h - root) / a;
    let leave = (-h + root) / a;
    if !(enter.is_finite() && leave.is_finite()) {
        return None;
    }
    Some(Inside {
        enter_m: enter,
        leave_m: leave,
        starts_inside,
    })
}

/// The crown a line meets in one entity.
struct CrownOf<'a> {
    plant: &'a Plant,
    species: &'a PlantSpecies,
    /// The centre and the axes of the ellipsoid.
    ellipsoid: ([f64; 3], [f64; 3]),
}

/// The crown a line meets in one entity, for an entity with a plant of a species the table
/// lists.
fn crown_of<'a>(e: &'a Entity, species: &'a BTreeMap<String, PlantSpecies>) -> Option<CrownOf<'a>> {
    let plant = e.plant()?;
    let known = species.get(&plant.species)?;
    let (centre, axes) = crown(e, known)?;
    Some(CrownOf {
        plant,
        species: known,
        ellipsoid: (centre, axes),
    })
}

/// The depth of leaves a line meets in one entity: its crown's density
/// ([`PlantSpecies::density_for`]) over the length of the line inside it; 0 for anything
/// without a crown or beyond the line's reach.
fn depth_in(
    e: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
    leaf_fraction: f64,
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> f64 {
    let Some(crown) = crown_of(e, species) else {
        return 0.0;
    };
    let Some(inside) = inside_ellipsoid(crown.ellipsoid.0, crown.ellipsoid.1, from, dir) else {
        return 0.0;
    };
    let depth = chord(inside, reach) * crown.species.density_for(crown.plant, leaf_fraction);
    if depth.is_finite() { depth } else { 0.0 }
}

/// The crown a ray passes through in one entity, where it does; `None` without a crown or
/// when nothing of the ray inside it is counted.
fn leaf_in(
    e: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
    leaf_fraction: f64,
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> Option<Leaf> {
    let crown = crown_of(e, species)?;
    let inside = inside_ellipsoid(crown.ellipsoid.0, crown.ellipsoid.1, from, dir)?;
    let length_m = chord(inside, reach);
    if length_m <= 0.0 {
        return None;
    }
    let density_per_m = crown.species.density_for(crown.plant, leaf_fraction);
    Some(Leaf {
        entity: e.id,
        enter_m: inside.enter_m.max(0.0),
        length_m,
        density_per_m,
        depth: density_per_m * length_m,
    })
}

/// Whether the table lists a species that is a hedge kind ([`PlantSpecies::hedge`]): only then
/// does a line of sight or a cover query look for hedges at all, so a world whose table has
/// none of them sees what it always saw.
pub fn has_hedges(species: &BTreeMap<String, PlantSpecies>) -> bool {
    species.values().any(|s| s.hedge)
}

/// The plant of `e` where it is of a hedge kind the table knows, with its species.
fn hedge_kind<'a>(
    e: &'a Entity,
    species: &'a BTreeMap<String, PlantSpecies>,
) -> Option<(&'a Plant, &'a PlantSpecies)> {
    let plant = e.plant()?;
    let known = species.get(&plant.species)?;
    known.hedge.then_some((plant, known))
}

/// The plants of the same hedge kind as `e` within [`HEDGE_GAP_M`] of it, in id order: the
/// hedge `e` stands in. Empty for a plant on its own, for one of a kind that is not a hedge
/// kind or that the table does not list, and across a gap wider than a segment. Through
/// `index` only the plants near it are looked at; without one, every one.
pub fn hedge_neighbours(
    world: &World,
    index: Option<&SpatialIndex>,
    e: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
) -> Vec<EntityId> {
    let Some((plant, _)) = hedge_kind(e, species) else {
        return Vec::new();
    };
    let [x, _, z] = e.position;
    if !(x.is_finite() && z.is_finite()) {
        return Vec::new();
    }
    let kind = plant.species.as_str();
    let near = match index {
        Some(index) => index.near([x, z], HEDGE_GAP_M),
        None => world.entities().map(|o| o.id).collect(),
    };
    near.into_iter()
        .filter_map(|id| world.entity(id))
        .filter(|o| o.id != e.id)
        .filter(|o| hedge_kind(o, species).is_some_and(|(p, _)| p.species == kind))
        .filter(|o| {
            let (dx, dz) = (o.position[0] - x, o.position[2] - z);
            (dx * dx + dz * dz).sqrt() < HEDGE_GAP_M
        })
        .map(|o| o.id)
        .collect()
}

/// Half a hedge: the slab of leaves one plant of a hedge kind makes with one of its
/// neighbours, from its own place to half way to that neighbour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HalfHedge {
    /// The plant.
    entity: EntityId,
    /// Where the slab begins and ends on the ground (x, z): the plant's place, and the
    /// middle of the way to its neighbour.
    from: [f64; 2],
    to: [f64; 2],
    /// Half the slab's thickness: the semi-axis of the plant's crown.
    half_width: f64,
    /// The bottom and the top of the slab: the bottom and the top of the crown.
    bottom: f64,
    top: f64,
    /// How thick its leaves are, as the plant's crown is taken at ([`PlantSpecies::density_for`]).
    density_per_m: f64,
}

/// The halves of the hedges `e` stands in, one per neighbour ([`hedge_neighbours`]), each
/// with the plant's own size and leaves. Empty for a plant that stands alone, is of another
/// kind, or has no crown of a positive size. Where there is one, a line of sight takes the
/// slabs and not the crown: a hedge is a wall of leaves from the ground to its top, not an
/// ellipsoid that thins towards its ends.
fn hedge_halves(
    world: &World,
    index: Option<&SpatialIndex>,
    e: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
    leaf_fraction: f64,
) -> Vec<HalfHedge> {
    let Some((plant, known)) = hedge_kind(e, species) else {
        return Vec::new();
    };
    let Some((centre, axes)) = crown(e, known) else {
        return Vec::new();
    };
    let from = [e.position[0], e.position[2]];
    hedge_neighbours(world, index, e, species)
        .into_iter()
        .map(|id| {
            let other = world
                .entity(id)
                .map_or(from, |o| [o.position[0], o.position[2]]);
            HalfHedge {
                entity: e.id,
                from,
                to: [(from[0] + other[0]) / 2.0, (from[1] + other[1]) / 2.0],
                half_width: axes[0],
                bottom: centre[1] - axes[1],
                top: centre[1] + axes[1],
                density_per_m: known.density_for(plant, leaf_fraction),
            }
        })
        .collect()
}

/// Where the line from `from` along the unit `dir` is inside the slab of a half hedge: the
/// stretch of the line within `half_width` of the way from one end of the slab to the other,
/// between its bottom and its top (a disc round each end, and a turned box along the way
/// between them); `None` when it misses. The entry is 0 for a line that starts inside.
fn through_hedge(h: &HalfHedge, from: [f64; 3], dir: [f64; 3]) -> Option<Inside> {
    let height = h.top - h.bottom;
    let (ex, ez) = (h.to[0] - h.from[0], h.to[1] - h.from[1]);
    let length = (ex * ex + ez * ez).sqrt();
    let mut enter = f64::INFINITY;
    let mut leave: f64 = 0.0;
    let mut starts_inside = false;
    let mut take = |cut: Option<ray::Cut>| {
        if let Some(cut) = cut {
            starts_inside |= cut.hit.distance_m == 0.0;
            enter = enter.min(cut.hit.distance_m);
            leave = leave.max(cut.exit.distance_m);
        }
    };
    let disc =
        |p: [f64; 2]| ray::cut_cylinder(from, dir, [p[0], h.bottom, p[1]], h.half_width, height);
    take(disc(h.from));
    take(disc(h.to));
    if length.is_finite() && length > 0.0 && h.half_width.is_finite() && h.half_width > 0.0 {
        // The box's own x runs along the way: a yaw turns +x to (cos, 0, -sin).
        let yaw_deg = rad_to_deg((-ez).patan2(ex));
        let centre = [
            (h.from[0] + h.to[0]) / 2.0,
            (h.bottom + h.top) / 2.0,
            (h.from[1] + h.to[1]) / 2.0,
        ];
        take(ray::cut_box_oriented(
            from,
            dir,
            centre,
            [length / 2.0, height / 2.0, h.half_width],
            Orientation::yaw(yaw_deg),
        ));
    }
    enter.is_finite().then_some(Inside {
        enter_m: enter,
        leave_m: leave,
        starts_inside,
    })
}

/// The hedges a line passes through, as [`leaves_along`] lists them: one leaf per stretch
/// of the line inside the slabs of `halves`, from where it first meets the hedge to where it
/// leaves it, with the leaves of the densest plant over it (where two halves lie over each
/// other, at a joint, it is one plant's leaves, not both). Not the first
/// [`OWN_CROWN_FREE_M`] where the line starts inside a hedge, nor anything beyond `reach`.
fn through_hedges(halves: &[HalfHedge], from: [f64; 3], dir: [f64; 3], reach: f64) -> Vec<Leaf> {
    let mut spans: Vec<(Inside, f64, EntityId)> = Vec::new();
    for h in halves {
        if let Some(inside) = through_hedge(h, from, dir) {
            spans.push((inside, h.density_per_m, h.entity));
        }
    }
    // The ends of the spans, each once: between one and the next the line is in the same spans.
    let mut cuts: Vec<f64> = Vec::with_capacity(2 * spans.len());
    for (inside, _, _) in &spans {
        cuts.push(inside.enter_m.min(reach));
        cuts.push(inside.leave_m.min(reach));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let free = if spans.iter().any(|(i, _, _)| i.starts_inside) {
        OWN_CROWN_FREE_M
    } else {
        0.0
    };
    let mut leaves: Vec<Leaf> = Vec::new();
    // Where the last leaf ends, with the leaves it was taken at: a piece that carries on
    // with the same ones is the same leaf.
    let mut last: Option<(f64, f64, EntityId)> = None;
    for pair in cuts.windows(2) {
        let [p, q] = pair else {
            continue;
        };
        let (p, q) = (*p, *q);
        if q <= p {
            continue;
        }
        let mut densest: Option<(f64, EntityId)> = None;
        for (inside, density, entity) in &spans {
            if inside.enter_m <= p
                && inside.leave_m >= q
                && densest.is_none_or(|(d, _)| *density > d)
            {
                densest = Some((*density, *entity));
            }
        }
        let Some((density_per_m, entity)) = densest else {
            continue;
        };
        let enter_m = p.max(free);
        if q <= enter_m {
            continue;
        }
        match last {
            Some((end, d, id)) if end == enter_m && d == density_per_m && id == entity => {
                if let Some(leaf) = leaves.last_mut() {
                    leaf.length_m = q - leaf.enter_m;
                    leaf.depth = density_per_m * leaf.length_m;
                }
            }
            _ => leaves.push(Leaf {
                entity,
                enter_m,
                length_m: q - enter_m,
                density_per_m,
                depth: density_per_m * (q - enter_m),
            }),
        }
        last = Some((q, density_per_m, entity));
    }
    leaves
}

/// Whether `e` stands in a hedge ([`hedge_halves`]): its halves go to `halves`, and its crown
/// is nothing of it any more.
fn in_a_hedge(
    world: &World,
    index: Option<&SpatialIndex>,
    e: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
    leaf_fraction: f64,
    halves: &mut Vec<HalfHedge>,
) -> bool {
    let parts = hedge_halves(world, index, e, species, leaf_fraction);
    if parts.is_empty() {
        return false;
    }
    halves.extend(parts);
    true
}

/// The crowns a ray from `from` along the unit `dir` passes through up to `reach` metres:
/// each with where it enters, how much of the ray inside it is counted, the density it was
/// taken at and the depth of leaves met, counting the plants in id order (the order
/// [`visibility_along`] sums them in, so the depths add up to the same total, to the bit),
/// then the hedges it passes through, one leaf per stretch of the line inside them. Through
/// `index` only the entities
/// the ray's ground projection crosses are looked at; without one, every entity. A ray that
/// starts inside a crown enters it at 0 and does not count its first [`OWN_CROWN_FREE_M`]
/// metres inside it.
pub fn leaves_along(
    world: &World,
    index: Option<&SpatialIndex>,
    species: &BTreeMap<String, PlantSpecies>,
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> Vec<Leaf> {
    let leaf_fraction = world.environment.leaf_fraction.unwrap_or(1.0);
    let hedges = has_hedges(species);
    let mut halves: Vec<HalfHedge> = Vec::new();
    let mut leaves = Vec::new();
    let mut count = |e: &Entity| {
        if hedges && in_a_hedge(world, index, e, species, leaf_fraction, &mut halves) {
            return;
        }
        if let Some(leaf) = leaf_in(e, species, leaf_fraction, from, dir, reach) {
            leaves.push(leaf);
        }
    };
    match index.and_then(|i| i.ray_candidates(from, dir, reach)) {
        Some(ids) => ids
            .iter()
            .filter_map(|&id| world.entity(id))
            .for_each(&mut count),
        None => world.entities().for_each(&mut count),
    }
    leaves.extend(through_hedges(&halves, from, dir, reach));
    leaves
}

/// The visibility the plants leave along the straight line from `from` to `to`, 0 to 1: 1 with
/// no leaf in the way (also when the table of species is empty, or either point is not
/// finite), and `exp(-sum of density * length inside)` over every crown the line crosses,
/// counting the plants in id order. A line that starts inside a crown does not count its first
/// [`OWN_CROWN_FREE_M`] metres inside that crown (the module docs). Through `index` only the
/// entities the line's ground projection crosses are looked at; without one, every entity.
pub fn visibility(
    world: &World,
    index: Option<&SpatialIndex>,
    species: &BTreeMap<String, PlantSpecies>,
    from: [f64; 3],
    to: [f64; 3],
) -> f64 {
    visibility_counted(world, index, species, from, to).0
}

/// [`visibility`], and what the line looked at ([`ray::Looked`]).
pub(crate) fn visibility_counted(
    world: &World,
    index: Option<&SpatialIndex>,
    species: &BTreeMap<String, PlantSpecies>,
    from: [f64; 3],
    to: [f64; 3],
) -> (f64, ray::Looked) {
    if species.is_empty() || from.iter().any(|v| !v.is_finite()) {
        return (1.0, ray::Looked::default());
    }
    let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    if delta.iter().any(|v| !v.is_finite()) {
        return (1.0, ray::Looked::default());
    }
    let Some(dir) = ray::normalize(delta) else {
        return (1.0, ray::Looked::default());
    };
    // The length along the unit direction, exact for the axis-aligned cases.
    let reach = dir[0] * delta[0] + dir[1] * delta[1] + dir[2] * delta[2];
    if !(reach.is_finite() && reach > 0.0) {
        return (1.0, ray::Looked::default());
    }
    visibility_along_counted(world, index, species, from, dir, reach)
}

/// [`visibility`] along a ray: from `from` along the unit `dir` up to `reach` metres, the
/// same sum in the same order ([`leaves_along`]), so a query that casts a ray and a line of
/// sight over the same way give the same number. 1 without a positive finite reach.
pub fn visibility_along(
    world: &World,
    index: Option<&SpatialIndex>,
    species: &BTreeMap<String, PlantSpecies>,
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> f64 {
    visibility_along_counted(world, index, species, from, dir, reach).0
}

/// [`visibility_along`], and what the line looked at ([`ray::Looked`]): the plants it was
/// tested against, and how many it went into (a crown it enters, a stretch of a hedge).
pub(crate) fn visibility_along_counted(
    world: &World,
    index: Option<&SpatialIndex>,
    species: &BTreeMap<String, PlantSpecies>,
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> (f64, ray::Looked) {
    if species.is_empty() || !(reach.is_finite() && reach > 0.0) {
        return (1.0, ray::Looked::default());
    }
    let leaf_fraction = world.environment.leaf_fraction.unwrap_or(1.0);
    let hedges = has_hedges(species);
    let mut halves: Vec<HalfHedge> = Vec::new();
    let mut looked = ray::Looked::default();
    let mut depth = |e: &Entity| -> f64 {
        looked.tested += 1;
        if hedges && in_a_hedge(world, index, e, species, leaf_fraction, &mut halves) {
            return 0.0;
        }
        let depth = depth_in(e, species, leaf_fraction, from, dir, reach);
        looked.met += usize::from(depth > 0.0);
        depth
    };
    let mut total: f64 = match index.and_then(|i| i.ray_candidates(from, dir, reach)) {
        Some(ids) => ids
            .iter()
            .filter_map(|&id| world.entity(id))
            .map(&mut depth)
            .sum(),
        None => world.entities().map(&mut depth).sum(),
    };
    if hedges {
        for leaf in through_hedges(&halves, from, dir, reach) {
            total += leaf.depth;
            looked.met += 1;
        }
    }
    if total == 0.0 {
        return (1.0, looked);
    }
    let left = (-total).pexp();
    if left.is_finite() {
        (left.clamp(0.0, 1.0), looked)
    } else {
        (0.0, looked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Plant, Scale, Shape, ShapeKind};

    fn bush(species: &str, growth: f64) -> Plant {
        Plant {
            species: species.into(),
            seed: 0,
            growth,
            leaf_density_per_m: None,
            felled: None,
        }
    }

    /// A plant of `species` with a density of its own.
    fn bush_of(species: &str, density: f64) -> Plant {
        Plant {
            leaf_density_per_m: Some(density),
            felled: None,
            ..bush(species, 1.0)
        }
    }

    /// A world with flat terrain of 256 m and a character-sized stand-in (an entity to give
    /// the index a member), with the plants added by the tests.
    fn world() -> World {
        let mut w = World::new("veil", 1);
        w.terrain = Some(gamecraft_world::Terrain {
            size_m: 256.0,
            cell_m: 4.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        w
    }

    fn add(w: &mut World, name: &str, position: [f64; 3], component: Component) -> EntityId {
        w.add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap()
    }

    fn table(entries: &[(&str, [f64; 2], f64, f64)]) -> BTreeMap<String, PlantSpecies> {
        table_of(entries, true)
    }

    /// [`table`] with whether every species in it drops its leaves.
    fn table_of(
        entries: &[(&str, [f64; 2], f64, f64)],
        deciduous: bool,
    ) -> BTreeMap<String, PlantSpecies> {
        entries
            .iter()
            .map(|(id, size, base, density)| {
                (
                    id.to_string(),
                    PlantSpecies {
                        size_m: *size,
                        crown_base_m: *base,
                        trunk_radius_m: None,
                        density_per_m: *density,
                        deciduous,
                        hedge: false,
                    },
                )
            })
            .collect()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    use gamecraft_world::EntityId;

    #[test]
    fn the_crown_is_an_ellipsoid_standing_on_the_position() {
        let mut w = world();
        let id = add(
            &mut w,
            "Bush",
            [1.0, 2.0, 3.0],
            Component::Plant(bush("bush", 1.0)),
        );
        let species = table(&[
            ("bush", [4.0, 3.0], 0.0, 4.0),
            ("oak", [10.0, 20.0], 5.0, 1.0),
        ]);
        let e = w.entity(id).unwrap();
        assert_eq!(
            crown(e, &species["bush"]),
            Some(([1.0, 3.5, 3.0], [2.0, 1.5, 2.0]))
        );
        // Another species: a crown that begins above the trunk, still centred on the plant.
        assert_eq!(
            crown(e, &species["oak"]),
            Some(([1.0, 2.0 + 5.0 + 7.5, 3.0], [5.0, 7.5, 5.0]))
        );
        // Half grown, scaled twice: the mature size.
        w.entity_mut(id)
            .unwrap()
            .set_component(Component::Plant(bush("bush", 0.5)));
        w.set_scale(id, Scale::per_axis(2.0, 2.0, 2.0)).unwrap();
        let e = w.entity(id).unwrap();
        assert_eq!(
            crown(e, &species["bush"]),
            Some(([1.0, 3.5, 3.0], [2.0, 1.5, 2.0]))
        );
        // A crown base above the top is the top: no crown.
        let odd = table(&[("odd", [4.0, 3.0], 9.0, 4.0)]);
        assert_eq!(crown(e, &odd["odd"]), None);
        // Without a plant: none.
        let shape = add(
            &mut w,
            "Crate",
            [0.0; 3],
            Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0; 3],
                color: [0.5; 3],
                solid: true,
                ..Shape::default()
            }),
        );
        assert_eq!(crown(w.entity(shape).unwrap(), &species["bush"]), None);
    }

    #[test]
    fn a_line_through_a_bush_loses_visibility_by_beer_lambert() {
        let mut w = world();
        add(
            &mut w,
            "Bush",
            [0.0; 3],
            Component::Plant(bush("bush", 1.0)),
        );
        let species = table(&[("bush", [4.0, 3.0], 0.0, 4.0)]);
        // Through the middle: 4 m of leaves at 4 per metre.
        let v = visibility(&w, None, &species, [-10.0, 1.5, 0.0], [10.0, 1.5, 0.0]);
        assert!((v - (-16.0f64).pexp()).abs() < 1e-12, "{v}");
        // Above the bush: nothing.
        assert_eq!(
            visibility(&w, None, &species, [-10.0, 5.0, 0.0], [10.0, 5.0, 0.0]),
            1.0
        );
        // Beside it: nothing. Without a table: nothing.
        assert_eq!(
            visibility(&w, None, &species, [-10.0, 1.0, 3.0], [10.0, 1.0, 3.0]),
            1.0
        );
        assert_eq!(
            visibility(
                &w,
                None,
                &BTreeMap::new(),
                [-10.0, 1.5, 0.0],
                [10.0, 1.5, 0.0]
            ),
            1.0
        );
        // Starting inside: the first metre is free, the metre from there to the far edge is
        // counted; from outside to a point inside: all of it counts.
        let v = visibility(&w, None, &species, [0.0, 1.5, 0.0], [10.0, 1.5, 0.0]);
        assert!((v - (-4.0f64).pexp()).abs() < 1e-12, "{v}");
        let v = visibility(&w, None, &species, [-10.0, 1.5, 0.0], [0.0, 1.5, 0.0]);
        assert!((v - (-8.0f64).pexp()).abs() < 1e-12, "{v}");
        // The free metre is never more than the line: from the centre to a point a metre away
        // nothing counts; half a metre beyond it, half a metre does.
        assert_eq!(
            visibility(&w, None, &species, [0.0, 1.5, 0.0], [1.0, 1.5, 0.0]),
            1.0
        );
        let v = visibility(&w, None, &species, [0.0, 1.5, 0.0], [1.5, 1.5, 0.0]);
        assert!((v - (-2.0f64).pexp()).abs() < 1e-12, "{v}");
        // A point on itself, and a non-finite point: 1.
        assert_eq!(
            visibility(&w, None, &species, [0.0, 1.5, 0.0], [0.0, 1.5, 0.0]),
            1.0
        );
        assert_eq!(
            visibility(&w, None, &species, [f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
            1.0
        );
    }

    #[test]
    fn two_bushes_add_up_and_the_order_is_by_id() {
        let mut w = world();
        let a = add(&mut w, "A", [0.0; 3], Component::Plant(bush("bush", 1.0)));
        let b = add(
            &mut w,
            "B",
            [10.0, 0.0, 0.0],
            Component::Plant(bush("thin", 1.0)),
        );
        assert!(b > a, "ids grow");
        let species = table(&[
            ("bush", [4.0, 3.0], 0.0, 4.0),
            ("thin", [2.0, 3.0], 0.0, 1.0),
        ]);
        let v = visibility(&w, None, &species, [-10.0, 1.5, 0.0], [30.0, 1.5, 0.0]);
        assert!((v - (-(16.0 + 2.0)).pexp()).abs() < 1e-12, "{v}");
        // The same through the index, to the bit.
        let index = SpatialIndex::build_with_plants(&w, std::sync::Arc::new(species.clone()));
        assert_eq!(
            visibility(
                &w,
                Some(&index),
                &species,
                [-10.0, 1.5, 0.0],
                [30.0, 1.5, 0.0]
            ),
            v
        );
    }

    #[test]
    fn a_plant_with_its_own_density_hides_by_it() {
        let mut w = world();
        let sparse = add(
            &mut w,
            "Sparse",
            [0.0; 3],
            Component::Plant(bush_of("bush", 1.0)),
        );
        // A plant that says 0 hides nothing, though its species is a shrub.
        let clear = add(
            &mut w,
            "See-through",
            [10.0, 0.0, 0.0],
            Component::Plant(bush_of("bush", 0.0)),
        );
        let species = table(&[("bush", [4.0, 3.0], 0.0, 4.0)]);
        let from = [-10.0, 1.5, 0.0];
        // Through the middle of the sparse one: 4 m of leaves at its 1 per metre, not the
        // species' 4.
        let v = visibility(&w, None, &species, from, [10.0, 1.5, 0.0]);
        assert!(near(v, (-4.0f64).pexp()), "{v}");
        // On through the one that says 0: nothing more.
        let v = visibility(&w, None, &species, from, [30.0, 1.5, 0.0]);
        assert!(near(v, (-4.0f64).pexp()), "{v}");
        // From inside the sparse one: its first metre free, 1 m of leaves to the far edge.
        let v = visibility(&w, None, &species, [0.0, 1.5, 0.0], [30.0, 1.5, 0.0]);
        assert!(near(v, (-1.0f64).pexp()), "{v}");
        // The same through the index, to the bit.
        let index = SpatialIndex::build_with_plants(&w, std::sync::Arc::new(species.clone()));
        assert_eq!(
            visibility(&w, Some(&index), &species, from, [30.0, 1.5, 0.0]),
            visibility(&w, None, &species, from, [30.0, 1.5, 0.0])
        );
        assert!(index.ray_candidates(from, [1.0, 0.0, 0.0], 40.0).is_some());
        // A density the document refuses (not a number, negative) is not used: the species' is.
        for unusable in [f64::NAN, -1.0] {
            w.entity_mut(sparse)
                .unwrap()
                .set_component(Component::Plant(bush_of("bush", unusable)));
            let v = visibility(&w, None, &species, from, [10.0, 1.5, 0.0]);
            assert!(near(v, (-16.0f64).pexp()), "{unusable}: {v}");
        }
        let _ = clear;
    }

    #[test]
    fn a_crown_out_of_leaf_takes_away_little_and_one_that_keeps_its_leaves_hides_as_before() {
        let mut w = world();
        let bare = add(
            &mut w,
            "Bush",
            [0.0; 3],
            Component::Plant(bush("bush", 1.0)),
        );
        add(
            &mut w,
            "Yew",
            [20.0, 0.0, 0.0],
            Component::Plant(bush("yew", 1.0)),
        );
        let mut species = table_of(&[("bush", [4.0, 3.0], 0.0, 4.0)], true);
        // The yew keeps its leaves.
        species.insert(
            "yew".to_string(),
            PlantSpecies {
                size_m: [4.0, 3.0],
                crown_base_m: 0.0,
                trunk_radius_m: None,
                density_per_m: 1.5,
                deciduous: false,
                hedge: false,
            },
        );
        let (through, past) = ([-10.0, 1.5, 0.0], [10.0, 1.5, 0.0]);
        let evergreen = ([10.0, 1.5, 0.0], [30.0, 1.5, 0.0]);
        // The world says nothing: in full leaf, the numbers as they always were.
        assert_eq!(w.environment.leaf_fraction, None);
        assert!(near(
            visibility(&w, None, &species, through, past),
            (-16.0f64).pexp()
        ));
        assert!(near(
            visibility(&w, None, &species, evergreen.0, evergreen.1),
            (-6.0f64).pexp()
        ));
        // Out of leaf: a tenth of the density, 1.6 depths; the evergreen keeps its leaves.
        w.environment.leaf_fraction = Some(0.0);
        assert!(near(
            visibility(&w, None, &species, through, past),
            (-1.6f64).pexp()
        ));
        assert!(near(
            visibility(&w, None, &species, evergreen.0, evergreen.1),
            (-6.0f64).pexp()
        ));
        // Half: a tenth and half of the rest, 8.8 depths.
        w.environment.leaf_fraction = Some(0.5);
        assert!(near(
            visibility(&w, None, &species, through, past),
            (-8.8f64).pexp()
        ));
        // Full: 1 is the species' number itself, to the bit (the same product).
        w.environment.leaf_fraction = Some(1.0);
        let full = visibility(&w, None, &species, through, past);
        w.environment.leaf_fraction = None;
        assert_eq!(full, visibility(&w, None, &species, through, past));
        // What the document refuses counts as its nearest end (below 0: bare) or as full
        // (not a number; above 1).
        w.environment.leaf_fraction = Some(-0.5);
        assert!(near(
            visibility(&w, None, &species, through, past),
            (-1.6f64).pexp()
        ));
        for full_again in [2.0, f64::NAN] {
            w.environment.leaf_fraction = Some(full_again);
            assert!(near(
                visibility(&w, None, &species, through, past),
                (-16.0f64).pexp()
            ));
        }
        // The season thins a plant's own density the same way: 1 per metre of its own, out of
        // leaf, is 0.1: 0.4 depths over 4 m.
        w.environment.leaf_fraction = Some(0.0);
        w.entity_mut(bare)
            .unwrap()
            .set_component(Component::Plant(bush_of("bush", 1.0)));
        assert!(near(
            visibility(&w, None, &species, through, past),
            (-0.4f64).pexp()
        ));
    }

    #[test]
    fn the_leaves_along_a_ray_say_where_how_long_and_what_is_met() {
        let mut w = world();
        let first = add(
            &mut w,
            "First",
            [0.0; 3],
            Component::Plant(bush("bush", 1.0)),
        );
        let second = add(
            &mut w,
            "Second",
            [10.0, 0.0, 0.0],
            Component::Plant(bush("thin", 1.0)),
        );
        let species = table(&[
            ("bush", [4.0, 3.0], 0.0, 4.0),
            ("thin", [2.0, 3.0], 0.0, 1.0),
        ]);
        let (from, dir) = ([-10.0, 1.5, 0.0], [1.0, 0.0, 0.0]);
        // Up to x = 30: both crowns, in id order.
        let leaves = leaves_along(&w, None, &species, from, dir, 40.0);
        assert_eq!(
            leaves,
            [
                Leaf {
                    entity: first,
                    enter_m: 8.0,
                    length_m: 4.0,
                    density_per_m: 4.0,
                    depth: 16.0,
                },
                Leaf {
                    entity: second,
                    enter_m: 19.0,
                    length_m: 2.0,
                    density_per_m: 1.0,
                    depth: 2.0,
                },
            ]
        );
        // The depths add up to what the visibility sums: exp(-18) both ways.
        assert!(near(
            visibility(&w, None, &species, from, [30.0, 1.5, 0.0]),
            (-18.0f64).pexp()
        ));
        // Up to x = 0: 2 m of the first crown; up to its near edge: nothing.
        let leaves = leaves_along(&w, None, &species, from, dir, 10.0);
        assert_eq!(
            leaves,
            [Leaf {
                entity: first,
                enter_m: 8.0,
                length_m: 2.0,
                density_per_m: 4.0,
                depth: 8.0,
            }]
        );
        assert!(leaves_along(&w, None, &species, from, dir, 8.0).is_empty());
        // Starting inside the first crown: entered at 0, its first metre free, 1 m counted to
        // the far edge; then the second.
        let leaves = leaves_along(&w, None, &species, [0.0, 1.5, 0.0], dir, 30.0);
        assert_eq!(
            leaves
                .iter()
                .map(|l| (l.entity, l.enter_m, l.length_m))
                .collect::<Vec<_>>(),
            [(first, 0.0, 1.0), (second, 9.0, 2.0)]
        );
        // Above the crowns, behind them, with no reach: nothing.
        assert!(leaves_along(&w, None, &species, [-10.0, 5.0, 0.0], dir, 40.0).is_empty());
        assert!(leaves_along(&w, None, &species, from, [-1.0, 0.0, 0.0], 40.0).is_empty());
        assert!(leaves_along(&w, None, &species, from, dir, 0.0).is_empty());
        assert!(leaves_along(&w, None, &species, from, [f64::NAN, 0.0, 0.0], 40.0).is_empty());
        // The same through the index.
        let index = SpatialIndex::build_with_plants(&w, std::sync::Arc::new(species.clone()));
        assert_eq!(
            leaves_along(&w, Some(&index), &species, from, dir, 40.0),
            leaves_along(&w, None, &species, from, dir, 40.0)
        );
    }

    #[test]
    fn hostile_plants_never_panic_and_leave_a_finite_visibility() {
        let mut w = world();
        // At the limits the document allows (position, scale, growth), with sizes and
        // densities beyond any sense in the table.
        let big = add(
            &mut w,
            "Big",
            [1e6, -1e6, 1e6],
            Component::Plant(bush("big", 1.0)),
        );
        let tiny = add(
            &mut w,
            "Tiny",
            [0.0; 3],
            Component::Plant(bush("tiny", 1e-300)),
        );
        let _ = (big, tiny);
        let species = table(&[
            ("big", [1e300, 1e300], 0.0, 1e300),
            ("tiny", [1e-300, 1e-300], 0.0, 1e300),
        ]);
        for index in [
            None,
            Some(SpatialIndex::build_with_plants(
                &w,
                std::sync::Arc::new(species.clone()),
            )),
        ] {
            for (from, to) in [
                ([0.0, 1.0, 0.0], [5.0, 1.0, 0.0]),
                ([-1e300, 0.0, 0.0], [1e300, 0.0, 0.0]),
                ([0.0; 3], [0.0; 3]),
                ([f64::MAX, 0.0, 0.0], [f64::MIN, 0.0, 0.0]),
            ] {
                let v = visibility(&w, index.as_ref(), &species, from, to);
                assert!((0.0..=1.0).contains(&v), "{from:?} -> {to:?}: {v}");
            }
        }
    }
}
