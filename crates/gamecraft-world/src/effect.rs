//! An effect: an emitter as data (`docs/design/effects.md`). Particles (smoke, dust, sparks,
//! splashes) are what a **host that draws** lets out of an emitter; the world says where
//! emitters stand and what they let out, the engine says when one starts, and nothing of it is
//! simulated.
//!
//! **The recipe** is [`Emitter`]: where a particle is born, how many and how fast they come
//! out, how long each lives, how it moves (speed, gravity, drag, the wind), how big and what
//! colour it is over its life, and the seed of its chances. Everything is in metres and
//! seconds, and every field has a default and a range that [`World::validate`] and the
//! commands check by name.
//!
//! An emitter is written as a **preset and its overrides** ([`Effect`]): the `effect`
//! component, a material's `effect` and the commands' `emitter` name one of the engine's four
//! ([`PRESETS`]: `smoke`, `dust`, `sparks`, `splash`) or one a pack gives (`effects.json`,
//! handed over by the host as [`EffectPreset`]s: a pack's of the same id stands in the
//! engine's) and give any field of the emitter over it. A field that is left out is the
//! preset's; a file writes an override only when it is set.
//!
//! **The simulation never reads a particle.** A standing emitter is decoration like a `decal`
//! or a `glow`: no collider, no ray, not hashed beyond the world's text. The runs a world
//! shows (bursts, wheels' dust, the standing emitters while it plays) are the session's, in
//! `gamecraft_engine`, never in the document.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    EFFECT_ANGLE_DEFAULT_DEG, EFFECT_ANGLE_MAX_DEG, EFFECT_BOX_MAX_M, EFFECT_BURST_DEFAULT,
    EFFECT_BURST_MAX, EFFECT_COLOR_KEYS_MAX, EFFECT_DIRECTION_MIN, EFFECT_DRAG_DEFAULT_PER_S,
    EFFECT_DRAG_MAX_PER_S, EFFECT_DURATION_MAX_S, EFFECT_GRAVITY_MAX, EFFECT_LIFETIME_DEFAULT_S,
    EFFECT_LIFETIME_MAX_S, EFFECT_LIFETIME_MIN_S, EFFECT_NONE, EFFECT_OFFSET_MAX_M,
    EFFECT_PRESET_ID_CHARS, EFFECT_RADIUS_MAX_M, EFFECT_RATE_MAX_PER_S, EFFECT_SEED_DEFAULT,
    EFFECT_SIZE_DEFAULT_M, EFFECT_SIZE_MAX_M, EFFECT_SIZE_MIN_M, EFFECT_SPEED_DEFAULT_MPS,
    EFFECT_SPEED_MAX_MPS, EFFECT_SPIN_MAX_DEGPS, EFFECT_SPREAD_DEFAULT_DEG, EFFECT_SPREAD_MAX_DEG,
};
use serde::{Deserialize, Serialize};

/// Radians a second to degrees a second: an emitter keeps its spin in degrees, as every angle
/// of the command surface is.
const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;

/// Where a particle is born, in the emitter's frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmitterShape {
    /// At the origin.
    #[default]
    Point,
    /// Anywhere in a ball of `radius_m`.
    Sphere,
    /// Anywhere in a box of `box_m`, centred on the origin.
    Box,
    /// Anywhere in the disc of `radius_m` across `direction`; its particles leave within
    /// `angle_deg` of that direction whatever `spread_deg` says.
    Cone,
}

impl EmitterShape {
    /// Its name, as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            EmitterShape::Point => "point",
            EmitterShape::Sphere => "sphere",
            EmitterShape::Box => "box",
            EmitterShape::Cone => "cone",
        }
    }
}

/// What an emitter lets out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "params", rename_all = "snake_case")]
pub enum Emission {
    /// `count` particles at its start, then nothing more.
    Burst {
        /// How many, 1 to [`EFFECT_BURST_MAX`].
        count: u32,
    },
    /// `per_s` particles a second from its start until it is stopped or `duration_s` is over.
    Rate {
        /// How many a second, above 0 and at most [`EFFECT_RATE_MAX_PER_S`].
        per_s: f64,
    },
}

impl Default for Emission {
    /// A burst of [`EFFECT_BURST_DEFAULT`].
    fn default() -> Self {
        Emission::Burst {
            count: EFFECT_BURST_DEFAULT,
        }
    }
}

impl Emission {
    /// The count of a burst; 0 for a rate.
    pub fn count(self) -> u32 {
        match self {
            Emission::Burst { count } => count,
            Emission::Rate { .. } => 0,
        }
    }
}

/// How a particle's colour meets the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    /// Its colour over what is behind it, sorted back to front: smoke, dust, water.
    #[default]
    Alpha,
    /// Added to what is behind it, not sorted: a glow, a spark, fire.
    Additive,
}

impl Blend {
    /// Its name, as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Blend::Alpha => "alpha",
            Blend::Additive => "additive",
        }
    }
}

/// The sprite a particle is drawn with. The renderer generates both; there is no asset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleSprite {
    /// A soft round puff with a little structure: smoke and dust.
    #[default]
    Puff,
    /// A soft disc: a droplet, a spark.
    Dot,
}

impl ParticleSprite {
    /// Its name, as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            ParticleSprite::Puff => "puff",
            ParticleSprite::Dot => "dot",
        }
    }
}

fn default_box() -> [f64; 3] {
    [0.0; 3]
}

fn default_direction() -> [f64; 3] {
    [0.0, 1.0, 0.0]
}

fn default_color() -> Vec<[f32; 4]> {
    vec![[1.0; 4]]
}

/// An emitter: everything a run of particles needs, in metres and seconds. Whole, with every
/// field set: what a preset is, and what an [`Effect`] resolves to ([`Effect::resolve`]); a
/// document writes an [`Effect`], never an emitter of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Emitter {
    /// Where it stands from the origin of its frame (the entity it is a component of, the
    /// `at` of a command), in that frame: metres.
    #[serde(skip_serializing_if = "is_zero")]
    pub offset_m: [f64; 3],
    pub shape: EmitterShape,
    /// The ball's or the disc's radius, metres ([`EmitterShape::Sphere`], [`EmitterShape::Cone`]).
    pub radius_m: f64,
    /// The box's sides, metres ([`EmitterShape::Box`]).
    pub box_m: [f64; 3],
    /// The cone's half-angle, degrees ([`EmitterShape::Cone`]), 0 to [`EFFECT_ANGLE_MAX_DEG`].
    pub angle_deg: f64,
    /// Where its particles go, in its frame (a unit vector; up by default).
    pub direction: [f64; 3],
    pub emission: Emission,
    /// How long a rate emitter goes on (none: until stopped).
    pub duration_s: Option<f64>,
    /// Each particle's lifetime, seconds, from..to. The longer end is what a host keeps of
    /// an emitter's past.
    pub lifetime_s: [f64; 2],
    /// Each particle's initial speed, metres per second, from..to.
    pub speed_mps: [f64; 2],
    /// Each particle's direction is within this angle of `direction`, degrees.
    pub spread_deg: f64,
    /// A factor of standard gravity downwards; negative is buoyant (smoke).
    pub gravity: f64,
    /// How fast a particle takes the speed of the air it moves in, 1/s.
    pub drag: f64,
    /// How much of the world's wind the air it moves in has, 0 to 1.
    pub wind: f64,
    /// A particle's size at its birth and at its end, metres: it may shrink.
    pub size_m: [f64; 2],
    /// Its colour and opacity over its life: keys spread evenly from birth to end, each
    /// linear red, green, blue and alpha, 0 to 1. One key: constant.
    pub color: Vec<[f32; 4]>,
    /// The most a particle turns, either way, degrees per second.
    pub spin_degps: f64,
    pub blend: Blend,
    pub sprite: ParticleSprite,
    /// Lit by the sun and the sky (its colour is an albedo) or shown as it is.
    pub lit: bool,
    /// The seed of its chances: the same seed, origin and time give the same particles.
    pub seed: u64,
}

impl Default for Emitter {
    /// A burst of 100 soft puffs from a point, up at 1 to 2 m/s, living 1 to 2 s, growing
    /// from 10 to 30 cm, opaque white, lit.
    fn default() -> Self {
        Self {
            offset_m: [0.0; 3],
            shape: EmitterShape::Point,
            radius_m: 0.0,
            box_m: default_box(),
            angle_deg: EFFECT_ANGLE_DEFAULT_DEG,
            direction: default_direction(),
            emission: Emission::default(),
            duration_s: None,
            lifetime_s: EFFECT_LIFETIME_DEFAULT_S,
            speed_mps: EFFECT_SPEED_DEFAULT_MPS,
            spread_deg: EFFECT_SPREAD_DEFAULT_DEG,
            gravity: 0.0,
            drag: EFFECT_DRAG_DEFAULT_PER_S,
            wind: 0.0,
            size_m: EFFECT_SIZE_DEFAULT_M,
            color: default_color(),
            spin_degps: 0.0,
            blend: Blend::Alpha,
            sprite: ParticleSprite::Puff,
            lit: true,
            seed: EFFECT_SEED_DEFAULT,
        }
    }
}

impl Emitter {
    /// The longest lifetime it gives a particle, seconds: what a run lasts at least, and the
    /// time over which a host keeps where the emitter stood.
    pub fn lifetime_max(&self) -> f64 {
        self.lifetime_s[1].max(self.lifetime_s[0])
    }

    /// Whether every field is a finite number in the range [`Effect::check`] checks an
    /// override against: a preset handed over by a host is taken only when it is, so a host
    /// can never make a particle of a size or a speed the commands refuse.
    pub fn in_range(&self) -> bool {
        let all = |v: &[f64]| v.iter().all(|c| c.is_finite());
        let count = match self.emission {
            Emission::Burst { count } => (1..=EFFECT_BURST_MAX).contains(&count),
            Emission::Rate { per_s } => {
                per_s.is_finite() && per_s > 0.0 && per_s <= EFFECT_RATE_MAX_PER_S
            }
        };
        count
            && all(&self.offset_m)
            && self.offset_m.iter().all(|c| c.abs() <= EFFECT_OFFSET_MAX_M)
            && self.radius_m.is_finite()
            && (0.0..=EFFECT_RADIUS_MAX_M).contains(&self.radius_m)
            && all(&self.box_m)
            && self
                .box_m
                .iter()
                .all(|c| (0.0..=EFFECT_BOX_MAX_M).contains(c))
            && self.angle_deg.is_finite()
            && (0.0..=EFFECT_ANGLE_MAX_DEG).contains(&self.angle_deg)
            && all(&self.direction)
            && all(&self.lifetime_s)
            && self
                .lifetime_s
                .iter()
                .all(|s| (EFFECT_LIFETIME_MIN_S..=EFFECT_LIFETIME_MAX_S).contains(s))
            && self.lifetime_s[0] <= self.lifetime_s[1]
            && all(&self.speed_mps)
            && self
                .speed_mps
                .iter()
                .all(|s| (0.0..=EFFECT_SPEED_MAX_MPS).contains(s))
            && self.speed_mps[0] <= self.speed_mps[1]
            && self.spread_deg.is_finite()
            && (0.0..=EFFECT_SPREAD_MAX_DEG).contains(&self.spread_deg)
            && self.gravity.is_finite()
            && self.gravity.abs() <= EFFECT_GRAVITY_MAX
            && self.drag.is_finite()
            && (0.0..=EFFECT_DRAG_MAX_PER_S).contains(&self.drag)
            && self.wind.is_finite()
            && (0.0..=1.0).contains(&self.wind)
            && all(&self.size_m)
            && self
                .size_m
                .iter()
                .all(|s| (EFFECT_SIZE_MIN_M..=EFFECT_SIZE_MAX_M).contains(s))
            && !self.color.is_empty()
            && self.color.len() <= EFFECT_COLOR_KEYS_MAX
            && self
                .color
                .iter()
                .flatten()
                .all(|c| c.is_finite() && (0.0..=1.0).contains(c))
            && self.spin_degps.is_finite()
            && (0.0..=EFFECT_SPIN_MAX_DEGPS).contains(&self.spin_degps)
            && self.duration_s.is_none_or(|d| {
                d.is_finite() && (EFFECT_LIFETIME_MIN_S..=EFFECT_DURATION_MAX_S).contains(&d)
            })
    }
}

/// Smoke: a slow grey column that grows, drifts with the wind and thins out.
pub fn smoke() -> Emitter {
    Emitter {
        offset_m: [0.0; 3],
        shape: EmitterShape::Sphere,
        radius_m: 0.15,
        emission: Emission::Rate { per_s: 18.0 },
        lifetime_s: [3.0, 6.0],
        speed_mps: [0.4, 0.8],
        spread_deg: 20.0,
        // Buoyant: it speeds up as it warms, until the drag holds it near 3.4 m/s (0.12 g
        // over a drag of 0.35 a second): 11 m up in five seconds.
        gravity: -0.12,
        drag: 0.35,
        wind: 1.0,
        size_m: [0.3, 1.4],
        color: vec![
            [0.55, 0.55, 0.55, 0.0],
            [0.5, 0.5, 0.5, 0.4],
            [0.62, 0.62, 0.62, 0.22],
            [0.72, 0.72, 0.72, 0.0],
        ],
        spin_degps: 0.4 * RAD_TO_DEG,
        blend: Blend::Alpha,
        sprite: ParticleSprite::Puff,
        lit: true,
        seed: 11,
        ..Default::default()
    }
}

/// Dust kicked up: a burst of sand-coloured puffs thrown out and up, settling.
pub fn dust() -> Emitter {
    Emitter {
        offset_m: [0.0; 3],
        shape: EmitterShape::Cone,
        radius_m: 0.3,
        angle_deg: 50.0,
        emission: Emission::Burst { count: 320 },
        lifetime_s: [0.8, 1.8],
        speed_mps: [1.5, 4.5],
        gravity: 0.5,
        drag: 2.2,
        wind: 0.4,
        size_m: [0.12, 0.7],
        color: vec![
            [0.62, 0.52, 0.38, 0.0],
            [0.6, 0.5, 0.36, 0.55],
            [0.7, 0.62, 0.5, 0.25],
            [0.75, 0.7, 0.6, 0.0],
        ],
        spin_degps: 0.8 * RAD_TO_DEG,
        blend: Blend::Alpha,
        sprite: ParticleSprite::Puff,
        lit: true,
        seed: 23,
        ..Default::default()
    }
}

/// Sparks: a burst of bright short-lived embers that fall back, added over the scene.
pub fn sparks() -> Emitter {
    Emitter {
        offset_m: [0.0; 3],
        shape: EmitterShape::Point,
        emission: Emission::Burst { count: 140 },
        lifetime_s: [0.3, 1.1],
        speed_mps: [3.0, 9.0],
        spread_deg: 40.0,
        gravity: 1.0,
        drag: 0.5,
        wind: 0.0,
        size_m: [0.035, 0.012],
        color: vec![
            [1.0, 0.85, 0.4, 1.0],
            [1.0, 0.45, 0.08, 0.9],
            [0.7, 0.12, 0.0, 0.0],
        ],
        spin_degps: 0.0,
        blend: Blend::Additive,
        sprite: ParticleSprite::Dot,
        lit: false,
        seed: 37,
        ..Default::default()
    }
}

/// A splash of water: a burst of droplets thrown up that fall back and fade.
pub fn splash() -> Emitter {
    Emitter {
        offset_m: [0.0; 3],
        shape: EmitterShape::Cone,
        radius_m: 0.2,
        angle_deg: 22.0,
        emission: Emission::Burst { count: 240 },
        lifetime_s: [0.45, 0.95],
        speed_mps: [2.0, 4.5],
        gravity: 1.0,
        drag: 0.3,
        wind: 0.1,
        size_m: [0.06, 0.025],
        color: vec![
            [0.8, 0.9, 1.0, 0.0],
            [0.9, 0.95, 1.0, 0.7],
            [1.0, 1.0, 1.0, 0.0],
        ],
        spin_degps: 0.0,
        blend: Blend::Alpha,
        sprite: ParticleSprite::Dot,
        lit: true,
        seed: 41,
        ..Default::default()
    }
}

type Preset = (&'static str, fn() -> Emitter);

/// The engine's presets by name, as [`preset`] takes them.
pub const PRESETS: [Preset; 4] = [
    ("smoke", smoke as fn() -> Emitter),
    ("dust", dust as fn() -> Emitter),
    ("sparks", sparks as fn() -> Emitter),
    ("splash", splash as fn() -> Emitter),
];

/// The presets' names, in the order they are listed.
pub fn preset_names() -> [&'static str; 4] {
    PRESETS.map(|(name, _)| name)
}

/// The `pack` of one of the engine's own presets, as [`crate::World::effect_preset`] gives it
/// and `effect.presets` names its origin: any other pack replaced the preset.
pub const EFFECT_PRESET_ENGINE: &str = "engine";

/// The preset `name` names among the engine's; `None` for any other name ([`EFFECT_NONE`]
/// included: it is no emitter, it is an effect turned off). The presets a pack gives are
/// found through a world ([`crate::World::effect_preset`]).
pub fn preset(name: &str) -> Option<Emitter> {
    PRESETS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, make)| make())
}

/// A named preset a pack gives, as a host hands it over ([`crate::World::set_effect_presets`]):
/// an emitter whole under an id of its own, or one of the engine's it stands in for (a pack's
/// `sparks` is what everything names by "sparks" from then on). Data of the pack, not of the
/// document: never written to the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPreset {
    /// Its id: 1 to [`EFFECT_PRESET_ID_CHARS`] ASCII letters, digits, `-` and `_`.
    pub id: String,
    /// The pack that gives it, by its id: what an answer says of where a preset comes from.
    pub pack: String,
    /// The emitter, whole: what anything naming the id starts from, before its own overrides.
    pub emitter: Emitter,
}

impl EffectPreset {
    /// The preset `id` of the pack `pack`, whose emitter is `emitter`.
    pub fn new(id: &str, pack: &str, emitter: Emitter) -> EffectPreset {
        EffectPreset {
            id: id.to_owned(),
            pack: pack.to_owned(),
            emitter,
        }
    }

    /// Whether its id is a plain name and every field of its emitter is a finite number in
    /// the range the commands check ([`Emitter::in_range`]): what [`crate::World::set_effect_presets`]
    /// takes, and what a pack's `effects.json` is checked against when it is read.
    pub fn is_valid(&self) -> bool {
        is_preset_id(&self.id) && self.emitter.in_range()
    }
}

/// Whether `name` can be the id of an effect preset: 1 to [`EFFECT_PRESET_ID_CHARS`] ASCII
/// letters, digits, `-` and `_`, and not the name that turns an effect off.
pub fn is_preset_id(name: &str) -> bool {
    name != EFFECT_NONE && crate::entity::is_plain_name(name, EFFECT_PRESET_ID_CHARS)
}

fn default_preset() -> String {
    "smoke".to_owned()
}

fn is_default_preset(v: &str) -> bool {
    v == "smoke"
}

fn default_offset() -> [f64; 3] {
    [0.0; 3]
}

fn is_zero(v: &[f64; 3]) -> bool {
    v.iter().all(|c| *c == 0.0)
}

/// An effect as the world writes it: a preset and the fields given over it. The `effect`
/// component (a standing emitter on an entity), a material's `effect` ([`crate::Material`]:
/// what a hit on it, and wheels rolling on it, raise) and the `emitter` of `effect.burst` and
/// `effect.emit` are all this. A field left out is the preset's; written only when it is set,
/// so `{"type": "effect"}` is a whole component: a column of smoke.
///
/// `preset` is one of [`PRESETS`]' names, or [`EFFECT_NONE`] where an effect may be turned off
/// (a material's): never on a standing emitter. `count` makes the emitter a burst and `per_s`
/// a rate; a standing emitter is a rate, and a hit is a burst whatever the preset says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effect {
    /// The named emitter it starts from: `smoke`, `dust`, `sparks` or `splash`. Default
    /// `smoke`; written only when it is not that.
    #[serde(rename = "preset", skip_serializing_if = "is_default_preset")]
    pub preset: String,
    /// Where a standing emitter stands in its entity's frame, metres; turned as the entity
    /// is. Default the entity's own position; written only when it is not that. A material's
    /// effect has no place of its own: the hit is its place.
    #[serde(skip_serializing_if = "is_zero")]
    pub offset_m: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<EmitterShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub box_m: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle_deg: Option<f64>,
    /// In the emitter's frame; a unit vector (it is normalised when it is not).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f64; 3]>,
    /// The particles of a burst; makes the emitter a burst of that many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// The particles a second of a rate emitter; makes the emitter a rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_s: Option<f64>,
    /// How long a rate emitter goes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    /// From..to, seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifetime_s: Option<[f64; 2]>,
    /// From..to, metres per second.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mps: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spread_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gravity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind: Option<f64>,
    /// At birth, at the end: metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_m: Option<[f64; 2]>,
    /// Over a particle's life, `[r, g, b, a]` each, 1 to [`EFFECT_COLOR_KEYS_MAX`] keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Vec<[f32; 4]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spin_degps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blend: Option<Blend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprite: Option<ParticleSprite>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

impl Default for Effect {
    /// The smoke preset, at the entity's position.
    fn default() -> Self {
        Self {
            preset: default_preset(),
            offset_m: default_offset(),
            shape: None,
            radius_m: None,
            box_m: None,
            angle_deg: None,
            direction: None,
            count: None,
            per_s: None,
            duration_s: None,
            lifetime_s: None,
            speed_mps: None,
            spread_deg: None,
            gravity: None,
            drag: None,
            wind: None,
            size_m: None,
            color: None,
            spin_degps: None,
            blend: None,
            sprite: None,
            lit: None,
            seed: None,
        }
    }
}

/// Why an effect is not as the world wants it: the field and the sentence, as a
/// [`WorldError::Invalid`] names them.
type Bad = (&'static str, String);

/// Where an [`Effect`] stands in a document or a command, which says what it may hold.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// The `effect` component of an entity: an emitter with a place of its own.
    Component,
    /// A material's: an emitter or none, with no place of its own.
    Material,
    /// An `emitter` given to a command: an emitter, whose place the command gives.
    Bare,
}

impl Effect {
    /// A standing emitter of `preset` at its entity's position.
    pub fn new(preset: &str) -> Effect {
        Effect {
            preset: preset.to_owned(),
            ..Default::default()
        }
    }

    /// The same effect, standing `offset_m` from its entity's position, in the entity's frame.
    pub fn at(mut self, offset_m: [f64; 3]) -> Effect {
        self.offset_m = offset_m;
        self
    }

    /// The same effect with every override of `other` that is set.
    pub fn with(mut self, other: &Effect) -> Effect {
        self.apply(other);
        self
    }

    /// Takes every field of `other` that is set over this one's (`preset` included when it is
    /// not left out).
    pub fn apply(&mut self, other: &Effect) {
        macro_rules! over {
            ($($field:ident),* $(,)?) => {
                $(if other.$field.is_some() {
                    self.$field = other.$field.clone();
                })*
            };
        }
        over!(
            shape, radius_m, box_m, angle_deg, direction, count, per_s, duration_s, lifetime_s,
            speed_mps, spread_deg, gravity, drag, wind, size_m, color, spin_degps, blend, sprite,
            lit, seed,
        );
    }

    /// Whether it is [`EFFECT_NONE`]: an effect turned off.
    pub fn is_none(&self) -> bool {
        self.preset == EFFECT_NONE
    }

    /// [`Self::resolve`] over the engine's presets, with an unknown preset as the
    /// [`WorldError::Invalid`] that names it (`effect.preset is "fire"; it must name a preset:
    /// ...`). A world with a pack's presets resolves through [`crate::World::resolve_effect`].
    pub fn resolve_or_invalid(&self) -> Result<Option<Emitter>, crate::WorldError> {
        self.resolve()
            .map_err(|(field, expected)| crate::WorldError::Invalid {
                entity: None,
                field: format!("effect.{field}"),
                value: format!("{:?}", self.preset),
                expected,
            })
    }

    /// The emitter it names over the engine's presets: what anything that has no world's
    /// catalog at hand gets ([`Self::resolve_with`] says where to find a pack's).
    pub fn resolve(&self) -> Result<Option<Emitter>, Bad> {
        self.resolve_with(preset)
    }

    /// The emitter it names: the preset `find` gives (the engine's and the packs'; the
    /// engine's alone for [`Self::resolve`]) with its overrides over it. `Ok(None)` for
    /// [`EFFECT_NONE`]. The error names a preset `find` has none of. Every field is taken as
    /// given: [`Self::validate`] is what refuses one out of its range; what would not work at
    /// all is set right here (a direction with no length is the preset's, a from..to range
    /// whose ends are swapped is ordered), so a host that resolves never fails on a field.
    pub fn resolve_with(
        &self,
        find: impl FnOnce(&str) -> Option<Emitter>,
    ) -> Result<Option<Emitter>, Bad> {
        if self.is_none() {
            return Ok(None);
        }
        let Some(mut emitter) = find(&self.preset) else {
            return Err((
                "preset",
                format!(
                    "it must name a preset: {} (or \"{EFFECT_NONE}\" where an effect may be off)",
                    list(&preset_names())
                ),
            ));
        };
        if let Some(v) = self.shape {
            emitter.shape = v;
        }
        if let Some(v) = self.radius_m {
            emitter.radius_m = v;
        }
        if let Some(v) = self.box_m {
            emitter.box_m = v;
        }
        if let Some(v) = self.angle_deg {
            emitter.angle_deg = v;
        }
        if let Some(v) = self.direction {
            let length = v.iter().map(|c| c * c).sum::<f64>().sqrt();
            if v.iter().all(|c| c.is_finite())
                && length.is_finite()
                && length >= EFFECT_DIRECTION_MIN
            {
                emitter.direction = v.map(|c| c / length);
            }
        }
        if let Some(count) = self.count {
            emitter.emission = Emission::Burst { count };
        }
        if let Some(per_s) = self.per_s
            && self.count.is_none()
        {
            emitter.emission = Emission::Rate { per_s };
        }
        if let Some(v) = self.duration_s {
            emitter.duration_s = Some(v);
        }
        if !is_zero(&self.offset_m) {
            emitter.offset_m = self.offset_m;
        }
        // A from..to range with its ends swapped is ordered; a size may shrink, so its two
        // ends are not a range.
        for (to, from, ordered) in [
            (&mut emitter.lifetime_s, self.lifetime_s, true),
            (&mut emitter.speed_mps, self.speed_mps, true),
            (&mut emitter.size_m, self.size_m, false),
        ] {
            if let Some(mut v) = from {
                if ordered && v[0] > v[1] {
                    v.swap(0, 1);
                }
                *to = v;
            }
        }
        if let Some(v) = self.spread_deg {
            emitter.spread_deg = v;
        }
        if let Some(v) = self.gravity {
            emitter.gravity = v;
        }
        if let Some(v) = self.drag {
            emitter.drag = v;
        }
        if let Some(v) = self.wind {
            emitter.wind = v;
        }
        if let Some(v) = &self.color
            && !v.is_empty()
        {
            emitter.color = v.clone();
        }
        if let Some(v) = self.spin_degps {
            emitter.spin_degps = v;
        }
        if let Some(v) = self.blend {
            emitter.blend = v;
        }
        if let Some(v) = self.sprite {
            emitter.sprite = v;
        }
        if let Some(v) = self.lit {
            emitter.lit = v;
        }
        if let Some(v) = self.seed {
            emitter.seed = v;
        }
        Ok(Some(emitter))
    }

    /// Checks the preset and every field given, as the `effect` component of an entity: the
    /// errors name `effect.preset`, `effect.size_m[0]`, ...; `ctx` names the entity.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        self.validate_as(ctx, "effect", Place::Component)
    }

    /// [`Self::validate`] of a material's `effect`, its fields named under `at`
    /// (`materials.sand.effect.preset`): [`EFFECT_NONE`] is allowed, an offset is not (the
    /// hit is its place).
    pub(crate) fn validate_material(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        self.validate_as(ctx, &format!("{at}.effect"), Place::Material)
    }

    /// [`Self::validate`] of an `emitter` given to a command, its fields named
    /// `{prefix}.<field>` (`emitter.size_m[0]`): an emitter, not none; its `offset_m` is from
    /// the place the command gives (`at`, or the entity it follows).
    pub fn check(&self, prefix: &str) -> Result<(), WorldError> {
        self.validate_as(Ctx::WORLD, prefix, Place::Bare)
    }

    pub(crate) fn validate_as(
        &self,
        ctx: Ctx,
        prefix: &str,
        place: Place,
    ) -> Result<(), WorldError> {
        let field = |name: &str| format!("{prefix}.{name}");
        if place != Place::Material && self.is_none() {
            return Err(ctx.invalid(
                field("preset"),
                format!("{EFFECT_NONE:?}"),
                if place == Place::Component {
                    "a standing effect is an emitter; for none, take the component off"
                } else {
                    "an emitter is needed here: a preset, not none"
                },
            ));
        }
        // A preset that is not one of the engine's may be a pack's, which the world knows and
        // an entity on its own does not ([`crate::World::check_effect`] decides there): here
        // only the shape of the name is refused.
        if !self.is_none() && preset(&self.preset).is_none() && !is_preset_id(&self.preset) {
            return Err(ctx.invalid(
                field("preset"),
                format!("{:?}", self.preset),
                unknown_preset_expected(&[]),
            ));
        }
        for (axis, &v) in self.offset_m.iter().enumerate() {
            if place == Place::Material && v != 0.0 {
                return Err(ctx.invalid(
                    field(&format!("offset_m[{axis}]")),
                    v,
                    "a material's effect has no place of its own: a hit on it is where it starts",
                ));
            }
            ctx.range(
                || field(&format!("offset_m[{axis}]")),
                v,
                -EFFECT_OFFSET_MAX_M,
                EFFECT_OFFSET_MAX_M,
                " metres",
            )?;
        }
        if let Some(v) = self.radius_m {
            ctx.range(field("radius_m"), v, 0.0, EFFECT_RADIUS_MAX_M, " metres")?;
        }
        if let Some(b) = &self.box_m {
            for (axis, &v) in b.iter().enumerate() {
                ctx.range(
                    field(&format!("box_m[{axis}]")),
                    v,
                    0.0,
                    EFFECT_BOX_MAX_M,
                    " metres",
                )?;
            }
        }
        if let Some(v) = self.angle_deg {
            ctx.range(field("angle_deg"), v, 0.0, EFFECT_ANGLE_MAX_DEG, " degrees")?;
        }
        if let Some(v) = self.direction {
            let length = v.iter().map(|c| c * c).sum::<f64>().sqrt();
            if !v.iter().all(|c| c.is_finite()) {
                for (axis, &c) in v.iter().enumerate() {
                    if !c.is_finite() {
                        return Err(ctx.invalid(
                            field(&format!("direction[{axis}]")),
                            c,
                            "it must be a finite number",
                        ));
                    }
                }
            }
            if !length.is_finite() || length < EFFECT_DIRECTION_MIN {
                return Err(ctx.invalid(
                    field("direction"),
                    format!("[{}, {}, {}]", v[0], v[1], v[2]),
                    format!(
                        "it must be a vector with a direction: longer than \
                         {EFFECT_DIRECTION_MIN}, such as [0, 1, 0] for up"
                    ),
                ));
            }
        }
        if let Some(v) = self.spread_deg {
            ctx.range(
                field("spread_deg"),
                v,
                0.0,
                EFFECT_SPREAD_MAX_DEG,
                " degrees",
            )?;
        }
        if let Some(v) = self.count
            && !(1..=EFFECT_BURST_MAX).contains(&v)
        {
            return Err(ctx.invalid(
                field("count"),
                v,
                format!("it must be a whole number from 1 to {EFFECT_BURST_MAX} particles"),
            ));
        }
        if let Some(v) = self.per_s
            && !(v.is_finite() && v > 0.0 && v <= EFFECT_RATE_MAX_PER_S)
        {
            return Err(ctx.invalid(
                field("per_s"),
                v,
                format!(
                    "it must be a finite number above 0 and at most {EFFECT_RATE_MAX_PER_S} \
                     particles a second"
                ),
            ));
        }
        if self.count.is_some() && self.per_s.is_some() {
            return Err(ctx.invalid(
                field("per_s"),
                format!(
                    "{} with `count` {}",
                    self.per_s.unwrap_or(0.0),
                    self.count.unwrap_or(0)
                ),
                "it cannot be given with `count`: an emitter is a burst or a rate, not both",
            ));
        }
        // A standing emitter is a rate: a burst is a command's or a hit's. (A preset that is
        // not one of the engine's is a pack's: the world checks the rule where it knows it.)
        if place == Place::Component
            && let Some(base) = preset(&self.preset)
        {
            self.check_standing_over(ctx, &field, &base)?;
        }
        if let Some(v) = self.duration_s {
            ctx.range(
                field("duration_s"),
                v,
                EFFECT_LIFETIME_MIN_S,
                EFFECT_DURATION_MAX_S,
                " seconds",
            )?;
        }
        for (name, range, min, max, unit, ordered) in [
            (
                "lifetime_s",
                self.lifetime_s,
                EFFECT_LIFETIME_MIN_S,
                EFFECT_LIFETIME_MAX_S,
                " seconds",
                true,
            ),
            (
                "speed_mps",
                self.speed_mps,
                0.0,
                EFFECT_SPEED_MAX_MPS,
                " metres per second",
                true,
            ),
            (
                "size_m",
                self.size_m,
                EFFECT_SIZE_MIN_M,
                EFFECT_SIZE_MAX_M,
                " metres",
                false,
            ),
        ] {
            let Some(v) = range else {
                continue;
            };
            for (end, &x) in v.iter().enumerate() {
                ctx.range(|| field(&format!("{name}[{end}]")), x, min, max, unit)?;
            }
            if ordered && v[0] > v[1] {
                return Err(ctx.invalid(
                    field(name),
                    format!("[{}, {}]", v[0], v[1]),
                    "it must be [from, to] with from at most to",
                ));
            }
        }
        if let Some(v) = self.gravity {
            ctx.range(
                field("gravity"),
                v,
                -EFFECT_GRAVITY_MAX,
                EFFECT_GRAVITY_MAX,
                "",
            )?;
        }
        if let Some(v) = self.drag {
            ctx.range(field("drag"), v, 0.0, EFFECT_DRAG_MAX_PER_S, " per second")?;
        }
        if let Some(v) = self.wind {
            ctx.range(field("wind"), v, 0.0, 1.0, "")?;
        }
        if let Some(keys) = &self.color {
            if keys.is_empty() || keys.len() > EFFECT_COLOR_KEYS_MAX {
                return Err(ctx.invalid(
                    field("color"),
                    format!("{} keys", keys.len()),
                    format!("it must hold 1 to {EFFECT_COLOR_KEYS_MAX} keys [r, g, b, a]"),
                ));
            }
            for (key, rgba) in keys.iter().enumerate() {
                for (channel, &c) in rgba.iter().enumerate() {
                    ctx.range(
                        || field(&format!("color[{key}][{channel}]")),
                        f64::from(c),
                        0.0,
                        1.0,
                        "",
                    )?;
                }
            }
        }
        if let Some(v) = self.spin_degps {
            ctx.range(
                field("spin_degps"),
                v,
                0.0,
                EFFECT_SPIN_MAX_DEGPS,
                " degrees per second",
            )?;
        }
        Ok(())
    }

    /// The rule of a standing `effect` component over the preset `base` it names: it lets
    /// particles out at a rate, so a burst needs `per_s` and `count` is refused.
    pub(crate) fn check_standing_over(
        &self,
        ctx: Ctx,
        field: &impl Fn(&str) -> String,
        base: &Emitter,
    ) -> Result<(), WorldError> {
        if self.count.is_some() {
            return Err(ctx.invalid(
                field("count"),
                self.count.unwrap_or(0),
                "a standing effect lets particles out at a rate: `count` is for a burst \
                 (effect.burst, or a material's effect); give `per_s`",
            ));
        }
        if self.per_s.is_none() && base.emission.count() > 0 {
            return Err(ctx.invalid(
                field("per_s"),
                "left out",
                format!(
                    "a standing effect lets particles out at a rate, and the preset \"{}\" is \
                     a burst of {} particles: give `per_s` (the particles a second), or use \
                     a preset that is a rate (\"smoke\")",
                    self.preset,
                    base.emission.count()
                ),
            ));
        }
        Ok(())
    }
}

/// What an answer says of a preset that names none: the engine's, and the `packs`' when there
/// are any (`effect.presets` lists them all).
pub(crate) fn unknown_preset_expected(packs: &[String]) -> String {
    let engine: Vec<String> = preset_names().iter().map(|n| format!("\"{n}\"")).collect();
    let mut expected = format!("it must name a preset: {} (the engine's)", list(&engine));
    if packs.is_empty() {
        expected.push_str("; no pack gives another here (effect.presets lists them)");
    } else {
        expected.push_str(&format!(
            " or one a pack gives ({}) (effect.presets lists them)",
            list(packs)
        ));
    }
    expected
}

/// `names` as a list in an error: `a, b or c`.
fn list(names: &[impl AsRef<str>]) -> String {
    let mut all: Vec<String> = names.iter().map(|n| n.as_ref().to_owned()).collect();
    match all.pop() {
        None => String::new(),
        Some(one) if all.is_empty() => one,
        Some(last) => format!("{} or {last}", all.join(", ")),
    }
}
