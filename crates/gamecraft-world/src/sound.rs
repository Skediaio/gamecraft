//! How sound travels in a world (`docs/design/sound.md`): the settings of a world that hears
//! by level. They name no weapon and no surface: a pack sets the levels of its launchers
//! (`Launcher::sound_db`), of what a mount takes off them (`Attachment::silences_db`) and,
//! here, what a step and an impact sound like.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    AIR_DB_PER_KM_MAX, FLYBY_MAX_M, LEVEL_MAX_DB, SOLID_DB_MAX, STRIDE_MAX_M, STRIDE_MIN_M,
};
use serde::{Deserialize, Serialize};

/// How sound travels and what may be heard in a world, and what a step and an impact sound
/// like. A world without it hears a shot within its launcher's `sound_range_m` and nothing
/// else, as it always did; a world with it hears everything by level (`gamecraft-sim`,
/// `sound`): a sound is heard where its level at the ear is above `threshold_db`. Every field has a default (see [`Default`]) and
/// is written only when it is not the default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sound {
    /// The level at the ear, decibels, above which a character notices a sound: what it
    /// hears gives a `heard` event and sends a behaviour searching. 0 to [`LEVEL_MAX_DB`].
    /// Default 40: a quiet night's ambience, below a busy street.
    #[serde(skip_serializing_if = "threshold_is_default")]
    pub threshold_db: f64,
    /// What the air takes from a sound, decibels per kilometre of its way: a stated simple
    /// figure for the middle of a shot's spectrum, until sound has bands. 0 to
    /// [`AIR_DB_PER_KM_MAX`]. Default 10.
    #[serde(skip_serializing_if = "air_is_default")]
    pub air_db_per_km: f64,
    /// What each solid the straight line from a sound to a listener passes through takes
    /// from it, decibels: one value for every solid until solids have materials. 0 to
    /// [`SOLID_DB_MAX`]. Default 6: a wall costs what a doubling of the distance does.
    #[serde(skip_serializing_if = "solid_is_default")]
    pub solid_db: f64,
    /// The sound of a step.
    #[serde(skip_serializing_if = "Footsteps::is_default")]
    pub footstep: Footsteps,
    /// The sound of a projectile's impact, decibels at 1 m, 0 to [`LEVEL_MAX_DB`]. Default
    /// 85.
    #[serde(skip_serializing_if = "impact_is_default")]
    pub impact_db: f64,
    /// How near a round passes a listener for its flyby to be heard, metres: the hiss of a
    /// round that goes by, given out once per round and listener as a `heard` event of kind
    /// `flyby` with its miss distance and its speed. 0 (none) to [`FLYBY_MAX_M`]. Default 10.
    #[serde(skip_serializing_if = "flyby_is_default")]
    pub flyby_m: f64,
}

/// The sound of a step, by how fast the character goes and how upright its body is (the
/// simulation's stance): levels in decibels at 1 m, 0 to [`LEVEL_MAX_DB`]. A step is
/// taken every `stride_m` metres a character walks on the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Footsteps {
    /// Metres of the way on the ground between two steps, [`STRIDE_MIN_M`] to
    /// [`STRIDE_MAX_M`]. Default 0.75.
    #[serde(skip_serializing_if = "stride_is_default")]
    pub stride_m: f64,
    /// A step of a standing character going at its walking speed, or slower. Default 60.
    #[serde(skip_serializing_if = "walk_is_default")]
    pub walk_db: f64,
    /// A step of a standing character running at its running speed; between the two speeds
    /// the level is in proportion. Default 75.
    #[serde(skip_serializing_if = "run_is_default")]
    pub run_db: f64,
    /// A step of a crouched character (it does not run). Default 50.
    #[serde(skip_serializing_if = "crouch_is_default")]
    pub crouch_db: f64,
    /// A pull of a prone body along the ground. Default 45.
    #[serde(skip_serializing_if = "prone_is_default")]
    pub prone_db: f64,
}

/// The threshold of [`Sound::default`].
pub const THRESHOLD_DEFAULT_DB: f64 = 40.0;
/// The air absorption of [`Sound::default`], decibels per kilometre.
pub const AIR_DEFAULT_DB_PER_KM: f64 = 10.0;
/// The loss of one solid in [`Sound::default`], decibels.
pub const SOLID_DEFAULT_DB: f64 = 6.0;
/// The impact of [`Sound::default`], decibels at 1 m.
pub const IMPACT_DEFAULT_DB: f64 = 85.0;
/// The stride of [`Footsteps::default`], metres.
pub const STRIDE_DEFAULT_M: f64 = 0.75;
/// A walking step of [`Footsteps::default`], decibels at 1 m.
pub const WALK_DEFAULT_DB: f64 = 60.0;
/// A running step of [`Footsteps::default`], decibels at 1 m.
pub const RUN_DEFAULT_DB: f64 = 75.0;
/// A crouched step of [`Footsteps::default`], decibels at 1 m.
pub const CROUCH_DEFAULT_DB: f64 = 50.0;
/// A crawl of [`Footsteps::default`], decibels at 1 m.
pub const PRONE_DEFAULT_DB: f64 = 45.0;
/// The flyby distance of [`Sound::default`], metres.
pub const FLYBY_DEFAULT_M: f64 = 10.0;

impl Default for Sound {
    /// The stated defaults (`docs/design/sound.md`): a quiet night's threshold, 10 dB per
    /// kilometre of air, 6 dB per solid, the steps of [`Footsteps::default`] and an impact of
    /// 85 dB at 1 m.
    fn default() -> Sound {
        Sound {
            threshold_db: THRESHOLD_DEFAULT_DB,
            air_db_per_km: AIR_DEFAULT_DB_PER_KM,
            solid_db: SOLID_DEFAULT_DB,
            footstep: Footsteps::default(),
            impact_db: IMPACT_DEFAULT_DB,
            flyby_m: FLYBY_DEFAULT_M,
        }
    }
}

impl Default for Footsteps {
    /// A step every 0.75 m; walking 60 dB, running 75, crouched 50, prone 45, at 1 m.
    fn default() -> Footsteps {
        Footsteps {
            stride_m: STRIDE_DEFAULT_M,
            walk_db: WALK_DEFAULT_DB,
            run_db: RUN_DEFAULT_DB,
            crouch_db: CROUCH_DEFAULT_DB,
            prone_db: PRONE_DEFAULT_DB,
        }
    }
}

fn threshold_is_default(v: &f64) -> bool {
    *v == THRESHOLD_DEFAULT_DB
}
fn air_is_default(v: &f64) -> bool {
    *v == AIR_DEFAULT_DB_PER_KM
}
fn solid_is_default(v: &f64) -> bool {
    *v == SOLID_DEFAULT_DB
}
fn impact_is_default(v: &f64) -> bool {
    *v == IMPACT_DEFAULT_DB
}
fn flyby_is_default(v: &f64) -> bool {
    *v == FLYBY_DEFAULT_M
}
fn stride_is_default(v: &f64) -> bool {
    *v == STRIDE_DEFAULT_M
}
fn walk_is_default(v: &f64) -> bool {
    *v == WALK_DEFAULT_DB
}
fn run_is_default(v: &f64) -> bool {
    *v == RUN_DEFAULT_DB
}
fn crouch_is_default(v: &f64) -> bool {
    *v == CROUCH_DEFAULT_DB
}
fn prone_is_default(v: &f64) -> bool {
    *v == PRONE_DEFAULT_DB
}

impl Sound {
    /// Checks every field: the first one out of range is an error naming it, the value and
    /// the allowed range.
    pub fn validate(&self) -> Result<(), WorldError> {
        self.check(Ctx::WORLD)
    }

    /// [`Sound::validate`], naming the fields of entity `ctx` when it is not the world's.
    pub(crate) fn check(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "sound.threshold_db",
            self.threshold_db,
            0.0,
            LEVEL_MAX_DB,
            " decibels",
        )?;
        ctx.range(
            "sound.air_db_per_km",
            self.air_db_per_km,
            0.0,
            AIR_DB_PER_KM_MAX,
            " decibels per kilometre",
        )?;
        ctx.range(
            "sound.solid_db",
            self.solid_db,
            0.0,
            SOLID_DB_MAX,
            " decibels",
        )?;
        self.footstep.check(ctx)?;
        ctx.range(
            "sound.impact_db",
            self.impact_db,
            0.0,
            LEVEL_MAX_DB,
            " decibels",
        )?;
        ctx.range("sound.flyby_m", self.flyby_m, 0.0, FLYBY_MAX_M, " metres")
    }
}

impl Footsteps {
    /// Whether this is [`Footsteps::default`], which no file writes.
    pub fn is_default(&self) -> bool {
        *self == Footsteps::default()
    }

    pub(crate) fn check(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "sound.stride_m",
            self.stride_m,
            STRIDE_MIN_M,
            STRIDE_MAX_M,
            " metres",
        )?;
        for (field, value) in [
            ("sound.walk_db", self.walk_db),
            ("sound.run_db", self.run_db),
            ("sound.crouch_db", self.crouch_db),
            ("sound.prone_db", self.prone_db),
        ] {
            ctx.range(field, value, 0.0, LEVEL_MAX_DB, " decibels")?;
        }
        Ok(())
    }
}
