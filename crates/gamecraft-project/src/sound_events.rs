//! Sound events of a pack (`docs/design/sound.md`, *Layers*): what Wwise and FMOD call random
//! containers, blend by distance, switch by environment and first-person filtering, as data
//! in a `pack.json`'s `sounds.events`. A launcher names its event ([`gamecraft_world::Launcher::sound_event`]);
//! the window mixes the layers of the event at play time. The first cut's `blast` and `crack`
//! lists stay valid as a one-layer shorthand for a launcher that names no event.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

/// Most ambience layers a pack names.
pub const MAX_AMBIENCE_LAYERS: usize = 32;
/// The crossfade an ambience layer takes when it names none, seconds.
pub const AMBIENCE_FADE_S: f64 = 2.0;
/// Most a layer's crossfade lasts, seconds.
pub const AMBIENCE_FADE_MAX_S: f64 = 60.0;
/// The lowest cutoff the low-pass of an ambience layer names, hertz: below what an ear hears.
pub const AMBIENCE_LOWPASS_MIN_HZ: f64 = 20.0;
/// The highest cutoff the low-pass of an ambience layer names, hertz: the open air, where
/// nothing is filtered. A layer's low-pass moves to it as the listener leaves every place
/// that names one.
pub const AMBIENCE_LOWPASS_MAX_HZ: f64 = 20_000.0;

/// One layer of a pack's ambience (`sounds.ambience`; `docs/design/sound.md`, *Ambience*): a
/// bed of files played in a loop, heard where the world's weather and the listener's audio
/// zone let it, fading in and out as they change. The window plays it on the session's word
/// ([`gamecraft_engine`'s `audio.ambience.state`]); nothing of it is in any state hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbienceLayer {
    /// The layer's name, a plain name, unique among the ambience layers.
    pub name: String,
    /// The files, played one after another and started again, at most [`MAX_LAYER_FILES`];
    /// at least one. Each a path under the pack's `assets/` to a `.wav` or an `.ogg`.
    pub files: Vec<String>,
    /// The layer's volume, decibels, [`VOLUME_MIN_DB`] to [`VOLUME_MAX_DB`]. Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub volume_db: f64,
    /// The bus it plays on, a built-in one or one of the world's `audio`. Left out:
    /// `effects`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
    /// How long the layer takes to come and to go when its conditions change, seconds, 0 to
    /// [`AMBIENCE_FADE_MAX_S`]. Left out: [`AMBIENCE_FADE_S`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_s: Option<f64>,
    /// The weather the layer is heard in. Left out: every weather.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather: Option<AmbienceWeather>,
    /// The environments the layer is heard in (the tags of the world's `audio_zone`
    /// components, and the world's default outside them). Left out: every environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<Vec<String>>,
    /// How the layer sounds in one environment and another ([`AmbiencePlace`], by the tag of
    /// the zone): quieter and muffled indoors, whole in the open. Left out: the layer's own
    /// `volume_db` and no low-pass everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_environment: Option<BTreeMap<String, AmbiencePlace>>,
}

/// How an ambience layer sounds in one environment (`by_environment`; `docs/design/sound.md`,
/// *Ambience*): indoors a rain bed is quieter and muffled, outdoors it is whole. Its figures
/// stand in for the layer's own there ([`AmbienceLayer::in_environment`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbiencePlace {
    /// The layer's volume in this environment, decibels, -80 to 12 (the range of a layer's
    /// `volume_db`); it stands in for the layer's own `volume_db`. Left out: the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<f64>,
    /// A second-order low-pass at this many hertz, [`AMBIENCE_LOWPASS_MIN_HZ`] to
    /// [`AMBIENCE_LOWPASS_MAX_HZ`], as the air gives a distant sound. Left out: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowpass_hz: Option<f64>,
}

/// How an ambience layer sounds where the listener stands: its volume and the cutoff of its
/// low-pass, with the place's figures standing in for the layer's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbienceSound {
    /// The volume, decibels.
    pub volume_db: f64,
    /// The cutoff of the low-pass, hertz; `None`: the file as it is.
    pub lowpass_hz: Option<f64>,
}

/// The weather an ambience layer is heard in (`docs/design/sound.md`, *Ambience*): each
/// field a pair `[a, b]`. `rain` and `wind_speed_mps` are `[on_at, full_at]`: the layer is
/// silent below `on_at`, whole from `full_at`, and between the two its share rises straight
/// from 0 to 1. `time_of_day_h` is `[from, to]`, the hours of the day the layer is heard in,
/// wrapping past midnight when `to` is the earlier; the same hour twice is the whole day.
/// Left out: every value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbienceWeather {
    /// Against the environment's `rain`, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rain: Option<[f64; 2]>,
    /// Against the environment's `wind_speed_mps`, 0 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_speed_mps: Option<[f64; 2]>,
    /// Against the environment's `time_of_day_h`, 0 to 24.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_of_day_h: Option<[f64; 2]>,
}

impl AmbienceLayer {
    /// The bus the layer plays on: its own, else `effects`.
    pub fn bus_or_default(&self) -> &str {
        self.bus.as_deref().unwrap_or(DEFAULT_LAYER_BUS)
    }

    /// How long the layer takes to come and to go, seconds.
    pub fn fade_or_default(&self) -> f64 {
        self.fade_s.unwrap_or(AMBIENCE_FADE_S)
    }

    /// The layer's share, 0 to 1, in the weather `weather` and the environment
    /// `environment` (the listener's audio zone's name): the shares of its conditions one
    /// times the other ([`AmbienceWeather::share`], 1 or 0 for the environments). A layer
    /// that names no condition is heard everywhere, always. A weather that is not a number
    /// is the calmest.
    pub fn share(&self, weather: &gamecraft_world::Environment, environment: &str) -> f64 {
        let weather = self.weather.as_ref().map_or(1.0, |w| w.share(weather));
        let place = self.environment.as_ref().map_or(1.0, |tags| {
            if tags.iter().any(|tag| tag == environment) {
                1.0
            } else {
                0.0
            }
        });
        weather * place
    }

    /// How the layer sounds in the environment `environment` (the tag of the audio zone the
    /// listener stands in, or the world's default outside them): the place's figures where
    /// `by_environment` names it, else the layer's own volume and no low-pass.
    pub fn in_environment(&self, environment: &str) -> AmbienceSound {
        let place = self
            .by_environment
            .as_ref()
            .and_then(|places| places.get(environment));
        AmbienceSound {
            volume_db: place.and_then(|p| p.volume_db).unwrap_or(self.volume_db),
            lowpass_hz: place.and_then(|p| p.lowpass_hz),
        }
    }

    /// Checks the layer; the errors name the field as `sounds.ambience[<i>]...`. Its name is
    /// added to `names`, which must stay unique.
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
                "{at}.name is {:?}: the layer is listed twice",
                self.name
            ));
        }
        names.push(&self.name);
        if self.files.is_empty() {
            return Err(format!(
                "{at}.files is empty: an ambience layer has at least one file"
            ));
        }
        if self.files.len() > MAX_LAYER_FILES {
            return Err(format!(
                "{at}.files lists more than {MAX_LAYER_FILES} files"
            ));
        }
        for (j, file) in self.files.iter().enumerate() {
            crate::manifest::check_sample_path(file, &format!("{at}.files[{j}]"))?;
        }
        check_range(
            &format!("{at}.volume_db"),
            self.volume_db,
            gamecraft_world::mixer::VOLUME_MIN_DB,
            gamecraft_world::mixer::VOLUME_MAX_DB,
            "a number of decibels between -80 and 12",
        )?;
        // A pack cannot know the buses of every world that loads it, so the name is checked
        // for its shape; the window falls back to `effects` for a name no world has.
        if let Some(bus) = &self.bus
            && !is_bus_name(bus)
        {
            return Err(format!(
                "{at}.bus is {bus:?}; it must be the name of a bus, 1 to 64 ASCII letters, \
                 digits, `-`, `_` and `.`"
            ));
        }
        check_range(
            &format!("{at}.fade_s"),
            self.fade_s.unwrap_or(AMBIENCE_FADE_S),
            0.0,
            AMBIENCE_FADE_MAX_S,
            "a number of seconds from 0 to 60, or left out",
        )?;
        if let Some(weather) = &self.weather {
            weather.validate(&format!("{at}.weather"))?;
        }
        if let Some(tags) = &self.environment {
            if tags.is_empty() {
                return Err(format!(
                    "{at}.environment is empty: name at least one, or leave it out to be \
                     heard everywhere"
                ));
            }
            if tags.len() > MAX_LAYER_ENVIRONMENTS {
                return Err(format!(
                    "{at}.environment names more than {MAX_LAYER_ENVIRONMENTS} environments"
                ));
            }
            for (j, tag) in tags.iter().enumerate() {
                if !is_environment_name(tag) {
                    return Err(format!(
                        "{at}.environment[{j}] is {tag:?}; it must be an environment: 1 to 64 \
                         ASCII letters, digits, `-`, `_` and `.`"
                    ));
                }
            }
        }
        if let Some(places) = &self.by_environment {
            let field = format!("{at}.by_environment");
            if places.is_empty() {
                return Err(format!(
                    "{field} is empty: name an environment, or leave it out to sound the same \
                     everywhere"
                ));
            }
            if places.len() > MAX_LAYER_ENVIRONMENTS {
                return Err(format!(
                    "{field} names {} environments; a layer says how it sounds in at most \
                     {MAX_LAYER_ENVIRONMENTS}",
                    places.len()
                ));
            }
            for (tag, place) in places {
                if !is_environment_name(tag) {
                    return Err(format!(
                        "{field} has {tag:?}: an environment is a plain name, 1 to 64 ASCII \
                         letters, digits, `-`, `_` and `.`, as an `audio_zone` component names it"
                    ));
                }
                if let Some(tags) = &self.environment
                    && !tags.iter().any(|heard| heard == tag)
                {
                    let heard = tags.iter().map(|t| format!("{t:?}")).collect::<Vec<_>>();
                    return Err(format!(
                        "{field} names {tag:?}, but the layer is heard only in {} \
                         (`environment`); add {tag:?} there, or remove what it says of it",
                        heard.join(", ")
                    ));
                }
                let at = format!("{field}.{tag}");
                if place.volume_db.is_none() && place.lowpass_hz.is_none() {
                    return Err(format!(
                        "{at} names neither volume_db nor lowpass_hz; give one, or remove the \
                         environment"
                    ));
                }
                if let Some(volume) = place.volume_db {
                    check_range(
                        &format!("{at}.volume_db"),
                        volume,
                        gamecraft_world::mixer::VOLUME_MIN_DB,
                        gamecraft_world::mixer::VOLUME_MAX_DB,
                        "a number of decibels between -80 and 12",
                    )?;
                }
                if let Some(hz) = place.lowpass_hz {
                    check_range(
                        &format!("{at}.lowpass_hz"),
                        hz,
                        AMBIENCE_LOWPASS_MIN_HZ,
                        AMBIENCE_LOWPASS_MAX_HZ,
                        "a number of hertz between 20 and 20000",
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl AmbienceWeather {
    /// The share of the conditions, 0 to 1: each condition's share one times the other. A
    /// condition left out is 1. A value of the weather that is not a number counts as 0
    /// (calm, midnight): the layer is heard as the calmest weather lets it.
    pub fn share(&self, weather: &gamecraft_world::Environment) -> f64 {
        let rain = finite_or(weather.rain, 0.0);
        let wind = finite_or(weather.wind_speed_mps, 0.0);
        let hour = finite_or(weather.time_of_day_h, 0.0);
        self.rain.map_or(1.0, |[on, full]| ramp(rain, on, full))
            * self
                .wind_speed_mps
                .map_or(1.0, |[on, full]| ramp(wind, on, full))
            * self
                .time_of_day_h
                .map_or(1.0, |[from, to]| in_hours(hour, from, to))
    }

    /// Checks the three conditions; the errors name the field as `<at>.rain` and so on.
    pub fn validate(&self, at: &str) -> Result<(), String> {
        for (field, pair, max, what) in [
            ("rain", self.rain, 1.0, "from 0 to 1"),
            (
                "wind_speed_mps",
                self.wind_speed_mps,
                100.0,
                "from 0 to 100",
            ),
            ("time_of_day_h", self.time_of_day_h, 24.0, "from 0 to 24"),
        ] {
            let Some([a, b]) = pair else {
                continue;
            };
            let field = format!("{at}.{field}");
            if !(a.is_finite()
                && b.is_finite()
                && (0.0..=max).contains(&a)
                && (0.0..=max).contains(&b))
            {
                return Err(format!(
                    "{field} is [{a}, {b}]; it must be two numbers {what}: for rain and the \
                     wind the value the layer starts at and the value it is whole at, in that \
                     order; for the time of day the hours it is heard from and to"
                ));
            }
            if field.ends_with("time_of_day_h") {
                continue;
            }
            if a > b {
                return Err(format!(
                    "{field} is [{a}, {b}]: the value the layer starts at comes first, the \
                     value it is whole at after"
                ));
            }
        }
        Ok(())
    }
}

/// A value that is not a number replaced.
fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}

/// The share of a layer between `on` (silent) and `full` (whole) at `value`.
fn ramp(value: f64, on: f64, full: f64) -> f64 {
    if value <= on {
        0.0
    } else if value >= full || full <= on {
        1.0
    } else {
        ((value - on) / (full - on)).clamp(0.0, 1.0)
    }
}

/// Whether `hour` lies in the window `from` to `to` of a 24-hour day, wrapping past
/// midnight when `to` is the earlier; the same hour twice is the whole day. The window is
/// inclusive at both ends.
fn in_hours(hour: f64, from: f64, to: f64) -> f64 {
    if from == to {
        return 1.0;
    }
    let inside = if from < to {
        hour >= from && hour <= to
    } else {
        hour >= from || hour <= to
    };
    if inside { 1.0 } else { 0.0 }
}

impl super::Sounds {
    /// Checks the ambience layers: their names (unique among them), files, volumes, buses,
    /// fades and conditions. The errors name the field as `sounds.ambience[<i>]...`.
    pub(crate) fn validate_ambience(&self) -> Result<(), String> {
        if self.ambience.len() > MAX_AMBIENCE_LAYERS {
            return Err(format!(
                "sounds.ambience lists more than {MAX_AMBIENCE_LAYERS} layers"
            ));
        }
        let mut names: Vec<&str> = Vec::new();
        for (i, layer) in self.ambience.iter().enumerate() {
            layer.validate(&format!("sounds.ambience[{i}]"), &mut names)?;
        }
        Ok(())
    }

    /// Every file of the ambience layers, each once.
    pub(crate) fn ambience_paths(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .ambience
            .iter()
            .flat_map(|layer| layer.files.iter().map(String::as_str))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Every file that plays, with the field of the manifest that names it: the blasts' bands,
    /// the cracks' samples, the step, the impact, the files of the events' layers and of the
    /// ambience layers (`assets/sounds/x.wav`, `sounds.ambience[0].files[1]`). Not the keys of
    /// `file_gain_db`: a gain names no file that plays by itself. A file named twice is listed
    /// twice, under each field.
    pub fn references(&self) -> Vec<(&str, String)> {
        let mut out = Vec::new();
        for (i, blast) in self.blast.iter().enumerate() {
            for (band, path) in [
                ("near", &blast.near),
                ("middle", &blast.middle),
                ("far", &blast.far),
            ] {
                out.push((path.as_str(), format!("sounds.blast[{i}].{band}")));
            }
        }
        for (i, crack) in self.crack.iter().enumerate() {
            for (j, at) in crack.samples.iter().enumerate() {
                out.push((
                    at.file.as_str(),
                    format!("sounds.crack[{i}].samples[{j}].file"),
                ));
            }
        }
        if let Some(step) = &self.step {
            out.push((step.as_str(), "sounds.step".to_owned()));
        }
        if let Some(impact) = &self.impact {
            out.push((impact.as_str(), "sounds.impact".to_owned()));
        }
        for (name, event) in &self.events {
            for (i, layer) in event.layers.iter().enumerate() {
                for (j, file) in layer.files.iter().enumerate() {
                    let field = match file {
                        LayerFile::Path(_) => {
                            format!("sounds.events.{name}.layers[{i}].files[{j}]")
                        }
                        LayerFile::WithGain { .. } => {
                            format!("sounds.events.{name}.layers[{i}].files[{j}].file")
                        }
                    };
                    out.push((file.path(), field));
                }
            }
        }
        for (i, layer) in self.ambience.iter().enumerate() {
            for (j, file) in layer.files.iter().enumerate() {
                out.push((file.as_str(), format!("sounds.ambience[{i}].files[{j}]")));
            }
        }
        out
    }
}

#[cfg(test)]
mod ambience_tests {
    use super::*;

    fn environment(
        rain: f64,
        wind_speed_mps: f64,
        time_of_day_h: f64,
    ) -> gamecraft_world::Environment {
        gamecraft_world::Environment {
            rain,
            wind_speed_mps,
            time_of_day_h,
            ..gamecraft_world::Environment::default()
        }
    }

    #[test]
    fn a_layer_is_heard_by_its_weather_and_its_place() {
        let calm = environment(0.0, 3.0, 14.0);
        let wet = environment(1.0, 3.0, 14.0);
        let layer = |weather: Option<AmbienceWeather>, tags: Option<Vec<String>>| AmbienceLayer {
            name: "bed".into(),
            files: vec!["assets/s/a.wav".into()],
            volume_db: 0.0,
            bus: None,
            fade_s: None,
            weather,
            environment: tags,
            by_environment: None,
        };
        // No condition: everywhere, always.
        assert_eq!(layer(None, None).share(&wet, "open"), 1.0);
        // Rain from 0.2 to 0.8: silent in calm weather, whole in rain, half way between.
        let rain = AmbienceWeather {
            rain: Some([0.2, 0.8]),
            ..AmbienceWeather::default()
        };
        assert_eq!(layer(Some(rain), None).share(&calm, "open"), 0.0);
        assert_eq!(layer(Some(rain), None).share(&wet, "open"), 1.0);
        let drizzle = environment(0.5, 3.0, 14.0);
        assert!((layer(Some(rain), None).share(&drizzle, "open") - 0.5).abs() < 1e-12);
        // A place: only in the zones named; the outdoor layer falls indoors.
        let outside = layer(None, Some(vec!["open".into(), "street".into()]));
        assert_eq!(outside.share(&calm, "open"), 1.0);
        assert_eq!(outside.share(&calm, "interior_small"), 0.0);
        // The wind from 2 to 8 m/s, and the hours of the night, past midnight.
        let night = AmbienceWeather {
            wind_speed_mps: Some([2.0, 8.0]),
            time_of_day_h: Some([21.0, 5.0]),
            ..AmbienceWeather::default()
        };
        assert_eq!(
            layer(Some(night), None).share(&environment(0.0, 1.0, 23.0), "open"),
            0.0
        );
        assert!(
            (layer(Some(night), None).share(&environment(0.0, 5.0, 23.0), "open") - 0.5).abs()
                < 1e-12
        );
        assert_eq!(
            layer(Some(night), None).share(&environment(0.0, 9.0, 3.0), "open"),
            1.0
        );
        assert_eq!(
            layer(Some(night), None).share(&environment(0.0, 9.0, 12.0), "open"),
            0.0,
            "day"
        );
        assert_eq!(
            layer(Some(night), None).share(&environment(0.0, 9.0, 21.0), "open"),
            1.0,
            "the edge is in"
        );
        // The same hour twice: the whole day.
        let all_day = AmbienceWeather {
            time_of_day_h: Some([6.0, 6.0]),
            ..AmbienceWeather::default()
        };
        for hour in [0.0, 6.0, 13.5, 23.9] {
            assert_eq!(
                layer(Some(all_day), None).share(&environment(0.0, 0.0, hour), "open"),
                1.0
            );
        }
        // A weather that is not a number is the calmest.
        let bad = environment(f64::NAN, f64::INFINITY, 14.0);
        assert_eq!(layer(Some(rain), None).share(&bad, "open"), 0.0);
    }

    #[test]
    fn a_layer_is_checked_and_its_errors_name_the_field() {
        let good = r#"{"name": "rain", "files": ["assets/s/rain.wav"], "volume_db": -6,
            "fade_s": 3, "bus": "ambience", "weather": {"rain": [0.2, 0.8]},
            "environment": ["open"]}"#;
        let layer: AmbienceLayer = serde_json::from_str(good).unwrap();
        assert_eq!(layer.fade_or_default(), 3.0);
        assert_eq!(layer.bus_or_default(), "ambience");
        let mut names = Vec::new();
        layer.validate("sounds.ambience[0]", &mut names).unwrap();
        let mut twice = vec!["rain"];
        assert!(
            layer.validate("sounds.ambience[1]", &mut twice).is_err(),
            "listed twice"
        );
        // A layer that names nothing it must: the defaults.
        let bare: AmbienceLayer =
            serde_json::from_str(r#"{"name": "bed", "files": ["assets/s/bed.wav"]}"#).unwrap();
        assert_eq!(bare.fade_or_default(), AMBIENCE_FADE_S);
        assert_eq!(bare.bus_or_default(), DEFAULT_LAYER_BUS);
        bare.validate("sounds.ambience[0]", &mut Vec::new())
            .unwrap();
        for (json, field) in [
            (r#"{"name": "rain", "files": []}"#, "files is empty"),
            (r#"{"name": "rain", "files": ["rain.wav"]}"#, "files[0]"),
            (
                r#"{"name": "bad name", "files": ["assets/s/rain.wav"]}"#,
                ".name",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "volume_db": -81}"#,
                "volume_db is -81",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "fade_s": 61}"#,
                "fade_s is 61",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "bus": "not a bus"}"#,
                ".bus",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "environment": []}"#,
                "environment is empty",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "environment": ["not a tag"]}"#,
                "environment[0]",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "weather": {"rain": [0.8, 0.2]}}"#,
                "weather.rain is [0.8, 0.2]",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "weather": {"rain": [-1, 0.5]}}"#,
                "weather.rain is [-1, 0.5]",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "weather": {"wind_speed_mps": [0, 101]}}"#,
                "weather.wind_speed_mps",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "weather": {"time_of_day_h": [0, 25]}}"#,
                "weather.time_of_day_h",
            ),
        ] {
            let layer: AmbienceLayer = serde_json::from_str(json).unwrap();
            let err = layer
                .validate("sounds.ambience[0]", &mut Vec::new())
                .unwrap_err();
            assert!(err.contains(field), "{json}: {err}");
        }
        // A field the layer does not have is refused as the manifest refuses its own.
        let err = serde_json::from_str::<AmbienceLayer>(
            r#"{"name": "rain", "files": ["assets/s/rain.wav"], "loudness": 3}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("loudness"), "{err}");
        let err = serde_json::from_str::<AmbienceWeather>(r#"{"snow": [0, 1]}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("snow"), "{err}");
    }

    #[test]
    fn a_layer_sounds_as_its_place_says_and_the_places_are_checked_by_name_and_range() {
        let layer: AmbienceLayer = serde_json::from_str(
            r#"{"name": "rain", "files": ["assets/s/rain.wav"], "volume_db": -3,
                "environment": ["open", "interior_small", "interior_large"],
                "by_environment": {"interior_small": {"volume_db": -18, "lowpass_hz": 800},
                                  "interior_large": {"lowpass_hz": 1500.5}}}"#,
        )
        .unwrap();
        layer
            .validate("sounds.ambience[0]", &mut Vec::new())
            .unwrap();
        // In the open: the layer's own volume and no filter.
        assert_eq!(
            layer.in_environment("open"),
            AmbienceSound {
                volume_db: -3.0,
                lowpass_hz: None,
            }
        );
        assert_eq!(
            layer.in_environment("interior_small"),
            AmbienceSound {
                volume_db: -18.0,
                lowpass_hz: Some(800.0),
            },
            "both of the place's"
        );
        assert_eq!(
            layer.in_environment("interior_large"),
            AmbienceSound {
                volume_db: -3.0,
                lowpass_hz: Some(1500.5),
            },
            "a place that says only its low-pass keeps the layer's volume"
        );
        // An environment the layer does not name (one it is not heard in all the same).
        assert_eq!(layer.in_environment("cave").lowpass_hz, None);
        // A layer without places: its own everywhere.
        let bare: AmbienceLayer =
            serde_json::from_str(r#"{"name": "bed", "files": ["assets/s/bed.wav"]}"#).unwrap();
        assert_eq!(bare.in_environment("interior_small").volume_db, 0.0);
        // Written only where set: the keys a place names.
        let text = serde_json::to_string(&layer).unwrap();
        assert!(text.contains("{\"lowpass_hz\":1500.5}"), "{text}");
        assert!(!text.contains("interior_large\":{\"volume_db"), "{text}");
        for (json, field) in [
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "by_environment": {}}"#,
                "by_environment is empty",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "by_environment": {"not a tag": {"lowpass_hz": 900}}}"#,
                "by_environment has \"not a tag\"",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "environment": ["open"],
                  "by_environment": {"cave": {"lowpass_hz": 900}}}"#,
                "names \"cave\", but the layer is heard only in \"open\"",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "environment": ["cave"],
                  "by_environment": {"cave": {}}}"#,
                "by_environment.cave names neither volume_db nor lowpass_hz",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "by_environment": {"open": {"volume_db": -81}}}"#,
                "by_environment.open.volume_db is -81",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "by_environment": {"open": {"lowpass_hz": 20001}}}"#,
                "by_environment.open.lowpass_hz is 20001",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "by_environment": {"open": {"lowpass_hz": 0}}}"#,
                "by_environment.open.lowpass_hz is 0",
            ),
            (
                r#"{"name": "rain", "files": ["assets/s/rain.wav"], "by_environment": {"open": {"gain": 1}}}"#,
                "gain",
            ),
        ] {
            let err = match serde_json::from_str::<AmbienceLayer>(json) {
                Err(e) => e.to_string(),
                Ok(layer) => layer
                    .validate("sounds.ambience[0]", &mut Vec::new())
                    .unwrap_err(),
            };
            assert!(err.contains(field), "{json}: {err}");
        }
        // A tag with a dot in it names its field with the dot, as the zone names it.
        let dotted: AmbienceLayer = serde_json::from_str(
            r#"{"name": "rain", "files": ["assets/s/rain.wav"],
                "by_environment": {"room.back": {"volume_db": 200}}}"#,
        )
        .unwrap();
        let err = dotted
            .validate("sounds.ambience[0]", &mut Vec::new())
            .unwrap_err();
        assert!(
            err.contains("by_environment.room.back.volume_db is 200"),
            "{err}"
        );
    }
}
