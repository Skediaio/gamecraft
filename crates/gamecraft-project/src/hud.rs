//! HUD profiles: the heads-up display as data (`docs/design/hud.md`).
//!
//! A profile is a file `hud/<id>.json` of a pack, named in `pack.json`'s `hud.profiles`: a list
//! of widgets (text, icon, bar, compass tape, interact prompt, marker, screen effect), each
//! anchored to the frame, bound to a value of the player character's state by name
//! ([`BINDINGS`]) and drawn only while its `when` holds. A later pack replaces a profile of the
//! same id ([`HudCatalog`]). Without any profile a window draws [`builtin`].
//!
//! The files are hostile input: every field is checked, and an error names the file, the widget
//! and the field, with the valid values ([`Profile::parse`]). What a profile shows for a set of
//! bound values is worked out here too, without pixels ([`evaluate`]): `hud.state` of the
//! engine reports it and the renderer draws it, so a window and a headless picture agree.
//! Words are a pack's own or a **key** of the language files with its arguments ([`Words`],
//! `docs/design/locale.md`): what a widget shows is resolved in the language in use through
//! a [`Translate`]. A colour may name its **role** beside its raw colour, which a colour
//! palette remaps (`crate::palette`).
//!
//! A widget may also bind a **world variable** (`var.score`: a number, a boolean or a text of
//! `vars`, null when there is none), so a pack's scripts put their own numbers and words on the
//! screen with no second store; and a `notices` widget shows the **notices** a script, a trigger
//! or a game master showed ([`Notice`], the engine's `message.show`), in show order.
//!
//! Pure: no files, no clock.

use crate::ProjectError;
use crate::locale::{self, Translate};
use crate::palette::Role;
use crate::paths::is_plain_name;
use gamecraft_world::CompareOp;
use gamecraft_world::format::Format;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The key of a profile file's version.
pub const HUD_KEY: &str = "gamecraft_hud";
/// The version of the profile format this crate reads.
pub const HUD_VERSION: u32 = 1;
/// The profile format: its version key and the version this engine reads. Every file written
/// is version 1; a file without the key is version 1 too.
pub const HUD_FORMAT: Format = Format {
    kind: "a HUD profile",
    key: HUD_KEY,
    current: HUD_VERSION,
    steps: &[],
};
/// The id of the built-in profile, which reproduces the window's own HUD.
pub const BUILTIN_ID: &str = "builtin";
/// Most profiles one pack declares.
pub const MAX_PROFILES: usize = 16;
/// Most widgets in one profile.
pub const MAX_WIDGETS: usize = 64;
/// Largest profile file, bytes.
pub const MAX_PROFILE_BYTES: usize = 256 * 1024;
/// Most bands of a text widget.
pub const MAX_BANDS: usize = 16;
/// Most images of an icon widget.
pub const MAX_IMAGES: usize = 32;
/// Most points of a curve.
pub const MAX_CURVE_POINTS: usize = 16;
/// Longest `format`, `key_action` or band word, in characters.
pub const MAX_TEXT_CHARS: usize = 128;
/// Deepest nesting of `all` and `any` in a `when`.
pub const MAX_WHEN_DEPTH: usize = 4;
/// Most decimals a `{N}` of a `format` shows.
pub const MAX_DECIMALS: usize = 6;
/// Largest offset or size of a widget, shares of the frame's height.
pub const MAX_SHARE: f64 = 2.0;
/// Most lines a `notices` widget draws.
pub const MAX_NOTICE_LINES: usize = 8;
/// Lines a `notices` widget draws when its file gives none.
pub const DEFAULT_NOTICE_LINES: usize = 4;
/// Largest `fade_s` of a `notices` widget, seconds.
pub const MAX_FADE_S: f64 = 60.0;
/// Over how many seconds a notice fades out before it goes, when its file gives no `fade_s`.
pub const DEFAULT_FADE_S: f64 = 0.5;
/// What kind of value a binding gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindKind {
    /// A string.
    Text,
    /// A number.
    Number,
    /// A boolean.
    Bool,
    /// A number, a boolean or a text, known only when it is read: a world variable's
    /// (`var.<name>`). Every kind of widget takes it; one that wants a number is not drawn
    /// while the variable holds another kind.
    Any,
    /// A list of points in the world, each `[x, y, z]` in metres: where something would go.
    /// Only an `arc` widget reads one.
    Points,
}

impl BindKind {
    /// The kind as an error says it.
    pub fn name(self) -> &'static str {
        match self {
            BindKind::Text => "text",
            BindKind::Number => "a number",
            BindKind::Bool => "true or false",
            BindKind::Any => "a number, true or false, or text",
            BindKind::Points => "a list of points",
        }
    }
}

/// Every binding of the player character's state by name, read-only, with what its value is;
/// a variable of the world is bound by its name besides them ([`VAR_BINDING`]). A binding
/// whose mechanism does not exist reads `null` and a widget bound to it is not drawn
/// (`docs/design/hud.md`, *Bindings*).
pub const BINDINGS: &[(&str, BindKind)] = &[
    ("weapon.name", BindKind::Text),
    ("weapon.mode", BindKind::Text),
    ("weapon.magazine.rounds", BindKind::Number),
    ("weapon.magazine.capacity", BindKind::Number),
    ("weapon.magazine.share", BindKind::Number),
    ("weapon.magazine.round_top", BindKind::Text),
    ("weapon.chambered", BindKind::Text),
    ("weapon.reloading", BindKind::Bool),
    ("weapon.switching", BindKind::Bool),
    ("weapon.checking", BindKind::Bool),
    ("weapon.recent", BindKind::Bool),
    ("weapon.pouch.full", BindKind::Number),
    ("weapon.pouch.partly", BindKind::Number),
    ("stance", BindKind::Text),
    ("health.share", BindKind::Number),
    ("health.down", BindKind::Bool),
    ("health.dead", BindKind::Bool),
    ("health.down_dies_in_s", BindKind::Number),
    ("health.bleeding", BindKind::Number),
    ("heading_deg", BindKind::Number),
    ("load.counted_kg", BindKind::Number),
    ("interact.prompt", BindKind::Text),
    ("hit.marker_s", BindKind::Number),
    ("damage.flash_s", BindKind::Number),
    ("death.killer", BindKind::Text),
    ("death.killer_m", BindKind::Number),
    ("death.s", BindKind::Number),
    // The breath of a diver (`docs/design/water.md`, *Diving and breath*): the share of its
    // breath it has left and how many seconds, whether its eye is under the surface and how
    // deep. `null` while it keeps no breath: out of the water and whole.
    ("breath.share", BindKind::Number),
    ("breath.left_s", BindKind::Number),
    ("breath.under", BindKind::Bool),
    ("breath.eye_depth_m", BindKind::Number),
    ("held.item", BindKind::Text),
    ("held.view", BindKind::Text),
    // What the character holds in its hands, as a rigid body (`docs/design/physics.md`, *Pick
    // up and throw*): the body's name, how far a throw is charged, and where the body would go
    // if it left now. `null` while it holds nothing.
    ("held.body", BindKind::Text),
    ("throw.charge", BindKind::Number),
    ("throw.arc", BindKind::Points),
    // The vehicle a character is seated in (`vehicle.enter`, `docs/design/vehicle-dynamics.md`):
    // its dashboard. `null` on foot and for a vehicle without a drivetrain's gear and speed.
    ("vehicle.speed_mps", BindKind::Number),
    ("vehicle.speed_kmh", BindKind::Number),
    ("vehicle.gear", BindKind::Number),
    ("vehicle.engine_rpm", BindKind::Number),
    // The wounds of the character (`docs/design/ballistics.md`, *Treatment by one key*): the
    // zones that bleed now, the worst of them (the zone that bleeds most now, whatever is
    // carried; a treatment by default goes on the worst zone where something carried has
    // work, which may be another) and whether a dressing is on it, and how many bleeding
    // zones have nothing on. The numbers are `sim.state`'s `wounds`. `wounds.worst*` read
    // `null` while no zone bleeds.
    ("wounds.count", BindKind::Number),
    ("wounds.untreated", BindKind::Number),
    ("wounds.worst", BindKind::Text),
    ("wounds.worst_ml_per_min", BindKind::Number),
    ("wounds.worst_dressed", BindKind::Bool),
    // What the character has lost to its wounds so far, mL (`sim.state`'s `blood_lost_ml`);
    // 0 while it does not bleed.
    ("wounds.blood_lost_ml", BindKind::Number),
    // The treatment the character applies itself (`sim.state`'s `applying`) and the one
    // applied to it (`treating`): what, where, how far (0 to 1), the seconds until it is done,
    // and for whom (`target`: the one treated, the character itself for self-aid) or by whom
    // (`by`: the treater). `null` while none runs, and then a widget bound to one is not drawn.
    ("applying.kind", BindKind::Text),
    ("applying.zone", BindKind::Text),
    ("applying.progress", BindKind::Number),
    ("applying.left_s", BindKind::Number),
    ("applying.target", BindKind::Text),
    ("treating.kind", BindKind::Text),
    ("treating.zone", BindKind::Text),
    ("treating.progress", BindKind::Number),
    ("treating.left_s", BindKind::Number),
    ("treating.by", BindKind::Text),
];

/// The prefix of a binding that reads a variable of the world: `var.<name>`, the variable
/// `<name>` of the running world (the document's when it does not play): a number, a boolean
/// or a text; one that is not there reads `null` (`docs/design/hud.md`, *Bindings*).
pub const VAR_BINDING: &str = "var.";

/// The variable a binding to a world variable names (`var.score` gives `score`), `None` for
/// another binding or for a `var.` followed by no variable: the name is at most
/// [`gamecraft_world::limits::MAX_NAME_CHARS`] characters with at least one that is not a
/// space, as the world names its variables.
pub fn is_var_binding(name: &str) -> Option<&str> {
    let variable = name.strip_prefix(VAR_BINDING)?;
    (variable.chars().count() <= gamecraft_world::limits::MAX_NAME_CHARS
        && !variable.trim().is_empty())
    .then_some(variable)
}

/// The prefix of a binding that reads a record of the player's runs beside the world
/// (`record.set`, `docs/design/records.md`): `record.<name>`; one that is not there reads
/// `null`, as a variable's does (since 2026-12-07).
pub const RECORD_BINDING: &str = "record.";

/// The record a binding to a record names (`record.best_s` gives `best_s`), `None` for
/// another binding or for a `record.` followed by no name; the name is at most
/// [`gamecraft_world::limits::MAX_NAME_CHARS`] characters with at least one that is not a
/// space, as a variable's.
pub fn is_record_binding(name: &str) -> Option<&str> {
    let record = name.strip_prefix(RECORD_BINDING)?;
    (record.chars().count() <= gamecraft_world::limits::MAX_NAME_CHARS && !record.trim().is_empty())
        .then_some(record)
}

/// The kind of the binding `name`: one of [`BINDINGS`], or [`BindKind::Any`] for a world
/// variable (`var.<name>`, [`is_var_binding`]) or a record (`record.<name>`,
/// [`is_record_binding`]); `None` for no such binding.
pub fn binding_kind(name: &str) -> Option<BindKind> {
    if let Some((_, kind)) = BINDINGS.iter().find(|(known, _)| *known == name) {
        return Some(*kind);
    }
    if is_var_binding(name).is_some() || is_record_binding(name).is_some() {
        return Some(BindKind::Any);
    }
    // A loading screen's values (`crate::loading`): `null` on the HUD, so never drawn there.
    crate::loading::binding_kind(name)
}

/// The names of the bindings, as an error lists them: those of the kinds `of` (every one
/// without `of`), then `var.<name>` (a variable is of any kind, so wherever a binding is read).
fn binding_names(of: Option<&[BindKind]>) -> String {
    let mut names: Vec<&str> = BINDINGS
        .iter()
        .filter(|(_, kind)| of.is_none_or(|kinds| kinds.contains(kind)))
        .map(|(name, _)| *name)
        .collect();
    names.push(VAR_BINDING_FORM);
    names.push(RECORD_BINDING_FORM);
    names.push(LOADING_BINDING_FORM);
    names.join(", ")
}

/// How an error writes a binding to a world variable.
const VAR_BINDING_FORM: &str = "var.<name> for a world variable (var.score)";

/// How an error writes the bindings of a loading screen.
const LOADING_BINDING_FORM: &str = "loading.<value> on a loading screen (loading.fraction, \
     loading.stage, loading.count, loading.title, loading.tip; docs/design/hud.md)";

/// How an error writes a binding to a record of the player's runs.
const RECORD_BINDING_FORM: &str = "record.<name> for a record of the player (record.best_s)";

/// Whether `name` is a binding, one of [`BINDINGS`] or a world variable's; the error names
/// `path` and says what a binding is.
fn check_binding(at: &Where<'_>, path: &str, name: &str) -> Result<(), ProjectError> {
    for (prefix, what, form) in [
        (VAR_BINDING, "variable", VAR_BINDING_FORM),
        (RECORD_BINDING, "record", RECORD_BINDING_FORM),
    ] {
        if let Some(named) = name.strip_prefix(prefix) {
            if named.chars().count() > gamecraft_world::limits::MAX_NAME_CHARS {
                return Err(at.fail(
                    path,
                    format!(
                        "is longer than {} characters: the name of a {what} at most that many",
                        gamecraft_world::limits::MAX_NAME_CHARS
                    ),
                ));
            }
            if named.trim().is_empty() {
                return Err(at.fail(
                    path,
                    format!(
                        "`{prefix}{named}` names no {what}; it is {form}, a name of at least one \
                         character other than a space"
                    ),
                ));
            }
            return Ok(());
        }
    }
    if binding_kind(name).is_some() {
        return Ok(());
    }
    Err(at.fail(
        path,
        format!(
            "{name:?} is not a binding; the bindings are {}",
            binding_names(None)
        ),
    ))
}

/// The words of a text: as a pack writes them, or by key.
#[derive(Clone, Debug, PartialEq)]
pub enum Words {
    /// As written: for a text widget's `format`, the widget's own mini-language ([`apply_format`]).
    Literal(String),
    /// A key of the language files with its arguments (`docs/design/locale.md`): each a
    /// literal, or `{"bind": name}` for the value of a binding. The widget's own bound value
    /// is always the argument `value`.
    Key {
        /// The key, as a language file names it (`hud.magazine.full`).
        key: String,
        /// The arguments by placeholder name.
        args: BTreeMap<String, Arg>,
    },
}

/// An argument of a keyed text.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// A value as written.
    Literal(Value),
    /// The value of a binding of the widget's character (`{"bind": "death.killer"}`).
    Bind(String),
}

impl Words {
    /// The key, for a keyed text.
    pub fn key(&self) -> Option<&str> {
        match self {
            Words::Literal(_) => None,
            Words::Key { key, .. } => Some(key),
        }
    }

    /// The words as a profile file gives them.
    pub fn to_value(&self) -> Value {
        match self {
            Words::Literal(text) => Value::String(text.clone()),
            Words::Key { key, args } => {
                let mut map = Map::new();
                map.insert("key".into(), Value::String(key.clone()));
                if !args.is_empty() {
                    let mut given = Map::new();
                    for (name, arg) in args {
                        given.insert(
                            name.clone(),
                            match arg {
                                Arg::Literal(v) => v.clone(),
                                Arg::Bind(bind) => json!({"bind": bind}),
                            },
                        );
                    }
                    map.insert("args".into(), Value::Object(given));
                }
                Value::Object(map)
            }
        }
    }

    /// Reads words from a file: text as it is, or `{"key": "...", "args": {...}}` where each
    /// argument is a scalar or `{"bind": "<binding>"}`. The error names `path`.
    pub(crate) fn parse(at: &Where<'_>, path: &str, value: &Value) -> Result<Words, ProjectError> {
        match value {
            Value::String(text) => {
                short_text(at, path, value)?;
                Ok(Words::Literal(text.clone()))
            }
            Value::Object(map) => {
                if let Some(unknown) = map.keys().find(|k| *k != "key" && *k != "args") {
                    return Err(at.fail(
                        &format!("{path}.{unknown}"),
                        "is not a field of a text by key; the fields are key and args",
                    ));
                }
                let key = match map.get("key").and_then(Value::as_str) {
                    Some(key) if locale::is_key(key) => key.to_string(),
                    Some(key) => {
                        return Err(at.fail(
                            &format!("{path}.key"),
                            format!(
                                "{key:?} is not a plain key: 1 to {} ASCII letters, digits,                                  `.`, `_`, `-` and `:`",
                                locale::MAX_KEY_CHARS
                            ),
                        ));
                    }
                    None => {
                        return Err(at.fail(
                            path,
                            "is an object without a `key`; it is {\"key\": \"hud.dead\", \"args\": \"{...}\"}",
                        ));
                    }
                };
                let mut args = BTreeMap::new();
                if let Some(given) = map.get("args").filter(|v| !v.is_null()) {
                    let Value::Object(given) = given else {
                        return Err(at.fail(
                            &format!("{path}.args"),
                            format!(
                                "must be an object from a placeholder's name to its value, got {}",
                                shown(given)
                            ),
                        ));
                    };
                    if given.len() > locale::MAX_ARGS {
                        return Err(at.fail(
                            &format!("{path}.args"),
                            format!("names more than {} arguments", locale::MAX_ARGS),
                        ));
                    }
                    for (name, v) in given {
                        let at_path = format!("{path}.args.{name}");
                        if !locale::is_placeholder_name(name) {
                            return Err(at.fail(
                                &at_path,
                                format!(
                                    "{name:?} is not a placeholder's name; it is 1 to {} ASCII \
                                     letters, digits and `_`",
                                    locale::MAX_NAME_CHARS
                                ),
                            ));
                        }
                        let arg = match v {
                            Value::Object(bind) if bind.len() == 1 => {
                                let bind =
                                    bind.get("bind").and_then(Value::as_str).ok_or_else(|| {
                                        at.fail(
                                            &at_path,
                                            "is an object; an argument is a value or {\"bind\": \
                                             \"<binding>\"}",
                                        )
                                    })?;
                                if binding_kind(bind).is_none() {
                                    return Err(at.fail(
                                        &at_path,
                                        format!(
                                            "binds {bind:?}, which is not a binding; the bindings \
                                             are {}",
                                            binding_names(None)
                                        ),
                                    ));
                                }
                                Arg::Bind(bind.to_string())
                            }
                            Value::Object(_) => {
                                return Err(at.fail(
                                    &at_path,
                                    "is an object; an argument is a value or {\"bind\": \"<binding>\"}",
                                ));
                            }
                            other => Arg::Literal(other.clone()),
                        };
                        args.insert(name.clone(), arg);
                    }
                }
                Ok(Words::Key { key, args })
            }
            _ => Err(at.fail(
                path,
                format!(
                    "must be text or {{\"key\": \"...\", \"args\": {{...}}}}, got {}",
                    shown(value)
                ),
            )),
        }
    }

    /// The words in the language `texts` gives: a literal as it is (a text widget's `format`
    /// is not expanded here: [`apply_format`] does that); a key with its arguments, where
    /// `value` is the bound value (`{value}`) and `lookup` a binding's.
    pub fn resolve(
        &self,
        value: &Value,
        lookup: &dyn Fn(&str) -> Value,
        texts: &dyn Translate,
    ) -> String {
        match self {
            Words::Literal(text) => text.clone(),
            Words::Key { key, args } => {
                let mut given: Vec<(&str, Value)> = vec![("value", value.clone())];
                for (name, arg) in args {
                    let v = match arg {
                        Arg::Literal(v) => v.clone(),
                        Arg::Bind(bind) => lookup(bind),
                    };
                    if name != "value" {
                        given.push((name.as_str(), v));
                    }
                }
                texts.text(key, &given)
            }
        }
    }

    /// The keys the words name, if any.
    pub(crate) fn keys(&self, out: &mut BTreeSet<String>) {
        if let Words::Key { key, .. } = self {
            out.insert(key.clone());
        }
    }
}

/// Where a widget sits on the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Anchor {
    /// The top left corner.
    TopLeft,
    /// The middle of the top edge.
    Top,
    /// The top right corner.
    TopRight,
    /// The middle of the left edge.
    Left,
    /// The centre of the frame.
    Center,
    /// The middle of the right edge.
    Right,
    /// The bottom left corner.
    BottomLeft,
    /// The middle of the bottom edge.
    Bottom,
    /// The bottom right corner.
    BottomRight,
}

impl Anchor {
    /// Every anchor, as a file names them.
    pub const NAMES: [&'static str; 9] = [
        "top_left",
        "top",
        "top_right",
        "left",
        "center",
        "right",
        "bottom_left",
        "bottom",
        "bottom_right",
    ];

    /// The anchor of a name.
    pub fn parse(name: &str) -> Option<Anchor> {
        Some(match name {
            "top_left" => Anchor::TopLeft,
            "top" => Anchor::Top,
            "top_right" => Anchor::TopRight,
            "left" => Anchor::Left,
            "center" => Anchor::Center,
            "right" => Anchor::Right,
            "bottom_left" => Anchor::BottomLeft,
            "bottom" => Anchor::Bottom,
            "bottom_right" => Anchor::BottomRight,
            _ => return None,
        })
    }

    /// The anchor's name.
    pub fn name(self) -> &'static str {
        match self {
            Anchor::TopLeft => "top_left",
            Anchor::Top => "top",
            Anchor::TopRight => "top_right",
            Anchor::Left => "left",
            Anchor::Center => "center",
            Anchor::Right => "right",
            Anchor::BottomLeft => "bottom_left",
            Anchor::Bottom => "bottom",
            Anchor::BottomRight => "bottom_right",
        }
    }

    /// Where the anchor is on the frame: 0 to 1 across and down.
    pub fn point(self) -> [f64; 2] {
        let x = match self {
            Anchor::TopLeft | Anchor::Left | Anchor::BottomLeft => 0.0,
            Anchor::Top | Anchor::Center | Anchor::Bottom => 0.5,
            Anchor::TopRight | Anchor::Right | Anchor::BottomRight => 1.0,
        };
        let y = match self {
            Anchor::TopLeft | Anchor::Top | Anchor::TopRight => 0.0,
            Anchor::Left | Anchor::Center | Anchor::Right => 0.5,
            Anchor::BottomLeft | Anchor::Bottom | Anchor::BottomRight => 1.0,
        };
        [x, y]
    }
}

/// Which camera a widget is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViewKind {
    /// Through the character's eyes.
    First,
    /// Behind and above the character.
    Third,
}

impl ViewKind {
    /// The names of a file's `views`.
    pub const NAMES: [&'static str; 2] = ["first", "third"];

    /// The view of a name (`first`, `third`; also `first_person` and `third_person`).
    pub fn parse(name: &str) -> Option<ViewKind> {
        match name {
            "first" | "first_person" => Some(ViewKind::First),
            "third" | "third_person" => Some(ViewKind::Third),
            _ => None,
        }
    }

    /// The view's name.
    pub fn name(self) -> &'static str {
        match self {
            ViewKind::First => "first",
            ViewKind::Third => "third",
        }
    }
}

/// What a screen effect does to the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The edges darkened or tinted.
    Vignette,
    /// A tint over the whole frame.
    Veil,
    /// The colour drawn out of the frame (drawn as a grey veil, an approximation).
    Desaturate,
    /// The frame softened (drawn as a haze and a soft edge, an approximation).
    Blur,
    /// A bright tint over the whole frame that fades.
    Flash,
}

impl Effect {
    /// Every effect, as a file names them.
    pub const NAMES: [&'static str; 5] = ["vignette", "veil", "desaturate", "blur", "flash"];

    /// The effect of a name.
    pub fn parse(name: &str) -> Option<Effect> {
        Some(match name {
            "vignette" => Effect::Vignette,
            "veil" => Effect::Veil,
            "desaturate" => Effect::Desaturate,
            "blur" => Effect::Blur,
            "flash" => Effect::Flash,
            _ => return None,
        })
    }

    /// The effect's name.
    pub fn name(self) -> &'static str {
        match self {
            Effect::Vignette => "vignette",
            Effect::Veil => "veil",
            Effect::Desaturate => "desaturate",
            Effect::Blur => "blur",
            Effect::Flash => "flash",
        }
    }
}

/// A colour: red, green, blue and alpha, each 0 to 1, as written (sRGB).
pub type Color = [f64; 4];

/// The colour of a widget that names none: a light grey.
pub const DEFAULT_COLOR: Color = [0.88, 0.88, 0.84, 0.95];
/// The colour behind a bar that names none.
pub const DEFAULT_BACK_COLOR: Color = [0.0, 0.0, 0.0, 0.45];

/// One band of a text widget: the word of every value that reaches `threshold`.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    /// The lowest value the band holds.
    pub threshold: f64,
    /// The words shown: the pack's own or by key (the bound value is `{value}`).
    pub text: Words,
}

/// A condition over bindings, in the scenarios' syntax with `bind` for `var`: `{bind, op,
/// value}`, `{all: [...]}` or `{any: [...]}`.
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// `{bind, op, value}`.
    Compare {
        /// The binding's name.
        bind: String,
        /// The operator.
        op: CompareOp,
        /// What it is compared with (a number, text, boolean or `null`).
        value: Value,
    },
    /// Every one holds.
    All(Vec<Cond>),
    /// At least one holds.
    Any(Vec<Cond>),
}

impl Cond {
    /// Whether the condition holds for the bound values `lookup` gives (`null` for a binding
    /// that has none). As in a scenario, a comparison with a value of another type is "not
    /// equal": `!=` holds and every other operator does not; `<`, `<=`, `>` and `>=` need two
    /// numbers; a null binding equals `null`. An empty `all` holds, an empty `any` does not.
    pub fn holds(&self, lookup: &dyn Fn(&str) -> Value) -> bool {
        match self {
            Cond::Compare { bind, op, value } => compare(&lookup(bind), *op, value),
            Cond::All(items) => items.iter().all(|c| c.holds(lookup)),
            Cond::Any(items) => items.iter().any(|c| c.holds(lookup)),
        }
    }

    /// The bindings the condition reads.
    fn binds<'a>(&'a self, out: &mut BTreeSet<&'a str>) {
        match self {
            Cond::Compare { bind, .. } => {
                out.insert(bind);
            }
            Cond::All(items) | Cond::Any(items) => items.iter().for_each(|c| c.binds(out)),
        }
    }
}

fn compare(left: &Value, op: CompareOp, right: &Value) -> bool {
    if let (Some(a), Some(b)) = (left.as_f64(), right.as_f64()) {
        return match op {
            CompareOp::Eq => a == b,
            CompareOp::Ne => a != b,
            CompareOp::Lt => a < b,
            CompareOp::Le => a <= b,
            CompareOp::Gt => a > b,
            CompareOp::Ge => a >= b,
        };
    }
    let same = left == right;
    match op {
        CompareOp::Eq => same,
        CompareOp::Ne => !same,
        _ => false,
    }
}

/// What a widget draws, with the fields of its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A line of text.
    Text {
        /// Where the value goes: `{}`, `{upper}` or `{0}` to `{6}` (decimals). Left out: the
        /// value as it reads. By key ([`Words::Key`]) the text is the key's, with the bound
        /// value as `{value}`.
        format: Option<Words>,
        /// A number's words: the first band whose threshold the value reaches.
        bands: Vec<Band>,
        /// The text's colour.
        color: Color,
        /// The colour's role, which a palette remaps (`friend`, `warning`, ...); left out,
        /// the colour is the pack's own under every palette.
        role: Option<Role>,
        /// A bar behind the text, so that it reads on a bright ground.
        backing: Option<Color>,
    },
    /// A pack image.
    Icon {
        /// The image for each value of the binding (as it reads: `stand`, `true`).
        images: BTreeMap<String, String>,
        /// The image when `images` has none for the value.
        image: Option<String>,
        /// What the image is multiplied by.
        color: Color,
        /// The colour's role ([`Role`]).
        role: Option<Role>,
    },
    /// A dotted line in the world along a list of points (the binding `throw.arc`: where the
    /// body in the character's hands would go if it left now), hidden behind whatever stands
    /// between it and the eye, as the body would be. Its `size` (0.006) is the thickness of a
    /// dot.
    Arc {
        /// The colour of the dots.
        color: Color,
        /// The colour's role ([`Role`]).
        role: Option<Role>,
    },
    /// A filled bar.
    Bar {
        /// The values at its empty and full ends.
        range: [f64; 2],
        /// Its length, a share of the frame's height.
        length: f64,
        /// Whether it fills upwards.
        vertical: bool,
        /// The fill's colour.
        color: Color,
        /// The fill's role ([`Role`]).
        role: Option<Role>,
        /// The colour of the rest.
        back_color: Color,
    },
    /// A heading tape with ticks and letters.
    CompassTape {
        /// How many degrees of the horizon the tape shows.
        span_deg: f64,
        /// Its length, a share of the frame's height.
        length: f64,
        /// Whether the cardinal points are lettered.
        labels: bool,
        /// The tape's colour.
        color: Color,
        /// The colour's role ([`Role`]).
        role: Option<Role>,
    },
    /// The interact prompt: the key's name and the bound text.
    Prompt {
        /// The action whose bound key is drawn.
        key_action: String,
        /// A pack image drawn as the key's frame, the key's name centred on it.
        image: Option<String>,
        /// The text's colour.
        color: Color,
        /// The colour's role ([`Role`]).
        role: Option<Role>,
    },
    /// A short-lived mark in the middle of the frame (the hit marker).
    Marker {
        /// A pack image; left out, four ticks round the centre.
        image: Option<String>,
        /// How long it shows after the bound seconds start counting, seconds.
        fade_s: f64,
        /// The mark's colour.
        color: Color,
        /// The colour's role ([`Role`]): a hit marker is a foe's, a heal a friend's.
        role: Option<Role>,
    },
    /// An effect over the whole frame.
    ScreenEffect {
        /// Which.
        effect: Effect,
        /// Its colour.
        color: Color,
        /// The colour's role ([`Role`]).
        role: Option<Role>,
        /// Value to strength, piecewise linear, clamped at its ends; left out: the value as
        /// it is, 0 to 1 (a boolean is 0 or 1).
        curve: Vec<[f64; 2]>,
    },
    /// The notices showing for the character ([`Notice`]): the lines a script, a trigger or a
    /// game master showed, the newest first. Reads no binding.
    Notices {
        /// How many lines at most, the newest first.
        lines: usize,
        /// Over how many seconds a line fades out before it goes; 0: it goes at once.
        fade_s: f64,
        /// The colour of a line that names no role.
        color: Color,
        /// The colour's role ([`Role`]), for a line that names none.
        role: Option<Role>,
        /// A bar behind each line, so that it reads on a bright ground.
        backing: Option<Color>,
    },
}

impl Kind {
    /// The kind's main colour and its role, if the kind has one: what a palette remaps.
    pub fn color_role(&self) -> Option<(Color, Option<Role>)> {
        Some(match self {
            Kind::Text { color, role, .. }
            | Kind::Icon { color, role, .. }
            | Kind::Bar { color, role, .. }
            | Kind::CompassTape { color, role, .. }
            | Kind::Prompt { color, role, .. }
            | Kind::Marker { color, role, .. }
            | Kind::Arc { color, role }
            | Kind::ScreenEffect { color, role, .. }
            | Kind::Notices { color, role, .. } => (*color, *role),
        })
    }

    /// The kind's name in a file.
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Text { .. } => "text",
            Kind::Icon { .. } => "icon",
            Kind::Bar { .. } => "bar",
            Kind::CompassTape { .. } => "compass_tape",
            Kind::Prompt { .. } => "prompt",
            Kind::Marker { .. } => "marker",
            Kind::Arc { .. } => "arc",
            Kind::ScreenEffect { .. } => "screen_effect",
            Kind::Notices { .. } => "notices",
        }
    }
}

/// The names of the widget kinds, as an error lists them.
pub const KIND_NAMES: [&str; 9] = [
    "text",
    "icon",
    "bar",
    "compass_tape",
    "prompt",
    "marker",
    "arc",
    "screen_effect",
    "notices",
];

/// One widget of a profile.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// What it draws.
    pub kind: Kind,
    /// The point of the frame it is placed from.
    pub anchor: Anchor,
    /// How far it is moved from the anchor, right and down, shares of the frame's height.
    pub offset: [f64; 2],
    /// Its size, a share of the frame's height: a glyph's height, an icon's side, a bar's
    /// thickness.
    pub size: f64,
    /// The binding it reads; `None` for a widget that shows its own words.
    pub bind: Option<String>,
    /// It is drawn only while this holds.
    pub when: Option<Cond>,
    /// The cameras it is drawn in; empty: both.
    pub views: Vec<ViewKind>,
}

impl Widget {
    /// Whether the widget is drawn in `view`.
    pub fn in_view(&self, view: ViewKind) -> bool {
        self.views.is_empty() || self.views.contains(&view)
    }
}

/// A HUD profile: a name for people and the widgets, in the order they are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// Its id: 1 to 64 ASCII letters, digits, `-` and `_`.
    pub id: String,
    /// Its name for people: the pack's own words or by key ([`Profile::display_name`]).
    pub name: Words,
    /// Whether the inventory screen shows a magazine's round count (the assisted profiles).
    pub inventory_rounds: bool,
    /// The widgets.
    pub widgets: Vec<Widget>,
}

/// The `hud` key of `pack.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HudSpec {
    /// The profile files, paths relative to the pack (`hud/realistic.json`).
    pub profiles: Vec<String>,
    /// The id of the profile a window starts with.
    pub default: Option<String>,
}

impl HudSpec {
    /// Reads and checks the `hud` object of a `pack.json`.
    pub fn from_value(value: &Value) -> Result<HudSpec, String> {
        let Value::Object(map) = value else {
            return Err(
                "hud must be an object: {\"profiles\": [\"hud/<id>.json\"], \"default\": \
                        \"<id>\"}"
                    .into(),
            );
        };
        if let Some(unknown) = map.keys().find(|k| *k != "profiles" && *k != "default") {
            return Err(format!(
                "hud.{unknown} is not a field; the fields are `profiles` and `default`"
            ));
        }
        let mut spec = HudSpec::default();
        if let Some(list) = map.get("profiles") {
            let Value::Array(items) = list else {
                return Err(
                    "hud.profiles must be a list of paths like \"hud/realistic.json\"".into(),
                );
            };
            if items.len() > MAX_PROFILES {
                return Err(format!(
                    "hud.profiles lists {} files; a pack declares at most {MAX_PROFILES}",
                    items.len()
                ));
            }
            for (i, item) in items.iter().enumerate() {
                let path = item.as_str().ok_or_else(|| {
                    format!("hud.profiles[{i}] must be a path like \"hud/realistic.json\"")
                })?;
                check_profile_path(path).map_err(|why| format!("hud.profiles[{i}]: {why}"))?;
                if spec.profiles.iter().any(|p| p == path) {
                    return Err(format!("hud.profiles[{i}]: `{path}` is listed twice"));
                }
                spec.profiles.push(path.to_string());
            }
        }
        if let Some(default) = map.get("default").filter(|v| !v.is_null()) {
            let id = default
                .as_str()
                .filter(|id| is_plain_name(id))
                .ok_or_else(|| {
                    "hud.default must be the id of a profile: 1 to 64 ASCII letters, digits, `-` \
                     and `_`"
                        .to_string()
                })?;
            spec.default = Some(id.to_string());
        }
        Ok(spec)
    }

    /// The object as `pack.json` writes it.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "profiles".into(),
            Value::Array(self.profiles.iter().cloned().map(Value::String).collect()),
        );
        if let Some(default) = &self.default {
            map.insert("default".into(), Value::String(default.clone()));
        }
        Value::Object(map)
    }
}

/// A profile path is `hud/<name>.json` with a plain file name.
fn check_profile_path(path: &str) -> Result<(), String> {
    let name = path
        .strip_prefix("hud/")
        .and_then(|rest| rest.strip_suffix(".json"))
        .filter(|name| is_plain_name(name));
    if name.is_none() {
        return Err(format!(
            "`{path}` is not a profile file; it is `hud/<name>.json`, the name 1 to 64 ASCII \
             letters, digits, `-` and `_`"
        ));
    }
    Ok(())
}

/// The profiles of a project and which starts: a later pack's profile of the same id replaces
/// an earlier one's, in its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudCatalog {
    /// The profiles, each with the pack that gave it, in load order.
    pub profiles: Vec<HudEntry>,
    /// The profile a window starts with: the last pack's `hud.default` that names one.
    pub default: Option<String>,
}

/// A profile and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct HudEntry {
    /// The profile.
    pub profile: Arc<Profile>,
    /// The pack that gave it; `None` for the built-in profile.
    pub pack: Option<String>,
}

impl HudCatalog {
    /// Adds the profiles of `pack`, replacing those of an id already there, and takes its
    /// default when it names one.
    pub fn add_pack(&mut self, pack: &str, profiles: &[Arc<Profile>], default: Option<&str>) {
        for profile in profiles {
            let entry = HudEntry {
                profile: Arc::clone(profile),
                pack: Some(pack.to_string()),
            };
            match self
                .profiles
                .iter_mut()
                .find(|e| e.profile.id == profile.id)
            {
                Some(earlier) => *earlier = entry,
                None => self.profiles.push(entry),
            }
        }
        if let Some(default) = default {
            self.default = Some(default.to_string());
        }
    }

    /// Whether the default (when there is one) is a profile of the catalog; the error says which
    /// ids exist.
    pub fn check_default(&self, file: &str) -> Result<(), ProjectError> {
        let Some(default) = &self.default else {
            return Ok(());
        };
        if default == BUILTIN_ID || self.profiles.iter().any(|e| &e.profile.id == default) {
            return Ok(());
        }
        let ids: Vec<&str> = self
            .profiles
            .iter()
            .map(|e| e.profile.id.as_str())
            .collect();
        Err(ProjectError::in_file(
            file,
            format!(
                "hud.default is {default:?}; it must be the id of a profile of the packs: {}",
                if ids.is_empty() {
                    "none declares one".to_string()
                } else {
                    ids.join(", ")
                }
            ),
        ))
    }

    /// Every image any profile names, paths inside `assets/`, each once.
    pub fn images(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        for entry in &self.profiles {
            out.extend(entry.profile.images().into_iter().map(str::to_string));
        }
        out.into_iter().collect()
    }
}

/// The `parse` helpers' error: names the file, the widget and the field.
pub(crate) struct Where<'a> {
    pub(crate) file: &'a str,
}

impl Where<'_> {
    pub(crate) fn fail(&self, path: &str, why: impl std::fmt::Display) -> ProjectError {
        ProjectError::in_file(self.file, format!("{path}: {why}"))
    }
}

pub(crate) fn shown(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 40 {
        format!("{}...", text.chars().take(40).collect::<String>())
    } else {
        text
    }
}

/// A number of a file, finite and within `lo..=hi`.
pub(crate) fn number(
    at: &Where<'_>,
    path: &str,
    value: &Value,
    lo: f64,
    hi: f64,
) -> Result<f64, ProjectError> {
    match value.as_f64() {
        Some(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(n),
        Some(n) => Err(at.fail(path, format!("{n} is outside {lo} to {hi}"))),
        None => Err(at.fail(
            path,
            format!("must be a number from {lo} to {hi}, got {}", shown(value)),
        )),
    }
}

pub(crate) fn text_of<'a>(
    at: &Where<'_>,
    path: &str,
    value: &'a Value,
) -> Result<&'a str, ProjectError> {
    value
        .as_str()
        .ok_or_else(|| at.fail(path, format!("must be text, got {}", shown(value))))
}

pub(crate) fn short_text<'a>(
    at: &Where<'_>,
    path: &str,
    value: &'a Value,
) -> Result<&'a str, ProjectError> {
    let text = text_of(at, path, value)?;
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(at.fail(path, format!("is longer than {MAX_TEXT_CHARS} characters")));
    }
    Ok(text)
}

pub(crate) fn color(at: &Where<'_>, path: &str, value: &Value) -> Result<Color, ProjectError> {
    let want = "must be [red, green, blue] or [red, green, blue, alpha], each 0 to 1";
    let Value::Array(items) = value else {
        return Err(at.fail(path, format!("{want}, got {}", shown(value))));
    };
    if !(items.len() == 3 || items.len() == 4) {
        return Err(at.fail(path, format!("{want}; it has {} numbers", items.len())));
    }
    let mut out = [0.0, 0.0, 0.0, 1.0];
    for (i, item) in items.iter().enumerate() {
        let n = number(at, &format!("{path}[{i}]"), item, 0.0, 1.0)?;
        if let Some(slot) = out.get_mut(i) {
            *slot = n;
        }
    }
    Ok(out)
}

fn pair(
    at: &Where<'_>,
    path: &str,
    value: &Value,
    lo: f64,
    hi: f64,
) -> Result<[f64; 2], ProjectError> {
    match value {
        Value::Array(items) if items.len() == 2 => {
            let mut out = [0.0; 2];
            for (i, item) in items.iter().enumerate() {
                let n = number(at, &format!("{path}[{i}]"), item, lo, hi)?;
                if let Some(slot) = out.get_mut(i) {
                    *slot = n;
                }
            }
            Ok(out)
        }
        _ => Err(at.fail(
            path,
            format!("must be two numbers [x, y], got {}", shown(value)),
        )),
    }
}

/// An image path inside `assets/`: plain, relative, a PNG or a JPEG.
pub(crate) fn image_path(
    at: &Where<'_>,
    path: &str,
    value: &Value,
) -> Result<String, ProjectError> {
    let image = text_of(at, path, value)?;
    let lower = image.to_ascii_lowercase();
    let plain = !image.is_empty()
        && !image.starts_with('/')
        && !image.contains('\\')
        && image
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if !plain || !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
        return Err(at.fail(
            path,
            format!(
                "{image:?} is not an image path; it is a PNG or JPEG inside the pack's assets/ \
                 folder, written without `assets/`, like \"ui/hud/stand.png\""
            ),
        ));
    }
    Ok(image.to_string())
}

fn check_format(at: &Where<'_>, path: &str, format: &str) -> Result<(), ProjectError> {
    let mut rest = format;
    while let Some(open) = rest.find(['{', '}']) {
        let tail = rest.get(open..).unwrap_or("");
        if tail.starts_with("{{") || tail.starts_with("}}") {
            rest = tail.get(2..).unwrap_or("");
            continue;
        }
        let Some(inner) = tail.strip_prefix('{').and_then(|t| t.split_once('}')) else {
            return Err(at.fail(
                path,
                format!(
                    "{format:?} has a lone `{{` or `}}`; write `{{{{` and `}}}}` for the braces \
                     themselves"
                ),
            ));
        };
        let (name, after) = inner;
        let decimals = name.parse::<usize>().ok().filter(|n| *n <= MAX_DECIMALS);
        if !(name.is_empty()
            || name == "upper"
            || decimals.is_some()
            || binding_kind(name).is_some())
        {
            return Err(at.fail(
                path,
                format!(
                    "{{{name}}} is not a placeholder; they are {{}} (the value), {{upper}} (in \
                     capitals), {{0}} to {{{MAX_DECIMALS}}} (a number with that many decimals) \
                     and the name of a binding (its value)"
                ),
            ));
        }
        rest = after;
    }
    if rest.contains('}') {
        return Err(at.fail(path, format!("{format:?} has a lone `}}`")));
    }
    Ok(())
}

fn parse_when(
    at: &Where<'_>,
    path: &str,
    value: &Value,
    depth: usize,
) -> Result<Cond, ProjectError> {
    let forms =
        "a condition is {\"bind\", \"op\", \"value\"}, {\"all\": [...]} or {\"any\": [...]}";
    if depth > MAX_WHEN_DEPTH {
        return Err(at.fail(
            path,
            format!("is nested deeper than {MAX_WHEN_DEPTH} levels of all/any"),
        ));
    }
    let Value::Object(map) = value else {
        return Err(at.fail(path, format!("{forms}, got {}", shown(value))));
    };
    for key in ["all", "any"] {
        if let Some(list) = map.get(key) {
            if map.len() != 1 {
                return Err(at.fail(path, format!("`{key}` stands alone; {forms}")));
            }
            let Value::Array(items) = list else {
                return Err(at.fail(&format!("{path}.{key}"), "must be a list of conditions"));
            };
            if items.len() > MAX_WIDGETS {
                return Err(at.fail(&format!("{path}.{key}"), "lists too many conditions"));
            }
            let parsed = items
                .iter()
                .enumerate()
                .map(|(i, item)| parse_when(at, &format!("{path}.{key}[{i}]"), item, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(if key == "all" {
                Cond::All(parsed)
            } else {
                Cond::Any(parsed)
            });
        }
    }
    if let Some(unknown) = map
        .keys()
        .find(|k| !["bind", "op", "value"].contains(&k.as_str()))
    {
        return Err(at.fail(path, format!("unknown field `{unknown}`; {forms}")));
    }
    let (Some(bind), Some(op), Some(want)) = (map.get("bind"), map.get("op"), map.get("value"))
    else {
        return Err(at.fail(path, forms));
    };
    let bind = text_of(at, &format!("{path}.bind"), bind)?;
    check_binding(at, &format!("{path}.bind"), bind)?;
    let op_text = text_of(at, &format!("{path}.op"), op)?;
    let op = CompareOp::from_symbol(op_text).ok_or_else(|| {
        at.fail(
            &format!("{path}.op"),
            format!(
                "{op_text:?} is not an operator; the operators are {}",
                CompareOp::SYMBOLS.join(", ")
            ),
        )
    })?;
    if !matches!(
        want,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
    ) {
        return Err(at.fail(
            &format!("{path}.value"),
            format!(
                "must be a number, text, true, false or null, got {}",
                shown(want)
            ),
        ));
    }
    Ok(Cond::Compare {
        bind: bind.to_string(),
        op,
        value: want.clone(),
    })
}

/// The fields every widget has.
const COMMON_FIELDS: [&str; 7] = ["kind", "anchor", "offset", "size", "bind", "when", "views"];

/// The fields of each kind besides the common ones.
fn own_fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "text" => &["format", "bands", "color", "role", "backing"],
        "icon" => &["images", "image", "color", "role"],
        "bar" => &["range", "length", "vertical", "color", "role", "back_color"],
        "compass_tape" => &["span_deg", "length", "labels", "color", "role"],
        "prompt" => &["key_action", "image", "color", "role"],
        "marker" => &["image", "fade_s", "color", "role"],
        "arc" => &["color", "role"],
        "screen_effect" => &["effect", "color", "role", "curve"],
        "notices" => &["lines", "fade_s", "color", "role", "backing"],
        _ => &[],
    }
}

const NUMERIC: &[BindKind] = &[BindKind::Number];
const NUMERIC_OR_BOOL: &[BindKind] = &[BindKind::Number, BindKind::Bool];
const TEXTUAL: &[BindKind] = &[BindKind::Text];

fn parse_widget(at: &Where<'_>, index: usize, value: &Value) -> Result<Widget, ProjectError> {
    let here = format!("widgets[{index}]");
    let Value::Object(map) = value else {
        return Err(at.fail(
            &here,
            format!("must be an object with a `kind`, got {}", shown(value)),
        ));
    };
    let kind_name = match map.get("kind") {
        Some(Value::String(name)) => name.as_str(),
        Some(other) => {
            return Err(at.fail(
                &format!("{here}.kind"),
                format!(
                    "must be text, got {}; the kinds are {}",
                    shown(other),
                    KIND_NAMES.join(", ")
                ),
            ));
        }
        None => {
            return Err(at.fail(
                &here,
                format!("has no `kind`; the kinds are {}", KIND_NAMES.join(", ")),
            ));
        }
    };
    if !KIND_NAMES.contains(&kind_name) {
        return Err(at.fail(
            &format!("{here}.kind"),
            format!(
                "{kind_name:?} is not a widget kind; the kinds are {}",
                KIND_NAMES.join(", ")
            ),
        ));
    }
    let own = own_fields(kind_name);
    if let Some(unknown) = map
        .keys()
        .find(|k| !COMMON_FIELDS.contains(&k.as_str()) && !own.contains(&k.as_str()))
    {
        let valid: Vec<&str> = COMMON_FIELDS.iter().chain(own.iter()).copied().collect();
        return Err(at.fail(
            &format!("{here}.{unknown}"),
            format!(
                "is not a field of a {kind_name} widget; the fields are {}",
                valid.join(", ")
            ),
        ));
    }
    let field = |name: &str| map.get(name).filter(|v| !v.is_null());
    let anchor = match field("anchor") {
        Some(v) => {
            let name = text_of(at, &format!("{here}.anchor"), v)?;
            Anchor::parse(name).ok_or_else(|| {
                at.fail(
                    &format!("{here}.anchor"),
                    format!(
                        "{name:?} is not an anchor; the anchors are {}",
                        Anchor::NAMES.join(", ")
                    ),
                )
            })?
        }
        None => Anchor::TopLeft,
    };
    let offset = match field("offset") {
        Some(v) => pair(at, &format!("{here}.offset"), v, -MAX_SHARE, MAX_SHARE)?,
        None => [0.0, 0.0],
    };
    let default_size = match kind_name {
        "icon" => 0.05,
        "bar" => 0.015,
        "marker" => 0.04,
        "arc" => 0.006,
        "compass_tape" => 0.03,
        _ => 0.025,
    };
    let size = match field("size") {
        Some(v) => number(at, &format!("{here}.size"), v, 0.0005, MAX_SHARE)?,
        None => default_size,
    };
    let bind = match field("bind") {
        Some(v) => {
            let name = text_of(at, &format!("{here}.bind"), v)?;
            check_binding(at, &format!("{here}.bind"), name)?;
            if kind_name == "notices" {
                return Err(at.fail(
                    &format!("{here}.bind"),
                    "a notices widget reads no binding; it shows the messages showing for the \
                     character",
                ));
            }
            Some(name.to_string())
        }
        None => None,
    };
    let when = field("when")
        .map(|v| parse_when(at, &format!("{here}.when"), v, 1))
        .transpose()?;
    let mut views = Vec::new();
    if let Some(v) = field("views") {
        let Value::Array(items) = v else {
            return Err(at.fail(
                &format!("{here}.views"),
                format!("must be a list of {}", ViewKind::NAMES.join(", ")),
            ));
        };
        for (i, item) in items.iter().enumerate() {
            let name = text_of(at, &format!("{here}.views[{i}]"), item)?;
            let view = ViewKind::parse(name).ok_or_else(|| {
                at.fail(
                    &format!("{here}.views[{i}]"),
                    format!(
                        "{name:?} is not a view; the views are {}",
                        ViewKind::NAMES.join(", ")
                    ),
                )
            })?;
            if !views.contains(&view) {
                views.push(view);
            }
        }
    }
    // A widget that reads a binding reads one of the right kind.
    let needs = |kinds: &[BindKind], what: &str| -> Result<String, ProjectError> {
        match &bind {
            Some(name) => {
                // A world variable may hold any kind, so any widget may read one; a value of
                // another kind than the widget draws is not drawn.
                let ok =
                    binding_kind(name).is_some_and(|k| k == BindKind::Any || kinds.contains(&k));
                if ok {
                    Ok(name.clone())
                } else {
                    Err(at.fail(
                        &format!("{here}.bind"),
                        format!(
                            "{name:?} is not {what}; a {kind_name} widget reads {}",
                            binding_names(Some(kinds))
                        ),
                    ))
                }
            }
            None => Err(at.fail(
                &here,
                format!(
                    "a {kind_name} widget needs a `bind` ({what}): {}",
                    binding_names(Some(kinds))
                ),
            )),
        }
    };
    let own_color = |name: &str, default: Color| -> Result<Color, ProjectError> {
        match field(name) {
            Some(v) => color(at, &format!("{here}.{name}"), v),
            None => Ok(default),
        }
    };
    let role = match field("role") {
        Some(v) => {
            let name = text_of(at, &format!("{here}.role"), v)?;
            Some(Role::parse(name).ok_or_else(|| {
                at.fail(
                    &format!("{here}.role"),
                    format!(
                        "{name:?} is not a role; the roles are {}",
                        Role::NAMES.join(", ")
                    ),
                )
            })?)
        }
        None => None,
    };
    let kind = match kind_name {
        "text" => {
            let format = match field("format") {
                Some(v) => {
                    let words = Words::parse(at, &format!("{here}.format"), v)?;
                    if let Words::Literal(f) = &words {
                        check_format(at, &format!("{here}.format"), f)?;
                    }
                    Some(words)
                }
                None => None,
            };
            let mut bands = Vec::new();
            if let Some(v) = field("bands") {
                let Value::Array(items) = v else {
                    return Err(at.fail(
                        &format!("{here}.bands"),
                        "must be a list of [threshold, \"words\"]",
                    ));
                };
                if items.len() > MAX_BANDS {
                    return Err(at.fail(
                        &format!("{here}.bands"),
                        format!("lists more than {MAX_BANDS} bands"),
                    ));
                }
                for (i, item) in items.iter().enumerate() {
                    let path = format!("{here}.bands[{i}]");
                    match item {
                        Value::Array(two) if two.len() == 2 => {
                            let (Some(t), Some(w)) = (two.first(), two.get(1)) else {
                                continue;
                            };
                            bands.push(Band {
                                threshold: number(at, &format!("{path}[0]"), t, -1e12, 1e12)?,
                                text: Words::parse(at, &format!("{path}[1]"), w)?,
                            });
                        }
                        _ => {
                            return Err(at.fail(
                                &path,
                                format!("must be [threshold, \"words\"], got {}", shown(item)),
                            ));
                        }
                    }
                }
                needs(NUMERIC, "a number, which bands turn into words")?;
            }
            if bind.is_none() && format.is_none() {
                return Err(at.fail(
                    &here,
                    "a text widget needs a `bind` or a `format` with the words to show",
                ));
            }
            // A text shows a number, a boolean or words, not a list of points.
            if bind.as_deref().and_then(binding_kind) == Some(BindKind::Points) {
                let name = bind.clone().unwrap_or_default();
                return Err(at.fail(
                    &format!("{here}.bind"),
                    format!(
                        "{name:?} is a list of points, which only an arc widget reads; a text \
                         widget reads {}",
                        binding_names(Some(&[BindKind::Text, BindKind::Number, BindKind::Bool]))
                    ),
                ));
            }
            let backing = field("backing")
                .map(|v| color(at, &format!("{here}.backing"), v))
                .transpose()?;
            Kind::Text {
                format,
                bands,
                color: own_color("color", DEFAULT_COLOR)?,
                role,
                backing,
            }
        }
        "icon" => {
            let mut images = BTreeMap::new();
            if let Some(v) = field("images") {
                let Value::Object(entries) = v else {
                    return Err(at.fail(
                        &format!("{here}.images"),
                        "must be an object from a value (`stand`) to an image path",
                    ));
                };
                if entries.len() > MAX_IMAGES {
                    return Err(at.fail(
                        &format!("{here}.images"),
                        format!("lists more than {MAX_IMAGES} images"),
                    ));
                }
                for (key, item) in entries {
                    images.insert(
                        key.clone(),
                        image_path(at, &format!("{here}.images.{key}"), item)?,
                    );
                }
            }
            let image = field("image")
                .map(|v| image_path(at, &format!("{here}.image"), v))
                .transpose()?;
            if images.is_empty() && image.is_none() {
                return Err(at.fail(
                    &here,
                    "an icon widget needs `images` (a value to an image) or an `image`",
                ));
            }
            if !images.is_empty() && bind.is_none() {
                return Err(at.fail(
                    &here,
                    "an icon widget with `images` needs a `bind` to choose among them",
                ));
            }
            Kind::Icon {
                images,
                image,
                color: own_color("color", [1.0, 1.0, 1.0, 1.0])?,
                role,
            }
        }
        "arc" => {
            needs(&[BindKind::Points], "a list of points")?;
            Kind::Arc {
                color: own_color("color", [1.0, 1.0, 1.0, 0.9])?,
                role,
            }
        }
        "bar" => {
            needs(NUMERIC, "a number")?;
            let range = match field("range") {
                Some(v) => {
                    let r = pair(at, &format!("{here}.range"), v, -1e12, 1e12)?;
                    if r[0] >= r[1] {
                        return Err(at.fail(
                            &format!("{here}.range"),
                            "must be [min, max] with min below max",
                        ));
                    }
                    r
                }
                None => [0.0, 1.0],
            };
            Kind::Bar {
                range,
                length: match field("length") {
                    Some(v) => number(at, &format!("{here}.length"), v, 0.0005, MAX_SHARE)?,
                    None => 0.2,
                },
                vertical: match field("vertical") {
                    Some(Value::Bool(b)) => *b,
                    Some(other) => {
                        return Err(at.fail(
                            &format!("{here}.vertical"),
                            format!("must be true or false, got {}", shown(other)),
                        ));
                    }
                    None => false,
                },
                color: own_color("color", DEFAULT_COLOR)?,
                role,
                back_color: own_color("back_color", DEFAULT_BACK_COLOR)?,
            }
        }
        "compass_tape" => {
            needs(NUMERIC, "a heading in degrees")?;
            Kind::CompassTape {
                span_deg: match field("span_deg") {
                    Some(v) => number(at, &format!("{here}.span_deg"), v, 10.0, 360.0)?,
                    None => 90.0,
                },
                length: match field("length") {
                    Some(v) => number(at, &format!("{here}.length"), v, 0.0005, MAX_SHARE)?,
                    None => 0.6,
                },
                labels: match field("labels") {
                    Some(Value::Bool(b)) => *b,
                    Some(other) => {
                        return Err(at.fail(
                            &format!("{here}.labels"),
                            format!("must be true or false, got {}", shown(other)),
                        ));
                    }
                    None => true,
                },
                color: own_color("color", DEFAULT_COLOR)?,
                role,
            }
        }
        "prompt" => {
            needs(TEXTUAL, "text")?;
            let action = match field("key_action") {
                Some(v) => short_text(at, &format!("{here}.key_action"), v)?.to_string(),
                None => {
                    return Err(at.fail(
                        &here,
                        "a prompt widget needs a `key_action`: the action whose bound key it \
                         draws, like \"interact\"",
                    ));
                }
            };
            Kind::Prompt {
                key_action: action,
                image: field("image")
                    .map(|v| image_path(at, &format!("{here}.image"), v))
                    .transpose()?,
                color: own_color("color", [1.0, 1.0, 1.0, 1.0])?,
                role,
            }
        }
        "marker" => {
            needs(NUMERIC, "the seconds since the mark's event")?;
            Kind::Marker {
                image: field("image")
                    .map(|v| image_path(at, &format!("{here}.image"), v))
                    .transpose()?,
                fade_s: match field("fade_s") {
                    Some(v) => number(at, &format!("{here}.fade_s"), v, 0.01, 60.0)?,
                    None => 0.3,
                },
                color: own_color("color", [1.0, 1.0, 1.0, 1.0])?,
                role,
            }
        }
        "notices" => {
            let lines = match field("lines") {
                Some(v) => {
                    let n = number(
                        at,
                        &format!("{here}.lines"),
                        v,
                        1.0,
                        MAX_NOTICE_LINES as f64,
                    )?;
                    if n.fract() != 0.0 {
                        return Err(at.fail(
                            &format!("{here}.lines"),
                            format!("must be a whole number from 1 to {MAX_NOTICE_LINES}, got {n}"),
                        ));
                    }
                    n as usize
                }
                None => DEFAULT_NOTICE_LINES,
            };
            let fade_s = match field("fade_s") {
                Some(v) => number(at, &format!("{here}.fade_s"), v, 0.0, MAX_FADE_S)?,
                None => DEFAULT_FADE_S,
            };
            let backing = field("backing")
                .map(|v| color(at, &format!("{here}.backing"), v))
                .transpose()?;
            Kind::Notices {
                lines,
                fade_s,
                color: own_color("color", DEFAULT_COLOR)?,
                role,
                backing,
            }
        }
        _ => {
            needs(NUMERIC_OR_BOOL, "a number or true or false")?;
            let effect_name = match field("effect") {
                Some(v) => text_of(at, &format!("{here}.effect"), v)?,
                None => {
                    return Err(at.fail(
                        &here,
                        format!(
                            "a screen_effect widget needs an `effect`: {}",
                            Effect::NAMES.join(", ")
                        ),
                    ));
                }
            };
            let effect = Effect::parse(effect_name).ok_or_else(|| {
                at.fail(
                    &format!("{here}.effect"),
                    format!(
                        "{effect_name:?} is not an effect; the effects are {}",
                        Effect::NAMES.join(", ")
                    ),
                )
            })?;
            let mut curve = Vec::new();
            if let Some(v) = field("curve") {
                let Value::Array(points) = v else {
                    return Err(at.fail(
                        &format!("{here}.curve"),
                        "must be a list of [value, strength] points",
                    ));
                };
                if points.len() > MAX_CURVE_POINTS {
                    return Err(at.fail(
                        &format!("{here}.curve"),
                        format!("lists more than {MAX_CURVE_POINTS} points"),
                    ));
                }
                for (i, point) in points.iter().enumerate() {
                    let p = pair(at, &format!("{here}.curve[{i}]"), point, -1e12, 1e12)?;
                    if let Some(last) = curve.last().map(|l: &[f64; 2]| l[0])
                        && p[0] <= last
                    {
                        return Err(at.fail(
                            &format!("{here}.curve[{i}]"),
                            "the values of a curve must rise from point to point",
                        ));
                    }
                    curve.push(p);
                }
            }
            let default_color = match effect {
                Effect::Vignette => [0.0, 0.0, 0.0, 1.0],
                Effect::Flash => [1.0, 1.0, 1.0, 1.0],
                Effect::Desaturate | Effect::Blur => [0.5, 0.5, 0.5, 1.0],
                Effect::Veil => [0.0, 0.0, 0.0, 1.0],
            };
            Kind::ScreenEffect {
                effect,
                color: own_color("color", default_color)?,
                role,
                curve,
            }
        }
    };
    Ok(Widget {
        kind,
        anchor,
        offset,
        size,
        bind,
        when,
        views,
    })
}

impl Profile {
    /// Reads and checks a profile file (`file` names it in errors): its version, its `id`
    /// (a plain name), its `name` and every widget. An error names the file, the widget by its
    /// index (`widgets[3].anchor`) and the field, with the valid values.
    pub fn parse(text: &str, file: &str) -> Result<Profile, ProjectError> {
        PROFILES_PARSED.with(|parsed| parsed.set(parsed.get().saturating_add(1)));
        let at = Where { file };
        if text.len() > MAX_PROFILE_BYTES {
            return Err(at.fail(
                "the file",
                format!(
                    "is {} bytes; a profile is at most {MAX_PROFILE_BYTES}",
                    text.len()
                ),
            ));
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| {
            ProjectError::in_file(file, format!("not valid JSON: {e}; a profile is an object"))
        })?;
        let Value::Object(map) = &mut value else {
            return Err(ProjectError::in_file(
                file,
                "a profile is an object: {\"gamecraft_hud\": 1, \"id\": ..., \"widgets\": [...]}",
            ));
        };
        HUD_FORMAT
            .read(map)
            .map_err(|e| ProjectError::in_file(file, e))?;
        if let Some(unknown) = map
            .keys()
            .find(|k| ![HUD_KEY, "id", "name", "inventory_rounds", "widgets"].contains(&k.as_str()))
        {
            return Err(at.fail(
                unknown,
                "is not a field of a profile; the fields are gamecraft_hud, id, name, \
                 inventory_rounds and widgets",
            ));
        }
        let id = match map.get("id") {
            Some(v) => text_of(&at, "id", v)?,
            None => return Err(at.fail("id", "is missing; give the profile an id")),
        };
        if !is_plain_name(id) {
            return Err(at.fail(
                "id",
                format!("{id:?} is not a plain name: 1 to 64 ASCII letters, digits, `-` and `_`"),
            ));
        }
        let name = match map.get("name") {
            Some(v) => Words::parse(&at, "name", v)?,
            None => Words::Literal(id.to_string()),
        };
        let inventory_rounds = match map.get("inventory_rounds") {
            Some(Value::Bool(b)) => *b,
            Some(other) => {
                return Err(at.fail(
                    "inventory_rounds",
                    format!("must be true or false, got {}", shown(other)),
                ));
            }
            None => false,
        };
        let widgets = match map.get("widgets") {
            Some(Value::Array(items)) => items,
            Some(other) => {
                return Err(at.fail(
                    "widgets",
                    format!("must be a list of widgets, got {}", shown(other)),
                ));
            }
            None => return Err(at.fail("widgets", "is missing; give the list of widgets")),
        };
        if widgets.len() > MAX_WIDGETS {
            return Err(at.fail(
                "widgets",
                format!(
                    "lists {} widgets; a profile has at most {MAX_WIDGETS}",
                    widgets.len()
                ),
            ));
        }
        let widgets = widgets
            .iter()
            .enumerate()
            .map(|(i, w)| parse_widget(&at, i, w))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Profile {
            id: id.to_string(),
            name,
            inventory_rounds,
            widgets,
        })
    }

    /// Every image the profile names, paths inside `assets/`, each once.
    pub fn images(&self) -> Vec<&str> {
        let mut out = BTreeSet::new();
        for widget in &self.widgets {
            match &widget.kind {
                Kind::Icon { images, image, .. } => {
                    out.extend(images.values().map(String::as_str));
                    out.extend(image.as_deref());
                }
                Kind::Marker { image, .. } | Kind::Prompt { image, .. } => {
                    out.extend(image.as_deref());
                }
                _ => {}
            }
        }
        out.into_iter().collect()
    }

    /// Its name for people, in the language `texts` gives.
    pub fn display_name(&self, texts: &dyn Translate) -> String {
        self.name.resolve(&Value::Null, &|_| Value::Null, texts)
    }

    /// A magazine's weight by feel, as the profile words it: the band of `share` (rounds over
    /// capacity) of its first text widget that turns `weapon.magazine.share` into words, and
    /// the share as the band's `{value}`. `None` when the profile has no such widget or no
    /// band holds the share (the inventory screen then shows no feel, never a count).
    pub fn magazine_feel(&self, share: f64, texts: &dyn Translate) -> Option<String> {
        if !share.is_finite() {
            return None;
        }
        self.widgets.iter().find_map(|w| match &w.kind {
            Kind::Text { bands, .. }
                if w.bind.as_deref() == Some("weapon.magazine.share") && !bands.is_empty() =>
            {
                bands
                    .iter()
                    .find(|b| share >= b.threshold)
                    .map(|b| b.text.resolve(&json!(share), &|_| Value::Null, texts))
            }
            _ => None,
        })
    }

    /// The keys of the language files the profile names: its name's, its widgets' formats'
    /// and bands'. What `locale.check` counts as used.
    pub fn keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.name.keys(&mut out);
        for widget in &self.widgets {
            if let Kind::Text { format, bands, .. } = &widget.kind {
                format.iter().for_each(|f| f.keys(&mut out));
                bands.iter().for_each(|b| b.text.keys(&mut out));
            }
        }
        out
    }

    /// The bindings the profile reads, each once.
    pub fn binds(&self) -> Vec<&str> {
        let mut out = BTreeSet::new();
        for widget in &self.widgets {
            out.extend(widget.bind.as_deref());
            if let Some(when) = &widget.when {
                when.binds(&mut out);
            }
        }
        out.into_iter().collect()
    }
}

/// The built-in profile as a file: the window's own HUD, for a pack without profiles.
const BUILTIN_TEXT: &str = include_str!("hud_builtin.json");

thread_local! {
    /// Profile texts read on this thread ([`profiles_parsed`]).
    static PROFILES_PARSED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many profile texts this thread has read ([`Profile::parse`]), the built-in one among
/// them: the measure of a frame that must read none (AGENTS.md rule 18).
pub fn profiles_parsed() -> u64 {
    PROFILES_PARSED.with(std::cell::Cell::get)
}

/// The built-in profile: the ammunition (fire mode, the magazine and the pouch told by feel,
/// never in rounds) in the bottom right corner for a few seconds after something happens to
/// the weapon, the red flash of a hit, and the death screen. Every pack without profiles gets
/// it.
pub fn builtin() -> Arc<Profile> {
    // Read once: the text is the program's own and never changes, and a frame asks for the
    // profile several times.
    static BUILTIN: std::sync::OnceLock<Arc<Profile>> = std::sync::OnceLock::new();
    BUILTIN
        .get_or_init(|| {
            let parsed = Profile::parse(BUILTIN_TEXT, "the built-in HUD profile");
            Arc::new(parsed.unwrap_or_else(|_| Profile {
                id: BUILTIN_ID.to_string(),
                name: Words::Literal("Built-in".to_string()),
                inventory_rounds: false,
                widgets: Vec::new(),
            }))
        })
        .clone()
}

/// What the built-in profile's source text is, for tests.
pub fn builtin_text() -> &'static str {
    BUILTIN_TEXT
}

/// A notice showing for the character: a message a script, a trigger or a game master showed
/// (the engine's `message.show`), as a `notices` widget lists and draws it. The engine gives
/// the notices in the order they were shown; a widget shows the newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// The words, in the language in use.
    pub text: String,
    /// The key of the language files the words came from, for a text by key.
    pub text_key: Option<String>,
    /// Its role, which colours it (`warning`, `objective`, ...); `None`: the widget's colour.
    pub role: Option<Role>,
    /// How long it still shows, seconds (0 at the tick it goes).
    pub left_s: f64,
}

/// What a widget shows for a set of bound values, without pixels: what `hud.state` reports and
/// the renderer draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The widget's place in the profile.
    pub index: usize,
    /// The widget's kind.
    pub kind: &'static str,
    /// The binding it reads.
    pub bind: Option<String>,
    /// The bound value now (`null` for a binding that has none).
    pub value: Value,
    /// The words drawn, for a text or a prompt.
    pub text: Option<String>,
    /// The key of the language files `text` came from, for a text by key.
    pub text_key: Option<String>,
    /// The image drawn, for an icon or a marker.
    pub image: Option<String>,
    /// How strong: a bar's fill, a screen effect's strength, a marker's opacity, 0 to 1.
    pub strength: Option<f64>,
    /// The name of the key a prompt draws.
    pub key: Option<String>,
    /// The world points an `arc` widget reads, `[x, y, z]` in metres, whether or not there
    /// are enough to draw (empty for every other kind, and for a binding that reads null).
    pub points: Vec<[f64; 3]>,
    /// The lines a `notices` widget draws, the newest first (empty for every other kind).
    pub lines: Vec<Notice>,
    /// Whether it is drawn.
    pub drawn: bool,
}

/// The value as a sentence says it: text as it is, a whole number without decimals, a number
/// with at most two, a boolean as `true` or `false`; nothing for `null`. A number that rounds
/// to zero has no sign.
pub fn display(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => {
                unsigned_zero(format!("{f:.0}"))
            }
            Some(f) if f.is_finite() => {
                let text = format!("{f:.2}");
                unsigned_zero(text.trim_end_matches('0').trim_end_matches('.').to_string())
            }
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// A formatted number without the sign of a zero: `-0`, `-0.0` and `-0.00` read `0`, `0.0`
/// and `0.00` (a parked vehicle's speed is -2e-10 m/s, and its HUD said "-0 km/h"); every
/// other text is as it was.
pub(crate) fn unsigned_zero(text: String) -> String {
    match text.strip_prefix('-') {
        Some(rest) if !rest.is_empty() && rest.bytes().all(|b| b == b'0' || b == b'.') => {
            rest.to_string()
        }
        _ => text,
    }
}

/// `format` with `value` put in: `{}` as it reads, `{upper}` in capitals, `{N}` a number with
/// N decimals (as it reads for any other value), `{binding.name}` the value of another binding;
/// `{{` and `}}` are the braces themselves. A number that rounds to zero has no sign.
pub fn apply_format(format: &str, value: &Value, lookup: &dyn Fn(&str) -> Value) -> String {
    let mut out = String::new();
    let mut rest = format;
    while let Some(open) = rest.find(['{', '}']) {
        out.push_str(rest.get(..open).unwrap_or(""));
        let tail = rest.get(open..).unwrap_or("");
        if let Some(after) = tail.strip_prefix("{{") {
            out.push('{');
            rest = after;
        } else if let Some(after) = tail.strip_prefix("}}") {
            out.push('}');
            rest = after;
        } else if let Some((name, after)) = tail.strip_prefix('{').and_then(|t| t.split_once('}')) {
            match name {
                "upper" => out.push_str(&display(value).to_uppercase()),
                other if binding_kind(other).is_some() => out.push_str(&display(&lookup(other))),
                _ => match (name.parse::<usize>(), value.as_f64()) {
                    (Ok(decimals), Some(n)) if n.is_finite() => {
                        out.push_str(&unsigned_zero(format!(
                            "{n:.*}",
                            decimals.min(MAX_DECIMALS)
                        )));
                    }
                    _ => out.push_str(&display(value)),
                },
            }
            rest = after;
        } else {
            out.push_str(tail);
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// The strength a curve gives `value`: piecewise linear between its points, clamped at its
/// ends; without points the value itself, kept between 0 and 1. A boolean is 1 or 0 first.
pub fn curve_strength(curve: &[[f64; 2]], value: &Value) -> Option<f64> {
    let x = match value {
        Value::Bool(b) => f64::from(u8::from(*b)),
        other => other.as_f64()?,
    };
    if !x.is_finite() {
        return None;
    }
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return Some(x.clamp(0.0, 1.0));
    };
    if x <= first[0] {
        return Some(first[1]);
    }
    if x >= last[0] {
        return Some(last[1]);
    }
    for pair in curve.windows(2) {
        if let [a, b] = pair
            && x >= a[0]
            && x <= b[0]
        {
            let span = b[0] - a[0];
            let t = if span > 0.0 { (x - a[0]) / span } else { 0.0 };
            return Some(a[1] + (b[1] - a[1]) * t);
        }
    }
    Some(last[1])
}

/// What `profile` shows in `view` for the bound values `lookup` gives (`null` for a binding
/// with none; a widget bound to null is not drawn), the key names `keys` gives for the
/// actions of prompts, the language `texts` resolves keys in and the `notices` showing for the
/// character, in the order they were shown (what a `notices` widget draws, the newest first).
/// One [`Shown`] per widget, in the profile's order.
pub fn evaluate(
    profile: &Profile,
    view: ViewKind,
    lookup: &dyn Fn(&str) -> Value,
    keys: &dyn Fn(&str) -> Option<String>,
    texts: &dyn Translate,
    notices: &[Notice],
) -> Vec<Shown> {
    profile
        .widgets
        .iter()
        .enumerate()
        .map(|(index, widget)| show(index, widget, view, lookup, keys, texts, notices))
        .collect()
}

fn show(
    index: usize,
    widget: &Widget,
    view: ViewKind,
    lookup: &dyn Fn(&str) -> Value,
    keys: &dyn Fn(&str) -> Option<String>,
    texts: &dyn Translate,
    notices: &[Notice],
) -> Shown {
    let value = widget.bind.as_deref().map_or(Value::Null, lookup);
    let mut shown = Shown {
        index,
        kind: widget.kind.name(),
        bind: widget.bind.clone(),
        value: value.clone(),
        text: None,
        text_key: None,
        image: None,
        strength: None,
        key: None,
        points: Vec::new(),
        lines: Vec::new(),
        drawn: false,
    };
    let allowed = widget.in_view(view) && widget.when.as_ref().is_none_or(|c| c.holds(lookup));
    // A widget bound to a binding that reads null is not drawn.
    let bound = widget.bind.is_none() || !value.is_null();
    match &widget.kind {
        Kind::Text { format, bands, .. } => {
            // The words a format works on: the value, or a band's words for a number with
            // bands (the number is the band's `{value}`); a number no band holds gives null.
            let band = value
                .as_f64()
                .filter(|_| !bands.is_empty())
                .and_then(|n| bands.iter().find(|b| n >= b.threshold).map(|b| (n, b)));
            if let Some((_, band)) = &band {
                shown.text_key = band.text.key().map(str::to_string);
            }
            let words = match &band {
                Some((n, band)) => Value::String(band.text.resolve(&json!(n), lookup, texts)),
                None if bands.is_empty() => value.clone(),
                None => Value::Null,
            };
            let text = match (format, widget.bind.is_some() && words.is_null()) {
                (_, true) => None,
                (Some(f), false) => {
                    shown.text_key = f.key().map(str::to_string);
                    match f {
                        Words::Literal(f) => Some(apply_format(f, &words, lookup)),
                        Words::Key { .. } => Some(f.resolve(&words, lookup, texts)),
                    }
                }
                (None, false) => Some(display(&words)),
            };
            shown.drawn = allowed && bound && text.as_ref().is_some_and(|t| !t.is_empty());
            shown.text = text;
        }
        Kind::Icon { images, image, .. } => {
            let chosen = if value.is_null() {
                image.clone()
            } else {
                images.get(&display(&value)).or(image.as_ref()).cloned()
            };
            shown.drawn = allowed && bound && chosen.is_some();
            shown.image = chosen;
        }
        Kind::Bar { range, .. } => {
            if let Some(n) = value.as_f64().filter(|n| n.is_finite()) {
                let span = range[1] - range[0];
                let share = if span > 0.0 {
                    (n - range[0]) / span
                } else {
                    0.0
                };
                shown.strength = Some(share.clamp(0.0, 1.0));
                shown.drawn = allowed;
            }
        }
        Kind::CompassTape { .. } => {
            shown.drawn = allowed && value.as_f64().is_some_and(f64::is_finite);
        }
        Kind::Prompt {
            key_action, image, ..
        } => {
            shown.image = image.clone();
            let text = value.as_str().filter(|t| !t.is_empty()).map(str::to_string);
            shown.drawn = allowed && text.is_some();
            shown.key = keys(key_action).or_else(|| Some(key_action.to_ascii_uppercase()));
            shown.text = text;
        }
        Kind::Marker { image, fade_s, .. } => {
            if let Some(age) = value.as_f64().filter(|a| a.is_finite() && *a >= 0.0) {
                let left = (1.0 - age / fade_s).clamp(0.0, 1.0);
                shown.strength = Some(left);
                shown.image = image.clone();
                shown.drawn = allowed && left > 0.0;
            }
        }
        Kind::Arc { .. } => {
            // The points of its binding; nothing to draw with fewer than two.
            if let Some(list) = value.as_array() {
                shown.points = list
                    .iter()
                    .filter_map(|point| {
                        let xyz = point.as_array()?;
                        Some([
                            xyz.first()?.as_f64()?,
                            xyz.get(1)?.as_f64()?,
                            xyz.get(2)?.as_f64()?,
                        ])
                    })
                    .collect();
            }
            shown.drawn = allowed && bound && shown.points.len() >= 2;
        }
        Kind::ScreenEffect { curve, .. } => {
            if let Some(strength) = curve_strength(curve, &value) {
                let strength = strength.clamp(0.0, 1.0);
                shown.strength = Some(strength);
                shown.drawn = allowed && strength > 0.0;
            }
        }
        Kind::Notices { lines, .. } => {
            // The newest first, as many as the widget draws; drawn while there is one.
            shown.lines = notices.iter().rev().take(*lines).cloned().collect();
            shown.drawn = allowed && !shown.lines.is_empty();
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use serde_json::json;

    fn parse(value: &Value) -> Result<Profile, ProjectError> {
        Profile::parse(&value.to_string(), "hud/test.json")
    }

    fn profile(widgets: Value) -> Value {
        json!({"gamecraft_hud": 1, "id": "test", "widgets": widgets})
    }

    /// `var.<name>` is a binding wherever a binding goes: a widget's `bind`, a `when`, an
    /// argument of a text by key and a placeholder of a format. The name after `var.` is
    /// anything not empty; what it reads is the engine's (a variable of the world, of any
    /// kind, `hud.state`). `var.` alone, and a prefix that just looks like it, bind nothing,
    /// and the error lists `var.<name>` among the bindings.
    #[test]
    fn a_variable_is_a_binding_wherever_a_binding_goes() {
        assert_eq!(binding_kind("var.balls_left"), Some(BindKind::Any));
        assert_eq!(binding_kind("var.x"), Some(BindKind::Any));
        for (name, kind) in BINDINGS {
            assert_eq!(binding_kind(name), Some(*kind), "{name}");
        }
        for not in ["var.", "vars.x", "var", "va.x"] {
            assert_eq!(binding_kind(not), None, "{not}");
        }
        // A bar (a number) and a prompt (text) both take it, whatever the variable will hold.
        let both = parse(&profile(json!([
            {"kind": "bar", "bind": "var.share", "range": [0, 1], "length": 0.2},
            {"kind": "prompt", "bind": "var.share", "key_action": "interact"},
            {"kind": "text", "bind": "stance", "format": "{var.share} of {var.count}"},
            {"kind": "text", "bind": "stance", "when": {"bind": "var.on", "op": "==", "value": 1}}
        ])))
        .unwrap();
        assert_eq!(both.binds(), ["stance", "var.on", "var.share"]);
        // A bad binding's error lists the bindings, `var.<name>` among them.
        let e = parse(&profile(json!([
            {"kind": "bar", "bind": "stance", "range": [0, 1], "length": 0.2}
        ])))
        .unwrap_err()
        .to_string();
        assert!(e.contains("var.<name>"), "{e}");
        let e = parse(&profile(json!([
            {"kind": "text", "bind": "stance", "format": "{vars.x}"}
        ])))
        .unwrap_err()
        .to_string();
        assert!(e.contains("{vars.x} is not a placeholder"), "{e}");
    }

    #[test]
    fn the_wounds_and_the_treatments_are_bindings_of_their_kinds() {
        // The numbers are numbers, the zones and the kinds texts, the dressed flag a boolean;
        // a `when` on one of them reads it as any binding, and `treated.*` is none.
        for (name, kind) in [
            ("wounds.count", BindKind::Number),
            ("wounds.untreated", BindKind::Number),
            ("wounds.blood_lost_ml", BindKind::Number),
            ("wounds.worst", BindKind::Text),
            ("wounds.worst_ml_per_min", BindKind::Number),
            ("wounds.worst_dressed", BindKind::Bool),
            ("applying.kind", BindKind::Text),
            ("applying.zone", BindKind::Text),
            ("applying.progress", BindKind::Number),
            ("applying.left_s", BindKind::Number),
            ("applying.target", BindKind::Text),
            ("treating.kind", BindKind::Text),
            ("treating.zone", BindKind::Text),
            ("treating.progress", BindKind::Number),
            ("treating.left_s", BindKind::Number),
            ("treating.by", BindKind::Text),
        ] {
            assert_eq!(binding_kind(name), Some(kind), "{name}");
        }
        for not in ["treated.by", "wounds", "treating", "applying.kind.of"] {
            assert_eq!(binding_kind(not), None, "{not}");
        }
        let wounds = parse(&profile(json!([
            {"kind": "text", "bind": "wounds.worst", "format": "WORST {}"},
            {"kind": "bar", "bind": "treating.progress", "range": [0, 1], "length": 0.2,
             "when": {"bind": "treating.by", "op": "!=", "value": ""}},
            {"kind": "text", "bind": "applying.left_s", "format": "{1} S",
             "when": {"bind": "wounds.worst_dressed", "op": "==", "value": false}}
        ])))
        .unwrap();
        // Each once, in name order.
        assert_eq!(
            wounds.binds(),
            [
                "applying.left_s",
                "treating.by",
                "treating.progress",
                "wounds.worst",
                "wounds.worst_dressed"
            ]
        );
        let e = parse(&profile(json!([
            {"kind": "text", "bind": "treated.by", "format": "{}"}
        ])))
        .unwrap_err()
        .to_string();
        assert!(e.contains("treated.by") && e.contains("treating.by"), "{e}");
    }

    #[test]
    fn the_builtin_dashboard_shows_the_speed_and_the_gear_in_words() {
        // (2026-12-08) The speed and the gear of the vehicle the character sits in, at the
        // bottom left; nothing of them on foot, where the bindings read null.
        let profile = builtin();
        let engine = crate::locale::Catalog::engine();
        let keys = |_: &str| None;
        let words = |lookup: &dyn Fn(&str) -> Value, lang: &str| -> Vec<String> {
            let texts = (&engine, lang.to_string());
            evaluate(
                profile.as_ref(),
                ViewKind::First,
                lookup,
                &keys,
                &texts,
                &[],
            )
            .into_iter()
            .filter(|s| s.drawn)
            .filter_map(|s| s.text)
            .collect()
        };
        for (lang, reverse, neutral, third) in [
            ("en", "Reverse", "Neutral", "Gear 3"),
            ("nl-BE", "Achteruit", "Vrij", "Versnelling 3"),
        ] {
            for (gear, said) in [(-1.0, reverse), (0.0, neutral), (3.0, third)] {
                let lookup = values([
                    ("vehicle.speed_kmh", json!(72.4)),
                    ("vehicle.gear", json!(gear)),
                ]);
                let shown = words(&lookup, lang);
                assert!(
                    shown.contains(&said.to_string()) && shown.contains(&"72 km/h".to_string()),
                    "{lang}, gear {gear}: {shown:?}"
                );
            }
        }
        let on_foot = |_: &str| Value::Null;
        assert!(
            !words(&on_foot, "en").iter().any(|w| w.contains("km/h")),
            "nothing of a vehicle on foot"
        );
    }

    #[test]
    fn the_builtin_profile_parses_and_reads_only_known_bindings() {
        let profile = Profile::parse(builtin_text(), "builtin").unwrap();
        assert_eq!(profile.id, BUILTIN_ID);
        assert!(profile.widgets.len() > 8);
        for bind in profile.binds() {
            assert!(binding_kind(bind).is_some(), "{bind}");
        }
        assert_eq!(*builtin(), profile);
        // Every key it names is the engine's own, in every language the engine ships.
        let engine = crate::locale::Catalog::engine();
        let keys = profile.keys();
        assert!(keys.len() >= 12, "{keys:?}");
        for lang in engine.languages() {
            for key in &keys {
                let (text, found) = engine.text(&lang, key, &|_| None);
                assert_eq!(
                    found,
                    crate::locale::Fallback::Language,
                    "{lang} {key}: {text}"
                );
            }
        }
        assert_eq!(
            profile.display_name(&(&engine, "nl-BE".to_string())),
            "Ingebouwd"
        );
        // The death screen by key, in English and in Dutch.
        let lookup = values([
            ("health.down", json!(true)),
            ("health.dead", json!(true)),
            ("death.killer", json!("Scout")),
            ("death.killer_m", json!(42.0)),
        ]);
        let keys = |_: &str| None;
        for (lang, dead, away, restart) in [
            ("en", "YOU ARE DEAD", "42 M AWAY", "PRESS ENTER TO RESTART"),
            (
                "nl-BE",
                "JE BENT DOOD",
                "42 M VER",
                "DRUK OP ENTER OM OPNIEUW TE BEGINNEN",
            ),
            ("de", "YOU ARE DEAD", "42 M AWAY", "PRESS ENTER TO RESTART"),
        ] {
            let texts = (&engine, lang.to_string());
            let shown = evaluate(&profile, ViewKind::First, &lookup, &keys, &texts, &[]);
            let words: Vec<&str> = shown.iter().filter_map(|s| s.text.as_deref()).collect();
            assert!(words.contains(&dead), "{lang}: {words:?}");
            assert!(words.contains(&away), "{lang}: {words:?}");
            // Only the dead one's words: a character down and alive is not told it is dead,
            // nor asked to restart, and the dead one is not told it is down.
            let drawn: Vec<&str> = shown
                .iter()
                .filter(|s| s.drawn)
                .filter_map(|s| s.text.as_deref())
                .collect();
            assert!(drawn.contains(&restart), "{lang}: {drawn:?}");
            assert!(
                drawn.iter().all(|w| {
                    !w.contains("ARE DOWN")
                        && !w.contains("LIGT NEER")
                        && !w.contains("STABILISED")
                        && !w.contains("GESTABILISEERD")
                        && !w.contains("BLEED OUT")
                        && !w.contains("BLOEDT")
                }),
                "{lang}: {drawn:?}"
            );
        }
        // The one down and alive: its own words with the clock, in English and in Dutch;
        // stabilised (the clock reads null), it says so instead; the dead one's words stay away.
        let down = |dies_in: Value| {
            values([
                ("health.down", json!(true)),
                ("health.dead", json!(false)),
                ("health.down_dies_in_s", dies_in),
                ("death.killer", json!("Scout")),
                ("death.killer_m", json!(12.0)),
            ])
        };
        let drawn = |lookup: &dyn Fn(&str) -> Value, lang: &str| -> Vec<String> {
            let texts = (&engine, lang.to_string());
            evaluate(&profile, ViewKind::First, lookup, &keys, &texts, &[])
                .iter()
                .filter(|s| s.drawn)
                .filter_map(|s| s.text.clone())
                .collect()
        };
        for (lang, down_word, by, away, clock, stabilised) in [
            (
                "en",
                "YOU ARE DOWN",
                "DOWNED BY Scout",
                "12 M AWAY",
                "YOU BLEED OUT IN 10 S",
                "DOWN, STABILISED: SOMEONE MUST REVIVE YOU",
            ),
            (
                "nl-BE",
                "JE LIGT NEER",
                "NEERGEHAALD DOOR Scout",
                "12 M VER",
                "JE BLOEDT UIT OVER 10 S",
                "NEER, GESTABILISEERD: IEMAND MOET JE WEER OPRICHTEN",
            ),
        ] {
            let words = drawn(&down(json!(10.0)), lang);
            for word in [down_word, by, away, clock] {
                assert!(words.iter().any(|w| w == word), "{lang} {word}: {words:?}");
            }
            assert!(
                !words.iter().any(|w| {
                    w.contains("DEAD")
                        || w.contains("DOOD")
                        || w.contains("STABILISED")
                        || w.contains("GESTABILISEERD")
                        || w.contains("RESTART")
                        || w.contains("BEGINNEN")
                }),
                "{lang}: {words:?}"
            );
            let words = drawn(&down(Value::Null), lang);
            assert!(
                words.iter().any(|w| w == down_word) && words.iter().any(|w| w == stabilised),
                "{lang}: {words:?}"
            );
            assert!(!words.iter().any(|w| w == clock), "{lang}: {words:?}");
        }
        // Notices are drawn by the built-in profile: the messages showing, top centre.
        assert!(
            profile
                .widgets
                .iter()
                .any(|w| matches!(w.kind, Kind::Notices { .. })),
            "the built-in profile shows the notices"
        );
        // The magazine by feel through a band's key: full only of a full magazine (a share
        // of 1), nearly full from three quarters up (2026-12-08: until then one shot of a full
        // magazine read full).
        let texts = (&engine, "nl-BE".to_string());
        assert_eq!(
            profile.magazine_feel(1.0, &texts).as_deref(),
            Some("MAGAZIJN VOL")
        );
        assert_eq!(
            profile.magazine_feel(0.9, &texts).as_deref(),
            Some("MAGAZIJN BIJNA VOL")
        );
        assert_eq!(
            profile.magazine_feel(0.75, &texts).as_deref(),
            Some("MAGAZIJN BIJNA VOL")
        );
        assert_eq!(
            profile.magazine_feel(0.2, &texts).as_deref(),
            Some("MAGAZIJN SCHRAAL")
        );
        assert_eq!(profile.magazine_feel(f64::NAN, &texts), None);
    }

    #[test]
    fn words_by_key_take_arguments_and_roles_are_read() {
        let p = parse(&profile(json!([
            {"kind": "text", "bind": "death.killer", "format": {"key": "hud.killed_by"}},
            {"kind": "text", "bind": "weapon.pouch.full", "color": [1, 0.59, 0.35, 1], "role": "warning",
             "format": {"key": "hud.pouch.full_partly", "args": {"partly": {"bind": "weapon.pouch.partly"}, "n": 3}}},
            {"kind": "bar", "bind": "health.share", "role": "health"},
            {"kind": "icon", "bind": "stance", "image": "a.png", "role": "nope"}
        ])))
        .unwrap_err();
        assert!(
            p.to_string()
                .contains("widgets[3].role: \"nope\" is not a role; the roles are friend, foe"),
            "{p}"
        );
        let p = parse(&profile(json!([
            {"kind": "text", "bind": "death.killer", "format": {"key": "hud.killed_by"}},
            {"kind": "text", "bind": "weapon.pouch.full", "color": [1, 0.59, 0.35, 1], "role": "warning",
             "format": {"key": "hud.pouch.full_partly", "args": {"partly": {"bind": "weapon.pouch.partly"}, "n": 3}}},
            {"kind": "bar", "bind": "health.share", "role": "health"},
            {"kind": "icon", "bind": "stance", "image": "a.png", "role": "friend"},
            {"kind": "text", "format": {"key": "x.y", "args": {"value": 5}}},
            {"kind": "text", "format": {"key": "x.z", "args": {"who": "Scout"}}}
        ])))
        .unwrap();
        assert_eq!(
            p.widgets[1].kind.color_role(),
            Some(([1.0, 0.59, 0.35, 1.0], Some(Role::Warning)))
        );
        assert_eq!(p.widgets[0].kind.color_role(), Some((DEFAULT_COLOR, None)));
        let keys: Vec<String> = p.keys().into_iter().collect();
        assert_eq!(
            keys,
            ["hud.killed_by", "hud.pouch.full_partly", "x.y", "x.z"]
        );
        let lookup = values([
            ("death.killer", json!("Scout")),
            ("weapon.pouch.full", json!(2)),
            ("weapon.pouch.partly", json!(1)),
        ]);
        let none = |_: &str| None;
        let shown = evaluate(&p, ViewKind::First, &lookup, &none, &Show, &[]);
        assert_eq!(
            shown[0].text.as_deref(),
            Some("[hud.killed_by: value=Scout]")
        );
        assert_eq!(
            shown[1].text.as_deref(),
            Some("[hud.pouch.full_partly: value=2 n=3 partly=1]")
        );
        // `value` is the bound value, never an argument's; a literal argument is as written.
        assert_eq!(shown[4].text.as_deref(), Some("[x.y: value=]"));
        assert_eq!(shown[5].text.as_deref(), Some("[x.z: value= who=Scout]"));
        assert_eq!(p.widgets[5].kind.name(), "text");
        for (widgets, expect) in [
            (
                json!([{"kind": "text", "format": {"key": "bad key"}}]),
                "widgets[0].format.key: \"bad key\" is not a plain key",
            ),
            (
                json!([{"kind": "text", "format": {"key": "a.b", "args": {"who": {"bind": "nope"}}}}]),
                "widgets[0].format.args.who: binds \"nope\"",
            ),
            (
                json!([{"kind": "text", "format": {"key": "a.b", "args": {"bad name": 1}}}]),
                "widgets[0].format.args.bad name: \"bad name\" is not a placeholder's name",
            ),
            (
                json!([{"kind": "text", "format": {"key": "a.b", "args": {"who": {"x": 1}}}}]),
                "widgets[0].format.args.who: is an object",
            ),
            (
                json!([{"kind": "text", "format": {"key": "a.b", "args": 3}}]),
                "widgets[0].format.args: must be an object",
            ),
            (
                json!([{"kind": "text", "format": {"key": "a.b", "other": 1}}]),
                "widgets[0].format.other: is not a field of a text by key",
            ),
            (
                json!([{"kind": "text", "format": {"args": {}}}]),
                "widgets[0].format: is an object without a `key`",
            ),
            (
                json!([{"kind": "text", "format": 3}]),
                "widgets[0].format: must be text or {",
            ),
            (
                json!([{"kind": "text", "format": {"key": "a.b", "args": {"a": 1, "b": 1, "c": 1, "d": 1, "e": 1, "f": 1, "g": 1, "h": 1, "i": 1}}}]),
                "names more than 8 arguments",
            ),
        ] {
            let error = parse(&profile(widgets.clone())).unwrap_err().to_string();
            assert!(error.contains(expect), "{widgets}: {error}");
        }
        // The profile's name by key, and the words as a file writes them.
        let p = parse(&json!({"id": "a", "name": {"key": "menu.resume"}, "widgets": []})).unwrap();
        assert_eq!(
            p.name,
            Words::Key {
                key: "menu.resume".into(),
                args: BTreeMap::new()
            }
        );
        assert_eq!(p.name.to_value(), json!({"key": "menu.resume"}));
        assert_eq!(Words::Literal("x".into()).to_value(), json!("x"));
        assert_eq!(p.keys(), ["menu.resume".to_string()].into_iter().collect());
        let error = parse(&json!({"id": "a", "name": {"keys": "menu.resume"}, "widgets": []}))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("name.keys: is not a field of a text by key"),
            "{error}"
        );
    }

    #[test]
    fn a_wrong_field_is_an_error_naming_the_file_the_widget_and_the_valid_values() {
        let cases = [
            (
                json!([{"kind": "dial"}]),
                "widgets[0].kind: \"dial\" is not a widget kind; the kinds are text, icon, bar",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "anchor": "middle"}]),
                "widgets[0].anchor: \"middle\" is not an anchor; the anchors are top_left, top",
            ),
            (
                json!([{"kind": "text", "bind": "stance"}, {"kind": "text", "bind": "ammo"}]),
                "widgets[1].bind: \"ammo\" is not a binding; the bindings are weapon.name",
            ),
            (
                json!([{"kind": "screen_effect", "bind": "health.share", "effect": "glow"}]),
                "widgets[0].effect: \"glow\" is not an effect; the effects are vignette, veil",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "colour": [1, 1, 1]}]),
                "widgets[0].colour: is not a field of a text widget; the fields are kind",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "size": -1}]),
                "widgets[0].size: -1 is outside 0.0005 to 2",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "color": [2, 0, 0]}]),
                "widgets[0].color[0]: 2 is outside 0 to 1",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "format": "{nope}"}]),
                "widgets[0].format: {nope} is not a placeholder",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "bands": [[1, "x"]]}]),
                "widgets[0].bind: \"stance\" is not a number, which bands turn into words",
            ),
            (
                json!([{"kind": "bar", "bind": "stance"}]),
                "widgets[0].bind: \"stance\" is not a number; a bar widget reads",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "when": {"bind": "stance", "op": "=", "value": 1}}]),
                "widgets[0].when.op: \"=\" is not an operator; the operators are ==, !=",
            ),
            (
                json!([{"kind": "icon", "bind": "stance", "images": {"stand": "../x.png"}}]),
                "widgets[0].images.stand: \"../x.png\" is not an image path",
            ),
            (
                json!([{"kind": "prompt", "bind": "interact.prompt"}]),
                "widgets[0]: a prompt widget needs a `key_action`",
            ),
            (
                json!([{"kind": "text", "bind": "stance", "views": ["second"]}]),
                "widgets[0].views[0]: \"second\" is not a view; the views are first, third",
            ),
            (
                json!([{"kind": "screen_effect", "bind": "health.share", "effect": "veil",
                        "curve": [[1, 0], [0, 1]]}]),
                "widgets[0].curve[1]: the values of a curve must rise",
            ),
        ];
        for (widgets, expect) in cases {
            let error = parse(&profile(widgets.clone())).unwrap_err().to_string();
            assert!(error.contains("hud/test.json"), "{error}");
            assert!(error.contains(expect), "{widgets}: {error}");
        }
    }

    #[test]
    fn a_wrong_profile_is_refused_as_a_whole() {
        let bad = |value: Value, expect: &str| {
            let error = parse(&value).unwrap_err().to_string();
            assert!(error.contains(expect), "{value}: {error}");
        };
        bad(json!([]), "a profile is an object");
        bad(json!({"widgets": []}), "id: is missing");
        bad(
            json!({"id": "a b", "widgets": []}),
            "id: \"a b\" is not a plain name",
        );
        bad(json!({"id": "a"}), "widgets: is missing");
        bad(
            json!({"id": "a", "widgets": [], "extra": 1}),
            "extra: is not a field of a profile",
        );
        bad(
            json!({"gamecraft_hud": 9, "id": "a", "widgets": []}),
            "gamecraft_hud",
        );
        let many: Vec<Value> = (0..=MAX_WIDGETS)
            .map(|_| json!({"kind": "text", "format": "x"}))
            .collect();
        bad(json!({"id": "a", "widgets": many}), "at most 64");
        assert!(Profile::parse("{", "f.json").is_err());
        assert!(Profile::parse(&" ".repeat(MAX_PROFILE_BYTES + 1), "f.json").is_err());
    }

    #[test]
    fn every_widget_kind_parses_with_its_fields() {
        let p = parse(&profile(json!([
            {"kind": "text", "anchor": "bottom_right", "offset": [-0.02, -0.06], "size": 0.022,
             "bind": "weapon.mode", "format": "{upper}", "color": [0.85, 0.85, 0.8, 0.9],
             "views": ["first"]},
            {"kind": "icon", "anchor": "bottom_left", "bind": "stance",
             "images": {"stand": "ui/hud/stand.png"}},
            {"kind": "bar", "anchor": "top", "bind": "health.share", "range": [0, 1],
             "length": 0.3, "vertical": true},
            {"kind": "compass_tape", "anchor": "top", "bind": "heading_deg", "span_deg": 120,
             "labels": false},
            {"kind": "prompt", "anchor": "center", "bind": "interact.prompt",
             "key_action": "interact"},
            {"kind": "marker", "anchor": "center", "bind": "hit.marker_s", "fade_s": 0.2},
            {"kind": "arc", "bind": "throw.arc", "size": 0.006, "color": [1, 0.8, 0.2, 0.9],
             "role": "warning"},
            {"kind": "screen_effect", "effect": "blur", "bind": "health.bleeding",
             "curve": [[0, 0], [1, 0.6]]},
            {"kind": "notices", "anchor": "top", "offset": [0, 0.1], "size": 0.026, "lines": 2,
             "fade_s": 1, "color": [1, 1, 1, 0.9], "role": "warning", "backing": [0, 0, 0, 0.5]},
            {"kind": "text", "format": "Static", "when": {"all": [
                {"bind": "stance", "op": "!=", "value": null},
                {"any": [{"bind": "health.share", "op": "<", "value": 0.5}]}]}}
        ])))
        .unwrap();
        let kinds: Vec<&str> = p.widgets.iter().map(|w| w.kind.name()).collect();
        let mut expect: Vec<&str> = KIND_NAMES.to_vec();
        expect.push("text");
        assert_eq!(kinds, expect);
        assert_eq!(p.widgets[0].anchor, Anchor::BottomRight);
        assert_eq!(p.widgets[0].views, vec![ViewKind::First]);
        assert_eq!(p.images(), vec!["ui/hud/stand.png"]);
        // The arc: its colour and role, as any kind's.
        assert_eq!(
            p.widgets[6].kind.color_role(),
            Some(([1.0, 0.8, 0.2, 0.9], Some(Role::Warning)))
        );
        assert_eq!(p.widgets[6].size, 0.006);
        assert_eq!(
            p.widgets[8].kind.color_role(),
            Some(([1.0, 1.0, 1.0, 0.9], Some(Role::Warning)))
        );
        assert!(matches!(
            &p.widgets[8].kind,
            Kind::Notices {
                lines: 2,
                fade_s: 1.0,
                backing: Some([0.0, 0.0, 0.0, 0.5]),
                ..
            }
        ));
        assert_eq!(
            p.binds(),
            vec![
                "heading_deg",
                "health.bleeding",
                "health.share",
                "hit.marker_s",
                "interact.prompt",
                "stance",
                "throw.arc",
                "weapon.mode"
            ]
        );
    }

    #[test]
    fn an_arc_widget_reads_the_points_of_its_binding_and_nothing_else_does() {
        let p = parse(&profile(json!([
            {"kind": "arc", "bind": "throw.arc"}
        ])))
        .unwrap();
        assert_eq!(p.widgets[0].size, 0.006, "a dot's thickness by default");
        assert_eq!(
            p.widgets[0].kind.color_role(),
            Some(([1.0, 1.0, 1.0, 0.9], None))
        );
        // The points of its binding, as they are; fewer than two draws nothing.
        let shown = |points: Value| {
            evaluate(
                &p,
                ViewKind::Third,
                &values([("throw.arc", points)]),
                &|_| None,
                &Show,
                &[],
            )
            .remove(0)
        };
        let arc = shown(json!([
            [0.0, 1.25, -1.0],
            [0.0, 1.5, -1.5],
            [0.0, 1.45, -2.0]
        ]));
        assert!(arc.drawn);
        assert_eq!(
            arc.points,
            [[0.0, 1.25, -1.0], [0.0, 1.5, -1.5], [0.0, 1.45, -2.0]]
        );
        assert_eq!(
            arc.value,
            json!([[0.0, 1.25, -1.0], [0.0, 1.5, -1.5], [0.0, 1.45, -2.0]])
        );
        // One point is reported, though it draws nothing.
        let one = shown(json!([[0.0, 1.25, -1.0]]));
        assert!(!one.drawn);
        assert_eq!(one.points, [[0.0, 1.25, -1.0]]);
        let none = shown(Value::Null);
        assert!(!none.drawn && none.points.is_empty());
        // A malformed point is left out, not a panic.
        let ragged = shown(json!([
            [0.0, 1.25],
            ["x", 1, 2, 3],
            [0.0, 1.25, -1.0],
            [0.0, 1.5, -1.5]
        ]));
        assert_eq!(ragged.points, [[0.0, 1.25, -1.0], [0.0, 1.5, -1.5]]);
        assert!(ragged.drawn);
        // Only a list of points feeds it, and only it reads one.
        let bad = |widgets: Value| parse(&profile(widgets)).unwrap_err().to_string();
        let e = bad(json!([{"kind": "arc", "bind": "throw.charge"}]));
        assert!(
            e.contains("\"throw.charge\" is not a list of points; a arc widget reads"),
            "{e}"
        );
        let e = bad(json!([{"kind": "bar", "bind": "throw.arc", "range": [0, 1], "length": 0.2}]));
        assert!(
            e.contains("\"throw.arc\" is not a number; a bar widget reads"),
            "{e}"
        );
        let e = bad(json!([{"kind": "text", "bind": "throw.arc"}]));
        assert!(
            e.contains("is a list of points, which only an arc widget reads"),
            "{e}"
        );
        let e = bad(json!([{"kind": "arc", "color": [1, 0, 0, 1]}]));
        assert!(e.contains("a arc widget needs a `bind`"), "{e}");
        let e = bad(json!([{"kind": "arc", "bind": "throw.arc", "fade_s": 1}]));
        assert!(e.contains("fade_s: is not a field of a arc widget"), "{e}");
    }

    fn values<const N: usize>(pairs: [(&str, Value); N]) -> impl Fn(&str) -> Value {
        let map: BTreeMap<String, Value> =
            pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        move |name: &str| map.get(name).cloned().unwrap_or(Value::Null)
    }

    /// A translator for a test: the key with its arguments.
    struct Show;

    impl Translate for Show {
        fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
            let args: Vec<String> = args
                .iter()
                .map(|(n, v)| format!("{n}={}", display(v)))
                .collect();
            format!("[{key}: {}]", args.join(" "))
        }
    }

    #[test]
    fn text_formats_bands_and_decimals() {
        assert_eq!(
            apply_format("{upper}", &json!("semi"), &|_| Value::Null),
            "SEMI"
        );
        assert_eq!(
            apply_format("{} / {}", &json!(3), &|_| Value::Null),
            "3 / 3"
        );
        assert_eq!(
            apply_format("{1} m", &json!(2.345), &|_| Value::Null),
            "2.3 m"
        );
        assert_eq!(apply_format("{0}", &json!(2.5), &|_| Value::Null), "2");
        assert_eq!(apply_format("{{{}}}", &json!(4), &|_| Value::Null), "{4}");
        assert_eq!(
            apply_format("{1}", &json!("text"), &|_| Value::Null),
            "text"
        );
        let other = |n: &str| {
            if n == "stance" {
                json!("prone")
            } else {
                Value::Null
            }
        };
        assert_eq!(apply_format("{} {stance}", &json!(1), &other), "1 prone");
        assert_eq!(display(&json!(0.5)), "0.5");
        assert_eq!(display(&json!(12.0)), "12");
        assert_eq!(display(&json!(true)), "true");
        assert_eq!(display(&Value::Null), "");
    }

    /// A number that rounds to zero has no sign: a parked vehicle reads a speed of -2e-10,
    /// and the HUD said "-0 km/h" (the dashboard of the engine and a pack's own alike) until
    /// the first metre was driven. What does not round to zero keeps its sign.
    #[test]
    fn a_number_that_rounds_to_zero_has_no_sign() {
        for (format, value, expected) in [
            ("{0} km/h", json!(-2.2e-10), "0 km/h"),
            ("{0} km/h", json!(0.0), "0 km/h"),
            ("{0} km/h", json!(-0.0), "0 km/h"),
            ("{2}", json!(-0.004), "0.00"),
            ("{1}", json!(-0.04), "0.0"),
            ("{}", json!(-2.2e-10), "0"),
            ("{}", json!(-0.004), "0"),
        ] {
            assert_eq!(
                apply_format(format, &value, &|_| Value::Null),
                expected,
                "{format} of {value}"
            );
        }
        assert_eq!(display(&json!(-0.0)), "0");
        assert_eq!(display(&json!(-0.004)), "0");
        // What does not round to zero keeps its sign.
        assert_eq!(
            apply_format("{0} km/h", &json!(-3.0), &|_| Value::Null),
            "-3 km/h"
        );
        assert_eq!(apply_format("{1}", &json!(-0.06), &|_| Value::Null), "-0.1");
        assert_eq!(display(&json!(-0.5)), "-0.5");
        assert_eq!(display(&json!(-12.0)), "-12");
        // Text is text.
        assert_eq!(display(&json!("-0")), "-0");
    }

    #[test]
    fn a_curve_is_piecewise_linear_and_clamped() {
        let curve = [[0.0, 0.0], [1.0, 0.6]];
        assert_eq!(curve_strength(&curve, &json!(-1)), Some(0.0));
        assert!((curve_strength(&curve, &json!(0.5)).unwrap() - 0.3).abs() < 1e-12);
        assert_eq!(curve_strength(&curve, &json!(7)), Some(0.6));
        assert_eq!(curve_strength(&[], &json!(true)), Some(1.0));
        assert_eq!(curve_strength(&[], &json!(2)), Some(1.0));
        assert_eq!(curve_strength(&curve, &json!("x")), None);
        assert_eq!(curve_strength(&curve, &Value::Null), None);
    }

    #[test]
    fn conditions_compare_as_scenarios_do() {
        let lookup = values([
            ("health.share", json!(0.4)),
            ("weapon.mode", json!("semi")),
            ("weapon.reloading", json!(true)),
        ]);
        let holds = |c: Value| {
            let p = parse(&profile(
                json!([{"kind": "text", "format": "x", "when": c}]),
            ))
            .unwrap();
            p.widgets[0].when.as_ref().unwrap().holds(&lookup)
        };
        assert!(holds(
            json!({"bind": "health.share", "op": "<", "value": 0.5})
        ));
        assert!(!holds(
            json!({"bind": "health.share", "op": ">=", "value": 0.5})
        ));
        assert!(holds(
            json!({"bind": "weapon.mode", "op": "==", "value": "semi"})
        ));
        assert!(holds(
            json!({"bind": "weapon.reloading", "op": "==", "value": true})
        ));
        // Another type: not equal.
        assert!(holds(
            json!({"bind": "weapon.mode", "op": "!=", "value": 3})
        ));
        assert!(!holds(
            json!({"bind": "weapon.mode", "op": "<", "value": 3})
        ));
        // A binding without a value is null.
        assert!(holds(json!({"bind": "stance", "op": "==", "value": null})));
        assert!(!holds(
            json!({"bind": "stance", "op": "==", "value": "stand"})
        ));
        assert!(holds(json!({"all": []})));
        assert!(!holds(json!({"any": []})));
        assert!(holds(json!({"any": [
            {"bind": "stance", "op": "==", "value": "x"},
            {"bind": "weapon.reloading", "op": "==", "value": true}]})));
    }

    #[test]
    fn a_widget_bound_to_null_is_not_drawn_and_the_rest_show_what_they_read() {
        let p = parse(&profile(json!([
            {"kind": "text", "bind": "weapon.mode", "format": "{upper}"},
            {"kind": "text", "bind": "weapon.magazine.share",
             "bands": [[0.75, "FULL"], [0.35, "ABOUT HALF"], [0.0001, "ALMOST EMPTY"], [0, "EMPTY"]]},
            {"kind": "icon", "bind": "stance", "images": {"stand": "a.png", "crouch": "b.png"}},
            {"kind": "bar", "bind": "health.share", "range": [0, 2]},
            {"kind": "prompt", "bind": "interact.prompt", "key_action": "interact"},
            {"kind": "marker", "bind": "hit.marker_s", "fade_s": 0.4},
            {"kind": "screen_effect", "effect": "vignette", "bind": "damage.flash_s",
             "curve": [[0, 0], [0.4, 0.5]]},
            {"kind": "text", "bind": "weapon.pouch.full", "format": "{0} FULL"},
            {"kind": "text", "bind": "weapon.mode", "format": "FIRST", "views": ["third"]},
            {"kind": "text", "bind": "weapon.mode", "format": "SAFE ONLY",
             "when": {"bind": "weapon.mode", "op": "==", "value": "safe"}}
        ])))
        .unwrap();
        let lookup = values([
            ("weapon.mode", json!("semi")),
            ("weapon.magazine.share", json!(0.5)),
            ("stance", json!("crouch")),
            ("health.share", json!(1.0)),
            ("interact.prompt", json!("Search")),
            ("hit.marker_s", json!(0.1)),
            ("damage.flash_s", json!(0.2)),
        ]);
        let keys = |action: &str| (action == "interact").then(|| "F".to_string());
        let texts = (&crate::locale::Catalog::engine(), "en".to_string());
        let shown = evaluate(&p, ViewKind::First, &lookup, &keys, &texts, &[]);
        assert_eq!(shown.len(), 10);
        assert_eq!(shown[0].text.as_deref(), Some("SEMI"));
        assert_eq!(shown[1].text.as_deref(), Some("ABOUT HALF"));
        assert_eq!(shown[2].image.as_deref(), Some("b.png"));
        assert_eq!(shown[3].strength, Some(0.5));
        assert_eq!(shown[4].text.as_deref(), Some("Search"));
        assert_eq!(shown[4].key.as_deref(), Some("F"));
        assert!((shown[5].strength.unwrap() - 0.75).abs() < 1e-12);
        assert!((shown[6].strength.unwrap() - 0.25).abs() < 1e-12);
        assert!(!shown[7].drawn, "null binding");
        assert!(!shown[8].drawn, "third person only");
        assert!(!shown[9].drawn, "its condition fails");
        assert!(shown.iter().take(7).all(|s| s.drawn));
        let third = evaluate(&p, ViewKind::Third, &lookup, &keys, &texts, &[]);
        assert!(third[8].drawn);
        // Nothing bound: nothing drawn but a text of its own words.
        let none = evaluate(&p, ViewKind::First, &values([]), &keys, &texts, &[]);
        assert!(none.iter().all(|s| !s.drawn));
    }

    #[test]
    fn a_widget_may_bind_a_world_variable_and_a_bad_one_names_the_field() {
        assert_eq!(binding_kind("var.score"), Some(BindKind::Any));
        assert_eq!(
            binding_kind("var.a b"),
            Some(BindKind::Any),
            "as the world names them"
        );
        assert_eq!(binding_kind("var"), None);
        assert_eq!(binding_kind("vars.score"), None);
        let long = format!("var.{}", "x".repeat(200));
        assert_eq!(binding_kind(&long), Some(BindKind::Any));
        let too_long = format!("var.{}", "x".repeat(201));
        assert_eq!(binding_kind(&too_long), None);
        assert!(
            binding_names(None).contains("var.<name>"),
            "{}",
            binding_names(None)
        );
        assert!(
            binding_names(Some(NUMERIC)).contains("var.<name>"),
            "a variable may be a number"
        );
        let p = parse(&profile(json!([
            {"kind": "text", "bind": "var.score", "format": "SCORE {}"},
            {"kind": "bar", "bind": "var.health_share", "range": [0, 1], "length": 0.2},
            {"kind": "icon", "bind": "var.stance_word", "images": {"up": "a.png"}, "image": "b.png"},
            {"kind": "text", "bind": "var.level", "format": "{upper}",
             "when": {"bind": "var.level", "op": ">", "value": 1}},
            {"kind": "text", "bind": "stance", "format": "LIVES {var.lives}"},
            {"kind": "text", "format": {"key": "x.y"}, "bind": "var.who"},
            {"kind": "text", "bind": "var.score",
             "bands": [[5, {"key": "x.z", "args": {"other": {"bind": "var.other"}}}]]}
        ])))
        .unwrap();
        // The widgets' and their conditions' bindings, each once (a format's placeholder
        // and an argument's binding are read too, but not listed here, as before).
        assert_eq!(
            p.binds(),
            vec![
                "stance",
                "var.health_share",
                "var.level",
                "var.score",
                "var.stance_word",
                "var.who"
            ]
        );
        for (bind, expect) in [
            (
                json!("var"),
                "widgets[0].bind: \"var\" is not a binding; the bindings are",
            ),
            (json!("var."), "widgets[0].bind: `var.` names no variable"),
            (
                json!("var.   "),
                "widgets[0].bind: `var.   ` names no variable",
            ),
            (
                json!(format!("var.{}", "x".repeat(201))),
                "widgets[0].bind: is longer than 200 characters",
            ),
        ] {
            let widgets = json!([{"kind": "text", "bind": bind, "format": "x"}]);
            let error = parse(&profile(widgets.clone())).unwrap_err().to_string();
            assert!(error.contains(expect), "{widgets}: {error}");
        }
        let count = parse(&profile(json!([
            {"kind": "bar", "bind": "var.score", "range": [0, 1]}
        ])))
        .unwrap()
        .widgets
        .len();
        assert_eq!(count, 1, "a variable may be a number: a bar takes one");
        // What they show for the values the engine reads.
        let lookup = values([
            ("var.score", json!(12.0)),
            ("var.health_share", json!(0.25)),
            ("var.stance_word", json!("up")),
            ("var.level", json!(2.0)),
            ("var.lives", json!(3)),
            ("var.who", json!("Scout")),
            ("var.other", json!(4)),
            ("stance", json!("stand")),
        ]);
        let none = |_: &str| None;
        let shown = evaluate(&p, ViewKind::First, &lookup, &none, &Show, &[]);
        assert_eq!(
            (
                shown[0].value.clone(),
                shown[0].text.as_deref(),
                shown[0].drawn
            ),
            (json!(12.0), Some("SCORE 12"), true)
        );
        assert_eq!((shown[1].strength, shown[1].drawn), (Some(0.25), true));
        assert_eq!(
            (shown[2].image.as_deref(), shown[2].drawn),
            (Some("a.png"), true)
        );
        assert_eq!(shown[3].text.as_deref(), Some("2"), "its condition holds");
        assert_eq!(shown[4].text.as_deref(), Some("LIVES 3"));
        assert_eq!(shown[5].text.as_deref(), Some("[x.y: value=Scout]"));
        assert_eq!(
            (shown[6].text.as_deref(), shown[6].text_key.as_deref()),
            (Some("[x.z: value=12 other=4]"), Some("x.z")),
            "a band's key for a number variable"
        );
        // Absent: null and not drawn. A text where a bar wants a number: not drawn; a
        // number where a prompt wants words: not drawn; an icon takes any value's reading.
        let other = values([
            ("var.score", json!("many")),
            ("var.health_share", json!("a quarter")),
            ("var.stance_word", json!(true)),
            ("var.level", json!(1.0)),
            ("var.lives", json!(3)),
        ]);
        let shown = evaluate(&p, ViewKind::First, &other, &none, &Show, &[]);
        assert_eq!(
            (
                shown[0].value.clone(),
                shown[0].text.as_deref(),
                shown[0].drawn
            ),
            (json!("many"), Some("SCORE many"), true)
        );
        assert_eq!((shown[1].strength, shown[1].drawn), (None, false));
        assert_eq!(
            shown[2].image.as_deref(),
            Some("b.png"),
            "a value without an image of its own falls back on `image`"
        );
        assert!(!shown[3].drawn, "1 is not above 1");
        assert!(shown[5].value.is_null() && !shown[5].drawn);
        assert!(!shown[6].drawn, "a band wants a number");
    }

    #[test]
    fn a_notices_widget_parses_its_fields_and_refuses_what_is_wrong() {
        let p = parse(&profile(json!([{"kind": "notices"}]))).unwrap();
        assert!(matches!(
            &p.widgets[0].kind,
            Kind::Notices {
                lines: DEFAULT_NOTICE_LINES,
                fade_s: DEFAULT_FADE_S,
                color: DEFAULT_COLOR,
                role: None,
                backing: None,
            }
        ));
        assert_eq!(p.widgets[0].anchor, Anchor::TopLeft);
        assert_eq!(p.widgets[0].bind, None);
        for (widget, expect) in [
            (
                json!({"kind": "notices", "lines": 0}),
                "widgets[0].lines: 0 is outside 1 to 8",
            ),
            (
                json!({"kind": "notices", "lines": 9}),
                "widgets[0].lines: 9 is outside 1 to 8",
            ),
            (
                json!({"kind": "notices", "lines": "three"}),
                "widgets[0].lines: must be a number from 1 to 8, got \"three\"",
            ),
            (
                json!({"kind": "notices", "fade_s": -1}),
                "widgets[0].fade_s: -1 is outside 0 to 60",
            ),
            (
                json!({"kind": "notices", "fade_s": 61}),
                "widgets[0].fade_s: 61 is outside 0 to 60",
            ),
            (
                json!({"kind": "notices", "bind": "var.score"}),
                "widgets[0].bind: a notices widget reads no binding; it shows the messages \
                 showing for the character",
            ),
            (
                json!({"kind": "notices", "role": "nope"}),
                "widgets[0].role: \"nope\" is not a role; the roles are friend, foe",
            ),
            (
                json!({"kind": "notices", "bands": [[1, "x"]]}),
                "widgets[0].bands: is not a field of a notices widget; the fields are kind, \
                 anchor, offset, size, bind, when, views, lines, fade_s, color, role, backing",
            ),
        ] {
            let error = parse(&profile(json!([widget.clone()])))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expect), "{widget}: {error}");
        }
        // What it shows: the notices of the character, the newest first, at most `lines`.
        let p = parse(&profile(json!([
            {"kind": "notices", "anchor": "top", "offset": [0, 0.1], "size": 0.026, "lines": 2,
             "role": "health"}
        ])))
        .unwrap();
        let notice = |text: &str, role: Option<Role>, left_s: f64| Notice {
            text: text.into(),
            text_key: None,
            role,
            left_s,
        };
        let notices = [
            notice("first", None, 3.0),
            notice("second", Some(Role::Warning), 2.0),
            notice("third", None, 1.0),
        ];
        let none = |_: &str| None;
        let shown = evaluate(&p, ViewKind::First, &values([]), &none, &Show, &notices);
        assert!(shown[0].drawn);
        assert!(shown[0].value.is_null() && shown[0].text.is_none());
        let lines: Vec<&str> = shown[0].lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(lines, ["third", "second"], "the newest first, at most two");
        assert_eq!(
            (shown[0].lines[0].role, shown[0].lines[1].role),
            (None, Some(Role::Warning))
        );
        assert_eq!(shown[0].lines[0].left_s, 1.0);
        // None showing: not drawn. Its `when` and `views` hold as for any widget.
        let shown = evaluate(&p, ViewKind::First, &values([]), &none, &Show, &[]);
        assert!(!shown[0].drawn && shown[0].lines.is_empty());
        let p = parse(&profile(json!([
            {"kind": "notices", "when": {"bind": "stance", "op": "==", "value": "crouch"}, "views": ["third"]}
        ])))
        .unwrap();
        let shown = evaluate(&p, ViewKind::First, &values([]), &none, &Show, &notices);
        assert!(!shown[0].drawn, "first person only");
        let shown = evaluate(&p, ViewKind::Third, &values([]), &none, &Show, &notices);
        assert!(!shown[0].drawn, "its condition fails");
        let crouch = values([("stance", json!("crouch"))]);
        let shown = evaluate(&p, ViewKind::Third, &crouch, &none, &Show, &notices);
        assert!(shown[0].drawn);
        // A text by key is resolved by the engine; the widget shows the words and the key.
        let p = parse(&profile(json!([{"kind": "notices", "lines": 8}]))).unwrap();
        let keyed = [Notice {
            text: "[a.b: value=]".into(),
            text_key: Some("a.b".into()),
            role: Some(Role::Objective),
            left_s: 0.25,
        }];
        let shown = evaluate(&p, ViewKind::First, &values([]), &none, &Show, &keyed);
        assert_eq!(
            (
                shown[0].lines[0].text_key.as_deref(),
                shown[0].lines[0].role
            ),
            (Some("a.b"), Some(Role::Objective))
        );
        assert_eq!(shown[0].lines.len(), 1);
    }

    #[test]
    fn the_hud_spec_checks_its_paths_and_names() {
        let spec = HudSpec::from_value(&json!({
            "profiles": ["hud/realistic.json", "hud/assisted.json"], "default": "realistic"
        }))
        .unwrap();
        assert_eq!(spec.profiles.len(), 2);
        assert_eq!(spec.default.as_deref(), Some("realistic"));
        assert_eq!(HudSpec::from_value(&spec.to_value()).unwrap(), spec);
        for (bad, expect) in [
            (json!([]), "hud must be an object"),
            (json!({"profile": []}), "hud.profile is not a field"),
            (json!({"profiles": ["x.json"]}), "hud.profiles[0]"),
            (json!({"profiles": ["hud/../x.json"]}), "not a profile file"),
            (
                json!({"profiles": ["hud/a.json", "hud/a.json"]}),
                "listed twice",
            ),
            (json!({"default": "a b"}), "hud.default"),
            (json!({"profiles": 3}), "hud.profiles must be a list"),
        ] {
            let error = HudSpec::from_value(&bad).unwrap_err();
            assert!(error.contains(expect), "{bad}: {error}");
        }
    }

    #[test]
    fn a_later_pack_replaces_a_profile_of_the_same_id() {
        let make = |name: &str| {
            Arc::new(Profile {
                id: "a".into(),
                name: Words::Literal(name.into()),
                inventory_rounds: false,
                widgets: vec![],
            })
        };
        let mut catalog = HudCatalog::default();
        catalog.add_pack("game", &[make("one"), make("two")][..1], Some("a"));
        catalog.add_pack("mod", &[make("three")], None);
        assert_eq!(catalog.profiles.len(), 1);
        assert_eq!(
            catalog.profiles[0].profile.name,
            Words::Literal("three".into())
        );
        assert_eq!(catalog.profiles[0].pack.as_deref(), Some("mod"));
        assert_eq!(catalog.default.as_deref(), Some("a"));
        catalog.check_default("pack.json").unwrap();
        catalog.default = Some("zz".into());
        let error = catalog.check_default("pack.json").unwrap_err().to_string();
        assert!(
            error.contains("hud.default is \"zz\"") && error.contains(": a"),
            "{error}"
        );
    }
}
