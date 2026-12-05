//! The pause menu's data (`docs/design/ui.md`): what the menu shows, worked out without
//! pixels, and the operations a person makes on it ([`PauseOp`]), the commands `ui.open`,
//! `ui.state` and `ui.act` on its screen.
//!
//! The menu is the window's (the session's, as a host holds it): whether it is open is not in
//! the world, the state hash or the journal. Its layout and drawing are the renderer's
//! (`gamecraft_render::pause`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The screen's name: `ui.open`'s `screen`.
pub const SCREEN: &str = "pause";

/// A HUD profile the menu lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileRow {
    /// The profile's id.
    pub id: String,
    /// Its name as a person reads it.
    pub name: String,
    /// The pack it comes from; `None` for the engine's own.
    pub pack: Option<String>,
}

/// An action of the controls list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionRow {
    /// The action's id (`jump`, `fire`).
    pub id: String,
    /// Its label.
    pub label: String,
    /// Its group.
    pub group: String,
    /// What is bound to it, as a person reads it (`W`, `Ctrl+WheelUp`, `MouseLeft`), each
    /// once; empty for an action nothing is bound to.
    pub keys: Vec<String>,
}

/// HUD profiles shown at most, however much room there is: their list is not scrolled.
pub const MAX_PROFILE_ROWS: usize = 5;
/// Languages besides the system's, shown at most: their list is not scrolled either.
pub const MAX_LANGUAGE_ROWS: usize = 5;

/// The languages the menu lists, in the order it shows them: the system's first (`None`),
/// then the chosen one when it would fall off the end, then the others; `rows` at most in
/// all, the system's always.
pub fn languages_shown(
    languages: &[String],
    chosen: Option<&String>,
    rows: usize,
) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = vec![None];
    let mut rest: Vec<String> = languages.to_vec();
    if let Some(chosen) = chosen.filter(|c| rest.contains(c)) {
        rest.retain(|l| l != chosen);
        rest.insert(0, chosen.clone());
    }
    out.extend(rest.into_iter().take(rows.max(1) - 1).map(Some));
    out
}

/// The player's settings as the menu shows them (`docs/design/locale.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsView {
    /// The language the player chose (`nl-BE`); `None`: the system's.
    pub lang: Option<String>,
    /// The language in use: the chosen one, else the system's, else `en`.
    pub lang_in_use: String,
    /// The languages the project's packs and the engine give, as tags, sorted.
    pub languages: Vec<String>,
    /// The size of the HUD, the menus and their text.
    pub ui_scale: f64,
    /// The sizes the menu steps through.
    pub ui_scale_choices: Vec<f64>,
    /// The palette in use, as a setting names it.
    pub palette: String,
    /// The palettes there are, as settings name them.
    pub palettes: Vec<String>,
    /// Whether motion is reduced.
    pub reduce_motion: bool,
}

/// A slider of the menu: the player's own volume of a bus, 0 to 1 (1: as the world mixes it).
/// The player's settings keep it, never the world (`design/sound.md`, *Music and the mixer*).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixRow {
    /// The bus (`master`, `music`, `effects`, `ui`).
    pub bus: String,
    /// Its name as the menu shows it (`Music`).
    pub label: String,
    /// The player's volume, 0 to 1.
    pub volume: f64,
}

/// The buses the menu has a slider for, and the key of each one's name in the language files
/// (`menu.volume.master`: Master, Hoofdvolume, ...), so the menu names them in the language
/// in use (`design/locale.md`).
pub const MIXER: [(&str, &str); 4] = [
    ("master", "menu.volume.master"),
    ("music", "menu.volume.music"),
    ("effects", "menu.volume.effects"),
    ("ui", "menu.volume.ui"),
];

/// What the pause menu shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PauseView {
    /// `"pause"`.
    pub screen: String,
    /// The HUD profiles the world allows, with the one in use among them.
    pub profiles: Vec<ProfileRow>,
    /// The profile in use.
    pub current: String,
    /// The profile a pack makes the default.
    pub default: Option<String>,
    /// Every action of the controls, by group and name.
    pub actions: Vec<ActionRow>,
    /// The action whose key is being pressed, while a rebind is under way.
    pub rebinding: Option<String>,
    /// Why the last change was refused, until one goes through.
    pub refusal: Option<String>,
    /// How far the controls list is scrolled down, in rows.
    pub scroll: u32,
    /// The player's settings, as the menu lists them.
    pub settings: SettingsView,
    /// The engine's own words for the menu, by key of the language files, in the language in
    /// use (`menu.paused`, `palette.deuteranopia`, ...).
    pub texts: BTreeMap<String, String>,
    /// The sliders: the player's own volume of `master`, `music`, `effects` and `ui`, their
    /// names in the language in use.
    #[serde(default)]
    pub mixer: Vec<MixRow>,
}

impl PauseView {
    /// The rows the menu has: Resume, the HUD profiles (at most [`MAX_PROFILE_ROWS`]), the
    /// languages ([`languages_shown`]: the system's and at most [`MAX_LANGUAGE_ROWS`]
    /// others), the three settings, the sliders of the volumes, the controls, the refusal
    /// when there is one, and Quit.
    /// What fits the picture is the renderer's (`docs/design/ui.md`): a bigger text size
    /// leaves room for fewer rows.
    pub fn rows(&self) -> usize {
        let languages = languages_shown(
            &self.settings.languages,
            self.settings.lang.as_ref(),
            1 + MAX_LANGUAGE_ROWS,
        )
        .len();
        1 + self.profiles.len().min(MAX_PROFILE_ROWS)
            + languages
            + 3
            + self.mixer.len()
            + self.actions.len()
            + usize::from(self.refusal.is_some())
            + 1
    }

    /// A word of the menu: `key`'s text in the language in use; the key itself when the
    /// engine has no such word.
    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key).map_or(key, String::as_str)
    }

    /// A word with a placeholder filled: `key`'s text with `{name}` replaced by `value`.
    pub fn text_with(&self, key: &str, name: &str, value: &str) -> String {
        self.text(key).replace(&format!("{{{name}}}"), value)
    }
}

/// What a person asks of the open pause menu: `ui.act`'s `op` on its screen.
#[derive(Clone, Debug, PartialEq)]
pub enum PauseOp {
    /// Close the menu.
    Resume,
    /// Choose a HUD profile: `hud.set`.
    Hud {
        /// The profile's id.
        profile: String,
    },
    /// Choose the language (`ui.setting`'s `lang`); `None`: the system's.
    Language {
        /// The language tag.
        lang: Option<String>,
    },
    /// Choose the size of the text: `ui.setting`'s `ui_scale`.
    TextSize {
        /// The size, 0.75 to 2.
        ui_scale: f64,
    },
    /// Choose the colour palette: `ui.setting`'s `palette`.
    Palette {
        /// The palette, as a setting names it.
        palette: String,
    },
    /// Reduce motion or not: `ui.setting`'s `reduce_motion`.
    ReduceMotion {
        /// Whether motion is reduced.
        on: bool,
    },
    /// Rebind an action: with a `key`, `input.bind` at once; without one, the menu waits for
    /// the next key pressed, which is bound the same way.
    Rebind {
        /// The action's id.
        action: String,
        /// The input to bind (`KeyG`, `MouseLeft`), when given.
        key: Option<String>,
    },
    /// Call the rebind off.
    CancelRebind,
    /// Move the controls list `by` rows down (negative: up); nothing is sent.
    Scroll {
        /// The rows to move the list down by.
        by: i64,
    },
    /// Set the player's own volume of a bus: `audio.player.set`.
    Volume {
        /// The bus.
        bus: String,
        /// 0 to 1.
        volume: f64,
    },
    /// Leave the game: the window closes.
    Quit,
}

impl PauseOp {
    /// The ops, as `ui.act` names them.
    pub const OPS: [&'static str; 11] = [
        "resume",
        "hud",
        "language",
        "text_size",
        "palette",
        "reduce_motion",
        "rebind",
        "cancel_rebind",
        "scroll",
        "volume",
        "quit",
    ];

    /// The operation as the parameters of `ui.act` (what [`PauseOp::from_params`] reads).
    pub fn to_value(&self) -> Value {
        match self {
            PauseOp::Resume => serde_json::json!({"op": "resume"}),
            PauseOp::Hud { profile } => serde_json::json!({"op": "hud", "profile": profile}),
            PauseOp::Language { lang } => serde_json::json!({"op": "language", "lang": lang}),
            PauseOp::TextSize { ui_scale } => {
                serde_json::json!({"op": "text_size", "ui_scale": ui_scale})
            }
            PauseOp::Palette { palette } => {
                serde_json::json!({"op": "palette", "palette": palette})
            }
            PauseOp::ReduceMotion { on } => {
                serde_json::json!({"op": "reduce_motion", "on": on})
            }
            PauseOp::Rebind { action, key } => {
                serde_json::json!({"op": "rebind", "action": action, "key": key})
            }
            PauseOp::CancelRebind => serde_json::json!({"op": "cancel_rebind"}),
            PauseOp::Scroll { by } => serde_json::json!({"op": "scroll", "by": by}),
            PauseOp::Volume { bus, volume } => {
                serde_json::json!({"op": "volume", "bus": bus, "volume": volume})
            }
            PauseOp::Quit => serde_json::json!({"op": "quit"}),
        }
    }

    /// Reads an operation of `ui.act` on the pause screen: `{op, profile?, action?, key?, by?}`;
    /// errors name the field.
    pub fn from_params(map: &Map<String, Value>) -> Result<PauseOp, String> {
        let op = map.get("op").and_then(Value::as_str).ok_or(format!(
            "`op` is missing; on the pause screen it is {}",
            Self::OPS.join(", ")
        ))?;
        let text = |key: &str| -> Result<String, String> {
            map.get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| format!("`{key}` is needed for the op {op:?}"))
        };
        match op {
            "resume" => Ok(PauseOp::Resume),
            "hud" => Ok(PauseOp::Hud {
                profile: text("profile")?,
            }),
            "language" => {
                let lang = match map.get("lang") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(tag)) if crate::locale::is_language_tag(tag) => {
                        Some(crate::locale::canonical_tag(tag))
                    }
                    Some(other) => {
                        return Err(format!(
                            "`lang` is {other}; it is a language tag, like \"nl-BE\", or null for \
                             the system's"
                        ));
                    }
                };
                Ok(PauseOp::Language { lang })
            }
            "text_size" => {
                let ui_scale = map
                    .get("ui_scale")
                    .and_then(Value::as_f64)
                    .filter(|s| {
                        s.is_finite()
                            && (crate::UI_SCALE_RANGE[0]..=crate::UI_SCALE_RANGE[1]).contains(s)
                    })
                    .ok_or_else(|| {
                        format!(
                            "`ui_scale` must be a number from {} to {}",
                            crate::UI_SCALE_RANGE[0],
                            crate::UI_SCALE_RANGE[1]
                        )
                    })?;
                Ok(PauseOp::TextSize { ui_scale })
            }
            "palette" => {
                let palette = text("palette")?;
                if crate::Palette::parse(&palette).is_none() {
                    return Err(format!(
                        "`palette` is {palette:?}; the palettes are {}",
                        crate::PALETTE_NAMES.join(", ")
                    ));
                }
                Ok(PauseOp::Palette { palette })
            }
            "reduce_motion" => {
                let on = map
                    .get("on")
                    .and_then(Value::as_bool)
                    .ok_or("`on` (true or false) is needed for the op \"reduce_motion\"")?;
                Ok(PauseOp::ReduceMotion { on })
            }
            "rebind" => {
                let key = match map.get("key") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(key)) if !key.trim().is_empty() => Some(key.clone()),
                    Some(_) => {
                        return Err(
                            "`key` must be an input's name, as input.bind takes it".to_string()
                        );
                    }
                };
                Ok(PauseOp::Rebind {
                    action: text("action")?,
                    key,
                })
            }
            "cancel_rebind" => Ok(PauseOp::CancelRebind),
            "scroll" => {
                let by = map
                    .get("by")
                    .and_then(Value::as_i64)
                    .ok_or("`by` (the rows to scroll down by, a whole number; negative to scroll up) is needed for scroll")?;
                Ok(PauseOp::Scroll { by })
            }
            "volume" => {
                let bus = text("bus")?;
                let volume = map
                    .get("volume")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    .ok_or("`volume` (0 to 1) is needed for the op volume")?;
                Ok(PauseOp::Volume { bus, volume })
            }
            "quit" => Ok(PauseOp::Quit),
            other => Err(format!(
                "`op` is {:?}; on the pause screen it is {}",
                other.chars().take(40).collect::<String>(),
                Self::OPS.join(", ")
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    #[test]
    fn every_op_reads_its_fields_and_a_bad_one_names_it() {
        let read = |v: Value| PauseOp::from_params(v.as_object().unwrap());
        assert_eq!(read(json!({"op": "resume"})), Ok(PauseOp::Resume));
        assert_eq!(read(json!({"op": "quit"})), Ok(PauseOp::Quit));
        assert_eq!(
            read(json!({"op": "hud", "profile": "builtin"})),
            Ok(PauseOp::Hud {
                profile: "builtin".into()
            })
        );
        assert_eq!(
            read(json!({"op": "rebind", "action": "fire", "key": "KeyG"})),
            Ok(PauseOp::Rebind {
                action: "fire".into(),
                key: Some("KeyG".into())
            })
        );
        assert_eq!(
            read(json!({"op": "rebind", "action": "fire", "key": null})),
            Ok(PauseOp::Rebind {
                action: "fire".into(),
                key: None
            })
        );
        assert_eq!(
            read(json!({"op": "scroll", "by": -3})),
            Ok(PauseOp::Scroll { by: -3 })
        );
        assert_eq!(
            read(json!({"op": "language", "lang": "nl-be"})),
            Ok(PauseOp::Language {
                lang: Some("nl-BE".into())
            })
        );
        assert_eq!(
            read(json!({"op": "language", "lang": null})),
            Ok(PauseOp::Language { lang: None })
        );
        assert_eq!(
            read(json!({"op": "text_size", "ui_scale": 1.5})),
            Ok(PauseOp::TextSize { ui_scale: 1.5 })
        );
        assert_eq!(
            read(json!({"op": "palette", "palette": "tritanopia"})),
            Ok(PauseOp::Palette {
                palette: "tritanopia".into()
            })
        );
        assert_eq!(
            read(json!({"op": "reduce_motion", "on": true})),
            Ok(PauseOp::ReduceMotion { on: true })
        );
        assert_eq!(PauseOp::OPS.len(), 11);
        assert_eq!(
            read(json!({"op": "volume", "bus": "music", "volume": 0.5})),
            Ok(PauseOp::Volume {
                bus: "music".into(),
                volume: 0.5
            })
        );
        for (params, field) in [
            (json!({}), "op"),
            (json!({"op": "nope"}), "op"),
            (json!({"op": "hud"}), "profile"),
            (json!({"op": "language", "lang": "dutch language"}), "lang"),
            (json!({"op": "text_size", "ui_scale": 3}), "ui_scale"),
            (json!({"op": "palette", "palette": "sepia"}), "palette"),
            (json!({"op": "reduce_motion"}), "on"),
            (json!({"op": "rebind"}), "action"),
            (json!({"op": "rebind", "action": "fire", "key": 3}), "key"),
            (json!({"op": "scroll"}), "by"),
            (json!({"op": "volume", "volume": 0.5}), "bus"),
            (json!({"op": "volume", "bus": "music"}), "volume"),
            (
                json!({"op": "volume", "bus": "music", "volume": 1.5}),
                "volume",
            ),
        ] {
            let error = read(params).unwrap_err();
            assert!(error.contains(&format!("`{field}`")), "{error}");
        }
    }
}
