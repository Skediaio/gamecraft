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
//! `problems`), never silently cut: what fits of it is drawn, its last line says how many
//! more there are, and the sentence says what to do. A button's label is measured the same
//! way and wraps within its column. A column whose items do not all fit, with a list or
//! without, moves by blocks (a block starts at each heading) with the menu's `scroll`.
//! [`paint`] draws exactly those rectangles with egui
//! ([`crate::ui`]) in the words of the view and under the [`Theme`], and the window hit-tests
//! the same ones ([`Placed::hit`]) to turn a click or the wheel into the row's `ui.act`.
//! A screen that is a **card** is laid out twice: once in a panel as tall as the standard
//! one's, to measure what it shows, then in one as tall as that (and a gap over its foot),
//! centred on the picture (`docs/design/ui.md`, *A card*; 2026-12-19). A **score** is a row
//! a side, its marks drawn with two images of the pack ([`images`]) or dots when a picture
//! was not handed one; a **tint** colours the band of the title; a **field** is a text field a
//! person types into and an agent sets (2026-12-20).

use crate::inventory::{
    Area, ListWindow, MAX_CHARS, text_at, text_capped, text_right, text_right_cut, text_sentence,
    text_wrapped, title_at,
};
use crate::panel::MIN_BESIDE;
use crate::theme::Theme;
use crate::ui::{Face, font_id};
use egui::Color32;
use gamecraft_project::Palette;
use gamecraft_project::menu::{
    Element, ElementKind, HelpPlace, MenuView, Setting, Target, Tone, rows_shown,
};
use gamecraft_project::menu_style::{Align, ButtonLook};
use gamecraft_project::palette::{Chrome, Role};
use std::cmp::Ordering;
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
    /// How wide `text` is on one line in the font of the titles, pixels.
    fn title_width(&self, text: &str, caps: f32) -> f32;
}

/// [`Measure`] with the fonts of an egui context: the renderer's default ones, so a window
/// can lay a menu out for its hit test without a painter (the fonts are there before the
/// first frame). When pack fonts come, the renderer hands its own context.
#[derive(Clone, PartialEq)]
pub struct EguiMeasure(pub egui::Context);

impl EguiMeasure {
    /// The renderer's fonts with a pack's over them, the bytes of the body's and of the
    /// titles' ([`crate::WorldRenderer::set_fonts`]): what a host without a picture measures a
    /// menu with. A file that is no font leaves the engine's.
    pub fn with_fonts(body: Option<&[u8]>, title: Option<&[u8]>) -> EguiMeasure {
        let mut ui = crate::ui::Ui::new();
        if body.is_some() {
            ui.set_pack_fonts(body.map(|b| ("body", b)), title.map(|t| ("title", t)))
                .ok();
        }
        EguiMeasure(ui.context())
    }
}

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

    fn title_width(&self, text: &str, caps: f32) -> f32 {
        self.layout_no_wrap(
            text.to_owned(),
            font_id(Face::Title, caps),
            Color32::PLACEHOLDER,
        )
        .size()
        .x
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

    fn title_width(&self, text: &str, caps: f32) -> f32 {
        let title = font_id(Face::Title, caps);
        self.0
            .fonts_mut(|f| f.layout_no_wrap(text.to_owned(), title, Color32::PLACEHOLDER))
            .size()
            .x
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
/// The title's words over the capitals.
const TITLE_CAPS: f32 = 1.5;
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
/// A button's words start this far in from its left edge, in capitals, and wrap within what
/// is left before as much at its right.
const BUTTON_PAD: f32 = 0.6;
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
/// A row with its value (a style's `value_rows`, 2026-12-23): the share of the row its name
/// may take beside a slider's track, the room of the slider's value at the right in capitals,
/// and the most lines a row's name and value take together.
const VALUE_NAME: f32 = 0.5;
const VALUE_ROOM: f32 = 4.8;
const VALUE_LINES: usize = 8;
/// The swatches of a palette at the right of its row, in capitals.
const VALUE_SWATCHES: f32 = 1.5;
/// The row of tabs under the title (2026-12-23), in capitals: the band it takes, a tab's
/// height, the padding at each side of its words, the room of the arrow at each end when not
/// all fit, and the line under the open one.
const TAB_BAND: f32 = 2.7;
const TAB_ROW: f32 = 2.1;
const TAB_PAD: f32 = 0.8;
const TAB_MORE: f32 = 1.8;
const TAB_MARK: f32 = 0.16;
/// The help over the foot (2026-12-23): its words over the capitals, the padding of its band
/// in capitals, and the most lines it takes.
const HELP_CAPS: f32 = 0.85;
const HELP_PAD: f32 = 0.5;
const HELP_LINES: usize = 4;
/// The panel: its margins, as a share of the picture.
const PANEL: [f32; 4] = [0.08, 0.06, 0.84, 0.88];
/// A card's width over the picture's height (never wider than the panel's share of the
/// picture, [`PANEL`]): a result, a game over, is read at a glance, not across the screen.
const CARD_WIDTH: f32 = 0.8;
/// The side of a score's mark over a row's height, and the gap between two marks in capitals.
const SCORE_MARK: f32 = 0.82;
const SCORE_MARK_GAP: f32 = 0.45;
/// A text field's row (2026-12-20): the gap between its label and its box and the padding
/// within the box, in capitals ([`crate::panel::GAP`], [`crate::panel::BOX_PAD`]), the box's
/// height in capitals, its fill of black, and its strokes: a frame, the ring of a focused
/// field and its caret ([`crate::panel::FRAME`], [`crate::panel::RING`],
/// [`crate::panel::CARET`]), as the game master's panel draws one.
const FIELD_GAP: f32 = 0.7;
const FIELD_PAD: f32 = 0.5;
const FIELD_OVER_CAPS: f32 = 1.8;
const FIELD_BLACK: f32 = 0.35;
const FIELD_FRAME: f32 = 1.0;
const FIELD_RING: f32 = 1.5;
const FIELD_CARET: f32 = 1.2;
/// A colour of a tint brighter than this (its luminance) takes a dark ink for the title.
const TINT_LIGHT: f64 = 0.3;
const INK_DARK: [f64; 4] = [0.07, 0.07, 0.09, 1.0];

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
    /// The tabs drawn, each its place in [`MenuView::tabs`], and the arrow at each end that
    /// says there are more on that side; empty and `None` on a screen that is no tab.
    pub tabs: Vec<PlacedTab>,
    pub tabs_before: Option<Area>,
    pub tabs_after: Option<Area>,
    /// The band of the help over the foot (no height when the screen shows none there).
    pub help: Area,
    /// The refusal line (no height when none is shown).
    pub refusal: Area,
    /// The bindings list: how many rows it has, the first drawn, how many fit.
    pub list: ListWindow,
    /// The first column without a list, in blocks (a block starts at the first item and at
    /// each item with a heading): how many blocks it has, the first drawn, how many fit from
    /// the top. The menu's `scroll` moves them where they do not all fit.
    pub blocks: ListWindow,
    /// The scroll it is laid out at: the menu's own, or the one that shows the row the keys
    /// selected ([`MenuView::follow`]).
    pub scroll: u32,
    /// How far the menu's scroll goes before everything it can reach is in view: the farthest
    /// of the bindings list (its rows past the ones that fit) and of each column that does
    /// not fit whole (its blocks); 0 when nothing scrolls.
    pub scroll_max: usize,
    /// Whether a column of more than two pages moves by one block for each step of the scroll:
    /// a longer step goes past some of its blocks.
    pub blockwise: bool,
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

/// A tab as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedTab {
    /// Its place in [`MenuView::tabs`].
    pub index: usize,
    pub area: Area,
}

/// What a point of the picture is on the row of tabs ([`Placed::tab_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabHit {
    /// A tab: its place in [`MenuView::tabs`].
    Tab(usize),
    /// The arrow that says there are more before: the tab before the open one.
    Before,
    /// The arrow at the other end: the next one.
    After,
}

/// A row as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedRow {
    pub id: String,
    pub area: Area,
    pub index: usize,
    /// The words of a bindings row, and of a row with its value ([`Element::name`]), as they
    /// are drawn ([`RowText`]); empty for any other row.
    pub text: RowText,
    /// Where the knob of a slider drawn as a row with its value travels, from silence to full;
    /// `None`: a slider's own ([`slider_track`]), or no slider.
    pub track: Option<(f32, f32)>,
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

    /// The tab a point of the picture is on, or the arrow that says there are more.
    pub fn tab_at(&self, at: [f32; 2]) -> Option<TabHit> {
        let on = |area: &Option<Area>| area.is_some_and(|a| a.contains(at));
        if on(&self.tabs_before) {
            return Some(TabHit::Before);
        }
        if on(&self.tabs_after) {
            return Some(TabHit::After);
        }
        self.tabs
            .iter()
            .find(|t| t.area.contains(at))
            .map(|t| TabHit::Tab(t.index))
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
        // A slider's row is named by its bus, whatever the id of its item.
        let row = self
            .elements
            .iter()
            .filter(|e| e.kind == ElementKind::Slider)
            .filter_map(|e| e.rows.first())
            .find(|row| row.id == bus)?;
        let area = &row.area;
        if !area.contains(at) {
            return None;
        }
        let (x0, x1) = row.track.unwrap_or_else(|| slider_track(area, self.caps));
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
/// split. A key of several words wider than its line, even shrunk, goes on at a word on the
/// next one (2026-12-23), its line without the separator. Another key wider than its line is
/// shrunk to stay whole, down to [`KEYS_SHRINK_MIN`] of the capitals; one still wider is cut
/// between characters, with an ellipsis. At most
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
    // The lines, each with whether it ends with a whole key.
    let mut lines: Vec<(Vec<&str>, bool)> = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let more = i + 1 < keys.len();
        if !line.is_empty() {
            let mut with_it = line.clone();
            with_it.push(key.as_str());
            if measure.width(&words_of(&with_it, more), caps) <= wrap_w {
                line = with_it;
                continue;
            }
            lines.push((std::mem::take(&mut line), true));
        }
        let mut rest = key.as_str();
        while fit_size(measure, &words_of(&[rest], more), caps, wrap_w).is_none() {
            // The most words that fit, at least one.
            let fitting = |at: &usize| {
                rest.get(..*at)
                    .is_some_and(|words| measure.width(words, caps) <= wrap_w)
            };
            let breaks: Vec<usize> = rest.match_indices(' ').map(|(at, _)| at).collect();
            let at = breaks.iter().rev().copied().find(fitting);
            let Some((words, after)) = at
                .or(breaks.first().copied())
                .and_then(|at| rest.split_at_checked(at))
            else {
                break;
            };
            lines.push((vec![words], false));
            rest = after.trim_start();
        }
        line.push(rest);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push((line, true));
    }
    let cut = lines.len() > max_lines;
    if cut {
        lines.truncate(max_lines);
    }
    let mut out: Vec<KeysLine> = Vec::new();
    for (i, (line, whole)) in lines.iter().enumerate() {
        let last = i + 1 == lines.len();
        let joined = line.join(" / ");
        let mut words = if last || !whole {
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

/// The room at the right of a value row that is not its words' (a palette's swatches).
fn value_extra(e: &Element, caps: f32) -> f32 {
    if e.setting == Some(Setting::Palette) {
        caps * VALUE_SWATCHES
    } else {
        0.0
    }
}

/// The words of a row with its value ([`Element::name`]) in a column `w` pixels wide, and
/// for a slider where its track is from the row's left edge: the name at the left and the
/// value at the right on one line where they fit, else the name over more lines and the value
/// under it, as a row of the controls does ([`row_text`]). A slider keeps the right half for
/// its track and its value; a name that does not go beside them has them under it.
fn value_row(
    measure: &dyn Measure,
    view: &MenuView,
    e: &Element,
    w: f32,
    caps: f32,
) -> (RowText, Option<(f32, f32)>) {
    let name = e.name.as_deref().unwrap_or_default();
    if e.kind != ElementKind::Slider {
        let row = gamecraft_project::menu::ElementRow {
            text: name.to_string(),
            keys: vec![e.text.clone()],
            ..Default::default()
        };
        let w = w - value_extra(e, caps);
        return (
            row_text(measure, view, &row, false, w, caps, VALUE_LINES),
            None,
        );
    }
    let pad = caps * ROW_PAD;
    let end = (w - caps * VALUE_ROOM).max(pad);
    let beside = (w * VALUE_NAME - pad - caps * KEYS_GAP).max(0.0);
    let widest = name
        .split_whitespace()
        .map(|word| measure.width(word, caps))
        .fold(0.0, f32::max);
    let lines = measure.lines(name, caps, beside);
    if widest <= beside && lines <= 2 {
        let words = RowText {
            label: name.to_string(),
            label_lines: lines,
            keys: Vec::new(),
            one_line: lines == 1,
        };
        return (words, Some((w * VALUE_NAME, end.max(w * VALUE_NAME))));
    }
    let inner = (w - pad * 2.0).max(0.0);
    let label = label_cut(measure, name, caps, inner, VALUE_LINES - 1);
    let words = RowText {
        label_lines: measure.lines(&label, caps, inner).clamp(1, VALUE_LINES - 1),
        label,
        // The line of the track and the value.
        keys: vec![KeysLine {
            text: String::new(),
            size: 1.0,
        }],
        one_line: false,
    };
    (words, Some((pad, end)))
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
    /// What the window adds to the view: the row held down, the time, the fade, the notice.
    pub look: FrameLook,
}

/// What a frame of a menu shows beyond its view (2026-12-22): the window's, or a preview's.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameLook {
    /// The row the pointer's button is held down on: drawn pressed.
    pub pressed: Option<Target>,
    /// Seconds since the menu opened, for the busy dots; 0 in a still picture (all three).
    pub time_s: f64,
    /// How far the screen has faded in, 0 to 1 (1: whole; a still picture's).
    pub opacity: f32,
    /// Whether the view's notice is shown (a window shows it for the style's `notice_s`).
    pub notice: bool,
}

impl Default for FrameLook {
    fn default() -> FrameLook {
        FrameLook {
            pressed: None,
            time_s: 0.0,
            opacity: 1.0,
            notice: false,
        }
    }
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
/// foot's buttons (at the bottom of the last column, the last at the bottom). Every row is
/// one [`ROW_OVER_CAPS`] tall over the capitals, which grow with the text size of `theme`,
/// and a row whose words wrap is as tall as its lines; a column's lists share the rows its
/// other items leave above the foot (see the module); nothing crosses into the foot. The
/// bindings rows are measured with `measure` ([`Measure`]): a row whose label and keys do
/// not fit on one line takes the label over more lines and the keys over lines below them
/// ([`row_text`]), and its words are the placed ones ([`PlacedRow::text`]). A `text` item
/// and a button's label are measured the same way ([`text_row`]): they wrap at a word within
/// their column and their row is as tall as their lines.
///
/// **A column that does not fit scrolls** (2026-12-06). A column shows everything from the
/// top when it fits, its lists giving way first as they always did. When even that does not
/// fit, its items are **blocks** and the menu's `scroll` moves them: from the top while it is
/// 0, else by the scroll up to the first block from which all the rest fit, so its last
/// block is reached at every size (a column of more than two pages block by block, so none
/// between is passed: [`Placed::blockwise`]); a column with a list scrolls as one without
/// ([`Placed::scroll_max`] says how far the scroll goes). A block starts at the first item
/// and at each item with a heading (a heading stays over what it names, up to the next
/// heading). A block too tall for the column even alone has its items drawn one by one as
/// far as the foot, a `text` item cut there ends with how many lines are left ([`paint`]),
/// and what it left below is a problem of the picture ([`Placed::problems`]), since no scroll
/// reaches it: with a word wider than its column, never a silent cut.
/// The items of block `b` of a column: from its start to the next block's.
fn members<'a>(items: &'a [ItemBox<'a>], starts: &[usize], b: usize) -> &'a [ItemBox<'a>] {
    let from = starts.get(b).copied().unwrap_or(0);
    let to = starts.get(b + 1).copied().unwrap_or(items.len());
    items.get(from..to).unwrap_or(&[])
}

pub fn place(view: &MenuView, size: [f32; 2], theme: &Theme, measure: &dyn Measure) -> Placed {
    let at = |scroll: u32| place_at(view, size, theme, measure, scroll);
    let placed = at(view.scroll);
    match followed(view, &placed, &at) {
        Some(scroll) if scroll != view.scroll => at(scroll),
        _ => placed,
    }
}

/// A row of a column: its element's place among the column's items, and its own among the
/// element's rows.
type RowAt = (usize, usize);

/// Where the row `at` of the column `column` is against what `placed` draws of it: `Equal`
/// drawn, `Less` above it, `Greater` below it.
fn stands(placed: &Placed, column: usize, at: RowAt) -> Ordering {
    let drawn = || placed.elements.iter().filter(|e| e.column == Some(column));
    let above = match drawn().find(|e| e.index == at.0) {
        // A list draws the rows its window has.
        Some(element) => {
            if element.rows.iter().any(|r| r.index == at.1) {
                return Ordering::Equal;
            }
            element.rows.first().is_some_and(|r| r.index > at.1)
        }
        None => drawn().next().is_some_and(|e| e.index > at.0),
    };
    if above {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

/// The scroll that shows the row the keys or the pad selected: the nearest to the menu's own,
/// or as it is where the row's column is drawn whole. On the first row a column can select it
/// goes to the top of the column where the row is still drawn there, and on the last to its
/// end: the texts beyond them hold no row to go to. `None` where no scroll shows it.
fn followed(view: &MenuView, placed: &Placed, at: &dyn Fn(u32) -> Placed) -> Option<u32> {
    let target = view.selected.as_ref().filter(|_| view.follow)?;
    let (column, index) = view.columns.iter().enumerate().find_map(|(c, items)| {
        let index = items.iter().position(|e| e.id == target.element)?;
        Some((c, index))
    })?;
    let items = view.columns.get(column)?;
    let row: RowAt = (index, target.row);
    let last_row = |i: usize| items.get(i).map_or(0, |e| e.rows.len().saturating_sub(1));
    let whole = items.iter().enumerate().all(|(i, item)| {
        item.rows.is_empty()
            || [0, last_row(i)]
                .iter()
                .all(|r| stands(placed, column, (i, *r)).is_eq())
    });
    if whole {
        return None;
    }
    let most = u32::try_from(placed.scroll_max).unwrap_or(u32::MAX);
    let from = view.scroll.min(most);
    // What is drawn goes down the column with the scroll, so the nearest is found by halves:
    // the lowest scroll of `low..high` where the row stands so, or `high`.
    let lowest = |mut low: u32, mut high: u32, wanted: RowAt, so: fn(Ordering) -> bool| {
        while low < high {
            let middle = low + (high - low) / 2;
            if so(stands(&at(middle), column, wanted)) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        low
    };
    let nearest = |wanted: RowAt| -> Option<u32> {
        let scroll = match stands(placed, column, wanted) {
            Ordering::Equal => return Some(from),
            Ordering::Greater => lowest(from, most, wanted, Ordering::is_le),
            // The last scroll before the row is gone above.
            Ordering::Less => lowest(0, from, wanted, Ordering::is_lt).saturating_sub(1),
        };
        stands(&at(scroll), column, wanted)
            .is_eq()
            .then_some(scroll)
    };
    let targets = view.targets();
    let of_column: Vec<&Target> = targets
        .get(column)?
        .iter()
        .filter(|t| items.iter().any(|e| e.id == t.element))
        .collect();
    let end = if of_column.first() == Some(&target) {
        Some((0, 0))
    } else if of_column.last() == Some(&target) {
        let last = items.len().saturating_sub(1);
        Some((last, last_row(last)))
    } else {
        None
    };
    end.and_then(nearest)
        .filter(|scroll| stands(&at(*scroll), column, row).is_eq())
        .or_else(|| nearest(row))
}

/// [`place`] at one scroll, whatever is selected.
fn place_at(
    view: &MenuView,
    size: [f32; 2],
    theme: &Theme,
    measure: &dyn Measure,
    scroll: u32,
) -> Placed {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return Placed {
            size,
            caps: 0.0,
            panel: Area::default(),
            columns: Vec::new(),
            elements: Vec::new(),
            tabs: Vec::new(),
            tabs_before: None,
            tabs_after: None,
            help: Area::default(),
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
            scroll,
            scroll_max: 0,
            blockwise: false,
            row_lines: 0,
            foot_top: 0.0,
            problems: Vec::new(),
        };
    }
    let mut placed = place_in(view, size, theme, measure, panel_of(view, size), scroll);
    if view.card {
        // **A card**: what the columns show whole is measured in the first layout, from
        // under the title band to the lowest row of each (a heading's band counts), and the
        // panel is laid out again as tall as that, a foot's gap over the foot. What did not
        // fit even the tall panel keeps that panel's height: a card never cuts to be short.
        let caps = placed.caps;
        let full = placed.panel;
        let lists_top = full.y + caps * head_band(view);
        let mut shown_to = lists_top;
        for element in &placed.elements {
            if element.column.is_none() {
                continue;
            }
            if let Some(heading) = &element.heading {
                shown_to = shown_to.max(heading.y + heading.h);
            }
            if let Some(row) = element.rows.last() {
                shown_to = shown_to.max(row.area.y + row.area.h);
            }
        }
        let room = placed.foot_top - lists_top;
        let wanted = (shown_to - lists_top + caps * FOOT_GAP).min(room);
        let h = full.h - (room - wanted);
        let card = Area {
            x: full.x,
            y: ((size[1] - h) * 0.5).max(0.0),
            w: full.w,
            h,
        };
        placed = place_in(view, size, theme, measure, card, scroll);
    }
    placed
}

/// What is over the columns, in capitals: the title's band, and the tabs' on a screen that is
/// one.
fn head_band(view: &MenuView) -> f32 {
    if view.tabs.is_empty() {
        TITLE_BAND
    } else {
        TITLE_BAND + TAB_BAND
    }
}

/// The row of tabs in `room`: every tab as wide as its words, from the left. When they do not
/// all fit, an arrow at each end that has more, and between them the tabs round the open one:
/// it and the next one where there is room, and as many before it as fit. The tabs drawn, the
/// arrows, and the words that are wider than the row even alone.
fn place_tabs(
    view: &MenuView,
    room: Area,
    caps: f32,
    measure: &dyn Measure,
) -> (Vec<PlacedTab>, [Option<Area>; 2], Option<String>) {
    let widths: Vec<f32> = view
        .tabs
        .iter()
        .map(|t| measure.width(&t.text, caps) + caps * TAB_PAD * 2.0)
        .collect();
    let n = widths.len();
    let width_of = |from: usize, to: usize| -> f32 {
        widths.get(from..to).unwrap_or_default().iter().sum::<f32>()
    };
    let all = width_of(0, n) <= room.w;
    let more = if all { 0.0 } else { caps * TAB_MORE };
    let inner = (room.w - more * 2.0).max(0.0);
    let open = view.tabs.iter().position(|t| t.open).unwrap_or(0);
    let (mut first, mut last) = (0, n);
    if !all {
        let shown_to = (open + 2).min(n);
        while first < open && width_of(first, shown_to) > inner {
            first += 1;
        }
        last = first + 1;
        while last < n && width_of(first, last + 1) <= inner {
            last += 1;
        }
    }
    let mut x = room.x + more;
    let mut tabs = Vec::new();
    for index in first..last {
        let w = widths.get(index).copied().unwrap_or(0.0).min(inner);
        tabs.push(PlacedTab {
            index,
            area: Area { x, w, ..room },
        });
        x += w;
    }
    let before = (first > 0).then_some(Area { w: more, ..room });
    let after = (last < n).then_some(Area {
        x: room.x + room.w - more,
        w: more,
        ..room
    });
    let wide = widths
        .get(open)
        .filter(|w| **w > inner + 0.01)
        .and(view.tabs.get(open))
        .map(|t| t.text.clone());
    (tabs, [before, after], wide)
}

/// The panel of a screen on a picture of `size` pixels: the standard one ([`PANEL`]); a
/// card's is [`CARD_WIDTH`] over the picture's height, never wider than the standard one,
/// centred from left to right, and as tall as the standard one's room until [`place`] has
/// measured what the screen shows.
fn panel_of(view: &MenuView, size: [f32; 2]) -> Area {
    let card = view.card;
    // The style's panel (2026-12-22), shares of the picture; the engine's otherwise.
    let rect = view.style.panel_rect.map_or(PANEL, |r| {
        [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32]
    });
    let w = if card {
        (CARD_WIDTH * size[1]).min(rect[2] * size[0])
    } else {
        rect[2] * size[0]
    };
    let x = if card {
        rect[0] * size[0] + (rect[2] * size[0] - w) * 0.5
    } else {
        rect[0] * size[0]
    };
    Area {
        x,
        y: rect[1] * size[1],
        w,
        h: rect[3] * size[1],
    }
}

/// [`place`] on a picture of `size` pixels with the panel `panel` given.
fn place_in(
    view: &MenuView,
    size: [f32; 2],
    theme: &Theme,
    measure: &dyn Measure,
    panel: Area,
    scroll: u32,
) -> Placed {
    // The style's size of the words multiplies the player's text size.
    let words = view
        .style
        .text_size
        .map_or(1.0, |t| t as f32)
        .clamp(0.5, 2.0);
    let caps = CAPS * theme.ui_scale.max(0.5) * size[1] * words;
    let percent = (theme.ui_scale.max(0.5) * 100.0).round() as u32;
    let row_h = caps * ROW_OVER_CAPS;
    let heading_h = caps * HEADING_CAPS;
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
    let refusal_shown = view.foot_refusal_line().is_some();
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
    // The help over the foot: a band as tall as the longest help of the screen, so the rows
    // stay where they are from one to the next.
    let mut problems = Vec::new();
    let mut help = Area {
        y: foot_top,
        h: 0.0,
        ..across
    };
    if view
        .help
        .as_ref()
        .is_some_and(|h| h.place == HelpPlace::Foot)
    {
        let words_w = across.w - caps * HELP_PAD * 2.0;
        let mut lines = 0;
        for e in view.columns.iter().flatten().chain(&view.foot) {
            let Some(words) = e.help.as_deref().filter(|w| !w.is_empty()) else {
                continue;
            };
            let takes = measure.lines(words, caps * HELP_CAPS, words_w);
            if takes > HELP_LINES {
                problems.push(format!(
                    "menu {}, screen {}, item {:?}: its help takes {takes} lines over the foot \
                     at text size {percent} %, and {HELP_LINES} are shown; shorten it, or give \
                     the screen \"help\": {{\"column\": 0}}",
                    view.menu, view.screen, e.id
                ));
            }
            lines = lines.max(takes.min(HELP_LINES));
        }
        if lines > 0 {
            let h = lines as f32 * measure.line_height(caps * HELP_CAPS) + caps * HELP_PAD * 2.0;
            help = Area {
                y: foot_top - h,
                h,
                ..across
            };
        }
    }
    let foot_top = if help.h > 0.0 {
        help.y - caps * BOTTOM_MARGIN
    } else {
        foot_top
    };
    let title_caps = caps * view.style.title_size.map_or(TITLE_CAPS, |t| t as f32);
    let title_w = measure.title_width(&view.title, title_caps);
    // The room its painter cuts it at.
    let title_room = pw;
    if title_w > title_room || view.title.chars().count() > MAX_CHARS {
        problems.push(format!(
            "menu {}, screen {}: the title {:?} is wider than the panel ({title_w:.0} px in \
             {title_room:.0} px) at text size {percent} %; it is cut with \"...\"; shorten the \
             title, make the style's title_size smaller, or widen the panel",
            view.menu, view.screen, view.title
        ));
    }
    let (tabs, [tabs_before, tabs_after], wide_tab) = if view.tabs.is_empty() {
        (Vec::new(), [None, None], None)
    } else {
        let room = Area {
            y: py + caps * TITLE_BAND,
            h: caps * TAB_ROW,
            ..across
        };
        place_tabs(view, room, caps, measure)
    };
    if let Some(words) = wide_tab {
        problems.push(format!(
            "menu {}, screen {}: the words of its tab {words:?} are wider than the row of tabs at \
             text size {percent} %; they are cut with \"...\"; give the screen a shorter `tab`",
            view.menu, view.screen
        ));
    }
    let lists_top = py + caps * head_band(view);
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
    let mut scroll_max = 0usize;
    let mut blockwise = false;
    let mut row_lines = 0usize;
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
        // A button's label wraps in its column from where its words start, a padding of
        // [`BUTTON_PAD`] capitals at each side ([`text_room`] takes the text item's own).
        let button_row =
            |text: &str| text_row(measure, text, col.w - caps * (BUTTON_PAD - TEXT_PAD), caps);
        let height_of = |e: &Element| match e.kind {
            // No taller than the column, so that it is there at every text size.
            ElementKind::Image => (caps * e.height.unwrap_or_default() as f32).clamp(
                row_h,
                (foot_top - lists_top - caps * HEADING_CAPS * 2.0).max(row_h),
            ),
            _ if e.name.is_some() => value_row(measure, view, e, col.w, caps)
                .0
                .height(measure, caps),
            ElementKind::Slider => slider_h,
            ElementKind::Text => text_row(measure, &text_of(e), col.w, caps).height(measure, caps),
            ElementKind::Button => button_row(&e.text).height(measure, caps),
            _ => row_h,
        };
        // Each item with what the layout needs of it: the gap before it (its own `space`,
        // else the layout's before a heading; none before the first), what it takes without
        // its rows, its list's least rows, and what it keeps.
        let mut items: Vec<ItemBox> = Vec::new();
        for (i, e) in elems.iter().enumerate() {
            let text = if e.name.is_some() {
                Some(value_row(measure, view, e, col.w, caps).0)
            } else if e.kind == ElementKind::Text {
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
        for it in &items {
            let words_room = if it.e.name.is_some() {
                (col.w - value_extra(it.e, caps) - caps * ROW_PAD * 2.0).max(0.0)
            } else if it.e.kind == ElementKind::Text {
                text_room(col.w, caps)
            } else {
                continue;
            };
            let Some(words) = it.texts.first() else {
                continue;
            };
            if words.keys.iter().any(|k| k.text.ends_with('\u{2026}'))
                && !it.e.text.ends_with('\u{2026}')
            {
                problems.push(format!(
                    "menu {}, screen {}, item {:?}: its value {:?} is wider than its column at \
                     text size {percent} %; it is cut with \"...\"; widen the column",
                    view.menu, view.screen, it.e.id, it.e.text
                ));
            }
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
        // The blocks of the column: one starts at its first item and at each item with a
        // heading, which stays over what it names up to the next heading (the settings
        // column's four sliders under their heading are one). The menu's `scroll` moves the
        // blocks where the column does not fit.
        let has_list = items.iter().any(|it| it.e.is_list());
        let mut block_of = vec![0usize; items.len()];
        let mut starts: Vec<usize> = Vec::new();
        for (i, it) in items.iter().enumerate() {
            if i == 0 || it.e.heading.is_some() || it.e.name.is_some() {
                starts.push(i);
            }
            if let Some(b) = block_of.get_mut(i) {
                *b = starts.len().saturating_sub(1);
            }
        }
        let total = starts.len();
        // Whether everything fits from the top, its lists giving way first as they do when
        // all is drawn: a list that would get fewer rows than its `min_rows` gives way
        // (the bindings never do), and what is kept takes its heading and its least rows.
        let later_least = |items: &[ItemBox], kept: &[bool]| -> Vec<usize> {
            // What the lists after each item need at least, with the lists `kept` only.
            let mut later = 0usize;
            let mut out = vec![0usize; items.len()];
            for (i, it) in items.iter().enumerate().rev() {
                if let Some(l) = out.get_mut(i) {
                    *l = later;
                }
                if it.e.is_list() && kept.get(i).copied().unwrap_or(false) {
                    later = later.saturating_add(it.min);
                }
            }
            out
        };
        let all_kept = vec![true; items.len()];
        // The rows that were left for each list that gives way when the column is drawn from
        // the item `from` on, with no gap before it; `None`: it is kept.
        let gives_way = |items: &[ItemBox], from: usize| -> Vec<Option<usize>> {
            let later_min = later_least(items, &all_kept);
            let drawn = || items.iter().enumerate().skip(from);
            let fixed: f32 = drawn()
                .map(|(i, it)| it.fixed + if i == from { 0.0 } else { it.gap })
                .sum();
            let mut left = room(fixed);
            let mut out = vec![None; items.len()];
            for (i, it) in drawn().filter(|(_, it)| it.e.is_list()) {
                if it.e.rows.is_empty()
                    || (left.saturating_sub(later_min.get(i).copied().unwrap_or(0)) < it.min
                        && it.e.kind != ElementKind::Bindings)
                {
                    if let Some(o) = out.get_mut(i) {
                        *o = Some(left);
                    }
                } else {
                    left = left.saturating_sub(it.min);
                }
            }
            out
        };
        let gave_way = gives_way(&items, 0);
        // What each item takes at its least once the lists gave way: a list keeps its
        // heading and its least rows (a row of the bindings).
        let least = |items: &[ItemBox], i: usize| -> f32 {
            let Some(it) = items.get(i).or_else(|| items.first()) else {
                return 0.0;
            };
            if !it.e.is_list() || gave_way.get(i).copied().flatten().is_some() {
                it.fixed
            } else if it.e.kind == ElementKind::Bindings {
                it.fixed + row_h
            } else {
                it.fixed + it.min as f32 * row_h
            }
        };
        // The block's least height, the gaps between its members included.
        let block_height = |items: &[ItemBox], b: usize| -> f32 {
            members(items, &starts, b)
                .iter()
                .enumerate()
                .map(|(j, it)| {
                    let index = starts.get(b).copied().unwrap_or(0) + j;
                    least(items, index) + if j == 0 { 0.0 } else { it.gap }
                })
                .sum()
        };
        // The blocks from `first` to the last fit, the gaps between them included.
        let fits_from = |items: &[ItemBox], first: usize| -> bool {
            let mut height = 0.0;
            for b in first..total {
                if b > first {
                    height += members(items, &starts, b).first().map_or(0.0, |it| it.gap);
                }
                height += block_height(items, b);
            }
            height <= avail + 0.01
        };
        let over = !fits_from(&items, 0);
        // The first block from which all the rest fit is the end of the scroll: a scroll
        // past it shows the end, whatever it counts.
        let end = (0..total)
            .find(|&b| fits_from(&items, b))
            .unwrap_or(total.saturating_sub(1));
        // How many blocks fit from the top: past that the scroll moves the column (its
        // last block is reached with one notch, whatever the scroll then is).
        let mut fits_top = 0;
        let mut used = 0.0;
        for b in 0..total {
            let gap = if b == 0 {
                0.0
            } else {
                members(&items, &starts, b).first().map_or(0.0, |it| it.gap)
            };
            if used + gap + block_height(&items, b) > avail + 0.01 {
                break;
            }
            used += gap + block_height(&items, b);
            fits_top += 1;
        }
        // A column of more than two pages goes block by block, since a jump to its end would
        // pass the blocks between that and what the top shows (its first block, at least).
        let by_block = over && end > fits_top.max(1);
        blockwise |= by_block;
        let from = (scroll as usize).min(total.saturating_sub(1));
        let first = if !over || from == 0 {
            0
        } else if by_block {
            from
        } else {
            from.max(end)
        };
        if over {
            scroll_max = scroll_max.max(total.saturating_sub(1));
        }
        if !has_list && blocks.total == 0 {
            blocks = ListWindow {
                first,
                total,
                fits: fits_top,
            };
        }
        // What is drawn: the items of the blocks from `first`, with no gap before the first
        // of them. The lists share what is left as they do from the top, among these only.
        let shown: Vec<usize> = (0..items.len())
            .filter(|i| block_of.get(*i).copied().unwrap_or(0) >= first)
            .collect();
        if let Some(it) = shown.first().and_then(|i| items.get_mut(*i)) {
            it.gap = 0.0;
        }
        let dropped = gives_way(&items, starts.get(first).copied().unwrap_or(0));
        for (it, left) in items.iter_mut().zip(&dropped) {
            it.dropped = left.is_some();
        }
        for (i, it) in items.iter().enumerate() {
            let Some(left) = dropped.get(i).copied().flatten() else {
                continue;
            };
            // One that is drawn once the column's scroll has its block at the top is no
            // fault, as a line below the foot is none.
            let block = block_of.get(i).copied().unwrap_or(0);
            let is_reached = over
                && (block >= end || by_block && block > 0)
                && gives_way(&items, starts.get(block).copied().unwrap_or(0))
                    .get(i)
                    .is_some_and(Option::is_none);
            if !it.e.rows.is_empty() && !is_reached {
                problems.push(format!(
                    "menu {}, screen {}, item {:?}: the list needs {} rows (its min_rows) and \
                     its column has room for {left} at text size {percent} %; it is not drawn; \
                     lower its min_rows, or give the column more room",
                    view.menu, view.screen, it.e.id, it.min
                ));
            }
        }
        let mut kept = vec![false; items.len()];
        for (i, it) in items.iter().enumerate() {
            if let Some(k) = kept.get_mut(i) {
                *k = !it.dropped;
            }
        }
        let later_min = later_least(&items, &kept);
        let fixed_kept: f32 = shown
            .iter()
            .filter_map(|i| items.get(*i))
            .filter(|it| !it.dropped)
            .map(|it| it.gap + it.fixed)
            .sum();
        // What the lists take so far, in pixels: a list of controls has rows of any height,
        // and fills what is left to the pixel.
        let mut taken = 0.0f32;
        for &i in &shown {
            let left = room(fixed_kept + taken);
            let Some(it) = items.get_mut(i) else {
                continue;
            };
            let e = it.e;
            if it.dropped || !e.is_list() {
                continue;
            }
            let want = e
                .rows
                .len()
                .min(e.max_rows)
                .min(left.saturating_sub(later_min.get(i).copied().unwrap_or(0)));
            if e.kind == ElementKind::Bindings {
                // The bindings fill the column by height (a row that wraps takes more than a
                // row's room), from the menu's scroll; with rows, they never go without one.
                // A row takes as many lines as fit the list's room, its label and its keys
                // together: so the tallest row never crosses into the foot.
                let later = later_min.get(i).copied().unwrap_or(0) as f32 * row_h;
                let budget = (avail - fixed_kept - taken - later).max(0.0);
                let max_lines =
                    (((budget - row_h) / measure.line_height(caps)).floor() as usize + 1).max(1);
                row_lines = max_lines;
                for (j, row) in e.rows.iter().enumerate() {
                    let text = row_text(
                        measure,
                        view,
                        row,
                        view.rebinding.as_deref() == Some(row.id.as_str()),
                        col.w,
                        caps,
                        max_lines,
                    );
                    if let Some(h) = it.heights.get_mut(j) {
                        *h = text.height(measure, caps);
                    }
                    if let Some(t) = it.texts.get_mut(j) {
                        *t = text;
                    }
                }
                let (first_row, count, used) =
                    fit_rows(&it.heights, scroll as usize, budget.max(row_h));
                it.first = first_row;
                it.count = count.max(usize::from(!e.rows.is_empty()));
                taken += used.max(row_h * it.count as f32);
            } else {
                it.count = want;
                taken += it.count as f32 * row_h;
            }
        }
        // What a text item says when it does not fit the room it was reached with: the lines
        // it takes, what was left, and what to do (scroll when the scroll reaches what is
        // below, shorten or widen when it does not). Reached with nothing left, it is not
        // drawn: said so.
        let mut unfits = |it: &ItemBox, left: Option<f32>, reached: bool| {
            let lines = it.texts.first().map_or(1, |t| t.label_lines);
            let advice = if reached {
                "scroll for what is below, or shorten the line, or widen the column"
            } else {
                "shorten the line, or widen the column"
            };
            problems.push(match left {
                Some(left) => format!(
                    "menu {}, screen {}, item {:?}: its {lines} wrapped lines take {:.0} px and \
                     {:.0} px were left above the foot at text size {percent} %; the picture \
                     ends the line with how many more there are; {advice}",
                    view.menu,
                    view.screen,
                    it.e.id,
                    it.fixed,
                    left.max(0.0),
                ),
                None => format!(
                    "menu {}, screen {}, item {:?}: its {lines} wrapped lines take {:.0} px and \
                     nothing was left above the foot at text size {percent} %; it is not \
                     drawn; {advice}",
                    view.menu, view.screen, it.e.id, it.fixed,
                ),
            });
        };
        // The item as it is drawn: its heading and its rows (a list's: those it keeps), or
        // nothing when it gave way.
        let height_drawn = |it: &ItemBox| -> f32 {
            if it.dropped {
                return 0.0;
            }
            if !it.e.is_list() {
                return it.fixed;
            }
            it.fixed
                + match it.e.kind {
                    ElementKind::Bindings => (it.first..(it.first + it.count).min(it.e.rows.len()))
                        .filter_map(|j| it.heights.get(j).copied())
                        .sum::<f32>(),
                    _ => it.count as f32 * row_h,
                }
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
            let shown_rows: Vec<usize> = match e.kind {
                ElementKind::Bindings => (it.first..(it.first + count).min(e.rows.len())).collect(),
                _ if e.is_list() => rows_shown(&e.rows, count),
                _ => (0..e.rows.len()).collect(),
            };
            let mut rows = Vec::new();
            for index in shown_rows {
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
                    track: if e.name.is_some() {
                        value_row(measure, view, e, col.w, caps)
                            .1
                            .map(|(from, to)| (col.x + from, col.x + to))
                    } else {
                        None
                    },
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
            if let Some(r) = drawn.rows.first_mut() {
                r.area.h = (foot_top - r.area.y).max(0.0);
            }
            Some(drawn)
        };
        // Down the column, block by block from `first`: a block that fits whole is drawn;
        // the first one that does not waits for the scroll, its items going in one by one
        // as far as the foot first (so a column is not left empty when its first block is too
        // tall at this text size, and what is below is seen): each that fits whole, a text
        // item cut at the foot with its lines that fit. The rest waits for the scroll too.
        let mut y = lists_top;
        let mut drawn = vec![false; items.len()];
        let mut left_of: Vec<Option<f32>> = vec![None; items.len()];
        let mut cut_at: Option<usize> = None;
        for b in first..total {
            let gap = if b == first {
                0.0
            } else {
                members(&items, &starts, b).first().map_or(0.0, |it| it.gap)
            };
            let height: f32 = members(&items, &starts, b)
                .iter()
                .enumerate()
                .map(|(j, it)| height_drawn(it) + if j == 0 { 0.0 } else { it.gap })
                .sum();
            if y + gap + height > foot_top + 0.01 {
                for (j, it) in members(&items, &starts, b).iter().enumerate() {
                    if it.dropped {
                        continue;
                    }
                    y += if j == 0 { gap } else { it.gap };
                    let h = height_drawn(it);
                    if y + h <= foot_top + 0.01 {
                        elements.push(draw(it, &mut y, it.count, false));
                        if let Some(d) = drawn.get_mut(it.index) {
                            *d = true;
                        }
                    } else {
                        if it.e.kind == ElementKind::Text {
                            if let Some(l) = left_of.get_mut(it.index) {
                                *l = Some(foot_top - y);
                            }
                            let as_far = text_as_far_as_the_foot(it, &mut y);
                            if as_far.is_none() {
                                // Not even its first line: nothing was left.
                                if let Some(l) = left_of.get_mut(it.index) {
                                    *l = None;
                                }
                            }
                            elements.extend(as_far);
                        }
                        cut_at = Some(b);
                        break;
                    }
                }
                break;
            }
            y += gap;
            for (j, it) in members(&items, &starts, b).iter().enumerate() {
                if it.dropped {
                    continue;
                }
                let placed = draw(it, &mut y, it.count, j > 0);
                if it.e.kind == ElementKind::Bindings && list.total == 0 {
                    list = ListWindow {
                        first: placed.rows.first().map_or(0, |r| r.index),
                        total: it.e.rows.len(),
                        fits: placed.rows.len(),
                    };
                }
                elements.push(placed);
                if let Some(d) = drawn.get_mut(it.index) {
                    *d = true;
                }
            }
        }
        // The text items not drawn whole: the one cut at the foot, with what was left above
        // it, and those after it in blocks the scroll reaches (up to the last block from
        // which all the rest fit), not drawn at all. What the scroll leaves out above is no
        // problem.
        for it in &items {
            let block = block_of.get(it.index).copied().unwrap_or(0);
            if it.e.kind == ElementKind::Text
                && !drawn.get(it.index).copied().unwrap_or(false)
                && block >= first
            {
                unfits(it, left_of.get(it.index).copied().flatten(), block <= end);
            }
        }
        // The block the one-by-one pass cut is taller than the room it was drawn in. What
        // it shows when it is at the top of the column is all that is ever seen of it (a
        // scroll on brings the next block to the top, and this one is gone whole), and when
        // it is the last block the scroll reaches, nothing after it either. Said here for
        // what has no sentence of its own (a text item has its lines').
        if let Some(cut) = cut_at {
            let is_drawn = |it: &ItemBox| drawn.get(it.index).copied().unwrap_or(false);
            let says =
                |it: &&ItemBox| !it.dropped && !is_drawn(it) && it.e.kind != ElementKind::Text;
            // The items of the block that fit when it is at the top, one by one.
            let mut y = lists_top;
            let mut seen = 0usize;
            for (j, it) in members(&items, &starts, cut).iter().enumerate() {
                if it.dropped {
                    seen += 1;
                    continue;
                }
                y += if j == 0 { 0.0 } else { it.gap };
                let h = height_drawn(it);
                if y + h <= foot_top + 0.01 {
                    y += h;
                    seen += 1;
                } else {
                    break;
                }
            }
            let in_block: Vec<&ItemBox> = members(&items, &starts, cut)
                .get(seen..)
                .unwrap_or(&[])
                .iter()
                .filter(says)
                .collect();
            let after: Vec<&ItemBox> = if cut >= end {
                items
                    .get(starts.get(cut + 1).copied().unwrap_or(items.len())..)
                    .unwrap_or(&[])
                    .iter()
                    .filter(says)
                    .collect()
            } else {
                Vec::new()
            };
            if !in_block.is_empty() || !after.is_empty() {
                let heading = items
                    .get(starts.get(cut).copied().unwrap_or(0))
                    .and_then(|it| it.e.heading.clone())
                    .unwrap_or_default();
                let named: Vec<String> = in_block
                    .iter()
                    .chain(after.iter())
                    .map(|it| format!("{:?}", it.e.id))
                    .take(8)
                    .collect();
                problems.push(format!(
                    "menu {}, screen {}, column {}: the block under {heading:?} is taller than \
                     the column at text size {percent} %: {} item(s) of it are below the foot \
                     and no scroll reaches them{} ({}); give the items below a heading each (a \
                     heading starts a block the wheel brings into view), or shorten what is \
                     above",
                    view.menu,
                    view.screen,
                    c,
                    in_block.len(),
                    if after.is_empty() {
                        String::new()
                    } else {
                        format!(" and {} in the blocks after it are too", after.len())
                    },
                    named.join(", ")
                ));
            }
        }
    }
    scroll_max = scroll_max.max(list.max_scroll());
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
                track: None,
            }],
        });
    }
    Placed {
        size,
        caps,
        panel,
        columns,
        elements,
        tabs,
        tabs_before,
        tabs_after,
        help,
        refusal,
        list,
        blocks,
        scroll,
        scroll_max,
        blockwise,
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
    element: &Element,
    caps: f32,
    inks: (Color32, Color32, Color32),
) {
    let (text, dim, highlight) = inks;
    let label = element.text.as_str();
    let volume = element.value.unwrap_or(1.0);
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let (x0, x1) = slider_track(area, caps);
    let shown = slider_value(element.shown.as_deref(), volume);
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
    text_right(painter, &shown, (words_right, words_y), caps * 0.8, dim);
    track(painter, (x0, x1), track_y, volume, caps, (dim, highlight));
}

/// The value beside a slider: its own words, else its share of the way in percent.
fn slider_value(shown: Option<&str>, share: f32) -> String {
    shown.map_or_else(
        || format!("{}%", (f64::from(share) * 100.0).round() as u32),
        str::to_string,
    )
}

/// The pack's images a menu's screen draws, each once: the marks of its scores (the lit one
/// and the dark one of each), for the host to hand over before [`paint`], as the HUD's icons
/// are handed over.
pub fn images(view: &MenuView) -> Vec<String> {
    view.images()
}

/// What does not fit on a picture of `size` of the menus in `views` at the text size
/// `ui_scale`, as sentences, each once ([`Placed::problems`]): what `menu.check` adds without
/// drawing anything. A line that is below the foot of a column that scrolls is no fault of a
/// menu and is left out: a picture says it of what it shows.
pub fn fit_problems(
    views: &[MenuView],
    size: [f32; 2],
    ui_scale: f64,
    measure: &dyn Measure,
) -> Vec<String> {
    let theme = Theme::new(Palette::Default, ui_scale);
    let mut out: Vec<String> = Vec::new();
    for view in views {
        for problem in place(view, size, &theme, measure).problems {
            if !out.contains(&problem) && !problem.contains("scroll for what is below") {
                out.push(problem);
            }
        }
    }
    out
}

/// The whole of an image, as egui names a part of a texture.
const WHOLE_IMAGE: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::Pos2::new(1.0, 1.0),
};

/// The part of an image of `image` pixels, from 0 to 1 each way, that covers a place of
/// `place` pixels at the image's own proportions: as much is cut off at one side as at the
/// other.
pub fn covering(place: [f32; 2], image: [f32; 2]) -> egui::Rect {
    let scale = (place[0] / image[0]).max(place[1] / image[1]);
    let half = |place: f32, image: f32| (place / (image * scale) * 0.5).clamp(0.0, 0.5);
    let (x, y) = (half(place[0], image[0]), half(place[1], image[1]));
    if !(x > 0.0 && y > 0.0) {
        return WHOLE_IMAGE;
    }
    egui::Rect::from_min_max(egui::pos2(0.5 - x, 0.5 - y), egui::pos2(0.5 + x, 0.5 + y))
}

/// Where an image of `image` pixels lies whole in `place`, centred, at its own proportions.
fn fitted(place: &Area, image: [f32; 2]) -> egui::Rect {
    let scale = (place.w / image[0]).min(place.h / image[1]);
    let [x, y] = place.centre();
    egui::Rect::from_center_size(
        egui::pos2(x, y),
        egui::vec2(image[0] * scale, image[1] * scale),
    )
}

/// The pack's images a picture hands [`paint`]: by path, the egui texture and the image's
/// size in pixels; `None` for one the picture was not given.
pub type Images<'a> = &'a dyn Fn(&str) -> Option<(egui::TextureId, [f32; 2])>;

/// Draws the menu on the picture: the rest of the picture dimmed, the panel and its rows.
/// `images` gives the texture and the size in pixels of a pack's image by path ([`images`]);
/// a score's mark whose image is not there is a problem of the picture and a dot stands in.
/// What the layout could not draw as the menu's file asks ([`Placed::problems`]), for the
/// picture's `problems`.
pub fn paint(
    painter: &egui::Painter,
    frame: &MenuFrame,
    size: [f32; 2],
    theme: &Theme,
    images: Images<'_>,
) -> Vec<String> {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return Vec::new();
    }
    // A screen fading in is drawn at its opacity (the window's; a still picture's is whole).
    let mut faded = painter.clone();
    let opacity = frame.look.opacity;
    if opacity.is_finite() && opacity < 1.0 {
        faded.multiply_opacity(opacity.max(0.0));
    }
    let painter = &faded;
    let view = &frame.view;
    // The menu takes the pointer unless a confirm dialog is open over it: then the dialog does.
    let card = view.confirm_card();
    let mut problems = paint_view(painter, view, frame, card.is_none(), size, theme, images);
    // What is wrong with the menu's style: the engine's look stood in for it.
    problems.extend(view.style.problems.iter().cloned());
    if let Some(card) = &card {
        problems.extend(paint_view(painter, card, frame, true, size, theme, images));
    }
    if frame.look.notice
        && let Some(notice) = &view.notice
    {
        toast(painter, view, notice, size, theme);
    }
    if let Some(words) = &view.file_problem {
        file_problem(painter, words, size);
    }
    problems
}

/// The colours of a screen as its style gives them over the engine's, the palette's chrome
/// winning under high contrast.
struct Inks {
    text: Color32,
    dim: Color32,
    title: Color32,
    accent: Color32,
    error: Color32,
    success: Color32,
    panel: Color32,
}

/// A notice's words in a light green, the engine's success.
const SUCCESS: [u8; 3] = [150, 225, 160];
/// The fill of a button held down, the engine's.
const PRESSED: [u8; 4] = [28, 30, 36, 235];
/// The selected row's ring, in pixels at 720 lines, the engine's.
const FOCUS_WIDTH: f32 = 2.0;

fn inks(view: &MenuView, theme: &Theme) -> Inks {
    let style = &view.style;
    let text = color32(theme.chrome(Chrome::Text, style.text.unwrap_or(TEXT)));
    let high_contrast = theme.palette == Palette::HighContrast;
    let own = |c: Option<[f64; 4]>, fallback: Color32| {
        if high_contrast {
            fallback
        } else {
            c.map_or(fallback, color32)
        }
    };
    Inks {
        text,
        dim: color32(theme.chrome(Chrome::Dim, style.dim.unwrap_or(DIM))),
        title: own(style.title, text),
        accent: own(
            style.accent,
            Color32::from_rgb(HIGHLIGHT[0], HIGHLIGHT[1], HIGHLIGHT[2]),
        ),
        error: own(
            style.error,
            Color32::from_rgb(REFUSAL[0], REFUSAL[1], REFUSAL[2]),
        ),
        success: own(
            style.success,
            Color32::from_rgb(SUCCESS[0], SUCCESS[1], SUCCESS[2]),
        ),
        panel: own(style.panel, color32(theme.panel())),
    }
}

/// Where a notice's top edge is, as a part of the picture's height: over the panel's edge and
/// beside its title, for a menu's foot holds buttons and a notice must cover none.
const NOTICE_TOP: f32 = 0.02;

/// A notice (a toast): its words in a pill at the top of the picture, in the success's or
/// the error's colour over the panel's.
fn toast(
    painter: &egui::Painter,
    view: &MenuView,
    notice: &gamecraft_project::menu::Notice,
    size: [f32; 2],
    theme: &Theme,
) {
    let inks = inks(view, theme);
    let caps = CAPS * theme.ui_scale.max(0.5) * size[1];
    let room = size[0] * 0.6;
    let w = (painter.width(&notice.text, caps) + caps * 2.0).min(room);
    let h = caps * ROW_OVER_CAPS * 1.2;
    let area = Area {
        x: (size[0] - w) * 0.5,
        y: size[1] * NOTICE_TOP,
        w,
        h,
    };
    // Its own fill, opaque, for it lies over the picture and the menu.
    let fill = view
        .style
        .opaque_panel(view.style.notice_panel)
        .filter(|_| theme.palette != Palette::HighContrast)
        .map_or(color32(theme.panel()), color32);
    painter.rect_filled(area.rect(), h * 0.5, fill);
    let ink = if notice.ok { inks.success } else { inks.error };
    painter.rect_stroke(
        area.rect(),
        h * 0.5,
        egui::Stroke::new(1.5, ink),
        egui::StrokeKind::Inside,
    );
    text_at(
        painter,
        &notice.text,
        (area.x + caps, area.centre()[1]),
        caps,
        ink,
        area.w - caps * 2.0,
    );
}

/// What is wrong with a menu file that was read again (`file_problem`), across the bottom of
/// the picture over everything, whole: it is what its writer waits for.
fn file_problem(painter: &egui::Painter, words: &str, size: [f32; 2]) {
    let caps = CAPS * size[1];
    let line = painter.line_height(caps);
    let room = size[0] * 0.9;
    let lines = painter.lines(words, caps, room - caps * 2.0);
    let h = lines as f32 * line + caps;
    let area = Area {
        x: (size[0] - room) * 0.5,
        y: size[1] - h - caps,
        w: room,
        h,
    };
    let error = Color32::from_rgb(REFUSAL[0], REFUSAL[1], REFUSAL[2]);
    painter.rect_filled(area.rect(), caps * 0.3, Color32::from_rgb(16, 16, 16));
    painter.rect_stroke(
        area.rect(),
        caps * 0.3,
        egui::Stroke::new(1.5, error),
        egui::StrokeKind::Inside,
    );
    text_wrapped(
        painter,
        words,
        (area.x + caps, area.y + caps * 0.5),
        caps,
        Color32::WHITE,
        area.w - caps * 2.0,
        area.h,
    );
}

/// The ink of a row's words in its look: a disabled one's, the look's for a row under the
/// pointer (`text_hover`) or selected (`text_selected`) where it gives one, else its own at
/// rest; `base` for a look that gives none, `dim` for a disabled row's.
fn words_ink(look: &ButtonLook, st: RowState, base: Color32, dim: Color32) -> Color32 {
    if st.disabled {
        return look.text_disabled.map_or(dim, color32);
    }
    let state = if st.hover {
        look.text_hover
    } else if st.selected {
        look.text_selected
    } else {
        None
    };
    state.or(look.text).map_or(base, color32)
}

/// What a palette makes of friend and foe, a square each from `x` on.
fn swatches(
    painter: &egui::Painter,
    settings: &gamecraft_project::menu::SettingsView,
    (mut x, mid): (f32, f32),
    side: f32,
) {
    let palette = Palette::parse(&settings.palette).unwrap_or_default();
    let colors = palette.colors();
    for role in SWATCH_ROLES {
        let [r, g, b, _] = colors.role(role, 1.0);
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, mid - side * 0.5), egui::vec2(side, side)),
            side * 0.2,
            color32([r, g, b, 1.0]),
        );
        x += side * 1.1;
    }
}

/// The words of a row with its value as [`value_row`] laid them out: the name from the left,
/// the value to the right (none while the row's dots are there), a slider's track and knob
/// before it.
fn value_words(
    painter: &egui::Painter,
    element: &Element,
    row: &PlacedRow,
    caps: f32,
    st: RowState,
    (ink, accent): (Color32, Color32),
) {
    let area = &row.area;
    let words = &row.text;
    let row_h = caps * ROW_OVER_CAPS;
    let pad = caps * ROW_PAD;
    let line_h = painter.line_height(caps);
    let inner = area.w - pad * 2.0;
    // The words' lines are in the middle of a row that is one line taller than they are, or
    // from its top when the value has a line of its own.
    let top = if words.keys.is_empty() || words.one_line {
        area.y + (area.h - words.label_lines as f32 * line_h) * 0.5
    } else {
        area.y + (row_h - line_h) * 0.25
    };
    let name_w = match row.track {
        Some((from, _)) if words.keys.is_empty() => from - area.x - pad,
        _ => inner,
    };
    text_wrapped(
        painter,
        &words.label,
        (area.x + pad, top),
        caps,
        ink,
        name_w,
        area.h,
    );
    // The line of the value: the row's middle, or its last line's.
    let mid = if words.keys.is_empty() || words.one_line {
        area.centre()[1]
    } else {
        area.y + area.h - row_h * 0.5
    };
    let right = area.x + area.w - pad;
    if let Some((x0, x1)) = row.track {
        let volume = element
            .value
            .filter(|v| v.is_finite())
            .map_or(1.0, |v| v.clamp(0.0, 1.0)) as f32;
        if !st.busy {
            let shown = slider_value(element.shown.as_deref(), volume);
            text_right(painter, &shown, (right, mid), caps * 0.9, ink);
        }
        track(painter, (x0, x1), mid, volume, caps, (ink, accent));
        return;
    }
    if st.busy {
        return;
    }
    let right = right - value_extra(element, caps);
    let lines = words.keys.len();
    for (j, value) in words.keys.iter().enumerate() {
        let up = lines.saturating_sub(j + 1) as f32 * line_h;
        text_right_cut(
            painter,
            &value.text,
            (right, mid - up),
            caps * value.size,
            ink,
            inner,
        );
    }
}

/// A slider's track from `x0` (silence) to `x1` (full) with its knob where `volume` is: `ink`
/// dimmed, and `highlight` as far as the knob.
fn track(
    painter: &egui::Painter,
    (x0, x1): (f32, f32),
    mid: f32,
    volume: f32,
    caps: f32,
    (dim, highlight): (Color32, Color32),
) {
    let thickness = caps * 0.14;
    let part = |from: f32, to: f32, color: Color32| {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(from, mid - thickness),
                egui::pos2(to, mid + thickness),
            ),
            thickness,
            color,
        );
    };
    part(x0, x1, dim.gamma_multiply(0.5));
    let knob = x0 + (x1 - x0) * volume;
    if volume > 0.0 {
        part(x0, knob, highlight);
    }
    painter.circle(
        egui::pos2(knob, mid),
        caps * 0.38,
        highlight,
        egui::Stroke::new(1.0, highlight.gamma_multiply(0.7)),
    );
}

/// The state a row is drawn in.
#[derive(Clone, Copy, Default)]
struct RowState {
    hover: bool,
    pressed: bool,
    selected: bool,
    busy: bool,
    disabled: bool,
}

/// Draws the row of tabs: the open one marked by a line in the accent, the one under the
/// pointer lit, and an arrow at an end that has more. The looks `tab` and `tab_open` of the
/// style give a tab's fill and words; without them only words are drawn.
fn paint_tabs(
    painter: &egui::Painter,
    view: &MenuView,
    placed: &Placed,
    pointer: Option<[f32; 2]>,
    theme: &Theme,
) {
    let inks = inks(view, theme);
    let caps = placed.caps;
    let look = |name: &str| view.style.looks.get(name).cloned().unwrap_or_default();
    let closed = look("tab");
    let opened = look("tab_open").over(&closed);
    let round = |look: &ButtonLook| look.radius.map_or(caps * 0.2, |r| r as f32 * caps);
    if let (Some(first), Some(column)) = (placed.tabs.first(), placed.columns.first()) {
        // The line the tabs stand on, across the panel.
        let line = Area {
            x: column.x,
            y: first.area.y + first.area.h,
            w: placed.help.w,
            h: (placed.size[1] / 720.0).max(1.0),
        };
        painter.rect_filled(line.rect(), 0.0, inks.dim.gamma_multiply(0.5));
    }
    for tab in &placed.tabs {
        let Some(shown) = view.tabs.get(tab.index) else {
            continue;
        };
        let look = if shown.open { &opened } else { &closed };
        let st = RowState {
            hover: !shown.open && hovered(pointer, &tab.area),
            ..RowState::default()
        };
        if let Some(fill) = look.fill {
            painter.rect_filled(tab.area.rect(), round(look), color32(fill));
        }
        if st.hover {
            let fill = look.hover.map_or(rgba(HOVER), color32);
            painter.rect_filled(tab.area.rect(), round(look), fill);
        }
        let base = if shown.open || st.hover {
            inks.text
        } else {
            inks.dim
        };
        text_at(
            painter,
            &shown.text,
            (tab.area.x + caps * TAB_PAD, tab.area.centre()[1]),
            caps,
            words_ink(look, st, base, inks.dim),
            tab.area.w - caps * TAB_PAD * 2.0,
        );
        if shown.open {
            let h = caps * TAB_MARK;
            let mark = Area {
                y: tab.area.y + tab.area.h - h,
                h,
                ..tab.area
            };
            painter.rect_filled(mark.rect(), 0.0, inks.accent);
        }
    }
    for (area, way) in [(&placed.tabs_before, -1.0), (&placed.tabs_after, 1.0)] {
        let Some(area) = area else {
            continue;
        };
        let [x, y] = area.centre();
        let (w, h) = (caps * 0.32 * way, caps * 0.45);
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(x - w, y - h),
                egui::pos2(x + w, y),
                egui::pos2(x - w, y + h),
            ],
            if hovered(pointer, area) {
                inks.accent
            } else {
                inks.text
            },
            egui::Stroke::NONE,
        ));
    }
}

/// Draws one screen: `view`, the pointer's when `interactive` (a menu under an open confirm
/// dialog is not). The problems of the picture.
fn paint_view(
    painter: &egui::Painter,
    view: &MenuView,
    frame: &MenuFrame,
    interactive: bool,
    size: [f32; 2],
    theme: &Theme,
    images: Images<'_>,
) -> Vec<String> {
    let pointer = if interactive { frame.pointer } else { None };
    let placed = place(view, size, theme, painter);
    let mut problems = placed.problems.clone();
    let caps = placed.caps;
    let row_h = caps * ROW_OVER_CAPS;
    let line_h = painter.line_height(caps);
    // The lead of a one-line row: its words are a line's height, centred in the row.
    let lead = (row_h - line_h) * 0.5;
    let style = &view.style;
    let mut inks = inks(view, theme);
    if view.is_question() {
        // Read over the rows under it, whatever its fill's own alpha.
        let [r, g, b, _] = inks.panel.to_srgba_unmultiplied();
        inks.panel = Color32::from_rgb(r, g, b);
    }
    let text = inks.text;
    let dim = inks.dim;
    let highlight = inks.accent;
    // Pixels at 720 lines, for the widths a style gives.
    let px = size[1] / 720.0;
    let round = style.panel_radius.map_or(caps * 0.35, |r| r as f32 * caps);
    let edge = egui::Stroke::new(
        1.0,
        style.panel_edge.map_or(dim.gamma_multiply(0.6), color32),
    );
    let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
    painter.rect_filled(
        whole,
        0.0,
        style
            .backdrop
            .map_or(Color32::from_black_alpha(90), color32),
    );
    // A pack's image over `rect`: the backdrop's covers it, cropped about its middle and never
    // stretched (2026-12-23), the panel's is stretched over it; a missing one is a problem of
    // the picture.
    let image =
        |path: &str, rect: egui::Rect, what: &str, problems: &mut Vec<String>| match images(path) {
            Some((id, [w, h])) if w > 0.0 && h > 0.0 => {
                let part = if what == "backdrop_image" {
                    covering([rect.width(), rect.height()], [w, h])
                } else {
                    WHOLE_IMAGE
                };
                painter.image(id, rect, part, Color32::WHITE);
            }
            _ => problems.push(format!(
                "menu {}, screen {}: the style's {what} {path:?} was not handed over; the \
                 colour stands in",
                view.menu, view.screen
            )),
        };
    if let Some(path) = &style.backdrop_image {
        image(path, whole, "backdrop_image", &mut problems);
    }
    painter.rect_filled(placed.panel.rect(), round, inks.panel);
    if let Some(path) = &style.panel_image {
        image(path, placed.panel.rect(), "panel_image", &mut problems);
    }
    painter.rect_stroke(placed.panel.rect(), round, edge, egui::StrokeKind::Inside);
    // A screen's tint (the winner's colour): its band over the panel, as tall as the title's,
    // and the title in a dark ink over a light colour, in the text's over a dark one.
    let mut title_ink = inks.title;
    if let Some(tint) = view.tint {
        let band = Area {
            x: placed.panel.x,
            y: placed.panel.y,
            w: placed.panel.w,
            h: (caps * TITLE_BAND).min(placed.panel.h),
        };
        painter.rect_filled(band.rect(), round, color32(tint));
        let [r, g, b, _] = tint;
        if 0.2126 * r + 0.7152 * g + 0.0722 * b > TINT_LIGHT {
            title_ink = color32(INK_DARK);
        }
    }
    let left = placed.panel.x + caps * 0.8;
    // The title, in the font of the titles (the pack's own when it names one), at the left
    // or in the middle as the style says, at its size.
    let title_caps = caps * style.title_size.map_or(TITLE_CAPS, |t| t as f32);
    let title_y = placed.panel.y + row_h * 0.85;
    let title_x = if style.title_align == Some(Align::Center) {
        // Measured where nothing shows, then drawn in the middle.
        let unseen = painter.with_clip_rect(egui::Rect::NOTHING);
        let w = title_at(
            &unseen,
            &view.title,
            (0.0, 0.0),
            title_caps,
            title_ink,
            placed.panel.w,
        );
        placed.panel.x + ((placed.panel.w - w) * 0.5).max(caps * 0.8)
    } else {
        left
    };
    title_at(
        painter,
        &view.title,
        (title_x, title_y),
        title_caps,
        title_ink,
        placed.panel.w,
    );
    if !placed.tabs.is_empty() {
        paint_tabs(painter, view, &placed, pointer, theme);
    }
    // The help of the row a person is on, over the foot.
    if let Some(help) = view.help.as_ref().filter(|h| !h.text.is_empty())
        && placed.help.h > 0.0
    {
        let area = &placed.help;
        painter.rect_filled(
            Area {
                h: px.max(1.0),
                ..*area
            }
            .rect(),
            0.0,
            dim.gamma_multiply(0.5),
        );
        let size = caps * HELP_CAPS;
        let line = painter.line_height(size);
        let room = area.w - caps * HELP_PAD * 2.0;
        let (x, top) = (area.x + caps * HELP_PAD, area.y + caps * HELP_PAD);
        let takes = painter.lines(&help.text, size, room);
        let fits = ((area.h - caps * HELP_PAD * 2.0) / line).round().max(1.0) as usize;
        let shown = if takes > fits {
            fits.saturating_sub(1)
        } else {
            fits
        };
        text_wrapped(
            painter,
            &help.text,
            (x, top),
            size,
            text,
            room,
            shown as f32 * line + 1.0,
        );
        if takes > fits {
            // Never a silent cut: the last line says how many more there are.
            let more = view.text_with("menu.more_lines", "count", &(takes - shown).to_string());
            text_at(
                painter,
                &more,
                (x, top + (shown as f32 + 0.5) * line),
                size,
                dim,
                room,
            );
        }
    }
    // The state of the row `row` of the element `id` at `area`: under the pointer (or the
    // row the view says is), held down, selected by the keys, waiting to run, disabled.
    let is = |t: &Option<Target>, id: &str, row: usize| {
        t.as_ref().is_some_and(|t| t.element == id && t.row == row)
    };
    let row_state = |id: &str, row: usize, area: &Area, disabled: bool| RowState {
        hover: !disabled && (hovered(pointer, area) || (interactive && is(&view.hover, id, row))),
        pressed: !disabled && interactive && is(&frame.look.pressed, id, row),
        selected: is(&view.selected, id, row),
        busy: is(&view.busy, id, row),
        disabled,
    };
    // A row that takes a click, in its look (the style's button, or a named look): its fill,
    // lit while the pointer is on it, darker while held, dim while disabled, a ring while the
    // keys have selected it, dots while its operation runs, and while it waits for a key.
    let button =
        |label: &str, area: &Area, waiting: bool, ink: Color32, st: RowState, look: &ButtonLook| {
            let r = look.radius.map_or(round, |r| r as f32 * caps);
            if let Some(fill) = look.fill {
                painter.rect_filled(area.rect(), r, color32(fill));
            }
            if st.disabled {
                if let Some(fill) = look.disabled {
                    painter.rect_filled(area.rect(), r, color32(fill));
                }
            } else if st.pressed || st.busy {
                painter.rect_filled(area.rect(), r, look.pressed.map_or(rgba(PRESSED), color32));
            } else if st.hover {
                painter.rect_filled(area.rect(), r, look.hover.map_or(rgba(HOVER), color32));
            } else if let Some(fill) = look.selected_fill.filter(|_| st.selected) {
                painter.rect_filled(area.rect(), r, color32(fill));
            }
            if waiting {
                painter.rect_filled(area.rect(), r, rgba(WAITING));
            }
            painter.rect_stroke(
                area.rect(),
                r,
                egui::Stroke::new(
                    look.edge_width.map_or(1.0, |w| w as f32 * px),
                    look.edge.map_or(dim.gamma_multiply(0.5), color32),
                ),
                egui::StrokeKind::Inside,
            );
            if st.selected {
                let w = style.focus_width.map_or(FOCUS_WIDTH, |w| w as f32) * px;
                painter.rect_stroke(
                    area.rect().expand(w * 0.5),
                    r + w * 0.5,
                    egui::Stroke::new(w, look.selected.map_or(highlight, color32)),
                    egui::StrokeKind::Outside,
                );
            }
            if st.busy {
                // One to three dots, going round three times a second; all three in a still.
                let shown = 3 - ((frame.look.time_s.max(0.0) * 3.0) as u64 % 3) as usize;
                text_right(
                    painter,
                    &".".repeat(shown.clamp(1, 3)),
                    (area.x + area.w - caps * 0.6, area.centre()[1]),
                    caps * 1.2,
                    highlight,
                );
            }
            if !label.is_empty() {
                let ink = words_ink(look, st, ink, dim);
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
    let plain = style.button_look(None);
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
    let chosen_row = |area: &Area, chosen: bool, label: &str, st: RowState| {
        // The words take the look's colours for the state only with the look's own fill under
        // them: without either the row is the engine's.
        let (state_fill, state_ink) = if st.hover {
            match plain.text_hover {
                Some(ink) => (plain.hover.map(color32), Some(color32(ink))),
                None => (None, None),
            }
        } else if st.selected {
            (
                plain.selected_fill.map(color32),
                plain.text_selected.map(color32),
            )
        } else {
            (None, None)
        };
        if let Some(fill) = state_fill.or_else(|| st.hover.then(|| rgba(HOVER))) {
            painter.rect_filled(area.rect(), round, fill);
        }
        if st.selected {
            let w = style.focus_width.map_or(FOCUS_WIDTH, |w| w as f32) * px;
            painter.rect_stroke(
                area.rect().expand(w * 0.5),
                round + w * 0.5,
                egui::Stroke::new(w, highlight),
                egui::StrokeKind::Outside,
            );
        }
        let centre = [area.x + caps * 0.7, area.centre()[1]];
        painter.circle(
            egui::pos2(centre[0], centre[1]),
            caps * 0.3,
            if chosen {
                state_ink.unwrap_or(highlight)
            } else {
                Color32::TRANSPARENT
            },
            egui::Stroke::new(
                1.0,
                state_ink.unwrap_or(if chosen { highlight } else { dim }),
            ),
        );
        text_at(
            painter,
            label,
            (area.x + caps * 1.6, area.centre()[1]),
            caps,
            state_ink.unwrap_or(if chosen { highlight } else { text }),
            area.w - caps * 1.6,
        );
    };
    // A bindings list's note beside its heading: which of its rows are drawn.
    let note_of = |list: &PlacedElement, total: usize| {
        let (Some(first), Some(last)) = (list.rows.first(), list.rows.last()) else {
            return view.text("menu.no_controls").to_string();
        };
        view.text_with("menu.showing", "first", &(first.index + 1).to_string())
            .replace("{last}", &(last.index + 1).to_string())
            .replace("{total}", &total.to_string())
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
                note_of(placed_element, element.rows.len())
            } else {
                String::new()
            };
            heading(words, column, area.y, &note);
        }
        if element.name.is_some() {
            // A row with its value (`value_rows`): a button's box, the name at the left and at
            // the right the value, a slider's track before it.
            if let Some(row) = placed_element.rows.first() {
                let st = row_state(&element.id, 0, &row.area, element.disabled);
                button("", &row.area, false, text, st, &plain);
                let ink = words_ink(&plain, st, text, dim);
                let own_ink = ink != words_ink(&plain, RowState::default(), text, dim);
                value_words(
                    painter,
                    element,
                    row,
                    caps,
                    st,
                    (ink, if own_ink { ink } else { highlight }),
                );
                if element.setting == Some(Setting::Palette) {
                    let swatch = caps * 0.5;
                    let x = row.area.x + row.area.w - caps * (ROW_PAD + VALUE_SWATCHES * 0.8);
                    swatches(
                        painter,
                        settings,
                        (x, row.area.y + row.area.h - row_h * 0.5),
                        swatch,
                    );
                }
            }
            continue;
        }
        let row_text = |placed_row: &PlacedRow| -> String {
            element
                .rows
                .get(placed_row.index)
                .map_or_else(String::new, |r| r.text.clone())
        };
        match element.kind {
            ElementKind::Button => {
                // The box, and its words from where a one-line label is: a label that fits
                // a line on it, as before; one that does not wraps in the column from the
                // top of the row (a padding at each side), and the box is as tall as its
                // lines ([`place`]).
                if let Some(area) = placed_element.rows.first().map(|r| &r.area) {
                    let look = style.button_look(element.look.as_deref());
                    let st = row_state(&element.id, 0, area, element.disabled);
                    button("", area, false, text, st, &look);
                    if !element.text.is_empty() {
                        let ink = words_ink(&look, st, text, dim);
                        // The busy dots keep clear of the words.
                        let room = if st.busy { caps * 2.0 } else { 0.0 };
                        text_wrapped(
                            painter,
                            &element.text,
                            (area.x + caps * BUTTON_PAD, area.y + lead),
                            caps,
                            ink,
                            area.w - caps * BUTTON_PAD * 2.0 - room,
                            area.h - lead + 1.0,
                        );
                    }
                }
            }
            ElementKind::Text => {
                if let Some(placed_row) = placed_element.rows.first()
                    && !element.text.is_empty()
                {
                    let area = &placed_row.area;
                    let x = area.x + caps * TEXT_PAD;
                    let room = text_room(area.w, caps);
                    // The wrapped lines from the top of the row, the first where a one-line
                    // row's words are (so one line reads as a button's does); the whole text
                    // is laid out, whatever its length.
                    let top = area.y + lead;
                    // A result line is in the error's or the success's colour.
                    let dim = match element.tone {
                        Some(Tone::Error) => inks.error,
                        Some(Tone::Ok) => inks.success,
                        None => dim,
                    };
                    let whole = text_row(painter, &element.text, area.w, caps);
                    let cut = area.h + 0.5 < whole.height(painter, caps);
                    // A row cut at the foot ([`place`]): the whole lines that fit it, and
                    // its last line says how many more there are (never a silent cut; the
                    // sentence of it is in the picture's problems).
                    let fitting =
                        (((area.h - lead) / line_h).floor() as usize).min(whole.label_lines);
                    let lines = if cut && fitting >= 2 {
                        fitting - 1
                    } else {
                        fitting
                    };
                    text_wrapped(
                        painter,
                        &element.text,
                        (x, top),
                        caps,
                        dim,
                        room,
                        if cut {
                            lines as f32 * line_h + 1.0
                        } else {
                            area.h - lead + 1.0
                        },
                    );
                    if cut && fitting >= 2 {
                        let more = whole.label_lines.saturating_sub(lines);
                        text_at(
                            painter,
                            &view.text_with("menu.more_lines", "count", &more.to_string()),
                            (x, top + lines as f32 * line_h + line_h * 0.5),
                            caps,
                            dim,
                            room,
                        );
                    }
                }
            }
            ElementKind::Field => {
                // A text field: its label at the left, cut with an ellipsis where it would
                // leave its box less than [`MIN_BESIDE`] capitals, and the box of its value
                // from there to the row's end: a fill of black, a frame in the dim (the
                // text's, and thicker, while the field is focused: then its caret is after
                // its value), its value from as far along as makes its end fit, or its
                // placeholder, dim, while its value is empty. A click on the row focuses it.
                let Some(placed_row) = placed_element.rows.first() else {
                    continue;
                };
                let area = &placed_row.area;
                let focused = view.focus.as_deref() == Some(element.id.as_str());
                let value = element
                    .rows
                    .first()
                    .map_or(String::new(), |r| r.text.clone());
                let placeholder = element.placeholder.as_deref().unwrap_or("");
                let left = area.x + caps * TEXT_PAD;
                let right = area.x + area.w - caps * TEXT_PAD;
                // The label keeps the box at least [`MIN_BESIDE`] capitals beside it.
                let label_room = (right - left - (MIN_BESIDE + FIELD_GAP) * caps).max(0.0);
                let label_w = painter.width(&element.text, caps).min(label_room);
                text_at(
                    painter,
                    &element.text,
                    (left, area.centre()[1]),
                    caps,
                    if focused { text } else { dim },
                    label_room,
                );
                let f = Area {
                    x: if element.text.is_empty() {
                        left
                    } else {
                        left + label_w + FIELD_GAP * caps
                    },
                    y: area.y + (area.h - caps * FIELD_OVER_CAPS) * 0.5,
                    w: 0.0,
                    h: caps * FIELD_OVER_CAPS,
                };
                let f = Area {
                    w: (right - f.x).max(0.0),
                    ..f
                };
                painter.rect_filled(
                    f.rect(),
                    round,
                    color32([0.0, 0.0, 0.0, f64::from(FIELD_BLACK)]),
                );
                let (stroke, ink) = if focused {
                    (FIELD_RING, text)
                } else if hovered(pointer, area) {
                    (FIELD_FRAME, text)
                } else {
                    (FIELD_FRAME, dim)
                };
                painter.rect_stroke(
                    f.rect(),
                    round,
                    egui::Stroke::new(stroke, ink),
                    egui::StrokeKind::Inside,
                );
                // The value from its start while it fits; else from as far along as makes its
                // end fit, so the caret at the end stays in view. One pass over the characters.
                let pad = FIELD_PAD * caps * 0.6;
                let room = (f.w - pad * 2.0).max(0.0);
                let chars: Vec<char> = value.chars().collect();
                let widths: Vec<f32> = chars
                    .iter()
                    .map(|c| painter.width(&c.to_string(), caps))
                    .collect();
                let mut first = 0;
                let mut rest: f32 = widths.iter().sum();
                while first < chars.len() && rest > room {
                    rest -= widths.get(first).copied().unwrap_or(0.0);
                    first += 1;
                }
                let empty = value.is_empty() && !placeholder.is_empty();
                let shown: String = if empty {
                    placeholder.to_string()
                } else {
                    chars.iter().skip(first).collect()
                };
                let mid = f.centre()[1];
                // Cut with an ellipsis at the box's edge (a placeholder wider than the box).
                let shown_w = text_at(
                    painter,
                    &shown,
                    (f.x + pad, mid),
                    caps,
                    if empty { dim } else { text },
                    room,
                );
                if focused {
                    // The caret after the value, or at the start over the placeholder.
                    let caret_x = if empty {
                        f.x + pad
                    } else {
                        f.x + pad + shown_w
                    };
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::Pos2::new(caret_x, mid - caps * 0.8),
                            egui::Vec2::new(FIELD_CARET, caps * 1.6),
                        ),
                        0.0,
                        text,
                    );
                }
            }
            ElementKind::Image => {
                // The pack's picture, whole and centred in its place; one the picture was not
                // given is a problem, and its empty place shows where it goes.
                let (Some(row), Some(path)) = (
                    placed_element.rows.first(),
                    element.images.as_ref().and_then(|paths| paths.first()),
                ) else {
                    continue;
                };
                match images(path) {
                    Some((id, [w, h])) if w > 0.0 && h > 0.0 => {
                        painter.image(id, fitted(&row.area, [w, h]), WHOLE_IMAGE, Color32::WHITE);
                    }
                    _ => {
                        painter.rect_stroke(
                            row.area.rect(),
                            0.0,
                            egui::Stroke::new(1.0, dim),
                            egui::StrokeKind::Inside,
                        );
                        problems.push(format!(
                            "menu {}, screen {}, item {:?}: the image {path:?} was not handed \
                             over; its place is empty",
                            view.menu, view.screen, element.id
                        ));
                    }
                }
            }
            ElementKind::Score => {
                // A row a side: its name in its colour, and at the right of the row its
                // marks, as many lit as the side has points (the pack's image of a lit mark,
                // of a dark one for the rest). An image the picture was not given is a
                // problem, and a dot stands in: never a row without its marks.
                let Some(of) = element.of else {
                    continue;
                };
                let marks_w = of as f32 * (row_h * SCORE_MARK + caps * SCORE_MARK_GAP)
                    - caps * SCORE_MARK_GAP;
                // The images said to be missing, once each.
                let mut missing = Vec::new();
                for (placed_row, element_row) in placed_element.rows.iter().zip(
                    element
                        .rows
                        .iter()
                        .skip(placed_element.rows.first().map_or(0, |r| r.index)),
                ) {
                    let area = &placed_row.area;
                    let ink = element_row.color.map_or(text, color32);
                    text_at(
                        painter,
                        &element_row.text,
                        (area.x + caps * TEXT_PAD, area.centre()[1]),
                        caps,
                        ink,
                        (area.w - marks_w - caps * 2.0).max(0.0),
                    );
                    let side = row_h * SCORE_MARK;
                    let mut x = area.x + area.w - caps * TEXT_PAD - marks_w;
                    let lit = element_row.lit.unwrap_or(0);
                    for mark in 0..of {
                        let path = element.images.as_ref().map_or("", |paths| {
                            paths
                                .get(usize::from(mark >= lit))
                                .map_or("", String::as_str)
                        });
                        let [cx, cy] = [x + side * 0.5, area.centre()[1]];
                        match images(path) {
                            Some((id, [w, h])) if w > 0.0 && h > 0.0 => {
                                let fit = side / w.max(h);
                                let [mw, mh] = [w * fit, h * fit];
                                painter.image(
                                    id,
                                    egui::Rect::from_min_size(
                                        egui::pos2(cx - mw * 0.5, cy - mh * 0.5),
                                        egui::vec2(mw, mh),
                                    ),
                                    egui::Rect::from_min_max(
                                        egui::Pos2::ZERO,
                                        egui::Pos2::new(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                            }
                            _ => {
                                painter.circle(
                                    egui::pos2(cx, cy),
                                    side * 0.28,
                                    if mark < lit {
                                        highlight
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                    egui::Stroke::new(1.0, dim),
                                );
                                if !missing.contains(&path) {
                                    missing.push(path);
                                    problems.push(format!(
                                        "menu {}, screen {}, item {:?}: the image {:?} of its \
                                         marks was not handed over, a dot stands in",
                                        view.menu, view.screen, element.id, path
                                    ));
                                }
                            }
                        }
                        x += side + caps * SCORE_MARK_GAP;
                    }
                }
            }
            ElementKind::Saves => {
                // A row a saved game, a button that loads it; with none, the words that say
                // so, without a box (the row sends nothing).
                for (placed_row, element_row) in placed_element.rows.iter().zip(
                    element
                        .rows
                        .iter()
                        .skip(placed_element.rows.first().map_or(0, |r| r.index)),
                ) {
                    let area = &placed_row.area;
                    if element_row.act.is_some() {
                        let st = row_state(&element.id, placed_row.index, area, element.disabled);
                        button(&element_row.text, area, false, text, st, &plain);
                    } else {
                        text_at(
                            painter,
                            &element_row.text,
                            (area.x + caps * BUTTON_PAD, area.centre()[1]),
                            caps,
                            dim,
                            area.w - caps * BUTTON_PAD * 2.0,
                        );
                    }
                }
            }
            ElementKind::Choice if element.is_list() => {
                for (placed_row, element_row) in placed_element.rows.iter().zip(
                    element
                        .rows
                        .iter()
                        .skip(placed_element.rows.first().map_or(0, |r| r.index)),
                ) {
                    let st = row_state(&element.id, placed_row.index, &placed_row.area, false);
                    chosen_row(&placed_row.area, element_row.chosen, &element_row.text, st);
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
                    let swatch = caps * 0.5;
                    let at = (area.x + caps * 0.5, area.centre()[1]);
                    swatches(painter, settings, at, swatch);
                    let st = row_state(&element.id, 0, area, element.disabled);
                    button(
                        &row_text(placed_row),
                        &Area {
                            x: area.x + swatch * 2.6,
                            w: area.w - swatch * 2.6,
                            ..*area
                        },
                        false,
                        text,
                        st,
                        &plain,
                    );
                } else {
                    let st = row_state(&element.id, 0, area, element.disabled);
                    button(&row_text(placed_row), area, false, text, st, &plain);
                }
            }
            ElementKind::Slider => {
                if let Some(placed_row) = placed_element.rows.first() {
                    if is(&view.selected, &element.id, 0) {
                        let w = style.focus_width.map_or(FOCUS_WIDTH, |w| w as f32) * px;
                        painter.rect_stroke(
                            placed_row.area.rect().expand(w * 0.5),
                            round + w * 0.5,
                            egui::Stroke::new(w, highlight),
                            egui::StrokeKind::Outside,
                        );
                    }
                    // One that cannot be moved here is dim, its knob too.
                    let inks = if element.disabled {
                        (dim, dim, dim)
                    } else {
                        (text, dim, highlight)
                    };
                    slider(painter, &placed_row.area, element, caps, inks);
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
                    let st = row_state(&element.id, placed_row.index, area, false);
                    button("", area, waiting, text, st, &plain);
                    let words = &placed_row.text;
                    // The words take the style's own colour of the row's state, over a fill that
                    // may be as light as they are.
                    let label_ink = words_ink(&plain, st, text, dim);
                    let is_own = label_ink != words_ink(&plain, RowState::default(), text, dim);
                    let ink = match (waiting, is_own) {
                        (true, _) => highlight,
                        (false, true) => label_ink,
                        // A key that does two things is seen from afar.
                        (false, false) if element_row.clash => inks.error,
                        (false, false) => dim,
                    };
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
                        text_capped(
                            painter,
                            &words.label,
                            (area.x + pad, mid),
                            caps,
                            label_ink,
                            inner - keys_w - caps * KEYS_GAP,
                            words.label.chars().count(),
                        );
                    } else {
                        text_wrapped(
                            painter,
                            &words.label,
                            (area.x + pad, area.y),
                            caps,
                            label_ink,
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
    if let Some(refusal) = view.foot_refusal_line()
        && placed.refusal.h > 0.0
    {
        text_sentence(
            painter,
            refusal,
            (placed.refusal.x, placed.refusal.centre()[1]),
            caps * 0.85,
            inks.error,
            placed.refusal.w,
        );
    }
    problems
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
                ..SettingsView::default()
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
            records: Default::default(),
            words: words("en"),
            rebinding: None,
            refusal: Some("refused".into()),
            scroll: 2,
            quit: false,
            restart: false,
            vars: BTreeMap::new(),
            saves: Vec::new(),
            fields: BTreeMap::new(),
            focus: None,
            ..Values::default()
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
                names: vec!["F".into()],
                axis: None,
                clashes: Vec::new(),
                gave_way: Vec::new(),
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
                names: bound[i % bound.len()]
                    .iter()
                    .map(|k| (*k).to_string())
                    .collect(),
                ..ActionRow::default()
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
                if row.shown().is_empty() {
                    words(lang)["menu.not_bound"].clone()
                } else {
                    row.shown().join(" / ")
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
                        look: FrameLook::default(),
                    };
                    let mut output = ctx.run_ui(input.clone(), |ui| {
                        paint(&ui.painter().clone(), &frame, size, &theme, &|_| None);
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
                        let parts = if row.shown().is_empty() {
                            vec![words(lang)["menu.not_bound"].clone()]
                        } else {
                            row.shown().to_vec()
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
                look: FrameLook::default(),
            };
            let mut output = ctx.run_ui(input.clone(), |ui| {
                paint(&ui.painter().clone(), &frame, size, &theme, &|_| None);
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
                look: FrameLook::default(),
            };
            let mut output = ctx.run_ui(input.clone(), |ui| {
                paint(&ui.painter().clone(), &frame, size, &theme, &|_| None);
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
            look: FrameLook::default(),
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), &frame, size, theme, &|_| None);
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
            name: None,
            help: None,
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
        };
        let button = |id: &str, act: serde_json::Value| Element {
            id: id.into(),
            kind: ElementKind::Button,
            setting: None,
            bus: None,
            heading: None,
            name: None,
            help: None,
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
        };
        let mut view = MenuView {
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
            focus: None,
            selected: None,
            follow: false,
            hover: None,
            busy: None,
            confirm: None,
            result: None,
            notice: None,
            style: Default::default(),
            card: false,
            tint: None,
            tabs: Vec::new(),
            help: None,
            file_problem: None,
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
        // The button under the long line is never reached: said too, naming it (2026-12-06).
        assert_eq!(placed.problems.len(), 3, "{:?}", placed.problems);
        let sentence = placed
            .problems
            .iter()
            .find(|p| p.contains("\"play\""))
            .unwrap_or_else(|| panic!("{:?}", placed.problems));
        assert!(
            sentence.contains("no scroll reaches them")
                && sentence.contains("give the items below a heading each"),
            "{sentence}"
        );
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
            look: FrameLook::default(),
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
            said = paint(&ui.painter().clone(), &frame, size, &theme, &|_| None);
        });
        output.textures_delta.clear();
        assert_eq!(said, placed.problems);
        // The title, the two lines, the words that end the long one and Quit: one galley each;
        // the button under the long line is not painted.
        assert_eq!(
            painted_of(&mut output).len(),
            2 + placed.elements.len(),
            "{:?}",
            painted_of(&mut output)
        );
        // The long line ends where the foot starts with how many lines are left: the whole
        // lines that fit its row, less the one that says it, then the count.
        let texts = painted_of(&mut output);
        let lead = (placed.caps * ROW_OVER_CAPS - line_h) * 0.5;
        let fitting = (((note.area.h - lead) / line_h).floor() as usize).min(lines);
        let lines_drawn = fitting - 1;
        let more = lines - lines_drawn;
        let said = view.text_with("menu.more_lines", "count", &more.to_string());
        assert_eq!(said, format!("+{more} more lines"));
        assert!(
            texts.iter().any(|(t, n)| t == &said && *n == 1),
            "{said:?} not among {texts:?}"
        );
        assert!(lines_drawn >= 3 && more >= 3, "{lines_drawn} {more}");
        // The words are on the line after the ones drawn, inside the column, above the foot.
        let said_at = glyphs_of_text(&output, &said);
        assert_eq!(said_at.len(), said.chars().count(), "{said_at:?}");
        let first = said_at[0].0;
        let last = said_at[said_at.len() - 1].0;
        assert!(
            first.min.y >= note.area.y + lead + lines_drawn as f32 * line_h - 0.01
                && last.max.y <= placed.foot_top + 0.5
                && first.min.x >= note.area.x
                && last.max.x <= note.area.x + note.area.w,
            "{first:?} {last:?} {:?} {}",
            note.area,
            placed.foot_top
        );
        // And in Flemish Dutch.
        view.texts = words("nl-BE");
        let texts = painted(&view, size, &theme);
        assert!(
            texts
                .iter()
                .any(|(t, _)| t == &format!("nog {more} regels")),
            "{texts:?}"
        );
    }

    /// The glyphs a frame painted, each with the rectangle it takes in the picture.
    fn glyphs_of(output: &egui::FullOutput) -> Vec<(egui::Rect, char)> {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(galley_glyphs(t)),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// The glyphs of the galleys whose text is `text`.
    fn glyphs_of_text(output: &egui::FullOutput, text: &str) -> Vec<(egui::Rect, char)> {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(galley_glyphs(t)),
                _ => None,
            })
            .flatten()
            .collect()
    }

    fn galley_glyphs(t: &egui::epaint::TextShape) -> Vec<(egui::Rect, char)> {
        t.galley
            .rows
            .iter()
            .flat_map(|row| {
                row.glyphs.iter().map(move |g| {
                    (
                        egui::Rect::from_min_max(
                            egui::pos2(t.pos.x + g.pos.x, t.pos.y + row.rect().min.y),
                            egui::pos2(
                                t.pos.x + g.pos.x + g.advance_width,
                                t.pos.y + row.rect().max.y,
                            ),
                        ),
                        g.chr,
                    )
                })
            })
            .collect()
    }

    /// An item of a test's view, as a session builds it: one row with its words.
    fn item(id: &str, kind: ElementKind, text: &str) -> Element {
        Element {
            id: id.into(),
            kind,
            setting: None,
            bus: None,
            heading: None,
            name: None,
            help: None,
            text: text.into(),
            value: None,
            space: None,
            rows: vec![gamecraft_project::menu::ElementRow {
                id: id.into(),
                text: text.into(),
                ..gamecraft_project::menu::ElementRow::default()
            }],
            max_rows: 1,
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

    /// A one-column or two-column view of the items, with the engine's English words.
    fn view_of(columns: Vec<Vec<Element>>) -> MenuView {
        MenuView {
            menu: "x".into(),
            screen: "main".into(),
            screens: vec!["main".into()],
            title: "Pack menu".into(),
            widths: vec![1.0 / columns.len().max(1) as f64; columns.len()],
            columns,
            foot: Vec::new(),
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
            focus: None,
            selected: None,
            follow: false,
            hover: None,
            busy: None,
            confirm: None,
            result: None,
            notice: None,
            style: Default::default(),
            card: false,
            tint: None,
            tabs: Vec::new(),
            help: None,
            file_problem: None,
        }
    }

    /// Whether every glyph of the picture is inside its column's left and right edges, and
    /// the rows of each column are one under the other, none into the foot.
    fn inside_their_columns(placed: &Placed, glyphs: &[(egui::Rect, char)], what: &str) {
        let mut outside = Vec::new();
        for (rect, c) in glyphs {
            let column = placed
                .columns
                .iter()
                .find(|col| rect.center().x >= col.x && rect.center().x <= col.x + col.w)
                .unwrap_or(&placed.panel);
            if rect.left() < column.x - 0.5 || rect.right() > column.x + column.w + 0.5 {
                outside.push((*rect, *c));
            }
        }
        assert!(outside.is_empty(), "{what}: {outside:?}");
        for c in 0..placed.columns.len() {
            let mut rows: Vec<Area> = placed
                .elements
                .iter()
                .filter(|e| e.column == Some(c))
                .flat_map(|e| e.rows.iter().map(|r| r.area))
                .collect();
            rows.sort_by(|a, b| a.y.total_cmp(&b.y));
            for pair in rows.windows(2) {
                assert!(
                    pair[1].y >= pair[0].y + pair[0].h - 0.01,
                    "{what}: {:?} overlaps {:?}",
                    pair[0],
                    pair[1]
                );
            }
            for row in rows {
                assert!(
                    row.y + row.h <= placed.foot_top + 0.01,
                    "{what}: {row:?} crosses into the foot at {}",
                    placed.foot_top
                );
            }
        }
    }

    #[test]
    fn a_button_s_label_wraps_in_its_column_and_the_rows_under_it_move_down() {
        // A button's label that does not fit one line wraps in its column (a padding at each
        // side) and its row is as tall as its lines: one row when it fits, as before.
        let long = "Return to the place where the journey started, and continue from there with everything the player found on the way";
        assert!(long.len() > 90, "{}", long.len());
        let mut view = view_of(vec![vec![
            item("play", ElementKind::Button, long),
            item("note", ElementKind::Text, "A note under it."),
            item("quit", ElementKind::Button, "Quit"),
        ]]);
        let theme = Theme::default();
        let size = [1280.0, 720.0];
        let placed = place(&view, size, &theme, &measure());
        assert_eq!(placed.problems, Vec::<String>::new());
        let play = placed.row("play").unwrap();
        let room = placed.columns[0].w - placed.caps * BUTTON_PAD * 2.0;
        let lines = measure().lines(long, placed.caps, room);
        assert!(lines > 1, "{lines} lines in {room:.0} px");
        let line_h = measure().line_height(placed.caps);
        assert!(
            (play.area.h - ((lines - 1) as f32 * line_h + placed.caps * ROW_OVER_CAPS)).abs()
                < 0.01,
            "{:?}",
            play.area
        );
        // The rows under it start below it; nothing crosses into the foot.
        let note = placed.row("note").unwrap().area;
        let quit = placed.row("quit").unwrap().area;
        assert!(note.y >= play.area.y + play.area.h - 0.01, "{note:?}");
        assert!(quit.y >= note.y + note.h - 0.01, "{quit:?}");
        assert!(quit.y + quit.h <= placed.foot_top + 0.01);
        // Its glyphs are inside its box: wrapped, none past the column's edge.
        let mut output = painted_frame(&view, size, &theme);
        let texts = painted_of(&mut output);
        assert_eq!(
            texts.iter().find(|(t, _)| t == long).map(|(_, n)| *n),
            Some(lines),
            "{texts:?}"
        );
        inside_their_columns(&placed, &glyphs_of(&output), "a button's label that wraps");
        // A label that fits a line is one row, its words where they always were.
        let short = item("play", ElementKind::Button, "Play");
        view.columns[0][0] = short;
        let placed = place(&view, size, &theme, &measure());
        let play = placed.row("play").unwrap();
        assert!((play.area.h - placed.caps * ROW_OVER_CAPS).abs() < 0.01);
        let mut output = painted_frame(&view, size, &theme);
        assert_eq!(
            painted_of(&mut output)
                .iter()
                .find(|(t, _)| t == "Play")
                .map(|(_, n)| *n),
            Some(1)
        );
        inside_their_columns(&placed, &glyphs_of(&output), "a one-line label");
    }

    /// A frame of the view painted on a picture of `size`, for its shapes.
    fn painted_frame(view: &MenuView, size: [f32; 2], theme: &Theme) -> egui::FullOutput {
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
            look: FrameLook::default(),
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), &frame, size, theme, &|_| None);
        });
        output.textures_delta.clear();
        output
    }

    #[test]
    fn a_200_character_line_has_no_glyph_outside_its_column_at_1280x720_and_150_percent() {
        // A line of exactly 200 characters as a text item, and one as a button's label, with
        // rows under each, in a window of 1280 x 720 at 150 %: every glyph inside its column,
        // the rows one under the other, nothing a problem. The same at 100 %.
        let mut line = String::new();
        let mut n = 0;
        while line.len() < 200 {
            let word = format!("w{n:03} ");
            if line.len() + word.len() > 200 {
                break;
            }
            line.push_str(&word);
            n += 1;
        }
        while line.len() < 200 {
            line.push('x');
        }
        assert_eq!(line.len(), 200);
        let line = line.trim_end();
        for scale in [1.5, 1.0] {
            let theme = Theme::new(Palette::Default, scale);
            let size = [1280.0, 720.0];
            let view = view_of(vec![
                vec![
                    item("long", ElementKind::Text, line),
                    item("under", ElementKind::Button, "Under the line"),
                ],
                vec![
                    item("wide", ElementKind::Button, line),
                    item("note", ElementKind::Text, "A note under the wide button."),
                    item("last", ElementKind::Button, "Last"),
                ],
            ]);
            let placed = place(&view, size, &theme, &measure());
            assert_eq!(placed.problems, Vec::<String>::new(), "{} %", scale * 100.0);
            let mut output = painted_frame(&view, size, &theme);
            let texts = painted_of(&mut output);
            for id in ["long", "wide"] {
                let row = placed.row(id).unwrap();
                assert!(
                    row.area.h > placed.caps * ROW_OVER_CAPS + 0.01,
                    "{scale}: {id} wraps: {:?}",
                    row.area
                );
                assert!(
                    texts.iter().any(|(t, n)| t == line && *n > 1),
                    "{scale}: the whole line among the galleys: {texts:?}"
                );
            }
            assert!(
                texts.iter().all(|(t, _)| !t.contains('…')),
                "{scale}: {texts:?}"
            );
            inside_their_columns(
                &placed,
                &glyphs_of(&output),
                &format!("{} %", scale * 100.0),
            );
            // The rows of each column lie one under the other: the next starts where the
            // one before ends or lower, and the last ends above the foot.
            for c in 0..2 {
                let mut rows: Vec<(f32, f32, f32, f32)> = placed
                    .elements
                    .iter()
                    .filter(|e| e.column == Some(c))
                    .flat_map(|e| {
                        e.rows
                            .iter()
                            .map(|r| (r.area.x, r.area.y, r.area.w, r.area.h))
                    })
                    .collect();
                rows.sort_by(|a, b| a.1.total_cmp(&b.1));
                assert!(rows.len() >= 2, "{scale}: column {c}: {rows:?}");
                for pair in rows.windows(2) {
                    assert!(
                        pair[1].1 >= pair[0].1 + pair[0].3 - 0.01,
                        "{scale}: column {c}: {rows:?}"
                    );
                }
                if let Some(last) = rows.last() {
                    assert!(
                        last.1 + last.3 <= placed.foot_top + 0.01,
                        "{scale}: column {c}: {rows:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_column_with_a_list_that_does_not_fit_scrolls_by_blocks_and_a_cut_text_says_how_many_lines_are_left()
     {
        // A column of a line, a long text and a list (the saves), too tall for the column:
        // from the top the line is drawn, the long text as far as the foot (its last line
        // saying how many are left) and the list gives way; the scroll moves the blocks, and
        // the list is drawn whole from the first block of which all the rest fit.
        let mut story = String::new();
        for i in 0..700 {
            story.push_str(&format!("word{i} "));
        }
        let mut saves = item("saves", ElementKind::Saves, "");
        saves.heading = Some("Saved games".into());
        saves.max_rows = 6;
        saves.min_rows = 2;
        saves.rows = (1..=6)
            .map(|n| gamecraft_project::menu::ElementRow {
                id: n.to_string(),
                text: format!("{n} — 0{n}:00"),
                act: Some(json!({"op": "command", "command": "sim.load", "params": {"slot": n.to_string()}})),
                ..Default::default()
            })
            .collect();
        let mut view = view_of(vec![vec![
            item("note", ElementKind::Text, "A line over the story."),
            item("story", ElementKind::Text, &story),
            saves,
        ]]);
        let theme = Theme::default();
        let size = [1280.0, 720.0];
        let placed = place(&view, size, &theme, &measure());
        let ids: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column.is_some())
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["note", "story"], "the saves gave way: {ids:?}");
        let story_row = placed.row("story").unwrap();
        assert!(
            (story_row.area.y + story_row.area.h - placed.foot_top).abs() < 0.01,
            "{:?}",
            story_row.area
        );
        // Two blocks (the line and the story, the list with its heading): one notch of the
        // wheel goes past what reaches, to the block that fits.
        assert_eq!(placed.scroll_max, 1);
        assert_eq!(placed.problems.len(), 1, "{:?}", placed.problems);
        assert!(
            placed.problems[0].contains("item \"story\"")
                && placed.problems[0].contains("how many more there are"),
            "{:?}",
            placed.problems
        );
        // Painted: the words that end the story are on the last line that fits above the
        // foot, inside the column; every glyph inside its column.
        let mut output = painted_frame(&view, size, &theme);
        let texts = painted_of(&mut output);
        let lines = story_row.text.label_lines;
        let line_h = measure().line_height(placed.caps);
        let lead = (placed.caps * ROW_OVER_CAPS - line_h) * 0.5;
        let fitting = (((story_row.area.h - lead) / line_h).floor() as usize).min(lines);
        let more = lines - (fitting - 1);
        let said = format!("+{more} more lines");
        assert!(
            texts.iter().any(|(t, n)| t == &said && *n == 1),
            "{said} not among {texts:?}"
        );
        let story_galleys: usize = texts
            .iter()
            .filter(|(t, _)| t.starts_with("word0 "))
            .map(|(_, n)| n)
            .sum();
        assert_eq!(
            story_galleys, lines,
            "the whole story is one galley, clipped"
        );
        inside_their_columns(&placed, &glyphs_of(&output), "the story cut at the foot");
        // One notch of the wheel: the blocks from the list fit, and it is drawn whole.
        view.scroll = 3;
        let placed = place(&view, size, &theme, &measure());
        let ids: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column.is_some())
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["saves"], "{ids:?}");
        assert_eq!(placed.element("saves").unwrap().rows.len(), 6);
        assert_eq!(placed.problems, Vec::<String>::new());
        assert!(placed.row("story").is_none());
        // Past the last block the scroll changes nothing more.
        view.scroll = 99;
        let placed = place(&view, size, &theme, &measure());
        let ids: Vec<&str> = placed
            .elements
            .iter()
            .filter(|e| e.column.is_some())
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["saves"], "{ids:?}");
    }

    /// A column of more than two pages shows each of its blocks whole at some scroll, those in
    /// its middle too, at every text size, and the last scroll shows its end.
    #[test]
    fn every_block_of_a_long_column_is_whole_at_some_scroll() {
        let blocks = 12;
        let mut column = Vec::new();
        for b in 0..blocks {
            for n in 0..3 {
                let mut button = item(&format!("b{b}-{n}"), ElementKind::Button, "Press");
                if n == 0 {
                    button.heading = Some(format!("Group {b}"));
                }
                column.push(button);
            }
        }
        let mut view = view_of(vec![column]);
        for scale in [1.0, 1.5, 2.0] {
            let theme = Theme::new(Palette::Default, scale);
            view.scroll = 0;
            let max = place(&view, [1280.0, 720.0], &theme, &measure()).scroll_max;
            let mut whole = vec![false; blocks];
            for scroll in 0..=max {
                view.scroll = scroll as u32;
                let placed = place(&view, [1280.0, 720.0], &theme, &measure());
                for (b, seen) in whole.iter_mut().enumerate() {
                    *seen |= (0..3).all(|n| placed.element(&format!("b{b}-{n}")).is_some());
                }
                if scroll == max {
                    assert!(placed.element("b11-2").is_some(), "{scale}");
                }
            }
            let missed: Vec<usize> = (0..blocks).filter(|b| !whole[*b]).collect();
            assert!(missed.is_empty(), "{scale}: no scroll shows {missed:?}");
        }
    }

    /// The row the keys selected is drawn, down a long column and up again, at every text size;
    /// the texts over the first and under the last come with them; and once the menu is
    /// scrolled by hand the selection holds it no more.
    #[test]
    fn the_row_the_keys_select_is_scrolled_into_view() {
        let mut column = vec![item("intro", ElementKind::Text, "What this is about.")];
        for b in 0..12 {
            let mut head = item(&format!("t{b}"), ElementKind::Text, "What it is.");
            head.heading = Some(format!("Group {b}"));
            column.push(head);
            column.push(item(&format!("b{b}"), ElementKind::Button, "Press"));
        }
        column.push(item("outro", ElementKind::Text, "That was all."));
        let mut view = view_of(vec![column]);
        for e in view.columns.iter_mut().flatten() {
            if e.kind == ElementKind::Button {
                for row in &mut e.rows {
                    row.act = Some(json!({"op": "resume"}));
                }
            }
        }
        let size = [1280.0, 720.0];
        for scale in [1.0, 1.5, 2.0] {
            let theme = Theme::new(Palette::Default, scale);
            view.scroll = 0;
            view.follow = true;
            let mut walk: Vec<usize> = (0..12).chain((0..11).rev()).collect();
            // And round from the first to the last, as the keys go.
            walk.push(11);
            for b in walk {
                view.selected = Some(Target {
                    element: format!("b{b}"),
                    row: 0,
                });
                let placed = place(&view, size, &theme, &measure());
                assert!(placed.element(&format!("b{b}")).is_some(), "{scale}: b{b}");
                assert!(b != 0 || placed.element("intro").is_some(), "{scale}: top");
                assert!(b != 11 || placed.element("outro").is_some(), "{scale}: end");
                view.scroll = placed.scroll;
            }
            // By hand to the top: the selected row is out of sight and stays so.
            view.follow = false;
            view.scroll = 0;
            let placed = place(&view, size, &theme, &measure());
            assert_eq!((placed.scroll, placed.element("b11")), (0, None), "{scale}");
        }
    }

    /// A row of a column that is drawn whole moves nothing: not the list beside it.
    #[test]
    fn a_selected_row_of_a_column_that_fits_leaves_the_scroll_alone() {
        let long: Vec<Element> = (0..40)
            .map(|n| {
                let mut b = item(&format!("b{n}"), ElementKind::Button, "Press");
                b.heading = Some(format!("Group {n}"));
                b
            })
            .collect();
        let mut short = item("only", ElementKind::Button, "Press");
        for row in &mut short.rows {
            row.act = Some(json!({"op": "resume"}));
        }
        let mut view = view_of(vec![vec![short], long]);
        view.follow = true;
        view.scroll = 7;
        view.selected = Some(Target {
            element: "only".into(),
            row: 0,
        });
        let theme = Theme::new(Palette::Default, 1.5);
        let placed = place(&view, [1280.0, 720.0], &theme, &measure());
        assert!(placed.scroll_max > 7);
        assert_eq!(placed.scroll, 7);
    }

    #[test]
    fn a_block_taller_than_its_column_says_what_no_scroll_reaches() {
        // Forty buttons under no heading: one block, taller than the column at 150 % in
        // 1280 x 720. What is below the foot is not drawn and no scroll reaches it: the
        // picture says so once, naming the items and what to do.
        let buttons: Vec<Element> = (0..40)
            .map(|n| {
                item(
                    &format!("b{n}"),
                    ElementKind::Button,
                    &format!("Button {n}"),
                )
            })
            .collect();
        let view = view_of(vec![buttons]);
        let theme = Theme::new(Palette::Default, 1.5);
        let size = [1280.0, 720.0];
        let placed = place(&view, size, &theme, &measure());
        assert_eq!(placed.scroll_max, 0, "one block: nothing scrolls");
        let drawn = placed
            .elements
            .iter()
            .filter(|e| e.column.is_some())
            .count();
        assert!(drawn > 5 && drawn < 40, "{drawn} drawn");
        assert_eq!(placed.problems.len(), 1, "{:?}", placed.problems);
        let said = &placed.problems[0];
        assert!(
            said.contains(&format!("({:?}, ", format!("b{drawn}")))
                && said.contains(&format!("{} item(s) of it are below", 40 - drawn))
                && said.contains("no scroll reaches them")
                && said.contains("at text size 150 %")
                && said.contains("give the items below a heading each"),
            "{said}"
        );
        // A heading on every fifth makes eight blocks the wheel reaches: nothing is a
        // problem, and the scroll goes block by block to the end (before 2026-12-24 any scroll
        // went to the block from which all the rest fit, past those between).
        let groups: Vec<Element> = (0..40)
            .map(|n| {
                let mut e = item(
                    &format!("b{n}"),
                    ElementKind::Button,
                    &format!("Button {n}"),
                );
                if n % 5 == 0 {
                    e.heading = Some(format!("Group {}", n / 5 + 1));
                }
                e
            })
            .collect();
        let mut view = view_of(vec![groups]);
        for scroll in [0, 3, 99] {
            view.scroll = scroll;
            let placed = place(&view, size, &theme, &measure());
            assert_eq!(placed.problems, Vec::<String>::new(), "{scroll}");
        }
        let ids = |view: &MenuView| -> Vec<String> {
            place(view, size, &theme, &measure())
                .elements
                .iter()
                .filter(|e| e.column.is_some())
                .map(|e| e.id.clone())
                .collect()
        };
        view.scroll = 0;
        let top = ids(&view);
        assert_eq!(top.first().unwrap(), "b0");
        view.scroll = 3;
        let down = ids(&view);
        assert_eq!(down[0], "b15", "block 3 is not passed by: {down:?}");
        view.scroll = 99;
        let end = ids(&view);
        assert_eq!(end.last().unwrap(), "b39", "{end:?}");
    }

    #[test]
    fn a_story_in_four_parts_is_cut_at_its_foot_and_what_is_below_is_named() {
        // The picture test's story: two parts of eighteen lines, a third under a heading
        // and a line after it, in one column at 1280 x 720 and 100 %. The first part is
        // whole, the second is cut at the foot and says how many lines are left, and the
        // two under their headings wait for the scroll, each named.
        let part = "The night the beacon went dark, the whole valley changed: the river found \
                   another bed, the road lost its stones, and the checkpoint at the old bridge \
                   kept its light on for the ones still coming. ";
        let text = |id: &str, heading: Option<&str>, words: String| Element {
            heading: heading.map(str::to_string),
            ..item(id, ElementKind::Text, &words)
        };
        let view = view_of(vec![vec![
            text("part_one", None, part.repeat(9)),
            text("part_two", None, part.repeat(9)),
            text("part_three", Some("Part three"), part.repeat(3)),
            text("after", Some("After"), "That was the story.".to_string()),
        ]]);
        let theme = Theme::new(Palette::Default, 1.0);
        let placed = place(&view, [1280.0, 720.0], &theme, &measure());
        let shown: Vec<(String, usize, String)> = placed
            .elements
            .iter()
            .filter(|e| e.column.is_some())
            .map(|e| {
                (
                    e.id.clone(),
                    e.rows.len(),
                    e.rows.first().map_or_default(|r| r.text.label.clone()),
                )
            })
            .collect();
        let said: Vec<&String> = placed.problems.iter().collect();
        assert_eq!(
            said.iter()
                .filter(|p| p.contains("item \"part_two\""))
                .count(),
            1,
            "{shown:#?} {said:#?}"
        );
        assert!(
            said.iter().any(|p| p.contains("item \"part_three\""))
                && said.iter().any(|p| p.contains("item \"after\"")),
            "{shown:#?} {said:#?}"
        );
        assert_eq!(shown.len(), 2, "{shown:#?}");
        // The cut is made where the words are painted: the row is whole here, as high as
        // what was left above the foot (the picture test reads its "+N more lines").
        assert!(
            shown[1].1 == 1 && placed.foot_top > 0.0,
            "{shown:#?} {said:#?}"
        );
        // The two under their headings are reached by the scroll (the second block is the
        // last from which all the rest fit), and said so.
        assert!(
            said.iter().any(|p| {
                p.contains("item \"part_three\"")
                    && p.contains("it is not drawn")
                    && p.contains("scroll for what is below")
            }),
            "{said:#?}"
        );
        assert_eq!(placed.scroll_max, 2, "{said:#?}");
    }

    #[test]
    fn a_saves_item_draws_a_row_per_saved_game_and_the_words_when_there_is_none() {
        // Two saved games: a button each with its words; none: the words that say so, and no
        // box to click.
        let mut saves = item("saves", ElementKind::Saves, "No saved games yet.");
        saves.heading = Some("Saved games".into());
        let theme = Theme::default();
        let size = [1280.0, 720.0];
        let none = view_of(vec![vec![saves.clone()]]);
        let mut output = painted_frame(&none, size, &theme);
        assert!(
            painted_of(&mut output)
                .iter()
                .any(|(t, _)| t == "No saved games yet.")
        );
        let strokes = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .filter(
                    |s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke != egui::Stroke::NONE),
                )
                .count()
        };
        assert_eq!(strokes(&output), 1, "the panel's edge only");
        saves.max_rows = 4;
        saves.rows = vec![
            gamecraft_project::menu::ElementRow {
                id: "1".into(),
                text: "1 — 01:05".into(),
                act: Some(json!({"op": "command", "command": "sim.load", "params": {"slot": "1"}})),
                ..Default::default()
            },
            gamecraft_project::menu::ElementRow {
                id: "quick".into(),
                text: "quick — tick 120".into(),
                act: Some(
                    json!({"op": "command", "command": "sim.load", "params": {"slot": "quick"}}),
                ),
                ..Default::default()
            },
        ];
        let view = view_of(vec![vec![saves]]);
        let placed = place(&view, size, &theme, &measure());
        assert_eq!(placed.problems, Vec::<String>::new());
        let mut output = painted_frame(&view, size, &theme);
        let texts = painted_of(&mut output);
        assert!(texts.iter().any(|(t, _)| t == "1 — 01:05"), "{texts:?}");
        assert!(
            texts.iter().any(|(t, _)| t == "quick — tick 120"),
            "{texts:?}"
        );
        assert_eq!(strokes(&output), 3, "the panel's edge and a box a row");
        // A click on a row is the command that loads its slot.
        let ids = |placed: &Placed, id: &str| {
            let area = placed.row(id).unwrap().area;
            placed.hit([area.x + 8.0, area.centre()[1]])
        };
        assert_eq!(ids(&placed, "quick").map(|h| h.element), Some(0));
        assert_eq!(ids(&placed, "quick").map(|h| h.row), Some(1));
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

    /// A result screen as a card: a line, a score (a row a side) and two buttons in the foot.
    fn result_view() -> MenuView {
        let mut score = item("score", ElementKind::Score, "");
        score.of = Some(3);
        score.images = Some(vec!["icons/lit.png".into(), "icons/dark.png".into()]);
        score.rows = ["Liese", "Senne"]
            .iter()
            .enumerate()
            .map(|(i, name)| gamecraft_project::menu::ElementRow {
                id: format!("score_{i}"),
                text: (*name).into(),
                color: Some([0.45, 0.78, 1.0, 1.0]),
                points: Some(f64::from(3 - i as u32)),
                lit: Some(3 - i as u32),
                ..gamecraft_project::menu::ElementRow::default()
            })
            .collect();
        let mut again = item("again", ElementKind::Button, "Rematch");
        let act =
            json!({"op": "command", "command": "var.set", "params": {"name": "again", "value": 1}});
        again.act = Some(act.clone());
        if let Some(row) = again.rows.first_mut() {
            row.act = Some(act);
        }
        let menu = item("menu", ElementKind::Button, "Menu");
        let mut view = view_of(vec![vec![
            item("line", ElementKind::Text, "The round is over."),
            score,
        ]]);
        view.title = "The round is over".into();
        view.foot = vec![again, menu];
        view.card = true;
        view
    }

    /// A card is as tall as what it shows (its title band, its rows, a gap and its foot) and
    /// centred on the picture, at every text size and in any shape of picture; a score is a
    /// row a side, one row tall; a screen that is no card keeps the standard panel.
    #[test]
    fn a_card_is_as_tall_as_what_it_shows_and_centred_and_a_score_is_a_row_a_side() {
        let view = result_view();
        for size in [
            [1280.0, 720.0],
            [640.0, 360.0],
            [1024.0, 768.0],
            [2560.0, 1080.0],
        ] {
            for theme in [
                Theme::default(),
                Theme::new(Palette::Default, 1.5),
                Theme::new(Palette::Default, 2.0),
            ] {
                let label = format!("{size:?} {:?}", theme.palette);
                let mut plain = view.clone();
                plain.card = false;
                let placed = place(&plain, size, &theme, &measure());
                let [x, y, w, h] = [
                    PANEL[0] * size[0],
                    PANEL[1] * size[1],
                    PANEL[2] * size[0],
                    PANEL[3] * size[1],
                ];
                assert_eq!(placed.panel, Area { x, y, w, h }, "{label}");
                let placed = place(&view, size, &theme, &measure());
                let caps = placed.caps;
                let row_h = caps * ROW_OVER_CAPS;
                // The title band; the line and the two sides, a row each; the foot's gap; its
                // two buttons with the gap between them; the bottom margin, under the foot as
                // over it.
                let want = caps * TITLE_BAND
                    + 3.0 * row_h
                    + 2.0 * caps * FOOT_GAP
                    + 2.0 * row_h
                    + 2.0 * caps * BOTTOM_MARGIN;
                assert!(
                    (placed.panel.h - want).abs() < 0.51,
                    "{label}: the card is {} px tall, not {want}",
                    placed.panel.h
                );
                // The card's width and its place: centred both ways.
                let w = (CARD_WIDTH * size[1]).min(PANEL[2] * size[0]);
                assert!((placed.panel.w - w).abs() < 0.01, "{label}");
                assert!(
                    (placed.panel.x - (size[0] - w) * 0.5).abs() < 0.51,
                    "{label}"
                );
                assert!(
                    (placed.panel.y - (size[1] - placed.panel.h) * 0.5).abs() < 0.51,
                    "{label}"
                );
                // Everything drawn lies in the card; nothing is a problem or scrolls.
                for element in &placed.elements {
                    for row in &element.rows {
                        assert!(
                            row.area.y >= placed.panel.y - 0.01
                                && row.area.y + row.area.h
                                    <= placed.panel.y + placed.panel.h + 0.01,
                            "{label}: {element:?}"
                        );
                    }
                }
                assert!(placed.problems.is_empty(), "{label}: {:?}", placed.problems);
                assert_eq!(placed.scroll_max, 0, "{label}");
                // The score: two rows a row tall, the foot's first button a gap under them,
                // and a click on a side's row sends nothing (its row has no `ui.act`).
                let score = placed.element("score").expect("the score");
                assert_eq!(score.rows.len(), 2, "{label}");
                assert_eq!(score.rows[0].id, "score_0");
                assert_eq!(score.rows[1].id, "score_1");
                assert!((score.rows[1].area.h - row_h).abs() < 0.01, "{label}");
                let line = placed.row("line").expect("the line");
                assert!((score.rows[0].area.y - (line.area.y + line.area.h)).abs() < 0.01);
                let again = placed.row("again").expect("the button");
                let under = score.rows[1].area.y + score.rows[1].area.h;
                assert!(again.area.y + 0.01 >= under + caps * FOOT_GAP, "{label}");
                assert_eq!(
                    ids(&placed, centre(&score.rows[0].area)),
                    Some(("score", "score_0"))
                );
            }
        }
        // The images a host hands over: the two of the score, each once, with a second score
        // naming the same ones and a card that draws none.
        let mut twice = view.clone();
        let second = twice.columns[0][1].clone();
        twice.columns[0].push(second);
        assert_eq!(images(&twice), vec!["icons/lit.png", "icons/dark.png"]);
        assert!(images(&view_of(vec![vec![item("a", ElementKind::Button, "A")]])).is_empty());
    }

    /// A card is painted with its tint over the title band and the title in a dark ink over a
    /// light colour; a score's marks are the pack's images, and an image the picture was not
    /// given is said once, a dot standing in.
    #[test]
    fn a_card_is_painted_with_its_tint_and_a_score_with_the_pack_s_images() {
        let size = [1280.0, 720.0];
        let theme = Theme::default();
        let mut view = result_view();
        view.tint = Some([0.45, 0.78, 1.0, 1.0]);
        let ctx = crate::ui::Ui::new().context();
        let mark = ctx.load_texture(
            "mark",
            egui::ColorImage::filled([8, 8], egui::Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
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
            look: FrameLook::default(),
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint(&ui.painter().clone(), &frame, size, &theme, &|path| {
                (path == "icons/lit.png").then_some((mark.id(), [8.0, 8.0]))
            });
        });
        fn flat(shapes: Vec<egui::epaint::ClippedShape>) -> Vec<egui::Shape> {
            let mut out = Vec::new();
            for clipped in shapes {
                match clipped.shape {
                    egui::Shape::Vec(nested) => {
                        out.extend(flat(
                            nested
                                .into_iter()
                                .map(|shape| egui::epaint::ClippedShape {
                                    clip_rect: clipped.clip_rect,
                                    shape,
                                    transform_after_tessellation: clipped
                                        .transform_after_tessellation,
                                })
                                .collect(),
                        ));
                    }
                    shape => out.push(shape),
                }
            }
            out
        }
        let shapes = flat(std::mem::take(&mut output.shapes));
        output.textures_delta.clear();
        let band = shapes.iter().any(|shape| match shape {
            egui::Shape::Rect(painted) => painted.fill == color32([0.45, 0.78, 1.0, 1.0]),
            _ => false,
        });
        assert!(band, "the title band in the tint's colour");
        // The five lit marks (three of one side, two of the other) are five images of the
        // mark's texture, a quad of four vertices each; the dark one was not handed over, and
        // is a dot.
        let vertices: usize = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == mark.id() => {
                    Some(mesh.vertices.len())
                }
                _ => None,
            })
            .sum();
        assert_eq!(vertices, 20);
        // What could not be drawn is said once, by the picture's `problems` (returned).
        let mut said = Vec::new();
        let mut painted = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0], size[1]),
                )),
                ..Default::default()
            },
            |ui| {
                said = paint(&ui.painter().clone(), &frame, size, &theme, &|path| {
                    (path == "icons/lit.png").then_some((mark.id(), [8.0, 8.0]))
                });
            },
        );
        painted.textures_delta.clear();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("item \"score\"") && said[0].contains("\"icons/dark.png\""),
            "{said:?}"
        );
        assert!(!said[0].contains("icons/lit.png"), "{said:?}");
    }

    /// The shapes a frame paints, flattened.
    fn painted_shapes(frame: &MenuFrame, theme: &Theme) -> (Vec<egui::Shape>, Vec<String>) {
        fn flat(shapes: Vec<egui::epaint::ClippedShape>) -> Vec<egui::Shape> {
            let mut out = Vec::new();
            for clipped in shapes {
                match clipped.shape {
                    egui::Shape::Vec(nested) => out.extend(flat(
                        nested
                            .into_iter()
                            .map(|shape| egui::epaint::ClippedShape {
                                clip_rect: clipped.clip_rect,
                                shape,
                                transform_after_tessellation: clipped.transform_after_tessellation,
                            })
                            .collect(),
                    )),
                    shape => out.push(shape),
                }
            }
            out
        }
        let size = [1280.0, 720.0];
        let ctx = crate::ui::Ui::new().context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let mut problems = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            problems = paint(&ui.painter().clone(), frame, size, theme, &|_| None);
        });
        output.textures_delta.clear();
        (flat(std::mem::take(&mut output.shapes)), problems)
    }

    fn texts_in(shapes: &[egui::Shape]) -> Vec<String> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    /// A menu's style and its states, painted (2026-12-22): the panel in the style's colour,
    /// a button in its look, the selected row's ring in the accent, the busy row's dots, a
    /// disabled button's words dim, the line under a failed item in the error's colour, the
    /// confirm dialog as a card over the menu, a notice, and the panel where the style puts
    /// it. Without a style and a state the menu paints as before: the engine's look.
    #[test]
    fn a_style_and_the_states_of_the_rows_are_painted() {
        use gamecraft_project::menu::{ConfirmView, Notice, Outcome};
        use gamecraft_project::menu_style::Style;
        let theme = Theme::default();
        let button = |id: &str, words: &str| Element {
            kind: ElementKind::Button,
            text: words.into(),
            act: Some(json!({"op": "resume"})),
            rows: vec![gamecraft_project::menu::ElementRow {
                id: id.into(),
                text: words.into(),
                act: Some(json!({"op": "resume"})),
                ..Default::default()
            }],
            ..item(id, ElementKind::Button, words)
        };
        let mut locked = button("locked", "Locked");
        locked.disabled = true;
        let mut danger = button("wipe", "Wipe");
        danger.look = Some("danger".into());
        let failed = Element {
            tone: Some(Tone::Error),
            ..item("wipe.result", ElementKind::Text, "It broke")
        };
        let mut view = view_of(vec![vec![button("save", "Save"), locked, danger, failed]]);
        let plain = painted_shapes(
            &MenuFrame {
                view: Arc::new(view.clone()),
                pointer: None,
                look: FrameLook::default(),
            },
            &theme,
        )
        .0;
        view.style = Style::parse(
            r##"{"panel": "#203040", "accent": "#00ff00", "error": "#ff0000", "text_size": 1.0,
                 "panel_rect": [0.2, 0.1, 0.6, 0.8], "title_align": "center",
                 "button": {"fill": "#112233"}, "looks": {"danger": {"fill": "#aa0000"}}}"##,
            "game/menus/look.json",
        );
        assert!(view.style.problems.is_empty(), "{:?}", view.style.problems);
        view.selected = Some(Target {
            element: "save".into(),
            row: 0,
        });
        view.busy = view.selected.clone();
        view.result = Some(Outcome {
            element: "wipe".into(),
            ok: false,
            text: "It broke".into(),
        });
        let frame = MenuFrame {
            view: Arc::new(view.clone()),
            pointer: None,
            look: FrameLook::default(),
        };
        let (shapes, problems) = painted_shapes(&frame, &theme);
        assert!(problems.is_empty(), "{problems:?}");
        let fills: Vec<Color32> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Rect(r) => Some(r.fill),
                _ => None,
            })
            .collect();
        let panel = color32([32.0 / 255.0, 48.0 / 255.0, 64.0 / 255.0, 1.0]);
        assert!(fills.contains(&panel), "the style's panel");
        assert!(
            fills.contains(&color32([17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0, 1.0])),
            "the button's fill"
        );
        let red = color32([170.0 / 255.0, 0.0, 0.0, 1.0]);
        assert!(fills.contains(&red), "the danger look");
        assert!(
            !plain
                .iter()
                .any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == panel))
        );
        // The panel where the style puts it.
        let at = shapes.iter().find_map(|s| match s {
            egui::Shape::Rect(r) if r.fill == panel => Some(r.rect),
            _ => None,
        });
        let at = at.unwrap();
        assert!(
            (at.min.x - 256.0).abs() < 0.5 && (at.width() - 768.0).abs() < 0.5,
            "{at:?}"
        );
        // The ring of the selected row in the accent.
        let ring = shapes.iter().any(|s| match s {
            egui::Shape::Rect(r) => {
                r.stroke.color == Color32::from_rgb(0, 255, 0) && r.stroke.width >= 1.9
            }
            _ => false,
        });
        assert!(ring, "the selected row's ring");
        let texts = texts_in(&shapes);
        assert!(texts.iter().any(|t| t == "..."), "the busy dots: {texts:?}");
        assert!(texts.iter().any(|t| t == "It broke"), "{texts:?}");
        let error_ink = shapes.iter().any(|s| match s {
            egui::Shape::Text(t) => {
                t.galley.text() == "It broke" && t.fallback_color == Color32::from_rgb(255, 0, 0)
                    || t.galley.text() == "It broke"
                        && t.galley
                            .job
                            .sections
                            .iter()
                            .any(|sec| sec.format.color == Color32::from_rgb(255, 0, 0))
            }
            _ => false,
        });
        assert!(
            error_ink,
            "the line under the failed item in the error's colour"
        );
        // The confirm dialog: a card with the question and its two buttons, over the menu.
        view.confirm = Some(ConfirmView {
            element: "wipe".into(),
            row: 0,
            title: None,
            text: "Wipe everything?".into(),
            yes: "Wipe".into(),
            no: "Keep".into(),
            look: Some("danger".into()),
            only: None,
            clash: None,
        });
        view.notice = Some(Notice {
            text: "Saved to slot 2".into(),
            ok: true,
            seq: 1,
        });
        let frame = MenuFrame {
            view: Arc::new(view.clone()),
            pointer: None,
            look: FrameLook {
                notice: true,
                ..FrameLook::default()
            },
        };
        let (shapes, _) = painted_shapes(&frame, &theme);
        let texts = texts_in(&shapes);
        for words in ["Wipe everything?", "Keep", "Saved to slot 2"] {
            assert!(texts.iter().any(|t| t == words), "{words} in {texts:?}");
        }
        let panels = shapes
            .iter()
            .filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == panel))
            .count();
        assert!(
            panels >= 2,
            "the menu's panel and the dialog's card over it"
        );
        let dangers = shapes
            .iter()
            .filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == red))
            .count();
        assert_eq!(dangers, 2, "the row that asked and the dialog's yes");
        // The notice is above the first button, so it covers none.
        let top_of = |words: &str| {
            shapes.iter().find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == words => Some(t.pos.y),
                _ => None,
            })
        };
        let (notice, first) = (top_of("Saved to slot 2"), top_of("Save"));
        assert!(
            notice.is_some() && notice < first,
            "{notice:?} above {first:?}"
        );
        // A fading frame is drawn at its opacity.
        let faded = painted_shapes(
            &MenuFrame {
                view: Arc::new(view),
                pointer: None,
                look: FrameLook {
                    opacity: 0.5,
                    ..FrameLook::default()
                },
            },
            &theme,
        )
        .0;
        assert!(
            !faded
                .iter()
                .any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == panel)),
            "faded"
        );
    }

    /// A menu of three tabs in a style with `value_rows`, as the engine makes its view.
    fn tabbed(style: serde_json::Value, values: &Values) -> MenuView {
        let long = "What the words of the game look like: larger ones are read from the couch, \
                    smaller ones leave room for the world behind them.";
        let text = json!({"gamecraft_menu": 1, "id": "options", "tabs": true, "style": style,
        "screens": [
            {"id": "look", "title": "Options", "tab": "Look", "help": "foot", "columns": [
                {"items": [
                    {"kind": "choice", "id": "size", "setting": "text_size", "text": "Text size",
                     "help": long},
                    {"kind": "choice", "id": "palette", "setting": "palette",
                     "text": "The colours of friend and foe on the map and in the world"},
                    {"kind": "slider", "id": "loud", "bus": "music", "text": "Music"},
                    {"kind": "slider", "id": "engines", "bus": "master",
                     "text": "Everything there is to hear in the whole of this game"}
                ]}
            ], "foot": {"items": [
                {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}}
            ]}},
            {"id": "sound", "title": "Options", "tab": "Sound", "columns": [{"items": []}]},
            {"id": "keys", "title": "Options", "tab": "Keys", "columns": [{"items": []}]}
        ]});
        let menu = Menu::parse(&text.to_string(), "game/menus/options.json").unwrap();
        let mut values = values.clone();
        values.style = menu.style.clone().unwrap_or_default();
        let lang = values.settings.lang_in_use.clone();
        let texts = &gamecraft_project::locale::Catalog::engine();
        let mut view = menu.view(
            menu.screen(Some("look")).unwrap(),
            &values,
            Some(&actions()),
            &(texts, lang),
        );
        view.texts = values.words.clone();
        view
    }

    fn theme_of(values: &Values) -> Theme {
        Theme {
            ui_scale: values.settings.ui_scale as f32,
            ..Theme::default()
        }
    }

    fn at_size(percent: u32, lang: &str) -> Values {
        let mut values = values();
        values.words = words(lang);
        values.settings.lang_in_use = lang.into();
        values.settings.ui_scale = f64::from(percent) / 100.0;
        values.scroll = 0;
        values.refusal = None;
        values
    }

    /// Rows with their value (2026-12-23): the name whole at the left, the value at the right,
    /// at every text size and on a wide picture; a slider's track is hit where it is drawn.
    #[test]
    fn rows_with_their_value_keep_name_and_value_whole_at_every_text_size() {
        for percent in [75, 100, 150] {
            for size in [[1280.0, 720.0], [2560.0, 1080.0]] {
                let values = at_size(percent, "nl-BE");
                let view = tabbed(json!({"value_rows": true}), &values);
                let placed = place(&view, size, &theme_of(&values), &measure());
                let what = format!("{percent} % at {size:?}");
                assert_eq!(placed.problems, Vec::<String>::new(), "{what}");
                for id in ["size", "palette"] {
                    let row = &placed.element(id).unwrap().rows[0];
                    let element = view.columns[0].iter().find(|e| e.id == id).unwrap();
                    assert_eq!(row.text.label, element.name.clone().unwrap(), "{what}");
                    let value: Vec<&str> = row.text.keys.iter().map(|k| k.text.as_str()).collect();
                    assert_eq!(value.join(" "), element.text, "{what}");
                    assert_eq!(row.track, None);
                }
                let slider = &placed.element("loud").unwrap().rows[0];
                let (x0, x1) = slider.track.unwrap();
                assert!(x0 > slider.area.x && x1 > x0, "{what}");
                assert!(x1 < slider.area.x + slider.area.w, "{what}");
                let y = slider.area.centre()[1];
                let half = placed.slider_volume("music", [(x0 + x1) * 0.5, y]).unwrap();
                assert!((half - 0.5).abs() < 0.02, "{half} {what}");
            }
        }
        // Without the style a slider has no such track, and its row is what it was.
        let plain = place(
            &tabbed(json!({}), &at_size(100, "en")),
            [1280.0, 720.0],
            &Theme::default(),
            &measure(),
        );
        assert_eq!(plain.element("loud").unwrap().rows[0].track, None);
        assert_eq!(
            plain.element("size").unwrap().rows[0].text,
            RowText::default()
        );
    }

    /// The tabs stand in a row under the title over the columns; when they do not all fit the
    /// open one is there whole, with an arrow at each end that has more.
    #[test]
    fn tabs_that_do_not_fit_scroll_with_an_arrow_and_the_open_one_is_always_drawn() {
        let size = [1280.0, 720.0];
        let mut view = tabbed(json!({}), &at_size(100, "en"));
        let placed = place(&view, size, &Theme::default(), &measure());
        assert_eq!(placed.tabs.len(), 3);
        assert_eq!((placed.tabs_before, placed.tabs_after), (None, None));
        let second = placed.tabs[1].area.centre();
        assert_eq!(placed.tab_at(second), Some(TabHit::Tab(1)));
        assert!(placed.tabs[0].area.y + placed.tabs[0].area.h <= placed.elements[0].rows[0].area.y);
        view.tabs = (0..14)
            .map(|i| gamecraft_project::menu::TabView {
                screen: format!("s{i}"),
                text: format!("A tab with words {i}"),
                open: false,
            })
            .collect();
        for open in 0..14 {
            for (i, tab) in view.tabs.iter_mut().enumerate() {
                tab.open = i == open;
            }
            let placed = place(&view, size, &Theme::default(), &measure());
            let drawn: Vec<usize> = placed.tabs.iter().map(|t| t.index).collect();
            assert!(drawn.contains(&open), "{open} in {drawn:?}");
            assert!(drawn.len() < 14);
            assert_eq!(placed.tabs_before.is_some(), drawn[0] > 0);
            assert_eq!(placed.tabs_after.is_some(), *drawn.last().unwrap() < 13);
            let right = placed.columns[0].x + placed.columns[0].w;
            for tab in &placed.tabs {
                assert!(tab.area.x >= placed.panel.x && tab.area.x + tab.area.w <= right + 0.5);
            }
            if let Some(after) = placed.tabs_after {
                assert_eq!(placed.tab_at(after.centre()), Some(TabHit::After));
            }
        }
        // One whose words are wider than the row even alone is a problem of the picture.
        view.tabs[13].text = "wide ".repeat(60);
        let problems = place(&view, size, &Theme::default(), &measure()).problems;
        assert!(
            problems.iter().any(|p| p.contains("its tab")),
            "{problems:?}"
        );
    }

    /// The help over the foot keeps the room of the longest of the screen, shown or not.
    #[test]
    fn the_help_over_the_foot_moves_no_row_and_is_whole() {
        for percent in [75, 100, 150] {
            let mut values = at_size(percent, "en");
            let none = place(
                &tabbed(json!({}), &values),
                [1280.0, 720.0],
                &theme_of(&values),
                &measure(),
            );
            values.attention = Some(Target {
                element: "size".into(),
                row: 0,
            });
            let view = tabbed(json!({}), &values);
            let placed = place(&view, [1280.0, 720.0], &theme_of(&values), &measure());
            assert_eq!(placed.elements, none.elements);
            assert_eq!(placed.help, none.help);
            assert!(placed.help.h > 0.0);
            assert_eq!(placed.problems, Vec::<String>::new(), "{percent} %");
            let foot = placed.element("back").unwrap().rows[0].area;
            assert!(placed.help.y + placed.help.h <= foot.y);
        }
        let (shapes, _) = painted_shapes(
            &MenuFrame {
                view: Arc::new({
                    let mut values = at_size(100, "en");
                    values.attention = Some(Target {
                        element: "size".into(),
                        row: 0,
                    });
                    tabbed(json!({}), &values)
                }),
                pointer: None,
                look: FrameLook::default(),
            },
            &Theme::default(),
        );
        assert!(
            texts_in(&shapes)
                .iter()
                .any(|t| t.starts_with("What the words"))
        );
    }

    /// A title wider than its panel is a problem of the picture (it was cut without a word).
    #[test]
    fn a_title_that_is_cut_is_a_problem() {
        let mut view = view_of(vec![vec![item("a", ElementKind::Text, "Line")]]);
        let size = [1280.0, 720.0];
        assert_eq!(
            place(&view, size, &Theme::default(), &measure()).problems,
            Vec::<String>::new()
        );
        view.style.title_size = Some(4.0);
        view.style.panel_rect = Some([0.3, 0.1, 0.3, 0.8]);
        view.title = "A title that is far too long for it".into();
        let problems = place(&view, size, &Theme::default(), &measure()).problems;
        assert!(
            problems.iter().any(|p| p.contains("the title")),
            "{problems:?}"
        );
    }

    /// The ink of the words `words` in the shapes.
    fn ink_of(shapes: &[egui::Shape], words: &str) -> Option<Color32> {
        shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == words => {
                t.galley.job.sections.first().map(|sec| sec.format.color)
            }
            _ => None,
        })
    }

    /// Dark words on a light hover and selection, where the look says so.
    #[test]
    fn the_words_take_the_colour_of_the_state_their_look_gives() {
        let (black, white) = (Color32::BLACK, Color32::WHITE);
        let look = json!({"value_rows": true, "button": {"fill": "#101010", "text": "#ffffff",
            "hover": "#eeeeee", "text_hover": "#000000",
            "selected_fill": "#dddddd", "text_selected": "#000000"}});
        let ink = |view: MenuView, pointer: Option<[f32; 2]>, words: &str| {
            let frame = MenuFrame {
                view: Arc::new(view),
                pointer,
                look: FrameLook::default(),
            };
            ink_of(&painted_shapes(&frame, &Theme::default()).0, words)
        };
        let view = tabbed(look, &at_size(100, "en"));
        assert!(view.style.problems.is_empty(), "{:?}", view.style.problems);
        for words in ["Back", "Text size", "Music"] {
            assert_eq!(
                ink(view.clone(), None, words),
                Some(white),
                "{words} at rest"
            );
        }
        let placed = place(&view, [1280.0, 720.0], &Theme::default(), &measure());
        for (id, words) in [("back", "Back"), ("size", "Text size"), ("loud", "Music")] {
            let at = placed.element(id).unwrap().rows[0].area.centre();
            assert_eq!(
                ink(view.clone(), Some(at), words),
                Some(black),
                "{words} hover"
            );
            let mut on = view.clone();
            on.selected = Some(Target {
                element: id.into(),
                row: 0,
            });
            assert_eq!(ink(on, None, words), Some(black), "{words} selected");
        }
        // Without them the words stay the colour of the look.
        let view = tabbed(
            json!({"button": {"text": "#ffffff", "hover": "#eeeeee"}}),
            &at_size(100, "en"),
        );
        let at = placed.element("back").unwrap().rows[0].area.centre();
        assert_eq!(ink(view, Some(at), "Back"), Some(white));
    }

    /// The confirm card and a notice lie over the menu: opaque where the panel is seen
    /// through, or the style's own fill.
    #[test]
    fn a_confirm_card_and_a_notice_are_opaque_over_a_panel_seen_through() {
        use gamecraft_project::menu::{ConfirmView, Notice};
        let fills = |style: serde_json::Value| -> Vec<Color32> {
            let mut view = tabbed(style, &at_size(100, "en"));
            view.confirm = Some(ConfirmView {
                element: "back".into(),
                row: 0,
                title: None,
                text: "Leave?".into(),
                yes: "Yes".into(),
                no: "No".into(),
                look: None,
                only: None,
                clash: None,
            });
            view.notice = Some(Notice {
                text: "Saved".into(),
                ok: true,
                seq: 1,
            });
            let frame = MenuFrame {
                view: Arc::new(view),
                pointer: None,
                look: FrameLook {
                    notice: true,
                    ..FrameLook::default()
                },
            };
            painted_shapes(&frame, &Theme::default())
                .0
                .iter()
                .filter_map(|s| match s {
                    egui::Shape::Rect(r) => Some(r.fill),
                    _ => None,
                })
                .collect()
        };
        let through = fills(json!({"panel": "#20304080"}));
        let opaque = Color32::from_rgb(0x20, 0x30, 0x40);
        assert_eq!(
            through.iter().filter(|c| **c == opaque).count(),
            2,
            "the card and the notice: {through:?}"
        );
        let own = fills(json!({"panel": "#20304080", "confirm_panel": "#400000",
                               "notice_panel": "#004000"}));
        assert!(own.contains(&Color32::from_rgb(0x40, 0, 0)));
        assert!(own.contains(&Color32::from_rgb(0, 0x40, 0)));
        assert!(!own.contains(&opaque));
    }

    /// The question is read over the rows under it: its card is opaque whatever lets the menu
    /// be seen through, the engine's own panel or a style's fill for the card.
    #[test]
    fn nothing_shines_through_a_confirm_card() {
        use gamecraft_project::menu::ConfirmView;
        for style in [
            json!({}),
            json!({"panel": "#20304080"}),
            json!({"confirm_panel": "#40000080"}),
        ] {
            for palette in [Palette::Default, Palette::HighContrast] {
                let mut view = tabbed(style.clone(), &at_size(100, "en"));
                view.confirm = Some(ConfirmView {
                    element: "back".into(),
                    row: 0,
                    title: None,
                    text: "Leave?".into(),
                    yes: "Yes".into(),
                    no: "No".into(),
                    look: None,
                    only: None,
                    clash: None,
                });
                let theme = Theme::new(palette, 1.0);
                let card = view.confirm_card().unwrap();
                let area = place(&card, [1280.0, 720.0], &theme, &measure())
                    .panel
                    .rect();
                let frame = MenuFrame {
                    view: Arc::new(view),
                    pointer: None,
                    look: FrameLook::default(),
                };
                let fills: Vec<Color32> = painted_shapes(&frame, &theme)
                    .0
                    .iter()
                    .filter_map(|s| match s {
                        egui::Shape::Rect(r) if r.rect == area => Some(r.fill),
                        _ => None,
                    })
                    .collect();
                assert!(
                    fills.iter().any(|fill| fill.a() == 255),
                    "{style} {palette:?}: {fills:?}"
                );
            }
        }
    }

    /// A backdrop covers a picture of any shape at its own proportions, cropped about its
    /// middle; never stretched.
    #[test]
    fn a_backdrop_covers_every_shape_of_picture_and_is_never_stretched() {
        let image = [1920.0, 1080.0];
        for place in [
            [1280.0, 720.0],
            [2560.0, 1080.0],
            [1024.0, 768.0],
            [720.0, 1280.0],
        ] {
            let part = covering(place, image);
            let shown = [part.width() * image[0], part.height() * image[1]];
            let (across, down) = (place[0] / shown[0], place[1] / shown[1]);
            assert!(
                (across - down).abs() < 1e-3,
                "{place:?}: {across} and {down}"
            );
            assert!((part.center() - egui::pos2(0.5, 0.5)).length() < 1e-6);
            assert!(part.min.x >= 0.0 && part.min.y >= 0.0);
            assert!(part.max.x <= 1.0 && part.max.y <= 1.0);
            assert!(
                (part.width() - 1.0).abs() < 1e-6 || (part.height() - 1.0).abs() < 1e-6,
                "as much of it as covers: {part:?}"
            );
        }
        assert_eq!(covering([1280.0, 720.0], image), WHOLE_IMAGE);
    }

    /// An image item lies whole in its column at its own proportions, at every text size, and
    /// one that is not there is a problem of the picture.
    #[test]
    fn an_image_lies_whole_in_its_column() {
        let mut picture = item("map", ElementKind::Image, "");
        picture.images = Some(vec!["ui/map.png".into()]);
        picture.height = Some(60.0);
        let view = view_of(vec![
            vec![picture],
            vec![item("a", ElementKind::Text, "Line")],
        ]);
        assert_eq!(images(&view), ["ui/map.png"]);
        for scale in [0.75, 1.0, 1.5] {
            let theme = Theme::new(Palette::Default, scale);
            let placed = place(&view, [1280.0, 720.0], &theme, &measure());
            let area = placed.element("map").unwrap().rows[0].area;
            let at = fitted(&area, [400.0, 300.0]);
            assert!((at.width() / at.height() - 4.0 / 3.0).abs() < 1e-3);
            assert!(area.rect().expand(0.01).contains_rect(at));
            assert!(area.y + area.h <= placed.panel.y + placed.panel.h);
            assert_eq!(placed.problems, Vec::<String>::new());
        }
        let frame = MenuFrame {
            view: Arc::new(view),
            pointer: None,
            look: FrameLook::default(),
        };
        let (_, problems) = painted_shapes(&frame, &Theme::default());
        assert!(
            problems.iter().any(|p| p.contains("ui/map.png")),
            "{problems:?}"
        );
    }

    /// The bindings' rows take the room there is: what is left under them is less than the
    /// next row needs, at every text size and scroll, whatever the heights of the rows.
    #[test]
    fn a_list_of_controls_fills_the_room_there_is() {
        let measure = measure();
        let long = "A control whose words are long enough to take a second line of the column";
        let mut keys = item("keys", ElementKind::Bindings, "");
        keys.heading = Some("Controls".into());
        keys.max_rows = 64;
        keys.rows = (0..16)
            .map(|i| gamecraft_project::menu::ElementRow {
                id: format!("a{i}"),
                text: if i % 3 == 0 {
                    long.into()
                } else {
                    format!("Action {i}")
                },
                keys: vec!["W".into(), "S".into(), "PadLeftStickY".into()],
                act: Some(json!({"op": "rebind", "action": format!("a{i}")})),
                ..Default::default()
            })
            .collect();
        for w in [0.4, 0.6, 1.0] {
            let mut view = view_of(vec![vec![keys.clone()], Vec::new()]);
            view.widths = vec![w, 1.0 - w];
            for size in [[1280.0, 720.0], [2560.0, 1080.0]] {
                for scale in [0.75, 1.0, 1.25, 1.5, 2.0] {
                    let theme = Theme::new(Palette::Default, scale);
                    // By the scroll: the last row drawn, where it ends, and the rows' heights.
                    let mut heights = [0.0f32; 16];
                    let mut ends = Vec::new();
                    for scroll in 0..16 {
                        view.scroll = scroll;
                        let placed = place(&view, size, &theme, &measure);
                        let rows = placed.rows_of("keys");
                        for row in rows {
                            heights[row.index] = row.area.h;
                        }
                        let last = rows.last().unwrap();
                        ends.push((last.index, last.area.y + last.area.h, placed.foot_top));
                    }
                    for (scroll, (last, end, foot)) in ends.into_iter().enumerate() {
                        let Some(next) = heights.get(last + 1) else {
                            continue;
                        };
                        assert!(
                            foot - end < next + 0.5,
                            "{w} {size:?} {scale}, scroll {scroll}: {:.1} px left under row \
                             {last}, the next takes {next:.1}",
                            foot - end
                        );
                    }
                }
            }
        }
    }

    /// A list that has not the room for its least rows is not drawn, and that is said.
    #[test]
    fn a_list_that_is_not_drawn_for_want_of_room_is_a_problem() {
        let measure = measure();
        let mut list = item("profiles", ElementKind::Choice, "");
        list.setting = Some(Setting::HudProfile);
        list.heading = Some("HUD".into());
        list.max_rows = 40;
        list.min_rows = 30;
        list.rows = (0..40)
            .map(|i| gamecraft_project::menu::ElementRow {
                id: format!("p{i}"),
                text: format!("Profile {i}"),
                act: Some(json!({"op": "hud", "profile": format!("p{i}")})),
                ..Default::default()
            })
            .collect();
        let size = [1280.0, 720.0];
        let view = view_of(vec![vec![list.clone()]]);
        let placed = place(&view, size, &Theme::default(), &measure);
        assert!(placed.rows_of("profiles").is_empty());
        let said = placed.problems.join("; ");
        for part in ["profiles", "30 rows", "min_rows", "not drawn"] {
            assert!(said.contains(part), "{said} lacks {part}");
        }
        assert_eq!(
            fit_problems(&[view], size, 1.0, &measure),
            placed.problems,
            "menu.check says it too"
        );
        list.min_rows = 3;
        let view = view_of(vec![vec![list]]);
        let placed = place(&view, size, &Theme::default(), &measure);
        assert!(placed.problems.is_empty(), "{:?}", placed.problems);
        assert!(placed.rows_of("profiles").len() > 3);
    }

    /// The first list of a column that gives way to those below it is on no scroll of the
    /// column: it is said, though the column scrolls.
    #[test]
    fn a_list_that_no_scroll_brings_back_is_a_problem_too() {
        let measure = measure();
        let list = |id: &str, min: usize| {
            let mut list = item(id, ElementKind::Choice, "");
            list.setting = Some(Setting::HudProfile);
            list.heading = Some(id.into());
            list.max_rows = 40;
            list.min_rows = min;
            list.rows = (0..40)
                .map(|i| gamecraft_project::menu::ElementRow {
                    id: format!("{id}{i}"),
                    text: format!("Row {i}"),
                    act: Some(json!({"op": "hud", "profile": format!("p{i}")})),
                    ..Default::default()
                })
                .collect();
            list
        };
        let mut column = vec![list("lost", 4), list("seen", 4)];
        for n in 0..12 {
            let mut button = item(&format!("b{n}"), ElementKind::Button, "Press");
            button.heading = Some(format!("Group {n}"));
            column.push(button);
        }
        let mut view = view_of(vec![column]);
        let size = [1280.0, 720.0];
        let mut shown = false;
        for scroll in 0..20 {
            view.scroll = scroll;
            let placed = place(&view, size, &Theme::default(), &measure);
            shown |= !placed.rows_of("lost").is_empty();
        }
        assert!(!shown, "the case is one where no scroll shows it");
        view.scroll = 0;
        let placed = place(&view, size, &Theme::default(), &measure);
        let said = placed.problems.join("; ");
        assert!(said.contains("\"lost\": the list needs 4 rows"), "{said}");
    }
}
