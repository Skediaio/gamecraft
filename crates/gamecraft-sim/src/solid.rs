//! Solid shapes and solid models as the simulation sees them: footprints, tops, and pushing a
//! character's circle out of them. A solid model is one solid per box of its collider: its
//! bounding box, or with the `mesh` collider each part of its own geometry.

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::{Entity, EntityId, ModelBox, ShapeKind, World};

use crate::STEP_HEIGHT_M;

/// Below this horizontal distance, metres, two centres count as one point and a push takes the
/// fixed +X axis instead of the (undefined) direction between them.
const MIN_PUSH_DISTANCE_M: f64 = 1e-12;

/// How far above or below a top, metres, a character's feet may be and still rest on it when
/// its circle overlaps that top ([`Solid::is_ledge`]). The simulation puts feet on a top
/// exactly, so this only tells a top from any other height.
const ON_THE_TOP_M: f64 = 1e-9;

/// The horizontal outline of a solid, in its own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Footprint {
    /// A box: half extents along its local x and z, and the sine and cosine of its rotation.
    Rect {
        half_x: f64,
        half_z: f64,
        sin: f64,
        cos: f64,
    },
    /// An upright cylinder of this radius.
    Circle { radius: f64 },
    /// A sphere of this radius, centred half way between bottom and top.
    Ball { radius: f64 },
}

/// One solid shape of the running world, sized and placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Solid {
    /// World x and z of the centre of the footprint (the entity's position).
    centre: [f64; 2],
    /// World y of the base.
    bottom: f64,
    /// World y of the top.
    top: f64,
    footprint: Footprint,
}

/// Every solid shape and solid model of a world, in id order (an entity's shape before its
/// model's boxes), each knowing the entity it is on. Shapes and models on character entities are
/// left out: characters do not collide with each other in M0.
#[derive(Clone, Debug, Default)]
pub(crate) struct Solids {
    /// The solids, in id order, an entity's shape before its model.
    solids: Vec<Solid>,
    /// The entity of each solid, in the same order: sorted.
    owners: Vec<EntityId>,
}

impl Solids {
    /// Adds the solids of `e`: its solid shape, then its model's boxes. Called for the
    /// entities of a world in id order, where the rest is derived from them
    /// ([`Sim::replace_world`]).
    pub(crate) fn add(&mut self, world: &World, e: &Entity) {
        if let Some(solid) = Solid::from_entity(e) {
            self.solids.push(solid);
            self.owners.push(e.id);
        }
        for solid in Solid::from_model(world, e) {
            self.solids.push(solid);
            self.owners.push(e.id);
        }
    }

    /// Brings the solids from the entities they were made for to those of `world` for the
    /// entities `ids` (in id order): the solids each had go out and the ones it has now come
    /// in where they belong. The same as adding every entity of `world` in id order, and one
    /// pass over the solids whatever the number of `ids`.
    pub(crate) fn renew(&mut self, world: &World, ids: &[EntityId]) {
        let mut solids = Vec::with_capacity(self.solids.len());
        let mut owners = Vec::with_capacity(self.owners.len());
        let mut i = 0;
        for &id in ids {
            while self.owners.get(i).is_some_and(|&owner| owner < id) {
                if let (Some(solid), Some(owner)) = (self.solids.get(i), self.owners.get(i)) {
                    solids.push(*solid);
                    owners.push(*owner);
                }
                i += 1;
            }
            while self.owners.get(i) == Some(&id) {
                i += 1;
            }
            if let Some(entity) = world.entity(id) {
                let mut now = Solids::default();
                now.add(world, entity);
                solids.extend(now.solids);
                owners.extend(now.owners);
            }
        }
        while let (Some(solid), Some(owner)) = (self.solids.get(i), self.owners.get(i)) {
            solids.push(*solid);
            owners.push(*owner);
            i += 1;
        }
        self.solids = solids;
        self.owners = owners;
    }

    /// Every solid, in their order.
    pub(crate) fn all(&self) -> &[Solid] {
        &self.solids
    }

    /// The solids of the entities `ids` (sorted, each once), in the order they have in
    /// [`Solids::all`]: what a walk over every solid would meet among them, in that order.
    pub(crate) fn of_ids<'a>(&'a self, ids: &[EntityId]) -> Vec<&'a Solid> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let from = self.owners.partition_point(|&o| o < id);
            let to = self.owners.partition_point(|&o| o <= id);
            out.extend(self.solids.get(from..to).into_iter().flatten());
        }
        out
    }
}

impl Solid {
    /// The solid of an entity: a solid shape on an entity that is not a character.
    fn from_entity(entity: &Entity) -> Option<Solid> {
        let shape = entity.shape()?;
        if !shape.solid || entity.character().is_some() {
            return None;
        }
        // Scaled along the entity's own axes; a round shape, which has one width, takes the
        // middle of the three scales for it, and the y scale for its height.
        let s = entity.scale;
        let [sx, sy, sz] = s.times(shape.size);
        let round = s.middle() * shape.size[0];
        let [px, py, pz] = entity.position;
        let (footprint, height) = match shape.kind {
            ShapeKind::Box => {
                let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
                (
                    Footprint::Rect {
                        half_x: sx / 2.0,
                        half_z: sz / 2.0,
                        sin,
                        cos,
                    },
                    sy,
                )
            }
            ShapeKind::Cylinder => (
                Footprint::Circle {
                    radius: round / 2.0,
                },
                sy,
            ),
            ShapeKind::Sphere => (
                Footprint::Ball {
                    radius: round / 2.0,
                },
                round,
            ),
        };
        let solid = Solid {
            centre: [px, pz],
            bottom: py,
            top: py + height,
            footprint,
        };
        let finite = solid.centre.iter().all(|v| v.is_finite())
            && solid.bottom.is_finite()
            && solid.top.is_finite();
        finite.then_some(solid)
    }

    /// The solid of an entity's model: a solid model on an entity that is not a character, one
    /// per box of its collider ([`World::model_boxes`]: the asset's bounding box, or each part
    /// of its own geometry with the `mesh` collider), scaled and turned by the entity.
    pub(crate) fn from_model(world: &World, entity: &Entity) -> Vec<Solid> {
        let solid = entity.model().is_some_and(|m| m.solid) && entity.character().is_none();
        let mut out: Vec<Solid> = Vec::new();
        if solid {
            world.model_boxes(entity, &mut |b| {
                if let Some(s) = Self::from_box(&b) {
                    out.push(s);
                }
            });
        }
        out
    }

    /// The solid of one collider box: a turned box standing from its bottom to its top.
    fn from_box(b: &ModelBox) -> Option<Solid> {
        let ModelBox {
            center,
            half,
            yaw_deg,
        } = *b;
        let (sin, cos) = deg_to_rad(yaw_deg).psin_cos();
        let [cx, cy, cz] = center;
        let [hx, hy, hz] = half;
        let solid = Solid {
            centre: [cx, cz],
            bottom: cy - hy,
            top: cy + hy,
            footprint: Footprint::Rect {
                half_x: hx,
                half_z: hz,
                sin,
                cos,
            },
        };
        let finite = solid.centre.iter().all(|v| v.is_finite())
            && solid.bottom.is_finite()
            && solid.top.is_finite();
        finite.then_some(solid)
    }

    /// World offset (x, z) to the solid's local frame: the inverse of its rotation.
    fn to_local(sin: f64, cos: f64, dx: f64, dz: f64) -> (f64, f64) {
        (dx * cos - dz * sin, dx * sin + dz * cos)
    }

    /// Local (x, z) to a world offset: the rotation counter-clockwise seen from above.
    fn to_world(sin: f64, cos: f64, lx: f64, lz: f64) -> (f64, f64) {
        (lx * cos + lz * sin, -lx * sin + lz * cos)
    }

    /// The top of a box or cylinder whose footprint contains world `x`, `z`; `None` for a
    /// sphere or a point outside.
    pub(crate) fn support_top(&self, x: f64, z: f64) -> Option<f64> {
        let [cx, cz] = self.centre;
        let (dx, dz) = (x - cx, z - cz);
        let inside = match self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (lx, lz) = Self::to_local(sin, cos, dx, dz);
                lx.abs() <= half_x && lz.abs() <= half_z
            }
            Footprint::Circle { radius } => dx * dx + dz * dz <= radius * radius,
            Footprint::Ball { .. } => false,
        };
        inside.then_some(self.top)
    }

    /// Whether a character standing with its feet at `feet` and its head at `head` overlaps
    /// this solid's body: its top is above the feet and its bottom below the head.
    fn spans(&self, feet: f64, head: f64) -> bool {
        self.bottom < head && self.top > feet
    }

    /// Whether a character may stand on this solid: it has a flat top and a footprint.
    fn standable(&self) -> bool {
        matches!(
            self.footprint,
            Footprint::Rect { .. } | Footprint::Circle { .. }
        )
    }

    /// Where a character's circle (centre `p` as x, z, `radius`) standing with its feet at
    /// `feet` and `height` tall must go to leave this solid's footprint, or `None` when the
    /// solid does not block it: no vertical overlap, a top within [`STEP_HEIGHT_M`] of the
    /// feet (a step, not a wall), or no horizontal overlap.
    pub(crate) fn push(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        height: f64,
    ) -> Option<[f64; 2]> {
        let head = feet + height;
        if self.top <= feet + STEP_HEIGHT_M || !self.spans(feet, head) {
            return None;
        }
        self.footprint_push(p, radius, feet, head)
    }

    /// The top of this solid as a step the circle at `p` meets, a character standing with its
    /// feet at `feet` and `height` tall: a box's or a cylinder's that is above the feet and at
    /// most [`STEP_HEIGHT_M`] above them, whose body the character overlaps and whose footprint
    /// its circle does. `None` otherwise (a wall, the top the character stands on, a sphere, or
    /// no overlap).
    pub(crate) fn step_top(&self, p: [f64; 2], radius: f64, feet: f64, height: f64) -> Option<f64> {
        let head = feet + height;
        let step = self.top > feet && self.top <= feet + STEP_HEIGHT_M;
        (self.standable()
            && step
            && self.spans(feet, head)
            && self.footprint_push(p, radius, feet, head).is_some())
        .then_some(self.top)
    }

    /// Whether the circle at `p` rests on this solid's top at `feet`: a box's or a cylinder's
    /// top at the feet ([`ON_THE_TOP_M`]) whose footprint the circle overlaps.
    pub(crate) fn is_ledge(&self, p: [f64; 2], radius: f64, feet: f64) -> bool {
        (self.top - feet).abs() <= ON_THE_TOP_M
            && self.standable()
            && self.footprint_push(p, radius, feet, feet).is_some()
    }

    /// Where the circle (centre `p` as x, z, `radius`) leaves this solid's footprint when it
    /// overlaps it, for a character from `feet` to `head` (a sphere blocks with its widest
    /// circle between the two): `None` when the circle does not overlap the footprint.
    fn footprint_push(&self, p: [f64; 2], radius: f64, feet: f64, head: f64) -> Option<[f64; 2]> {
        let [cx, cz] = self.centre;
        let [px, pz] = p;
        let (dx, dz) = (px - cx, pz - cz);
        let out = match self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (lx, lz) = Self::to_local(sin, cos, dx, dz);
                let (nx, nz) = push_from_rect(lx, lz, half_x, half_z, radius)?;
                let (wx, wz) = Self::to_world(sin, cos, nx, nz);
                [cx + wx, cz + wz]
            }
            Footprint::Circle { radius: r } => {
                let (wx, wz) = push_from_circle(dx, dz, r + radius)?;
                [cx + wx, cz + wz]
            }
            Footprint::Ball { radius: r } => {
                let section = self.ball_section(r, feet, head)?;
                let (wx, wz) = push_from_circle(dx, dz, section + radius)?;
                [cx + wx, cz + wz]
            }
        };
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// The radius of the widest horizontal circle of a ball of radius `r` between heights
    /// `feet` and `head` (clipped to the ball), `None` when there is none.
    fn ball_section(&self, r: f64, feet: f64, head: f64) -> Option<f64> {
        let lo = feet.max(self.bottom);
        let hi = head.min(self.top);
        if lo > hi {
            return None;
        }
        let cy = (self.bottom + self.top) / 2.0;
        let d = if cy < lo {
            lo - cy
        } else if cy > hi {
            cy - hi
        } else {
            0.0
        };
        let sq = r * r - d * d;
        (sq > 0.0).then(|| sq.sqrt())
    }
}

/// Pushes a point at offset (`dx`, `dz`) from a circle's centre out to distance `reach`;
/// `None` when it is already that far. Two coinciding centres push along +X.
fn push_from_circle(dx: f64, dz: f64, reach: f64) -> Option<(f64, f64)> {
    let dist = (dx * dx + dz * dz).sqrt();
    if !dist.is_finite() || dist >= reach {
        return None;
    }
    if dist < MIN_PUSH_DISTANCE_M {
        return Some((reach, 0.0));
    }
    let k = reach / dist;
    Some((dx * k, dz * k))
}

/// Pushes a circle of `radius` centred at local (`lx`, `lz`) out of the rectangle of half
/// extents `hx`, `hz` centred on the origin; `None` when they do not overlap.
fn push_from_rect(lx: f64, lz: f64, hx: f64, hz: f64, radius: f64) -> Option<(f64, f64)> {
    let qx = lx.clamp(-hx, hx);
    let qz = lz.clamp(-hz, hz);
    let (ex, ez) = (lx - qx, lz - qz);
    let dist = (ex * ex + ez * ez).sqrt();
    if dist > 0.0 {
        if !dist.is_finite() || dist >= radius {
            return None;
        }
        let k = radius / dist;
        return Some((qx + ex * k, qz + ez * k));
    }
    // The centre is inside: leave by the nearest side.
    let pen_x = hx - lx.abs();
    let pen_z = hz - lz.abs();
    if pen_x <= pen_z {
        let side = if lx < 0.0 { -1.0 } else { 1.0 };
        Some((side * (hx + radius), lz))
    } else {
        let side = if lz < 0.0 { -1.0 } else { 1.0 };
        Some((lx, side * (hz + radius)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_push_from_a_face_and_a_corner() {
        assert_eq!(push_from_rect(1.2, 0.0, 1.0, 1.0, 0.3), Some((1.3, 0.0)));
        assert_eq!(push_from_rect(1.4, 0.0, 1.0, 1.0, 0.3), None);
        let (x, z) = push_from_rect(1.1, 1.1, 1.0, 1.0, 0.3).unwrap();
        let d = ((x - 1.0) * (x - 1.0) + (z - 1.0) * (z - 1.0)).sqrt();
        assert!((d - 0.3).abs() < 1e-12);
    }

    #[test]
    fn rect_push_from_inside_takes_the_nearest_side() {
        assert_eq!(push_from_rect(0.0, 0.0, 1.0, 1.0, 0.5), Some((1.5, 0.0)));
        assert_eq!(push_from_rect(-0.1, 0.9, 1.0, 1.0, 0.5), Some((-0.1, 1.5)));
        assert_eq!(push_from_rect(-0.9, 0.1, 1.0, 1.0, 0.5), Some((-1.5, 0.1)));
    }

    #[test]
    fn circle_push_with_coinciding_centres_is_finite() {
        assert_eq!(push_from_circle(0.0, 0.0, 1.0), Some((1.0, 0.0)));
        assert_eq!(push_from_circle(0.0, 2.0, 1.0), None);
        assert_eq!(push_from_circle(f64::NAN, 0.0, 1.0), None);
    }

    #[test]
    fn local_and_world_frames_are_inverse() {
        let (s, c) = deg_to_rad(30.0).psin_cos();
        let (lx, lz) = Solid::to_local(s, c, 0.7, -1.3);
        let (wx, wz) = Solid::to_world(s, c, lx, lz);
        assert!((wx - 0.7).abs() < 1e-12 && (wz + 1.3).abs() < 1e-12);
        // Local -Z (an entity's front) turns like `yaw_forward`.
        let (fx, fz) = Solid::to_world(s, c, 0.0, -1.0);
        let f = gamecraft_math::yaw_forward(30.0);
        assert!((fx - f.x).abs() < 1e-12 && (fz - f.z).abs() < 1e-12);
    }

    /// An axis-aligned box of half extents 1 m and 1 m about the origin, from `bottom` to
    /// `top`.
    fn slab(bottom: f64, top: f64) -> Solid {
        Solid::from_box(&ModelBox {
            center: [0.0, (bottom + top) / 2.0, 0.0],
            half: [1.0, (top - bottom) / 2.0, 1.0],
            yaw_deg: 0.0,
        })
        .unwrap()
    }

    #[test]
    fn a_step_is_a_top_above_the_feet_within_the_step_height_that_the_circle_meets() {
        let step = slab(0.125, 0.25);
        // A circle of 0.3 m at the face: its edge reaches 0.1 m into the footprint.
        assert_eq!(step.step_top([0.0, 1.2], 0.3, 0.0, 1.8), Some(0.25));
        // The top the character stands on, a wall, a rise over the step height, a circle that
        // misses it: no step.
        assert_eq!(step.step_top([0.0, 1.2], 0.3, 0.25, 1.8), None);
        assert_eq!(slab(0.0, 3.0).step_top([0.0, 1.2], 0.3, 0.0, 1.8), None);
        assert_eq!(slab(0.0, 0.375).step_top([0.0, 1.2], 0.3, 0.0, 1.8), None);
        assert_eq!(step.step_top([0.0, 1.5], 0.3, 0.0, 1.8), None);
        // A body above the head of a character 0.125 m tall is not met.
        assert_eq!(
            slab(0.1875, 0.25).step_top([0.0, 1.2], 0.3, 0.0, 0.125),
            None
        );
        assert_eq!(
            slab(0.1875, 0.25).step_top([0.0, 1.2], 0.3, 0.0, 1.8),
            Some(0.25)
        );
    }

    #[test]
    fn a_ledge_is_the_top_under_the_circle_at_the_feet() {
        let step = slab(0.125, 0.25);
        assert!(step.is_ledge([0.0, 1.2], 0.3, 0.25));
        // Not at another height, and not when the circle has left the top.
        assert!(!step.is_ledge([0.0, 1.2], 0.3, 0.2));
        assert!(!step.is_ledge([0.0, 1.5], 0.3, 0.25));
    }
}
