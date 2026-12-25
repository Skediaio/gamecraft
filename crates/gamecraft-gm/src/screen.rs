//! The game master's screen (`docs/design/game-master-ui.md`, §1 *The screen's layout* and §6
//! *Feedback*): the top strip, the chips, the journal line, the take-back chips and the left
//! panels (the inspector and the world panel as plain rows, the keys panel), laid out in shares
//! of the picture as a [`PanelFrame`] the renderer paints (`gamecraft_render::panel`). The mode
//! keeps the look and never a rule: a chip sends the command its key sends, the journal line is
//! the journal's own last entry, and nothing enters [`KEEP_CLEAR`], the middle of the picture
//! the world keeps.
//!
//! Every word is a key of the language in use (`gm.*` in the engine's language files, and the
//! actions' own `action.*`), read through the session's texts; every colour is the renderer's,
//! a role or the chrome of the palette. Every text is measured with the fonts that draw it
//! ([`EguiMeasure`], the renderer's context as the window hands it over, [`Gm::set_measure`];
//! the engine's own before that), the same in the layout and in the painter, so what is drawn
//! stays in what was laid out, nothing is cut where it can wrap, and a click, a test and a
//! picture agree.

use crate::controls::{Command, KeyCaps, actions};
use crate::panels::{Editing, Press};
use crate::place::Edit;
use crate::{Ctx, Gm, PANEL_REFRESH_S};
use gamecraft_project::locale::Translate;
use gamecraft_render::inventory::Area;
use gamecraft_render::menu::{EguiMeasure, Measure};
use gamecraft_render::panel::{self, PanelFrame, PanelRow, PanelRowKind};
use gamecraft_world::World;
use serde_json::{Value, json};

/// The middle of the picture no panel enters: the central half of the width and the central
/// 60 % of the height, as `[x, y, width, height]` in shares of the picture.
pub const KEEP_CLEAR: [f64; 4] = [0.25, 0.2, 0.5, 0.6];

/// The capital heights as shares of the frame's height: the strips and the chips, the panels;
/// and the least, in pixels, that a short frame raises them to.
const STRIP_CAPS: f64 = 0.018;
const PANEL_CAPS: f64 = 0.022;
/// The least, in pixels, as the renderer's panels keep it too: nothing of a panel is drawn
/// under it.
pub const MIN_CAPS_PX: f64 = panel::MIN_CAPS_PX as f64;

/// The top strip: its height in capitals, and where its middle and its right segments start,
/// as shares of the width.
const STRIP_ROW: f64 = 2.4;
const SEGMENT_MIDDLE_X: f64 = 0.27;
const SEGMENT_RIGHT_X: f64 = 0.6;

/// The bottom band: its three rows (the journal line, the chips, the take-back chips), a row
/// in capitals, the padding above and below and around a chip, and the gap between chips, all
/// in capitals of the strips.
const BAND_ROWS: f64 = 3.0;
const BAND_ROW: f64 = 2.0;
const BAND_PAD: f64 = 0.5;
const CHIP_PAD: f64 = 0.35;
const CHIP_GAP: f64 = 0.5;

/// The left panels: where they start, at the left edge, and that they end where [`KEEP_CLEAR`]
/// begins, under the top strip and over the bottom band, at most this tall (a share of the
/// height); a row, the title's band and the padding at the sides, in capitals, as the
/// catalog's are.
const LEFT_X: f64 = 0.012;
const PANEL_MAX_H: f64 = 0.86;
/// A line of a control row: [`panel::CONTROL_LINE`] capitals (a row is as many lines as its
/// control needs).
const CONTROL_LINE: f64 = panel::CONTROL_LINE as f64;
/// The keys panel's rows and the foot line of a panel: [`panel::WRAP_LINE`] capitals a
/// line, denser than a control's, so the mode's twenty-odd actions fit at 540 lines with
/// their words whole.
const KEY_ROW: f64 = panel::WRAP_LINE as f64;
const ROW_PAD: f64 = 0.7;
/// A breath between the head of the left panel, its rows and its foot line, in capitals; and
/// how many lines the foot is given.
const BREATH: f64 = 0.6;
const FOOT_LINES: usize = panel::FOOT_LINES;
/// The lines of the foot line the rows of the left panel leave room for: one. A longer foot
/// (a refusal, a text twice as tall) takes the room the last row left under itself, up to
/// [`FOOT_LINES`], and is cut on its last line when that is not enough (the journal line says
/// a refusal whole too).
const FOOT_RESERVED: f64 = 1.0;
/// Most rows the keys panel lists: the game master's group has a few over twenty.
const MAX_KEY_ROWS: usize = 64;

/// How long the journal line stays, seconds, and over how many it fades; a refusal stays
/// until the next command.
pub const JOURNAL_S: f64 = 4.0;
pub const JOURNAL_FADE_S: f64 = 0.5;

/// The mode's own asks, journaled as every command is: they change nothing, so the journal
/// line passes over them to the last command that did.
const ASKS: [&str; 3] = ["gm.overview", "gm.characters", "prefab.list"];

/// The journal line as it stands: what the screen shows at the bottom centre.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalLine {
    /// The tick of the entry; 0 for a refusal, which was not journaled.
    pub tick: u64,
    /// The command; empty for a refusal.
    pub command: String,
    /// What it was, a sentence in the language in use; for a refusal, why it was refused.
    pub text: String,
    /// Whether it is a refusal.
    pub warning: bool,
    /// The mode's clock when it came, seconds.
    pub at_s: f64,
}

impl JournalLine {
    /// `T4120 · gm.order · `, the tick and the command; nothing for a refusal.
    pub fn head(&self) -> String {
        if self.command.is_empty() {
            String::new()
        } else {
            format!("T{} · {} · ", self.tick, self.command)
        }
    }

    /// The whole line as text, for the console and the page's corner.
    pub fn line(&self) -> String {
        format!("{}{}", self.head(), self.text)
    }

    /// How opaque it is at `now_s`: whole until it begins to go [`JOURNAL_FADE_S`] before
    /// [`JOURNAL_S`] is up, then fading to nothing; a refusal stays whole.
    pub fn alpha(&self, now_s: f64) -> f32 {
        if self.warning {
            return 1.0;
        }
        let left = JOURNAL_S - (now_s - self.at_s);
        ((left / JOURNAL_FADE_S).clamp(0.0, 1.0)) as f32
    }
}

/// What the mode keeps for the screen between its layouts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Screen {
    /// The key caps as the host binds the mode's actions; empty, the mode's own layer.
    pub(crate) keys: KeyCaps,
    /// The player's text size (0 or not a number: 1).
    pub(crate) scale: f64,
    /// Whether the window is paused.
    pub(crate) paused: bool,
    /// Whether the keys panel is open.
    pub(crate) help: bool,
    /// The journal line.
    pub(crate) journal: Option<JournalLine>,
    /// The first eight signs of the state hash, read once a second.
    pub(crate) hash: Option<String>,
    pub(crate) hash_at_s: Option<f64>,
    /// The first row of the left panel that is shown, when its rows do not all fit.
    pub(crate) scroll: usize,
    /// The panel and the keys panel as they were last laid out: another one starts at its
    /// first row and lets a field go.
    pub(crate) panel_seen: Option<(crate::Panel, bool)>,
    /// What the left button holds on a control, from its press to its release.
    pub(crate) press: Option<Press>,
    /// The field being typed into.
    pub(crate) editing: Option<Editing>,
    /// The fonts the panel's words are measured with: the renderer's context as the window
    /// hands it over ([`Gm::set_measure`]), the engine's own until then.
    pub(crate) measure: EguiMeasure,
}

/// The left panel before it is placed: its title, its rows (their ids, not their places), the
/// typed rows they show, the height of each row's slot, and its measures.
pub(crate) struct Unplaced {
    pub(crate) title: String,
    pub(crate) rows: Vec<PanelRow>,
    pub(crate) typed: Vec<crate::attributes::Row>,
    pub(crate) heights: Vec<f64>,
    pub(crate) caps: f64,
    pub(crate) pad: f64,
    pub(crate) x: f64,
    pub(crate) width: f64,
    pub(crate) inner: f32,
    /// The segments of its head, and how tall it is.
    pub(crate) head: Vec<panel::HeadSegment>,
    pub(crate) head_h: f64,
    /// How tall its foot line is (the keys panel has none).
    pub(crate) foot_h: f64,
}

/// Takes from every label the prefix they all start with when it names a group
/// (`Game master: `): in a panel of that group's actions the words alone say more, and wrap.
pub(crate) fn without_shared_prefix(labels: &mut [String]) {
    if labels.len() < 2 {
        return;
    }
    let Some(first) = labels.first().cloned() else {
        return;
    };
    let mut shared = first;
    for label in labels.get(1..).unwrap_or(&[]) {
        shared = shared
            .chars()
            .zip(label.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a)
            .collect();
    }
    if let Some(at) = shared.rfind(": ").map(|at| at + 2) {
        for label in labels.iter_mut() {
            label.replace_range(..at, "");
        }
    }
}

/// How many rows fit from `from` within `max_h` (one at least), and how tall they are
/// together.
pub(crate) fn fit(heights: &[f64], from: usize, max_h: f64) -> (usize, f64) {
    let mut height = 0.0;
    let mut count = 0;
    for h in heights.iter().skip(from) {
        if count > 0 && height + h > max_h {
            break;
        }
        height += h;
        count += 1;
    }
    (count, height)
}

/// A chip before it is placed: a key cap, a verb, what a click sends.
struct Chip {
    /// Its id in the frame: the action's, or `mouse.<what>` for one that says what a button
    /// does.
    id: String,
    /// The key cap; empty for none.
    key: String,
    /// The verb.
    verb: String,
    /// Whether a click is its command (the dispatch reads the id).
    click: bool,
}

fn foot_whole(m: &dyn Measure, text: &str, width: f32, caps: f32, most: usize) -> (String, usize) {
    let mut kept = String::new();
    let mut lines = 0;
    for clause in sentences(text) {
        let next = format!("{kept}{clause}");
        let needed = panel::wrap_lines(m, next.trim_end(), width, caps, usize::MAX).len();
        if needed > most {
            break;
        }
        kept = next;
        lines = needed;
    }
    (kept.trim_end().to_owned(), lines)
}

fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut at = 0usize;
    while let Some(rest) = text.get(at..) {
        let Some(c) = rest.chars().next() else {
            break;
        };
        let end = at + c.len_utf8();
        let after = text.get(end..).unwrap_or("");
        let stops = matches!(c, '.' | '!' | '?' | ';')
            && after.chars().next().is_none_or(char::is_whitespace);
        if stops {
            let space: usize = after
                .chars()
                .take_while(|c| c.is_whitespace())
                .map(char::len_utf8)
                .sum();
            if let Some(clause) = text.get(start..end + space) {
                out.push(clause);
            }
            start = end + space;
            at = start;
        } else {
            at = end;
        }
    }
    if let Some(last) = text.get(start..).filter(|last| !last.is_empty()) {
        out.push(last);
    }
    out
}

/// [`KEEP_CLEAR`] in pixels of a picture of `size`.
pub fn keep_clear(size: [f64; 2]) -> Area {
    let [x, y, w, h] = KEEP_CLEAR;
    Area {
        x: (size[0] * x) as f32,
        y: (size[1] * y) as f32,
        w: (size[0] * w) as f32,
        h: (size[1] * h) as f32,
    }
}

/// Whether the two rectangles share a pixel.
fn meet(a: &Area, b: &Area) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// The capital height of a text: `share` of the picture's height, times the player's text
/// size, and never under [`MIN_CAPS_PX`].
fn caps(height: f64, share: f64, scale: f64) -> f64 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (height * share * scale).max(MIN_CAPS_PX)
}

/// The width a chip is given: what the painter needs for its key, its verb and its note
/// ([`panel::chip_w`]), as the font draws them, and a breath round it, so no verb is cut.
fn chip_width(m: &dyn Measure, key: &str, verb: &str, detail: &str, caps: f64) -> f64 {
    f64::from(panel::chip_w(m, key, verb, detail, caps as f32)) + CHIP_PAD * 2.0 * caps
}

/// The bottom band's place in the picture, in pixels: its width and height, where it starts
/// (to the right of the catalog while that is shown), its top, and its capitals.
struct Band {
    w: f64,
    h: f64,
    x0: f64,
    y: f64,
    caps: f64,
}

/// What a command that places an entity again names it: a prefab's own name, or the
/// entity's.
fn named_again(command: &str, params: &Value, world: &World) -> Option<String> {
    if command == "prefab.spawn" {
        params
            .get("prefab")
            .and_then(Value::as_str)
            .and_then(|id| world.prefabs.iter().find(|p| p.id == id))
            .map(|p| p.name.clone())
    } else {
        params
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.trim().is_empty())
            .map(str::to_string)
    }
}

/// What the redo chip says: the redo stack keeps the reverse of the edit it brings back
/// (the undo of a placing is a removal), and the chip says it as it was first done.
fn again_said(edit: &Edit, world: &World, texts: &dyn Translate) -> String {
    match edit {
        Edit::Removed { again, .. } => match again.as_slice() {
            [(command, params)] => {
                let named = named_again(command, params, world);
                named.map_or_else(
                    || texts.text("gm.edit.placed", &[("count", json!(1))]),
                    |name| texts.text("gm.edit.named_placed", &[("name", json!(name))]),
                )
            }
            many => texts.text("gm.edit.placed", &[("count", json!(many.len()))]),
        },
        other => edit_said(other, world, texts),
    }
}

/// What an edit was, as the take-back chips say it.
fn edit_said(edit: &Edit, world: &World, texts: &dyn Translate) -> String {
    let count = |ids: &[gamecraft_world::EntityId]| json!(ids.len());
    let name = |id: gamecraft_world::EntityId| match world.entity(id) {
        Some(entity) if !entity.name.trim().is_empty() => json!(entity.name),
        _ => json!(format!("entity {}", id.0)),
    };
    match edit {
        Edit::Placed { ids } => match ids.as_slice() {
            [one] => texts.text("gm.edit.named_placed", &[("name", name(*one))]),
            _ => texts.text("gm.edit.placed", &[("count", count(ids))]),
        },
        Edit::Removed { ids, again } => match (ids.as_slice(), again.as_slice()) {
            // One removed: its name while it stands, else the name it is given again.
            ([one], _) => {
                let named = world
                    .entity(*one)
                    .filter(|e| !e.name.trim().is_empty())
                    .map(|e| e.name.clone())
                    .or_else(|| {
                        again
                            .first()
                            .and_then(|(command, params)| named_again(command, params, world))
                    });
                named.map_or_else(
                    || texts.text("gm.edit.removed", &[("count", json!(1))]),
                    |name| texts.text("gm.edit.named_removed", &[("name", json!(name))]),
                )
            }
            _ => texts.text("gm.edit.removed", &[("count", count(ids))]),
        },
        Edit::Posed { from, .. } => texts.text("gm.edit.posed", &[("count", json!(from.len()))]),
    }
}

/// What a journaled command was, as a sentence in the language in use: the tick and the
/// command are the journal's own, this says what they did. A command it does not know, or a
/// parameter it cannot read, says nothing (the head alone says it).
pub fn journal_sentence(command: &str, params: &Value, texts: &dyn Translate) -> String {
    let arg = |name: &str| params.get(name).cloned();
    let said = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
    let len = |v: Option<Value>| v.and_then(|v| v.as_array().map(|a| json!(a.len())));
    let count = || len(arg("entity")).unwrap_or(Value::Null);
    let point = |v: Option<Value>| -> Option<(Value, Value)> {
        let v = v?;
        let x = v.get(0).and_then(Value::as_f64)?;
        let z = v.get(1).and_then(Value::as_f64)?;
        Some((json!(x), json!(z)))
    };
    match command {
        "gm.order" => match arg("order").as_ref().and_then(Value::as_str) {
            Some("move") => match point(arg("point")) {
                Some((x, z)) => said(
                    "gm.journal.gm.order.move",
                    &[("count", count()), ("x", x), ("z", z)],
                ),
                None => String::new(),
            },
            Some("patrol") => said(
                "gm.journal.gm.order.patrol",
                &[
                    ("count", count()),
                    ("points", len(arg("route")).unwrap_or(Value::Null)),
                ],
            ),
            Some("hold") => said("gm.journal.gm.order.hold", &[("count", count())]),
            Some("guard") => said("gm.journal.gm.order.guard", &[("count", count())]),
            _ => String::new(),
        },
        "gm.waypoint" => match (arg("remove"), point(arg("by"))) {
            (Some(Value::Bool(true)), _) => said(
                "gm.journal.gm.waypoint.removed",
                &[("index", arg("index").unwrap_or(Value::Null))],
            ),
            (_, Some((x, z))) => said("gm.journal.gm.waypoint", &[("x", x), ("z", z)]),
            _ => String::new(),
        },
        "gm.group" => match arg("formation") {
            Some(formation) => said("gm.journal.gm.group.formation", &[("formation", formation)]),
            None if arg("group").as_ref().and_then(Value::as_str) == Some("") => {
                said("gm.journal.gm.group.left", &[("count", count())])
            }
            None => said(
                "gm.journal.gm.group",
                &[
                    ("count", count()),
                    ("group", arg("group").unwrap_or(Value::Null)),
                ],
            ),
        },
        "entity.remove_many" => said(
            "gm.journal.entity.remove_many",
            &[("count", len(arg("ids")).unwrap_or(Value::Null))],
        ),
        // What changed names itself: renamed, moved, turned; a move with a turn keeps the
        // sentence the command always had, and anything else (scale, layer, visible) or
        // several of these at once is several things (2026-12-19).
        "entity.set" => {
            let given = |names: &[&str]| {
                names
                    .iter()
                    .any(|name| arg(name).is_some_and(|v| !v.is_null()))
            };
            let (renamed, moved, turned) = (
                given(&["name"]),
                given(&["position", "at", "offset"]),
                given(&["rotation_y_deg", "pitch_deg", "roll_deg"]),
            );
            let key = match (renamed, moved, turned) {
                (true, false, false) => "gm.journal.entity.set.name",
                (false, true, false) => "gm.journal.entity.set.moved",
                (false, false, true) => "gm.journal.entity.set.turned",
                (false, true, true) => "gm.journal.entity.set",
                _ => "gm.journal.entity.set.several",
            };
            said(key, &[("name", arg("name").unwrap_or(Value::Null))])
        }
        "entity.set_component" => said(
            "gm.journal.entity.set_component",
            &[(
                "component",
                arg("component")
                    .and_then(|c| c.get("type").cloned())
                    .unwrap_or(Value::Null),
            )],
        ),
        "ai.set" => said(
            "gm.journal.ai.set",
            &[("state", arg("state").unwrap_or(Value::Null))],
        ),
        "prefab.spawn" => said(
            "gm.journal.prefab.spawn",
            &[("prefab", arg("prefab").unwrap_or(Value::Null))],
        ),
        "entity.add" => said("gm.journal.entity.add", &[]),
        "environment.set" => params
            .as_object()
            .and_then(|o| o.iter().find(|(_, v)| !v.is_null()))
            .map_or_else(String::new, |(key, value)| {
                said(
                    "gm.journal.environment.set",
                    &[("key", json!(key)), ("value", value.clone())],
                )
            }),
        "objective.set" => said(
            "gm.journal.objective.set",
            &[
                ("id", arg("id").unwrap_or(Value::Null)),
                ("status", arg("status").unwrap_or(Value::Null)),
            ],
        ),
        "timer.start" => said(
            "gm.journal.timer.start",
            &[("id", arg("id").unwrap_or(Value::Null))],
        ),
        "timer.stop" => said(
            "gm.journal.timer.stop",
            &[("id", arg("id").unwrap_or(Value::Null))],
        ),
        // How two sides stand to each other from now on, for each relation its own line.
        "side.relation" => match (
            arg("a").and_then(|v| v.as_str().map(str::to_owned)),
            arg("b").and_then(|v| v.as_str().map(str::to_owned)),
            arg("relation").and_then(|v| v.as_str().map(str::to_owned)),
        ) {
            (Some(a), Some(b), Some(relation))
                if ["friend", "neutral", "enemy"].contains(&relation.as_str()) =>
            {
                said(
                    &format!("gm.journal.side.relation.{relation}"),
                    &[("a", json!(a)), ("b", json!(b))],
                )
            }
            _ => String::new(),
        },
        "edit.undo" => said("gm.journal.edit.undo", &[]),
        "edit.redo" => said("gm.journal.edit.redo", &[]),
        "sim.release" => said(
            "gm.journal.sim.release",
            &[("id", arg("entity").unwrap_or(Value::Null))],
        ),
        _ => String::new(),
    }
}

/// A refusal the screen says in the player's words where it knows one, although the engine
/// said it in its own: the history's commands (`edit.undo`, `edit.redo`) while the world
/// plays, which has no history (a control's change stays with the run). The engine's sentence
/// otherwise, as every command's refusal is.
fn refusal_said(sentence: &str, playing: bool, texts: &dyn Translate) -> String {
    let history = sentence.starts_with("edit.undo:") || sentence.starts_with("edit.redo:");
    if playing && history {
        texts.text("gm.take_back.playing", &[])
    } else {
        sentence.to_string()
    }
}

impl Gm {
    /// The window hands over the key caps of the mode's actions as its controls bind them
    /// ([`KeyCaps::of`]) whenever the layers change: the chips show the keys a player
    /// rebound. A host that gave none has the mode's own layer.
    pub fn set_key_labels(&mut self, keys: KeyCaps) {
        self.screen.keys = keys;
    }

    /// The player's text size, as the interface's settings give it (1 is the pack's own).
    pub fn set_text_scale(&mut self, scale: f64) {
        self.screen.scale = scale;
    }

    /// The fonts the screen's words are measured with: the renderer's context, as the window
    /// hands it over when its fonts change ([`gamecraft_render::menu::EguiMeasure`], the
    /// menu's measure). A row is as many lines as its words take as that font draws them, so
    /// what is drawn is never cut; before this is called the engine's own fonts measure.
    pub fn set_measure(&mut self, measure: EguiMeasure) {
        self.screen.measure = measure;
    }

    /// The fonts the screen's words are measured with (the last handed over, else the
    /// engine's own): what a host needs to lay a row's parts out as the mode does.
    pub fn measure(&self) -> EguiMeasure {
        self.screen.measure.clone()
    }

    /// Whether the window is paused (its own `P`): the strip says whether the world runs.
    pub fn set_paused(&mut self, paused: bool) {
        self.screen.paused = paused;
    }

    /// Whether the keys panel is open.
    pub fn help_open(&self) -> bool {
        self.screen.help
    }

    /// The journal line as it stands, for a test or a tool.
    pub fn journal_line(&self) -> Option<&JournalLine> {
        self.screen.journal.as_ref()
    }

    /// The keys panel opens or closes (the `gm_help` key, a click on the chips' last chip);
    /// one panel of the left at a time.
    pub(crate) fn help_key(&mut self) {
        self.screen.help = !self.screen.help;
        if self.screen.help {
            self.set_panel(crate::Panel::Closed);
        }
    }

    /// The screen's panels in a picture (or the window) of `size` pixels, with the pointer
    /// in the same pixels: the catalog's when it is shown, then the top strip, the bottom
    /// band and the left panel, and at the pointer the order bar while it is open and the
    /// cursor card ([`cursor_card`]). `None` while the camera is not up or the size is not
    /// one.
    pub fn panels(
        &self,
        world: &World,
        size: [f64; 2],
        pointer: Option<[f64; 2]>,
        texts: &dyn Translate,
    ) -> Option<PanelFrame> {
        if !self.state.is_camera() {
            return None;
        }
        let cursor = pointer;
        let [w, h] = size;
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return None;
        }
        let caps = caps(h, STRIP_CAPS, self.screen.scale);
        let mut frame = self.catalog_panel(size, cursor, texts).unwrap_or_default();
        // The catalog stands in for the left panel, and the bottom band starts to its right.
        let catalog_shown = !frame.panels.is_empty();
        let beside = frame
            .panels
            .iter()
            .map(|p| f64::from(p.area.x + p.area.w))
            .fold(0.0, f64::max);
        let (strip_h, band_h) = self.bands(h);
        self.top_strip(w, strip_h, caps, texts, &mut frame.panels);
        self.bottom_band(
            world,
            Band {
                w,
                h,
                x0: beside,
                y: h - band_h,
                caps: self.band_caps(h),
            },
            texts,
            &mut frame.panels,
        );
        if !catalog_shown {
            self.left_panel(world, [w, h], texts, &mut frame.panels);
        }
        // The rule holds whatever came: no panel enters the middle of the picture. The order
        // bar above the press and the cursor's card come after it, where the pointer is: they
        // are the pointer's own and may stand in the middle.
        let clear = keep_clear(size);
        frame.panels.retain(|p| !meet(&p.area, &clear));
        if let Some(bar) = self.bar_layout(size, texts) {
            frame.panels.push(bar.panel);
        }
        // One card follows the pointer ([`cursor_card`]): the ghost's while a prefab is being
        // placed, else what the pointer rests on and the preview's refusals, never both.
        if let Some(card) = self.cursor_card(world, size, pointer, caps, texts) {
            frame.panels.push(card);
        }
        // While the keys move the bar's highlight, it is shown as the pointer over the chip.
        frame.pointer = self
            .bar_pointer_for_keys(texts)
            .or_else(|| cursor.map(|[x, y]| [x as f32, y as f32]));
        Some(frame)
    }

    /// The three texts of the top strip: the mode and what is under way; the world's clock
    /// with whether it runs and its weather; the camera over the ground and the state hash.
    fn strip_texts(&self, texts: &dyn Translate) -> [String; 3] {
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        let what = match (&self.placing, &self.patrol) {
            (Some(crate::Placing::Ghost(ghost)), _) => t(
                "gm.what.placing",
                &[(
                    "prefab",
                    json!(
                        self.prefabs
                            .get(ghost.prefab)
                            .map_or("?", |p| p.id.as_str())
                    ),
                )],
            ),
            (Some(crate::Placing::Listing(_)), _) => t("gm.what.list", &[]),
            (None, Some(points)) => t("gm.what.patrol", &[("count", json!(points.len()))]),
            (None, None) if !self.selection.is_empty() => t(
                "gm.what.selected",
                &[("count", json!(self.selection.len()))],
            ),
            (None, None) => t("gm.what.free_camera", &[]),
        };
        let left = format!("{} · {}", t("gm.title", &[]), what);
        // How many characters in view carry no badge (the badges' cap was reached).
        let left = match self.not_marked() {
            0 => left,
            count => format!(
                "{left} · {}",
                t("gm.not_marked", &[("count", json!(count))])
            ),
        };
        let weather = self.overview().get("weather").filter(|w| w.is_object());
        let number = |key: &str| {
            weather
                .and_then(|w| w.get(key))
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        };
        let clock = crate::world_panel::clock_text(number("time_of_day_h"));
        let running = t(
            if self.screen.paused {
                "gm.clock.paused"
            } else {
                "gm.clock.running"
            },
            &[],
        );
        let short = weather.map(|_| {
            let percent = |value: f64| {
                json!(t(
                    "menu.percent",
                    &[("percent", json!((value * 100.0).round()))]
                ))
            };
            let said = t(
                "gm.weather.short",
                &[
                    ("rain", percent(number("rain"))),
                    ("mist", percent(number("mist"))),
                ],
            );
            // How far can be seen, when the weather says so (0: it does not).
            if number("visibility_m") > 0.0 {
                format!(
                    "{said}{}",
                    t(
                        "gm.weather.sight",
                        &[("sight", json!(number("visibility_m").round()))]
                    )
                )
            } else {
                said
            }
        });
        let short = short.unwrap_or_else(|| t("gm.weather.none", &[]));
        let middle = [Some(clock), Some(running), Some(short)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let height = self
            .above_ground_m()
            .unwrap_or_else(|| self.camera.position().y);
        let flight = t(
            "gm.flight",
            &[
                ("height", json!(height.round().max(0.0))),
                ("speed", json!(self.camera.speed_mps().round().max(0.0))),
            ],
        );
        let right = match &self.screen.hash {
            Some(hash) if !hash.is_empty() => format!("{flight} · {hash}"),
            _ => flight,
        };
        [left, middle, right]
    }

    /// The top strip: three segments over the full width. The left one opens the inspector
    /// (or calls a patrol off), the middle one the world panel; the right says and does
    /// nothing.
    fn top_strip(
        &self,
        w: f64,
        height: f64,
        caps: f64,
        texts: &dyn Translate,
        panels: &mut Vec<panel::Panel>,
    ) {
        let [left, middle, right] = self.strip_texts(texts);
        let pad = caps * 0.7;
        let segment =
            |id: &str, x: f64, width: f64, text: String, detail: String, kind: PanelRowKind| {
                PanelRow {
                    id: id.into(),
                    area: Area {
                        x: x as f32,
                        y: 0.0,
                        w: width as f32,
                        h: height as f32,
                    },
                    text,
                    detail,
                    kind,
                }
            };
        let rows = vec![
            segment(
                "strip:mode",
                pad,
                (w * SEGMENT_MIDDLE_X - pad).max(caps),
                left,
                String::new(),
                PanelRowKind::Choice { chosen: false },
            ),
            segment(
                "strip:world",
                w * SEGMENT_MIDDLE_X,
                (w * (SEGMENT_RIGHT_X - SEGMENT_MIDDLE_X)).max(caps),
                middle,
                String::new(),
                PanelRowKind::Choice { chosen: false },
            ),
            segment(
                "strip:flight",
                w * SEGMENT_RIGHT_X,
                (w - w * SEGMENT_RIGHT_X - pad).max(caps),
                String::new(),
                right,
                PanelRowKind::Line,
            ),
        ];
        panels.push(panel::Panel {
            area: Area {
                x: 0.0,
                y: 0.0,
                w: w as f32,
                h: height as f32,
            },
            title: String::new(),
            caps: caps as f32,
            rows,
        });
    }

    /// The chips of the moment, what can be done now and only that: with a ghost, with the
    /// list, with a patrol under way, with a selection, with nothing; the keys chip last.
    fn chips(&self, texts: &dyn Translate) -> Vec<Chip> {
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        let key = |action: &str| self.screen.keys.get(action).unwrap_or_default();
        let act = |command: Command, verb: String| Chip {
            id: command.id().into(),
            key: key(command.id()),
            verb,
            click: true,
        };
        let mouse = |what: &str, verb: String, key: String, click: bool| Chip {
            id: format!("mouse.{what}"),
            key,
            verb,
            click,
        };
        let esc = || (t("gm.chip.cancel", &[]), t("gm.key.escape", &[]));
        let mut chips = Vec::new();
        match (&self.placing, &self.patrol) {
            (Some(crate::Placing::Ghost(_)), _) => {
                chips.push(mouse(
                    "place",
                    t("gm.gm_place", &[]),
                    t("gm.key.lmb", &[]),
                    false,
                ));
                chips.push(mouse(
                    "keep",
                    t("gm.mouse.keep", &[]),
                    t("gm.key.shift", &[]),
                    false,
                ));
                chips.push(act(
                    Command::Rotate,
                    t(
                        "gm.mouse.turn",
                        &[("deg", json!(crate::spawn::ROTATE_STEP_DEG))],
                    ),
                ));
                chips.push(mouse(
                    "turn",
                    t("gm.mouse.turn", &[("deg", json!(crate::TURN_FINE_DEG))]),
                    t("gm.key.wheel", &[]),
                    false,
                ));
                let (verb, cap) = esc();
                chips.push(mouse("cancel", verb, cap, true));
            }
            (Some(crate::Placing::Listing(_)), _) => {
                chips.push(act(Command::Confirm, t("gm.chip.take", &[])));
                let (verb, cap) = esc();
                chips.push(mouse("cancel", verb, cap, true));
            }
            (None, Some(_)) => {
                chips.push(mouse(
                    "point",
                    t("gm.chip.point", &[]),
                    t("gm.key.lmb", &[]),
                    false,
                ));
                chips.push(act(Command::Confirm, t("gm.chip.send", &[])));
                let (verb, cap) = esc();
                chips.push(mouse("cancel", verb, cap, true));
            }
            (None, None) => {
                chips.push(mouse(
                    "select",
                    t("gm.mouse.select", &[]),
                    t("gm.key.lmb", &[]),
                    false,
                ));
                if self.selection.is_empty() {
                    chips.push(act(Command::Place, t("gm.gm_place", &[])));
                    chips.push(act(Command::Toggle, t("gm.game_master", &[])));
                } else {
                    chips.push(mouse(
                        "move",
                        t("gm.mouse.move", &[]),
                        t("gm.key.rmb", &[]),
                        false,
                    ));
                    chips.push(act(Command::Hold, t("gm.gm_hold", &[])));
                    chips.push(act(Command::Patrol, t("gm.gm_patrol", &[])));
                    chips.push(act(
                        Command::Formation,
                        t(&format!("gm.formation.{}", self.formation().said()), &[]),
                    ));
                    chips.push(act(Command::Group, t("gm.gm_group", &[])));
                    chips.push(act(Command::TakeOver, t("gm.gm_take_over", &[])));
                }
            }
        }
        // The badges chip shows whether the badges are shown (chosen) and hides them.
        // The badges chip hides and shows the badges; its row is dim while they are hidden
        // (see `bottom_band`).
        chips.push(Chip {
            id: actions::BADGES.into(),
            key: key(actions::BADGES),
            verb: t("gm.gm_badges", &[]),
            click: true,
        });
        chips.push(Chip {
            id: actions::HELP.into(),
            key: key(actions::HELP),
            verb: t("gm.gm_help", &[]),
            click: true,
        });
        chips
    }

    /// The bottom band: the journal line centred, the chips from the left (those that fit),
    /// the take-back chips from the right, in a strip that starts at `x0` (to the right of
    /// the catalog while it is shown) and stands on the bottom edge.
    fn bottom_band(
        &self,
        world: &World,
        band: Band,
        texts: &dyn Translate,
        panels: &mut Vec<panel::Panel>,
    ) {
        let Band { w, h, x0, y, caps } = band;
        let band_h = h - y;
        let row_h = caps * BAND_ROW;
        let pad = caps * BAND_PAD;
        let mut rows = Vec::new();
        if let Some(line) = &self.screen.journal {
            let alpha = line.alpha(self.clock_s);
            if alpha > 0.0 {
                let head = line.head();
                let m = &self.screen.measure;
                let width =
                    f64::from(m.width(&head, caps as f32) + m.width(&line.text, caps as f32))
                        + pad * 2.0;
                let width = width.min((w - x0 - pad * 2.0).max(caps));
                let x = x0 + ((w - x0 - width) * 0.5).max(0.0);
                rows.push(PanelRow {
                    id: "journal".into(),
                    area: Area {
                        x: x as f32,
                        y: (y + pad) as f32,
                        w: width as f32,
                        h: row_h as f32,
                    },
                    text: line.text.clone(),
                    detail: String::new(),
                    kind: PanelRowKind::Journal {
                        head,
                        warning: line.warning,
                        alpha,
                    },
                });
            }
        }
        let mut x = x0 + pad;
        for chip in self.chips(texts) {
            let width = chip_width(&self.screen.measure, &chip.key, &chip.verb, "", caps);
            if x + width > w - pad {
                break;
            }
            rows.push(PanelRow {
                id: format!("chip:{}", chip.id),
                area: Area {
                    x: x as f32,
                    y: (y + pad + row_h) as f32,
                    w: width as f32,
                    h: row_h as f32,
                },
                text: chip.verb,
                detail: String::new(),
                kind: PanelRowKind::Chip {
                    key: chip.key,
                    dim: chip.id == actions::BADGES && !self.badges_shown(),
                    click: chip.click,
                },
            });
            x += width + caps * CHIP_GAP;
        }
        let mut right = w - pad;
        for (command, edit, said) in [
            (
                Command::Redo,
                self.arrange.last_redo(),
                again_said as fn(&Edit, &World, &dyn Translate) -> String,
            ),
            (
                Command::Undo,
                self.arrange.last_undo(),
                edit_said as fn(&Edit, &World, &dyn Translate) -> String,
            ),
        ] {
            let what = edit.map_or_else(String::new, |e| said(e, world, texts));
            let detail = if what.is_empty() {
                String::new()
            } else {
                format!("· {what}")
            };
            let verb = texts.text(&format!("gm.{}", command.id()), &[]);
            let key = self.screen.keys.get(command.id()).unwrap_or_default();
            let width = chip_width(&self.screen.measure, &key, &verb, &detail, caps);
            let x = (right - width).max(x0 + pad);
            rows.push(PanelRow {
                id: format!("chip:{}", command.id()),
                area: Area {
                    x: x as f32,
                    y: (y + pad + row_h * 2.0) as f32,
                    w: width as f32,
                    h: row_h as f32,
                },
                text: verb,
                detail,
                kind: PanelRowKind::Chip {
                    key,
                    dim: what.is_empty(),
                    click: true,
                },
            });
            right = x - caps * CHIP_GAP;
        }
        panels.push(panel::Panel {
            area: Area {
                x: x0 as f32,
                y: y as f32,
                w: (w - x0) as f32,
                h: band_h as f32,
            },
            title: String::new(),
            caps: caps as f32,
            rows,
        });
    }

    /// The capitals of the bottom band's chips: the strip's, but never so tall that the
    /// band's three rows take more of the picture's height than [`KEEP_CLEAR`] keeps clear.
    /// At 200 % text the chips are a little smaller than the strip's words rather than the
    /// band's rows leaving the window (2026-12-19).
    fn band_caps(&self, h: f64) -> f64 {
        let strip = caps(h, STRIP_CAPS, self.screen.scale);
        let room = h * KEEP_CLEAR[1] / (BAND_ROW * BAND_ROWS + BAND_PAD * 2.0);
        strip.min(room).max(MIN_CAPS_PX.min(strip))
    }

    /// The heights of the top strip and the bottom band for a picture of height `h`.
    fn bands(&self, h: f64) -> (f64, f64) {
        (
            (caps(h, STRIP_CAPS, self.screen.scale) * STRIP_ROW).min(h * KEEP_CLEAR[1] * 0.5),
            (self.band_caps(h) * (BAND_ROW * BAND_ROWS + BAND_PAD * 2.0)).min(h * KEEP_CLEAR[1]),
        )
    }

    /// The segments of the left panel's head, in its order: the inspector, the world, the
    /// sides and the keys, each with the key the host binds its action (`I` for the
    /// inspector; unbound: none), and its word in the language in use.
    fn head(&self, texts: &dyn Translate) -> Vec<panel::HeadSegment> {
        [
            (Command::PanelInspector, "gm.panel.inspector"),
            (Command::PanelWorld, "gm.panel.world"),
            (Command::PanelSides, "gm.panel.sides"),
            (Command::Help, "gm.panel.keys"),
        ]
        .into_iter()
        .map(|(command, key)| panel::HeadSegment {
            key: self.screen.keys.get(command.id()).unwrap_or_default(),
            word: texts.text(key, &[]),
        })
        .collect()
    }

    /// The segment of the head that is lit: the panel that is open, the keys panel's last.
    fn head_lit(&self) -> Option<usize> {
        match (self.screen.help, self.panel()) {
            (true, _) => Some(3),
            (false, crate::Panel::Inspector) => Some(0),
            (false, crate::Panel::World) => Some(1),
            (false, crate::Panel::Sides) => Some(2),
            (false, crate::Panel::Closed) => None,
        }
    }

    /// The capitals of the left panel's head in a picture of height `h`: the strip's (the
    /// head is the panel's chrome, its words a little smaller than the rows').
    fn head_caps(&self, h: f64) -> f64 {
        caps(h, STRIP_CAPS, self.screen.scale)
    }

    /// How tall the head is in a panel of `caps` capitals whose rows are `inner` pixels wide:
    /// as many lines of [`panel::HEAD_LINE`] as its segments take, one at least.
    fn head_height(&self, caps: f64, inner: f64, head: &[panel::HeadSegment]) -> f64 {
        let ends = panel::ROW_END as f64 * caps * 2.0;
        let lines = panel::head_lines(
            &self.screen.measure,
            ((inner - ends).max(0.0)) as f32,
            caps as f32,
            head,
        );
        caps * panel::HEAD_LINE as f64 * lines.max(1) as f64
    }

    /// The measures of the left panel in a picture of `size`: its capitals, the height of
    /// one line of a row, the padding at its sides, and the height its rows may take in all,
    /// under its head and over its foot line. The keys panel has no foot: nothing a hover
    /// does there, and its rows want the room.
    fn left_measures(&self, size: [f64; 2], texts: &dyn Translate) -> (f64, f64, f64, f64) {
        let [w, h] = size;
        let keys = self.screen.help;
        let strip_caps = caps(h, STRIP_CAPS, self.screen.scale);
        let caps = caps(
            h,
            if keys { STRIP_CAPS } else { PANEL_CAPS },
            self.screen.scale,
        );
        let (strip_h, band_h) = self.bands(h);
        let top = strip_h + strip_caps * 0.6;
        let bottom = h - band_h - strip_caps * 0.6;
        let x = w * LEFT_X;
        let width = (w * KEEP_CLEAR[0] - x - caps * 0.8).max(caps);
        let inner = (width - caps * ROW_PAD * 2.0).max(0.0);
        let head = self.head_height(self.head_caps(h), inner, &self.head(texts));
        let foot = if keys || self.panel() == crate::Panel::Closed {
            0.0
        } else {
            caps * KEY_ROW * FOOT_RESERVED
        };
        let breaths = caps
            * BREATH
            * if keys || self.panel() == crate::Panel::Closed {
                2.0
            } else {
                4.0
            };
        // A line of a row at least, whatever the head and the foot take.
        let room =
            ((bottom - top).min(h * PANEL_MAX_H) - head - foot - breaths).max(caps * CONTROL_LINE);
        (
            caps,
            caps * if keys { KEY_ROW } else { CONTROL_LINE },
            caps * ROW_PAD,
            room,
        )
    }

    /// How tall the rows of the left panel may be, all together, in a picture of `size`.
    pub(crate) fn left_room(&self, size: [f64; 2], texts: &dyn Translate) -> f64 {
        let (caps, _, _, base) = self.left_measures(size, texts);
        // Under the pointer the foot says what a hover would do, in up to [`FOOT_LINES`]
        // lines: the rows leave them to it, so the wheel and the ring (which scroll over
        // this room) and the picture show the same rows. Else one line is reserved, as
        // the base room does.
        let hovered = !self.screen.help
            && self.panel() != crate::Panel::Closed
            && self.pointer.is_some_and(|at| {
                self.left_rect(size, texts).is_some_and(|[x, y, w, h]| {
                    at[0] >= x && at[0] < x + w && at[1] >= y && at[1] < y + h
                })
            });
        let extra = if hovered { FOOT_LINES - 1 } else { 0 };
        (base - caps * KEY_ROW * extra as f64).max(caps * CONTROL_LINE)
    }

    /// Where the left panel stands in a picture of `size`, as `[x, y, width, height]`: from
    /// under the top strip to the band (at most [`PANEL_MAX_H`] of the picture), whether or
    /// not its rows fill it.
    fn left_rect(&self, size: [f64; 2], texts: &dyn Translate) -> Option<[f64; 4]> {
        let [w, h] = size;
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return None;
        }
        if !(self.screen.help || self.panel() != crate::Panel::Closed) {
            return None;
        }
        let panel_caps = self.left_measures(size, texts).0;
        let strip_caps = caps(h, STRIP_CAPS, self.screen.scale);
        let (strip_h, band_h) = self.bands(h);
        let top = strip_h + strip_caps * 0.6;
        let bottom = h - band_h - strip_caps * 0.6;
        let x = w * LEFT_X;
        let width = (w * KEEP_CLEAR[0] - x - panel_caps * 0.8).max(panel_caps);
        let height = (bottom - top).min(h * PANEL_MAX_H);
        Some([x, top, width, height])
    }

    /// The title and the scrolling rows of the left panel, unplaced: the keys panel's (each
    /// action's label whole, its words wrapped, with its key), or the open panel's rows as
    /// controls (a label and its value; the chosen row wearing the ring), as they are at
    /// rest: a slider's knob where its value is, a field's text as it stands. With no panel
    /// and no keys panel there is no left panel: the picture is clear but for the strips.
    fn left_rows(&self, world: &World, texts: &dyn Translate) -> Option<(String, Vec<PanelRow>)> {
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        let unplaced = |id: String, text: String, detail: String, kind: PanelRowKind| PanelRow {
            id,
            area: Area::default(),
            text,
            detail,
            kind,
        };
        if self.screen.help {
            let actions: Vec<&gamecraft_engine::controls::Action> =
                gamecraft_engine::controls::ACTIONS
                    .iter()
                    .filter(|a| a.group == gamecraft_engine::controls::Group::GameMaster)
                    .take(MAX_KEY_ROWS)
                    .collect();
            let mut labels: Vec<String> = actions
                .iter()
                .map(|a| {
                    // Its label as the menus show it: the language's `action.<id>`, else the
                    // action's own.
                    let key = format!("action.{}", a.id);
                    let label = t(&key, &[]);
                    if label == key {
                        a.label.to_string()
                    } else {
                        label
                    }
                })
                .collect();
            // Every row is one of the mode's: the group's name before each (`Game master: `)
            // is not said, and the words alone wrap whole at any text size.
            without_shared_prefix(&mut labels);
            let rows = actions
                .iter()
                .zip(labels)
                .map(|(a, label)| {
                    let bound = self
                        .screen
                        .keys
                        .get(a.id.as_ref())
                        .unwrap_or_else(|| t("menu.not_bound", &[]));
                    unplaced(format!("key:{}", a.id), label, bound, PanelRowKind::Wrapped)
                })
                .collect();
            return Some((t("gm.panel.keys", &[]), rows));
        }
        let title = match self.panel() {
            crate::Panel::Closed => return None,
            crate::Panel::Inspector => t("gm.panel.inspector", &[]),
            crate::Panel::World => t("gm.panel.world", &[]),
            crate::Panel::Sides => t("gm.panel.sides", &[]),
        };
        let typed = self.panel_controls(world, texts);
        if typed.is_empty() {
            if self.panel() != crate::Panel::Inspector {
                return Some((title, Vec::new()));
            }
            // The hint wraps as a key panel's row does: never cut, in any language at any
            // size.
            return Some((
                title,
                vec![unplaced(
                    "row:none".into(),
                    t("gm.panel.inspector.empty", &[]),
                    String::new(),
                    PanelRowKind::Wrapped,
                )],
            ));
        }
        let chosen = self.chosen_row();
        let rows = typed
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let control = self.drawn(i, row);
                // A field being typed into shows the text as it stands.
                let value = match &self.screen.editing {
                    Some(editing) if editing.row == i => editing.text.clone(),
                    _ => row.value.clone(),
                };
                unplaced(
                    format!("row:{i}"),
                    row.label.clone(),
                    value,
                    PanelRowKind::Control {
                        focused: i == chosen,
                        control,
                    },
                )
            })
            .collect();
        Some((title, rows))
    }

    /// How a typed row is drawn at rest: its control, with a slider's knob where its value
    /// is, a dial's arrow where it points, a field's text as it is typed into when it is the
    /// one open.
    fn drawn(&self, at: usize, row: &crate::attributes::Row) -> panel::Control {
        use crate::attributes::Control as Typed;
        // A relation row of the sides panel (a pair as `row.sides`) has the pair as its first
        // line, with its control's segments under them when it has any
        // ([`panel::Control::Relation`]); every other row is drawn by its control.
        let pair = |segments: Vec<String>, lit: Option<usize>| match row.sides.as_ref() {
            Some([first, second]) => panel::Control::Relation {
                first: first.clone(),
                second: second.clone(),
                segments,
                lit,
            },
            None => panel::Control::Segmented { segments, lit },
        };
        match row.control.as_ref() {
            None | Some(Typed::Readout) => match row.sides.as_ref() {
                Some([first, second]) => panel::Control::Relation {
                    first: first.clone(),
                    second: second.clone(),
                    segments: Vec::new(),
                    lit: None,
                },
                None => panel::Control::Readout,
            },
            Some(Typed::Slider(number)) => panel::Control::Slider {
                share: number.share(number.now),
                drag: false,
            },
            Some(Typed::Segmented { choices, lit }) => pair(
                choices.iter().map(|choice| choice.word.clone()).collect(),
                *lit,
            ),
            Some(Typed::Step(_)) => panel::Control::Step,
            Some(Typed::Button { .. }) => panel::Control::Button,
            Some(Typed::Cross { .. }) => panel::Control::Cross,
            Some(Typed::Side { hue, outline, .. }) => panel::Control::Side {
                hue: *hue,
                outline: *outline,
            },
            Some(Typed::Field { .. }) => panel::Control::Field {
                caret: match &self.screen.editing {
                    Some(editing) if editing.row == at => Some(editing.caret),
                    _ => None,
                },
            },
            Some(Typed::Dial { turn, speed }) => panel::Control::Dial {
                deg: turn.now as f32,
                drag: false,
                share: speed.share(speed.now),
                sliding: false,
            },
        }
    }

    /// How many lines a control row takes: as many as its control needs for its label and
    /// the widest its value can be said, so a drag that changes the value never re-lays the
    /// panel.
    fn lines_of(
        &self,
        row: &PanelRow,
        typed: Option<&crate::attributes::Row>,
        control: &panel::Control,
        width: f32,
        caps: f32,
        texts: &dyn Translate,
    ) -> usize {
        use crate::attributes::Control as Typed;
        let m = &self.screen.measure;
        let widest = |number: &crate::attributes::Number| {
            let said: Vec<String> = [number.lo, number.now, number.hi]
                .iter()
                .map(|value| number.said(*value, texts))
                .collect();
            said.iter()
                .max_by(|a, b| {
                    m.width(a, caps)
                        .partial_cmp(&m.width(b, caps))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .cloned()
                .unwrap_or_default()
        };
        let detail = match (typed.and_then(|row| row.control.as_ref()), control) {
            (Some(Typed::Slider(number)), panel::Control::Slider { .. }) => widest(number),
            (Some(Typed::Dial { speed, .. }), panel::Control::Dial { .. }) => widest(speed),
            _ => row.detail.clone(),
        };
        panel::control_lines(
            &self.screen.measure,
            width,
            caps,
            &row.text,
            &detail,
            control,
        )
        .max(1)
    }

    /// The left panel for a picture of `size`, unplaced: its title, its head, the rows that
    /// scroll (their ids, not their places), the typed rows they show, the height of each
    /// row's slot, and its measures. The rows are as many lines as their controls need
    /// ([`panel::control_lines`]) or as their words wrap ([`panel::wrapped_lines`]).
    pub(crate) fn left_unplaced(
        &self,
        world: &World,
        size: [f64; 2],
        texts: &dyn Translate,
    ) -> Option<Unplaced> {
        let [w, h] = size;
        let head = self.head(texts);
        let (title, rows) = self.left_rows(world, texts)?;
        let typed = if self.screen.help {
            Vec::new()
        } else {
            self.panel_controls(world, texts)
        };
        let (caps, line_h, pad, _) = self.left_measures(size, texts);
        let x = w * LEFT_X;
        // It ends a breath before the middle of the picture, never on its line (a sum that
        // rounds could step over it).
        let width = (w * KEEP_CLEAR[0] - x - caps * 0.8).max(caps);
        let inner = (width - pad * 2.0) as f32;
        let head_h = self.head_height(self.head_caps(h), f64::from(inner), &head);
        let foot_h = if self.screen.help || self.panel() == crate::Panel::Closed {
            0.0
        } else {
            caps * KEY_ROW * FOOT_RESERVED
        };
        let heights: Vec<f64> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let lines = match (&row.kind, typed.get(i)) {
                    (PanelRowKind::Control { control, .. }, typed) => {
                        self.lines_of(row, typed, control, inner, caps as f32, texts)
                    }
                    (PanelRowKind::Wrapped, _) => {
                        let area = Area {
                            x: 0.0,
                            y: 0.0,
                            w: inner,
                            h: 0.0,
                        };
                        panel::wrapped_lines(
                            &self.screen.measure,
                            &area,
                            caps as f32,
                            &row.text,
                            &row.detail,
                        )
                        .0
                        .len()
                        .max(1)
                    }
                    _ => 1,
                };
                line_h * lines as f64
            })
            .collect();
        Some(Unplaced {
            title,
            rows,
            typed,
            heights,
            caps,
            pad,
            x,
            width,
            inner,
            head,
            head_h,
            foot_h,
        })
    }

    /// The left panel between the top strip and the bottom band: its head (the panels as
    /// segments, the open one lit), then as many rows as fit from the first one shown
    /// ([`Gm::keep_in_view`] scrolls them: a panel whose rows do not all fit is scrolled,
    /// never cut with a count of the hidden), then its foot line, saying what a hover would
    /// do: as many lines as its text needs, in the room left under the rows. The keys panel
    /// has no foot, and with no panel open there is none to speak of.
    fn left_panel(
        &self,
        world: &World,
        size: [f64; 2],
        texts: &dyn Translate,
        panels: &mut Vec<panel::Panel>,
    ) {
        let [_, h] = size;
        let strip_caps = caps(h, STRIP_CAPS, self.screen.scale);
        let (strip_h, band_h) = self.bands(h);
        let top = strip_h + strip_caps * 0.6;
        let bottom = h - band_h - strip_caps * 0.6;
        let room = self.left_room(size, texts);
        let Some(unplaced) = self.left_unplaced(world, size, texts) else {
            return;
        };
        if !(room.is_finite() && room > 0.0) {
            return;
        }
        let n = unplaced.rows.len();
        let scroll = self.screen.scroll.min(n.saturating_sub(1));
        // A breath between the parts, and a hair between two rows.
        let breath = unplaced.caps * BREATH;
        let gap = unplaced.caps * 0.08;
        let x = (unplaced.x + unplaced.pad) as f32;
        let end = top + (bottom - top).min(h * PANEL_MAX_H);
        // The head, then as many rows as fit the room from the first one shown, and where
        // they end.
        let lay = |room: f64| -> (Vec<PanelRow>, f64) {
            let (shown, rows_h) = fit(&unplaced.heights, scroll, room);
            let mut y = top + breath + unplaced.head_h + breath;
            let rows_bottom = y + rows_h.min(room);
            let mut rows: Vec<PanelRow> = Vec::with_capacity(shown + 2);
            rows.push(PanelRow {
                id: "head".into(),
                area: Area {
                    x,
                    y: (top + breath) as f32,
                    w: unplaced.inner,
                    h: unplaced.head_h as f32,
                },
                text: String::new(),
                detail: String::new(),
                kind: PanelRowKind::Head {
                    segments: unplaced.head.clone(),
                    lit: self.head_lit(),
                    caps: self.head_caps(h) as f32,
                },
            });
            for (i, row) in unplaced.rows.iter().enumerate().skip(scroll).take(shown) {
                let Some(height) = unplaced.heights.get(i) else {
                    continue;
                };
                // A row taller than what is left of the room (a dial at 200 % in a short
                // window) is cut to it, not dropped with the panel.
                let row_end = y + height.min((rows_bottom - y).max(0.0));
                let shown_h = row_end - y;
                if shown_h <= 0.0 {
                    break;
                }
                rows.push(PanelRow {
                    id: row.id.clone(),
                    area: Area {
                        x,
                        y: y as f32,
                        w: unplaced.inner,
                        h: (shown_h - gap.min(shown_h * 0.25)) as f32,
                    },
                    text: row.text.clone(),
                    detail: row.detail.clone(),
                    kind: row.kind.clone(),
                });
                y = row_end;
            }
            (rows, y)
        };
        let (mut rows, y) = lay(room);
        let mut foot_h = 0.0;
        if unplaced.foot_h > 0.0 {
            // Its lines: at most [`FOOT_LINES`], and no more than fit between its top and
            // the panel's end (one always does: the rows left it; under the pointer they
            // left all three). What it says is whole sentences from the first, as many as
            // fit, the last cut after a clause where only part of it fits: nothing, rather
            // than a cut word, when not the first clause does; its line stays, for a
            // hover's words.
            let (said, warning) = self.foot_text(&unplaced, &rows, texts);
            let line_h = unplaced.caps * KEY_ROW;
            let foot_top = y + breath;
            let fits = ((end - foot_top).max(0.0) / line_h + 1e-6) as usize;
            let text_w = f64::from(unplaced.inner) - panel::ROW_END as f64 * unplaced.caps * 2.0;
            let (text, lines) = foot_whole(
                &self.screen.measure,
                &said,
                text_w as f32,
                unplaced.caps as f32,
                FOOT_LINES.min(fits.max(1)),
            );
            let shown = !text.is_empty();
            foot_h = line_h * if shown { lines } else { 1 } as f64;
            rows.push(PanelRow {
                id: "foot".into(),
                area: Area {
                    x,
                    y: foot_top as f32,
                    w: unplaced.inner,
                    h: foot_h as f32,
                },
                text,
                detail: String::new(),
                kind: PanelRowKind::Foot { warning },
            });
        }
        // A control the pointer holds shows the value where the pointer is.
        let held = self.screen.press.and_then(|press| {
            let index = press.row();
            let row = rows.iter().find(|row| row.id == format!("row:{index}"))?;
            let typed = unplaced.typed.get(index)?;
            let at = self.pointer?;
            self.held(
                row,
                typed.control.as_ref(),
                unplaced.caps as f32,
                texts,
                [at[0] as f32, at[1] as f32],
            )
            .map(|shown| (row.id.clone(), shown))
        });
        if let Some((id, (detail, control))) = held
            && let Some(row) = rows.iter_mut().find(|row| row.id == id)
        {
            row.detail = detail;
            row.kind = PanelRowKind::Control {
                focused: true,
                control,
            };
        }
        panels.push(panel::Panel {
            area: Area {
                x: unplaced.x as f32,
                y: top as f32,
                w: unplaced.width as f32,
                h: (y + breath + foot_h - top) as f32,
            },
            title: unplaced.title,
            caps: unplaced.caps as f32,
            rows,
        });
    }

    /// What the foot line says and whether it is a refusal: what a hover over the head or
    /// over one of the panel's rows would do, else the last refusal while it stands, else
    /// the panel's own hint. Whole sentences of it are shown as many as fit
    /// ([`foot_whole`]); a refusal is said whole by the journal line too.
    fn foot_text(
        &self,
        unplaced: &Unplaced,
        rows: &[PanelRow],
        texts: &dyn Translate,
    ) -> (String, bool) {
        let t = |key: &str, args: &[(&str, Value)]| texts.text(key, args);
        if let Some(at) = self.pointer.map(|[x, y]| [x as f32, y as f32])
            && let Some(row) = rows.iter().find(|row| row.area.contains(at))
        {
            if row.id == "head" {
                return (t("gm.foot.head", &[]), false);
            }
            if let Some(index) = crate::panels::row_index(row)
                && let Some(typed) = unplaced.typed.get(index)
            {
                return (typed.hint(texts), false);
            }
        }
        if let Some(line) = self.screen.journal.as_ref().filter(|line| line.warning) {
            return (line.text.clone(), true);
        }
        (t("gm.foot.default", &[]), false)
    }

    /// A click on the head of the left panel: the segment under the pointer is its panel's
    /// key, opening that panel or closing it when it is the one open (the keys panel for the
    /// last). Whether the pointer was on one of them.
    fn head_click(
        &mut self,
        row: &PanelRow,
        ctx: &mut Ctx<'_>,
        effects: &mut Vec<crate::Effect>,
    ) -> bool {
        let PanelRowKind::Head { segments, .. } = &row.kind else {
            return false;
        };
        let Some(at) = self.pointer.map(|[x, y]| [x as f32, y as f32]) else {
            return false;
        };
        let caps = self.head_caps(self.size[1]) as f32;
        let Some(segment) = panel::head_segments(&self.screen.measure, &row.area, caps, segments)
            .iter()
            .position(|area| area.contains(at))
        else {
            return false;
        };
        let command = match segment {
            0 => Command::PanelInspector,
            1 => Command::PanelWorld,
            2 => Command::PanelSides,
            _ => Command::Help,
        };
        self.command(command, ctx, effects);
        true
    }

    /// After every event: the journal line (the last command the event sent, as the journal
    /// holds it; a refusal it told), the state hash once a second, one panel of the left at
    /// a time, and the text of the strips and the line for the console and the page's corner.
    pub(crate) fn screen_after(
        &mut self,
        session: &gamecraft_engine::Session,
        entries_before: usize,
        told_before: usize,
    ) {
        let texts = session.texts();
        let last = session
            .journal()
            .and_then(|j| j.entries.get(entries_before..))
            .and_then(|new| {
                new.iter()
                    .rev()
                    .find(|e| !ASKS.contains(&e.command.as_str()))
            })
            .map(|e| (e.tick, e.command.clone(), e.params.clone()));
        if let Some((tick, command, params)) = last {
            self.screen.journal = Some(JournalLine {
                tick,
                text: journal_sentence(&command, &params, &texts),
                command,
                warning: false,
                at_s: self.clock_s,
            });
        } else if let Some(error) = self
            .told
            .get(told_before..)
            .and_then(|new| new.iter().rev().find(|line| line.starts_with("Error: ")))
        {
            let sentence = error.get("Error: ".len()..).unwrap_or_default();
            self.screen.journal = Some(JournalLine {
                tick: 0,
                command: String::new(),
                text: refusal_said(sentence, session.is_playing(), &texts),
                warning: true,
                at_s: self.clock_s,
            });
        }
        if self
            .screen
            .hash_at_s
            .is_none_or(|at| self.clock_s - at >= PANEL_REFRESH_S)
        {
            self.screen.hash_at_s = Some(self.clock_s);
            self.screen.hash = session
                .live()
                .map(|sim| format!("{:016x}", sim.state_hash()))
                .map(|hash| hash.chars().take(8).collect());
        }
        if self.panel() != crate::Panel::Closed {
            self.screen.help = false;
        }
        // A field is typed into only while the camera is up; the left panel's scroll
        // follows its ring.
        if !self.state.is_camera() {
            self.screen.editing = None;
            self.screen.press = None;
        }
        self.keep_in_view(session.current_world(), &texts);
        // The strips and the journal line go with the rest of the text, while the camera is
        // up; playing or off, the text is the player's own and says nothing of the mode.
        if !self.state.is_camera() {
            return;
        }
        let [left, middle, right] = self.strip_texts(&texts);
        // The title is the strip's first segment, in the language in use (the text's own
        // English one stands until the first event).
        self.hud.title = left;
        self.hud.strip = vec![middle, right];
        self.hud.journal = self
            .screen
            .journal
            .as_ref()
            .map(JournalLine::line)
            .unwrap_or_default();
    }

    /// A click on a row of the screen (not the catalog's): a chip sends its key's command,
    /// the top strip's segments open a panel or call a patrol off, a row of the inspector
    /// or the world panel becomes the one the keys act on. Whether it was one of these.
    pub(crate) fn screen_click(
        &mut self,
        ctx: &mut Ctx<'_>,
        row: &PanelRow,
        effects: &mut Vec<crate::Effect>,
    ) -> bool {
        if row.id == "head" {
            return self.head_click(row, ctx, effects);
        }
        let Some((kind, id)) = row.id.split_once(':') else {
            return false;
        };
        match kind {
            "chip" => match Command::of(id) {
                Some(command) => {
                    self.command(command, ctx, effects);
                    true
                }
                None if id == "mouse.cancel" => {
                    let world = ctx.session.current_world();
                    self.cancel(world);
                    true
                }
                None => false,
            },
            "strip" => match id {
                "mode" => {
                    let world = ctx.session.current_world();
                    if self.patrol.is_some() {
                        self.cancel(world);
                    } else if self.placing.is_none() {
                        let next = if self.panel() == crate::Panel::Inspector {
                            crate::Panel::Closed
                        } else {
                            crate::Panel::Inspector
                        };
                        self.set_panel(next);
                    }
                    true
                }
                "world" => {
                    let next = if self.panel() == crate::Panel::World {
                        crate::Panel::Closed
                    } else {
                        crate::Panel::World
                    };
                    self.set_panel(next);
                    true
                }
                _ => false,
            },
            "row" => match id.parse::<usize>() {
                Ok(at) => {
                    self.choose_row(at);
                    true
                }
                Err(_) => false,
            },
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Flight, State, pixel};
    use gamecraft_engine::Session;
    use gamecraft_engine::controls::Input;
    use gamecraft_render::Camera;
    use gamecraft_render::overlay::{Hue, Outline};
    use gamecraft_world::{
        Character, Component, EntityDraft, Prefab as WorldPrefab, Shape, Terrain, TerrainSource,
    };

    /// The window the clicks are placed in, pixels.
    const SIZE: [f64; 2] = [960.0, 540.0];

    fn view() -> Camera {
        Camera {
            position: [2.5, 5.0, 10.0],
            target: [2.5, 0.0, 0.0],
            fov_y_deg: 60.0,
        }
    }

    /// Two characters on flat ground and a crate to place, a timer for the world panel; the
    /// game runs and the free camera is up.
    fn directing() -> (Gm, Session) {
        let mut world = World::new("Screen", 3);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.view.game_master = true;
        for (name, x) in [("Scout", 0.0), ("Sentry", 5.0)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 0.0, 0.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world.prefabs.push(WorldPrefab {
            id: "crate".into(),
            name: "Crate".into(),
            components: vec![Component::Shape(Shape::default())],
            children: Vec::new(),
        });
        let mut session = Session::new(world);
        session
            .run("timer.add", &json!({"id": "bell", "duration_s": 40}))
            .unwrap();
        session.run("sim.start", &json!({})).unwrap();
        let mut gm = Gm::new(true);
        send(&mut gm, &mut session, Event::Command(Command::Toggle));
        assert_eq!(gm.state(), State::Camera);
        (gm, session)
    }

    fn send(gm: &mut Gm, session: &mut Session, event: Event) -> Vec<crate::Effect> {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        gm.handle(event, &mut ctx)
    }

    fn frame(gm: &mut Gm, session: &mut Session, dt_s: f64) {
        send(
            gm,
            session,
            Event::Frame(Flight {
                dt_s,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
        );
    }

    fn cursor(gm: &mut Gm, session: &mut Session, [x, y]: [f64; 2]) {
        cursor_in(gm, session, [x, y], SIZE);
    }

    /// The cursor at `[x, y]` in a picture of `size`.
    fn cursor_in(gm: &mut Gm, session: &mut Session, [x, y]: [f64; 2], size: [f64; 2]) {
        send(
            gm,
            session,
            Event::Cursor {
                x,
                y,
                width: size[0],
                height: size[1],
            },
        );
    }

    fn button(
        gm: &mut Gm,
        session: &mut Session,
        input: Input,
        pressed: bool,
    ) -> Vec<crate::Effect> {
        send(gm, session, Event::Button(input, pressed))
    }

    fn click(gm: &mut Gm, session: &mut Session, at: [f64; 2]) -> Vec<crate::Effect> {
        cursor(gm, session, at);
        button(gm, session, Input::MouseLeft, true);
        button(gm, session, Input::MouseLeft, false)
    }

    fn click_world(gm: &mut Gm, session: &mut Session, point: gamecraft_math::DVec3) {
        let [x, y] = pixel(&gm.camera().unwrap(), point, SIZE).unwrap();
        click(gm, session, [x, y]);
    }

    fn key(gm: &mut Gm, session: &mut Session, command: Command) -> Vec<crate::Effect> {
        send(gm, session, Event::Command(command))
    }

    /// The screen as the window lays it out, with the cursor over nothing.
    fn screen(gm: &Gm, session: &Session) -> PanelFrame {
        screen_at(gm, session, SIZE)
    }

    /// The screen in a picture of `size`, as the window lays it out, with the cursor over
    /// nothing.
    fn screen_at(gm: &Gm, session: &Session, size: [f64; 2]) -> PanelFrame {
        gm.panels(session.current_world(), size, None, &session.texts())
            .expect("the camera is up")
    }

    /// The centre of a row of the screen, in its pixels.
    fn centre(gm: &Gm, session: &Session, id: &str) -> [f64; 2] {
        let [x, y] = screen(gm, session).row(id).expect(id).area.centre();
        [f64::from(x), f64::from(y)]
    }

    fn chip(gm: &Gm, session: &Session, id: &str) -> (String, String) {
        match &screen(gm, session).row(id).expect(id).kind {
            PanelRowKind::Chip { key, dim, .. } => (key.clone(), dim.to_string()),
            other => panic!("{id} is not a chip: {other:?}"),
        }
    }

    fn chip_said(gm: &Gm, session: &Session, id: &str) -> (String, String) {
        let row = screen(gm, session).row(id).expect(id).clone();
        assert!(matches!(row.kind, PanelRowKind::Chip { .. }), "{id}");
        (row.text.clone(), row.detail.clone())
    }

    /// The controls as a host binds them with two of the mode's actions rebound.
    fn rebound() -> gamecraft_engine::controls::ActionMap {
        let mut map = gamecraft_engine::controls::ActionMap::defaults();
        crate::install(&mut map, true);
        let hold = gamecraft_engine::controls::Binding::press(Input::KeyJ);
        let help = gamecraft_engine::controls::Binding::press(Input::F2);
        let _ = map.bind(actions::HOLD, hold, true);
        let _ = map.bind(actions::HELP, help, true);
        map
    }

    fn scout(session: &Session) -> gamecraft_world::EntityId {
        session
            .current_world()
            .entities()
            .find(|e| e.name == "Scout")
            .unwrap()
            .id
    }

    fn select_scout(gm: &mut Gm, session: &mut Session) {
        click_world(gm, session, gamecraft_math::DVec3::new(0.0, 0.9, 0.0));
        assert_eq!(gm.selection().as_slice(), [scout(session)]);
    }

    /// The ids of the chips, in the band's order.
    fn chip_ids(gm: &Gm, session: &Session) -> Vec<String> {
        screen(gm, session)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .filter(|r| r.id.starts_with("chip:"))
            .map(|r| r.id.trim_start_matches("chip:").to_string())
            .collect()
    }

    #[test]
    fn the_layout_never_enters_keep_clear_and_no_text_is_under_nine_pixels() {
        // Every state of the screen at three sizes: nothing enters the middle of the picture
        // (the central half of the width and the central 60 % of the height), and no text is
        // under 9 pixels, the shares raised to reach it on a short frame.
        for size in [[960.0, 540.0], [1280.0, 720.0], [640.0, 360.0]] {
            let (mut gm, mut session) = directing();
            let clear = keep_clear(size);
            let check = |gm: &Gm, session: &Session, what: &str| {
                let frame = gm
                    .panels(session.current_world(), size, None, &session.texts())
                    .expect("the camera is up");
                assert!(!frame.panels.is_empty(), "{what}: the screen is laid out");
                for panel in &frame.panels {
                    assert!(
                        !meet(&panel.area, &clear),
                        "{what} at {size:?}: {:?} enters KEEP_CLEAR",
                        panel.area
                    );
                    assert!(panel.caps >= 9.0, "{what} at {size:?}: caps {}", panel.caps);
                    for row in &panel.rows {
                        assert!(row.area.w >= 0.0 && row.area.h > 0.0, "{what}: {row:?}");
                    }
                }
            };
            check(&gm, &session, "nothing selected");
            select_scout(&mut gm, &mut session);
            frame(&mut gm, &mut session, 0.5);
            check(&gm, &session, "a selection");
            key(&mut gm, &mut session, Command::Panel);
            check(&gm, &session, "the inspector");
            key(&mut gm, &mut session, Command::Panel);
            frame(&mut gm, &mut session, 0.1);
            check(&gm, &session, "the world panel");
            key(&mut gm, &mut session, Command::Panel);
            key(&mut gm, &mut session, Command::Help);
            assert!(gm.help_open());
            check(&gm, &session, "the keys panel");
            key(&mut gm, &mut session, Command::Help);
            key(&mut gm, &mut session, Command::Place);
            check(&gm, &session, "the catalog");
            let row = screen(&gm, &session)
                .row("prefab:crate")
                .unwrap()
                .area
                .centre();
            click(
                &mut gm,
                &mut session,
                [f64::from(row[0]), f64::from(row[1])],
            );
            assert!(gm.hud().title.contains("placing crate"));
            check(&gm, &session, "a ghost");
            // The same with the player's text size at its most.
            gm.set_text_scale(2.0);
            check(&gm, &session, "a ghost, text size 2");
            gm.set_text_scale(f64::NAN);
            check(&gm, &session, "a ghost, a text size that is not one: 1");
            // Not a size, or the camera down: no screen.
            assert!(
                gm.panels(
                    session.current_world(),
                    [0.0, 540.0],
                    None,
                    &session.texts()
                )
                .is_none()
            );
            assert!(
                gm.panels(
                    session.current_world(),
                    [f64::NAN, 540.0],
                    None,
                    &session.texts()
                )
                .is_none()
            );
            key(&mut gm, &mut session, Command::Toggle);
            assert!(gm.state() == State::Playing);
            assert!(
                gm.panels(session.current_world(), size, None, &session.texts())
                    .is_none()
            );
        }
    }

    #[test]
    fn the_chips_are_what_can_be_done_now_and_only_that_with_the_host_s_keys() {
        let (mut gm, mut session) = directing();
        // Nothing selected: place, play, the badges chip, and the keys chip last, both
        // unbound by default (a pack or the player binds them).
        assert_eq!(
            chip_ids(&gm, &session),
            [
                "mouse.select",
                "gm_place",
                "game_master",
                "gm_badges",
                "gm_help",
                "gm_redo",
                "gm_undo",
            ]
        );
        assert_eq!(
            chip(&gm, &session, "chip:gm_place"),
            ("Tab".into(), "false".into())
        );
        assert_eq!(
            chip(&gm, &session, "chip:gm_help"),
            (String::new(), "false".into())
        );
        assert_eq!(chip_said(&gm, &session, "chip:gm_help").0, "keys");
        assert_eq!(
            chip(&gm, &session, "chip:gm_badges"),
            (String::new(), "false".into())
        );
        assert_eq!(chip_said(&gm, &session, "chip:gm_badges").0, "badges");
        // The take-back chips are there, dim, with nothing to take back.
        assert_eq!(
            chip(&gm, &session, "chip:gm_undo"),
            ("Z".into(), "true".into())
        );
        assert_eq!(
            chip(&gm, &session, "chip:gm_redo"),
            ("Y".into(), "true".into())
        );
        // A selection: the row of the sketch, the formation chip in the formation of the next order.
        select_scout(&mut gm, &mut session);
        assert_eq!(
            chip_ids(&gm, &session),
            [
                "mouse.select",
                "mouse.move",
                "gm_hold",
                "gm_patrol",
                "gm_formation",
                "gm_group",
                "gm_take_over",
                "gm_badges",
                "gm_help",
                "gm_redo",
                "gm_undo",
            ]
        );
        let (cap, _) = chip(&gm, &session, "chip:mouse.select");
        assert_eq!(
            cap, "LMB",
            "a mouse chip says the button, not an action's key"
        );
        assert_eq!(chip_said(&gm, &session, "chip:gm_formation").0, "none");
        key(&mut gm, &mut session, Command::Formation);
        assert_eq!(chip_said(&gm, &session, "chip:gm_formation").0, "line");
        assert_eq!(chip_said(&gm, &session, "chip:mouse.move").0, "move");
        // A patrol under way: a point, send, cancel.
        key(&mut gm, &mut session, Command::Patrol);
        assert_eq!(
            chip_ids(&gm, &session),
            [
                "mouse.point",
                "gm_confirm",
                "mouse.cancel",
                "gm_badges",
                "gm_help",
                "gm_redo",
                "gm_undo"
            ]
        );
        assert_eq!(
            chip(&gm, &session, "chip:gm_confirm"),
            ("Enter".into(), "false".into())
        );
        key(&mut gm, &mut session, Command::Help);
        assert!(chip_ids(&gm, &session).contains(&"mouse.cancel".to_string()));
        // The list: take, cancel; the ghost: place, keep, turn, turn, cancel.
        gm.cancel(session.current_world());
        key(&mut gm, &mut session, Command::Place);
        assert_eq!(
            chip_ids(&gm, &session),
            [
                "gm_confirm",
                "mouse.cancel",
                "gm_badges",
                "gm_help",
                "gm_redo",
                "gm_undo"
            ]
        );
        let row = screen(&gm, &session)
            .row("prefab:crate")
            .unwrap()
            .area
            .centre();
        click(
            &mut gm,
            &mut session,
            [f64::from(row[0]), f64::from(row[1])],
        );
        let ids = chip_ids(&gm, &session);
        assert_eq!(
            ids[..7],
            [
                "mouse.place",
                "mouse.keep",
                "gm_rotate",
                "mouse.turn",
                "mouse.cancel",
                "gm_badges",
                "gm_help"
            ],
            "{ids:?}"
        );
        assert_eq!(
            chip_said(&gm, &session, "chip:gm_rotate"),
            ("turn 90°".into(), String::new())
        );
        assert_eq!(chip_said(&gm, &session, "chip:mouse.turn").0, "turn 15°");
        assert_eq!(
            chip(&gm, &session, "chip:mouse.keep"),
            ("Shift".into(), "false".into())
        );
        // The host's bindings show: a rebound hold, and a bound keys action.
        let map = rebound();
        gm.set_key_labels(KeyCaps::of(&map));
        gm.cancel(session.current_world());
        select_scout(&mut gm, &mut session);
        assert_eq!(
            chip(&gm, &session, "chip:gm_hold"),
            ("J".into(), "false".into())
        );
        assert_eq!(
            chip(&gm, &session, "chip:gm_help"),
            ("F2".into(), "false".into())
        );
    }

    #[test]
    fn a_chip_s_click_is_its_key_s_command_and_the_journal_line_says_it() {
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        assert!(
            gm.journal_line().is_none(),
            "nothing was sent by the screen yet"
        );
        // The hold chip: a click sends the hold the H key sends.
        let at = centre(&gm, &session, "chip:gm_hold");
        assert!(click(&mut gm, &mut session, at).is_empty());
        let entries = &session.journal().unwrap().entries;
        let last = entries.last().unwrap();
        assert_eq!(last.command, "gm.order");
        assert_eq!(last.params["order"], "hold");
        assert_eq!(last.params["entity"], json!([scout(&session).0]));
        let line = gm.journal_line().expect("the journal line").clone();
        assert_eq!(line.tick, last.tick);
        assert_eq!(line.command, "gm.order");
        assert_eq!(
            line.line(),
            format!("T{} · gm.order · 1 character holds", last.tick)
        );
        assert_eq!(
            gm.hud().journal,
            line.line(),
            "the page's corner has the same line"
        );
        // The same as the key: a right-click's move is the journal's own entry, with its point.
        let before = entries.len();
        let [x, y] = pixel(
            &gm.camera().unwrap(),
            gamecraft_math::DVec3::new(2.0, 0.0, -6.0),
            SIZE,
        )
        .unwrap();
        cursor(&mut gm, &mut session, [x, y]);
        button(&mut gm, &mut session, Input::MouseRight, true);
        button(&mut gm, &mut session, Input::MouseRight, false);
        let entries = &session.journal().unwrap().entries;
        assert_eq!(entries.len(), before + 1, "one command, no ask between");
        assert_eq!(entries.last().unwrap().command, "gm.order");
        let line = gm.journal_line().unwrap().clone();
        assert_eq!(line.text, "1 character moves to (2, -6)");
        // A frame reads the panel (gm.overview, the mode's own ask): the line stays.
        let said = line.line();
        frame(&mut gm, &mut session, 0.5);
        assert_eq!(gm.journal_line().unwrap().line(), said);
        // The line is in the picture, whole, then fades out over the last half second of four.
        let row = screen(&gm, &session)
            .row("journal")
            .cloned()
            .expect("the line is shown");
        let PanelRowKind::Journal {
            alpha,
            warning,
            head,
            ..
        } = row.kind
        else {
            panic!("not the journal line");
        };
        assert!(!warning);
        assert_eq!(head, format!("T{} · gm.order · ", line.tick));
        assert!((alpha - 1.0).abs() < 1e-6);
        // Three seconds on it begins to go: at 3.8 it is two fifths opaque.
        frame(&mut gm, &mut session, 3.3);
        let row = screen(&gm, &session)
            .row("journal")
            .cloned()
            .expect("still shown, fading");
        let PanelRowKind::Journal { alpha, .. } = row.kind else {
            panic!("not the journal line");
        };
        assert!((alpha - 0.4).abs() < 0.05, "{alpha}");
        frame(&mut gm, &mut session, 0.5);
        assert!(
            screen(&gm, &session).row("journal").is_none(),
            "gone after four seconds"
        );
        assert_eq!(
            gm.hud().journal,
            said,
            "the text keeps it until the next command"
        );
        // A mouse chip takes no click: a press on `LMB select` selects nothing and sends nothing.
        let sent = session.journal().unwrap().entries.len();
        let at = centre(&gm, &session, "chip:mouse.select");
        click(&mut gm, &mut session, at);
        assert_eq!(session.journal().unwrap().entries.len(), sent);
        assert_eq!(gm.selection().len(), 1);
    }

    #[test]
    fn a_refusal_stays_in_the_journal_line_as_a_warning() {
        let (mut gm, mut session) = directing();
        // Nothing plays and nothing was taken back: the redo key's `edit.redo` is refused,
        // and the refusal is the journal line until the next command.
        session.run("sim.stop", &json!({})).unwrap();
        key(&mut gm, &mut session, Command::Redo);
        let line = gm.journal_line().expect("the refusal is shown").clone();
        assert!(line.warning);
        assert_eq!(line.command, "");
        assert!(line.text.contains("nothing to redo"), "{}", line.text);
        assert_eq!(line.head(), "");
        assert_eq!(gm.hud().journal, line.text);
        frame(&mut gm, &mut session, 10.0);
        let row = screen(&gm, &session)
            .row("journal")
            .cloned()
            .expect("a refusal stays");
        assert!(
            matches!(row.kind, PanelRowKind::Journal { warning: true, alpha, .. } if alpha == 1.0)
        );
    }

    #[test]
    fn z_and_y_and_the_chips_send_edit_undo_and_edit_redo_by_id_while_nothing_plays() {
        let (mut gm, mut session) = directing();
        // Nothing plays: the history is the document's own, and the keys are the engine's
        // commands (`edit_cmds.rs`, 2026-12-11) as every other key's are, not the session's
        // methods. One change of the document stands behind them.
        session.run("sim.stop", &json!({})).unwrap();
        let before = session.document().clone();
        session
            .run(
                "prefab.spawn",
                &json!({"prefab": "crate", "position": [8.0, 0.0, -4.0]}),
            )
            .unwrap();
        let after = session.document().clone();
        // The timer the world was given before the run is a step behind it already.
        let behind = session.undo_left();
        key(&mut gm, &mut session, Command::Redo);
        assert!(
            gm.journal_line().unwrap().text.contains("nothing to redo"),
            "nothing can be done again yet"
        );
        let _ = gm.take_told();
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(*session.document(), before, "Z took the change back");
        assert_eq!((session.undo_left(), session.redo_left()), (behind - 1, 1));
        // The journal line is the command's, as it is for every command the mode sends.
        let line = gm.journal_line().expect("the journal line").clone();
        assert_eq!((line.command.as_str(), line.warning), ("edit.undo", false));
        assert_eq!(line.text, "taken back");
        assert_eq!(line.head(), "T0 · edit.undo · ");
        assert!(
            gm.take_told()
                .join("\n")
                .contains("Game master: edit.undo."),
            "told"
        );
        // Y does it again by id.
        key(&mut gm, &mut session, Command::Redo);
        assert_eq!(*session.document(), after, "Y did the change again");
        assert_eq!(
            gm.journal_line().unwrap().command,
            "edit.redo",
            "the journal shows it"
        );
        // The chips are the keys: a click on the undo chip sends the same command.
        let at = centre(&gm, &session, "chip:gm_undo");
        click(&mut gm, &mut session, at);
        assert_eq!(*session.document(), before);
        assert_eq!(gm.journal_line().unwrap().command, "edit.undo");
        let at = centre(&gm, &session, "chip:gm_redo");
        click(&mut gm, &mut session, at);
        assert_eq!(*session.document(), after);
        // A refusal is the engine's own sentence, which names the command as every command's
        // does (the session's method said `undo: there is nothing to undo`). The whole
        // history goes first, the timer's step too.
        let left = session.undo_left();
        session.run("edit.undo", &json!({"steps": left})).unwrap();
        assert!(!session.can_undo());
        let _ = gm.take_told();
        key(&mut gm, &mut session, Command::Undo);
        let line = gm.journal_line().expect("the refusal is shown").clone();
        assert!(line.warning, "{line:?}");
        assert_eq!(line.command, "");
        assert_eq!(line.text, "edit.undo: there is nothing to undo");
        assert_eq!(gm.hud().journal, line.text);
    }

    #[test]
    fn the_take_back_chips_say_what_and_how_many_and_a_click_takes_it_back() {
        let (mut gm, mut session) = directing();
        // A crate is placed: the undo chip says what, the redo chip nothing (dim).
        key(&mut gm, &mut session, Command::Place);
        let row = screen(&gm, &session)
            .row("prefab:crate")
            .unwrap()
            .area
            .centre();
        click(
            &mut gm,
            &mut session,
            [f64::from(row[0]), f64::from(row[1])],
        );
        click_world(
            &mut gm,
            &mut session,
            gamecraft_math::DVec3::new(8.0, 0.0, -4.0),
        );
        assert_eq!(gm.arrange().depth(), (1, 0));
        assert_eq!(
            chip(&gm, &session, "chip:gm_undo"),
            ("Z".into(), "false".into())
        );
        assert_eq!(
            chip_said(&gm, &session, "chip:gm_undo"),
            ("take back".into(), "· Crate placed".into())
        );
        assert_eq!(
            chip(&gm, &session, "chip:gm_redo"),
            ("Y".into(), "true".into())
        );
        assert_eq!(chip_said(&gm, &session, "chip:gm_redo").1, "");
        let crates = session.current_world().prefab_instances("crate").len();
        assert_eq!(crates, 1);
        // A click on the undo chip is the undo key: the crate is taken back with a command,
        // the journal line says which, and the redo chip says what was taken back.
        let at = centre(&gm, &session, "chip:gm_undo");
        click(&mut gm, &mut session, at);
        assert_eq!(session.current_world().prefab_instances("crate").len(), 0);
        assert_eq!(gm.arrange().depth(), (0, 1));
        assert_eq!(gm.journal_line().unwrap().command, "entity.remove_many");
        assert_eq!(gm.journal_line().unwrap().text, "1 removed");
        assert_eq!(
            chip(&gm, &session, "chip:gm_undo"),
            ("Z".into(), "true".into())
        );
        // The redo chip says what it brings back, as it was first done.
        assert_eq!(
            chip_said(&gm, &session, "chip:gm_redo"),
            ("again".into(), "· Crate placed".into())
        );
        // The redo chip does it again.
        let at = centre(&gm, &session, "chip:gm_redo");
        click(&mut gm, &mut session, at);
        assert_eq!(session.current_world().prefab_instances("crate").len(), 1);
        assert_eq!(gm.arrange().depth(), (1, 0));
        assert_eq!(chip_said(&gm, &session, "chip:gm_undo").1, "· Crate placed");
        // A selection dragged: one moved or turned.
        click_world(
            &mut gm,
            &mut session,
            gamecraft_math::DVec3::new(8.0, 0.5, -4.0),
        );
        frame(&mut gm, &mut session, 1.0);
        let on = pixel(
            &gm.camera().unwrap(),
            gamecraft_math::DVec3::new(8.0, 0.5, -4.0),
            SIZE,
        )
        .unwrap();
        let to = pixel(
            &gm.camera().unwrap(),
            gamecraft_math::DVec3::new(8.0, 0.5, -2.0),
            SIZE,
        )
        .unwrap();
        cursor(&mut gm, &mut session, on);
        button(&mut gm, &mut session, Input::MouseLeft, true);
        cursor(&mut gm, &mut session, to);
        button(&mut gm, &mut session, Input::MouseLeft, false);
        assert!(gm.arrange().depth().0 >= 2);
        assert_eq!(
            chip_said(&gm, &session, "chip:gm_undo").1,
            "· 1 moved or turned"
        );
        // A character removed: 1 removed, with its name when it was one.
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Delete);
        assert_eq!(
            chip_said(&gm, &session, "chip:gm_undo").1,
            "· Scout removed"
        );
    }

    #[test]
    fn the_keys_panel_lists_the_mode_s_actions_with_their_keys_and_one_panel_of_the_left_at_a_time()
    {
        let (mut gm, mut session) = directing();
        let ids = |gm: &Gm, session: &Session| -> Vec<String> {
            screen(gm, session)
                .panels
                .iter()
                .flat_map(|p| p.rows.iter())
                .map(|r| r.id.clone())
                .collect()
        };
        // The keys chip (unbound by default) opens it; it lists the game master's actions.
        assert!(!gm.help_open());
        let at = centre(&gm, &session, "chip:gm_help");
        click(&mut gm, &mut session, at);
        assert!(gm.help_open());
        let page = |gm: &Gm, session: &Session| -> Vec<String> {
            screen(gm, session)
                .panels
                .iter()
                .find(|p| p.title == "keys")
                .unwrap()
                .rows
                .iter()
                .filter(|r| r.id.starts_with("key:"))
                .map(|r| r.id.trim_start_matches("key:").to_string())
                .collect()
        };
        let first_page = page(&gm, &session);
        let actions: Vec<&str> = gamecraft_engine::controls::ACTIONS
            .iter()
            .filter(|a| a.group == gamecraft_engine::controls::Group::GameMaster)
            .map(|a| a.id.as_ref())
            .collect();
        // Its rows are every action of the group, once each and in the registry's order; the
        // words wrap whole, so at this size some pages hold fewer rows than the first.
        let [x, y] = {
            let panel = screen(&gm, &session)
                .panels
                .into_iter()
                .find(|p| p.title == "keys")
                .unwrap();
            [
                f64::from(panel.area.x + panel.area.w * 0.5),
                f64::from(panel.area.y + panel.area.h * 0.5),
            ]
        };
        cursor(&mut gm, &mut session, [x, y]);
        let mut listed = first_page.clone();
        let mut last_page = Vec::new();
        for _ in 0..actions.len() {
            let before = page(&gm, &session);
            send(&mut gm, &mut session, Event::Wheel(false));
            let after = page(&gm, &session);
            if after == before {
                break;
            }
            last_page = after.clone();
            for id in after {
                if !listed.contains(&id) {
                    listed.push(id);
                }
            }
        }
        assert_eq!(listed, actions, "every action of the group, once");
        let keys = |gm: &Gm, session: &Session| -> gamecraft_render::panel::Panel {
            screen(gm, session)
                .panels
                .into_iter()
                .find(|p| p.title == "keys")
                .unwrap()
        };
        // The last page is full to the end, and the wheel up goes back to the first.
        let last = keys(&gm, &session);
        assert!(
            last_page.len() >= 2 && last_page.last().is_some_and(|id| id == "gm_panel_sides"),
            "{last_page:?}"
        );
        assert!(
            last.rows.iter().any(|r| r.id == "key:gm_help"),
            "the last actions are shown: {:?}",
            last.rows
        );
        for _ in 0..actions.len() {
            let before = page(&gm, &session);
            send(&mut gm, &mut session, Event::Wheel(true));
            if page(&gm, &session) == before {
                break;
            }
        }
        assert_eq!(page(&gm, &session), first_page, "back at the first page");
        let keys = keys(&gm, &session);
        let hold = keys.rows.iter().find(|r| r.id == "key:gm_hold").unwrap();
        // The group's name before every action is not said in a panel of that group's: the
        // words alone wrap whole. The head is over them, with the keys lit.
        assert_eq!(hold.text, "hold where they stand");
        assert_eq!(hold.detail, "H");
        let help = keys.rows.iter().find(|r| r.id == "key:gm_help");
        assert!(help.is_none(), "not on the first page: {help:?}");
        assert!(matches!(hold.kind, PanelRowKind::Wrapped));
        assert!(keys.rows.iter().any(|r| r.id == "head"));
        // Opening the inspector closes it, and the other way round. (The pointer leaves the
        // panel: the pages start at the first row again.)
        let [x, y] = [SIZE[0] * 0.6, SIZE[1] * 0.5];
        cursor(&mut gm, &mut session, [x, y]);
        key(&mut gm, &mut session, Command::Panel);
        assert!(!gm.help_open());
        assert!(ids(&gm, &session).iter().any(|id| id.starts_with("row:")));
        let _ = ids(&gm, &session);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Help);
        assert!(gm.help_open());
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        assert!(!gm.help_open() && ids(&gm, &session).iter().any(|id| id.starts_with("row:")));
        // The host's bindings are the keys panel's (on its last page).
        gm.set_key_labels(KeyCaps::of(&rebound()));
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Help);
        let [x, y] = {
            let panel = screen(&gm, &session)
                .panels
                .into_iter()
                .find(|p| p.title == "keys")
                .unwrap();
            [
                f64::from(panel.area.x + panel.area.w * 0.5),
                f64::from(panel.area.y + panel.area.h * 0.5),
            ]
        };
        cursor(&mut gm, &mut session, [x, y]);
        for _ in 0..actions.len() {
            let before = page(&gm, &session);
            send(&mut gm, &mut session, Event::Wheel(false));
            if page(&gm, &session) == before {
                break;
            }
        }
        let frame = screen(&gm, &session);
        let help = frame
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .find(|r| r.id == "key:gm_help")
            .unwrap();
        assert_eq!(help.detail, "F2");
    }

    #[test]
    fn the_inspector_and_the_world_panel_are_plain_rows_and_a_row_is_chosen() {
        let (mut gm, mut session) = directing();
        // Nothing to inspect: the panel says so, in one row.
        key(&mut gm, &mut session, Command::Panel);
        let layout = screen(&gm, &session);
        let panel = layout
            .panels
            .iter()
            .find(|p| p.title == "inspector")
            .unwrap();
        let own: Vec<&PanelRow> = panel
            .rows
            .iter()
            .filter(|r| r.id.starts_with("row:"))
            .collect();
        assert_eq!(own.len(), 1, "{:?}", panel.rows);
        assert_eq!(own[0].id, "row:none");
        assert_eq!(own[0].text, "Select something to inspect it.");
        assert!(layout.row("row:none").is_some());
        // The head is over that row and the foot line under it.
        assert_eq!(panel.rows[0].id, "head");
        assert_eq!(panel.rows.last().unwrap().id, "foot");
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        // A character selected: its attributes as controls, the chosen row marked.
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        let rows = |gm: &Gm, session: &Session| -> Vec<(String, String, bool)> {
            screen(gm, session)
                .panels
                .iter()
                .flat_map(|p| p.rows.iter())
                .filter(|r| r.id.starts_with("row:"))
                .map(|r| {
                    let chosen = matches!(&r.kind, PanelRowKind::Control { focused: true, .. });
                    (r.text.clone(), r.detail.clone(), chosen)
                })
                .collect()
        };
        let shown = rows(&gm, &session);
        assert!(shown.len() >= 4, "{shown:?}");
        // The rows are the inspector's own: the entity with its id, the name as a field.
        assert!(
            shown
                .iter()
                .any(|(label, value, _)| label == "Name" && value == "Scout"),
            "{shown:?}"
        );
        assert!(
            shown
                .iter()
                .any(|(label, value, _)| label == "Entity" && value.contains("entity 1")),
            "{shown:?}"
        );
        assert!(shown.iter().any(|(label, ..)| label == "Side"), "{shown:?}");
        assert!(
            shown.iter().any(|(.., chosen)| *chosen),
            "a row is the one the keys act on"
        );
        // The down key moves the mark; a click on a row chooses it.
        let marked = |gm: &Gm, session: &Session| -> usize {
            rows(gm, session)
                .iter()
                .position(|(.., chosen)| *chosen)
                .unwrap()
        };
        let before = marked(&gm, &session);
        key(&mut gm, &mut session, Command::ListDown);
        assert_ne!(marked(&gm, &session), before);
        let at = centre(&gm, &session, "row:0");
        click(&mut gm, &mut session, at);
        assert_eq!(marked(&gm, &session), 0);
        // The world panel: the mode's overview as rows, the first the one the keys act on.
        key(&mut gm, &mut session, Command::Panel);
        frame(&mut gm, &mut session, 0.1);
        let layout = screen(&gm, &session);
        let world = layout.panels.iter().find(|p| p.title == "world").unwrap();
        assert!(!world.rows.is_empty());
        // (The head is over the rows and the foot line under them: the panel's own rows are
        // the ones named `row:`.)
        assert_eq!(world.rows[0].id, "head");
        assert_eq!(world.rows.last().unwrap().id, "foot");
        let chosen: Vec<usize> = world
            .rows
            .iter()
            .filter(|r| r.id.starts_with("row:"))
            .enumerate()
            .filter_map(|(i, r)| match &r.kind {
                PanelRowKind::Control { focused: true, .. } => Some(i),
                PanelRowKind::Control { focused: false, .. } => None,
                other => panic!("a control row: {other:?}"),
            })
            .collect();
        assert_eq!(chosen, [0]);
        let labels: Vec<&str> = world.rows.iter().map(|r| r.text.as_str()).collect();
        assert!(
            labels.contains(&"Rain") && labels.contains(&"Timer `bell`"),
            "{labels:?}"
        );
    }

    #[test]
    fn the_top_strip_says_the_mode_the_clock_and_the_flight_and_its_segments_open_the_panels() {
        let (mut gm, mut session) = directing();
        gm.set_paused(true);
        // A frame reads the ground under the camera: the strip says how high it flies.
        frame(&mut gm, &mut session, 0.1);
        let [left, middle, right] = gm.strip_texts(&session.texts());
        assert_eq!(left, "Game master · free camera");
        assert_eq!(middle, "14:00 · paused · rain 0 % · mist 0 %", "{middle}");
        assert!(right.starts_with("5 m · 20 m/s"), "{right}");
        assert!(!right.contains("·  ·"));
        // A frame reads the state hash: the first eight signs, at the end of the strip.
        frame(&mut gm, &mut session, 0.1);
        let [_, _, right] = gm.strip_texts(&session.texts());
        let hash = right.rsplit(" · ").next().unwrap();
        assert_eq!(hash.len(), 8, "{right}");
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{hash}");
        assert_eq!(gm.hud().strip.len(), 2);
        // The flight follows the camera; a ghost, a patrol, a selection say what is under way.
        gm.set_paused(false);
        key(&mut gm, &mut session, Command::Place);
        let row = screen(&gm, &session)
            .row("prefab:crate")
            .unwrap()
            .area
            .centre();
        click(
            &mut gm,
            &mut session,
            [f64::from(row[0]), f64::from(row[1])],
        );
        assert!(gm.strip_texts(&session.texts())[0].contains("placing crate"));
        gm.cancel(session.current_world());
        select_scout(&mut gm, &mut session);
        assert_eq!(
            gm.strip_texts(&session.texts())[0],
            "Game master · 1 selected"
        );
        key(&mut gm, &mut session, Command::Patrol);
        assert_eq!(
            gm.strip_texts(&session.texts())[0],
            "Game master · patrol: 0 points"
        );
        assert!(gm.patrol.is_some());
        // The strip is three segments; the left opens the inspector (a patrol: calls it off).
        let ids: Vec<String> = screen(&gm, &session)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .map(|r| r.id.clone())
            .collect();
        assert!(ids.contains(&"strip:mode".to_string()));
        assert!(ids.contains(&"strip:world".to_string()));
        assert!(ids.contains(&"strip:flight".to_string()));
        let at = centre(&gm, &session, "strip:mode");
        click(&mut gm, &mut session, at);
        assert!(
            gm.patrol.is_none(),
            "the strip's left segment calls a patrol off"
        );
        let at = centre(&gm, &session, "strip:mode");
        click(&mut gm, &mut session, at);
        assert!(
            screen(&gm, &session).row("row:0").is_some(),
            "the inspector"
        );
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        // The middle segment opens the world panel.
        let at = centre(&gm, &session, "strip:world");
        click(&mut gm, &mut session, at);
        frame(&mut gm, &mut session, 0.1);
        assert!(
            screen(&gm, &session)
                .panels
                .iter()
                .any(|p| p.title == "world"),
            "the world panel"
        );
        click(&mut gm, &mut session, at);
        assert!(
            screen(&gm, &session)
                .panels
                .iter()
                .all(|p| p.title != "world")
        );
    }

    #[test]
    fn the_screen_speaks_the_language_in_use() {
        let (mut gm, mut session) = directing();
        session
            .run("ui.setting", &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}))
            .unwrap();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Help);
        let frame = screen(&gm, &session);
        let keys = frame
            .panels
            .iter()
            .find(|p| p.title == "toetsen")
            .expect("toetsen");
        let hold = keys.rows.iter().find(|r| r.id == "key:gm_hold").unwrap();
        assert_eq!(
            (hold.text.as_str(), hold.detail.as_str()),
            ("ter plaatse houden", "H")
        );
        key(&mut gm, &mut session, Command::Help);
        assert_eq!(chip_said(&gm, &session, "chip:gm_hold").0, "vasthouden");
        assert_eq!(chip_said(&gm, &session, "chip:gm_help").0, "toetsen");
        let [left, _, _] = gm.strip_texts(&session.texts());
        assert_eq!(left, "Spelleider · 1 geselecteerd");
        // The journal line is a sentence of the language too.
        let at = centre(&gm, &session, "chip:gm_hold");
        click(&mut gm, &mut session, at);
        let line = gm.journal_line().unwrap().clone();
        assert!(line.text.contains("1 personage"), "{}", line.text);
        assert_eq!(gm.hud().journal, line.line());
        // Every text of the screen is one of the language's: none still says the key it asked.
        for row in screen(&gm, &session)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
        {
            // (The foot line ends its sentences with a dot.)
            if row.id != "foot" {
                assert!(!row.text.contains('.'), "a key leaked: {:?}", row.text);
            }
        }
    }

    // ---- the controls (card 4) ----

    /// The id of the left panel's row whose label is `label`.
    fn id_of(gm: &Gm, session: &Session, label: &str) -> String {
        screen(gm, session)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .find(|r| r.id.starts_with("row:") && r.text == label)
            .map(|r| r.id.clone())
            .unwrap_or_else(|| panic!("no row {label}"))
    }

    /// The caps of the left panel of `title`.
    fn caps_of(gm: &Gm, session: &Session, title: &str) -> f32 {
        screen(gm, session)
            .panels
            .iter()
            .find(|p| p.title == title)
            .unwrap_or_else(|| panic!("the {title} panel"))
            .caps
    }

    /// The journal entries of `command` since `before`.
    fn sent(session: &Session, before: usize, command: &str) -> Vec<Value> {
        session
            .journal()
            .unwrap()
            .entries
            .iter()
            .skip(before)
            .filter(|e| e.command == command)
            .map(|e| e.params.clone())
            .collect()
    }

    fn entries(session: &Session) -> usize {
        session.journal().map_or(0, |j| j.entries.len())
    }

    /// The journal's entries since `before` that change something, as `command params` (the
    /// mode's own asks pass).
    fn changes(session: &Session, before: usize) -> Vec<String> {
        session
            .journal()
            .map(|j| {
                j.entries
                    .iter()
                    .skip(before)
                    .filter(|e| !matches!(e.command.as_str(), "gm.overview" | "prefab.list"))
                    .map(|e| format!("{} {}", e.command, e.params))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn control_of(gm: &Gm, session: &Session, id: &str) -> (String, String, panel::Control, bool) {
        let frame = screen(gm, session);
        let row = frame
            .row(id)
            .unwrap_or_else(|| {
                panic!(
                    "{id}: {:?}",
                    frame
                        .panels
                        .iter()
                        .map(|p| {
                            (
                                p.title.clone(),
                                p.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
                            )
                        })
                        .collect::<Vec<_>>()
                )
            })
            .clone();
        match row.kind {
            PanelRowKind::Control { focused, control } => (row.text, row.detail, control, focused),
            other => panic!("{id} is not a control: {other:?}"),
        }
    }

    #[test]
    fn the_inspector_and_the_world_panel_are_drawn_as_controls_in_the_language_in_use() {
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        // The entity said; the name a field; the side a segment per side (no side alone
        // here), the one in use lit; the first row wears the ring.
        let (label, said, control, focused) = control_of(&gm, &session, "row:0");
        assert_eq!(
            (label.as_str(), said.as_str()),
            ("Entity", "Scout · entity 1")
        );
        assert_eq!(control, panel::Control::Readout);
        assert!(focused, "the ring is on the first row");
        let (label, text, control, focused) = control_of(&gm, &session, "row:1");
        assert_eq!((label.as_str(), text.as_str()), ("Name", "Scout"));
        assert_eq!(control, panel::Control::Field { caret: None });
        assert!(!focused);
        let (_, _, control, _) = control_of(&gm, &session, "row:2");
        assert_eq!(
            control,
            panel::Control::Segmented {
                segments: vec!["no side".into()],
                lit: Some(0),
            }
        );
        // The ring follows the keys; a slider's knob is where its value is, the wind a dial.
        key(&mut gm, &mut session, Command::ListDown);
        assert!(
            control_of(&gm, &session, "row:1").3,
            "the ring is on the name"
        );
        assert!(!control_of(&gm, &session, "row:0").3);
        key(&mut gm, &mut session, Command::Panel);
        frame(&mut gm, &mut session, 0.1);
        let (_, said, control, _) = control_of(&gm, &session, "row:0");
        assert_eq!(said, "14:00");
        assert_eq!(
            control,
            panel::Control::Slider {
                share: 14.0 / 24.0,
                drag: false
            }
        );
        let (_, said, control, _) = control_of(&gm, &session, "row:1");
        assert_eq!(said, "0 %");
        assert_eq!(
            control,
            panel::Control::Slider {
                share: 0.0,
                drag: false
            }
        );
        let (_, _, control, _) = control_of(&gm, &session, "row:4");
        let speed = session.current_world().environment.wind_speed_mps;
        let share = (speed / 40.0) as f32;
        let deg = session.current_world().environment.wind_direction_deg as f32;
        assert_eq!(
            control,
            panel::Control::Dial {
                deg,
                drag: false,
                share,
                sliding: false
            }
        );
        let (label, _, control, _) =
            control_of(&gm, &session, &id_of(&gm, &session, "Timer `bell`"));
        assert_eq!(label, "Timer `bell`");
        assert_eq!(control, panel::Control::Button);
        // Every row is as many lines as its control needs, and stays in its panel.
        let layout = screen(&gm, &session);
        let world = layout.panels.iter().find(|p| p.title == "world").unwrap();
        let caps = world.caps;
        for row in world.rows.iter().filter(|r| r.id.starts_with("row:")) {
            let (_, _, control, _) = control_of(&gm, &session, &row.id);
            let lines = panel::lines_in(&row.area, caps);
            let shown = panel::control_lines(
                &gm.screen.measure,
                row.area.w,
                caps,
                &row.text,
                &row.detail,
                &control,
            );
            let _ = shown;
            assert!(
                (row.area.h - caps * (2.0 * lines as f32 - 0.08)).abs() < 0.01,
                "a row is its lines: {:?}",
                row
            );
            assert!(
                row.area.y >= world.area.y
                    && row.area.y + row.area.h <= world.area.y + world.area.h + 0.01,
                "{:?}",
                row
            );
        }
        // In Dutch, every word of the controls is Dutch.
        session
            .run("ui.setting", &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}))
            .unwrap();
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        let (label, _, _, _) = control_of(&gm, &session, "row:1");
        assert_eq!(label, "Regen");
        let (_, said, _, _) = control_of(&gm, &session, "row:4");
        assert_eq!(said, format!("{speed:.0} m/s"));
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        let (label, _, control, _) = control_of(&gm, &session, "row:2");
        assert_eq!(label, "Kant");
        assert_eq!(
            control,
            panel::Control::Segmented {
                segments: vec!["geen kant".into()],
                lit: Some(0)
            }
        );
    }

    #[test]
    fn a_slider_sends_one_command_when_it_is_let_go_and_take_back_takes_it_back() {
        let (mut gm, mut session) = directing();
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        frame(&mut gm, &mut session, 0.1);
        assert_eq!(session.current_world().environment.rain, 0.0);
        let row = screen(&gm, &session).row("row:1").unwrap().clone();
        assert_eq!(row.detail, "0 %");
        let caps = caps_of(&gm, &session, "world");
        let m = gm.measure();
        let track = |row: &PanelRow| panel::track(&m, &row.area, caps, &row.text, &row.detail);
        let on = |track: &Area, share: f32| {
            [
                f64::from(track.x + track.w * share),
                f64::from(track.y + track.h * 0.5),
            ]
        };
        let before = entries(&session);
        // Pressed in the middle: the knob follows the pointer, nothing is sent yet.
        cursor(&mut gm, &mut session, on(&track(&row), 0.5));
        button(&mut gm, &mut session, Input::MouseLeft, true);
        assert_eq!(
            control_of(&gm, &session, "row:1").2,
            panel::Control::Slider {
                share: 0.5,
                drag: true
            }
        );
        assert_eq!(control_of(&gm, &session, "row:1").1, "50 %");
        cursor(&mut gm, &mut session, on(&track(&row), 0.75));
        assert_eq!(control_of(&gm, &session, "row:1").1, "75 %");
        assert_eq!(
            changes(&session, before),
            Vec::<String>::new(),
            "nothing is sent while it is held"
        );
        assert_eq!(session.current_world().environment.rain, 0.0);
        // Let go: one command, the value where it was let go.
        button(&mut gm, &mut session, Input::MouseLeft, false);
        assert_eq!(session.current_world().environment.rain, 0.75);
        assert_eq!(
            sent(&session, before, "environment.set"),
            vec![json!({"rain": 0.75})]
        );
        assert_eq!(
            control_of(&gm, &session, "row:1").2,
            panel::Control::Slider {
                share: 0.75,
                drag: false
            }
        );
        // Let go where it was (the track as it is laid out now): nothing.
        let before = entries(&session);
        let row = screen(&gm, &session).row("row:1").unwrap().clone();
        assert_eq!(row.detail, "75 %");
        click(&mut gm, &mut session, on(&track(&row), 0.75));
        assert_eq!(changes(&session, before), Vec::<String>::new());
        // In play a running world has no history, and stopping it returns to the document as
        // play began: editing, a drag is one command the take back takes back, and the keys
        // step it.
        session.run("sim.stop", &json!({})).unwrap();
        // The panel reads the world again within a second.
        frame(&mut gm, &mut session, 1.1);
        assert_eq!(session.current_world().environment.rain, 0.0);
        let row = screen(&gm, &session).row("row:1").unwrap().clone();
        assert_eq!(row.detail, "0 %");
        click(&mut gm, &mut session, on(&track(&row), 0.25));
        assert_eq!(session.current_world().environment.rain, 0.25);
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(session.current_world().environment.rain, 0.0);
        frame(&mut gm, &mut session, 1.1);
        key(&mut gm, &mut session, Command::More);
        assert_eq!(session.current_world().environment.rain, 0.1);
    }

    #[test]
    fn the_wind_dial_turns_by_a_drag_and_its_speed_slides_beside_it() {
        let (mut gm, mut session) = directing();
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        frame(&mut gm, &mut session, 0.1);
        let row = screen(&gm, &session).row("row:4").unwrap().clone();
        let caps = caps_of(&gm, &session, "world");
        let (_, dial) =
            panel::dial_parts(&gm.screen.measure, &row.area, caps, &row.text, &row.detail);
        let [cx, cy] = dial.centre();
        let r = dial.w * 0.5;
        let before = entries(&session);
        let speed = (session.current_world().environment.wind_speed_mps / 40.0) as f32;
        // East is 90 degrees: a press there turns the arrow while it is held.
        cursor(
            &mut gm,
            &mut session,
            [f64::from(cx + r * 0.8), f64::from(cy)],
        );
        button(&mut gm, &mut session, Input::MouseLeft, true);
        assert_eq!(
            control_of(&gm, &session, "row:4").2,
            panel::Control::Dial {
                deg: 90.0,
                drag: true,
                share: speed,
                sliding: false
            }
        );
        assert_eq!(changes(&session, before), Vec::<String>::new());
        // Dragged to south: 180 degrees, sent once when let go.
        cursor(
            &mut gm,
            &mut session,
            [f64::from(cx), f64::from(cy + r * 0.8)],
        );
        assert_eq!(control_of(&gm, &session, "row:4").1, "180°");
        button(&mut gm, &mut session, Input::MouseLeft, false);
        assert_eq!(
            session.current_world().environment.wind_direction_deg,
            180.0
        );
        assert_eq!(
            sent(&session, before, "environment.set"),
            vec![json!({"wind_direction_deg": 180.0})]
        );
        // The speed beside it: a press on its track sets it.
        let row = screen(&gm, &session).row("row:4").unwrap().clone();
        let (track, _) =
            panel::dial_parts(&gm.screen.measure, &row.area, caps, &row.text, &row.detail);
        let before = entries(&session);
        cursor(
            &mut gm,
            &mut session,
            [
                f64::from(track.x + track.w * 0.5),
                f64::from(track.y + track.h * 0.5),
            ],
        );
        button(&mut gm, &mut session, Input::MouseLeft, true);
        assert_eq!(
            control_of(&gm, &session, "row:4").2,
            panel::Control::Dial {
                deg: 180.0,
                drag: false,
                share: 0.5,
                sliding: true
            }
        );
        button(&mut gm, &mut session, Input::MouseLeft, false);
        assert_eq!(session.current_world().environment.wind_speed_mps, 20.0);
        assert_eq!(
            sent(&session, before, "environment.set"),
            vec![json!({"wind_speed_mps": 20.0})]
        );
        // The keys (the row was chosen by the click): the arrows turn the dial, Shift finely.
        key(&mut gm, &mut session, Command::More);
        assert_eq!(
            session.current_world().environment.wind_direction_deg,
            190.0,
            "rows: {:?} told: {:?}",
            gm.panel_rows(session.current_world()),
            gm.take_told()
        );
        button(&mut gm, &mut session, Input::ShiftLeft, true);
        key(&mut gm, &mut session, Command::More);
        button(&mut gm, &mut session, Input::ShiftLeft, false);
        assert_eq!(
            session.current_world().environment.wind_direction_deg,
            191.0
        );
        // Round the rose: north of 360 is north (the panel reads the world again within a
        // second).
        session
            .run("environment.set", &json!({"wind_direction_deg": 355.0}))
            .unwrap();
        frame(&mut gm, &mut session, 1.1);
        key(&mut gm, &mut session, Command::More);
        assert_eq!(session.current_world().environment.wind_direction_deg, 5.0);
    }

    #[test]
    fn a_click_on_a_segment_or_a_button_sends_its_command() {
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        let row = screen(&gm, &session).row("row:3").unwrap().clone();
        let caps = caps_of(&gm, &session, "inspector");
        let order = vec!["hold".to_string(), "guard".to_string()];
        let segments = panel::segments(
            &gm.screen.measure,
            &row.area,
            caps,
            &row.text,
            &row.detail,
            &order,
        );
        assert_eq!(segments.len(), 2);
        let before = entries(&session);
        let [x, y] = segments[1].centre();
        click(&mut gm, &mut session, [f64::from(x), f64::from(y)]);
        assert_eq!(
            sent(&session, before, "gm.order"),
            vec![json!({"entity": [1], "order": "guard"})]
        );
        assert_eq!(
            control_of(&gm, &session, "row:3").2,
            panel::Control::Segmented {
                segments: order,
                lit: Some(1)
            }
        );
        assert!(
            control_of(&gm, &session, "row:3").3,
            "the click chose the row"
        );
        // The segment in use again: the same order, sent again (a command a click sends).
        let [x, y] = segments[1].centre();
        click(&mut gm, &mut session, [f64::from(x), f64::from(y)]);
        assert_eq!(sent(&session, before, "gm.order").len(), 2);
        // A readout takes no click but takes the ring.
        let before = entries(&session);
        let at = centre(&gm, &session, "row:0");
        click(&mut gm, &mut session, at);
        assert_eq!(changes(&session, before), Vec::<String>::new());
        assert!(control_of(&gm, &session, "row:0").3);
        // A timer's button starts it (the world panel comes after the inspector).
        key(&mut gm, &mut session, Command::Panel);
        frame(&mut gm, &mut session, 0.1);
        assert_eq!(
            control_of(&gm, &session, &id_of(&gm, &session, "Timer `bell`")).1,
            "waits (40 s)"
        );
        let before = entries(&session);
        let at = centre(&gm, &session, &id_of(&gm, &session, "Timer `bell`"));
        click(&mut gm, &mut session, at);
        assert_eq!(
            sent(&session, before, "timer.start"),
            vec![json!({"id": "bell"})]
        );
        assert_eq!(
            control_of(&gm, &session, &id_of(&gm, &session, "Timer `bell`")).1,
            "running, 40 s left"
        );
    }

    #[test]
    fn a_field_is_typed_into_and_the_mode_s_keys_are_silent_until_enter() {
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        key(&mut gm, &mut session, Command::Confirm);
        assert!(gm.is_typing());
        assert_eq!(
            control_of(&gm, &session, "row:1"),
            (
                "Name".into(),
                "Scout".into(),
                panel::Control::Field { caret: Some(5) },
                true
            )
        );
        let before = entries(&session);
        // Typed into: a letter that is a key of the mode does nothing but type.
        send(&mut gm, &mut session, Event::Text("2".into()));
        key(&mut gm, &mut session, Command::Hold);
        key(&mut gm, &mut session, Command::Group);
        key(&mut gm, &mut session, Command::Panel);
        assert!(gm.panel() == crate::Panel::Inspector, "the panel stays");
        assert_eq!(
            changes(&session, before),
            Vec::<String>::new(),
            "no command while typing"
        );
        assert_eq!(control_of(&gm, &session, "row:1").1, "Scout2");
        // The flight is silent too.
        let camera = gm.camera().unwrap().position;
        send(
            &mut gm,
            &mut session,
            Event::Frame(Flight {
                dt_s: 1.0,
                forward: 1.0,
                right: 1.0,
                up: 1.0,
                fast: true,
            }),
        );
        assert_eq!(gm.camera().unwrap().position, camera);
        // Erase and the arrows move the caret; what is typed goes where it is.
        key(&mut gm, &mut session, Command::Erase);
        assert_eq!(control_of(&gm, &session, "row:1").1, "Scout");
        key(&mut gm, &mut session, Command::Less);
        key(&mut gm, &mut session, Command::Less);
        assert_eq!(
            control_of(&gm, &session, "row:1").2,
            panel::Control::Field { caret: Some(3) }
        );
        send(&mut gm, &mut session, Event::Text("u".into()));
        assert_eq!(control_of(&gm, &session, "row:1").1, "Scouut");
        key(&mut gm, &mut session, Command::Erase);
        assert_eq!(control_of(&gm, &session, "row:1").1, "Scout");
        key(&mut gm, &mut session, Command::More);
        key(&mut gm, &mut session, Command::More);
        assert_eq!(
            control_of(&gm, &session, "row:1").2,
            panel::Control::Field { caret: Some(5) }
        );
        send(&mut gm, &mut session, Event::Text("!".into()));
        key(&mut gm, &mut session, Command::Delete);
        assert_eq!(
            control_of(&gm, &session, "row:1").1,
            "Scout!",
            "nothing after the end to delete"
        );
        for _ in 0..6 {
            key(&mut gm, &mut session, Command::Less);
        }
        send(&mut gm, &mut session, Event::Text("X".into()));
        assert_eq!(control_of(&gm, &session, "row:1").1, "XScout!");
        // Enter sends the name: one command, journaled; the field closes.
        key(&mut gm, &mut session, Command::Confirm);
        assert!(!gm.is_typing());
        assert_eq!(
            sent(&session, before, "entity.set"),
            vec![json!({"id": 1, "name": "XScout!"})]
        );
        assert_eq!(
            session
                .current_world()
                .entity(gamecraft_world::EntityId(1))
                .unwrap()
                .name,
            "XScout!"
        );
        assert_eq!(control_of(&gm, &session, "row:1").1, "XScout!");
        // Esc leaves a field as it was.
        key(&mut gm, &mut session, Command::Confirm);
        send(&mut gm, &mut session, Event::Text("zz".into()));
        assert!(gm.is_typing());
        gm.cancel(session.current_world());
        assert!(!gm.is_typing());
        assert_eq!(control_of(&gm, &session, "row:1").1, "XScout!");
        // Enter on the same text sends nothing.
        let before = entries(&session);
        key(&mut gm, &mut session, Command::Confirm);
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(
            changes(&session, before),
            Vec::<String>::new(),
            "the same text sends nothing"
        );
        // In play a running world has no history, and stopping it returns to the document as
        // play began: editing, the take back takes a rename back.
        session.run("sim.stop", &json!({})).unwrap();
        let name = |session: &Session| {
            session
                .current_world()
                .entity(gamecraft_world::EntityId(1))
                .unwrap()
                .name
                .clone()
        };
        assert_eq!(name(&session), "Scout");
        key(&mut gm, &mut session, Command::Confirm);
        send(&mut gm, &mut session, Event::Text("?".into()));
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(name(&session), "Scout?");
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(name(&session), "Scout");
        // A long text is cut at a bound, and the end of it stays in view.
        key(&mut gm, &mut session, Command::Confirm);
        send(&mut gm, &mut session, Event::Text("x".repeat(200)));
        let (_, text, _, _) = control_of(&gm, &session, "row:1");
        assert_eq!(text.chars().count(), 64);
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(
            session
                .current_world()
                .entity(gamecraft_world::EntityId(1))
                .unwrap()
                .name
                .chars()
                .count(),
            64
        );
    }

    #[test]
    fn the_keys_panel_scrolls_and_no_panel_says_how_many_rows_it_hides() {
        let (mut gm, mut session) = directing();
        // A big text: not every action of the keys panel fits.
        gm.set_text_scale(2.0);
        key(&mut gm, &mut session, Command::Help);
        let first = |gm: &Gm, session: &Session| -> String {
            screen(gm, session)
                .panels
                .iter()
                .find(|p| p.title == "keys")
                .unwrap()
                .rows
                .iter()
                .find(|r| r.id.starts_with("key:"))
                .expect("a key's row")
                .id
                .clone()
        };
        let at = first(&gm, &session);
        // The arrows scroll the keys panel.
        key(&mut gm, &mut session, Command::ListDown);
        assert_ne!(first(&gm, &session), at);
        key(&mut gm, &mut session, Command::ListUp);
        assert_eq!(first(&gm, &session), at);
        // The wheel scrolls to the last action; the last page holds what fits of it.
        let keys = |gm: &Gm, session: &Session| -> Vec<String> {
            screen(gm, session)
                .panels
                .iter()
                .find(|p| p.title == "keys")
                .unwrap()
                .rows
                .iter()
                .map(|r| r.id.clone())
                .collect()
        };
        let all = gamecraft_engine::controls::ACTIONS
            .iter()
            .filter(|a| a.group == gamecraft_engine::controls::Group::GameMaster)
            .count();
        let page = keys(&gm, &session);
        assert!(page.len() < all, "{} of {all}", page.len());
        let panel = screen(&gm, &session)
            .panels
            .into_iter()
            .find(|p| p.title == "keys")
            .unwrap();
        let [x, y] = [
            f64::from(panel.area.x + panel.area.w * 0.5),
            f64::from(panel.area.y + panel.area.h * 0.5),
        ];
        let before = keys(&gm, &session);
        cursor(&mut gm, &mut session, [x, y]);
        send(&mut gm, &mut session, Event::Wheel(false));
        assert_ne!(keys(&gm, &session), before);
        for _ in 0..all {
            send(&mut gm, &mut session, Event::Wheel(false));
        }
        let last = keys(&gm, &session);
        assert!(
            last.last().unwrap().starts_with("key:gm_"),
            "the last action is shown"
        );
        assert!(last.len() >= 2, "the last page holds rows: {last:?}");
        // The inspector: the ring stays in view, and nothing says how many rows are hidden.
        gm.set_text_scale(1.0);
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        gm.set_text_scale(2.0);
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..12 {
            key(&mut gm, &mut session, Command::ListDown);
            let layout = screen(&gm, &session);
            let ids: Vec<String> = layout
                .panels
                .iter()
                .flat_map(|p| p.rows.iter())
                .map(|r| r.id.clone())
                .collect();
            let ring: Vec<String> = layout
                .panels
                .iter()
                .flat_map(|p| p.rows.iter())
                .filter_map(|r| match &r.kind {
                    PanelRowKind::Control { focused: true, .. } => Some(r.id.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(ring.len(), 1, "the ring is on a shown row: {ids:?}");
            if seen.last() != Some(&ring[0]) {
                seen.push(ring[0].clone());
            }
            assert!(!ids.iter().any(|id| id == "row:more"), "{ids:?}");
            for p in &layout.panels {
                assert!(
                    f64::from(p.area.y + p.area.h) <= SIZE[1] + 0.01,
                    "{:?}",
                    p.area
                );
            }
        }
        assert!(seen.len() >= 3, "{seen:?}");
    }
    #[test]
    fn the_keys_panel_scrolls_to_its_last_row_in_a_small_window() {
        let (mut gm, mut session) = directing();
        // A small window, 640 x 360, with the text as it comes.
        let size = [640.0, 360.0];
        send(
            &mut gm,
            &mut session,
            Event::Cursor {
                x: 320.0,
                y: 180.0,
                width: size[0],
                height: size[1],
            },
        );
        key(&mut gm, &mut session, Command::Help);
        let page = |gm: &Gm, session: &Session| -> Vec<String> {
            gm.panels(session.current_world(), size, None, &session.texts())
                .expect("the camera is up")
                .panels
                .into_iter()
                .find(|p| p.title == "keys")
                .expect("the keys panel")
                .rows
                .iter()
                .map(|r| r.id.clone())
                .collect()
        };
        let layout = |gm: &Gm, session: &Session| -> PanelFrame {
            gm.panels(session.current_world(), size, None, &session.texts())
                .expect("the camera is up")
        };
        let all = gamecraft_engine::controls::ACTIONS
            .iter()
            .filter(|a| a.group == gamecraft_engine::controls::Group::GameMaster)
            .count();
        let first = page(&gm, &session);
        assert!(first.len() < all, "{} of {all}", first.len());
        for p in layout(&gm, &session).panels {
            assert!(
                p.area.y >= 0.0 && p.area.y + p.area.h <= size[1] as f32 + 0.01,
                "{:?}",
                p.area
            );
        }
        // The wheel scrolls to the end: the last action is shown, and nothing says how many
        // rows are hidden.
        let [x, y] = {
            let panel = layout(&gm, &session)
                .panels
                .into_iter()
                .find(|p| p.title == "keys")
                .unwrap();
            [
                f64::from(panel.area.x + panel.area.w * 0.5),
                f64::from(panel.area.y + panel.area.h * 0.5),
            ]
        };
        send(
            &mut gm,
            &mut session,
            Event::Cursor {
                x,
                y,
                width: size[0],
                height: size[1],
            },
        );
        for _ in 0..all {
            send(&mut gm, &mut session, Event::Wheel(false));
        }
        let last = page(&gm, &session);
        assert!(
            last.last().is_some_and(|id| id.starts_with("key:gm_")),
            "{last:?}"
        );
        assert!(last.len() >= 2, "the last page holds rows: {last:?}");
        assert!(!last.iter().any(|id| id == "row:more"), "{last:?}");
        // The arrows scroll it too.
        key(&mut gm, &mut session, Command::ListUp);
        assert_ne!(page(&gm, &session), last);
    }

    #[test]
    fn tab_commits_a_field_and_moves_the_ring_on() {
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        assert!(
            control_of(&gm, &session, "row:1").3,
            "the ring is on the name"
        );
        key(&mut gm, &mut session, Command::Confirm);
        assert!(gm.is_typing());
        send(&mut gm, &mut session, Event::Text("X".into()));
        let before = session.journal().unwrap().entries.len();
        key(&mut gm, &mut session, Command::Place);
        // Tab is the order of the panel: it commits the field and the ring goes on to the
        // next control.
        assert!(!gm.is_typing());
        let sent = changes(&session, before);
        assert_eq!(
            sent,
            vec!["entity.set {\"id\":1,\"name\":\"ScoutX\"}".to_string()]
        );
        let ring = |gm: &Gm, session: &Session| -> Vec<String> {
            screen(gm, session)
                .panels
                .iter()
                .flat_map(|p| p.rows.iter())
                .filter_map(|r| match &r.kind {
                    PanelRowKind::Control { focused: true, .. } => Some(r.id.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            ring(&gm, &session),
            vec!["row:2".to_string()],
            "the ring is on the side"
        );
    }

    #[test]
    fn the_catalog_takes_the_keys_while_it_is_shown_although_a_panel_is_open_behind_it() {
        // Card 4 gives Enter to a field under the inspector's ring and the arrows to the
        // focused row. While it is shown the catalog stands in for the left panel and its
        // search takes the keys (card 5): Enter is the catalog's, the highlighted prefab is
        // taken and no field opens behind it, and the arrows step no hidden row.
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        assert!(
            control_of(&gm, &session, "row:1").3,
            "the ring is on the name, a field"
        );
        key(&mut gm, &mut session, Command::Place);
        assert!(gm.is_typing(), "the catalog's search");
        assert!(gm.screen.editing.is_none());
        key(&mut gm, &mut session, Command::Confirm);
        assert!(
            gm.hud().title.contains("placing crate"),
            "Enter took the highlighted prefab: {}",
            gm.hud().title
        );
        assert!(!gm.is_typing(), "no field opened behind the catalog");
        assert!(gm.screen.editing.is_none());
        // The arrows: the world panel's ring on the time of day, behind the catalog.
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        frame(&mut gm, &mut session, 0.1);
        assert!(
            control_of(&gm, &session, "row:0").3,
            "the ring is on the time of day"
        );
        let before = session.current_world().environment.time_of_day_h;
        let entries = session.journal().unwrap().entries.len();
        key(&mut gm, &mut session, Command::Place);
        assert!(gm.is_typing(), "the catalog's search");
        key(&mut gm, &mut session, Command::More);
        key(&mut gm, &mut session, Command::Less);
        assert_eq!(
            session.current_world().environment.time_of_day_h,
            before,
            "no hidden row was stepped"
        );
        assert!(changes(&session, entries).is_empty());
        // The ring's row is stepped again once the catalog is gone.
        key(&mut gm, &mut session, Command::Place);
        assert!(!gm.is_typing());
        key(&mut gm, &mut session, Command::More);
        assert_eq!(
            session.current_world().environment.time_of_day_h,
            before + 0.5,
            "the panel's key is the panel's again"
        );
    }

    #[test]
    fn every_take_back_sends_edit_undo_and_edit_redo_by_id_while_nothing_plays() {
        // While nothing plays every take-back is the engine's own command, sent by id: Z and
        // Y, the chips, after card 5's placing, card 3's order and card 4's change of a
        // control. The journal line is the command's own (`edit.undo`, `edit.redo`: the mode
        // sets it only of a command it ran), the document goes back and forward with it, and
        // no path calls the session's methods.
        let (mut gm, mut session) = directing();
        session.run("sim.stop", &json!({})).unwrap();
        assert!(!session.is_playing());
        select_scout(&mut gm, &mut session);
        // The journal line says the command the mode ran, and it was no refusal.
        let ran = |gm: &Gm, command: &str| {
            let line = gm.journal_line().expect("the journal line");
            assert_eq!(
                (line.command.as_str(), line.warning),
                (command, false),
                "{line:?}"
            );
        };
        let crates = |session: &Session| {
            session
                .current_world()
                .entities()
                .filter(|e| e.name.starts_with("Crate"))
                .count()
        };
        let scout = scout(&session);
        let name = |session: &Session| session.current_world().entity(scout).unwrap().name.clone();
        // Card 5: a crate placed from the catalog is taken back and placed again by id.
        key(&mut gm, &mut session, Command::Place);
        let tile = centre(&gm, &session, "prefab:crate");
        click(&mut gm, &mut session, tile);
        assert!(gm.hud().title.contains("placing crate"));
        click_world(
            &mut gm,
            &mut session,
            gamecraft_math::DVec3::new(4.0, 0.0, -3.0),
        );
        assert_eq!(crates(&session), 1, "placed: {:?}", gm.take_told());
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(crates(&session), 0, "taken back by id");
        ran(&gm, "edit.undo");
        key(&mut gm, &mut session, Command::Redo);
        assert_eq!(crates(&session), 1);
        ran(&gm, "edit.redo");
        key(&mut gm, &mut session, Command::Undo);
        ran(&gm, "edit.undo");
        assert_eq!(crates(&session), 0);
        // Card 3: an order given with its key is a step of the document while nothing plays,
        // taken back and given again by id.
        let steps = session.undo_left();
        key(&mut gm, &mut session, Command::Hold);
        assert_eq!(session.undo_left(), steps + 1, "the order is a step");
        key(&mut gm, &mut session, Command::Undo);
        ran(&gm, "edit.undo");
        assert_eq!(session.undo_left(), steps, "taken back by id");
        key(&mut gm, &mut session, Command::Redo);
        ran(&gm, "edit.redo");
        assert_eq!(session.undo_left(), steps + 1, "done again by id");
        key(&mut gm, &mut session, Command::Undo);
        ran(&gm, "edit.undo");
        // Card 4: a control's change, the name field.
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        key(&mut gm, &mut session, Command::Confirm);
        send(&mut gm, &mut session, Event::Text("2".into()));
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(name(&session), "Scout2");
        key(&mut gm, &mut session, Command::Undo);
        assert_eq!(name(&session), "Scout", "taken back by id");
        ran(&gm, "edit.undo");
        key(&mut gm, &mut session, Command::Redo);
        assert_eq!(name(&session), "Scout2");
        ran(&gm, "edit.redo");
        // The chips are the keys: a click on each sends the command.
        let undo_chip = centre(&gm, &session, "chip:gm_undo");
        click(&mut gm, &mut session, undo_chip);
        assert_eq!(name(&session), "Scout");
        ran(&gm, "edit.undo");
        let redo_chip = centre(&gm, &session, "chip:gm_redo");
        click(&mut gm, &mut session, redo_chip);
        assert_eq!(name(&session), "Scout2");
        ran(&gm, "edit.redo");
    }
    #[test]
    fn the_take_back_during_play_says_it_in_the_player_s_words() {
        // A control's change while the world plays is a command of the run, and the engine's
        // history refuses `edit.undo` and `edit.redo` while a simulation runs. The journal
        // line says so in the language in use (a key of it), not with the engine's sentence;
        // the console keeps the engine's.
        let (mut gm, mut session) = directing();
        assert!(session.is_playing());
        select_scout(&mut gm, &mut session);
        let scout = scout(&session);
        let name = |session: &Session| session.current_world().entity(scout).unwrap().name.clone();
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::ListDown);
        key(&mut gm, &mut session, Command::Confirm);
        send(&mut gm, &mut session, Event::Text("2".into()));
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(name(&session), "Scout2", "changed while the world plays");
        let said = concat!(
            "The world plays: a change of a control is not taken back now, only the game ",
            "master's own placing, moving, turning and removing are."
        );
        key(&mut gm, &mut session, Command::Undo);
        let line = gm.journal_line().expect("the refusal is shown").clone();
        assert!(line.warning, "{line:?}");
        assert_eq!(line.text, said, "the player's words, not the engine's");
        assert_eq!(gm.hud().journal, line.text);
        assert_eq!(name(&session), "Scout2", "nothing was taken back");
        let told = gm.take_told().join("\n");
        assert!(
            told.contains("Error: edit.undo: "),
            "the console has the engine's sentence: {told}"
        );
        assert!(told.contains("sim.stop"), "{told}");
        // The chip is the key: a click says the same, in the language in use.
        let undo_chip = centre(&gm, &session, "chip:gm_undo");
        click(&mut gm, &mut session, undo_chip);
        assert_eq!(gm.journal_line().unwrap().text, said);
        session
            .run(
                "ui.setting",
                &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        key(&mut gm, &mut session, Command::Redo);
        let dutch = "De wereld speelt: een wijziging aan een bediening wordt nu niet ongedaan \
                     gemaakt, alleen plaatsen, verplaatsen, draaien en verwijderen wel.";
        assert_eq!(gm.journal_line().unwrap().text, dutch);
        // The sentence is a key of both languages, like every word of the screen.
        let engine = gamecraft_project::locale::Catalog::engine();
        for lang in ["en", "nl-BE"] {
            assert!(
                engine
                    .table(lang)
                    .unwrap()
                    .contains_key("gm.take_back.playing"),
                "{lang} has the key"
            );
        }
    }
    #[test]
    fn a_refusal_is_said_in_the_player_s_words_only_where_the_screen_knows_it() {
        // The history's commands while the world plays are the one refusal the screen says
        // its own way; every other stays the engine's sentence, which says what to do.
        use gamecraft_project::locale::Catalog;
        let engine = Catalog::engine();
        let en: &dyn Translate = &(&engine, "en".to_string());
        let nl: &dyn Translate = &(&engine, "nl-BE".to_string());
        let playing = "edit.undo: the document cannot change while a simulation runs, and a \
                      running world has no history; stop it first with sim.stop";
        let said = refusal_said(playing, true, en);
        assert!(said.starts_with("The world plays:"), "{said}");
        assert!(!said.contains("sim.stop"), "not the engine's: {said}");
        assert!(refusal_said(playing, true, nl).starts_with("De wereld speelt:"));
        assert!(
            refusal_said("edit.redo: the document cannot change", true, nl)
                .starts_with("De wereld speelt:")
        );
        // While nothing plays the engine's sentence stays: it names what to do.
        for (sentence, lang) in [
            ("edit.undo: there is nothing to undo", en),
            ("edit.redo: there is nothing to redo", nl),
        ] {
            assert_eq!(refusal_said(sentence, false, lang), sentence);
        }
        // Any other refusal stays the engine's, in play too.
        let other = "gm.order: no walkable ground under (-18, -3)";
        assert_eq!(refusal_said(other, true, nl), other);
    }

    // ---- the panels: the head, the queue, the sides, the foot line (the rest of §4) ----

    /// The head of the left panel: its segments as `(word, key)`, and the one lit.
    fn head(gm: &Gm, session: &Session) -> (Vec<(String, String)>, Option<usize>) {
        match &screen(gm, session).row("head").expect("the head").kind {
            PanelRowKind::Head { segments, lit, .. } => (
                segments
                    .iter()
                    .map(|s| (s.word.clone(), s.key.clone()))
                    .collect(),
                *lit,
            ),
            other => panic!("the head is not a head: {other:?}"),
        }
    }

    /// A click on the `n`th segment of the head, where the screen laid it out.
    fn click_head(gm: &mut Gm, session: &mut Session, n: usize) {
        let frame = screen(gm, session);
        let row = frame.row("head").expect("the head").clone();
        let PanelRowKind::Head { segments, caps, .. } = &row.kind else {
            panic!("the head");
        };
        let caps = *caps;
        let m = gm.measure();
        let places = panel::head_segments(&m, &row.area, caps, segments);
        let [x, y] = places.get(n).expect("a segment").centre();
        click(gm, session, [f64::from(x), f64::from(y)]);
    }

    /// The ids of the rows of the left panel, in its order.
    fn left_ids(gm: &Gm, session: &Session) -> Vec<String> {
        screen(gm, session)
            .panels
            .iter()
            .find(|p| !p.title.is_empty())
            .expect("the left panel")
            .rows
            .iter()
            .map(|r| r.id.clone())
            .collect()
    }

    /// The text of the foot line.
    fn foot(gm: &Gm, session: &Session) -> (String, bool) {
        let row = screen(gm, session).row("foot").expect("the foot").clone();
        match row.kind {
            PanelRowKind::Foot { warning } => (row.text, warning),
            other => panic!("the foot is not a foot: {other:?}"),
        }
    }

    /// The places of a control row's segments as the mode hit-tests them: the control's own
    /// ([`panel::Control::segments_in`]), for a row that is a segmented control or a relation
    /// with the words `words`.
    fn shown_control_segments(
        m: &dyn Measure,
        left: &gamecraft_render::panel::Panel,
        row: &PanelRow,
        words: &[String],
    ) -> Vec<Area> {
        let PanelRowKind::Control { control, .. } = &row.kind else {
            panic!("not a control: {:?}", row.kind)
        };
        let said = match control {
            panel::Control::Segmented { segments, .. }
            | panel::Control::Relation { segments, .. } => segments,
            other => panic!("{other:?}"),
        };
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        assert_eq!(said, words);
        control.segments_in(m, &row.area, left.caps, &row.text, &row.detail)
    }

    /// The rows of the queue in the inspector: the label of each row with a cross.
    fn queue(gm: &Gm, session: &Session) -> Vec<String> {
        gm.panel_rows(session.current_world())
            .iter()
            .filter(|row| matches!(row.control, Some(crate::attributes::Control::Cross { .. })))
            .map(|row| row.label.clone())
            .collect()
    }

    #[test]
    fn the_head_of_the_left_panel_opens_and_closes_its_panels_and_shows_the_host_s_keys() {
        let (mut gm, mut session) = directing();
        let before = entries(&session);
        // With nothing open there is no left panel (the picture is clear but for the strips);
        // the `I` key opens the inspector: its head over its one row and its foot, nothing
        // lit where... the inspector lit, and no key where the host binds none.
        assert!(
            screen(&gm, &session)
                .panels
                .iter()
                .all(|p| p.title.is_empty()),
            "no left panel with nothing open: {:?}",
            screen(&gm, &session).panels
        );
        key(&mut gm, &mut session, Command::Panel);
        let (segments, lit) = head(&gm, &session);
        assert_eq!(
            segments
                .iter()
                .map(|(word, _)| word.as_str())
                .collect::<Vec<_>>(),
            ["inspector", "world", "sides", "keys"]
        );
        assert!(
            segments.iter().all(|(_, key)| key.is_empty()),
            "{segments:?}"
        );
        assert_eq!(lit, Some(0));
        assert_eq!(
            left_ids(&gm, &session),
            ["head", "row:none", "foot"],
            "the head over the panel's rows and its foot under them"
        );
        let left = screen(&gm, &session)
            .panels
            .iter()
            .find(|p| !p.title.is_empty())
            .cloned()
            .expect("the left panel");
        assert_eq!(left.title, "inspector");
        assert!(left.area.y >= 0.0 && left.area.y + left.area.h <= SIZE[1] as f32);
        // A click on a segment opens its panel, lit; the same click closes it.
        click_head(&mut gm, &mut session, 1);
        assert_eq!(gm.panel(), crate::Panel::World);
        assert_eq!(head(&gm, &session).1, Some(1));
        // (The world is read at the first frame.)
        frame(&mut gm, &mut session, 0.1);
        assert!(screen(&gm, &session).row("row:0").is_some());
        let ids = left_ids(&gm, &session);
        assert_eq!(ids.first().map(String::as_str), Some("head"));
        assert_eq!(ids.last().map(String::as_str), Some("foot"));
        click_head(&mut gm, &mut session, 1);
        assert_eq!(gm.panel(), crate::Panel::Closed);
        assert!(screen(&gm, &session).row("head").is_none());
        // The sides panel, then the keys panel from the last segment; a panel gives way to it.
        // (With nothing open there is no head: the inspector opens with `I` first.)
        key(&mut gm, &mut session, Command::Panel);
        click_head(&mut gm, &mut session, 2);
        assert_eq!(gm.panel(), crate::Panel::Sides);
        click_head(&mut gm, &mut session, 3);
        assert!(gm.help_open() && gm.panel() == crate::Panel::Closed);
        assert_eq!(head(&gm, &session).1, Some(3));
        // The keys panel has the head over its rows and no foot: nothing a hover does there.
        let ids = left_ids(&gm, &session);
        assert_eq!(ids.first().map(String::as_str), Some("head"));
        assert!(ids.iter().any(|id| id.starts_with("key:")) && !ids.iter().any(|id| id == "foot"));
        // The inspector from the first segment; the I key still cycles the panels.
        click_head(&mut gm, &mut session, 0);
        assert_eq!(gm.panel(), crate::Panel::Inspector);
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(gm.panel(), crate::Panel::World);
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(gm.panel(), crate::Panel::Closed);
        // The host's bindings are the head's keys; the mode binds none of the three itself.
        let mut map = gamecraft_engine::controls::ActionMap::defaults();
        crate::install(&mut map, true);
        let _ = map.bind(
            actions::PANEL_WORLD,
            gamecraft_engine::controls::Binding::press(Input::F3),
            true,
        );
        let _ = map.bind(
            actions::HELP,
            gamecraft_engine::controls::Binding::press(Input::F2),
            true,
        );
        gm.set_key_labels(KeyCaps::of(&map));
        // (With nothing open there is no head: the inspector is opened first.)
        key(&mut gm, &mut session, Command::Panel);
        let (segments, _) = head(&gm, &session);
        assert_eq!(
            segments
                .iter()
                .map(|(_, key)| key.as_str())
                .collect::<Vec<_>>(),
            ["", "F3", "", "F2"]
        );
        for id in [
            actions::PANEL_INSPECTOR,
            actions::PANEL_WORLD,
            actions::PANEL_SIDES,
        ] {
            assert_eq!(Command::of(id).map(Command::id), Some(id));
            assert!(crate::layer().get(id).is_none(), "{id} is bound");
        }
        // A key of one of them is the host's binding of its action: the command it sends is
        // the panel's.
        assert_eq!(Command::of(actions::PANEL_WORLD), Some(Command::PanelWorld));
        send(&mut gm, &mut session, Event::Command(Command::PanelWorld));
        assert_eq!(gm.panel(), crate::Panel::World);
        // Opening a panel sends nothing.
        assert!(
            changes(&session, before).is_empty(),
            "{:?}",
            changes(&session, before)
        );
    }

    #[test]
    fn the_queue_of_the_selection_is_rows_and_a_cross_takes_an_order_off() {
        let (mut gm, mut session) = directing();
        let sentry = session
            .current_world()
            .entities()
            .find(|e| e.name == "Sentry")
            .unwrap()
            .id;
        // A move under way, then two waiting behind it (nothing waits behind a hold).
        session
            .run(
                "gm.order",
                &json!({"entity": sentry.0, "order": "move", "point": [1.0, 1.0]}),
            )
            .unwrap();
        for point in [[3.0, 2.0], [-4.0, 6.0]] {
            session
                .run(
                    "gm.order",
                    &json!({"entity": sentry.0, "order": "move", "point": point, "queue": true}),
                )
                .unwrap();
        }
        click_world(
            &mut gm,
            &mut session,
            gamecraft_math::DVec3::new(5.0, 0.9, 0.0),
        );
        assert_eq!(gm.selection().as_slice(), [sentry]);
        key(&mut gm, &mut session, Command::Panel);
        let rows = gm.panel_rows(session.current_world());
        assert_eq!(
            rows.iter().find(|r| r.label == "Order").unwrap().value,
            "move, 2 waiting"
        );
        let queued: Vec<&crate::Row> = rows
            .iter()
            .filter(|row| matches!(row.control, Some(crate::attributes::Control::Cross { .. })))
            .collect();
        assert_eq!(queued.len(), 2, "{rows:?}");
        for (i, (row, label)) in queued
            .iter()
            .zip(["1. move to (3, 2)", "2. move to (-4, 6)"])
            .enumerate()
        {
            let Some(crate::attributes::Control::Cross { act }) = &row.control else {
                panic!("a cross");
            };
            assert_eq!(row.label, label);
            assert_eq!(act.command, "gm.waypoint");
            assert_eq!(
                act.params,
                json!({"entity": [sentry.0], "index": i + 1, "remove": true})
            );
            assert_eq!(row.act.as_ref(), Some(act), "Enter is the cross");
            assert_eq!(row.line(true), format!("> {label}  [Enter]"));
        }
        // The cross of the second takes it off: the journal has `gm.waypoint` with its index,
        // the sentence says so, and the first keeps its number.
        let before = entries(&session);
        let frame = screen(&gm, &session);
        let row = frame
            .row(&id_of(&gm, &session, "2. move to (-4, 6)"))
            .cloned()
            .expect("the second order's row");
        let caps = caps_of(&gm, &session, "inspector");
        let [x, y] = panel::cross_box(&gm.screen.measure, &row.area, caps, &row.text).centre();
        click(&mut gm, &mut session, [f64::from(x), f64::from(y)]);
        assert_eq!(
            changes(&session, before),
            [format!(
                "gm.waypoint {}",
                json!({"entity": [sentry.0], "index": 2, "remove": true})
            )]
        );
        assert_eq!(gm.journal_line().unwrap().text, "order 2 taken off");
        assert_eq!(queue(&gm, &session), ["1. move to (3, 2)"]);
        assert_eq!(
            gm.panel_rows(session.current_world())
                .iter()
                .find(|r| r.label == "Order")
                .unwrap()
                .value,
            "move, 1 waiting"
        );
        // Enter on the row is its cross: the queue is empty and no row is left for it.
        let before = entries(&session);
        let id = id_of(&gm, &session, "1. move to (3, 2)");
        let index: usize = id
            .trim_start_matches("row:")
            .parse()
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        gm.choose_row(index);
        key(&mut gm, &mut session, Command::Confirm);
        assert_eq!(
            changes(&session, before),
            [format!(
                "gm.waypoint {}",
                json!({"entity": [sentry.0], "index": 1, "remove": true})
            )]
        );
        assert!(queue(&gm, &session).is_empty());
        assert_eq!(
            gm.panel_rows(session.current_world())
                .iter()
                .find(|r| r.label == "Order")
                .unwrap()
                .value,
            "move"
        );
    }

    #[test]
    fn the_sides_panel_lists_the_sides_with_the_badges_colours_their_counts_and_how_they_stand() {
        let (mut gm, mut session) = directing();
        let of = |session: &Session, name: &str| {
            session
                .current_world()
                .entities()
                .find(|e| e.name == name)
                .unwrap()
                .id
        };
        let (scout, sentry) = (of(&session, "Scout"), of(&session, "Sentry"));
        for (id, team) in [(scout, "blue"), (sentry, "red")] {
            session
                .run(
                    "entity.set_component",
                    &json!({"id": id.0, "component": {"type": "behaviour", "mode": "idle", "team": team}}),
                )
                .unwrap();
        }
        // A character without a side, and a second of blue.
        let mut ids = Vec::new();
        for (name, x, team) in [("Wanderer", 9.0, ""), ("Alpha 2", 12.0, "blue")] {
            let components = if team.is_empty() {
                json!([{"type": "character"}])
            } else {
                json!([{"type": "character"}, {"type": "behaviour", "mode": "idle", "team": team}])
            };
            let added = session
                .run(
                    "entity.add",
                    &json!({"name": name, "at": [x, 0.0], "components": components}),
                )
                .unwrap();
            ids.push(added["id"].as_u64().unwrap());
        }
        // The window plays Scout: its side comes first, with the player's colour.
        gm.set_players_side(Some(scout));
        key(&mut gm, &mut session, Command::PanelSides);
        assert_eq!(gm.panel(), crate::Panel::Sides);
        frame(&mut gm, &mut session, 0.1);
        let before = entries(&session);
        let rows = gm.panel_rows(session.current_world());
        let said: Vec<(&str, &str)> = rows
            .iter()
            .map(|row| (row.label.as_str(), row.value.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                ("blue", "2 up · 0 down"),
                ("red", "1 up · 0 down"),
                ("no side", "1 up · 0 down"),
                ("Relations", ""),
                ("blue and red", "enemies"),
                ("blue and no side", ""),
                ("red and no side", ""),
            ]
        );
        use crate::attributes::Control as Typed;
        let drawn = |gm: &Gm, session: &Session, label: &str| {
            control_of(gm, session, &id_of(gm, session, label)).2
        };
        assert_eq!(
            drawn(&gm, &session, "blue"),
            panel::Control::Side {
                hue: Hue::Friend,
                outline: Outline::Round
            }
        );
        assert_eq!(
            drawn(&gm, &session, "red"),
            panel::Control::Side {
                hue: Hue::Foe,
                outline: Outline::Lozenge
            }
        );
        assert_eq!(
            drawn(&gm, &session, "no side"),
            panel::Control::Side {
                hue: Hue::Objective,
                outline: Outline::Triangle
            }
        );
        assert!(matches!(
            &rows.iter().find(|r| r.label == "blue").unwrap().control,
            Some(Typed::Side { side, .. }) if side.as_deref() == Some("blue")
        ));
        // A relation is a relation row: the pair with its swatches on the label line, and
        // friends, neutral and enemies under it, the last lit. A side and no side is the pair
        // alone: nothing to set.
        assert_eq!(
            drawn(&gm, &session, "blue and red"),
            panel::Control::Relation {
                first: panel::SideMark {
                    name: "blue".into(),
                    short: "blue".into(),
                    hue: Hue::Friend,
                    outline: Outline::Round,
                },
                second: panel::SideMark {
                    name: "red".into(),
                    short: "red".into(),
                    hue: Hue::Foe,
                    outline: Outline::Lozenge,
                },
                segments: vec!["friends".into(), "neutral".into(), "enemies".into()],
                lit: Some(2),
            }
        );
        assert_eq!(
            drawn(&gm, &session, "blue and no side"),
            panel::Control::Relation {
                first: panel::SideMark {
                    name: "blue".into(),
                    short: "blue".into(),
                    hue: Hue::Friend,
                    outline: Outline::Round,
                },
                second: panel::SideMark {
                    name: "no side".into(),
                    short: "none".into(),
                    hue: Hue::Objective,
                    outline: Outline::Triangle,
                },
                segments: Vec::new(),
                lit: None,
            }
        );
        assert_eq!(
            rows.iter()
                .find(|r| r.label == "blue and red")
                .unwrap()
                .hint(&session.texts()),
            "blue and red: a click sets how they stand to each other. Sends side.relation."
        );
        // A click on a side selects the characters of it that are up: the window's, then
        // the other, then those without a side. Nothing is sent.
        let at = centre(&gm, &session, &id_of(&gm, &session, "red"));
        click(&mut gm, &mut session, at);
        assert_eq!(gm.selection().as_slice(), [sentry]);
        let at = centre(&gm, &session, &id_of(&gm, &session, "no side"));
        click(&mut gm, &mut session, at);
        assert_eq!(
            gm.selection()
                .as_slice()
                .iter()
                .map(|id| session.current_world().entity(*id).unwrap().name.as_str())
                .collect::<Vec<_>>(),
            ["Wanderer"]
        );
        let at = centre(&gm, &session, &id_of(&gm, &session, "blue"));
        click(&mut gm, &mut session, at);
        let names: Vec<&str> = gm
            .selection()
            .entities(session.current_world())
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, ["Scout", "Alpha 2"]);
        assert!(changes(&session, before).is_empty());
        // The console's lines name the panel.
        let mut lines = Vec::new();
        gm.direct_lines(session.current_world(), &mut lines);
        assert!(
            lines.iter().any(|line| line.starts_with("Sides (")),
            "{lines:?}"
        );
    }

    /// The sides panel at 960 x 540 and at 640 x 360, brought to its relations: the row of
    /// blue and red as the screen lays it out, and the panel it is in.
    fn relation_row_at(size: [f64; 2]) -> (Gm, Session, gamecraft_render::panel::Panel, PanelRow) {
        let (mut gm, mut session) = sides_scene();
        let panel_at = |gm: &Gm, session: &Session| {
            screen_at(gm, session, size)
                .panels
                .into_iter()
                .find(|p| !p.title.is_empty())
                .expect("the sides panel")
        };
        // Under the fold the panel scrolls: the wheel over it brings the relations into view.
        if !panel_at(&gm, &session)
            .rows
            .iter()
            .any(|r| r.text == "blue and red")
        {
            let [x, y] = panel_at(&gm, &session).area.centre();
            cursor_in(&mut gm, &mut session, [f64::from(x), f64::from(y)], size);
            for _ in 0..16 {
                send(&mut gm, &mut session, Event::Wheel(false));
                if panel_at(&gm, &session)
                    .rows
                    .iter()
                    .any(|r| r.text == "blue and red")
                {
                    break;
                }
            }
        }
        let left = panel_at(&gm, &session);
        let row = left
            .rows
            .iter()
            .find(|r| r.text == "blue and red")
            .expect("the relation row")
            .clone();
        (gm, session, left, row)
    }

    /// The relation rows of the sides panel at 960 x 540 and at 640 x 360 are relation rows
    /// (batch20): the pair on the first line, each a swatch in the shape of its outline at the
    /// row's left and after the first side's name, with the row's caption; a click on a chip
    /// sends `side.relation`.
    #[test]
    fn the_relation_rows_show_the_pair_with_its_swatches() {
        for size in [[960.0, 540.0], [640.0, 360.0]] {
            let (mut gm, mut session, left, row) = relation_row_at(size);
            let Some(panel::Control::Relation {
                first,
                second,
                segments,
                lit,
            }) = control_of_row(&row)
            else {
                panic!("{:?}", row.kind)
            };
            assert_eq!(
                (
                    first.name.as_str(),
                    second.name.as_str(),
                    first.short.as_str()
                ),
                ("blue", "red", "blue"),
                "{size:?}"
            );
            assert_eq!(
                (first.outline, second.outline, first.hue, second.hue),
                (Outline::Round, Outline::Lozenge, Hue::Friend, Hue::Foe)
            );
            assert_eq!(segments.as_slice(), ["friends", "neutral", "enemies"]);
            assert_eq!((lit, row.detail.as_str()), (Some(2), "enemies"), "{size:?}");
            // The swatches: on the first line, the first at the row's left, squares.
            let [a, b] = panel::relation_swatches(
                &gm.measure(),
                &row.area,
                left.caps,
                &row.detail,
                &first,
                &second,
            );
            let line = left.caps * panel::CONTROL_LINE;
            assert!(
                (a.w - a.h).abs() < 0.01
                    && (b.w - a.w).abs() < 0.01
                    && (a.x - (row.area.x + panel::ROW_END * left.caps)).abs() < 0.01
                    && b.x > a.x + a.w
                    && a.y >= row.area.y - 0.01
                    && b.y + b.h <= row.area.y + line + 0.01,
                "{size:?}: {a:?} {b:?}"
            );
            // The pair and its caption fit the first line: whole names where they do, short
            // ones where they do not.
            let laid = panel::relation_layout(
                &gm.measure(),
                row.area.w,
                left.caps,
                &row.detail,
                &first,
                &second,
            );
            assert!(!laid.short, "{size:?}: the names fit");
            // A click on the first chip sends `side.relation`, and it is the one lit after.
            let places = control_of_row(&row)
                .map(|control| {
                    control.segments_in(&gm.measure(), &row.area, left.caps, &row.text, &row.detail)
                })
                .unwrap_or_default();
            assert_eq!(places.len(), 3, "{size:?}");
            let before = entries(&session);
            let [x, y] = places[0].centre();
            cursor_in(&mut gm, &mut session, [f64::from(x), f64::from(y)], size);
            button(&mut gm, &mut session, Input::MouseLeft, true);
            button(&mut gm, &mut session, Input::MouseLeft, false);
            assert_eq!(
                sent(&session, before, "side.relation"),
                [json!({"a": "blue", "b": "red", "relation": "friend"})],
                "{size:?}"
            );
            let after = screen_at(&gm, &session, size)
                .panels
                .into_iter()
                .find(|p| !p.title.is_empty())
                .expect("the sides panel")
                .rows
                .into_iter()
                .find(|r| r.text == "blue and red")
                .expect("the relation row");
            assert!(
                matches!(
                    control_of_row(&after),
                    Some(panel::Control::Relation { lit: Some(0), .. })
                ),
                "{size:?}: {:?}",
                after.kind
            );
            assert_eq!(after.detail, "friends", "{size:?}");
        }
    }

    /// The three chips of a relation (friends, neutral, enemies) share one line under the
    /// pair at 960 x 540. At 640 x 360 they are never drawn under nine pixels (0.8 of the
    /// row's capitals is raised to it: batch20 drew them 7.2), and where they do not fit a
    /// line they stack, side by side on each of their lines, inside the row's ends, each
    /// whole.
    #[test]
    fn the_three_chips_of_a_relation_share_a_line_where_they_fit_and_stack_at_640_x_360() {
        for size in [[960.0, 540.0], [640.0, 360.0]] {
            let (gm, _session, left, row) = relation_row_at(size);
            let m = gm.measure();
            let control = control_of_row(&row).expect("a control");
            let line = left.caps * panel::CONTROL_LINE;
            let word_caps = panel::shrunk(left.caps, panel::RELATION_CAPS);
            let words = ["friends", "neutral", "enemies"];
            // The chips are as tall as their words are big, never under nine pixels; at
            // 960 x 540 they fit one line (0.8 of the row's capitals, 9.5 pixels), at
            // 640 x 360 they do not and stack.
            let chip_lines = panel::segment_lines(
                &m,
                row.area.w - panel::ROW_END * left.caps * 2.0,
                word_caps,
                &words.iter().map(|w| w.to_string()).collect::<Vec<_>>(),
            );
            if size[0] > 700.0 {
                assert_eq!(chip_lines, 1, "{size:?}");
            } else {
                assert!(chip_lines >= 2, "{size:?}: {chip_lines} lines");
            }
            // The row is the pair's line and the chips' lines, as tall as that (a hair under,
            // as every row is laid out).
            assert_eq!(
                panel::lines_in(&row.area, left.caps),
                1 + chip_lines,
                "{size:?}: {:?}",
                row.area
            );
            assert!(
                (row.area.h - left.caps * (panel::CONTROL_LINE * (1 + chip_lines) as f32 - 0.08))
                    .abs()
                    < 0.01,
                "{size:?}: {:?}",
                row.area
            );
            let places = control.segments_in(&m, &row.area, left.caps, &row.text, &row.detail);
            assert_eq!(places.len(), 3, "{size:?}");
            for (place, word) in places.iter().zip(words) {
                assert!(
                    place.w >= m.width(word, word_caps)
                        && place.h > 0.0
                        && place.h < line
                        && place.h >= line * (word_caps / left.caps) * 0.9
                        && place.x >= row.area.x
                        && place.x + place.w <= row.area.x + row.area.w + 0.01
                        && place.y >= row.area.y + row.area.h / (1 + chip_lines) as f32 - 0.01
                        && place.y + place.h <= row.area.y + row.area.h + 0.01,
                    "{size:?}: {word:?} in {place:?}"
                );
            }
            // Side by side on each of their lines, in their order, from the row's left: no
            // two on a line overlap, and a new line starts at the left.
            let mut lines = 1;
            for pair in places.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if (a.y - b.y).abs() < 0.01 {
                    assert!(a.x + a.w <= b.x + 0.01, "{size:?}: {a:?} {b:?}");
                } else {
                    lines += 1;
                    assert!(
                        b.y > a.y && (b.x - (row.area.x + panel::ROW_END * left.caps)).abs() < 0.01,
                        "{size:?}: {b:?}"
                    );
                }
            }
            assert_eq!(lines, chip_lines, "{size:?}");
        }
    }

    /// The control of a control row.
    fn control_of_row(row: &PanelRow) -> Option<panel::Control> {
        match &row.kind {
            PanelRowKind::Control { control, .. } => Some(control.clone()),
            _ => None,
        }
    }

    /// The sides panel open over the window's Scout (of blue), Sentry (of red), a wanderer
    /// without a side and a second of blue.
    fn sides_scene() -> (Gm, Session) {
        let (mut gm, mut session) = directing();
        let of = |session: &Session, name: &str| {
            session
                .current_world()
                .entities()
                .find(|e| e.name == name)
                .unwrap()
                .id
        };
        let (scout, sentry) = (of(&session, "Scout"), of(&session, "Sentry"));
        for (id, team) in [(scout, "blue"), (sentry, "red")] {
            session
                .run(
                    "entity.set_component",
                    &json!({"id": id.0, "component": {"type": "behaviour", "mode": "idle", "team": team}}),
                )
                .unwrap();
        }
        for (name, x, team) in [("Wanderer", 9.0, ""), ("Alpha 2", 12.0, "blue")] {
            let components = if team.is_empty() {
                json!([{"type": "character"}])
            } else {
                json!([{"type": "character"}, {"type": "behaviour", "mode": "idle", "team": team}])
            };
            session
                .run(
                    "entity.add",
                    &json!({"name": name, "at": [x, 0.0], "components": components}),
                )
                .unwrap();
        }
        gm.set_players_side(Some(scout));
        key(&mut gm, &mut session, Command::PanelSides);
        frame(&mut gm, &mut session, 0.1);
        (gm, session)
    }

    /// What a relation row's control says and sends: its segments' words, the one lit, and
    /// the command each segment sends.
    fn relation_choice(
        control: &Option<crate::attributes::Control>,
    ) -> (Vec<String>, Option<usize>, Vec<(String, Value)>) {
        let Some(crate::attributes::Control::Segmented { choices, lit }) = control else {
            panic!("not a segmented control: {control:?}")
        };
        (
            choices.iter().map(|c| c.word.clone()).collect(),
            *lit,
            choices
                .iter()
                .map(|c| (c.acts[0].command.clone(), c.acts[0].params.clone()))
                .collect(),
        )
    }

    #[test]
    fn a_relation_is_a_segmented_control_whose_segments_send_side_relation() {
        let (mut gm, mut session) = sides_scene();
        let row = |rows: &[crate::attributes::Row], label: &str| {
            rows.iter()
                .find(|r| r.label == label)
                .unwrap_or_else(|| panic!("{label}"))
                .clone()
        };
        // Enemies unless the world says otherwise: the third segment lit; each segment sends
        // the command with its relation.
        let rows = gm.panel_rows(session.current_world());
        let pair = row(&rows, "blue and red");
        let (words, lit, acts) = relation_choice(&pair.control);
        assert_eq!(words, ["friends", "neutral", "enemies"]);
        assert_eq!(lit, Some(2));
        assert_eq!(
            acts,
            [
                (
                    "side.relation".to_string(),
                    json!({"a": "blue", "b": "red", "relation": "friend"})
                ),
                (
                    "side.relation".to_string(),
                    json!({"a": "blue", "b": "red", "relation": "neutral"})
                ),
                (
                    "side.relation".to_string(),
                    json!({"a": "blue", "b": "red", "relation": "enemy"})
                ),
            ]
        );
        assert_eq!(pair.line(false), "  blue and red: enemies  [left/right]");
        assert_eq!(
            pair.hint(&session.texts()),
            "blue and red: a click sets how they stand to each other. Sends side.relation."
        );
        // The arrows walk the choices: left of enemies is neutral, right wraps round to
        // friends.
        assert_eq!(
            pair.less,
            Some(crate::attributes::Act {
                command: "side.relation".into(),
                params: json!({"a": "blue", "b": "red", "relation": "neutral"})
            })
        );
        assert_eq!(
            pair.more,
            Some(crate::attributes::Act {
                command: "side.relation".into(),
                params: json!({"a": "blue", "b": "red", "relation": "friend"})
            })
        );
        // No side: nobody's friend or enemy, so nothing to set: a readout that says why.
        let none = row(&rows, "blue and no side");
        assert_eq!(none.control, Some(crate::attributes::Control::Readout));
        assert_eq!(none.line(false), "  blue and no side");
        assert_eq!(
            none.hint(&session.texts()),
            "blue and no side: a character without a side is nobody's friend or enemy."
        );
        // On the screen at 960 x 540 the row is a segmented control, its lit segment the
        // third; a click on the first sends `side.relation`, the world takes it, the journal
        // says it in the player's words, and the first segment is lit after.
        let size = [960.0, 540.0];
        let left = |gm: &Gm, session: &Session| {
            screen_at(gm, session, size)
                .panels
                .into_iter()
                .find(|p| !p.title.is_empty())
                .expect("the sides panel")
        };
        // Under the fold the panel scrolls: the wheel over it brings the relations into view.
        let shown = |left: &gamecraft_render::panel::Panel| {
            left.rows.iter().any(|r| r.text == "blue and red")
        };
        if !shown(&left(&gm, &session)) {
            let [x, y] = left(&gm, &session).area.centre();
            cursor_in(&mut gm, &mut session, [f64::from(x), f64::from(y)], size);
            for _ in 0..16 {
                send(&mut gm, &mut session, Event::Wheel(false));
                if shown(&left(&gm, &session)) {
                    break;
                }
            }
        }
        let before = session.journal().unwrap().entries.len();
        let segmented = |left: &gamecraft_render::panel::Panel,
                         label: &str,
                         words: [&str; 3]|
         -> (
            gamecraft_render::panel::PanelRow,
            Vec<String>,
            Option<usize>,
        ) {
            let row = left
                .rows
                .iter()
                .find(|r| r.text == label)
                .unwrap_or_else(|| panic!("{label} not in {:?}", left.rows));
            let PanelRowKind::Control { control, .. } = &row.kind else {
                panic!("not a control: {:?}", row.kind)
            };
            let panel::Control::Relation { segments, lit, .. } = control else {
                panic!("{control:?}")
            };
            assert_eq!(segments.as_slice(), words);
            (row.clone(), segments.clone(), *lit)
        };
        let (shown, words, lit) = segmented(
            &left(&gm, &session),
            "blue and red",
            ["friends", "neutral", "enemies"],
        );
        assert_eq!(lit, Some(2));
        let places = shown_control_segments(&gm.measure(), &left(&gm, &session), &shown, &words);
        let [x, y] = places[0].centre();
        click(&mut gm, &mut session, [f64::from(x), f64::from(y)]);
        assert_eq!(
            session.current_world().relation("blue", "red"),
            gamecraft_world::Relation::Friend
        );
        let sent: Vec<(String, Value)> = session
            .journal()
            .unwrap()
            .entries
            .iter()
            .skip(before)
            .filter(|e| e.command != "gm.overview")
            .map(|e| (e.command.clone(), e.params.clone()))
            .collect();
        assert_eq!(
            sent,
            vec![(
                "side.relation".to_string(),
                json!({"a": "blue", "b": "red", "relation": "friend"})
            )]
        );
        let (_, _, lit) = segmented(
            &left(&gm, &session),
            "blue and red",
            ["friends", "neutral", "enemies"],
        );
        assert_eq!(lit, Some(0), "the first segment is lit after the click");
        let rows = gm.panel_rows(session.current_world());
        assert_eq!(
            row(&rows, "blue and red").line(false),
            "  blue and red: friends  [left/right]"
        );
        // In Flemish Dutch the segments and the hint are in the language, and the journal
        // says each relation in the player's words.
        session
            .run(
                "ui.setting",
                &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        frame(&mut gm, &mut session, 0.1);
        let (_, _, lit) = segmented(
            &left(&gm, &session),
            "blue en red",
            ["vrienden", "neutraal", "vijanden"],
        );
        assert_eq!(lit, Some(0), "still friends, in the language");
        let texts = session.texts();
        for (relation, said) in [
            ("friend", "blue en red zijn vanaf nu vrienden"),
            (
                "neutral",
                "blue en red staan vanaf nu neutraal tegenover elkaar",
            ),
            ("enemy", "blue en red zijn vanaf nu vijanden"),
        ] {
            assert_eq!(
                journal_sentence(
                    "side.relation",
                    &json!({"a": "blue", "b": "red", "relation": relation}),
                    &texts
                ),
                said
            );
        }
        let shown = screen(&gm, &session);
        let left = shown
            .panels
            .iter()
            .find(|p| !p.title.is_empty())
            .expect("the sides panel");
        assert!(
            left.rows
                .iter()
                .any(|r| r.text == "blue en red" && r.detail == "vrienden"),
            "{:?}",
            left.rows
        );
    }

    #[test]
    fn the_foot_line_says_what_a_hover_would_do_and_the_last_refusal() {
        let (mut gm, mut session) = directing();
        // Nothing open: the head alone, no foot (a refusal is the journal line's then).
        assert!(screen(&gm, &session).row("foot").is_none());
        // (Scout with health, for a slider's hint.)
        session
            .run(
                "entity.set_component",
                &json!({"id": scout(&session).0, "component": {"type": "health", "max": 100, "current": 100}}),
            )
            .unwrap();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(
            foot(&gm, &session),
            ("Arrows choose and change; Enter acts.".to_string(), false)
        );
        // The pointer on a row: what its control does, in words; on the head: its own.
        for (label, hint) in [
            ("Name", "Name: Enter to type; Enter sends, Esc keeps."),
            ("Side", "Side: click a choice, or step with the arrows."),
            (
                "Health",
                "Health: drag the knob, or the arrows; one command when let go.",
            ),
            ("Entity", "Entity only says something; nothing to change."),
        ] {
            let at = centre(&gm, &session, &id_of(&gm, &session, label));
            cursor(&mut gm, &mut session, at);
            assert_eq!(foot(&gm, &session), (hint.to_string(), false), "{label}");
        }
        let at = centre(&gm, &session, "head");
        cursor(&mut gm, &mut session, at);
        assert!(foot(&gm, &session).0.starts_with("The panels:"));
        // A refusal is the foot line, a warning, while nothing is hovered; the journal line
        // says the same.
        let [x, y] = [SIZE[0] * 0.6, SIZE[1] * 0.5];
        cursor(&mut gm, &mut session, [x, y]);
        session.run("sim.stop", &json!({})).unwrap();
        key(&mut gm, &mut session, Command::Redo);
        let (text, warning) = foot(&gm, &session);
        assert!(warning && text.contains("nothing to redo"), "{text}");
        assert_eq!(text, gm.journal_line().unwrap().text);
        // Hovering a row says what it does, not the refusal.
        let at = centre(&gm, &session, &id_of(&gm, &session, "Order"));
        cursor(&mut gm, &mut session, at);
        assert_eq!(
            foot(&gm, &session),
            (
                "Order: click a choice, or step with the arrows.".to_string(),
                false
            )
        );
    }

    #[test]
    fn the_foot_line_shows_the_panel_s_own_hint_only_whole() {
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        cursor(&mut gm, &mut session, [SIZE[0] * 0.6, SIZE[1] * 0.5]);
        // At the text's own size the hint takes the two lines it needs.
        let own = screen(&gm, &session).row("foot").expect("the foot").clone();
        assert_eq!(own.text, "Arrows choose and change; Enter acts.");
        let line = caps(SIZE[1], PANEL_CAPS, 1.0) * KEY_ROW;
        assert!(
            (f64::from(own.area.h) - line * 2.0).abs() < 0.5,
            "{}",
            own.area.h
        );
        // At twice the size it needs more lines than the foot has: nothing, not a cut
        // sentence, and the one line a hover's words or a refusal take is kept.
        gm.set_text_scale(2.0);
        let own = screen(&gm, &session).row("foot").expect("the foot").clone();
        assert_eq!(own.text, "");
        let big_line = caps(SIZE[1], PANEL_CAPS, 2.0) * KEY_ROW;
        assert!(
            (f64::from(own.area.h) - big_line).abs() < 0.5,
            "{}",
            own.area.h
        );
        // What a hover says is shown, whole, where it fits the foot's lines.
        let first = screen(&gm, &session)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .find(|r| r.id.starts_with("row:"))
            .expect("a row is shown")
            .clone();
        let [x, y] = first.area.centre();
        cursor(&mut gm, &mut session, [f64::from(x), f64::from(y)]);
        let hovered = screen(&gm, &session).row("foot").expect("the foot").clone();
        assert!(hovered.text.starts_with(&first.text), "{}", hovered.text);
        assert!(!hovered.text.contains('\u{2026}'), "{}", hovered.text);
        assert!(f64::from(hovered.area.h) >= big_line - 0.5);
    }

    #[test]
    fn entity_set_s_sentence_names_what_changed() {
        let (catalog, lang) = crate::attributes::english();
        let texts = gamecraft_project::locale::CatalogTexts {
            catalog: catalog.clone(),
            lang,
        };
        let said = |params: Value| journal_sentence("entity.set", &params, &texts);
        assert_eq!(said(json!({"id": 1, "at": [1.0, 2.0]})), "moved");
        assert_eq!(said(json!({"id": 1, "rotation_y_deg": 45.0})), "turned");
        // A move with a turn keeps the sentence the command always had.
        assert_eq!(
            said(json!({"id": 1, "at": [1.0, 2.0], "rotation_y_deg": 45.0})),
            "moved or turned"
        );
        assert_eq!(said(json!({"id": 1, "name": "Scout"})), "renamed `Scout`");
        assert_eq!(
            said(json!({"id": 1, "name": "Scout", "at": [1.0, 2.0]})),
            "several things changed"
        );
        assert_eq!(
            said(json!({"id": 1, "scale": 2.0})),
            "several things changed"
        );
        assert_eq!(
            said(json!({"id": 1, "layer": "far"})),
            "several things changed"
        );
        // In the window: the rename's journal line says so, a move's as before.
        let (mut gm, mut session) = directing();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        let index: usize = id_of(&gm, &session, "Name")
            .trim_start_matches("row:")
            .parse()
            .unwrap();
        gm.choose_row(index);
        key(&mut gm, &mut session, Command::Confirm);
        send(&mut gm, &mut session, Event::Text("ScoutX".to_string()));
        key(&mut gm, &mut session, Command::Confirm);
        // (The field opens on the name as it stands; typing adds to it.)
        assert_eq!(gm.journal_line().unwrap().text, "renamed `ScoutScoutX`");
        // A turn of the selection is said as it always was.
        key(&mut gm, &mut session, Command::Rotate);
        assert_eq!(gm.journal_line().unwrap().text, "turned");
    }

    #[test]
    fn at_two_hundred_percent_the_keys_panel_keeps_its_labels_and_the_chip_band_stays_in_the_window()
     {
        for scale in [1.0, 2.0] {
            let (mut gm, mut session) = directing();
            gm.set_text_scale(scale);
            select_scout(&mut gm, &mut session);
            key(&mut gm, &mut session, Command::Help);
            let frame = screen(&gm, &session);
            // Every panel and every row lies inside the window.
            for p in &frame.panels {
                assert!(
                    p.area.y >= 0.0 && p.area.y + p.area.h <= SIZE[1] as f32 + 0.01,
                    "{scale}: {:?}",
                    p.area
                );
                for row in &p.rows {
                    assert!(
                        row.area.y >= 0.0 && row.area.y + row.area.h <= SIZE[1] as f32 + 0.01,
                        "{scale}: {:?}",
                        row
                    );
                }
            }
            // Every label of the keys panel that is shown is whole: its words wrap into its
            // row, none lost, and none cut.
            let left = frame
                .panels
                .iter()
                .find(|p| p.title == "keys")
                .expect("the keys panel");
            assert!(left.rows.iter().any(|r| r.id == "head"));
            let shown: Vec<&PanelRow> = left
                .rows
                .iter()
                .filter(|r| r.id.starts_with("key:"))
                .collect();
            assert!(!shown.is_empty());
            for row in &shown {
                assert!(matches!(row.kind, PanelRowKind::Wrapped));
                let (lines, _) = panel::wrapped_lines(
                    &gm.screen.measure,
                    &row.area,
                    left.caps,
                    &row.text,
                    &row.detail,
                );
                assert_eq!(lines.join(" ").trim(), row.text, "{}", row.id);
                assert!(!row.text.contains("Game master:"), "{}", row.text);
                assert!(
                    row.area.h >= panel::WRAP_LINE * left.caps * 0.9,
                    "{:?}",
                    row.area
                );
            }
            // The band holds its three rows inside the window: its chips are a little smaller
            // than the strip's words at 200 %, never under nine pixels.
            let band = frame
                .panels
                .iter()
                .find(|p| p.title.is_empty() && p.rows.iter().any(|r| r.id.starts_with("chip:")))
                .expect("the band");
            for row in &band.rows {
                assert!(
                    row.area.y >= band.area.y && row.area.y + row.area.h <= SIZE[1] as f32 + 0.01,
                    "{scale}: {:?}",
                    row.area
                );
            }
            assert!(
                band.caps >= MIN_CAPS_PX as f32 && band.caps <= 9.72 * 2.0 * scale as f32 + 0.01
            );
            if scale == 2.0 {
                assert!(band.caps < 9.72 * 2.0, "{}", band.caps);
            }
            // With the wheel over the panel it scrolls to its last row, inside the window.
            let at = centre(&gm, &session, "head");
            cursor(&mut gm, &mut session, at);
            let last = format!("key:{}", actions::PANEL_SIDES);
            for _ in 0..64 {
                if screen(&gm, &session).row(&last).is_some() {
                    break;
                }
                send(&mut gm, &mut session, Event::Wheel(false));
            }
            let last_row = screen(&gm, &session)
                .row(&last)
                .cloned()
                .expect("scrolled to the last");
            assert!(
                last_row.area.y + last_row.area.h <= SIZE[1] as f32 + 0.01,
                "{:?}",
                last_row.area
            );
        }
    }

    #[test]
    fn the_inspector_s_values_and_the_head_are_words_of_the_language_in_use() {
        let (mut gm, mut session) = directing();
        let scout = scout(&session);
        session
            .run(
                "entity.set_component",
                &json!({"id": scout.0, "component": {"type": "behaviour", "mode": "idle", "team": "blue"}}),
            )
            .unwrap();
        session
            .run(
                "ui.setting",
                &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
            )
            .unwrap();
        select_scout(&mut gm, &mut session);
        key(&mut gm, &mut session, Command::Panel);
        // A side's name is the world's own (a team is called what its file says); everything
        // else the panel says is the language's.
        for (label, value) in [
            ("Kant", "blue"),
            ("Order", "houden"),
            ("Alertheid", "veilig"),
            ("Houding", "staand"),
            ("Groep", "geen"),
            ("Formatie", "geen"),
        ] {
            let (_, said, _, _) = control_of(&gm, &session, &id_of(&gm, &session, label));
            assert_eq!(said, value, "{label}");
        }
        assert_eq!(
            foot(&gm, &session).0,
            "Kies met de pijltjes, bevestig met Enter."
        );
        let (segments, lit) = head(&gm, &session);
        assert_eq!(
            segments
                .iter()
                .map(|(word, _)| word.as_str())
                .collect::<Vec<_>>(),
            ["info", "wereld", "kanten", "toetsen"]
        );
        assert_eq!(lit, Some(0));
        // Without a side the row says so in the language, in the caption and the segment.
        let none = {
            let mut other = directing();
            other
                .1
                .run(
                    "ui.setting",
                    &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
                )
                .unwrap();
            select_scout(&mut other.0, &mut other.1);
            key(&mut other.0, &mut other.1, Command::Panel);
            let (_, said, control, _) =
                control_of(&other.0, &other.1, &id_of(&other.0, &other.1, "Kant"));
            assert_eq!(said, "geen kant");
            match control {
                panel::Control::Segmented { segments, .. } => segments,
                other => panic!("{other:?}"),
            }
        };
        assert!(none.iter().any(|word| word == "geen kant"), "{none:?}");
        // Two waiting orders behind a move, said in the language.
        key(&mut gm, &mut session, Command::Panel);
        key(&mut gm, &mut session, Command::Panel);
        session
            .run(
                "gm.order",
                &json!({"entity": scout.0, "order": "move", "point": [1.0, 1.0]}),
            )
            .unwrap();
        for point in [[2.0, 3.0], [4.0, 5.0]] {
            session
                .run(
                    "gm.order",
                    &json!({"entity": scout.0, "order": "move", "point": point, "queue": true}),
                )
                .unwrap();
        }
        key(&mut gm, &mut session, Command::Panel);
        // (The screen's rows say them in the language; `panel_rows` is the console's English.)
        let waiting: Vec<String> = screen(&gm, &session)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .filter(|r| {
                matches!(
                    &r.kind,
                    PanelRowKind::Control {
                        control: panel::Control::Cross,
                        ..
                    }
                )
            })
            .map(|r| r.text.clone())
            .collect();
        assert_eq!(
            waiting,
            ["1. verplaatsen naar (2, 3)", "2. verplaatsen naar (4, 5)"]
        );
    }

    // ---- batch19: the left panel scrolls when its rows do not fit ----

    /// The inspector's rows as they are drawn in a picture of `size`: each row shown, with
    /// its index among the panel's rows, its drawn height and its slot's height.
    fn inspector_shown(
        gm: &Gm,
        session: &Session,
        size: [f64; 2],
    ) -> (f64, Vec<(String, usize, f32, f64)>) {
        let world = session.current_world();
        let texts = session.texts();
        let unplaced = gm
            .left_unplaced(world, size, &texts)
            .expect("the left panel is laid out");
        let panel = gm
            .panels(world, size, None, &texts)
            .expect("the camera is up")
            .panels
            .into_iter()
            .find(|p| p.title == texts.text("gm.panel.inspector", &[]))
            .expect("the inspector");
        let rows = panel
            .rows
            .iter()
            .filter_map(|row| {
                let index = row.id.strip_prefix("row:")?.parse().ok()?;
                let slot = unplaced.heights.get(index).copied().unwrap_or(0.0);
                Some((row.text.clone(), index, row.area.h, slot))
            })
            .collect();
        (unplaced.caps, rows)
    }

    /// Sentry selected with a move under way and four orders waiting behind it, the inspector
    /// open in a picture of `size`: its rows do not all fit there. (Since the rows are
    /// measured with the font, two waiting orders fit at 960 x 540: the inspector is ten
    /// rows of one or two lines in the room between the strips.)
    fn inspector_with_a_queue(size: [f64; 2]) -> (Gm, Session) {
        let (mut gm, mut session) = directing();
        let sentry = session
            .current_world()
            .entities()
            .find(|e| e.name == "Sentry")
            .unwrap()
            .id;
        session
            .run(
                "gm.order",
                &json!({"entity": sentry.0, "order": "move", "point": [1.0, 1.0]}),
            )
            .unwrap();
        for point in [[3.0, 2.0], [-4.0, 6.0], [5.0, 3.0], [-2.0, 4.0]] {
            session
                .run(
                    "gm.order",
                    &json!({"entity": sentry.0, "order": "move", "point": point, "queue": true}),
                )
                .unwrap();
        }
        click_world(
            &mut gm,
            &mut session,
            gamecraft_math::DVec3::new(5.0, 0.9, 0.0),
        );
        assert_eq!(gm.selection().as_slice(), [sentry]);
        cursor_in(&mut gm, &mut session, [size[0] * 0.5, size[1] * 0.5], size);
        key(&mut gm, &mut session, Command::Panel);
        assert_eq!(gm.panel(), crate::Panel::Inspector);
        (gm, session)
    }

    #[test]
    fn the_inspector_with_a_queue_scrolls_to_its_last_rows_with_the_wheel_and_the_arrows() {
        // Four waiting orders make the inspector taller than the room it has at 960 x 540,
        // and the more at 640 x 360. As in the keys panel: the wheel over the panel scrolls
        // it (the ring comes to a row that is shown), the arrows bring the ring to the last
        // row and the panel scrolls to show it, every row shown is whole, and the panel
        // stays between the strips and out of the middle of the picture.
        for size in [[960.0, 540.0], [640.0, 360.0]] {
            let (mut gm, mut session) = inspector_with_a_queue(size);
            let labels: Vec<String> = gm
                .panel_rows(session.current_world())
                .iter()
                .map(|row| row.label.clone())
                .collect();
            let last = labels.len() - 1;
            assert_eq!(
                labels.last().map(String::as_str),
                Some("Formation"),
                "{labels:?}"
            );
            assert!(labels.iter().any(|l| l == "Stance") && labels.iter().any(|l| l == "Group"));
            let texts = |shown: &[(String, usize, f32, f64)]| -> Vec<String> {
                shown.iter().map(|row| row.0.clone()).collect()
            };
            let ring = |gm: &Gm, session: &Session| -> Option<usize> {
                screen_at(gm, session, size)
                    .panels
                    .iter()
                    .flat_map(|p| p.rows.iter())
                    .find_map(|r| match &r.kind {
                        PanelRowKind::Control { focused: true, .. } => {
                            r.id.strip_prefix("row:")?.parse().ok()
                        }
                        _ => None,
                    })
            };
            let whole = |caps: f64, shown: &[(String, usize, f32, f64)]| {
                for (text, _, drawn, slot) in shown {
                    assert!(
                        f64::from(*drawn) >= slot - caps * 0.08 - 0.01,
                        "{text} is drawn {drawn} of its {slot}"
                    );
                }
            };
            // The pointer over the panel, as it is while the wheel scrolls it: a row's hint
            // takes the foot's lines, and the rows give them up.
            let over = {
                let panel = screen_at(&gm, &session, size)
                    .panels
                    .into_iter()
                    .find(|p| p.title == "inspector")
                    .expect("the inspector");
                [
                    f64::from(panel.area.x + panel.area.w * 0.5),
                    f64::from(panel.area.y + panel.area.h * 0.5),
                ]
            };
            cursor_in(&mut gm, &mut session, over, size);
            let (caps, first) = inspector_shown(&gm, &session, size);
            assert!(
                first.len() < labels.len(),
                "{} of {} rows at {size:?}",
                first.len(),
                labels.len()
            );
            let hidden: Vec<String> = labels
                .iter()
                .filter(|l| !texts(&first).iter().any(|t| t == *l))
                .cloned()
                .collect();
            assert!(
                hidden.iter().any(|l| l == "Formation"),
                "the last row is not shown at first: {first:?}"
            );
            assert_eq!(ring(&gm, &session), Some(0));
            whole(caps, &first);
            let before = entries(&session);
            // The wheel over the panel scrolls it down to Stance, Group and the last row; the
            // ring is on a shown row; each row shown is whole.
            let [x, y] = {
                let panel = screen_at(&gm, &session, size)
                    .panels
                    .into_iter()
                    .find(|p| p.title == "inspector")
                    .expect("the inspector");
                [
                    f64::from(panel.area.x + panel.area.w * 0.5),
                    f64::from(panel.area.y + panel.area.h * 0.5),
                ]
            };
            cursor_in(&mut gm, &mut session, [x, y], size);
            let mut notches = 0;
            while !texts(&inspector_shown(&gm, &session, size).1)
                .iter()
                .any(|t| t == "Formation")
                && notches < 32
            {
                send(&mut gm, &mut session, Event::Wheel(false));
                notches += 1;
            }
            let (caps, scrolled) = inspector_shown(&gm, &session, size);
            assert!(notches >= 1, "the wheel scrolls the inspector at {size:?}");
            for label in ["Stance", "Group", "Formation"] {
                assert!(
                    texts(&scrolled).iter().any(|t| t == label),
                    "after {notches} notches {label} is shown at {size:?}: {scrolled:?}"
                );
            }
            assert!(
                scrolled.iter().any(|row| row.1 == last),
                "the last row: {scrolled:?}"
            );
            whole(caps, &scrolled);
            let shown: Vec<usize> = scrolled.iter().map(|row| row.1).collect();
            assert!(
                ring(&gm, &session).is_some_and(|r| shown.contains(&r)),
                "the ring is on a shown row"
            );
            // The last page: the wheel down again changes nothing.
            for _ in 0..4 {
                send(&mut gm, &mut session, Event::Wheel(false));
            }
            assert_eq!(inspector_shown(&gm, &session, size).1, scrolled);
            // Up again: the first rows are back, as they were.
            for _ in 0..notches + 4 {
                send(&mut gm, &mut session, Event::Wheel(true));
            }
            assert_eq!(inspector_shown(&gm, &session, size).1, first);
            // The arrows, as the panel has the keys (no field is typed into): the ring walks
            // down to the last row and the panel scrolls to show it, then up to the first.
            cursor_in(&mut gm, &mut session, [x, y], size);
            for _ in 0..labels.len() {
                key(&mut gm, &mut session, Command::ListDown);
            }
            let (caps, end) = inspector_shown(&gm, &session, size);
            assert_eq!(ring(&gm, &session), Some(last));
            assert!(end.iter().any(|row| row.1 == last), "{end:?}");
            whole(caps, &end);
            for _ in 0..labels.len() {
                key(&mut gm, &mut session, Command::ListUp);
            }
            assert_eq!(ring(&gm, &session), Some(0));
            let (caps, top) = inspector_shown(&gm, &session, size);
            assert!(top.iter().any(|row| row.1 == 0), "{top:?}");
            whole(caps, &top);
            assert!(
                changes(&session, before).is_empty(),
                "scrolling sends nothing"
            );
            for panel in screen_at(&gm, &session, size).panels {
                assert!(
                    panel.area.y >= 0.0 && panel.area.y + panel.area.h <= size[1] as f32 + 0.01,
                    "{:?}",
                    panel.area
                );
                assert!(!meet(&panel.area, &keep_clear(size)), "{:?}", panel.area);
            }
        }
    }

    // ---- batch21: nothing of the screen is cut, in either language, at any size ----

    /// The screen's frame painted as the renderer draws it, with the fonts the screen
    /// measured its rows with, and every text it painted.
    fn painted(m: &EguiMeasure, frame: &PanelFrame, size: [f64; 2]) -> Vec<String> {
        let ctx = m.0.clone();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0] as f32, size[1] as f32),
            )),
            ..Default::default()
        };
        let theme =
            gamecraft_render::theme::Theme::new(gamecraft_project::palette::Palette::Default, 1.0);
        let mut output = ctx.run_ui(input, |ui| {
            gamecraft_render::panel::paint(&ui.painter().clone(), frame, &theme, &|_| None)
        });
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|clipped| match clipped.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    /// Nothing of the screen `what` is cut: no text the painter draws ends in an ellipsis,
    /// and every word of every row's text and detail (a head's and a chip's words included)
    /// is drawn.
    fn check_whole(gm: &Gm, session: &Session, size: [f64; 2], what: &str) {
        let frame = screen_at(gm, session, size);
        let texts = painted(&gm.measure(), &frame, size);
        for text in &texts {
            assert!(
                !text.contains('\u{2026}'),
                "{what} at {size:?}: {text:?} is cut: {texts:?}"
            );
        }
        let drawn = texts.join("\n");
        for row in frame.panels.iter().flat_map(|p| p.rows.iter()) {
            let mut words: Vec<&str> = row
                .text
                .split_whitespace()
                .chain(row.detail.split_whitespace())
                .collect();
            match &row.kind {
                PanelRowKind::Head { segments, .. } => {
                    words.extend(
                        segments.iter().flat_map(|s| {
                            s.word.split_whitespace().chain(s.key.split_whitespace())
                        }),
                    );
                }
                PanelRowKind::Chip { key, .. } | PanelRowKind::Chosen { key, .. } => {
                    words.extend(key.split_whitespace());
                }
                PanelRowKind::Control {
                    control: panel::Control::Segmented { segments, .. },
                    ..
                }
                | PanelRowKind::Control {
                    control: panel::Control::Relation { segments, .. },
                    ..
                } => {
                    words.extend(segments.iter().map(String::as_str));
                }
                _ => {}
            }
            for word in words {
                assert!(
                    drawn.contains(word),
                    "{what} at {size:?}: {word:?} of {:?} is not drawn: {texts:?}",
                    row.id
                );
            }
        }
    }

    /// Every state of the screen, in English and in nl-BE, at 960 x 540 and at 640 x 360,
    /// with the text at its own size and at 200 %: painted as the renderer draws it, with the
    /// fonts the screen measured its rows with, nothing is cut. The cursor is over free
    /// ground, where its card shows.
    #[test]
    fn no_visible_string_of_any_panel_is_cut_in_either_language_at_any_size() {
        for lang in ["en", "nl-BE"] {
            for size in [[960.0, 540.0], [640.0, 360.0]] {
                for scale in [1.0, 2.0] {
                    let (mut gm, mut session) = directing();
                    session
                        .run(
                            "ui.setting",
                            &json!({"lang": lang, "ui_scale": scale, "palette": "default", "reduce_motion": false}),
                        )
                        .unwrap();
                    let what = format!("{lang} at {size:?}, text {scale}");
                    let ground = [size[0] * 0.68, size[1] * 0.62];
                    cursor_in(&mut gm, &mut session, ground, size);
                    check_whole(&gm, &session, size, &format!("{what}: nothing open"));
                    key(&mut gm, &mut session, Command::Panel);
                    frame(&mut gm, &mut session, 0.1);
                    cursor_in(&mut gm, &mut session, ground, size);
                    check_whole(&gm, &session, size, &format!("{what}: the empty inspector"));
                    select_scout(&mut gm, &mut session);
                    cursor_in(&mut gm, &mut session, ground, size);
                    check_whole(&gm, &session, size, &format!("{what}: the inspector"));
                    // The head, a row and the foot under the pointer.
                    let head = screen_at(&gm, &session, size)
                        .row("head")
                        .expect("the head")
                        .area;
                    cursor_in(
                        &mut gm,
                        &mut session,
                        [
                            f64::from(head.x + head.w * 0.5),
                            f64::from(head.y + head.h * 0.5),
                        ],
                        size,
                    );
                    check_whole(&gm, &session, size, &format!("{what}: the head hovered"));
                    let shown = screen_at(&gm, &session, size)
                        .panels
                        .iter()
                        .flat_map(|p| p.rows.iter())
                        .find(|r| r.id.starts_with("row:"))
                        .expect("a row is shown")
                        .area;
                    cursor_in(
                        &mut gm,
                        &mut session,
                        [
                            f64::from(shown.x + shown.w * 0.5),
                            f64::from(shown.y + shown.h * 0.5),
                        ],
                        size,
                    );
                    check_whole(&gm, &session, size, &format!("{what}: a row hovered"));
                    cursor_in(&mut gm, &mut session, ground, size);
                    key(&mut gm, &mut session, Command::Panel);
                    frame(&mut gm, &mut session, 0.1);
                    check_whole(&gm, &session, size, &format!("{what}: the world panel"));
                    key(&mut gm, &mut session, Command::Panel);
                    frame(&mut gm, &mut session, 0.1);
                    key(&mut gm, &mut session, Command::Help);
                    for _ in 0..2 {
                        cursor_in(
                            &mut gm,
                            &mut session,
                            [
                                size[0] * gamecraft_render::panel::ROW_END as f64 * 2.0
                                    + size[0] * 0.1,
                                size[1] * 0.5,
                            ],
                            size,
                        );
                        send(&mut gm, &mut session, Event::Wheel(false));
                    }
                    check_whole(&gm, &session, size, &format!("{what}: the keys panel"));
                    key(&mut gm, &mut session, Command::Help);
                    key(&mut gm, &mut session, Command::PanelSides);
                    frame(&mut gm, &mut session, 0.1);
                    check_whole(&gm, &session, size, &format!("{what}: the sides panel"));
                    key(&mut gm, &mut session, Command::PanelSides);
                    key(&mut gm, &mut session, Command::Place);
                    check_whole(&gm, &session, size, &format!("{what}: the catalog"));
                    if let Some(row) = screen_at(&gm, &session, size)
                        .panels
                        .iter()
                        .flat_map(|p| p.rows.iter())
                        .find(|r| r.id == "prefab:crate")
                        .map(|r| r.area)
                    {
                        let at = [
                            f64::from(row.x + row.w * 0.5),
                            f64::from(row.y + row.h * 0.5),
                        ];
                        click(&mut gm, &mut session, at);
                        frame(&mut gm, &mut session, 0.1);
                        cursor_in(&mut gm, &mut session, ground, size);
                        frame(&mut gm, &mut session, 0.1);
                        check_whole(
                            &gm,
                            &session,
                            size,
                            &format!("{what}: a ghost and its card"),
                        );
                    } else {
                        panic!("{what}: the catalog has no crate");
                    }
                }
            }
        }
        // The queue of a selection with the inspector scrolled (the still of batch19), in
        // both languages at both sizes.
        for lang in ["en", "nl-BE"] {
            for size in [[960.0, 540.0], [640.0, 360.0]] {
                let (mut gm, mut session) = inspector_with_a_queue(size);
                session
                    .run(
                        "ui.setting",
                        &json!({"lang": lang, "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
                    )
                    .unwrap();
                frame(&mut gm, &mut session, 0.1);
                let what = format!("{lang} at {size:?}: the queue");
                check_whole(&gm, &session, size, &what);
                let panel = screen_at(&gm, &session, size)
                    .panels
                    .into_iter()
                    .find(|p| !p.title.is_empty())
                    .expect("the inspector");
                cursor_in(
                    &mut gm,
                    &mut session,
                    [
                        f64::from(panel.area.x + panel.area.w * 0.5),
                        f64::from(panel.area.y + panel.area.h * 0.5),
                    ],
                    size,
                );
                for _ in 0..4 {
                    send(&mut gm, &mut session, Event::Wheel(false));
                }
                check_whole(&gm, &session, size, &format!("{what}, scrolled"));
            }
        }
    }

    // ---- batch19: the head's buttons are as tall as the band's chips and stand apart ----

    /// The head of the left panel in a picture of `size`: its rectangle, its buttons as the
    /// screen laid them out, and how tall a chip's key frame in the band is there.
    fn head_buttons(gm: &Gm, session: &Session, size: [f64; 2]) -> (Area, Vec<Area>, f64) {
        let row = screen_at(gm, session, size)
            .row("head")
            .expect("the head")
            .clone();
        let PanelRowKind::Head { segments, caps, .. } = row.kind else {
            panic!("the head is not a head");
        };
        let buttons = panel::head_segments(&gm.screen.measure, &row.area, caps, &segments);
        let chip = f64::from(panel::key_w(
            &gm.screen.measure,
            "I",
            gm.band_caps(size[1]) as f32,
        ));
        (row.area, buttons, chip)
    }

    /// Every button of the head is at least as tall as a chip of the band, inside the head,
    /// and no two touch.
    fn check_head(gm: &Gm, session: &Session, size: [f64; 2]) {
        let (head, buttons, chip) = head_buttons(gm, session, size);
        assert_eq!(buttons.len(), 4, "{size:?}");
        for b in &buttons {
            assert!(
                f64::from(b.h) + 0.01 >= chip,
                "{size:?}: {b:?} is shorter than a chip's key frame, {chip}"
            );
            assert!(
                b.x >= head.x - 0.01
                    && b.x + b.w <= head.x + head.w + 0.01
                    && b.y >= head.y - 0.01
                    && b.y + b.h <= head.y + head.h + 0.01,
                "{size:?}: {b:?} lies outside the head {head:?}"
            );
        }
        for pair in buttons.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if (a.y - b.y).abs() < 0.01 {
                assert!(a.x + a.w < b.x, "{size:?}: {a:?} touches {b:?}");
            } else {
                assert!(a.y + a.h <= b.y + 0.01, "{size:?}: {a:?} touches {b:?}");
            }
        }
    }

    #[test]
    fn the_head_s_buttons_are_as_tall_as_the_band_s_chips_and_do_not_touch() {
        let (mut gm, mut session) = directing();
        key(&mut gm, &mut session, Command::Panel);
        // The keys unbound: one line of four at 960 x 540, wrapped at 640 x 360.
        for size in [[960.0, 540.0], [640.0, 360.0], [1280.0, 720.0]] {
            check_head(&gm, &session, size);
        }
        // With the host's keys bound, and with the text twice as tall.
        let mut map = gamecraft_engine::controls::ActionMap::defaults();
        crate::install(&mut map, true);
        let _ = map.bind(
            actions::PANEL_WORLD,
            gamecraft_engine::controls::Binding::press(Input::F3),
            true,
        );
        let _ = map.bind(
            actions::HELP,
            gamecraft_engine::controls::Binding::press(Input::F2),
            true,
        );
        gm.set_key_labels(KeyCaps::of(&map));
        for size in [[960.0, 540.0], [640.0, 360.0]] {
            check_head(&gm, &session, size);
        }
        gm.set_text_scale(2.0);
        for size in [[960.0, 540.0], [640.0, 360.0]] {
            check_head(&gm, &session, size);
        }
        // The keys panel has the same head, over its rows.
        key(&mut gm, &mut session, Command::Help);
        assert!(gm.help_open());
        for size in [[960.0, 540.0], [640.0, 360.0]] {
            check_head(&gm, &session, size);
        }
        // The buttons are where they are drawn: a click on one opens its panel.
        gm.set_text_scale(1.0);
        let _ = key(&mut gm, &mut session, Command::Panel);
        click_head(&mut gm, &mut session, 2);
        assert_eq!(gm.panel(), crate::Panel::Sides);
    }
}
