//! The player's settings (`docs/design/locale.md`): the language the interface speaks, the
//! size of its text, its colour palette and whether it reduces motion. They are a person's
//! own, like the controls' bindings: a host keeps them in the config folder (the page in its
//! local storage), a window takes them from the command line or the page's address, and they
//! are never in a world, the state hash or a journal.
//!
//! The file a host keeps is `gamecraft/settings.json` in the config folder
//! ([`Settings::parse`], [`Settings::to_text`]), version 1 ([`SETTINGS_FORMAT`]). Every
//! setting is optional there: one left out is the default. Pure: no files, no clock.

use crate::locale::{canonical_tag, is_language_tag};
use crate::palette::Palette;
use crate::player::{PlayerSetting, PlayerValue};
use gamecraft_world::format::{Format, with_unknown_key_hint};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The smallest and the largest text size: a share of the interface's own size.
pub const UI_SCALE_RANGE: [f64; 2] = [0.75, 2.0];
/// The text sizes a menu lists.
pub const UI_SCALE_CHOICES: [f64; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];
/// The text size when none is chosen.
pub const DEFAULT_UI_SCALE: f64 = 1.0;
/// The name of the user's file inside the config folder's `gamecraft/`.
pub const SETTINGS_FILE: &str = "settings.json";
/// The key of the settings file's version.
pub const SETTINGS_KEY: &str = "gamecraft_settings";
/// The version of the settings file this engine reads and writes.
pub const SETTINGS_VERSION: u32 = 1;
/// The settings file format.
pub const SETTINGS_FORMAT: Format = Format {
    kind: "a settings file",
    key: SETTINGS_KEY,
    current: SETTINGS_VERSION,
    steps: &[],
};
/// Largest settings file, bytes.
pub const MAX_SETTINGS_BYTES: usize = 16 * 1024;
/// The names of the palettes, as a setting names them.
pub const PALETTE_NAMES: [&str; 5] = Palette::NAMES;

/// The player's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The language of the interface, a tag as the language files name it (`nl-BE`); `None`:
    /// the system's language (the browser's), else `en`.
    pub lang: Option<String>,
    /// The size of the HUD, the menus and their text: 0.75 to 2.0, 1.0 the pack's own sizes.
    pub ui_scale: f64,
    /// The colour palette.
    pub palette: Palette,
    /// No screen shake or camera kick the engine adds for effect; the simulation is untouched.
    pub reduce_motion: bool,
    /// The settings of the view, the mouse and the picture the player chose, by setting; one
    /// left out is the world's or the host's own ([`crate::player`]).
    pub player: BTreeMap<PlayerSetting, PlayerValue>,
}

impl Default for Settings {
    /// The system's language, the pack's own sizes, the default palette, all motion.
    fn default() -> Settings {
        Settings {
            lang: None,
            ui_scale: DEFAULT_UI_SCALE,
            palette: Palette::Default,
            reduce_motion: false,
            player: BTreeMap::new(),
        }
    }
}

/// The names of every setting, in the order an error lists them.
pub fn setting_names() -> String {
    let mut names = vec!["lang", "ui_scale", "palette", "reduce_motion"];
    names.extend(PlayerSetting::ALL.map(PlayerSetting::name));
    let last = names.pop().unwrap_or_default();
    format!("{} and {last}", names.join(", "))
}

/// A text size from text (the command line's `--ui-scale`, the page's `?ui_scale=`): a number
/// from [`UI_SCALE_RANGE`]; the error says what is wrong and what is allowed.
pub fn ui_scale_parse(text: &str) -> Result<f64, String> {
    let value = text.trim();
    match value.parse::<f64>() {
        Ok(scale)
            if scale.is_finite() && (UI_SCALE_RANGE[0]..=UI_SCALE_RANGE[1]).contains(&scale) =>
        {
            Ok(scale)
        }
        Ok(_) => Err(format!(
            "{value} must be from {} to {}",
            UI_SCALE_RANGE[0], UI_SCALE_RANGE[1]
        )),
        Err(_) => Err(format!(
            "`{value}` is not a number; give {} to {}, like 1.5",
            UI_SCALE_RANGE[0], UI_SCALE_RANGE[1]
        )),
    }
}

/// Reduced motion from text (`--reduce-motion`, `?reduce_motion=1`): `1`, `true`, `on` and
/// `yes` are on; `0`, `false`, `off` and `no` are off; the error says so.
pub fn reduce_motion_parse(text: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!(
            "`{other}` is not on or off; give 1 or 0, true or false"
        )),
    }
}

/// A language tag from text (`--lang nl-BE`, `?lang=`), canonical; the error says what a tag
/// is.
pub fn lang_parse(text: &str) -> Result<String, String> {
    let tag = text.trim();
    if is_language_tag(tag) {
        Ok(canonical_tag(tag))
    } else {
        Err(format!(
            "`{tag}` is not a language tag; give 2 to 8 letters for the language, then the \
             region, like nl-BE"
        ))
    }
}

/// A palette from text (`--palette deuteranopia`, `?palette=`); the error names the palettes.
pub fn palette_parse(text: &str) -> Result<Palette, String> {
    let name = text.trim();
    Palette::parse(name).ok_or_else(|| {
        format!(
            "`{name}` is not a palette; the palettes are {}",
            Palette::NAMES.join(", ")
        )
    })
}

impl Settings {
    /// The error of a setting's value: names the setting and what is allowed.
    fn check(&self) -> Result<(), String> {
        if let Some(lang) = &self.lang
            && !is_language_tag(lang)
        {
            return Err(format!(
                "`lang` is {lang:?}; it is a language tag, like \"en\" or \"nl-BE\""
            ));
        }
        if !(self.ui_scale.is_finite()
            && (UI_SCALE_RANGE[0]..=UI_SCALE_RANGE[1]).contains(&self.ui_scale))
        {
            return Err(format!(
                "`ui_scale` is {}; it must be from {} to {}",
                self.ui_scale, UI_SCALE_RANGE[0], UI_SCALE_RANGE[1]
            ));
        }
        Ok(())
    }

    /// Reads the user's file; `None` when it is empty (every setting default). The error says
    /// what is wrong and what is allowed, naming the field.
    pub fn parse(text: &str) -> Result<Option<Settings>, String> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        if text.len() > MAX_SETTINGS_BYTES {
            return Err(format!(
                "the settings file is {} bytes, over the {MAX_SETTINGS_BYTES} read",
                text.len()
            ));
        }
        let mut value: Value = serde_json::from_str(text)
            .map_err(|e| format!("not valid JSON: {e}; a settings file is an object"))?;
        let Value::Object(map) = &mut value else {
            return Err("a settings file is an object".to_string());
        };
        SETTINGS_FORMAT
            .read(map)
            .map_err(|e| with_unknown_key_hint(e.to_string()))?;
        let mut out = Settings::default();
        for (key, v) in map {
            if key == SETTINGS_KEY {
                continue;
            }
            match key.as_str() {
                "lang" => {
                    out.lang = match v {
                        Value::Null => None,
                        Value::String(tag) if is_language_tag(tag) => Some(canonical_tag(tag)),
                        Value::String(tag) => {
                            return Err(format!(
                                "lang is {tag:?}; it is a language tag, like \"en\" or \"nl-BE\", \
                                 or null for the system's"
                            ));
                        }
                        _ => return Err("lang must be a language tag or null".to_string()),
                    };
                }
                "ui_scale" => {
                    out.ui_scale = v.as_f64().filter(|s| s.is_finite()).ok_or_else(|| {
                        format!(
                            "ui_scale must be a number from {} to {}",
                            UI_SCALE_RANGE[0], UI_SCALE_RANGE[1]
                        )
                    })?;
                }
                "palette" => {
                    out.palette = match v.as_str().and_then(Palette::parse) {
                        Some(palette) => palette,
                        None => {
                            return Err(format!(
                                "palette must be one of {}",
                                Palette::NAMES.join(", ")
                            ));
                        }
                    };
                }
                "reduce_motion" => {
                    out.reduce_motion = v
                        .as_bool()
                        .ok_or_else(|| "reduce_motion must be true or false".to_string())?;
                }
                other => {
                    let Some(setting) = PlayerSetting::parse(other) else {
                        return Err(format!(
                            "{other} is not a setting; the settings are {}",
                            setting_names()
                        ));
                    };
                    if !v.is_null() {
                        out.player.insert(setting, setting.read(v)?);
                    }
                }
            }
        }
        out.check()?;
        Ok(Some(out))
    }

    /// The settings as the text of the user's file: pretty, in a fixed order, a newline at the
    /// end; only what is not the default, and always the version.
    pub fn to_text(&self) -> String {
        let mut map = Map::new();
        map.insert(SETTINGS_KEY.into(), Value::from(SETTINGS_VERSION));
        if let Some(lang) = &self.lang {
            map.insert("lang".into(), Value::String(lang.clone()));
        }
        if self.ui_scale != DEFAULT_UI_SCALE {
            map.insert("ui_scale".into(), json_number(self.ui_scale));
        }
        if self.palette != Palette::Default {
            map.insert(
                "palette".into(),
                Value::String(self.palette.name().to_string()),
            );
        }
        if self.reduce_motion {
            map.insert("reduce_motion".into(), Value::Bool(true));
        }
        for (setting, value) in &self.player {
            map.insert(setting.name().into(), value.to_json());
        }
        serde_json::to_string_pretty(&Value::Object(map))
            .unwrap_or_else(|_| format!("{{\"{SETTINGS_KEY}\": {SETTINGS_VERSION}}}"))
            + "\n"
    }

    /// The settings as `ui.state` reports them: null for one the player did not choose.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("lang".into(), serde_json::json!(self.lang));
        map.insert("ui_scale".into(), serde_json::json!(self.ui_scale));
        map.insert("palette".into(), Value::from(self.palette.name()));
        map.insert("reduce_motion".into(), Value::Bool(self.reduce_motion));
        for setting in PlayerSetting::ALL {
            let chosen = self.player.get(&setting);
            map.insert(
                setting.name().into(),
                chosen.map_or(Value::Null, PlayerValue::to_json),
            );
        }
        Value::Object(map)
    }

    /// Sets the language (`None`: the system's); the error names `lang`.
    pub fn set_lang(&mut self, tag: Option<&str>) -> Result<(), String> {
        self.lang = tag
            .map(str::trim)
            .filter(|t| !t.is_empty() && *t != "null")
            .map(str::to_string);
        if let Some(tag) = &self.lang {
            self.lang = Some(lang_parse(tag)?);
        }
        Ok(())
    }

    /// Sets the text size; the error names `ui_scale`.
    pub fn set_ui_scale(&mut self, scale: f64) -> Result<(), String> {
        if !(scale.is_finite() && (UI_SCALE_RANGE[0]..=UI_SCALE_RANGE[1]).contains(&scale)) {
            return Err(format!(
                "`ui_scale` is {scale}; it must be from {} to {}",
                UI_SCALE_RANGE[0], UI_SCALE_RANGE[1]
            ));
        }
        self.ui_scale = scale;
        Ok(())
    }

    /// Sets the palette by name; the error names `palette` and the palettes.
    pub fn set_palette(&mut self, name: &str) -> Result<(), String> {
        self.palette = palette_parse(name).map_err(|why| format!("`palette`: {why}"))?;
        Ok(())
    }

    /// Whether the settings are all the defaults (nothing to keep).
    pub fn is_default(&self) -> bool {
        *self == Settings::default()
    }
}

/// A number as JSON writes it: whole without a fraction.
pub(crate) fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn the_file_reads_what_it_names_and_refuses_the_rest_naming_it() {
        let settings = Settings::parse(
            r#"{"gamecraft_settings": 1, "lang": "nl-be", "ui_scale": 1.5, "palette":
               "high_contrast", "reduce_motion": true}"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(settings.lang.as_deref(), Some("nl-BE"));
        assert_eq!(settings.ui_scale, 1.5);
        assert_eq!(settings.palette, Palette::HighContrast);
        assert!(settings.reduce_motion);
        let text = settings.to_text();
        assert!(text.contains("\"gamecraft_settings\": 1"));
        assert!(text.contains("\"lang\": \"nl-BE\""));
        assert!(text.contains("\"ui_scale\": 1.5"));
        assert!(text.contains("\"palette\": \"high_contrast\""));
        assert!(text.contains("\"reduce_motion\": true"));
        assert_eq!(Settings::parse(&text).unwrap(), Some(settings));
        // Defaults left out are defaults; an empty file is nothing.
        let plain = Settings::parse("{\"gamecraft_settings\": 1}")
            .unwrap()
            .unwrap();
        assert_eq!(plain, Settings::default());
        assert_eq!(Settings::parse("  ").unwrap(), None);
        assert_eq!(
            Settings::default().to_text(),
            "{\n  \"gamecraft_settings\": 1\n}\n"
        );
        assert!(Settings::default().is_default());
        for (text, expect) in [
            ("{\"lang\": \"nl_BE\"}", "lang is \"nl_BE\""),
            ("{\"ui_scale\": 3}", "`ui_scale` is 3"),
            ("{\"ui_scale\": \"big\"}", "ui_scale must be a number"),
            ("{\"palette\": \"sepia\"}", "palette must be one of"),
            (
                "{\"reduce_motion\": 1}",
                "reduce_motion must be true or false",
            ),
            ("{\"volume\": 0.5}", "volume is not a setting"),
            ("{\"gamecraft_settings\": 2}", "gamecraft_settings"),
            ("[]", "a settings file is an object"),
            ("{", "not valid JSON"),
        ] {
            let error = Settings::parse(text).unwrap_err();
            assert!(error.contains(expect), "{text}: {error}");
        }
    }

    #[test]
    fn the_command_line_forms_are_read_and_refused() {
        assert_eq!(ui_scale_parse("1.25").unwrap(), 1.25);
        assert_eq!(ui_scale_parse(" 2 ").unwrap(), 2.0);
        for bad in ["0.5", "wide", "nan"] {
            assert!(ui_scale_parse(bad).is_err(), "{bad}");
        }
        assert!(reduce_motion_parse("1").unwrap());
        assert!(!reduce_motion_parse("off").unwrap());
        assert!(reduce_motion_parse("maybe").is_err());
        assert_eq!(lang_parse("nl-be").unwrap(), "nl-BE");
        assert!(lang_parse("dutch language").is_err());
        assert!(lang_parse("nl_BE").is_err());
        assert_eq!(
            palette_parse("deuteranopia").unwrap(),
            Palette::Deuteranopia
        );
        let error = palette_parse("nope").unwrap_err();
        assert!(
            error.contains("the palettes are default, deuteranopia"),
            "{error}"
        );
        let mut settings = Settings::default();
        settings.set_lang(Some("nl-BE")).unwrap();
        settings.set_ui_scale(2.0).unwrap();
        settings.set_palette("tritanopia").unwrap();
        assert!(settings.set_ui_scale(0.1).is_err());
        assert!(
            settings
                .set_palette("nope")
                .unwrap_err()
                .contains("`palette`")
        );
        settings.set_lang(None).unwrap();
        assert_eq!(settings.lang, None);
    }
}
