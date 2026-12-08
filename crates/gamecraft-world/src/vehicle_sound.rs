//! The `sound` block of the `vehicle` component: how a vehicle's engine, its tyres and its
//! cabin sound (`docs/design/sound.md`, *Engines*). Data of the document; what plays is the
//! listener's ears' and is never hashed. The engine's speed and load come from the
//! `drivetrain` block ([`crate::drivetrain`]): a vehicle whose engine sounds by them needs
//! one.
//!
//! ```json
//! "sound": {
//!   "engine": {
//!     "loops": [
//!       {"rpm": 700,  "off_load": "assets/sounds/veh/idle_off.wav", "on_load": "assets/sounds/veh/idle_on.wav"},
//!       {"rpm": 1500, "off_load": "assets/sounds/veh/1500_off.wav", "on_load": "assets/sounds/veh/1500_on.wav"},
//!       {"rpm": 2500, "off_load": "assets/sounds/veh/2500_off.wav", "on_load": "assets/sounds/veh/2500_on.wav"},
//!       {"rpm": 3500, "off_load": "assets/sounds/veh/3500_off.wav", "on_load": "assets/sounds/veh/3500_on.wav"}
//!     ],
//!     "starter": "assets/sounds/veh/starter.wav", "shutdown": "assets/sounds/veh/shutdown.wav",
//!     "shift": "assets/sounds/veh/shift.wav", "position": [0, 1.1, -1.4]
//!   },
//!   "cabin": {"lowpass_hz": 1200, "volume_db": -3},
//!   "tyres": [
//!     {"surface": "gravel", "file": "assets/sounds/veh/tyres_gravel.wav", "full_mps": 12},
//!     {"surface": "asphalt", "file": "assets/sounds/veh/tyres_asphalt.wav", "full_mps": 20}
//!   ]
//! }
//! ```

use crate::audio::is_environment_name;
use crate::error::Ctx;
use crate::limits::{
    CABIN_LOWPASS_DEFAULT_HZ, CABIN_LOWPASS_MAX_HZ, CABIN_LOWPASS_MIN_HZ, ENGINE_FADE_DEFAULT_S,
    ENGINE_FADE_MAX_S, ENGINE_LEVEL_DEFAULT_DB, ENGINE_LOOPS_MAX, ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB,
    ENGINE_RPM_MAX, ENGINE_RPM_MIN, ENGINE_START_DEFAULT_S, ENGINE_START_MAX_S, LEVEL_MAX_DB,
    MAX_COORDINATE_M, SHIFT_LEVEL_DEFAULT_DB, STARTER_LEVEL_DEFAULT_DB, TYRE_FULL_DEFAULT_MPS,
    TYRE_FULL_MAX_MPS, TYRE_LEVEL_DEFAULT_DB, TYRE_LOOPS_MAX,
};
use crate::mixer::{VOLUME_MAX_DB, VOLUME_MIN_DB, is_bus_name, is_sample_path};
use crate::{WorldError, limits::ENGINE_POSITION_DEFAULT_M};
use serde::{Deserialize, Serialize};

/// The sound of a vehicle: its engine by its speed and load, the cabin a listener sits in,
/// and its tyres by the ground they roll on and the speed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleSound {
    /// Its engine. Left out: the engine does not sound (a vehicle without a `drivetrain`
    /// block has no engine speed to sound by). Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineSound>,
    /// How the vehicle sounds from a seat inside it: a low-pass and a volume. Left out: as
    /// it sounds outside. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cabin: Option<Cabin>,
    /// Loops of the tyres on a surface, by speed. None by default. Written only when not
    /// empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tyres: Vec<TyreLoop>,
}

/// Who starts a vehicle's engine: [`EngineSound::start`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineStart {
    /// The engine sounds from the moment a driver sits in its seat until that seat is left:
    /// the starter when one gets in, the shutdown when the driver gets out.
    #[default]
    Driver,
    /// The engine sounds from the first tick of a run to its last, whoever sits in it.
    Run,
}

/// An engine loop recorded at one engine speed ([`EngineSound::loops`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineLoop {
    /// The engine speed the loop was recorded at, rpm, [`ENGINE_RPM_MIN`] to
    /// [`ENGINE_RPM_MAX`]; the loops rise with the speed. Required.
    pub rpm: f64,
    /// The loop while the engine works: the throttle open and a torque at the wheels. A path
    /// under `assets/` to a `.wav` or an `.ogg`. At least one of `on_load` and `off_load`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_load: Option<String>,
    /// The loop while the engine is overrun or idles: the throttle closed. A path under
    /// `assets/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_load: Option<String>,
    /// This loop's level at 1 m while the engine works, decibels, 0 to [`LEVEL_MAX_DB`]. Left
    /// out: the engine's `level_db`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// This loop's level at 1 m while the engine is overrun, decibels. Left out: the
    /// engine's `off_load_level_db`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_load_level_db: Option<f64>,
}

impl EngineLoop {
    /// The file of the loop while the engine `works` (on load) or not: `None` when the loop
    /// was recorded for the other only.
    pub fn file(&self, on_load: bool) -> Option<&str> {
        if on_load {
            self.on_load.as_deref()
        } else {
            self.off_load.as_deref()
        }
    }

    fn validate(&self, ctx: Ctx, index: usize, before: Option<f64>) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.sound.engine.loops[{index}].{field}");
        ctx.range(
            || at("rpm"),
            self.rpm,
            ENGINE_RPM_MIN,
            ENGINE_RPM_MAX,
            " rpm",
        )?;
        if let Some(before) = before
            && self.rpm <= before
        {
            return Err(ctx.invalid(
                at("rpm"),
                self.rpm,
                format!(
                    "it must be above the {before} rpm of loops[{}]: the loops rise with the \
                     speed",
                    index.saturating_sub(1)
                ),
            ));
        }
        for field in ["on_load", "off_load"] {
            let file = (field == "on_load")
                .then_some(self.on_load.as_deref())
                .flatten()
                .or_else(|| {
                    (field == "off_load")
                        .then_some(self.off_load.as_deref())
                        .flatten()
                });
            if let Some(file) = file
                && !is_sample_path(file)
            {
                return Err(ctx.invalid(
                    at(field),
                    file,
                    "a path under assets/ to a .wav or an .ogg (Vorbis) file, like \
                     assets/sounds/veh/1500_on.wav",
                ));
            }
        }
        if self.on_load.is_none() && self.off_load.is_none() {
            return Err(ctx.invalid(
                at("file"),
                "nothing",
                "it names no file: give `on_load`, `off_load` or both",
            ));
        }
        for (field, level) in [
            ("level_db", self.level_db),
            ("off_load_level_db", self.off_load_level_db),
        ] {
            if let Some(level) = level {
                ctx.range(|| at(field), level, 0.0, LEVEL_MAX_DB, " decibels")?;
            }
        }
        Ok(())
    }
}

/// The engine of a vehicle: loops recorded at engine speeds, crossfaded by the engine's
/// speed and pitched by it over the speed each was recorded at, on load and off load; and
/// the one-shots around them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineSound {
    /// The loops, 1 to [`ENGINE_LOOPS_MAX`], their speeds rising. Required.
    pub loops: Vec<EngineLoop>,
    /// The level at 1 m while the engine works, decibels, 0 to [`LEVEL_MAX_DB`]; a loop's
    /// own `level_db` stands in for a loop. Left out: [`ENGINE_LEVEL_DEFAULT_DB`]. Written
    /// only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// The level at 1 m while the engine is overrun or idles. Left out:
    /// [`ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_load_level_db: Option<f64>,
    /// How long the engine takes from one loop to the next as its speed moves, and from its
    /// on-load loops to its off-load ones as the throttle closes, seconds, 0 to
    /// [`ENGINE_FADE_MAX_S`]. Left out: [`ENGINE_FADE_DEFAULT_S`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_s: Option<f64>,
    /// The starter, played once when the engine starts: a path under `assets/`. Left out:
    /// none. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter: Option<String>,
    /// The starter's level at 1 m, decibels. Left out: [`STARTER_LEVEL_DEFAULT_DB`]. Written
    /// only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter_level_db: Option<f64>,
    /// How long the starter turns the engine before its loops sound whole, seconds, 0 to
    /// [`ENGINE_START_MAX_S`]: the loops rise under it. Left out:
    /// [`ENGINE_START_DEFAULT_S`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_s: Option<f64>,
    /// The shutdown, played once when the engine stops. Left out: none. Written only when
    /// given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutdown: Option<String>,
    /// The clunk of a gear change, played once as a shift begins. Left out: none. Written
    /// only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<String>,
    /// Its level at 1 m, decibels. Left out: [`SHIFT_LEVEL_DEFAULT_DB`]. Written only when
    /// given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift_level_db: Option<f64>,
    /// Where the engine sounds from, in the entity's own frame (the model's `engine` node,
    /// `vehicle_nodes.rs`): metres from its base. Left out: [`ENGINE_POSITION_DEFAULT_M`].
    /// Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// Who starts and stops it. Left out: a driver in its seat. Written only when not that.
    #[serde(default, skip_serializing_if = "is_default_start")]
    pub start: EngineStart,
    /// The bus it sounds on. Left out: `effects`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl EngineSound {
    /// The level at 1 m of `loop_` while the engine works (`on_load`) or not: the loop's own
    /// when it gives one, else the engine's, else the default.
    pub fn level_db(&self, loop_: &EngineLoop, on_load: bool) -> f64 {
        let own = if on_load {
            loop_.level_db.or(self.level_db)
        } else {
            loop_.off_load_level_db.or(self.off_load_level_db)
        };
        own.unwrap_or(if on_load {
            ENGINE_LEVEL_DEFAULT_DB
        } else {
            ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB
        })
    }

    /// How long the engine's crossfades take, seconds.
    pub fn fade_or_default(&self) -> f64 {
        self.fade_s.unwrap_or(ENGINE_FADE_DEFAULT_S)
    }

    /// How long the starter turns the engine, seconds.
    pub fn start_or_default(&self) -> f64 {
        self.start_s.unwrap_or(ENGINE_START_DEFAULT_S)
    }

    /// The starter's level at 1 m, decibels.
    pub fn starter_level_or_default(&self) -> f64 {
        self.starter_level_db.unwrap_or(STARTER_LEVEL_DEFAULT_DB)
    }

    /// The gear change's level at 1 m, decibels.
    pub fn shift_level_or_default(&self) -> f64 {
        self.shift_level_db.unwrap_or(SHIFT_LEVEL_DEFAULT_DB)
    }

    /// Where the engine sounds from, in the entity's own frame.
    pub fn position_or_default(&self) -> [f64; 3] {
        self.position.unwrap_or(ENGINE_POSITION_DEFAULT_M)
    }

    /// The bus the engine sounds on.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(crate::mixer::BUS_EFFECTS)
    }

    /// The speeds the loops were recorded at, rpm, rising.
    pub fn rpms(&self) -> Vec<f64> {
        self.loops.iter().map(|l| l.rpm).collect()
    }
}

/// How a vehicle sounds from a seat inside it: what a listener seated in it hears the
/// engine and the tyres through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cabin {
    /// The cutoff of the low-pass the vehicle's own sounds pass through from a seat,
    /// hertz, [`CABIN_LOWPASS_MIN_HZ`] to [`CABIN_LOWPASS_MAX_HZ`]. Left out:
    /// [`CABIN_LOWPASS_DEFAULT_HZ`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowpass_hz: Option<f64>,
    /// How much softer or louder they are inside, decibels, [`VOLUME_MIN_DB`] to
    /// [`VOLUME_MAX_DB`]. Left out: 0. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<f64>,
}

impl Cabin {
    /// The cutoff of the cabin's low-pass, hertz.
    pub fn lowpass_hz_or_default(&self) -> f64 {
        self.lowpass_hz.unwrap_or(CABIN_LOWPASS_DEFAULT_HZ)
    }

    /// The cabin's volume, decibels.
    pub fn volume_db_or_default(&self) -> f64 {
        self.volume_db.unwrap_or(0.0)
    }
}

/// A loop of a vehicle's tyres on one surface, by speed ([`VehicleSound::tyres`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TyreLoop {
    /// The loop: a path under `assets/` to a `.wav` or an `.ogg`. Required.
    pub file: String,
    /// The material of the surface under the wheels it is heard on (`WheelState::surface`:
    /// `gravel`, `asphalt`, `grass`, ...), as a pack's sound events tag a layer's. Left out:
    /// every surface no other loop names; at most one loop of a vehicle leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// The speed the loop is whole at, metres per second, above 0 and at most
    /// [`TYRE_FULL_MAX_MPS`]; it rises straight from nothing at a standstill. Left out:
    /// [`TYRE_FULL_DEFAULT_MPS`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_mps: Option<f64>,
    /// Its level at 1 m at its whole speed, decibels, 0 to [`LEVEL_MAX_DB`]. Left out:
    /// [`TYRE_LEVEL_DEFAULT_DB`]. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// The bus it sounds on. Left out: `effects`. Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl TyreLoop {
    /// The speed the loop is whole at, metres per second.
    pub fn full_mps_or_default(&self) -> f64 {
        self.full_mps.unwrap_or(TYRE_FULL_DEFAULT_MPS)
    }

    /// Its level at 1 m, decibels.
    pub fn level_db_or_default(&self) -> f64 {
        self.level_db.unwrap_or(TYRE_LEVEL_DEFAULT_DB)
    }

    /// The bus it sounds on.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(crate::mixer::BUS_EFFECTS)
    }

    fn validate(&self, ctx: Ctx, index: usize, bare_before: bool) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.sound.tyres[{index}].{field}");
        if !is_sample_path(&self.file) {
            return Err(ctx.invalid(
                at("file"),
                &self.file,
                "a path under assets/ to a .wav or an .ogg (Vorbis) file, like \
                 assets/sounds/veh/tyres_gravel.wav",
            ));
        }
        match &self.surface {
            Some(surface) if !is_environment_name(surface) => {
                return Err(ctx.invalid(
                    at("surface"),
                    surface,
                    "the name of a material a wheel can stand on, such as \"gravel\": 1 to 64 \
                     ASCII letters, digits, `-`, `_` and `.`",
                ));
            }
            Some(_) => {}
            None if bare_before => {
                return Err(ctx.invalid(
                    at("surface"),
                    "left out",
                    "another loop of these tyres already names no surface; name the material \
                     this one is heard on, such as \"asphalt\"",
                ));
            }
            None => {}
        }
        if let Some(full) = self.full_mps {
            ctx.range(
                || at("full_mps"),
                full,
                0.0,
                TYRE_FULL_MAX_MPS,
                " metres per second",
            )?;
            if full <= 0.0 {
                return Err(ctx.invalid(
                    at("full_mps"),
                    full,
                    "it must be above 0: the speed the loop is whole at, such as 15",
                ));
            }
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

fn is_default_start(start: &EngineStart) -> bool {
    *start == EngineStart::Driver
}

impl VehicleSound {
    /// The block's own check, outside a world: the `sound` parameter of the vehicle
    /// commands gives the same sentences a document's check does, naming the fields from
    /// `vehicle.sound`.
    pub fn check(&self) -> Result<(), WorldError> {
        self.validate(Ctx::WORLD)
    }

    /// Its own fields: each within its range, the files under `assets/`.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(engine) = &self.engine {
            engine.validate(ctx)?;
        }
        if let Some(cabin) = &self.cabin {
            cabin.validate(ctx)?;
        }
        if self.tyres.len() > TYRE_LOOPS_MAX {
            return Err(ctx.invalid(
                "vehicle.sound.tyres",
                format!("{} loops", self.tyres.len()),
                format!(
                    "it must hold at most {TYRE_LOOPS_MAX} tyre loops; give fewer or split the \
                     vehicle"
                ),
            ));
        }
        let mut bare = false;
        let mut surfaces: Vec<&str> = Vec::new();
        for (index, tyre) in self.tyres.iter().enumerate() {
            tyre.validate(ctx, index, bare)?;
            match tyre.surface.as_deref() {
                Some(surface) => {
                    if surfaces.contains(&surface) {
                        return Err(ctx.invalid(
                            format!("vehicle.sound.tyres[{index}].surface"),
                            surface,
                            format!(
                                "another loop of these tyres is already heard on \"{surface}\"; \
                                 give each surface one loop"
                            ),
                        ));
                    }
                    surfaces.push(surface);
                }
                None => bare = true,
            }
        }
        Ok(())
    }
}

impl EngineSound {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.sound.engine.{field}");
        if self.loops.is_empty() || self.loops.len() > ENGINE_LOOPS_MAX {
            return Err(ctx.invalid(
                at("loops"),
                format!("{} loops", self.loops.len()),
                format!(
                    "it must hold 1 to {ENGINE_LOOPS_MAX} loops, each recorded at one engine \
                     speed, such as [{{\"rpm\": 700, \"off_load\": \
                     \"assets/sounds/veh/idle.wav\"}}]"
                ),
            ));
        }
        let mut before: Option<f64> = None;
        for (index, loop_) in self.loops.iter().enumerate() {
            loop_.validate(ctx, index, before)?;
            before = Some(loop_.rpm);
        }
        for (field, level) in [
            ("level_db", self.level_db),
            ("off_load_level_db", self.off_load_level_db),
            ("starter_level_db", self.starter_level_db),
            ("shift_level_db", self.shift_level_db),
        ] {
            if let Some(level) = level {
                ctx.range(|| at(field), level, 0.0, LEVEL_MAX_DB, " decibels")?;
            }
        }
        if let Some(fade) = self.fade_s {
            ctx.range(|| at("fade_s"), fade, 0.0, ENGINE_FADE_MAX_S, " seconds")?;
        }
        if let Some(start) = self.start_s {
            ctx.range(|| at("start_s"), start, 0.0, ENGINE_START_MAX_S, " seconds")?;
        }
        for field in ["starter", "shutdown", "shift"] {
            let file = match field {
                "starter" => self.starter.as_deref(),
                "shutdown" => self.shutdown.as_deref(),
                _ => self.shift.as_deref(),
            };
            if let Some(file) = file
                && !is_sample_path(file)
            {
                return Err(ctx.invalid(
                    at(field),
                    file,
                    "a path under assets/ to a .wav or an .ogg (Vorbis) file, like \
                     assets/sounds/veh/starter.wav",
                ));
            }
        }
        if let Some(position) = self.position {
            for (axis, &v) in position.iter().enumerate() {
                ctx.range(
                    || at(&format!("position[{axis}]")),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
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

impl Cabin {
    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.lowpass_hz.is_none() && self.volume_db.is_none() {
            return Err(ctx.invalid(
                "vehicle.sound.cabin",
                "{}",
                "it names neither a `lowpass_hz` nor a `volume_db`; give one or both, such as \
                 {\"lowpass_hz\": 1500}",
            ));
        }
        if let Some(hz) = self.lowpass_hz {
            ctx.range(
                || "vehicle.sound.cabin.lowpass_hz".to_owned(),
                hz,
                CABIN_LOWPASS_MIN_HZ,
                CABIN_LOWPASS_MAX_HZ,
                " hertz",
            )?;
        }
        if let Some(db) = self.volume_db {
            ctx.range(
                || "vehicle.sound.cabin.volume_db".to_owned(),
                db,
                VOLUME_MIN_DB,
                VOLUME_MAX_DB,
                " decibels",
            )?;
        }
        Ok(())
    }
}
