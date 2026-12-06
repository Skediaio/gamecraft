//! Vegetation as cover: what the leaves along a line of sight take away from it
//! (`docs/design/ballistics.md`, *Perception*).
//!
//! A plant of the document is a **crown** to a line of sight: an ellipsoid standing on the
//! entity's position, as wide as its species' mature width and as tall as its mature height
//! above where its leaves begin (the ground for a bush, a tuft of grass or ground cover; the
//! top of the trunk for a tree, a conifer or a palm), centred on that position and sized by
//! the plant's growth and the entity's scale, as the renderer sizes it. The trunk is no cover:
//! too narrow to hide a character; it is a ray's to hit (`query.raycast` with `plants: true`).
//!
//! Every crown a line crosses takes visibility away by Beer-Lambert's law, as the mist and the
//! rain do: the share left is `exp(-density * length inside)`, over the crowns of the line
//! together, each with its kind's density ([`PlantSpecies::density_per_m`]: the table of the
//! design doc). **The seer's own crown hides little of what it sees outward**: a line that
//! starts inside a crown does not count its first [`OWN_CROWN_FREE_M`] metres inside that
//! crown. So a character half a metre inside a bush sees out as if it stood in the open, and
//! is seen from outside only within the small share of the seer's range the leaves leave.
//! Nothing of this counts for a line that starts outside every crown: a hedge in between hides
//! both ways.
//!
//! The engine hands the species over ([`crate::Sim::set_plant_species`]); a simulation without
//! them sees through every plant. Pure `f64` maths in a fixed order (the plants in id order),
//! and nothing of it is in the state hash: what is seen is worked out from the world each time.

use std::collections::BTreeMap;

use gamecraft_math::Portable;
use gamecraft_world::{Entity, World};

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
    /// palm.
    pub crown_base_m: f64,
    /// How thick the leaves are: the extinction of a line of sight per metre inside the crown
    /// (the share left after `d` metres is `exp(-density * d)`). 0 hides nothing.
    pub density_per_m: f64,
}

/// The crown of a plant entity of a species the table knows: the centre and the semi-axes
/// (`x`, `y`, `z`) of its ellipsoid, world metres. `None` for an entity without a plant or of
/// a species the table does not list, and for a crown that is not a positive finite size.
pub fn crown(e: &Entity, species: &PlantSpecies) -> Option<([f64; 3], [f64; 3])> {
    let plant = e.plant()?;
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

/// The length of the line from `from` along the unit `dir`, as far as `reach` metres, that lies
/// inside the ellipsoid of `centre` and `axes`, without the first [`OWN_CROWN_FREE_M`] metres
/// when the line starts inside it. 0 when it misses.
fn chord(centre: [f64; 3], axes: [f64; 3], from: [f64; 3], dir: [f64; 3], reach: f64) -> f64 {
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
    let free = if c <= 0.0 { OWN_CROWN_FREE_M } else { 0.0 };
    let disc = h * h - a * c;
    if !(a.is_finite() && a > 0.0 && disc.is_finite() && disc >= 0.0) {
        return 0.0;
    }
    let root = disc.sqrt();
    let enter = (-h - root) / a;
    let leave = (-h + root) / a;
    let length = (leave.min(reach) - enter.max(free)).max(0.0);
    if length.is_finite() { length } else { 0.0 }
}

/// The depth of leaves a line meets in one entity: its crown's density over the length of the
/// line inside it; 0 for anything without a crown.
fn depth_in(
    e: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> f64 {
    let Some(known) = e.plant().and_then(|plant| species.get(&plant.species)) else {
        return 0.0;
    };
    let Some((centre, axes)) = crown(e, known) else {
        return 0.0;
    };
    let depth = chord(centre, axes, from, dir, reach) * known.density_per_m;
    if depth.is_finite() { depth } else { 0.0 }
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
    if species.is_empty() || from.iter().any(|v| !v.is_finite()) {
        return 1.0;
    }
    let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    if delta.iter().any(|v| !v.is_finite()) {
        return 1.0;
    }
    let Some(dir) = ray::normalize(delta) else {
        return 1.0;
    };
    // The length along the unit direction, exact for the axis-aligned cases.
    let reach = dir[0] * delta[0] + dir[1] * delta[1] + dir[2] * delta[2];
    if !(reach.is_finite() && reach > 0.0) {
        return 1.0;
    }
    let total: f64 = match index.and_then(|i| i.ray_candidates(from, dir, reach)) {
        Some(ids) => ids
            .iter()
            .filter_map(|&id| world.entity(id))
            .map(|e| depth_in(e, species, from, dir, reach))
            .sum(),
        None => world
            .entities()
            .map(|e| depth_in(e, species, from, dir, reach))
            .sum(),
    };
    if total == 0.0 {
        return 1.0;
    }
    let left = (-total).pexp();
    if left.is_finite() {
        left.clamp(0.0, 1.0)
    } else {
        0.0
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
        entries
            .iter()
            .map(|(id, size, base, density)| {
                (
                    id.to_string(),
                    PlantSpecies {
                        size_m: *size,
                        crown_base_m: *base,
                        density_per_m: *density,
                    },
                )
            })
            .collect()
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
