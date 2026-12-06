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
//! several lines, wrapped at a word, and the keys over lines of their own below, wrapped at a
//! key, so nothing of the engine's own controls is cut up to 150 % ([`RowText`]). A `text`
//! item wraps at a word within its column over as many lines as its words take (measured
//! the same way), at every text size; a line that does not fit even wrapped, or a word wider
//! than its column, is a problem of the picture ([`Placed::problems`], `view.render`'s
//! `problems`), never silently cut: what fits of it is drawn and the sentence says what to do.
//! A column without a list whose items do not all fit moves by blocks (a block starts at
//! each heading) with the menu's `scroll`. [`paint`] draws exactly those rectangles with egui
//! ([`crate::ui`]) in the words of the view and under the [`Theme`], and the window hit-tests
//! the same ones ([`Placed::hit`]) to turn a click or the wheel into the row's `ui.act`.

use crate::inventory::{
    Area, ListWindow, text_at, text_right, text_right_cut, text_sentence, text_wrapped, title_at,
};
use crate::theme::Theme;
use crate::ui::{Face, font_id};
use egui::Color32;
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
#[derive(Clone, PartialEq)]
pub struct EguiMeasure(pub egui::Context);

impl Default for EguiMeasure {
    /// The renderer's fonts (egui's own, bound as the renderer binds them: the title family
    /// too), before any pack's.
    fn default() -> Self {
        EguiMeasure(crate::ui::engine_context())
    }
}

impl std::fmt::Debug for EguiMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EguiMeasure")
    }
}

/// The font of the menu's words: `caps` tall capitals, in the pack's font when it gives one.
fn font(caps: f32) -> egui::FontId {
    font_id(Face::Body, caps)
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
/// over lines of their own below.
const ROW_PAD: f32 = 0.6;
const KEYS_GAP: f32 = 0.5;
/// A `text` item's words start this far in from its column's left edge, in capitals (where a
/// button's do), and wrap within what is left of the column.
const TEXT_PAD: f32 = 0.6;
/// A key wider than its line (PadRightTrigger2 at 150 % in the engine's pause menu) is drawn
/// smaller to stay whole, down to this share of the row's capitals; a key still wider is cut
/// between characters with an ellipsis.
const KEYS_SHRINK_MIN: f32 = 0.75;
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
    /// The most lines a bindings row takes at this size, its label's and its keys' together:
    /// as many as fit the room of its list, so one row never fills the column nor crosses into
    /// the foot. Beyond them a label is cut on its last line with an ellipsis ([`label_cut`])
    /// and keys on theirs ([`keys_lines`]). 0 without a bindings list.
    pub row_lines: usize,
    /// Where the columns end and the foot begins (the refusal line's or the first foot
    /// button's top, over the bottom margin): nothing of a column is drawn below it.
    pub foot_top: f32,
    /// What the layout could not draw as the menu's file asks, a sentence each naming the
    /// menu, the screen, the item and what to do: a `text` item whose wrapped lines do not
    /// fit its column at this text size (what fits of it is drawn), and a word wider than its
    /// column. A picture reports them in its `problems`; empty when all fits.
    pub problems: Vec<String>,
}

/// The words of a row as [`place`] lays them out and [`paint`] draws them: a bindings row's
/// (its label, wrapped at a word over its lines from the top of the row, and its keys, wrapped
/// at a key over their lines below, each line ending at the right edge of the row), or a `text`
/// item's (its words over the lines they wrap to, no keys; [`text_row`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowText {
    /// The label as it is drawn: whole, or its longest start that fits its lines with an
    /// ellipsis ([`label_cut`]); [`Self::label_lines`] lines in the row.
    pub label: String,
    /// Over how many lines the label wraps in the row.
    pub label_lines: usize,
    /// The keys, one line each, in their order ([`keys_lines`]).
    pub keys: Vec<KeysLine>,
    /// Whether the label and the keys share one line, side by side.
    pub one_line: bool,
}

/// A line of a bindings row's keys: its words and the size they are drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct KeysLine {
    /// The keys joined by ` / `, a line but the last ending with ` /`, as the list goes on
    /// below it, and a key's name is never split. The last line ends with an ellipsis when the
    /// keys do not fit the room of the list, and so does a key too wide for its line even
    /// shrunk ([`KEYS_SHRINK_MIN`]), cut between characters.
    pub text: String,
    /// The capitals its words are drawn at, over the row's: 1, or less for a key wider than
    /// its line, shrunk to stay whole.
    pub size: f32,
}

impl RowText {
    /// Over how many lines the row is: one when its label and its keys share a line, else the
    /// label's lines and the keys' (never fewer than one).
    pub fn lines(&self) -> usize {
        if self.one_line {
            1
        } else {
            (self.label_lines + self.keys.len()).max(1)
        }
    }

    /// The row's height: [`ROW_OVER_CAPS`] capitals for a row on one line; else a line height
    /// for every line over the first, and a row for the last (the keys').
    pub fn height(&self, measure: &dyn Measure, caps: f32) -> f32 {
        let row_h = caps * ROW_OVER_CAPS;
        match self.lines() {
            1 => row_h,
            n => (n as f32 - 1.0) * measure.line_height(caps) + row_h,
        }
    }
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
    /// The words of a bindings row as they are drawn ([`RowText`]); empty for any other row.
    pub text: RowText,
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

/// The words of a bindings row's keys on one line: what is bound (`W / S / PadLeftStickY`),
/// the words for "not bound" when nothing is, or the words for "press a key" while the menu
/// waits for the row's key (`waiting`).
pub fn keys_text(
    view: &MenuView,
    row: &gamecraft_project::menu::ElementRow,
    waiting: bool,
) -> String {
    key_parts(view, row, waiting).join(" / ")
}

/// The keys of a bindings row as words that wrap: what is bound, one key each; or the one
/// text for "not bound" or "press a key".
fn key_parts(
    view: &MenuView,
    row: &gamecraft_project::menu::ElementRow,
    waiting: bool,
) -> Vec<String> {
    if waiting {
        vec![view.text("menu.press_key").to_string()]
    } else if row.keys.is_empty() {
        vec![view.text("menu.not_bound").to_string()]
    } else {
        row.keys.clone()
    }
}

/// A bindings row's label as it is drawn within `wrap_w` pixels: whole when it takes at most
/// `max_lines` lines ([`Placed::row_lines`]); else its longest start that does, with an
/// ellipsis. The start is sought between characters (a byte inside one never splits it), so
/// the search always moves and ends.
pub fn label_cut(
    measure: &dyn Measure,
    label: &str,
    caps: f32,
    wrap_w: f32,
    max_lines: usize,
) -> String {
    cut_that_fits(label, &|text| {
        measure.lines(text, caps, wrap_w) <= max_lines
    })
}

/// A line of words as it is drawn within `max_w` pixels: whole when it is not wider; else its
/// longest start that is not, with an ellipsis, between characters.
pub fn text_cut(measure: &dyn Measure, text: &str, caps: f32, max_w: f32) -> String {
    cut_that_fits(text, &|words| measure.width(words, caps) <= max_w)
}

/// `text` whole when `fits` says of it that it does; else its longest start of which `fits`
/// says so once an ellipsis is added, trimmed at its end. The starts are the characters'
/// (a byte inside one never splits it), so the search always moves and ends; not even the
/// ellipsis alone fitting gives the ellipsis alone.
fn cut_that_fits(text: &str, fits: &dyn Fn(&str) -> bool) -> String {
    if fits(text) {
        return text.to_string();
    }
    let with_ellipsis = |end: usize| format!("{}\u{2026}", text.get(..end).unwrap_or(""));
    // Where each character starts: the candidates, and the empty start.
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (0usize, starts.len());
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(&with_ellipsis(
            starts.get(mid).copied().unwrap_or(text.len()),
        )) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let end = starts.get(lo).copied().unwrap_or(0);
    format!("{}\u{2026}", text.get(..end).unwrap_or("").trim_end())
}

/// The keys over lines within `wrap_w` pixels, as many as fit a line, in their order: a
/// line but the last ends with ` /`, as the list goes on below it, and a key's name is never
/// split. A key wider than its line is shrunk to stay whole, down to [`KEYS_SHRINK_MIN`] of
/// the capitals; one still wider is cut between characters, with an ellipsis. At most
/// `max_lines` lines: the keys beyond them are left out, and the last line says so with an
/// ellipsis after its separator.
pub fn keys_lines(
    measure: &dyn Measure,
    keys: &[String],
    caps: f32,
    wrap_w: f32,
    max_lines: usize,
) -> Vec<KeysLine> {
    let max_lines = max_lines.max(1);
    // A line's words: its keys, and the separator when the list goes on below it.
    let words_of = |line: &[&str], more: bool| {
        let mut words = line.join(" / ");
        if more {
            words.push_str(" /");
        }
        words
    };
    let mut lines: Vec<Vec<&str>> = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        if line.is_empty() {
            line.push(key.as_str());
            continue;
        }
        let mut with_it = line.clone();
        with_it.push(key.as_str());
        if measure.width(&words_of(&with_it, i + 1 < keys.len()), caps) <= wrap_w {
            line = with_it;
        } else {
            lines.push(std::mem::take(&mut line));
            line.push(key.as_str());
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    let cut = lines.len() > max_lines;
    if cut {
        lines.truncate(max_lines);
    }
    let mut out: Vec<KeysLine> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let last = i + 1 == lines.len();
        let joined = line.join(" / ");
        let mut words = if last {
            joined.clone()
        } else {
            format!("{joined} /")
        };
        if last && cut {
            // As many of the line's keys as fit with the ellipsis after the separator; one
            // wide key is shrunk or cut, below.
            let mut kept: &[&str] = line;
            while kept.len() > 1
                && measure.width(&format!("{} /\u{2026}", kept.join(" / ")), caps) > wrap_w
            {
                kept = kept.get(..kept.len() - 1).unwrap_or(&[]);
            }
            words = format!("{} /\u{2026}", kept.join(" / "));
        }
        // A line wider than the room is drawn smaller, down to the floor, and one still wider
        // is cut between characters. A line but the last that cannot hold its separator, even
        // shrunk, goes without it: a whole key comes first.
        let mut size = 1.0;
        if measure.width(&words, caps) > wrap_w {
            let mut fitting = fit_size(measure, &words, caps, wrap_w);
            if fitting.is_none() && !last {
                fitting = fit_size(measure, &joined, caps, wrap_w);
                if fitting.is_some() {
                    words = joined;
                }
            }
            match fitting {
                Some(shrunk) => size = shrunk,
                None => words = text_cut(measure, &words, caps, wrap_w),
            }
        }
        out.push(KeysLine { text: words, size });
    }
    out
}

/// The capitals `words` are drawn at for them to fit `wrap_w`: the row's own when they do,
/// else the largest share of them, from [`KEYS_SHRINK_MIN`] up, at which they do; `None`
/// when they do not at the floor.
fn fit_size(measure: &dyn Measure, words: &str, caps: f32, wrap_w: f32) -> Option<f32> {
    if measure.width(words, caps) <= wrap_w {
        return Some(1.0);
    }
    shrink_to_fit(measure, words, caps, wrap_w)
}

/// The largest share of the capitals, from [`KEYS_SHRINK_MIN`] to 1, at which `words` fit
/// `wrap_w`; `None` when they do not at the floor.
fn shrink_to_fit(measure: &dyn Measure, words: &str, caps: f32, wrap_w: f32) -> Option<f32> {
    if measure.width(words, caps * KEYS_SHRINK_MIN) > wrap_w {
        return None;
    }
    let (mut lo, mut hi) = (KEYS_SHRINK_MIN, 1.0);
    for _ in 0..8 {
        let mid = (lo + hi) * 0.5;
        if measure.width(words, caps * mid) <= wrap_w {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// A bindings row's words within a row `w` pixels wide, at most `max_lines` lines together
/// (the room of its list, [`Placed::row_lines`]), so one row never fills the column nor
/// crosses into the foot. One line when its label and its keys fit side by side (both
/// measured); with the room of one line and not fitting, both are cut to it, the keys taking
/// at most half of what is left of the gap. Else the label takes the lines it needs, at most
/// all but one ([`label_cut`]), and the keys the lines that remain ([`keys_lines`]).
pub fn row_text(
    measure: &dyn Measure,
    view: &MenuView,
    row: &gamecraft_project::menu::ElementRow,
    waiting: bool,
    w: f32,
    caps: f32,
    max_lines: usize,
) -> RowText {
    let inner = (w - caps * ROW_PAD * 2.0).max(0.0);
    let gap = caps * KEYS_GAP;
    let parts = key_parts(view, row, waiting);
    let keys = parts.join(" / ");
    if measure.width(&row.text, caps) + gap + measure.width(&keys, caps) <= inner {
        return RowText {
            label: row.text.clone(),
            label_lines: 1,
            keys: vec![KeysLine {
                text: keys,
                size: 1.0,
            }],
            one_line: true,
        };
    }
    if max_lines <= 1 {
        let keys_room = ((inner - gap) * 0.5).max(0.0);
        let keys = text_cut(measure, &keys, caps, keys_room);
        let label_room = (inner - gap - measure.width(&keys, caps)).max(0.0);
        return RowText {
            label: text_cut(measure, &row.text, caps, label_room),
            label_lines: 1,
            keys: vec![KeysLine {
                text: keys,
                size: 1.0,
            }],
            one_line: true,
        };
    }
    let label = label_cut(measure, &row.text, caps, inner, max_lines - 1);
    let label_lines = measure.lines(&label, caps, inner).min(max_lines - 1).max(1);
    RowText {
        label,
        label_lines,
        keys: keys_lines(measure, &parts, caps, inner, max_lines - label_lines),
        one_line: false,
    }
}

/// A `text` item's words within a column `w` pixels wide: wrapped at a word from the item's
/// left padding ([`TEXT_PAD`]) to the column's right edge, over as many lines as they take
/// ([`Measure::lines`], the layout [`paint`] draws with); its row is as tall as they are
/// ([`RowText::height`]). A word wider than the column runs on past its right edge (egui
/// breaks nowhere): [`place`] says so in [`Placed::problems`].
pub fn text_row(measure: &dyn Measure, text: &str, w: f32, caps: f32) -> RowText {
    RowText {
        label_lines: measure.lines(text, caps, text_room(w, caps)).max(1),
        label: text.to_string(),
        keys: Vec::new(),
        one_line: false,
    }
}

/// How wide a `text` item's words may be in a column `w` pixels wide.
fn text_room(w: f32, caps: f32) -> f32 {
    (w - caps * TEXT_PAD).max(0.0)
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
    /// The words of its rows as they are drawn: a bindings list's ([`RowText`]), a text
    /// item's ([`text_row`]).
    texts: Vec<RowText>,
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
/// lines and the keys over lines below them ([`row_text`]), and its words are the placed ones
/// ([`PlacedRow::text`]). A `text` item is measured the same way ([`text_row`]): it wraps at
/// a word within its column and its row is as tall as its lines. A line that does not fit its
/// column above the foot, or a word wider than its column, is a problem ([`Placed::problems`]):
/// what fits of the line is drawn, the rest is never cut silently.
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
            row_lines: 0,
            foot_top: 0.0,
            problems: Vec::new(),
        };
    }
    let caps = CAPS * theme.ui_scale.max(0.5) * size[1];
    let percent = (theme.ui_scale.max(0.5) * 100.0).round() as u32;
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
    let mut row_lines = 0usize;
    let mut problems = Vec::new();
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
        let text_of = |e: &Element| e.rows.first().map_or(String::new(), |r| r.text.clone());
        let height_of = |e: &Element| match e.kind {
            ElementKind::Slider => slider_h,
            // A text item's row is as tall as the lines its words wrap to.
            ElementKind::Text => text_row(measure, &text_of(e), col.w, caps).height(measure, caps),
            _ => row_h,
        };
        // Each item with what the layout needs of it: the gap before it (its own `space`,
        // else the layout's before a heading; none before the first), what it takes without
        // its rows, its list's least rows, those of the lists after it, and what it keeps.
        let mut items: Vec<ItemBox> = Vec::new();
        for (i, e) in elems.iter().enumerate() {
            let text = if e.kind == ElementKind::Text {
                Some(text_row(measure, &text_of(e), col.w, caps))
            } else {
                None
            };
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
                // lines its words may take), known further down: one row until then.
                heights: if e.kind == ElementKind::Bindings {
                    vec![row_h; e.rows.len()]
                } else {
                    vec![height_of(e); e.rows.len()]
                },
                texts: match (e.kind, text) {
                    (ElementKind::Bindings, _) => vec![RowText::default(); e.rows.len()],
                    (_, Some(text)) => vec![text],
                    _ => Vec::new(),
                },
                first: 0,
            });
        }
        // A text item's word wider than its column runs on past the edge (egui breaks
        // nowhere): said here, once for the column whatever is drawn.
        let words_room = text_room(col.w, caps);
        for it in &items {
            if it.e.kind != ElementKind::Text {
                continue;
            }
            let Some(words) = it.texts.first() else {
                continue;
            };
            for word in words.label.split_whitespace() {
                let wide = measure.width(word, caps);
                if wide > words_room + 0.01 {
                    problems.push(format!(
                        "menu {}, screen {}, item {:?}: the word {word:?} is wider than its \
                         column ({wide:.0} px in {words_room:.0} px) at text size {percent} %; \
                         shorten the word, or widen the column",
                        view.menu, view.screen, it.e.id
                    ));
                }
            }
        }
        // What a text item says when it does not fit the room it was reached with.
        let mut unfits = |it: &ItemBox, left: f32| {
            let lines = it.texts.first().map_or(1, |t| t.label_lines);
            problems.push(format!(
                "menu {}, screen {}, item {:?}: its {lines} wrapped lines take {:.0} px and \
                 {:.0} px were left above the foot at text size {percent} %; shorten the line, \
                 or widen the column",
                view.menu,
                view.screen,
                it.e.id,
                it.fixed,
                left.max(0.0)
            ));
        };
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
                    text: it.texts.get(index).cloned().unwrap_or_default(),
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
        // A text item that does not fit whole in what is left above the foot, drawn as far
        // as the foot with the lines that fit (its heading too, when it has one): `None`
        // when not even its first line would. Its row is only what is drawn; the words stay
        // whole in it, and the sentence of what does not fit is said by the caller.
        let text_as_far_as_the_foot = |it: &ItemBox, y: &mut f32| -> Option<PlacedElement> {
            let room = foot_top - *y - it.gap;
            if room < row_h {
                return None;
            }
            *y += it.gap;
            let mut drawn = draw(it, y, 0, false);
            *y = foot_top;
            if let Some(row) = drawn.rows.first_mut() {
                row.area.h = (foot_top - row.area.y).max(0.0);
            }
            Some(drawn)
        };
        if !items.iter().any(|it| it.e.is_list()) {
            // A column of items without lists. Its blocks start at the first item and at each
            // item with a heading; where they do not all fit the menu's scroll moves them.
            let mut boxes: Vec<(f32, Vec<&ItemBox>)> = Vec::new();
            let mut block_of = vec![0usize; items.len()];
            for it in &items {
                if it.e.heading.is_some() || boxes.is_empty() {
                    boxes.push((0.0, Vec::new()));
                }
                if let Some((height_members, members)) = boxes.last_mut() {
                    *height_members += it.fixed + if members.is_empty() { 0.0 } else { it.gap };
                    members.push(it);
                }
                if let Some(b) = block_of.get_mut(it.index) {
                    *b = boxes.len().saturating_sub(1);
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
            // The items drawn, and what a text item that is not drawn had left above the
            // foot when it was reached (what the scroll left out is no problem: not drawn,
            // and nothing left to say).
            let mut drawn = vec![false; items.len()];
            let mut left_of: Vec<Option<f32>> = vec![None; items.len()];
            for (n, (height_members, members)) in boxes.iter().enumerate().skip(first) {
                let gap = if n == first {
                    0.0
                } else {
                    members.first().map_or(0.0, |it| it.gap)
                };
                if y + gap + height_members > foot_top + 0.01 {
                    // The block does not fit whole from here. While nothing of the column is
                    // drawn (its first block, too tall at this text size: nothing would ever
                    // be, the wheel has no block to reach), its items go in one by one as far
                    // as the foot, so the column is not left empty; a text item says what of
                    // it does not fit. Else the block waits for the scroll.
                    if n == first && y == lists_top {
                        for it in members {
                            y += it.gap;
                            if y + it.fixed <= foot_top + 0.01 {
                                elements.push(draw(it, &mut y, 0, false));
                                if let Some(d) = drawn.get_mut(it.index) {
                                    *d = true;
                                }
                            } else {
                                if it.e.kind == ElementKind::Text {
                                    if let Some(l) = left_of.get_mut(it.index) {
                                        *l = Some(foot_top - y);
                                    }
                                    elements.extend(text_as_far_as_the_foot(it, &mut y));
                                }
                                break;
                            }
                        }
                    }
                    break;
                }
                y += gap;
                for it in members {
                    elements.push(draw(it, &mut y, 0, false));
                    if let Some(d) = drawn.get_mut(it.index) {
                        *d = true;
                    }
                }
            }
            let left = foot_top - y;
            for it in &items {
                if it.e.kind == ElementKind::Text
                    && !drawn.get(it.index).copied().unwrap_or(false)
                    && block_of.get(it.index).copied().unwrap_or(0) >= first
                {
                    unfits(it, left_of.get(it.index).copied().flatten().unwrap_or(left));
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
                // A row takes as many lines as fit the list's room, its label and its keys
                // together: so the tallest row never crosses into the foot.
                let budget = left.saturating_sub(it.later_min) as f32 * row_h;
                let max_lines =
                    (((budget - row_h) / measure.line_height(caps)).floor() as usize + 1).max(1);
                row_lines = max_lines;
                for (i, row) in e.rows.iter().enumerate() {
                    let text = row_text(
                        measure,
                        view,
                        row,
                        view.rebinding.as_deref() == Some(row.id.as_str()),
                        col.w,
                        caps,
                        max_lines,
                    );
                    if let Some(h) = it.heights.get_mut(i) {
                        *h = text.height(measure, caps);
                    }
                    if let Some(t) = it.texts.get_mut(i) {
                        *t = text;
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
            // An item without rows of its own that does not fit what is left above the foot
            // is not drawn (a column with a list does not scroll its items): a text item is
            // drawn as far as the foot and says what does not fit.
            if !it.e.is_list() && y + it.gap + it.fixed > foot_top + 0.01 {
                if it.e.kind == ElementKind::Text {
                    unfits(it, foot_top - y - it.gap);
                    if let Some(drawn) = text_as_far_as_the_foot(it, &mut y) {
                        elements.push(drawn);
                        first_drawn = false;
                    }
                }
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
                text: RowText::default(),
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
        row_lines,
        foot_top,
        problems,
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
/// What the layout could not draw as the menu's file asks ([`Placed::problems`]), for the
/// picture's `problems`.
pub fn paint(
    painter: &egui::Painter,
    frame: &MenuFrame,
    size: [f32; 2],
    theme: &Theme,
) -> Vec<String> {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return Vec::new();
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
    // The title, in the font of the titles (the pack's own when it names one).
    title_at(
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
                    let x = placed_row.area.x + caps * TEXT_PAD;
                    let room = text_room(placed_row.area.w, caps);
                    // The wrapped lines from the top of the row, the first where a one-line
                    // row's words are (so one line reads as a button's does); the whole text
                    // is laid out, whatever its length; a row cut at the foot draws the lines
                    // that fit.
                    let line_h = painter.line_height(caps);
                    let top = placed_row.area.y + (row_h - line_h) * 0.5;
                    text_wrapped(
                        painter,
                        &element.text,
                        (x, top),
                        caps,
                        dim,
                        room,
                        placed_row.area.h - (row_h - line_h) * 0.5 + 1.0,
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
                // pressed waits in its row. The words are the placed ones ([`RowText`]), so
                // the picture is the layout a window hit-tests. A row on one line: its label at
                // the left, its keys at the right. A row whose label and keys do not fit side
                // by side: the label wrapped from the top of the row, the keys below it, a
                // line each ending at the right edge, the last on the row's own band.
                let pad = caps * ROW_PAD;
                for placed_row in &placed_element.rows {
                    let Some(element_row) = element.rows.get(placed_row.index) else {
                        continue;
                    };
                    let area = &placed_row.area;
                    let waiting = view.rebinding.as_deref() == Some(element_row.id.as_str());
                    button("", area, waiting, text);
                    let words = &placed_row.text;
                    let ink = if waiting { highlight } else { dim };
                    let right = area.x + area.w - pad;
                    let inner = area.w - pad * 2.0;
                    if words.one_line {
                        let Some(keys) = words.keys.first() else {
                            continue;
                        };
                        let mid = area.centre()[1];
                        let keys_w = text_right_cut(
                            painter,
                            &keys.text,
                            (right, mid),
                            caps * keys.size,
                            ink,
                            inner,
                        );
                        text_at(
                            painter,
                            &words.label,
                            (area.x + pad, mid),
                            caps,
                            text,
                            inner - keys_w - caps * KEYS_GAP,
                        );
                    } else {
                        text_wrapped(
                            painter,
                            &words.label,
                            (area.x + pad, area.y),
                            caps,
                            text,
                            inner,
                            area.h,
                        );
                        let line_h = painter.line_height(caps);
                        let lines = words.keys.len();
                        for (j, keys) in words.keys.iter().enumerate() {
                            // The keys' lines under the label's, a line height each; the last
                            // one centred in the row's own band at the bottom.
                            let mid = if j + 1 < lines {
                                area.y + (words.label_lines + j) as f32 * line_h + line_h * 0.5
                            } else {
                                area.y + area.h - row_h * 0.5
                            };
                            // A line shrunk to hold a wide key is drawn at its own size.
                            text_right_cut(
                                painter,
                                &keys.text,
                                (right, mid),
                                caps * keys.size,
                                ink,
                                inner,
                            );
                        }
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
    placed.problems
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

    /// The keys of a placed row as one text again: its lines joined, the separator that says
    /// the list goes on taken off every line.
    fn keys_whole(lines: &[KeysLine]) -> String {
        lines
            .iter()
            .map(|line| line.text.trim_end_matches(" /").trim_end())
            .collect::<Vec<&str>>()
            .join(" / ")
    }

    /// The words of keys' lines.
    fn texts_of(lines: &[KeysLine]) -> Vec<String> {
        lines.iter().map(|line| line.text.clone()).collect()
    }

    #[test]
    fn the_controls_fit_at_every_text_size_in_english_and_in_dutch() {
        // The engine's actions with their words and long key lists, at 100, 125, 150 and
        // 200 %: up to 150 % nothing of a row is cut, whatever the scroll. A row whose label
        // and keys do not fit side by side wraps its label over more lines and the keys below
        // them at a key (the layout measured both with the renderer's fonts); at 200 %, where
        // the room of the list is five lines, a label or a key list that needs more is cut
        // with an ellipsis on its last line. The layout is checked on the placed rows, and the
        // picture is checked to be the placed rows: the words painted in a row's rectangle
        // are its placed words, nothing else. The whole list is reached by the scroll at
        // every size.
        let size = [1280.0, 720.0];
        let ctx = crate::ui::engine_context();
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
            for scale in [1.0, 1.25, 1.5, 2.0] {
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
                let mut keys_wrapped = 0;
                let mut labels_cut = 0;
                let mut keys_cut = 0;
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
                    // Every word painted: its text, over how many lines, and where.
                    let painted: Vec<(String, usize, egui::Pos2)> = output
                        .shapes
                        .iter()
                        .filter_map(|s| match &s.shape {
                            egui::Shape::Text(t) => {
                                Some((t.galley.text().to_string(), t.galley.rows.len(), t.pos))
                            }
                            _ => None,
                        })
                        .collect();
                    let caps = placed.caps;
                    let controls = placed.element("controls").unwrap();
                    assert!(!controls.rows.is_empty(), "{lang} {scale}");
                    for placed_row in &controls.rows {
                        let row = &actions[placed_row.index];
                        seen.insert(row.id.clone());
                        let keys = keys_of(row);
                        let area = placed_row.area;
                        let inner = area.w - caps * ROW_PAD * 2.0;
                        let text = &placed_row.text;
                        // One line when the label and the keys fit side by side (measured);
                        // else the label over its lines and the keys below.
                        let side_by_side =
                            m.width(&row.label, caps) + caps * KEYS_GAP + m.width(&keys, caps)
                                <= inner;
                        assert_eq!(
                            text.one_line,
                            side_by_side || placed.row_lines <= 1,
                            "{lang} {scale} {}: {:?}",
                            row.id,
                            text
                        );
                        // The label: whole, or its start with an ellipsis.
                        let shown = &text.label;
                        assert!(
                            shown == &row.label
                                || (shown.ends_with('\u{2026}')
                                    && row.label.starts_with(shown.trim_end_matches('\u{2026}'))),
                            "{lang} {scale} {}: {shown:?}",
                            row.id
                        );
                        if shown != &row.label {
                            labels_cut += 1;
                        }
                        // The keys: whole over their lines (a line but the last says the list
                        // goes on, and is made of whole keys), or cut on the last line only.
                        let lines = &text.keys;
                        assert!(!lines.is_empty(), "{lang} {scale} {}: no keys", row.id);
                        if keys_whole(lines) == keys {
                            if lines.len() > 1 {
                                keys_wrapped += 1;
                            }
                        } else {
                            keys_cut += 1;
                            let last = lines.last().unwrap();
                            assert!(
                                last.text.ends_with('\u{2026}')
                                    && !keys.ends_with('\u{2026}')
                                    && keys.starts_with(
                                        last.text
                                            .trim_end_matches('\u{2026}')
                                            .trim_end_matches(" /")
                                    ),
                                "{lang} {scale} {}: {lines:?} for {keys:?}",
                                row.id
                            );
                            assert!(
                                lines
                                    .iter()
                                    .take(lines.len() - 1)
                                    .all(|l| !l.text.contains('\u{2026}')),
                                "{lang} {scale} {}: {lines:?}",
                                row.id
                            );
                        }
                        let parts = if row.keys.is_empty() {
                            vec![words(lang)["menu.not_bound"].clone()]
                        } else {
                            row.keys.clone()
                        };
                        for (j, line) in lines.iter().enumerate() {
                            // Each line fits the row at the size it is drawn at: the row's
                            // own, or a smaller one for a key wider than the row (down to
                            // three quarters of the capitals), which then stays whole.
                            assert!(
                                line.size >= KEYS_SHRINK_MIN - 1e-4 && line.size <= 1.0,
                                "{lang} {scale} {}: {:?}",
                                row.id,
                                line
                            );
                            assert!(
                                m.width(&line.text, caps * line.size) <= inner + 0.01,
                                "{lang} {scale} {}: {line:?} is wider than the row",
                                row.id
                            );
                            if line.size < 1.0 {
                                assert!(
                                    !line.text.contains('\u{2026}'),
                                    "{lang} {scale} {}: {line:?}",
                                    row.id
                                );
                            }
                            if j + 1 < lines.len() {
                                // A line but the last says the list goes on, unless it was
                                // shrunk or cut to hold its key at all.
                                assert!(
                                    line.text.ends_with(" /")
                                        || line.size < 1.0
                                        || line.text.contains('\u{2026}'),
                                    "{lang} {scale} {}: {line:?}",
                                    row.id
                                );
                            }
                            // The keys of a line that is not cut are whole keys.
                            if line.text.ends_with('\u{2026}') {
                                continue;
                            }
                            for key in line.text.trim_end_matches(" /").split(" / ") {
                                assert!(
                                    parts.iter().any(|p| p == key),
                                    "{lang} {scale} {}: {key:?} is not a whole key",
                                    row.id
                                );
                            }
                        }
                        // The row is as tall as its lines, and crosses into nothing.
                        let n = text.lines();
                        assert_eq!(
                            n,
                            if text.one_line {
                                1
                            } else {
                                text.label_lines + lines.len()
                            }
                        );
                        assert!(
                            (area.h
                                - ((n - 1) as f32 * m.line_height(caps) + caps * ROW_OVER_CAPS))
                                .abs()
                                < 0.5,
                            "{lang} {scale} {}: {area:?}",
                            row.id
                        );
                        assert!(
                            area.y + area.h <= placed.refusal.y + 0.01,
                            "{lang} {scale} {}: {area:?}",
                            row.id
                        );
                        // The picture is the placed row: the words painted in its rectangle
                        // are its label and its keys' lines, and the label wraps over as many
                        // lines as the layout says.
                        let in_row: Vec<(String, usize)> = painted
                            .iter()
                            .filter(|(_, _, pos)| {
                                pos.x >= area.x
                                    && pos.x < area.x + area.w
                                    && pos.y >= area.y
                                    && pos.y < area.y + area.h
                            })
                            .map(|(t, rows, _)| (t.replace('\n', " "), *rows))
                            .collect();
                        let mut got: Vec<String> = in_row.iter().map(|(t, _)| t.clone()).collect();
                        got.sort();
                        let mut want: Vec<String> = vec![shown.replace('\n', " ")];
                        want.extend(texts_of(lines));
                        want.sort();
                        assert_eq!(got, want, "{lang} {scale} {}: the row's words", row.id);
                        if !text.one_line {
                            let label_painted =
                                in_row.iter().find(|(t, _)| t == &shown.replace('\n', " "));
                            assert_eq!(
                                label_painted.map_or(0, |(_, rows)| *rows),
                                text.label_lines,
                                "{lang} {scale} {}: the label's lines",
                                row.id
                            );
                        }
                        if !side_by_side {
                            wrapped += 1;
                        }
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
                // side at any of the four sizes: some rows wrap at each.
                assert!(
                    wrapped >= 1,
                    "{lang} {scale}: a long label wraps: {wrapped}"
                );
                if scale <= 1.5 {
                    // Up to 150 % neither a label nor a key list is cut: a long key list
                    // wraps at a key instead.
                    assert_eq!(labels_cut, 0, "{lang} {scale}: a label is cut");
                    assert_eq!(keys_cut, 0, "{lang} {scale}: a key list is cut");
                    assert!(
                        keys_wrapped >= 1,
                        "{lang} {scale}: a long key list wraps: {keys_wrapped}"
                    );
                } else {
                    // At 200 % the room of the list is five lines: a sentence and a long key
                    // are cut, on their last line, with an ellipsis.
                    assert!(labels_cut >= 1, "{lang} {scale}: no label needed the cap");
                    assert!(keys_cut >= 1, "{lang} {scale}: no key list needed the cap");
                }
            }
        }
    }

    #[test]
    fn the_keys_wrap_at_a_key_and_are_cut_on_their_last_line() {
        let m = measure();
        let caps = 25.0;
        let keys = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<String>>();
        let lines =
            |keys: &[String], w: f32, room: usize| texts_of(&keys_lines(&m, keys, caps, w, room));
        // Whole on one line: nothing added.
        let short = keys(&["Space", "PadSouth"]);
        let w = m.width("Space / PadSouth", caps) + 10.0;
        assert_eq!(lines(&short, w, 4), ["Space / PadSouth"]);
        // Not on one line: as many as fit, the separator at the end of a line saying the
        // list goes on (it is part of the line), never a key's name split.
        let long = keys(&["W", "S", "PadLeftStickY"]);
        let w = m.width("PadLeftStickY", caps) + 10.0;
        let out = keys_lines(&m, &long, caps, w, 4);
        assert_eq!(texts_of(&out), ["W / S /", "PadLeftStickY"], "{out:?}");
        for line in &out {
            assert_eq!(line.size, 1.0);
            assert!(m.width(&line.text, caps) <= w, "{line:?}");
        }
        assert!(out[0].text.ends_with(" /"));
        // Beyond the room of the list (one line here): the keys that fit, then the ellipsis
        // after the separator.
        assert_eq!(lines(&long, w, 1), ["W / S /…"]);
        // A key wider than its line is drawn smaller, down to three quarters of the
        // capitals, and stays whole: here the line with its ellipsis fits at four fifths.
        let whole = "PadLeftStickY /\u{2026}";
        let w = m.width(whole, caps * 0.8);
        let out = keys_lines(&m, &keys(&["PadLeftStickY", "F"]), caps, w, 1);
        assert_eq!(texts_of(&out), [whole], "{out:?}");
        assert!(out[0].size < 1.0 && out[0].size >= 0.75, "{out:?}");
        assert!(m.width(&out[0].text, caps * out[0].size) <= w, "{out:?}");
        // Still wider at three quarters: cut between characters, with the ellipsis, at the
        // row's own size.
        let w = m.width(whole, caps * 0.5);
        let out = keys_lines(&m, &keys(&["PadLeftStickY", "F"]), caps, w, 1);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].size, 1.0, "{out:?}");
        assert!(out[0].text.ends_with('\u{2026}'), "{out:?}");
        assert!("PadLeftStickY".starts_with(out[0].text.trim_end_matches('\u{2026}')));
        assert!(m.width(&out[0].text, caps) <= w, "{out:?}");
        // Two lines of keys fit two lines of room and three: the last line says nothing is
        // left out.
        let three = keys(&["ShiftLeft", "ShiftRight", "PadLeftThumb"]);
        let w = m.width("ShiftLeft / ShiftRight /", caps) + 2.0;
        for room in [2usize, 3] {
            assert_eq!(
                lines(&three, w, room),
                ["ShiftLeft / ShiftRight /", "PadLeftThumb"],
                "{room}"
            );
        }
        // A line too narrow for its keys with the separator after them takes fewer of them,
        // the separator included.
        let w = m.width("ShiftLeft / ShiftRight", caps) + 2.0;
        assert_eq!(
            lines(&three, w, 3),
            ["ShiftLeft /", "ShiftRight /", "PadLeftThumb"]
        );
        // Keys give way to the ellipsis: with the room of one line, the keys of the line
        // are dropped until the ellipsis after the separator fits.
        let abc = keys(&["A", "B", "C"]);
        let w = m.width("A / B", caps) + 2.0;
        assert_eq!(lines(&abc, w, 1), ["A /…"]);
        // Nothing bound: one line with the words for it; nothing at all: one empty line.
        assert_eq!(
            lines(&keys(&["niet gebonden"]), 400.0, 4),
            ["niet gebonden"]
        );
        assert_eq!(lines(&[], 400.0, 4), [""]);
        // A line but the last that cannot hold its separator, even shrunk, keeps its key
        // whole without it, shrunk if it must.
        let w = m.width("Ctrl+WheelUp /", caps * KEYS_SHRINK_MIN) - 1.0;
        let out = keys_lines(&m, &keys(&["Ctrl+WheelUp", "X"]), caps, w, 4);
        assert_eq!(texts_of(&out), ["Ctrl+WheelUp", "X"], "{out:?}");
        assert!(
            out[0].size < 1.0 && out[0].size >= KEYS_SHRINK_MIN,
            "{out:?}"
        );
        // However narrow the row, no line is wider than it at its size, and a cut is on the
        // last line only: whole when the room and the width hold everything, else the last
        // line says what is left out.
        let wide = keys(&["Ctrl+WheelUp", "Ctrl+WheelDown", "Ctrl+WheelLeft", "X"]);
        // (from the width at which the widest key still fits shrunk: a narrower line cuts
        // every key, the last or not)
        let widest = m.width("Ctrl+WheelDown", caps);
        for w in [
            widest * KEYS_SHRINK_MIN + 1.0,
            widest * 0.9,
            widest * 1.5,
            400.0,
        ] {
            for room in [1usize, 2, 8] {
                let out = keys_lines(&m, &wide, caps, w, room);
                assert!(out.len() <= room, "{out:?}");
                for (i, line) in out.iter().enumerate() {
                    assert!(
                        m.width(&line.text, caps * line.size) <= w + 0.01,
                        "{line:?} {w}"
                    );
                    if i + 1 < out.len() {
                        assert!(
                            !line.text.contains('\u{2026}'),
                            "only the last line: {out:?}"
                        );
                    }
                }
                let whole =
                    keys_whole(&out) == "Ctrl+WheelUp / Ctrl+WheelDown / Ctrl+WheelLeft / X";
                assert_eq!(
                    whole,
                    !out.last().unwrap().text.contains('\u{2026}'),
                    "{out:?} {w} {room}"
                );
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
        let ctx = crate::ui::engine_context();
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

    /// A pack's menus over the engine's, and its languages over the engine's, read from
    /// `examples/<pack>/project` as a project layers them.
    fn pack(pack: &str) -> (Catalog, gamecraft_project::locale::Catalog) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(pack)
            .join("project");
        let mut own: Vec<Arc<Menu>> = std::fs::read_dir(root.join("menus"))
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let text = std::fs::read_to_string(&path).unwrap();
                Arc::new(Menu::parse(&text, &path.to_string_lossy()).unwrap())
            })
            .collect();
        own.sort_by(|a, b| a.id.cmp(&b.id));
        let mut menus = Catalog::engine();
        menus.add_pack(pack, &own);
        let mut files = BTreeMap::new();
        for tag in ["en", "nl-BE"] {
            let path = format!("lang/{tag}.json");
            files.insert(
                path.clone(),
                std::fs::read_to_string(root.join(&path)).unwrap(),
            );
        }
        let tables = gamecraft_project::locale::pack_tables(&files, pack).unwrap();
        let locale = gamecraft_project::locale::Catalog::of_packs(&[tables]);
        (menus, locale)
    }

    /// The menu `id` of a pack as its view in `lang`, with nothing bound and no controls.
    fn pack_view(
        pack: &(Catalog, gamecraft_project::locale::Catalog),
        id: &str,
        lang: &str,
    ) -> MenuView {
        let (menus, locale) = pack;
        let menu = &menus
            .get(id)
            .unwrap_or_else(|| panic!("{id}: {:?}", menus.ids()))
            .menu;
        let mut values = values();
        values.refusal = None;
        values.scroll = 0;
        values.words = locale.table(lang).unwrap_or_default();
        let mut view = menu.view(
            menu.screen(None).unwrap(),
            &values,
            Some(&actions()),
            &(locale, lang.to_string()),
        );
        view.texts = values.words.clone();
        view
    }

    /// What [`paint`] paints, as the texts of its galleys (a wrapped galley's lines joined by
    /// newlines), without a GPU.
    fn painted(view: &MenuView, size: [f32; 2], theme: &Theme) -> Vec<(String, usize)> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let frame = MenuFrame {
            view: Arc::new(view.clone()),
            pointer: None,
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), &frame, size, theme);
        });
        output.textures_delta.clear();
        painted_of(&mut output)
    }

    /// The texts of the shapes a frame painted: each with the number of lines its galley
    /// wrapped to.
    fn painted_of(output: &mut egui::FullOutput) -> Vec<(String, usize)> {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rows.len())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_text_item_wraps_and_keeps_every_word_at_every_text_size_up_to_150_percent() {
        // A start screen like Skyllop's, whose longest rule (64 characters cut it at "life
        // to") is one line at 100 % and two at 150 %, in English and in Flemish Dutch.
        for (lang, rules) in [
            (
                "en",
                "Red bars sweep two slabs: jump over them. A fall costs a life too.",
            ),
            (
                "nl-BE",
                "Rode balken vegen twee platen af: spring erover. Een val kost ook een leven.",
            ),
        ] {
            let text = json!({
                "gamecraft_menu": 1, "id": "start", "screens": [{
                    "title": "Skyllop", "columns": [{"width": 0.8, "items": [
                        {"kind": "text", "id": "rules2", "text": "Gather tokens: the beacon lights at 8 of the 12."},
                        {"kind": "text", "id": "rules3", "text": rules},
                        {"kind": "text", "id": "rules4", "text": "Three lives, one checkpoint, a 2:30 clock."},
                        {"kind": "button", "id": "play", "text": "Play", "act": {"op": "resume"}}
                    ]}],
                    "foot": {"refusal": false, "items": [
                        {"kind": "button", "id": "quit", "text": "Quit", "act": {"op": "quit"}}
                    ]}
                }]
            });
            let menu = Menu::parse(&text.to_string(), "start.json").unwrap();
            let catalog = gamecraft_project::locale::Catalog::engine();
            let mut view = menu.view(
                menu.screen(None).unwrap(),
                &Values::default(),
                None,
                &(&catalog, lang.to_string()),
            );
            view.texts = words("en");
            for scale in [1.0, 1.25, 1.5] {
                let theme = Theme::new(Palette::Default, scale);
                let size = [1280.0, 720.0];
                let placed = place(&view, size, &theme, &measure());
                let row = placed.row("rules3").unwrap();
                // The placed words are the whole line, over as many lines as the words wrap
                // to (measured as the picture lays them out), and the row is as tall.
                assert_eq!(row.text.label, rules, "{lang} {scale}");
                let room = text_room(placed.columns[0].w, placed.caps);
                let lines = measure().lines(rules, placed.caps, room);
                assert_eq!(row.text.label_lines, lines, "{lang} {scale}");
                let line_h = measure().line_height(placed.caps);
                let row_h = placed.caps * ROW_OVER_CAPS;
                assert!(
                    (row.area.h - ((lines - 1) as f32 * line_h + row_h)).abs() < 0.01,
                    "{lang} {scale}: {:?}",
                    row.area
                );
                if scale == 1.5 {
                    assert!(lines > 1, "{lang}: the line wraps at 150 %: {lines}");
                }
                // The items after it start below it, nothing crosses into the foot, and
                // nothing is a problem: the line fits.
                let play = placed.row("play").unwrap().area;
                assert!(play.y >= row.area.y + row.area.h - 0.01, "{lang} {scale}");
                for element in &placed.elements {
                    for row in &element.rows {
                        if element.column.is_some() {
                            assert!(
                                row.area.y + row.area.h <= placed.foot_top + 0.01,
                                "{lang} {scale}: {:?}",
                                row.area
                            );
                        }
                    }
                }
                assert_eq!(placed.problems, Vec::<String>::new(), "{lang} {scale}");
                // What is painted keeps every word: one galley whose lines are joined, and
                // no ellipsis anywhere.
                let texts = painted(&view, size, &theme);
                let drawn = texts
                    .iter()
                    .find(|(t, _)| t == rules)
                    .unwrap_or_else(|| panic!("{lang} {scale}: {rules:?} not among {texts:?}"));
                assert_eq!(
                    drawn.1, lines,
                    "{lang} {scale}: one galley, wrapped as measured"
                );
                assert!(
                    texts.iter().all(|(t, _)| !t.contains('…')),
                    "{lang} {scale}: a line is cut: {texts:?}"
                );
            }
        }
    }

    #[test]
    fn a_line_that_cannot_fit_is_a_problem_of_the_picture_never_a_silent_cut() {
        // A line of many words in a narrow column, then a button, and a word too wide for
        // any column, in a second column: a view as a session works it out (a file's line is
        // at most 128 characters, a bound value's is not).
        use gamecraft_project::menu::{Element, ElementKind, ElementRow};
        let mut long = String::new();
        for i in 0..120 {
            long.push_str(&format!("word{i} "));
        }
        let line = |id: &str, text: String| Element {
            id: id.into(),
            kind: ElementKind::Text,
            setting: None,
            bus: None,
            heading: None,
            text: text.clone(),
            value: None,
            space: None,
            rows: vec![ElementRow {
                id: id.into(),
                text,
                ..ElementRow::default()
            }],
            max_rows: 1,
            min_rows: 1,
            act: None,
        };
        let button = |id: &str, act: serde_json::Value| Element {
            id: id.into(),
            kind: ElementKind::Button,
            setting: None,
            bus: None,
            heading: None,
            text: id.to_string(),
            value: None,
            space: None,
            rows: vec![ElementRow {
                id: id.into(),
                text: id.to_string(),
                act: Some(act),
                ..ElementRow::default()
            }],
            max_rows: 1,
            min_rows: 1,
            act: None,
        };
        let view = MenuView {
            menu: "x".into(),
            screen: "main".into(),
            screens: vec!["main".into()],
            title: "Pack menu".into(),
            widths: vec![0.5, 0.5],
            columns: vec![
                vec![line("note", long), button("play", json!({"op": "resume"}))],
                vec![line(
                    "wide",
                    "SupercalifragilisticexpialidociousSupercalifragilisticexpialidocious".into(),
                )],
            ],
            foot: vec![button("quit", json!({"op": "quit"}))],
            foot_refusal: false,
            profiles: Vec::new(),
            current: String::new(),
            default: None,
            actions: None,
            settings: SettingsView::default(),
            rebinding: None,
            refusal: None,
            scroll: 0,
            quit: false,
            restart: false,
            pause: false,
            texts: words("en"),
            mixer: Vec::new(),
        };
        let theme = Theme::default();
        let size = [1280.0, 720.0];
        let placed = place(&view, size, &theme, &measure());
        // The long line is drawn as far as the foot: its row ends there, the button under it
        // is not drawn, and the sentence says how much the line takes and what was left.
        let note = placed.row("note").unwrap();
        let lines = note.text.label_lines;
        assert!(lines > 10, "{lines}");
        assert!(
            (note.area.y + note.area.h - placed.foot_top).abs() < 0.01,
            "{:?} {:?}",
            note.area,
            placed.foot_top
        );
        assert!(placed.row("play").is_none(), "no room for the button");
        let line_h = measure().line_height(placed.caps);
        let need = (lines - 1) as f32 * line_h + placed.caps * ROW_OVER_CAPS;
        let sentence = placed
            .problems
            .iter()
            .find(|p| p.contains("item \"note\""))
            .unwrap_or_else(|| panic!("{:?}", placed.problems));
        let left = placed.foot_top - (placed.panel.y + placed.caps * TITLE_BAND);
        assert!(
            sentence.contains(&format!("its {lines} wrapped lines take {:.0} px", need))
                && sentence.contains(&format!("{left:.0} px were left"))
                && sentence.contains("at text size 100 %")
                && sentence.contains("shorten the line, or widen the column"),
            "{sentence}"
        );
        // The word too wide for its column is said too, by name.
        let sentence = placed
            .problems
            .iter()
            .find(|p| p.contains("item \"wide\""))
            .unwrap_or_else(|| panic!("{:?}", placed.problems));
        assert!(
            sentence.contains(
                "\"SupercalifragilisticexpialidociousSupercalifragilisticexpialidocious\""
            ) && sentence.contains("shorten the word, or widen the column"),
            "{sentence}"
        );
        assert_eq!(placed.problems.len(), 2, "{:?}", placed.problems);
        // What is painted of the long line is its first lines, whole words, and no ellipsis.
        let texts = painted(&view, size, &theme);
        let shown = texts
            .iter()
            .find(|(t, _)| t.starts_with("word0 "))
            .unwrap_or_else(|| panic!("{texts:?}"));
        // One galley holds every line (the clip hides the rest), and nothing is cut.
        assert_eq!(shown.1, lines, "{lines} lines, drawn {}", shown.1);
        assert!(shown.0.ends_with("word119 "), "{shown:?}");
        assert!(texts.iter().all(|(t, _)| !t.contains('…')), "{texts:?}");
        // Painted, the picture's problems are the layout's.
        let ctx = egui::Context::default();
        let frame = MenuFrame {
            view: Arc::new(view.clone()),
            pointer: None,
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let mut said = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            said = paint(&ui.painter().clone(), &frame, size, &theme);
        });
        output.textures_delta.clear();
        assert_eq!(said, placed.problems);
        // The title, the two lines and Quit: one galley each; the button under the long
        // line is not painted.
        assert_eq!(painted_of(&mut output).len(), 1 + placed.elements.len());
    }

    #[test]
    fn the_example_games_menus_fit_at_every_text_size_up_to_150_percent() {
        // Every menu of the three example games, in both their languages: every item drawn,
        // no line cut, no problem, at 100 % and at 150 %, in a 16:9 window and in a taller one.
        let skyllop = pack("skyllop");
        let courier = pack("courier");
        let stackfall = pack("stackfall");
        for (name, menus, ids) in [
            (
                "skyllop",
                &skyllop,
                &["start", "pause", "won", "gameover", "gameover-time"][..],
            ),
            (
                "courier",
                &courier,
                &["start", "pause", "won", "caught", "lost", "time-up"][..],
            ),
            (
                "stackfall",
                &stackfall,
                &["start", "pause", "won", "gameover"][..],
            ),
        ] {
            for id in ids {
                for lang in ["en", "nl-BE"] {
                    let view = pack_view(menus, id, lang);
                    for scale in [1.0, 1.5] {
                        for size in [[1280.0, 720.0], [1280.0, 800.0]] {
                            let theme = Theme::new(Palette::Default, scale);
                            let placed = place(&view, size, &theme, &measure());
                            assert_eq!(
                                placed.problems,
                                Vec::<String>::new(),
                                "{name} {id} {lang} {scale} {size:?}"
                            );
                            for column in &view.columns {
                                for element in column {
                                    assert!(
                                        placed.element(&element.id).is_some(),
                                        "{name} {id} {lang} {scale} {size:?}: {} is not drawn",
                                        element.id
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
