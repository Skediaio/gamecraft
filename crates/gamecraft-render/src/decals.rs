//! Decals on the CPU: where the quad of a `decal` component lies in the world, how far it is
//! lifted off its surface for the depth buffer, and what decals share a draw item.
//! GPU-free and tested without one; uploading is `renderer.rs`'s job.
//!
//! **The lift.** The lift is sized by what a standard `Depth32Float` buffer resolves: next to
//! 1 two of its values are `2^-24` apart, and a surface `d` metres away moves `near / d^2` of
//! it per metre, so two parallel faces are told apart from about `2^-24 x d^2 / near` metres,
//! and in practice from three times that when their vertices differ (measured on the GPU: 1 mm
//! between two faces fights at 14 m from above, 3 mm does not). VisionCraft's buffer is
//! reversed-Z since v0.2.4 (2026-12-01), which resolves `2^-24 x d` at any near plane: far
//! better everywhere, so the lift as sized here is more than the buffer needs, never less. It
//! stays until the lift is sized by the reversed quantum (`decisions.md`, 2026-11-30, the
//! changes *then*). VisionCraft has no depth bias or polygon offset per material or item, so a
//! decal is lifted along its normal by [`LIFT_QUANTA`] of those quanta at the distance the
//! camera is from it, for the smallest near plane the engine's cameras have ([`NEAR_FLOOR_M`]),
//! so that it is enough for every camera. Two more facts shape it:
//!
//! - the quad's corners reach the GPU as `f32` (`Mat4` instances), so a lift smaller than a
//!   few units of the last place of its coordinates would be rounded away: the lift is also at
//!   least [`LIFT_QUANTA`] `f32` units of the decal's largest coordinate;
//! - it is rounded up to a ladder of steps of `sqrt(2)`, anchored at [`LIFT_MAX_M`], so the
//!   instances change only when a decal crosses a step, not with every frame the camera
//!   moves.
//!
//! So a decal 2 m away lies about 25 micrometres off its surface, one 50 m away 12.5 mm, one
//! 200 m away 20 cm (about a pixel there, in a 60-degree picture of 1080 lines); beyond
//! [`DRAW_M`] it is not drawn, since the lift it would need could be seen. Sizing the lift by
//! the reversed buffer would let it shrink and the distance grow (`docs/roadmap.md`).

use gamecraft_math::deg_to_rad;
use gamecraft_world::{Decal, DecalBlend, Entity};
use glam::{DMat4, DQuat, DVec3, Mat4};

/// Depth quanta a decal is lifted at the distance it is seen from: one more than the three
/// that separate two faces in practice.
pub const LIFT_QUANTA: f64 = 4.0;
/// The near plane the lift is computed with, metres: the 5 cm of a camera inside the scene
/// (`camera.rs`), which the standard depth buffer made the smallest worth planning for. A view
/// through the eyes has had 1 cm since 2026-12-01, and the lift is still enough there: the
/// buffer is reversed-Z, which needs about `2^-24 x distance` whatever the near plane, where
/// this lift is `2^-24 x distance^2 / 0.05` (twenty times more at a metre, more beyond). Sized
/// by the reversed quantum: open, not done (`decisions.md`, 2026-12-01).
pub const NEAR_FLOOR_M: f64 = 0.05;
/// Smallest lift, metres: the ladder ends here, a micrometre.
pub const LIFT_MIN_M: f64 = 1e-6;
/// Largest lift, metres: beyond the distance where the depth buffer needs more than this a
/// decal is not drawn.
pub const LIFT_MAX_M: f64 = 0.2;
/// How far away a decal is drawn, metres: where the lift it needs reaches [`LIFT_MAX_M`] (the
/// depth buffer tells faces apart by about 5 cm there, and 20 cm is about a pixel in a
/// 60-degree picture of 1080 lines).
pub const DRAW_M: f64 = 200.0;
/// The step of the ladder of lifts, rounded up to: every lift is [`LIFT_MAX_M`] divided by
/// this zero or more times.
const LIFT_STEP: f64 = std::f64::consts::SQRT_2;
/// One unit of the last place of an `f32` next to 1 (and of a standard `Depth32Float` next to 1).
const F32_ULP: f64 = 1.0 / 16_777_216.0;
/// Below this squared length a vector counts as zero (it has no direction).
const ZERO_SQ: f64 = 1e-24;

/// A decal's quad in the world, before the lift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The centre of the quad.
    pub centre: DVec3,
    /// Unit vector out of the surface the decal lies on: the side it shows.
    pub normal: DVec3,
    /// Unit vector along the image's width, to the right seen from the side it shows.
    pub right: DVec3,
    /// Unit vector along the image's height, up seen from the side it shows.
    pub up: DVec3,
    /// The quad's width, metres.
    pub width_m: f64,
    /// The quad's height, metres.
    pub height_m: f64,
}

/// `v` as a unit vector; `None` when it is not finite or has no direction.
fn unit(v: DVec3) -> Option<DVec3> {
    let length = v.length();
    (length.is_finite() && length * length >= ZERO_SQ).then(|| v / length)
}

/// Where the quad of `decal` on `entity` lies, in world axes. The image's up is the entity's
/// up projected onto the quad (its north, -Z, when the decal faces straight up or down), its
/// right is up x normal (a viewer's right), both turned by `rotation_deg` about the normal;
/// the entity's scale stretches the quad along its own width and height, moves its centre with
/// `offset`, and tilts a normal that is not along an axis as it would the surface it belongs
/// to; the entity's yaw turns it all. `None` when a number is not finite or a vector has no
/// direction: the decal is not drawn.
pub fn place(entity: &Entity, decal: &Decal) -> Option<Placed> {
    let stretch = DVec3::new(entity.scale.x, entity.scale.y, entity.scale.z);
    let n = unit(DVec3::from_array(decal.normal))?;
    let mut up_hint = DVec3::Y - n * n.y;
    if up_hint.length_squared() < ZERO_SQ {
        up_hint = DVec3::NEG_Z;
    }
    let up_hint = unit(up_hint)?;
    let right_hint = unit(up_hint.cross(n))?;
    let turn = DQuat::from_axis_angle(n, deg_to_rad(decal.rotation_deg));
    let (right_hint, up_hint) = (turn * right_hint, turn * up_hint);
    // The entity's scale, in its own frame: along the quad's axes (no shear), and the
    // normal of the surface as a stretch tilts it (the inverse transpose).
    let width = decal.size_m[0] * (stretch * right_hint).length();
    let height = decal.size_m[1] * (stretch * up_hint).length();
    let normal = unit(stretch.recip() * n)?;
    let right = unit(stretch * right_hint)?;
    let up = unit(normal.cross(right))?;
    // The entity's turn (its yaw, and its pitch and roll when it is tilted): the same
    // quaternion an upright entity always had.
    let yaw = entity.orientation().quaternion();
    let centre =
        DVec3::from_array(entity.position) + yaw * (stretch * DVec3::from_array(decal.offset));
    let placed = Placed {
        centre,
        normal: yaw * normal,
        right: yaw * right,
        up: yaw * up,
        width_m: width,
        height_m: height,
    };
    let finite = placed
        .centre
        .to_array()
        .into_iter()
        .chain([
            placed.normal.x,
            placed.normal.y,
            placed.normal.z,
            placed.right.x,
            placed.right.y,
            placed.right.z,
            placed.up.x,
            placed.up.y,
            placed.up.z,
            placed.width_m,
            placed.height_m,
        ])
        .all(f64::is_finite);
    (finite && width > 0.0 && height > 0.0).then_some(placed)
}

/// How far a quad is lifted along its normal when the camera is `distance_m` from its centre
/// and that centre's largest coordinate is `largest_m`: [`LIFT_QUANTA`] depth quanta at that
/// distance for a near plane of [`NEAR_FLOOR_M`], or [`LIFT_QUANTA`] `f32` units of
/// `largest_m`, whichever is more, rounded up to the ladder. `None` when that is more than
/// [`LIFT_MAX_M`], or a number is not finite: the decal is not drawn.
pub fn lift_m(distance_m: f64, largest_m: f64) -> Option<f64> {
    if !(distance_m.is_finite() && largest_m.is_finite()) || distance_m < 0.0 || largest_m < 0.0 {
        return None;
    }
    let depth = LIFT_QUANTA * F32_ULP * distance_m * distance_m / NEAR_FLOOR_M;
    let position = LIFT_QUANTA * F32_ULP * largest_m;
    let need = depth.max(position).max(LIFT_MIN_M);
    if need > LIFT_MAX_M {
        return None;
    }
    let mut lift = LIFT_MAX_M;
    while lift / LIFT_STEP >= need {
        lift /= LIFT_STEP;
    }
    Some(lift)
}

/// The instance transform of `placed` lifted `lift_m` along its normal, for the unit quad of
/// [`crate::mesh::decal_quad`]: a metre wide and high, centred on the origin, facing +Z.
pub fn matrix(placed: &Placed, lift_m: f64) -> Mat4 {
    let at = placed.centre + placed.normal * lift_m;
    DMat4::from_cols(
        (placed.right * placed.width_m).extend(0.0),
        (placed.up * placed.height_m).extend(0.0),
        placed.normal.extend(0.0),
        at.extend(1.0),
    )
    .as_mat4()
}

/// What decals share an item: the image, how its transparency is drawn, the tint and the
/// opacity, which are the material; everything else is per instance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DecalKey {
    /// The image, by its path inside a pack's `assets/` folder.
    pub image: String,
    /// Alpha-blended or cut out.
    pub blend: DecalBlend,
    /// The tint, as its bits.
    pub tint: [u32; 3],
    /// The opacity, as its bits.
    pub opacity: u64,
}

impl DecalKey {
    /// The key of `decal`.
    pub fn of(decal: &Decal) -> DecalKey {
        DecalKey {
            image: decal.image.clone(),
            blend: decal.blend,
            tint: decal.tint.map(f32::to_bits),
            opacity: decal.opacity.to_bits(),
        }
    }
}

/// The cutout alpha of a `cutout` decal, as foliage is cut.
pub const CUTOUT_ALPHA: f32 = 0.5;
/// Roughness of a decal: a stain, paper or a poster is matte.
pub const DECAL_ROUGHNESS: f32 = 0.9;

/// The four corners of the placed quad `placed`, lifted, in world axes: bottom-left,
/// bottom-right, top-right, top-left as the mesh lists them.
pub fn corners(placed: &Placed, lift_m: f64) -> [DVec3; 4] {
    let at = placed.centre + placed.normal * lift_m;
    let (w, h) = (
        placed.right * placed.width_m * 0.5,
        placed.up * placed.height_m * 0.5,
    );
    [at - w - h, at + w - h, at + w + h, at - w + h]
}

/// The largest absolute coordinate of a point, for [`lift_m`]; not finite when the point is
/// not.
pub fn largest_coordinate(p: DVec3) -> f64 {
    p.x.abs().max(p.y.abs()).max(p.z.abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, DecalBlend, Entity, EntityDraft, EntityId, Scale, World};

    /// An entity no validation saw: a decal a world would refuse.
    fn raw(decal: Decal) -> Entity {
        Entity {
            id: EntityId(0),
            name: "D".into(),
            position: [0.0; 3],
            rotation_y_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            prefab: None,
            parent: None,
            layer: None,
            prefab_child: None,
            components: vec![Component::Decal(decal)],
        }
    }

    /// A world holding one entity with `decal`, and the decal placed on it.
    fn placed(
        position: [f64; 3],
        yaw: f64,
        scale: Scale,
        decal: Decal,
    ) -> (World, EntityId, Option<Placed>) {
        let mut world = World::new("w", 1);
        let id = world
            .add_entity(EntityDraft {
                name: "D".into(),
                position,
                rotation_y_deg: yaw,
                scale,
                components: vec![Component::Decal(decal)],
                ..EntityDraft::default()
            })
            .unwrap();
        let p = place(
            world.entity(id).unwrap(),
            world.entity(id).unwrap().decal().unwrap(),
        );
        (world, id, p)
    }

    fn close(a: DVec3, b: DVec3) -> bool {
        (a - b).length() < 1e-9
    }

    fn orthonormal(p: &Placed) {
        assert!((p.right.cross(p.up) - p.normal).length() < 1e-9, "{p:?}");
        for v in [p.right, p.up, p.normal] {
            assert!((v.length() - 1.0).abs() < 1e-12, "{p:?}");
        }
    }

    #[test]
    fn a_ground_decal_lies_on_the_ground_facing_up_with_north_up() {
        let (_, _, p) = placed(
            [10.0, 0.0, -3.0],
            0.0,
            Scale::ONE,
            Decal::new("decals/dirt.png", [2.0, 1.0]),
        );
        let p = p.unwrap();
        assert!(close(p.centre, DVec3::new(10.0, 0.0, -3.0)));
        assert!(close(p.normal, DVec3::Y));
        assert!(close(p.right, DVec3::X), "east is the viewer's right");
        assert!(close(p.up, DVec3::NEG_Z), "the image's top is north");
        assert_eq!((p.width_m, p.height_m), (2.0, 1.0));
        orthonormal(&p);
    }

    #[test]
    fn a_wall_decal_faces_out_of_its_wall_and_follows_the_yaw() {
        // Facing +Z in the entity's frame, on a wall 1 m thick (its face at z = 0.5) and
        // 1.6 m up.
        let poster = Decal::new("decals/poster.png", [0.6, 0.9])
            .at([0.0, 1.6, 0.51])
            .facing([0.0, 0.0, 1.0]);
        let (_, _, p) = placed([4.0, 0.0, 7.0], 0.0, Scale::ONE, poster.clone());
        let p = p.unwrap();
        assert!(close(p.centre, DVec3::new(4.0, 1.6, 7.51)));
        assert!(close(p.normal, DVec3::Z));
        assert!(close(p.up, DVec3::Y), "a poster hangs upright");
        assert!(
            close(p.right, DVec3::X),
            "a viewer at +Z has +X on the right"
        );
        assert_eq!((p.width_m, p.height_m), (0.6, 0.9));
        orthonormal(&p);
        // Turned 90 degrees (counter-clockwise seen from above): south becomes east.
        let (_, _, turned) = placed([4.0, 0.0, 7.0], 90.0, Scale::ONE, poster.clone());
        let t = turned.unwrap();
        assert!(close(t.normal, DVec3::X), "{}", t.normal);
        assert!(close(t.up, DVec3::Y));
        assert!(
            close(t.right, DVec3::NEG_Z),
            "a viewer at +X has north on the right"
        );
        assert!(close(t.centre, DVec3::new(4.51, 1.6, 7.0)));
        // A normal of any length: [0, 0, 40] faces the same way.
        let long = Decal::new("decals/poster.png", [0.6, 0.9])
            .at([0.0, 1.6, 0.51])
            .facing([0.0, 0.0, 40.0]);
        let (_, _, other) = placed([4.0, 0.0, 7.0], 0.0, Scale::ONE, long);
        assert_eq!(other, Some(p));
        // A decal on a ceiling faces down and keeps north up.
        let (_, _, ceil) = placed(
            [0.0; 3],
            0.0,
            Scale::ONE,
            Decal::new("decals/a.png", [1.0, 1.0]).facing([0.0, -1.0, 0.0]),
        );
        let c = ceil.unwrap();
        assert!(close(c.normal, DVec3::NEG_Y) && close(c.up, DVec3::NEG_Z));
        assert!(
            close(c.right, DVec3::NEG_X),
            "seen from below, west is on the right"
        );
        orthonormal(&c);
        // A tilted normal: still an orthonormal frame.
        let (_, _, tilt) = placed(
            [0.0; 3],
            30.0,
            Scale::ONE,
            Decal::new("decals/a.png", [1.0, 1.0]).facing([1.0, 1.0, -2.0]),
        );
        orthonormal(&tilt.unwrap());
        // No direction (a world refuses it; this came from a file that slipped through): not
        // placed, and neither is a number that is not finite.
        let zero = raw(Decal::new("decals/a.png", [1.0, 1.0]).facing([0.0, 0.0, 0.0]));
        assert!(place(&zero, zero.decal().unwrap()).is_none());
        let nan = raw(Decal::new("decals/a.png", [1.0, 1.0]).at([f64::NAN, 0.0, 0.0]));
        assert!(place(&nan, nan.decal().unwrap()).is_none());
    }

    #[test]
    fn the_turn_about_the_normal_is_counter_clockwise_seen_from_the_front() {
        // On the ground, seen from above with north up: 90 degrees takes the image's right
        // (east) to north.
        let mut d = Decal::new("decals/a.png", [1.0, 1.0]);
        d.rotation_deg = 90.0;
        let (_, _, p) = placed([0.0; 3], 0.0, Scale::ONE, d);
        let p = p.unwrap();
        assert!(close(p.right, DVec3::NEG_Z), "{}", p.right);
        assert!(close(p.up, DVec3::NEG_X));
        assert!(close(p.normal, DVec3::Y));
        // On a wall facing +Z, seen from +Z: the image's right goes up, its top to the left.
        let mut d = Decal::new("decals/a.png", [1.0, 1.0]).facing([0.0, 0.0, 1.0]);
        d.rotation_deg = 90.0;
        let (_, _, p) = placed([0.0; 3], 0.0, Scale::ONE, d);
        let p = p.unwrap();
        assert!(close(p.right, DVec3::Y), "{}", p.right);
        assert!(close(p.up, DVec3::NEG_X));
        // -90 is the other way.
        let mut d = Decal::new("decals/a.png", [1.0, 1.0]);
        d.rotation_deg = -90.0;
        let (_, _, p) = placed([0.0; 3], 0.0, Scale::ONE, d);
        let p = p.unwrap();
        assert!(close(p.right, DVec3::Z) && close(p.up, DVec3::X));
    }

    #[test]
    fn the_entity_s_scale_stretches_the_quad_and_moves_its_centre() {
        // Local x scaled 2, z scaled 4: the offset follows, and a ground quad 1 x 1 is 2 m
        // wide (its width lies along x) and 4 m deep (its height along z).
        let (_, _, p) = placed(
            [1.0, 0.0, 2.0],
            0.0,
            Scale::per_axis(2.0, 1.0, 4.0),
            Decal::new("decals/a.png", [1.0, 1.0]).at([1.0, 0.0, 2.0]),
        );
        let p = p.unwrap();
        assert!(close(p.centre, DVec3::new(3.0, 0.0, 10.0)));
        assert_eq!((p.width_m, p.height_m), (2.0, 4.0));
        // A poster on a wall stretched 2 along x, 3 along y: 1.2 m wide, 2.7 m high.
        let (_, _, p) = placed(
            [0.0; 3],
            0.0,
            Scale::per_axis(2.0, 3.0, 1.0),
            Decal::new("decals/a.png", [0.6, 0.9]).facing([0.0, 0.0, 1.0]),
        );
        let p = p.unwrap();
        assert_eq!((p.width_m, p.height_m), (1.2, 2.7));
        assert!(close(p.normal, DVec3::Z));
        // A tilted normal under a stretch: the surface tilts as the box's would and the frame
        // stays orthonormal.
        let (_, _, p) = placed(
            [0.0; 3],
            0.0,
            Scale::per_axis(4.0, 1.0, 1.0),
            Decal::new("decals/a.png", [1.0, 1.0]).facing([1.0, 1.0, 0.0]),
        );
        let p = p.unwrap();
        // The plane x + y = c stretched 4 times along x is x/4 + y = c: normal (0.25, 1, 0).
        assert!(
            close(p.normal, DVec3::new(0.25, 1.0, 0.0).normalize()),
            "{}",
            p.normal
        );
        orthonormal(&p);
    }

    #[test]
    fn the_matrix_places_the_unit_quad_and_the_lift_moves_it_along_the_normal() {
        let (_, _, p) = placed(
            [4.0, 0.0, 7.0],
            0.0,
            Scale::ONE,
            Decal::new("decals/a.png", [2.0, 1.0]).facing([0.0, 0.0, 1.0]),
        );
        let p = p.unwrap();
        let m = matrix(&p, 0.0);
        // The unit quad's corners (the mesh's, a metre wide and high) land on a 2 x 1 quad.
        for (v, want) in [
            (
                m.transform_point3(glam::Vec3::new(-0.5, -0.5, 0.0)),
                DVec3::new(3.0, -0.5, 7.0),
            ),
            (
                m.transform_point3(glam::Vec3::new(0.5, 0.5, 0.0)),
                DVec3::new(5.0, 0.5, 7.0),
            ),
        ] {
            let got = DVec3::new(f64::from(v.x), f64::from(v.y), f64::from(v.z));
            assert!((got - want).length() < 1e-5, "{got:?}");
        }
        // Lifted 12.5 mm along the normal (+Z here): the whole quad, by just that.
        let c = corners(&p, 0.0125);
        assert!(close(c[0], DVec3::new(3.0, -0.5, 7.0125)));
        assert!(close(c[1], DVec3::new(5.0, -0.5, 7.0125)));
        assert!(close(c[2], DVec3::new(5.0, 0.5, 7.0125)));
        assert!(close(c[3], DVec3::new(3.0, 0.5, 7.0125)));
        assert_eq!(largest_coordinate(c[2]), 7.0125);
    }

    #[test]
    fn the_lift_follows_the_depth_buffer_s_resolution_at_the_distance() {
        // Need at d: 4 x 2^-24 x d^2 / 0.05 = 4.768e-6 x d^2.
        let need = |d: f64| LIFT_QUANTA * F32_ULP * d * d / NEAR_FLOOR_M;
        let mut last = 0.0;
        for d in [0.0, 0.5, 2.0, 14.0, 50.0, 100.0, 150.0, 199.0, 200.0] {
            let lift = lift_m(d, 0.0).unwrap();
            assert!(lift >= need(d), "{d} m: {lift} < {}", need(d));
            assert!(
                lift <= need(d).max(LIFT_MIN_M) * LIFT_STEP + 1e-15,
                "{d} m: {lift}"
            );
            assert!((LIFT_MIN_M..=LIFT_MAX_M).contains(&lift), "{d} m: {lift}");
            assert!(lift >= last, "monotone: {d} m");
            last = lift;
        }
        // The numbers of the module docs, on the ladder (steps of sqrt 2 down from 0.2).
        assert!(
            (lift_m(2.0, 0.0).unwrap() - 2.441_406_25e-5).abs() < 1e-15,
            "{}",
            lift_m(2.0, 0.0).unwrap()
        );
        assert!((lift_m(50.0, 0.0).unwrap() - 0.0125).abs() < 1e-15);
        assert_eq!(lift_m(200.0, 0.0), Some(LIFT_MAX_M));
        // Beyond what 20 cm covers: not drawn.
        assert_eq!(lift_m(205.0, 0.0), None);
        assert_eq!(lift_m(1000.0, 0.0), None);
        assert!(need(DRAW_M) <= LIFT_MAX_M && lift_m(DRAW_M, 0.0).is_some());
        // The f32 last place of the coordinates: a decal 8 km from the origin is lifted at
        // least 4 units of 8 km's last place (about 2 mm), however near it is.
        let far = lift_m(2.0, 8000.0).unwrap();
        assert!(far >= LIFT_QUANTA * F32_ULP * 8000.0, "{far}");
        assert!(far >= lift_m(2.0, 0.0).unwrap());
        assert_eq!(lift_m(2.0, f64::NAN), None);
        assert_eq!(lift_m(f64::INFINITY, 0.0), None);
        assert_eq!(lift_m(-1.0, 0.0), None);
        // Steps apart by sqrt 2: a camera moving changes the instances only at a step.
        let mut steps = Vec::new();
        let mut step = LIFT_MAX_M;
        for _ in 0..40 {
            steps.push(step);
            step /= LIFT_STEP;
        }
        let mut changes = 0;
        let mut previous = lift_m(0.0, 0.0);
        for i in 0..=2000 {
            let lift = lift_m(i as f64 / 10.0, 0.0);
            if lift != previous {
                changes += 1;
                assert!(steps.contains(&lift.unwrap_or(0.0)), "{lift:?}");
            }
            previous = lift;
        }
        assert!(
            changes <= steps.len() + 1,
            "{changes} changes from 0 to 200 m"
        );
    }

    #[test]
    fn a_lifted_decal_is_in_front_of_its_surface_after_f32_rounding() {
        // The vertex path in f32: the view-projection (f32) times the world position (f32), z
        // over w. A wall face-on at z = Z (a box shape's face, its corners in f32) and a
        // poster on it at the lift the rule gives: every corner of the poster must come out
        // nearer than any corner of the wall by three quanta, whatever the distance and the
        // world coordinate. Without a lift it is not; with a fixed millimetre it is not far
        // away. (The drivers may fuse a multiply and an add: the GPU tests are the oracle;
        // this pins the size of the rule.)
        let quantum = F32_ULP;
        let ndc = |vp: Mat4, p: glam::Vec3| -> f64 {
            let c = vp * p.extend(1.0);
            f64::from(c.z) / f64::from(c.w)
        };
        let at = |m: Mat4, x: f32, y: f32, z: f32| m.transform_point3(glam::Vec3::new(x, y, z));
        for origin in [0.0, 1000.0, 8000.0] {
            for d in [2.0, 14.0, 50.0, 100.0, 190.0] {
                let z = origin + d;
                // The camera `d` metres in front of the wall, eye height, looking at it.
                let view = Mat4::from_translation(glam::Vec3::new(
                    -(origin as f32),
                    -1.6,
                    -((z - d) as f32),
                ));
                let proj = Mat4::perspective_rh(
                    70f32.to_radians(),
                    16.0 / 9.0,
                    NEAR_FLOOR_M as f32,
                    20000.0,
                );
                let vp = proj * view;
                // The wall: 4 m wide, 3 m tall, 1 m thick, its face at z; its face's corners
                // in f32, as the unit box scaled by its instance matrix gives them.
                let wall = Mat4::from_scale_rotation_translation(
                    glam::Vec3::new(4.0, 3.0, 1.0),
                    glam::Quat::IDENTITY,
                    glam::Vec3::new(origin as f32, 0.0, (z - 0.5) as f32),
                );
                let mut wall_z = f64::INFINITY;
                for (x, y) in [(-0.5, 0.0), (0.5, 0.0), (0.5, 1.0), (-0.5, 1.0)] {
                    wall_z = wall_z.min(ndc(vp, at(wall, x, y, 0.5)));
                }
                // The poster: 1 x 1.5 m on the face, centred 1.6 m up.
                let (_, _, p) = placed(
                    [origin, 0.0, z],
                    0.0,
                    Scale::ONE,
                    Decal::new("decals/p.png", [1.0, 1.5])
                        .at([0.0, 1.6, 0.0])
                        .facing([0.0, 0.0, 1.0]),
                );
                let p = p.unwrap();
                let margin = |lift: f64| -> f64 {
                    let m = matrix(&p, lift);
                    let mut worst = f64::INFINITY;
                    for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                        worst = worst.min(wall_z - ndc(vp, at(m, x, y, 0.0)));
                    }
                    worst
                };
                let lift = lift_m(d, z).unwrap();
                let m = margin(lift);
                assert!(
                    m >= 3.0 * quantum,
                    "origin {origin}, {d} m, lift {lift}: margin {m:.3e} < 3 quanta ({})",
                    3.0 * quantum
                );
                if origin == 0.0 && d >= 50.0 {
                    assert!(
                        margin(0.001) < 3.0 * quantum,
                        "{d} m with a fixed millimetre would pass"
                    );
                }
            }
        }
    }

    #[test]
    fn the_quad_mesh_faces_z_with_the_image_up_and_its_triangles_counter_clockwise() {
        let m = crate::mesh::decal_quad();
        assert_eq!(m.triangle_count(), 2);
        assert_eq!(m.indices, [0, 1, 2, 0, 2, 3]);
        assert_eq!(m.positions[0], [-0.5, -0.5, 0.0]);
        assert_eq!(m.positions[3], [-0.5, 0.5, 0.0]);
        assert!(m.normals.iter().all(|n| *n == [0.0, 0.0, 1.0]));
        let uvs = m.uvs.as_ref().unwrap();
        // The image's top-left (uv 0, 0) is the top-left corner; v runs downwards.
        assert_eq!(uvs[3], [0.0, 0.0]);
        assert_eq!(uvs[2], [1.0, 0.0]);
        assert_eq!(uvs[0], [0.0, 1.0]);
        assert_eq!(uvs[1], [1.0, 1.0]);
        // Counter-clockwise seen from +Z: (b - a) x (c - a) points at +Z.
        let (a, b, c) = (
            glam::Vec3::from(m.positions[0]),
            glam::Vec3::from(m.positions[1]),
            glam::Vec3::from(m.positions[2]),
        );
        assert!(((b - a).cross(c - a)).z > 0.9);
    }

    #[test]
    fn the_key_holds_what_the_material_holds() {
        let a = DecalKey::of(&Decal::new("decals/a.png", [1.0, 1.0]));
        let b = DecalKey::of(&Decal::new("decals/b.png", [1.0, 1.0]));
        assert!(a < b, "ordered by image");
        let mut cut = Decal::new("decals/a.png", [1.0, 1.0]);
        cut.blend = DecalBlend::Cutout;
        assert_ne!(a, DecalKey::of(&cut));
        // The size, the offset, the normal and the turn are per instance: not in the key.
        let mut other = Decal::new("decals/a.png", [9.0, 9.0]).at([1.0, 2.0, 3.0]);
        other.rotation_deg = 45.0;
        other.normal = [0.0, 0.0, 1.0];
        assert_eq!(a, DecalKey::of(&other));
        // The tint and the opacity are the material's.
        let mut tinted = cut.clone();
        tinted.tint = [0.5, 0.25, 1.0];
        tinted.opacity = 0.8;
        assert_ne!(DecalKey::of(&tinted), DecalKey::of(&cut));
        assert_eq!(
            DecalKey::of(&tinted).tint,
            [0.5f32.to_bits(), 0.25f32.to_bits(), 1.0f32.to_bits()]
        );
        assert_eq!(DecalKey::of(&tinted).opacity, 0.8f64.to_bits());
    }
}
