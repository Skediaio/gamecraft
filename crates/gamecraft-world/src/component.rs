//! Components: the typed pieces of data an entity carries.

use crate::WorldError;
use crate::audio::AudioZone;
use crate::body::{Body, HitZones, Plates};
use crate::cable::Cable;
use crate::camera::Camera;
use crate::combat::{Behaviour, Health, Launcher, Weapons};
use crate::decal::Decal;
use crate::door::Door;
use crate::error::Ctx;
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
use crate::material::MadeOf;
use crate::model::Model;
use crate::nav_link::NavLink;
use crate::road::Road;
use crate::scale::Scale;
use crate::team::Team;
use crate::treatment::Treatment;
use crate::vehicle::Vehicle;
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
    /// A simple solid: box, sphere or cylinder.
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
    /// A vehicle: the entity's rigid body on wheels that are data, driven by its input.
    Vehicle(Vehicle),
    /// A panel that swings about one of its edges: closed it blocks the doorway, open it
    /// does not (`door.rs`).
    Door(Door),
    /// A quad that glows: a lit window, a lamp, a sign, without a model. Decoration only.
    Glow(Glow),
}

impl Component {
    /// Every component type name, in the order the engine lists them.
    pub const KINDS: [&'static str; 33] = [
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
    ];

    /// The type name of this component (`shape`, `plant`, `character`, `zone`,
    /// `interactable`, `light`, `tags`, `launcher`, `weapons`, `health`, `behaviour`, `model`, `road`,
    /// `water`, `camera`, `cable`, `nav_link`, `decal`, `material`, `hit_zones`, `plates`,
    /// `body`, `audio_zone`, `item`, `magazine`, `container`, `collision`, `treatment`,
    /// `team`, `joint`, `vehicle`, `door` or `glow`),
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
            Component::Vehicle(_) => "vehicle",
            Component::Door(_) => "door",
            Component::Glow(_) => "glow",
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
            Component::Vehicle(v) => v.validate(ctx),
            Component::Door(d) => d.validate(ctx),
            Component::Glow(g) => g.validate(ctx),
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
}

impl ShapeKind {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Box => "box",
            ShapeKind::Sphere => "sphere",
            ShapeKind::Cylinder => "cylinder",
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
        }
    }
}

/// The collider a [`Shape`] component gives its entity, in metres in the entity's frame
/// (its base is the origin): one place for what the simulation's physics builds a body or a
/// fixed collider from, and for the volume a body's default mass is worked out from, so the
/// document's check and the simulation agree to the bit.
#[derive(Clone, Copy, Debug, PartialEq)]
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
        }
    }
}

impl Shape {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (axis, &v) in self.size.iter().enumerate() {
            ctx.range(
                || format!("shape.size[{axis}]"),
                v,
                SHAPE_SIZE_MIN_M,
                SHAPE_SIZE_MAX_M,
                " metres",
            )?;
        }
        let [x, y, z] = self.size;
        match self.kind {
            ShapeKind::Box => {}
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
        if let Some(load) = &self.load {
            load.validate(ctx)?;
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
