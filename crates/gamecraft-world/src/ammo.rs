//! Ammunition definitions and the firing order of a full magazine (`docs/design/ballistics.md`,
//! *The round in the shot*): a catalog round is a card the simulation flies instead of the
//! launcher's own numbers, or an inert round (`fires`: a blank, or nothing at all).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

use crate::burst::{ARM_MAX_M, Burst, Impact, check_span};
use crate::error::Ctx;
use crate::limits::MAGAZINE_MAX;
use crate::{Fragmentation, Launcher, WorldError, is_asset_path};

/// A projectile type, independent of the launcher that fires it (`docs/design/projects.md`,
/// *Ammunition*). What flies is the card (`muzzle_velocity_mps`, `mass_kg`,
/// `ballistic_coefficient`, and the optional projectile numbers); `fires` says whether
/// anything flies at all. Every optional field takes `null` as absent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ammo {
    /// Catalog id.
    pub id: String,
    /// Display name, 1 to 64 characters.
    pub name: String,
    /// Magazine compatibility label, 1 to 32 characters.
    pub calibre: String,
    /// Uninterpreted JSON object, at most 4 KiB as written.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "meta_option"
    )]
    pub meta: Option<AmmoMeta>,
    /// What the round does when fired ([`Fires`]). Default `projectile`, not written when it
    /// is the default.
    #[serde(
        default,
        skip_serializing_if = "Fires::is_projectile",
        deserialize_with = "fires_of"
    )]
    pub fires: Fires,
    /// Muzzle velocity, metres per second. Required for a projectile round; for a blank or an
    /// inert round it may be absent or `null` (a number given is kept as it is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muzzle_velocity_mps: Option<f64>,
    /// The barrel `muzzle_velocity_mps` is given at, metres, above 0 and at most 20: a
    /// launcher's shot gets the round's speed at its own barrel ([`Self::muzzle_velocity_at`],
    /// `docs/design/ballistics.md`, *The barrel*). Left out, or set without
    /// `velocity_per_barrel_m`: the speed is the card's at any barrel, as it always was.
    /// Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_barrel_m: Option<f64>,
    /// How much the speed changes per metre of barrel, metres per second per metre, signed (a
    /// rifle's round loses some 40 m/s from a 0.51 m barrel to a 0.37 m one at -300), from
    /// `reference_barrel_m`: at that barrel the speed is `muzzle_velocity_mps` itself. Needs
    /// `reference_barrel_m`. Left out: the speed does not change with the barrel. Written only
    /// when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity_per_barrel_m: Option<f64>,
    /// Projectile mass, kilograms, as [`Self::muzzle_velocity_mps`] is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
    /// G7 ballistic coefficient, kilograms per square metre, as
    /// [`Self::muzzle_velocity_mps`] is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ballistic_coefficient: Option<f64>,
    /// Projectile diameter, millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    /// The mass of the whole cartridge (case, powder and projectile), kilograms, 0 to 1: what
    /// a magazine adds per round to the mass it carries (`docs/design/inventory.md`). `null` or
    /// absent counts 0, and `inventory.get` warns once per round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cartridge_mass_kg: Option<f64>,
    /// Hard-material penetration factor; defaults to 1 (`null` is the default too).
    #[serde(
        default = "one",
        skip_serializing_if = "is_one",
        deserialize_with = "null_default"
    )]
    pub penetrator: f64,
    /// Tissue penetration depth, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tissue_depth_m: Option<f64>,
    /// The round's penetration of armour, millimetres of rolled homogeneous armour equivalent
    /// at `penetration_ref_mps` ([`Launcher::penetration_mm`]); both together or neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penetration_mm: Option<f64>,
    /// The speed `penetration_mm` is given at, metres per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penetration_ref_mps: Option<f64>,
    /// How the projectile fragments in tissue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragmentation: Option<Fragmentation>,
    /// Pack sound event for the shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_event: Option<String>,
    /// Visible tracer and its distances.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracer: Option<Tracer>,
    /// Projectile tip colour, linear RGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip_color: Option<[f64; 3]>,
    /// Asset for the spent case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case: Option<AmmoCase>,
    /// What goes off where the round first meets something ([`Burst`], `docs/design/burst.md`):
    /// it stops there, once, and does not go through or bounce. Only a round that fires a
    /// projectile has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst: Option<Box<Burst>>,
    /// How far from the muzzle the round arms, metres, `[least, most]`, each 0 to 10000: each
    /// shot draws its own from the world's seed. What it meets nearer makes it an ordinary round
    /// for good. Only with `burst`; left out, it is armed from the muzzle on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm_m: Option<[f64; 2]>,
    /// The effect and the sound where the round hits, by the surface ([`Impact`]), in the place
    /// of the engine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact: Option<Box<Impact>>,
}

/// `fires` as JSON: its name, and an error that names the field for anything else (serde's
/// own message for an unknown variant names neither the field nor the round).
fn fires_of<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Fires, D::Error> {
    let text = String::deserialize(deserializer).map_err(|_| {
        serde::de::Error::custom("fires must be a name: \"projectile\", \"blank\" or \"none\"")
    })?;
    match text.as_str() {
        "projectile" => Ok(Fires::Projectile),
        "blank" => Ok(Fires::Blank),
        "none" => Ok(Fires::None),
        other => Err(serde::de::Error::custom(format!(
            "fires is {other:?}; it must be \"projectile\" (the default), \"blank\" or \"none\""
        ))),
    }
}

/// What a round does when fired ([`Ammo::fires`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fires {
    /// A projectile leaves the muzzle and flies with the round's card. The default.
    #[default]
    Projectile,
    /// The report of a shot without a projectile: sound, muzzle effects, the cycle of the
    /// parts and the case, but nothing flies, hits or damages.
    Blank,
    /// Nothing happens on the trigger: the pull is dry, and the action cycles the round out.
    None,
}

impl Fires {
    /// Its name, as in JSON.
    pub const fn name(self) -> &'static str {
        match self {
            Fires::Projectile => "projectile",
            Fires::Blank => "blank",
            Fires::None => "none",
        }
    }

    /// Whether it is the default, `projectile` (serde's `skip_serializing_if` passes the
    /// field by reference).
    pub const fn is_projectile(&self) -> bool {
        matches!(self, Fires::Projectile)
    }
}

/// An uninterpreted JSON object, retaining its original JSON text.
#[derive(Clone, Debug)]
pub struct AmmoMeta(Box<RawValue>);

impl AmmoMeta {
    /// The original JSON text of the object.
    pub fn as_json(&self) -> &str {
        self.0.get()
    }

    /// What the object says, whatever its text: the same JSON value whether it is written over
    /// several lines with its keys unsorted (a pack's file) or compact with its keys sorted
    /// (a save, which is a JSON value). `None` for text that is not JSON, which no reader
    /// makes: the text always comes from a parsed document.
    fn meaning(&self) -> Option<serde_json::Value> {
        serde_json::from_str(self.0.get()).ok()
    }
}

/// The same object, however it is written. A card read typed (a pack's `ammo.json`, a journal
/// file) keeps its `meta` as the pack wrote it, and a card read from a JSON value (a save:
/// `sim.save` answers one, and a host writes and reads it as such) has it compact with its
/// keys sorted. Both are the card the pack wrote, and the journal of a save is compared with
/// the journal of the run card by card (`gamecraft_engine::save_cmds`): before 2026-12-07 the
/// texts were compared, so a save of a pack whose `ammo.json` is laid out over several lines
/// never matched its own run. `meta` is in no hash and nothing in the engine reads it, so only
/// the comparison of two cards is by what the object says; the text each keeps stays as it is.
impl PartialEq for AmmoMeta {
    fn eq(&self, other: &Self) -> bool {
        self.as_json() == other.as_json()
            || match (self.meaning(), other.meaning()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            }
    }
}

impl Serialize for AmmoMeta {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AmmoMeta {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Box::<RawValue>::deserialize(deserializer)?;
        if !value.get().starts_with('{') {
            return Err(serde::de::Error::custom("ammo.meta must be a JSON object"));
        }
        Ok(Self(value))
    }
}

/// `meta`: an object, or `null` as absent.
fn meta_option<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AmmoMeta>, D::Error> {
    Option::<AmmoMeta>::deserialize(deserializer)
}

/// A number with a default, where `null` is the default too.
fn null_default<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(deserializer)?.unwrap_or(1.0))
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    value.to_bits() == 1.0f64.to_bits()
}

/// The least and the most a tracer's `length_m` may be, metres.
pub const TRACER_LENGTH_M: [f64; 2] = [0.1, 200.0];
/// The least and the most a tracer's `width_m` may be, metres.
pub const TRACER_WIDTH_M: [f64; 2] = [0.001, 1.0];
/// The width of a tracer's fire that says none, metres: a flame a few calibres wide.
pub const TRACER_WIDTH_DEFAULT_M: f64 = 0.03;
/// The least and the most a tracer's `brightness_cd` may be, candela.
pub const TRACER_BRIGHTNESS_CD: [f64; 2] = [0.1, 1.0e6];
/// The brightness of a tracer that says none, candela: an estimate of its order, not a
/// measurement (no public figure was found).
pub const TRACER_BRIGHTNESS_DEFAULT_CD: f64 = 500.0;
/// The least and the most a tracer's `min_width_px` may be, pixels of a picture 720 high. The
/// least is the engine's own least width of a fire's core.
pub const TRACER_MIN_WIDTH_PX: [f64; 2] = [2.0, 24.0];
/// How long the streak of a tracer that says no `length_m` is, seconds: what the round flies
/// in four ticks of the simulation (`docs/design/ballistics.md`, *How a tracer looks*). The
/// eye sums what a screen shows over about a tenth of a second, so a point of the picture a
/// streak passes is seen at the share of its contrast that this is of that: two thirds, where
/// one tick of flight gave a sixth, too little by day (2026-12-27).
pub const TRACER_STREAK_S: f64 = 1.0 / 15.0;

/// The colour of a tracer, the distances at which it ignites and burns out, and how it looks
/// (`docs/design/ballistics.md`, *How a tracer looks*).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracer {
    /// Linear RGB, each channel from 0 to 1.
    pub color: [f64; 3],
    /// Ignition distance, metres, at least 0.
    pub ignite_m: f64,
    /// Burnout distance, metres, greater than ignition.
    pub burnout_m: f64,
    /// The length of its streak, metres, from the burning head to where the tail has faded
    /// away ([`TRACER_LENGTH_M`]). Left out: what the round flies in [`TRACER_STREAK_S`]
    /// (four ticks: 57 m at 850 m/s), so that a flight seen from the side has no gaps and a
    /// streak is seen by day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_m: Option<f64>,
    /// How wide its fire is, metres ([`TRACER_WIDTH_M`]). A picture draws it no thinner and no
    /// wider than a few pixels: it stays a point far off and is no bar close by. Left out:
    /// [`TRACER_WIDTH_DEFAULT_M`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_m: Option<f64>,
    /// How bright it burns, candela ([`TRACER_BRIGHTNESS_CD`]): against a dark scene it glows
    /// round its head, by day it is a point. Left out: [`TRACER_BRIGHTNESS_DEFAULT_CD`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness_cd: Option<f64>,
    /// The least width of its fire's core, pixels of a picture 720 high
    /// ([`TRACER_MIN_WIDTH_PX`]; a taller picture draws it larger): over the engine's least of
    /// 2, for a game that wants its tracers thicker at any distance than `width_m` can make
    /// them, since a metre is less than a pixel far off. Left out: the engine's least.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_width_px: Option<f64>,
}

/// The asset and optional node of a spent case.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmmoCase {
    /// GLB path relative to the pack.
    pub asset: String,
    /// Name of a node in the GLB, 1 to 64 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// A consecutive run of one ammunition type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmmoRun {
    /// Catalog id.
    pub ammo: String,
    /// Number of rounds, 1 to 1000.
    pub n: u32,
}

impl Ammo {
    /// The path of a field of this round in an error: `ammo "<id>".<field>`, so a sentence
    /// names the round and the field (`ammo "ball".mass_kg is -1; ...`).
    fn field(&self, field: &str) -> String {
        format!("ammo {:?}.{field}", self.id)
    }

    /// Check the card and the presentation data, naming the round and any invalid field.
    pub fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        ctx.id("ammo.id", &self.id)?;
        for (field, text, max) in [
            ("ammo.name", self.name.as_str(), 64),
            ("ammo.calibre", self.calibre.as_str(), 32),
        ] {
            if text.trim().is_empty() {
                return Err(ctx.invalid(field, "empty", "it must contain a non-space character"));
            }
            ctx.text(field, text, max)?;
        }
        if let Some(meta) = &self.meta
            && meta.as_json().len() > 4096
        {
            return Err(ctx.invalid(
                "ammo.meta",
                format!("{} bytes", meta.as_json().len()),
                "the JSON object must be at most 4096 bytes",
            ));
        }
        self.validate_burst()?;
        if let Some(kg) = self.cartridge_mass_kg {
            ctx.range(self.field("cartridge_mass_kg"), kg, 0.0, 1.0, " kilograms")?;
        }
        // A projectile flies: its card is required and checked as a launcher's is. Nothing
        // flies from a blank or an inert round: the card is optional, and a number given is
        // only kept (a finite number from 0 up).
        if !self.fires.is_projectile() {
            for (field, value) in [
                ("muzzle_velocity_mps", self.muzzle_velocity_mps),
                ("mass_kg", self.mass_kg),
                ("ballistic_coefficient", self.ballistic_coefficient),
                ("diameter_mm", self.diameter_mm),
                ("tissue_depth_m", self.tissue_depth_m),
                ("penetration_mm", self.penetration_mm),
                ("penetration_ref_mps", self.penetration_ref_mps),
            ] {
                if let Some(value) = value
                    && !(value.is_finite() && value >= 0.0)
                {
                    return Err(ctx.invalid(
                        self.field(field),
                        value,
                        format!(
                            "it must be a finite number from 0 up, or absent: nothing flies from \
                             a round that fires {}",
                            self.fires.name()
                        ),
                    ));
                }
            }
            if self.tracer.is_some() {
                return Err(ctx.invalid(
                    self.field("tracer"),
                    "set",
                    format!(
                        "nothing flies from a round that fires {}, so it has no tracer; leave \
                         it out",
                        self.fires.name()
                    ),
                ));
            }
            return self
                .validate_barrel()
                .and_then(|()| self.validate_presentation());
        }
        let required = |field: &str, value: Option<f64>| match value {
            Some(value) => Ok(value),
            None => Err(ctx.invalid(
                self.field(field),
                "absent",
                "it is required when fires is projectile (the default); give it, or set fires \
                 to blank or none",
            )),
        };
        let launcher = Launcher {
            muzzle_velocity_mps: required("muzzle_velocity_mps", self.muzzle_velocity_mps)?,
            mass_kg: required("mass_kg", self.mass_kg)?,
            ballistic_coefficient: required("ballistic_coefficient", self.ballistic_coefficient)?,
            reference_barrel_m: self.reference_barrel_m,
            velocity_per_barrel_m: self.velocity_per_barrel_m,
            diameter_mm: self.diameter_mm,
            penetrator: self.penetrator,
            tissue_depth_m: self.tissue_depth_m,
            penetration_mm: self.penetration_mm,
            penetration_ref_mps: self.penetration_ref_mps,
            fragmentation: self.fragmentation.clone(),
            sound_event: self.sound_event.clone(),
            ..Launcher::default()
        };
        launcher.validate(ctx).map_err(|error| match error {
            WorldError::Invalid {
                entity,
                field,
                value,
                expected,
            } => WorldError::Invalid {
                entity,
                field: field.replacen("launcher.", &self.field(""), 1),
                value,
                expected: expected.replace("launcher.", &self.field("")),
            },
            other => other,
        })?;
        self.validate_presentation()
    }

    /// The barrel fields of this round's card, checked as a launcher's are (`launcher.validate`):
    /// the errors name the round and the field.
    fn validate_barrel(&self) -> Result<(), WorldError> {
        crate::barrel::validate(
            Ctx::WORLD,
            |field| self.field(field),
            self.muzzle_velocity_mps.unwrap_or(0.0),
            self.reference_barrel_m,
            self.velocity_per_barrel_m,
            None,
        )
    }

    /// The speed this round leaves a launcher's barrel of `barrel_m` at, metres per second
    /// (`gamecraft_world::velocity_at_barrel`): the card's `muzzle_velocity_mps` at the
    /// reference barrel it names, changed by `velocity_per_barrel_m` per metre from there where
    /// the card says both and the barrel is given; the card's own number otherwise, bit for bit.
    pub fn muzzle_velocity_at(&self, barrel_m: Option<f64>) -> f64 {
        crate::barrel::velocity_at_barrel(
            self.muzzle_velocity_mps.unwrap_or(0.0),
            self.reference_barrel_m,
            self.velocity_per_barrel_m,
            barrel_m,
        )
    }

    /// Checks the burst, its arming distance and what the round raises where it hits: all three
    /// are a flying round's.
    fn validate_burst(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        for (field, given) in [
            ("burst", self.burst.is_some()),
            ("impact", self.impact.is_some()),
        ] {
            if given && !self.fires.is_projectile() {
                return Err(ctx.invalid(
                    self.field(field),
                    "given",
                    format!(
                        "nothing flies from a round that fires {}, so it hits nothing; leave it \
                         out",
                        self.fires.name()
                    ),
                ));
            }
        }
        if let Some(burst) = &self.burst {
            burst.check(ctx, &self.field("burst"))?;
        }
        if let Some(impact) = &self.impact {
            impact.check(ctx, &self.field("impact"))?;
        }
        if let Some(span) = self.arm_m {
            if self.burst.is_none() {
                return Err(ctx.invalid(
                    self.field("arm_m"),
                    format!("{span:?}"),
                    "it is the arming distance of a `burst`, and the round has none; give it one \
                     or leave `arm_m` out",
                ));
            }
            check_span(ctx, &self.field("arm_m"), span, ARM_MAX_M, " metres")?;
        }
        Ok(())
    }

    /// Checks the tracer, the tip colour and the case, whatever the round does when fired.
    fn validate_presentation(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if let Some(tracer) = &self.tracer {
            color(ctx, &self.field("tracer.color"), tracer.color)?;
            if !tracer.ignite_m.is_finite() || tracer.ignite_m < 0.0 {
                return Err(ctx.invalid(
                    self.field("tracer.ignite_m"),
                    tracer.ignite_m,
                    "it must be a finite number at least 0 metres",
                ));
            }
            if !tracer.burnout_m.is_finite() || tracer.burnout_m <= tracer.ignite_m {
                return Err(ctx.invalid(
                    self.field("tracer.burnout_m"),
                    tracer.burnout_m,
                    format!(
                        "it must be a finite number greater than {}",
                        self.field("tracer.ignite_m")
                    ),
                ));
            }
            for (field, value, [least, most], unit) in [
                (
                    "tracer.length_m",
                    tracer.length_m,
                    TRACER_LENGTH_M,
                    "metres",
                ),
                ("tracer.width_m", tracer.width_m, TRACER_WIDTH_M, "metres"),
                (
                    "tracer.min_width_px",
                    tracer.min_width_px,
                    TRACER_MIN_WIDTH_PX,
                    "pixels",
                ),
                (
                    "tracer.brightness_cd",
                    tracer.brightness_cd,
                    TRACER_BRIGHTNESS_CD,
                    "candela",
                ),
            ] {
                if let Some(value) = value
                    && !(least..=most).contains(&value)
                {
                    return Err(ctx.invalid(
                        self.field(field),
                        value,
                        format!("it must be from {least} to {most} {unit}"),
                    ));
                }
            }
        }
        if let Some(tip) = self.tip_color {
            color(ctx, &self.field("tip_color"), tip)?;
        }
        if let Some(case) = &self.case {
            if !is_asset_path(&case.asset) || !case.asset.ends_with(".glb") {
                return Err(ctx.invalid(
                    self.field("case.asset"),
                    &case.asset,
                    "it must be a relative pack path ending in .glb",
                ));
            }
            if let Some(node) = &case.node {
                if node.is_empty() {
                    return Err(ctx.invalid(
                        self.field("case.node"),
                        "empty",
                        "it must be 1 to 64 characters long",
                    ));
                }
                ctx.text(self.field("case.node"), node, 64)?;
            }
        }
        Ok(())
    }
}

fn color(ctx: Ctx, field: &str, values: [f64; 3]) -> Result<(), WorldError> {
    for (index, value) in values.into_iter().enumerate() {
        ctx.range(|| format!("{field}[{index}]"), value, 0.0, 1.0, "")?;
    }
    Ok(())
}

pub(crate) fn validate_loadout(launcher: &Launcher, ctx: Ctx) -> Result<(), WorldError> {
    if let Some(id) = &launcher.ammo {
        ctx.id("launcher.ammo", id)?;
    }
    if launcher.loadout.is_some() && launcher.pattern.is_some() {
        return Err(ctx.invalid(
            "launcher.pattern",
            "set with launcher.loadout",
            "use either launcher.loadout or launcher.pattern, not both",
        ));
    }
    for (field, runs) in [
        ("launcher.loadout", &launcher.loadout),
        ("launcher.pattern", &launcher.pattern),
    ] {
        if let Some(runs) = runs {
            if runs.is_empty() || runs.len() > MAGAZINE_MAX as usize {
                return Err(ctx.invalid(
                    field,
                    runs.len(),
                    format!("it must contain 1 to {MAGAZINE_MAX} entries"),
                ));
            }
            for (index, run) in runs.iter().enumerate() {
                ctx.id(|| format!("{field}[{index}].ammo"), &run.ammo)?;
                if !(1..=1000).contains(&run.n) {
                    return Err(ctx.invalid(
                        || format!("{field}[{index}].n"),
                        run.n,
                        "it must be from 1 to 1000",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Check every ammunition id named by the launcher against the catalog.
pub fn validate_ammo_refs(launcher: &Launcher, catalog: &[Ammo]) -> Result<(), WorldError> {
    let ctx = Ctx::WORLD;
    validate_loadout(launcher, ctx)?;
    let check = |field: &str, id: &str| {
        if catalog.iter().any(|ammo| ammo.id == id) {
            Ok(())
        } else {
            Err(ctx.invalid(field, id, "no ammunition in the catalog has this id"))
        }
    };
    if let Some(id) = &launcher.ammo {
        check("launcher.ammo", id)?;
    }
    for (field, runs) in [
        ("launcher.loadout", &launcher.loadout),
        ("launcher.pattern", &launcher.pattern),
    ] {
        if let Some(runs) = runs {
            for (index, run) in runs.iter().enumerate() {
                check(&format!("{field}[{index}].ammo"), &run.ammo)?;
            }
        }
    }
    Ok(())
}

impl Launcher {
    /// Whether the launcher names ammunition: a default round, a loadout or a pattern. Only
    /// then does a round's id enter what the simulation reports and hashes; a launcher
    /// without fires as it always did.
    pub fn names_ammo(&self) -> bool {
        self.ammo.is_some() || self.loadout.is_some() || self.pattern.is_some()
    }
}

/// Ammunition fired at `index` from a full magazine, or none if not specified or exhausted.
pub fn round_at(launcher: &Launcher, index: u32) -> Option<&str> {
    if index >= launcher.magazine {
        return None;
    }
    let (runs, mut offset) = if let Some(runs) = &launcher.loadout {
        (runs, u64::from(index))
    } else if let Some(runs) = &launcher.pattern {
        let length = runs
            .iter()
            .fold(0_u64, |sum, run| sum.saturating_add(u64::from(run.n)));
        if length == 0 {
            return None;
        }
        (runs, u64::from(index) % length)
    } else {
        return launcher.ammo.as_deref();
    };
    for run in runs {
        if offset < u64::from(run.n) {
            return Some(&run.ammo);
        }
        offset -= u64::from(run.n);
    }
    None
}
