//! Loading screens as data (`docs/design/hud.md`, *Loading screens*): what the window shows
//! while a world opens, a save loads, a session is joined or the scene is built whole again,
//! as a pack file `loading/<id>.json` in the HUD's own vocabulary.
//!
//! A loading screen is a **background** (a colour, and an image drawn to cover the picture),
//! **tips** that take turns every `tip_s` seconds, and **widgets**: the HUD's widgets
//! (`text`, `bar`, `icon`, ...; `docs/design/hud.md`, *A profile file*) with their anchors,
//! offsets, sizes, colours, roles, conditions and words by key, bound to the loading's values
//! by name ([`BINDINGS`]: `loading.fraction`, `loading.stage`, `loading.count`, ...). So a
//! game places its bar, its title and its count wherever it likes, as it places its HUD.
//!
//! The engine ships one screen of its own, `default` ([`builtin`], `loading_default.json`),
//! read as a pack's file is read: it is the example of the format. A pack's
//! `loading/default.json` replaces it, and a pack may give others by id
//! (`view.render {loading: {screen}}` draws any of them). A file that cannot be read is a
//! sentence naming the file and the field, and the screen it would have been falls back to
//! the engine's ([`Catalog::add_pack`]): a loading screen never fails a project.
//!
//! **What loading is** ([`Progress`]) is a stage ([`Stage`]), how much of it is done out of
//! how much, a fraction of the whole that only moves forward ([`Tracker`]), the time since it
//! began, and a sentence when it failed. It is the window's, never the world's: not in the
//! state hash or the journal. Pure: no files, no clock, no pixels.

use crate::ProjectError;
use crate::hud::{self, BindKind, Color, Profile, Shown, ViewKind, Where, Words};
use crate::locale::Translate;
use crate::paths::is_plain_name;
use gamecraft_world::format::Format;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Where a pack keeps its loading screens.
pub const LOADING_DIR: &str = "loading";
/// The key of a loading screen file's version.
pub const LOADING_KEY: &str = "gamecraft_loading";
/// The version of the loading screen format this crate reads.
pub const LOADING_VERSION: u32 = 1;
/// The loading screen format: its version key and the version this engine reads.
pub const LOADING_FORMAT: Format = Format {
    kind: "a loading screen",
    key: LOADING_KEY,
    current: LOADING_VERSION,
    steps: &[],
};
/// The id of the screen the window shows: the engine's, or a pack's of the same id.
pub const DEFAULT_ID: &str = "default";
/// Largest loading screen file, bytes.
pub const MAX_LOADING_BYTES: usize = 64 * 1024;
/// Most loading screen files one pack gives.
pub const MAX_SCREENS: usize = 8;
/// Most tips one screen has.
pub const MAX_TIPS: usize = 32;
/// The fewest and the most seconds a tip shows before the next.
pub const MIN_TIP_S: f64 = 1.0;
pub const MAX_TIP_S: f64 = 120.0;
/// How long a tip shows when the file does not say.
pub const DEFAULT_TIP_S: f64 = 6.0;
/// The background colour when the file does not say: a dark grey.
pub const DEFAULT_BACKGROUND: Color = [0.055, 0.06, 0.07, 1.0];
/// The prefix of a loading screen's bindings.
pub const BINDING_PREFIX: &str = "loading.";

/// The values a loading screen's widgets bind to, by name, with their kinds
/// (`docs/design/hud.md`, *Loading screens*). Outside a loading screen they read `null`, so a
/// HUD widget bound to one is never drawn.
pub const BINDINGS: &[(&str, BindKind)] = &[
    // The game's title, as the window's title bar has it.
    ("loading.title", BindKind::Text),
    // The stage in words of the language in use ("Generating plants").
    ("loading.stage", BindKind::Text),
    // The stage's id (`plants`), for a widget's `when` or an icon's image by value.
    ("loading.stage_id", BindKind::Text),
    // How much of the stage is done, and out of how much (0 when the stage is not counted).
    ("loading.done", BindKind::Number),
    ("loading.total", BindKind::Number),
    // "212 / 560": `null` for a stage that is not counted.
    ("loading.count", BindKind::Text),
    // The whole loading's share done, 0 to 1, never moving back; and as a percentage.
    ("loading.fraction", BindKind::Number),
    ("loading.percent", BindKind::Number),
    // Seconds since loading began.
    ("loading.elapsed_s", BindKind::Number),
    // The tip showing now, in the language in use; `null` without tips.
    ("loading.tip", BindKind::Text),
    // Whether loading failed, and why (`null` while it has not).
    ("loading.failed", BindKind::Bool),
    ("loading.error", BindKind::Text),
    // How this screen can be left, as the names of the key and of the pad's button that do it
    // (`Escape`, `Escape / Pad B`); `null` while it cannot be (an opening, a start).
    ("loading.leave", BindKind::Text),
];

/// The kind of the loading binding `name`, `None` for another name.
pub fn binding_kind(name: &str) -> Option<BindKind> {
    BINDINGS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, kind)| *kind)
}

/// The engine's own loading screen, as the file it ships gives it.
const BUILTIN_TEXT: &str = include_str!("loading_default.json");

/// The path of the loading screen file of `id` inside a pack: `loading/<id>.json`.
pub fn loading_path(id: &str) -> String {
    format!("{LOADING_DIR}/{id}.json")
}

// ------------------------------------------------------------------------- the stages

/// What loading is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// The game's project being read: what its world is made of.
    Project,
    /// The connection to a session being made.
    Connect,
    /// The session's world being received.
    Snapshot,
    /// The game being started: what its triggers do at the start.
    Start,
    /// The world's files being read: its models and images.
    Files,
    /// The models being uploaded.
    Models,
    /// The ground being built.
    Ground,
    /// The far levels being planned: every plant's farthest level made.
    Plan,
    /// The plants being generated.
    Plants,
    /// The scene being built from what the stages before made.
    Scene,
    /// The graphics driver compiling the pipelines the world is drawn with.
    Pipelines,
    /// Loading is over.
    Done,
}

impl Stage {
    /// Every stage, in the order loading goes through them.
    pub const ALL: [Stage; 12] = [
        Stage::Project,
        Stage::Connect,
        Stage::Snapshot,
        Stage::Start,
        Stage::Files,
        Stage::Models,
        Stage::Ground,
        Stage::Plan,
        Stage::Plants,
        Stage::Scene,
        Stage::Pipelines,
        Stage::Done,
    ];

    /// The stage as a command and a file name it.
    pub fn id(self) -> &'static str {
        match self {
            Stage::Project => "project",
            Stage::Connect => "connect",
            Stage::Snapshot => "snapshot",
            Stage::Start => "start",
            Stage::Files => "files",
            Stage::Models => "models",
            Stage::Ground => "ground",
            Stage::Plan => "plan",
            Stage::Plants => "plants",
            Stage::Scene => "scene",
            Stage::Pipelines => "pipelines",
            Stage::Done => "done",
        }
    }

    /// The stage an id names.
    pub fn parse(id: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.id() == id)
    }

    /// The key of its words in the language files (`loading.stage.plants`).
    pub fn key(self) -> String {
        format!("loading.stage.{}", self.id())
    }

    /// How much of the whole loading the stage weighs: the plan and the plants are the dear
    /// ones of a world with many plants (`docs/design/hud.md`, *Loading screens*).
    pub fn weight(self) -> f64 {
        match self {
            Stage::Project => 0.3,
            Stage::Connect => 0.05,
            Stage::Snapshot => 0.1,
            Stage::Start => 0.3,
            Stage::Files => 0.1,
            Stage::Models => 0.05,
            Stage::Ground => 0.05,
            Stage::Plan => 0.3,
            Stage::Plants => 0.3,
            Stage::Scene => 0.3,
            Stage::Pipelines => 0.3,
            Stage::Done => 0.0,
        }
    }
}

/// What loading is doing and how far it is: the window's, read by `view.loading`.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// The stage.
    pub stage: Stage,
    /// How much of it is done.
    pub done: u64,
    /// Out of how much; 0 for a stage that is not counted.
    pub total: u64,
    /// The whole loading's share done, 0 to 1, never moving back.
    pub fraction: f64,
    /// Milliseconds since loading began.
    pub elapsed_ms: f64,
    /// Why loading failed, a sentence; `None` while it has not.
    pub error: Option<String>,
    /// How this screen can be left: the names of the key and of the pad's button that are
    /// Back on it (`Escape`, `Escape / Pad B`), in the language in use; `None` while the
    /// screen cannot be left (an opening, a start), and on a failure, whose button says so.
    pub leaving: Option<String>,
}

impl Default for Progress {
    fn default() -> Self {
        Progress {
            stage: Stage::Done,
            done: 0,
            total: 0,
            fraction: 1.0,
            elapsed_ms: 0.0,
            error: None,
            leaving: None,
        }
    }
}

impl Progress {
    /// The progress as `view.loading` answers it, with whether loading is going on.
    pub fn to_json(&self, loading: bool) -> Value {
        json!({
            "loading": loading,
            "stage": self.stage.id(),
            "done": self.done,
            "total": self.total,
            "fraction": self.fraction,
            "elapsed_ms": self.elapsed_ms,
            "error": self.error,
            "leave": self.leaving,
        })
    }

    /// "212 / 560", `None` for a stage that is not counted.
    pub fn count(&self) -> Option<String> {
        (self.total > 0).then(|| format!("{} / {}", self.done.min(self.total), self.total))
    }
}

/// Keeps a loading's [`Progress`]: the stages it goes through, each weighed
/// ([`Stage::weight`]), and a fraction that only moves forward, whatever order the stages
/// are said in and however their totals change. No clock: the time is said with each report.
#[derive(Clone, Debug)]
pub struct Tracker {
    /// The stages this loading goes through, in order.
    stages: Vec<Stage>,
    /// Where the bar began ([`Tracker::beginning_at`]).
    base: f64,
    progress: Progress,
}

impl Tracker {
    /// A loading through `stages` (in [`Stage::ALL`]'s order, each once; [`Stage::Done`] is
    /// left out), at its start.
    pub fn new(stages: &[Stage]) -> Tracker {
        let mut list: Vec<Stage> = stages
            .iter()
            .copied()
            .filter(|s| *s != Stage::Done)
            .collect();
        list.sort();
        list.dedup();
        let first = list.first().copied().unwrap_or(Stage::Done);
        Tracker {
            stages: list,
            base: 0.0,
            progress: Progress {
                stage: first,
                done: 0,
                total: 0,
                fraction: 0.0,
                elapsed_ms: 0.0,
                error: None,
                leaving: None,
            },
        }
    }

    /// The bar begins at `fraction` (0 to 1): what came before this loading filled it so far
    /// (a page fetches its files before there is a window), and the stages fill the rest.
    pub fn beginning_at(mut self, fraction: f64) -> Tracker {
        self.base = finite_or(fraction, 0.0).min(1.0);
        self.progress.fraction = self.base;
        self
    }

    /// The stages it goes through.
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// The loading turns out not to go through `stage`: the others take its share of the bar.
    /// Nothing for a stage it was reported at, and for one behind it.
    pub fn leave_out(&mut self, stage: Stage) {
        let at = self.progress.stage;
        let begun = self.progress.total > 0 || self.progress.fraction > self.base;
        if stage < at || (stage == at && begun) {
            return;
        }
        self.stages.retain(|s| *s != stage);
        if stage == at {
            self.progress.stage = self.stages.first().copied().unwrap_or(Stage::Done);
        }
    }

    /// The loading is at `stage`, `done` of `total` (`total` 0: not counted), `elapsed_ms`
    /// after it began. A stage it did not plan for is added in its place. The fraction is the
    /// stages before's weight and this one's share of its own, and never less than it was.
    pub fn report(&mut self, stage: Stage, done: u64, total: u64, elapsed_ms: f64) {
        if self.progress.error.is_some() {
            self.progress.elapsed_ms = finite_or(elapsed_ms, self.progress.elapsed_ms);
            return;
        }
        if stage != Stage::Done && !self.stages.contains(&stage) {
            self.stages.push(stage);
            self.stages.sort();
        }
        let whole: f64 = self.stages.iter().map(|s| s.weight()).sum();
        let before: f64 = self
            .stages
            .iter()
            .filter(|s| **s < stage)
            .map(|s| s.weight())
            .sum();
        let share = if total == 0 {
            0.0
        } else {
            (done.min(total) as f64) / (total as f64)
        };
        let fraction = if stage == Stage::Done {
            1.0
        } else if whole > 0.0 {
            ((before + stage.weight() * share) / whole).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fraction = self.base + (1.0 - self.base) * finite_or(fraction, 0.0);
        self.progress.stage = stage;
        self.progress.done = done.min(total.max(done));
        self.progress.total = total;
        self.progress.fraction = self.progress.fraction.max(fraction);
        self.progress.elapsed_ms = finite_or(elapsed_ms, self.progress.elapsed_ms);
    }

    /// Loading is over: the fraction is 1.
    pub fn finish(&mut self, elapsed_ms: f64) {
        self.report(Stage::Done, 0, 0, elapsed_ms);
    }

    /// Loading failed, for the reason `why` (a sentence): it stays where it was.
    pub fn fail(&mut self, why: &str, elapsed_ms: f64) {
        if self.progress.error.is_none() {
            self.progress.error = Some(why.to_string());
        }
        self.progress.elapsed_ms = finite_or(elapsed_ms, self.progress.elapsed_ms);
    }

    /// Where loading is.
    pub fn progress(&self) -> &Progress {
        &self.progress
    }
}

fn finite_or(value: f64, or: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        or
    }
}

// ------------------------------------------------------------------------- the file

/// What is drawn behind a loading screen's widgets.
#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    /// The colour under everything.
    pub color: Color,
    /// An image inside the pack's `assets/`, drawn to cover the whole picture (cut at the
    /// sides or at the top and bottom, never stretched); `None` for the colour alone.
    pub image: Option<String>,
}

/// A loading screen: a background, tips and the HUD's widgets bound to the loading's values.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingScreen {
    /// Its id: the file's name.
    pub id: String,
    /// What is drawn behind the widgets.
    pub background: Background,
    /// The tips, each shown `tip_s` seconds in turn.
    pub tips: Vec<Words>,
    /// How long each tip shows, seconds.
    pub tip_s: f64,
    /// The widgets, read as a HUD profile's (the profile's id is the screen's).
    pub widgets: Arc<Profile>,
}

impl LoadingScreen {
    /// Reads and checks a loading screen file (`file` names it in errors): its version, its
    /// `id`, its `background`, its `tips` and every widget, as a HUD profile's are read. An
    /// error names the file and the field (`widgets[2].anchor`), with the valid values.
    pub fn parse(text: &str, file: &str) -> Result<LoadingScreen, ProjectError> {
        let at = Where { file };
        if text.len() > MAX_LOADING_BYTES {
            return Err(at.fail(
                "the file",
                format!(
                    "is {} bytes; a loading screen is at most {MAX_LOADING_BYTES}",
                    text.len()
                ),
            ));
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| {
            ProjectError::in_file(
                file,
                format!("not valid JSON: {e}; a loading screen is an object"),
            )
        })?;
        let Value::Object(map) = &mut value else {
            return Err(ProjectError::in_file(
                file,
                "a loading screen is an object: {\"gamecraft_loading\": 1, \"id\": ..., \
                 \"widgets\": [...]}",
            ));
        };
        LOADING_FORMAT
            .read(map)
            .map_err(|e| ProjectError::in_file(file, e))?;
        const FIELDS: [&str; 6] = [LOADING_KEY, "id", "background", "tips", "tip_s", "widgets"];
        if let Some(unknown) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(at.fail(
                unknown,
                "is not a field of a loading screen; the fields are gamecraft_loading, id, \
                 background, tips, tip_s and widgets",
            ));
        }
        let id = match map.get("id") {
            Some(v) => hud::text_of(&at, "id", v)?.to_string(),
            None => return Err(at.fail("id", "is missing; give the loading screen an id")),
        };
        if !is_plain_name(&id) {
            return Err(at.fail(
                "id",
                format!("{id:?} is not a plain name: 1 to 64 ASCII letters, digits, `-` and `_`"),
            ));
        }
        let background = match map.get("background") {
            None => Background {
                color: DEFAULT_BACKGROUND,
                image: None,
            },
            Some(Value::Object(b)) => background(&at, b)?,
            Some(other) => {
                return Err(at.fail(
                    "background",
                    format!(
                        "must be {{\"color\": [r, g, b], \"image\": \"ui/loading.png\"}}, got {}",
                        hud::shown(other)
                    ),
                ));
            }
        };
        let tips = match map.get("tips") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                if items.len() > MAX_TIPS {
                    return Err(at.fail(
                        "tips",
                        format!(
                            "lists {} tips; a loading screen has at most {MAX_TIPS}",
                            items.len()
                        ),
                    ));
                }
                items
                    .iter()
                    .enumerate()
                    .map(|(i, tip)| Words::parse(&at, &format!("tips[{i}]"), tip))
                    .collect::<Result<Vec<_>, _>>()?
            }
            Some(other) => {
                return Err(at.fail(
                    "tips",
                    format!(
                        "must be a list of words, each text or {{\"key\": ...}}, got {}",
                        hud::shown(other)
                    ),
                ));
            }
        };
        let tip_s = match map.get("tip_s") {
            None => DEFAULT_TIP_S,
            Some(v) => hud::number(&at, "tip_s", v, MIN_TIP_S, MAX_TIP_S)?,
        };
        let widgets = match map.get("widgets") {
            Some(w) => w.clone(),
            None => return Err(at.fail("widgets", "is missing; give the list of widgets")),
        };
        // The widgets are a HUD profile's: the same reader, the same errors.
        let profile_text = json!({
            hud::HUD_KEY: hud::HUD_VERSION,
            "id": id,
            "widgets": widgets,
        })
        .to_string();
        let widgets = Profile::parse(&profile_text, file)?;
        Ok(LoadingScreen {
            id,
            background,
            tips,
            tip_s,
            widgets: Arc::new(widgets),
        })
    }

    /// Every image the screen draws, its background's and its widgets', each once.
    pub fn images(&self) -> Vec<String> {
        let mut out: BTreeSet<String> = self
            .widgets
            .images()
            .into_iter()
            .map(str::to_string)
            .collect();
        out.extend(self.background.image.clone());
        out.into_iter().collect()
    }

    /// Every key of the language files the screen names: its widgets', its tips' and the
    /// stages'.
    pub fn keys(&self) -> BTreeSet<String> {
        let mut out = self.widgets.keys();
        for tip in &self.tips {
            if let Some(key) = tip.key() {
                out.insert(key.to_string());
            }
        }
        for stage in Stage::ALL {
            out.insert(stage.key());
        }
        out.insert(BACK_KEY.to_string());
        out
    }

    /// Whether this is the engine's own screen, as it ships it: read from the same file,
    /// tips and all. A pack's screen with the engine's id is another.
    pub fn is_builtin(&self) -> bool {
        *self == *builtin()
    }

    /// The tip showing `elapsed_ms` after loading began, in the language `texts` gives:
    /// each in turn for `tip_s` seconds; `None` without tips, and `None` while the screen
    /// says how it can be left ([`Progress::leaving`]) when it is the engine's own: its
    /// tips speak of the game ("Escape opens the pause menu."), which is not true behind a
    /// join's screen, and two lines of one key read wrong. A pack's own tips stay.
    pub fn tip_at(&self, elapsed_ms: f64, texts: &dyn Translate, leaving: bool) -> Option<String> {
        if self.tips.is_empty() || (leaving && self.is_builtin()) {
            return None;
        }
        let elapsed_s = if elapsed_ms.is_finite() {
            elapsed_ms.max(0.0) / 1000.0
        } else {
            0.0
        };
        let turn = (elapsed_s / self.tip_s.max(MIN_TIP_S)).floor();
        let index = if turn.is_finite() && turn >= 0.0 {
            (turn as u64 % self.tips.len() as u64) as usize
        } else {
            0
        };
        let tip = self.tips.get(index)?;
        Some(tip.resolve(&Value::Null, &|_| Value::Null, texts))
    }

    /// What the screen's widgets show for `progress` under the title `title`, in the
    /// language `texts` gives: one [`Shown`] per widget, as a HUD profile's are worked out.
    pub fn shown(&self, progress: &Progress, title: &str, texts: &dyn Translate) -> Vec<Shown> {
        let values = values(self, progress, title, texts);
        let lookup = |name: &str| values.get(name).cloned().unwrap_or(Value::Null);
        hud::evaluate(
            &self.widgets,
            ViewKind::First,
            &lookup,
            &|_| None,
            texts,
            &[],
        )
    }
}

/// The key of the words of the button that leaves a failed loading.
pub const BACK_KEY: &str = "loading.back";

/// The key of the words of the button that closes the window when its game cannot be opened.
pub const CLOSE_KEY: &str = "loading.close";

/// The values of the loading bindings for `progress` under `title`.
pub fn values(
    screen: &LoadingScreen,
    progress: &Progress,
    title: &str,
    texts: &dyn Translate,
) -> Map<String, Value> {
    let mut out = Map::new();
    let failed = progress.error.is_some();
    out.insert("loading.title".into(), json!(title));
    out.insert(
        "loading.stage".into(),
        json!(texts.text(&progress.stage.key(), &[])),
    );
    out.insert("loading.stage_id".into(), json!(progress.stage.id()));
    out.insert("loading.done".into(), json!(progress.done));
    out.insert("loading.total".into(), json!(progress.total));
    out.insert(
        "loading.count".into(),
        progress.count().map_or(Value::Null, Value::from),
    );
    let fraction = if progress.fraction.is_finite() {
        progress.fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    out.insert("loading.fraction".into(), json!(fraction));
    out.insert("loading.percent".into(), json!((fraction * 100.0).floor()));
    let elapsed_s = if progress.elapsed_ms.is_finite() {
        progress.elapsed_ms.max(0.0) / 1000.0
    } else {
        0.0
    };
    out.insert("loading.elapsed_s".into(), json!(elapsed_s));
    out.insert(
        "loading.tip".into(),
        screen
            .tip_at(progress.elapsed_ms, texts, progress.leaving.is_some())
            .map_or(Value::Null, Value::from),
    );
    out.insert("loading.failed".into(), json!(failed));
    out.insert(
        "loading.error".into(),
        progress.error.clone().map_or(Value::Null, Value::from),
    );
    out.insert(
        "loading.leave".into(),
        progress.leaving.clone().map_or(Value::Null, Value::from),
    );
    out
}

fn background(at: &Where<'_>, map: &Map<String, Value>) -> Result<Background, ProjectError> {
    if let Some(unknown) = map
        .keys()
        .find(|k| !["color", "image"].contains(&k.as_str()))
    {
        return Err(at.fail(
            &format!("background.{unknown}"),
            "is not a field of a background; the fields are color and image",
        ));
    }
    let color = match map.get("color") {
        Some(v) => hud::color(at, "background.color", v)?,
        None => DEFAULT_BACKGROUND,
    };
    let image = match map.get("image") {
        Some(v) => Some(hud::image_path(at, "background.image", v)?),
        None => None,
    };
    Ok(Background { color, image })
}

/// The engine's own loading screen, `default`, read from the file it ships.
pub fn builtin() -> Arc<LoadingScreen> {
    static BUILTIN: std::sync::OnceLock<Arc<LoadingScreen>> = std::sync::OnceLock::new();
    BUILTIN.get_or_init(builtin_from_file).clone()
}

/// [`builtin`], read once: the file is the engine's and a test reads it.
fn builtin_from_file() -> Arc<LoadingScreen> {
    match LoadingScreen::parse(BUILTIN_TEXT, "the engine's default loading screen") {
        Ok(screen) => Arc::new(screen),
        // Were it ever broken, a plain screen with no widgets is shown rather than none.
        Err(_) => Arc::new(LoadingScreen {
            id: DEFAULT_ID.to_string(),
            background: Background {
                color: DEFAULT_BACKGROUND,
                image: None,
            },
            tips: Vec::new(),
            tip_s: DEFAULT_TIP_S,
            widgets: Arc::new(Profile {
                id: DEFAULT_ID.to_string(),
                name: Words::Literal(DEFAULT_ID.to_string()),
                inventory_rounds: false,
                widgets: Vec::new(),
            }),
        }),
    }
}

/// The text of the engine's own loading screen file: the example of the format.
pub fn builtin_text() -> &'static str {
    BUILTIN_TEXT
}

// ------------------------------------------------------------------------- the catalog

/// The loading screens of the packs under the engine's own, by id: a later pack's replaces
/// an earlier one's and the engine's. A file that could not be read is a sentence of
/// [`Catalog::problems`] and is left out, so the screen of its id is the one before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalog {
    /// The screens with the pack that gave each (`None`: the engine's own), in order.
    pub screens: Vec<(Arc<LoadingScreen>, Option<String>)>,
    /// The sentences of the files that could not be read.
    pub problems: Vec<String>,
}

impl Default for Catalog {
    fn default() -> Self {
        Catalog::engine()
    }
}

impl Catalog {
    /// The engine's own screen alone.
    pub fn engine() -> Catalog {
        Catalog {
            screens: vec![(builtin(), None)],
            problems: Vec::new(),
        }
    }

    /// Reads a pack's loading screen files, `(path, text)` with paths inside the pack
    /// (`loading/<id>.json`), and puts each over the screen of its id. A file that cannot be
    /// read, or whose id is not its file's name, is a problem naming the file and the field,
    /// and the screen before stays.
    pub fn add_pack(&mut self, pack: &str, files: &[(String, String)]) {
        let mut taken = 0_usize;
        for (path, text) in files {
            let file = format!("{pack}/{path}");
            let Some(id) = path
                .strip_prefix(&format!("{LOADING_DIR}/"))
                .and_then(|rest| rest.strip_suffix(".json"))
                .filter(|id| is_plain_name(id))
            else {
                self.problems.push(format!(
                    "{file}: is not a loading screen file; it is loading/<id>.json, the id 1 to \
                     64 ASCII letters, digits, `-` and `_`; the engine's screen is shown"
                ));
                continue;
            };
            if taken >= MAX_SCREENS {
                self.problems.push(format!(
                    "{file}: a pack gives at most {MAX_SCREENS} loading screens; this one is \
                     left out"
                ));
                continue;
            }
            match LoadingScreen::parse(text, &file) {
                Ok(screen) if screen.id == id => {
                    taken += 1;
                    self.screens.retain(|(s, _)| s.id != id);
                    self.screens
                        .push((Arc::new(screen), Some(pack.to_string())));
                }
                Ok(screen) => self.problems.push(format!(
                    "{file}: id: {:?} is not the file's name; a loading screen's id is its \
                     file's ({id:?}); the screen before is shown",
                    screen.id
                )),
                Err(e) => self.problems.push(format!(
                    "{e}; the {} loading screen is shown instead",
                    if id == DEFAULT_ID {
                        "engine's"
                    } else {
                        "default"
                    }
                )),
            }
        }
    }

    /// The files among a pack's `files` that [`Self::add_pack`] takes a screen from.
    pub(crate) fn readable(files: &[(String, String)]) -> Vec<&(String, String)> {
        let read = |file: &&(String, String)| {
            let mut one = Catalog::default();
            one.add_pack("", std::slice::from_ref(*file));
            one.problems.is_empty()
        };
        files.iter().filter(read).take(MAX_SCREENS).collect()
    }

    /// The screen of `id`, or the default one when there is none of that id
    /// ([`Catalog::chosen`] says which).
    pub fn get(&self, id: &str) -> Option<&Arc<LoadingScreen>> {
        self.screens
            .iter()
            .rev()
            .find(|(s, _)| s.id == id)
            .map(|(s, _)| s)
    }

    /// The screen of `id` (`None`: the default), falling back to the default one and then
    /// to the engine's own.
    pub fn chosen(&self, id: Option<&str>) -> Arc<LoadingScreen> {
        id.and_then(|id| self.get(id))
            .or_else(|| self.get(DEFAULT_ID))
            .cloned()
            .unwrap_or_else(builtin)
    }

    /// The ids of the screens, each once, in order.
    pub fn ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (s, _) in &self.screens {
            if !out.contains(&s.id) {
                out.push(s.id.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Catalog as Langs;

    fn texts(lang: &str) -> (Langs, String) {
        (Langs::engine(), lang.to_string())
    }

    fn tr(t: &(Langs, String)) -> (&Langs, String) {
        (&t.0, t.1.clone())
    }

    #[test]
    fn a_bar_goes_on_from_what_came_before() {
        let mut t = Tracker::new(&[Stage::Files, Stage::Plants, Stage::Scene]).beginning_at(0.5);
        assert_eq!(t.progress().fraction, 0.5);
        t.leave_out(Stage::Files);
        t.report(Stage::Plants, 0, 10, 0.0);
        assert_eq!(
            t.progress().fraction,
            0.5,
            "it neither jumps nor begins again"
        );
        t.report(Stage::Plants, 5, 10, 0.0);
        let half = t.progress().fraction;
        assert!(half > 0.5 && half < 1.0, "{half}");
        t.finish(0.0);
        assert_eq!(t.progress().fraction, 1.0);
        let odd = Tracker::new(&[Stage::Scene]).beginning_at(f64::NAN);
        assert_eq!(odd.progress().fraction, 0.0);
    }

    #[test]
    fn the_engines_screen_is_read_as_a_packs_file_is() {
        let screen = LoadingScreen::parse(builtin_text(), "default.json");
        let screen = match screen {
            Ok(s) => s,
            Err(e) => panic!("the engine's loading screen does not read: {e}"),
        };
        assert_eq!(screen.id, DEFAULT_ID);
        assert!(!screen.widgets.widgets.is_empty());
        assert!(!screen.tips.is_empty());
        // Every key it names is in both languages the engine ships.
        let langs = Langs::engine();
        for key in screen.keys() {
            for lang in ["en", "nl-BE"] {
                let said = (&langs, lang.to_string()).text(&key, &[]);
                assert_ne!(said, key, "{key} has no {lang} words");
            }
        }
    }

    #[test]
    fn the_fraction_only_moves_forward_and_reaches_one() {
        let mut t = Tracker::new(&[Stage::Files, Stage::Plan, Stage::Plants, Stage::Scene]);
        let mut last = t.progress().fraction;
        assert_eq!(last, 0.0);
        let mut check = |t: &Tracker| {
            let f = t.progress().fraction;
            assert!(f >= last, "{f} after {last}");
            assert!((0.0..=1.0).contains(&f));
            last = f;
        };
        t.report(Stage::Files, 3, 10, 1.0);
        check(&t);
        // A total that grows does not move it back.
        t.report(Stage::Files, 3, 100, 2.0);
        check(&t);
        for i in 0..=560 {
            t.report(Stage::Plan, i, 560, 3.0);
            check(&t);
        }
        // A stage said out of order does not move it back.
        t.report(Stage::Files, 0, 1, 4.0);
        check(&t);
        for i in 0..=560 {
            t.report(Stage::Plants, i, 560, 5.0);
            check(&t);
        }
        t.report(Stage::Scene, 0, 0, 6.0);
        check(&t);
        t.finish(7.0);
        check(&t);
        assert_eq!(t.progress().fraction, 1.0);
        assert_eq!(t.progress().stage, Stage::Done);
    }

    #[test]
    fn a_stage_left_out_gives_its_share_to_the_others() {
        let mut t = Tracker::new(&[Stage::Files, Stage::Plan, Stage::Plants, Stage::Scene]);
        t.report(Stage::Files, 1, 2, 1.0);
        let before = t.progress().fraction;
        // The stage it is at stays, one ahead goes.
        t.leave_out(Stage::Files);
        t.leave_out(Stage::Plan);
        assert_eq!(t.stages(), [Stage::Files, Stage::Plants, Stage::Scene]);
        t.report(Stage::Plants, 0, 10, 2.0);
        let begun = t.progress().fraction;
        let share = |s: Stage| s.weight();
        let whole = share(Stage::Files) + share(Stage::Plants) + share(Stage::Scene);
        assert!(begun >= before);
        assert!(
            (begun - share(Stage::Files) / whole).abs() < 1e-12,
            "{begun}"
        );
        // A loading that did not begin yet starts at the next one.
        let mut t = Tracker::new(&[Stage::Plan, Stage::Plants, Stage::Scene]);
        t.leave_out(Stage::Plan);
        assert_eq!(t.progress().stage, Stage::Plants);
    }

    #[test]
    fn hostile_numbers_keep_the_fraction_finite() {
        let mut t = Tracker::new(&[]);
        t.report(Stage::Plants, u64::MAX, 3, f64::NAN);
        t.report(Stage::Plants, 5, 0, f64::INFINITY);
        let p = t.progress();
        assert!(p.fraction.is_finite() && (0.0..=1.0).contains(&p.fraction));
        assert!(p.elapsed_ms.is_finite());
        t.fail("The world could not be read.", -1.0);
        t.report(Stage::Scene, 1, 1, 9.0);
        assert_eq!(
            t.progress().stage,
            Stage::Plants,
            "a failed loading stays put"
        );
        assert!(t.progress().error.is_some());
    }

    #[test]
    fn the_widgets_read_the_loading_values_by_name() {
        let screen = builtin();
        let mut t = Tracker::new(&[Stage::Plants]);
        t.report(Stage::Plants, 212, 560, 1500.0);
        let langs = texts("nl-BE");
        let shown = screen.shown(t.progress(), "Spoilbank", &tr(&langs));
        let texts_drawn: Vec<String> = shown
            .iter()
            .filter(|s| s.drawn)
            .filter_map(|s| s.text.clone())
            .collect();
        assert!(
            texts_drawn.iter().any(|t| t == "Spoilbank"),
            "{texts_drawn:?}"
        );
        assert!(
            texts_drawn.iter().any(|t| t == "212 / 560"),
            "{texts_drawn:?}"
        );
        assert!(
            texts_drawn.iter().any(|t| t == "Planten genereren"),
            "{texts_drawn:?}"
        );
        let bar = shown.iter().find(|s| s.kind == "bar" && s.drawn);
        let Some(bar) = bar else {
            panic!("the default screen draws its bar");
        };
        let fill = bar.strength.unwrap_or(-1.0);
        assert!((fill - t.progress().fraction).abs() < 1e-9, "{fill}");
    }

    #[test]
    fn a_packs_screen_replaces_the_engines_and_a_bad_one_falls_back_with_a_sentence() {
        let mine = r#"{"gamecraft_loading": 1, "id": "default",
            "background": {"color": [0.2, 0.1, 0.0], "image": "ui/loading.png"},
            "tips": ["Dig where the soil is soft."], "tip_s": 3,
            "widgets": [{"kind": "bar", "bind": "loading.fraction", "anchor": "bottom",
                         "offset": [0, -0.05], "size": 0.01, "length": 1.6}]}"#;
        let mut catalog = Catalog::engine();
        catalog.add_pack("spoilbank", &[("loading/default.json".into(), mine.into())]);
        assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
        let chosen = catalog.chosen(None);
        assert_eq!(chosen.background.image.as_deref(), Some("ui/loading.png"));
        assert_eq!(chosen.images(), vec!["ui/loading.png".to_string()]);

        // A bad anchor: a sentence naming the file, the widget and the field; the engine's
        // screen stays.
        let bad = r#"{"gamecraft_loading": 1, "id": "default",
            "widgets": [{"kind": "bar", "bind": "loading.fraction", "anchor": "upstairs"}]}"#;
        let mut catalog = Catalog::engine();
        catalog.add_pack("mine", &[("loading/default.json".into(), bad.into())]);
        let problem = catalog.problems.first().cloned().unwrap_or_default();
        assert!(problem.contains("mine/loading/default.json"), "{problem}");
        assert!(problem.contains("widgets[0].anchor"), "{problem}");
        assert!(
            problem.contains("engine's loading screen is shown"),
            "{problem}"
        );
        assert_eq!(*catalog.chosen(None), *builtin());

        // A binding that is no binding, a background that is no object, broken JSON, a
        // name that is not the id: each a sentence, none a panic.
        for (text, field) in [
            (
                r#"{"gamecraft_loading": 1, "id": "default", "widgets": [{"kind": "text", "bind": "loading.nope"}]}"#,
                "widgets[0].bind",
            ),
            (
                r#"{"gamecraft_loading": 1, "id": "default", "background": 3, "widgets": []}"#,
                "background",
            ),
            (
                r#"{"gamecraft_loading": 1, "id": "default", "tip_s": 0, "widgets": []}"#,
                "tip_s",
            ),
            (
                r#"{"gamecraft_loading": 1, "id": "other", "widgets": []}"#,
                "id",
            ),
            ("{", "not valid JSON"),
        ] {
            let mut catalog = Catalog::engine();
            catalog.add_pack("p", &[("loading/default.json".into(), text.into())]);
            let problem = catalog.problems.first().cloned().unwrap_or_default();
            assert!(problem.contains(field), "{field}: {problem}");
            assert_eq!(*catalog.chosen(None), *builtin());
        }
    }

    #[test]
    fn tips_take_turns() {
        let text = r#"{"gamecraft_loading": 1, "id": "t", "tips": ["one", "two"], "tip_s": 2,
                       "widgets": [{"kind": "text", "bind": "loading.tip"}]}"#;
        let screen = match LoadingScreen::parse(text, "t.json") {
            Ok(s) => s,
            Err(e) => panic!("{e}"),
        };
        let langs = texts("en");
        let t = tr(&langs);
        assert_eq!(screen.tip_at(0.0, &t, false).as_deref(), Some("one"));
        assert_eq!(screen.tip_at(2500.0, &t, false).as_deref(), Some("two"));
        assert_eq!(screen.tip_at(4100.0, &t, false).as_deref(), Some("one"));
        assert_eq!(screen.tip_at(f64::NAN, &t, false).as_deref(), Some("one"));
        // A pack's own tips stay while its screen says how to leave.
        assert_eq!(screen.tip_at(0.0, &t, true).as_deref(), Some("one"));
    }

    #[test]
    fn the_engines_own_screen_shows_no_tip_while_it_says_how_to_leave_it() {
        // The engine's tips speak of the game ("Escape opens the pause menu."), which is not
        // true behind a join's screen, and under the line "Escape / Pad B leaves this
        // screen." two lines of one key read wrong (review of 2026-12-27).
        let langs = texts("en");
        let t = tr(&langs);
        let screen = builtin();
        assert!(screen.is_builtin());
        assert!(!screen.tips.is_empty(), "the engine's screen has tips");
        assert!(
            screen.tip_at(0.0, &t, false).is_some(),
            "as ever while loading"
        );
        assert_eq!(
            screen.tip_at(0.0, &t, true),
            None,
            "none while the screen says how to leave"
        );
        // A screen with the engine's id and its own tips is a pack's: its tips stay.
        let mut file: Value = serde_json::from_str(BUILTIN_TEXT).unwrap();
        file["tips"] = json!(["A pack's own tip."]);
        let pack = LoadingScreen::parse(&file.to_string(), "loading/default.json").unwrap();
        assert_eq!(pack.id, DEFAULT_ID);
        assert!(!pack.is_builtin());
        assert_eq!(
            pack.tip_at(0.0, &t, true).as_deref(),
            Some("A pack's own tip.")
        );
    }
}
