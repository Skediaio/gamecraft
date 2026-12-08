//! Solid shapes and solid models as the simulation sees them: footprints, tops, and pushing a
//! character's circle out of them. A solid model is one solid per part of its collider: its
//! bounding box, with the `mesh` collider each part of its own geometry, with the `convex`
//! collider each hull of its mesh, met as a tipped box is: by its corners and the triangles
//! between them ([`Facets`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_math::{Orientation, Portable, deg_to_rad};
use gamecraft_world::{
    ConvexHull, Entity, EntityId, HeightField, ModelBox, ModelPart, ShapeKind, World,
    prism::{contains, nearest_edge},
};

use crate::STEP_HEIGHT_M;

/// Below this horizontal distance, metres, two centres count as one point and a push takes the
/// fixed +X axis instead of the (undefined) direction between them.
const MIN_PUSH_DISTANCE_M: f64 = 1e-12;
/// How far into a solid the top of a rising head may already be for the solid to still count
/// as the ceiling that stopped it, metres.
const CEILING_TOLERANCE_M: f64 = 0.01;

/// How far above or below a top, metres, a character's feet may be and still rest on it when
/// its circle overlaps that top ([`Solid::is_ledge`]). The simulation puts feet on a top
/// exactly, so this only tells a top from any other height.
const ON_THE_TOP_M: f64 = 1e-9;

/// How far apart, metres, the samples lie that find where a line enters a prism grown by a
/// circle ([`Prism::along`]); halved while the circle is smaller than twice this. A prism's
/// walls are at least a step apart once grown by a character's circle.
const ALONG_STEP_M: f64 = 0.1;

/// How many times the stretch between a sample outside a prism and one inside it is halved
/// to place the entry ([`Prism::along`]).
const ALONG_BISECTIONS: u32 = 24;

/// How many times a circle is pushed off a prism's walls in one go: a corner takes two, a
/// notch between three walls three.
const PRISM_PUSH_PASSES: usize = 8;

/// The horizontal outline of a solid, in its own frame.
#[derive(Clone, Debug, PartialEq)]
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
    /// A box tipped by a pitch or a roll: where it is drawn is where it is solid, by its
    /// corners.
    Tilted(Box<Facets>),
    /// A prism standing upright: solid between its outline and its holes, from its bottom to
    /// its top, met as a box is met. One on the terrain has its walls down to the ground
    /// under their corners ([`Prism::on_the_ground`]).
    Prism(Box<Prism>),
    /// The convex hull of a model's mesh, on the world axes: where its corners and triangles
    /// put its surface is where it is solid, met as a tipped box is (the last footprint, so
    /// the ones before keep their number).
    Convex(Box<Facets>),
}

/// A prism in the world ([`gamecraft_world::ShapeKind::Prism`]): its rings as world x and z,
/// the outline counter-clockwise as the algebra counts it and each hole clockwise, and what
/// follows from them for the queries. The last footprint: the ones before keep their number,
/// as a state hash writes it.
#[derive(Clone, Debug, PartialEq)]
struct Prism {
    /// The rings: the outline, then each hole.
    rings: Vec<Vec<[f64; 2]>>,
    /// The smallest box around the rings, world x and z: `(min, max)`.
    bounds: ([f64; 2], [f64; 2]),
    /// How far the farthest point of the rings lies from the centre of the footprint.
    reach: f64,
    /// A prism on the terrain (`shape.base` `terrain`): its walls go down to the ground
    /// under their corners, so its bottom is the lowest of them, and it is made again when
    /// the ground is another field ([`Solids::set_ground`]).
    on_the_ground: bool,
}

/// A solid with flat faces on the world axes: a box tipped by a pitch or a roll (a box that
/// is not tipped is a [`Footprint::Rect`], as it always was), or the convex hull of a model's
/// mesh. Its corners and the triangles between them say where its surface is under a point;
/// the outline they leave on the ground plane is what a character's circle is pushed out of.
#[derive(Clone, Debug, PartialEq)]
struct Facets {
    /// The corners. For a tipped box, bit 0 of the index says +x, bit 1 +y and bit 2 +z, in
    /// the box's own frame.
    points: Vec<[f64; 3]>,
    /// The triangles between the corners, each facing out of the solid.
    faces: Vec<[u32; 3]>,
    /// The outline: the corners' x and z that have others inside them left out, in order
    /// round the solid (counter-clockwise in the x, z plane); fewer than three when it is
    /// seen edge-on.
    hull: Vec<[f64; 2]>,
}

/// A tipped box is [`Facets`]: its eight corners and the twelve triangles between them.
type Tilted = Facets;

/// One solid shape of the running world, sized and placed.
#[derive(Clone, Debug, PartialEq)]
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
    /// The ground the solids of the prisms on it were made from ([`Solids::add`],
    /// [`Solids::set_ground`]).
    ground: Option<Arc<HeightField>>,
    moving: BTreeMap<EntityId, Solid>,
    /// The panel of each door, where its swing has it ([`crate::doors`]): written every tick
    /// it moves, so it is kept apart from the solids made once.
    doors: BTreeMap<EntityId, Solid>,
}

impl Solids {
    /// Adds the solids of `e`: its solid shape, then its model's boxes. Called for the
    /// entities of a world in id order, where the rest is derived from them
    /// ([`Sim::replace_world`]).
    pub(crate) fn add(&mut self, world: &World, e: &Entity) {
        // A door's panel is where its swing has it ([`Solids::set_door`]), not where the
        // entity was made.
        if e.door().is_some() {
            return;
        }
        if let Some(solid) = Solid::from_entity(e, self.ground.as_deref()) {
            self.solids.push(solid);
            self.owners.push(e.id);
        }
        for solid in Solid::from_model(world, e) {
            self.solids.push(solid);
            self.owners.push(e.id);
        }
    }

    /// The ground the solids are made from: that of the prisms on it is made again when it
    /// is another field than the one they were made from (the same field under a change that
    /// does not touch it, so nothing is made then). A prism on it stands on the entity's base
    /// until the ground is known.
    pub(crate) fn set_ground(&mut self, ground: Option<Arc<HeightField>>, world: &World) {
        let same = match (&self.ground, &ground) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        for (solid, owner) in self.solids.iter_mut().zip(&self.owners) {
            if matches!(solid.footprint, Footprint::Prism(prism) if prism.on_the_ground)
                && let Some(entity) = world.entity(*owner)
                && let Some(now) = Solid::from_entity(entity, ground.as_deref())
            {
                *solid = now;
            }
        }
        self.ground = ground;
    }

    /// Brings the solids from the entities they were made for to those of `world` for the
    /// entities `ids` (in id order): the solids each had go out and the ones it has now come
    /// in where they belong. The same as adding every entity of `world` in id order, and one
    /// pass over the solids whatever the number of `ids`.
    pub(crate) fn renew(&mut self, world: &World, ids: &[EntityId]) {
        let mut solids = Vec::with_capacity(self.solids.len());
        let mut owners = Vec::with_capacity(self.owners.len());
        // The solids as they stand, taken out whole: each that stays is moved, not copied
        // (a tipped box owns what it holds).
        let mut old = std::mem::take(&mut self.solids)
            .into_iter()
            .zip(std::mem::take(&mut self.owners))
            .peekable();
        for &id in ids {
            while old.peek().is_some_and(|(_, owner)| *owner < id) {
                if let Some((solid, owner)) = old.next() {
                    solids.push(solid);
                    owners.push(owner);
                }
            }
            // The solids the entity had go out; its own come in below.
            while old.peek().is_some_and(|(_, owner)| *owner == id) && old.next().is_some() {}
            if let Some(entity) = world.entity(id) {
                let mut now = Solids::default();
                now.ground = self.ground.clone();
                now.add(world, entity);
                solids.extend(now.solids);
                owners.extend(now.owners);
            }
        }
        for (solid, owner) in old {
            solids.push(solid);
            owners.push(owner);
        }
        self.solids = solids;
        self.owners = owners;
    }

    /// Rebuild the moving collider of a body that was successfully installed in physics.
    pub(crate) fn update_body(&mut self, world: &World, id: EntityId) {
        let solid = world
            .entity(id)
            .and_then(|entity| Solid::from_body(world, entity));
        if let Some(solid) = solid {
            self.moving.insert(id, solid);
        } else {
            self.moving.remove(&id);
        }
    }

    pub(crate) fn remove_body(&mut self, id: EntityId) {
        self.moving.remove(&id);
    }

    /// Puts the panel of door `id` where its entity stands in `world`; away when the entity
    /// is no door with a solid box anymore.
    pub(crate) fn set_door(&mut self, world: &World, id: EntityId) {
        let ground = self.ground.clone();
        match world
            .entity(id)
            .filter(|e| e.door().is_some())
            .and_then(|entity| Solid::from_entity(entity, ground.as_deref()))
        {
            Some(solid) => {
                self.doors.insert(id, solid);
            }
            None => {
                self.doors.remove(&id);
            }
        }
    }

    /// Keeps the panels of the doors among `ids` only.
    pub(crate) fn retain_doors(&mut self, ids: &[EntityId]) {
        self.doors.retain(|id, _| ids.contains(id));
    }

    pub(crate) fn clear_bodies(&mut self) {
        self.moving.clear();
    }

    pub(crate) fn has_bodies(&self) -> bool {
        !self.moving.is_empty()
    }

    pub(crate) fn moving(&self, id: EntityId) -> Option<&Solid> {
        self.moving.get(&id)
    }

    pub(crate) fn all_including_bodies(&self) -> Vec<&Solid> {
        if self.moving.is_empty() && self.doors.is_empty() {
            return self.solids.iter().collect();
        }
        let mut owned: Vec<_> = self
            .owners
            .iter()
            .zip(&self.solids)
            .chain(&self.moving)
            .chain(&self.doors)
            .collect();
        owned.sort_by_key(|(id, _)| **id);
        owned.into_iter().map(|(_, solid)| solid).collect()
    }

    /// The solids of the entities `ids`, each with the entity it is on, in the order they
    /// have in [`Solids::all_including_bodies`]: what a walk over every solid would meet among them.
    pub(crate) fn owned_by(&self, ids: &[EntityId]) -> Vec<(EntityId, &Solid)> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let from = self.owners.partition_point(|&o| o < id);
            let to = self.owners.partition_point(|&o| o <= id);
            let solids = self.solids.get(from..to).into_iter().flatten();
            let owners = self.owners.get(from..to).into_iter().flatten();
            for (solid, owner) in solids.zip(owners) {
                out.push((*owner, solid));
            }
            out.extend(self.moving.get(&id).map(|solid| (id, solid)));
            out.extend(self.doors.get(&id).map(|solid| (id, solid)));
        }
        out
    }

    /// The solids of the entities `ids` (sorted, each once), in the order they have in
    /// [`Solids::all_including_bodies`]: what a walk over every solid would meet among them, in that order.
    pub(crate) fn of_ids<'a>(&'a self, ids: &[EntityId]) -> Vec<&'a Solid> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let from = self.owners.partition_point(|&o| o < id);
            let to = self.owners.partition_point(|&o| o <= id);
            out.extend(self.solids.get(from..to).into_iter().flatten());
            out.extend(self.moving.get(&id));
            out.extend(self.doors.get(&id));
        }
        out
    }

    /// The shapes and models of the world (not the bodies of characters), each with the
    /// entity it is on, in id order: what a cover query looks around
    /// ([`crate::cover`]).
    pub(crate) fn with_owners(&self) -> impl Iterator<Item = (EntityId, &Solid)> {
        self.owners.iter().copied().zip(&self.solids)
    }
}

impl Solid {
    fn from_body(world: &World, entity: &Entity) -> Option<Solid> {
        use crate::physics::Shape;

        let spec = crate::colliders::dynamic(world, entity).ok()?;
        let orientation = entity.orientation();
        let center = add(entity.position, orientation.turn(spec.at));
        let [cx, cy, cz] = center;
        let (radius, half_height, ball) = match spec.shape {
            Shape::Cuboid { half } => {
                return Self::from_box(&ModelBox {
                    center,
                    half,
                    yaw_deg: orientation.yaw_deg,
                    pitch_deg: orientation.pitch_deg,
                    roll_deg: orientation.roll_deg,
                });
            }
            // A body of a model's hull: where the entity puts it, as a tipped box is met.
            Shape::Convex { hull } => {
                let placed = hull.placed([1.0; 3], &orientation, entity.position)?;
                return Self::from_hull(&placed);
            }
            Shape::Cylinder {
                radius,
                half_height,
            } if !orientation.is_upright() => {
                return Self::tipped_at(center, orientation, [radius, half_height, radius]);
            }
            Shape::Cylinder {
                radius,
                half_height,
            } => (radius, half_height, false),
            Shape::Ball { radius } => (radius, radius, true),
        };
        let solid = Self {
            centre: [cx, cz],
            bottom: cy - half_height,
            top: cy + half_height,
            footprint: if ball {
                Footprint::Ball { radius }
            } else {
                Footprint::Circle { radius }
            },
        };
        solid.finite().then_some(solid)
    }

    /// The solid of an entity: a solid shape on an entity that is not a character.
    fn from_entity(entity: &Entity, ground: Option<&HeightField>) -> Option<Solid> {
        let shape = entity.shape()?;
        if !shape.solid || entity.character().is_some() || entity.body().is_some() {
            return None;
        }
        // Scaled along the entity's own axes; a round shape, which has one width, takes the
        // middle of the three scales for it, and the y scale for its height.
        let s = entity.scale;
        let [sx, sy, sz] = s.times(shape.size);
        let round = s.middle() * shape.size[0];
        let [px, py, pz] = entity.position;
        let orientation = entity.orientation();
        if shape.kind == ShapeKind::Prism {
            // A prism that stands still is upright (a rigid one is a body, met as the hull
            // of its extrusion is): its walls are met as vertical planes over its outline,
            // scaled along the entity's own axes and turned by its yaw. It reads no size: the
            // height is its own, by the y scale. One on the terrain has its walls down to
            // the ground under their corners ([`gamecraft_world::Shape::bottoms_on`]): its
            // bottom is the lowest of them.
            let bottoms = shape.bottoms_on(entity, ground);
            let lowest = bottoms.iter().flatten().fold(0.0, |low, y| low.min(*y));
            let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
            let rings = shape
                .prism_rings(s)
                .iter()
                .map(|ring| {
                    ring.iter()
                        .map(|&[lx, lz]| {
                            let (wx, wz) = Self::to_world(sin, cos, lx, lz);
                            [px + wx, pz + wz]
                        })
                        .collect()
                })
                .collect();
            let solid = Solid {
                centre: [px, pz],
                bottom: py + lowest,
                top: py + shape.height_m.unwrap_or(0.0) * s.y,
                footprint: Footprint::Prism(Box::new(Prism::new(
                    rings,
                    [px, pz],
                    !shape.base.is_flat(),
                ))),
            };
            return solid.finite().then_some(solid);
        }
        if !orientation.is_upright() {
            return Solid::tipped(entity, orientation, shape.kind, [sx, sy, sz], round);
        }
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
            // Met above, by its rings.
            ShapeKind::Prism => return None,
        };
        let solid = Solid {
            centre: [px, pz],
            bottom: py,
            top: py + height,
            footprint,
        };
        solid.finite().then_some(solid)
    }

    /// The solid of an entity's model: a solid model on an entity that is not a character, one
    /// per part of its collider ([`World::model_parts_placed`]: the asset's bounding box,
    /// each part of its own geometry with the `mesh` collider, or each hull of a `convex`
    /// collider), scaled and turned by the entity.
    pub(crate) fn from_model(world: &World, entity: &Entity) -> Vec<Solid> {
        let solid = entity.model().is_some_and(|m| m.solid)
            && entity.character().is_none()
            && entity.body().is_none();
        let mut out: Vec<Solid> = Vec::new();
        if solid {
            world.model_parts_placed(entity, &mut |part, _| match part {
                ModelPart::Box(b) => {
                    if let Some(s) = Self::from_box(&b) {
                        out.push(s);
                    }
                }
                ModelPart::Hull(hull) => {
                    if let Some(s) = Self::from_hull(&hull) {
                        out.push(s);
                    }
                }
            });
        }
        out
    }

    /// The solid of a convex hull on the world axes ([`gamecraft_world::ConvexHull`]): by its
    /// corners and the triangles between them, as a tipped box is, around the mean of its
    /// outline. `None` when a corner is not finite, a triangle names a corner that does not
    /// exist, or the outline is thinner than a triangle.
    fn from_hull(hull: &ConvexHull) -> Option<Solid> {
        let facets = Facets::of_hull(hull.points(), hull.faces())?;
        let outline = facets.outline()?;
        let mut centre = [0.0, 0.0];
        for point in outline {
            centre[0] += point[0] / outline.len() as f64;
            centre[1] += point[1] / outline.len() as f64;
        }
        let solid = Solid {
            centre,
            bottom: 0.0,
            top: 0.0,
            footprint: Footprint::Convex(Box::new(facets)),
        };
        solid.finite().then_some(solid)
    }

    /// The solid of one collider box: a turned box standing from its bottom to its top.
    fn from_box(b: &ModelBox) -> Option<Solid> {
        let ModelBox {
            center,
            half,
            yaw_deg,
            ..
        } = *b;
        let orientation = b.orientation();
        if !orientation.is_upright() {
            return Solid::tipped_at(center, orientation, half);
        }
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
        solid.finite().then_some(solid)
    }

    /// The solid of a shape on an entity turned by `orientation`, which has a pitch or a
    /// roll: a box by its corners, a cylinder as the box around it is tipped, a sphere as the
    /// ball it stays (its centre turned with the entity). `size` is the shape's size times the
    /// scale along its own axes, `round` its width by the middle scale.
    fn tipped(
        entity: &Entity,
        orientation: Orientation,
        kind: ShapeKind,
        size: [f64; 3],
        round: f64,
    ) -> Option<Solid> {
        if kind == ShapeKind::Sphere {
            // A ball is the same ball wherever its centre is turned.
            let centre = add(entity.position, orientation.turn([0.0, size[1] / 2.0, 0.0]));
            let solid = Solid {
                centre: [centre[0], centre[2]],
                bottom: centre[1] - round / 2.0,
                top: centre[1] + round / 2.0,
                footprint: Footprint::Ball {
                    radius: round / 2.0,
                },
            };
            return solid.finite().then_some(solid);
        }
        // A cylinder is as wide along z as along x.
        let size = if kind == ShapeKind::Cylinder {
            [round, size[1], round]
        } else {
            size
        };
        let corners = Tilted::corners_of(size, orientation, entity.position);
        Tilted::of(corners).map(|tilted| Solid {
            centre: [entity.position[0], entity.position[2]],
            bottom: 0.0,
            top: 0.0,
            footprint: Footprint::Tilted(Box::new(tilted)),
        })
    }

    /// The solid of a collider box of a model on an entity turned by `orientation`, which has
    /// a pitch or a roll: the box by its corners, around `center`.
    fn tipped_at(center: [f64; 3], orientation: Orientation, half: [f64; 3]) -> Option<Solid> {
        let corners = Tilted::corners_around(center, half, orientation);
        Tilted::of(corners).map(|tilted| Solid {
            centre: [center[0], center[2]],
            bottom: 0.0,
            top: 0.0,
            footprint: Footprint::Tilted(Box::new(tilted)),
        })
    }

    /// Whether the solid's numbers are finite.
    fn finite(&self) -> bool {
        self.centre.iter().all(|v| v.is_finite()) && self.bottom.is_finite() && self.top.is_finite()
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
        let inside = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (lx, lz) = Self::to_local(*sin, *cos, dx, dz);
                lx.abs() <= *half_x && lz.abs() <= *half_z
            }
            Footprint::Circle { radius } => dx * dx + dz * dz <= radius * radius,
            Footprint::Ball { .. } => false,
            // Solid between the outline and its holes.
            Footprint::Prism(prism) => prism.contains([x, z]),
            // What stands on a tipped box is its surface right there, not its highest point.
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                return tipped.column([x, z]).map(|(_, top)| top);
            }
        };
        inside.then_some(self.top)
    }

    /// The world x and z of the centre of its footprint.
    pub(crate) fn centre(&self) -> [f64; 2] {
        self.centre
    }

    /// How far this solid reaches from the centre of its footprint, metres: the half diagonal
    /// of a box, the radius of a round solid, the farthest corner of a tipped box's outline.
    /// 0 where that is not a number.
    pub(crate) fn reach(&self) -> f64 {
        let reach = match &self.footprint {
            Footprint::Rect { half_x, half_z, .. } => (half_x * half_x + half_z * half_z).sqrt(),
            Footprint::Circle { radius } | Footprint::Ball { radius } => *radius,
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => tipped
                .outline()
                .into_iter()
                .flatten()
                .map(|p| {
                    let (dx, dz) = (p[0] - self.centre[0], p[1] - self.centre[1]);
                    (dx * dx + dz * dz).sqrt()
                })
                .fold(0.0, f64::max),
            Footprint::Prism(prism) => prism.reach,
        };
        if reach.is_finite() {
            reach.max(0.0)
        } else {
            0.0
        }
    }

    /// Eight points `clearance` metres outside the footprint, world x and z: for a box the
    /// middles of its four sides, then its four corners (pushed out diagonally); for a round
    /// or a tipped solid eight points around its centre at its reach plus the clearance, every
    /// 45 degrees. What a cover query stands a character on around a solid
    /// ([`crate::cover`]).
    pub(crate) fn around(&self, clearance: f64) -> [[f64; 2]; 8] {
        let [cx, cz] = self.centre;
        let local: [(f64, f64); 8] = match &self.footprint {
            Footprint::Rect { half_x, half_z, .. } => {
                let (x, z) = (half_x + clearance, half_z + clearance);
                [
                    (x, 0.0),
                    (0.0, z),
                    (-x, 0.0),
                    (0.0, -z),
                    (x, z),
                    (-x, z),
                    (-x, -z),
                    (x, -z),
                ]
            }
            _ => {
                let r = self.reach() + clearance;
                let d = r * std::f64::consts::FRAC_1_SQRT_2;
                [
                    (r, 0.0),
                    (0.0, r),
                    (-r, 0.0),
                    (0.0, -r),
                    (d, d),
                    (-d, d),
                    (-d, -d),
                    (d, -d),
                ]
            }
        };
        let (sin, cos) = match &self.footprint {
            Footprint::Rect { sin, cos, .. } => (*sin, *cos),
            _ => (0.0, 1.0),
        };
        local.map(|(lx, lz)| {
            let (wx, wz) = Self::to_world(sin, cos, lx, lz);
            [cx + wx, cz + wz]
        })
    }

    /// The bottom and the top of this solid, world metres; `None` for a tipped box, which
    /// is as tall as the box is where one stands.
    pub(crate) fn span(&self) -> Option<(f64, f64)> {
        matches!(
            self.footprint,
            Footprint::Rect { .. }
                | Footprint::Circle { .. }
                | Footprint::Ball { .. }
                | Footprint::Prism { .. }
        )
        .then_some((self.bottom, self.top))
    }

    /// Where a character standing with its feet at `feet` and its head at `head` overlaps
    /// this solid's body: its top is above the feet and its bottom below the head.
    fn spans(&self, feet: f64, head: f64) -> bool {
        self.bottom < head && self.top > feet
    }

    /// Whether a character may stand on this solid: it has a flat top and a footprint.
    pub(crate) fn standable(&self) -> bool {
        matches!(
            self.footprint,
            Footprint::Rect { .. } | Footprint::Circle { .. } | Footprint::Prism { .. }
        )
    }

    /// Where a character's circle (centre `p` as x, z, `radius`) standing with its feet at
    /// `feet` and `height` tall must go to leave this solid's footprint, or `None` when the
    /// solid does not block it: no vertical overlap, a top within [`STEP_HEIGHT_M`] of the
    /// feet (a step, not a wall), or no horizontal overlap. A tipped box is met by its
    /// surface under the circle: where that is a step the circle is not pushed, where it is
    /// a wall it is.
    pub(crate) fn push(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        height: f64,
    ) -> Option<[f64; 2]> {
        let head = feet + height;
        let (bottom, top) = self.contact_column(p)?;
        let overlaps = bottom < head && top > feet;
        let is_wall = top > feet + STEP_HEIGHT_M;
        if !overlaps || !is_wall {
            return None;
        }
        self.footprint_push(p, radius, feet, head)
    }

    fn contact_column(&self, p: [f64; 2]) -> Option<(f64, f64)> {
        match &self.footprint {
            // The box under the circle, or where the circle touches it when its centre
            // is outside the outline.
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                let touching = tipped.nearest(p).0;
                tipped.column(p).or_else(|| tipped.column(touching))
            }
            Footprint::Rect { .. }
            | Footprint::Circle { .. }
            | Footprint::Ball { .. }
            | Footprint::Prism { .. } => Some((self.bottom, self.top)),
        }
    }

    /// The horizontal correction of an actual overlap, including low bodies that
    /// moved into the character after its movement step. The second value is a
    /// reachable ledge height when the character can get clear by stepping up.
    pub(crate) fn body_overlap(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        height: f64,
    ) -> Option<([f64; 2], Option<f64>)> {
        let (bottom, top) = self.contact_column(p)?;
        let head = feet + height;
        if top <= feet + ON_THE_TOP_M || bottom >= head {
            return None;
        }
        let clear = self.footprint_push(p, radius, feet, head)?;
        let step = (feet >= bottom - ON_THE_TOP_M
            && top <= feet + STEP_HEIGHT_M
            && !matches!(self.footprint, Footprint::Ball { .. }))
        .then_some(top);
        Some((clear, step))
    }

    /// Alternative exits when the nearest correction runs into a world boundary.
    /// Each point is just outside one side of the solid's horizontal bounds.
    pub(crate) fn body_exits(&self, p: [f64; 2], radius: f64) -> [[f64; 2]; 4] {
        let [cx, cz] = self.centre;
        let (lo, hi) = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let x = half_x * cos.abs() + half_z * sin.abs();
                let z = half_x * sin.abs() + half_z * cos.abs();
                ([cx - x, cz - z], [cx + x, cz + z])
            }
            Footprint::Circle { radius } | Footprint::Ball { radius } => {
                ([cx - radius, cz - radius], [cx + radius, cz + radius])
            }
            Footprint::Prism(prism) => prism.bounds,
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => tipped
                .hull
                .iter()
                .fold(([cx, cz], [cx, cz]), |([x0, z0], [x1, z1]), &[x, z]| {
                    ([x0.min(x), z0.min(z)], [x1.max(x), z1.max(z)])
                }),
        };
        let [x0, z0] = lo;
        let [x1, z1] = hi;
        let [x, z] = p;
        [
            [x0 - radius, z],
            [x1 + radius, z],
            [x, z0 - radius],
            [x, z1 + radius],
        ]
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
    /// overlaps it, for a character from `feet` to `head` (a ball blocks with its widest
    /// circle between the two, a tipped box by the outline of the box as it lies): `None`
    /// when the circle does not overlap the footprint.
    fn footprint_push(&self, p: [f64; 2], radius: f64, feet: f64, head: f64) -> Option<[f64; 2]> {
        let out = match &self.footprint {
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                tipped.push_out_of(p, radius)?
            }
            Footprint::Prism(prism) => prism.push_out_of(p, radius)?,
            upright => {
                let [cx, cz] = self.centre;
                let [px, pz] = p;
                let (dx, dz) = (px - cx, pz - cz);
                match upright {
                    Footprint::Rect {
                        half_x,
                        half_z,
                        sin,
                        cos,
                    } => {
                        let (lx, lz) = Self::to_local(*sin, *cos, dx, dz);
                        let (nx, nz) = push_from_rect(lx, lz, *half_x, *half_z, radius)?;
                        let (wx, wz) = Self::to_world(*sin, *cos, nx, nz);
                        [cx + wx, cz + wz]
                    }
                    Footprint::Circle { radius: r } => {
                        let (wx, wz) = push_from_circle(dx, dz, r + radius)?;
                        [cx + wx, cz + wz]
                    }
                    Footprint::Ball { radius: r } => {
                        let section = self.ball_section(*r, feet, head)?;
                        let (wx, wz) = push_from_circle(dx, dz, section + radius)?;
                        [cx + wx, cz + wz]
                    }
                    Footprint::Tilted(_) | Footprint::Convex(_) | Footprint::Prism(_) => {
                        return None;
                    }
                }
            }
        };
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// Whether a circle of `radius` at `p` comes within this solid's footprint: as a push
    /// would meet it (a ball by its widest circle, whatever the height).
    pub(crate) fn meets_circle(&self, p: [f64; 2], radius: f64) -> bool {
        let [cx, cz] = self.centre;
        let (dx, dz) = (p[0] - cx, p[1] - cz);
        let (dist, reach) = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (half_x, half_z, sin, cos) = (*half_x, *half_z, *sin, *cos);
                let (lx, lz) = Self::to_local(sin, cos, dx, dz);
                let (ex, ez) = (
                    lx - lx.clamp(-half_x, half_x),
                    lz - lz.clamp(-half_z, half_z),
                );
                ((ex * ex + ez * ez).sqrt(), radius)
            }
            Footprint::Circle { radius: r } | Footprint::Ball { radius: r } => {
                ((dx * dx + dz * dz).sqrt(), *r + radius)
            }
            // A tipped box is met as a push would meet it: by its outline on the ground.
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                return tipped.push_out_of(p, radius).is_some();
            }
            Footprint::Prism(prism) => return prism.meets(p, radius),
        };
        dist.is_finite() && dist <= reach
    }

    /// Where the line from `from` (x, z) along the horizontal unit direction `dir` (x, z)
    /// enters and leaves this solid's footprint grown by `radius` (a circle of that radius
    /// slid along the line): the distances from `from`, negative when it starts inside. The
    /// entry is at most the exit, and the exit is ahead (`from` is not past it all). `None`
    /// for a tipped box or a ball, a line that misses, or one that starts past it. A prism by
    /// samples along the line within the box around it, the entry and the exit placed by
    /// halving the stretch between the last sample outside and the first inside.
    pub(crate) fn along(&self, from: [f64; 2], dir: [f64; 2], radius: f64) -> Option<(f64, f64)> {
        if let Footprint::Prism(prism) = &self.footprint {
            return prism.along(from, dir, radius);
        }
        let [cx, cz] = self.centre;
        let (ox, oz) = (from[0] - cx, from[1] - cz);
        let (near, far) = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (lx, lz) = Self::to_local(*sin, *cos, ox, oz);
                let (dx, dz) = Self::to_local(*sin, *cos, dir[0], dir[1]);
                let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
                for (o, d, half) in [(lx, dx, *half_x + radius), (lz, dz, *half_z + radius)] {
                    if d.abs() <= 1e-12 {
                        // Parallel to these two sides: inside their strip or a miss.
                        if o.abs() > half {
                            return None;
                        }
                        continue;
                    }
                    let (a, b) = ((-half - o) / d, (half - o) / d);
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                }
                (near, far)
            }
            Footprint::Circle { radius: r } => {
                let reach = *r + radius;
                let b = 2.0 * (ox * dir[0] + oz * dir[1]);
                let c = ox * ox + oz * oz - reach * reach;
                let disc = b * b - 4.0 * c;
                if disc.is_nan() || disc < 0.0 {
                    return None;
                }
                let root = disc.sqrt();
                ((-b - root) / 2.0, (-b + root) / 2.0)
            }
            Footprint::Ball { .. }
            | Footprint::Tilted(_)
            | Footprint::Convex(_)
            | Footprint::Prism(_) => return None,
        };
        let hit = near.is_finite() && far.is_finite() && near <= far && far > 0.0;
        hit.then_some((near, far))
    }

    /// Whether a head at `eye` (x, z), `eye_y` up, would be inside this solid or within
    /// `radius` of it: the solid spans that height, give or take the radius, and its
    /// footprint comes that close to the eye (a tipped box by the box under the eye, or
    /// under the nearest point of its outline). What stops a lean and a rise
    /// ([`crate::stance::EYE_CLEARANCE_M`]).
    pub(crate) fn head_blocked(&self, eye: [f64; 2], eye_y: f64, radius: f64) -> bool {
        let spans = |low: f64, high: f64| low < eye_y + radius && high > eye_y - radius;
        match &self.footprint {
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                if tipped.push_out_of(eye, radius).is_none() {
                    return false;
                }
                let over = match tipped.outline() {
                    Some(hull) if inside(hull, eye) => eye,
                    _ => tipped.nearest(eye).0,
                };
                tipped
                    .column(over)
                    .is_some_and(|(low, high)| spans(low, high))
            }
            Footprint::Rect { .. }
            | Footprint::Circle { .. }
            | Footprint::Ball { .. }
            | Footprint::Prism { .. } => {
                spans(self.bottom, self.top) && self.meets_circle(eye, radius)
            }
        }
    }

    /// Whether this solid is a ceiling over a character whose circle (`p`, `radius`) it
    /// comes within: its whole body lies at or above `head_y`, the top of the character's
    /// collider as it stands. The collider's own look stops a rise under it (the head within
    /// a centimetre of it, the eye lower still), so the eye's look leaves it be. A tipped
    /// box is never one.
    pub(crate) fn over(&self, p: [f64; 2], radius: f64, head_y: f64) -> bool {
        self.bottom.is_finite()
            && matches!(
                self.footprint,
                Footprint::Rect { .. }
                    | Footprint::Circle { .. }
                    | Footprint::Ball { .. }
                    | Footprint::Prism { .. }
            )
            && self.bottom >= head_y
            && self.meets_circle(p, radius)
    }

    /// The bottom of this solid when it is a ceiling to a character whose circle (`p`,
    /// `radius`) it comes within, whose feet are at `feet`, whose body is `now` tall and is
    /// rising to `wanted` tall: a solid that blocks (not a step), whose bottom is at or above
    /// the head as it is (within [`CEILING_TOLERANCE_M`], so it keeps counting once the head
    /// stopped just under it) and below the head as it would be. `None` when it is no ceiling
    /// to that rise.
    pub(crate) fn ceiling(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        now: f64,
        wanted: f64,
    ) -> Option<f64> {
        if let Footprint::Tilted(tipped) | Footprint::Convex(tipped) = &self.footprint {
            return tipped.ceiling(p, radius, feet, now, wanted);
        }
        if self.top <= feet + STEP_HEIGHT_M || self.bottom >= feet + wanted {
            return None;
        }
        if self.bottom < feet + now - CEILING_TOLERANCE_M {
            return None;
        }
        self.meets_circle(p, radius).then_some(self.bottom)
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

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

impl Tilted {
    /// The corners, in the world, of a box of full `size` standing on `position` (its base in
    /// the centre), turned by `orientation`.
    fn corners_of(size: [f64; 3], orientation: Orientation, position: [f64; 3]) -> [[f64; 3]; 8] {
        let mut corners = [[0.0; 3]; 8];
        for (i, corner) in corners.iter_mut().enumerate() {
            let sign = |bit: usize| if i & bit == 0 { -0.5 } else { 0.5 };
            let local = [
                sign(1) * size[0],
                if i & 2 == 0 { 0.0 } else { size[1] },
                sign(4) * size[2],
            ];
            *corner = add(position, orientation.turn(local));
        }
        corners
    }

    /// The corners of a box of half extents `half` centred on `center`, turned by
    /// `orientation`.
    fn corners_around(center: [f64; 3], half: [f64; 3], orientation: Orientation) -> [[f64; 3]; 8] {
        let mut corners = [[0.0; 3]; 8];
        for (i, corner) in corners.iter_mut().enumerate() {
            let sign = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
            let local = [sign(1) * half[0], sign(2) * half[1], sign(4) * half[2]];
            *corner = add(center, orientation.turn(local));
        }
        corners
    }

    /// The tipped box of `corners` on the ground plane: its triangles are the six faces
    /// each cut in two, in the order of [`FACES`]. `None` when a corner is not finite.
    fn of(corners: [[f64; 3]; 8]) -> Option<Tilted> {
        let mut faces = Vec::with_capacity(2 * FACES.len());
        for face in &FACES {
            faces.push([face[0] as u32, face[1] as u32, face[2] as u32]);
            faces.push([face[0] as u32, face[2] as u32, face[3] as u32]);
        }
        Facets::of_hull(&corners, &faces)
    }

    /// The solid of `points` joined by the triangles `faces`, each facing out of it; `None`
    /// when a point is not finite or a triangle names a point that does not exist.
    fn of_hull(points: &[[f64; 3]], faces: &[[u32; 3]]) -> Option<Facets> {
        let finite = points.iter().flatten().all(|v| v.is_finite())
            && faces
                .iter()
                .flatten()
                .all(|vertex| (*vertex as usize) < points.len());
        if !finite {
            return None;
        }
        Some(Facets {
            points: points.to_vec(),
            faces: faces.to_vec(),
            hull: hull(points),
        })
    }

    /// The lowest and the highest point of the solid over ground point `p`: `None` outside its
    /// outline. Found over the triangles of its faces that are not vertical: the plane of
    /// each at `p`, where `p` lies within the triangle; kept within the corners' own range,
    /// since a face that is nearly vertical gives a plane height far outside it for a point
    /// a rounding off its sliver.
    fn column(&self, p: [f64; 2]) -> Option<(f64, f64)> {
        let hull = self.outline()?;
        if !inside(hull, p) {
            return None;
        }
        let ys = self.points.iter().map(|c| c[1]);
        let (low, high) = (
            ys.clone().fold(f64::INFINITY, f64::min),
            ys.fold(f64::NEG_INFINITY, f64::max),
        );
        let mut column: Option<(f64, f64)> = None;
        {
            for triangle in &self.faces {
                let (Some(a), Some(b), Some(c)) = (
                    self.points.get(triangle[0] as usize).copied(),
                    self.points.get(triangle[1] as usize).copied(),
                    self.points.get(triangle[2] as usize).copied(),
                ) else {
                    continue;
                };
                let (ab, ac) = (sub3(b, a), sub3(c, a));
                // The normal of the plane.
                let n = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                // A vertical plane shows nothing from above.
                if n[1] == 0.0 || !inside(&[[a[0], a[2]], [b[0], b[2]], [c[0], c[2]]], p) {
                    continue;
                }
                let y = a[1] - (n[0] * (p[0] - a[0]) + n[2] * (p[1] - a[2])) / n[1];
                let y = y.clamp(low, high);
                if y.is_finite() {
                    column = Some(match column {
                        Some((lo, hi)) => (lo.min(y), hi.max(y)),
                        None => (y, y),
                    });
                }
            }
        }
        column
    }

    /// The outline of the box on the ground plane: `None` when it is thinner than a
    /// triangle (a box of a size of 0 seen edge-on).
    fn outline(&self) -> Option<&[[f64; 2]]> {
        (self.hull.len() >= 3).then_some(self.hull.as_slice())
    }

    /// The point of the outline nearest to `p`: `(point, whether p is inside, the outward
    /// direction of the nearest edge)`. A point outside gets the nearest point of the
    /// outline and that edge's outward direction, a point inside the same, to leave by.
    fn nearest(&self, p: [f64; 2]) -> ([f64; 2], bool, (f64, f64)) {
        let Some(hull) = self.outline() else {
            return (p, false, (1.0, 0.0));
        };
        let inside = inside(hull, p);
        let mut best: Option<(f64, [f64; 2], (f64, f64))> = None;
        for (i, &a) in hull.iter().enumerate() {
            let Some(&b) = hull.get((i + 1) % hull.len()) else {
                continue;
            };
            let q = closest_on_segment(a, b, p);
            let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
            let d = dx * dx + dz * dz;
            if best.as_ref().is_none_or(|(bd, _, _)| d < *bd) {
                // The outward normal of the edge a -> b of a counter-clockwise outline.
                let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
                let length = (ex * ex + ez * ez).sqrt();
                let outward = if length > 0.0 {
                    (ez / length, -ex / length)
                } else {
                    (1.0, 0.0)
                };
                best = Some((d, q, outward));
            }
        }
        best.map_or((p, inside, (1.0, 0.0)), |(_, q, outward)| {
            (q, inside, outward)
        })
    }

    /// The bottom of the box over the circle of `radius` at `p` when it is a ceiling to a
    /// rise of a body at `feet`, now `now` tall, to `wanted` tall, as [`Solid::ceiling`] says of
    /// an upright solid: the column of the box over the circle's centre, or over the nearest
    /// point of its outline when the centre is outside it. A wall (the column from the feet
    /// up by more than a step) is no ceiling, nor is what the head as it is already touches.
    fn ceiling(&self, p: [f64; 2], radius: f64, feet: f64, now: f64, wanted: f64) -> Option<f64> {
        self.push_out_of(p, radius)?;
        let q = if inside(self.outline()?, p) {
            p
        } else {
            self.nearest(p).0
        };
        let (low, high) = self.column(q)?;
        (high > feet + STEP_HEIGHT_M
            && low >= feet + now - CEILING_TOLERANCE_M
            && low < feet + wanted)
            .then_some(low)
    }

    /// Where a character's circle of `radius` centred at `p` must go to leave the outline:
    /// `None` when its centre is outside and too far to touch it.
    fn push_out_of(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        let (q, inside, outward) = self.nearest(p);
        let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
        let d = (dx * dx + dz * dz).sqrt();
        if !inside && d >= radius {
            return None;
        }
        // From outside, away from the nearest point; from inside, towards it and on; on the
        // outline itself, straight out of the nearest edge.
        let (nx, nz) = if d < MIN_PUSH_DISTANCE_M {
            outward
        } else {
            let k = if inside { -1.0 / d } else { 1.0 / d };
            (dx * k, dz * k)
        };
        let out = [q[0] + nx * radius, q[1] + nz * radius];
        out.iter().all(|v| v.is_finite()).then_some(out)
    }
}

impl Prism {
    /// The prism of world `rings` whose footprint is centred on `centre` (the entity's
    /// position): its box around them, its reach, and whether it is one on the terrain.
    fn new(rings: Vec<Vec<[f64; 2]>>, centre: [f64; 2], on_the_ground: bool) -> Prism {
        let mut bounds: Option<([f64; 2], [f64; 2])> = None;
        let mut reach = 0.0f64;
        for p in rings.iter().flatten() {
            if !p.iter().all(|v| v.is_finite()) {
                continue;
            }
            bounds = Some(match bounds {
                Some((lo, hi)) => (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                ),
                None => (*p, *p),
            });
            let (dx, dz) = (p[0] - centre[0], p[1] - centre[1]);
            reach = reach.max((dx * dx + dz * dz).sqrt());
        }
        Prism {
            rings,
            bounds: bounds.unwrap_or((centre, centre)),
            reach,
            on_the_ground,
        }
    }

    /// Whether world `p` lies in the solid: within the outline and outside every hole.
    fn contains(&self, p: [f64; 2]) -> bool {
        contains(&self.rings, p)
    }

    /// Whether the circle of `radius` at `p` comes within the footprint: its centre in the
    /// solid, or within the radius of a wall. The box around the rings, grown by the radius,
    /// ends most questions at once.
    fn meets(&self, p: [f64; 2], radius: f64) -> bool {
        let (lo, hi) = self.bounds;
        if p.iter().any(|v| !v.is_finite())
            || p[0] < lo[0] - radius
            || p[0] > hi[0] + radius
            || p[1] < lo[1] - radius
            || p[1] > hi[1] + radius
        {
            return false;
        }
        self.contains(p)
            || nearest_edge(&self.rings, p).is_some_and(|(_, d2, _)| d2 <= radius * radius)
    }

    /// Where a character's circle of `radius` centred at `p` must go to leave the prism:
    /// from outside, away from the nearest point of a wall up to the radius; from inside, to
    /// that point and on by the radius (into a courtyard when the nearest wall is a hole's).
    /// A corner takes a push a wall: off one, the circle still overlaps the other, so the
    /// push is taken again, at most [`PRISM_PUSH_PASSES`] times. `None` when the circle is
    /// clear of it.
    fn push_out_of(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        let mut at = p;
        let mut pushed = false;
        for _ in 0..PRISM_PUSH_PASSES {
            let Some(next) = self.push_once(at, radius) else {
                break;
            };
            if next == at {
                break;
            }
            at = next;
            pushed = true;
        }
        pushed.then_some(at)
    }

    /// One push of the circle at `p`, off the nearest wall ([`Prism::push_out_of`]).
    fn push_once(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        let inside = self.contains(p);
        let (q, _, outward) = nearest_edge(&self.rings, p)?;
        let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
        let d = (dx * dx + dz * dz).sqrt();
        if !inside && (d.is_nan() || d >= radius) {
            return None;
        }
        // From outside, away from the nearest point; from inside, towards it and on; on a
        // wall itself, straight out of it.
        let [nx, nz] = if d < MIN_PUSH_DISTANCE_M {
            outward
        } else {
            let k = if inside { -1.0 / d } else { 1.0 / d };
            [dx * k, dz * k]
        };
        let out = [q[0] + nx * radius, q[1] + nz * radius];
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// [`Solid::along`] for the prism: the stretch of the line within the box around the
    /// rings grown by `radius` is walked in steps of at most [`ALONG_STEP_M`], the radius
    /// over two, whatever is smaller; the entry and the exit are placed where the circle
    /// first meets a wall and last does, each halved down [`ALONG_BISECTIONS`] times. A
    /// stretch that begins behind `from` has its entry found backwards from there.
    fn along(&self, from: [f64; 2], dir: [f64; 2], radius: f64) -> Option<(f64, f64)> {
        let ([lox, loz], [hix, hiz]) = self.bounds;
        let mut near = f64::NEG_INFINITY;
        let mut far = f64::INFINITY;
        for (o, d, low, high) in [
            (from[0], dir[0], lox - radius, hix + radius),
            (from[1], dir[1], loz - radius, hiz + radius),
        ] {
            if d.abs() <= 1e-12 {
                // Along this axis the line stays within the strip or misses for good.
                if !(low <= o && o <= high) {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - o) / d, (high - o) / d);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        // A line without a direction, a miss, or one that starts past it all.
        if !(near.is_finite() && far.is_finite() && near <= far) || far <= 0.0 {
            return None;
        }
        let at = |s: f64| [from[0] + dir[0] * s, from[1] + dir[1] * s];
        let meets = |s: f64| self.meets(at(s), radius);
        let step = ALONG_STEP_M.min(radius / 2.0).max(1e-3);
        let place = |mut outside: f64, mut inside: f64| {
            for _ in 0..ALONG_BISECTIONS {
                let middle = outside + (inside - outside) / 2.0;
                if meets(middle) {
                    inside = middle;
                } else {
                    outside = middle;
                }
            }
            inside
        };
        // The entry: from the start of the stretch forwards, or backwards when `from` is in.
        let mut entry = near.max(0.0);
        if meets(entry) {
            if entry > near {
                let mut s = entry;
                while s - step > near && meets(s - step) {
                    s -= step;
                }
                entry = if s - step <= near {
                    near
                } else {
                    place(s - step, s)
                };
            }
        } else {
            let mut s = entry;
            while s + step < far && !meets(s + step) {
                s += step;
            }
            // A graze shorter than a step may be stepped over; what lasts to the end is found.
            if s + step >= far {
                return meets(far).then(|| (place(s, far), far));
            }
            entry = place(s, s + step);
        }
        // The exit: from the entry forwards to the last sample that meets.
        let mut s = entry.max(0.0);
        while s + step < far && meets(s + step) {
            s += step;
        }
        let exit = if s + step >= far {
            if meets(far) { far } else { place(far, s) }
        } else {
            place(s + step, s)
        };
        Some((entry, exit))
    }
}

/// The six faces of a box by the corners of [`Tilted::corners_of`] (bit 1 of a corner's
/// index says +x, bit 2 +y, bit 4 +z), each the four corners round the face.
const FACES: [[usize; 4]; 6] = [
    [0, 2, 6, 4],
    [1, 3, 7, 5],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 1, 3, 2],
    [4, 5, 7, 6],
];

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The turning from `o` to `a` to `b` on the ground plane, by its sign: positive when `b`
/// lies to the left of the line `o` to `a`.
fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Whether `p` is inside the convex outline `hull` or on it, whatever its winding. A point
/// within a rounding's width outside counts as on it (a point put on the outline by
/// [`closest_on_segment`] is a rounding off it).
fn inside(hull: &[[f64; 2]], p: [f64; 2]) -> bool {
    let n = hull.len();
    let far = hull
        .iter()
        .fold(1.0f64, |far, q| far.max(q[0].abs()).max(q[1].abs()))
        .max(p[0].abs())
        .max(p[1].abs());
    let tolerance = 1e-12 * far * far;
    let mut positive = false;
    let mut negative = false;
    for (i, &a) in hull.iter().enumerate() {
        let c = match hull.get((i + 1) % n) {
            Some(&b) => cross(a, b, p),
            None => continue,
        };
        positive = positive || c > tolerance;
        negative = negative || c < -tolerance;
    }
    !(positive && negative)
}

/// The point of the segment `a` to `b` nearest to `p`.
fn closest_on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let (abx, abz) = (b[0] - a[0], b[1] - a[1]);
    let length_sq = abx * abx + abz * abz;
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return a;
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * abz) / length_sq).clamp(0.0, 1.0);
    [a[0] + abx * t, a[1] + abz * t]
}

/// The last two points of `hull`.
fn last_two(hull: &[[f64; 2]]) -> Option<([f64; 2], [f64; 2])> {
    match hull {
        [.., a, b] => Some((*a, *b)),
        _ => None,
    }
}

/// The outline of the corners' points on the ground plane: the convex hull, counter-clockwise,
/// without points that lie on an edge of it.
fn hull(corners: &[[f64; 3]]) -> Vec<[f64; 2]> {
    let mut points: Vec<[f64; 2]> = corners.iter().map(|c| [c[0], c[2]]).collect();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &points {
        // The last two points do not turn left (or turn back): the middle one is no corner.
        while last_two(&lower).is_some_and(|(a, b)| cross(a, b, p) <= 0.0) {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in points.iter().rev() {
        while last_two(&upper).is_some_and(|(a, b)| cross(a, b, p) <= 0.0) {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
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
    fn a_box_tipped_by_the_quarter_turns_of_its_corners() {
        // A slab 2 x 4 x 1 (x, y, z) on the origin, pitched 90 degrees: it lies along +Z,
        // from y = -0.5 to 0.5.
        let size = [2.0, 4.0, 1.0];
        let corners = Tilted::corners_of(
            size,
            Orientation {
                yaw_deg: 0.0,
                pitch_deg: 90.0,
                roll_deg: 0.0,
            },
            [0.0; 3],
        );
        let tipped = Tilted::of(corners).unwrap();
        let xs: Vec<f64> = corners.iter().map(|c| c[0]).collect();
        let ys: Vec<f64> = corners.iter().map(|c| c[1]).collect();
        let zs: Vec<f64> = corners.iter().map(|c| c[2]).collect();
        assert!(xs.iter().all(|x| x.abs() == 1.0));
        assert!((ys.iter().cloned().fold(f64::MAX, f64::min) + 0.5).abs() < 1e-12);
        assert!((ys.iter().cloned().fold(f64::MIN, f64::max) - 0.5).abs() < 1e-12);
        assert!((zs.iter().cloned().fold(f64::MIN, f64::max) - 4.0).abs() < 1e-12);
        assert_eq!(tipped.hull.len(), 4, "{:?}", tipped.hull);
        // Over a point of its outline the column is the box there; outside it is nothing.
        let (lo, hi) = tipped.column([0.3, 2.0]).unwrap();
        assert!((lo + 0.5).abs() < 1e-9 && (hi - 0.5).abs() < 1e-9);
        assert_eq!(tipped.column([0.3, 4.5]), None);
        assert_eq!(tipped.column([1.5, 2.0]), None);
        // A circle is pushed out of the outline, to its radius from the nearest point.
        let p = tipped.push_out_of([0.0, 4.1], 0.3).unwrap();
        assert!((p[1] - 4.3).abs() < 1e-9 && p[0].abs() < 1e-9, "{p:?}");
        assert_eq!(tipped.push_out_of([0.0, 5.0], 0.3), None);
        let p = tipped.push_out_of([1.05, 2.0], 0.3).unwrap();
        assert!((p[0] - 1.3).abs() < 1e-9, "{p:?}");
        // From inside, out of the nearest side.
        let p = tipped.push_out_of([0.9, 2.0], 0.3).unwrap();
        assert!((p[0] - 1.3).abs() < 1e-9, "{p:?}");
        let p = tipped.push_out_of([0.0, 0.1], 0.3).unwrap();
        assert!((p[1] + 0.3).abs() < 1e-9, "{p:?}");
        // Rolled 45 degrees it leans; its outline reaches x = -4.5 on a crate 4 high.
        let corners = Tilted::corners_of(
            [1.0, 4.0, 1.0],
            Orientation {
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                roll_deg: 45.0,
            },
            [0.0; 3],
        );
        let tipped = Tilted::of(corners).unwrap();
        // A roll alone leans it in one plane: a rectangle, four corners.
        assert_eq!(tipped.hull.len(), 4, "{:?}", tipped.hull);
        let min_x = tipped.hull.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!((min_x + 4.5 * 0.5f64.sqrt()).abs() < 1e-9, "{min_x}");
        // Over a line across the leaning crate (x = -1.5) the box runs from where the line
        // enters its west face to where it leaves its east face: 1.5 - sqrt(2)/2 to
        // 1.5 + sqrt(2)/2 up; near its foot (x = 0.3) only a hand's height is above it.
        let (lo, hi) = tipped.column([-1.5, 0.0]).unwrap();
        assert!(
            (lo - (1.5 - 0.5f64.sqrt())).abs() < 1e-9 && (hi - (1.5 + 0.5f64.sqrt())).abs() < 1e-9,
            "{lo} {hi}"
        );
        let (_, hi) = tipped.column([0.3, 0.0]).unwrap();
        assert!(hi < 0.6, "{hi}");
        // Tipped both ways, its outline is the hexagon all three edges show.
        let corners = Tilted::corners_of(
            [1.0, 4.0, 1.0],
            Orientation {
                yaw_deg: 30.0,
                pitch_deg: 45.0,
                roll_deg: 45.0,
            },
            [2.0, 1.0, -3.0],
        );
        let tipped = Tilted::of(corners).unwrap();
        assert_eq!(tipped.hull.len(), 6, "{:?}", tipped.hull);
        let projected: Vec<[f64; 2]> = corners.iter().map(|c| [c[0], c[2]]).collect();
        for p in &tipped.hull {
            assert!(projected.contains(p), "{p:?} is a corner");
        }
        // The base is on (2, 1, -3): nothing of the box is below that corner, and the
        // column through it leaves the box through a side.
        let (lo, hi) = tipped.column([2.0, -3.0]).unwrap();
        assert!((lo - 1.0).abs() < 1e-9 && hi > lo + 0.5, "{lo} {hi}");
    }

    #[test]
    fn a_ceiling_is_what_the_head_would_hit_rising() {
        let slab = Solid::from_box(&ModelBox {
            center: [0.0, 1.5, 0.0],
            half: [2.0, 0.1, 2.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap();
        // Lying under it (0.36 tall), rising to standing (1.8): the ceiling is its bottom.
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), Some(1.4));
        // The head just under it, or a centimetre into it: still the ceiling.
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 1.399, 1.8), Some(1.4));
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 1.405, 1.8), Some(1.4));
        // Raising to less than its bottom, beside it, or through it: no ceiling.
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.4), None);
        assert_eq!(slab.ceiling([2.5, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 1.5, 1.8), None);
        // The circle's edge under the slab counts.
        assert_eq!(slab.ceiling([2.2, 0.0], 0.3, 0.0, 0.36, 1.8), Some(1.4));
        // A wall from the ground up is not a ceiling: the push sees to it.
        let wall = Solid::from_box(&ModelBox {
            center: [0.0, 1.25, 0.0],
            half: [2.0, 1.25, 0.1],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap();
        assert_eq!(wall.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        // A step is none either.
        let step = Solid::from_box(&ModelBox {
            center: [0.0, 0.15, 0.0],
            half: [2.0, 0.15, 2.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap();
        assert_eq!(step.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        // The same slab tipped by a quarter turn about its own x lies as flat as before, 4 by
        // 4 m and 0.2 m thick: a ceiling over its outline, of a circle whose centre is off it
        // but touches it (the column over the nearest point of the outline), and of none that
        // is further away than its radius.
        let tipped = Solid::from_box(&ModelBox {
            center: [0.0, 1.5, 0.0],
            half: [2.0, 2.0, 0.1],
            yaw_deg: 0.0,
            pitch_deg: 90.0,
            roll_deg: 0.0,
        })
        .unwrap();
        assert!(matches!(tipped.footprint, Footprint::Tilted(_)));
        let close = |a: Option<f64>, b: f64| a.is_some_and(|x| (x - b).abs() < 1e-9);
        assert!(close(tipped.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), 1.4));
        assert!(close(tipped.ceiling([2.2, 0.0], 0.3, 0.0, 0.36, 1.8), 1.4));
        assert_eq!(tipped.ceiling([2.4, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        assert_eq!(tipped.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.4), None);
        // On edge (a quarter turn about z: 0.2 m wide and 4 m tall) it is a wall, not a ceiling.
        let edge = Solid::from_box(&ModelBox {
            center: [0.0, 1.5, 0.0],
            half: [2.0, 2.0, 0.1],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 90.0,
        })
        .unwrap();
        assert_eq!(edge.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), None);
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
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap()
    }

    /// The solid of an L-shaped prism 3 m high standing on the origin: its long arm along x
    /// from z = 0 to 2, its short one along z from x = 0 to 2, its missing quadrant at
    /// x > 2 and z > 2; `yaw` turns it about its `at`.
    fn ell_solid(at: [f64; 3], yaw: f64) -> Solid {
        let mut world = gamecraft_world::World::new("prism", 7);
        let id = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "ell".to_owned(),
                position: at,
                rotation_y_deg: yaw,
                components: vec![gamecraft_world::Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Prism,
                    solid: true,
                    height_m: Some(3.0),
                    outline: vec![
                        [0.0, 0.0],
                        [4.0, 0.0],
                        [4.0, 2.0],
                        [2.0, 2.0],
                        [2.0, 4.0],
                        [0.0, 4.0],
                    ],
                    ..gamecraft_world::Shape::default()
                })],
                ..gamecraft_world::EntityDraft::default()
            })
            .expect("a prism the document takes");
        Solid::from_entity(world.entity(id).expect("added"), None).expect("a solid prism")
    }

    #[test]
    fn a_prism_is_met_by_its_rings_not_by_the_box_around_them() {
        let ell = ell_solid([0.0; 3], 0.0);
        assert_eq!(ell.span(), Some((0.0, 3.0)));
        assert!(ell.standable());
        assert!(ell.meets_circle([1.0, 1.0], 0.3), "in the long arm");
        // The missing quadrant of the box around the prism meets nothing.
        assert!(!ell.meets_circle([3.5, 3.5], 0.3), "{ell:?}");
        assert!(
            ell.meets_circle([3.0, 2.1], 0.3),
            "within the radius of a wall"
        );
        assert!(!ell.meets_circle([3.0, 2.4], 0.3));
        assert!(!ell.meets_circle([f64::NAN, 1.0], 0.3));
        // The roof is where the rings are, the ground is not.
        assert_eq!(ell.support_top(1.0, 1.0), Some(3.0));
        assert_eq!(ell.support_top(3.5, 3.5), None);
        assert_eq!(ell.support_top(1.0, 3.5), Some(3.0), "the short arm");
    }

    #[test]
    fn a_circle_is_pushed_out_of_a_prism_to_its_walls_and_its_inner_corner() {
        let ell = ell_solid([0.0; 3], 0.0);
        // Into the long arm's south wall: out to the radius.
        assert_eq!(ell.push([3.0, 0.1], 0.3, 0.0, 1.7), Some([3.0, -0.3]));
        // Into the wall of the missing quadrant.
        assert_eq!(ell.push([3.0, 2.1], 0.3, 0.0, 1.7), Some([3.0, 2.3]));
        // Round the inner corner: off both walls about the corner.
        let [x, z] = ell.push([2.1, 2.1], 0.3, 0.0, 1.7).expect("pushed");
        assert!((x - 2.3).abs() < 1e-9 && (z - 2.3).abs() < 1e-9, "{x} {z}");
        // From inside: out through the nearest wall.
        assert_eq!(ell.push([1.0, 0.2], 0.3, 0.0, 1.7), Some([1.0, -0.3]));
        assert_eq!(ell.push([1.0, 3.8], 0.3, 0.0, 1.7), Some([1.0, 4.3]));
        // A low prism is a step, not a wall; clear of it, nothing.
        let mut low = ell_solid([0.0; 3], 0.0);
        low.top = 0.2;
        assert_eq!(low.push([2.0, 1.9], 0.3, 0.0, 1.7), None);
        assert_eq!(ell.push([3.5, 3.5], 0.3, 0.0, 1.7), None);
        // Turned by a quarter: the long arm now lies along z, west of `at`.
        let turned = ell_solid([10.0, 0.0, -5.0], 90.0);
        assert!(turned.meets_circle([11.0, -7.0], 0.0), "the long arm");
        assert!(
            !turned.meets_circle([13.0, -8.0], 0.0),
            "the missing quadrant"
        );
        assert!(turned.meets_circle([13.0, -6.0], 0.0), "the short arm");
        assert_eq!(turned.push([11.0, -5.1], 0.3, 0.0, 1.7), Some([11.0, -4.7]));
    }

    #[test]
    fn a_line_along_a_prism_is_met_where_its_rings_are() {
        let ell = ell_solid([0.0; 3], 0.0);
        // East along z = 1 from x = -5: in at x = -0.3, out at x = 4.3 (the radius counted).
        let (near, far) = ell
            .along([-5.0, 1.0], [1.0, 0.0], 0.3)
            .expect("through the long arm");
        assert!(
            (near - 4.7).abs() < 1e-6 && (far - 9.3).abs() < 1e-6,
            "{near} {far}"
        );
        // Along z = 3: the long arm is not there; the short one ends at x = 2.
        let (near, far) = ell
            .along([-5.0, 3.0], [1.0, 0.0], 0.3)
            .expect("through the short arm");
        assert!(
            (near - 4.7).abs() < 1e-6 && (far - 7.3).abs() < 1e-6,
            "{near} {far}"
        );
        // South over the missing quadrant, on into the long arm: in at z = 2, out at z = 0.
        let (near, far) = ell
            .along([3.5, 10.0], [0.0, -1.0], 0.0)
            .expect("over the missing quadrant into the arm");
        assert!(
            (near - 8.0).abs() < 1e-5 && (far - 10.0).abs() < 1e-5,
            "{near} {far}"
        );
        // East through the missing quadrant: nothing.
        assert_eq!(ell.along([3.0, 3.5], [1.0, 0.0], 0.0), None);
        // From inside, negative to the wall it leaves through.
        // The entry 3.3 m behind, the exit 1.3 m ahead.
        let (near, far) = ell
            .along([1.0, 1.0], [-1.0, 0.0], 0.3)
            .expect("from inside");
        assert!(
            (near - (-3.3)).abs() < 1e-5 && (far - 1.3).abs() < 1e-5,
            "{near} {far}"
        );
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
