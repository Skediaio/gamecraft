//! The sound of tools and actuators (`docs/design/sound.md`, *Tools and actuators*): the
//! `sound` block of the `tool` component ([`ToolSound`]) and the `actuator_sound` component
//! beside a joint's actuator ([`ActuatorSound`]). Data of the document; which sample sounds,
//! at what share and pitch, is derived by the session from the simulation's readings and is
//! never hashed.
//!
//! ```json
//! {"type": "tool", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "sound": {
//!   "cut": [
//!     {"file": "assets/sounds/excavator/cut_sand.wav", "soil": "sand"},
//!     {"file": "assets/sounds/excavator/cut.wav"}
//!   ],
//!   "dump": {"file": "assets/sounds/excavator/dump.wav"},
//!   "spill": {"file": "assets/sounds/excavator/spill.wav"},
//!   "scrape": {"file": "assets/sounds/excavator/scrape.wav"}
//! }}
//! {"type": "actuator_sound", "loop": {"file": "assets/sounds/excavator/hydraulics.wav"},
//!  "strain": {"file": "assets/sounds/excavator/strain.wav", "from": 0.5},
//!  "end_stop": {"file": "assets/sounds/excavator/clunk.wav"}}
//! ```

use crate::audio::is_environment_name;
use crate::error::{Ctx, WorldError};
use crate::limits::{
    ACTUATOR_FADE_DEFAULT_S, ACTUATOR_FADE_MAX_S, ACTUATOR_LOOP_LEVEL_DEFAULT_DB,
    ACTUATOR_STRAIN_LEVEL_DEFAULT_DB, CUT_FULL_DEFAULT_M3S, CUT_FULL_MAX_M3S, CUT_LOOPS_MAX,
    END_STOP_LEVEL_DEFAULT_DB, LEVEL_MAX_DB, STRAIN_FROM_DEFAULT, TOOL_CUT_LEVEL_DEFAULT_DB,
    TOOL_DUMP_LEVEL_DEFAULT_DB, TOOL_SCRAPE_LEVEL_DEFAULT_DB, TOOL_SPILL_LEVEL_DEFAULT_DB,
};
use crate::mixer::{is_bus_name, is_sample_path};
use serde::{Deserialize, Serialize};

/// A sample a tool or an actuator plays: a file under `assets/`, its level at 1 m and its
/// bus. A level left out is the default of the sound it is (a tool's dump's, a strain
/// layer's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundSample {
    /// A path under `assets/` to a `.wav` or an `.ogg` (Vorbis). Required.
    pub file: String,
    /// Its level at 1 m, decibels, 0 to [`LEVEL_MAX_DB`]. Left out: the default of the sound
    /// it is. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// The bus it sounds on. Left out: `effects`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl SoundSample {
    /// The bus the sample sounds on.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(crate::mixer::BUS_EFFECTS)
    }

    /// Its level at 1 m: its own, else `default_db`.
    pub fn level_or(&self, default_db: f64) -> f64 {
        self.level_db.unwrap_or(default_db)
    }

    fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        check_sample(ctx, at, &self.file, self.level_db, self.bus.as_deref())
    }
}

/// A file under `assets/`, a level in decibels at 1 m and a bus's name: the file is a sample
/// (`is_sample_path`), the level 0 to [`LEVEL_MAX_DB`], the bus a name. Errors name `at`'s
/// field all the way down (`at.file`, `at.level_db`, `at.bus`).
fn check_sample(
    ctx: Ctx,
    at: &str,
    file: &str,
    level_db: Option<f64>,
    bus: Option<&str>,
) -> Result<(), WorldError> {
    if !is_sample_path(file) {
        return Err(ctx.invalid(
            format!("{at}.file"),
            file,
            "a path under assets/ to a .wav or an .ogg (Vorbis) file, like \
             assets/sounds/excavator/dump.wav",
        ));
    }
    if let Some(level) = level_db {
        ctx.range(
            || format!("{at}.level_db"),
            level,
            0.0,
            LEVEL_MAX_DB,
            " decibels",
        )?;
    }
    if let Some(bus) = bus
        && !is_bus_name(bus)
    {
        return Err(ctx.invalid(
            format!("{at}.bus"),
            bus,
            format!(
                "a bus's name: 1 to {} ASCII letters, digits, `-`, `_` and `.`",
                crate::mixer::MAX_NAME_CHARS
            ),
        ));
    }
    Ok(())
}

/// A loop of the cutting edge of a tool on one soil ([`ToolSound::cut`]): by the volume cut
/// per second, and pitched by the soil's resistance to cutting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CutLoop {
    /// The loop: a path under `assets/` to a `.wav` or an `.ogg`. Required.
    pub file: String,
    /// The soil the edge meets when it is heard (`ToolRead`'s ground under the edge: `sand`,
    /// `clay`, a soil the world defines), as a tyre loop names a surface. Left out: every
    /// soil no other loop names; at most one loop leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soil: Option<String>,
    /// The volume a second the loop is whole at, cubic metres, above 0 and at most
    /// [`CUT_FULL_MAX_M3S`]; it rises straight from nothing at a sliver. Left out:
    /// [`CUT_FULL_DEFAULT_M3S`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_m3s: Option<f64>,
    /// Its level at 1 m at its whole rate, decibels, 0 to [`LEVEL_MAX_DB`]. Left out:
    /// [`TOOL_CUT_LEVEL_DEFAULT_DB`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// The bus it sounds on. Left out: `effects`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl CutLoop {
    /// The volume a second the loop is whole at.
    pub fn full_m3s_or_default(&self) -> f64 {
        self.full_m3s.unwrap_or(CUT_FULL_DEFAULT_M3S)
    }

    /// Its level at 1 m, decibels.
    pub fn level_db_or_default(&self) -> f64 {
        self.level_db.unwrap_or(TOOL_CUT_LEVEL_DEFAULT_DB)
    }

    /// The bus it sounds on.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(crate::mixer::BUS_EFFECTS)
    }

    fn validate(&self, ctx: Ctx, index: usize, bare_before: bool) -> Result<(), WorldError> {
        let at = |field: &str| format!("tool.sound.cut[{index}].{field}");
        if !is_sample_path(&self.file) {
            return Err(ctx.invalid(
                at("file"),
                &self.file,
                "a path under assets/ to a .wav or an .ogg (Vorbis) file, like \
                 assets/sounds/excavator/cut_sand.wav",
            ));
        }
        match self.soil.as_deref() {
            Some(soil) if !is_environment_name(soil) => {
                return Err(ctx.invalid(
                    at("soil"),
                    soil,
                    "the name of a soil, such as \"sand\": 1 to 64 ASCII letters, digits, `-`, \
                     `_` and `.`",
                ));
            }
            Some(_) => {}
            None if bare_before => {
                return Err(ctx.invalid(
                    at("soil"),
                    "left out",
                    "another cut loop already names no soil; name the soil this one is heard \
                     on, such as \"clay\"",
                ));
            }
            None => {}
        }
        if let Some(full) = self.full_m3s
            && !(full.is_finite() && full > 0.0 && full <= CUT_FULL_MAX_M3S)
        {
            return Err(ctx.invalid(
                at("full_m3s"),
                full,
                format!(
                    "it must be a finite number above 0 and at most {CUT_FULL_MAX_M3S} cubic \
                     metres a second: the volume a second the loop is whole at, such as 0.5"
                ),
            ));
        }
        if let Some(level) = self.level_db {
            ctx.range(|| at("level_db"), level, 0.0, LEVEL_MAX_DB, " decibels")?;
        }
        if let Some(bus) = &self.bus
            && !is_bus_name(bus)
        {
            return Err(ctx.invalid(
                at("bus"),
                bus,
                format!(
                    "a bus's name: 1 to {} ASCII letters, digits, `-`, `_` and `.`",
                    crate::mixer::MAX_NAME_CHARS
                ),
            ));
        }
        Ok(())
    }
}

/// The sound of a tool ([`crate::Tool::sound`]): a loop while its edge cuts, and one-shots
/// as a load leaves it, as a heap spills over its walls and as an empty tool scrapes ground
/// it does not cut. Each left out as it is not used; `{}` is a tool that does not sound.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToolSound {
    /// Loops of the cutting edge, by the soil it meets. None by default. Written only when
    /// not empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cut: Vec<CutLoop>,
    /// A one-shot as a load leaves through the tail or the lip, once a dump: a bucket tilted
    /// past its dump angle, a body tipped. Its level is by the volume that leaves. Left out:
    /// none. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dump: Option<SoundSample>,
    /// A one-shot as a heap spills over a wall, once a spill. Its level is by the volume of
    /// the heap. Left out: none. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spill: Option<SoundSample>,
    /// A one-shot as an empty bucket or a blade comes to firm ground or rock it does not
    /// cut. Left out: none. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scrape: Option<SoundSample>,
}

impl ToolSound {
    /// The block's own check, outside a world: the `sound` parameter of the tool commands
    /// gives the same sentences a document's check does, naming the fields from
    /// `tool.sound`.
    pub fn check(&self) -> Result<(), WorldError> {
        self.validate(Ctx::WORLD)
    }

    /// Its own fields: the files under `assets/`, each number within its range, a soil named
    /// once among the cut loops.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.cut.len() > CUT_LOOPS_MAX {
            return Err(ctx.invalid(
                "tool.sound.cut",
                format!("{} loops", self.cut.len()),
                format!(
                    "it must hold at most {CUT_LOOPS_MAX} cut loops; give fewer or split the \
                     tool"
                ),
            ));
        }
        let mut bare = false;
        let mut soils: Vec<&str> = Vec::new();
        for (index, loop_) in self.cut.iter().enumerate() {
            loop_.validate(ctx, index, bare)?;
            match loop_.soil.as_deref() {
                Some(soil) => {
                    if soils.contains(&soil) {
                        return Err(ctx.invalid(
                            format!("tool.sound.cut[{index}].soil"),
                            soil,
                            format!(
                                "another cut loop is already heard on \"{soil}\"; give each \
                                 soil one loop"
                            ),
                        ));
                    }
                    soils.push(soil);
                }
                None => bare = true,
            }
        }
        if let Some(dump) = &self.dump {
            dump.validate(ctx, "tool.sound.dump")?;
        }
        if let Some(spill) = &self.spill {
            spill.validate(ctx, "tool.sound.spill")?;
        }
        if let Some(scrape) = &self.scrape {
            scrape.validate(ctx, "tool.sound.scrape")?;
        }
        Ok(())
    }

    /// The dump's level at 1 m for a cubic metre that leaves, decibels.
    pub fn dump_level_db(&self) -> f64 {
        self.dump.as_ref().map_or(TOOL_DUMP_LEVEL_DEFAULT_DB, |s| {
            s.level_or(TOOL_DUMP_LEVEL_DEFAULT_DB)
        })
    }

    /// The spill's level at 1 m for a cubic metre of heap, decibels.
    pub fn spill_level_db(&self) -> f64 {
        self.spill
            .as_ref()
            .map_or(TOOL_SPILL_LEVEL_DEFAULT_DB, |s| {
                s.level_or(TOOL_SPILL_LEVEL_DEFAULT_DB)
            })
    }

    /// The scrape's level at 1 m, decibels.
    pub fn scrape_level_db(&self) -> f64 {
        self.scrape
            .as_ref()
            .map_or(TOOL_SCRAPE_LEVEL_DEFAULT_DB, |s| {
                s.level_or(TOOL_SCRAPE_LEVEL_DEFAULT_DB)
            })
    }
}

/// The sound of an actuator: the `actuator_sound` component of an entity whose `joint` has
/// an `actuator` (`docs/design/physics.md`, *Actuators*). A joint is a small `Copy` record of
/// numbers, so its sound is a component beside it, not a field in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActuatorSound {
    /// The flow loop: the oil through the drive, by how fast it moves over its rated speed.
    /// Left out: none. Written only when given.
    #[serde(rename = "loop", default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<SoundSample>,
    /// The strain layer: what the drive carries of its limit, rising toward the stall. Left
    /// out: none. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strain: Option<StrainLayer>,
    /// A one-shot as the drive comes to a limit of its joint at speed. Left out: none.
    /// Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_stop: Option<SoundSample>,
    /// How long the flow and the strain take to follow what the drive does, seconds, 0 to
    /// [`ACTUATOR_FADE_MAX_S`]. Left out: [`ACTUATOR_FADE_DEFAULT_S`]. Written only when
    /// given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_s: Option<f64>,
}

impl ActuatorSound {
    /// The component's own check, outside a world: the `sound` parameter of the joint
    /// commands gives the same sentences a document's check does, naming the fields from
    /// `actuator_sound`.
    pub fn check(&self) -> Result<(), WorldError> {
        self.validate(Ctx::WORLD)
    }

    /// Its own fields: the files under `assets/`, each number within its range, and at least
    /// one sound.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.flow.is_none() && self.strain.is_none() && self.end_stop.is_none() {
            return Err(ctx.invalid(
                "actuator_sound",
                "{}",
                "it names no sound: give `loop`, `strain` or `end_stop`, such as {\"loop\": \
                 {\"file\": \"assets/sounds/excavator/hydraulics.wav\"}}, or take the component \
                 off",
            ));
        }
        if let Some(flow) = &self.flow {
            flow.validate(ctx, "actuator_sound.loop")?;
        }
        if let Some(strain) = &self.strain {
            strain.validate(ctx)?;
        }
        if let Some(end_stop) = &self.end_stop {
            end_stop.validate(ctx, "actuator_sound.end_stop")?;
        }
        if let Some(fade) = self.fade_s {
            ctx.range(
                || "actuator_sound.fade_s".to_owned(),
                fade,
                0.0,
                ACTUATOR_FADE_MAX_S,
                " seconds",
            )?;
        }
        Ok(())
    }

    /// How long the flow and the strain take to follow the drive, seconds.
    pub fn fade_or_default(&self) -> f64 {
        self.fade_s.unwrap_or(ACTUATOR_FADE_DEFAULT_S)
    }

    /// The flow loop's level at 1 m, decibels.
    pub fn flow_level_db(&self) -> f64 {
        self.flow
            .as_ref()
            .map_or(ACTUATOR_LOOP_LEVEL_DEFAULT_DB, |s| {
                s.level_or(ACTUATOR_LOOP_LEVEL_DEFAULT_DB)
            })
    }

    /// The end stop's level at 1 m, decibels.
    pub fn end_stop_level_db(&self) -> f64 {
        self.end_stop
            .as_ref()
            .map_or(END_STOP_LEVEL_DEFAULT_DB, |s| {
                s.level_or(END_STOP_LEVEL_DEFAULT_DB)
            })
    }
}

/// The strain layer of an actuator's sound ([`ActuatorSound::strain`]): by what the drive
/// carries of its limit, heard from `from` and whole at the stall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrainLayer {
    /// The loop: a path under `assets/` to a `.wav` or an `.ogg`. Required.
    pub file: String,
    /// Its level at 1 m at the stall, decibels, 0 to [`LEVEL_MAX_DB`]. Left out:
    /// [`ACTUATOR_STRAIN_LEVEL_DEFAULT_DB`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// The share of its limit the drive carries when the layer starts, 0 to 1; from there it
    /// rises straight to whole at the stall. Left out: [`STRAIN_FROM_DEFAULT`]. Written only
    /// when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    /// The bus it sounds on. Left out: `effects`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl StrainLayer {
    /// The share of its limit the layer starts at.
    pub fn from_or_default(&self) -> f64 {
        self.from.unwrap_or(STRAIN_FROM_DEFAULT)
    }

    /// Its level at 1 m at the stall, decibels.
    pub fn level_db_or_default(&self) -> f64 {
        self.level_db.unwrap_or(ACTUATOR_STRAIN_LEVEL_DEFAULT_DB)
    }

    /// The bus it sounds on.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(crate::mixer::BUS_EFFECTS)
    }

    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        check_sample(
            ctx,
            "actuator_sound.strain",
            &self.file,
            self.level_db,
            self.bus.as_deref(),
        )?;
        if let Some(from) = self.from {
            ctx.range(
                || "actuator_sound.strain.from".to_owned(),
                from,
                0.0,
                1.0,
                " of the limit",
            )?;
        }
        Ok(())
    }
}
