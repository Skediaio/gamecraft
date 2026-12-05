//! Draws a menu over the frame (`docs/design/ui.md`): what the menu shows (a
//! [`MenuView`], worked out by the engine and the host without pixels) laid out on the
//! picture, so a window and a headless picture draw the same menu, whatever menu a pack gives.
//!
//! [`place`] lays the menu out on a picture, pure and without egui: the panel, its title, the
//! screen's columns with their elements, each a rectangle in pixels, over the foot with the
//! refusal line and the foot's buttons. A column's items without rows of their own (a button,
//! a one-row setting, a slider, a line) take their height; its lists (the profiles, the
//! languages, the bindings) share the rows that remain, in order: a list that would get fewer
//! rows than its `min_rows` gives way with its heading, each takes at most its `max_rows` and
//! leaves the later ones their `min_rows`, and the bindings fill the column. A bindings row
//! whose label and keys do not fit on one line (measured, [`Measure`]) takes the label over
//! several lines and the keys on a line of their own below, so no label is cut up to 150 %.
//! A column without a list whose items do not all fit moves by blocks (a block starts at
//! each heading) with the menu's `scroll`. [`paint`] draws exactly those rectangles with egui
//! ([`crate::ui`]) in the words of the view and under the [`Theme`], and the window hit-tests
//! the same ones ([`Placed::hit`]) to turn a click or the wheel into the row's `ui.act`.

use crate::inventory::{
    Area, ListWindow, text_at, text_right, text_right_cut, text_sentence, text_wrapped,
};
use crate::theme::Theme;
use egui::{Color32, FontId};
use gamecraft_project::Palette;
use gamecraft_project::menu::{Element, ElementKind, MenuView, Setting, rows_shown};
use gamecraft_project::palette::{Chrome, Role};
use std::sync::Arc;

/// How wide the menu's words are and over how many lines they wrap: the fonts it is drawn
/// with. [`place`] asks it for the bindings rows, so a window's hit test and the picture lay
/// the rows out the same: the renderer measures with its [`egui::Painter`], a window with an
/// [`EguiMeasure`] (the same fonts, before any frame is drawn).
pub trait Measure {
    /// The width of `text` on one line, its capitals `caps` pixels tall.
    fn width(&self, text: &str, caps: f32) -> f32;
    /// Over how many lines `text` wraps within `wrap_w` pixels, at least one.
    fn lines(&self, text: &str, caps: f32, wrap_w: f32) -> usize;
    /// The height of one line of text at `caps`, as egui lays it out.
    fn line_height(&self, caps: f32) -> f32;
}

/// [`Measure`] with the fonts of an egui context: the renderer's default ones, so a window
/// can lay a menu out for its hit test without a painter (the fonts are there before the
/// first frame). When pack fonts come, the renderer hands its own context.
#[derive(Clone, Default)]
pub struct EguiMeasure(pub egui::Context);

impl std::fmt::Debug for EguiMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EguiMeasure")
    }
}

/// The font of the menu's words: `caps` tall capitals.
fn font(caps: f32) -> FontId {
    FontId::proportional(caps * crate::inventory::EM_OVER_CAPS)
}

impl Measure for egui::Painter {
    fn width(&self, text: &str, caps: f32) -> f32 {
        self.layout_no_wrap(text.to_owned(), font(caps), Color32::PLACEHOLDER)
            .size()
            .x
    }

    fn lines(&self, text: &str, caps: f32, wrap_w: f32) -> usize {
        self.layout(text.to_owned(), font(caps), Color32::PLACEHOLDER, wrap_w)
            .rows
            .len()
            .max(1)
    }

    fn line_height(&self, caps: f32) -> f32 {
        self.layout_no_wrap("Ag".to_owned(), font(caps), Color32::PLACEHOLDER)
            .size()
            .y
    }
}

impl Measure for EguiMeasure {
    fn width(&self, text: &str, caps: f32) -> f32 {
        self.0
            .fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font(caps), Color32::PLACEHOLDER))
            .size()
            .x
    }

    fn lines(&self, text: &str, caps: f32, wrap_w: f32) -> usize {
        self.0
            .fonts_mut(|f| f.layout(text.to_owned(), font(caps), Color32::PLACEHOLDER, wrap_w))
            .rows
            .len()
            .max(1)
    }

    fn line_height(&self, caps: f32) -> f32 {
        self.0
            .fonts_mut(|f| f.layout_no_wrap("Ag".to_owned(), font(caps), Color32::PLACEHOLDER))
            .size()
            .y
    }
}

/// The height of the font's capitals over the height of the picture, and a row over it.
const CAPS: f32 = 0.024;
const ROW_OVER_CAPS: f32 = 1.9;
/// The gaps, in capitals: the band over the columns under the title, a heading (its words are
/// 0.85 tall) and the gap before one, between a column's last row and the foot, and between
/// the refusal line and the foot's buttons.
const TITLE_BAND: f32 = 3.0;
const HEADING_CAPS: f32 = 1.05;
/// A heading's words (and the note beside them), over the capitals.
const HEADING_NOTE: f32 = 0.7;
const HEADING_GAP: f32 = 0.35;
const BOTTOM_MARGIN: f32 = 0.4;
const FOOT_GAP: f32 = 0.25;
/// A bindings row: its padding at each side, and the gap between its label and its keys, in
/// capitals. No share of the row is kept for the keys: the words are measured, and a row
/// whose label and keys do not fit side by side takes the label over more lines and the keys
/// on a line of their own below.
const ROW_PAD: f32 = 0.6;
const KEYS_GAP: f32 = 0.5;
/// A slider's label, in capitals, at the left of its row, and its value at the right; the
/// track is between them. The words grow with the capitals, so the rooms need not: the
/// longest label of the engine's languages ("Hoofdvolume") and "100%" fit in them.
const SLIDER_LABEL: f32 = 8.1;
const SLIDER_VALUE: f32 = 3.4;
/// A slider's row over the capitals: shorter than a row, so the four of the engine's pause
/// menu fit under its other settings at every text size but 200 %.
const SLIDER_ROW_OVER_CAPS: f32 = 1.35;
/// In a column narrower than this many capitals (200 %, or a tall narrow window) the label
/// and the value go on one line and the track on the next, across the column.
const SLIDER_TWO_LINE_UNDER: f32 = 13.0;
const SLIDER_TWO_LINE_OVER_CAPS: f32 = 2.2;
/// The panel: its margins, as a share of the picture.
const PANEL: [f32; 4] = [0.08, 0.06, 0.84, 0.88];

const TEXT: [f64; 4] = [0.925, 0.91, 0.878, 1.0];
const DIM: [f64; 4] = [0.627, 0.62, 0.588, 1.0];
const HIGHLIGHT: [u8; 3] = [255, 214, 120];
const REFUSAL: [u8; 3] = [255, 150, 130];
const HOVER: [u8; 4] = [52, 56, 64, 220];
const WAITING: [u8; 4] = [90, 70, 30, 160];
/// The swatch of a palette: its friend's and its foe's colour beside its name, so a player
/// sees what a palette does before choosing it.
const SWATCH_ROLES: [Role; 2] = [Role::Friend, Role::Foe];

/// The menu laid out on a picture: every row a rectangle in pixels, and what a point on the
/// picture is (nothing, an element's row).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub size: [f32; 2],
    pub caps: f32,
    pub panel: Area,
    /// Where each column begins and how wide it is.
    pub columns: Vec<Area>,
    /// The elements drawn, column by column from the top, then the foot's buttons; each with
    /// the rows it draws. An element left out (a list that gave way, a block past the scroll)
    /// is not among them.
    pub elements: Vec<PlacedElement>,
    /// The refusal line (no height when none is shown).
    pub refusal: Area,
    /// The bindings list: how many rows it has, the first drawn, how many fit.
    pub list: ListWindow,
    /// The first column without a list, in blocks (a block starts at each heading): how many
    /// blocks it has, the first drawn, how many fit from the top. The menu's `scroll` moves
    /// them where they do not all fit.
    pub blocks: ListWindow,
    /// The most lines a bindings row's label takes at this size: as many as fit the room of
    /// its list, so one row never fills the column nor crosses into the foot. A longer label
    /// is cut on that line with an ellipsis ([`label_cut`]). 0 without a bindings list.
    pub label_lines: usize,
}

/// An element as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedElement {
    /// Its column, `None` for the foot's.
    pub column: Option<usize>,
    /// Its index among its column's items, or the foot's.
    pub index: usize,
    pub id: String,
    pub kind: ElementKind,
    /// Its heading's band, when it has one drawn.
    pub heading: Option<Area>,
    /// The rows drawn: the row's id, its rectangle and its index among the element's rows.
    pub rows: Vec<PlacedRow>,
}

/// A row as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedRow {
    pub id: String,
    pub area: Area,
    pub index: usize,
}

/// What a point of the picture is on the menu: an element (its place in
/// [`Placed::elements`]) and the row on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub element: usize,
    pub row: usize,
}

impl Placed {
    /// The element and the row a point of the picture is on, if any.
    pub fn hit(&self, at: [f32; 2]) -> Option<Hit> {
        if !self.panel.contains(at) {
            return None;
        }
        self.elements
            .iter()
            .enumerate()
            .find_map(|(element, placed)| {
                placed
                    .rows
                    .iter()
                    .enumerate()
                    .find(|(_, row)| row.area.contains(at))
                    .map(|(row, _)| Hit { element, row })
            })
    }

    /// The element with the id, when it is drawn.
    pub fn element(&self, id: &str) -> Option<&PlacedElement> {
        self.elements.iter().find(|e| e.id == id)
    }

    /// The first row with the id, when it is drawn.
    pub fn row(&self, id: &str) -> Option<&PlacedRow> {
        self.elements
            .iter()
            .find_map(|e| e.rows.iter().find(|r| r.id == id))
    }

    /// The element's rows, by the element's id.
    pub fn rows_of(&self, id: &str) -> &[PlacedRow] {
        self.element(id).map_or(&[], |e| e.rows.as_slice())
    }

    /// The volume, 0 to 1, that the point `at` of the picture sets on the slider of `bus`:
    /// `None` off its row or when the slider is not drawn. The window asks the menu for it as
    /// the pointer moves on the row.
    pub fn slider_volume(&self, bus: &str, at: [f32; 2]) -> Option<f64> {
        let placed = self
            .elements
            .iter()
            .find(|e| e.kind == ElementKind::Slider && e.id == bus)?;
        let area = &placed.rows.first()?.area;
        if !area.contains(at) {
            return None;
        }
        let (x0, x1) = slider_track(area, self.caps);
        let u = ((at[0] - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        Some(f64::from(if u.is_finite() { u } else { 0.0 }))
    }
}

/// Whether a slider in `area` is drawn on two lines: the label and the value on the first,
/// the track across the second (a column narrower than [`SLIDER_TWO_LINE_UNDER`] capitals).
pub fn two_line(area: &Area, caps: f32) -> bool {
    area.w < caps * SLIDER_TWO_LINE_UNDER
}

/// Where the knob of a slider in `area` travels: from `x0` (silence) to `x1` (full), after
/// its label at the left and before its value at the right, or across the column on its
/// second line ([`two_line`]).
pub fn slider_track(area: &Area, caps: f32) -> (f32, f32) {
    if two_line(area, caps) {
        (area.x + caps * 0.6, area.x + area.w - caps * 0.6)
    } else {
        (
            area.x + caps * SLIDER_LABEL,
            area.x + area.w - caps * SLIDER_VALUE,
        )
    }
}

/// The words of a bindings row's keys: what is bound (`W / S / PadLeftStickY`), the words for
/// "not bound" when nothing is, or the words for "press a key" while the menu waits for the
/// row's key (`waiting`).
pub fn keys_text(
    view: &MenuView,
    row: &gamecraft_project::menu::ElementRow,
    waiting: bool,
) -> String {
    if waiting {
        view.text("menu.press_key").to_string()
    } else if row.keys.is_empty() {
        view.text("menu.not_bound").to_string()
    } else {
        row.keys.join(" / ")
    }
}

/// A bindings row's label as it is drawn within `wrap_w` pixels: whole when it takes at most
/// `max_lines` lines ([`Placed::label_lines`]); else its longest start that does, with an
/// ellipsis. The start is sought between characters (a byte inside one never splits it), so
/// the search always moves and ends.
pub fn label_cut(
    measure: &dyn Measure,
    label: &str,
    caps: f32,
    wrap_w: f32,
    max_lines: usize,
) -> String {
    if measure.lines(label, caps, wrap_w) <= max_lines {
        return label.to_string();
    }
    let fits = |end: usize| {
        measure.lines(&format!("{}\u{2026}", &label[..end]), caps, wrap_w) <= max_lines
    };
    if fits(label.len()) {
        return label.to_string();
    }
    // Where each character starts, and the end: the candidates.
    let starts: Vec<usize> = label.char_indices().map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (0usize, starts.len());
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(starts.get(mid).copied().unwrap_or(label.len())) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let end = starts.get(lo).copied().unwrap_or(0);
    format!("{}\u{2026}", label[..end].trim_end())
}

/// Over how many lines a bindings row `w` pixels wide takes: one when its label and its keys
/// fit side by side (both measured, [`Measure`]); else the label's lines, wrapped in the row
/// (at most `max_lines`, see [`label_cut`]), and one more for the keys below them. A label
/// is never cut at the row's edge that way.
pub fn binding_lines(
    measure: &dyn Measure,
    view: &MenuView,
    row: &gamecraft_project::menu::ElementRow,
    waiting: bool,
    w: f32,
    caps: f32,
    max_lines: usize,
) -> usize {
    let inner = (w - caps * ROW_PAD * 2.0).max(0.0);
    let keys = keys_text(view, row, waiting);
    if measure.width(&row.text, caps) + caps * KEYS_GAP + measure.width(&keys, caps) <= inner {
        return 1;
    }
    measure.lines(
        &label_cut(measure, &row.text, caps, inner, max_lines),
        caps,
        inner,
    ) + 1
}

/// A bindings row's height: one row for a row on one line; else the label's lines at the
/// font's line height and a row for the keys.
pub fn binding_height(
    measure: &dyn Measure,
    view: &MenuView,
    row: &gamecraft_project::menu::ElementRow,
    waiting: bool,
    w: f32,
    caps: f32,
    max_lines: usize,
) -> f32 {
    let row_h = caps * ROW_OVER_CAPS;
    let lines = binding_lines(measure, view, row, waiting, w, caps, max_lines);
    if lines == 1 {
        row_h
    } else {
        (lines as f32 - 1.0) * measure.line_height(caps) + row_h
    }
}

/// The rows of a list drawn from the scroll `scroll` on within `budget` pixels: the first
/// drawn, how many, and their height. At least one row while there is one (the bindings never
/// go without a row); once the end is in view the rows before it fill the room upward, as a
/// list does, so the last page is full whatever the heights.
fn fit_rows(heights: &[f32], scroll: usize, budget: f32) -> (usize, usize, f32) {
    if heights.is_empty() {
        return (0, 0, 0.0);
    }
    let walk = |from: usize| -> (usize, f32) {
        let mut count = 0;
        let mut used = 0.0;
        for h in heights.get(from..).unwrap_or(&[]) {
            if count > 0 && used + h > budget {
                break;
            }
            used += h;
            count += 1;
        }
        (count, used)
    };
    let last = heights.len() - 1;
    let first = scroll.min(last);
    let (mut count, mut used) = walk(first);
    let first = scroll.min(heights.len() - count);
    if first != scroll.min(last) {
        let (again, again_used) = walk(first);
        count = again;
        used = again_used;
    }
    if first + count < heights.len() {
        return (first, count, used);
    }
    // The end is in view: back up while the rows before it fit the budget.
    let mut start = last;
    let mut filled = heights.get(last).copied().unwrap_or(0.0);
    while start > 0 {
        let Some(before) = heights.get(start - 1).copied() else {
            break;
        };
        if filled + before > budget {
            break;
        }
        start -= 1;
        filled += before;
    }
    (start, heights.len() - start, filled)
}

/// One frame of the menu: what it shows and where the pointer is on the picture, if it is.
#[derive(Clone)]
pub struct MenuFrame {
    pub view: Arc<MenuView>,
    pub pointer: Option<[f32; 2]>,
}

/// An item of a column as [`place`] lays it out: what it takes and what it keeps.
struct ItemBox<'a> {
    /// The item, and its place in the column.
    e: &'a Element,
    index: usize,
    /// The gap before it, in pixels.
    gap: f32,
    /// Its height without its rows (its heading, or its row).
    fixed: f32,
    /// Its list's least rows.
    min: usize,
    /// What the lists after it need at least.
    later_min: usize,
    /// Whether it gave way (a list with fewer rows than its least).
    dropped: bool,
    /// How many of its rows it keeps.
    count: usize,
    /// The height of each of its rows (a bindings row that wraps is taller than one row).
    heights: Vec<f32>,
    /// The first of its rows it draws, for a list that scrolls (the bindings).
    first: usize,
}

/// Lays the menu out on a picture of `size` pixels: the panel ([`PANEL`]), and under its
/// title the screen's columns with the widths the screen gives, over a foot with the
/// refusal line (across the panel, when the screen shows it and there is a refusal) and the
/// foot's buttons (at the bottom of the last column, the last at the bottom). A list longer
/// than its place starts at the menu's `scroll`. Every row is one [`ROW_OVER_CAPS`] tall
/// over the capitals, which grow with the text size of `theme`; a column's lists share the
/// rows its other items leave above the foot (see the module); nothing crosses into the
/// foot. A column without a list whose items do not all fit moves by blocks with the menu's
/// `scroll`: from the top while it is 0, else the first block from which all the rest fit,
/// so its last block is reached at every size. The bindings rows are measured with `measure`
/// ([`Measure`]): a row whose label and keys do not fit on one line takes the label over more
/// lines and the keys below them.
pub fn place(view: &MenuView, size: [f32; 2], theme: &Theme, measure: &dyn Measure) -> Placed {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return Placed {
            size,
            caps: 0.0,
            panel: Area::default(),
            columns: Vec::new(),
            elements: Vec::new(),
            refusal: Area::default(),
            list: ListWindow {
                first: 0,
                total: 0,
                fits: 0,
            },
            blocks: ListWindow {
                first: 0,
                total: 0,
                fits: 0,
            },
            label_lines: 0,
        };
    }
    let caps = CAPS * theme.ui_scale.max(0.5) * size[1];
    let row_h = caps * ROW_OVER_CAPS;
    let heading_h = caps * HEADING_CAPS;
    let panel = Area {
        x: PANEL[0] * size[0],
        y: PANEL[1] * size[1],
        w: PANEL[2] * size[0],
        h: PANEL[3] * size[1],
    };
    let inset = caps * 0.8;
    let [px, py, pw, ph] = [panel.x, panel.y, panel.w, panel.h];
    let n = view.columns.len();
    let widths: Vec<f64> = if view.widths.len() == n {
        view.widths.clone()
    } else {
        vec![1.0 / n.max(1) as f64; n]
    };
    let mut from = 0.0;
    let mut columns: Vec<Area> = widths
        .iter()
        .map(|share| {
            let area = Area {
                x: px + pw * from as f32 + inset * 0.5,
                y: py,
                w: (pw * *share as f32 - inset).max(0.0),
                h: ph,
            };
            from += share;
            area
        })
        .collect();
    if columns.is_empty() {
        columns.push(Area {
            x: px + inset * 0.5,
            w: pw - inset,
            y: py,
            h: ph,
        });
    }
    let last = columns.last().copied().unwrap_or_default();
    let row = |column: Area, top: f32, h: f32| Area {
        x: column.x,
        y: top,
        w: column.w,
        h,
    };
    // The foot: the buttons at the bottom of the last column, the last at the bottom; the
    // refusal line across the panel over them (no height when none is shown).
    let foot_row = |i: usize| Area {
        x: last.x,
        w: last.w,
        y: py + ph
            - row_h
            - caps * BOTTOM_MARGIN
            - (view.foot.len().saturating_sub(1).saturating_sub(i)) as f32
                * (row_h + caps * FOOT_GAP),
        h: row_h,
    };
    let bottom = if view.foot.is_empty() {
        py + ph - caps * BOTTOM_MARGIN
    } else {
        foot_row(0).y
    };
    let across = Area {
        x: px + inset * 0.5,
        w: pw - inset,
        y: py,
        h: ph,
    };
    let refusal_shown = view.refusal.is_some() && view.foot_refusal;
    let refusal = if refusal_shown {
        Area {
            y: bottom - caps * FOOT_GAP - row_h,
            h: row_h,
            ..across
        }
    } else {
        Area {
            y: bottom,
            h: 0.0,
            ..across
        }
    };
    let foot_top = (if refusal_shown { refusal.y } else { bottom }) - caps * BOTTOM_MARGIN;
    let lists_top = py + caps * TITLE_BAND;
    let avail = foot_top - lists_top;
    // The rows the column has left above the foot, less the heights of its other items.
    let room = |fixed: f32| (((avail - fixed) / row_h) + 0.001).floor().max(0.0) as usize;

    let mut elements = Vec::new();
    let mut list = ListWindow {
        first: 0,
        total: 0,
        fits: 0,
    };
    let mut blocks = ListWindow {
        first: 0,
        total: 0,
        fits: 0,
    };
    let mut label_lines = 0usize;
    for (c, (col, elems)) in columns.iter().zip(view.columns.iter()).enumerate() {
        if elems.is_empty() {
            continue;
        }
        let col = *col;
        let slider_h = caps
            * if two_line(&col, caps) {
                SLIDER_TWO_LINE_OVER_CAPS
            } else {
                SLIDER_ROW_OVER_CAPS
            };
        let height_of = |e: &Element| {
            if e.kind == ElementKind::Slider {
                slider_h
            } else {
                row_h
            }
        };
        // Each item with what the layout needs of it: the gap before it (its own `space`,
        // else the layout's before a heading; none before the first), what it takes without
        // its rows, its list's least rows, those of the lists after it, and what it keeps.
        let mut items: Vec<ItemBox> = Vec::new();
        for (i, e) in elems.iter().enumerate() {
            items.push(ItemBox {
                e,
                index: i,
                gap: if i == 0 {
                    0.0
                } else {
                    caps * e.space.unwrap_or(if e.heading.is_some() {
                        HEADING_GAP as f64
                    } else {
                        0.0
                    }) as f32
                },
                fixed: if e.heading.is_some() { heading_h } else { 0.0 }
                    + if e.is_list() {
                        0.0
                    } else {
                        height_of(e) * e.rows.len().max(1) as f32
                    },
                min: e.min_rows.min(e.rows.len().max(1)),
                later_min: 0,
                dropped: false,
                count: 0,
                // A bindings row's height follows from the room of its list (how many
                // lines its label may take), known further down: one row until then.
                heights: if e.kind == ElementKind::Bindings {
                    vec![row_h; e.rows.len()]
                } else {
                    vec![height_of(e); e.rows.len()]
                },
                first: 0,
            });
        }
        // Draws the item at `y` (after its gap when `gap`) with `count` of its rows (all of
        // them when it is no list), down the column.
        let draw = |it: &ItemBox, y: &mut f32, count: usize, gap: bool| -> PlacedElement {
            if gap {
                *y += it.gap;
            }
            let e = it.e;
            let heading = e.heading.as_ref().map(|_| {
                let area = row(col, *y, heading_h);
                *y += heading_h;
                area
            });
            let shown: Vec<usize> = match e.kind {
                ElementKind::Bindings => (it.first..(it.first + count).min(e.rows.len())).collect(),
                _ if e.is_list() => rows_shown(&e.rows, count),
                _ => (0..e.rows.len()).collect(),
            };
            let mut rows = Vec::new();
            for index in shown {
                let Some(source) = e.rows.get(index) else {
                    continue;
                };
                let h = it
                    .heights
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| height_of(e));
                let area = row(col, *y, h);
                *y += h;
                rows.push(PlacedRow {
                    id: source.id.clone(),
                    area,
                    index,
                });
            }
            PlacedElement {
                column: Some(c),
                index: it.index,
                id: e.id.clone(),
                kind: e.kind,
                heading,
                rows,
            }
        };
        if !items.iter().any(|it| it.e.is_list()) {
            // A column of items without lists. Its blocks start at the first item and at each
            // item with a heading; where they do not all fit the menu's scroll moves them.
            let mut boxes: Vec<(f32, Vec<&ItemBox>)> = Vec::new();
            for it in &items {
                if it.e.heading.is_some() || boxes.is_empty() {
                    boxes.push((0.0, Vec::new()));
                }
                if let Some(height_members) = boxes.last_mut() {
                    height_members.0 += it.fixed
                        + if height_members.1.is_empty() {
                            0.0
                        } else {
                            it.gap
                        };
                    height_members.1.push(it);
                }
            }
            let total = boxes.len();
            // The blocks from `from` to the last, the gaps between them included.
            let fits_from = |from: usize| -> bool {
                let mut height = 0.0;
                for (n, (height_members, _)) in boxes.iter().enumerate().skip(from) {
                    if n > from {
                        height += boxes
                            .get(n)
                            .and_then(|b| b.1.first())
                            .map_or(0.0, |it| it.gap);
                    }
                    height += height_members;
                }
                height <= avail + 0.01
            };
            let over = items.iter().map(|it| it.gap + it.fixed).sum::<f32>() > avail + 0.01;
            let first = if !over || view.scroll == 0 {
                0
            } else {
                let from = (view.scroll as usize).min(total - 1);
                (from..total)
                    .chain((0..from).rev())
                    .find(|&j| fits_from(j))
                    .unwrap_or(total - 1)
            };
            // How many blocks fit from the top: past that the scroll moves the column (its
            // last block is reached with one notch, whatever the scroll then is).
            let mut fits_top = 0;
            let mut used = 0.0;
            for (n, (height_members, _)) in boxes.iter().enumerate() {
                let gap = if n == 0 {
                    0.0
                } else {
                    boxes
                        .get(n)
                        .and_then(|b| b.1.first())
                        .map_or(0.0, |it| it.gap)
                };
                if used + gap + height_members > avail + 0.01 {
                    break;
                }
                used += gap + height_members;
                fits_top += 1;
            }
            if blocks.total == 0 {
                blocks = ListWindow {
                    first,
                    total,
                    fits: fits_top,
                };
            }
            let mut y = lists_top;
            for (n, (height_members, members)) in boxes.iter().enumerate().skip(first) {
                let gap = if n == first {
                    0.0
                } else {
                    members.first().map_or(0.0, |it| it.gap)
                };
                if y + gap + height_members > foot_top + 0.01 {
                    break;
                }
                y += gap;
                for it in members {
                    elements.push(draw(it, &mut y, 0, false));
                }
            }
            continue;
        }

        // A column with lists: the items without rows take their height first; a list that
        // would get fewer rows than its `min_rows` gives way (with its heading), and the rows
        // it would have taken go to the lists after it.
        let fixed_all: f32 = items.iter().map(|it| it.gap + it.fixed).sum();
        // What the lists after each one need at least: with all the lists, then with those
        // kept only.
        let set_later = |items: &mut [ItemBox]| {
            let mut later = 0usize;
            for it in items.iter_mut().rev() {
                it.later_min = later;
                if it.e.is_list() && !it.dropped {
                    later = later.saturating_add(it.min);
                }
            }
        };
        set_later(&mut items);
        let mut left = room(fixed_all);
        for it in &mut items {
            let e = it.e;
            if !e.is_list() {
                continue;
            }
            if e.rows.is_empty()
                || (left.saturating_sub(it.later_min) < it.min && e.kind != ElementKind::Bindings)
            {
                it.dropped = true;
            } else {
                left = left.saturating_sub(it.min);
            }
        }
        let fixed_kept: f32 = items
            .iter()
            .filter(|it| !it.dropped)
            .map(|it| it.gap + it.fixed)
            .sum();
        set_later(&mut items);
        let mut left = room(fixed_kept);
        for it in &mut items {
            let e = it.e;
            if it.dropped || !e.is_list() {
                continue;
            }
            let want = e
                .rows
                .len()
                .min(e.max_rows)
                .min(left.saturating_sub(it.later_min));
            if e.kind == ElementKind::Bindings {
                // The bindings fill the column by height (a row that wraps takes more than a
                // row's room), from the menu's scroll; with rows, they never go without one.
                // A label takes as many lines as fit the list's room, whole rows counted from
                // the keys' row: so the tallest row never crosses into the foot.
                let budget = left.saturating_sub(it.later_min) as f32 * row_h;
                let max_lines =
                    (((budget - row_h) / measure.line_height(caps)).floor() as usize + 1).max(1);
                label_lines = max_lines;
                for (i, row) in e.rows.iter().enumerate() {
                    let height = binding_height(
                        measure,
                        view,
                        row,
                        view.rebinding.as_deref() == Some(row.id.as_str()),
                        col.w,
                        caps,
                        max_lines,
                    );
                    if let Some(h) = it.heights.get_mut(i) {
                        *h = height;
                    }
                }
                let (first, count, used) =
                    fit_rows(&it.heights, view.scroll as usize, budget.max(row_h));
                it.first = first;
                it.count = count.max(usize::from(!e.rows.is_empty()));
                let used = used.max(row_h * it.count as f32);
                left = left.saturating_sub((used / row_h).ceil() as usize);
            } else {
                it.count = want;
                left = left.saturating_sub(it.count);
            }
        }
        let mut y = lists_top;
        let mut first_drawn = true;
        for it in &items {
            if it.dropped {
                continue;
            }
            let drawn = draw(it, &mut y, it.count, !first_drawn);
            first_drawn = false;
            if it.e.kind == ElementKind::Bindings && list.total == 0 {
                list = ListWindow {
                    first: drawn.rows.first().map_or(0, |r| r.index),
                    total: it.e.rows.len(),
                    fits: drawn.rows.len(),
                };
            }
            elements.push(drawn);
        }
    }
    for (i, e) in view.foot.iter().enumerate() {
        elements.push(PlacedElement {
            column: None,
            index: i,
            id: e.id.clone(),
            kind: e.kind,
            heading: None,
            rows: vec![PlacedRow {
                id: e.id.clone(),
                area: foot_row(i),
                index: 0,
            }],
        });
    }
    Placed {
        size,
        caps,
        panel,
        columns,
        elements,
        refusal,
        list,
        blocks,
        label_lines,
    }
}

/// Whether the pointer is on a rectangle.
fn hovered(pointer: Option<[f32; 2]>, area: &Area) -> bool {
    pointer.is_some_and(|at| area.contains(at))
}

/// An sRGB colour with its alpha, as egui takes it.
fn rgba([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// An sRGB colour with its alpha (0 to 1) as egui takes it.
fn color32([r, g, b, a]: [f64; 4]) -> Color32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), byte(a))
}

/// A slider of the player's volumes: its label at the left, the track with the knob where the
/// volume is, the volume as a percentage at the right; on two lines where the column is
/// narrow ([`two_line`]): the words above, the track across below.
fn slider(
    painter: &egui::Painter,
    area: &Area,
    label: &str,
    volume: f64,
    caps: f32,
    inks: (Color32, Color32, Color32),
) {
    let (text, dim, highlight) = inks;
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let (x0, x1) = slider_track(area, caps);
    let percent = format!("{}%", (f64::from(volume) * 100.0).round() as u32);
    // The line the track is on, and the one the words are on.
    let (words_y, track_y, words_right) = if two_line(area, caps) {
        (
            area.y + caps * 0.6,
            area.y + caps * 1.6,
            area.x + area.w - caps * 0.3,
        )
    } else {
        (
            area.centre()[1],
            area.centre()[1],
            area.x + area.w - caps * 0.3,
        )
    };
    text_at(
        painter,
        label,
        (area.x + caps * 0.6, words_y),
        caps * 0.85,
        text,
        if two_line(area, caps) {
            area.w - caps * 3.2
        } else {
            caps * (SLIDER_LABEL - 0.7)
        },
    );
    text_right(painter, &percent, (words_right, words_y), caps * 0.8, dim);
    let thickness = caps * 0.14;
    let track = |from: f32, to: f32, color: Color32| {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(from, track_y - thickness),
                egui::pos2(to, track_y + thickness),
            ),
            thickness,
            color,
        );
    };
    track(x0, x1, dim.gamma_multiply(0.5));
    let knob = x0 + (x1 - x0) * volume;
    if volume > 0.0 {
        track(x0, knob, highlight);
    }
    painter.circle(
        egui::pos2(knob, track_y),
        caps * 0.38,
        highlight,
        egui::Stroke::new(1.0, highlight.gamma_multiply(0.7)),
    );
}

/// Draws the menu on the picture: the rest of the picture dimmed, the panel and its rows.
pub fn paint(painter: &egui::Painter, frame: &MenuFrame, size: [f32; 2], theme: &Theme) {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return;
    }
    let view = &frame.view;
    let placed = place(view, size, theme, painter);
    let caps = placed.caps;
    let row_h = caps * ROW_OVER_CAPS;
    let text = color32(theme.chrome(Chrome::Text, TEXT));
    let dim = color32(theme.chrome(Chrome::Dim, DIM));
    let highlight = Color32::from_rgb(HIGHLIGHT[0], HIGHLIGHT[1], HIGHLIGHT[2]);
    let round = caps * 0.35;
    let edge = egui::Stroke::new(1.0, dim.gamma_multiply(0.6));
    painter.rect_filled(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1])),
        0.0,
        Color32::from_black_alpha(90),
    );
    painter.rect_filled(placed.panel.rect(), round, color32(theme.panel()));
    painter.rect_stroke(placed.panel.rect(), round, edge, egui::StrokeKind::Inside);
    let left = placed.panel.x + caps * 0.8;
    // The title.
    text_at(
        painter,
        &view.title,
        (left, placed.panel.y + row_h * 0.85),
        caps * 1.5,
        text,
        placed.panel.w,
    );
    // A row that takes a click: lit while the pointer is on it, and while it waits for a key.
    let button = |label: &str, area: &Area, waiting: bool, ink: Color32| {
        if hovered(frame.pointer, area) {
            painter.rect_filled(area.rect(), round, rgba(HOVER));
        }
        if waiting {
            painter.rect_filled(area.rect(), round, rgba(WAITING));
        }
        painter.rect_stroke(
            area.rect(),
            round,
            egui::Stroke::new(1.0, dim.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        if !label.is_empty() {
            text_at(
                painter,
                label,
                (area.x + caps * 0.6, area.centre()[1]),
                caps,
                ink,
                area.w,
            );
        }
    };
    // A heading's words are the middle of its band; a note ("1-14 of 66") ends the band at
    // the right, and the heading keeps clear of it. Both are small, so that at every text
    // size up to 150 % the words of the longest heading and its note fit side by side.
    let heading = |label: &str, column: &Area, top: f32, note: &str| {
        let mid = top + caps * HEADING_CAPS * 0.5;
        let note_w = if note.is_empty() {
            0.0
        } else {
            text_right(
                painter,
                note,
                (column.x + column.w, mid),
                caps * HEADING_NOTE,
                dim,
            )
        };
        text_at(
            painter,
            label,
            (column.x, mid),
            caps * HEADING_NOTE,
            dim,
            column.w - note_w - caps * 0.5,
        );
    };
    // A chosen row: a lit dot before its words, the words in the highlight.
    let chosen_row = |area: &Area, chosen: bool, label: &str| {
        if hovered(frame.pointer, area) {
            painter.rect_filled(area.rect(), round, rgba(HOVER));
        }
        let centre = [area.x + caps * 0.7, area.centre()[1]];
        painter.circle(
            egui::pos2(centre[0], centre[1]),
            caps * 0.3,
            if chosen {
                highlight
            } else {
                Color32::TRANSPARENT
            },
            egui::Stroke::new(1.0, if chosen { highlight } else { dim }),
        );
        text_at(
            painter,
            label,
            (area.x + caps * 1.6, area.centre()[1]),
            caps,
            if chosen { highlight } else { text },
            area.w - caps * 1.6,
        );
    };
    // The bindings list's note beside its heading: how many of its rows are drawn.
    let note = if placed.list.total == 0 {
        view.text("menu.no_controls").to_string()
    } else {
        view.text_with(
            "menu.showing",
            "first",
            &(placed.list.first + 1).to_string(),
        )
        .replace(
            "{last}",
            &(placed.list.first + placed.list.fits)
                .min(placed.list.total)
                .to_string(),
        )
        .replace("{total}", &placed.list.total.to_string())
    };
    let settings = &view.settings;
    for placed_element in &placed.elements {
        let Some(element) = view.element(&placed_element.id) else {
            continue;
        };
        let column = placed_element.column.map_or(&placed.panel, |c| {
            placed.columns.get(c).unwrap_or(&placed.panel)
        });
        if let (Some(words), Some(area)) = (&element.heading, &placed_element.heading) {
            let note = if element.kind == ElementKind::Bindings {
                note.as_str()
            } else {
                ""
            };
            heading(words, column, area.y, note);
        }
        let row_text = |placed_row: &PlacedRow| -> String {
            element
                .rows
                .get(placed_row.index)
                .map_or_else(String::new, |r| r.text.clone())
        };
        match element.kind {
            ElementKind::Button => {
                if let Some(area) = placed_element.rows.first().map(|r| &r.area) {
                    button(&element.text, area, false, text);
                }
            }
            ElementKind::Text => {
                if let Some(placed_row) = placed_element.rows.first()
                    && !element.text.is_empty()
                {
                    text_at(
                        painter,
                        &element.text,
                        (placed_row.area.x + caps * 0.6, placed_row.area.centre()[1]),
                        caps,
                        dim,
                        placed_row.area.w - caps * 0.6,
                    );
                }
            }
            ElementKind::Choice if element.is_list() => {
                for (placed_row, element_row) in placed_element.rows.iter().zip(
                    element
                        .rows
                        .iter()
                        .skip(placed_element.rows.first().map_or(0, |r| r.index)),
                ) {
                    chosen_row(&placed_row.area, element_row.chosen, &element_row.text);
                }
            }
            ElementKind::Choice => {
                // A one-row setting: its value on a button a click steps on.
                let Some(placed_row) = placed_element.rows.first() else {
                    continue;
                };
                let area = &placed_row.area;
                if element.setting == Some(Setting::Palette) {
                    // The palette, with a swatch of what it makes of friend and foe.
                    let palette = Palette::parse(&settings.palette).unwrap_or_default();
                    let colors = palette.colors();
                    let swatch = caps * 0.5;
                    let mut x = area.x + caps * 0.5;
                    for role in SWATCH_ROLES {
                        let [r, g, b, _] = colors.role(role, 1.0);
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(x, area.centre()[1] - swatch * 0.5),
                                egui::vec2(swatch, swatch),
                            ),
                            swatch * 0.2,
                            color32([r, g, b, 1.0]),
                        );
                        x += swatch * 1.1;
                    }
                    button(
                        &row_text(placed_row),
                        &Area {
                            x: area.x + swatch * 2.6,
                            w: area.w - swatch * 2.6,
                            ..*area
                        },
                        false,
                        text,
                    );
                } else {
                    button(&row_text(placed_row), area, false, text);
                }
            }
            ElementKind::Slider => {
                if let Some(placed_row) = placed_element.rows.first() {
                    slider(
                        painter,
                        &placed_row.area,
                        &element.text,
                        element.value.unwrap_or(1.0),
                        caps,
                        (text, dim, highlight),
                    );
                }
            }
            ElementKind::Bindings => {
                // The controls, as far as the list is scrolled; the action whose key is being
                // pressed waits in its row. A row on one line: its label at the left, its keys
                // at the right (a longer list is cut, and never runs over its label: the
                // layout measured both). A row whose label and keys do not fit side by side:
                // the label wrapped from the top of the row, the keys on the line below.
                let pad = caps * ROW_PAD;
                for placed_row in &placed_element.rows {
                    let Some(element_row) = element.rows.get(placed_row.index) else {
                        continue;
                    };
                    let area = &placed_row.area;
                    let waiting = view.rebinding.as_deref() == Some(element_row.id.as_str());
                    button("", area, waiting, text);
                    let keys = keys_text(view, element_row, waiting);
                    let inner = area.w - pad * 2.0;
                    let lines = binding_lines(
                        painter,
                        view,
                        element_row,
                        waiting,
                        area.w,
                        caps,
                        placed.label_lines,
                    );
                    if lines == 1 {
                        let mid = area.centre()[1];
                        let keys_w = text_right_cut(
                            painter,
                            &keys,
                            (area.x + area.w - pad, mid),
                            caps,
                            if waiting { highlight } else { dim },
                            inner,
                        );
                        text_at(
                            painter,
                            &element_row.text,
                            (area.x + pad, mid),
                            caps,
                            text,
                            inner - keys_w - caps * KEYS_GAP,
                        );
                    } else {
                        text_wrapped(
                            painter,
                            &label_cut(painter, &element_row.text, caps, inner, placed.label_lines),
                            (area.x + pad, area.y),
                            caps,
                            text,
                            inner,
                        );
                        let mid = area.y + area.h - row_h * 0.5;
                        text_right_cut(
                            painter,
                            &keys,
                            (area.x + area.w - pad, mid),
                            caps,
                            if waiting { highlight } else { dim },
                            inner,
                        );
                    }
                }
            }
        }
    }
    // The refusal, in its own words, cut to the line.
    if let Some(refusal) = &view.refusal
        && placed.refusal.h > 0.0
    {
        text_sentence(
            painter,
            refusal,
            (placed.refusal.x, placed.refusal.centre()[1]),
            caps * 0.85,
            Color32::from_rgb(REFUSAL[0], REFUSAL[1], REFUSAL[2]),
            placed.refusal.w,
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use gamecraft_project::menu::Menu;
    use gamecraft_project::menu::{ActionRow, Catalog, MixRow, ProfileRow, SettingsView, Values};
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    /// The renderer's fonts, as a window measures with them without a painter.
    fn measure() -> EguiMeasure {
        EguiMeasure::default()
    }

    /// The engine's words of a language.
    fn words(lang: &str) -> gamecraft_project::locale::Table {
        gamecraft_project::locale::Catalog::engine()
            .table(lang)
            .unwrap_or_default()
    }

    /// What a session hands the built-in pause menu: seven profiles, thirty actions, the
    /// four buses, the Dutch language chosen, a refusal shown and the list scrolled 2.
    fn values() -> Values {
        Values {
            profiles: (0..7)
                .map(|i| ProfileRow {
                    id: format!("p{i}"),
                    name: format!("Profile {i}"),
                    pack: None,
                })
                .collect(),
            current: "p1".into(),
            default: None,
            settings: SettingsView {
                lang: Some("nl-BE".into()),
                lang_in_use: "nl-BE".into(),
                languages: vec!["de".into(), "en".into(), "fr".into(), "nl-BE".into()],
                ui_scale: 1.0,
                ui_scale_choices: vec![1.0],
                palette: "default".into(),
                palettes: Palette::ALL.iter().map(|p| p.name().to_string()).collect(),
                reduce_motion: false,
            },
            mixer: gamecraft_project::menu::MIXER
                .iter()
                .enumerate()
                .map(|(i, (bus, _))| MixRow {
                    bus: (*bus).into(),
                    label: words("en")
                        .get(&format!("menu.volume.{bus}"))
                        .cloned()
                        .unwrap_or_default(),
                    volume: 0.25 * i as f64,
                })
                .collect(),
            volumes: Default::default(),
            words: words("en"),
            rebinding: None,
            refusal: Some("refused".into()),
            scroll: 2,
            quit: false,
            restart: false,
            vars: BTreeMap::new(),
        }
    }

    fn actions() -> Vec<ActionRow> {
        (0..30)
            .map(|i| ActionRow {
                id: format!("a{i}"),
                label: format!("Action {i}"),
                label_key: None,
                group: "g".into(),
                keys: vec!["F".into()],
            })
            .collect()
    }

    /// The built-in pause menu's view, as the engine works it out.
    fn pause(values: &Values) -> MenuView {
        let catalog = Catalog::engine();
        let menu = &catalog.get("pause").unwrap().menu;
        let texts = &gamecraft_project::locale::Catalog::engine();
        let mut view = menu.view(
            menu.screen(None).unwrap(),
            values,
            Some(&actions()),
            &(texts, "en".to_string()),
        );
        view.texts = words("en");
        view
    }

    fn view() -> MenuView {
        pause(&values())
    }

    fn centre(a: &Area) -> [f32; 2] {
        [a.x + a.w * 0.5, a.y + a.h * 0.5]
    }

    /// The hit's element and row ids.
    fn ids(placed: &Placed, at: [f32; 2]) -> Option<(&str, &str)> {
        let hit = placed.hit(at)?;
        let element = &placed.elements[hit.element];
        Some((element.id.as_str(), element.rows[hit.row].id.as_str()))
    }

    #[test]
    fn every_row_is_hit_and_the_columns_stay_inside_the_panel() {
        let mut view = view();
        for size in [[1280.0, 720.0], [640.0, 360.0], [1920.0, 1080.0]] {
            for (theme, profiles, languages, settings_drawn) in [
                (Theme::default(), 5, 5, 4),
                // At 150 % the lists have four rows for the profiles where the old count of
                // reserved rows gave three: the room is counted in true heights.
                (Theme::new(Palette::Default, 1.5), 4, 2, 4),
                // At 200 % the scroll is 2: the settings column shows the block the scroll
                // reaches, the volumes on two lines (all four do not fit).
                (Theme::new(Palette::Default, 2.0), 0, 3, 1),
            ] {
                let placed = place(&view, size, &theme, &measure());
                let shown = |id: &str| placed.rows_of(id).len();
                assert_eq!(shown("hud_profile"), profiles, "{size:?} {theme:?}");
                assert_eq!(shown("language"), languages, "{size:?} {theme:?}");
                assert!(placed.list.fits >= 2, "{size:?} {:?}", placed.list);
                assert_eq!(
                    ids(&placed, centre(&placed.row("resume").unwrap().area)),
                    Some(("resume", "resume"))
                );
                assert_eq!(
                    ids(&placed, centre(&placed.row("quit").unwrap().area)),
                    Some(("quit", "quit"))
                );
                for element in &placed.elements {
                    for row in &element.rows {
                        assert!(
                            row.area.x >= placed.panel.x
                                && row.area.x + row.area.w
                                    <= placed.panel.x + placed.panel.w + 0.01
                                && row.area.y >= placed.panel.y
                                && row.area.y + row.area.h
                                    <= placed.panel.y + placed.panel.h + 0.01,
                            "{size:?} {:?} {:?}",
                            element.id,
                            row.area
                        );
                    }
                }
                // The first profile row is the first profile; the system's language is first,
                // then the chosen one when it would fall off.
                if let Some(first) = placed.element("hud_profile").and_then(|e| e.rows.first()) {
                    assert_eq!(
                        ids(&placed, centre(&first.area)),
                        Some(("hud_profile", "p0"))
                    );
                }
                let first = placed.element("language").unwrap().rows.first().unwrap();
                assert_eq!(
                    ids(&placed, centre(&first.area)),
                    Some(("language", "system"))
                );
                let tags: Vec<&str> = placed
                    .element("language")
                    .unwrap()
                    .rows
                    .iter()
                    .map(|r| r.id.as_str())
                    .collect();
                assert!(tags.contains(&"nl-BE"), "{tags:?}");
                // The settings column: one element per setting and the four sliders.
                let drawn: Vec<&str> = placed
                    .elements
                    .iter()
                    .filter(|e| e.column == Some(1))
                    .map(|e| e.id.as_str())
                    .collect();
                // Four blocks drawn is seven elements (the volumes are one block, four
                // sliders); one block drawn is the volumes alone.
                let expect = if settings_drawn == 4 {
                    7
                } else {
                    settings_drawn + 3
                };
                assert_eq!(drawn.len(), expect, "{size:?} {theme:?} {drawn:?}");
                assert_eq!(
                    placed.blocks.total, 4,
                    "the settings column has four blocks"
                );
                if settings_drawn == 4 {
                    assert_eq!(
                        drawn,
                        [
                            "text_size",
                            "palette",
                            "reduce_motion",
                            "master",
                            "music",
                            "effects",
                            "ui"
                        ],
                        "{drawn:?}"
                    );
                } else {
                    assert_eq!(drawn, ["master", "music", "effects", "ui"], "{drawn:?}");
                }
                for id in ["text_size", "palette", "reduce_motion", "master"] {
                    if let Some(element) = placed.element(id) {
                        let expect = match id {
                            "master" => ("master", "master"),
                            other => (other, other),
                        };
                        assert_eq!(ids(&placed, centre(&element.rows[0].area)), Some(expect));
                    }
                }
                for (bus, area) in placed
                    .element("master")
                    .map(|e| {
                        e.rows
                            .iter()
                            .map(|r| ("master".to_string(), r.area))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .chain(
                        placed
                            .element("music")
                            .map(|e| {
                                e.rows
                                    .iter()
                                    .map(|r| ("music".to_string(), r.area))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default(),
                    )
                    .chain(
                        placed
                            .element("effects")
                            .map(|e| {
                                e.rows
                                    .iter()
                                    .map(|r| ("effects".to_string(), r.area))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default(),
                    )
                    .chain(
                        placed
                            .element("ui")
                            .map(|e| {
                                e.rows
                                    .iter()
                                    .map(|r| ("ui".to_string(), r.area))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default(),
                    )
                {
                    let (x0, x1) = slider_track(&area, placed.caps);
                    let mid = area.centre()[1];
                    assert_eq!(placed.slider_volume(&bus, [x0, mid]), Some(0.0));
                    assert_eq!(
                        placed.slider_volume(&bus, [x1, mid]),
                        Some(1.0),
                        "{size:?} {theme:?} {bus} {area:?} {x0} {x1} {mid}"
                    );
                    let half = placed.slider_volume(&bus, [(x0 + x1) * 0.5, mid]).unwrap();
                    assert!((half - 0.5).abs() < 0.01, "{half}");
                    assert_eq!(
                        ids(&placed, [(x0 + x1) * 0.5, mid]),
                        Some((bus.as_str(), bus.as_str()))
                    );
                }
                assert_eq!(placed.slider_volume("nope", [0.0, 0.0]), None);
                let master = placed.row("master").unwrap();
                assert_eq!(
                    placed.slider_volume("master", [0.0, 0.0]),
                    None,
                    "off the slider"
                );
                let _ = master;
                // Nothing of the columns crosses into the foot: the last rows end above it.
                let foot = placed.refusal.y.min(placed.row("quit").unwrap().area.y);
                for element in &placed.elements {
                    for row in &element.rows {
                        if element.column.is_some() {
                            assert!(
                                row.area.y + row.area.h <= foot + 0.01,
                                "{size:?} {theme:?} {:?}",
                                row.area
                            );
                        }
                    }
                }
                // The first block starts level with Resume; a heading's band after it lies
                // between the row above and the row below it.
                let mut below = placed.row("resume").unwrap().area.y;
                for element in placed.elements.iter().filter(|e| e.column == Some(1)) {
                    if let Some(heading) = &element.heading {
                        assert!(heading.y >= below - 0.01, "{size:?} {theme:?} {element:?}");
                    }
                    below = element.rows.last().map_or(below, |r| r.area.y + r.area.h);
                }
                let controls = placed.element("controls").unwrap();
                assert_eq!(
                    ids(&placed, centre(&controls.rows[0].area)),
                    Some(("controls", "a2")),
                    "the list starts at the scroll"
                );
                assert_eq!(placed.hit([0.0, 0.0]), None, "outside the panel");
                // The columns do not overlap: the left ends before the middle begins, the
                // middle before the right.
                let [_, middle, right] = [placed.columns[0], placed.columns[1], placed.columns[2]];
                let resume = placed.row("resume").unwrap().area;
                let quit = placed.row("quit").unwrap().area;
                assert!(resume.x + resume.w <= middle.x + 0.01);
                assert!(middle.x + middle.w <= right.x + 0.01);
                assert!(resume.x + resume.w <= quit.x + 0.01);
                // The refusal line sits just over Quit (it may touch its top edge), under the list.
                let refusal = placed.refusal;
                assert!(refusal.y + refusal.h <= quit.y + resume.h * 0.06);
                if let Some(last) = controls.rows.last() {
                    assert!(
                        last.area.y + last.area.h <= refusal.y + 0.01,
                        "{size:?} {:?}",
                        last.area
                    );
                }
            }
        }
        // At 200 % without a scroll the three settings show and the volumes do not; one notch
        // of the wheel brings the volumes alone, each on two lines.
        view.scroll = 0;
        let big = Theme::new(Palette::Default, 2.0);
        let placed = place(&view, [1280.0, 720.0], &big, &measure());
        let ids_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(1))
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids_drawn, ["text_size", "palette", "reduce_motion"]);
        assert!(placed.element("master").is_none());
        assert_eq!(placed.blocks.first, 0, "from the top while the scroll is 0");
        assert_eq!(placed.blocks.fits, 3);
        view.scroll = 1;
        let placed = place(&view, [1280.0, 720.0], &big, &measure());
        let ids_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(1))
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(
            ids_drawn,
            ["master", "music", "effects", "ui"],
            "the last block is reached"
        );
        assert_eq!(placed.blocks.first, 3);
        for bus in ["master", "music", "effects", "ui"] {
            for row in placed.rows_of(bus) {
                assert!(two_line(&row.area, placed.caps), "{:?}", row.area);
                assert!((row.area.h - placed.caps * SLIDER_TWO_LINE_OVER_CAPS).abs() < 0.01);
            }
        }
        // At every size up to 150 % the wheel leaves the settings column alone.
        view.scroll = 40;
        for scale in [0.75, 1.0, 1.25, 1.5] {
            let placed = place(
                &view,
                [1280.0, 720.0],
                &Theme::new(Palette::Default, scale),
                &measure(),
            );
            assert_eq!(
                placed
                    .elements
                    .iter()
                    .filter(|e| e.column == Some(1))
                    .count(),
                7,
                "{scale}"
            );
            assert_eq!(placed.blocks.first, 0, "{scale}");
        }
    }

    #[test]
    fn a_pack_s_menu_lays_out_its_columns_its_foot_and_what_does_not_fit() {
        // Two columns, the left twice the right: a line of words, a list that needs two rows,
        // then the bindings; the right: five blocks with headings, more than fit at 200 %.
        // A foot with two buttons and no refusal line.
        let text = json!({
            "gamecraft_menu": 1, "id": "x", "screens": [{
                "title": "Pack menu",
                "columns": [
                    {"width": 0.6, "items": [
                        {"kind": "text", "id": "note", "text": "A line of words"},
                        {"kind": "choice", "id": "profiles", "setting": "hud_profile", "heading": "Profiles", "max_rows": 3, "min_rows": 2, "space": 0.5},
                        {"kind": "bindings", "id": "controls", "heading": "Controls"}
                    ]},
                    {"width": 0.3, "items": [
                        {"kind": "button", "id": "b1", "text": "One", "act": {"op": "resume"}, "heading": "First"},
                        {"kind": "button", "id": "b2", "text": "Two", "act": {"op": "resume"}, "heading": "Second"},
                        {"kind": "button", "id": "b3", "text": "Three", "act": {"op": "resume"}, "heading": "Third"},
                        {"kind": "button", "id": "b4", "text": "Four", "act": {"op": "resume"}, "heading": "Fourth"},
                        {"kind": "button", "id": "b5", "text": "Five", "act": {"op": "resume"}, "heading": "Fifth"}
                    ]}
                ],
                "foot": {"refusal": false, "items": [
                    {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}},
                    {"kind": "button", "id": "quit", "text": "Quit", "act": {"op": "quit"}}
                ]}
            }]
        });
        let menu = Menu::parse(&text.to_string(), "x.json").unwrap();
        let catalog = gamecraft_project::locale::Catalog::engine();
        let mut values = values();
        values.refusal = None;
        let mut view = menu.view(
            menu.screen(None).unwrap(),
            &values,
            Some(&actions()),
            &(&catalog, "en".to_string()),
        );
        view.texts = words("en");
        let theme = Theme::default();
        let placed = place(&view, [1280.0, 720.0], &theme, &measure());
        let [left, right] = [placed.columns[0], placed.columns[1]];
        assert!(
            left.w > right.w * 1.9 && left.w < right.w * 2.1,
            "twice as wide: {left:?} {right:?}"
        );
        // The left column: the line, the profiles (three of seven), the bindings in the rest.
        let ids_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(0))
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids_drawn, ["note", "profiles", "controls"]);
        assert_eq!(placed.rows_of("profiles").len(), 3);
        assert_eq!(placed.list.total, 30, "the bindings fill the column");
        assert!(placed.list.fits > 5, "{:?}", placed.list);
        // The right column: five blocks, all drawn, no list.
        let ids_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(1))
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids_drawn, ["b1", "b2", "b3", "b4", "b5"]);
        assert_eq!(
            placed.blocks,
            ListWindow {
                first: 0,
                total: 5,
                fits: 5
            }
        );
        // The foot: Back over Quit, at the bottom of the right column; no refusal line.
        let back = placed.row("back").unwrap().area;
        let quit = placed.row("quit").unwrap().area;
        assert!(back.y < quit.y && back.x == right.x && back.w == right.w);
        assert!(quit.y + quit.h <= placed.panel.y + placed.panel.h);
        assert_eq!(placed.refusal.h, 0.0);
        assert_eq!(ids(&placed, centre(&back)), Some(("back", "back")));
        assert_eq!(ids(&placed, centre(&quit)), Some(("quit", "quit")));
        // The text row is hit too, and the layout gap after it is its own `space`.
        assert_eq!(
            ids(&placed, centre(&placed.row("note").unwrap().area)),
            Some(("note", "note"))
        );
        let note = placed.row("note").unwrap().area;
        let profiles = placed.element("profiles").unwrap().heading.unwrap();
        // The list's own `space` (half a capital) is the gap before its heading, in place of
        // the layout's.
        assert!(
            (profiles.y - (note.y + note.h) - placed.caps * 0.5).abs() < 0.01,
            "{note:?} {profiles:?}"
        );

        // At 200 % the right column moves by blocks: with the scroll at 0 from the top (two
        // fit), one notch reaches the rest; the left column gives up the profiles.
        view.scroll = 0;
        let big = Theme::new(Palette::Default, 2.0);
        let placed = place(&view, [1280.0, 720.0], &big, &measure());
        let ids_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(1))
            .map(|e| e.id.as_str())
            .collect();
        assert!(ids_drawn.len() >= 2 && ids_drawn.len() < 5, "{ids_drawn:?}");
        let from_top = ids_drawn.len();
        assert_eq!(placed.blocks.first, 0);
        assert_eq!(placed.blocks.fits, from_top);
        let left_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(0))
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(
            left_drawn,
            ["note", "controls"],
            "the profiles gave way: {left_drawn:?}"
        );
        view.scroll = 99;
        let placed = place(&view, [1280.0, 720.0], &big, &measure());
        let ids_drawn: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column == Some(1))
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(
            ids_drawn,
            ["b5"],
            "the scroll reaches the last block: {ids_drawn:?}"
        );
        assert_eq!(placed.blocks.first, 4);
        // The foot stays where it is: nothing of the column crosses into it.
        for element in placed.elements.iter().filter(|e| e.column.is_some()) {
            for row in &element.rows {
                assert!(
                    row.area.y + row.area.h
                        <= placed.row("back").unwrap().area.y - placed.caps * BOTTOM_MARGIN + 0.01,
                    "{:?}",
                    row.area
                );
            }
        }
    }

    /// The engine's actions as the host lists them: one row per `action.*` key of the
    /// language, its label the engine's words in it, with what is bound to it as a host reads
    /// it (several keys, a long pair, and actions nothing is bound to).
    fn engine_actions(lang: &str) -> Vec<ActionRow> {
        let bound = [
            vec!["W", "S", "PadLeftStickY"],
            vec!["Ctrl+WheelUp", "Ctrl+WheelDown"],
            vec!["MouseLeft"],
            vec![],
            vec!["KeyM", "PadEast"],
            vec!["LShift", "W"],
        ];
        words(lang)
            .iter()
            .filter(|(key, _)| key.starts_with("action."))
            .enumerate()
            .map(|(i, (key, label))| ActionRow {
                id: key.trim_start_matches("action.").to_string(),
                label: label.clone(),
                label_key: Some(key.clone()),
                group: "engine".into(),
                keys: bound[i % bound.len()]
                    .iter()
                    .map(|k| (*k).to_string())
                    .collect(),
            })
            .collect()
    }

    #[test]
    fn the_controls_fit_at_every_text_size_in_english_and_in_dutch() {
        // The engine's actions with their words and long key lists, at 100, 150 and 200 %:
        // no label is cut, whatever the scroll. A row whose label and keys do not fit side
        // by side wraps its label over more lines and puts the keys on the line below (the
        // layout measured both with the renderer's fonts); a list of keys longer than the row
        // is the only thing cut. The whole list is reached by the scroll at every size.
        let size = [1280.0, 720.0];
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let m = measure();
        let catalog = &gamecraft_project::locale::Catalog::engine();
        let menus = Catalog::engine();
        let menu = &menus.get("pause").unwrap().menu;
        for lang in ["en", "nl-BE"] {
            let actions = engine_actions(lang);
            assert!(actions.len() >= 60, "{} actions", actions.len());
            let keys_of = |row: &ActionRow| {
                if row.keys.is_empty() {
                    words(lang)["menu.not_bound"].clone()
                } else {
                    row.keys.join(" / ")
                }
            };
            for scale in [1.0, 1.5, 2.0] {
                let theme = Theme::new(Palette::Default, scale);
                let mut values = values();
                values.words = words(lang);
                values.refusal = None;
                values.scroll = 0;
                let mut view = menu.view(
                    menu.screen(None).unwrap(),
                    &values,
                    Some(&actions),
                    &(catalog, lang.to_string()),
                );
                view.texts = words(lang);
                let view_rows: Vec<gamecraft_project::menu::ElementRow> = view
                    .columns
                    .iter()
                    .flat_map(|c| c.iter())
                    .find(|e| e.kind == ElementKind::Bindings)
                    .map(|e| e.rows.clone())
                    .unwrap_or_default();
                assert_eq!(view_rows.len(), actions.len());
                let mut seen = BTreeSet::new();
                let mut wrapped = 0;
                let mut labels_cut = 0;
                let mut scroll = 0usize;
                loop {
                    view.scroll = scroll as u32;
                    let placed = place(&view, size, &theme, &m);
                    let frame = MenuFrame {
                        view: Arc::new(view.clone()),
                        pointer: None,
                    };
                    let mut output = ctx.run_ui(input.clone(), |ui| {
                        paint(&ui.painter().clone(), &frame, size, &theme);
                    });
                    output.textures_delta.clear();
                    // The words drawn in the rows of the controls column: from its left edge
                    // on, and under its heading's band (the heading and its note are cut at
                    // 200 %, where they no longer fit side by side; up to 150 % they do).
                    let controls = placed.element("controls").unwrap();
                    assert!(!controls.rows.is_empty(), "{lang} {scale}");
                    let from = placed
                        .columns
                        .get(controls.column.unwrap_or(0))
                        .map_or(0.0, |c| c.x);
                    let top = controls.rows[0].area.y - 1.0;
                    let last = &controls.rows[controls.rows.len() - 1].area;
                    let bottom = last.y + last.h + 1.0;
                    let texts: Vec<String> = output
                        .shapes
                        .iter()
                        .filter_map(|s| match &s.shape {
                            egui::Shape::Text(t)
                                if t.pos.x >= from && t.pos.y >= top && t.pos.y < bottom =>
                            {
                                Some(t.galley.text().to_string())
                            }
                            _ => None,
                        })
                        .collect();
                    let caps = placed.caps;
                    // The view's words: a label of more than its 80 characters is cut there
                    // once, by the data, whatever the size.
                    let words_of =
                        |index: usize| view_rows.get(index).map_or("", |r| r.text.as_str());
                    for placed_row in &controls.rows {
                        let row = &actions[placed_row.index];
                        seen.insert(row.id.clone());
                        // The label, on one line, or as it wraps in the row: whole up to
                        // 150 %, or cut with an ellipsis after five lines (a sentence at
                        // 200 %).
                        let keys = keys_of(row);
                        let inner = placed_row.area.w - caps * ROW_PAD * 2.0;
                        let shown = label_cut(
                            &m,
                            words_of(placed_row.index),
                            caps,
                            inner,
                            placed.label_lines,
                        );
                        assert!(
                            texts.iter().any(|t| t.replace('\n', " ") == shown),
                            "{lang} {scale} {}: {shown:?} in {texts:?}",
                            row.id
                        );
                        if shown != words_of(placed_row.index) {
                            labels_cut += 1;
                            assert!(
                                shown.ends_with('\u{2026}')
                                    && !words_of(placed_row.index).ends_with('\u{2026}'),
                                "{lang} {scale} {}: {shown:?}",
                                row.id
                            );
                        }
                        let one_line =
                            m.width(&row.label, caps) + caps * KEYS_GAP + m.width(&keys, caps)
                                <= inner;
                        let lines = ((placed_row.area.h - caps * ROW_OVER_CAPS)
                            / m.line_height(caps)
                            + 0.5)
                            .max(0.0) as usize
                            + 1;
                        if one_line {
                            assert!(
                                texts.iter().any(|t| t == &keys),
                                "{lang} {scale} {}: {keys}",
                                row.id
                            );
                        } else {
                            // Wrapped: the keys on their own line below the label's lines,
                            // whole or cut, and the row taller than one row.
                            wrapped += 1;
                            assert!(
                                lines >= 2,
                                "{lang} {scale} {}: {:?}",
                                row.id,
                                placed_row.area
                            );
                            assert!(
                                texts.iter().any(|t| t == &keys
                                    || (t.ends_with('\u{2026}')
                                        && keys.starts_with(t.trim_end_matches('\u{2026}')))),
                                "{lang} {scale} {}: {keys} in {texts:?}",
                                row.id
                            );
                            assert!(
                                (placed_row.area.h
                                    - ((lines - 1) as f32 * m.line_height(caps)
                                        + caps * ROW_OVER_CAPS))
                                    .abs()
                                    < 0.5,
                                "{lang} {scale} {}: {:?}",
                                row.id,
                                placed_row.area
                            );
                        }
                        // Nothing but the keys and a label past five lines is cut: a
                        // galley with an ellipsis is one of those.
                        for t in texts.iter().filter(|t| t.contains('\u{2026}')) {
                            let whole = t.replace('\n', " ");
                            let head = t.trim_end_matches('\u{2026}');
                            assert!(
                                (0..actions.len()).any(|i| {
                                    keys_of(&actions[i]).starts_with(head)
                                        || label_cut(
                                            &m,
                                            words_of(i),
                                            caps,
                                            inner,
                                            placed.label_lines,
                                        ) == whole
                                }),
                                "{lang} {scale}: {t:?} is cut and is neither; texts {texts:?}"
                            );
                        }
                    }
                    // Nothing of the list crosses into the foot.
                    for row in &controls.rows {
                        assert!(
                            row.area.y + row.area.h <= placed.refusal.y + 0.01,
                            "{lang} {scale}: {:?}",
                            row.area
                        );
                    }
                    let first = placed.list.first;
                    if first + placed.list.fits >= placed.list.total {
                        break;
                    }
                    scroll = first + placed.list.fits;
                }
                assert_eq!(
                    seen.len(),
                    actions.len(),
                    "{lang} {scale}: the scroll reaches every action"
                );
                // The longest labels with a long key list do not fit a 30 % column side by
                // side at any of the three sizes: some rows wrap at each.
                assert!(
                    wrapped >= 1,
                    "{lang} {scale}: a long label wraps: {wrapped}"
                );
                // Up to 150 % no label is cut; at 200 % a sentence is, after five lines.
                // Up to 150 % no label is cut (the engine's longest fits the room of the
                // list); at 200 % a sentence is, on the last line that fits.
                if scale <= 1.5 {
                    assert_eq!(labels_cut, 0, "{lang} {scale}: a label is cut");
                } else {
                    assert!(labels_cut >= 1, "{lang} {scale}: no label needed the cap");
                }
            }
        }
    }

    #[test]
    fn a_label_is_cut_between_characters_however_it_wraps() {
        // A cut never splits a character and the search for the cut always ends: a label
        // with wide characters (a Dutch ë is two bytes), cut anywhere from its first word on.
        let m = measure();
        let label = "Spelleider: patrouilleroute (klik de punten, Enter beëindigt, nog eenwoord)";
        for wrap_w in [40.0, 60.0, 90.0, 130.0, 200.0, 400.0] {
            for max_lines in [1usize, 2, 3, 6] {
                let cut = label_cut(&m, label, 20.0, wrap_w, max_lines);
                assert!(
                    label.starts_with(cut.trim_end_matches('\u{2026}')),
                    "{cut:?}"
                );
                assert_eq!(cut.ends_with('\u{2026}'), cut != label, "{cut:?}");
                assert!(
                    m.lines(&cut, 20.0, wrap_w) <= max_lines,
                    "{cut:?} {wrap_w} {max_lines}"
                );
            }
        }
        // Whole when it fits; the tighter the row, the shorter the start.
        assert_eq!(label_cut(&m, "Crouch", 20.0, 300.0, 1), "Crouch");
        let cuts: Vec<String> = [40.0, 80.0, 160.0]
            .iter()
            .map(|w| label_cut(&m, label, 20.0, *w, 1))
            .collect();
        assert!(cuts[0] != cuts[1] && cuts[1] != cuts[2], "{cuts:?}");
        assert!(cuts[0].ends_with('\u{2026}'), "{cuts:?}");
    }

    #[test]
    fn the_words_come_by_key_in_the_language_of_the_view() {
        let mut view = view();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let size = [1280.0, 720.0];
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let painted = |view: &MenuView| {
            let frame = MenuFrame {
                view: Arc::new(view.clone()),
                pointer: None,
            };
            let mut output = ctx.run_ui(input.clone(), |ui| {
                paint(&ui.painter().clone(), &frame, size, &theme);
            });
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<String>>()
        };
        let en = painted(&view);
        for word in [
            "Paused",
            "Resume",
            "HUD profile",
            "Language",
            "Text size",
            "Colours",
            "Default",
            "Reduce motion",
            "off",
            "Sound",
            "Master",
            "Music",
            "Effects",
            "Interface",
            "0%",
            "25%",
            "Controls",
            "Quit",
            "100 %",
            "nl-BE",
        ] {
            assert!(en.iter().any(|t| t == word), "{word}: {en:?}");
        }
        assert!(
            en.iter()
                .any(|t| t.starts_with("3-") && t.ends_with(" of 30")),
            "{en:?}"
        );
        // The same menu in Dutch: worked out with the Dutch words.
        let mut dutch = values();
        dutch.mixer = gamecraft_project::menu::MIXER
            .iter()
            .enumerate()
            .map(|(i, (bus, _))| MixRow {
                bus: (*bus).into(),
                label: words("nl-BE")
                    .get(&format!("menu.volume.{bus}"))
                    .cloned()
                    .unwrap_or_default(),
                volume: 0.25 * i as f64,
            })
            .collect();
        dutch.words = words("nl-BE");
        let catalog = gamecraft_project::locale::Catalog::engine();
        let menus = Catalog::engine();
        let menu = &menus.get("pause").unwrap().menu;
        view = menu.view(
            menu.screen(None).unwrap(),
            &dutch,
            Some(&actions()),
            &(&catalog, "nl-BE".to_string()),
        );
        view.texts = words("nl-BE");
        let nl = painted(&view);
        for word in [
            "Gepauzeerd",
            "Verder spelen",
            "Taal",
            "Tekstgrootte",
            "Kleuren",
            "Standaard",
            "Minder beweging",
            "Geluid",
            "Hoofdvolume",
            "Muziek",
            "Effecten",
            "Interface",
            "0%",
            "75%",
            "Besturing",
            "Afsluiten",
        ] {
            assert!(nl.iter().any(|t| t == word), "{word}: {nl:?}");
        }
        // The same words at 150 % and at 200 %, where the sliders take two lines: no label
        // or value is cut.
        for scale in [1.5, 2.0] {
            let theme = Theme::new(Palette::Default, scale);
            let mut big = view.clone();
            big.scroll = u32::MAX;
            let frame = MenuFrame {
                view: Arc::new(big),
                pointer: None,
            };
            let mut output = ctx.run_ui(input.clone(), |ui| {
                paint(&ui.painter().clone(), &frame, size, &theme);
            });
            output.textures_delta.clear();
            let texts: Vec<String> = std::mem::take(&mut output.shapes)
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            for word in [
                "Hoofdvolume",
                "Muziek",
                "Effecten",
                "Interface",
                "0%",
                "75%",
            ] {
                assert!(texts.iter().any(|t| t == word), "{scale} {word}: {texts:?}");
            }
            if scale < 2.0 {
                // At 150 % nothing of the menu is cut; at 200 % the headings of the lists
                // are, for their notes take the column's width.
                assert!(texts.iter().all(|t| !t.contains('…')), "{scale}: {texts:?}");
            }
        }
    }
}
