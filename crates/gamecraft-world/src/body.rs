//! The body of an entity, in two senses: the body of a character, where a round hits it,
//! what a hit costs there and the armour it wears (`docs/design/ballistics.md`, *Bodies*);
//! and the `body` component, which makes an entity a rigid body the physics moves while a
//! simulation runs (`docs/design/physics.md`).
//!
//! # The body of a character
//!
//! A character with a `hit_zones` component or a `plates` component has **hit zones**: a small
//! set of capsules laid out along the axis of its body, in the body's own frame (the soles at 0,
//! the crown at 1, right and front by its facing), put where its posture has the body while the
//! simulation runs. Each zone has a share of the damage a round's energy does there, may down
//! the character at once above an energy, and may be a limb, with the bone a round that passes
//! through it breaks. A character with neither component
//! is what it always was: one hit volume and one scalar health.
//!
//! - **Zones** ([`HitZone`]): eight by default ([`HitZone::defaults`]): `head`, `thorax`,
//!   `abdomen`, `pelvis`, `arm_left`, `arm_right`, `leg_left` and `leg_right`. A `hit_zones`
//!   component replaces a default by name or adds a zone.
//! - **Plates** ([`Plate`]): armour worn over a zone, made of a material of the world's
//!   `materials` with a thickness, on the sides it faces ([`PlateSides`]: one or more of
//!   [`PlateFacing`]) and, since 2026-12-01, over a band of the zone's own length (`from`, `to`:
//!   a helmet leaves the face open). A round meets the plate first and stops in it, goes through
//!   it or bounces off it as it would with a wall of the same material; what stops there costs
//!   the body a stated share of its damage, and what goes through meets the zone with what is
//!   left. Where the plate does not cover, the round meets the zone as if it wore nothing.
//!
//! # The rigid body
//!
//! A `body` component makes the entity's shape or model a rigid body while a simulation runs:
//! the physics moves it, and every tick its pose is written back into the entity ([`Body`]).
//! A character cannot be a body, nor can a prefab's child: a parent moves both ([`Body`]). A
//! body may have children: while the world plays the tick carries them, and below the body
//! none of them holds a collider.

use crate::WorldError;
use crate::entity::is_plain_name;
use crate::error::Ctx;
use crate::limits::{
    BODY_CENTRE_OFFSET_MAX_M, BODY_FRICTION_MAX, BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, MAX_PLATES,
    MAX_ZONE_NAME_CHARS, MAX_ZONES, PLATE_THICKNESS_MAX_M, PLATE_WIDTH_MAX_M,
    ZONE_BLEED_MAX_ML_PER_MIN, ZONE_DAMAGE_MAX, ZONE_DOWN_ABOVE_MAX_J, ZONE_DOWN_AFTER_MAX_S,
    ZONE_FRACTURE_MAX_J, ZONE_ISCHAEMIA_MAX_S,
};
use crate::treatment::TreatSite;
use serde::de::{IntoDeserializer, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Only an offset that moves something is written.
fn is_no_offset(v: &[f64; 3]) -> bool {
    *v == [0.0; 3]
}

/// Only a zone that is junctional says so.
fn is_false(v: &bool) -> bool {
    !*v
}

/// Bit equality: only the exact default is left out.
fn is_one(v: &f64) -> bool {
    v.to_bits() == 1.0f64.to_bits()
}

/// The default of a [`Plate`]'s `to`: the upper end of the zone.
fn one() -> f64 {
    1.0
}

/// A limb of a body: what the simulation keeps a function for ([`crate::combat`] docs). A
/// round that goes through the limb's zone lowers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limb {
    /// The left arm.
    ArmLeft,
    /// The right arm.
    ArmRight,
    /// The left leg.
    LegLeft,
    /// The right leg.
    LegRight,
}

impl Limb {
    /// The four limbs, as [`Limb::index`] numbers them.
    pub const ALL: [Limb; 4] = [Limb::ArmLeft, Limb::ArmRight, Limb::LegLeft, Limb::LegRight];

    /// The name, as a command gives and JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            Limb::ArmLeft => "arm_left",
            Limb::ArmRight => "arm_right",
            Limb::LegLeft => "leg_left",
            Limb::LegRight => "leg_right",
        }
    }

    /// The limb of a name (`arm_left`, ...); `None` for any other.
    pub fn parse(name: &str) -> Option<Limb> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }

    /// Its number among [`Limb::ALL`].
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|l| *l == self).unwrap_or(0)
    }
}

/// What a tourniquet on a limb's zone costs the limb (`docs/design/ballistics.md`, *Treatment
/// and healing*): the `ischaemia` block of a zone with a `limb`. A tourniquet stops the blood
/// reaching what lies below it, and a limb without blood loses its function and, after long
/// enough, is lost. While a tourniquet is on the zone the simulation counts, in whole ticks,
/// how long the limb has been without blood (the ticks add up over the tourniquets on it); the
/// limb works at a share of its function that is 1 until `suffers_after_s` and falls in a
/// straight line to 0 at `lost_after_s`, from where the limb is lost for good. Left out, as in
/// every world before it, a limb under a tourniquet loses nothing. The engine has the rule; a
/// pack has the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ischaemia {
    /// How long the limb is without blood before it begins to lose function, seconds, above 0
    /// and at most [`lost_after_s`](Self::lost_after_s): whole ticks, rounded up.
    pub suffers_after_s: f64,
    /// How long the limb is without blood before it is lost for good, seconds, at least
    /// [`suffers_after_s`](Self::suffers_after_s) and at most [`ZONE_ISCHAEMIA_MAX_S`]: whole
    /// ticks, rounded up. A lost limb works never again, whatever is done to it.
    pub lost_after_s: f64,
    /// What taking the tourniquet off costs the body once the limb was long without blood
    /// ([`Reperfusion`]). Left out: a release costs nothing, as in every world before it. Not
    /// written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reperfusion: Option<Reperfusion>,
}

/// What it costs the body when the blood comes back to a limb that was long without it
/// (`docs/design/ballistics.md`, *Reperfusion*): the `reperfusion` block of an `ischaemia`
/// block. The blood that returns washes out what the limb built up without oxygen (potassium,
/// acid, myoglobin), and a casualty can go down or die of it at the moment of the release. The
/// simulation counts, per limb, the whole ticks it has been without blood since the blood last
/// came back to it; when the last tourniquet that starves the limb comes off, the body loses
/// at once a share of its `max` health that is 0 up to `above_s`, a straight line up to `takes`
/// at `worst_at_s`, and no more after. The engine has the rule; a pack has the numbers: the
/// literature gives bands of time and outcomes of treated casualties, no dose.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reperfusion {
    /// How long the limb is without blood, since the blood last came back to it, before a
    /// release costs the body anything, seconds, above 0 and at most [`ZONE_ISCHAEMIA_MAX_S`]:
    /// whole ticks, rounded up.
    pub above_s: f64,
    /// From when a release costs all it can, seconds, at least [`above_s`](Self::above_s) and
    /// at most [`ZONE_ISCHAEMIA_MAX_S`]: whole ticks, rounded up.
    pub worst_at_s: f64,
    /// The share of the body's `max` health a release takes from `worst_at_s` on, above 0 and
    /// at most 1.
    pub takes: f64,
}

/// One zone of a body: a capsule in the body's own frame.
///
/// The body's length runs along the axis its posture gives it, from the soles (0) to the crown
/// (1), however it stands, crouches or lies; its width is the capsule's `radius_m`. The zone
/// covers the band from [`from`](Self::from) to [`to`](Self::to) of that length, `radius` wide
/// (a share of the body's radius) around an axis `offset` of the body's radius to the right.
/// The capsule that spans the band is shorter than the band by its width at both ends; a band
/// shorter than its width is a sphere at its middle. The simulation shrinks a zone wherever
/// the body's capsule is too short or too thin to hold it, so a zone never leaves the capsule a
/// round is tested against first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HitZone {
    /// Its name: a plain name of at most 32 ASCII letters, digits, `-` and `_`, such as
    /// `head`. A plate names its zone by it; the `hit`, `penetrate` and `down` events say it.
    pub name: String,
    /// Where the zone starts: a share of the body's length from the soles (0 the soles, 1 the
    /// crown), 0 to below 1. Default 0.
    pub from: f64,
    /// Where it ends: a share of the body's length, above `from` and at most 1. Default 0 (so a
    /// zone that says none is refused, naming the field).
    pub to: f64,
    /// How wide it is: a share of the body's radius (the character's `radius_m`), above 0; with
    /// `offset` at most 1, so the zone lies within the body. Default 0 (refused).
    pub radius: f64,
    /// How far its axis is off the body's, to the right (negative: left), as a share of the
    /// body's radius. Default 0; written only when it is not 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub offset: f64,
    /// What a hit there counts, as a multiple of the damage the same energy deposited in the
    /// thorax does (`damage_per_joule`): 0 to 100. Default 1; written only when it is not 1.
    #[serde(skip_serializing_if = "is_one")]
    pub damage: f64,
    /// A hit that deposits at least this much energy in the zone, joules, downs the character
    /// at once whatever its health. Left out: a hit there downs only through health. Not
    /// written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub down_above_j: Option<f64>,
    /// How long a character hit there keeps fighting before it goes down, seconds, above 0
    /// and at most 3600: a hit that leaves at least [`down_after_above_j`](Self::down_after_above_j)
    /// there starts a clock, and the character goes down when the simulation reaches the tick
    /// it counts to. Until then it acts as the wound left it. Left out: a hit there downs only
    /// at once ([`down_above_j`](Self::down_above_j)) or through health. Not written when left
    /// out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub down_after_s: Option<f64>,
    /// The energy, joules, a hit must leave in the zone to start the clock of
    /// [`down_after_s`](Self::down_after_s): 0 to [`ZONE_DOWN_ABOVE_MAX_J`]. Left out: 0, any hit
    /// that leaves energy there starts it. It means nothing without `down_after_s`, so the two
    /// are refused together. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub down_after_above_j: Option<f64>,
    /// The limb it is: a round that goes through the zone lowers that limb's function. Left
    /// out: not a limb. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limb: Option<Limb>,
    /// The bone in that limb: a capsule on the zone's axis, this wide as a share of the
    /// zone's radius (above 0 and at most 1; 0.25 is a femur 3 cm across in a thigh 12 cm
    /// wide). A round whose way through the zone passes within it breaks the limb: its
    /// function is gone at once, and a broken leg carries no weight ([`Limb`]). Only on a
    /// zone with a `limb`. Left out: no bone, and a round through the zone only lowers the
    /// limb's function by the share of its depth spent there. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bone_radius: Option<f64>,
    /// The energy, joules, a round must still carry when it reaches the bone to break it
    /// (0 to [`ZONE_FRACTURE_MAX_J`]). Left out: 0, so any round that reaches the bone breaks
    /// it; a pack that wants pistol rounds to leave a bone whole sets it higher. Refused
    /// without `bone_radius`. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fracture_above_j: Option<f64>,
    /// How fast a character hit there bleeds, millilitres per minute, 0 to
    /// [`ZONE_BLEED_MAX_ML_PER_MIN`]: a hit that leaves at least
    /// [`bleed_above_j`](Self::bleed_above_j) there opens a wound of that rate, and the rates of
    /// a character's wounds add up; when it has lost `bleed_down_share` of its
    /// `blood_volume_ml` ([`crate::Health`]) it goes down. Left out, or 0: a hit there does
    /// not bleed. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bleed_ml_per_min: Option<f64>,
    /// The energy, joules, a hit must leave in the zone to open the bleeding wound of
    /// [`bleed_ml_per_min`](Self::bleed_ml_per_min): 0 to [`ZONE_DOWN_ABOVE_MAX_J`]. Left out: 0,
    /// any hit that leaves energy there opens it. It means nothing without `bleed_ml_per_min`,
    /// so the two are refused together. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bleed_above_j: Option<f64>,
    /// A zone of the body's junctions (the groin, the axilla, the neck) that a dressing made
    /// for them is for ([`crate::treatment`] docs): without a `limb` such a zone would be
    /// truncal, which a tourniquet reaches no better. A pack marks the zones it split off
    /// for them; the defaults say nothing, so no world's text moves. Default false; written
    /// only when it is true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub junctional: bool,
    /// What a tourniquet on the zone costs its limb ([`Ischaemia`]): only on a zone with a
    /// `limb`. Left out: the limb is without blood for as long as the tourniquet is on and
    /// loses nothing. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ischaemia: Option<Ischaemia>,
}

impl Default for HitZone {
    fn default() -> Self {
        HitZone {
            name: String::new(),
            from: 0.0,
            to: 0.0,
            radius: 0.0,
            offset: 0.0,
            damage: 1.0,
            down_above_j: None,
            down_after_s: None,
            down_after_above_j: None,
            limb: None,
            bone_radius: None,
            fracture_above_j: None,
            bleed_ml_per_min: None,
            bleed_above_j: None,
            junctional: false,
            ischaemia: None,
        }
    }
}

impl HitZone {
    /// Whether a treatment that goes on `site` may go on this zone: a zone with a `limb` is
    /// a limb's zone, one marked `junctional` is a junction's, and one without a `limb` that
    /// is not is truncal ([`TreatSite`] docs).
    pub fn takes(&self, site: TreatSite) -> bool {
        match site {
            TreatSite::Limb => self.limb.is_some(),
            TreatSite::Junctional => self.junctional,
            TreatSite::Truncal => self.limb.is_none() && !self.junctional,
        }
    }

    /// The zone of the body that says none of its own: a person of 1.8 m with the capsule's
    /// default radius of 0.3 m (the shares hold for any size). A tuning table: the proportions
    /// of a standing body, the multipliers of `docs/design/ballistics.md`.
    ///
    /// | zone | band of the length | radius | offset | damage | downs above | limb |
    /// |---|---|---|---|---|---|---|
    /// | `head` | 0.86 to 1.00 | 0.40 | 0 | 4 | 80 J | |
    /// | `thorax` | 0.70 to 0.86 | 0.63 | 0 | 1 | 2500 J | |
    /// | `abdomen` | 0.58 to 0.70 | 0.57 | 0 | 0.9 | | |
    /// | `pelvis` | 0.50 to 0.58 | 0.57 | 0 | 0.8 | | |
    /// | `arm_left`, `arm_right` | 0.44 to 0.80 | 0.18 | -0.72, +0.72 | 0.6 | | arm |
    /// | `leg_left`, `leg_right` | 0.05 to 0.47 | 0.40 | -0.35, +0.35 | 0.6 | | leg |
    ///
    /// (`radius` and `offset` are shares of the body's radius.) None declares a bone: a pack
    /// gives its thigh and upper arm zones `bone_radius` and `fracture_above_j`
    /// (`docs/design/ballistics.md`, *Bodies*). None of them downs after a delay
    /// (`down_after_s`) or bleeds (`bleed_ml_per_min`): that a wound takes a character out after
    /// seconds or minutes, by a clock or by blood loss, is a pack's choice, with the values
    /// `docs/design/ballistics.md` recommends.
    pub fn defaults() -> [HitZone; 8] {
        [
            zone("head", [0.86, 1.00, 0.40, 0.0], 4.0, Some(80.0), None),
            zone("thorax", [0.70, 0.86, 0.63, 0.0], 1.0, Some(2500.0), None),
            zone("abdomen", [0.58, 0.70, 0.57, 0.0], 0.9, None, None),
            zone("pelvis", [0.50, 0.58, 0.57, 0.0], 0.8, None, None),
            zone(
                "arm_left",
                [0.44, 0.80, 0.18, -0.72],
                0.6,
                None,
                Some(Limb::ArmLeft),
            ),
            zone(
                "arm_right",
                [0.44, 0.80, 0.18, 0.72],
                0.6,
                None,
                Some(Limb::ArmRight),
            ),
            zone(
                "leg_left",
                [0.05, 0.47, 0.40, -0.35],
                0.6,
                None,
                Some(Limb::LegLeft),
            ),
            zone(
                "leg_right",
                [0.05, 0.47, 0.40, 0.35],
                0.6,
                None,
                Some(Limb::LegRight),
            ),
        ]
    }

    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        if !is_plain_name(&self.name, MAX_ZONE_NAME_CHARS) {
            return Err(ctx.invalid(
                format!("{at}.name"),
                &self.name,
                format!(
                    "it must be a plain name: 1 to {MAX_ZONE_NAME_CHARS} ASCII letters, digits, \
                     `-` and `_`, such as \"head\"; a plate and the events name the zone by it"
                ),
            ));
        }
        ctx.range(format!("{at}.from"), self.from, 0.0, 1.0, "")?;
        ctx.range(format!("{at}.to"), self.to, 0.0, 1.0, "")?;
        if self.to <= self.from {
            return Err(ctx.invalid(
                format!("{at}.to"),
                self.to,
                format!(
                    "it must be above `{at}.from` {} (a zone covers a band of the body's length)",
                    self.from
                ),
            ));
        }
        if !(self.radius.is_finite() && self.radius > 0.0) {
            return Err(ctx.invalid(
                format!("{at}.radius"),
                self.radius,
                "it must be a finite number above 0 (a share of the body's radius)",
            ));
        }
        ctx.range(format!("{at}.offset"), self.offset, -1.0, 1.0, "")?;
        if self.radius + self.offset.abs() > 1.0 {
            return Err(ctx.invalid(
                format!("{at}.radius"),
                self.radius,
                format!(
                    "with `{at}.offset` {} it must be at most {} (a zone lies within the body's \
                     capsule: radius and offset are shares of its radius)",
                    self.offset,
                    1.0 - self.offset.abs()
                ),
            ));
        }
        ctx.range(
            format!("{at}.damage"),
            self.damage,
            0.0,
            ZONE_DAMAGE_MAX,
            "",
        )?;
        if let Some(joules) = self.down_above_j {
            ctx.range(
                format!("{at}.down_above_j"),
                joules,
                0.0,
                ZONE_DOWN_ABOVE_MAX_J,
                " joules",
            )?;
        }

        if let Some(share) = self.bone_radius {
            if !(share.is_finite() && share > 0.0) || share > 1.0 {
                return Err(ctx.invalid(
                    format!("{at}.bone_radius"),
                    share,
                    "it must be a finite number above 0 and at most 1 (a share of the zone's \
                     radius: 0.25 is a femur in a thigh)",
                ));
            }
            if self.limb.is_none() {
                return Err(ctx.invalid(
                    format!("{at}.bone_radius"),
                    share,
                    "a broken bone disables a limb, so a zone with a bone needs `limb` \
                     (arm_left, arm_right, leg_left, leg_right); add `limb` or leave \
                     `bone_radius` out",
                ));
            }
        }
        if let Some(joules) = self.fracture_above_j {
            ctx.range(
                format!("{at}.fracture_above_j"),
                joules,
                0.0,
                ZONE_FRACTURE_MAX_J,
                " joules",
            )?;
            if self.bone_radius.is_none() {
                return Err(ctx.invalid(
                    format!("{at}.fracture_above_j"),
                    joules,
                    "it says with how much energy left a round breaks the bone, but the zone \
                     has no bone: add `bone_radius` or leave `fracture_above_j` out",
                ));
            }
        }
        if let Some(seconds) = self.down_after_s
            && !(seconds.is_finite() && seconds > 0.0 && seconds <= ZONE_DOWN_AFTER_MAX_S)
        {
            return Err(ctx.invalid(
                format!("{at}.down_after_s"),
                seconds,
                format!(
                    "it must be a finite number above 0 and at most {ZONE_DOWN_AFTER_MAX_S} seconds \
                     (how long a character hit there keeps fighting before it goes down)"
                ),
            ));
        }
        if let Some(joules) = self.down_after_above_j {
            ctx.range(
                format!("{at}.down_after_above_j"),
                joules,
                0.0,
                ZONE_DOWN_ABOVE_MAX_J,
                " joules",
            )?;
            if self.down_after_s.is_none() {
                return Err(ctx.invalid(
                    format!("{at}.down_after_above_j"),
                    joules,
                    "it is the energy a hit must leave here to start the clock of `down_after_s`, \
                     which this zone does not have; give `down_after_s` too, or leave it out",
                ));
            }
        }
        if let Some(rate) = self.bleed_ml_per_min {
            ctx.range(
                format!("{at}.bleed_ml_per_min"),
                rate,
                0.0,
                ZONE_BLEED_MAX_ML_PER_MIN,
                " millilitres per minute (how fast a character hit there bleeds; 0 does not bleed)",
            )?;
        }
        if let Some(joules) = self.bleed_above_j {
            ctx.range(
                format!("{at}.bleed_above_j"),
                joules,
                0.0,
                ZONE_DOWN_ABOVE_MAX_J,
                " joules",
            )?;
            if self.bleed_ml_per_min.is_none() {
                return Err(ctx.invalid(
                    format!("{at}.bleed_above_j"),
                    joules,
                    "it is the energy a hit must leave here to open a bleeding wound, but the zone \
                     does not bleed; give `bleed_ml_per_min` too, or leave it out",
                ));
            }
        }
        if let Some(block) = &self.ischaemia {
            block.validate(ctx, at)?;
            if self.limb.is_none() {
                return Err(ctx.invalid(
                    format!("{at}.ischaemia"),
                    "given",
                    format!(
                        "a tourniquet starves the limb it is tied to, and the zone {} has no \
                         `limb` (arm_left, arm_right, leg_left, leg_right); add `limb` or \
                         leave `ischaemia` out",
                        self.name
                    ),
                ));
            }
        }
        Ok(())
    }
}

impl Ischaemia {
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        for (field, seconds) in [
            ("suffers_after_s", self.suffers_after_s),
            ("lost_after_s", self.lost_after_s),
        ] {
            if !(seconds.is_finite() && seconds > 0.0 && seconds <= ZONE_ISCHAEMIA_MAX_S) {
                return Err(ctx.invalid(
                    format!("{at}.ischaemia.{field}"),
                    seconds,
                    format!(
                        "it must be a finite number above 0 and at most {ZONE_ISCHAEMIA_MAX_S} \
                         seconds (how long the limb is without blood)"
                    ),
                ));
            }
        }
        if self.lost_after_s < self.suffers_after_s {
            return Err(ctx.invalid(
                format!("{at}.ischaemia.lost_after_s"),
                self.lost_after_s,
                format!(
                    "a limb is lost no sooner than it begins to suffer: it must be at least \
                     `ischaemia.suffers_after_s` {}",
                    self.suffers_after_s
                ),
            ));
        }
        if let Some(reperfusion) = &self.reperfusion {
            reperfusion.validate(ctx, at)?;
        }
        Ok(())
    }
}

impl Reperfusion {
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        for (field, seconds) in [("above_s", self.above_s), ("worst_at_s", self.worst_at_s)] {
            if !(seconds.is_finite() && seconds > 0.0 && seconds <= ZONE_ISCHAEMIA_MAX_S) {
                return Err(ctx.invalid(
                    format!("{at}.ischaemia.reperfusion.{field}"),
                    seconds,
                    format!(
                        "it must be a finite number above 0 and at most {ZONE_ISCHAEMIA_MAX_S} \
                         seconds (how long the limb is without blood)"
                    ),
                ));
            }
        }
        if self.worst_at_s < self.above_s {
            return Err(ctx.invalid(
                format!("{at}.ischaemia.reperfusion.worst_at_s"),
                self.worst_at_s,
                format!(
                    "a release costs no less for a limb that was longer without blood: \
                     `worst_at_s` must be at least `ischaemia.reperfusion.above_s` {}",
                    self.above_s
                ),
            ));
        }
        if !(self.takes.is_finite() && self.takes > 0.0 && self.takes <= 1.0) {
            return Err(ctx.invalid(
                format!("{at}.ischaemia.reperfusion.takes"),
                self.takes,
                "it must be above 0 and at most 1 (the share of the body's `max` health the \
                 release takes at the worst)",
            ));
        }
        Ok(())
    }
}

/// One row of [`HitZone::defaults`]: its name, `[from, to, radius, offset]`, its damage and
/// what downs at once or is a limb. No default declares a bone, downs after a delay or bleeds.
fn zone(
    name: &str,
    [from, to, radius, offset]: [f64; 4],
    damage: f64,
    down_above_j: Option<f64>,
    limb: Option<Limb>,
) -> HitZone {
    HitZone {
        name: name.to_owned(),
        from,
        to,
        radius,
        offset,
        damage,
        down_above_j,
        down_after_s: None,
        down_after_above_j: None,
        limb,
        bone_radius: None,
        fracture_above_j: None,
        bleed_ml_per_min: None,
        bleed_above_j: None,
        junctional: false,
        ischaemia: None,
    }
}

/// The `hit_zones` component of a character: the zones of its body, those that differ from
/// the defaults. A character with it (or with a `plates` component) has hit zones; one with
/// neither is hit as one volume.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HitZones {
    /// The body's zones that replace a default of the same name or add one, at most 32 with
    /// the defaults: the defaults come first, in their order, each replaced where a zone here
    /// has its name, then the zones here that add a name, in the order listed. Default none.
    pub zones: Vec<HitZone>,
}

impl HitZones {
    /// The body's zones: [`HitZone::defaults`], each replaced by the zone of [`Self::zones`]
    /// that has its name, then the zones of `zones` that add a name.
    pub fn effective(&self) -> Vec<HitZone> {
        let mut out = HitZone::defaults().to_vec();
        for mine in &self.zones {
            match out.iter_mut().find(|z| z.name == mine.name) {
                Some(slot) => *slot = mine.clone(),
                None => out.push(mine.clone()),
            }
        }
        out
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let total = HitZone::defaults().len() + self.zones.len();
        if total > MAX_ZONES {
            return Err(ctx.invalid(
                "components.hit_zones.zones",
                format!("{total} zones with the defaults"),
                format!("a body has at most {MAX_ZONES} zones"),
            ));
        }
        for (i, zone) in self.zones.iter().enumerate() {
            zone.validate(ctx, &format!("components.hit_zones.zones[{i}]"))?;
            if self.zones.iter().take(i).any(|z| z.name == zone.name) {
                return Err(ctx.invalid(
                    format!("components.hit_zones.zones[{i}].name"),
                    &zone.name,
                    "a zone is listed more than once; list each zone once",
                ));
            }
        }
        Ok(())
    }
}

/// The sides of a zone a [`Plate`] covers, by the body's own frame: `front` is the way the
/// character faces, `right` its right hand, whichever way it stands or lies.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PlateFacing {
    /// The front of the zone: the chest side.
    #[default]
    Front,
    /// The back of the zone.
    Back,
    /// Its left side.
    Left,
    /// Its right side.
    Right,
    /// All around it (a helmet).
    All,
}

impl PlateFacing {
    /// The five facings, as in JSON.
    pub const NAMES: [&'static str; 5] = ["front", "back", "left", "right", "all"];

    /// The four sides of a zone, in their order: what a plate `all` around it lies on, each
    /// by its own band where [`Plate::bands`] names it.
    pub const SIDES: [PlateFacing; 4] = [
        PlateFacing::Front,
        PlateFacing::Back,
        PlateFacing::Left,
        PlateFacing::Right,
    ];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            PlateFacing::Front => "front",
            PlateFacing::Back => "back",
            PlateFacing::Left => "left",
            PlateFacing::Right => "right",
            PlateFacing::All => "all",
        }
    }

    /// Whether a point of the zone's surface lies on this side. `front` is how much the
    /// surface's outward way there points along the body's front and `right` how much along
    /// its right: the two parts of a way of length 1, each from -1 to 1. A point is on the one
    /// side its way points to most: within 45 degrees of that side's axis, the quadrant of
    /// the surface that faces it. So a front plate covers the front of a zone and not its
    /// flanks (a SAPI's width), and side plates cover the flanks and the temples, not the
    /// face. A way within [`PLATE_SIDE_EPSILON`] of the plane between two sides is on both, and
    /// a way that points straight up or down (the crown, the sole of a zone) on none but
    /// `all`: rounding never decides a side.
    pub fn covers(self, front: f64, right: f64) -> bool {
        let mine = match self {
            PlateFacing::Front => front,
            PlateFacing::Back => -front,
            PlateFacing::Left => -right,
            PlateFacing::Right => right,
            PlateFacing::All => return true,
        };
        mine > PLATE_SIDE_EPSILON && mine + PLATE_SIDE_EPSILON >= front.abs().max(right.abs())
    }
}

/// How much of the surface's outward way, along the body's front or its right (a way of length
/// 1), a point must point to be on a side at all, and how far from the most it may be to count
/// as the most (the plane between two sides): rounding noise is smaller, a real offset is
/// larger ([`PlateFacing::covers`]).
pub const PLATE_SIDE_EPSILON: f64 = 1e-9;

/// The sides a [`Plate`] lies on: one or more [`PlateFacing`]s, with `all` alone. In JSON one
/// name (`"front"`) or a list of them (`["left", "right"]`); one side is written as the
/// name, so a plate that faces one way writes the text it always did.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlateSides(Vec<PlateFacing>);

impl Default for PlateSides {
    /// The front alone, as a plate that says none faces.
    fn default() -> Self {
        PlateSides(vec![PlateFacing::Front])
    }
}

impl PlateSides {
    /// The sides, as listed. [`Plates::validate`] refuses a list that is empty, that names
    /// `all` beside another side or that names a side twice.
    pub fn new(sides: impl IntoIterator<Item = PlateFacing>) -> Self {
        PlateSides(sides.into_iter().collect())
    }

    /// The sides, as listed.
    pub fn sides(&self) -> &[PlateFacing] {
        &self.0
    }

    /// Whether a point of the zone's surface lies on one of these sides
    /// ([`PlateFacing::covers`] says which).
    pub fn covers(&self, front: f64, right: f64) -> bool {
        self.0.iter().any(|side| side.covers(front, right))
    }

    pub(crate) fn validate(&self, ctx: Ctx, at: String) -> Result<(), WorldError> {
        self.0.first().copied().ok_or_else(|| {
            ctx.invalid(
                at.clone(),
                "[]",
                "name at least one side of the zone: `front`, `back`, `left`, `right` or `all`, \
                 or a list of them such as `[\"left\", \"right\"]`",
            )
        })?;
        if self.0.contains(&PlateFacing::All) && self.0.len() > 1 {
            return Err(ctx.invalid(
                at,
                self,
                "`all` covers every side of the zone: list it alone, or name the sides one by one",
            ));
        }
        if let Some((i, twice)) = self
            .0
            .iter()
            .enumerate()
            .find(|(i, side)| self.0.iter().take(*i).any(|earlier| earlier == *side))
        {
            return Err(ctx.invalid(
                format!("{at}[{i}]"),
                twice.name(),
                "a side is listed more than once; list each side once",
            ));
        }
        Ok(())
    }
}

impl From<PlateFacing> for PlateSides {
    fn from(side: PlateFacing) -> Self {
        PlateSides(vec![side])
    }
}

impl<const N: usize> From<[PlateFacing; N]> for PlateSides {
    fn from(sides: [PlateFacing; N]) -> Self {
        PlateSides(sides.to_vec())
    }
}

/// The sides as JSON shows them, for a sentence: `front` or `[left, right]`.
impl fmt::Display for PlateSides {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.as_slice() {
            [side] => f.write_str(side.name()),
            many => {
                f.write_str("[")?;
                for (i, side) in many.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    f.write_str(side.name())?;
                }
                f.write_str("]")
            }
        }
    }
}

impl Serialize for PlateSides {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.as_slice() {
            [side] => side.serialize(serializer),
            many => many.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PlateSides {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// Reads one name, or a list of them.
        struct Sides;

        impl<'de> Visitor<'de> for Sides {
            type Value = PlateSides;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(
                    "a side of a zone (`front`, `back`, `left`, `right` or `all`) or a list of \
                     them",
                )
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<PlateSides, E> {
                PlateFacing::deserialize(<&str as IntoDeserializer<'de, E>>::into_deserializer(
                    name,
                ))
                .map(PlateSides::from)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<PlateSides, A::Error> {
                let mut sides = Vec::new();
                while let Some(side) = seq.next_element::<PlateFacing>()? {
                    sides.push(side);
                }
                Ok(PlateSides(sides))
            }
        }

        deserializer.deserialize_any(Sides)
    }
}

/// A plate of armour worn over one zone: a shell of a material of the world's `materials`,
/// `thickness_m` thick, lying on the zone's surface on the sides [`facing`](Self::facing) says
/// and over the part of the zone's length [`from`](Self::from) to [`to`](Self::to) says. Where
/// the plate does not lie, a round meets the zone as if it wore nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plate {
    /// The zone it covers, by name: one of the character's zones (the defaults, or what its
    /// `hit_zones` says). A name the body does not have is an error that lists them.
    pub zone: String,
    /// Which sides of the zone it lies on: one name (`"front"`, the default) or a list of
    /// them (`["left", "right"]`); `"all"` alone (a helmet). Written always, one side as
    /// the name.
    #[serde(default)]
    pub facing: PlateSides,
    /// What it is made of: the name of a material of the world's `materials`, which must
    /// exist (a round goes through it, stops in it or bounces off it by that material's
    /// numbers, as with a wall).
    pub material: String,
    /// How thick it is, metres, above 0 and at most 0.2 (a rifle plate is 6 mm of steel or
    /// 20 mm of ceramic composite; a helmet 1.5 to 2 mm of steel).
    pub thickness_m: f64,
    /// Where the plate starts along the zone: a share of the zone's own band, from its lower
    /// end (0) to its upper end (1); `to` is above it. Default 0 (the plate reaches the
    /// zone's lower end); written only when it is not 0. A combat helmet is two plates on
    /// the head: its front from 0.6 (the brow), its sides and back from 0.45 (the ear
    /// openings and the occiput), which leaves the eyes and the face open.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from: f64,
    /// Where the plate ends along the zone: a share of the zone's own band, above `from` and
    /// at most 1. Default 1 (the plate reaches the zone's upper end); written only when it is
    /// not 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub to: f64,
    /// How wide the plate is across the zone's axis, metres, centred on each side it lies on
    /// (since 2026-12-09): a point of the zone's surface is under it when it lies on that
    /// side's half of the zone and no further than half of it from the plane through the
    /// zone's axis and that side's axis, measured square to both (a front plate's width is
    /// along the body's right, a side plate's along its front). Above 0 and at most 2. Left
    /// out, the plate covers the quadrant of each of its sides, as it always did. A medium
    /// SAPI is 0.241 wide; a plate wider than its quadrant wraps round into the flank. Not
    /// with `all` (it has no side to be centred on): give the sides one by one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_m: Option<f64>,
    /// A band per side (since 2026-12-09): for a side named here the plate covers from this
    /// band's `from` to its `to` instead of the plate's own, each left out being the plate's
    /// (a high-cut helmet: `all` from 0.6, `{"left": {"from": 0.8}, "right": {"from": 0.8}}`
    /// over the ears). Each key is a side the plate lies on (`front`, `back`, `left` or
    /// `right`; with `all`, any of the four). Default none: every side has the plate's band,
    /// and nothing is written.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bands: BTreeMap<PlateFacing, PlateBand>,
}

/// The band a [`Plate`] covers on one side of its zone ([`Plate::bands`]): shares of the
/// zone's own band, as the plate's own `from` and `to`; each left out is the plate's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateBand {
    /// Where the plate starts on this side, 0 to 1. Left out: the plate's `from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    /// Where it ends on this side, above `from` and at most 1. Left out: the plate's `to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
}

impl Plate {
    /// The band the plate covers on `side`: its [`bands`](Self::bands) entry for that side,
    /// each value it leaves out the plate's own `from` or `to`.
    pub fn band(&self, side: PlateFacing) -> (f64, f64) {
        match self.bands.get(&side) {
            Some(band) => (band.from.unwrap_or(self.from), band.to.unwrap_or(self.to)),
            None => (self.from, self.to),
        }
    }

    /// Whether the plate is worn from the lower end of its zone up everywhere it lies, as a
    /// boot is from the ankle: it starts there on every side it lies on, by that side's band
    /// ([`Self::band`]: a side cut away at the bottom starts where its own band starts), and
    /// a plate `all` around on the sole too, which faces no side and is covered by the plate's
    /// own band, as a round from below meets it. A plate without `bands` is worn so when its
    /// own `from` is 0, as it always did; one on no side is worn nowhere.
    pub fn worn_from_the_lower_end(&self) -> bool {
        let all = self.facing.sides() == [PlateFacing::All];
        let sides: &[PlateFacing] = if all {
            &PlateFacing::SIDES
        } else {
            self.facing.sides()
        };
        !sides.is_empty()
            && sides.iter().all(|side| self.band(*side).0 <= 0.0)
            && (!all || self.from <= 0.0)
    }
}

impl Default for Plate {
    /// Every field at its default: the plate covers the whole zone, on its front. (The zone
    /// and the material are empty, so a plate that says none is refused, naming the field.)
    fn default() -> Self {
        Plate {
            zone: String::new(),
            facing: PlateSides::default(),
            material: String::new(),
            thickness_m: 0.0,
            from: 0.0,
            to: one(),
            width_m: None,
            bands: BTreeMap::new(),
        }
    }
}

/// The `plates` component of a character: the armour it wears, at most 16 plates. A round
/// meets a plate before the zone under it. A character with it has hit zones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Plates {
    /// The plates, in the order listed. Where two cover the same spot of a zone the one
    /// listed later is met first, and a round that goes through it meets the other's
    /// remainder. Default none.
    pub plates: Vec<Plate>,
}

impl Plates {
    /// Checks the plates' own fields: how many, each zone name's and material name's shape,
    /// each thickness, each band (`from`, `to`) and each list of sides. That every zone is one
    /// of the character's is [`Self::check_zones`], and that the material is one of the
    /// world's is the world's check.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.plates.len() > MAX_PLATES {
            return Err(ctx.invalid(
                "components.plates",
                format!("{} plates", self.plates.len()),
                format!("a character wears at most {MAX_PLATES} plates"),
            ));
        }
        for (i, plate) in self.plates.iter().enumerate() {
            let at = format!("components.plates[{i}]");
            if !is_plain_name(&plate.zone, MAX_ZONE_NAME_CHARS) {
                return Err(ctx.invalid(
                    format!("{at}.zone"),
                    &plate.zone,
                    format!(
                        "it must name a zone: 1 to {MAX_ZONE_NAME_CHARS} ASCII letters, digits, \
                         `-` and `_`, such as \"thorax\""
                    ),
                ));
            }
            if !crate::material::is_material_name(&plate.material) {
                return Err(ctx.invalid(
                    format!("{at}.material"),
                    &plate.material,
                    format!(
                        "it must name a material: 1 to {} ASCII letters, digits, `-` and `_`, \
                         such as \"sheet_steel\"; the name is an entry of the world's \
                         `materials`",
                        crate::limits::MAX_MATERIAL_NAME_CHARS
                    ),
                ));
            }
            if !(plate.thickness_m.is_finite() && plate.thickness_m > 0.0)
                || plate.thickness_m > PLATE_THICKNESS_MAX_M
            {
                return Err(ctx.invalid(
                    format!("{at}.thickness_m"),
                    plate.thickness_m,
                    format!(
                        "it must be a finite number above 0 and at most {PLATE_THICKNESS_MAX_M} \
                         metres"
                    ),
                ));
            }
            ctx.range(format!("{at}.from"), plate.from, 0.0, 1.0, "")?;
            ctx.range(format!("{at}.to"), plate.to, 0.0, 1.0, "")?;
            if plate.to <= plate.from {
                return Err(ctx.invalid(
                    format!("{at}.to"),
                    plate.to,
                    format!(
                        "it must be above `{at}.from` {} (a plate covers a band of its zone, from \
                         its lower end at 0 to its upper end at 1)",
                        plate.from
                    ),
                ));
            }
            plate.facing.validate(ctx, format!("{at}.facing"))?;
            let all = plate.facing.sides() == [PlateFacing::All];
            if let Some(width) = plate.width_m {
                if !(width.is_finite() && width > 0.0) || width > PLATE_WIDTH_MAX_M {
                    return Err(ctx.invalid(
                        format!("{at}.width_m"),
                        width,
                        format!(
                            "it must be a finite number above 0 and at most {PLATE_WIDTH_MAX_M} \
                             metres (a medium rifle plate is 0.241 wide)"
                        ),
                    ));
                }
                if all {
                    return Err(ctx.invalid(
                        format!("{at}.width_m"),
                        width,
                        "a plate `all` around its zone has no side to be centred on: leave \
                         `width_m` out, or name the sides one by one such as `[\"front\", \
                         \"back\"]`",
                    ));
                }
            }
            for side in plate.bands.keys() {
                let key = format!("{at}.bands.{}", side.name());
                if *side == PlateFacing::All {
                    return Err(ctx.invalid(
                        key,
                        "all",
                        "a band is given per side: `front`, `back`, `left` or `right`; the \
                         plate's own `from` and `to` are its band everywhere else",
                    ));
                }
                if !all && !plate.facing.sides().contains(side) {
                    return Err(ctx.invalid(
                        key,
                        side.name(),
                        format!(
                            "the plate does not lie on that side: its `facing` is {}; give a \
                             band only for a side it lies on",
                            plate.facing
                        ),
                    ));
                }
                let (from, to) = plate.band(*side);
                ctx.range(format!("{key}.from"), from, 0.0, 1.0, "")?;
                ctx.range(format!("{key}.to"), to, 0.0, 1.0, "")?;
                if to <= from {
                    return Err(ctx.invalid(
                        format!("{key}.to"),
                        to,
                        format!(
                            "it must be above this side's `from` {from} (a band of the zone, \
                             from its lower end at 0 to its upper end at 1; a value left out \
                             is the plate's own)"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Checks that every plate names one of `zones` (the character's body: its `hit_zones`
    /// component or the defaults).
    pub(crate) fn check_zones(&self, ctx: Ctx, zones: &[HitZone]) -> Result<(), WorldError> {
        for (i, plate) in self.plates.iter().enumerate() {
            if zones.iter().any(|z| z.name == plate.zone) {
                continue;
            }
            let mut known: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
            known.sort_unstable();
            return Err(ctx.invalid(
                format!("components.plates[{i}].zone"),
                &plate.zone,
                format!(
                    "it must name a zone of this character's body (its `hit_zones` component or \
                     the defaults); the zones are: {}",
                    known.join(", ")
                ),
            ));
        }
        Ok(())
    }
}

/// The density a body is homogeneous at when its component gives no `mass_kg`: kilograms per
/// cubic metre of its shape. [`DEFAULT_DENSITY_KG_M3`] is dry wood: a box of 1 m is 500 kg and
/// a cube of half a metre 62.5 kg.
pub const DEFAULT_DENSITY_KG_M3: f64 = 500.0;

/// The Coulomb friction of a body whose component gives none: the physics library's own
/// default.
pub const DEFAULT_FRICTION: f64 = 0.5;

/// The restitution of a body whose component gives none: it does not bounce.
pub const DEFAULT_RESTITUTION: f64 = 0.0;

/// The impulse, newton-seconds, a contact of a tick must carry to raise the `hit` event of a
/// body whose component gives no `events_above_impulse_ns`: heavier than the touch of a body
/// resting on the ground, lighter than a box of 10 kg falling from a metre (44).
pub const DEFAULT_EVENT_IMPULSE_NS: f64 = 50.0;

/// Largest `events_above_impulse_ns` of a body.
pub const EVENT_IMPULSE_MAX_NS: f64 = 1.0e9;

/// How a character carries a rigid body in its hands (`body.pick_up`): the `carry` of a
/// [`Body`], and how a picture puts its hands on it (`docs/design/characters.md`, *Carrying
/// a body*).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CarryStyle {
    /// In one hand, the left, so the right keeps what it holds: a lantern, a canister.
    OneHand,
    /// In both hands before the chest: a crate, a beam, a wounded comrade's kit.
    TwoHands,
}

impl CarryStyle {
    /// Its name, as the document and the commands write it.
    pub fn name(self) -> &'static str {
        match self {
            CarryStyle::OneHand => "one_hand",
            CarryStyle::TwoHands => "two_hands",
        }
    }

    /// The way to carry of its name; `None` for another word.
    pub fn of_name(name: &str) -> Option<Self> {
        [CarryStyle::OneHand, CarryStyle::TwoHands]
            .into_iter()
            .find(|style| style.name() == name)
    }

    /// How a character carries a body that says nothing: in one hand while it is light and
    /// small (at most [`crate::limits::CARRY_ONE_HAND_MAX_KG`] and reaching at most
    /// [`crate::limits::CARRY_ONE_HAND_MAX_M`] from its centre), else in both hands.
    pub fn by_default(mass_kg: f64, extent_m: f64) -> CarryStyle {
        // A number that is not finite is in no range.
        if (0.0..=crate::limits::CARRY_ONE_HAND_MAX_KG).contains(&mass_kg)
            && (0.0..=crate::limits::CARRY_ONE_HAND_MAX_M).contains(&extent_m)
        {
            CarryStyle::OneHand
        } else {
            CarryStyle::TwoHands
        }
    }
}

/// A rigid body: while a simulation runs, the entity's `shape` (a box, a cylinder or a
/// sphere) or, without one, its `model`'s bounding box is a dynamic body of the physics. It
/// falls, tumbles, lands and sleeps, and every tick its position and its three angles are
/// written back into the entity. A character cannot be a body (it stands upright and moves by
/// its input), nor can a child (it is moved by its parent). A body may have children: while a
/// simulation runs they ride with it, and none of them may hold a collider or be a character
/// ([`crate::World::attach`]).
///
/// The body is homogeneous: with `mass_kg` it has that mass at the one density its shape
/// needs; without it, it has the mass of its shape's volume at [`DEFAULT_DENSITY_KG_M3`].
/// Its centre of mass is where that puts it, moved by `centre_of_mass_offset_m` when given.
/// What it collides with says a `collision` component ([`crate::Collision`]); with `events`
/// its contacts raise `hit` events.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Body {
    /// The body's mass, kilograms, [`BODY_MASS_MIN_KG`] to [`BODY_MASS_MAX_KG`]. Left out: what
    /// an item weighs (`item.mass_kg` times its count), else its shape's volume at
    /// [`DEFAULT_DENSITY_KG_M3`]. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
    /// Coulomb friction, 0 (no grip) to [`BODY_FRICTION_MAX`]. Left out: [`DEFAULT_FRICTION`].
    /// Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
    /// Restitution, 0 (no bounce) to 1 (bounces back to where it fell from). Left out:
    /// [`DEFAULT_RESTITUTION`]. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restitution: Option<f64>,
    /// Whether a contact of its collider raises events (`hit`, with this body as `source` or
    /// `target`): for a breakable crate, a pane, a sensor. An event comes on the tick the
    /// contact begins, once a tick and a pair; a contact at rest (a body on the floor) and,
    /// between two bodies, the character a capsule pushes are silent. Left out (false): its
    /// contacts are silent. Written only when true.
    #[serde(skip_serializing_if = "is_false")]
    pub events: bool,
    /// The impulse, newton-seconds, a contact of a tick must carry for its event: under it
    /// the contact is silent, however long it lasts. 0 to [`EVENT_IMPULSE_MAX_NS`]. Left out:
    /// [`DEFAULT_EVENT_IMPULSE_NS`]. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events_above_impulse_ns: Option<f64>,
    /// How far the body's centre of mass lies from where its colliders put it, metres along
    /// the body's own axes (x right, y up, z back, as the entity's): **an offset**, added to
    /// the centre the physics derives from the body's shape and from what is mounted on it,
    /// so it keeps its meaning when an attachment is added or taken off. The mass and the
    /// inertia about the centre stay what they were: the same body, weighing somewhere else.
    /// A vehicle's body with its centre lowered pitches less under braking and rolls less in
    /// a bend. Each number is finite and at most [`BODY_CENTRE_OFFSET_MAX_M`] either way; the
    /// simulation refuses a body whose centre would lie more than
    /// [`crate::limits::BODY_CENTRE_BEYOND_BOUNDS_MAX_M`] outside the box around its
    /// colliders. Left out (`[0, 0, 0]`): the centre the physics derives. Written only when
    /// it is not zero.
    #[serde(skip_serializing_if = "is_no_offset")]
    pub centre_of_mass_offset_m: [f64; 3],
    /// How a character carries it in its hands: `one_hand` or `two_hands`. Left out: one hand
    /// for a light, small body (at most [`crate::limits::CARRY_ONE_HAND_MAX_KG`] and reaching
    /// at most [`crate::limits::CARRY_ONE_HAND_MAX_M`] from its centre), else both hands. A
    /// word that is not a way to carry is refused (`entity.add`, `body.add`). Written only
    /// when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<CarryStyle>,
}

impl Body {
    /// The component with every field at its default: the mass of the shape's volume, the
    /// library's friction, no bounce.
    pub fn new() -> Body {
        Body::default()
    }

    /// The way a character carries this body in its hands: the one it says, else the one for
    /// what it is ([`CarryStyle::by_default`]) with the mass and the reach the simulation
    /// gives it.
    pub fn carry_style(&self, mass_kg: f64, extent_m: f64) -> CarryStyle {
        self.carry
            .unwrap_or_else(|| CarryStyle::by_default(mass_kg, extent_m))
    }

    /// The component of a body of `mass_kg`, otherwise as it comes.
    pub fn of_mass(mass_kg: f64) -> Body {
        Body {
            mass_kg: Some(mass_kg),
            ..Body::default()
        }
    }

    /// The mass the body has, kilograms: the one given, or `volume_m3` at
    /// [`DEFAULT_DENSITY_KG_M3`].
    pub fn mass_kg(&self, volume_m3: f64) -> f64 {
        self.mass_kg.unwrap_or(volume_m3 * DEFAULT_DENSITY_KG_M3)
    }

    /// The friction the body has: the one given, or [`DEFAULT_FRICTION`].
    pub fn friction_or_default(&self) -> f64 {
        self.friction.unwrap_or(DEFAULT_FRICTION)
    }

    /// The restitution the body has: the one given, or [`DEFAULT_RESTITUTION`].
    pub fn restitution_or_default(&self) -> f64 {
        self.restitution.unwrap_or(DEFAULT_RESTITUTION)
    }

    /// The impulse a contact must carry for this body's events: the one given, or
    /// [`DEFAULT_EVENT_IMPULSE_NS`].
    pub fn events_above_impulse_ns_or_default(&self) -> f64 {
        self.events_above_impulse_ns
            .unwrap_or(DEFAULT_EVENT_IMPULSE_NS)
    }

    /// The mass given, the friction and the restitution: each within its range.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(mass) = self.mass_kg {
            ctx.range(
                "body.mass_kg",
                mass,
                BODY_MASS_MIN_KG,
                BODY_MASS_MAX_KG,
                " kilograms",
            )?;
        }
        if let Some(friction) = self.friction {
            ctx.range("body.friction", friction, 0.0, BODY_FRICTION_MAX, "")?;
        }
        if let Some(restitution) = self.restitution {
            ctx.range("body.restitution", restitution, 0.0, 1.0, "")?;
        }
        if let Some(impulse) = self.events_above_impulse_ns {
            ctx.range(
                "body.events_above_impulse_ns",
                impulse,
                0.0,
                EVENT_IMPULSE_MAX_NS,
                " newton-seconds",
            )?;
        }
        for (axis, offset) in self.centre_of_mass_offset_m.into_iter().enumerate() {
            ctx.range(
                || format!("body.centre_of_mass_offset_m[{axis}]"),
                offset,
                -BODY_CENTRE_OFFSET_MAX_M,
                BODY_CENTRE_OFFSET_MAX_M,
                " metres",
            )?;
        }
        Ok(())
    }
}
