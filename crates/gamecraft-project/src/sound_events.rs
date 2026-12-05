//! Sound events of a pack (`docs/design/sound.md`, *Layers*): what Wwise and FMOD call random
//! containers, blend by distance, switch by environment and first-person filtering, as data
//! in a `pack.json`'s `sounds.events`. A launcher names its event ([`gamecraft_world::Launcher::sound_event`]);
//! the window mixes the layers of the event at play time. The first cut's `blast` and `crack`
//! lists stay valid as a one-layer shorthand for a launcher that names no event.

use serde::{Deserialize, Serialize};

use gamecraft_world::audio::is_environment_name;
use gamecraft_world::is_event_name;
use gamecraft_world::mixer::{BUS_EFFECTS, is_bus_name};

/// Beyond this distance from the listener an event's environment is the source's zone when
/// the event says no other: metres.
pub const ENVIRONMENT_FROM_SHOOTER_DEFAULT_M: f64 = 150.0;
/// Most events a pack names.
pub const MAX_SOUND_EVENTS: usize = 128;
/// Most layers in one event.
pub const MAX_EVENT_LAYERS: usize = 32;
/// Most files one layer chooses from.
pub const MAX_LAYER_FILES: usize = 16;
/// Most environments a layer is heard in.
pub const MAX_LAYER_ENVIRONMENTS: usize = 16;
/// Most decibels a balance, a file's gain or a gain variation may say.
pub const MAX_LAYER_DB: f64 = 120.0;
/// Most a file's own gain may undo of a normalisation, decibels.
pub const MAX_FILE_GAIN_DB: f64 = 60.0;
/// Most a layer's level may vary, decibels.
pub const MAX_GAIN_VAR_DB: f64 = 48.0;
/// Most the rate of a layer may vary by: half, an octave down.
pub const MAX_PITCH_VAR: f64 = 0.5;
/// Beyond this distance the air or a low-pass may start, metres.
pub const MAX_BEYOND_M: f64 = 100_000.0;

/// A sound event: one thing that sounds (a shot, a crack, an impact by material, a step) as
/// layers the window plays together, each chosen by distance, environment and listener
/// (`docs/design/sound.md`, *Layers*).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundEvent {
    /// The level of the event at 1 metre from where it sounds (or, by a `miss` law, at 1 metre
    /// of miss distance), decibels of sound pressure: what its layers are balanced against.
    /// 0 to 200. A layer at `balance_db` 0 sounds at this level at 1 m.
    pub loudness_db: f64,
    /// Beyond this distance from the listener the event's environment is the source's zone,
    /// not the listener's (a distant shot's tails come from the canyon it was fired in). Left
    /// out: 150.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_from_shooter_beyond_m: Option<f64>,
    /// The event of the crack of this shot's round, if it is a shot: named here, or found
    /// among the events named `crack.<calibre in mm>`. Left out: the first cut's `sounds.crack`
    /// list plays the crack, one sample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crack_event: Option<String>,
    /// How the level falls with the distance; left out: with the distance for a shot or an
    /// impact (1/r), with the miss distance for a crack (the shock wave's law).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_law: Option<LevelLaw>,
    /// The layers played together, at most [`MAX_EVENT_LAYERS`]; at least one.
    pub layers: Vec<SoundLayer>,
}

/// How an event's level falls with the distance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelLaw {
    /// What the law is measured against. Left out: the distance.
    #[serde(default)]
    pub from: LevelFrom,
    /// The exponent: the level falls by `20 * exponent` decibels per tenfold distance or
    /// miss distance. Left out: 1 (1/r), 0.75 for a crack's `miss` (a shock wave's pressure
    /// falls with the three-quarter power of the distance) and 0.5 for a `flyby`'s (its
    /// hiss, as the simulation hears it). Above 0 and at most 4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exponent: Option<f64>,
}

impl LevelLaw {
    /// The exponent, the default by what the law is measured against.
    pub fn exponent_or_default(&self) -> f64 {
        self.exponent.unwrap_or(match self.from {
            LevelFrom::Distance => 1.0,
            LevelFrom::Miss => 0.75,
        })
    }
}

/// What an event's level law is measured against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelFrom {
    /// The distance from where the sound started to the ear: 20 decibels less per tenfold
    /// distance by default.
    #[default]
    Distance,
    /// The miss distance of a passing round: the default law of a crack.
    Miss,
}

/// One layer of a [`SoundEvent`]: a set of files the window picks from, heard where its
/// distance fade, its environments and its first-person rule let it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundLayer {
    /// The layer's name, a plain name, unique in its event: what tells which layer played.
    pub name: String,
    /// The files chosen from, at most [`MAX_LAYER_FILES`]; at least one. Each a path under
    /// the pack's `assets/`, or that and the gain that undoes its normalisation
    /// (`{file, gain_db}`), else the pack's `sounds.file_gain_db` says it, else 0.
    pub files: Vec<LayerFile>,
    /// The layer's level against the event's `loudness_db`, decibels: 0 is as loud as the
    /// event's reference. Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub balance_db: f64,
    /// Against the listener's distance from where the sound started, metres: the fade-in
    /// starts at the first, the layer is whole from the second to the third and gone at the
    /// fourth. Left out: whole at every distance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<[f64; 4]>,
    /// The same four points against the miss distance of a passing round (a crack's band).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub miss_m: Option<[f64; 4]>,
    /// `only`: heard only by the shooter (a first-person layer); `never`: by everybody but.
    /// Left out: everybody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_person: Option<FirstPerson>,
    /// The environments the layer is heard in (`street`, `open`, `interior`, ...: the tags
    /// of the world's `audio_zone` components). Left out: every environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<Vec<String>>,
    /// The layer is low-passed by the air from this distance on, whatever its files carry.
    /// Left out: from the `design_m` on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowpass_beyond_m: Option<f64>,
    /// How far the rate of the layer varies, a share: 0.03 is -3 % to +3 % of a file's rate
    /// (about half a semitone). Left out: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_var: Option<f64>,
    /// How far the layer's level varies, decibels, either way. Left out: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_var_db: Option<f64>,
    /// The share of plays the layer is heard in, 0 to 1. Left out: always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance: Option<f64>,
    /// 0 to 1: a mono layer plays two different files panned at minus and plus this, a wide
    /// bed (a tail). Left out: one file, where the sound comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stereo_spread: Option<f64>,
    /// The distance the files already carry their air for (they were made through it): the
    /// air's low-pass only adds what lies beyond. Left out: 1 m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_m: Option<f64>,
    /// The bus the layer sounds on, a bus of the world's `audio` or a built-in one (`effects`,
    /// `music`, `ui`, `voice`; `docs/design/sound.md`, *Music and the mixer*). Left out:
    /// `effects`, as every simulated sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

/// The bus a layer sounds on when it names none.
pub const DEFAULT_LAYER_BUS: &str = BUS_EFFECTS;

/// Who hears a layer: only the shooter, or everybody but.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstPerson {
    /// Only the listener that caused the sound (the character the window follows when it
    /// fires): a first-person layer.
    Only,
    /// Everybody but that listener.
    Never,
}

/// A file a layer chooses from: its path, or its path with the gain that undoes the
/// normalisation its category was brought to (so every file sounds at the level it was made
/// at).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LayerFile {
    /// The file, under the pack's `assets/`.
    Path(String),
    /// The file and its own gain, decibels.
    WithGain {
        /// The file, under the pack's `assets/`.
        file: String,
        /// What undoes the file's normalisation, decibels.
        gain_db: f64,
    },
}

impl LayerFile {
    /// The file's path.
    pub fn path(&self) -> &str {
        match self {
            LayerFile::Path(path) => path,
            LayerFile::WithGain { file, .. } => file,
        }
    }

    /// The file's own gain, decibels; `None` when it says none.
    pub fn gain_db(&self) -> Option<f64> {
        match self {
            LayerFile::Path(_) => None,
            LayerFile::WithGain { gain_db, .. } => Some(*gain_db),
        }
    }
}

impl SoundEvent {
    /// The distance beyond which the environment is the source's zone.
    pub fn environment_from_shooter_beyond_m(&self) -> f64 {
        self.environment_from_shooter_beyond_m
            .unwrap_or(ENVIRONMENT_FROM_SHOOTER_DEFAULT_M)
    }

    /// Checks an event named `name`: its level, its law, its layers (their names, files,
    /// fades and ranges). The errors name the field as `sounds.events.<name>...`.
    pub fn validate(&self, name: &str) -> Result<(), String> {
        let at = format!("sounds.events.{name}");
        if !is_event_name(name) {
            return Err(format!(
                "{at}: the event's name is not a name: 1 to 64 ASCII letters, digits, `-`, `_` \
                 and `.`, as `rifle.shot` or `impact.concrete`"
            ));
        }
        check_range(
            &format!("{at}.loudness_db"),
            self.loudness_db,
            0.0,
            200.0,
            "a number of decibels from 0 to 200",
        )?;
        if let Some(beyond) = self.environment_from_shooter_beyond_m {
            check_range(
                &format!("{at}.environment_from_shooter_beyond_m"),
                beyond,
                0.0,
                MAX_BEYOND_M,
                "a number of metres from 0 to 100000",
            )?;
        }
        if let Some(crack) = &self.crack_event
            && !is_event_name(crack)
        {
            return Err(format!(
                "{at}.crack_event is {crack:?}: it must name an event: 1 to 64 ASCII letters, \
                 digits, `-`, `_` and `.`"
            ));
        }
        if let Some(law) = &self.level_law {
            check_range(
                &format!("{at}.level_law.exponent"),
                law.exponent.unwrap_or(1.0),
                1e-6,
                4.0,
                "a number above 0 and at most 4, or left out",
            )?;
        }
        if self.layers.is_empty() {
            return Err(format!(
                "{at}.layers is empty: an event has at least one layer"
            ));
        }
        if self.layers.len() > MAX_EVENT_LAYERS {
            return Err(format!(
                "{at}.layers lists more than {MAX_EVENT_LAYERS} layers"
            ));
        }
        let mut names: Vec<&str> = Vec::new();
        for (i, layer) in self.layers.iter().enumerate() {
            let at = format!("{at}.layers[{i}]");
            layer.validate(&at, &mut names)?;
        }
        Ok(())
    }
}

impl SoundLayer {
    /// The bus the layer sounds on: its own, else `effects`.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(DEFAULT_LAYER_BUS)
    }

    /// Checks the layer; its name is added to `names`, which must stay unique.
    pub fn validate<'a>(&'a self, at: &str, names: &mut Vec<&'a str>) -> Result<(), String> {
        if !is_event_name(&self.name) {
            return Err(format!(
                "{at}.name is {:?}: it must be a name of 1 to 64 ASCII letters, digits, `-`, \
                 `_` and `.`",
                self.name
            ));
        }
        if names.contains(&self.name.as_str()) {
            return Err(format!(
                "{at}.name is {:?}: the layer is listed twice in this event",
                self.name
            ));
        }
        names.push(&self.name);
        if self.files.is_empty() {
            return Err(format!(
                "{at}.files is empty: a layer has at least one file"
            ));
        }
        if self.files.len() > MAX_LAYER_FILES {
            return Err(format!(
                "{at}.files lists more than {MAX_LAYER_FILES} files"
            ));
        }
        for (j, file) in self.files.iter().enumerate() {
            let field = match file {
                LayerFile::Path(_) => format!("{at}.files[{j}]"),
                LayerFile::WithGain { .. } => format!("{at}.files[{j}].file"),
            };
            crate::manifest::check_sample_path(file.path(), &field)?;
            if let Some(gain) = file.gain_db()
                && !(gain.is_finite() && gain.abs() <= MAX_FILE_GAIN_DB)
            {
                return Err(format!(
                    "{at}.files[{j}].gain_db is {gain}; it must be a number of decibels \
                     between -{MAX_FILE_GAIN_DB} and {MAX_FILE_GAIN_DB}"
                ));
            }
        }
        check_range(
            &format!("{at}.balance_db"),
            self.balance_db,
            -MAX_LAYER_DB,
            MAX_LAYER_DB,
            "a number of decibels between -120 and 120",
        )?;
        if let Some(points) = self.distance_m {
            check_points(&format!("{at}.distance_m"), &points)?;
        }
        if let Some(points) = self.miss_m {
            check_points(&format!("{at}.miss_m"), &points)?;
        }
        if self.distance_m.is_some() && self.miss_m.is_some() {
            return Err(format!(
                "{at}.miss_m is given with distance_m: a layer fades by the distance or by \
                 the miss distance, not both"
            ));
        }
        if let Some(tags) = &self.environment {
            if tags.is_empty() || tags.len() > MAX_LAYER_ENVIRONMENTS {
                return Err(format!(
                    "{at}.environment lists {} tags: give 1 to {MAX_LAYER_ENVIRONMENTS}",
                    tags.len()
                ));
            }
            for tag in tags {
                if !is_environment_name(tag) {
                    return Err(format!(
                        "{at}.environment has {tag:?}: an environment is a plain name, as an \
                         `audio_zone` component names it"
                    ));
                }
            }
        }
        for (field, value) in [
            ("lowpass_beyond_m", self.lowpass_beyond_m),
            ("design_m", self.design_m),
        ] {
            if let Some(value) = value {
                check_range(
                    &format!("{at}.{field}"),
                    value,
                    0.0,
                    MAX_BEYOND_M,
                    "a number of metres from 0 to 100000",
                )?;
            }
        }
        if let Some(var) = self.pitch_var {
            check_range(
                &format!("{at}.pitch_var"),
                var,
                0.0,
                MAX_PITCH_VAR,
                "a share of the rate from 0 to 0.5",
            )?;
        }
        if let Some(var) = self.gain_var_db {
            check_range(
                &format!("{at}.gain_var_db"),
                var,
                0.0,
                MAX_GAIN_VAR_DB,
                "a number of decibels from 0 to 48",
            )?;
        }
        if let Some(chance) = self.chance {
            check_range(
                &format!("{at}.chance"),
                chance,
                0.0,
                1.0,
                "a share from 0 to 1",
            )?;
        }
        if let Some(spread) = self.stereo_spread {
            check_range(
                &format!("{at}.stereo_spread"),
                spread,
                0.0,
                1.0,
                "a share from 0 to 1",
            )?;
        }
        // A pack cannot know the buses of every world that loads it, so the name is checked
        // for its shape here; the window falls back to `effects` for a name no world has.
        if let Some(bus) = &self.bus
            && !is_bus_name(bus)
        {
            return Err(format!(
                "{at}.bus is {bus:?}; it must be the name of a bus, 1 to 64 ASCII letters, \
                 digits, `-`, `_` and `.`"
            ));
        }
        Ok(())
    }
}

/// A range check whose error names the field, the value and what it must be (`what`: the
/// rest of the sentence).
fn check_range(field: &str, value: f64, min: f64, max: f64, what: &str) -> Result<(), String> {
    if value.is_finite() && (min..=max).contains(&value) {
        return Ok(());
    }
    Err(format!("{field} is {value}; it must be {what}"))
}

/// The four points of a fade: finite, from 0 up, in order.
fn check_points(field: &str, points: &[f64; 4]) -> Result<(), String> {
    let [a, b, c, d] = *points;
    if ![a, b, c, d].iter().all(|v| v.is_finite() && *v >= 0.0) {
        return Err(format!(
            "{field} is {points:?}: four distances in metres from 0 up"
        ));
    }
    if !(a <= b && b <= c && c <= d) {
        return Err(format!(
            "{field} is {points:?}: the fade-in start, the whole-from, the whole-to and the \
             gone-at distances, in that order"
        ));
    }
    Ok(())
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl super::Sounds {
    /// Checks the events and the file gains: the events' names and rules, that a
    /// `crack_event` names an event of the pack, and that every gain of the table is for a
    /// file under `assets/`.
    pub(crate) fn validate_events(&self) -> Result<(), String> {
        if self.events.len() > MAX_SOUND_EVENTS {
            return Err(format!(
                "sounds.events names more than {MAX_SOUND_EVENTS} events"
            ));
        }
        for (name, event) in &self.events {
            event.validate(name)?;
            if let Some(crack) = &event.crack_event
                && !self.events.contains_key(crack)
            {
                return Err(format!(
                    "sounds.events.{name}.crack_event is {crack:?}: no event of this pack has \
                     that name (the events are {})",
                    self.events
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        for (path, gain) in &self.file_gain_db {
            let field = format!("sounds.file_gain_db[{path:?}]");
            crate::manifest::check_sample_path(path, &field)?;
            if !(gain.is_finite() && gain.abs() <= MAX_FILE_GAIN_DB) {
                return Err(format!(
                    "{field} is {gain}; it must be a number of decibels between \
                     -{MAX_FILE_GAIN_DB} and {MAX_FILE_GAIN_DB}"
                ));
            }
        }
        if self.events.is_empty() && !self.file_gain_db.is_empty() {
            return Err(
                "sounds.file_gain_db names gains but sounds.events names no event".to_owned(),
            );
        }
        Ok(())
    }

    /// Every file of the events, each once.
    pub(crate) fn event_paths(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .events
            .values()
            .flat_map(|event| event.layers.iter())
            .flat_map(|layer| layer.files.iter())
            .map(LayerFile::path)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The gain a file of the events plays at to undo its normalisation: its own when it
    /// says one, else the pack's table, else 0.
    pub fn file_gain_db(&self, path: &str) -> f64 {
        self.file_gain_db.get(path).copied().unwrap_or(0.0)
    }
}
