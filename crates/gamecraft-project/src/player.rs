//! The player's settings of the view, the mouse and the picture (`docs/design/ui.md`, *The
//! player's settings in a menu*): one table ([`PlayerSetting::takes`]) says what each takes,
//! and the file, the command `ui.setting`, a menu's slider or choice and a window read it.
//! They are kept with the player's other settings ([`crate::Settings`]), never in a world, the
//! state hash or a journal. Pure: a host says what it can change ([`HostSettings`]) and does it.

use gamecraft_world::limits::{VIEW_FOV_MAX_DEG, VIEW_FOV_MIN_DEG};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The widest and the tallest picture a `resolution` may name, pixels.
pub const RESOLUTION_MAX: u32 = 16_384;
/// The resolutions a host lists at most.
pub const MAX_RESOLUTIONS: usize = 64;
/// The resolutions listed when a host says none (a host without a window).
const COMMON_RESOLUTIONS: [&str; 5] = [
    "1280x720",
    "1600x900",
    "1920x1080",
    "2560x1440",
    "3840x2160",
];

/// A setting of the player's own of the view, the mouse or the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlayerSetting {
    /// The vertical field of view of the player's camera, degrees (`fov`).
    Fov,
    /// The person the view starts in: `first` or `third` (`view`).
    View,
    /// How far the view turns for the mouse's way, 1 as the engine does (`mouse_sensitivity`).
    MouseSensitivity,
    /// The factor over it while aiming (`aim_sensitivity`).
    AimSensitivity,
    /// The factor over it, in the aim's place, through an optic that magnifies
    /// (`optic_sensitivity`).
    OpticSensitivity,
    /// The mouse or the stick pushed forward looks down (`invert_look`).
    InvertLook,
    /// `windowed`, `borderless` or `fullscreen` (`window_mode`).
    WindowMode,
    /// The window's size, or the display's mode in full screen, `1920x1080` (`resolution`).
    Resolution,
    /// A frame waits for the display (`vsync`).
    Vsync,
    /// Frames a second at most (`frame_limit`).
    FrameLimit,
    /// The share of the picture's size the scene is drawn at (`render_scale`).
    RenderScale,
    /// The effects of the live frames (`quality`).
    Quality,
    /// The sun's shadows, over the quality's own (`shadows`).
    Shadows,
    /// The plants, over the quality's own (`plants`).
    Plants,
    /// How far objects keep their detail and stay drawn, over the quality's own
    /// (`draw_distance`).
    DrawDistance,
}

/// How a number of a setting is written on its slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// `90°`.
    Degrees,
    /// `150 %`, of a factor of 1.5.
    Percent,
}

/// What a setting takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Takes {
    /// A number: a menu's slider.
    Number {
        /// The least.
        least: f64,
        /// The most.
        most: f64,
        /// What a slider moves by.
        step: f64,
        /// How it is written.
        unit: Unit,
        /// What it is when nobody chose and the host says nothing.
        default: f64,
    },
    /// One of these names: a menu's choice.
    Name {
        /// The names.
        names: &'static [&'static str],
        /// The one when nobody chose and the host says nothing.
        default: &'static str,
    },
    /// On or off: a menu's choice.
    Switch {
        /// What it is when nobody chose and the host says nothing.
        default: bool,
    },
    /// A size in pixels, `1920x1080`: a menu's choice of those the host lists.
    Size,
}

/// A setting's value.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerValue {
    /// A number.
    Number(f64),
    /// A name, or a size.
    Name(String),
    /// On or off.
    Switch(bool),
}

impl PlayerValue {
    /// As JSON: a whole number without a fraction.
    pub fn to_json(&self) -> Value {
        match self {
            PlayerValue::Number(n) => crate::settings::json_number(*n),
            PlayerValue::Name(name) => json!(name),
            PlayerValue::Switch(on) => json!(on),
        }
    }

    /// The number, of a setting that is one.
    pub fn number(&self) -> Option<f64> {
        match self {
            PlayerValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// The name, of a setting that is one.
    pub fn name(&self) -> Option<&str> {
        match self {
            PlayerValue::Name(name) => Some(name),
            _ => None,
        }
    }

    /// On or off, of a setting that is a switch.
    pub fn switch(&self) -> Option<bool> {
        match self {
            PlayerValue::Switch(on) => Some(*on),
            _ => None,
        }
    }
}

/// A factor of 1 by default, written in percent.
const fn factor(least: f64, most: f64, step: f64) -> Takes {
    Takes::Number {
        least,
        most,
        step,
        unit: Unit::Percent,
        default: 1.0,
    }
}

const QUALITIES: &[&str] = &["low", "medium", "high"];

impl PlayerSetting {
    /// Every setting, in the order the file, the command and the errors name them.
    pub const ALL: [PlayerSetting; 15] = [
        PlayerSetting::Fov,
        PlayerSetting::View,
        PlayerSetting::MouseSensitivity,
        PlayerSetting::AimSensitivity,
        PlayerSetting::OpticSensitivity,
        PlayerSetting::InvertLook,
        PlayerSetting::WindowMode,
        PlayerSetting::Resolution,
        PlayerSetting::Vsync,
        PlayerSetting::FrameLimit,
        PlayerSetting::RenderScale,
        PlayerSetting::Quality,
        PlayerSetting::Shadows,
        PlayerSetting::Plants,
        PlayerSetting::DrawDistance,
    ];

    /// Its name in the file, the command and a menu.
    pub const fn name(self) -> &'static str {
        match self {
            PlayerSetting::Fov => "fov",
            PlayerSetting::View => "view",
            PlayerSetting::MouseSensitivity => "mouse_sensitivity",
            PlayerSetting::AimSensitivity => "aim_sensitivity",
            PlayerSetting::OpticSensitivity => "optic_sensitivity",
            PlayerSetting::InvertLook => "invert_look",
            PlayerSetting::WindowMode => "window_mode",
            PlayerSetting::Resolution => "resolution",
            PlayerSetting::Vsync => "vsync",
            PlayerSetting::FrameLimit => "frame_limit",
            PlayerSetting::RenderScale => "render_scale",
            PlayerSetting::Quality => "quality",
            PlayerSetting::Shadows => "shadows",
            PlayerSetting::Plants => "plants",
            PlayerSetting::DrawDistance => "draw_distance",
        }
    }

    /// The setting `name` names.
    pub fn parse(name: &str) -> Option<PlayerSetting> {
        PlayerSetting::ALL.into_iter().find(|s| s.name() == name)
    }

    /// What it takes: the one table every reader of a setting goes by.
    pub const fn takes(self) -> Takes {
        match self {
            PlayerSetting::Fov => Takes::Number {
                least: VIEW_FOV_MIN_DEG,
                most: VIEW_FOV_MAX_DEG,
                step: 1.0,
                unit: Unit::Degrees,
                default: gamecraft_world::VIEW_FOV_DEFAULT_DEG,
            },
            PlayerSetting::View => Takes::Name {
                names: &["first", "third"],
                default: "third",
            },
            PlayerSetting::MouseSensitivity => factor(0.1, 5.0, 0.05),
            PlayerSetting::AimSensitivity | PlayerSetting::OpticSensitivity => {
                factor(0.1, 2.0, 0.05)
            }
            PlayerSetting::InvertLook => Takes::Switch { default: false },
            PlayerSetting::WindowMode => Takes::Name {
                names: &["windowed", "borderless", "fullscreen"],
                default: "windowed",
            },
            PlayerSetting::Resolution => Takes::Size,
            PlayerSetting::Vsync => Takes::Switch { default: true },
            PlayerSetting::FrameLimit => Takes::Name {
                names: &["none", "30", "60", "90", "120", "144", "165", "240"],
                default: "none",
            },
            PlayerSetting::RenderScale => factor(0.5, 1.0, 0.05),
            PlayerSetting::Quality | PlayerSetting::Shadows | PlayerSetting::Plants => {
                Takes::Name {
                    names: QUALITIES,
                    default: "medium",
                }
            }
            PlayerSetting::DrawDistance => factor(0.5, 2.0, 0.1),
        }
    }

    /// What it is, in a sentence of the command's help.
    pub const fn summary(self) -> &'static str {
        match self {
            PlayerSetting::Fov => "The vertical field of view of the player's camera, degrees.",
            PlayerSetting::View => "The person the view starts in.",
            PlayerSetting::MouseSensitivity => "How far the view turns for the mouse's way.",
            PlayerSetting::AimSensitivity => "The factor over the mouse's while aiming.",
            PlayerSetting::OpticSensitivity => {
                "The factor over the mouse's, in the aim's place, through an optic that magnifies."
            }
            PlayerSetting::InvertLook => "The mouse or the stick pushed forward looks down.",
            PlayerSetting::WindowMode => "How the window lies on the display.",
            PlayerSetting::Resolution => "The window's size, or the display's mode in full screen.",
            PlayerSetting::Vsync => "A frame waits for the display.",
            PlayerSetting::FrameLimit => "Frames a second at most.",
            PlayerSetting::RenderScale => {
                "The share of the picture's size the scene is drawn at (the default is the \
                 quality's)."
            }
            PlayerSetting::Quality => "The effects of the live frames.",
            PlayerSetting::Shadows => "The sun's shadows, over the quality's own.",
            PlayerSetting::Plants => "The plants, over the quality's own.",
            PlayerSetting::DrawDistance => {
                "How far objects keep their detail and stay drawn, over the quality's own."
            }
        }
    }

    /// The key of its name in the language files.
    pub fn name_key(self) -> String {
        format!("setting.{}", self.name())
    }

    /// What it takes, in words, for an error.
    pub fn allowed(self) -> String {
        match self.takes() {
            Takes::Number { least, most, .. } => format!("a number from {least} to {most}"),
            Takes::Name { names, .. } => format!("one of {}", names.join(", ")),
            Takes::Switch { .. } => "true or false".to_string(),
            Takes::Size => "a size in pixels like \"1920x1080\"".to_string(),
        }
    }

    /// Reads a value; the error names the setting and what it takes.
    pub fn read(self, value: &Value) -> Result<PlayerValue, String> {
        let read = match self.takes() {
            Takes::Number { least, most, .. } => value
                .as_f64()
                .filter(|n| n.is_finite() && (least..=most).contains(n))
                .map(PlayerValue::Number),
            Takes::Name { names, .. } => {
                // `frame_limit: 60` is the name "60".
                let given = match value {
                    Value::Number(n) => n.to_string(),
                    _ => value.as_str().unwrap_or_default().to_string(),
                };
                names
                    .contains(&given.as_str())
                    .then_some(PlayerValue::Name(given))
            }
            Takes::Switch { .. } => value.as_bool().map(PlayerValue::Switch),
            Takes::Size => value
                .as_str()
                .and_then(size_parse)
                .map(|[w, h]| PlayerValue::Name(format!("{w}x{h}"))),
        };
        read.ok_or_else(|| {
            let given: String = value.to_string().chars().take(80).collect();
            format!(
                "`{}` is {given}; it is {}, or null for the default",
                self.name(),
                self.allowed()
            )
        })
    }

    /// Whether the world gives it while the player chose none (`view.set`), so that no pack
    /// does.
    pub const fn is_the_world_s(self) -> bool {
        matches!(self, PlayerSetting::Fov | PlayerSetting::View)
    }

    /// The value when nobody chose one and the host says nothing; `None` for a size.
    pub fn default(self) -> Option<PlayerValue> {
        match self.takes() {
            Takes::Number { default, .. } => Some(PlayerValue::Number(default)),
            Takes::Name { default, .. } => Some(PlayerValue::Name(default.to_string())),
            Takes::Switch { default } => Some(PlayerValue::Switch(default)),
            Takes::Size => None,
        }
    }
}

/// `n` on the nearest step of a slider from `least` to `most`, without the noise of the sum.
pub fn on_step(n: f64, least: f64, most: f64, step: f64) -> f64 {
    if !(n.is_finite() && step > 0.0) {
        return least;
    }
    let steps = ((n - least) / step).round();
    let to = ((least + steps * step) * 1e6).round() / 1e6;
    to.clamp(least, most)
}

/// The size `1920x1080` names, each side 1 to [`RESOLUTION_MAX`].
pub fn size_parse(text: &str) -> Option<[u32; 2]> {
    let (w, h) = text.trim().split_once('x')?;
    let side = |t: &str| {
        t.parse::<u32>()
            .ok()
            .filter(|n| (1..=RESOLUTION_MAX).contains(n))
    };
    Some([side(w)?, side(h)?])
}

/// What a host does with a setting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostOffer {
    /// What it is while the player chose none (the quality a window started with).
    pub now: Option<PlayerValue>,
    /// The choices the host has, for a size.
    pub choices: Vec<String>,
    /// Why the host cannot change it, as a key of the language files
    /// (`setting.fixed.browser`); `None`: it can.
    pub fixed: Option<String>,
}

impl HostOffer {
    /// A setting the host cannot change, with the key of its reason.
    pub fn fixed(key: &str) -> HostOffer {
        HostOffer {
            fixed: Some(key.to_string()),
            ..HostOffer::default()
        }
    }
}

/// What a host says of the settings, by setting. One it does not name is as the table says, and
/// changed: a host that draws nothing keeps every setting for the window that does.
pub type HostSettings = BTreeMap<PlayerSetting, HostOffer>;

/// The defaults the packs of a game give of the player's settings, by setting: what each is
/// until the player chooses.
pub type PlayerDefaults = BTreeMap<PlayerSetting, PlayerValue>;

/// Reads the `settings` of a pack's `pack.json`, by name. The error names the setting and what
/// it takes; the field of view and the person are the world's to give.
pub fn read_defaults(given: &BTreeMap<String, Value>) -> Result<PlayerDefaults, String> {
    let mut out = PlayerDefaults::new();
    for (name, value) in given {
        let shown: String = name.chars().take(80).collect();
        let setting = PlayerSetting::parse(name).ok_or_else(|| {
            let names = PlayerSetting::ALL.into_iter();
            let names: Vec<String> = names
                .filter(|s| !s.is_the_world_s())
                .map(|s| format!("`{}`", s.name()))
                .collect();
            format!(
                "settings has `{shown}`, which is no setting of the player's; there are {}",
                names.join(", ")
            )
        })?;
        if setting.is_the_world_s() {
            return Err(format!(
                "settings has `{shown}`, which each world gives itself (the `view` of its \
                 world.json, `view.set`)"
            ));
        }
        if value.is_null() {
            return Err(format!(
                "settings: `{shown}` is null; it is {}, or left out",
                setting.allowed()
            ));
        }
        let value = setting.read(value).map_err(|e| format!("settings: {e}"))?;
        out.insert(setting, value);
    }
    Ok(out)
}

/// Whose the value of a setting is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueFrom {
    /// The player chose it.
    Player,
    /// The command line or the page's address asked it for this run.
    Run,
    /// A pack's `settings` give it.
    Pack,
    /// Nobody chose: the world's, the host's or the engine's own.
    #[default]
    Default,
}

/// A player setting as a menu and `ui.state` show it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlayerRow {
    /// Its value now, whoever chose it.
    pub now: Value,
    /// Whose that value is.
    #[serde(default)]
    pub from: ValueFrom,
    /// The default the game's packs give it; `None`: they say nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<Value>,
    /// What a choice steps through, as values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Value>,
    /// Why it cannot be changed here, as a key of the language files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<String>,
}

impl PlayerRow {
    /// The row of `setting` whose value is `now`, as the host's `offer` has it.
    pub fn of(setting: PlayerSetting, now: Option<PlayerValue>, offer: &HostOffer) -> PlayerRow {
        let choices = match setting.takes() {
            Takes::Number { .. } => Vec::new(),
            Takes::Name { names, .. } => names.iter().map(|n| json!(n)).collect(),
            Takes::Switch { .. } => vec![json!(false), json!(true)],
            Takes::Size if offer.choices.is_empty() => {
                COMMON_RESOLUTIONS.iter().map(|n| json!(n)).collect()
            }
            Takes::Size => offer
                .choices
                .iter()
                .take(MAX_RESOLUTIONS)
                .map(|n| json!(n))
                .collect(),
        };
        PlayerRow {
            now: now.map_or(Value::Null, |v| v.to_json()),
            choices,
            fixed: offer.fixed.clone(),
            ..PlayerRow::default()
        }
    }

    /// The choice after the one in force, round at the end; the first when it is none of them.
    pub fn next(&self) -> Option<&Value> {
        let at = self.choices.iter().position(|c| *c == self.now);
        at.and_then(|i| self.choices.get(i + 1))
            .or(self.choices.first())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn the_default_and_every_choice_of_each_setting_is_a_value_it_takes() {
        for setting in PlayerSetting::ALL {
            assert_eq!(PlayerSetting::parse(setting.name()), Some(setting));
            if let Some(default) = setting.default() {
                assert_eq!(setting.read(&default.to_json()).unwrap(), default);
            }
            let row = PlayerRow::of(setting, setting.default(), &HostOffer::default());
            for choice in &row.choices {
                assert_eq!(setting.read(choice).unwrap().to_json(), *choice);
            }
            // The steps go round and come back.
            let mut row = row;
            let start = row.now.clone();
            for _ in 0..row.choices.len() {
                row.now = row.next().unwrap().clone();
            }
            assert!(row.choices.is_empty() || start.is_null() || row.now == start);
            for hostile in [json!([]), json!({}), json!("x".repeat(9000)), json!(-1e300)] {
                assert!(setting.read(&hostile).unwrap_err().len() < 300);
            }
        }
    }

    #[test]
    fn a_number_goes_to_the_nearest_step_within_its_bounds() {
        assert_eq!(on_step(2.02, 0.1, 5.0, 0.05), 2.0);
        assert_eq!(on_step(9.0, 0.1, 5.0, 0.05), 5.0);
        assert_eq!(on_step(-9.0, 0.1, 5.0, 0.05), 0.1);
        assert_eq!(on_step(f64::NAN, 0.1, 5.0, 0.05), 0.1);
        assert_eq!(on_step(90.4, 30.0, 120.0, 1.0), 90.0);
    }

    #[test]
    fn a_size_is_two_whole_sides_of_a_picture_there_can_be() {
        assert_eq!(size_parse("1920x1080"), Some([1920, 1080]));
        for bad in [
            "",
            "x",
            "1920",
            "0x10",
            "1920X1080",
            "99999x10",
            "-1x5",
            "1.5x2",
        ] {
            assert_eq!(size_parse(bad), None, "{bad}");
        }
    }
}
