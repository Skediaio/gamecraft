//! Menus as data (`docs/design/ui.md`, *Menus as data*): a menu as a pack file, what a menu
//! shows worked out without pixels ([`MenuView`]), and the operations a person makes on it
//! ([`MenuOp`]): the commands `ui.open`, `ui.state` and `ui.act` on a menu.
//!
//! A **menu** is a file `menus/<id>.json` of a pack ([`Menu::parse`]): named **screens**, each
//! with a title by key and **columns** of **items**, over a foot of buttons with the last
//! refusal. An item is a `button` (its operation is the `ui.act` it sends: resume, quit, open
//! another menu, any command with its params), a `choice` (a setting: a HUD profile, the
//! language, the text size, the palette, reduced motion), a `slider` (the player's own volume
//! of a bus), `bindings` (the key bindings of the controls), `text` (a key with arguments),
//! `field` (a text field a person types into and an agent sets, `ui.act` with `type`; a
//! `command` button reads it as `{"bind": "field.<id>"}`; 2026-12-20) or
//! `saves` (a row per saved game of the host's slots, each a click that loads it: `sim.load`
//! with its slot, as a button's `command` sends `sim.save`; `docs/design/save.md`, 2026-12-06).
//! A `score` is the score of a game's sides, a row a side: its name in its colour and its
//! points as marks, lit one a point (`docs/design/ui.md`, *A score*). A screen drawn as a
//! `card` is a compact panel centred on the picture, and a `tint` colours its title band by
//! the value of a world variable (the winner's colour); and an item has a `when`, a condition
//! over the world as a menu's `opens` reads one, that leaves it out while it does not hold
//! (2026-12-19).
//! Every word is by key (`docs/design/locale.md`). The engine ships `start`, `pause` and
//! `settings` ([`Catalog::engine`]); a pack's file of the same id replaces the engine's, as a
//! HUD profile does.
//!
//! A game's own screens are menus too: a file says with `pause` that the game waits while the
//! menu is open ([`Menu::pause`]), with `opens` that the menu shows itself while a condition
//! over the world's variables holds ([`Menu::opens`]: a game-over screen a script brings up
//! with `var.set`), and its text may show a world variable (`{"bind": "var.score"}`). Its
//! buttons play again (`restart`: the simulation stops and starts from the document) or send
//! any command (`command`: `var.set` starts the game).
//!
//! **What a menu shows** ([`MenuView`]) is worked out from the menu and the session's values
//! ([`Values`]): every element with its rows, and for each the `ui.act` a click sends, so a
//! window and a headless picture draw the same menu and an agent can do what a click does.
//! The renderer lays it out and draws it (`gamecraft_render::menu`).
//!
//! The menus are the window's (the session's, as a host holds it): whether one is open is not
//! in the world, the state hash or the journal. Pure: no files, no clock, no pixels.

use crate::ProjectError;
use crate::hud::{
    Arg, Color, RECORD_BINDING, VAR_BINDING, Where, Words, is_record_binding, is_var_binding, shown,
};
use crate::locale::{self, Translate};
use crate::menu_style::{STYLE_KEY, Style, style_json};
use crate::nearest::closest;
use crate::palette::Palette;
use crate::paths::is_plain_name;
use crate::player::{PlayerRow, PlayerSetting, Takes, Unit, ValueFrom};
use crate::settings::json_number;
use gamecraft_world::Condition;
use gamecraft_world::format::Format;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Where a pack keeps its menus.
pub const MENUS_DIR: &str = "menus";
/// The key of a menu file's version.
pub const MENU_KEY: &str = "gamecraft_menu";
/// The version of the menu format this crate reads.
pub const MENU_VERSION: u32 = 1;
/// The menu format: its version key and the version this engine reads.
pub const MENU_FORMAT: Format = Format {
    kind: "a menu",
    key: MENU_KEY,
    current: MENU_VERSION,
    steps: &[],
};
/// Largest menu file, bytes.
pub const MAX_MENU_BYTES: usize = 64 * 1024;
/// Most menu files one pack gives.
pub const MAX_MENUS: usize = 16;
/// Most screens one menu has.
pub const MAX_SCREENS: usize = 8;
/// Most columns one screen has.
pub const MAX_COLUMNS: usize = 4;
/// Most items one screen has, its columns and its foot together.
pub const MAX_ITEMS: usize = 96;
/// Most rows a `choice` lists, however much room there is (`max_rows`).
pub const MAX_LIST_ROWS: usize = 64;
/// Most characters a `field` item takes (`max_chars`), and what it takes when its file says
/// neither (2026-12-20).
pub const MAX_FIELD_CHARS: usize = 64;
/// Largest gap before an item, in capitals (`space`).
pub const MAX_SPACE: f64 = 8.0;
/// The id of the built-in pause menu: what Escape opens.
pub const PAUSE_ID: &str = "pause";
/// The id of the row of the system's language in a `choice` of the language.
pub const SYSTEM_LANGUAGE: &str = "system";

/// The engine's own menus, as the files it ships give them.
const BUILTIN_TEXTS: [(&str, &str); 3] = [
    ("pause", include_str!("menus/pause.json")),
    ("start", include_str!("menus/start.json")),
    ("settings", include_str!("menus/settings.json")),
];

/// The path of the menu file of `id` inside a pack: `menus/<id>.json`.
pub fn menu_path(id: &str) -> String {
    format!("{MENUS_DIR}/{id}.json")
}

/// The id a menu file's path names (`menus/pause.json` gives `pause`), or the error saying
/// what a menu file is named.
pub fn id_of_file(path: &str) -> Result<String, String> {
    let id = path
        .strip_prefix(&format!("{MENUS_DIR}/"))
        .and_then(|rest| rest.strip_suffix(".json"));
    match id {
        Some(id) if is_plain_name(id) => Ok(id.to_string()),
        _ => Err(format!(
            "`{path}` is not a menu file; it is `menus/<id>.json`, the id 1 to 64 ASCII \
             letters, digits, `-` and `_`"
        )),
    }
}

// ------------------------------------------------------------------------- the file

/// A setting a `choice` item changes: what a click on its row sends through `ui.act`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// A HUD profile: one row per profile the world allows (`hud`).
    HudProfile,
    /// The language: the system's, then the ones the packs and the engine give (`language`).
    Language,
    /// The text size: one row, a click steps to the next size (`text_size`).
    TextSize,
    /// The colour palette: one row with a swatch, a click steps to the next (`palette`).
    Palette,
    /// Reduced motion: one row, a click turns it on or off (`reduce_motion`).
    ReduceMotion,
    /// A setting of the view, the mouse or the picture ([`crate::player`]), by its own name:
    /// one row a click steps on, or a slider when it is a number (`setting`).
    Player(PlayerSetting),
}

impl Serialize for Setting {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(self.name())
    }
}

impl Setting {
    /// The settings a `choice` changes, as a file names them.
    pub fn names() -> Vec<&'static str> {
        let own = [
            "hud_profile",
            "language",
            "text_size",
            "palette",
            "reduce_motion",
        ];
        let player = PlayerSetting::ALL.into_iter().filter(|s| !is_number(*s));
        own.into_iter()
            .chain(player.map(PlayerSetting::name))
            .collect()
    }

    /// The setting `name` names.
    pub fn parse(name: &str) -> Option<Setting> {
        Some(match name {
            "hud_profile" => Setting::HudProfile,
            "language" => Setting::Language,
            "text_size" => Setting::TextSize,
            "palette" => Setting::Palette,
            "reduce_motion" => Setting::ReduceMotion,
            _ => return PlayerSetting::parse(name).map(Setting::Player),
        })
    }

    /// The setting as a file names it.
    pub fn name(self) -> &'static str {
        match self {
            Setting::HudProfile => "hud_profile",
            Setting::Language => "language",
            Setting::TextSize => "text_size",
            Setting::Palette => "palette",
            Setting::ReduceMotion => "reduce_motion",
            Setting::Player(setting) => setting.name(),
        }
    }

    /// The key of the engine's word for the setting.
    fn name_key(self) -> String {
        match self {
            Setting::Player(setting) => return setting.name_key(),
            Setting::HudProfile => "menu.hud_profile",
            Setting::Language => "menu.language",
            Setting::TextSize => "menu.text_size",
            Setting::Palette => "menu.colours",
            Setting::ReduceMotion => "menu.reduce_motion",
        }
        .to_string()
    }

    /// Whether the setting is a list (a row per choice) rather than one row that steps.
    pub fn is_list(self) -> bool {
        matches!(self, Setting::HudProfile | Setting::Language)
    }

    /// The rows the list has at most however much room there is, and the fewest it shows
    /// with, when a file says neither: the profiles five and three (their heading would hang
    /// over nothing with fewer), the languages the system's and five others, and two.
    fn default_rows(self) -> (usize, usize) {
        match self {
            Setting::HudProfile => (5, 3),
            Setting::Language => (6, 2),
            _ => (1, 1),
        }
    }
}

/// Whether a setting is a number, which a slider changes rather than a choice.
fn is_number(setting: PlayerSetting) -> bool {
    matches!(setting.takes(), Takes::Number { .. })
}

/// What a slider moves.
#[derive(Clone, Debug, PartialEq)]
pub enum SliderOf {
    /// The player's own volume of the bus (`master`, `music`, ...).
    Bus(String),
    /// A setting that is a number (`fov`, `mouse_sensitivity`, ...).
    Setting(PlayerSetting),
}

/// A row of a `bindings` item that names its actions.
#[derive(Clone, Debug, PartialEq)]
pub struct BoundRow {
    /// The actions, by id: one, or several whose keys are read together (the two axes of the
    /// movement: `W A S D`).
    pub actions: Vec<String>,
    /// Its words; `None`: the first action's label.
    pub text: Option<Words>,
}

/// What an item of a menu is.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A button: its words and the `ui.act` a click sends.
    Button {
        /// Its words.
        text: Words,
        /// The parameters of `ui.act` (an `op` with what it takes), checked when read.
        act: Map<String, Value>,
    },
    /// A setting, one row a click steps to the next choice of, or a row per choice.
    Choice {
        /// The setting.
        setting: Setting,
        /// Its name (2026-12-23): at the left of its row in a style with `value_rows`, else the
        /// band over it when it has no heading. `None`: its heading, else the engine's word for
        /// the setting.
        text: Option<Words>,
        /// The rows a list has at most, however much room there is; `None`: the setting's own.
        max_rows: Option<usize>,
        /// The fewest rows a list shows with; `None`: the setting's own.
        min_rows: Option<usize>,
    },
    /// A slider: the player's own volume of a bus (`audio.player.set`), or a setting of the
    /// player's that is a number (`ui.setting`; 2026-12-23).
    Slider {
        /// What it moves.
        of: SliderOf,
        /// Its words; `None`: the key `menu.volume.<bus>`, else the bus's name; a setting's own.
        text: Option<Words>,
    },
    /// The key bindings: every action of the controls with what is bound to it, or with
    /// `bound_only` only those that have a binding (a game that binds six of the engine's
    /// actions does not show the other ten as "not bound").
    Bindings {
        /// Leave out the actions without a binding.
        bound_only: bool,
        /// Only these rows, in this order (2026-12-23); `None`: every action.
        actions: Option<Vec<BoundRow>>,
    },
    /// A line of words by key.
    Text {
        /// Its words.
        text: Words,
    },
    /// A text field (2026-12-20): a row a person types into and an agent sets (`ui.act` with
    /// `type`), its value read by a `command` button of its screen (`{"bind": "field.<id>"}`
    /// in a parameter). What was typed is the session's, never the file's: the file gives the
    /// default.
    Field {
        /// Its words at the left of its row; `None`: the field takes the whole row.
        label: Option<Words>,
        /// Its value until something is typed: text in one line, at most `max_chars` characters.
        value: String,
        /// The most characters it takes, 1 to [`MAX_FIELD_CHARS`].
        max_chars: usize,
        /// Its words, dim, while its value is empty; `None`: none.
        placeholder: Option<Words>,
    },
    /// The saved games of the host's slots, a row each (the newest first), a click loading
    /// it: `sim.load` with its slot. With no saved game, one row that says so and does nothing.
    Saves {
        /// The words of a row, by key, with the arguments `slot`, `when` (when it was
        /// written), `tick` and `time_s` (how far the game had come); `None`: the engine's
        /// `menu.save_row`.
        text: Option<Words>,
        /// The rows shown at most, however much room there is; `None`: five.
        max_rows: Option<usize>,
        /// The fewest rows it shows with; `None`: one.
        min_rows: Option<usize>,
    },
    /// The score of a game's sides: a row a side, its name in its colour and its points as
    /// marks, lit one a point up to `of` (`docs/design/ui.md`, *A score*).
    Score {
        /// The sides, a row each.
        sides: Vec<Side>,
        /// How many marks a row has: the points that win the game, 1 to [`MAX_MARKS`].
        of: u32,
        /// The pack's image of a lit mark, and of one not won yet (paths inside `assets/`).
        lit: String,
        dark: String,
    },
    /// A picture of the pack in its column (2026-12-23), fitted whole and centred: a map of
    /// the level, a logo, what a setting looks like. Nothing to press.
    Image {
        /// The PNG or JPEG, its path inside `assets/`.
        image: String,
        /// How tall its place is, in capitals ([`DEFAULT_IMAGE_HEIGHT`] when left out).
        height: Option<f64>,
    },
}

/// A side of a `score` item.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    /// Its name, by key.
    pub name: Words,
    /// Its colour.
    pub color: Color,
    /// The world variable with its points (`var.score_w`).
    pub bind: String,
}

/// How tall an `image` item's place is when it says nothing, in capitals, and the most it may
/// ask for. It is never taller than its column.
pub const DEFAULT_IMAGE_HEIGHT: f64 = 12.0;
pub const MAX_IMAGE_HEIGHT: f64 = 60.0;

/// Most sides a `score` item has.
pub const MAX_SIDES: usize = 8;
/// Most marks a row of a `score` has (`of`).
pub const MAX_MARKS: u32 = 12;
/// Most colours a screen's `tint` names.
pub const MAX_TINT_COLORS: usize = 16;
/// Most characters in the name of a colour of a `tint`.
pub const MAX_TINT_NAME_CHARS: usize = 32;

impl Kind {
    /// The kind as a file names it.
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Button { .. } => "button",
            Kind::Choice { .. } => "choice",
            Kind::Slider { .. } => "slider",
            Kind::Bindings { .. } => "bindings",
            Kind::Text { .. } => "text",
            Kind::Field { .. } => "field",
            Kind::Saves { .. } => "saves",
            Kind::Score { .. } => "score",
            Kind::Image { .. } => "image",
        }
    }

    /// Whether the item is a list whose rows the layout divides the room between: the
    /// bindings, the saved games, or a choice with a row per profile or language.
    pub fn is_list(&self) -> bool {
        match self {
            Kind::Bindings { .. } | Kind::Saves { .. } => true,
            Kind::Choice { setting, .. } => setting.is_list(),
            Kind::Button { .. }
            | Kind::Slider { .. }
            | Kind::Text { .. }
            | Kind::Field { .. }
            | Kind::Score { .. }
            | Kind::Image { .. } => false,
        }
    }
}

impl Item {
    /// As a file writes it.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("kind".into(), json!(self.kind.name()));
        map.insert("id".into(), json!(self.id));
        match &self.kind {
            Kind::Button { text, act } => {
                map.insert("text".into(), text.to_value());
                map.insert("act".into(), Value::Object(act.clone()));
            }
            Kind::Choice {
                setting,
                text,
                max_rows,
                min_rows,
            } => {
                map.insert("setting".into(), json!(setting.name()));
                if let Some(text) = text {
                    map.insert("text".into(), text.to_value());
                }
                if let Some(n) = max_rows {
                    map.insert("max_rows".into(), json!(n));
                }
                if let Some(n) = min_rows {
                    map.insert("min_rows".into(), json!(n));
                }
            }
            Kind::Slider { of, text } => {
                match of {
                    SliderOf::Bus(bus) => map.insert("bus".into(), json!(bus)),
                    SliderOf::Setting(of) => map.insert("setting".into(), json!(of.name())),
                };
                if let Some(text) = text {
                    map.insert("text".into(), text.to_value());
                }
            }
            Kind::Bindings {
                bound_only,
                actions,
            } => {
                if *bound_only {
                    map.insert("bound_only".into(), json!(true));
                }
                if let Some(rows) = actions {
                    let rows = rows
                        .iter()
                        .map(|row| match (&row.text, row.actions.first()) {
                            (None, Some(id)) => json!(id),
                            (text, _) => json!({
                                "text": text.as_ref().map(Words::to_value),
                                "actions": row.actions,
                            }),
                        });
                    map.insert("actions".into(), rows.collect());
                }
            }
            Kind::Text { text } => {
                map.insert("text".into(), text.to_value());
            }
            Kind::Field {
                label,
                value,
                max_chars,
                placeholder,
            } => {
                if let Some(label) = label {
                    map.insert("label".into(), label.to_value());
                }
                if !value.is_empty() {
                    map.insert("value".into(), json!(value));
                }
                if *max_chars != MAX_FIELD_CHARS {
                    map.insert("max_chars".into(), json!(max_chars));
                }
                if let Some(placeholder) = placeholder {
                    map.insert("placeholder".into(), placeholder.to_value());
                }
            }
            Kind::Saves {
                text,
                max_rows,
                min_rows,
            } => {
                if let Some(text) = text {
                    map.insert("text".into(), text.to_value());
                }
                if let Some(n) = max_rows {
                    map.insert("max_rows".into(), json!(n));
                }
                if let Some(n) = min_rows {
                    map.insert("min_rows".into(), json!(n));
                }
            }
            Kind::Image { image, height } => {
                map.insert("image".into(), json!(image));
                if let Some(height) = height {
                    map.insert("height".into(), json!(height));
                }
            }
            Kind::Score {
                sides,
                of,
                lit,
                dark,
            } => {
                map.insert(
                    "sides".into(),
                    Value::Array(
                        sides
                            .iter()
                            .map(|side| {
                                json!({"name": side.name.to_value(), "color": side.color,
                                       "bind": side.bind})
                            })
                            .collect(),
                    ),
                );
                map.insert("of".into(), json!(of));
                map.insert("lit".into(), json!(lit));
                map.insert("dark".into(), json!(dark));
            }
        }
        if let Some(heading) = &self.heading {
            map.insert("heading".into(), heading.to_value());
        }
        if let Some(help) = &self.help {
            map.insert("help".into(), help.to_value());
        }
        if let Some(space) = self.space {
            map.insert("space".into(), json!(space));
        }
        if let Some(when) = &self.when {
            map.insert(
                "when".into(),
                serde_json::to_value(when).unwrap_or(Value::Null),
            );
        }
        if let Some(enabled) = &self.enabled {
            map.insert(
                "enabled".into(),
                serde_json::to_value(enabled).unwrap_or(Value::Null),
            );
        }
        if let Some(confirm) = &self.confirm {
            let mut c = Map::new();
            c.insert("text".into(), confirm.text.to_value());
            if let Some(yes) = &confirm.yes {
                c.insert("yes".into(), yes.to_value());
            }
            if let Some(no) = &confirm.no {
                c.insert("no".into(), no.to_value());
            }
            map.insert("confirm".into(), Value::Object(c));
        }
        if let Some(done) = &self.done {
            map.insert("done".into(), done.to_value());
        }
        if let Some(look) = &self.look {
            map.insert("look".into(), json!(look));
        }
        if self.disable_fixed {
            map.insert("unavailable".into(), json!("disable"));
        }
        Value::Object(map)
    }
}

/// An item of a column or of the foot.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its id in the screen (`resume`, `quit`, `master`): what `ui.state` lists it by.
    pub id: String,
    /// What it is.
    pub kind: Kind,
    /// The heading over it, when it has one.
    pub heading: Option<Words>,
    /// What the row means (2026-12-23): shown where the screen says ([`Screen::help`]) while
    /// the row is selected or under the pointer. `None`: nothing to say.
    pub help: Option<Words>,
    /// The gap before it, in capitals, instead of the layout's own.
    pub space: Option<f64>,
    /// The condition under which the item is shown, as a menu's [`Menu::opens`] reads one
    /// (`{"var": "winner", "op": "==", "value": "none"}`: a line only a draw shows); `None`:
    /// always. Evaluated by the session ([`Menu::view_when`]), for a condition reads the
    /// world; an item whose condition does not hold is not in the view at all.
    pub when: Option<Condition>,
    /// The condition under which a button can be pressed (2026-12-22): while it does not hold
    /// the button is drawn disabled and a press is refused with a sentence. `None`: always.
    pub enabled: Option<Condition>,
    /// What a button or a saved game asks before it acts (2026-12-22): a confirm dialog with
    /// its words; the act is done only on its yes. `None`: it acts at once.
    pub confirm: Option<Confirm>,
    /// The notice shown when the button's command went through (2026-12-22): "Saved to slot
    /// 2". `None`: none.
    pub done: Option<Words>,
    /// The named look of the button in the menu's style (`primary`, `danger`); `None`: the
    /// style's plain button.
    pub look: Option<String>,
    /// A setting that cannot be changed here (the browser's, the world's) is drawn disabled
    /// with its reason under it (`"unavailable": "disable"`; 2026-12-23) rather than left out.
    pub disable_fixed: bool,
}

/// A confirm dialog an item asks before it acts (`"confirm": {"text": ..., "yes": ..., "no": ...}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    /// The question.
    pub text: Words,
    /// The words of the button that goes on; `None`: the engine's `menu.confirm_yes`.
    pub yes: Option<Words>,
    /// The words of the button that calls it off; `None`: the engine's `menu.confirm_no`.
    pub no: Option<Words>,
}

impl Item {
    /// The player setting the item changes, when it does.
    pub fn player_setting(&self) -> Option<PlayerSetting> {
        match &self.kind {
            Kind::Choice {
                setting: Setting::Player(setting),
                ..
            }
            | Kind::Slider {
                of: SliderOf::Setting(setting),
                ..
            } => Some(*setting),
            _ => None,
        }
    }

    /// Whether the item is shown: it has no `when`, or `holds` says its condition does.
    pub fn shows(&self, holds: &dyn Fn(&Condition) -> bool) -> bool {
        self.when.as_ref().is_none_or(holds)
    }
}

impl Column {
    /// As a file writes it.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        if let Some(width) = self.width {
            map.insert("width".into(), json!(width));
        }
        map.insert(
            "items".into(),
            Value::Array(self.items.iter().map(Item::to_json).collect()),
        );
        Value::Object(map)
    }
}

/// A column of a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    /// Its share of the panel's width (`0.3`); `None`: an equal share.
    pub width: Option<f64>,
    /// Its items, from the top.
    pub items: Vec<Item>,
}

/// The foot of a screen: buttons at the bottom of the last column, over them the last refusal.
#[derive(Clone, Debug, PartialEq)]
pub struct Foot {
    /// Whether the last refusal is shown across the panel above the buttons.
    pub refusal: bool,
    /// The buttons, the last at the bottom.
    pub items: Vec<Item>,
}

impl Screen {
    /// As a file writes it.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".into(), json!(self.id));
        map.insert("title".into(), self.title.to_value());
        map.insert(
            "columns".into(),
            Value::Array(self.columns.iter().map(Column::to_json).collect::<Vec<_>>()),
        );
        map.insert(
            "foot".into(),
            json!({
                "refusal": self.foot.refusal,
                "items": self.foot.items.iter().map(Item::to_json).collect::<Vec<_>>(),
            }),
        );
        if let Some(tab) = &self.tab {
            map.insert("tab".into(), tab.to_value());
        }
        if let Some(help) = &self.help {
            map.insert("help".into(), json!(help));
        }
        if self.card {
            map.insert("card".into(), json!(true));
        }
        if let Some(tint) = &self.tint {
            map.insert("tint".into(), tint.to_json());
        }
        if let Some(style) = &self.style {
            map.insert("style".into(), style_json(style));
        }
        Value::Object(map)
    }
}

/// The colour a screen is tinted with: the value of a world variable names a colour, as a
/// `tint` of a screen's file gives them (`{"bind": "var.winner", "colors": {"Liese": [..]}}`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tint {
    /// The world variable whose value, as text, names a colour (`var.winner`).
    pub bind: String,
    /// The colours by the variable's value (`"Liese"`).
    pub colors: BTreeMap<String, Color>,
    /// The colour of any other value (`"none"`: a draw); `None`: the screen is not tinted then.
    pub fallback: Option<Color>,
}

impl Tint {
    /// As a file writes it.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("bind".into(), json!(self.bind));
        map.insert("colors".into(), json!(self.colors));
        if let Some(fallback) = self.fallback {
            map.insert("else".into(), json!(fallback));
        }
        Value::Object(map)
    }
}

/// Where a screen shows what the row a person is on means (`help` of a screen, 2026-12-23).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HelpPlace {
    /// In a band across the panel over the foot (`"foot"`), as tall as the longest help of
    /// the screen, so that nothing moves from row to row.
    Foot,
    /// At the end of a column, from 0 (`{"column": 1}`), under the row's name.
    Column(usize),
}

/// A screen of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Its id in the menu (`ui.open`'s `screen`).
    pub id: String,
    /// The title over the columns.
    pub title: Words,
    /// Its words in the menu's row of tabs ([`Menu::tabs`]); `None`: its title.
    pub tab: Option<Words>,
    /// Where the `help` of its items is shown; `None`: nowhere.
    pub help: Option<HelpPlace>,
    /// The columns, left to right.
    pub columns: Vec<Column>,
    /// The foot.
    pub foot: Foot,
    /// Drawn as a card: a panel as tall as what it shows, centred on the picture, not the
    /// whole of it (a result, a game over); `docs/design/ui.md`, *A card*.
    pub card: bool,
    /// The colour of its title band, by the value of a world variable (the winner's).
    pub tint: Option<Tint>,
    /// Its own style over the menu's (2026-12-22); `None`: the menu's.
    pub style: Option<Style>,
}

/// A menu: named screens of columns of items.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    /// Its id (`pause`), the name of its file.
    pub id: String,
    /// Its screens; the first is the one `ui.open` shows.
    pub screens: Vec<Screen>,
    /// The screens that are its tabs, by id, in order (2026-12-23): one row under the title
    /// of each of them, the open one marked; a change of tab is no step of `back`. Empty: no
    /// tabs. As the file gives them: [`Menu::tab_screens`] are the ones there are.
    pub tabs: Vec<String>,
    /// While this menu is open the game waits: a window that has a pause of its own holds its
    /// ticks until it closes (the session itself has no pause). For a game's own start,
    /// pause and game-over screens; off for the engine's own menus, which lie over a world
    /// that runs on.
    pub pause: bool,
    /// The host opens this menu while the condition holds over the world (`{"var": "phase",
    /// "op": "==", "value": 2}`: a scenario's condition, read as a trigger reads it) and
    /// closes it when it stops holding: a game-over screen a pack's script brings up with a
    /// variable. `None`: opened by hand (`ui.open`, a button, Escape).
    pub opens: Option<Condition>,
    /// Its style (2026-12-22): inline, or the id of a style file it extends; `None`: the
    /// catalog's `default` style when a pack gives one, else the engine's look.
    pub style: Option<Style>,
    /// When the file is a style file of the menus folder (`gamecraft_menu_style`), the style
    /// it gives; such an entry has no screens and is no menu that opens
    /// ([`Catalog::get`] skips it, [`Catalog::style`] finds it).
    pub defines: Option<Arc<Style>>,
    /// When the file could not be read, why, as a sentence naming the file and the field: such
    /// an entry has no screens and takes no menu's place ([`Catalog::add_pack`] keeps the
    /// sentence among its problems).
    pub broken: Option<String>,
}

impl Menu {
    /// What stands for the menu file of `id` that could not be read, with the reason.
    pub fn unreadable(id: &str, why: String) -> Menu {
        Menu {
            id: id.to_string(),
            screens: Vec::new(),
            tabs: Vec::new(),
            pause: false,
            opens: None,
            style: None,
            defines: None,
            broken: Some(why),
        }
    }

    /// The menu of the file `file` named after the menu `id`, of a pack that gave `before`
    /// menus already (at most [`MAX_MENUS`]). Never fails: a file that cannot be read, or whose
    /// menu has another id, is [`Menu::unreadable`].
    pub fn of_file(text: &str, file: &str, id: &str, before: usize) -> Menu {
        let read = Menu::parse(text, file).and_then(|menu| {
            if menu.id != id {
                return Err(ProjectError::in_file(
                    file,
                    format!(
                        "the menu's id is `{}`, but its file is named after the menu `{id}`; \
                         a menu's file is `menus/<its id>.json`",
                        menu.id
                    ),
                ));
            }
            if before >= MAX_MENUS {
                return Err(ProjectError::in_file(
                    file,
                    format!("a pack gives at most {MAX_MENUS} menus"),
                ));
            }
            Ok(menu)
        });
        read.unwrap_or_else(|e| Menu::unreadable(id, e.to_string()))
    }

    /// Reads and checks a menu file; `file` names it in errors. Every error names the file
    /// and the field (`screens[0].columns[1].items[2].act.op`), with what is allowed.
    pub fn parse(text: &str, file: &str) -> Result<Menu, ProjectError> {
        let at = Where { file };
        if text.len() > MAX_MENU_BYTES {
            return Err(at.fail(
                "the file",
                format!(
                    "is {} bytes; a menu is at most {MAX_MENU_BYTES}",
                    text.len()
                ),
            ));
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| {
            ProjectError::in_file(file, format!("not valid JSON: {e}; a menu is an object"))
        })?;
        let Value::Object(map) = &mut value else {
            return Err(ProjectError::in_file(
                file,
                "a menu is an object: {\"gamecraft_menu\": 1, \"id\": \"pause\", \"screens\": \
                 [...]}",
            ));
        };
        // A style file of the menus folder (2026-12-22): its id is needed to find it; the
        // rest is read leniently, a wrong field a problem and the default in its place.
        if map.contains_key(STYLE_KEY) {
            let id = match map.get("id").and_then(Value::as_str) {
                Some(id) if is_plain_name(id) => id.to_string(),
                _ => {
                    return Err(at.fail(
                        "id",
                        "is missing or not a plain name; a style file is named by its id, \
                         like \"spoilbank\" in menus/spoilbank.json",
                    ));
                }
            };
            let mut style = Style::parse_value(&Value::Object(map.clone()), file, "");
            if let Some(version) = map.get(STYLE_KEY)
                && version.as_u64() != Some(u64::from(crate::menu_style::STYLE_VERSION))
            {
                style.problems.push(format!(
                    "{file}: {STYLE_KEY}: is {version}; this engine reads version {}",
                    crate::menu_style::STYLE_VERSION
                ));
            }
            return Ok(Menu {
                id,
                screens: Vec::new(),
                tabs: Vec::new(),
                pause: false,
                opens: None,
                style: None,
                defines: Some(Arc::new(style)),
                broken: None,
            });
        }
        MENU_FORMAT
            .read(map)
            .map_err(|e| ProjectError::in_file(file, e))?;
        const FIELDS: [&str; 7] = [MENU_KEY, "id", "screens", "tabs", "pause", "opens", "style"];
        if let Some(unknown) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(at.fail(
                unknown,
                format!(
                    "is not a field of a menu; the fields are gamecraft_menu, id, screens, \
                     tabs, pause, opens and style{}",
                    closest(unknown, FIELDS)
                ),
            ));
        }
        let style = map
            .get("style")
            .map(|v| Style::parse_value(v, file, "style"));
        let pause = match map.get("pause") {
            None => false,
            Some(Value::Bool(pause)) => *pause,
            Some(other) => {
                return Err(at.fail(
                    "pause",
                    format!("must be true or false, got {}", shown(other)),
                ));
            }
        };
        let opens = match map.get("opens") {
            None => None,
            Some(v) => Some(
                v.clone()
                    .try_into()
                    .map_err(|why: String| at.fail("opens", why))?,
            ),
        };
        let id = match map.get("id").and_then(Value::as_str) {
            Some(id) if is_plain_name(id) => id.to_string(),
            Some(id) => {
                return Err(at.fail(
                    "id",
                    format!(
                        "{id:?} is not a plain name: 1 to 64 ASCII letters, digits, `-` and `_`"
                    ),
                ));
            }
            None => return Err(at.fail("id", "is missing; it is the menu's name, like \"pause\"")),
        };
        let screens = match map.get("screens") {
            Some(Value::Array(screens)) if !screens.is_empty() => screens,
            Some(other) => {
                return Err(at.fail(
                    "screens",
                    format!(
                        "must be a list with at least one screen, got {}",
                        shown(other)
                    ),
                ));
            }
            None => {
                return Err(at.fail(
                    "screens",
                    "is missing; it is the list of the menu's screens, the first the one shown",
                ));
            }
        };
        if screens.len() > MAX_SCREENS {
            return Err(at.fail(
                "screens",
                format!(
                    "lists {} screens; a menu has at most {MAX_SCREENS}",
                    screens.len()
                ),
            ));
        }
        let mut out = Vec::new();
        let mut items = 0usize;
        for (i, screen) in screens.iter().enumerate() {
            let path = format!("screens[{i}]");
            let screen = parse_screen(&at, &path, screen, &mut items)?;
            if out.iter().any(|s: &Screen| s.id == screen.id) {
                return Err(at.fail(
                    &format!("{path}.id"),
                    format!(
                        "{:?} is the id of an earlier screen of this menu; each screen has its own",
                        screen.id
                    ),
                ));
            }
            out.push(screen);
        }
        let tabs = parse_tabs(&at, map.get("tabs"), &out)?;
        Ok(Menu {
            id,
            screens: out,
            tabs,
            pause,
            opens,
            style,
            defines: None,
            broken: None,
        })
    }

    /// The screen `id`, or the first when none is given; `None` for a screen it has not.
    pub fn screen(&self, id: Option<&str>) -> Option<&Screen> {
        match id {
            Some(id) => self.screens.iter().find(|s| s.id == id),
            None => self.screens.first(),
        }
    }

    /// The menu as `menu.get` answers it: as a file writes it.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".into(), json!(self.id));
        map.insert(
            "screens".into(),
            Value::Array(self.screens.iter().map(Screen::to_json).collect::<Vec<_>>()),
        );
        if !self.tabs.is_empty() {
            map.insert("tabs".into(), json!(self.tabs));
        }
        if self.pause {
            map.insert("pause".into(), json!(true));
        }
        if self.opens.is_some() {
            map.insert("opens".into(), self.opens_json());
        }
        if let Some(style) = &self.style {
            map.insert("style".into(), style_json(style));
        }
        if let Some(defines) = &self.defines {
            if let Value::Object(given) = defines.to_json() {
                map.extend(given);
            }
            map.remove("screens");
            map.insert(STYLE_KEY.into(), json!(crate::menu_style::STYLE_VERSION));
        }
        Value::Object(map)
    }

    /// The condition that shows the menu by itself, as JSON (what `menu.list` and `menu.get`
    /// answer beside `pause`); null when none.
    pub fn opens_json(&self) -> Value {
        self.opens
            .as_ref()
            .and_then(|opens| serde_json::to_value(opens).ok())
            .unwrap_or(Value::Null)
    }

    /// The ids of its screens, in order.
    pub fn screen_ids(&self) -> Vec<&str> {
        self.screens.iter().map(|s| s.id.as_str()).collect()
    }

    /// The screens that are its tabs, in the order of the file: the ones it names that there
    /// are, each once.
    pub fn tab_screens(&self) -> Vec<&Screen> {
        let mut out: Vec<&Screen> = Vec::new();
        for id in &self.tabs {
            if let Some(screen) = self.screens.iter().find(|s| s.id == *id)
                && !out.iter().any(|s| s.id == screen.id)
            {
                out.push(screen);
            }
        }
        out
    }

    /// Whether its screen `screen` is one of its tabs.
    pub fn is_tab(&self, screen: &str) -> bool {
        self.tab_screens().iter().any(|s| s.id == screen)
    }

    /// Every item of `screen`: its columns' and its foot's.
    pub fn items(screen: &Screen) -> impl Iterator<Item = &Item> {
        screen
            .columns
            .iter()
            .flat_map(|c| c.items.iter())
            .chain(screen.foot.items.iter())
    }

    /// The keys of the language files the menu names: its titles', headings', buttons' and
    /// lines'. What `locale.check` counts as used.
    pub fn keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut add = |words: &Words| words.keys(&mut out);
        for screen in &self.screens {
            add(&screen.title);
            if let Some(tab) = &screen.tab {
                add(tab);
            }
            for item in Self::items(screen) {
                if let Some(heading) = &item.heading {
                    add(heading);
                }
                if let Some(help) = &item.help {
                    add(help);
                }
                if let Some(confirm) = &item.confirm {
                    add(&confirm.text);
                    for words in confirm.yes.iter().chain(confirm.no.iter()) {
                        add(words);
                    }
                }
                if let Some(done) = &item.done {
                    add(done);
                }
                match &item.kind {
                    Kind::Button { text, .. } | Kind::Text { text } => add(text),
                    Kind::Field {
                        label, placeholder, ..
                    } => {
                        if let Some(words) = label {
                            add(words);
                        }
                        if let Some(words) = placeholder {
                            add(words);
                        }
                    }
                    Kind::Slider {
                        text: Some(text), ..
                    }
                    | Kind::Choice {
                        text: Some(text), ..
                    } => add(text),
                    Kind::Score { sides, .. } => sides.iter().for_each(|side| add(&side.name)),
                    Kind::Bindings {
                        actions: Some(rows),
                        ..
                    } => rows
                        .iter()
                        .filter_map(|r| r.text.as_ref())
                        .for_each(&mut add),
                    Kind::Choice { text: None, .. }
                    | Kind::Bindings { .. }
                    | Kind::Image { .. }
                    | Kind::Saves { text: None, .. }
                    | Kind::Slider { text: None, .. } => {}
                    Kind::Saves {
                        text: Some(text), ..
                    } => add(text),
                }
            }
        }
        out
    }

    /// The actions the menu's `bindings` name that `known` lacks, as sentences with the item,
    /// the action and the nearest one (`menu.check`).
    pub fn action_problems(&self, known: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for screen in &self.screens {
            for item in Self::items(screen) {
                let Kind::Bindings {
                    actions: Some(rows),
                    ..
                } = &item.kind
                else {
                    continue;
                };
                for id in rows.iter().flat_map(|row| &row.actions) {
                    if !known.contains(&id.as_str()) {
                        out.push(format!(
                            "menu {}, screen {}, item {:?}: the controls have no action {id:?}, so \
                             its row is left out (input.actions lists them){}",
                            self.id,
                            screen.id,
                            item.id,
                            closest(id, known.iter().copied())
                        ));
                    }
                }
            }
        }
        out
    }

    /// Every button of the menu that opens a menu or a screen the catalog lacks, as sentences
    /// naming `file`, the button and the nearest menu or screen.
    pub fn link_problems(&self, catalog: &Catalog, file: &str) -> Vec<String> {
        let at = Where { file };
        self.tab_problems(&at)
            .into_iter()
            .chain(self.help_problems(&at))
            .chain(
                self.placed_items()
                    .filter_map(|(path, item)| self.check_item(&at, &path, item, catalog).err()),
            )
            .map(|e| e.to_string())
            .collect()
    }

    /// The tabs that are no screen of the menu or are named twice, and a screen's words for a
    /// tab it is not.
    fn tab_problems(&self, at: &Where<'_>) -> Vec<ProjectError> {
        let mut out = Vec::new();
        for (i, id) in self.tabs.iter().enumerate() {
            let path = format!("tabs[{i}]");
            if !self.screens.iter().any(|s| s.id == *id) {
                out.push(at.fail(
                    &path,
                    format!(
                        "{id:?} is not a screen of this menu; its screens are {}{}; the tab is \
                         left out",
                        self.screen_ids().join(", "),
                        closest(id, self.screen_ids())
                    ),
                ));
            } else if self.tabs.iter().take(i).any(|earlier| earlier == id) {
                out.push(at.fail(
                    &path,
                    format!("{id:?} is an earlier tab too; it is shown once"),
                ));
            }
        }
        for (s, screen) in self.screens.iter().enumerate() {
            if screen.tab.is_some() && !self.is_tab(&screen.id) {
                out.push(at.fail(
                    &format!("screens[{s}].tab"),
                    format!(
                        "is the words of a tab, but the menu's `tabs` does not name {:?}; it is \
                         shown nowhere",
                        screen.id
                    ),
                ));
            }
        }
        out
    }

    /// A help place the screen has not, and an item's help on a screen that shows none.
    fn help_problems(&self, at: &Where<'_>) -> Vec<ProjectError> {
        let mut out = Vec::new();
        for (s, screen) in self.screens.iter().enumerate() {
            if let Some(HelpPlace::Column(column)) = screen.help
                && column >= screen.columns.len()
            {
                out.push(at.fail(
                    &format!("screens[{s}].help.column"),
                    format!(
                        "is {column}, but the screen has {} column(s), counted from 0; the help \
                         is shown over the foot instead",
                        screen.columns.len()
                    ),
                ));
            }
        }
        for (path, item) in self.placed_items() {
            let screen = path
                .strip_prefix("screens[")
                .and_then(|rest| rest.split(']').next())
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| self.screens.get(n));
            if item.help.is_some()
                && let Some(screen) = screen
                && screen.help.is_none()
            {
                out.push(at.fail(
                    &format!("{path}.help"),
                    format!(
                        "is shown nowhere: the screen {:?} names no place for it; give the screen \
                         \"help\": \"foot\" or \"help\": {{\"column\": 0}}",
                        screen.id
                    ),
                ));
            }
        }
        out
    }

    /// Every item of the menu with its path in the file (`screens[0].columns[1].items[2]`,
    /// `screens[0].foot.items[0]`).
    fn placed_items(&self) -> impl Iterator<Item = (String, &Item)> {
        self.screens.iter().enumerate().flat_map(|(s, screen)| {
            let columns = screen
                .columns
                .iter()
                .enumerate()
                .flat_map(move |(c, column)| {
                    let path = move |i: usize| format!("screens[{s}].columns[{c}].items[{i}]");
                    column
                        .items
                        .iter()
                        .enumerate()
                        .map(move |(i, item)| (path(i), item))
                });
            let foot = screen.foot.items.iter().enumerate();
            columns
                .chain(foot.map(move |(i, item)| (format!("screens[{s}].foot.items[{i}]"), item)))
        })
    }

    fn check_item(
        &self,
        at: &Where<'_>,
        path: &str,
        item: &Item,
        catalog: &Catalog,
    ) -> Result<(), ProjectError> {
        if let Kind::Button { act, .. } = &item.kind
            && let Ok(MenuOp::Open { menu, screen }) = MenuOp::from_params(act)
        {
            let Some(target) = catalog.get(&menu) else {
                return Err(at.fail(
                    &format!("{path}.act.menu"),
                    format!(
                        "{menu:?} is not a menu; the menus are {}{}",
                        catalog.ids().join(", "),
                        closest(&menu, catalog.ids())
                    ),
                ));
            };
            if let Some(screen) = &screen
                && target.menu.screen(Some(screen)).is_none()
            {
                return Err(at.fail(
                    &format!("{path}.act.screen"),
                    format!(
                        "{screen:?} is not a screen of the menu {menu:?}; its screens are {}{}",
                        target.menu.screen_ids().join(", "),
                        closest(screen, target.menu.screen_ids())
                    ),
                ));
            }
        }
        Ok(())
    }

    /// What the menu's screen `screen` shows, worked out from the session's `values`, the
    /// controls' `actions` (a host's; `None` lists no bindings) and the language `texts`
    /// gives: every element with its rows and the `ui.act` each sends. The view's `texts` is
    /// the caller's to fill (the engine's own words for the menus).
    pub fn view(
        &self,
        screen: &Screen,
        values: &Values,
        actions: Option<&[ActionRow]>,
        texts: &dyn Translate,
    ) -> MenuView {
        self.view_when(screen, values, actions, texts, &|_| true)
    }

    /// [`Menu::view`] with every item shown whose `when` holds, as `holds` says of it (the
    /// session's reading of a condition over the world; [`Menu::view`] shows them all).
    pub fn view_when(
        &self,
        screen: &Screen,
        values: &Values,
        actions: Option<&[ActionRow]>,
        texts: &dyn Translate,
        holds: &dyn Fn(&Condition) -> bool,
    ) -> MenuView {
        let variable = |name: &str| {
            if let Some(record) = is_record_binding(name) {
                return values
                    .records
                    .get(record)
                    .map_or(Value::Null, |value| Value::from(*value));
            }
            is_var_binding(name)
                .and_then(|name| values.vars.get(name))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let resolve = |words: &Words| words.resolve(&Value::Null, &variable, texts);
        // An item is shown while its `when` holds, and can be pressed while its `enabled`
        // does (2026-12-22).
        let shown = |item: &Item| {
            let mut element = self.element(item, values, actions, &resolve, &variable, texts);
            element.fixed = fixed_of(item, values).map(|key| texts.text(key, &[]));
            element.from = row_of_setting(item, values).map(|row| row.from);
            element.disabled =
                element.fixed.is_some() || item.enabled.as_ref().is_some_and(|c| !holds(c));
            element
        };
        // A setting that cannot be changed here is left out unless its file wants it shown.
        let offered = |item: &&Item| {
            item.shows(holds) && (item.disable_fixed || fixed_of(item, values).is_none())
        };
        let mut columns = Vec::new();
        for column in &screen.columns {
            let mut elements: Vec<Element> = Vec::new();
            for item in column.items.iter().filter(offered) {
                let element = shown(item);
                // Why it cannot be changed, under it; else whose its value is, when the game
                // has a word in it.
                let line = |part: &str, text: String| {
                    let id = format!("{}.{part}", element.id);
                    Element {
                        id: id.clone(),
                        text: text.clone(),
                        rows: vec![ElementRow {
                            id,
                            text,
                            ..ElementRow::default()
                        }],
                        ..Element::blank()
                    }
                };
                let note = match element.fixed.clone() {
                    Some(why) => Some(line("fixed", why)),
                    None => whose_of(item, values, texts).map(|words| line("from", words)),
                };
                // What came of the last press of the item: a line under it, in the error's or
                // the success's colour (in the foot, the refusal line says it).
                let outcome = values
                    .result
                    .as_ref()
                    .filter(|r| r.element == element.id && !r.text.is_empty());
                elements.push(element);
                elements.extend(note);
                if let Some(outcome) = outcome {
                    let id = format!("{}.result", outcome.element);
                    elements.push(Element {
                        id: id.clone(),
                        kind: ElementKind::Text,
                        text: outcome.text.clone(),
                        rows: vec![ElementRow {
                            id,
                            text: outcome.text.clone(),
                            ..ElementRow::default()
                        }],
                        tone: Some(if outcome.ok { Tone::Ok } else { Tone::Error }),
                        ..Element::blank()
                    });
                }
            }
            columns.push(elements);
        }
        let foot = screen
            .foot
            .items
            .iter()
            .filter(offered)
            .map(&shown)
            .collect();
        // What the row a person is on means, where the screen shows it (2026-12-23): in the
        // renderer's band over the foot, or as a last item of a column.
        let help = screen.help.map(|place| {
            let on = values.attention.as_ref().and_then(|target| {
                let item = Self::items(screen)
                    .find(|i| i.id == target.element && i.shows(holds))
                    .filter(|i| i.help.is_some())?;
                Some((target, shown(item)))
            });
            HelpView {
                place: match place {
                    HelpPlace::Column(c) if c < columns.len() => place,
                    _ => HelpPlace::Foot,
                },
                element: on.as_ref().map(|(t, _)| t.element.clone()),
                title: on
                    .as_ref()
                    .map(|(_, e)| e.title().to_string())
                    .unwrap_or_default(),
                text: on.and_then(|(_, e)| e.help).unwrap_or_default(),
            }
        });
        if let Some(help) = help.as_ref().filter(|h| !h.text.is_empty())
            && let HelpPlace::Column(c) = help.place
            && let Some(column) = columns.get_mut(c)
        {
            column.push(Element {
                id: HELP_ID.into(),
                text: help.text.clone(),
                heading: Some(help.title.clone()).filter(|t| !t.is_empty()),
                rows: vec![ElementRow {
                    id: HELP_ID.into(),
                    text: help.text.clone(),
                    ..ElementRow::default()
                }],
                ..Element::blank()
            });
        }
        // The row of tabs, on a screen that is one of them.
        let tabs = if self.is_tab(&screen.id) {
            self.tab_screens()
                .iter()
                .map(|s| TabView {
                    screen: s.id.clone(),
                    text: resolve(s.tab.as_ref().unwrap_or(&s.title)),
                    open: s.id == screen.id,
                })
                .collect()
        } else {
            Vec::new()
        };
        // The question of a key another action has: the engine's own words.
        let clash = values.clash.as_ref().zip(values.confirm.as_ref());
        let clash = clash.map(|(ask, target)| {
            let known = actions.unwrap_or_default();
            let own = std::slice::from_ref(&ask.action);
            let words = |key: &str, of: &[String]| {
                clash_words(&values.words, key, &ask.name, of, known, usize::MAX)
            };
            let name = known.iter().find(|a| a.id == ask.action);
            let name = name.map_or_else(|| ask.action.clone(), |a| a.label_in(&values.words));
            ConfirmView {
                element: target.element.clone(),
                row: target.row,
                title: Some(short_name(name, TITLE_NAME_CHARS)),
                text: words("menu.clash", &ask.with),
                yes: words("menu.clash_both", &ask.with),
                only: Some(words("menu.clash_only", own)),
                no: words("menu.clash_other_key", &ask.with),
                look: None,
                clash: Some(ask.clone()),
            }
        });
        // The confirm dialog that is open: the words of the item that asked, else the engine's.
        let confirm = values.confirm.as_ref().and_then(|target| {
            let item = Self::items(screen).find(|i| i.id == target.element)?;
            let asked = item.confirm.as_ref()?;
            let word = |words: &Option<Words>, key: &str| {
                words.as_ref().map(&resolve).unwrap_or_else(|| {
                    values
                        .words
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| key.to_string())
                })
            };
            Some(ConfirmView {
                element: target.element.clone(),
                row: target.row,
                title: None,
                text: resolve(&asked.text),
                yes: word(&asked.yes, "menu.confirm_yes"),
                no: word(&asked.no, "menu.confirm_no"),
                look: item.look.clone(),
                only: None,
                clash: None,
            })
        });
        let confirm = clash.or(confirm);
        // The tint: the colour the variable's value names, else the one for any other value;
        // a screen whose variable holds a value it names no colour for is not tinted.
        let tint = screen.tint.as_ref().and_then(|tint| {
            variable(&tint.bind)
                .as_str()
                .and_then(|value| tint.colors.get(value))
                .or(tint.fallback.as_ref())
                .cloned()
        });
        MenuView {
            menu: self.id.clone(),
            screen: screen.id.clone(),
            screens: self.screen_ids().into_iter().map(String::from).collect(),
            tabs,
            help,
            file_problem: values.file_problem.clone(),
            card: screen.card,
            tint,
            title: resolve(&screen.title),
            widths: column_widths(&screen.columns.iter().map(|c| c.width).collect::<Vec<_>>()),
            columns,
            foot,
            foot_refusal: screen.foot.refusal,
            profiles: values.profiles.clone(),
            current: values.current.clone(),
            default: values.default.clone(),
            actions: actions.map(|a| a.to_vec()),
            settings: values.settings.clone(),
            rebinding: values.rebinding.clone(),
            refusal: values.refusal.clone(),
            scroll: values.scroll,
            quit: values.quit,
            restart: values.restart,
            pause: self.pause,
            texts: BTreeMap::new(),
            mixer: values.mixer.clone(),
            focus: values.focus.clone(),
            selected: values.selected.clone(),
            follow: values.follow,
            hover: values.hover.clone(),
            busy: values.busy.clone(),
            confirm,
            result: values.result.clone(),
            notice: values.notice.clone(),
            style: values.style.clone(),
        }
    }

    /// What one item shows and does.
    fn element(
        &self,
        item: &Item,
        values: &Values,
        actions: Option<&[ActionRow]>,
        resolve: &dyn Fn(&Words) -> String,
        variable: &dyn Fn(&str) -> Value,
        texts: &dyn Translate,
    ) -> Element {
        let heading = item.heading.as_ref().map(resolve);
        let mut element = Element {
            name: None,
            help: item.help.as_ref().map(resolve),
            id: item.id.clone(),
            kind: ElementKind::Text,
            setting: None,
            bus: None,
            heading,
            text: String::new(),
            value: None,
            space: item.space,
            rows: Vec::new(),
            max_rows: MAX_LIST_ROWS,
            min_rows: 1,
            act: None,
            of: None,
            images: None,
            height: None,
            max_chars: None,
            placeholder: None,
            disabled: false,
            look: item.look.clone(),
            tone: None,
            range: None,
            shown: None,
            fixed: None,
            from: None,
            confirms: item.confirm.is_some(),
            done: item.done.as_ref().map(resolve),
        };
        match &item.kind {
            Kind::Button { text, act } => {
                element.kind = ElementKind::Button;
                element.text = resolve(text);
                element.act = Some(Value::Object(act.clone()));
                element.rows = vec![ElementRow {
                    id: item.id.clone(),
                    text: element.text.clone(),
                    keys: Vec::new(),
                    chosen: false,
                    color: None,
                    points: None,
                    lit: None,
                    act: element.act.clone(),
                    clash: false,
                }];
            }
            Kind::Text { text } => {
                element.kind = ElementKind::Text;
                element.text = resolve(text);
                element.rows = vec![ElementRow {
                    id: item.id.clone(),
                    text: element.text.clone(),
                    keys: Vec::new(),
                    chosen: false,
                    color: None,
                    points: None,
                    lit: None,
                    act: None,
                    clash: false,
                }];
            }
            Kind::Field {
                label,
                value,
                max_chars,
                placeholder,
            } => {
                // A text field: its label as its words, its cap and its placeholder, and one
                // row whose words are its value and whose click focuses it.
                element.kind = ElementKind::Field;
                element.text = label.as_ref().map(resolve).unwrap_or_default();
                element.max_chars = Some(*max_chars);
                element.placeholder = placeholder.as_ref().map(resolve);
                element.rows = vec![ElementRow {
                    id: item.id.clone(),
                    text: values
                        .fields
                        .get(&item.id)
                        .cloned()
                        .unwrap_or_else(|| value.clone()),
                    keys: Vec::new(),
                    chosen: false,
                    color: None,
                    points: None,
                    lit: None,
                    act: Some(json!({"op": "focus", "field": item.id})),
                    clash: false,
                }];
            }
            Kind::Saves {
                text,
                max_rows,
                min_rows,
            } => {
                // A row per saved game, the click of which is `sim.load` with its slot, as a
                // button's `command` sends it; the engine's words say when none is saved.
                element.kind = ElementKind::Saves;
                element.max_rows = max_rows.unwrap_or(SAVES_MOST).min(MAX_LIST_ROWS);
                element.min_rows = min_rows.unwrap_or(1).min(element.max_rows).max(1);
                element.rows = if values.saves.is_empty() {
                    element.text = texts.text("menu.no_saves", &[]);
                    vec![ElementRow {
                        id: "none".into(),
                        text: element.text.clone(),
                        keys: Vec::new(),
                        chosen: false,
                        color: None,
                        points: None,
                        lit: None,
                        act: None,
                        clash: false,
                    }]
                } else {
                    values
                        .saves
                        .iter()
                        .map(|save| save_row(save, text, variable, texts))
                        .collect()
                };
            }
            Kind::Slider {
                of: SliderOf::Setting(setting),
                text,
            } => {
                element.kind = ElementKind::Slider;
                element.setting = Some(Setting::Player(*setting));
                element.text = match text {
                    Some(words) => resolve(words),
                    None => texts.text(&setting.name_key(), &[]),
                };
                if values.style.value_rows == Some(true) {
                    element.name = Some(element.text.clone());
                }
                if let Takes::Number {
                    least,
                    most,
                    step,
                    unit,
                    default,
                } = setting.takes()
                {
                    let now = values
                        .settings
                        .player
                        .get(setting.name())
                        .and_then(|row| row.now.as_f64())
                        .unwrap_or(default)
                        .clamp(least, most);
                    element.value = Some((now - least) / (most - least));
                    element.shown = Some(number_text(unit, now, texts));
                    element.range = Some(SliderRange {
                        least,
                        most,
                        step,
                        now,
                    });
                    element.act = Some(json!({
                        "op": "setting", "setting": setting.name(), "value": json_number(now),
                    }));
                }
                element.rows = vec![ElementRow {
                    id: setting.name().into(),
                    text: element.text.clone(),
                    act: element.act.clone(),
                    ..ElementRow::default()
                }];
            }
            Kind::Slider {
                of: SliderOf::Bus(bus),
                text,
            } => {
                element.kind = ElementKind::Slider;
                element.bus = Some(bus.clone());
                let key = format!("menu.volume.{bus}");
                let label = texts.text(&key, &[]);
                element.text = match text {
                    Some(words) => resolve(words),
                    // The words name the bus when the language has the key (else they are the
                    // key itself).
                    None if label != key => label,
                    None => bus.clone(),
                };
                let volume = values.volume_of(bus);
                element.value = Some(volume);
                element.act = Some(json!({"op": "volume", "bus": bus, "volume": volume}));
                if values.style.value_rows == Some(true) {
                    element.name = Some(element.text.clone());
                }
                element.rows = vec![ElementRow {
                    id: bus.clone(),
                    text: element.text.clone(),
                    keys: Vec::new(),
                    chosen: false,
                    color: None,
                    points: None,
                    lit: None,
                    act: element.act.clone(),
                    clash: false,
                }];
            }
            Kind::Bindings {
                bound_only,
                actions: named,
            } => {
                element.kind = ElementKind::Bindings;
                let waiting = values.rebinding.as_deref();
                let known = actions.unwrap_or_default();
                // A key another action has too names that action.
                let also = |clash: &KeyClash| {
                    clash_words(
                        &values.words,
                        "menu.key_also",
                        &clash.key,
                        &clash.with,
                        known,
                        MARK_NAME_CHARS,
                    )
                };
                // A key that went to another action names it too.
                let went = |gone: &KeyClash| {
                    clash_words(
                        &values.words,
                        "menu.key_went",
                        &gone.key,
                        &gone.with,
                        known,
                        MARK_NAME_CHARS,
                    )
                };
                let row_of = |action: &ActionRow| ElementRow {
                    id: action.id.clone(),
                    text: action.label_in(&values.words),
                    clash: !action.clashes.is_empty(),
                    keys: action
                        .shown()
                        .iter()
                        .map(|key| {
                            let clash = action.clashes.iter().find(|c| c.key == *key);
                            clash.map_or_else(|| key.clone(), also)
                        })
                        .chain(action.gave_way.iter().map(went))
                        .collect(),
                    act: Some(if waiting == Some(action.id.as_str()) {
                        json!({"op": "cancel_rebind"})
                    } else {
                        json!({"op": "rebind", "action": action.id})
                    }),
                    ..ElementRow::default()
                };
                element.rows = match named {
                    None => known.iter().map(row_of).collect(),
                    // The rows the file names, less an action the controls lack (menu.check
                    // says it).
                    Some(rows) => rows
                        .iter()
                        .filter_map(|bound| {
                            let of: Vec<&ActionRow> = bound
                                .actions
                                .iter()
                                .filter_map(|id| known.iter().find(|a| a.id == *id))
                                .collect();
                            let mut row = row_of(of.first()?);
                            if let Some(words) = &bound.text {
                                row.text = resolve(words);
                            }
                            if of.len() > 1 {
                                // The keys of several actions: no one of them to change.
                                row.keys = keys_together(&of);
                                let shared = of.iter().flat_map(|a| &a.clashes);
                                row.keys.extend(shared.map(also));
                                let gone = of.iter().flat_map(|a| &a.gave_way);
                                row.keys.extend(gone.map(went));
                                row.clash = of.iter().any(|a| !a.clashes.is_empty());
                                row.act = None;
                            }
                            Some(row)
                        })
                        .collect(),
                };
                element
                    .rows
                    .retain(|row| !bound_only || !row.keys.is_empty());
            }
            Kind::Image { image, height } => {
                element.kind = ElementKind::Image;
                element.images = Some(vec![image.clone()]);
                element.height = Some(height.unwrap_or(DEFAULT_IMAGE_HEIGHT));
                element.rows = vec![ElementRow {
                    id: item.id.clone(),
                    ..ElementRow::default()
                }];
            }
            Kind::Score {
                sides,
                of,
                lit,
                dark,
            } => {
                // A row a side: its name in its colour, and its points rounded and kept to
                // 0..of as the marks that are lit. A variable that is not a number, or not
                // there, is no point.
                element.kind = ElementKind::Score;
                element.of = Some(*of);
                element.images = Some(vec![lit.clone(), dark.clone()]);
                element.rows = sides
                    .iter()
                    .map(|side| {
                        let points = variable(&side.bind).as_f64().filter(|p| p.is_finite());
                        let marks = points.map_or(0.0, |p| p.round().clamp(0.0, f64::from(*of)));
                        ElementRow {
                            id: is_var_binding(&side.bind).unwrap_or_default().to_string(),
                            text: resolve(&side.name),
                            keys: Vec::new(),
                            chosen: false,
                            act: None,
                            color: Some(side.color),
                            points,
                            lit: Some(marks as u32),
                            clash: false,
                        }
                    })
                    .collect();
            }
            Kind::Choice {
                setting,
                text,
                max_rows,
                min_rows,
            } => {
                element.kind = ElementKind::Choice;
                element.setting = Some(*setting);
                let (most, fewest) = setting.default_rows();
                element.max_rows = max_rows.unwrap_or(most).min(MAX_LIST_ROWS);
                element.min_rows = min_rows.unwrap_or(fewest).min(element.max_rows).max(1);
                element.rows = choice_rows(setting, values, texts);
                if !setting.is_list() {
                    let row = element.rows.first().cloned().unwrap_or_default();
                    element.text = row.text.clone();
                    element.act = row.act.clone();
                    if values.style.value_rows == Some(true) {
                        // One row, its name at the left and its value at the right: the name is
                        // its own, else its heading (which is then no band over it), else the
                        // engine's word for the setting.
                        element.name = Some(match text {
                            Some(words) => resolve(words),
                            None => element
                                .heading
                                .take()
                                .unwrap_or_else(|| texts.text(&setting.name_key(), &[])),
                        });
                    }
                }
                if element.name.is_none() && element.heading.is_none() {
                    element.heading = text.as_ref().map(resolve);
                }
            }
        }
        element
    }
}

/// Why the setting of `item` cannot be changed here, as a key of the language files.
fn fixed_of<'a>(item: &Item, values: &'a Values) -> Option<&'a str> {
    row_of_setting(item, values)?.fixed.as_deref()
}

/// The player's setting of `item` as it is now; `None` for an item without one.
fn row_of_setting<'a>(item: &Item, values: &'a Values) -> Option<&'a PlayerRow> {
    values.settings.player.get(item.player_setting()?.name())
}

/// Whose the value of `item`'s setting is, in words, when the open game gives it a default:
/// the game's, or the player's over it with what the game's is.
fn whose_of(item: &Item, values: &Values, texts: &dyn Translate) -> Option<String> {
    let setting = item.player_setting()?;
    let row = row_of_setting(item, values)?;
    let game = row.game.as_ref()?;
    let key = match row.from {
        ValueFrom::Player => "setting.from.player",
        ValueFrom::Run => "setting.from.run",
        ValueFrom::Pack | ValueFrom::Default => return Some(texts.text("setting.from.pack", &[])),
    };
    let shown = match (setting.takes(), game.as_f64()) {
        (Takes::Number { unit, .. }, Some(n)) => number_text(unit, n, texts),
        _ => player_text(setting, game, texts),
    };
    Some(texts.text(key, &[("value", json!(shown))]))
}

/// The value of a setting that is a number, as a person reads it.
fn number_text(unit: Unit, n: f64, texts: &dyn Translate) -> String {
    match unit {
        Unit::Degrees => format!("{}\u{b0}", (n * 10.0).round() / 10.0),
        Unit::Percent => texts.text(
            "menu.percent",
            &[("percent", json!(format!("{:.0}", n * 100.0)))],
        ),
    }
}

/// The keys of several actions read together: the first keys of two axes as they lie under a
/// hand (forward, left, back, right: `W A S D`), then the second ones, then the sticks and
/// the buttons, each once.
fn keys_together(actions: &[&ActionRow]) -> Vec<String> {
    let axes: Vec<&AxisNames> = actions.iter().filter_map(|a| a.axis.as_ref()).collect();
    let sides: Vec<&Vec<String>> = match axes.as_slice() {
        [ahead, aside] => vec![&ahead.plus, &aside.minus, &ahead.minus, &aside.plus],
        _ => axes.iter().flat_map(|a| [&a.plus, &a.minus]).collect(),
    };
    let most = sides.iter().map(|side| side.len()).max().unwrap_or(0);
    let mut out: Vec<String> = (0..most)
        .map(|n| {
            let keys: Vec<&str> = sides
                .iter()
                .filter_map(|side| side.get(n).map(String::as_str))
                .collect();
            keys.join(" ")
        })
        .collect();
    let rest = actions.iter().flat_map(|a| match &a.axis {
        Some(axis) => axis.whole.as_slice(),
        None => a.shown(),
    });
    for name in rest {
        if !out.contains(name) {
            out.push(name.clone());
        }
    }
    out
}

/// The most characters of an action's name beside a key it shares ([`clash_words`]): a label
/// may be a whole sentence, and two of those are more than a row of the list holds at a large
/// text size. The question of a key gives the whole name.
const MARK_NAME_CHARS: usize = 44;

/// What the screen of a confirm dialog adds to the id of the screen it lies over.
const QUESTION: &str = ".confirm";

/// The most characters of an action's name as the title of the question about its key: what a
/// title of the dialog's width holds at a text size of 150 %.
const TITLE_NAME_CHARS: usize = 18;

/// `name` whole when it has at most `longest` characters; else its words within them, with an
/// ellipsis.
fn short_name(name: String, longest: usize) -> String {
    let Some((end, _)) = name.char_indices().nth(longest) else {
        return name;
    };
    let start = name.get(..end).unwrap_or(&name);
    let words = start.rsplit_once(' ').map_or(start, |(words, _)| words);
    format!("{words}\u{2026}")
}

/// The engine's words `text` of a key and the actions `ids` that have it, by their labels
/// among `known`, each at most `longest` characters.
fn clash_words(
    words: &BTreeMap<String, String>,
    text: &str,
    key: &str,
    ids: &[String],
    known: &[ActionRow],
    longest: usize,
) -> String {
    let labels: Vec<String> = ids
        .iter()
        .map(|id| {
            known
                .iter()
                .find(|a| a.id == *id)
                .map_or_else(|| id.clone(), |a| a.label_in(words))
        })
        .map(|name| short_name(name, longest))
        .collect();
    let template = words.get(text).map_or(text, String::as_str);
    template
        .replace("{key}", key)
        .replace("{actions}", &labels.join(", "))
}

/// A choice's value as a person reads it, in the language in use.
fn player_text(setting: PlayerSetting, now: &Value, texts: &dyn Translate) -> String {
    let name = now.as_str().unwrap_or_default();
    let key = match (setting, now) {
        (_, Value::Bool(true)) => "menu.on".to_string(),
        (_, Value::Bool(false)) => "menu.off".to_string(),
        (PlayerSetting::Resolution, Value::Null) => "setting.resolution.auto".to_string(),
        (PlayerSetting::Resolution, _) => return name.replace('x', " \u{d7} "),
        (PlayerSetting::FrameLimit, _) if name != "none" => {
            return texts.text("setting.frame_limit.fps", &[("n", json!(name))]);
        }
        (PlayerSetting::Shadows | PlayerSetting::Plants, _) => format!("setting.quality.{name}"),
        _ => format!("setting.{}.{name}", setting.name()),
    };
    texts.text(&key, &[])
}

/// The rows of a `choice` of `setting`: a row per profile or language, with the `ui.act`
/// that chooses it; or the one row of a setting a click steps to the next choice of.
fn choice_rows(setting: &Setting, values: &Values, texts: &dyn Translate) -> Vec<ElementRow> {
    let settings = &values.settings;
    match setting {
        Setting::HudProfile => values
            .profiles
            .iter()
            .map(|profile| ElementRow {
                id: profile.id.clone(),
                text: profile.name.clone(),
                keys: Vec::new(),
                chosen: profile.id == values.current,
                color: None,
                points: None,
                lit: None,
                act: Some(json!({"op": "hud", "profile": profile.id})),
                clash: false,
            })
            .collect(),
        Setting::Language => std::iter::once(ElementRow {
            id: SYSTEM_LANGUAGE.to_string(),
            text: texts.text("menu.system", &[]),
            keys: Vec::new(),
            chosen: settings.lang.is_none(),
            color: None,
            points: None,
            lit: None,
            act: Some(json!({"op": "language", "lang": Value::Null})),
            clash: false,
        })
        .chain(settings.languages.iter().map(|tag| ElementRow {
            id: tag.clone(),
            // The language's own name for itself, as its file gives it.
            text: settings.language_names.get(tag).unwrap_or(tag).to_string(),
            keys: Vec::new(),
            chosen: settings.lang.as_deref() == Some(tag.as_str()),
            color: None,
            points: None,
            lit: None,
            act: Some(json!({"op": "language", "lang": tag})),
            clash: false,
        }))
        .collect(),
        Setting::TextSize => {
            let percent = format!("{:.0}", settings.ui_scale * 100.0);
            vec![ElementRow {
                id: "text_size".into(),
                text: texts.text("menu.percent", &[("percent", json!(percent))]),
                keys: Vec::new(),
                chosen: false,
                color: None,
                points: None,
                lit: None,
                act: Some(json!({
                    "op": "text_size",
                    "ui_scale": next_choice(&settings.ui_scale_choices, settings.ui_scale),
                })),
                clash: false,
            }]
        }
        Setting::Palette => vec![ElementRow {
            id: "palette".into(),
            text: texts.text(&format!("palette.{}", settings.palette), &[]),
            keys: Vec::new(),
            chosen: false,
            color: None,
            points: None,
            lit: None,
            act: Some(json!({
                "op": "palette",
                "palette": next_name(&settings.palettes, &settings.palette),
            })),
            clash: false,
        }],
        Setting::ReduceMotion => vec![ElementRow {
            id: "reduce_motion".into(),
            text: texts.text(
                if settings.reduce_motion {
                    "menu.on"
                } else {
                    "menu.off"
                },
                &[],
            ),
            keys: Vec::new(),
            chosen: false,
            color: None,
            points: None,
            lit: None,
            act: Some(json!({"op": "reduce_motion", "on": !settings.reduce_motion})),
            clash: false,
        }],
        Setting::Player(setting) => {
            let row = settings.player.get(setting.name()).cloned();
            let row = row.unwrap_or_default();
            vec![ElementRow {
                id: setting.name().into(),
                text: player_text(*setting, &row.now, texts),
                act: Some(json!({
                    "op": "setting", "setting": setting.name(), "value": row.next(),
                })),
                ..ElementRow::default()
            }]
        }
    }
}

/// The rows a `saves` item shows at most and at least when its file says neither.
const SAVES_MOST: usize = 5;

/// A saved game as a menu lists it: what `sim.saves` answers for a slot, and what its row
/// says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveRow {
    /// The slot's name (`1`, `quick`), as `sim.save` and `sim.load` take it.
    pub slot: String,
    /// The tick the game was saved at.
    pub tick: u64,
    /// How far the game had come, seconds of play.
    pub time_s: f64,
    /// The state hash at the save.
    pub hash: String,
    /// When the save was written, seconds since the Unix epoch (the file's time); `None`
    /// when the host cannot tell.
    pub saved_at: Option<i64>,
}

/// A saved game's row: its words in the language in use (`text`, else the engine's
/// `menu.save_row`, or `menu.save_row_tick` when the time it was written is not known), with
/// the slot, the time and the game's progress as its arguments; the click sends `sim.load`
/// with the slot, as a button's `command` does.
fn save_row(
    save: &SaveRow,
    text: &Option<Words>,
    variable: &dyn Fn(&str) -> Value,
    texts: &dyn Translate,
) -> ElementRow {
    // When it was written, as a person reads it; empty when the host cannot tell.
    let when = save.saved_at.map(civil_utc).unwrap_or_default();
    let mut args: BTreeMap<String, Arg> = BTreeMap::new();
    args.insert("slot".into(), Arg::Literal(json!(save.slot)));
    args.insert("tick".into(), Arg::Literal(json!(save.tick)));
    args.insert("time_s".into(), Arg::Literal(json!(save.time_s)));
    args.insert("when".into(), Arg::Literal(Value::String(when)));
    let key = match (text, save.saved_at.is_some()) {
        (Some(Words::Key { key, .. }), _) => key.clone(),
        (_, true) => "menu.save_row".into(),
        (_, false) => "menu.save_row_tick".into(),
    };
    if let Some(Words::Key { args: given, .. }) = text {
        for (name, arg) in given {
            args.insert(name.clone(), arg.clone());
        }
    }
    let words = Words::Key { key, args };
    ElementRow {
        id: save.slot.clone(),
        text: words.resolve(&Value::Null, variable, texts),
        keys: Vec::new(),
        chosen: false,
        color: None,
        points: None,
        lit: None,
        act: Some(json!({
            "op": "command",
            "command": "sim.load",
            "params": {"slot": save.slot}
        })),
        clash: false,
    }
}

/// The moment `unix_s` seconds since the epoch as a person reads it, in UTC to the minute:
/// `2026-12-06 09:41`. A time outside the years 1 to 9999 is shown by its year only.
pub fn civil_utc(unix_s: i64) -> String {
    const DAY: i64 = 24 * 60 * 60;
    // Howard Hinnant's `civil_from_days` (public domain): the days since 1970-01-01 to a date.
    let days = unix_s.div_euclid(DAY);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    if !(1..=9999).contains(&year) {
        return format!("{year}");
    }
    let secs = unix_s.rem_euclid(DAY);
    let (hh, mm) = (secs / 3600, (secs % 3600) / 60);
    format!("{year:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
}

/// The menus of a project and which are the engine's: a pack's menu of the same id replaces
/// the engine's or an earlier pack's, in its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// The menus with the pack that gave each (`None`: the engine's own), in order.
    pub menus: Vec<Entry>,
    /// What is wrong with the packs' menu files, as sentences naming the file, the field and
    /// the nearest valid value: a file that could not be read (the menu before it stays) and
    /// a button that opens or sends what there is not (the menu stays). Never a refusal.
    pub problems: Vec<String>,
    /// The sentence of [`Self::problems`] for each menu whose last file could not be read, by
    /// the menu's id.
    unread: BTreeMap<String, String>,
    /// The sentence an open menu shows over the picture: what is wrong with a file that was
    /// read again while the game runs (2026-12-23), until it can be read. `None` for the files
    /// of an open, whose problems a host's answer lists.
    pub shown_problem: Option<String>,
    /// The files under `assets/` of the project's packs, for [`Self::missing_images`]; `None`
    /// where they are not known (the menus of a bundle, a host without a project).
    assets: Option<Arc<BTreeSet<String>>>,
}

/// The images of a screen's items, paths inside `assets/`: the marks of its scores and its
/// `image` items'.
fn item_images(screen: &Screen) -> impl Iterator<Item = String> + '_ {
    Menu::items(screen).flat_map(|item| match &item.kind {
        Kind::Score { lit, dark, .. } => vec![lit.clone(), dark.clone()],
        Kind::Image { image, .. } => vec![image.clone()],
        _ => Vec::new(),
    })
}

/// The sentence for an image `file` draws that no pack has.
fn missing_image(file: &str, image: &str) -> String {
    format!(
        "{file}: draws the image `{image}`, which no pack has under assets/; add it with its \
         licence record (it is not drawn until then)"
    )
}

/// A menu and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The menu.
    pub menu: Arc<Menu>,
    /// The pack that gave it; `None` for the engine's own.
    pub pack: Option<String>,
}

impl Entry {
    /// Its file as an error names it: `pack/menus/<id>.json`, or `the engine's <id> menu`.
    pub fn file(&self) -> String {
        self.pack.as_ref().map_or_else(
            || format!("the engine's {} menu", self.menu.id),
            |pack| format!("{pack}/{}", menu_path(&self.menu.id)),
        )
    }
}

impl Catalog {
    /// The engine's own menus: `start`, `pause` and `settings`, parsed from the files it
    /// ships (a unit test keeps them readable).
    pub fn engine() -> Catalog {
        // Infallible: the files are the engine's own, compiled in, and a unit test parses them
        // and reads each under the id it is listed by here
        // (`the_engine_s_own_menus_read_and_the_pause_one_is_three_columns`).
        #[allow(clippy::expect_used)]
        let menus = BUILTIN_TEXTS
            .iter()
            .map(|(id, text)| {
                let menu = Menu::parse(text, &format!("the engine's {id} menu"))
                    .expect("the engine's own menu files are parsed by a unit test");
                Entry {
                    menu: Arc::new(menu),
                    pack: None,
                }
            })
            .collect();
        Catalog {
            menus,
            ..Catalog::default()
        }
    }

    /// A catalog of `menu` and nothing else: what checks the commands of one menu.
    pub fn alone(menu: &Arc<Menu>) -> Catalog {
        Catalog {
            menus: vec![Entry {
                menu: Arc::clone(menu),
                pack: None,
            }],
            ..Catalog::default()
        }
    }

    /// The engine's menus under the packs': each `pack` is the menus of one pack in load
    /// order with the pack's id, a later pack's menu of the same id replacing an earlier one's.
    pub fn of_packs(packs: &[(&str, &[Arc<Menu>])]) -> Catalog {
        let mut catalog = Catalog::engine();
        for (pack, menus) in packs {
            catalog.add_pack(pack, menus);
        }
        catalog
    }

    /// Adds the menus of `pack`, replacing those of an id already there, in its place. A file
    /// that could not be read replaces nothing: the menu before it (an earlier pack's, the
    /// engine's) stays, and a sentence of [`Catalog::problems`] says why.
    pub fn add_pack(&mut self, pack: &str, menus: &[Arc<Menu>]) {
        for menu in menus {
            if let Some(why) = &menu.broken {
                let id = &menu.id;
                let instead = match self.get(id).map(|earlier| earlier.pack.as_deref()) {
                    Some(None) => format!("the engine's {id} menu is shown instead"),
                    Some(Some(earlier)) => {
                        format!("the {id} menu of `{earlier}` is shown instead")
                    }
                    None => String::from("the file is left out"),
                };
                let problem = format!("{why}; {instead}");
                self.unread.insert(id.clone(), problem.clone());
                self.problems.push(problem);
                continue;
            }
            self.unread.remove(&menu.id);
            let entry = Entry {
                menu: Arc::clone(menu),
                pack: Some(pack.to_string()),
            };
            // A style replaces a style and a menu a menu of the same id: a mod's style file
            // `pause` does not take the place of the game's pause menu.
            let is_style = menu.defines.is_some();
            match self
                .menus
                .iter_mut()
                .find(|e| e.menu.id == menu.id && e.menu.defines.is_some() == is_style)
            {
                Some(earlier) => *earlier = entry,
                None => self.menus.push(entry),
            }
        }
    }

    /// The menu `id`, when the catalog has it (a style file of the menus folder is no menu).
    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.menus
            .iter()
            .find(|e| e.menu.id == id && e.menu.defines.is_none())
    }

    /// The ids of the menus, in order, as an error lists them (not the styles').
    pub fn ids(&self) -> Vec<&str> {
        self.menus
            .iter()
            .filter(|e| e.menu.defines.is_none())
            .map(|e| e.menu.id.as_str())
            .collect()
    }

    /// The style file `id` of the menus folder, with the pack that gave it, when the catalog
    /// has one (`gamecraft_menu_style`, 2026-12-22).
    pub fn style(&self, id: &str) -> Option<(&Arc<Style>, &Option<String>)> {
        self.menus.iter().find_map(|e| {
            (e.menu.id == id)
                .then_some(e.menu.defines.as_ref())
                .flatten()
                .map(|style| (style, &e.pack))
        })
    }

    /// The ids of the style files, in order.
    pub fn style_ids(&self) -> Vec<&str> {
        self.menus
            .iter()
            .filter(|e| e.menu.defines.is_some())
            .map(|e| e.menu.id.as_str())
            .collect()
    }

    /// `style` with every style it extends laid under it, as far as [`MAX_EXTENDS`] styles,
    /// then the catalog's `default` style when `with_default` and it is not in the chain
    /// already. A style it names that the catalog lacks, or a chain that comes back on itself,
    /// is a problem naming `file` and `field`; the rest stands.
    fn resolve_style(&self, style: &Style, file: &str, field: &str, with_default: bool) -> Style {
        let mut out = style.clone();
        let mut seen: Vec<String> = Vec::new();
        let mut next = style.extends.clone();
        let mut depth = 0;
        while let Some(id) = next.take() {
            if seen.contains(&id) || depth >= crate::menu_style::MAX_EXTENDS {
                out.problems.push(format!(
                    "{file}: {field}: the styles extend each other in a ring or past {} deep \
                     (at \"{id}\"); the chain stops there",
                    crate::menu_style::MAX_EXTENDS
                ));
                break;
            }
            depth += 1;
            match self.style(&id) {
                Some((base, _)) => {
                    next = base.extends.clone();
                    out = out.over(base);
                    seen.push(id);
                }
                None => {
                    let known = self.style_ids();
                    out.problems.push(format!(
                        "{file}: {field}: no style \"{id}\" in the menus folder{}; the engine's \
                         look stands in",
                        if known.is_empty() {
                            String::from(" (there is none)")
                        } else {
                            format!(" (the styles are {})", known.join(", "))
                        }
                    ));
                    seen.push(id);
                }
            }
        }
        if with_default
            && !seen
                .iter()
                .any(|id| id == crate::menu_style::DEFAULT_STYLE_ID)
            && let Some((base, _)) = self.style(crate::menu_style::DEFAULT_STYLE_ID)
        {
            out = out.over(base);
        }
        out
    }

    /// The style a screen of a menu is drawn with: the screen's own over the menu's, over the
    /// styles they extend, over the catalog's `default` style file when there is one; the
    /// engine's look for what none of them says. The problems of all of them come with it.
    pub fn style_of(&self, menu: &str, screen: Option<&str>) -> Style {
        let Some(entry) = self.get(menu) else {
            return Style::default();
        };
        let file = entry.file();
        let menu_style = entry
            .menu
            .style
            .as_ref()
            .map(|s| self.resolve_style(s, &file, "style", true))
            .unwrap_or_else(|| self.resolve_style(&Style::default(), &file, "style", true));
        let Some((index, screen)) = entry
            .menu
            .screens
            .iter()
            .enumerate()
            .find(|(_, s)| screen.is_none_or(|id| s.id == id))
        else {
            return menu_style;
        };
        match &screen.style {
            Some(own) => self
                .resolve_style(own, &file, &format!("screens[{index}].style"), false)
                .over(&menu_style),
            None => menu_style,
        }
    }

    /// What is wrong with the styles of the catalog, its style files' and its menus' and
    /// screens', as sentences naming the file and the field (`menu.check` lists them).
    pub fn style_problems(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |problems: &[String]| {
            for p in problems {
                if !out.contains(p) {
                    out.push(p.clone());
                }
            }
        };
        for entry in &self.menus {
            if let Some(style) = &entry.menu.defines {
                add(&self
                    .resolve_style(style, &entry.file(), "extends", false)
                    .problems);
                continue;
            }
            for screen in &entry.menu.screens {
                add(&self.style_of(&entry.menu.id, Some(&screen.id)).problems);
            }
        }
        out
    }

    /// Every image the menus may draw (paths inside `assets/`), each with the files that name
    /// it: the backdrop and the panel of the style files and of the menus' and the screens'
    /// own styles, the marks of the scores and the `image` items'. All of them, whichever menu is open: a host
    /// hands them over before the first one is.
    pub fn images(&self) -> BTreeMap<String, Vec<String>> {
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in &self.menus {
            let menu = &entry.menu;
            let styles = menu
                .defines
                .as_deref()
                .into_iter()
                .chain(menu.style.as_ref())
                .chain(menu.screens.iter().filter_map(|s| s.style.as_ref()));
            let marks = menu.screens.iter().flat_map(item_images);
            for image in styles.flat_map(Style::images).chain(marks) {
                let files = out.entry(image).or_default();
                let file = entry.file();
                if !files.contains(&file) {
                    files.push(file);
                }
            }
        }
        out
    }

    /// The catalog with the files its project's packs have under `assets/`: an image a menu or
    /// a style file names that is none of them is among its problems, by the file that names
    /// it. Such a menu stays, and the colour stands in for the image.
    pub fn with_assets(mut self, assets: BTreeSet<String>) -> Catalog {
        for (image, files) in self.images() {
            if !assets.contains(&image) {
                self.problems
                    .extend(files.iter().map(|file| missing_image(file, &image)));
            }
        }
        self.assets = Some(Arc::new(assets));
        self
    }

    /// The images the menu `menu` draws, with its screens' whole styles, that no pack of the
    /// project has, as sentences naming the menu's file. None when the packs' files are not
    /// known ([`Self::with_assets`]).
    pub fn missing_images(&self, menu: &str) -> Vec<String> {
        let (Some(entry), Some(assets)) = (self.get(menu), &self.assets) else {
            return Vec::new();
        };
        let images: BTreeSet<String> = entry
            .menu
            .screens
            .iter()
            .flat_map(|screen| {
                let style = self.style_of(menu, Some(&screen.id));
                style.images().into_iter().chain(item_images(screen))
            })
            .collect();
        images
            .difference(assets)
            .map(|image| missing_image(&entry.file(), image))
            .collect()
    }

    /// The keys of the language files the menus name. What `locale.check` counts as used.
    pub fn keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for entry in &self.menus {
            out.extend(entry.menu.keys());
        }
        out
    }

    /// The last file of the menu `id` could not be read (`why`, a sentence), and the menu of
    /// the catalog is the one read before it.
    pub fn keep_last(&mut self, id: &str, why: &str) {
        self.unread.insert(id.to_string(), why.to_string());
        self.problems.push(why.to_string());
    }

    /// Whether a menu of the catalog has a row of tabs.
    pub fn has_tabs(&self) -> bool {
        self.menus
            .iter()
            .any(|entry| !entry.menu.tab_screens().is_empty())
    }

    /// The menus a condition opens while it holds ([`Menu::opens`]), in order: the first
    /// whose condition holds is the one a host opens when no menu is open.
    pub fn opening(&self) -> impl Iterator<Item = &Menu> {
        self.menus
            .iter()
            .filter(|entry| entry.menu.opens.is_some())
            .map(|entry| &*entry.menu)
    }

    /// The catalog once every pack's menus are in it: the buttons that open a menu or a screen
    /// there is not are among its problems. Such a menu stays, for its other rows are good;
    /// the button says what is wrong when it is pressed.
    pub fn linked(mut self) -> Catalog {
        let problems: Vec<String> = self
            .menus
            .iter()
            .flat_map(|entry| entry.menu.link_problems(&self, &entry.file()))
            .collect();
        self.problems.extend(problems);
        self
    }

    /// Every button that sends a `command` that is none of `commands` (a host hands its whole
    /// registry: the engine's and its own), as sentences naming the menu's file, the button
    /// and the nearest command.
    pub fn command_problems(&self, commands: &BTreeSet<&str>) -> Vec<String> {
        let mut out = Vec::new();
        for entry in &self.menus {
            let file = entry.file();
            for (path, item) in entry.menu.placed_items() {
                let Kind::Button { act, .. } = &item.kind else {
                    continue;
                };
                for (field, command, _) in commands_of(act) {
                    if commands.contains(command) {
                        continue;
                    }
                    let why = format!(
                        "{command:?} is no command the registry knows; the id is the one \
                         control-protocol.md lists, like \"view.set\"{}",
                        closest(command, commands.iter().copied())
                    );
                    let at = Where { file: &file };
                    out.push(
                        at.fail(&format!("{path}.act.{field}command"), why)
                            .to_string(),
                    );
                }
            }
        }
        out
    }

    /// Every command a `restart` runs on the new world that is none of `changing` (the
    /// commands that change the world), as sentences naming the menu's file and the command:
    /// `ui.act` refuses such a restart. A command nobody knows is [`Self::command_problems`]'s.
    pub fn restart_problems(
        &self,
        changing: &BTreeSet<&str>,
        commands: &BTreeSet<&str>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        for entry in &self.menus {
            let file = entry.file();
            for (path, item) in entry.menu.placed_items() {
                let Kind::Button { act, .. } = &item.kind else {
                    continue;
                };
                for (field, command, _) in commands_of(act) {
                    if field.is_empty() || changing.contains(command) || !commands.contains(command)
                    {
                        continue;
                    }
                    let at = Where { file: &file };
                    out.push(
                        at.fail(
                            &format!("{path}.act.{field}command"),
                            format!(
                                "{command:?} does not change the world; a restart runs commands \
                                 that do, like \"var.set\""
                            ),
                        )
                        .to_string(),
                    );
                }
            }
        }
        out
    }

    /// Why the last pack that gave a file of the menu `id` could not have it read, when it
    /// could not.
    pub fn unread(&self, id: &str) -> Option<&str> {
        self.unread.get(id).map(String::as_str)
    }

    /// `why` a menu is not to be had, for the error of a command that asks for `id`: what is
    /// wrong with its file, else the menus there are.
    pub fn missing(&self, id: &str) -> String {
        match self.unread(id) {
            Some(why) => format!("its file could not be read ({why})"),
            None => format!("the menus are {}", self.ids().join(", ")),
        }
    }
}

/// Most rows a `bindings` item names, and most actions of one of them.
const MAX_BOUND_ROWS: usize = 256;
const MAX_ACTIONS_TOGETHER: usize = 8;

/// The rows of a `bindings` item: an action's id each, or `{"text": words, "actions": [id]}`
/// for the keys of several together. Whether the controls have the actions is `menu.check`'s.
fn parse_bound_rows(
    at: &Where<'_>,
    path: &str,
    value: &Value,
) -> Result<Vec<BoundRow>, ProjectError> {
    let id_of = |path: &str, v: &Value| -> Result<String, ProjectError> {
        v.as_str()
            .filter(|id| is_plain_name(id))
            .map(str::to_string)
            .ok_or_else(|| {
                at.fail(
                    path,
                    format!(
                        "is {}; it is an action's id, like \"jump\", or {{\"text\": {{\"key\": \
                         ...}}, \"actions\": [ids]}}",
                        shown(v)
                    ),
                )
            })
    };
    let list = |path: &str, v: Option<&Value>, most: usize| -> Result<Vec<Value>, ProjectError> {
        match v {
            Some(Value::Array(list)) if (1..=most).contains(&list.len()) => Ok(list.clone()),
            other => Err(at.fail(
                path,
                format!(
                    "must be a list of 1 to {most} actions by id, like [\"jump\", \"run\"], got {}",
                    other.map_or("nothing".to_string(), shown)
                ),
            )),
        }
    };
    let mut out = Vec::new();
    for (i, row) in list(path, Some(value), MAX_BOUND_ROWS)?.iter().enumerate() {
        let path = format!("{path}[{i}]");
        let Value::Object(map) = row else {
            out.push(BoundRow {
                actions: vec![id_of(&path, row)?],
                text: None,
            });
            continue;
        };
        if let Some(unknown) = map
            .keys()
            .find(|k| !matches!(k.as_str(), "text" | "actions"))
        {
            return Err(at.fail(
                &format!("{path}.{unknown}"),
                format!(
                    "is not a field of a row; the fields are text and actions{}",
                    closest(unknown, ["text", "actions"])
                ),
            ));
        }
        let ids = format!("{path}.actions");
        let actions = list(&ids, map.get("actions"), MAX_ACTIONS_TOGETHER)?
            .iter()
            .enumerate()
            .map(|(j, id)| id_of(&format!("{ids}[{j}]"), id))
            .collect::<Result<Vec<_>, _>>()?;
        let text = match map.get("text") {
            None => None,
            Some(v) => Some(menu_words(at, &format!("{path}.text"), v)?),
        };
        if text.is_none() && actions.len() > 1 {
            return Err(at.fail(
                &format!("{path}.text"),
                "is missing: a row of several actions needs its words",
            ));
        }
        out.push(BoundRow { actions, text });
    }
    Ok(out)
}

/// A confirm dialog of an item: `{"text": words, "yes"?: words, "no"?: words}`.
fn parse_confirm(at: &Where<'_>, path: &str, value: &Value) -> Result<Confirm, ProjectError> {
    let Value::Object(map) = value else {
        return Err(at.fail(
            path,
            format!(
                "must be an object {{\"text\": {{\"key\": ...}}, \"yes\"?: ..., \"no\"?: ...}}, got {}",
                shown(value)
            ),
        ));
    };
    if let Some(unknown) = map
        .keys()
        .find(|k| !matches!(k.as_str(), "text" | "yes" | "no"))
    {
        return Err(at.fail(
            &format!("{path}.{unknown}"),
            format!(
                "is not a field of a confirm; the fields are text, yes and no{}",
                closest(unknown, ["text", "yes", "no"])
            ),
        ));
    }
    let text = map.get("text").ok_or_else(|| {
        at.fail(
            &format!("{path}.text"),
            "is missing; it is the question the dialog asks, by key",
        )
    })?;
    let words = |field: &str| -> Result<Option<Words>, ProjectError> {
        map.get(field)
            .map(|v| menu_words(at, &format!("{path}.{field}"), v))
            .transpose()
    };
    Ok(Confirm {
        text: menu_words(at, &format!("{path}.text"), text)?,
        yes: words("yes")?,
        no: words("no")?,
    })
}

/// The `tabs` of a menu: `true` for all its screens, or the ids of the ones that are, in
/// order. An id that is no screen is a problem of the menu ([`Menu::link_problems`]), not of
/// the file: its other tabs are good.
fn parse_tabs(
    at: &Where<'_>,
    value: Option<&Value>,
    screens: &[Screen],
) -> Result<Vec<String>, ProjectError> {
    let list = match value {
        None | Some(Value::Bool(false)) => return Ok(Vec::new()),
        Some(Value::Bool(true)) => return Ok(screens.iter().map(|s| s.id.clone()).collect()),
        Some(Value::Array(list)) => list,
        Some(other) => {
            return Err(at.fail(
                "tabs",
                format!(
                    "must be true (every screen is a tab) or a list of the menu's screens by id, \
                     got {}",
                    shown(other)
                ),
            ));
        }
    };
    if list.len() > MAX_SCREENS {
        return Err(at.fail(
            "tabs",
            format!(
                "lists {} tabs; a menu has at most {MAX_SCREENS} screens",
                list.len()
            ),
        ));
    }
    list.iter()
        .enumerate()
        .map(|(i, id)| match id.as_str() {
            Some(id) if is_plain_name(id) => Ok(id.to_string()),
            _ => Err(at.fail(
                &format!("tabs[{i}]"),
                format!(
                    "is {}; it is the id of a screen of this menu, like {:?}",
                    shown(id),
                    screens.first().map_or("main", |s| s.id.as_str())
                ),
            )),
        })
        .collect()
}

/// Where a screen shows its items' help: `"foot"`, or `{"column": 0}`.
fn parse_help_place(at: &Where<'_>, path: &str, value: &Value) -> Result<HelpPlace, ProjectError> {
    let bad = || {
        at.fail(
            path,
            format!(
                "must be \"foot\" (a band over the foot) or {{\"column\": 0}} (the end of a \
                 column, counted from 0), got {}",
                shown(value)
            ),
        )
    };
    match value {
        Value::String(place) if place == "foot" => Ok(HelpPlace::Foot),
        Value::Object(map) if map.len() == 1 => map
            .get("column")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .map(HelpPlace::Column)
            .ok_or_else(bad),
        _ => Err(bad()),
    }
}

fn parse_screen(
    at: &Where<'_>,
    path: &str,
    value: &Value,
    items: &mut usize,
) -> Result<Screen, ProjectError> {
    let Value::Object(map) = value else {
        return Err(at.fail(
            path,
            format!(
                "must be an object {{\"id\", \"title\", \"columns\": [...], \"foot\": {{...}}}}, got {}",
                shown(value)
            ),
        ));
    };
    const FIELDS: [&str; 9] = [
        "id", "title", "tab", "help", "columns", "foot", "card", "tint", "style",
    ];
    if let Some(unknown) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(at.fail(
            &format!("{path}.{unknown}"),
            format!(
                "is not a field of a screen; the fields are id, title, tab, help, columns, \
                 foot, card, tint and style{}",
                closest(unknown, FIELDS)
            ),
        ));
    }
    // A screen's own style, read leniently: a wrong field is a problem, never a refusal.
    let style = map
        .get("style")
        .map(|v| Style::parse_value(v, at.file, &format!("{path}.style")));
    let card = match map.get("card") {
        None => false,
        Some(Value::Bool(card)) => *card,
        Some(other) => {
            return Err(at.fail(
                &format!("{path}.card"),
                format!("must be true or false, got {}", shown(other)),
            ));
        }
    };
    let tint = match map.get("tint") {
        None => None,
        Some(v) => Some(parse_tint(at, &format!("{path}.tint"), v)?),
    };
    let id = match map.get("id") {
        None => "main".to_string(),
        Some(Value::String(id)) if is_plain_name(id) => id.clone(),
        Some(other) => {
            return Err(at.fail(
                &format!("{path}.id"),
                format!(
                    "{other} is not a plain name: 1 to 64 ASCII letters, digits, `-` and `_`; \
                     left out it is \"main\""
                ),
            ));
        }
    };
    let title = map.get("title").ok_or_else(|| {
        at.fail(
            &format!("{path}.title"),
            "is missing; it is the screen's title, by key",
        )
    })?;
    let title = menu_words(at, &format!("{path}.title"), title)?;
    let tab = match map.get("tab") {
        None => None,
        Some(v) => Some(menu_words(at, &format!("{path}.tab"), v)?),
    };
    let help = match map.get("help") {
        None => None,
        Some(v) => Some(parse_help_place(at, &format!("{path}.help"), v)?),
    };
    let columns = match map.get("columns") {
        Some(Value::Array(columns)) if !columns.is_empty() => columns,
        Some(other) => {
            return Err(at.fail(
                &format!("{path}.columns"),
                format!(
                    "must be a list of columns with at least one, got {}",
                    shown(other)
                ),
            ));
        }
        None => {
            return Err(at.fail(
                &format!("{path}.columns"),
                "is missing; it is the list of the screen's columns, each {\"items\": [...]}",
            ));
        }
    };
    if columns.len() > MAX_COLUMNS {
        return Err(at.fail(
            &format!("{path}.columns"),
            format!(
                "lists {} columns; a screen has at most {MAX_COLUMNS}",
                columns.len()
            ),
        ));
    }
    let mut out = Vec::new();
    for (c, column) in columns.iter().enumerate() {
        let cpath = format!("{path}.columns[{c}]");
        out.push(parse_column(at, &cpath, column, items)?);
    }
    let mut foot = Foot {
        refusal: true,
        items: Vec::new(),
    };
    if let Some(value) = map.get("foot") {
        let Value::Object(f) = value else {
            return Err(at.fail(
                &format!("{path}.foot"),
                format!(
                    "must be an object {{\"refusal\": true, \"items\": [...]}}, got {}",
                    shown(value)
                ),
            ));
        };
        if let Some(unknown) = f
            .keys()
            .find(|k| !matches!(k.as_str(), "refusal" | "items"))
        {
            return Err(at.fail(
                &format!("{path}.foot.{unknown}"),
                format!(
                    "is not a field of a foot; the fields are refusal and items{}",
                    closest(unknown, ["refusal", "items"])
                ),
            ));
        }
        if let Some(v) = f.get("refusal") {
            foot.refusal = v.as_bool().ok_or_else(|| {
                at.fail(
                    &format!("{path}.foot.refusal"),
                    format!("must be true or false, got {}", shown(v)),
                )
            })?;
        }
        if let Some(Value::Array(list)) = f.get("items") {
            for (i, item) in list.iter().enumerate() {
                let ipath = format!("{path}.foot.items[{i}]");
                let item = parse_item(at, &ipath, item, items)?;
                if foot.items.iter().any(|it: &Item| it.id == item.id) {
                    return Err(at.fail(
                        &format!("{ipath}.id"),
                        format!("{:?} is the id of an earlier item of the foot", item.id),
                    ));
                }
                foot.items.push(item);
            }
        } else if let Some(other) = f.get("items") {
            return Err(at.fail(
                &format!("{path}.foot.items"),
                format!("must be a list of buttons, got {}", shown(other)),
            ));
        }
    }
    check_field_binds(at, path, &out, &foot)?;
    Ok(Screen {
        id,
        title,
        tab,
        help,
        columns: out,
        foot,
        card,
        tint,
        style,
    })
}

/// The prefix of a parameter of a `command` button that reads a text field of its screen:
/// `field.<item>` is the value of the field `item` (2026-12-20). A menu's words bind a world
/// variable's or a record's value the same way (`{"bind": "var.score"}`).
pub const FIELD_BINDING: &str = "field.";

/// The item a binding to a text field names (`field.name` gives `name`), `None` for another
/// binding or for no plain item's id after the prefix.
pub fn is_field_binding(name: &str) -> Option<&str> {
    let item = name.strip_prefix(FIELD_BINDING)?;
    is_plain_name(item).then_some(item)
}

/// A command a button's `act` sends: where it stands in the `act` (nothing for the op
/// `command`, `then[1].` for one a `restart` runs), its id and its parameters.
type SentCommand<'a> = (String, &'a str, Option<&'a Map<String, Value>>);

/// The commands a button's `act` sends.
fn commands_of(act: &Map<String, Value>) -> Vec<SentCommand<'_>> {
    let sent: Vec<(String, &Map<String, Value>)> = match act.get("op").and_then(Value::as_str) {
        Some("command") => vec![(String::new(), act)],
        Some("restart") => act
            .get("then")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, entry)| Some((format!("then[{i}]."), entry.as_object()?)))
            .collect(),
        _ => Vec::new(),
    };
    sent.into_iter()
        .filter_map(|(at, map)| {
            let command = map.get("command").and_then(Value::as_str)?;
            Some((at, command, map.get("params").and_then(Value::as_object)))
        })
        .collect()
}

/// Every `command` button of a screen whose parameters bind a text field
/// (`{"bind": "field.<id>"}`) names a `field` item of that screen, in one of its columns or in
/// its foot: the error names the button's parameter, the field it binds and the fields the
/// screen has. A bind of another store (`var.<name>`) is the command's to read.
fn check_field_binds(
    at: &Where<'_>,
    path: &str,
    columns: &[Column],
    foot: &Foot,
) -> Result<(), ProjectError> {
    let mut fields: Vec<&str> = Vec::new();
    for item in columns
        .iter()
        .flat_map(|c| c.items.iter())
        .chain(foot.items.iter())
    {
        if matches!(item.kind, Kind::Field { .. }) {
            fields.push(item.id.as_str());
        }
    }
    let in_columns = columns.iter().enumerate().flat_map(|(c, column)| {
        let items = column.items.iter().enumerate();
        items.map(move |(i, item)| (format!("{path}.columns[{c}].items[{i}]"), item))
    });
    let in_foot = foot.items.iter().enumerate();
    let in_foot = in_foot.map(|(i, item)| (format!("{path}.foot.items[{i}]"), item));
    let mut buttons: Vec<(String, &Map<String, Value>)> = Vec::new();
    for (path, item) in in_columns.chain(in_foot) {
        if let Kind::Button { act, .. } = &item.kind {
            for (field, _, params) in commands_of(act) {
                if let Some(params) = params {
                    buttons.push((format!("{path}.act.{field}params"), params));
                }
            }
        }
    }
    for (button, params) in buttons {
        for (name, value) in params {
            // A parameter that is a bind and nothing else (`{"bind": "..."}`).
            let Some(bind) = value
                .as_object()
                .filter(|object| object.len() == 1)
                .and_then(|object| object.get("bind"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            if !bind.starts_with(FIELD_BINDING) {
                continue;
            }
            let field_path = format!("{button}.{name}");
            let Some(item) = is_field_binding(bind) else {
                return Err(at.fail(
                    &field_path,
                    format!(
                        "binds {bind:?}, which names no text field; it is \"{FIELD_BINDING}<item>\", \
                         the id of a text field of this screen"
                    ),
                ));
            };
            if !fields.contains(&item) {
                return Err(at.fail(
                    &field_path,
                    format!(
                        "binds {bind:?}, which is not a text field of this screen; {}",
                        if fields.is_empty() {
                            "the screen has no text field".to_string()
                        } else {
                            format!("its text fields are {}", fields.join(", "))
                        }
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Reads a screen's `tint`: `{"bind": "var.winner", "colors": {"Liese": [r, g, b]}, "else":
/// [...]}`; the error names the field.
fn parse_tint(at: &Where<'_>, path: &str, value: &Value) -> Result<Tint, ProjectError> {
    let Value::Object(map) = value else {
        return Err(at.fail(
            path,
            format!(
                "must be an object {{\"bind\": \"var.winner\", \"colors\": {{...\"Liese\": [r, g, \
                 b]}}}}, got {}",
                shown(value)
            ),
        ));
    };
    if let Some(unknown) = map
        .keys()
        .find(|k| !matches!(k.as_str(), "bind" | "colors" | "else"))
    {
        return Err(at.fail(
            &format!("{path}.{unknown}"),
            format!(
                "is not a field of a tint; the fields are bind, colors and else{}",
                closest(unknown, ["bind", "colors", "else"])
            ),
        ));
    }
    let bind = match map.get("bind").and_then(Value::as_str) {
        Some(bind) if is_var_binding(bind).is_some() => bind.to_string(),
        Some(bind) => {
            return Err(at.fail(
                &format!("{path}.bind"),
                format!(
                    "binds {bind:?}, which is not a world variable; a tint's is the variable \
                     whose value names a colour, like \"var.winner\""
                ),
            ));
        }
        None => {
            return Err(at.fail(
                &format!("{path}.bind"),
                "is missing; it is the world variable whose value names a colour, like \
                 \"var.winner\"",
            ));
        }
    };
    let colors = match map.get("colors") {
        Some(Value::Object(colors)) => colors,
        Some(other) => {
            return Err(at.fail(
                &format!("{path}.colors"),
                format!(
                    "must be an object from a value of the variable (\"Liese\") to a colour, got {}",
                    shown(other)
                ),
            ));
        }
        None => {
            return Err(at.fail(
                &format!("{path}.colors"),
                "is missing; it is the colours by the value of the variable, like {\"Liese\": \
                 [0.45, 0.78, 1.0]}",
            ));
        }
    };
    if colors.is_empty() || colors.len() > MAX_TINT_COLORS {
        return Err(at.fail(
            &format!("{path}.colors"),
            format!(
                "names {} colours; a tint names 1 to {MAX_TINT_COLORS}",
                colors.len()
            ),
        ));
    }
    let mut out = BTreeMap::new();
    for (name, color) in colors {
        if name.is_empty() || name.chars().count() > MAX_TINT_NAME_CHARS {
            return Err(at.fail(
                &format!("{path}.colors.{name}"),
                format!(
                    "is not the name of a value: 1 to {MAX_TINT_NAME_CHARS} characters, as the \
                     variable holds it"
                ),
            ));
        }
        out.insert(
            name.clone(),
            crate::hud::color(at, &format!("{path}.colors.{name}"), color)?,
        );
    }
    let fallback = match map.get("else") {
        None => None,
        Some(v) => Some(crate::hud::color(at, &format!("{path}.else"), v)?),
    };
    Ok(Tint {
        bind,
        colors: out,
        fallback,
    })
}

fn parse_column(
    at: &Where<'_>,
    path: &str,
    value: &Value,
    items: &mut usize,
) -> Result<Column, ProjectError> {
    let Value::Object(map) = value else {
        return Err(at.fail(
            path,
            format!(
                "must be an object {{\"width\": 0.3, \"items\": [...]}}, got {}",
                shown(value)
            ),
        ));
    };
    if let Some(unknown) = map
        .keys()
        .find(|k| !matches!(k.as_str(), "width" | "items"))
    {
        return Err(at.fail(
            &format!("{path}.{unknown}"),
            format!(
                "is not a field of a column; the fields are width and items{}",
                closest(unknown, ["width", "items"])
            ),
        ));
    }
    let mut width = None;
    if let Some(v) = map.get("width") {
        let w = crate::hud::number(at, &format!("{path}.width"), v, 0.05, 1.0)?;
        width = Some(w);
    }
    let list = match map.get("items") {
        Some(Value::Array(list)) => list,
        Some(other) => {
            return Err(at.fail(
                &format!("{path}.items"),
                format!("must be a list of items, got {}", shown(other)),
            ));
        }
        None => {
            return Err(at.fail(
                &format!("{path}.items"),
                "is missing; it is the column's items, from the top",
            ));
        }
    };
    let mut out = Vec::new();
    let mut ids = BTreeSet::new();
    for (i, item) in list.iter().enumerate() {
        let ipath = format!("{path}.items[{i}]");
        let item = parse_item(at, &ipath, item, items)?;
        if !ids.insert(item.id.clone()) {
            return Err(at.fail(
                &format!("{ipath}.id"),
                format!("{:?} is the id of an earlier item of this column", item.id),
            ));
        }
        out.push(item);
    }
    Ok(Column { width, items: out })
}

/// Whether `id` is an item's default id: the kind and its place in the column.
fn default_id(kind: &str, index: usize) -> String {
    format!("{kind}{index}")
}

fn parse_item(
    at: &Where<'_>,
    path: &str,
    value: &Value,
    items: &mut usize,
) -> Result<Item, ProjectError> {
    *items += 1;
    if *items > MAX_ITEMS {
        return Err(at.fail(
            path,
            format!(
                "the screen has more than {MAX_ITEMS} items, its columns and its foot together"
            ),
        ));
    }
    let Value::Object(map) = value else {
        return Err(at.fail(
            path,
            format!(
                "must be an object {{\"kind\": \"button\" | \"choice\" | \"slider\" | \"bindings\" \
                 | \"text\" | \"field\" | \"saves\" | \"score\", ...}}, got {}",
                shown(value)
            ),
        ));
    };
    let kind = map.get("kind").and_then(Value::as_str).ok_or_else(|| {
        at.fail(
            &format!("{path}.kind"),
            "is missing; it is button, choice, slider, bindings, text, field, saves or score",
        )
    })?;
    let index = *items;
    let mut item = Item {
        id: map
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| is_plain_name(id))
            .map(str::to_string)
            .unwrap_or_else(|| default_id(kind, index.saturating_sub(1))),
        kind: Kind::Bindings {
            bound_only: false,
            actions: None,
        },
        heading: None,
        help: None,
        space: None,
        when: None,
        enabled: None,
        confirm: None,
        done: None,
        look: None,
        disable_fixed: false,
    };
    const KINDS: [&str; 9] = [
        "button", "choice", "slider", "bindings", "text", "field", "saves", "score", "image",
    ];
    let allowed: &[&str] = match kind {
        "button" => &[
            "id", "kind", "text", "act", "heading", "help", "space", "enabled", "confirm", "done",
            "look",
        ],
        "choice" => &[
            "id",
            "kind",
            "setting",
            "text",
            "heading",
            "help",
            "space",
            "max_rows",
            "min_rows",
            "unavailable",
        ],
        "slider" => &[
            "id",
            "kind",
            "bus",
            "setting",
            "text",
            "heading",
            "help",
            "space",
            "unavailable",
        ],
        "bindings" => &[
            "id",
            "kind",
            "heading",
            "help",
            "space",
            "bound_only",
            "actions",
        ],
        "text" => &["id", "kind", "text", "heading", "space"],
        "field" => &[
            "id",
            "kind",
            "label",
            "value",
            "max_chars",
            "placeholder",
            "heading",
            "help",
            "space",
        ],
        "saves" => &[
            "id", "kind", "heading", "help", "space", "text", "max_rows", "min_rows", "confirm",
            "done",
        ],
        "score" => &[
            "id", "kind", "heading", "space", "sides", "of", "lit", "dark",
        ],
        "image" => &["id", "kind", "image", "height", "heading", "space"],
        other => {
            return Err(at.fail(
                &format!("{path}.kind"),
                format!(
                    "{other:?} is not a kind of item; an item is a button, a choice, a slider, \
                     the bindings, text, a text field, the saved games, a score or an image{}",
                    closest(other, KINDS)
                ),
            ));
        }
    };
    let allowed: Vec<&str> = allowed.iter().copied().chain(["when"]).collect();
    let allowed = allowed.as_slice();
    if let Some(unknown) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(at.fail(
            &format!("{path}.{unknown}"),
            format!(
                "is not a field of a {kind}; the fields are {}{}",
                allowed.join(", "),
                closest(unknown, allowed.iter().copied())
            ),
        ));
    }
    if let Some(v) = map.get("when") {
        item.when = Some(
            v.clone()
                .try_into()
                .map_err(|why: String| at.fail(&format!("{path}.when"), why))?,
        );
    }
    if let Some(v) = map.get("enabled") {
        item.enabled = Some(
            v.clone()
                .try_into()
                .map_err(|why: String| at.fail(&format!("{path}.enabled"), why))?,
        );
    }
    if let Some(v) = map.get("confirm") {
        item.confirm = Some(parse_confirm(at, &format!("{path}.confirm"), v)?);
    }
    if let Some(v) = map.get("done") {
        item.done = Some(menu_words(at, &format!("{path}.done"), v)?);
    }
    if let Some(v) = map.get("look") {
        match v.as_str() {
            Some(look) if is_plain_name(look) => item.look = Some(look.to_string()),
            _ => {
                return Err(at.fail(
                    &format!("{path}.look"),
                    format!(
                        "must be the name of a look of the menu's style, like \"primary\", got {}",
                        shown(v)
                    ),
                ));
            }
        }
    }
    if let Some(v) = map.get("unavailable") {
        item.disable_fixed = match v.as_str() {
            Some("disable") => true,
            Some("hide") => false,
            _ => {
                return Err(at.fail(
                    &format!("{path}.unavailable"),
                    format!(
                        "is {}; a setting that cannot be changed where the game runs is left \
                         out with \"hide\", or drawn disabled with its reason with \"disable\"",
                        shown(v)
                    ),
                ));
            }
        };
    }
    if let Some(id) = map.get("id")
        && item.id != *id.as_str().unwrap_or("")
    {
        return Err(at.fail(
            &format!("{path}.id"),
            format!(
                "{} is not a plain name: 1 to 64 ASCII letters, digits, `-` and `_`",
                shown(id)
            ),
        ));
    }
    if let Some(heading) = map.get("heading") {
        item.heading = Some(menu_words(at, &format!("{path}.heading"), heading)?);
    }
    if let Some(help) = map.get("help") {
        item.help = Some(menu_words(at, &format!("{path}.help"), help)?);
    }
    if let Some(space) = map.get("space") {
        item.space = Some(crate::hud::number(
            at,
            &format!("{path}.space"),
            space,
            0.0,
            MAX_SPACE,
        )?);
    }
    let need = |field: &str| -> Result<&Value, ProjectError> {
        map.get(field).ok_or_else(|| {
            at.fail(
                &format!("{path}.{field}"),
                format!("is missing for a {kind}"),
            )
        })
    };
    match kind {
        "button" => {
            let text = menu_words(at, &format!("{path}.text"), need("text")?)?;
            let given = need("act")?;
            let Value::Object(act) = given else {
                return Err(at.fail(
                    &format!("{path}.act"),
                    format!(
                        "must be the parameters of ui.act, {{\"op\": \"resume\"}}, got {}",
                        shown(given)
                    ),
                ));
            };
            // What the op takes is checked as `ui.act` checks it; the window's own operations
            // on a menu (a press, a move of the selection) are no button's.
            match MenuOp::from_params(act) {
                Err(why) => return Err(at.fail(&format!("{path}.act"), why)),
                Ok(op) if op.is_window_s() => {
                    return Err(at.fail(
                        &format!("{path}.act.op"),
                        format!(
                            "{:?} is an operation of the window on a menu (a press, the keys, \
                             the pointer, a tab, a confirm's answer), not of a button; a \
                             button's op is resume, open, back, command, restart, quit, ...",
                            act.get("op").and_then(Value::as_str).unwrap_or("")
                        ),
                    ));
                }
                Ok(_) => {}
            }
            item.kind = Kind::Button {
                text,
                act: act.clone(),
            };
        }
        "choice" => {
            let given = need("setting")?;
            let setting = given.as_str().and_then(Setting::parse).ok_or_else(|| {
                at.fail(
                    &format!("{path}.setting"),
                    format!(
                        "is {}; the settings are {}{}",
                        shown(given),
                        Setting::names().join(", "),
                        closest(given.as_str().unwrap_or_default(), Setting::names())
                    ),
                )
            })?;
            if let Setting::Player(player) = setting
                && is_number(player)
            {
                return Err(at.fail(
                    &format!("{path}.setting"),
                    format!(
                        "is {}, a number: an item of the kind \"slider\" changes it",
                        shown(given)
                    ),
                ));
            }
            let rows = |field: &str| -> Result<Option<usize>, ProjectError> {
                match map.get(field) {
                    None => Ok(None),
                    Some(v) => {
                        let n = crate::hud::number(
                            at,
                            &format!("{path}.{field}"),
                            v,
                            1.0,
                            MAX_LIST_ROWS as f64,
                        )?;
                        Ok(Some(n as usize))
                    }
                }
            };
            let max_rows = rows("max_rows")?;
            let min_rows = rows("min_rows")?;
            if let (Some(max), Some(min)) = (max_rows, min_rows)
                && min > max
            {
                return Err(at.fail(
                    &format!("{path}.min_rows"),
                    format!(
                        "{min} is above max_rows {max}; a list shows with fewer rows than it \
                             may have, never more"
                    ),
                ));
            }
            if !setting.is_list() && (max_rows.is_some() || min_rows.is_some()) {
                return Err(at.fail(
                    &format!("{path}.max_rows"),
                    format!(
                        "goes with a list ({}); {} is one row a click steps",
                        Setting::names()
                            .into_iter()
                            .filter(|n| Setting::parse(n).is_some_and(|s| s.is_list()))
                            .collect::<Vec<_>>()
                            .join(", "),
                        setting.name()
                    ),
                ));
            }
            let text = match map.get("text") {
                None => None,
                Some(v) => Some(menu_words(at, &format!("{path}.text"), v)?),
            };
            item.kind = Kind::Choice {
                setting,
                text,
                max_rows,
                min_rows,
            };
        }
        "slider" => {
            let sliders = || {
                PlayerSetting::ALL
                    .into_iter()
                    .filter(|s| is_number(*s))
                    .map(PlayerSetting::name)
            };
            let of = match (map.get("bus"), map.get("setting")) {
                (Some(_), Some(_)) => {
                    return Err(at.fail(
                        &format!("{path}.bus"),
                        "stands beside `setting`; a slider moves one of the two",
                    ));
                }
                (None, None) => {
                    return Err(at.fail(
                        &format!("{path}.bus"),
                        "is missing for a slider, which moves the volume of a `bus` or a `setting`",
                    ));
                }
                (Some(given), None) => SliderOf::Bus(
                    given
                        .as_str()
                        .filter(|bus| is_plain_name(bus))
                        .ok_or_else(|| {
                            at.fail(
                                &format!("{path}.bus"),
                                format!(
                                    "is {}; it is the name of a bus, like \"master\"",
                                    shown(given)
                                ),
                            )
                        })?
                        .to_string(),
                ),
                (None, Some(given)) => {
                    let named = given.as_str().and_then(Setting::parse);
                    match named {
                        Some(Setting::Player(setting)) if is_number(setting) => {
                            SliderOf::Setting(setting)
                        }
                        _ => {
                            let steps = if named.is_some() {
                                "; an item of the kind \"choice\" changes that one"
                            } else {
                                ""
                            };
                            let near = closest(given.as_str().unwrap_or_default(), sliders());
                            return Err(at.fail(
                                &format!("{path}.setting"),
                                format!(
                                    "is {}; the settings of a slider are {}{steps}{near}",
                                    shown(given),
                                    sliders().collect::<Vec<_>>().join(", ")
                                ),
                            ));
                        }
                    }
                }
            };
            let text = match map.get("text") {
                None => None,
                Some(v) => Some(menu_words(at, &format!("{path}.text"), v)?),
            };
            item.kind = Kind::Slider { of, text };
        }
        "bindings" => {
            // `bound_only` is a flag: true or false, left out for false.
            let bound_only = match map.get("bound_only") {
                None => false,
                Some(Value::Bool(flag)) => *flag,
                Some(given) => {
                    return Err(at.fail(
                        &format!("{path}.bound_only"),
                        format!("is {}; it is true or false", shown(given)),
                    ));
                }
            };
            let actions = match map.get("actions") {
                None => None,
                Some(v) => Some(parse_bound_rows(at, &format!("{path}.actions"), v)?),
            };
            item.kind = Kind::Bindings {
                bound_only,
                actions,
            };
        }
        "text" => {
            let text = menu_words(at, &format!("{path}.text"), need("text")?)?;
            item.kind = Kind::Text { text };
        }
        "field" => {
            // A text field: its label and its placeholder are words by key, its default is
            // text in one line within its cap, and its cap is 1 to the most a field takes.
            let label = match map.get("label") {
                None => None,
                Some(v) => Some(menu_words(at, &format!("{path}.label"), v)?),
            };
            let max_chars = match map.get("max_chars") {
                None => MAX_FIELD_CHARS,
                Some(v) => match v.as_u64() {
                    Some(n) if (1..=MAX_FIELD_CHARS as u64).contains(&n) => n as usize,
                    Some(n) => {
                        return Err(at.fail(
                            &format!("{path}.max_chars"),
                            format!("is {n}; a text field takes 1 to {MAX_FIELD_CHARS} characters"),
                        ));
                    }
                    None => {
                        return Err(at.fail(
                            &format!("{path}.max_chars"),
                            format!(
                                "must be a whole number from 1 to {MAX_FIELD_CHARS}, got {}",
                                shown(v)
                            ),
                        ));
                    }
                },
            };
            let value = match map.get("value") {
                None => String::new(),
                Some(Value::String(text)) => {
                    check_field_text(at, &format!("{path}.value"), text, max_chars)?;
                    text.clone()
                }
                Some(other) => {
                    return Err(at.fail(
                        &format!("{path}.value"),
                        format!("must be text, got {}", shown(other)),
                    ));
                }
            };
            let placeholder = match map.get("placeholder") {
                None => None,
                Some(v) => Some(menu_words(at, &format!("{path}.placeholder"), v)?),
            };
            item.kind = Kind::Field {
                label,
                value,
                max_chars,
                placeholder,
            };
        }
        "saves" => {
            // A row's words are by key, with the slot and the times as their arguments.
            let text = match map.get("text") {
                None => None,
                Some(v) => {
                    let words = menu_words(at, &format!("{path}.text"), v)?;
                    if words.key().is_none() {
                        return Err(at.fail(
                            &format!("{path}.text"),
                            format!(
                                "is {}; the words of a saved game's row are by key, {{\"key\": \
                                 \"game.save_row\", \"args\": {{...}}}}, with the arguments slot, when, \
                                 tick and time_s",
                                shown(v)
                            ),
                        ));
                    }
                    Some(words)
                }
            };
            let rows = |field: &str| -> Result<Option<usize>, ProjectError> {
                match map.get(field) {
                    None => Ok(None),
                    Some(v) => {
                        let n = crate::hud::number(
                            at,
                            &format!("{path}.{field}"),
                            v,
                            1.0,
                            MAX_LIST_ROWS as f64,
                        )?;
                        Ok(Some(n as usize))
                    }
                }
            };
            let max_rows = rows("max_rows")?;
            let min_rows = rows("min_rows")?;
            if let (Some(max), Some(min)) = (max_rows, min_rows)
                && min > max
            {
                return Err(at.fail(
                    &format!("{path}.min_rows"),
                    format!(
                        "{min} is above max_rows {max}; a list shows with fewer rows than it \
                         may have, never more"
                    ),
                ));
            }
            item.kind = Kind::Saves {
                text,
                max_rows,
                min_rows,
            };
        }
        "image" => {
            let image = crate::hud::image_path(at, &format!("{path}.image"), need("image")?)?;
            let height = match map.get("height") {
                None => None,
                Some(v) => Some(crate::hud::number(
                    at,
                    &format!("{path}.height"),
                    v,
                    1.0,
                    MAX_IMAGE_HEIGHT,
                )?),
            };
            item.kind = Kind::Image { image, height };
        }
        "score" => {
            let given = need("sides")?;
            let Value::Array(sides) = given else {
                return Err(at.fail(
                    &format!("{path}.sides"),
                    format!(
                        "must be the list of the game's sides, each {{\"name\", \"color\", \
                         \"bind\"}}, got {}",
                        shown(given)
                    ),
                ));
            };
            if sides.is_empty() || sides.len() > MAX_SIDES {
                return Err(at.fail(
                    &format!("{path}.sides"),
                    format!("lists {} sides; a score has 1 to {MAX_SIDES}", sides.len()),
                ));
            }
            let mut out = Vec::new();
            for (i, side) in sides.iter().enumerate() {
                let side_path = format!("{path}.sides[{i}]");
                let Value::Object(fields) = side else {
                    return Err(at.fail(
                        &side_path,
                        format!(
                            "must be an object {{\"name\", \"color\", \"bind\"}}, got {}",
                            shown(side)
                        ),
                    ));
                };
                if let Some(unknown) = fields
                    .keys()
                    .find(|k| !matches!(k.as_str(), "name" | "color" | "bind"))
                {
                    return Err(at.fail(
                        &format!("{side_path}.{unknown}"),
                        format!(
                            "is not a field of a side; the fields are name, color and bind{}",
                            closest(unknown, ["name", "color", "bind"])
                        ),
                    ));
                }
                let missing = |field: &str, what: &str| {
                    at.fail(
                        &format!("{side_path}.{field}"),
                        format!("is missing; it is the side's {what}"),
                    )
                };
                let name = menu_words(
                    at,
                    &format!("{side_path}.name"),
                    fields
                        .get("name")
                        .ok_or_else(|| missing("name", "name, by key"))?,
                )?;
                let color = crate::hud::color(
                    at,
                    &format!("{side_path}.color"),
                    fields
                        .get("color")
                        .ok_or_else(|| missing("color", "colour"))?,
                )?;
                let bind = match fields.get("bind").and_then(Value::as_str) {
                    Some(bind) if is_var_binding(bind).is_some() => bind.to_string(),
                    Some(bind) => {
                        return Err(at.fail(
                            &format!("{side_path}.bind"),
                            format!(
                                "binds {bind:?}, which is not a world variable; a side's points \
                                 are a world variable's ({{\"bind\": \"var.score_w\"}})"
                            ),
                        ));
                    }
                    None => {
                        return Err(missing(
                            "bind",
                            "points, a world variable like \"var.score_w\"",
                        ));
                    }
                };
                out.push(Side { name, color, bind });
            }
            let of = crate::hud::number(
                at,
                &format!("{path}.of"),
                need("of")?,
                1.0,
                f64::from(MAX_MARKS),
            )? as u32;
            let lit = crate::hud::image_path(at, &format!("{path}.lit"), need("lit")?)?;
            let dark = crate::hud::image_path(at, &format!("{path}.dark"), need("dark")?)?;
            item.kind = Kind::Score {
                sides: out,
                of,
                lit,
                dark,
            };
        }
        _ => {}
    }
    Ok(item)
}

/// The text of a text field, as a file gives its default: at most `max_chars` characters and
/// no control character (text in one line); the error names the field.
fn check_field_text(
    at: &Where<'_>,
    path: &str,
    text: &str,
    max_chars: usize,
) -> Result<(), ProjectError> {
    let chars = text.chars().count();
    if chars > max_chars {
        return Err(at.fail(
            path,
            format!(
                "is {chars} characters; a text field takes at most {max_chars} (its max_chars)"
            ),
        ));
    }
    if let Some(c) = text.chars().find(|c| c.is_control()) {
        return Err(at.fail(
            path,
            format!(
                "has a control character (U+{:04X}); a text field takes text in one line",
                c as u32
            ),
        ));
    }
    Ok(())
}

/// Words of a menu: as a HUD profile's ([`Words::parse`]), but an argument is a plain
/// value, a world variable's (`{"bind": "var.score"}`) or a record's
/// (`{"bind": "record.best_s"}`): a menu is not a character's, so it reads no binding of
/// one.
fn menu_words(at: &Where<'_>, path: &str, value: &Value) -> Result<Words, ProjectError> {
    let words = Words::parse(at, path, value)?;
    if let Words::Key { args, .. } = &words
        && let Some((name, Arg::Bind(bind))) = args.iter().find(|(_, a)| matches!(a, Arg::Bind(_)))
        && is_var_binding(bind).is_none()
        && is_record_binding(bind).is_none()
    {
        return Err(at.fail(
            &format!("{path}.args.{name}"),
            format!(
                "binds {bind:?}, a character's; a menu's text takes plain values, a world \
                 variable's ({{\"bind\": \"{VAR_BINDING}<name>\"}}) and a record's \
                 ({{\"bind\": \"{RECORD_BINDING}<name>\"}})"
            ),
        ));
    }
    Ok(words)
}

// ------------------------------------------------------------------------- what a menu shows

/// The session's values a menu shows: the HUD profiles, the player's settings, the player's
/// own volumes, and what the open menu remembers. Outside the world, the hash and the journal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    /// The HUD profiles the world allows, with the one in use among them.
    pub profiles: Vec<ProfileRow>,
    /// The profile in use.
    pub current: String,
    /// The profile a pack makes the default.
    pub default: Option<String>,
    /// The player's settings, as a menu lists them.
    pub settings: SettingsView,
    /// The sliders the engine's menus have: the player's own volume of `master`, `music`,
    /// `effects` and `ui`, their names in the language in use.
    pub mixer: Vec<MixRow>,
    /// Every volume of the player the session knows, by bus (a slider of another bus).
    pub volumes: BTreeMap<String, f64>,
    /// The records of the player's runs beside the world (`record.set`), by name: what a
    /// menu's words may show (`{"bind": "record.best_s"}`).
    pub records: BTreeMap<String, f64>,
    /// The engine's own words for the menus, by key, in the language in use: what a row of
    /// the bindings is named by when the language has the action's key (`action.jump`).
    pub words: BTreeMap<String, String>,
    /// The action whose key is being pressed, while a rebind is under way.
    pub rebinding: Option<String>,
    /// Why the last change was refused, until one goes through.
    pub refusal: Option<String>,
    /// How far the menu is scrolled down, in rows: the bindings list's first row, and the
    /// blocks of a column that does not fit whole (`docs/design/ui.md`, *One layout*).
    pub scroll: u32,
    /// Quit was asked and not yet taken.
    pub quit: bool,
    /// Restart was asked (`ui.act` with `restart`) and not yet taken.
    pub restart: bool,
    /// The world's variables, as JSON: what a menu's words may show (`{"bind": "var.score"}`).
    pub vars: BTreeMap<String, Value>,
    /// The saved games of the host's slots, newest first: what a `saves` item lists. A host's
    /// (`Host::menu_view` hands them over); empty from the engine alone.
    pub saves: Vec<SaveRow>,
    /// What was typed into the text fields of the screen shown, by item id: the value in the
    /// field's row in place of its default (2026-12-20). The session's, outside the world, the
    /// hash and the journal; an item the screen has not is never read.
    pub fields: BTreeMap<String, String>,
    /// The text field the window's keys go to, while one is focused: its item id.
    pub focus: Option<String>,
    /// The row the keys or the pad have selected (2026-12-22): drawn with a ring, what Enter
    /// or the pad's south button presses.
    pub selected: Option<Target>,
    /// The keys or the pad moved the selection last, not the scroll: the menu is laid out
    /// scrolled as far as shows the selected row.
    pub follow: bool,
    /// The row under the pointer, as the window last said (`ui.act` with `hover`).
    pub hover: Option<Target>,
    /// What is wrong with a menu file read again while the game runs
    /// ([`Catalog::shown_problem`]).
    pub file_problem: Option<String>,
    /// The row a person is on, whose help is shown (2026-12-23): the last one selected or
    /// under the pointer, whichever came last.
    pub attention: Option<Target>,
    /// The row whose operation is waiting to run (`ui.act` with `activate` and `defer`): drawn
    /// busy, every press refused until it ran (`settle`).
    pub busy: Option<Target>,
    /// The row whose confirm dialog is open, waiting for its yes or no.
    pub confirm: Option<Target>,
    /// The key that question is about, when it is one another action has.
    pub clash: Option<ClashAsk>,
    /// The outcome of the last press of a row: a sentence shown under its item.
    pub result: Option<Outcome>,
    /// The last notice (a toast), with its number: what a window shows for a while.
    pub notice: Option<Notice>,
    /// The menu's style, resolved ([`Catalog::style_of`]).
    pub style: Style,
}

/// A row of a menu by its element's id and its place among the element's rows (0 for an
/// element of one row): what the keys select, the pointer is on, or waits to run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// The element's id in the screen.
    pub element: String,
    /// The row, from 0.
    pub row: usize,
}

/// What came of the last press of a row (2026-12-22): its words under the item, in the
/// error's or the success's colour.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outcome {
    /// The element whose press it was.
    pub element: String,
    /// Whether it went through.
    pub ok: bool,
    /// The sentence.
    pub text: String,
}

/// A notice: a short sentence a window shows for a while over the picture ("Saved to slot
/// 2"), numbered so a window knows a new one from the one it shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notice {
    /// The sentence.
    pub text: String,
    /// Whether it says a success (else an error).
    pub ok: bool,
    /// Its number, counting up over the session.
    pub seq: u64,
}

/// The id of the line a column shows the help in ([`HelpPlace::Column`]): no item's, for it
/// has a dot.
pub const HELP_ID: &str = "screen.help";

/// What the row a person is on means, and where the screen shows it (2026-12-23).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HelpView {
    /// Where: over the foot, or in a column the screen has.
    pub place: HelpPlace,
    /// The element whose help it is; `None` while no row that has one is selected or under
    /// the pointer.
    pub element: Option<String>,
    /// What the element is called ([`Element::title`]).
    pub title: String,
    /// Its help, in the language in use; empty with no element.
    pub text: String,
}

/// A tab of a menu's row of tabs, in the language in use (2026-12-23).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TabView {
    /// The screen it opens (`ui.act` with `tab` and `screen`).
    pub screen: String,
    /// Its words.
    pub text: String,
    /// Whether it is the open one.
    pub open: bool,
}

/// The confirm dialog that is open, in the language in use.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConfirmView {
    /// The row that asked.
    pub element: String,
    pub row: usize,
    /// What is asked about, over the question: the action a key was chosen for. `None`: the
    /// menu's title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The question.
    pub text: String,
    /// The words of the button that goes on.
    pub yes: String,
    /// The words of the button that calls it off.
    pub no: String,
    /// The look of the row that asked, which the button that goes on takes too: what is
    /// dangerous in the menu is so in its dialog. `None`: the style's `primary`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// The words of the button that takes the key off the other actions, on the question of a
    /// key they have too (2026-12-24): `yes` keeps it with both, `no` waits for another key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only: Option<String>,
    /// The key and the actions of that question.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clash: Option<ClashAsk>,
}

/// How an element's words are coloured beyond the plain: a result line's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// An error.
    Error,
    /// A success.
    Ok,
}

impl Values {
    /// The player's own volume of `bus`, 0 to 1; 1 (as the world mixes it) when none was set.
    pub fn volume_of(&self, bus: &str) -> f64 {
        self.volumes
            .get(bus)
            .copied()
            .or_else(|| self.mixer.iter().find(|m| m.bus == bus).map(|m| m.volume))
            .unwrap_or(1.0)
    }
}

/// A HUD profile a menu lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileRow {
    /// The profile's id.
    pub id: String,
    /// Its name as a person reads it.
    pub name: String,
    /// The pack it comes from; `None` for the engine's own.
    pub pack: Option<String>,
}

/// An action of the controls as a menu lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActionRow {
    /// The action's id (`jump`, `fire`).
    pub id: String,
    /// Its label: the engine's own words for it in the language in use when it has a key
    /// (`action.jump`), else the label the controls give.
    pub label: String,
    /// The key of the label in the language files (`action.jump`); `None` for an action a pack
    /// declares, whose label is its own.
    pub label_key: Option<String>,
    /// Its group.
    pub group: String,
    /// What is bound to it, as a person reads it (`W`, `Ctrl+WheelUp`, `MouseLeft`), each
    /// once; empty for an action nothing is bound to.
    pub keys: Vec<String>,
    /// The same as a menu shows them, in the language in use: `Left Shift`, `hold C`, `Left
    /// stick` (2026-12-23).
    #[serde(default)]
    pub names: Vec<String>,
    /// An axis's keys by the side they push to, for a row that shows several actions together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<AxisNames>,
    /// Its keys another action has too, a press of which acts on both (2026-12-24): what the
    /// list says beside the key, and what `input.conflicts` lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clashes: Vec<KeyClash>,
    /// The keys a pack, a mode or the engine gives it that do nothing for it now, because the
    /// player chose them for the actions of `with` (2026-12-25).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gave_way: Vec<KeyClash>,
}

/// A key of an action that other actions have too.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyClash {
    /// The key as a menu shows it (`names`).
    pub key: String,
    /// The other actions, by id.
    pub with: Vec<String>,
}

/// A key chosen in the controls list that other actions have too: what the menu asks before
/// it is bound ([`ConfirmView`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ClashAsk {
    /// The action the key was chosen for, by id.
    pub action: String,
    /// The key as `input.bind` takes it (`KeyC`).
    pub key: String,
    /// The key as a menu shows it (`C`).
    pub name: String,
    /// The other actions, by id.
    pub with: Vec<String>,
}

/// The keys of an axis as a menu shows them, by side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AxisNames {
    /// The keys that push it up.
    pub plus: Vec<String>,
    /// The keys that push it down.
    pub minus: Vec<String>,
    /// The inputs that are the whole axis: a stick, the mouse.
    pub whole: Vec<String>,
}

impl ActionRow {
    /// Its keys as a menu shows them: their names, else the texts of `keys` where a host gives
    /// no names.
    pub fn shown(&self) -> &[String] {
        if self.names.is_empty() {
            &self.keys
        } else {
            &self.names
        }
    }

    /// The label as shown in a language whose words are `words`: the keyed one when the
    /// language has it, else the label.
    pub fn label_in(&self, words: &BTreeMap<String, String>) -> String {
        self.label_key
            .as_ref()
            .and_then(|key| words.get(key))
            .cloned()
            .unwrap_or_else(|| self.label.clone())
    }
}

/// The player's settings as a menu shows them (`docs/design/locale.md`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    /// Each language's own name for itself, by tag (`nl-BE`: Nederlands (België)); a language
    /// whose file gives none is not there.
    #[serde(default)]
    pub language_names: BTreeMap<String, String>,
    /// The settings of the view, the mouse and the picture, by name: the value in force, what
    /// a choice steps through, and why one cannot be changed here.
    #[serde(default)]
    pub player: BTreeMap<String, PlayerRow>,
}

/// A slider of a menu: the player's own volume of a bus, 0 to 1 (1: as the world mixes it).
/// The player's settings keep it, never the world (`design/sound.md`, *The player's volumes*).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixRow {
    /// The bus (`master`, `music`, `effects`, `ui`).
    pub bus: String,
    /// Its name as the menu shows it (`Music`).
    pub label: String,
    /// The player's volume, 0 to 1.
    pub volume: f64,
}

/// The buses the engine's menus have a slider for, and the key of each one's name in the
/// language files (`menu.volume.master`: Master, Hoofdvolume, ...), so a menu names them in
/// the language in use (`design/locale.md`).
pub const MIXER: [(&str, &str); 4] = [
    ("master", "menu.volume.master"),
    ("music", "menu.volume.music"),
    ("effects", "menu.volume.effects"),
    ("ui", "menu.volume.ui"),
];

/// The kind of an element of a menu, as `ui.state` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    /// A button.
    Button,
    /// A setting: a row per choice, or one row a click steps.
    Choice,
    /// A slider of the player's own volume of a bus.
    Slider,
    /// The key bindings.
    Bindings,
    /// A line of words.
    Text,
    /// The saved games, a row each that loads it.
    Saves,
    /// The score of a game's sides: a row a side, its points as marks.
    Score,
    /// A text field: its value in one row, a click focuses it.
    Field,
    /// A picture of the pack, fitted into its column.
    Image,
}

/// One row of an element as a menu shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ElementRow {
    /// What the row names: a profile's id, a language's tag (`system` for the system's), an
    /// action's id, a bus, or the element's id.
    pub id: String,
    /// Its words.
    pub text: String,
    /// What is bound to an action, as a person reads it (`W / S`).
    pub keys: Vec<String>,
    /// The choice in use.
    pub chosen: bool,
    /// The parameters of `ui.act` a click on the row sends; `None` for a line.
    pub act: Option<Value>,
    /// The colour of the row's words (a side of a score, in its own colour).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The points the row's side has (a score).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    /// How many of the element's marks the row lights (a score).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lit: Option<u32>,
    /// A key of the row is another action's too, and one press acts on both: its `keys` say
    /// which.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clash: bool,
}

/// What the slider of a setting moves between.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SliderRange {
    /// The least.
    pub least: f64,
    /// The most.
    pub most: f64,
    /// What the keys move it by, and what the pointer keeps to.
    pub step: f64,
    /// The value in force.
    pub now: f64,
}

impl SliderRange {
    fn on_step(&self, to: f64) -> f64 {
        crate::player::on_step(to, self.least, self.most, self.step)
    }
}

/// What one item of a menu shows and does.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Element {
    /// The item's id in the screen.
    pub id: String,
    /// What it is.
    pub kind: ElementKind,
    /// The setting a choice changes.
    pub setting: Option<Setting>,
    /// The bus a slider sets.
    pub bus: Option<String>,
    /// The heading over it, in the language in use; `None` when it has none.
    pub heading: Option<String>,
    /// Its words: a button's, a slider's label, a line's, or the value a one-row choice shows.
    pub text: String,
    /// The name at the left of its row, its value at the right: a slider and a one-row choice
    /// in a style with `value_rows` (2026-12-23); `None`: drawn without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What it means, in the language in use ([`MenuView::help`] shows it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// Where a slider's knob is, 0 to 1: a volume, or the share of a setting's way.
    pub value: Option<f64>,
    /// The gap before it, in capitals, instead of the layout's own.
    pub space: Option<f64>,
    /// Its rows: one per choice, per action of the controls, or the one row of the rest.
    pub rows: Vec<ElementRow>,
    /// The rows a list has at most, however much room there is.
    pub max_rows: usize,
    /// The fewest rows a list shows with (with fewer it is not drawn, nor its heading).
    pub min_rows: usize,
    /// The parameters of `ui.act` a click sends when it has no rows to click in; a slider's
    /// names its bus with its volume as it is.
    pub act: Option<Value>,
    /// How many marks a row of a score has (`of`); `None` for every other kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<u32>,
    /// The pack's images of a score's mark, the lit one and the dark one; `None` elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<String>>,
    /// How tall an image's place is, in capitals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// The most characters a text field takes (`max_chars`); `None` for every other kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_chars: Option<usize>,
    /// A text field's words, in the language in use, while its value is empty; `None` for every
    /// other kind and for a field with none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// It cannot be pressed now: its `enabled` does not hold (2026-12-22). Drawn disabled; a
    /// press is refused with a sentence.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// The named look of a button in the menu's style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// The colour of a line's words beyond the plain: the line under an item that says what
    /// came of its press (its id is the item's with `.result`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// What the slider of a setting moves between, and where it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<SliderRange>,
    /// The value beside the slider of a setting, as a person reads it (`90°`, `150 %`);
    /// `None`: its share of the way, in percent (a volume).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// Why its setting cannot be changed here, in the language in use: it is `disabled`, and
    /// the line under it (`<id>.fixed`) says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed: Option<String>,
    /// Whose the value of its setting is; when the open game gives the setting a default, the
    /// line under it (`<id>.from`) says it in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<ValueFrom>,
    /// It asks before it acts (a confirm of its file).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub confirms: bool,
    /// The notice its press gives when it went through, in the language in use (`done`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
}

/// What a menu's screen shows, worked out without pixels: the oracle of the renderer and of
/// `ui.state`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuView {
    /// The menu's id.
    pub menu: String,
    /// The screen's id within it.
    pub screen: String,
    /// The ids of the menu's screens, in order: what `ui.open`'s `screen` may be.
    pub screens: Vec<String>,
    /// The row of tabs under the title, the open one marked; empty: the screen is no tab.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<TabView>,
    /// What is wrong with a menu file read again while the game runs (2026-12-23), drawn over
    /// the picture until the file can be read; the last one that could be is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_problem: Option<String>,
    /// Where the screen shows what the row a person is on means, and what it says now; `None`:
    /// the screen shows no help.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<HelpView>,
    /// Each column's share of the panel's width, adding up to 1: the widths the screen
    /// gives, a column without one taking the average of the others' (an equal share when
    /// none does).
    pub widths: Vec<f64>,
    /// The screen is drawn as a card: a panel as tall as what it shows, centred.
    pub card: bool,
    /// The colour of the title band, by a world variable (the winner's colour); `None`: the
    /// band is the panel's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<Color>,
    /// The title, in the language in use.
    pub title: String,
    /// The columns' elements, left to right, from the top.
    pub columns: Vec<Vec<Element>>,
    /// The foot's buttons, the last at the bottom.
    pub foot: Vec<Element>,
    /// Whether the foot shows the last refusal across the panel.
    pub foot_refusal: bool,
    /// The HUD profiles the world allows, with the one in use among them.
    pub profiles: Vec<ProfileRow>,
    /// The profile in use.
    pub current: String,
    /// The profile a pack makes the default.
    pub default: Option<String>,
    /// Every action of the controls, by group and name; `None` from the engine alone.
    pub actions: Option<Vec<ActionRow>>,
    /// The player's settings, as the menu lists them.
    pub settings: SettingsView,
    /// The action whose key is being pressed, while a rebind is under way.
    pub rebinding: Option<String>,
    /// Why the last change was refused, until one goes through.
    pub refusal: Option<String>,
    /// How far the menu is scrolled down, in rows: the bindings list's first row, and the
    /// blocks of a column that does not fit whole (`docs/design/ui.md`, *One layout*).
    pub scroll: u32,
    /// Quit was asked and not yet taken.
    pub quit: bool,
    /// Restart was asked (`ui.act` with `restart`) and not yet taken.
    pub restart: bool,
    /// While this menu is open the game waits: a window holds its ticks (`pause` of its file).
    pub pause: bool,
    /// The engine's own words for the menus, by key of the language files, in the language in
    /// use (`menu.paused`, `palette.deuteranopia`, ...): the renderer's for what depends on
    /// the layout (the rows shown).
    pub texts: BTreeMap<String, String>,
    /// The sliders: the player's own volume of `master`, `music`, `effects` and `ui`, their
    /// names in the language in use.
    pub mixer: Vec<MixRow>,
    /// The text field the window's keys go to, while one is focused: its item id in this
    /// screen, drawn with a caret; `None` when none is (2026-12-20).
    pub focus: Option<String>,
    /// The row the keys or the pad have selected, drawn with a ring (2026-12-22).
    pub selected: Option<Target>,
    /// Whether the layout scrolls to the selected row ([`Values::follow`]): from `scroll`, as
    /// far as shows it.
    #[serde(skip)]
    pub follow: bool,
    /// The row under the pointer, as the window last said.
    pub hover: Option<Target>,
    /// The row whose operation waits to run, drawn busy; every press waits meanwhile.
    pub busy: Option<Target>,
    /// The confirm dialog that is open: the row that asked, the question, yes and no.
    pub confirm: Option<ConfirmView>,
    /// What came of the last press of a row: also a line under its item in a column.
    pub result: Option<Outcome>,
    /// The last notice (a toast).
    pub notice: Option<Notice>,
    /// The screen's style, resolved: the colours, the panel, the looks, the sounds and the
    /// fade (`docs/design/ui.md`, *A menu's style*).
    pub style: Style,
}

impl Element {
    /// An element with nothing in it, of the kind `text`: what a test or a built screen
    /// fills in.
    pub fn blank() -> Element {
        Element {
            id: String::new(),
            kind: ElementKind::Text,
            setting: None,
            bus: None,
            heading: None,
            text: String::new(),
            name: None,
            help: None,
            value: None,
            space: None,
            rows: Vec::new(),
            max_rows: MAX_LIST_ROWS,
            min_rows: 1,
            act: None,
            of: None,
            images: None,
            height: None,
            max_chars: None,
            placeholder: None,
            disabled: false,
            look: None,
            tone: None,
            range: None,
            shown: None,
            fixed: None,
            from: None,
            confirms: false,
            done: None,
        }
    }

    /// The operation that puts a slider at `share` of its way, 0 to 1: the volume of its bus,
    /// or its setting's value on the nearest step. `None` when it is no slider.
    pub fn slide_to(&self, share: f64) -> Option<MenuOp> {
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let (Some(bus), ElementKind::Slider) = (&self.bus, self.kind) {
            return Some(MenuOp::Volume {
                bus: bus.clone(),
                volume: (share * 100.0).round() / 100.0,
            });
        }
        let (Some(Setting::Player(setting)), Some(range)) = (self.setting, self.range) else {
            return None;
        };
        let to = range.least + share * (range.most - range.least);
        Some(MenuOp::Setting {
            setting,
            value: json_number(range.on_step(to)),
        })
    }

    /// The operation of one step of a slider up or down (the keys, the pad): a tenth of a
    /// volume, a step of a setting. `None` when it is no slider.
    pub fn slide_by(&self, up: bool) -> Option<MenuOp> {
        let sign = if up { 1.0 } else { -1.0 };
        match (self.setting, self.range) {
            (Some(Setting::Player(setting)), Some(range)) => Some(MenuOp::Setting {
                setting,
                value: json_number(range.on_step(range.now + sign * range.step)),
            }),
            _ => self.slide_to(self.value.unwrap_or(1.0) + sign * 0.1),
        }
    }

    /// What a person calls it: its name, else its heading over a value or a list, else its
    /// words.
    pub fn title(&self) -> &str {
        let heading = self.heading.as_deref();
        match self.kind {
            ElementKind::Choice | ElementKind::Bindings | ElementKind::Saves => {
                self.name.as_deref().or(heading)
            }
            _ => self.name.as_deref().or(Some(self.text.as_str())),
        }
        .unwrap_or_default()
    }

    /// Whether the element is a list the layout divides the rows of its column between: the
    /// bindings, or a choice with a row per profile or language.
    pub fn is_list(&self) -> bool {
        match self.kind {
            ElementKind::Bindings | ElementKind::Saves => true,
            ElementKind::Choice => self.setting.is_some_and(Setting::is_list),
            ElementKind::Button
            | ElementKind::Slider
            | ElementKind::Text
            | ElementKind::Score
            | ElementKind::Image
            | ElementKind::Field => false,
        }
    }
}

impl MenuView {
    /// The pack's images the screen draws, each once: its style's backdrop and panel, its
    /// `image` items and the marks of its scores.
    pub fn images(&self) -> Vec<String> {
        let mut out = self.style.images();
        for path in self
            .columns
            .iter()
            .flatten()
            .chain(&self.foot)
            .filter_map(|e| e.images.as_ref())
            .flatten()
        {
            if !out.contains(path) {
                out.push(path.clone());
            }
        }
        out
    }

    /// The refusal the foot draws across the panel: the last refusal when the screen shows
    /// it there, unless it is already the line under the item in a column that was pressed.
    pub fn foot_refusal_line(&self) -> Option<&str> {
        if !self.foot_refusal {
            return None;
        }
        let inline = self.result.as_ref().is_some_and(|r| {
            !r.ok
                && self
                    .columns
                    .iter()
                    .flatten()
                    .any(|e| e.id == format!("{}.result", r.element))
        });
        if inline {
            None
        } else {
            self.refusal.as_deref()
        }
    }

    /// The rows a person can move to with the keys or the pad, column by column, each from
    /// the top (the foot's buttons after the last column's rows, where they are drawn): every
    /// row that has an operation, of an element that is not disabled.
    pub fn targets(&self) -> Vec<Vec<Target>> {
        let mut out: Vec<Vec<Target>> = Vec::new();
        let of = |e: &Element| -> Vec<Target> {
            if e.disabled {
                return Vec::new();
            }
            match e.kind {
                ElementKind::Slider | ElementKind::Field => vec![Target {
                    element: e.id.clone(),
                    row: 0,
                }],
                _ => e
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.act.is_some())
                    .map(|(i, _)| Target {
                        element: e.id.clone(),
                        row: i,
                    })
                    .collect(),
            }
        };
        for column in &self.columns {
            out.push(column.iter().flat_map(of).collect());
        }
        let foot: Vec<Target> = self.foot.iter().flat_map(of).collect();
        match out.last_mut() {
            Some(last) => last.extend(foot),
            None => out.push(foot),
        }
        out.retain(|c| !c.is_empty());
        out
    }

    /// Whether this is a confirm dialog ([`MenuView::confirm_card`]).
    pub fn is_question(&self) -> bool {
        self.card && self.screen.ends_with(QUESTION)
    }

    /// The confirm dialog as a screen of its own: a card titled by what it asks about, else by
    /// the menu's title, the
    /// question as its line and yes and no as its buttons (`ui.act` with `confirm` and
    /// `yes`), drawn over the menu and hit-tested in its place while it is open.
    pub fn confirm_card(&self) -> Option<MenuView> {
        let confirm = self.confirm.as_ref()?;
        let line = Element {
            id: "confirm_text".into(),
            kind: ElementKind::Text,
            text: confirm.text.clone(),
            rows: vec![ElementRow {
                id: "confirm_text".into(),
                text: confirm.text.clone(),
                ..ElementRow::default()
            }],
            ..Element::blank()
        };
        let button = |id: &str, words: &str, act: MenuOp, look: Option<&str>| {
            let act = act.to_value();
            Element {
                id: id.into(),
                kind: ElementKind::Button,
                text: words.to_string(),
                act: Some(act.clone()),
                rows: vec![ElementRow {
                    id: id.into(),
                    text: words.to_string(),
                    act: Some(act),
                    ..ElementRow::default()
                }],
                look: look.map(str::to_string),
                ..Element::blank()
            }
        };
        let yes_look = confirm.look.as_deref().or(Some("primary"));
        let selected = self
            .selected
            .clone()
            .filter(|t| t.element.starts_with("confirm_"));
        let answer = |yes: bool, take: bool| MenuOp::Confirm {
            yes,
            defer: false,
            take,
        };
        let mut foot = vec![button(
            "confirm_yes",
            &confirm.yes,
            answer(true, false),
            yes_look,
        )];
        if let Some(only) = &confirm.only {
            foot.push(button("confirm_only", only, answer(true, true), None));
        }
        foot.push(button(
            "confirm_no",
            &confirm.no,
            answer(false, false),
            None,
        ));
        Some(MenuView {
            screen: format!("{}{QUESTION}", self.screen),
            title: confirm.title.as_ref().unwrap_or(&self.title).clone(),
            card: true,
            tint: None,
            tabs: Vec::new(),
            help: None,
            file_problem: None,
            widths: vec![1.0],
            columns: vec![vec![line]],
            foot,
            foot_refusal: false,
            refusal: None,
            rebinding: None,
            scroll: 0,
            focus: None,
            selected,
            follow: false,
            busy: None,
            confirm: None,
            result: None,
            notice: None,
            // A fill of its own, opaque: the question is read over the rows. The menu's
            // pictures are the menu's: the card draws neither again over them.
            style: Style {
                panel: self.style.opaque_panel(self.style.confirm_panel),
                backdrop_image: None,
                panel_image: None,
                ..self.style.clone()
            },
            ..self.clone()
        })
    }

    /// The rows the menu has: every element's rows (a choice list's at most its `max_rows`;
    /// every binding, the list scrolls), the refusal when there is one, and the foot's
    /// buttons. What fits the picture is the renderer's (`docs/design/ui.md`): a bigger text
    /// size leaves room for fewer rows.
    pub fn rows(&self) -> usize {
        let mut n = 0;
        for element in self.columns.iter().flatten().chain(&self.foot) {
            n += if element.kind == ElementKind::Bindings {
                element.rows.len()
            } else {
                element.rows.len().min(element.max_rows)
            };
        }
        if self.refusal.is_some() && self.foot_refusal {
            n += 1;
        }
        n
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

    /// The element with the id `id`, in a column or the foot.
    pub fn element(&self, id: &str) -> Option<&Element> {
        self.columns
            .iter()
            .flatten()
            .chain(&self.foot)
            .find(|e| e.id == id)
    }
}

/// The choice after `current` in `choices`, round to the first: what a click on a row of one
/// setting steps to. A current that is not among them goes to the first.
pub fn next_choice(choices: &[f64], current: f64) -> f64 {
    choices
        .iter()
        .position(|c| (c - current).abs() < 1e-9)
        .and_then(|i| choices.get(i + 1))
        .or_else(|| choices.first())
        .copied()
        .unwrap_or(1.0)
}

/// The name after `current` in `names`, round to the first.
pub fn next_name(names: &[String], current: &str) -> String {
    names
        .iter()
        .position(|n| n == current)
        .and_then(|i| names.get(i + 1))
        .or_else(|| names.first())
        .cloned()
        .unwrap_or_else(|| current.to_string())
}

/// The columns' shares of the panel's width from the widths a screen gives: the given ones
/// as they are, and what they leave split equally between the columns without one. Columns
/// that all have one are scaled to fill the panel; when the given ones leave nothing, or
/// none is given, every column has the same share. The shares add up to 1.
pub fn column_widths(given: &[Option<f64>]) -> Vec<f64> {
    let n = given.len();
    if n == 0 {
        return Vec::new();
    }
    let width = |w: &Option<f64>| w.filter(|x| x.is_finite() && *x > 0.0);
    let fixed: f64 = given.iter().filter_map(width).sum();
    let free = given.iter().filter(|w| width(w).is_none()).count();
    if fixed.is_finite() && fixed > 0.0 && (free == 0 || fixed < 1.0) {
        let share = (1.0 - fixed) / free.max(1) as f64;
        return given
            .iter()
            .map(|w| width(w).map_or(share, |x| x / fixed.max(1.0)))
            .collect();
    }
    vec![1.0 / n as f64; n]
}

/// The rows of a list a picture draws when it has room for `n` of the `rows` there are: the
/// first `n`; the one in use, when it would fall off, takes the place of the last of them.
/// What a window and a headless picture draw of a `choice` list.
pub fn rows_shown(rows: &[ElementRow], n: usize) -> Vec<usize> {
    let n = n.min(rows.len());
    let mut out: Vec<usize> = (0..n).collect();
    // The first row always stays: with one row of room the chosen one waits.
    if let Some(chosen) = rows.iter().position(|r| r.chosen)
        && chosen >= n
        && n >= 2
        && let Some(last) = out.last_mut()
    {
        *last = chosen;
    }
    out
}

// ------------------------------------------------------------------------- operations

/// The highest row a `ui.act` may name: more than any list of a menu holds.
const MAX_SCROLL_ROWS_OF_A_VIEW: u64 = 4096;

/// A flag of `ui.act`: `true`, `false`, or left out (false).
fn flag(map: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(other) => Err(format!("`{key}` is {other}; it is true or false")),
    }
}

/// Most commands the `then` of a menu's `restart` holds.
pub const MAX_RESTART_COMMANDS: usize = 8;

/// A command a menu's `restart` runs on the new world (one of its `then`).
#[derive(Clone, Debug, PartialEq)]
pub struct MenuCommand {
    /// The command's id (`var.set`).
    pub command: String,
    /// Its parameters.
    pub params: Value,
}

impl MenuCommand {
    /// Reads `{"command": id, "params": {...}}`; `path` stands before a field's name in an
    /// error (`then[0].`, or nothing for the `act` of a `command` button).
    fn read(map: &Map<String, Value>, path: &str) -> Result<Self, String> {
        let command = match map.get("command") {
            Some(Value::String(id)) if MenuOp::is_command_id(id) => id.clone(),
            Some(other) => {
                return Err(format!(
                    "`{path}command` is {other}; it is a command's id, like \"view.set\""
                ));
            }
            None => {
                return Err(format!(
                    "`{path}command` (a command's id, like \"view.set\") is needed"
                ));
            }
        };
        let params = match map.get("params") {
            None | Some(Value::Null) => json!({}),
            Some(params @ Value::Object(_)) => params.clone(),
            Some(other) => {
                return Err(format!(
                    "`{path}params` is {other}; it is an object from a parameter's name to its \
                     value, like {{\"hud\": \"builtin\"}}"
                ));
            }
        };
        Ok(MenuCommand { command, params })
    }

    /// Reads the `then` of a `restart`.
    fn read_then(value: Option<&Value>) -> Result<Vec<Self>, String> {
        let list = match value {
            None | Some(Value::Null) => return Ok(Vec::new()),
            Some(Value::Array(list)) if list.len() <= MAX_RESTART_COMMANDS => list,
            Some(Value::Array(list)) => {
                return Err(format!(
                    "`then` has {} commands; a restart runs at most {MAX_RESTART_COMMANDS}",
                    list.len()
                ));
            }
            Some(other) => {
                return Err(format!(
                    "`then` is {other}; it is the list of commands to run on the new world, like \
                     [{{\"command\": \"var.set\", \"params\": {{\"name\": \"phase\", \"value\": 1}}}}]"
                ));
            }
        };
        list.iter()
            .enumerate()
            .map(|(i, entry)| {
                let Value::Object(map) = entry else {
                    return Err(format!(
                        "`then[{i}]` is {entry}; it is a command with its parameters, like \
                         {{\"command\": \"var.set\", \"params\": {{\"name\": \"phase\", \"value\": 1}}}}"
                    ));
                };
                if let Some(unknown) = map.keys().find(|k| *k != "command" && *k != "params") {
                    return Err(format!(
                        "`then[{i}].{unknown}` is no field of a command after a restart; the \
                         fields are command and params"
                    ));
                }
                Self::read(map, &format!("then[{i}]."))
            })
            .collect()
    }
}

/// What a person asks of an open menu: `ui.act`'s `op` on a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuOp {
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
        /// What to do with a key other actions have too, a press of which would act on both:
        /// `true` takes it off them, `false` keeps it with both, `None` asks
        /// ([`ConfirmView::clash`]).
        take: Option<bool>,
    },
    /// Call the rebind off.
    CancelRebind,
    /// Move the bindings list `by` rows down (negative: up); nothing is sent.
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
    /// Play again from the document: the simulation stops and starts again, as the window's
    /// own restart does. The commands of `then` follow on the new world, before anything of it
    /// is shown: a "Play again" that skips the start menu sets the variable that menu opens on.
    Restart {
        /// The commands, in their order; none for a plain restart.
        then: Vec<MenuCommand>,
    },
    /// Open another menu in place of this one (a button of a menu).
    Open {
        /// The menu's id.
        menu: String,
        /// One of its screens; `None`: the first.
        screen: Option<String>,
    },
    /// Send a command as an agent would (a button of a menu), answered under `sent`. With
    /// `makes_move` the host sends `sim.step {ticks: 1, move: true}` after it: the button's
    /// command is a move of a world played in turns (`design/turns.md`).
    Command {
        /// The command's id (`view.set`).
        command: String,
        /// Its parameters.
        params: Value,
        /// Whether the button's command is a move (`"move": true` in its `act`).
        makes_move: bool,
    },
    /// Back to the menu this one was opened from; closes it when there was none.
    Back,
    /// Press a declared action for the character the window plays (`for`: its id or name;
    /// left out, the host chooses: the character a session of peers plays, else the first
    /// character of the world). In the record as a tap of the action's key is (`sim.input`,
    /// `actions` on), which a session of peers carries as every record does; the window's
    /// next record turns it off, so a press is a tick.
    Press {
        /// The action's name, as a pack's controls file declares it.
        action: String,
        /// The character: an id or a name.
        who: Option<Value>,
    },
    /// Set the text of the text field `field` of the open screen (2026-12-20): the whole
    /// value, as the window sends it for each character typed and an agent sends it for a
    /// field. A control character is refused here; the field's own cap is the session's to
    /// check, for it knows the screen. Nothing is sent: the value is the session's.
    Type {
        /// The field's id in the screen (`field`, never `item`: `ui.act`'s `item` is an entity).
        field: String,
        /// Its whole text, in one line.
        value: String,
    },
    /// Type into the text field `field` of the open screen (a click on its row): the window's
    /// keys go to it until Enter or Escape leaves it (`field` left out) or another row is
    /// clicked. Nothing is sent.
    Focus {
        /// The field's id in the screen; `None`: leave the field.
        field: Option<String>,
    },
    /// Press a row as a click or Enter does (2026-12-22): its confirm opens when it has one,
    /// a disabled row or a press while another waits is refused, else its operation runs
    /// (with `defer`, it waits, drawn busy, until `settle`). The outcome is the line under
    /// its item and, for a button with `done`, a notice. `None`: the selected row.
    Activate {
        /// The element's id; `None`: the selected row's.
        element: Option<String>,
        /// The row of the element, from 0.
        row: usize,
        /// Wait for `settle` before running it: a window draws the row busy first.
        defer: bool,
    },
    /// Move the selection with the keys or the pad: `up`, `down`, `left`, `right`, `next` or
    /// `prev` (on a slider `left` and `right` move its volume).
    Nav {
        /// Where to.
        dir: Nav,
    },
    /// The row under the pointer (`None`: none): its hover sound plays once.
    Hover {
        /// The element's id.
        element: Option<String>,
        /// Its row.
        row: usize,
    },
    /// The answer to the open confirm dialog: yes runs what asked (with `defer`, as
    /// `activate` does), no closes it.
    Confirm {
        /// Go on.
        yes: bool,
        /// Wait for `settle` before running it.
        defer: bool,
        /// With `yes`, on the question of a key other actions have too: take it off them.
        take: bool,
    },
    /// Another tab of the menu (2026-12-23): the one of the screen named, or the next or the
    /// one before, round at the ends. No step of `back`.
    Tab {
        /// Which tab.
        to: TabTo,
    },
    /// A setting of the player's of the view, the mouse or the picture (`ui.setting`;
    /// 2026-12-23).
    Setting {
        /// The setting.
        setting: PlayerSetting,
        /// Its value, one the setting takes; null for the default.
        value: Value,
    },
    /// Run the operation that waits (`activate` with `defer`): what a window sends once it
    /// drew the row busy.
    Settle,
}

/// The tab `ui.act` with `tab` opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabTo {
    /// The tab of this screen.
    Screen(String),
    /// The next one, after the last the first.
    Next,
    /// The one before, before the first the last.
    Prev,
}

/// Where the selection of a menu moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    /// The row above, round to the column's last.
    Up,
    /// The row below, round to the column's first.
    Down,
    /// The column to the left, at the row nearest in height.
    Left,
    /// The column to the right.
    Right,
    /// The next row in reading order (Tab).
    Next,
    /// The row before in reading order (Shift+Tab).
    Prev,
}

impl Nav {
    /// The directions, as `ui.act`'s `dir` names them.
    pub const NAMES: [&'static str; 6] = ["up", "down", "left", "right", "next", "prev"];

    /// The direction `name` names.
    pub fn parse(name: &str) -> Option<Nav> {
        Some(match name {
            "up" => Nav::Up,
            "down" => Nav::Down,
            "left" => Nav::Left,
            "right" => Nav::Right,
            "next" => Nav::Next,
            "prev" => Nav::Prev,
            _ => return None,
        })
    }

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Nav::Up => "up",
            Nav::Down => "down",
            Nav::Left => "left",
            Nav::Right => "right",
            Nav::Next => "next",
            Nav::Prev => "prev",
        }
    }

    /// The row the selection moves to from `from` among `targets` (column by column, as
    /// [`MenuView::targets`] gives them); `None` when there is no row at all. With nothing
    /// selected (or a row no longer there) it lands on the first row.
    pub fn step(self, targets: &[Vec<Target>], from: Option<&Target>) -> Option<Target> {
        let at = from.and_then(|t| {
            targets
                .iter()
                .enumerate()
                .find_map(|(c, col)| col.iter().position(|x| x == t).map(|i| (c, i)))
        });
        let Some((c, i)) = at else {
            return targets.first().and_then(|col| col.first()).cloned();
        };
        let column = targets.get(c)?;
        let flat: Vec<&Target> = targets.iter().flatten().collect();
        let flat_at = flat.iter().position(|x| Some(*x) == from)?;
        let n = column.len().max(1);
        let pick = match self {
            Nav::Up => column.get((i + n - 1) % n),
            Nav::Down => column.get((i + 1) % n),
            Nav::Next => flat.get((flat_at + 1) % flat.len().max(1)).copied(),
            Nav::Prev => flat
                .get((flat_at + flat.len().max(1) - 1) % flat.len().max(1))
                .copied(),
            Nav::Left | Nav::Right => {
                let to = if self == Nav::Left {
                    c.checked_sub(1)
                } else {
                    Some(c + 1).filter(|to| *to < targets.len())
                };
                // The row at the same share of the other column's height.
                to.and_then(|to| targets.get(to))
                    .and_then(|other| {
                        let share = i as f64 / n as f64;
                        let j = ((share * other.len() as f64).floor() as usize)
                            .min(other.len().saturating_sub(1));
                        other.get(j)
                    })
                    .or(column.get(i))
            }
        };
        pick.cloned()
    }
}

impl MenuOp {
    /// The ops, as `ui.act` names them.
    pub const OPS: [&'static str; 25] = [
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
        "restart",
        "open",
        "command",
        "back",
        "press",
        "type",
        "focus",
        "activate",
        "nav",
        "hover",
        "confirm",
        "settle",
        "tab",
        "setting",
    ];

    /// Whether the operation is the window's on the menu itself (a press of a row, a move of
    /// the selection, the pointer, a confirm's answer, the run of what waits), which no button
    /// sends (2026-12-22).
    pub fn is_window_s(&self) -> bool {
        matches!(
            self,
            MenuOp::Activate { .. }
                | MenuOp::Nav { .. }
                | MenuOp::Hover { .. }
                | MenuOp::Confirm { .. }
                | MenuOp::Tab { .. }
                | MenuOp::Settle
        )
    }

    /// Whether `command` is a command's id as the registry names one: letters, digits, `.`
    /// and `_`, 1 to 64 characters.
    fn is_command_id(command: &str) -> bool {
        !command.is_empty()
            && command.len() <= 64
            && command
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
    }

    /// The operation as the parameters of `ui.act` (what [`MenuOp::from_params`] reads).
    pub fn to_value(&self) -> Value {
        match self {
            MenuOp::Resume => json!({"op": "resume"}),
            MenuOp::Hud { profile } => json!({"op": "hud", "profile": profile}),
            MenuOp::Language { lang } => json!({"op": "language", "lang": lang}),
            MenuOp::TextSize { ui_scale } => {
                json!({"op": "text_size", "ui_scale": ui_scale})
            }
            MenuOp::Palette { palette } => {
                json!({"op": "palette", "palette": palette})
            }
            MenuOp::ReduceMotion { on } => {
                json!({"op": "reduce_motion", "on": on})
            }
            MenuOp::Rebind { action, key, take } => {
                let mut act = json!({"op": "rebind", "action": action, "key": key});
                if let (Some(take), Value::Object(map)) = (take, &mut act) {
                    map.insert("take".into(), json!(take));
                }
                act
            }
            MenuOp::CancelRebind => json!({"op": "cancel_rebind"}),
            MenuOp::Scroll { by } => json!({"op": "scroll", "by": by}),
            MenuOp::Volume { bus, volume } => {
                json!({"op": "volume", "bus": bus, "volume": volume})
            }
            MenuOp::Quit => json!({"op": "quit"}),
            MenuOp::Restart { then } if then.is_empty() => json!({"op": "restart"}),
            MenuOp::Restart { then } => {
                let then: Vec<Value> = then
                    .iter()
                    .map(|c| json!({"command": c.command, "params": c.params}))
                    .collect();
                json!({"op": "restart", "then": then})
            }
            MenuOp::Open { menu, screen } => {
                json!({"op": "open", "menu": menu, "screen": screen})
            }
            MenuOp::Command {
                command,
                params,
                makes_move,
            } => {
                let mut act = json!({"op": "command", "command": command, "params": params});
                if *makes_move && let Value::Object(map) = &mut act {
                    map.insert("move".into(), json!(true));
                }
                act
            }
            MenuOp::Back => json!({"op": "back"}),
            MenuOp::Press { action, who } => {
                let mut act = json!({"op": "press", "action": action});
                if let Some(who) = who
                    && let Value::Object(map) = &mut act
                {
                    map.insert("for".into(), who.clone());
                }
                act
            }
            MenuOp::Type { field, value } => json!({"op": "type", "field": field, "value": value}),
            MenuOp::Focus { field } => {
                let mut act = json!({"op": "focus"});
                if let Some(field) = field
                    && let Value::Object(map) = &mut act
                {
                    map.insert("field".into(), json!(field));
                }
                act
            }
            MenuOp::Activate {
                element,
                row,
                defer,
            } => {
                let mut act = json!({"op": "activate", "row": row});
                if let Value::Object(map) = &mut act {
                    if let Some(element) = element {
                        map.insert("element".into(), json!(element));
                    }
                    if *defer {
                        map.insert("defer".into(), json!(true));
                    }
                }
                act
            }
            MenuOp::Nav { dir } => json!({"op": "nav", "dir": dir.name()}),
            MenuOp::Hover { element, row } => {
                json!({"op": "hover", "element": element, "row": row})
            }
            MenuOp::Confirm { yes, defer, take } => {
                let mut act = json!({"op": "confirm", "yes": yes});
                if let Value::Object(map) = &mut act {
                    for (name, on) in [("defer", defer), ("take", take)] {
                        if *on {
                            map.insert(name.into(), json!(true));
                        }
                    }
                }
                act
            }
            MenuOp::Settle => json!({"op": "settle"}),
            MenuOp::Setting { setting, value } => {
                json!({"op": "setting", "setting": setting.name(), "value": value})
            }
            MenuOp::Tab { to } => match to {
                TabTo::Screen(screen) => json!({"op": "tab", "screen": screen}),
                TabTo::Next => json!({"op": "tab", "dir": "next"}),
                TabTo::Prev => json!({"op": "tab", "dir": "prev"}),
            },
        }
    }

    /// Reads an operation of `ui.act` on a menu: `{op, ...}`; errors name the field.
    pub fn from_params(map: &Map<String, Value>) -> Result<MenuOp, String> {
        let op = map.get("op").and_then(Value::as_str).ok_or(format!(
            "`op` is missing; on a menu it is {}",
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
            "resume" => Ok(MenuOp::Resume),
            "hud" => Ok(MenuOp::Hud {
                profile: text("profile")?,
            }),
            "language" => {
                let lang = match map.get("lang") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(tag)) if locale::is_language_tag(tag) => {
                        Some(locale::canonical_tag(tag))
                    }
                    Some(other) => {
                        return Err(format!(
                            "`lang` is {other}; it is a language tag, like \"nl-BE\", or null for \
                             the system's"
                        ));
                    }
                };
                Ok(MenuOp::Language { lang })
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
                Ok(MenuOp::TextSize { ui_scale })
            }
            "palette" => {
                let palette = text("palette")?;
                if Palette::parse(&palette).is_none() {
                    return Err(format!(
                        "`palette` is {palette:?}; the palettes are {}",
                        crate::PALETTE_NAMES.join(", ")
                    ));
                }
                Ok(MenuOp::Palette { palette })
            }
            "reduce_motion" => {
                let on = map
                    .get("on")
                    .and_then(Value::as_bool)
                    .ok_or("`on` (true or false) is needed for the op \"reduce_motion\"")?;
                Ok(MenuOp::ReduceMotion { on })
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
                Ok(MenuOp::Rebind {
                    action: text("action")?,
                    key,
                    take: match map.get("take") {
                        None | Some(Value::Null) => None,
                        Some(_) => Some(flag(map, "take")?),
                    },
                })
            }
            "cancel_rebind" => Ok(MenuOp::CancelRebind),
            "setting" => {
                let name = text("setting")?;
                let setting = PlayerSetting::parse(&name).ok_or_else(|| {
                    let names = PlayerSetting::ALL.map(PlayerSetting::name);
                    format!(
                        "`setting` is {name:?}; the settings are {}{}",
                        names.join(", "),
                        closest(&name, names)
                    )
                })?;
                let given = map.get("value").cloned().unwrap_or(Value::Null);
                // On the steps of its slider, as the pointer gives it.
                let value = match (setting.takes(), given.as_f64()) {
                    _ if given.is_null() => Value::Null,
                    (
                        Takes::Number {
                            least, most, step, ..
                        },
                        Some(n),
                    ) if (least..=most).contains(&n) => {
                        json_number(crate::player::on_step(n, least, most, step))
                    }
                    _ => setting
                        .read(&given)
                        .map_err(|e| format!("`value`: {e}"))?
                        .to_json(),
                };
                Ok(MenuOp::Setting { setting, value })
            }
            "scroll" => {
                let by = map
                    .get("by")
                    .and_then(Value::as_i64)
                    .ok_or("`by` (the rows to scroll down by, a whole number; negative to scroll up) is needed for scroll")?;
                Ok(MenuOp::Scroll { by })
            }
            "volume" => {
                let bus = text("bus")?;
                let volume = map
                    .get("volume")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    .ok_or("`volume` (0 to 1) is needed for the op volume")?;
                Ok(MenuOp::Volume { bus, volume })
            }
            "quit" => Ok(MenuOp::Quit),
            "restart" => Ok(MenuOp::Restart {
                then: MenuCommand::read_then(map.get("then"))?,
            }),
            "open" => {
                let menu = text("menu")?;
                if !is_plain_name(&menu) {
                    return Err(format!(
                        "`menu` is {menu:?}; it is a menu's id, like \"pause\""
                    ));
                }
                let screen = match map.get("screen") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(id)) if is_plain_name(id) => Some(id.clone()),
                    Some(other) => {
                        return Err(format!(
                            "`screen` is {other}; it is a screen's id, or null for the menu's first"
                        ));
                    }
                };
                Ok(MenuOp::Open { menu, screen })
            }
            "command" => {
                let MenuCommand { command, params } = MenuCommand::read(map, "")?;
                // `move`: the button's command is a move of a world played in turns, and the
                // host sends the step after it (`design/turns.md`).
                let makes_move = match map.get("move") {
                    None | Some(Value::Null) => false,
                    Some(Value::Bool(on)) => *on,
                    Some(other) => {
                        return Err(format!(
                            "`move` is {other}; it is true or false: whether the button's command is \
                             a move of a world played in turns"
                        ));
                    }
                };
                Ok(MenuOp::Command {
                    command,
                    params,
                    makes_move,
                })
            }
            "back" => Ok(MenuOp::Back),
            "press" => {
                let action = text("action")?;
                if !gamecraft_world::is_action_name(&action) {
                    return Err(format!(
                        "`action` is {action:?}; it is a declared action's name: 1 to {} \
                         characters, a lowercase letter, then lowercase letters, digits and `_`",
                        gamecraft_world::limits::MAX_ACTION_NAME_CHARS
                    ));
                }
                let who = match map.get("for") {
                    None | Some(Value::Null) => None,
                    Some(value @ (Value::Number(_) | Value::String(_))) => Some(value.clone()),
                    Some(other) => {
                        return Err(format!(
                            "`for` is {other}; it is the character's id or name, or null for \
                             the one the window plays"
                        ));
                    }
                };
                Ok(MenuOp::Press { action, who })
            }
            "type" => {
                let field = text("field")?;
                if !is_plain_name(&field) {
                    return Err(format!(
                        "`field` is {field:?}; it is the id of a text field of the screen, as \
                         ui.state lists it"
                    ));
                }
                let value = match map.get("value") {
                    Some(Value::String(value)) => value,
                    Some(other) => {
                        return Err(format!(
                            "`value` is {other}; it is the field's whole text, in one line"
                        ));
                    }
                    None => {
                        return Err(
                            "`value` (the field's whole text) is needed for the op \"type\""
                                .to_string(),
                        );
                    }
                };
                if let Some(c) = value.chars().find(|c| c.is_control()) {
                    return Err(format!(
                        "`value` has a control character (U+{:04X}); a text field takes text in one \
                         line",
                        c as u32
                    ));
                }
                Ok(MenuOp::Type {
                    field,
                    value: value.clone(),
                })
            }
            "focus" => {
                let field = match map.get("field") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(id)) if is_plain_name(id) => Some(id.clone()),
                    Some(other) => {
                        return Err(format!(
                            "`field` is {other}; it is the id of a text field of the screen, as \
                             ui.state lists it, or null to leave the field"
                        ));
                    }
                };
                Ok(MenuOp::Focus { field })
            }
            "activate" | "hover" => {
                let element = match map.get("element") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(id)) if !id.is_empty() && id.len() <= 80 => Some(id.clone()),
                    Some(other) => {
                        return Err(format!(
                            "`element` is {}; it is the id of an element of the screen, as \
                             ui.state lists it{}",
                            other.to_string().chars().take(40).collect::<String>(),
                            if op == "activate" {
                                ", or null for the selected row"
                            } else {
                                ", or null for none"
                            }
                        ));
                    }
                };
                let row = match map.get("row") {
                    None | Some(Value::Null) => 0,
                    Some(v) => v
                        .as_u64()
                        .filter(|n| *n < MAX_SCROLL_ROWS_OF_A_VIEW)
                        .map(|n| n as usize)
                        .ok_or_else(|| {
                            format!(
                                "`row` is {v}; it is the row of the element, a whole number \
                                 from 0"
                            )
                        })?,
                };
                if op == "hover" {
                    return Ok(MenuOp::Hover { element, row });
                }
                Ok(MenuOp::Activate {
                    element,
                    row,
                    defer: flag(map, "defer")?,
                })
            }
            "nav" => {
                let dir = map
                    .get("dir")
                    .and_then(Value::as_str)
                    .and_then(Nav::parse)
                    .ok_or_else(|| {
                        format!(
                            "`dir` is needed for the op \"nav\": {}",
                            Nav::NAMES.join(", ")
                        )
                    })?;
                Ok(MenuOp::Nav { dir })
            }
            "confirm" => {
                let yes = map.get("yes").and_then(Value::as_bool).ok_or_else(|| {
                    "`yes` is needed for the op \"confirm\": true goes on, false calls it off"
                        .to_string()
                })?;
                Ok(MenuOp::Confirm {
                    yes,
                    defer: flag(map, "defer")?,
                    take: flag(map, "take")?,
                })
            }
            "settle" => Ok(MenuOp::Settle),
            "tab" => {
                let given = |key: &str| map.get(key).filter(|v| !v.is_null());
                let to = match (given("screen"), given("dir")) {
                    (Some(Value::String(screen)), None) => TabTo::Screen(screen.clone()),
                    (None, Some(Value::String(dir))) if dir == "next" => TabTo::Next,
                    (None, Some(Value::String(dir))) if dir == "prev" => TabTo::Prev,
                    (None, Some(other)) => {
                        return Err(format!(
                            "`dir` is {}; for the op \"tab\" it is next or prev",
                            other.to_string().chars().take(40).collect::<String>()
                        ));
                    }
                    _ => {
                        return Err(
                            "`screen` (the tab's screen, as ui.state lists them under `tabs`) or \
                             `dir` (next, prev) is needed for the op \"tab\", one of the two"
                                .to_string(),
                        );
                    }
                };
                Ok(MenuOp::Tab { to })
            }
            other => Err(format!(
                "`op` is {:?}; on a menu it is {}{}",
                other.chars().take(40).collect::<String>(),
                Self::OPS.join(", "),
                closest(other, Self::OPS)
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use crate::locale::Catalog as Locale;

    fn parse(v: Value) -> Result<Menu, String> {
        Menu::parse(&v.to_string(), "pack/menus/x.json").map_err(|e| e.to_string())
    }

    /// A translator over the engine's words.
    struct Words_;
    impl Translate for Words_ {
        fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
            Locale::engine()
                .text("en", key, &|name| {
                    args.iter()
                        .find(|(n, _)| *n == name)
                        .map(|(_, v)| v.clone())
                })
                .0
        }
    }

    fn values() -> Values {
        Values {
            profiles: vec![ProfileRow {
                id: "builtin".into(),
                name: "Built-in".into(),
                pack: None,
            }],
            current: "builtin".into(),
            default: None,
            settings: SettingsView {
                lang: None,
                lang_in_use: "en".into(),
                languages: vec!["en".into(), "nl-BE".into()],
                ui_scale: 1.0,
                ui_scale_choices: crate::UI_SCALE_CHOICES.to_vec(),
                palette: "default".into(),
                palettes: crate::PALETTE_NAMES.iter().map(|s| s.to_string()).collect(),
                reduce_motion: false,
                ..SettingsView::default()
            },
            mixer: MIXER
                .iter()
                .map(|(bus, _)| MixRow {
                    bus: (*bus).into(),
                    label: Words_.text(&format!("menu.volume.{bus}"), &[]),
                    volume: 1.0,
                })
                .collect(),
            volumes: BTreeMap::new(),
            records: BTreeMap::new(),
            words: BTreeMap::new(),
            rebinding: None,
            refusal: None,
            scroll: 0,
            quit: false,
            restart: false,
            vars: BTreeMap::new(),
            saves: Vec::new(),
            fields: BTreeMap::new(),
            focus: None,
            ..Values::default()
        }
    }

    /// A menu's text shows a record of the player's runs beside the world
    /// (`{"bind": "record.best_s"}`, since 2026-12-07) as it shows a variable; one that is
    /// not there reads null.
    #[test]
    fn a_long_name_is_cut_at_a_word_beside_a_key() {
        let short = |name: &str| short_name(name.to_string(), 12);
        assert_eq!(short("Crouch"), "Crouch");
        assert_eq!(short("Twelve chars"), "Twelve chars");
        assert_eq!(short("Lock the differentials"), "Lock the\u{2026}");
        assert_eq!(short("Differentiëlen"), "Differentiël\u{2026}");
    }

    #[test]
    fn a_menu_text_shows_a_record() {
        let item = |id: &str, bind: &str| {
            json!({"kind": "text", "id": id, "text": {
                "key": "notice.message", "args": {"text": {"bind": bind}}}})
        };
        let menu_of = |items: Value| {
            json!({"gamecraft_menu": 1, "id": "won", "screens": [
                {"id": "won", "title": "Won", "columns": [{"items": items}]}
            ]})
        };
        let menu = parse(menu_of(json!([
            item("best", "record.best_s"),
            item("runs", "record.runs")
        ])))
        .unwrap();
        let mut v = values();
        v.records.insert("best_s".into(), 85.5);
        let view = menu.view(menu.screen(None).unwrap(), &v, None, &Words_);
        // The engine's `notice.message` words are "Message: {text}"; a record that is not
        // there reads null, which shows as nothing.
        assert_eq!(view.element("best").unwrap().text, "Message: 85.5");
        assert_eq!(view.element("runs").unwrap().text, "Message: ");
        // The prefix alone is refused, naming the field.
        let error = parse(menu_of(json!([item("none", "record.")]))).unwrap_err();
        assert!(
            error.contains("binds \"record.\", which is not a binding"),
            "{error}"
        );
    }

    #[test]
    fn a_full_menu_reads_and_its_fields_are_named() {
        let menu = parse(json!({
            "gamecraft_menu": 1, "id": "x", "screens": [
                {"id": "main", "title": {"key": "menu.paused"}, "columns": [
                    {"width": 0.3, "items": [
                        {"kind": "button", "id": "resume", "text": {"key": "menu.resume"}, "act": {"op": "resume"}},
                        {"kind": "choice", "setting": "language", "heading": "Language", "max_rows": 4, "min_rows": 2, "space": 0.5}
                    ]},
                    {"items": [
                        {"kind": "slider", "bus": "music"},
                        {"kind": "text", "text": {"key": "notice.message", "args": {"text": "hi"}}},
                        {"kind": "bindings", "heading": {"key": "menu.controls"}}
                    ]}
                ], "foot": {"refusal": false, "items": [
                    {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}},
                    {"kind": "button", "id": "save", "text": "Save", "act": {"op": "command", "command": "project.save", "params": {}}}
                ]}}
            ]
        }))
        .unwrap();
        assert_eq!(menu.id, "x");
        let screen = menu.screen(None).unwrap();
        assert_eq!(screen.id, "main");
        assert_eq!(screen.columns.len(), 2);
        assert_eq!(screen.columns[0].width, Some(0.3));
        assert_eq!(screen.foot.items.len(), 2);
        assert!(!screen.foot.refusal);
        assert_eq!(
            screen.columns[1].items[1].id, "text3",
            "an id of its own when none is given"
        );
        let keys: BTreeSet<String> = [
            "menu.paused",
            "menu.resume",
            "menu.controls",
            "notice.message",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(menu.keys(), keys);
        let catalog = Catalog::engine();
        assert!(menu.link_problems(&catalog, "f").is_empty());
        // What `menu.get` answers reads back as the same menu.
        let again = Menu::parse(&menu.to_json().to_string(), "f").unwrap();
        assert_eq!(again, menu, "{}", menu.to_json());
        // A button's `command` is checked against the registry a host hands.
        let mut with = catalog.clone();
        with.add_pack("pack", &[Arc::new(menu.clone())]);
        assert!(
            with.command_problems(&BTreeSet::from(["project.save"]))
                .is_empty(),
            "a known command"
        );
        let e = with
            .command_problems(&BTreeSet::from(["view.set", "project.saves"]))
            .join("\n");
        assert!(
            e.contains("is no command")
                && e.contains("project.save")
                && e.ends_with("the closest is \"project.saves\""),
            "{e}"
        );
        // A button's `open` names a menu and a screen the catalog has.
        let bad = parse(json!({
            "id": "x", "screens": [{"title": "t", "columns": [{"items": [
                {"kind": "button", "text": "Go", "act": {"op": "open", "menu": "nope"}}
            ]}]}]
        }))
        .unwrap();
        let e = bad.link_problems(&catalog, "pack/menus/x.json").join("\n");
        assert!(
            e.contains("pack/menus/x.json")
                && e.contains("screens[0].columns[0].items[0].act.menu")
                && e.contains("\"nope\" is not a menu")
                && e.contains("pause"),
            "{e}"
        );
        let bad = parse(json!({
            "id": "x", "screens": [{"title": "t", "columns": [{"items": [
                {"kind": "button", "text": "Go", "act": {"op": "open", "menu": "settings", "screen": "nope"}}
            ]}]}]
        }))
        .unwrap();
        assert_eq!(bad.link_problems(&catalog, "f").len(), 1);
        let mut with = catalog.clone();
        with.add_pack("pack", &[Arc::new(bad.clone())]);
        let e = with.linked().problems.join("\n");
        assert!(e.contains("pack/menus/x.json"), "the menu's own file: {e}");
        assert!(
            e.contains(".act.screen") && e.contains("\"settings\""),
            "{e}"
        );
    }

    #[test]
    fn the_engine_s_own_menus_read_and_the_pause_one_is_three_columns() {
        let catalog = Catalog::engine();
        assert_eq!(catalog.ids(), ["pause", "start", "settings"]);
        let pause = catalog.get("pause").unwrap();
        assert_eq!(pause.pack, None);
        assert_eq!(pause.menu.screens.len(), 1);
        let screen = pause.menu.screen(None).unwrap();
        assert_eq!(screen.id, "pause");
        assert_eq!(screen.columns.len(), 3);
        assert_eq!(screen.columns[0].width, Some(0.3));
        assert_eq!(screen.columns[1].width, Some(0.4));
        assert!(screen.foot.refusal);
        assert_eq!(screen.foot.items.len(), 1);
        let kinds = |c: usize| -> Vec<ElementKind> {
            let view = pause.menu.view(screen, &values(), None, &Words_);
            view.columns[c].iter().map(|e| e.kind).collect()
        };
        assert_eq!(
            kinds(0),
            [
                ElementKind::Button,
                ElementKind::Choice,
                ElementKind::Choice
            ]
        );
        assert_eq!(
            kinds(1),
            [
                ElementKind::Choice,
                ElementKind::Choice,
                ElementKind::Choice,
                ElementKind::Slider,
                ElementKind::Slider,
                ElementKind::Slider,
                ElementKind::Slider
            ]
        );
        assert_eq!(kinds(2), [ElementKind::Bindings]);
        assert!(catalog.clone().linked().problems.is_empty());
        assert_eq!(
            catalog.get("pause").unwrap().file(),
            "the engine's pause menu"
        );
        let settings = catalog.get("settings").unwrap();
        assert_eq!(settings.menu.screen(None).unwrap().foot.items[0].id, "back");
        let start = catalog.get("start").unwrap();
        let screen = start.menu.screen(None).unwrap();
        assert_eq!(screen.columns[0].items[1].id, "settings");
        // The keys the engine's menus name are the engine's words, in every language.
        let words = Locale::engine();
        let en = words.table("en").unwrap();
        for key in catalog.keys() {
            assert!(en.contains_key(&key), "{key} is not a word of the engine");
        }
    }

    #[test]
    fn every_bad_field_is_named_with_its_path() {
        let item =
            |v: Value| json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": [v]}]}]});
        let cases = [
            (json!([]), "a menu is an object"),
            (json!({"id": "x"}), "screens: is missing"),
            (json!({"id": "x", "screens": []}), "at least one screen"),
            (
                json!({"id": "bad id", "screens": []}),
                "id: \"bad id\" is not a plain name",
            ),
            (json!({"screens": []}), "id: is missing"),
            (
                json!({"id": "x", "screens": [3]}),
                "screens[0]: must be an object",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{}]}]}),
                "screens[0].columns[0].items: is missing",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": [1]}]}]}),
                "screens[0].columns[0].items[0]: must be an object",
            ),
            (
                item(json!({"kind": "fly", "text": "x"})),
                "screens[0].columns[0].items[0].kind: \"fly\" is not a kind of item",
            ),
            (
                item(json!({"text": "x"})),
                "screens[0].columns[0].items[0].kind: is missing",
            ),
            (
                item(json!({"kind": "button", "text": "x"})),
                "screens[0].columns[0].items[0].act: is missing for a button",
            ),
            (
                item(json!({"kind": "button", "text": "x", "act": {"op": "sideways"}})),
                "screens[0].columns[0].items[0].act: `op` is \"sideways\"",
            ),
            (
                item(
                    json!({"kind": "button", "text": "x", "act": {"op": "open", "menu": "bad id"}}),
                ),
                "screens[0].columns[0].items[0].act: `menu` is \"bad id\"",
            ),
            (
                item(
                    json!({"kind": "button", "text": "x", "act": {"op": "command", "command": "a b"}}),
                ),
                "screens[0].columns[0].items[0].act: `command` is \"a b\"",
            ),
            (
                item(json!({"kind": "button", "text": "x", "act": "resume"})),
                "screens[0].columns[0].items[0].act: must be the parameters of ui.act",
            ),
            (
                item(
                    json!({"kind": "button", "text": "x", "act": {"op": "resume"}, "bus": "master"}),
                ),
                "screens[0].columns[0].items[0].bus: is not a field of a button",
            ),
            (
                item(
                    json!({"kind": "button", "id": "bad id", "text": "x", "act": {"op": "resume"}}),
                ),
                "screens[0].columns[0].items[0].id: \"bad id\" is not a plain name",
            ),
            (
                item(json!({"kind": "choice", "setting": "mood"})),
                "screens[0].columns[0].items[0].setting: is \"mood\"; the settings are hud_profile",
            ),
            (
                item(json!({"kind": "choice", "setting": "palette", "max_rows": 3})),
                "screens[0].columns[0].items[0].max_rows: goes with a list",
            ),
            (
                item(
                    json!({"kind": "choice", "setting": "language", "max_rows": 2, "min_rows": 3}),
                ),
                "screens[0].columns[0].items[0].min_rows: 3 is above max_rows 2",
            ),
            (
                item(json!({"kind": "choice", "setting": "language", "max_rows": 0})),
                "screens[0].columns[0].items[0].max_rows: 0 is outside 1 to",
            ),
            (
                item(json!({"kind": "slider"})),
                "screens[0].columns[0].items[0].bus: is missing for a slider",
            ),
            (
                item(json!({"kind": "slider", "bus": "the bus"})),
                "screens[0].columns[0].items[0].bus: is \"the bus\"; it is the name of a bus",
            ),
            (
                item(json!({"kind": "text"})),
                "screens[0].columns[0].items[0].text: is missing for a text",
            ),
            (
                item(
                    json!({"kind": "text", "text": {"key": "a", "args": {"n": {"bind": "stance"}}}}),
                ),
                "screens[0].columns[0].items[0].text.args.n: binds \"stance\", a character's",
            ),
            (
                item(json!({"kind": "text", "text": "x", "space": 9})),
                "screens[0].columns[0].items[0].space: 9 is outside",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [
                    {"items": [{"kind": "text", "text": "a", "id": "same"},
                               {"kind": "text", "text": "b", "id": "same"}]}]}]}),
                "screens[0].columns[0].items[1].id: \"same\" is the id of an earlier item",
            ),
            (
                json!({"id": "x", "screens": [{"id": "a", "title": "t", "columns": [{"items": []}]},
                                               {"id": "a", "title": "t", "columns": [{"items": []}]}]}),
                "screens[1].id: \"a\" is the id of an earlier screen",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{"width": 2, "items": []}]}]}),
                "screens[0].columns[0].width: 2 is outside",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": []}], "foot": {"refusal": "yes"}}]}),
                "screens[0].foot.refusal: must be true or false",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": []}], "foot": {"buttons": []}}]}),
                "screens[0].foot.buttons: is not a field of a foot",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{}]}]}),
                "screens[0].columns[0].items: is missing",
            ),
            (
                json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": [], "colour": 1}]}]}),
                "screens[0].columns[0].colour: is not a field of a column",
            ),
            (
                json!({"gamecraft_menu": 9, "id": "x", "screens": []}),
                "a menu",
            ),
        ];
        let e = Menu::parse("{", "pack/menus/x.json")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("pack/menus/x.json") && e.contains("not valid JSON"),
            "{e}"
        );
        for (value, needle) in cases {
            let e = parse(value.clone()).expect_err(&value.to_string());
            assert!(e.contains("pack/menus/x.json"), "{e}");
            assert!(e.contains(needle), "{value}: `{e}` lacks `{needle}`");
        }
        let too_many: Vec<Value> = (0..MAX_SCREENS + 1)
            .map(|i| json!({"id": format!("s{i}"), "title": "t", "columns": [{"items": []}]}))
            .collect();
        let e = parse(json!({"id": "x", "screens": too_many}))
            .unwrap_err()
            .to_string();
        assert!(e.contains("a menu has at most 8"), "{e}");
        let items: Vec<Value> = (0..MAX_ITEMS + 1)
            .map(|_| json!({"kind": "text", "text": "x"}))
            .collect();
        let e = parse(item_all(items)).unwrap_err().to_string();
        assert!(e.contains("more than 96 items"), "{e}");
        let big = format!(
            "{{\"id\": \"x\", \"screens\": [{{\"title\": \"{}\", \"columns\": [{{\"items\": []}}]}}]}}",
            "t".repeat(MAX_MENU_BYTES)
        );
        assert!(
            Menu::parse(&big, "f")
                .unwrap_err()
                .to_string()
                .contains("bytes")
        );
    }

    fn item_all(items: Vec<Value>) -> Value {
        json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": items}]}]})
    }

    #[test]
    fn a_later_pack_replaces_a_menu_of_the_same_id_in_its_place() {
        let a = Arc::new(
            parse(
                json!({"id": "pause", "screens": [{"title": "A", "columns": [{"items": [
                {"kind": "button", "id": "resume", "text": "A", "act": {"op": "resume"}}]}]}]}),
            )
            .unwrap(),
        );
        let b = Arc::new(
            parse(
                json!({"id": "extra", "screens": [{"title": "B", "columns": [{"items": [
                {"kind": "text", "text": "B"}]}]}]}),
            )
            .unwrap(),
        );
        let catalog = Catalog::of_packs(&[("game", &[a]), ("mod", &[b])]);
        assert_eq!(catalog.ids(), ["pause", "start", "settings", "extra"]);
        let pause = catalog.get("pause").unwrap();
        assert_eq!(pause.pack.as_deref(), Some("game"));
        assert_eq!(
            pause.menu.screen(None).unwrap().title,
            Words::Literal("A".into())
        );
        assert_eq!(catalog.get("start").unwrap().pack, None);
        assert!(
            !catalog.keys().contains("menu.paused"),
            "the pack's pause replaced the engine's"
        );
        assert!(
            catalog.keys().contains("menu.quit"),
            "the engine's keys count too"
        );
    }

    #[test]
    fn a_bindings_item_with_bound_only_lists_the_actions_that_have_a_key() {
        let text = r#"{"gamecraft_menu": 1, "id": "start", "screens": [{"id": "start",
            "title": {"key": "courier.title"}, "columns": [{"width": 1.0, "items": [
                {"kind": "bindings", "id": "controls", "bound_only": true,
                 "heading": {"key": "menu.controls"}}]}]}]}"#;
        let menu = Menu::parse(text, "menus/start.json").unwrap();
        assert_eq!(
            menu.to_json()["screens"][0]["columns"][0]["items"][0]["bound_only"],
            json!(true),
            "the flag is written back"
        );
        let actions = vec![
            ActionRow {
                id: "move_forward".into(),
                label: "Walk forward".into(),
                label_key: Some("action.move_forward".into()),
                group: "movement".into(),
                keys: vec!["W".into(), "S".into()],
                ..ActionRow::default()
            },
            ActionRow {
                id: "jump".into(),
                label: "Jump".into(),
                label_key: Some("action.jump".into()),
                group: "movement".into(),
                keys: vec![],
                ..ActionRow::default()
            },
            ActionRow {
                id: "crouch".into(),
                label: "Crouch".into(),
                label_key: None,
                group: "movement".into(),
                keys: vec!["KeyC".into()],
                ..ActionRow::default()
            },
        ];
        let v = values();
        let screen = menu.screen(None).unwrap();
        let view = menu.view(screen, &v, Some(&actions), &Words_);
        let rows: Vec<&str> = view
            .element("controls")
            .unwrap()
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(rows, ["move_forward", "crouch"], "jump has no key");
        // Without the flag every action is a row, the unbound ones too.
        let all = Menu::parse(&text.replace(", \"bound_only\": true", ""), "m.json").unwrap();
        let view = all.view(all.screen(None).unwrap(), &v, Some(&actions), &Words_);
        assert_eq!(view.element("controls").unwrap().rows.len(), 3);
        // The flag is true or false; the error names the field.
        let bad = Menu::parse(
            &text.replace("\"bound_only\": true", "\"bound_only\": \"yes\""),
            "m.json",
        )
        .unwrap_err();
        assert!(bad.to_string().contains("items[0].bound_only"), "{bad}");
    }

    #[test]
    fn the_view_gives_every_element_its_rows_and_the_act_of_a_click() {
        let catalog = Catalog::engine();
        let menu = &catalog.get("pause").unwrap().menu;
        let screen = menu.screen(None).unwrap();
        let mut v = values();
        v.volumes.insert("music".into(), 0.25);
        v.rebinding = Some("run".into());
        v.refusal = Some("refused".into());
        v.settings.lang = Some("nl-BE".into());
        let actions = vec![ActionRow {
            id: "run".into(),
            label: "Run".into(),
            label_key: Some("action.run".into()),
            group: "movement".into(),
            keys: vec!["ShiftLeft".into()],
            ..ActionRow::default()
        }];
        let view = menu.view(screen, &v, Some(&actions), &Words_);
        assert_eq!(view.menu, "pause");
        assert_eq!(view.screen, "pause");
        assert_eq!(view.title, "Paused");
        assert_eq!(view.columns.len(), 3);
        let resume = view.element("resume").unwrap();
        assert_eq!(resume.kind, ElementKind::Button);
        assert_eq!(resume.text, "Resume");
        assert_eq!(resume.act, Some(json!({"op": "resume"})));
        assert_eq!(resume.heading, None);
        let profiles = view.element("hud_profile").unwrap();
        assert_eq!(profiles.setting, Some(Setting::HudProfile));
        assert_eq!(profiles.heading.as_deref(), Some("HUD profile"));
        assert_eq!(profiles.space, Some(0.8));
        assert_eq!(profiles.max_rows, 5);
        assert_eq!(profiles.min_rows, 3);
        assert_eq!(profiles.rows.len(), 1);
        assert!(profiles.rows[0].chosen);
        assert_eq!(
            profiles.rows[0].act,
            Some(json!({"op": "hud", "profile": "builtin"}))
        );
        let language = view.element("language").unwrap();
        assert_eq!(language.max_rows, 6);
        assert_eq!(language.min_rows, 2);
        let ids: Vec<&str> = language.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["system", "en", "nl-BE"]);
        assert!(language.rows[2].chosen && !language.rows[0].chosen);
        assert_eq!(language.rows[0].text, "System");
        assert_eq!(
            language.rows[0].act,
            Some(json!({"op": "language", "lang": null}))
        );
        assert_eq!(language.act, None, "a list's act is each row's");
        let text_size = view.element("text_size").unwrap();
        assert_eq!(text_size.text, "100 %");
        assert_eq!(
            text_size.act,
            Some(json!({"op": "text_size", "ui_scale": 1.25}))
        );
        assert_eq!(
            view.element("palette").unwrap().act,
            Some(json!({"op": "palette", "palette": "deuteranopia"}))
        );
        assert_eq!(
            view.element("reduce_motion").unwrap().act,
            Some(json!({"op": "reduce_motion", "on": true}))
        );
        let music = view.element("music").unwrap();
        assert_eq!(music.kind, ElementKind::Slider);
        assert_eq!(music.bus.as_deref(), Some("music"));
        assert_eq!(music.text, "Music");
        assert_eq!(music.value, Some(0.25));
        assert_eq!(
            music.act,
            Some(json!({"op": "volume", "bus": "music", "volume": 0.25}))
        );
        assert_eq!(
            view.element("master").unwrap().act.as_ref().unwrap()["volume"],
            json!(1.0)
        );
        let controls = view.element("controls").unwrap();
        assert_eq!(controls.kind, ElementKind::Bindings);
        assert_eq!(controls.rows.len(), 1);
        assert_eq!(controls.rows[0].text, "Run");
        assert_eq!(
            controls.rows[0].act,
            Some(json!({"op": "cancel_rebind"})),
            "the action whose key is being pressed calls the rebind off"
        );
        assert_eq!(controls.heading.as_deref(), Some("Controls"));
        // The words of the language name the action when they have its key.
        v.words.insert("action.run".into(), "Rennen".into());
        let view = menu.view(screen, &v, Some(&actions), &Words_);
        assert_eq!(view.element("controls").unwrap().rows[0].text, "Rennen");
        // Without the controls (the engine alone) the bindings have no rows.
        let view = menu.view(screen, &v, None, &Words_);
        assert!(view.element("controls").unwrap().rows.is_empty());
        assert_eq!(view.actions, None);
        assert_eq!(view.foot.len(), 1);
        assert_eq!(view.foot[0].id, "quit");
        assert!(view.foot_refusal);
        // The rows the menu has: every element's (1 + 1 + 3 + 3 + 4), the refusal's and the
        // foot's.
        assert_eq!(view.rows(), 14);
        assert_eq!(
            view.text("menu.quit"),
            "menu.quit",
            "the caller fills the words"
        );
    }

    #[test]
    fn a_saves_item_reads_as_the_other_lists_and_names_what_is_wrong() {
        let item =
            |v: Value| json!({"id": "x", "screens": [{"title": "t", "columns": [{"items": [v]}]}]});
        let menu = parse(item(json!({"kind": "saves", "heading": "Saved games"}))).unwrap();
        let Kind::Saves {
            text,
            max_rows,
            min_rows,
        } = &menu.screens[0].columns[0].items[0].kind
        else {
            panic!("{:?}", menu.screens[0].columns[0].items[0].kind);
        };
        assert_eq!((text.clone(), *max_rows, *min_rows), (None, None, None));
        let menu = parse(item(
            json!({"kind": "saves", "max_rows": 3, "min_rows": 2, "text": {"key": "game.save_row"}}),
        ))
        .unwrap();
        let Kind::Saves {
            text,
            max_rows,
            min_rows,
        } = &menu.screens[0].columns[0].items[0].kind
        else {
            panic!("a saves item");
        };
        assert_eq!(*max_rows, Some(3));
        assert_eq!(*min_rows, Some(2));
        assert_eq!(text.as_ref().and_then(Words::key), Some("game.save_row"));
        // What is wrong is named by its path, as for every item.
        let cases = [
            (
                item(json!({"kind": "saves", "text": "not by key"})),
                "screens[0].columns[0].items[0].text: is \"not by key\"; the words of a saved \
                 game's row are by key",
            ),
            (
                item(json!({"kind": "saves", "max_rows": 0})),
                "screens[0].columns[0].items[0].max_rows:",
            ),
            (
                item(json!({"kind": "saves", "min_rows": 4, "max_rows": 3})),
                "screens[0].columns[0].items[0].min_rows: 4 is above max_rows 3",
            ),
            (
                item(json!({"kind": "saves", "chosen": "1"})),
                "screens[0].columns[0].items[0].chosen: is not a field of a saves",
            ),
        ];
        for (v, expected) in cases {
            let why = parse(v).unwrap_err();
            assert!(why.contains(expected), "{why}");
        }
    }

    #[test]
    fn a_saves_item_lists_the_saved_games_newest_first_and_says_so_when_there_is_none() {
        // A pack's menu: a Save button (a `command` with its slot) over the list of the
        // saves, the words of a row the pack's own.
        let menu = parse(json!({
            "id": "load",
            "screens": [{
                "title": "Load",
                "columns": [{"items": [
                    {"kind": "button", "text": "Save in 1", "act": {"op": "command", "command": "sim.save", "params": {"slot": "1"}}},
                    {"kind": "saves", "id": "saves", "heading": "Saved games",
                     "text": {"key": "game.save_row", "args": {"slot": "1"}}}
                ]}]
            }]
        }))
        .unwrap();
        let screen = menu.screen(None).unwrap();
        let mut v = values();
        let view = menu.view(screen, &v, None, &Words_);
        let saves = view.element("saves").unwrap();
        assert_eq!(saves.kind, ElementKind::Saves);
        assert_eq!(saves.heading.as_deref(), Some("Saved games"));
        assert_eq!(saves.max_rows, SAVES_MOST);
        assert_eq!(saves.min_rows, 1);
        assert_eq!(saves.rows.len(), 1, "no saved game: the words that say so");
        assert_eq!(saves.rows[0].text, Words_.text("menu.no_saves", &[]));
        assert_eq!(saves.rows[0].act, None, "the words send nothing");
        assert_eq!(saves.text, saves.rows[0].text);
        // Two saves, newest first as the host lists them; the rows keep the order.
        v.saves = vec![
            SaveRow {
                slot: "quick".into(),
                tick: 900,
                time_s: 631.0,
                hash: "bb".into(),
                saved_at: Some(1_796_550_060),
            },
            SaveRow {
                slot: "1".into(),
                tick: 120,
                time_s: 65.0,
                hash: "aa".into(),
                saved_at: None,
            },
        ];
        // The pack's words: its key, the argument it fixes (the slot: always "1" here) over
        // the engine's, the others filled in; without a time the tick stands in for it.
        struct Pack;
        impl Translate for Pack {
            fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
                if key != "game.save_row" {
                    return Words_.text(key, args);
                }
                let arg = |name: &str| {
                    args.iter()
                        .find(|(n, _)| *n == name)
                        .map_or(String::new(), |(_, v)| v.to_string())
                };
                format!("{} (tick {}) at {}", arg("slot"), arg("tick"), arg("when"))
            }
        }
        let view = menu.view(screen, &v, None, &Pack);
        let saves = view.element("saves").unwrap();
        let ids: Vec<&str> = saves.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["quick", "1"]);
        assert_eq!(
            saves.rows[0].text,
            "\"1\" (tick 900) at \"2026-12-06 09:41\""
        );
        assert_eq!(saves.rows[1].text, "\"1\" (tick 120) at \"\"");
        assert_eq!(
            saves.rows[0].act,
            Some(json!({"op": "command", "command": "sim.load", "params": {"slot": "quick"}}))
        );
        assert_eq!(saves.act, None, "a list's act is each row's");
        // A row's words resolve the variables of the screen as any words do; the argument
        // the pack fixes wins over a variable of the same name.
        v.vars.insert("slot".into(), json!("from-vars"));
        v.vars.insert("tick".into(), json!("from-vars"));
        let view = menu.view(screen, &v, None, &Pack);
        let saves = view.element("saves").unwrap();
        assert_eq!(
            saves.rows[0].text,
            "\"1\" (tick 900) at \"2026-12-06 09:41\""
        );
        // The engine's words, without the pack's: the slot, when it was written, or its tick.
        let text = json!({"id": "load", "screens": [{
            "title": "Load", "columns": [{"items": [{"kind": "saves", "id": "saves"}]}]
        }]});
        let menu = parse(text).unwrap();
        let view = menu.view(menu.screen(None).unwrap(), &v, None, &Words_);
        let saves = view.element("saves").unwrap();
        assert_eq!(saves.rows[0].text, "quick — 2026-12-06 09:41");
        assert_eq!(saves.rows[1].text, "1 — tick 120");
        // The words of the date: UTC to the minute.
        assert_eq!(civil_utc(0), "1970-01-01 00:00");
        assert_eq!(civil_utc(1_767_225_600), "2026-01-01 00:00");
        assert_eq!(civil_utc(951_782_400), "2000-02-29 00:00");
        let menu = parse(json!({
            "id": "load",
            "screens": [{
                "title": "Load",
                "columns": [{"items": [{"kind": "saves", "id": "saves", "max_rows": 1}]}]
            }]
        }))
        .unwrap();
        let view = menu.view(menu.screen(None).unwrap(), &v, None, &Words_);
        let saves = view.element("saves").unwrap();
        assert_eq!(saves.max_rows, 1);
        assert_eq!(
            saves.rows.len(),
            2,
            "what is drawn of the rows is the layout's"
        );
    }

    #[test]
    fn the_columns_take_the_widths_they_are_given_and_share_the_rest() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let w = column_widths(&[Some(0.3), Some(0.4), Some(0.3)]);
        assert!(near(w.iter().sum(), 1.0) && near(w[1], 0.4), "{w:?}");
        let w = column_widths(&[Some(0.5), None, None]);
        assert!(
            near(w[0], 0.5) && near(w[1], 0.25) && near(w[2], 0.25),
            "{w:?}"
        );
        let w = column_widths(&[None, None, None, None]);
        assert!(w.iter().all(|x| near(*x, 0.25)), "{w:?}");
        assert!(column_widths(&[]).is_empty());
    }

    #[test]
    fn the_rows_shown_keep_the_one_in_use_when_it_would_fall_off() {
        let row = |id: &str, chosen: bool| ElementRow {
            id: id.into(),
            chosen,
            ..ElementRow::default()
        };
        let rows = vec![
            row("a", false),
            row("b", false),
            row("c", true),
            row("d", false),
        ];
        assert_eq!(rows_shown(&rows, 4), [0, 1, 2, 3]);
        assert_eq!(rows_shown(&rows, 10), [0, 1, 2, 3]);
        assert_eq!(rows_shown(&rows, 3), [0, 1, 2]);
        assert_eq!(
            rows_shown(&rows, 2),
            [0, 2],
            "the chosen one takes the last place"
        );
        assert_eq!(rows_shown(&rows, 1), [0], "the first row stays");
        assert!(rows_shown(&[], 3).is_empty());
        let choices = [0.75, 1.0, 1.25, 1.5, 2.0];
        assert_eq!(next_choice(&choices, 1.0), 1.25);
        assert_eq!(next_choice(&choices, 2.0), 0.75);
        assert_eq!(
            next_choice(&choices, 1.1),
            0.75,
            "a size that is not listed"
        );
        let names = ["default", "high_contrast"].map(String::from).to_vec();
        assert_eq!(next_name(&names, "default"), "high_contrast");
        assert_eq!(next_name(&names, "high_contrast"), "default");
        assert_eq!(next_name(&[], "default"), "default");
    }

    #[test]
    fn every_op_reads_its_fields_and_a_bad_one_names_it() {
        let read = |v: Value| MenuOp::from_params(v.as_object().unwrap());
        assert_eq!(read(json!({"op": "resume"})), Ok(MenuOp::Resume));
        assert_eq!(read(json!({"op": "quit"})), Ok(MenuOp::Quit));
        assert_eq!(read(json!({"op": "back"})), Ok(MenuOp::Back));
        assert_eq!(
            read(json!({"op": "hud", "profile": "builtin"})),
            Ok(MenuOp::Hud {
                profile: "builtin".into()
            })
        );
        assert_eq!(
            read(json!({"op": "rebind", "action": "fire", "key": "KeyG"})),
            Ok(MenuOp::Rebind {
                action: "fire".into(),
                key: Some("KeyG".into()),
                take: None
            })
        );
        assert_eq!(
            read(json!({"op": "rebind", "action": "fire", "key": null})),
            Ok(MenuOp::Rebind {
                action: "fire".into(),
                key: None,
                take: None
            })
        );
        assert_eq!(
            read(json!({"op": "scroll", "by": -3})),
            Ok(MenuOp::Scroll { by: -3 })
        );
        assert_eq!(
            read(json!({"op": "language", "lang": "nl-be"})),
            Ok(MenuOp::Language {
                lang: Some("nl-BE".into())
            })
        );
        assert_eq!(
            read(json!({"op": "language", "lang": null})),
            Ok(MenuOp::Language { lang: None })
        );
        assert_eq!(
            read(json!({"op": "text_size", "ui_scale": 1.5})),
            Ok(MenuOp::TextSize { ui_scale: 1.5 })
        );
        assert_eq!(
            read(json!({"op": "palette", "palette": "tritanopia"})),
            Ok(MenuOp::Palette {
                palette: "tritanopia".into()
            })
        );
        assert_eq!(
            read(json!({"op": "reduce_motion", "on": true})),
            Ok(MenuOp::ReduceMotion { on: true })
        );
        assert_eq!(
            read(json!({"op": "volume", "bus": "music", "volume": 0.5})),
            Ok(MenuOp::Volume {
                bus: "music".into(),
                volume: 0.5
            })
        );
        assert_eq!(
            read(json!({"op": "open", "menu": "settings", "screen": null})),
            Ok(MenuOp::Open {
                menu: "settings".into(),
                screen: None
            })
        );
        assert_eq!(
            read(json!({"op": "open", "menu": "settings", "screen": "main"})),
            Ok(MenuOp::Open {
                menu: "settings".into(),
                screen: Some("main".into())
            })
        );
        assert_eq!(
            read(json!({"op": "command", "command": "view.set", "params": {"hud_profiles": []}})),
            Ok(MenuOp::Command {
                command: "view.set".into(),
                params: json!({"hud_profiles": []}),
                makes_move: false,
            })
        );
        assert_eq!(
            read(json!({"op": "command", "command": "sim.step"})),
            Ok(MenuOp::Command {
                command: "sim.step".into(),
                params: json!({}),
                makes_move: false,
            })
        );
        // `move`: the button's command is a move of a world played in turns; left out or null
        // it is not, and its value is said when it is not true or false.
        assert_eq!(
            read(
                json!({"op": "command", "command": "var.set", "params": {"name": "next"},
                        "move": true})
            ),
            Ok(MenuOp::Command {
                command: "var.set".into(),
                params: json!({"name": "next"}),
                makes_move: true,
            })
        );
        assert_eq!(
            read(json!({"op": "command", "command": "var.set", "move": null})),
            Ok(MenuOp::Command {
                command: "var.set".into(),
                params: json!({}),
                makes_move: false,
            })
        );
        let round = read(json!({"op": "command", "command": "var.set", "move": false})).unwrap();
        assert_eq!(
            round.to_value(),
            json!({"op": "command", "command": "var.set", "params": {}})
        );
        for op in [
            MenuOp::Resume,
            MenuOp::CancelRebind,
            MenuOp::Quit,
            MenuOp::Back,
            MenuOp::Scroll { by: 2 },
            MenuOp::Open {
                menu: "m".into(),
                screen: None,
            },
            MenuOp::Command {
                command: "c.d".into(),
                params: json!({"a": 1}),
                makes_move: false,
            },
            MenuOp::Command {
                command: "c.d".into(),
                params: json!({}),
                makes_move: true,
            },
            MenuOp::Type {
                field: "name".into(),
                value: "Liese \u{1F342}".into(),
            },
            MenuOp::Focus {
                field: Some("name".into()),
            },
            MenuOp::Focus { field: None },
            MenuOp::Activate {
                element: Some("save".into()),
                row: 2,
                defer: true,
            },
            MenuOp::Activate {
                element: None,
                row: 0,
                defer: false,
            },
            MenuOp::Nav { dir: Nav::Prev },
            MenuOp::Hover {
                element: Some("quit".into()),
                row: 0,
            },
            MenuOp::Hover {
                element: None,
                row: 0,
            },
            MenuOp::Confirm {
                yes: true,
                defer: true,
                take: false,
            },
            MenuOp::Confirm {
                yes: true,
                defer: false,
                take: true,
            },
            MenuOp::Rebind {
                action: "crouch".into(),
                key: Some("KeyC".into()),
                take: Some(false),
            },
            MenuOp::Settle,
            MenuOp::Tab {
                to: TabTo::Screen("sound".into()),
            },
            MenuOp::Tab { to: TabTo::Next },
            MenuOp::Tab { to: TabTo::Prev },
        ] {
            assert_eq!(read(op.to_value()), Ok(op.clone()), "{op:?}");
        }
        // The feedback's operations name a bad field (2026-12-22).
        for (bad, named) in [
            (json!({"op": "nav"}), "`dir`"),
            (json!({"op": "nav", "dir": "sideways"}), "`dir`"),
            (json!({"op": "confirm"}), "`yes`"),
            (json!({"op": "activate", "row": -1}), "`row`"),
            (json!({"op": "tab"}), "`screen`"),
            (json!({"op": "tab", "dir": "left"}), "`dir`"),
            (
                json!({"op": "tab", "dir": "next", "screen": "a"}),
                "one of the two",
            ),
            (json!({"op": "activate", "defer": "yes"}), "`defer`"),
        ] {
            let why = read(bad.clone()).unwrap_err();
            assert!(why.contains(named), "{bad}: {why}");
        }
        assert_eq!(MenuOp::OPS.len(), 25);
        // A press: the action's name is checked as a declaration's is, the character is an id
        // or a name or the window's own.
        for (act, action, who) in [
            (json!({"op": "press", "action": "again"}), "again", None),
            (
                json!({"op": "press", "action": "vote_yes", "for": 7}),
                "vote_yes",
                Some(json!(7)),
            ),
            (
                json!({"op": "press", "action": "vote_yes", "for": "Scout"}),
                "vote_yes",
                Some(json!("Scout")),
            ),
            (
                json!({"op": "press", "action": "again", "for": null}),
                "again",
                None,
            ),
        ] {
            let got = MenuOp::from_params(act.as_object().unwrap()).unwrap();
            assert_eq!(
                got,
                MenuOp::Press {
                    action: action.to_owned(),
                    who
                },
                "{act}"
            );
        }
        let back = MenuOp::Press {
            action: "again".to_owned(),
            who: Some(json!(7)),
        }
        .to_value();
        assert_eq!(back, json!({"op": "press", "action": "again", "for": 7}));
        for (act, needle) in [
            (json!({"op": "press"}), "`action` is needed"),
            (
                json!({"op": "press", "action": "Rematch"}),
                "`action` is \"Rematch\"",
            ),
            (
                json!({"op": "press", "action": "again", "for": [1]}),
                "`for` is [1]",
            ),
        ] {
            let why = MenuOp::from_params(act.as_object().unwrap()).unwrap_err();
            assert!(why.contains(needle), "{act}: {why}");
        }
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
            (json!({"op": "open"}), "menu"),
            (json!({"op": "open", "menu": "bad id"}), "menu"),
            (
                json!({"op": "open", "menu": "pause", "screen": 3}),
                "screen",
            ),
            (json!({"op": "restart", "then": 3}), "then"),
            (json!({"op": "restart", "then": ["var.set"]}), "then[0]"),
            (json!({"op": "restart", "then": [{}]}), "then[0].command"),
            (
                json!({"op": "restart", "then": [{"command": "a"}, {"command": "a b"}]}),
                "then[1].command",
            ),
            (
                json!({"op": "restart", "then": [{"command": "a", "params": 3}]}),
                "then[0].params",
            ),
            (
                json!({"op": "restart", "then": [{"command": "a", "move": true}]}),
                "then[0].move",
            ),
            (
                json!({"op": "restart",
                       "then": vec![json!({"command": "a"}); MAX_RESTART_COMMANDS + 1]}),
                "then",
            ),
            (json!({"op": "command"}), "command"),
            (json!({"op": "command", "command": "a b"}), "command"),
            (
                json!({"op": "command", "command": "c", "params": 3}),
                "params",
            ),
            (
                json!({"op": "command", "command": "c", "move": "yes"}),
                "move",
            ),
        ] {
            let error = read(params).unwrap_err();
            assert!(error.contains(&format!("`{field}`")), "{error}");
        }
    }

    #[test]
    fn a_game_s_menu_says_whether_the_game_waits_and_when_it_opens_itself() {
        // The engine's own menus lie over a world that runs on, and open by hand.
        let engine = Catalog::engine();
        assert!(engine.opening().next().is_none());
        assert!(engine.menus.iter().all(|entry| !entry.menu.pause));
        let menu = parse(json!({
            "gamecraft_menu": 1, "id": "gameover", "pause": true,
            "opens": {"var": "phase", "op": "==", "value": 2},
            "screens": [{"title": "Full", "columns": [{"items": [
                {"kind": "text", "id": "score",
                 "text": {"key": "stackfall.over", "args": {"score": {"bind": "var.score"}}}},
                {"kind": "button", "id": "again", "text": "Play again", "act": {"op": "restart"}}
            ]}]}]
        }))
        .unwrap();
        assert!(menu.pause);
        assert_eq!(
            serde_json::to_value(menu.opens.as_ref().unwrap()).unwrap(),
            json!({"var": "phase", "op": "==", "value": 2.0})
        );
        // Written as read, and read back as the same menu.
        let written = menu.to_json();
        assert_eq!(written["pause"], json!(true));
        assert_eq!(
            written["opens"],
            json!({"var": "phase", "op": "==", "value": 2.0})
        );
        assert_eq!(parse(written).unwrap(), menu);
        // The menus a condition opens, in order, and only those.
        let mut catalog = Catalog::engine();
        catalog.add_pack("pack", &[Arc::new(menu)]);
        assert_eq!(
            catalog.opening().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["gameover"]
        );
        // A menu's text shows a world variable; a character's binding it may not read.
        let mut vars = BTreeMap::new();
        vars.insert("score".to_string(), json!(1200.0));
        let mut shown = values();
        shown.vars = vars;
        let mut en = crate::locale::Table::new();
        en.insert(
            "stackfall.over".into(),
            "The stack is full. Score {score}".into(),
        );
        let mut tables = BTreeMap::new();
        tables.insert("en".into(), en);
        let texts = crate::locale::Catalog::of_packs(&[tables]);
        let menu = &catalog.get("gameover").unwrap().menu;
        let view = menu.view(
            menu.screen(None).unwrap(),
            &shown,
            None,
            &(&texts, "en".to_string()),
        );
        assert!(view.pause);
        assert!(!view.restart);
        assert_eq!(view.columns[0][0].text, "The stack is full. Score 1200");
        let e = parse(json!({"gamecraft_menu": 1, "id": "x", "screens": [{"title": "T", "columns": [
            {"items": [{"kind": "text", "text": {"key": "k", "args": {"x": {"bind": "health.share"}}}}]}
        ]}]}))
        .unwrap_err();
        assert!(e.contains("a character's") && e.contains("args.x"), "{e}");
        // What is wrong names the field.
        let screens =
            json!([{"title": "T", "columns": [{"items": [{"kind": "text", "text": "t"}]}]}]);
        for (field, bad) in [
            ("pause", json!("yes")),
            ("pause", json!(1)),
            ("opens", json!({"var": 5})),
            ("opens", json!("phase == 2")),
        ] {
            let mut v = json!({"gamecraft_menu": 1, "id": "x", "screens": screens});
            v[field] = bad;
            let error = parse(v).unwrap_err();
            assert!(error.contains(&format!("{field}: ")), "{field}: {error}");
        }
        let error =
            parse(json!({"gamecraft_menu": 1, "id": "x", "pauses": true, "screens": screens}))
                .unwrap_err();
        assert!(
            error.contains("pauses:") && error.contains("the fields are"),
            "{error}"
        );
        // `restart` is an op that takes nothing, as `resume` does.
        let plain = MenuOp::Restart { then: Vec::new() };
        assert_eq!(plain.to_value(), json!({"op": "restart"}));
        // With commands for the new world: written as read.
        let act = json!({"op": "restart", "then": [
            {"command": "var.set", "params": {"name": "phase", "value": 1}},
            {"command": "sim.x", "params": {}}]});
        let then = MenuOp::from_params(act.as_object().unwrap()).unwrap();
        assert_eq!(then.to_value(), act);
        let params = |v: Value| v.as_object().cloned().unwrap();
        assert_eq!(
            MenuOp::from_params(&params(json!({"op": "restart"}))).unwrap(),
            plain
        );
        assert!(MenuOp::OPS.contains(&"restart"));
    }

    #[test]
    fn the_skirmish_game_master_menu_is_two_quick_moves_with_keys_in_both_languages() {
        // The quick moves of the game master's world panel (`docs/design/game-master-ui.md`,
        // §4): a pack's `menus/game-master.json`, its buttons sending commands.
        const FILE: &str = "skirmish/menus/game-master.json";
        let menu = Menu::parse(
            include_str!("../../../examples/skirmish/project/menus/game-master.json"),
            FILE,
        )
        .unwrap();
        assert_eq!(menu.id, "game-master");
        assert!(
            !menu.pause,
            "the game goes on while the game master directs"
        );
        let items: Vec<&Item> = Menu::items(menu.screen(None).unwrap()).collect();
        assert_eq!(items.len(), 2, "noon and storm");
        let mut sent = Vec::new();
        for item in items {
            let Kind::Button { text, act } = &item.kind else {
                panic!("{} is not a button", item.id);
            };
            assert!(text.key().is_some(), "{}: its words are a key", item.id);
            match MenuOp::from_params(act).unwrap() {
                MenuOp::Command {
                    command,
                    params,
                    makes_move: false,
                } => sent.push((item.id.clone(), command, params)),
                other => panic!("{}: {other:?}", item.id),
            }
        }
        let (id, command, params) = sent.remove(0);
        assert_eq!(
            (id.as_str(), command.as_str()),
            ("noon", "environment.set"),
            "the first quick move"
        );
        assert_eq!(params.get("time_of_day_h"), Some(&json!(12)));
        let (id, command, params) = sent.remove(0);
        assert_eq!(
            (id.as_str(), command.as_str()),
            ("storm", "environment.set"),
            "the second quick move"
        );
        assert!(params.get("rain").and_then(Value::as_f64).unwrap() >= 0.9);
        // The commands are the engine's and the words are keys of both of the pack's
        // languages; a file that is wrong says which field is.
        // (Only this menu's words: the catalog's keys are the engine's menus' too.)
        let keys = menu.keys();
        assert_eq!(
            keys.iter().cloned().collect::<Vec<_>>(),
            ["skirmish.gm.noon", "skirmish.gm.storm", "skirmish.gm.title"]
        );
        let catalog = Catalog::of_packs(&[("skirmish", &[Arc::new(menu)])]).linked();
        assert_eq!(catalog.problems, Vec::<String>::new());
        assert!(
            catalog
                .command_problems(&BTreeSet::from(["environment.set"]))
                .is_empty()
        );
        let mut files = BTreeMap::new();
        for tag in ["en", "nl-BE"] {
            files.insert(
                format!("lang/{tag}.json"),
                include_str!("../../../examples/skirmish/project/lang/en.json").to_string(),
            );
        }
        // (The two files differ; read each where it is.)
        files.insert(
            "lang/nl-BE.json".into(),
            include_str!("../../../examples/skirmish/project/lang/nl-BE.json").to_string(),
        );
        let tables = crate::locale::pack_tables(&files, "skirmish").unwrap();
        for key in &keys {
            for (tag, table) in &tables {
                assert!(table.contains_key(key), "{key} lacks {tag}");
            }
        }
        assert_eq!(tables.len(), 2);
        // Wrong files name the field.
        let wrong = |text: &str| {
            Menu::parse(text, FILE)
                .map_err(|e| e.to_string())
                .unwrap_err()
        };
        let bad = wrong(
            r#"{"gamecraft_menu": 1, "id": "game-master", "screens": [{"title": {"key": "x"}, "columns": [{"items": [
                {"kind": "button", "id": "noon", "text": {"key": "x"}, "act": {"op": "command", "command": "a b"}}]}]}]}"#,
        );
        assert!(
            bad.contains("screens[0].columns[0].items[0].act: `command` is \"a b\""),
            "{bad}"
        );
        let bad = wrong(
            r#"{"gamecraft_menu": 1, "id": "game-master", "screens": [{"title": {"key": "x"}, "columns": [{"items": [
                {"kind": "button", "id": "noon", "text": {"key": "x"}, "act": {"op": "teleport"}}]}]}]}"#,
        );
        assert!(
            bad.contains("screens[0].columns[0].items[0].act: `op`"),
            "{bad}"
        );
        let bad = wrong(r#"{"gamecraft_menu": 1, "id": "game-master", "screens": []}"#);
        assert!(bad.contains("screens"), "{bad}");
        let unknown = Catalog::of_packs(&[(
            "skirmish",
            &[Arc::new(
                Menu::parse(
                    r#"{"gamecraft_menu": 1, "id": "game-master", "screens": [{"title": {"key": "x"}, "columns": [{"items": [
                        {"kind": "button", "id": "x", "text": {"key": "x"}, "act": {"op": "command", "command": "no.such"}}]}]}]}"#,
                    FILE,
                )
                .unwrap(),
            )],
        )]);
        let error = unknown
            .command_problems(&BTreeSet::from(["environment.set"]))
            .join("\n");
        assert!(error.contains("no.such"), "{error}");
        // The commands of a `restart` too, and those must change the world.
        let again = Catalog::of_packs(&[(
            "skirmish",
            &[Arc::new(
                Menu::parse(
                    r#"{"gamecraft_menu": 1, "id": "again", "screens": [{"title": {"key": "x"}, "columns": [{"items": [
                        {"kind": "button", "id": "x", "text": {"key": "x"}, "act": {"op": "restart", "then": [
                            {"command": "var.set"}, {"command": "no.such"}, {"command": "sim.stop"}]}}]}]}]}"#,
                    FILE,
                )
                .unwrap(),
            )],
        )]);
        let commands = BTreeSet::from(["var.set", "sim.stop"]);
        let unknown = again.command_problems(&commands);
        assert_eq!(unknown.len(), 1, "{unknown:?}");
        assert!(
            unknown[0].contains("act.then[1].command") && unknown[0].contains("no.such"),
            "{unknown:?}"
        );
        let still = again.restart_problems(&BTreeSet::from(["var.set"]), &commands);
        assert_eq!(still.len(), 1, "{still:?}");
        assert!(
            still[0].contains("act.then[2].command") && still[0].contains("sim.stop"),
            "{still:?}"
        );
    }

    /// A `score` item reads (its sides with their colour and the variable of their points,
    /// its marks and its two images), and a screen says whether it is a card and how it is
    /// tinted. The view lights a side's marks, rounds and keeps its points to them, and
    /// tints the screen by the variable's value. What is wrong is named by its path.
    #[test]
    fn a_score_item_and_a_card_screen_read_and_the_view_lights_the_marks() {
        let score = json!({
            "kind": "score", "id": "score", "of": 3,
            "lit": "icons/brazier-lit.png", "dark": "icons/brazier-dark.png",
            "sides": [
                {"name": {"key": "game.liese"}, "color": [0.45, 0.78, 1.0], "bind": "var.score_w"},
                {"name": "Senne", "color": [1.0, 0.56, 0.36], "bind": "var.score_e"}
            ]
        });
        let again = json!({"kind": "button", "id": "again", "text": "Again",
            "act": {"op": "command", "command": "var.set",
                    "params": {"name": "again", "value": 1}}});
        let menu = parse(json!({"gamecraft_menu": 1, "id": "result", "screens": [{
            "title": {"key": "game.over"}, "card": true,
            "tint": {"bind": "var.winner",
                     "colors": {"Liese": [0.45, 0.78, 1.0], "Senne": [1.0, 0.56, 0.36]},
                     "else": [0.4, 0.4, 0.4]},
            "columns": [{"items": [score]}],
            "foot": {"items": [again]}
        }]}))
        .unwrap();
        let screen = menu.screen(None).unwrap();
        assert!(screen.card);
        let tint = screen.tint.as_ref().expect("a tint");
        assert_eq!(tint.bind, "var.winner");
        assert_eq!(tint.colors.get("Senne"), Some(&[1.0, 0.56, 0.36, 1.0]));
        assert_eq!(tint.fallback, Some([0.4, 0.4, 0.4, 1.0]));
        assert!(menu.keys().contains("game.liese"));
        // What a file wrote comes back as it was written.
        let written = menu.to_json();
        assert_eq!(written["screens"][0]["card"], json!(true));
        assert_eq!(
            written["screens"][0]["tint"]["colors"]["Senne"],
            // A colour read without an alpha is written with its 1.
            json!([1.0, 0.56, 0.36, 1.0])
        );
        assert!(written["screens"][0]["tint"].get("else").is_some());
        let Kind::Score {
            sides,
            of,
            lit,
            dark,
        } = &screen.columns[0].items[0].kind
        else {
            panic!("a score");
        };
        assert_eq!(*of, 3);
        assert_eq!(
            (lit.as_str(), dark.as_str()),
            ("icons/brazier-lit.png", "icons/brazier-dark.png")
        );
        assert_eq!(sides.len(), 2);
        assert_eq!(
            (&sides[1].bind, &sides[1].color),
            (&"var.score_e".to_string(), &[1.0, 0.56, 0.36, 1.0])
        );
        // The view: the marks a side lights, the tint by the winner.
        let mut v = values();
        v.vars.insert("score_w".into(), json!(3.0));
        v.vars.insert("score_e".into(), json!(1));
        v.vars.insert("winner".into(), json!("Liese"));
        let view = menu.view(screen, &v, None, &Words_);
        assert!(view.card);
        assert_eq!(view.tint, Some([0.45, 0.78, 1.0, 1.0]));
        let element = view.element("score").expect("the score");
        assert_eq!(element.kind, ElementKind::Score);
        assert!(!element.is_list());
        assert_eq!(element.of, Some(3));
        assert_eq!(
            element
                .images
                .as_ref()
                .map(|marks| (marks[0].as_str(), marks[1].as_str())),
            Some(("icons/brazier-lit.png", "icons/brazier-dark.png"))
        );
        let rows = &element.rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (
                rows[0].id.as_str(),
                rows[0].points,
                rows[0].lit,
                rows[0].text.as_str()
            ),
            ("score_w", Some(3.0), Some(3), "game.liese")
        );
        assert_eq!(
            (
                rows[1].id.as_str(),
                rows[1].points,
                rows[1].lit,
                rows[1].text.as_str()
            ),
            ("score_e", Some(1.0), Some(1), "Senne")
        );
        assert_eq!(rows[1].color, Some([1.0, 0.56, 0.36, 1.0]));
        assert!(rows[0].act.is_none());
        // The points are rounded and kept to the marks; a variable that is not a number is
        // no point; a tint whose variable names no colour takes its `else`, and without one
        // the screen is not tinted.
        v.vars.insert("score_w".into(), json!(2.6));
        v.vars.insert("score_e".into(), json!("many"));
        v.vars.insert("winner".into(), json!("nobody"));
        let view = menu.view(screen, &v, None, &Words_);
        let element = view.element("score").expect("the score");
        assert_eq!(
            (element.rows[0].points, element.rows[0].lit),
            (Some(2.6), Some(3))
        );
        assert_eq!(
            (element.rows[1].points, element.rows[1].lit),
            (None, Some(0))
        );
        assert_eq!(view.tint, Some([0.4, 0.4, 0.4, 1.0]));
        let plain = parse(json!({"gamecraft_menu": 1, "id": "result", "screens": [{
            "title": "Over", "columns": [{"items": [score]}],
            "tint": {"bind": "var.winner", "colors": {"Liese": [0.45, 0.78, 1.0]}}
        }]}))
        .unwrap();
        let view = plain.view(plain.screen(None).unwrap(), &v, None, &Words_);
        assert!(!view.card);
        assert_eq!(view.tint, None);
        // What is wrong is named by its path, as for every item.
        let screen_of = |v: Value| json!({"gamecraft_menu": 1, "id": "result", "screens": [v]});
        let with_score = |v: Value| screen_of(json!({"title": "t", "columns": [{"items": [v]}]}));
        let side = |bind: &str| json!({"name": "Liese", "color": [1.0, 0.0, 0.0], "bind": bind});
        let whole = |of: Value, lit: &str, sides: Value| {
            with_score(
                json!({"kind": "score", "of": of, "lit": lit, "dark": "icons/d.png",
                              "sides": sides}),
            )
        };
        let at = "screens[0].columns[0].items[0]";
        let cases = [
            (
                whole(json!(3), "icons/l.png", json!([])),
                format!("{at}.sides: lists 0 sides; a score has 1 to {MAX_SIDES}"),
            ),
            (
                whole(json!(0), "icons/l.png", json!([side("var.score_w")])),
                format!("{at}.of:"),
            ),
            (
                whole(json!(13), "icons/l.png", json!([side("var.score_w")])),
                format!("{at}.of:"),
            ),
            (
                whole(json!(3), "../l.png", json!([side("var.score_w")])),
                format!("{at}.lit: \"../l.png\" is not an image path"),
            ),
            (
                with_score(json!({"kind": "score", "of": 3, "lit": "icons/l.png",
                                  "dark": "icons/d.png", "sides": [side("var.score_w")],
                                  "chosen": 1})),
                format!(
                    "{at}.chosen: is not a field of a score; the fields are id, kind, heading, \
                     space, sides, of, lit, dark, when"
                ),
            ),
            (
                with_score(json!({"kind": "score", "of": 3, "lit": "icons/l.png",
                                  "dark": "icons/d.png"})),
                format!("{at}.sides: is missing for a score"),
            ),
            (
                whole(json!(3), "icons/l.png", json!([side("score_w")])),
                format!(
                    "{at}.sides[0].bind: binds \"score_w\", which is not a world variable; a \
                     side's points are a world variable's"
                ),
            ),
            (
                whole(
                    json!(3),
                    "icons/l.png",
                    json!([
                        json!({"name": "Liese", "color": [1.0, 0.0, 0.0], "bind": "var.w",
                                  "score": 3})
                    ]),
                ),
                format!(
                    "{at}.sides[0].score: is not a field of a side; the fields are name, color \
                     and bind"
                ),
            ),
            (
                whole(
                    json!(3),
                    "icons/l.png",
                    json!([json!({"name": "Liese", "color": [1.0, 0.0, 0.0]})]),
                ),
                format!("{at}.sides[0].bind: is missing; it is the side's points"),
            ),
            (
                screen_of(json!({"title": "t", "card": "yes", "columns": [{"items": [score]}]})),
                "screens[0].card: must be true or false".to_string(),
            ),
            (
                screen_of(json!({"title": "t", "cards": true, "columns": [{"items": [score]}]})),
                "screens[0].cards: is not a field of a screen; the fields are id, title, \
                 tab, help, columns, foot, card, tint and style"
                    .to_string(),
            ),
            (
                screen_of(
                    json!({"title": "t", "tint": {"colors": {"Liese": [1.0, 0.0, 0.0]}},
                                 "columns": [{"items": [score]}]}),
                ),
                "screens[0].tint.bind: is missing".to_string(),
            ),
            (
                screen_of(
                    json!({"title": "t", "tint": {"bind": "winner", "colors": {"Liese":
                     [1.0, 0.0, 0.0]}}, "columns": [{"items": [score]}]}),
                ),
                "screens[0].tint.bind: binds \"winner\", which is not a world variable".to_string(),
            ),
            (
                screen_of(
                    json!({"title": "t", "tint": {"bind": "var.winner", "colors": {}},
                                 "columns": [{"items": [score]}]}),
                ),
                format!(
                    "screens[0].tint.colors: names 0 colours; a tint names 1 to \
                     {MAX_TINT_COLORS}"
                ),
            ),
            (
                screen_of(
                    json!({"title": "t", "tint": {"bind": "var.winner", "color": {}},
                                 "columns": [{"items": [score]}]}),
                ),
                "screens[0].tint.color: is not a field of a tint; the fields are bind, colors \
                 and else"
                    .to_string(),
            ),
        ];
        for (v, expected) in cases {
            let why = parse(v).unwrap_err();
            assert!(why.contains(&expected), "{why}");
        }
        // A card without a tint, and a screen that is neither: the engine's own menus.
        let engine = Catalog::engine();
        let pause = engine.get("pause").expect("the engine's pause menu");
        assert!(
            !pause
                .menu
                .screens
                .iter()
                .any(|s| s.card || s.tint.is_some())
        );
    }
    /// An item's `when` is a condition over the world, as a menu's `opens` reads one: `view`
    /// shows every item, `view_when` the ones whose condition the session says holds (a line
    /// for a win, one for a draw), in the columns and in the foot. What is wrong is named.
    #[test]
    fn an_item_is_shown_while_its_when_holds() {
        let menu = parse(json!({"gamecraft_menu": 1, "id": "result", "screens": [{
            "title": "Over",
            "columns": [{"items": [
                {"kind": "text", "id": "won", "text": "{winner} wins",
                 "when": {"var": "winner", "op": "!=", "value": "none"}},
                {"kind": "text", "id": "draw", "text": "A draw",
                 "when": {"var": "winner", "op": "==", "value": "none"}},
                {"kind": "text", "id": "always", "text": "The round is over"}
            ]}],
            "foot": {"items": [{"kind": "button", "id": "menu", "text": "Menu",
                        "act": {"op": "open", "menu": "start"},
                        "when": {"var": "phase", "op": ">=", "value": 3}}]}
        }]}))
        .unwrap();
        let screen = menu.screen(None).unwrap();
        assert_eq!(
            screen.columns[0].items[0]
                .when
                .as_ref()
                .and_then(|c| match c {
                    Condition::Compare { var, .. } => Some(var.as_str()),
                    _ => None,
                }),
            Some("winner")
        );
        assert!(screen.columns[0].items[2].when.is_none());
        assert_eq!(
            menu.to_json()["screens"][0]["columns"][0]["items"][1]["when"],
            json!({"var": "winner", "op": "==", "value": "none"})
        );
        let v = values();
        let all = menu.view(screen, &v, None, &Words_);
        assert_eq!(all.columns[0].len(), 3);
        assert_eq!(all.foot.len(), 1);
        // The session's reading of a condition: here by the condition's own words.
        let draws_only = |c: &Condition| {
            matches!(
                c,
                Condition::Compare {
                    var,
                    op: gamecraft_world::CompareOp::Eq,
                    value: gamecraft_world::VarValue::Text(text),
                } if var == "winner" && text == "none"
            )
        };
        // ... the line without a `when` is always among them.
        let view = menu.view_when(screen, &v, None, &Words_, &draws_only);
        assert_eq!(view.columns[0].len(), 2);
        assert_eq!(view.columns[0][0].id, "draw");
        assert_eq!(view.columns[0][1].id, "always");
        assert!(view.foot.is_empty());
        let winner_named =
            |c: &Condition| matches!(c, Condition::Compare { var, .. } if var == "winner");
        let view = menu.view_when(screen, &v, None, &Words_, &winner_named);
        assert_eq!(view.columns[0].len(), 3);
        // The foot's button waits for the end of the round, a condition on another variable.
        assert!(view.foot.is_empty());
        let ended = |c: &Condition| matches!(c, Condition::Compare { var, .. } if var == "phase");
        let view = menu.view_when(screen, &v, None, &Words_, &ended);
        assert_eq!(view.columns[0].len(), 1);
        assert_eq!(view.columns[0][0].id, "always");
        assert_eq!(view.foot.len(), 1);
        assert_eq!(view.foot[0].id, "menu");
        // A condition that is not one, and one that is not read as a trigger reads it.
        let screen_of = |v: Value| json!({"gamecraft_menu": 1, "id": "result", "screens": [v]});
        let with = |when: Value| {
            let item = json!({"kind": "text", "id": "won", "text": "t", "when": when});
            screen_of(json!({"title": "Over", "columns": [{"items": [item]}]}))
        };
        for (bad, expected) in [
            (json!("winner == none"), "items[0].when:"),
            (json!({"winner": "none"}), "items[0].when:"),
            (
                json!({"var": "winner", "op": "~=", "value": "none"}),
                "items[0].when:",
            ),
        ] {
            let why = parse(with(bad)).unwrap_err();
            assert!(
                why.contains("screens[0].columns[0].items[0].when:") && why.contains(expected),
                "{why}"
            );
        }
    }

    // ---- a text field (2026-12-20) ---------------------------------------------------------------

    /// A translator over a pack's own words.
    struct Pack(BTreeMap<String, String>);
    impl Translate for Pack {
        fn text(&self, key: &str, _args: &[(&str, Value)]) -> String {
            self.0.get(key).cloned().unwrap_or_else(|| key.to_string())
        }
    }

    fn pack_words() -> Pack {
        Pack(BTreeMap::from([
            ("lobby.title".to_string(), "Lobby".to_string()),
            ("lobby.name".to_string(), "Your name".to_string()),
            ("lobby.name_hint".to_string(), "type a name".to_string()),
            ("lobby.host".to_string(), "Host".to_string()),
        ]))
    }

    /// A menu with a text field `name` (a label, a default, a cap and a placeholder), a field
    /// without an id and a button whose command reads the first field's value.
    fn lobby() -> Value {
        json!({"gamecraft_menu": 1, "id": "lobby", "screens": [{
            "id": "main", "title": {"key": "lobby.title"}, "columns": [{"items": [
                {"kind": "field", "id": "name", "label": {"key": "lobby.name"}, "value": "Liese",
                 "max_chars": 24, "placeholder": {"key": "lobby.name_hint"}},
                {"kind": "field"},
                {"kind": "button", "id": "host", "text": {"key": "lobby.host"},
                 "act": {"op": "command", "command": "var.set",
                         "params": {"name": "player", "value": {"bind": "field.name"}}}}
            ]}], "foot": {"refusal": true, "items": []}
        }]})
    }

    /// The field `name` of [`lobby`] with the fields of `patch` over it.
    fn field(patch: Value) -> Value {
        let mut item = json!({"kind": "field", "id": "name"});
        for (name, value) in patch.as_object().unwrap() {
            item[name] = value.clone();
        }
        let mut menu = lobby();
        menu["screens"][0]["columns"][0]["items"][0] = item;
        menu
    }

    /// A `field` item reads its label, its default, its cap and its placeholder, and is written
    /// back as it read; an item without an id is `field<n>`, without a label, with an empty
    /// value, the cap and no placeholder. Every word it names is a key of the language files.
    #[test]
    fn a_text_field_reads_its_fields_and_writes_them_back() {
        let menu = parse(lobby()).unwrap();
        let screen = menu.screen(None).unwrap();
        let item = |id: &str| Menu::items(screen).find(|i| i.id == id).unwrap();
        assert_eq!(item("name").kind.name(), "field");
        assert!(!item("name").kind.is_list());
        assert_eq!(
            menu.to_json()["screens"][0]["columns"][0]["items"][0],
            json!({"kind": "field", "id": "name", "label": {"key": "lobby.name"},
                   "value": "Liese", "max_chars": 24,
                   "placeholder": {"key": "lobby.name_hint"}})
        );
        assert_eq!(item("field1").id, "field1");
        assert_eq!(
            menu.to_json()["screens"][0]["columns"][0]["items"][1],
            json!({"kind": "field", "id": "field1"})
        );
        assert_eq!(
            menu.keys(),
            BTreeSet::from([
                "lobby.host".to_string(),
                "lobby.name".to_string(),
                "lobby.name_hint".to_string(),
                "lobby.title".to_string(),
            ])
        );
        assert_eq!(parse(menu.to_json()).unwrap(), menu);
        // A label and a placeholder may be literal words too, as a button's may.
        let plain = field(json!({"label": "Name", "placeholder": "yours"}));
        assert_eq!(
            parse(plain).unwrap().to_json()["screens"][0]["columns"][0]["items"][0]["label"],
            json!("Name")
        );
    }

    /// Every field of a text field that is wrong is refused naming its path and what it takes:
    /// the cap (1 to [`MAX_FIELD_CHARS`], a whole number), the default (text, at most the cap,
    /// no control character) and a label that binds a character's.
    #[test]
    fn every_bad_field_of_a_text_field_is_named_with_its_path() {
        for (patch, path, expected) in [
            (json!({"max_chars": 0}), "items[0].max_chars", "1 to 64"),
            (json!({"max_chars": 65}), "items[0].max_chars", "1 to 64"),
            (
                json!({"max_chars": 2.5}),
                "items[0].max_chars",
                "a whole number from 1 to 64",
            ),
            (
                json!({"max_chars": "24"}),
                "items[0].max_chars",
                "a whole number from 1 to 64",
            ),
            (
                json!({"value": "x".repeat(65)}),
                "items[0].value",
                "at most 64",
            ),
            (
                json!({"value": "ab", "max_chars": 1}),
                "items[0].value",
                "at most 1",
            ),
            (
                json!({"value": "a\nb"}),
                "items[0].value",
                "control character",
            ),
            (json!({"value": 7}), "items[0].value", "must be text"),
            (
                json!({"label": {"key": "x", "args": {"a": {"bind": "stance"}}}}),
                "items[0].label.args.a",
                "a character's",
            ),
            (
                json!({"other": 1}),
                "items[0].other",
                "is not a field of a field",
            ),
        ] {
            let why = parse(field(patch.clone())).unwrap_err();
            assert!(
                why.contains(&format!("screens[0].columns[0].{path}")) && why.contains(expected),
                "{patch}: {why}"
            );
        }
        // A value at the cap, with a space and an emoji, is text.
        assert!(parse(field(json!({"value": "x".repeat(64)}))).is_ok());
        assert!(
            parse(field(
                json!({"value": "Lieselot van den Berghe \u{1F3F3}\u{FE0F}\u{200D}\u{1F308}"})
            ))
            .is_ok()
        );
    }

    /// The `type` and `focus` ops read their fields, round to the same parameters, and a bad
    /// one names the parameter: a value that is not text, empty of its item, over a control
    /// character (by its code); an item that is not a plain name.
    #[test]
    fn the_type_and_focus_ops_read_their_fields_and_a_bad_one_names_it() {
        let read = |v: Value| MenuOp::from_params(v.as_object().unwrap());
        assert_eq!(
            read(json!({"op": "type", "field": "name", "value": "Liese"}))
                .unwrap()
                .to_value(),
            json!({"op": "type", "field": "name", "value": "Liese"})
        );
        assert_eq!(
            read(json!({"op": "type", "field": "name", "value": ""}))
                .unwrap()
                .to_value(),
            json!({"op": "type", "field": "name", "value": ""})
        );
        assert_eq!(
            read(json!({"op": "focus", "field": "name"}))
                .unwrap()
                .to_value(),
            json!({"op": "focus", "field": "name"})
        );
        assert_eq!(
            read(json!({"op": "focus"})).unwrap().to_value(),
            json!({"op": "focus"})
        );
        assert_eq!(
            read(json!({"op": "focus", "field": null}))
                .unwrap()
                .to_value(),
            json!({"op": "focus"})
        );
        for (act, named) in [
            (json!({"op": "type", "field": "name"}), "`value`"),
            (json!({"op": "type", "value": "x"}), "`field`"),
            (
                json!({"op": "type", "field": "a b", "value": "x"}),
                "`field`",
            ),
            (json!({"op": "type", "field": 7, "value": "x"}), "`field`"),
            (
                json!({"op": "type", "field": "name", "value": 7}),
                "`value`",
            ),
            (
                json!({"op": "type", "field": "name", "value": "a\tb"}),
                "`value`",
            ),
            (
                json!({"op": "type", "field": "name", "value": "a\nb"}),
                "`value`",
            ),
            (
                json!({"op": "type", "field": "name", "value": "a\u{b}b"}),
                "`value`",
            ),
            (json!({"op": "focus", "field": "a b"}), "`field`"),
            (json!({"op": "focus", "field": 7}), "`field`"),
        ] {
            let why = read(act.clone()).unwrap_err();
            assert!(why.contains(named), "{act}: {why}");
        }
        // A control character is named by its code, and text of any script is text.
        let why = read(json!({"op": "type", "field": "name", "value": "a\u{b}b"})).unwrap_err();
        assert!(why.contains("U+000B"), "{why}");
        assert!(
            read(json!({"op": "type", "field": "name", "value": "Lieselot \u{1F3F3}"})).is_ok()
        );
        assert_eq!(MenuOp::OPS.len(), 25);
    }

    /// A `command` button's parameter that binds a text field (`{"bind": "field.<id>"}`) is
    /// checked when the menu is read: the field must be one of the screen's (its columns' or
    /// its foot's), and the error names the parameter, the field and the fields there are.
    #[test]
    fn a_command_button_that_binds_a_text_field_is_checked_against_its_screen() {
        assert!(parse(lobby()).is_ok(), "a field of the same screen");
        let with_bind = |bind: &str| {
            let mut menu = lobby();
            menu["screens"][0]["columns"][0]["items"][2]["act"]["params"]["value"] =
                json!({"bind": bind});
            menu
        };
        for (bind, named) in [
            ("field.nope", "its text fields are name, field1"),
            ("field.host", "its text fields are name, field1"),
            ("field.", "field.<item>"),
        ] {
            let why = parse(with_bind(bind)).unwrap_err();
            assert!(
                why.contains("screens[0].columns[0].items[2].act.params.value")
                    && why.contains(&format!("{bind:?}"))
                    && why.contains(named),
                "{bind}: {why}"
            );
        }
        // A button in the foot reads a column's field, and one in a column the foot's.
        let mut cross = lobby();
        cross["screens"][0]["foot"]["items"] = json!([
            {"kind": "field", "id": "seat", "value": "1"},
            {"kind": "button", "id": "go", "text": "Go",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "p", "value": {"bind": "field.name"}}}}
        ]);
        cross["screens"][0]["columns"][0]["items"][2]["act"]["params"]["value"] =
            json!({"bind": "field.seat"});
        assert!(parse(cross).is_ok());
        // Another screen is another screen: its field is not this one's.
        let mut other = lobby();
        let with_field = other["screens"][0].clone();
        other["screens"] = json!([
            {"id": "two", "title": "T", "columns": [{"items": [
                {"kind": "button", "id": "go", "text": "Go",
                 "act": {"op": "command", "command": "var.set",
                         "params": {"name": "p", "value": {"bind": "field.name"}}}}]}],
             "foot": {"refusal": false, "items": []}},
            with_field
        ]);
        let why = parse(other).unwrap_err();
        assert!(
            why.contains("screens[0].columns[0].items[0].act.params.value")
                && why.contains("the screen has no text field"),
            "{why}"
        );
        // A bind of another store is the command's to read, not the menu's to check.
        assert!(parse(with_bind("var.score")).is_ok());
        // The commands of a restart are checked as a button's own.
        let mut again = lobby();
        again["screens"][0]["columns"][0]["items"][2]["act"] = json!({"op": "restart", "then": [
            {"command": "var.set", "params": {"name": "p", "value": {"bind": "field.nope"}}}]});
        let why = parse(again).unwrap_err();
        assert!(
            why.contains("screens[0].columns[0].items[2].act.then[0].params.value"),
            "{why}"
        );
    }

    /// The view shows a text field as an element of kind `field`: its label as its words, its
    /// cap and its placeholder, and one row whose words are its value and whose click focuses
    /// it (`{op: "focus", item}`). What the session was given for the item stands in for the
    /// default, and the view's `focus` is the item the window's keys go to; `ui.state` answers
    /// both as JSON.
    #[test]
    fn the_view_shows_a_text_field_s_value_and_whether_it_is_focused() {
        let menu = parse(lobby()).unwrap();
        let screen = menu.screen(None).unwrap();
        let element = |view: &MenuView, id: &str| {
            view.element(id)
                .unwrap_or_else(|| panic!("no element {id}"))
                .clone()
        };
        let v = values();
        let view = menu.view(screen, &v, None, &pack_words());
        let name = element(&view, "name");
        assert!(matches!(name.kind, ElementKind::Field) && !name.is_list());
        assert_eq!(name.text, "Your name");
        assert_eq!(name.max_chars, Some(24));
        assert_eq!(name.placeholder.as_deref(), Some("type a name"));
        assert_eq!(name.act, None);
        assert_eq!(name.rows.len(), 1);
        assert_eq!(name.rows[0].id, "name");
        assert_eq!(name.rows[0].text, "Liese");
        assert_eq!(
            name.rows[0].act,
            Some(json!({"op": "focus", "field": "name"}))
        );
        let bare = element(&view, "field1");
        assert_eq!(bare.text, "");
        assert_eq!(bare.max_chars, Some(MAX_FIELD_CHARS));
        assert_eq!(bare.placeholder, None);
        assert_eq!(bare.rows[0].text, "");
        assert_eq!(view.focus, None);
        // What was typed stands in for the default (the label stays); the focus is the item.
        let mut v = v;
        v.fields.insert("name".into(), "Senne".into());
        v.fields.insert("gone".into(), "x".into());
        v.focus = Some("name".into());
        let view = menu.view(screen, &v, None, &pack_words());
        let name = element(&view, "name");
        assert_eq!(name.rows[0].text, "Senne");
        assert_eq!(name.text, "Your name");
        assert_eq!(element(&view, "field1").rows[0].text, "");
        assert_eq!(view.focus.as_deref(), Some("name"));
        // As `ui.state` answers it.
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(
            json["columns"][0][0],
            json!({
                "id": "name", "kind": "field", "text": "Your name",
                "rows": [{"id": "name", "text": "Senne", "keys": [], "chosen": false,
                           "act": {"op": "focus", "field": "name"}}],
                "max_rows": 64, "min_rows": 1, "max_chars": 24, "placeholder": "type a name",
                "setting": null, "bus": null, "heading": null, "value": null, "space": null,
                "act": null
            })
        );
        assert_eq!(json["focus"], json!("name"));
    }

    // ------------------------------------------------------------- styles (2026-12-22)

    fn parsed(text: serde_json::Value, file: &str) -> Arc<Menu> {
        Arc::new(Menu::parse(&text.to_string(), file).unwrap())
    }

    #[test]
    fn a_style_file_of_the_menus_folder_styles_the_menus_that_name_it_and_default_styles_the_rest()
    {
        let look = parsed(
            json!({"gamecraft_menu_style": 1, "id": "look", "text": "#ff0000", "accent": "#00ff00"}),
            "game/menus/look.json",
        );
        let default = parsed(
            json!({"gamecraft_menu_style": 1, "id": "default", "panel": "#101010", "accent": "#0000ff"}),
            "game/menus/default.json",
        );
        let own = parsed(
            json!({"gamecraft_menu": 1, "id": "own", "style": "look", "screens": [{
                "id": "a", "title": "A", "columns": [{"items": [{"kind": "text", "text": "x"}]}]
            }, {
                "id": "b", "title": "B", "style": {"accent": "#ffffff"},
                "columns": [{"items": [{"kind": "text", "text": "y"}]}]
            }]}),
            "game/menus/own.json",
        );
        let catalog = Catalog::of_packs(&[("game", &[look, default, own])]);
        // A style is no menu: it is not opened, listed among the menus nor named in errors.
        assert!(catalog.get("look").is_none());
        assert!(!catalog.ids().contains(&"look"));
        assert_eq!(catalog.style_ids(), ["look", "default"]);
        // The menu's own style over the default one.
        let a = catalog.style_of("own", Some("a"));
        assert_eq!(a.text, Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(
            a.accent,
            Some([0.0, 1.0, 0.0, 1.0]),
            "its own over the default"
        );
        assert_eq!(
            a.panel.map(|c| (c[0] * 255.0).round()),
            Some(16.0),
            "the default's"
        );
        // A screen's style over its menu's.
        let b = catalog.style_of("own", Some("b"));
        assert_eq!(b.accent, Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(b.text, Some([1.0, 0.0, 0.0, 1.0]));
        // The engine's menus take the default style.
        assert_eq!(
            catalog.style_of("pause", None).accent,
            Some([0.0, 0.0, 1.0, 1.0])
        );
        assert!(
            catalog.style_problems().is_empty(),
            "{:?}",
            catalog.style_problems()
        );
        // Without a default style the engine's menus keep the engine's look.
        assert!(Catalog::engine().style_of("pause", None).is_empty());
        // `menu.get` writes the style back as it was given.
        let own = catalog.get("own").unwrap();
        assert_eq!(own.menu.to_json()["style"], json!("look"));
    }

    /// The images of every style a screen can come to have, and of the scores' marks, by the
    /// files that name them; of a catalog that knows its packs' files, those that lack.
    #[test]
    fn the_images_of_the_styles_and_the_scores_are_listed_and_the_missing_ones_named() {
        let look = parsed(
            json!({"gamecraft_menu_style": 1, "id": "look", "panel_image": "ui/panel.png"}),
            "game/menus/look.json",
        );
        let own = parsed(
            json!({"gamecraft_menu": 1, "id": "own",
            "style": {"extends": "look", "backdrop_image": "ui/back.png"},
            "screens": [
                {"id": "a", "title": "A", "columns": [{"items": [
                    {"kind": "score", "id": "s", "of": 3, "lit": "ui/lit.png",
                     "dark": "ui/dark.png", "sides": [
                        {"name": "West", "color": [1, 0, 0], "bind": "var.w"}]}]}]},
                {"id": "b", "title": "B", "style": {"backdrop_image": "ui/b.png"},
                 "columns": [{"items": [{"kind": "text", "text": "y"}]}]}
            ]}),
            "game/menus/own.json",
        );
        let catalog = Catalog::of_packs(&[("game", &[look, own])]);
        let images = catalog.images();
        let paths: Vec<&str> = images.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "ui/b.png",
                "ui/back.png",
                "ui/dark.png",
                "ui/lit.png",
                "ui/panel.png"
            ]
        );
        assert_eq!(images["ui/panel.png"], ["game/menus/look.json"]);
        assert_eq!(images["ui/lit.png"], ["game/menus/own.json"]);
        assert!(
            catalog.missing_images("own").is_empty(),
            "not known: not said"
        );
        let have = ["ui/back.png", "ui/dark.png", "ui/lit.png"];
        let catalog = catalog.with_assets(have.map(String::from).into());
        let missing = catalog.missing_images("own").join("\n");
        assert!(
            missing.contains("`ui/b.png`") && missing.contains("`ui/panel.png`"),
            "{missing}"
        );
        assert!(!missing.contains("ui/back.png"), "{missing}");
        assert_eq!(catalog.problems.len(), 2, "{:?}", catalog.problems);
        assert!(catalog.missing_images("pause").is_empty());
    }

    #[test]
    fn a_style_named_but_missing_or_extending_in_a_ring_is_a_problem_never_a_refusal() {
        let a = parsed(
            json!({"gamecraft_menu_style": 1, "id": "a", "extends": "b", "text": "#ffffff"}),
            "game/menus/a.json",
        );
        let b = parsed(
            json!({"gamecraft_menu_style": 1, "id": "b", "extends": "a", "dim": "#808080"}),
            "game/menus/b.json",
        );
        let wrong = parsed(
            json!({"gamecraft_menu_style": 1, "id": "wrong", "text": "red", "panel_rect": [0, 0, 2, 1]}),
            "game/menus/wrong.json",
        );
        let menu = |id: &str, style: serde_json::Value| {
            parsed(
                json!({"gamecraft_menu": 1, "id": id, "style": style, "screens": [{
                    "title": "T", "columns": [{"items": [{"kind": "text", "text": "x"}]}]
                }]}),
                &format!("game/menus/{id}.json"),
            )
        };
        let catalog = Catalog::of_packs(&[(
            "game",
            &[
                a,
                b,
                wrong,
                menu("ring", json!("a")),
                menu("gone", json!("nope")),
                menu("bad", json!({"wobble": 1})),
            ],
        )]);
        assert_eq!(catalog.clone().linked().problems, Vec::<String>::new());
        let ring = catalog.style_of("ring", None);
        assert_eq!(ring.text, Some([1.0, 1.0, 1.0, 1.0]));
        assert!(ring.dim.is_some(), "the ring is followed as far as it goes");
        let all = catalog.style_problems().join("\n");
        for needle in [
            "game/menus/gone.json: style: no style \"nope\" in the menus folder (the styles are a, b, wrong)",
            "in a ring",
            "game/menus/wrong.json: text:",
            "game/menus/wrong.json: panel_rect:",
            "game/menus/bad.json: style.wobble: is not a field of a style",
        ] {
            assert!(all.contains(needle), "{needle} in\n{all}");
        }
        // A style file without an id cannot be found: that is the one refusal, naming the file.
        let e = Menu::parse(
            r##"{"gamecraft_menu_style": 1, "text": "#ffffff"}"##,
            "game/menus/x.json",
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("game/menus/x.json") && e.contains("id"), "{e}");
        // A mod's style of the id of a menu leaves the menu in place.
        let mut catalog = Catalog::engine();
        catalog.add_pack(
            "mod",
            &[parsed(
                json!({"gamecraft_menu_style": 1, "id": "pause"}),
                "mod/menus/pause.json",
            )],
        );
        assert!(catalog.get("pause").is_some());
        assert!(catalog.style("pause").is_some());
    }

    #[test]
    fn an_item_s_confirm_done_look_and_enabled_are_read_and_written_back() {
        let menu = parsed(
            json!({"gamecraft_menu": 1, "id": "m", "screens": [{
                "title": "T", "columns": [{"items": [
                    {"kind": "button", "id": "go", "text": "Go", "act": {"op": "quit"},
                     "confirm": {"text": "Sure?", "no": "Stay"}, "done": "Gone", "look": "danger",
                     "enabled": {"var": "ok", "op": "==", "value": 1}},
                    {"kind": "saves", "id": "saves", "confirm": {"text": "Load it?"}, "done": "Loaded"}
                ]}]
            }]}),
            "game/menus/m.json",
        );
        let item = &menu.screens[0].columns[0].items[0];
        assert!(item.confirm.is_some() && item.done.is_some() && item.enabled.is_some());
        assert_eq!(item.look.as_deref(), Some("danger"));
        let again = Menu::parse(
            &menu
                .to_json()
                .to_string()
                .replace("\"id\":\"m\"", "\"id\":\"m\",\"gamecraft_menu\":1"),
            "game/menus/m.json",
        );
        assert_eq!(again.map(|m| m.screens), Ok(menu.screens.clone()));
        let words = menu.keys();
        assert!(words.is_empty(), "literal words name no key: {words:?}");
        for (bad, field) in [
            (json!({"text": "x", "maybe": 1}), "confirm.maybe"),
            (json!({"yes": "x"}), "confirm.text"),
            (json!(3), "confirm"),
        ] {
            let text = json!({"gamecraft_menu": 1, "id": "m", "screens": [{"title": "T",
                "columns": [{"items": [{"kind": "button", "text": "Go", "act": {"op": "quit"}, "confirm": bad}]}]}]});
            let e = Menu::parse(&text.to_string(), "game/menus/m.json")
                .unwrap_err()
                .to_string();
            assert!(e.contains(&format!("items[0].{field}")), "{field}: {e}");
        }
    }

    #[test]
    fn the_selection_steps_over_the_rows_of_columns_round_and_across() {
        let t = |e: &str| Target {
            element: e.into(),
            row: 0,
        };
        let grid = vec![vec![t("a"), t("b"), t("c")], vec![t("x"), t("y")]];
        assert_eq!(Nav::Down.step(&grid, None), Some(t("a")), "the first row");
        assert_eq!(Nav::Down.step(&grid, Some(&t("c"))), Some(t("a")), "round");
        assert_eq!(Nav::Up.step(&grid, Some(&t("a"))), Some(t("c")));
        assert_eq!(
            Nav::Right.step(&grid, Some(&t("c"))),
            Some(t("y")),
            "the nearest in height"
        );
        assert_eq!(
            Nav::Right.step(&grid, Some(&t("y"))),
            Some(t("y")),
            "no column further"
        );
        assert_eq!(Nav::Left.step(&grid, Some(&t("x"))), Some(t("a")));
        assert_eq!(
            Nav::Next.step(&grid, Some(&t("c"))),
            Some(t("x")),
            "reading order"
        );
        assert_eq!(Nav::Prev.step(&grid, Some(&t("a"))), Some(t("y")), "round");
        assert_eq!(Nav::Down.step(&grid, Some(&t("gone"))), Some(t("a")));
        assert_eq!(Nav::Down.step(&[], None), None);
    }

    /// The fields of 2026-12-23 are written as they were read, and an image's are checked.
    #[test]
    fn tabs_help_and_images_are_written_as_they_were_read() {
        let file = json!({"gamecraft_menu": 1, "id": "options", "screens": [
            {"id": "a", "title": "A", "tab": "First", "help": "foot", "columns": [{"items": [
                {"kind": "choice", "id": "size", "setting": "text_size", "text": "Size",
                 "help": "How big"},
                {"kind": "image", "id": "map", "image": "ui/map.png", "height": 8.0}
            ]}]},
            {"id": "b", "title": "B", "help": {"column": 0}, "columns": [{"items": []}]}
        ], "tabs": ["b", "a"]});
        let menu = Menu::parse(&file.to_string(), "f.json").unwrap();
        assert_eq!(
            Menu::parse(&menu.to_json().to_string(), "f.json").unwrap(),
            menu
        );
        let written = menu.to_json();
        assert_eq!(written["tabs"], file["tabs"]);
        assert_eq!(written["screens"][0]["tab"], json!("First"));
        assert_eq!(written["screens"][1]["help"], json!({"column": 0}));
        for (value, says) in [
            (json!({"kind": "image"}), "image"),
            (
                json!({"kind": "image", "image": "../map.png"}),
                "is not an image path",
            ),
            (
                json!({"kind": "image", "image": "a.png", "height": 1e9}),
                "height",
            ),
            (
                json!({"kind": "image", "image": "a.png", "act": {}}),
                "is not a field",
            ),
        ] {
            let mut bad = file.clone();
            bad["screens"][0]["columns"][0]["items"][1] = value;
            let why = Menu::parse(&bad.to_string(), "f.json")
                .unwrap_err()
                .to_string();
            assert!(why.contains("f.json") && why.contains(says), "{why}");
        }
    }
}
