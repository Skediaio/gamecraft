//! How a world is seen when it is played in a window ([`View`]): the view a window starts in,
//! whether the third person may be chosen, whether the first person draws a crosshair, how
//! wide the player's camera sees, whether the game master's mode may be entered, and whether
//! the game is played in turns (the simulation steps for a move, an input record with a
//! control on, never by the clock; `docs/design/turns.md`). A game rule of the document, like the environment: a
//! realism-first game starts in the first person and forbids the third, a sandbox turns the
//! game master on, a board game steps on its input, and a mod changes it with the keys of its
//! `world.json`.
//!
//! The world may also supply a camera recipe for the window and pictures.
//! Pictures with an explicit position and target use the request's field of view.

use crate::error::Ctx;
use crate::limits::{VIEW_FOV_MAX_DEG, VIEW_FOV_MIN_DEG};
use crate::{WorldCamera, WorldError};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::fmt;

/// The fields of a `view` object, as a file spells them.
const KEYS: [&str; 8] = [
    "start",
    "third_person",
    "crosshair",
    "game_master",
    "hud_profiles",
    "fov_y_deg",
    "camera",
    "turn_based",
];
/// What a wrong `view` object is told the keys are.
const KEY_NAMES: &str = "`start`, `third_person`, `crosshair`, `game_master`, `hud_profiles`, \
`fov_y_deg`, `camera` and `turn_based`";
/// Longest excerpt of a wrong value quoted in an error, in characters.
const MAX_EXCERPT_CHARS: usize = 40;

/// The vertical field of view of the player's camera when a world sets none, degrees: what
/// every window showed before a world could say otherwise.
pub const VIEW_FOV_DEFAULT_DEG: f64 = 70.0;

/// Which camera follows a character: from its own eyes, or from behind and above it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    /// From the character's eyes.
    FirstPerson,
    /// Behind and above the character.
    #[default]
    ThirdPerson,
}

impl ViewMode {
    /// The other view.
    pub fn toggled(self) -> ViewMode {
        match self {
            ViewMode::FirstPerson => ViewMode::ThirdPerson,
            ViewMode::ThirdPerson => ViewMode::FirstPerson,
        }
    }

    /// The view as a file spells it (`first_person`, `third_person`); `None` for any other
    /// text.
    pub fn from_name(name: &str) -> Option<ViewMode> {
        match name {
            "first_person" => Some(ViewMode::FirstPerson),
            "third_person" => Some(ViewMode::ThirdPerson),
            _ => None,
        }
    }

    /// The view as a command line spells it: `first` or `third`, also `first_person` and
    /// `third_person` (as a file does), spaces around ignored; `None` for any other text.
    pub fn parse(text: &str) -> Option<ViewMode> {
        match text.trim() {
            "first" => Some(ViewMode::FirstPerson),
            "third" => Some(ViewMode::ThirdPerson),
            other => ViewMode::from_name(other),
        }
    }

    /// `first_person` or `third_person`: the view as a file spells it.
    pub fn name(self) -> &'static str {
        match self {
            ViewMode::FirstPerson => "first_person",
            ViewMode::ThirdPerson => "third_person",
        }
    }

    /// `first` or `third`: the view as a command line spells it at its shortest.
    pub fn short_name(self) -> &'static str {
        match self {
            ViewMode::FirstPerson => "first",
            ViewMode::ThirdPerson => "third",
        }
    }
}

/// `first person` or `third person`, as a sentence says it.
impl fmt::Display for ViewMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ViewMode::FirstPerson => "first person",
            ViewMode::ThirdPerson => "third person",
        })
    }
}

/// How a world is seen when it is played in a window. Every field has a default (see
/// [`Default`]) and a file writes only what is not the default, so a world that says nothing
/// about it keeps its text and its hash. Read through [`View::read`], whose errors name the
/// field.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    /// The view a window starts in, and starts in again when it restarts. Default: the third
    /// person, as every window started before a world could say otherwise.
    #[serde(skip_serializing_if = "start_is_default")]
    pub start: ViewMode,
    /// Whether a player may choose the third person (F1, `--view third`). Default true. A
    /// world that forbids it starts in the first person.
    #[serde(skip_serializing_if = "is_true")]
    pub third_person: bool,
    /// Whether the first person draws a crosshair. Default true.
    #[serde(skip_serializing_if = "is_true")]
    pub crosshair: bool,
    /// Whether the window has the game master's mode (`gamecraft-gm`): a key then switches
    /// between playing and directing the world with a free camera. An extension a game turns
    /// on; default false, so a world that says nothing about it shows no game master at all
    /// (`docs/decisions.md`, 2026-11-30).
    #[serde(skip_serializing_if = "is_false")]
    pub game_master: bool,
    /// The HUD profiles a window may choose among (ids; `docs/design/hud.md`): a server that
    /// forces realism lists one. Default none: every profile of the packs. The choice itself is
    /// the window's, outside the document, the hash and the journal.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hud_profiles: Vec<String>,
    /// The vertical field of view of the player's camera in a window, degrees, 30 to 120: the
    /// base the aim and the focus narrow (`docs/design/held-weapon.md`). Default
    /// [`VIEW_FOV_DEFAULT_DEG`]. A world camera recipe can supply its own perspective field
    /// of view.
    #[serde(skip_serializing_if = "is_default_fov")]
    pub fov_y_deg: f64,
    /// Camera recipe for the world. The usual player camera and framing apply when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<WorldCamera>,
    /// Whether the game is played in turns (since 2026-12-06; `docs/design/turns.md`). While
    /// playing, the simulation advances a tick only for a move (an input record sent with a
    /// control on; a key let go is none), never by the clock: a window steps when the player
    /// presses, `sim.step` gives one tick at the most and only for a move, and the session
    /// remembers each turn for `sim.undo`. Default false: a world that says nothing about it
    /// steps 60 ticks a second, as every world did before.
    #[serde(skip_serializing_if = "is_false")]
    pub turn_based: bool,
}

/// Most profiles `view.hud_profiles` lists.
pub const MAX_HUD_PROFILES: usize = 16;

/// Whether `id` can name a HUD profile: 1 to 64 ASCII letters, digits, `-` and `_`.
pub fn is_hud_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether `start` is the default starting view, which no file writes.
fn start_is_default(start: &ViewMode) -> bool {
    *start == ViewMode::ThirdPerson
}

/// Whether `value` is `true`, the default of the two switches, which no file writes.
fn is_true(value: &bool) -> bool {
    *value
}

/// Whether `value` is `false`, the default of the game master switch and of turn-based play,
/// which no file writes.
fn is_false(value: &bool) -> bool {
    !*value
}

/// Whether `fov` is the default field of view, which no file writes (by bits, so a value that
/// is not a number is not taken for it).
fn is_default_fov(fov: &f64) -> bool {
    fov.to_bits() == VIEW_FOV_DEFAULT_DEG.to_bits()
}

impl Default for View {
    fn default() -> View {
        View {
            start: ViewMode::ThirdPerson,
            third_person: true,
            crosshair: true,
            game_master: false,
            hud_profiles: Vec::new(),
            fov_y_deg: VIEW_FOV_DEFAULT_DEG,
            camera: None,
            turn_based: false,
        }
    }
}

/// Read as a file gives it: every key left out is the default; a wrong value is refused by
/// [`View::read`], naming the field.
impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<View, D::Error> {
        let value = Value::deserialize(deserializer)?;
        View::read(&value).map_err(serde::de::Error::custom)
    }
}

impl View {
    /// The default view, starting in `start`.
    pub fn starting(start: ViewMode) -> View {
        View {
            start,
            ..View::default()
        }
    }

    /// Whether a window may show `mode`: the first person always, the third person only
    /// where it is not forbidden.
    pub fn allows(&self, mode: ViewMode) -> bool {
        mode == ViewMode::FirstPerson || self.third_person
    }

    /// Whether this is the default view, which no file writes.
    pub fn is_default(&self) -> bool {
        *self == View::default()
    }

    /// The view of a `view` object as a file or a command gives it: an object whose keys are
    /// `start`, `third_person`, `crosshair`, `game_master`, `hud_profiles`, `fov_y_deg`,
    /// `camera` and `turn_based`, each left out being the default. A key that is
    /// `null` counts as left out too: that is how a project's `world.json` removes a key a pack
    /// it is layered over set (a JSON merge patch). The rule of [`View::validate`] is not
    /// checked here. The error names the field and what is allowed.
    pub fn read(value: &Value) -> Result<View, String> {
        Self::read_with_camera(value, WorldCamera::read)
    }

    /// Check the keys and types of the view in an individual project layer. Validate
    /// camera field combinations after merging the layers into a complete document.
    pub fn validate_patch(value: &Value) -> Result<(), String> {
        Self::read_with_camera(value, WorldCamera::read_fields).map(drop)
    }

    fn read_with_camera(
        value: &Value,
        read_camera: fn(&Value) -> Result<WorldCamera, String>,
    ) -> Result<View, String> {
        // What a merge patch removes is not there.
        let given = |key: &str| object_get(value, key).filter(|v| !v.is_null());
        let excerpt = |v: &Value| {
            let text = v.to_string();
            if text.chars().count() > MAX_EXCERPT_CHARS {
                format!(
                    "{}...",
                    text.chars().take(MAX_EXCERPT_CHARS).collect::<String>()
                )
            } else {
                text
            }
        };
        let Value::Object(object) = value else {
            return Err(format!(
                "it must be an object with the keys {KEY_NAMES}, got {}",
                excerpt(value)
            ));
        };
        if let Some(unknown) = object.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!(
                "unknown field `{unknown}`; the keys are {KEY_NAMES}"
            ));
        }
        let mut view = View::default();
        if let Some(start) = given("start") {
            let name = start.as_str().ok_or_else(|| {
                format!(
                    "view.start must be a string, `first_person` or `third_person`, got {}",
                    excerpt(start)
                )
            })?;
            view.start = ViewMode::from_name(name).ok_or_else(|| {
                format!(
                    "view.start must be `first_person` or `third_person`, got {}",
                    excerpt(start)
                )
            })?;
        }
        for (key, slot) in [
            ("third_person", &mut view.third_person),
            ("crosshair", &mut view.crosshair),
            ("game_master", &mut view.game_master),
            ("turn_based", &mut view.turn_based),
        ] {
            if let Some(value) = given(key) {
                *slot = value.as_bool().ok_or_else(|| {
                    format!(
                        "view.{key} must be `true` or `false`, got {}",
                        excerpt(value)
                    )
                })?;
            }
        }
        if let Some(list) = given("hud_profiles") {
            let items = list.as_array().ok_or_else(|| {
                format!(
                    "view.hud_profiles must be a list of profile ids, got {}",
                    excerpt(list)
                )
            })?;
            if items.len() > MAX_HUD_PROFILES {
                return Err(format!(
                    "view.hud_profiles lists {} profiles; at most {MAX_HUD_PROFILES}",
                    items.len()
                ));
            }
            for item in items {
                let id = item
                    .as_str()
                    .filter(|id| is_hud_profile_id(id))
                    .ok_or_else(|| {
                        format!(
                            "view.hud_profiles holds {}; each is a profile id: 1 to 64 ASCII \
                         letters, digits, `-` and `_`",
                            excerpt(item)
                        )
                    })?;
                if !view.hud_profiles.iter().any(|known| known == id) {
                    view.hud_profiles.push(id.to_string());
                }
            }
        }
        if let Some(fov) = given("fov_y_deg") {
            let degrees = fov.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                format!(
                    "view.fov_y_deg must be a number from {VIEW_FOV_MIN_DEG} to {VIEW_FOV_MAX_DEG} \
                     degrees, got {}",
                    excerpt(fov)
                )
            })?;
            if !(VIEW_FOV_MIN_DEG..=VIEW_FOV_MAX_DEG).contains(&degrees) {
                return Err(format!(
                    "view.fov_y_deg is {degrees}; it must be from {VIEW_FOV_MIN_DEG} to \
                     {VIEW_FOV_MAX_DEG} degrees"
                ));
            }
            view.fov_y_deg = degrees;
        }
        view.camera = given("camera").map(read_camera).transpose()?;
        Ok(view)
    }

    /// Checks the starting view rule, field of view and any stored camera recipe.
    pub fn validate(&self) -> Result<(), WorldError> {
        if !self.allows(self.start) {
            return Err(Ctx::WORLD.invalid(
                "view.start",
                self.start,
                "it must be `first_person` while `view.third_person` is false; allow the \
                 third person, or start in the first",
            ));
        }
        Ctx::WORLD.range(
            "view.fov_y_deg",
            self.fov_y_deg,
            VIEW_FOV_MIN_DEG,
            VIEW_FOV_MAX_DEG,
            " degrees",
        )?;
        if let Some(camera) = &self.camera {
            camera.validate()?;
        }
        Ok(())
    }

    /// Whether the view leaves the field of view at its default, which no file writes and no
    /// answer needs to show.
    pub fn fov_is_default(&self) -> bool {
        is_default_fov(&self.fov_y_deg)
    }
}

/// The value of `key` in an object, `None` when `value` is no object or lacks the key.
fn object_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}
