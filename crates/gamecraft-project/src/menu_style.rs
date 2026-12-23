//! How a menu looks, as data (`docs/design/ui.md`, *A menu's style*; 2026-12-22): the colours
//! of its words, its panel and its buttons in each of their states, its panel's place and
//! images, the size of its title and its words, the sounds its events play and the fade
//! between its screens. A **style** is written inline in a menu or a screen (`"style": {...}`),
//! or in a file of the menus folder that several menus share (`menus/<id>.json` with
//! `gamecraft_menu_style`), named by id (`"style": "spoilbank"`) and layered by id as the menus
//! are. A style file with the id `default` styles every menu that names none, the engine's own
//! too: a game restyles its whole interface with one file.
//!
//! **Nothing of a style refuses a project.** A style is read leniently ([`Style::parse_value`]):
//! a field that is wrong is left out, so the engine's default stands in, and a sentence naming
//! the file and the field says what was wrong ([`Style::problems`]), for `menu.check`,
//! `ui.state` and a picture's `problems`. Every field is optional; what a style leaves out is
//! the engine's default look, so a menu without a style looks exactly as before.
//!
//! The looks are also the vocabulary a loading screen uses: a style says the colours, the
//! panel and the backdrop of any screen the engine draws over a picture.
//!
//! Pure: no files, no pixels.

use crate::hud::Color;
use crate::nearest::closest;
use crate::paths::is_plain_name;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The key of a style file's version: a file of the menus folder with it is a style.
pub const STYLE_KEY: &str = "gamecraft_menu_style";
/// The version of the style format this crate reads.
pub const STYLE_VERSION: u32 = 1;
/// The id of the style every menu without a style of its own takes, when a pack gives it.
pub const DEFAULT_STYLE_ID: &str = "default";
/// Most styles a chain of `extends` goes through (a style that extends itself in a bad file
/// stops there).
pub const MAX_EXTENDS: usize = 8;
/// Most named button looks one style gives (`looks`).
pub const MAX_LOOKS: usize = 16;
/// The events of a menu that can play a sound, by name: a style's `sounds` binds each to a
/// pack's sound event; the engine ships no sound, and binds `ui.<name>` by default, played
/// when the pack has that event (`docs/design/sound.md`).
pub const CUES: [&str; 7] = [
    "click", "hover", "back", "confirm", "error", "open", "notice",
];
/// Longest fade between screens, seconds.
pub const MAX_FADE_S: f64 = 2.0;
/// Longest a notice (a toast) shows, seconds.
pub const MAX_NOTICE_S: f64 = 30.0;

/// The colours of a button in each of its states; what is left out is the engine's.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ButtonLook {
    /// The fill at rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    /// The fill under the pointer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover: Option<Color>,
    /// The fill while the pointer's button is held on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed: Option<Color>,
    /// The ring of the row the keys or the pad have selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<Color>,
    /// The fill of a button that cannot be pressed now (its `enabled` does not hold, or a
    /// command of the menu is running).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<Color>,
    /// The edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge: Option<Color>,
    /// The words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Color>,
    /// The words under the pointer (2026-12-23): dark ones on a light `hover`. `None`: as at
    /// rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_hover: Option<Color>,
    /// The words of the row the keys or the pad have selected. `None`: as at rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_selected: Option<Color>,
    /// The fill of the row the keys or the pad have selected, within its ring. `None`: as at
    /// rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_fill: Option<Color>,
    /// The words of a disabled button.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_disabled: Option<Color>,
    /// The corners' radius, in capitals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// The edge's width, in pixels at 720 lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge_width: Option<f64>,
}

impl ButtonLook {
    /// This look with what it leaves out taken from `base`.
    pub fn over(&self, base: &ButtonLook) -> ButtonLook {
        ButtonLook {
            fill: self.fill.or(base.fill),
            hover: self.hover.or(base.hover),
            pressed: self.pressed.or(base.pressed),
            selected: self.selected.or(base.selected),
            disabled: self.disabled.or(base.disabled),
            edge: self.edge.or(base.edge),
            text: self.text.or(base.text),
            text_hover: self.text_hover.or(base.text_hover),
            text_selected: self.text_selected.or(base.text_selected),
            selected_fill: self.selected_fill.or(base.selected_fill),
            text_disabled: self.text_disabled.or(base.text_disabled),
            radius: self.radius.or(base.radius),
            edge_width: self.edge_width.or(base.edge_width),
        }
    }
}

/// Where the title stands in its band.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// At the left, as the engine's.
    Left,
    /// In the middle.
    Center,
}

/// A menu's look: every field optional, the engine's default where it is left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Style {
    /// The style this one is laid over (its id), when it names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// The words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Color>,
    /// The secondary words: headings, lines of text, a field's label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dim: Option<Color>,
    /// The title's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Color>,
    /// The chosen row, the focus ring and the busy dots.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<Color>,
    /// An error: the refusal and the line under the item that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Color>,
    /// A success: a notice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<Color>,
    /// The panel's fill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<Color>,
    /// The panel's edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_edge: Option<Color>,
    /// What lies over the picture around the panel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<Color>,
    /// The panel's place on the picture, `[x, y, w, h]` as shares of its width and height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_rect: Option<[f64; 4]>,
    /// The panel's corners' radius, in capitals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_radius: Option<f64>,
    /// An image inside the panel, stretched over it under the rows (a path inside `assets/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_image: Option<String>,
    /// An image over the whole picture, under the panel (a path inside `assets/`): the art of
    /// a start screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop_image: Option<String>,
    /// Where the title stands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_align: Option<Align>,
    /// The title's size, in capitals (the engine's: 1.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_size: Option<f64>,
    /// The words' size, as a share of the engine's (0.5 to 2; it multiplies the player's text
    /// size).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_size: Option<f64>,
    /// The fill of the confirm dialog's card (2026-12-23); `None`: the panel's, made opaque,
    /// for a question must be read over the rows it lies on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm_panel: Option<Color>,
    /// The fill of a notice; `None`: the panel's, made opaque.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice_panel: Option<Color>,
    /// Whether a slider and a `choice` of one row are drawn as one row with their name at the
    /// left and their value at the right (2026-12-23); `None`: not, the name is a band over
    /// the value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_rows: Option<bool>,
    /// The selected row's ring, in pixels at 720 lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_width: Option<f64>,
    /// Every button's look.
    pub button: ButtonLook,
    /// Named looks a button chooses with its `look` (`primary`, `danger`), each over
    /// [`Style::button`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub looks: BTreeMap<String, ButtonLook>,
    /// The pack's sound event each event of the menu plays, by [`CUES`] name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sounds: BTreeMap<String, String>,
    /// How long a screen takes to fade in, seconds; 0: no fade. Under reduced motion none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade_s: Option<f64>,
    /// How long a notice shows, seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice_s: Option<f64>,
    /// What was wrong with the style as it was written, as sentences naming the file and the
    /// field; each wrong field was left out (the default stands in).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

/// The engine's fade between screens, seconds.
pub const DEFAULT_FADE_S: f64 = 0.12;
/// The engine's time a notice shows, seconds.
pub const DEFAULT_NOTICE_S: f64 = 2.5;

impl Style {
    /// Whether the style says nothing (no field set, no problem).
    pub fn is_empty(&self) -> bool {
        *self == Style::default()
    }

    /// This style with what it leaves out taken from `base`; the problems of both.
    pub fn over(&self, base: &Style) -> Style {
        let mut looks = base.looks.clone();
        for (name, look) in &self.looks {
            let merged = look.over(base.looks.get(name).unwrap_or(&ButtonLook::default()));
            looks.insert(name.clone(), merged);
        }
        let mut sounds = base.sounds.clone();
        sounds.extend(self.sounds.clone());
        let mut problems = base.problems.clone();
        for p in &self.problems {
            if !problems.contains(p) {
                problems.push(p.clone());
            }
        }
        Style {
            extends: None,
            text: self.text.or(base.text),
            dim: self.dim.or(base.dim),
            title: self.title.or(base.title),
            accent: self.accent.or(base.accent),
            error: self.error.or(base.error),
            success: self.success.or(base.success),
            panel: self.panel.or(base.panel),
            panel_edge: self.panel_edge.or(base.panel_edge),
            backdrop: self.backdrop.or(base.backdrop),
            panel_rect: self.panel_rect.or(base.panel_rect),
            panel_radius: self.panel_radius.or(base.panel_radius),
            panel_image: self
                .panel_image
                .clone()
                .or_else(|| base.panel_image.clone()),
            backdrop_image: self
                .backdrop_image
                .clone()
                .or_else(|| base.backdrop_image.clone()),
            title_align: self.title_align.or(base.title_align),
            title_size: self.title_size.or(base.title_size),
            text_size: self.text_size.or(base.text_size),
            confirm_panel: self.confirm_panel.or(base.confirm_panel),
            notice_panel: self.notice_panel.or(base.notice_panel),
            value_rows: self.value_rows.or(base.value_rows),
            focus_width: self.focus_width.or(base.focus_width),
            button: self.button.over(&base.button),
            looks,
            sounds,
            fade_s: self.fade_s.or(base.fade_s),
            notice_s: self.notice_s.or(base.notice_s),
            problems,
        }
    }

    /// The look of a button that names `look` (`None`: the plain one): the named look over
    /// the style's button look. A name the style does not give is the plain look.
    pub fn button_look(&self, look: Option<&str>) -> ButtonLook {
        match look.and_then(|name| self.looks.get(name)) {
            Some(named) => named.over(&self.button),
            None => self.button.clone(),
        }
    }

    /// The fill of a card or a notice that lies over a menu: `own`, else the panel's colour
    /// made opaque, so its words are read over what is under them. `None`: the engine's panel
    /// (the style gives none, or one that is not there at all).
    pub fn opaque_panel(&self, own: Option<Color>) -> Option<Color> {
        own.or_else(|| {
            self.panel
                .filter(|[_, _, _, a]| *a > 0.0)
                .map(|[r, g, b, _]| [r, g, b, 1.0])
        })
    }

    /// The pack's sound event the menu's event `cue` plays: the style's, else `ui.<cue>`.
    pub fn sound_of(&self, cue: &str) -> String {
        self.sounds
            .get(cue)
            .cloned()
            .unwrap_or_else(|| format!("ui.{cue}"))
    }

    /// The fade between screens, seconds (the engine's when the style says none).
    pub fn fade(&self) -> f64 {
        self.fade_s.unwrap_or(DEFAULT_FADE_S)
    }

    /// How long a notice shows, seconds.
    pub fn notice(&self) -> f64 {
        self.notice_s.unwrap_or(DEFAULT_NOTICE_S)
    }

    /// The images the style draws (paths inside `assets/`), for a host to hand over.
    pub fn images(&self) -> Vec<String> {
        self.backdrop_image
            .iter()
            .chain(self.panel_image.iter())
            .cloned()
            .collect()
    }

    /// Reads a style file's text (`menus/<id>.json` with [`STYLE_KEY`]); `file` names it in
    /// the problems. Never fails: what cannot be read is a problem and the default stands in.
    pub fn parse(text: &str, file: &str) -> Style {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => Style::parse_value(&value, file, ""),
            Err(e) => Style {
                problems: vec![format!(
                    "{file}: not valid JSON: {e}; the engine's look stands in"
                )],
                ..Style::default()
            },
        }
    }

    /// Reads a style from `value`: an object of the fields of a style, or a plain id
    /// (`"spoilbank"`, the same as `{"extends": "spoilbank"}`). `file` and `at` (the field's
    /// path, `style` or `screens[0].style`; empty for a whole file) name what is wrong in
    /// the problems. A style file's own keys (`gamecraft_menu_style`, `id`) are taken.
    pub fn parse_value(value: &Value, file: &str, at: &str) -> Style {
        let mut style = Style::default();
        let mut problem = |field: &str, why: String| {
            let path = if at.is_empty() {
                field.to_string()
            } else if field.is_empty() {
                at.to_string()
            } else {
                format!("{at}.{field}")
            };
            style.problems.push(format!(
                "{file}: {path}: {why}; the engine's default stands in"
            ));
        };
        let map = match value {
            Value::String(id) if is_plain_name(id) => {
                return Style {
                    extends: Some(id.clone()),
                    ..Style::default()
                };
            }
            Value::Object(map) => map,
            other => {
                problem(
                    "",
                    format!(
                        "a style is a style's id like \"spoilbank\" or an object of colours and \
                         sizes, got {}",
                        short(other)
                    ),
                );
                return style;
            }
        };
        let mut out = Style::default();
        let mut problems = Vec::new();
        read_style(map, &mut out, &mut |field, why| problems.push((field, why)));
        for (field, why) in problems {
            problem(&field, why);
        }
        out.problems = style.problems;
        out
    }

    /// The style as JSON: what `ui.state` and `menu.get` answer.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Every field a style object takes, as a sentence lists them.
pub const STYLE_FIELDS: [&str; 21] = [
    "extends",
    "text",
    "dim",
    "title",
    "accent",
    "error",
    "success",
    "panel",
    "panel_edge",
    "backdrop",
    "panel_rect",
    "panel_radius",
    "panel_image",
    "backdrop_image",
    "title_align",
    "title_size",
    "text_size",
    "focus_width",
    "button",
    "looks",
    "sounds",
];
/// The rest of a style object's fields.
const MORE_FIELDS: [&str; 5] = [
    "confirm_panel",
    "notice_panel",
    "value_rows",
    "fade_s",
    "notice_s",
];
/// The fields of a button look.
pub const LOOK_FIELDS: [&str; 13] = [
    "fill",
    "hover",
    "pressed",
    "selected",
    "disabled",
    "edge",
    "text",
    "text_disabled",
    "text_hover",
    "text_selected",
    "selected_fill",
    "radius",
    "edge_width",
];

fn short(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 40 {
        format!("{}...", text.chars().take(40).collect::<String>())
    } else {
        text
    }
}

/// A colour of a style: `[r, g, b]` or `[r, g, b, a]`, each 0 to 1, or `"#rrggbb"` /
/// `"#rrggbbaa"`.
pub fn color_of(value: &Value) -> Result<Color, String> {
    let bad = || {
        format!(
            "a colour is [r, g, b] or [r, g, b, a], each 0 to 1, or \"#rrggbb\" or \
             \"#rrggbbaa\", got {}",
            short(value)
        )
    };
    match value {
        Value::Array(parts) if parts.len() == 3 || parts.len() == 4 => {
            let mut out = [0.0, 0.0, 0.0, 1.0];
            for (slot, part) in out.iter_mut().zip(parts) {
                match part.as_f64() {
                    Some(n) if n.is_finite() && (0.0..=1.0).contains(&n) => *slot = n,
                    _ => return Err(bad()),
                }
            }
            Ok(out)
        }
        Value::String(text) => {
            let hex = text.strip_prefix('#').ok_or_else(bad)?;
            if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad());
            }
            let mut out = [0.0, 0.0, 0.0, 1.0];
            for (i, slot) in out.iter_mut().enumerate().take(hex.len() / 2) {
                let byte = hex
                    .get(i * 2..i * 2 + 2)
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                    .ok_or_else(bad)?;
                *slot = f64::from(byte) / 255.0;
            }
            Ok(out)
        }
        _ => Err(bad()),
    }
}

fn number_in(value: &Value, lo: f64, hi: f64) -> Result<f64, String> {
    match value.as_f64() {
        Some(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(n),
        _ => Err(format!(
            "must be a number from {lo} to {hi}, got {}",
            short(value)
        )),
    }
}

/// An image path inside `assets/`: plain, relative, a PNG or a JPEG.
fn image_of(value: &Value) -> Result<String, String> {
    let bad = || {
        format!(
            "{} is not an image path; it is a PNG or JPEG inside the pack's assets/ folder, \
             written without `assets/`, like \"ui/menu/back.png\"",
            short(value)
        )
    };
    let image = value.as_str().ok_or_else(bad)?;
    let lower = image.to_ascii_lowercase();
    let plain = !image.is_empty()
        && image.len() <= 256
        && !image.starts_with('/')
        && !image.contains('\\')
        && image
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if plain && (lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
        Ok(image.to_string())
    } else {
        Err(bad())
    }
}

fn read_look(
    map: &Map<String, Value>,
    field: &str,
    problem: &mut dyn FnMut(String, String),
) -> ButtonLook {
    let mut look = ButtonLook::default();
    for (key, value) in map {
        let path = format!("{field}.{key}");
        let colour =
            |slot: &mut Option<Color>, problem: &mut dyn FnMut(String, String)| match color_of(
                value,
            ) {
                Ok(c) => *slot = Some(c),
                Err(why) => problem(path.clone(), why),
            };
        match key.as_str() {
            "fill" => colour(&mut look.fill, problem),
            "hover" => colour(&mut look.hover, problem),
            "pressed" => colour(&mut look.pressed, problem),
            "selected" => colour(&mut look.selected, problem),
            "disabled" => colour(&mut look.disabled, problem),
            "edge" => colour(&mut look.edge, problem),
            "text" => colour(&mut look.text, problem),
            "text_disabled" => colour(&mut look.text_disabled, problem),
            "text_hover" => colour(&mut look.text_hover, problem),
            "text_selected" => colour(&mut look.text_selected, problem),
            "selected_fill" => colour(&mut look.selected_fill, problem),
            "radius" => match number_in(value, 0.0, 4.0) {
                Ok(n) => look.radius = Some(n),
                Err(why) => problem(path, why),
            },
            "edge_width" => match number_in(value, 0.0, 8.0) {
                Ok(n) => look.edge_width = Some(n),
                Err(why) => problem(path, why),
            },
            other => problem(
                format!("{field}.{other}"),
                format!(
                    "is not a field of a button's look; the fields are {}{}",
                    LOOK_FIELDS.join(", "),
                    closest(other, LOOK_FIELDS)
                ),
            ),
        }
    }
    look
}

fn read_style(map: &Map<String, Value>, out: &mut Style, problem: &mut dyn FnMut(String, String)) {
    for (key, value) in map {
        let key = key.as_str();
        let mut colour = |slot: &mut Option<Color>| match color_of(value) {
            Ok(c) => *slot = Some(c),
            Err(why) => problem(key.to_string(), why),
        };
        match key {
            // A style file's own keys: its version and its id, read by the menus' reader.
            STYLE_KEY | "id" => {}
            "text" => colour(&mut out.text),
            "dim" => colour(&mut out.dim),
            "title" => colour(&mut out.title),
            "accent" => colour(&mut out.accent),
            "error" => colour(&mut out.error),
            "success" => colour(&mut out.success),
            "panel" => colour(&mut out.panel),
            "panel_edge" => colour(&mut out.panel_edge),
            "backdrop" => colour(&mut out.backdrop),
            "confirm_panel" => colour(&mut out.confirm_panel),
            "notice_panel" => colour(&mut out.notice_panel),
            "value_rows" => match value.as_bool() {
                Some(on) => out.value_rows = Some(on),
                None => problem(
                    key.to_string(),
                    format!("must be true or false, got {}", short(value)),
                ),
            },
            "extends" => match value.as_str() {
                Some(id) if is_plain_name(id) => out.extends = Some(id.to_string()),
                _ => problem(
                    key.to_string(),
                    format!(
                        "must be a style's id like \"spoilbank\", got {}",
                        short(value)
                    ),
                ),
            },
            "panel_rect" => {
                let rect = value.as_array().filter(|a| a.len() == 4).and_then(|a| {
                    let mut r = [0.0; 4];
                    for (slot, v) in r.iter_mut().zip(a) {
                        *slot = v
                            .as_f64()
                            .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))?;
                    }
                    (r[2] >= 0.1
                        && r[3] >= 0.1
                        && r[0] + r[2] <= 1.0 + 1e-9
                        && r[1] + r[3] <= 1.0 + 1e-9)
                        .then_some(r)
                });
                match rect {
                    Some(r) => out.panel_rect = Some(r),
                    None => problem(
                        key.to_string(),
                        format!(
                            "must be [x, y, w, h], shares of the picture from 0 to 1, w and h at \
                             least 0.1 and the panel inside the picture, got {}",
                            short(value)
                        ),
                    ),
                }
            }
            "panel_radius" => match number_in(value, 0.0, 4.0) {
                Ok(n) => out.panel_radius = Some(n),
                Err(why) => problem(key.to_string(), why),
            },
            "panel_image" => match image_of(value) {
                Ok(p) => out.panel_image = Some(p),
                Err(why) => problem(key.to_string(), why),
            },
            "backdrop_image" => match image_of(value) {
                Ok(p) => out.backdrop_image = Some(p),
                Err(why) => problem(key.to_string(), why),
            },
            "title_align" => match value.as_str() {
                Some("left") => out.title_align = Some(Align::Left),
                Some("center") => out.title_align = Some(Align::Center),
                _ => problem(
                    key.to_string(),
                    format!("must be \"left\" or \"center\", got {}", short(value)),
                ),
            },
            "title_size" => match number_in(value, 0.75, 4.0) {
                Ok(n) => out.title_size = Some(n),
                Err(why) => problem(key.to_string(), why),
            },
            "text_size" => match number_in(value, 0.5, 2.0) {
                Ok(n) => out.text_size = Some(n),
                Err(why) => problem(key.to_string(), why),
            },
            "focus_width" => match number_in(value, 0.5, 8.0) {
                Ok(n) => out.focus_width = Some(n),
                Err(why) => problem(key.to_string(), why),
            },
            "fade_s" => match number_in(value, 0.0, MAX_FADE_S) {
                Ok(n) => out.fade_s = Some(n),
                Err(why) => problem(key.to_string(), why),
            },
            "notice_s" => match number_in(value, 0.5, MAX_NOTICE_S) {
                Ok(n) => out.notice_s = Some(n),
                Err(why) => problem(key.to_string(), why),
            },
            "button" => match value.as_object() {
                Some(look) => out.button = read_look(look, "button", problem),
                None => problem(
                    key.to_string(),
                    format!(
                        "must be an object of a button's look ({}), got {}",
                        LOOK_FIELDS.join(", "),
                        short(value)
                    ),
                ),
            },
            "looks" => match value.as_object() {
                Some(looks) => {
                    for (name, look) in looks {
                        let path = format!("looks.{name}");
                        if !is_plain_name(name) {
                            problem(
                                path,
                                "a look's name is a plain name like \"primary\"".into(),
                            );
                            continue;
                        }
                        if out.looks.len() >= MAX_LOOKS {
                            problem(path, format!("a style gives at most {MAX_LOOKS} looks"));
                            continue;
                        }
                        match look.as_object() {
                            Some(map) => {
                                let read = read_look(map, &path, problem);
                                out.looks.insert(name.clone(), read);
                            }
                            None => problem(
                                path,
                                format!(
                                    "must be an object of a button's look, got {}",
                                    short(look)
                                ),
                            ),
                        }
                    }
                }
                None => problem(
                    key.to_string(),
                    format!(
                        "must be an object of named looks, {{\"primary\": {{\"fill\": ...}}}}, got {}",
                        short(value)
                    ),
                ),
            },
            "sounds" => match value.as_object() {
                Some(sounds) => {
                    for (cue, event) in sounds {
                        let path = format!("sounds.{cue}");
                        if !CUES.contains(&cue.as_str()) {
                            problem(
                                path,
                                format!("is not an event of a menu; they are {}", CUES.join(", ")),
                            );
                            continue;
                        }
                        match event.as_str() {
                            Some(name) if sound_name_ok(name) => {
                                out.sounds.insert(cue.clone(), name.to_string());
                            }
                            _ => problem(
                                path,
                                format!(
                                    "must be the name of a sound event of the pack, like \
                                     \"ui.click\", got {}",
                                    short(event)
                                ),
                            ),
                        }
                    }
                }
                None => problem(
                    key.to_string(),
                    format!(
                        "must be an object {{\"click\": \"<sound event>\", ...}}, got {}",
                        short(value)
                    ),
                ),
            },
            other => problem(
                other.to_string(),
                format!(
                    "is not a field of a style; the fields are {}, {}{}",
                    STYLE_FIELDS.join(", "),
                    MORE_FIELDS.join(", "),
                    closest(other, STYLE_FIELDS.into_iter().chain(MORE_FIELDS))
                ),
            ),
        }
    }
}

/// Whether `name` can name a sound event: 1 to 64 ASCII letters, digits, `.`, `-` and `_`.
fn sound_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// A style as a menu's `style` field shows it in JSON (an id stays an id).
pub fn style_json(style: &Style) -> Value {
    match (&style.extends, style.is_empty_but_extends()) {
        (Some(id), true) => json!(id),
        _ => style.to_json(),
    }
}

impl Style {
    /// Whether the style only names another (`"style": "spoilbank"`).
    fn is_empty_but_extends(&self) -> bool {
        Style {
            extends: None,
            ..self.clone()
        }
        .is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn a_style_reads_colours_in_both_spellings_and_its_looks() {
        let style = Style::parse(
            r##"{"gamecraft_menu_style": 1, "id": "sb", "text": "#ffcc00", "panel": [0.1, 0.1, 0.1, 0.9],
                "button": {"fill": "#202020", "radius": 0.2}, "looks": {"danger": {"fill": "#a02020"}},
                "sounds": {"click": "sb.click"}, "fade_s": 0.2, "title_align": "center"}"##,
            "sb/menus/sb.json",
        );
        assert!(style.problems.is_empty(), "{:?}", style.problems);
        assert_eq!(style.text, Some([1.0, 0.8, 0.0, 1.0]));
        assert_eq!(style.panel, Some([0.1, 0.1, 0.1, 0.9]));
        let danger = style.button_look(Some("danger"));
        assert_eq!(danger.fill.map(|c| (c[0] * 255.0).round()), Some(160.0));
        assert_eq!(danger.radius, Some(0.2), "a look is laid over the button's");
        assert_eq!(style.button_look(Some("nope")), style.button);
        assert_eq!(style.sound_of("click"), "sb.click");
        assert_eq!(
            style.sound_of("hover"),
            "ui.hover",
            "the engine's default name"
        );
        assert_eq!(style.fade(), 0.2);
        assert_eq!(style.title_align, Some(Align::Center));
    }

    #[test]
    fn a_wrong_field_is_a_sentence_naming_the_file_and_the_field_and_the_default_stands_in() {
        let style = Style::parse(
            r#"{"text": "red", "panel_rect": [0.5, 0.5, 0.9, 0.9], "button": {"fill": [2, 0, 0], "wobble": 1},
                "sounds": {"boom": "x"}, "fade_s": -1, "colour": [1, 1, 1], "text_size": 1.2}"#,
            "sb/menus/look.json",
        );
        assert_eq!(style.text, None);
        assert_eq!(style.panel_rect, None);
        assert_eq!(style.button.fill, None);
        assert_eq!(style.fade_s, None);
        assert_eq!(style.text_size, Some(1.2), "the good field is kept");
        let all = style.problems.join("\n");
        for needle in [
            "sb/menus/look.json: text:",
            "sb/menus/look.json: panel_rect:",
            "sb/menus/look.json: button.fill:",
            "sb/menus/look.json: button.wobble: is not a field of a button's look",
            "sb/menus/look.json: sounds.boom: is not an event of a menu",
            "sb/menus/look.json: fade_s:",
            "sb/menus/look.json: colour: is not a field of a style",
        ] {
            assert!(all.contains(needle), "{needle} in\n{all}");
        }
        assert!(all.contains("the engine's default stands in"));
        // Not JSON at all: one sentence, and the engine's look.
        let broken = Style::parse("{nope", "sb/menus/look.json");
        assert_eq!(broken.problems.len(), 1);
        assert!(broken.problems[0].starts_with("sb/menus/look.json: not valid JSON"));
        // A value that is neither an id nor an object.
        let odd = Style::parse_value(&json!(3), "sb/menus/start.json", "style");
        assert!(
            odd.problems[0].starts_with("sb/menus/start.json: style: a style is"),
            "{:?}",
            odd.problems
        );
    }

    #[test]
    fn a_style_over_another_keeps_its_own_and_takes_the_rest() {
        let base = Style::parse(
            r##"{"text": "#ffffff", "dim": "#808080", "button": {"fill": "#000000", "edge": "#ffffff"}}"##,
            "a",
        );
        let top = Style::parse(
            r##"{"text": "#ff0000", "button": {"fill": "#00ff00"}}"##,
            "b",
        );
        let both = top.over(&base);
        assert_eq!(both.text, Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(both.dim, base.dim);
        assert_eq!(both.button.fill, Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(both.button.edge, base.button.edge);
        assert!(Style::default().is_empty());
        assert_eq!(
            style_json(&Style::parse_value(&json!("sb"), "f", "style")),
            json!("sb")
        );
    }
}
