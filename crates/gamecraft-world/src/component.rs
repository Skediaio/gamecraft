//! Components: the typed pieces of data an entity carries.

use crate::WorldError;
use crate::audio::AudioZone;
use crate::body::{Body, HitZones, Plates};
use crate::breaking::Breakable;
use crate::cable::Cable;
use crate::camera::Camera;
use crate::combat::{Behaviour, Health, Launcher, Weapons};
use crate::decal::Decal;
use crate::door::Door;
use crate::effect::Effect;
use crate::error::Ctx;
use crate::felling::Felled;
use crate::glow::Glow;
use crate::inventory::{Container, Item, Magazine};
use crate::joint::Joint;
use crate::layers::Collision;
use crate::limits::LEAF_DENSITY_MAX_PER_M;
use crate::limits::{
    INTERACT_REACH_MAX_M, LIGHT_FLUX_MAX_LM, LIGHT_INTENSITY_MAX_CD, LIGHT_RANGE_MAX_M,
    MAX_DROP_MAX_M, MAX_DROP_MIN_M, MAX_NAME_CHARS, MAX_SLOPE_MAX_DEG, MAX_SLOPE_MIN_DEG, MAX_TAGS,
    MAX_TEXT_CHARS, SHAPE_SIZE_MAX_M, SHAPE_SIZE_MIN_M,
};
use crate::load::SoilLoad;
use crate::material::MadeOf;
use crate::model::Model;
use crate::nav_link::NavLink;
use crate::prism;
use crate::road::Road;
use crate::scale::Scale;
use crate::sprite::Sprite;
use crate::task::{Task, Worker};
use crate::team::Team;
use crate::tilemap::TileMap;
use crate::tool::Tool;
use crate::tool_sound::ActuatorSound;
use crate::treatment::Treatment;
use crate::vehicle::{SeatTaken, Vehicle};
use crate::water::Water;
use gamecraft_math::{Portable, deg_to_rad};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

/// One component of an entity. An entity has at most one component of each type.
///
/// In JSON a component is an object whose `type` field names the variant
/// (`{"type": "shape", ...}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
// The launcher's fields are many and plain data; boxing it would change every construction of a
// `Component::Launcher` in the workspace for a few hundred bytes of an enum held in vectors.
#[allow(clippy::large_enum_variant)]
pub enum Component {
    /// A simple solid: box, sphere, cylinder or prism (an extruded polygon).
    Shape(Shape),
    /// A plant grown by the plant library.
    Plant(Plant),
    /// A character that can walk, run and jump.
    Character(Character),
    /// A volume that tells when characters enter and leave it.
    Zone(Zone),
    /// Something a character can interact with.
    Interactable(Interactable),
    /// A point light.
    Light(Light),
    /// Free labels that triggers and queries filter by.
    Tags(Tags),
    /// Something that fires projectiles.
    Launcher(Launcher),
    /// Weapons carried in named slots.
    Weapons(Weapons),
    /// What hits take away.
    Health(Health),
    /// A small state machine that patrols, reacts and fires.
    Behaviour(Behaviour),
    /// A glTF model of a pack.
    Model(Model),
    /// A road lying on the terrain.
    Road(Road),
    /// An area covered by water at one level.
    Water(Water),
    /// A fixed camera at the entity's position, looking where it faces.
    Camera(Camera),
    /// A thin tube hanging between two points.
    Cable(Cable),
    /// A flat image lying on a surface: a stain, a poster. Decoration only.
    Decal(Decal),
    /// What the entity's surfaces are made of where a projectile meets them.
    Material(MadeOf),
    /// Where a round hits a character and what a hit costs there: the zones of its body.
    HitZones(HitZones),
    /// The armour a character wears over zones of its body: plates of materials.
    Plates(Plates),
    /// A rigid body the physics moves while playing.
    Body(Body),
    /// A volume with an environment: where the layers of a sound event tagged with it are
    /// heard. The window's sound reads it; the simulation does not.
    AudioZone(AudioZone),
    /// What a thing is as something to carry: mass, volume, tags, stacking.
    Item(Item),
    /// The ordered rounds of a magazine or a belt.
    Magazine(Magazine),
    /// Named slots that hold items.
    Container(Container),
    /// An off-mesh link: a ladder or a vault between two points of the navigation mesh.
    NavLink(NavLink),
    /// On which collision layer the entity's colliders are and which layers they collide
    /// with.
    Collision(Collision),
    /// What treating with an item does: its kind, the zones it goes on, its seconds and its
    /// effect (`treatment.rs`).
    Treatment(Treatment),
    /// A squad that acts together: a leader, its members and a spacing.
    Team(Team),
    /// What holds the entity's rigid body to another, or to the world, while playing.
    Joint(Joint),
    /// How the entity's actuator sounds while the world plays, beside its `joint`
    /// (`actuator_sound.rs`).
    ActuatorSound(ActuatorSound),
    /// A vehicle: the entity's rigid body on wheels that are data, driven by its input.
    Vehicle(Vehicle),
    /// A panel that swings about one of its edges: closed it blocks the doorway, open it
    /// does not (`door.rs`).
    Door(Door),
    /// A quad that glows: a lit window, a lamp, a sign, without a model. Decoration only.
    Glow(Glow),
    /// A standing emitter of particles: smoke from a fire, steam from a vent. Decoration only.
    Effect(Effect),
    /// What there is to do at the entity, for a worker: a kind of work and how long it takes
    /// (`task.rs`).
    Task(Task),
    /// A character that does tasks: the kinds of work it takes and how far it reaches
    /// (`task.rs`).
    Worker(Worker),
    /// A picture in the world: one frame of a sheet on a quad at the entity's position.
    /// Decoration only (`sprite.rs`).
    Sprite(Sprite),
    /// A grid of cells each showing a frame of a sheet, on the ground or upright. Decoration
    /// only (`tilemap.rs`). Its type in a file and in a command is `tilemap`, as its commands
    /// are named.
    #[serde(rename = "tilemap")]
    TileMap(TileMap),
    /// A load of soil the entity carries: how much, of which soil, and what it weighs
    /// (`load.rs`, `docs/design/soil.md`). Filled by `soil.take` and emptied by `soil.put`.
    Load(SoilLoad),
    /// A source of water that runs over the terrain (`docs/design/run-water.md`): water
    /// comes out of the entity onto the ground under it while the world plays.
    RunoffSource(crate::runoff::RunoffSource),
    /// What the entity breaks into when it is broken (`breaking.rs`): cubes that are rigid
    /// bodies, as many as it says, whose volumes add up to its shape's.
    Breakable(Breakable),
    /// The cutting edge a rigid body digs ground with: a bucket's or a blade's (`tool.rs`,
    /// `docs/design/soil.md`, *Tools*). Read by the simulation every tick the tool moves.
    Tool(Tool),
}

impl Component {
    /// Every component type name, in the order the engine lists them.
    pub const KINDS: [&'static str; 43] = [
        "shape",
        "plant",
        "character",
        "zone",
        "interactable",
        "light",
        "tags",
        "launcher",
        "weapons",
        "health",
        "behaviour",
        "model",
        "road",
        "water",
        "camera",
        "cable",
        "nav_link",
        "decal",
        "material",
        "hit_zones",
        "plates",
        "body",
        "audio_zone",
        "item",
        "magazine",
        "container",
        "collision",
        "treatment",
        "team",
        "joint",
        "vehicle",
        "door",
        "glow",
        "effect",
        "task",
        "worker",
        "sprite",
        "tilemap",
        "load",
        "runoff_source",
        "breakable",
        "tool",
        "actuator_sound",
    ];

    /// The type name of this component (`shape`, `plant`, `character`, `zone`,
    /// `interactable`, `light`, `tags`, `launcher`, `weapons`, `health`, `behaviour`, `model`, `road`,
    /// `water`, `camera`, `cable`, `nav_link`, `decal`, `material`, `hit_zones`, `plates`,
    /// `body`, `audio_zone`, `item`, `magazine`, `container`, `collision`, `treatment`,
    /// `team`, `joint`, `vehicle`, `door`, `glow`, `effect`, `task`, `worker`, `sprite`,
    /// `tilemap`, `load`, `runoff_source`, `breakable`, `tool` or `actuator_sound`),
    /// as in JSON.
    pub fn kind(&self) -> &'static str {
        match self {
            Component::Shape(_) => "shape",
            Component::Plant(_) => "plant",
            Component::Character(_) => "character",
            Component::Zone(_) => "zone",
            Component::Interactable(_) => "interactable",
            Component::Light(_) => "light",
            Component::Tags(_) => "tags",
            Component::Launcher(_) => "launcher",
            Component::Weapons(_) => "weapons",
            Component::Health(_) => "health",
            Component::Behaviour(_) => "behaviour",
            Component::Model(_) => "model",
            Component::Road(_) => "road",
            Component::Water(_) => "water",
            Component::Camera(_) => "camera",
            Component::Cable(_) => "cable",
            Component::Decal(_) => "decal",
            Component::Material(_) => "material",
            Component::HitZones(_) => "hit_zones",
            Component::Plates(_) => "plates",
            Component::Body(_) => "body",
            Component::AudioZone(_) => "audio_zone",
            Component::Item(_) => "item",
            Component::Magazine(_) => "magazine",
            Component::Container(_) => "container",
            Component::NavLink(_) => "nav_link",
            Component::Collision(_) => "collision",
            Component::Treatment(_) => "treatment",
            Component::Team(_) => "team",
            Component::Joint(_) => "joint",
            Component::ActuatorSound(_) => "actuator_sound",
            Component::Vehicle(_) => "vehicle",
            Component::Door(_) => "door",
            Component::Glow(_) => "glow",
            Component::Effect(_) => "effect",
            Component::Task(_) => "task",
            Component::Worker(_) => "worker",
            Component::Sprite(_) => "sprite",
            Component::TileMap(_) => "tilemap",
            Component::Load(_) => "load",
            Component::RunoffSource(_) => "runoff_source",
            Component::Breakable(_) => "breakable",
            Component::Tool(_) => "tool",
        }
    }

    /// Checks the component's own rules; `ctx` names the entity in errors.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        match self {
            Component::Shape(s) => s.validate(ctx),
            Component::Plant(p) => p.validate(ctx),
            Component::Character(c) => c.validate(ctx),
            Component::Zone(z) => z.validate(ctx),
            Component::Interactable(i) => i.validate(ctx),
            Component::Light(l) => l.validate(ctx),
            Component::Tags(t) => t.validate(ctx),
            Component::Launcher(l) => l.validate(ctx),
            Component::Weapons(w) => w.validate(ctx),
            Component::Health(h) => h.validate(ctx),
            Component::Behaviour(b) => b.validate(ctx),
            Component::Model(m) => m.validate(ctx),
            Component::Road(r) => r.validate(ctx),
            Component::Water(w) => w.validate(ctx),
            Component::Camera(c) => c.validate(ctx),
            Component::Cable(c) => c.validate(ctx),
            Component::Decal(d) => d.validate(ctx),
            Component::Material(m) => m.validate(ctx),
            Component::HitZones(z) => z.validate(ctx),
            Component::Plates(p) => p.validate(ctx),
            Component::Body(b) => b.validate(ctx),
            Component::AudioZone(z) => z.validate(ctx),
            Component::Item(i) => i.validate(ctx),
            Component::Magazine(m) => m.validate(ctx),
            Component::Container(c) => c.validate(ctx),
            Component::NavLink(l) => l.validate(ctx),
            Component::Collision(c) => c.validate(ctx),
            Component::Treatment(t) => t.validate(ctx),
            Component::Team(t) => t.validate(ctx),
            Component::Joint(j) => j.validate(ctx),
            Component::ActuatorSound(s) => s.validate(ctx),
            Component::Vehicle(v) => v.validate(ctx),
            Component::Door(d) => d.validate(ctx),
            Component::Glow(g) => g.validate(ctx),
            Component::Effect(e) => e.validate(ctx),
            Component::Task(t) => t.validate(ctx),
            Component::Worker(w) => w.validate(ctx),
            Component::Sprite(s) => s.validate(ctx),
            Component::TileMap(t) => t.validate(ctx),
            Component::Load(l) => l.validate(ctx),
            Component::RunoffSource(source) => source.validate(ctx, "runoff_source"),
            Component::Breakable(b) => b.validate(ctx),
            Component::Tool(t) => t.validate(ctx),
        }
    }
}

/// The geometric kind of a [`Shape`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    /// An axis-aligned box (before the entity's rotation) of extent `size`.
    Box,
    /// A sphere; `size` holds its diameter three times.
    Sphere,
    /// An upright cylinder; `size` is `[diameter, height, diameter]`.
    Cylinder,
    /// A prism standing upright on the entity's position: its `outline` (and `holes`)
    /// extruded over `height_m` ([`crate::prism`]). A fixed collider; a rigid body too when
    /// its outline is convex and has no holes (2026-12-08), met as the hull of its extrusion.
    /// The last kind: the ones before keep their number, as a far level's content hash
    /// writes it.
    Prism,
}

impl ShapeKind {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Box => "box",
            ShapeKind::Sphere => "sphere",
            ShapeKind::Cylinder => "cylinder",
            ShapeKind::Prism => "prism",
        }
    }
}

fn default_shape_size() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}

fn default_shape_color() -> [f32; 3] {
    [0.8, 0.8, 0.8]
}

/// The default of a flag that is on ([`Shape::visible`], [`Model::visible`]).
pub(crate) fn default_true() -> bool {
    true
}

/// Bit equality: only the exact default (`true`) is left out, so `false` reads back the same
/// and a world that never turns the flag off keeps its text.
pub(crate) fn is_true(v: &bool) -> bool {
    *v
}

/// A simple solid standing on the entity's position (its base is the bottom centre), drawn
/// unless `visible` is false (a collision helper inside a model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    /// Box, sphere or cylinder.
    pub kind: ShapeKind,
    /// Bounding extent `[x, y, z]` in metres, before the entity's scale. A sphere needs all
    /// three equal (its diameter); a cylinder needs x == z (its diameter) and y is its height.
    /// Default `[1, 1, 1]`.
    #[serde(default = "default_shape_size")]
    pub size: [f64; 3],
    /// Linear RGB, each channel 0 to 1. Default light grey `[0.8, 0.8, 0.8]`.
    #[serde(default = "default_shape_color")]
    pub color: [f32; 3],
    /// Whether it collides. Default true.
    #[serde(default = "default_true")]
    pub solid: bool,
    /// Whether it is drawn. `false`: a collision helper, drawn nowhere (not by the renderer,
    /// not in the far levels of a cell), that still collides and still counts for rays, lines
    /// of sight and projectiles. Default true; written only when it is false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
    /// A prism's outline: `[x, z]` points in the entity's own frame, metres before the entity's
    /// scale (x by its x scale, z by its z scale), 3 to 256 of them, consecutive points at
    /// least 0.01 m apart (the last and the first included), a simple polygon that does not
    /// cross itself within ±10000 m of the entity's position, enclosing at least 0.01 m2. It
    /// runs counter-clockwise as the algebra counts it in (x, z); one given the other way
    /// round is reversed when it is stored ([`Shape::wind_rings`]). A prism reads no `size`:
    /// its width is its outline's. Empty for every other kind, and written only when it is
    /// not empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<[f64; 2]>,
    /// A prism's holes: each an outline like `outline` that lies inside it, not touching it or
    /// another hole (a courtyard); each runs clockwise, and one given the other way round is
    /// reversed when it is stored. At most 16, and 512 points in the outline and the holes
    /// together. Empty for every other kind, and written only when it is not empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// A prism's height: metres before the entity's y scale, 0.001 to 10000; the prism stands
    /// on the entity's position. Left out for every other kind, and written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f64>,
    /// Where the bottom of a prism meets the ground ([`crate::prism::Base`]): `flat`, its
    /// entity's base, or `terrain`, the ground under each corner of its rings (a building on
    /// a hillside), its roof where it was. A prism on the terrain stands still (never a
    /// `body`). Left out for every other kind and for a flat prism, and written only when it
    /// is `terrain`.
    #[serde(default, skip_serializing_if = "prism::Base::is_flat")]
    pub base: prism::Base,
}

impl Default for Shape {
    /// A solid light grey box of 1 m.
    fn default() -> Self {
        Shape {
            kind: ShapeKind::Box,
            size: default_shape_size(),
            color: default_shape_color(),
            solid: true,
            visible: true,
            outline: Vec::new(),
            holes: Vec::new(),
            height_m: None,
            base: prism::Base::Flat,
        }
    }
}

/// The collider a [`Shape`] component gives its entity, in metres in the entity's frame
/// (its base is the origin): one place for what the simulation's physics builds a body or a
/// fixed collider from, and for the volume a body's default mass is worked out from, so the
/// document's check and the simulation agree to the bit.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeCollider {
    /// A box: half its extents along the entity's own x, y and z.
    Cuboid {
        /// Half the extents, metres.
        half: [f64; 3],
    },
    /// A ball.
    Ball {
        /// The radius, metres.
        radius: f64,
    },
    /// A cylinder standing on the entity's own y axis.
    Cylinder {
        /// Half its height, metres.
        half_height: f64,
        /// Its radius, metres.
        radius: f64,
    },
    /// A prism: its rings in the entity's frame, scaled ([`crate::prism::rings_of`]: the
    /// outline counter-clockwise, every hole clockwise), from its base `2 * half_height`
    /// high, and the solid's area on the ground.
    Prism {
        /// The outline, then each hole.
        rings: Vec<Vec<[f64; 2]>>,
        /// Half its height, metres.
        half_height: f64,
        /// The area between the outline and its holes, square metres.
        area_m2: f64,
    },
}

impl ShapeCollider {
    /// The collider of `shape` on an entity of `scale`, and the centre of that collider in
    /// the entity's frame: sized by `size * scale`, a round shape as wide along z as along x
    /// (by the middle of the three scales), as the solids the characters meet are. The same
    /// products in the same order as before this type existed, so no hash moves.
    pub fn of(shape: &Shape, scale: Scale) -> (ShapeCollider, [f64; 3]) {
        let [sx, sy, sz] = scale.times(shape.size);
        match shape.kind {
            ShapeKind::Box => (
                ShapeCollider::Cuboid {
                    half: [sx / 2.0, sy / 2.0, sz / 2.0],
                },
                [0.0, sy / 2.0, 0.0],
            ),
            ShapeKind::Cylinder => {
                let round = scale.middle() * shape.size[0];
                (
                    ShapeCollider::Cylinder {
                        half_height: sy / 2.0,
                        radius: round / 2.0,
                    },
                    [0.0, sy / 2.0, 0.0],
                )
            }
            ShapeKind::Sphere => {
                let round = scale.middle() * shape.size[0];
                (
                    ShapeCollider::Ball {
                        radius: round / 2.0,
                    },
                    [0.0, round / 2.0, 0.0],
                )
            }
            // The document refuses a prism without a height: nothing to size one by.
            ShapeKind::Prism => {
                let height = shape.height_m.unwrap_or(0.0) * scale.y;
                let (rings, area_m2) =
                    prism::rings_of(&shape.outline, &shape.holes, [scale.x, scale.z]);
                (
                    ShapeCollider::Prism {
                        rings,
                        half_height: height / 2.0,
                        area_m2,
                    },
                    [0.0, height / 2.0, 0.0],
                )
            }
        }
    }

    /// Its volume, cubic metres: the library's own sums, in its order, so that a body of the
    /// volume's mass is the body the physics spike stepped.
    pub fn volume_m3(&self) -> f64 {
        match *self {
            ShapeCollider::Cuboid { half: [hx, hy, hz] } => hx * hy * hz * 8.0,
            ShapeCollider::Ball { radius } => {
                core::f64::consts::PI * radius * radius * radius * 4.0 / 3.0
            }
            ShapeCollider::Cylinder {
                half_height,
                radius,
            } => core::f64::consts::PI * radius * radius * half_height * 2.0,
            ShapeCollider::Prism {
                half_height,
                area_m2,
                ..
            } => area_m2 * half_height * 2.0,
        }
    }
}

impl Shape {
    /// The rules of the shape on its own ([`crate::Entity::validate`]): its size, its rings
    /// when it is a prism, and its colour.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (axis, &v) in self.size.iter().enumerate() {
            ctx.range(
                || format!("shape.size[{axis}]"),
                v,
                SHAPE_SIZE_MIN_M,
                SHAPE_SIZE_MAX_M,
                " metres",
            )?;
        }
        if self.kind != ShapeKind::Prism {
            // Only a prism has an outline, holes and a height of its own.
            if !self.outline.is_empty() {
                return Err(ctx.invalid(
                    "shape.outline",
                    format!("{} points", self.outline.len()),
                    "only a prism has an outline: give \"kind\": \"prism\" and \"height_m\", \
                     or leave the outline out",
                ));
            }
            if !self.holes.is_empty() {
                return Err(ctx.invalid(
                    "shape.holes",
                    format!("{} holes", self.holes.len()),
                    "only a prism has holes: give \"kind\": \"prism\" and \"height_m\", or \
                     leave them out",
                ));
            }
            if let Some(height) = self.height_m {
                return Err(ctx.invalid(
                    "shape.height_m",
                    height,
                    "only a prism has a height of its own: a box's or a cylinder's is size[1] \
                     and a sphere's its diameter; leave it out",
                ));
            }
            if !self.base.is_flat() {
                return Err(ctx.invalid(
                    "shape.base",
                    format!("\"{}\"", self.base.name()),
                    "only a prism has a base: give \"kind\": \"prism\" and \"height_m\", or \
                     leave the base out",
                ));
            }
        }
        let [x, y, z] = self.size;
        match self.kind {
            ShapeKind::Box => {}
            ShapeKind::Prism => {
                let Some(height) = self.height_m else {
                    return Err(ctx.invalid(
                        "shape.height_m",
                        "left out",
                        "a prism needs its height in metres, for example 3",
                    ));
                };
                ctx.range(
                    "shape.height_m",
                    height,
                    SHAPE_SIZE_MIN_M,
                    SHAPE_SIZE_MAX_M,
                    " metres",
                )?;
                prism::check(&self.outline, &self.holes).map_err(|fault| {
                    ctx.invalid(
                        || format!("shape.{}", fault.field()),
                        &fault.value,
                        &fault.expected,
                    )
                })?;
            }
            ShapeKind::Sphere => {
                if x != y || y != z {
                    return Err(ctx.invalid(
                        "shape.size",
                        format!("[{x}, {y}, {z}]"),
                        "a sphere needs all three sizes equal (its diameter), \
                         for example [d, d, d]",
                    ));
                }
            }
            ShapeKind::Cylinder => {
                if x != z {
                    return Err(ctx.invalid(
                        "shape.size",
                        format!("[{x}, {y}, {z}]"),
                        "a cylinder needs size[0] == size[2] (its diameter) and size[1] is \
                         its height, for example [d, h, d]",
                    ));
                }
            }
        }
        for (channel, &c) in self.color.iter().enumerate() {
            ctx.range(
                || format!("shape.color[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        Ok(())
    }

    /// What the shape measures along the entity's own axes at scale 1, metres: a box's
    /// `size`; a sphere's diameter on every axis; a cylinder's diameter, its height and its
    /// diameter; a prism's box around its outline, its height and that box's depth. What a
    /// far level, a light, a camera or a spawn take as its extent.
    pub fn extent(&self) -> [f64; 3] {
        match self.kind {
            ShapeKind::Box => self.size,
            ShapeKind::Sphere => [self.size[0]; 3],
            ShapeKind::Cylinder => [self.size[0], self.size[1], self.size[0]],
            ShapeKind::Prism => {
                let (lo, hi) = prism::bounds(std::slice::from_ref(&self.outline))
                    .unwrap_or(([0.0; 2], [0.0; 2]));
                [hi[0] - lo[0], self.height_m.unwrap_or(0.0), hi[1] - lo[1]]
            }
        }
    }

    /// Stores a prism's rings the way the document keeps them: the outline counter-clockwise
    /// and every hole clockwise. A ring given the other way round is reversed here, once, so
    /// that the document of a prism is the same however it was drawn (it diffs and merges);
    /// `entity.add` says in a note when that happened. Any other kind is left as it is.
    pub fn wind_rings(&mut self) {
        if self.kind != ShapeKind::Prism {
            return;
        }
        self.outline = prism::counter_clockwise(std::mem::take(&mut self.outline));
        for hole in &mut self.holes {
            if !prism::is_clockwise(hole) {
                hole.reverse();
            }
        }
    }

    /// A prism's rings in the entity's frame, scaled by the entity's `scale`, as every
    /// consumer reads them ([`crate::prism::rings_of`]); empty for any other kind.
    pub fn prism_rings(&self, scale: Scale) -> Vec<Vec<[f64; 2]>> {
        match ShapeCollider::of(self, scale).0 {
            ShapeCollider::Prism { rings, .. } => rings,
            _ => Vec::new(),
        }
    }

    /// The bottom of this prism on `entity` over the ground `field`, as the heights of its
    /// corners in the entity's own frame ([`crate::prism::bottoms`]): empty for a prism on its
    /// base, whatever `field` is; for one on the terrain, the ground under each corner of its
    /// rings (scaled, turned by the entity and moved to it) less the entity's base, and the
    /// base itself where `field` is `None` or has no ground under a corner. The physics, the
    /// rays and the renderer ask it here, so they meet and draw the same bottom.
    pub fn bottoms_on(
        &self,
        entity: &crate::Entity,
        field: Option<&crate::HeightField>,
    ) -> prism::Bottoms {
        if self.kind != ShapeKind::Prism || self.base.is_flat() {
            return Vec::new();
        }
        let rings = self.prism_rings(entity.scale);
        let height = self.height_m.unwrap_or(0.0) * entity.scale.y;
        let orientation = entity.orientation();
        let [px, py, pz] = entity.position;
        let mut ground = |[lx, lz]: prism::Point| -> Option<f64> {
            let turned = orientation.turn([lx, 0.0, lz]);
            field?
                .height_at(px + turned[0], pz + turned[2])
                .map(|g| g - py)
        };
        prism::bottoms(&rings, self.base, height, &mut ground)
    }

    /// The surface of this prism on `entity` over the ground `field` ([`Self::bottoms_on`]):
    /// its walls and its roof, and with `floor` its floor ([`crate::prism::PrismMesh`]), in
    /// the entity's own frame. `Err`, with the sentence, for rings the document should have
    /// refused.
    pub fn surface(
        &self,
        entity: &crate::Entity,
        field: Option<&crate::HeightField>,
        floor: bool,
    ) -> Result<prism::PrismMesh, String> {
        let rings = self.prism_rings(entity.scale);
        let height = self.height_m.unwrap_or(0.0) * entity.scale.y;
        let bottoms = self.bottoms_on(entity, field);
        if floor {
            prism::PrismMesh::build_on(&rings, height, &bottoms)
        } else {
            prism::PrismMesh::build_surface_on(&rings, height, &bottoms)
        }
    }

    /// The convex hull of this prism's extrusion: its scaled outline at its base and at its
    /// height, in the entity's own frame ([`crate::ConvexHull::build`]). What a rigid prism's
    /// body is met as, and what its mass is worked out from. `Err` for an outline with fewer
    /// than three different corners or without a finite height. The hull of a concave outline
    /// fills its corners, which is why the document refuses such a one a `body`
    /// ([`crate::Entity::check_prism_body`]).
    pub fn extrusion(&self, scale: Scale) -> Result<crate::ConvexHull, crate::HullError> {
        let rings = self.prism_rings(scale);
        let height = self.height_m.unwrap_or(0.0) * scale.y;
        let mut points: Vec<[f64; 3]> = Vec::new();
        if let Some(outline) = rings.first() {
            points.reserve(2 * outline.len());
            for &[x, z] in outline {
                points.push([x, 0.0, z]);
                points.push([x, height, z]);
            }
        }
        crate::ConvexHull::build(&points)
    }
}

fn default_growth() -> f64 {
    1.0
}

/// A plant, grown deterministically by the plant library from its species and seed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plant {
    /// An id of the plant library (`quercus-robur`); not checked against the library here.
    pub species: String,
    /// Seed of this individual's shape. Default 0.
    #[serde(default)]
    pub seed: u64,
    /// Growth stage in (0, 1]; 1 is mature. Default 1.
    #[serde(default = "default_growth")]
    pub growth: f64,
    /// How thick the leaves of this one plant are against a line of sight, per metre inside
    /// its crown, in place of its species' density (a sparse hedge, a bush clipped thin): the
    /// share of a line's visibility left after `d` metres in it is `exp(-leaf_density_per_m *
    /// d)`; 0 hides nothing. Default None (the species' own, as `species.list` says).
    /// Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_density_per_m: Option<f64>,
    /// The felling of the plant, once its trunk was cut (`felling.rs`): the way the trunk
    /// fell, the entity it became and whether it still hangs on the stump. Default None (the
    /// plant stands whole); written only when set. A felled plant has no crown and no trunk
    /// column any more: its `shape` is its stump.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub felled: Option<Felled>,
}

impl Plant {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.species.trim().is_empty() {
            return Err(ctx.invalid(
                "plant.species",
                "empty",
                "it must name a species of the plant library, such as \"quercus-robur\"",
            ));
        }
        ctx.name("plant.species", &self.species)?;
        if !(self.growth.is_finite() && self.growth > 0.0 && self.growth <= 1.0) {
            return Err(ctx.invalid(
                "plant.growth",
                self.growth,
                "it must be above 0 and at most 1 (1 is mature)",
            ));
        }
        if let Some(d) = self.leaf_density_per_m {
            ctx.range(
                "plant.leaf_density_per_m",
                d,
                0.0,
                LEAF_DENSITY_MAX_PER_M,
                " per metre",
            )?;
        }
        if let Some(felled) = &self.felled {
            felled.validate(ctx)?;
        }
        Ok(())
    }
}

/// A character: a capsule that walks, runs and jumps, driven by input records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Character {
    /// Standing height, metres. Default 1.8.
    pub height_m: f64,
    /// Capsule radius, metres; at most half the height. Default 0.3.
    pub radius_m: f64,
    /// Eye height above the feet, metres; at most the height. Default 1.65.
    pub eye_height_m: f64,
    /// Walking speed, metres per second. Default 1.6.
    pub walk_speed_mps: f64,
    /// Running speed, metres per second. Default 5.0.
    pub run_speed_mps: f64,
    /// Upward speed at the start of a jump, metres per second. Default 4.5.
    pub jump_speed_mps: f64,
    /// Steepest walkable slope, degrees, 1 to 89. Default 45.
    pub max_slope_deg: f64,
    /// How far it reaches for things it takes, puts or loots, metres from its eye, above 0
    /// and at most 10. Left out: 2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach_m: Option<f64>,
    /// What the mass it carries does to its speed, sway and fatigue; left out: nothing
    /// (`docs/design/inventory.md`, *Weight*).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load: Option<crate::transfer::Load>,
    /// The moves, pick ups and drops it has under way, the one running first: state of a
    /// playing world, written only while there are any (`docs/design/inventory.md`,
    /// *Transfer*).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub transfers: Vec<crate::transfer::Transfer>,
    /// What it crosses where nobody walks, over the navigation mesh: any of `drop` (a jump
    /// down), `ladder` and `vault`, each once. Left out: a jump down only; `[]`: nothing, it
    /// walks (`docs/design/navigation.md`, *The agent*). A door is not said here: a character
    /// crosses whatever door is unlocked, or it holds the key of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can: Option<Vec<crate::nav_link::LinkKind>>,
    /// The deepest it jumps down, metres, above 0 and at most 10. Left out: 2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_drop_m: Option<f64>,
    /// That it swims in deep water, how fast and how deep its body hangs
    /// (`docs/design/water.md`, *Swimming*). Left out: it does not swim, and water deeper
    /// than it wades is refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swim: Option<crate::swim::Swim>,
    /// How its jump feels, for a platformer: a grace after an edge, and the gravities of a
    /// rise let go and of a fall (`crate::jump`, `docs/design/falls.md`, *A platformer's
    /// jump*). Left out: it jumps while grounded, under the world's gravity, as it always did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump: Option<crate::jump::Jump>,
    /// That it takes a light rigid body in its hands and throws it, with the mass limit and
    /// the throw's speeds, charge and upward bias (`crate::throw`,
    /// `docs/design/physics.md`, *Pick up and throw*). Left out: it takes nothing, as every
    /// character did before the block existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub throw: Option<crate::throw::Throw>,
    /// That it takes hold of a character that is down and drags it by its shoulders, at a
    /// share of its walk (`crate::drag`, `docs/design/physics.md`, *Dragging a body*; since
    /// 2026-12-29). Left out: it takes hold of nothing, as every character did before the
    /// block existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag: Option<crate::drag::Drag>,
    /// How far its sight line wanders while it holds a launcher, by stance
    /// (`crate::sway`, `docs/design/ballistics.md`, *The sway of the sight line*). Left out:
    /// the engine's numbers (2, 1.2 and 0.5 mrad standing, crouched and prone).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sway: Option<crate::sway::Sway>,
    /// What it vaults or climbs, and whether its jump asks for a vault first (`crate::vault`,
    /// `docs/design/vault.md`). Left out: the engine's numbers, on a press of `vault` alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault: Option<crate::vault::Vault>,
    /// That its body falls when it goes down, what it weighs and how hard a round pushes it
    /// (`crate::collapse`, `docs/design/death.md`). Left out: it lies on its left side at once,
    /// as every character did before the block existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapse: Option<crate::collapse::Collapse>,
    /// Where its body lies, while a kept world holds it down (`crate::collapse::Lies`): written
    /// by `sim.stop {keep: true}` and read by a start, as `seated` is. Left out: nowhere yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lies: Option<crate::collapse::Lies>,
    /// That it is drawn: its model, else its capsule. `false` (since 2026-12-07): it draws
    /// nothing, as a hidden model or shape does, and still walks, collides, sits in a vehicle
    /// and is followed by the camera: the unseen driver of a car (`entity.set {visible}`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
    /// Where it sits, while a kept world holds it seated in a vehicle (since 2026-12-20;
    /// `docs/design/physics.md`, *Seats*): the vehicle and its seat by id
    /// ([`SeatTaken`]). `sim.stop {keep: true}` writes it for every character the run left in
    /// a seat, and a start reads it: the character begins seated there, posed and seen from
    /// the seat as it was. While the world plays the running document has none of it: who
    /// sits where is the run's state (`entity.get`'s `seated`). The vehicle must be in the
    /// world with that seat, and one seat holds one character ([`crate::World::validate`]).
    /// Left out: it sits nowhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seated: Option<SeatTaken>,
    /// The body it drags, while a kept world holds the hold (since 2026-12-29;
    /// `docs/design/physics.md`, *Dragging a body*): the character it has taken hold of, by
    /// id. `sim.stop {keep: true}` writes it for every character the run left dragging, and a
    /// start reads it: the hold begins where the run stopped. While the world plays the running
    /// document has none of it: who drags whom is the run's state (`entity.get`'s
    /// `dragging`). The body must be a character of the world, not the one that drags it, and
    /// a body is dragged by one character ([`crate::World::validate`]). Left out: it drags
    /// nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dragging: Option<crate::EntityId>,
}

impl Default for Character {
    fn default() -> Self {
        Character {
            height_m: 1.8,
            radius_m: 0.3,
            eye_height_m: 1.65,
            walk_speed_mps: 1.6,
            run_speed_mps: 5.0,
            jump_speed_mps: 4.5,
            max_slope_deg: 45.0,
            reach_m: None,
            load: None,
            transfers: Vec::new(),
            can: None,
            max_drop_m: None,
            swim: None,
            jump: None,
            throw: None,
            drag: None,
            sway: None,
            vault: None,
            collapse: None,
            lies: None,
            visible: true,
            seated: None,
            dragging: None,
        }
    }
}

impl Character {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.positive("character.height_m", self.height_m, " metres")?;
        ctx.positive("character.radius_m", self.radius_m, " metres")?;
        ctx.positive("character.eye_height_m", self.eye_height_m, " metres")?;
        ctx.positive(
            "character.walk_speed_mps",
            self.walk_speed_mps,
            " metres per second",
        )?;
        ctx.positive(
            "character.run_speed_mps",
            self.run_speed_mps,
            " metres per second",
        )?;
        ctx.positive(
            "character.jump_speed_mps",
            self.jump_speed_mps,
            " metres per second",
        )?;
        ctx.range(
            "character.max_slope_deg",
            self.max_slope_deg,
            MAX_SLOPE_MIN_DEG,
            MAX_SLOPE_MAX_DEG,
            " degrees",
        )?;
        if self.radius_m * 2.0 > self.height_m {
            return Err(ctx.invalid(
                "character.radius_m",
                self.radius_m,
                format!(
                    "it must be at most half of character.height_m {} (at most {})",
                    self.height_m,
                    self.height_m / 2.0
                ),
            ));
        }
        if self.eye_height_m > self.height_m {
            return Err(ctx.invalid(
                "character.eye_height_m",
                self.eye_height_m,
                format!("it must be at most character.height_m {}", self.height_m),
            ));
        }
        if let Some(reach) = self.reach_m {
            ctx.range(
                "character.reach_m",
                reach,
                crate::transfer::REACH_MIN_M,
                crate::transfer::REACH_MAX_M,
                " metres",
            )?;
        }
        if let Some(seated) = &self.seated
            && !crate::limits::is_action_name(&seated.seat)
        {
            return Err(ctx.invalid(
                "character.seated.seat",
                format!("{:?}", seated.seat),
                "it must be 1 to 64 characters, a lowercase letter, then lowercase letters, \
                 digits and `_`, as a seat's id is (such as `driver`); name one of the \
                 vehicle's seats, or take `seated` off the character",
            ));
        }
        if let Some(can) = &self.can {
            for (i, kind) in can.iter().enumerate() {
                if *kind == crate::nav_link::LinkKind::Door {
                    return Err(ctx.invalid(
                        format!("character.can[{i}]"),
                        kind.name(),
                        "a character crosses a door whenever it is unlocked or it holds the \
                         key, whatever `can` says; name drop, ladder or vault, or leave the \
                         door out",
                    ));
                }
                if can.iter().take(i).any(|seen| seen == kind) {
                    return Err(ctx.invalid(
                        format!("character.can[{i}]"),
                        kind.name(),
                        "each kind appears once in character.can",
                    ));
                }
            }
        }
        if let Some(drop) = self.max_drop_m {
            ctx.range(
                "character.max_drop_m",
                drop,
                MAX_DROP_MIN_M,
                MAX_DROP_MAX_M,
                " metres",
            )?;
        }
        if let Some(swim) = &self.swim {
            swim.validate(ctx, self.eye_height_m)?;
        }
        if let Some(jump) = &self.jump {
            jump.validate(ctx)?;
        }
        if let Some(throw) = &self.throw {
            throw.validate(ctx)?;
        }
        if let Some(drag) = &self.drag {
            drag.validate(ctx)?;
        }
        if let Some(load) = &self.load {
            load.validate(ctx)?;
        }
        if let Some(sway) = &self.sway {
            sway.validate(ctx)?;
        }
        if let Some(vault) = &self.vault {
            vault.validate(ctx)?;
        }
        if let Some(collapse) = &self.collapse {
            collapse.validate(ctx)?;
        }
        if let Some(lies) = &self.lies {
            lies.validate(ctx)?;
        }
        crate::transfer::validate_transfers(ctx, &self.transfers)
    }
}

/// The footprint of a [`Zone`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoneShape {
    /// An upright cylinder of radius `radius_m`.
    #[default]
    Circle,
    /// A box of `size` `[x, z]`, turned by the entity's yaw.
    Box,
}

impl ZoneShape {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ZoneShape::Circle => "circle",
            ZoneShape::Box => "box",
        }
    }
}

/// A volume standing on the entity's position: an upright cylinder, or a box turned by the
/// entity's `rotation_y_deg`, `height_m` tall. Its sizes are multiplied by the entity's scale.
/// A character whose body (feet to feet + height) overlaps it vertically and whose position
/// lies in its footprint is inside; entering and leaving produce `enter` and `leave` events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Zone {
    /// `circle` or `box`. Default `circle`.
    pub shape: ZoneShape,
    /// Radius of a circle, metres (ignored by a box). Default 2.
    pub radius_m: f64,
    /// Extent `[x, z]` of a box, metres (ignored by a circle). Default `[4, 4]`.
    pub size: [f64; 2],
    /// Height above the entity's position, metres. Default 3.
    pub height_m: f64,
}

impl Default for Zone {
    fn default() -> Self {
        Zone {
            shape: ZoneShape::Circle,
            radius_m: 2.0,
            size: [4.0, 4.0],
            height_m: 3.0,
        }
    }
}

impl Zone {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "zone.radius_m",
            self.radius_m,
            SHAPE_SIZE_MIN_M,
            SHAPE_SIZE_MAX_M,
            " metres",
        )?;
        for (axis, &v) in self.size.iter().enumerate() {
            ctx.range(
                || format!("zone.size[{axis}]"),
                v,
                SHAPE_SIZE_MIN_M,
                SHAPE_SIZE_MAX_M,
                " metres",
            )?;
        }
        ctx.range(
            "zone.height_m",
            self.height_m,
            SHAPE_SIZE_MIN_M,
            SHAPE_SIZE_MAX_M,
            " metres",
        )
    }
}

/// Something a character can interact with: a character whose input asks to interact, whose
/// eye is within `reach_m` of it and who faces it (within 45 degrees) produces an `interact`
/// event for the nearest such entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Interactable {
    /// How far from the character's eye it can be reached, metres, above 0 and at most 100.
    /// Default 2.
    pub reach_m: f64,
    /// What a player is told they can do (`Light the beacon`). Default empty.
    pub prompt: String,
}

impl Default for Interactable {
    fn default() -> Self {
        Interactable {
            reach_m: 2.0,
            prompt: String::new(),
        }
    }
}

impl Interactable {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !(self.reach_m.is_finite() && self.reach_m > 0.0 && self.reach_m <= INTERACT_REACH_MAX_M)
        {
            return Err(ctx.invalid(
                "interactable.reach_m",
                self.reach_m,
                format!("it must be above 0 and at most {INTERACT_REACH_MAX_M} metres"),
            ));
        }
        ctx.text("interactable.prompt", &self.prompt, MAX_TEXT_CHARS)
    }
}

fn default_light_color() -> [f32; 3] {
    [1.0, 0.85, 0.6]
}

/// A light at the entity's position: a point light, or with `cone_deg` a spot that shines
/// along the entity's facing (a character: along its look). On a character it moves with it,
/// and its `flashlight` action switches it (`docs/design/controls.md`, *The flashlight*).
/// The renderer draws it; it does not change the simulation beyond who switched it.
///
/// Its strength is given one way: `intensity_cd` (candela: of a point light over the whole
/// sphere, of a spot along the middle of its beam) or `lumens` (the flux: over the whole
/// sphere, or inside the spot's cone), never both. The candela are [`Light::candela`] and the
/// flux [`Light::flux_lm`], whichever way the text gave them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "LightRepr")]
pub struct Light {
    /// Linear RGB, each channel 0 to 1. Default warm white `[1, 0.85, 0.6]`.
    pub color: [f32; 3],
    /// Luminous intensity, candela, 0 to 1e7: of a point light over the whole sphere, of a spot
    /// along the middle of its beam. Default 100. With `lumens` it is not read and not written:
    /// the candela come from the flux ([`Light::candela`]).
    pub intensity_cd: f64,
    /// Luminous flux, lumens, 0 to 1e8, instead of `intensity_cd`: over the whole sphere for a
    /// point light, inside its cone for a spot, where the candela along the beam are the flux
    /// over the cone's solid angle ([`cone_solid_angle`]: a weapon light of 65 lm in a 10 degree
    /// cone is 5400 cd). Left out: the strength is in `intensity_cd`; given with it, refused.
    /// Not written when left out.
    pub lumens: Option<f64>,
    /// Distance beyond which it lights nothing, metres, above 0 and at most 10000. Default 10.
    pub range_m: f64,
    /// Whether it shines. Default true. While the world plays, the simulation's word stands
    /// over it from the moment the `flashlight` action switches the light.
    pub on: bool,
    /// The full angle of the cone a spot throws, degrees, above 1 and at most 179: full
    /// intensity inside the cone's inner half, fading to nothing at its edge. Left out: a
    /// point light, shining every way. Not written when left out.
    pub cone_deg: Option<f64>,
    /// Where the light sits from the entity's position, metres in the entity's own axes (x
    /// right, y up, -z forward), turned by its facing. Each -1000 to 1000. Left out: a spot on
    /// a character at its eye height over its feet; anything else as the renderer places a
    /// point light (a lantern at the hand, over the top of a shape, a metre over the base). Not
    /// written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_m: Option<[f64; 3]>,
}

/// The widest cone a spot light throws, degrees: under a hemisphere, so a cone is a cone.
pub const LIGHT_CONE_MAX_DEG: f64 = 179.0;
/// How far a light may sit from its entity's position, metres.
pub const LIGHT_OFFSET_MAX_M: f64 = 1000.0;

impl Default for Light {
    fn default() -> Self {
        Light {
            color: default_light_color(),
            intensity_cd: 100.0,
            lumens: None,
            range_m: 10.0,
            on: true,
            cone_deg: None,
            offset_m: None,
        }
    }
}

/// The solid angle of a spot's cone of `cone_deg` (its full angle), steradians, as the renderer
/// weighs it: the cone with its edge squared, full inside the inner half of its half angle and
/// falling to nothing at the edge, `2 pi ((1 - cos inner) + (cos inner - cos outer) / 3)`.
/// A cone of 10 degrees is 0.01196 sr, one of 40 degrees 0.190 sr, one of 120 degrees 1.61 sr.
/// A spot's lumens are its candela along the beam times this, so that the renderer, which
/// spreads the flux over the same cone, draws the candela the document names. A cone of 0
/// degrees or less has no angle (0): a spot's cone is above 1 degree ([`Light::validate`]).
pub fn cone_solid_angle(cone_deg: f64) -> f64 {
    let outer = deg_to_rad(cone_deg / 2.0);
    let inner = outer / 2.0;
    let cos_outer = outer.pcos();
    let cos_inner = inner.pcos();
    std::f64::consts::TAU * ((1.0 - cos_inner) + (cos_inner - cos_outer) / 3.0)
}

impl Light {
    /// Its luminous intensity in candela: [`Light::intensity_cd`], or for a light given in
    /// `lumens` what its flux comes to over the whole sphere (a point light) or inside its
    /// cone (a spot, [`cone_solid_angle`]). Never below zero.
    pub fn candela(&self) -> f64 {
        match self.lumens {
            Some(lumens) => Self::candela_of(lumens, self.cone_deg),
            None => self.intensity_cd,
        }
        .max(0.0)
    }

    /// Its luminous flux in lumens, as the renderer takes it: `lumens`, or the candela over
    /// the whole sphere (a point light: times `4 pi`) or times the cone's solid angle (a spot).
    pub fn flux_lm(&self) -> f64 {
        match (self.lumens, self.cone_deg) {
            (Some(lumens), _) => lumens,
            (None, Some(cone)) => self.intensity_cd.max(0.0) * cone_solid_angle(cone),
            (None, None) => self.intensity_cd.max(0.0) * 4.0 * std::f64::consts::PI,
        }
    }

    /// The candela that `lumens` come to over the whole sphere (a point light: `cone_deg`
    /// left out) or inside a spot's cone of that full angle in degrees.
    pub fn candela_of(lumens: f64, cone_deg: Option<f64>) -> f64 {
        lumens / cone_deg.map_or(4.0 * std::f64::consts::PI, cone_solid_angle)
    }
}

impl Serialize for Light {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let extra = usize::from(self.cone_deg.is_some()) + usize::from(self.offset_m.is_some());
        let mut s = serializer.serialize_struct("Light", 5 + extra)?;
        s.serialize_field("color", &self.color)?;
        if let Some(lumens) = self.lumens {
            s.serialize_field("lumens", &lumens)?;
        } else {
            s.serialize_field("intensity_cd", &self.intensity_cd)?;
        }
        s.serialize_field("range_m", &self.range_m)?;
        s.serialize_field("on", &self.on)?;
        if let Some(cone) = self.cone_deg {
            s.serialize_field("cone_deg", &cone)?;
        }
        if let Some(offset) = self.offset_m {
            s.serialize_field("offset_m", &offset)?;
        }
        s.end()
    }
}

/// A light as its text gives it, with `intensity_cd` and `lumens` apart so that one of them
/// can be the strength ([`TryFrom<LightRepr> for Light`]).
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LightRepr {
    color: [f32; 3],
    intensity_cd: Option<f64>,
    lumens: Option<f64>,
    range_m: f64,
    on: bool,
    cone_deg: Option<f64>,
    offset_m: Option<[f64; 3]>,
}

impl Default for LightRepr {
    /// The light's defaults, but neither way of giving the strength: a text that gives neither
    /// has the default's 100 cd, and one that gives `lumens` alone must not read as both.
    fn default() -> Self {
        let light = Light::default();
        LightRepr {
            color: light.color,
            intensity_cd: None,
            lumens: None,
            range_m: light.range_m,
            on: light.on,
            cone_deg: light.cone_deg,
            offset_m: light.offset_m,
        }
    }
}

impl TryFrom<LightRepr> for Light {
    type Error = String;

    /// Neither given: the default's 100 cd. Both given: refused, naming both fields.
    fn try_from(r: LightRepr) -> Result<Self, String> {
        let LightRepr {
            color,
            intensity_cd,
            lumens,
            range_m,
            on,
            cone_deg,
            offset_m,
        } = r;
        match (intensity_cd, lumens) {
            (Some(intensity_cd), None) => Ok(Light {
                color,
                intensity_cd,
                lumens: None,
                range_m,
                on,
                cone_deg,
                offset_m,
            }),
            (None, lumens) => Ok(Light {
                color,
                intensity_cd: Light::default().intensity_cd,
                lumens,
                range_m,
                on,
                cone_deg,
                offset_m,
            }),
            (Some(intensity_cd), Some(lumens)) => Err(format!(
                "light.lumens: {lumens} is given with light.intensity_cd: {intensity_cd}; give \
                 one of them, the lumens or the candela"
            )),
        }
    }
}

impl Light {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (channel, &c) in self.color.iter().enumerate() {
            ctx.range(
                || format!("light.color[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        if let Some(lumens) = self.lumens {
            ctx.range("light.lumens", lumens, 0.0, LIGHT_FLUX_MAX_LM, " lumens")?;
            let candela = Self::candela_of(lumens, self.cone_deg);
            if candela.is_finite() && candela > LIGHT_INTENSITY_MAX_CD {
                let over = match self.cone_deg {
                    Some(cone) => format!("in a cone of {cone} degrees it comes to {candela:.0}"),
                    None => format!("over the whole sphere it comes to {candela:.0}"),
                };
                return Err(ctx.invalid(
                    "light.lumens",
                    lumens,
                    format!(
                        "{over} candela, above the {LIGHT_INTENSITY_MAX_CD} a light may have: a \
                         wider cone, or less flux"
                    ),
                ));
            }
        } else {
            ctx.range(
                "light.intensity_cd",
                self.intensity_cd,
                0.0,
                LIGHT_INTENSITY_MAX_CD,
                " candela",
            )?;
        }
        if !(self.range_m.is_finite() && self.range_m > 0.0 && self.range_m <= LIGHT_RANGE_MAX_M) {
            return Err(ctx.invalid(
                "light.range_m",
                self.range_m,
                format!("it must be above 0 and at most {LIGHT_RANGE_MAX_M} metres"),
            ));
        }
        if let Some(cone) = self.cone_deg {
            ctx.range(
                "light.cone_deg",
                cone,
                1.0,
                LIGHT_CONE_MAX_DEG,
                " degrees (the cone's full angle)",
            )?;
        }
        if let Some(offset) = self.offset_m {
            for (axis, v) in offset.iter().enumerate() {
                ctx.range(
                    || format!("light.offset_m[{axis}]"),
                    *v,
                    -LIGHT_OFFSET_MAX_M,
                    LIGHT_OFFSET_MAX_M,
                    " metres",
                )?;
            }
        }
        Ok(())
    }

    /// Whether it is a spot: a cone is declared.
    pub fn is_spot(&self) -> bool {
        self.cone_deg.is_some()
    }
}

/// Free labels (`beacon`, `team:red`) that triggers (`"who": "tag:beacon"`) and queries
/// (`entity.find`) filter by. Matched exactly, case included.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tags {
    /// The labels, each used once, at most 64, each at most 200 characters. Default none.
    pub tags: Vec<String>,
}

impl Tags {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.tags.len() > MAX_TAGS {
            return Err(ctx.invalid(
                "tags.tags",
                format!("{} tags", self.tags.len()),
                format!("an entity has at most {MAX_TAGS} tags"),
            ));
        }
        for (i, tag) in self.tags.iter().enumerate() {
            let field = format!("tags.tags[{i}]");
            if tag.trim().is_empty() {
                return Err(ctx.invalid(
                    field,
                    "empty",
                    "a tag must hold at least one character other than a space",
                ));
            }
            ctx.text(field.clone(), tag, MAX_NAME_CHARS)?;
            if self.tags.iter().take(i).any(|t| t == tag) {
                return Err(ctx.invalid(
                    field,
                    format!("{tag:?}"),
                    "a tag is listed more than once; list each tag once",
                ));
            }
        }
        Ok(())
    }
}
