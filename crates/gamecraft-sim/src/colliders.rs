//! Colliders from shapes and models: what the physics makes of an entity
//! (`docs/design/physics.md`, *Colliders from shapes and models*).
//!
//! A `shape` component is a cuboid, a cylinder or a ball, sized by `size * scale` and turned
//! by the entity's yaw, pitch and roll; a round shape is as wide along z as along x, as the
//! solids the characters meet are. A `model` is its asset's bounding box, scaled the same
//! way, and the collider of each of its attachments that declares one, where the attachment
//! lands ([`World::model_boxes`]): the root's collision is the union of its own and its
//! attachments'. A solid shape or model without a `body` component is a fixed collider; an
//! entity with a `body` is a dynamic body: its shape's, or without a shape its model's box,
//! with the attachments' colliders mounted on it ([`Mounted`]), their mass its mass. A prism
//! is met as the triangles of its surface are ([`Fixed::Prism`]), a fixed collider only.

use crate::SimError;
use crate::physics::{Material, Mounted, Pose, Shape};
use gamecraft_world::{Attachment, Entity, ShapeCollider, World};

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
    /// A prism: the triangles of its surface in the entity's own frame, standing on the base
    /// of its `pose`. The library meets them as a fixed triangle mesh: what a wall, a roof
    /// and a floor are to a ray, a projectile and a body, as a box's faces are.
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

/// The body of an entity with a `body` component: its shape's, or without a shape its
/// model's bounding box. A model whose asset the host has not measured yet is refused by a
/// sentence that says so: it becomes a body at the next change, once the box is handed over.
pub(crate) fn dynamic(world: &World, entity: &Entity) -> Result<BodySpec, SimError> {
    let body = entity
        .body()
        .ok_or_else(|| SimError::BadInput(no_shape(entity)))?;
    if entity
        .shape()
        .is_some_and(|shape| shape.kind == gamecraft_world::ShapeKind::Prism)
    {
        // The document refuses one; this is the simulation's own fence.
        return Err(SimError::BadInput(format!(
            "entity {} (\"{}\") has a `body` component and a prism for its shape; a prism is \
             a fixed collider, never a rigid body (the physics meets it as the triangles of \
             its surface). Take the `body` off, or give the entity a box, a sphere or a \
             cylinder",
            entity.id, entity.name
        )));
    }
    let (shape, at) = match shaped(entity) {
        Some(found) => found,
        None => {
            let (half, at) = boxed(world, entity)?;
            (Shape::Cuboid { half }, at)
        }
    };
    let mass_kg = body.mass_kg(shape.volume_m3());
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
    match *shape {
        Shape::Cuboid { half } => {
            (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt()
        }
        Shape::Ball { radius } => radius,
        Shape::Cylinder {
            half_height,
            radius,
        } => (half_height * half_height + radius * radius).sqrt(),
    }
}

/// The fixed colliders of a solid entity: its solid shape, else its solid model's boxes.
/// `None` for anything that is not solid, for a character (it keeps the solids the characters
/// meet) and for a body (its collider moves with it).
pub(crate) fn fixed(world: &World, entity: &Entity) -> Option<Fixed> {
    if entity.character().is_some() || entity.body().is_some() {
        return None;
    }
    if let Some(shape) = entity.shape().filter(|s| s.solid) {
        if shape.kind == gamecraft_world::ShapeKind::Prism {
            // The surface of the prism, as the renderer draws it. `Err` only for rings the
            // document refuses; those then meet nothing in the physics (the characters'
            // solids still meet them).
            let height = shape.height_m.unwrap_or(0.0) * entity.scale.y;
            let rings = shape.prism_rings(entity.scale);
            return gamecraft_world::prism::PrismMesh::build(&rings, height)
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
    // Its own boxes (none when its collider is `none`) and those of its attachments, the
    // model's own counted so a query can say which it met.
    let mut boxes = Vec::new();
    let mut own = 0;
    world.model_boxes_described(entity, &mut |b, _, attachment| {
        let q = b.orientation().quaternion();
        boxes.push((
            Pose {
                position: b.center,
                rotation: [q.x, q.y, q.z, q.w],
            },
            b.half,
        ));
        if attachment.is_none() {
            own += 1;
        }
    });
    (!boxes.is_empty()).then_some(Fixed::Boxes { boxes, own })
}

/// The collider of an entity's `shape` component with the centre of that shape in the
/// entity's frame (its base is the origin): the document's own collider of the shape
/// ([`ShapeCollider`], which also gives a body its default mass), as the adapter's shape.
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
            // A prism is no body's shape: the physics meets it as a fixed mesh.
            ShapeCollider::Prism { .. } => return None,
        },
        at,
    ))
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
        "entity {} (\"{}\") has a `body` component but neither a `shape` nor a `model` to be \
         the body of; give it one",
        entity.id, entity.name
    )
}
