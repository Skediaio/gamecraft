//! Decals on the CPU: where the quad of a `decal` component lies in the world, how far it is
//! lifted off its surface for the depth buffer, and what decals share a draw item.
//! GPU-free and tested without one; uploading is `renderer.rs`'s job.
//!
//! **The lift** (sized by the reversed-Z buffer since 2026-12-07; `decisions.md`, *The lift of
//! a decal is eight steps of the reversed-Z buffer*). VisionCraft's buffer is reversed-Z on
//! `Depth32Float` (v0.2.4, 2026-12-01): 0 at the far plane and 1 at the near one, so a surface
//! `d` metres away lies at `near / d`, and one step of the 32-bit float there is `2^-24` of it.
//! The closed form: two parallel faces are told apart from about [`F32_ULP`] `x d` metres,
//! whatever the near plane (a view through the eyes has 1 cm, a camera inside the scene 5 cm)
//! and whatever the far one (an infinite far plane, or a finite one that resolves a little
//! better still, `2^-24 x d x (1 - d / far)`), so it holds for every camera of `camera.rs`.
//! The real step at a depth is between that and twice it, by the depth's exponent, and the
//! corners' own `f32` roundings take a few more. VisionCraft has no depth bias or polygon
//! offset per material or item, so a decal is lifted along its normal by [`LIFT_QUANTA`] of
//! those quanta at the distance the camera is from its farthest corner ([`sight`]). Two more
//! facts shape it:
//!
//! - the quad's corners reach the GPU as `f32` (`Mat4` instances), and the view-projection is
//!   applied to them in `f32`: a lift smaller than a few units of the last place of its
//!   coordinates would be rounded away, and the depth a surface gets from a position far from
//!   the origin wavers by units of that last place over the distance. So the lift is also at
//!   least [`LIFT_QUANTA`] `f32` units of the decal's largest coordinate;
//! - it is rounded up to a ladder of steps of `sqrt(2)` from [`LIFT_MIN_M`], so the instances
//!   change only when a decal crosses a step, not with every frame the camera moves.
//!
//! So a decal 2 m away lies a micrometre off its surface, one 50 m away 32 micrometres, one
//! 1 500 m away 0.7 mm and one 20 km away a centimetre: a pixel at 1 500 m is a metre and a
//! half in a 60-degree picture of 1080 lines, so nothing of it is seen at any distance, and no
//! decal is left out for its lift. How far away a decal is drawn is another rule, a screen-size
//! one like a model's ([`draw_distance_m`]).

use gamecraft_math::deg_to_rad;
use gamecraft_world::{Decal, DecalBlend, Entity};
use glam::{DMat4, DQuat, DVec3, Mat4};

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
    /// How many times the image is shown along the quad's width and height (the decal's
    /// `repeats`): what its texture coordinates span.
    pub repeats: [f64; 2],
}

/// How many repeats of an image along a side are told apart in a decal key: one item's mesh
/// shows the image in multiples of this (1/256 of a repeat: the last partial repeat's edge
/// lands within a quarter of a per cent of a tile of where it belongs).
pub const REPEAT_RESOLUTION: f64 = 256.0;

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
    let repeats = decal.repeats();
    let placed = Placed {
        centre,
        normal: yaw * normal,
        right: yaw * right,
        up: yaw * up,
        width_m: width,
        height_m: height,
        repeats,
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
        .chain(repeats)
        .all(f64::is_finite);
    let [ru, rv] = repeats;
    (finite && width > 0.0 && height > 0.0 && ru > 0.0 && rv > 0.0).then_some(placed)
}

/// Depth quanta a decal is lifted by at the distance it is seen from. The closed form's
/// quantum is the buffer's smallest step (the real one is up to twice it) and the `f32` vertex
/// path takes a few more: eight leaves three to five real steps at every distance and at every
/// place (the model of `a_lifted_decal_is_in_front_of_its_surface_after_f32_rounding`, and the
/// GPU's own in `tests/decals.rs`), where four leaves one.
pub const LIFT_QUANTA: f64 = 8.0;
/// Smallest lift, metres: the ladder starts here, a micrometre (what a decal nearer than
/// about 2 m needs at most, and far below what a pixel shows at any distance).
pub const LIFT_MIN_M: f64 = 1e-6;
/// The step of the ladder of lifts, rounded up to: every lift is [`LIFT_MIN_M`] times this
/// zero or more times.
const LIFT_STEP: f64 = std::f64::consts::SQRT_2;
/// Most steps the ladder is walked up: enough to cover the lift of a decal as far as an
/// `f64` distance can say (about 2 100 steps to the largest finite number), so the walk ends.
const LIFT_MAX_STEPS: usize = 4096;
/// One unit of the last place of an `f32` next to 1: the smallest gap a reversed-Z
/// `Depth32Float` buffer resolves, as a share of the distance, and the unit its corners'
/// coordinates are rounded in.
const F32_ULP: f64 = 1.0 / 16_777_216.0;
/// The share of the reference view's height a decal still spans where it stops drawing, as a
/// model's ([`gamecraft_project::lod::DRAW_COVERAGE`]).
const DRAW_COVERAGE: f64 = gamecraft_project::lod::DRAW_COVERAGE;

/// How far a quad is lifted along its normal when the camera is `distance_m` from its farthest
/// corner and that is `largest_m` from the origin in its largest coordinate ([`sight`]):
/// [`LIFT_QUANTA`] depth quanta at that distance, or [`LIFT_QUANTA`] `f32` units of
/// `largest_m`, whichever is more, rounded up to the ladder. `None` only when a number is not
/// finite or negative: there is no distance at which a decal is left out for its lift.
pub fn lift_m(distance_m: f64, largest_m: f64) -> Option<f64> {
    if !(distance_m.is_finite() && largest_m.is_finite()) || distance_m < 0.0 || largest_m < 0.0 {
        return None;
    }
    let need = LIFT_QUANTA * F32_ULP * distance_m.max(largest_m);
    let mut lift = LIFT_MIN_M;
    for _ in 0..LIFT_MAX_STEPS {
        if lift >= need {
            return Some(lift);
        }
        lift *= LIFT_STEP;
    }
    Some(lift)
}

/// What sizes the lift of `placed` seen from `eye`: the distance to its farthest corner (the
/// part of the quad that needs the most, and for a stain along a wall base far more than its
/// centre) and the largest coordinate of its corners (the `f32` they are rounded to). The
/// distance is not finite when a corner's difference from `eye` overflows.
pub fn sight(placed: &Placed, eye: DVec3) -> (f64, f64) {
    let mut distance = 0.0_f64;
    let mut largest = 0.0_f64;
    for c in corners(placed, 0.0) {
        let d = c - eye;
        distance = distance.max((d.x * d.x + d.y * d.y + d.z * d.z).sqrt());
        largest = largest.max(largest_coordinate(c));
    }
    (distance, largest)
}

/// How far away a decal `width_m` by `height_m` metres is drawn: as far as a model of its
/// size, while its diagonal spans [`DRAW_COVERAGE`] of the reference view's height (four of
/// 1080 pixels; `gamecraft_project::lod::distance_for`). A decal a metre square until 331 m, a
/// stain of 10 m until 3.3 km, a bullet pock of 3 cm until 10 m: nothing is drawn that is too
/// small to see, which also keeps a sub-pixel blend from dotting. The quality's share and the
/// field of the view scale it, as every level's end (`culling.rs`). A size that is not a
/// positive finite number draws nothing (at 0 m).
pub fn draw_distance_m(width_m: f64, height_m: f64) -> f64 {
    if !(width_m.is_finite() && height_m.is_finite()) || width_m <= 0.0 || height_m <= 0.0 {
        return 0.0;
    }
    gamecraft_project::lod::distance_for(
        (width_m * width_m + height_m * height_m).sqrt(),
        DRAW_COVERAGE,
    )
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
/// opacity, which are the material, and how many times the image repeats along the quad,
/// which is the mesh's texture coordinates; everything else is per instance.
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
    /// How many times the image repeats along the quad's width and height, each as that many
    /// [`REPEAT_RESOLUTION`]ths, rounded: the mesh of the item shows the image that many times.
    pub repeats: [u32; 2],
}

impl DecalKey {
    /// The key of `decal`. A repeat that is not a positive finite number (a decal a world
    /// refuses, which [`place`] does not place) counts as none.
    pub fn of(decal: &Decal) -> DecalKey {
        let count = |r: f64| {
            if r.is_finite() && r > 0.0 {
                (r * REPEAT_RESOLUTION).round() as u32
            } else {
                0
            }
        };
        let [ru, rv] = decal.repeats();
        DecalKey {
            image: decal.image.clone(),
            blend: decal.blend,
            tint: decal.tint.map(f32::to_bits),
            opacity: decal.opacity.to_bits(),
            repeats: [count(ru), count(rv)],
        }
    }

    /// Whether an item of this key needs its image uploaded to repeat: the image is shown more
    /// than once along a side.
    pub fn repeats_image(&self) -> bool {
        self.repeats
            .iter()
            .any(|&r| f64::from(r) > REPEAT_RESOLUTION)
    }

    /// How many times the mesh of an item of this key shows the image along the quad's width
    /// and height.
    pub fn mesh_repeats(&self) -> [f32; 2] {
        self.repeats
            .map(|r| (f64::from(r) / REPEAT_RESOLUTION) as f32)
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
    fn the_lift_is_eight_reversed_z_quanta_at_the_distance_whatever_the_near_plane() {
        // Need at d: 8 x 2^-24 x max(d, largest), whatever the near plane: the closed form of
        // the reversed-Z buffer (VisionCraft's depth_resolution measures the real step, one to
        // two of these, `src/tests.rs`).
        let need = |d: f64, largest: f64| LIFT_QUANTA * F32_ULP * d.max(largest);
        let mut last = 0.0;
        for d in [
            0.0, 0.5, 2.0, 14.0, 50.0, 100.0, 150.0, 199.0, 200.0, 400.0, 1500.0, 2000.0, 20000.0,
        ] {
            let lift = lift_m(d, 0.0).unwrap();
            assert!(lift >= need(d, 0.0), "{d} m: {lift} < {}", need(d, 0.0));
            assert!(
                lift <= need(d, 0.0).max(LIFT_MIN_M) * LIFT_STEP + 1e-15,
                "{d} m: {lift}"
            );
            assert!(lift >= last, "monotone: {d} m");
            last = lift;
        }
        // The numbers of the module docs, on the ladder (steps of sqrt 2 up from a micrometre).
        assert_eq!(lift_m(2.0, 0.0), Some(LIFT_MIN_M));
        // (The ladder's steps drift by a tenth of a per cent over twenty multiplications.)
        let near = |got: f64, want: f64| (got - want).abs() < 1e-3 * want;
        assert!(near(lift_m(50.0, 0.0).unwrap(), 3.2e-5));
        assert!(near(lift_m(1500.0, 0.0).unwrap(), 7.2408e-4));
        assert!(near(lift_m(20000.0, 0.0).unwrap(), 1.1585e-2));
        // No distance leaves a decal out: not at the old 200 m, nor at the far plane, nor
        // beyond every plane (the ladder's walk ends).
        assert!(lift_m(200.0, 0.0).is_some());
        assert!(lift_m(1e6, 0.0).is_some());
        let huge = lift_m(f64::MAX / 2.0, 0.0).unwrap();
        assert!(huge.is_finite() && huge > 1.0, "{huge}");
        // The f32 last place of the coordinates: a decal 8 km from the origin is lifted at
        // least 8 units of 8 km's last place (about 4 mm), however near it is.
        let far = lift_m(2.0, 8000.0).unwrap();
        assert!(far >= LIFT_QUANTA * F32_ULP * 8000.0, "{far}");
        assert!(far > lift_m(2.0, 0.0).unwrap());
        assert_eq!(lift_m(2.0, f64::NAN), None);
        assert_eq!(lift_m(f64::INFINITY, 0.0), None);
        assert_eq!(lift_m(-1.0, 0.0), None);
        // A camera walking out to 20 km changes the instances only at a step of the ladder:
        // under thirty times.
        let mut changes = 0;
        let mut previous = lift_m(0.0, 0.0);
        for i in 0..=2000 {
            let lift = lift_m(f64::from(i) * 10.0, 0.0);
            if lift != previous {
                changes += 1;
            }
            previous = lift;
        }
        assert!(changes <= 30, "{changes} changes from 0 to 20 km");
    }

    #[test]
    fn a_decal_is_drawn_as_far_as_a_model_of_its_size() {
        // The screen-size rule of the models (gamecraft_project::lod): while the diagonal
        // spans four of 1080 pixels of the reference view. The old fixed 200 m is gone: a
        // decal a metre square is drawn until 331 m, a stain of 10 m until 3.3 km, a pock of
        // 3 cm until 10 m.
        let near = |got: f64, want: f64| (got - want).abs() < 0.5;
        assert!(near(draw_distance_m(1.0, 1.0), 330.7));
        assert!(near(draw_distance_m(10.0, 10.0), 3307.0));
        assert!(near(draw_distance_m(4.0, 4.0), 1323.1));
        assert!(near(draw_distance_m(0.03, 0.03), 9.9));
        // A long stain along a wall base: its diagonal, 40 m long and 0.6 m tall.
        assert!(near(draw_distance_m(40.0, 0.6), 9354.1));
        // The rule's distance of the diagonal, as the models' rule gives it.
        assert_eq!(
            draw_distance_m(3.0, 4.0),
            gamecraft_project::lod::distance_for(5.0, gamecraft_project::lod::DRAW_COVERAGE)
        );
        // What cannot be placed draws nothing; the most the limits allow is finite.
        assert_eq!(draw_distance_m(0.0, 1.0), 0.0);
        assert_eq!(draw_distance_m(f64::NAN, 1.0), 0.0);
        assert_eq!(draw_distance_m(1.0, f64::INFINITY), 0.0);
        assert!(draw_distance_m(1000.0, 1000.0).is_finite());
    }

    #[test]
    fn a_lifted_decal_is_in_front_of_its_surface_after_f32_rounding() {
        // The vertex path in f32: the view-projection (f32, reversed-Z, with no far plane: the
        // eyes' camera, `camera.rs`) times the world position (f32), z over w. A wall face-on
        // at z = Z (a box shape's face, its corners in f32) and a poster on it at the lift the
        // rule gives: every corner of the poster must come out nearer than any corner of the
        // wall by three real steps of the buffer (the step of an f32 at the wall's depth, what
        // `visioncraft_render::depth_resolution` measures), whatever the distance and the
        // world coordinate; the interpolation over two triangles on the GPU takes a step or
        // two of that margin, which is the GPU tests' to check (`tests/decals.rs`). Without a
        // lift it is not, nor with a fixed micrometre far away, the step growing with the
        // distance.
        let ndc = |vp: Mat4, p: glam::Vec3| -> f64 {
            let c = vp * p.extend(1.0);
            f64::from(c.z) / f64::from(c.w)
        };
        let step = |z: f64| {
            let up = f32::from_bits((z as f32).to_bits() + 1);
            f64::from(up) - f64::from(z as f32)
        };
        let at = |m: Mat4, x: f32, y: f32, z: f32| m.transform_point3(glam::Vec3::new(x, y, z));
        for origin in [0.0, 1000.0, 8000.0] {
            for d in [2.0, 14.0, 50.0, 100.0, 190.0, 400.0, 1500.0] {
                let z = origin + d;
                // The camera `d` metres in front of the wall (south of it, at +Z), eye
                // height, looking north at it: the wall is at a negative view z.
                let view = Mat4::from_translation(glam::Vec3::new(
                    -(origin as f32),
                    -1.6,
                    -((z + d) as f32),
                ));
                let proj =
                    Mat4::perspective_infinite_reverse_rh(70f32.to_radians(), 16.0 / 9.0, 0.01);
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
                        worst = worst.min(ndc(vp, at(m, x, y, 0.0)) - wall_z);
                    }
                    worst / step(wall_z)
                };
                // Sized at the farthest corner, seen from the camera.
                let (farthest, largest) = sight(&p, DVec3::new(origin, 1.6, z + d));
                assert!(farthest >= d, "{} >= {d}", farthest);
                let lift = lift_m(farthest, largest).unwrap();
                let m = margin(lift);
                assert!(
                    m >= 3.0,
                    "origin {origin}, {d} m, lift {lift}: margin {m:.3} steps < 3"
                );
                assert!(
                    margin(0.0) <= 0.0,
                    "origin {origin}, {d} m: no lift would pass ({})",
                    margin(0.0)
                );
                if d >= 400.0 {
                    assert!(
                        margin(1e-6) < 3.0,
                        "{d} m with a fixed micrometre would pass ({})",
                        margin(1e-6)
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
        // A tiled decal is its own item: the image repeats along its width, not along the
        // other's; 30 m tiled every 12 m is two and a half repeats, to a 256th.
        assert_eq!(a.repeats, [256, 256]);
        assert!(!a.repeats_image());
        let stain = Decal::new("decals/a.png", [30.0, 0.6]).tiled([12.0, 0.6]);
        let key = DecalKey::of(&stain);
        assert_eq!(key.repeats, [640, 256]);
        assert_eq!(key.mesh_repeats(), [2.5, 1.0]);
        assert!(key.repeats_image());
        assert_ne!(a, key);
        // A repeat the whole quad does not hold shows a part of the image: no wrap needed.
        let crop = Decal::new("decals/a.png", [2.0, 1.0]).tiled([4.0, 2.0]);
        let key = DecalKey::of(&crop);
        assert_eq!(key.repeats, [128, 128]);
        assert!(!key.repeats_image());
        assert_eq!(key.mesh_repeats(), [0.5, 0.5]);
        // A repeat of zero (a world refuses it): not placed, and the key counts it as none.
        let zero = raw(Decal::new("decals/a.png", [2.0, 1.0]).tiled([0.0, 1.0]));
        assert!(place(&zero, zero.decal().unwrap()).is_none());
        assert_eq!(DecalKey::of(zero.decal().unwrap()).repeats, [0, 256]);
    }

    #[test]
    fn a_tiled_decal_is_placed_with_its_repeats_before_the_entity_s_scale() {
        // The repeat count is the decal's size over its tile, before the entity's scale: the
        // quad grows with the scale and so does each repeat in the world.
        let (_, _, p) = placed(
            [0.0; 3],
            90.0,
            Scale::per_axis(2.0, 1.0, 2.0),
            Decal::new("decals/stain.png", [30.0, 0.6])
                .facing([0.0, 0.0, 1.0])
                .tiled([12.0, 0.6]),
        );
        let p = p.unwrap();
        assert_eq!(p.repeats, [2.5, 1.0]);
        assert_eq!((p.width_m, p.height_m), (60.0, 0.6));
        let (_, _, plain) = placed(
            [0.0; 3],
            0.0,
            Scale::ONE,
            Decal::new("decals/stain.png", [30.0, 0.6]).facing([0.0, 0.0, 1.0]),
        );
        assert_eq!(plain.unwrap().repeats, [1.0, 1.0]);
    }

    #[test]
    fn the_repeating_quad_spans_the_image_u_by_v_times() {
        let once = crate::mesh::decal_quad();
        let twice = crate::mesh::decal_quad_repeating(2.5, 0.5);
        assert_eq!(twice.indices, once.indices);
        assert_eq!(twice.positions, once.positions);
        assert_eq!(
            once.uvs,
            Some(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])
        );
        // Bottom-left, bottom-right, top-right, top-left: v from the repeats down to 0, u from
        // 0 to its repeats.
        assert_eq!(
            twice.uvs,
            Some(vec![[0.0, 0.5], [2.5, 0.5], [2.5, 0.0], [0.0, 0.0]])
        );
    }
}
