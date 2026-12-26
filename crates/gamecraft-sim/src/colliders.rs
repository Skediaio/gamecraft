//! Colliders from shapes and models: what the physics makes of an entity
//! (`docs/design/physics.md`, *Colliders from shapes and models*).
//!
//! A `shape` component is a cuboid, a cylinder or a ball, sized by `size * scale` and turned
//! by the entity's yaw, pitch and roll; a round shape is as wide along z as along x, as the
//! solids the characters meet are. A `model` is its asset's bounding box, scaled the same
//! way, and the collider of each of its attachments that declares one, where the attachment
//! lands ([`World::model_boxes`]): the root's collision is the union of its own and its
//! attachments', whatever its own collider is (a box, the parts of its mesh, the hulls of a
//! `convex` collider, or what `auto` resolves to). A solid shape or model without a `body`
//! component is a fixed collider; an entity with a `body` is a dynamic body: its shape's, or
//! without a shape its model's box (or, for a `convex` collider with one hull for it, that
//! hull: [`Shape::Convex`]; for a `decomposed` collider with its parts made, one collider per
//! part: [`Shape::Decomposed`]), with the attachments' colliders mounted on it ([`Mounted`]),
//! their mass its mass. A prism that stands still is met as the triangles of its surface are
//! ([`Fixed::Prism`]), its walls taken down to the ground for one on the terrain; a rigid
//! prism (a convex outline, no holes) is the hull of its extrusion, as a model's one hull is;
//! the hulls of a `convex` collider are met as the convex polyhedra they are
//! ([`Fixed::Hulls`]), and the triangles of a `trimesh` collider as a fixed triangle mesh is
//! ([`Fixed::Meshes`]).

use crate::SimError;
use crate::physics::{Material, Mounted, Physics, Pose, Shape};
use gamecraft_world::{
    Attachment, ConvexHull, Entity, EntityId, HeightField, ModelPart, ShapeCollider, TriMesh, World,
};
use std::sync::Arc;

/// Coulomb friction of a fixed collider (a solid shape, a solid model's boxes): the physics
/// library's own default, as the ground of the physics spike.
pub(crate) const FIXED_FRICTION: f64 = 0.5;

/// What the dynamic body of an entity is built from.
pub(crate) struct BodySpec {
    /// The entity's pose: the body's own frame, standing on the entity's base.
    pub pose: Pose,
    /// Its collider.
    pub shape: Shape,
    /// Where the collider's centre sits in the body's frame: above the base.
    pub at: [f64; 3],
    /// Its mass, kilograms.
    pub mass_kg: f64,
    /// How its surface grips and bounces.
    pub material: Material,
    /// The colliders of the model's attachments that declare one, in the body's frame, in the
    /// order the file lists the attachments: mounted on the body. Nothing for a `shape`, and
    /// for a model without such an attachment.
    pub mounted: Vec<Mounted>,
    /// How far its centre of mass lies from where its colliders put it, metres along the
    /// body's own axes: the component's `centre_of_mass_offset_m`.
    pub centre_of_mass_offset_m: [f64; 3],
}

/// What a solid entity is as fixed colliders.
pub(crate) enum Fixed {
    /// Its shape: one collider in the entity's frame, standing on its base.
    Shape {
        /// The entity's pose.
        pose: Pose,
        /// The collider.
        shape: Shape,
        /// The centre of the shape above the base, in the entity's frame.
        at: [f64; 3],
    },
    /// Its model's boxes (its asset's bounding box, or each part of its own geometry with the
    /// `mesh` collider), each where its pose puts it on the world axes, and after them the
    /// collider of each of its attachments that declares one ([`Mounted`]): `own` is how
    /// many of `boxes` are the model's own.
    Boxes {
        /// The boxes: the model's own first, then the mounted ones.
        boxes: Vec<(Pose, [f64; 3])>,
        /// How many of `boxes` are the model's own.
        own: usize,
    },
    /// The hulls of its model's `convex` collider, each on the world axes where the entity
    /// puts it: what the physics meets as a convex polyhedron, so a body, a ray and a swept
    /// shape meet its faces, not the box around them; and after them the collider of each of
    /// its attachments that declares one ([`Mounted`]), a box as every mount's collider is.
    Hulls {
        /// The hulls: the model's own.
        hulls: Vec<ConvexHull>,
        /// The boxes mounted on it, in the order the model lists its attachments.
        mounted: Vec<(Pose, [f64; 3])>,
    },
    /// The triangles of its model's `trimesh` collider, each on the world axes where the
    /// entity puts it: what the physics meets as a fixed triangle mesh, so a body, a ray and
    /// a swept shape meet a ruin, an arch or a wall at its own triangles; and after them the
    /// collider of each of its attachments that declares one ([`Mounted`]), a box as every
    /// mount's collider is.
    Meshes {
        /// The meshes: the model's own.
        meshes: Vec<TriMesh>,
        /// The boxes mounted on it, in the order the model lists its attachments.
        mounted: Vec<(Pose, [f64; 3])>,
    },
    /// A prism: the triangles of its surface in the entity's own frame, standing on the base
    /// of its `pose` (a prism on the terrain with its walls taken down to the ground under
    /// their corners: [`gamecraft_world::Shape::bottoms_on`]). The library meets them as a
    /// fixed triangle mesh: what a wall, a roof and a floor are to a ray, a projectile and a
    /// body, as a box's faces are.
    Prism {
        /// The entity's pose.
        pose: Pose,
        /// The surface: walls, roof and floor.
        mesh: gamecraft_world::prism::PrismMesh,
    },
}

/// The pose of an entity as the physics takes it: its base and its orientation as a unit
/// quaternion `(x, y, z, w)`, through the maths crate's own trigonometry.
pub(crate) fn pose_of(entity: &Entity) -> Pose {
    let q = entity.orientation().quaternion();
    Pose {
        position: entity.position,
        rotation: [q.x, q.y, q.z, q.w],
    }
}

/// The body of an entity with a `body` component: its shape's, without a shape its
/// model's bounding box, and for an item with neither, the cube of its volume
/// ([`gamecraft_world::item_collider`]). A model whose asset the host has not measured yet is
/// refused by a sentence that says so: it becomes a body at the next change, once the box is
/// handed over.
pub(crate) fn dynamic(world: &World, entity: &Entity) -> Result<BodySpec, SimError> {
    let body = entity
        .body()
        .ok_or_else(|| SimError::BadInput(no_shape(entity)))?;
    if entity
        .model()
        .is_some_and(|model| model.collider == gamecraft_world::ModelCollider::Trimesh)
    {
        // The document refuses one; this is the simulation's own fence. A mesh is a surface,
        // with no inside for a body to be.
        return Err(SimError::BadInput(format!(
            "entity {} (\"{}\") has a `body` component and a model with the `trimesh` collider; \
             a trimesh is a fixed collider, never a rigid body (the physics meets it as the \
             triangles of its meshes). Take the `body` off, or give the model the `decomposed` \
             collider (the convex parts of its meshes) or the `convex` collider",
            entity.id, entity.name
        )));
    }
    let (shape, at) = match shaped(entity) {
        Some(found) => found,
        // A `convex` collider with one hull for it: that hull is the body's shape. A
        // `decomposed` collider with its parts made: one collider per part.
        None => match hulled(world, entity) {
            Some(shape) => (shape, [0.0; 3]),
            None => match item_box(entity) {
                Some(found) => found,
                None => {
                    let (half, at) = boxed(world, entity)?;
                    (Shape::Cuboid { half }, at)
                }
            },
        },
    };
    // An item's body without a mass weighs what the item weighs.
    let mass_kg = entity.item().map_or_else(
        || body.mass_kg(shape.volume_m3()),
        crate::loose::item_mass_kg,
    );
    // What is mounted on the body: the collider of each attachment that declares one, in
    // the entity's frame, whatever the body's own shape is (a shape's, a box, a hull's).
    let mut mounted = Vec::new();
    if let Some(model) = entity.model() {
        gamecraft_world::visit_colliders_below(
            entity,
            model,
            world.all_model_sockets(),
            &mut |path, b| {
                let q = gamecraft_math::DQuat::from_array(b.rotation);
                mounted.push(Mounted {
                    pose: Pose {
                        position: b.center,
                        rotation: [q.x, q.y, q.z, q.w],
                    },
                    half: b.half,
                    mass_kg: attachment_mass(&model.attachments, path).unwrap_or(0.0),
                });
            },
        );
    }
    Ok(BodySpec {
        pose: pose_of(entity),
        shape,
        at,
        mass_kg,
        material: Material {
            friction: body.friction_or_default(),
            restitution: body.restitution_or_default(),
        },
        mounted,
        centre_of_mass_offset_m: body.centre_of_mass_offset_m,
    })
}

/// What the attachment at `path` below `mounts` declares it weighs
/// ([`Attachment::mass_kg`]); `None` for one that declares no mass (its collider only
/// collides) and for a path that names no attachment.
fn attachment_mass(mounts: &[Attachment], path: &[&str]) -> Option<f64> {
    let (first, rest) = path.split_first()?;
    let found = mounts.iter().find(|a| a.socket == *first)?;
    if rest.is_empty() {
        found.mass_kg
    } else {
        attachment_mass(&found.attachments, rest)
    }
}

/// The radius of the smallest ball round the centre of a collider's shape that holds the
/// whole shape, metres.
pub(crate) fn bounding_radius(shape: &Shape) -> f64 {
    match shape {
        Shape::Cuboid { half } => {
            (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt()
        }
        Shape::Ball { radius } => *radius,
        Shape::Cylinder {
            half_height,
            radius,
        } => (*half_height * *half_height + *radius * *radius).sqrt(),
        Shape::Convex { hull } => hull
            .points()
            .iter()
            .map(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt())
            .fold(0.0, f64::max),
        Shape::Decomposed { hulls } => hulls
            .iter()
            .map(|hull| {
                hull.points()
                    .iter()
                    .map(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt())
                    .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max),
    }
}

/// How far a collider's shape reaches from the centre of its own frame along the direction
/// `d` of that frame (not necessarily unit), metres: the farthest of its corners' projections
/// for what has corners, the ball's radius, and a cylinder's side and cap. Where its faces
/// are, for hands to find (`gamecraft_sim::throw::Carry`).
pub(crate) fn reach_along(shape: &Shape, d: gamecraft_math::DVec3) -> f64 {
    let length = d.length();
    if !(length.is_finite() && length > 1.0e-12) {
        return 0.0;
    }
    let d = d / length;
    let project = |points: &[[f64; 3]]| {
        points
            .iter()
            .map(|p| (d.x * p[0] + d.y * p[1] + d.z * p[2]).abs())
            .fold(0.0, f64::max)
    };
    let reach = match shape {
        Shape::Cuboid { half } => d.x.abs() * half[0] + d.y.abs() * half[1] + d.z.abs() * half[2],
        Shape::Ball { radius } => *radius,
        Shape::Cylinder {
            half_height,
            radius,
        } => d.y.abs() * *half_height + *radius * (d.x * d.x + d.z * d.z).sqrt(),
        Shape::Convex { hull } => project(hull.points()),
        Shape::Decomposed { hulls } => hulls
            .iter()
            .map(|hull| project(hull.points()))
            .fold(0.0, f64::max),
    };
    if reach.is_finite() {
        reach.max(0.0)
    } else {
        0.0
    }
}

/// The fixed colliders of a solid entity: its solid shape, else its solid model's boxes.
/// `None` for anything that is not solid, for a character (it keeps the solids the characters
/// meet) and for a body (its collider moves with it). `ground` is the height field the world
/// stands on: a prism on the terrain has its walls taken down to it
/// ([`gamecraft_world::Shape::bottoms_on`]); without one such a prism meets as it stands on
/// its base.
pub(crate) fn fixed(world: &World, entity: &Entity, ground: Option<&HeightField>) -> Option<Fixed> {
    if entity.character().is_some() || entity.body().is_some() {
        return None;
    }
    if let Some(shape) = entity.shape().filter(|s| s.solid) {
        if shape.kind == gamecraft_world::ShapeKind::Prism {
            // The surface of the prism, as the renderer draws it. `Err` only for rings the
            // document refuses; those then meet nothing in the physics (the characters'
            // solids still meet them).
            return shape
                .surface(entity, ground, true)
                .ok()
                .map(|mesh| Fixed::Prism {
                    pose: pose_of(entity),
                    mesh,
                });
        }
        if let Some((collider, at)) = shaped(entity) {
            return Some(Fixed::Shape {
                pose: pose_of(entity),
                shape: collider,
                at,
            });
        }
    }
    let model = entity.model()?;
    if !model.solid {
        return None;
    }
    // Its own parts (meshes, hulls, or boxes: none when its collider is `none`) and the
    // boxes of its attachments, the model's own counted so a query can say which it met.
    let mut boxes = Vec::new();
    let mut hulls = Vec::new();
    let mut meshes: Vec<TriMesh> = Vec::new();
    let mut own = 0;
    world.model_parts_described(entity, &mut |part, _, attachment| {
        match part {
            ModelPart::Box(b) => {
                let q = b.orientation().quaternion();
                boxes.push((
                    Pose {
                        position: b.center,
                        rotation: [q.x, q.y, q.z, q.w],
                    },
                    b.half,
                ));
            }
            ModelPart::Hull(hull) => hulls.push(hull.clone()),
            ModelPart::Mesh(mesh) => meshes.push(mesh.clone()),
        }
        if attachment.is_none() {
            own += 1;
        }
    });
    if !meshes.is_empty() {
        // A `trimesh` collider is meshes, never boxes of its own; what comes after them is
        // mounted.
        let mounted = boxes.split_off(own.min(boxes.len()));
        return Some(Fixed::Meshes { meshes, mounted });
    }
    if !hulls.is_empty() {
        // A `convex` collider is hulls, never boxes of its own; what comes after them is
        // mounted.
        let mounted = boxes.split_off(own.min(boxes.len()));
        return Some(Fixed::Hulls { hulls, mounted });
    }
    (!boxes.is_empty()).then_some(Fixed::Boxes { boxes, own })
}

/// Puts what [`fixed`] gave for entity `id` into `physics` as its fixed colliders.
pub(crate) fn insert(
    physics: &mut Physics,
    id: EntityId,
    fixed: Fixed,
    material: Material,
) -> Result<(), SimError> {
    match fixed {
        Fixed::Shape { pose, shape, at } => physics.add_fixed(id, pose, shape, at, material),
        Fixed::Boxes { boxes, own } => physics.add_fixed_cuboids_mounted(id, &boxes, own, material),
        Fixed::Hulls { hulls, mounted } => physics.add_fixed_hulls(id, &hulls, &mounted, material),
        Fixed::Prism { pose, mesh } => physics.add_fixed_prism(id, pose, &mesh, material),
        Fixed::Meshes { meshes, mounted } => {
            physics.add_fixed_meshes(id, &meshes, &mounted, material)
        }
    }
}

/// The convex hulls of an entity's `model` as the shape of its body, when the model's
/// collider is `convex` with exactly one hull for it ([`World::model_parts_placed`]), or
/// `decomposed` with its parts made: each in the entity's own frame, its base at the origin,
/// scaled by the entity and by the model's own scale, as [`boxed`] gives the bounding box.
/// One hull is one collider ([`Shape::Convex`]), the parts of a decomposition one collider
/// each ([`Shape::Decomposed`]). `None` in every other case (the box is the body's shape
/// then): a `convex` model without exactly one hull, a `decomposed` model whose parts are
/// not made or whose meshes have none ([`World::model_decomposition_trouble`] says which),
/// and an entity with a scale of 0.
fn hulled(world: &World, entity: &Entity) -> Option<Shape> {
    let decomposed = matches!(
        world.model_collider(entity),
        Some(gamecraft_world::ModelCollider::Decomposed(_))
    );
    let mut placed = Vec::new();
    world.model_parts_placed(entity, &mut |part, _| {
        if let ModelPart::Hull(hull) = part {
            placed.push(hull);
        }
    });
    if placed.is_empty() || (!decomposed && placed.len() != 1) {
        return None;
    }
    let scale = entity.scale.times([entity.model()?.scale; 3]);
    let orientation = entity.orientation();
    let mut hulls = Vec::with_capacity(placed.len());
    for hull in placed {
        hulls.push(hull.in_frame(scale, &orientation, entity.position)?);
    }
    if let [hull] = hulls.as_slice() {
        return Some(Shape::Convex {
            hull: Arc::new(hull.clone()),
        });
    }
    Some(Shape::Decomposed {
        hulls: Arc::from(hulls),
    })
}

/// The collider of an entity's `shape` component with the centre of that shape in the
/// entity's frame (its base is the origin): the document's own collider of the shape
/// ([`ShapeCollider`], which also gives a body its default mass), as the adapter's shape; a
/// prism's is the hull of its extrusion ([`gamecraft_world::Shape::extrusion`]), centred
/// where the entity is.
fn shaped(entity: &Entity) -> Option<(Shape, [f64; 3])> {
    let shape = entity.shape()?;
    let (collider, at) = ShapeCollider::of(shape, entity.scale);
    Some((
        match collider {
            ShapeCollider::Cuboid { half } => Shape::Cuboid { half },
            ShapeCollider::Ball { radius } => Shape::Ball { radius },
            ShapeCollider::Cylinder {
                half_height,
                radius,
            } => Shape::Cylinder {
                half_height,
                radius,
            },
            // A rigid prism is the hull of its extrusion, in the entity's own frame with its
            // base at the origin: there is nothing to offset (the document refuses a prism
            // whose outline is concave or has holes, and builds this very hull).
            ShapeCollider::Prism { .. } => {
                let hull = shape.extrusion(entity.scale).ok()?;
                return Some((
                    Shape::Convex {
                        hull: Arc::new(hull),
                    },
                    [0.0; 3],
                ));
            }
        },
        at,
    ))
}

/// The collider of an item without a `shape` and without a `model`: the cube of its volume
/// ([`gamecraft_world::item_collider`]), the document's own, as the adapter's shape; `None`
/// for an entity that is no item.
fn item_box(entity: &Entity) -> Option<(Shape, [f64; 3])> {
    let item = entity.item()?;
    let (collider, at) = gamecraft_world::item_collider(item, entity.scale);
    match collider {
        ShapeCollider::Cuboid { half } => Some((Shape::Cuboid { half }, at)),
        _ => None,
    }
}

/// The bounding box of an entity's `model` as a collider: its half extents and its centre,
/// in the entity's frame, each times the entity's scale and the model's own (the same
/// products, in the same order, as [`gamecraft_world::ModelBox::of`], so a model is the same
/// box to the physics as to the characters).
fn boxed(world: &World, entity: &Entity) -> Result<([f64; 3], [f64; 3]), SimError> {
    let model = entity
        .model()
        .ok_or_else(|| SimError::BadInput(no_shape(entity)))?;
    let Some(bounds) = world.model_bounds(&model.asset) else {
        return Err(SimError::BadInput(format!(
            "entity {} (\"{}\") has a `body` component and the model {:?}, whose bounding box \
             the host has not handed over; a model becomes a body once its asset is measured, \
             or give the entity a `shape` to be the body of",
            entity.id, entity.name, model.asset
        )));
    };
    let scale = entity.scale.times([model.scale; 3]);
    let [kx, ky, kz] = scale;
    let [x0, y0, z0] = bounds.min;
    let [x1, y1, z1] = bounds.max;
    let half = [
        (x1 - x0) / 2.0 * kx,
        (y1 - y0) / 2.0 * ky,
        (z1 - z0) / 2.0 * kz,
    ];
    let at = [
        (x0 + x1) / 2.0 * kx,
        (y0 + y1) / 2.0 * ky,
        (z0 + z1) / 2.0 * kz,
    ];
    let [hx, hy, hz] = half;
    let flat = if hx.is_nan() || hx <= 0.0 {
        "x"
    } else if hy.is_nan() || hy <= 0.0 {
        "y"
    } else if hz.is_nan() || hz <= 0.0 {
        "z"
    } else {
        return Ok((half, at));
    };
    Err(SimError::BadInput(format!(
        "entity {} (\"{}\") has a `body` component and the model {:?}, whose bounding box \
         has no width along {flat}: a body needs a box wider than 0 on every axis; give the \
         entity a `shape` to be the body of",
        entity.id, entity.name, model.asset
    )))
}

/// The sentence for an entity with a `body` that is neither a shape nor a model (the document
/// refuses one; this is the simulation's own fence).
fn no_shape(entity: &Entity) -> String {
    format!(
        "entity {} (\"{}\") has a `body` component but neither a `shape` nor a `model` nor \
         an `item` to be the body of; give it one",
        entity.id, entity.name
    )
}
