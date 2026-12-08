//! The inventory screen as data (`docs/design/ui.md`): a pack's layout of the screen, what the
//! screen shows (its two panes, what is moving, the last refusal) and the operations a person
//! makes on it. Pure: no files, no clock, no pixels.
//!
//! - **The layout** is the file `ui/inventory.json` of a pack ([`LAYOUT_FILE`]): a background
//!   image per pane, the worn slots as boxes on a silhouette (`slot_boxes`, shares of the pane),
//!   the size of the text, colours, and the words of the refusals (`reasons`). A later pack's
//!   file replaces an earlier one's. Without any, the screen is plain lists. The file is
//!   hostile input: every error names the file and the field ([`Layout::parse`]).
//! - **What the screen shows** ([`ScreenView`]) is worked out by the engine from the world
//!   (`ui.state` reports it) and drawn by the renderer, so the window and a headless picture
//!   draw the same screen.
//! - **The operations** ([`ScreenOp`]) are what a drag, a double click or a key on the screen
//!   asks for; the engine turns each into `inventory.move`, `inventory.pickup` or
//!   `inventory.drop` with `who` = the player, the screen's only door into the world.

use crate::ProjectError;
use crate::hud::{Color, Where, Words, color, image_path, number, shown};
use crate::locale::Translate;
use gamecraft_world::format::Format;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Where a pack keeps its layout of the inventory screen.
pub const LAYOUT_FILE: &str = "ui/inventory.json";
/// The key of the layout file's version.
pub const LAYOUT_KEY: &str = "gamecraft_inventory";
/// The version of the layout format this crate reads.
pub const LAYOUT_VERSION: u32 = 1;
/// The layout format: its version key and the version this engine reads.
pub const LAYOUT_FORMAT: Format = Format {
    kind: "an inventory screen layout",
    key: LAYOUT_KEY,
    current: LAYOUT_VERSION,
    steps: &[],
};
/// Largest layout file, bytes.
pub const MAX_LAYOUT_BYTES: usize = 64 * 1024;
/// Most slot boxes of a pane.
pub const MAX_SLOT_BOXES: usize = 32;
/// The smallest and the largest text, shares of the frame's height (the height of capitals).
pub const TEXT_SIZE_RANGE: [f64; 2] = [0.008, 0.06];
/// The text size of a screen without a layout, shares of the frame's height.
pub const DEFAULT_TEXT_SIZE: f64 = 0.018;
/// The panes on the picture, top and bottom as shares of its height: under each pane's title
/// is the room of its list ([`rows_shown`]). The renderer lays the panes out with them.
pub const PANES_Y: [f64; 2] = [0.06, 0.80];
/// A row of a list over the height of the text's capitals.
pub const ROW_OVER_CAPS: f64 = 2.0;
/// The title of a pane, over a row of its list.
pub const TITLE_ROWS: f64 = 1.3;
/// Most rows a pane's list shows at once, whatever the text's size; the rest wait for the
/// scroll.
pub const MAX_ROWS: usize = 256;
/// The refusals a layout may word: the reasons of `inventory.move`, `inventory.pickup` and
/// `inventory.drop` (`docs/design/inventory.md`).
pub const REASONS: [&str; 12] = [
    "not_accepted",
    "full_count",
    "full_volume",
    "full_mass",
    "cycle",
    "too_deep",
    "out_of_reach",
    "not_lootable",
    "down",
    "busy",
    "moving",
    "missing",
];

/// How many rows of its list a pane shows at once: the room under its title, in rows of the
/// text's size. The room and a row are both shares of the picture's height, so the picture's
/// size plays no part: a window and a headless session show the same rows, and the renderer
/// counts them with this too. `text_size` is the layout's (the height of the text's capitals, a
/// share of the picture's height) and `ui_scale` the player's text size; one that is not
/// finite or not above 0 is the default.
pub fn rows_shown(text_size: f64, ui_scale: f64) -> usize {
    let text_size = if text_size.is_finite() && text_size > 0.0 {
        text_size
    } else {
        DEFAULT_TEXT_SIZE
    };
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        crate::settings::DEFAULT_UI_SCALE
    };
    let row = text_size * scale * ROW_OVER_CAPS;
    let room = PANES_Y[1] - PANES_Y[0] - TITLE_ROWS * row;
    ((room / row).floor().max(0.0) as usize).min(MAX_ROWS)
}

/// How far the list of a pane can be scrolled, in rows: the scroll that puts its last row at
/// the bottom of the pane, where the wheel stops; a list with no more rows than the pane
/// shows does not scroll (`total`: the rows of the list, `fits`: the rows the pane shows at
/// once, [`rows_shown`]). One rule for the engine's `ui.act`, the window's wheel and the
/// picture (2026-12-08).
pub fn scroll_max(total: usize, fits: usize) -> usize {
    total.saturating_sub(fits.max(1))
}

/// A pane of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    /// The player's own container tree.
    Own,
    /// The container opened, or the ground within reach.
    Other,
}

impl Pane {
    /// The pane's name, as `ui.state` says it.
    pub fn name(self) -> &'static str {
        match self {
            Pane::Own => "own",
            Pane::Other => "other",
        }
    }

    /// The pane `name` names.
    pub fn parse(name: &str) -> Option<Pane> {
        match name {
            "own" => Some(Pane::Own),
            "other" => Some(Pane::Other),
            _ => None,
        }
    }
}

/// How one pane is laid out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneLayout {
    /// The image behind the pane (a silhouette for the own pane), inside `assets/`.
    pub background: Option<String>,
    /// The boxes of slots by slot name, `[x, y, w, h]` as shares of the pane: an item in that
    /// slot of the pane's top container is drawn in its box, on the background.
    pub slot_boxes: BTreeMap<String, [f64; 4]>,
}

/// The colours of the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    /// The words.
    pub text: Color,
    /// Secondary words: slot names, masses, feel.
    pub dim: Color,
    /// Behind each pane.
    pub panel: Color,
    /// A slot's box and the bar of a slot's name.
    pub slot: Color,
    /// What the pointer is over, and what is dragged.
    pub highlight: Color,
    /// The line of a refusal.
    pub refusal: Color,
    /// The bar of a move in progress.
    pub progress: Color,
}

impl Default for Colors {
    fn default() -> Colors {
        Colors {
            text: [0.92, 0.92, 0.88, 1.0],
            dim: [0.68, 0.68, 0.64, 1.0],
            panel: [0.05, 0.06, 0.06, 0.82],
            slot: [0.22, 0.24, 0.24, 0.85],
            highlight: [0.95, 0.82, 0.45, 1.0],
            refusal: [1.0, 0.55, 0.4, 1.0],
            progress: [0.55, 0.8, 0.55, 1.0],
        }
    }
}

/// A pack's layout of the inventory screen (`ui/inventory.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The own pane.
    pub own: PaneLayout,
    /// The other pane.
    pub other: PaneLayout,
    /// The height of the text's capitals, a share of the frame's height.
    pub text_size: f64,
    /// The colours.
    pub colors: Colors,
    /// The words of a refusal by its reason (`not_accepted`: "Does not fit").
    pub reasons: BTreeMap<String, Words>,
}

impl Default for Layout {
    /// Plain lists: no images, no boxes, the engine's sentences for refusals.
    fn default() -> Layout {
        Layout {
            own: PaneLayout::default(),
            other: PaneLayout::default(),
            text_size: DEFAULT_TEXT_SIZE,
            colors: Colors::default(),
            reasons: BTreeMap::new(),
        }
    }
}

impl Layout {
    /// Reads and checks a layout file; `file` names it in errors. Every error names the file
    /// and the field, with what is allowed.
    pub fn parse(text: &str, file: &str) -> Result<Layout, ProjectError> {
        let at = Where { file };
        if text.len() > MAX_LAYOUT_BYTES {
            return Err(at.fail(
                "the file",
                format!(
                    "is {} bytes; a layout is at most {MAX_LAYOUT_BYTES}",
                    text.len()
                ),
            ));
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| {
            ProjectError::in_file(file, format!("not valid JSON: {e}; a layout is an object"))
        })?;
        let Value::Object(map) = &mut value else {
            return Err(ProjectError::in_file(
                file,
                "a layout is an object: {\"gamecraft_inventory\": 1, \"panes\": {...}, \
                 \"reasons\": {...}}",
            ));
        };
        LAYOUT_FORMAT
            .read(map)
            .map_err(|e| ProjectError::in_file(file, e))?;
        const FIELDS: [&str; 5] = [LAYOUT_KEY, "panes", "text_size", "colors", "reasons"];
        if let Some(unknown) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(at.fail(
                unknown,
                "is not a field of a layout; the fields are gamecraft_inventory, panes, \
                 text_size, colors and reasons",
            ));
        }
        let mut layout = Layout::default();
        if let Some(panes) = map.get("panes") {
            let Value::Object(panes) = panes else {
                return Err(at.fail(
                    "panes",
                    format!(
                        "must be an object {{\"own\": {{...}}, \"other\": {{...}}}}, got {}",
                        shown(panes)
                    ),
                ));
            };
            for (name, pane) in panes {
                let path = format!("panes.{name}");
                let parsed = parse_pane(&at, &path, pane)?;
                match Pane::parse(name) {
                    Some(Pane::Own) => layout.own = parsed,
                    Some(Pane::Other) => layout.other = parsed,
                    None => {
                        return Err(at.fail(&path, "is not a pane; the panes are own and other"));
                    }
                }
            }
        }
        if let Some(v) = map.get("text_size") {
            layout.text_size = number(&at, "text_size", v, TEXT_SIZE_RANGE[0], TEXT_SIZE_RANGE[1])?;
        }
        if let Some(colors) = map.get("colors") {
            let Value::Object(colors) = colors else {
                return Err(at.fail(
                    "colors",
                    format!(
                        "must be an object of colours by name, got {}",
                        shown(colors)
                    ),
                ));
            };
            for (name, v) in colors {
                let path = format!("colors.{name}");
                let c = color(&at, &path, v)?;
                let field = match name.as_str() {
                    "text" => &mut layout.colors.text,
                    "dim" => &mut layout.colors.dim,
                    "panel" => &mut layout.colors.panel,
                    "slot" => &mut layout.colors.slot,
                    "highlight" => &mut layout.colors.highlight,
                    "refusal" => &mut layout.colors.refusal,
                    "progress" => &mut layout.colors.progress,
                    _ => {
                        return Err(at.fail(
                            &path,
                            "is not a colour of the screen; the colours are text, dim, panel, \
                             slot, highlight, refusal and progress",
                        ));
                    }
                };
                *field = c;
            }
        }
        if let Some(reasons) = map.get("reasons") {
            let Value::Object(reasons) = reasons else {
                return Err(at.fail(
                    "reasons",
                    format!(
                        "must be an object of words by reason ({{\"not_accepted\": \"Does not \
                         fit\"}}), got {}",
                        shown(reasons)
                    ),
                ));
            };
            for (reason, words) in reasons {
                let path = format!("reasons.{reason}");
                if !REASONS.contains(&reason.as_str()) {
                    return Err(at.fail(
                        &path,
                        format!("is not a reason; the reasons are {}", REASONS.join(", ")),
                    ));
                }
                let words = Words::parse(&at, &path, words)?;
                layout.reasons.insert(reason.clone(), words);
            }
        }
        Ok(layout)
    }

    /// The layout of `pane`.
    pub fn pane(&self, pane: Pane) -> &PaneLayout {
        match pane {
            Pane::Own => &self.own,
            Pane::Other => &self.other,
        }
    }

    /// Every image the layout names, paths inside `assets/`, each once.
    pub fn images(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for pane in [&self.own, &self.other] {
            if let Some(image) = pane.background.as_deref()
                && !out.contains(&image)
            {
                out.push(image);
            }
        }
        out
    }

    /// The words of a refusal: the layout's for its reason (its own, or by key in the
    /// language `texts` gives), else the engine's sentence.
    pub fn refusal_text(
        &self,
        reason: Option<&str>,
        sentence: &str,
        texts: &dyn Translate,
    ) -> String {
        reason
            .and_then(|r| self.reasons.get(r))
            .map(|w| w.resolve(&Value::Null, &|_| Value::Null, texts))
            .unwrap_or_else(|| sentence.to_string())
    }

    /// The keys of the language files the layout names: its refusals'. What `locale.check`
    /// counts as used.
    pub fn keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for words in self.reasons.values() {
            words.keys(&mut out);
        }
        out
    }
}

fn parse_pane(at: &Where<'_>, path: &str, value: &Value) -> Result<PaneLayout, ProjectError> {
    let Value::Object(map) = value else {
        return Err(at.fail(
            path,
            format!(
                "must be an object {{\"background\": image, \"slot_boxes\": {{slot: [x, y, w, \
                 h]}}}}, got {}",
                shown(value)
            ),
        ));
    };
    if let Some(unknown) = map
        .keys()
        .find(|k| !matches!(k.as_str(), "background" | "slot_boxes"))
    {
        return Err(at.fail(
            &format!("{path}.{unknown}"),
            "is not a field of a pane; the fields are background and slot_boxes",
        ));
    }
    let mut out = PaneLayout::default();
    if let Some(v) = map.get("background") {
        out.background = Some(image_path(at, &format!("{path}.background"), v)?);
    }
    if let Some(v) = map.get("slot_boxes") {
        let here = format!("{path}.slot_boxes");
        let Value::Object(boxes) = v else {
            return Err(at.fail(
                &here,
                format!(
                    "must be an object of boxes by slot name ({{\"armour\": [x, y, w, h]}}), \
                     got {}",
                    shown(v)
                ),
            ));
        };
        if boxes.len() > MAX_SLOT_BOXES {
            return Err(at.fail(
                &here,
                format!(
                    "has {} boxes; a pane has at most {MAX_SLOT_BOXES}",
                    boxes.len()
                ),
            ));
        }
        for (slot, b) in boxes {
            let p = format!("{here}.{slot}");
            if slot.is_empty() || slot.chars().count() > 64 {
                return Err(at.fail(&p, "a slot name is 1 to 64 characters"));
            }
            out.slot_boxes.insert(slot.clone(), slot_box(at, &p, b)?);
        }
    }
    Ok(out)
}

/// A box `[x, y, w, h]`: shares of the pane, inside it, with an area.
fn slot_box(at: &Where<'_>, path: &str, value: &Value) -> Result<[f64; 4], ProjectError> {
    let want = "must be [x, y, w, h], shares of the pane from 0 to 1";
    let Value::Array(items) = value else {
        return Err(at.fail(path, format!("{want}, got {}", shown(value))));
    };
    if items.len() != 4 {
        return Err(at.fail(path, format!("{want}; it has {} numbers", items.len())));
    }
    let mut out = [0.0; 4];
    for (i, item) in items.iter().enumerate() {
        let n = number(at, &format!("{path}[{i}]"), item, 0.0, 1.0)?;
        if let Some(slot) = out.get_mut(i) {
            *slot = n;
        }
    }
    let [x, y, w, h] = out;
    if w <= 0.0 || h <= 0.0 {
        return Err(at.fail(path, "the box needs a width and a height above 0"));
    }
    if x + w > 1.0 + 1e-9 || y + h > 1.0 + 1e-9 {
        return Err(at.fail(
            path,
            format!(
                "the box reaches out of the pane (x + w = {}, y + h = {}; at most 1)",
                x + w,
                y + h
            ),
        ));
    }
    Ok(out)
}

// ------------------------------------------------------------------------- what is shown

/// One item as the screen shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ItemView {
    /// The item's id.
    pub id: u64,
    /// Its name for people (its prefab's when it has none of its own).
    pub name: String,
    /// Its prefab.
    pub prefab: Option<String>,
    /// Its icon, inside `assets/` (`item.icon`).
    pub icon: Option<String>,
    /// Units of a stack.
    pub count: u32,
    /// What it carries, its contents included, kilograms.
    pub mass_kg: f64,
    /// A magazine's weight by feel, in the words of the HUD profile in use.
    pub feel: Option<String>,
    /// A magazine's rounds, only where the HUD profile shows them (`inventory_rounds`).
    pub rounds: Option<u32>,
    /// A magazine's capacity, only with `rounds`.
    pub capacity: Option<u32>,
    /// In the hands (the held weapon).
    pub held: bool,
    /// Whether the screen shows this item's slots folded: one row (its name and a count of what
    /// it holds) until a press unfolds it. `Some` for an item that is a container with a slot to
    /// show and sits inside a container; `None` for any other item, which has nothing to fold.
    /// The window's state, per item id (`docs/design/ui.md`), never the world's.
    pub folded: Option<bool>,
    /// How many items lie in the slots of a container that folds ([`ItemView::folded`]): what
    /// unfolding its row shows, not what those items hold themselves.
    pub holds: Option<u32>,
}

/// One slot of a container as the screen shows it: what is in it, and where it sits in the tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SlotView {
    /// The container the slot is of.
    pub container: u64,
    /// The slot's name.
    pub slot: String,
    /// How deep in the pane's tree: 0 for a slot of the pane's top container, 1 for a slot of
    /// an item in one of those, ...
    pub depth: u32,
    /// The name of the item whose slot it is, for a nested slot.
    pub of: Option<String>,
    /// A worn slot.
    pub worn: bool,
    /// The weapon key (1 to 8) of a weapon slot.
    pub weapon_key: Option<u8>,
    /// The items in it, in order (those under way are under [`ScreenView::moving`]).
    pub items: Vec<ItemView>,
    /// How many it holds at most.
    pub max_count: Option<u32>,
}

/// What a pane is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaneKind {
    /// A container: the player's own, a body's, a crate's.
    Container,
    /// The ground within the player's reach.
    Ground,
}

/// One pane as the screen shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaneView {
    /// What it is.
    pub kind: PaneKind,
    /// The container (`None` for the ground).
    pub entity: Option<u64>,
    /// Its title: the container's name, or "Ground".
    pub title: String,
    /// The slots, in tree order: each slot of the top container followed by the slots of the
    /// items in it.
    pub slots: Vec<SlotView>,
    /// The items lying on the ground within reach (a ground pane).
    pub ground: Vec<ItemView>,
    /// Everything in the pane, kilograms.
    pub mass_kg: f64,
}

impl PaneView {
    /// Whether the slot `slot` is a row of the pane's list: every slot is, but one the layout
    /// draws in a box on the pane's background (`boxed`: the names of the slots of the pane's
    /// own container that have a box), whose items are drawn in the box instead. The picture
    /// ([`Self::list_rows`]) and the engine's scroll count the same rows.
    pub fn in_list(&self, slot: &SlotView, boxed: &[String]) -> bool {
        !(slot.depth == 0 && boxed.contains(&slot.slot))
    }

    /// How many rows the pane's list has, as a picture lays it out ([`Self::in_list`]): one
    /// per slot in the list and one per item in it, and one per item on the ground; what a
    /// scroll of the list counts in.
    pub fn list_rows(&self, boxed: &[String]) -> usize {
        self.slots
            .iter()
            .filter(|s| self.in_list(s, boxed))
            .map(|s| 1 + s.items.len())
            .sum::<usize>()
            + self.ground.len()
    }
}

/// A move under way, with its progress.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MovingView {
    /// The item.
    pub item: ItemView,
    /// The character that moves it.
    pub by: u64,
    /// `move`, `pickup` or `drop`.
    pub kind: String,
    /// Where it goes: the container and the slot, `None` for a drop.
    pub to_container: Option<u64>,
    /// The slot it goes into.
    pub to_slot: Option<String>,
    /// When it lands, the running world's time.
    pub done_at_s: f64,
    /// How far it is, 0 to 1.
    pub progress: f64,
}

/// The last refusal, shown until the next operation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RefusalView {
    /// The reason (`not_accepted`), when the refusal names one.
    pub reason: Option<String>,
    /// The words shown: the layout's for the reason, else the engine's sentence.
    pub text: String,
    /// The engine's sentence.
    pub message: String,
    /// The item it was about, when known.
    pub item: Option<u64>,
}

/// How far the list of each pane is scrolled down, in rows: row `n` of a pane's list is
/// the first one drawn. The window's, like the screen: not in the world or the journal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Scroll {
    /// The own pane's list.
    pub own: u32,
    /// The other pane's list.
    pub other: u32,
}

impl Scroll {
    /// How far the list of `pane` is scrolled.
    pub fn get(self, pane: Pane) -> u32 {
        match pane {
            Pane::Own => self.own,
            Pane::Other => self.other,
        }
    }

    /// Scrolls the list of `pane` to `rows`.
    pub fn set(&mut self, pane: Pane, rows: u32) {
        match pane {
            Pane::Own => self.own = rows,
            Pane::Other => self.other = rows,
        }
    }

    /// Both, as `(own, other)`.
    pub fn both(self) -> (u32, u32) {
        (self.own, self.other)
    }
}

/// What the inventory screen shows now.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScreenView {
    /// The screen: `inventory`.
    pub screen: String,
    /// The player whose screen it is.
    pub who: u64,
    /// The own pane.
    pub own: PaneView,
    /// The other pane.
    pub other: PaneView,
    /// How far each pane's list is scrolled down, in rows.
    pub scroll: Scroll,
    /// The moves under way of the player, oldest first.
    pub moving: Vec<MovingView>,
    /// The last refusal.
    pub refusal: Option<RefusalView>,
    /// The running world's time (0 on a document).
    pub time_s: f64,
}

impl ScreenView {
    /// The pane `pane`.
    pub fn pane(&self, pane: Pane) -> &PaneView {
        match pane {
            Pane::Own => &self.own,
            Pane::Other => &self.other,
        }
    }

    /// The pane an item is shown in, `None` for one the screen does not show.
    pub fn pane_of(&self, item: u64) -> Option<Pane> {
        [Pane::Own, Pane::Other].into_iter().find(|p| {
            let pane = self.pane(*p);
            pane.ground.iter().any(|i| i.id == item)
                || pane
                    .slots
                    .iter()
                    .any(|s| s.items.iter().any(|i| i.id == item))
        })
    }

    /// The container items the screen shows folded ([`ItemView::folded`]), by id, in the order
    /// shown: the own pane's, then the other pane's.
    pub fn folded_ids(&self) -> Vec<u64> {
        [&self.own, &self.other]
            .into_iter()
            .flat_map(|pane| pane.slots.iter().flat_map(|s| s.items.iter()))
            .filter(|i| i.folded == Some(true))
            .map(|i| i.id)
            .collect()
    }

    /// The item `item` as the screen shows it, and the pane it is shown in; `None` for one the
    /// screen does not show (inside a folded container, under way, or not in either pane).
    pub fn shown_item(&self, item: u64) -> Option<(Pane, &ItemView)> {
        [Pane::Own, Pane::Other].into_iter().find_map(|pane| {
            let view = self.pane(pane);
            view.ground
                .iter()
                .chain(view.slots.iter().flat_map(|s| s.items.iter()))
                .find(|i| i.id == item)
                .map(|shown| (pane, shown))
        })
    }

    /// How many rows the list of `pane` has as a picture draws it with `layout`: the slots of
    /// the pane's own container that the layout draws in a box are not in it
    /// ([`PaneView::list_rows`]); without a layout, every slot is.
    pub fn list_rows(&self, pane: Pane, layout: Option<&Layout>) -> usize {
        let boxed: Vec<String> = layout
            .map(|l| l.pane(pane).slot_boxes.keys().cloned().collect())
            .unwrap_or_default();
        self.pane(pane).list_rows(&boxed)
    }

    /// `scroll` with each pane's list kept to what it has and to the rows the pane shows
    /// ([`scroll_max`]): a list that shrank under its scroll (items moved, a container folded)
    /// or a text that grew leaves the scroll it had behind. The engine's answer and its state,
    /// the first row a picture draws and where the window's wheel goes on are all this
    /// (2026-12-08). `layout` the pack's (its text size; `None`: the engine's) and `ui_scale`
    /// the player's text size.
    pub fn scroll_kept(&self, scroll: Scroll, layout: Option<&Layout>, ui_scale: f64) -> Scroll {
        let fits = rows_shown(layout.map_or(DEFAULT_TEXT_SIZE, |l| l.text_size), ui_scale);
        let mut kept = scroll;
        for pane in [Pane::Own, Pane::Other] {
            let most =
                u32::try_from(scroll_max(self.list_rows(pane, layout), fits)).unwrap_or(u32::MAX);
            kept.set(pane, scroll.get(pane).min(most));
        }
        kept
    }

    /// The items of the other pane that `take_all` takes, in the order shown: what lies on
    /// the ground, else the items of the container's slots (top level first, as listed).
    pub fn takeable(&self) -> Vec<u64> {
        let pane = &self.other;
        let mut out: Vec<u64> = pane.ground.iter().map(|i| i.id).collect();
        for slot in &pane.slots {
            out.extend(slot.items.iter().map(|i| i.id));
        }
        out
    }

    /// The view as `ui.state` reports it under `panes` and beside.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

// ------------------------------------------------------------------------------ operations

/// A slot an operation names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotTarget {
    /// The container.
    pub container: u64,
    /// The slot's name.
    pub slot: String,
}

/// What a person asks of the inventory screen. The engine turns each into the commands an
/// agent would send (`inventory.move`, `inventory.pickup`, `inventory.drop` with `who`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenOp {
    /// An item dragged onto a slot (a slot's name or box, or an item row in it).
    Move {
        /// The item.
        item: u64,
        /// The slot.
        to: SlotTarget,
    },
    /// An item dragged onto a pane, not onto a slot of it: into the first slot that takes it
    /// (the own container's `pickup_order`), or onto the ground for a ground pane.
    ToPane {
        /// The item.
        item: u64,
        /// The pane.
        pane: Pane,
    },
    /// A double click: the item goes to the other pane.
    Activate {
        /// The item.
        item: u64,
    },
    /// The `take` key over an item of the other pane: into the own pane.
    Take {
        /// The item.
        item: u64,
    },
    /// The `take_all` key: everything of the other pane, one move each, in the order shown.
    TakeAll,
    /// The `drop` key over an own item, or an item dragged off both panes: onto the ground.
    Drop {
        /// The item.
        item: u64,
    },
    /// A press on a container shown inside a container: its slots fold into its row, or unfold
    /// under it. The window's state, per item id; nothing is sent to the world.
    Fold {
        /// The container item.
        item: u64,
    },
    /// The wheel over a pane, or a scroll key: its list moves `by` rows down (negative: up),
    /// kept to what the list has. Nothing is sent to the world.
    Scroll {
        /// The pane.
        pane: Pane,
        /// The rows to move the list by, down; negative to move it up.
        by: i64,
    },
}

impl ScreenOp {
    /// Reads an operation of `ui.act`: `{op, item?, to?, pane?}`; errors name the field.
    pub fn from_params(map: &Map<String, Value>) -> Result<ScreenOp, String> {
        const OPS: &str = "move, to_pane, activate, take, take_all, drop, fold or scroll";
        let op = map
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`op` is missing; it is {OPS}"))?;
        let item = || -> Result<u64, String> {
            map.get("item")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("`item` (an item's id) is needed for the op {op:?}"))
        };
        match op {
            "move" => {
                let to = map
                    .get("to")
                    .and_then(Value::as_object)
                    .ok_or("`to` ({\"container\": id, \"slot\": name}) is needed for move")?;
                let container = to
                    .get("container")
                    .and_then(Value::as_u64)
                    .ok_or("`to.container` must be a container's id")?;
                let slot = to
                    .get("slot")
                    .and_then(Value::as_str)
                    .ok_or("`to.slot` must be a slot's name")?;
                Ok(ScreenOp::Move {
                    item: item()?,
                    to: SlotTarget {
                        container,
                        slot: slot.to_string(),
                    },
                })
            }
            "to_pane" => {
                let pane = map
                    .get("pane")
                    .and_then(Value::as_str)
                    .and_then(Pane::parse)
                    .ok_or("`pane` must be \"own\" or \"other\" for to_pane")?;
                Ok(ScreenOp::ToPane {
                    item: item()?,
                    pane,
                })
            }
            "activate" => Ok(ScreenOp::Activate { item: item()? }),
            "take" => Ok(ScreenOp::Take { item: item()? }),
            "take_all" => Ok(ScreenOp::TakeAll),
            "drop" => Ok(ScreenOp::Drop { item: item()? }),
            "fold" => Ok(ScreenOp::Fold { item: item()? }),
            "scroll" => {
                let pane = map
                    .get("pane")
                    .and_then(Value::as_str)
                    .and_then(Pane::parse)
                    .ok_or("`pane` must be \"own\" or \"other\" for scroll")?;
                let by = map
                    .get("by")
                    .and_then(Value::as_i64)
                    .ok_or("`by` (the rows to scroll down by, a whole number; negative to scroll up) is needed for scroll")?;
                Ok(ScreenOp::Scroll { pane, by })
            }
            other => Err(format!(
                "`op` is {:?}; it is {OPS}",
                other.chars().take(40).collect::<String>()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> Result<Layout, String> {
        Layout::parse(&v.to_string(), "pack/ui/inventory.json").map_err(|e| e.to_string())
    }

    /// A translator for a test: the key with its arguments.
    struct Show;
    impl Translate for Show {
        fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
            let args: Vec<String> = args.iter().map(|(n, v)| format!("{n}={v}")).collect();
            format!("[{key}: {}]", args.join(" "))
        }
    }

    /// The screen of the engine's test of the scroll (`gamecraft-engine`, `ui_screen.rs`): the
    /// own pane as the looting walkthrough's Marine has it with the vest and the pack unfolded
    /// (30 rows; 25 with `boxed`), and 21 items on the ground.
    fn scroll_view() -> (ScreenView, Layout) {
        let mut own = PaneView {
            kind: PaneKind::Container,
            entity: Some(7),
            title: "Marine".into(),
            slots: Vec::new(),
            ground: Vec::new(),
            mass_kg: 0.0,
        };
        for (name, depth, items) in [
            ("armour", 0, 1),
            ("mag_1", 1, 2),
            ("grenade_l", 1, 1),
            ("primary", 0, 1),
            ("back", 0, 1),
            ("main", 1, 15),
            ("uniform", 0, 1),
            ("hands", 0, 0),
        ] {
            own.slots.push(SlotView {
                container: 7,
                slot: name.into(),
                depth,
                items: (0..items)
                    .map(|i| ItemView {
                        id: 100 + i as u64,
                        ..ItemView::default()
                    })
                    .collect(),
                ..SlotView::default()
            });
        }
        let other = PaneView {
            kind: PaneKind::Ground,
            entity: None,
            title: "Ground".into(),
            slots: Vec::new(),
            ground: (0..21)
                .map(|i| ItemView {
                    id: 200 + i,
                    ..ItemView::default()
                })
                .collect(),
            mass_kg: 0.0,
        };
        let view = ScreenView {
            screen: "inventory".into(),
            who: 1,
            own,
            other,
            scroll: Scroll::default(),
            moving: Vec::new(),
            refusal: None,
            time_s: 0.0,
        };
        let layout = Layout {
            own: PaneLayout {
                slot_boxes: [
                    ("primary".to_string(), [0.60, 0.05, 0.18, 0.10]),
                    ("uniform".to_string(), [0.60, 0.20, 0.18, 0.10]),
                    ("hands".to_string(), [0.60, 0.35, 0.18, 0.10]),
                ]
                .into(),
                ..PaneLayout::default()
            },
            ..Layout::default()
        };
        (view, layout)
    }

    #[test]
    fn the_rows_a_pane_shows_follow_the_text_not_the_picture() {
        // The renderer's own count at 1280 x 720 with the default text (its test
        // `a_full_list_still_ends_in_a_count_with_a_folded_kit_...`): 19 rows; the picture's
        // size plays no part, the player's text size does.
        assert_eq!(rows_shown(DEFAULT_TEXT_SIZE, 1.0), 19);
        assert_eq!(rows_shown(DEFAULT_TEXT_SIZE, 0.75), 26);
        assert_eq!(rows_shown(DEFAULT_TEXT_SIZE, 1.25), 15);
        assert_eq!(rows_shown(DEFAULT_TEXT_SIZE, 1.5), 12);
        assert_eq!(rows_shown(DEFAULT_TEXT_SIZE, 2.0), 8);
        // The smallest and the largest text of a layout.
        assert_eq!(rows_shown(TEXT_SIZE_RANGE[0], 1.0), 44);
        assert_eq!(rows_shown(TEXT_SIZE_RANGE[1], 2.0), 1);
        // Not a number, zero or below: the default; a row past any room shows nothing.
        assert_eq!(rows_shown(f64::NAN, 1.0), 19);
        assert_eq!(rows_shown(DEFAULT_TEXT_SIZE, 0.0), 19);
        assert_eq!(rows_shown(f64::MAX, f64::MAX), 0);
    }

    #[test]
    fn a_scroll_ends_where_the_last_row_is_at_the_bottom_of_the_pane() {
        assert_eq!(scroll_max(25, 19), 6);
        assert_eq!(scroll_max(21, 19), 2);
        assert_eq!(scroll_max(19, 19), 0, "a list that fits does not scroll");
        assert_eq!(scroll_max(2, 19), 0);
        assert_eq!(scroll_max(0, 19), 0);
        assert_eq!(
            scroll_max(30, 0),
            29,
            "a pane that shows no row still reaches its last"
        );
    }

    #[test]
    fn the_list_leaves_out_the_slots_a_layout_draws_in_boxes() {
        let (mut view, layout) = scroll_view();
        assert_eq!(view.list_rows(Pane::Own, None), 30);
        assert_eq!(view.list_rows(Pane::Own, Some(&layout)), 25);
        assert_eq!(view.list_rows(Pane::Other, Some(&layout)), 21);
        // A nested slot named like a box stays in the list: only a slot of the pane's own
        // container leaves it for its box.
        view.own.slots.push(SlotView {
            container: 300,
            slot: "hands".to_string(),
            depth: 1,
            items: vec![ItemView::default()],
            ..SlotView::default()
        });
        assert_eq!(view.list_rows(Pane::Own, Some(&layout)), 27);
        // A box that names no slot changes nothing.
        let stray = Layout {
            own: PaneLayout {
                slot_boxes: [("nobody".to_string(), [0.1, 0.1, 0.2, 0.2])].into(),
                ..PaneLayout::default()
            },
            ..Layout::default()
        };
        assert_eq!(view.list_rows(Pane::Own, Some(&stray)), 32);
    }

    #[test]
    fn a_scroll_is_kept_to_what_each_panes_list_has_and_the_pane_shows() {
        let (view, layout) = scroll_view();
        let asked = Scroll {
            own: 45,
            other: 1000,
        };
        assert_eq!(
            view.scroll_kept(asked, Some(&layout), 1.0),
            Scroll { own: 6, other: 2 },
            "25 and 21 rows, 19 shown: the own pane's scroll does not count the other's rows"
        );
        // A text twice the size shows 8 rows.
        assert_eq!(
            view.scroll_kept(asked, Some(&layout), 2.0),
            Scroll { own: 17, other: 13 }
        );
        // Without the layout every slot is in the list.
        assert_eq!(
            view.scroll_kept(asked, None, 1.0),
            Scroll { own: 11, other: 2 }
        );
        // The layout's own text size counts: 0.009 shows 39 rows, more than either list has.
        let small = Layout {
            text_size: 0.009,
            ..layout.clone()
        };
        assert_eq!(
            view.scroll_kept(asked, Some(&small), 1.0),
            Scroll::default()
        );
        // A scroll within the lists stays.
        assert_eq!(
            view.scroll_kept(Scroll { own: 3, other: 1 }, Some(&layout), 1.0),
            Scroll { own: 3, other: 1 }
        );
    }

    #[test]
    fn a_full_layout_reads() {
        let layout = parse(json!({
            "gamecraft_inventory": 1,
            "panes": {
                "own": {"background": "ui/inventory/figure.png",
                        "slot_boxes": {"armour": [0.3, 0.2, 0.4, 0.3], "back": [0, 0, 0.2, 0.2]}},
                "other": {"background": "ui/inventory/figure.png"}
            },
            "text_size": 0.02,
            "colors": {"text": [1, 1, 1], "refusal": [1, 0, 0, 0.5]},
            "reasons": {"not_accepted": "Does not fit", "full_count": "No room", "busy": {"key": "inventory.busy"}}
        }))
        .unwrap();
        assert_eq!(layout.own.slot_boxes["armour"], [0.3, 0.2, 0.4, 0.3]);
        assert_eq!(layout.images(), vec!["ui/inventory/figure.png"]);
        assert_eq!(layout.colors.refusal, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(
            layout.refusal_text(Some("not_accepted"), "not_accepted: item 4 ...", &Show),
            "Does not fit"
        );
        assert_eq!(
            layout.refusal_text(Some("busy"), "busy: ...", &Show),
            "[inventory.busy: value=null]"
        );
        assert_eq!(layout.refusal_text(None, "gone", &Show), "gone");
        assert_eq!(
            layout.keys(),
            ["inventory.busy".to_string()].into_iter().collect()
        );
    }

    #[test]
    fn an_empty_layout_is_plain_lists() {
        let layout = parse(json!({})).unwrap();
        assert_eq!(layout, Layout::default());
    }

    #[test]
    fn every_bad_field_is_named() {
        let cases = [
            (json!([]), "a layout is an object"),
            (json!({"panes": 1}), "panes: must be an object"),
            (json!({"panes": {"left": {}}}), "panes.left: is not a pane"),
            (
                json!({"panes": {"own": {"bg": "x.png"}}}),
                "panes.own.bg: is not a field",
            ),
            (
                json!({"panes": {"own": {"background": "../x.png"}}}),
                "panes.own.background: \"../x.png\" is not an image path",
            ),
            (
                json!({"panes": {"own": {"slot_boxes": {"a": [0.5, 0, 0.6, 0.1]}}}}),
                "panes.own.slot_boxes.a: the box reaches out of the pane",
            ),
            (
                json!({"panes": {"own": {"slot_boxes": {"a": [0, 0, 0, 0.1]}}}}),
                "panes.own.slot_boxes.a: the box needs a width",
            ),
            (
                json!({"panes": {"own": {"slot_boxes": {"a": [0, 0, 1]}}}}),
                "panes.own.slot_boxes.a: must be [x, y, w, h]",
            ),
            (
                json!({"panes": {"own": {"slot_boxes": {"a": [0, 0, "x", 1]}}}}),
                "panes.own.slot_boxes.a[2]: must be a number",
            ),
            (json!({"text_size": 1}), "text_size: 1 is outside"),
            (
                json!({"colors": {"ink": [1, 1, 1]}}),
                "colors.ink: is not a colour",
            ),
            (
                json!({"colors": {"text": [2, 1, 1]}}),
                "colors.text[0]: 2 is outside",
            ),
            (
                json!({"reasons": {"nope": "x"}}),
                "reasons.nope: is not a reason",
            ),
            (
                json!({"reasons": {"busy": 3}}),
                "reasons.busy: must be text",
            ),
            (json!({"fonts": {}}), "fonts: is not a field of a layout"),
            (json!({"gamecraft_inventory": 9}), "inventory screen layout"),
        ];
        for (value, needle) in cases {
            let e = parse(value.clone()).expect_err(&value.to_string());
            assert!(e.contains("pack/ui/inventory.json"), "{e}");
            assert!(e.contains(needle), "{value}: `{e}` lacks `{needle}`");
        }
        let big = format!(
            "{{\"reasons\": {{\"busy\": \"{}\"}}}}",
            "x".repeat(MAX_LAYOUT_BYTES)
        );
        assert!(
            Layout::parse(&big, "f")
                .unwrap_err()
                .to_string()
                .contains("bytes")
        );
    }

    #[test]
    fn operations_read_from_params_and_name_the_field() {
        let op = |v: Value| ScreenOp::from_params(v.as_object().unwrap());
        assert_eq!(
            op(json!({"op": "move", "item": 4, "to": {"container": 2, "slot": "main"}})),
            Ok(ScreenOp::Move {
                item: 4,
                to: SlotTarget {
                    container: 2,
                    slot: "main".into()
                }
            })
        );
        assert_eq!(op(json!({"op": "take_all"})), Ok(ScreenOp::TakeAll));
        assert_eq!(
            op(json!({"op": "to_pane", "item": 1, "pane": "own"})),
            Ok(ScreenOp::ToPane {
                item: 1,
                pane: Pane::Own
            })
        );
        assert!(op(json!({"op": "drop"})).unwrap_err().contains("`item`"));
        assert!(
            op(json!({"op": "move", "item": 1}))
                .unwrap_err()
                .contains("`to`")
        );
        assert!(
            op(json!({"op": "to_pane", "item": 1, "pane": "left"}))
                .unwrap_err()
                .contains("`pane`")
        );
        assert!(op(json!({"op": "fly"})).unwrap_err().contains("`op`"));
        assert!(op(json!({})).unwrap_err().contains("`op`"));
        assert_eq!(
            op(json!({"op": "fold", "item": 7})),
            Ok(ScreenOp::Fold { item: 7 })
        );
        assert!(op(json!({"op": "fold"})).unwrap_err().contains("`item`"));
        assert!(
            op(json!({"op": "fold", "item": -1}))
                .unwrap_err()
                .contains("`item`")
        );
        assert_eq!(
            op(json!({"op": "scroll", "pane": "other", "by": -2})),
            Ok(ScreenOp::Scroll {
                pane: Pane::Other,
                by: -2
            })
        );
        assert!(
            op(json!({"op": "scroll", "by": 1}))
                .unwrap_err()
                .contains("`pane`")
        );
        assert!(
            op(json!({"op": "scroll", "pane": "own"}))
                .unwrap_err()
                .contains("`by`")
        );
    }
}
