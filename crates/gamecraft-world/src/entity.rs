//! Entities: named things in the world, each with a stable id and a set of components.

use crate::door::Door;
use crate::error::Ctx;
use crate::inventory::{Container, Item, Magazine, item_collider};
use crate::limits::{BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, MAX_COORDINATE_M, PRISM_BODY_POINTS_MAX};
use crate::treatment::Treatment;
use crate::{
    ActuatorSound, AudioZone, Behaviour, Body, Breakable, Cable, Camera, Character, Collision,
    Component, Decal, Effect, Glow, Health, HitZone, HitZones, Interactable, Joint, Launcher,
    Light, MadeOf, Model, NavLink, Plant, Plates, Road, RunoffSource, Scale, Shape, ShapeCollider,
    ShapeKind, SoilLoad, Sprite, Task, Team, TileMap, Tool, Vehicle, Water, Weapons, Worker,
    WorldError, Zone,
};
use gamecraft_math::{MAX_TILT_DEG, Orientation};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The stable id of an entity. It survives save, load and undo, and is never reused within a
/// document. Serialised as a plain number; displayed as one (`12`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(pub u64);

impl EntityId {
    /// Nobody: the id no entity ever has (a document counts from 1). What names an entity as
    /// its cause and has none, a sound at a point or a burst a command set off, names this;
    /// an event writes it as `null`.
    pub const NOBODY: EntityId = EntityId(0);

    /// The id, or `None` for [`EntityId::NOBODY`].
    pub fn somebody(self) -> Option<EntityId> {
        (self != EntityId::NOBODY).then_some(self)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn default_scale() -> Scale {
    Scale::ONE
}

/// Whether an angle of a file is 0, and so not written (a negative zero is 0 too).
pub(crate) fn is_zero(deg: &f64) -> bool {
    *deg == 0.0
}

/// Most characters in a layer name.
pub const MAX_LAYER_CHARS: usize = 64;

/// Whether `layer` is a valid layer name: 1 to [`MAX_LAYER_CHARS`] ASCII letters, digits, `-`
/// and `_`, so that `layers/<layer>.json` is a file inside its world's folder.
pub fn is_layer_name(layer: &str) -> bool {
    is_plain_name(layer, MAX_LAYER_CHARS)
}

/// Whether `name` is a plain name of 1 to `max` characters: ASCII letters, digits, `-` and `_`
/// (the rule of a layer name and of a material name).
pub(crate) fn is_plain_name(name: &str, max: usize) -> bool {
    !name.is_empty() && name.len() <= max && name.bytes().all(is_name_byte)
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// `layer` must be a valid layer name ([`is_layer_name`]).
fn check_layer(ctx: Ctx, layer: &str) -> Result<(), WorldError> {
    if is_layer_name(layer) {
        return Ok(());
    }
    let shown: String = layer.chars().take(MAX_LAYER_CHARS + 8).collect();
    Err(ctx.invalid(
        "layer",
        format!("{shown:?}"),
        format!(
            "a layer is a plain file name: 1 to {MAX_LAYER_CHARS} ASCII letters, digits, `-` \
             and `_` (no `/`, `.` or spaces), such as \"village\"; leave it out for the \
             world's default layer"
        ),
    ))
}

/// An entity of the world: a name, a placement and components.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    /// Stable id, unique in the world and below its `next_entity_id`.
    pub id: EntityId,
    /// Name, at most 200 characters; need not be unique. Default empty.
    #[serde(default)]
    pub name: String,
    /// World position of the entity's base (the point it stands on), metres. Default origin.
    #[serde(default)]
    pub position: [f64; 3],
    /// Rotation about +Y in degrees, counter-clockwise seen from above. Default 0.
    #[serde(default)]
    pub rotation_y_deg: f64,
    /// The pitch about the entity's own +X after the yaw, in degrees: positive raises its
    /// front. Applied after the yaw and before the roll ([`Entity::orientation`]).
    /// -180 to 180; default 0, and written only when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pitch_deg: f64,
    /// The roll about the entity's own +Z after the pitch, in degrees: positive tips its top
    /// towards its left. -180 to 180; default 0, and written only when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub roll_deg: f64,
    /// Scale along its own x, y and z axes, 0.001 to 1000 each; a prefab's child has the
    /// instance's scale, in its own frame. In a file one number when the three are equal.
    /// Default 1.
    #[serde(default = "default_scale")]
    pub scale: Scale,
    /// The prefab this entity was placed from, by id; `None` for an entity of its own. Its
    /// `components` are then the prefab's with its overrides replacing those of the same type
    /// ([`crate::Prefab::effective`]); the file keeps only the overrides. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    /// The entity this one belongs to: a prefab's child, an entity added below another, or one
    /// attached to it. It moves with it ([`crate::World::place_entity_oriented`], and the tick
    /// of a simulation that moves the parent) and is removed with it. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<EntityId>,
    /// The layer of its world the entity belongs to: in a project, the layer file it is saved
    /// to (`layers/<layer>.json`). A plain file name of 1 to 64 letters, digits, `-` and `_`;
    /// `None` is the world's default layer. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// Which child of its parent's prefab this entity is, by index into the prefab's
    /// `children`: set by the world when it places an instance, `None` for anything else. The
    /// file does not hold such a child; it is derived from the prefab and the instance's
    /// placement, and only what differs is written (`docs/design/journal.md`, *Prefabs*). Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab_child: Option<u32>,
    /// Components, at most one of each type: for a prefab's instance its effective
    /// components. Default none.
    #[serde(default)]
    pub components: Vec<Component>,
}

impl Entity {
    /// The rules of a `body` component on this entity: it is no character (one stands upright
    /// and moves by its input), no child (one is moved by its parent, a body by the physics),
    /// it has a `shape` or a `model` to be the body of, and the mass it takes when none is
    /// given (its shape's volume at the default density) is one a body can have. A prism is a
    /// body when its outline is convex and has no holes ([`Self::check_prism_body`]). It may
    /// have children: they ride with it, and what they may be is the world's check
    /// ([`crate::World::validate`]).
    fn check_body(&self, ctx: Ctx, body: &Body) -> Result<(), WorldError> {
        if self.character().is_some() {
            return Err(ctx.invalid(
                "components",
                "{\"type\": \"body\"}",
                "a character cannot be a rigid body: it stands upright and moves by its input; \
                 put the `body` on an entity of its own",
            ));
        }
        if self.parent.is_some() {
            return Err(ctx.invalid(
                "parent",
                self.parent.map_or(0, |p| p.0),
                "a rigid body is a free entity: it is moved by the physics, not by a parent; \
                 remove the `body` component or the `parent`",
            ));
        }
        if self.shape().is_none() && self.model().is_none() && self.item().is_none() {
            return Err(ctx.invalid(
                "components",
                "{\"type\": \"body\"}",
                "a rigid body is the `shape`, the `model` or, for an item, a cube of its \
                 `item.volume_l`; give the entity one of the three",
            ));
        }
        if let Some(shape) = self
            .shape()
            .filter(|shape| shape.kind == crate::ShapeKind::Prism)
        {
            self.check_prism_body(ctx, shape)?;
        }
        if self
            .model()
            .is_some_and(|model| model.collider == crate::ModelCollider::Trimesh)
        {
            // The physics meets a trimesh as the triangles of its meshes, which have no
            // inside for a body to be: it is a fixed collider, as a ruin is. (For `auto` the
            // file's collider is the simulation's to know: its own fence refuses it.)
            return Err(ctx.invalid(
                "model.collider",
                "\"trimesh\"",
                "a model with the `trimesh` collider is a fixed collider, never a rigid body: its \
                 triangles have no inside for a body to be; give the model the `decomposed` \
                 collider (the convex parts of its meshes), the `convex` collider (the hull of its \
                 mesh) or `box`, or take the `body` off",
            ));
        }
        if body.mass_kg.is_none() {
            // An item's body weighs the item; any other's, its volume at the default density.
            let taken = match self.item() {
                Some(item) => Some((item.mass_kg * f64::from(item.count), None)),
                None => self
                    .body_volume_m3()
                    .map(|volume| (body.mass_kg(volume), Some(volume))),
            };
            if let Some((mass, volume)) = taken
                && !(BODY_MASS_MIN_KG..=BODY_MASS_MAX_KG).contains(&mass)
            {
                return Err(ctx.invalid(
                    "body.mass_kg",
                    mass,
                    match volume {
                        Some(volume) => format!(
                            "the mass it takes when none is given (the volume of its shape, \
                             {volume} m3, at the default density) is outside the range a body \
                             has; give a mass from {BODY_MASS_MIN_KG} to {BODY_MASS_MAX_KG} \
                             kilograms"
                        ),
                        None => format!(
                            "the mass it takes when none is given (what the item weighs) is \
                             outside the range a body has; give a mass from {BODY_MASS_MIN_KG} \
                             to {BODY_MASS_MAX_KG} kilograms"
                        ),
                    },
                ));
            }
        }
        Ok(())
    }

    /// The rules of a `body` on a prism (2026-12-08): its bottom is flat (`base` is not
    /// `terrain`), and its outline is convex with no holes and at most
    /// [`PRISM_BODY_POINTS_MAX`] points, for the body is met as the hull of its extrusion
    /// ([`Shape::extrusion`]), which fills a courtyard or a missing quadrant (a decomposition
    /// of a concave outline is open). The hull is built here, as the simulation builds it, and
    /// refused when the physics could not meet it: the document never accepts a body the
    /// simulation cannot make.
    fn check_prism_body(&self, ctx: Ctx, shape: &Shape) -> Result<(), WorldError> {
        // The shape's own rules first: a fault of its rings is said as such.
        shape.validate(ctx)?;
        if !shape.base.is_flat() {
            return Err(ctx.invalid(
                "shape.base",
                "\"terrain\"",
                "a rigid prism has a flat bottom: `base` \"terrain\" is for a prism that stands \
                 still, its walls taken down to the ground; take the `body` off, or leave `base` \
                 out",
            ));
        }
        if !shape.holes.is_empty() {
            return Err(ctx.invalid(
                "shape.holes",
                format!("{} holes", shape.holes.len()),
                "a rigid prism has no holes: its body is the hull of its extrusion, which would \
                 fill them (a body of a concave prism is open); take the `body` off, or leave \
                 the holes out",
            ));
        }
        if shape.outline.len() > PRISM_BODY_POINTS_MAX {
            return Err(ctx.invalid(
                "shape.outline",
                format!("{} points", shape.outline.len()),
                format!(
                    "a rigid prism's outline has at most {PRISM_BODY_POINTS_MAX} points: the \
                     hull of its extrusion has twice as many corners; take the `body` off, or \
                     give the prism fewer points"
                ),
            ));
        }
        if let Some(point) = crate::prism::concave_at(&shape.outline) {
            return Err(ctx.invalid(
                || format!("shape.outline[{point}]"),
                shape
                    .outline
                    .get(point)
                    .map_or("none".to_owned(), |p| format!("[{},{}]", p[0], p[1])),
                "a rigid prism's outline is convex: its body is the hull of its extrusion, which \
                 would fill this corner (a body of a concave prism is open); take the `body` \
                 off, or move the point out",
            ));
        }
        match shape.extrusion(self.scale) {
            Ok(hull) if hull.is_valid() => Ok(()),
            Ok(_) => Err(ctx.invalid(
                "shape.outline",
                format!("{} points", shape.outline.len()),
                "the hull of this prism's extrusion has too many faces for the physics to meet; \
                 give the prism fewer points, or take the `body` off",
            )),
            Err(why) => Err(ctx.invalid(
                "shape.outline",
                format!("{} points", shape.outline.len()),
                format!(
                    "the hull of this prism's extrusion cannot be built ({why}); a rigid prism \
                     is a solid, so give it corners that do not lie on one line and a height, \
                     or take the `body` off"
                ),
            )),
        }
    }

    /// The volume of the body's collider, cubic metres: that of its shape's collider
    /// ([`ShapeCollider`], the very one the simulation builds the body from, sized and summed
    /// the same way), the hull of a prism's extrusion ([`Shape::extrusion`]: what a rigid
    /// prism's body is met as, its volume summed as the simulation sums it), that of the cube
    /// of an item's volume ([`crate::item_collider`]), or `None` for a model (the volume of
    /// its asset's bounds is the host's to hand over) and for anything that cannot be a body.
    pub(crate) fn body_volume_m3(&self) -> Option<f64> {
        if let Some(shape) = self.shape() {
            if shape.kind == crate::ShapeKind::Prism {
                return shape
                    .extrusion(self.scale)
                    .ok()
                    .map(|hull| hull.volume_m3());
            }
            return Some(ShapeCollider::of(shape, self.scale).0.volume_m3());
        }
        let item = self.item()?;
        Some(item_collider(item, self.scale).0.volume_m3())
    }
}

/// Everything needed to add an entity except its id, which the world allocates.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityDraft {
    /// Name, at most 200 characters.
    pub name: String,
    /// World position of the base, metres.
    pub position: [f64; 3],
    /// Rotation about +Y in degrees.
    pub rotation_y_deg: f64,
    /// Pitch about the entity's own +X after the yaw, degrees, -180 to 180.
    pub pitch_deg: f64,
    /// Roll about the entity's own +Z after the pitch, degrees, -180 to 180.
    pub roll_deg: f64,
    /// Scale along its own axes.
    pub scale: Scale,
    /// Components, at most one of each type.
    pub components: Vec<Component>,
    /// The layer it belongs to; `None` is the world's default layer.
    pub layer: Option<String>,
}

impl Default for EntityDraft {
    /// An unnamed entity at the origin, unrotated, scale 1, without components, in the
    /// default layer.
    fn default() -> Self {
        EntityDraft {
            name: String::new(),
            position: [0.0; 3],
            rotation_y_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            components: Vec::new(),
            layer: None,
        }
    }
}

impl EntityDraft {
    /// The entity this draft becomes under `id`.
    pub(crate) fn into_entity(self, id: EntityId) -> Entity {
        Entity {
            id,
            name: self.name,
            position: self.position,
            rotation_y_deg: self.rotation_y_deg,
            pitch_deg: self.pitch_deg,
            roll_deg: self.roll_deg,
            scale: self.scale,
            prefab: None,
            parent: None,
            layer: self.layer,
            prefab_child: None,
            components: self.components,
        }
    }
}

impl Entity {
    /// How the entity is turned: its yaw, pitch and roll, in the order they apply (yaw about
    /// +Y, then pitch about its own +X, then roll about its own +Z). Upright, with only a
    /// yaw, when it has no pitch and no roll.
    pub fn orientation(&self) -> Orientation {
        Orientation {
            yaw_deg: self.rotation_y_deg,
            pitch_deg: self.pitch_deg,
            roll_deg: self.roll_deg,
        }
    }

    /// Turns the entity like `orientation` ([`Entity::orientation`]).
    pub fn set_orientation(&mut self, orientation: Orientation) {
        self.rotation_y_deg = orientation.yaw_deg;
        self.pitch_deg = orientation.pitch_deg;
        self.roll_deg = orientation.roll_deg;
    }

    /// The shape component if it is drawn (`visible`), as the renderer and the far levels of
    /// a cell take it; the simulation and the rays take [`Entity::shape`], hidden or not.
    pub fn visible_shape(&self) -> Option<&Shape> {
        self.shape().filter(|s| s.visible)
    }

    /// The shape component, if any, to change.
    pub fn shape_mut(&mut self) -> Option<&mut Shape> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Shape(s) => Some(s),
            _ => None,
        })
    }

    /// The shape component, if any.
    pub fn shape(&self) -> Option<&Shape> {
        self.components.iter().find_map(|c| match c {
            Component::Shape(s) => Some(s),
            _ => None,
        })
    }

    /// The plant component, if any.
    pub fn plant(&self) -> Option<&Plant> {
        self.components.iter().find_map(|c| match c {
            Component::Plant(p) => Some(p),
            _ => None,
        })
    }

    /// The plant of a plant that still stands whole: `None` for an entity without a plant and
    /// for a felled one ([`crate::Felled`]), whose trunk lies or falls elsewhere and whose
    /// `shape` is its stump. What draws, what a ray with plants meets and what hides a
    /// character of a felled plant is its stump's alone.
    pub fn standing_plant(&self) -> Option<&Plant> {
        self.plant().filter(|plant| plant.felled.is_none())
    }

    /// The character component, if any.
    pub fn character(&self) -> Option<&Character> {
        self.components.iter().find_map(|c| match c {
            Component::Character(ch) => Some(ch),
            _ => None,
        })
    }

    /// The character component, if any, to change.
    pub fn character_mut(&mut self) -> Option<&mut Character> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Character(ch) => Some(ch),
            _ => None,
        })
    }

    /// The zone component, if any.
    pub fn zone(&self) -> Option<&Zone> {
        self.components.iter().find_map(|c| match c {
            Component::Zone(z) => Some(z),
            _ => None,
        })
    }

    /// The `item` component, if any.
    pub fn item(&self) -> Option<&Item> {
        self.components.iter().find_map(|c| match c {
            Component::Item(i) => Some(i),
            _ => None,
        })
    }

    /// The `item` component, if any, to change.
    pub fn item_mut(&mut self) -> Option<&mut Item> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Item(i) => Some(i),
            _ => None,
        })
    }

    /// The `magazine` component, if any.
    pub fn magazine(&self) -> Option<&Magazine> {
        self.components.iter().find_map(|c| match c {
            Component::Magazine(m) => Some(m),
            _ => None,
        })
    }

    /// The `magazine` component, if any, to change.
    pub fn magazine_mut(&mut self) -> Option<&mut Magazine> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Magazine(m) => Some(m),
            _ => None,
        })
    }

    /// The entity's `treatment` component: what treating with this item does.
    pub fn treatment(&self) -> Option<&Treatment> {
        self.components.iter().find_map(|c| match c {
            Component::Treatment(t) => Some(t),
            _ => None,
        })
    }

    /// The `container` component, if any.
    pub fn container(&self) -> Option<&Container> {
        self.components.iter().find_map(|c| match c {
            Component::Container(c) => Some(c),
            _ => None,
        })
    }

    /// The `container` component, if any, to change.
    pub fn container_mut(&mut self) -> Option<&mut Container> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Container(c) => Some(c),
            _ => None,
        })
    }

    /// The `audio_zone` component, if any.
    pub fn audio_zone(&self) -> Option<&AudioZone> {
        self.components.iter().find_map(|c| match c {
            Component::AudioZone(z) => Some(z),
            _ => None,
        })
    }

    /// The `collision` component, if any: the layer of the entity's colliders and what they
    /// collide with ([`crate::layers`]).
    pub fn collision(&self) -> Option<&Collision> {
        self.components.iter().find_map(|c| match c {
            Component::Collision(c) => Some(c),
            _ => None,
        })
    }

    /// The interactable component, if any.
    pub fn interactable(&self) -> Option<&Interactable> {
        self.components.iter().find_map(|c| match c {
            Component::Interactable(i) => Some(i),
            _ => None,
        })
    }

    /// The light component, if any.
    pub fn light(&self) -> Option<&Light> {
        self.components.iter().find_map(|c| match c {
            Component::Light(l) => Some(l),
            _ => None,
        })
    }

    /// The launcher component, if any.
    pub fn launcher(&self) -> Option<&Launcher> {
        self.components.iter().find_map(|c| match c {
            Component::Launcher(l) => Some(l),
            _ => None,
        })
    }

    /// The carried weapons component, if any.
    pub fn weapons(&self) -> Option<&Weapons> {
        self.components.iter().find_map(|c| match c {
            Component::Weapons(w) => Some(w),
            _ => None,
        })
    }

    /// The health component, if any.
    pub fn health(&self) -> Option<&Health> {
        self.components.iter().find_map(|c| match c {
            Component::Health(h) => Some(h),
            _ => None,
        })
    }

    /// The health component, if any, to change.
    pub fn health_mut(&mut self) -> Option<&mut Health> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Health(h) => Some(h),
            _ => None,
        })
    }

    /// The behaviour component, if any.
    pub fn behaviour(&self) -> Option<&Behaviour> {
        self.components.iter().find_map(|c| match c {
            Component::Behaviour(b) => Some(b),
            _ => None,
        })
    }

    /// The side the entity is on ([`crate::sides`]): its behaviour's `team`, else the name in
    /// its first `team:` tag ([`crate::SIDE_TAG_PREFIX`]); `None` when neither says one, or
    /// says an empty name. A character without a side is nobody's friend and nobody's enemy.
    pub fn side(&self) -> Option<&str> {
        self.behaviour()
            .map(|b| b.team.as_str())
            .filter(|t| !t.is_empty())
            .or_else(|| {
                self.tags()
                    .iter()
                    .find_map(|t| t.strip_prefix(crate::SIDE_TAG_PREFIX))
                    .filter(|t| !t.is_empty())
            })
    }

    /// The model component, if any.
    pub fn model(&self) -> Option<&Model> {
        self.components.iter().find_map(|c| match c {
            Component::Model(m) => Some(m),
            _ => None,
        })
    }

    /// The model component if it is drawn (`visible`), attachments included, as the renderer
    /// and the far levels of a cell take it; the simulation and the rays take [`Entity::model`],
    /// hidden or not.
    pub fn visible_model(&self) -> Option<&Model> {
        self.model().filter(|m| m.visible)
    }

    /// The model component, if any, to change.
    pub fn model_mut(&mut self) -> Option<&mut Model> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Model(m) => Some(m),
            _ => None,
        })
    }

    /// The road component, if any.
    pub fn road(&self) -> Option<&Road> {
        self.components.iter().find_map(|c| match c {
            Component::Road(r) => Some(r),
            _ => None,
        })
    }

    /// The road component, if any, to change.
    pub fn road_mut(&mut self) -> Option<&mut Road> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Road(r) => Some(r),
            _ => None,
        })
    }

    /// The water component, if any.
    pub fn water(&self) -> Option<&Water> {
        self.components.iter().find_map(|c| match c {
            Component::Water(w) => Some(w),
            _ => None,
        })
    }

    /// The water component, if any, to change.
    pub fn water_mut(&mut self) -> Option<&mut Water> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Water(w) => Some(w),
            _ => None,
        })
    }

    /// The source of runoff water, if any (`docs/design/run-water.md`).
    pub fn runoff_source(&self) -> Option<&RunoffSource> {
        self.components.iter().find_map(|c| match c {
            Component::RunoffSource(source) => Some(source),
            _ => None,
        })
    }

    /// The camera component, if any.
    pub fn camera(&self) -> Option<&Camera> {
        self.components.iter().find_map(|c| match c {
            Component::Camera(c) => Some(c),
            _ => None,
        })
    }

    /// The cable component, if any.
    pub fn cable(&self) -> Option<&Cable> {
        self.components.iter().find_map(|c| match c {
            Component::Cable(c) => Some(c),
            _ => None,
        })
    }

    /// The cable component, if any, to change.
    pub fn cable_mut(&mut self) -> Option<&mut Cable> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Cable(c) => Some(c),
            _ => None,
        })
    }

    /// The decal component, if any.
    pub fn decal(&self) -> Option<&Decal> {
        self.components.iter().find_map(|c| match c {
            Component::Decal(c) => Some(c),
            _ => None,
        })
    }

    /// The decal component, if any, to change.
    pub fn decal_mut(&mut self) -> Option<&mut Decal> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Decal(c) => Some(c),
            _ => None,
        })
    }

    /// The sprite component if it is drawn (`visible`), as the renderer takes it; a hidden
    /// sprite (entity.set with `visible: false`) is `None` here.
    pub fn visible_sprite(&self) -> Option<&Sprite> {
        self.sprite().filter(|s| s.visible)
    }

    /// The tile map component if it is drawn (`visible`), as the renderer takes it; a hidden
    /// map (entity.set with `visible: false`) is `None` here.
    pub fn visible_tile_map(&self) -> Option<&TileMap> {
        self.tile_map().filter(|m| m.visible)
    }

    /// The glow component, if any.
    pub fn glow(&self) -> Option<&Glow> {
        self.components.iter().find_map(|c| match c {
            Component::Glow(g) => Some(g),
            _ => None,
        })
    }

    /// The glow component if it is drawn (`visible`), as the renderer takes it; a hidden
    /// pane (entity.set with `visible: false`) is `None` here.
    pub fn visible_glow(&self) -> Option<&Glow> {
        self.glow().filter(|g| g.visible)
    }

    /// The glow component, if any, to change.
    pub fn glow_mut(&mut self) -> Option<&mut Glow> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Glow(g) => Some(g),
            _ => None,
        })
    }

    /// The effect component, if any: the standing emitter of particles.
    pub fn effect(&self) -> Option<&Effect> {
        self.components.iter().find_map(|c| match c {
            Component::Effect(e) => Some(e),
            _ => None,
        })
    }

    /// The effect component, if any, to change.
    pub fn effect_mut(&mut self) -> Option<&mut Effect> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Effect(e) => Some(e),
            _ => None,
        })
    }

    /// The sprite component, if any: a frame of a sheet on a quad at the entity's position.
    pub fn sprite(&self) -> Option<&Sprite> {
        self.components.iter().find_map(|c| match c {
            Component::Sprite(s) => Some(s),
            _ => None,
        })
    }

    /// The sprite component, if any, to change.
    pub fn sprite_mut(&mut self) -> Option<&mut Sprite> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Sprite(s) => Some(s),
            _ => None,
        })
    }

    /// The tile map component, if any: a grid of cells each showing a frame of a sheet.
    pub fn tile_map(&self) -> Option<&TileMap> {
        self.components.iter().find_map(|c| match c {
            Component::TileMap(t) => Some(t),
            _ => None,
        })
    }

    /// The tile map component, if any, to change.
    pub fn tile_map_mut(&mut self) -> Option<&mut TileMap> {
        self.components.iter_mut().find_map(|c| match c {
            Component::TileMap(t) => Some(t),
            _ => None,
        })
    }

    /// The load of soil the entity carries, if any ([`crate::load`]).
    pub fn load(&self) -> Option<&SoilLoad> {
        self.components.iter().find_map(|c| match c {
            Component::Load(l) => Some(l),
            _ => None,
        })
    }

    /// The load of soil the entity carries, if any, to change.
    pub fn load_mut(&mut self) -> Option<&mut SoilLoad> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Load(l) => Some(l),
            _ => None,
        })
    }

    /// The plant component, if any, to change.
    pub fn plant_mut(&mut self) -> Option<&mut Plant> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Plant(p) => Some(p),
            _ => None,
        })
    }

    /// The `breakable` component, if any: what the entity breaks into.
    pub fn breakable(&self) -> Option<&Breakable> {
        self.components.iter().find_map(|c| match c {
            Component::Breakable(b) => Some(b),
            _ => None,
        })
    }

    /// The tool component, if any: the cutting edge the entity's body digs with
    /// ([`crate::tool`]).
    pub fn tool(&self) -> Option<&Tool> {
        self.components.iter().find_map(|c| match c {
            Component::Tool(t) => Some(t),
            _ => None,
        })
    }

    /// The `breakable` component, if any, to change.
    pub fn breakable_mut(&mut self) -> Option<&mut Breakable> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Breakable(b) => Some(b),
            _ => None,
        })
    }

    /// The tool component, if any, to change.
    pub fn tool_mut(&mut self) -> Option<&mut Tool> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Tool(t) => Some(t),
            _ => None,
        })
    }

    /// The `actuator_sound` component, if any: how the entity's actuator sounds while the
    /// world plays ([`crate::tool_sound::ActuatorSound`]).
    pub fn actuator_sound(&self) -> Option<&ActuatorSound> {
        self.components.iter().find_map(|c| match c {
            Component::ActuatorSound(s) => Some(s),
            _ => None,
        })
    }

    /// The `nav_link` component, if any: a ladder or a vault of the navigation mesh.
    pub fn nav_link(&self) -> Option<&NavLink> {
        self.components.iter().find_map(|c| match c {
            Component::NavLink(l) => Some(l),
            _ => None,
        })
    }

    /// The `nav_link` component, if any, to change.
    pub fn nav_link_mut(&mut self) -> Option<&mut NavLink> {
        self.components.iter_mut().find_map(|c| match c {
            Component::NavLink(l) => Some(l),
            _ => None,
        })
    }

    /// The `team` component, if any: the squad this entity is.
    pub fn team(&self) -> Option<&Team> {
        self.components.iter().find_map(|c| match c {
            Component::Team(t) => Some(t),
            _ => None,
        })
    }

    /// The `team` component, if any, to change.
    pub fn team_mut(&mut self) -> Option<&mut Team> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Team(t) => Some(t),
            _ => None,
        })
    }

    /// The `task` component, if any: what there is to do at this entity, for a worker.
    pub fn task(&self) -> Option<&Task> {
        self.components.iter().find_map(|c| match c {
            Component::Task(t) => Some(t),
            _ => None,
        })
    }

    /// The `task` component, if any, to change.
    pub fn task_mut(&mut self) -> Option<&mut Task> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Task(t) => Some(t),
            _ => None,
        })
    }

    /// The `worker` component, if any: a character that does tasks.
    pub fn worker(&self) -> Option<&Worker> {
        self.components.iter().find_map(|c| match c {
            Component::Worker(w) => Some(w),
            _ => None,
        })
    }

    /// The `worker` component, if any, to change.
    pub fn worker_mut(&mut self) -> Option<&mut Worker> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Worker(w) => Some(w),
            _ => None,
        })
    }

    /// The `material` component, if any: what the entity's surfaces are made of where a
    /// projectile meets them.
    pub fn made_of(&self) -> Option<&MadeOf> {
        self.components.iter().find_map(|c| match c {
            Component::Material(m) => Some(m),
            _ => None,
        })
    }

    /// The body component, if any: the entity is a rigid body while playing.
    pub fn body(&self) -> Option<&Body> {
        self.components.iter().find_map(|c| match c {
            Component::Body(b) => Some(b),
            _ => None,
        })
    }

    /// The `hit_zones` component, if any: the zones of a character's body that differ from
    /// the defaults. Whether the character has hit zones at all is [`Entity::has_zones`].
    pub fn hit_zones(&self) -> Option<&HitZones> {
        self.components.iter().find_map(|c| match c {
            Component::HitZones(z) => Some(z),
            _ => None,
        })
    }

    /// The body component, if any, to change.
    pub fn body_mut(&mut self) -> Option<&mut Body> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Body(b) => Some(b),
            _ => None,
        })
    }

    /// The joint component, if any: what holds the entity's body to another, or to the world,
    /// while playing.
    pub fn joint(&self) -> Option<&Joint> {
        self.components.iter().find_map(|c| match c {
            Component::Joint(j) => Some(j),
            _ => None,
        })
    }

    /// The joint component, if any, to change.
    pub fn joint_mut(&mut self) -> Option<&mut Joint> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Joint(j) => Some(j),
            _ => None,
        })
    }

    /// The vehicle component, if any: the entity's body on its wheels while playing.
    pub fn vehicle(&self) -> Option<&Vehicle> {
        self.components.iter().find_map(|c| match c {
            Component::Vehicle(v) => Some(v),
            _ => None,
        })
    }

    /// The vehicle component, if any, to change.
    pub fn vehicle_mut(&mut self) -> Option<&mut Vehicle> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Vehicle(v) => Some(v),
            _ => None,
        })
    }
    /// Whether the entity can be the door its `door` component says it is: it needs the
    /// solid box that is the panel, standing upright, and no `body`, `joint`, `vehicle` or
    /// `character`. The error is the sentence, for the world's check and for a command
    /// that gives the component (`door.add`).
    pub fn check_door(&self) -> Result<(), String> {
        // A door is a panel that swings about one of its edges by its own animation: it
        // needs the solid box that is the panel, standing upright.
        if Door::panel(self).is_none() {
            let why = match (self.shape(), self.orientation().is_upright()) {
                (None, _) => "the entity has no `shape`",
                (Some(_), false) => "the entity is tilted (a pitch or a roll)",
                (Some(shape), true) if shape.kind != crate::ShapeKind::Box => {
                    "its `shape` is not a box"
                }
                (Some(shape), true) if !shape.solid => "its `shape` is not solid",
                _ => "its `shape` has no width",
            };
            return Err(format!(
                "a door swings the panel its own solid box `shape` is, standing upright (x its \
                 width along the wall, z its thickness, y its height), about one of its edges; \
                 {why}: give it one such as {{\"type\": \"shape\", \"kind\": \"box\", \"size\": \
                 [0.9, 2, 0.04]}} or remove the `door`"
            ));
        }
        if self.body().is_some() || self.joint().is_some() || self.vehicle().is_some() {
            return Err(
                "a door swings by its own animation about its hinge, writing its panel's pose \
                 every tick; a rigid body would be pushed open by a walking character and a \
                 joint would be made again where the body stands. Take the `body`, the `joint` \
                 or the `vehicle` off, or the `door`"
                    .to_owned(),
            );
        }
        if self.tool().is_some() {
            return Err(
                "a door swings by its own animation and has no rigid body to dig with; take \
                 the `tool` off, or the `door`"
                    .to_owned(),
            );
        }
        if self.character().is_some() {
            return Err(
                "a character cannot be a door: a door is a panel that swings, a character \
                 walks; take one of the two off"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// The `door` component, if any: a panel that swings about one of its edges.
    pub fn door(&self) -> Option<&Door> {
        self.components.iter().find_map(|c| match c {
            Component::Door(d) => Some(d),
            _ => None,
        })
    }

    /// The `door` component, if any, to change.
    pub fn door_mut(&mut self) -> Option<&mut Door> {
        self.components.iter_mut().find_map(|c| match c {
            Component::Door(d) => Some(d),
            _ => None,
        })
    }

    /// The `plates` component, if any: the armour a character wears over zones of its body.
    pub fn plates(&self) -> Option<&Plates> {
        self.components.iter().find_map(|c| match c {
            Component::Plates(p) => Some(p),
            _ => None,
        })
    }

    /// Whether a round that meets this character asks where it hit: it has a `hit_zones` or a
    /// `plates` component (and a `character`). [`Entity::zones`] gives the zones.
    pub fn has_zones(&self) -> bool {
        self.character().is_some() && (self.hit_zones().is_some() || self.plates().is_some())
    }

    /// The zones of the character's body: what its `hit_zones` component says over the
    /// defaults ([`HitZones::effective`]), or the defaults alone for a character without the
    /// component. Empty for anything that is not a character.
    pub fn zones(&self) -> Vec<HitZone> {
        if self.character().is_none() {
            return Vec::new();
        }
        match self.hit_zones() {
            Some(z) => z.effective(),
            None => HitZone::defaults().to_vec(),
        }
    }

    /// Whether the entity has a `health` component that is used up.
    pub fn is_down(&self) -> bool {
        self.health().is_some_and(Health::is_down)
    }

    /// The entity's tags, empty without a `tags` component.
    pub fn tags(&self) -> &[String] {
        self.components
            .iter()
            .find_map(|c| match c {
                Component::Tags(t) => Some(t.tags.as_slice()),
                _ => None,
            })
            .unwrap_or(&[])
    }

    /// Whether the entity carries the tag `tag` (matched exactly).
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags().iter().any(|t| t == tag)
    }

    /// Adds `component`, replacing the existing component of the same type in place.
    pub fn set_component(&mut self, component: Component) {
        let kind = component.kind();
        match self.components.iter_mut().find(|c| c.kind() == kind) {
            Some(slot) => *slot = component,
            None => self.components.push(component),
        }
    }

    /// Puts `component` in the entity's list as [`Entity::set_component`] does, then
    /// validates the entity as it stands (an error names the field as the component was
    /// given) and, when it is valid, stores the rings of every prism the way the document
    /// keeps them ([`Shape::wind_rings`]). After an error the component is in place as it
    /// was given, as `set_component` leaves it.
    pub fn store_component(&mut self, component: Component) -> Result<(), WorldError> {
        self.set_component(component);
        self.validate()?;
        self.wind_prisms();
        Ok(())
    }

    /// Stores the rings of every prism the way the document keeps them
    /// ([`Shape::wind_rings`]): what an entity is made with, once it is validated, so that
    /// an error names the points as they were given.
    pub fn wind_prisms(&mut self) {
        for component in &mut self.components {
            if let Component::Shape(shape) = component {
                shape.wind_rings();
            }
        }
    }

    /// Removes and returns the component of type `kind` (one of [`Component::KINDS`]).
    pub fn remove_component(&mut self, kind: &str) -> Option<Component> {
        let index = self.components.iter().position(|c| c.kind() == kind)?;
        Some(self.components.remove(index))
    }

    /// Whether the entity is a fed weapon: an item whose container has a slot named `well`,
    /// that takes the magazines its launcher fires from.
    pub fn is_fed(&self) -> bool {
        self.item().is_some() && self.container().is_some_and(|c| c.slot("well").is_some())
    }

    /// The rules of weapons held as items (`docs/design/inventory.md`, *Weapons*): a
    /// character carries its weapons either as a `launcher` or `weapons`, or in the weapon
    /// slots of a container, never both; a fed launcher takes its capacity from its magazine
    /// item; a chamber and an empty reload belong to a fed launcher only.
    fn check_weapons(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.character().is_some() && self.container().is_some_and(Container::has_weapon_slots) {
            for kind in ["launcher", "weapons"] {
                if self.components.iter().any(|c| c.kind() == kind) {
                    return Err(ctx.invalid(
                        format!("components.{kind}"),
                        "set with a container with weapon slots",
                        format!(
                            "a character carries its weapons in the weapon slots of its \
                             `container` (items with a `launcher`) or in `{kind}`, not both; \
                             remove one of the two"
                        ),
                    ));
                }
            }
        }
        let Some(launcher) = self.launcher() else {
            return Ok(());
        };
        if !self.is_fed() {
            // `chamber` and `reload_empty_s` do nothing on a launcher without a magazine well.
            return Ok(());
        }
        if launcher.magazine != Launcher::DEFAULT_MAGAZINE {
            return Err(ctx.invalid(
                "launcher.magazine",
                launcher.magazine,
                "leave it out: a launcher with a magazine well takes its capacity from the \
                 magazine item in the well",
            ));
        }
        if let Some(well) = self.container().and_then(|c| c.slot("well"))
            && well.max_count != Some(1)
        {
            return Err(ctx.invalid(
                "container.slots[well].max_count",
                well.max_count.map_or("null".to_owned(), |n| n.to_string()),
                "a magazine well holds one magazine: set `max_count` to 1",
            ));
        }
        Ok(())
    }

    /// The rules of a `breakable` (`breaking.rs`): the pieces are cubes that share the volume
    /// of the entity's `shape`, so there must be one of a box, a sphere or a cylinder, and a
    /// character never breaks into pieces.
    fn check_breakable(&self, _breakable: &Breakable) -> Result<(), String> {
        if self.character().is_some() {
            return Err(
                "a character does not break into pieces; take the `breakable` off it".to_owned(),
            );
        }
        match self.shape().map(|shape| shape.kind) {
            Some(ShapeKind::Box | ShapeKind::Sphere | ShapeKind::Cylinder) => Ok(()),
            Some(ShapeKind::Prism) => Err(
                "the pieces share the volume of the entity's `shape`, and a prism's outline \
                 has no volume to share; give the entity a box, a sphere or a cylinder instead"
                    .to_owned(),
            ),
            None => Err(
                "the pieces share the volume of the entity's `shape`; add a `shape` (a box, a \
                 sphere or a cylinder) first, or remove the `breakable`"
                    .to_owned(),
            ),
        }
    }

    /// Checks every rule of the entity on its own: name length, finite position within
    /// 1e6 m per axis, finite rotation, pitch and roll within -180 to 180 degrees (both 0 on
    /// a character, which stands upright), the range
    /// of the scale on every axis, at most one component of each type, and each component's
    /// rules. The error names the entity id and the field.
    pub fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::entity(self.id);
        ctx.name("name", &self.name)?;
        for (axis, &v) in self.position.iter().enumerate() {
            ctx.range(
                || format!("position[{axis}]"),
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        ctx.finite("rotation_y_deg", self.rotation_y_deg)?;
        ctx.range(
            "pitch_deg",
            self.pitch_deg,
            -MAX_TILT_DEG,
            MAX_TILT_DEG,
            " degrees",
        )?;
        ctx.range(
            "roll_deg",
            self.roll_deg,
            -MAX_TILT_DEG,
            MAX_TILT_DEG,
            " degrees",
        )?;
        // A character walks and stands upright: the simulation moves it on the ground plane
        // and draws it as it faces, so a tilt of its own would be drawn and never collided.
        if self.character().is_some() && !self.orientation().is_upright() {
            let pitch = self.pitch_deg != 0.0;
            return Err(ctx.invalid(
                if pitch { "pitch_deg" } else { "roll_deg" },
                if pitch { self.pitch_deg } else { self.roll_deg },
                "a character stands upright: its pitch and its roll are 0 (a shape or a model \
                 can be tilted)",
            ));
        }
        // A prism that stands still stands upright too: its walls are met and drawn as
        // vertical planes over its outline. A box, a sphere or a cylinder can be tilted, and
        // a rigid prism is tilted by the physics as it tumbles (its hull is what is met). A
        // prism below a parent is tilted as its parent carries it (the simulation places a
        // child in its parent's frame, orientation included: a lantern's frame in somebody's
        // hands), so the rule holds for a prism of its own only.
        if self.parent.is_none()
            && self.body().is_none()
            && self
                .shape()
                .is_some_and(|shape| shape.kind == crate::ShapeKind::Prism)
            && !self.orientation().is_upright()
        {
            let pitch = self.pitch_deg != 0.0;
            return Err(ctx.invalid(
                if pitch { "pitch_deg" } else { "roll_deg" },
                if pitch { self.pitch_deg } else { self.roll_deg },
                "a prism stands upright: its pitch and its roll are 0 (a box, a sphere or a \
                 cylinder can be tilted, a prism with a `body` is tilted as it tumbles, and a \
                 prism below a parent as its parent is)",
            ));
        }
        self.scale.validate(ctx)?;
        if let Some(layer) = &self.layer {
            check_layer(ctx, layer)?;
        }
        if let Some(body) = self.body() {
            self.check_body(ctx, body)?;
        }
        // A joint holds a rigid body: without one there is nothing to join.
        if let Some(joint) = self.joint() {
            if self.body().is_none() {
                return Err(ctx.invalid(
                    "components.joint",
                    "set",
                    "a joint holds the entity's rigid body to another or to the world; add a \
                     `body` component first or remove the `joint`",
                ));
            }
            if joint.other == Some(self.id) {
                return Err(ctx.invalid(
                    "joint.other",
                    self.id,
                    "an entity cannot be jointed to itself; name another entity that has a \
                     `body` component, or leave `other` out to joint it to the world",
                ));
            }
        }
        // An actuator's sound is the sound of the entity's own actuator: a joint without one
        // gives nothing for it to sound by.
        if self.actuator_sound().is_some()
            && !self.joint().is_some_and(|joint| joint.actuator().is_some())
        {
            return Err(ctx.invalid(
                "components.actuator_sound",
                "set",
                "an actuator's sound is the sound of the entity's own `actuator`; give the \
                 entity's `joint` one, such as {\"kind\": \"revolute\", \"axis\": [0, 0, 1], \
                 \"actuator\": {\"speed_dps\": 30, \"max_torque_nm\": 6000}}, or remove the \
                 `actuator_sound`",
            ));
        }
        // A tool digs with the entity's rigid body: without one nothing moves the edge.
        if self.tool().is_some() && self.body().is_none() {
            return Err(ctx.invalid(
                "components.tool",
                "set",
                "a tool is the cutting edge of the entity's rigid body, moved by it while \
                 playing; add a `body` component first or remove the `tool`",
            ));
        }
        // A vehicle is the entity's rigid body on its wheels: without a body there is
        // nothing to drive.
        if self.vehicle().is_some() && self.body().is_none() {
            return Err(ctx.invalid(
                "components.vehicle",
                "set",
                "a vehicle is the entity's rigid body on wheels that are data; add a `body` \
                 component first (body.add) or remove the `vehicle`",
            ));
        }
        // A felled plant records the trunk that fell: the stump and the trunk are two
        // entities, so it is never the plant itself (the world checks that the trunk is in
        // it: `World::check_fellings`).
        if self
            .plant()
            .and_then(|plant| plant.felled.as_ref())
            .is_some_and(|felled| felled.trunk == Some(self.id))
        {
            return Err(ctx.invalid(
                "plant.felled.trunk",
                self.id,
                "a felled plant's trunk is another entity: name the entity the felling made \
                 (plant.fell makes it), or leave it out (`null`) when the trunk is gone",
            ));
        }
        if let Some(breakable) = self.breakable()
            && let Err(why) = self.check_breakable(breakable)
        {
            return Err(ctx.invalid("components.breakable", "set", why));
        }
        if self.door().is_some()
            && let Err(why) = self.check_door()
        {
            return Err(ctx.invalid("components.door", "set", why));
        }
        for (i, c) in self.components.iter().enumerate() {
            let kind = c.kind();
            if self
                .components
                .iter()
                .take(i)
                .any(|earlier| earlier.kind() == kind)
            {
                return Err(WorldError::DuplicateComponent {
                    entity: self.id,
                    kind: kind.to_string(),
                });
            }
        }
        for c in &self.components {
            c.validate(ctx)?;
        }
        if self.character().is_some() && self.launcher().is_some() && self.weapons().is_some() {
            return Err(ctx.invalid(
                "components.launcher",
                "set with weapons",
                "a character must have either `launcher` or `weapons`, not both",
            ));
        }
        self.check_weapons(ctx)?;
        // Hit zones and plates belong to a character, and a plate covers one of its zones.
        for kind in ["hit_zones", "plates"] {
            if self.components.iter().any(|c| c.kind() == kind) && self.character().is_none() {
                return Err(ctx.invalid(
                    format!("components.{kind}"),
                    "set",
                    format!(
                        "the `{kind}` component says where a round hits a character; add a \n                         `character` component first or remove it"
                    ),
                ));
            }
        }
        if let Some(plates) = self.plates() {
            plates.check_zones(ctx, &self.zones())?;
        }
        // A worker is a character: the simulation walks it to its tasks.
        if self.worker().is_some() && self.character().is_none() {
            return Err(ctx.invalid(
                "components.worker",
                "set",
                "a worker is a character that does tasks; add a `character` component first or \
                 remove the `worker`",
            ));
        }
        Ok(())
    }
}
