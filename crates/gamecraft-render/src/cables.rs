//! Cables as curves for the renderer, GPU-free: every `cable` of a world as the instance
//! matrices of its tube, grouped by colour ([`plan`]), so a thousand wires are one draw per
//! colour. The ends come from the world ([`gamecraft_world::Cable::placed`]): where they are
//! follows from the entities, so a cable follows an end's entity that moves. Between rebuilds
//! only the cables are looked at again ([`now`]): a world without cables costs a sync nothing.
//!
//! **The curve is a parabola** (`docs/decisions.md`): the line between the ends, less
//! `sag_m * 4t(1 - t)` along y, with `t` from 0 at `from` to 1 at `to`. Its middle hangs
//! `sag_m` below the middle of the chord. It is drawn as [`SEGMENTS`] straight pieces of tube,
//! each one instance of [`mesh::unit_tube`]: the polyline's largest gap from the curve is
//! `sag_m / SEGMENTS²` (3.5 mm for 2 m of sag). A cable that cannot be placed keeps its
//! instances, collapsed to nothing ([`collapsed`]), so the groups never change between
//! rebuilds and only their instances do.
//!
//! No VisionCraft type is here: the renderer hands the groups to its items (`renderer.rs`).

use crate::mesh;
use gamecraft_math::{DQuat, DVec3};
use gamecraft_world::{Cable, EntityId, PlacedCable, World};
use glam::{DMat4, Mat4};
use std::collections::BTreeMap;

/// The pieces a cable is drawn as, however long or deep it hangs.
pub const SEGMENTS: usize = 24;

/// The triangles one piece of tube draws: [`mesh::TUBE_SIDES`] around its side, and as many
/// again for its two caps.
pub const TUBE_TRIANGLES: usize = mesh::TUBE_SIDES * 4;

/// The side and length, in metres, of the tube a collapsed piece leaves: nothing to see, and
/// every number stays finite.
const COLLAPSED_M: f64 = 1e-4;

/// Most cables a sentence about cables that are not drawn names before it counts the rest.
const MAX_NAMED: usize = 8;

/// How far each piece of tube reaches into its neighbours, in radii: a bend between two
/// pieces opens a wedge on its outside, about the radius times half the angle of the bend
/// wide, and a reach of this many radii closes it. A tenth closes a bend of 11 degrees, and a
/// cable's curve turns by less than half a circle over its 23 bends whatever it hangs: under 8
/// degrees each.
const JOINT_OVERLAP: f64 = 0.1;

/// Every cable of a world, ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CablePlan {
    /// One group per colour, in the order of the colours' bits.
    pub groups: Vec<CableGroup>,
    /// Cables that are not drawn, as sentences.
    pub problems: Vec<String>,
}

/// The cables of one colour.
#[derive(Clone, Debug, PartialEq)]
pub struct CableGroup {
    /// Linear RGB.
    pub color: [f32; 3],
    /// Its cables, in id order of their entities.
    pub cables: Vec<CableDrawn>,
    /// The instances of every cable's pieces, [`SEGMENTS`] per cable in the order of `cables`.
    pub instances: Vec<Mat4>,
}

/// One cable of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CableDrawn {
    /// The entity with the `cable` component.
    pub entity: EntityId,
    /// Its ends and sag when the plan was made; `None` when it was not drawn then.
    pub placed: Option<PlacedCable>,
}

/// Why a cable is not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Missing {
    /// The entity an end belongs to is not in the world: its id, and whether the cable ends
    /// there (`true`) or starts there (`false`).
    Entity(EntityId, bool),
    /// An end is not a finite point within 1000000 m of the origin.
    Nowhere,
    /// The cable's own entity is not in the world (it cannot happen between two rebuilds: the
    /// sync's key holds every cable).
    Gone,
}

/// What the cables of a group come to in a world now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CableNow {
    /// The instances of every cable's pieces, [`SEGMENTS`] per cable, in the order of the
    /// cables.
    pub instances: Vec<Mat4>,
    /// The cables that are not drawn, with why, in the order of the cables.
    pub undrawn: Vec<(EntityId, Missing)>,
}

/// Every `cable` of `world`: one group per colour with the instances of its cables' tubes, and
/// a sentence per reason that some are not drawn. Deterministic: the same world gives the same
/// plan, to the bit.
pub fn plan(world: &World) -> CablePlan {
    let mut groups: BTreeMap<[u32; 3], CableGroup> = BTreeMap::new();
    for e in world.entities() {
        let Some(cable) = e.cable() else {
            continue;
        };
        groups
            .entry(cable.color.map(f32::to_bits))
            .or_insert_with(|| CableGroup {
                color: cable.color,
                cables: Vec::new(),
                instances: Vec::new(),
            })
            .cables
            .push(CableDrawn {
                entity: e.id,
                placed: cable.placed(e, world),
            });
    }
    let mut out = CablePlan::default();
    let mut undrawn = Vec::new();
    for group in groups.into_values() {
        let now = now(&group.cables, world);
        undrawn.extend(now.undrawn);
        out.groups.push(CableGroup {
            instances: now.instances,
            ..group
        });
    }
    out.problems = sentences(&undrawn, world);
    out
}

/// What the cables `cables` come to in `world` now: the instances of their tubes and the ones
/// that are not drawn. Looks up those cables and the entities their ends belong to, and
/// nothing else: cheap enough for every sync. A cable whose entity is gone keeps its
/// instances, collapsed.
pub fn now(cables: &[CableDrawn], world: &World) -> CableNow {
    let mut out = CableNow {
        instances: Vec::with_capacity(SEGMENTS.saturating_mul(cables.len())),
        undrawn: Vec::new(),
    };
    for cable in cables {
        let found = world
            .entity(cable.entity)
            .and_then(|e| e.cable().map(|c| (e, c)));
        let (placed, missing) = match found {
            Some((e, c)) => {
                let placed = c.placed(e, world);
                let missing = placed.is_none().then(|| missing_of(c, e.id, world));
                (placed, missing)
            }
            None => (None, Some(Missing::Gone)),
        };
        let at = found.map_or([0.0; 3], |(e, _)| e.position);
        out.instances
            .extend(placed.map_or_else(|| collapsed(at), |p| instances(&p)));
        if let Some(missing) = missing {
            out.undrawn.push((cable.entity, missing));
        }
    }
    out
}

/// Why the cable `cable` of entity `own` cannot be placed in `world` ([`Missing`]).
fn missing_of(cable: &Cable, own: EntityId, world: &World) -> Missing {
    [
        (cable.start_entity(own), false),
        (cable.end_entity(own), true),
    ]
    .into_iter()
    .find(|(id, _)| world.entity(*id).is_none())
    .map_or(Missing::Nowhere, |(id, ends_there)| {
        Missing::Entity(id, ends_there)
    })
}

/// One sentence per reason among `undrawn` (in the order of [`Missing`]): which cables (by id
/// and name, eight at most), what is wrong, and what to do.
pub fn sentences(undrawn: &[(EntityId, Missing)], world: &World) -> Vec<String> {
    let mut by_reason: BTreeMap<Missing, Vec<String>> = BTreeMap::new();
    for &(id, missing) in undrawn {
        let name = world
            .entity(id)
            .map_or_else(|| id.to_string(), |e| format!("{id} (\"{}\")", e.name));
        by_reason.entry(missing).or_default().push(name);
    }
    by_reason
        .into_iter()
        .map(|(missing, names)| not_drawn(&names, &missing))
        .collect()
}

/// The sentence about the cables `names` (each as `3 ("Line")`), which are not drawn because
/// of `missing`: what is wrong, and what to do.
fn not_drawn(names: &[String], missing: &Missing) -> String {
    let many = names.len() > 1;
    let (subject, is, they, them, their) = if many {
        ("Cables", "are", "they", "them", "their")
    } else {
        ("Cable", "is", "it", "it", "its")
    };
    let named: Vec<&str> = names.iter().take(MAX_NAMED).map(String::as_str).collect();
    let more = match names.len().saturating_sub(MAX_NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let (why, fix) = match missing {
        Missing::Entity(id, ends_there) => (
            format!(
                "entity {id}, where {they} {}, is not in the world",
                match (many, *ends_there) {
                    (false, false) => "starts",
                    (false, true) => "ends",
                    (true, false) => "start",
                    (true, true) => "end",
                }
            ),
            format!(
                "aim {them} at an entity that exists with entity.set_component {{type: \"cable\"}}, \
                 or remove {them} with entity.remove_component {{type: \"cable\"}}"
            ),
        ),
        Missing::Nowhere => (
            "an end is not a finite point within 1000000 m of the origin".to_string(),
            format!("move {them}, or the entity {their} end belongs to, with entity.set"),
        ),
        Missing::Gone => (
            "its own entity is not in the world".to_string(),
            "the scene is built again at the next sync".to_string(),
        ),
    };
    format!(
        "{subject} {}{more} {is} not drawn: {why}; {fix}.",
        named.join(", ")
    )
}

/// A point of the curve at `t`, 0 at `from` and 1 at `to`: the line between the ends, less
/// `sag_m * 4t(1 - t)` along y.
pub fn point_at(c: &PlacedCable, t: f64) -> [f64; 3] {
    let hang = c.sag_m * 4.0 * t * (1.0 - t);
    [
        c.from[0] + (c.to[0] - c.from[0]) * t,
        c.from[1] + (c.to[1] - c.from[1]) * t - hang,
        c.from[2] + (c.to[2] - c.from[2]) * t,
    ]
}

/// The tube of a placed cable: [`SEGMENTS`] matrices, one per piece of the polyline from
/// `from` to `to`, each of the unit tube turned from +Y along the piece, `2 * radius_m` across
/// and as long as the piece plus [`JOINT_OVERLAP`] radii at each end, so that a bend shows no
/// notch between two pieces. A piece that is not a finite line above zero length, or a radius
/// that is not finite and above zero, leaves a collapsed piece.
pub fn instances(c: &PlacedCable) -> Vec<Mat4> {
    let mut out = Vec::with_capacity(SEGMENTS);
    let mut start = point_at(c, 0.0);
    for i in 1..=SEGMENTS {
        let end = point_at(c, i as f64 / SEGMENTS as f64);
        out.push(piece(start, end, c.radius_m));
        start = end;
    }
    out
}

/// [`SEGMENTS`] collapsed pieces at `at`: nothing to see, so a cable that is not drawn keeps
/// its place in its group's instances.
pub fn collapsed(at: [f64; 3]) -> Vec<Mat4> {
    vec![collapsed_piece(at); SEGMENTS]
}

/// One piece of nothing at `at` (the origin when `at` is not a finite point): a tube
/// [`COLLAPSED_M`] across and long, so that every number stays finite.
fn collapsed_piece(at: [f64; 3]) -> Mat4 {
    let at = if at.iter().all(|v| v.is_finite()) {
        at
    } else {
        [0.0; 3]
    };
    DMat4::from_scale_rotation_translation(
        DVec3::splat(COLLAPSED_M),
        DQuat::IDENTITY,
        DVec3::from_array(at),
    )
    .as_mat4()
}

/// One piece of tube from `from` to `to`, `radius_m` thick, reaching [`JOINT_OVERLAP`]
/// radii past both ends (never more than half of the piece at each).
fn piece(from: [f64; 3], to: [f64; 3], radius_m: f64) -> Mat4 {
    let base = DVec3::from_array(from);
    let along = DVec3::from_array(to) - base;
    let length = along.length();
    if !base.is_finite()
        || !along.is_finite()
        || !length.is_finite()
        || length <= 0.0
        || !radius_m.is_finite()
        || radius_m <= 0.0
    {
        return collapsed_piece(from);
    }
    // The shortest turn from +Y along the piece: straight down is half a turn, as glam picks it.
    let dir = along / length;
    let turn = DQuat::from_rotation_arc(DVec3::Y, dir);
    let overlap = (radius_m * JOINT_OVERLAP).min(length * 0.5);
    let across = 2.0 * radius_m;
    DMat4::from_scale_rotation_translation(
        DVec3::new(across, length + 2.0 * overlap, across),
        turn,
        base - dir * overlap,
    )
    .as_mat4()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Cable, Component, EntityDraft, Scale};

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-6)
    }

    /// Where a piece of tube starts and ends (its reach into its neighbours included), and
    /// how far the tube is across: from its matrix, as the renderer uses it.
    fn ends_of(m: &Mat4) -> ([f64; 3], [f64; 3], f64) {
        let start = m.transform_point3(glam::Vec3::ZERO);
        let end = m.transform_point3(glam::Vec3::Y);
        let across = f64::from(m.x_axis.length());
        let p = |v: glam::Vec3| [f64::from(v.x), f64::from(v.y), f64::from(v.z)];
        (p(start), p(end), across)
    }

    /// The piece of the curve a piece of tube stands on (where it starts and where it ends
    /// without its reach into its neighbours), and how far the tube is across.
    fn inner_of(m: &Mat4) -> ([f64; 3], [f64; 3], f64) {
        let (start, end, across) = ends_of(m);
        let dir = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
        let full = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        // As `piece` reaches: a share of a radius, never more than half of what is left.
        let reach = (across * 0.5 * JOINT_OVERLAP).min(full * 0.25) / full;
        let at = |t: f64| {
            [
                start[0] + dir[0] * t,
                start[1] + dir[1] * t,
                start[2] + dir[2] * t,
            ]
        };
        (at(reach), at(1.0 - reach), across)
    }

    fn finite(m: &Mat4) -> bool {
        m.to_cols_array().iter().all(|v| v.is_finite())
    }

    fn span(from: [f64; 3], to: [f64; 3], sag_m: f64, radius_m: f64) -> PlacedCable {
        PlacedCable {
            from,
            to,
            sag_m,
            radius_m,
        }
    }

    #[test]
    fn the_curve_hangs_sag_below_the_middle_of_the_chord() {
        let c = span([0.0, 6.0, 0.0], [8.0, 6.0, 0.0], 1.5, 0.15);
        assert_eq!(point_at(&c, 0.0), [0.0, 6.0, 0.0]);
        assert_eq!(point_at(&c, 1.0), [8.0, 6.0, 0.0]);
        // The middle: 1.5 m below the chord's middle.
        let mid = point_at(&c, 0.5);
        assert!(close(mid, [4.0, 4.5, 0.0]), "{mid:?}");
        // A quarter of the way: three quarters of the way along the chord, hanging three
        // quarters of the sag.
        let q = point_at(&c, 0.25);
        assert!(close(q, [2.0, 4.875, 0.0]), "{q:?}");
        // Taut: the line itself.
        let taut = span([0.0, 6.0, 0.0], [8.0, 6.0, 0.0], 0.0, 0.02);
        assert!(close(point_at(&taut, 0.3), [2.4, 6.0, 0.0]));
        // A chord that is not level: the sag is vertical, from the point the share of the
        // way along the chord.
        let sloped = span([0.0, 3.0, 0.0], [0.0, 9.0, 8.0], 2.0, 0.02);
        assert!(close(point_at(&sloped, 0.5), [0.0, 4.0, 4.0]));
        // The curve never rises above the chord and never falls further than the sag.
        for i in 0..=100 {
            let p = point_at(&c, i as f64 / 100.0);
            assert!((4.5..=6.0).contains(&p[1]), "{p:?}");
        }
    }

    #[test]
    fn the_tube_is_segments_that_run_end_to_end_at_the_cable_s_thickness() {
        let c = span([0.0, 6.0, 0.0], [8.0, 6.0, 0.0], 1.5, 0.15);
        let pieces = instances(&c);
        assert_eq!(pieces.len(), SEGMENTS);
        assert_eq!(TUBE_TRIANGLES * SEGMENTS, 768);
        let mut at = c.from;
        let mut total = 0.0;
        for (i, m) in pieces.iter().enumerate() {
            assert!(finite(m), "piece {i}");
            let (start, end, across) = inner_of(m);
            assert!(
                close(start, at),
                "piece {i} starts at {start:?}; the one before ended at {at:?}"
            );
            assert!((across - 0.3).abs() < 1e-5, "piece {i} is {across} across");
            total += ((end[0] - start[0]).powi(2)
                + (end[1] - start[1]).powi(2)
                + (end[2] - start[2]).powi(2))
            .sqrt();
            at = end;
        }
        assert!(close(at, c.to), "the last piece ends at {at:?}");
        // The polyline is a little longer than the 8 m chord, and shorter than chord + sag.
        assert!((8.1..8.7).contains(&total), "{total}");
        // The lowest point of the polyline is the sag point (t = 1/2 is a sample).
        let lowest = pieces
            .iter()
            .map(|m| inner_of(m).0[1])
            .fold(f64::INFINITY, f64::min);
        assert!((lowest - 4.5).abs() < 1e-5, "{lowest}");
        // The same cable gives the same instances, to the bit.
        assert_eq!(instances(&c), pieces);
        // Each piece reaches JOINT_OVERLAP radii past both ends of its piece of the curve,
        // so that a bend shows no notch: the first piece starts before the cable does.
        let dist = |a: [f64; 3], b: [f64; 3]| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        let (outer_start, outer_end, _) = ends_of(&pieces[0]);
        let (inner_start, inner_end, _) = inner_of(&pieces[0]);
        let reach = 0.15 * JOINT_OVERLAP;
        assert!((dist(outer_start, inner_start) - reach).abs() < 1e-5);
        assert!((dist(outer_end, inner_end) - reach).abs() < 1e-5);
        assert!(outer_start[0] < -0.01 && inner_start[0].abs() < 1e-5);
        // A piece shorter than two reaches keeps half of itself at least.
        let stub = span([0.0, 6.0, 0.0], [0.001, 6.0, 0.0], 0.0, 0.15);
        // ...so a piece this short is no more than twice its own length.
        let (outer_start, outer_end, _) = ends_of(&instances(&stub)[0]);
        assert!((dist(outer_start, outer_end) - 0.002 / SEGMENTS as f64).abs() < 1e-7);

        // Straight down: half a turn from +Y, still a piece from its start to its end.
        let drop = span([0.0, 7.0, 0.0], [0.0, 4.0, 0.0], 0.0, 0.02);
        let pieces = instances(&drop);
        assert_eq!(pieces.len(), SEGMENTS);
        let (start, end, across) = inner_of(&pieces[SEGMENTS - 1]);
        let piece_m = 3.0 / SEGMENTS as f64;
        assert!(close(start, [0.0, 4.0 + piece_m, 0.0]));
        assert!(close(end, [0.0, 4.0, 0.0]));
        assert!((across - 0.04).abs() < 1e-5);

        // Ends that coincide, an end that is not finite, a radius that is nothing: collapsed
        // pieces, still SEGMENTS of them, every number finite.
        for odd in [
            span([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 0.0, 0.02),
            span([f64::NAN, 2.0, 3.0], [1.0, 2.0, 3.0], 5.0, 0.02),
            span([0.0, 6.0, 0.0], [f64::INFINITY, 6.0, 0.0], 1.5, 0.02),
            span([0.0, 6.0, 0.0], [8.0, 6.0, 0.0], 1.5, 0.0),
            span([0.0, 6.0, 0.0], [8.0, 6.0, 0.0], f64::NAN, 0.02),
        ] {
            let pieces = instances(&odd);
            assert_eq!(pieces.len(), SEGMENTS);
            assert!(pieces.iter().all(finite), "{odd:?}");
            assert!(pieces.iter().all(|m| m.x_axis.length() < 1e-3), "{odd:?}");
        }
    }

    #[test]
    fn ends_that_meet_with_a_sag_loop_down_and_up() {
        // Two poles at one place: the cable is a vertical line down by its sag and back up.
        let looped = span([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 5.0, 0.02);
        let pieces = instances(&looped);
        assert_eq!(pieces.len(), SEGMENTS);
        assert!(pieces.iter().all(finite));
        let (start, end, _) = inner_of(&pieces[0]);
        assert!(close(start, [1.0, 2.0, 3.0]));
        // The first piece goes down by sag * 4t(1 - t) at t = 1/24.
        assert!(close(end, [1.0, 2.0 - 5.0 * 92.0 / 576.0, 3.0]), "{end:?}");
    }

    #[test]
    fn a_collapsed_cable_is_nothing_where_its_entity_stands() {
        let pieces = collapsed([5.0, 1.0, -2.0]);
        assert_eq!(pieces.len(), SEGMENTS);
        for m in &pieces {
            let (start, end, across) = ends_of(m);
            assert!(close(start, [5.0, 1.0, -2.0]));
            assert!((end[1] - start[1]).abs() < 1e-3 && across < 1e-3);
        }
        let nowhere = collapsed([f64::INFINITY, 0.0, 0.0]);
        assert!(nowhere.iter().all(finite));
        assert!(close(ends_of(nowhere.first().unwrap()).0, [0.0, 0.0, 0.0]));
    }

    fn line(world: &mut World, name: &str, cable: Cable) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [15.0, 0.0, 0.0],
                components: vec![Component::Cable(cable)],
                ..EntityDraft::default()
            })
            .unwrap()
    }

    fn pole(world: &mut World, name: &str, at: [f64; 3]) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// A red line hanging 1.5 m from 8 m above `a` to 8 m above `b`.
    fn wire(a: EntityId, b: EntityId) -> Cable {
        Cable {
            from_entity: Some(a),
            from: [0.0, 8.0, 0.0],
            to_entity: Some(b),
            to: [0.0, 8.0, 0.0],
            sag_m: 1.5,
            color: [1.0, 0.0, 0.0],
            ..Cable::between([0.0; 3], [1.0, 0.0, 0.0], 0.0)
        }
    }

    #[test]
    fn a_cable_follows_the_entity_its_end_hangs_on() {
        let mut world = World::new("w", 1);
        let a = pole(&mut world, "Pole a", [0.0, 0.0, 0.0]);
        let b = pole(&mut world, "Pole b", [30.0, 0.0, 0.0]);
        let first = line(&mut world, "Line", wire(a, b));
        world.validate().unwrap();
        let before = plan(&world);
        assert_eq!(before.problems, Vec::<String>::new());
        assert_eq!(before.groups.len(), 1);
        assert_eq!(before.groups[0].instances.len(), SEGMENTS);
        assert_eq!(
            before.groups[0].cables,
            vec![CableDrawn {
                entity: first,
                placed: world
                    .entity(first)
                    .unwrap()
                    .cable()
                    .unwrap()
                    .placed(world.entity(first).unwrap(), &world),
            }]
        );
        let (start, end, across) = inner_of(&before.groups[0].instances[0]);
        assert!(
            close(start, [0.0, 8.0, 0.0]) && end[0] > 0.0,
            "{start:?} {end:?}"
        );
        assert!((across - 0.04).abs() < 1e-6);
        let (_, end, _) = inner_of(&before.groups[0].instances[SEGMENTS - 1]);
        assert!(close(end, [30.0, 8.0, 0.0]), "{end:?}");

        // Pole b moves and rises: the instances follow, and nothing else does.
        world.place_entity(b, [40.0, 2.0, 6.0], 0.0).unwrap();
        let after = plan(&world);
        assert_eq!(after.problems, Vec::<String>::new());
        assert_eq!(after.groups[0].color, before.groups[0].color);
        assert_eq!(
            ids(&after.groups[0]),
            ids(&before.groups[0]),
            "the same cable in the group"
        );
        assert_ne!(after.groups[0].instances, before.groups[0].instances);
        let (start, _, _) = inner_of(&after.groups[0].instances[0]);
        assert!(close(start, [0.0, 8.0, 0.0]));
        let (_, end, _) = inner_of(&after.groups[0].instances[SEGMENTS - 1]);
        assert!(close(end, [40.0, 10.0, 6.0]), "{end:?}");
        let lowest = after.groups[0]
            .instances
            .iter()
            .map(|m| inner_of(m).0)
            .fold(f64::INFINITY, |y, p| y.min(p[1]));
        // The lowest point of a sagging sloped chord is not at its middle: y(t) = 8 + 2t -
        // 6t(1 - t) is least at t = 1/3, a sample: 7 1/3 m.
        assert!(
            (lowest - 22.0 / 3.0).abs() < 1e-5,
            "{lowest}: the sag follows too"
        );

        // Pole b is gone: the cable is not drawn, the sentence says which entity and what to
        // do, and the group keeps the cable, collapsed.
        world.remove_entity(b);
        let gone = plan(&world);
        assert_eq!(
            gone.problems,
            vec![
                "Cable 3 (\"Line\") is not drawn: entity 2, where it ends, is not in the world; \
                 aim it at an entity that exists with entity.set_component {type: \"cable\"}, \
                 or remove it with entity.remove_component {type: \"cable\"}."
            ]
        );
        assert_eq!(gone.groups.len(), 1);
        assert_eq!(ids(&gone.groups[0]), vec![first]);
        assert_eq!(gone.groups[0].instances.len(), SEGMENTS);
        assert!(gone.groups[0].instances.iter().all(finite));
        assert!(
            gone.groups[0]
                .instances
                .iter()
                .all(|m| m.x_axis.length() < 1e-3)
        );
        assert!(gone.groups[0].cables[0].placed.is_none());

        // A new pole under a new id, and the cable aimed at it: drawn once more.
        let b2 = pole(&mut world, "Pole b", [30.0, 0.0, 4.0]);
        assert_ne!(b2, b, "an id is never reused");
        world
            .entity_mut(first)
            .unwrap()
            .cable_mut()
            .unwrap()
            .to_entity = Some(b2);
        let back = plan(&world);
        assert_eq!(back.problems, Vec::<String>::new());
        assert_eq!(back.groups[0].instances, plan(&world).groups[0].instances);
        let (_, end, _) = inner_of(&back.groups[0].instances[SEGMENTS - 1]);
        assert!(close(end, [30.0, 8.0, 4.0]));
    }

    fn ids(group: &CableGroup) -> Vec<EntityId> {
        group.cables.iter().map(|c| c.entity).collect()
    }

    #[test]
    fn cables_are_grouped_by_colour_and_the_missing_ends_are_summed_up() {
        let mut world = World::new("w", 1);
        let a = pole(&mut world, "Pole a", [0.0, 0.0, 0.0]);
        line(&mut world, "Red 1", wire(a, EntityId(77)));
        line(&mut world, "Red 2", wire(a, EntityId(77)));
        let mut blue = wire(EntityId(78), a);
        blue.color = [0.0, 0.0, 1.0];
        line(&mut world, "Blue", blue);
        for i in 0..10 {
            let mut drop = wire(a, EntityId(78));
            drop.color = [0.0, 0.0, 1.0];
            line(&mut world, &format!("Drop {i}"), drop);
        }
        let own = line(
            &mut world,
            "Own",
            Cable::between([0.0, 4.0, 0.0], [4.0, 4.0, 0.0], 0.0),
        );
        world.validate().unwrap();
        let plan = plan(&world);
        // Three colours, in the order of their bits: blue, the default grey, red.
        let colors: Vec<[f32; 3]> = plan.groups.iter().map(|g| g.color).collect();
        assert_eq!(
            colors,
            vec![[0.0, 0.0, 1.0], [0.05, 0.05, 0.05], [1.0, 0.0, 0.0]]
        );
        for g in &plan.groups {
            assert_eq!(g.instances.len(), SEGMENTS * g.cables.len());
        }
        assert_eq!(
            plan.groups.iter().map(|g| g.cables.len()).sum::<usize>(),
            14
        );
        // One sentence per reason, the cables named in id order, eight at most.
        let fix = "aim {} at an entity that exists with entity.set_component {type: \"cable\"}, \
                  or remove {} with entity.remove_component {type: \"cable\"}.";
        assert_eq!(
            plan.problems,
            vec![
                format!(
                    "Cables 2 (\"Red 1\"), 3 (\"Red 2\") are not drawn: entity 77, where they \
                     end, is not in the world; {}",
                    fix.replace("{}", "them")
                ),
                "Cable 4 (\"Blue\") is not drawn: entity 78, where it starts, is not in the \
                 world; aim it at an entity that exists with entity.set_component {type: \
                 \"cable\"}, or remove it with entity.remove_component {type: \"cable\"}."
                    .to_string(),
                format!(
                    "Cables 5 (\"Drop 0\"), 6 (\"Drop 1\"), 7 (\"Drop 2\"), 8 (\"Drop 3\"), 9 \
                     (\"Drop 4\"), 10 (\"Drop 5\"), 11 (\"Drop 6\"), 12 (\"Drop 7\") and 2 more \
                     are not drawn: entity 78, where they end, is not in the world; {}",
                    fix.replace("{}", "them")
                ),
            ]
        );
        // Only the cable between its own entity's offsets is drawn; it is in the grey group.
        let drawn: Vec<EntityId> = plan
            .groups
            .iter()
            .flat_map(|g| g.cables.iter())
            .filter(|c| c.placed.is_some())
            .map(|c| c.entity)
            .collect();
        assert_eq!(drawn, vec![own]);
        assert_eq!(ids(&plan.groups[1]), vec![own]);
        assert!(
            plan.groups[0]
                .instances
                .iter()
                .all(|m| m.x_axis.length() < 1e-3)
        );
    }

    #[test]
    fn a_scaled_cable_entity_scales_its_sag_and_thickness() {
        let mut world = World::new("w", 1);
        let a = pole(&mut world, "Pole a", [0.0, 0.0, 0.0]);
        let b = pole(&mut world, "Pole b", [30.0, 0.0, 0.0]);
        let mut cable = wire(a, b);
        cable.radius_m = 0.1;
        let id = world
            .add_entity(EntityDraft {
                name: "Line".into(),
                scale: Scale::uniform(2.0),
                components: vec![Component::Cable(cable)],
                ..EntityDraft::default()
            })
            .unwrap();
        let e = world.entity(id).unwrap();
        let placed = e.cable().unwrap().placed(e, &world).unwrap();
        assert_eq!((placed.sag_m, placed.radius_m), (3.0, 0.2));
        let plan = plan(&world);
        assert_eq!(plan.problems, Vec::<String>::new());
        let (_, _, across) = inner_of(&plan.groups[0].instances[0]);
        assert!((across - 0.4).abs() < 1e-5, "{across}");
        let lowest = plan.groups[0]
            .instances
            .iter()
            .map(|m| inner_of(m).0)
            .fold(f64::INFINITY, |y, p| y.min(p[1]));
        assert!((lowest - 5.0).abs() < 1e-4, "{lowest}: 8 m up, 3 m of sag");
    }

    #[test]
    fn an_end_nowhere_is_not_drawn_and_said() {
        let mut world = World::new("w", 1);
        let far = pole(&mut world, "Far", [1_000_000.0, 0.0, 0.0]);
        let mut cable = wire(far, far);
        cable.to = [1.0, 8.0, 0.0];
        line(&mut world, "Nowhere", cable);
        // Valid data: both offsets are within the limit; the end itself lies beyond it.
        world.validate().unwrap();
        let plan = plan(&world);
        assert_eq!(
            plan.problems,
            vec![
                "Cable 2 (\"Nowhere\") is not drawn: an end is not a finite point within \
                 1000000 m of the origin; move it, or the entity its end belongs to, with \
                 entity.set."
            ]
        );
        assert!(
            plan.groups[0]
                .instances
                .iter()
                .all(|m| m.x_axis.length() < 1e-3)
        );
    }

    #[test]
    fn now_looks_at_the_cables_alone_and_follows_their_ends() {
        let mut world = World::new("w", 1);
        let a = pole(&mut world, "Pole a", [0.0, 0.0, 0.0]);
        let b = pole(&mut world, "Pole b", [30.0, 0.0, 0.0]);
        line(&mut world, "Line", wire(a, b));
        let before = plan(&world);
        // The same as the plan, cable for cable.
        let first = now(&before.groups[0].cables, &world);
        assert_eq!(first.instances, before.groups[0].instances);
        assert!(first.undrawn.is_empty());

        // Pole b moves: `now` on the old group follows, as a sync does without a plan.
        world.place_entity(b, [40.0, 2.0, 6.0], 0.0).unwrap();
        let moved = now(&before.groups[0].cables, &world);
        assert_eq!(moved.instances, plan(&world).groups[0].instances);
        assert_ne!(moved.instances, first.instances);
        assert!(moved.undrawn.is_empty());

        // A cable added since the build is not in the group: it waits for the next build.
        line(&mut world, "Late", wire(a, b));
        assert_eq!(now(&before.groups[0].cables, &world), moved);

        // Pole b gone: the group's cable is not drawn, and the sentence says why.
        world.remove_entity(b);
        let gone = now(&before.groups[0].cables, &world);
        assert_eq!(gone.undrawn, vec![(EntityId(3), Missing::Entity(b, true))]);
        assert_eq!(
            sentences(&gone.undrawn, &world),
            vec![
                "Cable 3 (\"Line\") is not drawn: entity 2, where it ends, is not in the world; \
                 aim it at an entity that exists with entity.set_component {type: \"cable\"}, \
                 or remove it with entity.remove_component {type: \"cable\"}."
            ]
        );
        assert_eq!(gone.instances.len(), SEGMENTS);
        assert!(gone.instances.iter().all(|m| m.x_axis.length() < 1e-3));

        // The cable's own entity gone (it cannot be, between two rebuilds): collapsed, said.
        world.remove_entity(EntityId(3));
        let own = now(&before.groups[0].cables, &world);
        assert_eq!(own.undrawn, vec![(EntityId(3), Missing::Gone)]);
        assert_eq!(
            sentences(&own.undrawn, &world),
            vec![
                "Cable 3 is not drawn: its own entity is not in the world; the scene is built \
                 again at the next sync."
            ]
        );
        assert_eq!(own.instances.len(), SEGMENTS);
        assert!(own.instances.iter().all(finite));
    }
}
